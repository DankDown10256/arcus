//! The pages behind the tabs. Only the ones used last stay loaded: a phone has little memory, and Android ends an app
//! that takes too much. The others keep where they were, and load again when their tab comes back.

use std::{
    collections::HashMap,
    sync::atomic::{AtomicU64, Ordering},
};

use arcus_core::Id;
use jni::objects::JValue;

use crate::{
    java::{Object, call, field, is, keep, new, text},
    view::View,
};

const MOST_LOADED: usize = 6;

pub struct Page {
    number: u64,
    pub view: View,
    pub loading: bool,
    /// 0 to 100.
    pub progress: i32,
}

#[derive(Default)]
pub struct Pages {
    loaded: HashMap<Id, Page>,
    /// The one shown last is at the end.
    order: Vec<Id>,
    /// The history of the pages that were let go of, as a `Bundle`.
    rested: HashMap<Id, Object>,
    /// Of private pages: where their cookies are.
    profile: Option<String>,
}

impl Pages {
    pub fn private(profile: String) -> Self {
        let mut pages = Pages::default();
        pages.profile = Some(profile);
        pages
    }

    pub fn profile(&self) -> Option<&str> {
        self.profile.as_deref()
    }

    /// Forgets the files of the websites, for all the pages of the profile.
    pub fn clear_cache(&self) {
        if let Some(page) = self.loaded.values().next() {
            call(page.view.object(), "clearCache", "(Z)V", &[true.into()]);
        }
    }

    pub fn get(&self, tab: Id) -> Option<&Page> {
        self.loaded.get(&tab)
    }

    pub fn get_mut(&mut self, tab: Id) -> Option<&mut Page> {
        self.loaded.get_mut(&tab)
    }

    pub fn is_loaded(&self, tab: Id) -> bool {
        self.loaded.contains_key(&tab)
    }

    pub fn tab_of(&self, number: u64) -> Option<Id> {
        self.loaded.iter().find(|(_, page)| page.number == number).map(|(&tab, _)| tab)
    }

    /// Makes the page of a tab. Without an address, whoever asked for it fills it.
    pub fn open(&mut self, main: &Object, tab: Id, url: Option<&str>) -> View {
        // Never the same twice: private pages have a list of their own.
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let page = Page { number, view: View::page(main, number as i64, self.profile()), loading: url.is_some(), progress: 0 };
        let view = page.view.clone();
        self.loaded.insert(tab, page);
        let rested = self.rested.remove(&tab).filter(|_| url.is_some());
        let came_back = rested.is_some_and(|state| {
            call(view.object(), "restoreState", "(Landroid/os/Bundle;)Landroid/webkit/WebBackForwardList;", &[JValue::Object(&state)])
                .and_then(|list| list.l().ok())
                .is_some_and(|list| !list.is_null())
        });
        if let Some(url) = url.filter(|_| !came_back) {
            load(&view, url);
        }
        view
    }

    /// Notes that it is in front, and lets go of the one that waited the longest when there are too many.
    pub fn shown(&mut self, tab: Id) {
        self.order.retain(|&other| other != tab);
        self.order.push(tab);
        if self.order.len() > MOST_LOADED {
            let oldest = self.order[0];
            if let Some(page) = self.loaded.get(&oldest) {
                let state = new("android/os/Bundle", "()V", &[]);
                call(page.view.object(), "saveState", "(Landroid/os/Bundle;)Landroid/webkit/WebBackForwardList;", &[JValue::Object(&state)]);
                self.rested.insert(oldest, keep(&state));
            }
            self.unload(oldest);
        }
    }

    fn unload(&mut self, tab: Id) {
        self.order.retain(|&other| other != tab);
        if let Some(page) = self.loaded.remove(&tab) {
            page.view.take_out();
            ask(&page.view, "destroy");
        }
    }

    /// For good: its history goes too.
    pub fn close(&mut self, tab: Id) {
        self.unload(tab);
        self.rested.remove(&tab);
    }
}

impl Drop for Pages {
    fn drop(&mut self) {
        for tab in self.loaded.keys().copied().collect::<Vec<_>>() {
            self.unload(tab);
        }
    }
}

pub fn load(view: &View, url: &str) {
    call(view.object(), "loadUrl", "(Ljava/lang/String;)V", &[JValue::Object(&text(url))]);
}

pub fn can_go_back(view: &View) -> bool {
    is(view.object(), "canGoBack")
}

pub fn can_go_forward(view: &View) -> bool {
    is(view.object(), "canGoForward")
}

/// One of the methods of a WebView that take nothing and give nothing.
pub fn ask(view: &View, name: &str) {
    call(view.object(), name, "()V", &[]);
}

/// Shows a page in the window that another page opened.
pub fn show_popup(message: &Object, view: &View) {
    if let Some(transport) = field(message, "obj", "Ljava/lang/Object;") {
        call(&transport, "setWebView", "(Landroid/webkit/WebView;)V", &[JValue::Object(view.object())]);
        call(message, "sendToTarget", "()V", &[]);
    }
}
