//! Spelling: which words of a note a Hunspell dictionary does not know (E23).
//!
//! The dictionaries are the ones the system has, or the ones the user puts in Regolith's own folder; none is
//! shipped and nothing is downloaded. The note is only read. The window underlines the ranges this returns and
//! offers [`Speller::suggest`] on a right click (`window/spell.rs`).

use std::collections::{BTreeMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use regolith_markdown_syntax::{NodeId, NodeKind, ParseOptions, parse};

/// The settings key: absent or `auto`, `off`, or a language code such as `en_US`.
pub const KEY: &str = "spelling";
/// The most suggestions a right click offers.
const SUGGESTIONS: usize = 6;

/// A dictionary on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub language: String,
    pub aff: PathBuf,
    pub dic: PathBuf,
}

/// Regolith's own dictionary folder, inside the application state folder (`<Data>/State/dictionaries`).
pub fn own_folder() -> Option<PathBuf> {
    Some(crate::applog::state_dir()?.join("dictionaries"))
}

/// The file with the words the user added, one on each line (`<Data>/State/words.txt`).
pub fn words_file() -> Option<PathBuf> {
    Some(crate::applog::state_dir()?.join("words.txt"))
}

/// Where dictionaries are looked for: the user's own first.
pub fn folders() -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = own_folder().into_iter().collect();
    if cfg!(unix) {
        folders.extend(
            ["hunspell", "myspell", "myspell/dicts"]
                .iter()
                .map(|name| Path::new("/usr/share").join(name)),
        );
    }
    folders
}

/// The dictionaries in `folders`, by language. The first folder that has a language wins.
pub fn available(folders: &[PathBuf]) -> Vec<Found> {
    let mut found: BTreeMap<String, Found> = BTreeMap::new();
    for folder in folders {
        let Ok(entries) = std::fs::read_dir(folder) else {
            continue;
        };
        for aff in entries.flatten().map(|entry| entry.path()) {
            let dic = aff.with_extension("dic");
            if aff.extension().is_none_or(|e| e != "aff") || !dic.is_file() {
                continue;
            }
            let Some(language) = aff.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            found.entry(language.to_string()).or_insert_with(|| Found {
                language: language.to_string(),
                aff: aff.clone(),
                dic,
            });
        }
    }
    found.into_values().collect()
}

/// The languages to list in Settings: one name for each dictionary, not one for each of the many links to it
/// that some systems install (`en_DK` is a link to `en_GB`).
pub fn distinct(found: &[Found]) -> Vec<&Found> {
    found
        .iter()
        .filter(|f| {
            let real = std::fs::canonicalize(&f.dic).unwrap_or_else(|_| f.dic.clone());
            real == f.dic
                || !found
                    .iter()
                    .any(|other| other.language != f.language && other.dic == real)
        })
        .collect()
}

/// The dictionary for the setting: none when it is off; for `auto` the one of `locale` (`de_AT.UTF-8`), else one
/// of the same language, else English, the language of the interface.
pub fn choose<'a>(setting: &str, locale: &str, found: &'a [Found]) -> Option<&'a Found> {
    let exact = |language: &str| found.iter().find(|f| f.language == language);
    match setting {
        "off" => None,
        "auto" | "" => {
            let code = locale.split(['.', '@']).next().unwrap_or_default();
            let family = code.split('_').next().unwrap_or_default();
            let same = |f: &&Found| {
                family.len() >= 2 && f.language.split(['_', '-']).next() == Some(family)
            };
            exact(code)
                .or_else(|| exact(&format!("{family}_{}", family.to_uppercase())))
                .or_else(|| found.iter().find(same))
                .or_else(|| exact("en_US"))
                .or_else(|| exact("en_GB"))
        }
        language => exact(language),
    }
}

/// The locale of the user's messages, from the environment.
pub fn system_locale() -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty())
        .unwrap_or_default()
}

/// The setting as text from the settings file.
pub fn setting_in(text: &str) -> String {
    use regolith_markdown_app_model::{Value, parse_settings};
    match parse_settings(text)
        .ok()
        .as_ref()
        .and_then(|doc| doc.get(KEY))
    {
        Some(Value::Str(value)) => value.trim().to_string(),
        _ => "auto".to_string(),
    }
}

/// The writing system of a letter, as far as a dictionary cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Script {
    Latin,
    Greek,
    Cyrillic,
    Hebrew,
    Arabic,
    Other,
}

fn script(c: char) -> Script {
    match u32::from(c) {
        0x41..=0x24F | 0x1E00..=0x1EFF => Script::Latin,
        0x370..=0x3FF | 0x1F00..=0x1FFF => Script::Greek,
        0x400..=0x52F => Script::Cyrillic,
        0x590..=0x5FF => Script::Hebrew,
        0x600..=0x6FF => Script::Arabic,
        _ => Script::Other,
    }
}

/// The writing system of a dictionary, read from the letters of its first words.
fn script_of(dic: &str) -> Script {
    let mut counts: Vec<(Script, usize)> = Vec::new();
    for c in dic.lines().skip(1).take(400).flat_map(|line| {
        line.split('/')
            .next()
            .unwrap_or_default()
            .chars()
            .filter(|c| c.is_alphabetic())
    }) {
        let kind = script(c);
        match counts.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, n)) => *n += 1,
            None => counts.push((kind, 1)),
        }
    }
    counts
        .into_iter()
        .max_by_key(|(_, n)| *n)
        .map_or(Script::Latin, |(kind, _)| kind)
}

/// The text of a dictionary file. Hunspell names the encoding in the `.aff`; UTF-8 and Latin-1 are read.
fn decode(bytes: Vec<u8>, encoding: &str) -> Result<String, String> {
    match encoding.to_ascii_uppercase().as_str() {
        "UTF-8" | "UTF8" => String::from_utf8(bytes).map_err(|e| e.to_string()),
        "ISO8859-1" | "ISO-8859-1" => Ok(bytes.into_iter().map(char::from).collect()),
        other => Err(format!("the encoding {other} is not supported")),
    }
}

/// A loaded dictionary with the user's own words.
pub struct Speller {
    pub language: String,
    dictionary: spellbook::Dictionary,
    script: Script,
    own: RwLock<HashSet<String>>,
}

impl Speller {
    /// Read the dictionary's two files; `own` is the text of the user's word file.
    pub fn load(found: &Found, own: &str) -> Result<Speller, String> {
        let read =
            |path: &Path| std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()));
        let aff = read(&found.aff)?;
        let encoding = aff
            .split(|b| *b == b'\n')
            .find_map(|line| line.strip_prefix(b"SET "))
            .map(|name| String::from_utf8_lossy(name).trim().to_string())
            .unwrap_or_else(|| "ISO8859-1".to_string());
        let aff = decode(aff, &encoding)?;
        let dic = decode(read(&found.dic)?, &encoding)?;
        Speller::from_text(&found.language, &aff, &dic, own)
    }

    fn from_text(language: &str, aff: &str, dic: &str, own: &str) -> Result<Speller, String> {
        Ok(Speller {
            language: language.to_string(),
            dictionary: spellbook::Dictionary::new(aff.trim_start_matches('\u{feff}'), dic)
                .map_err(|e| e.to_string())?,
            script: script_of(dic),
            own: RwLock::new(own.lines().map(plain).filter(|w| !w.is_empty()).collect()),
        })
    }

    fn knows(&self, word: &str) -> bool {
        let own = |word: &str| self.own.read().is_ok_and(|own| own.contains(&plain(word)));
        self.dictionary.check(word)
            || own(word)
            // "the Joneses' house", "Regolith's": the word before the apostrophe decides.
            || word
                .rsplit_once(['\'', '’'])
                .is_some_and(|(stem, end)| {
                    matches!(end, "" | "s") && (self.dictionary.check(stem) || own(stem))
                })
    }

    /// The words of a note this dictionary does not know, in order. Code, math, links, tags, addresses,
    /// file names, abbreviations in capitals and words of another writing system are left alone.
    pub fn misspelled(&self, text: &str) -> Vec<Range<usize>> {
        let tree = parse(text, &ParseOptions::default()).snapshot();
        let mut flagged = Vec::new();
        for n in 0..tree.node_count() {
            let node = tree.node(NodeId(n as u32));
            if node.kind == NodeKind::Text {
                for word in words(text, node.range.clone()) {
                    let letters = &text[word.clone()];
                    if letters
                        .chars()
                        .all(|c| !c.is_alphabetic() || script(c) == self.script)
                        && !self.knows(letters)
                    {
                        flagged.push(word);
                    }
                }
            }
        }
        flagged
    }

    /// Replacements for a word, the likeliest first.
    pub fn suggest(&self, word: &str) -> Vec<String> {
        let mut out = Vec::new();
        self.dictionary.suggest(word, &mut out);
        out.truncate(SUGGESTIONS);
        out
    }

    /// Accept a word from now on. The caller writes it to the word file.
    pub fn learn(&self, word: &str) {
        if let Ok(mut own) = self.own.write() {
            own.insert(plain(word));
        }
    }
}

/// How the user's own words are compared: without case, with a straight apostrophe.
fn plain(word: &str) -> String {
    word.trim().to_lowercase().replace('’', "'")
}

/// The word file's text with `word` added on a line of its own.
pub fn with_word(existing: &str, word: &str) -> String {
    let mut text = existing.to_string();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(word.trim());
    text.push('\n');
    text
}

/// The words worth checking in one run of plain text.
fn words(text: &str, run: Range<usize>) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut at = run.start;
    for token in text[run.clone()].split(char::is_whitespace) {
        let start = at;
        at += token.len();
        // The separator is one character of any width.
        at += text[at..run.end].chars().next().map_or(0, char::len_utf8);
        if !is_technical(token) {
            words_in(text, start..start + token.len(), &mut out);
        }
    }
    out
}

/// Addresses, paths, file names, identifiers and character entities.
fn is_technical(token: &str) -> bool {
    let token =
        token.trim_matches(|c: char| !c.is_alphanumeric() && !matches!(c, '/' | '~' | '\\' | '&'));
    let inner_dot = token
        .char_indices()
        .any(|(i, c)| c == '.' && token[i + 1..].starts_with(char::is_alphanumeric) && i > 0);
    token.starts_with(['/', '~'])
        || token.contains(['@', '\\', '_', '$'])
        || token.contains("://")
        || (token.contains('&') && token.contains(';'))
        || inner_dot
}

fn words_in(text: &str, token: Range<usize>, out: &mut Vec<Range<usize>>) {
    let part = |c: char| c.is_alphanumeric() || ('\u{300}'..='\u{36f}').contains(&c);
    let mut start = None;
    let mut push = |range: Range<usize>| {
        let word = text[range.clone()].trim_end_matches(['\'', '’']);
        let range = range.start..range.start + word.len();
        if worth_checking(word) && !joined(text, &range) {
            out.push(range);
        }
    };
    for (i, c) in text[token.clone()].char_indices() {
        let i = token.start + i;
        let inside = part(c) || (matches!(c, '\'' | '’') && start.is_some());
        match (inside, start) {
            (true, None) => start = Some(i),
            (false, Some(from)) => {
                push(from..i);
                start = None;
            }
            _ => {}
        }
    }
    if let Some(from) = start {
        push(from..token.end);
    }
}

/// Not a single letter, a number, an abbreviation in capitals or a name like `GitHub`.
fn worth_checking(word: &str) -> bool {
    let mut lower_before = false;
    let mut lower = false;
    for c in word.chars() {
        if c.is_numeric() || (c.is_uppercase() && lower_before) {
            return false;
        }
        lower_before = c.is_lowercase();
        lower |= !c.is_uppercase() && c.is_alphabetic();
    }
    lower && word.chars().count() > 1
}

/// A mark inside a word, as in `un**believ**able`, cuts it into parts that are no words.
fn joined(text: &str, word: &Range<usize>) -> bool {
    let marks = ['*', '_', '~', '='];
    let before = text[..word.start].trim_end_matches(marks);
    let after = text[word.end..].trim_start_matches(marks);
    (before.len() < word.start && before.ends_with(char::is_alphanumeric))
        || (after.len() < text.len() - word.end && after.starts_with(char::is_alphanumeric))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORDS: &str =
        "12\nhello\nworld\nthe\nnote\nwell\nknown\nsee\nand\ncat/S\nisn't\nof\nHeading\n";
    const RULES: &str = "SET UTF-8\nTRY esianrtolcdugmphbyfvkwz\nSFX S Y 1\nSFX S 0 s .\n";

    fn speller() -> Speller {
        Speller::from_text("en_US", RULES, WORDS, "Regolith\n").expect("a dictionary")
    }

    fn flagged(text: &str) -> Vec<&str> {
        speller()
            .misspelled(text)
            .into_iter()
            .map(|range| &text[range])
            .collect()
    }

    #[test]
    fn unknown_words_are_found_and_known_ones_are_not() {
        assert_eq!(flagged("Hello wrld, the cats isn't well-known"), ["wrld"]);
        assert_eq!(
            flagged("# Heading of teh note\n\n- see **wrold**\n"),
            ["teh", "wrold"]
        );
        assert_eq!(
            flagged("> the qoute\n\n| the | tabel |\n|---|---|\n"),
            ["qoute", "tabel"]
        );
        assert_eq!(
            flagged("the héllo wörld\u{a0}xyzzy"),
            ["héllo", "wörld", "xyzzy"]
        );
    }

    #[test]
    fn code_links_and_names_are_left_alone() {
        for text in [
            "`xyzzy`",
            "```\nxyzzy\n```\n",
            "---\ntitle: xyzzy\n---\n",
            "$xyzzy$ [[xyzzy]] #xyzzy",
            "see https://xyzzy.example and xyzzy@example.org and /usr/xyzzy and xyzzy.txt",
            "[see](xyzzy) ![the](xyzzy.png)",
            "NATO GitHub iPhone v2x 3rd a b x_yzzy",
            "日本語 мир",
            "un**xyz**able",
            "<div>\nxyzzy\n</div>\n",
        ] {
            assert_eq!(flagged(text), Vec::<&str>::new(), "{text}");
        }
    }

    #[test]
    fn the_users_words_count_in_any_case_and_with_a_possessive() {
        assert_eq!(
            flagged("regolith REGOLITH's Regolith’s cat's"),
            Vec::<&str>::new()
        );
        let speller = speller();
        assert_eq!(speller.misspelled("Xyzzy").len(), 1);
        speller.learn("xyzzy");
        assert!(speller.misspelled("Xyzzy").is_empty());
        assert_eq!(with_word("one", " two "), "one\ntwo\n");
        assert_eq!(with_word("", "one"), "one\n");
    }

    #[test]
    fn suggestions_start_with_the_likeliest() {
        assert_eq!(
            speller().suggest("wrld").first().map(String::as_str),
            Some("world")
        );
    }

    #[test]
    fn the_dictionary_follows_the_setting_then_the_locale() {
        let found: Vec<Found> = ["de_DE", "en_GB", "en_US", "fr_FR"]
            .iter()
            .map(|language| Found {
                language: language.to_string(),
                aff: PathBuf::new(),
                dic: PathBuf::new(),
            })
            .collect();
        let pick = |setting: &str, locale: &str| {
            choose(setting, locale, &found).map(|f| f.language.as_str())
        };
        assert_eq!(pick("auto", "en_GB.UTF-8"), Some("en_GB"));
        assert_eq!(pick("auto", "de_AT.UTF-8"), Some("de_DE"));
        assert_eq!(pick("auto", "C.UTF-8"), Some("en_US"));
        assert_eq!(pick("off", "en_GB.UTF-8"), None);
        assert_eq!(pick("fr_FR", "en_GB.UTF-8"), Some("fr_FR"));
        assert_eq!(
            pick("xx_XX", "en_GB.UTF-8"),
            None,
            "a removed dictionary is not replaced by another"
        );
    }

    #[test]
    fn a_latin_1_dictionary_is_read_and_another_encoding_is_refused() {
        assert_eq!(
            decode(vec![b'f', 0xFC, b'r'], "ISO8859-1").as_deref(),
            Ok("für")
        );
        assert!(decode(Vec::new(), "KOI8-R").is_err());
    }

    #[test]
    fn the_setting_is_automatic_until_one_is_chosen() {
        assert_eq!(setting_in(""), "auto");
        assert_eq!(setting_in("spelling = \"off\"\n"), "off");
    }
}
