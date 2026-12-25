//! `arcus::settings`: a tab like the others, with this in the place of its page. The pages are the computer's, without
//! the ones about what a phone doesn't have.

use arcus_core::{
    Id,
    internal::{InternalPage, SettingsPage},
    language::{Language, t, t_with},
    search::SearchEngine,
    settings::{Appearance, Change, Settings},
    store::Store,
};

use crate::{
    app::{Message, Said, Scope},
    java::Object,
    sheet::swatches,
    view::{FILL, Look, MIDDLE, View, WRAP, sized},
};

pub const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
const PAGES: [SettingsPage; 5] = [SettingsPage::General, SettingsPage::Appearance, SettingsPage::Spaces, SettingsPage::Privacy, SettingsPage::About];
const DAY: i64 = 86_400;
const SIDE: f32 = 20.;

/// The settings with a list to choose from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice {
    Language,
    Engine,
    NewTabs,
    Archive,
}

impl Choice {
    pub fn title(self) -> &'static str {
        match self {
            Self::Language => "Language",
            Self::Engine => "Search engine",
            Self::NewTabs => "New tabs",
            Self::Archive => "Archive unused tabs",
        }
    }

    /// Each one with its name, and whether it is the one in use.
    pub fn options(self, settings: &Settings) -> Vec<(Change, &'static str, bool)> {
        match self {
            Self::Language => [(Language::System, "System"), (Language::English, "English"), (Language::French, "Français")]
                .map(|(language, name)| (Change::Language(language), name, settings.language == language))
                .to_vec(),
            Self::Engine => SearchEngine::ALL.map(|engine| (Change::SearchEngine(engine), engine.label(), settings.search_engine == engine)).to_vec(),
            Self::NewTabs => {
                [(true, "Top"), (false, "Bottom")].map(|(top, name)| (Change::NewTabsAtTop(top), name, settings.new_tabs_at_top == top)).to_vec()
            }
            Self::Archive => [
                (Some(DAY / 2), "12 hours"),
                (Some(DAY), "24 hours"),
                (Some(7 * DAY), "7 days"),
                (Some(30 * DAY), "30 days"),
                (Some(90 * DAY), "90 days"),
                (Some(180 * DAY), "180 days"),
                (None, "Never"),
            ]
            .map(|(time, name)| (Change::AutoArchive(time), name, settings.auto_archive_seconds() == time))
            .to_vec(),
        }
    }
}

/// The page of the settings that an address of Arcus's own opens here.
pub fn page_of(url: &str) -> Option<SettingsPage> {
    match InternalPage::parse(url)? {
        InternalPage::Settings(page) if PAGES.contains(&page) => Some(page),
        InternalPage::Settings(_) => Some(SettingsPage::General),
        // Where it can be cleared.
        InternalPage::History => Some(SettingsPage::Privacy),
    }
}

/// What the pages show.
pub struct Facts<'a> {
    pub store: &'a Store,
    pub settings: &'a Settings,
    pub visited: usize,
    /// Android opens the links of other apps with Arcus.
    pub is_default_browser: bool,
    /// What the space's colours are shown for.
    pub dark: bool,
    /// A name and a value, for "About".
    pub versions: &'a [(&'static str, String)],
}

pub struct SettingsView {
    pub whole: View,
    list: View,
    lines: View,
    pages: View,
    drawn: Option<SettingsPage>,
}

impl SettingsView {
    pub fn new(context: &Object) -> SettingsView {
        let whole = View::column(context);
        let list = View::scroll(context);
        let lines = View::column(context);
        list.add(&lines, sized(FILL, WRAP));
        whole.add(&list, sized(FILL, 0.).weight(1.));
        // Near the thumb, like everything that changes the page.
        let strip = View::scroll_across(context);
        let pages = View::row(context);
        pages.padding(SIDE - 8., 6., SIDE - 8., 8.);
        strip.add(&pages, sized(WRAP, WRAP));
        whole.add(&strip, sized(FILL, WRAP));
        SettingsView { whole, list, lines, pages, drawn: None }
    }

    pub fn draw(&mut self, context: &Object, look: &Look, said: &mut Said, page: SettingsPage, facts: &Facts) {
        said.forget(Scope::Settings);
        self.pages.clear();
        for other in PAGES {
            let here = other == page;
            let chip = View::text(context, t(other.title()), 14., look.ink(if here { 0.92 } else { 0.6 })).bold();
            chip.gravity(MIDDLE);
            chip.padding(14., 0., 14., 0.);
            chip.tappable(look.ink(if here { 0.1 } else { 0. }), look.ink(0.12), 20., said.say(Scope::Settings, Message::Settings(other)));
            self.pages.add(&chip, sized(WRAP, 40.).margins(1., 0., 1., 0.));
        }

        self.lines.clear();
        self.lines.padding(0., 22., 0., 20.);
        self.lines.add(&View::text(context, t(page.title()), 26., look.ink(0.92)).bold(), sized(FILL, WRAP).margins(SIDE, 0., SIDE, 10.));
        let mut draw = Draw { context, look, said, lines: &self.lines };
        match page {
            SettingsPage::Appearance => draw.appearance(facts),
            SettingsPage::Spaces => draw.spaces(facts),
            SettingsPage::Privacy => draw.privacy(facts),
            SettingsPage::About => draw.about(facts),
            _ => draw.general(facts),
        }
        // The same page, drawn again after a change, stays where it was.
        if self.drawn.replace(page) != Some(page) {
            self.list.scroll_to_top();
        }
    }
}

struct Draw<'a> {
    context: &'a Object,
    look: &'a Look,
    said: &'a mut Said,
    lines: &'a View,
}

impl Draw<'_> {
    fn words(&self, title: &str, detail: &str) -> View {
        let words = View::column(self.context);
        words.add(&View::text(self.context, title, 16., self.look.ink(0.92)).several_lines(), sized(FILL, WRAP));
        if !detail.is_empty() {
            words.add(&View::text(self.context, detail, 13., self.look.ink(0.55)).several_lines(), sized(FILL, WRAP).margins(0., 2., 0., 0.));
        }
        words
    }

    /// A line with something at its right. Without a message, it only shows it.
    fn line(&mut self, title: &str, detail: &str, right: Option<(View, f32, f32)>, message: Option<Message>) {
        let row = View::row(self.context);
        row.padding(SIDE, 13., SIDE, 13.);
        row.add(&self.words(title, detail), sized(0., WRAP).weight(1.));
        if let Some((view, width, height)) = right {
            row.add(&view, sized(width, height).margins(16., 0., 0., 0.));
        }
        if let Some(message) = message {
            row.tappable(0, self.look.ink(0.1), 0., self.said.say(Scope::Settings, message));
        }
        self.lines.add(&row, sized(FILL, WRAP));
    }

    fn value(&mut self, title: &str, detail: &str, value: &str, message: Option<Message>) {
        let value = View::text(self.context, value, 15., self.look.ink(0.6));
        self.line(title, detail, Some((value, WRAP, WRAP)), message);
    }

    fn choice(&mut self, choice: Choice, detail: &str, settings: &Settings) {
        let chosen = choice.options(settings).into_iter().find(|(_, _, chosen)| *chosen).map_or("", |(_, name, _)| name);
        self.value(t(choice.title()), detail, t(chosen), Some(Message::Choose(choice)));
    }

    fn button(&mut self, name: &str, message: Message) {
        let button = View::text(self.context, name, 15., self.look.ink(0.9));
        button.gravity(MIDDLE);
        button.tappable(self.look.ink(0.08), self.look.ink(0.12), 14., self.said.say(Scope::Settings, message));
        self.lines.add(&button, sized(FILL, 48.).margins(SIDE, 5., SIDE, 5.));
    }

    /// Over something that takes the whole width.
    fn heading(&mut self, title: &str, detail: &str) {
        self.lines.add(&self.words(title, detail), sized(FILL, WRAP).margins(SIDE, 13., SIDE, 10.));
    }

    fn general(&mut self, facts: &Facts) {
        let settings = facts.settings;
        if facts.is_default_browser {
            self.line(t("Default browser"), t("Arcus is the default"), None, None);
        } else {
            self.value(t("Default browser"), t("Opens the links you click in other apps."), t("Make Default"), Some(Message::MakeDefaultBrowser));
        }
        self.choice(Choice::Language, "", settings);
        self.choice(Choice::Engine, t("Used when what you type isn't an address."), settings);
        self.choice(Choice::NewTabs, t("Where they go in Today."), settings);
        let beside = settings.background_tabs_below_current;
        let switch = self.switch(beside);
        let change = Message::Set(Change::LinksBelowTheirPage(!beside));
        self.line(t("Open links next to their page"), t("Off, they go where new tabs go."), Some((switch, 46., 28.)), Some(change));
        self.choice(Choice::Archive, t("Only in Today. Pinned tabs and favorites stay."), settings);
    }

    fn switch(&self, on: bool) -> View {
        const LEFT: i32 = 3;
        const RIGHT: i32 = 5;
        const MIDDLE_Y: i32 = 16;
        let track = View::frame(self.context);
        track.ground(self.look.ink(if on { 0.75 } else { 0.18 }), 14.);
        let knob = View::frame(self.context);
        knob.ground(self.look.raised(), 11.);
        track.add(&knob, sized(22., 22.).at(MIDDLE_Y | if on { RIGHT } else { LEFT }).margins(3., 0., 3., 0.));
        track
    }

    fn appearance(&mut self, facts: &Facts) {
        self.heading(t("Theme"), t("For Arcus and for the websites that have both."));
        let row = View::row(self.context);
        for (appearance, name) in [(Appearance::Automatic, "System"), (Appearance::Light, "Light"), (Appearance::Dark, "Dark")] {
            let here = facts.settings.website_appearance == appearance;
            let part = View::text(self.context, t(name), 15., self.look.ink(if here { 0.92 } else { 0.6 }));
            part.gravity(MIDDLE);
            let message = self.said.say(Scope::Settings, Message::Set(Change::Appearance(appearance)));
            part.tappable(self.look.ink(if here { 0.16 } else { 0.05 }), self.look.ink(0.12), 14., message);
            row.add(&part, sized(0., 48.).weight(1.).margins(4., 0., 4., 0.));
        }
        self.lines.add(&row, sized(FILL, WRAP).margins(SIDE - 4., 0., SIDE - 4., 14.));

        let space = facts.store.focused_space();
        self.heading(&t_with("Colors of {}", &space.title), t("Every space has its own."));
        let id = space.id;
        let grid = View::column(self.context);
        swatches(self.context, self.said, Scope::Settings, &grid, |theme| Message::SpaceTheme(id, theme), facts.dark);
        self.lines.add(&grid, sized(FILL, WRAP).margins(SIDE - 6., 0., SIDE - 6., 0.));
    }

    fn spaces(&mut self, facts: &Facts) {
        let spaces: Vec<(Id, String)> = facts.store.spaces().iter().map(|space| (space.id, format!("{}  {}", space.emoji, space.title))).collect();
        for (id, name) in spaces {
            let more = View::symbol(self.context, "more", self.look.ink(0.5));
            self.line(name.trim(), "", Some((more, 24., 24.)), Some(Message::SpaceMenu(id)));
        }
        self.button(t("New Space"), Message::NewSpace);
    }

    fn privacy(&mut self, facts: &Facts) {
        let pages = match facts.visited {
            0 => t("No page is kept.").to_owned(),
            1 => t("1 page, kept on this phone.").to_owned(),
            count => t_with("{} pages, kept on this phone.", &count.to_string()),
        };
        self.line(t("Browsing history"), &pages, None, None);
        if facts.visited > 0 {
            self.button(t("Clear History…"), Message::AskClearHistory);
        }
    }

    fn about(&mut self, facts: &Facts) {
        for (name, value) in facts.versions {
            self.value(t(name), "", value, None);
        }
        self.value(t("License"), "", "MIT", None);
        self.button(t("Copy Details"), Message::CopyDetails);
        self.button(t("Source Code"), Message::Visit(REPOSITORY.to_owned()));
        self.button(t("Report a Bug"), Message::Visit(format!("{REPOSITORY}/issues")));
        let credit = View::text(self.context, t("A port of Cra by Victor Kildahl and its contributors."), 13., self.look.ink(0.5)).several_lines();
        self.lines.add(&credit, sized(FILL, WRAP).margins(SIDE, 14., SIDE, 0.));
    }
}
