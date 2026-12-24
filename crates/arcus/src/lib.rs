//! The app. `main.rs` starts it, except in a Windows install: Chromium's sandbox only works there for a program that
//! CEF made, so that one is `arcus.exe`, and it loads this as `arcus.dll`.

mod assets;
mod bars;
mod browser;
mod chromium;
mod clipboard;
mod default_browser;
mod downloads;
mod extensions;
mod favicons;
mod history;
mod keyring;
mod keys;
#[cfg(all(target_os = "linux", target_env = "gnu"))]
mod memory;
mod menu;
mod page_view;
mod passwords;
mod questions;
mod settings;
mod settings_button;
mod sidebar;
mod style;
mod text_field;
mod updates;

#[cfg(not(target_os = "windows"))]
use std::time::Instant;
use std::{process::ExitCode, time::Duration};

use arcus_core::{
    actions,
    language::{self, Language},
    paths::Paths,
    session::{SIDEBAR_MIN_WIDTH, Session},
    typed_url,
};
use gpui::{App, Bounds, KeyBinding, TitlebarOptions, WindowBackgroundAppearance, WindowBounds, WindowDecorations, WindowOptions, prelude::*, px, size};

use crate::{
    browser::{Browser, GoToSpace, GoToTab, Run, Saved},
    chromium::{Engine, Sandbox, Start},
};

const SUCCESS: i32 = 0;
const FAILURE: i32 = 1;

/// Set by an Arcus that restarts, to its process number.
pub const RESTARTED_FROM: &str = "ARCUS_RESTARTED_FROM";
const LONGEST_END: Duration = Duration::from_secs(60);

/// Without the sandbox on Windows.
pub fn run() -> ExitCode {
    ExitCode::from(start(std::ptr::null_mut()) as u8)
}

/// What CEF's program calls once it has loaded this library, in Arcus and in each of Chromium's helpers.
#[cfg(target_os = "windows")]
#[unsafe(no_mangle)]
#[allow(non_snake_case)]
pub extern "C" fn RunWinMain(
    _instance: *mut std::ffi::c_void,
    _command_line: *mut u16,
    _show: i32,
    sandbox: *mut std::ffi::c_void,
    _version: *mut std::ffi::c_void,
) -> i32 {
    start(sandbox.cast())
}

/// CEF's program doesn't say that it can draw at any scale, so Windows would stretch the window on a dense screen.
#[cfg(target_os = "windows")]
fn draw_at_any_scale() {
    use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
    // SAFETY: it only takes this constant. It fails when the program's manifest already says so, which is fine.
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

/// Two can't have the same data folder: the second would only hand its addresses to the first and end.
fn wait_for_the_one_before() {
    let Some(before) = std::env::var(RESTARTED_FROM).ok().and_then(|number| number.parse().ok()) else { return };
    // SAFETY: nothing has started a thread yet, so nobody reads the environment meanwhile.
    unsafe { std::env::remove_var(RESTARTED_FROM) };
    wait_for_end(before);
}

#[cfg(not(target_os = "windows"))]
fn wait_for_end(process: u32) {
    let limit = Instant::now() + LONGEST_END;
    let running = std::path::PathBuf::from(format!("/proc/{process}"));
    while running.exists() && Instant::now() < limit {
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(target_os = "windows")]
fn wait_for_end(process: u32) {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
    };
    // SAFETY: the handle is only used when there is one, and closed once.
    unsafe {
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, process);
        if !handle.is_null() {
            WaitForSingleObject(handle, LONGEST_END.as_millis() as u32);
            CloseHandle(handle);
        }
    }
}

fn start(sandbox: Sandbox) -> i32 {
    // Before anything else: most of the processes this program starts as are Chromium's helpers.
    if let Some(code) = chromium::ran_as_helper(sandbox) {
        return code;
    }
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    memory::prepare();
    #[cfg(target_os = "windows")]
    draw_at_any_scale();
    wait_for_the_one_before();
    let Some(paths) = Paths::from_environment() else {
        eprintln!("can't tell where to keep Arcus's files: is HOME set?");
        return FAILURE;
    };
    let wanted = Saved::wanted_language(&paths);
    let language = wanted.tag(&language::system_locale());
    language::speak(&language);
    if wanted != Language::System {
        // On Linux this is where Chromium looks for its own language, whatever its settings say.
        // SAFETY: nothing has started a thread yet, so nobody reads the environment meanwhile.
        unsafe { std::env::set_var("LANGUAGE", language.replace('-', "_")) };
    }
    let extensions = Saved::wanted_extensions(&paths);
    // This also makes sure that no other Arcus writes the files read next.
    let (engine, events) = match Engine::start(&paths, Saved::wants_gnome_keyring(&paths), &language::accepted(&language), &extensions, sandbox) {
        Start::Ready(engine, events) => (engine, events),
        Start::AlreadyRunning => return SUCCESS,
        Start::Failed => {
            eprintln!("Chromium didn't start. Its log is in {}", paths.cache.join("chromium.log").display());
            return FAILURE;
        }
    };
    let saved = match Saved::read(&paths) {
        Ok(saved) => saved,
        Err(error) => {
            eprintln!("can't read {}: {error}", paths.data.display());
            chromium::shut_down();
            return FAILURE;
        }
    };
    let urls = urls(std::env::args().skip(1));

    gpui_platform::application().with_assets(assets::Assets).run(move |cx: &mut App| {
        bind_keys(cx);
        let options = window_options(saved.session(), cx);
        let opening = cx.open_window(options, move |window, cx| cx.new(|cx| Browser::new(saved, engine, events, urls, window, cx)));
        cx.spawn(async move |cx| {
            if let Err(error) = opening.await {
                eprintln!("can't open the window: {error}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
    chromium::shut_down();
    SUCCESS
}

/// The addresses in a command line. The rest are switches, mostly Chromium's.
fn urls(arguments: impl IntoIterator<Item = String>) -> Vec<String> {
    let home = dirs::home_dir();
    arguments.into_iter().filter(|argument| !argument.is_empty() && !argument.starts_with('-')).map(|argument| typed_url::from_input(&argument, home.as_deref())).collect()
}

pub fn window_options(session: &Session, cx: &mut App) -> WindowOptions {
    let bounds = Bounds::centered(None, size(px(session.window_width as f32), px(session.window_height as f32)), cx);
    WindowOptions {
        window_bounds: Some(if session.maximized { WindowBounds::Maximized(bounds) } else { WindowBounds::Windowed(bounds) }),
        titlebar: Some(TitlebarOptions { title: Some("Arcus".into()), appears_transparent: true, traffic_light_position: None }),
        app_id: Some("arcus".to_owned()),
        window_min_size: Some(size(px(SIDEBAR_MIN_WIDTH as f32 + 320.), px(360.))),
        // Transparent around the window, for its shadow. Windows draws that one itself.
        window_background: if cfg!(target_os = "windows") { WindowBackgroundAppearance::Opaque } else { WindowBackgroundAppearance::Transparent },
        window_decorations: Some(WindowDecorations::Client),
        ..Default::default()
    }
}

fn bind_keys(cx: &mut App) {
    cx.bind_keys(text_field::bindings());
    for info in actions::ALL {
        cx.bind_keys(info.shortcuts.iter().map(|keys| KeyBinding::new(keys, Run(info.action), None)));
    }
    // Ctrl+1 to 9 for tabs, Alt+1 to 9 for spaces. A French keyboard types something else on those keys without
    // Shift, so what it types counts too. Its 6 is a minus, which stays with the zoom.
    let places: [(usize, &str, &str); 14] = [
        (0, "ctrl-1", "alt-1"),
        (1, "ctrl-2", "alt-2"),
        (2, "ctrl-3", "alt-3"),
        (3, "ctrl-4", "alt-4"),
        (4, "ctrl-5", "alt-5"),
        (5, "ctrl-6", "alt-6"),
        (6, "ctrl-7", "alt-7"),
        (7, "ctrl-8", "alt-8"),
        (8, "ctrl-9", "alt-9"),
        (0, "ctrl-&", "alt-&"),
        (2, "ctrl-\"", "alt-\""),
        (3, "ctrl-'", "alt-'"),
        (4, "ctrl-(", "alt-("),
        (7, "ctrl-_", "alt-_"),
    ];
    for (place, tab, space) in places {
        cx.bind_keys([KeyBinding::new(tab, GoToTab(place), None), KeyBinding::new(space, GoToSpace(place), None)]);
    }
}
