//! Android's views, with only what Arcus uses of them. Sizes are in dp.

use std::sync::atomic::{AtomicU32, Ordering};

use arcus_core::theme::{Paint, Rgb};
use jni::objects::{JObject, JValue};

use crate::java::{self, Object, call, get, keep, new, text};

const CONTEXT: &str = "(Landroid/content/Context;)V";
const PACKAGE: &str = "io/github/dankdown10256/arcus";

/// Both of these for a size: as large as the parent, and as large as what is inside.
pub const FILL: f32 = -1.;
pub const WRAP: f32 = -2.;

pub const LEFT: i32 = 3;
pub const TOP: i32 = 48;
pub const BOTTOM: i32 = 80;
pub const MIDDLE: i32 = 17;
pub const MIDDLE_Y: i32 = 16;

const GONE: i32 = 8;

static DENSITY: AtomicU32 = AtomicU32::new(0);

pub fn set_density(density: f32) {
    DENSITY.store(density.to_bits(), Ordering::Relaxed);
}

pub fn density() -> f32 {
    f32::from_bits(DENSITY.load(Ordering::Relaxed))
}

fn pixels(dp: f32) -> i32 {
    (dp * density()).round() as i32
}

/// A width or a height, which can also be `FILL` or `WRAP`.
fn length(dp: f32) -> i32 {
    if dp < 0. { dp as i32 } else { pixels(dp) }
}

/// A colour as Android writes it.
pub fn color(rgb: Rgb, alpha: f64) -> i32 {
    let byte = |value: f64| (value.clamp(0., 1.) * 255.).round() as u32;
    (byte(alpha) << 24 | byte(rgb.r) << 16 | byte(rgb.g) << 8 | byte(rgb.b)) as i32
}

/// The colours of the space in front.
#[derive(Clone, Debug, PartialEq)]
pub struct Look(pub Paint);

impl Look {
    fn ground(&self) -> Rgb {
        if self.0.dark { Rgb::WHITE } else { Rgb::BLACK }
    }

    /// Text and symbols, and thin enough, the ground of a row.
    pub fn ink(&self, alpha: f64) -> i32 {
        color(self.ground(), alpha)
    }

    /// What floats over a page: the space's colour, a little lighter.
    pub fn raised(&self) -> i32 {
        color(self.0.end.mix(Rgb::WHITE, if self.0.dark { 0.1 } else { 0.55 }), 1.)
    }
}

/// How a view sits in its parent.
#[derive(Clone, Copy)]
pub struct Place {
    pub width: f32,
    pub height: f32,
    /// Its share of what is left in a row or a column.
    pub weight: f32,
    pub gravity: i32,
    /// Left, top, right, bottom.
    pub margins: [f32; 4],
}

pub fn sized(width: f32, height: f32) -> Place {
    Place { width, height, weight: 0., gravity: -1, margins: [0.; 4] }
}

impl Place {
    pub fn weight(self, weight: f32) -> Self {
        Place { weight, ..self }
    }

    pub fn at(self, gravity: i32) -> Self {
        Place { gravity, ..self }
    }

    pub fn margins(self, left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Place { margins: [left, top, right, bottom], ..self }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// A row or a column.
    Line,
    Frame,
    Other,
}

#[derive(Clone)]
pub struct View {
    object: Object,
    kind: Kind,
}

/// Which way a `View::drag` goes: the numbers are Drag.java's.
pub const SIDEWAYS: i32 = 1;
pub const UP: i32 = 2;
pub const DOWN: i32 = 4;

impl View {
    pub fn wrap(object: &JObject) -> View {
        View { object: keep(object), kind: Kind::Frame }
    }

    fn make(context: &Object, class: &str, kind: Kind) -> View {
        View { object: keep(&new(class, CONTEXT, &[JValue::Object(context)])), kind }
    }

    pub fn frame(context: &Object) -> View {
        Self::make(context, "android/widget/FrameLayout", Kind::Frame)
    }

    pub fn row(context: &Object) -> View {
        let row = Self::make(context, "android/widget/LinearLayout", Kind::Line);
        row.gravity(MIDDLE_Y);
        row
    }

    pub fn column(context: &Object) -> View {
        let column = Self::make(context, "android/widget/LinearLayout", Kind::Line);
        call(&column.object, "setOrientation", "(I)V", &[JValue::Int(1)]);
        column
    }

    pub fn scroll(context: &Object) -> View {
        let scroll = Self::make(context, "android/widget/ScrollView", Kind::Frame);
        call(&scroll.object, "setVerticalScrollBarEnabled", "(Z)V", &[false.into()]);
        call(&scroll.object, "setFillViewport", "(Z)V", &[true.into()]);
        scroll
    }

    pub fn scroll_across(context: &Object) -> View {
        let scroll = Self::make(context, "android/widget/HorizontalScrollView", Kind::Frame);
        call(&scroll.object, "setHorizontalScrollBarEnabled", "(Z)V", &[false.into()]);
        scroll
    }

    pub fn scroll_to_top(&self) {
        call(&self.object, "scrollTo", "(II)V", &[JValue::Int(0), JValue::Int(0)]);
    }

    pub fn drag(context: &Object, what: i64, ways: i32) -> View {
        let class = format!("{PACKAGE}/Drag");
        let object = new(&class, "(Landroid/content/Context;JI)V", &[JValue::Object(context), JValue::Long(what), JValue::Int(ways)]);
        View { object: keep(&object), kind: Kind::Frame }
    }

    /// The list that has to be at its top before a drag goes down.
    pub fn drag_list(&self, list: &View) {
        call(&self.object, "setList", "(Landroid/view/View;)V", &[JValue::Object(&list.object)]);
    }

    /// With the profile of a private one.
    pub fn page(main: &Object, number: i64, profile: Option<&str>) -> View {
        let signature = format!("(L{PACKAGE}/Main;JLjava/lang/String;)V");
        let profile = profile.map_or_else(JObject::null, text);
        let object = new(&format!("{PACKAGE}/Page"), &signature, &[JValue::Object(main), JValue::Long(number), JValue::Object(&profile)]);
        View { object: keep(&object), kind: Kind::Other }
    }

    /// One line, cut with an ellipsis.
    pub fn text(context: &Object, words: &str, size: f32, ink: i32) -> View {
        let view = Self::make(context, "android/widget/TextView", Kind::Other);
        call(&view.object, "setMaxLines", "(I)V", &[JValue::Int(1)]);
        let end = java::constant("android/text/TextUtils$TruncateAt", "END", "Landroid/text/TextUtils$TruncateAt;");
        call(&view.object, "setEllipsize", "(Landroid/text/TextUtils$TruncateAt;)V", &[JValue::Object(&end)]);
        view.set_text(words);
        view.text_size(size);
        view.text_color(ink);
        view
    }

    /// For a text that is read rather than recognised.
    pub fn several_lines(self) -> View {
        call(&self.object, "setMaxLines", "(I)V", &[JValue::Int(8)]);
        self
    }

    pub fn bold(self) -> View {
        let family = text("sans-serif-medium");
        let face = java::call_static("android/graphics/Typeface", "create", "(Ljava/lang/String;I)Landroid/graphics/Typeface;", &[JValue::Object(&family), JValue::Int(0)]);
        if let Some(face) = face.and_then(|face| face.l().ok()) {
            call(&self.object, "setTypeface", "(Landroid/graphics/Typeface;)V", &[JValue::Object(&face)]);
        }
        self
    }

    /// A line to type an address or a search in.
    pub fn field(context: &Object, size: f32, what: i64) -> View {
        const URI: i32 = 0x1 | 0x10;
        let view = Self::make(context, "android/widget/EditText", Kind::Other);
        call(&view.object, "setSingleLine", "(Z)V", &[true.into()]);
        call(&view.object, "setInputType", "(I)V", &[JValue::Int(URI)]);
        view.keyboard_learns(true);
        call(&view.object, "setSelectAllOnFocus", "(Z)V", &[true.into()]);
        call(&view.object, "setBackground", "(Landroid/graphics/drawable/Drawable;)V", &[JValue::Object(&JObject::null())]);
        view.text_size(size);
        let hear = hear(what);
        call(&view.object, "addTextChangedListener", "(Landroid/text/TextWatcher;)V", &[JValue::Object(&hear)]);
        call(&view.object, "setOnEditorActionListener", "(Landroid/widget/TextView$OnEditorActionListener;)V", &[JValue::Object(&hear)]);
        view
    }

    /// Whether the keyboard may keep the words typed in this field.
    pub fn keyboard_learns(&self, learns: bool) {
        const GO: i32 = 2;
        const NO_EXTRACT: i32 = 0x1000_0000;
        const NO_LEARNING: i32 = 0x0100_0000;
        let options = GO | NO_EXTRACT | if learns { 0 } else { NO_LEARNING };
        call(&self.object, "setImeOptions", "(I)V", &[JValue::Int(options)]);
    }

    /// One of the symbols in res/drawable.
    pub fn symbol(context: &Object, name: &str, ink: i32) -> View {
        let view = Self::make(context, "android/widget/ImageView", Kind::Other);
        view.set_symbol(context, name);
        view.tint(ink);
        view
    }

    pub fn set_symbol(&self, context: &Object, name: &str) {
        let Some(resources) = get(context, "getResources", "()Landroid/content/res/Resources;", &[]) else { return };
        let arguments = [text(name), text("drawable"), text("io.github.dankdown10256.arcus")];
        let arguments = [0, 1, 2].map(|at| JValue::Object(&arguments[at]));
        let id = call(&resources, "getIdentifier", "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I", &arguments).and_then(|id| id.i().ok());
        call(&self.object, "setImageResource", "(I)V", &[JValue::Int(id.unwrap_or(0))]);
    }

    pub fn tint(&self, ink: i32) {
        call(&self.object, "setColorFilter", "(I)V", &[JValue::Int(ink)]);
    }

    /// The picture in a file, or None if it can't be read.
    pub fn picture(context: &Object, path: &str) -> Option<View> {
        let picture = java::call_static("android/graphics/BitmapFactory", "decodeFile", "(Ljava/lang/String;)Landroid/graphics/Bitmap;", &[JValue::Object(&text(path))]);
        let picture = picture?.l().ok().filter(|picture| !picture.is_null())?;
        let view = Self::make(context, "android/widget/ImageView", Kind::Other);
        call(&view.object, "setImageBitmap", "(Landroid/graphics/Bitmap;)V", &[JValue::Object(&picture)]);
        Some(view)
    }

    // What is inside

    pub fn add(&self, child: &View, place: Place) {
        let [width, height] = [length(place.width), length(place.height)].map(JValue::Int);
        let layout = match self.kind {
            Kind::Line => {
                let layout = new("android/widget/LinearLayout$LayoutParams", "(IIF)V", &[width, height, JValue::Float(place.weight)]);
                let _ = java::env().set_field(&layout, "gravity", "I", JValue::Int(place.gravity));
                layout
            }
            _ => new("android/widget/FrameLayout$LayoutParams", "(III)V", &[width, height, JValue::Int(place.gravity)]),
        };
        let margins = place.margins.map(|margin| JValue::Int(pixels(margin)));
        call(&layout, "setMargins", "(IIII)V", &margins);
        call(&self.object, "addView", "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V", &[JValue::Object(&child.object), JValue::Object(&layout)]);
    }

    pub fn clear(&self) {
        call(&self.object, "removeAllViews", "()V", &[]);
    }

    /// Takes it out of its parent, if it has one.
    pub fn take_out(&self) {
        if let Some(parent) = get(&self.object, "getParent", "()Landroid/view/ViewParent;", &[]) {
            call(&parent, "removeView", "(Landroid/view/View;)V", &[JValue::Object(&self.object)]);
        }
    }

    // How it looks

    pub fn padding(&self, left: f32, top: f32, right: f32, bottom: f32) {
        call(&self.object, "setPadding", "(IIII)V", &[left, top, right, bottom].map(|side| JValue::Int(pixels(side))));
    }

    pub fn margins(&self, left: f32, top: f32, right: f32, bottom: f32) {
        let Some(layout) = get(&self.object, "getLayoutParams", "()Landroid/view/ViewGroup$LayoutParams;", &[]) else { return };
        call(&layout, "setMargins", "(IIII)V", &[left, top, right, bottom].map(|side| JValue::Int(pixels(side))));
        call(&self.object, "setLayoutParams", "(Landroid/view/ViewGroup$LayoutParams;)V", &[JValue::Object(&layout)]);
    }

    pub fn gravity(&self, gravity: i32) {
        call(&self.object, "setGravity", "(I)V", &[JValue::Int(gravity)]);
    }

    fn set_background(&self, drawable: &JObject) {
        call(&self.object, "setBackground", "(Landroid/graphics/drawable/Drawable;)V", &[JValue::Object(drawable)]);
    }

    pub fn ground(&self, color: i32, radius: f32) {
        self.set_background(&shape(color, radius));
    }

    /// A space's colours, from the top left to the bottom right.
    pub fn gradient(&self, paint: &Paint) {
        let across = java::constant("android/graphics/drawable/GradientDrawable$Orientation", "TL_BR", "Landroid/graphics/drawable/GradientDrawable$Orientation;");
        let colors = java::ints(&[color(paint.start, 1.), color(paint.end, 1.)]);
        let drawable = new(
            "android/graphics/drawable/GradientDrawable",
            "(Landroid/graphics/drawable/GradientDrawable$Orientation;[I)V",
            &[JValue::Object(&across), JValue::Object(&colors)],
        );
        self.set_background(&drawable);
    }

    /// Rounds the corners of what is inside too.
    pub fn clip(&self, color: i32, radius: f32) {
        self.ground(color, radius);
        call(&self.object, "setClipToOutline", "(Z)V", &[true.into()]);
    }

    pub fn raise(&self, height: f32) {
        call(&self.object, "setElevation", "(F)V", &[JValue::Float(height * density())]);
    }

    /// For something to tap: `color` at rest, and `touched` spreading from the finger.
    pub fn tappable(&self, color: i32, touched: i32, radius: f32, what: i64) {
        let states = java::call_static("android/content/res/ColorStateList", "valueOf", "(I)Landroid/content/res/ColorStateList;", &[JValue::Int(touched)]);
        let states = states.and_then(|states| states.l().ok()).unwrap_or_default();
        let ripple = new(
            "android/graphics/drawable/RippleDrawable",
            "(Landroid/content/res/ColorStateList;Landroid/graphics/drawable/Drawable;Landroid/graphics/drawable/Drawable;)V",
            &[JValue::Object(&states), JValue::Object(&shape(color, radius)), JValue::Object(&shape(-1, radius))],
        );
        self.set_background(&ripple);
        self.on_tap(what);
    }

    pub fn on_tap(&self, what: i64) {
        call(&self.object, "setOnClickListener", "(Landroid/view/View$OnClickListener;)V", &[JValue::Object(&hear(what))]);
    }

    pub fn on_hold(&self, what: i64) {
        call(&self.object, "setOnLongClickListener", "(Landroid/view/View$OnLongClickListener;)V", &[JValue::Object(&hear(what))]);
    }

    /// What a screen reader says for a symbol.
    pub fn named(&self, name: &str) {
        call(&self.object, "setContentDescription", "(Ljava/lang/CharSequence;)V", &[JValue::Object(&text(name))]);
    }

    pub fn show(&self, shown: bool) {
        call(&self.object, "setVisibility", "(I)V", &[JValue::Int(if shown { 0 } else { GONE })]);
    }

    /// 0 to 1.
    pub fn alpha(&self, alpha: f32) {
        call(&self.object, "setAlpha", "(F)V", &[JValue::Float(alpha)]);
    }

    pub fn set_text(&self, words: &str) {
        call(&self.object, "setText", "(Ljava/lang/CharSequence;)V", &[JValue::Object(&text(words))]);
    }

    fn text_size(&self, size: f32) {
        call(&self.object, "setTextSize", "(F)V", &[JValue::Float(size)]);
    }

    pub fn text_color(&self, ink: i32) {
        call(&self.object, "setTextColor", "(I)V", &[JValue::Int(ink)]);
    }

    /// What an empty field says.
    pub fn hint(&self, words: &str, ink: i32) {
        call(&self.object, "setHint", "(Ljava/lang/CharSequence;)V", &[JValue::Object(&text(words))]);
        call(&self.object, "setHintTextColor", "(I)V", &[JValue::Int(ink)]);
    }

    // How it moves. These are in pixels, as a finger's are.

    pub fn height(&self) -> f32 {
        call(&self.object, "getHeight", "()I", &[]).and_then(|height| height.i().ok()).unwrap_or(0) as f32
    }

    pub fn width(&self) -> f32 {
        call(&self.object, "getWidth", "()I", &[]).and_then(|width| width.i().ok()).unwrap_or(0) as f32
    }

    pub fn shift(&self, x: f32, y: f32) {
        self.stop();
        call(&self.object, "setTranslationX", "(F)V", &[JValue::Float(x)]);
        call(&self.object, "setTranslationY", "(F)V", &[JValue::Float(y)]);
    }

    /// Its width, from its left edge, as a share of the whole.
    pub fn stretch(&self, share: f32) {
        call(&self.object, "setPivotX", "(F)V", &[JValue::Float(0.)]);
        call(&self.object, "setScaleX", "(F)V", &[JValue::Float(share)]);
    }

    pub fn stop(&self) {
        if let Some(animator) = self.animator() {
            call(&animator, "cancel", "()V", &[]);
        }
    }

    fn animator(&self) -> Option<JObject<'static>> {
        get(&self.object, "animate", "()Landroid/view/ViewPropertyAnimator;", &[])
    }

    /// Glides there, then says `after` if it wasn't stopped on the way.
    pub fn glide(&self, x: f32, y: f32, alpha: f32, after: Option<i64>) {
        const ANIMATOR: &str = "Landroid/view/ViewPropertyAnimator;";
        const MILLISECONDS: i64 = 240;
        self.stop();
        let Some(animator) = self.animator() else { return };
        for (name, value) in [("translationX", x), ("translationY", y), ("alpha", alpha)] {
            call(&animator, name, &format!("(F){ANIMATOR}"), &[JValue::Float(value)]);
        }
        let curve = new("android/view/animation/PathInterpolator", "(FFFF)V", &[0.2, 0., 0., 1.].map(JValue::Float));
        call(&animator, "setInterpolator", &format!("(Landroid/animation/TimeInterpolator;){ANIMATOR}"), &[JValue::Object(&curve)]);
        call(&animator, "setDuration", &format!("(J){ANIMATOR}"), &[JValue::Long(MILLISECONDS)]);
        // The one of the glide before would still be there.
        let after = after.map(hear).unwrap_or_default();
        call(&animator, "withEndAction", &format!("(Ljava/lang/Runnable;){ANIMATOR}"), &[JValue::Object(&after)]);
        call(&animator, "start", "()V", &[]);
    }

    pub fn later(&self, milliseconds: i64, what: i64) {
        call(&self.object, "postDelayed", "(Ljava/lang/Runnable;J)Z", &[JValue::Object(&hear(what)), JValue::Long(milliseconds)]);
    }

    /// The small knock of a phone when something falls into place.
    pub fn knock(&self) {
        const CLOCK_TICK: i32 = 4;
        call(&self.object, "performHapticFeedback", "(I)Z", &[JValue::Int(CLOCK_TICK)]);
    }

    // The keyboard

    pub fn keyboard(&self, shown: bool) {
        call(&self.object, if shown { "requestFocus" } else { "clearFocus" }, if shown { "()Z" } else { "()V" }, &[]);
        let Some(controller) = get(&self.object, "getWindowInsetsController", "()Landroid/view/WindowInsetsController;", &[]) else { return };
        call(&controller, if shown { "show" } else { "hide" }, "(I)V", &[JValue::Int(1 << 3)]);
    }

    pub fn select_all(&self) {
        call(&self.object, "selectAll", "()V", &[]);
    }

    /// For what only a page does.
    pub fn object(&self) -> &Object {
        &self.object
    }
}

fn shape(color: i32, radius: f32) -> JObject<'static> {
    let shape = new("android/graphics/drawable/GradientDrawable", "()V", &[]);
    call(&shape, "setColor", "(I)V", &[JValue::Int(color)]);
    call(&shape, "setCornerRadius", "(F)V", &[JValue::Float(radius * density())]);
    shape
}

/// A listener that says this number.
fn hear(what: i64) -> JObject<'static> {
    new(&format!("{PACKAGE}/Hear"), "(J)V", &[JValue::Long(what)])
}
