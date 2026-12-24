//! `arcus::settings`: a tab like the others, with this drawn where its page would be.

use std::{
    fs,
    path::PathBuf,
    sync::{Arc, LazyLock},
};

use arcus_core::{
    Id, Timestamp, actions,
    bookmarks::{self, Source},
    emoji,
    internal::{InternalPage, SettingsPage},
    language::{Language, t, t_with},
    model::Space,
    permissions::Permission,
    search::SearchEngine,
    session::SidebarMode,
    settings::{Appearance, Change},
    store::Placement,
    theme::SpaceTheme,
    typed_url,
};
use gpui::{
    AnyElement, ClickEvent, Context, Div, Entity, Focusable, FontWeight, Image, ImageFormat, KeyDownEvent, MouseButton, PathPromptOptions, SharedString, Stateful, Window, div, img,
    prelude::*, px,
};

use crate::{
    assets::icon,
    browser::{Browser, is_dark},
    chromium,
    sidebar::space_face,
    style::Look,
    text_field::TextField,
};

const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;

pub static LOGO: LazyLock<Arc<Image>> = LazyLock::new(|| Arc::new(Image::from_bytes(ImageFormat::Svg, include_bytes!("../../../data/arcus.svg").to_vec())));

/// Looked for once, when the settings are first shown.
static OTHER_BROWSERS: LazyLock<Vec<Source>> = LazyLock::new(bookmarks::sources);

impl Browser {
    /// The page of Arcus's own in front.
    pub fn internal_page(&self) -> Option<InternalPage> {
        InternalPage::parse(&self.store.item(self.store.selected()?)?.tab()?.url)
    }

    pub fn settings_page(&self) -> Option<SettingsPage> {
        match self.internal_page()? {
            InternalPage::Settings(page) => Some(page),
            InternalPage::History => None,
        }
    }

    pub fn open_settings(&mut self, page: SettingsPage, window: &mut Window, cx: &mut Context<Self>) {
        self.open_internal(InternalPage::Settings(page), window, cx);
    }

    /// Goes to the space's tab for it, or opens one. The settings share a tab.
    pub fn open_internal(&mut self, page: InternalPage, window: &mut Window, cx: &mut Context<Self>) {
        // A private window has nothing to keep them in.
        if self.is_private {
            self.in_main_window(window, cx, move |this, window, cx| this.open_internal(page, window, cx));
            return;
        }
        let is_for_it = |id: &Id| self.url(*id).and_then(|url| InternalPage::parse(&url)).is_some_and(|other| other.title() == page.title());
        let open = self.store.selected().filter(is_for_it).or_else(|| self.store.tabs_in_focused_space().into_iter().find(is_for_it));
        let now = Timestamp::now();
        match open {
            Some(id) => {
                self.store.note_url(id, &page.url());
                self.store.select(id, now);
            }
            None => {
                self.store.open_tab(&page.url(), Placement::Foreground, now);
            }
        }
        self.changed(window, cx);
    }

    // The space being edited

    fn edited_space(&self) -> &Space {
        self.settings_space.and_then(|id| self.store.space(id)).unwrap_or(self.store.focused_space())
    }

    fn edit_space(&mut self, id: Id,window: &mut Window, cx: &mut Context<Self>) {
        self.settings_space = Some(id);
        self.leave_field(window, cx);
    }

    /// Takes the keyboard from a field, which then shows what was kept of its text.
    fn leave_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_page(window, cx);
        self.fill_space_fields(window, cx);
        cx.notify();
    }

    /// The fields say what the space has, except the one being typed in.
    pub fn fill_space_fields(&self, window: &mut Window, cx: &mut Context<Self>) {
        let space = self.edited_space();
        for (field, text, placeholder) in [(&self.space_field, &space.title, t("Name")), (&self.emoji_field, &space.emoji, t("Emoji"))] {
            if !field.focus_handle(cx).is_focused(window) {
                field.update(cx, |field, cx| {
                    if field.text() != text {
                        field.fill(text, placeholder, window, cx);
                    }
                });
            }
        }
    }

    pub fn space_name_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (id, name) = (self.edited_space().id, self.space_field.read(cx).text().to_owned());
        self.store.rename_space(id, &name);
        self.changed(window, cx);
    }

    pub fn space_emoji_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.emoji_field.read(cx);
        if field.is_composing() {
            return;
        }
        let space = self.edited_space();
        let (id, picked) = (space.id, emoji::picked(field.text(), &space.emoji));
        self.emoji_field.update(cx, |field, cx| field.fill(&picked, t("Emoji"), window, cx));
        self.store.set_space_emoji(id, &picked);
        self.changed(window, cx);
    }

    /// A new space to fill in. The settings stay in front, so the space in front does too.
    fn add_space_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let here = self.store.focused_space().id;
        let added = self.store.add_space("", Timestamp::now());
        self.store.focus_space(here);
        self.edit_space(added, window, cx);
        self.changed(window, cx);
        let name = self.edited_space().title.clone();
        self.space_field.update(cx, |field, cx| field.start(&name, t("Name"), window, cx));
        cx.focus_view(&self.space_field, window);
    }

    // Bookmarks

    fn import_bookmarks(&mut self, files: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        let read: Vec<_> = files.iter().filter_map(|file| bookmarks::read(&String::from_utf8_lossy(&fs::read(file).ok()?))).collect();
        if read.is_empty() {
            self.show_toast(t("No bookmarks could be read from this file"), cx);
            return;
        }
        let said = match self.store.import_bookmarks(&read.concat(), Timestamp::now()) {
            0 => t("No new bookmark to import").to_owned(),
            1 => t("1 bookmark imported").to_owned(),
            count => t_with("{} bookmarks imported", &count.to_string()),
        };
        self.changed(window, cx);
        self.show_toast(said, cx);
    }

    fn pick_bookmarks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
        cx.spawn_in(window, async move |this, cx| {
            let Some(files) = chosen.await.ok().and_then(Result::ok).flatten() else { return };
            let _ = this.update_in(cx, |this, window, cx| this.import_bookmarks(&files, window, cx));
        })
        .detach();
    }

    // Drawing

    pub fn render_settings(&self, page: SettingsPage, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let pages: Vec<_> = SettingsPage::ALL
            .into_iter()
            .enumerate()
            .map(|(i, other)| {
                div()
                    .id(("settings-page", i))
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(7.))
                    .truncate()
                    .map(|line| if other == page { line.bg(look.ink(0.09)) } else { line.text_color(look.ink(0.6)).hover(move |style| style.bg(look.ink(0.045))) })
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.open_settings(other, window, cx)))
                    .child(t(other.title()))
            })
            .collect();
        let content = match page {
            SettingsPage::General => self.render_general(cx),
            SettingsPage::Appearance => self.render_appearance(window, cx),
            SettingsPage::Spaces => self.render_space_settings(window, cx),
            SettingsPage::Extensions => self.render_extension_settings(cx),
            SettingsPage::Passwords => self.render_passwords(cx),
            SettingsPage::Privacy => self.render_privacy(cx),
            SettingsPage::Shortcuts => self.render_shortcuts(),
            SettingsPage::About => self.render_about(cx),
        };
        div()
            .id("settings")
            .occlude()
            .absolute()
            .inset_0()
            .flex()
            .bg(look.panel())
            .text_size(px(14.))
            .text_color(look.ink(0.9))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.leave_field(window, cx);
                    cx.stop_propagation();
                }),
            )
            .child(
                div()
                    .flex_none()
                    .w(px(168.))
                    .h_full()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .px(px(12.))
                    .pt(px(30.))
                    .border_r_1()
                    .border_color(look.ink(0.07))
                    .children(pages),
            )
            .child(
                // Every page has its own place to scroll to.
                div().id(page.title()).flex_1().min_w_0().h_full().overflow_y_scroll().child(
                    div()
                        .w_full()
                        .max_w(px(720.))
                        .px(px(36.))
                        .pt(px(28.))
                        .pb(px(48.))
                        .flex()
                        .flex_col()
                        .child(div().pb(px(10.)).text_size(px(22.)).font_weight(FontWeight::SEMIBOLD).child(t(page.title())))
                        .child(content),
                ),
            )
            .into_any_element()
    }

    fn render_general(&self, cx: &mut Context<Self>) -> Div {
        let (look, settings) = (self.look, &self.settings);
        let languages = [(Language::System, "System"), (Language::English, "English"), (Language::French, "Français")];
        let engines = SearchEngine::ALL.map(|engine| (engine, engine.label()));
        let times = [
            (Some(12 * HOUR), "12 hours"),
            (Some(DAY), "24 hours"),
            (Some(7 * DAY), "7 days"),
            (Some(30 * DAY), "30 days"),
            (Some(90 * DAY), "90 days"),
            (Some(180 * DAY), "180 days"),
            (None, "Never"),
        ];
        let browsers: Vec<_> = OTHER_BROWSERS
            .iter()
            .map(|source| self.text_button(source.name, source.name, cx, move |this, window, cx| this.import_bookmarks(&source.files, window, cx)))
            .collect();
        let from_file = self.text_button("bookmarks-file", "From a File…", cx, |this, window, cx| this.pick_bookmarks(window, cx));
        div()
            .child(self.render_default_browser(cx))
            .child(setting(
                look,
                "Language",
                "Changes at once here. Websites and Chromium's own messages follow after a restart.",
                self.choices("language", settings.language, &languages, cx, |this, language, window, cx| this.change_settings(Change::Language(language), window, cx)),
            ))
            .child(setting(
                look,
                "Search engine",
                "Used when what you type isn't an address.",
                self.choices("engine", settings.search_engine, &engines, cx, |this, engine, window, cx| {
                    this.change_settings(Change::SearchEngine(engine), window, cx)
                }),
            ))
            .child(setting(
                look,
                "New tabs",
                "Where they go in Today.",
                self.choices("new-tabs", settings.new_tabs_at_top, &[(true, "Top"), (false, "Bottom")], cx, |this, top, window, cx| {
                    this.change_settings(Change::NewTabsAtTop(top), window, cx)
                }),
            ))
            .child(setting(
                look,
                "Open links next to their page",
                "Off, they go where new tabs go.",
                self.switch("links", settings.background_tabs_below_current, cx, |this, window, cx| {
                    let below = !this.settings.background_tabs_below_current;
                    this.change_settings(Change::LinksBelowTheirPage(below), window, cx)
                }),
            ))
            .child(setting(
                look,
                "Archive unused tabs",
                "Only in Today. Pinned tabs and favorites stay.",
                self.choices("archive", settings.auto_archive_seconds(), &times, cx, |this, time, window, cx| {
                    this.change_settings(Change::AutoArchive(time), window, cx)
                }),
            ))
            .child(setting(
                look,
                "Import bookmarks",
                "Into a Favorites folder, in this space's pinned tabs. For Firefox and others, export them to an HTML file first.",
                div().flex().flex_wrap().justify_end().gap(px(6.)).children(browsers).child(from_file),
            ))
    }

    fn render_appearance(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let look = self.look;
        let space = self.store.focused_space();
        let previews: Vec<_> = [(Appearance::Automatic, "System"), (Appearance::Light, "Light"), (Appearance::Dark, "Dark")]
            .into_iter()
            .enumerate()
            .map(|(i, (appearance, name))| {
                let chosen = self.settings.website_appearance == appearance;
                let theirs = Look::new(space.theme.paint_as(appearance.forces_dark(), is_dark(window)));
                div()
                    .id(("appearance", i))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(7.))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.change_settings(Change::Appearance(appearance), window, cx)))
                    .child(div().p(px(3.)).rounded(px(12.)).border_2().border_color(look.ink(if chosen { 0.75 } else { 0. })).child(small_window(theirs)))
                    .child(div().text_size(px(13.)).text_color(look.ink(if chosen { 0.9 } else { 0.55 })).child(t(name)))
            })
            .collect();
        let modes = [(SidebarMode::Shown, "Always Shown"), (SidebarMode::OnHover, "On Hover"), (SidebarMode::Hidden, "Hidden")];
        div()
            .child(
                block(look, t("Theme").into(),t("For Arcus and for the websites that have both."))
                    .child(div().flex().flex_wrap().gap(px(14.)).children(previews)),
            )
            .child(block(look, t_with("Colors of {}", &space.title).into(), t("Every space has its own.")).child(self.swatches(space, window, cx)))
            .child(setting(
                look,
                "Sidebar",
                "On hover, it comes out at the left edge of the window.",
                self.choices("sidebar-mode", self.store.session().sidebar(), &modes, cx, |this, mode, window, cx| this.set_sidebar(mode, window, cx)),
            ))
    }

    fn render_space_settings(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let look = self.look;
        let edited = self.edited_space();
        let (edited_id, last) = (edited.id, self.store.spaces().len() - 1);
        let rows: Vec<_> = self
            .store
            .spaces()
            .iter()
            .enumerate()
            .map(|(i, space)| {
                let id = space.id;
                let colors = Look::new(space.theme.paint_as(self.settings.website_appearance.forces_dark(), is_dark(window)));
                let up = self.icon_button(("space-up", i), "up", "Move Up", cx, move |this, window, cx| {
                    this.store.move_space(id, false);
                    this.changed(window, cx);
                });
                let down = self.icon_button(("space-down", i), "down", "Move Down", cx, move |this, window, cx| {
                    this.store.move_space(id, true);
                    this.changed(window, cx);
                });
                div()
                    .id(("space-row", i))
                    .h(px(42.))
                    .pl(px(10.))
                    .pr(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .rounded(px(9.))
                    .map(|row| if id == edited_id { row.bg(look.ink(0.09)) } else { row.hover(move |style| style.bg(look.ink(0.045))) })
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.edit_space(id, window, cx)))
                    .child(div().flex_none().w(px(22.)).flex().justify_center().text_size(px(16.)).child(space_face(space)))
                    .child(div().flex_1().min_w_0().truncate().child(SharedString::from(space.title.clone())))
                    .child(div().flex_none().w(px(26.)).h(px(16.)).rounded(px(5.)).border_1().border_color(look.border()).bg(colors.window()))
                    .child(up.when(i == 0, |button| button.opacity(0.3)))
                    .child(down.when(i == last, |button| button.opacity(0.3)))
            })
            .collect();
        let icons: Vec<_> = emoji::OFFERED
            .iter()
            .enumerate()
            .map(|(i, &offered)| {
                div()
                    .id(("emoji", i))
                    .size(px(34.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.))
                    .text_size(px(18.))
                    .map(|cell| if edited.emoji == offered { cell.bg(look.ink(0.14)) } else { cell.hover(move |style| style.bg(look.ink(0.07))) })
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.store.set_space_emoji(edited_id, offered);
                        this.changed(window, cx);
                    }))
                    .child(offered)
            })
            .collect();
        div()
            .child(div().pb(px(12.)).text_size(px(12.)).text_color(look.ink(0.5)).child(t("Choose a space to change it. The arrows change the order.")))
            .child(div().flex().flex_col().gap(px(2.)).children(rows))
            .child(
                div()
                    .py(px(14.))
                    .flex()
                    .border_b_1()
                    .border_color(look.ink(0.07))
                    .child(self.text_button("add-space", "New Space", cx, |this, window, cx| this.add_space_here(window, cx))),
            )
            .child(setting(look, "Name", "", self.field(&self.space_field, 260., cx)))
            .child(
                block(look, t("Icon").into(), t("Pick one, or type any emoji."))
                    .child(self.field(&self.emoji_field, 96., cx))
                    .child(div().flex().flex_wrap().gap(px(2.)).children(icons)),
            )
            .child(block(look, t("Colors").into(), "").child(self.swatches(edited, window, cx)))
            .when(last > 0, |page| {
                page.child(div().py(px(16.)).flex().child(self.text_button("delete-space", "Delete Space", cx, move |this, window, cx| this.ask_delete_space(edited_id, window, cx))))
            })
    }

    fn render_privacy(&self, cx: &mut Context<Self>) -> Div {
        let look = self.look;
        let pages = match self.history.entries().len() {
            0 => t("No page is kept.").to_owned(),
            1 => t("1 page, kept on this computer.").to_owned(),
            count => t_with("{} pages, kept on this computer.", &count.to_string()),
        };
        let clear = self.text_button("clear-history", "Clear History…", cx, |this, window, cx| this.ask_clear_history(window, cx));
        div().child(row(look, t("Browsing history").into(), pages.into(), clear)).when(cfg!(target_os = "linux"), |page| {
            page.child(setting(
                look,
                "Use GNOME Keyring",
                "Keeps the key that encrypts your cookies. Applies after a restart.",
                self.switch("keyring", self.store.session().gnome_keyring, cx, |this, window, cx| this.ask_gnome_keyring(window, cx)),
            ))
        })
        .child(self.render_permissions(cx))
    }

    fn render_permissions(&self, cx: &mut Context<Self>) -> Div {
        let look = self.look;
        let sites = self.permissions.sites();
        let detail = if sites.is_empty() { "No site has asked for anything yet." } else { "What you answered when they asked. Remove a site to have it ask again." };
        let rows: Vec<_> = sites
            .into_iter()
            .enumerate()
            .map(|(i, (origin, allowed, refused))| {
                let host = typed_url::host(origin).unwrap_or_else(|| origin.to_owned());
                let names = |list: &[Permission]| list.iter().map(|permission| t(permission.name())).collect::<Vec<_>>().join(", ");
                let answers: Vec<_> = [("Allowed: {}", allowed), ("Not allowed: {}", refused)]
                    .into_iter()
                    .filter(|(_, list)| !list.is_empty())
                    .map(|(text, list)| div().text_size(px(12.)).text_color(look.ink(0.5)).child(SharedString::from(t_with(text, &names(&list)))))
                    .collect();
                let picture = match self.favicons.get(&host) {
                    Some(picture) => img(picture).size(px(16.)).flex_none().into_any_element(),
                    None => icon("globe").size(px(16.)).flex_none().text_color(look.ink(0.5)).into_any_element(),
                };
                let origin = origin.to_owned();
                let remove = self.icon_button(("forget-site", i), "close", "Ask Again", cx, move |this, _, cx| {
                    for answer in this.permissions.forget(&origin) {
                        this.engine.forget_permission(&answer);
                    }
                    this.save_soon(cx);
                    cx.notify();
                });
                line(look)
                    .gap(px(12.))
                    .child(picture)
                    .child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.)).child(div().truncate().child(SharedString::from(host))).children(answers))
                    .child(remove)
            })
            .collect();
        div().child(div().pt(px(20.)).pb(px(8.)).child(words(look, t("Site permissions").into(), t(detail).into()))).children(rows)
    }

    fn render_shortcuts(&self) -> Div {
        let look = self.look;
        let places = [("Go to a tab", vec!["Ctrl+1…9".to_owned()]), ("Go to a space", vec!["Alt+1…9".to_owned()])];
        let commands = actions::ALL
            .iter()
            .filter(|info| !info.shortcuts.is_empty())
            .map(|info| (info.name, info.shortcuts.iter().map(|shortcut| actions::readable(shortcut)).collect::<Vec<_>>()))
            .chain(places)
            .map(|(name, shortcuts)| {
                let keys = shortcuts.into_iter().map(|keys| div().px(px(7.)).py(px(2.)).rounded(px(5.)).bg(look.ink(0.07)).text_size(px(12.)).child(SharedString::from(keys)));
                line(look).child(div().flex_1().min_w_0().child(t(name))).child(div().flex_none().flex().gap(px(5.)).children(keys))
            });
        div().children(commands)
    }

    fn render_about(&self, cx: &mut Context<Self>) -> Div {
        let look = self.look;
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        let system = format!("{} {} {desktop}", std::env::consts::OS, std::env::consts::ARCH).trim_end().to_owned();
        let versions = [("Version", env!("CARGO_PKG_VERSION").to_owned()), ("Chromium", chromium::version()), ("System", system)];
        // For a bug report, so without the data folder: it has the person's name in it.
        let details = versions.iter().map(|(name, value)| format!("{name}: {value}\n")).collect::<String>();
        let lines = versions
            .into_iter()
            .chain([("Your data", self.data_folder.display().to_string()), ("License", "MIT".to_owned())])
            .map(|(name, value)| line(look).child(div().w(px(130.)).flex_none().text_color(look.ink(0.5)).child(t(name))).child(div().flex_1().min_w_0().child(SharedString::from(value))));
        div()
            .child(
                div()
                    .pb(px(14.))
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .child(img(LOGO.clone()).size(px(56.)).flex_none())
                    .child(div().flex_1().min_w_0().text_color(look.ink(0.6)).child(t("A browser with its tabs in a sidebar, for Linux and Windows."))),
            )
            .children(lines)
            .child(
                div()
                    .py(px(18.))
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(self.text_button("copy-details", "Copy Details", cx, move |this, _, cx| this.copy_text(details.clone(), "Copied the details", cx)))
                    .child(self.text_button("source", "Source Code", cx, |this, window, cx| this.open_url(REPOSITORY, window, cx)))
                    .child(self.text_button("report", "Report a Bug", cx, |this, window, cx| this.open_url(&format!("{REPOSITORY}/issues"), window, cx))),
            )
            .child(div().text_size(px(12.)).text_color(look.ink(0.5)).child(t("A port of Cra by Victor Kildahl and its contributors.")))
    }

    // Controls

    /// One of a few, all in view.
    fn choices<T: Copy + PartialEq + 'static>(
        &self,
        id: &'static str,
        now: T,
        options: &[(T, &'static str)],
        cx: &mut Context<Self>,
        run: impl Fn(&mut Self, T, &mut Window, &mut Context<Self>) + Copy + 'static,
    ) -> Div {
        let look = self.look;
        let options: Vec<_> = options
            .iter()
            .enumerate()
            .map(|(i, &(value, name))| {
                div()
                    .id((id, i))
                    .flex_none()
                    .px(px(10.))
                    .py(px(5.))
                    .rounded(px(7.))
                    .text_size(px(13.))
                    .map(|option| if value == now { option.bg(look.ink(0.12)) } else { option.text_color(look.ink(0.55)).hover(move |style| style.bg(look.ink(0.05))) })
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| run(this, value, window, cx)))
                    .child(t(name))
            })
            .collect();
        div().flex().flex_wrap().justify_end().gap(px(2.)).children(options)
    }

    pub fn switch(&self, id: impl Into<gpui::ElementId>, on: bool, cx: &mut Context<Self>, run: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static) -> Stateful<Div> {
        let look = self.look;
        div()
            .id(id)
            .flex_none()
            .w(px(38.))
            .h(px(22.))
            .p(px(3.))
            .flex()
            .rounded(px(11.))
            .bg(look.ink(if on { 0.75 } else { 0.18 }))
            .when(on, |switch| switch.justify_end())
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| run(this, window, cx)))
            .child(div().size(px(16.)).rounded(px(8.)).bg(look.panel()))
    }

    pub fn text_button(&self, id: &'static str, text: &'static str, cx: &mut Context<Self>, run: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static) -> Stateful<Div> {
        let look = self.look;
        div()
            .id(id)
            .flex_none()
            .px(px(12.))
            .py(px(6.))
            .rounded(px(8.))
            .text_size(px(13.))
            .bg(look.pill())
            .hover(move |style| style.bg(look.pill_hover()))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| run(this, window, cx)))
            .child(t(text))
    }

    pub fn field(&self, field: &Entity<TextField>, width: f32, cx: &mut Context<Self>) -> Div {
        let look = self.look;
        div()
            .w(px(width))
            .px(px(10.))
            .py(px(6.))
            .rounded(px(8.))
            .bg(look.pill())
            .border_1()
            .border_color(look.border())
            // The page takes the keyboard back from a field when it is clicked. Not here.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "escape") {
                    this.leave_field(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(field.clone())
    }

    /// The themes a space can have, painted as they would be now.
    fn swatches(&self, space: &Space, window: &Window, cx: &mut Context<Self>) -> Div {
        let (look, id) = (self.look, space.id);
        let forced = self.settings.website_appearance.forces_dark();
        let swatches: Vec<_> = std::iter::once(SpaceTheme::first_space())
            .chain(SpaceTheme::presets())
            .enumerate()
            .map(|(i, theme)| {
                let chosen = theme.colors == space.theme.colors;
                let colors = Look::new(theme.paint_as(forced, is_dark(window)));
                div()
                    .id(("theme", i))
                    .p(px(2.))
                    .rounded(px(10.))
                    .border_2()
                    .border_color(look.ink(if chosen { 0.75 } else { 0. }))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.store.set_space_theme(id, theme.clone());
                        this.changed(window, cx);
                    }))
                    .child(div().w(px(40.)).h(px(28.)).rounded(px(6.)).border_1().border_color(look.border()).bg(colors.window()))
            })
            .collect();
        div().flex().flex_wrap().gap(px(4.)).children(swatches)
    }
}

fn line(look: Look) -> Div {
    div().flex().items_center().gap(px(20.)).py(px(9.)).border_b_1().border_color(look.ink(0.07))
}

fn words(look: Look, title: SharedString, detail: SharedString) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(title)
        .when(!detail.is_empty(), |words| words.child(div().text_size(px(12.)).text_color(look.ink(0.5)).child(detail)))
}

/// A setting and its control, side by side while there is room.
fn row(look: Look, title: SharedString, detail: SharedString, control: impl IntoElement) -> Div {
    line(look).flex_wrap().justify_between().py(px(14.)).child(words(look, title, detail).flex_1().min_w(px(170.))).child(div().max_w(px(380.)).child(control))
}

pub fn setting(look: Look, title: &'static str, detail: &'static str, control: impl IntoElement) -> Div {
    row(look, t(title).into(), if detail.is_empty() { "".into() } else { t(detail).into() }, control)
}

/// A setting whose control needs the whole width: it goes below.
fn block(look: Look, title: SharedString, detail: &'static str) -> Div {
    div().py(px(14.)).flex().flex_col().gap(px(12.)).border_b_1().border_color(look.ink(0.07)).child(words(look, title, detail.into()))
}

/// Arcus in small, in those colours.
fn small_window(look: Look) -> Div {
    let tab = |strength: f32| div().h(px(7.)).rounded(px(2.5)).bg(look.ink(strength));
    let text = |width: f32| div().h(px(3.)).w(px(width)).rounded(px(1.5)).bg(look.ink(0.2));
    div()
        .w(px(136.))
        .h(px(86.))
        .p(px(5.))
        .flex()
        .gap(px(5.))
        .rounded(px(8.))
        .bg(look.window())
        .border_1()
        .border_color(look.border())
        .child(div().flex_none().w(px(34.)).pt(px(3.)).flex().flex_col().gap(px(4.)).child(tab(0.1)).child(tab(0.32)).child(tab(0.14)).child(tab(0.14)))
        .child(div().flex_1().p(px(8.)).flex().flex_col().gap(px(5.)).rounded(px(4.)).bg(look.panel()).child(text(34.)).child(text(58.)).child(text(48.)))
}
