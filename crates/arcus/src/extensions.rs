//! Chrome extensions: adding them from the store, the list that opens under the puzzle piece, and their settings.
//! Chromium only loads them as it starts, so every change waits for a restart.

use std::{collections::HashMap, fs, path::Path, process::Command, sync::Arc};

use arcus_core::{
    actions::Action,
    extensions::{self, Extension, Extensions, StoreRequest},
    internal::SettingsPage,
    language::{t, t_with},
};
use futures::channel::oneshot;
use gpui::{ClickEvent, Context, Div, FontWeight, Image, ImageFormat, KeyDownEvent, MouseButton, SharedString, Window, deferred, div, img, prelude::*, px};

use crate::{
    RESTARTED_FROM,
    assets::icon,
    browser::Browser,
    chromium::{self, PageId, StoreAnswer},
    questions::Question,
    style::shadow,
};

const STORE: &str = "https://chromewebstore.google.com/";

fn picture(path: &Path) -> Option<Arc<Image>> {
    let format = match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => ImageFormat::Png,
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "webp" => ImageFormat::Webp,
        "svg" => ImageFormat::Svg,
        _ => return None,
    };
    Some(Arc::new(Image::from_bytes(format, fs::read(path).ok()?)))
}

/// Their icons, by id.
pub fn pictures(extensions: &Extensions) -> HashMap<String, Arc<Image>> {
    extensions.items().iter().filter_map(|extension| Some((extension.id.clone(), picture(&extensions.icon(extension)?)?))).collect()
}

impl Browser {
    pub fn extensions_changed(&mut self, cx: &mut Context<Self>) {
        chromium::tell_store(self.extensions.for_store());
        self.extension_pictures = pictures(&self.extensions);
        self.save_soon(cx);
        cx.notify();
    }

    fn switch_extension(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(enabled) = self.extensions.get(id).map(|extension| extension.enabled) {
            self.extensions.set_enabled(id, !enabled);
            self.extensions_changed(cx);
        }
    }

    // The store

    pub fn store_asked(&mut self, page: PageId, request: StoreRequest, answer: StoreAnswer, window: &mut Window, cx: &mut Context<Self>) {
        // A private window doesn't know them. Dropped, the answer is a no.
        if self.is_private && !matches!(request, StoreRequest::List) {
            self.show_toast(t("Extensions are managed in a normal window"), cx);
            return;
        }
        match request {
            StoreRequest::List => {}
            StoreRequest::Install { id, name } => self.fetch_extension(page, id, name, answer, window, cx),
            StoreRequest::Remove { id } => self.ask_remove_extension(&id, Some((page, answer)), window, cx),
            StoreRequest::Enable { id, on } => {
                if self.extensions.get(&id).is_some() {
                    self.extensions.set_enabled(&id, on);
                    self.extensions_changed(cx);
                    self.show_toast(t("Restart Arcus to apply"), cx);
                    answer.yes();
                }
            }
        }
    }

    /// Downloads it first, so that the question tells what it really asks for.
    fn fetch_extension(&mut self, page: PageId, id: String, name: String, answer: StoreAnswer, window: &mut Window, cx: &mut Context<Self>) {
        self.show_toast(t_with("Downloading {}", if name.is_empty() { t("The extension") } else { &name }), cx);
        let (sender, package) = oneshot::channel();
        self.engine.fetch(&extensions::package_url(&id, &chromium::version()), move |package| {
            let _ = sender.send(package);
        });
        let data = self.data_folder.clone();
        cx.spawn_in(window, async move |this, cx| {
            let unpacked = match package.await.ok().flatten() {
                Some(package) => cx.background_executor().spawn(async move { extensions::unpack(&package, &id, &data).map_err(|refusal| refusal.message()) }).await,
                None => Err("The extension didn't download"),
            };
            let _ = this.update_in(cx, |this, window, cx| match unpacked {
                Ok(unpacked) => this.ask_add_extension(page, unpacked, answer, window, cx),
                Err(why) => this.show_toast(t(why), cx),
            });
        })
        .detach();
    }

    fn ask_add_extension(&mut self, page: PageId, unpacked: extensions::Unpacked, answer: StoreAnswer, window: &mut Window, cx: &mut Context<Self>) {
        // Its tab may have closed meanwhile.
        if self.page(page).is_none() {
            return;
        }
        self.toast = None;
        let name = unpacked.extension.name.clone();
        let access = unpacked.extension.access.lines();
        let detail = format!("{}\n{}", t("It will be able to:"), access.iter().map(|line| format!("•  {line}")).collect::<Vec<_>>().join("\n"));
        let detail = if access == [t("It asks for nothing special")] { access.concat() } else { detail };
        let icon = unpacked.icon().and_then(|path| picture(&path));
        let title = t_with("Add {}?", &name);
        let add = move |this: &mut Self, yes: bool, window: &mut Window, cx: &mut Context<Self>| {
            if !yes {
                return;
            }
            if let Err(refusal) = this.extensions.add(unpacked) {
                this.show_toast(t(refusal.message()), cx);
                return;
            }
            this.extensions_changed(cx);
            answer.yes();
            let restart = |this: &mut Self, yes: bool, window: &mut Window, cx: &mut Context<Self>| {
                if yes {
                    this.restart(window, cx);
                }
            };
            let detail = t("It starts with Arcus. Restart now? Your tabs come back.").to_owned();
            let question = Question::new(t_with("{} is ready", &name), detail, "Restart", restart, cx).or("Later");
            this.ask(question, window, cx);
        };
        let question = Question::new(title, detail, "Add", add, cx).on_page(page, None).with_picture(icon);
        self.ask(question, window, cx);
    }

    /// With the store's page and what it waits for, when it is the one that asks.
    fn ask_remove_extension(&mut self, id: &str, store: Option<(PageId, StoreAnswer)>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(extension) = self.extensions.get(id) else { return };
        let title = t_with("Remove {}?", &extension.name);
        let icon = self.extension_pictures.get(id).cloned();
        let id = id.to_owned();
        let (page, answer) = store.unzip();
        let remove = move |this: &mut Self, yes: bool, _: &mut Window, cx: &mut Context<Self>| {
            if yes {
                this.extensions.remove(&id);
                this.extensions_changed(cx);
                if let Some(answer) = answer {
                    answer.yes();
                }
            }
        };
        let question = Question::new(title, t("It stops at the next start of Arcus.").to_owned(), "Remove", remove, cx).destroys().with_picture(icon);
        let question = match page {
            Some(page) => question.on_page(page, None),
            None => question,
        };
        self.ask(question, window, cx);
    }

    /// Starts another Arcus, which waits for this one to be gone, and quits.
    fn restart(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let started = std::env::current_exe().and_then(|program| Command::new(program).env(RESTARTED_FROM, std::process::id().to_string()).spawn());
        match started {
            Ok(_) => self.run(Action::Quit, window, cx),
            Err(error) => {
                eprintln!("can't restart: {error}");
                self.show_toast(t("Arcus couldn't restart. Quit it and open it again."), cx);
            }
        }
    }

    // Drawing

    fn extension_icon(&self, extension: &Extension, size: f32) -> Div {
        let picture = match self.extension_pictures.get(&extension.id) {
            Some(picture) => img(picture.clone()).size(px(size)).into_any_element(),
            None => icon("puzzle").size(px(size)).text_color(self.look.ink(0.5)).into_any_element(),
        };
        div().flex_none().size(px(size)).when(!extension.enabled, |icon| icon.opacity(0.4)).child(picture)
    }

    fn extension_switch(&self, place: &str, extension: &Extension, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let id = extension.id.clone();
        self.switch(SharedString::from(format!("{place}-switch-{id}")), extension.enabled, cx, move |this, _, cx| this.switch_extension(&id, cx))
    }

    fn restart_line(&self, id: &'static str, cx: &mut Context<Self>) -> Option<Div> {
        self.extensions.needs_restart().then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(div().flex_1().min_w_0().text_size(px(12.)).text_color(self.look.ink(0.6)).child(t("Restart Arcus to apply")))
                .child(self.text_button(id, "Restart", cx, |this, window, cx| this.restart(window, cx)))
        })
    }

    /// Only there once there is something to show.
    pub fn render_extensions_button(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let shown = !self.extensions.items().is_empty() || self.extensions.needs_restart();
        shown.then(|| {
            self.icon_button("extensions", "puzzle", "Extensions", cx, |this, window, cx| this.open_extensions(window, cx))
                // Windows would take a press here for one on the title bar around it.
                .when(cfg!(target_os = "windows"), |button| button.occlude())
        })
    }

    fn open_extensions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_downloads(window, cx);
        self.extensions_open = true;
        window.focus(&self.extensions_focus.clone(), cx);
        cx.notify();
    }

    pub fn close_extensions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.extensions_open) {
            self.focus_page(window, cx);
            cx.notify();
        }
    }

    pub fn render_extensions_panel(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if !self.extensions_open {
            return None;
        }
        let look = self.look;
        let rows: Vec<_> = self
            .extensions
            .items()
            .iter()
            .map(|extension| {
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(8.))
                    .py(px(7.))
                    .child(self.extension_icon(extension, 20.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .when(!extension.enabled, |name| name.text_color(look.ink(0.5)))
                            .child(SharedString::from(extension.name.clone())),
                    )
                    .child(self.extension_switch("panel", extension, cx))
            })
            .collect();
        let manage = div()
            .id("manage-extensions")
            .flex_none()
            .px(px(8.))
            .py(px(7.))
            .rounded(px(8.))
            .text_color(look.ink(0.65))
            .hover(move |style| style.bg(look.ink(0.06)))
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.close_extensions(window, cx);
                this.open_settings(SettingsPage::Extensions, window, cx);
            }))
            .child(t("Manage Extensions"));
        let card = div()
            .id("extensions-panel")
            .track_focus(&self.extensions_focus)
            .absolute()
            .left(px(8.))
            .top(px(42.))
            .w(px(300.))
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
                    this.close_extensions(window, cx);
                    cx.stop_propagation();
                }
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().flex_none().px(px(8.)).pb(px(4.)).font_weight(FontWeight::SEMIBOLD).child(t("Extensions")))
            .child(div().id("extensions-list").min_h_0().overflow_y_scroll().flex().flex_col().children(rows))
            .children(self.restart_line("panel-restart", cx).map(|line| line.flex_none().px(px(8.)).py(px(6.))))
            .child(div().flex_none().my(px(4.)).h(px(1.)).bg(look.ink(0.08)))
            .child(manage);
        // Everything beside the list puts it away, its own button included.
        let rest = div()
            .id("beside-extensions")
            .occlude()
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.close_extensions(window, cx);
                    cx.stop_propagation();
                }),
            )
            .child(card);
        Some(deferred(rest).with_priority(1))
    }

    pub fn render_extension_settings(&self, cx: &mut Context<Self>) -> Div {
        let look = self.look;
        let rows: Vec<_> = self
            .extensions
            .items()
            .iter()
            .map(|extension| {
                let id = extension.id.clone();
                let faint = |text: String| div().text_size(px(12.)).text_color(look.ink(0.5)).child(SharedString::from(text));
                let access = extension.access.lines().join(" · ");
                let remove = self.icon_button(SharedString::from(format!("remove-{id}")), "close", "Remove", cx, move |this, window, cx| {
                    this.ask_remove_extension(&id, None, window, cx);
                });
                div()
                    .flex()
                    .gap(px(14.))
                    .py(px(14.))
                    .border_b_1()
                    .border_color(look.ink(0.07))
                    .child(self.extension_icon(extension, 28.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .gap(px(8.))
                                    .child(div().min_w_0().truncate().child(SharedString::from(extension.name.clone())))
                                    .child(faint(extension.version.clone()).flex_none()),
                            )
                            .when(!extension.description.is_empty(), |words| words.child(faint(extension.description.clone())))
                            .child(faint(access)),
                    )
                    .child(div().flex_none().h(px(28.)).flex().items_center().gap(px(8.)).child(self.extension_switch("settings", extension, cx)).child(remove))
            })
            .collect();
        let empty = rows.is_empty().then(|| div().py(px(24.)).text_color(look.ink(0.45)).child(t("No extensions yet")));
        div()
            .child(div().pb(px(12.)).text_size(px(12.)).text_color(look.ink(0.5)).child(t(
                "Extensions come from the Chrome Web Store. Those that need their own window or menu may not fully work here.",
            )))
            .child(div().flex().child(self.text_button("chrome-store", "Chrome Web Store", cx, |this, window, cx| this.open_url(STORE, window, cx))))
            .children(self.restart_line("settings-restart", cx).map(|line| line.pt(px(14.))))
            .children(empty)
            .children(rows)
    }
}
