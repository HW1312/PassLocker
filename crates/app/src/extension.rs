use std::{
    cell::Cell,
    collections::{BTreeMap, HashSet},
    ffi::OsString,
    io,
    os::windows::process::CommandExt,
    path::Path,
    process::{Command, ExitCode, Stdio},
    rc::Rc,
    sync::mpsc,
    time::{Duration, Instant},
};

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Icon, WindowExt,
        button::{Button, ButtonVariant},
        checkbox::Checkbox,
        notification::Notification,
        switch::Switch,
        v_flex,
    },
    prelude::*,
    *,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use vault_core::{
    CardPart, Entry, EntryId, Novelty, Secret, SubmittedLogin, VaultData, Website, card, unix_now,
};
use windows::Win32::System::Threading::{CREATE_BREAKAWAY_FROM_JOB, PROCESS_CREATION_FLAGS};

use crate::{
    app::{Main, PassLocker, in_main_window},
    browsers,
    panels::{rows, section, setting},
    pipe,
    platform::{self, Program},
    tray,
    typing::Foreground,
    update::Version,
    widgets::{hint, row},
};

const EXTENSION: &str = "chrome-extension://kahpjfnhgneofpgjlnpficcgdgefcncd/";
const STORE: &str =
    "https://chromewebstore.google.com/detail/passlocker/kahpjfnhgneofpgjlnpficcgdgefcncd";
const HOST: &str = "com.hw1312.passlocker";
const MANIFEST: &str = "browser-extension.json";
const NEEDED: Version = Version([1, 2, 0]);
const WAIT_FOR_IT: &str = "Filling in still works, new features may not. Your browser updates it by itself. If the Chrome Web Store does not have the new version yet, Google is still reviewing it, so just wait a few days.";
pub const FROM_BROWSER: &str = "--from-browser";
const RETURN_WITHIN: Duration = Duration::from_secs(180);
const REPLY_LIMIT: Duration = Duration::from_secs(5);

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Message {
    Open,
    Find {
        url: String,
        #[serde(default)]
        quiet: bool,
        #[serde(default)]
        cards: bool,
    },
    Fill {
        url: String,
        id: EntryId,
        fields: Vec<Part>,
    },
    Copy {
        url: String,
        id: EntryId,
        field: Part,
    },
    Check(Submitted),
    Save {
        #[serde(flatten)]
        login: Submitted,
        #[serde(default)]
        replace: Option<EntryId>,
    },
    NeverSave {
        url: String,
    },
    Generate {
        url: String,
        #[serde(default)]
        longest: Option<usize>,
    },
}

impl Message {
    fn is_quiet(&self) -> bool {
        matches!(self, Self::Find { quiet: true, .. } | Self::Check(_))
    }
}

#[derive(Deserialize)]
struct Sender {
    #[serde(default)]
    version: Option<String>,
}

fn sent_version(message: &str) -> Option<Version> {
    let sender: Sender = serde_json::from_str(message).ok()?;
    sender.version?.parse().ok()
}

#[derive(Deserialize)]
struct Submitted {
    url: String,
    username: String,
    password: Secret,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum LoginPart {
    Username,
    Password,
    Code,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(untagged)]
enum Part {
    Login(LoginPart),
    Card(CardPart),
}

impl Submitted {
    fn on<'a>(&'a self, website: &'a Website) -> SubmittedLogin<'a> {
        SubmittedLogin {
            website,
            username: self.username.trim(),
            password: &self.password,
        }
    }
}

impl Part {
    fn label(self) -> &'static str {
        match self {
            Self::Login(LoginPart::Username) => "Username",
            Self::Login(LoginPart::Password) => "Password",
            Self::Login(LoginPart::Code) => "Code",
            Self::Card(CardPart::CardName) => "Name on the card",
            Self::Card(CardPart::CardNumber) => "Card number",
            Self::Card(CardPart::CardMonth | CardPart::CardYear) => "Date",
            Self::Card(CardPart::CardCode) => "Security code",
        }
    }

    fn of(self, entry: &Entry) -> Option<Secret> {
        let value = match self {
            Self::Card(part) => return part.of(entry),
            Self::Login(_) if entry.is_secret() => return None,
            Self::Login(LoginPart::Username) => Secret::new(entry.username.as_str()),
            Self::Login(LoginPart::Password) => entry.password.clone(),
            Self::Login(LoginPart::Code) => entry.otp.as_ref()?.code_at(unix_now()).ok()?,
        };
        (!value.is_empty()).then_some(value)
    }
}

#[derive(Serialize)]
struct Login {
    id: EntryId,
    title: String,
    username: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    detail: String,
    fields: Vec<Part>,
}

impl Login {
    fn of(entry: &Entry) -> Self {
        let parts = [LoginPart::Username, LoginPart::Password, LoginPart::Code].map(Part::Login);
        let parts = parts.into_iter().chain(CardPart::ALL.map(Part::Card));
        Self {
            id: entry.id,
            title: entry.title.clone(),
            username: entry.username.clone(),
            detail: card::summary(entry),
            fields: parts.filter(|part| part.of(entry).is_some()).collect(),
        }
    }
}

fn offered<'a>(data: &'a VaultData, website: &Website, id: EntryId) -> Option<&'a Entry> {
    let cards = cards_for(data, website);
    let mut offered = data.logins_for(website).into_iter().chain(cards);
    offered.find(|entry| entry.id == id)
}

fn cards_for<'a>(data: &'a VaultData, website: &Website) -> Vec<&'a Entry> {
    if website.is_encrypted() {
        data.cards()
    } else {
        Vec::new()
    }
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum Answer {
    Opened,
    NotRunning,
    Locked,
    TurnedOff,
    NotAllowed,
    NotFound,
    Logins {
        logins: Vec<Login>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        cards: Vec<Login>,
    },
    Filled {
        values: BTreeMap<Part, Secret>,
        copied_code: bool,
    },
    Copied,
    Known,
    Unsaved {
        logins: Vec<Login>,
    },
    Saved,
    NotSaved,
    Generated {
        password: Secret,
    },
}

impl Answer {
    fn text(&self) -> Secret {
        Secret::new(serde_json::to_string(self).unwrap_or_default())
    }
}

pub struct Question {
    browser: Program,
    message: Message,
    version: Option<Version>,
    reply: mpsc::SyncSender<Answer>,
}

#[derive(Default)]
pub struct Link {
    listening: Option<Task<()>>,
    allowed: HashSet<Program>,
    asking: bool,
    versions: BTreeMap<String, Option<Version>>,
    warned: bool,
    pub interrupted: Option<Interrupted>,
}

pub struct Interrupted {
    browser: Foreground,
    hide: bool,
    since: Instant,
}

impl Interrupted {
    pub fn now(hide: bool) -> Option<Self> {
        Some(Self {
            browser: Foreground::browser()?,
            hide,
            since: Instant::now(),
        })
    }

    /// The browser may ask again while PassLocker is already in front.
    fn latest(before: Option<Self>, now: Option<Self>) -> Option<Self> {
        let before = before.filter(|before| before.since.elapsed() < RETURN_WITHIN);
        let was_hidden = before.as_ref().is_some_and(|before| before.hide);
        let latest = now.or(before)?;
        Some(Self {
            hide: latest.hide || was_hidden,
            ..latest
        })
    }
}

fn is_trusted(data: &VaultData, browser: &Program) -> bool {
    let path = browser.path.to_string_lossy();
    let trusted = data.trusted_browsers.iter();
    trusted
        .into_iter()
        .any(|known| known.eq_ignore_ascii_case(&path))
        && platform::only_admins_can_change(&browser.path)
}

impl Link {
    pub fn stop_asking(&mut self) {
        self.asking = false;
        self.interrupted = None;
    }

    pub fn is_asking(&self) -> bool {
        self.asking
    }
}

struct OutOfDate;

fn outdated(browser: &str, version: Option<Version>) -> String {
    let found = version.map_or_else(
        || "an old version".to_owned(),
        |old| format!("version {old}"),
    );
    format!("The extension in {browser} is {found}. This PassLocker needs {NEEDED}.")
}

fn pipe_name(directory: &Path) -> String {
    let directory = std::path::absolute(directory).unwrap_or_else(|_| directory.to_owned());
    let digest = Sha256::digest(directory.to_string_lossy().to_lowercase());
    let digest: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    format!(r"\\.\pipe\PassLocker-{digest}")
}

pub fn run_helper(arguments: &[OsString], directory: Option<&Path>) -> Option<ExitCode> {
    let caller = arguments.first()?.to_str()?;
    if !caller.starts_with("chrome-extension://") {
        return None;
    }
    let answered = caller == EXTENSION
        && platform::protect_process().is_ok()
        && directory.is_some_and(|directory| help(directory).is_ok());
    Some(if answered {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn help(directory: &Path) -> io::Result<()> {
    let (mut questions, mut answers) = (io::stdin().lock(), io::stdout().lock());
    loop {
        let message = match pipe::read_message(&mut questions) {
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            message => message?,
        };
        let answer = if matches!(serde_json::from_str(message.expose())?, Message::Open) {
            if !tray::open_running(directory, true) {
                start_app()?;
            }
            Answer::Opened.text()
        } else {
            pipe::ask(&pipe_name(directory), &message).unwrap_or_else(|_| Answer::NotRunning.text())
        };
        pipe::write_message(&mut answers, &answer)?;
    }
}

fn start_app() -> io::Result<()> {
    let start = |flags: PROCESS_CREATION_FLAGS| {
        Command::new(std::env::current_exe()?)
            .arg(FROM_BROWSER)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(flags.0)
            .spawn()
    };
    start(CREATE_BREAKAWAY_FROM_JOB)
        .or_else(|_| start(PROCESS_CREATION_FLAGS(0)))
        .map(drop)
}

fn browser_behind(helper: &Program) -> Option<Program> {
    let parent = helper.parent()?;
    if parent.is_named("cmd.exe") {
        parent.parent()
    } else {
        Some(parent)
    }
}

fn register(directory: &Path) -> io::Result<()> {
    let manifest = serde_json::json!({
        "name": HOST,
        "description": "Lets the PassLocker extension ask the app for logins",
        "path": std::env::current_exe()?,
        "type": "stdio",
        "allowed_origins": [EXTENSION],
    });
    let file = std::path::absolute(directory.join(MANIFEST))?;
    std::fs::write(&file, manifest.to_string())?;
    Ok(platform::register_browser_host(HOST, &file)?)
}

pub fn unregister() {
    let _ = platform::unregister_browser_host(HOST);
}

impl PassLocker {
    pub fn listen_to_browsers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(directory) = self.directory.as_deref() else {
            return;
        };
        if self.link.listening.is_some() || !directory.join(MANIFEST).exists() {
            return;
        }
        let (sender, questions) = async_channel::unbounded();
        let served = pipe::serve(&pipe_name(directory), move |helper, message| {
            let (reply, answer) = mpsc::sync_channel(1);
            let question = Question {
                browser: browser_behind(helper)?,
                message: serde_json::from_str(message.expose()).ok()?,
                version: sent_version(message.expose()),
                reply,
            };
            sender.send_blocking(question).ok()?;
            Some(answer.recv_timeout(REPLY_LIMIT).ok()?.text())
        });
        if served.is_err() {
            return;
        }
        self.link.listening = Some(cx.spawn_in(window, async move |this, cx| {
            while let Ok(question) = questions.recv().await {
                let answered = in_main_window(&this, cx, |this, window, cx| {
                    let answer = this.answer(&question, window, cx);
                    let _ = question.reply.try_send(answer);
                });
                if !answered {
                    return;
                }
            }
        }));
    }

    pub fn sync_browser_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(directory) = self.directory.clone() else {
            return;
        };
        let manifest = directory.join(MANIFEST);
        if !self
            .main()
            .is_some_and(|main| main.vault.data.browser_extension)
        {
            if manifest.exists() {
                unregister();
                let _ = std::fs::remove_file(manifest);
            }
            return;
        }
        match register(&directory) {
            Ok(()) => self.listen_to_browsers(window, cx),
            Err(error) => window.push_notification(
                Notification::error(format!(
                    "The browser extension could not be connected: {error}"
                )),
                cx,
            ),
        }
    }

    fn set_browser_extension(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.link.allowed.clear();
        self.link.versions.clear();
        self.commit(window, cx, |vault| {
            vault.data.browser_extension = on;
            vault.data.trusted_browsers.clear();
            Ok(())
        });
        self.sync_browser_link(window, cx);
    }

    fn answer(
        &mut self,
        question: &Question,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Answer {
        let allowed = self.link.allowed.contains(&question.browser);
        let Some(main) = self.main() else {
            return Answer::Locked;
        };
        if !main.vault.data.browser_extension {
            return Answer::TurnedOff;
        }
        self.note_version(question, window, cx);
        let Some(main) = self.main() else {
            return Answer::Locked;
        };
        if !allowed && !is_trusted(&main.vault.data, &question.browser) {
            if !question.message.is_quiet() {
                self.ask_to_allow(question.browser.clone(), window, cx);
            }
            return Answer::NotAllowed;
        }
        let find = |url: &str, id: EntryId| offered(&main.vault.data, &Website::parse(url)?, id);
        match &question.message {
            Message::Open => Answer::Opened,
            Message::Find { url, cards, .. } => {
                let data = &main.vault.data;
                let website = Website::parse(url);
                let logins = website.as_ref().map(|website| data.logins_for(website));
                let cards = website
                    .filter(|_| *cards)
                    .map(|site| cards_for(data, &site));
                let list = |entries: Option<Vec<&Entry>>| {
                    let entries = entries.into_iter().flatten();
                    entries.map(Login::of).collect()
                };
                Answer::Logins {
                    logins: list(logins),
                    cards: list(cards),
                }
            }
            Message::Fill { url, id, fields } => {
                let Some(entry) = find(url, *id) else {
                    return Answer::NotFound;
                };
                let values = fields
                    .iter()
                    .filter_map(|part| Some((*part, part.of(entry)?)))
                    .collect();
                let has = |part| fields.contains(&Part::Login(part));
                let comes_next = has(LoginPart::Password) && !has(LoginPart::Code);
                self.note_activity();
                Answer::Filled {
                    values,
                    copied_code: comes_next && self.copy_next_code(*id),
                }
            }
            Message::Copy { url, id, field } => {
                let Some(value) = find(url, *id).and_then(|entry| field.of(entry)) else {
                    return Answer::NotFound;
                };
                self.copy(field.label(), value.expose(), window, cx);
                self.note_activity();
                Answer::Copied
            }
            Message::Check(login) => {
                let Some(website) = Website::parse(&login.url) else {
                    return Answer::NotFound;
                };
                let data = &main.vault.data;
                match data.novelty_of(&login.on(&website)) {
                    Novelty::Known => Answer::Known,
                    Novelty::New => Answer::Unsaved { logins: vec![] },
                    Novelty::Changed(ids) => {
                        let changed = ids.into_iter().filter_map(|id| data.get(id));
                        Answer::Unsaved {
                            logins: changed.map(Login::of).collect(),
                        }
                    }
                }
            }
            Message::Save { login, replace } => {
                let Some(website) = Website::parse(&login.url) else {
                    return Answer::NotFound;
                };
                self.note_activity();
                let saved = self.commit(window, cx, |vault| {
                    let login = login.on(&website);
                    match replace {
                        Some(id) => vault.data.change_password(*id, &login, unix_now()),
                        None => vault.data.save_login(&login, unix_now()).map(drop),
                    }
                });
                saved.map_or(Answer::NotSaved, |()| Answer::Saved)
            }
            Message::NeverSave { url } => {
                let Some(website) = Website::parse(url) else {
                    return Answer::NotFound;
                };
                let saved = self.commit(window, cx, |vault| {
                    vault.data.never_save_for(&website);
                    Ok(())
                });
                saved.map_or(Answer::NotSaved, |()| Answer::Saved)
            }
            Message::Generate { url, longest } => {
                let Some(website) = Website::parse(url) else {
                    return Answer::NotFound;
                };
                let Ok(password) = main.generator.generate_up_to(*longest) else {
                    return Answer::NotFound;
                };
                self.note_activity();
                let kept = self.commit(window, cx, |vault| {
                    let now = unix_now();
                    vault.data.remember_generated(&password, &website, now);
                    Ok(())
                });
                kept.map_or(Answer::NotSaved, |()| Answer::Generated { password })
            }
        }
    }

    fn note_version(&mut self, question: &Question, window: &mut Window, cx: &mut Context<Self>) {
        let name = browsers::name_of(&question.browser);
        let seen = self.link.versions.insert(name.clone(), question.version);
        if seen != Some(question.version) {
            cx.notify();
        }
        if self
            .link
            .versions
            .values()
            .all(|version| *version >= Some(NEEDED))
        {
            window.remove_notification::<OutOfDate>(cx);
        } else if !std::mem::replace(&mut self.link.warned, true) {
            window.push_notification(
                Notification::warning(format!(
                    "{} {WAIT_FOR_IT}",
                    outdated(&name, question.version)
                ))
                .id::<OutOfDate>()
                .title("Extension out of date")
                .autohide(false),
                cx,
            );
        }
    }

    pub fn return_to_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let interrupted = self.link.interrupted.take();
        let Some(interrupted) = interrupted.filter(|then| then.since.elapsed() < RETURN_WITHIN)
        else {
            return;
        };
        if interrupted.hide && self.has_icon() {
            platform::hide(&*window);
        }
        cx.foreground_executor()
            .spawn(async move { interrupted.browser.activate() })
            .detach();
    }

    pub fn show_for_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = Interrupted::now(!platform::is_shown(&*window));
        let before = self.link.interrupted.take();
        self.show_window(window, cx);
        self.link.interrupted = Interrupted::latest(before, now);
    }

    fn ask_to_allow(&mut self, browser: Program, window: &mut Window, cx: &mut Context<Self>) {
        self.show_for_browser(window, cx);
        if std::mem::replace(&mut self.link.asking, true) {
            return;
        }
        let name = browsers::name_of(&browser);
        let path = browser.path.display().to_string();
        let this = cx.weak_entity();
        let can_be_trusted = platform::only_admins_can_change(&browser.path);
        let always = Rc::new(Cell::new(false));
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let (allow, close) = (this.clone(), this.clone());
            let browser = browser.clone();
            let (chosen, checked) = (always.clone(), always.clone());
            let choice = if can_be_trusted {
                Checkbox::new("always-allow")
                    .label(format!("Always allow {name} on this PC"))
                    .checked(checked.get())
                    .tab_index(1)
                    .on_change(move |on, window, _| {
                        checked.set(*on);
                        window.refresh();
                    })
                    .into_any_element()
            } else {
                hint(
                    format!("{name} cannot be allowed for good, because other programs could replace it in its folder."),
                    cx,
                )
                .into_any_element()
            };
            alert
                .confirm()
                .title(format!("Let {name} use your logins and cards?"))
                .description(format!(
                    "Only allow this if you just clicked the PassLocker extension. Unless you always allow it, this applies until {name} or PassLocker is closed. The request comes from {path}"
                ))
                .child(choice)
                .ok_text("Allow")
                .ok_variant(ButtonVariant::Primary)
                .cancel_text("Don't allow")
                .on_ok(move |_, window, cx| {
                    allow
                        .update(cx, |this, cx| {
                            this.link.allowed.insert(browser.clone());
                            if chosen.get() {
                                this.trust(&browser, window, cx);
                            }
                            this.return_to_browser(window, cx);
                        })
                        .ok();
                    true
                })
                .on_close(move |_, _, cx| {
                    close.update(cx, |this, _| this.link.stop_asking()).ok();
                })
        });
    }

    fn trust(&mut self, browser: &Program, window: &mut Window, cx: &mut Context<Self>) {
        let path = browser.path.to_string_lossy().into_owned();
        self.commit(window, cx, |vault| {
            let trusted = &mut vault.data.trusted_browsers;
            trusted.retain(|known| !known.eq_ignore_ascii_case(&path));
            trusted.push(path);
            Ok(())
        });
    }

    fn stop_trusting(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.link
            .allowed
            .retain(|browser| !browser.path.to_string_lossy().eq_ignore_ascii_case(path));
        self.commit(window, cx, |vault| {
            vault.data.trusted_browsers.retain(|known| known != path);
            Ok(())
        });
    }

    fn trusted_rows(&self, main: &Main, cx: &mut Context<Self>) -> Vec<Div> {
        let trusted = main.vault.data.trusted_browsers.iter().enumerate();
        trusted
            .map(|(index, path)| {
                let name = browsers::name_of_file(Path::new(path));
                let clicked = path.clone();
                let ask = Button::new(("stop-trusting", index))
                    .outline()
                    .label("Ask again")
                    .accessibility_label(format!("Ask again for {name}"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.stop_trusting(&clicked, window, cx)
                    }));
                setting(
                    IconName::ShieldCheck,
                    format!("{name} is always allowed"),
                    path.clone(),
                    Some(ask.into_any_element()),
                    cx,
                )
            })
            .collect()
    }

    fn version_lines(&self, cx: &App) -> Vec<Div> {
        let versions = &self.link.versions;
        let mut lines: Vec<_> = versions
            .iter()
            .map(|(name, version)| {
                let (icon, color, text) = match version {
                    Some(version) if *version >= NEEDED => (
                        IconName::CircleCheck,
                        cx.theme().success,
                        format!("The extension in {name} is up to date ({version})."),
                    ),
                    _ => (
                        IconName::TriangleAlert,
                        cx.theme().warning,
                        outdated(name, *version),
                    ),
                };
                row()
                    .w_full()
                    .child(Icon::new(icon).size_4().flex_none().text_color(color))
                    .child(div().text_sm().flex_1().min_w_0().child(text))
            })
            .collect();
        if versions.values().any(|version| *version < Some(NEEDED)) {
            lines.push(hint(WAIT_FOR_IT, cx));
        }
        lines
    }

    pub fn extension_section(&self, main: &Main, cx: &mut Context<Self>) -> Div {
        let switch = Switch::new("browser-extension")
            .accessibility_label("Allow the browser extension")
            .checked(main.vault.data.browser_extension)
            .on_change(cx.listener(|this, on: &bool, window, cx| {
                this.set_browser_extension(*on, window, cx)
            }));
        let allow = setting(
            IconName::Puzzle,
            "Allow the browser extension",
            "Fills in and saves logins in Chrome, Edge and Brave, and fills in cards. It only gets what you click, and only while PassLocker is unlocked.",
            Some(switch.into_any_element()),
            cx,
        );
        let versions = self.version_lines(cx);
        let get = Button::new("get-extension")
            .outline()
            .icon(IconName::ExternalLink)
            .label("Get")
            .accessibility_label("Get the extension")
            .tooltip("Opens the Chrome Web Store in your browser")
            .on_click(|_, _, cx| cx.open_url(STORE));
        let get = setting(
            IconName::Store,
            "Chrome Web Store",
            "Install the extension from here.",
            Some(get.into_any_element()),
            cx,
        );
        let never_save = &main.vault.data.never_save;
        let never_save = (!never_save.is_empty()).then(|| {
            let ask = Button::new("ask-again")
                .outline()
                .label("Ask again")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.commit(window, cx, |vault| {
                        vault.data.never_save.clear();
                        Ok(())
                    });
                }));
            setting(
                IconName::BellOff,
                "Never asks to save on",
                never_save.join(", "),
                Some(ask.into_any_element()),
                cx,
            )
        });
        let copies = Switch::new("copy-codes")
            .accessibility_label("Copy one-time codes")
            .checked(!main.vault.data.leave_codes_uncopied)
            .on_change(cx.listener(|this, on: &bool, window, cx| {
                this.commit(window, cx, |vault| {
                    vault.data.leave_codes_uncopied = !on;
                    Ok(())
                });
            }));
        let copies = setting(
            IconName::ClipboardCheck,
            "Copy one-time codes",
            "After filling in or typing a password, the code of this login is ready to paste with Ctrl+V.",
            Some(copies.into_any_element()),
            cx,
        );
        let trusted = self.trusted_rows(main, cx);
        let versions = (!versions.is_empty()).then(|| v_flex().gap_2().children(versions));
        let items: Vec<Div> = std::iter::once(allow)
            .chain(versions)
            .chain(trusted)
            .chain([copies, get])
            .chain(never_save)
            .collect();
        section("Browser", None, rows(items, cx), cx)
    }
}

#[cfg(test)]
mod tests {
    use vault_core::{Entry, EntryKind, Field, FieldKind, VaultData, Website, card};

    use super::{Answer, CardPart, Login, LoginPart, Message, NEEDED, Part, offered, sent_version};

    #[test]
    fn cards_are_only_offered_on_encrypted_pages() {
        let mut data = VaultData::default();
        let mut entry = Entry::new("Bank", 1).unwrap();
        entry.kind = EntryKind::Card;
        entry.fields = vec![Field {
            label: card::NUMBER.into(),
            kind: FieldKind::Hidden,
            value: "4111 1111 1111 1234".into(),
        }];
        let id = entry.id;
        data.upsert(entry, 1);
        let mut key = Entry::new("Key", 1).unwrap();
        key.kind = EntryKind::ApiKey;
        key.url = "https://shop.test".into();
        let key_id = key.id;
        data.upsert(key, 1);
        let on = |page: &str, id| offered(&data, &Website::parse(page).unwrap(), id);
        assert!(on("https://shop.test", id).is_some());
        assert!(on("http://shop.test", id).is_none());
        assert!(on("https://shop.test", key_id).is_none());
    }

    #[test]
    fn questions_and_answers_keep_their_names() {
        let asked = r#"{"type":"fill","url":"https://a.test","id":"00112233445566778899aabbccddeeff",
            "fields":["password","card_number"],"version":"1.2.0"}"#;
        let Ok(Message::Fill { fields, .. }) = serde_json::from_str(asked) else {
            panic!("not understood");
        };
        let expected = [
            Part::Login(LoginPart::Password),
            Part::Card(CardPart::CardNumber),
        ];
        assert!(fields == expected);
        let filled = Answer::Filled {
            values: fields.into_iter().map(|part| (part, "x".into())).collect(),
            copied_code: true,
        };
        assert_eq!(
            filled.text().expose(),
            r#"{"status":"filled","values":{"password":"x","card_number":"x"},"copied_code":true}"#
        );
        let entry = Entry::new("Shop", 1).unwrap();
        let logins = Answer::Logins {
            logins: vec![Login::of(&entry)],
            cards: vec![],
        };
        let text = logins.text();
        assert!(!text.expose().contains("cards") && !text.expose().contains("detail"));
    }

    #[test]
    fn the_extension_in_this_folder_is_new_enough() {
        let manifest = include_str!("../../../extension/manifest.json");
        assert!(sent_version(manifest) >= Some(NEEDED));
    }

    #[test]
    fn messages_without_a_version_are_old() {
        assert_eq!(sent_version(r#"{"type":"open"}"#), None);
        assert_eq!(sent_version(r#"{"type":"open","version":"new"}"#), None);
        assert!(sent_version(r#"{"type":"open","version":"1.0.0"}"#) < Some(NEEDED));
        assert!(sent_version(r#"{"type":"open","version":"1.10.0"}"#) > Some(NEEDED));
    }
}
