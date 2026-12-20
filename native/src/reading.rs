// 文字（名前・フォルダ名・タグ）から、全文検索に入れる読みの言い方の組を作る。
//
// 読みは形態素解析（lindera + IPADIC）で語に分け、IPADIC の「読み」（素性の 8 番目。カタカナ）から作る。
// 1 つの文字について、ひらがな・カタカナ・ヘボン式・訓令式（ー のある語は伸ばさない形も）を作り、
// 元の文字と同じもの（ひらがなだけの名前のひらがな形など）は省く（元の文字はもともと全文検索に入っているため）。

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::Path;

use lindera::dictionary::load_dictionary;
use lindera::mode::Mode;
use lindera::segmenter::Segmenter;

use crate::kana::{self, LongVowel, System};

/// IPADIC の素性のうち「読み」の位置（品詞,品詞細分類1,2,3,活用型,活用形,原形,読み,発音）
const READING_FIELD: usize = 7;

pub struct Reader {
    segmenter: Segmenter,
    /// 同じ文字（フォルダ名・タグは何万件にも付く）を何度も解析しない
    cache: HashMap<String, Vec<String>>,
}

/// 覚えておく文字の数の上限。超えたら捨てて作り直す（数十万種類の名前で膨らみ続けないように）
const CACHE_LIMIT: usize = 50_000;

impl Reader {
    pub fn open(dict_dir: &Path) -> Result<Self, String> {
        let path = dict_dir.to_string_lossy().to_string();
        let dictionary = load_dictionary(&path).map_err(|e| format!("dictionary_invalid: {e}"))?;
        Ok(Self { segmenter: Segmenter::new(Mode::Normal, dictionary, None), cache: HashMap::new() })
    }

    /// 1 つの文字の読みの言い方。日本語を含まなければ空
    pub fn variants(&mut self, source: &str) -> Vec<String> {
        if !kana::has_japanese(source) {
            return Vec::new();
        }
        if let Some(v) = self.cache.get(source) {
            return v.clone();
        }
        // 全角英数字・半角カナを普通の形にしてから解析する（ＪＫ → JK・ｶﾅ → カナ）
        let hira = self.hiragana(&kana::normalize_width(source));
        let v = expand(source, &hira);
        if self.cache.len() >= CACHE_LIMIT {
            self.cache.clear();
        }
        self.cache.insert(source.to_string(), v.clone());
        v
    }

    /// 文字の読みをひらがなで。読みの分からない語（辞書に無い漢字）はそのまま残す
    fn hiragana(&self, source: &str) -> String {
        let tokens = match self.segmenter.segment(Cow::Borrowed(source)) {
            Ok(t) => t,
            // 解析できないときは、かなの部分だけでも使う
            Err(_) => return kana::to_hiragana(source),
        };
        let mut out = String::with_capacity(source.len() * 2);
        let mut pos = 0;
        for mut token in tokens {
            // 語のあいだの空白は解析で落ちるので、元の文字で間が空いていたら区切りを入れる
            if token.byte_start > pos {
                out.push(' ');
            }
            pos = token.byte_end;
            let surface = token.surface.to_string();
            let reading = token
                .get_detail(READING_FIELD)
                .filter(|r| *r != "*" && kana::is_all_kana(r))
                .map(str::to_string);
            match reading {
                Some(r) if kana::has_japanese(&surface) => out.push_str(&kana::to_hiragana(&r)),
                _ if kana::is_all_kana(&surface) => out.push_str(&kana::to_hiragana(&surface)),
                // 英数字・記号・読みの分からない漢字はそのまま（英字は小文字にそろえる）
                _ => out.push_str(&surface.to_lowercase()),
            }
        }
        out
    }
}

/// ひらがなの読みから、全文検索に入れる言い方を作る（重複と元の文字と同じものは省く）
pub fn expand(source: &str, hira: &str) -> Vec<String> {
    let hira = kana::collapse_spaces(hira);
    let mut list: Vec<String> = Vec::new();
    let mut push = |s: String| {
        let s = kana::collapse_spaces(&s);
        if !s.is_empty() && s != source && !list.contains(&s) {
            list.push(s);
        }
    };
    push(hira.clone());
    push(kana::to_katakana(&hira));
    let longs: &[LongVowel] = if hira.contains('ー') { &[LongVowel::Repeat, LongVowel::Drop] } else { &[LongVowel::Repeat] };
    for &long in longs {
        push(kana::to_romaji(&hira, System::Hepburn, long));
        push(kana::to_romaji(&hira, System::Kunrei, long));
    }
    // 読みの取れない漢字だけの文字は、ひらがな・カタカナの形が元と同じになり、ローマ字は空になるので、ここで空になる
    list
}

/// 1 件のメディアの文字（名前・フォルダ名・タグ）から、全文検索に入れる 1 つの文章を作る。日本語が無ければ空
pub fn media_text(reader: &mut Reader, sources: &[String]) -> String {
    let mut all: Vec<String> = Vec::new();
    for s in sources {
        for v in reader.variants(s) {
            if !all.contains(&v) {
                all.push(v);
            }
        }
    }
    all.join(" ")
}

/// メディアの読みの元になる文字: 名前（拡張子を除く）・ソースの中のフォルダの名前（1 つずつ）・タグの名前
pub fn media_sources(filename: &str, relative_path: &str, relative_root: &str, tags: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let stem = match filename.rfind('.') {
        Some(i) if i > 0 => &filename[..i],
        _ => filename,
    };
    out.push(stem.to_string());
    // ソースのルートより上のフォルダはそのソースの全部に付いてしまうので使わない
    let rel = relative_path.replace('\\', "/");
    let root = relative_root.replace('\\', "/");
    let root = root.trim_matches('/');
    let below = if !root.is_empty() && (rel == root || rel.starts_with(&format!("{root}/"))) {
        rel[root.len()..].trim_start_matches('/').to_string()
    } else {
        rel.clone()
    };
    let mut segs: Vec<&str> = below.split('/').filter(|s| !s.is_empty()).collect();
    segs.pop(); // ファイル名（書庫の中の子は書庫のパスなので、書庫の名前も落ちる。書庫の名前は書庫自身の名前で入る）
    for s in segs {
        if !out.iter().any(|o| o == s) {
            out.push(s.to_string());
        }
    }
    for t in tags {
        if !out.iter().any(|o| o == t) {
            out.push(t.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 言い方を作り元と同じものを省く() {
        let v = expand("猫の一日", "ねこのいちにち");
        assert_eq!(v, vec!["ねこのいちにち", "ネコノイチニチ", "nekonoichinichi", "nekonoitiniti"]);
        // ひらがなだけの名前は、ひらがなの形を入れない
        let v = expand("ねこ", "ねこ");
        assert_eq!(v, vec!["ネコ", "neko"]);
    }

    #[test]
    fn 長音は伸ばさない形も作る() {
        let v = expand("ラーメン", "らーめん");
        assert_eq!(v, vec!["らーめん", "raamen", "ramen"]);
    }

    #[test]
    fn 読みの元はルートより下のフォルダ() {
        let s = media_sources("猫.png", "写真\\動物\\猫.png", "写真", &["かわいい".to_string()]);
        assert_eq!(s, vec!["猫", "動物", "かわいい"]);
        let s = media_sources("a.jpg", "a.jpg", "", &[]);
        assert_eq!(s, vec!["a"]);
    }

    /// 本物の辞書で確かめる（辞書のある場所を WC_READING_DICT に入れたときだけ）
    #[test]
    fn 辞書で読みを作る() {
        let Ok(dir) = std::env::var("WC_READING_DICT") else { return };
        let mut r = Reader::open(Path::new(&dir)).unwrap();
        let v = r.variants("猫の一日");
        assert!(v.contains(&"ねこのいちにち".to_string()), "{v:?}");
        assert!(v.contains(&"nekonoitiniti".to_string()), "{v:?}");
        assert!(v.contains(&"nekonoichinichi".to_string()), "{v:?}");
        assert!(v.contains(&"ネコノイチニチ".to_string()), "{v:?}");
        let v = r.variants("東京タワー");
        assert!(v.contains(&"toukyoutawaa".to_string()), "{v:?}");
        assert!(v.contains(&"toukyoutawa".to_string()), "{v:?}");
        assert!(r.variants("00012-1234").is_empty());
        // 辞書に無いカタカナ語（未知語）も、かなをそのまま読みにする
        let v = r.variants("ルフィ");
        assert_eq!(v, vec!["るふぃ", "rufi"], "{v:?}");
    }
}
