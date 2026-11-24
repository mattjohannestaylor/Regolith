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
/// `view.formatting` command; the render path asks this so the key has a visible effect.
pub fn formatting_bar_visible(open: bool, on_a_note: bool) -> bool {
    open && on_a_note
}

#[cfg(test)]
mod tests {
    use super::*;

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
