//! `arcus::history`: the visited pages, by day, in a tab like the settings.

use std::ops::Range;

use arcus_core::{
    Timestamp,
    history::Row,
    internal::InternalPage,
    language::t,
    typed_url,
};
use gpui::{AnyElement, ClickEvent, Context, FontWeight, MouseButton, MouseDownEvent, SharedString, Window, div, img, prelude::*, px, uniform_list};

use crate::{assets::icon, browser::Browser};

const ROW_HEIGHT: f32 = 38.;
const WIDTH: f32 = 860.;
const MARGIN: f32 = 36.;

impl Browser {
    /// The page has just come in front: a new search, ready to type.
    pub fn start_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.history_field.update(cx, |field, cx| field.start("", t("Search your history"), window, cx));
        self.fill_history(cx);
        if self.command_bar.is_none() {
            cx.focus_view(&self.history_field, window);
        }
    }

    /// Looks up what the page shows. Kept, since going through the whole history on every frame would be slow.
    pub fn fill_history(&mut self, cx: &mut Context<Self>) {
        self.history_rows = if self.internal_page() == Some(InternalPage::History) {
            self.history.rows(self.history_field.read(cx).text(), Timestamp::now())
        } else {
            Vec::new()
        };
        cx.notify();
    }

    pub fn render_history(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let query = self.history_field.read(cx).text().to_owned();
        let header = div()
            .flex_none()
            .w_full()
            .max_w(px(WIDTH))
            .px(px(MARGIN))
            .pt(px(28.))
            .pb(px(10.))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(10.))
            .child(div().flex_1().text_size(px(22.)).font_weight(FontWeight::SEMIBOLD).child(t("History")))
            .child(self.field(&self.history_field, 240., cx))
            .when(!self.history.entries().is_empty(), |header| {
                header.child(self.text_button("clear-history", "Clear History…", cx, |this, window, cx| this.ask_clear_history(window, cx)))
            });
        let list = if self.history_rows.is_empty() {
            let text = if query.trim().is_empty() { "The pages you visit will be here" } else { "No page matches" };
            div().max_w(px(WIDTH)).px(px(MARGIN)).pt(px(16.)).text_color(look.ink(0.45)).child(t(text)).into_any_element()
        } else {
            // Every search has its own place to scroll to.
            let id = SharedString::from(format!("history-{query}"));
            let rows = cx.processor(|this: &mut Self, range: Range<usize>, _, cx| range.filter_map(|at| this.render_history_row(at, cx)).collect::<Vec<_>>());
            uniform_list(id, self.history_rows.len(), rows).flex_1().min_h_0().w_full().into_any_element()
        };
        div()
            .id("history")
            .occlude()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .bg(look.panel())
            .text_size(px(14.))
            .text_color(look.ink(0.9))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.focus_page(window, cx);
                    cx.stop_propagation();
                }),
            )
            .child(header)
            .child(list)
            .into_any_element()
    }

    /// Days and pages have the same height, which is what lets a long list draw only what is in view.
    fn render_history_row(&self, at: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let look = self.look;
        let place = div().w_full().max_w(px(WIDTH)).h(px(ROW_HEIGHT)).px(px(MARGIN - 10.));
        let (url, title, host, time) = match self.history_rows.get(at)? {
            Row::Day(day) => {
                let day = div().px(px(10.)).pb(px(6.)).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(look.ink(0.5)).child(SharedString::from(day.clone()));
                return Some(place.flex().items_end().child(day).into_any_element());
            }
            Row::Page { url, title, host, time } => (url.clone(), title.clone(), host.clone(), time.clone()),
        };
        let picture = match typed_url::host(&url).and_then(|host| self.favicons.get(&host)) {
            Some(picture) => img(picture).size(px(16.)).flex_none().into_any_element(),
            None => icon("globe").text_color(look.ink(0.5)).into_any_element(),
        };
        let group = SharedString::from(format!("history-row-{at}"));
        let gone = url.clone();
        let remove = self
            .icon_button(("history-remove", at), "close", "Remove from History", cx, move |this, _, cx| {
                this.history.remove(&gone);
                this.save_soon(cx);
                this.fill_history(cx);
            })
            .size(px(24.))
            .invisible()
            .group_hover(group.clone(), |style| style.visible());
        let behind = url.clone();
        let row = div()
            .id(group.clone())
            .group(group)
            .size_full()
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(12.))
            .rounded(px(9.))
            .hover(move |style| style.bg(look.ink(0.045)))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.open_url(&url, window, cx)))
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    if let Some(here) = this.store.selected() {
                        this.open_from(here, &behind, true, window, cx);
                    }
                }),
            )
            .child(div().flex_none().w(px(40.)).text_size(px(12.)).text_color(look.ink(0.45)).child(SharedString::from(time)))
            .child(picture)
            .child(div().flex_1().min_w_0().truncate().child(SharedString::from(title)))
            .child(div().flex_none().max_w(px(200.)).truncate().text_size(px(12.)).text_color(look.ink(0.45)).child(SharedString::from(host)))
            .child(remove);
        Some(place.child(row).into_any_element())
    }
}
