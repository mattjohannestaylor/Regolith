//! The small window decisions that can be tested without opening a window (items 2, 4 and 11, D151).
//!
//! The window uses the key constants here so that two commands cannot silently take the same chord: an
//! earlier `ctrl-shift-n` binding to NewVault was overridden by a later one to NewWindow. The other helpers
//! name the rules the render path follows; the window itself owns the GPUI pieces.

/// New vault (the Vault menu). `ctrl-shift-n` belongs to NewWindow.
pub const NEW_VAULT_KEY: &str = "ctrl-alt-shift-n";
/// New window (the cmd variant is bound to the same action).
pub const NEW_WINDOW_KEY: &str = "ctrl-shift-n";
/// Close the active split; `ctrl-alt-w` already moves a tab to the next window.
pub const CLOSE_SPLIT_KEY: &str = "ctrl-alt-x";
/// Open the monthly note; daily and weekly use `ctrl-alt-d` and `ctrl-alt-shift-d`.
pub const MONTHLY_NOTE_KEY: &str = "ctrl-alt-shift-m";
/// Open the native Mermaid editor (D164).
pub const MERMAID_EDITOR_KEY: &str = "ctrl-alt-shift-v";
/// Open the standalone Excalidraw view (D161).
pub const EXCALIDRAW_KEY: &str = "ctrl-alt-shift-e";
/// Open the standalone draw.io view (D163).
pub const DRAWIO_KEY: &str = "ctrl-alt-shift-x";

/// Whether the formatting bar is drawn. The flag is written by `ctrl-alt-b`, the View menu and the
/// `view.formatting` command; the render path asks this so the key has a visible effect. Reading
/// mode is read-only, so the bar is hidden there rather than offering buttons that cannot act.
pub fn formatting_bar_visible(open: bool, on_a_note: bool, reading: bool) -> bool {
    open && on_a_note && !reading
}

/// The key bound to a menu row's command, as GPUI spells it, for the hint on the right of the row
/// (MENU-1). `None` for a row without a key.
pub fn menu_shortcut(row: &str) -> Option<&'static str> {
    Some(match row {
        "menu.new_note" => "ctrl-n",
        "menu.quit" => "ctrl-q",
        "menu.new_tab" => "ctrl-t",
        "menu.quick_open" => "ctrl-p",
        "menu.reopen_tab" => "ctrl-shift-t",
        "menu.command_palette" => "ctrl-shift-p",
        // The editor binds these itself (`editor-engine` `bind_keys`).
        "menu.undo" => "ctrl-z",
        "menu.redo" => "ctrl-shift-z",
        "menu.cut" => "ctrl-x",
        "menu.copy" => "ctrl-c",
        "menu.paste" => "ctrl-v",
        "menu.select_all" => "ctrl-a",
        "menu.save" => "ctrl-s",
        "menu.print" => "ctrl-alt-p",
        "menu.close_tab" => "ctrl-w",
        "menu.back" => "ctrl-alt-left",
        "menu.forward" => "ctrl-alt-right",
        "menu.rename" => "f2",
        "menu.search" => "ctrl-shift-f",
        "menu.find_pdf" => "ctrl-f",
        // D357: ctrl-f is Find on a note and Find in PDF on a PDF; stepping is ctrl-g /
        // ctrl-shift-g (free chords), like every other editor's find-next.
        "menu.find_note" => "ctrl-f",
        "menu.find_next" => "ctrl-g",
        "menu.replace_note" => "ctrl-h",
        "menu.find_previous" => "ctrl-shift-g",
        "menu.formatting" => "ctrl-alt-b",
        "menu.insert_block" => "ctrl-alt-i",
        "menu.split_right" => "ctrl-\\",
        "menu.split_down" => "ctrl-shift-\\",
        "menu.close_split" => CLOSE_SPLIT_KEY,
        "menu.backlinks" => "ctrl-alt-k",
        "menu.tags" => "ctrl-alt-l",
        "menu.tasks" => "ctrl-alt-j",
        "menu.calendar" => "ctrl-alt-shift-j",
        "menu.todo" => "ctrl-alt-shift-k",
        "menu.frontmatter_index" => "ctrl-alt-shift-b",
        "menu.canvas_new" => "ctrl-alt-shift-c",
        "diagram.menu_mermaid" => MERMAID_EDITOR_KEY,
        "diagram.menu_excalidraw" => EXCALIDRAW_KEY,
        "diagram.menu_drawio" => DRAWIO_KEY,
        "menu.history" => "ctrl-alt-h",
        "menu.trash" => "ctrl-alt-r",
        "menu.move_to_trash" => "ctrl-alt-delete",
        "menu.templates" => "ctrl-alt-e",
        "menu.properties" => "ctrl-alt-y",
        "menu.daily_note" => "ctrl-alt-d",
        "menu.weekly_note" => "ctrl-alt-shift-d",
        "menu.monthly_note" => MONTHLY_NOTE_KEY,
        "menu.open_vault" => "ctrl-o",
        "menu.new_vault" => NEW_VAULT_KEY,
        "menu.close_vault" => "ctrl-alt-q",
        "menu.settings_appearance" => "ctrl-alt-s",
        "format.formula" => "ctrl-alt-f",
        _ => return None,
    })
}

/// The keys the editor itself binds for the marks around text, by the id of their button.
pub const TEXT_KEYS: [(&str, &str); 6] = [
    ("format.bold", "ctrl-b"),
    ("format.italic", "ctrl-i"),
    ("format.underline", "ctrl-u"),
    ("format.strike", "ctrl-shift-x"),
    ("format.highlight", "ctrl-shift-h"),
    ("format.code", "ctrl-e"),
];

/// A key as people read it: `ctrl-alt-shift-b` → `Ctrl+Alt+Shift+B`.
pub fn display_key(key: &str) -> String {
    key.split('-')
        .filter(|part| !part.is_empty())
        .map(|part| match part {
            "ctrl" => "Ctrl".to_string(),
            "alt" => "Alt".to_string(),
            "shift" => "Shift".to_string(),
            "cmd" => "Cmd".to_string(),
            "delete" => "Del".to_string(),
            other if other.len() == 1 => other.to_uppercase(),
            other => {
                let mut c = other.chars();
                c.next()
                    .map(|f| f.to_uppercase().chain(c).collect())
                    .unwrap_or_default()
            }
        })
        .collect::<Vec<_>>()
        .join("+")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_listed_text_keys_are_bound_in_the_editor() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let engine = std::fs::read_to_string(root.join("../editor-engine/src/lib.rs"))
            .expect("the editor's source");
        for (id, key) in TEXT_KEYS {
            let action = id.trim_start_matches("format.");
            let action = action[..1].to_uppercase() + &action[1..];
            let binding = format!("KeyBinding::new(\"{key}\", {action}, ctx)");
            assert!(engine.contains(&binding), "{binding} is missing");
        }
    }

    #[test]
    fn every_menu_shortcut_is_bound_in_the_window() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let window = std::fs::read_to_string(root.join("src/window.rs")).expect("window source");
        for row in [
            "menu.new_note",
            "menu.quit",
            "menu.back",
            "menu.forward",
            "menu.quick_open",
            "menu.reopen_tab",
            "menu.command_palette",
            "menu.new_tab",
            "menu.save",
            "menu.print",
            "menu.close_tab",
            "menu.rename",
            "menu.search",
            "menu.find_pdf",
            "menu.find_note",
            "menu.find_next",
            "menu.replace_note",
            "menu.find_previous",
            "menu.formatting",
            "menu.insert_block",
            "menu.split_right",
            "menu.split_down",
            "menu.backlinks",
            "menu.tags",
            "menu.tasks",
            "menu.calendar",
            "menu.todo",
            "menu.frontmatter_index",
            "menu.canvas_new",
            "menu.history",
            "menu.trash",
            "menu.move_to_trash",
            "menu.templates",
            "menu.properties",
            "menu.daily_note",
            "menu.weekly_note",
            "menu.open_vault",
            "menu.close_vault",
            "menu.settings_appearance",
            "format.formula",
        ] {
            let key = menu_shortcut(row).expect(row);
            let literal = format!("\"{}\"", key.replace('\\', "\\\\"));
            assert!(
                window.contains(&literal),
                "{row}: {key} is not bound in window.rs"
            );
        }
        let editor = std::fs::read_to_string(root.join("../editor-engine/src/lib.rs"))
            .expect("editor source");
        for row in [
            "menu.undo",
            "menu.redo",
            "menu.cut",
            "menu.copy",
            "menu.paste",
            "menu.select_all",
        ] {
            let key = menu_shortcut(row).expect(row);
            assert!(
                editor.contains(&format!("\"{key}\"")),
                "{row}: {key} is not bound by the editor"
            );
        }
        assert_eq!(menu_shortcut("menu.graph"), None);
    }

    #[test]
    fn keys_read_as_people_write_them() {
        assert_eq!(display_key("ctrl-alt-shift-b"), "Ctrl+Alt+Shift+B");
        assert_eq!(display_key("f2"), "F2");
        assert_eq!(display_key("ctrl-alt-delete"), "Ctrl+Alt+Del");
        assert_eq!(display_key("ctrl-\\"), "Ctrl+\\");
    }

    #[test]
    fn the_window_keys_are_distinct() {
        let keys = [
            NEW_VAULT_KEY,
            NEW_WINDOW_KEY,
            CLOSE_SPLIT_KEY,
            MONTHLY_NOTE_KEY,
            "ctrl-alt-d",
            "ctrl-alt-shift-d",
            "ctrl-alt-b",
            MERMAID_EDITOR_KEY,
            EXCALIDRAW_KEY,
            DRAWIO_KEY,
        ];
        let mut sorted = keys;
        sorted.sort_unstable();
        for pair in sorted.windows(2) {
            assert_ne!(pair[0], pair[1], "{} is bound twice", pair[0]);
        }
    }
}
