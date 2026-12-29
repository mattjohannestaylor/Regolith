//! The index itself: documents, postings, link tables, search and the quick switcher.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;

use regolith_markdown_syntax::PropertyValue;
use regolith_markdown_vault_core::{
    LinkCandidate, Resolution, VaultPath, fold_name, resolve_link_among,
};

use crate::contract::{
    AppointmentRow, Backlink, BlockIdRow, Change, Field, FileInfo, Filter, HeadingRow, Index,
    IndexError, IndexOptions, IndexSource, LinkRow, MATCH_STEPS, Mention, NoteInfo, PropertyRow,
    Query, SearchHit, SearchOptions, Snippet, SwitchField, SwitchHit, TagCount, TaskRow,
    UpdateReport,
};
use crate::fuzzy::{bounded_distance, max_edits, subsequence_score};
use crate::persist::{self, Stored, StoredDoc};
use crate::regex::Regex;
use crate::text::{
    Doc, F_HEADINGS, F_LINKS, F_TASKS, FIELD_COUNT, Kind, RawPosting, analyze, is_cjk_token,
    line_range, make_snippet, merge_ranges, strip_md_extension, tokenize,
};

const BOOSTS: [f64; FIELD_COUNT] = [1.5, 5.0, 4.0, 3.0, 2.0, 1.0, 1.0, 0.4, 1.0, 0.6, 1.0];
const ALL_FIELDS: u16 = (1 << FIELD_COUNT) - 1 - (1 << F_TASKS);
/// Lines longer than this are skipped by the regular-expression mode, which recurses per character.
const MAX_REGEX_LINE: usize = 8192;
/// Updates between automatic saves of the cache.
const SAVE_EVERY: usize = 32;

/// The modification time recorded for a note that could not be read.
const UNREAD_MTIME: i128 = i128::MIN;

/// FNV-1a. Term evaluation builds maps with hundreds of thousands of small integer keys per query;
/// the default SipHash costs more than the lookups it protects, and the keys are never attacker
/// controlled (they are document ids and field numbers). Not a security boundary.
#[derive(Clone, Copy, Default)]
struct FnvHasher(u64);

impl std::hash::Hasher for FnvHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        let mut h = if self.0 == 0 {
            0xcbf2_9ce4_8422_2325
        } else {
            self.0
        };
        for &b in bytes {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        self.0 = h;
    }

    fn write_u8(&mut self, v: u8) {
        self.write(&[v]);
    }

    fn write_u32(&mut self, v: u32) {
        self.write(&v.to_le_bytes());
    }

    fn write_usize(&mut self, v: usize) {
        self.write(&v.to_le_bytes());
    }
}

type FastBuild = std::hash::BuildHasherDefault<FnvHasher>;
type FastMap<K, V> = HashMap<K, V, FastBuild>;
type FastSet<K> = HashSet<K, FastBuild>;

#[derive(Clone, Copy)]
struct Posting {
    doc: u32,
    field: u8,
    pos: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Res {
    Resolved,
    Ambiguous,
    Unresolved,
}

#[derive(Default)]
struct DocHit {
    score: f64,
    fields: u16,
    fuzzy: bool,
}

#[derive(Default)]
struct TermResult {
    docs: FastMap<u32, DocHit>,
    tokens: HashSet<String>,
}

pub(crate) struct IndexImpl {
    source: Box<dyn IndexSource>,
    cache_dir: Option<PathBuf>,
    docs: Vec<Option<Doc>>,
    by_path: BTreeMap<String, u32>,
    vocab: HashMap<String, Vec<Posting>>,
    total_len: [u64; FIELD_COUNT],
    rows: HashMap<u32, Vec<(LinkRow, Res)>>,
    incoming: HashMap<String, Vec<(u32, usize)>>,
    /// Per-doc link candidates, indexed by doc id, and the folded names that reach each doc.
    /// Kept across updates so a content edit can re-resolve one doc instead of the whole vault
    /// (D224: 81 ms per change on 50k files was all `relink`).
    cands: Vec<Option<LinkCandidate>>,
    keys: HashMap<String, Vec<u32>>,
    opens: HashMap<String, (u32, u64)>,
    tick: u64,
    unsaved: usize,
    /// The thread writing the cache file, if one was started. At most one runs at a time, so an older copy can
    /// never replace a newer one.
    writer: Option<std::thread::JoinHandle<()>>,
    version: u64,
    /// Set when a persisted cache could not be read and was discarded (D358).
    open_notice: Option<String>,
}

pub(crate) fn open(
    source: Box<dyn IndexSource>,
    options: &IndexOptions,
) -> Result<Box<dyn Index>, IndexError> {
    let mut index = IndexImpl {
        source,
        cache_dir: options.cache_dir.clone(),
        docs: Vec::new(),
        by_path: BTreeMap::new(),
        vocab: HashMap::new(),
        total_len: [0; FIELD_COUNT],
        rows: HashMap::new(),
        incoming: HashMap::new(),
        cands: Vec::new(),
        keys: HashMap::new(),
        opens: HashMap::new(),
        tick: 0,
        unsaved: 0,
        writer: None,
        version: 0,
        open_notice: None,
    };
    if let Some(dir) = options.cache_dir.clone() {
        // A cache that cannot be read is discarded and rebuilt; it never stops the application,
        // but corruption is reported through `take_open_notice` rather than hidden (D358).
        match persist::load(&dir) {
            Ok(Some(stored)) => index.restore(stored),
            Ok(None) => {}
            Err(error) => index.open_notice = Some(format!("{error:?}")),
        }
    }
    Ok(Box::new(index))
}

fn lower_preserving(s: &str) -> String {
    let l = s.to_lowercase();
    if l.len() == s.len() {
        l
    } else {
        s.to_ascii_lowercase()
    }
}

/// Every folded name that can reach `doc` in a wikilink: its file name, its stem, each alias and
/// each ancestor folder's name. The one list `relink` used to rebuild for the whole vault.
fn candidate_names(doc: &Doc) -> Vec<String> {
    let file = doc.path.rsplit('/').next().unwrap_or(&doc.path);
    let mut names: Vec<String> = vec![fold_name(file)];
    names.push(fold_name(strip_md_extension(file)));
    for a in &doc.aliases {
        names.push(fold_name(a));
    }
    let mut dir = doc.path.as_str();
    while let Some(i) = dir.rfind('/') {
        dir = &dir[..i];
        names.push(fold_name(dir.rsplit('/').next().unwrap_or(dir)));
    }
    names.sort_unstable();
    names.dedup();
    names
}

/// A doc's link candidate, or `None` when its path is not a valid vault path.
fn link_candidate(doc: &Doc) -> Option<LinkCandidate> {
    VaultPath::new(&doc.path).ok().map(|path| LinkCandidate {
        path,
        aliases: doc.aliases.clone(),
    })
}

fn field_of(f: u8) -> Option<Field> {
    Some(match f {
        0 => Field::Path,
        1 => Field::Title,
        2 => Field::Aliases,
        3 => Field::Headings,
        4 => Field::Tags,
        5 => Field::Properties,
        6 => Field::Body,
        7 => Field::Code,
        8 => Field::Extracted,
        9 => Field::Links,
        _ => return None,
    })
}

fn value_matches(value: &PropertyValue, wanted: &str) -> bool {
    let w = fold_name(wanted);
    let one = |s: &str| fold_name(s) == w;
    match value {
        PropertyValue::Text(t)
        | PropertyValue::Date(t)
        | PropertyValue::DateTime(t)
        | PropertyValue::Other(t) => one(t),
        PropertyValue::List(l) => l.iter().any(|s| one(s)),
        PropertyValue::TypedList(items) => items.iter().any(|v| value_matches(v, wanted)),
        PropertyValue::Number(n) => one(&n.to_string()),
        PropertyValue::Checkbox(b) => one(&b.to_string()),
    }
}

impl IndexImpl {
    fn doc(&self, id: u32) -> Option<&Doc> {
        self.docs.get(id as usize).and_then(Option::as_ref)
    }

    fn doc_by_path(&self, path: &str) -> Option<&Doc> {
        self.by_path.get(path).and_then(|&id| self.doc(id))
    }

    fn restore(&mut self, stored: Stored) {
        for d in stored.docs {
            let kind = Kind::of(&d.path);
            let (note_text, extracted) = if kind == Kind::Note {
                (Some(d.text.unwrap_or_default()), None)
            } else {
                (None, d.text)
            };
            let (doc, postings) = analyze(
                &d.path,
                d.size,
                d.mtime_ns,
                d.created_ns,
                note_text,
                extracted,
            );
            self.add_doc(doc, postings);
        }
        for (path, count, tick) in stored.opens {
            self.opens.insert(path, (count, tick));
        }
        self.tick = stored.tick;
        self.relink();
    }

    fn add_doc(&mut self, doc: Doc, postings: Vec<RawPosting>) {
        if let Some(&old) = self.by_path.get(&doc.path) {
            self.remove_doc(old);
        }
        let id = self.docs.len() as u32;
        for (field, token, pos) in postings {
            self.vocab.entry(token).or_default().push(Posting {
                doc: id,
                field,
                pos,
            });
        }
        for (i, n) in doc.field_len.iter().enumerate() {
            self.total_len[i] += u64::from(*n);
        }
        self.by_path.insert(doc.path.clone(), id);
        let cand = link_candidate(&doc);
        self.remember_names(id, &doc, cand.is_some());
        if id as usize == self.cands.len() {
            self.cands.push(cand);
        } else {
            self.cands[id as usize] = cand;
        }
        self.docs.push(Some(doc));
    }

    fn remove_doc(&mut self, id: u32) {
        let Some(doc) = self.docs.get_mut(id as usize).and_then(Option::take) else {
            return;
        };
        for token in &doc.tokens {
            if let Some(list) = self.vocab.get_mut(token) {
                list.retain(|p| p.doc != id);
                if list.is_empty() {
                    self.vocab.remove(token);
                }
            }
        }
        for (i, n) in doc.field_len.iter().enumerate() {
            self.total_len[i] = self.total_len[i].saturating_sub(u64::from(*n));
        }
        self.by_path.remove(&doc.path);
        self.forget_names(id, &doc);
        if let Some(slot) = self.cands.get_mut(id as usize) {
            *slot = None;
        }
        self.drop_rows(id);
    }

    /// The folded names that can reach this doc: its file name, its stem, its aliases and every
    /// ancestor folder's name. Sorted and deduplicated, the same list `relink` used to rebuild for
    /// every doc on every change.
    fn remember_names(&mut self, id: u32, doc: &Doc, has_candidate: bool) {
        if !has_candidate {
            return;
        }
        for name in candidate_names(doc) {
            let list = self.keys.entry(name).or_default();
            if !list.contains(&id) {
                list.push(id);
            }
        }
    }

    fn forget_names(&mut self, id: u32, doc: &Doc) {
        for name in candidate_names(doc) {
            if let Some(list) = self.keys.get_mut(&name) {
                list.retain(|&other| other != id);
                if list.is_empty() {
                    self.keys.remove(&name);
                }
            }
        }
    }

    /// Drop one doc's rows and every incoming entry they contributed.
    fn drop_rows(&mut self, id: u32) {
        let Some(old) = self.rows.remove(&id) else {
            return;
        };
        for (row, _) in &old {
            let Some(target) = &row.target else { continue };
            if *target == row.source {
                continue;
            }
            if let Some(list) = self.incoming.get_mut(target) {
                list.retain(|&(source, _)| source != id);
                if list.is_empty() {
                    self.incoming.remove(target);
                }
            }
        }
    }

    /// Resolve every link against the current file set and rebuild the incoming table.
    fn relink(&mut self) {
        self.cands.clear();
        self.cands.resize_with(self.docs.len(), || None);
        self.keys.clear();
        for (id, slot) in self.docs.iter().enumerate() {
            let Some(doc) = slot else { continue };
            let cand = link_candidate(doc);
            if cand.is_some() {
                for name in candidate_names(doc) {
                    self.keys.entry(name).or_default().push(id as u32);
                }
            }
            self.cands[id] = cand;
        }
        let mut rows: HashMap<u32, Vec<(LinkRow, Res)>> = HashMap::new();
        for id in 0..self.docs.len() {
            let Some(doc) = self.doc(id as u32) else {
                continue;
            };
            rows.insert(id as u32, self.resolve_rows(id as u32, doc));
        }
        self.rows = rows;
        self.rebuild_incoming();
    }

    /// Re-resolve ONE doc's outgoing links after a content edit, keeping the candidate names of
    /// every other doc. A content edit cannot change how other docs resolve (the path and aliases
    /// are unchanged — `update` falls back to a full `relink` when an alias changes), so this is
    /// the whole work: 81 ms on a 50k-file vault became one doc's links (D224).
    fn relink_one(&mut self, id: u32) {
        let Some(doc) = self.doc(id).cloned() else {
            return;
        };
        let rows = self.resolve_rows(id, &doc);
        self.drop_rows(id);
        self.rows.insert(id, rows);
        self.add_incoming(id);
    }

    /// One doc's link rows, resolved against the cached candidate names.
    fn resolve_rows(&self, _id: u32, doc: &Doc) -> Vec<(LinkRow, Res)> {
        let Ok(from) = VaultPath::new(&doc.path) else {
            return Vec::new();
        };
        let mut out = Vec::with_capacity(doc.raw_links.len());
        for l in &doc.raw_links {
            let t = fold_name(l.target.trim());
            let t = t.trim_start_matches('/');
            let last = t.rsplit('/').next().unwrap_or(t).to_string();
            let stem = strip_md_extension(&last).to_string();
            let mut idxs: Vec<u32> = Vec::new();
            for k in [&last, &stem] {
                if let Some(v) = self.keys.get(k) {
                    idxs.extend(v.iter().copied());
                }
            }
            idxs.sort_unstable();
            idxs.dedup();
            let subset: Vec<LinkCandidate> = idxs
                .iter()
                .filter_map(|&i| self.cands.get(i as usize).and_then(Clone::clone))
                .collect();
            let (target, res) = match resolve_link_among(&from, l, &subset) {
                Resolution::Resolved(p) => (Some(p.as_str().to_string()), Res::Resolved),
                Resolution::Ambiguous(_) => (None, Res::Ambiguous),
                Resolution::Unresolved => (None, Res::Unresolved),
            };
            out.push((
                LinkRow {
                    source: doc.path.clone(),
                    range: l.range.clone(),
                    target_text: l.target.clone(),
                    target,
                    fragment: l.fragment.clone(),
                    kind: l.kind,
                },
                res,
            ));
        }
        out
    }

    /// Add one doc's resolved rows to the incoming table.
    fn add_incoming(&mut self, id: u32) {
        let Some(rows) = self.rows.get(&id) else {
            return;
        };
        let entries: Vec<(String, usize)> = rows
            .iter()
            .enumerate()
            .filter_map(|(i, (row, _))| {
                let target = row.target.as_ref()?;
                (*target != row.source).then(|| (target.clone(), i))
            })
            .collect();
        for (target, i) in entries {
            self.incoming.entry(target).or_default().push((id, i));
        }
    }

    fn rebuild_incoming(&mut self) {
        let mut incoming: HashMap<String, Vec<(u32, usize)>> = HashMap::new();
        let mut ids: Vec<&u32> = self.rows.keys().collect();
        ids.sort_unstable();
        for id in ids {
            for (i, (row, _)) in self.rows[id].iter().enumerate() {
                if let Some(t) = &row.target
                    && *t != row.source
                {
                    incoming.entry(t.clone()).or_default().push((*id, i));
                }
            }
        }
        self.incoming = incoming;
    }

    /// Read and index one file, unless the note's text is the one the index has. Gives the number of files read
    /// and whether the index changed.
    fn index_file(
        &mut self,
        path: &str,
        size: u64,
        mtime_ns: i128,
        created_ns: Option<i128>,
    ) -> Result<(usize, bool), IndexError> {
        let kind = Kind::of(path);
        let (doc, postings, reads) = if kind == Kind::Note {
            // One note that cannot be read must not keep the whole vault from opening (D360). It is
            // listed without text, with a time no file has, so the next reconcile tries it again.
            match self.source.read(path) {
                Ok(bytes) => {
                    let text = String::from_utf8_lossy(&bytes).into_owned();
                    // The watcher reports the app's own saves too, a moment after the save itself updated the
                    // index; and a sync can touch files without changing them.
                    let known = self.by_path.get(path).copied();
                    if let Some(doc) = known
                        .and_then(|id| self.docs.get_mut(id as usize))
                        .and_then(Option::as_mut)
                        .filter(|doc| doc.mtime_ns != UNREAD_MTIME && doc.text == text)
                    {
                        let size = bytes.len() as u64;
                        if (doc.mtime_ns, doc.size, doc.created_ns) != (mtime_ns, size, created_ns)
                        {
                            doc.mtime_ns = mtime_ns;
                            doc.size = size;
                            doc.created_ns = created_ns;
                            self.unsaved += 1;
                        }
                        return Ok((1, false));
                    }
                    let (d, p) = analyze(
                        path,
                        bytes.len() as u64,
                        mtime_ns,
                        created_ns,
                        Some(text),
                        None,
                    );
                    (d, p, 1)
                }
                Err(_) => {
                    let (d, p) = analyze(
                        path,
                        size,
                        UNREAD_MTIME,
                        created_ns,
                        Some(String::new()),
                        None,
                    );
                    (d, p, 0)
                }
            }
        } else {
            let extracted = self.source.extracted_text(path).unwrap_or(None);
            let (d, p) = analyze(path, size, mtime_ns, created_ns, None, extracted);
            (d, p, 0)
        };
        self.add_doc(doc, postings);
        Ok((reads, true))
    }

    fn stored(&self) -> Stored {
        let docs = self
            .by_path
            .values()
            .filter_map(|&id| self.doc(id))
            .map(|d| StoredDoc {
                path: d.path.clone(),
                size: d.size,
                mtime_ns: d.mtime_ns,
                created_ns: d.created_ns,
                text: if d.kind == Kind::Note {
                    Some(d.text.clone())
                } else {
                    d.extracted.clone()
                },
            })
            .collect();
        let mut opens: Vec<(String, u32, u64)> = self
            .opens
            .iter()
            .map(|(p, (c, t))| (p.clone(), *c, *t))
            .collect();
        opens.sort();
        Stored {
            docs,
            opens,
            tick: self.tick,
        }
    }

    /// Write the cache file on a thread of its own: it holds the text of the whole vault, and an update runs on
    /// the window's thread. While a write is running this one is left for the next change, or for the close.
    fn save(&mut self) {
        let Some(dir) = self.cache_dir.clone() else {
            self.unsaved = 0;
            return;
        };
        if self.writer.as_ref().is_some_and(|w| !w.is_finished()) {
            return;
        }
        let stored = self.stored();
        // A cache that cannot be written costs speed at the next start, nothing else.
        self.writer = std::thread::Builder::new()
            .name("index-cache".to_string())
            .spawn(move || {
                let _ = persist::save(&dir, &stored);
            })
            .ok();
        if self.writer.is_some() {
            self.unsaved = 0;
        }
    }

    fn avg_len(&self, field: u8) -> f64 {
        let n = self.by_path.len().max(1) as f64;
        (self.total_len[field as usize] as f64 / n).max(1.0)
    }

    fn bm25(&self, tf: f64, field: u8, doc: &Doc) -> f64 {
        let (k1, b) = (1.2, 0.75);
        let len = f64::from(doc.field_len[field as usize]);
        tf * (k1 + 1.0) / (tf + k1 * (1.0 - b + b * len / self.avg_len(field)))
    }

    fn eval_term(
        &self,
        term: &crate::contract::Term,
        last: bool,
        allowed: u16,
        exact_only: bool,
    ) -> TermResult {
        let mut result = TermResult::default();
        let toks: Vec<String> = tokenize(&term.text).into_iter().map(|t| t.text).collect();
        if toks.is_empty() {
            return result;
        }
        // (doc, field) to (weighted frequency, has an exact or prefix match)
        let mut agg: FastMap<(u32, u8), (f64, bool)> = FastMap::default();
        // Docs reached by an exact or prefix key, collected in the same posting walk that fills
        // `agg`; the fuzzy flag needs them later and a second walk over every posting was waste.
        let mut exact_docs: FastSet<u32> = FastSet::default();
        let ok = |field: u8| allowed & (1 << field) != 0;
        if toks.len() == 1 {
            let t = &toks[0];
            let cjk = is_cjk_token(t);
            let single_cjk = cjk && t.chars().count() == 1;
            let edits = if exact_only || cjk {
                0
            } else {
                usize::from(max_edits(&term.text))
            };
            let t_chars: Vec<char> = t.chars().collect();
            let mut matched: Vec<(&String, f64, bool)> = Vec::new();
            if let Some((k, _)) = self.vocab.get_key_value(t) {
                matched.push((k, 1.0, true));
            }
            if !exact_only && (last || edits > 0 || single_cjk) {
                let mut kc: Vec<char> = Vec::new();
                for key in self.vocab.keys() {
                    if key == t {
                        continue;
                    }
                    if (last && key.starts_with(t.as_str()))
                        || (single_cjk && key.contains(t.as_str()))
                    {
                        matched.push((key, 0.9, true));
                    } else if edits > 0 && !is_cjk_token(key) {
                        kc.clear();
                        kc.extend(key.chars());
                        if bounded_distance(&t_chars, &kc, edits).is_some() {
                            matched.push((key, 0.5, false));
                        }
                    }
                }
            }
            // One map slot per posting is the upper bound; reserving once avoids rehashing the
            // whole aggregation on every growth step of a common term.
            let postings: usize = matched.iter().map(|(k, _, _)| self.vocab[*k].len()).sum();
            agg.reserve(postings);
            result.docs.reserve(self.docs.len().min(postings));
            for (key, weight, exact) in matched {
                let exactish = key == t
                    || (last && key.starts_with(t.as_str()))
                    || (is_cjk_token(t) && key.contains(t.as_str()));
                result.tokens.insert(key.clone());
                for p in &self.vocab[key] {
                    if !ok(p.field) {
                        continue;
                    }
                    let e = agg.entry((p.doc, p.field)).or_insert((0.0, false));
                    e.0 += weight;
                    e.1 |= exact;
                    if exactish {
                        exact_docs.insert(p.doc);
                    }
                }
            }
        } else {
            let mut sets: Vec<FastSet<(u32, u8, u32)>> = Vec::new();
            for t in &toks[1..] {
                match self.vocab.get(t) {
                    Some(list) => sets.push(list.iter().map(|p| (p.doc, p.field, p.pos)).collect()),
                    None => return result,
                }
            }
            let Some(first) = self.vocab.get(&toks[0]) else {
                return result;
            };
            for p in first.iter().filter(|p| ok(p.field)) {
                let all = sets
                    .iter()
                    .enumerate()
                    .all(|(i, s)| s.contains(&(p.doc, p.field, p.pos + 1 + i as u32)));
                if all {
                    let e = agg.entry((p.doc, p.field)).or_insert((0.0, false));
                    e.0 += 1.0;
                    e.1 = true;
                }
            }
            for t in &toks {
                result.tokens.insert(t.clone());
            }
        }
        let n = self.by_path.len().max(1) as f64;
        let mut df: FastSet<u32> = FastSet::default();
        df.reserve(agg.len().min(n as usize));
        for (d, _) in agg.keys() {
            df.insert(*d);
        }
        let dfn = df.len() as f64;
        let idf = (1.0 + (n - dfn + 0.5) / (dfn + 0.5)).ln();
        for ((d, f), (tf, _)) in agg {
            let Some(doc) = self.doc(d) else { continue };
            let e = result.docs.entry(d).or_default();
            e.score += BOOSTS[f as usize] * idf * self.bm25(tf, f, doc);
            e.fields |= 1 << f;
        }
        // A document is fuzzy for this term only when none of its matches was exact or a prefix.
        // `exact_docs` was filled by the posting walk above; the multi-token path matches whole
        // phrases only, so every document it reached is exact.
        if toks.len() != 1 {
            exact_docs.extend(result.docs.keys().copied());
        }
        for (d, hit) in result.docs.iter_mut() {
            hit.fuzzy = !exact_docs.contains(d);
        }
        result
    }

    fn passes(&self, doc: &Doc, filters: &[Filter]) -> bool {
        filters.iter().all(|f| match f {
            Filter::Tag(t) => {
                let t = fold_name(t.trim_start_matches('#'));
                doc.tags.iter().any(|x| {
                    let x = fold_name(x);
                    x == t || x.starts_with(&format!("{t}/"))
                })
            }
            Filter::Path(p) => fold_name(&doc.path).contains(&fold_name(p)),
            Filter::File(p) => {
                let name = doc.path.rsplit('/').next().unwrap_or(&doc.path);
                fold_name(name).contains(&fold_name(p))
            }
            Filter::Property { key, value } => doc.props.iter().any(|p| {
                p.key.eq_ignore_ascii_case(key)
                    && (value.is_empty() || value_matches(&p.value, value))
            }),
            Filter::InHeading => !doc.headings.is_empty(),
            Filter::IsTask => !doc.tasks.is_empty(),
            Filter::Kind(k) => doc.kind.name() == k.to_lowercase(),
        })
    }

    fn snippets_for(&self, doc: &Doc, tokens: &HashSet<String>, count: usize) -> Vec<Snippet> {
        if count == 0 || doc.text.is_empty() {
            return Vec::new();
        }
        let ranges: Vec<Range<usize>> = tokenize(&doc.text)
            .into_iter()
            .filter(|t| tokens.contains(&t.text))
            .map(|t| t.range)
            .collect();
        pick_snippets(&doc.text, ranges, count, true)
    }
}

/// Choose up to `count` snippets, one per line, from the match ranges.
fn pick_snippets(
    text: &str,
    ranges: Vec<Range<usize>>,
    count: usize,
    fallback: bool,
) -> Vec<Snippet> {
    let merged = merge_ranges(ranges);
    if merged.is_empty() {
        if !fallback {
            return Vec::new();
        }
        let line = line_range(text, 0);
        let end = (0..=line.end.min(200))
            .rev()
            .find(|&i| text.is_char_boundary(i))
            .unwrap_or(0);
        return vec![Snippet {
            text: text[..end].to_string(),
            highlights: Vec::new(),
            line: 0,
            range: 0..0,
        }];
    }
    let mut out = Vec::new();
    let mut last_line_end = None;
    for (i, m) in merged.iter().enumerate() {
        let line = line_range(text, m.start);
        if last_line_end == Some(line.end) {
            continue;
        }
        last_line_end = Some(line.end);
        out.push(make_snippet(text, &merged, i));
        if out.len() >= count {
            break;
        }
    }
    out
}

impl Index for IndexImpl {
    fn version(&self) -> u64 {
        self.version
    }

    fn notes(&self) -> Vec<NoteInfo> {
        self.by_path
            .values()
            .filter_map(|&id| self.doc(id))
            .filter(|d| d.kind == Kind::Note)
            .map(|d| NoteInfo {
                path: d.path.clone(),
                size: d.size,
                mtime_ns: d.mtime_ns,
                title: d.title.clone(),
                aliases: d.aliases.clone(),
                tags: d.tags.clone(),
                words: d.text.split_whitespace().count(),
            })
            .collect()
    }

    fn files(&self) -> Vec<FileInfo> {
        self.by_path
            .values()
            .filter_map(|&id| self.doc(id))
            .map(|d| FileInfo {
                path: d.path.clone(),
                size: d.size,
                mtime_ns: d.mtime_ns,
                created_ns: d.created_ns,
                kind: match d.kind {
                    Kind::Note => crate::contract::FileKind::Note,
                    Kind::Pdf => crate::contract::FileKind::Pdf,
                    Kind::Image => crate::contract::FileKind::Image,
                    Kind::Base => crate::contract::FileKind::Base,
                    Kind::Other => crate::contract::FileKind::Other,
                },
            })
            .collect()
    }

    fn update(&mut self, changes: &[Change]) -> Result<UpdateReport, IndexError> {
        self.version += 1;
        let mut report = UpdateReport::default();
        // D224: a content edit to a file that already exists cannot change how any OTHER file's
        // links resolve (its path and aliases are the same), so only its own rows are re-resolved.
        // A new or removed path, or a changed alias, can change resolution for everyone: full
        // `relink`. Both paths end in the same rows/incoming state; this only skips the walk.
        let mut full = false;
        let mut edited: Vec<u32> = Vec::new();
        // D191: ask only about the paths that changed. Walking the whole vault here made every
        // file notification cost a full scan even with an OS watcher.
        for change in changes {
            match change {
                Change::Upsert(path) => match self.source.stat(path)? {
                    Some(file) => {
                        let old_aliases = self
                            .by_path
                            .get(path)
                            .and_then(|&id| self.doc(id))
                            .map(|d| d.aliases.clone());
                        let (read, changed) =
                            self.index_file(path, file.size, file.mtime_ns, file.created_ns)?;
                        report.files_read += read;
                        if !changed {
                            report.files_unchanged += 1;
                            continue;
                        }
                        report.files_indexed += 1;
                        let new_aliases = self
                            .by_path
                            .get(path)
                            .and_then(|&id| self.doc(id))
                            .map(|d| d.aliases.clone());
                        match (old_aliases, new_aliases) {
                            (Some(before), Some(after)) if before == after => {
                                if let Some(&id) = self.by_path.get(path) {
                                    edited.push(id);
                                }
                            }
                            _ => full = true,
                        }
                    }
                    None => {
                        if let Some(&id) = self.by_path.get(path) {
                            self.remove_doc(id);
                            report.files_removed += 1;
                        }
                        full = true;
                    }
                },
                Change::Remove(path) => {
                    if let Some(&id) = self.by_path.get(path) {
                        self.remove_doc(id);
                        report.files_removed += 1;
                    }
                    full = true;
                }
            }
        }
        if report.files_indexed + report.files_removed > 0 {
            if full {
                self.relink();
            } else {
                for id in edited {
                    self.relink_one(id);
                }
            }
            self.unsaved += report.files_indexed + report.files_removed;
            if self.unsaved >= SAVE_EVERY {
                self.save();
            }
        }
        Ok(report)
    }

    fn reconcile(&mut self) -> Result<UpdateReport, IndexError> {
        self.version += 1;
        let mut report = UpdateReport::default();
        let files = self.source.files()?;
        let listed: HashSet<&str> = files.iter().map(|f| f.path.as_str()).collect();
        let gone: Vec<u32> = self
            .by_path
            .iter()
            .filter(|(p, _)| !listed.contains(p.as_str()))
            .map(|(_, &id)| id)
            .collect();
        for id in gone {
            self.remove_doc(id);
            report.files_removed += 1;
        }
        for f in &files {
            let stale = match self.doc_by_path(&f.path) {
                None => true,
                Some(d) => {
                    if d.size != f.size || d.mtime_ns != f.mtime_ns || d.created_ns != f.created_ns
                    {
                        true
                    } else if d.kind != Kind::Note {
                        d.extracted != self.source.extracted_text(&f.path).unwrap_or(None)
                    } else {
                        false
                    }
                }
            };
            if stale {
                let (read, changed) = self.index_file(&f.path, f.size, f.mtime_ns, f.created_ns)?;
                report.files_read += read;
                if changed {
                    report.files_indexed += 1;
                } else {
                    report.files_unchanged += 1;
                }
            } else {
                report.files_unchanged += 1;
            }
        }
        if report.files_indexed + report.files_removed > 0 {
            self.relink();
            self.unsaved += report.files_indexed + report.files_removed;
            self.save();
        }
        Ok(report)
    }

    fn rebuild(&mut self) -> Result<UpdateReport, IndexError> {
        self.version += 1;
        self.docs.clear();
        self.by_path.clear();
        self.vocab.clear();
        self.total_len = [0; FIELD_COUNT];
        self.rows.clear();
        self.incoming.clear();
        // Do not keep the old candidate names/candidates: they are rebuilt from the new docs,
        // and stale ids must not be there for `relink_one` if a reconcile stops halfway.
        self.cands.clear();
        self.keys.clear();
        self.reconcile()
    }

    fn search(&self, query: &Query, options: &SearchOptions) -> Result<Vec<SearchHit>, IndexError> {
        let mut allowed = ALL_FIELDS;
        if query.filters.contains(&Filter::InHeading) {
            allowed = 1 << F_HEADINGS;
        }
        if query.filters.contains(&Filter::IsTask) {
            allowed = if allowed == 1 << F_HEADINGS {
                allowed | (1 << F_TASKS)
            } else {
                1 << F_TASKS
            };
        }
        let positives: Vec<&crate::contract::Term> =
            query.terms.iter().filter(|t| !t.negated).collect();
        let mut results: Vec<TermResult> = Vec::new();
        for (i, t) in positives.iter().enumerate() {
            results.push(self.eval_term(t, i + 1 == positives.len(), allowed, false));
        }
        let mut excluded: HashSet<u32> = HashSet::new();
        for t in query.terms.iter().filter(|t| t.negated) {
            let r = self.eval_term(t, false, ALL_FIELDS & !(1 << F_LINKS), true);
            excluded.extend(r.docs.keys().copied());
        }
        let candidates: Vec<u32> = if results.is_empty() {
            self.by_path.values().copied().collect()
        } else {
            let mut ids: Vec<u32> = results[0].docs.keys().copied().collect();
            ids.retain(|id| results.iter().all(|r| r.docs.contains_key(id)));
            ids
        };
        let mut hits: Vec<SearchHit> = Vec::new();
        let mut highlight: HashSet<String> = HashSet::new();
        for r in &results {
            highlight.extend(r.tokens.iter().cloned());
        }
        // Rank first, materialise only what the caller keeps. Building a `SearchHit` (a cloned path
        // and a `fields` vector) for every candidate and sorting those moved 50k strings and
        // allocations per query; the ranked tuples keep the same order and are cheap to move.
        let mut ranked: Vec<(f64, &str, u16, bool)> = Vec::with_capacity(candidates.len());
        for id in candidates {
            if excluded.contains(&id) {
                continue;
            }
            let Some(doc) = self.doc(id) else { continue };
            if !self.passes(doc, &query.filters) {
                continue;
            }
            let (mut score, mut mask, mut fuzzy) = (0.0f64, 0u16, false);
            for r in &results {
                if let Some(h) = r.docs.get(&id) {
                    score += h.score;
                    mask |= h.fields;
                    fuzzy |= h.fuzzy;
                }
            }
            let incoming = self.incoming.get(&doc.path).map_or(0, Vec::len).min(20) as f64;
            let base = (score + 0.01 * incoming).min(999.0);
            ranked.push((
                if fuzzy { base } else { 1000.0 + base },
                doc.path.as_str(),
                mask,
                fuzzy,
            ));
        }
        let order = |a: &(f64, &str, u16, bool), b: &(f64, &str, u16, bool)| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.1.cmp(b.1))
        };
        // Only the best `limit` are returned, so partition before sorting: the full sort of 50k
        // candidates was most of this phase.
        if ranked.len() > options.limit {
            ranked.select_nth_unstable_by(options.limit, order);
            ranked.truncate(options.limit);
        }
        ranked.sort_unstable_by(order);
        for &(score, path, mask, fuzzy) in &ranked {
            let fields: Vec<Field> = (0..FIELD_COUNT as u8)
                .filter(|f| mask & (1 << f) != 0)
                .filter_map(field_of)
                .collect();
            hits.push(SearchHit {
                path: path.to_string(),
                score,
                snippets: Vec::new(),
                fields,
                fuzzy,
            });
        }
        if !results.is_empty() {
            for hit in &mut hits {
                if let Some(doc) = self.doc_by_path(&hit.path) {
                    hit.snippets = self.snippets_for(doc, &highlight, options.snippets_per_note);
                }
            }
        }
        Ok(hits)
    }

    fn search_exact(
        &self,
        pattern: &str,
        regex: bool,
        options: &SearchOptions,
    ) -> Result<Vec<SearchHit>, IndexError> {
        let compiled = if regex {
            Some(
                Regex::new(pattern)
                    .map_err(|e| IndexError::Source(format!("invalid regular expression: {e}")))?,
            )
        } else {
            None
        };
        if pattern.is_empty() {
            return Ok(Vec::new());
        }
        let mut hits: Vec<SearchHit> = Vec::new();
        for &id in self.by_path.values() {
            let Some(doc) = self.doc(id) else { continue };
            if doc.text.is_empty() {
                continue;
            }
            let ranges: Vec<Range<usize>> = match &compiled {
                None => doc
                    .text
                    .match_indices(pattern)
                    .map(|(i, m)| i..i + m.len())
                    .collect(),
                Some(re) => {
                    let mut all = Vec::new();
                    let mut offset = 0;
                    for line in doc.text.split_inclusive('\n') {
                        let body = line.trim_end_matches(['\n', '\r']);
                        if body.chars().count() <= MAX_REGEX_LINE {
                            // A pattern such as `(a+)+$` backtracks without bound; the
                            // step budget stops it on this line instead of hanging.
                            re.set_fuel(MATCH_STEPS);
                            for r in re.find_all(body) {
                                all.push(offset + r.start..offset + r.end);
                            }
                        }
                        offset += line.len();
                    }
                    all
                }
            };
            if ranges.is_empty() {
                continue;
            }
            let count = ranges.len();
            let snippets = pick_snippets(&doc.text, ranges, options.snippets_per_note, false);
            hits.push(SearchHit {
                path: doc.path.clone(),
                score: count as f64,
                snippets,
                fields: vec![if doc.kind == Kind::Note {
                    Field::Body
                } else {
                    Field::Extracted
                }],
                fuzzy: false,
            });
        }
        hits.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.path.cmp(&b.path))
        });
        hits.truncate(options.limit);
        Ok(hits)
    }

    fn quick_switch(&self, input: &str, limit: usize) -> Vec<SwitchHit> {
        let q = fold_name(input.trim());
        let newest = self.opens.values().map(|v| v.1).max().unwrap_or(0);
        let boost = |path: &str| -> u32 {
            match self.opens.get(path) {
                Some(&(count, tick)) => {
                    let age = newest.saturating_sub(tick).min(9) as u32;
                    20 + count.min(10) * 4 + (9 - age)
                }
                None => 0,
            }
        };
        let file_text = |d: &Doc| -> String {
            let name = d.path.rsplit('/').next().unwrap_or(&d.path);
            if d.kind == Kind::Note {
                strip_md_extension(name).to_string()
            } else {
                name.to_string()
            }
        };
        let mut hits: Vec<SwitchHit> = Vec::new();
        for doc in self.docs.iter().flatten() {
            if q.is_empty() {
                hits.push(SwitchHit {
                    path: doc.path.clone(),
                    matched: SwitchField::FileName,
                    matched_text: file_text(doc),
                    score: boost(&doc.path),
                });
                continue;
            }
            let mut best: Option<(u32, SwitchField, String)> = None;
            let mut consider = |field: SwitchField, text: &str| {
                let score = subsequence_score(&q, &fold_name(text)).map(|s| match field {
                    // A note is looked for by its name first (D360).
                    SwitchField::Heading => s / 4,
                    _ => s,
                });
                if let Some(s) = score
                    && best.as_ref().is_none_or(|b| s > b.0)
                {
                    best = Some((s, field, text.to_string()));
                }
            };
            consider(SwitchField::FileName, &file_text(doc));
            if doc.kind == Kind::Note {
                consider(SwitchField::Title, &doc.title);
                for a in &doc.aliases {
                    consider(SwitchField::Alias, a);
                }
                for h in &doc.headings {
                    consider(SwitchField::Heading, &h.text);
                }
            }
            if let Some((s, field, text)) = best {
                hits.push(SwitchHit {
                    path: doc.path.clone(),
                    matched: field,
                    matched_text: text,
                    score: s + boost(&doc.path),
                });
            }
        }
        hits.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.path.cmp(&b.path)));
        hits.truncate(limit);
        hits
    }

    fn record_open(&mut self, path: &str) {
        self.tick += 1;
        let e = self.opens.entry(path.to_string()).or_insert((0, 0));
        e.0 = e.0.saturating_add(1);
        e.1 = self.tick;
        self.unsaved += 1;
    }

    fn file_count(&self) -> usize {
        self.by_path.len()
    }

    fn take_open_notice(&mut self) -> Option<String> {
        self.open_notice.take()
    }

    fn links_from(&self, path: &str) -> Vec<LinkRow> {
        self.by_path
            .get(path)
            .and_then(|id| self.rows.get(id))
            .map(|v| v.iter().map(|(r, _)| r.clone()).collect())
            .unwrap_or_default()
    }

    fn links_to(&self, path: &str) -> Vec<LinkRow> {
        let mut out: Vec<LinkRow> = self
            .incoming
            .get(path)
            .map(|v| {
                v.iter()
                    .filter_map(|(id, i)| self.rows.get(id).and_then(|r| r.get(*i)))
                    .map(|(r, _)| r.clone())
                    .collect()
            })
            .unwrap_or_default();
        out.sort_by(|a, b| {
            a.source
                .cmp(&b.source)
                .then(a.range.start.cmp(&b.range.start))
        });
        out
    }

    fn backlinks(&self, path: &str) -> Vec<Backlink> {
        self.links_to(path)
            .into_iter()
            .map(|row| {
                let snippet = self
                    .doc_by_path(&row.source)
                    .map(|d| d.text[line_range(&d.text, row.range.start)].to_string())
                    .unwrap_or_default();
                Backlink {
                    source: row.source,
                    range: row.range,
                    snippet,
                }
            })
            .collect()
    }

    fn unresolved_links(&self) -> Vec<LinkRow> {
        let mut out = Vec::new();
        for &id in self.by_path.values() {
            if let Some(rows) = self.rows.get(&id) {
                out.extend(
                    rows.iter()
                        .filter(|(_, res)| *res == Res::Unresolved)
                        .map(|(r, _)| r.clone()),
                );
            }
        }
        out
    }

    fn orphans(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (path, &id) in &self.by_path {
            let Some(doc) = self.doc(id) else { continue };
            if doc.kind != Kind::Note || self.incoming.contains_key(path) {
                continue;
            }
            let outgoing = self.rows.get(&id).is_some_and(|rows| {
                rows.iter()
                    .any(|(r, _)| r.target.as_deref() != Some(path.as_str()))
            });
            if !outgoing {
                out.push(path.clone());
            }
        }
        out
    }

    fn unlinked_mentions(&self, path: &str) -> Vec<Mention> {
        let Some(me) = self.doc_by_path(path) else {
            return Vec::new();
        };
        let stem = path.rsplit('/').next().unwrap_or(path);
        let stem = strip_md_extension(stem);
        let mut names: Vec<String> = Vec::new();
        for n in std::iter::once(me.title.as_str())
            .chain(std::iter::once(stem))
            .chain(me.aliases.iter().map(String::as_str))
        {
            let n = n.trim();
            if n.chars().count() >= 2
                && !names
                    .iter()
                    .any(|x| lower_preserving(x) == lower_preserving(n))
            {
                names.push(n.to_string());
            }
        }
        let mut out = Vec::new();
        for &id in self.by_path.values() {
            let Some(doc) = self.doc(id) else { continue };
            if doc.kind != Kind::Note || doc.path == path {
                continue;
            }
            let lower = lower_preserving(&doc.text);
            let mut found: Vec<(Range<usize>, String)> = Vec::new();
            for name in &names {
                let nl = lower_preserving(name);
                for (i, m) in lower.match_indices(nl.as_str()) {
                    let range = i..i + m.len();
                    if !doc.text.is_char_boundary(range.start)
                        || !doc.text.is_char_boundary(range.end)
                    {
                        continue;
                    }
                    let before = doc.text[..range.start].chars().next_back();
                    let after = doc.text[range.end..].chars().next();
                    if before.is_some_and(char::is_alphanumeric)
                        || after.is_some_and(char::is_alphanumeric)
                    {
                        continue;
                    }
                    if doc
                        .masks
                        .iter()
                        .any(|mk| mk.start < range.end && range.start < mk.end)
                    {
                        continue;
                    }
                    found.push((range, name.clone()));
                }
            }
            found.sort_by_key(|(r, _)| r.start);
            let mut last_end = 0;
            for (range, name) in found {
                if range.start < last_end {
                    continue;
                }
                last_end = range.end;
                out.push(Mention {
                    source: doc.path.clone(),
                    range,
                    matched: name,
                });
            }
        }
        out
    }

    fn tags(&self) -> Vec<TagCount> {
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for doc in self.docs.iter().flatten() {
            for t in &doc.tags {
                *counts.entry(t.clone()).or_default() += 1;
            }
        }
        counts
            .into_iter()
            .map(|(name, notes)| TagCount { name, notes })
            .collect()
    }

    fn headings(&self, path: &str) -> Vec<HeadingRow> {
        self.doc_by_path(path)
            .map(|d| d.headings.clone())
            .unwrap_or_default()
    }

    fn block_ids(&self, path: &str) -> Vec<BlockIdRow> {
        self.doc_by_path(path)
            .map(|d| d.block_ids.clone())
            .unwrap_or_default()
    }

    fn properties(&self, path: &str) -> Vec<PropertyRow> {
        self.doc_by_path(path)
            .map(|d| d.props.clone())
            .unwrap_or_default()
    }

    fn tasks(&self) -> Vec<TaskRow> {
        self.by_path
            .values()
            .filter_map(|&id| self.doc(id))
            .flat_map(|d| d.tasks.iter().cloned())
            .collect()
    }

    fn appointments(&self) -> Vec<AppointmentRow> {
        self.by_path
            .values()
            .filter_map(|&id| self.doc(id))
            .flat_map(|d| d.appointments.iter().cloned())
            .collect()
    }
}

impl Drop for IndexImpl {
    fn drop(&mut self) {
        // Wait for a running write first, or it would replace the newer file written here.
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
        if self.unsaved > 0
            && let Some(dir) = &self.cache_dir
        {
            let _ = persist::save(dir, &self.stored());
        }
    }
}
