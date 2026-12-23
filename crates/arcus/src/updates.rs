//! The card that offers a new version of Arcus, downloads it and puts it in place. GitHub is asked once, at each start.

use std::{
    io,
    path::{Path, PathBuf},
    process::Command,
};

use arcus_core::{
    actions::Action,
    language::{t, t_with},
    paths::Paths,
    updates::{self, Failure, Incoming, Installed, Release, Version},
};
use futures::{
    StreamExt,
    channel::{mpsc::unbounded, oneshot},
};
use gpui::{Animation, AnimationExt, AnyElement, AsyncWindowContext, ClickEvent, Context, FontWeight, SharedString, Task, WeakEntity, Window, div, ease_out_quint, img, prelude::*, px, relative};

use crate::{RESTARTED_FROM, browser::Browser, chromium::Part, questions::APPEAR_TIME, settings::LOGO, style::shadow};

enum Stage {
    Offered,
    /// How much is here, out of 100.
    Fetching(u8),
    Preparing,
    /// With its file.
    Ready(PathBuf),
    Failed(Failure),
}

pub struct Update {
    release: Release,
    stage: Stage,
    /// Dropping it stops the download.
    work: Option<Task<()>>,
}

fn cache_folder() -> Option<PathBuf> {
    Some(Paths::from_environment()?.cache)
}

impl Browser {
    /// Also cleans up after the update before.
    pub fn check_for_updates(&self, window: &mut Window, cx: &mut Context<Self>) {
        let current = Version::current();
        let cleaned = cx.background_executor().spawn(async move {
            if let Some(installed) = Installed::find() {
                installed.forget_old();
            }
            if let Some(cache) = cache_folder() {
                updates::forget_packages(&cache, current);
            }
        });

        let (sender, answer) = oneshot::channel();
        self.engine.fetch(updates::LATEST, move |answer| {
            let _ = sender.send(answer);
        });
        cx.spawn_in(window, async move |this, cx| {
            // First, or it could take away what a new update is making.
            cleaned.await;
            // Without a connection there is nothing to say: the next start asks again.
            let Some(release) = answer.await.ok().flatten().and_then(|answer| updates::newer(&answer, current)) else { return };
            let _ = this.update(cx, |this, cx| {
                this.update = Some(Update { release, stage: Stage::Offered, work: None });
                cx.notify();
            });
        })
        .detach();
    }

    fn set_update_stage(&mut self, stage: Stage, cx: &mut Context<Self>) {
        if let Some(update) = &mut self.update {
            update.stage = stage;
            cx.notify();
        }
    }

    fn start_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(update) = &mut self.update else { return };
        // An Arcus that came another way, or that runs from its source, is updated by hand.
        let (true, Some(installed), Some(cache)) = (update.release.package.is_some(), Installed::find(), cache_folder()) else {
            self.update = None;
            self.open_url(updates::PAGE, window, cx);
            return;
        };
        let release = update.release.clone();
        update.stage = Stage::Fetching(0);
        update.work = Some(cx.spawn_in(window, async move |this, cx| {
            let stage = match get(&this, cx, release, installed, cache).await {
                Ok(package) => Stage::Ready(package),
                Err(failure) => Stage::Failed(failure),
            };
            let _ = this.update(cx, |this, cx| this.set_update_stage(stage, cx));
        }));
        cx.notify();
    }

    fn finish_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Update { stage: Stage::Ready(package), .. }) = &self.update else { return };
        let switched = Installed::find().ok_or(io::ErrorKind::NotFound.into()).and_then(|installed| switch(&installed, package));
        match switched {
            Ok(()) => self.run(Action::Quit, window, cx),
            Err(error) => self.set_update_stage(Stage::Failed(error.into()), cx),
        }
    }

    fn dismiss_update(&mut self, cx: &mut Context<Self>) {
        self.update = None;
        cx.notify();
    }

    pub fn render_update(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        // Not over a video.
        let update = self.update.as_ref().filter(|_| !self.page_view.read(cx).fullscreen)?;
        let look = self.look;
        let (title, detail) = match &update.stage {
            Stage::Offered => {
                let versions = t_with("Arcus {} is out. You have {what}.", &update.release.version.to_string());
                ("New update available", Some(versions.replace("{what}", &Version::current().to_string())))
            }
            Stage::Fetching(_) => ("Downloading the update", None),
            Stage::Preparing => ("Getting the update ready", None),
            Stage::Ready(_) => ("The update is ready", Some(t("Arcus restarts and your tabs come back.").to_owned())),
            Stage::Failed(failure) => ("The update didn't work", Some(t(failure.message()).to_owned())),
        };
        let progress = match update.stage {
            Stage::Fetching(percent) => Some(percent),
            Stage::Preparing => Some(100),
            _ => None,
        };
        let (no, yes) = match update.stage {
            Stage::Offered => ("Dismiss", Some("Update")),
            Stage::Fetching(_) | Stage::Preparing => ("Cancel", None),
            Stage::Ready(_) => ("Later", Some("Restart")),
            Stage::Failed(_) => ("Dismiss", Some("Try Again")),
        };
        let no = self.card_button("dismiss-update", t(no).into(), false, false).flex_1().on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.dismiss_update(cx)));
        let yes = yes.map(|yes| {
            self.card_button("update", t(yes).into(), true, false).flex_1().on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                if matches!(this.update, Some(Update { stage: Stage::Ready(_), .. })) {
                    this.finish_update(window, cx);
                } else {
                    this.start_update(window, cx);
                }
            }))
        });
        let words = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(3.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(t(title)))
            .children(detail.map(|detail| div().text_size(px(12.)).text_color(look.ink(0.65)).child(SharedString::from(detail))));
        let card = self
            .card("update-card", 330.)
            .relative()
            .p(px(14.))
            .gap(px(12.))
            .shadow(shadow(6., 20., 0.26))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(img(LOGO.clone()).size(px(32.)).flex_none())
                    .child(words)
                    .children(progress.map(|percent| div().flex_none().text_size(px(12.)).text_color(look.ink(0.6)).child(SharedString::from(format!("{percent}%"))))),
            )
            .children(progress.map(|percent| {
                let done = div().h_full().rounded_full().w(relative(f32::from(percent) / 100.)).bg(look.ink(0.7));
                div().h(px(4.)).w_full().rounded_full().bg(look.ink(0.1)).child(done)
            }))
            .child(div().flex().gap(px(8.)).child(no).children(yes))
            .with_animation("update-in", Animation::new(APPEAR_TIME).with_easing(ease_out_quint()), |card, done| card.opacity(done).left(px(24. * (1. - done))));
        Some(card.into_any_element())
    }
}

/// Downloads what isn't here yet and gets it ready. Gives the release's file.
async fn get(this: &WeakEntity<Browser>, cx: &mut AsyncWindowContext, release: Release, installed: Installed, cache: PathBuf) -> Result<PathBuf, Failure> {
    let Release { version, package: Some(package) } = release else { return Err(Failure::Download) };
    let kept = {
        let (cache, package) = (cache.clone(), package.clone());
        cx.background_executor().spawn(async move { updates::kept(&cache, version, &package) }).await
    };
    let file = match kept {
        Some(file) => file,
        None => {
            let (sender, mut parts) = unbounded();
            let url = package.url.clone();
            // Chromium stops once nothing listens any more.
            this.update(cx, |this, _| this.engine.fetch_parts(&url, move |part| sender.unbounded_send(part).is_ok())).map_err(|_| Failure::Download)?;
            let (tell, mut told) = unbounded();
            let writing = cx.background_executor().spawn(async move {
                let mut incoming = Incoming::create(&cache, version, package)?;
                let mut last = 0;
                while let Some(part) = parts.next().await {
                    match part {
                        Part::Bytes(bytes) => {
                            let percent = incoming.add(&bytes)?;
                            if percent != last {
                                last = percent;
                                let _ = tell.unbounded_send(percent);
                            }
                        }
                        Part::End(true) => return incoming.finish(),
                        Part::End(false) => break,
                    }
                }
                Err(Failure::Download)
            });
            while let Some(percent) = told.next().await {
                let _ = this.update(cx, |this, cx| this.set_update_stage(Stage::Fetching(percent), cx));
            }
            writing.await?
        }
    };
    let _ = this.update(cx, |this, cx| this.set_update_stage(Stage::Preparing, cx));
    cx.background_executor().spawn(async move { installed.prepare(&file).map(|()| file) }).await
}

/// Starts the new version, which waits for this one to be gone.
#[cfg(not(target_os = "windows"))]
fn switch(installed: &Installed, _: &Path) -> io::Result<()> {
    let program = installed.replace()?;
    let started = Command::new(program).env(RESTARTED_FROM, std::process::id().to_string()).env_remove(updates::PRETEND).spawn();
    if let Err(error) = started {
        installed.put_back()?;
        return Err(error);
    }
    Ok(())
}

/// Starts the installer, which waits for Arcus to be gone and starts the new one.
#[cfg(target_os = "windows")]
fn switch(_: &Installed, setup: &Path) -> io::Result<()> {
    Command::new(setup).arg("/UPDATE").env_remove(RESTARTED_FROM).env_remove(updates::PRETEND).spawn().map(|_| ())
}
