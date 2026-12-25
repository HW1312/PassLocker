use std::path::Path;

use gpui_kit::{
    assets::IconName,
    component::{WindowExt, notification::Notification, switch::Switch},
    prelude::*,
    *,
};
use windows::{
    Win32::System::Registry::{HKEY, HKEY_CURRENT_USER},
    core::{PCWSTR, Result, w},
};

use crate::{app::PassLocker, installer, panels::setting, platform};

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
    pub fn startup_setting(&self, cx: &mut Context<Self>) -> Option<Div> {
        let switch = Switch::new("start-with-windows")
            .accessibility_label("Start with Windows")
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
            }));
        self.updates.installed.then(|| {
            setting(
                IconName::Power,
                "Start with Windows",
                "Starts locked and without a window, so the browser extension and quick search are always ready.",
                Some(switch.into_any_element()),
                cx,
            )
        })
    }
}
