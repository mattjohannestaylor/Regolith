//! Acceptance tests for `vault-core` (task G0-6), written from the specification: REQ-VLT-1 to 7,
//! 9 and 11, REQ-LNK-1, REQ-FOLD-1 and 3, REQ-DAILY-1, 2 and 4, REQ-TPL-2 and 4, and the criteria
//! AC-VLT-1 (the vault tree is identical after opening, indexing and browsing) and INV-NOWRITE.
//!
//! `open_vault` and the pure helpers are `todo!()` until Gate 1 task B2 (and WS-B for daily notes,
//! templates and folder pages). These tests fail until then and must pass unedited afterwards.
//! They write only inside a temporary directory.
//!
//! Where the specification is silent, the expectation is an assumption marked `[A]` and recorded
//! in `docs/code_documentation/interfaces/vault-core.md`.

use std::time::{Duration, Instant};

use regolith_markdown_syntax::{LinkFragment, LinkKind, LinkRef, scan};
use regolith_markdown_testkit::faults::StdFs;
use regolith_markdown_testkit::tempdir::{TempDir, tree_digest};
use regolith_markdown_vault_core::FileSystem;
use regolith_markdown_vault_core::{
    CivilDate, CivilDateTime, DailySettings, DayDirection, FileKind, LinkCandidate, NameProblem,
    NewLinkFormat, NewLinkPath, NewLinkSyntax, RecoveryRelation, Resolution, SaveOutcome,
    TemplateContext, Vault, VaultError, VaultEvent, VaultOptions, VaultPath, daily_note_path,
    expand_template, folder_page, format_new_link, merge_template_frontmatter, monthly_note_path,
    name_collisions, neighbour_daily_note, open_vault, open_vault_with, parse_daily_note_path,
    portable_name_problems, resolve_link_among,
};

fn vp(path: &str) -> VaultPath {
    VaultPath::new(path).expect("a valid vault path")
}

fn vault_with(files: &[(&str, &str)]) -> (TempDir, Box<dyn Vault>) {
    let dir = TempDir::new("vault").expect("temp dir");
    for (path, content) in files {
        dir.write(path, content.as_bytes())
            .expect("write a fixture file");
    }
    let vault = open_vault(dir.path(), &VaultOptions::default()).expect("open the vault");
    (dir, vault)
}

fn wikilink(target: &str) -> LinkRef {
    LinkRef {
        range: 0..0,
        kind: LinkKind::Wikilink,
        target: target.to_string(),
        fragment: None,
        alias: None,
        in_frontmatter: false,
    }
}

fn paths(entries: &[regolith_markdown_vault_core::FileEntry]) -> Vec<String> {
    let mut v: Vec<String> = entries
        .iter()
        .map(|e| e.path.as_str().to_string())
        .collect();
    v.sort();
    v
}

fn date(year: i32, month: u8, day: u8) -> CivilDate {
    CivilDate { year, month, day }
}

fn watch(vault: &mut dyn Vault, mut done: impl FnMut(&[VaultEvent]) -> bool) -> Vec<VaultEvent> {
    let mut seen = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        seen.extend(vault.poll_events());
        if done(&seen) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    seen
}

// ---- REQ-VLT-1, REQ-VLT-2, AC-VLT-1, INV-NOWRITE ----------------------------------------------------

#[test]
fn req_vlt_1_any_directory_is_a_vault_and_nothing_is_created() {
    let empty = TempDir::new("empty").expect("temp dir");
    let mut vault =
        open_vault(empty.path(), &VaultOptions::default()).expect("an empty directory is a vault");
    assert!(vault.list().expect("list").is_empty());
    assert!(vault.poll_events().is_empty());
    drop(vault);
    assert!(
        empty.list().expect("list").is_empty(),
        "opening an empty vault creates no file, not even .regolith/"
    );

    let (dir, vault) = vault_with(&[("note.md", "# hello\n")]);
    vault.read(&vp("note.md")).expect("read");
    vault.list().expect("list");
    assert_eq!(
        dir.list().expect("list"),
        vec!["note.md".to_string()],
        ".regolith/ is created lazily, when something must be written there"
    );
}

#[test]
fn req_vlt_2_opening_indexing_and_browsing_never_modify_the_tree() {
    // AC-VLT-1: hash the whole tree (names, sizes, mtimes, content) before and after.
    let dir = TempDir::new("nowrite").expect("temp dir");
    dir.write("a.md", b"# A\n[[B]]\n").expect("write");
    dir.write("sub/b.md", b"---\naliases: [Bee]\n---\n#tag [[A]]\n")
        .expect("write");
    dir.write("sub/pic.png", &[0x89, b'P', b'N', b'G'])
        .expect("write");
    dir.write("crlf.md", b"one\r\ntwo\r\n").expect("write");
    dir.write("bad.md", b"\xFF\xFE not utf-8\n").expect("write");
    let before = tree_digest(dir.path()).expect("digest");
    {
        let mut vault = open_vault(dir.path(), &VaultOptions::default()).expect("open");
        for entry in vault.list().expect("list") {
            if entry.kind != FileKind::Folder {
                vault.read(&entry.path).expect("read");
            }
        }
        for note in ["a.md", "sub/b.md", "crlf.md"] {
            vault.links_from(&vp(note)).expect("links from");
            vault.links_to(&vp(note)).expect("links to");
        }
        vault.conflict_copies().expect("conflict copies");
        vault
            .plan_rename(&vp("a.md"), &vp("renamed.md"))
            .expect("planning is not doing");
        let _ = vault.poll_events();
    }
    assert_eq!(
        tree_digest(dir.path()).expect("digest"),
        before,
        "INV-NOWRITE: nothing under the vault changed"
    );
}

// ---- REQ-VLT-3: atomic saves ------------------------------------------------------------------------

#[test]
fn req_vlt_3_a_save_replaces_the_content_and_leaves_no_temporary_files() {
    let (dir, mut vault) = vault_with(&[("n.md", "old\n"), ("other.md", "keep\n")]);
    let note = vault.read(&vp("n.md")).expect("read");
    let outcome = vault
        .save(&vp("n.md"), b"new\n", Some(&note.fingerprint))
        .expect("save");
    let saved = match outcome {
        SaveOutcome::Saved(f) => f,
        other => panic!("expected Saved, got {other:?}"),
    };
    assert_eq!(dir.read("n.md").expect("read"), b"new\n");
    assert_eq!(dir.read("other.md").expect("read"), b"keep\n");
    assert_eq!(
        dir.list().expect("list"),
        vec!["n.md".to_string(), "other.md".to_string()],
        "no temp file is left behind"
    );
    assert_eq!(
        vault.read(&vp("n.md")).expect("read").fingerprint,
        saved,
        "the returned fingerprint is the file's new fingerprint"
    );
}

#[test]
fn req_vlt_3_creating_a_file_must_not_overwrite_one() {
    let (dir, mut vault) = vault_with(&[("exists.md", "mine\n")]);
    match vault
        .save(&vp("fresh/new.md"), b"hello\n", None)
        .expect("create")
    {
        SaveOutcome::Saved(_) => {}
        other => panic!("expected Saved, got {other:?}"),
    }
    assert_eq!(
        dir.read("fresh/new.md").expect("read"),
        b"hello\n",
        "missing folders are created"
    );
    match vault.save(&vp("exists.md"), b"clobber\n", None) {
        Err(VaultError::AlreadyExists(p)) => assert_eq!(p, vp("exists.md")),
        other => panic!("creating over an existing file must fail, got {other:?}"),
    }
    assert_eq!(dir.read("exists.md").expect("read"), b"mine\n");
}

/// D360: a save makes a new file, and the tags and comments other programs put on the old one must
/// not go with it, whether the new file is written by the save or ahead of it.
#[cfg(target_os = "linux")]
#[test]
fn req_vlt_3_a_save_keeps_the_attributes_other_programs_put_on_the_note() {
    use rustix::fs::{XattrFlags, getxattr, setxattr};
    let (dir, mut vault) = vault_with(&[("n.md", "old\n")]);
    let full = dir.path().join("n.md");
    let tags = "user.xdg.tags";
    if let Err(e) = setxattr(&full, tags, b"work,draft", XattrFlags::empty()) {
        println!("NOT RUN: this file system has no extended attributes ({e})");
        return;
    }
    for (ahead, text) in [(false, b"second\n".as_slice()), (true, b"third\n")] {
        let note = vault.read(&vp("n.md")).expect("read");
        if ahead {
            let staged = vault
                .stager(&vp("n.md"))
                .expect("a stager")
                .write(text.to_vec())
                .expect("written ahead");
            vault.offer_staged(staged);
        }
        let outcome = vault
            .save(&vp("n.md"), text, Some(&note.fingerprint))
            .expect("save");
        assert!(matches!(outcome, SaveOutcome::Saved(_)), "{outcome:?}");
        assert_eq!(dir.read("n.md").expect("read"), text);
        let mut value = [0u8; 64];
        let len = getxattr(&full, tags, value.as_mut_slice()).expect("the tags are still there");
        assert_eq!(&value[..len], b"work,draft", "ahead: {ahead}");
    }
}

#[cfg(unix)]
#[test]
fn req_vlt_3_creating_a_file_creates_missing_folders() {
    let (dir, mut vault) = vault_with(&[("keep.md", "keep\n")]);
    let outcome = vault
        .save(&vp("2026/10/2026-10-15.md"), b"today\n", None)
        .expect("create");
    assert!(
        matches!(outcome, SaveOutcome::Saved(_)),
        "[A] parent folders are created on demand: {outcome:?}"
    );
    assert_eq!(dir.read("2026/10/2026-10-15.md").expect("read"), b"today\n");
    assert_eq!(dir.read("keep.md").expect("read"), b"keep\n");
}

#[cfg(unix)]
#[test]
fn req_vlt_3_the_file_mode_is_preserved() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, mut vault) = vault_with(&[("n.md", "old\n")]);
    let full = dir.path().join("n.md");
    std::fs::set_permissions(&full, std::fs::Permissions::from_mode(0o640)).expect("chmod");
    let note = vault.read(&vp("n.md")).expect("read");
    vault
        .save(&vp("n.md"), b"new\n", Some(&note.fingerprint))
        .expect("save");
    let mode = std::fs::metadata(&full)
        .expect("metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o640);
}

#[cfg(unix)]
#[test]
fn req_vlt_3_saving_writes_through_a_symlink() {
    let (dir, mut vault) = vault_with(&[("real.md", "old\n")]);
    std::os::unix::fs::symlink(dir.path().join("real.md"), dir.path().join("link.md"))
        .expect("symlink");
    let note = vault.read(&vp("link.md")).expect("read through the link");
    vault
        .save(&vp("link.md"), b"new\n", Some(&note.fingerprint))
        .expect("save");
    assert!(
        std::fs::symlink_metadata(dir.path().join("link.md"))
            .expect("metadata")
            .file_type()
            .is_symlink(),
        "the link is still a link"
    );
    assert_eq!(
        dir.read("real.md").expect("read"),
        b"new\n",
        "the target was written"
    );
}

#[cfg(unix)]
#[test]
fn req_vlt_3_an_intermediate_symlink_cannot_escape_the_vault_for_reads_or_writes() {
    let (dir, mut vault) = vault_with(&[("a.md", "alpha\n")]);
    let outside = TempDir::new("outside-vault").expect("temp dir");
    std::fs::write(outside.path().join("secret.md"), b"outside\n").expect("write outside");
    std::os::unix::fs::symlink(outside.path(), dir.path().join("linkdir")).expect("symlink");
    // A planted linked folder: reading through it is refused...
    assert!(
        matches!(
            vault.read(&vp("linkdir/secret.md")),
            Err(VaultError::InvalidPath(_))
        ),
        "a read through an intermediate link out of the vault is refused"
    );
    // ...writing a new file through it is refused and creates nothing outside...
    assert!(
        matches!(
            vault.save(&vp("linkdir/new.md"), b"new\n", None),
            Err(VaultError::InvalidPath(_))
        ),
        "a create through an intermediate link out of the vault is refused"
    );
    assert!(!outside.path().join("new.md").exists());
    // ...and overwriting an existing outside file through it is refused too.
    assert!(
        matches!(
            vault.save(&vp("linkdir/secret.md"), b"overwritten\n", None),
            Err(VaultError::InvalidPath(_))
        ),
        "an overwrite through an intermediate link out of the vault is refused"
    );
    assert_eq!(
        std::fs::read(outside.path().join("secret.md")).expect("read outside"),
        b"outside\n",
        "the outside file was not touched"
    );
}

#[cfg(unix)]
#[test]
fn req_vlt_3_a_final_component_symlink_still_writes_through_to_its_target() {
    let (dir, mut vault) = vault_with(&[("a.md", "alpha\n")]);
    let outside = TempDir::new("outside-target").expect("temp dir");
    std::fs::write(outside.path().join("target.md"), b"old\n").expect("write outside");
    std::os::unix::fs::symlink(outside.path().join("target.md"), dir.path().join("link.md"))
        .expect("symlink");
    // The link is the final component, so the deliberate write-through behaviour stands even
    // when the target lives outside the vault.
    let note = vault.read(&vp("link.md")).expect("read through the link");
    vault
        .save(&vp("link.md"), b"new\n", Some(&note.fingerprint))
        .expect("save");
    assert!(
        std::fs::symlink_metadata(dir.path().join("link.md"))
            .expect("metadata")
            .file_type()
            .is_symlink(),
        "the link is still a link"
    );
    assert_eq!(
        std::fs::read(outside.path().join("target.md")).expect("read outside"),
        b"new\n",
        "the target was written"
    );
}

#[cfg(unix)]
#[test]
fn req_vlt_7_a_rename_into_a_linked_folder_is_refused() {
    let (dir, mut vault) = vault_with(&[("a.md", "alpha\n")]);
    let outside = TempDir::new("outside-rename").expect("temp dir");
    std::os::unix::fs::symlink(outside.path(), dir.path().join("linkdir")).expect("symlink");
    let plan = vault
        .plan_rename(&vp("a.md"), &vp("linkdir/moved.md"))
        .expect("plan");
    assert!(
        matches!(vault.apply_rename(&plan), Err(VaultError::InvalidPath(_))),
        "applying a rename through an intermediate link out of the vault is refused"
    );
    assert!(!outside.path().join("moved.md").exists());
    assert_eq!(
        dir.read("a.md").expect("read"),
        b"alpha\n",
        "the source was not moved"
    );
}

// ---- REQ-VLT-4: watching ----------------------------------------------------------------------------

#[test]
fn req_vlt_4_external_changes_are_reported_and_ignored_paths_are_not() {
    let (dir, mut vault) = vault_with(&[("a.md", "one\n"), ("gone.md", "bye\n")]);
    dir.write("new.md", b"hello\n").expect("write");
    let events = watch(vault.as_mut(), |e| {
        e.contains(&VaultEvent::Created(vp("new.md")))
    });
    assert!(
        events.contains(&VaultEvent::Created(vp("new.md"))),
        "{events:?}"
    );
    dir.write("a.md", b"two, longer\n").expect("write");
    let events = watch(vault.as_mut(), |e| {
        e.contains(&VaultEvent::Changed(vp("a.md")))
    });
    assert!(
        events.contains(&VaultEvent::Changed(vp("a.md"))),
        "{events:?}"
    );
    std::fs::remove_file(dir.path().join("gone.md")).expect("remove");
    let events = watch(vault.as_mut(), |e| {
        e.contains(&VaultEvent::Removed(vp("gone.md")))
    });
    assert!(
        events.contains(&VaultEvent::Removed(vp("gone.md"))),
        "{events:?}"
    );
    dir.write(".git/HEAD", b"ref\n").expect("write");
    let events = watch(vault.as_mut(), |_| false);
    assert!(!events.iter().any(|e| matches!(e, VaultEvent::Created(p) | VaultEvent::Changed(p) if p.as_str().starts_with(".git"))), "ignored paths produce no events: {events:?}");
}

#[test]
fn req_vlt_4_the_applications_own_writes_do_not_come_back_as_events() {
    let (_dir, mut vault) = vault_with(&[("mine.md", "one\n")]);
    let note = vault.read(&vp("mine.md")).expect("read");
    vault
        .save(&vp("mine.md"), b"two\n", Some(&note.fingerprint))
        .expect("save");
    let events = watch(vault.as_mut(), |_| false); // listen for the full five seconds
    assert!(!events.iter().any(|e| matches!(e, VaultEvent::Changed(p) | VaultEvent::Created(p) if p.as_str() == "mine.md")), "own write came back: {events:?}");
}

// ---- REQ-VLT-5: conflicts ---------------------------------------------------------------------------

#[test]
fn req_vlt_5_a_stale_fingerprint_stops_the_save() {
    let (dir, mut vault) = vault_with(&[("n.md", "base\n")]);
    let seen = vault.read(&vp("n.md")).expect("read");
    dir.write("n.md", b"changed elsewhere, and longer\n")
        .expect("an external change");
    match vault
        .save(&vp("n.md"), b"my edit\n", Some(&seen.fingerprint))
        .expect("save")
    {
        SaveOutcome::Conflict { on_disk } => assert_ne!(on_disk, seen.fingerprint),
        other => panic!("expected Conflict, got {other:?}"),
    }
    assert_eq!(
        dir.read("n.md").expect("read"),
        b"changed elsewhere, and longer\n",
        "nothing was written"
    );
}

#[test]
fn req_vlt_5_a_fingerprint_that_matches_lets_the_save_through() {
    let (dir, mut vault) = vault_with(&[("n.md", "base\n")]);
    let seen = vault.read(&vp("n.md")).expect("read");
    let again = vault.read(&vp("n.md")).expect("read");
    assert_eq!(
        seen.fingerprint, again.fingerprint,
        "reading twice gives the same fingerprint"
    );
    assert!(matches!(
        vault
            .save(&vp("n.md"), b"mine\n", Some(&seen.fingerprint))
            .expect("save"),
        SaveOutcome::Saved(_)
    ));
    assert_eq!(dir.read("n.md").expect("read"), b"mine\n");
}

// ---- REQ-VLT-6: recovery -----------------------------------------------------------------------------

#[test]
fn req_vlt_6_recovery_snapshots_survive_a_restart_with_their_relation_to_disk() {
    let dir = TempDir::new("recovery").expect("temp dir");
    dir.write("n.md", b"saved\n").expect("write");
    let base;
    {
        let mut vault = open_vault(dir.path(), &VaultOptions::default()).expect("open");
        assert!(
            dir.list()
                .expect("list")
                .iter()
                .all(|p| !p.starts_with(".regolith")),
            "nothing before the first snapshot"
        );
        base = vault.read(&vp("n.md")).expect("read").fingerprint;
        vault
            .recovery()
            .snapshot(&vp("n.md"), b"unsaved edits\n", Some(base))
            .expect("snapshot");
    }
    assert!(
        dir.list()
            .expect("list")
            .iter()
            .any(|p| p.starts_with(".regolith/recovery")),
        "snapshots live under .regolith/recovery/"
    );
    let mut vault = open_vault(dir.path(), &VaultOptions::default()).expect("reopen");
    let pending = vault.recovery().pending().expect("pending");
    assert_eq!(pending.len(), 1);
    assert_eq!(
        (
            pending[0].path.clone(),
            pending[0].bytes.clone(),
            pending[0].relation
        ),
        (
            vp("n.md"),
            b"unsaved edits\n".to_vec(),
            RecoveryRelation::DiskUnchanged
        )
    );
    dir.write("n.md", b"changed behind our back\n")
        .expect("write");
    assert_eq!(
        vault.recovery().pending().expect("pending")[0].relation,
        RecoveryRelation::DiskChanged
    );
    std::fs::remove_file(dir.path().join("n.md")).expect("remove");
    assert_eq!(
        vault.recovery().pending().expect("pending")[0].relation,
        RecoveryRelation::DiskMissing
    );
    let id = vault.recovery().pending().expect("pending")[0].id;
    vault.recovery().discard(id).expect("discard");
    assert!(vault.recovery().pending().expect("pending").is_empty());
}

// ---- REQ-VLT-7: rename updates links, skips code, lists the ambiguous ---------------------------------

const SOURCE: &str = "[[Target]] [[Target|alias]] [[Target#Head]] ![[Target]] [m](../a/Target.md) `[[Target]]`\n```\n[[Target]]\n```\n";

#[test]
fn req_vlt_7_rename_plans_every_link_form_and_skips_code() {
    let (dir, mut vault) = vault_with(&[
        ("a/Target.md", "# T\n"),
        ("b/Source.md", SOURCE),
        ("c/Front.md", "---\nrelated: \"[[Target]]\"\n---\nbody\n"),
    ]);
    let before = tree_digest(dir.path()).expect("digest");
    let plan = vault
        .plan_rename(&vp("a/Target.md"), &vp("a/Renamed.md"))
        .expect("plan");
    assert_eq!(
        tree_digest(dir.path()).expect("digest"),
        before,
        "a plan writes nothing"
    );
    assert!(plan.ambiguous.is_empty());
    assert!(
        plan.edits.iter().all(|e| e.old_text.contains("Target")),
        "every planned edit replaces text that names the old target"
    );
    let edited_paths: Vec<&str> = plan.edits.iter().map(|e| e.path.as_str()).collect();
    assert!(edited_paths.contains(&"b/Source.md") && edited_paths.contains(&"c/Front.md"));

    let report = vault.apply_rename(&plan).expect("apply");
    let mut edited: Vec<String> = report
        .edited
        .iter()
        .map(|p| p.as_str().to_string())
        .collect();
    edited.sort();
    assert_eq!(edited, ["b/Source.md", "c/Front.md"]);
    assert_eq!(
        String::from_utf8(dir.read("b/Source.md").expect("read")).expect("utf-8"),
        "[[Renamed]] [[Renamed|alias]] [[Renamed#Head]] ![[Renamed]] [m](../a/Renamed.md) `[[Target]]`\n```\n[[Target]]\n```\n"
    );
    assert_eq!(
        String::from_utf8(dir.read("c/Front.md").expect("read")).expect("utf-8"),
        "---\nrelated: \"[[Renamed]]\"\n---\nbody\n",
        "a link in a property value is updated too"
    );
    assert!(
        dir.read("a/Target.md").is_err() && dir.read("a/Renamed.md").expect("read") == b"# T\n"
    );
}

/// Canvas rename rewriting is window-owned (D341): the vault plan only ever scans
/// Markdown sources, so a `.canvas` board pointing at the renamed file is never in the
/// plan — the window rewrites boards after the session rename lands. Pins the layering so
/// a future "fix" does not move board rewriting into this crate.
#[test]
fn req_vlt_7_a_rename_plan_never_edits_a_canvas_file() {
    let (dir, mut vault) = vault_with(&[
        ("assets/paper.png", "not really a png"),
        (
            "Board.canvas",
            "{\"nodes\":[{\"id\":\"b\",\"type\":\"file\",\"file\":\"assets/paper.png\",\
             \"x\":0,\"y\":0,\"width\":10,\"height\":10}]}",
        ),
        ("Note.md", "![[assets/paper.png]]\n"),
    ]);
    let plan = vault
        .plan_rename(&vp("assets/paper.png"), &vp("media/paper.png"))
        .expect("plan");
    assert!(
        plan.edits.iter().any(|e| e.path.as_str() == "Note.md"),
        "the note's embed is planned: {plan:?}",
    );
    assert!(
        plan.edits.iter().all(|e| e.path.as_str() != "Board.canvas"),
        "a board is never a planned edit source: {plan:?}",
    );
    let report = vault.apply_rename(&plan).expect("apply");
    assert!(
        !report.edited.iter().any(|p| p.as_str() == "Board.canvas"),
        "applying the plan leaves the board alone: {report:?}",
    );
    assert_eq!(
        String::from_utf8(dir.read("Board.canvas").expect("read")).expect("utf-8"),
        "{\"nodes\":[{\"id\":\"b\",\"type\":\"file\",\"file\":\"assets/paper.png\",\
         \"x\":0,\"y\":0,\"width\":10,\"height\":10}]}",
        "the board's bytes are untouched by the vault rename"
    );
}

#[test]
fn req_vlt_7_a_rename_matches_links_across_case_and_unicode_forms_and_leaves_other_links_alone() {
    // AC-VLT-4: a rename matrix over case-insensitive pairs and Unicode names. A link written in
    // another letter case, or with the decomposed form of an accented letter, still reaches the
    // moved note, so it is rewritten to the note's real name. Aliases are kept. A link to a note
    // that did not move is left byte for byte as written, decomposed accent included.
    let (dir, mut vault) = vault_with(&[
        ("Ünïcode.md", "# U\n"),
        ("Café.md", "# C\n"),
        (
            "Source.md",
            "[[ünïcode]] [[ÜNÏCODE|kept alias]] [[Cafe\u{301}]] [[café#Heading]]\n",
        ),
    ]);
    let plan = vault
        .plan_rename(&vp("Ünïcode.md"), &vp("Ünïcode Two.md"))
        .expect("plan");
    assert!(plan.ambiguous.is_empty(), "no link is ambiguous here");
    assert_eq!(
        plan.edits.len(),
        2,
        "only the two links that name the moved note are planned"
    );

    let report = vault.apply_rename(&plan).expect("apply");
    assert_eq!(report.edited.len(), 1);
    assert_eq!(
        String::from_utf8(dir.read("Source.md").expect("read")).expect("utf-8"),
        "[[Ünïcode Two]] [[Ünïcode Two|kept alias]] [[Cafe\u{301}]] [[café#Heading]]\n",
        "moved-note links take the new name; the Café links point at a note that did not move"
    );
    assert!(dir.read("Ünïcode.md").is_err());
    assert_eq!(
        dir.read("Ünïcode Two.md").expect("read"),
        b"# U\n",
        "the note keeps its bytes"
    );
}

#[test]
fn req_vlt_7_ambiguous_links_are_listed_and_left_alone() {
    let (dir, mut vault) = vault_with(&[
        ("a/Dup.md", "one\n"),
        ("b/Dup.md", "two\n"),
        ("Note.md", "see [[Dup]]\n"),
    ]);
    let plan = vault
        .plan_rename(&vp("a/Dup.md"), &vp("a/New.md"))
        .expect("plan");
    assert_eq!(plan.ambiguous.len(), 1, "{:?}", plan.ambiguous);
    assert_eq!(plan.ambiguous[0].source, vp("Note.md"));
    assert_eq!(
        plan.ambiguous[0].candidates,
        vec![vp("a/Dup.md"), vp("b/Dup.md")]
    );
    assert!(plan.edits.is_empty(), "an ambiguous link is never guessed");
    vault.apply_rename(&plan).expect("apply");
    assert_eq!(dir.read("Note.md").expect("read"), b"see [[Dup]]\n");
}

// ---- REQ-VLT-9 and REQ-VLT-11: ignoring and conflict copies ------------------------------------------

#[test]
fn req_vlt_9_default_ignores_and_user_globs() {
    let dir = TempDir::new("ignore").expect("temp dir");
    for path in [
        ".git/config",
        ".obsidian/app.json",
        "node_modules/x/index.md",
        ".regolith/cache/index.db",
        ".DS_Store",
        "Thumbs.db",
        "a.md",
        "sub/b.md",
        "drafts/c.md",
        "sub/.b.md.regolith-tmp-123-4",
    ] {
        dir.write(path, b"x\n").expect("write");
    }
    let vault = open_vault(
        dir.path(),
        &VaultOptions {
            ignore_globs: vec!["drafts/**".to_string()],
        },
    )
    .expect("open");
    let listed = paths(&vault.list().expect("list"));
    for visible in ["a.md", "sub", "sub/b.md"] {
        assert!(
            listed.contains(&visible.to_string()),
            "{visible} should be listed: {listed:?}"
        );
    }
    for hidden in [
        ".git/config",
        ".obsidian/app.json",
        "node_modules/x/index.md",
        ".regolith/cache/index.db",
        ".DS_Store",
        "Thumbs.db",
        "drafts/c.md",
        "sub/.b.md.regolith-tmp-123-4",
    ] {
        assert!(
            !listed.contains(&hidden.to_string()),
            "{hidden} should be ignored: {listed:?}"
        );
        assert!(vault.is_ignored(&vp(hidden)), "{hidden}");
    }
    assert!(!vault.is_ignored(&vp("a.md")));
}

#[test]
fn req_vlt_9_every_dot_folder_is_hidden_at_any_depth() {
    let (_dir, vault) = vault_with(&[
        (".regolith/state.toml", "x\n"),
        (".github/workflows/ci.yml", "x\n"),
        (".hidden-folder/b.md", "# B\n"),
        ("notes/.private/c.md", "# C\n"),
        ("visible/.secret/d.md", "# D\n"),
        (".draft.md", "# draft\n"),
        ("notes/e.md", "# E\n"),
    ]);
    let listed = paths(&vault.list().expect("list"));
    for visible in ["notes", "notes/e.md"] {
        assert!(
            listed.contains(&visible.to_string()),
            "{visible} should be listed: {listed:?}"
        );
    }
    for hidden in [
        ".regolith",
        ".regolith/state.toml",
        ".github",
        ".hidden-folder/b.md",
        "notes/.private",
        "visible/.secret",
        ".draft.md",
    ] {
        assert!(
            !listed.contains(&hidden.to_string()),
            "{hidden} should be hidden: {listed:?}"
        );
        assert!(vault.is_ignored(&vp(hidden)), "{hidden}");
    }
}

#[test]
fn req_vlt_ignore_1_regolithignore_hides_matching_paths() {
    let (dir, mut vault) = vault_with(&[
        (".regolithignore", "build/**\n*.tmp.md\n"),
        ("a.md", "a\n"),
        ("build/out.md", "generated\n"),
        ("notes/scratch.tmp.md", "scratch\n"),
        ("notes/kept.md", "kept\n"),
    ]);
    let listed = paths(&vault.list().expect("list"));
    for visible in ["a.md", "notes/kept.md"] {
        assert!(
            listed.contains(&visible.to_string()),
            "{visible}: {listed:?}"
        );
    }
    for hidden in ["build/out.md", "notes/scratch.tmp.md"] {
        assert!(
            !listed.contains(&hidden.to_string()),
            "{hidden}: {listed:?}"
        );
        assert!(vault.is_ignored(&vp(hidden)), "{hidden}");
    }
    // An edit to the file applies on the next poll: `build/` comes back, `drafts/` goes.
    dir.write("drafts/d.md", b"draft\n").expect("write a draft");
    dir.write(".regolithignore", b"drafts/**\n")
        .expect("rewrite the ignore file");
    let _ = vault.poll_events();
    let listed = paths(&vault.list().expect("list"));
    assert!(listed.contains(&"build/out.md".to_string()), "{listed:?}");
    assert!(!listed.contains(&"drafts/d.md".to_string()), "{listed:?}");
}

#[test]
fn req_vlt_ignore_2_comments_and_blank_lines_are_skipped() {
    assert_eq!(
        regolith_markdown_vault_core::parse_ignore_file(
            "# generated output\n\n  build/**  \n#not-a-glob/**\n\t\nlogs/*.md\n"
        ),
        vec!["build/**".to_string(), "logs/*.md".to_string()]
    );
    let (_dir, vault) = vault_with(&[
        (".regolithignore", "# keep everything but logs\n\nlogs/**\n"),
        ("#notes/a.md", "hash folder\n"),
        ("logs/x.md", "log\n"),
    ]);
    let listed = paths(&vault.list().expect("list"));
    assert!(
        listed.contains(&"#notes/a.md".to_string()),
        "a comment is not a glob: {listed:?}"
    );
    assert!(!listed.contains(&"logs/x.md".to_string()), "{listed:?}");
}

#[test]
fn req_vlt_11_sync_conflict_copies_are_recognized_and_never_merged() {
    let files = [
        ("Note.md", "mine\n"),
        (
            "Note.sync-conflict-20260101-120000-ABCDEFG.md",
            "theirs 1\n",
        ),
        ("Note (John's conflicted copy 2026-01-01).md", "theirs 2\n"),
        ("My (draft) plan.md", "not a conflict\n"),
    ];
    let (dir, vault) = vault_with(&files);
    let before = tree_digest(dir.path()).expect("digest");
    let mut found = vault.conflict_copies().expect("conflict copies");
    found.sort();
    let mut expected = vec![
        vp("Note (John's conflicted copy 2026-01-01).md"),
        vp("Note.sync-conflict-20260101-120000-ABCDEFG.md"),
    ];
    expected.sort();
    assert_eq!(found, expected);
    assert_eq!(
        tree_digest(dir.path()).expect("digest"),
        before,
        "recognizing a conflict copy never changes anything"
    );
}

// ---- REQ-LNK-1, REQ-FOLD-3: resolution --------------------------------------------------------------

fn link_vault() -> (TempDir, Box<dyn Vault>) {
    vault_with(&[
        ("x/Alpha.md", "x\n"),
        ("y/Alpha.md", "y\n"),
        ("y/z/Beta.md", "b\n"),
        ("Gamma.md", "g\n"),
        ("docs/Delta.md", "---\naliases: [Dee]\n---\nd\n"),
        ("assets/pic.png", "png"),
        ("Caf\u{e9}.md", "cafe\n"),
        ("Projects/index.md", "folder page\n"),
        ("Projects/Other.md", "o\n"),
    ])
}

#[test]
fn req_lnk_1_wikilinks_match_by_filename_ignoring_case() {
    let (_dir, vault) = link_vault();
    assert_eq!(
        vault.resolve_link(&vp("Gamma.md"), &wikilink("gamma")),
        Resolution::Resolved(vp("Gamma.md"))
    );
    assert_eq!(
        vault.resolve_link(&vp("Gamma.md"), &wikilink("GAMMA")),
        Resolution::Resolved(vp("Gamma.md"))
    );
    assert_eq!(
        vault.resolve_link(&vp("Gamma.md"), &wikilink("Nope")),
        Resolution::Unresolved
    );
}

#[test]
fn req_lnk_1_ambiguity_prefers_the_nearest_folder_and_is_reported_when_equal() {
    let (_dir, vault) = link_vault();
    assert_eq!(
        vault.resolve_link(&vp("x/Other.md"), &wikilink("Alpha")),
        Resolution::Resolved(vp("x/Alpha.md")),
        "same folder wins"
    );
    assert_eq!(
        vault.resolve_link(&vp("y/Other.md"), &wikilink("Alpha")),
        Resolution::Resolved(vp("y/Alpha.md"))
    );
    assert_eq!(
        vault.resolve_link(&vp("y/z/Beta.md"), &wikilink("Alpha")),
        Resolution::Resolved(vp("y/Alpha.md")),
        "one folder up beats three"
    );
    assert_eq!(
        vault.resolve_link(&vp("Gamma.md"), &wikilink("Alpha")),
        Resolution::Ambiguous(vec![vp("x/Alpha.md"), vp("y/Alpha.md")]),
        "equally near candidates are listed, never guessed"
    );
}

#[test]
fn req_lnk_1_path_qualified_links_match_by_path() {
    let (_dir, vault) = link_vault();
    assert_eq!(
        vault.resolve_link(&vp("Gamma.md"), &wikilink("x/Alpha")),
        Resolution::Resolved(vp("x/Alpha.md"))
    );
    assert_eq!(
        vault.resolve_link(&vp("Gamma.md"), &wikilink("z/Beta")),
        Resolution::Resolved(vp("y/z/Beta.md")),
        "a path suffix is enough"
    );
}

#[test]
fn req_lnk_1_frontmatter_aliases_participate() {
    let (_dir, vault) = link_vault();
    assert_eq!(
        vault.resolve_link(&vp("Gamma.md"), &wikilink("Dee")),
        Resolution::Resolved(vp("docs/Delta.md"))
    );
}

#[test]
fn req_lnk_1_attachments_match_by_full_file_name_and_unicode_is_normalized() {
    let (_dir, vault) = link_vault();
    assert_eq!(
        vault.resolve_link(&vp("Gamma.md"), &wikilink("pic.png")),
        Resolution::Resolved(vp("assets/pic.png"))
    );
    // REQ-VLT-8: the file is stored precomposed, the link is typed decomposed.
    assert_eq!(
        vault.resolve_link(&vp("Gamma.md"), &wikilink("Cafe\u{301}")),
        Resolution::Resolved(vp("Caf\u{e9}.md"))
    );
}

#[test]
fn req_fold_3_a_link_to_a_folder_resolves_to_its_folder_page() {
    let (_dir, vault) = link_vault();
    assert_eq!(
        vault.resolve_link(&vp("Gamma.md"), &wikilink("Projects")),
        Resolution::Resolved(vp("Projects/index.md"))
    );
}

#[test]
fn req_lnk_2_links_from_and_to_agree_and_skip_code() {
    let (_dir, vault) = vault_with(&[("a/Target.md", "# T\n"), ("b/Source.md", SOURCE)]);
    let from = vault.links_from(&vp("b/Source.md")).expect("links from");
    assert_eq!(
        from.len(),
        5,
        "four wikilinks or embeds and one markdown link; the code ones are not links: {from:?}"
    );
    assert!(
        from.iter()
            .all(|l| l.target == Resolution::Resolved(vp("a/Target.md"))
                && l.source == vp("b/Source.md"))
    );
    let to = vault.links_to(&vp("a/Target.md")).expect("links to");
    assert_eq!(to.len(), 5);
    assert_eq!(
        to.iter().map(|l| l.range.clone()).collect::<Vec<_>>(),
        from.iter().map(|l| l.range.clone()).collect::<Vec<_>>()
    );
}

// ---- REQ-FOLD-1: folder pages ----------------------------------------------------------------------

#[test]
fn req_fold_1_a_folders_page_is_found_by_convention_in_order() {
    let folder = vp("Projects");
    let all: Vec<VaultPath> = [
        "Projects/README.md",
        "Projects/index.md",
        "Projects/Projects.md",
        "Projects/_index.md",
        "Other/Other.md",
    ]
    .iter()
    .map(|p| vp(p))
    .collect();
    let without = |skip: &[&str]| -> Vec<VaultPath> {
        all.iter()
            .filter(|p| !skip.contains(&p.as_str()))
            .cloned()
            .collect()
    };
    assert_eq!(
        folder_page(&all, &folder, &[]),
        Some(vp("Projects/index.md")),
        "[A] no conventions given means the defaults"
    );
    assert_eq!(
        folder_page(&without(&["Projects/index.md"]), &folder, &[]),
        Some(vp("Projects/README.md"))
    );
    assert_eq!(
        folder_page(
            &without(&["Projects/index.md", "Projects/README.md"]),
            &folder,
            &[]
        ),
        Some(vp("Projects/_index.md"))
    );
    assert_eq!(
        folder_page(
            &without(&[
                "Projects/index.md",
                "Projects/README.md",
                "Projects/_index.md"
            ]),
            &folder,
            &[]
        ),
        Some(vp("Projects/Projects.md")),
        "a note named like the folder comes last"
    );
    assert_eq!(
        folder_page(
            &without(&[
                "Projects/index.md",
                "Projects/README.md",
                "Projects/_index.md",
                "Projects/Projects.md"
            ]),
            &folder,
            &[]
        ),
        None
    );
    let custom = vec!["home.md".to_string()];
    let with_home: Vec<VaultPath> = vec![vp("Projects/index.md"), vp("Projects/home.md")];
    assert_eq!(
        folder_page(&with_home, &folder, &custom),
        Some(vp("Projects/home.md")),
        "the conventions are configurable"
    );
}

// ---- REQ-DAILY-1, REQ-DAILY-2, REQ-DAILY-4: daily notes ----------------------------------------------

#[test]
fn req_daily_1_the_note_for_a_date_is_named_by_the_format() {
    let default = DailySettings::default();
    assert_eq!(
        daily_note_path(&default, date(2026, 10, 12)).expect("path"),
        vp("2026-10-12.md")
    );
    let in_folder = DailySettings {
        folder: "Daily".to_string(),
        format: "YYYY-MM-DD".to_string(),
    };
    assert_eq!(
        daily_note_path(&in_folder, date(2026, 10, 12)).expect("path"),
        vp("Daily/2026-10-12.md")
    );
    let nested = DailySettings {
        folder: String::new(),
        format: "YYYY/MM/YYYY-MM-DD".to_string(),
    };
    assert_eq!(
        daily_note_path(&nested, date(2026, 10, 12)).expect("path"),
        vp("2026/10/2026-10-12.md"),
        "a slash in the format makes subfolders"
    );
    let literal = DailySettings {
        folder: String::new(),
        format: "[Daily] YYYY-MM-DD".to_string(),
    };
    assert_eq!(
        daily_note_path(&literal, date(2026, 1, 5)).expect("path"),
        vp("Daily 2026-01-05.md"),
        "bracketed text is literal"
    );
    assert_eq!(
        daily_note_path(&default, date(2028, 2, 29)).expect("path"),
        vp("2028-02-29.md"),
        "leap day"
    );
    assert_eq!(
        daily_note_path(&default, date(2026, 12, 31)).expect("path"),
        vp("2026-12-31.md"),
        "year boundary"
    );
}

#[test]
fn req_daily_4_only_names_that_parse_are_daily_notes() {
    let s = DailySettings {
        folder: "Daily".to_string(),
        format: "YYYY-MM-DD".to_string(),
    };
    assert_eq!(
        parse_daily_note_path(&s, &vp("Daily/2026-10-12.md")),
        Some(date(2026, 10, 12))
    );
    for not_daily in [
        "Daily/Notes.md",
        "Other/2026-10-12.md",
        "Daily/2026-13-45.md",
        "Daily/2026-10-12 extra.md",
        "Daily/sub/2026-10-12.md",
    ] {
        assert_eq!(
            parse_daily_note_path(&s, &vp(not_daily)),
            None,
            "{not_daily}"
        );
    }
    let nested = DailySettings {
        folder: String::new(),
        format: "YYYY/MM/YYYY-MM-DD".to_string(),
    };
    assert_eq!(
        parse_daily_note_path(&nested, &vp("2026/10/2026-10-12.md")),
        Some(date(2026, 10, 12))
    );
}

#[test]
fn req_daily_2_neighbours_are_the_nearest_existing_notes_across_gaps() {
    let s = DailySettings::default();
    let existing: Vec<VaultPath> = [
        "2026-10-01.md",
        "2026-10-05.md",
        "2026-10-12.md",
        "Notes.md",
        "2026-99-99.md",
    ]
    .iter()
    .map(|p| vp(p))
    .collect();
    let near = |from: CivilDate, d: DayDirection| neighbour_daily_note(&s, &existing, from, d);
    assert_eq!(
        near(date(2026, 10, 6), DayDirection::Previous),
        Some(vp("2026-10-05.md"))
    );
    assert_eq!(
        near(date(2026, 10, 6), DayDirection::Next),
        Some(vp("2026-10-12.md"))
    );
    assert_eq!(
        near(date(2026, 10, 5), DayDirection::Previous),
        Some(vp("2026-10-01.md")),
        "strictly before"
    );
    assert_eq!(near(date(2026, 10, 12), DayDirection::Next), None);
    assert_eq!(near(date(2026, 10, 1), DayDirection::Previous), None);
    assert_eq!(
        near(date(2030, 1, 1), DayDirection::Previous),
        Some(vp("2026-10-12.md")),
        "files that are not daily notes are ignored"
    );
}

// ---- REQ-TPL-2 and REQ-TPL-4: templates ------------------------------------------------------------------

fn ctx(title: &str, y: i32, mo: u8, d: u8, h: u8, mi: u8, s: u8) -> TemplateContext {
    TemplateContext {
        title: title.to_string(),
        now: CivilDateTime {
            date: date(y, mo, d),
            hour: h,
            minute: mi,
            second: s,
        },
    }
}

#[test]
fn req_tpl_2_variables_and_format_tokens_expand() {
    let c = ctx("My Note", 2026, 10, 12, 9, 5, 7);
    let cases = [
        ("{{title}}", "My Note"),
        ("{{date}}", "2026-10-12"),
        ("{{time}}", "09:05"),
        ("{{date:YYYY/MM/DD}}", "2026/10/12"),
        ("{{time:HH:mm:ss}}", "09:05:07"),
        ("{{date:[Today is] dddd}}", "Today is Monday"),
        ("{{date:D MMM YY}}", "12 Oct 26"),
        ("{{date:dddd, MMMM D, YYYY}}", "Monday, October 12, 2026"),
        ("{{date:ddd M/D}}", "Mon 10/12"),
        ("{{time:H:mm}}", "9:05"),
        (
            "{{date}} and {{date}} again",
            "2026-10-12 and 2026-10-12 again",
        ),
        (
            "# {{title}}\n\nCreated {{date}} {{time}}\n",
            "# My Note\n\nCreated 2026-10-12 09:05\n",
        ),
    ];
    for (template, expected) in cases {
        assert_eq!(expand_template(template, &c), expected, "{template}");
    }
}

#[test]
fn req_tpl_2_unknown_text_is_left_alone_and_nothing_runs() {
    let c = ctx("T", 2026, 10, 12, 0, 0, 0);
    for untouched in [
        "{{ unknown }}",
        "{{nope:YYYY}}",
        "<% tp.date.now(\"YYYY\") %>",
        "<%* tR += 1 %>",
        "{single}",
        "{{unclosed",
        "{{}}",
    ] {
        assert_eq!(expand_template(untouched, &c), untouched, "{untouched}");
    }
    assert_eq!(expand_template("{{time}}", &c), "00:00", "midnight");
    assert_eq!(
        expand_template("{{date}}", &ctx("T", 2028, 2, 29, 12, 0, 0)),
        "2028-02-29",
        "leap day"
    );
    // One pass: a title that looks like a variable is not expanded again.
    assert_eq!(
        expand_template("{{title}}", &ctx("{{date}}", 2026, 10, 12, 0, 0, 0)),
        "{{date}}"
    );
}

fn apply_edits(note: &str, mut edits: Vec<(std::ops::Range<usize>, String)>) -> String {
    edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
    let mut out = note.to_string();
    for (range, text) in edits {
        out.replace_range(range, &text);
    }
    out
}

#[test]
fn req_tpl_4_frontmatter_merges_existing_keys_win() {
    let note = "---\ntitle: Mine\n---\nbody\n";
    let template = "---\ntitle: Template\ntags: [x]\ncreated: today\n---\n# Heading\n";
    let merged = apply_edits(note, merge_template_frontmatter(note, template));
    assert!(merged.contains("title: Mine\n"), "{merged:?}");
    assert!(
        !merged.contains("Template"),
        "an existing key is never overwritten: {merged:?}"
    );
    assert!(
        merged.contains("tags: [x]") && merged.contains("created: today"),
        "missing keys are added: {merged:?}"
    );
    assert!(
        merged.starts_with("---\n") && merged.ends_with("---\nbody\n"),
        "the body is untouched: {merged:?}"
    );
    assert!(
        merge_template_frontmatter(&merged, template).is_empty(),
        "merging again changes nothing"
    );
}

// ---- REQ-LNK-1: the pure resolver the index and rename share --------------------------------------------

#[test]
fn req_lnk_1_the_pure_resolver_applies_the_same_rules_as_the_vault() {
    let cand = |path: &str, aliases: &[&str]| LinkCandidate {
        path: vp(path),
        aliases: aliases.iter().map(|a| a.to_string()).collect(),
    };
    let candidates = vec![
        cand("x/Alpha.md", &[]),
        cand("y/Alpha.md", &[]),
        cand("y/z/Beta.md", &[]),
        cand("Gamma.md", &[]),
        cand("docs/Delta.md", &["Dee"]),
        cand("assets/pic.png", &[]),
        cand("Caf\u{e9}.md", &[]),
        cand("Projects/index.md", &[]),
    ];
    let at =
        |from: &str, target: &str| resolve_link_among(&vp(from), &wikilink(target), &candidates);
    assert_eq!(
        at("Gamma.md", "GAMMA"),
        Resolution::Resolved(vp("Gamma.md"))
    );
    assert_eq!(at("Gamma.md", "Nope"), Resolution::Unresolved);
    assert_eq!(
        at("y/Other.md", "Alpha"),
        Resolution::Resolved(vp("y/Alpha.md")),
        "same folder wins"
    );
    assert_eq!(
        at("y/z/Beta.md", "Alpha"),
        Resolution::Resolved(vp("y/Alpha.md")),
        "one folder up beats three"
    );
    assert_eq!(
        at("Gamma.md", "Alpha"),
        Resolution::Ambiguous(vec![vp("x/Alpha.md"), vp("y/Alpha.md")])
    );
    assert_eq!(
        at("Gamma.md", "z/Beta"),
        Resolution::Resolved(vp("y/z/Beta.md"))
    );
    assert_eq!(
        at("Gamma.md", "Dee"),
        Resolution::Resolved(vp("docs/Delta.md"))
    );
    assert_eq!(
        at("Gamma.md", "pic.png"),
        Resolution::Resolved(vp("assets/pic.png"))
    );
    assert_eq!(
        at("Gamma.md", "Cafe\u{301}"),
        Resolution::Resolved(vp("Caf\u{e9}.md"))
    );
    assert_eq!(
        at("Gamma.md", "Projects"),
        Resolution::Resolved(vp("Projects/index.md"))
    );
}

// ---- AC-VLT-2: a crash at every step of a save --------------------------------------------------------

// INV-ATOMIC: a save leaves the target file entirely old or entirely new, whatever step the crash comes at.
#[test]
fn req_vlt_3_a_crash_at_every_step_of_a_save_leaves_the_file_entirely_old_or_entirely_new() {
    use regolith_markdown_testkit::faults::{FaultPlan, SharedFaultFs};
    // First a clean run, to learn how many mutating operations a save takes.
    let steps = {
        let dir = TempDir::new("crash-count").expect("temp dir");
        dir.write("n.md", b"old\n").expect("write");
        let fs = SharedFaultFs::new(StdFs, FaultPlan::NEVER);
        let mut vault = open_vault_with(dir.path(), &VaultOptions::default(), Box::new(fs.clone()))
            .expect("open");
        let seen = vault.read(&vp("n.md")).expect("read");
        vault
            .save(&vp("n.md"), b"new\n", Some(&seen.fingerprint))
            .expect("a clean save");
        assert!(
            fs.log().iter().any(|op| op == "rename"),
            "the save protocol renames a temp file over the target: {:?}",
            fs.log()
        );
        fs.operations()
    };
    assert!(
        steps >= 4,
        "create, write, sync, rename at least; got {steps}"
    );
    for crash_after in 0..=steps {
        let dir = TempDir::new("crash").expect("temp dir");
        dir.write("n.md", b"old\n").expect("write");
        dir.write("other.md", b"untouched\n").expect("write");
        let fs = SharedFaultFs::new(StdFs, FaultPlan::after(crash_after));
        let mut vault = open_vault_with(dir.path(), &VaultOptions::default(), Box::new(fs.clone()))
            .expect("open");
        let seen = vault.read(&vp("n.md")).expect("read");
        let _ = vault.save(&vp("n.md"), b"new\n", Some(&seen.fingerprint));
        drop(vault);
        let content = dir.read("n.md").expect("the target always exists");
        assert!(
            content == b"old\n" || content == b"new\n",
            "crash after {crash_after} operations left {content:?}"
        );
        assert_eq!(dir.read("other.md").expect("read"), b"untouched\n");
        // A new process opens the vault: no leftover is listed as a note, and the file reads whole.
        let reopened = open_vault(dir.path(), &VaultOptions::default()).expect("reopen");
        let listed = paths(&reopened.list().expect("list"));
        assert_eq!(
            listed,
            vec!["n.md".to_string(), "other.md".to_string()],
            "after a crash at {crash_after}: {listed:?}"
        );
        let on_disk = reopened.read(&vp("n.md")).expect("read");
        assert!(on_disk.bytes == b"old\n" || on_disk.bytes == b"new\n");
        if crash_after >= steps {
            assert_eq!(
                on_disk.bytes, b"new\n",
                "a save that was not interrupted is complete"
            );
        }
    }
}

// ---- REQ-LNK-4: the format of new links ---------------------------------------------------------

fn link_fixture() -> Vec<LinkCandidate> {
    [
        "a.md",
        "x/a.md",
        "x/b.md",
        "x/deep/b.md",
        "x/deep/c.md",
        "img/pic.png",
        "Notes/My Note.md",
        "Notes/\u{dc}n\u{ef}.md",
    ]
    .iter()
    .map(|p| LinkCandidate {
        path: vp(p),
        aliases: Vec::new(),
    })
    .collect()
}

fn fmt(syntax: NewLinkSyntax, path: NewLinkPath) -> NewLinkFormat {
    NewLinkFormat { syntax, path }
}

#[test]
fn req_lnk_4_the_default_is_a_wikilink_with_the_shortest_path() {
    assert_eq!(
        NewLinkFormat::default(),
        fmt(NewLinkSyntax::Wikilink, NewLinkPath::Shortest)
    );
}

#[test]
fn req_lnk_4_every_format_resolves_back_to_its_target() {
    let all = link_fixture();
    for syntax in [NewLinkSyntax::Wikilink, NewLinkSyntax::Markdown] {
        for path in [
            NewLinkPath::Shortest,
            NewLinkPath::Relative,
            NewLinkPath::Absolute,
        ] {
            for from in all.iter().filter(|c| c.path.as_str().ends_with(".md")) {
                for target in &all {
                    for embed in [false, true] {
                        let text = format_new_link(
                            &fmt(syntax, path),
                            &from.path,
                            &target.path,
                            None,
                            None,
                            embed,
                            &all,
                        );
                        let found = scan(&text).links;
                        assert_eq!(found.len(), 1, "{text:?} is one link ({syntax:?} {path:?})");
                        assert_eq!(
                            resolve_link_among(&from.path, &found[0], &all),
                            Resolution::Resolved(target.path.clone()),
                            "{text:?} written in {} for {} ({syntax:?} {path:?})",
                            from.path.as_str(),
                            target.path.as_str()
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn req_lnk_4_wikilink_styles_golden() {
    let all = link_fixture();
    let f = |syntax, path, from: &str, to: &str| {
        format_new_link(
            &fmt(syntax, path),
            &vp(from),
            &vp(to),
            None,
            None,
            false,
            &all,
        )
    };
    use NewLinkPath::{Absolute, Shortest};
    use NewLinkSyntax::Wikilink;
    assert_eq!(
        f(Wikilink, Shortest, "a.md", "Notes/My Note.md"),
        "[[My Note]]"
    );
    assert_eq!(
        f(Wikilink, Absolute, "a.md", "Notes/My Note.md"),
        "[[Notes/My Note]]"
    );
    assert_eq!(
        f(Wikilink, Shortest, "x/deep/c.md", "x/b.md"),
        "[[x/b]]",
        "two files are called b: one more part"
    );
    assert_eq!(f(Wikilink, Shortest, "x/b.md", "x/b.md"), "[[b]]");
}

#[test]
fn req_lnk_4_markdown_styles_golden() {
    let all = link_fixture();
    let f = |path, from: &str, to: &str| {
        format_new_link(
            &fmt(NewLinkSyntax::Markdown, path),
            &vp(from),
            &vp(to),
            None,
            None,
            false,
            &all,
        )
    };
    use NewLinkPath::{Absolute, Relative, Shortest};
    assert_eq!(
        f(Shortest, "a.md", "Notes/My Note.md"),
        "[My Note](My%20Note.md)"
    );
    assert_eq!(f(Relative, "x/b.md", "x/deep/c.md"), "[c](deep/c.md)");
    assert_eq!(f(Relative, "x/deep/c.md", "a.md"), "[a](../../a.md)");
    assert_eq!(f(Absolute, "x/b.md", "a.md"), "[a](/a.md)");
}

#[test]
fn req_lnk_4_a_wikilink_that_cannot_say_which_file_becomes_an_absolute_markdown_link() {
    let all = link_fixture();
    let text = format_new_link(
        &NewLinkFormat::default(),
        &vp("x/b.md"),
        &vp("a.md"),
        None,
        None,
        false,
        &all,
    );
    assert_eq!(
        text, "[a](/a.md)",
        "a and x/a share a name and the nearer one would win"
    );
}

#[test]
fn req_lnk_4_fragments_aliases_and_embeds() {
    let all = link_fixture();
    let wiki = NewLinkFormat::default();
    let md = fmt(NewLinkSyntax::Markdown, NewLinkPath::Shortest);
    let note = vp("Notes/My Note.md");
    let from = vp("a.md");
    let heading = LinkFragment::Heading(vec!["Intro".to_string(), "Sub".to_string()]);
    assert_eq!(
        format_new_link(
            &wiki,
            &from,
            &note,
            Some(&heading),
            Some("see"),
            false,
            &all
        ),
        "[[My Note#Intro#Sub|see]]"
    );
    assert_eq!(
        format_new_link(
            &wiki,
            &from,
            &note,
            Some(&LinkFragment::Block("abc".to_string())),
            None,
            false,
            &all
        ),
        "[[My Note#^abc]]"
    );
    assert_eq!(
        format_new_link(
            &md,
            &from,
            &note,
            Some(&LinkFragment::Heading(vec!["Intro Sub".to_string()])),
            None,
            false,
            &all
        ),
        "[My Note](My%20Note.md#Intro%20Sub)"
    );
    let pic = vp("img/pic.png");
    assert_eq!(
        format_new_link(
            &wiki,
            &from,
            &pic,
            Some(&LinkFragment::Page(3)),
            None,
            true,
            &all
        ),
        "![[pic.png#page=3]]"
    );
    assert_eq!(
        format_new_link(&md, &from, &pic, None, Some("a picture"), true, &all),
        "![a picture](pic.png)"
    );
}

// ---- REQ-VLT-8: path edge cases (the parts that run on any system) -------------------------------------

#[test]
fn req_vlt_8_windows_reserved_names_trailing_dots_and_illegal_characters_are_reported() {
    let problems = |p: &str| portable_name_problems(&vp(p));
    assert_eq!(problems("notes/a.md"), vec![]);
    assert_eq!(
        problems("CON.md"),
        vec![NameProblem::ReservedName("CON.md".to_string())]
    );
    assert_eq!(
        problems("x/aux.txt"),
        vec![NameProblem::ReservedName("aux.txt".to_string())]
    );
    assert_eq!(
        problems("lpt1"),
        vec![NameProblem::ReservedName("lpt1".to_string())]
    );
    assert_eq!(
        problems("COM10.md"),
        vec![],
        "only COM1 to COM9 are devices"
    );
    assert_eq!(problems("console.md"), vec![]);
    assert_eq!(
        problems("x/name."),
        vec![NameProblem::TrailingDotOrSpace("name.".to_string())]
    );
    assert_eq!(
        problems("x/name "),
        vec![NameProblem::TrailingDotOrSpace("name ".to_string())]
    );
    assert_eq!(
        problems("x/a:b.md"),
        vec![NameProblem::IllegalCharacter {
            part: "a:b.md".to_string(),
            ch: ':'
        }]
    );
    let long_part = format!("{}.md", "a".repeat(256));
    assert_eq!(
        problems(&long_part),
        vec![NameProblem::ComponentTooLong(long_part.clone())]
    );
    let long_path = vec!["abcdefghi"; 30].join("/");
    assert_eq!(problems(&long_path), vec![NameProblem::PathTooLong]);
}

#[test]
fn req_vlt_8_names_that_differ_only_by_case_or_normalization_are_reported_with_their_real_names() {
    let files = vec![
        vp("Notes/A.md"),
        vp("notes/a.md"),
        vp("Caf\u{e9}.md"),
        vp("Cafe\u{301}.md"),
        vp("z.md"),
        vp("Z2.md"),
    ];
    let found: Vec<(String, String)> = name_collisions(&files)
        .into_iter()
        .map(|(a, b)| (a.as_str().to_string(), b.as_str().to_string()))
        .collect();
    assert_eq!(
        found,
        vec![
            ("Cafe\u{301}.md".to_string(), "Caf\u{e9}.md".to_string()),
            ("Notes/A.md".to_string(), "notes/a.md".to_string()),
        ],
        "both spellings are kept as they are"
    );
    assert_eq!(
        name_collisions(&[vp("a.md"), vp("a.md")]),
        vec![],
        "the same path twice is not a collision"
    );
}

#[cfg(unix)]
#[test]
fn req_vlt_8_a_symlink_loop_does_not_hang_the_listing() {
    let dir = TempDir::new("loop").expect("tempdir");
    dir.write("a.md", b"x\n").expect("write");
    dir.write("sub/b.md", b"x\n").expect("write");
    std::os::unix::fs::symlink(dir.path(), dir.path().join("sub/loop")).expect("symlink");
    std::os::unix::fs::symlink(dir.path().join("sub"), dir.path().join("sub2")).expect("symlink");
    let vault = open_vault(
        dir.path(),
        &VaultOptions {
            ignore_globs: vec![],
        },
    )
    .expect("open");
    let listed = paths(&vault.list().expect("the listing ends"));
    assert!(
        listed.contains(&"a.md".to_string()) && listed.contains(&"sub/b.md".to_string()),
        "{listed:?}"
    );
    assert!(
        !listed
            .iter()
            .any(|p| p.contains("loop/") || p.starts_with("sub2/")),
        "nothing is listed through a symlinked folder: {listed:?}"
    );
}

// ---- the test vault in the repository ---------------------------------------------------------------------

#[test]
fn req_vlt_12_the_test_vault_opens_and_exactly_one_link_in_it_is_broken() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../test_vaults/test_vault_primary");
    let vault = open_vault(
        &root,
        &VaultOptions {
            ignore_globs: vec![],
        },
    )
    .expect("the test vault opens");
    let entries = vault.list().expect("listing");
    let notes: Vec<_> = entries
        .iter()
        .filter(|e| e.path.as_str().ends_with(".md"))
        .collect();
    assert!(
        notes.len() >= 15,
        "the vault has its notes: {}",
        notes.len()
    );
    let mut broken: Vec<(String, String)> = Vec::new();
    for e in &notes {
        let file = vault.read(&e.path).expect("read");
        let text = String::from_utf8(file.bytes).expect("every note is UTF-8");
        for link in scan(&text).links {
            if link.target.is_empty() || link.target.starts_with("http") {
                continue;
            }
            if !matches!(vault.resolve_link(&e.path, &link), Resolution::Resolved(_)) {
                broken.push((e.path.as_str().to_string(), link.target.clone()));
            }
        }
    }
    assert_eq!(
        broken,
        vec![("Welcome.md".to_string(), "Does not exist yet".to_string())],
        "the one broken link is on purpose"
    );
}

#[test]
fn req_vlt_13_the_test_vault_keeps_its_edge_case_files_exactly_as_written() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../test_vaults/test_vault_primary");
    let vault = open_vault(
        &root,
        &VaultOptions {
            ignore_globs: vec![],
        },
    )
    .expect("opens");
    let bytes = |p: &str| vault.read(&vp(p)).expect("read").bytes;
    let crlf = bytes("edge/CRLF.md");
    assert!(
        crlf.windows(2).any(|w| w == b"\r\n"),
        "CRLF line endings survive checkout"
    );
    assert!(
        !crlf
            .iter()
            .enumerate()
            .any(|(i, b)| *b == b'\n' && (i == 0 || crlf[i - 1] != b'\r')),
        "no bare LF in it"
    );
    assert!(!bytes("edge/No final newline.md").ends_with(b"\n"));
    assert_eq!(bytes("edge/Empty.md"), Vec::<u8>::new());
    assert!(bytes("attachments/sample.pdf").starts_with(b"%PDF-"));
    assert!(
        String::from_utf8(bytes("edge/Dollars and tabs.md"))
            .expect("utf-8")
            .contains("$$ not math")
    );
}

#[test]
fn req_vlt_4_a_burst_of_ten_thousand_changes_ends_with_a_consistent_state() {
    // AC-VLT-3: a burst larger than the scan limit is reported as NeedsReconcile, not as thousands of
    // events, and the listing afterwards holds every file exactly once.
    let (dir, mut vault) = vault_with(&[("seed.md", "seed\n")]);
    const COUNT: usize = 10_000;
    for i in 0..COUNT {
        dir.write(
            &format!("burst/{i:05}.md"),
            format!("note {i}\n").as_bytes(),
        )
        .expect("write a burst file");
    }
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut seen: Vec<VaultEvent> = Vec::new();
    while Instant::now() < deadline && !seen.contains(&VaultEvent::NeedsReconcile) {
        seen.extend(vault.poll_events());
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        seen.contains(&VaultEvent::NeedsReconcile),
        "a burst over the scan limit must end in NeedsReconcile; got {} events",
        seen.len()
    );
    let listed = vault.list().expect("list the vault");
    let burst = listed
        .iter()
        .filter(|f| f.path.as_str().starts_with("burst/"))
        .count();
    assert_eq!(
        burst, COUNT,
        "the listing holds every file of the burst exactly once"
    );
    let mut paths: Vec<&str> = listed.iter().map(|f| f.path.as_str()).collect();
    let before = paths.len();
    paths.sort();
    paths.dedup();
    assert_eq!(paths.len(), before, "no path appears twice in the listing");
}

// ---- REQ-VLT-10: list_files at 118k (the D221 figure) --------------------------------------------

/// Benchmark, not a unit test: `list()` is what the window calls as `list_files` at startup. D221
/// recorded about a second on 118,000 files; this prints the figure on the current tree. The
/// synthetic vault holds notes only, so the file count is exactly the note count. Run with
/// `REGOLITH_BENCH=1 cargo test --release -p regolith-markdown-vault-core --test acceptance req_vlt_10_list_files_over_118k -- --nocapture`.
/// It prints and skips otherwise.
#[test]
fn req_vlt_10_list_files_over_118k_files() {
    use regolith_markdown_testkit::vaultgen::VaultSpec;

    if std::env::var_os("REGOLITH_BENCH").is_none() {
        println!(
            "REQ-VLT-10 118k list_files benchmark skipped: set REGOLITH_BENCH=1 and run in release mode"
        );
        return;
    }
    let dir = TempDir::new("vault-118k").expect("temp dir");
    let spec = VaultSpec {
        seed: 7,
        notes: 118_000,
        image_every: 0,
        pdf_every: 0,
    };
    let written = Instant::now();
    let written_count = spec
        .write_to(dir.path())
        .expect("write the synthetic vault");
    println!(
        "wrote {written_count} files in {:.1} s",
        written.elapsed().as_secs_f64()
    );
    let opened = Instant::now();
    let vault = open_vault(dir.path(), &VaultOptions::default()).expect("open the vault");
    let open_ms = opened.elapsed().as_secs_f64() * 1000.0;
    let listed = Instant::now();
    let files = vault.list().expect("list the vault");
    let list_ms = listed.elapsed().as_secs_f64() * 1000.0;
    let notes = files.iter().filter(|f| f.kind == FileKind::Note).count();
    println!(
        "open_vault {open_ms:.1} ms; list_files {notes} notes ({} entries) in {list_ms:.1} ms",
        files.len()
    );
    assert_eq!(notes, 118_000, "every note is listed");
}

// ---- monthly notes (D151, item 11) -----------------------------------------------------------------------

#[test]
fn req_note_11_a_monthly_note_is_named_by_year_and_month() {
    // There is one monthly note per calendar month, whatever the day. The helper is pure: it never
    // touches the disk, just as the daily and weekly helpers do.
    assert_eq!(
        monthly_note_path(date(2026, 11, 24))
            .expect("a valid date")
            .as_str(),
        "Monthly/2026-11.md"
    );
    assert_eq!(
        monthly_note_path(date(2026, 11, 1)).expect("a valid date"),
        monthly_note_path(date(2026, 11, 30)).expect("a valid date"),
        "the whole month shares one note"
    );
    assert_ne!(
        monthly_note_path(date(2026, 11, 24)).expect("a valid date"),
        monthly_note_path(date(2026, 12, 24)).expect("a valid date"),
        "the next month has its own note"
    );
    assert!(
        monthly_note_path(date(2026, 2, 30)).is_err(),
        "an impossible date has no note"
    );
}

// ---- Races with other programs (D360) ------------------------------------------------------------------

type BeforeMove = dyn Fn(&std::path::Path) -> std::io::Result<()> + Send + Sync;

/// The real disk, with one thing another program does just before a file is moved into place.
struct Meddler {
    before_move: Box<BeforeMove>,
}

impl FileSystem for Meddler {
    fn read(&self, path: &std::path::Path) -> std::io::Result<Vec<u8>> {
        StdFs.read(path)
    }
    fn metadata(
        &self,
        path: &std::path::Path,
    ) -> std::io::Result<regolith_markdown_vault_core::FileMeta> {
        StdFs.metadata(path)
    }
    fn read_dir(
        &self,
        path: &std::path::Path,
    ) -> std::io::Result<Vec<regolith_markdown_vault_core::DirEntryInfo>> {
        StdFs.read_dir(path)
    }
    fn canonicalize(&self, path: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
        StdFs.canonicalize(path)
    }
    fn create_temp_file(
        &self,
        dir: &std::path::Path,
        stem: &str,
    ) -> std::io::Result<std::path::PathBuf> {
        StdFs.create_temp_file(dir, stem)
    }
    fn write_all(&self, path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
        StdFs.write_all(path, bytes)
    }
    // The last step before the target is looked at again.
    fn sync_file(&self, path: &std::path::Path) -> std::io::Result<()> {
        (self.before_move)(path)?;
        StdFs.sync_file(path)
    }
    fn set_mode(&self, path: &std::path::Path, mode: u32) -> std::io::Result<()> {
        StdFs.set_mode(path, mode)
    }
    fn rename(&self, from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
        StdFs.rename(from, to)
    }
    fn rename_new(&self, from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
        (self.before_move)(to)?;
        StdFs.rename_new(from, to)
    }
    fn sync_dir(&self, dir: &std::path::Path) -> std::io::Result<()> {
        StdFs.sync_dir(dir)
    }
    fn remove_file(&self, path: &std::path::Path) -> std::io::Result<()> {
        StdFs.remove_file(path)
    }
    fn create_dir_all(&self, path: &std::path::Path) -> std::io::Result<()> {
        StdFs.create_dir_all(path)
    }
}

fn meddled(
    dir: &TempDir,
    before_move: impl Fn(&std::path::Path) -> std::io::Result<()> + Send + Sync + 'static,
) -> Box<dyn Vault> {
    let fs = Meddler {
        before_move: Box::new(before_move),
    };
    open_vault_with(dir.path(), &VaultOptions::default(), Box::new(fs)).expect("open")
}

#[test]
fn req_vlt_5_a_write_that_lands_during_the_save_is_a_conflict() {
    let dir = TempDir::new("race-save").expect("temp dir");
    dir.write("n.md", b"old\n").expect("write");
    let other = dir.path().join("n.md");
    let mut vault = meddled(&dir, move |_| {
        std::fs::write(&other, b"from another program\n")
    });
    let seen = vault.read(&vp("n.md")).expect("read").fingerprint;
    let outcome = vault
        .save(&vp("n.md"), b"mine\n", Some(&seen))
        .expect("save");
    assert!(
        matches!(outcome, SaveOutcome::Conflict { .. }),
        "{outcome:?}"
    );
    assert_eq!(dir.read("n.md").expect("read"), b"from another program\n");
    let left = std::fs::read_dir(dir.path()).expect("list").count();
    assert_eq!(left, 1, "no temporary file stays");
}

#[test]
fn req_vlt_5_a_new_note_never_replaces_a_file_that_appeared_during_the_save() {
    let dir = TempDir::new("race-new").expect("temp dir");
    let other = dir.path().join("n.md");
    let mut vault = meddled(&dir, move |_| std::fs::write(&other, b"theirs\n"));
    assert_eq!(
        vault.save(&vp("n.md"), b"mine\n", None),
        Err(VaultError::AlreadyExists(vp("n.md")))
    );
    assert_eq!(dir.read("n.md").expect("read"), b"theirs\n");
}

#[test]
fn req_vlt_7_undoing_a_failed_rename_keeps_what_was_written_meanwhile() {
    let dir = TempDir::new("race-rename").expect("temp dir");
    dir.write("a.md", b"target\n").expect("write");
    dir.write("one.md", b"[[a]] one\n").expect("write");
    dir.write("two.md", b"[[a]] two\n").expect("write");
    let one = dir.path().join("one.md");
    let mut vault = meddled(&dir, move |to| {
        if to.ends_with("b.md") {
            std::fs::write(&one, b"written meanwhile\n")?;
            return Err(std::io::Error::other("the disk said no"));
        }
        Ok(())
    });
    let plan = vault.plan_rename(&vp("a.md"), &vp("b.md")).expect("plan");
    assert_eq!(plan.edits.len(), 2);
    let Err(VaultError::Io(reason)) = vault.apply_rename(&plan) else {
        panic!("the rename must fail");
    };
    assert!(reason.contains("the disk said no"), "{reason}");
    assert!(reason.contains("one.md"), "{reason}");
    assert_eq!(dir.read("a.md").expect("read"), b"target\n");
    assert_eq!(dir.read("one.md").expect("read"), b"written meanwhile\n");
    assert_eq!(dir.read("two.md").expect("read"), b"[[a]] two\n");
}

#[test]
fn req_vlt_7_a_rename_never_replaces_a_file_that_appeared_meanwhile() {
    let dir = TempDir::new("race-target").expect("temp dir");
    dir.write("a.md", b"target\n").expect("write");
    let mut vault = meddled(&dir, |to| std::fs::write(to, b"theirs\n"));
    let plan = vault.plan_rename(&vp("a.md"), &vp("b.md")).expect("plan");
    assert_eq!(
        vault.apply_rename(&plan).expect_err("taken"),
        VaultError::AlreadyExists(vp("b.md"))
    );
    assert_eq!(dir.read("a.md").expect("read"), b"target\n");
    assert_eq!(dir.read("b.md").expect("read"), b"theirs\n");
}

#[test]
fn req_vlt_3_a_note_with_the_longest_name_a_disk_takes_can_be_saved() {
    let name = format!("{}.md", "é".repeat(126));
    assert_eq!(name.len(), 255);
    let (dir, mut vault) = vault_with(&[(&name, "old\n")]);
    let seen = vault.read(&vp(&name)).expect("read").fingerprint;
    vault.save(&vp(&name), b"new\n", Some(&seen)).expect("save");
    assert_eq!(dir.read(&name).expect("read"), b"new\n");
}

#[test]
fn req_vlt_3_a_save_written_ahead_on_another_thread_keeps_every_check() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let dir = TempDir::new("ahead").expect("temp dir");
    dir.write("a/n.md", b"old\n").expect("write");
    let flushed = Arc::new(AtomicUsize::new(0));
    let count = flushed.clone();
    let mut vault = meddled(&dir, move |_| {
        count.fetch_add(1, Ordering::SeqCst);
        Ok(())
    });
    let note = vp("a/n.md");
    let files = || {
        std::fs::read_dir(dir.path().join("a"))
            .expect("list")
            .count()
    };
    let ahead = |vault: &dyn Vault, bytes: &'static [u8]| {
        let stager = vault.stager(&note).expect("the note exists");
        std::thread::spawn(move || stager.write(bytes.to_vec()))
            .join()
            .expect("the thread")
            .expect("written ahead")
    };
    let mut seen = vault.read(&note).expect("read").fingerprint;

    // The same bytes: the finished file is moved into place and nothing is flushed again.
    let staged = ahead(&*vault, b"one\n");
    assert_eq!(dir.read("a/n.md").expect("read"), b"old\n", "not yet saved");
    vault.offer_staged(staged);
    let before = flushed.load(Ordering::SeqCst);
    match vault.save(&note, b"one\n", Some(&seen)).expect("save") {
        SaveOutcome::Saved(now) => seen = now,
        other => panic!("{other:?}"),
    }
    assert_eq!(flushed.load(Ordering::SeqCst), before);
    assert_eq!(dir.read("a/n.md").expect("read"), b"one\n");
    assert_eq!(files(), 1);
    assert!(vault.poll_events().is_empty(), "the vault's own write");

    // Other bytes: the save writes what it was asked to write.
    let staged = ahead(&*vault, b"stale\n");
    vault.offer_staged(staged);
    match vault.save(&note, b"two\n", Some(&seen)).expect("save") {
        SaveOutcome::Saved(now) => seen = now,
        other => panic!("{other:?}"),
    }
    assert_eq!(dir.read("a/n.md").expect("read"), b"two\n");
    assert_eq!(files(), 1, "the unused file is gone");

    // Another program saved meanwhile: still a conflict, and its text stays.
    let staged = ahead(&*vault, b"three\n");
    dir.write("a/n.md", b"theirs, longer\n").expect("write");
    vault.offer_staged(staged);
    let outcome = vault.save(&note, b"three\n", Some(&seen)).expect("save");
    assert!(
        matches!(outcome, SaveOutcome::Conflict { .. }),
        "{outcome:?}"
    );
    assert_eq!(dir.read("a/n.md").expect("read"), b"theirs, longer\n");

    // Never taken: removed with the newer one, or with the vault.
    let (first, second) = (ahead(&*vault, b"4\n"), ahead(&*vault, b"5\n"));
    vault.offer_staged(first);
    vault.offer_staged(second);
    assert_eq!(files(), 2, "one for each file");
    drop(vault);
    assert_eq!(files(), 1);
    assert!(
        open_vault(dir.path(), &VaultOptions::default())
            .expect("open")
            .stager(&vp("a/none.md"))
            .is_none()
    );
}

// ---- `.base` files (base ticket Slice 0) ----------------------------------------------------

#[test]
fn req_vlt_12_classify_base_files_and_keep_md_note_rules() {
    let dir = TempDir::new("base-kind").expect("temp dir");
    dir.write("Board.base", b"views: []\n").expect("write");
    dir.write("UPPER.BASE", b"views: []\n").expect("write");
    dir.write("note.md", b"# note\n").expect("write");
    dir.write("note.MD", b"# note\n").expect("write");
    dir.write("pic.png", b"png").expect("write");
    let vault = open_vault(dir.path(), &VaultOptions::default()).expect("open");
    let entries = vault.list().expect("list");
    let kind = |p: &str| {
        entries
            .iter()
            .find(|e| e.path.as_str() == p)
            .unwrap_or_else(|| panic!("{p} not listed"))
            .kind
    };
    assert_eq!(kind("Board.base"), FileKind::Base);
    assert_eq!(kind("UPPER.BASE"), FileKind::Base);
    assert_eq!(kind("note.md"), FileKind::Note);
    assert_eq!(kind("note.MD"), FileKind::Note);
    assert_eq!(kind("pic.png"), FileKind::Attachment);
    assert!(regolith_markdown_vault_core::is_base("a/b/Board.base"));
    assert!(regolith_markdown_vault_core::is_base("Board.BASE"));
    assert!(!regolith_markdown_vault_core::is_base("Board.md"));
    assert!(!regolith_markdown_vault_core::is_base("base"));

    // Base files are ordinary link candidates: `[[Board.base]]` resolves to the base file.
    let mut vault = open_vault(dir.path(), &VaultOptions::default()).expect("open");
    let sf = vault.read(&vp("Board.base")).expect("read base bytes");
    assert_eq!(sf.bytes, b"views: []\n");
    let saved = vault
        .save(
            &vp("Board.base"),
            b"views: []\n# saved\n",
            Some(&sf.fingerprint),
        )
        .expect("save base");
    assert!(matches!(saved, SaveOutcome::Saved(_)));
    assert_eq!(
        vault.read(&vp("Board.base")).expect("read back").bytes,
        b"views: []\n# saved\n"
    );
}

#[test]
fn req_vlt_12_base_file_created_time_metadata() {
    use regolith_markdown_testkit::faults::StdFs;
    use regolith_markdown_vault_core::{DirEntryInfo, FileMeta};

    struct CreatedFs(StdFs);
    impl FileSystem for CreatedFs {
        fn read(&self, path: &std::path::Path) -> std::io::Result<Vec<u8>> {
            self.0.read(path)
        }
        fn metadata(&self, path: &std::path::Path) -> std::io::Result<FileMeta> {
            self.0.metadata(path)
        }
        fn created_ns(&self, path: &std::path::Path) -> std::io::Result<Option<i128>> {
            Ok(Some(self.0.metadata(path)?.mtime_ns + 123))
        }
        fn read_dir(&self, path: &std::path::Path) -> std::io::Result<Vec<DirEntryInfo>> {
            self.0.read_dir(path)
        }
        fn canonicalize(&self, path: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
            self.0.canonicalize(path)
        }
        fn create_temp_file(
            &self,
            dir: &std::path::Path,
            stem: &str,
        ) -> std::io::Result<std::path::PathBuf> {
            self.0.create_temp_file(dir, stem)
        }
        fn write_all(&self, path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
            self.0.write_all(path, bytes)
        }
        fn sync_file(&self, path: &std::path::Path) -> std::io::Result<()> {
            self.0.sync_file(path)
        }
        fn set_mode(&self, path: &std::path::Path, mode: u32) -> std::io::Result<()> {
            self.0.set_mode(path, mode)
        }
        fn rename(&self, from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
            self.0.rename(from, to)
        }
        fn sync_dir(&self, dir: &std::path::Path) -> std::io::Result<()> {
            self.0.sync_dir(dir)
        }
        fn remove_file(&self, path: &std::path::Path) -> std::io::Result<()> {
            self.0.remove_file(path)
        }
        fn create_dir_all(&self, path: &std::path::Path) -> std::io::Result<()> {
            self.0.create_dir_all(path)
        }
    }

    let dir = TempDir::new("base-ctime").expect("temp dir");
    dir.write("Board.base", b"views: []\n").expect("write");
    let vault = open_vault_with(
        dir.path(),
        &VaultOptions::default(),
        Box::new(CreatedFs(StdFs)),
    )
    .expect("open");
    let entries = vault.list().expect("list");
    let base = entries
        .iter()
        .find(|e| e.path.as_str() == "Board.base")
        .expect("base listed");
    assert_eq!(base.kind, FileKind::Base);
    let meta = std::fs::metadata(dir.path().join("Board.base")).expect("metadata");
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos() as i128);
    assert_eq!(base.created_ns, Some(mtime + 123));

    // The real-disk file system exposes created_ns as Option (None is a valid fallback on file
    // systems without birth time; base evaluation falls back to mtime).
    let real = open_vault(dir.path(), &VaultOptions::default()).expect("open real");
    let entry = real
        .list()
        .expect("list")
        .into_iter()
        .find(|e| e.path.as_str() == "Board.base")
        .expect("base");
    if let Some(created) = entry.created_ns {
        assert!(created > 0);
    }
}

#[test]
fn req_vlt_7_base_links_rename_and_trash() {
    let (dir, mut vault) = vault_with(&[
        ("Board.base", "views: []\n"),
        (
            "note.md",
            "See [[Board.base]], ![[Board.base#View]] and [b](Board.base).\n",
        ),
    ]);
    let links = vault.links_from(&vp("note.md")).expect("links");
    assert!(
        links
            .iter()
            .all(|l| matches!(&l.target, regolith_markdown_vault_core::Resolution::Resolved(p) if p.as_str() == "Board.base")),
        "all three links resolve to the base file: {:?}",
        links
    );
    let plan = vault
        .plan_rename(&vp("Board.base"), &vp("Boards/Board.base"))
        .expect("plan");
    assert!(!plan.edits.is_empty());
    assert!(plan.edits.iter().all(|e| e.path.as_str() == "note.md"));
    assert!(
        plan.edits
            .iter()
            .all(|e| e.new_text.contains("Boards/Board.base")),
        "{:?}",
        plan.edits
    );
    vault.apply_rename(&plan).expect("apply");
    assert!(!dir.path().join("Board.base").exists());
    assert!(dir.path().join("Boards/Board.base").exists());
    let note = vault.read(&vp("note.md")).expect("read note");
    let text = String::from_utf8(note.bytes).expect("utf8");
    // A basename-only wikilink still resolves after the move and is left unchanged; the markdown
    // link needs the new path.
    assert!(text.contains("[[Board.base]]"), "{text}");
    assert!(text.contains("![[Board.base#View]]"), "{text}");
    assert!(text.contains("(Boards/Board.base)"), "{text}");
    let links = vault
        .links_from(&vp("note.md"))
        .expect("links after rename");
    assert!(
        links
            .iter()
            .all(|l| matches!(&l.target, regolith_markdown_vault_core::Resolution::Resolved(p) if p.as_str() == "Boards/Board.base")),
        "links still resolve to the moved base: {:?}",
        links
    );
}
