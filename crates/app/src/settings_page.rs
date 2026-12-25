use std::path::PathBuf;

use gpui_kit::{
    component::{
        StyledExt, WindowExt,
        button::{Button, ButtonVariant, ButtonVariants},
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
    entries::page,
    gate::{ShowRecoveryKey, format_stamp},
    widgets::{card, choice, heading, hint, labeled, password_input, read_secret, row},
};

pub struct SettingsState {
    current: Entity<InputState>,
    new: Entity<InputState>,
    repeat: Entity<InputState>,
    recovery_password: Entity<InputState>,
}

impl SettingsState {
    pub fn new(window: &mut Window, cx: &mut Context<PassLocker>) -> Self {
        Self {
            current: password_input("", window, cx),
            new: password_input("At least 12 characters", window, cx),
            repeat: password_input("", window, cx),
            recovery_password: password_input("", window, cx),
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

    pub fn settings_page(&self, main: &Main, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = &main.settings;
        let title = |text: &'static str| div().font_semibold().child(text);
        let backups = self
            .store
            .as_ref()
            .and_then(|store| store.backups().ok())
            .unwrap_or_default();
        let minutes = main.vault.data.auto_lock_minutes();
        page("settings").child(
            v_flex()
                .w_full()
                .max_w(px(640.))
                .gap_4()
                .p_6()
                .child(heading("Settings"))
                .child(
                    card(cx)
                        .child(title("Lock automatically"))
                        .child(hint("After this many minutes without input in PassLocker. It always locks immediately together with Windows (Win+L). Closing the window keeps PassLocker running next to the clock, where this still applies. Right-click its icon to lock or quit.", cx))
                        .child(row().children(
                            AUTO_LOCK_CHOICES.map(|option| {
                                choice(
                                    Button::new(("auto-lock", option as usize))
                                        .label(format!("{option} min")),
                                    option == minutes,
                                    cx,
                                )
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.set_auto_lock(option, window, cx)
                                    }))
                            }),
                        )),
                )
                .child(self.quick_search_card(cx))
                .children(self.startup_card(cx))
                .child(
                    card(cx)
                        .child(title("Screenshots"))
                        .child(hint("While this is on, PassLocker does not show up in screenshots, recordings or screen sharing. If you turn it off, other programs can capture what is visible here. This also applies to the unlock screen. The recovery key always stays protected.", cx))
                        .child(
                            Switch::new("block-screenshots")
                                .label("Block screenshots")
                                .checked(!main.vault.data.allow_screenshots)
                                .on_change(cx.listener(|this, blocked: &bool, window, cx| {
                                    this.set_screenshots_blocked(*blocked, window, cx)
                                })),
                        ),
                )
                .child(
                    card(cx)
                        .child(title("Change master password"))
                        .child(labeled("Current password", Input::new(&settings.current).id("current").mask_toggle(), cx))
                        .child(labeled("New password", Input::new(&settings.new).id("new").mask_toggle(), cx))
                        .child(labeled("Repeat new password", Input::new(&settings.repeat).id("repeat").mask_toggle(), cx))
                        .child(row().child(Button::new("change-password").primary().label("Change").on_click(
                            cx.listener(|this, _, window, cx| this.change_master_password(window, cx)),
                        )))
                        .child(hint("Older backups can still be opened with the old password.", cx)),
                )
                .child(
                    card(cx)
                        .child(title("New recovery key"))
                        .child(hint("In case the old one got lost or someone has seen it. The old one then stops working, except for older backups.", cx))
                        .child(labeled(
                            "Master password to confirm",
                            Input::new(&settings.recovery_password).id("recovery-password").mask_toggle(),
                            cx,
                        ))
                        .child(row().child(Button::new("renew-key").outline().label("Generate new key").on_click(
                            cx.listener(|this, _, window, cx| this.renew_recovery_key(window, cx)),
                        ))),
                )
                .child(
                    card(cx)
                        .child(title("Backups"))
                        .child(hint("Every time you save, the previous state is kept encrypted. These are the newest ones, the time shows when that state was replaced.", cx))
                        .children(backups.into_iter().take(BACKUPS_TO_SHOW).enumerate().map(|(index, path)| {
                            row().w_full().justify_between().child(format_stamp(&path)).child(
                                Button::new(("restore-backup", index)).outline().label("Restore …").on_click(
                                    cx.listener(move |this, _, window, cx| this.restore_open(path.clone(), window, cx)),
                                ),
                            )
                        })),
                )
                .child(self.extension_card(main, cx))
                .child(self.updates_card(main, cx))
        )
    }
}
