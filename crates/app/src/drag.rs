use std::cell::Cell;

use gpui_kit::{prelude::*, *};
use raw_window_handle::HasWindowHandle;
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    UI::{
        Input::KeyboardAndMouse::{GetKeyState, ReleaseCapture, VK_LBUTTON},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            GetMessagePos, HTCAPTION, PostMessageW, SC_MOVE, WM_APP, WM_ENTERSIZEMOVE,
            WM_EXITSIZEMOVE, WM_LBUTTONUP, WM_MOVE, WM_NCDESTROY, WM_SYSCOMMAND,
        },
    },
};

use crate::platform;

const START_DISTANCE: f64 = 4.;
const START_MOVE: u32 = WM_APP + 0x51;
const SUBCLASS: usize = 1;
const FAR_OUTSIDE: LPARAM = LPARAM(0x8001_8001);

thread_local! {
    static PRESSED_AT: Cell<Option<Point<Pixels>>> = const { Cell::new(None) };
    static MOVING: Cell<bool> = const { Cell::new(false) };
    static LAST_MOVE: Cell<Option<LPARAM>> = const { Cell::new(None) };
}

pub fn install(window: &impl HasWindowHandle) {
    if let Some(window) = platform::handle(window) {
        // SAFETY: `on_message` has the required signature and removes itself with the window.
        let _ = unsafe { SetWindowSubclass(window, Some(on_message), SUBCLASS, 0) };
    }
}

pub fn press(event: &MouseDownEvent, window: &Window) {
    if !window.default_prevented() {
        PRESSED_AT.set(Some(event.position));
    }
}

pub fn drag_anywhere() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |_, _, window, _| {
            window.on_mouse_event(|event: &MouseDownEvent, phase, window, _| {
                if phase.capture() {
                    PRESSED_AT.set(None);
                } else if event.button == MouseButton::Left {
                    press(event, window);
                }
            });
            window.on_mouse_event(|event: &MouseMoveEvent, phase, window, _| {
                if !phase.bubble() {
                    return;
                }
                if event.pressed_button != Some(MouseButton::Left) {
                    PRESSED_AT.set(None);
                }
                let far = PRESSED_AT
                    .get()
                    .is_some_and(|start| (event.position - start).magnitude() >= START_DISTANCE);
                if far && let Some(window) = platform::handle(&*window) {
                    PRESSED_AT.set(None);
                    // SAFETY: Only queues a message for the open window.
                    let _ = unsafe { PostMessageW(Some(window), START_MOVE, WPARAM(0), LPARAM(0)) };
                }
            });
        },
    )
    .absolute()
    .size_0()
}

extern "system" fn on_message(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: Windows calls this for the window it was installed on, with the original values.
    unsafe {
        match message {
            START_MOVE => {
                if GetKeyState(VK_LBUTTON.0.into()) < 0 {
                    let mouse = LPARAM(GetMessagePos() as i32 as isize);
                    let _ = ReleaseCapture();
                    let by_mouse = WPARAM((SC_MOVE | HTCAPTION) as usize);
                    DefSubclassProc(window, WM_SYSCOMMAND, by_mouse, mouse);
                    DefSubclassProc(window, WM_LBUTTONUP, WPARAM(0), FAR_OUTSIDE);
                }
                return LRESULT(0);
            }
            WM_ENTERSIZEMOVE => {
                MOVING.set(true);
                LAST_MOVE.set(None);
            }
            WM_MOVE if MOVING.get() => {
                LAST_MOVE.set(Some(lparam));
                return LRESULT(0);
            }
            WM_EXITSIZEMOVE => {
                MOVING.set(false);
                if let Some(position) = LAST_MOVE.take() {
                    DefSubclassProc(window, WM_MOVE, WPARAM(0), position);
                }
            }
            WM_NCDESTROY => {
                let _ = RemoveWindowSubclass(window, Some(on_message), SUBCLASS);
            }
            _ => {}
        }
        DefSubclassProc(window, message, wparam, lparam)
    }
}
