//! `sidebar.json`, in the Mac app's format. Spaces own a favorites, a pinned and a Today container; tabs,
//! folders and splits are items in a tree keyed by id with explicit child order.
//!
//! Every struct keeps the fields it doesn't know in `extra` and writes them back, so a sidebar made on the
//! Mac survives a round trip through this port even where a feature isn't here yet.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{Id, Timestamp, internal::InternalPage, language::t, theme::SpaceTheme, typed_url};

pub type Extra = Map<String, Value>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ContainerKind {
    Favorites {
        #[serde(rename = "spaceID", default = "shared_favorites")]
        space_id: Id,
    },
    Pinned {
        #[serde(rename = "spaceID")]
        space_id: Id,
    },
    Today {
        #[serde(rename = "spaceID")]
        space_id: Id,
    },
}

fn shared_favorites() -> Id {
    Id::NIL
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TabData {
    /// Where the tab is. Restored on relaunch.
    pub url: String,
    /// The tab's home: what a pinned tab goes back to.
    #[serde(rename = "savedURL", default)]
    pub saved_url: String,
    #[serde(default)]
    pub saved_title: String,
    #[serde(default)]
    pub muted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_last_active_at: Option<Timestamp>,
    /// The tab whose link opened this one.
    #[serde(rename = "referrerID", default, skip_serializing_if = "Option::is_none")]
    pub referrer_id: Option<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favicon_key: Option<String>,
    /// A pinned tab's own page title, last seen while the tab was on that page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home_title: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl TabData {
    pub fn new(url: &str) -> Self {
        TabData {
            url: url.to_owned(),
            saved_url: url.to_owned(),
            saved_title: String::new(),
            muted: false,
            time_last_active_at: None,
            referrer_id: None,
            favicon_key: typed_url::host(url),
            home_title: None,
            extra: Extra::new(),
        }
    }

    pub fn note_title(&mut self, title: &str, pinned: bool) {
        self.saved_title = title.to_owned();
        if pinned && self.url == self.saved_url && !title.is_empty() {
            self.home_title = Some(title.to_owned());
        }
    }

    pub fn note_url(&mut self, url: &str) {
        self.url = url.to_owned();
        self.favicon_key = typed_url::host(url);
    }

    /// The current page becomes the home, as pinning does.
    pub fn make_current_page_home(&mut self) {
        self.saved_url = self.url.clone();
        self.home_title = (!self.saved_title.is_empty()).then(|| self.saved_title.clone());
    }

    /// Back to the pinned page, with the name it had there.
    pub fn return_home(&mut self) {
        if self.url == self.saved_url {
            return;
        }
        let home = self.saved_url.clone();
        self.note_url(&home);
        if let Some(title) = &self.home_title {
            self.saved_title = title.clone();
        }
    }

    pub fn is_away_from_home(&self) -> bool {
        self.url != self.saved_url
    }
}

/// A split's own data. This port doesn't lay splits out yet, so it only carries the fields along.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SplitData {
    #[serde(flatten)]
    pub extra: Extra,
}

/// Swift's synthesized enum coding: `{"tab": {"_0": {…}}}`, `{"folder": {}}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ItemData {
    Tab {
        #[serde(rename = "_0")]
        tab: TabData,
    },
    Folder {},
    Container {
        #[serde(rename = "_0")]
        kind: ContainerKind,
    },
    Split {
        #[serde(rename = "_0")]
        split: SplitData,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SidebarItem {
    pub id: Id,
    #[serde(rename = "parentID", default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<Id>,
    /// A name the person gave it. None shows the page's own title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub children: Vec<Id>,
    pub is_unread: bool,
    pub created_at: Timestamp,
    pub data: ItemData,
    #[serde(flatten)]
    pub extra: Extra,
}

impl SidebarItem {
    fn new(data: ItemData, parent_id: Option<Id>, title: Option<String>, now: Timestamp) -> Self {
        SidebarItem { id: Id::new(), parent_id, title, children: Vec::new(), is_unread: false, created_at: now, data, extra: Extra::new() }
    }

    pub fn new_tab(url: &str, now: Timestamp) -> Self {
        Self::new(ItemData::Tab { tab: TabData::new(url) }, None, None, now)
    }

    pub fn new_folder(name: &str, now: Timestamp) -> Self {
        Self::new(ItemData::Folder {}, None, Some(name.to_owned()), now)
    }

    pub fn new_container(kind: ContainerKind, id: Id, now: Timestamp) -> Self {
        SidebarItem { id, ..Self::new(ItemData::Container { kind }, None, None, now) }
    }

    pub fn tab(&self) -> Option<&TabData> {
        match &self.data {
            ItemData::Tab { tab } => Some(tab),
            _ => None,
        }
    }

    pub fn tab_mut(&mut self) -> Option<&mut TabData> {
        match &mut self.data {
            ItemData::Tab { tab } => Some(tab),
            _ => None,
        }
    }

    pub fn is_tab(&self) -> bool {
        self.tab().is_some()
    }

    pub fn is_folder(&self) -> bool {
        matches!(self.data, ItemData::Folder {})
    }

    pub fn is_split(&self) -> bool {
        matches!(self.data, ItemData::Split { .. })
    }

    /// A folder that fills itself (GitHub pull requests, a plugin). This port shows it and never edits it.
    pub fn is_live_folder(&self) -> bool {
        self.is_folder() && (self.extra.contains_key("liveFolder") || self.extra.contains_key("pluginFolder"))
    }

    pub fn container(&self) -> Option<ContainerKind> {
        match self.data {
            ItemData::Container { kind } => Some(kind),
            _ => None,
        }
    }

    /// What the sidebar shows: the given name, then the page's title, then the host.
    pub fn display_title(&self) -> String {
        if let Some(title) = self.title.as_deref().filter(|title| !title.is_empty()) {
            return title.to_owned();
        }
        if let Some(page) = self.tab().and_then(|tab| InternalPage::parse(&tab.url)) {
            return t(page.title()).to_owned();
        }
        match &self.data {
            ItemData::Tab { tab } if tab.url.is_empty() || tab.url == "about:blank" => t("New Tab").to_owned(),
            ItemData::Tab { tab } if !tab.saved_title.is_empty() => tab.saved_title.clone(),
            ItemData::Tab { tab } => typed_url::host(&tab.url).unwrap_or_else(|| tab.url.clone()),
            ItemData::Split { .. } => t("Split View").to_owned(),
            _ => t("Untitled").to_owned(),
        }
    }

    /// Fills in what older files leave out.
    pub(crate) fn normalize(&mut self) {
        if let Some(tab) = self.tab_mut()
            && tab.saved_url.is_empty()
        {
            tab.saved_url = tab.url.clone();
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Space {
    pub id: Id,
    pub title: String,
    #[serde(default)]
    pub emoji: String,
    pub theme: SpaceTheme,
    #[serde(rename = "favoritesContainerID")]
    pub favorites_container_id: Id,
    #[serde(rename = "pinnedContainerID")]
    pub pinned_container_id: Id,
    #[serde(rename = "todayContainerID")]
    pub today_container_id: Id,
    pub created_at: Timestamp,
    /// None is the Default profile.
    #[serde(rename = "profileID", default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<Id>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Space {
    pub const MAX_TITLE_LENGTH: usize = 60;

    pub fn new(title: &str, emoji: &str, theme: SpaceTheme, now: Timestamp) -> Self {
        Space {
            id: Id::new(),
            title: Self::limited_title(title),
            emoji: emoji.to_owned(),
            theme,
            favorites_container_id: Id::new(),
            pinned_container_id: Id::new(),
            today_container_id: Id::new(),
            created_at: now,
            profile_id: None,
            extra: Extra::new(),
        }
    }

    pub fn limited_title(title: &str) -> String {
        title.trim().chars().take(Self::MAX_TITLE_LENGTH).collect()
    }

    pub fn containers(&self) -> [Id; 3] {
        [self.favorites_container_id, self.pinned_container_id, self.today_container_id]
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SidebarDocument {
    #[serde(default = "first_version")]
    pub version: i64,
    pub space_order: Vec<Id>,
    pub spaces: Vec<Space>,
    /// The one favorites list every space shared, in files from before favorites became per space.
    #[serde(rename = "favoritesContainerID", default, skip_serializing_if = "Option::is_none")]
    pub favorites_container_id: Option<Id>,
    pub items: Vec<SidebarItem>,
    /// Profiles, tab containers and whatever else the Mac app keeps at the top level.
    #[serde(flatten)]
    pub extra: Extra,
}

fn first_version() -> i64 {
    1
}

impl SidebarDocument {
    pub fn fresh(now: Timestamp) -> Self {
        let space = Space::new("Personal", "🌱", SpaceTheme::first_space(), now);
        let items = vec![
            SidebarItem::new_container(ContainerKind::Favorites { space_id: space.id }, space.favorites_container_id, now),
            SidebarItem::new_container(ContainerKind::Pinned { space_id: space.id }, space.pinned_container_id, now),
            SidebarItem::new_container(ContainerKind::Today { space_id: space.id }, space.today_container_id, now),
        ];
        SidebarDocument {
            version: 1,
            space_order: vec![space.id],
            spaces: vec![space],
            favorites_container_id: None,
            items,
            extra: Extra::new(),
        }
    }

    /// The tabs of a private window. It is never saved.
    pub fn private(now: Timestamp) -> Self {
        let mut document = Self::fresh(now);
        for space in &mut document.spaces {
            space.title = t("Private Browsing").to_owned();
            space.emoji = "🕶️".to_owned();
            space.theme = SpaceTheme::new(&["#1A1314", "#3B2226"], 0.9, 0.14, "dark");
        }
        document
    }
}
