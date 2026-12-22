//! The colors of code blocks in the editor (D360): `codecolor` says what a part is, this gives it a color of the theme.

use std::cell::Cell;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use gpui::HighlightStyle;

use super::*;
use crate::codecolor::{Token, tokens};

/// How many blocks are remembered. The engine asks for every block each time it lays the note out.
const KEPT: usize = 256;

/// The parts of one block, as places in its text.
type Parts = Vec<(std::ops::Range<usize>, Token)>;

/// The color of every kind of part.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Inks {
    comment: u32,
    text: u32,
    number: u32,
    keyword: u32,
    name: u32,
    added: u32,
    removed: u32,
}

pub(super) fn inks(p: &Palette) -> Inks {
    Inks {
        comment: p.muted,
        text: p.success,
        number: p.warning,
        keyword: p.accent,
        name: p.link,
        added: p.success,
        removed: p.error,
    }
}

impl Inks {
    fn of(self, token: Token) -> u32 {
        match token {
            Token::Comment => self.comment,
            Token::Text => self.text,
            Token::Number => self.number,
            Token::Keyword => self.keyword,
            Token::Name => self.name,
            Token::Added => self.added,
            Token::Removed => self.removed,
        }
    }
}

impl RootView {
    /// Let `editor` color its code blocks, in the colors of the theme at the time of each layout.
    pub(super) fn install_code_colors(&self, editor: &Entity<EditorState>, cx: &mut Context<Self>) {
        let inks: Rc<Cell<Inks>> = self.code_inks.clone();
        let memory: RefCell<HashMap<u64, Parts>> = RefCell::default();
        editor.update(cx, |ed, _| {
            ed.set_code_highlighter(move |language, code| {
                let mut hasher = DefaultHasher::new();
                (language, code).hash(&mut hasher);
                let mut memory = memory.borrow_mut();
                if memory.len() > KEPT {
                    memory.clear();
                }
                let inks = inks.get();
                memory
                    .entry(hasher.finish())
                    .or_insert_with(|| tokens(language, code))
                    .iter()
                    .map(|(range, token)| {
                        let style = HighlightStyle {
                            color: Some(rgb(inks.of(*token)).into()),
                            ..HighlightStyle::default()
                        };
                        (range.clone(), style)
                    })
                    .collect()
            });
        });
    }
}
