//! REQ-VLT-17 (owner, 2026-12-25): a personal vault is never changed without the user's explicit
//! instruction. The vault here is laid out as Obsidian leaves one, and holds the files that programs like
//! to "repair": byte order marks, Windows and mixed line endings, missing final newlines, trailing spaces,
//! bytes that are not UTF-8, plugin settings, a foreign trash folder and the user's own git repository.
//! Every file and folder is compared byte for byte, with its time and permissions. Only Regolith's own
//! `.regolith` folder may differ.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

use regolith_markdown_editor_core::{EditorMode, Origin, Selection, Transaction};
use regolith_markdown_testkit::tempdir::TempDir;
use regolith_markdown_vault_core::{CivilDate, CivilDateTime, VaultPath};
use regolith_markdown_workspace::{
    Clock, SaveResult, Session, SessionOptions, UnsavedChoice, VaultLayout, ViewId, WindowClosed,
    Workspace, WorkspaceOptions, new_workspace,
};

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> CivilDateTime {
        CivilDateTime {
            date: CivilDate {
                year: 2026,
                month: 12,
                day: 25,
            },
            hour: 9,
            minute: 30,
            second: 0,
        }
    }
}

struct Env {
    _state: TempDir,
    _cache: TempDir,
    ws: Box<dyn Workspace>,
}

fn env() -> Env {
    let state = TempDir::new("safety-state").expect("temp dir");
    let cache = TempDir::new("safety-cache").expect("temp dir");
    let ws = new_workspace(WorkspaceOptions {
        state_dir: state.path().to_path_buf(),
        cache_dir: cache.path().to_path_buf(),
        transient_vaults_dir: None,
        clock: Arc::new(FixedClock),
        device: "test".to_string(),
    })
    .expect("a workspace");
    Env {
        _state: state,
        _cache: cache,
        ws,
    }
}

/// The notes a program is tempted to normalise. Every one is valid UTF-8 and can be edited.
const NOTES: &[(&str, &[u8])] = &[
    (
        "Home.md",
        b"---\ntitle:   Home\ntags: [a,b ,  c]\n---\n# Home\n\nSee [[Projects/Plan]] and [[old name|alias]].\n",
    ),
    (
        "Projects/Plan.md",
        b"# Plan\n\n* star list\n+ plus list\n1) one\n1) one again\n\n[[Home]] ![[photo.png|300]]\n",
    ),
    ("Windows.md", b"# CRLF\r\n\r\nline one\r\nline two\r\n"),
    ("Mixed.md", b"unix\nwindows\r\nunix again\nlast\r\n"),
    ("Old Mac.md", b"one\rtwo\rthree"),
    ("Bom.md", b"\xef\xbb\xbf# With a byte order mark\n\ntext\n"),
    ("No newline.md", b"the last line has no line end"),
    (
        "Spaces.md",
        b"hard break  \nnext\t\n   \n\n\n\n- [ ] open\n- [X] done\n",
    ),
    (
        "Table.md",
        b"|a|b|\n|-|:-:|\n|1|2|\n| long cell |x|\n\nSetext\n===\n\n***\n",
    ),
    ("Empty.md", b""),
    (
        "Drawing.excalidraw.md",
        b"---\nexcalidraw-plugin: parsed\n---\n%%\n# Drawing\n```compressed-json\nN4KAkARALgngDgUwgLgAQQQDwMYEMA2AlgCYBOuA7hADTgQBuCpAzoQPYB2KqATLZMzYBXUtiRoIACyhQ4zZAHoFAc0JRJQgEYA6bGwC2CgF7N6hbEcK4OCtptbErHALRY8RMpWdx8Q1TdIEfARcZgRmBShcZQUebQBGAAYaOiCEfQQOKGZuAG1wMFAwYogSbghVAEYAVQAOYgBZADMAZwAVACsAdgBpTAA1HlTiyFhEcqDsKI5lYJG0zG4hAE4AFg6ANgBWTYT17a6u7YLIEZXt5cSu5drdy5XlrY2EgG\n```\n%%",
    ),
    ("日本語/ノート.md", "# 見出し\n\n[[Home]]\n".as_bytes()),
    ("Cafe\u{301}.md", "decomposed e\u{301}\n".as_bytes()),
];

/// What lies beside the notes.
const OTHERS: &[(&str, &[u8])] = &[
    (".obsidian/app.json", b"{\n  \"alwaysUpdateLinks\": false\n}"),
    (".obsidian/workspace.json", b"{\"main\":{\"id\":\"1\"}}"),
    (".obsidian/plugins/dataview/data.json", b"{ \"a\" :1 }\r\n"),
    (".obsidian/snippets/mine.css", b"body{color:red}"),
    (".trash/Deleted.md", b"deleted in Obsidian\n"),
    (".git/HEAD", b"ref: refs/heads/main\n"),
    (".git/config", b"[core]\n\trepositoryformatversion = 0\n"),
    (".git/info/exclude", b"# mine\n"),
    (".gitignore", b".obsidian/workspace.json"),
    ("photo.png", b"\x89PNG\r\n\x1a\nnot a whole picture"),
    ("Latin1.md", b"caf\xe9 is not UTF-8\n"),
    ("Binary.md", b"\x00\x01\x02\xff"),
    (
        "Board.canvas",
        b"{\n\t\"nodes\":[\n\t\t{\"id\":\"a\",\"type\":\"text\",\"text\":\"hi\",\"x\":0,\"y\":0,\"width\":250,\"height\":60,\"mine\":1}\n\t],\n\t\"edges\":[]\n}",
    ),
    ("Paper.pdf", b"%PDF-1.4\nnot a whole file"),
    ("Plan.excalidraw", b"{\"type\":\"excalidraw\",\"elements\":[]}"),
    (".Home.md.swp", b"another editor's file"),
    ("Home.sync-conflict-20261225-093000-ABCDEFG.md", b"a sync copy\n"),
];

fn obsidian_vault() -> TempDir {
    let dir = TempDir::new("obsidian-vault").expect("temp dir");
    for (path, bytes) in NOTES.iter().chain(OTHERS) {
        dir.write(path, bytes).expect("write");
    }
    std::fs::create_dir_all(dir.path().join("Empty folder/inside")).expect("folder");
    #[cfg(unix)]
    {
        use std::os::unix::fs::{PermissionsExt, symlink};
        symlink("Home.md", dir.path().join("Link to home.md")).expect("link");
        symlink("nowhere.md", dir.path().join("Dangling.md")).expect("link");
        std::fs::set_permissions(
            dir.path().join("Table.md"),
            std::fs::Permissions::from_mode(0o600),
        )
        .expect("mode");
    }
    dir
}

/// One entry of the vault: its bytes (a link's target, nothing for a folder), time and read-only state.
#[derive(Debug, PartialEq)]
struct Entry {
    kind: &'static str,
    bytes: Vec<u8>,
    modified: Option<SystemTime>,
    mode: u32,
}

/// Everything under `root` except Regolith's own top folder. A folder's time is left out: a file saved
/// inside it changes that, and any file added or removed shows by itself.
fn everything(root: &Path) -> BTreeMap<String, Entry> {
    fn walk(dir: &Path, root: &Path, out: &mut BTreeMap<String, Entry>) {
        for entry in std::fs::read_dir(dir).expect("read the folder") {
            let path = entry.expect("entry").path();
            let name = path
                .strip_prefix(root)
                .expect("inside")
                .to_string_lossy()
                .into_owned();
            if name == ".regolith" {
                continue;
            }
            let meta = std::fs::symlink_metadata(&path).expect("metadata");
            #[cfg(unix)]
            let mode = std::os::unix::fs::MetadataExt::mode(&meta);
            #[cfg(not(unix))]
            let mode = u32::from(meta.permissions().readonly());
            let (kind, bytes, modified) = if meta.file_type().is_symlink() {
                let to = std::fs::read_link(&path).expect("link");
                ("link", to.to_string_lossy().into_owned().into_bytes(), None)
            } else if meta.is_dir() {
                walk(&path, root, out);
                ("folder", Vec::new(), None)
            } else {
                let bytes = std::fs::read(&path).expect("read");
                ("file", bytes, meta.modified().ok())
            };
            out.insert(
                name,
                Entry {
                    kind,
                    bytes,
                    modified,
                    mode,
                },
            );
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

/// The names whose entry differs between the two, added and removed ones included.
fn changed(before: &BTreeMap<String, Entry>, after: &BTreeMap<String, Entry>) -> Vec<String> {
    let names: std::collections::BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    names
        .into_iter()
        .filter(|name| before.get(*name) != after.get(*name))
        .cloned()
        .collect()
}

fn vp(path: &str) -> VaultPath {
    VaultPath::new(path).expect("a vault path")
}

fn insert(s: &mut dyn Session, view: ViewId, at: usize, text: &str) {
    let tx = Transaction::single(at..at, text, Selection::caret(at), Origin::Command);
    s.apply(view, tx).expect("the edit applies");
}

/// Run what the application runs by itself: file watching, timed snapshots and versions, history
/// maintenance and recovery copies, over two simulated days.
fn let_time_pass(s: &mut dyn Session) {
    for hour in 0..48u64 {
        let now = hour * 3_600_000;
        s.pump();
        let _ = s.run_due_snapshots(now);
        let _ = s.run_due_versions(now);
        let _ = s.run_history_maintenance(now);
        let _ = s.flush_recovery();
    }
}

#[test]
fn req_vlt_17_a_the_check_itself_sees_every_kind_of_change() {
    // The control for the tests below: the comparison they rest on notices each thing that could go wrong.
    let dir = obsidian_vault();
    let root = dir.path();
    let before = everything(root);
    assert!(changed(&before, &everything(root)).is_empty());
    std::fs::write(root.join("Windows.md"), b"# CRLF\n\nline one\nline two\n").expect("write");
    std::fs::write(root.join("new.md"), b"").expect("write");
    std::fs::remove_file(root.join(".trash/Deleted.md")).expect("remove");
    std::fs::create_dir(root.join("new folder")).expect("folder");
    // The same bytes again: only the time differs.
    std::fs::File::options()
        .write(true)
        .open(root.join("Home.md"))
        .and_then(|f| f.set_modified(SystemTime::UNIX_EPOCH))
        .expect("touch");
    std::fs::create_dir_all(root.join(".regolith")).expect("folder");
    assert_eq!(
        changed(&before, &everything(root)),
        [
            ".trash/Deleted.md",
            "Home.md",
            "Windows.md",
            "new folder",
            "new.md"
        ],
        "the app's own folder is the only one not looked at"
    );
}

#[test]
fn req_vlt_17_b_opening_reading_and_closing_a_vault_changes_nothing_in_it() {
    let dir = obsidian_vault();
    let before = everything(dir.path());
    let mut e = env();
    let w =
        e.ws.open_vault(dir.path(), &SessionOptions::default())
            .expect("open the vault");
    let s = e.ws.session_mut(w.session).expect("session");
    assert!(
        s.index().notes().len() >= NOTES.len(),
        "the notes are indexed"
    );
    let mut opened = 0;
    for file in s.list_files().expect("list") {
        let _ = s.read_file(&file.path);
        if !file.path.as_str().ends_with(".md") {
            continue;
        }
        // Notes that are not text are refused, not repaired.
        let Ok(doc) = s.open_document(&file.path) else {
            continue;
        };
        opened += 1;
        let view = s.attach_view(w.window, doc).expect("view");
        for mode in [
            EditorMode::Source,
            EditorMode::LivePreview,
            EditorMode::Reading,
        ] {
            s.set_mode(doc, mode);
        }
        s.set_view_scroll(view, 40.0);
        s.set_view_selections(view, vec![Selection::caret(0)]);
        assert_eq!(s.save(doc).expect("save"), SaveResult::Unchanged);
    }
    assert!(opened >= NOTES.len(), "{opened} notes opened");
    let _ = s.templates();
    let _ = s.saved_view_files();
    let _ = s.plan_rename(&vp("Home.md"), &vp("Start.md"));
    let_time_pass(s);
    s.save_layout(&VaultLayout::default()).expect("layout");
    let closed =
        e.ws.close_window(w.window, Some(UnsavedChoice::Save))
            .expect("close");
    assert!(!matches!(closed, WindowClosed::NeedsDecision { .. }));
    assert_eq!(
        changed(&before, &everything(dir.path())),
        Vec::<String>::new()
    );
}

#[test]
fn req_vlt_17_c_typing_in_a_note_adds_the_typed_bytes_to_that_note_and_touches_no_other() {
    for (name, original) in NOTES {
        let dir = obsidian_vault();
        let before = everything(dir.path());
        let mut e = env();
        let w =
            e.ws.open_vault(dir.path(), &SessionOptions::default())
                .expect("open the vault");
        let s = e.ws.session_mut(w.session).expect("session");
        // The disk decides which Unicode form a name comes back in.
        let doc = s.open_document(&vp(name)).expect("the note opens");
        let view = s.attach_view(w.window, doc).expect("view");
        let end = s.editor(doc).expect("editor").text().len();
        insert(s, view, end, "typed");
        assert_eq!(s.save(doc).expect("save"), SaveResult::Saved, "{name}");
        let_time_pass(s);
        let after = everything(dir.path());
        assert_eq!(
            changed(&before, &after),
            [name.to_string()],
            "only the note"
        );
        assert_eq!(
            after[*name].bytes,
            [original, b"typed".as_slice()].concat(),
            "{name}: the note is what it was plus what was typed"
        );
        assert_eq!(after[*name].mode, before[*name].mode, "{name}: permissions");
        // Taking the edit back gives the original bytes back.
        s.undo(view).expect("undo");
        s.save(doc).expect("save");
        assert_eq!(everything(dir.path())[*name].bytes, *original, "{name}");
    }
}

#[test]
fn req_vlt_17_d_an_edit_that_is_not_saved_stays_out_of_the_vault() {
    let dir = obsidian_vault();
    let before = everything(dir.path());
    let mut e = env();
    let w =
        e.ws.open_vault(dir.path(), &SessionOptions::default())
            .expect("open the vault");
    let s = e.ws.session_mut(w.session).expect("session");
    let doc = s.open_document(&vp("Home.md")).expect("open");
    let view = s.attach_view(w.window, doc).expect("view");
    insert(s, view, 0, "not wanted ");
    let_time_pass(s);
    let asked = e.ws.close_window(w.window, None).expect("close");
    assert!(
        matches!(asked, WindowClosed::NeedsDecision { .. }),
        "closing asks first"
    );
    e.ws.close_window(w.window, Some(UnsavedChoice::Discard))
        .expect("discard");
    assert_eq!(
        changed(&before, &everything(dir.path())),
        Vec::<String>::new()
    );
}

#[test]
fn req_vlt_17_e_a_rename_changes_only_the_files_its_preview_named() {
    let dir = obsidian_vault();
    let before = everything(dir.path());
    let mut e = env();
    let w =
        e.ws.open_vault(dir.path(), &SessionOptions::default())
            .expect("open the vault");
    let s = e.ws.session_mut(w.session).expect("session");
    let plan = s
        .plan_rename(&vp("Home.md"), &vp("Start.md"))
        .expect("the preview");
    assert!(
        changed(&before, &everything(dir.path())).is_empty(),
        "the preview writes nothing"
    );
    let mut named: Vec<String> = plan
        .edits
        .iter()
        .map(|edit| edit.path.as_str().to_string())
        .chain(["Home.md".to_string(), "Start.md".to_string()])
        .collect();
    named.sort();
    named.dedup();
    s.rename(&vp("Home.md"), &vp("Start.md")).expect("rename");
    let after = everything(dir.path());
    let touched = changed(&before, &after);
    assert_eq!(touched, named);
    assert_eq!(after["Start.md"].bytes, before["Home.md"].bytes);
    assert_eq!(
        String::from_utf8_lossy(&after["Projects/Plan.md"].bytes),
        String::from_utf8_lossy(&before["Projects/Plan.md"].bytes).replace("[[Home]]", "[[Start]]"),
        "a linking note changes in its link alone"
    );
}
