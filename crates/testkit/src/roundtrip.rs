//! F6: the round-trip corpus and the seeded random-edit generator (section 5.12).
//!
//! The corpus is a directory of hand-written markdown files, `fixtures/f6-roundtrip/`, committed to
//! the repository. They are not generated: their exact bytes (trailing spaces, CRLF, a BOM, invalid
//! UTF-8) are the point, and `.gitattributes` stops git from normalizing them. One file per row of
//! the dialect matrix in 3.3, plus negative cases, edge cases and byte-level oddities.
//!
//! The edit generator produces a script of operations (typing, commands, paste, widget edits, undo,
//! redo, external reload) against a deliberately simple model of a document. The model is the
//! oracle for E12 and AC-ED-1: a real implementation replays the same script and must end with the
//! same text. The model keeps whole-text snapshots for undo, so it suits corpus-sized documents, not
//! 5 MB notes.

use std::path::{Path, PathBuf};

use crate::hash::fnv1a64;
use crate::rng::Rng;

/// One row of the 3.3 dialect matrix and the corpus file that exercises it.
#[derive(Clone, Copy, Debug)]
pub struct Construct {
    /// Short stable identifier.
    pub id: &'static str,
    /// The first cell of the row in section 3.3, copied exactly.
    pub spec_row: &'static str,
    /// The second cell of the row (the level), copied exactly.
    pub level: &'static str,
    /// File name inside `fixtures/f6-roundtrip/`.
    pub file: &'static str,
}

/// The 22 rows of 3.3, in order. A test compares this table with the specification text.
pub const CONSTRUCTS: &[Construct] = &[
    Construct {
        id: "headings",
        spec_row: "ATX and setext headings",
        level: "RENDER",
        file: "01-headings.md",
    },
    Construct {
        id: "emphasis",
        spec_row: "Emphasis, strong, strikethrough",
        level: "RENDER",
        file: "02-emphasis.md",
    },
    Construct {
        id: "code",
        spec_row: "Inline code, fenced code, indented code",
        level: "RENDER",
        file: "03-code.md",
    },
    Construct {
        id: "links-images",
        spec_row: "Links (inline, reference, autolink) and images",
        level: "RENDER",
        file: "04-links-images.md",
    },
    Construct {
        id: "lists-tasks",
        spec_row: "Lists (nested, tight and loose), task lists with custom statuses",
        level: "RENDER",
        file: "05-lists-tasks.md",
    },
    Construct {
        id: "quotes-rules",
        spec_row: "Blockquotes, thematic breaks",
        level: "RENDER",
        file: "06-quotes-rules.md",
    },
    Construct {
        id: "tables",
        spec_row: "GFM tables",
        level: "RENDER",
        file: "07-tables.md",
    },
    Construct {
        id: "footnotes",
        spec_row: "Footnotes",
        level: "RENDER",
        file: "08-footnotes.md",
    },
    Construct {
        id: "html",
        spec_row: "HTML inline and block",
        level: "RENDER (safe subset), else PRESERVE",
        file: "09-html.md",
    },
    Construct {
        id: "breaks-escapes",
        spec_row: "Hard breaks, escapes, entities",
        level: "RENDER",
        file: "10-breaks-escapes.md",
    },
    Construct {
        id: "wikilinks",
        spec_row: "Wikilinks with alias, heading, block targets",
        level: "RENDER",
        file: "11-wikilinks.md",
    },
    Construct {
        id: "embeds",
        spec_row: "Embeds of notes, images, PDFs",
        level: "RENDER",
        file: "12-embeds.md",
    },
    Construct {
        id: "callouts",
        spec_row: "Callouts",
        level: "RENDER",
        file: "13-callouts.md",
    },
    Construct {
        id: "tags",
        spec_row: "Tags",
        level: "RENDER",
        file: "14-tags.md",
    },
    Construct {
        id: "highlights-comments-blockids",
        spec_row: "Highlights, comments, block IDs",
        level: "RENDER",
        file: "15-highlights-comments-blockids.md",
    },
    Construct {
        id: "math",
        spec_row: "Math (inline and block)",
        level: "RENDER",
        file: "16-math.md",
    },
    Construct {
        id: "inline-footnotes",
        spec_row: "Inline footnotes",
        level: "RENDER",
        file: "17-inline-footnotes.md",
    },
    Construct {
        id: "frontmatter",
        spec_row: "YAML frontmatter",
        level: "RENDER as properties panel",
        file: "18-frontmatter.md",
    },
    Construct {
        id: "mermaid",
        spec_row: "Mermaid fences",
        level: "RENDER",
        file: "19-mermaid.md",
    },
    Construct {
        id: "plugin-blocks",
        spec_row: "Other plugin blocks (dataview, dataviewjs, tasks, query, excalidraw, Templater tags)",
        level: "PRESERVE",
        file: "20-plugin-blocks.md",
    },
    Construct {
        id: "toc",
        spec_row: "`table-of-contents` fence from the TOC plugin `[U]`",
        level: "RENDER (read-only)",
        file: "21-toc.md",
    },
    Construct {
        id: "other-file-types",
        spec_row: "Canvas, Bases and other Obsidian file types `[U]`",
        level: "PRESERVE",
        file: "22-other-file-types.md",
    },
];

/// A corpus file that is not a row of 3.3: negative cases, edge cases and byte-level oddities.
#[derive(Clone, Copy, Debug)]
pub struct ExtraFile {
    /// File name inside `fixtures/f6-roundtrip/`.
    pub file: &'static str,
    /// What the file is for.
    pub purpose: &'static str,
    /// False only for the file that is deliberately not valid UTF-8 (REQ-BUF-3).
    pub utf8: bool,
}

/// The extra files.
pub const EXTRA_FILES: &[ExtraFile] = &[
    ExtraFile {
        file: "90-negative-contained.md",
        purpose: "Appendix A.9: constructs inside code or HTML must not be recognized",
        utf8: true,
    },
    ExtraFile {
        file: "91-dialect-edge-cases.md",
        purpose: "Appendix A edge cases: nesting, adjacency, unterminated delimiters",
        utf8: true,
    },
    ExtraFile {
        file: "92-math-zg1.md",
        purpose: "ZG1: forms of `$$` that zorite-editor rewrites on load; every byte must survive",
        utf8: true,
    },
    ExtraFile {
        file: "93-crlf-mixed.md",
        purpose: "REQ-BUF-2: mixed CRLF and LF line endings",
        utf8: true,
    },
    ExtraFile {
        file: "94-bom-no-final-newline.md",
        purpose: "REQ-BUF-2: byte order mark and no trailing newline",
        utf8: true,
    },
    ExtraFile {
        file: "95-invalid-utf8.md",
        purpose: "REQ-BUF-3: not valid UTF-8; opens read-only, never transcoded",
        utf8: false,
    },
    ExtraFile {
        file: "96-trailing-whitespace.md",
        purpose: "Trailing spaces and tabs, whitespace-only lines, trailing blank lines",
        utf8: true,
    },
    ExtraFile {
        file: "97-empty.md",
        purpose: "Zero-byte file",
        utf8: true,
    },
    ExtraFile {
        file: "98-single-newline.md",
        purpose: "A file that is one newline",
        utf8: true,
    },
];

/// The `fixtures/` directory of this repository.
pub fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fixtures")
}

/// The F6 corpus directory.
pub fn corpus_dir() -> PathBuf {
    fixtures_dir().join("f6-roundtrip")
}

/// The specification file. `REGOLITH_SPEC` overrides it; otherwise the first `ARCHITECTURE_AND_DESIGN.md`
/// found walking up from this crate, which is the folder beside the repository in the delivered layout.
pub fn spec_path() -> PathBuf {
    if let Some(p) = std::env::var_os("REGOLITH_SPEC") {
        return PathBuf::from(p);
    }
    let mut dir = Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf();
    loop {
        let candidate = dir.join("ARCHITECTURE_AND_DESIGN.md");
        if candidate.is_file() {
            return candidate;
        }
        if !dir.pop() {
            break;
        }
    }
    // Not found: return the expected place, so the test's message names it.
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("..").join("ARCHITECTURE_AND_DESIGN.md")
}

/// A corpus file read from disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CorpusFile {
    /// File name.
    pub name: String,
    /// Exact bytes.
    pub bytes: Vec<u8>,
}

/// Read every `.md` file of the corpus, sorted by name.
pub fn load_corpus() -> std::io::Result<Vec<CorpusFile>> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(corpus_dir())? {
        let path = entry?.path();
        let is_md = path.extension().is_some_and(|e| e == "md");
        if is_md {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            files.push(CorpusFile {
                name,
                bytes: std::fs::read(&path)?,
            });
        }
    }
    files.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(files)
}

/// One digest over all corpus names and bytes.
pub fn corpus_digest(files: &[CorpusFile]) -> u64 {
    let mut all: Vec<u8> = Vec::new();
    for f in files {
        all.extend_from_slice(f.name.as_bytes());
        all.push(0);
        all.extend_from_slice(&(f.bytes.len() as u64).to_be_bytes());
        all.extend_from_slice(&f.bytes);
    }
    fnv1a64(&all)
}

/// The rows of the 3.3 table in the specification text: `(construct, level)`, in order.
pub fn spec_dialect_rows(spec: &str) -> Vec<(String, String)> {
    let mut in_section = false;
    let mut in_table = false;
    let mut rows: Vec<&str> = Vec::new();
    for line in spec.lines() {
        if line.starts_with("### 3.3") {
            in_section = true;
            continue;
        }
        if !in_section {
            continue;
        }
        if line.starts_with('|') {
            in_table = true;
            rows.push(line);
        } else if in_table {
            break;
        }
    }
    let mut out = Vec::new();
    for line in rows.iter().skip(2) {
        let cells: Vec<&str> = line
            .trim()
            .trim_matches('|')
            .split('|')
            .map(|c| c.trim())
            .collect();
        if cells.len() >= 2 {
            out.push((cells[0].to_string(), cells[1].to_string()));
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// The model oracle and the edit generator.

/// What produced a text edit. The model treats them alike; an implementation under test routes
/// them differently (typing coalesces, a command is one step, a widget edit is one step).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpKind {
    /// Keystrokes: an insertion or a backspace.
    Typing,
    /// A formatting command wrapping a selection.
    Command,
    /// A paste of text.
    Paste,
    /// An edit made through a widget (a checkbox toggle, an image size change).
    WidgetEdit,
}

/// One operation in an edit script. Offsets are byte offsets into the text as it is when the
/// operation runs, and always fall on character boundaries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditOp {
    /// Replace `start..end` with `text`.
    Edit {
        /// What produced the edit.
        kind: OpKind,
        /// Start of the replaced range.
        start: usize,
        /// End of the replaced range.
        end: usize,
        /// Replacement text.
        text: String,
    },
    /// Undo one step.
    Undo,
    /// Redo one step.
    Redo,
    /// The file changed on disk and was reloaded. The new text becomes the baseline and history is cleared.
    Reload {
        /// The new text.
        text: String,
    },
}

/// The simple oracle: the current text, the baseline, and whole-text undo and redo stacks.
#[derive(Clone, Debug)]
pub struct ModelDoc {
    text: String,
    baseline: String,
    undo: Vec<String>,
    redo: Vec<String>,
}

impl ModelDoc {
    /// A document with `text` as its baseline.
    pub fn new(text: &str) -> Self {
        ModelDoc {
            text: text.to_string(),
            baseline: text.to_string(),
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    /// The current text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The text at the last load or reload. Undoing everything returns to it (INV-RT-2).
    pub fn baseline(&self) -> &str {
        &self.baseline
    }

    /// Whether there is anything to undo.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Whether there is anything to redo.
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Apply an operation. Fails if an offset is out of range or inside a character.
    pub fn apply(&mut self, op: &EditOp) -> Result<(), String> {
        match op {
            EditOp::Edit {
                start, end, text, ..
            } => {
                let (s, e) = (*start, *end);
                if s > e || e > self.text.len() {
                    return Err(format!(
                        "range {s}..{e} is outside a text of {} bytes",
                        self.text.len()
                    ));
                }
                if !self.text.is_char_boundary(s) || !self.text.is_char_boundary(e) {
                    return Err(format!("range {s}..{e} is not on character boundaries"));
                }
                let mut next = String::with_capacity(self.text.len() - (e - s) + text.len());
                next.push_str(&self.text[..s]);
                next.push_str(text);
                next.push_str(&self.text[e..]);
                let previous = std::mem::replace(&mut self.text, next);
                self.undo.push(previous);
                self.redo.clear();
                Ok(())
            }
            EditOp::Undo => {
                if let Some(previous) = self.undo.pop() {
                    let current = std::mem::replace(&mut self.text, previous);
                    self.redo.push(current);
                }
                Ok(())
            }
            EditOp::Redo => {
                if let Some(next) = self.redo.pop() {
                    let current = std::mem::replace(&mut self.text, next);
                    self.undo.push(current);
                }
                Ok(())
            }
            EditOp::Reload { text } => {
                self.text = text.clone();
                self.baseline = text.clone();
                self.undo.clear();
                self.redo.clear();
                Ok(())
            }
        }
    }
}

/// A starting text and the operations to apply to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditScript {
    /// The starting text.
    pub initial: String,
    /// The operations, in order.
    pub ops: Vec<EditOp>,
}

/// Short text a typist might enter, including markup characters and multi-byte text.
const TYPED: &[&str] = &[
    "a",
    "e",
    " ",
    "hello",
    "\n",
    "\u{e9}",
    "\u{65e5}\u{672c}",
    "\u{1F469}\u{200D}\u{1F4BB}",
    "**",
    "[[",
    "]]",
    "```",
    "# ",
    "- [ ] ",
    "> ",
    "|",
    "$$",
    "\t",
];

/// Clipboard payloads: a URL, spreadsheet text, HTML, plain lines, an embed and a table.
const PASTES: &[&str] = &[
    "https://example.com/page",
    "a\tb\nc\td\n",
    "<b>bold</b> and <i>it</i>",
    "line one\nline two\n",
    "![[image.png]]",
    "| a | b |\n|---|---|\n| 1 | 2 |\n",
];

/// Marker pairs a formatting command wraps around a selection.
const WRAPS: &[(&str, &str)] = &[
    ("**", "**"),
    ("*", "*"),
    ("~~", "~~"),
    ("==", "=="),
    ("`", "`"),
    ("[[", "]]"),
];

/// Widget edits: replace the first text with the second where it occurs.
const WIDGET_SWAPS: &[(&str, &str)] = &[
    ("- [ ]", "- [x]"),
    ("- [x]", "- [ ]"),
    ("|300", "|200"),
    ("|200", "|300"),
    ("- [ ]", "- [/]"),
];

fn boundary(rng: &mut Rng, text: &str) -> usize {
    let mut i = rng.index(text.len() + 1);
    while !text.is_char_boundary(i) {
        i += 1;
    }
    i
}

fn typing(rng: &mut Rng, text: &str) -> EditOp {
    let at = boundary(rng, text);
    if at > 0 && rng.chance(1, 5) {
        let mut start = at - 1;
        while !text.is_char_boundary(start) {
            start -= 1;
        }
        EditOp::Edit {
            kind: OpKind::Typing,
            start,
            end: at,
            text: String::new(),
        }
    } else {
        let typed = *rng.pick(TYPED);
        EditOp::Edit {
            kind: OpKind::Typing,
            start: at,
            end: at,
            text: typed.to_string(),
        }
    }
}

fn command(rng: &mut Rng, text: &str) -> EditOp {
    let a = boundary(rng, text);
    let b = boundary(rng, text);
    let start = a.min(b);
    let mut end = b.max(a).min(start + 40);
    while !text.is_char_boundary(end) {
        end += 1;
    }
    let (open, close) = *rng.pick(WRAPS);
    let wrapped = format!("{open}{}{close}", &text[start..end]);
    EditOp::Edit {
        kind: OpKind::Command,
        start,
        end,
        text: wrapped,
    }
}

fn paste(rng: &mut Rng, text: &str) -> EditOp {
    let at = boundary(rng, text);
    let pasted = *rng.pick(PASTES);
    EditOp::Edit {
        kind: OpKind::Paste,
        start: at,
        end: at,
        text: pasted.to_string(),
    }
}

fn widget_edit(rng: &mut Rng, text: &str) -> EditOp {
    let first = rng.index(WIDGET_SWAPS.len());
    for step in 0..WIDGET_SWAPS.len() {
        let (from, to) = WIDGET_SWAPS[(first + step) % WIDGET_SWAPS.len()];
        let hits: Vec<usize> = text.match_indices(from).map(|(i, _)| i).take(64).collect();
        if !hits.is_empty() {
            let at = hits[rng.index(hits.len())];
            return EditOp::Edit {
                kind: OpKind::WidgetEdit,
                start: at,
                end: at + from.len(),
                text: to.to_string(),
            };
        }
    }
    typing(rng, text)
}

fn reload(rng: &mut Rng, text: &str) -> EditOp {
    let at = boundary(rng, text);
    let changed = format!("{}<!-- external change -->{}", &text[..at], &text[at..]);
    EditOp::Reload { text: changed }
}

fn next_op(rng: &mut Rng, model: &ModelDoc) -> EditOp {
    let text = model.text();
    match rng.below(100) {
        0..=44 => typing(rng, text),
        45..=59 => command(rng, text),
        60..=67 => paste(rng, text),
        68..=74 => widget_edit(rng, text),
        75..=86 => {
            if model.can_undo() {
                EditOp::Undo
            } else {
                typing(rng, text)
            }
        }
        87..=95 => {
            if model.can_redo() {
                EditOp::Redo
            } else {
                typing(rng, text)
            }
        }
        _ => reload(rng, text),
    }
}

/// Generate `op_count` operations for `initial`. The same seed and text always give the same script.
pub fn generate_script(seed: u64, initial: &str, op_count: usize) -> EditScript {
    let mut rng = Rng::derive(seed, "f6-edits");
    let mut model = ModelDoc::new(initial);
    let mut ops = Vec::with_capacity(op_count);
    for _ in 0..op_count {
        let op = next_op(&mut rng, &model);
        model
            .apply(&op)
            .expect("the generator only produces valid operations");
        ops.push(op);
    }
    EditScript {
        initial: initial.to_string(),
        ops,
    }
}

/// Apply a whole script to a fresh model.
pub fn replay(script: &EditScript) -> Result<ModelDoc, String> {
    let mut model = ModelDoc::new(&script.initial);
    for (i, op) in script.ops.iter().enumerate() {
        model.apply(op).map_err(|e| format!("operation {i}: {e}"))?;
    }
    Ok(model)
}

/// A script as text, one operation per line with escaped content, for files and digests.
pub fn script_text(script: &EditScript) -> String {
    let mut s = format!("initial {} bytes\n", script.initial.len());
    for op in &script.ops {
        match op {
            EditOp::Edit {
                kind,
                start,
                end,
                text,
            } => {
                s.push_str(&format!("{kind:?} {start}..{end} {text:?}\n"));
            }
            EditOp::Undo => s.push_str("Undo\n"),
            EditOp::Redo => s.push_str("Redo\n"),
            EditOp::Reload { text } => s.push_str(&format!("Reload {} bytes\n", text.len())),
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::DEFAULT_SEED;

    const SAMPLE: &str = "# T\n\n- [ ] task\n\n![[image.png|300]]\n\nSome words here to edit.\n";

    #[test]
    fn construct_table_matches_the_dialect_matrix_in_the_specification() {
        let spec = std::fs::read_to_string(spec_path()).expect("read the specification");
        let rows = spec_dialect_rows(&spec);
        assert_eq!(
            rows.len(),
            CONSTRUCTS.len(),
            "3.3 has {} rows, the corpus index has {}",
            rows.len(),
            CONSTRUCTS.len()
        );
        for ((row, level), c) in rows.iter().zip(CONSTRUCTS.iter()) {
            assert_eq!(row, c.spec_row, "row text for {}", c.id);
            assert_eq!(level, c.level, "level for {}", c.id);
        }
    }

    #[test]
    fn every_index_entry_names_an_existing_file_and_no_file_is_unlisted() {
        let files = load_corpus().expect("read the corpus directory");
        let names: Vec<&str> = files.iter().map(|f| f.name.as_str()).collect();
        let mut listed: Vec<&str> = CONSTRUCTS.iter().map(|c| c.file).collect();
        listed.extend(EXTRA_FILES.iter().map(|e| e.file));
        for l in &listed {
            assert!(names.contains(l), "indexed file is missing: {l}");
        }
        for n in &names {
            assert!(listed.contains(n), "corpus file is not in the index: {n}");
        }
        let mut sorted = listed.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), listed.len(), "a file is listed twice");
    }

    #[test]
    fn construct_ids_are_unique() {
        let mut ids: Vec<&str> = CONSTRUCTS.iter().map(|c| c.id).collect();
        ids.sort_unstable();
        let before = ids.len();
        ids.dedup();
        assert_eq!(before, ids.len());
    }

    #[test]
    fn corpus_files_are_utf8_except_the_one_that_is_meant_not_to_be() {
        let files = load_corpus().expect("read the corpus directory");
        for f in &files {
            let expect_utf8 = EXTRA_FILES
                .iter()
                .find(|e| e.file == f.name)
                .is_none_or(|e| e.utf8);
            assert_eq!(
                std::str::from_utf8(&f.bytes).is_ok(),
                expect_utf8,
                "{}",
                f.name
            );
        }
    }

    #[test]
    fn byte_level_oddities_are_really_there() {
        let files = load_corpus().expect("read the corpus directory");
        let get = |name: &str| {
            files
                .iter()
                .find(|f| f.name == name)
                .map(|f| f.bytes.clone())
                .expect(name)
        };
        let crlf = get("93-crlf-mixed.md");
        assert!(crlf.windows(2).any(|w| w == b"\r\n"), "needs CRLF");
        assert!(
            crlf.iter()
                .enumerate()
                .any(|(i, b)| *b == b'\n' && (i == 0 || crlf[i - 1] != b'\r')),
            "needs a bare LF"
        );
        let bom = get("94-bom-no-final-newline.md");
        assert!(bom.starts_with(&[0xEF, 0xBB, 0xBF]));
        assert!(!bom.ends_with(b"\n"));
        assert!(get("97-empty.md").is_empty());
        assert_eq!(get("98-single-newline.md"), b"\n");
        let ws = get("96-trailing-whitespace.md");
        assert!(
            ws.windows(4).any(|w| w == b"   \n"),
            "needs trailing spaces"
        );
        assert!(ws.ends_with(b"\n\n\n"), "needs trailing blank lines");
    }

    #[test]
    fn hard_break_and_table_padding_cases_keep_their_whitespace() {
        let files = load_corpus().expect("read the corpus directory");
        let text = |name: &str| {
            let bytes = files
                .iter()
                .find(|f| f.name == name)
                .map(|f| f.bytes.clone())
                .expect(name);
            String::from_utf8(bytes).expect("utf-8")
        };
        assert!(text("10-breaks-escapes.md").contains("two trailing spaces  \n"));
        assert!(text("01-headings.md").contains("# Heading with trailing spaces   \n"));
        assert!(text("07-tables.md").contains("|A|B|C|\n|-|-|-|\n|1|22|333|"));
    }

    #[test]
    fn every_extra_construct_named_in_the_requirements_has_a_case() {
        let files = load_corpus().expect("read the corpus directory");
        let all: String = files
            .iter()
            .filter_map(|f| String::from_utf8(f.bytes.clone()).ok())
            .collect::<Vec<String>>()
            .join("\n");
        for needle in [
            "[[Note#Heading#Sub heading]]",
            "[[#Heading in this note]]",
            "![[image.png|300x200]]",
            "![[file.pdf#page=3]]",
            "![alt|300](path/to/img.png)",
            "[angle form](<My Note.md>)",
            "> [!tip]- ",
            "> [!warning]+ ",
            "%%\nA multi-line comment",
            "^para-id",
            "$5 and $10",
            "^[The inline footnote text.]",
            "- [/] in progress",
            "[due:: 2026-10-12]",
            "<% tp.date.now(",
            "[TOC]",
            "```table-of-contents",
            "$$E=mc^2$$",
            "<script>",
        ] {
            assert!(all.contains(needle), "no corpus case for {needle:?}");
        }
    }

    #[test]
    fn scripts_are_reproducible_and_seed_dependent() {
        assert_eq!(
            generate_script(1, SAMPLE, 300),
            generate_script(1, SAMPLE, 300)
        );
        assert_ne!(
            generate_script(1, SAMPLE, 300),
            generate_script(2, SAMPLE, 300)
        );
        assert_eq!(generate_script(1, SAMPLE, 123).ops.len(), 123);
    }

    #[test]
    fn a_long_script_uses_every_kind_of_operation() {
        let script = generate_script(DEFAULT_SEED, SAMPLE, 3000);
        let mut seen = [false; 7];
        for op in &script.ops {
            let i = match op {
                EditOp::Edit {
                    kind: OpKind::Typing,
                    ..
                } => 0,
                EditOp::Edit {
                    kind: OpKind::Command,
                    ..
                } => 1,
                EditOp::Edit {
                    kind: OpKind::Paste,
                    ..
                } => 2,
                EditOp::Edit {
                    kind: OpKind::WidgetEdit,
                    ..
                } => 3,
                EditOp::Undo => 4,
                EditOp::Redo => 5,
                EditOp::Reload { .. } => 6,
            };
            seen[i] = true;
        }
        assert_eq!(seen, [true; 7], "operation kinds seen: {seen:?}");
    }

    #[test]
    fn every_generated_script_replays_without_an_invalid_offset() {
        let files = load_corpus().expect("read the corpus directory");
        for f in &files {
            if let Ok(text) = std::str::from_utf8(&f.bytes) {
                for seed in [1u64, 2, 3] {
                    let script = generate_script(seed, text, 300);
                    replay(&script).unwrap_or_else(|e| panic!("{} seed {seed}: {e}", f.name));
                }
            }
        }
    }

    #[test]
    fn undoing_everything_returns_to_the_baseline() {
        // INV-RT-2 on the oracle itself.
        let files = load_corpus().expect("read the corpus directory");
        for f in files
            .iter()
            .filter(|f| std::str::from_utf8(&f.bytes).is_ok())
        {
            let text = std::str::from_utf8(&f.bytes).expect("utf-8");
            let mut model = replay(&generate_script(DEFAULT_SEED, text, 400)).expect("replay");
            while model.can_undo() {
                model.apply(&EditOp::Undo).expect("undo");
            }
            assert_eq!(model.text(), model.baseline(), "{}", f.name);
        }
    }

    #[test]
    fn redo_restores_what_undo_took_away() {
        let mut m = ModelDoc::new("abc");
        let edit = EditOp::Edit {
            kind: OpKind::Typing,
            start: 3,
            end: 3,
            text: "d".to_string(),
        };
        m.apply(&edit).expect("edit");
        assert_eq!(m.text(), "abcd");
        m.apply(&EditOp::Undo).expect("undo");
        assert_eq!(m.text(), "abc");
        assert!(m.can_redo());
        m.apply(&EditOp::Redo).expect("redo");
        assert_eq!(m.text(), "abcd");
        // A new edit after an undo discards the redo history.
        m.apply(&EditOp::Undo).expect("undo");
        m.apply(&edit).expect("edit");
        assert!(!m.can_redo());
    }

    #[test]
    fn reload_replaces_the_baseline_and_clears_history() {
        let mut m = ModelDoc::new("abc");
        m.apply(&EditOp::Edit {
            kind: OpKind::Typing,
            start: 0,
            end: 0,
            text: "x".to_string(),
        })
        .expect("edit");
        m.apply(&EditOp::Reload {
            text: "new".to_string(),
        })
        .expect("reload");
        assert_eq!((m.text(), m.baseline()), ("new", "new"));
        assert!(!m.can_undo() && !m.can_redo());
    }

    #[test]
    fn the_model_rejects_bad_ranges() {
        let mut m = ModelDoc::new("a\u{e9}b"); // 'é' takes two bytes: offsets 1..3
        let bad_mid = EditOp::Edit {
            kind: OpKind::Typing,
            start: 2,
            end: 2,
            text: "x".to_string(),
        };
        let bad_end = EditOp::Edit {
            kind: OpKind::Typing,
            start: 0,
            end: 99,
            text: String::new(),
        };
        let bad_order = EditOp::Edit {
            kind: OpKind::Typing,
            start: 3,
            end: 1,
            text: String::new(),
        };
        assert!(m.apply(&bad_mid).is_err());
        assert!(m.apply(&bad_end).is_err());
        assert!(m.apply(&bad_order).is_err());
        assert_eq!(m.text(), "a\u{e9}b");
    }

    #[test]
    fn widget_edits_target_real_checkboxes_and_size_suffixes() {
        let script = generate_script(DEFAULT_SEED, SAMPLE, 500);
        let widget: Vec<&EditOp> = script
            .ops
            .iter()
            .filter(|op| {
                matches!(
                    op,
                    EditOp::Edit {
                        kind: OpKind::WidgetEdit,
                        ..
                    }
                )
            })
            .collect();
        assert!(!widget.is_empty());
        for op in widget {
            if let EditOp::Edit { text, .. } = op {
                assert!(
                    ["- [x]", "- [ ]", "- [/]", "|200", "|300"].contains(&text.as_str()),
                    "{text}"
                );
            }
        }
    }

    #[test]
    fn corpus_digest_changes_with_content_and_name() {
        let a = vec![CorpusFile {
            name: "a.md".to_string(),
            bytes: b"x".to_vec(),
        }];
        let b = vec![CorpusFile {
            name: "a.md".to_string(),
            bytes: b"y".to_vec(),
        }];
        let c = vec![CorpusFile {
            name: "b.md".to_string(),
            bytes: b"x".to_vec(),
        }];
        assert_ne!(corpus_digest(&a), corpus_digest(&b));
        assert_ne!(corpus_digest(&a), corpus_digest(&c));
        assert_eq!(corpus_digest(&a), corpus_digest(&a));
    }
}
