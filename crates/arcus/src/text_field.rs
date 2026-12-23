//! One line of text to type in. GPUI has none of its own: this follows its `input` example, with words,
//! and scrolling for text longer than the field. Enter, Escape and the up and down arrows are its parent's.

use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    GlobalElementId, InspectorElementId, KeyBinding, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point,
    ShapedLine, SharedString, Style, TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window, actions, div, fill, point, prelude::*, px, relative, size,
};
use unicode_segmentation::UnicodeSegmentation;

actions!(
    text_field,
    [
        Backspace, BackspaceWord, Delete, Left, Right, WordLeft, WordRight, SelectLeft, SelectRight, SelectWordLeft, SelectWordRight, SelectAll, Home,
        End, SelectHome, SelectEnd, Paste, Cut, Copy
    ]
);

const CONTEXT: Option<&str> = Some("TextField");

pub fn bindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("backspace", Backspace, CONTEXT),
        KeyBinding::new("shift-backspace", Backspace, CONTEXT),
        KeyBinding::new("ctrl-backspace", BackspaceWord, CONTEXT),
        KeyBinding::new("delete", Delete, CONTEXT),
        KeyBinding::new("left", Left, CONTEXT),
        KeyBinding::new("right", Right, CONTEXT),
        KeyBinding::new("ctrl-left", WordLeft, CONTEXT),
        KeyBinding::new("ctrl-right", WordRight, CONTEXT),
        KeyBinding::new("shift-left", SelectLeft, CONTEXT),
        KeyBinding::new("shift-right", SelectRight, CONTEXT),
        KeyBinding::new("ctrl-shift-left", SelectWordLeft, CONTEXT),
        KeyBinding::new("ctrl-shift-right", SelectWordRight, CONTEXT),
        KeyBinding::new("home", Home, CONTEXT),
        KeyBinding::new("end", End, CONTEXT),
        KeyBinding::new("shift-home", SelectHome, CONTEXT),
        KeyBinding::new("shift-end", SelectEnd, CONTEXT),
        KeyBinding::new("ctrl-a", SelectAll, CONTEXT),
        KeyBinding::new("ctrl-c", Copy, CONTEXT),
        KeyBinding::new("ctrl-x", Cut, CONTEXT),
        KeyBinding::new("ctrl-v", Paste, CONTEXT),
    ]
}

/// The text is another one than before.
pub struct Changed;

pub struct TextField {
    focus: FocusHandle,
    text: String,
    placeholder: SharedString,
    selection: Range<usize>,
    /// The caret is at the selection's start.
    reversed: bool,
    /// What an input method is still working on.
    marked: Option<Range<usize>>,
    line: Option<ShapedLine>,
    bounds: Option<Bounds<Pixels>>,
    scrolled: Pixels,
    selecting: bool,
    /// The last change added text at the end, so an end can be proposed for it.
    adding: bool,
    /// A password: shown as dots, and it can't be copied.
    pub secret: bool,
}

const DOT: &str = "•";

impl EventEmitter<Changed> for TextField {}

impl Focusable for TextField {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TextField {
    pub fn new(cx: &mut Context<Self>) -> Self {
        TextField {
            focus: cx.focus_handle(),
            text: String::new(),
            placeholder: SharedString::default(),
            selection: 0..0,
            reversed: false,
            marked: None,
            line: None,
            bounds: None,
            scrolled: px(0.),
            selecting: false,
            adding: false,
            secret: false,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The text as drawn.
    fn shown(&self) -> String {
        if self.secret { DOT.repeat(self.text.chars().count()) } else { self.text.clone() }
    }

    /// Where an offset in the text is in what is drawn.
    fn to_shown(&self, offset: usize) -> usize {
        if self.secret { self.text[..offset].chars().count() * DOT.len() } else { offset }
    }

    fn from_shown(&self, at: usize) -> usize {
        if self.secret { self.text.char_indices().nth(at / DOT.len()).map_or(self.text.len(), |(offset, _)| offset) } else { at.min(self.text.len()) }
    }

    /// Puts a text in, all selected. It doesn't count as a change: whoever sets it knows.
    pub fn start(&mut self, text: &str, placeholder: &'static str, window: &Window, cx: &mut Context<Self>) {
        self.text = text.replace(['\n', '\r'], " ");
        self.placeholder = placeholder.into();
        self.marked = None;
        self.adding = false;
        self.select_everything();
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    /// Whether the text was just added to at its end. Not after erasing, or what was erased would come back.
    pub fn is_adding(&self) -> bool {
        self.adding
    }

    /// Puts an end after the text, selected so that typing goes over it. Like `start`, it doesn't count as a change.
    pub fn propose(&mut self, end: &str, window: &Window, cx: &mut Context<Self>) {
        let typed = self.text.len();
        self.text.push_str(end);
        self.selection = typed..self.text.len();
        self.reversed = false;
        self.adding = false;
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    /// `start` for a field that is always there: nothing is selected, and the caret is at the end.
    pub fn fill(&mut self, text: &str, placeholder: &'static str, window: &Window, cx: &mut Context<Self>) {
        self.start(text, placeholder, window, cx);
        self.selection = self.text.len()..self.text.len();
        self.reversed = false;
    }

    /// An input method isn't done with the text yet.
    pub fn is_composing(&self) -> bool {
        self.marked.is_some()
    }

    /// The caret stays at the start, so a long address shows its host.
    fn select_everything(&mut self) {
        self.selection = 0..self.text.len();
        self.reversed = !self.text.is_empty();
        self.scrolled = px(0.);
    }

    fn caret(&self) -> usize {
        if self.reversed { self.selection.start } else { self.selection.end }
    }

    fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        self.selection = offset..offset;
        self.reversed = false;
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        if self.reversed {
            self.selection.start = offset;
        } else {
            self.selection.end = offset;
        }
        if self.selection.end < self.selection.start {
            self.reversed = !self.reversed;
            self.selection = self.selection.end..self.selection.start;
        }
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn before(&self, offset: usize) -> usize {
        self.text[..offset].grapheme_indices(true).next_back().map_or(0, |(at, _)| at)
    }

    fn after(&self, offset: usize) -> usize {
        self.text[offset..].graphemes(true).next().map_or(offset, |letter| offset + letter.len())
    }

    fn word_before(&self, offset: usize) -> usize {
        self.text[..offset].unicode_word_indices().next_back().map_or(0, |(at, _)| at)
    }

    fn word_after(&self, offset: usize) -> usize {
        self.text[offset..].unicode_word_indices().next().map_or(self.text.len(), |(at, word)| offset + at + word.len())
    }

    fn erase_to(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.selection.is_empty() {
            self.select_to(offset, window, cx);
        }
        if !self.selection.is_empty() {
            self.replace_text_in_range(None, "", window, cx);
        }
    }

    fn copy_selection(&self, cx: &mut Context<Self>) {
        if !self.selection.is_empty() && !self.secret {
            cx.write_to_clipboard(ClipboardItem::new_string(self.text[self.selection.clone()].to_owned()));
        }
    }

    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        let to = if self.selection.is_empty() { self.before(self.caret()) } else { self.selection.start };
        self.move_to(to, window, cx);
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        let to = if self.selection.is_empty() { self.after(self.caret()) } else { self.selection.end };
        self.move_to(to, window, cx);
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        if event.click_count > 1 {
            self.select_everything();
            cx.notify();
            return;
        }
        self.selecting = true;
        let at = self.index_at(event.position);
        if event.modifiers.shift {
            self.select_to(at, window, cx);
        } else {
            self.move_to(at, window, cx);
        }
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.selecting && event.dragging() {
            self.select_to(self.index_at(event.position), window, cx);
        }
    }

    fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }

    fn index_at(&self, position: Point<Pixels>) -> usize {
        match (&self.bounds, &self.line) {
            // The line is the placeholder's while there is no text.
            (Some(bounds), Some(line)) if !self.text.is_empty() => self.from_shown(line.closest_index_for_x(position.x - bounds.left() + self.scrolled)),
            _ => 0,
        }
    }

    fn utf8_offset(&self, offset: usize) -> usize {
        let mut units = 0;
        for (at, c) in self.text.char_indices() {
            if units >= offset {
                return at;
            }
            units += c.len_utf16();
        }
        self.text.len()
    }

    fn to_utf16(&self, offset: usize) -> usize {
        self.text[..offset].encode_utf16().count()
    }

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.utf8_offset(range.start)..self.utf8_offset(range.end)
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.to_utf16(range.start)..self.to_utf16(range.end)
    }

    /// Puts `new` in place of the range, the text being composed or the selection. Says where it starts.
    fn replace(&mut self, range: Option<Range<usize>>, new: &str) -> usize {
        let range = range.map(|range| self.range_from_utf16(&range)).or(self.marked.take()).unwrap_or(self.selection.clone());
        self.text.replace_range(range.clone(), new);
        self.reversed = false;
        range.start
    }
}

impl EntityInputHandler for TextField {
    fn text_for_range(&mut self, range: Range<usize>, actual: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let range = self.range_from_utf16(&range);
        actual.replace(self.range_to_utf16(&range));
        Some(self.text[range].to_owned())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.range_to_utf16(&self.selection), reversed: self.reversed })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn replace_text_in_range(&mut self, range: Option<Range<usize>>, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.replace(['\n', '\r'], " ");
        let end = self.replace(range, &text) + text.len();
        self.marked = None;
        self.selection = end..end;
        self.adding = !text.is_empty() && end == self.text.len();
        window.notify_text_input_changed(&self.focus);
        cx.emit(Changed);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(&mut self, range: Option<Range<usize>>, text: &str, selected: Option<Range<usize>>, window: &mut Window, cx: &mut Context<Self>) {
        let start = self.replace(range, text);
        let end = start + text.len();
        self.marked = (!text.is_empty()).then_some(start..end);
        // The input method isn't done with it.
        self.adding = false;
        self.selection = match selected {
            Some(selected) => {
                let from = self.to_utf16(start);
                let selected = self.range_from_utf16(&(from + selected.start..from + selected.end));
                selected.start.min(end)..selected.end.min(end)
            }
            None => end..end,
        };
        window.notify_text_input_changed(&self.focus);
        cx.emit(Changed);
        cx.notify();
    }

    fn bounds_for_range(&mut self, range: Range<usize>, bounds: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let range = self.range_from_utf16(&range);
        let line = self.line.as_ref()?;
        let left = bounds.left() - self.scrolled;
        let (start, end) = (self.to_shown(range.start), self.to_shown(range.end));
        Some(Bounds::from_corners(point(left + line.x_for_index(start), bounds.top()), point(left + line.x_for_index(end), bounds.bottom())))
    }

    fn character_index_for_point(&mut self, point: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.to_utf16(self.index_at(point)))
    }
}

impl Render for TextField {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .key_context("TextField")
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .w_full()
            .overflow_hidden()
            .on_action(cx.listener(|this, _: &Backspace, window, cx| this.erase_to(this.before(this.caret()), window, cx)))
            .on_action(cx.listener(|this, _: &BackspaceWord, window, cx| this.erase_to(this.word_before(this.caret()), window, cx)))
            .on_action(cx.listener(|this, _: &Delete, window, cx| this.erase_to(this.after(this.caret()), window, cx)))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(|this, _: &WordLeft, window, cx| this.move_to(this.word_before(this.caret()), window, cx)))
            .on_action(cx.listener(|this, _: &WordRight, window, cx| this.move_to(this.word_after(this.caret()), window, cx)))
            .on_action(cx.listener(|this, _: &SelectLeft, window, cx| this.select_to(this.before(this.caret()), window, cx)))
            .on_action(cx.listener(|this, _: &SelectRight, window, cx| this.select_to(this.after(this.caret()), window, cx)))
            .on_action(cx.listener(|this, _: &SelectWordLeft, window, cx| this.select_to(this.word_before(this.caret()), window, cx)))
            .on_action(cx.listener(|this, _: &SelectWordRight, window, cx| this.select_to(this.word_after(this.caret()), window, cx)))
            .on_action(cx.listener(|this, _: &Home, window, cx| this.move_to(0, window, cx)))
            .on_action(cx.listener(|this, _: &End, window, cx| this.move_to(this.text.len(), window, cx)))
            .on_action(cx.listener(|this, _: &SelectHome, window, cx| this.select_to(0, window, cx)))
            .on_action(cx.listener(|this, _: &SelectEnd, window, cx| this.select_to(this.text.len(), window, cx)))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| {
                this.select_everything();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Copy, _, cx| this.copy_selection(cx)))
            .on_action(cx.listener(|this, _: &Cut, window, cx| {
                this.copy_selection(cx);
                if !this.selection.is_empty() && !this.secret {
                    this.replace_text_in_range(None, "", window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Paste, window, cx| {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    this.replace_text_in_range(None, &text, window, cx);
                }
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .child(Line { field: cx.entity() })
    }
}

struct Line {
    field: Entity<TextField>,
}

struct Prepared {
    line: ShapedLine,
    selection: Option<PaintQuad>,
    caret: Option<PaintQuad>,
    scrolled: Pixels,
}

impl Element for Line {
    type RequestLayoutState = ();
    type PrepaintState = Prepared;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> Prepared {
        let field = self.field.read(cx);
        let style = window.text_style();
        let (text, color) = if field.text.is_empty() {
            (field.placeholder.clone(), style.color.opacity(0.45))
        } else {
            (SharedString::from(field.shown()), style.color)
        };
        let run = TextRun { len: text.len(), font: style.font(), color, background_color: None, underline: None, strikethrough: None };
        let marked = field.marked.as_ref().filter(|_| !field.text.is_empty());
        let runs: Vec<TextRun> = match marked.map(|marked| field.to_shown(marked.start)..field.to_shown(marked.end)) {
            Some(marked) => {
                let underline = Some(UnderlineStyle { color: Some(color), thickness: px(1.), wavy: false });
                [
                    TextRun { len: marked.start, ..run.clone() },
                    TextRun { len: marked.len(), underline, ..run.clone() },
                    TextRun { len: text.len() - marked.end, ..run },
                ]
                .into_iter()
                .filter(|run| run.len > 0)
                .collect()
            }
            None => vec![run],
        };
        let line = window.text_system().shape_line(text, style.font_size.to_pixels(window.rem_size()), &runs, None);

        // Only as far as it takes to see the caret.
        let caret_at = if field.text.is_empty() { px(0.) } else { line.x_for_index(field.to_shown(field.caret())) };
        let room = bounds.size.width - px(2.);
        let scrolled = field.scrolled.min(caret_at).max(caret_at - room).max(px(0.));

        let left = bounds.left() - scrolled;
        let selection = (!field.selection.is_empty()).then(|| {
            let from = point(left + line.x_for_index(field.to_shown(field.selection.start)), bounds.top());
            let to = point(left + line.x_for_index(field.to_shown(field.selection.end)), bounds.bottom());
            fill(Bounds::from_corners(from, to), style.color.opacity(0.18))
        });
        let caret = field.selection.is_empty().then(|| fill(Bounds::new(point(left + caret_at, bounds.top()), size(px(1.5), bounds.size.height)), style.color));
        Prepared { line, selection, caret, scrolled }
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), prepared: &mut Prepared, window: &mut Window, cx: &mut App) {
        let focus = self.field.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.field.clone()), cx);
        let focused = focus.is_focused(window);
        if let Some(selection) = prepared.selection.take().filter(|_| focused) {
            window.paint_quad(selection);
        }
        let origin = point(bounds.left() - prepared.scrolled, bounds.top());
        if let Err(error) = prepared.line.paint(origin, window.line_height(), TextAlign::Left, None, window, cx) {
            eprintln!("can't draw the text: {error}");
        }
        if let Some(caret) = prepared.caret.take().filter(|_| focused) {
            window.paint_quad(caret);
        }
        let (line, scrolled) = (prepared.line.clone(), prepared.scrolled);
        self.field.update(cx, |field, _| {
            field.line = Some(line);
            field.bounds = Some(bounds);
            field.scrolled = scrolled;
        });
    }
}
