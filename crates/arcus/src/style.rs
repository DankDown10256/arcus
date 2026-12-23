//! The colours, all taken from the space's theme: ink over its gradient, in the Mac app's strengths.

use arcus_core::theme::{Paint, Rgb};
use gpui::{Background, BoxShadow, Context, Hsla, Render, Rgba, SharedString, Window, black, div, linear_color_stop, linear_gradient, prelude::*, px, rgb, white};

#[derive(Clone, Copy)]
pub struct Look {
    dark: bool,
    start: Hsla,
    end: Hsla,
}

fn color(color: Rgb) -> Hsla {
    Rgba { r: color.r as f32, g: color.g as f32, b: color.b as f32, a: 1.0 }.into()
}

impl Look {
    pub fn new(paint: Paint) -> Self {
        Look { dark: paint.dark, start: color(paint.start), end: color(paint.end) }
    }

    pub fn window(self) -> Background {
        linear_gradient(135., linear_color_stop(self.start, 0.), linear_color_stop(self.end, 1.))
    }

    pub fn ink(self, strength: f32) -> Hsla {
        if self.dark { white().opacity(strength) } else { black().opacity(strength) }
    }

    /// The address, and a favorite.
    pub fn pill(self) -> Hsla {
        self.ink(if self.dark { 0.095 } else { 0.045 })
    }

    pub fn pill_hover(self) -> Hsla {
        self.ink(if self.dark { 0.145 } else { 0.09 })
    }

    pub fn hover(self) -> Hsla {
        self.ink(0.06)
    }

    pub fn selected(self) -> Hsla {
        white().opacity(if self.dark { 0.17 } else { 0.74 })
    }

    pub fn panel(self) -> Hsla {
        if self.dark { rgb(0x1C1C1C).into() } else { white() }
    }

    pub fn border(self) -> Hsla {
        self.ink(0.12)
    }

    /// What is written on solid ink.
    pub fn paper(self) -> Hsla {
        if self.dark { black() } else { white() }
    }

    /// A button for what can't be undone.
    pub fn danger(self) -> Hsla {
        rgb(0xB93A32).into()
    }
}

/// A plain shadow below, for what lies over something else.
pub fn shadow(down: f32, blur: f32, strength: f32) -> Vec<BoxShadow> {
    vec![BoxShadow::new(px(0.), px(down), black().opacity(strength)).blur_radius(px(blur))]
}

/// A small label by the pointer: a tooltip, or the row being dragged.
#[derive(Clone)]
pub struct Tag {
    pub text: SharedString,
    pub look: Look,
}

impl Render for Tag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(320.))
            .px(px(8.))
            .py(px(4.))
            .rounded(px(7.))
            .bg(self.look.panel())
            .border_1()
            .border_color(self.look.border())
            .text_size(px(12.))
            .text_color(self.look.ink(0.9))
            .truncate()
            .child(self.text.clone())
    }
}
