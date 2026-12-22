//! The downloads: what Chromium says of them, and the list that opens from the bottom of the sidebar.

use std::{collections::HashSet, path::Path};

use arcus_core::{
    Id, Timestamp,
    actions::Action,
    downloads::{Download, DownloadState},
    language::{size, t, t_with},
    typed_url,
};
use gpui::{AnyElement, ClickEvent, Context, FontWeight, KeyDownEvent, MouseButton, SharedString, Window, deferred, div, prelude::*, px, relative};

use crate::{
    assets::icon,
    browser::Browser,
    chromium::{DownloadEvent, Page, PageId, downloads_folder},
    style::shadow,
};

/// The open list.
pub struct DownloadsPanel {
    /// The finished ones whose file is gone, looked up when the list opens.
    missing: HashSet<Id>,
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| t("The file").to_owned(), |name| name.to_string_lossy().into_owned())
}

/// An address that means something outside its page, unlike `blob:`.
fn can_start_again(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

impl Browser {
    pub fn download_reported(&mut self, page: PageId, number: u32, event: DownloadEvent, cx: &mut Context<Self>) {
        match event {
            DownloadEvent::Started { url, path, total } => {
                if self.downloads_panel.is_none() {
                    self.show_toast(t_with("Downloading {}", &file_name(&path)), cx);
                }
                let id = self.downloads.start(&url, path, total, Timestamp::now());
                self.downloading.insert((page, number), id);
                self.save_soon(cx);
            }
            DownloadEvent::Updated(progress) => {
                // Chromium also reports a download before it has a place to go.
                let Some(&id) = self.downloading.get(&(page, number)) else { return };
                if let Some(state) = self.downloads.update(id, progress) {
                    let name = self.downloads.get(id).map(|download| file_name(&download.path)).unwrap_or_default();
                    match state {
                        DownloadState::Finished => self.show_toast(t_with("{} is in your downloads", &name), cx),
                        DownloadState::Failed => self.show_toast(t_with("{} didn't download", &name), cx),
                        _ => {}
                    }
                    // Chromium may take up a failed one again by itself, so that one is still listened to.
                    if matches!(state, DownloadState::Finished | DownloadState::Canceled) {
                        self.downloading.remove(&(page, number));
                    }
                    self.close_if_done(page);
                    self.save_soon(cx);
                }
            }
        }
        cx.notify();
    }

    /// Whether closing this page would leave a download nobody hears of.
    pub fn is_downloading(&self, page: PageId) -> bool {
        self.downloading.iter().any(|((from, _), id)| *from == page && self.downloads.get(*id).is_some_and(|download| !download.state.is_over()))
    }

    fn close_if_done(&mut self, page: PageId) {
        if !self.is_downloading(page)
            && let Some(at) = self.finishing.iter().position(|finishing| finishing.id() == page)
        {
            self.finishing.swap_remove(at).close();
        }
    }

    /// The page a download that isn't over belongs to, and its number there.
    fn source(&self, id: Id) -> Option<(Page, u32)> {
        let (page, number) = self.downloading.iter().find(|(_, download)| **download == id).map(|(key, _)| *key)?;
        Some((self.page(page)?, number))
    }

    fn try_again(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        let Some(url) = self.downloads.get(id).map(|download| download.url.clone()) else { return };
        self.downloads.remove(id);
        self.save_soon(cx);
        match self.selected_page() {
            Some(page) => page.download(&url),
            None => self.open_url(&url, window, cx),
        }
        cx.notify();
    }

    // The list

    pub fn toggle_downloads(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.downloads_panel.is_some() {
            self.close_downloads(window, cx);
            return;
        }
        let finished = self.downloads.items().iter().filter(|download| download.state == DownloadState::Finished);
        let missing = finished.filter(|download| !download.path.exists()).map(|download| download.id).collect();
        self.downloads_panel = Some(DownloadsPanel { missing });
        window.focus(&self.downloads_focus.clone(), cx);
        cx.notify();
    }

    pub fn close_downloads(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.downloads_panel.take().is_some() {
            self.focus_page(window, cx);
            cx.notify();
        }
    }

    /// The sidebar's button, with a line under it for what is on its way.
    pub fn render_downloads_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = self.look;
        let line = self.downloads.any_running().then(|| {
            // Without a size, a full line: something runs, and that is all there is to say.
            let done = self.downloads.progress().unwrap_or(1.);
            div()
                .absolute()
                .bottom(px(2.))
                .left(px(5.))
                .right(px(5.))
                .h(px(2.))
                .rounded(px(1.))
                .bg(look.ink(0.14))
                .child(div().h_full().w(relative(done)).rounded(px(1.)).bg(look.ink(0.7)))
        });
        self.icon_button("downloads", "download", "Downloads", cx, |this, window, cx| this.run(Action::Downloads, window, cx)).relative().children(line)
    }

    pub fn render_downloads(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let panel = self.downloads_panel.as_ref()?;
        let look = self.look;
        let text_button = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .px(px(6.))
                .py(px(3.))
                .rounded(px(5.))
                .text_size(px(12.))
                .text_color(look.ink(0.55))
                .hover(move |style| style.bg(look.ink(0.06)).text_color(look.ink(0.85)))
                .child(t(label))
        };
        let clears = self.downloads.items().iter().any(|download| download.state.is_over());
        let header = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(2.))
            .pl(px(8.))
            .pr(px(2.))
            .pb(px(6.))
            .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(t("Downloads")))
            .child(text_button("downloads-folder", "Open Folder").on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.close_downloads(window, cx);
                cx.open_with_system(&downloads_folder());
            })))
            .when(clears, |header| {
                header.child(text_button("downloads-clear", "Clear").on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.downloads.clear();
                    this.save_soon(cx);
                    cx.notify();
                })))
            });
        let rows: Vec<_> = self.downloads.items().iter().rev().map(|download| self.render_download(download, panel.missing.contains(&download.id), cx)).collect();
        let empty = rows.is_empty().then(|| div().px(px(8.)).py(px(18.)).flex().justify_center().text_color(look.ink(0.45)).child(t("No downloads yet")));
        let card = div()
            .id("downloads-panel")
            .track_focus(&self.downloads_focus)
            .absolute()
            .left(px(8.))
            .bottom(px(46.))
            .w(px(340.))
            .max_h(px(420.))
            .flex()
            .flex_col()
            .p(px(8.))
            .rounded(px(12.))
            .bg(look.panel())
            .border_1()
            .border_color(look.border())
            .shadow(shadow(6., 20., 0.22))
            .text_size(px(13.))
            .text_color(look.ink(0.9))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.close_downloads(window, cx);
                    cx.stop_propagation();
                }
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(header)
            .children(empty)
            .child(div().id("downloads-list").min_h_0().overflow_y_scroll().flex().flex_col().gap(px(2.)).children(rows));
        // Everything beside the list puts it away, its own button included.
        let rest = div()
            .id("beside-downloads")
            .occlude()
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.close_downloads(window, cx);
                    cx.stop_propagation();
                }),
            )
            .child(card);
        Some(deferred(rest).with_priority(1))
    }

    fn render_download(&self, download: &Download, missing: bool, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let (id, state) = (download.id, download.state);
        let opens = state == DownloadState::Finished && !missing;
        let amount = match download.total {
            Some(total) if !state.is_over() => format!("{} / {}", size(download.received), size(total)),
            _ => size(download.received),
        };
        let detail = match state {
            DownloadState::Running if download.speed > 0 => format!("{amount} · {}/s", size(download.speed)),
            DownloadState::Running => amount,
            DownloadState::Paused => format!("{} · {amount}", t("Paused")),
            DownloadState::Finished if missing => t("Moved or deleted").to_owned(),
            DownloadState::Finished => match typed_url::display_host(&download.url) {
                Some(host) => format!("{amount} · {host}"),
                None => amount,
            },
            DownloadState::Canceled => t("Canceled").to_owned(),
            DownloadState::Failed => t("Didn't finish").to_owned(),
        };
        let line = download.total.filter(|total| !state.is_over() && *total > 0).map(|total| {
            let done = (download.received as f32 / total as f32).min(1.);
            div().mt(px(5.)).h(px(2.)).rounded(px(1.)).bg(look.ink(0.12)).child(div().h_full().w(relative(done)).rounded(px(1.)).bg(look.ink(0.6)))
        });

        let name = |what: &str| SharedString::from(format!("download-{what}-{id}"));
        let mut buttons = Vec::new();
        match state {
            DownloadState::Running => buttons.push(self.icon_button(name("pause"), "pause", "Pause", cx, move |this, _, _| {
                if let Some((page, number)) = this.source(id) {
                    page.pause_download(number);
                }
            })),
            DownloadState::Paused => buttons.push(self.icon_button(name("resume"), "play", "Resume", cx, move |this, _, _| {
                if let Some((page, number)) = this.source(id) {
                    page.resume_download(number);
                }
            })),
            DownloadState::Finished if opens => {
                buttons.push(self.icon_button(name("reveal"), "folder", "Show in Folder", cx, move |this, window, cx| {
                    if let Some(path) = this.downloads.get(id).map(|download| download.path.clone()) {
                        this.close_downloads(window, cx);
                        cx.reveal_path(&path);
                    }
                }));
            }
            _ if can_start_again(&download.url) => {
                buttons.push(self.icon_button(name("again"), "reload", "Try Again", cx, move |this, window, cx| this.try_again(id, window, cx)));
            }
            _ => {}
        }
        buttons.push(if state.is_over() {
            self.icon_button(name("remove"), "close", "Remove from List", cx, move |this, _, cx| {
                this.downloads.remove(id);
                this.save_soon(cx);
                cx.notify();
            })
        } else {
            self.icon_button(name("cancel"), "close", "Cancel", cx, move |this, _, _| {
                if let Some((page, number)) = this.source(id) {
                    page.cancel_download(number);
                }
            })
        });

        div()
            .id(name("row"))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .pl(px(8.))
            .pr(px(2.))
            .py(px(6.))
            .rounded(px(8.))
            .when(opens, |row| {
                row.hover(move |style| style.bg(look.ink(0.06))).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    if let Some(path) = this.downloads.get(id).map(|download| download.path.clone()) {
                        this.close_downloads(window, cx);
                        cx.open_with_system(&path);
                    }
                }))
            })
            .child(icon("download").mr(px(6.)).text_color(look.ink(if opens || !state.is_over() { 0.6 } else { 0.3 })))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().when(state.is_over() && !opens, |name| name.text_color(look.ink(0.5))).child(SharedString::from(file_name(&download.path))))
                    .child(div().truncate().text_size(px(12.)).text_color(look.ink(0.48)).child(SharedString::from(detail)))
                    .children(line),
            )
            .children(buttons)
            .into_any_element()
    }
}
