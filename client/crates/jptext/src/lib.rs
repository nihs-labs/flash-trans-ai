//! Text helpers shared by the app (`client/src-tauri/src/dictionary`) and the
//! dictionary builder (`tools/dictbuild`), so both index and query the same way
//! (SPEC-014 §6: romaji → kana, Vietnamese without diacritics).

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

pub fn is_hiragana(c: char) -> bool {
    ('\u{3041}'..='\u{309F}').contains(&c)
}

pub fn is_katakana(c: char) -> bool {
    ('\u{30A0}'..='\u{30FF}').contains(&c) || ('\u{31F0}'..='\u{31FF}').contains(&c)
}

pub fn is_kana(c: char) -> bool {
    is_hiragana(c) || is_katakana(c)
}

/// CJK ideographs (incl. extension A and compatibility) and the iteration mark 々.
pub fn is_kanji(c: char) -> bool {
    matches!(c,
        '\u{4E00}'..='\u{9FFF}'
        | '\u{3400}'..='\u{4DBF}'
        | '\u{F900}'..='\u{FAFF}'
        | '\u{20000}'..='\u{2FFFF}'
        | '々' | '〆' | 'ヶ')
}

/// Any character that marks the text as Japanese.
pub fn is_japanese(c: char) -> bool {
    is_kana(c) || is_kanji(c) || c == 'ー'
}

pub fn has_kanji(s: &str) -> bool {
    s.chars().any(is_kanji)
}

/// Katakana → hiragana (ー and other characters unchanged).
pub fn to_hiragana(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{30A1}'..='\u{30F6}' => char::from_u32(c as u32 - 0x60).unwrap_or(c),
            _ => c,
        })
        .collect()
}

/// Hiragana → katakana.
pub fn to_katakana(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{3041}'..='\u{3096}' => char::from_u32(c as u32 + 0x60).unwrap_or(c),
            _ => c,
        })
        .collect()
}

/// Lower-case, no diacritics, `đ` → `d`, collapsed spaces: the key used to
/// match Vietnamese typed with or without accents ("học tập" ≡ "hoc tap").
pub fn fold_vi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = false;
    for c in s.nfd() {
        if is_combining_mark(c) {
            continue;
        }
        let c = match c {
            'đ' | 'Đ' => 'd',
            c => c,
        };
        if c.is_whitespace() || (c.is_ascii_punctuation() && c != '-') {
            space = !out.is_empty();
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.extend(c.to_lowercase());
    }
    out
}

const ROMAJI: &[(&str, &str)] = &[
    // 3 letters first so the longest match wins.
    ("kya", "きゃ"),
    ("kyu", "きゅ"),
    ("kyo", "きょ"),
    ("gya", "ぎゃ"),
    ("gyu", "ぎゅ"),
    ("gyo", "ぎょ"),
    ("sha", "しゃ"),
    ("shu", "しゅ"),
    ("sho", "しょ"),
    ("shi", "し"),
    ("she", "しぇ"),
    ("sya", "しゃ"),
    ("syu", "しゅ"),
    ("syo", "しょ"),
    ("cha", "ちゃ"),
    ("chu", "ちゅ"),
    ("cho", "ちょ"),
    ("chi", "ち"),
    ("che", "ちぇ"),
    ("tya", "ちゃ"),
    ("tyu", "ちゅ"),
    ("tyo", "ちょ"),
    ("tsu", "つ"),
    ("nya", "にゃ"),
    ("nyu", "にゅ"),
    ("nyo", "にょ"),
    ("hya", "ひゃ"),
    ("hyu", "ひゅ"),
    ("hyo", "ひょ"),
    ("bya", "びゃ"),
    ("byu", "びゅ"),
    ("byo", "びょ"),
    ("pya", "ぴゃ"),
    ("pyu", "ぴゅ"),
    ("pyo", "ぴょ"),
    ("mya", "みゃ"),
    ("myu", "みゅ"),
    ("myo", "みょ"),
    ("rya", "りゃ"),
    ("ryu", "りゅ"),
    ("ryo", "りょ"),
    ("jya", "じゃ"),
    ("jyu", "じゅ"),
    ("jyo", "じょ"),
    ("zya", "じゃ"),
    ("zyu", "じゅ"),
    ("zyo", "じょ"),
    ("dya", "ぢゃ"),
    ("dyu", "ぢゅ"),
    ("dyo", "ぢょ"),
    ("xtu", "っ"),
    ("ltu", "っ"),
    // 2 letters
    ("ka", "か"),
    ("ki", "き"),
    ("ku", "く"),
    ("ke", "け"),
    ("ko", "こ"),
    ("ga", "が"),
    ("gi", "ぎ"),
    ("gu", "ぐ"),
    ("ge", "げ"),
    ("go", "ご"),
    ("sa", "さ"),
    ("si", "し"),
    ("su", "す"),
    ("se", "せ"),
    ("so", "そ"),
    ("za", "ざ"),
    ("zi", "じ"),
    ("ji", "じ"),
    ("zu", "ず"),
    ("ze", "ぜ"),
    ("zo", "ぞ"),
    ("ja", "じゃ"),
    ("ju", "じゅ"),
    ("jo", "じょ"),
    ("je", "じぇ"),
    ("ta", "た"),
    ("ti", "ち"),
    ("tu", "つ"),
    ("te", "て"),
    ("to", "と"),
    ("da", "だ"),
    ("di", "ぢ"),
    ("du", "づ"),
    ("de", "で"),
    ("do", "ど"),
    ("na", "な"),
    ("ni", "に"),
    ("nu", "ぬ"),
    ("ne", "ね"),
    ("no", "の"),
    ("ha", "は"),
    ("hi", "ひ"),
    ("hu", "ふ"),
    ("fu", "ふ"),
    ("he", "へ"),
    ("ho", "ほ"),
    ("fa", "ふぁ"),
    ("fi", "ふぃ"),
    ("fe", "ふぇ"),
    ("fo", "ふぉ"),
    ("ba", "ば"),
    ("bi", "び"),
    ("bu", "ぶ"),
    ("be", "べ"),
    ("bo", "ぼ"),
    ("pa", "ぱ"),
    ("pi", "ぴ"),
    ("pu", "ぷ"),
    ("pe", "ぺ"),
    ("po", "ぽ"),
    ("ma", "ま"),
    ("mi", "み"),
    ("mu", "む"),
    ("me", "め"),
    ("mo", "も"),
    ("ya", "や"),
    ("yu", "ゆ"),
    ("yo", "よ"),
    ("ra", "ら"),
    ("ri", "り"),
    ("ru", "る"),
    ("re", "れ"),
    ("ro", "ろ"),
    ("la", "ら"),
    ("li", "り"),
    ("lu", "る"),
    ("le", "れ"),
    ("lo", "ろ"),
    ("wa", "わ"),
    ("wo", "を"),
    ("we", "うぇ"),
    ("wi", "うぃ"),
    ("nn", "ん"),
    ("n'", "ん"),
    ("xa", "ぁ"),
    ("xi", "ぃ"),
    ("xu", "ぅ"),
    ("xe", "ぇ"),
    ("xo", "ぉ"),
    // 1 letter
    ("a", "あ"),
    ("i", "い"),
    ("u", "う"),
    ("e", "え"),
    ("o", "お"),
    ("-", "ー"),
];

/// Romaji (Hepburn, Kunrei or wāpuro; macrons allowed) → hiragana.
/// `None` when the text is not romaji ("hoc tap" is not: `c` has no kana).
/// A trailing lone consonant is dropped so typing "benky" still suggests
/// (prefix search) — except a trailing `n`, which becomes ん.
pub fn romaji_to_kana(input: &str) -> Option<String> {
    let mut s = String::new();
    for c in input.trim().nfc().flat_map(char::to_lowercase) {
        match c {
            'ā' => s.push_str("aa"),
            'ī' => s.push_str("ii"),
            'ū' => s.push_str("uu"),
            'ē' => s.push_str("ee"),
            'ō' | 'ô' => s.push_str("ou"),
            'â' => s.push_str("aa"),
            'î' => s.push_str("ii"),
            'û' => s.push_str("uu"),
            'ê' => s.push_str("ee"),
            'a'..='z' | '\'' | '-' => s.push(c),
            _ => return None,
        }
    }
    if s.is_empty() || !s.chars().any(|c| "aeiou".contains(c)) {
        return None;
    }
    let b = s.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    'outer: while i < b.len() {
        let c = b[i];
        // Doubled consonant → small tsu (except nn).
        if i + 1 < b.len() && c == b[i + 1] && c.is_ascii_alphabetic() && !b"aeioun".contains(&c) {
            out.push('っ');
            i += 1;
            continue;
        }
        // "tch" (Hepburn っち).
        if s[i..].starts_with("tch") {
            out.push('っ');
            i += 1;
            continue;
        }
        // n before a consonant (or y-less end) is ん.
        if c == b'n' {
            let next = b.get(i + 1).copied();
            match next {
                None => {
                    out.push('ん');
                    i += 1;
                    continue;
                }
                Some(n) if !b"aeiouy'n".contains(&n) => {
                    out.push('ん');
                    i += 1;
                    continue;
                }
                _ => {}
            }
        }
        for len in [3, 2, 1] {
            if i + len <= b.len()
                && let Some((_, k)) = ROMAJI
                    .iter()
                    .find(|(r, _)| r.len() == len && &s[i..i + len] == *r)
            {
                out.push_str(k);
                i += len;
                continue 'outer;
            }
        }
        // A lone consonant at the very end is still being typed.
        if i + 1 == b.len()
            || (i + 2 == b.len() && b[i + 1].is_ascii_alphabetic() && !b"aeiou".contains(&b[i + 1]))
        {
            break;
        }
        return None;
    }
    if out.is_empty() { None } else { Some(out) }
}

/// Hiragana / katakana → Hepburn romaji (long vowels kept as spelled: おう → ou).
pub fn kana_to_romaji(kana: &str) -> String {
    let h: Vec<char> = to_hiragana(kana).chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let mut sokuon = false;
    while i < h.len() {
        let c = h[i];
        if c == 'っ' {
            sokuon = true;
            i += 1;
            continue;
        }
        if c == 'ー' {
            if let Some(v) = out.chars().last().filter(|v| "aeiou".contains(*v)) {
                out.push(v);
            }
            i += 1;
            continue;
        }
        // Two-kana combinations (きゃ…).
        let pair: String = h[i..(i + 2).min(h.len())].iter().collect();
        let (romaji, used) = match ROMAJI_OUT.iter().find(|(k, _)| *k == pair) {
            Some((_, r)) => (r.to_string(), 2),
            None => match ROMAJI_OUT
                .iter()
                .find(|(k, _)| k.chars().count() == 1 && k.starts_with(c))
            {
                Some((_, r)) => (r.to_string(), 1),
                None => (c.to_string(), 1),
            },
        };
        if sokuon {
            if let Some(f) = romaji
                .chars()
                .next()
                .filter(|f| f.is_ascii_alphabetic() && !"aeiou".contains(*f))
            {
                out.push(if romaji.starts_with("ch") { 't' } else { f });
            }
            sokuon = false;
        }
        // ん before a vowel or y is written n'.
        if out.ends_with('n')
            && i > 0
            && h[i - 1] == 'ん'
            && romaji.starts_with(['a', 'i', 'u', 'e', 'o', 'y'])
        {
            out.push('\'');
        }
        out.push_str(&romaji);
        i += used;
    }
    out
}

const ROMAJI_OUT: &[(&str, &str)] = &[
    ("きゃ", "kya"),
    ("きゅ", "kyu"),
    ("きょ", "kyo"),
    ("ぎゃ", "gya"),
    ("ぎゅ", "gyu"),
    ("ぎょ", "gyo"),
    ("しゃ", "sha"),
    ("しゅ", "shu"),
    ("しょ", "sho"),
    ("しぇ", "she"),
    ("じゃ", "ja"),
    ("じゅ", "ju"),
    ("じょ", "jo"),
    ("じぇ", "je"),
    ("ちゃ", "cha"),
    ("ちゅ", "chu"),
    ("ちょ", "cho"),
    ("ちぇ", "che"),
    ("ぢゃ", "ja"),
    ("ぢゅ", "ju"),
    ("ぢょ", "jo"),
    ("にゃ", "nya"),
    ("にゅ", "nyu"),
    ("にょ", "nyo"),
    ("ひゃ", "hya"),
    ("ひゅ", "hyu"),
    ("ひょ", "hyo"),
    ("びゃ", "bya"),
    ("びゅ", "byu"),
    ("びょ", "byo"),
    ("ぴゃ", "pya"),
    ("ぴゅ", "pyu"),
    ("ぴょ", "pyo"),
    ("みゃ", "mya"),
    ("みゅ", "myu"),
    ("みょ", "myo"),
    ("りゃ", "rya"),
    ("りゅ", "ryu"),
    ("りょ", "ryo"),
    ("ふぁ", "fa"),
    ("ふぃ", "fi"),
    ("ふぇ", "fe"),
    ("ふぉ", "fo"),
    ("うぃ", "wi"),
    ("うぇ", "we"),
    ("てぃ", "ti"),
    ("でぃ", "di"),
    ("とぅ", "tu"),
    ("どぅ", "du"),
    ("あ", "a"),
    ("い", "i"),
    ("う", "u"),
    ("え", "e"),
    ("お", "o"),
    ("か", "ka"),
    ("き", "ki"),
    ("く", "ku"),
    ("け", "ke"),
    ("こ", "ko"),
    ("が", "ga"),
    ("ぎ", "gi"),
    ("ぐ", "gu"),
    ("げ", "ge"),
    ("ご", "go"),
    ("さ", "sa"),
    ("し", "shi"),
    ("す", "su"),
    ("せ", "se"),
    ("そ", "so"),
    ("ざ", "za"),
    ("じ", "ji"),
    ("ず", "zu"),
    ("ぜ", "ze"),
    ("ぞ", "zo"),
    ("た", "ta"),
    ("ち", "chi"),
    ("つ", "tsu"),
    ("て", "te"),
    ("と", "to"),
    ("だ", "da"),
    ("ぢ", "ji"),
    ("づ", "zu"),
    ("で", "de"),
    ("ど", "do"),
    ("な", "na"),
    ("に", "ni"),
    ("ぬ", "nu"),
    ("ね", "ne"),
    ("の", "no"),
    ("は", "ha"),
    ("ひ", "hi"),
    ("ふ", "fu"),
    ("へ", "he"),
    ("ほ", "ho"),
    ("ば", "ba"),
    ("び", "bi"),
    ("ぶ", "bu"),
    ("べ", "be"),
    ("ぼ", "bo"),
    ("ぱ", "pa"),
    ("ぴ", "pi"),
    ("ぷ", "pu"),
    ("ぺ", "pe"),
    ("ぽ", "po"),
    ("ま", "ma"),
    ("み", "mi"),
    ("む", "mu"),
    ("め", "me"),
    ("も", "mo"),
    ("や", "ya"),
    ("ゆ", "yu"),
    ("よ", "yo"),
    ("ら", "ra"),
    ("り", "ri"),
    ("る", "ru"),
    ("れ", "re"),
    ("ろ", "ro"),
    ("わ", "wa"),
    ("を", "wo"),
    ("ん", "n"),
    ("ゔ", "vu"),
    ("ぁ", "a"),
    ("ぃ", "i"),
    ("ぅ", "u"),
    ("ぇ", "e"),
    ("ぉ", "o"),
    ("ゃ", "ya"),
    ("ゅ", "yu"),
    ("ょ", "yo"),
    ("ゎ", "wa"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn romaji_variants_reach_the_same_kana() {
        for q in ["benkyou", "benkyō", "BENKYOU", "benkyoo"] {
            let k = romaji_to_kana(q).unwrap();
            assert!(k.starts_with("べんきょ"), "{q} → {k}");
        }
        assert_eq!(romaji_to_kana("benkyou").as_deref(), Some("べんきょう"));
        assert_eq!(romaji_to_kana("benkyō").as_deref(), Some("べんきょう"));
        assert_eq!(romaji_to_kana("gakkou").as_deref(), Some("がっこう"));
        assert_eq!(romaji_to_kana("nihongo").as_deref(), Some("にほんご"));
        assert_eq!(romaji_to_kana("kan'i").as_deref(), Some("かんい"));
        assert_eq!(romaji_to_kana("tabeta").as_deref(), Some("たべた"));
        assert_eq!(romaji_to_kana("benky").as_deref(), Some("べん"));
        assert_eq!(romaji_to_kana("hoc tap"), None);
        assert_eq!(romaji_to_kana("học"), None);
        assert_eq!(romaji_to_kana("xyz"), None);
    }

    #[test]
    fn kana_to_romaji_hepburn() {
        assert_eq!(kana_to_romaji("べんきょう"), "benkyou");
        assert_eq!(kana_to_romaji("がっこう"), "gakkou");
        assert_eq!(kana_to_romaji("まっちゃ"), "matcha");
        assert_eq!(kana_to_romaji("カード"), "kaado");
        assert_eq!(kana_to_romaji("きんえん"), "kin'en");
        assert_eq!(kana_to_romaji("しています"), "shiteimasu");
    }

    #[test]
    fn fold_vi_drops_accents_and_d_bar() {
        assert_eq!(fold_vi("Học  tập"), "hoc tap");
        assert_eq!(fold_vi("đường, Đi!"), "duong di");
        assert_eq!(fold_vi("hoc tap"), "hoc tap");
    }

    #[test]
    fn kana_kanji_classes() {
        assert!(is_kanji('勉') && !is_kanji('べ') && is_kana('ベ') && is_japanese('ー'));
        assert_eq!(to_hiragana("ベンキョウ"), "べんきょう");
        assert_eq!(to_katakana("べんきょう"), "ベンキョウ");
    }
}
