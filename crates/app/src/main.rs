#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod assets;
mod authenticator_page;
mod browsers;
mod entries;
mod favicons;
mod gate;
mod generator_page;
mod import_page;
mod platform;
mod secrets;
mod settings_page;
mod theme;
mod widgets;

use std::path::PathBuf;

use gpui_kit::{
    component::{Theme, TitleBar},
    prelude::*,
    *,
};

use app::{CloseModal, FocusSearch, LockNow, NewEntry, PassLocker};

fn data_dir() -> Option<PathBuf> {
    let mut arguments = std::env::args_os().skip(1);
    if arguments
        .next()
        .is_some_and(|argument| argument == "--data-dir")
    {
        return arguments.next().map(PathBuf::from);
    }
    std::env::var_os("APPDATA").map(|appdata| PathBuf::from(appdata).join("PassLocker"))
}

fn main() {
    let process = platform::protect_process();
    let directory = data_dir();
    gpui_kit::application()
        .with_assets(assets::AppAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            theme::apply(cx);
            Theme::global_mut(cx).notification.placement = Anchor::BottomRight;
            cx.bind_keys([
                KeyBinding::new("ctrl-l", LockNow, None),
                KeyBinding::new("ctrl-f", FocusSearch, None),
                KeyBinding::new("ctrl-n", NewEntry, None),
                KeyBinding::new("escape", CloseModal, Some("PassLocker")),
            ]);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(None, size(px(1080.), px(720.)), cx)),
                window_min_size: Some(size(px(860.), px(560.))),
                ..TitleBar::window_options()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                window.set_window_title("PassLocker");
                let screen = platform::set_capture_blocked(&*window, true);
                let mut missing = Vec::new();
                if process.is_err() {
                    missing.push("other programs reading its memory");
                }
                if screen.is_err() {
                    missing.push("screenshots");
                }
                let notice = (!missing.is_empty()).then(|| {
                    format!(
                        "Protection against {} could not be turned on.",
                        missing.join(" and ")
                    )
                });
                cx.new(|cx| PassLocker::new(directory, notice, window, cx))
            })
            .detach();
            cx.activate(true);
        });
}
