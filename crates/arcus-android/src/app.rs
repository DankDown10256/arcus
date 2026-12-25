//! The app: what is on the screen, and what every tap, drag and page event does. The store decides about the tabs, as on
//! the computer.

use std::{
    collections::HashSet,
    path::PathBuf,
    time::{Duration, Instant},
};

use arcus_core::{
    Id, Timestamp,
    actions::Action,
    emoji,
    history::History,
    language::{self, t, t_with},
    internal::{InternalPage, SettingsPage},
    model::{Extra, SidebarDocument},
    persistence::JsonFile,
    session::Session,
    settings::{Appearance, Change, SettingsFile},
    store::{Closed, Placement, Section, Store},
    suggestions::{self, Target},
    theme::{Paint, SpaceTheme},
    typed_url,
};
use jni::objects::{JObject, JValue};

use crate::{
    java::{self, Object, call, call_static, get, log, string, text},
    native::{Drag, Event, PageEvent},
    pages::{self, Pages},
    panel::Panel,
    search::{self, Search},
    settings::{self, Choice, Facts, SettingsView},
    sheet::Sheet,
    view::{BOTTOM, FILL, Look, MIDDLE, SIDEWAYS, TOP, UP, View, WRAP, density, sized},
};

/// The pill with the address, and the air around it.
const PILL: f32 = 50.;
const AIR: f32 = 7.;
const CORNERS: f32 = 16.;
/// How far a page scrolls, in dp, before the pill goes or comes back.
const SCROLL_TO_HIDE: f32 = 28.;
const SCROLL_TO_SHOW: f32 = 48.;
/// A page that changes size scrolls a little by itself.
const SETTLING: Duration = Duration::from_millis(450);
/// In dp a second: faster than this is a throw, however short.
const THROW: f32 = 650.;
const SAVE_AFTER: i64 = 1500;

/// What a view says when it is tapped, held, dragged, or done moving.
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    // The pill
    OpenSearch,
    TogglePanel,
    BarDrag,
    BarIsBack,
    TabSlid { forward: bool },

    // The panel
    PanelDrag,
    PanelClosed,
    SpaceSlid { forward: bool },
    NewTab,
    Select(Id),
    CloseTab(Id),
    ToggleFolder(Id),
    ClearToday,
    Space(Id),

    // The search
    CloseSearch,
    SearchClosed,
    Enter,
    Pick(usize),

    // The menus
    CloseSheet,
    SheetClosed,
    SheetDrag,
    TabMenu(Id),
    FolderMenu(Id),
    SpaceMenu(Id),
    MoveMenu(Id),
    MainMenu,
    ColorMenu(Id),

    // The private tabs
    NewPrivateTab,
    PrivateTabs,
    NormalTabs,
    ClosePrivateTabs,

    // The settings
    Settings(SettingsPage),
    Choose(Choice),
    Set(Change),
    MakeDefaultBrowser,
    AskClearHistory,
    ClearHistory,
    CopyDetails,
    Visit(String),

    // What is in them
    Do(Action),
    Share,
    Pin(Id),
    Favorite(Id),
    CopyAddress(Id),
    Move { tab: Id, space: Id },
    AskName(Id),
    Name(Id),
    DeleteFolder(Id),
    NewSpace,
    AskSpaceName(Id),
    SpaceName(Id),
    AskSpaceEmoji(Id),
    SpaceEmoji(Id),
    SpaceTheme(Id, SpaceTheme),
    AskDeleteSpace(Id),
    DeleteSpace(Id),
    OpenLink(String),
    CopyLink(String),
    ShareLink(String),
    OpenOutside(String),

    Save,
}

/// Messages are forgotten together, when the views that say them are thrown away.
#[derive(Clone, Copy, PartialEq)]
pub enum Scope {
    Always,
    /// For the end of a movement.
    Ends,
    Panel,
    Search,
    Sheet,
    Question,
    Settings,
}

/// The messages by number, since a number is all that goes through Java.
#[derive(Default)]
pub struct Said {
    messages: [Vec<Message>; 7],
}

impl Said {
    pub fn say(&mut self, scope: Scope, message: Message) -> i64 {
        let list = &mut self.messages[scope as usize];
        let known = if scope == Scope::Ends { list.iter().position(|known| *known == message) } else { None };
        let at = known.unwrap_or_else(|| {
            list.push(message);
            list.len() - 1
        });
        (scope as i64) << 32 | at as i64
    }

    pub fn forget(&mut self, scope: Scope) {
        self.messages[scope as usize].clear();
    }

    fn get(&self, what: i64) -> Option<Message> {
        self.messages.get((what >> 32) as usize)?.get((what & 0xFFFF_FFFF) as usize).cloned()
    }
}

struct Files {
    sidebar: JsonFile,
    archive: JsonFile,
    session: JsonFile,
    history: JsonFile,
    settings: JsonFile,
}

#[derive(Clone, Copy, PartialEq)]
enum Axis {
    Across,
    Along,
}

/// The normal tabs or the private ones, while the others are in front.
struct Aside {
    store: Store,
    history: History,
    history_changed: bool,
    pages: Pages,
}

impl Aside {
    /// Their pages may still be loading.
    fn heard(&mut self, tab: Id, event: PageEvent) {
        match event {
            PageEvent::Started(url) | PageEvent::Moved(url) => {
                if url != "about:blank" && !url.is_empty() {
                    self.store.note_url(tab, &url);
                }
            }
            PageEvent::Finished(url) => {
                if let Some(page) = self.pages.get_mut(tab) {
                    page.loading = false;
                }
                let title = self.store.item(tab).and_then(|item| item.tab()).map(|tab| tab.saved_title.clone()).unwrap_or_default();
                self.history.visited(&url, &title, Timestamp::now());
                self.history_changed = true;
            }
            PageEvent::Title(title) => self.store.note_title(tab, &title),
            PageEvent::Closed => {
                self.store.close(tab, false, |other| self.pages.is_loaded(other), Timestamp::now());
                self.pages.close(tab);
            }
            PageEvent::Gone => self.pages.close(tab),
            _ => {}
        }
    }
}

pub struct App {
    main: Object,
    cache: PathBuf,
    files: Files,
    store: Store,
    settings: SettingsFile,
    history: History,
    history_changed: bool,
    save_is_due: bool,
    pages: Pages,
    /// The tabs in front are the private ones: nothing of them is written down.
    is_private: bool,
    /// The private tabs, if there are any, or the normal ones when `is_private`.
    aside: Option<Aside>,
    said: Said,

    system_language: String,
    system_dark: bool,
    look: Look,
    /// What the system's bars and the keyboard cover, in dp.
    top: f32,
    bottom: f32,
    keyboard: f32,

    root: View,
    /// Holds the page in front.
    stage: View,
    /// Which tab's page is in it.
    staged: Option<Id>,
    bar: View,
    pill: View,
    space_button: View,
    address: View,
    plus: View,
    progress: View,
    bar_is_away: bool,
    scrolled: f32,
    settled_at: Instant,
    axis: Option<Axis>,

    panel: Panel,
    search: Search,
    sheet: Sheet,
    settings_view: SettingsView,
    /// It is what the stage holds.
    settings_shown: bool,
}

/// Stops the app when a file is there but can't be read: starting without it would save an empty one over it.
fn load<T: serde::de::DeserializeOwned>(file: &JsonFile) -> Option<T> {
    file.load().unwrap_or_else(|error| panic!("a file can't be read: {error}"))
}

impl App {
    pub fn new(main: Object, root: &JObject, data: PathBuf, cache: PathBuf, language: &str, system_dark: bool) -> App {
        let file = |name| JsonFile::new(&data, name);
        let files = Files {
            sidebar: file("sidebar.json"),
            archive: file("archive.json"),
            session: file("arcus-session.json"),
            history: file("history.json"),
            settings: file("settings.json"),
        };
        let now = Timestamp::now();
        let settings = SettingsFile::new(load::<Extra>(&files.settings).unwrap_or_default());
        language::speak(&settings.settings().language.tag(language));
        let document = load::<SidebarDocument>(&files.sidebar).unwrap_or_else(|| SidebarDocument::fresh(now));
        let session = load::<Session>(&files.session).unwrap_or_default();
        let mut store = Store::new(document, load(&files.archive).unwrap_or_default(), session, settings.settings(), now);
        store.auto_archive(&HashSet::new(), now);
        let history = History::new(load(&files.history).unwrap_or_default());

        let mut said = Said::default();
        let look = Look(store.focused_space().theme.paint(system_dark));
        let root = View::wrap(root);
        let stage = View::frame(&main);
        root.add(&stage, sized(FILL, FILL).at(TOP));

        let bar = View::drag(&main, said.say(Scope::Always, Message::BarDrag), SIDEWAYS | UP);
        let pill = View::frame(&main);
        pill.raise(3.);
        let row = View::row(&main);
        let space_button = View::text(&main, "", 18., 0);
        space_button.gravity(MIDDLE);
        space_button.named(t("Show or Hide Sidebar"));
        space_button.on_tap(said.say(Scope::Always, Message::TogglePanel));
        row.add(&space_button, sized(PILL, FILL));
        let address = View::text(&main, "", 15., 0).bold();
        address.gravity(MIDDLE);
        address.on_tap(said.say(Scope::Always, Message::OpenSearch));
        row.add(&address, sized(0., FILL).weight(1.));
        let plus = View::symbol(&main, "plus", 0);
        plus.padding(14., 14., 14., 14.);
        plus.named(t("New Tab"));
        plus.on_tap(said.say(Scope::Always, Message::NewTab));
        row.add(&plus, sized(PILL, FILL));
        pill.add(&row, sized(FILL, FILL));
        let progress = View::frame(&main);
        pill.add(&progress, sized(FILL, 2.5).at(BOTTOM));
        bar.add(&pill, sized(FILL, FILL).margins(12., AIR, 12., AIR));
        root.add(&bar, sized(FILL, PILL + 2. * AIR).at(BOTTOM));

        let search = Search::new(&main, &root, &mut said);
        let panel = Panel::new(&main, &root, &mut said);
        let sheet = Sheet::new(&main, &root, &mut said);
        let settings_view = SettingsView::new(&main);

        let mut app = App {
            main,
            cache,
            files,
            store,
            settings,
            history,
            history_changed: false,
            save_is_due: false,
            pages: Pages::default(),
            is_private: false,
            aside: None,
            said,
            system_language: language.to_owned(),
            system_dark,
            look,
            top: 0.,
            bottom: 0.,
            keyboard: 0.,
            root,
            stage,
            staged: None,
            bar,
            pill,
            space_button,
            address,
            plus,
            progress,
            bar_is_away: false,
            scrolled: 0.,
            settled_at: Instant::now(),
            axis: None,
            panel,
            search,
            sheet,
            settings_view,
            settings_shown: false,
        };
        // Before the first page: Chromium keeps the profiles it has used until the app ends.
        call(&app.main, "forgetPrivateProfiles", "()V", &[]);
        app.paint();
        app.show_selected();
        app
    }

    pub fn take(&mut self, event: Event) {
        match event {
            Event::Insets { top, bottom, keyboard } => {
                (self.top, self.bottom, self.keyboard) = (top, bottom, keyboard);
                self.arrange();
                self.draw_panel();
            }
            Event::Dark(dark) => {
                self.system_dark = dark;
                self.paint();
                self.refresh();
            }
            Event::Left => {
                self.save();
                if let Some(cookies) = call_static("android/webkit/CookieManager", "getInstance", "()Landroid/webkit/CookieManager;", &[]).and_then(|cookies| cookies.l().ok()) {
                    call(&cookies, "flush", "()V", &[]);
                }
            }
            // The default browser can have changed meanwhile.
            Event::Returned => {
                if self.settings_shown {
                    self.show_selected();
                }
            }
            Event::Back => self.back(),
            Event::Open(url) => {
                self.close_everything();
                self.show_private(false);
                self.open_tab(&url, Placement::Foreground);
            }
            Event::Did(what) => {
                if let Some(message) = self.said.get(what) {
                    self.hear(message);
                }
            }
            Event::Typed(text) => {
                self.search.text = text;
                self.suggest();
            }
            Event::Answered(what, text) => {
                if let Some(message) = self.said.get(what) {
                    self.answered(message, &text);
                }
            }
            Event::Dragged { what, drag } => match self.said.get(what) {
                Some(Message::BarDrag) => self.drag_bar(drag),
                Some(Message::PanelDrag) => self.drag_panel(drag),
                Some(Message::SheetDrag) => self.drag_sheet(drag),
                _ => {}
            },
            Event::Page(number, event) => {
                if let Some(tab) = self.pages.tab_of(number) {
                    self.page_said(tab, event);
                } else if let Some(aside) = &mut self.aside
                    && let Some(tab) = aside.pages.tab_of(number)
                {
                    aside.heard(tab, event);
                }
            }
            Event::Popup(number, message) => {
                if let Some(source) = self.pages.tab_of(number) {
                    let tab = self.store.open_tab("about:blank", Placement::FromLink { source, background: false }, Timestamp::now());
                    let view = self.pages.open(&self.main, tab, None);
                    pages::show_popup(&message, &view);
                    self.show_selected();
                }
            }
        }
        self.save_later();
    }

    // The private tabs

    /// Puts the private tabs in front, or the normal ones. False when this phone can't have private ones.
    fn show_private(&mut self, private: bool) -> bool {
        if self.is_private == private {
            return true;
        }
        if self.aside.is_none() {
            let profile = get(&self.main, "newPrivateProfile", "()Ljava/lang/String;", &[]).map(|name| string(&mut java::env(), &name.into())).unwrap_or_default();
            if profile.is_empty() {
                self.toast(t("Private tabs need a newer Android System WebView. The Play Store has it."));
                return false;
            }
            let now = Timestamp::now();
            self.aside = Some(Aside {
                store: Store::new(SidebarDocument::private(now), Vec::new(), Session::default(), self.settings.settings(), now),
                history: History::default(),
                history_changed: false,
                pages: Pages::private(profile),
            });
        }
        if let Some(before) = self.staged.and_then(|before| self.pages.get(before)) {
            pages::ask(&before.view, "onPause");
        }
        self.stage.clear();
        self.staged = None;
        self.settings_shown = false;
        if let Some(aside) = &mut self.aside {
            std::mem::swap(&mut self.store, &mut aside.store);
            std::mem::swap(&mut self.history, &mut aside.history);
            std::mem::swap(&mut self.history_changed, &mut aside.history_changed);
            std::mem::swap(&mut self.pages, &mut aside.pages);
        }
        self.is_private = private;
        call(&self.main, "hideFromPictures", "(Z)V", &[private.into()]);
        self.paint();
        self.refresh();
        if !private && self.aside.as_ref().is_some_and(|aside| aside.store.tabs_in_focused_space().is_empty()) {
            self.forget_private();
        }
        true
    }

    /// Ends the private tabs, with all that their websites kept.
    fn forget_private(&mut self) {
        self.show_private(false);
        let Some(aside) = self.aside.take() else { return };
        let profile = aside.pages.profile().map(str::to_owned);
        aside.pages.clear_cache();
        // First the pages go, or they could still write something.
        drop(aside);
        if let Some(profile) = profile {
            call(&self.main, "emptyPrivateProfile", "(Ljava/lang/String;)V", &[JValue::Object(&text(&profile))]);
        }
    }

    // Files

    fn save_later(&mut self) {
        let (dirty, visited) = match &self.aside {
            Some(normal) if self.is_private => (normal.store.dirty, normal.history_changed),
            _ => (self.store.dirty, self.history_changed),
        };
        if (dirty.sidebar || dirty.archive || dirty.session || visited || self.settings.dirty) && !self.save_is_due {
            self.save_is_due = true;
            let what = self.said.say(Scope::Ends, Message::Save);
            self.root.later(SAVE_AFTER, what);
        }
    }

    /// The normal tabs, wherever they are. Never the private ones.
    fn save(&mut self) {
        let (store, history, visited) = match &mut self.aside {
            Some(normal) if self.is_private => (&mut normal.store, &normal.history, &mut normal.history_changed),
            None if self.is_private => return,
            _ => (&mut self.store, &self.history, &mut self.history_changed),
        };
        let dirty = std::mem::take(&mut store.dirty);
        let mut results = Vec::new();
        if dirty.sidebar {
            results.push(self.files.sidebar.save(&store.document()));
        }
        if dirty.archive {
            results.push(self.files.archive.save(&store.archive()));
        }
        if dirty.session {
            results.push(self.files.session.save(store.session()));
        }
        if std::mem::take(visited) {
            results.push(self.files.history.save(&history.entries()));
        }
        if std::mem::take(&mut self.settings.dirty) {
            results.push(self.files.settings.save(self.settings.fields()));
        }
        for error in results.into_iter().filter_map(Result::err) {
            log(&format!("a file can't be saved: {error}"));
        }
    }

    // What is on the screen

    fn is_dark(&self) -> bool {
        self.settings.settings().website_appearance.forces_dark().unwrap_or(self.system_dark)
    }

    fn space_paint(&self) -> Paint {
        // The private tabs are always dark, to be told from the others at a glance.
        let forced = if self.is_private { Some(true) } else { self.settings.settings().website_appearance.forces_dark() };
        self.store.focused_space().theme.paint_as(forced, self.system_dark)
    }

    /// The colours of the space in front.
    fn paint(&mut self) {
        self.look = Look(self.space_paint());
        let look = &self.look;
        self.root.gradient(&look.0);
        self.stage.clip(look.raised(), CORNERS);
        self.pill.clip(look.raised(), PILL / 2.);
        self.address.text_color(look.ink(0.85));
        self.space_button.text_color(look.ink(0.85));
        self.plus.tint(look.ink(0.75));
        self.progress.ground(look.ink(0.45), 0.);

        // The clock and the battery have to read on them.
        const LIGHT_BARS: i32 = 8 | 16;
        let bars = get(&self.main, "getWindow", "()Landroid/view/Window;", &[])
            .and_then(|window| get(&window, "getInsetsController", "()Landroid/view/WindowInsetsController;", &[]));
        if let Some(bars) = bars {
            let appearance = if look.0.dark { 0 } else { LIGHT_BARS };
            call(&bars, "setSystemBarsAppearance", "(II)V", &[JValue::Int(appearance), JValue::Int(LIGHT_BARS)]);
        }
    }

    /// Puts everything around the system's bars and the keyboard.
    fn arrange(&mut self) {
        let typing_in_page = self.keyboard > 0. && !self.search.open;
        let below = if typing_in_page {
            self.keyboard
        } else if self.bar_is_away {
            self.bottom
        } else {
            self.bottom + PILL + 2. * AIR
        };
        self.stage.margins(0., self.top, 0., below);
        self.bar.margins(0., 0., 0., self.bottom);
        self.bar.show(!typing_in_page);
        self.search.room(self.top, self.keyboard.max(self.bottom));
        self.settled_at = Instant::now();
        self.scrolled = 0.;
    }

    fn draw_bar(&mut self) {
        let space = self.store.focused_space();
        let first = space.title.chars().next().map(|letter| letter.to_uppercase().collect::<String>()).unwrap_or_default();
        self.space_button.set_text(if space.emoji.is_empty() { &first } else { &space.emoji });
        let tab = self.store.selected();
        let url = tab.and_then(|tab| self.store.item(tab)).and_then(|item| item.tab()).map(|tab| tab.url.as_str()).unwrap_or_default();
        let shown = match typed_url::display_host(url) {
            _ if InternalPage::parse(url).is_some() => t("Settings").to_owned(),
            Some(host) if url.starts_with("http://") => format!("{} · {host}", t("Not secure")),
            Some(host) => host,
            None => t("Search or Enter URL…").to_owned(),
        };
        self.address.set_text(&shown);
        let page = tab.and_then(|tab| self.pages.get(tab));
        self.progress.show(page.is_some_and(|page| page.loading));
        self.progress.stretch(page.map_or(0., |page| page.progress as f32 / 100.));
    }

    fn draw_panel(&mut self) {
        if self.panel.open {
            self.draw_panel_now();
        }
    }

    fn draw_panel_now(&mut self) {
        self.panel.draw(&self.main, &self.look, &mut self.said, &self.store, &self.pages, &self.cache, self.top, self.bottom);
    }

    /// Brings the selected tab's page to the front, loading it if it isn't.
    fn show_selected(&mut self) {
        let tab = self.store.selected();
        if let Some((tab, page)) = tab.and_then(|tab| Some((tab, self.settings_page(tab)?))) {
            self.show_settings(tab, page);
            return;
        }
        let still_there = tab.is_some_and(|tab| self.pages.is_loaded(tab));
        if tab != self.staged || !still_there {
            self.settings_shown = false;
            if let Some(before) = self.staged.and_then(|before| self.pages.get(before)) {
                pages::ask(&before.view, "onPause");
            }
            self.stage.clear();
            if let Some(tab) = tab {
                let url = self.store.item(tab).and_then(|item| item.tab()).map(|tab| tab.url.clone()).unwrap_or_default();
                let view = match self.pages.get(tab) {
                    Some(page) => page.view.clone(),
                    None => self.pages.open(&self.main, tab, Some(&url)),
                };
                self.stage.add(&view, sized(FILL, FILL));
                pages::ask(&view, "onResume");
                self.pages.shown(tab);
            } else {
                self.draw_empty();
            }
            self.staged = tab;
            self.bring_bar_back();
        }
        self.draw_bar();
    }

    /// The page of the settings that a tab shows, if it isn't a website.
    fn settings_page(&self, tab: Id) -> Option<SettingsPage> {
        settings::page_of(&self.store.item(tab)?.tab()?.url)
    }

    fn show_settings(&mut self, tab: Id, page: SettingsPage) {
        if !self.settings_shown || self.staged != Some(tab) {
            if let Some(before) = self.staged.and_then(|before| self.pages.get(before)) {
                pages::ask(&before.view, "onPause");
            }
            self.stage.clear();
            // The website it was on, if it had one.
            self.pages.close(tab);
            self.stage.add(&self.settings_view.whole, sized(FILL, FILL));
            self.settings_shown = true;
            self.staged = Some(tab);
            self.bring_bar_back();
        }
        let settings = self.settings.settings();
        let versions = self.versions();
        let is_default_browser = call(&self.main, "isDefaultBrowser", "()Z", &[]).and_then(|is| is.z().ok()).unwrap_or_default();
        let facts = Facts {
            store: &self.store,
            settings: &settings,
            visited: self.history.entries().len(),
            is_default_browser,
            dark: self.is_dark(),
            versions: &versions,
        };
        self.settings_view.draw(&self.main, &self.look, &mut self.said, page, &facts);
        self.draw_bar();
    }

    /// For "About", and for a bug report.
    fn versions(&self) -> [(&'static str, String); 3] {
        let words = |object: Option<JObject<'static>>| object.map(|object| string(&mut java::env(), &object.into())).unwrap_or_default();
        let engine = words(get(&self.main, "engine", "()Ljava/lang/String;", &[]));
        let android = words(Some(java::constant("android/os/Build$VERSION", "RELEASE", "Ljava/lang/String;")));
        [("Version", env!("CARGO_PKG_VERSION").to_owned()), ("Chromium", engine), ("System", format!("Android {android}"))]
    }

    /// Goes to the space's tab for them, or opens one.
    fn open_settings(&mut self, page: SettingsPage) {
        // They are the normal tabs' too.
        self.show_private(false);
        let now = Timestamp::now();
        let open = self.store.selected().filter(|&tab| self.settings_page(tab).is_some());
        let open = open.or_else(|| self.store.tabs_in_focused_space().into_iter().find(|&tab| self.settings_page(tab).is_some()));
        match open {
            Some(tab) => {
                self.store.note_url(tab, &page.url());
                self.store.select(tab, now);
            }
            None => {
                self.store.open_tab(&page.url(), Placement::Foreground, now);
            }
        }
        self.close_panel();
        self.refresh();
    }

    fn change(&mut self, change: Change) {
        self.settings.change(change);
        let settings = self.settings.settings();
        match change {
            Change::Language(language) => language::speak(&language.tag(&self.system_language)),
            Change::Appearance(appearance) => {
                // UiModeManager's numbers. The first one leaves it to the system.
                let mode = match appearance {
                    Appearance::Automatic => 0,
                    Appearance::Light => 1,
                    Appearance::Dark => 2,
                };
                call(&self.main, "theme", "(I)V", &[JValue::Int(mode)]);
            }
            _ => {}
        }
        if let Some(aside) = &mut self.aside {
            aside.store.set_settings(settings.clone());
        }
        self.store.set_settings(settings);
        self.refresh();
    }

    /// A space with no tab in front shows its name.
    fn draw_empty(&self) {
        let space = self.store.focused_space();
        let middle = View::column(&self.main);
        middle.gravity(MIDDLE);
        let emoji = View::text(&self.main, &space.emoji, 44., self.look.ink(1.));
        emoji.gravity(MIDDLE);
        middle.add(&emoji, sized(FILL, WRAP));
        let name = View::text(&self.main, &space.title, 20., self.look.ink(0.6)).bold();
        name.gravity(MIDDLE);
        middle.add(&name, sized(FILL, WRAP).margins(24., 8., 24., 0.));
        if self.is_private {
            let lines = [
                "Arcus keeps no history or tabs from here. Cookies are erased when you close the private tabs.",
                "Your downloads stay. Websites and your network can still see what you do.",
            ];
            for line in lines {
                let line = View::text(&self.main, t(line), 14., self.look.ink(0.6)).several_lines();
                line.gravity(MIDDLE);
                middle.add(&line, sized(FILL, WRAP).margins(32., 12., 32., 0.));
            }
        }
        middle.on_tap((Scope::Always as i64) << 32 | self.said.messages[Scope::Always as usize].iter().position(|message| *message == Message::NewTab).unwrap_or(0) as i64);
        self.stage.add(&middle, sized(FILL, FILL));
    }

    /// After anything that changes the tabs or the space.
    fn refresh(&mut self) {
        if self.look.0 != self.space_paint() {
            self.paint();
            if self.staged.is_none() {
                self.stage.clear();
                self.draw_empty();
            }
        }
        self.show_selected();
        self.draw_panel();
    }

    fn toast(&self, words: &str) {
        let words = text(words);
        let toast = call_static(
            "android/widget/Toast",
            "makeText",
            "(Landroid/content/Context;Ljava/lang/CharSequence;I)Landroid/widget/Toast;",
            &[JValue::Object(&self.main), JValue::Object(&words), JValue::Int(0)],
        );
        if let Some(toast) = toast.and_then(|toast| toast.l().ok()) {
            call(&toast, "show", "()V", &[]);
        }
    }

    // The pill goes away as a page scrolls down, and comes back as it scrolls up

    fn page_scrolled(&mut self, from: i32, to: i32) {
        if self.settled_at.elapsed() < SETTLING || self.keyboard > 0. {
            return;
        }
        let step = (to - from) as f32 / density();
        // A change of direction starts over.
        self.scrolled = if (step > 0.) == (self.scrolled > 0.) { self.scrolled + step } else { step };
        if self.scrolled > SCROLL_TO_HIDE && !self.bar_is_away {
            self.bar_is_away = true;
            // First the page grows, then the pill leaves it.
            self.arrange();
            self.bar.glide(0., self.bar.height() + self.bottom * density(), 1., None);
        } else if self.scrolled < -SCROLL_TO_SHOW || (to <= 0 && step < 0.) {
            self.bring_bar_back();
        }
    }

    fn bring_bar_back(&mut self) {
        if self.bar_is_away {
            self.bar_is_away = false;
            self.settled_at = Instant::now();
            let after = self.said.say(Scope::Ends, Message::BarIsBack);
            self.bar.glide(0., 0., 1., Some(after));
        }
    }

    // Drags

    fn is_throw(speed: f32) -> bool {
        speed.abs() > THROW * density()
    }

    fn drag_bar(&mut self, drag: Drag) {
        match drag {
            Drag::Moved { x, y } => {
                let axis = *self.axis.get_or_insert(if x.abs() > y.abs() { Axis::Across } else { Axis::Along });
                match axis {
                    Axis::Across => self.stage.shift(x, 0.),
                    Axis::Along => {
                        if !self.panel.open {
                            self.panel.prepare();
                            self.draw_panel_now();
                            self.panel.open = true;
                        }
                        self.panel.follow(self.root.height() + y);
                    }
                }
            }
            Drag::Ended { x, y, speed_x, speed_y } => match self.axis.take() {
                Some(Axis::Across) => {
                    let far = x.abs() > self.root.width() * 0.3 || (Self::is_throw(speed_x) && speed_x * x > 0.);
                    if far && self.store.tabs_on_screen().len() > 1 {
                        let forward = x < 0.;
                        let after = self.said.say(Scope::Ends, Message::TabSlid { forward });
                        let width = self.root.width();
                        self.stage.glide(if forward { -width } else { width }, 0., 1., Some(after));
                    } else {
                        self.stage.glide(0., 0., 1., None);
                    }
                }
                Some(Axis::Along) if speed_y < 0. && Self::is_throw(speed_y) || -y > self.root.height() * 0.3 => self.panel.come_up(),
                Some(Axis::Along) => self.close_panel(),
                None => {}
            },
            Drag::Canceled => match self.axis.take() {
                Some(Axis::Across) => self.stage.glide(0., 0., 1., None),
                Some(Axis::Along) => self.close_panel(),
                None => {}
            },
        }
    }

    fn drag_panel(&mut self, drag: Drag) {
        match drag {
            Drag::Moved { x, y } => {
                let axis = *self.axis.get_or_insert(if x.abs() > y.abs() { Axis::Across } else { Axis::Along });
                match axis {
                    // With nowhere to go, it only gives a little.
                    Axis::Across => self.panel.slide(if self.store.spaces().len() > 1 { x } else { x / 5. }),
                    Axis::Along => self.panel.follow(y),
                }
            }
            Drag::Ended { x, y, speed_x, speed_y } => match self.axis.take() {
                Some(Axis::Across) => {
                    let far = x.abs() > self.root.width() * 0.3 || (Self::is_throw(speed_x) && speed_x * x > 0.);
                    if far && self.store.spaces().len() > 1 {
                        let forward = x < 0.;
                        let after = self.said.say(Scope::Ends, Message::SpaceSlid { forward });
                        let width = self.root.width();
                        self.panel.glide(if forward { -width } else { width }, Some(after));
                    } else {
                        self.panel.glide(0., None);
                    }
                }
                Some(Axis::Along) if y > self.root.height() * 0.25 || (speed_y > 0. && Self::is_throw(speed_y)) => self.close_panel(),
                Some(Axis::Along) => self.panel.come_up(),
                None => {}
            },
            Drag::Canceled => match self.axis.take() {
                Some(Axis::Across) => self.panel.glide(0., None),
                Some(Axis::Along) => self.panel.come_up(),
                None => {}
            },
        }
    }

    fn drag_sheet(&mut self, drag: Drag) {
        match drag {
            Drag::Moved { y, .. } => self.sheet.follow(y),
            Drag::Ended { y, speed_y, .. } if self.sheet.is_far(y) || (speed_y > 0. && Self::is_throw(speed_y)) => self.sheet.close(&mut self.said),
            _ => self.sheet.settle(),
        }
    }

    // Opening and closing what covers the page

    fn open_panel(&mut self) {
        self.panel.prepare();
        self.draw_panel_now();
        self.panel.follow(self.root.height());
        self.panel.come_up();
    }

    fn close_panel(&mut self) {
        if self.panel.open {
            self.panel.go_down(self.root.height(), &mut self.said);
        }
    }

    fn open_search(&mut self, new_tab: bool) {
        self.close_panel();
        let url = self.selected_url().filter(|_| !new_tab).unwrap_or_default();
        self.search.field.keyboard_learns(!self.is_private);
        self.search.show(&self.look, &url, new_tab);
        self.suggest();
    }

    fn close_everything(&mut self) {
        self.sheet.close(&mut self.said);
        self.search.close(&mut self.said);
        self.close_panel();
    }

    fn back(&mut self) {
        if self.sheet.open {
            self.sheet.close(&mut self.said);
        } else if self.search.open {
            self.search.close(&mut self.said);
        } else if self.panel.open {
            self.close_panel();
        } else if let Some(page) = self.selected_page().filter(|page| pages::can_go_back(page)) {
            pages::ask(&page, "goBack");
        } else if let Some(tab) = self.store.selected().filter(|&tab| self.settings_page(tab).is_some() || self.was_opened_by_a_loaded_tab(tab)) {
            // The settings close, and a tab that a link opened goes back to the page with the link.
            self.close_tab(tab);
        } else {
            call(&self.main, "moveTaskToBack", "(Z)Z", &[true.into()]);
        }
    }

    fn was_opened_by_a_loaded_tab(&self, tab: Id) -> bool {
        let opener = self.store.item(tab).and_then(|item| item.tab()).and_then(|tab| tab.referrer_id);
        self.store.section(tab) == Some(Section::Today) && opener.is_some_and(|opener| self.pages.is_loaded(opener))
    }

    // Tabs

    fn selected_page(&self) -> Option<View> {
        self.store.selected().and_then(|tab| self.pages.get(tab)).map(|page| page.view.clone())
    }

    fn url_of(&self, tab: Id) -> Option<String> {
        let url = self.store.item(tab).and_then(|item| item.tab()).map(|tab| tab.url.clone()).filter(|url| !url.is_empty() && url != "about:blank")?;
        Some(InternalPage::parse(&url).map_or(url, InternalPage::address))
    }

    fn selected_url(&self) -> Option<String> {
        self.store.selected().and_then(|tab| self.url_of(tab))
    }

    fn open_tab(&mut self, url: &str, placement: Placement) {
        self.store.open_tab(url, placement, Timestamp::now());
        self.refresh();
    }

    fn close_tab(&mut self, tab: Id) {
        let how = self.store.close(tab, false, |other| self.pages.is_loaded(other), Timestamp::now());
        // A favorite that would keep running on a computer rests here: memory is short.
        if how != Closed::Nothing {
            self.pages.close(tab);
        }
        self.refresh();
    }

    fn close_pages(&mut self, tabs: Vec<Id>) {
        for tab in tabs {
            self.pages.close(tab);
        }
        self.refresh();
    }

    /// Where a search or an address goes: the tab in front, or a new one.
    fn go(&mut self, url: &str) {
        let new_tab = self.search.new_tab;
        self.search.close(&mut self.said);
        if let Some(page) = settings::page_of(url).filter(|_| self.is_private) {
            self.open_settings(page);
            return;
        }
        match self.store.selected().filter(|_| !new_tab) {
            Some(tab) => {
                let was_loaded = self.pages.is_loaded(tab);
                self.store.note_url(tab, url);
                self.refresh();
                if let Some(page) = self.selected_page().filter(|_| was_loaded) {
                    pages::load(&page, url);
                }
            }
            None => self.open_tab(url, Placement::Foreground),
        }
    }

    fn page_said(&mut self, tab: Id, event: PageEvent) {
        let is_selected = self.store.selected() == Some(tab);
        match event {
            PageEvent::Started(url) => {
                if let Some(page) = self.pages.get_mut(tab) {
                    (page.loading, page.progress) = (true, 5);
                }
                self.moved(tab, &url);
                if is_selected {
                    self.bring_bar_back();
                }
            }
            PageEvent::Moved(url) => self.moved(tab, &url),
            PageEvent::Finished(url) => {
                if let Some(page) = self.pages.get_mut(tab) {
                    page.loading = false;
                }
                let title = self.store.item(tab).and_then(|item| item.tab()).map(|tab| tab.saved_title.clone()).unwrap_or_default();
                self.history.visited(&url, &title, Timestamp::now());
                self.history_changed = true;
            }
            PageEvent::Title(title) => {
                self.store.note_title(tab, &title);
                self.draw_panel();
            }
            PageEvent::Progress(progress) => {
                if let Some(page) = self.pages.get_mut(tab) {
                    page.progress = progress;
                    page.loading &= progress < 100;
                }
            }
            PageEvent::Icon => self.draw_panel(),
            PageEvent::Closed => {
                self.close_tab(tab);
                return;
            }
            PageEvent::Gone => {
                self.pages.close(tab);
                if is_selected {
                    self.show_selected();
                }
                return;
            }
            PageEvent::External(url) => {
                let scheme = url.split(':').next().unwrap_or_default().to_owned();
                self.ask(&t_with("Open this {} link in another app?", &scheme), "", t("Open"), Message::OpenOutside(url));
            }
            PageEvent::LinkHeld(url) => {
                let title = url.clone();
                self.menu(
                    &title,
                    vec![
                        (t("Open Link in New Tab").to_owned(), Message::OpenLink(url.clone())),
                        (t("Copy Link").to_owned(), Message::CopyLink(url.clone())),
                        (t("Share").to_owned(), Message::ShareLink(url)),
                    ],
                );
            }
            PageEvent::Download(name) if name.is_empty() => self.toast(t("This file can't be downloaded here yet")),
            PageEvent::Download(name) => self.toast(&t_with("Downloading {}", &name)),
            PageEvent::NotSecure(host) => self.toast(&t_with("The connection to {} isn't secure. The page was stopped.", &host)),
            PageEvent::Scrolled { from, to } => {
                if is_selected {
                    self.page_scrolled(from, to);
                }
                return;
            }
        }
        if is_selected {
            self.draw_bar();
        }
    }

    fn moved(&mut self, tab: Id, url: &str) {
        if url != "about:blank" && !url.is_empty() {
            self.store.note_url(tab, url);
        }
    }

    // The search

    fn suggest(&mut self) {
        if !self.search.open {
            return;
        }
        let now = Timestamp::now();
        let typed = self.search.typed().to_owned();
        let completion = suggestions::complete(&typed, &self.history, now);
        let engine = self.settings.settings().search_engine;
        let mut found = suggestions::suggest(&typed, completion.as_ref(), &self.store, &self.history, engine, None, now);
        found.retain(|suggestion| search::fits_a_phone(suggestion) && (!self.is_private || search::fits_private_tabs(suggestion)));
        self.search.suggestions = found;

        let page = self.selected_page().filter(|_| !self.search.new_tab && typed.is_empty());
        let actions = page.map_or_else(Vec::new, |page| {
            let mut actions = Vec::new();
            if pages::can_go_forward(&page) {
                actions.push(("forward", t("Go Forward"), Message::Do(Action::GoForward)));
            }
            actions.push(("reload", t("Refresh the Page"), Message::Do(Action::Reload)));
            if !self.is_private {
                actions.push(("pin", t("Pin/Unpin Tab"), Message::Do(Action::PinTab)));
            }
            actions.push(("copy", t("Copy URL"), Message::Do(Action::CopyUrl)));
            actions.push(("share", t("Share"), Message::Share));
            actions
        });
        self.search.draw(&self.main, &self.look, &mut self.said, actions);
    }

    fn enter(&mut self) {
        let typed = self.search.typed().trim().to_owned();
        if !typed.is_empty() {
            self.pick(0);
        } else if self.search.before.is_empty() {
            self.search.close(&mut self.said);
        } else {
            self.act(Action::Reload);
        }
    }

    fn pick(&mut self, at: usize) {
        let Some(suggestion) = self.search.suggestions.get(at).cloned() else { return };
        match suggestion.target {
            Target::Open(url) => {
                self.history.typed(&url, Timestamp::now());
                self.history_changed = true;
                self.go(&url);
            }
            Target::Search(url) => self.go(&url),
            Target::SwitchTo(tab) => {
                self.search.close(&mut self.said);
                self.store.select(tab, Timestamp::now());
                self.refresh();
            }
            Target::Run(action) => self.act(action),
        }
    }

    // Commands

    /// One of the computer's commands, on the tab in front.
    fn act(&mut self, action: Action) {
        self.search.close(&mut self.said);
        let page = self.selected_page();
        let tab = self.store.selected();
        match (action, page, tab) {
            (Action::Reload, Some(page), _) => pages::ask(&page, "reload"),
            (Action::GoBack, Some(page), _) => pages::ask(&page, "goBack"),
            (Action::GoForward, Some(page), _) => pages::ask(&page, "goForward"),
            (Action::CopyUrl, _, Some(tab)) => self.hear(Message::CopyAddress(tab)),
            (Action::PinTab, _, Some(tab)) => self.hear(Message::Pin(tab)),
            (Action::FavoriteTab, _, Some(tab)) => self.hear(Message::Favorite(tab)),
            (Action::CloseTab, _, Some(tab)) => self.close_tab(tab),
            (Action::ReopenClosedTab, ..) => {
                self.store.reopen_last(Timestamp::now());
                self.refresh();
            }
            (Action::ClearToday, ..) => self.hear(Message::ClearToday),
            (Action::NewSpace, ..) => self.hear(Message::NewSpace),
            (Action::Settings, ..) => self.open_settings(SettingsPage::General),
            (Action::NextTheme, ..) => {
                self.store.next_theme();
                self.refresh();
            }
            _ => {}
        }
    }

    fn copy(&self, words: &str, said: &'static str) {
        let words = text(words);
        let clip = call_static(
            "android/content/ClipData",
            "newPlainText",
            "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;",
            &[JValue::Object(&words), JValue::Object(&words)],
        );
        let service = text("clipboard");
        let clipboard = get(&self.main, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&service)]);
        if let (Some(clip), Some(clipboard)) = (clip.and_then(|clip| clip.l().ok()), clipboard) {
            call(&clipboard, "setPrimaryClip", "(Landroid/content/ClipData;)V", &[JValue::Object(&clip)]);
            self.toast(t(said));
        }
    }

    fn share(&self, url: &str) {
        call(&self.main, "share", "(Ljava/lang/String;)V", &[JValue::Object(&text(url))]);
    }

    fn menu(&mut self, title: &str, choices: Vec<(String, Message)>) {
        self.sheet.show(&self.main, &self.look, &mut self.said, title, choices, self.bottom);
    }

    fn ask(&mut self, question: &str, detail: &str, yes: &str, message: Message) {
        self.said.forget(Scope::Question);
        let what = self.said.say(Scope::Question, message);
        let texts = [question, detail, yes, t("Cancel")].map(text);
        let [question, detail, yes, no] = [0, 1, 2, 3].map(|at| JValue::Object(&texts[at]));
        call(&self.main, "ask", "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;J)V", &[question, detail, yes, no, JValue::Long(what)]);
    }

    fn ask_text(&mut self, question: &str, before: &str, message: Message) {
        self.said.forget(Scope::Question);
        let what = self.said.say(Scope::Question, message);
        let texts = [question, before, t("Save"), t("Cancel")].map(text);
        let [question, before, yes, no] = [0, 1, 2, 3].map(|at| JValue::Object(&texts[at]));
        call(&self.main, "askText", "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;J)V", &[question, before, yes, no, JValue::Long(what)]);
    }

    fn answered(&mut self, message: Message, text: &str) {
        match message {
            Message::Name(item) => self.store.rename(item, text),
            Message::SpaceName(space) => self.store.rename_space(space, text),
            Message::SpaceEmoji(space) => {
                let current = self.store.space(space).map(|space| space.emoji.clone()).unwrap_or_default();
                self.store.set_space_emoji(space, &emoji::picked(text, &current));
            }
            Message::NewSpace => {
                self.store.add_space(text, Timestamp::now());
            }
            _ => return,
        }
        self.refresh();
    }

    fn hear(&mut self, message: Message) {
        // Anything chosen in a menu closes it, unless it leads to another one.
        let leads_on = matches!(message, Message::MoveMenu(_) | Message::ColorMenu(_) | Message::Save | Message::SheetClosed | Message::BarIsBack);
        if self.sheet.open && !leads_on {
            self.sheet.close(&mut self.said);
        }
        let now = Timestamp::now();
        match message {
            Message::OpenSearch => self.open_search(self.store.selected().is_none()),
            Message::NewTab => self.open_search(true),
            Message::TogglePanel => self.open_panel(),
            Message::BarIsBack => {
                if !self.bar_is_away {
                    self.arrange();
                }
            }
            Message::TabSlid { forward } => {
                self.store.step_tab(forward, now);
                self.refresh();
                let width = self.root.width();
                self.stage.shift(if forward { width } else { -width }, 0.);
                self.stage.glide(0., 0., 1., None);
                self.stage.knock();
            }

            Message::PanelClosed => self.panel.closed(),
            Message::SpaceSlid { forward } => {
                self.store.step_space(forward);
                self.refresh();
                let width = self.root.width();
                self.panel.slide(if forward { width } else { -width });
                self.panel.glide(0., None);
                self.root.knock();
            }
            Message::Select(tab) => {
                self.store.select(tab, now);
                self.close_panel();
                self.refresh();
            }
            Message::CloseTab(tab) => self.close_tab(tab),
            Message::ToggleFolder(folder) => {
                self.store.toggle_folder(folder);
                self.draw_panel();
            }
            Message::ClearToday => {
                let gone = self.store.clear_today(&HashSet::new(), now);
                self.close_pages(gone);
            }
            Message::Space(space) => {
                self.store.focus_space(space);
                self.refresh();
            }

            Message::CloseSearch => self.search.close(&mut self.said),
            Message::SearchClosed => self.search.closed(),
            Message::Enter => self.enter(),
            Message::Pick(at) => self.pick(at),

            Message::CloseSheet => {}
            Message::SheetClosed => self.sheet.closed(),
            Message::TabMenu(tab) => self.tab_menu(tab),
            Message::FolderMenu(folder) => {
                let name = self.store.item(folder).map(|item| item.display_title()).unwrap_or_default();
                self.menu(&name, vec![(t("Rename…").to_owned(), Message::AskName(folder)), (t("Delete Folder").to_owned(), Message::DeleteFolder(folder))]);
            }
            Message::SpaceMenu(space) => self.space_menu(space),
            Message::MoveMenu(tab) => {
                let here = self.store.space_of(tab).map(|space| space.id);
                let spaces = self.store.spaces().iter().filter(|space| Some(space.id) != here);
                let choices = spaces.map(|space| (format!("{} {}", space.emoji, space.title), Message::Move { tab, space: space.id })).collect();
                self.menu(&t_with("Move to {}", "…"), choices);
            }
            Message::MainMenu => {
                let mut choices = vec![("New Private Tab", Message::NewPrivateTab)];
                if self.is_private {
                    choices.push(("Back to Normal Tabs", Message::NormalTabs));
                    choices.push(("Close Private Tabs", Message::ClosePrivateTabs));
                } else {
                    if self.aside.is_some() {
                        choices.push(("Private Tabs", Message::PrivateTabs));
                    }
                    choices.push(("Settings", Message::Settings(SettingsPage::General)));
                    choices.push(("New Space", Message::NewSpace));
                }
                choices.push(("Reopen Closed Tab", Message::Do(Action::ReopenClosedTab)));
                self.menu("Arcus", choices.into_iter().map(|(name, message)| (t(name).to_owned(), message)).collect());
            }
            Message::NewPrivateTab => {
                if self.show_private(true) {
                    self.open_search(true);
                }
            }
            Message::PrivateTabs => {
                self.show_private(true);
            }
            Message::NormalTabs => {
                self.show_private(false);
            }
            Message::ClosePrivateTabs => self.forget_private(),
            Message::ColorMenu(space) => {
                let dark = self.is_dark();
                self.sheet.show_colors(&self.main, &self.look, &mut self.said, t("Colors"), |theme| Message::SpaceTheme(space, theme), dark, self.bottom);
            }

            Message::Settings(page) => self.open_settings(page),
            Message::Choose(choice) => {
                let options = choice.options(&self.settings.settings()).into_iter();
                let choices = options.map(|(change, name, chosen)| (format!("{}{}", t(name), if chosen { "  ✓" } else { "" }), Message::Set(change)));
                self.menu(t(choice.title()), choices.collect());
            }
            Message::Set(change) => self.change(change),
            Message::MakeDefaultBrowser => {
                call(&self.main, "makeDefaultBrowser", "()V", &[]);
            }
            Message::AskClearHistory => {
                let detail = t("The search will no longer suggest the pages you visited. Open tabs stay.");
                self.ask(t("Clear your history?"), detail, t("Clear"), Message::ClearHistory);
            }
            Message::ClearHistory => {
                self.history.clear();
                self.history_changed = true;
                self.refresh();
            }
            Message::CopyDetails => {
                let details: String = self.versions().iter().map(|(name, value)| format!("{name}: {value}\n")).collect();
                self.copy(&details, "Copied the details");
            }
            Message::Visit(url) => self.open_tab(&url, Placement::Foreground),

            Message::Do(action) => self.act(action),
            Message::Share => {
                self.search.close(&mut self.said);
                if let Some(url) = self.selected_url() {
                    self.share(&url);
                }
            }
            Message::Pin(tab) => {
                self.store.toggle_pinned(tab);
                self.refresh();
            }
            Message::Favorite(tab) => {
                self.store.toggle_favorite(tab);
                self.refresh();
            }
            Message::CopyAddress(tab) => {
                if let Some(url) = self.url_of(tab) {
                    self.copy(&url, "Copied the URL");
                }
            }
            Message::Move { tab, space } => {
                self.store.move_to_space(tab, space);
                self.refresh();
            }
            Message::AskName(item) => {
                let name = self.store.item(item).map(|item| item.display_title()).unwrap_or_default();
                self.ask_text(t("Name"), &name, Message::Name(item));
            }
            Message::DeleteFolder(folder) => {
                let gone = self.store.delete_folder(folder, now);
                self.close_pages(gone);
            }
            Message::NewSpace => self.ask_text(t("New space's name"), "", Message::NewSpace),
            Message::AskSpaceName(space) => {
                let name = self.store.space(space).map(|space| space.title.clone()).unwrap_or_default();
                self.ask_text(t("Space's name"), &name, Message::SpaceName(space));
            }
            Message::AskSpaceEmoji(space) => {
                let current = self.store.space(space).map(|space| space.emoji.clone()).unwrap_or_default();
                self.ask_text(t("Emoji"), &current, Message::SpaceEmoji(space));
            }
            Message::SpaceTheme(space, theme) => {
                self.store.set_space_theme(space, theme);
                self.refresh();
            }
            Message::AskDeleteSpace(space) => {
                let name = self.store.space(space).map(|space| space.title.clone()).unwrap_or_default();
                let detail = t("Its tabs go to the archive. Its folders are removed.");
                self.ask(&t_with("Delete {}?", &name), detail, t("Delete"), Message::DeleteSpace(space));
            }
            Message::DeleteSpace(space) => {
                let gone = self.store.delete_space(space, now);
                self.close_pages(gone);
            }
            Message::OpenLink(url) => {
                if let Some(source) = self.store.selected() {
                    self.open_tab(&url, Placement::FromLink { source, background: false });
                }
            }
            Message::CopyLink(url) => self.copy(&url, "Copied the link"),
            Message::ShareLink(url) => self.share(&url),
            Message::OpenOutside(url) => {
                let opened = call(&self.main, "openOutside", "(Ljava/lang/String;)Z", &[JValue::Object(&text(&url))]).and_then(|opened| opened.z().ok());
                if opened != Some(true) {
                    self.toast(t("No app opens this link"));
                }
            }

            Message::Save => {
                self.save_is_due = false;
                self.save();
            }
            // These come with a finger or a text.
            Message::BarDrag | Message::PanelDrag | Message::SheetDrag | Message::Name(_) | Message::SpaceName(_) | Message::SpaceEmoji(_) => {}
        }
    }

    fn tab_menu(&mut self, tab: Id) {
        let Some(name) = self.store.item(tab).map(|item| item.display_title()) else { return };
        let section = self.store.section(tab);
        let pin = if section == Some(Section::Pinned) { t("Unpin Tab") } else { t("Pin Tab") };
        let favorite = if section == Some(Section::Favorites) { t("Remove from Favorites") } else { t("Add to Favorites") };
        let mut choices = Vec::new();
        // A private tab has nowhere to stay.
        if !self.is_private {
            choices.push((pin.to_owned(), Message::Pin(tab)));
            choices.push((favorite.to_owned(), Message::Favorite(tab)));
        }
        choices.push((t("Rename…").to_owned(), Message::AskName(tab)));
        choices.push((t("Copy URL").to_owned(), Message::CopyAddress(tab)));
        if self.store.spaces().len() > 1 {
            choices.push((t_with("Move to {}", "…"), Message::MoveMenu(tab)));
        }
        choices.push((t("Close Tab").to_owned(), Message::CloseTab(tab)));
        self.root.knock();
        self.menu(&name, choices);
    }

    fn space_menu(&mut self, space: Id) {
        if self.is_private {
            return;
        }
        let Some(name) = self.store.space(space).map(|space| space.title.clone()) else { return };
        let mut choices = vec![
            (t("Rename Space").to_owned(), Message::AskSpaceName(space)),
            (t("Emoji").to_owned(), Message::AskSpaceEmoji(space)),
            (t("Colors").to_owned(), Message::ColorMenu(space)),
        ];
        if self.store.spaces().len() > 1 {
            choices.push((t("Delete Space").to_owned(), Message::AskDeleteSpace(space)));
        }
        self.menu(&name, choices);
    }
}
