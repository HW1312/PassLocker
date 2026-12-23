use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Sizable, StyledExt,
        button::{Button, ButtonVariants},
        h_flex,
        input::Input,
        progress::ProgressCircle,
        v_flex,
    },
    prelude::*,
    *,
};
use vault_core::{Entry, unix_now};

use crate::{
    app::{Main, PassLocker, Section},
    drag,
    entries::{CARD_GAP, PAGE_PADDING, centered, columns, page},
    widgets::{action_tile, heading, hint, row, welcome},
};

const ALMOST_OVER: u64 = 5;

impl PassLocker {
    fn import_codes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.go_to(Section::Import, None, window, cx);
        self.pick_otp_images(window, cx);
    }

    pub fn authenticator_page(
        &self,
        main: &Main,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if main.vault.data.active().all(|entry| entry.otp.is_none()) {
            return self.no_codes(cx).into_any_element();
        }

        let codes = main.visible(cx);
        let nothing_found = codes.is_empty();
        let (_, width) = columns(window, px(250.));
        let cards: Vec<AnyElement> = codes
            .into_iter()
            .enumerate()
            .filter_map(|(index, entry)| self.code_card(main, index, entry, width, cx))
            .collect();
        page("authenticator")
            .child(
                v_flex()
                    .w_full()
                    .gap_4()
                    .p(PAGE_PADDING)
                    .child(
                        row()
                            .w_full()
                            .gap_3()
                            .child(heading("Authenticator").flex_1())
                            .child(
                                div().w(px(260.)).flex_none().child(
                                    Input::new(&main.search)
                                        .id("search")
                                        .aria_label("Search")
                                        .prefix(IconName::Search)
                                        .cleanable(true),
                                ),
                            )
                            .child(
                                Button::new("import-codes")
                                    .outline()
                                    .icon(IconName::QrCode)
                                    .label("Import")
                                    .tooltip("From Google Authenticator")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.import_codes(window, cx)
                                    })),
                            )
                            .child(
                                Button::new("new-code")
                                    .primary()
                                    .icon(IconName::Plus)
                                    .label("Add code")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.new_entry(window, cx)
                                    })),
                            ),
                    )
                    .child(h_flex().w_full().flex_wrap().gap(CARD_GAP).children(cards))
                    .child(hint(
                        if nothing_found {
                            "Nothing found."
                        } else {
                            "Click a code to copy it."
                        },
                        cx,
                    )),
            )
            .into_any_element()
    }

    fn code_card(
        &self,
        main: &Main,
        index: usize,
        entry: &Entry,
        width: Pixels,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let config = entry.otp.as_ref()?;
        let now = unix_now();
        let left = config.seconds_left(now);
        let code = config.code_at(now).map_or_else(
            |error| error.to_string(),
            |code| {
                let (head, tail) = code.expose().split_at(code.expose().len() / 2);
                format!("{head} {tail}")
            },
        );
        let theme = cx.theme();
        let color = if left <= ALMOST_OVER {
            theme.warning
        } else {
            theme.link
        };
        let id = entry.id;
        let copied = config.clone();
        Some(
            v_flex()
                .id(("code", index))
                .role(Role::Button)
                .aria_label(format!("Copy code for {}", entry.title))
                .tab_index(0)
                .on_mouse_down(MouseButton::Left, |event, window, _| {
                    drag::press(event, window)
                })
                .w(width)
                .flex_none()
                .gap_3()
                .p_3()
                .rounded_lg()
                .border_1()
                .border_color(theme.border)
                .bg(theme.group_box)
                .cursor_pointer()
                .hover(|style| style.border_color(theme.primary).bg(theme.list_hover))
                .focus_visible(|style| style.border_color(theme.ring))
                .child(
                    h_flex()
                        .w_full()
                        .gap_3()
                        .child(self.entry_icon(main, entry, cx))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .w_full()
                                        .truncate()
                                        .font_semibold()
                                        .child(entry.title.clone()),
                                )
                                .child(hint(entry.username.clone(), cx).w_full().truncate()),
                        )
                        .child(
                            Button::new(("open-code", index))
                                .ghost()
                                .small()
                                .icon(IconName::ChevronRight)
                                .accessibility_label(format!("Details of {}", entry.title))
                                .tooltip("Details")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.open_entry(id, cx);
                                })),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .child(
                            div()
                                .flex_1()
                                .text_2xl()
                                .font_family("Consolas")
                                .text_color(color)
                                .child(code),
                        )
                        .child(
                            ProgressCircle::new(("code-left", index))
                                .value(left as f32 / config.period.max(1) as f32 * 100.)
                                .color(color)
                                .accessibility_label("Time left"),
                        )
                        .child(hint(format!("{left} s"), cx).w(px(30.))),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Ok(code) = copied.code_at(unix_now()) {
                        this.copy("Code", code.expose(), window, cx);
                    }
                }))
                .into_any_element(),
        )
    }

    fn no_codes(&self, cx: &mut Context<Self>) -> impl IntoElement {
        centered(
            welcome(
                IconName::ShieldCheck,
                "No codes yet",
                "Works with every service that supports Google Authenticator, Microsoft Authenticator or Authy.",
                cx,
            )
            .child(
                action_tile(
                    "new-code",
                    IconName::Plus,
                    "Add code",
                    "With a secret or a QR image from the website",
                    true,
                    cx,
                )
                .on_click(cx.listener(|this, _, window, cx| this.new_entry(window, cx))),
            )
            .child(
                action_tile(
                    "import-codes",
                    IconName::QrCode,
                    "Import from Google Authenticator",
                    "With images of its export QR codes",
                    false,
                    cx,
                )
                .on_click(cx.listener(|this, _, window, cx| this.import_codes(window, cx))),
            ),
        )
    }

    pub fn no_passwords(&self, cx: &mut Context<Self>) -> impl IntoElement {
        centered(
            welcome(
                IconName::KeyRound,
                "No passwords yet",
                "Bring them over from your browser or start with a single one.",
                cx,
            )
            .child(
                action_tile(
                    "start-import",
                    IconName::Download,
                    "Import from browser",
                    "Chrome, Edge or Brave, one profile at a time",
                    true,
                    cx,
                )
                .on_click(
                    cx.listener(|this, _, window, cx| {
                        this.go_to(Section::Import, None, window, cx)
                    }),
                ),
            )
            .child(
                action_tile(
                    "new-entry",
                    IconName::Plus,
                    "Add password",
                    "Type it in or let PassLocker generate one",
                    false,
                    cx,
                )
                .on_click(cx.listener(|this, _, window, cx| this.new_entry(window, cx))),
            ),
        )
    }
}
