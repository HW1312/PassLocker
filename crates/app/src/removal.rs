use std::time::{Duration, Instant};

use gpui_kit::{component::ActiveTheme, prelude::*, *};
use vault_core::{Entry, EntryId, Vault};

use crate::{
    app::{Main, PassLocker, Section},
    entries::{CARD_GAP, CARD_HEIGHT, PAGE_PADDING},
    motion::{part, slowing_down},
};

const CRUMB: f32 = 5.;
const DIALOG_CLOSES: f32 = 0.12;
const CRUMBLING: f32 = 0.42;
const FLYING: f32 = 0.45;
const CLOSING_FROM: f32 = 0.45;
const CLOSING: f32 = 0.35;
const GONE: f32 = CRUMBLING + FLYING;
const APPEARING: f32 = 0.25;

pub struct Removal {
    pub entry: Entry,
    place: usize,
    since: Instant,
    _end: Task<()>,
}

#[derive(Clone, Copy)]
pub struct RemovalNow {
    pub place: usize,
    time: f32,
}

pub struct ClosingRow<'a> {
    pub ids: &'a [EntryId],
    pub next: Option<EntryId>,
    pub first: usize,
    pub columns: usize,
    pub width: Pixels,
}

struct Crumb {
    moved: (f32, f32),
    size: f32,
    opacity: f32,
    tint: f32,
}

fn noise(column: usize, row: usize, seed: usize) -> f32 {
    let mut mixed = (column << 20 | row << 8 | seed) as u64;
    for _ in 0..2 {
        mixed = (mixed ^ (mixed >> 15)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    }
    ((mixed >> 40) % 1000) as f32 / 1000.
}

fn starts_at(column: usize, row: usize, columns: usize) -> f32 {
    let across = column as f32 / columns.max(1) as f32;
    CRUMBLING * (across * 0.75 + noise(column, row, 0) * 0.25)
}

fn crumb(column: usize, row: usize, columns: usize, time: f32) -> Option<Crumb> {
    let age = (time - starts_at(column, row, columns)) / FLYING;
    (0. ..1.).contains(&age).then(|| {
        let far = slowing_down(age);
        Crumb {
            moved: (
                far * (6. + noise(column, row, 1) * 34.),
                far * (noise(column, row, 2) * -46. + 6.),
            ),
            size: CRUMB * (1. - age * 0.6),
            opacity: 1. - age,
            tint: noise(column, row, 3),
        }
    })
}

impl RemovalNow {
    pub fn closed(self) -> f32 {
        let part = part(self.time, CLOSING_FROM, CLOSING);
        part * part * (3. - 2. * part)
    }

    pub fn is_gone(self) -> bool {
        self.time >= GONE
    }

    pub fn appeared(self) -> f32 {
        part(self.time, GONE, APPEARING)
    }

    pub fn last_row(self, cards: usize, columns: usize, height: Pixels) -> Pixels {
        if cards % columns == 1 || columns == 1 {
            (height * (1. - self.closed())).max(px(1.))
        } else {
            height
        }
    }

    pub fn crumbling(self, content: Option<AnyElement>, behind: Hsla, cx: &App) -> Div {
        div()
            .relative()
            .size_full()
            .when(self.time < CRUMBLING, |slot| {
                slot.children(content).child(self.erased(behind))
            })
            .child(div().absolute().inset_0().child(self.dust(cx)))
    }

    fn erased(self, behind: Hsla) -> impl IntoElement {
        div().absolute().inset_0().occlude().child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    each_crumb(bounds, |column, row, columns, at| {
                        if self.time >= starts_at(column, row, columns) {
                            let hole = Bounds::new(at, size(px(CRUMB), px(CRUMB)));
                            window.paint_quad(fill(hole.dilate(px(0.5)), behind));
                        }
                    });
                },
            )
            .size_full(),
        )
    }

    fn dust(self, cx: &App) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let colors = [theme.border, theme.muted_foreground, theme.danger];
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                each_crumb(bounds, |column, row, columns, at| {
                    if let Some(crumb) = crumb(column, row, columns, self.time) {
                        let color = colors[match crumb.tint {
                            0. ..0.55 => 0,
                            0.55..0.88 => 1,
                            _ => 2,
                        }];
                        let at = at + point(px(crumb.moved.0), px(crumb.moved.1));
                        let flying = Bounds::new(at, size(px(crumb.size), px(crumb.size)));
                        window.paint_quad(fill(flying, color.opacity(crumb.opacity)));
                    }
                });
            },
        )
        .size_full()
    }
}

fn each_crumb(bounds: Bounds<Pixels>, mut paint: impl FnMut(usize, usize, usize, Point<Pixels>)) {
    let columns = (bounds.size.width / px(CRUMB)).ceil() as usize;
    let rows = (bounds.size.height / px(CRUMB)).ceil() as usize;
    for column in 0..columns {
        for row in 0..rows {
            let inside = point(px(column as f32 * CRUMB), px(row as f32 * CRUMB));
            paint(column, row, columns, bounds.origin + inside);
        }
    }
}

impl Main {
    pub fn removal_now(&self) -> Option<RemovalNow> {
        let removal = self.removal.as_ref()?;
        let time = removal.since.elapsed().as_secs_f32() - DIALOG_CLOSES;
        (self.section == Section::Trash && time < GONE + APPEARING).then_some(RemovalNow {
            place: removal.place,
            time,
        })
    }
}

impl PassLocker {
    pub fn purge(&mut self, id: EntryId, window: &mut Window, cx: &mut Context<Self>) {
        let leaving = self.main().and_then(|main| {
            let shown = main.visible(cx);
            let place = shown.iter().position(|entry| entry.id == id)?;
            Some((place, shown[place].clone()))
        });
        let purged = self.commit(window, cx, |vault: &mut Vault| vault.data.purge(id));
        let still = cx.reduce_motion();
        let Some(main) = self.main() else {
            return;
        };
        main.selected = None;
        main.revealed = None;
        main.removal = leaving
            .filter(|_| purged.is_some() && !still)
            .map(|(place, entry)| Removal {
                entry,
                place,
                since: Instant::now(),
                _end: cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_secs_f32(DIALOG_CLOSES + GONE + APPEARING))
                        .await;
                    this.update(cx, |this, cx| {
                        if let Some(main) = this.main() {
                            main.removal = None;
                        }
                        cx.notify();
                    })
                    .ok();
                }),
            });
    }

    pub fn closing_row(
        &self,
        main: &Main,
        removal: RemovalNow,
        row: ClosingRow,
        cx: &Context<Self>,
    ) -> AnyElement {
        let ClosingRow {
            ids,
            next,
            first,
            columns,
            width,
        } = row;
        let closed = removal.closed();
        let slot = |place: f32| {
            div()
                .absolute()
                .top_0()
                .left(PAGE_PADDING + (width + CARD_GAP) * place)
                .w(width)
                .h(CARD_HEIGHT)
        };
        let card = |id: EntryId| {
            let entry = main.vault.data.get(id)?;
            Some(self.entry_card(main, entry, width, cx))
        };
        let gone = removal
            .place
            .checked_sub(first)
            .filter(|column| *column < columns);
        let leaving = gone.map(|column| slot(column as f32));
        let leaving = leaving
            .zip(main.removal.as_ref())
            .map(|(slot, removal_of)| {
                slot.when(removal.time < CRUMBLING, |slot| {
                    slot.child(self.entry_card(main, &removal_of.entry, width, cx))
                        .child(removal.erased(cx.theme().background))
                })
            });
        let staying = ids.iter().enumerate().filter_map(|(column, id)| {
            let index = first + column;
            let place = column as f32;
            let slot = match index.cmp(&removal.place) {
                std::cmp::Ordering::Less => slot(place),
                std::cmp::Ordering::Equal => return None,
                std::cmp::Ordering::Greater if column == 0 => slot(-closed).opacity(1. - closed),
                std::cmp::Ordering::Greater => slot(place - closed),
            };
            Some(slot.child(card(*id)?))
        });
        let arriving = next
            .filter(|_| removal.place < first + columns && closed > 0.)
            .and_then(card)
            .map(|card| {
                slot(columns as f32 - closed)
                    .id("arriving")
                    .opacity(closed)
                    .child(card)
            });
        div()
            .relative()
            .w_full()
            .h(CARD_HEIGHT + CARD_GAP)
            .children(leaving)
            .children(staying)
            .children(arriving)
            .children(gone.map(|column| slot(column as f32).child(removal.dust(cx))))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::px;

    use super::{GONE, RemovalNow, crumb};

    #[test]
    fn a_card_crumbles_from_left_to_right_and_leaves_nothing() {
        let flying = |column, time| (0..26).filter_map(move |row| crumb(column, row, 40, time));
        assert!((0..40).all(|column| flying(column, -0.01).next().is_none()));
        assert!(flying(0, 0.15).count() > 20);
        assert_eq!(flying(39, 0.15).count(), 0);
        assert!((0..40).all(|column| flying(column, GONE).next().is_none()));
    }

    #[test]
    fn the_gap_closes_and_an_empty_row_shrinks() {
        let at = |time| RemovalNow { place: 0, time };
        assert_eq!((at(0.).closed(), at(GONE).closed()), (0., 1.));
        assert_eq!(at(GONE).last_row(5, 4, px(142.)), px(1.));
        assert_eq!(at(GONE).last_row(6, 4, px(142.)), px(142.));
        assert_eq!(at(0.).last_row(5, 4, px(142.)), px(142.));
    }
}
