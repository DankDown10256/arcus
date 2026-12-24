//! The menus: a short list that comes up from the bottom, where the thumb is.

use arcus_core::theme::{Paint, Rgb, SpaceTheme};

use crate::{
    app::{Message, Said, Scope},
    java::Object,
    view::{BOTTOM, DOWN, FILL, LEFT, Look, MIDDLE, View, WRAP, color, sized},
};

/// The colours a space can have, four in a row.
pub fn swatches(context: &Object, said: &mut Said, scope: Scope, lines: &View, choose: impl Fn(SpaceTheme) -> Message, dark: bool) {
    let themes: Vec<_> = [SpaceTheme::first_space()].into_iter().chain(SpaceTheme::presets()).collect();
    for some in themes.chunks(4) {
        let row = View::row(context);
        for at in 0..4 {
            let place = sized(0., 56.).weight(1.).margins(6., 6., 6., 6.);
            let Some(theme) = some.get(at) else {
                row.add(&View::frame(context), place);
                continue;
            };
            let paint: Paint = theme.paint(dark);
            let swatch = View::frame(context);
            swatch.clip(color(paint.end, 1.), 16.);
            let colors = View::frame(context);
            colors.gradient(&paint);
            swatch.add(&colors, sized(FILL, FILL));
            swatch.on_tap(said.say(scope, choose(theme.clone())));
            row.add(&swatch, place.at(MIDDLE));
        }
        lines.add(&row, sized(FILL, WRAP));
    }
}

pub struct Sheet {
    whole: View,
    shade: View,
    card: View,
    pub open: bool,
}

impl Sheet {
    pub fn new(context: &Object, root: &View, said: &mut Said) -> Sheet {
        let whole = View::frame(context);
        let shade = View::frame(context);
        shade.ground(color(Rgb::BLACK, 0.4), 0.);
        shade.on_tap(said.say(Scope::Always, Message::CloseSheet));
        whole.add(&shade, sized(FILL, FILL));
        let card = View::drag(context, said.say(Scope::Always, Message::SheetDrag), DOWN);
        whole.add(&card, sized(FILL, WRAP).at(BOTTOM));
        whole.show(false);
        root.add(&whole, sized(FILL, FILL));
        Sheet { whole, shade, card, open: false }
    }

    /// The card, empty, for `show` to bring up with its new content.
    fn start(&self, context: &Object, look: &Look, title: &str, bottom: f32) -> View {
        self.card.clear();
        self.card.clip(look.raised(), 22.);
        // The lower corners stay out of sight.
        self.card.margins(0., 0., 0., -22.);
        let lines = View::column(context);
        lines.padding(8., 14., 8., bottom + 30.);
        let name = View::text(context, title, 14., look.ink(0.55));
        lines.add(&name, sized(FILL, WRAP).margins(14., 0., 14., 8.));
        self.card.add(&lines, sized(FILL, WRAP));
        lines
    }

    fn come_up(&mut self) {
        self.whole.show(true);
        self.shade.alpha(0.);
        self.shade.glide(0., 0., 1., None);
        if !self.open {
            // Its height isn't known until Android has laid it out: from below anything it can be.
            self.card.shift(0., self.whole.height().max(1200.) / 2.);
        }
        self.card.glide(0., 0., 1., None);
        self.open = true;
    }

    pub fn show(&mut self, context: &Object, look: &Look, said: &mut Said, title: &str, choices: Vec<(String, Message)>, bottom: f32) {
        said.forget(Scope::Sheet);
        let lines = self.start(context, look, title, bottom);
        for (words, message) in choices {
            let line = View::text(context, &words, 17., look.ink(0.92));
            line.gravity(LEFT | 16);
            line.padding(14., 0., 14., 0.);
            line.tappable(0, look.ink(0.12), 12., said.say(Scope::Sheet, message));
            lines.add(&line, sized(FILL, 52.));
        }
        self.come_up();
    }

    /// The colours a space can have.
    pub fn show_colors(&mut self, context: &Object, look: &Look, said: &mut Said, title: &str, choose: impl Fn(SpaceTheme) -> Message, dark: bool, bottom: f32) {
        said.forget(Scope::Sheet);
        let lines = self.start(context, look, title, bottom);
        swatches(context, said, Scope::Sheet, &lines, choose, dark);
        self.come_up();
    }

    pub fn close(&mut self, said: &mut Said) {
        if self.open {
            self.open = false;
            self.shade.glide(0., 0., 0., None);
            self.card.glide(0., self.card.height().max(1.), 1., Some(said.say(Scope::Ends, Message::SheetClosed)));
        }
    }

    pub fn follow(&self, y: f32) {
        self.card.shift(0., y.max(0.));
    }

    pub fn settle(&self) {
        self.card.glide(0., 0., 1., None);
    }

    pub fn is_far(&self, y: f32) -> bool {
        y > self.card.height() / 3.
    }

    /// Once it is out of sight.
    pub fn closed(&self) {
        if !self.open {
            self.whole.show(false);
        }
    }
}
