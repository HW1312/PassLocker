use gpui_kit::{prelude::*, *};

pub const WIDTH: Pixels = px(380.);
pub const HEIGHT: Pixels = px(64.);
pub const HEAD: Pixels = px(60.);
pub const SHAFT_TOP: Pixels = px(10.);
pub const SHAFT: Pixels = px(40.);
const TIP: f32 = 12.;
const FIRST_TOOTH: f32 = 16.;
const SHOULDER: f32 = 14.;
const WIDEST: f32 = 12.;
const FAINTEST: f32 = 0.35;
const DEPTHS: [f32; 8] = [8., 12., 5., 10., 7., 12., 6., 9.];

pub struct Look {
    pub teeth: f32,
    pub trying: Option<f32>,
    pub outline: Hsla,
    pub fill: Hsla,
    pub tooth: Hsla,
}

pub fn key(look: Look) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let origin = bounds.origin.map(|value| value.round());
            for (path, color) in [
                (PathBuilder::fill(), look.fill),
                (PathBuilder::stroke(px(1.)), look.outline),
            ] {
                if let Ok(path) = shape(path, origin + point(px(0.5), px(0.5))).build() {
                    window.paint_path(path, color);
                }
            }
            for tooth in teeth(look.teeth, look.trying) {
                let corner = origin + point(px(tooth.left), SHAFT_TOP + SHAFT + px(1.));
                let size = size(px(tooth.width), px(tooth.depth));
                let color = look.tooth.opacity(tooth.strength);
                window.paint_quad(
                    fill(Bounds::new(corner, size), color).corner_radii(Corners {
                        bottom_left: px(1.5),
                        bottom_right: px(1.5),
                        ..Default::default()
                    }),
                );
            }
        },
    )
    .absolute()
    .size_full()
}

struct Tooth {
    left: f32,
    width: f32,
    depth: f32,
    strength: f32,
}

fn teeth(count: f32, trying: Option<f32>) -> impl Iterator<Item = Tooth> {
    let room = neck() - SHOULDER - FIRST_TOOTH;
    let width = WIDEST.min(room / count.max(1.));
    (0..count.ceil() as usize).map(move |tooth| {
        let place = tooth as f32;
        let grown = (count - place).min(1.);
        let pushed = trying.map_or(1., |time| 0.6 + 0.4 * (time * 11. - place * 0.9).cos());
        Tooth {
            left: (FIRST_TOOTH + place * width).round(),
            width: (width * 0.6).round(),
            depth: DEPTHS[tooth % DEPTHS.len()] * grown * pushed,
            strength: FAINTEST + (1. - FAINTEST) * (place + 1.) / count.ceil(),
        }
    })
}

fn neck() -> f32 {
    let radius = f32::from(HEAD) / 2.;
    let half = f32::from(SHAFT) / 2.;
    f32::from(WIDTH) - radius - (radius.powi(2) - half.powi(2)).sqrt()
}

fn shape(mut path: PathBuilder, origin: Point<Pixels>) -> PathBuilder {
    let top = f32::from(SHAFT_TOP);
    let bottom = top + f32::from(SHAFT);
    let at = |x: f32, y: f32| origin + point(px(x), px(y));
    let round = |size: f32| point(px(size), px(size));
    path.move_to(at(TIP, top));
    path.line_to(at(neck(), top));
    path.arc_to(
        round(f32::from(HEAD) / 2.),
        px(0.),
        true,
        true,
        at(neck(), bottom),
    );
    path.line_to(at(TIP, bottom));
    path.arc_to(round(TIP), px(0.), false, true, at(0., bottom - TIP));
    path.line_to(at(0., top + TIP));
    path.arc_to(round(TIP), px(0.), false, true, at(TIP, top));
    path.close();
    path
}

#[cfg(test)]
mod tests {
    use super::{SHOULDER, neck, teeth};

    #[test]
    fn long_passwords_stay_on_the_key() {
        for count in [0., 0.4, 1., 21.5, 60., 400.] {
            let row: Vec<_> = teeth(count, None).collect();
            assert_eq!(row.len(), count.ceil() as usize);
            for tooth in row {
                assert!(
                    tooth.left + tooth.width <= neck() - SHOULDER + 1.,
                    "{count}"
                );
            }
        }
    }
}
