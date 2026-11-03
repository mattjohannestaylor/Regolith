//! F4: mixed-script text (section 5.12). English, French with accents, Japanese, Simplified
//! Chinese, Korean, Arabic and Hebrew inside left-to-right paragraphs, ZWJ emoji sequences,
//! combining marks and Devanagari. Used by E5 (IME), E7 (bidi, grapheme editing) and E11 (fonts).
//!
//! Invisible and combining characters are written as `\u{...}` escapes so no editor can normalize
//! them away.

use crate::rng::Rng;

/// Plain English lead-ins.
pub const ENGLISH: &[&str] = &[
    "The quick brown fox jumps over the lazy dog",
    "Plain English text for a baseline",
    "Mixed text keeps the left-to-right direction",
    "Notes are ordinary files in a folder",
];

/// French with accents, cedilla, ligature and a typographic space before the question mark.
pub const FRENCH: &[&str] = &[
    "Voilà l'été à Genève",
    "Où est la crème brûlée ?",
    "Garçon, un café s'il vous plaît",
    "Noël, naïveté et cœur",
];

/// Japanese: hiragana, katakana and kanji.
pub const JAPANESE: &[&str] = &[
    "こんにちは世界",
    "日本語の文章を書いています",
    "カタカナとひらがなと漢字",
    "今日はいい天気ですね",
];

/// Simplified Chinese.
pub const CHINESE: &[&str] = &[
    "你好，世界",
    "这是一个简体中文测试",
    "文本编辑器需要正确处理汉字",
    "今天天气很好",
];

/// Korean: precomposed Hangul syllables.
pub const KOREAN: &[&str] = &[
    "안녕하세요 세계",
    "한국어 텍스트 예시입니다",
    "조합형 글자 입력 시험",
];

/// Arabic (right to left).
pub const ARABIC: &[&str] = &["مرحبا بالعالم", "اللغة العربية جميلة", "هذا نص تجريبي"];

/// Hebrew (right to left).
pub const HEBREW: &[&str] = &["שלום עולם", "זהו טקסט בעברית", "בדיקת כיוון הטקסט"];

/// Emoji built from several code points: a ZWJ family, a ZWJ profession, a ZWJ flag with a
/// variation selector, and a regional-indicator flag pair.
pub const EMOJI: &[&str] = &[
    "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466}",
    "\u{1F469}\u{200D}\u{1F4BB}",
    "\u{1F3F3}\u{FE0F}\u{200D}\u{1F308}",
    "\u{1F1EB}\u{1F1F7}",
];

/// Words with combining marks: decomposed accents and stacked marks.
pub const COMBINING: &[&str] = &[
    "re\u{0301}sume\u{0301}",
    "man\u{0303}ana",
    "nai\u{0308}ve",
    "vie\u{0302}\u{0323}t",
    "za\u{0300}\u{0301}\u{0302}\u{0303}lgo",
];

/// Devanagari, including conjunct consonants.
pub const DEVANAGARI: &[&str] = &["नमस्ते दुनिया", "हिन्दी भाषा का परीक्षण", "क्षत्रिय ज्ञान"];

/// The ten categories, in a fixed order. The first is the baseline.
pub const CATEGORIES: &[(&str, &[&str])] = &[
    ("english", ENGLISH),
    ("french", FRENCH),
    ("japanese", JAPANESE),
    ("chinese", CHINESE),
    ("korean", KOREAN),
    ("arabic", ARABIC),
    ("hebrew", HEBREW),
    ("emoji", EMOJI),
    ("combining", COMBINING),
    ("devanagari", DEVANAGARI),
];

/// Strings whose extended grapheme cluster count is certain, for the grapheme tests of REQ-BUF-6
/// and E7. Each is one cluster unless noted.
pub const GRAPHEME_CASES: &[(&str, usize)] = &[
    ("a", 1),
    ("ab", 2),
    ("e\u{0301}", 1),
    ("o\u{0302}\u{0323}", 1),
    ("\r\n", 1),
    (
        "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466}",
        1,
    ),
    ("\u{1F469}\u{200D}\u{1F4BB}", 1),
    ("\u{1F3F3}\u{FE0F}\u{200D}\u{1F308}", 1),
    ("\u{1F1EB}\u{1F1F7}", 1),
    ("\u{1F1EB}\u{1F1F7}\u{1F1E9}\u{1F1EA}", 2),
    ("한", 1),
    ("\u{1112}\u{1161}\u{11AB}", 1),
    ("日本語", 3),
];

/// Generate a note of `paragraphs` paragraphs. Each paragraph starts with an English sentence and
/// continues with four fragments from other categories, so any note of three or more paragraphs
/// contains every category. Some fragments are bold or wikilinked, to put markers next to
/// complex scripts.
pub fn mixed_script_note(seed: u64, paragraphs: usize) -> String {
    let mut rng = Rng::derive(seed, "f4");
    let mut out = String::from("# Mixed scripts\n\n");
    for p in 0..paragraphs {
        let mut parts: Vec<String> = Vec::new();
        parts.push((*rng.pick(ENGLISH)).to_string());
        for j in 0..4 {
            let category = (p * 3 + j) % CATEGORIES.len();
            let fragment = *rng.pick(CATEGORIES[category].1);
            let decorated = match rng.below(8) {
                0 | 1 => format!("**{fragment}**"),
                2 => format!("[[{fragment}]]"),
                _ => fragment.to_string(),
            };
            parts.push(decorated);
        }
        out.push_str(&parts.join(" "));
        out.push_str("\n\n");
    }
    out
}

/// Whether `text` contains a character in `lo..=hi`.
pub fn has_char_in(text: &str, lo: u32, hi: u32) -> bool {
    text.chars().any(|c| (lo..=hi).contains(&(c as u32)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::DEFAULT_SEED;

    #[test]
    fn same_seed_gives_the_same_note() {
        assert_eq!(
            mixed_script_note(DEFAULT_SEED, 20),
            mixed_script_note(DEFAULT_SEED, 20)
        );
        assert_ne!(mixed_script_note(1, 20), mixed_script_note(2, 20));
    }

    #[test]
    fn three_paragraphs_contain_every_category() {
        let note = mixed_script_note(DEFAULT_SEED, 3);
        for (name, fragments) in CATEGORIES {
            assert!(
                fragments.iter().any(|f| note.contains(f)),
                "category {name} is missing"
            );
        }
    }

    #[test]
    fn the_snippet_tables_cover_the_required_scripts_by_code_point_range() {
        let mut all = String::new();
        for (_, fragments) in CATEGORIES {
            for f in fragments.iter() {
                all.push_str(f);
                all.push(' ');
            }
        }
        assert!(has_char_in(&all, 0x3040, 0x309F), "hiragana");
        assert!(has_char_in(&all, 0x30A0, 0x30FF), "katakana");
        assert!(has_char_in(&all, 0x4E00, 0x9FFF), "han");
        assert!(has_char_in(&all, 0xAC00, 0xD7AF), "hangul");
        assert!(has_char_in(&all, 0x0600, 0x06FF), "arabic");
        assert!(has_char_in(&all, 0x0590, 0x05FF), "hebrew");
        assert!(has_char_in(&all, 0x0900, 0x097F), "devanagari");
        assert!(has_char_in(&all, 0x0300, 0x036F), "combining marks");
        assert!(has_char_in(&all, 0x200D, 0x200D), "zero width joiner");
        assert!(has_char_in(&all, 0x1F1E6, 0x1FAFF), "emoji");
        assert!(has_char_in(&all, 0x00C0, 0x00FF), "latin-1 accents");
    }

    #[test]
    fn every_fragment_of_a_non_latin_category_is_in_its_script() {
        for f in KOREAN {
            assert!(has_char_in(f, 0xAC00, 0xD7AF), "{f}");
        }
        for f in ARABIC {
            assert!(has_char_in(f, 0x0600, 0x06FF), "{f}");
        }
        for f in HEBREW {
            assert!(has_char_in(f, 0x0590, 0x05FF), "{f}");
        }
        for f in DEVANAGARI {
            assert!(has_char_in(f, 0x0900, 0x097F), "{f}");
        }
        for f in COMBINING {
            assert!(has_char_in(f, 0x0300, 0x036F), "{f}");
        }
        for f in CHINESE {
            assert!(has_char_in(f, 0x4E00, 0x9FFF), "{f}");
        }
    }

    #[test]
    fn every_snippet_is_nonempty_single_line_and_free_of_markdown_triggers() {
        for (name, fragments) in CATEGORIES {
            assert!(!fragments.is_empty(), "{name}");
            for f in fragments.iter() {
                assert!(!f.is_empty(), "{name}: empty fragment");
                assert!(!f.contains('\n'), "{name}: newline in {f:?}");
                assert!(
                    !f.contains(['*', '[', ']', '`', '#', '|', '>']),
                    "{name}: markdown character in {f:?}"
                );
            }
        }
    }

    #[test]
    fn rtl_and_zwj_text_keep_their_exact_code_points() {
        let family = EMOJI[0];
        assert_eq!(family.chars().count(), 7);
        assert_eq!(family.chars().filter(|c| *c == '\u{200D}').count(), 3);
        assert_eq!(COMBINING[0].chars().count(), 8); // r e U+0301 s u m e U+0301
    }

    #[test]
    fn grapheme_cases_are_well_formed() {
        assert!(GRAPHEME_CASES.len() >= 10);
        for (text, count) in GRAPHEME_CASES {
            assert!(!text.is_empty());
            assert!(*count >= 1);
            assert!(
                text.chars().count() >= *count,
                "{text:?} has fewer code points than clusters"
            );
        }
    }
}
