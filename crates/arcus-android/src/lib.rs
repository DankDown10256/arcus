//! Arcus on Android. The tabs, spaces and suggestions are `arcus-core`'s, as on the computer. The pages are shown by the
//! system's WebView, which is Chromium. The interface is made here out of Android's own views, through JNI, and `java/`
//! has the few classes Android can't do without.
#![cfg(target_os = "android")]

mod app;
mod java;
mod native;
mod pages;
mod panel;
mod search;
mod settings;
mod sheet;
mod view;
