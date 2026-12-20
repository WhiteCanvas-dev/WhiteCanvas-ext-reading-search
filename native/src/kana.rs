// かなの変換（ひらがな ⇔ カタカナ・ひらがな → ローマ字）。
//
// ローマ字はヘボン式（shi / chi / tsu / fu / ji）と訓令式（si / ti / tu / hu / zi）の 2 つを作る。
// 混ぜた打ち方（shitu など）は当てない（2026-12-19 にユーザーと決めた。語ごとに丸ごと持つ）。
// 決めたこと:
//   - ん は n（n' や m にしない）。は・へ（助詞）は読みのまま ha / he
//   - を はヘボン式 o・訓令式 wo（訓令式の側は、かな入力で打つ wo でも当たるようにした）
//   - 長音の ー は「母音を重ねる形（raamen）」と「伸ばさない形（ramen）」の両方を作る
//   - っ は次の子音を重ねる（ヘボン式の ch の前だけ t: matcha）

/// 日本語（かな・漢字・半角カナ）を含むか
pub fn has_japanese(s: &str) -> bool {
    s.chars().any(is_japanese_char)
}

pub fn is_japanese_char(c: char) -> bool {
    matches!(c as u32,
        0x3041..=0x309F      // ひらがな
        | 0x30A0..=0x30FF    // カタカナ（ー を含む）
        | 0x3400..=0x4DBF    // 漢字（拡張 A）
        | 0x4E00..=0x9FFF    // 漢字
        | 0xF900..=0xFAFF    // 互換漢字
        | 0xFF66..=0xFF9F    // 半角カナ
        | 0x3005             // 々
    )
}

/// 全角の英数字・記号を半角に、半角カナを全角にする（ファイル名に混ざる全角の ＪＫ・半角の ｶﾅ を同じに扱うため）
pub fn normalize_width(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let u = c as u32;
        match u {
            // 全角の ！〜～ → 半角
            0xFF01..=0xFF5E => out.push(char::from_u32(u - 0xFEE0).unwrap_or(c)),
            0x3000 => out.push(' '),
            // 半角カナの濁点・半濁点は、直前の字にまとめる
            0xFF9E | 0xFF9F => {
                let mark = if u == 0xFF9E { 1 } else { 2 };
                match out.pop() {
                    Some(prev) => out.push(with_voicing(prev, mark)),
                    None => {}
                }
            }
            0xFF61..=0xFF9D => out.push(halfwidth_kana(c)),
            _ => out.push(c),
        }
    }
    out
}

fn halfwidth_kana(c: char) -> char {
    const TABLE: &str = "。「」、・ヲァィゥェォャュョッーアイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワン";
    let i = (c as u32 - 0xFF61) as usize;
    TABLE.chars().nth(i).unwrap_or(c)
}

/// 濁点（1）・半濁点（2）を付けた字。付けられなければそのまま
fn with_voicing(c: char, mark: u32) -> char {
    const VOICED: [(char, char); 21] = [
        ('カ', 'ガ'), ('キ', 'ギ'), ('ク', 'グ'), ('ケ', 'ゲ'), ('コ', 'ゴ'),
        ('サ', 'ザ'), ('シ', 'ジ'), ('ス', 'ズ'), ('セ', 'ゼ'), ('ソ', 'ゾ'),
        ('タ', 'ダ'), ('チ', 'ヂ'), ('ツ', 'ヅ'), ('テ', 'デ'), ('ト', 'ド'),
        ('ハ', 'バ'), ('ヒ', 'ビ'), ('フ', 'ブ'), ('ヘ', 'ベ'), ('ホ', 'ボ'),
        ('ウ', 'ヴ'),
    ];
    const SEMI: [(char, char); 5] = [('ハ', 'パ'), ('ヒ', 'ピ'), ('フ', 'プ'), ('ヘ', 'ペ'), ('ホ', 'ポ')];
    let table: &[(char, char)] = if mark == 1 { &VOICED } else { &SEMI };
    table.iter().find(|(from, _)| *from == c).map_or(c, |(_, to)| *to)
}

/// かな（ひらがな・カタカナ・長音）だけでできているか
pub fn is_all_kana(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| matches!(c as u32, 0x3041..=0x309F | 0x30A1..=0x30FA | 0x30FC))
}

/// カタカナをひらがなにする（ほかの文字はそのまま）
pub fn to_hiragana(s: &str) -> String {
    s.chars()
        .map(|c| match c as u32 {
            0x30A1..=0x30F6 => char::from_u32(c as u32 - 0x60).unwrap_or(c),
            _ => c,
        })
        .collect()
}

/// ひらがなをカタカナにする（ほかの文字はそのまま）
pub fn to_katakana(s: &str) -> String {
    s.chars()
        .map(|c| match c as u32 {
            0x3041..=0x3096 => char::from_u32(c as u32 + 0x60).unwrap_or(c),
            _ => c,
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum System {
    Hepburn,
    Kunrei,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LongVowel {
    /// ー を直前の母音を重ねて書く（らーめん → raamen）
    Repeat,
    /// ー を書かない（らーめん → ramen）
    Drop,
}

/// 1 文字のかな → (ヘボン式, 訓令式)
fn base(c: char) -> Option<(&'static str, &'static str)> {
    Some(match c {
        'あ' => ("a", "a"), 'い' => ("i", "i"), 'う' => ("u", "u"), 'え' => ("e", "e"), 'お' => ("o", "o"),
        'か' => ("ka", "ka"), 'き' => ("ki", "ki"), 'く' => ("ku", "ku"), 'け' => ("ke", "ke"), 'こ' => ("ko", "ko"),
        'が' => ("ga", "ga"), 'ぎ' => ("gi", "gi"), 'ぐ' => ("gu", "gu"), 'げ' => ("ge", "ge"), 'ご' => ("go", "go"),
        'さ' => ("sa", "sa"), 'し' => ("shi", "si"), 'す' => ("su", "su"), 'せ' => ("se", "se"), 'そ' => ("so", "so"),
        'ざ' => ("za", "za"), 'じ' => ("ji", "zi"), 'ず' => ("zu", "zu"), 'ぜ' => ("ze", "ze"), 'ぞ' => ("zo", "zo"),
        'た' => ("ta", "ta"), 'ち' => ("chi", "ti"), 'つ' => ("tsu", "tu"), 'て' => ("te", "te"), 'と' => ("to", "to"),
        'だ' => ("da", "da"), 'ぢ' => ("ji", "zi"), 'づ' => ("zu", "zu"), 'で' => ("de", "de"), 'ど' => ("do", "do"),
        'な' => ("na", "na"), 'に' => ("ni", "ni"), 'ぬ' => ("nu", "nu"), 'ね' => ("ne", "ne"), 'の' => ("no", "no"),
        'は' => ("ha", "ha"), 'ひ' => ("hi", "hi"), 'ふ' => ("fu", "hu"), 'へ' => ("he", "he"), 'ほ' => ("ho", "ho"),
        'ば' => ("ba", "ba"), 'び' => ("bi", "bi"), 'ぶ' => ("bu", "bu"), 'べ' => ("be", "be"), 'ぼ' => ("bo", "bo"),
        'ぱ' => ("pa", "pa"), 'ぴ' => ("pi", "pi"), 'ぷ' => ("pu", "pu"), 'ぺ' => ("pe", "pe"), 'ぽ' => ("po", "po"),
        'ま' => ("ma", "ma"), 'み' => ("mi", "mi"), 'む' => ("mu", "mu"), 'め' => ("me", "me"), 'も' => ("mo", "mo"),
        'や' => ("ya", "ya"), 'ゆ' => ("yu", "yu"), 'よ' => ("yo", "yo"),
        'ら' => ("ra", "ra"), 'り' => ("ri", "ri"), 'る' => ("ru", "ru"), 'れ' => ("re", "re"), 'ろ' => ("ro", "ro"),
        'わ' => ("wa", "wa"), 'ゐ' => ("i", "i"), 'ゑ' => ("e", "e"), 'を' => ("o", "wo"), 'ん' => ("n", "n"),
        'ゔ' => ("vu", "vu"),
        // 小さい字が単独で出たとき（前の字と組にならなかったとき）
        'ぁ' => ("a", "a"), 'ぃ' => ("i", "i"), 'ぅ' => ("u", "u"), 'ぇ' => ("e", "e"), 'ぉ' => ("o", "o"),
        'ゃ' => ("ya", "ya"), 'ゅ' => ("yu", "yu"), 'ょ' => ("yo", "yo"), 'ゎ' => ("wa", "wa"),
        'ゕ' => ("ka", "ka"), 'ゖ' => ("ke", "ke"),
        _ => return None,
    })
}

/// い段の字 + ゃゅょ の頭（ヘボン式, 訓令式）
fn yoon_stem(c: char) -> Option<(&'static str, &'static str)> {
    Some(match c {
        'き' => ("ky", "ky"), 'ぎ' => ("gy", "gy"),
        'し' => ("sh", "sy"), 'じ' => ("j", "zy"),
        'ち' => ("ch", "ty"), 'ぢ' => ("j", "zy"),
        'に' => ("ny", "ny"), 'ひ' => ("hy", "hy"), 'び' => ("by", "by"), 'ぴ' => ("py", "py"),
        'み' => ("my", "my"), 'り' => ("ry", "ry"),
        _ => return None,
    })
}

fn small_vowel(c: char) -> Option<char> {
    Some(match c {
        'ぁ' => 'a', 'ぃ' => 'i', 'ぅ' => 'u', 'ぇ' => 'e', 'ぉ' => 'o',
        'ゃ' => 'a', 'ゅ' => 'u', 'ょ' => 'o',
        _ => return None,
    })
}

/// 外来語の組（ふぁ・てぃ・しぇ・でゅ など）。両方の式で同じものは同じ字。
/// small は後ろの小さい字（ぁぃぅぇぉ・ゅ）
fn extended(c: char, small: char) -> Option<(String, String)> {
    let pair = |h: &str, k: &str| Some((h.to_string(), k.to_string()));
    if small == 'ゅ' {
        return match c {
            'て' => pair("tyu", "tyu"),
            'で' => pair("dyu", "dyu"),
            'ふ' => pair("fyu", "fyu"),
            _ => None,
        };
    }
    let v = small_vowel(small)?;
    match (c, v) {
        ('ふ', 'a' | 'i' | 'e' | 'o') => pair(&format!("f{v}"), &format!("f{v}")),
        ('し', 'e') => pair("she", "sye"),
        ('じ', 'e') => pair("je", "zye"),
        ('ち', 'e') => pair("che", "tye"),
        ('て', 'i') => pair("ti", "ti"),
        ('で', 'i') => pair("di", "di"),
        ('と', 'u') => pair("tu", "tu"),
        ('ど', 'u') => pair("du", "du"),
        ('つ', 'a' | 'i' | 'e' | 'o') => pair(&format!("ts{v}"), &format!("ts{v}")),
        ('う', 'i' | 'e' | 'o') => pair(&format!("w{v}"), &format!("w{v}")),
        ('ゔ', 'a' | 'i' | 'e' | 'o') => pair(&format!("v{v}"), &format!("v{v}")),
        ('く', 'a' | 'i' | 'e' | 'o') => pair(&format!("kw{v}"), &format!("kw{v}")),
        ('ぐ', 'a' | 'i' | 'e' | 'o') => pair(&format!("gw{v}"), &format!("gw{v}")),
        _ => None,
    }
}

/// ひらがな（と英数字）をローマ字にする。英数字は小文字にしてそのまま、それ以外（漢字・記号・空白）は区切りの空白にする
pub fn to_romaji(hira: &str, system: System, long: LongVowel) -> String {
    let chars: Vec<char> = hira.chars().collect();
    let mut out = String::with_capacity(hira.len());
    let mut sokuon = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == 'っ' {
            sokuon = true;
            i += 1;
            continue;
        }
        if c == 'ー' {
            if long == LongVowel::Repeat {
                if let Some(v) = out.chars().last().filter(|v| "aiueo".contains(*v)) {
                    out.push(v);
                }
            }
            i += 1;
            continue;
        }
        // 2 字の組（きゃ・ふぁ など）を先に見る
        let mut syllable: Option<String> = None;
        let mut used = 1;
        if let Some(&next) = chars.get(i + 1) {
            if let Some(v) = small_vowel(next) {
                let yoon = if matches!(next, 'ゃ' | 'ゅ' | 'ょ') { yoon_stem(c) } else { None };
                if let Some((h, k)) = yoon {
                    let stem = if system == System::Hepburn { h } else { k };
                    // ヘボン式の sh / ch / j のあとは y を挟まない（sha・cha・ja）
                    syllable = Some(format!("{stem}{v}"));
                    used = 2;
                } else if let Some((h, k)) = extended(c, next) {
                    syllable = Some(if system == System::Hepburn { h } else { k });
                    used = 2;
                }
            }
        }
        if syllable.is_none() {
            if let Some((h, k)) = base(c) {
                syllable = Some(if system == System::Hepburn { h } else { k }.to_string());
            }
        }
        match syllable {
            Some(s) => {
                if sokuon {
                    // 次の子音を重ねる。ヘボン式の ch だけは t を前に（matcha）
                    if let Some(first) = s.chars().next().filter(|f| !"aiueon".contains(*f)) {
                        out.push(if system == System::Hepburn && s.starts_with("ch") { 't' } else { first });
                    }
                }
                out.push_str(&s);
            }
            None if c.is_ascii_alphanumeric() => out.push(c.to_ascii_lowercase()),
            None => {
                if !out.ends_with(' ') {
                    out.push(' ');
                }
            }
        }
        sokuon = false;
        i += used;
    }
    collapse_spaces(&out)
}

/// 空白の連続を 1 つにし、前後を落とす
pub fn collapse_spaces(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hep(s: &str) -> String {
        to_romaji(s, System::Hepburn, LongVowel::Repeat)
    }
    fn kun(s: &str) -> String {
        to_romaji(s, System::Kunrei, LongVowel::Repeat)
    }

    #[test]
    fn 猫の一日はヘボン式と訓令式() {
        assert_eq!(hep("ねこのいちにち"), "nekonoichinichi");
        // WhiteBrowser の roma と同じ形
        assert_eq!(kun("ねこのいちにち"), "nekonoitiniti");
    }

    #[test]
    fn し_ち_つ_ふ_じ() {
        assert_eq!(hep("しちつふじ"), "shichitsufuji");
        assert_eq!(kun("しちつふじ"), "sitituhuzi");
    }

    #[test]
    fn 拗音() {
        assert_eq!(hep("きゃしゅちょじゃ"), "kyashuchoja");
        assert_eq!(kun("きゃしゅちょじゃ"), "kyasyutyozya");
    }

    #[test]
    fn 促音() {
        assert_eq!(hep("がっこう"), "gakkou");
        assert_eq!(hep("まっちゃ"), "matcha");
        assert_eq!(kun("まっちゃ"), "mattya");
        // 次が母音・終わりのときは何も足さない
        assert_eq!(hep("あっ"), "a");
    }

    #[test]
    fn 長音は重ねる形と伸ばさない形() {
        assert_eq!(hep("らーめん"), "raamen");
        assert_eq!(to_romaji("らーめん", System::Hepburn, LongVowel::Drop), "ramen");
    }

    #[test]
    fn を_は式で分ける() {
        assert_eq!(hep("を"), "o");
        assert_eq!(kun("を"), "wo");
    }

    #[test]
    fn 外来語の組() {
        assert_eq!(hep("ふぁいる"), "fairu");
        assert_eq!(kun("ふぁいる"), "fairu");
        assert_eq!(hep("ぱーてぃー"), "paatii");
        assert_eq!(hep("しぇふ"), "shefu");
        assert_eq!(kun("しぇふ"), "syehu");
    }

    #[test]
    fn 英数字は残し記号と漢字は区切りにする() {
        assert_eq!(hep("ねこ2_ばん"), "neko2 ban");
        assert_eq!(hep("AIの絵"), "aino");
    }

    #[test]
    fn 全角と半角をそろえる() {
        assert_eq!(normalize_width("ヤリマンＪＫ　１"), "ヤリマンJK 1");
        assert_eq!(normalize_width("ｶﾞｯｺｳﾊﾟﾝ"), "ガッコウパン");
        assert_eq!(normalize_width("ﾃﾞｭﾗﾗﾗ"), "デュラララ");
    }

    #[test]
    fn でゅ() {
        assert_eq!(hep("でゅららら"), "dyurarara");
    }

    #[test]
    fn かなの変換() {
        assert_eq!(to_hiragana("ネコとヴァイオリン"), "ねことゔぁいおりん");
        assert_eq!(to_katakana("ねこーと猫"), "ネコート猫");
        assert!(has_japanese("猫"));
        assert!(has_japanese("ﾈｺ"));
        assert!(!has_japanese("00012-1234.png"));
        assert!(is_all_kana("ラーメン"));
        assert!(!is_all_kana("猫"));
    }
}
