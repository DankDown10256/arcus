//! The menus on a row of the sidebar and on the page.

use arcus_core::{
    Id,
    actions::Action,
    language::{t, t_with},
    model::SidebarItem,
    store::Section,
};
use gpui::{ClickEvent, Context, MouseButton, Pixels, Point, SharedString, Window, anchored, deferred, div, prelude::*, px};

use crate::{browser::Browser, chromium::PageMenu, style::shadow};

#[derive(Clone)]
pub enum Command {
    Run(Action),
    /// An action on that tab, which may not be the one in front.
    OnTab(Action, Id),
    Close(Id),
    CopyUrl(Id),
    MoveToSpace(Id, Id),
    DeleteFolder(Id),
    OpenLink { from: Id, url: String },
    CopyText(String),
    CopyImage(String),
    SaveImage(String),
    Search(String),
    Copy,
    Cut,
    Paste,
}

pub enum Entry {
    Item(SharedString, Command),
    Line,
}

pub struct Menu {
    at: Point<Pixels>,
    entries: Vec<Entry>,
}

fn item(label: &'static str, command: Command) -> Entry {
    Entry::Item(t(label).into(), command)
}

impl Browser {
    pub fn show_row_menu(&mut self, id: Id, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(row) = self.store.item(id) else { return };
        let mut entries = Vec::new();
        if row.is_folder() {
            // Its owner fills a live folder, so its name isn't ours to change.
            if row.is_live_folder() {
                return;
            }
            entries.push(item("Rename…", Command::OnTab(Action::RenameTab, id)));
            entries.push(item("Delete Folder", Command::DeleteFolder(id)));
        } else {
            let section = self.store.section(id);
            let tab = row.tab();
            entries.push(item(if section == Some(Section::Pinned) { "Unpin Tab" } else { "Pin Tab" }, Command::OnTab(Action::PinTab, id)));
            entries.push(item(
                if section == Some(Section::Favorites) { "Remove from Favorites" } else { "Add to Favorites" },
                Command::OnTab(Action::FavoriteTab, id),
            ));
            for space in self.store.spaces().iter().filter(|space| space.id != self.store.focused_space().id) {
                entries.push(Entry::Item(t_with("Move to {}", &space.title).into(), Command::MoveToSpace(id, space.id)));
            }
            entries.push(Entry::Line);
            entries.push(item("Rename…", Command::OnTab(Action::RenameTab, id)));
            entries.push(item("Duplicate Tab", Command::OnTab(Action::DuplicateTab, id)));
            entries.push(item("Copy URL", Command::CopyUrl(id)));
            entries.push(item(if tab.is_some_and(|tab| tab.muted) { "Unmute Tab" } else { "Mute Tab" }, Command::OnTab(Action::MuteTab, id)));
            if section != Some(Section::Today) && tab.is_some_and(|tab| tab.is_away_from_home()) {
                entries.push(item("Reset Pinned Tab", Command::OnTab(Action::ResetTab, id)));
            }
            entries.push(Entry::Line);
            entries.push(item("Close Tab", Command::Close(id)));
        }
        self.menu = Some(Menu { at, entries });
        cx.notify();
    }

    pub fn show_page_menu(&mut self, from: Id, menu: PageMenu, cx: &mut Context<Self>) {
        let at = self.page_view.read(cx).position_in_window(menu.x, menu.y);
        let mut entries = Vec::new();
        if let Some(url) = menu.link {
            entries.push(item("Open Link in New Tab", Command::OpenLink { from, url: url.clone() }));
            entries.push(item("Copy Link", Command::CopyText(url)));
            entries.push(Entry::Line);
        }
        if let Some(url) = menu.image {
            entries.push(item("Copy Image", Command::CopyImage(url.clone())));
            entries.push(item("Save Image", Command::SaveImage(url.clone())));
            // These two hold the image itself or only mean something to the page.
            if !url.starts_with("data:") && !url.starts_with("blob:") {
                entries.push(item("Copy Image Address", Command::CopyText(url)));
            }
            entries.push(Entry::Line);
        }
        let selection = menu.selection.trim().to_owned();
        if !selection.is_empty() {
            if menu.editable {
                entries.push(item("Cut", Command::Cut));
            }
            entries.push(item("Copy", Command::Copy));
        }
        if menu.editable {
            entries.push(item("Paste", Command::Paste));
        } else if !selection.is_empty() {
            entries.push(Entry::Item(t_with("Search {}", self.settings.search_engine.label()).into(), Command::Search(selection.clone())));
        }
        if entries.is_empty() {
            entries.push(item("Go Back", Command::Run(Action::GoBack)));
            entries.push(item("Go Forward", Command::Run(Action::GoForward)));
            entries.push(item("Refresh the Page", Command::Run(Action::Reload)));
            entries.push(item("Copy URL", Command::Run(Action::CopyUrl)));
        }
        if !matches!(entries.last(), Some(Entry::Line)) {
            entries.push(Entry::Line);
        }
        entries.push(item("Developer Tools", Command::Run(Action::DevTools)));
        self.menu = Some(Menu { at, entries });
        cx.notify();
    }

    pub fn close_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            cx.notify();
        }
    }

    fn run_command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        match command {
            Command::Run(action) => self.run(action, window, cx),
            Command::OnTab(action, id) => self.run_on_tab(action, id, window, cx),
            Command::Close(id) => self.close_tab(id, window, cx),
            Command::CopyUrl(id) => {
                if let Some(url) = self.store.item(id).and_then(SidebarItem::tab).map(|tab| tab.url.clone()) {
                    self.copy_text(url, "Copied the URL", cx);
                }
            }
            Command::MoveToSpace(id, space) => {
                self.store.move_to_space(id, space);
                self.changed(window, cx);
            }
            Command::DeleteFolder(id) => self.delete_folder(id, window, cx),
            Command::OpenLink { from, url } => self.open_from(from, &url, true, window, cx),
            Command::CopyText(text) => self.copy_text(text, "Copied the link", cx),
            Command::CopyImage(url) => {
                if let Some(page) = self.selected_page() {
                    page.copy_image(&url);
                }
            }
            Command::SaveImage(url) => {
                if let Some(page) = self.selected_page() {
                    page.download(&url);
                }
            }
            Command::Search(text) => {
                let url = self.settings.search_engine.search_url(&text);
                self.open_url(&url, window, cx);
            }
            Command::Copy => self.page_view.update(cx, |view, cx| view.copy(cx)),
            Command::Cut => self.page_view.update(cx, |view, cx| view.cut(cx)),
            Command::Paste => {
                self.page_view.update(cx, |view, cx| view.paste_text(cx));
            }
        }
    }

    pub fn render_menu(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let menu = self.menu.as_ref()?;
        let look = self.look;
        let rows = menu.entries.iter().enumerate().map(|(i, entry)| match entry {
            Entry::Line => div().h(px(1.)).my(px(5.)).mx(px(8.)).bg(look.border()).into_any_element(),
            Entry::Item(label, command) => {
                let command = command.clone();
                div()
                    .id(i)
                    .px(px(10.))
                    .py(px(5.))
                    .rounded(px(6.))
                    .hover(move |style| style.bg(look.ink(0.08)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.close_menu(cx);
                        this.run_command(command.clone(), window, cx);
                    }))
                    .child(label.clone())
                    .into_any_element()
            }
        });
        let card = div()
            .id("menu")
            .occlude()
            .min_w(px(190.))
            .p(px(5.))
            .rounded(px(10.))
            .bg(look.panel())
            .border_1()
            .border_color(look.border())
            .shadow(shadow(6., 20., 0.22))
            .text_size(px(13.))
            .text_color(look.ink(0.9))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.close_menu(cx)))
            // A right click on the menu itself is nobody's.
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .children(rows);
        Some(deferred(anchored().position(menu.at).snap_to_window_with_margin(px(8.)).child(card)).with_priority(2))
    }
}
