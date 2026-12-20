// reading-search（Native）: 名前・フォルダ名・タグの読み（ひらがな・カタカナ・ヘボン式・訓令式）を作り、
// 本体の全文検索（app.extSearchText）に入れる。
//
// 本体とは 1 行 1 JSON-RPC 2.0（stdin → stdout）で話す。本体の app.* もこちらから呼ぶ（T184）。
// 重い処理（辞書のダウンロード・全件の作り直し・指定のメディアの作り直し）は 1 本の作業スレッドに積んで順に行い、
// 依頼にはすぐ「受け付けた」と返す（JS の Hook を待たせないため。同時に 2 つ走らせて書き込みがぶつからないように）。
//
//   reading/status    {}                         → 状態（辞書の有無・処理中の進み具合・最後に作った日時と件数）
//   reading/start     { texts }                  → 起動時。辞書があり、まだ作っていない（作り方の版が古い）なら全件を作る
//   reading/download  { texts }                  → 辞書を取ってきて、全件を作る
//   reading/rebuild   { texts }                  → 全件を作り直す
//   reading/update    { mediaIds }               → 指定のメディアを作り直す（Hook から）
//   reading/updateQuery { query }                → 検索に合うメディアを作り直す（タグの名前が変わったとき）
//
// texts は終わったときの通知の文言（Native では訳せないので JS が訳して渡す）。

mod dict;
mod kana;
mod reading;

use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

/// 読みの作り方の版。作り方（言い方の組・元にする文字）を変えたら上げる。上がると起動時に全件を作り直す
const ALGO_VERSION: u32 = 1;
/// 本体の検索で 1 回に引く件数（app.media.query の上限）
const PAGE: usize = 500;

type CoreWaiters = Arc<Mutex<HashMap<String, mpsc::Sender<Value>>>>;
static NEXT_CORE_ID: AtomicU64 = AtomicU64::new(1);

/// stdout（本体への応答・依頼・通知は 1 行ずつ混ざらないように書く）と、本体への依頼の応答待ち
struct Io {
    stdout: Mutex<io::Stdout>,
    waiters: CoreWaiters,
}

impl Io {
    fn write(&self, v: &Value) {
        let mut line = serde_json::to_string(v).unwrap_or_default();
        line.push('\n');
        let mut out = self.stdout.lock().unwrap_or_else(|e| e.into_inner());
        let _ = out.write_all(line.as_bytes());
        let _ = out.flush();
    }

    /// 本体の app.* を呼んで応答を待つ。id は本体からの依頼の id と混ざらないよう文字列にする
    fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        let core_id = format!("rs-{}", NEXT_CORE_ID.fetch_add(1, Ordering::Relaxed));
        let key = Value::String(core_id.clone()).to_string();
        let (tx, rx) = mpsc::channel();
        self.waiters.lock().unwrap().insert(key.clone(), tx);
        self.write(&json!({ "jsonrpc": "2.0", "id": core_id, "method": method, "params": params }));
        match rx.recv_timeout(Duration::from_secs(120)) {
            Ok(reply) => match reply.get("error") {
                Some(e) => Err(format!("{method}: {}", e.get("message").and_then(Value::as_str).unwrap_or("error"))),
                None => Ok(reply.get("result").cloned().unwrap_or(Value::Null)),
            },
            Err(_) => {
                self.waiters.lock().unwrap().remove(&key);
                Err(format!("{method}: no_response"))
            }
        }
    }

    fn notify(&self, kind: &str, title: &str, body: &str) {
        if title.is_empty() {
            return;
        }
        self.write(&json!({
            "jsonrpc": "2.0", "method": "notify.post",
            "params": { "type": kind, "title": title, "body": body }
        }));
    }

    fn log(&self, level: &str, message: &str) {
        self.write(&json!({ "jsonrpc": "2.0", "method": "log", "params": { "level": level, "message": message } }));
    }
}

/// 終わったときの通知の文言（JS が訳して渡す。`{count}` は件数に置き換える）
#[derive(Clone, Default)]
struct Texts {
    built_title: String,
    built_body: String,
    failed_title: String,
}

impl Texts {
    fn from(v: &Value) -> Self {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Self { built_title: s("builtTitle"), built_body: s("builtBody"), failed_title: s("failedTitle") }
    }
}

enum Job {
    Download(Texts),
    Full(Texts),
    Ids(Vec<String>),
    Query(String),
}

/// 画面に出す状態（reading/status）
#[derive(Default)]
struct Status {
    /// "idle" / "downloading" / "building" / "updating"
    phase: &'static str,
    done: u64,
    total: u64,
    error: Option<String>,
}

struct Shared {
    io: Arc<Io>,
    data_dir: PathBuf,
    status: Mutex<Status>,
    queue: Mutex<VecDeque<Job>>,
    wake: Condvar,
}

static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();

fn main() {
    let io = Arc::new(Io { stdout: Mutex::new(io::stdout()), waiters: Arc::new(Mutex::new(HashMap::new())) });
    let stdin = io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let req: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("[reading-search] JSON parse error: {e}");
                continue;
            }
        };
        // method の無い行は、こちらから本体へ出した依頼の応答。待っている作業スレッドに渡す
        if req.get("method").is_none() {
            let key = req.get("id").map(|v| v.to_string()).unwrap_or_default();
            if let Some(tx) = io.waiters.lock().unwrap().remove(&key) {
                let _ = tx.send(req);
            }
            continue;
        }
        let id = req.get("id").cloned().unwrap_or(Value::Null);
        let method = req.get("method").and_then(Value::as_str).unwrap_or("").to_string();
        let params = req.get("params").cloned().unwrap_or(Value::Null);
        match method.as_str() {
            "initialize" => {
                let data_dir = PathBuf::from(params.get("dataDir").and_then(Value::as_str).unwrap_or("."));
                let shared = Arc::new(Shared {
                    io: io.clone(),
                    data_dir,
                    status: Mutex::new(Status { phase: "idle", ..Default::default() }),
                    queue: Mutex::new(VecDeque::new()),
                    wake: Condvar::new(),
                });
                if SHARED.set(shared.clone()).is_ok() {
                    thread::spawn(move || worker(shared));
                }
                io.write(&ok(id, json!({ "ok": true })));
            }
            "shutdown" => {
                io.write(&ok(id, Value::Null));
                break;
            }
            _ => {
                let response = match SHARED.get() {
                    Some(shared) => handle(shared, &method, &params).map_or_else(|e| err(id.clone(), &e), |v| ok(id.clone(), v)),
                    None => err(id, "not_initialized"),
                };
                io.write(&response);
            }
        }
    }
}

fn handle(shared: &Arc<Shared>, method: &str, params: &Value) -> Result<Value, String> {
    match method {
        "reading/status" => Ok(status_json(shared)),
        "reading/start" => {
            // 辞書があって、今の作り方でまだ作っていなければ全件を作る
            let has_dict = dict::installed(&shared.data_dir);
            let state = dict::read_state(&shared.data_dir);
            let needs = has_dict && state.built_with.as_deref() != Some(&built_key());
            if needs {
                enqueue(shared, Job::Full(Texts::from(params.get("texts").unwrap_or(&Value::Null))));
            }
            Ok(json!({ "dictionary": has_dict, "building": needs }))
        }
        "reading/download" => {
            if busy_with(shared, "downloading") {
                return Ok(json!({ "queued": false }));
            }
            set_status(shared, |s| { s.error = None; s.phase = "downloading"; s.done = 0; s.total = 0; });
            enqueue(shared, Job::Download(Texts::from(params.get("texts").unwrap_or(&Value::Null))));
            Ok(json!({ "queued": true }))
        }
        "reading/rebuild" => {
            if !dict::installed(&shared.data_dir) {
                return Err("dictionary_missing".into());
            }
            set_status(shared, |s| s.error = None);
            enqueue(shared, Job::Full(Texts::from(params.get("texts").unwrap_or(&Value::Null))));
            Ok(json!({ "queued": true }))
        }
        "reading/update" => {
            let ids: Vec<String> = params
                .get("mediaIds")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                .unwrap_or_default();
            // 辞書が無ければ何もしない（辞書を取ったときに全件を作る）
            if !ids.is_empty() && dict::installed(&shared.data_dir) {
                enqueue(shared, Job::Ids(ids));
            }
            Ok(json!({ "queued": true }))
        }
        "reading/updateQuery" => {
            let q = params.get("query").and_then(Value::as_str).unwrap_or("").to_string();
            if !q.is_empty() && dict::installed(&shared.data_dir) {
                enqueue(shared, Job::Query(q));
            }
            Ok(json!({ "queued": true }))
        }
        other => Err(format!("unknown_method: {other}")),
    }
}

fn built_key() -> String {
    format!("{}#{ALGO_VERSION}", dict::DICT_NAME)
}

fn status_json(shared: &Shared) -> Value {
    let st = shared.status.lock().unwrap();
    let state = dict::read_state(&shared.data_dir);
    let pending = shared.queue.lock().unwrap().len();
    json!({
        "dictionary": dict::installed(&shared.data_dir),
        "dictionaryName": dict::DICT_LABEL,
        "dictionarySize": dict::DICT_SIZE,
        "phase": st.phase,
        "done": st.done,
        "total": st.total,
        "pending": pending,
        "error": st.error,
        "builtAt": state.built_at,
        "builtCount": state.count,
        "upToDate": state.built_with.as_deref() == Some(&built_key()),
    })
}

fn busy_with(shared: &Shared, phase: &str) -> bool {
    shared.status.lock().unwrap().phase == phase
        || shared.queue.lock().unwrap().iter().any(|j| matches!((j, phase), (Job::Download(_), "downloading")))
}

fn set_status(shared: &Shared, f: impl FnOnce(&mut Status)) {
    f(&mut shared.status.lock().unwrap());
}

fn enqueue(shared: &Shared, job: Job) {
    let mut q = shared.queue.lock().unwrap();
    // 全件の作り直しが待っていれば、そのあとの個別の作り直しは要らない
    if matches!(job, Job::Ids(_) | Job::Query(_)) && q.iter().any(|j| matches!(j, Job::Full(_))) {
        return;
    }
    if matches!(job, Job::Full(_)) && q.iter().any(|j| matches!(j, Job::Full(_))) {
        return;
    }
    q.push_back(job);
    shared.wake.notify_one();
}

fn worker(shared: Arc<Shared>) {
    let mut reader: Option<reading::Reader> = None;
    loop {
        let job = {
            let mut q = shared.queue.lock().unwrap();
            while q.is_empty() {
                q = shared.wake.wait(q).unwrap();
            }
            let mut job = q.pop_front().unwrap();
            // 続けて来ている個別の作り直しはまとめて 1 回にする（取り込み中は 1 件ずつ何万件も来る）
            if let Job::Ids(ref mut ids) = job {
                let mut seen: HashSet<String> = ids.iter().cloned().collect();
                while let Some(Job::Ids(_)) = q.front() {
                    if let Some(Job::Ids(more)) = q.pop_front() {
                        for id in more {
                            if seen.insert(id.clone()) {
                                ids.push(id);
                            }
                        }
                    }
                }
            }
            job
        };
        let result = match job {
            Job::Download(texts) => run_download(&shared, &mut reader, &texts),
            Job::Full(texts) => run_full(&shared, &mut reader, &texts),
            Job::Ids(ids) => run_ids(&shared, &mut reader, &ids),
            Job::Query(q) => run_query(&shared, &mut reader, &q),
        };
        if let Err(e) = result {
            shared.io.log("error", &format!("reading-search: {e}"));
            set_status(&shared, |s| s.error = Some(e));
        }
        set_status(&shared, |s| { s.phase = "idle"; s.done = 0; s.total = 0; });
    }
}

/// 辞書を読む（初めて使うときに 1 回だけ）
fn ensure_reader<'a>(shared: &Shared, reader: &'a mut Option<reading::Reader>) -> Result<&'a mut reading::Reader, String> {
    if reader.is_none() {
        *reader = Some(reading::Reader::open(&dict::dict_dir(&shared.data_dir))?);
    }
    Ok(reader.as_mut().unwrap())
}

fn run_download(shared: &Arc<Shared>, reader: &mut Option<reading::Reader>, texts: &Texts) -> Result<(), String> {
    set_status(shared, |s| { s.phase = "downloading"; s.done = 0; s.total = dict::DICT_SIZE; });
    let progress = |done: u64, total: u64| set_status(shared, |s| { s.done = done; s.total = total; });
    if let Err(e) = dict::download(&shared.data_dir, &progress) {
        shared.io.notify("error", &texts.failed_title, &e);
        return Err(e);
    }
    *reader = None;
    run_full(shared, reader, texts)
}

/// ソースの ID → ソースのルート（ソースの上のフォルダを読みに入れないため）
fn source_roots(shared: &Shared) -> Result<HashMap<String, String>, String> {
    let list = shared.io.call("app.source.list", json!({}))?;
    Ok(list
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|s| {
                    let id = s.get("library_id")?.as_str()?.to_string();
                    let root = s.get("relative_root").and_then(Value::as_str).unwrap_or("").to_string();
                    Some((id, root))
                })
                .collect()
        })
        .unwrap_or_default())
}

/// 本体の検索の結果の 1 ページぶんの読みを作って入れる。読みを入れた件数を返す
fn apply_items(shared: &Shared, reader: &mut reading::Reader, roots: &HashMap<String, String>, items: &[Value]) -> Result<u64, String> {
    let mut with_reading = 0;
    for item in items {
        let Some(media_id) = item.get("media_id").and_then(Value::as_str) else { continue };
        let s = |k: &str| item.get(k).and_then(Value::as_str).unwrap_or("");
        let tags: Vec<String> = item
            .get("tags")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default();
        let root = roots.get(s("library_id")).map(String::as_str).unwrap_or("");
        let sources = reading::media_sources(s("filename"), s("relative_path"), root, &tags);
        let text = reading::media_text(reader, &sources);
        if text.is_empty() {
            shared.io.call("app.extSearchText.remove", json!({ "mediaId": media_id }))?;
        } else {
            shared.io.call("app.extSearchText.add", json!({ "mediaId": media_id, "text": text }))?;
            with_reading += 1;
        }
    }
    Ok(with_reading)
}

fn query_page(shared: &Shared, query: &str, offset: usize, ids: Option<&[String]>) -> Result<(Vec<Value>, u64), String> {
    let mut params = json!({
        "query": query, "includeAbsent": true, "limit": PAGE, "offset": offset,
        "sort": "imported_at", "order": "asc", "withTags": true,
    });
    if let Some(ids) = ids {
        params["mediaIds"] = json!(ids);
        params["offset"] = json!(0);
    }
    let r = shared.io.call("app.media.query", params)?;
    let items = r.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
    let total = r.get("total").and_then(Value::as_u64).unwrap_or(0);
    Ok((items, total))
}

fn run_full(shared: &Arc<Shared>, reader: &mut Option<reading::Reader>, texts: &Texts) -> Result<(), String> {
    let result = (|| -> Result<u64, String> {
        let reader = ensure_reader(shared, reader)?;
        let roots = source_roots(shared)?;
        set_status(shared, |s| { s.phase = "building"; s.done = 0; s.total = 0; });
        let mut offset = 0;
        let mut count = 0;
        loop {
            let (items, total) = query_page(shared, "", offset, None)?;
            if items.is_empty() {
                break;
            }
            count += apply_items(shared, reader, &roots, &items)?;
            offset += items.len();
            set_status(shared, |s| { s.done = offset as u64; s.total = total.max(offset as u64); });
        }
        Ok(count)
    })();
    match result {
        Ok(count) => {
            dict::write_state(&shared.data_dir, &dict::State {
                built_with: Some(built_key()),
                built_at: Some(dict::now_secs()),
                count: Some(count),
            })?;
            shared.io.notify("success", &texts.built_title, &texts.built_body.replace("{count}", &count.to_string()));
            Ok(())
        }
        Err(e) => {
            shared.io.notify("error", &texts.failed_title, &e);
            Err(e)
        }
    }
}

fn run_ids(shared: &Arc<Shared>, reader: &mut Option<reading::Reader>, ids: &[String]) -> Result<(), String> {
    let reader = ensure_reader(shared, reader)?;
    let roots = source_roots(shared)?;
    set_status(shared, |s| { s.phase = "updating"; s.done = 0; s.total = ids.len() as u64; });
    for (n, chunk) in ids.chunks(PAGE).enumerate() {
        let (items, _) = query_page(shared, "", 0, Some(chunk))?;
        apply_items(shared, reader, &roots, &items)?;
        set_status(shared, |s| s.done = ((n + 1) * PAGE).min(ids.len()) as u64);
    }
    Ok(())
}

fn run_query(shared: &Arc<Shared>, reader: &mut Option<reading::Reader>, query: &str) -> Result<(), String> {
    let reader = ensure_reader(shared, reader)?;
    let roots = source_roots(shared)?;
    set_status(shared, |s| { s.phase = "updating"; s.done = 0; s.total = 0; });
    let mut offset = 0;
    loop {
        let (items, total) = query_page(shared, query, offset, None)?;
        if items.is_empty() {
            break;
        }
        apply_items(shared, reader, &roots, &items)?;
        offset += items.len();
        set_status(shared, |s| { s.done = offset as u64; s.total = total.max(offset as u64); });
    }
    Ok(())
}

fn ok(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn err(id: Value, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32003, "message": message } })
}
