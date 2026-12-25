//! What Java calls: Native.java has the other half. Each call becomes an `Event`, and the app takes them one at a time.
//! Java often calls back in the middle of something the app asks for, so an event that comes then waits for its turn.

use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
};

use jni::{
    JNIEnv,
    objects::{JClass, JObject, JString},
    sys::{jboolean, jfloat, jint, jlong},
};

use crate::{
    app::App,
    java::{self, Object, keep, string},
    view,
};

pub enum Event {
    /// The space the system's bars and the keyboard take, in dp.
    Insets { top: f32, bottom: f32, keyboard: f32 },
    Dark(bool),
    /// Another app is in front.
    Left,
    /// Arcus is in front again.
    Returned,
    Back,
    Open(String),
    /// A number that `App::say` gave out.
    Did(i64),
    Typed(String),
    Answered(i64, String),
    Dragged { what: i64, drag: Drag },
    Page(u64, PageEvent),
    Popup(u64, Object),
}

/// In pixels, from where the finger went down, and in pixels a second.
#[derive(Clone, Copy, Debug)]
pub enum Drag {
    Moved { x: f32, y: f32 },
    Ended { x: f32, y: f32, speed_x: f32, speed_y: f32 },
    Canceled,
}

pub enum PageEvent {
    Started(String),
    Moved(String),
    Finished(String),
    Title(String),
    Progress(i32),
    /// The picture of this host is in the cache.
    Icon,
    Closed,
    /// Its process died, or Android took its memory.
    Gone,
    /// A link for another app.
    External(String),
    LinkHeld(String),
    /// The file's name. Empty for one that Android can't download.
    Download(String),
    NotSecure(String),
    Scrolled { from: i32, to: i32 },
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static WAITING: RefCell<VecDeque<Event>> = const { RefCell::new(VecDeque::new()) };
    static BUSY: Cell<bool> = const { Cell::new(false) };
}

fn send(event: Event) {
    WAITING.with_borrow_mut(|waiting| waiting.push_back(event));
    if BUSY.replace(true) {
        return;
    }
    while let Some(event) = WAITING.with_borrow_mut(VecDeque::pop_front) {
        APP.with_borrow_mut(|app| {
            if let Some(app) = app {
                app.take(event);
            }
        });
    }
    BUSY.set(false);
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_dankdown10256_arcus_Native_start(
    mut env: JNIEnv,
    _: JClass,
    main: JObject,
    root: JObject,
    data: JString,
    cache: JString,
    language: JString,
    dark: jboolean,
    density: jfloat,
) {
    java::begin(&env);
    view::set_density(density);
    let [data, cache, language] = [data, cache, language].map(|text| string(&mut env, &text));
    // Android can make the screen again in the same process: the new one starts from the files, like the first.
    WAITING.with_borrow_mut(VecDeque::clear);
    let before = APP.with_borrow_mut(Option::take);
    drop(before);
    BUSY.set(true);
    let app = App::new(keep(&main), &root, data.into(), cache.into(), &language, dark != 0);
    APP.with_borrow_mut(|place| *place = Some(app));
    BUSY.set(false);
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_dankdown10256_arcus_Native_insets(_: JNIEnv, _: JClass, top: jint, bottom: jint, keyboard: jint) {
    let [top, bottom, keyboard] = [top, bottom, keyboard].map(|pixels| pixels as f32 / view::density());
    send(Event::Insets { top, bottom, keyboard });
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_dankdown10256_arcus_Native_dark(_: JNIEnv, _: JClass, dark: jboolean) {
    send(Event::Dark(dark != 0));
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_dankdown10256_arcus_Native_left(_: JNIEnv, _: JClass) {
    send(Event::Left);
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_dankdown10256_arcus_Native_returned(_: JNIEnv, _: JClass) {
    send(Event::Returned);
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_dankdown10256_arcus_Native_back(_: JNIEnv, _: JClass) {
    send(Event::Back);
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_dankdown10256_arcus_Native_open(mut env: JNIEnv, _: JClass, url: JString) {
    send(Event::Open(string(&mut env, &url)));
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_dankdown10256_arcus_Native_did(_: JNIEnv, _: JClass, what: jlong) {
    send(Event::Did(what));
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_dankdown10256_arcus_Native_typed(mut env: JNIEnv, _: JClass, text: JString) {
    send(Event::Typed(string(&mut env, &text)));
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_dankdown10256_arcus_Native_answered(mut env: JNIEnv, _: JClass, what: jlong, text: JString) {
    send(Event::Answered(what, string(&mut env, &text)));
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_dankdown10256_arcus_Native_dragged(
    _: JNIEnv,
    _: JClass,
    what: jlong,
    phase: jint,
    x: jfloat,
    y: jfloat,
    speed_x: jfloat,
    speed_y: jfloat,
) {
    let drag = match phase {
        0 => Drag::Moved { x, y },
        1 => Drag::Ended { x, y, speed_x, speed_y },
        _ => Drag::Canceled,
    };
    send(Event::Dragged { what, drag });
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_dankdown10256_arcus_Native_page(mut env: JNIEnv, _: JClass, page: jlong, what: jint, text: JString, number: jint) {
    let text = string(&mut env, &text);
    let event = match what {
        0 => PageEvent::Started(text),
        1 => PageEvent::Moved(text),
        2 => PageEvent::Finished(text),
        3 => PageEvent::Title(text),
        4 => PageEvent::Progress(number),
        5 => PageEvent::Icon,
        6 => PageEvent::Closed,
        7 => PageEvent::Gone,
        8 => PageEvent::External(text),
        9 => PageEvent::LinkHeld(text),
        10 => PageEvent::Download(text),
        11 => PageEvent::NotSecure(text),
        _ => return,
    };
    send(Event::Page(page as u64, event));
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_dankdown10256_arcus_Native_scrolled(_: JNIEnv, _: JClass, page: jlong, from: jint, to: jint) {
    send(Event::Page(page as u64, PageEvent::Scrolled { from, to }));
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_dankdown10256_arcus_Native_popup(_: JNIEnv, _: JClass, page: jlong, message: JObject) {
    send(Event::Popup(page as u64, keep(&message)));
}
