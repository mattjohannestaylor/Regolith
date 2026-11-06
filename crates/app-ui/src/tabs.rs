//! The tab list of one window (REQ-WIN-5, BV-2, D99): which tabs are open, which one is active, and the tabs that were
//! closed and can be reopened. Pure: the window keeps its per-tab state (editor, caret, scroll, dirty flag) in the
//! payload `P`, so this module knows nothing about the interface and is tested without it.
//!
//! Behaviour, in the order a person would notice it:
//! - A new tab is added at the end and becomes the active one.
//! - Closing the active tab activates the tab to its right, or the one to its left when it was the last.
//! - Closing a tab keeps it for "reopen closed tab" (most recent first, at most [`REOPEN_LIMIT`]).
//! - A tab can be taken out to move it to another window; a moved tab is not recorded as closed.

/// How many closed tabs "reopen closed tab" can bring back (BV-2).
pub const REOPEN_LIMIT: usize = 20;

/// The identity of a tab within one window. Never reused, so a stale id cannot pick up a different tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TabId(pub u64);

/// One open tab and what the window keeps for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Tab<P> {
    /// The tab's identity.
    pub id: TabId,
    /// The window's state for the tab.
    pub payload: P,
}

/// The open tabs of a window, the active one, and the closed ones.
#[derive(Clone, Debug)]
pub struct TabList<P> {
    tabs: Vec<Tab<P>>,
    active: Option<TabId>,
    closed: Vec<Tab<P>>,
    next: u64,
}

impl<P> Default for TabList<P> {
    fn default() -> Self {
        TabList { tabs: Vec::new(), active: None, closed: Vec::new(), next: 1 }
    }
}

impl<P> TabList<P> {
    /// An empty list with no tabs open.
    pub fn new() -> TabList<P> {
        TabList::default()
    }

    /// Open a tab at the end and make it active.
    pub fn open(&mut self, payload: P) -> TabId {
        let id = TabId(self.next);
        self.next += 1;
        self.tabs.push(Tab { id, payload });
        self.active = Some(id);
        id
    }

    /// Make a tab active. Returns false when no open tab has `id`.
    pub fn activate(&mut self, id: TabId) -> bool {
        if self.index_of(id).is_some() {
            self.active = Some(id);
            true
        } else {
            false
        }
    }

    /// The active tab, if any tab is open.
    pub fn active(&self) -> Option<&Tab<P>> {
        let id = self.active?;
        self.tabs.iter().find(|t| t.id == id)
    }

    /// The active tab's payload, mutably.
    pub fn active_mut(&mut self) -> Option<&mut P> {
        let id = self.active?;
        self.tabs.iter_mut().find(|t| t.id == id).map(|t| &mut t.payload)
    }

    /// The payload of a tab, if it is open.
    pub fn get(&self, id: TabId) -> Option<&P> {
        self.tabs.iter().find(|t| t.id == id).map(|t| &t.payload)
    }

    /// The payload of a tab, mutably, if it is open.
    pub fn get_mut(&mut self, id: TabId) -> Option<&mut P> {
        self.tabs.iter_mut().find(|t| t.id == id).map(|t| &mut t.payload)
    }

    /// The open tabs, in tab-bar order.
    pub fn tabs(&self) -> &[Tab<P>] {
        &self.tabs
    }

    /// The open tabs, mutably. The window uses this to find the tab whose editor raised an event.
    pub fn tabs_mut(&mut self) -> &mut [Tab<P>] {
        &mut self.tabs
    }

    /// The number of open tabs.
    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    /// Whether no tab is open.
    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    /// The position of an open tab in the tab bar.
    pub fn index_of(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    /// Close a tab: it is recorded for reopening and the active tab moves to a neighbour. Returns false when no open
    /// tab has `id`. The window reads the tab's payload before closing it if it needs to release anything.
    pub fn close(&mut self, id: TabId) -> bool {
        let Some(tab) = self.remove_open(id) else {
            return false;
        };
        self.closed.push(tab);
        if self.closed.len() > REOPEN_LIMIT {
            self.closed.remove(0);
        }
        true
    }

    /// Take a tab out of this window, to move it to another window. It is not recorded as closed. Returns the tab
    /// with its identity, so the receiving window can keep it, or `None` when no open tab has `id`.
    pub fn take(&mut self, id: TabId) -> Option<Tab<P>> {
        self.remove_open(id)
    }

    /// Put a payload taken from another window at the end, and make it active. The tab gets a new identity in this
    /// window, so ids stay unique here.
    pub fn adopt(&mut self, payload: P) -> TabId {
        self.open(payload)
    }

    /// Reopen the most recently closed tab, at the end, and make it active. Returns its id, or `None` when no tab was
    /// closed.
    pub fn reopen_closed(&mut self) -> Option<TabId> {
        let mut tab = self.closed.pop()?;
        tab.id = TabId(self.next);
        self.next += 1;
        let id = tab.id;
        self.tabs.push(tab);
        self.active = Some(id);
        Some(id)
    }

    /// How many closed tabs can be reopened.
    pub fn closed_count(&self) -> usize {
        self.closed.len()
    }

    /// Move an open tab to a position in the tab bar (0 is the first). Returns false when no open tab has `id`.
    /// A position past the end puts the tab last.
    pub fn move_to(&mut self, id: TabId, position: usize) -> bool {
        let Some(from) = self.index_of(id) else {
            return false;
        };
        let tab = self.tabs.remove(from);
        let to = position.min(self.tabs.len());
        self.tabs.insert(to, tab);
        true
    }

    fn remove_open(&mut self, id: TabId) -> Option<Tab<P>> {
        let index = self.index_of(id)?;
        let tab = self.tabs.remove(index);
        if self.active == Some(id) {
            // The tab that now sits where the closed one was is the right neighbour; past the end, the left one.
            self.active = self.tabs.get(index).or_else(|| index.checked_sub(1).and_then(|i| self.tabs.get(i))).map(|t| t.id);
        }
        Some(tab)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &TabList<&'static str>) -> Vec<&'static str> {
        list.tabs().iter().map(|t| t.payload).collect()
    }

    #[test]
    fn a_new_tab_goes_last_and_becomes_active() {
        let mut list = TabList::new();
        let a = list.open("a");
        let b = list.open("b");
        assert_eq!(names(&list), vec!["a", "b"]);
        assert_eq!(list.active().map(|t| t.id), Some(b));
        assert!(list.activate(a));
        assert_eq!(list.active().map(|t| t.id), Some(a));
    }

    #[test]
    fn activating_a_tab_that_is_not_open_does_nothing() {
        let mut list = TabList::new();
        let a = list.open("a");
        assert!(list.close(a));
        assert!(!list.activate(a), "a closed tab is not open");
        assert!(list.active().is_none());
    }

    #[test]
    fn closing_the_active_tab_moves_to_the_right_neighbour_then_the_left() {
        let mut list = TabList::new();
        let a = list.open("a");
        let b = list.open("b");
        let c = list.open("c");
        assert!(list.activate(b));
        assert!(list.close(b));
        assert_eq!(list.active().map(|t| t.id), Some(c), "the right neighbour takes over");
        assert!(list.close(c));
        assert_eq!(list.active().map(|t| t.id), Some(a), "with no tab to the right, the left one does");
    }

    #[test]
    fn closing_a_background_tab_keeps_the_active_one() {
        let mut list = TabList::new();
        let a = list.open("a");
        let b = list.open("b");
        assert!(list.close(a));
        assert_eq!(list.active().map(|t| t.id), Some(b));
        assert_eq!(names(&list), vec!["b"]);
    }

    #[test]
    fn closing_the_last_tab_leaves_no_active_tab() {
        let mut list = TabList::new();
        let a = list.open("a");
        assert!(list.close(a));
        assert!(list.is_empty());
        assert!(list.active().is_none());
        assert!(!list.close(a), "closing twice does nothing");
    }

    #[test]
    fn reopen_brings_back_the_most_recent_closed_tab_at_the_end() {
        let mut list = TabList::new();
        let a = list.open("a");
        let _b = list.open("b");
        let c = list.open("c");
        assert!(list.close(a));
        assert!(list.close(c));
        let reopened = list.reopen_closed().expect("a tab was closed");
        assert_eq!(names(&list), vec!["b", "c"], "the last closed tab comes back, at the end");
        assert_eq!(list.active().map(|t| t.id), Some(reopened));
        assert_eq!(list.closed_count(), 1);
        let again = list.reopen_closed().expect("the other one");
        assert_eq!(names(&list), vec!["b", "c", "a"]);
        assert_eq!(list.active().map(|t| t.id), Some(again));
        assert!(list.reopen_closed().is_none());
    }

    #[test]
    fn a_reopened_tab_has_a_new_id_so_the_old_one_is_stale() {
        let mut list = TabList::new();
        let a = list.open("a");
        assert!(list.close(a));
        let back = list.reopen_closed().expect("reopened");
        assert_ne!(back, a);
        assert!(!list.activate(a), "the old id no longer names a tab");
    }

    #[test]
    fn only_the_most_recent_closed_tabs_are_kept() {
        let mut list = TabList::new();
        let mut ids = Vec::new();
        for i in 0..REOPEN_LIMIT + 3 {
            ids.push(list.open(if i % 2 == 0 { "even" } else { "odd" }));
        }
        for id in &ids {
            assert!(list.close(*id));
        }
        assert_eq!(list.closed_count(), REOPEN_LIMIT, "the oldest closed tabs are dropped");
    }

    #[test]
    fn a_moved_tab_is_not_recorded_as_closed_and_keeps_its_payload() {
        let mut here = TabList::new();
        let _a = here.open("a");
        let b = here.open("b");
        let taken = here.take(b).expect("open");
        assert_eq!(taken.payload, "b");
        assert_eq!(here.closed_count(), 0, "moving is not closing");
        let mut there: TabList<&'static str> = TabList::new();
        let new_id = there.adopt(taken.payload);
        assert_eq!(there.active().map(|t| t.id), Some(new_id));
        assert_eq!(names(&there), vec!["b"]);
    }

    #[test]
    fn a_tab_moves_to_a_position_and_past_the_end_goes_last() {
        let mut list = TabList::new();
        let a = list.open("a");
        let _b = list.open("b");
        let c = list.open("c");
        assert!(list.move_to(c, 0));
        assert_eq!(names(&list), vec!["c", "a", "b"]);
        assert!(list.move_to(c, 99));
        assert_eq!(names(&list), vec!["a", "b", "c"]);
        assert!(list.move_to(a, 2));
        assert_eq!(names(&list), vec!["b", "c", "a"]);
    }

    #[test]
    fn moving_a_tab_that_is_not_open_does_nothing() {
        let mut list: TabList<&str> = TabList::new();
        assert!(!list.move_to(TabId(42), 0));
    }

    #[test]
    fn the_payload_of_a_tab_can_be_changed_through_the_list() {
        let mut list = TabList::new();
        let a = list.open(1u32);
        *list.active_mut().expect("active") += 5;
        *list.get_mut(a).expect("open") += 1;
        assert_eq!(list.get(a), Some(&7));
    }
}
