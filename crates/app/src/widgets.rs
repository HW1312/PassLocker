use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Icon, Selectable,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputState},
        v_flex,
    },
    prelude::*,
    *,
};
use vault_core::Secret;

use crate::{
    assets::LOGO,
    navigation::{self, Design},
};

const LOGO_SIZE: f32 = 1.;
const LOGO_MARGIN: f32 = 0.16;

pub fn password_input(
    placeholder: &'static str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<InputState> {
    cx.new(|cx| {
        InputState::new(window, cx)
            .masked(true)
            .placeholder(placeholder)
    })
}

pub fn text_input(
    placeholder: &'static str,
    value: &str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<InputState> {
    let value = SharedString::from(value.to_owned());
    cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(placeholder)
            .default_value(value)
    })
}

pub fn read_secret(input: &Entity<InputState>, cx: &App) -> Secret {
    Secret::new(input.read(cx).value().as_ref())
}

pub fn labeled(label: &'static str, input: Input, cx: &App) -> Div {
    v_flex()
        .gap_1()
        .w_full()
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .child(input.aria_label(label))
}

pub fn heading(title: impl Into<SharedString>) -> Div {
    div()
        .text_xl()
        .font_weight(FontWeight::SEMIBOLD)
        .child(title.into())
}

pub fn page_title(title: impl Into<SharedString>) -> Div {
    match navigation::design() {
        Design::New => heading(title)
            .text_size(px(22.))
            .font_weight(FontWeight::BOLD),
        Design::Classic => heading(title),
    }
}

pub fn wordmark(size: Pixels, cx: &App) -> impl IntoElement {
    let logo = size * LOGO_SIZE;
    h_flex()
        .id("wordmark")
        .role(Role::Image)
        .aria_label("PassLocker")
        .flex_none()
        .items_center()
        .text_size(size)
        .font_weight(FontWeight::SEMIBOLD)
        .child(
            Icon::empty()
                .path(LOGO)
                .size(logo)
                .ml(logo * -LOGO_MARGIN)
                .text_color(cx.theme().link),
        )
        .child(
            div()
                .ml(logo * -LOGO_MARGIN + size * 0.08)
                .child("assLocker"),
        )
}

pub fn hint(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

pub fn error_line(message: &Option<String>, cx: &App) -> Option<Div> {
    let message = message.clone()?;
    Some(div().text_sm().text_color(cx.theme().danger).child(message))
}

pub fn card(cx: &App) -> Div {
    v_flex()
        .w_full()
        .gap_3()
        .p_4()
        .rounded_lg()
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().group_box)
        .when(navigation::design() == Design::New, |card| {
            card.rounded_xl().shadow_sm()
        })
}

pub fn letter_tile(name: &str, cx: &App) -> Div {
    let letter = name
        .chars()
        .find(|c| c.is_alphanumeric())
        .map_or("?".to_owned(), |c| c.to_uppercase().collect());
    let hash = name.to_lowercase().bytes().fold(0u32, |hash, byte| {
        hash.wrapping_mul(31).wrapping_add(byte.into())
    });
    let hue = (hash % 12) as f32 / 12.;
    let (background, text) = if cx.theme().is_dark() {
        (hsla(hue, 0.45, 0.24, 1.), hsla(hue, 0.85, 0.8, 1.))
    } else {
        (hsla(hue, 0.7, 0.88, 1.), hsla(hue, 0.7, 0.28, 1.))
    };
    h_flex()
        .size_8()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded_md()
        .bg(background)
        .text_color(text)
        .font_weight(FontWeight::SEMIBOLD)
        .child(letter)
}

pub fn action_tile(
    id: &'static str,
    icon: IconName,
    title: &'static str,
    text: &'static str,
    primary: bool,
    cx: &App,
) -> Button {
    let muted = if primary {
        cx.theme().primary_foreground.opacity(0.85)
    } else {
        cx.theme().muted_foreground
    };
    let button = Button::new(id)
        .accessibility_label(title)
        .w_full()
        .h(px(76.))
        .child(
            h_flex()
                .w_full()
                .gap_4()
                .px_2()
                .child(Icon::new(icon).size_6().flex_none())
                .child(
                    v_flex()
                        .items_start()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(div().text_sm().text_color(muted).child(text)),
                ),
        );
    if primary {
        button.primary()
    } else {
        button.outline()
    }
}

pub fn welcome(icon: IconName, title: &'static str, text: &'static str, cx: &App) -> Div {
    v_flex().w(px(440.)).gap_3().child(
        v_flex()
            .items_center()
            .text_center()
            .gap_2()
            .pb_4()
            .child(
                h_flex()
                    .size_16()
                    .items_center()
                    .justify_center()
                    .rounded_xl()
                    .bg(cx.theme().list_active)
                    .child(Icon::new(icon).size_8().text_color(cx.theme().link)),
            )
            .child(heading(title).pt_2())
            .child(hint(text, cx)),
    )
}

pub fn empty_state(
    icon: impl Into<Icon>,
    title: &'static str,
    text: impl Into<SharedString>,
    cx: &App,
) -> Div {
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap_2()
        .p_8()
        .text_center()
        .child(icon.into().size_8().text_color(cx.theme().muted_foreground))
        .child(div().font_weight(FontWeight::MEDIUM).child(title))
        .child(hint(text, cx).max_w(px(320.)))
}

pub fn row() -> Div {
    h_flex().gap_2().items_center()
}

pub fn choice(button: Button, selected: bool, cx: &App) -> Button {
    let button = button.outline().selected(selected);
    if selected {
        button
            .bg(cx.theme().list_active)
            .border_color(cx.theme().primary)
    } else {
        button
    }
}
