use std::time::{Duration, Instant};

use gpui_kit::{
    assets::IconName,
    component::{
        Icon, StyledExt, WindowExt,
        button::{Button, ButtonVariant, ButtonVariants},
        notification::Notification,
        switch::Switch,
    },
    prelude::*,
    *,
};

use crate::{
    app::{Main, PassLocker},
    installer,
    setup_window::{Job, SetupWindow},
    update::{self, Release},
    widgets::{card, hint, row},
};

const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

pub struct Updates {
    pub installed: bool,
    available: Option<Release>,
    checking: bool,
    last_check: Option<Instant>,
}

impl Default for Updates {
    fn default() -> Self {
        Self {
            installed: installer::is_installed(),
            available: None,
            checking: false,
            last_check: None,
        }
    }
}

impl PassLocker {
    pub fn ask_about_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let undecided = self
            .main()
            .is_some_and(|main| main.vault.data.check_updates.is_none());
        if !undecided || !self.updates.installed {
            return;
        }
        let this = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (yes, no) = (this.clone(), this.clone());
            alert
                .confirm()
                .title("Check for updates automatically?")
                .description(
                    "Once a day, PassLocker would ask GitHub for a new version. GitHub sees your IP address, but nothing from your vault. Nothing is installed without your click. You can change this in the settings.",
                )
                .ok_text("Check automatically")
                .ok_variant(ButtonVariant::Primary)
                .cancel_text("No thanks")
                .on_ok(move |_, window, cx| {
                    yes.update(cx, |this, cx| this.set_check_updates(true, window, cx)).ok();
                    true
                })
                .on_cancel(move |_, window, cx| {
                    no.update(cx, |this, cx| this.set_check_updates(false, window, cx)).ok();
                    true
                })
        });
    }

    fn set_check_updates(&mut self, check: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.commit(window, cx, |vault| {
            vault.data.check_updates = Some(check);
            Ok(())
        });
        self.check_updates_if_due(window, cx);
    }

    pub fn check_updates_if_due(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = self
            .main()
            .is_some_and(|main| main.vault.data.check_updates == Some(true));
        let due = self
            .updates
            .last_check
            .is_none_or(|last| last.elapsed() >= CHECK_EVERY);
        if self.updates.installed && wanted && due {
            self.check_for_updates(false, window, cx);
        }
    }

    fn check_for_updates(&mut self, asked: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.updates.checking {
            return;
        }
        self.updates.checking = true;
        self.updates.last_check = Some(Instant::now());
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx.background_spawn(async { update::check() }).await;
            this.update_in(cx, |this, window, cx| {
                this.updates.checking = false;
                cx.notify();
                let message = match result {
                    Ok(Some(release)) => {
                        this.updates.available = Some(release);
                        return;
                    }
                    Ok(None) => Notification::success("PassLocker is up to date."),
                    Err(error) => Notification::error(error),
                };
                if asked && this.main().is_some() {
                    window.push_notification(message, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn start_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_editor(window, cx, |this, window, cx| {
            let Some(release) = this.updates.available.clone() else {
                return;
            };
            this.lock(window, cx);
            let opened = SetupWindow::open(Job::Update(release), cx);
            cx.spawn_in(window, async move |_, cx| {
                if opened.await.is_ok() {
                    cx.update(|window, _| window.remove_window()).ok();
                }
            })
            .detach();
        });
    }

    pub fn update_button(&self, id: &'static str, cx: &mut Context<Self>) -> Option<Button> {
        let release = self.updates.available.as_ref()?;
        let label = format!("Update to {}", release.version);
        Some(
            Button::new(id)
                .primary()
                .icon(Icon::new(IconName::Download))
                .label(label)
                .on_click(cx.listener(|this, _, window, cx| this.start_update(window, cx))),
        )
    }

    pub fn updates_card(&self, main: &Main, cx: &mut Context<Self>) -> Div {
        let version = update::current_version();
        let card = card(cx)
            .child(div().font_semibold().child("Updates"))
            .child(hint(format!("This is PassLocker {version}."), cx));
        if !self.updates.installed {
            return card.child(hint(
                "This copy is not installed, so it cannot update itself. Run PassLocker-Setup.exe to install it.",
                cx,
            ));
        }
        let button = self.update_button("update", cx).unwrap_or_else(|| {
            Button::new("check-updates")
                .outline()
                .label("Check now")
                .loading(self.updates.checking)
                .on_click(
                    cx.listener(|this, _, window, cx| this.check_for_updates(true, window, cx)),
                )
        });
        card.child(hint(
            "PassLocker only connects to the internet for this, and only to GitHub. GitHub sees your IP address, but nothing from your vault. Nothing is installed without your click.",
            cx,
        ))
        .child(
            Switch::new("check-updates-daily")
                .label("Check once a day")
                .checked(main.vault.data.check_updates == Some(true))
                .on_change(cx.listener(|this, check: &bool, window, cx| {
                    this.set_check_updates(*check, window, cx)
                })),
        )
        .child(row().child(button))
    }
}
