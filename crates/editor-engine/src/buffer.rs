//! The document text with its line index (D360). Painting asks for the start of a line many times per
//! row; the index is made once per change instead of once per question.

use std::cell::OnceCell;
use std::ops::{Deref, Range};
use std::rc::Rc;

/// The text. It reads as a `String`; every change goes through a method that drops the line index.
#[derive(Clone, Debug, Default)]
pub(crate) struct Buffer {
    text: String,
    starts: OnceCell<Rc<Vec<usize>>>,
}

impl Buffer {
    /// Replace the whole text.
    pub(crate) fn set(&mut self, text: String) {
        self.text = text;
        self.starts.take();
    }

    /// Replace `range` with `with`.
    pub(crate) fn replace_range(&mut self, range: Range<usize>, with: &str) {
        self.text.replace_range(range, with);
        self.starts.take();
    }

    /// Where each line starts: 0, and the byte after each line feed.
    pub(crate) fn line_starts(&self) -> Rc<Vec<usize>> {
        self.starts
            .get_or_init(|| {
                let after = self.text.match_indices('\n').map(|(i, _)| i + 1);
                Rc::new(std::iter::once(0).chain(after).collect())
            })
            .clone()
    }
}

impl Deref for Buffer {
    type Target = String;
    fn deref(&self) -> &String {
        &self.text
    }
}

impl PartialEq<&str> for Buffer {
    fn eq(&self, other: &&str) -> bool {
        self.text == *other
    }
}

impl PartialEq<String> for Buffer {
    fn eq(&self, other: &String) -> bool {
        self.text == *other
    }
}

impl PartialEq<Buffer> for String {
    fn eq(&self, other: &Buffer) -> bool {
        *self == other.text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_index_follows_every_change() {
        let mut b = Buffer::default();
        assert_eq!(*b.line_starts(), [0]);
        b.set("a\nbc\n".to_string());
        assert_eq!(*b.line_starts(), [0, 2, 5]);
        assert!(Rc::ptr_eq(&b.line_starts(), &b.line_starts()), "made once");
        b.replace_range(1..2, "");
        assert_eq!(*b.line_starts(), [0, 4]);
        assert_eq!(b, "abc\n");
    }
}
