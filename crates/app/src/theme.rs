use gpui_kit::{component::Theme, *};

use crate::navigation::{self, Design};

struct Palette {
    sidebar: u32,
    list: u32,
    background: u32,
    card: u32,
    border: u32,
    muted: u32,
    muted_foreground: u32,
    foreground: u32,
    primary: u32,
    primary_hover: u32,
    primary_active: u32,
    accent_text: u32,
    selected: u32,
    hover: u32,
}

const DARK: Palette = Palette {
    sidebar: 0x0B0E16,
    list: 0x10141E,
    background: 0x151A26,
    card: 0x1B2130,
    border: 0x283042,
    muted: 0x222A3B,
    muted_foreground: 0x97A3B8,
    foreground: 0xE8ECF4,
    primary: 0x2F6BE6,
    primary_hover: 0x3B78F2,
    primary_active: 0x2459C7,
    accent_text: 0x7DAEFF,
    selected: 0x1C3158,
    hover: 0x1A2131,
};

const LIGHT: Palette = Palette {
    sidebar: 0xEDF1F8,
    list: 0xF6F8FC,
    background: 0xFFFFFF,
    card: 0xF8FAFD,
    border: 0xDCE3EE,
    muted: 0xEAEFF7,
    muted_foreground: 0x5A6780,
    foreground: 0x141A26,
    primary: 0x2459C7,
    primary_hover: 0x2F6BE6,
    primary_active: 0x1D4AA8,
    accent_text: 0x2459C7,
    selected: 0xD5E3FF,
    hover: 0xE6ECF6,
};

const NEW_DARK: Palette = Palette {
    sidebar: 0x090C13,
    list: 0x10151F,
    background: 0x181E2B,
    card: 0x212939,
    border: 0x2E384C,
    muted: 0x2A3448,
    muted_foreground: 0x9BA7BC,
    foreground: 0xEEF2F9,
    selected: 0x1F3B6E,
    hover: 0x283247,
    ..DARK
};

const NEW_LIGHT: Palette = Palette {
    sidebar: 0xE3E9F4,
    list: 0xF9FBFE,
    background: 0xEFF3F9,
    card: 0xFFFFFF,
    border: 0xD3DCE9,
    muted: 0xE4EAF4,
    muted_foreground: 0x55627A,
    hover: 0xE8EEF8,
    ..LIGHT
};

fn palette(is_dark: bool) -> Palette {
    match (navigation::design(), is_dark) {
        (Design::New, true) => NEW_DARK,
        (Design::New, false) => NEW_LIGHT,
        (Design::Classic, true) => DARK,
        (Design::Classic, false) => LIGHT,
    }
}

pub fn apply(cx: &mut App) {
    Theme::sync_system_appearance(None, cx);
    #[cfg(feature = "ui-driver")]
    if std::env::var_os("PASSLOCKER_TEST_LIGHT").is_some() {
        Theme::change(gpui_kit::component::ThemeMode::Light, None, cx);
    }
    Theme::update(cx, |theme| {
        let palette = palette(theme.is_dark());
        let color = |hex: u32| Hsla::from(rgb(hex));
        let white = color(0xFFFFFF);
        theme.focus_ring = false;
        let colors = &mut theme.colors;

        colors.background = color(palette.background);
        colors.foreground = color(palette.foreground);
        colors.border = color(palette.border);
        colors.input = color(palette.border);
        colors.group_box = color(palette.card);
        colors.popover = color(palette.card);
        colors.popover_foreground = color(palette.foreground);
        colors.muted = color(palette.muted);
        colors.muted_foreground = color(palette.muted_foreground);
        colors.title_bar = color(palette.sidebar);
        colors.title_bar_border = color(palette.border);
        colors.sidebar = color(palette.sidebar);
        colors.sidebar_border = color(palette.border);

        colors.list = color(palette.list);
        colors.list_hover = color(palette.hover);
        colors.list_active = color(palette.selected);
        colors.accent = color(palette.hover);
        colors.accent_foreground = color(palette.foreground);

        colors.secondary = color(palette.muted);
        colors.secondary_hover = color(palette.hover);
        colors.secondary_active = color(palette.selected);
        colors.secondary_foreground = color(palette.foreground);
        colors.button_secondary = color(palette.muted);
        colors.button_secondary_hover = color(palette.hover);
        colors.button_secondary_active = color(palette.selected);
        colors.button_secondary_foreground = color(palette.foreground);
        colors.button = color(palette.card);
        colors.button_hover = color(palette.hover);
        colors.button_active = color(palette.selected);
        colors.button_foreground = color(palette.foreground);
        colors.switch = color(palette.border);
        colors.switch_thumb = white;
        colors.slider_thumb = white;

        colors.primary = color(palette.primary);
        colors.primary_hover = color(palette.primary_hover);
        colors.primary_active = color(palette.primary_active);
        colors.primary_foreground = white;
        colors.button_primary = color(palette.primary);
        colors.button_primary_hover = color(palette.primary_hover);
        colors.button_primary_active = color(palette.primary_active);
        colors.button_primary_foreground = white;
        colors.link = color(palette.accent_text);
        colors.link_hover = color(palette.accent_text);
        colors.link_active = color(palette.accent_text);
        colors.ring = color(palette.accent_text);
        colors.caret = color(palette.accent_text);
        colors.progress_bar = color(palette.accent_text);
        colors.slider_bar = color(palette.primary);
        colors.selection = color(palette.primary).opacity(0.35);
    });
}
