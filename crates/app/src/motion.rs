use std::time::{Duration, Instant};

use gpui_kit::{
    assets::IconName,
    component::{ActiveTheme, Icon, h_flex},
    prelude::*,
    *,
};

const SWAPPING: f32 = 0.12;
const POPPING: f32 = 0.3;
const CHECK_STAYS: f32 = 1.6;
const OVERSHOOT: f32 = 2.4;
const SMALLEST: f32 = 0.4;

const PER_CHARACTER: f32 = 0.032;
const SHORTEST: f32 = 0.45;
const LONGEST: f32 = 0.9;
const UNSETTLED: f32 = 5.;
const FLICKERS_PER_SECOND: f32 = 24.;
const LETTERS: &[u8] = b"abcdefghijkmnopqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ";
const DIGITS: &[u8] = b"0123456789";

pub fn progress(since: Instant, takes: Duration) -> f32 {
    (since.elapsed().as_secs_f32() / takes.as_secs_f32()).min(1.)
}

pub fn slowing_down(progress: f32) -> f32 {
    1. - (1. - progress).powi(3)
}

pub fn part(time: f32, from: f32, takes: f32) -> f32 {
    ((time - from) / takes).clamp(0., 1.)
}

fn springing(progress: f32) -> f32 {
    let left = progress - 1.;
    1. + (OVERSHOOT + 1.) * left.powi(3) + OVERSHOOT * left.powi(2)
}

#[derive(Default)]
pub struct CopyMark {
    since: Option<Instant>,
}

pub struct MarkNow {
    is_check: bool,
    scale: f32,
    opacity: f32,
    pub green: f32,
}

impl CopyMark {
    pub fn show(&mut self) {
        self.since = Some(Instant::now());
    }

    pub fn hide(&mut self) {
        self.since = None;
    }

    pub fn now(&self, still: bool) -> Option<MarkNow> {
        let time = self.since?.elapsed().as_secs_f32();
        let ends = CHECK_STAYS + SWAPPING * 2.;
        (time < ends).then(|| {
            MarkNow::at(if still {
                time.clamp(1., CHECK_STAYS)
            } else {
                time
            })
        })
    }
}

impl MarkNow {
    fn at(time: f32) -> Self {
        let green = part(time, 0., SWAPPING * 2.) - part(time, CHECK_STAYS, SWAPPING * 2.);
        let leaving = part(time, CHECK_STAYS, SWAPPING);
        let is_check = time >= SWAPPING && leaving < 1.;
        let shown = if time < SWAPPING {
            1. - part(time, 0., SWAPPING)
        } else if !is_check {
            part(time, CHECK_STAYS + SWAPPING, SWAPPING)
        } else if leaving > 0. {
            1. - leaving
        } else {
            part(time, SWAPPING, POPPING)
        };
        let grown = if is_check && leaving == 0. {
            springing(shown)
        } else {
            shown
        };
        Self {
            is_check,
            scale: SMALLEST + (1. - SMALLEST) * grown,
            opacity: shown.min(1.),
            green,
        }
    }
}

pub fn copy_icon(mark: Option<&MarkNow>, cx: &App) -> Div {
    const SIZE: Pixels = px(16.);
    let (icon, color) = match mark {
        Some(mark) if mark.is_check => (IconName::Check, cx.theme().success),
        _ => (IconName::Copy, cx.theme().primary_foreground),
    };
    let (scale, opacity) = mark.map_or((1., 1.), |mark| (mark.scale, mark.opacity));
    let icon = Icon::new(icon)
        .size(SIZE * scale)
        .text_color(color.opacity(opacity));
    h_flex()
        .size(SIZE)
        .flex_none()
        .items_center()
        .justify_center()
        .child(icon)
}

#[derive(Default)]
pub struct Creation {
    since: Option<Instant>,
}

impl Creation {
    pub fn start(&mut self) {
        self.since = Some(Instant::now());
    }

    pub fn finish(&mut self) {
        self.since = None;
    }

    pub fn now(&self, characters: usize) -> Option<CreatedNow> {
        let time = self.since?.elapsed().as_secs_f32();
        let takes = (characters as f32 * PER_CHARACTER).clamp(SHORTEST, LONGEST);
        (time < takes).then(|| CreatedNow {
            settled: time / takes * (characters as f32 + UNSETTLED) - UNSETTLED,
            flicker: (time * FLICKERS_PER_SECOND) as usize,
            turned: slowing_down(time / takes),
        })
    }
}

pub struct CreatedNow {
    settled: f32,
    flicker: usize,
    pub turned: f32,
}

impl CreatedNow {
    pub fn character(&self, index: usize, real: char) -> (char, f32) {
        let ahead = index as f32 - self.settled;
        if ahead <= 0. {
            return (real, 1.);
        }
        let opacity = (1. - ahead / UNSETTLED).max(0.) * 0.8;
        let choices = match real {
            _ if real.is_alphabetic() => LETTERS,
            _ if real.is_ascii_digit() => DIGITS,
            _ => return (real, opacity),
        };
        let mixed = (index * 31 + self.flicker * 17) ^ (self.flicker * 7 + index);
        (choices[mixed % choices.len()] as char, opacity)
    }
}

#[cfg(test)]
mod tests {
    use super::{CHECK_STAYS, CreatedNow, MarkNow, SWAPPING};

    #[test]
    fn the_copy_icon_becomes_a_check_and_comes_back() {
        assert!(!MarkNow::at(0.).is_check);
        let check = MarkNow::at(1.);
        assert!(check.is_check);
        assert_eq!((check.scale, check.opacity, check.green), (1., 1., 1.));
        let back = MarkNow::at(CHECK_STAYS + SWAPPING * 2.);
        assert!(!back.is_check);
        assert_eq!((back.scale, back.opacity, back.green), (1., 1., 0.));
    }

    #[test]
    fn a_new_password_settles_from_left_to_right() {
        let halfway = CreatedNow {
            settled: 10.,
            flicker: 3,
            turned: 0.5,
        };
        assert_eq!(halfway.character(10, 'x'), ('x', 1.));
        let (_, next) = halfway.character(11, 'x');
        let (_, later) = halfway.character(13, 'x');
        assert!(next > later && later > 0.);
        assert_eq!(halfway.character(16, 'x').1, 0.);
        assert_eq!(halfway.character(12, '-').0, '-');
        assert!(halfway.character(12, '7').0.is_ascii_digit());
    }
}
