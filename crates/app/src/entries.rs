use std::{cmp::Reverse, rc::Rc, sync::Arc};

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Disableable, Icon, Sizable, StyledExt, WindowExt,
        button::{Button, ButtonVariant, ButtonVariants},
        h_flex,
        input::{Input, InputState, Textarea, TextareaState},
        menu::{ContextMenuExt, DropdownMenu, PopupMenuItem},
        notification::Notification,
        progress::ProgressCircle,
        scroll::ScrollableElement,
        v_flex, v_virtual_list,
    },
    prelude::*,
    *,
};
use vault_core::{
    Attachment, Entry, EntryId, EntryKind, FieldKind, Secret, Source,
    import::site,
    otp::{self, OtpAccount, OtpConfig},
    unix_now,
};

use crate::{
    app::{Main, PassLocker, Screen, Section},
    browsers, drag,
    entry_menu::entry_menu,
    files::size_label,
    groups::{GridRow, Place, title_row},
    list_page::{Listed, spaced_code},
    navigation::{self, Design, Sort, group_icon},
    panels::{rows, search_field},
    removal::{ClosingRow, RemovalNow},
    scan,
    secrets::{FieldEditor, edit_fields, kind_tile, line_count, read_fields},
    selection,
    widgets::{
        card, choice, empty_state, hint, labeled, letter_tile, page_title, read_secret, row,
        text_input,
    },
};

pub const PAGE_PADDING: Pixels = px(24.);
pub const PAGE_TOP: Pixels = px(14.);
pub const CARD_GAP: Pixels = px(12.);
pub const CARD_HEIGHT: Pixels = px(130.);
pub const HIDDEN: &str = "••••••••••••";
const OLD_PASSWORDS: usize = 1000;
const SECONDS_PER_DAY: u64 = 24 * 60 * 60;

pub fn columns(window: &Window, narrowest: Pixels) -> (usize, Pixels) {
    let available = window.viewport_size().width - navigation::width() - PAGE_PADDING * 2.;
    let count = ((available + CARD_GAP) / (narrowest + CARD_GAP))
        .floor()
        .clamp(1., 5.);
    let width = (available - CARD_GAP * (count - 1.)) / count;
    (count as usize, width.floor())
}

pub fn username(entry: &Entry) -> Option<Secret> {
    Some(Secret::new(entry.username.as_str()))
}

pub fn password(entry: &Entry) -> Option<Secret> {
    Some(entry.password.clone())
}

fn old_password(index: usize) -> impl Fn(&Entry) -> Option<Secret> {
    move |entry| {
        entry
            .old_passwords
            .get(index)
            .map(|old| old.password.clone())
    }
}

pub fn day(seconds: u64) -> String {
    i64::try_from(seconds)
        .ok()
        .and_then(|seconds| jiff::Timestamp::from_second(seconds).ok())
        .map(|time| time.to_zoned_datetime(jiff::tz::TimeZone::system()))
        .map(|time| time.strftime("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

fn field_value(index: usize) -> impl Fn(&Entry) -> Option<Secret> {
    move |entry| entry.fields.get(index).map(|field| field.value.clone())
}

type Read = Box<dyn Fn(&Entry) -> Option<Secret>>;

pub fn in_sentence(label: &str) -> String {
    let mut letters = label.chars();
    match (letters.next(), letters.next()) {
        (Some(first), Some(second)) if !second.is_uppercase() => {
            first.to_lowercase().chain(label.chars().skip(1)).collect()
        }
        _ => label.to_owned(),
    }
}

pub fn is_password(entry: &Entry) -> bool {
    !entry.is_secret() && !entry.is_code_only()
}

fn section_of(entry: &Entry) -> Section {
    if entry.is_secret() {
        Section::Secrets
    } else if entry.is_code_only() {
        Section::Authenticator
    } else {
        Section::Passwords
    }
}

pub struct Editor {
    original: Entry,
    is_new: bool,
    kind: EntryKind,
    for_code: bool,
    title: Entity<InputState>,
    pub group: Entity<InputState>,
    pub environment: Entity<InputState>,
    url: Entity<InputState>,
    more_urls: Vec<Entity<InputState>>,
    username: Entity<InputState>,
    password: Entity<InputState>,
    otp_text: Entity<InputState>,
    notes: Entity<TextareaState>,
    otp: Option<OtpConfig>,
    otp_name: Option<String>,
    otp_choices: Vec<OtpAccount>,
    otp_filled: Vec<(Entity<InputState>, String)>,
    pub fields: Vec<FieldEditor>,
    pub files: Vec<Attachment>,
    sources: Vec<Source>,
}

impl Editor {
    fn new(
        entry: Entry,
        is_new: bool,
        for_code: bool,
        window: &mut Window,
        cx: &mut Context<PassLocker>,
    ) -> Self {
        let masked =
            |placeholder: &'static str, value: &Secret, window: &mut Window, cx: &mut App| {
                let value = SharedString::from(value.expose().to_owned());
                cx.new(|cx| {
                    InputState::new(window, cx)
                        .masked(true)
                        .placeholder(placeholder)
                        .default_value(value)
                })
            };
        let example = if entry.is_secret() {
            "A name you will recognize"
        } else {
            "e.g. GitHub"
        };
        let title = text_input(example, &entry.title, window, cx);
        title.update(cx, |input, cx| input.focus(window, cx));
        let notes = SharedString::from(entry.notes.expose().to_owned());
        Self {
            title,
            group: text_input("e.g. Family or Project 1", &entry.group, window, cx),
            environment: text_input("e.g. Production", &entry.environment, window, cx),
            url: text_input("https://…", &entry.url, window, cx),
            more_urls: entry
                .more_urls
                .iter()
                .map(|url| text_input("https://…", url, window, cx))
                .collect(),
            username: text_input("name@example.com", &entry.username, window, cx),
            password: masked("", &entry.password, window, cx),
            otp_text: masked("Secret or otpauth:// link", &Secret::default(), window, cx),
            notes: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(3, 10)
                    .default_value(notes)
            }),
            otp: entry.otp.clone(),
            otp_name: None,
            otp_choices: Vec::new(),
            otp_filled: Vec::new(),
            fields: edit_fields(entry.kind, entry.fields.clone(), window, cx),
            files: entry.files.clone(),
            sources: entry.sources.clone(),
            kind: entry.kind,
            original: entry,
            is_new,
            for_code,
        }
    }

    fn name(&self) -> &'static str {
        if !self.is_new {
            "Edit"
        } else if self.kind != EntryKind::Login {
            "New secret"
        } else if self.for_code {
            "Add code"
        } else {
            "New password"
        }
    }

    pub fn id(&self) -> EntryId {
        self.original.id
    }

    pub fn kind(&self) -> EntryKind {
        self.kind
    }

    pub fn set_kind(&mut self, kind: EntryKind) {
        self.kind = kind;
        if self.is_new {
            self.original.kind = kind;
        }
    }

    fn collect_without_otp_text(&self, cx: &App) -> Entry {
        let text = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        let mut entry = self.original.clone();
        entry.title = text(&self.title);
        let mut websites = std::iter::once(&self.url)
            .chain(&self.more_urls)
            .map(text)
            .filter(|url| !url.is_empty());
        entry.url = websites.next().unwrap_or_default();
        entry.more_urls = websites.collect();
        entry.group = text(&self.group);
        entry.environment = text(&self.environment);
        entry.username = text(&self.username);
        entry.password = read_secret(&self.password, cx);
        entry.notes = Secret::new(self.notes.read(cx).value().as_ref());
        entry.otp = self.otp.clone();
        entry.kind = self.kind;
        entry.fields = read_fields(&self.fields, cx);
        entry.files.clone_from(&self.files);
        entry.sources.clone_from(&self.sources);
        entry
    }

    fn is_dirty(&self, cx: &App) -> bool {
        self.collect_without_otp_text(cx) != self.original
            || !read_secret(&self.otp_text, cx).is_empty()
    }

    fn collect(&self, cx: &App) -> Result<Entry, String> {
        if !self.otp_choices.is_empty() {
            return Err("Choose one of the codes first, or cancel the choice.".into());
        }
        let mut entry = self.collect_without_otp_text(cx);
        let otp_text = read_secret(&self.otp_text, cx);
        if entry.otp.is_none() && !otp_text.expose().trim().is_empty() {
            let account = single_otp(otp::parse(otp_text.expose()))?;
            entry.otp = Some(account.config);
            if entry.title.is_empty() && entry.url.is_empty() {
                entry.title = account.issuer;
            }
            if entry.username.is_empty() {
                entry.username = account.account;
            }
        }
        if self.for_code && entry.otp.is_none() {
            return Err("Enter a secret or read a QR code.".into());
        }
        if entry.is_secret() && entry.fields.is_empty() && entry.files.is_empty() {
            return Err("Fill in at least one of the fields.".into());
        }
        if entry.title.is_empty() {
            entry.title = site(&entry.url);
        }
        if entry.title.is_empty() {
            return Err(if self.for_code {
                "Enter a name."
            } else {
                "Enter a name or a website."
            }
            .into());
        }
        Ok(entry)
    }

    fn set_code(&mut self, account: OtpAccount, window: &mut Window, cx: &mut App) {
        self.otp_name = Some(account.name());
        self.otp = Some(account.config);
        self.otp_choices.clear();
        for (input, value) in [
            (&self.title, account.issuer),
            (&self.username, account.account),
        ] {
            if value.is_empty() || !input.read(cx).value().is_empty() {
                continue;
            }
            self.otp_filled.push((input.clone(), value.clone()));
            input.update(cx, |input, cx| input.set_value(value, window, cx));
        }
    }

    fn remove_code(&mut self, window: &mut Window, cx: &mut App) {
        self.otp = None;
        self.otp_name = None;
        for (input, value) in self.otp_filled.drain(..) {
            if input.read(cx).value().as_ref() == value {
                input.update(cx, |input, cx| input.set_value("", window, cx));
            }
        }
    }

    pub fn rescue(mut self, cx: &App) -> Option<Entry> {
        if !self.is_dirty(cx) {
            return None;
        }
        self.otp_choices.clear();
        let mut entry = self
            .collect(cx)
            .unwrap_or_else(|_| self.collect_without_otp_text(cx));
        if entry.title.is_empty() {
            entry.title = "Untitled".into();
        }
        Some(entry)
    }
}

fn single_otp(import: vault_core::Result<otp::OtpImport>) -> Result<OtpAccount, String> {
    let import = import.map_err(|error| error.to_string())?;
    match import.accounts.as_slice() {
        [account] => Ok(account.clone()),
        [] => Err("This does not contain a supported OTP account.".into()),
        _ => Err("This contains several accounts. Use the “Import” page for that.".into()),
    }
}

fn different_accounts(found: Vec<otp::OtpImport>) -> Vec<OtpAccount> {
    let mut accounts = Vec::new();
    for account in found.into_iter().flat_map(|import| import.accounts) {
        if !accounts.contains(&account) {
            accounts.push(account);
        }
    }
    accounts
}

pub enum Picture {
    Icon(Arc<RenderImage>),
    Kind(EntryKind),
    Letter,
}

impl Picture {
    pub fn of(main: &Main, entry: &Entry) -> Self {
        match main.icons.get(&site(&entry.url)) {
            Some(icon) => Self::Icon(icon.clone()),
            None if entry.is_secret() => Self::Kind(entry.kind),
            None => Self::Letter,
        }
    }

    pub fn tile(&self, title: &str, cx: &App) -> AnyElement {
        match self {
            Self::Icon(icon) => h_flex()
                .size_8()
                .flex_none()
                .items_center()
                .justify_center()
                .rounded_md()
                .bg(gpui_kit::white())
                .border_1()
                .border_color(cx.theme().border)
                .child(img(icon.clone()).size_5())
                .into_any_element(),
            Self::Kind(kind) => kind_tile(*kind, cx).into_any_element(),
            Self::Letter => letter_tile(title, cx).into_any_element(),
        }
    }
}

impl Main {
    pub fn visible(&self, cx: &App) -> Vec<&Entry> {
        let query = self.search.read(cx).value();
        let mut entries = self
            .vault
            .data
            .search(&query, self.section == Section::Trash);
        if let Some(source) = &self.source {
            entries.retain(|entry| entry.is_from(source));
            self.sort(&mut entries);
        } else if self.section == Section::Passwords {
            entries.retain(|entry| is_password(entry));
            self.sort(&mut entries);
        } else if self.section == Section::Secrets {
            entries.retain(|entry| {
                entry.is_secret() && self.group.as_ref().is_none_or(|name| entry.group == *name)
            });
            self.sort(&mut entries);
            entries.sort_by_cached_key(|entry| Place::of(entry).sort_key());
        } else if self.section == Section::Authenticator {
            entries.retain(|entry| entry.otp.is_some());
        } else if self.section == Section::Trash {
            entries.sort_by_key(|entry| Reverse(entry.deleted_at));
        }
        entries
    }

    fn sort(&self, entries: &mut [&Entry]) {
        match self.sort {
            Sort::Name => {}
            Sort::Changed => {
                entries.sort_by_key(|entry| (!entry.favorite, Reverse(entry.updated_at)));
            }
            Sort::Added => {
                entries.sort_by_key(|entry| (!entry.favorite, Reverse(entry.created_at)));
            }
        }
    }

    fn hits(&self, section: Section, cx: &App) -> usize {
        let query = self.search.read(cx).value();
        let wanted = match section {
            Section::Secrets => Entry::is_secret,
            _ => is_password,
        };
        let found = self.vault.data.search(&query, false);
        found.into_iter().filter(|entry| wanted(entry)).count()
    }

    pub fn shows_otp(&self) -> bool {
        match (&self.editor, self.selected, self.section) {
            (None, None, Section::Authenticator) => true,
            (None, Some(id), _) => self
                .vault
                .data
                .get(id)
                .is_some_and(|entry| entry.otp.is_some()),
            _ => false,
        }
    }
}

impl PassLocker {
    pub fn new_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let group = self.main().and_then(|main| main.group.clone());
        let place = Place {
            group: group.unwrap_or_default(),
            environment: String::new(),
        };
        self.new_secret(place, window, cx);
    }

    pub fn new_secret(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_editor(window, cx, move |this, window, cx| {
            let Ok(mut entry) = Entry::new("", unix_now()) else {
                return;
            };
            let Some(main) = this.main() else { return };
            let for_code = main.section == Section::Authenticator;
            let for_secret = main.section == Section::Secrets;
            if for_secret {
                entry.kind = EntryKind::ApiKey;
                entry.group.clone_from(&place.group);
                entry.environment.clone_from(&place.environment);
            }
            entry.sources.extend(main.source.clone());
            let editor = Editor::new(entry, true, for_code, window, cx);
            if let Some(main) = this.main() {
                if !for_code && !for_secret {
                    main.section = Section::Passwords;
                }
                main.selected = None;
                main.editor = Some(editor);
                cx.notify();
            }
        });
    }

    pub fn save_password(&mut self, password: Secret, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_editor(window, cx, move |this, window, cx| {
            let Ok(mut entry) = Entry::new("", unix_now()) else {
                return;
            };
            entry.password = password.clone();
            let editor = Editor::new(entry, true, false, window, cx);
            if let Some(main) = this.main() {
                main.section = Section::Passwords;
                main.source = None;
                main.selected = None;
                main.editor = Some(editor);
                cx.notify();
            }
        });
    }

    pub fn save_generated(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_editor(window, cx, move |this, window, cx| {
            let Some(main) = this.main() else { return };
            let Some(generated) = main.vault.data.generated.get(index).cloned() else {
                return;
            };
            let Ok(mut entry) = Entry::new(generated.website.clone(), unix_now()) else {
                return;
            };
            entry.url = format!("https://{}", generated.website);
            entry.password = generated.password;
            let editor = Editor::new(entry, true, false, window, cx);
            if let Some(main) = this.main() {
                main.section = Section::Passwords;
                main.selected = None;
                main.editor = Some(editor);
                cx.notify();
            }
        });
    }

    pub fn open_first_hit(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let Some(main) = self.main() else { return };
        if main.search.read(cx).value().is_empty() {
            return;
        }
        if let Some(first) = main.visible(cx).first().map(|entry| entry.id) {
            self.open_entry(first, cx);
        }
    }

    pub fn open_entry(&mut self, id: EntryId, cx: &mut Context<Self>) {
        if let Some(main) = self.main() {
            main.selected = Some(id);
            main.revealed = None;
            main.shows_old_passwords = false;
            cx.notify();
        }
    }

    pub fn close_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(main) = self.main()
            && main.editor.is_none()
            && (main.selected.is_none() || main.shows_beside)
            && !main.settings.is_open()
            && main.selection.take().is_some()
        {
            cx.notify();
            return;
        }
        self.leave_editor(window, cx, |this, window, cx| {
            this.close_settings_dialog(window, cx);
            if let Some(main) = this.main() {
                main.selected = None;
                main.revealed = None;
            }
            window.focus(&this.focus, cx);
            cx.notify();
        });
    }

    pub fn edit_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self
            .main()
            .and_then(|main| main.vault.data.get(main.selected?).cloned())
        else {
            return;
        };
        let editor = Editor::new(entry, false, false, window, cx);
        if let Some(main) = self.main() {
            main.editor = Some(editor);
            cx.notify();
        }
    }

    pub fn leave_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let Some(main) = self.main() else { return };
        if !main
            .editor
            .as_ref()
            .is_some_and(|editor| editor.is_dirty(cx))
        {
            main.editor = None;
            then(self, window, cx);
            return;
        }
        let this = cx.weak_entity();
        let then = std::rc::Rc::new(then);
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (this, then) = (this.clone(), then.clone());
            alert
                .confirm()
                .title("Discard changes?")
                .description("Your changes have not been saved yet.")
                .ok_text("Discard")
                .ok_variant(ButtonVariant::Danger)
                .cancel_text("Keep editing")
                .on_ok(move |_, window, cx| {
                    this.update(cx, |this, cx| {
                        if let Some(main) = this.main() {
                            main.editor = None;
                        }
                        then(this, window, cx);
                        cx.notify();
                    })
                    .ok();
                    true
                })
        });
    }

    fn save_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.main().and_then(|main| main.editor.as_ref()) else {
            return;
        };
        let entry = match editor.collect(cx) {
            Ok(entry) => entry,
            Err(message) => {
                window.push_notification(Notification::error(message), cx);
                return;
            }
        };
        let (id, section) = (entry.id, section_of(&entry));
        let sources = entry.sources.clone();
        let saved = self.commit(window, cx, |vault| {
            vault.data.upsert(entry, unix_now());
            Ok(())
        });
        if saved.is_some() {
            window.clear_notifications(cx);
            window.focus(&self.focus, cx);
        }
        if saved.is_some()
            && let Some(main) = self.main()
        {
            let is_new = main.editor.take().is_some_and(|editor| editor.is_new);
            main.selected = (!is_new || main.shows_beside).then_some(id);
            main.revealed = None;
            if main.group.is_some() {
                main.group = main
                    .vault
                    .data
                    .get(id)
                    .map(|entry| entry.group.clone())
                    .filter(|group| !group.is_empty());
            }
            if main
                .source
                .as_ref()
                .is_some_and(|shown| !sources.iter().any(|source| source.is_same_profile(shown)))
            {
                main.source = None;
            }
            if main.source.is_none() && main.section != Section::Authenticator {
                main.section = section;
            }
            if is_new && main.shows_beside {
                self.scroll_to_selected(cx);
            }
        }
    }

    fn pick_editor_qr(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open QR code".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let read = cx
                .background_spawn(async move {
                    let bytes = std::fs::read(paths.first().ok_or("No file selected.")?)
                        .map_err(|error| error.to_string())?;
                    otp::parse_qr_image(&bytes).map_err(|error| error.to_string())
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.add_scanned_code(read, window, cx)
            })
            .ok();
        })
        .detach();
    }

    fn add_scanned_code(
        &mut self,
        found: scan::Found,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.main().and_then(|main| main.editor.as_mut()) else {
            return;
        };
        let mut problem = None;
        match found.map(different_accounts) {
            Ok(mut accounts) if accounts.len() == 1 => {
                editor.set_code(accounts.remove(0), window, cx);
            }
            Ok(accounts) if accounts.is_empty() => {
                problem = Some("This does not contain a supported OTP account.".to_owned());
            }
            Ok(accounts) => editor.otp_choices = accounts,
            Err(message) => problem = Some(message),
        }
        if let Some(problem) = problem {
            window.push_notification(Notification::error(problem), cx);
        }
        cx.notify();
    }

    fn code_choices(editor: &Editor, cx: &mut Context<Self>) -> Div {
        let choices = editor
            .otp_choices
            .iter()
            .enumerate()
            .map(|(index, account)| {
                Button::new(("otp-choice", index))
                    .outline()
                    .max_w_full()
                    .label(account.name())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(editor) = this.main().and_then(|main| main.editor.as_mut())
                            && let Some(account) = editor.otp_choices.get(index).cloned()
                        {
                            editor.set_code(account, window, cx);
                            cx.notify();
                        }
                    }))
            });
        v_flex()
            .w_full()
            .gap_2()
            .child(hint("One-time code (OTP)", cx))
            .child("Several codes were found. Which one belongs here?")
            .child(v_flex().w_full().gap_2().items_start().children(choices))
            .child(
                row().child(
                    Button::new("cancel-otp-choice")
                        .ghost()
                        .small()
                        .label("Cancel the choice")
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(editor) = this.main().and_then(|main| main.editor.as_mut())
                            {
                                editor.otp_choices.clear();
                                cx.notify();
                            }
                        })),
                ),
            )
    }

    pub fn toggle_favorite(&mut self, id: EntryId, window: &mut Window, cx: &mut Context<Self>) {
        let is_favorite = |main: &mut Main| Some(main.vault.data.get(id)?.favorite);
        if let Some(favorite) = self.main().and_then(is_favorite) {
            self.commit(window, cx, |vault| vault.data.set_favorite(id, !favorite));
        }
    }

    pub fn trash_entry(&mut self, id: EntryId, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .commit(window, cx, |vault| vault.data.move_to_trash(id, unix_now()))
            .is_some()
        {
            if let Some(main) = self.main() {
                main.selected = None;
                if main.visible(cx).is_empty() {
                    main.source = None;
                }
            }
            let this = cx.weak_entity();
            let undo =
                move |_: &mut Notification, _: &mut Window, cx: &mut Context<Notification>| {
                    let this = this.clone();
                    Button::new("undo-trash")
                        .small()
                        .label("Undo")
                        .on_click(cx.listener(move |note, _, window, cx| {
                            this.update(cx, |this, cx| {
                                this.commit(window, cx, |vault| vault.data.restore_from_trash(id));
                            })
                            .ok();
                            note.dismiss(window, cx);
                        }))
                };
            window.push_notification(
                Notification::info("Moved to trash.")
                    .action(undo)
                    .autohide(true),
                cx,
            );
        }
    }

    pub fn restore(&mut self, id: EntryId, window: &mut Window, cx: &mut Context<Self>) {
        let restored = self.commit(window, cx, |vault| vault.data.restore_from_trash(id));
        if restored.is_some() {
            window.push_notification(Notification::success("Restored."), cx);
        }
    }

    fn restore_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.main().and_then(|main| main.selected) else {
            return;
        };
        if self
            .commit(window, cx, |vault| vault.data.restore_from_trash(id))
            .is_some()
            && let Some(main) = self.main()
        {
            main.section = main
                .vault
                .data
                .get(id)
                .map_or(Section::Passwords, section_of);
        }
    }

    pub fn purge_entry(&mut self, id: EntryId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(title) = self
            .main()
            .and_then(|main| Some(main.vault.data.get(id)?.title.clone()))
        else {
            return;
        };
        let this = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let this = this.clone();
            alert
                .confirm()
                .title("Delete permanently?")
                .description(format!(
                    "After that, “{title}” can only be recovered from a backup."
                ))
                .ok_text("Delete permanently")
                .ok_variant(ButtonVariant::Danger)
                .cancel_text("Cancel")
                .on_ok(move |_, window, cx| {
                    this.update(cx, |this, cx| {
                        this.purge(id, window, cx);
                    })
                    .ok();
                    true
                })
        });
    }

    pub fn copy_field(
        &mut self,
        id: EntryId,
        what: &str,
        read: impl Fn(&Entry) -> Option<Secret>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = self
            .main()
            .and_then(|main| main.vault.data.get(id).and_then(read));
        if let Some(value) = value {
            self.copy(what, value.expose(), window, cx);
        }
    }

    pub fn entry_icon(&self, main: &Main, entry: &Entry, cx: &App) -> AnyElement {
        Picture::of(main, entry).tile(&entry.title, cx)
    }

    pub fn entries_page(
        &self,
        main: &Main,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let in_trash = main.section == Section::Trash;
        let in_secrets = main.section == Section::Secrets;
        if in_secrets && !main.vault.data.active().any(Entry::is_secret) {
            return self.no_secrets(cx).into_any_element();
        }
        if main.section == Section::Passwords
            && main.source.is_none()
            && !main.vault.data.active().any(is_password)
        {
            return self.no_passwords(cx).into_any_element();
        }
        let removal = main.removal_now();
        if removal.is_some() {
            window.request_animation_frame();
        }
        let is_empty = in_trash && main.vault.data.trashed().next().is_none();
        if is_empty && removal.is_none_or(RemovalNow::is_gone) {
            return div()
                .size_full()
                .opacity(removal.map_or(1., RemovalNow::appeared))
                .child(empty_state(
                    IconName::Trash,
                    "Trash",
                    "Deleted passwords and codes stay here until you delete them permanently.",
                    cx,
                ))
                .into_any_element();
        }

        let mut entries = main.visible(cx);
        let count = entries.len();
        let removal = removal.filter(|now| now.place <= count);
        if let (Some(now), Some(removal)) = (removal, &main.removal) {
            entries.insert(now.place, &removal.entry);
        }
        let title = match &main.source {
            _ if in_trash => "Trash".to_owned(),
            _ if in_secrets => main.group.clone().unwrap_or_else(|| "Secrets".to_owned()),
            Some(source) => source.name.clone(),
            None => "Passwords".to_owned(),
        };
        let icon = match (&main.source, &main.group) {
            (Some(source), _) => Some(browsers::icon(&self.browsers, &source.browser, cx)),
            (None, Some(group)) => Some(group_icon(main, group, cx)),
            (None, None) => None,
        };
        if navigation::design() == Design::New {
            let listed = Listed {
                entries,
                count,
                title,
                icon,
                removal,
            };
            return self.list_page(main, listed, window, cx);
        }
        let header = row()
            .w_full()
            .gap_3()
            .px(PAGE_PADDING)
            .pt(PAGE_TOP)
            .pb_4()
            .children(icon)
            .child(page_title(title.clone()).min_w_0().truncate())
            .child(hint(count.to_string(), cx))
            .when(is_empty, |header| {
                header.opacity(removal.map_or(1., |now| 1. - now.closed()))
            })
            .children(self.rename_button(main, cx))
            .child(div().flex_1())
            .child(search_field(main, window, cx))
            .when(!in_trash, |header| header.child(self.sort_button(cx)))
            .child(self.select_button(main, cx))
            .when(in_trash, |header| {
                header.child(
                    Button::new("empty-trash")
                        .outline()
                        .icon(IconName::Trash)
                        .label("Empty trash")
                        .on_click(cx.listener(|this, _, window, cx| this.empty_trash(window, cx))),
                )
            })
            .when(!in_trash, |header| {
                header.child(
                    Button::new("new-entry")
                        .primary()
                        .icon(IconName::Plus)
                        .label(if in_secrets {
                            "Add secret"
                        } else {
                            "Add password"
                        })
                        .tooltip("Ctrl+N")
                        .on_click(cx.listener(|this, _, window, cx| this.new_entry(window, cx))),
                )
            });

        let (columns, width) = columns(window, px(190.));
        let nothing_found = entries.is_empty();
        let is_searching = !main.search.read(cx).value().trim().is_empty();
        let rows = main.grid_rows(&entries, columns, is_searching);
        let mut sizes: Vec<_> = rows
            .iter()
            .map(|row| size(px(0.), row.height(CARD_HEIGHT + CARD_GAP)))
            .collect();
        if let (Some(removal), Some(last)) = (removal, sizes.last_mut()) {
            last.height = removal.last_row(entries.len(), columns, last.height);
        }
        let grid = v_virtual_list(
            cx.entity(),
            "entry-grid",
            Rc::new(sizes),
            move |this, range, _, cx| {
                let Screen::Main(main) = &this.screen else {
                    return Vec::new();
                };
                range
                    .filter_map(|index| Some((index, rows.get(index)?)))
                    .map(|(index, row)| match row {
                        GridRow::Title(icon, title) => title_row(*icon, title, PAGE_PADDING, cx),
                        GridRow::Heading(place) => {
                            this.group_heading(main, place, PAGE_PADDING, cx)
                        }
                        GridRow::Cards(ids) if let Some(removal) = removal => {
                            let next = match rows.get(index + 1) {
                                Some(GridRow::Cards(ids)) => ids.first().copied(),
                                _ => None,
                            };
                            let row = ClosingRow {
                                ids,
                                next,
                                first: index * columns,
                                columns,
                                width,
                            };
                            this.closing_row(main, removal, row, cx)
                        }
                        GridRow::Cards(ids) => h_flex()
                            .w_full()
                            .h(CARD_HEIGHT + CARD_GAP)
                            .items_start()
                            .px(PAGE_PADDING)
                            .gap(CARD_GAP)
                            .children(ids.iter().filter_map(|id| {
                                let entry = main.vault.data.get(*id)?;
                                Some(this.entry_card(main, entry, width, cx))
                            }))
                            .into_any_element(),
                    })
                    .collect::<Vec<_>>()
            },
        )
        .track_scroll(&main.list_scroll)
        .size_full();
        v_flex()
            .size_full()
            .child(header)
            .children(self.selection_bar(main, cx))
            .child(div().flex_1().min_h_0().w_full().child(if nothing_found {
                self.nothing_found(main, &title, cx).into_any_element()
            } else {
                grid.into_any_element()
            }))
            .into_any_element()
    }

    pub fn rename_button(&self, main: &Main, cx: &mut Context<Self>) -> Option<Button> {
        let group = main.group.clone()?;
        Some(
            Button::new("rename-group")
                .ghost()
                .small()
                .icon(IconName::Pencil)
                .accessibility_label("Rename group")
                .tooltip("Rename group")
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.rename_group(group.clone(), window, cx)
                })),
        )
    }

    pub fn sort_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let current = self.navigation.sort;
        let this = cx.weak_entity();
        Button::new("sort")
            .outline()
            .icon(IconName::ArrowDownWideNarrow)
            .accessibility_label("Sort")
            .tooltip(format!("Sorted by: {}", in_sentence(current.label())))
            .dropdown_menu(move |menu, _, _| {
                Sort::ALL.into_iter().fold(menu, |menu, sort| {
                    let this = this.clone();
                    menu.item(
                        PopupMenuItem::new(sort.label())
                            .checked(sort == current)
                            .on_click(move |_, _, cx| {
                                this.update(cx, |this, cx| this.set_sort(sort, cx)).ok();
                            }),
                    )
                })
            })
    }

    pub fn nothing_found(&self, main: &Main, place: &str, cx: &mut Context<Self>) -> Div {
        let query = main.search.read(cx).value();
        let query = query.trim();
        let clear = Button::new("clear-search")
            .outline()
            .label("Clear search")
            .on_click(cx.listener(|this, _, window, cx| {
                if let Some(main) = this.main() {
                    main.search
                        .update(cx, |search, cx| search.set_value("", window, cx));
                    cx.notify();
                }
            }));
        let places = [
            (Section::Passwords, "Passwords"),
            (Section::Secrets, "Secrets"),
        ];
        let elsewhere = places.into_iter().filter_map(|(section, name)| {
            let is_here = main.section == section && main.source.is_none() && main.group.is_none();
            let hits = main.hits(section, cx);
            (!is_here && hits > 0).then(|| {
                Button::new(SharedString::from(format!("look-in-{name}")))
                    .outline()
                    .label(format!("{hits} in {name}"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(main) = this.main() {
                            main.section = section;
                            main.source = None;
                            main.group = None;
                            main.selection = None;
                            cx.notify();
                        }
                    }))
            })
        });
        let elsewhere: Vec<Button> = elsewhere.collect();
        centered(
            v_flex()
                .items_center()
                .gap_4()
                .child(
                    div().child(
                        empty_state(
                            IconName::Search,
                            "Nothing found",
                            if query.is_empty() {
                                format!("There is nothing in “{place}”.")
                            } else {
                                format!("“{query}” is not in “{place}”.")
                            },
                            cx,
                        )
                        .p_0(),
                    ),
                )
                .child(
                    row()
                        .children(elsewhere)
                        .when(!query.is_empty(), |row| row.child(clear)),
                ),
        )
    }

    pub fn entry_card(
        &self,
        main: &Main,
        entry: &Entry,
        width: Pixels,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = entry.id;
        let key = String::from(id);
        let theme = cx.theme();
        let revealed = |field| main.revealed == Some((id, field));
        let action = |name: &str, icon: IconName, verb: &str, label: &str| {
            Button::new(SharedString::from(format!("{name}-{label}-{key}")))
                .ghost()
                .small()
                .icon(Icon::new(icon).text_color(theme.muted_foreground))
                .accessibility_label(format!("{verb} {label}: {}", entry.title))
                .tooltip(format!("{verb} {}", in_sentence(label)))
        };
        let line = |value: AnyElement, actions: Vec<Button>| {
            h_flex()
                .w_full()
                .h_7()
                .gap_1()
                .child(div().flex_1().min_w_0().truncate().text_sm().child(value))
                .children(actions)
        };

        let copy = |label: String, read: Read| {
            action("card-copy", IconName::Copy, "Copy", &label).on_click(cx.listener(
                move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.copy_field(id, &label, &read, window, cx);
                },
            ))
        };
        let plain = |value: &str| div().truncate().child(value.to_owned()).into_any_element();
        let hidden = |label: &str, value: &Secret, field: usize, read: Read| {
            let shown = if revealed(field) {
                div()
                    .truncate()
                    .font_family("Consolas")
                    .child(value.expose().to_owned())
            } else {
                div().child(HIDDEN)
            };
            let (icon, verb) = if revealed(field) {
                (IconName::EyeOff, "Hide")
            } else {
                (IconName::Eye, "Show")
            };
            line(
                shown.into_any_element(),
                vec![
                    action("card-reveal", icon, verb, label).on_click(cx.listener(
                        move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.toggle_revealed(id, field, cx);
                        },
                    )),
                    copy(label.to_owned(), read),
                ],
            )
        };
        let note = |text: &str| line(hint(text.to_owned(), cx).into_any_element(), vec![]);

        let (first, second) = if entry.is_secret() {
            let text = entry
                .fields
                .iter()
                .position(|field| field.kind == FieldKind::Text);
            let secret = entry
                .fields
                .iter()
                .enumerate()
                .find(|(_, field)| field.kind != FieldKind::Text);
            let first = match (text, secret) {
                (Some(index), _) => {
                    let field = &entry.fields[index];
                    line(
                        plain(field.value.expose()),
                        vec![copy(field.label.clone(), Box::new(field_value(index)))],
                    )
                }
                (None, Some((_, field))) if field.label == entry.kind.label() => {
                    note(&format!("Changed {}", day(entry.updated_at)))
                }
                (None, Some((_, field))) => note(&field.label),
                (None, None) => note(""),
            };
            let second = match secret {
                Some((index, field)) if field.kind == FieldKind::Block => line(
                    hint(line_count(&field.value), cx).into_any_element(),
                    vec![copy(field.label.clone(), Box::new(field_value(index)))],
                ),
                Some((index, field)) => hidden(
                    &field.label,
                    &field.value,
                    index,
                    Box::new(field_value(index)),
                ),
                None => note(""),
            };
            (first, second)
        } else {
            let first = if entry.username.is_empty() {
                note("No username")
            } else {
                line(
                    plain(&entry.username),
                    vec![copy("Username".to_owned(), Box::new(username))],
                )
            };
            let second = if !entry.password.is_empty() {
                hidden("Password", &entry.password, 0, Box::new(password))
            } else if entry.otp.is_some() {
                note("One-time code")
            } else {
                note("No password")
            };
            (first, second)
        };
        let in_trash = entry.deleted_at.is_some();
        let delete = Button::new(SharedString::from(format!("card-delete-{key}")))
            .ghost()
            .small()
            .icon(Icon::new(IconName::Trash).text_color(theme.muted_foreground))
            .accessibility_label(format!("Delete {}", entry.title))
            .tooltip(if in_trash {
                "Delete permanently"
            } else {
                "Move to trash"
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                if in_trash {
                    this.purge_entry(id, window, cx);
                } else {
                    this.trash_entry(id, window, cx);
                }
            }));
        let link = entry.websites().find_map(|url| web_link(url));
        let open = link.filter(|_| !in_trash).map(|link| {
            Button::new(SharedString::from(format!("card-open-{key}")))
                .ghost()
                .small()
                .icon(Icon::new(IconName::ExternalLink).text_color(theme.muted_foreground))
                .accessibility_label(format!("Open the website of {}", entry.title))
                .tooltip("Open website")
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    cx.open_url(&link);
                })
        });
        let restore = in_trash.then(|| {
            Button::new(SharedString::from(format!("card-restore-{key}")))
                .ghost()
                .small()
                .icon(Icon::new(IconName::Undo2).text_color(theme.muted_foreground))
                .accessibility_label(format!("Restore {}", entry.title))
                .tooltip("Restore")
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.restore(id, window, cx);
                }))
        });
        let group = SharedString::from(format!("card-{key}"));
        let subtitle = if entry.is_secret() {
            entry.kind.label().to_owned()
        } else {
            site(&entry.url)
        };
        let chosen = main
            .selection
            .as_ref()
            .map(|selection| selection.contains(id));
        let (corner, second) = match (chosen, entry.deleted_at) {
            (_, Some(deleted)) => {
                let when = format!("Deleted {}", days_ago(deleted, unix_now()));
                let actions = match chosen {
                    Some(_) => vec![],
                    None => restore.into_iter().chain([delete]).collect(),
                };
                let mark = chosen.map(|chosen| selection::mark(chosen, cx).into_any_element());
                (mark, line(hint(when, cx).into_any_element(), actions))
            }
            (Some(chosen), None) => (Some(selection::mark(chosen, cx).into_any_element()), second),
            (None, None) => (
                Some(
                    h_flex()
                        .absolute()
                        .top(px(7.))
                        .right(px(7.))
                        .rounded_md()
                        .bg(theme.list_hover)
                        .invisible()
                        .group_hover(group.clone(), |corner| corner.visible())
                        .children(open)
                        .child(delete)
                        .into_any_element(),
                ),
                second,
            ),
        };
        v_flex()
            .id(SharedString::from(format!("entry-{key}")))
            .role(Role::Button)
            .aria_label(entry.title.clone())
            .tab_index(0)
            .on_mouse_down(MouseButton::Left, |event, window, _| {
                drag::press(event, window)
            })
            .group(group)
            .relative()
            .w(width)
            .h(CARD_HEIGHT)
            .flex_none()
            .p_3()
            .gap_1()
            .rounded_lg()
            .border_1()
            .border_color(if chosen == Some(true) {
                theme.primary
            } else {
                theme.border
            })
            .bg(theme.group_box)
            .cursor_pointer()
            .hover(|style| style.border_color(theme.primary).bg(theme.list_hover))
            .focus_visible(|style| style.border_color(theme.ring))
            .child(
                h_flex()
                    .w_full()
                    .h_10()
                    .flex_none()
                    .gap_3()
                    .child(self.entry_icon(main, entry, cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(marked_title(entry, cx))
                            .when(!subtitle.is_empty() && subtitle != entry.title, |names| {
                                names.child(hint(subtitle, cx).text_xs().w_full().truncate())
                            }),
                    )
                    .children(corner),
            )
            .child(first)
            .child(second)
            .on_click(cx.listener(move |this, event, _, cx| this.click_entry(id, event, cx)))
            .context_menu(entry_menu(cx.weak_entity(), entry))
    }

    fn toggle_revealed(&mut self, id: EntryId, field: usize, cx: &mut Context<Self>) {
        if let Some(main) = self.main() {
            let value = (id, field);
            main.revealed = (main.revealed != Some(value)).then_some(value);
            cx.notify();
        }
    }

    pub fn modal(
        &self,
        main: &Main,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let border = cx.theme().border;
        let footer = |button: Button| {
            div()
                .flex_none()
                .px_6()
                .py_4()
                .border_t_1()
                .border_color(border)
                .child(button.primary().w_full())
        };
        let (name, content, footer) = if let Some(editor) = &main.editor {
            let save = Button::new("save")
                .label("Save")
                .on_click(cx.listener(|this, _, window, cx| this.save_editor(window, cx)));
            (
                SharedString::from(editor.name()),
                self.editor(main, editor, cx).into_any_element(),
                Some(footer(save)),
            )
        } else if let Some((name, content, button)) = self.settings_dialog(main, cx) {
            (
                name.into(),
                content.into_any_element(),
                Some(footer(button)),
            )
        } else if main.shows_beside {
            return None;
        } else {
            let entry = main.vault.data.get(main.selected?)?;
            let content = match navigation::design() {
                Design::New => self.roomy_detail(main, entry, cx).pt_8(),
                Design::Classic => v_flex()
                    .w_full()
                    .gap_4()
                    .pt_3()
                    .child(self.detail_title(main, entry, cx).mr_7())
                    .child(self.detail(main, entry, cx)),
            };
            (
                entry.title.clone().into(),
                content.px_6().pb_6().into_any_element(),
                None,
            )
        };
        let close = div()
            .absolute()
            .top_3()
            .right_3()
            .rounded_md()
            .bg(cx.theme().background)
            .child(
                Button::new("close-modal")
                    .ghost()
                    .icon(IconName::Close)
                    .accessibility_label("Close")
                    .tooltip("Esc")
                    .on_click(cx.listener(|this, _, window, cx| this.close_modal(window, cx))),
            );
        Some(
            h_flex()
                .id("modal")
                .absolute()
                .inset_0()
                .occlude()
                .items_center()
                .justify_center()
                .bg(gpui_kit::black().opacity(0.55))
                .on_click(cx.listener(|this, _, window, cx| this.close_modal(window, cx)))
                .child(
                    v_flex()
                        .id("modal-panel")
                        .role(Role::Dialog)
                        .aria_label(name)
                        .relative()
                        .w(px(580.))
                        .max_h(window.viewport_size().height - px(90.))
                        .overflow_hidden()
                        .occlude()
                        .rounded_xl()
                        .border_1()
                        .border_color(cx.theme().border)
                        .bg(cx.theme().background)
                        .shadow_lg()
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .id("modal-content")
                                .w_full()
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .child(content),
                        )
                        .children(footer)
                        .child(close),
                ),
        )
    }

    pub fn detail_title(&self, main: &Main, entry: &Entry, cx: &mut Context<Self>) -> Div {
        let id = entry.id;
        let is_new = navigation::design() == Design::New;
        let actions =
            if entry.deleted_at.is_some() && is_new {
                row()
            } else if entry.deleted_at.is_some() {
                row()
                    .child(
                        Button::new("restore")
                            .outline()
                            .icon(IconName::Undo2)
                            .label("Restore")
                            .on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.restore_selected(window, cx)
                                }),
                            ),
                    )
                    .child(
                        Button::new("purge")
                            .danger()
                            .icon(IconName::Trash)
                            .label("Delete permanently")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.purge_entry(id, window, cx)
                            })),
                    )
            } else {
                let (star, verb) = if entry.favorite {
                    let star = Icon::new(IconName::StarFill).text_color(cx.theme().warning);
                    (star, "Remove from favorites")
                } else {
                    (Icon::new(IconName::Star), "Add to favorites")
                };
                row()
                    .child(
                        Button::new("favorite")
                            .ghost()
                            .icon(star)
                            .accessibility_label(verb)
                            .tooltip(verb)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.toggle_favorite(id, window, cx)
                            })),
                    )
                    .child(
                        Button::new("edit")
                            .outline()
                            .icon(IconName::Pencil)
                            .label("Edit")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.edit_selected(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("trash")
                            .ghost()
                            .icon(IconName::Trash)
                            .accessibility_label("Move to trash")
                            .tooltip("Move to trash")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.trash_entry(id, window, cx)
                            })),
                    )
            };
        row()
            .gap_3()
            .child(self.entry_icon(main, entry, cx))
            .child(
                page_title(entry.title.clone())
                    .min_w_0()
                    .flex_1()
                    .truncate(),
            )
            .child(actions.flex_none())
    }

    pub fn detail(&self, main: &Main, entry: &Entry, cx: &mut Context<Self>) -> impl IntoElement {
        let entry_id = entry.id;
        let revealed = main.revealed == Some((entry_id, 0));
        let copy = |id: &'static str, what: &'static str, read: fn(&Entry) -> Option<Secret>| {
            Button::new(id)
                .ghost()
                .icon(IconName::Copy)
                .accessibility_label(format!("Copy {what}"))
                .tooltip(format!("Copy {what}"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.copy_field(entry_id, what, read, window, cx)
                }))
        };
        let field = |label: SharedString, value: AnyElement, actions: Vec<AnyElement>| {
            row()
                .w_full()
                .justify_between()
                .child(
                    v_flex()
                        .min_w_0()
                        .flex_1()
                        .child(hint(label, cx))
                        .child(value),
                )
                .child(row().gap_1().flex_none().children(actions))
        };
        let text = |value: &str| {
            div()
                .w_full()
                .truncate()
                .child(value.to_owned())
                .into_any_element()
        };

        let is_new = navigation::design() == Design::New;
        let mut fields: Vec<Div> = Vec::new();
        let place = Place::of(entry).label();
        if !place.is_empty() {
            fields.push(field("Group".into(), text(&place), vec![]));
        }
        if !entry.username.is_empty() {
            fields.push(field(
                "Username".into(),
                text(&entry.username),
                vec![copy("copy-username", "Username", username).into_any_element()],
            ));
        }
        if !entry.password.is_empty() {
            let shown = if revealed {
                div()
                    .w_full()
                    .font_family("Consolas")
                    .child(entry.password.expose().to_owned())
                    .into_any_element()
            } else {
                text(HIDDEN)
            };
            let toggle = Button::new("reveal")
                .ghost()
                .icon(if revealed {
                    IconName::EyeOff
                } else {
                    IconName::Eye
                })
                .accessibility_label(if revealed {
                    "Hide password"
                } else {
                    "Show password"
                })
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_revealed(entry_id, 0, cx)));
            fields.push(field(
                "Password".into(),
                shown,
                vec![
                    toggle.into_any_element(),
                    copy("copy-password", "Password", password).into_any_element(),
                ],
            ));
        }
        for remark in main.check.remarks(entry_id) {
            fields.push(
                row()
                    .child(
                        Icon::new(IconName::TriangleAlert)
                            .size_4()
                            .flex_none()
                            .text_color(cx.theme().warning),
                    )
                    .child(hint(remark, cx).flex_1().min_w_0()),
            );
        }
        if !entry.old_passwords.is_empty() {
            let shown = main.shows_old_passwords;
            let (icon, verb) = if shown {
                (IconName::ChevronUp, "Hide")
            } else {
                (IconName::ChevronDown, "Show")
            };
            let toggle = Button::new("old-passwords")
                .ghost()
                .icon(icon)
                .accessibility_label(format!("{verb} previous passwords"))
                .tooltip(format!("{verb} previous passwords"))
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(main) = this.main() {
                        main.shows_old_passwords = !main.shows_old_passwords;
                        main.revealed = None;
                        cx.notify();
                    }
                }));
            let kept = entry.old_passwords.len();
            fields.push(field(
                "Previous passwords".into(),
                text(&format!("{kept} kept")),
                vec![toggle.into_any_element()],
            ));
        }
        for (index, old) in entry
            .old_passwords
            .iter()
            .enumerate()
            .filter(|_| main.shows_old_passwords)
        {
            let shown = main.revealed == Some((entry_id, OLD_PASSWORDS + index));
            let value = if shown {
                div()
                    .w_full()
                    .font_family("Consolas")
                    .child(old.password.expose().to_owned())
                    .into_any_element()
            } else {
                text(HIDDEN)
            };
            let (icon, verb) = if shown {
                (IconName::EyeOff, "Hide")
            } else {
                (IconName::Eye, "Show")
            };
            let toggle = Button::new(("reveal-old", index))
                .ghost()
                .icon(icon)
                .accessibility_label(format!("{verb} previous password"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_revealed(entry_id, OLD_PASSWORDS + index, cx)
                }));
            let copy = Button::new(("copy-old", index))
                .ghost()
                .icon(IconName::Copy)
                .accessibility_label("Copy previous password")
                .tooltip("Copy previous password")
                .on_click(cx.listener(move |this, _, window, cx| {
                    let read = old_password(index);
                    this.copy_field(entry_id, "Previous password", read, window, cx)
                }));
            fields.push(
                field(
                    format!("Used until {}", day(old.replaced_at)).into(),
                    value,
                    vec![toggle.into_any_element(), copy.into_any_element()],
                )
                .when(!is_new, |old| old.pl_4()),
            );
        }
        for (index, item) in entry.fields.iter().enumerate() {
            let label = item.label.clone();
            let copy = Button::new(("copy-field", index))
                .ghost()
                .icon(IconName::Copy)
                .accessibility_label(format!("Copy {label}"))
                .tooltip(format!("Copy {}", in_sentence(&label)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.copy_field(entry_id, &label, field_value(index), window, cx)
                }))
                .into_any_element();
            let shown = main.revealed == Some((entry_id, index));
            let value = match item.kind {
                FieldKind::Text => div()
                    .w_full()
                    .child(item.value.expose().to_owned())
                    .into_any_element(),
                _ if shown => div()
                    .w_full()
                    .when(entry.kind != EntryKind::Note, |text| {
                        text.font_family("Consolas")
                    })
                    .child(item.value.expose().to_owned())
                    .into_any_element(),
                FieldKind::Block => text(&format!("{HIDDEN}  {}", line_count(&item.value))),
                FieldKind::Hidden => text(HIDDEN),
            };
            let toggle =
                (item.kind != FieldKind::Text).then(|| {
                    let (icon, verb) = if shown {
                        (IconName::EyeOff, "Hide")
                    } else {
                        (IconName::Eye, "Show")
                    };
                    Button::new(("reveal-field", index))
                        .ghost()
                        .icon(icon)
                        .accessibility_label(format!("{verb} {}", item.label))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_revealed(entry_id, index, cx)
                        }))
                        .into_any_element()
                });
            fields.push(field(
                item.label.clone().into(),
                value,
                toggle.into_iter().chain([copy]).collect(),
            ));
        }
        if let Some(config) = entry.otp.as_ref().filter(|_| !is_new) {
            let now = unix_now();
            let left = config.seconds_left(now);
            let code = spaced_code(config, now);
            fields.push(field(
                "One-time code".into(),
                div()
                    .text_2xl()
                    .font_family("Consolas")
                    .text_color(cx.theme().link)
                    .child(code)
                    .into_any_element(),
                vec![
                    ProgressCircle::new("otp-left")
                        .value(left as f32 / config.period.max(1) as f32 * 100.)
                        .accessibility_label("Time left")
                        .into_any_element(),
                    div()
                        .w(px(34.))
                        .text_sm()
                        .child(format!("{left} s"))
                        .into_any_element(),
                    copy("copy-otp", "One-time code", |entry| {
                        entry.otp.as_ref()?.code_at(unix_now()).ok()
                    })
                    .into_any_element(),
                ],
            ));
        }
        for (index, url) in entry.websites().enumerate() {
            let target = web_link(url);
            fields.push(field(
                "Website".into(),
                text(url),
                vec![
                    Button::new(("open-url", index))
                        .ghost()
                        .icon(IconName::ExternalLink)
                        .accessibility_label("Open website")
                        .tooltip("Open in browser")
                        .disabled(target.is_none())
                        .on_click(move |_, _, cx| {
                            if let Some(target) = &target {
                                cx.open_url(target);
                            }
                        })
                        .into_any_element(),
                ],
            ));
        }
        if !entry.notes.is_empty() {
            fields.push(field(
                "Note".into(),
                div()
                    .w_full()
                    .child(entry.notes.expose().to_owned())
                    .into_any_element(),
                vec![],
            ));
        }

        for (index, file) in entry.files.iter().enumerate() {
            fields.push(field(
                format!("File, {}", size_label(file.size())).into(),
                text(&file.name),
                vec![
                    Button::new(("save-file", index))
                        .ghost()
                        .icon(IconName::Download)
                        .accessibility_label(format!("Save a copy of {}", file.name))
                        .tooltip("Save a copy")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.save_copy(entry_id, index, window, cx)
                        }))
                        .into_any_element(),
                ],
            ));
        }

        if !entry.sources.is_empty() {
            let sources = entry.sources.iter().map(|source| {
                row()
                    .w_full()
                    .child(browsers::icon(&self.browsers, &source.browser, cx))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(format!("{} – {}", source.browser, source.name)),
                    )
            });
            fields.push(field(
                "Browser profile".into(),
                v_flex().w_full().children(sources).into_any_element(),
                vec![],
            ));
        }

        if fields.is_empty() {
            fields.push(div().child(hint(
                "Nothing filled in yet. Choose Edit to add something.",
                cx,
            )));
        }
        let (added, changed) = (day(entry.created_at), day(entry.updated_at));
        let dates = if added == changed {
            format!("Added {added}")
        } else {
            format!("Added {added}, changed {changed}")
        };
        v_flex()
            .w_full()
            .gap_3()
            .child(if is_new {
                rows(fields, cx)
            } else {
                card(cx).children(fields)
            })
            .child(hint(dates, cx).text_xs().px_1())
    }

    pub fn known_profiles(&self, main: &Main, chosen: &[Source]) -> Vec<Source> {
        let mut profiles: Vec<Source> = Vec::new();
        let used = main
            .vault
            .data
            .sources()
            .into_iter()
            .map(|(source, _)| source);
        let installed = self
            .browsers
            .iter()
            .flat_map(|browser| browser.profiles.clone());
        for profile in used.chain(chosen.iter().cloned()).chain(installed) {
            if !profiles.iter().any(|known| known.is_same_profile(&profile)) {
                profiles.push(profile);
            }
        }
        profiles
    }

    fn profile_choice(
        &self,
        editor: &Editor,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let Screen::Main(main) = &self.screen else {
            return None;
        };
        let profiles = self.known_profiles(main, &editor.sources);
        if profiles.is_empty() {
            return None;
        }
        let buttons: Vec<AnyElement> = profiles
            .into_iter()
            .map(|profile| {
                let selected = editor
                    .sources
                    .iter()
                    .any(|source| source.is_same_profile(&profile));
                let label = format!("{} – {}", profile.browser, profile.name);
                let button = Button::new(SharedString::from(format!(
                    "profile-{}-{}",
                    profile.browser, profile.profile
                )))
                .accessibility_label(label.clone())
                .tooltip(label)
                .child(
                    row()
                        .child(browsers::icon(&self.browsers, &profile.browser, cx))
                        .child(div().max_w(px(180.)).truncate().child(profile.name.clone())),
                );
                choice(button, selected, cx)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let Some(editor) = this.main().and_then(|main| main.editor.as_mut()) else {
                            return;
                        };
                        if selected {
                            editor
                                .sources
                                .retain(|source| !source.is_same_profile(&profile));
                        } else {
                            editor.sources.push(profile.clone());
                        }
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        Some(
            v_flex()
                .w_full()
                .gap_1()
                .child(hint("Browser profile", cx))
                .child(h_flex().w_full().flex_wrap().gap_2().children(buttons))
                .child(
                    hint(
                        "Only sorts it here in PassLocker, nothing is saved in the browser.",
                        cx,
                    )
                    .text_xs(),
                ),
        )
    }

    fn website_inputs(&self, editor: &Editor, is_secret: bool, cx: &mut Context<Self>) -> Div {
        let more = editor.more_urls.iter().enumerate().map(|(index, input)| {
            row()
                .w_full()
                .child(
                    div().flex_1().child(
                        Input::new(input)
                            .id(("edit-more-url", index))
                            .aria_label("Another website"),
                    ),
                )
                .child(
                    Button::new(("remove-url", index))
                        .ghost()
                        .icon(IconName::Trash)
                        .accessibility_label("Remove website")
                        .tooltip("Remove website")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(editor) = this.main().and_then(|main| main.editor.as_mut())
                                && index < editor.more_urls.len()
                            {
                                editor.more_urls.remove(index);
                                cx.notify();
                            }
                        })),
                )
        });
        let more: Vec<Div> = more.collect();
        let add = Button::new("add-url")
            .ghost()
            .small()
            .icon(IconName::Plus)
            .label("Another website")
            .tooltip("For a login that works on several websites")
            .on_click(cx.listener(|this, _, window, cx| {
                let input = text_input("https://…", "", window, cx);
                input.update(cx, |input, cx| input.focus(window, cx));
                if let Some(editor) = this.main().and_then(|main| main.editor.as_mut()) {
                    editor.more_urls.push(input);
                    cx.notify();
                }
            }));
        v_flex()
            .w_full()
            .gap_2()
            .child(labeled(
                if is_secret {
                    "Website (optional)"
                } else {
                    "Website"
                },
                Input::new(&editor.url).id("edit-url"),
                cx,
            ))
            .children(more)
            .when(!is_secret, |inputs| inputs.child(row().child(add)))
    }

    fn editor(&self, main: &Main, editor: &Editor, cx: &mut Context<Self>) -> impl IntoElement {
        let otp = if editor.otp.is_some() {
            row()
                .w_full()
                .justify_between()
                .child(
                    v_flex()
                        .min_w_0()
                        .child(hint("One-time code (OTP)", cx))
                        .child(match &editor.otp_name {
                            Some(name) => format!("Set up: {name}"),
                            None => "Set up".into(),
                        }),
                )
                .child(
                    Button::new("remove-otp")
                        .outline()
                        .label("Remove")
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(editor) = this.main().and_then(|main| main.editor.as_mut())
                            {
                                editor.remove_code(window, cx);
                                cx.notify();
                            }
                        })),
                )
        } else if !editor.otp_choices.is_empty() {
            Self::code_choices(editor, cx)
        } else {
            v_flex()
                .w_full()
                .gap_2()
                .child(labeled(
                    "One-time code (OTP)",
                    Input::new(&editor.otp_text).id("edit-otp").mask_toggle(),
                    cx,
                ))
                .child(
                    row()
                        .flex_wrap()
                        .child(hint("QR code:", cx))
                        .children(
                            Self::scan_buttons(Self::add_scanned_code, cx)
                                .map(|button| button.small()),
                        )
                        .child(
                            Button::new("otp-qr")
                                .outline()
                                .small()
                                .icon(IconName::QrCode)
                                .label("Image …")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.pick_editor_qr(window, cx)
                                })),
                        ),
                )
        };
        let is_secret = editor.kind != EntryKind::Login;
        let is_login = !is_secret && !editor.for_code;
        let with_website = !editor.for_code
            && (!editor.kind.is_everyday()
                || editor.kind == EntryKind::Card
                || !editor.url.read(cx).value().is_empty());
        let with_note = editor.kind != EntryKind::Note || !editor.notes.read(cx).value().is_empty();
        let password = row()
            .w_full()
            .items_end()
            .child(
                labeled(
                    "Password",
                    Input::new(&editor.password)
                        .id("edit-password")
                        .mask_toggle(),
                    cx,
                )
                .flex_1(),
            )
            .child(
                Button::new("generate")
                    .outline()
                    .icon(IconName::Dices)
                    .label("Generate")
                    .tooltip("Uses the settings from the “Generator” page")
                    .on_click(cx.listener(|this, _, window, cx| {
                        let Some(main) = this.main() else { return };
                        let generated = main.generator.generate();
                        let Some(editor) = &main.editor else { return };
                        match generated {
                            Ok(secret) => editor.password.update(cx, |input, cx| {
                                input.set_value(secret.expose().to_owned(), window, cx);
                            }),
                            Err(error) => {
                                window.push_notification(Notification::error(error.to_string()), cx)
                            }
                        }
                    })),
            );
        v_flex()
            .w_full()
            .gap_4()
            .p_6()
            .when(is_secret, |form| form.child(self.kind_choice(editor, cx)))
            .child(labeled(
                "Name",
                Input::new(&editor.title).id("edit-title"),
                cx,
            ))
            .when(is_secret, |form| {
                form.child(self.place_inputs(main, editor, cx))
            })
            .when(with_website, |form| {
                form.child(self.website_inputs(editor, is_secret, cx))
            })
            .when(is_secret, |form| form.child(self.field_inputs(editor, cx)))
            .when(!is_secret, |form| {
                form.child(labeled(
                    "Email or username",
                    Input::new(&editor.username).id("edit-username"),
                    cx,
                ))
                .children(is_login.then_some(password))
                .child(otp)
            })
            .children(is_login.then(|| self.profile_choice(editor, cx)).flatten())
            .children(with_note.then(|| {
                v_flex()
                    .w_full()
                    .gap_1()
                    .child(hint("Note", cx))
                    .child(Textarea::new(&editor.notes).aria_label("Note"))
            }))
            .child(self.file_inputs(editor, cx))
    }
}

pub fn days_ago(then: u64, now: u64) -> String {
    match now.saturating_sub(then) / SECONDS_PER_DAY {
        0 => "today".into(),
        1 => "yesterday".into(),
        days => format!("{days} days ago"),
    }
}

pub fn marked_title(entry: &Entry, cx: &App) -> Div {
    let mark =
        |icon: IconName, color: Hsla| Icon::new(icon).size(px(12.)).flex_none().text_color(color);
    h_flex()
        .w_full()
        .gap_1()
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_semibold()
                .child(entry.title.clone()),
        )
        .when(entry.favorite, |title| {
            title.child(mark(IconName::StarFill, cx.theme().warning))
        })
        .when(!entry.files.is_empty(), |title| {
            title.child(mark(IconName::Paperclip, cx.theme().muted_foreground))
        })
}

pub fn centered(content: Div) -> Div {
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .child(content)
}

pub fn page(id: &'static str) -> impl ParentElement + IntoElement {
    div().id(id).size_full().overflow_y_scrollbar()
}

pub fn web_link(url: &str) -> Option<String> {
    let lower = url.to_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") {
        Some(url.to_owned())
    } else if !url.contains(':') && !url.contains('\\') && url.contains('.') {
        Some(format!("https://{url}"))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{SECONDS_PER_DAY, days_ago, web_link};

    #[test]
    fn days_are_counted_in_words() {
        let now = 40 * SECONDS_PER_DAY;
        assert_eq!(days_ago(now - 5, now), "today");
        assert_eq!(days_ago(now + 5, now), "today");
        assert_eq!(days_ago(now - SECONDS_PER_DAY, now), "yesterday");
        assert_eq!(days_ago(now - 12 * SECONDS_PER_DAY, now), "12 days ago");
    }

    #[test]
    fn only_web_addresses_can_be_opened() {
        assert_eq!(
            web_link("https://a.test/x").as_deref(),
            Some("https://a.test/x")
        );
        assert_eq!(
            web_link("a.test/login").as_deref(),
            Some("https://a.test/login")
        );
        for blocked in [
            "file:///C:/x.exe",
            "C:\\x.exe",
            "\\\\server\\x.exe",
            "ms-settings:about",
            "javascript:1",
            "note",
        ] {
            assert_eq!(web_link(blocked), None, "{blocked}");
        }
    }
}
