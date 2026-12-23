//! What lies over the window: the command bar, which also asks for names, the find bar, and the toast.

use arcus_core::{
    Id, Timestamp,
    internal::InternalPage,
    language::{t, t_with},
    suggestions::{self, Suggestion, Target},
};
use gpui::{ClickEvent, Context, FontWeight, KeyDownEvent, MouseButton, SharedString, Window, deferred, div, prelude::*, px};

use crate::{assets::icon, browser::Browser, sidebar::internal_icon, style::shadow};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// What is entered opens in a new tab.
    NewTab,
    /// What is entered loads in the tab in front.
    EditAddress,
    Name(Naming),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Naming {
    Item(Id),
    NewFolder,
    NewSpace,
    Space,
}

pub struct CommandBar {
    mode: Mode,
    rows: Vec<Suggestion>,
    chosen: usize,
}

impl Browser {
    // The command bar

    pub fn open_command_bar(&mut self, mode: Mode, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let placeholder = match mode {
            Mode::NewTab | Mode::EditAddress => "Search or Enter URL…",
            Mode::Name(Naming::Item(_)) => "Name",
            Mode::Name(Naming::NewFolder) => "New folder's name",
            Mode::Name(Naming::NewSpace) => "New space's name",
            Mode::Name(Naming::Space) => "Space's name",
        };
        self.command_field.update(cx, |field, cx| field.start(text, t(placeholder), window, cx));
        self.command_bar = Some(CommandBar { mode, rows: Vec::new(), chosen: 0 });
        self.close_menu(cx);
        self.update_suggestions(window, cx);
        cx.focus_view(&self.command_field, window);
    }

    pub fn close_command_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.command_bar.take().is_some() {
            self.focus_page(window, cx);
            cx.notify();
        }
    }

    /// Lists what goes with the typed text, and completes it in the field when it starts a known address.
    pub fn update_suggestions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bar) = &mut self.command_bar else { return };
        bar.chosen = 0;
        bar.rows = Vec::new();
        if matches!(bar.mode, Mode::NewTab | Mode::EditAddress) {
            let (home, now) = (dirs::home_dir(), Timestamp::now());
            let field = self.command_field.read(cx);
            let text = field.text();
            let completion = if field.is_adding() { suggestions::complete(text, &self.history, now) } else { None };
            bar.rows = suggestions::suggest(text, completion.as_ref(), &self.store, &self.history, self.settings.search_engine, home.as_deref(), now);
            if let Some(completion) = completion {
                self.command_field.update(cx, |field, cx| field.propose(&completion.rest, window, cx));
            }
        }
        cx.notify();
    }

    fn commit_command_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bar) = &self.command_bar else { return };
        let mode = bar.mode;
        let chosen = bar.rows.get(bar.chosen).map(|row| row.target.clone());
        let text = self.command_field.read(cx).text().to_owned();
        self.close_command_bar(window, cx);
        let now = Timestamp::now();
        match (mode, chosen) {
            (Mode::Name(naming), _) => {
                match naming {
                    Naming::Item(id) => self.store.rename(id, &text),
                    Naming::Space => self.store.rename_space(self.store.focused_space().id, &text),
                    Naming::NewFolder => {
                        self.store.new_folder(&text, now);
                    }
                    Naming::NewSpace => {
                        self.store.add_space(&text, now);
                    }
                }
                self.changed(window, cx);
            }
            (_, Some(Target::Open(url))) => {
                self.history.typed(&url, now);
                self.go_to(&url, mode, window, cx);
            }
            (_, Some(Target::Search(url))) => self.go_to(&url, mode, window, cx),
            (_, Some(Target::SwitchTo(id))) => self.select(id, window, cx),
            (_, Some(Target::Run(action))) => self.run(action, window, cx),
            (_, None) => {}
        }
    }

    fn command_bar_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bar) = &mut self.command_bar else { return };
        let count = bar.rows.len();
        match event.keystroke.key.as_str() {
            "escape" => self.close_command_bar(window, cx),
            "enter" => self.commit_command_bar(window, cx),
            "down" if count > 0 => bar.chosen = (bar.chosen + 1) % count,
            "up" if count > 0 => bar.chosen = (bar.chosen + count - 1) % count,
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub fn render_command_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let bar = self.command_bar.as_ref()?;
        let look = self.look;
        let rows = bar.rows.iter().enumerate().map(|(i, row)| {
            div()
                .id(i)
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(10.))
                .py(px(9.))
                .rounded(px(9.))
                .map(|line| if i == bar.chosen { line.bg(look.ink(0.09)) } else { line.hover(move |style| style.bg(look.ink(0.045))) })
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    if let Some(bar) = &mut this.command_bar {
                        bar.chosen = i;
                    }
                    this.commit_command_bar(window, cx);
                }))
                .child(
                    icon(match &row.target {
                        Target::Open(url) => InternalPage::parse(url).map_or("globe", internal_icon),
                        Target::Search(_) => "search",
                        Target::SwitchTo(_) => "switch",
                        Target::Run(_) => "command",
                    })
                    .text_color(look.ink(0.6)),
                )
                .child(div().flex_1().min_w_0().truncate().child(SharedString::from(row.title.clone())))
                .child(div().flex_none().max_w(px(220.)).truncate().text_size(px(12.)).text_color(look.ink(0.48)).child(SharedString::from(row.detail.clone())))
        });
        let card = div()
            .id("command-bar")
            .occlude()
            .w(px(640.))
            .max_w_full()
            .flex()
            .flex_col()
            .p(px(8.))
            .rounded(px(14.))
            .bg(look.panel())
            .border_1()
            .border_color(look.border())
            .shadow(shadow(12., 36., 0.3))
            .text_size(px(14.))
            .text_color(look.ink(0.9))
            .on_key_down(cx.listener(Self::command_bar_key))
            .child(div().h(px(44.)).px(px(10.)).flex().items_center().text_size(px(18.)).line_height(px(26.)).child(self.command_field.clone()))
            .children(rows);
        // Everything beside the card puts the bar away.
        let rest = div()
            .id("beside-command-bar")
            .occlude()
            .absolute()
            .inset_0()
            .flex()
            .justify_center()
            .items_start()
            .px(px(20.))
            .pt(px(140.))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.close_command_bar(window, cx);
                    cx.stop_propagation();
                }),
            )
            .child(card.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()));
        Some(deferred(rest).with_priority(1))
    }

    // Find in page

    pub fn open_find_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.find_field.read(cx).text().to_owned();
        self.find_field.update(cx, |field, cx| field.start(&text, t("Find in page"), window, cx));
        self.find_open = true;
        cx.focus_view(&self.find_field, window);
        self.find(cx);
    }

    /// Looks for what the find bar says.
    pub fn find(&mut self, cx: &mut Context<Self>) {
        let text = self.find_field.read(cx).text();
        self.matches = None;
        if let Some(page) = self.selected_page() {
            if text.is_empty() {
                page.end_find();
            } else {
                page.find(text, true, false);
            }
        }
        cx.notify();
    }

    pub fn find_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let text = self.find_field.read(cx).text();
        if let Some(page) = self.selected_page().filter(|_| self.find_open && !text.is_empty()) {
            page.find(text, forward, true);
        }
    }

    pub fn close_find_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.find_open) {
            return;
        }
        if let Some(page) = self.selected_page() {
            page.end_find();
        }
        self.focus_page(window, cx);
        cx.notify();
    }

    fn find_bar_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "escape" => self.close_find_bar(window, cx),
            "enter" => self.find_step(!event.keystroke.modifiers.shift, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    pub fn render_find_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if !self.find_open {
            return None;
        }
        let look = self.look;
        let matches = match self.matches {
            None => String::new(),
            Some(0) => t("No match").to_owned(),
            Some(1) => t("1 match").to_owned(),
            Some(count) => t_with("{} matches", &count.to_string()),
        };
        Some(
            div()
                .id("find-bar")
                .occlude()
                .absolute()
                .top_0()
                .right_0()
                .flex()
                .items_center()
                .gap(px(4.))
                .p(px(6.))
                .rounded_bl(px(10.))
                .bg(look.panel())
                .border_1()
                .border_color(look.border())
                .text_size(px(13.))
                .text_color(look.ink(0.9))
                .on_key_down(cx.listener(Self::find_bar_key))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(div().w(px(190.)).px(px(6.)).child(self.find_field.clone()))
                .child(div().w(px(76.)).text_size(px(12.)).text_color(look.ink(0.48)).child(matches))
                .child(self.icon_button("find-previous", "up", "Find Previous", cx, |this, _, cx| this.find_step(false, cx)))
                .child(self.icon_button("find-next", "down", "Find Next", cx, |this, _, cx| this.find_step(true, cx)))
                .child(self.icon_button("find-close", "close", "Close", cx, |this, window, cx| this.close_find_bar(window, cx))),
        )
    }

    // The toast

    pub fn render_toast(&self) -> Option<impl IntoElement> {
        let (text, _) = self.toast.as_ref()?;
        let look = self.look;
        let card = div()
            .max_w(px(480.))
            .px(px(16.))
            .py(px(10.))
            .rounded(px(12.))
            .bg(look.panel())
            .border_1()
            .border_color(look.border())
            .shadow(shadow(4., 14., 0.2))
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(look.ink(0.9))
            .truncate()
            .child(text.clone());
        Some(deferred(div().absolute().bottom(px(24.)).left_0().right_0().flex().justify_center().child(card)).with_priority(1))
    }
}
