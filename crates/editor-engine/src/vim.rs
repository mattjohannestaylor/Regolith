//! Vim modal editing (item 14): a pure state machine that turns keys into edits on a piece of text.
//!
//! The GPUI editor stays the engine: this module only decides what a key means in the current mode and returns a
//! [`VimAction`] for the host to apply with `EditorState::set_selection` / `replace_range` / undo. Keeping it pure
//! means the mode table and the motions are testable without a window, and no keyboard handling is faked.
//!
//! Supported: normal, insert and visual modes; `h j k l w b e 0 $ gg G` motions; `i a I A o O` to insert;
//! `x dd dw` to delete, `yy yw` to yank, `p P` to put, `v` for visual selection, `u` and `ctrl-r` for undo/redo,
//! and `:w` to save. A pending count such as `3j` and a pending operator (`d`, `y`) are kept in the state.

/// The mode the editor is in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VimMode {
    #[default]
    Normal,
    Insert,
    Visual,
}

/// What the host should do with a key. `PassThrough` leaves the key to the editor (typing in insert mode, global
/// shortcuts the host has not claimed).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VimAction {
    PassThrough,
    ModeChanged(VimMode),
    Move {
        anchor: usize,
        head: usize,
    },
    /// Replace a range. `yank` copies the removed text into the register first.
    Replace {
        range: std::ops::Range<usize>,
        text: String,
        yank: bool,
    },
    Undo,
    Redo,
    Save,
}

/// The state of a modal edit session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VimState {
    pub mode: VimMode,
    /// A pending count, e.g. `3` in `3j`.
    pub count: String,
    /// A pending operator (`d` or `y`) or prefix (`g`, `:`).
    pub pending: String,
    /// The last yanked or deleted text.
    pub register: String,
}

impl VimState {
    pub fn new() -> Self {
        Self {
            mode: VimMode::Normal,
            ..Self::default()
        }
    }

    /// Handle one key. `key` is GPUI's `KeyDownEvent.keystroke.key.as_str()` with one change: control is reported
    /// as `ctrl-r` by the host. `(anchor, head)` is the editor's current selection in byte offsets.
    pub fn handle(&mut self, key: &str, text: &str, selection: (usize, usize)) -> VimAction {
        match self.mode {
            VimMode::Insert => {
                if key == "escape" {
                    self.mode = VimMode::Normal;
                    VimAction::ModeChanged(self.mode)
                } else {
                    VimAction::PassThrough
                }
            }
            VimMode::Normal => self.normal(key, text, selection),
            VimMode::Visual => self.visual(key, text, selection),
        }
    }

    fn byte(text: &str, mut at: usize) -> usize {
        at = at.min(text.len());
        while at > 0 && !text.is_char_boundary(at) {
            at -= 1;
        }
        at
    }

    fn line_start(text: &str, at: usize) -> usize {
        let at = Self::byte(text, at);
        text[..at].rfind('\n').map_or(0, |p| p + 1)
    }

    fn line_end(text: &str, at: usize) -> usize {
        let at = Self::byte(text, at);
        text[at..].find('\n').map_or(text.len(), |p| at + p)
    }

    fn next_line(text: &str, at: usize, down: bool) -> usize {
        let start = Self::line_start(text, at);
        let column = Self::byte(text, at) - start;
        if down {
            let after = Self::line_end(text, at).min(text.len().saturating_sub(1));
            if after >= text.len() {
                return Self::byte(text, at);
            }
            let next = after + 1;
            (next + column).min(Self::line_end(text, next))
        } else {
            if start == 0 {
                return Self::byte(text, at);
            }
            let previous = Self::line_start(text, start - 1);
            (previous + column).min(Self::line_end(text, previous))
        }
    }

    fn word_forward(text: &str, at: usize, end: bool) -> usize {
        let bytes = text.as_bytes();
        let mut i = Self::byte(text, at);
        let class = |b: u8| {
            if b.is_ascii_alphanumeric() || b == b'_' {
                1u8
            } else if b.is_ascii_whitespace() {
                0
            } else {
                2
            }
        };
        if end {
            // Move to the last byte of the current word, or of the next one.
            if i < bytes.len() && bytes[i].is_ascii_whitespace() {
                while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
            } else if i < bytes.len() {
                while i < bytes.len() && class(bytes[i]) == class(bytes[Self::byte(text, i)]) {
                    i += 1;
                }
            }
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            while i + 1 < bytes.len() && !bytes[i + 1].is_ascii_whitespace() {
                i += 1;
            }
            return Self::byte(text, i.saturating_add(1).min(text.len())).saturating_sub(1);
        }
        if i >= bytes.len() {
            return text.len();
        }
        let start_class = class(bytes[i]);
        while i < bytes.len() && class(bytes[i]) == start_class {
            i += 1;
        }
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        Self::byte(text, i)
    }

    fn word_backward(text: &str, at: usize) -> usize {
        let bytes = text.as_bytes();
        let mut i = Self::byte(text, at);
        while i > 0 && bytes[i - 1].is_ascii_whitespace() {
            i -= 1;
        }
        if i == 0 {
            return 0;
        }
        let class = |b: u8| {
            if b.is_ascii_alphanumeric() || b == b'_' {
                1u8
            } else if b.is_ascii_whitespace() {
                0
            } else {
                2
            }
        };
        let start_class = class(bytes[i - 1]);
        while i > 0 && class(bytes[i - 1]) == start_class {
            i -= 1;
        }
        Self::byte(text, i)
    }

    fn repeat(&mut self) -> usize {
        let n = self.count.parse::<usize>().unwrap_or(1).clamp(1, 10_000);
        self.count.clear();
        n
    }

    fn motion(
        &mut self,
        key: &str,
        text: &str,
        at: usize,
        extend: bool,
        anchor: usize,
    ) -> (usize, usize) {
        let n = self.repeat();
        let mut to = at;
        for _ in 0..n {
            to = match key {
                "h" => Self::byte(text, to.saturating_sub(1)),
                "l" => Self::byte(text, (to + 1).min(text.len())),
                "j" => Self::next_line(text, to, true),
                "k" => Self::next_line(text, to, false),
                "0" => Self::line_start(text, to),
                "$" => Self::line_end(text, to),
                "w" => Self::word_forward(text, to, false),
                "e" => Self::word_forward(text, to, true),
                "b" => Self::word_backward(text, to),
                "G" => text.len(),
                _ => to,
            };
        }
        if extend { (anchor, to) } else { (to, to) }
    }

    /// A range covering the whole line the caret is on, including its newline when there is one.
    fn whole_line(text: &str, at: usize) -> std::ops::Range<usize> {
        let start = Self::line_start(text, at);
        let end = Self::line_end(text, at);
        let end = if end < text.len() { end + 1 } else { end };
        start..end
    }

    fn normal(&mut self, key: &str, text: &str, selection: (usize, usize)) -> VimAction {
        let (anchor, head) = selection;
        if key.len() == 1
            && key.as_bytes()[0].is_ascii_digit()
            && !(key == "0" && self.count.is_empty())
        {
            if self.count.len() < 5 {
                self.count.push_str(key);
            }
            return VimAction::PassThrough;
        }
        if !self.count.is_empty()
            && matches!(
                key,
                "h" | "l" | "j" | "k" | "w" | "b" | "e" | "0" | "$" | "G"
            )
        {
            let (a, h) = self.motion(key, text, head, false, anchor);
            return VimAction::Move { anchor: a, head: h };
        }
        match self.pending.as_str() {
            "g" => {
                self.pending.clear();
                if key == "g" {
                    return VimAction::Move { anchor: 0, head: 0 };
                }
                return VimAction::PassThrough;
            }
            "d" | "y" => {
                let op = std::mem::take(&mut self.pending);
                if matches!(key, "d" | "y") {
                    let range = Self::whole_line(text, head);
                    let removed = text[range.clone()].to_string();
                    if op == "y" {
                        self.register = removed;
                        return VimAction::PassThrough;
                    }
                    self.register = removed;
                    return VimAction::Replace {
                        range,
                        text: String::new(),
                        yank: false,
                    };
                }
                if matches!(key, "w" | "b" | "e" | "0" | "$" | "h" | "l") {
                    let (_, to) = self.motion(key, text, head, false, anchor);
                    let range = head.min(to)..head.max(to);
                    let removed = text[range.clone()].to_string();
                    self.register = removed;
                    if op == "y" {
                        return VimAction::PassThrough;
                    }
                    return VimAction::Replace {
                        range,
                        text: String::new(),
                        yank: false,
                    };
                }
                return VimAction::PassThrough;
            }
            ":" => {
                self.pending.clear();
                return match key {
                    "w" => VimAction::Save,
                    _ => VimAction::PassThrough,
                };
            }
            _ => {}
        }
        match key {
            "i" => {
                self.mode = VimMode::Insert;
                VimAction::ModeChanged(self.mode)
            }
            "a" => {
                self.mode = VimMode::Insert;
                let at = Self::byte(text, (head + 1).min(text.len()));
                VimAction::Move {
                    anchor: at,
                    head: at,
                }
            }
            "I" => {
                self.mode = VimMode::Insert;
                let at = Self::line_start(text, head);
                VimAction::Move {
                    anchor: at,
                    head: at,
                }
            }
            "A" => {
                self.mode = VimMode::Insert;
                let at = Self::line_end(text, head);
                VimAction::Move {
                    anchor: at,
                    head: at,
                }
            }
            "o" | "O" => {
                self.mode = VimMode::Insert;
                let at = if key == "o" {
                    Self::line_end(text, head)
                } else {
                    Self::line_start(text, head)
                };
                VimAction::Replace {
                    range: at..at,
                    text: "\n".to_string(),
                    yank: false,
                }
            }
            "v" => {
                self.mode = VimMode::Visual;
                VimAction::ModeChanged(self.mode)
            }
            "g" => {
                self.pending = "g".into();
                VimAction::PassThrough
            }
            "G" | "h" | "j" | "k" | "l" | "w" | "b" | "e" | "0" | "$" => {
                let (a, h) = self.motion(key, text, head, false, anchor);
                VimAction::Move { anchor: a, head: h }
            }
            "x" => {
                let at = Self::byte(text, head);
                let end = Self::byte(text, (at + 1).min(text.len()));
                if end == at {
                    return VimAction::PassThrough;
                }
                self.register = text[at..end].to_string();
                VimAction::Replace {
                    range: at..end,
                    text: String::new(),
                    yank: false,
                }
            }
            "d" | "y" => {
                self.pending = key.to_string();
                VimAction::PassThrough
            }
            "p" | "P" => {
                if self.register.is_empty() {
                    return VimAction::PassThrough;
                }
                let at = if key == "p" {
                    Self::byte(text, (head + 1).min(text.len()))
                } else {
                    head
                };
                VimAction::Replace {
                    range: at..at,
                    text: self.register.clone(),
                    yank: false,
                }
            }
            "u" => VimAction::Undo,
            "ctrl-r" => VimAction::Redo,
            ":" => {
                self.pending = ":".into();
                VimAction::PassThrough
            }
            _ => VimAction::PassThrough,
        }
    }

    fn visual(&mut self, key: &str, text: &str, selection: (usize, usize)) -> VimAction {
        let (anchor, head) = selection;
        if matches!(
            key,
            "h" | "l" | "j" | "k" | "w" | "b" | "e" | "0" | "$" | "G"
        ) {
            let (a, h) = self.motion(key, text, head, true, anchor);
            return VimAction::Move { anchor: a, head: h };
        }
        match key {
            "escape" | "v" => {
                self.mode = VimMode::Normal;
                VimAction::Move {
                    anchor: head,
                    head: Self::byte(text, head),
                }
            }
            "d" | "x" | "y" => {
                let start = anchor.min(head);
                let end = (anchor.max(head) + 1).min(text.len());
                let range = start..end;
                self.register = text[range.clone()].to_string();
                self.mode = VimMode::Normal;
                if key == "y" {
                    VimAction::ModeChanged(self.mode)
                } else {
                    VimAction::Replace {
                        range,
                        text: String::new(),
                        yank: false,
                    }
                }
            }
            _ => VimAction::PassThrough,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "one two\nthree four\n";

    #[test]
    fn modes_switch_and_insert_lets_typing_through() {
        let mut v = VimState::new();
        assert_eq!(v.mode, VimMode::Normal);
        assert_eq!(
            v.handle("i", TEXT, (0, 0)),
            VimAction::ModeChanged(VimMode::Insert)
        );
        assert_eq!(
            v.handle("x", TEXT, (0, 0)),
            VimAction::PassThrough,
            "x types in insert mode"
        );
        assert_eq!(
            v.handle("escape", TEXT, (1, 1)),
            VimAction::ModeChanged(VimMode::Normal)
        );
        assert_eq!(
            v.handle("a", TEXT, (0, 0)),
            VimAction::Move { anchor: 1, head: 1 },
            "a moves past the caret before insert mode"
        );
        assert_eq!(v.mode, VimMode::Insert);
    }

    #[test]
    fn motions_move_within_lines_and_across_them() {
        let mut v = VimState::new();
        assert_eq!(
            v.handle("l", TEXT, (0, 0)),
            VimAction::Move { anchor: 1, head: 1 }
        );
        assert_eq!(
            v.handle("0", TEXT, (5, 5)),
            VimAction::Move { anchor: 0, head: 0 }
        );
        assert_eq!(
            v.handle("$", TEXT, (0, 0)),
            VimAction::Move { anchor: 7, head: 7 }
        );
        assert_eq!(
            v.handle("j", TEXT, (1, 1)),
            VimAction::Move { anchor: 9, head: 9 }
        );
        assert_eq!(
            v.handle("w", TEXT, (0, 0)),
            VimAction::Move { anchor: 4, head: 4 }
        );
        assert_eq!(
            v.handle("b", TEXT, (4, 4)),
            VimAction::Move { anchor: 0, head: 0 }
        );
        assert_eq!(
            v.handle("G", TEXT, (0, 0)),
            VimAction::Move {
                anchor: TEXT.len(),
                head: TEXT.len()
            }
        );
        assert_eq!(v.handle("g", TEXT, (5, 5)), VimAction::PassThrough);
        assert_eq!(
            v.handle("g", TEXT, (5, 5)),
            VimAction::Move { anchor: 0, head: 0 }
        );
    }

    #[test]
    fn counts_repeat_a_motion() {
        let mut v = VimState::new();
        assert_eq!(v.handle("3", TEXT, (0, 0)), VimAction::PassThrough);
        assert_eq!(
            v.handle("l", TEXT, (0, 0)),
            VimAction::Move { anchor: 3, head: 3 }
        );
        assert!(v.count.is_empty());
    }

    #[test]
    fn delete_yank_and_put_use_the_register() {
        let mut v = VimState::new();
        assert_eq!(
            v.handle("x", TEXT, (0, 0)),
            VimAction::Replace {
                range: 0..1,
                text: String::new(),
                yank: false
            }
        );
        assert_eq!(v.register, "o");
        assert_eq!(
            v.handle("p", TEXT, (0, 0)),
            VimAction::Replace {
                range: 1..1,
                text: "o".into(),
                yank: false
            }
        );
        assert_eq!(v.handle("d", TEXT, (0, 0)), VimAction::PassThrough);
        assert_eq!(
            v.handle("d", TEXT, (0, 0)),
            VimAction::Replace {
                range: 0..8,
                text: String::new(),
                yank: false
            }
        );
        assert_eq!(v.register, "one two\n");
        assert_eq!(v.handle("y", TEXT, (0, 0)), VimAction::PassThrough);
        assert_eq!(v.handle("y", TEXT, (0, 0)), VimAction::PassThrough);
        assert_eq!(v.register, "one two\n");
    }

    #[test]
    fn visual_mode_deletes_the_marked_range() {
        let mut v = VimState::new();
        assert_eq!(
            v.handle("v", TEXT, (0, 0)),
            VimAction::ModeChanged(VimMode::Visual)
        );
        assert_eq!(
            v.handle("l", TEXT, (0, 0)),
            VimAction::Move { anchor: 0, head: 1 }
        );
        assert_eq!(
            v.handle("d", TEXT, (0, 1)),
            VimAction::Replace {
                range: 0..2,
                text: String::new(),
                yank: false
            }
        );
        assert_eq!(v.register, "on");
        assert_eq!(v.mode, VimMode::Normal);
    }

    #[test]
    fn colon_w_and_undo_redo_are_real_actions() {
        let mut v = VimState::new();
        assert_eq!(v.handle(":", TEXT, (0, 0)), VimAction::PassThrough);
        assert_eq!(v.handle("w", TEXT, (0, 0)), VimAction::Save);
        assert_eq!(v.handle("u", TEXT, (0, 0)), VimAction::Undo);
        assert_eq!(v.handle("ctrl-r", TEXT, (0, 0)), VimAction::Redo);
    }
}
