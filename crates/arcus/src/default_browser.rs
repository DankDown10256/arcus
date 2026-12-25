//! Which browser the system opens links with. Arcus never asks to be it: there is only a button in the settings.

use arcus_core::{
    internal::{InternalPage, SettingsPage},
    language::t,
};
use gpui::{Context, Div, Window, div, prelude::*, px};

use crate::{browser::Browser, settings::setting};

impl Browser {
    /// Looks again when its setting is in front: it can be changed outside of Arcus.
    pub fn check_default_browser(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.internal_page() != Some(InternalPage::Settings(SettingsPage::General)) {
            return;
        }
        let looking = cx.background_executor().spawn(async { system::is_default() });
        cx.spawn_in(window, async move |this, cx| {
            let is_default = looking.await;
            let _ = this.update(cx, |this, cx| {
                this.is_default_browser = Some(is_default);
                cx.notify();
            });
        })
        .detach();
    }

    fn make_default_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let making = cx.background_executor().spawn(async { system::make_default() });
        cx.spawn_in(window, async move |this, cx| {
            let made = making.await;
            let _ = this.update_in(cx, |this, window, cx| match made {
                Ok(()) => {
                    if let Some(page) = system::CONFIRM {
                        cx.open_url(page);
                    }
                    this.check_default_browser(window, cx);
                }
                Err(why) => this.show_toast(t(why), cx),
            });
        })
        .detach();
    }

    pub fn render_default_browser(&self, cx: &mut Context<Self>) -> Div {
        let look = self.look;
        let control = match self.is_default_browser {
            // Known in an instant.
            None => div(),
            Some(true) => div().text_size(px(13.)).text_color(look.ink(0.55)).child(t("Arcus is the default")),
            Some(false) => div().child(self.text_button("default-browser", "Make Default", cx, |this, window, cx| this.make_default_browser(window, cx))),
        };
        setting(look, "Default browser", system::DETAIL, control)
    }
}

#[cfg(not(target_os = "windows"))]
mod system {
    use std::{
        env, fs,
        path::PathBuf,
        process::{Command, Stdio},
    };

    use arcus_core::desktop_entry;

    pub const DETAIL: &str = "Opens the links you click in other apps.";
    pub const CONFIRM: Option<&str> = None;

    const ENTRY: &str = "arcus.desktop";
    const LINKS: [&str; 2] = ["x-scheme-handler/http", "x-scheme-handler/https"];

    pub fn is_default() -> bool {
        // With an entry to repair, the system can name Arcus and still not start it.
        to_repair().is_none() && LINKS.iter().all(|kind| {
            let answer = Command::new("xdg-mime").args(["query", "default", kind]).stderr(Stdio::null()).output();
            answer.is_ok_and(|answer| String::from_utf8_lossy(&answer.stdout).trim() == ENTRY)
        })
    }

    pub fn make_default() -> Result<(), &'static str> {
        if !has_entry() {
            return Err("Install Arcus first: it isn't in the applications menu");
        }
        if let Some((entry, text)) = to_repair()
            && let Err(error) = fs::write(&entry, text)
        {
            eprintln!("can't repair {}: {error}", entry.display());
        }
        // It knows what each desktop needs. It refuses when `BROWSER` is set, which only some programs read.
        let _ = Command::new("xdg-settings").args(["set", "default-web-browser", ENTRY]).env_remove("BROWSER").status();
        if !is_default() {
            let _ = Command::new("xdg-mime").args(["default", ENTRY]).args(LINKS).status();
        }
        if is_default() { Ok(()) } else { Err("The default browser couldn't be changed") }
    }

    /// This user's entry and what it should be, if Arcus 1.9.1 or older was installed with one that xdg-utils can't read.
    fn to_repair() -> Option<(PathBuf, String)> {
        let entry = dirs::data_dir()?.join("applications").join(ENTRY);
        let text = desktop_entry::repaired(&fs::read_to_string(&entry).ok()?)?;
        Some((entry, text))
    }

    /// The system only knows a program by its entry.
    fn has_entry() -> bool {
        let shared = env::var("XDG_DATA_DIRS").ok().filter(|folders| !folders.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
        dirs::data_dir().into_iter().chain(shared.split(':').map(PathBuf::from)).any(|folder| folder.join("applications").join(ENTRY).exists())
    }
}

#[cfg(target_os = "windows")]
mod system {
    use std::{env, io, ptr};

    use windows_sys::{
        Win32::{
            System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW},
            UI::Shell::{ASSOCF_IS_PROTOCOL, ASSOCSTR_PROGID, AssocQueryStringW, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify},
        },
        core::w,
    };

    pub const DETAIL: &str = "Opens the links you click in other apps. Windows has you confirm it in its settings.";
    /// Windows lets only the person choose, on this page. Before Windows 11 it opens on the list of all apps.
    pub const CONFIRM: Option<&str> = Some("ms-settings:defaultapps?registeredAppUser=Arcus");

    /// What Windows calls the links and pages that Arcus opens. The installer removes these keys, by the same names.
    const KIND: &str = "ArcusHTML";
    const KIND_KEY: &str = r"Software\Classes\ArcusHTML";
    const BROWSER_KEY: &str = r"Software\Clients\StartMenuInternet\Arcus";

    pub fn is_default() -> bool {
        [w!("http"), w!("https")].into_iter().all(|scheme| {
            let mut kind = [0u16; 128];
            let mut length = kind.len() as u32;
            // SAFETY: the texts end with a zero, and `length` is the buffer's.
            let found = unsafe { AssocQueryStringW(ASSOCF_IS_PROTOCOL, ASSOCSTR_PROGID, scheme, ptr::null(), kind.as_mut_ptr(), &mut length) };
            found == 0 && String::from_utf16_lossy(&kind).trim_end_matches('\0') == KIND
        })
    }

    /// Only makes Arcus one of the browsers to choose from. Not done before it is asked for: Windows can announce a
    /// new browser by itself.
    pub fn make_default() -> Result<(), &'static str> {
        register().map_err(|error| {
            eprintln!("can't register Arcus as a browser: {error}");
            "The default browser couldn't be changed"
        })
    }

    fn register() -> io::Result<()> {
        let program = env::current_exe()?.display().to_string();
        let (icon, open, start) = (format!("{program},0"), format!("\"{program}\" \"%1\""), format!("\"{program}\""));
        let capabilities = format!(r"{BROWSER_KEY}\Capabilities");
        let (links, files) = (format!(r"{capabilities}\URLAssociations"), format!(r"{capabilities}\FileAssociations"));

        set(KIND_KEY, "", "Arcus")?;
        set(KIND_KEY, "URL Protocol", "")?;
        set(&format!(r"{KIND_KEY}\DefaultIcon"), "", &icon)?;
        set(&format!(r"{KIND_KEY}\shell\open\command"), "", &open)?;

        set(BROWSER_KEY, "", "Arcus")?;
        set(&format!(r"{BROWSER_KEY}\DefaultIcon"), "", &icon)?;
        set(&format!(r"{BROWSER_KEY}\shell\open\command"), "", &start)?;
        set(&capabilities, "ApplicationName", "Arcus")?;
        set(&capabilities, "ApplicationIcon", &icon)?;
        set(&capabilities, "ApplicationDescription", "Browse the web from a sidebar of spaces")?;
        set(&format!(r"{capabilities}\Startmenu"), "StartMenuInternet", "Arcus")?;
        for scheme in ["http", "https"] {
            set(&links, scheme, KIND)?;
        }
        for extension in [".htm", ".html", ".xhtml"] {
            set(&files, extension, KIND)?;
        }
        set(r"Software\RegisteredApplications", "Arcus", &capabilities)?;
        // SAFETY: this event has nothing else to say.
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, ptr::null(), ptr::null()) };
        Ok(())
    }

    /// A text of this user's registry. Without a name, it is the key's own.
    fn set(key: &str, name: &str, value: &str) -> io::Result<()> {
        let [key, name, value] = [key, name, value].map(|text| text.encode_utf16().chain([0]).collect::<Vec<u16>>());
        // SAFETY: the texts end with a zero, and the size is the value's, in bytes.
        let error = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, value.as_ptr().cast(), (value.len() * 2) as u32) };
        if error == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(error as i32)) }
    }
}
