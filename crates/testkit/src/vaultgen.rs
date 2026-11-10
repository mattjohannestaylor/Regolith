//! Synthetic vaults of 1,000, 10,000 and 50,000 notes with links, tags, tasks, images and PDFs
//! (section 7.3, item 4; the 50,000-note vault is the budget fixture of 7.5 and REQ-VLT-10).
//!
//! A vault is a pure function of a [`VaultSpec`]. Each file is generated on demand from its index, so a
//! 50,000-note vault never has to exist in memory (it is about 100 MB on disk) and the digest of any one
//! file is stable. Nothing generated is committed. Write one to disk with [`VaultSpec::write_to`] or
//! `regolith-fixtures vault`.
//!
//! What is in it:
//! - notes in three folder depths, a few at the root, named `Word <index>` so every name is unique and a
//!   link to note `j` can be written without generating note `j`;
//! - links that favour low-numbered notes (a few popular notes and a long tail, as in real vaults):
//!   plain wikilinks, aliased ones, heading links and markdown links with `%20` in the path, plus an
//!   unresolved link in about one note in thirty-one;
//! - frontmatter with tags and aliases on every fifth note, inline tags, tasks with emoji metadata,
//!   CJK and Arabic text in some notes;
//! - small PNG images and one-page PDFs with extractable text, linked from notes.

use std::io;
use std::path::Path;

use crate::images::encode_png_gray;
use crate::rng::Rng;
use crate::text::WORDS;

const TAGS: &[&str] = &[
    "project",
    "idea",
    "reference",
    "journal",
    "meeting",
    "area/health",
    "area/work",
];

/// How big a vault is and how it is seeded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VaultSpec {
    /// Seed for all content.
    pub seed: u64,
    /// Number of notes.
    pub notes: usize,
    /// One image for every this many notes (0 for none).
    pub image_every: usize,
    /// One PDF for every this many notes (0 for none).
    pub pdf_every: usize,
}

/// A file of a generated vault.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultFile {
    /// Path relative to the vault root, `/`-separated.
    pub path: String,
    /// Exact bytes.
    pub bytes: Vec<u8>,
}

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
        None => String::new(),
    }
}

/// The unique name of note `i`, without folder or extension: `River 42`.
pub fn note_stem(i: usize) -> String {
    let word = WORDS[i.wrapping_mul(7919).wrapping_add(13) % WORDS.len()];
    format!("{} {i}", capitalize(word))
}

fn folder_of(i: usize) -> String {
    let area = i % 12;
    let sub = (i / 12) % 8;
    match i % 3 {
        0 => format!("area-{area:02}"),
        1 => format!("area-{area:02}/sub-{sub}"),
        _ => format!("area-{area:02}/sub-{sub}/deep-{}", (i / 96) % 5),
    }
}

/// The path of note `i`: every fiftieth note is at the root, the rest in one of three folder depths.
pub fn note_path(i: usize) -> String {
    let stem = note_stem(i);
    if i.is_multiple_of(50) {
        format!("{stem}.md")
    } else {
        format!("{}/{stem}.md", folder_of(i))
    }
}

/// The path of image `k`.
pub fn image_path(k: usize) -> String {
    format!("attachments/img-{k:04}.png")
}

/// The path of PDF `k`.
pub fn pdf_path(k: usize) -> String {
    format!("attachments/doc-{k:03}.pdf")
}

/// A note index skewed towards small numbers, never `not`. Needs at least two notes.
fn pick_target(rng: &mut Rng, n: usize, not: usize) -> usize {
    loop {
        let a = rng.below(n as u64);
        let b = rng.below(n as u64);
        let j = ((a * b) / n as u64) as usize;
        if j != not {
            return j;
        }
    }
}

fn words(rng: &mut Rng, count: usize) -> String {
    let mut s = String::new();
    for i in 0..count {
        if i > 0 {
            s.push(' ');
        }
        let word: &&str = rng.pick(WORDS);
        s.push_str(word);
    }
    s
}

/// A one-page PDF whose page shows `text` (printable ASCII). Offsets in the cross-reference table are
/// computed, so PDF readers open it without repair.
pub fn minimal_pdf(text: &str) -> Vec<u8> {
    let escaped = text
        .replace('\\', "\\\\")
        .replace('(', "\\(")
        .replace(')', "\\)");
    let stream = format!("BT /F1 12 Tf 72 720 Td ({escaped}) Tj ET");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
        format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    let mut out = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", i + 1));
    }
    let xref = out.len();
    out.push_str(&format!(
        "xref\n0 {}\n0000000000 65535 f \n",
        objects.len() + 1
    ));
    for offset in offsets {
        out.push_str(&format!("{offset:010} 00000 n \n"));
    }
    out.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
        objects.len() + 1
    ));
    out.into_bytes()
}

impl VaultSpec {
    /// A vault of `notes` notes with an image per 25 notes and a PDF per 100.
    pub fn new(seed: u64, notes: usize) -> VaultSpec {
        VaultSpec {
            seed,
            notes,
            image_every: 25,
            pdf_every: 100,
        }
    }

    /// 1,000 notes.
    pub fn small(seed: u64) -> VaultSpec {
        VaultSpec::new(seed, 1_000)
    }

    /// 10,000 notes.
    pub fn medium(seed: u64) -> VaultSpec {
        VaultSpec::new(seed, 10_000)
    }

    /// 50,000 notes.
    pub fn large(seed: u64) -> VaultSpec {
        VaultSpec::new(seed, 50_000)
    }

    /// Number of images.
    pub fn image_count(&self) -> usize {
        if self.image_every == 0 {
            0
        } else {
            self.notes.div_ceil(self.image_every)
        }
    }

    /// Number of PDFs.
    pub fn pdf_count(&self) -> usize {
        if self.pdf_every == 0 {
            0
        } else {
            self.notes.div_ceil(self.pdf_every)
        }
    }

    /// Total files.
    pub fn file_count(&self) -> usize {
        self.notes + self.image_count() + self.pdf_count()
    }

    /// Note `i` (`i < notes`).
    pub fn note(&self, i: usize) -> VaultFile {
        let mut rng = Rng::derive(self.seed, &format!("vault-note-{i}"));
        let stem = note_stem(i);
        let mut s = String::new();
        if i.is_multiple_of(5) {
            let tag_a = *rng.pick(TAGS);
            let tag_b = *rng.pick(TAGS);
            let status = if rng.chance(1, 2) { "open" } else { "done" };
            s.push_str(&format!(
                "---\ntags: [{tag_a}, {tag_b}]\naliases: [\"Alias {i}\"]\nstatus: {status}\n---\n"
            ));
        }
        s.push_str(&format!("# {stem}\n\n"));
        let paragraphs = rng.range_inclusive(2, 6);
        for p in 0..paragraphs {
            s.push_str(&words(&mut rng, 9));
            if self.notes >= 2 {
                for _ in 0..rng.range_inclusive(0, 2) {
                    let j = pick_target(&mut rng, self.notes, i);
                    let target = note_stem(j);
                    match rng.below(20) {
                        0..=11 => s.push_str(&format!(" [[{target}]]")),
                        12..=14 => s.push_str(&format!(" [[{target}|{}]]", words(&mut rng, 2))),
                        15..=16 => s.push_str(&format!(" [[{target}#Section]]")),
                        _ => {
                            let path = note_path(j).replace(' ', "%20");
                            s.push_str(&format!(" [{}]({path})", words(&mut rng, 2)));
                        }
                    }
                }
            }
            s.push(' ');
            s.push_str(&words(&mut rng, 6));
            if p % 3 == 0 && i.is_multiple_of(3) {
                let tag = *rng.pick(TAGS);
                s.push_str(&format!(" #{tag}"));
            }
            s.push_str("\n\n");
        }
        if i.is_multiple_of(4) {
            for t in 0..rng.range_inclusive(1, 3) {
                let month = rng.range_inclusive(1, 12);
                let day = rng.range_inclusive(1, 28);
                if t == 0 {
                    s.push_str(&format!(
                        "- [ ] {} \u{1F4C5} 2026-{month:02}-{day:02}\n",
                        words(&mut rng, 4)
                    ));
                } else {
                    s.push_str(&format!(
                        "- [x] {} \u{2705} 2026-{month:02}-{day:02}\n",
                        words(&mut rng, 3)
                    ));
                }
            }
            s.push('\n');
        }
        if self.image_every > 0 && i.is_multiple_of(self.image_every) {
            s.push_str(&format!("![[img-{:04}.png|300]]\n\n", i / self.image_every));
        }
        if self.pdf_every > 0 && i.is_multiple_of(self.pdf_every) {
            s.push_str(&format!(
                "See [[doc-{:03}.pdf#page=1]].\n\n",
                i / self.pdf_every
            ));
        }
        if i % 40 == 7 {
            s.push_str(&format!("\u{65E5}\u{672C}\u{8A9E}\u{306E}\u{30C6}\u{30AD}\u{30B9}\u{30C8} \u{691C}\u{7D22}\u{306E}\u{8A66}\u{9A13} {i}\n\n"));
        }
        if i % 97 == 3 {
            s.push_str(&format!("\u{645}\u{631}\u{62D}\u{628}\u{627} \u{628}\u{627}\u{644}\u{639}\u{627}\u{644}\u{645} {i}\n\n"));
        }
        if i.is_multiple_of(31) {
            s.push_str(&format!("Unresolved: [[Missing Note {i}]]\n"));
        }
        VaultFile {
            path: note_path(i),
            bytes: s.into_bytes(),
        }
    }

    /// Image `k` (`k < image_count()`): a 32 by 32 grayscale PNG.
    pub fn image(&self, k: usize) -> VaultFile {
        let shift = (Rng::derive(self.seed, &format!("vault-image-{k}")).below(200)) as u32;
        let bytes = encode_png_gray(32, 32, move |x, y| ((x * 5 + y * 3 + shift) % 256) as u8);
        VaultFile {
            path: image_path(k),
            bytes,
        }
    }

    /// PDF `k` (`k < pdf_count()`): one page of text.
    pub fn pdf(&self, k: usize) -> VaultFile {
        let mut rng = Rng::derive(self.seed, &format!("vault-pdf-{k}"));
        let text = format!("Document {k} {}", words(&mut rng, 8));
        VaultFile {
            path: pdf_path(k),
            bytes: minimal_pdf(&text),
        }
    }

    /// Every file: notes, then images, then PDFs.
    pub fn files(&self) -> impl Iterator<Item = VaultFile> + '_ {
        let notes = (0..self.notes).map(move |i| self.note(i));
        let images = (0..self.image_count()).map(move |k| self.image(k));
        let pdfs = (0..self.pdf_count()).map(move |k| self.pdf(k));
        notes.chain(images).chain(pdfs)
    }

    /// Write the whole vault under `root`. Returns the number of files written.
    pub fn write_to(&self, root: &Path) -> io::Result<usize> {
        let mut count = 0;
        for file in self.files() {
            let full = root.join(&file.path);
            if let Some(parent) = full.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&full, &file.bytes)?;
            count += 1;
        }
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::images::inspect_png;
    use crate::rng::DEFAULT_SEED;
    use crate::tempdir::TempDir;
    use std::collections::{BTreeMap, BTreeSet};

    fn text(file: &VaultFile) -> String {
        String::from_utf8(file.bytes.clone()).expect("notes are UTF-8")
    }

    /// Wikilink targets (before `|` and `#`) written in a note.
    fn wikilink_targets(note: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut rest = note;
        while let Some(start) = rest.find("[[") {
            let after = &rest[start + 2..];
            let Some(end) = after.find("]]") else { break };
            let inner = &after[..end];
            let target = inner.split(['|', '#']).next().unwrap_or("");
            out.push(target.to_string());
            rest = &after[end + 2..];
        }
        out
    }

    #[test]
    fn counts_follow_the_spec() {
        let s = VaultSpec::small(DEFAULT_SEED);
        assert_eq!((s.notes, s.image_count(), s.pdf_count()), (1_000, 40, 10));
        assert_eq!(s.file_count(), 1_050);
        assert_eq!(VaultSpec::medium(1).notes, 10_000);
        assert_eq!(VaultSpec::large(1).notes, 50_000);
        assert_eq!(
            VaultSpec {
                seed: 1,
                notes: 10,
                image_every: 0,
                pdf_every: 0
            }
            .file_count(),
            10
        );
        assert_eq!(s.files().count(), s.file_count());
    }

    #[test]
    fn files_are_reproducible_and_depend_on_the_seed() {
        let a = VaultSpec::small(1);
        assert_eq!(a.note(17), a.note(17));
        assert_ne!(a.note(17).bytes, VaultSpec::small(2).note(17).bytes);
        assert_eq!(a.image(3), a.image(3));
        assert_eq!(a.pdf(2), a.pdf(2));
        assert_eq!(
            a.note(17).path,
            VaultSpec::small(2).note(17).path,
            "paths never depend on the seed"
        );
    }

    #[test]
    fn every_path_is_valid_and_unique() {
        let s = VaultSpec::small(DEFAULT_SEED);
        let mut seen = BTreeSet::new();
        for f in s.files() {
            assert!(
                !f.path.is_empty() && !f.path.starts_with('/') && !f.path.contains('\\'),
                "{}",
                f.path
            );
            assert!(
                f.path
                    .split('/')
                    .all(|p| !p.is_empty() && p != "." && p != ".."),
                "{}",
                f.path
            );
            assert!(seen.insert(f.path.clone()), "duplicate path {}", f.path);
        }
        assert_eq!(seen.len(), s.file_count());
    }

    #[test]
    fn folders_have_three_depths_and_some_notes_sit_at_the_root() {
        let depths: BTreeSet<usize> = (0..300)
            .map(|i| note_path(i).matches('/').count())
            .collect();
        assert_eq!(depths, BTreeSet::from([0, 1, 2, 3]));
    }

    #[test]
    fn every_link_resolves_except_the_deliberate_ones() {
        let s = VaultSpec {
            seed: DEFAULT_SEED,
            notes: 500,
            image_every: 25,
            pdf_every: 100,
        };
        let stems: BTreeSet<String> = (0..s.notes).map(note_stem).collect();
        let attachments: BTreeSet<String> = (0..s.image_count())
            .map(|k| format!("img-{k:04}.png"))
            .chain((0..s.pdf_count()).map(|k| format!("doc-{k:03}.pdf")))
            .collect();
        let (mut resolved, mut missing) = (0, 0);
        for i in 0..s.notes {
            for target in wikilink_targets(&text(&s.note(i))) {
                if stems.contains(&target) || attachments.contains(&target) {
                    resolved += 1;
                } else {
                    assert!(
                        target.starts_with("Missing Note "),
                        "note {i} links to {target:?}, which does not exist"
                    );
                    missing += 1;
                }
            }
        }
        assert!(resolved > 800, "{resolved} resolved links");
        assert!(
            (10..=25).contains(&missing),
            "about one note in 31 has an unresolved link: {missing}"
        );
    }

    #[test]
    fn markdown_links_point_at_real_files_with_encoded_spaces() {
        let s = VaultSpec {
            seed: DEFAULT_SEED,
            notes: 300,
            image_every: 25,
            pdf_every: 100,
        };
        let paths: BTreeSet<String> = (0..s.notes).map(note_path).collect();
        let mut seen = 0;
        for i in 0..s.notes {
            let t = text(&s.note(i));
            let mut rest = t.as_str();
            while let Some(at) = rest.find("](") {
                let after = &rest[at + 2..];
                let end = after.find(')').expect("a closing parenthesis");
                let path = after[..end].replace("%20", " ");
                assert!(paths.contains(&path), "note {i} links to missing {path:?}");
                assert!(!after[..end].contains(' '), "spaces must be encoded");
                seen += 1;
                rest = &after[end..];
            }
        }
        assert!(seen > 50, "{seen} markdown links");
    }

    #[test]
    fn links_favour_popular_notes() {
        let s = VaultSpec {
            seed: DEFAULT_SEED,
            notes: 1000,
            image_every: 0,
            pdf_every: 0,
        };
        let index_of: BTreeMap<String, usize> = (0..s.notes).map(|i| (note_stem(i), i)).collect();
        let mut hits = vec![0usize; s.notes];
        for i in 0..s.notes {
            for t in wikilink_targets(&text(&s.note(i))) {
                if let Some(j) = index_of.get(&t) {
                    hits[*j] += 1;
                }
            }
        }
        let total: usize = hits.iter().sum();
        let top: usize = hits[..100].iter().sum();
        assert!(total > 1500, "{total} links");
        assert!(
            top * 100 / total >= 25,
            "the first 10% of notes get {}% of the links",
            top * 100 / total
        );
    }

    #[test]
    fn the_content_mix_is_present() {
        let s = VaultSpec {
            seed: DEFAULT_SEED,
            notes: 400,
            image_every: 25,
            pdf_every: 100,
        };
        let all: Vec<String> = (0..s.notes).map(|i| text(&s.note(i))).collect();
        let count = |needle: &str| all.iter().filter(|t| t.contains(needle)).count();
        assert_eq!(
            all.iter().filter(|t| t.starts_with("---\n")).count(),
            80,
            "frontmatter on every fifth note"
        );
        assert!(count("tags: [") == 80 && count("aliases: [\"Alias ") == 80);
        assert!(count("- [ ] ") >= 90 && count("- [x] ") > 50, "tasks");
        assert!(count("\u{1F4C5} 2026-") >= 90, "emoji metadata");
        assert!(count(" #") > 20, "inline tags");
        assert_eq!(count("![[img-"), 16);
        assert_eq!(count("[[doc-"), 4);
        assert!(count("\u{65E5}\u{672C}\u{8A9E}") >= 9, "CJK");
        assert!(count("\u{645}\u{631}\u{62D}\u{628}\u{627}") >= 4, "Arabic");
    }

    #[test]
    fn attachments_are_valid_files() {
        let s = VaultSpec::small(DEFAULT_SEED);
        for k in [0, 1, s.image_count() - 1] {
            let f = s.image(k);
            let info = inspect_png(&f.bytes).expect("valid png");
            assert_eq!((info.width, info.height), (32, 32));
        }
        let pdf = s.pdf(3);
        assert!(pdf.path == "attachments/doc-003.pdf" && pdf.bytes.starts_with(b"%PDF-1.4\n"));
    }

    #[test]
    fn the_minimal_pdf_has_correct_offsets_and_escaping() {
        let bytes = minimal_pdf("a(b)c\\d");
        let t = String::from_utf8(bytes.clone()).expect("ascii");
        assert!(t.ends_with("%%EOF\n"));
        assert!(
            t.contains("(a\\(b\\)c\\\\d) Tj"),
            "parentheses and backslashes are escaped: {t}"
        );
        let startxref: usize = t
            .rsplit("startxref\n")
            .next()
            .expect("startxref")
            .lines()
            .next()
            .expect("offset")
            .parse()
            .expect("number");
        assert!(
            t[startxref..].starts_with("xref\n0 6\n"),
            "startxref points at the table"
        );
        let table = &t[startxref..];
        let entries: Vec<&str> = table.lines().skip(2).take(6).collect();
        assert_eq!(entries[0], "0000000000 65535 f ");
        for (n, entry) in entries.iter().enumerate().skip(1) {
            let offset: usize = entry[..10].parse().expect("offset");
            assert!(
                t[offset..].starts_with(&format!("{n} 0 obj\n")),
                "object {n} is at {offset}"
            );
            assert_eq!(entry.len(), 19, "twenty bytes with the newline: {entry:?}");
        }
        let length: usize = t
            .split("/Length ")
            .nth(1)
            .expect("length")
            .split(' ')
            .next()
            .expect("number")
            .parse()
            .expect("number");
        let start = t.find("stream\n").expect("stream keyword") + "stream\n".len();
        let end = t.find("\nendstream").expect("endstream keyword");
        assert_eq!(
            t[start..end].len(),
            length,
            "the declared /Length is the stream's length"
        );
    }

    #[test]
    fn write_to_creates_exactly_the_files_of_the_spec() {
        let s = VaultSpec {
            seed: 5,
            notes: 60,
            image_every: 25,
            pdf_every: 30,
        };
        let dir = TempDir::new("vaultgen").expect("temp dir");
        assert_eq!(s.write_to(dir.path()).expect("write"), s.file_count());
        for f in s.files().take(10) {
            assert_eq!(dir.read(&f.path).expect("read back"), f.bytes);
        }
        let on_disk = dir
            .list()
            .expect("list")
            .into_iter()
            .filter(|p| p.ends_with(".md") || p.ends_with(".png") || p.ends_with(".pdf"))
            .count();
        assert_eq!(on_disk, s.file_count());
    }
}
