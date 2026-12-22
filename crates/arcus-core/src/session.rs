//! `arcus-session.json`: what the window looked like. It has its own file because the Mac's `windows.json`
//! holds several windows, screens and frames that this port can't write back faithfully.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::Id;

pub const SIDEBAR_MIN_WIDTH: i32 = 164;
pub const SIDEBAR_MAX_WIDTH: i32 = 500;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Session {
    pub focused_space: Option<Id>,
    pub selected_tabs: BTreeMap<Id, Id>,
    pub expanded_folders: BTreeSet<Id>,
    /// Beside the page. Read it through `sidebar`.
    pub sidebar_visible: bool,
    /// While it isn't beside the page, the mouse brings it out.
    pub sidebar_on_hover: bool,
    pub sidebar_width: i32,
    pub window_width: i32,
    pub window_height: i32,
    pub maximized: bool,
    /// Chromium is told to keep its key in GNOME Keyring. Otherwise it picks a place by the desktop.
    pub gnome_keyring: bool,
}

/// What the file says of the keyring, needed before Chromium starts. The rest of the file waits until Chromium
/// has made sure that this is the only Arcus. No file, or a broken one, is a no.
pub fn wants_gnome_keyring(file: &[u8]) -> bool {
    serde_json::from_slice::<Session>(file).is_ok_and(|session| session.gnome_keyring)
}

impl Default for Session {
    fn default() -> Self {
        Session {
            focused_space: None,
            selected_tabs: BTreeMap::new(),
            expanded_folders: BTreeSet::new(),
            sidebar_visible: true,
            sidebar_on_hover: false,
            sidebar_width: 260,
            window_width: 1280,
            window_height: 820,
            maximized: false,
            gnome_keyring: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SidebarMode {
    /// Always there, beside the page.
    Shown,
    Hidden,
    /// Over the page, while the mouse is at the window's left edge or on it.
    OnHover,
}

impl Session {
    pub fn sidebar(&self) -> SidebarMode {
        match (self.sidebar_visible, self.sidebar_on_hover) {
            (true, _) => SidebarMode::Shown,
            (false, true) => SidebarMode::OnHover,
            (false, false) => SidebarMode::Hidden,
        }
    }

    pub fn set_sidebar(&mut self, mode: SidebarMode) {
        self.sidebar_visible = mode == SidebarMode::Shown;
        self.sidebar_on_hover = mode == SidebarMode::OnHover;
    }

    /// Hides a sidebar that is beside the page, and brings it back there from anywhere else.
    pub fn toggle_sidebar(&mut self) {
        self.set_sidebar(if self.sidebar() == SidebarMode::Shown { SidebarMode::Hidden } else { SidebarMode::Shown });
    }

    pub fn toggle_sidebar_on_hover(&mut self) {
        self.set_sidebar(if self.sidebar() == SidebarMode::OnHover { SidebarMode::Shown } else { SidebarMode::OnHover });
    }
}

/// How far inside the window the sidebar rests when it is over the page.
pub const FLOATING_MARGIN: f32 = 5.;
/// The strip at the window's edge that brings it out: the whole margin left of the page.
const REVEAL_INSIDE: f32 = 10.;
const REVEAL_OUTSIDE: f32 = 4.;
/// How far past the sidebar the mouse can stray before it goes.
const LEAVE_SLACK: f32 = 16.;

/// Whether the mouse, `x` from the window's left edge, has the sidebar out over the page. `out` is how it is now.
pub fn floating_sidebar_is_out(out: bool, x: f32, sidebar_width: i32) -> bool {
    if out { x <= FLOATING_MARGIN + sidebar_width as f32 + LEAVE_SLACK } else { (-REVEAL_OUTSIDE..=REVEAL_INSIDE).contains(&x) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_two_shortcuts_reach_every_mode() {
        let mut session = Session::default();
        assert_eq!(session.sidebar(), SidebarMode::Shown);
        session.toggle_sidebar();
        assert_eq!(session.sidebar(), SidebarMode::Hidden);
        session.toggle_sidebar_on_hover();
        assert_eq!(session.sidebar(), SidebarMode::OnHover);
        session.toggle_sidebar();
        assert_eq!(session.sidebar(), SidebarMode::Shown);
        session.toggle_sidebar_on_hover();
        assert_eq!(session.sidebar(), SidebarMode::OnHover);
        session.toggle_sidebar_on_hover();
        assert_eq!(session.sidebar(), SidebarMode::Shown);
        // Hiding it for good forgets the hover.
        session.toggle_sidebar();
        assert_eq!(session.sidebar(), SidebarMode::Hidden);
    }

    #[test]
    fn a_session_from_before_the_hover_mode_loads_as_it_was() {
        let session: Session = serde_json::from_str(r#"{"sidebarVisible":false}"#).unwrap();
        assert_eq!(session.sidebar(), SidebarMode::Hidden);
    }

    #[test]
    fn the_keyring_is_only_asked_for_when_the_file_says_so() {
        let session = Session { gnome_keyring: true, ..Session::default() };
        assert!(wants_gnome_keyring(&serde_json::to_vec(&session).unwrap()));
        assert!(!wants_gnome_keyring(b"{}"));
        assert!(!wants_gnome_keyring(b""));
        assert!(!wants_gnome_keyring(b"{\"gnomeKeyring\": tr"));
    }

    #[test]
    fn the_edge_brings_the_sidebar_out_and_it_stays_under_the_mouse() {
        assert!(floating_sidebar_is_out(false, 0., 260));
        assert!(floating_sidebar_is_out(false, 10., 260));
        assert!(!floating_sidebar_is_out(false, 11., 260));
        assert!(!floating_sidebar_is_out(false, -8., 260));
        assert!(floating_sidebar_is_out(true, 200., 260));
        assert!(floating_sidebar_is_out(true, 281., 260));
        assert!(!floating_sidebar_is_out(true, 282., 260));
    }
}
