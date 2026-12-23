//! The sidebar in memory: the item tree, the spaces, the archive and what is selected. Every edit goes
//! through here and marks the files it touched in `dirty`. The shell owns the pages and the saving.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use crate::{
    Id, Timestamp,
    archive::{self, ArchivedItem, reason},
    bookmarks::Bookmark,
    close_successor::{self, PinnedClose, ShownTabs},
    language::t,
    model::{ContainerKind, Extra, SidebarDocument, SidebarItem, Space},
    session::Session,
    settings::Settings,
    theme::SpaceTheme,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Favorites,
    Pinned,
    Today,
}

/// How a new tab comes up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// Asked for in the command bar or by another program.
    Foreground,
    /// Opened by a link in `source`.
    FromLink { source: Id, background: bool },
}

/// A line of the pinned or Today list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: Id,
    pub depth: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closed {
    Nothing,
    /// The tab left the sidebar for the archive.
    Archived,
    /// It is pinned or a favorite and stays: this is what happens to its page.
    Pinned(PinnedClose),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dirty {
    pub sidebar: bool,
    pub archive: bool,
    pub session: bool,
}

pub struct Store {
    version: i64,
    document_extra: Extra,
    items: BTreeMap<Id, SidebarItem>,
    /// In dock order.
    spaces: Vec<Space>,
    /// Spaces of the Mac's Blank Windows: carried along, never shown.
    parked_spaces: Vec<Space>,
    archive: Vec<ArchivedItem>,
    session: Session,
    settings: Settings,
    shown: ShownTabs,
    /// Favorites that were closed and whose page still runs. A close never goes back to one.
    closed_favorites: HashSet<Id>,
    pub dirty: Dirty,
}

impl Store {
    pub fn new(document: SidebarDocument, archive: Vec<ArchivedItem>, session: Session, settings: Settings, now: Timestamp) -> Self {
        let (parked_spaces, mut spaces): (Vec<_>, Vec<_>) =
            document.spaces.into_iter().partition(|space| space.extra.contains_key("standaloneWindowID"));
        let place = |space: &Space| document.space_order.iter().position(|&id| id == space.id).unwrap_or(usize::MAX);
        spaces.sort_by_key(place);
        let mut store = Store {
            version: document.version,
            document_extra: document.extra,
            items: document.items.into_iter().map(|item| (item.id, item)).collect(),
            spaces,
            parked_spaces,
            archive,
            session,
            settings,
            shown: ShownTabs::default(),
            closed_favorites: HashSet::new(),
            dirty: Dirty::default(),
        };
        if store.spaces.is_empty() {
            store.insert_space(Space::new("Personal", "🌱", SpaceTheme::first_space(), now), now);
        }
        store.repair(document.favorites_container_id, now);
        store
    }

    // Loading and saving

    pub fn document(&self) -> SidebarDocument {
        SidebarDocument {
            version: self.version,
            space_order: self.spaces.iter().map(|space| space.id).collect(),
            spaces: self.spaces.iter().chain(&self.parked_spaces).cloned().collect(),
            favorites_container_id: None,
            items: self.items.values().cloned().collect(),
            extra: self.document_extra.clone(),
        }
    }

    pub fn archive(&self) -> &[ArchivedItem] {
        &self.archive
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    pub fn update_session(&mut self, change: impl FnOnce(&mut Session)) {
        change(&mut self.session);
        self.dirty.session = true;
    }

    /// Puts right what an older version, a crash or a hand edit left wrong, so every walk up the tree ends at
    /// a container and nothing is lost from view.
    fn repair(&mut self, shared_favorites: Option<Id>, now: Timestamp) {
        for item in self.items.values_mut() {
            item.normalize();
        }
        for entry in &mut self.archive {
            entry.item.normalize();
        }

        let containers: Vec<_> = self
            .spaces
            .iter()
            .chain(&self.parked_spaces)
            .flat_map(|space| {
                let space_id = space.id;
                [
                    (space.favorites_container_id, ContainerKind::Favorites { space_id }),
                    (space.pinned_container_id, ContainerKind::Pinned { space_id }),
                    (space.today_container_id, ContainerKind::Today { space_id }),
                ]
            })
            .collect();
        for (id, kind) in &containers {
            self.items.entry(*id).or_insert_with(|| SidebarItem::new_container(*kind, *id, now));
        }

        // One list of favorites for every space, from before each had its own: the first space takes it.
        if let Some(shared) = shared_favorites
            && !containers.iter().any(|(id, _)| *id == shared)
            && let Some(list) = self.items.remove(&shared)
        {
            let home = self.spaces[0].favorites_container_id;
            for &child in &list.children {
                if let Some(item) = self.items.get_mut(&child) {
                    item.parent_id = Some(home);
                }
            }
            if let Some(favorites) = self.items.get_mut(&home) {
                favorites.children.extend(list.children);
            }
        }

        // Each item is listed once, by the parent it names when that parent lists it.
        let mut owners: BTreeMap<Id, Id> = BTreeMap::new();
        for (&parent, item) in &self.items {
            for child in &item.children {
                match self.items.get(child) {
                    Some(it) if it.container().is_none() && *child != parent => {
                        if it.parent_id == Some(parent) || !owners.contains_key(child) {
                            owners.insert(*child, parent);
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut listed = BTreeSet::new();
        for (&parent, item) in &mut self.items {
            item.children.retain(|child| owners.get(child) == Some(&parent) && listed.insert(*child));
            item.parent_id = match owners.get(&parent) {
                Some(&owner) => Some(owner),
                None => item.parent_id,
            };
        }

        // What hangs under nothing, or under itself, goes to the parent it names or to Today.
        let today = self.spaces[0].today_container_id;
        for id in self.items.keys().copied().collect::<Vec<_>>() {
            if self.root(id).is_some() {
                continue;
            }
            let top = self.top_of(id);
            let named = self.items[&top].parent_id.filter(|&parent| {
                !owners.contains_key(&top) && self.root(parent).is_some() && self.items.get(&parent).is_some_and(|item| !item.is_tab())
            });
            self.unlist(top);
            self.list(top, named.unwrap_or(today), None);
        }

        let selected = std::mem::take(&mut self.session.selected_tabs);
        self.session.selected_tabs = selected
            .into_iter()
            .filter(|&(space, tab)| self.space(space).is_some_and(|space| self.is_in_space(tab, space)) && self.is_tab(tab))
            .collect();
        if self.session.focused_space.is_none_or(|id| self.space(id).is_none()) {
            self.session.focused_space = Some(self.spaces[0].id);
        }
    }

    // Reading

    pub fn item(&self, id: Id) -> Option<&SidebarItem> {
        self.items.get(&id)
    }

    fn is_tab(&self, id: Id) -> bool {
        self.item(id).is_some_and(SidebarItem::is_tab)
    }

    pub fn spaces(&self) -> &[Space] {
        &self.spaces
    }

    pub fn space(&self, id: Id) -> Option<&Space> {
        self.spaces.iter().find(|space| space.id == id)
    }

    /// There is always at least one space, and always one in front.
    pub fn focused_space(&self) -> &Space {
        self.session.focused_space.and_then(|id| self.space(id)).unwrap_or(&self.spaces[0])
    }

    pub fn selected(&self) -> Option<Id> {
        self.session.selected_tabs.get(&self.focused_space().id).copied()
    }

    pub fn shown_before(&self) -> &[Id] {
        self.shown.newest_first()
    }

    /// The container `id` hangs under, or None when it hangs under nothing or inside itself.
    fn root(&self, id: Id) -> Option<Id> {
        let top = self.top_of(id);
        self.items.get(&top)?.container().map(|_| top)
    }

    /// The last item on the way up from `id`. In a loop, some item of the loop.
    fn top_of(&self, id: Id) -> Id {
        let mut at = id;
        for _ in 0..self.items.len() {
            match self.items.get(&at).and_then(|item| item.parent_id) {
                Some(parent) if self.items.contains_key(&parent) => at = parent,
                _ => break,
            }
        }
        at
    }

    pub fn section(&self, id: Id) -> Option<Section> {
        self.root(id).and_then(|root| self.items[&root].container()).map(|kind| match kind {
            ContainerKind::Favorites { .. } => Section::Favorites,
            ContainerKind::Pinned { .. } => Section::Pinned,
            ContainerKind::Today { .. } => Section::Today,
        })
    }

    fn is_in_space(&self, id: Id, space: &Space) -> bool {
        self.root(id).is_some_and(|root| space.containers().contains(&root))
    }

    /// The space `id` is in. Spaces can share a list of favorites: then the one in front, when it is one of them.
    pub fn space_of(&self, id: Id) -> Option<&Space> {
        std::iter::once(self.focused_space()).chain(&self.spaces).find(|space| self.is_in_space(id, space))
    }

    /// The lines of a list: a closed folder's contents are left out, and a split's panes stand on their own.
    pub fn rows(&self, container: Id) -> Vec<Row> {
        let mut rows = Vec::new();
        self.collect_rows(container, 0, &mut rows);
        rows
    }

    fn collect_rows(&self, parent: Id, depth: usize, rows: &mut Vec<Row>) {
        let Some(parent) = self.item(parent) else { return };
        for &id in &parent.children {
            let Some(item) = self.item(id) else { continue };
            if item.is_split() {
                self.collect_rows(id, depth, rows);
                continue;
            }
            rows.push(Row { id, depth });
            if item.is_folder() && self.is_expanded(id) {
                self.collect_rows(id, depth + 1, rows);
            }
        }
    }

    pub fn is_expanded(&self, folder: Id) -> bool {
        self.session.expanded_folders.contains(&folder)
    }

    fn row_tabs(&self, container: Id) -> Vec<Id> {
        self.rows(container).into_iter().map(|row| row.id).filter(|&id| self.is_tab(id)).collect()
    }

    /// Every tab under `parent`, in sidebar order, `parent` itself when it is one.
    pub fn tabs_under(&self, parent: Id) -> Vec<Id> {
        let Some(item) = self.item(parent) else { return Vec::new() };
        if item.is_tab() { vec![parent] } else { item.children.iter().flat_map(|&child| self.tabs_under(child)).collect() }
    }

    pub fn tabs_in_focused_space(&self) -> Vec<Id> {
        self.focused_space().containers().into_iter().flat_map(|container| self.tabs_under(container)).collect()
    }

    /// The tabs a person can see and step through: favorites, then pinned, then Today.
    pub fn tabs_on_screen(&self) -> Vec<Id> {
        self.focused_space().containers().into_iter().flat_map(|container| self.row_tabs(container)).collect()
    }

    // Selecting

    pub fn select(&mut self, id: Id, now: Timestamp) {
        let Some(space) = self.space_of(id).map(|space| space.id).filter(|_| self.is_tab(id)) else { return };
        let before = self.selected().filter(|&before| before != id);
        if let Some(before) = before {
            self.shown.left(before);
        }
        self.session.focused_space = Some(space);
        self.session.selected_tabs.insert(space, id);
        self.closed_favorites.remove(&id);
        let mut parent = self.items[&id].parent_id;
        while let Some(at) = parent.and_then(|parent| self.items.get(&parent)) {
            if at.is_folder() {
                self.session.expanded_folders.insert(at.id);
            }
            parent = at.parent_id;
        }
        // The tab left behind was in use until now.
        for tab in before.into_iter().chain([id]) {
            if let Some(tab) = self.items.get_mut(&tab).and_then(SidebarItem::tab_mut) {
                tab.time_last_active_at = Some(now);
            }
        }
        if let Some(item) = self.items.get_mut(&id) {
            item.is_unread = false;
        }
        self.dirty.session = true;
        self.dirty.sidebar = true;
    }

    pub fn focus_space(&mut self, id: Id) {
        if self.space(id).is_none() || self.focused_space().id == id {
            return;
        }
        if let Some(before) = self.selected() {
            self.shown.left(before);
        }
        self.session.focused_space = Some(id);
        self.dirty.session = true;
    }

    pub fn step_space(&mut self, forward: bool) {
        let here = self.focused_space().id;
        if let Some(next) = step(self.spaces.iter().map(|space| space.id), here, forward) {
            self.focus_space(next);
        }
    }

    pub fn step_tab(&mut self, forward: bool, now: Timestamp) {
        let tabs = self.tabs_on_screen();
        let next = match self.selected() {
            Some(here) if tabs.contains(&here) => step(tabs.into_iter(), here, forward),
            _ => tabs.first().copied(),
        };
        if let Some(next) = next {
            self.select(next, now);
        }
    }

    pub fn select_recent(&mut self, now: Timestamp) {
        let here = self.tabs_in_focused_space();
        let selected = self.selected();
        if let Some(id) = self.shown_before().iter().copied().find(|id| Some(*id) != selected && here.contains(id)) {
            self.select(id, now);
        }
    }

    pub fn toggle_folder(&mut self, id: Id) {
        if !self.session.expanded_folders.remove(&id) {
            self.session.expanded_folders.insert(id);
        }
        self.dirty.session = true;
    }

    // Opening and closing

    pub fn open_tab(&mut self, url: &str, placement: Placement, now: Timestamp) -> Id {
        let mut item = SidebarItem::new_tab(url, now);
        let id = item.id;
        let (source, background) = match placement {
            Placement::Foreground => (None, false),
            Placement::FromLink { source, background } => (Some(source), background),
        };
        if let Some(tab) = item.tab_mut() {
            tab.referrer_id = source;
            tab.time_last_active_at = Some(now);
        }
        let space = source.and_then(|source| self.space_of(source)).unwrap_or(self.focused_space());
        let today = space.today_container_id;
        let below_source = source.filter(|_| self.settings.background_tabs_below_current).and_then(|source| self.place_below(source, today));
        let index = match below_source {
            Some(index) => Some(index),
            None if self.settings.new_tabs_at_top => Some(0),
            None => None,
        };
        self.items.insert(id, item);
        self.list(id, today, index);
        self.dirty.sidebar = true;
        if !background {
            self.select(id, now);
        }
        id
    }

    /// Below `source` in Today and below the tabs its links opened just before, so they read in order.
    fn place_below(&self, source: Id, today: Id) -> Option<usize> {
        let row = self.row_item(source);
        let list = &self.item(today)?.children;
        let at = list.iter().position(|&id| id == row)? + 1;
        let opened = |id: &&Id| self.item(**id).and_then(SidebarItem::tab).is_some_and(|tab| tab.referrer_id == Some(source));
        Some(at + list[at..].iter().take_while(opened).count())
    }

    /// The item that stands in the list for `id`: a pane's split, else `id`.
    fn row_item(&self, id: Id) -> Id {
        self.item(id).and_then(|item| item.parent_id).filter(|&parent| self.item(parent).is_some_and(SidebarItem::is_split)).unwrap_or(id)
    }

    /// Closes a tab as Ctrl+W does. `has_page` says which tabs are loaded: only those can be gone back to.
    pub fn close(&mut self, id: Id, audible: bool, has_page: impl Fn(Id) -> bool, now: Timestamp) -> Closed {
        let (Some(section), Some(tab)) = (self.section(id), self.item(id).and_then(SidebarItem::tab)) else { return Closed::Nothing };
        let how = (section != Section::Today)
            .then(|| close_successor::pinned_close(section == Section::Favorites, audible, tab.is_away_from_home()));

        let shown_in: Vec<Id> = self.session.selected_tabs.iter().filter(|&(_, &tab)| tab == id).map(|(&space, _)| space).collect();
        let next = self.space_of(id).and_then(|space| {
            let list = if section == Section::Today { self.row_tabs(space.today_container_id) } else { Vec::new() };
            let mut opened: Vec<_> = self.items.values().filter(|item| item.tab().is_some_and(|tab| tab.referrer_id == Some(id))).collect();
            opened.sort_by_key(|item| item.created_at);
            let opened: Vec<Id> = opened.into_iter().map(|item| item.id).collect();
            let counts = |other: Id| {
                self.is_tab(other) && self.is_in_space(other, space) && has_page(other) && !self.closed_favorites.contains(&other)
            };
            close_successor::next(id, &opened, tab.referrer_id, self.shown_before(), counts, &list)
        });

        let result = match how {
            None => {
                self.archive_tab(id, reason::MANUAL, now);
                Closed::Archived
            }
            Some(how) => {
                if how != PinnedClose::Unload {
                    self.closed_favorites.insert(id);
                }
                if how != PinnedClose::KeepPage
                    && let Some(tab) = self.items.get_mut(&id).and_then(SidebarItem::tab_mut)
                {
                    tab.return_home();
                }
                Closed::Pinned(how)
            }
        };

        let focused = self.focused_space().id;
        for space in shown_in {
            match next.filter(|_| space == focused) {
                Some(next) => {
                    self.session.selected_tabs.insert(space, next);
                    self.closed_favorites.remove(&next);
                }
                None => {
                    self.session.selected_tabs.remove(&space);
                }
            }
        }
        self.dirty.sidebar = true;
        self.dirty.session = true;
        result
    }

    /// Moves one tab to the archive. A tab that never had a page leaves nothing there.
    fn archive_tab(&mut self, id: Id, reason: &str, now: Timestamp) {
        let Some(item) = self.items.get(&id).filter(|item| item.is_tab()) else { return };
        let is_empty = item.tab().is_some_and(|tab| tab.url.is_empty() || tab.url == "about:blank");
        let parent = item.parent_id.and_then(|parent| self.item(parent)).filter(|parent| !parent.is_split());
        let entry = ArchivedItem {
            archived_at: now,
            reason: reason.to_owned(),
            source_space_id: self.space_of(id).map(|space| space.id),
            was_pinned: self.section(id) == Some(Section::Pinned),
            source_folder_id: parent.filter(|parent| parent.is_folder()).map(|parent| parent.id),
            source_index: parent.and_then(|parent| parent.children.iter().position(|&child| child == id)),
            item: item.clone(),
            extra: Extra::new(),
        };
        self.unlist(id);
        self.items.remove(&id);
        self.closed_favorites.remove(&id);
        if !is_empty {
            self.archive.insert(0, entry);
            self.archive.truncate(archive::KEPT);
            self.dirty.archive = true;
        }
        self.dirty.sidebar = true;
    }

    /// Brings back the tab closed last, where it was when that place still exists.
    pub fn reopen_last(&mut self, now: Timestamp) -> Option<Id> {
        let at = self.archive.iter().position(|entry| entry.item.is_tab() && !self.items.contains_key(&entry.item.id))?;
        let ArchivedItem { mut item, source_space_id, source_folder_id, source_index, was_pinned, .. } = self.archive.remove(at);
        let space = source_space_id.and_then(|id| self.space(id)).unwrap_or(self.focused_space());
        let home = if was_pinned { space.pinned_container_id } else { space.today_container_id };
        let folder = source_folder_id.filter(|&folder| {
            self.item(folder).is_some_and(|item| item.is_folder() && !item.is_live_folder()) && self.is_in_space(folder, space)
        });
        // Its index counted in the folder it was in, which is gone.
        let index = if source_folder_id.is_some() && folder.is_none() { Some(0) } else { source_index.or(Some(0)) };
        let id = item.id;
        item.parent_id = None;
        item.children.clear();
        self.items.insert(id, item);
        self.list(id, folder.unwrap_or(home), index);
        self.dirty.archive = true;
        self.select(id, now);
        Some(id)
    }

    /// Clear on the Today line: archives every Today row except one on screen or playing sound. Returns the
    /// tabs that went.
    pub fn clear_today(&mut self, playing: &HashSet<Id>, now: Timestamp) -> Vec<Id> {
        let today = self.focused_space().today_container_id;
        let selected = self.selected();
        self.archive_rows(today, reason::CLEAR, now, |_, tab| Some(tab) == selected || playing.contains(&tab))
    }

    /// Archives the Today tabs no one used for as long as the settings say. Returns the tabs that went.
    pub fn auto_archive(&mut self, playing: &HashSet<Id>, now: Timestamp) -> Vec<Id> {
        let Some(threshold) = self.settings.auto_archive_seconds() else { return Vec::new() };
        let selected: HashSet<Id> = self.session.selected_tabs.values().copied().collect();
        let lists: Vec<Id> = self.spaces.iter().map(|space| space.today_container_id).collect();
        let keep = |item: &SidebarItem, tab: Id| {
            let used = item.tab().and_then(|tab| tab.time_last_active_at).unwrap_or(item.created_at);
            selected.contains(&tab) || playing.contains(&tab) || now.seconds_since(used) < threshold
        };
        lists.into_iter().flat_map(|list| self.archive_rows(list, reason::AUTO, now, keep)).collect()
    }

    /// Archives the rows of `list` none of whose tabs `keep` holds back: a split or group goes whole or not at all.
    fn archive_rows(&mut self, list: Id, reason: &str, now: Timestamp, keep: impl Fn(&SidebarItem, Id) -> bool) -> Vec<Id> {
        let rows = self.item(list).map(|item| item.children.clone()).unwrap_or_default();
        let mut gone = Vec::new();
        for row in rows {
            let tabs = self.tabs_under(row);
            if tabs.is_empty() || tabs.iter().any(|&tab| keep(&self.items[&tab], tab)) {
                continue;
            }
            for &tab in &tabs {
                self.archive_tab(tab, reason, now);
            }
            self.remove_subtree(row);
            gone.extend(tabs);
        }
        gone
    }

    // Pages reporting back

    pub fn note_title(&mut self, id: Id, title: &str) {
        let pinned = self.section(id) != Some(Section::Today);
        if let Some(tab) = self.items.get_mut(&id).and_then(SidebarItem::tab_mut)
            && tab.saved_title != title
        {
            tab.note_title(title, pinned);
            self.dirty.sidebar = true;
        }
    }

    pub fn note_url(&mut self, id: Id, url: &str) {
        if let Some(tab) = self.items.get_mut(&id).and_then(SidebarItem::tab_mut)
            && tab.url != url
        {
            tab.note_url(url);
            self.dirty.sidebar = true;
        }
    }

    pub fn set_muted(&mut self, id: Id, muted: bool) {
        if let Some(tab) = self.items.get_mut(&id).and_then(SidebarItem::tab_mut) {
            tab.muted = muted;
            self.dirty.sidebar = true;
        }
    }

    /// A pinned tab goes back to its pinned page. Returns that page's address.
    pub fn reset_tab(&mut self, id: Id) -> Option<String> {
        let tab = self.items.get_mut(&id)?.tab_mut()?;
        tab.return_home();
        self.dirty.sidebar = true;
        Some(tab.url.clone())
    }

    // Arranging

    /// Gives an item its own name. An empty one goes back to the page's title.
    pub fn rename(&mut self, id: Id, name: &str) {
        if let Some(item) = self.items.get_mut(&id) {
            let name = name.trim();
            item.title = (!name.is_empty()).then(|| name.to_owned());
            self.dirty.sidebar = true;
        }
    }

    pub fn toggle_pinned(&mut self, id: Id) {
        let id = self.row_item(id);
        let Some(space) = self.space_of(id) else { return };
        let (pinned, today) = (space.pinned_container_id, space.today_container_id);
        if self.section(id) == Some(Section::Pinned) {
            self.move_item(id, today, Some(0));
        } else {
            self.move_item(id, pinned, None);
        }
    }

    /// Into the favorites, or out of them to the pinned list.
    pub fn toggle_favorite(&mut self, id: Id) {
        let id = self.row_item(id);
        let Some(space) = self.space_of(id) else { return };
        let (favorites, pinned) = (space.favorites_container_id, space.pinned_container_id);
        let target = if self.section(id) == Some(Section::Favorites) { pinned } else { favorites };
        self.move_item(id, target, None);
    }

    pub fn move_to_space(&mut self, id: Id, space: Id) {
        let id = self.row_item(id);
        let Some(target) = self.space(space) else { return };
        let list = if self.section(id) == Some(Section::Today) { target.today_container_id } else { target.pinned_container_id };
        if self.move_item(id, list, Some(0)) {
            let moved = self.tabs_under(id);
            self.session.selected_tabs.retain(|&other, tab| other == space || !moved.contains(tab));
        }
    }

    /// Drops `id` on `target`: into a folder, else right before it.
    pub fn drop_on(&mut self, id: Id, target: Id) -> bool {
        let target = self.row_item(target);
        let Some(item) = self.item(target) else { return false };
        if item.is_folder() || item.container().is_some() {
            return self.move_item(id, target, None);
        }
        let Some(parent) = item.parent_id else { return false };
        let index = self.item(parent).and_then(|parent| parent.children.iter().position(|&child| child == target));
        self.move_item(id, parent, index)
    }

    /// `index` counts in the list as it is now, `id` included when it is already in there.
    pub fn move_item(&mut self, id: Id, parent: Id, index: Option<usize>) -> bool {
        let (Some(item), Some(into)) = (self.item(id), self.item(parent)) else { return false };
        let to = self.section(parent);
        let holds = into.container().is_some() || into.is_folder();
        let from_live = item.parent_id.and_then(|from| self.item(from)).is_some_and(SidebarItem::is_live_folder);
        // Folders live in the pinned list; Arc's tab groups live in Today and nowhere else.
        let is_group = item.extra.get("tabGroup").and_then(|value| value.as_bool()) == Some(true);
        let folder_home = if is_group { Section::Today } else { Section::Pinned };
        let misplaced = item.is_folder() && to != Some(folder_home);
        if !holds || into.is_live_folder() || from_live || item.container().is_some() || self.is_inside(parent, id) || misplaced {
            return false;
        }
        let was_today = self.section(id) == Some(Section::Today);
        let old_index = into.children.iter().position(|&child| child == id);
        let index = match (index, old_index) {
            (Some(index), Some(old)) if old < index => Some(index - 1),
            (index, _) => index,
        };
        self.unlist(id);
        self.list(id, parent, index);
        if was_today && to != Some(Section::Today) {
            for tab in self.tabs_under(id) {
                if let Some(tab) = self.items.get_mut(&tab).and_then(SidebarItem::tab_mut) {
                    tab.make_current_page_home();
                }
            }
        }
        self.dirty.sidebar = true;
        true
    }

    fn is_inside(&self, id: Id, ancestor: Id) -> bool {
        let mut at = Some(id);
        while let Some(here) = at {
            if here == ancestor {
                return true;
            }
            at = self.item(here).and_then(|item| item.parent_id);
        }
        false
    }

    pub fn new_folder(&mut self, name: &str, now: Timestamp) -> Id {
        let name = name.trim();
        let folder = SidebarItem::new_folder(if name.is_empty() { "New Folder" } else { name }, now);
        let id = folder.id;
        let pinned = self.focused_space().pinned_container_id;
        self.items.insert(id, folder);
        self.list(id, pinned, None);
        self.session.expanded_folders.insert(id);
        self.dirty.sidebar = true;
        self.dirty.session = true;
        id
    }

    /// Puts another browser's bookmarks in a Favorites folder of the pinned list, and says how many are new. What an
    /// earlier import brought isn't added again.
    pub fn import_bookmarks(&mut self, bookmarks: &[Bookmark], now: Timestamp) -> usize {
        let pinned = self.focused_space().pinned_container_id;
        let (folder, is_new) = self.folder_named(t("Favorites"), pinned, now);
        let known = self.tabs_under(folder).into_iter().filter_map(|id| Some(self.item(id)?.tab()?.saved_url.clone())).collect();
        let added = self.add_bookmarks(bookmarks, folder, &known, now);
        if added > 0 {
            self.session.expanded_folders.insert(folder);
        } else if is_new {
            self.remove_subtree(folder);
        }
        self.dirty.sidebar = true;
        self.dirty.session = true;
        added
    }

    fn add_bookmarks(&mut self, bookmarks: &[Bookmark], parent: Id, known: &HashSet<String>, now: Timestamp) -> usize {
        let mut added = 0;
        for bookmark in bookmarks {
            match bookmark {
                Bookmark::Page { url, .. } if known.contains(url) => {}
                Bookmark::Page { name, url } => {
                    let mut item = SidebarItem::new_tab(url, now);
                    item.title = (!name.is_empty()).then(|| name.clone());
                    let id = item.id;
                    self.items.insert(id, item);
                    self.list(id, parent, None);
                    added += 1;
                }
                Bookmark::Folder { name, children } => {
                    let (folder, is_new) = self.folder_named(name, parent, now);
                    let inside = self.add_bookmarks(children, folder, known, now);
                    if inside == 0 && is_new {
                        self.remove_subtree(folder);
                    }
                    added += inside;
                }
            }
        }
        added
    }

    /// The folder of that name right under `parent`, and whether it had to be made.
    fn folder_named(&mut self, name: &str, parent: Id, now: Timestamp) -> (Id, bool) {
        let is_it = |item: &SidebarItem| item.is_folder() && !item.is_live_folder() && item.title.as_deref() == Some(name);
        let children = self.item(parent).map(|item| item.children.as_slice()).unwrap_or_default();
        if let Some(&id) = children.iter().find(|&&id| self.item(id).is_some_and(is_it)) {
            return (id, false);
        }
        let folder = SidebarItem::new_folder(name, now);
        let id = folder.id;
        self.items.insert(id, folder);
        self.list(id, parent, None);
        (id, true)
    }

    /// Removes a folder and archives its tabs. Returns them.
    pub fn delete_folder(&mut self, id: Id, now: Timestamp) -> Vec<Id> {
        if !self.item(id).is_some_and(SidebarItem::is_folder) {
            return Vec::new();
        }
        let tabs = self.tabs_under(id);
        for &tab in &tabs {
            self.archive_tab(tab, reason::MANUAL, now);
        }
        self.remove_subtree(id);
        self.session.selected_tabs.retain(|_, tab| !tabs.contains(tab));
        self.dirty.sidebar = true;
        self.dirty.session = true;
        tabs
    }

    // Spaces

    fn insert_space(&mut self, space: Space, now: Timestamp) {
        let space_id = space.id;
        for (id, kind) in [
            (space.favorites_container_id, ContainerKind::Favorites { space_id }),
            (space.pinned_container_id, ContainerKind::Pinned { space_id }),
            (space.today_container_id, ContainerKind::Today { space_id }),
        ] {
            self.items.insert(id, SidebarItem::new_container(kind, id, now));
        }
        self.spaces.push(space);
        self.dirty.sidebar = true;
    }

    pub fn add_space(&mut self, title: &str, now: Timestamp) -> Id {
        let presets = SpaceTheme::presets();
        let title = if title.trim().is_empty() { t("New Space") } else { title };
        let space = Space::new(title, "", presets[self.spaces.len() % presets.len()].clone(), now);
        let id = space.id;
        self.insert_space(space, now);
        self.focus_space(id);
        id
    }

    fn update_space(&mut self, id: Id, change: impl FnOnce(&mut Space)) {
        if let Some(space) = self.spaces.iter_mut().find(|space| space.id == id) {
            change(space);
            self.dirty.sidebar = true;
        }
    }

    /// A space always has a name: an empty one changes nothing.
    pub fn rename_space(&mut self, id: Id, title: &str) {
        if !title.trim().is_empty() {
            self.update_space(id, |space| space.title = Space::limited_title(title));
        }
    }

    pub fn set_space_emoji(&mut self, id: Id, emoji: &str) {
        self.update_space(id, |space| {
            space.emoji = emoji.to_owned();
            // The Mac's other icons, which would win over the emoji there.
            for icon in ["symbol", "iconImage", "iconImageTinted"] {
                space.extra.remove(icon);
            }
        });
    }

    pub fn set_space_theme(&mut self, id: Id, theme: SpaceTheme) {
        self.update_space(id, |space| space.theme = theme);
    }

    /// One place up or down. The ends stay where they are.
    pub fn move_space(&mut self, id: Id, down: bool) {
        let Some(at) = self.spaces.iter().position(|space| space.id == id) else { return };
        let to = if down { at + 1 } else { at.wrapping_sub(1) };
        if to < self.spaces.len() {
            self.spaces.swap(at, to);
            self.dirty.sidebar = true;
        }
    }

    pub fn next_theme(&mut self) {
        self.update_space(self.focused_space().id, |space| space.theme = space.theme.next_preset());
    }

    pub fn set_settings(&mut self, settings: Settings) {
        self.settings = settings;
    }

    /// Deletes a space and archives its tabs. The last space stays. Returns the tabs that went.
    pub fn delete_space(&mut self, id: Id, now: Timestamp) -> Vec<Id> {
        let Some(space) = self.space(id).filter(|_| self.spaces.len() > 1).cloned() else { return Vec::new() };
        let was_in_front = self.focused_space().id == id;
        // Another space or a profile can share this list of favorites. It stays then.
        let is_shared = match self.item(space.favorites_container_id).and_then(SidebarItem::container) {
            Some(ContainerKind::Favorites { space_id }) => space_id != space.id,
            _ => true,
        } || self.spaces.iter().any(|other| other.id != space.id && other.favorites_container_id == space.favorites_container_id);
        let mut gone = Vec::new();
        for list in space.containers() {
            if list == space.favorites_container_id && is_shared {
                continue;
            }
            for tab in self.tabs_under(list) {
                self.archive_tab(tab, reason::SPACE_DELETED, now);
                gone.push(tab);
            }
            self.remove_subtree(list);
        }
        let at = self.spaces.iter().position(|other| other.id == space.id).unwrap_or(0);
        self.spaces.remove(at);
        self.session.selected_tabs.remove(&space.id);
        if was_in_front {
            self.session.focused_space = Some(self.spaces[at.min(self.spaces.len() - 1)].id);
        }
        self.dirty.sidebar = true;
        self.dirty.session = true;
        gone
    }

    // The tree

    fn list(&mut self, id: Id, parent: Id, index: Option<usize>) {
        if let Some(into) = self.items.get_mut(&parent) {
            let at = index.unwrap_or(into.children.len()).min(into.children.len());
            into.children.insert(at, id);
        }
        if let Some(item) = self.items.get_mut(&id) {
            item.parent_id = Some(parent);
        }
    }

    /// Takes `id` out of its parent's list. A split left with one pane becomes that tab.
    fn unlist(&mut self, id: Id) {
        let Some(parent) = self.items.get_mut(&id).and_then(|item| item.parent_id.take()) else { return };
        let Some(from) = self.items.get_mut(&parent) else { return };
        from.children.retain(|&child| child != id);
        if !from.is_split() || from.children.len() > 1 {
            return;
        }
        let left = from.children.clone();
        let place = from.parent_id.and_then(|outer| {
            let index = self.item(outer)?.children.iter().position(|&child| child == parent)?;
            Some((outer, index))
        });
        let Some((outer, index)) = place else { return };
        if let Some(outer) = self.items.get_mut(&outer) {
            outer.children.remove(index);
        }
        self.items.remove(&parent);
        for pane in left {
            self.list(pane, outer, Some(index));
        }
    }

    fn remove_subtree(&mut self, id: Id) {
        if !self.items.contains_key(&id) {
            return;
        }
        self.unlist(id);
        let mut left = vec![id];
        while let Some(id) = left.pop() {
            self.session.expanded_folders.remove(&id);
            if let Some(item) = self.items.remove(&id) {
                left.extend(item.children);
            }
        }
    }
}

/// The id after or before `here`, round the ends.
fn step(ids: impl Iterator<Item = Id>, here: Id, forward: bool) -> Option<Id> {
    let ids: Vec<Id> = ids.collect();
    let at = ids.iter().position(|&id| id == here)?;
    let next = if forward { at + 1 } else { at + ids.len() - 1 };
    Some(ids[next % ids.len()])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> Timestamp {
        Timestamp::parse("2026-12-01T12:00:00Z").unwrap()
    }

    fn store() -> Store {
        Store::new(SidebarDocument::fresh(now()), Vec::new(), Session::default(), Settings::default(), now())
    }

    fn open(store: &mut Store, name: &str) -> Id {
        store.open_tab(&format!("https://{name}.example/"), Placement::Foreground, now())
    }

    fn link(store: &mut Store, source: Id, background: bool) -> Id {
        store.open_tab("https://link.example/", Placement::FromLink { source, background }, now())
    }

    fn today(store: &Store) -> Vec<Id> {
        store.tabs_under(store.focused_space().today_container_id)
    }

    fn pinned(store: &Store) -> Vec<Id> {
        store.tabs_under(store.focused_space().pinned_container_id)
    }

    #[test]
    fn new_tabs_go_on_top_and_links_below_their_page() {
        let mut store = store();
        let a = open(&mut store, "a");
        let b = open(&mut store, "b");
        assert_eq!(today(&store), [b, a]);
        let first = link(&mut store, b, true);
        let second = link(&mut store, b, true);
        assert_eq!(today(&store), [b, first, second, a]);
        assert_eq!(store.selected(), Some(b));
    }

    #[test]
    fn closing_goes_back_to_the_tab_shown_before() {
        let mut store = store();
        let a = open(&mut store, "a");
        let b = open(&mut store, "b");
        let c = open(&mut store, "c");
        store.select(a, now());
        store.select(c, now());
        assert_eq!(store.close(c, false, |_| true, now()), Closed::Archived);
        assert_eq!(store.selected(), Some(a));
        // Without a page behind, the neighbour.
        assert_eq!(store.close(a, false, |_| false, now()), Closed::Archived);
        assert_eq!(store.selected(), Some(b));
        store.close(b, false, |_| true, now());
        assert_eq!(store.selected(), None);
        assert_eq!(store.archive().len(), 3);
    }

    #[test]
    fn a_pinned_tab_stays_and_goes_home() {
        let mut store = store();
        let a = open(&mut store, "a");
        store.note_title(a, "Home page");
        store.toggle_pinned(a);
        store.note_url(a, "https://elsewhere.example/");
        store.note_title(a, "Elsewhere");
        assert_eq!(store.close(a, false, |_| true, now()), Closed::Pinned(PinnedClose::Unload));
        let tab = store.item(a).and_then(SidebarItem::tab).unwrap();
        assert_eq!((tab.url.as_str(), tab.saved_title.as_str()), ("https://a.example/", "Home page"));
        assert_eq!(pinned(&store), [a]);
        assert_eq!(store.selected(), None);
        assert!(store.archive().is_empty());
    }

    #[test]
    fn closing_favorites_walks_back_through_them() {
        let mut store = store();
        let tabs = ["a", "b", "c"].map(|name| {
            let id = open(&mut store, name);
            store.toggle_favorite(id);
            id
        });
        assert_eq!(store.close(tabs[2], false, |_| true, now()), Closed::Pinned(PinnedClose::KeepPage));
        assert_eq!(store.selected(), Some(tabs[1]));
        store.close(tabs[1], false, |_| true, now());
        assert_eq!(store.selected(), Some(tabs[0]));
        store.close(tabs[0], false, |_| true, now());
        assert_eq!(store.selected(), None);
    }

    #[test]
    fn reopening_puts_a_tab_back_in_its_place() {
        let mut store = store();
        let a = open(&mut store, "a");
        let b = open(&mut store, "b");
        let c = open(&mut store, "c");
        store.close(b, false, |_| true, now());
        assert_eq!(store.reopen_last(now()), Some(b));
        assert_eq!(today(&store), [c, b, a]);
        assert_eq!(store.selected(), Some(b));
        assert!(store.archive().is_empty());
        assert_eq!(store.reopen_last(now()), None);
    }

    #[test]
    fn reopening_a_tab_whose_folder_is_gone() {
        let mut store = store();
        let folder = store.new_folder("Reading", now());
        let a = open(&mut store, "a");
        store.toggle_pinned(a);
        assert!(store.drop_on(a, folder));
        assert_eq!(store.delete_folder(folder, now()), [a]);
        assert!(store.item(folder).is_none());
        store.reopen_last(now());
        assert_eq!(pinned(&store), [a]);
    }

    #[test]
    fn clear_keeps_the_tab_on_screen_and_what_plays() {
        let mut store = store();
        let a = open(&mut store, "a");
        let b = open(&mut store, "b");
        let c = open(&mut store, "c");
        assert_eq!(store.clear_today(&HashSet::from([a]), now()), [b]);
        assert_eq!(today(&store), [c, a]);
        assert_eq!(store.archive()[0].reason, reason::CLEAR);
    }

    #[test]
    fn auto_archive_waits_for_the_threshold() {
        let mut store = store();
        let a = open(&mut store, "a");
        let b = open(&mut store, "b");
        assert!(store.auto_archive(&HashSet::new(), now().plus_seconds(11 * 3600)).is_empty());
        assert_eq!(store.auto_archive(&HashSet::new(), now().plus_seconds(13 * 3600)), [a]);
        assert_eq!(today(&store), [b]);
    }

    #[test]
    fn folders() {
        let mut store = store();
        let folder = store.new_folder("Reading", now());
        let inner = store.new_folder("Later", now());
        let a = open(&mut store, "a");
        assert!(store.drop_on(a, folder));
        assert!(store.drop_on(inner, folder));
        assert!(!store.drop_on(folder, inner), "a folder never goes inside itself");
        let today_list = store.focused_space().today_container_id;
        assert!(!store.move_item(folder, today_list, None), "nor into Today");
        store.toggle_folder(folder);
        assert_eq!(store.rows(store.focused_space().pinned_container_id), [Row { id: folder, depth: 0 }]);
        store.select(a, now());
        assert!(store.is_expanded(folder), "selecting a tab opens the folder it is in");
    }

    #[test]
    fn bookmarks_go_in_a_pinned_folder_once() {
        let page = |name: &str| Bookmark::Page { name: name.to_owned(), url: format!("https://{name}.example/") };
        let folder = |name: &str, children| Bookmark::Folder { name: name.to_owned(), children };
        let mut store = store();
        assert_eq!(store.import_bookmarks(&[folder("Empty", Vec::new())], now()), 0);
        let list = store.focused_space().pinned_container_id;
        assert!(store.rows(list).is_empty(), "nothing to import leaves no folder");

        assert_eq!(store.import_bookmarks(&[page("a"), folder("Work", vec![page("b")])], now()), 2);
        assert_eq!(store.import_bookmarks(&[page("a"), folder("Work", vec![page("b"), page("c")])], now()), 1);
        let titles: Vec<_> = pinned(&store).into_iter().map(|id| store.item(id).unwrap().display_title()).collect();
        assert_eq!(titles, ["a", "b", "c"]);
        // Favorites is open, Work isn't.
        assert_eq!(store.rows(list).iter().map(|row| row.depth).collect::<Vec<_>>(), [0, 1, 1]);
    }

    #[test]
    fn moving_down_the_same_list() {
        let mut store = store();
        let a = open(&mut store, "a");
        let b = open(&mut store, "b");
        let c = open(&mut store, "c");
        assert_eq!(today(&store), [c, b, a]);
        assert!(store.drop_on(c, a));
        assert_eq!(today(&store), [b, c, a]);
    }

    #[test]
    fn spaces() {
        let mut store = store();
        let first = store.focused_space().id;
        let a = open(&mut store, "a");
        let second = store.add_space("Work", now());
        assert_eq!((store.focused_space().id, store.selected()), (second, None));
        store.move_to_space(a, second);
        assert_eq!(today(&store), [a]);
        store.step_space(true);
        assert_eq!((store.focused_space().id, store.selected()), (first, None));
        store.focus_space(second);
        assert_eq!(store.delete_space(second, now()), [a]);
        assert_eq!((store.spaces().len(), store.focused_space().id), (1, first));
        assert!(store.delete_space(first, now()).is_empty(), "the last space stays");
        store.reopen_last(now());
        assert_eq!(today(&store), [a], "a tab from a deleted space comes back in this one");
    }

    #[test]
    fn a_space_that_isnt_in_front_is_edited_in_place() {
        let mut store = store();
        let first = store.focused_space().id;
        let second = store.add_space("Work", now());
        store.rename_space(first, "  Home ");
        store.rename_space(first, " ");
        store.set_space_emoji(first, "🏠");
        let space = store.space(first).unwrap();
        assert_eq!((space.title.as_str(), space.emoji.as_str()), ("Home", "🏠"));

        let order = |store: &Store| store.spaces().iter().map(|space| space.id).collect::<Vec<_>>();
        store.move_space(first, false);
        assert_eq!(order(&store), [first, second], "the first can't go up");
        store.move_space(first, true);
        assert_eq!(order(&store), [second, first]);
        store.move_space(first, true);
        assert_eq!(order(&store), [second, first], "nor the last down");

        store.delete_space(first, now());
        assert_eq!(store.focused_space().id, second);
    }

    #[test]
    fn an_emoji_takes_the_place_of_the_macs_symbol() {
        let mut document = SidebarDocument::fresh(now());
        document.spaces[0].extra.insert("symbol".to_owned(), "star.fill".into());
        let id = document.spaces[0].id;
        let mut store = Store::new(document, Vec::new(), Session::default(), Settings::default(), now());
        store.set_space_emoji(id, "⭐");
        assert!(!store.space(id).unwrap().extra.contains_key("symbol"));
    }

    #[test]
    fn repair_keeps_every_tab_in_view() {
        let mut document = SidebarDocument::fresh(now());
        let space = document.spaces[0].clone();
        let mut lost = SidebarItem::new_tab("https://lost.example/", now());
        lost.parent_id = Some(Id::new());
        let mut left = SidebarItem::new_folder("Left", now());
        let mut right = SidebarItem::new_folder("Right", now());
        left.parent_id = Some(right.id);
        left.children = vec![right.id];
        right.parent_id = Some(left.id);
        right.children = vec![left.id];
        let ids = [lost.id, left.id, right.id];
        document.items.extend([lost, left, right]);
        document.items[0].children = vec![Id::new()];
        document.items.retain(|item| item.id != space.pinned_container_id);

        let store = Store::new(document, Vec::new(), Session::default(), Settings::default(), now());
        for id in ids {
            assert!(store.section(id).is_some(), "{id} hangs under a container");
        }
        assert!(store.item(space.pinned_container_id).is_some());
        assert!(store.item(space.favorites_container_id).unwrap().children.is_empty());
    }
}
