//! The commands: their names, and their default shortcuts outside the Mac. ⌘ became Ctrl, and where that
//! met a Linux or Windows habit (Alt+Left for Back, F5, F11) the habit is there too.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    NewTab,
    OpenCommandBar,
    CloseTab,
    ReopenClosedTab,
    CopyUrl,
    Find,
    FindNext,
    FindPrevious,
    ToggleSidebar,
    ToggleSidebarOnHover,
    Reload,
    HardReload,
    Stop,
    GoBack,
    GoForward,
    ZoomIn,
    ZoomOut,
    ResetZoom,
    DevTools,
    Fullscreen,
    PinTab,
    FavoriteTab,
    RenameTab,
    DuplicateTab,
    ResetTab,
    MuteTab,
    NextTab,
    PreviousTab,
    RecentTab,
    ClearToday,
    NewFolder,
    NewSpace,
    RenameSpace,
    NextTheme,
    DeleteSpace,
    NextSpace,
    PreviousSpace,
    GnomeKeyring,
    Quit,
}

pub struct ActionInfo {
    pub action: Action,
    /// The Mac app's id for the command, so `keybindings.json` can be read here one day.
    pub id: &'static str,
    pub name: &'static str,
    /// Modifiers then the key, joined by hyphens: `ctrl-shift-t`. A symbol is written as itself, without the
    /// Shift it may take to type it.
    pub shortcuts: &'static [&'static str],
    pub in_command_bar: bool,
}

const fn info(action: Action, id: &'static str, name: &'static str, shortcuts: &'static [&'static str], in_command_bar: bool) -> ActionInfo {
    ActionInfo { action, id, name, shortcuts, in_command_bar }
}

pub const ALL: &[ActionInfo] = &[
    info(Action::NewTab, "newTab", "New Tab", &["ctrl-t"], false),
    info(Action::OpenCommandBar, "editURL", "Open Command Bar", &["ctrl-l"], false),
    info(Action::CloseTab, "closeTab", "Close Tab", &["ctrl-w"], true),
    info(Action::ReopenClosedTab, "reopenClosedTab", "Restore Last Closed Tab", &["ctrl-shift-t"], true),
    info(Action::CopyUrl, "copyURL", "Copy URL", &["ctrl-shift-c"], true),
    info(Action::Find, "find", "Find in Page", &["ctrl-f"], true),
    info(Action::FindNext, "findNext", "Find Next", &["ctrl-g"], false),
    info(Action::FindPrevious, "findPrevious", "Find Previous", &["ctrl-shift-g"], false),
    info(Action::ToggleSidebar, "toggleSidebar", "Show or Hide Sidebar", &["ctrl-s"], true),
    // Not a command of the Mac app, where a hidden sidebar always comes out at the edge.
    info(Action::ToggleSidebarOnHover, "toggleSidebarOnHover", "Show Sidebar Only on Hover", &["ctrl-shift-s"], true),
    info(Action::Reload, "reload", "Refresh the Page", &["ctrl-r", "f5"], true),
    info(Action::HardReload, "hardReload", "Force Refresh the Page", &["ctrl-shift-r", "ctrl-f5"], true),
    info(Action::Stop, "stop", "Stop Loading", &["ctrl-."], false),
    info(Action::GoBack, "goBack", "Go Back", &["alt-left", "ctrl-["], true),
    info(Action::GoForward, "goForward", "Go Forward", &["alt-right", "ctrl-]"], true),
    info(Action::ZoomIn, "zoomIn", "Zoom In", &["ctrl-=", "ctrl-+"], true),
    info(Action::ZoomOut, "zoomOut", "Zoom Out", &["ctrl--"], true),
    info(Action::ResetZoom, "resetZoom", "Zoom to Actual Size", &["ctrl-0"], true),
    info(Action::DevTools, "devTools", "Developer Tools", &["ctrl-shift-i", "f12"], true),
    info(Action::Fullscreen, "fullscreen", "Full Screen", &["f11"], true),
    info(Action::PinTab, "pinTab", "Pin/Unpin Tab", &["ctrl-d"], true),
    info(Action::FavoriteTab, "favoriteTab", "Add to Favorites", &[], true),
    info(Action::RenameTab, "renameTab", "Rename Tab", &["f2"], true),
    info(Action::DuplicateTab, "duplicateTab", "Duplicate Tab", &[], true),
    info(Action::ResetTab, "resetTab", "Reset Pinned Tab", &[], true),
    info(Action::MuteTab, "muteTab", "Mute/Unmute Tab", &[], true),
    info(Action::NextTab, "nextTab", "Next Tab", &["ctrl-pagedown", "ctrl-alt-down"], false),
    info(Action::PreviousTab, "previousTab", "Previous Tab", &["ctrl-pageup", "ctrl-alt-up"], false),
    info(Action::RecentTab, "recentTab", "Last Used Tab", &["ctrl-tab"], false),
    info(Action::ClearToday, "clearToday", "Clear Today", &["ctrl-shift-k"], true),
    info(Action::NewFolder, "newFolder", "New Folder", &[], true),
    info(Action::NewSpace, "newSpace", "New Space", &[], true),
    info(Action::RenameSpace, "renameSpace", "Rename Space", &[], true),
    info(Action::NextTheme, "nextTheme", "Next Space Theme", &[], true),
    info(Action::DeleteSpace, "deleteSpace", "Delete Space", &[], true),
    info(Action::NextSpace, "nextSpace", "Next Space", &["ctrl-alt-right"], false),
    info(Action::PreviousSpace, "previousSpace", "Previous Space", &["ctrl-alt-left"], false),
    // Not a command of the Mac app, which has the Mac's keychain.
    info(Action::GnomeKeyring, "gnomeKeyring", "Use GNOME Keyring", &[], true),
    info(Action::Quit, "quit", "Quit", &["ctrl-q"], true),
];

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn ids_and_shortcuts_are_unique() {
        let ids: HashSet<_> = ALL.iter().map(|info| info.id).collect();
        assert_eq!(ids.len(), ALL.len());
        let shortcuts: Vec<_> = ALL.iter().flat_map(|info| info.shortcuts).collect();
        assert_eq!(shortcuts.iter().collect::<HashSet<_>>().len(), shortcuts.len());
    }
}
