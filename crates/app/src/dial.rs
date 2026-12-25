use std::{
    f32::consts::PI,
    time::{Duration, Instant},
};

use gpui_kit::{
    assets::IconName,
    component::{ActiveTheme, Icon, h_flex},
    prelude::*,
    *,
};

use crate::{
    assets::LOGO,
    motion::{progress, slowing_down},
};

const SIZE: Pixels = px(176.);
const KNOB: Pixels = px(104.);
const TICKS: usize = 72;
const TICKS_PER_NUMBER: usize = 6;
const TRAIL: usize = 20;
const DEGREES_PER_CHARACTER: f32 = 15.;
const DEGREES_PER_SECOND: f32 = 300.;
const SPEEDING_UP: f32 = 0.25;
const TURNING: Duration = Duration::from_millis(320);
const APPEARING: Duration = Duration::from_millis(900);
const SHAKING: Duration = Duration::from_millis(420);
const SHAKE: f32 = 9.;
const FILLING: Duration = Duration::from_millis(500);
const FINISHING: Duration = Duration::from_millis(900);
const LAST_TURN: f32 = 90.;

#[derive(Clone, Copy, PartialEq)]
pub enum Mood {
    Normal,
    Refused,
    Finished,
}

pub struct Dial {
    from: f32,
    to: f32,
    since: Instant,
    takes: Duration,
    spinning: bool,
    turning_back: bool,
    appeared: Instant,
    refused: Option<Instant>,
    filled: bool,
    filling: Option<Instant>,
}

impl Dial {
    pub fn new() -> Self {
        let now = Instant::now();
        Self {
            from: -150.,
            to: 0.,
            since: now,
            takes: APPEARING,
            spinning: false,
            turning_back: false,
            appeared: now,
            refused: None,
            filled: false,
            filling: None,
        }
    }

    fn angle(&self) -> f32 {
        if self.spinning {
            let time = self.since.elapsed().as_secs_f32();
            let lost = SPEEDING_UP * (1. - (-time / SPEEDING_UP).exp());
            return self.from + DEGREES_PER_SECOND * (time - lost);
        }
        self.from + (self.to - self.from) * slowing_down(progress(self.since, self.takes))
    }

    fn move_to(&mut self, to: f32, takes: Duration) {
        self.from = self.angle();
        self.to = to;
        self.since = Instant::now();
        self.takes = takes;
        self.spinning = false;
        self.turning_back = false;
    }

    pub fn show_length(&mut self, characters: usize) {
        let turned = characters as f32 * DEGREES_PER_CHARACTER;
        self.move_to(turned, TURNING);
    }

    pub fn spin(&mut self) {
        self.from = self.angle();
        self.since = Instant::now();
        self.spinning = true;
        self.fill(false);
    }

    pub fn finish(&mut self) {
        let turns = ((self.angle() + LAST_TURN) / 360.).ceil();
        self.move_to(turns * 360., FINISHING);
        self.fill(true);
    }

    fn fill(&mut self, filled: bool) {
        if self.filled != filled {
            self.filled = filled;
            self.filling = Some(Instant::now());
        }
    }

    fn filled(&self) -> f32 {
        let changed = self
            .filling
            .map_or(1., |since| slowing_down(progress(since, FILLING)));
        if self.filled { changed } else { 1. - changed }
    }

    pub fn refuse(&mut self, characters: usize) {
        let turned = characters as f32 * DEGREES_PER_CHARACTER;
        let ahead = ((self.angle() - turned) / 360.).round() * 360.;
        self.move_to(turned + ahead, TURNING * 2);
        self.from -= ahead;
        self.to -= ahead;
        self.turning_back = true;
        self.refused = Some(Instant::now());
        self.fill(false);
    }

    pub fn shown_length(&self, characters: usize) -> f32 {
        if self.spinning || self.turning_back {
            characters as f32
        } else {
            (self.angle() / DEGREES_PER_CHARACTER).max(0.)
        }
    }

    pub fn trying(&self) -> Option<f32> {
        self.spinning.then(|| self.since.elapsed().as_secs_f32())
    }

    pub fn shake(&self) -> Pixels {
        let Some(progress) = self.refused.map(|since| progress(since, SHAKING)) else {
            return px(0.);
        };
        px(SHAKE * (1. - progress).powi(2) * (progress * 6. * PI).sin())
    }

    fn is_moving(&self) -> bool {
        self.spinning
            || self.since.elapsed() < self.takes
            || self.appeared.elapsed() < APPEARING
            || self.refused.is_some_and(|since| since.elapsed() < SHAKING)
            || self.filling.is_some_and(|since| since.elapsed() < FILLING)
    }

    pub fn element(&self, mood: Mood, window: &Window, cx: &App) -> Div {
        let theme = cx.theme();
        let color = match mood {
            Mood::Normal => theme.link,
            Mood::Refused => theme.danger,
            Mood::Finished => theme.success,
        };
        let icon = match mood {
            Mood::Finished => Icon::new(IconName::Check),
            _ => Icon::empty().path(LOGO),
        };
        let faint = theme.muted_foreground;
        let (angle, shown) = if cx.reduce_motion() {
            (if self.filled { self.to } else { 0. }, 1.)
        } else {
            if self.is_moving() {
                window.request_animation_frame();
            }
            let shown = slowing_down(progress(self.appeared, APPEARING));
            (self.angle(), shown)
        };
        let look = Look {
            angle,
            shown,
            filled: self.filled(),
            color,
            faint,
        };
        div()
            .relative()
            .size(SIZE)
            .flex_none()
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| paint_ticks(bounds, look, window),
                )
                .absolute()
                .size_full(),
            )
            .child(
                h_flex()
                    .absolute()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .child(
                        h_flex()
                            .size(KNOB)
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.group_box)
                            .child(icon.size_10().text_color(color)),
                    ),
            )
    }
}

struct Look {
    angle: f32,
    shown: f32,
    filled: f32,
    color: Hsla,
    faint: Hsla,
}

fn paint_ticks(bounds: Bounds<Pixels>, look: Look, window: &mut Window) {
    let Look {
        angle,
        shown,
        filled,
        color,
        faint,
    } = look;
    let center = bounds.center();
    let radius = bounds.size.width / 2.;
    let mut line = |degrees: f32, from: Pixels, to: Pixels, width: f32, color: Hsla| {
        let (sin, cos) = (degrees * PI / 180.).sin_cos();
        let at = |distance: Pixels| center + point(distance * sin, -distance * cos);
        let mut path = PathBuilder::stroke(px(width));
        path.move_to(at(from));
        path.line_to(at(to));
        if let Ok(path) = path.build() {
            window.paint_path(path, color.opacity(shown));
        }
    };
    let outside = radius - px(12.);
    for tick in 0..TICKS {
        let behind = tick as f32 * 360. / TICKS as f32;
        let degrees = angle - behind;
        let is_number = tick % TICKS_PER_NUMBER == 0;
        let length = if is_number { px(13.) } else { px(8.) };
        line(
            degrees,
            outside - length,
            outside,
            1.5,
            faint.opacity(if is_number { 0.55 } else { 0.25 }),
        );
        let trail = (1. - tick as f32 / TRAIL as f32).max(0.).powf(1.5);
        let full = if behind <= angle { 1. } else { 0. };
        let strength = trail + (full - trail) * filled;
        if strength > 0. {
            let width = if tick == 0 { 3. } else { 1.5 + 0.5 * filled };
            line(
                degrees,
                outside - length,
                outside,
                width,
                color.opacity(strength),
            );
        }
    }
    line(0., radius - px(7.), radius, 2., faint);
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{Dial, TURNING};

    #[test]
    fn stops_where_it_was_sent() {
        let mut dial = Dial::new();
        dial.show_length(4);
        dial.since -= TURNING;
        assert_eq!(dial.angle(), 60.);
        dial.spin();
        dial.since -= Duration::from_secs(3);
        assert!(dial.angle() > 720.);
        dial.refuse(4);
        assert!((dial.from - dial.to).abs() <= 181.);
        dial.since -= TURNING * 2;
        assert_eq!(dial.angle(), 60.);
        assert!(!dial.spinning);
    }

    #[test]
    fn comes_to_rest_at_the_top_when_finished() {
        let mut dial = Dial::new();
        dial.spin();
        dial.since -= Duration::from_secs(3);
        dial.finish();
        dial.since -= Duration::from_secs(1);
        assert_eq!(dial.angle() % 360., 0.);
        assert!(dial.angle() >= 720.);
    }
}
