//! F1 to F3: generated notes of 50 KB, 1 MB and 5 MB with lines of about 80 columns (section 5.12).
//!
//! The block mix in 5.12 is written as percentages with the remainder as blank lines. We read the
//! percentages as shares of lines `[A]`, so a 20-line code block counts as 20 lines of the 3%. Blank
//! lines are not scheduled; they appear where markdown needs a separator, and their share is a
//! result that the tests only bound loosely. A "largest deficit first" scheduler keeps every kind
//! within a few dozen lines of its target at any size, whatever the seed.

use crate::images::image_file_name;
use crate::rng::Rng;
use crate::text::{CALLOUT_TYPES, CODE_LANGS, FORMULAS, WORDS};

/// Target size of F1.
pub const F1_BYTES: usize = 50 * 1024;
/// Target size of F2.
pub const F2_BYTES: usize = 1024 * 1024;
/// Target size of F3.
pub const F3_BYTES: usize = 5 * 1024 * 1024;

/// Sum of all kind weights (see `BlockKind::weight`).
pub const WEIGHT_SUM: u64 = 903;
/// Random slack, in lines, added to each kind's score so the order is not periodic.
const JITTER_LINES: u64 = 3;

/// The block kinds of 5.12. A callout is a blockquote with a `[!type]` header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockKind {
    /// Hard-wrapped prose lines with inline marks and links.
    Paragraph,
    /// Bullet, ordered or task items, nested up to three levels.
    List,
    /// ATX heading, levels 1 to 4.
    Heading,
    /// Plain blockquote.
    Quote,
    /// Obsidian callout.
    Callout,
    /// Fenced code of 20 lines.
    Code,
    /// GFM table, 5 columns and 5 body rows.
    Table,
    /// An image on its own line.
    Image,
    /// Block math between `$$` lines.
    Math,
    /// Mermaid fence.
    Mermaid,
}

impl BlockKind {
    /// Every kind, in index order.
    pub const ALL: [BlockKind; 10] = [
        BlockKind::Paragraph,
        BlockKind::List,
        BlockKind::Heading,
        BlockKind::Quote,
        BlockKind::Callout,
        BlockKind::Code,
        BlockKind::Table,
        BlockKind::Image,
        BlockKind::Math,
        BlockKind::Mermaid,
    ];

    /// Position in `ALL`, used to index statistics arrays.
    pub fn index(self) -> usize {
        self as usize
    }

    /// Target share of non-blank lines, in thousandths of the 903 that 5.12 assigns to content
    /// (the other 97 are blank lines). Quote and callout split the 4% evenly.
    pub fn weight(self) -> u64 {
        match self {
            BlockKind::Paragraph => 600,
            BlockKind::List => 150,
            BlockKind::Heading => 60,
            BlockKind::Quote => 20,
            BlockKind::Callout => 20,
            BlockKind::Code => 30,
            BlockKind::Table => 10,
            BlockKind::Image => 10,
            BlockKind::Math => 2,
            BlockKind::Mermaid => 1,
        }
    }
}

/// Counts recorded while generating, so tests can compare them with the text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoteStats {
    /// Non-blank lines per kind, indexed by `BlockKind::index`.
    pub lines: [u64; 10],
    /// Blocks per kind.
    pub blocks: [u64; 10],
    /// Blank separator lines.
    pub blank_lines: u64,
    /// Total bytes of paragraph lines, without newlines.
    pub paragraph_bytes: u64,
    /// Inline marks (bold, italic, code, strikethrough, highlight) written.
    pub marks: u64,
    /// Markdown links written.
    pub links: u64,
    /// Wikilinks written.
    pub wikilinks: u64,
}

impl NoteStats {
    /// All non-blank lines.
    pub fn content_lines(&self) -> u64 {
        self.lines.iter().sum()
    }
}

/// A generated note and what went into it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeneratedNote {
    /// The markdown text. ASCII, LF line endings, ends with one newline.
    pub text: String,
    /// Counts per block kind.
    pub stats: NoteStats,
}

/// F1: about 50 KB.
pub fn f1(seed: u64) -> GeneratedNote {
    generate_note(seed, F1_BYTES)
}

/// F2: about 1 MB.
pub fn f2(seed: u64) -> GeneratedNote {
    generate_note(seed, F2_BYTES)
}

/// F3: about 5 MB.
pub fn f3(seed: u64) -> GeneratedNote {
    generate_note(seed, F3_BYTES)
}

/// Generate a note of at least `target_bytes`. It stops at the first block boundary at or past the
/// target, so the result is longer by less than one block (a few KB at most).
pub fn generate_note(seed: u64, target_bytes: usize) -> GeneratedNote {
    let mut g = Gen {
        rng: Rng::derive(seed, "notes"),
        out: String::with_capacity(target_bytes + 4096),
        stats: NoteStats::default(),
        paragraph_counter: 0,
        image_counter: 0,
    };
    let mut prev: Option<BlockKind> = None;
    let mut total: u64 = 0;
    while g.out.len() < target_bytes {
        // A note starts with a heading, as notes do.
        let kind = if prev.is_none() {
            BlockKind::Heading
        } else {
            g.pick_kind(total)
        };
        if let Some(p) = prev {
            if needs_gap(p, kind) {
                g.out.push('\n');
                g.stats.blank_lines += 1;
            }
        }
        let n = g.emit(kind);
        g.stats.lines[kind.index()] += n;
        g.stats.blocks[kind.index()] += 1;
        total += n;
        prev = Some(kind);
    }
    GeneratedNote {
        text: g.out,
        stats: g.stats,
    }
}

/// Whether a blank line must separate two adjacent blocks so they stay separate blocks.
fn needs_gap(prev: BlockKind, next: BlockKind) -> bool {
    let isolating = |k: BlockKind| {
        matches!(
            k,
            BlockKind::List
                | BlockKind::Quote
                | BlockKind::Callout
                | BlockKind::Code
                | BlockKind::Table
                | BlockKind::Image
                | BlockKind::Math
                | BlockKind::Mermaid
        )
    };
    isolating(prev)
        || isolating(next)
        || (prev == BlockKind::Paragraph && next == BlockKind::Paragraph)
}

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
        None => String::new(),
    }
}

struct Gen {
    rng: Rng,
    out: String,
    stats: NoteStats,
    paragraph_counter: u64,
    image_counter: u64,
}

impl Gen {
    fn word(&mut self) -> &'static str {
        *self.rng.pick(WORDS)
    }

    fn words(&mut self, count: usize) -> String {
        let mut s = String::new();
        for i in 0..count {
            if i > 0 {
                s.push(' ');
            }
            s.push_str(self.word());
        }
        s
    }

    /// Words joined by spaces until the text is at least `target` bytes long.
    fn plain_line(&mut self, target: usize) -> String {
        let mut s = String::new();
        while s.len() < target {
            if !s.is_empty() {
                s.push(' ');
            }
            s.push_str(self.word());
        }
        s
    }

    fn push_line(&mut self, line: &str) {
        self.out.push_str(line);
        self.out.push('\n');
    }

    /// Largest deficit first: the kind furthest below its target share is chosen next.
    fn pick_kind(&mut self, total: u64) -> BlockKind {
        let mut best = 0usize;
        let mut best_score = i64::MIN;
        for kind in BlockKind::ALL {
            let i = kind.index();
            let jitter = self.rng.below(JITTER_LINES * WEIGHT_SUM) as i64;
            let owed = (total * kind.weight()) as i64;
            let emitted = (self.stats.lines[i] * WEIGHT_SUM) as i64;
            let score = owed - emitted + jitter;
            if score > best_score {
                best = i;
                best_score = score;
            }
        }
        BlockKind::ALL[best]
    }

    /// Write one block and return the number of non-blank lines it has.
    fn emit(&mut self, kind: BlockKind) -> u64 {
        match kind {
            BlockKind::Paragraph => self.paragraph_block(),
            BlockKind::List => self.list_block(),
            BlockKind::Heading => self.heading_block(),
            BlockKind::Quote => self.quote_block(),
            BlockKind::Callout => self.callout_block(),
            BlockKind::Code => self.code_block(),
            BlockKind::Table => self.table_block(),
            BlockKind::Image => self.image_block(),
            BlockKind::Math => self.math_block(),
            BlockKind::Mermaid => self.mermaid_block(),
        }
    }

    fn paragraph_block(&mut self) -> u64 {
        let lines = self.rng.range_inclusive(6, 14);
        for _ in 0..lines {
            self.paragraph_line();
        }
        lines as u64
    }

    /// One hard-wrapped line of about 80 columns with about two inline marks, and a link or
    /// wikilink on every fifth paragraph line.
    fn paragraph_line(&mut self) {
        self.paragraph_counter += 1;
        let target = self.rng.range_inclusive(72, 88);
        let mut tokens: Vec<String> = Vec::new();
        let mut len = 0usize;
        while len < target {
            let w = self.word();
            len += w.len() + 1;
            tokens.push(w.to_string());
        }
        // 1, 2, 2 or 3 marks: two on average.
        let wanted = match self.rng.below(4) {
            0 => 1,
            1 | 2 => 2,
            _ => 3,
        };
        let with_link = self.paragraph_counter % 5 == 0;
        let needed = wanted + usize::from(with_link);
        let mut chosen: Vec<usize> = Vec::new();
        while chosen.len() < needed {
            let i = self.rng.index(tokens.len());
            if !chosen.contains(&i) {
                chosen.push(i);
            }
        }
        for (n, &i) in chosen.iter().enumerate() {
            let w = tokens[i].clone();
            if n < wanted {
                tokens[i] = match self.rng.below(5) {
                    0 => format!("**{w}**"),
                    1 => format!("*{w}*"),
                    2 => format!("`{w}`"),
                    3 => format!("~~{w}~~"),
                    _ => format!("=={w}=="),
                };
                self.stats.marks += 1;
            } else if self.rng.chance(1, 2) {
                tokens[i] = format!("[{w}](https://example.com/{w})");
                self.stats.links += 1;
            } else {
                tokens[i] = format!("[[{w}]]");
                self.stats.wikilinks += 1;
            }
        }
        let line = tokens.join(" ");
        self.stats.paragraph_bytes += line.len() as u64;
        self.push_line(&line);
    }

    fn list_block(&mut self) -> u64 {
        let items = self.rng.range_inclusive(4, 10);
        // 50% bullets, 20% ordered, 30% tasks.
        let style = self.rng.below(10);
        let mut depth = 0usize;
        let mut counters = [0u32; 3];
        for n in 0..items {
            if n > 0 {
                depth = match self.rng.below(4) {
                    0 => (depth + 1).min(2),
                    1 => depth.saturating_sub(1),
                    _ => depth,
                };
            }
            for c in counters.iter_mut().skip(depth + 1) {
                *c = 0;
            }
            counters[depth] += 1;
            let indent = "    ".repeat(depth);
            let word_count = self.rng.range_inclusive(4, 9);
            let text = self.words(word_count);
            let line = match style {
                0..=4 => format!("{indent}- {text}"),
                5..=6 => format!("{indent}{}. {text}", counters[depth]),
                _ => {
                    let status = match self.rng.below(10) {
                        0..=4 => ' ',
                        5..=7 => 'x',
                        _ => *self.rng.pick(&['/', '-', '>', '!']),
                    };
                    let meta = if self.rng.chance(1, 6) {
                        let day = self.rng.range_inclusive(1, 28);
                        format!(" [due:: 2026-10-{day:02}]")
                    } else {
                        String::new()
                    };
                    format!("{indent}- [{status}] {text}{meta}")
                }
            };
            self.push_line(&line);
        }
        items as u64
    }

    fn heading_block(&mut self) -> u64 {
        let level = self.rng.range_inclusive(1, 4);
        let word_count = self.rng.range_inclusive(2, 5);
        let text = self.words(word_count);
        let line = format!("{} {}", "#".repeat(level), text);
        self.push_line(&line);
        1
    }

    fn quote_block(&mut self) -> u64 {
        let lines = self.rng.range_inclusive(2, 6);
        for _ in 0..lines {
            let target = self.rng.range_inclusive(60, 76);
            let text = self.plain_line(target);
            self.push_line(&format!("> {text}"));
        }
        lines as u64
    }

    fn callout_block(&mut self) -> u64 {
        let kind = *self.rng.pick(CALLOUT_TYPES);
        let fold = *self.rng.pick(&["", "-", "+"]);
        let header = if self.rng.chance(1, 2) {
            let title_words = self.rng.range_inclusive(2, 4);
            let title = self.words(title_words);
            format!("> [!{kind}]{fold} {title}")
        } else {
            format!("> [!{kind}]{fold}")
        };
        self.push_line(&header);
        let body = self.rng.range_inclusive(1, 3);
        for _ in 0..body {
            let target = self.rng.range_inclusive(60, 76);
            let text = self.plain_line(target);
            self.push_line(&format!("> {text}"));
        }
        1 + body as u64
    }

    fn code_block(&mut self) -> u64 {
        let lang = *self.rng.pick(CODE_LANGS);
        self.push_line(&format!("```{lang}"));
        for i in 0..20 {
            let indent = if i % 5 == 4 { "    " } else { "" };
            let a = self.word();
            let b = self.word();
            let c = self.word();
            let n = self.rng.below(1000);
            self.push_line(&format!("{indent}{a}_{b} = compute({n}, \"{c}\")"));
        }
        self.push_line("```");
        22
    }

    fn table_block(&mut self) -> u64 {
        let mut header: Vec<String> = Vec::new();
        for _ in 0..5 {
            let w = self.word();
            header.push(capitalize(w));
        }
        self.push_line(&format!("| {} |", header.join(" | ")));
        self.push_line("|---|:---:|---:|:---|---|");
        for _ in 0..5 {
            let mut cells: Vec<String> = Vec::new();
            for c in 0..5 {
                if c == 2 {
                    let n = self.rng.below(1000);
                    cells.push(n.to_string());
                } else {
                    let w = self.word();
                    cells.push(w.to_string());
                }
            }
            self.push_line(&format!("| {} |", cells.join(" | ")));
        }
        7
    }

    fn image_block(&mut self) -> u64 {
        self.image_counter += 1;
        let name = image_file_name(((self.image_counter - 1) % 20) as usize);
        let line = if self.rng.chance(1, 2) {
            format!("![[{name}|300]]")
        } else {
            let alt = self.words(2);
            format!("![{alt}](attachments/{name})")
        };
        self.push_line(&line);
        1
    }

    fn math_block(&mut self) -> u64 {
        let formula = *self.rng.pick(FORMULAS);
        self.push_line("$$");
        self.push_line(formula);
        self.push_line("$$");
        3
    }

    fn mermaid_block(&mut self) -> u64 {
        let a = self.word();
        let b = self.word();
        let c = self.word();
        let d = self.word();
        self.push_line("```mermaid");
        self.push_line("graph TD");
        self.push_line(&format!("    A[{a}] --> B{{{b}}}"));
        self.push_line(&format!("    B -->|yes| C[{c}]"));
        self.push_line(&format!("    B -->|no| D[{d}]"));
        self.push_line("    D --> B");
        self.push_line("```");
        7
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::images::all_file_names;
    use crate::rng::DEFAULT_SEED;

    fn kind_lines(note: &GeneratedNote, k: BlockKind) -> u64 {
        note.stats.lines[k.index()]
    }

    #[test]
    fn weights_add_up() {
        let sum: u64 = BlockKind::ALL.iter().map(|k| k.weight()).sum();
        assert_eq!(sum, WEIGHT_SUM);
        for (i, k) in BlockKind::ALL.iter().enumerate() {
            assert_eq!(k.index(), i);
        }
    }

    #[test]
    fn same_seed_gives_identical_notes_and_other_seeds_differ() {
        assert_eq!(f1(DEFAULT_SEED), f1(DEFAULT_SEED));
        assert_ne!(f1(1).text, f1(2).text);
    }

    #[test]
    fn sizes_land_just_past_the_target() {
        for (note, target) in [
            (f1(DEFAULT_SEED), F1_BYTES),
            (f2(DEFAULT_SEED), F2_BYTES),
            (f3(DEFAULT_SEED), F3_BYTES),
        ] {
            assert!(
                note.text.len() >= target,
                "too short: {} < {}",
                note.text.len(),
                target
            );
            assert!(
                note.text.len() < target + 4096,
                "too long: {} for {}",
                note.text.len(),
                target
            );
        }
    }

    #[test]
    fn text_is_plain_ascii_with_lf_endings_and_one_final_newline() {
        let t = f1(DEFAULT_SEED).text;
        assert!(t.is_ascii());
        assert!(!t.contains('\r'));
        assert!(t.ends_with('\n'));
        assert!(!t.ends_with("\n\n"));
        assert!(
            t.starts_with("# ")
                || t.starts_with("## ")
                || t.starts_with("### ")
                || t.starts_with("#### ")
        );
    }

    #[test]
    fn statistics_agree_with_the_text() {
        let note = f2(DEFAULT_SEED);
        let t = &note.text;
        let heading = t
            .lines()
            .filter(|l| {
                l.starts_with("# ")
                    || l.starts_with("## ")
                    || l.starts_with("### ")
                    || l.starts_with("#### ")
            })
            .count() as u64;
        assert_eq!(heading, kind_lines(&note, BlockKind::Heading));
        let fences = t.lines().filter(|l| l.starts_with("```")).count() as u64;
        let fenced_blocks = note.stats.blocks[BlockKind::Code.index()]
            + note.stats.blocks[BlockKind::Mermaid.index()];
        assert_eq!(fences, 2 * fenced_blocks);
        let mermaid = t.lines().filter(|l| *l == "```mermaid").count() as u64;
        assert_eq!(mermaid, note.stats.blocks[BlockKind::Mermaid.index()]);
        let callouts = t.lines().filter(|l| l.starts_with("> [!")).count() as u64;
        assert_eq!(callouts, note.stats.blocks[BlockKind::Callout.index()]);
        let math = t.lines().filter(|l| *l == "$$").count() as u64;
        assert_eq!(math, 2 * note.stats.blocks[BlockKind::Math.index()]);
        let table = t.lines().filter(|l| l.starts_with('|')).count() as u64;
        assert_eq!(table, kind_lines(&note, BlockKind::Table));
        let images = t.lines().filter(|l| l.starts_with("![")).count() as u64;
        assert_eq!(images, kind_lines(&note, BlockKind::Image));
        let blank = t.lines().filter(|l| l.is_empty()).count() as u64;
        assert_eq!(blank, note.stats.blank_lines);
        let all_lines = t.lines().count() as u64;
        assert_eq!(
            all_lines,
            note.stats.content_lines() + note.stats.blank_lines
        );
    }

    #[test]
    fn every_kind_stays_near_its_target_share_at_every_size() {
        for note in [
            f1(DEFAULT_SEED),
            f2(DEFAULT_SEED),
            f3(DEFAULT_SEED),
            f2(7),
            f2(0),
        ] {
            let total = note.stats.content_lines();
            for k in BlockKind::ALL {
                let expected = total * k.weight() / WEIGHT_SUM;
                let actual = kind_lines(&note, k);
                let diff = actual.abs_diff(expected);
                assert!(
                    diff <= 60,
                    "{k:?}: {actual} lines, expected about {expected} (off by {diff})"
                );
            }
        }
    }

    #[test]
    fn a_1_mb_note_contains_every_kind() {
        let note = f2(DEFAULT_SEED);
        for k in BlockKind::ALL {
            assert!(note.stats.blocks[k.index()] > 0, "no {k:?} block in F2");
        }
    }

    #[test]
    fn small_notes_still_have_the_common_kinds() {
        let note = f1(DEFAULT_SEED);
        for k in [BlockKind::Paragraph, BlockKind::List, BlockKind::Heading] {
            assert!(note.stats.blocks[k.index()] > 0, "no {k:?} block in F1");
        }
    }

    #[test]
    fn paragraph_lines_are_about_80_columns() {
        let note = f2(DEFAULT_SEED);
        let lines = kind_lines(&note, BlockKind::Paragraph);
        let average = note.stats.paragraph_bytes as f64 / lines as f64;
        assert!(
            (70.0..=110.0).contains(&average),
            "average paragraph line is {average} bytes"
        );
    }

    #[test]
    fn about_two_marks_per_paragraph_line_and_a_link_on_every_fifth() {
        let note = f2(DEFAULT_SEED);
        let lines = kind_lines(&note, BlockKind::Paragraph);
        let marks_per_line = note.stats.marks as f64 / lines as f64;
        assert!(
            (1.8..=2.2).contains(&marks_per_line),
            "{marks_per_line} marks per line"
        );
        assert_eq!(note.stats.links + note.stats.wikilinks, lines / 5);
        assert!(
            note.stats.links > 0 && note.stats.wikilinks > 0,
            "both link styles should appear"
        );
    }

    #[test]
    fn blank_lines_are_a_modest_share() {
        let note = f2(DEFAULT_SEED);
        let all = note.stats.content_lines() + note.stats.blank_lines;
        let share = note.stats.blank_lines as f64 / all as f64;
        assert!((0.04..=0.16).contains(&share), "blank share is {share}");
    }

    #[test]
    fn image_references_name_files_in_the_f5_manifest() {
        let names = all_file_names();
        let note = f2(DEFAULT_SEED);
        let mut seen = 0;
        for line in note.text.lines() {
            let name = if let Some(rest) = line.strip_prefix("![[") {
                rest.split('|').next().unwrap_or("")
            } else if let Some(rest) = line.strip_prefix("![") {
                match rest.split("(attachments/").nth(1) {
                    Some(tail) => tail.trim_end_matches(')'),
                    None => continue,
                }
            } else {
                continue;
            };
            assert!(
                names.iter().any(|n| n == name),
                "unknown image name {name:?}"
            );
            seen += 1;
        }
        assert!(seen > 0);
    }

    #[test]
    fn code_fences_are_twenty_lines_and_tables_have_five_columns() {
        let note = f2(DEFAULT_SEED);
        let lines: Vec<&str> = note.text.lines().collect();
        let mut i = 0;
        let mut checked = 0;
        while i < lines.len() {
            let l = lines[i];
            if l.starts_with("```") {
                let close = lines[i + 1..]
                    .iter()
                    .position(|x| *x == "```")
                    .expect("closing fence");
                if l == "```mermaid" {
                    assert_eq!(close, 5, "mermaid body should have 5 lines");
                } else {
                    assert_eq!(close, 20, "fenced code should have 20 lines");
                    checked += 1;
                }
                i += close + 2;
            } else {
                if l.starts_with('|') {
                    assert_eq!(l.matches('|').count(), 6, "five columns: {l}");
                }
                i += 1;
            }
        }
        assert!(checked > 0);
    }
}
