use std::collections::HashSet;

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Icon, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        spinner::Spinner,
        v_flex,
    },
    prelude::*,
    *,
};
use vault_core::{
    EntryId, PasswordCheck,
    check::{Similar, Weakness},
};

use crate::{
    app::{Main, PassLocker},
    entries::{marked_title, web_link},
    panels::{low_rows, pair, section, wide_page},
    widgets::{card, empty_state, hint, page_title, row},
};

const MOST_SHOWN: usize = 100;
const MOST_PAIRS: usize = 20;

#[derive(Default)]
pub struct CheckState {
    result: Option<PasswordCheck>,
    running: Option<Task<()>>,
}

impl CheckState {
    pub fn problems(&self) -> usize {
        self.result.as_ref().map_or(0, |check| {
            let weak = check.weak.iter().map(|(id, _)| id);
            let all: HashSet<_> = check.reused.iter().flatten().chain(weak).collect();
            all.len()
        })
    }

    pub fn remarks(&self, id: EntryId) -> Vec<String> {
        let Some(check) = &self.result else {
            return Vec::new();
        };
        let weak = check.weak.iter().find(|(weak, _)| *weak == id);
        let weak = weak.map(|(_, weakness)| match weakness {
            Weakness::VeryEasy => "This password is very easy to guess.".to_owned(),
            Weakness::Easy => "This password is easy to guess.".to_owned(),
        });
        let shared = check.reused.iter().find(|ids| ids.contains(&id));
        let shared = shared.map(|ids| match ids.len() - 1 {
            1 => "Another login has the same password.".to_owned(),
            others => format!("{others} other logins have the same password."),
        });
        let similar = check.similar.iter().flatten().any(|side| side.id == id);
        let similar = similar.then(|| {
            "Another login for this website has almost the same username. Maybe a typo?".to_owned()
        });
        weak.into_iter().chain(shared).chain(similar).collect()
    }
}

impl PassLocker {
    pub fn check_passwords(&mut self, cx: &mut Context<Self>) {
        let Some(main) = self.main() else { return };
        let candidates = main.vault.data.passwords_to_check();
        let checked = cx.background_spawn(async move { PasswordCheck::of(&candidates) });
        main.check.running = Some(cx.spawn(async move |this, cx| {
            let result = checked.await;
            this.update(cx, |this, cx| {
                if let Some(main) = this.main() {
                    main.check.result = Some(result);
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    fn checked_row(
        &self,
        main: &Main,
        list: &str,
        id: EntryId,
        note: Option<(&'static str, Hsla)>,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let entry = main.vault.data.get(id)?;
        let row = h_flex()
            .id(SharedString::from(format!("{list}-{}", String::from(id))))
            .role(Role::Button)
            .aria_label(format!("Open {}", entry.title))
            .tab_index(0)
            .w_full()
            .gap_3()
            .cursor_pointer()
            .child(self.entry_icon(main, entry, cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(marked_title(entry, cx))
                    .when(!entry.username.is_empty(), |names| {
                        names.child(hint(entry.username.clone(), cx).w_full().truncate())
                    }),
            )
            .children(
                note.map(|(text, color)| div().flex_none().text_sm().text_color(color).child(text)),
            )
            .children(entry.websites().find_map(|url| web_link(url)).map(|link| {
                Button::new(SharedString::from(format!(
                    "fix-{list}-{}",
                    String::from(id)
                )))
                .ghost()
                .small()
                .icon(Icon::new(IconName::ExternalLink).text_color(cx.theme().muted_foreground))
                .accessibility_label(format!("Open the website of {}", entry.title))
                .tooltip("Open website to change the password")
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    cx.open_url(&link);
                })
            }))
            .child(
                Icon::new(IconName::ChevronRight)
                    .size_4()
                    .flex_none()
                    .text_color(cx.theme().muted_foreground),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.open_entry(id, cx)));
        Some(div().child(row))
    }

    fn similar_row(&self, main: &Main, side: &Similar, cx: &mut Context<Self>) -> Option<Div> {
        let id = side.id;
        let entry = main.vault.data.get(id)?;
        let mark = HighlightStyle {
            color: Some(cx.theme().warning),
            font_weight: Some(FontWeight::BOLD),
            ..Default::default()
        };
        let name = entry.username.clone();
        let marked = name
            .get(side.difference.clone())
            .is_some_and(|part| !part.is_empty());
        let marks = marked.then(|| (side.difference.clone(), mark));
        let used = match side.used_elsewhere {
            0 => "not used anywhere else".to_owned(),
            1 => "also used for 1 other login".to_owned(),
            others => format!("also used for {others} other logins"),
        };
        let key = String::from(id);
        let row = h_flex()
            .id(SharedString::from(format!("similar-{key}")))
            .role(Role::Button)
            .aria_label(format!("Open {}, {name}", entry.title))
            .tab_index(0)
            .w_full()
            .gap_3()
            .cursor_pointer()
            .child(self.entry_icon(main, entry, cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .w_full()
                            .truncate()
                            .child(StyledText::new(name.clone()).with_highlights(marks)),
                    )
                    .child(
                        hint(format!("{} · {used}", entry.title), cx)
                            .w_full()
                            .truncate(),
                    ),
            )
            .child(
                Button::new(SharedString::from(format!("trash-similar-{key}")))
                    .ghost()
                    .small()
                    .icon(Icon::new(IconName::Trash).text_color(cx.theme().muted_foreground))
                    .accessibility_label(format!("Move {name} to trash"))
                    .tooltip("Move to trash")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.trash_entry(id, window, cx);
                    })),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.open_entry(id, cx)));
        Some(div().child(row))
    }

    fn similar(&self, main: &Main, check: &PasswordCheck, cx: &mut Context<Self>) -> Option<Div> {
        let blocks: Vec<Div> = check
            .similar
            .iter()
            .take(MOST_PAIRS)
            .map(|pair| {
                let rows: Vec<Div> = pair
                    .iter()
                    .filter_map(|side| self.similar_row(main, side, cx))
                    .collect();
                low_rows(rows, cx)
            })
            .collect();
        let hidden = check.similar.len().saturating_sub(MOST_PAIRS);
        let text = "Same website and password, only the marked letters differ. Try which login works before you delete the other one.";
        (!blocks.is_empty()).then(|| {
            let content = v_flex()
                .w_full()
                .gap_3()
                .children(blocks)
                .children((hidden > 0).then(|| hint(format!("And {hidden} more."), cx).px_1()))
                .child(hint(text, cx).px_1());
            section("Almost the same, maybe a typo?", None, content, cx)
        })
    }

    fn reused(&self, main: &Main, check: &PasswordCheck, cx: &mut Context<Self>) -> Div {
        let mut left = MOST_SHOWN;
        let mut hidden = 0;
        let mut blocks = Vec::new();
        for ids in &check.reused {
            if left < ids.len() && !blocks.is_empty() {
                hidden += 1;
                continue;
            }
            left = left.saturating_sub(ids.len());
            let title = div().child(hint(
                format!("The same password for {} logins", ids.len()),
                cx,
            ));
            let rows = ids
                .iter()
                .filter_map(|id| self.checked_row(main, "reused", *id, None, cx));
            let rows: Vec<Div> = std::iter::once(title).chain(rows).collect();
            blocks.push(low_rows(rows, cx));
        }
        let content = if blocks.is_empty() {
            all_good("Every login has its own password.", cx)
        } else {
            v_flex()
                .w_full()
                .gap_3()
                .children(blocks)
                .children((hidden > 0).then(|| hint(format!("And {hidden} more."), cx).px_1()))
        };
        section("Used more than once", None, content, cx)
    }

    fn weak(&self, main: &Main, check: &PasswordCheck, cx: &mut Context<Self>) -> Div {
        let rows: Vec<Div> = check
            .weak
            .iter()
            .take(MOST_SHOWN)
            .filter_map(|(id, weakness)| {
                let note = match weakness {
                    Weakness::VeryEasy => ("Very easy to guess", cx.theme().danger),
                    Weakness::Easy => ("Easy to guess", cx.theme().warning),
                };
                self.checked_row(main, "weak", *id, Some(note), cx)
            })
            .collect();
        let hidden = check.weak.len().saturating_sub(MOST_SHOWN);
        let content = if rows.is_empty() {
            all_good("No password is easy to guess.", cx)
        } else {
            v_flex()
                .w_full()
                .gap_3()
                .child(low_rows(rows, cx))
                .children((hidden > 0).then(|| hint(format!("And {hidden} more."), cx).px_1()))
        };
        section("Easy to guess", None, content, cx)
    }

    pub fn check_page(
        &self,
        main: &Main,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(check) = &main.check.result else {
            return row()
                .size_full()
                .justify_center()
                .child(Spinner::new())
                .child(hint("Checking …", cx))
                .into_any_element();
        };
        if check.checked == 0 {
            return empty_state(
                IconName::ListChecks,
                "Nothing to check yet",
                "Once you have saved passwords, this page shows which ones are easy to guess or used more than once.",
                cx,
            )
            .into_any_element();
        }
        let reused: usize = check.reused.iter().map(Vec::len).sum();
        let theme = cx.theme();
        let fine = check.checked.saturating_sub(main.check.problems());
        let color = |count: usize, color: Hsla| if count == 0 { theme.success } else { color };
        let summary = h_flex().w_full().gap_3().children([
            total(
                check.weak.len(),
                "easy to guess",
                color(check.weak.len(), theme.danger),
                cx,
            ),
            total(reused, "share a password", color(reused, theme.warning), cx),
            total(fine, "without a problem", theme.success, cx),
        ]);
        let content = v_flex()
            .w_full()
            .gap_4()
            .child(summary)
            .children(self.similar(main, check, cx))
            .child(pair(
                self.reused(main, check, cx),
                self.weak(main, check, cx),
                window,
            ))
            .child(hint("Checked on this PC, nothing is sent anywhere.", cx).px_1());
        wide_page(
            "check",
            Some(row().child(page_title("Password check"))),
            content,
        )
        .into_any_element()
    }
}

fn total(count: usize, label: &'static str, color: Hsla, cx: &App) -> Div {
    card(cx)
        .flex_1()
        .gap_0()
        .child(
            div()
                .text_2xl()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color)
                .child(count.to_string()),
        )
        .child(hint(label, cx))
}

fn all_good(text: &'static str, cx: &App) -> Div {
    card(cx).child(
        row()
            .child(
                Icon::new(IconName::CircleCheck)
                    .size_5()
                    .flex_none()
                    .text_color(cx.theme().success),
            )
            .child(text),
    )
}
