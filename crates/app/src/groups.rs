use std::{collections::BTreeSet, rc::Rc};

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Icon, Sizable, StyledExt, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputState},
        v_flex,
    },
    prelude::*,
    *,
};
use vault_core::{Entry, EntryId, unix_now};

use crate::{
    app::{Main, PassLocker, Section},
    entries::Editor,
    navigation::group_icon,
    widgets::{choice, labeled, text_input},
};

const HEADING_HEIGHT: Pixels = px(40.);
const ENVIRONMENTS: [&str; 3] = ["Production", "Staging", "Development"];

#[derive(Clone, PartialEq)]
pub struct Place {
    pub group: String,
    pub environment: String,
}

impl Place {
    pub fn of(entry: &Entry) -> Self {
        Self {
            group: entry.group.clone(),
            environment: entry.environment.clone(),
        }
    }

    pub fn label(&self) -> String {
        [self.group.as_str(), self.environment.as_str()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    }

    pub fn sort_key(&self) -> (bool, String, usize, String) {
        let position = if self.environment.is_empty() {
            0
        } else {
            1 + ENVIRONMENTS
                .iter()
                .position(|known| known.eq_ignore_ascii_case(&self.environment))
                .unwrap_or(ENVIRONMENTS.len())
        };
        (
            self.group.is_empty(),
            self.group.to_lowercase(),
            position,
            self.environment.to_lowercase(),
        )
    }
}

pub enum GridRow {
    Title(IconName, &'static str),
    Heading(Place),
    Cards(Vec<EntryId>),
}

impl GridRow {
    pub fn height(&self, cards: Pixels) -> Pixels {
        match self {
            Self::Title(..) | Self::Heading(_) => HEADING_HEIGHT,
            Self::Cards(_) => cards,
        }
    }
}

impl Main {
    pub fn grid_rows(
        &self,
        entries: &[&Entry],
        columns: usize,
        is_searching: bool,
    ) -> Vec<GridRow> {
        let cards = |entries: &[&Entry]| {
            entries
                .chunks(columns)
                .map(|row| GridRow::Cards(row.iter().map(|entry| entry.id).collect()))
                .collect::<Vec<_>>()
        };
        let favorites = entries.partition_point(|entry| entry.favorite);
        if self.section == Section::Passwords
            && !is_searching
            && (1..entries.len()).contains(&favorites)
        {
            let (favorites, others) = entries.split_at(favorites);
            return std::iter::once(GridRow::Title(IconName::StarFill, "Favorites"))
                .chain(cards(favorites))
                .chain([GridRow::Title(IconName::KeyRound, "Others")])
                .chain(cards(others))
                .collect();
        }
        let with_headings = self.section == Section::Secrets
            && entries.iter().any(|entry| {
                (self.group.is_none() && !entry.group.is_empty()) || !entry.environment.is_empty()
            });
        if !with_headings {
            return cards(entries);
        }
        entries
            .chunk_by(|one, other| Place::of(one).sort_key() == Place::of(other).sort_key())
            .flat_map(|block| {
                let heading = GridRow::Heading(Place::of(block[0]));
                std::iter::once(heading).chain(cards(block))
            })
            .collect()
    }
}

pub fn title_row(icon: IconName, title: &'static str, padding: Pixels, cx: &App) -> AnyElement {
    h_flex()
        .w_full()
        .h(HEADING_HEIGHT)
        .pb_2()
        .px(padding)
        .gap_2()
        .child(
            Icon::new(icon)
                .size_4()
                .text_color(cx.theme().muted_foreground),
        )
        .child(div().font_semibold().child(title))
        .into_any_element()
}

impl PassLocker {
    pub fn group_heading(
        &self,
        main: &Main,
        place: &Place,
        padding: Pixels,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let inside = main.group.is_some();
        let name = match (inside, place.group.is_empty(), place.environment.is_empty()) {
            (false, true, true) => "No group".to_owned(),
            (true, _, true) => "No environment".to_owned(),
            (true, _, false) | (false, true, false) => place.environment.clone(),
            (false, false, _) => place.group.clone(),
        };
        let environment = (!inside && !place.group.is_empty() && !place.environment.is_empty())
            .then(|| place.environment.clone());
        let label = match place.label() {
            label if label.is_empty() => name.clone(),
            label => label,
        };
        let title = h_flex()
            .gap_2()
            .min_w_0()
            .when(!inside && !place.group.is_empty(), |title| {
                title.child(group_icon(main, &place.group, cx))
            })
            .child(div().min_w_0().truncate().font_semibold().child(name))
            .children(environment.map(|environment| {
                div()
                    .flex_none()
                    .px_2()
                    .rounded_md()
                    .bg(theme.list_active)
                    .text_xs()
                    .child(environment)
            }));
        let add = place.clone();
        h_flex()
            .w_full()
            .h(HEADING_HEIGHT)
            .pb_2()
            .px(padding)
            .gap_2()
            .child(if inside || place.group.is_empty() {
                title.into_any_element()
            } else {
                let group = place.group.clone();
                Button::new(SharedString::from(format!("open-group-{label}")))
                    .ghost()
                    .small()
                    .ml(px(-8.))
                    .accessibility_label(format!("Open {}", place.group))
                    .child(title)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.go_to_group(group.clone(), window, cx)
                    }))
                    .into_any_element()
            })
            .child(
                Button::new(SharedString::from(format!("add-to-{label}")))
                    .ghost()
                    .small()
                    .icon(IconName::Plus)
                    .accessibility_label(format!("Add secret: {label}"))
                    .tooltip("Add secret here")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.new_secret(add.clone(), window, cx)
                    })),
            )
            .into_any_element()
    }

    pub fn rename_group(&mut self, current: String, window: &mut Window, cx: &mut Context<Self>) {
        let name = text_input("Name of the group", &current, window, cx);
        let this = cx.weak_entity();
        let input = name.clone();
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let (this, current, name) = (this.clone(), current.clone(), name.clone());
            alert
                .confirm()
                .title("Rename group")
                .child(labeled("Name", Input::new(&name).id("group-name"), cx))
                .ok_text("Rename")
                .cancel_text("Cancel")
                .on_ok(move |_, window, cx| {
                    let new = name.read(cx).value().trim().to_owned();
                    if new.is_empty() {
                        return false;
                    }
                    this.update(cx, |this, cx| {
                        let is_shown = this
                            .main()
                            .is_some_and(|main| main.group.as_ref() == Some(&current));
                        let renamed = this.commit(window, cx, |vault| {
                            Ok(vault.data.rename_group(&current, &new, unix_now()))
                        });
                        if let (Some(name), Some(main)) = (renamed, this.main())
                            && is_shown
                        {
                            main.group = Some(name);
                        }
                    })
                    .ok();
                    true
                })
        });
        window.defer(cx, move |window, cx| {
            input.update(cx, |input, cx| input.focus(window, cx));
        });
    }

    pub fn place_inputs(&self, main: &Main, editor: &Editor, cx: &mut Context<Self>) -> Div {
        let groups = main
            .vault
            .data
            .groups()
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        let used: BTreeSet<String> = main
            .vault
            .data
            .active()
            .map(|entry| entry.environment.clone())
            .filter(|name| {
                !name.is_empty()
                    && !ENVIRONMENTS
                        .iter()
                        .any(|known| known.eq_ignore_ascii_case(name))
            })
            .collect();
        let environments = ENVIRONMENTS
            .map(str::to_owned)
            .into_iter()
            .chain(used)
            .collect();
        let with_environment =
            !editor.kind().is_everyday() || !editor.environment.read(cx).value().is_empty();
        h_flex()
            .w_full()
            .items_start()
            .gap_4()
            .child(suggested(
                "Group (optional)",
                "group",
                &editor.group,
                groups,
                cx,
            ))
            .children(with_environment.then(|| {
                suggested(
                    "Environment (optional)",
                    "environment",
                    &editor.environment,
                    environments,
                    cx,
                )
            }))
    }
}

fn suggested(
    label: &'static str,
    id: &'static str,
    input: &Entity<InputState>,
    names: Vec<String>,
    cx: &App,
) -> Div {
    let current = Rc::new(input.read(cx).value().trim().to_lowercase());
    let buttons = names.into_iter().map(|name| {
        let selected = name.to_lowercase() == *current;
        let input = input.clone();
        let button = Button::new(SharedString::from(format!("{id}-{name}")))
            .small()
            .accessibility_label(name.clone())
            .child(div().max_w(px(200.)).truncate().child(name.clone()));
        choice(button, selected, cx).on_click(move |_, window, cx| {
            let value = if selected {
                String::new()
            } else {
                name.clone()
            };
            input.update(cx, |input, cx| input.set_value(value, window, cx));
        })
    });
    v_flex()
        .flex_1()
        .min_w_0()
        .gap_2()
        .child(labeled(
            label,
            Input::new(input).id(SharedString::from(format!("edit-{id}"))),
            cx,
        ))
        .child(h_flex().w_full().flex_wrap().gap_1().children(buttons))
}
