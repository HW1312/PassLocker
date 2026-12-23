use std::{cell::RefCell, path::Path};

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_SETVERSION,
                NIN_SELECT, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, NOTIFYICONDATAW_0,
                Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                AllowSetForegroundWindow, AppendMenuW, CreatePopupMenu, CreateWindowExW,
                DefWindowProcW, DestroyMenu, DestroyWindow, FindWindowW, GetCursorPos,
                GetSystemMetrics, GetWindowThreadProcessId, HICON, IMAGE_ICON, LR_SHARED,
                LoadImageW, MF_SEPARATOR, MF_STRING, PostMessageW, RegisterClassW,
                RegisterWindowMessageW, SM_CXSMICON, SM_CYSMICON, SetForegroundWindow,
                SetMenuDefaultItem, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu,
                WINDOW_EX_STYLE, WM_APP, WM_CONTEXTMENU, WNDCLASSW, WS_POPUP,
            },
        },
    },
    core::{PCWSTR, Result, w},
};

use crate::platform::wide;

const CLASS: PCWSTR = w!("PassLockerTray");
const ICON_EVENT: u32 = WM_APP + 1;
const OPEN_WINDOW: u32 = WM_APP + 2;
const KEYBOARD_SELECT: u32 = NIN_SELECT | 1;
const EMBEDDED_ICON: PCWSTR = PCWSTR(1 as _);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    Open,
    Lock,
    Quit,
}

const MENU: [(TrayEvent, PCWSTR); 3] = [
    (TrayEvent::Open, w!("Open PassLocker")),
    (TrayEvent::Lock, w!("Lock")),
    (TrayEvent::Quit, w!("Quit")),
];

type Listener = Box<dyn Fn(TrayEvent)>;

thread_local! {
    static LISTENER: RefCell<Option<Listener>> = const { RefCell::new(None) };
}

pub struct Tray(HWND);

impl Tray {
    pub fn new(directory: &Path, listener: impl Fn(TrayEvent) + 'static) -> Result<Self> {
        let name = window_name(directory);
        // SAFETY: `on_message` has the required signature, and `name` outlives the call.
        let tray = unsafe {
            let program = GetModuleHandleW(None)?;
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(on_message),
                hInstance: program.into(),
                lpszClassName: CLASS,
                ..Default::default()
            });
            Self(CreateWindowExW(
                WINDOW_EX_STYLE(0),
                CLASS,
                PCWSTR(name.as_ptr()),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(program.into()),
                None,
            )?)
        };
        add_icon(tray.0)?;
        LISTENER.set(Some(Box::new(listener)));
        Ok(tray)
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        LISTENER.set(None);
        // SAFETY: The window belongs to this tray and is destroyed exactly once.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &icon(self.0));
            let _ = DestroyWindow(self.0);
        }
    }
}

pub fn open_running(directory: &Path) -> bool {
    let name = window_name(directory);
    // SAFETY: `name` outlives the calls, and `process` is a valid target.
    unsafe {
        let Ok(window) = FindWindowW(CLASS, PCWSTR(name.as_ptr())) else {
            return false;
        };
        let mut process = 0;
        GetWindowThreadProcessId(window, Some(&mut process));
        let _ = AllowSetForegroundWindow(process);
        PostMessageW(Some(window), OPEN_WINDOW, WPARAM(0), LPARAM(0)).is_ok()
    }
}

fn window_name(directory: &Path) -> Vec<u16> {
    let directory = std::path::absolute(directory).unwrap_or_else(|_| directory.to_owned());
    wide(directory.to_string_lossy().to_lowercase())
}

fn icon(window: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: 1,
        Anonymous: NOTIFYICONDATAW_0 {
            uVersion: NOTIFYICON_VERSION_4,
        },
        ..Default::default()
    }
}

fn add_icon(window: HWND) -> Result<()> {
    let mut data = icon(window);
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
    data.uCallbackMessage = ICON_EVENT;
    let tip = wide("PassLocker");
    data.szTip[..tip.len()].copy_from_slice(&tip);
    // SAFETY: `data` states its real size, and the shared icon is never freed.
    unsafe {
        let (width, height) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
        let program = GetModuleHandleW(None)?.into();
        let image = LoadImageW(
            Some(program),
            EMBEDDED_ICON,
            IMAGE_ICON,
            width,
            height,
            LR_SHARED,
        )?;
        data.hIcon = HICON(image.0);
        Shell_NotifyIconW(NIM_ADD, &data).ok()?;
        Shell_NotifyIconW(NIM_SETVERSION, &data).ok()
    }
}

fn choose(window: HWND) -> Option<TrayEvent> {
    // SAFETY: The menu is destroyed exactly once, after it has closed.
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        for (index, (event, label)) in MENU.into_iter().enumerate() {
            if event == TrayEvent::Quit {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            }
            let _ = AppendMenuW(menu, MF_STRING, index + 1, label);
        }
        let _ = SetMenuDefaultItem(menu, 1, 0);
        let mut mouse = POINT::default();
        let _ = GetCursorPos(&mut mouse);
        let _ = SetForegroundWindow(window);
        let flags = TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY;
        let chosen = TrackPopupMenu(menu, flags, mouse.x, mouse.y, None, window, None).0;
        let _ = DestroyMenu(menu);
        let index = usize::try_from(chosen).ok()?.checked_sub(1)?;
        MENU.get(index).map(|(event, _)| *event)
    }
}

fn send(event: TrayEvent) {
    LISTENER.with_borrow(|listener| {
        if let Some(listener) = listener {
            listener(event);
        }
    });
}

extern "system" fn on_message(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        OPEN_WINDOW => send(TrayEvent::Open),
        ICON_EVENT => match lparam.0 as u32 & 0xFFFF {
            NIN_SELECT | KEYBOARD_SELECT => send(TrayEvent::Open),
            WM_CONTEXTMENU => {
                if let Some(event) = choose(window) {
                    send(event);
                }
            }
            _ => {}
        },
        // SAFETY: Passes on the values Windows called with.
        _ => unsafe {
            if message == RegisterWindowMessageW(w!("TaskbarCreated")) {
                let _ = add_icon(window);
            }
            return DefWindowProcW(window, message, wparam, lparam);
        },
    }
    LRESULT(0)
}
