//! What waits for an answer. A site's request for the camera and the like is a small card in the corner, which can be
//! left there. The rest is a card in the middle, in the space's colors: over its page when a site asks, so the other
//! tabs stay within reach, and over the window when Arcus does.

use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use arcus_core::{Id, language::t, permissions::Permission};
use gpui::{
    Animation, AnimationExt, AnyElement, App, ClickEvent, Context, Div, Entity, FocusHandle, Focusable, FontWeight, Image, KeyDownEvent, MouseButton, SharedString, Stateful,
    Window, black, deferred, div, ease_out_quint, img, prelude::*, px,
};

use crate::{
    assets::icon,
    browser::Browser,
    chromium::{Ask, AskKind, PageId},
    style::shadow,
    text_field::TextField,
};

pub const APPEAR_TIME: Duration = Duration::from_millis(180);
/// A page can ask for many things at once. The others wait for their turn.
const MOST_REQUESTS: usize = 3;

/// What was typed in each field, or None for a no.
pub type Reply = Option<Vec<String>>;
type Answer = Box<dyn FnOnce(&mut Browser, Reply, &mut Window, &mut Context<Browser>)>;

struct Field {
    label: &'static str,
    input: Entity<TextField>,
}

pub struct Question {
    id: usize,
    /// None when Arcus itself asks.
    page: Option<PageId>,
    kind: AskKind,
    /// The host whose icon goes with it.
    site: Option<String>,
    /// Goes with it in place of a site's icon.
    picture: Option<Arc<Image>>,
    title: SharedString,
    detail: SharedString,
    yes: SharedString,
    no: Option<SharedString>,
    fields: Vec<Field>,
    /// Yes can't be undone.
    destroys: bool,
    focus: FocusHandle,
    answer: Answer,
}

impl Question {
    /// One of Arcus's own, with a Cancel button.
    pub fn new(title: String, detail: String, yes: &'static str, answer: impl FnOnce(&mut Browser, bool, &mut Window, &mut Context<Browser>) + 'static, cx: &App) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        Question {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            page: None,
            kind: AskKind::Other,
            site: None,
            picture: None,
            title: title.into(),
            detail: detail.into(),
            yes: t(yes).into(),
            no: Some(t("Cancel").into()),
            fields: Vec::new(),
            destroys: false,
            focus: cx.focus_handle(),
            answer: Box::new(move |browser, reply, window, cx| answer(browser, reply.is_some(), window, cx)),
        }
    }

    pub fn destroys(self) -> Self {
        Question { destroys: true, ..self }
    }

    /// Another word than Cancel.
    pub fn or(self, no: &'static str) -> Self {
        Question { no: Some(t(no).into()), ..self }
    }

    /// In the corner, and still there when the login goes on to another site.
    pub fn about_password(self) -> Self {
        Question { kind: AskKind::Password, ..self }
    }

    pub fn with_picture(self, picture: Option<Arc<Image>>) -> Self {
        Question { picture, ..self }
    }

    /// It goes away with the page.
    pub fn on_page(self, page: PageId, site: Option<String>) -> Self {
        Question { page: Some(page), site, ..self }
    }

    pub fn asked(page: PageId, ask: Ask, window: &mut Window, cx: &mut Context<Browser>) -> Self {
        let Ask { kind, site, title, detail, yes, no, fields, answer } = ask;
        let fields = fields
            .into_iter()
            .map(|field| {
                let input = cx.new(TextField::new);
                input.update(cx, |input, cx| {
                    input.secret = field.secret;
                    input.start(&field.text, "", window, cx);
                });
                Field { label: field.label, input }
            })
            .collect();
        Question {
            kind,
            no: no.map(SharedString::from),
            yes: yes.into(),
            fields,
            answer: Box::new(move |_, reply, _, _| answer(reply)),
            ..Question::new(title, detail, "OK", |_, _, _, _| (), cx).on_page(page, site)
        }
    }

    /// Writes the answer down for the settings. One that closes unanswered leaves no trace.
    pub fn noted(self, origin: String, profile: Option<Id>, permissions: Vec<Permission>) -> Self {
        let answer = self.answer;
        let noting: Answer = Box::new(move |browser, reply, window, cx| {
            for permission in permissions {
                browser.permissions.note(&origin, profile, permission, reply.is_some());
            }
            browser.save_soon(cx);
            answer(browser, reply, window, cx);
        });
        Question { answer: noting, ..self }
    }

    fn is_request(&self) -> bool {
        matches!(self.kind, AskKind::Permission(_) | AskKind::Password)
    }

    pub fn is_from(&self, page: PageId) -> bool {
        self.page == Some(page)
    }

    pub fn is(&self, kind: AskKind) -> bool {
        self.kind == kind
    }
}

impl Browser {
    /// The one in the middle, which has the keyboard. Those of other tabs wait until their tab is in front.
    pub fn front_question(&self) -> Option<&Question> {
        let page = self.selected_page().map(|page| page.id());
        let mut centered = self.questions.iter().filter(|question| !question.is_request());
        centered.clone().find(|question| question.page.is_none()).or_else(|| centered.find(|question| page.is_some() && question.page == page))
    }

    pub fn question_focus(&self, cx: &App) -> Option<FocusHandle> {
        let question = self.front_question()?;
        Some(question.fields.first().map_or_else(|| question.focus.clone(), |field| field.input.focus_handle(cx)))
    }

    pub fn ask(&mut self, question: Question, window: &mut Window, cx: &mut Context<Self>) {
        self.change_questions(|questions| questions.push(question), window, cx);
    }

    pub fn forget_questions(&mut self, over: impl Fn(&Question) -> bool, window: &mut Window, cx: &mut Context<Self>) {
        self.change_questions(|questions| questions.retain(|question| !over(question)), window, cx);
    }

    /// Moves the keyboard too, when another question is in front afterwards, or none.
    fn change_questions(&mut self, change: impl FnOnce(&mut Vec<Question>), window: &mut Window, cx: &mut Context<Self>) {
        let before = self.front_question().map(|question| question.id);
        change(&mut self.questions);
        if self.front_question().map(|question| question.id) != before && self.command_bar.is_none() {
            self.focus_page(window, cx);
        }
        cx.notify();
    }

    fn answer_question(&mut self, id: usize, yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.questions.iter().position(|question| question.id == id) else { return };
        let mut answered = None;
        self.change_questions(|questions| answered = Some(questions.remove(at)), window, cx);
        let Some(question) = answered else { return };
        let reply = yes.then(|| question.fields.iter().map(|field| field.input.read(cx).text().to_owned()).collect());
        (question.answer)(self, reply, window, cx);
    }

    fn question_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(question) = self.front_question() else { return };
        let inputs: Vec<_> = question.fields.iter().map(|field| field.input.clone()).collect();
        if inputs.iter().any(|input| input.read(cx).is_composing()) {
            return;
        }
        let id = question.id;
        match event.keystroke.key.as_str() {
            // Not a key still held from before the question came.
            "enter" if !event.is_held => self.answer_question(id, true, window, cx),
            "escape" if !event.is_held => self.answer_question(id, false, window, cx),
            "tab" if !inputs.is_empty() => {
                let at = inputs.iter().position(|input| input.focus_handle(cx).is_focused(window)).unwrap_or(0);
                let step = if event.keystroke.modifiers.shift { inputs.len() - 1 } else { 1 };
                let next = inputs[(at + step) % inputs.len()].focus_handle(cx);
                window.focus(&next, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    // Drawing

    /// What the page in front asks, over it, and the update there is.
    pub fn render_page_questions(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let page = self.selected_page().map(|page| page.id());
        let centered = self.front_question().filter(|question| question.page.is_some()).map(|question| self.render_centered(question, cx));
        let requests: Vec<_> = self
            .questions
            .iter()
            .filter(|question| question.is_request() && page.is_some() && question.page == page)
            .take(MOST_REQUESTS)
            .map(|question| self.render_request(question, cx))
            .collect();
        let requests: Vec<_> = requests.into_iter().chain(self.render_update(cx)).collect();
        let corner = (!requests.is_empty()).then(|| {
            div().absolute().bottom(px(16.)).right(px(16.)).max_w_full().flex().flex_col().gap(px(10.)).children(requests).into_any_element()
        });
        corner.into_iter().chain(centered).collect()
    }

    /// What Arcus asks, over the window.
    pub fn render_own_question(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let question = self.front_question().filter(|question| question.page.is_none())?;
        Some(deferred(self.render_centered(question, cx)).with_priority(1))
    }

    pub fn card(&self, id: impl Into<gpui::ElementId>, width: f32) -> Stateful<Div> {
        let look = self.look;
        div()
            .id(id)
            .occlude()
            .w(px(width))
            .max_w_full()
            .flex()
            .flex_col()
            .rounded(px(14.))
            .bg(look.window())
            .border_1()
            .border_color(look.border())
            .text_size(px(13.))
            .text_color(look.ink(0.9))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
    }

    fn question_title(&self, question: &Question, size: f32) -> Div {
        let faint = self.look.ink(0.6);
        let picture = question.site.as_ref().map(|site| match self.favicons.get(site) {
            Some(picture) => img(picture).size(px(18.)).flex_none().into_any_element(),
            None => icon("globe").size(px(18.)).text_color(faint).into_any_element(),
        });
        let picture = question.picture.clone().map(|picture| img(picture).size(px(24.)).flex_none().into_any_element()).or(picture);
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .children(picture)
            .child(div().flex_1().min_w_0().text_size(px(size)).font_weight(FontWeight::SEMIBOLD).child(question.title.clone()))
    }

    fn question_button(&self, question: &Question, yes: bool, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let id = question.id;
        let label = if yes { question.yes.clone() } else { question.no.clone()? };
        let button = self.card_button((if yes { "yes" } else { "no" }, id), label, yes, question.destroys);
        Some(button.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.answer_question(id, yes, window, cx))))
    }

    pub fn card_button(&self, id: impl Into<gpui::ElementId>, label: SharedString, yes: bool, destroys: bool) -> Stateful<Div> {
        let look = self.look;
        let button = div().id(id).px(px(14.)).py(px(7.)).flex().justify_center().rounded(px(8.)).font_weight(FontWeight::MEDIUM).child(label);
        match (yes, destroys) {
            (true, true) => button.bg(look.danger()).text_color(gpui::white()).hover(move |style| style.bg(look.danger().opacity(0.85))),
            (true, false) => button.bg(look.ink(0.86)).text_color(look.paper()).hover(move |style| style.bg(look.ink(0.72))),
            (false, _) => button.bg(look.pill()).hover(move |style| style.bg(look.pill_hover())),
        }
    }

    fn render_centered(&self, question: &Question, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let fields = question.fields.iter().map(|field| {
            div()
                .flex()
                .flex_col()
                .gap(px(5.))
                // A single field is what the title asks for already.
                .when(!field.label.is_empty(), |line| line.child(div().text_size(px(12.)).text_color(look.ink(0.6)).child(field.label)))
                .child(div().px(px(10.)).py(px(7.)).rounded(px(8.)).bg(look.pill()).border_1().border_color(look.border()).child(field.input.clone()))
        });
        let card = self
            .card("question", 400.)
            .p(px(20.))
            .gap(px(14.))
            .shadow(shadow(12., 36., 0.3))
            .track_focus(&question.focus)
            .on_key_down(cx.listener(Self::question_key))
            .child(self.question_title(question, 15.))
            .when(!question.detail.is_empty(), |card| {
                card.child(div().id("question-detail").max_h(px(240.)).overflow_y_scroll().line_height(px(19.)).text_color(look.ink(0.72)).child(question.detail.clone()))
            })
            .children(fields)
            .child(div().pt(px(4.)).flex().justify_end().gap(px(8.)).children(self.question_button(question, false, cx)).children(self.question_button(question, true, cx)))
            .with_animation(("question", question.id), Animation::new(APPEAR_TIME).with_easing(ease_out_quint()), |card, done| {
                card.opacity(done).mt(px(10. * (1. - done)))
            });
        div()
            .id("behind-question")
            .occlude()
            .absolute()
            .inset_0()
            .p(px(20.))
            .flex()
            .items_center()
            .justify_center()
            // The page's own corners are round.
            .when(question.page.is_some(), |behind| behind.rounded(self.page_view.read(cx).corner))
            .bg(black().opacity(0.28))
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                // The keyboard stays with the question.
                window.prevent_default();
                cx.stop_propagation();
            })
            .child(card)
            .into_any_element()
    }

    fn render_request(&self, question: &Question, cx: &mut Context<Self>) -> AnyElement {
        self.card(("request", question.id), 330.)
            .relative()
            .p(px(14.))
            .gap(px(12.))
            .shadow(shadow(6., 20., 0.26))
            .child(self.question_title(question, 13.))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .children(self.question_button(question, false, cx).map(|button| button.flex_1()))
                    .children(self.question_button(question, true, cx).map(|button| button.flex_1())),
            )
            .with_animation(("request-in", question.id), Animation::new(APPEAR_TIME).with_easing(ease_out_quint()), |card, done| {
                card.opacity(done).left(px(24. * (1. - done)))
            })
            .into_any_element()
    }
}
