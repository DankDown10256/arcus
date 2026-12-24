//! The window and everything it does. The store decides, Chromium shows pages, and this ties them together.

use std::{
    collections::{HashMap, HashSet},
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use arcus_core::{
    Id, Timestamp,
    actions::Action,
    close_successor::PinnedClose,
    downloads::Downloads,
    extensions::{self, Extensions},
    history::{self, History},
    internal::{InternalPage, SettingsPage},
    language::{self, Language, t, t_with},
    model::{SidebarDocument, SidebarItem},
    paths::Paths,
    permissions::Permissions,
    persistence::JsonFile,
    session::{FLOATING_MARGIN, SIDEBAR_MAX_WIDTH, SIDEBAR_MIN_WIDTH, Session, SidebarMode, floating_sidebar_is_out, wants_gnome_keyring},
    settings::{Change, Settings, SettingsFile, wanted_language},
    store::{Closed, Placement, Section, Store},
    theme::SpaceTheme,
    typed_url, zoom,
};
use futures::{StreamExt, channel::mpsc::UnboundedReceiver};
use gpui::{
    Animation, AnimationExt, App, ClipboardItem, Context, CursorStyle, Decorations, DispatchPhase, DragMoveEvent, Empty, Entity, FocusHandle, FontWeight, HitboxBehavior, Image, MouseButton,
    MouseDownEvent, MouseExitEvent, MouseMoveEvent, PathPromptOptions, Pixels, Point, ResizeEdge, SharedString, Size, StyleRefinement, Subscription, Task, Window,
    WindowAppearance, WindowBounds, WindowHandle, canvas, div, ease_out_quint, prelude::*, px,
};

use crate::{
    bars::{CommandBar, Mode, Naming},
    chromium::{self, AskKind, CopiedImage, Engine, Event, FilePick, Page, PageEvent, PageId},
    clipboard,
    downloads::DownloadsPanel,
    favicons::Favicons,
    menu::Menu,
    page_view::PageView,
    passwords::{Attempt, Offer, Vault, Waiting},
    questions::Question,
    sidebar::{SidebarView, moves_window},
    style::{Look, shadow},
    text_field::{Changed, TextField},
    updates::Update,
};

/// Arc's room around the page.
const PAGE_MARGIN: f32 = 10.;
const PAGE_CORNER: f32 = 6.;
/// Around the window: its shadow, and where the mouse can take its edge.
const FRAME: f32 = 10.;
const WINDOW_CORNER: f32 = 12.;
const SLIDE_TIME: Duration = Duration::from_millis(180);
const SESSION_FILE: &str = "arcus-session.json";
const SETTINGS_FILE: &str = "settings.json";
const EXTENSIONS_FILE: &str = "extensions.json";
const SAVE_DELAY: Duration = Duration::from_millis(400);
const TOAST_TIME: Duration = Duration::from_secs(4);
const AUTO_ARCHIVE_EVERY: Duration = Duration::from_secs(600);
/// How long a tab has to be left alone to go in eco.
const ECO_AFTER: Duration = Duration::from_secs(120);
const ECO_CHECK_EVERY: Duration = Duration::from_secs(20);

/// An action on the tab in front or the window, as the keyboard sends it.
#[derive(Clone, PartialEq, gpui::Action)]
#[action(namespace = arcus, no_json)]
pub struct Run(pub Action);

/// The tab at that place in the sidebar, from 0.
#[derive(Clone, PartialEq, gpui::Action)]
#[action(namespace = arcus, no_json)]
pub struct GoToTab(pub usize);

#[derive(Clone, PartialEq, gpui::Action)]
#[action(namespace = arcus, no_json)]
pub struct GoToSpace(pub usize);

pub struct Files {
    /// Encrypted, and only read once something needs it.
    pub passwords: JsonFile,
    sidebar: JsonFile,
    archive: JsonFile,
    history: JsonFile,
    downloads: JsonFile,
    permissions: JsonFile,
    extensions: JsonFile,
    session: JsonFile,
    settings: JsonFile,
}

impl Files {
    fn new(data: &Path) -> Self {
        Files {
            passwords: JsonFile::new(data, "passwords.json"),
            sidebar: JsonFile::new(data, "sidebar.json"),
            archive: JsonFile::new(data, "archive.json"),
            history: JsonFile::new(data, "history.json"),
            downloads: JsonFile::new(data, "downloads.json"),
            permissions: JsonFile::new(data, "permissions.json"),
            extensions: JsonFile::new(data, EXTENSIONS_FILE),
            session: JsonFile::new(data, SESSION_FILE),
            settings: JsonFile::new(data, SETTINGS_FILE),
        }
    }
}

/// What the data folder holds, read before there is a window.
pub struct Saved {
    is_private: bool,
    store: Store,
    history: History,
    downloads: Downloads,
    permissions: Permissions,
    extensions: Extensions,
    settings_file: SettingsFile,
    files: Files,
    favicons: Favicons,
    data_folder: PathBuf,
}

impl Saved {
    /// Like `wants_gnome_keyring`, for what Chromium has to know as it starts.
    pub fn wanted_language(paths: &Paths) -> Language {
        std::fs::read(paths.data.join(SETTINGS_FILE)).map(|file| wanted_language(&file)).unwrap_or_default()
    }

    /// The folders of the extensions Chromium is to load. It only looks, too.
    pub fn wanted_extensions(paths: &Paths) -> Vec<PathBuf> {
        let items = std::fs::read(paths.data.join(EXTENSIONS_FILE)).map(|file| extensions::read(&file)).unwrap_or_default();
        Extensions::new(items, &paths.data).folders()
    }

    /// Only looks, so it can run while another Arcus has the files.
    pub fn wants_gnome_keyring(paths: &Paths) -> bool {
        std::fs::read(paths.data.join(SESSION_FILE)).is_ok_and(|file| wants_gnome_keyring(&file))
    }

    /// An error means a file is there but can't be read.
    pub fn read(paths: &Paths) -> io::Result<Self> {
        let now = Timestamp::now();
        let files = Files::new(&paths.data);
        let settings_file = SettingsFile::new(files.settings.load()?.unwrap_or_default());
        let document = files.sidebar.load()?.unwrap_or_else(|| SidebarDocument::fresh(now));
        let store =
            Store::new(document, files.archive.load()?.unwrap_or_default(), files.session.load()?.unwrap_or_default(), settings_file.settings(), now);
        let history = History::new(files.history.load()?.unwrap_or_default());
        let downloads = Downloads::new(files.downloads.load()?.unwrap_or_default());
        let permissions = Permissions::new(files.permissions.load()?.unwrap_or_default());
        let extensions = Extensions::new(files.extensions.load()?.unwrap_or_default(), &paths.data);
        extensions.tidy();
        let favicons = Favicons::new(Some(paths.data.join("Favicons")));
        Ok(Saved { is_private: false, store, history, downloads, permissions, extensions, settings_file, files, favicons, data_folder: paths.data.clone() })
    }

    /// What a private window starts with: the settings and the look of `browser`, and nothing it has seen.
    fn private(browser: &Browser) -> Self {
        let now = Timestamp::now();
        let mut document = SidebarDocument::fresh(now);
        for space in &mut document.spaces {
            space.title = t("Private Browsing").to_owned();
            space.theme = SpaceTheme::new(&["#1A1314", "#3B2226"], 0.9, 0.14, "dark");
        }
        let from = browser.store.session();
        let session = Session {
            sidebar_visible: from.sidebar_visible,
            sidebar_on_hover: from.sidebar_on_hover,
            sidebar_width: from.sidebar_width,
            window_width: from.window_width,
            window_height: from.window_height,
            ..Session::default()
        };
        Saved {
            is_private: true,
            store: Store::new(document, Vec::new(), session, browser.settings.clone(), now),
            history: History::default(),
            downloads: Downloads::default(),
            permissions: Permissions::default(),
            extensions: Extensions::new(Vec::new(), &browser.data_folder),
            settings_file: browser.settings_file.clone(),
            files: Files::new(&browser.data_folder),
            favicons: Favicons::new(None),
            data_folder: browser.data_folder.clone(),
        }
    }

    pub fn session(&self) -> &Session {
        self.store.session()
    }
}

pub struct LoadedPage {
    page: Page,
    profile: Option<Id>,
    title: String,
    /// The site it is on, once it is on one.
    host: Option<String>,
    loading: bool,
    /// Also when it is muted.
    playing: bool,
    /// When it last loaded something or played a sound. Between two songs there is a silence.
    last_active: Instant,
    /// It was given files, and may still be sending them.
    has_files: bool,
    progress: f64,
    pub back: bool,
    pub forward: bool,
}

pub struct Browser {
    /// Nothing of this window is written down: its tabs, history and cookies go with it.
    pub is_private: bool,
    pub store: Store,
    pub history: History,
    /// What `settings_file` says, read once. `change_settings` changes both.
    pub settings: Settings,
    settings_file: SettingsFile,
    pub data_folder: PathBuf,
    pub files: Files,
    pub favicons: Favicons,
    pub engine: Engine,
    pages: HashMap<Id, LoadedPage>,

    pub extensions: Extensions,
    pub extension_pictures: HashMap<String, Arc<Image>>,
    /// Their list is open under its button.
    pub extensions_open: bool,
    pub extensions_focus: FocusHandle,

    pub vault: Vault,
    pub vault_waiting: Waiting,
    /// The passwords that go with the field being typed in.
    pub offer: Option<Offer>,
    pub attempts: HashMap<PageId, Attempt>,
    /// The hosts and names whose password isn't to be kept, for this run.
    pub declined: HashSet<(String, String)>,
    pub password_field: Entity<TextField>,
    /// The one the settings show in full.
    pub password_shown: Option<Id>,

    pub permissions: Permissions,
    pub downloads: Downloads,
    /// Chromium's names for the downloads of this run: the page, and its number there.
    pub downloading: HashMap<(PageId, u32), Id>,
    /// Pages whose tab closed during a download. Chromium stops telling about it once its page is gone, so they
    /// close when it is over.
    pub finishing: Vec<Page>,
    pub downloads_panel: Option<DownloadsPanel>,
    pub downloads_focus: FocusHandle,

    pub look: Look,
    pub page_view: Entity<PageView>,
    sidebar_view: Entity<SidebarView>,
    pub command_bar: Option<CommandBar>,
    pub command_field: Entity<TextField>,
    pub find_open: bool,
    pub find_field: Entity<TextField>,
    pub matches: Option<u32>,
    /// The page of Arcus's own in front, as last drawn up by `show_selected`.
    internal_shown: Option<InternalPage>,
    pub history_field: Entity<TextField>,
    /// What the history page lists, while it is in front.
    pub history_rows: Vec<history::Row>,
    /// The space the settings edit. None is the one in front.
    pub settings_space: Option<Id>,
    pub space_field: Entity<TextField>,
    pub emoji_field: Entity<TextField>,
    pub menu: Option<Menu>,
    /// The text, and what will take it away.
    pub toast: Option<(SharedString, Task<()>)>,
    /// The oldest first. Dropped unanswered, one is a no.
    pub questions: Vec<Question>,
    pub update: Option<Update>,
    /// Not known until its setting is shown.
    pub is_default_browser: Option<bool>,
    save_queued: bool,
    /// The mouse has the sidebar out over the page (`SidebarMode::OnHover`).
    sidebar_out: bool,
    /// A page has the whole screen: no sidebar, no margins.
    page_fullscreen: bool,
    /// The window was already full screen when the page asked for it.
    was_fullscreen: bool,
    _subscriptions: Vec<Subscription>,
}

/// The sidebar's edge while it is dragged.
struct SidebarEdge;

pub fn is_dark(window: &Window) -> bool {
    matches!(window.appearance(), WindowAppearance::Dark | WindowAppearance::VibrantDark)
}

/// A private window is dark whatever the settings say, to be told from the others at a glance.
fn look(is_private: bool, store: &Store, settings: &Settings, window: &Window) -> Look {
    let forced = if is_private { Some(true) } else { settings.website_appearance.forces_dark() };
    Look::new(store.focused_space().theme.paint_as(forced, is_dark(window)))
}

impl Browser {
    pub fn new(saved: Saved, engine: Engine, mut events: UnboundedReceiver<Event>, urls: Vec<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let page_view = cx.new(|cx| PageView::new(window, cx));
        let this = cx.entity();
        let sidebar_view = cx.new(|cx| SidebarView::new(&this, cx));
        let command_field = cx.new(TextField::new);
        let find_field = cx.new(TextField::new);
        let history_field = cx.new(TextField::new);
        let space_field = cx.new(TextField::new);
        let emoji_field = cx.new(TextField::new);
        let password_field = cx.new(TextField::new);
        let subscriptions = vec![
            cx.subscribe(&password_field, |_, _, _: &Changed, cx| cx.notify()),
            cx.subscribe_in(&space_field, window, |this, _, _: &Changed, window, cx| this.space_name_typed(window, cx)),
            cx.subscribe_in(&emoji_field, window, |this, _, _: &Changed, window, cx| this.space_emoji_typed(window, cx)),
            cx.subscribe_in(&command_field, window, |this, _, _: &Changed, window, cx| this.update_suggestions(window, cx)),
            cx.subscribe(&find_field, |this, _, _: &Changed, cx| this.find(cx)),
            cx.subscribe(&history_field, |this, _, _: &Changed, cx| this.fill_history(cx)),
            cx.observe_window_appearance(window, |this, window, cx| {
                this.paint_theme(window);
                cx.notify();
            }),
            // Back from the system's settings, say.
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.check_default_browser(window, cx);
                }
            }),
        ];
        let browser = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            // Gone already means there is nothing left to save.
            let _ = browser.update(cx, |this, cx| this.closing(window, cx));
            true
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = events.next().await {
                if this.update_in(cx, |this, window, cx| this.happened(event, window, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(AUTO_ARCHIVE_EVERY).await;
                if this.update_in(cx, |this, window, cx| this.auto_archive(window, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(ECO_CHECK_EVERY).await;
                if this.update(cx, |this, cx| this.rest_pages(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();

        let settings = saved.settings_file.settings();
        let look = look(saved.is_private, &saved.store, &settings, window);
        let mut browser = Browser {
            is_private: saved.is_private,
            store: saved.store,
            history: saved.history,
            settings,
            settings_file: saved.settings_file,
            data_folder: saved.data_folder,
            files: saved.files,
            favicons: saved.favicons,
            engine,
            pages: HashMap::new(),
            extension_pictures: crate::extensions::pictures(&saved.extensions),
            extensions: saved.extensions,
            extensions_open: false,
            extensions_focus: cx.focus_handle(),
            vault: Vault::Closed,
            vault_waiting: Vec::new(),
            offer: None,
            attempts: HashMap::new(),
            declined: HashSet::new(),
            password_field,
            password_shown: None,
            permissions: saved.permissions,
            downloads: saved.downloads,
            downloading: HashMap::new(),
            finishing: Vec::new(),
            downloads_panel: None,
            downloads_focus: cx.focus_handle(),
            look,
            page_view,
            sidebar_view,
            command_bar: None,
            command_field,
            find_open: false,
            find_field,
            matches: None,
            internal_shown: None,
            history_field,
            history_rows: Vec::new(),
            settings_space: None,
            space_field,
            emoji_field,
            menu: None,
            toast: None,
            questions: Vec::new(),
            update: None,
            is_default_browser: None,
            save_queued: false,
            sidebar_out: false,
            page_fullscreen: false,
            was_fullscreen: false,
            _subscriptions: subscriptions,
        };
        if !browser.is_private {
            chromium::tell_store(browser.extensions.for_store());
        }
        browser.auto_archive(window, cx);
        for url in &urls {
            browser.store.open_tab(url, Placement::Foreground, Timestamp::now());
        }
        browser.changed(window, cx);
        browser.focus_page(window, cx);
        if browser.is_private {
            browser.open_command_bar(Mode::NewTab, "", window, cx);
        } else {
            browser.check_for_updates(window, cx);
        }
        browser
    }

    // Private windows

    fn open_private_window(&self, cx: &mut Context<Self>) {
        let saved = Saved::private(self);
        let (engine, events) = self.engine.private();
        let options = crate::window_options(saved.session(), cx);
        let opening = cx.open_window(options, move |window, cx| cx.new(|cx| Browser::new(saved, engine, events, Vec::new(), window, cx)));
        cx.spawn(async move |this, cx| {
            if let Err(error) = opening.await {
                eprintln!("can't open a private window: {error}");
                let _ = this.update(cx, |this, cx| this.show_toast(t("The private window couldn't open"), cx));
            }
        })
        .detach();
    }

    /// The other windows of Arcus. Their `Browser` can be changed while this one is.
    fn other_windows(window: &Window, cx: &App) -> Vec<WindowHandle<Browser>> {
        let here = window.window_handle().window_id();
        cx.windows().into_iter().filter(|other| other.window_id() != here).filter_map(|other| other.downcast()).collect()
    }

    /// For what a private window leaves to the one that keeps things. That one is always there: private windows close
    /// with it.
    pub fn in_main_window(&self, window: &Window, cx: &mut Context<Self>, then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static) {
        let main = Self::other_windows(window, cx).into_iter().find(|other| other.read(cx).is_ok_and(|browser| !browser.is_private));
        let Some(main) = main else { return };
        let _ = main.update(cx, |this, window, cx| {
            window.activate_window();
            then(this, window, cx);
        });
    }

    fn close_private_windows(window: &Window, cx: &mut Context<Self>) {
        for other in Self::other_windows(window, cx) {
            let _ = other.update(cx, |this, window, cx| {
                if this.is_private {
                    this.closing(window, cx);
                    window.remove_window();
                }
            });
        }
    }

    // Keeping the window and the files up to date

    /// Call after every change to the store.
    pub fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.paint_theme(window);
        self.show_selected(window, cx);
        self.save_soon(cx);
        cx.notify();
    }

    fn paint_theme(&mut self, window: &Window) {
        self.look = look(self.is_private, &self.store, &self.settings, window);
    }

    pub fn change_settings(&mut self, change: Change, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_file.change(change);
        self.settings = self.settings_file.settings();
        self.store.set_settings(self.settings.clone());
        match change {
            Change::Language(language) => {
                language::speak(&language.tag(&language::system_locale()));
                self.show_toast(t("Restart Arcus for the change to apply"), cx);
            }
            Change::Appearance(appearance) => {
                for loaded in self.pages.values() {
                    loaded.page.set_dark(appearance.forces_dark());
                }
            }
            _ => {}
        }
        self.changed(window, cx);
    }

    pub fn set_sidebar(&mut self, mode: SidebarMode, window: &mut Window, cx: &mut Context<Self>) {
        self.store.update_session(|session| session.set_sidebar(mode));
        self.sidebar_out = false;
        self.changed(window, cx);
    }

    pub fn save_soon(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.save_queued, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            // Closing the window saves too, so nothing is lost when it is gone.
            let _ = this.update(cx, |this, cx| {
                this.save_queued = false;
                this.save_now(cx);
            });
        })
        .detach();
    }

    /// Writes what changed. A file that couldn't be written stays marked, so the next change tries again.
    fn save_now(&mut self, cx: &mut Context<Self>) {
        // Its files are the main window's.
        if self.is_private {
            return;
        }
        let mut failure = None;
        let mut note = |dirty: &mut bool, result: io::Result<()>| match result {
            Ok(()) => *dirty = false,
            Err(error) => failure = Some(error),
        };
        // The archive first: a crash in between leaves a closed tab in both files, never in neither.
        if self.store.dirty.archive {
            let result = self.files.archive.save(&self.store.archive());
            note(&mut self.store.dirty.archive, result);
        }
        if self.store.dirty.sidebar {
            let result = self.files.sidebar.save(&self.store.document());
            note(&mut self.store.dirty.sidebar, result);
        }
        if self.store.dirty.session {
            let result = self.files.session.save(self.store.session());
            note(&mut self.store.dirty.session, result);
        }
        if self.history.dirty {
            let result = self.files.history.save(&self.history.entries());
            note(&mut self.history.dirty, result);
        }
        if self.downloads.dirty {
            let result = self.files.downloads.save(&self.downloads.items());
            note(&mut self.downloads.dirty, result);
        }
        if self.permissions.dirty {
            let result = self.files.permissions.save(&self.permissions.answers());
            note(&mut self.permissions.dirty, result);
        }
        if self.extensions.dirty {
            let result = self.files.extensions.save(&self.extensions.items());
            note(&mut self.extensions.dirty, result);
        }
        if self.settings_file.dirty {
            let result = self.files.settings.save(self.settings_file.fields());
            note(&mut self.settings_file.dirty, result);
        }
        if let Some(error) = failure {
            eprintln!("can't save: {error}");
            self.show_toast(t("Your tabs couldn't be saved. Is the disk full?"), cx);
        }
    }

    /// The last thing before the window goes: everything saved, and every page told to end.
    fn closing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_private {
            Self::close_private_windows(window, cx);
        }
        let bounds = window.inner_window_bounds();
        self.store.update_session(|session| {
            session.maximized = matches!(bounds, WindowBounds::Maximized(_));
            if let WindowBounds::Windowed(bounds) = bounds {
                (session.window_width, session.window_height) = (bounds.size.width.as_f32() as i32, bounds.size.height.as_f32() as i32);
            }
        });
        self.save_now(cx);
        self.save_passwords(cx);
        self.questions.clear();
        self.update = None;
        self.page_view.update(cx, |view, cx| view.show(None, window, cx));
        for (_, loaded) in self.pages.drain() {
            loaded.page.close();
        }
        for page in self.finishing.drain(..) {
            page.close();
        }
        self.engine.release();
    }

    /// Puts the selected tab's page on screen, loading it first if it isn't.
    fn show_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self.store.selected();
        let title = selected.and_then(|id| self.store.item(id)).map(SidebarItem::display_title);
        let title = title.as_deref().unwrap_or("Arcus");
        if self.is_private {
            window.set_window_title(&format!("{title} ({})", t("Private Browsing")));
        } else {
            window.set_window_title(title);
        }
        let page = selected.and_then(|id| self.ensure_page(id));
        let is_another = self.page_view.update(cx, |view, cx| view.show(page, window, cx));
        if is_another {
            self.set_page_fullscreen(false, window, cx);
            self.find_open = false;
            self.downloads_panel = None;
            self.extensions_open = false;
            self.stop_offering(cx);
            self.close_menu(cx);
        }
        // A page of Arcus's own may have had a field with the keyboard, which is gone with it.
        let internal = self.internal_page();
        let is_another_internal = std::mem::replace(&mut self.internal_shown, internal) != internal;
        if (is_another || is_another_internal) && self.command_bar.is_none() {
            self.focus_page(window, cx);
        }
        if is_another_internal {
            if internal == Some(InternalPage::History) {
                self.start_history(window, cx);
            } else {
                self.history_rows = Vec::new();
            }
            self.password_shown = None;
            if internal == Some(InternalPage::Settings(SettingsPage::Passwords)) {
                self.start_passwords(window, cx);
            }
            self.check_default_browser(window, cx);
        }
        self.fill_space_fields(window, cx);
    }

    /// Gives the keyboard to the page, or to the question over it.
    pub fn focus_page(&self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.question_focus(cx).unwrap_or_else(|| self.page_view.read(cx).focus.clone());
        window.focus(&focus, cx);
    }

    fn set_page_fullscreen(&mut self, fullscreen: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.page_view.update(cx, |view, _| view.fullscreen = fullscreen);
        if self.page_fullscreen == fullscreen {
            return;
        }
        self.page_fullscreen = fullscreen;
        if fullscreen {
            self.was_fullscreen = window.is_fullscreen();
        }
        // The page's way in and out leaves a window that was full screen by itself as it was.
        if !self.was_fullscreen && window.is_fullscreen() != fullscreen {
            window.toggle_fullscreen();
        }
        cx.notify();
    }

    pub fn show_toast(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        let end = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TOAST_TIME).await;
            let _ = this.update(cx, |this, cx| {
                this.toast = None;
                cx.notify();
            });
        });
        // Replacing the task before cancels it, so this toast has its whole time.
        self.toast = Some((text.into(), end));
        cx.notify();
    }

    pub fn copy_text(&mut self, text: String, said: &'static str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.show_toast(t(said), cx);
    }

    fn keep_image(&mut self, image: Option<CopiedImage>, cx: &mut Context<Self>) {
        let copying = cx.background_executor().spawn(async move { image.is_some_and(clipboard::copy_image) });
        cx.spawn(async move |this, cx| {
            let said = if copying.await { "Copied the image" } else { "The image couldn't be copied" };
            let _ = this.update(cx, |this, cx| this.show_toast(t(said), cx));
        })
        .detach();
    }

    // Pages

    pub fn selected_loaded(&self) -> Option<&LoadedPage> {
        self.pages.get(&self.store.selected()?)
    }

    pub fn selected_page(&self) -> Option<&Page> {
        self.selected_loaded().map(|loaded| &loaded.page)
    }

    /// Also one whose tab is closed, if it stayed for a download.
    pub fn page(&self, id: PageId) -> Option<Page> {
        self.pages.values().map(|loaded| &loaded.page).chain(&self.finishing).find(|page| page.id() == id).cloned()
    }

    pub fn is_loaded(&self, id: Id) -> bool {
        self.pages.contains_key(&id)
    }

    /// Its page isn't loaded, so a click will take a moment. Those Arcus draws have none to load.
    pub fn is_asleep(&self, id: Id) -> bool {
        !self.is_loaded(id) && !self.url(id).is_some_and(|url| InternalPage::parse(&url).is_some())
    }

    pub fn is_loading(&self, id: Id) -> bool {
        self.pages.get(&id).is_some_and(|loaded| loaded.loading)
    }

    pub fn is_playing(&self, id: Id) -> bool {
        self.pages.get(&id).is_some_and(|loaded| loaded.playing)
    }

    /// The tabs one can hear, which nothing should close by itself.
    fn heard_tabs(&self) -> HashSet<Id> {
        let muted = |id: Id| self.store.item(id).and_then(SidebarItem::tab).is_some_and(|tab| tab.muted);
        self.pages.iter().filter(|&(&id, loaded)| loaded.playing && !muted(id)).map(|(&id, _)| id).collect()
    }

    /// The tab's page, made and loading if it had none. A tab moved to a space on another profile gets a new
    /// page: a page can't change profile. None for the settings, which Arcus draws.
    fn ensure_page(&mut self, id: Id) -> Option<Page> {
        let tab = self.store.item(id)?.tab()?;
        if InternalPage::parse(&tab.url).is_some() {
            self.drop_page(id);
            return None;
        }
        let profile = self.store.space_of(id)?.profile_id;
        if let Some(loaded) = self.pages.get(&id).filter(|loaded| loaded.profile == profile) {
            return Some(loaded.page.clone());
        }
        let page = self.engine.new_page(profile, if tab.url.is_empty() { "about:blank" } else { &tab.url }, tab.muted);
        self.drop_page(id);
        self.attach(id, page.clone(), profile);
        Some(page)
    }

    fn attach(&mut self, id: Id, page: Page, profile: Option<Id>) {
        // `PageView::show` is what brings a page out.
        page.set_hidden(true);
        page.set_dark(self.settings.website_appearance.forces_dark());
        let loaded = LoadedPage {
            page,
            profile,
            title: String::new(),
            host: None,
            loading: false,
            playing: false,
            last_active: Instant::now(),
            has_files: false,
            progress: 0.,
            back: false,
            forward: false,
        };
        self.pages.insert(id, loaded);
    }

    fn drop_page(&mut self, id: Id) {
        let Some(LoadedPage { page, .. }) = self.pages.remove(&id) else { return };
        self.questions.retain(|question| !question.is_from(page.id()));
        self.attempts.remove(&page.id());
        if self.is_downloading(page.id()) {
            page.set_hidden(true);
            page.set_muted(true);
            self.finishing.push(page);
        } else {
            page.close();
        }
    }

    fn drop_pages(&mut self, ids: &[Id]) {
        for &id in ids {
            self.drop_page(id);
        }
    }

    fn happened(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::Page(page, event) => self.page_reported(page, event, window, cx),
            Event::Download(page, number, event) => self.download_reported(page, number, event, cx),
            Event::Relaunched(arguments) => {
                window.activate_window();
                for url in crate::urls(arguments) {
                    self.open_url(&url, window, cx);
                }
            }
        }
    }

    fn page_reported(&mut self, page: PageId, event: PageEvent, window: &mut Window, cx: &mut Context<Self>) {
        // The tab may have closed while the event waited.
        let Some(id) = self.pages.iter().find(|(_, loaded)| loaded.page.id() == page).map(|(&id, _)| id) else { return };
        let is_selected = self.store.selected() == Some(id);
        let Some(loaded) = self.pages.get_mut(&id) else { return };
        match event {
            PageEvent::Painted => {
                if is_selected {
                    self.page_view.update(cx, |_, cx| cx.notify());
                }
            }
            PageEvent::Title(title) => {
                loaded.title = title.clone();
                self.store.note_title(id, &title);
                self.changed(window, cx);
            }
            PageEvent::Url(url) => {
                let host = typed_url::host(&url);
                let before = std::mem::replace(&mut loaded.host, host.clone());
                self.store.note_url(id, &url);
                self.changed(window, cx);
                // What a site asked for isn't to be answered on another. A login often ends on another, and what Arcus
                // asks about its password says which it is for.
                if before.is_some() && before != host {
                    self.forget_questions(|question| question.is_from(page) && !question.is(AskKind::Password), window, cx);
                }
            }
            PageEvent::Loading { loading, back, forward } => {
                (loaded.loading, loaded.back, loaded.forward) = (loading, back, forward);
                loaded.last_active = Instant::now();
                if loading {
                    loaded.progress = 0.;
                    if is_selected {
                        self.stop_offering(cx);
                    }
                }
                cx.notify();
            }
            PageEvent::Progress(progress) => {
                loaded.progress = progress;
                cx.notify();
            }
            PageEvent::Loaded(url) => {
                loaded.has_files = false;
                self.history.visited(&url, &loaded.title, Timestamp::now());
                self.fill_history(cx);
                self.save_soon(cx);
            }
            PageEvent::Failed(reason) => self.show_toast(t_with("The page didn't load ({})", &reason), cx),
            PageEvent::Favicon { host, png } => {
                self.favicons.put(&host, png);
                cx.notify();
            }
            PageEvent::OpenTab { url, background } => self.open_from(id, &url, background, window, cx),
            PageEvent::Popup { page, url, background } => {
                let profile = loaded.profile;
                let url = if url.is_empty() { "about:blank" } else { &url };
                let tab = self.store.open_tab(url, Placement::FromLink { source: id, background }, Timestamp::now());
                self.attach(tab, page, profile);
                self.changed(window, cx);
            }
            PageEvent::External(url) => {
                let scheme = url.split(':').next().unwrap_or_default().to_owned();
                let detail = url.clone();
                let site = loaded.host.clone();
                let title = t_with("Open this {} link in another app?", &scheme);
                let open = move |_: &mut Self, open: bool, _: &mut Window, cx: &mut Context<Self>| {
                    if open {
                        cx.open_url(&url);
                    }
                };
                let question = Question::new(title, detail, "Open", open, cx).on_page(page, site);
                self.ask(question, window, cx);
            }
            PageEvent::Ask(ask) => {
                let question = Question::asked(page, ask, window, cx);
                self.ask(question, window, cx);
            }
            PageEvent::AskPermission { ask, origin, permissions } => {
                let profile = loaded.profile;
                let question = Question::asked(page, ask, window, cx).noted(origin, profile, permissions);
                self.ask(question, window, cx);
            }
            PageEvent::AskOver(kind) => self.forget_questions(|question| question.is_from(page) && question.is(kind), window, cx),
            PageEvent::Store(request, answer) => self.store_asked(page, request, answer, window, cx),
            PageEvent::Login(frame, report) => self.login_reported(page, frame, report, window, cx),
            PageEvent::PickFiles(pick) => {
                loaded.has_files = true;
                self.pick_files(pick, cx);
            }
            PageEvent::Menu(menu) => {
                if is_selected {
                    self.show_page_menu(id, menu, cx);
                }
            }
            PageEvent::Image(image) => self.keep_image(image, cx),
            // No message for text: the page says so itself.
            PageEvent::TextCopied(text) => {
                if is_selected {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            }
            PageEvent::ImageCopied(url) => {
                if is_selected {
                    loaded.page.copy_image(&url);
                }
            }
            PageEvent::Cursor(cursor) => {
                if is_selected {
                    self.page_view.update(cx, |view, cx| {
                        view.cursor = cursor;
                        cx.notify();
                    });
                }
            }
            PageEvent::Fullscreen(fullscreen) => {
                if is_selected {
                    self.set_page_fullscreen(fullscreen, window, cx);
                }
            }
            PageEvent::Sound(playing) => {
                (loaded.playing, loaded.last_active) = (playing, Instant::now());
                cx.notify();
            }
            PageEvent::Matches(count) => {
                if is_selected && self.find_open {
                    self.matches = Some(count);
                    cx.notify();
                }
            }
            PageEvent::Closed => self.close_tab(id, window, cx),
            PageEvent::Crashed => {
                loaded.loading = false;
                self.show_toast(t("The page crashed. Refresh to load it again."), cx);
            }
        }
    }

    fn pick_files(&mut self, pick: FilePick, cx: &mut Context<Self>) {
        let FilePick { save_as, folders, multiple, answer } = pick;
        if let Some(name) = save_as {
            let folder = dirs::download_dir().or_else(dirs::home_dir).unwrap_or_default();
            let name = Path::new(&name).file_name().map(|name| name.to_string_lossy().into_owned());
            let chosen = cx.prompt_for_new_path(&folder, name.as_deref());
            cx.background_executor().spawn(async move { answer(chosen.await.ok().and_then(Result::ok).flatten().map(|path| vec![path])) }).detach();
        } else {
            let chosen = cx.prompt_for_paths(PathPromptOptions { files: !folders, directories: folders, multiple, prompt: None });
            cx.background_executor().spawn(async move { answer(chosen.await.ok().and_then(Result::ok).flatten()) }).detach();
        }
    }

    // Tabs

    /// An address from another program, the command line or the command bar.
    pub fn open_url(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = InternalPage::parse(url) {
            self.open_internal(page, window, cx);
            return;
        }
        self.store.open_tab(url, Placement::Foreground, Timestamp::now());
        self.changed(window, cx);
    }

    /// A link, in a tab next to the one it is on. In the background it loads at once.
    pub fn open_from(&mut self, source: Id, url: &str, background: bool, window: &mut Window, cx: &mut Context<Self>) {
        let tab = self.store.open_tab(url, Placement::FromLink { source, background }, Timestamp::now());
        self.ensure_page(tab);
        self.changed(window, cx);
    }

    /// What the command bar was given.
    pub fn go_to(&mut self, url: &str, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        // Arcus's own pages don't take the place of one someone is on.
        let stays = mode == Mode::EditAddress && InternalPage::parse(url).is_none();
        let Some(id) = self.store.selected().filter(|_| stays) else {
            self.open_url(url, window, cx);
            return;
        };
        self.store.note_url(id, url);
        // Without a page, `changed` makes one on the new address.
        if let Some(loaded) = self.pages.get(&id) {
            loaded.page.load(url);
        }
        self.changed(window, cx);
    }

    pub fn select(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        self.store.select(id, Timestamp::now());
        self.changed(window, cx);
    }

    pub fn open_item(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        if self.store.item(id).is_some_and(SidebarItem::is_folder) {
            self.store.toggle_folder(id);
            self.changed(window, cx);
        } else {
            self.select(id, window, cx);
        }
    }

    pub fn focus_space(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        self.store.focus_space(id);
        self.changed(window, cx);
    }

    pub fn close_tab(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        // Chromium doesn't say here which pages play sound, so none counts as playing.
        let closed = self.store.close(id, false, |id| self.pages.contains_key(&id), Timestamp::now());
        match closed {
            Closed::Nothing => return,
            Closed::Pinned(PinnedClose::KeepPage) => {}
            Closed::Pinned(PinnedClose::GoHome) => {
                if let (Some(loaded), Some(url)) = (self.pages.get(&id), self.url(id)) {
                    loaded.page.load(&url);
                }
            }
            Closed::Archived | Closed::Pinned(PinnedClose::Unload) => self.drop_page(id),
        }
        self.changed(window, cx);
    }

    fn auto_archive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let gone = self.store.auto_archive(&self.heard_tabs(), Timestamp::now());
        if !gone.is_empty() {
            self.drop_pages(&gone);
            self.changed(window, cx);
        }
    }

    /// Puts the tabs left alone in eco. Selecting one brings it back as it was, without loading it again.
    fn rest_pages(&self, cx: &mut Context<Self>) {
        for loaded in self.pages.values() {
            let page = &loaded.page;
            let Some(hidden_for) = page.hidden_for() else { continue };
            // Going back and forth between two tabs shows them whole.
            if hidden_for >= ECO_CHECK_EVERY {
                page.shrink_frame();
            }
            let is_busy = hidden_for < ECO_AFTER
                || loaded.loading
                || loaded.playing
                || loaded.has_files
                || loaded.last_active.elapsed() < ECO_AFTER
                || self.is_downloading(page.id())
                || self.questions.iter().any(|question| question.is_from(page.id()));
            if !is_busy {
                page.rest();
            }
        }
        let give_back = async {
            #[cfg(all(target_os = "linux", target_env = "gnu"))]
            crate::memory::give_back();
        };
        cx.background_executor().spawn(give_back).detach();
    }

    pub fn delete_folder(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        let gone = self.store.delete_folder(id, Timestamp::now());
        self.drop_pages(&gone);
        self.changed(window, cx);
    }

    pub fn drop_item(&mut self, id: Id, target: Id, window: &mut Window, cx: &mut Context<Self>) {
        if id != target && self.store.drop_on(id, target) {
            self.changed(window, cx);
        }
    }

    pub fn url(&self, id: Id) -> Option<String> {
        self.store.item(id).and_then(SidebarItem::tab).map(|tab| tab.url.clone())
    }

    // Commands

    pub fn run(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        let now = Timestamp::now();
        let selected = self.store.selected();
        let page = self.selected_page().cloned();
        if action != Action::Downloads {
            self.close_downloads(window, cx);
        }
        self.close_extensions(window, cx);
        match action {
            Action::Downloads => self.toggle_downloads(window, cx),
            Action::History => self.open_internal(InternalPage::History, window, cx),
            Action::NewTab => self.open_command_bar(Mode::NewTab, "", window, cx),
            Action::NewPrivateWindow => self.open_private_window(cx),
            Action::OpenCommandBar => {
                let url = selected.and_then(|id| self.url(id)).filter(|url| url != "about:blank").unwrap_or_default();
                let url = InternalPage::parse(&url).map_or(url, InternalPage::address);
                self.open_command_bar(if selected.is_some() { Mode::EditAddress } else { Mode::NewTab }, &url, window, cx);
            }
            Action::CloseTab => match selected {
                Some(id) => self.close_tab(id, window, cx),
                None => self.show_toast(t("No tab is open. Ctrl+Q quits."), cx),
            },
            Action::ReopenClosedTab => match self.store.reopen_last(now) {
                Some(_) => self.changed(window, cx),
                None => self.show_toast(t("No closed tab to restore"), cx),
            },
            Action::CopyUrl => {
                if let Some(url) = selected.and_then(|id| self.url(id)) {
                    self.copy_text(url, "Copied the URL", cx);
                }
            }
            Action::Find => {
                if page.is_some() {
                    self.open_find_bar(window, cx);
                }
            }
            Action::FindNext => self.find_step(true, cx),
            Action::FindPrevious => self.find_step(false, cx),
            Action::ToggleSidebar => {
                self.store.update_session(Session::toggle_sidebar);
                self.sidebar_out = false;
                self.changed(window, cx);
                // Easily taken for the hover, which is one key away: this one doesn't come back by itself.
                if self.store.session().sidebar() == SidebarMode::Hidden {
                    self.show_toast(t("Sidebar hidden. Ctrl+S: show, Ctrl+Shift+S: on hover"), cx);
                }
            }
            Action::ToggleSidebarOnHover => {
                self.store.update_session(Session::toggle_sidebar_on_hover);
                self.sidebar_out = false;
                self.changed(window, cx);
                // Nothing on screen says where the sidebar went.
                if self.store.session().sidebar() == SidebarMode::OnHover {
                    self.show_toast(t("The sidebar comes out at the left edge"), cx);
                }
            }
            Action::Reload | Action::HardReload => {
                if let Some(page) = page {
                    page.reload(action == Action::HardReload);
                }
            }
            Action::Stop => {
                if let Some(page) = page {
                    page.stop();
                }
            }
            Action::GoBack => {
                if let Some(page) = page {
                    page.go_back();
                }
            }
            Action::GoForward => {
                if let Some(page) = page {
                    page.go_forward();
                }
            }
            Action::ZoomIn | Action::ZoomOut | Action::ResetZoom => {
                if let Some(page) = page {
                    let factor = if action == Action::ResetZoom { Some(1.0) } else { zoom::next(page.zoom(), action == Action::ZoomIn) };
                    if let Some(factor) = factor {
                        page.set_zoom(factor);
                    }
                    self.show_toast(zoom::label(page.zoom()), cx);
                }
            }
            Action::DevTools => {
                if let Some(page) = page {
                    page.show_dev_tools();
                }
            }
            Action::Fullscreen => window.toggle_fullscreen(),
            Action::NewFolder => self.open_command_bar(Mode::Name(Naming::NewFolder), "", window, cx),
            // They would share its cookies, and it shows no way between them.
            Action::NewSpace if self.is_private => {}
            Action::NewSpace => self.open_command_bar(Mode::Name(Naming::NewSpace), "", window, cx),
            Action::RenameSpace => {
                let title = self.store.focused_space().title.clone();
                self.open_command_bar(Mode::Name(Naming::Space), &title, window, cx);
            }
            Action::DeleteSpace => self.ask_delete_space(self.store.focused_space().id, window, cx),
            Action::ClearToday => {
                let gone = self.store.clear_today(&self.heard_tabs(), now);
                self.drop_pages(&gone);
                self.changed(window, cx);
            }
            Action::NextTab | Action::PreviousTab => {
                self.store.step_tab(action == Action::NextTab, now);
                self.changed(window, cx);
            }
            Action::RecentTab => {
                self.store.select_recent(now);
                self.changed(window, cx);
            }
            Action::NextSpace | Action::PreviousSpace => {
                self.store.step_space(action == Action::NextSpace);
                self.changed(window, cx);
            }
            Action::NextTheme => {
                self.store.next_theme();
                self.changed(window, cx);
            }
            Action::PinTab | Action::FavoriteTab | Action::RenameTab | Action::DuplicateTab | Action::ResetTab | Action::MuteTab => {
                if let Some(id) = selected {
                    self.run_on_tab(action, id, window, cx);
                }
            }
            Action::GnomeKeyring if self.is_private => self.in_main_window(window, cx, |this, window, cx| this.ask_gnome_keyring(window, cx)),
            Action::GnomeKeyring => self.ask_gnome_keyring(window, cx),
            Action::Settings => self.open_settings(self.settings_page().unwrap_or(SettingsPage::General), window, cx),
            Action::Quit => {
                self.closing(window, cx);
                window.remove_window();
                // A private window only closes itself.
                if !self.is_private {
                    cx.quit();
                }
            }
        }
    }

    pub fn run_on_tab(&mut self, action: Action, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            Action::PinTab => self.store.toggle_pinned(id),
            Action::FavoriteTab => self.store.toggle_favorite(id),
            Action::RenameTab => {
                let name = self.store.item(id).map(SidebarItem::display_title).unwrap_or_default();
                self.open_command_bar(Mode::Name(Naming::Item(id)), &name, window, cx);
                return;
            }
            Action::DuplicateTab => {
                if let Some(url) = self.url(id) {
                    self.store.open_tab(&url, Placement::FromLink { source: id, background: false }, Timestamp::now());
                }
            }
            Action::ResetTab => {
                let pinned = self.store.section(id).is_some_and(|section| section != Section::Today);
                let home = if pinned { self.store.reset_tab(id) } else { None };
                if let (Some(home), Some(loaded)) = (home, self.pages.get(&id)) {
                    loaded.page.load(&home);
                }
            }
            Action::MuteTab => {
                let muted = self.store.item(id).and_then(SidebarItem::tab).is_some_and(|tab| !tab.muted);
                if let Some(loaded) = self.pages.get(&id) {
                    loaded.page.set_muted(muted);
                }
                self.store.set_muted(id, muted);
            }
            _ => return,
        }
        self.changed(window, cx);
    }

    pub fn ask_gnome_keyring(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let using = self.store.session().gnome_keyring;
        let (title, detail, yes) = if using {
            (
                "Stop asking for GNOME Keyring?",
                "Chromium will choose where its key goes, from the next start. If it chooses another place, sites will ask you to sign in again.",
                "Stop Asking",
            )
        } else {
            (
                "Use GNOME Keyring?",
                "It keeps the key that encrypts your cookies, from the next start. If the keyring is locked, it will ask for its password when Arcus starts.",
                "Use Keyring",
            )
        };
        let answer = move |this: &mut Self, yes: bool, _: &mut Window, cx: &mut Context<Self>| {
            if yes {
                this.store.update_session(|session| session.gnome_keyring = !using);
                this.save_soon(cx);
                this.show_toast(t("Restart Arcus for the change to apply"), cx);
            }
        };
        let question = Question::new(t(title).to_owned(), t(detail).to_owned(), yes, answer, cx);
        self.ask(question, window, cx);
    }

    pub fn ask_delete_space(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        let Some(space) = self.store.space(id) else { return };
        if self.store.spaces().len() < 2 {
            self.show_toast(t("This is your only space"), cx);
            return;
        }
        let answer = move |this: &mut Self, delete: bool, window: &mut Window, cx: &mut Context<Self>| {
            if delete {
                let gone = this.store.delete_space(id, Timestamp::now());
                this.drop_pages(&gone);
                this.changed(window, cx);
            }
        };
        let detail = t("Its tabs go to the archive. Its folders are removed.").to_owned();
        let question = Question::new(t_with("Delete {}?", &space.title), detail, "Delete", answer, cx).destroys();
        self.ask(question, window, cx);
    }

    pub fn ask_clear_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let answer = |this: &mut Self, clear: bool, _: &mut Window, cx: &mut Context<Self>| {
            if clear {
                this.history.clear();
                this.save_soon(cx);
                this.fill_history(cx);
            }
        };
        let detail = t("The command bar will no longer suggest the pages you visited. Open tabs stay.").to_owned();
        let question = Question::new(t("Clear your history?").to_owned(), detail, "Clear", answer, cx).destroys();
        self.ask(question, window, cx);
    }

    // The sidebar over the page

    /// The mouse is `x` from the window's left edge, or has left the window.
    fn mouse_moved(&mut self, x: Option<f32>, pressed: bool, cx: &mut Context<Self>) {
        // A press keeps things as they are: a text selection may run to the edge, a tab may be dragged past
        // the sidebar. So does a menu, which can lie beside the sidebar it came from.
        if pressed || self.menu.is_some() || self.downloads_panel.is_some() || self.extensions_open || cx.has_active_drag() {
            return;
        }
        let session = self.store.session();
        let may = session.sidebar() == SidebarMode::OnHover && !self.page_fullscreen;
        // What waits for an answer isn't covered. A sidebar already out can stay.
        let may = may && (self.sidebar_out || (self.command_bar.is_none() && self.front_question().is_none()));
        let out = may && x.is_some_and(|x| floating_sidebar_is_out(self.sidebar_out, x, session.sidebar_width));
        if out != self.sidebar_out {
            self.sidebar_out = out;
            cx.notify();
        }
    }

    /// Hears of the mouse everywhere in the window, also where something else takes it.
    fn watch_mouse(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let browser = cx.entity();
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let on = browser.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        let x = (event.position.x - bounds.left()).as_f32();
                        on.update(cx, |this, cx| this.mouse_moved(Some(x), event.pressed_button.is_some(), cx));
                    }
                });
                window.on_mouse_event(move |event: &MouseExitEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        browser.update(cx, |this, cx| this.mouse_moved(None, event.pressed_button.is_some(), cx));
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }

    /// Drawn again only when something in `Browser` changed, not each time the page paints.
    fn sidebar(&self) -> impl IntoElement {
        let place = StyleRefinement::default().flex_none().w(px(self.store.session().sidebar_width as f32)).h_full();
        self.sidebar_view.clone().cached(place)
    }

    fn render_floating_sidebar(&self) -> impl IntoElement {
        let away = -(self.store.session().sidebar_width as f32 + FLOATING_MARGIN);
        div()
            .id("floating-sidebar")
            .occlude()
            .absolute()
            .top(px(FLOATING_MARGIN))
            .bottom(px(FLOATING_MARGIN))
            .rounded(px(WINDOW_CORNER))
            .bg(self.look.window())
            .shadow(shadow(4., 18., 0.28))
            .child(self.sidebar())
            .child(self.render_sidebar_edge())
            .with_animation("slide-in", Animation::new(SLIDE_TIME).with_easing(ease_out_quint()), move |sidebar, done| {
                sidebar.left(px(away + (FLOATING_MARGIN - away) * done))
            })
    }

    // Drawing

    fn render_page(&self, sidebar: bool, bare: bool, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = self.look;
        let margin = px(if bare { 0. } else { PAGE_MARGIN });
        let corner = px(if bare { 0. } else { PAGE_CORNER });
        self.page_view.update(cx, |view, _| view.corner = corner);
        let progress = self.selected_loaded().filter(|loaded| loaded.loading).map(|loaded| loaded.progress as f32);
        let page = if self.store.selected().is_some() {
            None
        } else {
            let about = self.is_private.then(|| {
                let lines = [
                    "Arcus keeps no history, tabs or cookies from this window. They go when you close it.",
                    "Your downloads stay. Websites and your network can still see what you do.",
                ];
                div()
                    .max_w(px(460.))
                    .mb(px(18.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(div().text_size(px(20.)).font_weight(FontWeight::SEMIBOLD).text_color(look.ink(0.9)).child(t("Private Browsing")))
                    .children(lines.map(|line| div().text_color(look.ink(0.6)).child(t(line))))
            });
            let hint = div()
                .absolute()
                .inset_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .px(px(24.))
                .text_center()
                .text_size(px(14.))
                .text_color(look.ink(0.4))
                .children(about)
                .child(t("Ctrl+T opens a tab"));
            Some(hint)
        };
        let internal = self.internal_page().map(|page| match page {
            InternalPage::Settings(page) => self.render_settings(page, window, cx),
            InternalPage::History => self.render_history(cx),
        });
        div().flex_1().min_w_0().h_full().py(margin).pr(margin).pl(if sidebar { px(0.) } else { margin }).child(
            div()
                .relative()
                .size_full()
                .overflow_hidden()
                .rounded(corner)
                .bg(look.panel())
                .when(!bare, |card| card.shadow(shadow(1., 4., 0.22)))
                .child(self.page_view.clone())
                .children(page)
                .children(internal)
                .children(progress.map(|progress| div().absolute().top_0().left_0().h(px(2.)).w(gpui::relative(progress.clamp(0., 1.))).bg(look.ink(0.45))))
                .children(self.render_find_bar(cx))
                .children(self.render_page_questions(cx)),
        )
    }

    /// Lies over the gap between the sidebar and the page.
    fn render_sidebar_edge(&self) -> impl IntoElement {
        div()
            .id("sidebar-edge")
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(self.store.session().sidebar_width as f32 - 5.))
            .w(px(7.))
            .cursor(CursorStyle::ResizeLeftRight)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_drag(SidebarEdge, |_, _, _, cx| cx.new(|_| Empty))
    }
}

impl Render for Browser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bare = self.page_fullscreen;
        let mode = self.store.session().sidebar();
        let sidebar = !bare && mode == SidebarMode::Shown;
        let floating = !bare && mode == SidebarMode::OnHover && self.sidebar_out;
        // The system draws no frame when the window has to: then the shadow and the edges are made here.
        let tiling = match window.window_decorations() {
            Decorations::Client { tiling } if !window.is_fullscreen() => Some(tiling),
            _ => None,
        };
        let frame = px(FRAME);
        window.set_client_inset(if tiling.is_some() { frame } else { px(0.) });

        let content = div()
            .id("window")
            .relative()
            .size_full()
            .flex()
            .overflow_hidden()
            .bg(self.look.window())
            .cursor(CursorStyle::Arrow)
            .when_some(tiling, |window, tiling| {
                let corner = px(WINDOW_CORNER);
                window
                    .when(!(tiling.top || tiling.left), |window| window.rounded_tl(corner))
                    .when(!(tiling.top || tiling.right), |window| window.rounded_tr(corner))
                    .when(!(tiling.bottom || tiling.left), |window| window.rounded_bl(corner))
                    .when(!(tiling.bottom || tiling.right), |window| window.rounded_br(corner))
                    .when(!tiling.is_tiled(), |window| window.shadow(shadow(1., FRAME / 2., 0.35)))
            })
            // What is on the window isn't on its edge. Without an edge of ours the system has to hear of the press:
            // on Windows it is what moves the window.
            .when(tiling.is_some(), |window| {
                window.on_mouse_move(|_, _, cx| cx.stop_propagation()).on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            })
            .on_drag_move(cx.listener(|this, event: &DragMoveEvent<SidebarEdge>, _, cx| {
                let left = if this.sidebar_out { FLOATING_MARGIN } else { 0. };
                let width = ((event.event.position.x - event.bounds.left()).as_f32() - left) as i32;
                let width = width.clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH);
                if width != this.store.session().sidebar_width {
                    this.store.update_session(|session| session.sidebar_width = width);
                    this.save_soon(cx);
                    cx.notify();
                }
            }))
            .when(sidebar, |content| content.child(self.sidebar()))
            .child(self.render_page(sidebar, bare, window, cx))
            .when(sidebar, |content| content.child(self.render_sidebar_edge()))
            // With the sidebar away, the room above the page is what moves the window.
            .when(!sidebar && !bare, |content| {
                content.child(moves_window(div()).absolute().top_0().left_0().right_0().h(px(PAGE_MARGIN)))
            })
            .when(floating, |content| content.child(self.render_floating_sidebar()))
            .when(mode == SidebarMode::OnHover, |content| content.child(self.watch_mouse(cx)))
            .children(self.render_downloads(cx))
            .children(self.render_extensions_panel(cx))
            .children(self.render_offer(cx))
            .children(self.render_toast())
            .children(self.render_own_question(cx))
            .children(self.render_command_bar(cx))
            .children(self.render_menu(cx));

        div()
            .id("frame")
            .size_full()
            .on_action(cx.listener(|this, run: &Run, window, cx| this.run(run.0, window, cx)))
            .on_action(cx.listener(|this, place: &GoToTab, window, cx| {
                if let Some(&tab) = this.store.tabs_on_screen().get(place.0) {
                    this.select(tab, window, cx);
                }
            }))
            .on_action(cx.listener(|this, place: &GoToSpace, window, cx| {
                if let Some(space) = this.store.spaces().get(place.0).map(|space| space.id) {
                    this.focus_space(space, window, cx);
                }
            }))
            .when_some(tiling, |outer, tiling| {
                outer
                    .when(!tiling.top, |outer| outer.pt(frame))
                    .when(!tiling.bottom, |outer| outer.pb(frame))
                    .when(!tiling.left, |outer| outer.pl(frame))
                    .when(!tiling.right, |outer| outer.pr(frame))
                    .child(edge_cursor())
                    .on_mouse_move(|_, window, _| window.refresh())
                    .on_mouse_down(MouseButton::Left, |event: &MouseDownEvent, window, _| {
                        if let Some(edge) = resize_edge(event.position, window.viewport_size()) {
                            window.start_window_resize(edge);
                        }
                    })
            })
            .child(content)
    }
}

/// Shows on which edge or corner of the window the mouse is.
fn edge_cursor() -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        |_, hitbox, window, _| {
            let Some(edge) = resize_edge(window.mouse_position(), window.viewport_size()) else { return };
            let cursor = match edge {
                ResizeEdge::Top | ResizeEdge::Bottom => CursorStyle::ResizeUpDown,
                ResizeEdge::Left | ResizeEdge::Right => CursorStyle::ResizeLeftRight,
                ResizeEdge::TopLeft | ResizeEdge::BottomRight => CursorStyle::ResizeUpLeftDownRight,
                ResizeEdge::TopRight | ResizeEdge::BottomLeft => CursorStyle::ResizeUpRightDownLeft,
            };
            window.set_cursor_style(cursor, &hitbox);
        },
    )
    .absolute()
    .inset_0()
}

fn resize_edge(at: Point<Pixels>, window: Size<Pixels>) -> Option<ResizeEdge> {
    let frame = px(FRAME);
    let (left, right) = (at.x < frame, at.x > window.width - frame);
    let (top, bottom) = (at.y < frame, at.y > window.height - frame);
    match (top, bottom, left, right) {
        (true, _, true, _) => Some(ResizeEdge::TopLeft),
        (true, _, _, true) => Some(ResizeEdge::TopRight),
        (_, true, true, _) => Some(ResizeEdge::BottomLeft),
        (_, true, _, true) => Some(ResizeEdge::BottomRight),
        (true, ..) => Some(ResizeEdge::Top),
        (_, true, ..) => Some(ResizeEdge::Bottom),
        (_, _, true, _) => Some(ResizeEdge::Left),
        (_, _, _, true) => Some(ResizeEdge::Right),
        _ => None,
    }
}
