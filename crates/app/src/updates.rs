use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, WindowExt,
        button::{Button, ButtonVariant, ButtonVariants},
        h_flex,
        notification::Notification,
        switch::Switch,
    },
    prelude::*,
    *,
};

use crate::{
    app::{Main, PassLocker, Screen},
    installer,
    navigation::nav_content,
    panels::{rows, section, setting},
    platform,
    setup_window::{Job, SetupWindow},
    update::{self, Release, Transfer},
};

const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
const SHOW_DOWNLOAD_AT_LEAST: Duration = Duration::from_millis(900);
const SHOW_FULL: Duration = Duration::from_millis(350);
const CATCHING_UP: f32 = 0.12;
const UPDATE_WIDTH: Pixels = px(167.);

struct Download {
    transfer: Arc<Transfer>,
    shown: f32,
    drawn: Instant,
    arrived: bool,
    _work: Task<()>,
}

impl Download {
    fn part(&self) -> f32 {
        if self.arrived {
            1.
        } else {
            self.transfer.part().unwrap_or(0.)
        }
    }

    fn bar(&self, id: &'static str, width: Pixels, cx: &App) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let part = self.shown;
        let progress = if self.arrived || self.transfer.part().is_some() {
            format!("{:.0}%", part * 100.)
        } else {
            format!("{} MB", self.transfer.megabytes())
        };
        let line = |color: Hsla| {
            h_flex()
                .absolute()
                .top_0()
                .left_0()
                .w(width)
                .h_full()
                .px(px(10.))
                .gap_2()
                .text_sm()
                .text_color(color)
                .child(nav_content(IconName::Download, "Downloading".into()))
                .child(progress.clone())
        };
        div()
            .id(id)
            .role(Role::ProgressIndicator)
            .aria_label("Downloading the update")
            .relative()
            .w(width)
            .h_8()
            .flex_none()
            .rounded(theme.radius)
            .overflow_hidden()
            .bg(theme.primary.opacity(0.22))
            .child(line(theme.foreground))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .h_full()
                    .w(width * part)
                    .overflow_hidden()
                    .bg(theme.primary)
                    .child(line(theme.primary_foreground)),
            )
    }
}

impl Drop for Download {
    fn drop(&mut self) {
        self.transfer.cancel();
    }
}

pub struct Updates {
    pub installed: bool,
    available: Option<Release>,
    checking: bool,
    download: Option<Download>,
    setup: Option<Arc<[u8]>>,
    last_check: Option<Instant>,
}

impl Default for Updates {
    fn default() -> Self {
        Self {
            installed: installer::is_installed(),
            available: None,
            checking: false,
            download: None,
            setup: None,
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
        if self.updates.checking || self.updates.download.is_some() {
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
                        if this.updates.available.as_ref() != Some(&release) {
                            this.updates.setup = None;
                        }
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

    fn download_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(release) = self.updates.available.clone() else {
            return;
        };
        if self.updates.download.is_some() {
            return;
        }
        let transfer = Arc::<Transfer>::default();
        let receiving = transfer.clone();
        let work = cx.spawn_in(window, async move |this, cx| {
            let long_enough = cx.background_executor().timer(SHOW_DOWNLOAD_AT_LEAST);
            let result = cx
                .background_spawn(async move {
                    let setup = update::download(&release, &receiving)?;
                    update::verify(&release, &setup)?;
                    Ok::<_, String>(Arc::<[u8]>::from(setup))
                })
                .await;
            long_enough.await;
            if result.is_ok() {
                this.update(cx, |this, cx| {
                    if let Some(download) = &mut this.updates.download {
                        download.arrived = true;
                    }
                    cx.notify();
                })
                .ok();
                cx.background_executor().timer(SHOW_FULL).await;
            }
            this.update_in(cx, |this, window, cx| {
                this.updates.download = None;
                cx.notify();
                match result {
                    Ok(setup) => {
                        this.updates.setup = Some(setup);
                        if this.is_idle(window, cx) {
                            this.install_update(window, cx);
                        }
                    }
                    Err(error) if this.main().is_some() => {
                        window.push_notification(Notification::error(error), cx);
                    }
                    Err(_) => {}
                }
            })
            .ok();
        });
        self.updates.download = Some(Download {
            transfer,
            shown: 0.,
            drawn: Instant::now(),
            arrived: false,
            _work: work,
        });
        cx.notify();
    }

    fn is_idle(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let nothing_open = match &self.screen {
            Screen::Main(main) => main.editor.is_none() && !main.settings.is_open(),
            _ => false,
        };
        nothing_open && platform::is_shown(&*window) && !window.has_active_dialog(cx)
    }

    fn install_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_editor(window, cx, |this, window, cx| {
            let updates = &this.updates;
            let (Some(release), Some(setup)) = (updates.available.clone(), updates.setup.clone())
            else {
                return;
            };
            this.lock(window, cx);
            let opened = SetupWindow::open(Job::Update(release, setup), cx);
            cx.spawn_in(window, async move |_, cx| {
                if opened.await.is_ok() {
                    cx.update(|window, _| window.remove_window()).ok();
                }
            })
            .detach();
        });
    }

    pub fn move_download(&mut self, window: &Window, cx: &App) {
        if let Some(download) = &mut self.updates.download {
            let time = download.drawn.elapsed().as_secs_f32();
            download.drawn = Instant::now();
            let missing = download.part() - download.shown;
            download.shown += if cx.reduce_motion() {
                missing
            } else {
                missing * (1. - (-time / CATCHING_UP).exp())
            };
            window.request_animation_frame();
        }
    }

    pub fn update_button(
        &self,
        id: &'static str,
        width: Pixels,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let release = self.updates.available.as_ref()?;
        if let Some(download) = &self.updates.download {
            return Some(download.bar(id, width, cx).into_any_element());
        }
        let is_ready = self.updates.setup.is_some();
        let (icon, label) = if is_ready {
            (IconName::RefreshCw, "Restart to update")
        } else {
            (IconName::Download, "Update available")
        };
        let button = Button::new(id)
            .primary()
            .w(width)
            .accessibility_label(label)
            .tooltip(format!("PassLocker {}", release.version))
            .child(nav_content(icon, label.into()))
            .on_click(cx.listener(move |this, _, window, cx| {
                if is_ready {
                    this.install_update(window, cx);
                } else {
                    this.download_update(window, cx);
                }
            }));
        Some(button.into_any_element())
    }

    pub fn updates_section(&self, main: &Main, cx: &mut Context<Self>) -> Div {
        let version = format!("PassLocker {}", update::current_version());
        if !self.updates.installed {
            let about = setting(
                IconName::Download,
                version,
                "This copy is not installed, so it cannot update itself. Run PassLocker-Setup.exe to install it.",
                None,
                cx,
            );
            return section("Updates", None, rows([about], cx), cx);
        }
        let button = self
            .update_button("update", UPDATE_WIDTH, cx)
            .unwrap_or_else(|| {
                Button::new("check-updates")
                    .outline()
                    .label("Check now")
                    .loading(self.updates.checking)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.check_for_updates(true, window, cx)),
                    )
                    .into_any_element()
            });
        let about = setting(
            IconName::Download,
            version,
            "Nothing is installed without your click.",
            Some(button),
            cx,
        );
        let daily = Switch::new("check-updates-daily")
            .accessibility_label("Check once a day")
            .checked(main.vault.data.check_updates == Some(true))
            .on_change(cx.listener(|this, check: &bool, window, cx| {
                this.set_check_updates(*check, window, cx)
            }));
        let daily = setting(
            IconName::CalendarClock,
            "Check once a day",
            "PassLocker only goes online for this, and only to GitHub. GitHub sees your IP address, but nothing from your vault.",
            Some(daily.into_any_element()),
            cx,
        );
        section("Updates", None, rows([about, daily], cx), cx)
    }
}
