//! The notes a tab showed, for Back and Forward (D360).

use regolith_markdown_vault_core::VaultPath;

/// How many places a tab remembers in one direction.
const LIMIT: usize = 100;

/// A place in a note: the caret and how far the page was scrolled.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub path: VaultPath,
    pub caret: usize,
    pub scroll: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Back,
    Forward,
}

/// Where a tab has been. The place on screen is in neither list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Trail {
    back: Vec<Place>,
    forward: Vec<Place>,
}

impl Trail {
    /// The tab leaves `from` for somewhere new, so there is nothing ahead any more.
    pub fn leave(&mut self, from: Place) {
        self.forward.clear();
        push(&mut self.back, from);
    }

    /// Whether there is anywhere to go in that direction.
    pub fn can_go(&self, way: Way) -> bool {
        match way {
            Way::Back => !self.back.is_empty(),
            Way::Forward => !self.forward.is_empty(),
        }
    }

    /// Step from `here` to the next place whose note `exists`; notes that are gone are dropped.
    pub fn go(
        &mut self,
        way: Way,
        here: Place,
        exists: impl Fn(&VaultPath) -> bool,
    ) -> Option<Place> {
        let (from, to) = match way {
            Way::Back => (&mut self.back, &mut self.forward),
            Way::Forward => (&mut self.forward, &mut self.back),
        };
        while let Some(place) = from.pop() {
            if exists(&place.path) {
                push(to, here);
                return Some(place);
            }
        }
        None
    }

    /// A note or a folder moved: the places in it move with it.
    pub fn renamed(&mut self, from: &VaultPath, to: &VaultPath) {
        for place in self.back.iter_mut().chain(&mut self.forward) {
            let moved = match place.path.as_str().strip_prefix(from.as_str()) {
                Some("") => Some(to.clone()),
                Some(rest) if rest.starts_with('/') => {
                    VaultPath::new(&format!("{}{rest}", to.as_str())).ok()
                }
                _ => None,
            };
            if let Some(path) = moved {
                place.path = path;
            }
        }
    }
}

fn push(list: &mut Vec<Place>, place: Place) {
    if list.len() == LIMIT {
        list.remove(0);
    }
    list.push(place);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(name: &str, caret: usize) -> Place {
        Place {
            path: VaultPath::new(name).unwrap(),
            caret,
            scroll: caret as f32,
        }
    }

    #[test]
    fn back_and_forward_return_to_the_same_places() {
        let mut trail = Trail::default();
        assert!(!trail.can_go(Way::Back));
        trail.leave(at("a.md", 5));
        trail.leave(at("b.md", 7));
        let here = at("c.md", 9);
        let b = trail.go(Way::Back, here.clone(), |_| true).unwrap();
        assert_eq!(b, at("b.md", 7));
        let a = trail.go(Way::Back, b.clone(), |_| true).unwrap();
        assert_eq!(a, at("a.md", 5));
        assert_eq!(trail.go(Way::Back, a.clone(), |_| true), None);
        assert_eq!(trail.go(Way::Forward, a, |_| true), Some(b.clone()));
        assert_eq!(trail.go(Way::Forward, b.clone(), |_| true), Some(here));
        // Going somewhere new forgets what was ahead.
        let mut trail = Trail::default();
        trail.leave(at("a.md", 5));
        let a = trail.go(Way::Back, b, |_| true).unwrap();
        trail.leave(a);
        assert!(!trail.can_go(Way::Forward));
    }

    #[test]
    fn a_deleted_note_is_passed_over_and_a_renamed_one_is_followed() {
        let mut trail = Trail::default();
        trail.leave(at("a.md", 1));
        trail.leave(at("gone.md", 2));
        for (from, to) in [("a.md", "y/a.md"), ("y", "x"), ("x/a", "z")] {
            trail.renamed(&VaultPath::new(from).unwrap(), &VaultPath::new(to).unwrap());
        }
        let here = at("c.md", 3);
        let found = trail.go(Way::Back, here, |p| p.as_str() != "gone.md");
        assert_eq!(found, Some(at("x/a.md", 1)));
        assert!(!trail.can_go(Way::Back));
    }

    #[test]
    fn the_trail_does_not_grow_without_end() {
        let mut trail = Trail::default();
        for i in 0..LIMIT + 5 {
            trail.leave(at("a.md", i));
        }
        assert_eq!(trail.back.len(), LIMIT);
        assert_eq!(trail.back[0].caret, 5);
    }
}
