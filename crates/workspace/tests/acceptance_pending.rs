//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.
//! `scripts/check_traceability.py` keeps `docs/contributor/traceability.md` in step.

use regolith_markdown_testkit::acceptance::pending;

#[test]
fn req_daily_1_opening_todays_note_writes_nothing_until_the_user_types() {
    pending(
        "REQ-DAILY-1",
        r##"AC-DAILY-1: hash the vault tree before and after "Open today's note" followed by closing the tab without typing; identical (REQ-DAILY-3, D35: creation is lazy). Includes midnight rollover while the app stays open."##,
    );
}

#[test]
fn req_daily_3_pending() {
    pending(
        "REQ-DAILY-3",
        r##"Creation is lazy (D35). A new daily note exists first as an unsaved buffer pre-filled from the template. The file is written on the first user edit or an explicit save, not merely because template text was inserted. Closing an untouched new daily note writes nothing. Opening a vault never creates a daily note (INV-NOWRITE). An optional "open today's note on startup" setting only opens the buffer.  ACCEPTANCE: Golden expansion over a template fixture (every variable, format tokens, bracketed literals, unknown variables, frontmatter merge). Date edge cases: DST changes, leap day, year boundary, midnight rollover while the app stays open, formats containing slashes, characters invalid in paths. AC-DAILY-1: hash the vault tree before and after "Open today's note" followed by closing the untouched buffer; identical. Invoking the command twice opens the same note. Previous and next work across gaps in the dates."##,
    );
}

#[test]
fn req_tpl_1_pending() {
    pending(
        "REQ-TPL-1",
        r##"The template folder is a setting. Default: `.regolith/templates/` (tracked). It may point at any vault folder (for example `Templates/`) so existing vaults work. `.obsidian/` is never read (4.4). Templates are plain markdown files.  ACCEPTANCE: Golden expansion over a template fixture (every variable, format tokens, bracketed literals, unknown variables, frontmatter merge). Date edge cases: DST changes, leap day, year boundary, midnight rollover while the app stays open, formats containing slashes, characters invalid in paths. AC-DAILY-1: hash the vault tree before and after "Open today's note" followed by closing the untouched buffer; identical. Invoking the command twice opens the same note. Previous and next work across gaps in the dates."##,
    );
}

#[test]
fn req_tpl_3_pending() {
    pending(
        "REQ-TPL-3",
        r##"Commands: "Insert template" (at the caret, one undoable transaction), "New note from template" (also in the file tree context menu), and the daily-note path above. Variables are expanded once at insertion and the result is ordinary text.  ACCEPTANCE: Golden expansion over a template fixture (every variable, format tokens, bracketed literals, unknown variables, frontmatter merge). Date edge cases: DST changes, leap day, year boundary, midnight rollover while the app stays open, formats containing slashes, characters invalid in paths. AC-DAILY-1: hash the vault tree before and after "Open today's note" followed by closing the untouched buffer; identical. Invoking the command twice opens the same note. Previous and next work across gaps in the dates."##,
    );
}

#[test]
fn req_vlt_5_a_dirty_buffer_with_an_external_change_is_three_way_merged() {
    pending(
        "REQ-VLT-5",
        r##"Before saving, compare the disk fingerprint to the last known. Clean buffer: reload silently. Dirty buffer: attempt a three-way merge using the last-saved text as base; on conflict show a resolver (reload, overwrite, save copy, side-by-side diff). Needs the document model of 4.5."##,
    );
}

#[test]
fn req_vlt_7_a_rename_takes_a_snapshot_first_and_applies_as_one_operation() {
    pending(
        "REQ-VLT-7",
        r##"Rename and move update links vault-wide ... Show a preview, apply as one operation, and take a snapshot first (6.4). Needs the session-level operation of REQ-WIN-8; vault-core cannot take the snapshot because vcs depends on it."##,
    );
}

#[test]
fn req_win_1_pending() {
    pending(
        "REQ-WIN-1",
        r##"A **vault session** exists per open vault and owns: the vault model, watcher, index, git service, extraction queue and the document models. Every window on that vault is a view onto the session. The session is created when the first window opens and released, with its memory, when the last window closes.  ACCEPTANCE: AC-WIN-1: a headless model test attaches N views to one document; edits, undo and dirty state agree at every step. AC-WIN-2: a second launch for an already open vault produces no second watcher or index and focuses or opens a window. AC-WIN-3: memory with 1, 2 and 5 windows on one vault stays within budget, and closing the last window returns the session's memory. AC-WIN-4: git snapshot triggers over scripted focus changes between three windows of one vault produce no snapshot until all lose focus. AC-WIN-5: layout round trip restores windows, panes and tabs. AC-WIN-6: a rename with link updates seen from two windows shows one consistent result. Manual: mixed-scale monitors, window restore, closing windows in every order."##,
    );
}

#[test]
fn req_win_2_pending() {
    pending(
        "REQ-WIN-2",
        r##"A document model is per file per session (4.5), shared by every tab, pane and window that shows the file. Caret and scroll are per view; the buffer, undo history and dirty state are per document. An edit in one window appears in the others at the same buffer version, with no file round trip.  ACCEPTANCE: AC-WIN-1: a headless model test attaches N views to one document; edits, undo and dirty state agree at every step. AC-WIN-2: a second launch for an already open vault produces no second watcher or index and focuses or opens a window. AC-WIN-3: memory with 1, 2 and 5 windows on one vault stays within budget, and closing the last window returns the session's memory. AC-WIN-4: git snapshot triggers over scripted focus changes between three windows of one vault produce no snapshot until all lose focus. AC-WIN-5: layout round trip restores windows, panes and tabs. AC-WIN-6: a rename with link updates seen from two windows shows one consistent result. Manual: mixed-scale monitors, window restore, closing windows in every order."##,
    );
}

#[test]
fn req_win_3_pending() {
    pending(
        "REQ-WIN-3",
        r##"Closing a window with a dirty document that is also open elsewhere does not prompt. Closing the last view of a dirty document follows the normal unsaved-changes flow. Recovery snapshots (REQ-VLT-6) are per document and unaffected by which window is closed.  ACCEPTANCE: AC-WIN-1: a headless model test attaches N views to one document; edits, undo and dirty state agree at every step. AC-WIN-2: a second launch for an already open vault produces no second watcher or index and focuses or opens a window. AC-WIN-3: memory with 1, 2 and 5 windows on one vault stays within budget, and closing the last window returns the session's memory. AC-WIN-4: git snapshot triggers over scripted focus changes between three windows of one vault produce no snapshot until all lose focus. AC-WIN-5: layout round trip restores windows, panes and tabs. AC-WIN-6: a rename with link updates seen from two windows shows one consistent result. Manual: mixed-scale monitors, window restore, closing windows in every order."##,
    );
}

#[test]
fn req_win_4_pending() {
    pending(
        "REQ-WIN-4",
        r##"Single instance per user. Launching the app again, or opening a vault that is already open, hands the request to the running process and opens a new window or focuses an existing one. The handoff uses an OS local-IPC endpoint keyed by the vault's canonical path, so no lock file is written into the vault (REQ-VLT-1, INV-NOWRITE) `[U]`.  ACCEPTANCE: AC-WIN-1: a headless model test attaches N views to one document; edits, undo and dirty state agree at every step. AC-WIN-2: a second launch for an already open vault produces no second watcher or index and focuses or opens a window. AC-WIN-3: memory with 1, 2 and 5 windows on one vault stays within budget, and closing the last window returns the session's memory. AC-WIN-4: git snapshot triggers over scripted focus changes between three windows of one vault produce no snapshot until all lose focus. AC-WIN-5: layout round trip restores windows, panes and tabs. AC-WIN-6: a rename with link updates seen from two windows shows one consistent result. Manual: mixed-scale monitors, window restore, closing windows in every order."##,
    );
}

#[test]
fn req_win_5_pending() {
    pending(
        "REQ-WIN-5",
        r##"Commands: new window on this vault, open another vault in a new window or in this window, move a tab to a new window, move a tab to an existing window. Dragging a tab out to make a window SHOULD work, subject to toolkit support. There is no fixed limit on windows.  ACCEPTANCE: AC-WIN-1: a headless model test attaches N views to one document; edits, undo and dirty state agree at every step. AC-WIN-2: a second launch for an already open vault produces no second watcher or index and focuses or opens a window. AC-WIN-3: memory with 1, 2 and 5 windows on one vault stays within budget, and closing the last window returns the session's memory. AC-WIN-4: git snapshot triggers over scripted focus changes between three windows of one vault produce no snapshot until all lose focus. AC-WIN-5: layout round trip restores windows, panes and tabs. AC-WIN-6: a rename with link updates seen from two windows shows one consistent result. Manual: mixed-scale monitors, window restore, closing windows in every order."##,
    );
}

#[test]
fn req_win_6_pending() {
    pending(
        "REQ-WIN-6",
        r##"Window layout (panes, tabs, folds, geometry) is stored per vault in `.regolith/state.toml` (untracked) as a list of windows and restored on reopen. The list of open vaults and recent vaults lives in the platform state directory, outside any vault. Position restore is best effort where the platform forbids it (Wayland compositors decide placement `[U]`).  ACCEPTANCE: AC-WIN-1: a headless model test attaches N views to one document; edits, undo and dirty state agree at every step. AC-WIN-2: a second launch for an already open vault produces no second watcher or index and focuses or opens a window. AC-WIN-3: memory with 1, 2 and 5 windows on one vault stays within budget, and closing the last window returns the session's memory. AC-WIN-4: git snapshot triggers over scripted focus changes between three windows of one vault produce no snapshot until all lose focus. AC-WIN-5: layout round trip restores windows, panes and tabs. AC-WIN-6: a rename with link updates seen from two windows shows one consistent result. Manual: mixed-scale monitors, window restore, closing windows in every order."##,
    );
}

#[test]
fn req_win_7_pending() {
    pending(
        "REQ-WIN-7",
        r##"Vaults are isolated. Links, search, graph and tags never cross vaults, and there is no cross-vault search. Each vault has its own `.regolith/`, index and settings.  ACCEPTANCE: AC-WIN-1: a headless model test attaches N views to one document; edits, undo and dirty state agree at every step. AC-WIN-2: a second launch for an already open vault produces no second watcher or index and focuses or opens a window. AC-WIN-3: memory with 1, 2 and 5 windows on one vault stays within budget, and closing the last window returns the session's memory. AC-WIN-4: git snapshot triggers over scripted focus changes between three windows of one vault produce no snapshot until all lose focus. AC-WIN-5: layout round trip restores windows, panes and tabs. AC-WIN-6: a rename with link updates seen from two windows shows one consistent result. Manual: mixed-scale monitors, window restore, closing windows in every order."##,
    );
}

#[test]
fn req_win_8_pending() {
    pending(
        "REQ-WIN-8",
        r##"A bulk operation (rename with links, batch image tools, restore) is a session-level operation. It takes the snapshot first, applies once, and every window on the vault updates from the same event.  ACCEPTANCE: AC-WIN-1: a headless model test attaches N views to one document; edits, undo and dirty state agree at every step. AC-WIN-2: a second launch for an already open vault produces no second watcher or index and focuses or opens a window. AC-WIN-3: memory with 1, 2 and 5 windows on one vault stays within budget, and closing the last window returns the session's memory. AC-WIN-4: git snapshot triggers over scripted focus changes between three windows of one vault produce no snapshot until all lose focus. AC-WIN-5: layout round trip restores windows, panes and tabs. AC-WIN-6: a rename with link updates seen from two windows shows one consistent result. Manual: mixed-scale monitors, window restore, closing windows in every order."##,
    );
}

#[test]
fn req_win_9_pending() {
    pending(
        "REQ-WIN-9",
        r##"Git triggers are per vault, not per window (REQ-GIT-2). The "blur" trigger fires when no window of that vault has focus (debounced), so moving between a vault's windows takes no snapshots.  ACCEPTANCE: AC-WIN-1: a headless model test attaches N views to one document; edits, undo and dirty state agree at every step. AC-WIN-2: a second launch for an already open vault produces no second watcher or index and focuses or opens a window. AC-WIN-3: memory with 1, 2 and 5 windows on one vault stays within budget, and closing the last window returns the session's memory. AC-WIN-4: git snapshot triggers over scripted focus changes between three windows of one vault produce no snapshot until all lose focus. AC-WIN-5: layout round trip restores windows, panes and tabs. AC-WIN-6: a rename with link updates seen from two windows shows one consistent result. Manual: mixed-scale monitors, window restore, closing windows in every order."##,
    );
}

#[test]
fn req_win_10_pending() {
    pending(
        "REQ-WIN-10",
        r##"Memory: opening another window on an open vault adds no second index or watcher and costs at most the budget in 7.5. Closing the last window of a vault releases its index and watcher.  ACCEPTANCE: AC-WIN-1: a headless model test attaches N views to one document; edits, undo and dirty state agree at every step. AC-WIN-2: a second launch for an already open vault produces no second watcher or index and focuses or opens a window. AC-WIN-3: memory with 1, 2 and 5 windows on one vault stays within budget, and closing the last window returns the session's memory. AC-WIN-4: git snapshot triggers over scripted focus changes between three windows of one vault produce no snapshot until all lose focus. AC-WIN-5: layout round trip restores windows, panes and tabs. AC-WIN-6: a rename with link updates seen from two windows shows one consistent result. Manual: mixed-scale monitors, window restore, closing windows in every order."##,
    );
}
