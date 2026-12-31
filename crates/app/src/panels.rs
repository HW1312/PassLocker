use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Icon, Selectable, StyledExt,
        button::{Button, ButtonVariants},
        h_flex,
        input::Input,
        v_flex,
    },
    prelude::*,
    *,
};

use crate::{
    app::Main,
    entries::{PAGE_PADDING, PAGE_TOP, columns, page},
    navigation,
    widgets::{card, hint, row},
};

const NARROWEST: Pixels = px(390.);
const GAP: Pixels = px(20.);
const ROOM_FOR_KEYS: Pixels = px(180.);

pub fn wide_page(id: &'static str, header: Option<Div>, content: impl IntoElement) -> Div {
    let above = if header.is_some() { px(0.) } else { px(16.) };
    v_flex()
        .size_full()
        .children(header.map(|header| {
            div()
                .w_full()
                .flex_none()
                .px(PAGE_PADDING)
                .pt(PAGE_TOP)
                .pb_4()
                .child(header.w_full().h(px(32.)))
        }))
        .child(
            div().flex_1().min_h_0().w_full().child(
                page(id).child(
                    div()
                        .w_full()
                        .px(PAGE_PADDING)
                        .pt(above)
                        .pb(PAGE_PADDING)
                        .child(content),
                ),
            ),
        )
}

pub fn search_field(main: &Main, window: &Window, cx: &App) -> Div {
    let width = navigation::search_width(window);
    div()
        .w(width)
        .flex_none()
        .child(search_box(main, width > ROOM_FOR_KEYS, cx))
}

pub fn search_box(main: &Main, has_room: bool, cx: &App) -> Input {
    let is_empty = main.search.read(cx).value().is_empty();
    Input::new(&main.search)
        .id("search")
        .aria_label("Search")
        .prefix(IconName::Search)
        .cleanable(true)
        .when(is_empty && has_room, |input| {
            input.suffix(hint("Ctrl+F", cx).text_xs())
        })
}

pub fn page_columns(window: &Window, most: usize) -> usize {
    columns(window, NARROWEST).0.min(most)
}

pub fn side_by_side(columns: impl IntoIterator<Item = Vec<AnyElement>>) -> Div {
    div().flex().w_full().gap(GAP).children(
        columns
            .into_iter()
            .map(|column| v_flex().flex_1().min_w_0().gap(GAP).children(column)),
    )
}

pub fn pair(left: Div, right: Div, window: &Window) -> Div {
    if page_columns(window, 2) == 1 {
        return v_flex().w_full().gap(GAP).child(left).child(right);
    }
    div()
        .flex()
        .w_full()
        .gap(GAP)
        .children([left, right].map(|side| div().flex().flex_1().min_w_0().child(side)))
}

pub fn section(title: &'static str, action: Option<Button>, content: Div, cx: &App) -> Div {
    v_flex()
        .w_full()
        .gap_1()
        .child(
            row()
                .w_full()
                .h(px(28.))
                .flex_none()
                .justify_between()
                .px_1()
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(cx.theme().muted_foreground)
                        .child(title),
                )
                .children(action),
        )
        .child(content.flex_grow_1())
}

pub fn rows(items: impl IntoIterator<Item = Div>, cx: &App) -> Div {
    padded_rows(items, px(12.), cx)
}

pub fn low_rows(items: impl IntoIterator<Item = Div>, cx: &App) -> Div {
    padded_rows(items, px(8.), cx)
}

fn padded_rows(items: impl IntoIterator<Item = Div>, padding: Pixels, cx: &App) -> Div {
    card(cx)
        .p_0()
        .gap_0()
        .children(items.into_iter().enumerate().map(|(index, item)| {
            item.w_full().px_4().py(padding).when(index > 0, |item| {
                item.border_t_1().border_color(cx.theme().border)
            })
        }))
}

pub fn setting(
    icon: IconName,
    title: impl Into<SharedString>,
    text: impl Into<SharedString>,
    control: Option<AnyElement>,
    cx: &App,
) -> Div {
    h_flex()
        .gap_3()
        .child(
            h_flex()
                .size_9()
                .flex_none()
                .items_center()
                .justify_center()
                .rounded_lg()
                .bg(cx.theme().muted)
                .child(Icon::new(icon).size_4().text_color(cx.theme().link)),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(div().font_medium().child(title.into()))
                .child(hint(text, cx)),
        )
        .children(control.map(|control| div().flex_none().child(control)))
}

pub fn segments(options: impl IntoIterator<Item = (Button, bool)>, cx: &App) -> Div {
    h_flex()
        .gap_0p5()
        .p_0p5()
        .rounded_lg()
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().background)
        .children(options.into_iter().map(|(button, selected)| {
            let button = button.ghost().selected(selected).flex_auto();
            if selected {
                button.bg(cx.theme().list_active)
            } else {
                button.text_color(cx.theme().muted_foreground)
            }
        }))
}

pub fn step(number: usize, text: impl Into<SharedString>, cx: &App) -> Div {
    h_flex()
        .w_full()
        .items_start()
        .gap_3()
        .child(
            h_flex()
                .size_6()
                .flex_none()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(cx.theme().list_active)
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().link)
                .child(number.to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .pt_0p5()
                .text_sm()
                .child(text.into()),
        )
}
