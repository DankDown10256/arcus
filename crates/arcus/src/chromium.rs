//! Chromium, through CEF, with no window of its own: it paints each page into memory and `PageView` draws it.
//!
//! CEF runs on its own threads. Its handlers never touch the interface, they send an `Event`, and a `Page` can be
//! told what to do from the interface's thread. No lock here is held during a call into CEF, which may call back.

use std::{
    cell::RefCell,
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, LazyLock, Mutex, MutexGuard, Weak,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc::{SyncSender, sync_channel},
    },
    time::{Duration, Instant},
};

use arcus_core::{
    Id,
    downloads::{self, DownloadState, Progress},
    extensions::StoreRequest,
    language::{t, t_with},
    passwords::LoginReport,
    paths::Paths,
    permissions::{Answer, Permission},
    typed_url,
};
use cef::*;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use gpui::{CursorStyle, Keystroke, RenderImage};
use image::RgbaImage;

use crate::keys;

const WHITE: u32 = 0xFFFF_FFFF;
const FAVICON_SIZE: u32 = 64;
const PRECISE_SCROLL: u32 = 1 << 14;
const FRAME_RATE: i32 = 60;
/// How many frames in a row the window can leave before Chromium slows down: it is minimized or covered.
const MOST_UNSEEN: u32 = 30;
/// How much smaller each side of the picture kept of a page in eco is.
pub const PREVIEW: u32 = 4;

/// Browsers Chromium still has open. It can only shut down once they are gone.
static OPEN: AtomicUsize = AtomicUsize::new(0);

pub enum Event {
    Page(PageId, PageEvent),
    /// With the page it comes from, and Chromium's number for it, which another profile can use again.
    Download(PageId, u32, DownloadEvent),
    /// Arcus was started again: what its command line named.
    Relaunched(Vec<String>),
}

pub enum PageEvent {
    /// New pixels are ready in `Page::frames`.
    Painted,
    Title(String),
    Url(String),
    Loading { loading: bool, back: bool, forward: bool },
    Progress(f64),
    /// The main page arrived: it counts as a visit.
    Loaded(String),
    Failed(String),
    Favicon { host: String, png: Vec<u8> },
    /// A link asked for a tab of its own (Ctrl+click, middle click).
    OpenTab { url: String, background: bool },
    /// `window.open` or `target=_blank`: the page is made, tied to its opener, and needs a tab.
    Popup { page: Page, url: String, background: bool },
    /// A link for another program, such as mailto:.
    External(String),
    Ask(Ask),
    /// Chromium goes by the answer from then on, for this origin. Without permissions, it asks each time.
    AskPermission { ask: Ask, origin: String, permissions: Vec<Permission> },
    /// The page no longer waits for an answer to these.
    AskOver(AskKind),
    /// The Chrome Web Store wants an extension added, removed or switched. Its page waits for the answer.
    Store(StoreRequest, StoreAnswer),
    Login(LoginFrame, LoginReport),
    PickFiles(FilePick),
    Menu(PageMenu),
    /// What `Page::copy_image` asked for. None when Chromium couldn't read it.
    Image(Option<CopiedImage>),
    /// The page copied something by itself, such as with a "Copy" button. An image is a data: address, for
    /// `Page::copy_image`.
    TextCopied(String),
    ImageCopied(String),
    Cursor(CursorStyle),
    Fullscreen(bool),
    /// It started playing sound, or has been silent for two seconds. A muted page still counts as playing.
    Sound(bool),
    /// How many matches the find bar's text has.
    Matches(u32),
    Closed,
    Crashed,
}

pub enum DownloadEvent {
    Started { url: String, path: PathBuf, total: Option<u64> },
    Updated(Progress),
}

/// A question from a page. Dropped unanswered, it is a no.
pub struct Ask {
    pub kind: AskKind,
    /// The host that asks.
    pub site: Option<String>,
    pub title: String,
    pub detail: String,
    pub yes: &'static str,
    /// None leaves one button, for an alert.
    pub no: Option<&'static str>,
    pub fields: Vec<AskField>,
    /// Given what was typed in each field, or None for a no.
    pub answer: Box<dyn FnOnce(Option<Vec<String>>) + Send>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AskKind {
    /// From a script: `alert`, `confirm`, `prompt`, or on the way out of the page.
    Dialog,
    /// With Chromium's number for it, which the camera and the microphone don't have.
    Permission(Option<u64>),
    /// Arcus's own, about keeping a password.
    Password,
    Other,
}

/// The part of a page that has a login field.
pub struct LoginFrame {
    /// Chromium's name for it.
    pub name: String,
    pub url: String,
    pub is_main: bool,
}

/// Dropped, it is a no.
pub struct StoreAnswer(Option<JsdialogCallback>);

impl StoreAnswer {
    pub fn yes(mut self) {
        if let Some(callback) = self.0.take() {
            callback.cont(1, Some(&CefString::from("true")));
        }
    }
}

impl Drop for StoreAnswer {
    fn drop(&mut self) {
        if let Some(callback) = self.0.take() {
            callback.cont(0, None);
        }
    }
}

pub struct AskField {
    pub label: &'static str,
    pub text: String,
    /// Shown as dots.
    pub secret: bool,
}

pub struct FilePick {
    pub save_as: Option<String>,
    pub folders: bool,
    pub multiple: bool,
    pub answer: Box<dyn FnOnce(Option<Vec<PathBuf>>) + Send>,
}

pub struct PageMenu {
    pub x: f32,
    pub y: f32,
    pub link: Option<String>,
    /// The address of the image under the mouse.
    pub image: Option<String>,
    pub selection: String,
    pub editable: bool,
}

/// Four bytes a pixel: red, green, blue, and how opaque it is.
pub struct CopiedImage {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

pub enum Start {
    Ready(Engine, UnboundedReceiver<Event>),
    /// Another Arcus has this data folder. It was told about this launch.
    AlreadyRunning,
    Failed,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn owned(text: &CefStringUserfree) -> String {
    CefString::from(text).to_string()
}

fn given(text: Option<&CefString>) -> String {
    text.map(ToString::to_string).unwrap_or_default()
}

/// What CEF's own program made to lock its helpers in, on Windows. Null when it isn't what started Arcus, and on Linux,
/// where Chromium does it alone.
pub type Sandbox = *mut u8;

/// Chromium starts this same program again for its helpers. An exit code means this process was one and is done.
pub fn ran_as_helper(sandbox: Sandbox) -> Option<i32> {
    // Every CEF call after this one speaks the version this binding was made for.
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    let arguments = args::Args::new();
    let mut app = Process::new(None, false, String::new());
    let code = execute_process(Some(arguments.as_main_args()), Some(&mut app), sandbox);
    (code >= 0).then_some(code)
}

pub fn version() -> String {
    format!("{}.{}.{}.{}", sys::CHROME_VERSION_MAJOR, sys::CHROME_VERSION_MINOR, sys::CHROME_VERSION_BUILD, sys::CHROME_VERSION_PATCH)
}

/// Waits for the pages to end, then stops Chromium. It has to run on the thread that started it.
pub fn shut_down() {
    let limit = Instant::now() + Duration::from_secs(5);
    while OPEN.load(Ordering::SeqCst) > 0 && Instant::now() < limit {
        std::thread::sleep(Duration::from_millis(10));
    }
    if OPEN.load(Ordering::SeqCst) == 0 {
        shutdown();
    } else {
        eprintln!("some pages didn't close in time, Chromium is left to end with the program");
    }
}

pub struct Engine {
    events: UnboundedSender<Event>,
    profiles: PathBuf,
    contexts: RefCell<HashMap<Id, RequestContext>>,
    accepted_languages: String,
    /// Its pages share a profile that is only in memory, whatever the one they ask for.
    is_private: bool,
}

impl Engine {
    /// For a private window: the same Chromium, with cookies of its own that go with the window. What its pages tell
    /// comes to that window only.
    pub fn private(&self) -> (Engine, UnboundedReceiver<Event>) {
        let (events, received) = unbounded();
        let (profiles, accepted_languages) = (self.profiles.clone(), self.accepted_languages.clone());
        (Engine { events, profiles, contexts: RefCell::default(), accepted_languages, is_private: true }, received)
    }

    /// With `gnome_keyring`, the key that encrypts cookies is in GNOME Keyring, which asks for its password if it
    /// is locked. Chromium only looks for the key as it starts. `accepted_languages` is what websites are asked for,
    /// best first, with commas. `extensions` are the folders of those to load.
    pub fn start(paths: &Paths, gnome_keyring: bool, accepted_languages: &str, extensions: &[PathBuf], sandbox: Sandbox) -> Start {
        let profiles = paths.data.join("Chromium");
        for folder in [&profiles, &paths.cache] {
            if let Err(error) = std::fs::create_dir_all(folder) {
                eprintln!("can't create {}: {error}", folder.display());
                return Start::Failed;
            }
        }
        let (events, received) = unbounded();
        let (ready, is_ready) = sync_channel(1);
        let settings = Settings {
            multi_threaded_message_loop: 1,
            windowless_rendering_enabled: 1,
            root_cache_path: path_text(&profiles),
            // The names Chromium's profile folders have on the Mac.
            cache_path: path_text(&profiles.join("Default")),
            // Tabs come back after a relaunch, so what they were signed in to does too.
            persist_session_cookies: 1,
            log_file: path_text(&paths.cache.join("chromium.log")),
            log_severity: LogSeverity::WARNING,
            background_color: WHITE,
            accept_language_list: CefString::from(accepted_languages),
            // Chromium's own language. On Linux it comes from the environment instead, see `start` in `lib.rs`.
            locale: CefString::from(if cfg!(target_os = "windows") { accepted_languages.split(',').next().unwrap_or_default() } else { "" }),
            // Only for `cargo run` on Windows: an installed Arcus is started by CEF's program.
            no_sandbox: (cfg!(target_os = "windows") && sandbox.is_null()).into(),
            ..Default::default()
        };
        let arguments = args::Args::new();
        let extensions = extensions.iter().map(|folder| folder.to_string_lossy()).collect::<Vec<_>>().join(",");
        let mut app = Process::new(Some(Link { events: events.clone(), ready }), gnome_keyring, extensions);
        if initialize(Some(arguments.as_main_args()), Some(&settings), Some(&mut app), sandbox) == 0 {
            let relaunched = get_exit_code() == sys::cef_resultcode_t::CEF_RESULT_CODE_NORMAL_EXIT_PROCESS_NOTIFIED as i32;
            return if relaunched { Start::AlreadyRunning } else { Start::Failed };
        }
        if is_ready.recv_timeout(Duration::from_secs(30)).is_err() {
            eprintln!("Chromium didn't start in time");
            return Start::Failed;
        }
        let accepted_languages = accepted_languages.to_owned();
        Start::Ready(Engine { events, profiles, contexts: RefCell::default(), accepted_languages, is_private: false }, received)
    }

    /// A page in a profile, with its own cookies and storage. None is the Default profile.
    pub fn new_page(&self, profile: Option<Id>, url: &str, muted: bool) -> Page {
        let page = Page::new(self.events.clone(), muted);
        let profile = if self.is_private { Some(Id::NIL) } else { profile };
        let mut context = profile.and_then(|id| self.context(id));
        // Without one, Chromium would take the Default profile, which keeps everything.
        if self.is_private && context.is_none() {
            page.0.send(PageEvent::Failed("Chromium couldn't make a private page".to_owned()));
            return page;
        }
        let created = browser_host_create_browser(
            Some(&windowless()),
            Some(&mut page.client()),
            Some(&CefString::from(url)),
            Some(&browser_settings()),
            None,
            context.as_mut(),
        );
        if created == 0 {
            page.0.send(PageEvent::Failed("Chromium couldn't make a page".to_owned()));
        }
        page
    }

    /// Downloads a file into memory, without cookies. None if it didn't come. `done` runs on a thread of Chromium's.
    pub fn fetch(&self, url: &str, done: impl FnOnce(Option<Vec<u8>>) + Send + 'static) {
        let (mut bytes, mut done) = (Vec::new(), Some(done));
        self.fetch_parts(url, move |part| {
            match part {
                Part::Bytes(more) => bytes.extend(more),
                Part::End(came) => {
                    if let Some(done) = done.take() {
                        done(came.then(|| std::mem::take(&mut bytes)));
                    }
                }
            }
            true
        });
    }

    /// Same, for a file too big to be kept in memory. It stops once `take` says false.
    pub fn fetch_parts(&self, url: &str, take: impl FnMut(Part) -> bool + Send + 'static) {
        let mut fetch = Fetch::new(url.to_owned(), Arc::new(Fetched { take: Mutex::new(Box::new(take)), stopped: AtomicBool::new(false) }));
        post_task(ThreadId::UI, Some(&mut fetch));
    }

    /// The site has to ask again.
    pub fn forget_permission(&self, answer: &Answer) {
        let context = match answer.profile {
            Some(profile) => self.context(profile),
            None => request_context_get_global_context(),
        };
        let Some(context) = context else { return };
        let origin = CefString::from(answer.origin.as_str());
        for &kind in content_settings(answer.permission) {
            context.set_content_setting(Some(&origin), Some(&origin), kind, ContentSettingValues::DEFAULT);
        }
    }

    /// Lets go of what Chromium wants back before it shuts down.
    pub fn release(&self) {
        self.contexts.borrow_mut().clear();
    }

    fn context(&self, profile: Id) -> Option<RequestContext> {
        if let Some(context) = self.contexts.borrow().get(&profile) {
            return Some(context.clone());
        }
        let settings = RequestContextSettings {
            // Without a folder, Chromium keeps it all in memory.
            cache_path: if self.is_private { CefString::from("") } else { path_text(&self.profiles.join(format!("Profile {profile}"))) },
            persist_session_cookies: (!self.is_private).into(),
            accept_language_list: CefString::from(self.accepted_languages.as_str()),
            ..Default::default()
        };
        let context = request_context_create_context(Some(&settings), None)?;
        self.contexts.borrow_mut().insert(profile, context.clone());
        Some(context)
    }
}

fn path_text(path: &std::path::Path) -> CefString {
    CefString::from(path.to_string_lossy().as_ref())
}

fn windowless() -> WindowInfo {
    WindowInfo { windowless_rendering_enabled: 1, runtime_style: RuntimeStyle::ALLOY, ..Default::default() }
}

fn browser_settings() -> BrowserSettings {
    BrowserSettings { windowless_frame_rate: FRAME_RATE, background_color: WHITE, ..Default::default() }
}

// A page

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PageId(u64);

/// A handle on one loaded page. It lives until `close`.
#[derive(Clone)]
pub struct Page(Arc<Shared>);

pub struct Shared {
    id: PageId,
    events: UnboundedSender<Event>,
    /// None until Chromium made it, and again once it is closed.
    browser: Mutex<Option<Browser>>,
    state: Mutex<PageState>,
    area: Mutex<Area>,
    frames: Mutex<Frames>,
    /// What stops or pauses each download that isn't over.
    downloads: Mutex<HashMap<u32, DownloadItemCallback>>,
    /// The questions about the microphone and the camera that have no answer yet.
    waiting: Mutex<Vec<Waiting>>,
    /// Hears the answers of the developer tools, once eco has needed them. It holds the page, so it goes when that closes.
    answers: Mutex<Option<Registration>>,
}

/// With what each request was for. The question owns them: once it is gone, so are they, which is a no.
type MediaRequests = Mutex<Vec<(u32, MediaAccessCallback)>>;

struct Waiting {
    origin: String,
    permissions: Vec<Permission>,
    requests: Weak<MediaRequests>,
}

/// What was asked of the page, also before Chromium had it ready.
struct PageState {
    url: String,
    /// An address asked for while there was no browser yet.
    pending: Option<String>,
    selection: String,
    muted: bool,
    /// Since when, if it is.
    hidden: Option<Instant>,
    /// It is in eco: nothing in it runs until it is shown again.
    frozen: bool,
    /// The number of the question `Page::rest` asked it.
    rest_asked: Option<i32>,
    /// It has the microphone or the camera.
    capturing: bool,
    focused: bool,
    zoom: f64,
    /// What `prefers-color-scheme` says. None is the system's.
    dark: Option<bool>,
    closed: bool,
}

impl PageState {
    fn can_rest(&self) -> bool {
        self.hidden.is_some() && !self.frozen && !self.capturing && !self.closed
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Area {
    width: f32,
    height: f32,
    scale: f32,
}

#[derive(Clone, Default)]
pub struct Frames {
    pub view: Option<Arc<RenderImage>>,
    /// An open <select>, which Chromium paints apart: its pixels and its corner in the page.
    pub popup: Option<(Arc<RenderImage>, (f32, f32))>,
    /// `view` is `PREVIEW` times smaller than the page, to have something to show until it paints again.
    pub is_preview: bool,
    popup_corner: (f32, f32),
    told: bool,
    /// Painted since the interface last looked.
    unseen: u32,
    /// Too many were, so the last ones weren't kept.
    late: bool,
    /// Chromium was asked to slow down.
    slow: bool,
}

impl Shared {
    fn send(&self, event: PageEvent) {
        // The other end is gone only while Arcus quits.
        let _ = self.events.unbounded_send(Event::Page(self.id, event));
    }

    fn browser(&self) -> Option<Browser> {
        lock(&self.browser).clone()
    }

    fn host(&self) -> Option<BrowserHost> {
        self.browser()?.host()
    }

    /// One event is enough until the interface has looked.
    fn painted(&self, change: impl FnOnce(&mut Frames)) {
        let mut frames = lock(&self.frames);
        change(&mut frames);
        let told = std::mem::replace(&mut frames.told, true);
        drop(frames);
        if !told {
            self.send(PageEvent::Painted);
        }
    }

    fn origin(&self) -> String {
        typed_url::host(&lock(&self.state).url).unwrap_or_else(|| t("This page").to_owned())
    }
}

impl Page {
    fn new(events: UnboundedSender<Event>, muted: bool) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Page(Arc::new(Shared {
            id: PageId(NEXT.fetch_add(1, Ordering::Relaxed)),
            events,
            browser: Mutex::default(),
            state: Mutex::new(PageState {
                url: String::new(),
                pending: None,
                selection: String::new(),
                muted,
                hidden: None,
                frozen: false,
                rest_asked: None,
                capturing: false,
                focused: false,
                zoom: 1.0,
                dark: None,
                closed: false,
            }),
            area: Mutex::new(Area { width: 1024.0, height: 768.0, scale: 1.0 }),
            frames: Mutex::default(),
            downloads: Mutex::default(),
            waiting: Mutex::default(),
            answers: Mutex::default(),
        }))
    }

    fn client(&self) -> Client {
        PageClient::new(self.0.clone())
    }

    pub fn id(&self) -> PageId {
        self.0.id
    }

    pub fn frames(&self) -> Frames {
        let mut frames = lock(&self.0.frames);
        (frames.told, frames.unseen) = (false, 0);
        let late = std::mem::take(&mut frames.late);
        let taken = frames.clone();
        drop(frames);
        if late && let Some(host) = self.0.host() {
            host.set_windowless_frame_rate(FRAME_RATE);
            host.invalidate(PaintElementType::VIEW);
        }
        taken
    }

    /// Keeps only a small picture of a hidden page. A whole one takes 8 MB in a Full HD window.
    pub fn shrink_frame(&self) {
        let view = {
            let frames = lock(&self.0.frames);
            frames.view.clone().filter(|_| !frames.is_preview)
        };
        let Some(view) = view else { return };
        let small = shrunk(&view);
        let mut frames = lock(&self.0.frames);
        // Unless it painted meanwhile.
        if small.is_some() && frames.view.as_ref().is_some_and(|now| Arc::ptr_eq(now, &view)) {
            (frames.view, frames.is_preview) = (small, true);
        }
    }

    /// How long it has been hidden. None when it isn't.
    pub fn hidden_for(&self) -> Option<Duration> {
        lock(&self.0.state).hidden.map(|since| since.elapsed())
    }

    /// Puts a hidden page in eco: its scripts stop and Chromium gives back the memory it can. It keeps everything else,
    /// so it goes on where it was once it is shown. Nothing happens if the page has a reason to go on.
    pub fn rest(&self) {
        if lock(&self.0.state).can_rest() {
            post_task(ThreadId::UI, Some(&mut AskToRest::new(self.0.clone())));
        }
    }

    fn wake(&self) {
        let was_frozen = std::mem::take(&mut lock(&self.0.state).frozen);
        if was_frozen && let Some(host) = self.0.host() {
            set_frozen(&host, false);
        }
    }

    pub fn load(&self, url: &str) {
        self.wake();
        match self.0.browser().and_then(|browser| browser.main_frame()) {
            Some(frame) => frame.load_url(Some(&CefString::from(url))),
            None => lock(&self.0.state).pending = Some(url.to_owned()),
        }
    }

    pub fn reload(&self, bypass_cache: bool) {
        self.wake();
        if let Some(browser) = self.0.browser() {
            if bypass_cache { browser.reload_ignore_cache() } else { browser.reload() }
        }
    }

    pub fn stop(&self) {
        if let Some(browser) = self.0.browser() {
            browser.stop_load();
        }
    }

    pub fn go_back(&self) {
        if let Some(browser) = self.0.browser() {
            browser.go_back();
        }
    }

    pub fn go_forward(&self) {
        if let Some(browser) = self.0.browser() {
            browser.go_forward();
        }
    }

    /// 1.0 is actual size.
    pub fn zoom(&self) -> f64 {
        lock(&self.0.state).zoom
    }

    pub fn set_zoom(&self, factor: f64) {
        lock(&self.0.state).zoom = factor;
        if let Some(host) = self.0.host() {
            host.set_zoom_level(zoom_level(factor));
        }
    }

    pub fn set_muted(&self, muted: bool) {
        lock(&self.0.state).muted = muted;
        if let Some(host) = self.0.host() {
            host.set_audio_muted(muted.into());
        }
    }

    /// Whether the page is told that the person likes dark or light. None leaves it to the system.
    pub fn set_dark(&self, dark: Option<bool>) {
        if std::mem::replace(&mut lock(&self.0.state).dark, dark) == dark {
            return;
        }
        if let Some(host) = self.0.host() {
            prefer_dark(&host, dark);
        }
    }

    /// A hidden page stops painting.
    pub fn set_hidden(&self, hidden: bool) {
        {
            let mut state = lock(&self.0.state);
            if state.hidden.is_some() == hidden {
                return;
            }
            state.hidden = hidden.then(Instant::now);
        }
        if !hidden {
            self.wake();
        }
        if let Some(host) = self.0.host() {
            if hidden {
                hide(&host);
            } else {
                host.was_hidden(0);
                host.invalidate(PaintElementType::VIEW);
            }
        }
    }

    pub fn set_focused(&self, focused: bool) {
        lock(&self.0.state).focused = focused;
        if let Some(host) = self.0.host() {
            host.set_focus(focused.into());
        }
    }

    pub fn resize(&self, width: f32, height: f32, scale: f32) {
        let area = Area { width: width.max(1.0), height: height.max(1.0), scale };
        let before = std::mem::replace(&mut *lock(&self.0.area), area);
        if before == area {
            return;
        }
        if let Some(host) = self.0.host() {
            if before.scale != area.scale {
                host.notify_screen_info_changed();
            }
            host.was_resized();
        }
    }

    pub fn find(&self, text: &str, forward: bool, again: bool) {
        if let Some(host) = self.0.host() {
            host.find(Some(&CefString::from(text)), forward.into(), 0, again.into());
        }
    }

    pub fn end_find(&self) {
        if let Some(host) = self.0.host() {
            host.stop_finding(1);
        }
    }

    pub fn show_dev_tools(&self) {
        if let Some(host) = self.0.host() {
            // Their own window, with Chromium's frame.
            host.show_dev_tools(Some(&WindowInfo::default()), None, Some(&BrowserSettings::default()), None);
        }
    }

    /// Saves what is at the address, as the page would.
    pub fn download(&self, url: &str) {
        if let Some(host) = self.0.host() {
            host.start_download(Some(&CefString::from(url)));
        }
    }

    /// Reads the image at the address, usually from the cache, and sends it back as `PageEvent::Image`.
    pub fn copy_image(&self, url: &str) {
        if let Some(host) = self.0.host() {
            host.download_image(Some(&CefString::from(url)), 0, 0, 0, Some(&mut ImageCopy::new(self.0.clone())));
        }
    }

    fn running_download(&self, number: u32) -> Option<DownloadItemCallback> {
        lock(&self.0.downloads).get(&number).cloned()
    }

    pub fn pause_download(&self, number: u32) {
        if let Some(download) = self.running_download(number) {
            download.pause();
        }
    }

    pub fn resume_download(&self, number: u32) {
        if let Some(download) = self.running_download(number) {
            download.resume();
        }
    }

    pub fn cancel_download(&self, number: u32) {
        if let Some(download) = self.running_download(number) {
            download.cancel();
        }
    }

    /// Puts a login in the field that has the keyboard, and in the one it goes with. Nothing happens if the frame is no
    /// longer on `site`.
    pub fn fill_login(&self, frame: &str, site: &str, username: &str, password: &str) {
        let Some(frame) = self.0.browser().and_then(|browser| browser.frame_by_identifier(Some(&CefString::from(frame)))) else { return };
        let given = serde_json::Value::from_iter([site, username, password]);
        let script = format!("(([site, username, password]) => {{\n{LOGIN_FIELDS}{}\n}})({given});", include_str!("login_fill.js"));
        frame.execute_java_script(Some(&CefString::from(script.as_str())), None, 0);
    }

    pub fn exit_fullscreen(&self) {
        if let Some(host) = self.0.host() {
            host.exit_fullscreen(1);
        }
    }

    pub fn selection(&self) -> String {
        lock(&self.0.state).selection.clone()
    }

    pub fn copy(&self) {
        if let Some(frame) = self.0.browser().and_then(|browser| browser.focused_frame()) {
            frame.copy();
        }
    }

    pub fn cut(&self) {
        if let Some(frame) = self.0.browser().and_then(|browser| browser.focused_frame()) {
            frame.cut();
        }
    }

    pub fn press(&self, keystroke: &Keystroke, repeats: bool) {
        if let Some(host) = self.0.host() {
            for event in keys::press(keystroke, repeats) {
                host.send_keyboard_event(Some(&event));
            }
        }
    }

    /// The key alone, when what it types comes apart, through `type_char`.
    pub fn press_key(&self, keystroke: &Keystroke, repeats: bool) {
        if let Some(host) = self.0.host() {
            host.send_keyboard_event(Some(&keys::down(keystroke, repeats)));
        }
    }

    pub fn type_char(&self, typed: char) {
        if let Some(host) = self.0.host() {
            host.send_keyboard_event(Some(&keys::typed(typed)));
        }
    }

    pub fn release(&self, keystroke: &Keystroke) {
        if let Some(host) = self.0.host() {
            host.send_keyboard_event(Some(&keys::release(keystroke)));
        }
    }

    /// Text that no key typed: pasted, or from an input method.
    pub fn insert_text(&self, text: &str) {
        if let Some(host) = self.0.host() {
            host.ime_commit_text(Some(&CefString::from(text)), Some(&no_range()), 0);
        }
    }

    /// Text an input method is still working on. Empty puts it away.
    pub fn compose(&self, text: &str) {
        let Some(host) = self.0.host() else { return };
        if text.is_empty() {
            host.ime_cancel_composition();
            return;
        }
        let end = text.encode_utf16().count() as u32;
        let line = CompositionUnderline { range: Range { from: 0, to: end }, color: 0xFF00_0000, ..Default::default() };
        host.ime_set_composition(Some(&CefString::from(text)), Some(&[line]), Some(&no_range()), Some(&Range { from: end, to: end }));
    }

    pub fn finish_composing(&self) {
        if let Some(host) = self.0.host() {
            host.ime_finish_composing_text(0);
        }
    }

    pub fn mouse_move(&self, at: (f32, f32), flags: u32, left: bool) {
        if let Some(host) = self.0.host() {
            host.send_mouse_move_event(Some(&mouse(at, flags)), left.into());
        }
    }

    pub fn mouse_button(&self, at: (f32, f32), flags: u32, button: MouseButtonType, up: bool, clicks: usize) {
        if let Some(host) = self.0.host() {
            host.send_mouse_click_event(Some(&mouse(at, flags)), button, up.into(), clicks.clamp(1, 3) as i32);
        }
    }

    pub fn scroll(&self, at: (f32, f32), flags: u32, dx: i32, dy: i32, precise: bool) {
        if let Some(host) = self.0.host() {
            let flags = if precise { flags | PRECISE_SCROLL } else { flags };
            host.send_mouse_wheel_event(Some(&mouse(at, flags)), dx, dy);
        }
    }

    pub fn close(&self) {
        lock(&self.0.state).closed = true;
        if let Some(host) = self.0.host() {
            host.close_browser(1);
        }
    }
}

fn mouse((x, y): (f32, f32), modifiers: u32) -> MouseEvent {
    MouseEvent { x: x as i32, y: y as i32, modifiers }
}

/// Chromium keeps the buffers a page was painted in, about two frames, for as long as it stays hidden. It only starts
/// with new ones when the page is shown, so this shows it for an instant.
fn hide(host: &BrowserHost) {
    for hidden in [1, 0, 1] {
        host.was_hidden(hidden);
    }
}

/// CEF has no setting for this, but the developer tools do. It lasts as long as the page, also when it goes to
/// another address.
fn prefer_dark(host: &BrowserHost, dark: Option<bool>) {
    let (Some(mut params), Some(mut features)) = (dictionary_value_create(), list_value_create()) else { return };
    let text = |text: &str| CefString::from(text);
    if let Some(dark) = dark {
        let Some(mut feature) = dictionary_value_create() else { return };
        feature.set_string(Some(&text("name")), Some(&text("prefers-color-scheme")));
        feature.set_string(Some(&text("value")), Some(&text(if dark { "dark" } else { "light" })));
        features.set_dictionary(0, Some(&mut feature));
    }
    params.set_list(Some(&text("features")), Some(&mut features));
    host.execute_dev_tools_method(0, Some(&text("Emulation.setEmulatedMedia")), Some(&mut params));
}

/// Chromium only freezes hidden pages.
fn set_frozen(host: &BrowserHost, frozen: bool) {
    let Some(mut params) = dictionary_value_create() else { return };
    params.set_string(Some(&CefString::from("state")), Some(&CefString::from(if frozen { "frozen" } else { "active" })));
    host.execute_dev_tools_method(0, Some(&CefString::from("Page.setWebLifecycleState")), Some(&mut params));
}

/// Whether nothing of the site holds a lock. A page that stopped with one would block the site's other tabs.
const NO_LOCKS: &str = "navigator.locks ? navigator.locks.query().then(locks => !locks.held.length) : true";

wrap_task! {
    struct AskToRest {
        page: Arc<Shared>,
    }

    impl Task {
        fn execute(&self) {
            let Some(host) = self.page.host() else { return };
            let url = {
                let state = lock(&self.page.state);
                if !state.can_rest() {
                    return;
                }
                CefString::from(state.url.as_str())
            };
            // Messages from a site that may notify have to arrive.
            let notifies = |context: RequestContext| context.content_setting(Some(&url), Some(&url), ContentSettingTypes::NOTIFICATIONS) == ContentSettingValues::ALLOW;
            if host.request_context().is_none_or(notifies) {
                return;
            }
            if lock(&self.page.answers).is_none() {
                let answers = host.add_dev_tools_message_observer(Some(&mut PageAnswers::new(self.page.clone())));
                *lock(&self.page.answers) = answers;
            }
            let Some(mut params) = dictionary_value_create() else { return };
            params.set_string(Some(&CefString::from("expression")), Some(&CefString::from(NO_LOCKS)));
            params.set_bool(Some(&CefString::from("awaitPromise")), 1);
            params.set_bool(Some(&CefString::from("returnByValue")), 1);
            let number = host.execute_dev_tools_method(0, Some(&CefString::from("Runtime.evaluate")), Some(&mut params));
            lock(&self.page.state).rest_asked = (number != 0).then_some(number);
        }
    }
}

wrap_dev_tools_message_observer! {
    struct PageAnswers {
        page: Arc<Shared>,
    }

    impl DevToolsMessageObserver {
        fn on_dev_tools_method_result(&self, _browser: Option<&mut Browser>, message_id: i32, success: i32, result: Option<&[u8]>) {
            if lock(&self.page.state).rest_asked.take_if(|asked| *asked == message_id).is_none() || success == 0 {
                return;
            }
            let answer: Option<serde_json::Value> = result.and_then(|result| serde_json::from_slice(result).ok());
            if answer.is_some_and(|answer| answer["result"]["value"] == true) {
                post_task(ThreadId::UI, Some(&mut Freeze::new(self.page.clone())));
            }
        }
    }
}

wrap_task! {
    struct Freeze {
        page: Arc<Shared>,
    }

    impl Task {
        fn execute(&self) {
            let Some(host) = self.page.host() else { return };
            {
                // It may be on screen again. If it comes back right after this, `Page::wake` undoes it.
                let mut state = lock(&self.page.state);
                if !state.can_rest() {
                    return;
                }
                state.frozen = true;
            }
            set_frozen(&host, true);
        }
    }
}

/// Chromium's way to say "wherever the caret is".
fn no_range() -> Range {
    Range { from: u32::MAX, to: u32::MAX }
}

/// Each of Chromium's zoom levels is 20% over the one before.
fn zoom_level(factor: f64) -> f64 {
    factor.ln() / 1.2_f64.ln()
}

/// Copies pixels that are only valid during the call. Both sides keep blue first.
///
/// # Safety
/// `pixels` has `width` by `height` pixels of four bytes, as CEF promises in `on_paint`.
unsafe fn picture(pixels: *const u8, width: i32, height: i32) -> Option<Arc<RenderImage>> {
    let (width, height) = (u32::try_from(width).ok()?, u32::try_from(height).ok()?);
    if pixels.is_null() || width == 0 || height == 0 {
        return None;
    }
    let bytes = unsafe { std::slice::from_raw_parts(pixels, width as usize * height as usize * 4) };
    let picture = RgbaImage::from_raw(width, height, bytes.to_vec())?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(picture)])))
}

fn shrunk(picture: &RenderImage) -> Option<Arc<RenderImage>> {
    let size = picture.size(0);
    let (width, height) = (u32::try_from(size.width.0).ok()?, u32::try_from(size.height.0).ok()?);
    let whole = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(width, height, picture.as_bytes(0)?)?;
    let small = image::imageops::thumbnail(&whole, width.div_ceil(PREVIEW), height.div_ceil(PREVIEW));
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(small)])))
}

// The process

/// Adds to a switch that takes a list, after what was given by hand.
fn add_to_switch(command_line: &CommandLine, switch: &str, more: &str) {
    let switch = CefString::from(switch);
    let others = owned(&command_line.switch_value(Some(&switch)));
    let all = if others.is_empty() { more.to_owned() } else { format!("{others},{more}") };
    command_line.append_switch_with_value(Some(&switch), Some(&CefString::from(all.as_str())));
}

#[derive(Clone)]
struct Link {
    events: UnboundedSender<Event>,
    ready: SyncSender<()>,
}

wrap_app! {
    struct Process {
        link: Option<Link>,
        gnome_keyring: bool,
        extensions: String,
    }

    impl App {
        fn on_before_command_line_processing(&self, _process_type: Option<&CefString>, command_line: Option<&mut CommandLine>) {
            // The helpers get their switches from the main process.
            let Some(command_line) = command_line.filter(|_| self.link.is_some()) else { return };
            // FedCM is the browser's own "Sign in with Google" dialog. It needs a Chrome window to show in, and
            // without one Chromium crashes. With it off, sites use their sign-in popup.
            for switch in ["disable-features", "disable-blink-features"] {
                add_to_switch(command_line, switch, "FedCm");
            }
            // A page in eco gives memory back at once.
            add_to_switch(command_line, "enable-features", "MemoryPurgeOnFreeze");
            if cfg!(target_os = "linux") {
                // Chromium keeps an empty process ready for the next site. Linux starts one fast enough without.
                add_to_switch(command_line, "disable-features", "SpareRendererForSitePerProcess");
            }
            if !self.extensions.is_empty() {
                add_to_switch(command_line, "load-extension", &self.extensions);
            }
            let switch = CefString::from("password-store");
            // One given by hand wins.
            if self.gnome_keyring && command_line.has_switch(Some(&switch)) == 0 {
                command_line.append_switch_with_value(Some(&switch), Some(&CefString::from("gnome-libsecret")));
            }
        }

        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            self.link.clone().map(MainProcess::new)
        }

        fn render_process_handler(&self) -> Option<RenderProcessHandler> {
            Some(PageProcess::new())
        }
    }
}

const STORE_HOST: &str = "chromewebstore.google.com";

/// `url` is a page's whole address, not only its site.
fn is_store(url: &str) -> bool {
    url.starts_with("https://") && typed_url::host(url).is_some_and(|host| host == STORE_HOST)
}

/// How `store.js` starts what it asks, which only the store itself can.
const STORE_MARK: &str = "arcus-store:";
static STORE_SCRIPT: LazyLock<String> = LazyLock::new(|| include_str!("store.js").replace("CHROMIUM_VERSION", &version()));
/// The extensions there are, ready for the store.
static STORE_LIST: Mutex<String> = Mutex::new(String::new());

pub fn tell_store(list: String) {
    *lock(&STORE_LIST) = list;
}

/// What comes of a file that is fetched.
pub enum Part {
    Bytes(Vec<u8>),
    /// Nothing comes after it. Whether the file came whole.
    End(bool),
}

struct Fetched {
    take: Mutex<Box<dyn FnMut(Part) -> bool + Send>>,
    stopped: AtomicBool,
}

impl Fetched {
    fn take(&self, part: Part) -> bool {
        lock(&self.take)(part)
    }
}

wrap_task! {
    struct StopFetch {
        request: Urlrequest,
    }

    impl Task {
        fn execute(&self) {
            self.request.cancel();
        }
    }
}

wrap_task! {
    struct Fetch {
        url: String,
        fetched: Arc<Fetched>,
    }

    impl Task {
        fn execute(&self) {
            let mut client = FetchClient::new(self.fetched.clone());
            let started = request_create().and_then(|mut request| {
                request.set_url(Some(&CefString::from(self.url.as_str())));
                // An answer from before would hide a new release, and a big file would push out the websites' own.
                request.set_flags(sys::cef_urlrequest_flags_t::UR_FLAG_DISABLE_CACHE.0 as i32);
                urlrequest_create(Some(&mut request), Some(&mut client), None)
            });
            if started.is_none() {
                self.fetched.take(Part::End(false));
            }
        }
    }
}

wrap_urlrequest_client! {
    struct FetchClient {
        fetched: Arc<Fetched>,
    }

    impl UrlrequestClient {
        fn on_download_data(&self, request: Option<&mut Urlrequest>, data: *const u8, data_length: usize) {
            if data.is_null() || self.fetched.stopped.load(Ordering::Relaxed) {
                return;
            }
            // SAFETY: CEF's own buffer and its size, read before returning.
            let bytes = unsafe { std::slice::from_raw_parts(data, data_length) }.to_vec();
            if !self.fetched.take(Part::Bytes(bytes)) {
                self.fetched.stopped.store(true, Ordering::Relaxed);
                // Not from in here: the request is still busy with this very part.
                if let Some(request) = request {
                    post_task(ThreadId::UI, Some(&mut StopFetch::new(request.clone())));
                }
            }
        }

        fn on_request_complete(&self, request: Option<&mut Urlrequest>) {
            let came = request.is_some_and(|request| request.request_status() == UrlrequestStatus::SUCCESS && request.response().is_some_and(|response| response.status() == 200));
            self.fetched.take(Part::End(came));
        }
    }
}

const LOGIN_FIELDS: &str = include_str!("login_fields.js");
static LOGIN_SCRIPT: LazyLock<String> = LazyLock::new(|| format!("((tell) => {{\n{LOGIN_FIELDS}{}\n}})", include_str!("login.js")));
const LOGIN_MESSAGE: &str = "arcus-login";
const COPY_SCRIPT: &str = concat!("((tell) => {\n", include_str!("copy.js"), "\n})");
const COPY_MESSAGE: &str = "arcus-copy";

/// Runs a script in a page's own process. What it gives, or why it failed.
fn run_script(context: &V8Context, script: &str) -> Result<Option<V8Value>, String> {
    // Without a place for both of these, CEF runs nothing and says nothing.
    let (mut result, mut exception) = (None, None);
    if context.eval(Some(&CefString::from(script)), None, 0, Some(&mut result), Some(&mut exception)) == 0 {
        return Err(exception.map(|exception| owned(&exception.message())).unwrap_or_default());
    }
    Ok(result)
}

/// Runs a script that is a function, and gives it one to call with texts. They arrive in `on_process_message_received`.
fn run_teller(context: &V8Context, script: &str, message: &'static str) -> Result<(), String> {
    if let Some(function) = run_script(context, script)? {
        let teller = v8_value_create_function(Some(&CefString::from("tell")), Some(&mut Teller::new(message)));
        function.execute_function(None, Some(&[teller]));
    }
    Ok(())
}

// What `login.js` and `copy.js` call to tell something. A page that got hold of it could only make Arcus offer the
// page's own passwords, offer to save one, or copy, which Chromium lets the page in front do anyway.
// `on_process_message_received` finds out by itself which site speaks.
wrap_v8_handler! {
    struct Teller {
        message: &'static str,
    }

    impl V8Handler {
        fn execute(&self, _name: Option<&CefString>, _object: Option<&mut V8Value>, arguments: Option<&[Option<V8Value>]>, _retval: Option<&mut Option<V8Value>>, _exception: Option<&mut CefString>) -> i32 {
            let told: Option<Vec<_>> = arguments.unwrap_or_default().iter().map(|told| told.as_ref().filter(|told| told.is_string() != 0)).collect();
            let Some(told) = told else { return 1 };
            let frame = v8_context_get_current_context().and_then(|context| context.frame());
            let message = process_message_create(Some(&CefString::from(self.message)));
            if let (Some(frame), Some(mut message)) = (frame, message) {
                if let Some(list) = message.argument_list() {
                    for (at, told) in told.into_iter().enumerate() {
                        list.set_string(at, Some(&CefString::from(&told.string_value())));
                    }
                }
                frame.send_process_message(ProcessId::BROWSER, Some(&mut message));
            }
            1
        }
    }
}

wrap_render_process_handler! {
    struct PageProcess;

    impl RenderProcessHandler {
        // Runs before any script of the page, and before Chromium adds what extensions and the store can call.
        fn on_context_created(&self, _browser: Option<&mut Browser>, _frame: Option<&mut Frame>, context: Option<&mut V8Context>) {
            let Some(context) = context else { return };
            if let Err(why) = run_script(context, &STORE_SCRIPT) {
                eprintln!("the web store can't be made to ask Arcus: {why}");
            }
            if let Err(why) = run_teller(context, &LOGIN_SCRIPT, LOGIN_MESSAGE) {
                eprintln!("login fields can't be found: {why}");
            }
            // On Windows, Chromium reaches the system's clipboard by itself.
            if cfg!(target_os = "linux")
                && let Err(why) = run_teller(context, COPY_SCRIPT, COPY_MESSAGE)
            {
                eprintln!("what pages copy can't be found: {why}");
            }
        }
    }
}

wrap_browser_process_handler! {
    struct MainProcess {
        link: Link,
    }

    impl BrowserProcessHandler {
        fn on_context_initialized(&self) {
            let _ = self.link.ready.try_send(());
        }

        fn on_already_running_app_relaunch(&self, command_line: Option<&mut CommandLine>, _folder: Option<&CefString>) -> i32 {
            let mut arguments = CefStringList::new();
            if let Some(command_line) = command_line {
                command_line.arguments(Some(&mut arguments));
            }
            let _ = self.link.events.unbounded_send(Event::Relaunched(arguments.into_iter().collect()));
            1
        }
    }
}

// The handlers of a page

wrap_client! {
    struct PageClient {
        page: Arc<Shared>,
    }

    impl Client {
        fn on_process_message_received(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, _source_process: ProcessId, message: Option<&mut ProcessMessage>) -> i32 {
            let (Some(frame), Some(message)) = (frame, message) else { return 0 };
            let Some(told) = message.argument_list() else { return 0 };
            match owned(&message.name()).as_str() {
                LOGIN_MESSAGE => {
                    if let Some(report) = LoginReport::parse(&owned(&told.string(0))) {
                        let frame = LoginFrame { name: owned(&frame.identifier()), url: owned(&frame.url()), is_main: frame.is_main() != 0 };
                        self.page.send(PageEvent::Login(frame, report));
                    }
                }
                COPY_MESSAGE => {
                    let what = owned(&told.string(1));
                    match owned(&told.string(0)).as_str() {
                        "text" => self.page.send(PageEvent::TextCopied(what)),
                        "image" if what.starts_with("data:image/png;base64,") => self.page.send(PageEvent::ImageCopied(what)),
                        _ => {}
                    }
                }
                _ => return 0,
            }
            1
        }

        fn render_handler(&self) -> Option<RenderHandler> {
            Some(PageRender::new(self.page.clone()))
        }

        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(PageLife::new(self.page.clone()))
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            Some(PageLoad::new(self.page.clone()))
        }

        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(PageDisplay::new(self.page.clone()))
        }

        fn request_handler(&self) -> Option<RequestHandler> {
            Some(PageRequests::new(self.page.clone()))
        }

        fn download_handler(&self) -> Option<DownloadHandler> {
            Some(PageDownloads::new(self.page.clone()))
        }

        fn permission_handler(&self) -> Option<PermissionHandler> {
            Some(PagePermissions::new(self.page.clone()))
        }

        fn jsdialog_handler(&self) -> Option<JsdialogHandler> {
            Some(PageDialogs::new(self.page.clone()))
        }

        fn dialog_handler(&self) -> Option<DialogHandler> {
            Some(PageFiles::new(self.page.clone()))
        }

        fn context_menu_handler(&self) -> Option<ContextMenuHandler> {
            Some(PageMenus::new(self.page.clone()))
        }

        fn find_handler(&self) -> Option<FindHandler> {
            Some(PageFind::new(self.page.clone()))
        }

        fn audio_handler(&self) -> Option<AudioHandler> {
            Some(PageSound::new(Arc::new(Sound { page: self.page.clone(), playing: AtomicBool::new(false) })))
        }
    }
}

/// Lives as long as the page plays: its end is the only word of silence we get.
struct Sound {
    page: Arc<Shared>,
    playing: AtomicBool,
}

impl Drop for Sound {
    fn drop(&mut self) {
        if self.playing.load(Ordering::Relaxed) {
            self.page.send(PageEvent::Sound(false));
        }
    }
}

// CEF tells when a page starts playing, but when it stops only to those who capture the sound, and that silences the
// page. So this accepts the capture with a sample rate of zero. CEF then captures nothing and leaves the sound alone,
// but still holds this handler until the page has been silent for two seconds. It also writes "Invalid audio
// parameters" in the log each time, which is expected.
wrap_audio_handler! {
    struct PageSound {
        sound: Arc<Sound>,
    }

    impl AudioHandler {
        fn audio_parameters(&self, _browser: Option<&mut Browser>, params: Option<&mut AudioParameters>) -> i32 {
            let Some(params) = params else { return 0 };
            params.sample_rate = 0;
            self.sound.playing.store(true, Ordering::Relaxed);
            self.sound.page.send(PageEvent::Sound(true));
            1
        }
    }
}

wrap_render_handler! {
    struct PageRender {
        page: Arc<Shared>,
    }

    impl RenderHandler {
        fn view_rect(&self, _browser: Option<&mut Browser>, rect: Option<&mut Rect>) {
            let area = *lock(&self.page.area);
            if let Some(rect) = rect {
                *rect = Rect { x: 0, y: 0, width: area.width.round().max(1.0) as i32, height: area.height.round().max(1.0) as i32 };
            }
        }

        fn screen_point(&self, _browser: Option<&mut Browser>, view_x: i32, view_y: i32, screen_x: Option<&mut i32>, screen_y: Option<&mut i32>) -> i32 {
            // Wayland tells no window where it is. The page's own corner stands for the screen's.
            if let (Some(x), Some(y)) = (screen_x, screen_y) {
                (*x, *y) = (view_x, view_y);
            }
            1
        }

        fn screen_info(&self, _browser: Option<&mut Browser>, screen_info: Option<&mut ScreenInfo>) -> i32 {
            let area = *lock(&self.page.area);
            let Some(info) = screen_info else { return 0 };
            let rect = Rect { x: 0, y: 0, width: area.width.round() as i32, height: area.height.round() as i32 };
            info.device_scale_factor = area.scale;
            info.depth = 24;
            info.depth_per_component = 8;
            info.rect = rect.clone();
            info.available_rect = rect;
            1
        }

        fn on_popup_show(&self, _browser: Option<&mut Browser>, show: i32) {
            if show == 0 {
                self.page.painted(|frames| frames.popup = None);
            }
        }

        fn on_popup_size(&self, _browser: Option<&mut Browser>, rect: Option<&Rect>) {
            if let Some(rect) = rect {
                lock(&self.page.frames).popup_corner = (rect.x as f32, rect.y as f32);
            }
        }

        fn on_paint(&self, browser: Option<&mut Browser>, type_: PaintElementType, _dirty: Option<&[Rect]>, buffer: *const u8, width: i32, height: i32) {
            if type_ == PaintElementType::VIEW {
                let (late, was_slow) = {
                    let mut frames = lock(&self.page.frames);
                    frames.unseen += 1;
                    let late = frames.told && frames.unseen > MOST_UNSEEN;
                    frames.late = late;
                    (late, std::mem::replace(&mut frames.slow, late))
                };
                if late != was_slow && let Some(host) = browser.and_then(|browser| browser.host()) {
                    host.set_windowless_frame_rate(if late { 1 } else { FRAME_RATE });
                }
                // `Page::frames` asks for it again.
                if late {
                    return;
                }
            }
            // SAFETY: CEF's own buffer and its size, read before returning.
            let Some(picture) = (unsafe { picture(buffer, width, height) }) else { return };
            self.page.painted(|frames| {
                if type_ == PaintElementType::POPUP {
                    frames.popup = Some((picture, frames.popup_corner));
                } else {
                    (frames.view, frames.is_preview) = (Some(picture), false);
                }
            });
        }

        fn on_text_selection_changed(&self, _browser: Option<&mut Browser>, selected_text: Option<&CefString>, _range: Option<&Range>) {
            lock(&self.page.state).selection = given(selected_text);
        }
    }
}

wrap_life_span_handler! {
    struct PageLife {
        page: Arc<Shared>,
    }

    impl LifeSpanHandler {
        fn on_before_popup(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _popup_id: i32,
            target_url: Option<&CefString>,
            _target_frame_name: Option<&CefString>,
            target_disposition: WindowOpenDisposition,
            user_gesture: i32,
            _popup_features: Option<&PopupFeatures>,
            window_info: Option<&mut WindowInfo>,
            client: Option<&mut Option<Client>>,
            settings: Option<&mut BrowserSettings>,
            _extra_info: Option<&mut Option<DictionaryValue>>,
            _no_javascript_access: Option<&mut i32>,
        ) -> i32 {
            let url = given(target_url);
            if !url.is_empty() && !typed_url::opens_in_browser(&url) {
                if user_gesture != 0 {
                    self.page.send(PageEvent::External(url));
                }
                return 1;
            }
            let (Some(window_info), Some(client), Some(settings)) = (window_info, client, settings) else { return 1 };
            let page = Page::new(self.page.events.clone(), false);
            *lock(&page.0.area) = *lock(&self.page.area);
            *window_info = windowless();
            *client = Some(page.client());
            *settings = browser_settings();
            let background = target_disposition == WindowOpenDisposition::NEW_BACKGROUND_TAB;
            self.page.send(PageEvent::Popup { page, url, background });
            0
        }

        fn on_after_created(&self, browser: Option<&mut Browser>) {
            let Some(browser) = browser.cloned() else { return };
            OPEN.fetch_add(1, Ordering::SeqCst);
            *lock(&self.page.browser) = Some(browser.clone());
            let (pending, muted, hidden, focused, zoom, dark, closed) = {
                let mut state = lock(&self.page.state);
                (state.pending.take(), state.muted, state.hidden.is_some(), state.focused, state.zoom, state.dark, state.closed)
            };
            let Some(host) = browser.host() else { return };
            if closed {
                host.close_browser(1);
                return;
            }
            host.set_audio_muted(muted.into());
            if hidden {
                hide(&host);
            }
            if focused {
                host.set_focus(1);
            }
            if zoom != 1.0 {
                host.set_zoom_level(zoom_level(zoom));
            }
            if dark.is_some() {
                prefer_dark(&host, dark);
            }
            // The page may have been laid out while Chromium was making it.
            host.notify_screen_info_changed();
            host.was_resized();
            if let (Some(url), Some(frame)) = (pending, browser.main_frame()) {
                frame.load_url(Some(&CefString::from(url.as_str())));
            }
        }

        fn on_before_close(&self, _browser: Option<&mut Browser>) {
            let browser = lock(&self.page.browser).take();
            drop(browser);
            let answers = lock(&self.page.answers).take();
            drop(answers);
            if !lock(&self.page.state).closed {
                self.page.send(PageEvent::Closed);
            }
            OPEN.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

wrap_load_handler! {
    struct PageLoad {
        page: Arc<Shared>,
    }

    impl LoadHandler {
        fn on_loading_state_change(&self, _browser: Option<&mut Browser>, is_loading: i32, can_go_back: i32, can_go_forward: i32) {
            self.page.send(PageEvent::Loading { loading: is_loading != 0, back: can_go_back != 0, forward: can_go_forward != 0 });
        }

        fn on_load_end(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, http_status_code: i32) {
            if let Some(frame) = frame.filter(|frame| frame.is_main() != 0 && http_status_code > 0) {
                self.page.send(PageEvent::Loaded(owned(&frame.url())));
            }
        }

        fn on_load_error(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, error_code: Errorcode, error_text: Option<&CefString>, _failed_url: Option<&CefString>) {
            // Aborted is a load that something newer replaced, or a download.
            if frame.is_some_and(|frame| frame.is_main() != 0) && error_code != Errorcode::ABORTED {
                self.page.send(PageEvent::Failed(given(error_text)));
            }
        }
    }
}

wrap_display_handler! {
    struct PageDisplay {
        page: Arc<Shared>,
    }

    impl DisplayHandler {
        fn on_address_change(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, url: Option<&CefString>) {
            if frame.is_some_and(|frame| frame.is_main() != 0) {
                let url = given(url);
                lock(&self.page.state).url = url.clone();
                self.page.send(PageEvent::Url(url));
            }
        }

        fn on_title_change(&self, _browser: Option<&mut Browser>, title: Option<&CefString>) {
            self.page.send(PageEvent::Title(given(title)));
        }

        fn on_favicon_urlchange(&self, browser: Option<&mut Browser>, icon_urls: Option<&mut CefStringList>) {
            // Taken, not cloned: a clone of a list CEF lends is read-only, and iterating over it gives nothing.
            let icons: Vec<String> = icon_urls.map(|urls| std::mem::take(urls).into_iter().collect()).unwrap_or_default();
            // Chromium can't turn an SVG into pixels here, so another icon comes first when there is one.
            let icon = icons.iter().find(|url| !url.contains(".svg")).or(icons.first());
            let host = typed_url::host(&lock(&self.page.state).url);
            if let (Some(icon), Some(host), Some(browser_host)) = (icon, host, browser.and_then(|browser| browser.host())) {
                let mut done = IconDownload::new(self.page.clone(), host);
                browser_host.download_image(Some(&CefString::from(icon.as_str())), 1, FAVICON_SIZE, 0, Some(&mut done));
            }
        }

        fn on_fullscreen_mode_change(&self, _browser: Option<&mut Browser>, fullscreen: i32) {
            self.page.send(PageEvent::Fullscreen(fullscreen != 0));
        }

        fn on_media_access_change(&self, _browser: Option<&mut Browser>, has_video_access: i32, has_audio_access: i32) {
            lock(&self.page.state).capturing = has_video_access != 0 || has_audio_access != 0;
        }

        fn on_loading_progress_change(&self, _browser: Option<&mut Browser>, progress: f64) {
            self.page.send(PageEvent::Progress(progress));
        }

        fn on_cursor_change(&self, _browser: Option<&mut Browser>, _cursor: CursorHandle, type_: CursorType, _custom: Option<&CursorInfo>) -> i32 {
            self.page.send(PageEvent::Cursor(cursor_style(type_)));
            1
        }
    }
}

fn cursor_style(cursor: CursorType) -> CursorStyle {
    match cursor {
        CursorType::HAND => CursorStyle::PointingHand,
        CursorType::IBEAM => CursorStyle::IBeam,
        CursorType::VERTICALTEXT => CursorStyle::IBeamCursorForVerticalLayout,
        CursorType::CROSS | CursorType::CELL => CursorStyle::Crosshair,
        CursorType::GRAB | CursorType::MOVE => CursorStyle::OpenHand,
        CursorType::GRABBING => CursorStyle::ClosedHand,
        CursorType::NOTALLOWED | CursorType::NODROP => CursorStyle::OperationNotAllowed,
        CursorType::COPY => CursorStyle::DragCopy,
        CursorType::ALIAS => CursorStyle::DragLink,
        CursorType::CONTEXTMENU => CursorStyle::ContextualMenu,
        CursorType::COLUMNRESIZE => CursorStyle::ResizeColumn,
        CursorType::ROWRESIZE => CursorStyle::ResizeRow,
        CursorType::EASTRESIZE | CursorType::WESTRESIZE | CursorType::EASTWESTRESIZE => CursorStyle::ResizeLeftRight,
        CursorType::NORTHRESIZE | CursorType::SOUTHRESIZE | CursorType::NORTHSOUTHRESIZE => CursorStyle::ResizeUpDown,
        CursorType::NORTHWESTRESIZE | CursorType::SOUTHEASTRESIZE | CursorType::NORTHWESTSOUTHEASTRESIZE => CursorStyle::ResizeUpLeftDownRight,
        CursorType::NORTHEASTRESIZE | CursorType::SOUTHWESTRESIZE | CursorType::NORTHEASTSOUTHWESTRESIZE => CursorStyle::ResizeUpRightDownLeft,
        _ => CursorStyle::Arrow,
    }
}

wrap_download_image_callback! {
    struct IconDownload {
        page: Arc<Shared>,
        host: String,
    }

    impl DownloadImageCallback {
        fn on_download_image_finished(&self, _url: Option<&CefString>, _http_status_code: i32, image: Option<&mut Image>) {
            let (mut width, mut height) = (0, 0);
            let Some(data) = image.and_then(|image| image.as_png(1.0, 1, Some(&mut width), Some(&mut height))) else { return };
            let mut png = vec![0; data.size()];
            data.data(Some(&mut png), 0);
            if !png.is_empty() {
                self.page.send(PageEvent::Favicon { host: self.host.clone(), png });
            }
        }
    }
}

wrap_download_image_callback! {
    struct ImageCopy {
        page: Arc<Shared>,
    }

    impl DownloadImageCallback {
        fn on_download_image_finished(&self, _url: Option<&CefString>, _http_status_code: i32, image: Option<&mut Image>) {
            self.page.send(PageEvent::Image(image.and_then(|image| read_image(image))));
        }
    }
}

fn read_image(image: &Image) -> Option<CopiedImage> {
    let (mut width, mut height) = (0, 0);
    let data = image.as_bitmap(1.0, ColorType::RGBA_8888, AlphaType::POSTMULTIPLIED, Some(&mut width), Some(&mut height))?;
    let mut pixels = vec![0; data.size()];
    data.data(Some(&mut pixels), 0);
    let (width, height) = (usize::try_from(width).ok()?, usize::try_from(height).ok()?);
    (!pixels.is_empty() && pixels.len() == width * height * 4).then_some(CopiedImage { width, height, pixels })
}

wrap_request_handler! {
    struct PageRequests {
        page: Arc<Shared>,
    }

    impl RequestHandler {
        fn on_before_browse(&self, _browser: Option<&mut Browser>, _frame: Option<&mut Frame>, request: Option<&mut Request>, user_gesture: i32, _is_redirect: i32) -> i32 {
            let url = request.map(|request| owned(&request.url())).unwrap_or_default();
            if url.is_empty() || typed_url::opens_in_browser(&url) {
                return 0;
            }
            // Only a click may ask for another program, never a page on its own.
            if user_gesture != 0 {
                self.page.send(PageEvent::External(url));
            }
            1
        }

        fn on_open_urlfrom_tab(&self, _browser: Option<&mut Browser>, _frame: Option<&mut Frame>, target_url: Option<&CefString>, target_disposition: WindowOpenDisposition, _user_gesture: i32) -> i32 {
            let background = match target_disposition {
                WindowOpenDisposition::NEW_BACKGROUND_TAB => true,
                WindowOpenDisposition::NEW_FOREGROUND_TAB | WindowOpenDisposition::NEW_WINDOW | WindowOpenDisposition::NEW_POPUP => false,
                _ => return 0,
            };
            self.page.send(PageEvent::OpenTab { url: given(target_url), background });
            1
        }

        fn auth_credentials(&self, _browser: Option<&mut Browser>, origin_url: Option<&CefString>, is_proxy: i32, host: Option<&CefString>, port: i32, _realm: Option<&CefString>, _scheme: Option<&CefString>, callback: Option<&mut AuthCallback>) -> i32 {
            let Some(callback) = callback.cloned() else { return 0 };
            let host = given(host);
            let is_usual = matches!(port, 80 | 443);
            let place = if is_usual { host.clone() } else { format!("{host}:{port}") };
            let is_open = is_proxy == 0 && given(origin_url).starts_with("http://") && !matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1" | "[::1]");
            self.page.send(PageEvent::Ask(Ask {
                kind: AskKind::Other,
                site: Some(host),
                title: t_with(if is_proxy != 0 { "Sign in to the proxy {}" } else { "Sign in to {}" }, &place),
                detail: if is_open { t("The connection isn't encrypted. Others on the network could read your password.").to_owned() } else { String::new() },
                yes: t("Sign In"),
                no: Some(t("Cancel")),
                fields: vec![
                    AskField { label: t("Username"), text: String::new(), secret: false },
                    AskField { label: t("Password"), text: String::new(), secret: true },
                ],
                answer: Box::new(move |reply| match reply.as_deref() {
                    Some([name, password]) => callback.cont(Some(&CefString::from(name.as_str())), Some(&CefString::from(password.as_str()))),
                    _ => callback.cancel(),
                }),
            }));
            1
        }

        fn on_render_process_terminated(&self, _browser: Option<&mut Browser>, _status: TerminationStatus, _error_code: i32, _error_string: Option<&CefString>) {
            self.page.send(PageEvent::Crashed);
        }
    }
}

pub fn downloads_folder() -> PathBuf {
    dirs::download_dir().or_else(dirs::home_dir).unwrap_or_else(std::env::temp_dir)
}

/// Chromium counts in signed numbers, and has 0 for a size it doesn't know.
fn known_size(bytes: i64) -> Option<u64> {
    u64::try_from(bytes).ok().filter(|bytes| *bytes > 0)
}

wrap_download_handler! {
    struct PageDownloads {
        page: Arc<Shared>,
    }

    impl DownloadHandler {
        fn can_download(&self, _browser: Option<&mut Browser>, _url: Option<&CefString>, _request_method: Option<&CefString>) -> i32 {
            1
        }

        fn on_before_download(&self, _browser: Option<&mut Browser>, item: Option<&mut DownloadItem>, suggested_name: Option<&CefString>, callback: Option<&mut BeforeDownloadCallback>) -> i32 {
            let (Some(item), Some(callback)) = (item, callback) else { return 0 };
            let path = downloads::destination(&downloads_folder(), &given(suggested_name), |path| path.exists());
            let place = path_text(&path);
            // Told before it goes on, so that no news of it comes first.
            let event = DownloadEvent::Started { url: owned(&item.url()), path, total: known_size(item.total_bytes()) };
            let _ = self.page.events.unbounded_send(Event::Download(self.page.id, item.id(), event));
            callback.cont(Some(&place), 0);
            1
        }

        fn on_download_updated(&self, _browser: Option<&mut Browser>, item: Option<&mut DownloadItem>, callback: Option<&mut DownloadItemCallback>) {
            let Some(item) = item else { return };
            let state = if item.is_complete() != 0 {
                DownloadState::Finished
            } else if item.is_canceled() != 0 {
                DownloadState::Canceled
            } else if item.is_interrupted() != 0 {
                DownloadState::Failed
            } else if item.is_paused() != 0 {
                DownloadState::Paused
            } else {
                DownloadState::Running
            };
            let number = item.id();
            let callback = callback.cloned().filter(|_| !state.is_over());
            // The one before is let go of once the lock is.
            let _before = {
                let mut downloads = lock(&self.page.downloads);
                match callback {
                    Some(callback) => downloads.insert(number, callback),
                    None => downloads.remove(&number),
                }
            };
            let progress = Progress {
                received: known_size(item.received_bytes()).unwrap_or(0),
                total: known_size(item.total_bytes()),
                speed: known_size(item.current_speed()).unwrap_or(0),
                state,
            };
            let _ = self.page.events.unbounded_send(Event::Download(self.page.id, number, DownloadEvent::Updated(progress)));
        }
    }
}

wrap_permission_handler! {
    struct PagePermissions {
        page: Arc<Shared>,
    }

    impl PermissionHandler {
        /// Chromium comes here every time, and leaves it to Arcus to look at what was answered before and to keep it.
        fn on_request_media_access_permission(&self, browser: Option<&mut Browser>, _frame: Option<&mut Frame>, requesting_origin: Option<&CefString>, requested_permissions: u32, callback: Option<&mut MediaAccessCallback>) -> i32 {
            let Some(callback) = callback.cloned() else { return 0 };
            let mut permissions: Vec<_> = [(0b01, Permission::Microphone), (0b10, Permission::Camera)]
                .into_iter()
                .filter(|(bit, _)| requested_permissions & bit != 0)
                .map(|(_, permission)| permission)
                .collect();
            let Some(settings) = browser.and_then(|browser| browser.host()).and_then(|host| host.request_context()).filter(|_| !permissions.is_empty()) else {
                // As in other browsers, being allowed once isn't enough for the screen.
                let answer = move |allowed: bool| if allowed { callback.cont(requested_permissions) } else { callback.cancel() };
                self.page.send(permission(None, requesting_origin, "record your screen", Vec::new(), answer));
                return 1;
            };
            let kept = |permission: Permission| content_settings(permission).iter().map(|&kind| settings.content_setting(requesting_origin, requesting_origin, kind)).next();
            if permissions.iter().any(|&permission| kept(permission) == Some(ContentSettingValues::BLOCK)) {
                callback.cancel();
                return 1;
            }
            permissions.retain(|&permission| kept(permission) != Some(ContentSettingValues::ALLOW));
            let what = match permissions[..] {
                [] => {
                    callback.cont(requested_permissions);
                    return 1;
                }
                [Permission::Microphone] => "use your microphone",
                [Permission::Camera] => "use your camera",
                _ => "use your camera and microphone",
            };

            let origin = given(requesting_origin);
            let mut waiting = lock(&self.page.waiting);
            waiting.retain(|question| question.requests.strong_count() > 0);
            // Some sites ask again while they wait. One card is enough.
            let same = waiting.iter().find(|question| question.origin == origin && question.permissions == permissions);
            if let Some(requests) = same.and_then(|question| question.requests.upgrade()) {
                lock(&requests).push((requested_permissions, callback));
                return 1;
            }
            let requests = Arc::new(Mutex::new(vec![(requested_permissions, callback)]));
            waiting.push(Waiting { origin: origin.clone(), permissions: permissions.clone(), requests: Arc::downgrade(&requests) });
            drop(waiting);

            let asked = permissions.clone();
            let answer = move |allowed: bool| {
                let origin = CefString::from(origin.as_str());
                let value = if allowed { ContentSettingValues::ALLOW } else { ContentSettingValues::BLOCK };
                for &kind in asked.iter().flat_map(|&permission| content_settings(permission)) {
                    settings.set_content_setting(Some(&origin), Some(&origin), kind, value);
                }
                let requests = std::mem::take(&mut *lock(&requests));
                for (requested, callback) in requests {
                    if allowed { callback.cont(requested) } else { callback.cancel() }
                }
            };
            self.page.send(permission(None, requesting_origin, what, permissions, answer));
            1
        }

        fn on_dismiss_permission_prompt(&self, _browser: Option<&mut Browser>, prompt_id: u64, _result: PermissionRequestResult) {
            self.page.send(PageEvent::AskOver(AskKind::Permission(Some(prompt_id))));
        }

        fn on_show_permission_prompt(&self, _browser: Option<&mut Browser>, prompt_id: u64, requesting_origin: Option<&CefString>, requested_permissions: u32, callback: Option<&mut PermissionPromptCallback>) -> i32 {
            let Some(callback) = callback.cloned() else { return 0 };
            let Some((what, kept)) = permission_name(requested_permissions) else {
                callback.cont(PermissionRequestResult::DENY);
                return 1;
            };
            let answer = move |allowed: bool| callback.cont(if allowed { PermissionRequestResult::ACCEPT } else { PermissionRequestResult::DENY });
            // Chromium keeps the answer to these by itself.
            self.page.send(permission(Some(prompt_id), requesting_origin, what, kept.into_iter().collect(), answer));
            1
        }
    }
}

fn permission(number: Option<u64>, origin: Option<&CefString>, what: &'static str, permissions: Vec<Permission>, answer: impl FnOnce(bool) + Send + 'static) -> PageEvent {
    let origin = given(origin);
    let site = typed_url::host(&origin).unwrap_or_else(|| origin.clone());
    let ask = Ask {
        kind: AskKind::Permission(number),
        title: t("{} wants to {what}").replace("{what}", t(what)).replacen("{}", &site, 1),
        site: Some(site),
        detail: String::new(),
        yes: t("Allow"),
        no: Some(t("Don't Allow")),
        fields: Vec::new(),
        answer: Box::new(move |reply| answer(reply.is_some())),
    };
    PageEvent::AskPermission { ask, origin, permissions }
}

/// None for a kind Arcus has no words for: it is refused. The numbers are `cef_permission_request_types_t`. Files are
/// asked about one by one, so there is no lasting answer to keep.
fn permission_name(kinds: u32) -> Option<(&'static str, Option<Permission>)> {
    [
        (1 << 8, "know your location", Some(Permission::Location)),
        (1 << 15, "send you notifications", Some(Permission::Notifications)),
        (1 << 4, "read your clipboard", Some(Permission::Clipboard)),
        (1 << 2, "use your camera", Some(Permission::Camera)),
        (1 << 12, "use your microphone", Some(Permission::Microphone)),
        (1 << 13, "use your MIDI devices", Some(Permission::Midi)),
        (1 << 14, "download several files", Some(Permission::SeveralDownloads)),
        (1 << 23, "see how your screens are arranged", Some(Permission::Screens)),
        (1 << 24, "change files on your computer", None),
        (1 << 26, "reach devices on your network", Some(Permission::LocalNetwork)),
        (1 << 27, "reach other apps on this computer", Some(Permission::OtherApps)),
    ]
    .into_iter()
    // Every kind asked for has to have words, or the question would hide one.
    .find(|(kind, ..)| kinds == *kind)
    .map(|(_, words, permission)| (words, permission))
}

/// Where Chromium keeps the answer.
fn content_settings(permission: Permission) -> &'static [ContentSettingTypes] {
    match permission {
        Permission::Microphone => &[ContentSettingTypes::MEDIASTREAM_MIC],
        Permission::Camera => &[ContentSettingTypes::MEDIASTREAM_CAMERA],
        Permission::Location => &[ContentSettingTypes::GEOLOCATION, ContentSettingTypes::GEOLOCATION_WITH_OPTIONS],
        Permission::Notifications => &[ContentSettingTypes::NOTIFICATIONS],
        Permission::Clipboard => &[ContentSettingTypes::CLIPBOARD_READ_WRITE],
        Permission::Midi => &[ContentSettingTypes::MIDI_SYSEX, ContentSettingTypes::MIDI],
        Permission::SeveralDownloads => &[ContentSettingTypes::AUTOMATIC_DOWNLOADS],
        Permission::Screens => &[ContentSettingTypes::WINDOW_MANAGEMENT],
        Permission::LocalNetwork => &[ContentSettingTypes::LOCAL_NETWORK],
        Permission::OtherApps => &[ContentSettingTypes::LOOPBACK_NETWORK],
        Permission::Unknown => &[],
    }
}

wrap_jsdialog_handler! {
    struct PageDialogs {
        page: Arc<Shared>,
    }

    impl JsdialogHandler {
        fn on_jsdialog(&self, _browser: Option<&mut Browser>, origin_url: Option<&CefString>, dialog_type: JsdialogType, message_text: Option<&CefString>, default_prompt_text: Option<&CefString>, callback: Option<&mut JsdialogCallback>, _suppress_message: Option<&mut i32>) -> i32 {
            let Some(callback) = callback.cloned() else { return 0 };
            let origin = given(origin_url);
            if let Some(request) = given(message_text).strip_prefix(STORE_MARK).filter(|_| is_store(&origin)) {
                match StoreRequest::parse(request) {
                    Some(StoreRequest::List) => {
                        let list = lock(&STORE_LIST).clone();
                        callback.cont(1, Some(&CefString::from(list.as_str())));
                    }
                    Some(request) => self.page.send(PageEvent::Store(request, StoreAnswer(Some(callback)))),
                    None => callback.cont(0, None),
                }
                return 1;
            }
            // A frame may be from another site than its page, and it is the one that speaks.
            let site = typed_url::host(&origin).unwrap_or_else(|| self.page.origin());
            let is_prompt = dialog_type == JsdialogType::PROMPT;
            self.page.send(PageEvent::Ask(Ask {
                kind: AskKind::Dialog,
                title: t_with("{} says", &site),
                site: Some(site),
                detail: given(message_text),
                yes: t("OK"),
                no: (is_prompt || dialog_type == JsdialogType::CONFIRM).then_some(t("Cancel")),
                fields: if is_prompt { vec![AskField { label: "", text: given(default_prompt_text), secret: false }] } else { Vec::new() },
                answer: Box::new(move |reply| {
                    let text = reply.as_ref().and_then(|texts| texts.first()).map(|text| CefString::from(text.as_str()));
                    callback.cont(reply.is_some().into(), text.as_ref());
                }),
            }));
            1
        }

        fn on_reset_dialog_state(&self, _browser: Option<&mut Browser>) {
            self.page.send(PageEvent::AskOver(AskKind::Dialog));
        }

        fn on_before_unload_dialog(&self, _browser: Option<&mut Browser>, _message_text: Option<&CefString>, _is_reload: i32, callback: Option<&mut JsdialogCallback>) -> i32 {
            let Some(callback) = callback.cloned() else { return 0 };
            self.page.send(PageEvent::Ask(Ask {
                kind: AskKind::Dialog,
                site: Some(self.page.origin()),
                title: t("Leave this page?").to_owned(),
                detail: t("What you changed on it may not be saved.").to_owned(),
                yes: t("Leave"),
                no: Some(t("Stay")),
                fields: Vec::new(),
                answer: Box::new(move |reply| callback.cont(reply.is_some().into(), None)),
            }));
            1
        }
    }
}

wrap_dialog_handler! {
    struct PageFiles {
        page: Arc<Shared>,
    }

    impl DialogHandler {
        fn on_file_dialog(&self, _browser: Option<&mut Browser>, mode: FileDialogMode, _title: Option<&CefString>, default_file_path: Option<&CefString>, _accept_filters: Option<&mut CefStringList>, _accept_extensions: Option<&mut CefStringList>, _accept_descriptions: Option<&mut CefStringList>, callback: Option<&mut FileDialogCallback>) -> i32 {
            let Some(callback) = callback.cloned() else { return 0 };
            let answer = move |paths: Option<Vec<PathBuf>>| {
                let Some(paths) = paths else {
                    callback.cancel();
                    return;
                };
                let mut list = CefStringList::new();
                for path in paths {
                    list.append(&path.to_string_lossy());
                }
                callback.cont(Some(&mut list));
            };
            self.page.send(PageEvent::PickFiles(FilePick {
                save_as: (mode == FileDialogMode::SAVE).then(|| given(default_file_path)),
                folders: mode == FileDialogMode::OPEN_FOLDER,
                multiple: mode == FileDialogMode::OPEN_MULTIPLE,
                answer: Box::new(answer),
            }));
            1
        }
    }
}

wrap_context_menu_handler! {
    struct PageMenus {
        page: Arc<Shared>,
    }

    impl ContextMenuHandler {
        fn run_context_menu(&self, _browser: Option<&mut Browser>, _frame: Option<&mut Frame>, params: Option<&mut ContextMenuParams>, _model: Option<&mut MenuModel>, callback: Option<&mut RunContextMenuCallback>) -> i32 {
            if let Some(params) = params {
                let is_image = params.media_type() == ContextMenuMediaType::IMAGE && params.has_image_contents() != 0;
                self.page.send(PageEvent::Menu(PageMenu {
                    image: Some(owned(&params.source_url())).filter(|url| is_image && !url.is_empty()),
                    x: params.xcoord() as f32,
                    y: params.ycoord() as f32,
                    link: Some(owned(&params.link_url())).filter(|url| !url.is_empty()),
                    selection: owned(&params.selection_text()),
                    editable: params.is_editable() != 0,
                }));
            }
            // Chromium's own menu is done. Arcus shows one of its own.
            if let Some(callback) = callback {
                callback.cancel();
            }
            1
        }
    }
}

wrap_find_handler! {
    struct PageFind {
        page: Arc<Shared>,
    }

    impl FindHandler {
        fn on_find_result(&self, _browser: Option<&mut Browser>, _identifier: i32, count: i32, _selection: Option<&Rect>, _active: i32, final_update: i32) {
            if final_update != 0 {
                self.page.send(PageEvent::Matches(count.max(0) as u32));
            }
        }
    }
}
