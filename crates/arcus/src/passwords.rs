//! Passwords: offered under a login field, kept after a login, brought in from another browser, and their settings.
//! The file is only opened when one of these needs it, since the system may then ask for the keyring's password.

use std::{
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};

use arcus_core::{
    Id,
    language::{t, t_with},
    passwords::{self, FileKey, Imported, Known, Login, LoginReport, Passwords, Sealed},
    typed_url,
};
use gpui::{ClickEvent, Context, Div, MouseButton, PathPromptOptions, SharedString, Stateful, Window, anchored, deferred, div, img, point, prelude::*, px};

use crate::{
    assets::icon,
    browser::Browser,
    chromium::{LoginFrame, PageId},
    keyring,
    questions::Question,
    style::shadow,
};

const MOST_OFFERED: usize = 6;
const MOST_LISTED: usize = 100;
/// A login that takes longer is forgotten.
const LONGEST_LOGIN: Duration = Duration::from_secs(180);

pub enum Vault {
    Closed,
    Opening,
    Open(Passwords),
    Failed(Failure),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    NoKeyring,
    /// The file is there, but not what opens it.
    KeyLost,
    Unreadable,
}

impl Failure {
    fn message(self) -> &'static str {
        match self {
            Self::NoKeyring => "Your keyring couldn't be reached. Without it, Arcus keeps no passwords.",
            Self::KeyLost => "The key of your passwords is no longer in the keyring, so they can't be read.",
            Self::Unreadable => "The file of your passwords couldn't be read",
        }
    }
}

type Then = Box<dyn FnOnce(&mut Browser, &mut Window, &mut Context<Browser>)>;

/// The login field that has the keyboard.
pub struct Offer {
    page: PageId,
    frame: LoginFrame,
    at: Option<(f32, f32)>,
}

/// A login that was sent and may have worked.
pub struct Attempt {
    url: String,
    username: String,
    password: String,
    at: Instant,
}

impl Browser {
    fn passwords(&self) -> Option<&Passwords> {
        match &self.vault {
            Vault::Open(passwords) => Some(passwords),
            _ => None,
        }
    }

    /// Then runs `then`, whether it opened or not. Only with `create` is a key made when there is none yet.
    fn open_vault(&mut self, create: bool, then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static, window: &mut Window, cx: &mut Context<Self>) {
        // After a failure only a person tries again, or every login field would bring the keyring's question back.
        let not_now = !create && (matches!(self.vault, Vault::Failed(_)) || !self.files.passwords.exists());
        if self.passwords().is_some() || not_now {
            then(self, window, cx);
            return;
        }
        self.vault_waiting.push((create, Box::new(then)));
        if matches!(self.vault, Vault::Opening) {
            return;
        }
        self.vault = Vault::Opening;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(reading) = this.update(cx, |_, cx| keyring::read(cx)) else { return };
            let found = reading.await;
            let _ = this.update_in(cx, |this, window, cx| this.key_came(found, window, cx));
        })
        .detach();
    }

    fn key_came(&mut self, found: gpui::Result<Option<Vec<u8>>>, window: &mut Window, cx: &mut Context<Self>) {
        let file = match self.files.passwords.load::<Sealed>() {
            Ok(file) => file,
            Err(error) => {
                eprintln!("can't read the passwords: {error}");
                self.vault_is(Vault::Failed(Failure::Unreadable), window, cx);
                return;
            }
        };
        let key = match found {
            Ok(key) => key.and_then(|key| FileKey::try_from(key).ok()),
            Err(error) => {
                eprintln!("can't reach the keyring: {error}");
                self.vault_is(Vault::Failed(Failure::NoKeyring), window, cx);
                return;
            }
        };
        match (key, file) {
            (Some(key), Some(file)) => {
                let vault = Passwords::open(&file, key).map_or(Vault::Failed(Failure::KeyLost), Vault::Open);
                self.vault_is(vault, window, cx);
            }
            (Some(key), None) => self.vault_is(Vault::Open(Passwords::empty(key)), window, cx),
            (None, Some(_)) => self.vault_is(Vault::Failed(Failure::KeyLost), window, cx),
            (None, None) if self.vault_waiting.iter().any(|(create, _)| *create) => self.make_key(window, cx),
            (None, None) => self.vault_is(Vault::Closed, window, cx),
        }
    }

    fn make_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = passwords::new_key();
        let writing = keyring::write(key.to_vec(), cx);
        cx.spawn_in(window, async move |this, cx| {
            let written = writing.await;
            // Some keyrings say yes and keep nothing. Better to know before a password depends on it.
            let read = match this.update(cx, |_, cx| keyring::read(cx)) {
                Ok(reading) => reading.await,
                Err(_) => return,
            };
            let kept = written.is_ok() && matches!(&read, Ok(Some(read)) if read[..] == key[..]);
            if !kept {
                eprintln!("the keyring didn't keep the key: {:?} {:?}", written.err(), read.err());
            }
            let vault = if kept { Vault::Open(Passwords::empty(key)) } else { Vault::Failed(Failure::NoKeyring) };
            let _ = this.update_in(cx, |this, window, cx| this.vault_is(vault, window, cx));
        })
        .detach();
    }

    fn vault_is(&mut self, vault: Vault, window: &mut Window, cx: &mut Context<Self>) {
        self.vault = vault;
        for (_, then) in std::mem::take(&mut self.vault_waiting) {
            then(self, window, cx);
        }
        cx.notify();
    }

    /// Changes the passwords and writes them at once: a login is worth more than a moment.
    fn change_passwords<T>(&mut self, change: impl FnOnce(&mut Passwords) -> T, cx: &mut Context<Self>) -> Option<T> {
        let Vault::Open(passwords) = &mut self.vault else { return None };
        let changed = change(passwords);
        self.save_passwords(cx);
        cx.notify();
        Some(changed)
    }

    pub fn save_passwords(&mut self, cx: &mut Context<Self>) {
        let Vault::Open(passwords) = &mut self.vault else { return };
        if !passwords.dirty {
            return;
        }
        let saved = passwords.seal().is_some_and(|sealed| self.files.passwords.save(&sealed).inspect_err(|error| eprintln!("can't save the passwords: {error}")).is_ok());
        passwords.dirty = !saved;
        if !saved {
            self.show_toast(t("Your passwords couldn't be saved. Is the disk full?"), cx);
        }
    }

    // What pages tell

    pub fn login_reported(&mut self, page: PageId, frame: LoginFrame, report: LoginReport, window: &mut Window, cx: &mut Context<Self>) {
        match report {
            LoginReport::Field { at } => {
                if self.selected_page().is_some_and(|selected| selected.id() == page) {
                    self.offer = Some(Offer { page, frame, at });
                    self.open_vault(false, |_, _, _| (), window, cx);
                    cx.notify();
                }
            }
            LoginReport::Left => {
                if self.offer.as_ref().is_some_and(|offer| offer.page == page) {
                    self.stop_offering(cx);
                }
            }
            // The passwords there are can be used in a private window, but it adds none.
            LoginReport::Attempt { .. } | LoginReport::Settled { .. } if self.is_private => {}
            LoginReport::Attempt { mut username, password } => {
                if passwords::site_of(&frame.url).is_none() {
                    return;
                }
                // The second of two steps doesn't always show the name of the first.
                if let Some(before) = self.attempts.get(&page).filter(|before| username.is_empty() && before.at.elapsed() < LONGEST_LOGIN && passwords::same_site(&before.url, &frame.url)) {
                    username.clone_from(&before.username);
                }
                self.attempts.insert(page, Attempt { url: frame.url, username, password, at: Instant::now() });
            }
            LoginReport::Settled { form } => {
                let host = typed_url::host(&frame.url);
                let Some(attempt) = self.attempts.get(&page).filter(|attempt| !attempt.password.is_empty()) else { return };
                // Not from an ad's frame.
                if !frame.is_main && typed_url::host(&attempt.url) != host {
                    return;
                }
                let Some(attempt) = self.attempts.remove(&page) else { return };
                // Asked for a password again: it was a wrong one.
                if !form && attempt.at.elapsed() < LONGEST_LOGIN {
                    self.open_vault(false, move |this, window, cx| this.ask_keep_password(page, attempt, window, cx), window, cx);
                }
            }
        }
    }

    pub fn stop_offering(&mut self, cx: &mut Context<Self>) {
        if self.offer.take().is_some() {
            cx.notify();
        }
    }

    fn ask_keep_password(&mut self, page: PageId, attempt: Attempt, window: &mut Window, cx: &mut Context<Self>) {
        let Attempt { url, username, password, .. } = attempt;
        // Its tab may have closed meanwhile. And without a way to keep it, there is nothing to ask.
        let (Some(host), Some(_)) = (typed_url::display_host(&url), self.page(page)) else { return };
        let known = match &self.vault {
            Vault::Open(passwords) => passwords.know(&url, &username, &password),
            Vault::Closed => Known::New,
            Vault::Opening | Vault::Failed(_) => return,
        };
        let declined = (host.clone(), username.clone());
        if known == Known::Same || self.declined.contains(&declined) {
            return;
        }
        let title = match (known, username.is_empty()) {
            (Known::OtherPassword, false) => t_with("Update the password of {} on {what}?", &username).replace("{what}", &host),
            (Known::OtherPassword, true) => t_with("Update the password for {}?", &host),
            (_, false) => t_with("Save the password of {} on {what}?", &username).replace("{what}", &host),
            (_, true) => t_with("Save the password for {}?", &host),
        };
        let yes = if known == Known::OtherPassword { "Update" } else { "Save" };
        let keep = move |this: &mut Self, yes: bool, window: &mut Window, cx: &mut Context<Self>| {
            if !yes {
                // Until the next start.
                this.declined.insert(declined);
                return;
            }
            let keep = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| match this.vault {
                Vault::Failed(failure) => this.show_toast(t(failure.message()), cx),
                _ => {
                    this.change_passwords(|passwords| passwords.keep(&url, &username, &password), cx);
                    if this.passwords().is_some_and(|passwords| !passwords.dirty) {
                        this.show_toast(t("Password saved"), cx);
                    }
                }
            };
            this.open_vault(true, keep, window, cx);
        };
        let site = typed_url::host(&format!("https://{host}"));
        let question = Question::new(title, String::new(), yes, keep, cx).or("Not Now").on_page(page, site).about_password();
        // A newer one takes the place of one left unanswered.
        self.forget_questions(|question| question.is_from(page) && question.is(crate::chromium::AskKind::Password), window, cx);
        self.ask(question, window, cx);
    }

    fn fill_login(&mut self, id: Id, cx: &mut Context<Self>) {
        let Some(offer) = self.offer.take() else { return };
        cx.notify();
        let (Some(login), Some(page), Some(site)) = (self.passwords().and_then(|passwords| passwords.get(id)), self.page(offer.page), passwords::site_of(&offer.frame.url)) else { return };
        page.fill_login(&offer.frame.name, &site, &login.username, &login.password);
    }

    // Import

    fn pick_passwords(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
        cx.spawn_in(window, async move |this, cx| {
            let Some(file) = chosen.await.ok().and_then(Result::ok).flatten().and_then(|files| files.into_iter().next()) else { return };
            let _ = this.update_in(cx, |this, window, cx| this.open_vault(true, move |this, window, cx| this.import_passwords(file, window, cx), window, cx));
        })
        .detach();
    }

    fn import_passwords(&mut self, file: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if let Vault::Failed(failure) = self.vault {
            self.show_toast(t(failure.message()), cx);
            return;
        }
        let text = fs::read(&file).ok().and_then(|bytes| String::from_utf8(bytes).ok());
        let imported = text.and_then(|text| self.change_passwords(|passwords| passwords.import(&text), cx).flatten());
        let Some(Imported { added, kept, skipped }) = imported else {
            self.show_toast(t("No passwords could be read from this file"), cx);
            return;
        };
        // The file is all there is of them until they are written.
        if self.passwords().is_none_or(|passwords| passwords.dirty) {
            return;
        }
        let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let mut detail = vec![t_with("{} passwords imported.", &added.to_string())];
        if kept > 0 {
            detail.push(t_with("{} were here already with another password, which stays.", &kept.to_string()));
        }
        if skipped > 0 {
            detail.push(t_with("{} lines had no website or no password.", &skipped.to_string()));
        }
        detail.push(String::new());
        detail.push(t_with("{} holds them in plain text: anyone who opens it can read them.", &name));
        let delete = move |this: &mut Self, yes: bool, _: &mut Window, cx: &mut Context<Self>| {
            if yes {
                let said = match fs::remove_file(&file) {
                    Ok(()) => "The exported file is deleted",
                    Err(error) => {
                        eprintln!("can't delete {}: {error}", file.display());
                        "The file couldn't be deleted"
                    }
                };
                this.show_toast(t(said), cx);
            }
        };
        let question = Question::new(t("Delete the exported file?").to_owned(), detail.join("\n"), "Delete File", delete, cx).or("Keep").destroys();
        self.ask(question, window, cx);
    }

    // The settings

    /// Their page has just come in front.
    pub fn start_passwords(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.password_field.update(cx, |field, cx| field.start("", t("Search your passwords"), window, cx));
        self.password_shown = None;
        self.open_vault(false, |_, _, _| (), window, cx);
    }

    fn ask_delete_password(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        let Some(login) = self.passwords().and_then(|passwords| passwords.get(id)) else { return };
        let detail = if login.username.is_empty() { login.host().to_owned() } else { format!("{}\n{}", login.host(), login.username) };
        let delete = move |this: &mut Self, yes: bool, _: &mut Window, cx: &mut Context<Self>| {
            if yes {
                this.change_passwords(|passwords| passwords.remove(id), cx);
            }
        };
        let question = Question::new(t("Delete this password?").to_owned(), detail, "Delete", delete, cx).destroys();
        self.ask(question, window, cx);
    }

    /// The file is of no use without its key. It is set aside all the same.
    fn ask_start_over(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let start = |this: &mut Self, yes: bool, window: &mut Window, cx: &mut Context<Self>| {
            if !yes {
                return;
            }
            if let Err(error) = this.files.passwords.set_aside() {
                eprintln!("can't set the passwords aside: {error}");
                this.show_toast(t(Failure::Unreadable.message()), cx);
                return;
            }
            this.vault = Vault::Closed;
            this.open_vault(true, |_, _, _| (), window, cx);
        };
        let detail = t("The unreadable file stays in Arcus's folder, under another name.").to_owned();
        let question = Question::new(t("Start over without these passwords?").to_owned(), detail, "Start Over", start, cx).destroys();
        self.ask(question, window, cx);
    }

    // Drawing

    fn site_picture(&self, login: &Login) -> gpui::AnyElement {
        match typed_url::host(&login.site).and_then(|host| self.favicons.get(&host)) {
            Some(picture) => img(picture).size(px(16.)).flex_none().into_any_element(),
            None => icon("key").flex_none().text_color(self.look.ink(0.5)).into_any_element(),
        }
    }

    /// Under the login field that has the keyboard.
    pub fn render_offer(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let offer = self.offer.as_ref()?;
        let page = self.selected_page().filter(|page| page.id() == offer.page)?;
        if self.front_question().is_some() || self.menu.is_some() || self.command_bar.is_some() {
            return None;
        }
        let logins = self.passwords()?.matching(&offer.frame.url);
        if logins.is_empty() {
            return None;
        }
        let look = self.look;
        let here = typed_url::display_host(&offer.frame.url).unwrap_or_default();
        let rows: Vec<_> = logins
            .into_iter()
            .take(MOST_OFFERED)
            .map(|login| {
                let id = login.id;
                let name = if login.username.is_empty() { t("No username").to_owned() } else { login.username.clone() };
                // From another part of the same site.
                let elsewhere = (login.host() != here).then(|| div().truncate().text_size(px(11.)).text_color(look.ink(0.5)).child(SharedString::from(login.host().to_owned())));
                div()
                    .id(SharedString::from(format!("offer-{id}")))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(px(7.))
                    .hover(move |style| style.bg(look.ink(0.08)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.fill_login(id, cx)))
                    .child(self.site_picture(login))
                    .child(div().flex_1().min_w_0().flex().flex_col().child(div().truncate().child(SharedString::from(name))).children(elsewhere))
            })
            .collect();
        let zoom = page.zoom() as f32;
        // In a frame of another site there is no telling where the field is: then at the top of the page.
        let (x, y) = offer.at.map_or((16., 12.), |(x, y)| (x * zoom, y * zoom + 4.));
        let at = self.page_view.read(cx).position_in_window(x, y);
        let card = div()
            .id("offer")
            .occlude()
            .w(px(270.))
            .p(px(5.))
            .rounded(px(10.))
            .bg(look.panel())
            .border_1()
            .border_color(look.border())
            .shadow(shadow(6., 20., 0.22))
            .text_size(px(13.))
            .text_color(look.ink(0.9))
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                // The keyboard stays in the field, which is how the page knows what to fill.
                window.prevent_default();
                cx.stop_propagation();
            })
            .children(rows);
        Some(deferred(anchored().position(point(at.x, at.y)).snap_to_window_with_margin(px(8.)).child(card)).with_priority(1))
    }

    pub fn render_passwords(&self, cx: &mut Context<Self>) -> Div {
        let look = self.look;
        let import = div()
            .flex()
            .items_center()
            .gap(px(20.))
            .py(px(14.))
            .border_b_1()
            .border_color(look.ink(0.07))
            .child(
                div().flex_1().min_w_0().flex().flex_col().gap(px(3.)).child(t("Import passwords")).child(
                    div()
                        .text_size(px(12.))
                        .text_color(look.ink(0.5))
                        .child(t("In your other browser or password manager, export them to a CSV file. Then choose that file here.")),
                ),
            )
            .child(self.text_button("import-passwords", "Choose a File…", cx, |this, window, cx| this.pick_passwords(window, cx)));
        let page = div()
            .child(div().pb(px(4.)).text_size(px(12.)).text_color(look.ink(0.5)).child(t("Encrypted on this computer. The key is in your system's keyring.")))
            .child(import);
        let said = |text: &'static str| div().py(px(20.)).text_color(look.ink(0.5)).child(t(text));
        let passwords = match &self.vault {
            Vault::Opening => return page.child(said("Opening the keyring…")),
            Vault::Failed(failure) => {
                let again = self.text_button("passwords-again", "Try Again", cx, |this, window, cx| this.open_vault(true, |_, _, _| (), window, cx));
                let over = (*failure == Failure::KeyLost).then(|| self.text_button("passwords-over", "Start Over…", cx, |this, window, cx| this.ask_start_over(window, cx)));
                return page.child(said(failure.message())).child(div().flex().gap(px(8.)).child(again).children(over));
            }
            Vault::Open(passwords) if !passwords.is_empty() => passwords,
            Vault::Closed | Vault::Open(_) => return page.child(said("No passwords yet")),
        };
        let found = passwords.search(self.password_field.read(cx).text());
        let more = found.len().saturating_sub(MOST_LISTED);
        let none = found.is_empty().then(|| said("No password matches"));
        let rows: Vec<_> = found.into_iter().take(MOST_LISTED).map(|login| self.render_password(login, cx)).collect();
        page.child(div().py(px(14.)).child(self.field(&self.password_field, 260., cx)))
            .children(none)
            .children(rows)
            .when(more > 0, |page| page.child(div().py(px(12.)).text_size(px(12.)).text_color(look.ink(0.5)).child(t_with("{} more. Search to find them.", &more.to_string()))))
    }

    fn render_password(&self, login: &Login, cx: &mut Context<Self>) -> Stateful<Div> {
        let look = self.look;
        let id = login.id;
        let shown = self.password_shown == Some(id);
        let name = if login.username.is_empty() { t("No username").to_owned() } else { login.username.clone() };
        let button = |what: &str| SharedString::from(format!("password-{what}-{id}"));
        let show = self.icon_button(button("show"), "eye", if shown { "Hide Password" } else { "Show Password" }, cx, move |this, _, cx| {
            this.password_shown = (this.password_shown != Some(id)).then_some(id);
            cx.notify();
        });
        let copy = self.icon_button(button("copy"), "copy", "Copy Password", cx, move |this, _, cx| {
            if let Some(password) = this.passwords().and_then(|passwords| passwords.get(id)).map(|login| login.password.clone()) {
                this.copy_text(password, "Copied the password", cx);
            }
        });
        let delete = self.icon_button(button("delete"), "close", "Delete Password", cx, move |this, window, cx| this.ask_delete_password(id, window, cx));
        div()
            .id(button("row"))
            .flex()
            .items_center()
            .gap(px(12.))
            .py(px(8.))
            .border_b_1()
            .border_color(look.ink(0.05))
            .child(self.site_picture(login))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().truncate().child(SharedString::from(login.host().to_owned())))
                    .child(div().truncate().text_size(px(12.)).text_color(look.ink(0.5)).child(SharedString::from(name)))
                    .when(shown, |words| words.child(div().text_size(px(13.)).child(SharedString::from(login.password.clone())))),
            )
            .child(div().flex_none().flex().gap(px(2.)).child(show).child(copy).child(delete))
    }
}

/// What waits for the vault, and whether it needs one made.
pub type Waiting = Vec<(bool, Then)>;
