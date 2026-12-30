use std::{
    thread,
    time::{Duration, Instant},
};

use vault_core::Secret;
use windows::Win32::{
    Foundation::{CloseHandle, HANDLE, HWND},
    Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
    System::Threading::{
        GetCurrentProcessId, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
    },
    UI::WindowsAndMessaging::{
        GA_ROOTOWNER, GetAncestor, GetForegroundWindow, GetWindowThreadProcessId,
        SetForegroundWindow,
    },
};

const LONGEST_WAIT: Duration = Duration::from_millis(2500);
const BETWEEN_CHECKS: Duration = Duration::from_millis(10);
const BETWEEN_KEYS: Duration = Duration::from_millis(4);
const AROUND_TAB: Duration = Duration::from_millis(80);

#[derive(Clone, Copy)]
pub struct Foreground(isize);

impl Foreground {
    pub fn current() -> Option<Self> {
        #[cfg(feature = "ui-driver")]
        if keyboard::is_replaced() {
            return Some(Self(0));
        }
        // SAFETY: Only asks for a handle.
        let window = Self(unsafe { GetForegroundWindow() }.0 as isize);
        let process = window.process();
        (process != 0 && process != std::process::id()).then_some(window)
    }

    /// The popup of an extension is a window of its own, which closes at once.
    pub fn browser() -> Option<Self> {
        let popup = Self::current()?;
        // SAFETY: Windows checks the handle.
        let owner = unsafe { GetAncestor(popup.handle(), GA_ROOTOWNER) };
        Some(if owner.is_invalid() {
            popup
        } else {
            Self(owner.0 as isize)
        })
    }

    pub fn activate(self) {
        // SAFETY: Windows checks the handle.
        let _ = unsafe { SetForegroundWindow(self.handle()) };
    }

    fn is_current(self) -> bool {
        #[cfg(feature = "ui-driver")]
        if keyboard::is_replaced() {
            return true;
        }
        // SAFETY: Only asks for a handle.
        unsafe { GetForegroundWindow() == self.handle() }
    }

    fn handle(self) -> HWND {
        HWND(self.0 as _)
    }

    fn process(self) -> u32 {
        let mut process = 0;
        // SAFETY: `process` is a valid target, and Windows checks the handle.
        unsafe { GetWindowThreadProcessId(self.handle(), Some(&mut process)) };
        process
    }

    fn refuses_keys(self) -> bool {
        // SAFETY: Only asks for the number of this process.
        let own = unsafe { GetCurrentProcessId() };
        self.process() != 0 && has_admin_rights(self.process()) && !has_admin_rights(own)
    }
}

fn has_admin_rights(process: u32) -> bool {
    let mut elevation = TOKEN_ELEVATION::default();
    // SAFETY: Both handles are closed exactly once, and the target has the stated size.
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process) else {
            return true;
        };
        let mut token = HANDLE::default();
        let opened = OpenProcessToken(process, TOKEN_QUERY, &mut token);
        let _ = CloseHandle(process);
        if opened.is_err() {
            return true;
        }
        let read = GetTokenInformation(
            token,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut 0,
        );
        let _ = CloseHandle(token);
        read.is_err() || elevation.TokenIsElevated != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    Unit(u16),
    Tab,
}

fn keys(parts: &[Secret]) -> Vec<Key> {
    let texts = parts.iter().map(|part| {
        let typed = part.expose().chars().filter(|letter| !letter.is_control());
        let mut units = [0; 2];
        typed
            .flat_map(|letter| letter.encode_utf16(&mut units).to_vec())
            .map(Key::Unit)
            .collect::<Vec<_>>()
    });
    texts.collect::<Vec<_>>().join(&Key::Tab)
}

fn wait_until(done: impl Fn() -> bool) -> bool {
    let until = Instant::now() + LONGEST_WAIT;
    while !done() {
        if Instant::now() >= until {
            return false;
        }
        thread::sleep(BETWEEN_CHECKS);
    }
    true
}

pub fn type_into(window: Foreground, parts: &[Secret]) -> Result<(), &'static str> {
    if window.refuses_keys() {
        return Err("This program runs as administrator, Windows blocks typing there");
    }
    window.activate();
    if !wait_until(|| window.is_current()) {
        return Err("The program did not come back to the front");
    }
    if !wait_until(keyboard::is_released) {
        return Err("Let go of the keys to type in");
    }
    for key in keys(parts) {
        if key == Key::Tab {
            thread::sleep(AROUND_TAB);
        }
        if !window.is_current() {
            return Err("Stopped, another window came to the front");
        }
        keyboard::press(key).map_err(|_| "Windows did not accept the keys")?;
        thread::sleep(if key == Key::Tab {
            AROUND_TAB
        } else {
            BETWEEN_KEYS
        });
    }
    Ok(())
}

#[cfg(not(feature = "ui-driver"))]
mod keyboard {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
        KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, SendInput, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU,
        VK_RETURN, VK_RWIN, VK_SHIFT, VK_TAB,
    };

    use super::Key;

    pub fn is_released() -> bool {
        [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN, VK_RETURN]
            // SAFETY: Only asks for the state of a key.
            .map(|key| unsafe { GetAsyncKeyState(key.0.into()) })
            .iter()
            .all(|state| *state >= 0)
    }

    pub fn press(key: Key) -> windows::core::Result<()> {
        let (code, unit, flags) = match key {
            Key::Unit(unit) => (VIRTUAL_KEY(0), unit, KEYEVENTF_UNICODE),
            Key::Tab => (VK_TAB, 0, KEYBD_EVENT_FLAGS(0)),
        };
        let event = |flags| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: code,
                    wScan: unit,
                    dwFlags: flags,
                    ..Default::default()
                },
            },
        };
        let events = [event(flags), event(flags | KEYEVENTF_KEYUP)];
        // SAFETY: The size belongs to the events.
        let sent = unsafe { SendInput(&events, size_of::<INPUT>() as i32) };
        if sent as usize == events.len() {
            Ok(())
        } else {
            Err(windows::core::Error::from_thread())
        }
    }
}

#[cfg(feature = "ui-driver")]
mod keyboard {
    use std::{fs::OpenOptions, io::Write};

    use super::Key;

    const FILE: &str = "PASSLOCKER_TEST_TYPING";

    pub fn is_replaced() -> bool {
        std::env::var_os(FILE).is_some()
    }

    pub fn is_released() -> bool {
        true
    }

    pub fn press(key: Key) -> std::io::Result<()> {
        let unit = match key {
            Key::Unit(unit) => unit,
            Key::Tab => u16::from(b'\t'),
        };
        let path = std::env::var_os(FILE).unwrap_or_default();
        let mut file = OpenOptions::new().create(true).append(true).open(path)?;
        file.write_all(&unit.to_le_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tab_separates_the_parts_and_nothing_submits_them() {
        let typed = keys(&["a€".into(), "x\r\n\ty😀".into()]);
        let units = |text: &str| text.encode_utf16().map(Key::Unit).collect::<Vec<_>>();
        assert_eq!(typed, [units("a€"), vec![Key::Tab], units("xy😀")].concat());
        assert!(keys(&[]).is_empty());
    }

    #[test]
    fn this_process_can_ask_for_its_own_rights() {
        let own = std::process::id();
        assert_eq!(has_admin_rights(own), has_admin_rights(own));
        assert!(has_admin_rights(u32::MAX));
    }
}
