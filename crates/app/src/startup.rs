use std::path::Path;

use gpui_kit::{
    component::{WindowExt, notification::Notification, switch::Switch},
    prelude::*,
    *,
};
use windows::{
    Win32::System::Registry::{HKEY, HKEY_CURRENT_USER},
    core::{PCWSTR, Result, w},
};

use crate::{
    app::PassLocker,
    installer, platform,
    widgets::{card, hint},
};

pub const BACKGROUND: &str = "--background";
const NAME: PCWSTR = w!("PassLocker");
const PROGRAMS: (HKEY, PCWSTR) = (
    HKEY_CURRENT_USER,
    if cfg!(feature = "ui-driver") {
        w!(r"Software\PassLocker-Test-Start")
    } else {
        w!(r"Software\Microsoft\Windows\CurrentVersion\Run")
    },
);
const SWITCHED_OFF: (HKEY, PCWSTR) = (
    HKEY_CURRENT_USER,
    if cfg!(feature = "ui-driver") {
        w!(r"Software\PassLocker-Test-Start\Approved")
    } else {
        w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run")
    },
);

fn command(program: &Path) -> String {
    format!("\"{}\" {BACKGROUND}", program.display())
}

fn is_on() -> bool {
    let off_in_windows = platform::registry_bytes(SWITCHED_OFF, NAME)
        .and_then(|state| state.first().copied())
        .is_some_and(|state| state % 2 == 1);
    let command = installer::installed_program().map(|program| command(&program));
    !off_in_windows && command.is_some() && platform::registry_text(PROGRAMS, NAME) == command
}

fn turn_on() -> Result<()> {
    let program = installer::installed_program().ok_or_else(windows::core::Error::empty)?;
    platform::set_registry_text(PROGRAMS, NAME, &command(&program))?;
    platform::delete_registry_value(SWITCHED_OFF, NAME)
}

pub fn turn_off() -> Result<()> {
    platform::delete_registry_value(PROGRAMS, NAME)?;
    platform::delete_registry_value(SWITCHED_OFF, NAME)
}

impl PassLocker {
    pub fn startup_card(&self, cx: &mut Context<Self>) -> Option<Div> {
        self.updates.installed.then(|| {
            card(cx)
                .child(div().font_weight(FontWeight::SEMIBOLD).child("Start with Windows"))
                .child(hint("PassLocker then starts locked, next to the clock and without a window. That way the browser extension and the quick search are always ready.", cx))
                .child(
                    Switch::new("start-with-windows")
                        .label("Start with Windows")
                        .checked(is_on())
                        .on_change(cx.listener(|_, on: &bool, window, cx| {
                            let changed = if *on { turn_on() } else { turn_off() };
                            if let Err(error) = changed {
                                window.push_notification(
                                    Notification::error(error.message()).title("Not saved"),
                                    cx,
                                );
                            }
                            cx.notify();
                        })),
                )
        })
    }
}
