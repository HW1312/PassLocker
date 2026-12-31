use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        menu::ContextMenuExt,
        progress::ProgressCircle,
        v_flex,
    },
    prelude::*,
    *,
};
use vault_core::{Entry, import::site, unix_now};

use crate::{
    app::{Main, PassLocker, Section},
    drag,
    entries::{CARD_GAP, PAGE_PADDING, PAGE_TOP, centered, columns, marked_title},
    entry_menu::entry_menu,
    list_page::{LIST_PADDING, code_color, list_width, next_code, spaced_code, time_bar},
    navigation::{self, Design},
    panels::{search_field, wide_page},
    widgets::{action_tile, hint, page_title, row, welcome},
};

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
        let width = match (navigation::design(), list_width(window)) {
            (Design::New, Some(list)) => list - LIST_PADDING * 2.,
            (Design::New, None) => columns(window, px(290.)).1,
            (Design::Classic, _) => columns(window, px(250.)).1,
        };
        let cards: Vec<AnyElement> = codes
            .into_iter()
            .enumerate()
            .filter_map(|(index, entry)| self.code_card(main, index, entry, width, cx))
            .collect();
        if navigation::design() == Design::New && list_width(window).is_some() {
            return self.code_list(main, cards, window, cx);
        }
        let header = row()
            .gap_3()
            .child(page_title("Authenticator"))
            .child(hint(cards.len().to_string(), cx))
            .child(div().flex_1())
            .child(search_field(main, window, cx))
            .child(
                Button::new("import-codes")
                    .outline()
                    .icon(IconName::QrCode)
                    .label("Import")
                    .tooltip("From Google Authenticator")
                    .on_click(cx.listener(|this, _, window, cx| this.import_codes(window, cx))),
            )
            .child(
                Button::new("new-code")
                    .primary()
                    .icon(IconName::Plus)
                    .label("Add code")
                    .tooltip("Ctrl+N")
                    .on_click(cx.listener(|this, _, window, cx| this.new_entry(window, cx))),
            );
        if nothing_found {
            return v_flex()
                .size_full()
                .child(header.w_full().px(PAGE_PADDING).pt(PAGE_TOP).pb_4())
                .child(div().flex_1().min_h_0().w_full().child(self.nothing_found(
                    main,
                    "Authenticator",
                    cx,
                )))
                .into_any_element();
        }
        wide_page(
            "authenticator",
            Some(header),
            v_flex()
                .w_full()
                .gap_4()
                .child(h_flex().w_full().flex_wrap().gap(CARD_GAP).children(cards))
                .child(hint("Click a code to copy it.", cx)),
        )
        .into_any_element()
    }

    fn code_list(
        &self,
        main: &Main,
        cards: Vec<AnyElement>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let actions = row()
            .flex_none()
            .child(
                Button::new("import-codes")
                    .outline()
                    .icon(IconName::QrCode)
                    .accessibility_label("Import")
                    .tooltip("Import from Google Authenticator")
                    .on_click(cx.listener(|this, _, window, cx| this.import_codes(window, cx))),
            )
            .child(
                Button::new("new-code")
                    .primary()
                    .icon(IconName::Plus)
                    .accessibility_label("Add code")
                    .tooltip("Add code (Ctrl+N)")
                    .on_click(cx.listener(|this, _, window, cx| this.new_entry(window, cx))),
            );
        let header = self.list_header(main, None, "Authenticator", cards.len(), actions, cx);
        let list = if cards.is_empty() {
            self.nothing_found(main, "Authenticator", cx)
                .into_any_element()
        } else {
            v_flex()
                .id("code-list")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&main.code_scroll)
                .px(LIST_PADDING)
                .pb(LIST_PADDING)
                .gap_2()
                .children(cards)
                .into_any_element()
        };
        let left = v_flex()
            .size_full()
            .child(header)
            .child(div().flex_1().min_h_0().w_full().child(list));
        self.beside(main, left, window, cx)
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
        let code = spaced_code(config, now);
        let next = next_code(config, now);
        let is_new = navigation::design() == Design::New;
        let is_active = main.shows_beside && main.selected == Some(entry.id);
        let subtitle = if entry.username.is_empty() {
            site(&entry.url)
        } else {
            entry.username.clone()
        };
        let theme = cx.theme();
        let color = code_color(left, cx);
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
                .border_color(if is_active {
                    theme.primary
                } else {
                    theme.border
                })
                .bg(if is_active {
                    theme.list_active
                } else {
                    theme.group_box
                })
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
                                .child(marked_title(entry, cx))
                                .child(hint(subtitle, cx).w_full().truncate()),
                        )
                        .children((!main.shows_beside).then(|| {
                            Button::new(("open-code", index))
                                .ghost()
                                .small()
                                .icon(IconName::ChevronRight)
                                .accessibility_label(format!("Details of {}", entry.title))
                                .tooltip("Details")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.open_entry(id, cx);
                                }))
                        })),
                )
                .child(
                    row()
                        .w_full()
                        .child(
                            div()
                                .flex_none()
                                .text_2xl()
                                .when(is_new, |code| code.text_size(px(30.)))
                                .font_family("Consolas")
                                .text_color(color)
                                .child(code),
                        )
                        .child(div().flex_1().min_w_0().children(
                            next.map(|next| hint(next, cx).font_family("Consolas").truncate()),
                        ))
                        .when(!is_new, |row| {
                            row.child(
                                ProgressCircle::new(("code-left", index))
                                    .value(left as f32 / config.period.max(1) as f32 * 100.)
                                    .color(color)
                                    .accessibility_label("Time left"),
                            )
                        })
                        .child(hint(format!("{left} s"), cx).w(px(30.)).text_right()),
                )
                .children(is_new.then(|| time_bar(config, now, cx)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Ok(code) = copied.code_at(unix_now()) {
                        this.copy("Code", code.expose(), window, cx);
                    }
                    if this.main().is_some_and(|main| main.shows_beside) {
                        this.open_entry(id, cx);
                    }
                }))
                .context_menu(entry_menu(cx.weak_entity(), entry))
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
