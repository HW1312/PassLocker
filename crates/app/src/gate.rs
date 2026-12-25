use std::path::PathBuf;

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Disableable, Icon, Sizable, StyledExt, WindowExt,
        button::{Button, ButtonCustomVariant, ButtonVariants},
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputEvent, InputState},
        notification::Notification,
        scroll::ScrollableElement,
        v_flex,
    },
    prelude::*,
    *,
};
use vault_core::{Error, KdfParams, RecoveryKey, Secret, Vault, VaultStore, store::backup_stamp};

use crate::{
    app::{PassLocker, Screen, submit_button},
    assets::LOGO,
    dial::{Dial, Mood},
    key::{self, key},
    widgets::{card, error_line, heading, hint, labeled, password_input, read_secret, row},
};

pub struct Setup {
    password: Entity<InputState>,
    repeat: Entity<InputState>,
    busy: bool,
    error: Option<String>,
    _enter: Subscription,
}

pub struct Unlock {
    password: Entity<InputState>,
    recovery: Entity<InputState>,
    use_recovery: bool,
    busy: bool,
    error: Option<String>,
    damaged: bool,
    notice: Option<String>,
    dial: Dial,
    _enter: [Subscription; 2],
    _typing: [Subscription; 2],
}

pub struct NewPassword {
    vault: Vault,
    password: Entity<InputState>,
    repeat: Entity<InputState>,
    error: Option<String>,
}

pub struct ShowRecoveryKey {
    vault: Vault,
    text: Secret,
    confirmed: bool,
}

pub struct BackupPicker {
    reason: String,
    backups: Vec<PathBuf>,
}

impl Setup {
    pub fn new(window: &mut Window, cx: &mut Context<PassLocker>) -> Self {
        let password = password_input("At least 12 characters", window, cx);
        let repeat = password_input("Once more", window, cx);
        let enter = on_enter(&repeat, window, cx, PassLocker::create_vault);
        password.update(cx, |input, cx| input.focus(window, cx));
        Self {
            password,
            repeat,
            busy: false,
            error: None,
            _enter: enter,
        }
    }
}

impl Unlock {
    pub fn new(notice: Option<String>, window: &mut Window, cx: &mut Context<PassLocker>) -> Self {
        let password = password_input("Master password", window, cx);
        let recovery = password_input("Recovery key: ABCD-EFGH-…", window, cx);
        let enter = [
            on_enter(&password, window, cx, PassLocker::unlock),
            on_enter(&recovery, window, cx, PassLocker::unlock),
        ];
        let typing = [&password, &recovery].map(|input| on_typing(input, cx));
        password.update(cx, |input, cx| input.focus(window, cx));
        Self {
            password,
            recovery,
            use_recovery: false,
            busy: false,
            error: None,
            damaged: false,
            notice,
            dial: Dial::new(),
            _enter: enter,
            _typing: typing,
        }
    }
}

impl Unlock {
    fn input(&self) -> &Entity<InputState> {
        if self.use_recovery {
            &self.recovery
        } else {
            &self.password
        }
    }

    fn typed(&self, cx: &App) -> usize {
        read_secret(self.input(), cx).expose().chars().count()
    }
}

impl ShowRecoveryKey {
    pub fn new(vault: Vault, key: &RecoveryKey) -> Self {
        Self {
            vault,
            text: key.to_text(),
            confirmed: false,
        }
    }
}

impl BackupPicker {
    pub fn new(store: &VaultStore, reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
            backups: store.backups().unwrap_or_default(),
        }
    }
}

pub fn on_enter(
    input: &Entity<InputState>,
    window: &Window,
    cx: &mut Context<PassLocker>,
    action: fn(&mut PassLocker, &mut Window, &mut Context<PassLocker>),
) -> Subscription {
    cx.subscribe_in(
        input,
        window,
        move |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                action(this, window, cx);
            }
        },
    )
}

fn on_typing(input: &Entity<InputState>, cx: &mut Context<PassLocker>) -> Subscription {
    cx.subscribe(input, |this, _, event: &InputEvent, cx| {
        if let (Screen::Unlock(unlock), InputEvent::Change) = (&mut this.screen, event)
            && !unlock.busy
        {
            let typed = unlock.typed(cx);
            unlock.dial.show_length(typed);
            unlock.error = None;
            cx.notify();
        }
    })
}

pub fn format_stamp(path: &std::path::Path) -> String {
    backup_stamp(path)
        .and_then(|millis| i64::try_from(millis).ok())
        .and_then(|millis| jiff::Timestamp::from_millisecond(millis).ok())
        .map_or_else(
            || path.display().to_string(),
            |time| {
                time.to_zoned_datetime(jiff::tz::TimeZone::system())
                    .strftime("%Y-%m-%d %H:%M:%S")
                    .to_string()
            },
        )
}

fn matching(
    password: &Entity<InputState>,
    repeat: &Entity<InputState>,
    cx: &App,
) -> Result<Secret, String> {
    let password = read_secret(password, cx);
    if password.expose().chars().count() < vault_core::vault::MIN_PASSWORD_CHARS {
        return Err(Error::PasswordTooShort(vault_core::vault::MIN_PASSWORD_CHARS).to_string());
    }
    if password != read_secret(repeat, cx) {
        return Err("The two passwords do not match.".into());
    }
    Ok(password)
}

impl PassLocker {
    fn create_vault(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Screen::Setup(setup) = &mut self.screen else {
            return;
        };
        if setup.busy {
            return;
        }
        cx.notify();
        let password = match matching(&setup.password, &setup.repeat, cx) {
            Ok(password) => password,
            Err(message) => {
                setup.error = Some(message);
                return;
            }
        };
        setup.busy = true;
        setup.error = None;
        let work = cx.background_spawn(async move {
            let (mut vault, key) = Vault::create(password.expose(), KdfParams::RECOMMENDED)?;
            let file = vault.seal()?;
            vault_core::Result::Ok((vault, key, file))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            this.update(cx, |this, cx| {
                let Some(store) = &mut this.store else { return };
                let result: vault_core::Result<_> = result.and_then(|(vault, key, file)| {
                    store.save_new(&file)?;
                    Ok((vault, key))
                });
                match result {
                    Ok((vault, key)) => {
                        this.screen = Screen::ShowRecoveryKey(ShowRecoveryKey::new(vault, &key));
                    }
                    Err(error) => {
                        if let Screen::Setup(setup) = &mut this.screen {
                            setup.busy = false;
                            setup.error = Some(error.to_string());
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(store), Screen::Unlock(unlock)) = (&mut self.store, &mut self.screen) else {
            return;
        };
        if unlock.busy {
            return;
        }
        cx.notify();
        let use_recovery = unlock.use_recovery;
        let credential = read_secret(unlock.input(), cx);
        let file = match store.read() {
            Ok(file) => file,
            Err(error) => {
                unlock.error = Some(error.to_string());
                return;
            }
        };
        unlock.busy = true;
        unlock.error = None;
        unlock.dial.spin();
        let work = cx.background_spawn(async move {
            if use_recovery {
                RecoveryKey::from_text(credential.expose())
                    .and_then(|key| Vault::unlock_with_recovery(&file, &key))
            } else {
                Vault::unlock(&file, credential.expose())
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(vault) if use_recovery => {
                        let password = password_input("At least 12 characters", window, cx);
                        password.update(cx, |input, cx| input.focus(window, cx));
                        this.screen = Screen::NewPassword(NewPassword {
                            vault,
                            password,
                            repeat: password_input("Once more", window, cx),
                            error: None,
                        });
                        this.sync_capture(window, cx);
                    }
                    Ok(vault) => this.open_main(vault, window, cx),
                    Err(error) => {
                        if let Screen::Unlock(unlock) = &mut this.screen {
                            unlock.busy = false;
                            unlock.damaged = matches!(error, Error::Damaged | Error::NotAVault);
                            unlock.error = Some(error.to_string());
                            unlock.dial.refuse(unlock.typed(cx));
                            unlock
                                .input()
                                .update(cx, |input, cx| input.focus(window, cx));
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn set_new_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(store), Screen::NewPassword(form)) = (&mut self.store, &mut self.screen) else {
            return;
        };
        cx.notify();
        let saved = matching(&form.password, &form.repeat, cx).and_then(|password| {
            form.vault
                .commit(store, |vault| {
                    vault.change_password(password.expose(), KdfParams::RECOMMENDED)
                })
                .map_err(|error| error.to_string())
        });
        match saved {
            Err(message) => form.error = Some(message),
            Ok(()) => {
                let screen = std::mem::replace(&mut self.screen, Screen::Fatal(String::new()));
                if let Screen::NewPassword(form) = screen {
                    self.open_main(form.vault, window, cx);
                }
            }
        }
    }

    fn save_recovery_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Screen::ShowRecoveryKey(shown) = &self.screen else {
            return;
        };
        let text = Secret::new(format!(
            "PassLocker – recovery key\r\n\r\n{}\r\n\r\nOpens the vault without the master password. Print this file, then delete it.\r\n",
            shown.text.expose()
        ));
        let documents = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .unwrap_or_default();
        let chosen = cx.prompt_for_new_path(&documents, Some("PassLocker-recovery-key.txt"));
        cx.spawn_in(window, async move |_, cx| {
            let Ok(Ok(Some(path))) = chosen.await else {
                return;
            };
            let written = std::fs::write(&path, text.expose());
            cx.update(|window, cx| {
                let note = match written {
                    Ok(()) => Notification::warning(
                        "The file is not encrypted. Please delete it after printing.",
                    )
                    .title("Key saved"),
                    Err(error) => Notification::error(error.to_string()),
                };
                window.push_notification(note, cx);
            })
            .ok();
        })
        .detach();
    }

    fn finish_recovery_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let screen = std::mem::replace(&mut self.screen, Screen::Fatal(String::new()));
        if let Screen::ShowRecoveryKey(shown) = screen {
            self.open_main(shown.vault, window, cx);
        }
    }

    fn restore_locked(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = &mut self.store else { return };
        let restored = std::fs::read(&path)
            .map_err(Error::from)
            .and_then(|bytes| store.restore(&bytes));
        match restored {
            Ok(()) => {
                self.notice = Some(format!("Backup from {} restored.", format_stamp(&path)));
                self.show_gate(window, cx);
            }
            Err(error) => {
                window.push_notification(Notification::error(error.to_string()), cx);
            }
        }
    }

    fn key_field(&self, unlock: &Unlock, window: &Window, cx: &mut Context<Self>) -> Div {
        let (id, label) = if unlock.use_recovery {
            ("recovery", "Recovery key")
        } else {
            ("password", "Master password")
        };
        let theme = cx.theme();
        let typed = unlock.typed(cx);
        let still = cx.reduce_motion();
        let teeth = if still {
            typed as f32
        } else {
            unlock.dial.shown_length(typed)
        };
        let focused = unlock.input().focus_handle(cx).is_focused(window);
        let ready = teeth.min(1.);
        let accent = if unlock.error.is_some() {
            theme.danger
        } else {
            theme.link
        };
        let look = key::Look {
            teeth,
            trying: unlock.dial.trying().filter(|_| !still),
            outline: if focused || unlock.error.is_some() {
                accent
            } else {
                theme.border
            },
            fill: theme.group_box,
            tooth: accent,
        };
        let blue = |color: Hsla| theme.border.blend(color.opacity(ready));
        let disc = blue(theme.primary);
        let button = ButtonCustomVariant::new(cx)
            .hover(blue(theme.primary_hover))
            .active(blue(theme.primary_active))
            .foreground(
                theme
                    .muted_foreground
                    .blend(theme.primary_foreground.opacity(ready)),
            );
        div()
            .relative()
            .left(if still { px(0.) } else { unlock.dial.shake() })
            .w(key::WIDTH)
            .h(key::HEIGHT)
            .child(key(look))
            .child(
                h_flex()
                    .absolute()
                    .left_1()
                    .top(key::SHAFT_TOP)
                    .h(key::SHAFT)
                    .w(key::WIDTH - key::HEAD)
                    .child(
                        Input::new(unlock.input())
                            .id(id)
                            .aria_label(label)
                            .large()
                            .appearance(false)
                            .mask_toggle(),
                    ),
            )
            .child(
                h_flex()
                    .absolute()
                    .right_0()
                    .top_0()
                    .size(key::HEAD)
                    .justify_center()
                    .child(
                        div().rounded_full().bg(disc).child(
                            Button::new("unlock")
                                .custom(button)
                                .large()
                                .rounded(px(23.))
                                .size(px(46.))
                                .icon(IconName::ArrowRight)
                                .accessibility_label("Unlock")
                                .loading(unlock.busy)
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.unlock(window, cx)),
                                ),
                        ),
                    ),
            )
    }

    fn unlock_form(&self, unlock: &Unlock, window: &Window, cx: &mut Context<Self>) -> Div {
        let status = match &unlock.error {
            Some(error) => div().text_color(cx.theme().danger).child(error.clone()),
            None => div()
                .text_color(cx.theme().muted_foreground)
                .child(if unlock.busy {
                    "Unlocking …"
                } else {
                    "Your vault is locked"
                }),
        };
        v_flex()
            .w(key::WIDTH)
            .items_center()
            .child(unlock.dial.element(
                if unlock.error.is_some() {
                    Mood::Refused
                } else {
                    Mood::Normal
                },
                window,
                cx,
            ))
            .child(heading("PassLocker").mt_6())
            .child(status.mt_1().text_sm().text_center())
            .children(
                unlock
                    .notice
                    .clone()
                    .map(|notice| card(cx).mt_5().p_3().text_sm().child(notice)),
            )
            .child(self.key_field(unlock, window, cx).mt_4())
            .child(
                Button::new("toggle-recovery")
                    .ghost()
                    .small()
                    .mt_3()
                    .text_color(cx.theme().muted_foreground)
                    .label(if unlock.use_recovery {
                        "Use master password"
                    } else {
                        "Forgot master password?"
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        if let Screen::Unlock(unlock) = &mut this.screen
                            && !unlock.busy
                        {
                            unlock.use_recovery = !unlock.use_recovery;
                            unlock.error = None;
                            unlock.dial.show_length(unlock.typed(cx));
                            unlock
                                .input()
                                .update(cx, |input, cx| input.focus(window, cx));
                            cx.notify();
                        }
                    })),
            )
            .when(unlock.damaged, |form| {
                form.child(
                    Button::new("show-backups")
                        .outline()
                        .mt_3()
                        .label("Choose a backup")
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(store) = &this.store {
                                this.screen = Screen::BackupPicker(BackupPicker::new(
                                    store,
                                    "The vault file cannot be read.",
                                ));
                                this.sync_capture(window, cx);
                                cx.notify();
                            }
                        })),
                )
            })
    }

    pub fn gate(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let form = v_flex().w(key::WIDTH).gap_4();
        let form = match &self.screen {
            Screen::Fatal(message) => form
                .child(heading("PassLocker cannot start"))
                .child(message.clone()),
            Screen::Setup(setup) => form
                .child(brand())
                .child(heading("Create vault"))
                .child(hint(
                    "This password protects all the others. Use several random words and do not use it anywhere else.",
                    cx,
                ))
                .child(labeled(
                    "Master password",
                    Input::new(&setup.password)
                        .id("setup-password")
                        .mask_toggle(),
                    cx,
                ))
                .child(labeled(
                    "Repeat",
                    Input::new(&setup.repeat).id("setup-repeat").mask_toggle(),
                    cx,
                ))
                .children(error_line(&setup.error, cx))
                .child(
                    submit_button("create", "Create vault", setup.busy)
                        .on_click(cx.listener(|this, _, window, cx| this.create_vault(window, cx))),
                ),
            Screen::Unlock(unlock) => self.unlock_form(unlock, window, cx),
            Screen::NewPassword(new) => form
                .child(heading("New master password"))
                .child(hint(
                    "The vault is open. Now set a new master password.",
                    cx,
                ))
                .child(labeled(
                    "New master password",
                    Input::new(&new.password).id("new-password").mask_toggle(),
                    cx,
                ))
                .child(labeled(
                    "Repeat",
                    Input::new(&new.repeat).id("new-repeat").mask_toggle(),
                    cx,
                ))
                .children(error_line(&new.error, cx))
                .child(
                    submit_button("set-password", "Save and open", false).on_click(
                        cx.listener(|this, _, window, cx| this.set_new_password(window, cx)),
                    ),
                ),
            Screen::ShowRecoveryKey(shown) => {
                let text = shown.text.expose();
                let half = text
                    .char_indices()
                    .nth(35)
                    .map_or(text.len(), |(index, _)| index);
                form.child(heading("Recovery key"))
                    .child(
                        "Write it down or print it and keep it away from your PC. Without this key and without the master password your data is gone for good.",
                    )
                    .child(
                        card(cx)
                            .items_center()
                            .gap_1()
                            .text_lg()
                            .font_family("Consolas")
                            .child(text[..half].trim_end_matches('-').to_owned())
                            .child(text[half..].to_owned()),
                    )
                    .child(
                        row()
                            .child(
                                Button::new("copy-key")
                                    .outline()
                                    .icon(IconName::Copy)
                                    .label("Copy")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if let Screen::ShowRecoveryKey(shown) = &this.screen {
                                            let text = shown.text.clone();
                                            this.copy("Key", text.expose(), window, cx);
                                        }
                                    })),
                            )
                            .child(
                                Button::new("save-key")
                                    .outline()
                                    .icon(IconName::FileText)
                                    .label("Save as file to print …")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.save_recovery_key(window, cx)
                                    })),
                            ),
                    )
                    .child(
                        Checkbox::new("key-stored")
                            .label("I have stored the key safely")
                            .checked(shown.confirmed)
                            .on_change(cx.listener(|this, checked: &bool, _, cx| {
                                if let Screen::ShowRecoveryKey(shown) = &mut this.screen {
                                    shown.confirmed = *checked;
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        submit_button("key-done", "Continue", false)
                            .disabled(!shown.confirmed)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.finish_recovery_key(window, cx)
                            })),
                    )
            }
            Screen::BackupPicker(picker) => form
                .child(heading("Restore a backup"))
                .child(picker.reason.clone())
                .child(hint(
                    "Pick the newest one that opens. The current file is kept as a backup as well.",
                    cx,
                ))
                .children(picker.backups.iter().enumerate().map(|(index, path)| {
                    let chosen = path.clone();
                    Button::new(("backup", index))
                        .outline()
                        .w_full()
                        .label(format_stamp(path))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.restore_locked(chosen.clone(), window, cx)
                        }))
                }))
                .when(picker.backups.is_empty(), |form| {
                    form.child("There are no backups.")
                }),
            Screen::Main(_) => form,
        };
        div()
            .id("gate")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .w_full()
                    .min_h_full()
                    .items_center()
                    .justify_center()
                    .py_4()
                    .child(form),
            )
    }
}

fn brand() -> Div {
    row()
        .gap_3()
        .child(
            h_flex()
                .size_12()
                .items_center()
                .justify_center()
                .rounded_xl()
                .bg(rgb(0x1A2238))
                .child(Icon::empty().path(LOGO).size_6().text_color(rgb(0x7DAEFF))),
        )
        .child(div().text_2xl().font_semibold().child("PassLocker"))
}
