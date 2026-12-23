//! The page in front: draws the pixels Chromium made, and passes on the mouse, the keyboard and the clipboard.

use std::{ops::Range, sync::Arc};

use cef::MouseButtonType;
use gpui::{
    App, Bounds, ClipboardItem, Context, Corners, CursorStyle, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, Hitbox, HitboxBehavior, KeyDownEvent, KeyUpEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, NavigationDirection, Pixels, Point, RenderImage,
    ScrollWheelEvent, Subscription, UTF16Selection, Window, canvas, div, point, prelude::*, px,
    size,
};

use crate::{
    chromium::{Frames, PREVIEW, Page},
    keys,
};

/// How far one line of a mouse wheel goes. A notch is three.
const WHEEL_LINE: f32 = 40.;

pub struct PageView {
    pub focus: FocusHandle,
    page: Option<Page>,
    frames: Frames,
    pub cursor: CursorStyle,
    /// The card's corners. A page on the whole screen has none.
    pub corner: Pixels,
    /// The page has the whole screen, so Escape is for leaving it.
    pub fullscreen: bool,
    bounds: Bounds<Pixels>,
    /// The mouse was last seen on the page.
    inside: bool,
    /// The button that went down on the page. Until it is up the page hears of the mouse everywhere.
    pressed: Option<MouseButton>,
    last_click: Point<Pixels>,
    /// Less than a pixel of scrolling, kept for the next event.
    unscrolled: (f32, f32),
    composing: String,
    _focus_changes: [Subscription; 2],
}

fn same(a: &Arc<RenderImage>, b: Option<&Arc<RenderImage>>) -> bool {
    b.is_some_and(|b| Arc::ptr_eq(a, b))
}

fn button_type(button: MouseButton) -> Option<(MouseButtonType, u32)> {
    match button {
        MouseButton::Left => Some((MouseButtonType::LEFT, 1 << 4)),
        MouseButton::Middle => Some((MouseButtonType::MIDDLE, 1 << 5)),
        MouseButton::Right => Some((MouseButtonType::RIGHT, 1 << 6)),
        MouseButton::Navigate(_) => None,
    }
}

impl PageView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        let focus_changes = [
            cx.on_focus(&focus, window, |this, _, _| this.set_focused(true)),
            cx.on_blur(&focus, window, |this, _, _| this.set_focused(false)),
        ];
        PageView {
            focus,
            page: None,
            frames: Frames::default(),
            cursor: CursorStyle::Arrow,
            corner: px(0.),
            fullscreen: false,
            bounds: Bounds::default(),
            inside: false,
            pressed: None,
            last_click: Point::default(),
            unscrolled: (0., 0.),
            composing: String::new(),
            _focus_changes: focus_changes,
        }
    }

    fn set_focused(&self, focused: bool) {
        if let Some(page) = &self.page {
            page.set_focused(focused);
        }
    }

    /// Puts another page in front. False when it already was.
    pub fn show(
        &mut self,
        page: Option<Page>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.page.as_ref().map(Page::id) == page.as_ref().map(Page::id) {
            return false;
        }
        if let Some(before) = self.page.take() {
            if self.fullscreen {
                before.exit_fullscreen();
            }
            before.set_focused(false);
            before.set_hidden(true);
        }
        (self.cursor, self.inside, self.pressed, self.fullscreen) =
            (CursorStyle::Arrow, false, None, false);
        self.composing.clear();
        let frames = page.as_ref().map(Page::frames).unwrap_or_default();
        self.replace_frames(frames, window);
        self.page = page;
        if let Some(page) = &self.page {
            self.fit(page, window);
            page.set_hidden(false);
            page.set_focused(self.focus.is_focused(window));
        }
        cx.notify();
        true
    }

    /// Takes the page's new pixels. Only when the window draws, so that Chromium knows when nobody sees them.
    fn take_frames(&mut self, window: &mut Window) {
        if let Some(page) = &self.page {
            let frames = page.frames();
            self.replace_frames(frames, window);
        }
    }

    /// Every frame is a texture of its own, and one that isn't shown any more has to be given back.
    fn replace_frames(&mut self, frames: Frames, window: &mut Window) {
        let before = std::mem::replace(&mut self.frames, frames);
        let popup = self.frames.popup.as_ref().map(|(image, _)| image);
        let gone = [
            before
                .view
                .filter(|image| !same(image, self.frames.view.as_ref())),
            before
                .popup
                .map(|(image, _)| image)
                .filter(|image| !same(image, popup)),
        ];
        for image in gone.into_iter().flatten() {
            if let Err(error) = window.drop_image(image) {
                eprintln!("can't free a frame: {error}");
            }
        }
    }

    fn fit(&self, page: &Page, window: &Window) {
        // Nothing was laid out yet: the page keeps its first size until it is.
        if self.bounds.size.width > px(0.) && self.bounds.size.height > px(0.) {
            page.resize(
                self.bounds.size.width.as_f32(),
                self.bounds.size.height.as_f32(),
                window.scale_factor(),
            );
        }
    }

    pub fn position_in_window(&self, x: f32, y: f32) -> Point<Pixels> {
        self.bounds.origin + point(px(x), px(y))
    }

    fn position_in_page(&self, position: Point<Pixels>) -> (f32, f32) {
        let at = position - self.bounds.origin;
        (at.x.as_f32(), at.y.as_f32())
    }

    // The mouse

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.last_click = event.position;
        let Some(page) = &self.page else { return };
        match (event.button, button_type(event.button)) {
            (MouseButton::Navigate(NavigationDirection::Back), _) => page.go_back(),
            (MouseButton::Navigate(NavigationDirection::Forward), _) => page.go_forward(),
            (button, Some((kind, held))) => {
                self.pressed = Some(button);
                page.mouse_button(
                    self.position_in_page(event.position),
                    keys::flags(&event.modifiers) | held,
                    kind,
                    false,
                    event.click_count,
                );
            }
            _ => {}
        }
    }

    fn mouse_up(&mut self, event: &MouseUpEvent) {
        if self.pressed != Some(event.button) {
            return;
        }
        self.pressed = None;
        if let (Some(page), Some((kind, _))) = (&self.page, button_type(event.button)) {
            page.mouse_button(
                self.position_in_page(event.position),
                keys::flags(&event.modifiers),
                kind,
                true,
                event.click_count,
            );
        }
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, hovered: bool) {
        let Some(page) = &self.page else { return };
        let held = self
            .pressed
            .and_then(button_type)
            .map_or(0, |(_, held)| held);
        let heard = hovered || self.pressed.is_some();
        if heard || self.inside {
            page.mouse_move(
                self.position_in_page(event.position),
                keys::flags(&event.modifiers) | held,
                !heard,
            );
        }
        self.inside = heard;
    }

    fn scroll(&mut self, event: &ScrollWheelEvent) {
        let Some(page) = &self.page else { return };
        let delta = event.delta.pixel_delta(px(WHEEL_LINE));
        let (dx, dy) = (
            self.unscrolled.0 + delta.x.as_f32(),
            self.unscrolled.1 + delta.y.as_f32(),
        );
        self.unscrolled = (dx.fract(), dy.fract());
        let (dx, dy) = (dx as i32, dy as i32);
        if (dx, dy) != (0, 0) {
            page.scroll(
                self.position_in_page(event.position),
                keys::flags(&event.modifiers),
                dx,
                dy,
                event.delta.precise(),
            );
        }
    }

    // The keyboard

    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.page.clone() else {
            return;
        };
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        // Windows says what a key typed apart from the key, in `replace_text_in_range`. Dead keys and AltGr, which
        // counts as Ctrl+Alt there, only work that way, and only when the key isn't stopped here.
        if cfg!(target_os = "windows") && (event.prefer_character_input || keys::types(keystroke)) {
            page.press_key(keystroke, event.is_held);
            return;
        }
        // Handled here, or the same key would come back as typed text.
        cx.stop_propagation();
        if keystroke.key == "escape" && self.fullscreen {
            page.exit_fullscreen();
            return;
        }
        if modifiers.control && !modifiers.alt && !modifiers.platform {
            match keystroke.key.as_str() {
                "c" => return self.copy(cx),
                "x" => return self.cut(cx),
                "v" if self.paste_text(cx) => return,
                _ => {}
            }
        }
        page.press(keystroke, event.is_held);
    }

    fn key_up(&mut self, event: &KeyUpEvent, _: &mut Window, _: &mut Context<Self>) {
        if let Some(page) = &self.page {
            page.release(&event.keystroke);
        }
    }

    // The clipboard. A page with no window can't count on reaching the system's, Wayland's above all, so
    // plain text goes through GPUI. The page still gets its own copy and cut.

    pub fn copy(&self, cx: &mut Context<Self>) {
        if let Some(page) = &self.page {
            page.copy();
            keep(page.selection(), cx);
        }
    }

    pub fn cut(&self, cx: &mut Context<Self>) {
        if let Some(page) = &self.page {
            let selection = page.selection();
            page.cut();
            keep(selection, cx);
        }
    }

    /// False when the clipboard has no text: an image, say, which Chromium may know what to do with.
    pub fn paste_text(&self, cx: &mut Context<Self>) -> bool {
        let text = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .filter(|text| !text.is_empty());
        if let (Some(page), Some(text)) = (&self.page, &text) {
            page.insert_text(text);
        }
        text.is_some()
    }
}

fn keep(selection: String, cx: &mut App) {
    if !selection.is_empty() {
        cx.write_to_clipboard(ClipboardItem::new_string(selection));
    }
}

/// Input methods (accents by dead keys, Japanese, emoji pickers) write to the page through this. What the page
/// has already isn't known here, so an input method can't ask about it.
impl EntityInputHandler for PageView {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let end = self.composing.encode_utf16().count();
        Some(UTF16Selection {
            range: end..end,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        (!self.composing.is_empty()).then(|| 0..self.composing.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        if let Some(page) = self.page.as_ref().filter(|_| !self.composing.is_empty()) {
            page.finish_composing();
        }
        self.composing.clear();
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        if let Some(page) = &self.page {
            let mut letters = text.chars();
            let single = letters.next().filter(|_| letters.next().is_none());
            // The other half of a key press on Windows, see `key_down`.
            if let Some(typed) = single.filter(|_| cfg!(target_os = "windows") && self.composing.is_empty()) {
                page.type_char(typed);
            } else if !text.is_empty() {
                page.insert_text(text);
            } else if !self.composing.is_empty() {
                page.compose("");
            }
        }
        self.composing.clear();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        if let Some(page) = self.page.as_ref().filter(|_| self.composing != text) {
            page.compose(text);
        }
        self.composing = text.to_owned();
    }

    /// Where the input method puts its list. The last click is the best guess at the caret.
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(Bounds::new(self.last_click, size(px(1.), px(20.))))
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

impl Render for PageView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.take_frames(window);
        let (view, drawn) = (cx.entity(), cx.entity());
        div()
            .key_context("Page")
            .track_focus(&self.focus)
            .size_full()
            .on_key_down(cx.listener(Self::key_down))
            .on_key_up(cx.listener(Self::key_up))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        view.update(cx, |view, _| {
                            view.bounds = bounds;
                            if let Some(page) = &view.page {
                                view.fit(page, window);
                            }
                        });
                        window.insert_hitbox(bounds, HitboxBehavior::Normal)
                    },
                    move |bounds, hitbox, window, cx| paint(&drawn, bounds, &hitbox, window, cx),
                )
                .size_full(),
            )
    }
}

fn paint(
    view: &Entity<PageView>,
    bounds: Bounds<Pixels>,
    hitbox: &Hitbox,
    window: &mut Window,
    cx: &mut App,
) {
    let (focus, frames, cursor, corner) = {
        let view = view.read(cx);
        (
            view.focus.clone(),
            view.frames.clone(),
            view.cursor,
            view.corner,
        )
    };
    window.handle_input(&focus, ElementInputHandler::new(bounds, view.clone()), cx);

    // At its own size, not the card's: while the window is resized the last frame is cut or short, never stretched.
    let screen = window.scale_factor();
    let mut draw = |image: Arc<RenderImage>, origin: Point<Pixels>, corner: Pixels, scale: f32| {
        let pixels = image.size(0);
        let picture = Bounds::new(
            origin,
            size(
                px(i32::from(pixels.width) as f32 / scale),
                px(i32::from(pixels.height) as f32 / scale),
            ),
        );
        if let Err(error) =
            window.paint_image(bounds, picture, Corners::all(corner), image, 0, false)
        {
            eprintln!("can't draw the page: {error}");
        }
    };
    if let Some(image) = frames.view {
        // A page back from eco is blurry until it paints, a few hundredths of a second later.
        let scale = if frames.is_preview { screen / PREVIEW as f32 } else { screen };
        draw(image, bounds.origin, corner, scale);
    }
    if let Some((image, (x, y))) = frames.popup {
        draw(image, bounds.origin + point(px(x), px(y)), px(0.), screen);
    }
    window.set_cursor_style(cursor, hitbox);

    let (on, over) = (view.clone(), hitbox.clone());
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase.bubble() && over.is_hovered(window) {
            on.update(cx, |view, cx| view.mouse_down(event, window, cx));
            cx.stop_propagation();
        }
    });
    let on = view.clone();
    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
        if phase.bubble() {
            on.update(cx, |view, _| view.mouse_up(event));
        }
    });
    let (on, over) = (view.clone(), hitbox.clone());
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        if phase.bubble() {
            let hovered = over.is_hovered(window) && !cx.has_active_drag();
            on.update(cx, |view, _| view.mouse_move(event, hovered));
        }
    });
    let (on, over) = (view.clone(), hitbox.clone());
    window.on_mouse_event(move |event: &ScrollWheelEvent, phase, window, cx| {
        if phase.bubble() && over.should_handle_scroll(window) {
            on.update(cx, |view, _| view.scroll(event));
            cx.stop_propagation();
        }
    });
}
