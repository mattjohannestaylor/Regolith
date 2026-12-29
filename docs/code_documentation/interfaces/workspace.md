# workspace contract

Requirements: REQ-WIN-1 to 10, REQ-OFF-1, REQ-DAILY-3, REQ-TPL-1 and 3, and the session-level parts of
REQ-VLT-5 (three-way merge for a dirty buffer) and REQ-VLT-7 (snapshot before a bulk rename). Invariants:
INV-NOWRITE. Code: `crates/workspace/src/contract.rs`. Tests: `crates/workspace/tests/acceptance.rs`.
Decisions: D49, D184, D185, D186.

## What it is

The headless middle layer between the cores and the windows. One process holds any number of vaults
(`Workspace`); each open vault has one `Session` that owns everything with a cost: vault model,
watcher, index, git service, documents. A window is only a presentation of a session (REQ-WIN-1). A
**document** is per file per session and is shared by every view; **caret and scroll are per view**
(REQ-WIN-2). Events are one stream per session; each window keeps a cursor, so every window sees the
same events in the same order, and a rename is one `BulkApplied` event (REQ-WIN-8).

A `.base` file is stored like any other vault text file through the session document protocol: `open_document`, editing, undo and redo, save, recovery and merge work on its YAML source without the session parsing it as Markdown or as a Base. The vault lists it with `FileKind::Base` and the index exposes it through the all-file view, not `notes()`. `IndexSource` file rows carry optional `created_ns` from `Metadata::created()` where the platform reports it, and `FsSource` leaves it `None` when birth time is unavailable.

Nothing here opens a window. `app-ui` attaches real windows to the handles. Time is a `Clock` trait
so midnight rollover is testable. Single-instance handoff (REQ-WIN-4, D184) uses a private Unix-domain
socket in the runtime directory, never in a vault and never a TCP/IP socket. Linux and Windows both use
AF_UNIX (the stable MIT-licensed `uds_windows` crate on Windows); explicit Git `fetch`/`push` is the
only remote-network feature. The request keeps its three-line format and the receiver answers `ok\n`
only after queueing it, or `reject\n` for a bad token/request. A missing or malformed acknowledgement
is never reported as forwarded. Each connect/write/ack attempt has one five-second budget, and each
`poll_requests` call has one overall 300 ms budget. Malformed/unreadable locks and live sockets without
a readable lock fail closed; stale valid locks still recover. Unix vault paths travel as raw `OsStr`
bytes. Acquisition and cleanup share an inter-process file lock. On Linux, a runtime directory whose
real socket path exceeds the 107-byte AF_UNIX limit is reached through the short
`/proc/self/fd/<dirfd>/<endpoint>.sock` alias to the same directory, so the socket still lives inside
the data folder while the portable install path can be arbitrarily long; on other platforms an
overlong socket path is refused before binding, and an overlong system runtime path falls back to the
shorter private per-user directory. The MIT OR Apache-2.0 `socket2` crate is used only for bounded
`Domain::UNIX` client connects. On Windows the final directory is created with an explicit inheritable Owner Rights
DACL. Existing directories are refused unless their owner matches the process token owner; the
replacement protected DACL is read back and compared before any lock, token or socket is written
(D186). The narrow FFI lives in `platform`, so `workspace` retains `forbid(unsafe_code)`.

Every workspace open, window switch, launch/recent restore and recent-list canonicalization validates
the root before filesystem access. Network/device/mapped/reparse roots are refused; selecting a folder
is not a network exception (D184).

## Decisions `[A]`

- **One endpoint per user**, carrying the vault's canonical path in the request, not one endpoint per
  vault: one process serves every vault, so a per-vault endpoint could not find it.
- **A launch for an open vault focuses its most recently focused window**; `new_window` opens another.
- **A rename that would edit a note with unsaved changes is refused** (`DirtyDocuments`), doing nothing.
- **Saving a dirty buffer when the file changed on disk**: three-way merge by lines with the last saved
  text as base; a clean merge is applied as one undoable step (`Origin::ExternalMerge`) and saved;
  overlapping or adjacent edits are a conflict. The conflict view offers Reload, Overwrite, Save copy.
- **The first edit of a new daily note creates the file**; opening it writes nothing (D35).
  **The title of a daily note is its file name** for `{{title}}`. "New note from template" writes at
  once and refuses to overwrite.
- **Template folder** defaults to `.regolith/templates`; a folder at or below `.obsidian` is refused.
- **Focus**: a blur save fires only after every window of the vault has been unfocused for 500 ms.
- **Version history (D268)**: `SessionOptions.history` carries `enabled`, `repository`
  (`RepositoryChoice::Create` or `None`, the global `history.repository` setting), `versions`, `saves`,
  `sync_saves` (default `true`), `save_throttle_ms` (default 30 s) and `version_idle_ms` (default 10 min). `RepositoryChoice::None`
  is the explicit "don't use git" answer: detection is skipped, `enable_history` refuses to create a
  repository, and `set_history_options` detaches an open one without deleting it. `run_due_snapshots` takes
  an automatic save when one is due and the throttle allows it; `run_due_versions` makes a version
  after `version_idle_ms` without an edit, with the timer reset by every edit (`change_serial`).
  `pin_version`, `history_state` (`On`, `Off`, `NeedsAsk`, `Declined`), `enable_history`,
  `decline_history`, `set_history_options` and `run_history_maintenance` complete the surface. The
  per-vault answer lives in `.regolith/history.toml` (`asked`, `declined`, `last_thinned_secs`), never
  in `state.toml`; the timers and maintenance do nothing while the service is off.
- **A save can take a version with it (D284)**: `sync_history(manual)` returns `Ok(None)` when
  `sync_saves`, `versions` or git are off. A manual call (a person pressing Save or choosing the menu
  row) commits at once; an automatic call (the autosave timer) is coalesced by `save_throttle_ms`,
  measured from the last successful sync this session. The commit is
  `make_version(VersionTrigger::Save)`, unlabelled, and the throttle only advances when a commit was
  actually made, so an unchanged tree does not push the next one out. Turning `sync_saves` off leaves
  saving to the file and git to its own schedule; pushing is neither path's job.
- **Layout** is `.regolith/state.toml`, written only by `save_layout`; the recent-vault list lives in
  the application state directory (`WorkspaceOptions.state_dir`, `<Data>/State` on disk). Derived
  vault caches and temporary VCS index files live in `WorkspaceOptions.cache_dir` (`<Data>/Cache`),
  never in a vault (owner, 2026-12-24). A vault root under `transient_vaults_dir` (temporary
  test-vault copies) is never recorded in the recent list. Unknown keys in `state.toml` are ignored.
- **Contract change D49**: `editor-core` re-exports the buffer types and `Editor` gains `to_bytes`,
  `is_dirty`, `mark_saved`, `reload`; `vault-core::Vault::save` creates missing parent folders `[A]`.
- **Session-owned VCS access** (D185, D186): callers use `has_vcs`, `snapshots`, `note_history`,
  `file_at` and `ensure_excluded`; the raw `dyn Vcs` service is no longer exposed by `Session`.
  Without Git these reads return empty/`None` and exclusion returns `false`. Every failure goes through
  `SessionImpl::vcs_error`: an `OfflinePolicyRefusal` disables the service, emits one `VcsRefused`,
  and returns the typed error; ordinary Git errors stay typed without disabling Git. Editing, undo,
  saving, layout and recovery remain available. This covers due snapshots, release, image batches,
  rename, restore, history/preview and local state exclusion. The history pane shows failed reads as
  errors rather than presenting them as an empty history or a successful empty preview.

## What the tests exercise

Session sharing and release; launch handling; one document, per-view caret, one event stream;
close rules and recovery; moving tabs between windows; layout round trip; recent vaults; vault
isolation; rename as one operation with snapshot, preview and refusal; restore; focus triggers;
merge and conflict resolution; `merge3` as a table; daily notes (no write until typing, same note
twice, midnight); templates.

## Not covered

Memory budgets with 1, 2 and 5 windows (a benchmark; live-object counts are tested), real windows,
and real IPC on Windows.
