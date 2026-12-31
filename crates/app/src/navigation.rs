use std::cell::Cell;

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Icon, Selectable, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        menu::{ContextMenuExt, PopupMenuItem},
        scroll::ScrollableElement,
        v_flex,
    },
    prelude::*,
    *,
};
use vault_core::{Source, import::site};

use crate::{
    app::{Main, PassLocker, SearchAll, Section},
    browsers,
    groups::Place,
    theme,
    widgets::wordmark,
};

const NARROWEST: Pixels = px(184.);
const USUAL: Pixels = px(216.);
const WIDEST: Pixels = px(340.);
const NARROWEST_PAGE: Pixels = px(600.);
const BESIDE_SEARCH: Pixels = px(464.);
const EDGE: Pixels = px(7.);
const EDGE_OUTSIDE: Pixels = px(5.);
const PADDING: Pixels = px(8.);
const DARK_AMBER: Hsla = Hsla {
    h: 0.09,
    s: 0.9,
    l: 0.33,
    a: 1.,
};
const NOTE: &str = "view";
const PROFILES_CLOSED: &str = "profiles-closed";
const GROUPS_CLOSED: &str = "groups-closed";
const CLASSIC: &str = "classic";

thread_local! {
    static WIDTH: Cell<Pixels> = const { Cell::new(USUAL) };
    static SHOWN: Cell<Pixels> = const { Cell::new(USUAL) };
    static DESIGN: Cell<Design> = const { Cell::new(Design::New) };
}

pub fn fit(window: &Window) {
    SHOWN.set(shown(WIDTH.get(), window.viewport_size().width));
}

fn shown(wanted: Pixels, window: Pixels) -> Pixels {
    wanted.min(window - NARROWEST_PAGE).max(NARROWEST)
}

pub fn width() -> Pixels {
    SHOWN.get()
}

pub fn search_width(window: &Window) -> Pixels {
    (window.viewport_size().width - width() - BESIDE_SEARCH).clamp(px(140.), px(260.))
}

pub fn design() -> Design {
    DESIGN.get()
}

pub fn inner_width() -> Pixels {
    width() - PADDING * 2. - px(1.)
}

fn allowed(width: Pixels) -> Pixels {
    width.clamp(NARROWEST, WIDEST).round()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum List {
    Profiles,
    Groups,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Design {
    #[default]
    New,
    Classic,
}

impl Design {
    pub const ALL: [Self; 2] = [Self::New, Self::Classic];

    pub fn label(self) -> &'static str {
        match self {
            Self::New => "New",
            Self::Classic => "Classic",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Name,
    Changed,
    Added,
}

impl Sort {
    pub const ALL: [Self; 3] = [Self::Name, Self::Changed, Self::Added];

    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Changed => "Recently changed",
            Self::Added => "Recently added",
        }
    }

    fn note(self) -> &'static str {
        match self {
            Self::Name => "by-name",
            Self::Changed => "by-change",
            Self::Added => "by-age",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Navigation {
    pub sort: Sort,
    design: Design,
    profiles_closed: bool,
    groups_closed: bool,
    is_resizing: bool,
}

impl Navigation {
    fn from_note(note: &str) -> (Self, Pixels) {
        let has = |name: &str| note.split_whitespace().any(|part| part == name);
        let width = note
            .split_whitespace()
            .find_map(|part| part.parse::<u16>().ok())
            .map_or(USUAL, |width| allowed(px(width.into())));
        let navigation = Self {
            profiles_closed: has(PROFILES_CLOSED),
            groups_closed: has(GROUPS_CLOSED),
            is_resizing: false,
            design: if has(CLASSIC) {
                Design::Classic
            } else {
                Design::New
            },
            sort: Sort::ALL
                .into_iter()
                .find(|sort| has(sort.note()))
                .unwrap_or_default(),
        };
        (navigation, width)
    }

    fn to_note(self, width: Pixels) -> String {
        let mut note = f32::from(width).to_string();
        for (is_set, name) in [
            (self.profiles_closed, PROFILES_CLOSED),
            (self.groups_closed, GROUPS_CLOSED),
            (self.design == Design::Classic, CLASSIC),
        ] {
            if is_set {
                note.push(' ');
                note.push_str(name);
            }
        }
        if self.sort != Sort::default() {
            note.push(' ');
            note.push_str(self.sort.note());
        }
        note
    }

    fn is_closed(self, list: List) -> bool {
        match list {
            List::Profiles => self.profiles_closed,
            List::Groups => self.groups_closed,
        }
    }
}

struct Item {
    id: &'static str,
    icon: IconName,
    label: &'static str,
    keys: &'static str,
    section: Section,
    count: usize,
    list: Option<List>,
}

impl Item {
    fn new(
        id: &'static str,
        icon: IconName,
        label: &'static str,
        keys: &'static str,
        section: Section,
    ) -> Self {
        Self {
            id,
            icon,
            label,
            keys,
            section,
            count: 0,
            list: None,
        }
    }

    fn count(mut self, count: usize) -> Self {
        self.count = count;
        self
    }

    fn list(mut self, list: Option<List>) -> Self {
        self.list = list;
        self
    }
}

impl PassLocker {
    pub fn load_navigation(&mut self, cx: &mut App) {
        let note = self
            .directory
            .as_ref()
            .and_then(|directory| std::fs::read_to_string(directory.join(NOTE)).ok())
            .unwrap_or_default();
        let (navigation, width) = Navigation::from_note(&note);
        self.navigation = navigation;
        WIDTH.set(width);
        DESIGN.set(navigation.design);
        theme::apply(cx);
    }

    fn save_navigation(&self) {
        if let Some(directory) = &self.directory {
            let _ = std::fs::write(directory.join(NOTE), self.navigation.to_note(WIDTH.get()));
        }
    }

    pub fn set_design(&mut self, design: Design, cx: &mut Context<Self>) {
        self.navigation.design = design;
        self.save_navigation();
        DESIGN.set(design);
        theme::apply(cx);
        cx.refresh_windows();
    }

    pub fn set_sort(&mut self, sort: Sort, cx: &mut Context<Self>) {
        self.navigation.sort = sort;
        self.save_navigation();
        if let Some(main) = self.main() {
            main.sort = sort;
        }
        cx.notify();
    }

    fn toggle_list(&mut self, list: List, cx: &mut Context<Self>) {
        let closed = match list {
            List::Profiles => &mut self.navigation.profiles_closed,
            List::Groups => &mut self.navigation.groups_closed,
        };
        *closed = !*closed;
        self.save_navigation();
        cx.notify();
    }

    fn resize_navigation(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !self.navigation.is_resizing {
            return;
        }
        if event.pressed_button == Some(MouseButton::Left) {
            WIDTH.set(allowed(event.position.x));
            cx.notify();
        } else {
            self.stop_resizing(cx);
        }
    }

    fn stop_resizing(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.navigation.is_resizing) {
            self.save_navigation();
            cx.notify();
        }
    }

    fn edge(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let follow = canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let moved = this.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase.capture() {
                        moved.update(cx, |this, cx| this.resize_navigation(event, cx));
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase.capture() {
                        this.update(cx, |this, cx| this.stop_resizing(cx));
                    }
                });
            },
        );
        let color = cx.theme().link;
        let line = div()
            .absolute()
            .top_0()
            .bottom_0()
            .right(EDGE_OUTSIDE - px(1.))
            .w(px(2.))
            .group_hover("sidebar-edge", |line| line.bg(color.opacity(0.6)))
            .when(self.navigation.is_resizing, |line| line.bg(color));
        div()
            .id("sidebar-edge")
            .group("sidebar-edge")
            .absolute()
            .top_0()
            .bottom_0()
            .right(-EDGE_OUTSIDE)
            .w(EDGE)
            .occlude()
            .cursor_col_resize()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    if event.click_count == 2 {
                        WIDTH.set(USUAL);
                        this.save_navigation();
                    } else {
                        this.navigation.is_resizing = true;
                    }
                    cx.notify();
                }),
            )
            .child(line)
            .child(follow.absolute().size_0())
    }

    fn nav_item(&self, main: &Main, item: Item, cx: &mut Context<Self>) -> Button {
        let Item {
            id,
            icon,
            label,
            keys,
            section,
            count,
            list,
        } = item;
        let list_closed = list.is_some_and(|list| self.navigation.is_closed(list));
        let shows_part = main.source.is_some() || main.group.is_some();
        let selected = main.section == section && (!shows_part || list_closed);
        let theme = cx.theme();
        let icon_color = if selected {
            theme.link
        } else {
            theme.muted_foreground
        };
        let muted = theme.muted_foreground;
        let needs_attention = section == Section::Check;
        let count_color = match (needs_attention, theme.is_dark()) {
            (false, _) => muted,
            (true, true) => theme.warning,
            (true, false) => DARK_AMBER,
        };
        let arrow = list.map(|list| {
            let (icon, action) = if list_closed {
                (IconName::ChevronRight, "Show")
            } else {
                (IconName::ChevronDown, "Hide")
            };
            let what = match list {
                List::Profiles => "browser profiles",
                List::Groups => "groups",
            };
            Button::new(SharedString::from(format!("{id}-list")))
                .ghost()
                .xsmall()
                .icon(Icon::new(icon).text_color(muted))
                .accessibility_label(format!("{action} {what}"))
                .tooltip(format!("{action} {what}"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.toggle_list(list, cx);
                }))
        });
        let tooltip = if needs_attention && count > 0 {
            format!("{label} ({keys}): {count} easy to guess or used more than once")
        } else {
            format!("{label} ({keys})")
        };
        Button::new(id)
            .ghost()
            .w_full()
            .flex_none()
            .accessibility_label(label)
            .tooltip(tooltip)
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(Icon::new(icon).size_4().flex_none().text_color(icon_color))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(div().min_w_0().truncate().child(label))
                            .children(arrow),
                    )
                    .children((count > 0).then(|| number(count, count_color))),
            )
            .selected(selected)
            .on_click(cx.listener(move |this, _, window, cx| this.go_to(section, None, window, cx)))
    }

    fn profile_item(
        &self,
        main: &Main,
        source: Source,
        count: usize,
        cx: &mut Context<Self>,
    ) -> Button {
        let label = format!("{} – {}", source.browser, source.name);
        let shown = main.source.as_ref();
        let selected = main.section == Section::Passwords
            && shown.is_some_and(|shown| shown.is_same_profile(&source));
        let icon = browsers::icon(&self.browsers, &source.browser, cx);
        let id = format!("source-{}-{}", source.browser, source.profile);
        sub_item(id, icon, source.name.clone(), count, selected, cx)
            .accessibility_label(label.clone())
            .tooltip(label)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.go_to(Section::Passwords, Some(source.clone()), window, cx)
            }))
    }

    fn group_item(
        &self,
        main: &Main,
        group: String,
        count: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let selected = main.section == Section::Secrets && main.group.as_ref() == Some(&group);
        let icon = group_icon(main, &group, cx);
        let this = cx.weak_entity();
        let (shown, menu_group) = (group.clone(), group.clone());
        sub_item(
            format!("group-nav-{group}"),
            icon,
            group.clone(),
            count,
            selected,
            cx,
        )
        .accessibility_label(group.clone())
        .tooltip(group)
        .on_click(
            cx.listener(move |this, _, window, cx| this.go_to_group(shown.clone(), window, cx)),
        )
        .context_menu(move |menu, _, _| {
            let (add, to_add) = (this.clone(), menu_group.clone());
            let (rename, to_rename) = (this.clone(), menu_group.clone());
            menu.item(
                PopupMenuItem::new("Add secret")
                    .icon(IconName::Plus)
                    .on_click(move |_, window, cx| {
                        let place = Place {
                            group: to_add.clone(),
                            environment: String::new(),
                        };
                        add.update(cx, |this, cx| {
                            this.go_to_group(place.group.clone(), window, cx);
                            this.new_secret(place, window, cx);
                        })
                        .ok();
                    }),
            )
            .item(
                PopupMenuItem::new("Rename group …")
                    .icon(IconName::Pencil)
                    .on_click(move |_, window, cx| {
                        rename
                            .update(cx, |this, cx| {
                                this.rename_group(to_rename.clone(), window, cx)
                            })
                            .ok();
                    }),
            )
        })
    }

    fn trash_item(&self, main: &Main, cx: &mut Context<Self>) -> AnyElement {
        let count = main.vault.data.trashed().count();
        let item = Item::new(
            "nav-trash",
            IconName::Trash,
            "Trash",
            "Ctrl+7",
            Section::Trash,
        );
        let button = self.nav_item(main, item.count(count), cx);
        if count == 0 {
            return button.into_any_element();
        }
        let this = cx.weak_entity();
        button
            .context_menu(move |menu, _, _| {
                let this = this.clone();
                menu.item(
                    PopupMenuItem::new("Empty trash …")
                        .icon(IconName::Trash)
                        .danger()
                        .on_click(move |_, window, cx| {
                            this.update(cx, |this, cx| this.empty_trash(window, cx))
                                .ok();
                        }),
                )
            })
            .into_any_element()
    }

    fn search_all(&self, cx: &mut Context<Self>) -> Button {
        let muted = cx.theme().muted_foreground;
        let anywhere = self
            .shortcut
            .map(|shortcut| format!(", anywhere in Windows {}", shortcut.label()));
        Button::new("search-all")
            .outline()
            .w_full()
            .flex_none()
            .bg(cx.theme().background)
            .accessibility_label("Search everything")
            .tooltip(format!(
                "Search everything (Ctrl+K{})",
                anywhere.unwrap_or_default()
            ))
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .text_color(muted)
                    .child(Icon::new(IconName::Search).size_4().flex_none())
                    .child(div().flex_1().min_w_0().truncate().child("Search all"))
                    .child(div().flex_none().text_xs().child("Ctrl+K")),
            )
            .on_click(|_, window, cx| window.dispatch_action(Box::new(SearchAll), cx))
    }

    pub fn navigation(&self, main: &Main, cx: &mut Context<Self>) -> impl IntoElement {
        let data = &main.vault.data;
        let (mut passwords, mut codes, mut secrets) = (0, 0, 0);
        for entry in data.active() {
            passwords += usize::from(crate::entries::is_password(entry));
            codes += usize::from(entry.otp.is_some());
            secrets += usize::from(entry.is_secret());
        }
        let sources = data.sources();
        let groups = data.groups();
        let profiles_list = (!sources.is_empty()).then_some(List::Profiles);
        let groups_list = (!groups.is_empty()).then_some(List::Groups);
        let problems = main.check.problems();
        let line = cx.theme().sidebar_border;

        let kept = v_flex()
            .w_full()
            .flex_none()
            .gap_0p5()
            .child(
                self.nav_item(
                    main,
                    Item::new(
                        "nav-passwords",
                        IconName::KeyRound,
                        "Passwords",
                        "Ctrl+1",
                        Section::Passwords,
                    )
                    .count(passwords)
                    .list(profiles_list),
                    cx,
                ),
            )
            .when(
                profiles_list.is_some() && !self.navigation.profiles_closed,
                |nav| {
                    let items = sources
                        .into_iter()
                        .map(|(source, count)| self.profile_item(main, source, count, cx));
                    nav.child(sub_list(items, line))
                },
            )
            .child(
                self.nav_item(
                    main,
                    Item::new(
                        "nav-authenticator",
                        IconName::ShieldCheck,
                        "Authenticator",
                        "Ctrl+2",
                        Section::Authenticator,
                    )
                    .count(codes),
                    cx,
                ),
            )
            .child(
                self.nav_item(
                    main,
                    Item::new(
                        "nav-secrets",
                        IconName::Braces,
                        "Secrets",
                        "Ctrl+3",
                        Section::Secrets,
                    )
                    .count(secrets)
                    .list(groups_list),
                    cx,
                ),
            )
            .when(
                groups_list.is_some() && !self.navigation.groups_closed,
                |nav| {
                    let items = groups
                        .into_iter()
                        .map(|(group, count)| self.group_item(main, group, count, cx));
                    nav.child(sub_list(items, line))
                },
            );
        let tools = v_flex()
            .w_full()
            .flex_none()
            .gap_0p5()
            .child(
                self.nav_item(
                    main,
                    Item::new(
                        "nav-check",
                        IconName::ListChecks,
                        "Password check",
                        "Ctrl+4",
                        Section::Check,
                    )
                    .count(problems),
                    cx,
                ),
            )
            .child(self.nav_item(
                main,
                Item::new(
                    "nav-generator",
                    IconName::Dices,
                    "Generator",
                    "Ctrl+5",
                    Section::Generator,
                ),
                cx,
            ))
            .child(self.nav_item(
                main,
                Item::new(
                    "nav-import",
                    IconName::Download,
                    "Import",
                    "Ctrl+6",
                    Section::Import,
                ),
                cx,
            ));
        let separator = move || div().flex_none().h(px(1.)).mx(px(10.)).my_1().bg(line);
        let pages = v_flex()
            .w_full()
            .pr(PADDING)
            .gap_1()
            .child(kept)
            .child(separator())
            .child(tools);
        let update = self.update_button("nav-update", inner_width(), cx);
        let bottom = v_flex()
            .w_full()
            .flex_none()
            .gap_0p5()
            .child(separator())
            .children(update.map(|button| div().flex_none().mb_1().child(button)))
            .child(self.trash_item(main, cx))
            .child(self.nav_item(
                main,
                Item::new(
                    "nav-settings",
                    IconName::Settings,
                    "Settings",
                    "Ctrl+,",
                    Section::Settings,
                ),
                cx,
            ));
        v_flex()
            .relative()
            .w(width())
            .h_full()
            .flex_none()
            .p(PADDING)
            .gap_1()
            .bg(cx.theme().sidebar)
            .border_r_1()
            .border_color(cx.theme().sidebar_border)
            .child(
                h_flex()
                    .h(px(36.))
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .pl_3()
                    .pr_1()
                    .window_control_area(WindowControlArea::Drag)
                    .child(wordmark(px(17.), cx))
                    .child(
                        div().occlude().child(
                            Button::new("lock")
                                .ghost()
                                .small()
                                .icon(IconName::Lock)
                                .accessibility_label("Lock")
                                .tooltip("Lock PassLocker (Ctrl+L)")
                                .on_click(cx.listener(|this, _, window, cx| this.lock(window, cx))),
                        ),
                    ),
            )
            .child(div().w_full().flex_none().pb_1().child(self.search_all(cx)))
            .child(
                div().flex_1().min_h_0().mr(-PADDING).child(
                    div()
                        .id("pages")
                        .size_full()
                        .overflow_y_scrollbar()
                        .child(pages),
                ),
            )
            .child(bottom)
            .child(self.edge(cx))
    }
}

pub fn group_icon(main: &Main, group: &str, cx: &App) -> AnyElement {
    match main.icons.get(&site(group)) {
        Some(icon) => img(icon.clone())
            .size_4()
            .flex_none()
            .rounded_sm()
            .into_any_element(),
        None => Icon::new(IconName::Folder)
            .size_4()
            .flex_none()
            .text_color(cx.theme().muted_foreground)
            .into_any_element(),
    }
}

pub fn nav_content(icon: IconName, label: String) -> Div {
    h_flex()
        .w_full()
        .gap_2()
        .child(Icon::new(icon).size_4())
        .child(label)
}

fn number(count: usize, color: Hsla) -> Div {
    div()
        .flex_none()
        .text_xs()
        .text_color(color)
        .child(count.to_string())
}

fn sub_list(items: impl Iterator<Item = impl IntoElement>, line: Hsla) -> Div {
    v_flex().w_full().flex_none().pl(px(17.)).child(
        v_flex()
            .w_full()
            .pl_1p5()
            .gap_0p5()
            .border_l_1()
            .border_color(line)
            .children(items),
    )
}

fn sub_item(
    id: String,
    icon: impl IntoElement,
    name: String,
    count: usize,
    selected: bool,
    cx: &App,
) -> Button {
    let muted = cx.theme().muted_foreground;
    Button::new(SharedString::from(id))
        .ghost()
        .w_full()
        .h(px(28.))
        .px_2()
        .child(
            h_flex()
                .w_full()
                .gap_2()
                .when(!selected, |row| row.text_color(muted))
                .child(icon)
                .child(div().flex_1().min_w_0().truncate().child(name))
                .child(number(count, muted)),
        )
        .selected(selected)
}

#[cfg(test)]
mod tests {
    use gpui_kit::px;

    use super::{Design, NARROWEST, Navigation, Sort, USUAL, WIDEST, shown};

    #[test]
    fn remembers_width_and_closed_lists() {
        let navigation = Navigation {
            groups_closed: true,
            sort: Sort::Changed,
            design: Design::Classic,
            ..Default::default()
        };
        let note = navigation.to_note(px(240.));
        assert_eq!(note, "240 groups-closed classic by-change");
        assert_eq!(Navigation::from_note(&note), (navigation, px(240.)));
    }

    #[test]
    fn leaves_enough_room_for_the_page() {
        assert_eq!(shown(px(340.), px(1080.)), px(340.));
        assert_eq!(shown(px(340.), px(860.)), px(260.));
        assert_eq!(shown(px(340.), px(500.)), NARROWEST);
    }

    #[test]
    fn a_damaged_note_does_no_harm() {
        let usual = (Navigation::default(), USUAL);
        assert_eq!(Navigation::from_note(""), usual);
        assert_eq!(Navigation::from_note("?? -5 NaN"), usual);
        assert_eq!(Navigation::from_note("9999").1, WIDEST);
        assert_eq!(Navigation::from_note("1").1, NARROWEST);
    }
}
