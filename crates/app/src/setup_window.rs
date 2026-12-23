use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    },
    time::Duration,
};

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Icon, Sizable, TitleBar,
        button::{Button, ButtonVariants},
        h_flex,
        progress::Progress,
        spinner::Spinner,
        v_flex,
    },
    prelude::*,
    *,
};

use crate::{
    assets::LOGO,
    installer,
    update::{self, Release},
    widgets::{heading, hint, row},
};

const SHOW_STEP_AT_LEAST: Duration = Duration::from_millis(700);
const SHOW_RESULT: Duration = Duration::from_millis(1400);
const REFRESH: Duration = Duration::from_millis(50);

#[derive(Clone)]
pub enum Job {
    Install,
    Update(Release),
    Uninstall,
}

enum Stage {
    Ready,
    Working { step: usize },
    Done,
    Failed(String),
}

#[derive(Default)]
struct Transfer {
    received: AtomicUsize,
    total: AtomicUsize,
    cancelled: AtomicBool,
}

pub struct SetupWindow {
    job: Job,
    stage: Stage,
    transfer: Arc<Transfer>,
    _work: Task<()>,
}

impl SetupWindow {
    pub fn open(job: Job, cx: &mut App) -> Task<Result<()>> {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(460.), px(480.)), cx)),
            is_resizable: false,
            ..TitleBar::window_options()
        };
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            window.set_window_title("PassLocker");
            let update = matches!(job, Job::Update(_));
            cx.new(|cx| {
                let mut this = Self {
                    job,
                    stage: Stage::Ready,
                    transfer: Arc::default(),
                    _work: Task::ready(()),
                };
                if update {
                    this.start(window, cx);
                }
                this
            })
        });
        cx.spawn(async move |_| opened.await.map(|_| ()))
    }

    fn steps(&self) -> &'static [&'static str] {
        match self.job {
            Job::Install => &["Install", "Start PassLocker"],
            Job::Update(_) => &["Download", "Check", "Install", "Start PassLocker"],
            Job::Uninstall => &["Remove"],
        }
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.job, Job::Update(_)) && installer::other_instance_runs() {
            self.stage = Stage::Failed("PassLocker is still open. Please close it first.".into());
            cx.notify();
            return;
        }
        self.stage = Stage::Working { step: 0 };
        self.transfer = Arc::default();
        let (job, transfer) = (self.job.clone(), self.transfer.clone());
        self._work = cx.spawn_in(window, async move |this, cx| {
            let result = Self::work(&this, job.clone(), transfer, cx).await;
            let finished = result.is_ok();
            let shown = this.update(cx, |this, cx| {
                this.stage = match result {
                    Ok(()) => Stage::Done,
                    Err(message) => Stage::Failed(message),
                };
                cx.notify();
            });
            if shown.is_err() || !finished || matches!(job, Job::Uninstall) {
                return;
            }
            cx.background_executor().timer(SHOW_RESULT).await;
            this.update_in(cx, |this, _, cx| match installer::start_installed() {
                Ok(_) => cx.quit(),
                Err(error) => {
                    this.stage = Stage::Failed(format!("PassLocker could not be started: {error}"));
                    cx.notify();
                }
            })
            .ok();
        });
        cx.notify();
    }

    async fn work(
        this: &WeakEntity<Self>,
        job: Job,
        transfer: Arc<Transfer>,
        cx: &mut AsyncWindowContext,
    ) -> Result<(), String> {
        let release = match job {
            Job::Install => return Self::step(this, 0, installer::install, cx).await,
            Job::Uninstall => return Self::step(this, 0, installer::uninstall, cx).await,
            Job::Update(release) => release,
        };
        let refresh = cx.spawn({
            let this = this.clone();
            async move |cx| {
                loop {
                    cx.background_executor().timer(REFRESH).await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            }
        });
        let wanted = release.clone();
        let download = move || {
            update::download(&wanted, |received, total| {
                transfer.received.store(received, Relaxed);
                transfer.total.store(total.unwrap_or(0), Relaxed);
                !transfer.cancelled.load(Relaxed)
            })
        };
        let setup: Arc<[u8]> = Self::step(this, 0, download, cx).await?.into();
        drop(refresh);

        let bytes = setup.clone();
        let check = move || {
            release.matches(&bytes).then_some(()).ok_or_else(|| {
                "The download is damaged or was changed. Nothing was installed.".to_owned()
            })
        };
        Self::step(this, 1, check, cx).await?;
        Self::step(this, 2, move || installer::apply(&setup), cx).await
    }

    async fn step<T: Send + 'static>(
        this: &WeakEntity<Self>,
        step: usize,
        work: impl FnOnce() -> Result<T, String> + Send + 'static,
        cx: &mut AsyncWindowContext,
    ) -> Result<T, String> {
        this.update(cx, |this, cx| {
            this.stage = Stage::Working { step };
            cx.notify();
        })
        .map_err(|error| error.to_string())?;
        let shown = cx.background_executor().timer(SHOW_STEP_AT_LEAST);
        let result = cx.background_spawn(async move { work() }).await;
        shown.await;
        result
    }

    fn back_to_app(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let opened = crate::open_app(cx);
        cx.spawn_in(window, async move |_, cx| {
            if opened.await.is_ok() {
                cx.update(|window, _| window.remove_window()).ok();
            }
        })
        .detach();
    }

    fn texts(&self) -> (String, String) {
        let version = match &self.job {
            Job::Update(release) => release.version,
            Job::Install | Job::Uninstall => update::current_version(),
        };
        let (title, text) = match (&self.job, &self.stage) {
            (_, Stage::Failed(message)) => ("That did not work".into(), message.clone()),
            (Job::Install, Stage::Ready) => (
                format!("Install PassLocker {version}"),
                "For all users of this PC. Windows will ask for permission, because the program folder is protected. An existing vault is kept.".into(),
            ),
            (Job::Install, Stage::Working { .. }) => (
                format!("Installing PassLocker {version}"),
                "This only takes a moment.".into(),
            ),
            (Job::Update(_), Stage::Ready | Stage::Working { .. }) => (
                format!("Updating to PassLocker {version}"),
                "Your vault is locked and stays untouched.".into(),
            ),
            (Job::Install | Job::Update(_), Stage::Done) => (
                format!("PassLocker {version} is ready"),
                "Starting …".into(),
            ),
            (Job::Uninstall, Stage::Ready) => (
                "Uninstall PassLocker?".into(),
                "Your vault and its backups stay on this PC.".into(),
            ),
            (Job::Uninstall, Stage::Working { .. }) => {
                ("Uninstalling PassLocker".into(), "This only takes a moment.".into())
            }
            (Job::Uninstall, Stage::Done) => (
                "PassLocker is uninstalled".into(),
                "Your vault is still there. Windows removes the last file on the next restart.".into(),
            ),
        };
        (title, text)
    }

    fn progress(&self) -> Option<Progress> {
        let bar = Progress::new("progress")
            .accessibility_label("Progress")
            .w_full();
        match (&self.job, &self.stage) {
            (Job::Update(_), Stage::Working { step: 0 }) => {
                let total = self.transfer.total.load(Relaxed);
                let received = self.transfer.received.load(Relaxed);
                Some(if total == 0 {
                    bar.loading(true)
                } else {
                    bar.value(received as f32 / total as f32 * 100.)
                })
            }
            (_, Stage::Working { .. }) => Some(bar.loading(true)),
            (_, Stage::Done) => Some(bar.value(100.)),
            _ => None,
        }
    }

    fn step_list(&self, cx: &App) -> Option<Div> {
        let current = match self.stage {
            Stage::Working { step } => step,
            Stage::Done => self.steps().len() - usize::from(!matches!(self.job, Job::Uninstall)),
            _ => return None,
        };
        let theme = cx.theme();
        let rows = self.steps().iter().enumerate().map(|(index, label)| {
            let (icon, color) = if index < current {
                (
                    Icon::new(IconName::CircleCheck)
                        .text_color(theme.success)
                        .into_any_element(),
                    theme.foreground,
                )
            } else if index == current {
                (
                    Spinner::new().small().color(theme.link).into_any_element(),
                    theme.foreground,
                )
            } else {
                (
                    div()
                        .size_4()
                        .rounded_full()
                        .border_1()
                        .border_color(theme.border)
                        .into_any_element(),
                    theme.muted_foreground,
                )
            };
            let detail = (index == 0 && index == current)
                .then(|| self.transferred())
                .flatten();
            row()
                .w_full()
                .gap_3()
                .text_sm()
                .child(
                    h_flex()
                        .size_5()
                        .items_center()
                        .justify_center()
                        .child(icon),
                )
                .child(div().flex_1().text_color(color).child(*label))
                .children(detail.map(|text| hint(text, cx)))
        });
        Some(v_flex().w_full().gap_2().children(rows))
    }

    fn transferred(&self) -> Option<String> {
        let megabytes = |bytes: usize| bytes as f32 / 1_000_000.;
        let total = self.transfer.total.load(Relaxed);
        (total > 0).then(|| {
            let received = self.transfer.received.load(Relaxed);
            format!("{:.1} of {:.1} MB", megabytes(received), megabytes(total))
        })
    }

    fn buttons(&self, cx: &mut Context<Self>) -> Option<Div> {
        let close = |label: &'static str| {
            Button::new("close-setup")
                .outline()
                .large()
                .w_full()
                .label(label)
                .on_click(|_, window, _| window.remove_window())
        };
        let start = |label: &'static str| {
            Button::new("start")
                .large()
                .w_full()
                .label(label)
                .on_click(cx.listener(|this, _, window, cx| this.start(window, cx)))
        };
        let buttons = v_flex().w_full().gap_2();
        Some(match (&self.stage, &self.job) {
            (Stage::Ready, Job::Uninstall) => buttons
                .child(start("Uninstall").danger())
                .child(close("Cancel")),
            (Stage::Ready, _) => buttons.child(start("Install").primary()),
            (Stage::Failed(_), Job::Update(_)) => {
                buttons.child(start("Try again").primary()).child(
                    Button::new("back")
                        .outline()
                        .large()
                        .w_full()
                        .label("Back to PassLocker")
                        .on_click(cx.listener(|this, _, window, cx| this.back_to_app(window, cx))),
                )
            }
            (Stage::Failed(_), _) => buttons
                .child(start("Try again").primary())
                .child(close("Close")),
            (Stage::Done, Job::Uninstall) => buttons.child(close("Close")),
            _ => return None,
        })
    }
}

impl Drop for SetupWindow {
    fn drop(&mut self) {
        self.transfer.cancelled.store(true, Relaxed);
    }
}

fn logo(busy: bool, cx: &App) -> AnyElement {
    let glow = rgb(0x7DAEFF);
    let tile = h_flex()
        .size_16()
        .items_center()
        .justify_center()
        .rounded_2xl()
        .bg(rgb(0x1A2238))
        .child(Icon::empty().path(LOGO).size_8().text_color(glow));
    if !busy || cx.reduce_motion() {
        return tile.into_any_element();
    }
    tile.with_animation(
        "logo",
        Animation::new(Duration::from_millis(1800))
            .repeat()
            .with_easing(pulsating_between(0., 1.)),
        move |tile, strength| {
            tile.shadow(vec![BoxShadow {
                color: Hsla::from(glow).opacity(0.1 + 0.4 * strength),
                offset: point(px(0.), px(0.)),
                blur_radius: px(16. + 24. * strength),
                spread_radius: px(1. + 3. * strength),
                inset: false,
            }])
        },
    )
    .into_any_element()
}

impl Render for SetupWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, text) = self.texts();
        let busy = matches!(self.stage, Stage::Working { .. });
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                TitleBar::new()
                    .window_controls(false)
                    .child(div().text_sm().child("PassLocker"))
                    .child(
                        Button::new("close-window")
                            .ghost()
                            .small()
                            .mr_2()
                            .icon(IconName::Close)
                            .accessibility_label("Close")
                            .on_click(|_, window, _| window.remove_window()),
                    ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .w_full()
                    .p_8()
                    .gap_6()
                    .items_center()
                    .child(logo(busy, cx))
                    .child(
                        v_flex()
                            .w_full()
                            .gap_2()
                            .items_center()
                            .text_center()
                            .child(heading(title))
                            .child(hint(text, cx)),
                    )
                    .children(self.progress())
                    .children(self.step_list(cx))
                    .child(div().flex_1())
                    .children(self.buttons(cx)),
            )
    }
}
