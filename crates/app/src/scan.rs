use std::{thread, time::Duration};

use gpui_kit::{assets::IconName, component::button::Button, prelude::*, *};
use vault_core::otp::{self, OtpImport};

use crate::{app::PassLocker, platform};

const UNTIL_HIDDEN: Duration = Duration::from_millis(200);

pub type Found = Result<Vec<OtpImport>, String>;
pub type Then = fn(&mut PassLocker, Found, &mut Window, &mut Context<PassLocker>);

fn read_screens() -> Found {
    let screens = platform::screens();
    let results: Vec<_> = thread::scope(|scope| {
        let searches: Vec<_> = screens
            .into_iter()
            .map(|screen| {
                scope.spawn(move || {
                    otp::parse_qr_pixels(screen.width, screen.height, screen.brightness)
                })
            })
            .collect();
        let finished = searches.into_iter().map(|search| search.join());
        finished.filter_map(Result::ok).collect()
    });
    let mut found = Vec::new();
    let mut problem = "There is no readable QR code on the screen. Make it larger, and make sure that nothing covers it.".to_owned();
    for result in results {
        match result {
            Ok(imports) => found.extend(imports.into_iter().flatten()),
            Err(error) => problem = error.to_string(),
        }
    }
    if found.is_empty() {
        Err(problem)
    } else {
        Ok(found)
    }
}

fn read_clipboard(text: Option<String>) -> Found {
    if let Some(link) = text.filter(|text| text.trim_start().starts_with("otpauth")) {
        let import = otp::parse(&link).map_err(|error| error.to_string())?;
        return Ok(vec![import]);
    }
    let picture = platform::clipboard_picture().ok_or(
        "There is no picture in the clipboard. Press Win+Shift+S, select the QR code and try again.",
    )?;
    otp::parse_qr_image(&picture).map_err(|error| error.to_string())
}

#[cfg(feature = "ui-driver")]
fn read_test_picture() -> Option<Found> {
    let file = std::env::var_os("PASSLOCKER_TEST_SCAN")?;
    let read = std::fs::read(file).map_err(|error| error.to_string());
    Some(read.and_then(|bytes| otp::parse_qr_image(&bytes).map_err(|error| error.to_string())))
}

impl PassLocker {
    fn scan_screen(&mut self, then: Then, window: &mut Window, cx: &mut Context<Self>) {
        let _ = platform::set_capture_blocked(&*window, true);
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(UNTIL_HIDDEN).await;
            let read = cx.background_spawn(async {
                #[cfg(feature = "ui-driver")]
                if let Some(found) = read_test_picture() {
                    return found;
                }
                read_screens()
            });
            let found = read.await;
            this.update_in(cx, |this, window, cx| {
                this.restore_capture(window);
                then(this, found, window, cx);
            })
            .ok();
        })
        .detach();
    }

    fn scan_clipboard(&mut self, then: Then, window: &mut Window, cx: &mut Context<Self>) {
        let text = cx.read_from_clipboard().and_then(|item| item.text());
        let read = cx.background_spawn(async move {
            #[cfg(feature = "ui-driver")]
            if let Some(found) = read_test_picture() {
                return found;
            }
            read_clipboard(text)
        });
        cx.spawn_in(window, async move |this, cx| {
            let found = read.await;
            this.update_in(cx, |this, window, cx| then(this, found, window, cx))
                .ok();
        })
        .detach();
    }

    pub fn scan_buttons(then: Then, cx: &mut Context<Self>) -> [Button; 2] {
        [
            Button::new("scan-screen")
                .outline()
                .icon(IconName::ScanQrCode)
                .label("From the screen")
                .tooltip("Finds a QR code that is visible on one of your screens")
                .on_click(
                    cx.listener(move |this, _, window, cx| this.scan_screen(then, window, cx)),
                ),
            Button::new("scan-clipboard")
                .outline()
                .icon(IconName::ClipboardPaste)
                .label("From the clipboard")
                .tooltip("Reads a screenshot you made with Win+Shift+S")
                .on_click(
                    cx.listener(move |this, _, window, cx| this.scan_clipboard(then, window, cx)),
                ),
        ]
    }
}
