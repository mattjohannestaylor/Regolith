# vcs contract

Requirements: REQ-GIT-1 to 12, INV-GIT-1, D6, D23, D43. Code: `crates/vcs/src/contract.rs`.
Tests: `crates/vcs/tests/acceptance.rs`, which build real repositories with the real `git` binary in
temporary directories.

## What it is

The history layer: hidden **snapshots** (a linear chain on `refs/regolith/autosave/<device>`),
user-visible **checkpoints** (real commits on the current branch), per-note history, restore, and sync.
The rule above all: **a snapshot never touches the index, HEAD, the current branch or the working
tree** (INV-GIT-1), so a user who ignores Regolith's history sees their repository exactly as git left
it. D6 splits the work: libgit2 for local reads, status, diff, log and snapshots; the real `git`
binary for fetch, push and merge, so authentication is git's (REQ-GIT-9). The `Vcs` trait hides the
split, so gix can replace libgit2 later without touching a caller.

## Decisions `[A]`

- **Unchanged content creates no snapshot commit**; the result says `created: false`.
- **Checkpoints** carry a `Regolith-Snapshot:` trailer naming the snapshot they were made from.
- **Large files**: a warning at 10 MB (`RepoWarning::LargeFile`).
- **Triggers**: `SnapshotTrigger` is `Idle`, `FocusLost`, `LastWindowClosed`, `AppClose` or
  `BeforeBulk(name)`; sync takes a snapshot first with `BeforeBulk("sync")` (REQ-GIT-7). `workspace` uses `BeforeBulk("rename")` and
  `BeforeBulk("restore")`.
- **Thinning** (REQ-GIT-3) buckets by UTC time. Thinning **may rewrite snapshot commit ids**, so tests
  identify snapshots by time and content, never by id.
- **Restore** returns bytes; the caller applies them as an ordinary undoable edit (REQ-GIT-6).

## What the tests exercise

Snapshots leave HEAD, index and working tree unchanged; the chain is linear; thinning keeps the
intended ones; checkpoints and trailers; per-note history and `file_at`; restore; conflicts and sync
against a local bare remote; warnings; git's standard error is kept for the log panel (REQ-GIT-9) and authentication stays git's own.

## Not covered

Remote-host authentication flows (git's own) and the large-repository performance budget (7.5).
