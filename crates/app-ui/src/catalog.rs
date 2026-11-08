//! The English message catalog of the window code (REQ-SET-3, REQ-SET-4). Every string the window
//! shows comes from here; the scan in `i18nscan.rs` finds literals that bypass it.

use regolith_markdown_app_model::Catalog;

const MESSAGES: &[(&str, &str)] = &[
    ("action.graph", "Graph"),
    ("action.save", "Save"),
    ("blocks.refreshing", "Refreshing\u{2026}"),
    ("editor.placeholder", "Start writing\u{2026}"),
    ("graph.both", "Both ways"),
    ("graph.close", "Close"),
    ("graph.depth", "Depth {n}"),
    ("pdf.close", "Close"),
    (
        "pdf.failed",
        "This PDF cannot be shown. The reason is below.",
    ),
    ("pdf.fit_width", "Fit width"),
    ("tab.untitled", "Untitled"),
    ("tab.unsaved_mark", " \u{2022}"),
    ("tab.close", "Close tab"),
    ("tab.close_mark", "\u{00d7}"),
    ("tab.new", "New tab"),
    ("tab.new_mark", "+"),
    ("pane.close_split", "Close split"),
    ("rename.prompt", "Rename to:"),
    (
        "rename.hint",
        "Type the new path, then press Enter to see what changes. Esc cancels.",
    ),
    (
        "rename.confirm",
        "{links} links in {notes} notes will be updated. Press Enter to rename, Esc to cancel.",
    ),
    (
        "rename.ambiguous",
        " {count} ambiguous links are left as they are.",
    ),
    ("rename.invalid", "That is not a valid path."),
    ("rename.failed", "Rename failed: {reason}"),
    ("rename.done", "Renamed to {name}. {notes} notes updated."),
    ("vault.switch_failed", "The vault did not open: {reason}"),
    (
        "conflict.message",
        "{name} changed on disk while it had changes here. Choose which text to keep.",
    ),
    ("conflict.keep_mine", "Keep my text"),
    ("conflict.take_theirs", "Use the file on disk"),
    ("conflict.save_copy", "Save mine as a copy"),
    ("pdf.password_field", "Password"),
    (
        "pdf.password_hint",
        "Type the password and press Enter. The password is not saved.",
    ),
    (
        "pdf.password_required",
        "This PDF is protected. Enter its password to open it.",
    ),
    ("pdf.wrong_password", "That password is not correct."),
    ("pdf.zoom_in", "Zoom in"),
    ("pdf.zoom_out", "Zoom out"),
    ("graph.filter_orphans", "Orphans"),
    ("graph.filter_attachments", "Attachments"),
    ("graph.filter_unresolved", "Unresolved"),
    ("graph.filter_folder", "This folder"),
    (
        "graph.large_notice",
        "Large graph ({nodes} notes): ghost, attachment and tag nodes are off by default.",
    ),
    ("graph.incoming", "Incoming"),
    ("graph.laying_out", "Laying out\u{2026}"),
    ("graph.less", "Less"),
    ("graph.list", "List"),
    ("graph.local", "Local"),
    ("graph.map", "Map"),
    ("graph.more", "More"),
    ("graph.node_name", "{name}, {n} links"),
    ("graph.outgoing", "Outgoing"),
    ("graph.pin", "Pin"),
    ("graph.title", "Graph"),
    ("graph.unpin", "Unpin"),
    ("graph.whole", "Whole vault"),
    ("outline.empty", "No headings"),
    ("outline.title", "Outline"),
    ("sidebar.empty", "This folder has no notes"),
    ("sidebar.files", "Files"),
    (
        "status.conflict",
        "{name} changed on disk. Nothing was saved.",
    ),
    ("status.mode_live_preview", "Live preview"),
    ("status.mode_source", "Source"),
    ("status.mode_reading", "Reading: the note cannot be changed"),
    ("status.no_note", "No note is open"),
    (
        "status.not_utf8",
        "{name} is not valid UTF-8 text, so it is not opened",
    ),
    ("status.opened", "Opened {name}"),
    ("status.log", "Log: {path}"),
    ("status.ready", "Ready"),
    ("status.save_failed", "Could not save {name}: {reason}"),
    ("status.saved", "Saved {name}"),
    (
        "status.unresolved_link",
        "No note matches the link {target}",
    ),
    (
        "status.unsaved_kept",
        "{name} has unsaved changes; save or resolve before opening another note",
    ),
    ("status.vault_failed", "Could not open the folder: {reason}"),
    ("title.unsaved", "unsaved"),
];

/// The English catalog, sorted by id.
pub fn english_catalog() -> Catalog {
    let mut messages: Vec<(String, String)> = MESSAGES
        .iter()
        .map(|(id, text)| (id.to_string(), text.to_string()))
        .collect();
    messages.sort();
    Catalog {
        locale: "en".to_string(),
        messages,
    }
}
