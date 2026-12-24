//! The sidebar, as large as the screen: the favorites, the pinned tabs and today's, with the spaces under the thumb.

use std::path::Path;

use arcus_core::{
    Id, favorites,
    internal::InternalPage,
    language::t,
    model::SidebarItem,
    store::{Section, Store},
};

use crate::{
    app::{Message, Said, Scope},
    java::Object,
    pages::Pages,
    view::{BOTTOM, DOWN, FILL, Look, MIDDLE, SIDEWAYS, View, WRAP, sized},
};

const SIDE: f32 = 14.;
const ROW: f32 = 50.;
/// The spaces at the bottom.
const SPACES: f32 = 60.;

pub struct Panel {
    whole: View,
    list: View,
    lines: View,
    spaces: View,
    pub open: bool,
}

/// The website's picture, or its first letter until there is one.
pub fn site_picture(context: &Object, look: &Look, cache: &Path, item: &SidebarItem, size: f32) -> View {
    if item.tab().is_some_and(|tab| InternalPage::parse(&tab.url).is_some()) {
        return View::symbol(context, "settings", look.ink(0.8));
    }
    let host = item.tab().and_then(|tab| tab.favicon_key.clone()).unwrap_or_default();
    let is_plain = !host.is_empty() && host.chars().all(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '.' | '-'));
    let path = cache.join("icons").join(format!("{host}.png"));
    if let Some(picture) = Some(path).filter(|path| is_plain && path.exists()).and_then(|path| View::picture(context, &path.to_string_lossy())) {
        return picture;
    }
    let name = host.strip_prefix("www.").unwrap_or(&host);
    let letter = name.chars().next().map_or_else(|| "·".to_owned(), |letter| letter.to_uppercase().collect());
    let view = View::text(context, &letter, size * 0.55, look.ink(0.7)).bold();
    view.gravity(MIDDLE);
    view.ground(look.ink(0.1), size * 0.3);
    view
}

impl Panel {
    pub fn new(context: &Object, root: &View, said: &mut Said) -> Panel {
        let whole = View::drag(context, said.say(Scope::Always, Message::PanelDrag), DOWN | SIDEWAYS);
        let list = View::scroll(context);
        let lines = View::column(context);
        // A short list sits low, near the thumb.
        lines.gravity(BOTTOM);
        list.add(&lines, sized(FILL, WRAP));
        whole.add(&list, sized(FILL, FILL));
        whole.drag_list(&list);
        let spaces = View::row(context);
        whole.add(&spaces, sized(FILL, SPACES).at(BOTTOM));
        whole.show(false);
        root.add(&whole, sized(FILL, FILL));
        Panel { whole, list, lines, spaces, open: false }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(&self, context: &Object, look: &Look, said: &mut Said, store: &Store, pages: &Pages, cache: &Path, top: f32, bottom: f32) {
        said.forget(Scope::Panel);
        self.whole.gradient(&look.0);
        self.list.margins(0., top, 0., bottom + SPACES);
        self.lines.clear();
        self.lines.padding(SIDE, 16., SIDE, 8.);
        let space = store.focused_space();
        let mut draw = Draw { context, look, said, store, pages, cache, lines: &self.lines };

        let name = View::text(context, format!("{} {}", space.emoji, space.title).trim(), 22., look.ink(0.92)).bold();
        name.on_tap(draw.said.say(Scope::Panel, Message::SpaceMenu(space.id)));
        self.lines.add(&name, sized(FILL, WRAP).margins(6., 0., 6., 14.));
        draw.favorites(space.favorites_container_id);
        draw.list(space.pinned_container_id);
        draw.today_line();
        draw.new_tab();
        draw.list(space.today_container_id);

        self.spaces.clear();
        self.spaces.margins(0., 0., 0., bottom);
        self.spaces.padding(SIDE, 0., SIDE, 0.);
        let more = draw.button("more", t("Settings"), Message::MainMenu);
        self.spaces.add(&more, sized(46., 46.));
        let middle = View::row(context);
        middle.gravity(MIDDLE);
        for other in store.spaces() {
            let here = other.id == space.id;
            let letter = other.title.chars().next().map(|letter| letter.to_uppercase().collect::<String>()).unwrap_or_default();
            let chip = View::text(context, if other.emoji.is_empty() { &letter } else { &other.emoji }, 18., look.ink(0.9));
            chip.gravity(MIDDLE);
            chip.named(&other.title);
            chip.tappable(look.ink(if here { 0.14 } else { 0. }), look.ink(0.14), 14., draw.said.say(Scope::Panel, Message::Space(other.id)));
            chip.on_hold(draw.said.say(Scope::Panel, Message::SpaceMenu(other.id)));
            chip.alpha(if here { 1. } else { 0.55 });
            middle.add(&chip, sized(44., 44.).margins(2., 0., 2., 0.));
        }
        self.spaces.add(&middle, sized(0., FILL).weight(1.));
        let plus = draw.button("plus", t("New Tab"), Message::NewTab);
        self.spaces.add(&plus, sized(46., 46.));
    }

    // It moves in pixels, like the finger.

    pub fn prepare(&mut self) {
        self.whole.show(true);
    }

    pub fn follow(&self, y: f32) {
        self.whole.shift(0., y.max(0.));
    }

    pub fn come_up(&mut self) {
        self.open = true;
        self.whole.show(true);
        self.whole.glide(0., 0., 1., None);
    }

    pub fn go_down(&mut self, height: f32, said: &mut Said) {
        self.open = false;
        self.whole.glide(0., height, 1., Some(said.say(Scope::Ends, Message::PanelClosed)));
    }

    pub fn closed(&self) {
        if !self.open {
            self.whole.show(false);
        }
    }

    pub fn slide(&self, x: f32) {
        self.list.shift(x, 0.);
    }

    pub fn glide(&self, x: f32, after: Option<i64>) {
        self.list.glide(x, 0., 1., after);
    }
}

struct Draw<'a> {
    context: &'a Object,
    look: &'a Look,
    said: &'a mut Said,
    store: &'a Store,
    pages: &'a Pages,
    cache: &'a Path,
    lines: &'a View,
}

impl Draw<'_> {
    fn button(&mut self, symbol: &str, name: &str, message: Message) -> View {
        let button = View::symbol(self.context, symbol, self.look.ink(0.8));
        button.padding(11., 11., 11., 11.);
        button.named(name);
        button.tappable(0, self.look.ink(0.14), 23., self.said.say(Scope::Panel, message));
        button
    }

    fn favorites(&mut self, container: Id) {
        let tabs = self.store.tabs_under(container);
        if tabs.is_empty() {
            return;
        }
        // As on the computer, in a sidebar as wide as a phone.
        let columns = favorites::columns(tabs.len(), 340);
        for some in tabs.chunks(columns) {
            let row = View::row(self.context);
            for at in 0..columns {
                let place = sized(0., 58.).weight(1.).margins(4., 4., 4., 4.);
                let tile = View::frame(self.context);
                if let Some(&id) = some.get(at)
                    && let Some(item) = self.store.item(id)
                {
                    let here = self.store.selected() == Some(id);
                    let message = self.said.say(Scope::Panel, Message::Select(id));
                    tile.tappable(self.look.ink(if here { 0.18 } else { 0.08 }), self.look.ink(0.14), 14., message);
                    tile.on_hold(self.said.say(Scope::Panel, Message::TabMenu(id)));
                    tile.named(&item.display_title());
                    let picture = site_picture(self.context, self.look, self.cache, item, 24.);
                    tile.add(&picture, sized(24., 24.).at(MIDDLE));
                }
                row.add(&tile, place);
            }
            self.lines.add(&row, sized(FILL, WRAP));
        }
        self.lines.add(&View::frame(self.context), sized(FILL, 8.));
    }

    fn list(&mut self, container: Id) {
        for row in self.store.rows(container) {
            let Some(item) = self.store.item(row.id) else { continue };
            let line = View::row(self.context);
            let here = self.store.selected() == Some(row.id);
            let ground = self.look.ink(if here { 0.14 } else { 0. });
            let (tap, hold) = if item.is_folder() { (Message::ToggleFolder(row.id), Message::FolderMenu(row.id)) } else { (Message::Select(row.id), Message::TabMenu(row.id)) };
            line.tappable(ground, self.look.ink(0.12), 14., self.said.say(Scope::Panel, tap));
            line.on_hold(self.said.say(Scope::Panel, hold));

            let picture = if item.is_folder() {
                View::symbol(self.context, "folder", self.look.ink(0.7))
            } else {
                site_picture(self.context, self.look, self.cache, item, 22.)
            };
            line.add(&picture, sized(22., 22.).margins(12. + 18. * row.depth as f32, 0., 12., 0.));
            // A tab whose page isn't loaded is a little paler.
            let strength = if here || item.is_folder() || self.pages.is_loaded(row.id) { 0.92 } else { 0.66 };
            line.add(&View::text(self.context, &item.display_title(), 16., self.look.ink(strength)), sized(0., WRAP).weight(1.));
            let closes = self.store.section(row.id) == Some(Section::Today) || self.pages.is_loaded(row.id);
            if item.is_tab() && closes {
                let close = View::symbol(self.context, "close", self.look.ink(0.5));
                close.padding(14., 14., 14., 14.);
                close.named(t("Close Tab"));
                close.tappable(0, self.look.ink(0.14), 24., self.said.say(Scope::Panel, Message::CloseTab(row.id)));
                line.add(&close, sized(ROW, ROW));
            }
            self.lines.add(&line, sized(FILL, ROW).margins(0., 1., 0., 1.));
        }
    }

    /// Between what stays and what goes by itself.
    fn today_line(&mut self) {
        let line = View::row(self.context);
        line.add(&View::text(self.context, t("Today"), 13., self.look.ink(0.5)), sized(0., WRAP).weight(1.).margins(12., 0., 0., 0.));
        if !self.store.rows(self.store.focused_space().today_container_id).is_empty() {
            let clear = View::text(self.context, t("Clear"), 13., self.look.ink(0.6));
            clear.gravity(MIDDLE);
            clear.padding(12., 0., 12., 0.);
            clear.tappable(0, self.look.ink(0.12), 12., self.said.say(Scope::Panel, Message::ClearToday));
            line.add(&clear, sized(WRAP, 40.));
        }
        self.lines.add(&line, sized(FILL, 40.).margins(0., 6., 0., 0.));
    }

    fn new_tab(&mut self) {
        let line = View::row(self.context);
        line.tappable(0, self.look.ink(0.12), 14., self.said.say(Scope::Panel, Message::NewTab));
        line.add(&View::symbol(self.context, "plus", self.look.ink(0.6)), sized(22., 22.).margins(12., 0., 12., 0.));
        line.add(&View::text(self.context, t("New Tab"), 16., self.look.ink(0.6)), sized(0., WRAP).weight(1.));
        self.lines.add(&line, sized(FILL, ROW));
    }
}
