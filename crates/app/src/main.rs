#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod assets;
mod authenticator_page;
mod browsers;
mod check_page;
mod dial;
mod drag;
mod entries;
mod entry_menu;
mod extension;
mod favicons;
mod files;
mod frame;
mod gate;
mod generator_page;
mod groups;
mod http;
mod import_page;
mod installer;
mod key;
mod list_page;
mod motion;
mod navigation;
mod panels;
mod pipe;
mod platform;
mod quick;
mod removal;
mod scan;
mod secrets;
mod selection;
mod settings_page;
mod setup_window;
mod startup;
mod theme;
mod tray;
mod typing;
mod update;
mod updates;
mod widgets;

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};

use gpui_kit::{
    component::{Theme, TitleBar},
    prelude::*,
    *,
};

use app::{
    CloseModal, FocusSearch, GoTo, LockNow, NewEntry, Next, PassLocker, Previous, SearchAll,
    Section,
};
use extension::Interrupted;
use setup_window::{Job, SetupWindow};

const SETUP_NAME: &str = "passlocker-setup";
const WAIT_FOR_TASKBAR: Duration = Duration::from_secs(60);

struct Launch {
    directory: Option<PathBuf>,
    memory_protected: bool,
    in_background: bool,
    interrupted: Option<Interrupted>,
}

impl Global for Launch {}

fn data_dir(arguments: &[OsString]) -> Option<PathBuf> {
    if arguments
        .first()
        .is_some_and(|argument| argument == "--data-dir")
    {
        return arguments.get(1).map(PathBuf::from);
    }
    std::env::var_os("APPDATA").map(|appdata| PathBuf::from(appdata).join("PassLocker"))
}

fn setup_job(arguments: &[OsString]) -> Option<Job> {
    let named_setup = || {
        let program = std::env::current_exe().ok()?;
        let name = program.file_stem()?.to_string_lossy().to_lowercase();
        Some(name.starts_with(SETUP_NAME))
    };
    match arguments.first().and_then(|argument| argument.to_str()) {
        Some("--setup") => Some(Job::Install),
        Some("--uninstall") => Some(Job::Uninstall),
        None if named_setup() == Some(true) => Some(Job::Install),
        _ => None,
    }
}

pub fn open_app(cx: &mut App) -> Task<Result<()>> {
    let in_background = cx.global::<Launch>().in_background;
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(None, frame::LOCKED, cx)),
        show: !in_background,
        focus: !in_background,
        ..TitleBar::window_options()
    };
    let opened = gpui_kit::open_window(options, cx, move |window, cx| {
        window.set_window_title("PassLocker");
        drag::install(&*window);
        frame::install(&*window, cx);
        let screen = platform::set_capture_blocked(&*window, true);
        let launch = cx.global::<Launch>();
        let mut missing = Vec::new();
        if !launch.memory_protected {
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
        let directory = launch.directory.clone();
        let interrupted = cx.global_mut::<Launch>().interrupted.take();
        cx.new(|cx| {
            let mut app = PassLocker::new(directory, notice, window, cx);
            app.link.interrupted = interrupted;
            if in_background && !app.has_icon() {
                app.show_window(window, cx);
            }
            app
        })
    });
    cx.spawn(async move |_| opened.await.map(|_| ()))
}

fn main() -> ExitCode {
    let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    if let Some(result) = installer::run_task(&arguments) {
        return result;
    }
    let directory = data_dir(&arguments);
    if let Some(result) = extension::run_helper(&arguments, directory.as_deref()) {
        return result;
    }
    let launch = Launch {
        memory_protected: platform::protect_process().is_ok(),
        directory,
        in_background: arguments
            .first()
            .is_some_and(|argument| argument == startup::BACKGROUND),
        interrupted: arguments
            .first()
            .filter(|argument| *argument == extension::FROM_BROWSER)
            .and_then(|_| Interrupted::now(true)),
    };
    let job = setup_job(&arguments);
    let already_runs = |directory: &Path| {
        if launch.in_background {
            tray::is_running(directory)
        } else {
            tray::open_running(directory, launch.interrupted.is_some())
        }
    };
    if job.is_none() && launch.directory.as_deref().is_some_and(already_runs) {
        return ExitCode::SUCCESS;
    }
    if launch.in_background {
        platform::wait_for_taskbar(WAIT_FOR_TASKBAR);
    }
    gpui_kit::application()
        .with_assets(assets::AppAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            theme::apply(cx);
            Theme::global_mut(cx).notification.placement = Anchor::BottomRight;
            let in_background = launch.in_background;
            cx.set_global(launch);
            quick::bind_keys(cx);
            cx.bind_keys([
                KeyBinding::new("ctrl-l", LockNow, None),
                KeyBinding::new("ctrl-f", FocusSearch, None),
                KeyBinding::new("ctrl-k", SearchAll, None),
                KeyBinding::new("ctrl-n", NewEntry, None),
                KeyBinding::new("ctrl-1", GoTo(Section::Passwords), None),
                KeyBinding::new("ctrl-2", GoTo(Section::Authenticator), None),
                KeyBinding::new("ctrl-3", GoTo(Section::Secrets), None),
                KeyBinding::new("ctrl-4", GoTo(Section::Check), None),
                KeyBinding::new("ctrl-5", GoTo(Section::Generator), None),
                KeyBinding::new("ctrl-6", GoTo(Section::Import), None),
                KeyBinding::new("ctrl-7", GoTo(Section::Trash), None),
                KeyBinding::new("ctrl-,", GoTo(Section::Settings), None),
                KeyBinding::new("up", Previous, Some("PassLocker")),
                KeyBinding::new("down", Next, Some("PassLocker")),
                KeyBinding::new("up", Previous, Some("PassLocker > Input")),
                KeyBinding::new("down", Next, Some("PassLocker > Input")),
                KeyBinding::new("escape", CloseModal, Some("PassLocker")),
            ]);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            match job {
                Some(job) => SetupWindow::open(job, cx),
                None => open_app(cx),
            }
            .detach();
            if !in_background {
                cx.activate(true);
            }
        });
    ExitCode::SUCCESS
}
