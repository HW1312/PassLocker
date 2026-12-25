use gpui_kit::{
    assets::IconName,
    component::{
        button::{Button, ButtonVariants},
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
    entries::{HIDDEN, day, page},
    widgets::{card, choice, heading, hint, row},
};

pub struct GeneratorState {
    options: PasswordOptions,
    words: usize,
    use_words: bool,
    result: Option<Secret>,
    shown: Option<usize>,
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
    }

    fn entropy_bits(&self) -> f64 {
        if self.use_words {
            generator::passphrase_entropy_bits(self.words)
        } else {
            self.options.entropy_bits()
        }
    }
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
            cx.notify();
        }
    }

    fn generated_card(&self, main: &Main, cx: &mut Context<Self>) -> Option<Div> {
        let generated = &main.vault.data.generated;
        if generated.is_empty() {
            return None;
        }
        let rows = generated.iter().enumerate().map(|(index, item)| {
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
        Some(
            card(cx)
                .child(
                    row()
                        .w_full()
                        .child(
                            div()
                                .flex_1()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("Used in the browser"),
                        )
                        .child(
                            Button::new("clear-generated")
                                .ghost()
                                .label("Clear")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.commit(window, cx, |vault| {
                                        vault.data.generated.clear();
                                        Ok(())
                                    });
                                })),
                        ),
                )
                .child(hint(
                    "Passwords the browser extension filled in that you have not saved as a login yet. The last 20 are kept.",
                    cx,
                ))
                .children(rows),
        )
    }

    pub fn generator_page(&self, main: &Main, cx: &mut Context<Self>) -> impl IntoElement {
        let state = &main.generator;
        let kind = |id: &'static str, label: &'static str, words: bool| {
            choice(Button::new(id).label(label), state.use_words == words, cx).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.change_generator(cx, |state| state.use_words = words)
                }),
            )
        };
        let toggle = |id: &'static str,
                      label: &'static str,
                      value: bool,
                      field: fn(&mut PasswordOptions) -> &mut bool| {
            Switch::new(id)
                .label(label)
                .checked(value)
                .on_change(cx.listener(move |this, checked: &bool, _, cx| {
                    let checked = *checked;
                    this.change_generator(cx, |state| *field(&mut state.options) = checked)
                }))
        };
        let result = state
            .result
            .as_ref()
            .map_or("Select at least one character type.", Secret::expose)
            .to_owned();
        let options = if state.use_words {
            card(cx)
                .child(format!("{} words", state.words))
                .child(Slider::new(&state.words_slider).accessibility_label("Number of words"))
                .child(hint(
                    "Easy to type and remember, good as a master password.",
                    cx,
                ))
        } else {
            card(cx)
                .child(format!("{} characters", state.options.length))
                .child(Slider::new(&state.length_slider).accessibility_label("Length"))
                .child(toggle(
                    "lower",
                    "Lowercase letters (a–z)",
                    state.options.lower,
                    |o| &mut o.lower,
                ))
                .child(toggle(
                    "upper",
                    "Uppercase letters (A–Z)",
                    state.options.upper,
                    |o| &mut o.upper,
                ))
                .child(toggle(
                    "digits",
                    "Digits (0–9)",
                    state.options.digits,
                    |o| &mut o.digits,
                ))
                .child(toggle(
                    "symbols",
                    "Symbols (!#$%…)",
                    state.options.symbols,
                    |o| &mut o.symbols,
                ))
                .child(toggle(
                    "ambiguous",
                    "Leave out lookalikes (l, 1, O, 0)",
                    state.options.avoid_ambiguous,
                    |o| &mut o.avoid_ambiguous,
                ))
        };
        page("generator").child(
            v_flex()
                .w_full()
                .max_w(px(640.))
                .gap_4()
                .p_6()
                .child(heading("Generator"))
                .child(
                    row()
                        .child(kind("kind-password", "Password", false))
                        .child(kind("kind-words", "Passphrase", true)),
                )
                .child(
                    card(cx)
                        .child(
                            div()
                                .w_full()
                                .min_h(px(56.))
                                .text_lg()
                                .font_family("Consolas")
                                .child(result),
                        )
                        .child(hint(
                            format!("Strength: about {:.0} bits", state.entropy_bits()),
                            cx,
                        )),
                )
                .child(
                    row()
                        .child(
                            Button::new("copy-generated")
                                .primary()
                                .icon(IconName::Copy)
                                .label("Copy")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    if let Some(secret) =
                                        this.main().and_then(|main| main.generator.result.clone())
                                    {
                                        this.copy("Password", secret.expose(), window, cx);
                                    }
                                })),
                        )
                        .child(
                            Button::new("regenerate")
                                .outline()
                                .icon(IconName::RefreshCw)
                                .label("Generate again")
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.change_generator(cx, |_| {})),
                                ),
                        ),
                )
                .child(options)
                .child(hint(
                    "“Generate” when editing a password and the browser extension use the same settings.",
                    cx,
                ))
                .children(self.generated_card(main, cx)),
        )
    }
}
