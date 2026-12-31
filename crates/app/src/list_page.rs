use std::rc::Rc;

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Icon, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        menu::ContextMenuExt,
        scroll::ScrollableElement,
        v_flex, v_virtual_list,
    },
    prelude::*,
    *,
};
use vault_core::{Entry, EntryId, FieldKind, Secret, import::site, otp::OtpConfig, unix_now};

use crate::{
    app::{Main, PassLocker, Screen, Section},
    drag,
    entries::{PAGE_TOP, days_ago, in_sentence, marked_title, password, web_link},
    groups::{GridRow, title_row},
    navigation::{self, Design},
    panels::search_box,
    removal::RemovalNow,
    selection,
    widgets::{hint, page_title, row},
};

pub const LIST_PADDING: Pixels = px(16.);
const ROW_PADDING: Pixels = px(8.);
const ROW_HEIGHT: Pixels = px(58.);
const ROW_GAP: Pixels = px(2.);
const ROOM_FOR_BOTH: Pixels = px(700.);
const LIST_SHARE: f32 = 0.42;
const NARROWEST_LIST: Pixels = px(310.);
const WIDEST_LIST: Pixels = px(440.);
const WIDEST_DETAIL: Pixels = px(720.);
const ALMOST_OVER: u64 = 5;

type Read = Box<dyn Fn(&Entry) -> Option<Secret>>;

pub struct Listed<'a> {
    pub entries: Vec<&'a Entry>,
    pub count: usize,
    pub title: String,
    pub icon: Option<AnyElement>,
    pub removal: Option<RemovalNow>,
}

pub fn list_width(window: &Window) -> Option<Pixels> {
    beside_detail(window.viewport_size().width - navigation::width())
}

fn beside_detail(page: Pixels) -> Option<Pixels> {
    (page >= ROOM_FOR_BOTH).then(|| {
        (page * LIST_SHARE)
            .clamp(NARROWEST_LIST, WIDEST_LIST)
            .round()
    })
}

pub fn spaced_code(config: &OtpConfig, at: u64) -> String {
    config.code_at(at).map_or_else(
        |error| error.to_string(),
        |code| {
            let (head, tail) = code.expose().split_at(code.expose().len() / 2);
            format!("{head} {tail}")
        },
    )
}

pub fn code_color(left: u64, cx: &App) -> Hsla {
    if left <= ALMOST_OVER {
        cx.theme().warning
    } else {
        cx.theme().link
    }
}

pub fn next_code(config: &OtpConfig, now: u64) -> Option<String> {
    let left = config.seconds_left(now);
    (left <= ALMOST_OVER).then(|| spaced_code(config, now + left))
}

pub fn time_bar(config: &OtpConfig, now: u64, cx: &App) -> impl IntoElement + use<> {
    let left = config.seconds_left(now);
    let share = left as f32 / config.period.max(1) as f32;
    div()
        .id("time-left")
        .role(Role::ProgressIndicator)
        .aria_label(format!("{left} seconds left"))
        .w_full()
        .h(px(4.))
        .rounded_full()
        .bg(cx.theme().muted)
        .child(
            div()
                .h_full()
                .w(relative(share.clamp(0., 1.)))
                .rounded_full()
                .bg(code_color(left, cx)),
        )
}

fn lowered(heading: AnyElement) -> AnyElement {
    div().w_full().pt_2().child(heading).into_any_element()
}

fn main_secret(entry: &Entry) -> Option<(String, Read)> {
    if !entry.is_secret() {
        if !entry.password.is_empty() {
            return Some(("Password".into(), Box::new(password)));
        }
        entry.otp.as_ref()?;
        let code = |entry: &Entry| entry.otp.as_ref()?.code_at(unix_now()).ok();
        return Some(("One-time code".into(), Box::new(code)));
    }
    let hidden = |field: &vault_core::Field| field.kind != FieldKind::Text;
    let index = entry.fields.iter().position(hidden)?;
    let read = move |entry: &Entry| Some(entry.fields.get(index)?.value.clone());
    Some((entry.fields[index].label.clone(), Box::new(read)))
}

fn subtitle(entry: &Entry) -> String {
    if let Some(deleted) = entry.deleted_at {
        return format!("Deleted {}", days_ago(deleted, unix_now()));
    }
    if entry.is_secret() {
        let text =
            |field: &&vault_core::Field| field.kind == FieldKind::Text && !field.value.is_empty();
        let known = entry.fields.iter().find(text);
        let kind = entry.kind.label();
        return known.map_or_else(
            || kind.to_owned(),
            |field| format!("{kind} · {}", field.value.expose()),
        );
    }
    if !entry.username.is_empty() {
        return entry.username.clone();
    }
    match site(&entry.url) {
        site if site.is_empty() => "No username".into(),
        site => site,
    }
}

fn tile(id: &'static str, icon: IconName, label: impl Into<SharedString>) -> Button {
    let label = label.into();
    Button::new(id)
        .accessibility_label(label.clone())
        .flex_1()
        .min_w_0()
        .h(px(60.))
        .child(
            v_flex()
                .items_center()
                .gap_1p5()
                .child(Icon::new(icon).size_4())
                .child(div().text_xs().truncate().child(label)),
        )
}

impl PassLocker {
    pub fn settle_selection(&mut self, window: &Window, cx: &mut Context<Self>) {
        let has_room = navigation::design() == Design::New && list_width(window).is_some();
        let Some(main) = self.main() else { return };
        let shows_list = matches!(
            main.section,
            Section::Passwords | Section::Authenticator | Section::Secrets | Section::Trash
        );
        let beside = has_room && shows_list;
        if main.shows_beside && !beside {
            main.selected = None;
        }
        main.shows_beside = beside;
        if !beside {
            return;
        }
        let shown: Vec<EntryId> = main.visible(cx).iter().map(|entry| entry.id).collect();
        let selected = main.selected;
        if let Some(place) = shown.iter().position(|id| Some(*id) == selected) {
            main.place = place;
            return;
        }
        if !main.search.read(cx).value().is_empty() {
            main.place = 0;
        }
        main.place = main.place.min(shown.len().saturating_sub(1));
        main.selected = shown.get(main.place).copied();
        main.revealed = None;
        main.shows_old_passwords = false;
    }

    pub fn move_selection(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(main) = self.main() else {
            cx.propagate();
            return;
        };
        if !main.shows_beside || main.editor.is_some() || main.settings.is_open() {
            cx.propagate();
            return;
        }
        let shown: Vec<EntryId> = main.visible(cx).iter().map(|entry| entry.id).collect();
        let last = shown.len().saturating_sub(1);
        let place = main.place.saturating_add_signed(by).min(last);
        let Some(id) = shown.get(place).copied() else {
            return;
        };
        let is_typing = main.search.focus_handle(cx).is_focused(window);
        self.open_entry(id, cx);
        self.scroll_to_selected(cx);
        if !is_typing {
            window.focus(&self.focus, cx);
        }
    }

    pub fn scroll_to_selected(&mut self, cx: &mut Context<Self>) {
        let Some(main) = self.main() else { return };
        let entries = main.visible(cx);
        let place = |entry: &&Entry| Some(entry.id) == main.selected;
        if main.section == Section::Authenticator {
            if let Some(place) = entries.iter().position(place) {
                main.code_scroll.scroll_to_item(place);
            }
            return;
        }
        let is_searching = !main.search.read(cx).value().trim().is_empty();
        let rows = main.grid_rows(&entries, 1, is_searching);
        let holds = |row: &GridRow| matches!(row, GridRow::Cards(ids) if ids.first() == main.selected.as_ref());
        if let Some(index) = rows.iter().position(holds) {
            main.list_scroll
                .scroll_to_item(index, ScrollStrategy::Nearest);
        }
    }

    pub fn list_page(
        &self,
        main: &Main,
        listed: Listed,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Listed {
            entries,
            count,
            title,
            icon,
            removal,
        } = listed;
        let in_trash = main.section == Section::Trash;
        let label = if main.section == Section::Secrets {
            "Add secret"
        } else {
            "Add password"
        };
        let actions = row()
            .flex_none()
            .children(self.rename_button(main, cx))
            .when(!in_trash, |actions| actions.child(self.sort_button(cx)))
            .child(self.select_button(main, cx))
            .child(if in_trash {
                Button::new("empty-trash")
                    .outline()
                    .icon(IconName::Trash)
                    .accessibility_label("Empty trash")
                    .tooltip("Empty trash")
                    .on_click(cx.listener(|this, _, window, cx| this.empty_trash(window, cx)))
            } else {
                Button::new("new-entry")
                    .primary()
                    .icon(IconName::Plus)
                    .accessibility_label(label)
                    .tooltip(format!("{label} (Ctrl+N)"))
                    .on_click(cx.listener(|this, _, window, cx| this.new_entry(window, cx)))
            });
        let header = self.list_header(main, icon, &title, count, actions, cx);
        let bar = self
            .selection_bar(main, cx)
            .filter(|_| !main.shows_beside)
            .map(|bar| bar.mx(LIST_PADDING).mb_3());

        let is_searching = !main.search.read(cx).value().trim().is_empty();
        let rows = main.grid_rows(&entries, 1, is_searching);
        let nothing_found = entries.is_empty();
        let leaving = removal.and_then(|now| Some((now, entries.get(now.place)?.id)));
        let sizes = rows.iter().map(|row| {
            let height = row.height(ROW_HEIGHT);
            let closed = match (row, leaving) {
                (GridRow::Cards(ids), Some((now, id))) if ids.contains(&id) => now.closed(),
                _ => 0.,
            };
            size(px(0.), (height * (1. - closed)).max(px(1.)))
        });
        let sizes = Rc::new(sizes.collect::<Vec<_>>());
        let list = v_virtual_list(
            cx.entity(),
            "entry-list",
            sizes,
            move |this, range, _, cx| {
                let Screen::Main(main) = &this.screen else {
                    return Vec::new();
                };
                range
                    .filter_map(|index| rows.get(index))
                    .map(|row| match row {
                        GridRow::Title(icon, title) => {
                            lowered(title_row(*icon, title, LIST_PADDING, cx))
                        }
                        GridRow::Heading(place) => {
                            lowered(this.group_heading(main, place, LIST_PADDING, cx))
                        }
                        GridRow::Cards(ids) => {
                            let id = ids.first().copied();
                            this.list_slot(main, id, leaving, cx)
                        }
                    })
                    .collect::<Vec<_>>()
            },
        )
        .track_scroll(&main.list_scroll)
        .size_full();
        let left = v_flex().size_full().child(header).children(bar).child(
            div().flex_1().min_h_0().w_full().child(if nothing_found {
                self.nothing_found(main, &title, cx).into_any_element()
            } else {
                list.into_any_element()
            }),
        );
        self.beside(main, left, window, cx)
    }

    pub fn list_header(
        &self,
        main: &Main,
        icon: Option<AnyElement>,
        title: &str,
        count: usize,
        actions: Div,
        cx: &App,
    ) -> Div {
        v_flex()
            .w_full()
            .flex_none()
            .gap_3()
            .px(LIST_PADDING)
            .pt(PAGE_TOP)
            .pb_3()
            .child(
                row()
                    .w_full()
                    .h(px(32.))
                    .children(icon)
                    .child(page_title(title.to_owned()).min_w_0().truncate())
                    .child(hint(count.to_string(), cx).flex_none())
                    .child(div().flex_1())
                    .child(actions),
            )
            .child(search_box(main, true, cx))
    }

    pub fn beside(
        &self,
        main: &Main,
        left: Div,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (list, border) = (theme.colors.list, theme.border);
        let above = gpui_kit::component::TITLE_BAR_HEIGHT;
        let Some(width) = list_width(window) else {
            return left.into_any_element();
        };
        h_flex()
            .relative()
            .size_full()
            .items_start()
            .child(
                div()
                    .absolute()
                    .top(-above)
                    .bottom_0()
                    .left_0()
                    .w(width)
                    .bg(list)
                    .border_r_1()
                    .border_color(border),
            )
            .child(left.relative().w(width).flex_none())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(self.detail_pane(main, cx)),
            )
            .into_any_element()
    }

    fn detail_pane(&self, main: &Main, cx: &mut Context<Self>) -> AnyElement {
        if main.selection.is_some() {
            return self.selection_panel(main, cx).into_any_element();
        }
        let entry = main.selected.and_then(|id| main.vault.data.get(id));
        let Some(entry) = entry else {
            return div().size_full().into_any_element();
        };
        let id = SharedString::from(format!("detail-{}", String::from(entry.id)));
        div()
            .id(id)
            .size_full()
            .overflow_y_scrollbar()
            .child(
                self.roomy_detail(main, entry, cx)
                    .max_w(WIDEST_DETAIL)
                    .px_6()
                    .pt(PAGE_TOP)
                    .pb_6(),
            )
            .into_any_element()
    }

    pub fn roomy_detail(&self, main: &Main, entry: &Entry, cx: &mut Context<Self>) -> Div {
        v_flex()
            .w_full()
            .gap_4()
            .child(self.detail_title(main, entry, cx))
            .child(self.quick_actions(entry, cx))
            .children(self.code_panel(entry, cx))
            .child(self.detail(main, entry, cx))
    }

    fn quick_actions(&self, entry: &Entry, cx: &mut Context<Self>) -> Div {
        let id = entry.id;
        let tiles = h_flex().w_full().gap_2();
        if entry.deleted_at.is_some() {
            return tiles
                .child(
                    tile("restore", IconName::Undo2, "Restore")
                        .primary()
                        .on_click(
                            cx.listener(move |this, _, window, cx| this.restore(id, window, cx)),
                        ),
                )
                .child(
                    tile("purge", IconName::Trash, "Delete permanently")
                        .outline()
                        .on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.purge_entry(id, window, cx)
                            }),
                        ),
                );
        }
        let username = (!entry.is_secret() && !entry.username.is_empty()).then(|| {
            tile("tile-username", IconName::User, "Copy username")
                .outline()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.copy_username(id, window, cx);
                }))
        });
        let secret = main_secret(entry)
            .filter(|_| entry.is_secret() || !entry.password.is_empty())
            .map(|(label, read)| {
                tile(
                    "tile-secret",
                    IconName::Copy,
                    format!("Copy {}", in_sentence(&label)),
                )
                .primary()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.copy_field(id, &label, &read, window, cx)
                }))
            });
        let website = entry.websites().find_map(|url| web_link(url)).map(|link| {
            tile("tile-website", IconName::ExternalLink, "Open website")
                .outline()
                .on_click(move |_, _, cx| cx.open_url(&link))
        });
        tiles.children(secret).children(username).children(website)
    }

    fn code_panel(&self, entry: &Entry, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let config = entry.otp.as_ref()?;
        let id = entry.id;
        let now = unix_now();
        let left = config.seconds_left(now);
        let theme = cx.theme();
        let next = next_code(config, now).map(|next| format!("Next: {next}"));
        Some(
            v_flex()
                .id("code-panel")
                .role(Role::Button)
                .aria_label("Copy one-time code")
                .tab_index(0)
                .w_full()
                .gap_3()
                .p_4()
                .rounded_xl()
                .border_1()
                .border_color(theme.border)
                .bg(theme.group_box)
                .shadow_sm()
                .cursor_pointer()
                .hover(|style| style.border_color(theme.primary))
                .focus_visible(|style| style.border_color(theme.ring))
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .child(hint("One-time code", cx))
                        .child(hint(format!("{left} s"), cx)),
                )
                .child(
                    h_flex()
                        .w_full()
                        .items_end()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(40.))
                                .line_height(px(44.))
                                .font_family("Consolas")
                                .text_color(code_color(left, cx))
                                .child(spaced_code(config, now)),
                        )
                        .child(
                            hint(next.unwrap_or_else(|| "Click to copy".into()), cx)
                                .text_xs()
                                .pb_1(),
                        ),
                )
                .child(time_bar(config, now, cx))
                .on_click(cx.listener(move |this, _, window, cx| this.copy_code(id, window, cx))),
        )
    }

    fn list_slot(
        &self,
        main: &Main,
        id: Option<EntryId>,
        leaving: Option<(RemovalNow, EntryId)>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let slot = div().w_full().h(ROW_HEIGHT).px(ROW_PADDING).pb(ROW_GAP);
        if let Some((now, leaving)) = leaving
            && Some(leaving) == id
        {
            let gone = main.removal.as_ref().map(|removal| &removal.entry);
            let row = gone.map(|entry| self.list_row(main, entry, cx).into_any_element());
            return slot
                .child(now.crumbling(row, cx.theme().colors.list, cx))
                .into_any_element();
        }
        let entry = id.and_then(|id| main.vault.data.get(id));
        slot.children(entry.map(|entry| self.list_row(main, entry, cx)))
            .into_any_element()
    }

    fn list_row(&self, main: &Main, entry: &Entry, cx: &Context<Self>) -> impl IntoElement + use<> {
        let id = entry.id;
        let key = String::from(id);
        let theme = cx.theme();
        let chosen = main
            .selection
            .as_ref()
            .map(|selection| selection.contains(id));
        let is_active = match chosen {
            Some(chosen) => chosen,
            None => main.shows_beside && main.selected == Some(id),
        };
        let button = |name: &str, icon: IconName, label: String, tooltip: String| {
            Button::new(SharedString::from(format!("{name}-{key}")))
                .ghost()
                .small()
                .icon(Icon::new(icon).text_color(theme.muted_foreground))
                .accessibility_label(label)
                .tooltip(tooltip)
        };
        let action = match (chosen, entry.deleted_at) {
            (Some(chosen), _) => Some(selection::mark(chosen, cx).into_any_element()),
            (None, Some(_)) => Some(
                button(
                    "row-restore",
                    IconName::Undo2,
                    format!("Restore {}", entry.title),
                    "Restore".into(),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.restore(id, window, cx);
                }))
                .into_any_element(),
            ),
            (None, None) => main_secret(entry).map(|(label, read)| {
                button(
                    "row-copy",
                    IconName::Copy,
                    format!("Copy {label}: {}", entry.title),
                    format!("Copy {}", in_sentence(&label)),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.copy_field(id, &label, &read, window, cx);
                }))
                .into_any_element()
            }),
        };
        let has_code = entry.otp.is_some() && !entry.password.is_empty();
        let code = has_code.then(|| {
            Icon::new(IconName::ShieldCheck)
                .size_4()
                .flex_none()
                .text_color(theme.muted_foreground.opacity(0.7))
        });
        let website = (!main.shows_beside && !entry.is_secret() && !entry.username.is_empty())
            .then(|| {
                hint(site(&entry.url), cx)
                    .w(px(180.))
                    .flex_none()
                    .truncate()
            });
        h_flex()
            .id(SharedString::from(format!("entry-{key}")))
            .role(Role::Button)
            .aria_label(entry.title.clone())
            .tab_index(0)
            .on_mouse_down(MouseButton::Left, |event, window, _| {
                drag::press(event, window)
            })
            .size_full()
            .gap_3()
            .px_2()
            .rounded_lg()
            .border_1()
            .border_color(theme.transparent)
            .cursor_pointer()
            .map(|row| {
                if is_active {
                    row.bg(theme.list_active)
                } else {
                    row.hover(|style| style.bg(theme.list_hover))
                }
            })
            .focus_visible(|style| style.border_color(theme.ring))
            .child(self.entry_icon(main, entry, cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(marked_title(entry, cx))
                    .child(hint(subtitle(entry), cx).w_full().truncate()),
            )
            .children(code)
            .children(website)
            .children(action)
            .on_click(cx.listener(move |this, event, _, cx| this.click_entry(id, event, cx)))
            .context_menu(crate::entry_menu::entry_menu(cx.weak_entity(), entry))
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::px;

    use super::{NARROWEST_LIST, WIDEST_LIST, beside_detail};

    #[test]
    fn the_detail_needs_room_beside_the_list() {
        assert_eq!(beside_detail(px(644.)), None);
        assert_eq!(beside_detail(px(700.)), Some(NARROWEST_LIST));
        assert_eq!(beside_detail(px(864.)), Some(px(363.)));
        assert_eq!(beside_detail(px(2000.)), Some(WIDEST_LIST));
    }
}
