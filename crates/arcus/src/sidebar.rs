//! The sidebar, drawn from the store: address, favorites, pinned tabs and folders, Today, and the spaces.

use std::time::Duration;

use arcus_core::{
    Id,
    actions::Action,
    favorites,
    internal::InternalPage,
    language::t,
    model::{SidebarItem, Space},
    session::SidebarMode,
    store::Section,
    typed_url,
};
use gpui::{
    Animation, AnimationExt, AnyElement, ClickEvent, Context, Decorations, Div, Entity, FontWeight, MouseButton, MouseDownEvent, SharedString, Subscription, Transformation, WeakEntity, Window,
    WindowButton, WindowControlArea, div, img, percentage, prelude::*, px,
};

use crate::{
    assets::icon,
    browser::Browser,
    style::{Look, Tag},
};

const INDENT: f32 = 16.;
const MARGIN: f32 = 8.;

/// A row on its way to another place.
#[derive(Clone)]
pub struct DraggedItem(Id);

/// Makes an element move the window, as a title bar does.
pub fn moves_window(element: Div) -> Div {
    if cfg!(target_os = "windows") {
        // Windows does the rest, double click and right click included.
        return element.window_control_area(WindowControlArea::Drag);
    }
    element.on_mouse_down(MouseButton::Left, |event: &MouseDownEvent, window, _| {
        if event.click_count == 2 {
            window.zoom_window();
        } else {
            window.start_window_move();
        }
    })
}

/// The sidebar as a view of its own, so that GPUI can keep it from one frame to the next.
pub struct SidebarView {
    browser: WeakEntity<Browser>,
    _changes: Subscription,
}

impl SidebarView {
    pub fn new(browser: &Entity<Browser>, cx: &mut Context<Self>) -> Self {
        SidebarView { browser: browser.downgrade(), _changes: cx.observe(browser, |_, _, cx| cx.notify()) }
    }
}

impl Render for SidebarView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The window only closes after its last frame, so there is a browser to draw.
        self.browser.update(cx, |browser, cx| browser.render_sidebar(window, cx).into_any_element()).unwrap_or_else(|_| div().into_any_element())
    }
}

impl Browser {
    pub fn icon_button(
        &self,
        id: impl Into<gpui::ElementId>,
        name: &'static str,
        tooltip: &'static str,
        cx: &mut Context<Self>,
        run: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        self.button_face(id, name, tooltip)
            // A press on a button isn't one on what lies under it.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| run(this, window, cx)))
    }

    fn button_face(&self, id: impl Into<gpui::ElementId>, name: &'static str, tooltip: &'static str) -> gpui::Stateful<gpui::Div> {
        let (look, tooltip) = (self.look, t(tooltip));
        div()
            .id(id)
            .flex_none()
            .size(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(7.))
            .hover(move |style| style.bg(look.ink(0.08)))
            .tooltip(move |_, cx| cx.new(|_| Tag { text: tooltip.into(), look }).into())
            .child(icon(name).text_color(look.ink(0.6)))
    }

    fn action_button(&self, name: &'static str, tooltip: &'static str, action: Action, enabled: bool, cx: &mut Context<Self>) -> impl IntoElement {
        self.icon_button(name, name, tooltip, cx, move |this, window, cx| this.run(action, window, cx))
            .when(!enabled, |button| button.opacity(0.4))
            // Windows would take a press here for one on the title bar around it.
            .when(cfg!(target_os = "windows"), |button| button.occlude())
    }

    pub fn render_sidebar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex_none()
            .w(px(self.store.session().sidebar_width as f32))
            .h_full()
            .flex()
            .flex_col()
            .gap(px(2.))
            .px(px(MARGIN))
            .pt(px(8.))
            .pb(px(8.))
            .text_size(px(14.))
            .text_color(self.look.ink(0.88))
            .child(self.render_top(window, cx))
            .child(self.render_address(cx))
            .children(self.render_favorites(cx))
            .child(self.render_list(cx))
            .child(self.render_spaces(cx))
    }

    /// The desktop decides which side its window buttons are on.
    fn render_top(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Windows keeps the frame but leaves the title bar to Arcus, buttons included.
        let ours = cfg!(target_os = "windows") || matches!(window.window_decorations(), Decorations::Client { .. });
        let layout = cx.button_layout().filter(|_| ours);
        let (left, right) = match layout {
            Some(layout) => (layout.left, layout.right),
            None if ours => ([None; 3], [Some(WindowButton::Minimize), Some(WindowButton::Maximize), Some(WindowButton::Close)]),
            None => ([None; 3], [None; 3]),
        };
        let left: Vec<_> = left.into_iter().flatten().map(|button| self.window_button(button, window, cx)).collect();
        let right: Vec<_> = right.into_iter().flatten().map(|button| self.window_button(button, window, cx)).collect();
        let loaded = self.selected_loaded();
        let toggle = if self.store.session().sidebar() == SidebarMode::Shown { "Hide Sidebar" } else { "Keep Sidebar Open" };
        moves_window(div())
            .flex()
            .items_center()
            .gap(px(2.))
            .on_mouse_down(MouseButton::Right, |event: &MouseDownEvent, window, _| window.show_window_menu(event.position))
            .children(left)
            .child(self.action_button("sidebar", toggle, Action::ToggleSidebar, true, cx))
            .child(div().flex_1())
            .child(self.action_button("back", "Go Back", Action::GoBack, loaded.is_some_and(|loaded| loaded.back), cx))
            .child(self.action_button("forward", "Go Forward", Action::GoForward, loaded.is_some_and(|loaded| loaded.forward), cx))
            .children(self.render_extensions_button(cx))
            .child(self.action_button("reload", "Refresh the Page", Action::Reload, loaded.is_some(), cx))
            .children(right)
    }

    fn window_button(&self, button: WindowButton, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        if cfg!(target_os = "windows") {
            // Windows presses these itself once it knows where they are. That is also how it offers its layouts
            // over Maximize.
            let (id, name, tooltip, area) = match button {
                WindowButton::Minimize => ("window-minimize", "minimize", "Minimize", WindowControlArea::Min),
                WindowButton::Maximize => ("window-maximize", "maximize", "Maximize", WindowControlArea::Max),
                WindowButton::Close => ("window-close", "close", "Close", WindowControlArea::Close),
            };
            return self.button_face(id, name, tooltip).occlude().window_control_area(area).into_any_element();
        }
        let can = window.window_controls();
        match button {
            WindowButton::Minimize if can.minimize => {
                self.icon_button("window-minimize", "minimize", "Minimize", cx, |_, window, _| window.minimize_window()).into_any_element()
            }
            WindowButton::Maximize if can.maximize => self.icon_button("window-maximize", "maximize", "Maximize", cx, |_, window, _| window.zoom_window()).into_any_element(),
            WindowButton::Close => self.icon_button("window-close", "close", "Close", cx, |this, window, cx| this.run(Action::Quit, window, cx)).into_any_element(),
            _ => gpui::Empty.into_any_element(),
        }
    }

    fn render_address(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = self.look;
        let url = self.store.selected().and_then(|id| self.store.item(id)).and_then(SidebarItem::tab).map(|tab| tab.url.as_str());
        let internal = url.and_then(InternalPage::parse).map(InternalPage::address);
        let shown = internal.or(url.and_then(typed_url::display_host)).or(url.filter(|url| *url != "about:blank").map(str::to_owned));
        div()
            .id("address")
            .flex_none()
            .h(px(36.))
            .mt(px(4.))
            .mb(px(8.))
            .px(px(12.))
            .flex()
            .items_center()
            .rounded(px(10.))
            .bg(look.pill())
            .hover(move |style| style.bg(look.pill_hover()))
            .text_color(look.ink(0.75))
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.run(Action::OpenCommandBar, window, cx)))
            .child(div().min_w_0().truncate().child(SharedString::from(shown.unwrap_or_else(|| t("Search or Enter URL…").to_owned()))))
    }

    fn render_favorites(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let look = self.look;
        let tabs = self.store.tabs_under(self.store.focused_space().favorites_container_id);
        if tabs.is_empty() {
            return None;
        }
        let columns = favorites::columns(tabs.len(), self.store.session().sidebar_width - 2 * MARGIN as i32);
        let tiles: Vec<_> = tabs
            .into_iter()
            .filter_map(|id| self.store.item(id))
            .map(|item| {
                let tile = div()
                    .id(SharedString::from(format!("favorite-{}", item.id)))
                    .h(px(favorites::TILE_HEIGHT as f32))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(12.))
                    .map(|tile| if self.store.selected() == Some(item.id) { tile.bg(look.selected()) } else { tile.bg(look.pill()).hover(move |style| style.bg(look.pill_hover())) })
                    .when(self.is_asleep(item.id), |tile| tile.opacity(0.6))
                    .relative()
                    .child(self.tab_icon(item, 20.))
                    .children(self.sound_button(item, cx).map(|button| button.absolute().top(px(1.)).right(px(1.)).size(px(18.))));
                self.interactive(tile, item, cx)
            })
            .collect();
        Some(div().flex_none().grid().grid_cols(columns.max(1) as u16).gap(px(favorites::GAP as f32)).mb(px(6.)).children(tiles))
    }

    fn render_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = self.look;
        let space = self.store.focused_space();
        let title = div()
            .id("pinned-title")
            .flex_none()
            .px(px(8.))
            .pt(px(8.))
            .pb(px(4.))
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(look.ink(0.46))
            .truncate()
            .child(SharedString::from(space.title.clone()));
        let title = takes_drops(title, space.pinned_container_id, look, cx);
        let pinned: Vec<_> = self.store.rows(space.pinned_container_id).into_iter().filter_map(|row| self.render_row(row.id, row.depth, cx)).collect();

        let today = self.store.rows(space.today_container_id);
        let clear = (!today.is_empty()).then(|| {
            div()
                .id("clear")
                .px(px(6.))
                .rounded(px(5.))
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(look.ink(0.38))
                .hover(move |style| style.text_color(look.ink(0.7)))
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.run(Action::ClearToday, window, cx)))
                .tooltip(move |_, cx| cx.new(|_| Tag { text: t("Archive the tabs you aren't using").into(), look }).into())
                .child(t("Clear"))
        });
        let line = div()
            .id("today-line")
            .flex_none()
            .h(px(28.))
            .pl(px(8.))
            .pr(px(4.))
            .flex()
            .items_center()
            .gap(px(6.))
            .child(div().flex_1().h(px(1.)).bg(look.ink(0.12)))
            .children(clear);
        let line = takes_drops(line, space.today_container_id, look, cx);

        let new_tab = div()
            .id("new-tab")
            .flex_none()
            .h(px(36.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(10.))
            .text_color(look.ink(0.5))
            .hover(move |style| style.bg(look.hover()))
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.run(Action::NewTab, window, cx)))
            .child(icon("plus").text_color(look.ink(0.5)))
            .child(t("New Tab"));
        let today: Vec<_> = today.into_iter().filter_map(|row| self.render_row(row.id, row.depth, cx)).collect();

        div().id("tabs").flex_1().min_h_0().overflow_y_scroll().flex().flex_col().gap(px(2.)).child(title).children(pinned).child(line).child(new_tab).children(today)
    }

    fn render_row(&self, id: Id, depth: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let item = self.store.item(id)?;
        let look = self.look;
        let group = SharedString::from(format!("row-{id}"));
        let picture = if item.is_folder() {
            icon(if self.store.is_expanded(id) { "folder-open" } else { "folder" }).text_color(look.ink(0.6)).into_any_element()
        } else {
            self.tab_icon(item, 16.)
        };
        let loaded = self.is_loaded(id);
        // Closing a pinned tab that isn't loaded would do nothing.
        let closes = !item.is_folder() && (loaded || self.store.section(id) == Some(Section::Today));
        let close = closes.then(|| {
            self.icon_button(SharedString::from(format!("close-{id}")), "close", "Close Tab", cx, move |this, window, cx| this.close_tab(id, window, cx))
                .size(px(22.))
                .invisible()
                .group_hover(group.clone(), |style| style.visible())
        });
        let row = div()
            .id(group.clone())
            .group(group)
            .flex_none()
            .h(px(36.))
            .ml(px(INDENT * depth as f32))
            .pl(px(10.))
            .pr(px(6.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(10.))
            .map(|row| if self.store.selected() == Some(id) { row.bg(look.selected()) } else { row.hover(move |style| style.bg(look.hover())) })
            .child(div().flex_none().when(!item.is_folder() && self.is_asleep(id), |picture| picture.opacity(0.6)).child(picture))
            .child(div().flex_1().min_w_0().truncate().child(SharedString::from(item.display_title())))
            .children(self.sound_button(item, cx))
            .children(close);
        Some(self.interactive(row, item, cx).into_any_element())
    }

    /// Click opens, middle click closes, right click has the menu, and a drag moves it.
    fn interactive(&self, element: gpui::Stateful<gpui::Div>, item: &SidebarItem, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let (id, look) = (item.id, self.look);
        let title = SharedString::from(item.display_title());
        let element = element
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.open_item(id, window, cx)))
            .on_mouse_down(MouseButton::Middle, cx.listener(move |this, _: &MouseDownEvent, window, cx| this.close_tab(id, window, cx)))
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, event: &MouseDownEvent, _, cx| this.show_row_menu(id, event.position, cx)))
            .on_drag(DraggedItem(id), move |_, _, _, cx| {
                let text = title.clone();
                cx.new(|_| Tag { text, look })
            });
        takes_drops(element, id, look, cx)
    }

    /// On a tab that plays sound or is muted. A click mutes it or gives the sound back, without opening it.
    fn sound_button(&self, item: &SidebarItem, cx: &mut Context<Self>) -> Option<gpui::Stateful<Div>> {
        let (id, muted) = (item.id, item.tab()?.muted);
        if !muted && !self.is_playing(id) {
            return None;
        }
        let (name, tooltip) = if muted { ("muted", "Unmute Tab") } else { ("sound", "Mute Tab") };
        let button = self.icon_button(SharedString::from(format!("sound-{id}")), name, tooltip, cx, move |this, window, cx| {
            this.run_on_tab(Action::MuteTab, id, window, cx);
        });
        Some(button.size(px(22.)))
    }

    fn tab_icon(&self, item: &SidebarItem, size: f32) -> AnyElement {
        let faint = self.look.ink(0.6);
        if self.is_loading(item.id) {
            return icon("loading")
                .size(px(size))
                .text_color(faint)
                .with_animation(SharedString::from(format!("loading-{}", item.id)), Animation::new(Duration::from_millis(900)).repeat(), |icon, turn| {
                    icon.with_transformation(Transformation::rotate(percentage(turn)))
                })
                .into_any_element();
        }
        if let Some(page) = item.tab().and_then(|tab| InternalPage::parse(&tab.url)) {
            return icon(internal_icon(page)).size(px(size)).text_color(faint).into_any_element();
        }
        let host = item.tab().and_then(|tab| typed_url::host(&tab.url));
        match host.and_then(|host| self.favicons.get(&host)) {
            Some(picture) => img(picture).size(px(size)).flex_none().into_any_element(),
            None => icon("globe").size(px(size)).text_color(faint).into_any_element(),
        }
    }

    fn render_spaces(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = self.look;
        let focused = self.store.focused_space().id;
        let spaces: Vec<_> = self
            .store
            .spaces()
            .iter()
            .map(|space| {
                let id = space.id;
                let title = SharedString::from(space.title.clone());
                div()
                    .id(SharedString::from(format!("space-{id}")))
                    .flex_none()
                    .size(px(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(7.))
                    .text_size(px(15.))
                    .hover(move |style| style.bg(look.ink(0.08)))
                    .when(id != focused, |space| space.opacity(0.45))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.focus_space(id, window, cx)))
                    .tooltip(move |_, cx| cx.new(|_| Tag { text: title.clone(), look }).into())
                    .child(space_face(space))
            })
            .collect();
        let add = self.icon_button("new-space", "plus", "New Space", cx, |this, window, cx| this.run(Action::NewSpace, window, cx));
        div()
            .id("spaces")
            .flex_none()
            .pt(px(6.))
            .flex()
            .items_end()
            .gap(px(4.))
            .child(self.render_downloads_button(cx))
            .child(self.render_settings_button(cx))
            .map(|line| {
                // A private window has one space, which can't be left.
                if self.is_private {
                    return line.child(div().flex_1().h(px(28.)).flex().items_center().justify_end().pr(px(6.)).child(icon("private").text_color(look.ink(0.6))));
                }
                line.child(div().flex_1().min_w_0().flex().flex_wrap().justify_center().gap(px(4.)).children(spaces)).child(add)
            })
    }
}

pub fn internal_icon(page: InternalPage) -> &'static str {
    match page {
        InternalPage::Settings(_) => "settings",
        InternalPage::History => "history",
    }
}

/// The space's icon. One with a system symbol of the Mac has no picture here: its first letter stands in.
pub fn space_face(space: &Space) -> SharedString {
    if space.emoji.is_empty() { space.title.chars().take(1).collect::<String>().into() } else { space.emoji.clone().into() }
}

/// Lets a dragged row land here. `target` is an item, or a whole list.
fn takes_drops<E: InteractiveElement>(element: E, target: Id, look: Look, cx: &mut Context<Browser>) -> E {
    element
        .drag_over::<DraggedItem>(move |style, _, _, _| style.bg(look.ink(0.14)))
        .on_drop(cx.listener(move |this, dragged: &DraggedItem, window, cx| this.drop_item(dragged.0, target, window, cx)))
}
