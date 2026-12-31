use std::f32::consts::TAU;

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Disableable, Icon, Sizable, StyledExt,
        button::{Button, ButtonCustomVariant, ButtonVariants},
        slider::{Slider, SliderEvent, SliderState},
        switch::Switch,
        v_flex,
    },
    prelude::*,
    *,
};
use vault_core::{
    Secret,
    generator::{self, PasswordOptions},
};

use crate::{
    app::{Main, PassLocker},
    entries::{HIDDEN, day},
    motion::{CopyMark, CreatedNow, Creation, MarkNow, copy_icon},
    panels::{low_rows, pair, rows, section, segments, wide_page},
    widgets::{card, hint, page_title, row},
};

const STRENGTHS: [(f64, &str); 4] = [
    (0., "Weak"),
    (56., "Fair"),
    (75., "Strong"),
    (100., "Very strong"),
];

fn symbol_color(cx: &App) -> Hsla {
    if cx.theme().is_dark() {
        cx.theme().warning
    } else {
        rgb(0xB45309).into()
    }
}

fn colored(password: &str, created: Option<&CreatedNow>, cx: &App) -> StyledText {
    let theme = cx.theme();
    let (letter, digit, symbol) = (theme.foreground, theme.link, symbol_color(cx));
    let behind = theme.group_box;
    let mut text = String::with_capacity(password.len());
    let mut highlights = Vec::new();
    for (index, real) in password.chars().enumerate() {
        let (shown, opacity) = match created {
            Some(created) => created.character(index, real),
            None => (real, 1.),
        };
        let color = if shown.is_alphabetic() {
            letter
        } else if shown.is_ascii_digit() {
            digit
        } else {
            symbol
        };
        let start = text.len();
        text.push(shown);
        highlights.push((
            start..text.len(),
            behind.blend(color.opacity(opacity)).into(),
        ));
    }
    StyledText::new(text).with_highlights(highlights)
}

fn strength(bits: Option<f64>, cx: &App) -> Div {
    let reached = STRENGTHS
        .iter()
        .filter(|(needed, _)| bits.is_some_and(|bits| bits >= *needed))
        .count();
    let theme = cx.theme();
    let color = match reached {
        0 | 1 => theme.danger,
        2 => theme.warning,
        _ => theme.success,
    };
    let name = reached.checked_sub(1).map_or("", |last| STRENGTHS[last].1);
    v_flex()
        .w(px(300.))
        .max_w_full()
        .gap_2()
        .child(
            row()
                .w_full()
                .gap_1()
                .children((0..STRENGTHS.len()).map(|index| {
                    div()
                        .flex_1()
                        .h(px(4.))
                        .rounded_full()
                        .bg(if index < reached { color } else { theme.border })
                })),
        )
        .child(
            div()
                .w_full()
                .h(px(21.))
                .text_center()
                .text_sm()
                .text_color(color)
                .child(name),
        )
}

pub struct GeneratorState {
    options: PasswordOptions,
    words: usize,
    use_words: bool,
    result: Option<Secret>,
    shown: Option<usize>,
    copied: CopyMark,
    creation: Creation,
    length_slider: Entity<SliderState>,
    words_slider: Entity<SliderState>,
    _subscriptions: [Subscription; 2],
}

impl GeneratorState {
    pub fn new(window: &Window, cx: &mut Context<PassLocker>) -> Self {
        let options = PasswordOptions::default();
        let words = 6;
        let slider = |min: usize, max: usize, value: usize, cx: &mut Context<PassLocker>| {
            cx.new(|_| {
                SliderState::new()
                    .min(min as f32)
                    .max(max as f32)
                    .step(1.)
                    .default_value(value as f32)
            })
        };
        let length_slider = slider(generator::MIN_LENGTH, 64, options.length, cx);
        let words_slider = slider(generator::MIN_WORDS, generator::MAX_WORDS, words, cx);
        let subscribe = |slider: &Entity<SliderState>,
                         apply: fn(&mut GeneratorState, usize),
                         cx: &mut Context<PassLocker>| {
            cx.subscribe_in(
                slider,
                window,
                move |this, _, event: &SliderEvent, _, cx| {
                    let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
                    if let Some(main) = this.main() {
                        apply(&mut main.generator, value.end().round() as usize);
                        main.generator.regenerate();
                        cx.notify();
                    }
                },
            )
        };
        let subscriptions = [
            subscribe(
                &length_slider,
                |state, value| state.options.length = value,
                cx,
            ),
            subscribe(&words_slider, |state, value| state.words = value, cx),
        ];
        let mut state = Self {
            options,
            words,
            use_words: false,
            result: None,
            shown: None,
            copied: CopyMark::default(),
            creation: Creation::default(),
            length_slider,
            words_slider,
            _subscriptions: subscriptions,
        };
        state.regenerate();
        state
    }

    pub fn generate(&self) -> vault_core::Result<Secret> {
        if self.use_words {
            generator::passphrase(self.words, "-")
        } else {
            generator::password(&self.options)
        }
    }

    pub fn generate_up_to(&self, longest: Option<usize>) -> vault_core::Result<Secret> {
        let generated = self.generate()?;
        match longest {
            Some(longest) if generated.expose().chars().count() > longest => {
                generator::password(&PasswordOptions {
                    length: longest.min(self.options.length).max(generator::MIN_LENGTH),
                    ..self.options.clone()
                })
            }
            _ => Ok(generated),
        }
    }

    fn regenerate(&mut self) {
        self.result = self.generate().ok();
        self.copied.hide();
        self.creation.finish();
    }

    fn entropy_bits(&self) -> f64 {
        if self.use_words {
            generator::passphrase_entropy_bits(self.words)
        } else {
            self.options.entropy_bits()
        }
    }
}

fn copy_button(copied: Option<&MarkNow>, cx: &mut Context<PassLocker>) -> Button {
    let green = copied.map_or(0., |mark| mark.green);
    let label = if green > 0.5 { "Copied" } else { "Copy" };
    let button = Button::new("copy-generated");
    let button = if copied.is_some() {
        let theme = cx.theme();
        let tinted = theme.group_box.blend(theme.success.opacity(0.16));
        let mix = |from: Hsla, to: Hsla| from.blend(to.opacity(green));
        let background = mix(theme.primary_hover, tinted);
        let style = ButtonCustomVariant::new(cx)
            .color(background)
            .hover(background)
            .active(background)
            .foreground(mix(theme.primary_foreground, theme.success));
        button.custom(style).bg(background)
    } else {
        button.primary()
    };
    button
        .w(px(104.))
        .accessibility_label(label)
        .child(row().child(copy_icon(copied, cx)).child(label))
        .on_click(cx.listener(|this, _, window, cx| this.copy_generated(window, cx)))
}

impl PassLocker {
    fn change_generator(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut GeneratorState),
    ) {
        if let Some(main) = self.main() {
            change(&mut main.generator);
            main.generator.regenerate();
            main.generator.creation.start();
            cx.notify();
        }
    }

    fn copy_generated(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(secret) = self.main().and_then(|main| main.generator.result.clone()) else {
            return;
        };
        if self.copy("Password", secret.expose(), window, cx)
            && let Some(main) = self.main()
        {
            main.generator.copied.show();
            cx.notify();
        }
    }

    fn generated_section(&self, main: &Main, cx: &mut Context<Self>) -> Div {
        let title = "Used in the browser";
        let generated = &main.vault.data.generated;
        if generated.is_empty() {
            let empty = card(cx)
                .items_center()
                .justify_center()
                .gap_2()
                .p_8()
                .text_center()
                .child(
                    Icon::new(IconName::Globe)
                        .size_6()
                        .text_color(cx.theme().muted_foreground),
                )
                .child(
                    hint(
                        "Passwords the browser extension filled in that you have not saved yet show up here.",
                        cx,
                    )
                    .max_w(px(300.)),
                );
            return section(title, None, empty, cx);
        }
        let items = generated.iter().enumerate().map(|(index, item)| {
            let shown = main.generator.shown == Some(index);
            let (icon, verb) = if shown {
                (IconName::EyeOff, "Hide")
            } else {
                (IconName::Eye, "Show")
            };
            let button = |id: &'static str, icon: IconName, label: &'static str| {
                Button::new((id, index))
                    .ghost()
                    .icon(icon)
                    .accessibility_label(label)
                    .tooltip(label)
            };
            row()
                .w_full()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(hint(
                            format!("{}, {}", item.website, day(item.created_at)),
                            cx,
                        ))
                        .child(if shown {
                            div()
                                .font_family("Consolas")
                                .child(item.password.expose().to_owned())
                        } else {
                            div().child(HIDDEN)
                        }),
                )
                .child(button("show-generated", icon, verb).on_click(cx.listener(
                    move |this, _, _, cx| {
                        if let Some(main) = this.main() {
                            main.generator.shown = (!shown).then_some(index);
                            cx.notify();
                        }
                    },
                )))
                .child(
                    button("copy-generated", IconName::Copy, "Copy password").on_click(
                        cx.listener(move |this, _, window, cx| {
                            let password = this.main().and_then(|main| {
                                let item = main.vault.data.generated.get(index)?;
                                Some(item.password.clone())
                            });
                            if let Some(password) = password {
                                this.copy("Password", password.expose(), window, cx);
                            }
                        }),
                    ),
                )
                .child(
                    button("save-generated", IconName::Plus, "Save as a login").on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.save_generated(index, window, cx)
                        }),
                    ),
                )
        });
        let items: Vec<Div> = items.collect();
        let clear = Button::new("clear-generated")
            .ghost()
            .small()
            .label("Clear")
            .on_click(cx.listener(|this, _, window, cx| {
                this.commit(window, cx, |vault| {
                    vault.data.generated.clear();
                    Ok(())
                });
            }));
        section(title, Some(clear), rows(items, cx), cx)
    }

    pub fn generator_page(
        &self,
        main: &Main,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let state = &main.generator;
        let kind = |id: &'static str, label: &'static str, words: bool| {
            let button =
                Button::new(id)
                    .label(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.change_generator(cx, |state| state.use_words = words)
                    }));
            (button, state.use_words == words)
        };
        let kinds = segments(
            [
                kind("kind-password", "Password", false),
                kind("kind-words", "Passphrase", true),
            ],
            cx,
        );
        let still = cx.reduce_motion();
        let password = state.result.as_ref().map(Secret::expose);
        let created = password
            .filter(|_| !still)
            .and_then(|password| state.creation.now(password.chars().count()));
        let copied = state.copied.now(still);
        if created.is_some() || copied.is_some() {
            window.request_animation_frame();
        }
        let result = match password {
            Some(password) => colored(password, created.as_ref(), cx),
            None => StyledText::new("Select at least one character type."),
        };
        let bits = password.map(|_| state.entropy_bits());
        let turned = created.as_ref().map_or(0., |created| created.turned);
        let buttons = row()
            .child(copy_button(copied.as_ref(), cx).disabled(password.is_none()))
            .child(
                Button::new("regenerate")
                    .outline()
                    .icon(Icon::new(IconName::RefreshCw).rotate(radians(turned * TAU)))
                    .label("Generate again")
                    .on_click(cx.listener(|this, _, _, cx| this.change_generator(cx, |_| {}))),
            )
            .child(
                Button::new("save-as-login")
                    .outline()
                    .icon(IconName::Plus)
                    .label("Save as login")
                    .disabled(password.is_none())
                    .on_click(cx.listener(|this, _, window, cx| {
                        let password = this.main().and_then(|main| main.generator.result.clone());
                        if let Some(password) = password {
                            this.save_password(password, window, cx);
                        }
                    })),
            );
        let shown = card(cx)
            .items_center()
            .gap_5()
            .p_6()
            .child(
                v_flex()
                    .w_full()
                    .min_h(px(68.))
                    .justify_center()
                    .text_center()
                    .text_size(px(24.))
                    .line_height(px(34.))
                    .font_family("Consolas")
                    .child(div().w_full().child(result)),
            )
            .child(strength(bits, cx))
            .child(buttons);
        let options = self.generator_options(state, cx);
        let options = section("Options", None, low_rows(options, cx), cx);
        let generated = self.generated_section(main, cx);
        wide_page(
            "generator",
            Some(
                row()
                    .justify_between()
                    .child(page_title("Generator"))
                    .child(kinds),
            ),
            v_flex()
                .w_full()
                .gap_4()
                .child(shown)
                .child(pair(options, generated, window)),
        )
    }

    fn generator_options(&self, state: &GeneratorState, cx: &mut Context<Self>) -> Vec<Div> {
        let amount = |label: &'static str, value: usize, slider: &Entity<SliderState>| {
            v_flex()
                .gap_3()
                .pb_2()
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .child(label)
                        .child(div().font_semibold().child(value.to_string())),
                )
                .child(Slider::new(slider).accessibility_label(label))
        };
        if state.use_words {
            return vec![
                amount("Number of words", state.words, &state.words_slider),
                hint(
                    "A passphrase is easy to type and remember, good as a master password.",
                    cx,
                ),
            ];
        }
        let options = &state.options;
        let (letters, digits) = (cx.theme().muted_foreground, cx.theme().link);
        let symbols = symbol_color(cx);
        let toggle = |id: &'static str,
                      label: &'static str,
                      example: &'static str,
                      color: Hsla,
                      value: bool,
                      field: fn(&mut PasswordOptions) -> &mut bool| {
            let switch = Switch::new(id)
                .accessibility_label(label)
                .checked(value)
                .on_change(cx.listener(move |this, checked: &bool, _, cx| {
                    let checked = *checked;
                    this.change_generator(cx, |state| *field(&mut state.options) = checked)
                }));
            row()
                .child(label)
                .child(
                    div()
                        .flex_1()
                        .text_sm()
                        .font_family("Consolas")
                        .text_color(color)
                        .child(example),
                )
                .child(switch)
        };
        vec![
            amount("Length", options.length, &state.length_slider),
            toggle(
                "lower",
                "Lowercase letters",
                "a–z",
                letters,
                options.lower,
                |o| &mut o.lower,
            ),
            toggle(
                "upper",
                "Uppercase letters",
                "A–Z",
                letters,
                options.upper,
                |o| &mut o.upper,
            ),
            toggle("digits", "Digits", "0–9", digits, options.digits, |o| {
                &mut o.digits
            }),
            toggle(
                "symbols",
                "Symbols",
                "!#$%…",
                symbols,
                options.symbols,
                |o| &mut o.symbols,
            ),
            toggle(
                "ambiguous",
                "Leave out lookalikes",
                "l 1 O 0",
                letters,
                options.avoid_ambiguous,
                |o| &mut o.avoid_ambiguous,
            ),
        ]
    }
}
