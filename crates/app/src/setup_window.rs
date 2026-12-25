use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Icon, Sizable, TitleBar,
        button::{Button, ButtonVariants},
        h_flex,
        spinner::Spinner,
        v_flex,
    },
    prelude::*,
    *,
};

use crate::{
    app::small_window_controls,
    dial::{Dial, Mood},
    drag, frame, installer, key,
    update::{self, Release},
    widgets::{heading, hint},
};

const SHOW_WORK_AT_LEAST: Duration = Duration::from_millis(700);
const SHOW_RESULT: Duration = Duration::from_millis(1400);
const CATCHING_UP: f32 = 0.22;
const CLOSE_ENOUGH: f32 = 0.001;
const DIAL_TOP: Pixels = px(55.);
const TWO_LINES: Pixels = px(46.);
const TEETH: f32 = 24.;
const DOWNLOADED: f32 = 0.7;
const INSTALLED: f32 = 0.94;

#[derive(Clone)]
pub enum Job {
    Install,
    Update(Release, Arc<[u8]>),
    Uninstall,
}

enum Stage {
    Ready,
    Working,
    Done,
    Failed(String),
}

pub struct SetupWindow {
    job: Job,
    stage: Stage,
    dial: Dial,
    cut: f32,
    drawn: Instant,
    _work: Task<()>,
}

impl Job {
    fn run(&self) -> Result<(), String> {
        match self {
            Self::Install => installer::install(),
            Self::Update(_, setup) => installer::apply(setup),
            Self::Uninstall => installer::uninstall(),
        }
    }
}

impl SetupWindow {
    pub fn open(job: Job, cx: &mut App) -> Task<Result<()>> {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, frame::LOCKED, cx)),
            is_resizable: false,
            ..TitleBar::window_options()
        };
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            window.set_window_title("PassLocker");
            drag::install(&*window);
            let update = matches!(job, Job::Update(..));
            cx.new(|cx| {
                let mut this = Self {
                    cut: match job {
                        Job::Uninstall => 1.,
                        Job::Update(..) => DOWNLOADED,
                        Job::Install => 0.,
                    },
                    job,
                    stage: Stage::Ready,
                    dial: Dial::new(),
                    drawn: Instant::now(),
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

    fn enter(&mut self, stage: Stage, cx: &mut Context<Self>) {
        match &stage {
            Stage::Ready => {}
            Stage::Working => {
                if self.dial.trying().is_none() {
                    self.dial.spin();
                }
            }
            Stage::Done => self.dial.finish(),
            Stage::Failed(_) => self.dial.refuse(0),
        }
        self.stage = stage;
        cx.notify();
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.job, Job::Update(..)) && installer::other_instance_runs() {
            let message = "PassLocker is still running. Right-click its icon next to the clock and choose Quit.";
            self.enter(Stage::Failed(message.into()), cx);
            return;
        }
        self.enter(Stage::Working, cx);
        let job = self.job.clone();
        self._work = cx.spawn_in(window, async move |this, cx| {
            let shown = cx.background_executor().timer(SHOW_WORK_AT_LEAST);
            let wanted = job.clone();
            let result = cx.background_spawn(async move { wanted.run() }).await;
            shown.await;
            let finished = result.is_ok();
            let shown = this.update(cx, |this, cx| {
                let stage = match result {
                    Ok(()) => Stage::Done,
                    Err(message) => Stage::Failed(message),
                };
                this.enter(stage, cx);
            });
            if shown.is_err() || !finished || matches!(job, Job::Uninstall) {
                return;
            }
            cx.background_executor().timer(SHOW_RESULT).await;
            this.update_in(cx, |this, _, cx| match installer::start_installed() {
                Ok(_) => cx.quit(),
                Err(error) => {
                    let message = format!("PassLocker could not be started: {error}");
                    this.enter(Stage::Failed(message), cx);
                }
            })
            .ok();
        });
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
            Job::Update(release, _) => release.version,
            Job::Install | Job::Uninstall => update::current_version(),
        };
        let (title, text) = match (&self.job, &self.stage) {
            (_, Stage::Failed(message)) => ("That did not work".into(), message.clone()),
            (Job::Install, Stage::Ready) => (
                format!("Install PassLocker {version}"),
                "For all users of this PC, so Windows will ask for permission. An existing vault is kept.".into(),
            ),
            (Job::Install, Stage::Working) => (
                format!("Installing PassLocker {version}"),
                "This only takes a moment.".into(),
            ),
            (Job::Update(..), Stage::Ready | Stage::Working) => (
                format!("Updating to PassLocker {version}"),
                "Your vault is locked and stays untouched.".into(),
            ),
            (Job::Update(..), Stage::Done) => (
                format!("PassLocker {version} is ready"),
                "Your vault is locked and stays untouched.".into(),
            ),
            (Job::Install, Stage::Done) => (
                format!("PassLocker {version} is ready"),
                "You can also find it in the Start menu.".into(),
            ),
            (Job::Uninstall, Stage::Ready) => (
                "Uninstall PassLocker?".into(),
                "Your vault and its backups stay on this PC.".into(),
            ),
            (Job::Uninstall, Stage::Working) => {
                ("Uninstalling PassLocker".into(), "This only takes a moment.".into())
            }
            (Job::Uninstall, Stage::Done) => (
                "PassLocker is uninstalled".into(),
                "Your vault is still there. Windows removes the last file on the next restart.".into(),
            ),
        };
        (title, text)
    }

    fn wanted_cut(&self) -> f32 {
        match (&self.job, &self.stage) {
            (Job::Uninstall, Stage::Working | Stage::Done) => 0.,
            (Job::Uninstall, _) | (_, Stage::Done) => 1.,
            (_, Stage::Working) => INSTALLED,
            (Job::Update(..), _) => DOWNLOADED,
            (Job::Install, _) => 0.,
        }
    }

    fn keep_moving(&mut self, window: &Window, cx: &App) {
        let wanted = self.wanted_cut();
        let time = self.drawn.elapsed().as_secs_f32();
        self.drawn = Instant::now();
        let missing = wanted - self.cut;
        if cx.reduce_motion() || missing.abs() < CLOSE_ENOUGH {
            self.cut = wanted;
        } else {
            self.cut += missing * (1. - (-time / CATCHING_UP).exp());
            window.request_animation_frame();
        }
    }

    fn key(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let still = cx.reduce_motion();
        let is_ready = matches!(self.stage, Stage::Ready);
        let is_done = matches!(self.stage, Stage::Done);
        let color = if is_done { theme.success } else { theme.link };
        let look = key::Look {
            teeth: self.cut * TEETH,
            trying: self.dial.trying().filter(|_| !still),
            outline: if is_ready || is_done {
                color
            } else {
                theme.border
            },
            fill: theme.group_box,
            tooth: color,
        };
        let head = if is_ready {
            Button::new("start")
                .primary()
                .large()
                .rounded(px(23.))
                .size(px(46.))
                .icon(IconName::ArrowRight)
                .accessibility_label("Install")
                .on_click(cx.listener(|this, _, window, cx| this.start(window, cx)))
                .into_any_element()
        } else if is_done {
            Icon::new(IconName::Check)
                .size_6()
                .text_color(color)
                .into_any_element()
        } else {
            Spinner::new().color(color).into_any_element()
        };
        div()
            .relative()
            .w(key::WIDTH)
            .h(key::HEIGHT)
            .child(key::key(look))
            .child(
                h_flex()
                    .id("key")
                    .absolute()
                    .left_0()
                    .top(key::SHAFT_TOP)
                    .h(key::SHAFT)
                    .w(key::WIDTH - key::HEAD)
                    .px_4()
                    .text_sm()
                    .child(self.doing())
                    .when(is_ready, |shaft| {
                        shaft
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, window, cx| this.start(window, cx)))
                    }),
            )
            .child(
                h_flex()
                    .absolute()
                    .right_0()
                    .top_0()
                    .size(key::HEAD)
                    .items_center()
                    .justify_center()
                    .child(head),
            )
    }

    fn doing(&self) -> &'static str {
        match (&self.job, &self.stage) {
            (Job::Install, Stage::Ready) => "Install",
            (Job::Uninstall, _) => "Removing",
            (_, Stage::Done) => "Starting PassLocker",
            _ => "Installing",
        }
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
            (Stage::Failed(_), Job::Update(..)) => {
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

impl Render for SetupWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.keep_moving(window, cx);
        let (title, text) = self.texts();
        let mood = match self.stage {
            Stage::Failed(_) => Mood::Refused,
            Stage::Done => Mood::Finished,
            _ => Mood::Normal,
        };
        let shake = if cx.reduce_motion() {
            px(0.)
        } else {
            self.dial.shake()
        };
        let below = match self.buttons(cx) {
            Some(buttons) => buttons.mt_5(),
            None => self.key(cx).mt_4(),
        };
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(drag::drag_anywhere())
            .child(
                TitleBar::new()
                    .window_controls(false)
                    .bg(cx.theme().background)
                    .border_color(cx.theme().background)
                    .child(div())
                    .child(small_window_controls(cx)),
            )
            .child(
                v_flex()
                    .flex_1()
                    .w_full()
                    .items_center()
                    .pt(DIAL_TOP)
                    .child(
                        v_flex()
                            .w(key::WIDTH)
                            .items_center()
                            .text_center()
                            .child(
                                div()
                                    .relative()
                                    .left(shake)
                                    .child(self.dial.element(mood, window, cx)),
                            )
                            .child(heading(title).mt_6())
                            .child(
                                hint(text, cx)
                                    .mt_1()
                                    .when(matches!(self.job, Job::Install), |text| {
                                        text.min_h(TWO_LINES)
                                    }),
                            )
                            .child(below),
                    ),
            )
    }
}
