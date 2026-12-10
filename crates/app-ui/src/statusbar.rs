//! The status bar's content (D261, VIS-7): the active tab's own last message, the save state of a tab that can be
//! saved (always a dot and a word, never a bare dot), and the tab's context on the right. The window draws it.

use std::collections::HashMap;

/// Whether the active tab's content is on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveState {
    /// Nothing unsaved.
    Saved,
    /// Edits not yet written.
    Unsaved,
    /// The last write failed; the reason is the tooltip.
    Failed(String),
}

/// The colour a save state's dot takes, named by palette role.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DotRole {
    /// `success`.
    Success,
    /// `warning`.
    Warning,
    /// `error`.
    Error,
}

impl SaveState {
    /// The word beside the dot.
    pub fn word(&self) -> &'static str {
        match self {
            SaveState::Saved => "Saved",
            SaveState::Unsaved => "Unsaved",
            SaveState::Failed(_) => "Save failed",
        }
    }

    /// The dot's colour.
    pub fn dot(&self) -> DotRole {
        match self {
            SaveState::Saved => DotRole::Success,
            SaveState::Unsaved => DotRole::Warning,
            SaveState::Failed(_) => DotRole::Error,
        }
    }

    /// The marker the log carries when the state changes (`status saved`, …).
    pub fn log_word(&self) -> &'static str {
        match self {
            SaveState::Saved => "saved",
            SaveState::Unsaved => "unsaved",
            SaveState::Failed(_) => "save failed",
        }
    }
}

/// The words of `text`: runs of characters that are not whitespace.
pub fn word_count(text: &str) -> usize {
    text.split_whitespace().count()
}

/// `n` with a comma between thousands: `1,234`.
pub fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A note's context: `Ln 12, Col 4 · 1,234 words` (`1 word` for one).
pub fn note_context(line: usize, col: usize, words: usize) -> String {
    let unit = if words == 1 { "word" } else { "words" };
    format!("Ln {line}, Col {col} · {} {unit}", grouped(words))
}

/// A PDF's context: `Page 3 / 12 · 125%`.
pub fn pdf_context(page: usize, pages: usize, zoom_percent: u32) -> String {
    format!("Page {page} / {pages} · {zoom_percent}%")
}

/// An image's context: `640 × 480 · 100%`.
pub fn image_context(width: u32, height: u32, zoom_percent: u32) -> String {
    format!("{width} \u{d7} {height} · {zoom_percent}%")
}

/// The last message of each tab. The window's status text is one value; this remembers which tab it was said on,
/// so a tab shows only its own message and gets it back when it is active again.
#[derive(Debug, Default)]
pub struct TabMessages {
    by_tab: HashMap<u64, String>,
    last_seen: String,
    last_tab: Option<u64>,
}

/// What [`TabMessages::observe`] found.
#[derive(Debug, PartialEq, Eq)]
pub enum Observed {
    /// Nothing to report.
    Same,
    /// The active tab changed and the new one has no message while the old one had: the bar was cleared.
    ClearedOnSwitch,
}

impl TabMessages {
    /// Note the window's current status text with `tab` active. A text that changed since the last call is the
    /// active tab's new message.
    pub fn observe(&mut self, tab: u64, status: &str) -> Observed {
        let switched = self.last_tab.is_some_and(|t| t != tab);
        let had = self
            .last_tab
            .and_then(|t| self.by_tab.get(&t))
            .is_some_and(|m| !m.is_empty());
        if status != self.last_seen {
            self.last_seen = status.to_string();
            self.by_tab.insert(tab, status.to_string());
        }
        self.last_tab = Some(tab);
        if switched && had && self.message(tab).is_empty() {
            Observed::ClearedOnSwitch
        } else {
            Observed::Same
        }
    }

    /// The message to show for `tab`: its own last one, or nothing.
    pub fn message(&self, tab: u64) -> &str {
        self.by_tab.get(&tab).map_or("", String::as_str)
    }

    /// Forget a closed tab.
    pub fn forget(&mut self, tab: u64) {
        self.by_tab.remove(&tab);
    }

    /// Forget every tab. A new tab list starts its ids at 1 again, so without this the first
    /// tabs of the next vault would inherit the messages of the tabs that had those ids before.
    pub fn reset(&mut self) {
        self.by_tab.clear();
        self.last_seen.clear();
        self.last_tab = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn d261_a_save_state_is_always_a_dot_and_a_word() {
        assert_eq!(
            (SaveState::Saved.word(), SaveState::Saved.dot()),
            ("Saved", DotRole::Success)
        );
        assert_eq!(
            (SaveState::Unsaved.word(), SaveState::Unsaved.dot()),
            ("Unsaved", DotRole::Warning)
        );
        let failed = SaveState::Failed("disk full".into());
        assert_eq!(
            (failed.word(), failed.dot()),
            ("Save failed", DotRole::Error)
        );
    }

    #[test]
    fn d261_contexts_read_as_the_plan_writes_them() {
        assert_eq!(note_context(12, 4, 1234), "Ln 12, Col 4 · 1,234 words");
        assert_eq!(note_context(1, 1, 1), "Ln 1, Col 1 · 1 word");
        assert_eq!(pdf_context(3, 12, 125), "Page 3 / 12 · 125%");
        assert_eq!(image_context(640, 480, 100), "640 × 480 · 100%");
        assert_eq!(grouped(1_234_567), "1,234,567");
        assert_eq!(grouped(999), "999");
        assert_eq!(word_count("  one two\nthree  "), 3);
    }

    #[test]
    fn d261_each_tab_keeps_its_own_last_message() {
        let mut m = TabMessages::default();
        assert_eq!(m.observe(1, "Opened a.pdf"), Observed::Same);
        assert_eq!(m.message(1), "Opened a.pdf");
        // Switching to a tab that said nothing clears the bar, and says so once.
        assert_eq!(m.observe(2, "Opened a.pdf"), Observed::ClearedOnSwitch);
        assert_eq!(m.message(2), "");
        assert_eq!(m.observe(2, "Opened a.pdf"), Observed::Same);
        // A new message belongs to the tab it was said on.
        m.observe(2, "Saved b.md");
        assert_eq!(m.message(2), "Saved b.md");
        // Back on the first tab, its own message shows again.
        assert_eq!(m.observe(1, "Saved b.md"), Observed::Same);
        assert_eq!(m.message(1), "Opened a.pdf");
        m.forget(1);
        assert_eq!(m.message(1), "");
    }

    #[test]
    fn d261_a_reset_tab_list_does_not_inherit_the_previous_lists_messages() {
        let mut m = TabMessages::default();
        m.observe(1, "Saved old.md");
        m.observe(2, "Saved old.md");
        m.observe(2, "Opened old2.md");
        m.reset();
        // A new list reuses id 2; the status it opens with is explained by tab 1 of the new
        // list, so nothing from the old list may show through.
        m.observe(1, "Ready");
        assert_eq!(m.observe(2, "Ready"), Observed::ClearedOnSwitch);
        assert_eq!(m.message(2), "");
    }
}
