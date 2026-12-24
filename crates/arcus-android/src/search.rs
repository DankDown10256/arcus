//! Where addresses and searches are typed: the field just above the keyboard, and over it the suggestions, the best one
//! at the bottom, the closest to the thumb.

use arcus_core::{
    language::t,
    suggestions::{Suggestion, Target},
};

use crate::{
    app::{Message, Said, Scope},
    java::Object,
    view::{BOTTOM, FILL, Look, View, WRAP, sized},
};

pub struct Search {
    whole: View,
    actions: View,
    rows: View,
    line: View,
    pub field: View,
    pub open: bool,
    pub new_tab: bool,
    /// The address the field started with. Until it is changed, nothing was typed.
    pub before: String,
    pub text: String,
    /// The best one first.
    pub suggestions: Vec<Suggestion>,
}

impl Search {
    pub fn new(context: &Object, root: &View, said: &mut Said) -> Search {
        let whole = View::column(context);
        whole.gravity(BOTTOM);
        // What is behind doesn't get the taps.
        whole.on_tap(said.say(Scope::Always, Message::CloseSearch));
        let scroll = View::scroll(context);
        let rows = View::column(context);
        rows.gravity(BOTTOM);
        scroll.add(&rows, sized(FILL, WRAP));
        whole.add(&scroll, sized(FILL, 0.).weight(1.));
        let actions = View::row(context);
        whole.add(&actions, sized(FILL, WRAP).margins(12., 4., 12., 4.));
        let line = View::row(context);
        let field = View::field(context, 17.,said.say(Scope::Always, Message::Enter));
        field.padding(20., 0., 20., 0.);
        line.add(&field, sized(0., FILL).weight(1.));
        whole.add(&line, sized(FILL, 54.).margins(12., 4., 12., 8.));
        whole.show(false);
        root.add(&whole, sized(FILL, FILL));
        Search { whole, actions, rows, line, field, open: false, new_tab: false, before: String::new(), text: String::new(), suggestions: Vec::new() }
    }

    pub fn show(&mut self, look: &Look, url: &str, new_tab: bool) {
        self.open = true;
        self.new_tab = new_tab;
        self.before = url.to_owned();
        self.text = url.to_owned();
        self.whole.gradient(&look.0);
        self.line.ground(look.ink(0.1), 27.);
        self.field.text_color(look.ink(0.95));
        self.field.hint(t("Search or Enter URL…"), look.ink(0.45));
        self.field.set_text(url);
        self.whole.show(true);
        self.whole.alpha(0.);
        self.whole.glide(0., 0., 1., None);
        self.field.keyboard(true);
        self.field.select_all();
    }

    /// What was typed. The address it started with doesn't count.
    pub fn typed(&self) -> &str {
        if self.text == self.before { "" } else { &self.text }
    }

    pub fn close(&mut self, said: &mut Said) {
        if self.open {
            self.open = false;
            self.field.keyboard(false);
            self.whole.glide(0., 0., 0., Some(said.say(Scope::Ends, Message::SearchClosed)));
        }
    }

    pub fn closed(&self) {
        if !self.open {
            self.whole.show(false);
        }
    }

    pub fn room(&self, top: f32, bottom: f32) {
        self.whole.padding(0., top, 0., bottom);
    }

    /// `actions` are for the page in front: a symbol, its name and what it does.
    pub fn draw(&self, context: &Object, look: &Look, said: &mut Said, actions: Vec<(&str, &str, Message)>) {
        said.forget(Scope::Search);
        self.actions.clear();
        self.actions.show(!actions.is_empty());
        for (symbol, name, message) in actions {
            let button = View::symbol(context, symbol, look.ink(0.8));
            button.padding(0., 12., 0., 12.);
            button.named(name);
            button.tappable(look.ink(0.07), look.ink(0.14), 16., said.say(Scope::Search, message));
            self.actions.add(&button, sized(0., 48.).weight(1.).margins(3., 0., 3., 0.));
        }
        self.rows.clear();
        self.rows.padding(12., 8., 12., 0.);
        for (at, suggestion) in self.suggestions.iter().enumerate().rev() {
            let row = View::column(context);
            row.gravity(16);
            row.padding(16., 0., 16., 0.);
            // The one that Enter takes.
            let ground = look.ink(if at == 0 { 0.1 } else { 0. });
            row.tappable(ground, look.ink(0.14), 14., said.say(Scope::Search, Message::Pick(at)));
            row.add(&View::text(context, &suggestion.title, 16., look.ink(0.92)), sized(FILL, WRAP));
            if !suggestion.detail.is_empty() {
                row.add(&View::text(context, &suggestion.detail, 13., look.ink(0.5)), sized(FILL, WRAP));
            }
            self.rows.add(&row, sized(FILL, 56.).margins(0., 1., 0., 1.));
        }
    }
}

/// The core's commands are the computer's. These are the ones a phone has.
pub fn fits_a_phone(suggestion: &Suggestion) -> bool {
    use arcus_core::actions::Action::*;
    match suggestion.target {
        Target::Run(action) => matches!(action, CloseTab | ReopenClosedTab | CopyUrl | Reload | GoBack | GoForward | PinTab | FavoriteTab | ClearToday | NewSpace | NextTheme | Settings),
        _ => true,
    }
}

/// Private tabs have one space with its own look, and nowhere to stay.
pub fn fits_private_tabs(suggestion: &Suggestion) -> bool {
    use arcus_core::actions::Action::*;
    !matches!(suggestion.target, Target::Run(PinTab | FavoriteTab | NewSpace | NextTheme))
}
