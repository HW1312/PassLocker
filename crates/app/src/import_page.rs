use std::path::PathBuf;

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Disableable, StyledExt, WindowExt,
        button::{Button, ButtonVariant, ButtonVariants},
        notification::Notification,
        spinner::Spinner,
        v_flex,
    },
    prelude::*,
    *,
};
use vault_core::{
    Error, Source, VaultData,
    import::{self, ImportPreview, ImportStatus, OtpTarget},
    otp::{self, OtpAccount, OtpImport},
    unix_now,
};

use crate::{
    app::{Main, PassLocker, Section},
    browsers::{self, ExportWatch},
    entries::page,
    platform,
    widgets::{card, heading, hint, row},
};

#[derive(Default)]
pub struct ImportState {
    csv: Option<CsvPreview>,
    otp: OtpPreview,
}

#[derive(Clone)]
struct CsvPreview {
    path: PathBuf,
    rows: ImportPreview,
    source: Option<Source>,
}

#[derive(Default)]
struct OtpPreview {
    found: Vec<OtpImport>,
    matched: Vec<(OtpAccount, OtpTarget)>,
    failed: Vec<String>,
    reading: bool,
}

const MOST_PARTS: u32 = 100;

fn passwords_count(count: usize) -> String {
    match count {
        1 => "1 password".into(),
        _ => format!("{count} passwords"),
    }
}

fn read_qr_files(paths: &[PathBuf]) -> (Vec<OtpImport>, Vec<String>) {
    let (mut found, mut failed) = (Vec::new(), Vec::new());
    for path in paths {
        let read = std::fs::read(path)
            .map_err(|error| error.to_string())
            .and_then(|bytes| otp::parse_qr_image(&bytes).map_err(|error| error.to_string()));
        match read {
            Ok(imports) => found.extend(imports),
            Err(error) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                failed.push(format!("{name}: {error}"));
            }
        }
    }
    (found, failed)
}

impl OtpPreview {
    fn add(&mut self, found: Vec<OtpImport>, failed: Vec<String>, data: &VaultData) {
        for import in found {
            if !self.found.contains(&import) {
                self.found.push(import);
            }
        }
        self.failed = failed;
        let accounts = self.found.iter().flat_map(|import| import.accounts.clone());
        self.matched = import::match_otp(accounts.collect(), data);
    }

    fn missing(&self) -> Option<String> {
        let parts: Vec<(u32, u32)> = self.found.iter().filter_map(|import| import.part).collect();
        let total = parts.iter().map(|(_, total)| *total).max()?;
        let missing: Vec<String> = (1..=total.min(MOST_PARTS))
            .filter(|number| !parts.iter().any(|(part, _)| part == number))
            .map(|number| number.to_string())
            .collect();
        let (last, others) = missing.split_last()?;
        Some(if others.is_empty() {
            format!("QR code {last} of {total} is still missing.")
        } else {
            format!(
                "QR codes {} and {last} of {total} are still missing.",
                others.join(", ")
            )
        })
    }

    fn warnings(&self) -> Vec<String> {
        let unsupported: usize = self.found.iter().map(|import| import.unsupported).sum();
        let unsupported = (unsupported > 0).then(|| {
            format!(
                "Accounts missing because their type is not supported (e.g. HOTP): {unsupported}."
            )
        });
        let mut warnings = self.failed.clone();
        warnings.extend(self.missing());
        warnings.extend(unsupported);
        warnings
    }
}

impl PassLocker {
    fn start_export(&mut self, source: Source, window: &mut Window, cx: &mut Context<Self>) {
        let Some(browser) = self
            .browsers
            .iter()
            .find(|browser| browser.name == source.browser)
        else {
            return;
        };
        let folders = platform::export_folders();
        let mut launch = true;
        #[cfg(feature = "ui-driver")]
        let folders = match std::env::var_os("PASSLOCKER_TEST_EXPORT_DIR") {
            Some(folder) => {
                launch = false;
                vec![folder.into()]
            }
            None => folders,
        };
        let watch = ExportWatch::new(source, browser.password_page, folders);
        if std::mem::take(&mut launch) {
            cx.write_to_clipboard(ClipboardItem::new_string(browser.password_page.to_owned()));
            if let Err(error) = browser.open_profile(&watch.source) {
                window.push_notification(
                    Notification::error(format!("{} could not be started: {error}", browser.name)),
                    cx,
                );
                return;
            }
        }
        self.export_watch = Some(watch);
        cx.notify();
    }

    pub fn poll_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(watch), Some(main)) = (
            &mut self.export_watch,
            match &mut self.screen {
                crate::app::Screen::Main(main) => Some(main),
                _ => None,
            },
        ) else {
            return;
        };
        if main.section != Section::Import || main.import.csv.is_some() {
            return;
        }
        for path in watch.poll() {
            match import::preview_csv_file(&path, &main.vault.data, unix_now()) {
                Ok(rows) => {
                    main.import.csv = Some(CsvPreview {
                        path,
                        rows,
                        source: Some(watch.source.clone()),
                    });
                    self.export_watch = None;
                    window.activate_window();
                    cx.notify();
                    return;
                }
                Err(Error::Import(_)) => watch.ignore(&path),
                Err(_) => {}
            }
        }
    }

    fn cancel_csv(&mut self, cx: &mut Context<Self>) {
        if let Some(csv) = self.main().and_then(|main| main.import.csv.take()) {
            self.leftover = Some(csv.path);
            cx.notify();
        }
    }

    fn pick_csv(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open CSV export".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(mut paths))) = chosen.await else {
                return;
            };
            let Some(path) = paths.pop() else { return };
            this.update_in(cx, |this, window, cx| this.preview_csv(path, window, cx))
                .ok();
        })
        .detach();
    }

    fn preview_csv(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(main) = self.main() else { return };
        match import::preview_csv_file(&path, &main.vault.data, unix_now()) {
            Ok(rows) => {
                main.import.csv = Some(CsvPreview {
                    path,
                    rows,
                    source: None,
                });
                let source = self.export_watch.take().map(|watch| watch.source);
                if let Some(csv) = self.main().and_then(|main| main.import.csv.as_mut()) {
                    csv.source = source;
                }
            }
            Err(error) => window.push_notification(Notification::error(error.to_string()), cx),
        }
        cx.notify();
    }

    fn apply_csv(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(csv) = self.main().and_then(|main| main.import.csv.take()) else {
            return;
        };
        let CsvPreview { path, rows, source } = csv.clone();
        let Some(added) = self.commit(window, cx, |vault| {
            rows.apply(&mut vault.data, source.as_ref(), unix_now())
        }) else {
            if let Some(main) = self.main() {
                main.import.csv = Some(csv);
            }
            return;
        };
        let added = passwords_count(added);
        match std::fs::remove_file(&path) {
            Ok(()) => window.push_notification(
                Notification::success(format!("{added} imported, CSV file deleted.")),
                cx,
            ),
            Err(error) => {
                self.leftover = Some(path);
                window.push_notification(
                    Notification::warning(format!(
                        "{added} imported, but the CSV file is still there: {error}"
                    )),
                    cx,
                );
            }
        }
    }

    fn delete_leftover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.leftover.clone() else {
            return;
        };
        let this = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (this, path) = (this.clone(), path.clone());
            alert
                .confirm()
                .title("Delete CSV file?")
                .description(format!(
                    "{} will be deleted without going to the recycle bin.",
                    path.display()
                ))
                .ok_text("Delete")
                .ok_variant(ButtonVariant::Danger)
                .cancel_text("Cancel")
                .on_ok(move |_, window, cx| {
                    let note = match std::fs::remove_file(&path) {
                        Ok(()) => {
                            this.update(cx, |this, cx| {
                                this.leftover = None;
                                cx.notify();
                            })
                            .ok();
                            Notification::success("CSV file deleted.")
                        }
                        Err(error) => Notification::error(format!("Not deleted: {error}")),
                    };
                    window.push_notification(note, cx);
                    true
                })
        });
    }

    pub fn pick_otp_images(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(feature = "ui-driver")]
        if let Some(folder) = std::env::var_os("PASSLOCKER_TEST_QR_DIR") {
            let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
            let paths = files.map(|file| file.path()).collect();
            return self.read_otp_images(paths, window, cx);
        }
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Open QR images".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                this.read_otp_images(paths, window, cx)
            })
            .ok();
        })
        .detach();
    }

    fn read_otp_images(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(main) = self.main() else { return };
        main.import.otp.reading = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let (found, failed) = cx
                .background_spawn(async move { read_qr_files(&paths) })
                .await;
            this.update(cx, |this, cx| {
                let Some(main) = this.main() else { return };
                main.import.otp.reading = false;
                main.import.otp.add(found, failed, &main.vault.data);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn apply_otp(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(preview) = self.main().map(|main| std::mem::take(&mut main.import.otp)) else {
            return;
        };
        let matched = preview.matched.clone();
        match self.commit(window, cx, |vault| {
            import::apply_otp(matched, &mut vault.data, unix_now())
        }) {
            Some(changed) => {
                self.go_to(Section::Authenticator, None, window, cx);
                window.push_notification(
                    Notification::success(format!("Codes imported: {changed}")),
                    cx,
                );
            }
            None => {
                if let Some(main) = self.main() {
                    main.import.otp = preview;
                }
            }
        }
    }

    fn profile_list(&self, main: &Main, cx: &mut Context<Self>) -> Div {
        let imported = main.vault.data.sources();
        let mut list = v_flex().w_full().gap_2();
        for browser in &self.browsers {
            for source in &browser.profiles {
                let count = imported
                    .iter()
                    .find(|(known, _)| known.is_same_profile(source))
                    .map_or(0, |(_, count)| *count);
                let detail = if count == 0 {
                    browser.name.to_owned()
                } else {
                    format!("{} · {} imported", browser.name, passwords_count(count))
                };
                let clicked = source.clone();
                list = list.child(
                    row()
                        .w_full()
                        .gap_3()
                        .child(browsers::icon(&self.browsers, browser.name, cx))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(div().w_full().truncate().child(source.name.clone()))
                                .child(hint(detail, cx)),
                        )
                        .child(
                            Button::new(SharedString::from(format!(
                                "import-{}-{}",
                                source.browser, source.profile
                            )))
                            .outline()
                            .label(if count == 0 { "Import" } else { "Import again" })
                            .accessibility_label(format!(
                                "Import from {} – {}",
                                browser.name, source.name
                            ))
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.start_export(clicked.clone(), window, cx)
                                },
                            )),
                        ),
                );
            }
        }
        list
    }

    fn waiting_for_export(&self, watch: &ExportWatch, cx: &mut Context<Self>) -> Div {
        let step = |number: &'static str, text: String| {
            row()
                .w_full()
                .items_start()
                .child(div().flex_none().child(number))
                .child(div().flex_1().min_w_0().child(text))
        };
        let page = watch.password_page;
        v_flex()
            .w_full()
            .gap_3()
            .child(
                row()
                    .child(browsers::icon(&self.browsers, &watch.source.browser, cx))
                    .child(format!(
                        "{} – {} is now open. Over there:",
                        watch.source.browser, watch.source.name
                    )),
            )
            .child(step(
                "1.",
                format!("Click the address bar and press Ctrl+V, then Enter. Already copied: {page}"),
            ))
            .child(step(
                "2.",
                "Export the passwords there and confirm with Windows. If the option is missing, this profile has no saved passwords.".into(),
            ))
            .child(step(
                "3.",
                "Save the file to Downloads, the desktop or Documents. PassLocker finds it on its own.".into(),
            ))
            .child(
                row()
                    .child(Spinner::new())
                    .child(hint("Waiting for the export …", cx)),
            )
            .child(
                row()
                    .child(
                        Button::new("copy-page")
                            .outline()
                            .icon(IconName::Copy)
                            .label("Copy address again")
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(page.to_owned()))
                            }),
                    )
                    .child(
                        Button::new("pick-csv")
                            .outline()
                            .label("Choose file yourself …")
                            .on_click(cx.listener(|this, _, window, cx| this.pick_csv(window, cx))),
                    )
                    .child(
                        Button::new("cancel-export")
                            .ghost()
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.export_watch = None;
                                cx.notify();
                            })),
                    ),
            )
    }

    pub fn import_page(&self, main: &Main, cx: &mut Context<Self>) -> impl IntoElement {
        let state = &main.import;
        let mut csv = card(cx)
            .child(div().font_semibold().child("Passwords from your browser"))
            .child(hint(
                "Browsers only hand out passwords after you confirm it there. PassLocker opens the profile and then imports the export.",
                cx,
            ));
        if let Some(CsvPreview {
            path,
            rows: preview,
            source,
        }) = &state.csv
        {
            let new = preview.count(ImportStatus::New);
            let conflicts = preview.count(ImportStatus::Conflict);
            csv = csv
                .children(source.as_ref().map(|source| {
                    row()
                        .child(browsers::icon(&self.browsers, &source.browser, cx))
                        .child(format!("{} – {}", source.browser, source.name))
                }))
                .child(hint(path.file_name().unwrap_or_default().to_string_lossy().into_owned(), cx))
                .child(
                    v_flex()
                        .child(format!("{new} new"))
                        .child(format!("{} already in the vault, no duplicate added", preview.count(ImportStatus::Duplicate)))
                        .when(conflicts > 0, |lines| {
                            lines.child(div().text_color(cx.theme().warning).child(format!(
                                "{conflicts} with the same account but a different password. Both versions are kept."
                            )))
                        })
                        .when(preview.empty_rows > 0, |lines| {
                            lines.child(format!("{} without login details, will be skipped", preview.empty_rows))
                        }),
                )
                .child(
                    row()
                        .child(
                            Button::new("apply-csv")
                                .primary()
                                .label("Import and delete CSV file")
                                .on_click(cx.listener(|this, _, window, cx| this.apply_csv(window, cx))),
                        )
                        .child(Button::new("cancel-csv").ghost().label("Cancel").on_click(
                            cx.listener(|this, _, _, cx| this.cancel_csv(cx)),
                        )),
                );
        } else if let Some(watch) = &self.export_watch {
            csv = csv.child(self.waiting_for_export(watch, cx));
        } else {
            csv = csv.child(self.profile_list(main, cx)).child(
                row().child(
                    Button::new("pick-csv")
                        .outline()
                        .icon(IconName::FileText)
                        .label("Choose another CSV file …")
                        .on_click(cx.listener(|this, _, window, cx| this.pick_csv(window, cx))),
                ),
            );
        }
        if let Some(path) = &self.leftover {
            csv = csv
                .child(
                    div()
                        .text_color(cx.theme().warning)
                        .child("This file still contains your passwords unencrypted:"),
                )
                .child(hint(path.display().to_string(), cx))
                .child(
                    row().child(
                        Button::new("delete-csv")
                            .danger()
                            .icon(IconName::Trash)
                            .label("Delete CSV file …")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.delete_leftover(window, cx)),
                            ),
                    ),
                );
        }

        let mut warnings_hint = None;
        let mut otp = card(cx)
            .child(div().font_semibold().child("Codes from Google Authenticator"))
            .child(hint(
                "In the app, choose “Transfer accounts → Export accounts” and get the QR codes onto your PC as images. You can choose several images at once. Delete the images afterwards, they contain your OTP secrets.",
                cx,
            ));
        let preview = &state.otp;
        let changes = preview
            .matched
            .iter()
            .filter(|(_, target)| *target != OtpTarget::Duplicate)
            .count();
        let started = !preview.matched.is_empty();
        let warnings = preview.warnings();
        if !preview.failed.is_empty() {
            warnings_hint = Some(hint(
                "For a photo, let one QR code fill the picture, hold the camera straight and avoid reflections. If your phone allows it, a screenshot works best.",
                cx,
            ));
        }
        otp = otp
            .children(preview.matched.iter().map(|(account, target)| {
                let effect = match target {
                    OtpTarget::Attach(id) => format!(
                        "→ added to “{}”",
                        main.vault
                            .data
                            .get(*id)
                            .map_or("?", |entry| entry.title.as_str())
                    ),
                    OtpTarget::New => "→ new entry".into(),
                    OtpTarget::Duplicate => "already in the vault".into(),
                };
                row()
                    .w_full()
                    .justify_between()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(format!("{} {}", account.issuer, account.account)),
                    )
                    .child(hint(effect, cx).flex_none())
            }))
            .children(
                warnings
                    .into_iter()
                    .map(|warning| div().text_color(cx.theme().warning).child(warning)),
            )
            .children(warnings_hint)
            .child(
                row()
                    .when(started, |buttons| {
                        buttons.child(
                            Button::new("apply-otp")
                                .primary()
                                .label(format!("Import {changes}"))
                                .disabled(changes == 0 || preview.reading)
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.apply_otp(window, cx)),
                                ),
                        )
                    })
                    .child(
                        Button::new("pick-otp")
                            .outline()
                            .icon(IconName::QrCode)
                            .label(if started {
                                "Add more images …"
                            } else {
                                "Choose QR images …"
                            })
                            .loading(preview.reading)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.pick_otp_images(window, cx)),
                            ),
                    )
                    .when(started, |buttons| {
                        buttons.child(Button::new("cancel-otp").ghost().label("Cancel").on_click(
                            cx.listener(|this, _, _, cx| {
                                if let Some(main) = this.main() {
                                    main.import.otp = OtpPreview::default();
                                    cx.notify();
                                }
                            }),
                        ))
                    }),
            );
        page("import").child(
            v_flex()
                .w_full()
                .max_w(px(640.))
                .gap_4()
                .p_6()
                .child(heading("Import"))
                .child(csv)
                .child(otp)
                .child(hint(
                    "Only delete the passwords in your browser after you have checked that everything arrived here.",
                    cx,
                )),
        )
    }

    #[cfg(feature = "ui-driver")]
    pub fn load_test_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = std::env::var_os("PASSLOCKER_TEST_CSV") {
            self.preview_csv(path.into(), window, cx);
        }
    }
}
