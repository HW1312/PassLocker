use std::{
    collections::{BTreeMap, HashSet},
    ffi::OsString,
    io,
    os::windows::process::CommandExt,
    path::Path,
    process::{Command, ExitCode, Stdio},
    sync::mpsc,
    time::Duration,
};

use gpui_kit::{
    assets::IconName,
    component::{
        StyledExt, WindowExt,
        button::{Button, ButtonVariant},
        notification::Notification,
        switch::Switch,
    },
    prelude::*,
    *,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use vault_core::{Entry, EntryId, Novelty, Secret, SubmittedLogin, Website, unix_now};
use windows::Win32::System::Threading::{CREATE_BREAKAWAY_FROM_JOB, PROCESS_CREATION_FLAGS};

use crate::{
    app::{Main, PassLocker, in_main_window},
    browsers, pipe,
    platform::{self, Program},
    tray,
    widgets::{card, hint, row},
};

const EXTENSION: &str = "chrome-extension://kahpjfnhgneofpgjlnpficcgdgefcncd/";
const STORE: &str =
    "https://chromewebstore.google.com/detail/passlocker/kahpjfnhgneofpgjlnpficcgdgefcncd";
const HOST: &str = "com.hw1312.passlocker";
const MANIFEST: &str = "browser-extension.json";
const REPLY_LIMIT: Duration = Duration::from_secs(5);

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Message {
    Open,
    Find {
        url: String,
        #[serde(default)]
        quiet: bool,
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
struct Submitted {
    url: String,
    username: String,
    password: Secret,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Part {
    Username,
    Password,
    Code,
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
            Self::Username => "Username",
            Self::Password => "Password",
            Self::Code => "Code",
        }
    }

    fn of(self, entry: &Entry) -> Option<Secret> {
        let value = match self {
            Self::Username => Secret::new(entry.username.as_str()),
            Self::Password => entry.password.clone(),
            Self::Code => entry.otp.as_ref()?.code_at(unix_now()).ok()?,
        };
        (!value.is_empty()).then_some(value)
    }
}

#[derive(Serialize)]
struct Login {
    id: EntryId,
    title: String,
    username: String,
    fields: Vec<Part>,
}

impl Login {
    fn of(entry: &Entry) -> Self {
        Self {
            id: entry.id,
            title: entry.title.clone(),
            username: entry.username.clone(),
            fields: [Part::Username, Part::Password, Part::Code]
                .into_iter()
                .filter(|part| part.of(entry).is_some())
                .collect(),
        }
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
    Logins { logins: Vec<Login> },
    Filled { values: BTreeMap<Part, Secret> },
    Copied,
    Known,
    Unsaved { logins: Vec<Login> },
    Saved,
    NotSaved,
    Generated { password: Secret },
}

impl Answer {
    fn text(&self) -> Secret {
        Secret::new(serde_json::to_string(self).unwrap_or_default())
    }
}

pub struct Question {
    browser: Program,
    message: Message,
    reply: mpsc::SyncSender<Answer>,
}

#[derive(Default)]
pub struct Link {
    listening: Option<Task<()>>,
    allowed: HashSet<Program>,
    asking: bool,
}

impl Link {
    pub fn stop_asking(&mut self) {
        self.asking = false;
    }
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
            if !tray::open_running(directory) {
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
        self.commit(window, cx, |vault| {
            vault.data.browser_extension = on;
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
        if !allowed {
            if !question.message.is_quiet() {
                self.ask_to_allow(question.browser.clone(), window, cx);
            }
            return Answer::NotAllowed;
        }
        let find = |url: &str, id: EntryId| {
            let website = Website::parse(url)?;
            let logins = main.vault.data.logins_for(&website);
            logins.into_iter().find(|entry| entry.id == id)
        };
        match &question.message {
            Message::Open => Answer::Opened,
            Message::Find { url, .. } => Answer::Logins {
                logins: Website::parse(url).map_or_else(Vec::new, |website| {
                    let logins = main.vault.data.logins_for(&website);
                    logins.into_iter().map(Login::of).collect()
                }),
            },
            Message::Fill { url, id, fields } => {
                let Some(entry) = find(url, *id) else {
                    return Answer::NotFound;
                };
                let values = fields
                    .iter()
                    .filter_map(|part| Some((*part, part.of(entry)?)))
                    .collect();
                self.note_activity();
                Answer::Filled { values }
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

    fn ask_to_allow(&mut self, browser: Program, window: &mut Window, cx: &mut Context<Self>) {
        self.show_window(window, cx);
        if std::mem::replace(&mut self.link.asking, true) {
            return;
        }
        let name = browsers::name_of(&browser);
        let path = browser.path.display().to_string();
        let this = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (allow, close) = (this.clone(), this.clone());
            let browser = browser.clone();
            alert
                .confirm()
                .title(format!("Let {name} fill in and save logins?"))
                .description(format!(
                    "Only allow this if you just clicked the PassLocker extension. It applies until {name} or PassLocker is closed. The request comes from {path}"
                ))
                .ok_text("Allow")
                .ok_variant(ButtonVariant::Primary)
                .cancel_text("Don't allow")
                .on_ok(move |_, _, cx| {
                    allow
                        .update(cx, |this, _| this.link.allowed.insert(browser.clone()))
                        .ok();
                    true
                })
                .on_close(move |_, _, cx| {
                    close.update(cx, |this, _| this.link.stop_asking()).ok();
                })
        });
    }

    pub fn extension_card(&self, main: &Main, cx: &mut Context<Self>) -> Div {
        card(cx)
            .child(div().font_semibold().child("Browser extension"))
            .child(hint(
                "Lets the PassLocker extension for Chrome, Edge and Brave fill in your logins and save new ones. It only gets the login you click, only on the website it belongs to, and only while PassLocker is unlocked. PassLocker asks you once each time the browser was restarted.",
                cx,
            ))
            .child(
                Switch::new("browser-extension")
                    .label("Allow the browser extension")
                    .checked(main.vault.data.browser_extension)
                    .on_change(cx.listener(|this, on: &bool, window, cx| {
                        this.set_browser_extension(*on, window, cx)
                    })),
            )
            .child(
                row().child(
                    Button::new("get-extension")
                        .outline()
                        .icon(IconName::ExternalLink)
                        .label("Get the extension")
                        .tooltip("Opens the Chrome Web Store in your browser")
                        .on_click(|_, _, cx| cx.open_url(STORE)),
                ),
            )
            .when(!main.vault.data.never_save.is_empty(), |card| {
                let websites = main.vault.data.never_save.join(", ");
                card.child(
                    row()
                        .w_full()
                        .child(
                            hint(format!("Never asks to save on: {websites}"), cx)
                                .flex_1()
                                .min_w_0(),
                        )
                        .child(
                            Button::new("ask-again")
                                .outline()
                                .label("Ask again")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.commit(window, cx, |vault| {
                                        vault.data.never_save.clear();
                                        Ok(())
                                    });
                                })),
                        ),
                )
            })
    }
}
