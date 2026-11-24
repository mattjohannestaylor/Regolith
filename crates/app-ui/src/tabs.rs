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
        TabList {
            tabs: Vec::new(),
            active: None,
            closed: Vec::new(),
            next: 1,
        }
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
        self.tabs
            .iter_mut()
            .find(|t| t.id == id)
            .map(|t| &mut t.payload)
    }

    /// The payload of a tab, if it is open.
    pub fn get(&self, id: TabId) -> Option<&P> {
        self.tabs.iter().find(|t| t.id == id).map(|t| &t.payload)
    }

    /// The payload of a tab, mutably, if it is open.
    pub fn get_mut(&mut self, id: TabId) -> Option<&mut P> {
        self.tabs
            .iter_mut()
            .find(|t| t.id == id)
            .map(|t| &mut t.payload)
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

    /// Move every tab of `other` to the end of this list, in order, and leave `other` empty (closing a split joins the
    /// panes, REQ-WIN-5). The tab that was active in `other` is active here afterwards, so the user stays on what they
    /// were looking at; with no tabs in `other`, nothing changes. Tab ids are new in this list. Returns the new id of
    /// the tab that was active in `other`.
    pub fn merge_from(&mut self, other: &mut TabList<P>) -> Option<TabId> {
        let active = other.active().map(|t| t.id);
        let ids: Vec<TabId> = other.tabs().iter().map(|t| t.id).collect();
        let mut keep = None;
        for id in ids {
            if let Some(tab) = other.take(id) {
                let new_id = self.adopt(tab.payload);
                if Some(id) == active {
                    keep = Some(new_id);
                }
            }
        }
        if let Some(id) = keep {
            self.activate(id);
        }
        keep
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
            self.active = self
                .tabs
                .get(index)
                .or_else(|| index.checked_sub(1).and_then(|i| self.tabs.get(i)))
                .map(|t| t.id);
        }
        Some(tab)
    }
}

/// Whether releasing a dragged tab at `(x, y)` tears it off into a window of its own (REQ-WIN-5): the pointer is
/// outside the window by more than `margin`, or well below the tab bar (`bar_height` plus `margin`). Reordering inside
/// the bar, or a plain click, never tears a tab off. All values are logical pixels.
pub fn is_tear_off(x: f32, y: f32, width: f32, height: f32, bar_height: f32, margin: f32) -> bool {
    x < -margin
        || y < -margin
        || x > width + margin
        || y > height + margin
        || y > bar_height + margin
}

/// Whether a tab drag that started at `start` and ended at `end` tears the tab off. The tab strip itself sits
/// below `is_tear_off`'s bar threshold, so the release point alone cannot distinguish a click from a drag
/// (D180 audit): a plain click must switch tabs, not open a second window.
pub fn should_tear_off(
    start: (f32, f32),
    end: (f32, f32),
    width: f32,
    height: f32,
    bar_height: f32,
    margin: f32,
    moved_threshold: f32,
) -> bool {
    let moved =
        (end.0 - start.0).abs() > moved_threshold || (end.1 - start.1).abs() > moved_threshold;
    moved && is_tear_off(end.0, end.1, width, height, bar_height, margin)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &TabList<&'static str>) -> Vec<&'static str> {
        list.tabs().iter().map(|t| t.payload).collect()
    }

    #[test]
    fn a_click_on_a_tab_title_does_not_tear_it_off_but_a_drag_does() {
        // The strip is at y=169 in a 1280x720 window, below the old threshold by itself (D180 audit).
        let start = (300.0, 169.0);
        assert!(!should_tear_off(
            start, start, 1280.0, 720.0, 36.0, 100.0, 8.0
        ));
        assert!(!should_tear_off(
            start,
            (304.0, 171.0),
            1280.0,
            720.0,
            36.0,
            100.0,
            8.0
        ));
        assert!(should_tear_off(
            start,
            (700.0, 500.0),
            1280.0,
            720.0,
            36.0,
            100.0,
            8.0
        ));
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
        assert_eq!(
            list.active().map(|t| t.id),
            Some(c),
            "the right neighbour takes over"
        );
        assert!(list.close(c));
        assert_eq!(
            list.active().map(|t| t.id),
            Some(a),
            "with no tab to the right, the left one does"
        );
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
        assert_eq!(
            names(&list),
            vec!["b", "c"],
            "the last closed tab comes back, at the end"
        );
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
        assert_eq!(
            list.closed_count(),
            REOPEN_LIMIT,
            "the oldest closed tabs are dropped"
        );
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

    #[test]
    fn merge_from_joins_in_order_and_keeps_the_other_panes_active_tab() {
        let mut a = TabList::new();
        a.open("a1");
        let a2 = a.open("a2");
        a.activate(a2);
        let mut b = TabList::new();
        b.open("b1");
        let b2 = b.open("b2");
        b.open("b3");
        b.activate(b2);
        let kept = a.merge_from(&mut b).expect("an active tab");
        assert_eq!(names(&a), ["a1", "a2", "b1", "b2", "b3"]);
        assert!(b.is_empty());
        assert_eq!(a.active().map(|t| t.id), Some(kept));
        assert_eq!(a.active().map(|t| t.payload), Some("b2"));
    }

    #[test]
    fn merging_an_empty_list_changes_nothing() {
        let mut a = TabList::new();
        let a1 = a.open("a1");
        let mut b: TabList<&'static str> = TabList::new();
        assert_eq!(a.merge_from(&mut b), None);
        assert_eq!(a.active().map(|t| t.id), Some(a1));
        assert_eq!(names(&a), ["a1"]);
    }

    #[test]
    fn a_tab_tears_off_only_when_dragged_clear_of_the_bar_or_the_window() {
        // A 1000 x 700 window, a 36 px tab bar, a 100 px margin.
        let t = |x: f32, y: f32| is_tear_off(x, y, 1000.0, 700.0, 36.0, 100.0);
        assert!(!t(200.0, 10.0), "a click or a drag along the bar");
        assert!(!t(900.0, 130.0), "just below the bar, inside the margin");
        assert!(t(500.0, 300.0), "dragged down into the page");
        assert!(t(-150.0, 10.0), "dragged out of the left edge");
        assert!(t(1200.0, 10.0), "dragged out of the right edge");
        assert!(t(500.0, -150.0), "dragged above the window");
    }
}
