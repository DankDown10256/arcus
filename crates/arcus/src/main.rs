// Without this Windows opens a console beside the window. A debug build keeps it, for the messages.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod assets;
mod bars;
mod browser;
mod chromium;
mod clipboard;
mod downloads;
mod favicons;
mod history;
mod keys;
mod menu;
mod page_view;
mod questions;
mod settings;
mod sidebar;
mod style;
mod text_field;

use std::process::ExitCode;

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
    chromium::{Engine, Start},
};

fn main() -> ExitCode {
    // Before anything else: most of the processes this program starts as are Chromium's helpers.
    if let Some(code) = chromium::ran_as_helper() {
        return ExitCode::from(code as u8);
    }
    let Some(paths) = Paths::from_environment() else {
        eprintln!("can't tell where to keep Arcus's files: is HOME set?");
        return ExitCode::FAILURE;
    };
    let wanted = Saved::wanted_language(&paths);
    let language = wanted.tag(&language::system_locale());
    language::speak(&language);
    if wanted != Language::System {
        // On Linux this is where Chromium looks for its own language, whatever its settings say.
        // SAFETY: nothing has started a thread yet, so nobody reads the environment meanwhile.
        unsafe { std::env::set_var("LANGUAGE", language.replace('-', "_")) };
    }
    // This also makes sure that no other Arcus writes the files read next.
    let (engine, events) = match Engine::start(&paths, Saved::wants_gnome_keyring(&paths), &language::accepted(&language)) {
        Start::Ready(engine, events) => (engine, events),
        Start::AlreadyRunning => return ExitCode::SUCCESS,
        Start::Failed => {
            eprintln!("Chromium didn't start. Its log is in {}", paths.cache.join("chromium.log").display());
            return ExitCode::FAILURE;
        }
    };
    let saved = match Saved::read(&paths) {
        Ok(saved) => saved,
        Err(error) => {
            eprintln!("can't read {}: {error}", paths.data.display());
            chromium::shut_down();
            return ExitCode::FAILURE;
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
    ExitCode::SUCCESS
}

/// The addresses in a command line. The rest are switches, mostly Chromium's.
fn urls(arguments: impl IntoIterator<Item = String>) -> Vec<String> {
    let home = dirs::home_dir();
    arguments.into_iter().filter(|argument| !argument.is_empty() && !argument.starts_with('-')).map(|argument| typed_url::from_input(&argument, home.as_deref())).collect()
}

fn window_options(session: &Session, cx: &mut App) -> WindowOptions {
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
