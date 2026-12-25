use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Icon,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputState, Textarea, TextareaState},
        v_flex,
    },
    prelude::*,
    *,
};
use vault_core::{EntryKind, Field, FieldKind, Secret};

use crate::{
    app::PassLocker,
    entries::{Editor, centered},
    widgets::{action_tile, choice, hint, row, text_input, welcome},
};

const EVERYDAY: [EntryKind; 4] = [
    EntryKind::Card,
    EntryKind::Wifi,
    EntryKind::Identity,
    EntryKind::Note,
];
const DEVELOPER: [EntryKind; 9] = [
    EntryKind::ApiKey,
    EntryKind::Token,
    EntryKind::OauthClient,
    EntryKind::SshKey,
    EntryKind::Env,
    EntryKind::Database,
    EntryKind::Server,
    EntryKind::RecoveryCodes,
    EntryKind::Other,
];

fn icon(kind: EntryKind) -> IconName {
    match kind {
        EntryKind::Login | EntryKind::ApiKey => IconName::KeyRound,
        EntryKind::Card => IconName::CreditCard,
        EntryKind::Wifi => IconName::Wifi,
        EntryKind::Identity => IconName::IdCard,
        EntryKind::Note => IconName::StickyNote,
        EntryKind::Token => IconName::Ticket,
        EntryKind::OauthClient => IconName::Blocks,
        EntryKind::SshKey => IconName::Terminal,
        EntryKind::Env => IconName::FileCode,
        EntryKind::Database => IconName::Database,
        EntryKind::Server => IconName::Server,
        EntryKind::RecoveryCodes => IconName::LifeBuoy,
        EntryKind::Other => IconName::Braces,
    }
}

fn template(kind: EntryKind) -> &'static [(&'static str, FieldKind)] {
    use FieldKind::{Block, Hidden, Text};
    match kind {
        EntryKind::Login => &[],
        EntryKind::Card => &[
            ("Name on the card", Text),
            ("Card number", Hidden),
            ("Expires", Text),
            ("Security code", Hidden),
            ("PIN", Hidden),
        ],
        EntryKind::Wifi => &[("Network", Text), ("Password", Hidden)],
        EntryKind::Identity => &[
            ("Full name", Text),
            ("Document number", Hidden),
            ("Date of birth", Text),
            ("Issued by", Text),
            ("Expires", Text),
        ],
        EntryKind::Note => &[("Text", Block)],
        EntryKind::ApiKey => &[("Key ID", Text), ("API key", Hidden)],
        EntryKind::Token => &[("Token", Hidden)],
        EntryKind::OauthClient => &[("Client ID", Text), ("Client secret", Hidden)],
        EntryKind::SshKey => &[
            ("Private key", Block),
            ("Passphrase", Hidden),
            ("Public key", Text),
        ],
        EntryKind::Env => &[("Variables", Block)],
        EntryKind::Database => &[
            ("Host", Text),
            ("Database", Text),
            ("User", Text),
            ("Password", Hidden),
            ("Connection string", Hidden),
        ],
        EntryKind::Server => &[("Host", Text), ("User", Text), ("Password", Hidden)],
        EntryKind::RecoveryCodes => &[("Codes", Block)],
        EntryKind::Other => &[("Value", Hidden)],
    }
}

pub fn kind_tile(kind: EntryKind, cx: &App) -> Div {
    h_flex()
        .size_8()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded_md()
        .bg(cx.theme().list_active)
        .child(Icon::new(icon(kind)).size_4().text_color(cx.theme().link))
}

pub fn line_count(value: &Secret) -> String {
    match value.expose().lines().count() {
        1 => "1 line".to_owned(),
        count => format!("{count} lines"),
    }
}

enum Label {
    Suggested(String),
    Own(Entity<InputState>),
}

enum Value {
    Line(Entity<InputState>),
    Block(Entity<TextareaState>),
}

pub struct FieldEditor {
    label: Label,
    kind: FieldKind,
    value: Value,
    shown: bool,
}

impl FieldEditor {
    fn new(field: Field, suggested: bool, window: &mut Window, cx: &mut App) -> Self {
        let value = SharedString::from(field.value.expose().to_owned());
        Self {
            shown: field.value.is_empty(),
            label: if suggested {
                Label::Suggested(field.label)
            } else {
                Label::Own(text_input("Name of the field", &field.label, window, cx))
            },
            value: match field.kind {
                FieldKind::Block => Value::Block(cx.new(|cx| {
                    TextareaState::new(window, cx)
                        .auto_grow(4, 12)
                        .default_value(value)
                })),
                FieldKind::Text | FieldKind::Hidden => Value::Line(cx.new(|cx| {
                    InputState::new(window, cx)
                        .masked(field.kind == FieldKind::Hidden)
                        .default_value(value)
                })),
            },
            kind: field.kind,
        }
    }

    fn read(&self, cx: &App) -> Field {
        let label = match &self.label {
            Label::Suggested(label) => label.clone(),
            Label::Own(input) => match input.read(cx).value().trim() {
                "" => "Value".to_owned(),
                label => label.to_owned(),
            },
        };
        let value = match &self.value {
            Value::Line(input) => input.read(cx).value(),
            Value::Block(input) => input.read(cx).value(),
        };
        Field {
            label,
            kind: self.kind,
            value: Secret::new(value.as_ref()),
        }
    }
}

pub fn edit_fields(
    kind: EntryKind,
    mut fields: Vec<Field>,
    window: &mut Window,
    cx: &mut App,
) -> Vec<FieldEditor> {
    let mut editors = Vec::new();
    for (label, kind) in template(kind) {
        let known = fields
            .iter()
            .position(|field| field.label == *label && field.kind == *kind);
        let field = match known {
            Some(index) => fields.remove(index),
            None => Field {
                label: (*label).to_owned(),
                kind: *kind,
                value: Secret::default(),
            },
        };
        editors.push(FieldEditor::new(field, true, window, cx));
    }
    for field in fields {
        editors.push(FieldEditor::new(field, false, window, cx));
    }
    editors
}

pub fn read_fields(editors: &[FieldEditor], cx: &App) -> Vec<Field> {
    editors
        .iter()
        .map(|editor| editor.read(cx))
        .filter(|field| !field.value.is_empty())
        .collect()
}

impl PassLocker {
    fn editor_mut(&mut self) -> Option<&mut Editor> {
        self.main().and_then(|main| main.editor.as_mut())
    }

    fn change_kind(&mut self, kind: EntryKind, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor_mut() else {
            return;
        };
        let filled = read_fields(&editor.fields, cx);
        editor.fields = edit_fields(kind, filled, window, cx);
        editor.set_kind(kind);
        cx.notify();
    }

    fn add_field(&mut self, kind: FieldKind, window: &mut Window, cx: &mut Context<Self>) {
        let field = Field {
            label: String::new(),
            kind,
            value: Secret::default(),
        };
        let field = FieldEditor::new(field, false, window, cx);
        if let Label::Own(label) = &field.label {
            label.update(cx, |label, cx| label.focus(window, cx));
        }
        if let Some(editor) = self.editor_mut() {
            editor.fields.push(field);
            cx.notify();
        }
    }

    pub fn kind_choice(&self, editor: &Editor, cx: &mut Context<Self>) -> impl IntoElement {
        let kinds = |title: &'static str, kinds: &[EntryKind]| {
            let buttons: Vec<Button> = kinds
                .iter()
                .map(|kind| {
                    let kind = *kind;
                    let button = Button::new(SharedString::from(format!("kind-{}", kind.label())))
                        .icon(icon(kind))
                        .label(kind.label());
                    choice(button, editor.kind() == kind, cx).on_click(
                        cx.listener(move |this, _, window, cx| this.change_kind(kind, window, cx)),
                    )
                })
                .collect();
            v_flex()
                .w_full()
                .gap_1()
                .child(hint(title, cx))
                .child(h_flex().w_full().flex_wrap().gap_2().children(buttons))
        };
        v_flex()
            .w_full()
            .gap_3()
            .child(kinds("Everyday", &EVERYDAY))
            .child(kinds("For developers", &DEVELOPER))
    }

    pub fn field_inputs(&self, editor: &Editor, cx: &mut Context<Self>) -> impl IntoElement {
        let fields: Vec<AnyElement> = editor
            .fields
            .iter()
            .enumerate()
            .map(|(index, field)| self.field_input(index, field, editor.kind(), cx))
            .collect();
        let add = |id: &'static str, label: &'static str, kind: FieldKind| {
            Button::new(id)
                .outline()
                .icon(IconName::Plus)
                .label(label)
                .on_click(cx.listener(move |this, _, window, cx| this.add_field(kind, window, cx)))
        };
        v_flex().w_full().gap_4().children(fields).child(
            v_flex()
                .w_full()
                .gap_1()
                .child(hint("Another field", cx))
                .child(
                    row()
                        .child(add("add-text", "Text", FieldKind::Text))
                        .child(add("add-hidden", "Hidden", FieldKind::Hidden))
                        .child(add("add-block", "Several lines", FieldKind::Block)),
                ),
        )
    }

    fn field_input(
        &self,
        index: usize,
        field: &FieldEditor,
        kind: EntryKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name: SharedString = match &field.label {
            Label::Suggested(label) => label.clone().into(),
            Label::Own(_) => "Value".into(),
        };
        let label = match &field.label {
            Label::Suggested(label) => hint(label.clone(), cx).into_any_element(),
            Label::Own(input) => row()
                .w_full()
                .child(
                    div().flex_1().child(
                        Input::new(input)
                            .id(("field-label", index))
                            .aria_label("Name of the field"),
                    ),
                )
                .child(
                    Button::new(("remove-field", index))
                        .ghost()
                        .icon(IconName::Trash)
                        .accessibility_label("Remove field")
                        .tooltip("Remove field")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(editor) = this.editor_mut()
                                && index < editor.fields.len()
                            {
                                editor.fields.remove(index);
                                cx.notify();
                            }
                        })),
                )
                .into_any_element(),
        };
        let value = match &field.value {
            Value::Line(input) => Input::new(input)
                .id(("field", index))
                .aria_label(name)
                .when(field.kind == FieldKind::Hidden, |input| input.mask_toggle())
                .into_any_element(),
            Value::Block(input) if field.shown => div()
                .w_full()
                .when(kind != EntryKind::Note, |text| text.font_family("Consolas"))
                .child(Textarea::new(input).aria_label(name))
                .into_any_element(),
            Value::Block(_) => row()
                .w_full()
                .justify_between()
                .child(format!("Hidden, {}", line_count(&field.read(cx).value)))
                .child(
                    Button::new(("show-field", index))
                        .outline()
                        .icon(IconName::Eye)
                        .label("Show and edit")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(field) = this
                                .editor_mut()
                                .and_then(|editor| editor.fields.get_mut(index))
                            {
                                field.shown = true;
                                cx.notify();
                            }
                        })),
                )
                .into_any_element(),
        };
        v_flex()
            .w_full()
            .gap_1()
            .child(label)
            .child(value)
            .into_any_element()
    }

    pub fn no_secrets(&self, cx: &mut Context<Self>) -> impl IntoElement {
        centered(
            welcome(
                IconName::Braces,
                "No secrets yet",
                "For cards, Wi-Fi passwords, ID documents and notes, and for API keys, SSH keys, .env files and whatever else a project needs.",
                cx,
            )
            .child(
                action_tile(
                    "new-entry",
                    IconName::Plus,
                    "Add secret",
                    "Encrypted just like your passwords",
                    true,
                    cx,
                )
                .on_click(cx.listener(|this, _, window, cx| this.new_entry(window, cx))),
            ),
        )
    }
}
