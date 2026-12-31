use std::collections::HashSet;

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Disableable, Icon, Sizable, WindowExt,
        button::{Button, ButtonVariant, ButtonVariants},
        h_flex,
        input::Input,
        menu::{DropdownMenu, PopupMenuItem},
        notification::Notification,
        v_flex,
    },
    prelude::*,
    *,
};
use vault_core::{EntryId, Source, Vault, unix_now};

use crate::{
    app::{Main, PassLocker, Section},
    entries::{PAGE_PADDING, centered},
    widgets::{heading, hint, labeled, row, text_input},
};

#[derive(Default)]
pub struct Selection {
    ids: HashSet<EntryId>,
    last: Option<EntryId>,
}

impl Selection {
    pub fn contains(&self, id: EntryId) -> bool {
        self.ids.contains(&id)
    }

    fn toggle(&mut self, id: EntryId) {
        if !self.ids.remove(&id) {
            self.ids.insert(id);
        }
        self.last = Some(id);
    }

    fn extend_to(&mut self, id: EntryId, shown: &[EntryId]) {
        let place = |wanted: EntryId| shown.iter().position(|known| *known == wanted);
        let (Some(from), Some(to)) = (self.last.and_then(place), place(id)) else {
            self.toggle(id);
            return;
        };
        self.ids.extend(&shown[from.min(to)..=from.max(to)]);
        self.last = Some(id);
    }
}

fn entries_count(count: usize) -> String {
    match count {
        1 => "1 entry".into(),
        _ => format!("{count} entries"),
    }
}

impl Main {
    fn shown_ids(&self, cx: &App) -> Vec<EntryId> {
        self.visible(cx).iter().map(|entry| entry.id).collect()
    }

    fn chosen_label(&self, cx: &App) -> String {
        match self.chosen(cx).len() {
            0 => "Click what you want to select".to_owned(),
            chosen => format!("{} selected", entries_count(chosen)),
        }
    }

    /// Only what is on the page, so that nothing happens to entries the search hides.
    fn chosen(&self, cx: &App) -> Vec<EntryId> {
        let Some(selection) = &self.selection else {
            return Vec::new();
        };
        let mut chosen = self.shown_ids(cx);
        chosen.retain(|id| selection.contains(*id));
        chosen
    }
}

impl PassLocker {
    pub fn click_entry(&mut self, id: EntryId, event: &ClickEvent, cx: &mut Context<Self>) {
        let modifiers = event.modifiers();
        let Some(main) = self.main() else { return };
        if main.selection.is_none() && !modifiers.control && !modifiers.shift {
            self.open_entry(id, cx);
            return;
        }
        let shown = main.shown_ids(cx);
        let selection = main.selection.get_or_insert_default();
        if modifiers.shift {
            selection.extend_to(id, &shown);
        } else {
            selection.toggle(id);
        }
        cx.notify();
    }

    pub fn toggle_selecting(&mut self, cx: &mut Context<Self>) {
        if let Some(main) = self.main() {
            main.selection = match main.selection {
                Some(_) => None,
                None => Some(Selection::default()),
            };
            cx.notify();
        }
    }

    fn select_all(&mut self, all: bool, cx: &mut Context<Self>) {
        let Some(main) = self.main() else { return };
        let ids = if all { main.shown_ids(cx) } else { Vec::new() };
        main.selection = Some(Selection {
            ids: ids.into_iter().collect(),
            last: None,
        });
        cx.notify();
    }

    fn change_chosen(
        &mut self,
        done: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Vault, &[EntryId]) -> vault_core::Result<()>,
    ) {
        let chosen = self.main().map(|main| main.chosen(cx)).unwrap_or_default();
        if chosen.is_empty()
            || self
                .commit(window, cx, |vault| change(vault, &chosen))
                .is_none()
        {
            return;
        }
        if let Some(main) = self.main() {
            main.selection = None;
            if main.visible(cx).is_empty() {
                main.source = None;
            }
        }
        window.push_notification(
            Notification::success(format!("{} {done}.", entries_count(chosen.len()))),
            cx,
        );
        cx.notify();
    }

    fn purge_chosen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.main().map_or(0, |main| main.chosen(cx).len());
        let this = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let this = this.clone();
            alert
                .confirm()
                .title(format!("Delete {} permanently?", entries_count(count)))
                .description("After that, they can only be recovered from a backup.")
                .ok_text("Delete permanently")
                .ok_variant(ButtonVariant::Danger)
                .cancel_text("Cancel")
                .on_ok(move |_, window, cx| {
                    this.update(cx, |this, cx| {
                        this.change_chosen("deleted", window, cx, |vault, ids| {
                            ids.iter().try_for_each(|id| vault.data.purge(*id))
                        });
                    })
                    .ok();
                    true
                })
        });
    }

    pub fn empty_trash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let count = self
            .main()
            .map_or(0, |main| main.vault.data.trashed().count());
        let this = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let this = this.clone();
            alert
                .confirm()
                .title(format!("Delete {} permanently?", entries_count(count)))
                .description(
                    "This empties the trash. After that, they can only be recovered from a backup.",
                )
                .ok_text("Empty trash")
                .ok_variant(ButtonVariant::Danger)
                .cancel_text("Cancel")
                .on_ok(move |_, window, cx| {
                    this.update(cx, |this, cx| {
                        let emptied = this.commit(window, cx, |vault| {
                            let trashed = vault.data.trashed().map(|entry| entry.id);
                            let trashed: Vec<EntryId> = trashed.collect();
                            trashed.iter().try_for_each(|id| vault.data.purge(*id))
                        });
                        if emptied.is_some() {
                            window.push_notification(
                                Notification::success("The trash is empty."),
                                cx,
                            );
                        }
                    })
                    .ok();
                    true
                })
        });
    }

    fn move_to_group(&mut self, group: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.change_chosen("moved", window, cx, |vault, ids| {
            vault.data.move_to_group(ids, group, unix_now())
        });
    }

    fn move_to_source(
        &mut self,
        source: Option<&Source>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_chosen("moved", window, cx, |vault, ids| {
            vault.data.move_to_source(ids, source)
        });
    }

    fn move_to_new_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = text_input("Name of the group", "", window, cx);
        let this = cx.weak_entity();
        let input = name.clone();
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let (this, name) = (this.clone(), name.clone());
            alert
                .confirm()
                .title("New group")
                .child(labeled("Name", Input::new(&name).id("new-group-name"), cx))
                .ok_text("Move here")
                .cancel_text("Cancel")
                .on_ok(move |_, window, cx| {
                    let group = name.read(cx).value().trim().to_owned();
                    if group.is_empty() {
                        return false;
                    }
                    this.update(cx, |this, cx| this.move_to_group(&group, window, cx))
                        .ok();
                    true
                })
        });
        window.defer(cx, move |window, cx| {
            input.update(cx, |input, cx| input.focus(window, cx));
        });
    }

    fn group_menu(
        &self,
        main: &Main,
        button: Button,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let groups: Vec<String> = main
            .vault
            .data
            .groups()
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        let this = cx.weak_entity();
        button.dropdown_menu(move |menu, _, _| {
            let into = |label: String, group: String| {
                let this = this.clone();
                PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    this.update(cx, |this, cx| this.move_to_group(&group, window, cx))
                        .ok();
                })
            };
            let new = this.clone();
            groups
                .iter()
                .fold(menu.scrollable(true), |menu, group| {
                    menu.item(into(group.clone(), group.clone()))
                })
                .item(into("No group".into(), String::new()))
                .separator()
                .item(
                    PopupMenuItem::new("New group …").on_click(move |_, window, cx| {
                        new.update(cx, |this, cx| this.move_to_new_group(window, cx))
                            .ok();
                    }),
                )
        })
    }

    fn source_menu(
        &self,
        main: &Main,
        button: Button,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let profiles = self.known_profiles(main, &[]);
        let this = cx.weak_entity();
        button.dropdown_menu(move |menu, _, _| {
            let into = |label: String, source: Option<Source>| {
                let this = this.clone();
                PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    this.update(cx, |this, cx| {
                        this.move_to_source(source.as_ref(), window, cx)
                    })
                    .ok();
                })
            };
            profiles
                .iter()
                .fold(menu.scrollable(true), |menu, profile| {
                    let label = format!("{} – {}", profile.browser, profile.name);
                    menu.item(into(label, Some(profile.clone())))
                })
                .item(into("No browser profile".into(), None))
        })
    }

    pub fn select_button(&self, main: &Main, cx: &mut Context<Self>) -> Button {
        let label = if main.selection.is_some() {
            "Stop selecting"
        } else {
            "Select several"
        };
        Button::new("select-several")
            .outline()
            .icon(IconName::ListChecks)
            .accessibility_label(label)
            .tooltip(label)
            .on_click(cx.listener(|this, _, _, cx| this.toggle_selecting(cx)))
    }

    pub fn selection_bar(&self, main: &Main, cx: &mut Context<Self>) -> Option<Div> {
        main.selection.as_ref()?;
        let bar = row()
            .flex_none()
            .mx(PAGE_PADDING)
            .mb_4()
            .px_3()
            .py_2()
            .rounded_lg()
            .bg(cx.theme().list_active)
            .child(hint(main.chosen_label(cx), cx))
            .child(self.select_all_button(main, cx))
            .child(div().flex_1())
            .children(self.chosen_actions(main, cx));
        Some(bar)
    }

    pub fn selection_panel(&self, main: &Main, cx: &mut Context<Self>) -> Div {
        let icon = h_flex()
            .size_16()
            .items_center()
            .justify_center()
            .rounded_xl()
            .bg(cx.theme().list_active)
            .child(
                Icon::new(IconName::ListChecks)
                    .size_8()
                    .text_color(cx.theme().link),
            );
        let actions = self.chosen_actions(main, cx);
        centered(
            v_flex()
                .w(px(300.))
                .gap_2()
                .items_center()
                .child(icon)
                .child(heading(main.chosen_label(cx)).pt_2())
                .child(hint("With Shift you select everything in between.", cx).pb_3())
                .child(
                    h_flex()
                        .flex_wrap()
                        .justify_center()
                        .gap_2()
                        .children(actions),
                )
                .child(self.select_all_button(main, cx)),
        )
    }

    fn select_all_button(&self, main: &Main, cx: &mut Context<Self>) -> Button {
        let chosen = main.chosen(cx).len();
        let has_all = chosen > 0 && chosen == main.shown_ids(cx).len();
        Button::new("select-all")
            .ghost()
            .small()
            .label(if has_all { "Select none" } else { "Select all" })
            .on_click(cx.listener(move |this, _, _, cx| this.select_all(!has_all, cx)))
    }

    fn chosen_actions(&self, main: &Main, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let nothing = main.chosen(cx).is_empty();
        let action = |id: &'static str, icon: IconName, label: &'static str| {
            Button::new(id)
                .outline()
                .small()
                .icon(icon)
                .label(label)
                .disabled(nothing)
        };
        if main.section == Section::Trash {
            let restore = action("restore-chosen", IconName::Undo2, "Restore").on_click(
                cx.listener(|this, _, window, cx| {
                    this.change_chosen("restored", window, cx, |vault, ids| {
                        ids.iter()
                            .try_for_each(|id| vault.data.restore_from_trash(*id))
                    })
                }),
            );
            let purge = action("purge-chosen", IconName::Trash, "Delete permanently")
                .on_click(cx.listener(|this, _, window, cx| this.purge_chosen(window, cx)));
            return vec![restore.into_any_element(), purge.into_any_element()];
        }
        let favorite = action("favorite-chosen", IconName::Star, "Favorite").on_click(cx.listener(
            |this, _, window, cx| {
                this.change_chosen("added to favorites", window, cx, |vault, ids| {
                    ids.iter()
                        .try_for_each(|id| vault.data.set_favorite(*id, true))
                })
            },
        ));
        let to = action("move-chosen", IconName::FolderInput, "Move to");
        let to = if main.section == Section::Secrets {
            self.group_menu(main, to, cx).into_any_element()
        } else {
            self.source_menu(main, to, cx).into_any_element()
        };
        let trash = action("trash-chosen", IconName::Trash, "Move to trash").on_click(cx.listener(
            |this, _, window, cx| {
                this.change_chosen("moved to trash", window, cx, |vault, ids| {
                    let now = unix_now();
                    ids.iter()
                        .try_for_each(|id| vault.data.move_to_trash(*id, now))
                })
            },
        ));
        vec![favorite.into_any_element(), to, trash.into_any_element()]
    }
}

pub fn mark(is_chosen: bool, cx: &App) -> Icon {
    let (icon, color) = if is_chosen {
        (IconName::SquareCheckBig, cx.theme().link)
    } else {
        (IconName::Square, cx.theme().muted_foreground)
    };
    Icon::new(icon).size_5().flex_none().text_color(color)
}

#[cfg(test)]
mod tests {
    use super::{EntryId, Selection};

    #[test]
    fn shift_selects_everything_in_between() {
        let shown: Vec<EntryId> = (0..6).map(|_| EntryId::generate().unwrap()).collect();
        let mut selection = Selection::default();
        selection.extend_to(shown[4], &shown);
        assert_eq!(selection.ids.len(), 1);
        selection.extend_to(shown[1], &shown);
        assert_eq!(selection.ids.len(), 4);
        assert!(!selection.contains(shown[0]) && !selection.contains(shown[5]));
        selection.toggle(shown[2]);
        assert!(!selection.contains(shown[2]));
        selection.extend_to(shown[0], &shown[..1]);
        assert!(selection.contains(shown[0]));
    }
}
