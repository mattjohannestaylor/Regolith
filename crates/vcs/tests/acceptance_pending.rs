//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.
//! `scripts/check_traceability.py` keeps `docs/contributor/traceability.md` in step.

use regolith_markdown_testkit::acceptance::pending;

#[test]
fn req_git_1_pending() {
    pending(
        "REQ-GIT-1",
        r##"Detect an existing repo at or above the vault root. Offer init, clone or "no git". Add the app's untracked paths to `.git/info/exclude`. Warn about `core.autocrlf` rewriting notes, LFS and very large files; never change the user's git config silently.  ACCEPTANCE: AC-GIT-1 (INV-GIT-1): `git status`, index, HEAD and branch are byte-identical before and after a snapshot. AC-GIT-2: scenario tests on temp repos, including a bare-repo remote on disk, for push, pull, divergence and conflict. AC-GIT-3: sync with the `git` binary absent degrades correctly. AC-GIT-4: thinning never drops a referenced snapshot. AC-GIT-5: snapshot time for 10,000 files with one changed is within budget."##,
    );
}

#[test]
fn req_git_2_pending() {
    pending(
        "REQ-GIT-2",
        r##"**Autosave snapshots** go to a hidden ref (for example `refs/regolith/autosave/<device>`) as a linear chain of commits. Triggers: idle for 20 seconds (configurable), the vault losing focus (no window of that vault focused, REQ-WIN-9), the last window of the vault closing, app close, and before any bulk operation (rename with links, batch image conversion, restore).  ACCEPTANCE: AC-GIT-1 (INV-GIT-1): `git status`, index, HEAD and branch are byte-identical before and after a snapshot. AC-GIT-2: scenario tests on temp repos, including a bare-repo remote on disk, for push, pull, divergence and conflict. AC-GIT-3: sync with the `git` binary absent degrades correctly. AC-GIT-4: thinning never drops a referenced snapshot. AC-GIT-5: snapshot time for 10,000 files with one changed is within budget."##,
    );
}

#[test]
fn req_git_3_pending() {
    pending(
        "REQ-GIT-3",
        r##"A snapshot contains the working-tree state honoring ignore rules (tracked plus untracked-not-ignored). It MUST NOT touch the index, HEAD, the current branch or the working tree (INV-GIT-1). `[V]` Built from a detached in-memory index, which leaves the real `.git/index` byte-identical (spike, 10,000 files). **Incremental by default:** seed the in-memory index from the previous snapshot's tree and apply only the paths the file watcher reported, checking `is_path_ignored` for each and removing deleted paths. `[V]` This took 21 ms and produced a tree identical to a full scan. A full rescan costs about 2 seconds at 10,000 files `[V]`, so it runs only at startup, after a watcher overflow, and after external changes touching many files, never on the idle-autosave path.  ACCEPTANCE: AC-GIT-1 (INV-GIT-1): `git status`, index, HEAD and branch are byte-identical before and after a snapshot. AC-GIT-2: scenario tests on temp repos, including a bare-repo remote on disk, for push, pull, divergence and conflict. AC-GIT-3: sync with the `git` binary absent degrades correctly. AC-GIT-4: thinning never drops a referenced snapshot. AC-GIT-5: snapshot time for 10,000 files with one changed is within budget."##,
    );
}

#[test]
fn req_git_4_pending() {
    pending(
        "REQ-GIT-4",
        r##"Retention thinning: keep every snapshot for 7 days, then one per hour for 30 days, then one per day, never dropping snapshots referenced by a checkpoint. Unchanged files cost nothing because blobs deduplicate.  ACCEPTANCE: AC-GIT-1 (INV-GIT-1): `git status`, index, HEAD and branch are byte-identical before and after a snapshot. AC-GIT-2: scenario tests on temp repos, including a bare-repo remote on disk, for push, pull, divergence and conflict. AC-GIT-3: sync with the `git` binary absent degrades correctly. AC-GIT-4: thinning never drops a referenced snapshot. AC-GIT-5: snapshot time for 10,000 files with one changed is within budget."##,
    );
}

#[test]
fn req_git_5_pending() {
    pending(
        "REQ-GIT-5",
        r##"**Checkpoints** are real commits on the current branch, with a generated message (changed files summary) the user can edit. Cadence: manual by default, with optional daily and on-close checkpoints `[D23]`.  ACCEPTANCE: AC-GIT-1 (INV-GIT-1): `git status`, index, HEAD and branch are byte-identical before and after a snapshot. AC-GIT-2: scenario tests on temp repos, including a bare-repo remote on disk, for push, pull, divergence and conflict. AC-GIT-3: sync with the `git` binary absent degrades correctly. AC-GIT-4: thinning never drops a referenced snapshot. AC-GIT-5: snapshot time for 10,000 files with one changed is within budget."##,
    );
}

#[test]
fn req_git_6_pending() {
    pending(
        "REQ-GIT-6",
        r##"Per-note history merges real commits and snapshots, labeled. A diff viewer renders the markdown diff at word level using the editor's own rendering. Restore takes a snapshot first, then writes the chosen version as an ordinary undoable edit.  ACCEPTANCE: AC-GIT-1 (INV-GIT-1): `git status`, index, HEAD and branch are byte-identical before and after a snapshot. AC-GIT-2: scenario tests on temp repos, including a bare-repo remote on disk, for push, pull, divergence and conflict. AC-GIT-3: sync with the `git` binary absent degrades correctly. AC-GIT-4: thinning never drops a referenced snapshot. AC-GIT-5: snapshot time for 10,000 files with one changed is within budget."##,
    );
}

#[test]
fn req_git_7_pending() {
    pending(
        "REQ-GIT-7",
        r##"Sync runs: snapshot, fetch, fast-forward or merge or rebase per setting, push. It never force-pushes and never auto-resolves a conflict silently.  ACCEPTANCE: AC-GIT-1 (INV-GIT-1): `git status`, index, HEAD and branch are byte-identical before and after a snapshot. AC-GIT-2: scenario tests on temp repos, including a bare-repo remote on disk, for push, pull, divergence and conflict. AC-GIT-3: sync with the `git` binary absent degrades correctly. AC-GIT-4: thinning never drops a referenced snapshot. AC-GIT-5: snapshot time for 10,000 files with one changed is within budget."##,
    );
}

#[test]
fn req_git_8_pending() {
    pending(
        "REQ-GIT-8",
        r##"Conflicts open a per-file three-way resolver (base, ours, theirs; take ours, theirs, both, or edit). Conflict markers are never left in a note unless the user chooses to resolve manually, and then the editor shows conflict regions as dedicated blocks.  ACCEPTANCE: AC-GIT-1 (INV-GIT-1): `git status`, index, HEAD and branch are byte-identical before and after a snapshot. AC-GIT-2: scenario tests on temp repos, including a bare-repo remote on disk, for push, pull, divergence and conflict. AC-GIT-3: sync with the `git` binary absent degrades correctly. AC-GIT-4: thinning never drops a referenced snapshot. AC-GIT-5: snapshot time for 10,000 files with one changed is within budget."##,
    );
}

#[test]
fn req_git_9_pending() {
    pending(
        "REQ-GIT-9",
        r##"Authentication is delegated entirely to git (SSH agent, credential helpers, signing). The app stores no credentials. Git's stderr is visible in a log panel.  ACCEPTANCE: AC-GIT-1 (INV-GIT-1): `git status`, index, HEAD and branch are byte-identical before and after a snapshot. AC-GIT-2: scenario tests on temp repos, including a bare-repo remote on disk, for push, pull, divergence and conflict. AC-GIT-3: sync with the `git` binary absent degrades correctly. AC-GIT-4: thinning never drops a referenced snapshot. AC-GIT-5: snapshot time for 10,000 files with one changed is within budget."##,
    );
}

#[test]
fn req_git_10_pending() {
    pending(
        "REQ-GIT-10",
        r##"Library split (D6): libgit2 through the `git2` crate for local reads, status, log, diff and snapshots; the real `git` binary for fetch, push and merge. `[V]` gix 0.89 also passes the snapshot invariant and is a possible later swap behind the `vcs` trait. `[V]` libgit2 is GPL-2.0 with a linking exception that allows linking into other programs; list it in the third-party notices. `[U]` Push support in gitoxide is not confirmed. If `git` is missing, local features still work and sync explains what is needed.  ACCEPTANCE: AC-GIT-1 (INV-GIT-1): `git status`, index, HEAD and branch are byte-identical before and after a snapshot. AC-GIT-2: scenario tests on temp repos, including a bare-repo remote on disk, for push, pull, divergence and conflict. AC-GIT-3: sync with the `git` binary absent degrades correctly. AC-GIT-4: thinning never drops a referenced snapshot. AC-GIT-5: snapshot time for 10,000 files with one changed is within budget."##,
    );
}

#[test]
fn req_git_12_pending() {
    pending(
        "REQ-GIT-12",
        r##"Snapshots are local by default. Pushing them to a private ref for cross-device history is optional `[D23]`. `[V]` The hidden ref is visible to `git log --all` and is pushed by `git push --mirror`; plain `git push` and `git push --all` do not push it, and `git gc` keeps it. The first-run help says so (D43).  ACCEPTANCE: AC-GIT-1 (INV-GIT-1): `git status`, index, HEAD and branch are byte-identical before and after a snapshot. AC-GIT-2: scenario tests on temp repos, including a bare-repo remote on disk, for push, pull, divergence and conflict. AC-GIT-3: sync with the `git` binary absent degrades correctly. AC-GIT-4: thinning never drops a referenced snapshot. AC-GIT-5: snapshot time for 10,000 files with one changed is within budget."##,
    );
}
