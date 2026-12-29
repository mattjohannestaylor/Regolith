//! Acceptance tests for `index` (task G0-6), written from the specification: REQ-SRCH-1 to 10,
//! REQ-LNK-2, 3 and 7, REQ-VLT-10 and AC-SRCH-4 (rebuilding gives the same results).
//!
//! The tests use an in-memory `IndexSource`, so they need `open_index` and nothing else. `open_index`
//! and the two pure functions are `todo!()` until Gate 1 task B5; these tests fail until then and
//! must pass unedited afterwards. Where the specification is silent, the expectation is marked `[A]`.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use regolith_markdown_index::{
    Change, Field, Filter, Index, IndexError, IndexOptions, IndexSource, Query, SearchHit,
    SearchOptions, SourceFile, Term, max_edits, open_index, parse_query,
};
use regolith_markdown_syntax::{LinkFragment, LinkKind, PropertyValue};
use regolith_markdown_testkit::tempdir::TempDir;

// ---- an in-memory source ------------------------------------------------------------------------------

#[derive(Default)]
struct State {
    files: BTreeMap<String, (Vec<u8>, i128)>,
    extracted: BTreeMap<String, String>,
    clock: i128,
}

#[derive(Clone, Default)]
struct MemorySource {
    state: Arc<Mutex<State>>,
    reads: Arc<AtomicUsize>,
    walks: Arc<AtomicUsize>,
}

impl MemorySource {
    fn new(files: &[(&str, &str)]) -> MemorySource {
        let s = MemorySource::default();
        for (path, text) in files {
            s.set(path, text);
        }
        s
    }
    fn set(&self, path: &str, text: &str) {
        let mut st = self.state.lock().expect("lock");
        st.clock += 1_000;
        let at = st.clock;
        st.files
            .insert(path.to_string(), (text.as_bytes().to_vec(), at));
    }
    fn set_extracted(&self, path: &str, text: &str) {
        self.state
            .lock()
            .expect("lock")
            .extracted
            .insert(path.to_string(), text.to_string());
    }
    fn remove(&self, path: &str) {
        self.state.lock().expect("lock").files.remove(path);
    }
    fn reads(&self) -> usize {
        self.reads.load(Ordering::SeqCst)
    }
    fn walks(&self) -> usize {
        self.walks.load(Ordering::SeqCst)
    }
}

impl IndexSource for MemorySource {
    fn files(&self) -> Result<Vec<SourceFile>, IndexError> {
        self.walks.fetch_add(1, Ordering::SeqCst);
        let st = self.state.lock().expect("lock");
        Ok(st
            .files
            .iter()
            .map(|(p, (b, m))| SourceFile {
                path: p.clone(),
                size: b.len() as u64,
                mtime_ns: *m,
                created_ns: Some(*m),
            })
            .collect())
    }
    fn stat(&self, path: &str) -> Result<Option<SourceFile>, IndexError> {
        let st = self.state.lock().expect("lock");
        Ok(st.files.get(path).map(|(b, m)| SourceFile {
            path: path.to_string(),
            size: b.len() as u64,
            mtime_ns: *m,
            created_ns: Some(*m),
        }))
    }
    fn read(&self, path: &str) -> Result<Vec<u8>, IndexError> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        let st = self.state.lock().expect("lock");
        st.files
            .get(path)
            .map(|(b, _)| b.clone())
            .ok_or_else(|| IndexError::NotFound(path.to_string()))
    }
    fn extracted_text(&self, path: &str) -> Result<Option<String>, IndexError> {
        Ok(self
            .state
            .lock()
            .expect("lock")
            .extracted
            .get(path)
            .cloned())
    }
}

const NOTES: &[(&str, &str)] = &[
    (
        "Quantum.md",
        "---\naliases: [QM]\ntags: [physics]\nstatus: open\n---\n# Quantum\n\nQuantum mechanics describes small things. #physics/quantum\n\n## Superposition\n\nA state can be a mix. ^sup\n",
    ),
    (
        "Notes/Cooking.md",
        "# Cooking\n\nThe recipe mentions quantum only in passing, once.\n\n- [ ] buy flour \u{1F4C5} 2026-10-20\n",
    ),
    (
        "Notes/Mechanics.md",
        "# Mechanics\n\nClassical mechanics, forces and motion. See [[Quantum]] and [[Missing Note]].\n",
    ),
    (
        "Other/Typos.md",
        "# Typos\n\nThe word quantun is misspelled here.\n",
    ),
    (
        "\u{65E5}\u{672C}\u{8A9E}.md",
        "# \u{65E5}\u{672C}\u{8A9E}\n\n\u{65E5}\u{672C}\u{8A9E}\u{306E}\u{30C6}\u{30AD}\u{30B9}\u{30C8}\u{3092}\u{691C}\u{7D22}\u{3057}\u{307E}\u{3059}\u{3002}\n",
    ),
    ("Code.md", "# Code\n\n```rust\nfn quantum_code() {}\n```\n"),
    ("README.md", "# Read me\n\nHello.\n"),
    ("Running.md", "# Running\n\nrunning fast every morning\n"),
    (
        "Linked.md",
        "# Linked\n\nA note about Quantum Mechanics without a link, and one with [[Quantum]].\n",
    ),
];

fn index_of(source: &MemorySource) -> Box<dyn Index> {
    let mut index = match open_index(Box::new(source.clone()), &IndexOptions::default()) {
        Ok(i) => i,
        Err(e) => panic!("open_index: {e:?}"),
    };
    index
        .reconcile()
        .expect("the first reconcile fills an empty index");
    index
}

fn standard() -> (MemorySource, Box<dyn Index>) {
    let source = MemorySource::new(NOTES);
    let index = index_of(&source);
    (source, index)
}

fn find(index: &dyn Index, input: &str) -> Vec<SearchHit> {
    index
        .search(&parse_query(input), &SearchOptions::default())
        .expect("search")
}

fn paths(hits: &[SearchHit]) -> Vec<&str> {
    hits.iter().map(|h| h.path.as_str()).collect()
}

fn position(hits: &[SearchHit], path: &str) -> usize {
    hits.iter()
        .position(|h| h.path == path)
        .unwrap_or_else(|| panic!("{path} is not in {:?}", paths(hits)))
}

// ---- REQ-SRCH-5: query syntax ----------------------------------------------------------------------------

fn term(text: &str, phrase: bool, negated: bool) -> Term {
    Term {
        text: text.to_string(),
        phrase,
        negated,
    }
}

#[test]
fn req_srch_5_words_phrases_and_negation_parse() {
    assert_eq!(parse_query(""), Query::default());
    assert_eq!(parse_query("   "), Query::default());
    assert_eq!(
        parse_query("hello world").terms,
        vec![term("hello", false, false), term("world", false, false)]
    );
    assert_eq!(
        parse_query("\"exact phrase\" other").terms,
        vec![
            term("exact phrase", true, false),
            term("other", false, false)
        ]
    );
    assert_eq!(
        parse_query("keep -drop").terms,
        vec![term("keep", false, false), term("drop", false, true)]
    );
    assert_eq!(
        parse_query("-\"not this phrase\"").terms,
        vec![term("not this phrase", true, true)]
    );
    assert_eq!(
        parse_query("well-known").terms,
        vec![term("well-known", false, false)],
        "a hyphen inside a word is not a minus"
    );
}

#[test]
fn req_srch_5_filters_parse() {
    let q = parse_query(
        "tag:work path:Projects/ file:readme prop:status=open in:heading is:task kind:pdf",
    );
    assert!(q.terms.is_empty());
    assert_eq!(
        q.filters,
        vec![
            Filter::Tag("work".to_string()),
            Filter::Path("Projects/".to_string()),
            Filter::File("readme".to_string()),
            Filter::Property {
                key: "status".to_string(),
                value: "open".to_string()
            },
            Filter::InHeading,
            Filter::IsTask,
            Filter::Kind("pdf".to_string()),
        ]
    );
    assert_eq!(
        parse_query("tag:#work").filters,
        vec![Filter::Tag("work".to_string())],
        "a leading # is ignored"
    );
    assert_eq!(
        parse_query("path:\"My Folder/\" x").filters,
        vec![Filter::Path("My Folder/".to_string())],
        "a filter value may be quoted"
    );
    let mixed = parse_query("budget tag:finance -draft \"q3 plan\"");
    assert_eq!(
        mixed.terms,
        vec![
            term("budget", false, false),
            term("draft", false, true),
            term("q3 plan", true, false)
        ]
    );
    assert_eq!(mixed.filters, vec![Filter::Tag("finance".to_string())]);
    assert_eq!(
        parse_query("foo:bar").terms,
        vec![term("foo:bar", false, false)],
        "[A] an unknown filter key is an ordinary term"
    );
}

// ---- REQ-SRCH-4: typo tolerance by length ---------------------------------------------------------------

#[test]
fn req_srch_4_the_edit_allowance_follows_the_term_length() {
    for (term, edits) in [
        ("a", 0),
        ("abc", 0),
        ("abcd", 1),
        ("abcdefg", 1),
        ("abcdefgh", 2),
        ("abcdefghijkl", 2),
    ] {
        assert_eq!(max_edits(term), edits, "{term:?}");
    }
    assert_eq!(
        max_edits("\u{65E5}\u{672C}\u{8A9E}"),
        0,
        "length is counted in characters: three is under four"
    );
    assert_eq!(
        max_edits("\u{65E5}\u{672C}\u{8A9E}\u{65E5}"),
        1,
        "four characters, twelve bytes"
    );
    assert_eq!(
        max_edits("caf\u{e9}s"),
        1,
        "an accented letter is one character"
    );
}

#[test]
fn req_srch_4_typos_are_found_within_the_allowance_and_not_beyond() {
    let source = MemorySource::new(&[
        ("a.md", "# A\n\nthe quantum world\n"),
        ("b.md", "# B\n\nphotosynthesis explained\n"),
        ("c.md", "# C\n\nthe cat sat\n"),
    ]);
    let index = index_of(&source);
    assert_eq!(
        paths(&find(index.as_ref(), "qantum world")),
        ["a.md"],
        "one edit in a six-letter word"
    );
    assert_eq!(
        paths(&find(index.as_ref(), "fotosynthesis explained")),
        ["b.md"],
        "two edits (p to f, delete h) in a thirteen-letter word"
    );
    assert!(
        find(index.as_ref(), "fotosyntesis explained").is_empty(),
        "three edits is too many"
    );
    assert!(
        find(index.as_ref(), "cta sat").is_empty(),
        "words under four characters must match exactly"
    );
    assert!(!find(index.as_ref(), "cat sat").is_empty());
}

#[test]
fn req_srch_4_exact_hits_score_above_fuzzy_hits_and_say_so() {
    let source = MemorySource::new(&[
        ("exact.md", "# Exact\n\nquantum here\n"),
        ("typo.md", "# Typo\n\nquantun here\n"),
    ]);
    let index = index_of(&source);
    let hits = find(index.as_ref(), "quantum");
    assert_eq!(paths(&hits), ["exact.md", "typo.md"]);
    assert!(!hits[0].fuzzy && hits[1].fuzzy);
    assert!(hits[0].score > hits[1].score);
}

#[test]
fn req_srch_4_only_the_last_term_matches_by_prefix() {
    let (_s, index) = standard();
    assert!(
        !find(index.as_ref(), "quantum mech").is_empty(),
        "as-you-type: the last term may be a prefix"
    );
    assert!(
        paths(&find(index.as_ref(), "quant mechanics")).is_empty(),
        "a prefix is not allowed on a term that is not last"
    );
}

// ---- REQ-SRCH-2, 3: fields and ranking -----------------------------------------------------------------

#[test]
fn req_srch_3_title_and_headings_outrank_body_and_body_outranks_code() {
    let (_s, index) = standard();
    let hits = find(index.as_ref(), "quantum");
    assert_eq!(
        hits[0].path, "Quantum.md",
        "title, alias, heading and body all match"
    );
    assert!(
        position(&hits, "Quantum.md") < position(&hits, "Notes/Cooking.md"),
        "title above body"
    );
    assert!(
        position(&hits, "Notes/Cooking.md") < position(&hits, "Code.md"),
        "body above code"
    );
    assert!(
        position(&hits, "Notes/Cooking.md") < position(&hits, "Other/Typos.md"),
        "an exact body hit above a fuzzy one"
    );
    let quantum = &hits[0];
    for field in [Field::Title, Field::Headings, Field::Body] {
        assert!(
            quantum.fields.contains(&field),
            "{field:?} in {:?}",
            quantum.fields
        );
    }
    assert!(
        hits[position(&hits, "Code.md")]
            .fields
            .contains(&Field::Code)
    );
}

#[test]
fn req_srch_2_aliases_tags_and_properties_are_searchable() {
    let (_s, index) = standard();
    assert!(
        find(index.as_ref(), "QM")
            .iter()
            .any(|h| h.path == "Quantum.md" && h.fields.contains(&Field::Aliases))
    );
    assert!(paths(&find(index.as_ref(), "physics")).contains(&"Quantum.md"));
    assert!(
        paths(&find(index.as_ref(), "open")).contains(&"Quantum.md"),
        "a property value"
    );
}

#[test]
fn req_srch_2_extracted_text_from_pdfs_is_a_field() {
    let source = MemorySource::new(NOTES);
    source.set("paper.pdf", "%PDF-1.4 binary");
    source.set_extracted("paper.pdf", "an entanglement experiment with photons");
    let index = index_of(&source);
    let hits = find(index.as_ref(), "entanglement");
    assert_eq!(paths(&hits), ["paper.pdf"]);
    assert!(hits[0].fields.contains(&Field::Extracted));
}

// ---- REQ-SRCH-5: query behaviour ---------------------------------------------------------------------

#[test]
fn req_srch_5_phrases_need_adjacent_words_and_negation_excludes() {
    let (_s, index) = standard();
    assert!(paths(&find(index.as_ref(), "\"quantum mechanics\"")).contains(&"Quantum.md"));
    assert!(
        !paths(&find(index.as_ref(), "\"mechanics quantum\"")).contains(&"Quantum.md"),
        "the words must be in order"
    );
    let with = find(index.as_ref(), "mechanics");
    let without = find(index.as_ref(), "mechanics -quantum");
    assert!(
        paths(&with).contains(&"Quantum.md") && !paths(&without).contains(&"Quantum.md"),
        "{:?} {:?}",
        paths(&with),
        paths(&without)
    );
    assert!(!without.is_empty(), "other notes about mechanics remain");
}

#[test]
fn req_srch_5_filters_narrow_the_results() {
    let (source, _) = standard();
    source.set("paper.pdf", "x");
    source.set_extracted("paper.pdf", "quantum experiment");
    source.set("pic.png", "x");
    let index = index_of(&source);
    assert_eq!(paths(&find(index.as_ref(), "tag:physics")), ["Quantum.md"]);
    assert_eq!(
        paths(&find(index.as_ref(), "tag:physics/quantum")),
        ["Quantum.md"]
    );
    assert!(
        paths(&find(index.as_ref(), "tag:physics/quantum")).len() == 1,
        "an inline nested tag"
    );
    let in_notes = find(index.as_ref(), "quantum path:Notes/");
    assert!(
        paths(&in_notes).contains(&"Notes/Cooking.md"),
        "{:?}",
        paths(&in_notes)
    );
    assert!(
        paths(&in_notes).iter().all(|p| p.starts_with("Notes/")),
        "the path filter excludes everything outside Notes/: {:?}",
        paths(&in_notes)
    );
    assert_eq!(paths(&find(index.as_ref(), "file:readme")), ["README.md"]);
    assert_eq!(
        paths(&find(index.as_ref(), "prop:status=open")),
        ["Quantum.md"]
    );
    assert!(paths(&find(index.as_ref(), "prop:status=closed")).is_empty());
    assert_eq!(
        paths(&find(index.as_ref(), "flour is:task")),
        ["Notes/Cooking.md"]
    );
    assert!(
        paths(&find(index.as_ref(), "quantum is:task")).is_empty(),
        "the only task line is about flour"
    );
    assert_eq!(
        paths(&find(index.as_ref(), "quantum kind:pdf")),
        ["paper.pdf"]
    );
    assert!(!paths(&find(index.as_ref(), "quantum kind:note")).contains(&"paper.pdf"));
    let in_heading = find(index.as_ref(), "superposition in:heading");
    assert_eq!(paths(&in_heading), ["Quantum.md"]);
    assert!(
        find(index.as_ref(), "passing in:heading").is_empty(),
        "a word that is only in body text is not in a heading"
    );
}

#[test]
fn req_srch_5_a_tag_filter_also_matches_nested_tags() {
    let source = MemorySource::new(&[
        ("a.md", "---\ntags: [project/alpha]\n---\nbody\n"),
        ("b.md", "---\ntags: [projection]\n---\nbody\n"),
    ]);
    let index = index_of(&source);
    assert_eq!(
        paths(&find(index.as_ref(), "tag:project")),
        ["a.md"],
        "[A] project/alpha is under project; projection is not"
    );
}

// ---- REQ-SRCH-6: grouped results with snippets --------------------------------------------------------

#[test]
fn req_srch_6_results_are_grouped_by_note_with_highlighted_snippets_that_jump_to_the_match() {
    let body: String = (0..8)
        .map(|i| format!("Line {i}: the word zebra appears here.\n\n"))
        .collect();
    let text = format!("# Zoo\n\n{body}");
    let source = MemorySource::new(&[
        ("Zoo.md", text.as_str()),
        ("Other.md", "# Other\n\nzebra once\n"),
    ]);
    let index = index_of(&source);
    let hits = find(index.as_ref(), "zebra");
    let mut unique = paths(&hits);
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), hits.len(), "one hit per note");
    let zoo = &hits[position(&hits, "Zoo.md")];
    assert_eq!(
        zoo.snippets.len(),
        3,
        "up to three snippets, however many matches there are"
    );
    for s in &zoo.snippets {
        assert!(!s.highlights.is_empty());
        for h in &s.highlights {
            assert_eq!(
                s.text[h.clone()].to_lowercase(),
                "zebra",
                "a highlight covers the match"
            );
        }
        assert_eq!(
            text[s.range.clone()].to_lowercase(),
            "zebra",
            "the range is where a jump lands"
        );
        assert_eq!(
            text[..s.range.start].matches('\n').count(),
            s.line,
            "the line number agrees with the range"
        );
    }
    let one = SearchOptions {
        limit: 50,
        snippets_per_note: 1,
    };
    assert_eq!(
        index.search(&parse_query("zebra"), &one).expect("search")[position(&hits, "Zoo.md")]
            .snippets
            .len(),
        1
    );
    let limited = SearchOptions {
        limit: 1,
        snippets_per_note: 3,
    };
    assert_eq!(
        index
            .search(&parse_query("zebra"), &limited)
            .expect("search")
            .len(),
        1
    );
}

// ---- REQ-SRCH-8, 9: CJK, no stemming, exact mode -------------------------------------------------------

#[test]
fn req_srch_8_cjk_text_is_searchable_by_character_ngrams() {
    let (_s, index) = standard();
    for q in [
        "\u{672C}\u{8A9E}",
        "\u{30C6}\u{30AD}",
        "\u{691C}\u{7D22}",
        "\u{65E5}\u{672C}\u{8A9E}\u{306E}",
    ] {
        assert!(
            paths(&find(index.as_ref(), q)).contains(&"\u{65E5}\u{672C}\u{8A9E}.md"),
            "{q}"
        );
    }
    assert!(
        find(index.as_ref(), "\u{672C}\u{30C6}").is_empty(),
        "characters that are not adjacent do not match as a unit"
    );
}

#[test]
fn req_srch_8_there_is_no_stemming_by_default() {
    let (_s, index) = standard();
    assert!(
        paths(&find(index.as_ref(), "run fast")).is_empty(),
        "'run' does not match 'running' when it is not the last term"
    );
    assert_eq!(paths(&find(index.as_ref(), "running fast")), ["Running.md"]);
}

#[test]
fn req_srch_9_exact_and_regex_mode_find_what_tokenization_breaks() {
    let source = MemorySource::new(&[
        ("code.md", "# C\n\nlet x = foo(a, b);\nid: A-12_B\n"),
        ("plain.md", "# P\n\nfoo and bar\n"),
    ]);
    let index = index_of(&source);
    let opts = SearchOptions::default();
    let hits = index
        .search_exact("foo(a, b);", false, &opts)
        .expect("exact");
    assert_eq!(paths(&hits), ["code.md"], "punctuation survives");
    let hits = index
        .search_exact(r"A-\d+_[A-Z]", true, &opts)
        .expect("regex");
    assert_eq!(paths(&hits), ["code.md"]);
    assert!(
        index.search_exact("(", true, &opts).is_err(),
        "an invalid regular expression is an error"
    );
    let jump = &index
        .search_exact("foo(a, b);", false, &opts)
        .expect("exact")[0]
        .snippets[0];
    assert_eq!(
        &"# C\n\nlet x = foo(a, b);\nid: A-12_B\n"[jump.range.clone()],
        "foo(a, b);"
    );
}

#[test]
fn req_srch_9_a_catastrophic_regex_pattern_stops_instead_of_hanging() {
    // D295 integration fix: the delivered test used a line of pure `a`s, which
    // `(a+)+$` matches outright. The catastrophic case is the *failing* tail: a
    // trailing `!` the pattern can never consume, forcing exponential backtracking.
    let text = format!("{}!\n", "a".repeat(60));
    let source = MemorySource::new(&[("a.md", text.as_str())]);
    let index = index_of(&source);
    let opts = SearchOptions::default();
    let hits = index
        .search_exact("(a+)+$", true, &opts)
        .expect("the pattern is valid and must stop, not hang");
    assert!(
        hits.is_empty(),
        "the line ends in !, so the pattern cannot match; fuel must stop the search"
    );
    let deep = "(".repeat(500);
    assert!(
        index.search_exact(&deep, true, &opts).is_err(),
        "nesting past the parser limit is an error"
    );
}

// ---- REQ-SRCH-1, 7, AC-SRCH-4: rebuild, incremental updates, reconcile ----------------------------------

fn summary(hits: &[SearchHit]) -> Vec<(String, bool, Vec<Field>)> {
    hits.iter()
        .map(|h| (h.path.clone(), h.fuzzy, h.fields.clone()))
        .collect()
}

#[test]
fn req_srch_1_rebuilding_gives_the_same_results() {
    let (_s, mut index) = standard();
    let queries = [
        "quantum",
        "mechanics -quantum",
        "tag:physics",
        "\"quantum mechanics\"",
        "qantum",
    ];
    let before: Vec<_> = queries
        .iter()
        .map(|q| summary(&find(index.as_ref(), q)))
        .collect();
    let tags_before = index.tags();
    let links_before = index.links_to("Quantum.md");
    index.rebuild().expect("rebuild");
    let after: Vec<_> = queries
        .iter()
        .map(|q| summary(&find(index.as_ref(), q)))
        .collect();
    assert_eq!(
        before, after,
        "AC-SRCH-4: nothing in the index is the only copy of anything"
    );
    assert_eq!(tags_before, index.tags());
    assert_eq!(links_before, index.links_to("Quantum.md"));
    assert_eq!(index.file_count(), NOTES.len());
}

#[test]
fn req_srch_1_rebuild_after_removing_the_last_file_forgets_its_links() {
    let source = MemorySource::new(&[("a.md", "[[b]] [[c]]\n"), ("b.md", "b\n"), ("c.md", "c\n")]);
    let mut index = index_of(&source);
    assert_eq!(index.links_to("c.md").len(), 1);
    source.remove("c.md");
    index.rebuild().expect("rebuild");
    assert!(
        index.links_to("c.md").is_empty(),
        "a removed note must not keep resolving"
    );
    assert_eq!(index.unresolved_links().len(), 1);
    assert_eq!(
        index
            .links_from("a.md")
            .iter()
            .filter(|l| l.target.is_some())
            .count(),
        1,
        "the link to b still resolves"
    );
}

#[test]
fn req_srch_7_watcher_changes_update_the_index_in_place() {
    let (source, mut index) = standard();
    assert!(find(index.as_ref(), "zeppelin").is_empty());
    source.set("New.md", "# New\n\nA zeppelin note.\n");
    let report = index
        .update(&[Change::Upsert("New.md".to_string())])
        .expect("update");
    assert_eq!((report.files_indexed, report.files_read), (1, 1));
    assert_eq!(paths(&find(index.as_ref(), "zeppelin")), ["New.md"]);
    source.set("New.md", "# New\n\nNow about a dirigible.\n");
    index
        .update(&[Change::Upsert("New.md".to_string())])
        .expect("update");
    assert!(
        find(index.as_ref(), "zeppelin").is_empty()
            && !find(index.as_ref(), "dirigible").is_empty()
    );
    source.remove("New.md");
    let report = index
        .update(&[Change::Remove("New.md".to_string())])
        .expect("update");
    assert_eq!(report.files_removed, 1);
    assert!(find(index.as_ref(), "dirigible").is_empty());
    assert_eq!(index.file_count(), NOTES.len());
}

#[test]
fn req_srch_7_update_stats_only_the_changed_paths() {
    let (source, mut index) = standard();
    let walks = source.walks();
    source.set("New.md", "# New\n\nA zeppelin note.\n");
    let report = index
        .update(&[Change::Upsert("New.md".to_string())])
        .expect("update");
    assert_eq!((report.files_indexed, report.files_read), (1, 1));
    assert_eq!(paths(&find(index.as_ref(), "zeppelin")), ["New.md"]);
    assert_eq!(
        source.walks(),
        walks,
        "D191: one changed path must not re-walk the whole source"
    );
    index.reconcile().expect("the safety reconcile");
    assert!(
        source.walks() > walks,
        "D191: reconcile is still the full safety net"
    );
}

#[test]
fn req_srch_7_reconcile_catches_changes_made_while_the_app_was_closed() {
    let (source, mut index) = standard();
    source.set("Added.md", "# Added\n\nfresh content here\n");
    source.set(
        "Quantum.md",
        "# Quantum\n\nrewritten without the old words\n",
    );
    source.remove("README.md");
    let report = index.reconcile().expect("reconcile");
    assert_eq!((report.files_indexed, report.files_removed), (2, 1));
    assert_eq!(
        report.files_unchanged,
        NOTES.len() - 2,
        "everything else is recognized by fingerprint and not touched"
    );
    assert_eq!(report.files_read, 2, "only the changed files are read");
    assert_eq!(paths(&find(index.as_ref(), "fresh content")), ["Added.md"]);
    assert!(
        find(index.as_ref(), "tag:physics").is_empty(),
        "the rewritten note lost its tag"
    );
    assert!(
        index
            .quick_switch("README", 5)
            .iter()
            .all(|h| h.path != "README.md")
    );
}

// ---- REQ-VLT-10: startup uses persisted metadata ----------------------------------------------------------

#[test]
fn req_vlt_10_a_restart_reads_no_files_and_a_reconcile_reads_only_what_changed() {
    let cache = TempDir::new("index-cache").expect("temp dir");
    let source = MemorySource::new(NOTES);
    let options = IndexOptions {
        cache_dir: Some(cache.path().to_path_buf()),
    };
    {
        let mut first = open_index(Box::new(source.clone()), &options).expect("open");
        first.reconcile().expect("fill");
        assert_eq!(
            source.reads(),
            NOTES.len(),
            "the first fill reads every file once"
        );
    }
    assert!(
        !cache.list().expect("list").is_empty(),
        "the index persisted itself in its cache directory"
    );
    let before = source.reads();
    let mut second = open_index(Box::new(source.clone()), &options).expect("reopen");
    assert_eq!(
        source.reads(),
        before,
        "opening reads no file: it loads persisted metadata"
    );
    assert_eq!(second.file_count(), NOTES.len());
    assert!(
        !find(second.as_ref(), "quantum").is_empty(),
        "and it can answer queries at once"
    );
    let report = second.reconcile().expect("reconcile");
    assert_eq!(
        (report.files_read, report.files_unchanged),
        (0, NOTES.len()),
        "an unchanged vault costs no reads"
    );
    source.set("Notes/Cooking.md", "# Cooking\n\nchanged while closed\n");
    let report = second.reconcile().expect("reconcile");
    assert_eq!(report.files_read, 1);
    assert_eq!(source.reads(), before + 1);
}

#[test]
fn req_vlt_10_a_cache_written_while_notes_change_holds_the_last_change_after_a_close() {
    let cache = TempDir::new("index-writer").expect("temp dir");
    let source = MemorySource::new(NOTES);
    let options = IndexOptions {
        cache_dir: Some(cache.path().to_path_buf()),
    };
    {
        let mut first = open_index(Box::new(source.clone()), &options).expect("open");
        first.reconcile().expect("fill");
        // Enough changes for several writes, faster than one write can finish.
        for n in 0..200 {
            source.set("Notes/Cooking.md", &format!("# Cooking\n\nround{n}\n"));
            first
                .update(&[Change::Upsert("Notes/Cooking.md".to_string())])
                .expect("update");
        }
    }
    let before = source.reads();
    let second = open_index(Box::new(source.clone()), &options).expect("reopen");
    assert_eq!(source.reads(), before, "all of it came from the cache");
    // The search forgives a typo, so "round198" finds round199 too: compare with an index that never had a cache.
    let mut fresh =
        open_index(Box::new(source.clone()), &IndexOptions { cache_dir: None }).expect("open");
    fresh.reconcile().expect("fill");
    for query in ["round199", "round198", "round7"] {
        assert_eq!(
            format!("{:?}", find(second.as_ref(), query)),
            format!("{:?}", find(fresh.as_ref(), query)),
            "{query}"
        );
    }
    assert!(!find(second.as_ref(), "round199").is_empty());
}

#[test]
fn req_vlt_10_a_file_touched_without_a_change_is_not_indexed_again() {
    let source = MemorySource::new(NOTES);
    let mut index =
        open_index(Box::new(source.clone()), &IndexOptions { cache_dir: None }).expect("open");
    index.reconcile().expect("fill");
    let text = "# Cooking\n\nsaffron [[Physics]]\n";
    let upsert = [Change::Upsert("Notes/Cooking.md".to_string())];
    source.set("Notes/Cooking.md", text);
    let first = index.update(&upsert).expect("update");
    assert_eq!((first.files_indexed, first.files_unchanged), (1, 0));
    // Written again with the same text, as the watcher reports the app's own save.
    source.set("Notes/Cooking.md", text);
    let again = index.update(&upsert).expect("update");
    assert_eq!((again.files_indexed, again.files_unchanged), (0, 1));
    assert!(!find(index.as_ref(), "saffron").is_empty());
    let report = index.reconcile().expect("reconcile");
    assert_eq!(report.files_read, 0, "its new time is known");
}

#[test]
fn req_vlt_10_a_note_with_thousands_of_links_is_indexed_in_one_pass() {
    // Every line searched all links of the note: this took seconds.
    let text: String = (0..20_000)
        .map(|n| format!("# Head {n}\n\nwords [[Note {n}]] and `code`\n\n"))
        .collect();
    let source = MemorySource::new(&[("Long.md", text.as_str())]);
    let mut index =
        open_index(Box::new(source.clone()), &IndexOptions { cache_dir: None }).expect("open");
    let began = std::time::Instant::now();
    index.reconcile().expect("fill");
    let took = began.elapsed();
    println!("20,000 links indexed in {took:?}");
    assert!(took.as_millis() < 2_500, "{took:?}");
}

#[test]
fn req_vlt_10_an_unreadable_cache_is_discarded_and_rebuilt() {
    let cache = TempDir::new("index-corrupt").expect("temp dir");
    let source = MemorySource::new(NOTES);
    let options = IndexOptions {
        cache_dir: Some(cache.path().to_path_buf()),
    };
    {
        let mut first = open_index(Box::new(source.clone()), &options).expect("open");
        first.reconcile().expect("fill");
    }
    for relative in cache.list().expect("list") {
        let full = cache.path().join(&relative);
        if full.is_file() {
            std::fs::write(&full, b"garbage, not an index").expect("corrupt it");
        }
    }
    let mut again = open_index(Box::new(source.clone()), &options)
        .expect("a corrupt cache never stops the application");
    again.reconcile().expect("rebuild from the files");
    assert_eq!(again.file_count(), NOTES.len());
    assert!(!find(again.as_ref(), "quantum").is_empty());
}

// ---- REQ-LNK-2, 3, 7: links, backlinks, mentions, completion ---------------------------------------------

#[test]
fn req_lnk_2_the_links_table_has_source_range_target_fragment_and_kind() {
    let source = MemorySource::new(&[
        (
            "a.md",
            "see [[b#Intro]] and ![[pic.png]] and [m](b.md) and [[Nope]]\n",
        ),
        ("b.md", "# Intro\n"),
        ("pic.png", "x"),
    ]);
    let index = index_of(&source);
    let from = index.links_from("a.md");
    assert_eq!(from.len(), 4);
    assert_eq!(from[0].kind, LinkKind::Wikilink);
    assert_eq!(
        (from[0].target.as_deref(), from[0].fragment.clone()),
        (
            Some("b.md"),
            Some(LinkFragment::Heading(vec!["Intro".to_string()]))
        )
    );
    assert_eq!(
        &"see [[b#Intro]] and ![[pic.png]] and [m](b.md) and [[Nope]]\n"[from[0].range.clone()],
        "[[b#Intro]]"
    );
    assert_eq!(
        (from[1].kind, from[1].target.as_deref()),
        (LinkKind::Embed, Some("pic.png"))
    );
    assert_eq!(
        (from[2].kind, from[2].target.as_deref()),
        (LinkKind::Markdown, Some("b.md"))
    );
    assert_eq!(
        (from[3].target_text.as_str(), from[3].target.clone()),
        ("Nope", None)
    );
    assert_eq!(
        index.links_to("b.md").len(),
        2,
        "the wikilink and the markdown link"
    );
    let broken = index.unresolved_links();
    assert_eq!(broken.len(), 1);
    assert_eq!(
        (broken[0].source.as_str(), broken[0].target_text.as_str()),
        ("a.md", "Nope")
    );
}

#[test]
fn req_lnk_2_an_in_place_edit_re_resolves_only_that_documents_links() {
    let source = MemorySource::new(&[("a.md", "[[b]]\n"), ("b.md", "b\n"), ("c.md", "c\n")]);
    let mut index = index_of(&source);
    assert_eq!(index.links_to("b.md").len(), 1);
    // Same path and aliases: only a.md's own rows can change.
    source.set("a.md", "[[c]]\n");
    index
        .update(&[Change::Upsert("a.md".to_string())])
        .expect("update");
    assert!(index.links_to("b.md").is_empty());
    assert_eq!(index.links_to("c.md").len(), 1);
    assert_eq!(index.links_from("a.md").len(), 1);
    assert_eq!(index.links_from("a.md")[0].target.as_deref(), Some("c.md"));
}

#[test]
fn req_lnk_2_a_new_note_resolves_an_existing_broken_link() {
    let source = MemorySource::new(&[("a.md", "[[later]]\n")]);
    let mut index = index_of(&source);
    assert_eq!(
        index.unresolved_links().len(),
        1,
        "nothing to resolve to yet"
    );
    source.set("later.md", "text\n");
    index
        .update(&[Change::Upsert("later.md".to_string())])
        .expect("update");
    assert!(index.unresolved_links().is_empty());
    assert_eq!(index.links_to("later.md").len(), 1);
}

#[test]
fn req_lnk_2_removing_a_note_breaks_the_links_to_it() {
    let source = MemorySource::new(&[("a.md", "[[b]]\n"), ("b.md", "text\n")]);
    let mut index = index_of(&source);
    assert!(index.unresolved_links().is_empty());
    source.remove("b.md");
    index
        .update(&[Change::Remove("b.md".to_string())])
        .expect("update");
    assert!(index.links_to("b.md").is_empty());
    assert_eq!(index.unresolved_links().len(), 1);
}

#[test]
fn req_lnk_2_changing_an_alias_re_resolves_links_to_it() {
    let source = MemorySource::new(&[
        ("a.md", "[[aka]]\n"),
        ("b.md", "---\naliases: [aka]\n---\n\n# B\n"),
    ]);
    let mut index = index_of(&source);
    assert_eq!(index.links_to("b.md").len(), 1, "the alias resolves");
    source.set("b.md", "---\naliases: [other]\n---\n\n# B\n");
    index
        .update(&[Change::Upsert("b.md".to_string())])
        .expect("update");
    assert!(
        index.links_to("b.md").is_empty(),
        "the old alias must stop resolving"
    );
    assert_eq!(index.unresolved_links().len(), 1);
}

#[test]
fn req_lnk_2_orphans_have_no_links_in_or_out() {
    let source = MemorySource::new(&[
        ("a.md", "[[b]]\n"),
        ("b.md", "text\n"),
        ("lonely.md", "nothing here\n"),
    ]);
    let index = index_of(&source);
    assert_eq!(index.orphans(), ["lonely.md"]);
}

#[test]
fn req_lnk_3_backlinks_carry_context() {
    let source = MemorySource::new(&[
        (
            "a.md",
            "first line\nThe important point is [[b]] right here.\nlast\n",
        ),
        ("b.md", "# B\n"),
    ]);
    let index = index_of(&source);
    let back = index.backlinks("b.md");
    assert_eq!(back.len(), 1);
    assert_eq!(back[0].source, "a.md");
    assert_eq!(back[0].snippet, "The important point is [[b]] right here.");
    assert_eq!(
        &"first line\nThe important point is [[b]] right here.\nlast\n"[back[0].range.clone()],
        "[[b]]"
    );
}

#[test]
fn req_lnk_3_unlinked_mentions_use_titles_and_aliases_and_skip_links_and_code() {
    let source = MemorySource::new(&[
        ("Quantum.md", "---\naliases: [QM]\n---\n# Quantum\n"),
        (
            "m.md",
            "I like quantum things, and qm too. Already [[Quantum]] and [[Quantum|quantum]] linked. `quantum` in code.\n\n```\nquantum block\n```\n",
        ),
        (
            "Quantum2.md",
            "# Other\n\nQuantumish is a different word.\n",
        ),
    ]);
    let index = index_of(&source);
    let text = "I like quantum things, and qm too. Already [[Quantum]] and [[Quantum|quantum]] linked. `quantum` in code.\n\n```\nquantum block\n```\n";
    let found = index.unlinked_mentions("Quantum.md");
    let spans: Vec<(&str, &str)> = found
        .iter()
        .map(|m| (m.source.as_str(), &text[m.range.clone()]))
        .filter(|(s, _)| *s == "m.md")
        .collect();
    assert_eq!(
        spans,
        [("m.md", "quantum"), ("m.md", "qm")],
        "case-insensitive, the alias counts, linked spans and code are excluded"
    );
    assert!(
        found.iter().all(|m| m.source != "Quantum2.md"),
        "a longer word is not a mention"
    );
    assert!(
        found.iter().all(|m| m.source != "Quantum.md"),
        "a note does not mention itself"
    );
}

#[test]
fn req_lnk_7_headings_block_ids_and_properties_are_indexed_for_completion() {
    let (_s, index) = standard();
    let headings: Vec<(u8, String)> = index
        .headings("Quantum.md")
        .into_iter()
        .map(|h| (h.level, h.text))
        .collect();
    assert_eq!(
        headings,
        [(1, "Quantum".to_string()), (2, "Superposition".to_string())]
    );
    let ids = index.block_ids("Quantum.md");
    assert_eq!(ids.len(), 1);
    assert_eq!(ids[0].id, "sup");
    let props = index.properties("Quantum.md");
    assert!(
        props
            .iter()
            .any(|p| p.key == "status" && p.value == PropertyValue::Text("open".to_string()))
    );
    assert!(props.iter().any(|p| p.key == "tags"));
    assert!(index.headings("Missing.md").is_empty());
}

#[test]
fn req_srch_11_tags_and_tasks_come_from_the_metadata_store() {
    let (_s, index) = standard();
    let tags = index.tags();
    assert!(tags.iter().any(|t| t.name == "physics" && t.notes == 1));
    assert!(
        tags.iter()
            .any(|t| t.name == "physics/quantum" && t.notes == 1)
    );
    let names: Vec<&str> = tags.iter().map(|t| t.name.as_str()).collect();
    let mut sorted = names.clone();
    sorted.sort_unstable();
    assert_eq!(names, sorted, "sorted by name");
    let tasks = index.tasks();
    assert_eq!(tasks.len(), 1);
    assert_eq!(
        (tasks[0].path.as_str(), tasks[0].line),
        ("Notes/Cooking.md", 4)
    );
    assert!(tasks[0].text.starts_with("- [ ] buy flour"));
    assert_eq!(
        tasks[0].line_start,
        "# Cooking\n\nThe recipe mentions quantum only in passing, once.\n\n".len()
    );
}

// ---- REQ-SRCH-10: the quick switcher ----------------------------------------------------------------------

#[test]
fn req_srch_10_the_quick_switcher_is_fuzzy_over_names_titles_aliases_and_headings() {
    let (_s, index) = standard();
    assert_eq!(
        index.quick_switch("rdm", 5)[0].path,
        "README.md",
        "a subsequence of the file name"
    );
    let by_alias = index.quick_switch("QM", 5);
    assert!(by_alias.iter().any(
        |h| h.path == "Quantum.md" && h.matched == regolith_markdown_index::SwitchField::Alias
    ));
    let by_heading = index.quick_switch("superpos", 5);
    assert!(by_heading.iter().any(|h| h.path == "Quantum.md"
        && h.matched == regolith_markdown_index::SwitchField::Heading
        && h.matched_text == "Superposition"));
    assert!(index.quick_switch("zzzzqq", 5).is_empty());
    assert_eq!(
        index.quick_switch("", 3).len(),
        3,
        "[A] an empty input lists recent and then all notes, up to the limit"
    );
    assert!(
        index.quick_switch("e", 2).len() <= 2,
        "the limit is honoured"
    );
}

#[test]
fn req_srch_10_a_prefix_beats_a_scattered_match() {
    let source = MemorySource::new(&[("Project plan.md", "# x\n"), ("p r o j.md", "# y\n")]);
    let index = index_of(&source);
    assert_eq!(index.quick_switch("proj", 5)[0].path, "Project plan.md");
}

#[test]
fn req_srch_10_a_note_with_the_name_beats_one_with_such_a_heading() {
    let source = MemorySource::new(&[
        ("Daily.md", "# Day\n\n## Plan\n"),
        ("Alpha plan.md", "# x\n"),
    ]);
    let hits = index_of(&source).quick_switch("pla", 5);
    let paths: Vec<&str> = hits.iter().map(|h| h.path.as_str()).collect();
    assert_eq!(paths, ["Alpha plan.md", "Daily.md"]);
}

#[test]
fn req_srch_10_recency_and_frequency_boost_equal_matches() {
    let source = MemorySource::new(&[
        ("alpha one.md", "# a\n"),
        ("alpha two.md", "# b\n"),
        ("alpha three.md", "# c\n"),
    ]);
    let mut index = index_of(&source);
    let before: Vec<String> = index
        .quick_switch("alpha", 5)
        .into_iter()
        .map(|h| h.path)
        .collect();
    assert_eq!(before.len(), 3);
    index.record_open("alpha two.md");
    index.record_open("alpha three.md");
    index.record_open("alpha three.md");
    index.record_open("alpha three.md");
    let after = index.quick_switch("alpha", 5);
    assert_eq!(after[0].path, "alpha three.md", "opened most often");
    assert_eq!(after[1].path, "alpha two.md", "then opened once");
    assert_eq!(after[2].path, "alpha one.md", "then never opened");
}

// ---- REQ-ED-9: the search budget at 50k notes (0.2.32, benchmark) ------------------------------------

/// Benchmark, not a unit test: builds an index over 50,000 generated notes and times 200 word searches. Run with
/// `REGOLITH_BENCH=1 cargo test --release -p regolith-markdown-index --test acceptance req_ed_9_search -- --nocapture`.
/// It prints and skips otherwise. The limit is the `search_p95_50k` budget of 7.5, read from the table in app-model.
#[test]
fn req_ed_9_search_p95_at_50k_notes_is_within_budget() {
    if std::env::var_os("REGOLITH_BENCH").is_none() {
        println!("REQ-ED-9 search benchmark skipped: set REGOLITH_BENCH=1 and run in release mode");
        return;
    }
    let notes: Vec<(String, String)> = (0..50_000u64)
        .map(|i| {
            (
                format!("n{i:05}.md"),
                regolith_markdown_testkit::notes::generate_note(i, 600).text,
            )
        })
        .collect();
    let source = MemorySource::default();
    for (path, text) in &notes {
        source.set(path, text);
    }
    let built = std::time::Instant::now();
    let index = index_of(&source);
    println!(
        "index built over {} notes in {:.1} s",
        notes.len(),
        built.elapsed().as_secs_f64()
    );

    // Words taken from the notes themselves, so that the searches hit something.
    let terms: Vec<String> = notes
        .iter()
        .step_by(250)
        .take(200)
        .filter_map(|(_, text)| {
            text.split_whitespace()
                .map(|w| {
                    w.chars()
                        .filter(|c| c.is_alphanumeric())
                        .collect::<String>()
                        .to_lowercase()
                })
                .find(|w| w.len() >= 4)
        })
        .collect();
    let mut samples_ms: Vec<f64> = Vec::with_capacity(terms.len());
    for term in &terms {
        let query = regolith_markdown_index::parse_query(term);
        let started = std::time::Instant::now();
        let _hits = index
            .search(&query, &SearchOptions::default())
            .expect("the search runs");
        samples_ms.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    samples_ms.sort_by(|a, b| a.partial_cmp(b).expect("no NaN in timings"));
    let p95 = samples_ms[((samples_ms.len() as f64) * 0.95) as usize - 1];
    let limit = regolith_markdown_app_model::budget("search_p95_50k")
        .expect("the search budget is in the table")
        .limit;
    println!(
        "search p95 over {} searches: {p95:.2} ms (budget {limit:.0} ms)",
        samples_ms.len()
    );
    assert!(
        regolith_markdown_app_model::within_budget("search_p95_50k", p95) == Some(true),
        "search p95 {p95:.2} ms is over the {limit:.0} ms budget"
    );
}

// ---- REQ-ED-9: the quick switcher budget at 50k notes (0.2.33, benchmark) ----------------------------

/// Benchmark: times each keystroke of the quick switcher over 50,000 note names. A keystroke does the work the
/// switcher does: score every name against what is typed, keep the matches, and sort them best first. Run with
/// `REGOLITH_BENCH=1 cargo test --release -p regolith-markdown-index --test acceptance req_ed_9_switcher -- --nocapture`.
/// It prints and skips otherwise. The limit is the `switcher_p95_50k` budget of 7.5.
#[test]
fn req_ed_9_switcher_p95_at_50k_names_is_within_budget() {
    if std::env::var_os("REGOLITH_BENCH").is_none() {
        println!(
            "REQ-ED-9 switcher benchmark skipped: set REGOLITH_BENCH=1 and run in release mode"
        );
        return;
    }
    let names: Vec<String> = (0..50_000u64)
        .map(|i| format!("note {i} topic{}", i % 997))
        .collect();
    let typed = "note 4123 topic5";
    let mut samples_ms: Vec<f64> = Vec::new();
    for _round in 0..5 {
        for end in 1..=typed.len() {
            let prefix = &typed[..end];
            let started = std::time::Instant::now();
            let mut rows: Vec<(u32, &str)> = names
                .iter()
                .filter_map(|n| {
                    regolith_markdown_index::switch_match_score(prefix, n).map(|s| (s, n.as_str()))
                })
                .collect();
            rows.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
            let _shown = rows.len().min(50);
            samples_ms.push(started.elapsed().as_secs_f64() * 1000.0);
        }
    }
    samples_ms.sort_by(|a, b| a.partial_cmp(b).expect("no NaN in timings"));
    let p95 = samples_ms[((samples_ms.len() as f64) * 0.95) as usize - 1];
    let limit = regolith_markdown_app_model::budget("switcher_p95_50k")
        .expect("the switcher budget is in the table")
        .limit;
    println!(
        "switcher p95 over {} keystrokes: {p95:.2} ms (budget {limit:.0} ms)",
        samples_ms.len()
    );
    assert!(
        regolith_markdown_app_model::within_budget("switcher_p95_50k", p95) == Some(true),
        "switcher p95 {p95:.2} ms is over the {limit:.0} ms budget"
    );
}

// ---- REQ-ED-9: the index build budget at 10k notes (0.2.34, benchmark) ------------------------------

/// Benchmark: builds an index over 10,000 generated notes from nothing and times the first reconcile. Run with
/// `REGOLITH_BENCH=1 cargo test --release -p regolith-markdown-index --test acceptance req_ed_9_index_build -- --nocapture`.
/// It prints and skips otherwise. The limit is the `index_build_10k` budget of 7.5: 60 seconds. That budget also
/// says the UI stays responsive during the build; this benchmark does not measure that, only the build's time.
#[test]
fn req_ed_9_index_build_at_10k_notes_is_within_budget() {
    if std::env::var_os("REGOLITH_BENCH").is_none() {
        println!(
            "REQ-ED-9 index build benchmark skipped: set REGOLITH_BENCH=1 and run in release mode"
        );
        return;
    }
    let source = MemorySource::default();
    for i in 0..10_000u64 {
        let text = regolith_markdown_testkit::notes::generate_note(i, 1_200).text;
        source.set(&format!("n{i:05}.md"), &text);
    }
    let started = std::time::Instant::now();
    let index = index_of(&source);
    let seconds = started.elapsed().as_secs_f64();
    let count = index.notes().len();
    let limit = regolith_markdown_app_model::budget("index_build_10k")
        .expect("the index budget is in the table")
        .limit;
    println!("index built over {count} notes in {seconds:.2} s (budget {limit:.0} s)");
    assert_eq!(count, 10_000, "every note is in the index");
    assert!(
        regolith_markdown_app_model::within_budget("index_build_10k", seconds) == Some(true),
        "the build took {seconds:.2} s, over the {limit:.0} s budget"
    );
}

// ---- REQ-ED-9: a file change becomes searchable within a second (0.2.35, benchmark) -----------------

/// Benchmark: with 10,000 notes indexed, a file gets a new word; the time from the change to a search that finds
/// the word is the `file_change_searchable` budget of 7.5 (one second). Run with
/// `REGOLITH_BENCH=1 cargo test --release -p regolith-markdown-index --test acceptance req_ed_9_file_change -- --nocapture`.
/// It prints and skips otherwise. The change is made through the source the index reads, and the index is brought up
/// to date with `reconcile`, as the window does on its timer. A watcher's own latency is not included.
#[test]
fn req_ed_9_file_change_is_searchable_within_budget() {
    if std::env::var_os("REGOLITH_BENCH").is_none() {
        println!(
            "REQ-ED-9 file change benchmark skipped: set REGOLITH_BENCH=1 and run in release mode"
        );
        return;
    }
    let source = MemorySource::default();
    for i in 0..10_000u64 {
        let text = regolith_markdown_testkit::notes::generate_note(i, 1_200).text;
        source.set(&format!("n{i:05}.md"), &text);
    }
    let mut index = index_of(&source);
    let word = "zyxwvuniquemarker";
    // A word that no generated note contains, so the search can only find the changed file.
    let before = index
        .search(
            &regolith_markdown_index::parse_query(word),
            &SearchOptions::default(),
        )
        .expect("the search runs");
    assert!(before.is_empty(), "the marker is not in the index yet");
    let started = std::time::Instant::now();
    source.set(
        "n00042.md",
        &format!("# Changed\n\nA line with {word} in it.\n"),
    );
    index.reconcile().expect("the reconcile runs");
    let hits = index
        .search(
            &regolith_markdown_index::parse_query(word),
            &SearchOptions::default(),
        )
        .expect("the search runs");
    let seconds = started.elapsed().as_secs_f64();
    let limit = regolith_markdown_app_model::budget("file_change_searchable")
        .expect("the budget is in the table")
        .limit;
    println!("change to searchable in {seconds:.3} s (budget {limit:.0} s)");
    assert!(
        hits.iter().any(|h| h.path == "n00042.md"),
        "the changed note is found by the new word"
    );
    assert!(
        regolith_markdown_app_model::within_budget("file_change_searchable", seconds) == Some(true),
        "the change took {seconds:.3} s to become searchable, over the {limit:.0} s budget"
    );
}

// ---- REQ-SRCH-7: one external change on a 50k-file vault (the D224 figure) -----------------------

/// Benchmark, not a unit test: D224 measured an external content change costing **81 ms** on a
/// 50,000-file vault, because `update` relinked the whole vault for one changed note. This prints
/// the figure on the current tree and asserts the property that keeps it small: exactly one file is
/// read and indexed, and the new word is searchable afterwards. Run with
/// `REGOLITH_BENCH=1 cargo test --release -p regolith-markdown-index --test acceptance req_srch_7_one_external_change_over_50k -- --nocapture`.
/// It prints and skips otherwise.
#[test]
fn req_srch_7_one_external_change_over_50k_files_is_one_document_of_work() {
    if std::env::var_os("REGOLITH_BENCH").is_none() {
        println!(
            "REQ-SRCH-7 50k external-change benchmark skipped: set REGOLITH_BENCH=1 and run in release mode"
        );
        return;
    }
    let source = MemorySource::default();
    for i in 0..50_000u64 {
        let text = regolith_markdown_testkit::notes::generate_note(i, 600).text;
        source.set(&format!("n{i:05}.md"), &text);
    }
    let built = std::time::Instant::now();
    let mut index = index_of(&source);
    println!(
        "index built over 50000 notes in {:.1} s",
        built.elapsed().as_secs_f64()
    );

    let mut samples: Vec<f64> = Vec::with_capacity(5);
    // Distinct words, not digits apart: search is fuzzy, so `relinkedmarker0` would also match
    // `relinkedmarker1` and the single-hit assertion below would be about the matcher, not the
    // changed document.
    let markers = [
        "zephyrquill",
        "marmaladeaxis",
        "obsidianfern",
        "tundrawhisper",
        "cobaltlantern",
    ];
    for (round, marker) in markers.iter().enumerate() {
        let path = format!("n{:05}.md", 1_000 + round as u64 * 997);
        let word = format!("{marker}{round}");
        source.set(&path, &format!("# Changed\n\nA line with {word}.\n"));
        let started = std::time::Instant::now();
        let report = index
            .update(&[Change::Upsert(path.clone())])
            .expect("the update runs");
        samples.push(started.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(report.files_read, 1, "only the changed file is read");
        assert_eq!(report.files_indexed, 1, "only the changed file is indexed");
        assert_eq!(
            paths(&find(index.as_ref(), &word)),
            [path.as_str()],
            "the changed note is the one the new word finds"
        );
    }
    let mean = samples.iter().sum::<f64>() / samples.len() as f64;
    println!(
        "one external change over 50000 notes: mean {mean:.1} ms ({})",
        samples
            .iter()
            .map(|s| format!("{s:.1} ms"))
            .collect::<Vec<_>>()
            .join(", ")
    );
}

// ---- all-file view and base files (Slice 0) -----------------------------------------------------

#[test]
fn req_idx_12_list_all_files_and_kinds() {
    let source = MemorySource::new(&[
        ("notes/a.md", "# A\n[[Board.base]]\n"),
        (
            "Board.base",
            "views:\n  - type: table\n    name: View\n    order: [file.name]\n",
        ),
        ("pic.png", "png-bytes"),
        ("BadGESt.pdf", "%PDF"),
    ]);
    let index = index_of(&source);
    let files = index.files();
    let paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(
        paths,
        vec!["BadGESt.pdf", "Board.base", "notes/a.md", "pic.png"]
    );
    let kind = |p: &str| files.iter().find(|f| f.path == p).expect("file").kind;
    assert_eq!(kind("notes/a.md"), regolith_markdown_index::FileKind::Note);
    assert_eq!(kind("Board.base"), regolith_markdown_index::FileKind::Base);
    assert_eq!(kind("pic.png"), regolith_markdown_index::FileKind::Image);
    assert_eq!(kind("BadGESt.pdf"), regolith_markdown_index::FileKind::Pdf);
    let notes = index.notes();
    assert_eq!(notes.len(), 1, "notes() stays notes-only");
    assert_eq!(notes[0].path, "notes/a.md");
    // Base files are not read as text by the index; only the note is read.
    assert_eq!(
        source.reads(),
        1,
        "the base file and attachments are not read"
    );
}

#[test]
fn req_idx_12_created_time_survives_cache_reload() {
    let dir = TempDir::new("index-base-cache").expect("cache dir");
    let cache = dir.path().join("cache");
    let options = IndexOptions {
        cache_dir: Some(cache),
    };
    let source = MemorySource::new(&[("a.md", "# A\n"), ("Board.base", "views: []\n")]);
    let first_created;
    {
        let mut index = open_index(Box::new(source.clone()), &options).expect("open");
        index.reconcile().expect("reconcile");
        let files = index.files();
        let base = files.iter().find(|f| f.path == "Board.base").expect("base");
        first_created = base.created_ns;
        assert!(
            first_created.is_some(),
            "created_ns is carried from SourceFile"
        );
        assert_eq!(base.kind, regolith_markdown_index::FileKind::Base);
        assert_eq!(index.notes().len(), 1);
    }
    let reads_before = source.reads();
    let reopened = open_index(Box::new(source.clone()), &options).expect("reopen");
    let files = reopened.files();
    let base = files.iter().find(|f| f.path == "Board.base").expect("base");
    assert_eq!(base.created_ns, first_created);
    assert_eq!(base.kind, regolith_markdown_index::FileKind::Base);
    assert_eq!(reopened.notes().len(), 1);
    assert_eq!(source.reads(), reads_before, "cache reload reads no files");
}

#[test]
fn req_cal_1_appointment_lines_are_extracted_and_fenced_code_is_ignored() {
    let source = MemorySource::new(&[
        (
            "Calendar.md",
            "---\ntitle: x\n@appointment 2026-01-01 Frontmatter\n---\n# Calendar\n\n@appointment 2026-10-12 09:00-10:00 Standup\n- @appointment 2026-10-13 All day\n\n```\n@appointment 2026-10-14 In code\n```\n> * @appointment 2026-10-15 14:30 Review\n",
        ),
        (
            "Other.md",
            "# Other\n\n1) @appointment 2026-10-16 11:00-12:00 Planning\n",
        ),
    ]);
    let index = index_of(&source);
    let rows = index.appointments();
    let summary: Vec<(&str, usize, &str)> = rows
        .iter()
        .map(|r| (r.path.as_str(), r.line, r.text.as_str()))
        .collect();
    assert_eq!(
        summary,
        [
            (
                "Calendar.md",
                6,
                "@appointment 2026-10-12 09:00-10:00 Standup"
            ),
            ("Calendar.md", 7, "- @appointment 2026-10-13 All day"),
            (
                "Calendar.md",
                12,
                "> * @appointment 2026-10-15 14:30 Review"
            ),
            (
                "Other.md",
                2,
                "1) @appointment 2026-10-16 11:00-12:00 Planning"
            ),
        ],
        "rows are in path then line order"
    );
    assert_eq!(
        rows[0].line_start,
        "---\ntitle: x\n@appointment 2026-01-01 Frontmatter\n---\n# Calendar\n\n".len()
    );
    assert_eq!(index.tasks().len(), 0, "task extraction is unchanged");
}

#[test]
fn req_cal_2_appointment_rows_survive_rebuild_and_cache_reload() {
    let cache = TempDir::new("index-appointments-cache").expect("temp dir");
    let source = MemorySource::new(&[(
        "a.md",
        "# A\n\n- @appointment 2026-10-12 09:00-10:00 Standup\n",
    )]);
    let options = IndexOptions {
        cache_dir: Some(cache.path().to_path_buf()),
    };
    {
        let mut index = open_index(Box::new(source.clone()), &options).expect("open");
        index.reconcile().expect("fill");
        assert_eq!(index.appointments().len(), 1);
    }
    let reopened = open_index(Box::new(source.clone()), &options).expect("reopen");
    let rows = reopened.appointments();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].text,
        "- @appointment 2026-10-12 09:00-10:00 Standup"
    );
}

#[test]
fn req_cal_3_appointment_rows_follow_incremental_edit_remove_and_rename() {
    fn summary(index: &dyn Index) -> Vec<(String, usize, String)> {
        index
            .appointments()
            .into_iter()
            .map(|row| (row.path, row.line, row.text))
            .collect()
    }

    let source = MemorySource::new(&[
        (
            "Calendar.md",
            "# Calendar\n\n@appointment 2026-10-12 09:00-10:00 Standup\n",
        ),
        ("Other.md", "# Other\n"),
    ]);
    let mut index = index_of(&source);
    assert_eq!(
        summary(index.as_ref()),
        vec![(
            "Calendar.md".to_string(),
            2,
            "@appointment 2026-10-12 09:00-10:00 Standup".to_string()
        )]
    );

    // Incremental add of a note with an appointment.
    let work_text = "# Work\n- @appointment 2026-10-13 14:00-15:00 Review\n";
    source.set("Work.md", work_text);
    let report = index
        .update(&[Change::Upsert("Work.md".to_string())])
        .expect("upsert Work.md");
    assert_eq!(report.files_indexed, 1);
    assert_eq!(
        summary(index.as_ref()),
        vec![
            (
                "Calendar.md".to_string(),
                2,
                "@appointment 2026-10-12 09:00-10:00 Standup".to_string()
            ),
            (
                "Work.md".to_string(),
                1,
                "- @appointment 2026-10-13 14:00-15:00 Review".to_string()
            ),
        ]
    );

    // In-place edit replaces the path's rows and updates their line numbers/text.
    let edited_calendar = "# Calendar\n\n@appointment 2026-10-12 09:30-10:30 Standup moved\n@appointment 2026-10-14 11:00-12:00 Planning\n";
    source.set("Calendar.md", edited_calendar);
    let report = index
        .update(&[Change::Upsert("Calendar.md".to_string())])
        .expect("update Calendar.md");
    assert_eq!(report.files_indexed, 1);
    let rows = summary(index.as_ref());
    assert_eq!(
        rows,
        vec![
            (
                "Calendar.md".to_string(),
                2,
                "@appointment 2026-10-12 09:30-10:30 Standup moved".to_string()
            ),
            (
                "Calendar.md".to_string(),
                3,
                "@appointment 2026-10-14 11:00-12:00 Planning".to_string()
            ),
            (
                "Work.md".to_string(),
                1,
                "- @appointment 2026-10-13 14:00-15:00 Review".to_string()
            ),
        ]
    );
    let line_starts: Vec<usize> = index
        .appointments()
        .into_iter()
        .map(|row| row.line_start)
        .collect();
    assert_eq!(
        line_starts,
        vec![
            edited_calendar
                .find("@appointment 2026-10-12")
                .expect("first appointment offset"),
            edited_calendar
                .find("@appointment 2026-10-14")
                .expect("second appointment offset"),
            work_text
                .find("- @appointment")
                .expect("work appointment offset"),
        ]
    );

    // Incremental remove drops the note's rows.
    source.remove("Work.md");
    let report = index
        .update(&[Change::Remove("Work.md".to_string())])
        .expect("remove Work.md");
    assert_eq!(report.files_removed, 1);
    assert_eq!(
        summary(index.as_ref()),
        vec![
            (
                "Calendar.md".to_string(),
                2,
                "@appointment 2026-10-12 09:30-10:30 Standup moved".to_string()
            ),
            (
                "Calendar.md".to_string(),
                3,
                "@appointment 2026-10-14 11:00-12:00 Planning".to_string()
            ),
        ]
    );

    // The index API has no Rename change: a rename is Remove(old) + Upsert(new).
    source.remove("Calendar.md");
    source.set("Renamed/Calendar.md", edited_calendar);
    let report = index
        .update(&[
            Change::Remove("Calendar.md".to_string()),
            Change::Upsert("Renamed/Calendar.md".to_string()),
        ])
        .expect("rename Calendar.md");
    assert_eq!((report.files_removed, report.files_indexed), (1, 1));
    assert_eq!(
        summary(index.as_ref()),
        vec![
            (
                "Renamed/Calendar.md".to_string(),
                2,
                "@appointment 2026-10-12 09:30-10:30 Standup moved".to_string()
            ),
            (
                "Renamed/Calendar.md".to_string(),
                3,
                "@appointment 2026-10-14 11:00-12:00 Planning".to_string()
            ),
        ]
    );
}

#[test]
fn req_idx_12_base_document_update_invalidates_version() {
    let source = MemorySource::new(&[("Board.base", "views: []\n")]);
    let mut index = index_of(&source);
    let before = index.version();
    let old = index
        .files()
        .into_iter()
        .find(|f| f.path == "Board.base")
        .expect("base");
    source.set("Board.base", "views: []\n# changed and longer\n");
    let report = index
        .update(&[Change::Upsert("Board.base".to_string())])
        .expect("update");
    assert!(
        index.version() > before,
        "base update bumps the index version"
    );
    assert_eq!(report.files_indexed, 1);
    let new = index
        .files()
        .into_iter()
        .find(|f| f.path == "Board.base")
        .expect("base");
    assert!(new.size > old.size);
    assert_eq!(index.notes().len(), 0, "a base file is never a note");
    // Removing it drops the row and also bumps the version.
    let before = index.version();
    index
        .update(&[Change::Remove("Board.base".to_string())])
        .expect("remove");
    assert!(index.version() > before);
    assert!(index.files().is_empty());
}
