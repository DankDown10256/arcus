//! The tab shown after the selected one closes, ported from CraCore's CloseSuccessor.
//!
//! A Today tab first hands over by its links: to the first tab a link in it opened, else to the tab whose
//! link opened it. Otherwise the window goes back through the tabs it showed before, newest first, to one
//! that still has a page in the same space. Failing that, a Today tab hands over to its neighbour, the one
//! above first, and a pinned tab or favorite to nothing.

use crate::Id;

/// `list` is the Today tabs shown as rows, top to bottom, `closing` among them. Empty for a pinned tab.
pub fn next(closing: Id, opened: &[Id], opened_from: Option<Id>, shown_before: &[Id], counts: impl Fn(Id) -> bool, list: &[Id]) -> Option<Id> {
    let by_link = opened.iter().copied().chain(opened_from).find(|&id| id != closing && list.contains(&id) && counts(id));
    if by_link.is_some() {
        return by_link;
    }
    let back = shown_before.iter().copied().find(|&id| id != closing && counts(id));
    if back.is_some() {
        return back;
    }
    let at = list.iter().position(|&id| id == closing)?;
    if at > 0 { Some(list[at - 1]) } else { list.get(at + 1).copied() }
}

/// What closing a pinned tab or favorite does. None of them leave the sidebar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinnedClose {
    /// A silent favorite: deselected, its page left running.
    KeepPage,
    /// A silent favorite away from its pinned page: taken back there in the background.
    GoHome,
    /// Unloaded back to its pinned page.
    Unload,
}

pub fn pinned_close(is_favorite: bool, audible: bool, away_from_home: bool) -> PinnedClose {
    match (is_favorite && !audible, away_from_home) {
        (false, _) => PinnedClose::Unload,
        (true, true) => PinnedClose::GoHome,
        (true, false) => PinnedClose::KeepPage,
    }
}

/// The tabs the window showed before the one on screen, newest first, each once. Not saved: after a relaunch
/// none of them has a page.
#[derive(Clone, Debug, Default)]
pub struct ShownTabs {
    newest_first: Vec<Id>,
}

impl ShownTabs {
    const LIMIT: usize = 50;

    pub fn left(&mut self, id: Id) {
        self.newest_first.retain(|&other| other != id);
        self.newest_first.insert(0, id);
        self.newest_first.truncate(Self::LIMIT);
    }

    pub fn newest_first(&self) -> &[Id] {
        &self.newest_first
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids<const N: usize>() -> [Id; N] {
        std::array::from_fn(|_| Id::new())
    }

    #[test]
    fn links_come_first() {
        let [a, b, c] = ids();
        assert_eq!(next(a, &[c], Some(b), &[b], |_| true, &[a, b, c]), Some(c));
        assert_eq!(next(a, &[], Some(c), &[b], |_| true, &[a, b, c]), Some(c));
        // Opened from a pinned tab, which is no row of Today: that link doesn't count.
        assert_eq!(next(a, &[], Some(c), &[b], |_| true, &[a, b]), Some(b));
    }

    #[test]
    fn then_back_then_a_neighbour() {
        let [a, b, c] = ids();
        assert_eq!(next(b, &[], None, &[a, c], |id| id == c, &[a, b, c]), Some(c));
        assert_eq!(next(b, &[], None, &[], |_| true, &[a, b, c]), Some(a));
        assert_eq!(next(a, &[], None, &[], |_| true, &[a, b, c]), Some(b));
        assert_eq!(next(a, &[], None, &[], |_| true, &[a]), None);
        assert_eq!(next(a, &[], None, &[], |_| true, &[]), None);
    }

    #[test]
    fn closing_a_pinned_tab() {
        assert_eq!(pinned_close(false, false, true), PinnedClose::Unload);
        assert_eq!(pinned_close(true, true, false), PinnedClose::Unload);
        assert_eq!(pinned_close(true, false, true), PinnedClose::GoHome);
        assert_eq!(pinned_close(true, false, false), PinnedClose::KeepPage);
    }

    #[test]
    fn each_shown_tab_is_kept_once() {
        let [a, b] = ids();
        let mut shown = ShownTabs::default();
        shown.left(a);
        shown.left(b);
        shown.left(a);
        assert_eq!(shown.newest_first(), [a, b]);
    }
}
