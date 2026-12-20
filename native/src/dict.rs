// 読みの辞書（lindera の IPADIC）を取ってきて置く・作った記録を残す。
//
// 辞書は .wce に入れない（展開すると約 47MB。2026-12-19 にユーザーと決めた）。初めて使うときに
// lindera の GitHub Release から取り、配布元の SHA-256 と比べてから、Extension のデータの置き場
// （<profile>/ext-data/reading-search/。Extension を入れ直しても消えない）に展開する。

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// 辞書の版。lindera の crate と同じ版の辞書でないと読めないので、crate を上げるときは一緒に上げる
pub const DICT_NAME: &str = "lindera-ipadic-7.4.2";
/// 画面に出す辞書の名前
pub const DICT_LABEL: &str = "IPADIC 2.7.0 (lindera 7.4.2)";
const DICT_URL: &str = "https://github.com/lindera/lindera/releases/download/v7.4.2/lindera-ipadic-7.4.2.zip";
/// 配布元（GitHub の Release）の digest と同じ値
const DICT_SHA256: &str = "351e03fb1b03381e61c44166dfb1b6b496c016a69d8c261b2cfe19d3a30b6446";
pub const DICT_SIZE: u64 = 10_519_913;
/// zip の中の辞書のフォルダ
const ZIP_ROOT: &str = "lindera-ipadic/";
/// 受信が何も届かないまま待つ長さ（回線が止まったまま「取っている途中」にならないように）
const IDLE_TIMEOUT: Duration = Duration::from_secs(60);

pub fn dict_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("dict").join(DICT_NAME)
}

/// 辞書が置いてあるか（展開を終えたときだけ metadata.json ができる）
pub fn installed(data_dir: &Path) -> bool {
    dict_dir(data_dir).join("metadata.json").is_file()
}

/// 全件を作った記録
#[derive(Serialize, Deserialize, Default)]
pub struct State {
    /// どの辞書・どの作り方で作ったか（`<辞書>#<作り方の版>`）。違えば起動時に作り直す
    #[serde(rename = "builtWith")]
    pub built_with: Option<String>,
    /// 作り終えた日時（UNIX 時間・秒）
    #[serde(rename = "builtAt")]
    pub built_at: Option<u64>,
    /// 読みを入れたメディアの数
    pub count: Option<u64>,
    /// 読みを入れたメディアの記録（record.rs）を、全件を作ったときから付けているか（T387）。
    /// 0.1.0 で作った読みには記録が無いので、起動時に 1 度だけ全件を作り直して記録を作る
    #[serde(default)]
    pub recorded: bool,
}

fn state_path(data_dir: &Path) -> PathBuf {
    data_dir.join("state.json")
}

pub fn read_state(data_dir: &Path) -> State {
    std::fs::read_to_string(state_path(data_dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn write_state(data_dir: &Path, state: &State) -> Result<(), String> {
    std::fs::create_dir_all(data_dir).map_err(|e| format!("create {}: {e}", data_dir.display()))?;
    let json = serde_json::to_string_pretty(state).map_err(|e| e.to_string())?;
    std::fs::write(state_path(data_dir), json).map_err(|e| format!("write state: {e}"))
}

pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// 辞書を取ってきて展開する。途中で失敗したら途中のものは消す（次に押したときに初めからやり直せるように）
pub fn download(data_dir: &Path, progress: &impl Fn(u64, u64)) -> Result<(), String> {
    let base = data_dir.join("dict");
    std::fs::create_dir_all(&base).map_err(|e| format!("create {}: {e}", base.display()))?;
    let part = base.join(format!("{DICT_NAME}.zip.part"));
    let staging = base.join(format!("{DICT_NAME}.extracting"));
    let result = (|| -> Result<(), String> {
        fetch(&part, progress)?;
        if staging.exists() {
            std::fs::remove_dir_all(&staging).map_err(|e| format!("remove {}: {e}", staging.display()))?;
        }
        extract(&part, &staging)?;
        let dest = dict_dir(data_dir);
        if dest.exists() {
            std::fs::remove_dir_all(&dest).map_err(|e| format!("remove {}: {e}", dest.display()))?;
        }
        std::fs::rename(&staging, &dest).map_err(|e| format!("rename {}: {e}", dest.display()))?;
        Ok(())
    })();
    let _ = std::fs::remove_file(&part);
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    result
}

fn fetch(part: &Path, progress: &impl Fn(u64, u64)) -> Result<(), String> {
    let config = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_global(None)
        .timeout_recv_response(Some(IDLE_TIMEOUT))
        .timeout_per_read(Some(IDLE_TIMEOUT))
        .user_agent("WhiteCanvas-reading-search")
        .build();
    let agent: ureq::Agent = config.into();
    let mut resp = agent.get(DICT_URL).call().map_err(|e| format!("download_failed: {e}"))?;
    let mut reader = resp.body_mut().with_config().limit(DICT_SIZE * 2).reader();
    let mut file = std::fs::File::create(part).map_err(|e| format!("create {}: {e}", part.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    let mut done = 0u64;
    let mut last = Instant::now();
    progress(0, DICT_SIZE);
    loop {
        let n = reader.read(&mut buf).map_err(|e| format!("download_failed: {e}"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| format!("write {}: {e}", part.display()))?;
        hasher.update(&buf[..n]);
        done += n as u64;
        if last.elapsed() >= Duration::from_millis(200) {
            progress(done, DICT_SIZE);
            last = Instant::now();
        }
    }
    file.flush().map_err(|e| format!("write {}: {e}", part.display()))?;
    progress(done, DICT_SIZE);
    let got: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if got != DICT_SHA256 {
        return Err(format!("sha256_mismatch: {got}"));
    }
    Ok(())
}

/// zip の lindera-ipadic/ の中のファイルだけを、フォルダを作らずに staging に出す
fn extract(zip_path: &Path, staging: &Path) -> Result<(), String> {
    let file = std::fs::File::open(zip_path).map_err(|e| format!("open {}: {e}", zip_path.display()))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("archive_invalid: {e}"))?;
    std::fs::create_dir_all(staging).map_err(|e| format!("create {}: {e}", staging.display()))?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| format!("archive_invalid: {e}"))?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().replace('\\', "/");
        let Some(rest) = name.strip_prefix(ZIP_ROOT) else { continue };
        // 下にフォルダは無い。名前に区切りや .. があるものは置かない（展開先の外に書かないように）
        if rest.is_empty() || rest.contains('/') || rest.contains("..") {
            continue;
        }
        let dest = staging.join(rest);
        let mut out = std::fs::File::create(&dest).map_err(|e| format!("create {}: {e}", dest.display()))?;
        std::io::copy(&mut entry, &mut out).map_err(|e| format!("extract {rest}: {e}"))?;
    }
    if !staging.join("metadata.json").is_file() {
        return Err("archive_invalid: metadata.json がありません".into());
    }
    Ok(())
}
