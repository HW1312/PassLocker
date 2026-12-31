use std::path::PathBuf;

use gpui_kit::{
    assets::IconName,
    component::{
        Sizable, WindowExt,
        button::{Button, ButtonVariant},
        input::{Input, InputState},
        notification::Notification,
        switch::Switch,
        v_flex,
    },
    prelude::*,
    *,
};
use vault_core::{Error, KdfParams};

use crate::{
    app::{Main, PassLocker, Screen},
    gate::{ShowRecoveryKey, format_stamp, on_enter},
    navigation::{self, Design},
    panels::{page_columns, rows, section, segments, setting, side_by_side, wide_page},
    widgets::{heading, hint, labeled, page_title, password_input, read_secret, row},
};

#[derive(Clone, Copy)]
enum Dialog {
    MasterPassword,
    RecoveryKey,
}

pub struct SettingsState {
    dialog: Option<Dialog>,
    current: Entity<InputState>,
    new: Entity<InputState>,
    repeat: Entity<InputState>,
    recovery_password: Entity<InputState>,
    _subscriptions: [Subscription; 2],
}

impl SettingsState {
    pub fn is_open(&self) -> bool {
        self.dialog.is_some()
    }

    pub fn new(window: &mut Window, cx: &mut Context<PassLocker>) -> Self {
        let repeat = password_input("", window, cx);
        let recovery_password = password_input("", window, cx);
        let subscriptions = [
            on_enter(&repeat, window, cx, PassLocker::change_master_password),
            on_enter(
                &recovery_password,
                window,
                cx,
                PassLocker::renew_recovery_key,
            ),
        ];
        Self {
            dialog: None,
            current: password_input("", window, cx),
            new: password_input("At least 12 characters", window, cx),
            repeat,
            recovery_password,
            _subscriptions: subscriptions,
        }
    }
}

const AUTO_LOCK_CHOICES: [u64; 5] = [1, 5, 15, 30, 60];

const BACKUPS_TO_SHOW: usize = 5;

impl PassLocker {
    fn set_auto_lock(&mut self, minutes: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .main()
            .is_some_and(|main| main.vault.data.auto_lock_minutes() != minutes)
        {
            self.commit(window, cx, |vault| {
                vault.data.set_auto_lock_minutes(minutes);
                Ok(())
            });
        }
    }

    fn set_screenshots_blocked(
        &mut self,
        blocked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit(window, cx, |vault| {
            vault.data.allow_screenshots = !blocked;
            Ok(())
        });
    }

    fn change_master_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(main) = self.main() else { return };
        let settings = &main.settings;
        let (current, new) = (
            read_secret(&settings.current, cx),
            read_secret(&settings.new, cx),
        );
        if new != read_secret(&settings.repeat, cx) {
            window.push_notification(
                Notification::error("The two new passwords do not match."),
                cx,
            );
            return;
        }
        let changed = self.commit(window, cx, |vault| {
            vault.verify_password(current.expose())?;
            vault.change_password(new.expose(), KdfParams::RECOMMENDED)
        });
        if changed.is_some() {
            let fresh = SettingsState::new(window, cx);
            if let Some(main) = self.main() {
                main.settings = fresh;
            }
            window.push_notification(Notification::success("Master password changed."), cx);
        }
    }

    fn renew_recovery_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(main) = self.main() else { return };
        let password = read_secret(&main.settings.recovery_password, cx);
        let renewed = self.commit(window, cx, |vault| {
            vault.verify_password(password.expose())?;
            vault.replace_recovery_key()
        });
        let Some(key) = renewed else { return };
        let screen = std::mem::replace(&mut self.screen, Screen::Fatal(String::new()));
        if let Screen::Main(main) = screen {
            self.screen = Screen::ShowRecoveryKey(ShowRecoveryKey::new(main.vault, &key));
            self.sync_capture(window, cx);
        }
    }

    fn restore_open(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let read = std::fs::read(&path).map_err(Error::from);
        let restored = self
            .main()
            .map(|main| read.and_then(|bytes| main.vault.read_backup(&bytes)));
        let data = match restored {
            Some(Ok(data)) => data,
            Some(Err(error)) => {
                window.push_notification(Notification::error(error.to_string()), cx);
                return;
            }
            None => return,
        };
        let (stamp, count) = (format_stamp(&path), data.active().count());
        let this = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (this, data) = (this.clone(), data.clone());
            alert
                .confirm()
                .title("Restore this backup?")
                .description(format!(
                    "The state before the change on {stamp} has {count} entries and replaces the current one. The current state is backed up first."
                ))
                .ok_text("Restore")
                .ok_variant(ButtonVariant::Primary)
                .cancel_text("Cancel")
                .on_ok(move |_, window, cx| {
                    let data = data.clone();
                    this.update(cx, |this, cx| {
                        let restored = this.commit(window, cx, |vault| {
                            vault.data = data;
                            Ok(())
                        });
                        if restored.is_some() {
                            window.push_notification(Notification::success("Backup restored."), cx);
                        }
                    })
                    .ok();
                    true
                })
        });
    }

    fn open_dialog(&mut self, dialog: Dialog, window: &mut Window, cx: &mut Context<Self>) {
        let mut settings = SettingsState::new(window, cx);
        settings.dialog = Some(dialog);
        let first = match dialog {
            Dialog::MasterPassword => &settings.current,
            Dialog::RecoveryKey => &settings.recovery_password,
        };
        first.update(cx, |input, cx| input.focus(window, cx));
        if let Some(main) = self.main() {
            main.settings = settings;
            cx.notify();
        }
    }

    pub fn close_settings_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .main()
            .is_some_and(|main| main.settings.dialog.is_some())
        {
            let fresh = SettingsState::new(window, cx);
            if let Some(main) = self.main() {
                main.settings = fresh;
            }
        }
    }

    pub fn settings_dialog(
        &self,
        main: &Main,
        cx: &mut Context<Self>,
    ) -> Option<(&'static str, Div, Button)> {
        let settings = &main.settings;
        let content = |title: &'static str, text: &'static str, cx: &App| {
            v_flex()
                .w_full()
                .gap_4()
                .p_6()
                .child(heading(title).mr_7())
                .child(hint(text, cx))
        };
        Some(match settings.dialog? {
            Dialog::MasterPassword => {
                let title = "Change master password";
                (
                    title,
                    content(
                        title,
                        "Older backups can still be opened with the old password.",
                        cx,
                    )
                    .child(labeled(
                        "Current password",
                        Input::new(&settings.current).id("current").mask_toggle(),
                        cx,
                    ))
                    .child(labeled(
                        "New password",
                        Input::new(&settings.new).id("new").mask_toggle(),
                        cx,
                    ))
                    .child(labeled(
                        "Repeat new password",
                        Input::new(&settings.repeat).id("repeat").mask_toggle(),
                        cx,
                    )),
                    Button::new("change-password").label("Save").on_click(
                        cx.listener(|this, _, window, cx| this.change_master_password(window, cx)),
                    ),
                )
            }
            Dialog::RecoveryKey => {
                let title = "New recovery key";
                (
                    title,
                    content(
                        title,
                        "The old one then stops working, except for older backups. You see the new one right after this.",
                        cx,
                    )
                    .child(labeled(
                        "Master password to confirm",
                        Input::new(&settings.recovery_password)
                            .id("recovery-password")
                            .mask_toggle(),
                        cx,
                    )),
                    Button::new("renew-key").label("Generate new key").on_click(
                        cx.listener(|this, _, window, cx| this.renew_recovery_key(window, cx)),
                    ),
                )
            }
        })
    }

    fn security_section(&self, main: &Main, cx: &mut Context<Self>) -> Div {
        let minutes = main.vault.data.auto_lock_minutes();
        let times = AUTO_LOCK_CHOICES.map(|option| {
            let button = Button::new(("auto-lock", option as usize))
                .label(format!("{option} min"))
                .on_click(
                    cx.listener(move |this, _, window, cx| this.set_auto_lock(option, window, cx)),
                );
            (button, option == minutes)
        });
        let open = |id: &'static str, label: &'static str, dialog: Dialog| {
            Button::new(id)
                .outline()
                .label(label)
                .on_click(
                    cx.listener(move |this, _, window, cx| this.open_dialog(dialog, window, cx)),
                )
                .into_any_element()
        };
        let lock = v_flex()
            .gap_3()
            .child(setting(
                IconName::Timer,
                "Lock automatically",
                "After this time without input, even with the window closed. Win+L always locks it too.",
                None,
                cx,
            ))
            .child(segments(times, cx));
        let screenshots = setting(
            IconName::CameraOff,
            "Block screenshots",
            "Hides PassLocker in screenshots, recordings and screen sharing. The recovery key always stays hidden.",
            Some(
                Switch::new("block-screenshots")
                    .accessibility_label("Block screenshots")
                    .checked(!main.vault.data.allow_screenshots)
                    .on_change(cx.listener(|this, blocked: &bool, window, cx| {
                        this.set_screenshots_blocked(*blocked, window, cx)
                    }))
                    .into_any_element(),
            ),
            cx,
        );
        let password = setting(
            IconName::KeyRound,
            "Master password",
            "Opens your vault.",
            Some(open(
                "open-change-password",
                "Change …",
                Dialog::MasterPassword,
            )),
            cx,
        );
        let recovery = setting(
            IconName::LifeBuoy,
            "Recovery key",
            "For when you forget the master password.",
            Some(open("open-renew-key", "New key …", Dialog::RecoveryKey)),
            cx,
        );
        section(
            "Security",
            None,
            rows([lock, screenshots, password, recovery], cx),
            cx,
        )
    }

    fn design_setting(&self, cx: &mut Context<Self>) -> Div {
        let choices = Design::ALL.map(|option| {
            let button = Button::new(option.label())
                .label(option.label())
                .on_click(cx.listener(move |this, _, _, cx| this.set_design(option, cx)));
            (button, option == navigation::design())
        });
        v_flex()
            .gap_3()
            .child(setting(
                IconName::Palette,
                "Design",
                "New shows a list with the details beside it. Classic shows cards and opens the details in a window.",
                None,
                cx,
            ))
            .child(segments(choices, cx))
    }

    fn backups_section(&self, cx: &mut Context<Self>) -> Div {
        let backups = self
            .store
            .as_ref()
            .and_then(|store| store.backups().ok())
            .unwrap_or_default();
        let about = setting(
            IconName::DatabaseBackup,
            "Saved automatically",
            "Every time you save, the previous state is kept encrypted. The time shows when it was replaced.",
            None,
            cx,
        );
        let newest = backups.into_iter().take(BACKUPS_TO_SHOW).enumerate();
        let newest = newest.map(|(index, path)| {
            row()
                .justify_between()
                .child(div().text_sm().child(format_stamp(&path)))
                .child(
                    Button::new(("restore-backup", index))
                        .outline()
                        .small()
                        .label("Restore …")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.restore_open(path.clone(), window, cx)
                        })),
                )
        });
        let items: Vec<Div> = std::iter::once(about).chain(newest).collect();
        section("Backups", None, rows(items, cx), cx)
    }

    pub fn settings_page(
        &self,
        main: &Main,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let security = self.security_section(main, cx).into_any_element();
        let general = [self.design_setting(cx), self.quick_search_setting(cx)]
            .into_iter()
            .chain(self.startup_setting(cx));
        let general: Vec<Div> = general.collect();
        let general = section("General", None, rows(general, cx), cx).into_any_element();
        let browser = self.extension_section(main, cx).into_any_element();
        let updates = self.updates_section(main, cx).into_any_element();
        let backups = self.backups_section(cx).into_any_element();
        let columns = match page_columns(window, 3) {
            1 => vec![vec![security, general, browser, updates, backups]],
            2 => vec![vec![security, backups], vec![general, browser, updates]],
            _ => vec![
                vec![security],
                vec![general, updates],
                vec![browser, backups],
            ],
        };
        wide_page(
            "settings",
            Some(row().child(page_title("Settings"))),
            side_by_side(columns),
        )
    }
}
