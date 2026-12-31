use std::time::Duration;

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Icon, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    prelude::*,
    *,
};
use vault_core::{Entry, EntryId, FieldKind, Secret, VaultData, import::site, unix_now};

use crate::{
    app::{Main, PassLocker, Screen},
    assets::LOGO,
    entries::{Picture, in_sentence},
    panels::{segments, setting},
    platform,
    typing::{self, Foreground},
    widgets::{error_line, hint, row, text_input},
};

actions!(
    quick_search,
    [
        Previous,
        Next,
        CopyMain,
        CopyUsername,
        CopyCode,
        TypeIn,
        Dismiss
    ]
);

const KEYS: &str = "QuickSearch > Input";
const WIDTH: Pixels = px(660.);
const BAR: Pixels = px(60.);
const ROW: Pixels = px(52.);
const FOOTER: Pixels = px(36.);
const LIST_PADDING: Pixels = px(8.);
const BORDER: Pixels = px(1.);
const MOST_ROWS: usize = 6;
const ELSEWHERE: u8 = 4;
const FROM_TOP: f32 = 0.24;
const RECENT_KEPT: usize = 5;
const SHOW_RESULT_FOR: Duration = Duration::from_millis(1400);
const SHOW_PROBLEM_FOR: Duration = Duration::from_millis(3500);
const TYPE_IN: &str = "ctrl-shift-enter";

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", Previous, Some(KEYS)),
        KeyBinding::new("down", Next, Some(KEYS)),
        KeyBinding::new("shift-tab", Previous, Some(KEYS)),
        KeyBinding::new("tab", Next, Some(KEYS)),
        KeyBinding::new("enter", CopyMain, Some(KEYS)),
        KeyBinding::new("ctrl-enter", CopyUsername, Some(KEYS)),
        KeyBinding::new("shift-enter", CopyCode, Some(KEYS)),
        KeyBinding::new(TYPE_IN, TypeIn, Some(KEYS)),
        KeyBinding::new("escape", Dismiss, Some(KEYS)),
    ]);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    CtrlShift,
    CtrlAlt,
    AltShift,
}

impl Shortcut {
    pub const ALL: [Self; 3] = [Self::CtrlShift, Self::CtrlAlt, Self::AltShift];
    const OFF: &str = "off";

    pub fn label(self) -> &'static str {
        match self {
            Self::CtrlShift => "Ctrl+Shift+Space",
            Self::CtrlAlt => "Ctrl+Alt+Space",
            Self::AltShift => "Alt+Shift+Space",
        }
    }

    pub fn to_note(shortcut: Option<Self>) -> &'static str {
        shortcut.map_or(Self::OFF, Self::label)
    }

    pub fn from_note(note: Option<&str>) -> Option<Self> {
        let note = note.map(str::trim);
        if note == Some(Self::OFF) {
            return None;
        }
        let known = Self::ALL
            .into_iter()
            .find(|shortcut| note == Some(shortcut.label()));
        Some(known.unwrap_or(Self::CtrlShift))
    }
}

#[derive(Default)]
pub struct QuickSearch {
    window: Option<AnyWindowHandle>,
    opening: bool,
    return_to: Option<Foreground>,
    recent: Vec<EntryId>,
    pub after_unlock: bool,
}

impl QuickSearch {
    fn remember(&mut self, id: EntryId) {
        self.recent.retain(|known| *known != id);
        self.recent.insert(0, id);
        self.recent.truncate(RECENT_KEPT);
    }
}

impl PassLocker {
    pub fn toggle_quick_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.quick.opening {
            return;
        }
        if self.close_quick_search(cx) {
            self.return_to_previous(cx);
            return;
        }
        self.quick.return_to = Foreground::current();
        match self.screen {
            Screen::Main(_) => self.open_quick_search(cx),
            _ => {
                self.show_window(window, cx);
                self.quick.after_unlock = matches!(self.screen, Screen::Unlock(_));
            }
        }
    }

    pub fn close_quick_search(&mut self, cx: &mut App) -> bool {
        self.quick.window.take().is_some_and(|quick| {
            quick
                .update(cx, |_, window, _| window.remove_window())
                .is_ok()
        })
    }

    pub fn quick_search_setting(&self, cx: &mut Context<Self>) -> Div {
        let choices = Shortcut::ALL.map(Some).into_iter().chain([None]);
        let taken = (self.shortcut_taken).then(|| {
            "Another program already uses this shortcut. Choose a different one.".to_owned()
        });
        let choices = choices.enumerate().map(|(index, option)| {
            let button = Button::new(("quick-shortcut", index))
                .label(option.map_or("Off", Shortcut::label))
                .px_1()
                .on_click(
                    cx.listener(move |this, _, window, cx| this.set_shortcut(option, window, cx)),
                );
            (button, option == self.shortcut)
        });
        let choices: Vec<_> = choices.collect();
        v_flex()
            .gap_3()
            .child(setting(
                IconName::Search,
                "Quick search",
                "Press it anywhere in Windows, type a few letters and press Enter to copy the password.",
                None,
                cx,
            ))
            .child(segments(choices, cx))
            .children(error_line(&taken, cx))
    }

    fn return_to_previous(&mut self, cx: &App) {
        if let Some(previous) = self.quick.return_to.take() {
            cx.foreground_executor()
                .spawn(async move { previous.activate() })
                .detach();
        }
    }

    pub fn open_quick_search(&mut self, cx: &mut Context<Self>) {
        let Screen::Main(main) = &self.screen else {
            return;
        };
        let block_capture = !main.vault.data.allow_screenshots;
        let rows = find(&main.vault.data, "", &self.quick.recent).len();
        self.note_activity();
        let display = DisplayId::from(platform::display_with_mouse());
        let screen = cx
            .displays()
            .into_iter()
            .find(|screen| screen.id() == display)
            .or_else(|| cx.primary_display());
        let screen_id = screen.as_ref().map(|screen| screen.id());
        let height = height(rows, false);
        let bounds = screen.map(|screen| {
            let area = screen.visible_bounds();
            let left = area.left() + (area.size.width - WIDTH) / 2.;
            let top = area.top() + area.size.height * FROM_TOP;
            WindowBounds::Windowed(Bounds::new(point(left, top), size(WIDTH, height)))
        });
        let options = WindowOptions {
            window_bounds: bounds,
            titlebar: None,
            kind: WindowKind::PopUp,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            display_id: screen_id,
            ..Default::default()
        };
        self.quick.opening = true;
        let app = cx.entity();
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            window.set_window_title("PassLocker quick search");
            let _ = platform::set_capture_blocked(&*window, block_capture);
            cx.new(|cx| Quick::new(app, window, cx))
        });
        cx.spawn(async move |this, cx| {
            let opened = opened.await;
            this.update(cx, |this, cx| {
                this.quick.opening = false;
                let Ok((window, _)) = opened else { return };
                this.quick.window = Some(window);
                if this.main().is_none() {
                    this.close_quick_search(cx);
                    return;
                }
                window
                    .update(cx, |_, window, _| window.activate_window())
                    .ok();
            })
            .ok();
        })
        .detach();
    }
}

enum Outcome {
    Typing,
    Done(String, &'static str),
    Failed(String),
}

struct Hit {
    id: EntryId,
    title: String,
    favorite: bool,
    subtitle: String,
    profiles: String,
    picture: Picture,
    actions: Vec<(&'static str, String)>,
    can_be_typed: bool,
}

impl Hit {
    fn new(main: &Main, id: EntryId) -> Option<Self> {
        let entry = main.vault.data.get(id)?;
        let mut actions: Vec<(&str, String)> = Vec::new();
        for (key, part) in KEY_HINTS {
            if let Some((label, _)) = part.of(entry) {
                let label = in_sentence(&label);
                if !actions.iter().any(|(_, known)| *known == label) {
                    actions.push((key, label));
                }
            }
        }
        Some(Self {
            id,
            title: entry.title.clone(),
            favorite: entry.favorite,
            subtitle: subtitle(entry),
            profiles: profiles(entry),
            picture: Picture::of(main, entry),
            actions,
            can_be_typed: !typed_parts(entry).is_empty(),
        })
    }
}

struct Quick {
    app: Entity<PassLocker>,
    input: Entity<InputState>,
    hits: Vec<Hit>,
    selected: usize,
    outcome: Option<Outcome>,
    was_active: bool,
    _subscriptions: [Subscription; 2],
}

impl Quick {
    fn new(app: Entity<PassLocker>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = text_input("Search PassLocker", "", window, cx);
        let typed = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Change) {
                this.search(window, cx);
            }
        });
        let active = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.was_active = true;
            } else if this.was_active && this.outcome.is_none() {
                this.close(false, window, cx);
            }
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        let mut quick = Self {
            app,
            input,
            hits: Vec::new(),
            selected: 0,
            outcome: None,
            was_active: false,
            _subscriptions: [typed, active],
        };
        quick.search(window, cx);
        quick
    }

    fn search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.input.read(cx).value();
        let app = self.app.read(cx);
        self.hits = match &app.screen {
            Screen::Main(main) => find(&main.vault.data, &query, &app.quick.recent)
                .into_iter()
                .filter_map(|id| Hit::new(main, id))
                .collect(),
            _ => Vec::new(),
        };
        tell_apart(&mut self.hits);
        self.selected = 0;
        self.app.update(cx, |app, _| app.note_activity());
        self.fit(window, cx);
        cx.notify();
    }

    fn is_searching(&self, cx: &App) -> bool {
        !self.input.read(cx).value().trim().is_empty()
    }

    fn fit(&self, window: &mut Window, cx: &App) {
        let height = if self.outcome.is_some() {
            BAR + BORDER * 2.
        } else {
            height(self.hits.len(), self.is_searching(cx))
        };
        if window.viewport_size().height != height {
            window.resize(size(WIDTH, height));
        }
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        if !self.hits.is_empty() {
            let count = self.hits.len() as isize;
            self.selected = (self.selected as isize + by).rem_euclid(count) as usize;
            self.app.update(cx, |app, _| app.note_activity());
            cx.notify();
        }
    }

    fn copy(&mut self, part: Part, window: &mut Window, cx: &mut Context<Self>) {
        if self.outcome.is_some() {
            return;
        }
        let Some(id) = self.hits.get(self.selected).map(|hit| hit.id) else {
            return;
        };
        let Screen::Main(main) = &self.app.read(cx).screen else {
            return;
        };
        let Some((label, value)) = main.vault.data.get(id).and_then(|entry| part.of(entry)) else {
            return;
        };
        let copied = self.app.update(cx, |app, _| {
            app.note_activity();
            app.quick.remember(id);
            app.copy_quietly(value.expose())
        });
        self.app.update(cx, |app, cx| app.return_to_previous(cx));
        let outcome = match copied {
            Ok(()) => Outcome::Done(format!("{label} copied"), "Cleared in 30 seconds"),
            Err(error) => Outcome::Failed(format!("Copying failed: {}", error.message())),
        };
        self.finish(outcome, window, cx);
    }

    fn type_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.outcome.is_some() {
            return;
        }
        let Some(id) = self.hits.get(self.selected).map(|hit| hit.id) else {
            return;
        };
        let Screen::Main(main) = &self.app.read(cx).screen else {
            return;
        };
        let entry = main.vault.data.get(id);
        let has_password = entry.is_some_and(|entry| !entry.password.is_empty());
        let parts = entry.map(typed_parts).unwrap_or_default();
        if parts.is_empty() {
            return;
        }
        let target = self.app.update(cx, |app, _| {
            app.note_activity();
            app.quick.remember(id);
            app.quick.return_to.take()
        });
        let Some(target) = target else {
            let problem = "Open the quick search from the program you want to type into";
            self.finish(Outcome::Failed(problem.into()), window, cx);
            return;
        };
        self.outcome = Some(Outcome::Typing);
        self.fit(window, cx);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let typed = cx
                .background_spawn(async move { typing::type_into(target, &parts) })
                .await;
            this.update_in(cx, |this, window, cx| {
                let copied = typed.is_ok()
                    && has_password
                    && this.app.update(cx, |app, _| app.copy_next_code(id));
                let outcome = match typed {
                    Ok(()) if copied => {
                        Outcome::Done("Typed in".into(), "Press Enter, then Ctrl+V for the code")
                    }
                    Ok(()) => Outcome::Done("Typed in".into(), "Check it, then press Enter"),
                    Err(problem) => Outcome::Failed(problem.into()),
                };
                this.finish(outcome, window, cx);
            })
            .ok();
        })
        .detach();
    }

    fn finish(&mut self, outcome: Outcome, window: &mut Window, cx: &mut Context<Self>) {
        let show_for = match outcome {
            Outcome::Failed(_) => SHOW_PROBLEM_FOR,
            Outcome::Typing | Outcome::Done(..) => SHOW_RESULT_FOR,
        };
        self.outcome = Some(outcome);
        self.fit(window, cx);
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(show_for).await;
            this.update_in(cx, |this, window, cx| this.close(false, window, cx))
                .ok();
        })
        .detach();
        cx.notify();
    }

    fn close(&mut self, go_back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let this = window.window_handle();
        self.app.update(cx, |app, cx| {
            app.quick.window.take_if(|open| *open == this);
            if go_back {
                app.return_to_previous(cx);
            }
        });
        window.remove_window();
    }

    fn hit(&self, index: usize, hit: &Hit, cx: &mut Context<Self>) -> Stateful<Div> {
        let selected = index == self.selected;
        let action = hit
            .actions
            .first()
            .filter(|_| selected)
            .map(|(_, label)| hint(format!("Copy {label}"), cx).flex_none());
        row()
            .id(("quick-hit", index))
            .role(Role::ListItem)
            .aria_label(hit.title.clone())
            .w_full()
            .h(ROW)
            .flex_none()
            .px_3()
            .gap_3()
            .rounded_lg()
            .cursor_pointer()
            .when(selected, |row| row.bg(cx.theme().list_active))
            .child(hit.picture.tile(&hit.title, cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        h_flex()
                            .gap_1()
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(hit.title.clone()),
                            )
                            .when(hit.favorite, |title| {
                                title.child(
                                    Icon::new(IconName::StarFill)
                                        .size(px(12.))
                                        .flex_none()
                                        .text_color(cx.theme().warning),
                                )
                            }),
                    )
                    .child(hint(hit.subtitle.clone(), cx).truncate()),
            )
            .children(action)
            .children((selected && hit.can_be_typed).then(|| self.type_button(cx)))
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.selected != index {
                    this.selected = index;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.selected = index;
                this.copy(Part::Main, window, cx);
            }))
    }

    fn type_button(&self, cx: &mut Context<Self>) -> Button {
        Button::new("quick-type")
            .ghost()
            .small()
            .icon(IconName::Keyboard)
            .accessibility_label("Type in")
            .tooltip("Type it into the program behind")
            .on_click(cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                this.type_in(window, cx);
            }))
    }

    fn footer(&self, cx: &App) -> Div {
        let selected = self.hits.get(self.selected);
        let actions = selected.map(|hit| &hit.actions);
        let can_be_typed = selected.is_some_and(|hit| hit.can_be_typed);
        let known = actions
            .into_iter()
            .flatten()
            .map(|(key, label)| key_hint(key, label.clone(), cx));
        h_flex()
            .h(FOOTER)
            .w_full()
            .flex_none()
            .px_5()
            .gap_4()
            .border_t_1()
            .border_color(cx.theme().border)
            .children(known)
            .when(can_be_typed, |footer| {
                footer.child(key_hint("Ctrl+Shift+Enter", "type in".into(), cx))
            })
            .when(self.hits.is_empty() && !self.is_searching(cx), |footer| {
                footer.child(hint("Type to find a password or secret", cx).text_xs())
            })
            .child(div().flex_1())
            .child(key_hint("Esc", "close".into(), cx))
    }

    fn result(&self, outcome: &Outcome, cx: &App) -> impl IntoElement + use<> {
        let (icon, color, text, note) = match outcome {
            Outcome::Typing => (
                IconName::Keyboard,
                cx.theme().link,
                "Typing …",
                "Do not switch windows",
            ),
            Outcome::Done(text, note) => (
                IconName::CircleCheck,
                cx.theme().success,
                text.as_str(),
                *note,
            ),
            Outcome::Failed(text) => (IconName::CircleX, cx.theme().danger, text.as_str(), ""),
        };
        h_flex()
            .id("quick-copied")
            .size_full()
            .px_5()
            .gap_3()
            .child(Icon::new(icon).size_5().text_color(color))
            .child(
                div()
                    .flex_1()
                    .font_weight(FontWeight::MEDIUM)
                    .child(text.to_owned()),
            )
            .child(hint(note, cx))
    }
}

impl Render for Quick {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let base = v_flex()
            .id("quick-search")
            .key_context("QuickSearch")
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .border_1()
            .border_color(cx.theme().border);
        if let Some(outcome) = &self.outcome {
            return base.child(self.result(outcome, cx));
        }
        let hits: Vec<_> = self
            .hits
            .iter()
            .enumerate()
            .map(|(index, hit)| self.hit(index, hit, cx))
            .collect();
        let nothing = hits.is_empty() && self.is_searching(cx);
        let list = v_flex()
            .id("quick-hits")
            .role(Role::List)
            .w_full()
            .flex_1()
            .min_h_0()
            .p(LIST_PADDING)
            .children(hits)
            .when(nothing, |list| {
                list.child(h_flex().h(ROW).px_3().child(hint("Nothing found", cx)))
            });
        let bar = h_flex()
            .h(BAR)
            .w_full()
            .flex_none()
            .px_5()
            .gap_3()
            .child(
                Icon::empty()
                    .path(LOGO)
                    .size_6()
                    .flex_none()
                    .text_color(rgb(0x7DAEFF)),
            )
            .child(
                Input::new(&self.input)
                    .id("quick-input")
                    .aria_label("Search PassLocker")
                    .appearance(false)
                    .large()
                    .px_0(),
            );
        base.on_action(cx.listener(|this, _: &Previous, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &Next, _, cx| this.step(1, cx)))
            .on_action(
                cx.listener(|this, _: &CopyMain, window, cx| this.copy(Part::Main, window, cx)),
            )
            .on_action(cx.listener(|this, _: &CopyUsername, window, cx| {
                this.copy(Part::Username, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &CopyCode, window, cx| this.copy(Part::Code, window, cx)),
            )
            .on_action(cx.listener(|this, _: &TypeIn, window, cx| this.type_in(window, cx)))
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| this.close(true, window, cx)))
            .child(bar)
            .when(nothing || !self.hits.is_empty(), |base| {
                base.child(list.border_t_1().border_color(cx.theme().border))
            })
            .child(self.footer(cx))
    }
}

const KEY_HINTS: [(&str, Part); 3] = [
    ("Enter", Part::Main),
    ("Ctrl+Enter", Part::Username),
    ("Shift+Enter", Part::Code),
];

#[derive(Clone, Copy)]
enum Part {
    Main,
    Username,
    Code,
}

impl Part {
    fn of(self, entry: &Entry) -> Option<(String, Secret)> {
        match self {
            Self::Main if !entry.password.is_empty() => {
                Some(("Password".into(), entry.password.clone()))
            }
            Self::Main => main_field(entry)
                .or_else(|| Self::Code.of(entry))
                .or_else(|| Self::Username.of(entry)),
            Self::Username => (!entry.username.is_empty())
                .then(|| ("Username".into(), Secret::new(entry.username.as_str()))),
            Self::Code => {
                let code = entry.otp.as_ref()?.code_at(unix_now()).ok()?;
                Some(("One-time code".into(), code))
            }
        }
    }
}

fn typed_parts(entry: &Entry) -> Vec<Secret> {
    if entry.is_secret() || entry.is_code_only() {
        let is_line = |value: &Secret| value.expose().trim_end().lines().count() == 1;
        let main = Part::Main.of(entry).map(|(_, value)| value);
        return main.filter(is_line).into_iter().collect();
    }
    let username = Secret::new(entry.username.as_str());
    [username, entry.password.clone()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect()
}

fn main_field(entry: &Entry) -> Option<(String, Secret)> {
    let filled = || entry.fields.iter().filter(|field| !field.value.is_empty());
    let field = filled()
        .find(|field| field.kind != FieldKind::Text)
        .or_else(|| filled().next())?;
    Some((field.label.clone(), field.value.clone()))
}

fn subtitle(entry: &Entry) -> String {
    let kind = match entry {
        _ if entry.is_secret() => entry.kind.label(),
        _ if entry.is_code_only() => "One-time code",
        _ => "",
    };
    let parts = [kind, &entry.username, &entry.group, &entry.environment];
    let known: Vec<&str> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    if known.is_empty() {
        entry.url.clone()
    } else {
        known.join(" · ")
    }
}

fn profiles(entry: &Entry) -> String {
    let names: Vec<String> = entry
        .sources
        .iter()
        .map(|source| format!("{} – {}", source.browser, source.name))
        .collect();
    names.join(", ")
}

fn tell_apart(hits: &mut [Hit]) {
    let same = |a: &Hit, b: &Hit| a.title == b.title && a.subtitle == b.subtitle;
    let unclear: Vec<bool> = hits
        .iter()
        .map(|hit| hits.iter().filter(|other| same(hit, other)).count() > 1)
        .collect();
    for (hit, unclear) in hits.iter_mut().zip(unclear) {
        if unclear && !hit.profiles.is_empty() {
            hit.subtitle = format!("{} · {}", hit.subtitle, hit.profiles);
        }
    }
}

fn find(data: &VaultData, query: &str, recent: &[EntryId]) -> Vec<EntryId> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        let exists = |id: &&EntryId| {
            data.get(**id)
                .is_some_and(|entry| entry.deleted_at.is_none())
        };
        let favorites = data.active().filter(|entry| entry.favorite);
        let mut favorites: Vec<&Entry> = favorites.collect();
        favorites.sort_by_cached_key(|entry| entry.title.to_lowercase());
        let favorites: Vec<EntryId> = favorites.iter().map(|entry| entry.id).collect();
        let recent = recent.iter().filter(exists).copied();
        let others = recent.filter(|id| !favorites.contains(id));
        let shown = favorites.iter().copied().chain(others);
        return shown.take(MOST_ROWS).collect();
    }
    let mut hits = data.search(&query, false);
    hits.retain(|entry| Part::Main.of(entry).is_some());
    hits.sort_by_cached_key(|entry| {
        let title = distance(&entry.title.to_lowercase(), &query);
        let near = title.min(distance(&site(&entry.url), &query));
        (near == ELSEWHERE, entry.is_code_only(), near)
    });
    if let Some(code) = hits.iter().position(|entry| entry.is_code_only())
        && code >= MOST_ROWS
    {
        hits.swap(MOST_ROWS - 1, code);
    }
    hits.iter().take(MOST_ROWS).map(|entry| entry.id).collect()
}

fn distance(name: &str, query: &str) -> u8 {
    let mut words = name.split(|letter: char| !letter.is_alphanumeric());
    match () {
        () if name == query => 0,
        () if name.starts_with(query) => 1,
        () if words.any(|word| word.starts_with(query)) => 2,
        () if name.contains(query) => 3,
        () => ELSEWHERE,
    }
}

fn height(rows: usize, searching: bool) -> Pixels {
    let rows = if searching { rows.max(1) } else { rows };
    let list = if rows == 0 {
        px(0.)
    } else {
        ROW * rows as f32 + LIST_PADDING * 2. + BORDER
    };
    BAR + list + FOOTER + BORDER * 2.
}

fn key_hint(key: &'static str, action: String, cx: &App) -> Div {
    h_flex()
        .gap_1p5()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(
            div()
                .px_1p5()
                .rounded_sm()
                .bg(cx.theme().secondary)
                .text_color(cx.theme().secondary_foreground)
                .child(key),
        )
        .child(action)
}

#[cfg(test)]
mod tests {
    use vault_core::{Entry, EntryKind, Field, FieldKind, VaultData, otp::OtpConfig};

    use super::{MOST_ROWS, Part, Shortcut, find, subtitle, typed_parts};

    fn login(title: &str, username: &str, password: &str) -> Entry {
        let mut entry = Entry::new(title, 1).unwrap();
        entry.username = username.into();
        entry.password = password.into();
        entry
    }

    fn data(entries: &[Entry]) -> VaultData {
        let mut data = VaultData::default();
        for entry in entries {
            data.upsert(entry.clone(), 1);
        }
        data
    }

    #[test]
    fn the_closest_title_comes_first() {
        let titles = [
            "A team chat",
            "Mysteam",
            "Steam",
            "Steam Guard",
            "The steam page",
        ];
        let mut entries: Vec<Entry> = titles.map(|title| login(title, "", "x")).into();
        entries.push(login("Backup", "steam@example.com", "x"));
        entries.push(login("Steam without a password", "", ""));
        let data = data(&entries);
        let found: Vec<&str> = find(&data, " STEAM ", &[])
            .into_iter()
            .map(|id| data.get(id).unwrap().title.as_str())
            .collect();
        assert_eq!(
            found,
            [
                "Steam",
                "Steam Guard",
                "The steam page",
                "Mysteam",
                "Backup"
            ]
        );
        assert!(find(&data, "zzz", &[]).is_empty());

        let many: Vec<Entry> = (0..9)
            .map(|n| login(&format!("Site {n}"), "", "x"))
            .collect();
        assert_eq!(find(&self::data(&many), "site", &[]).len(), MOST_ROWS);
    }

    #[test]
    fn passwords_come_before_separate_codes() {
        let mut code = login("GitHub", "anna", "");
        code.otp = Some(OtpConfig::from_base32("JBSWY3DPEHPK3PXP").unwrap());
        assert_eq!(subtitle(&code), "One-time code · anna");
        let mut work = login("Work", "anna", "x");
        work.url = "https://www.github.com/login".into();
        let mut entries = vec![
            code,
            login("Elsewhere", "github@example.com", "x"),
            login("My GitHub", "", "x"),
            work,
        ];
        let titles = |entries: &[Entry]| -> Vec<String> {
            let data = data(entries);
            let found = find(&data, "github", &[]).into_iter();
            found
                .map(|id| data.get(id).unwrap().title.clone())
                .collect()
        };
        assert_eq!(
            titles(&entries),
            ["Work", "My GitHub", "GitHub", "Elsewhere"]
        );
        entries.extend((0..9).map(|n| login(&format!("GitHub {n}"), "", "x")));
        let crowded = titles(&entries);
        assert_eq!(crowded.len(), MOST_ROWS);
        assert_eq!(crowded.last().unwrap(), "GitHub");
    }

    #[test]
    fn an_empty_search_shows_what_was_used_last() {
        let entries = ["One", "Two", "Three"].map(|title| login(title, "", "x"));
        let [one, two, three] = entries.each_ref().map(|entry| entry.id);
        let mut data = data(&entries);
        assert!(find(&data, "", &[]).is_empty());
        data.move_to_trash(two, 2).unwrap();
        assert_eq!(find(&data, " ", &[three, two, one]), [three, one]);
        data.set_favorite(one, true).unwrap();
        assert_eq!(find(&data, "", &[]), [one]);
        assert_eq!(find(&data, "", &[three, one]), [one, three]);
    }

    #[test]
    fn enter_copies_what_matters_most() {
        let copied = |entry: &Entry| {
            Part::Main
                .of(entry)
                .map(|(label, value)| (label, value.expose().to_owned()))
        };
        let found = |label: &str, value: &str| Some((label.to_owned(), value.to_owned()));
        assert_eq!(copied(&login("A", "anna", "pw")), found("Password", "pw"));
        assert_eq!(copied(&login("A", "anna", "")), found("Username", "anna"));
        assert_eq!(copied(&login("A", "", "")), None);

        let mut key = login("Deploy", "", "");
        key.kind = EntryKind::OauthClient;
        key.group = "GitHub".into();
        key.fields = [
            ("Client ID", FieldKind::Text, "id"),
            ("Client secret", FieldKind::Hidden, "hush"),
        ]
        .map(|(label, kind, value)| Field {
            label: label.into(),
            kind,
            value: value.into(),
        })
        .into();
        assert_eq!(copied(&key), found("Client secret", "hush"));
        assert_eq!(subtitle(&key), "OAuth client · GitHub");
        key.fields[1].value = "".into();
        assert_eq!(copied(&key), found("Client ID", "id"));
    }

    #[test]
    fn only_single_lines_are_typed() {
        let typed = |entry: &Entry| -> Vec<String> {
            let parts = typed_parts(entry).into_iter();
            parts.map(|part| part.expose().to_owned()).collect()
        };
        assert_eq!(typed(&login("A", "anna", "pw")), ["anna", "pw"]);
        assert_eq!(typed(&login("A", "", "pw")), ["pw"]);
        assert!(typed(&login("A", "", "")).is_empty());
        let mut code = login("A", "anna", "");
        code.otp = Some(OtpConfig::from_base32("JBSWY3DPEHPK3PXP").unwrap());
        assert_eq!(typed(&code)[0].len(), 6);
        let mut note = login("Note", "", "");
        note.kind = EntryKind::Note;
        note.fields = vec![Field {
            label: "Text".into(),
            kind: FieldKind::Block,
            value: "one\ntwo".into(),
        }];
        assert!(typed(&note).is_empty());
        note.fields[0].value = "one\n".into();
        assert_eq!(typed(&note), ["one\n"]);
    }

    #[test]
    fn the_shortcut_survives_a_restart() {
        for shortcut in Shortcut::ALL.map(Some).into_iter().chain([None]) {
            let note = Shortcut::to_note(shortcut);
            assert_eq!(Shortcut::from_note(Some(note)), shortcut);
        }
        for unknown in [None, Some(""), Some("F1")] {
            assert_eq!(Shortcut::from_note(unknown), Some(Shortcut::CtrlShift));
        }
    }
}
