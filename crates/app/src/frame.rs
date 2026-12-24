use std::cell::Cell;

use gpui_kit::*;
use raw_window_handle::HasWindowHandle;
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint},
    UI::{
        HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            GWL_EXSTYLE, GWL_STYLE, GetWindowLongPtrW, GetWindowPlacement, GetWindowRect,
            HTBOTTOMRIGHT, HTCAPTION, HTLEFT, IsIconic, IsWindowVisible, IsZoomed, MINMAXINFO,
            SW_SHOW, SW_SHOWMAXIMIZED, SW_SHOWMINNOACTIVE, SW_SHOWNOACTIVATE, SW_SHOWNORMAL,
            SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
            SetWindowLongPtrW, SetWindowPlacement, SetWindowPos, ShowWindow, WINDOW_EX_STYLE,
            WINDOW_STYLE, WINDOWPLACEMENT, WINDOWPLACEMENT_FLAGS, WM_GETMINMAXINFO, WM_NCDESTROY,
            WM_NCHITTEST, WPF_RESTORETOMAXIMIZED, WS_MAXIMIZEBOX, WS_THICKFRAME,
        },
    },
};

use crate::platform;

pub const LOCKED: Size<Pixels> = size(px(440.), px(520.));
const OPEN: Size<Pixels> = size(px(1080.), px(720.));
const SMALLEST_OPEN: Size<Pixels> = size(px(860.), px(560.));
const SUBCLASS: usize = 2;

#[derive(Clone, Copy)]
struct Before {
    locked: RECT,
    open: RECT,
    size: Size<Pixels>,
    maximized: bool,
}

thread_local! {
    static WANTED: Cell<bool> = const { Cell::new(true) };
    static LOCKED_NOW: Cell<bool> = const { Cell::new(true) };
    static BEFORE: Cell<Option<Before>> = const { Cell::new(None) };
}

pub fn install(window: &impl HasWindowHandle, cx: &App) {
    let Some(window) = platform::handle(window) else {
        return;
    };
    // SAFETY: `on_message` has the required signature and removes itself with the window.
    unsafe {
        let _ = SetWindowSubclass(window, Some(on_message), SUBCLASS, 0);
        allow_resizing(window, false);
    }
    cx.foreground_executor()
        .spawn(async move {
            // SAFETY: Windows checks the handle, and no borrow of the app is held here.
            unsafe { place(window, centered(LOCKED, bounds(window), window)) }
        })
        .detach();
}

pub fn is_small() -> bool {
    WANTED.get()
}

pub fn fit(window: &impl HasWindowHandle, locked: bool, cx: &App) {
    WANTED.set(locked);
    later(window, false, cx);
}

pub fn open(window: &impl HasWindowHandle, cx: &App) {
    later(window, true, cx);
}

fn later(window: &impl HasWindowHandle, show: bool, cx: &App) {
    if let Some(window) = platform::handle(window) {
        cx.foreground_executor()
            // SAFETY: Windows checks the handle, and no borrow of the app is held here.
            .spawn(async move { unsafe { change(window, show) } })
            .detach();
    }
}

unsafe fn change(window: HWND, show: bool) {
    unsafe {
        let visible = IsWindowVisible(window).as_bool();
        if WANTED.get() != LOCKED_NOW.get() && (visible || show) {
            switch(window, WANTED.get(), show);
        }
        if show {
            let _ = ShowWindow(window, SW_SHOW);
        }
    }
}

unsafe fn switch(window: HWND, lock: bool, show: bool) {
    unsafe {
        let mut placement = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        if GetWindowPlacement(window, &mut placement).is_err() {
            return;
        }
        let minimized = IsIconic(window).as_bool();
        let maximized = IsZoomed(window).as_bool()
            || minimized && placement.flags.contains(WPF_RESTORETOMAXIMIZED);
        let normal = shifted(placement.rcNormalPosition, 1);
        let seen = if minimized { normal } else { bounds(window) };
        let open = if maximized { normal } else { seen };

        let (target, maximize) = if lock {
            let size = inner_size(window, open);
            allow_resizing(window, false);
            let locked = centered(LOCKED, seen, window);
            BEFORE.set(Some(Before {
                locked,
                open,
                size,
                maximized,
            }));
            (locked, false)
        } else {
            allow_resizing(window, true);
            match BEFORE.take() {
                Some(before) if before.locked == seen => (before.open, before.maximized),
                Some(before) => (centered(before.size, seen, window), before.maximized),
                None => (centered(OPEN, seen, window), false),
            }
        };
        LOCKED_NOW.set(lock);

        if minimized || maximized || maximize {
            let stay_minimized = minimized && !show;
            placement.rcNormalPosition = shifted(target, -1);
            placement.showCmd = match (stay_minimized, maximize, show) {
                (true, ..) => SW_SHOWMINNOACTIVE,
                (_, true, _) => SW_SHOWMAXIMIZED,
                (_, _, true) => SW_SHOWNORMAL,
                _ => SW_SHOWNOACTIVATE,
            }
            .0 as u32;
            placement.flags = if stay_minimized && maximize {
                WPF_RESTORETOMAXIMIZED
            } else {
                WINDOWPLACEMENT_FLAGS(0)
            };
            let _ = SetWindowPlacement(window, &placement);
            let same = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
            let _ = SetWindowPos(window, None, 0, 0, 0, 0, same | SWP_FRAMECHANGED);
        } else {
            place(window, target);
        }
    }
}

unsafe fn place(window: HWND, to: RECT) {
    let (width, height) = (to.right - to.left, to.bottom - to.top);
    let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED;
    let _ = unsafe { SetWindowPos(window, None, to.left, to.top, width, height, flags) };
}

unsafe fn bounds(window: HWND) -> RECT {
    let mut rect = RECT::default();
    let _ = unsafe { GetWindowRect(window, &mut rect) };
    rect
}

unsafe fn allow_resizing(window: HWND, allowed: bool) {
    let resizing = (WS_THICKFRAME | WS_MAXIMIZEBOX).0 as isize;
    unsafe {
        let style = GetWindowLongPtrW(window, GWL_STYLE);
        let style = if allowed {
            style | resizing
        } else {
            style & !resizing
        };
        SetWindowLongPtrW(window, GWL_STYLE, style);
    }
}

unsafe fn scale(window: HWND) -> f32 {
    unsafe { GetDpiForWindow(window) as f32 / 96. }
}

unsafe fn border(window: HWND) -> (i32, i32) {
    let mut rect = RECT::default();
    unsafe {
        let style = WINDOW_STYLE(GetWindowLongPtrW(window, GWL_STYLE) as u32);
        let extended = WINDOW_EX_STYLE(GetWindowLongPtrW(window, GWL_EXSTYLE) as u32);
        let dpi = GetDpiForWindow(window);
        let _ = AdjustWindowRectExForDpi(&mut rect, style, false, extended, dpi);
    }
    (rect.right - rect.left, rect.bottom)
}

unsafe fn outer_size(window: HWND, inner: Size<Pixels>) -> (i32, i32) {
    let (scale, (across, below)) = unsafe { (scale(window), border(window)) };
    let real = |length: Pixels| (f32::from(length) * scale).round() as i32;
    (real(inner.width) + across, real(inner.height) + below)
}

unsafe fn inner_size(window: HWND, outer: RECT) -> Size<Pixels> {
    let (scale, (across, below)) = unsafe { (scale(window), border(window)) };
    size(
        px((outer.right - outer.left - across) as f32 / scale),
        px((outer.bottom - outer.top - below) as f32 / scale),
    )
}

unsafe fn monitor(around: RECT) -> MONITORINFO {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let monitor = MonitorFromPoint(middle(around), MONITOR_DEFAULTTONEAREST);
        let _ = GetMonitorInfoW(monitor, &mut info);
    }
    info
}

unsafe fn shifted(rect: RECT, direction: i32) -> RECT {
    let info = unsafe { monitor(rect) };
    let across = (info.rcWork.left - info.rcMonitor.left) * direction;
    let down = (info.rcWork.top - info.rcMonitor.top) * direction;
    RECT {
        left: rect.left + across,
        top: rect.top + down,
        right: rect.right + across,
        bottom: rect.bottom + down,
    }
}

unsafe fn centered(inner: Size<Pixels>, around: RECT, window: HWND) -> RECT {
    unsafe { within(outer_size(window, inner), around, monitor(around).rcWork) }
}

fn middle(rect: RECT) -> POINT {
    POINT {
        x: rect.left + (rect.right - rect.left) / 2,
        y: rect.top + (rect.bottom - rect.top) / 2,
    }
}

fn within((width, height): (i32, i32), around: RECT, screen: RECT) -> RECT {
    let middle = middle(around);
    let fitted = |start: i32, length: i32, from: i32, to: i32| start.min(to - length).max(from);
    let left = fitted(middle.x - width / 2, width, screen.left, screen.right);
    let top = fitted(middle.y - height / 2, height, screen.top, screen.bottom);
    RECT {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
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
        let result = DefSubclassProc(window, message, wparam, lparam);
        match message {
            WM_GETMINMAXINFO if !LOCKED_NOW.get() => {
                let info = &mut *(lparam.0 as *mut MINMAXINFO);
                let (x, y) = outer_size(window, SMALLEST_OPEN);
                info.ptMinTrackSize = POINT { x, y };
            }
            WM_NCHITTEST
                if LOCKED_NOW.get()
                    && (HTLEFT as isize..=HTBOTTOMRIGHT as isize).contains(&result.0) =>
            {
                return LRESULT(HTCAPTION as isize);
            }
            WM_NCDESTROY => {
                let _ = RemoveWindowSubclass(window, Some(on_message), SUBCLASS);
            }
            _ => {}
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::Foundation::RECT;

    use super::within;

    const SCREEN: RECT = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1040,
    };

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn stays_in_the_middle_and_on_the_screen() {
        let window = rect(400, 200, 1480, 920);
        assert_eq!(
            within((440, 520), window, SCREEN),
            rect(720, 300, 1160, 820)
        );
        let corner = rect(1500, 700, 1940, 1220);
        assert_eq!(
            within((1080, 720), corner, SCREEN),
            rect(840, 320, 1920, 1040)
        );
        let too_big = within((2000, 1200), window, SCREEN);
        assert_eq!((too_big.left, too_big.top), (0, 0));
    }
}
