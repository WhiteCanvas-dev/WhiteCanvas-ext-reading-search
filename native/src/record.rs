// 読みを入れたメディアの記録（T387）。
//
// 本体には「どのメディアに読みがあるか」を尋ねる口が無いので、読みを入れた・外したメディアの ID を
// Extension のデータのフォルダ（ext-data/reading-search/）に覚えておく。「読みが無いものだけ作る」はこれを見て、
// 記録にあるメディアを飛ばす。
//
// ファイルは 1 行 1 件の追記の形（`+<ID>` = 入れた / `-<ID>` = 外した）。取り込み中は 1.5 秒ごとに数件ずつ
// 変わるので、毎回 28 万件ぶんを書き直さずに足すだけにする。読むときは頭から順に当てはめる。
// 行が実際の件数よりずっと多くなったら、今の中身だけで書き直す（compact）。
//
// 外すと本体は読みを消すが、このファイルは残る（データのフォルダは外しても消えない）。そのずれは
// main.rs の確かめ（記録にあるメディアを読みで探す）で見つけて、全件を作り直す。

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

const FILE_NAME: &str = "readings.log";

pub struct Record {
    path: PathBuf,
    ids: HashSet<String>,
    /// ファイルの行の数（書き直すかを決めるため）
    lines: usize,
    /// まだファイルに書いていない行
    unsaved: Vec<String>,
}

impl Record {
    /// ファイルを読む。無い・読めないときは空（「読みが無いものだけ作る」が全部を見るだけで、壊れはしない）
    pub fn load(data_dir: &Path) -> Self {
        let path = data_dir.join(FILE_NAME);
        let mut ids = HashSet::new();
        let mut lines = 0;
        if let Ok(f) = File::open(&path) {
            for line in BufReader::new(f).lines().map_while(Result::ok) {
                lines += 1;
                if let Some(id) = line.strip_prefix('+') {
                    ids.insert(id.to_string());
                } else if let Some(id) = line.strip_prefix('-') {
                    ids.remove(id);
                }
            }
        }
        Self { path, ids, lines, unsaved: Vec::new() }
    }

    pub fn contains(&self, id: &str) -> bool {
        self.ids.contains(id)
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// 確かめに使う ID をいくつか（どれでもよい）
    pub fn sample(&self, n: usize) -> Vec<String> {
        self.ids.iter().take(n).cloned().collect()
    }

    pub fn add(&mut self, id: &str) {
        if self.ids.insert(id.to_string()) {
            self.unsaved.push(format!("+{id}"));
        }
    }

    pub fn remove(&mut self, id: &str) {
        if self.ids.remove(id) {
            self.unsaved.push(format!("-{id}"));
        }
    }

    /// 全部を忘れる（全件を作り直す前）。ファイルも空にする
    pub fn clear(&mut self) -> Result<(), String> {
        self.ids.clear();
        self.unsaved.clear();
        self.lines = 0;
        write_all(&self.path, "")
    }

    /// まだ書いていない行をファイルに足す。行が増えすぎていたら今の中身で書き直す
    pub fn save(&mut self) -> Result<(), String> {
        if self.unsaved.is_empty() {
            return Ok(());
        }
        if self.lines + self.unsaved.len() > self.ids.len() * 2 + 10_000 {
            return self.compact();
        }
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
        }
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(|e| format!("open {}: {e}", self.path.display()))?;
        let mut buf = self.unsaved.join("\n");
        buf.push('\n');
        f.write_all(buf.as_bytes()).map_err(|e| format!("write {}: {e}", self.path.display()))?;
        self.lines += self.unsaved.len();
        self.unsaved.clear();
        Ok(())
    }

    /// 今の中身だけでファイルを書き直す
    pub fn compact(&mut self) -> Result<(), String> {
        let mut buf = String::with_capacity(self.ids.len() * 40);
        for id in &self.ids {
            buf.push('+');
            buf.push_str(id);
            buf.push('\n');
        }
        write_all(&self.path, &buf)?;
        self.lines = self.ids.len();
        self.unsaved.clear();
        Ok(())
    }
}

/// 一時ファイルに書いてから置き換える（途中で止まっても前のファイルが壊れないように）
fn write_all(path: &Path, content: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    }
    let tmp = path.with_extension("log.tmp");
    fs::write(&tmp, content).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|e| format!("rename {}: {e}", path.display()))
}

/// 記録にある読みの中から、そのメディアを読みで探すときの言葉を選ぶ。
/// 名前・パス・タグにそのまま含まれる言葉では、読みが消えていても当たってしまうので使わない。
/// 全文検索は 3 文字ずつで引くので 3 文字以上の英字（ローマ字の形）から、長いものを選ぶ
pub fn probe_term(reading_text: &str, raw: &str) -> Option<String> {
    let raw = raw.to_lowercase();
    reading_text
        .split(' ')
        .filter(|w| w.chars().count() >= 3 && w.chars().all(|c| c.is_ascii_lowercase()))
        .filter(|w| !raw.contains(*w))
        .max_by_key(|w| w.len())
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("reading-search-record-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn 足す外すを書いて読み直せる() {
        let d = temp_dir("roundtrip");
        let mut r = Record::load(&d);
        assert_eq!(r.len(), 0);
        r.add("a");
        r.add("b");
        r.add("a");
        r.save().unwrap();
        r.remove("a");
        r.add("c");
        r.save().unwrap();
        let r2 = Record::load(&d);
        assert!(!r2.contains("a"));
        assert!(r2.contains("b"));
        assert!(r2.contains("c"));
        assert_eq!(r2.len(), 2);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn 空にすると読み直しても空() {
        let d = temp_dir("clear");
        let mut r = Record::load(&d);
        r.add("a");
        r.save().unwrap();
        r.clear().unwrap();
        r.add("b");
        r.save().unwrap();
        let r2 = Record::load(&d);
        assert!(!r2.contains("a"));
        assert!(r2.contains("b"));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn 書き直しても中身は同じ() {
        let d = temp_dir("compact");
        let mut r = Record::load(&d);
        for i in 0..100 {
            r.add(&format!("m{i}"));
            r.save().unwrap();
            r.remove(&format!("m{i}"));
            r.save().unwrap();
        }
        r.add("keep");
        r.compact().unwrap();
        let text = fs::read_to_string(d.join(FILE_NAME)).unwrap();
        assert_eq!(text, "+keep\n");
        assert!(Record::load(&d).contains("keep"));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn 探す言葉は名前に無いローマ字の長いもの() {
        let t = probe_term("ねこのいちにち ネコノイチニチ nekonoichinichi nekonoitiniti", "写真/猫の一日.png");
        assert_eq!(t.as_deref(), Some("nekonoichinichi"));
        // 名前にローマ字がそのまま入っていれば使わない
        let t = probe_term("ネコ neko", "ねこ neko.png");
        assert_eq!(t, None);
        // 3 文字に満たないものは使わない
        assert_eq!(probe_term("ネ ne", "ね"), None);
    }
}
