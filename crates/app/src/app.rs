use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Disableable, Icon, Selectable, Sizable, TITLE_BAR_HEIGHT, TitleBar,
        VirtualListScrollHandle, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        input::InputState,
        notification::Notification,
        v_flex,
    },
    prelude::*,
    *,
};
use vault_core::{
    EntryId, Secret, Source, StoreState, Vault, VaultStore, import::site, otp::OtpConfig, unix_now,
};

use crate::{
    browsers::{self, Browser, ExportWatch},
    check_page::CheckState,
    drag,
    entries::Editor,
    extension::{Interrupted, Link},
    favicons::{self, Icons},
    frame,
    gate::{BackupPicker, NewPassword, Setup, ShowRecoveryKey, Unlock, on_enter},
    generator_page::GeneratorState,
    import_page::ImportState,
    platform::{self, ClipboardTicket},
    quick::{QuickSearch, Shortcut},
    removal::Removal,
    selection::Selection,
    settings_page::SettingsState,
    tray::{Tray, TrayEvent},
    updates::Updates,
    widgets::{text_input, wordmark},
};

actions!(passlocker, [LockNow, FocusSearch, NewEntry, CloseModal]);

const SECONDS_PER_MINUTE: u64 = if cfg!(feature = "ui-driver") { 3 } else { 60 };
pub const NAVIGATION_WIDTH: Pixels = px(184.);
const SCREENSHOTS_ALLOWED: &str = "screenshots-allowed";
const QUICK_SEARCH: &str = "quick-search";
const JUST_AFTER: Duration = Duration::from_millis(10);
const CLEAR_CLIPBOARD_AFTER: Duration = Duration::from_secs(30);

pub enum Screen {
    Fatal(String),
    Setup(Setup),
    Unlock(Unlock),
    BackupPicker(BackupPicker),
    NewPassword(NewPassword),
    ShowRecoveryKey(ShowRecoveryKey),
    Main(Box<Main>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Passwords,
    Authenticator,
    Secrets,
    Trash,
    Check,
    Generator,
    Import,
    Settings,
}

pub struct Main {
    pub vault: Vault,
    pub section: Section,
    pub source: Option<Source>,
    pub group: Option<String>,
    pub search: Entity<InputState>,
    pub list_scroll: VirtualListScrollHandle,
    pub selected: Option<EntryId>,
    pub revealed: Option<(EntryId, usize)>,
    pub shows_old_passwords: bool,
    pub editor: Option<Editor>,
    pub generator: GeneratorState,
    pub import: ImportState,
    pub settings: SettingsState,
    pub removal: Option<Removal>,
    pub selection: Option<Selection>,
    pub check: CheckState,
    pub icons: Icons,
    icon_hosts: HashSet<String>,
    _search: [Subscription; 2],
}

struct Copied {
    ticket: ClipboardTicket,
    until: Instant,
    code: Option<(OtpConfig, Secret)>,
}

pub struct PassLocker {
    pub store: Option<VaultStore>,
    pub screen: Screen,
    pub notice: Option<String>,
    pub browsers: Vec<Browser>,
    pub export_watch: Option<ExportWatch>,
    pub leftover: Option<PathBuf>,
    pub updates: Updates,
    pub directory: Option<PathBuf>,
    pub link: Link,
    pub quick: QuickSearch,
    pub shortcut: Option<Shortcut>,
    pub shortcut_taken: bool,
    capture_blocked: bool,
    last_activity: Instant,
    clipboard: Option<Copied>,
    pub focus: FocusHandle,
    tray: Option<Tray>,
    _ticker: Task<()>,
}

impl PassLocker {
    pub fn new(
        directory: Option<PathBuf>,
        notice: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let opened = directory
            .clone()
            .ok_or_else(|| "No folder for the vault is known.".to_owned())
            .and_then(|directory| VaultStore::open(directory).map_err(|error| error.to_string()));
        let (store, screen) = match opened {
            Ok(store) => (Some(store), None),
            Err(message) => (None, Some(Screen::Fatal(message))),
        };

        let ticker = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(until_next_second()).await;
                if !in_main_window(&this, cx, Self::tick) {
                    break;
                }
            }
        });
        cx.on_release(|this, cx| this.before_exit(cx)).detach();
        cx.on_app_quit(|this, cx| {
            this.before_exit(cx);
            async {}
        })
        .detach();
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |this, cx| this.close_window(window, cx))
                .unwrap_or(true)
        });
        let tray = directory
            .clone()
            .filter(|_| store.is_some())
            .and_then(|directory| Self::add_tray(&directory, window, cx));

        let mut this = Self {
            store,
            screen: Screen::Fatal(String::new()),
            notice,
            browsers: browsers::detect(),
            export_watch: None,
            leftover: None,
            updates: Updates::default(),
            directory,
            link: Link::default(),
            quick: QuickSearch::default(),
            shortcut: None,
            shortcut_taken: false,
            capture_blocked: true,
            last_activity: Instant::now(),
            clipboard: None,
            focus: cx.focus_handle(),
            tray,
            _ticker: ticker,
        };
        match screen {
            Some(screen) => this.screen = screen,
            None => this.show_gate(window, cx),
        }
        this.listen_to_browsers(window, cx);
        this.shortcut = this.saved_shortcut();
        this.shortcut_taken = !this.listen_for(this.shortcut);
        this
    }

    fn add_tray(directory: &Path, window: &Window, cx: &mut Context<Self>) -> Option<Tray> {
        let (this, window) = (cx.weak_entity(), window.to_async(cx));
        let listener = move |event| {
            let this = this.clone();
            window
                .spawn(async move |cx| {
                    in_main_window(&this, cx, |this, window, cx| {
                        this.on_tray(event, window, cx)
                    });
                })
                .detach();
        };
        Tray::new(directory, listener).ok()
    }

    fn on_tray(&mut self, event: TrayEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            TrayEvent::Open => self.show_window(window, cx),
            TrayEvent::OpenForBrowser => {
                let interrupted = Interrupted::now(!platform::is_shown(&*window));
                self.show_window(window, cx);
                if matches!(self.screen, Screen::Unlock(_)) {
                    self.link.interrupted = interrupted;
                }
            }
            TrayEvent::Search => self.toggle_quick_search(window, cx),
            TrayEvent::Lock => self.lock(window, cx),
            TrayEvent::Quit => {
                self.before_exit(cx);
                self.tray = None;
                cx.quit();
            }
        }
    }

    pub fn show_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.quick.after_unlock = false;
        self.link.interrupted = None;
        frame::open(&*window, cx);
        window.activate_window();
    }

    pub fn has_icon(&self) -> bool {
        self.tray.as_ref().is_some_and(Tray::is_visible)
    }

    fn listen_for(&self, shortcut: Option<Shortcut>) -> bool {
        self.tray
            .as_ref()
            .is_none_or(|tray| tray.listen_for(shortcut).is_ok())
    }

    fn saved_shortcut(&self) -> Option<Shortcut> {
        let note = self
            .directory
            .as_ref()
            .and_then(|directory| std::fs::read_to_string(directory.join(QUICK_SEARCH)).ok());
        Shortcut::from_note(note.as_deref())
    }

    pub fn set_shortcut(
        &mut self,
        shortcut: Option<Shortcut>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(directory) = &self.directory else {
            return;
        };
        let note = Shortcut::to_note(shortcut);
        if let Err(error) = std::fs::write(directory.join(QUICK_SEARCH), note) {
            window.push_notification(
                Notification::error(error.to_string()).title("Not saved"),
                cx,
            );
            return;
        }
        self.shortcut = shortcut;
        self.shortcut_taken = !self.listen_for(shortcut);
        cx.notify();
    }

    fn close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.has_icon() {
            self.before_exit(cx);
            return true;
        }
        self.quick.after_unlock = false;
        if let Some(main) = self.main() {
            main.revealed = None;
        }
        platform::hide(&*window);
        cx.notify();
        false
    }

    pub fn show_gate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = &self.store else { return };
        self.screen = match store.state() {
            Ok(StoreState::Empty) => Screen::Setup(Setup::new(window, cx)),
            Ok(StoreState::Present) => Screen::Unlock(Unlock::new(self.notice.take(), window, cx)),
            Ok(StoreState::BackupsOnly) => Screen::BackupPicker(BackupPicker::new(
                store,
                "The vault file is missing, but there are still backups.",
            )),
            Err(error) => Screen::Fatal(error.to_string()),
        };
        self.sync_capture(window, cx);
        frame::fit(&*window, true, cx);
        cx.notify();
    }

    pub fn open_main(&mut self, vault: Vault, window: &mut Window, cx: &mut Context<Self>) {
        let search = text_input("Search", "", window, cx);
        let search_changed = cx.observe(&search, |_, _, cx| cx.notify());
        let search_enter = on_enter(&search, window, cx, Self::open_first_hit);
        self.screen = Screen::Main(Box::new(Main {
            vault,
            section: if self.export_watch.is_some() || self.leftover.is_some() {
                Section::Import
            } else {
                Section::Passwords
            },
            source: None,
            group: None,
            selected: None,
            revealed: None,
            shows_old_passwords: false,
            removal: None,
            selection: None,
            check: CheckState::default(),
            editor: None,
            generator: GeneratorState::new(window, cx),
            import: ImportState::default(),
            settings: SettingsState::new(window, cx),
            search,
            list_scroll: VirtualListScrollHandle::new(),
            icons: Icons::new(),
            icon_hosts: HashSet::new(),
            _search: [search_changed, search_enter],
        }));
        self.sync_capture(window, cx);
        frame::fit(&*window, false, cx);
        self.load_icons(cx);
        #[cfg(feature = "ui-driver")]
        self.load_test_import(window, cx);
        self.last_activity = Instant::now();
        window.focus(&self.focus, cx);
        self.sync_browser_link(window, cx);
        self.ask_about_updates(window, cx);
        if std::mem::take(&mut self.quick.after_unlock) {
            platform::hide(&*window);
            self.open_quick_search(cx);
        } else if !window.has_active_dialog(cx) {
            self.return_to_browser(window, cx);
        }
        cx.notify();
    }

    pub fn main(&mut self) -> Option<&mut Main> {
        match &mut self.screen {
            Screen::Main(main) => Some(main),
            _ => None,
        }
    }

    pub fn commit<T>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Vault) -> vault_core::Result<T>,
    ) -> Option<T> {
        let (Some(store), Screen::Main(main)) = (&mut self.store, &mut self.screen) else {
            return None;
        };
        let result = main.vault.commit(store, change);
        let groups = main.vault.data.groups();
        main.group
            .take_if(|shown| !groups.iter().any(|(name, _)| name == shown));
        self.sync_capture(window, cx);
        self.load_icons(cx);
        self.check_passwords(cx);
        cx.notify();
        result
            .map_err(|error| {
                window.push_notification(
                    Notification::error(error.to_string()).title("Not saved"),
                    cx,
                );
            })
            .ok()
    }

    pub fn copy_quietly(&mut self, text: &str) -> windows::core::Result<()> {
        self.put_on_clipboard(text, None)
    }

    pub fn copy_next_code(&mut self, id: EntryId) -> bool {
        let Some(main) = self.main() else {
            return false;
        };
        let data = &main.vault.data;
        let config = data.get(id).and_then(|entry| entry.otp.clone());
        let Some(config) = config.filter(|_| !data.leave_codes_uncopied) else {
            return false;
        };
        config.code_at(unix_now()).is_ok_and(|code| {
            let shown = code.clone();
            self.put_on_clipboard(code.expose(), Some((config, shown)))
                .is_ok()
        })
    }

    fn renew_copied_code(&mut self) {
        let Some(copied) = &mut self.clipboard else {
            return;
        };
        let Some((config, shown)) = &mut copied.code else {
            return;
        };
        let Ok(code) = config.code_at(unix_now()) else {
            return;
        };
        if code == *shown || !platform::is_still_copied(copied.ticket) {
            return;
        }
        if let Ok(ticket) = platform::copy_secret(code.expose()) {
            copied.ticket = ticket;
            *shown = code;
        }
    }

    fn put_on_clipboard(
        &mut self,
        text: &str,
        code: Option<(OtpConfig, Secret)>,
    ) -> windows::core::Result<()> {
        #[cfg(feature = "ui-driver")]
        if let Some(file) = std::env::var_os("PASSLOCKER_TEST_CLIPBOARD") {
            return Ok(std::fs::write(file, text)?);
        }
        let ticket = platform::copy_secret(text)?;
        self.clipboard = Some(Copied {
            ticket,
            until: Instant::now() + CLEAR_CLIPBOARD_AFTER,
            code,
        });
        Ok(())
    }

    pub fn copy(
        &mut self,
        what: &str,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let copied = self.copy_quietly(text);
        let worked = copied.is_ok();
        match copied {
            Ok(()) => window.push_notification(
                Notification::success(format!("{what} copied. It will be cleared in 30 seconds.")),
                cx,
            ),
            Err(error) => window.push_notification(
                Notification::error(format!("Copying failed: {}", error.message())),
                cx,
            ),
        }
        worked
    }

    pub fn lock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.screen, Screen::Main(_)) {
            return;
        }
        self.autosave(cx);
        self.clear_clipboard();
        self.close_quick_search(cx);
        window.close_all_dialogs(cx);
        self.link.stop_asking();
        window.clear_notifications(cx);
        if let Some(main) = self.main() {
            for (_, icon) in main.icons.drain() {
                cx.drop_image(icon, Some(window));
            }
        }
        self.show_gate(window, cx);
    }

    pub fn sync_capture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let allowed = match &self.screen {
            Screen::Main(main) => {
                let allowed = main.vault.data.allow_screenshots;
                let _ = self.set_note(SCREENSHOTS_ALLOWED, allowed);
                allowed
            }
            Screen::Unlock(_) => self.has_note(SCREENSHOTS_ALLOWED),
            _ => false,
        };
        let blocked = !allowed;
        if blocked == self.capture_blocked {
            return;
        }
        match platform::set_capture_blocked(&*window, blocked) {
            Ok(()) => self.capture_blocked = blocked,
            Err(error) => window.push_notification(
                Notification::error(format!(
                    "The screenshot setting could not be applied: {}",
                    error.message()
                )),
                cx,
            ),
        }
    }

    pub fn restore_capture(&self, window: &Window) {
        let _ = platform::set_capture_blocked(window, self.capture_blocked);
    }

    fn has_note(&self, name: &str) -> bool {
        self.directory
            .as_ref()
            .is_some_and(|directory| directory.join(name).exists())
    }

    fn set_note(&self, name: &str, wanted: bool) -> std::io::Result<()> {
        match &self.directory {
            Some(directory) if self.has_note(name) != wanted => {
                let note = directory.join(name);
                if wanted {
                    std::fs::write(note, "")
                } else {
                    std::fs::remove_file(note)
                }
            }
            _ => Ok(()),
        }
    }

    fn load_icons(&mut self, cx: &mut Context<Self>) {
        let databases: Vec<PathBuf> = self
            .browsers
            .iter()
            .flat_map(|browser| browser.favicons.iter().cloned())
            .collect();
        let Some(main) = self.main() else { return };
        let new: HashSet<String> = main
            .vault
            .data
            .active()
            .chain(main.vault.data.trashed())
            .map(|entry| site(&entry.url))
            .filter(|host| !host.is_empty() && !main.icon_hosts.contains(host))
            .collect();
        if new.is_empty() || databases.is_empty() {
            return;
        }
        main.icon_hosts.extend(new.iter().cloned());
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_spawn(async move { favicons::load(&databases, &new) })
                .await;
            this.update(cx, |this, cx| {
                if let Some(main) = this.main() {
                    main.icons.extend(found);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn autosave(&mut self, cx: &mut App) {
        let (Some(store), Screen::Main(main)) = (&mut self.store, &mut self.screen) else {
            return;
        };
        let Some(entry) = main.editor.take().and_then(|editor| editor.rescue(cx)) else {
            return;
        };
        let title = entry.title.clone();
        let saved = main.vault.commit(store, |vault| {
            vault.data.upsert(entry, vault_core::unix_now());
            Ok(())
        });
        self.notice = Some(match saved {
            Ok(()) => format!("Unsaved changes to “{title}” were saved when locking."),
            Err(error) => format!("Unsaved changes to “{title}” were lost: {error}"),
        });
    }

    pub fn note_activity(&mut self) {
        self.last_activity = Instant::now();
    }

    fn before_exit(&mut self, cx: &mut App) {
        self.autosave(cx);
        self.clear_clipboard();
    }

    fn clear_clipboard(&mut self) {
        if let Some(copied) = self.clipboard.take() {
            platform::clear_clipboard(copied.ticket);
        }
    }

    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        if self
            .clipboard
            .as_ref()
            .is_some_and(|copied| now >= copied.until)
        {
            self.clear_clipboard();
        }
        self.renew_copied_code();
        let Screen::Main(main) = &self.screen else {
            return;
        };
        let lock_after =
            Duration::from_secs(main.vault.data.auto_lock_minutes() * SECONDS_PER_MINUTE);
        if now.duration_since(self.last_activity) >= lock_after || platform::session_is_locked() {
            self.lock(window, cx);
        } else {
            if main.shows_otp() {
                cx.notify();
            }
            self.poll_export(window, cx);
            self.check_updates_if_due(window, cx);
        }
    }

    pub fn go_to(
        &mut self,
        section: Section,
        source: Option<Source>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show(section, source, None, window, cx);
    }

    pub fn go_to_group(&mut self, group: String, window: &mut Window, cx: &mut Context<Self>) {
        self.show(Section::Secrets, None, Some(group), window, cx);
    }

    fn show(
        &mut self,
        section: Section,
        source: Option<Source>,
        group: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_editor(window, cx, move |this, window, cx| {
            this.close_settings_dialog(window, cx);
            if let Some(main) = this.main() {
                main.section = section;
                main.source = source.clone();
                main.group = group.clone();
                main.selection = None;
                main.selected = None;
                main.revealed = None;
                main.search
                    .update(cx, |search, cx| search.set_value("", window, cx));
                cx.notify();
            }
            this.check_passwords(cx);
        });
    }

    fn navigation(&self, main: &Main, cx: &mut Context<Self>) -> impl IntoElement {
        let update = self.update_button("nav-update", cx);
        let trashed = main.vault.data.trashed().count();
        let item = |id: &'static str, icon: IconName, label: String, section: Section| {
            Button::new(id)
                .ghost()
                .w_full()
                .flex_none()
                .accessibility_label(label.clone())
                .child(nav_content(icon, label))
                .selected(main.section == section && main.source.is_none() && main.group.is_none())
                .on_click(
                    cx.listener(move |this, _, window, cx| this.go_to(section, None, window, cx)),
                )
        };
        let sources = main.vault.data.sources();
        let grouped = !sources.is_empty();
        let sources = sources.into_iter().map(|(source, count)| {
            let label = format!("{} – {}", source.browser, source.name);
            let active = main
                .source
                .as_ref()
                .is_some_and(|s| s.is_same_profile(&source));
            Button::new(SharedString::from(format!(
                "source-{}-{}",
                source.browser, source.profile
            )))
            .ghost()
            .w_full()
            .accessibility_label(label.clone())
            .tooltip(label)
            .child(sub_item(
                browsers::icon(&self.browsers, &source.browser, cx),
                source.name.clone(),
                count,
                cx,
            ))
            .selected(main.section == Section::Passwords && active)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.go_to(Section::Passwords, Some(source.clone()), window, cx)
            }))
        });
        let sources = v_flex().w_full().flex_none().gap_1().children(sources);
        let groups = main.vault.data.groups();
        let has_groups = !groups.is_empty();
        let groups = groups.into_iter().map(|(group, count)| {
            Button::new(SharedString::from(format!("group-nav-{group}")))
                .ghost()
                .w_full()
                .accessibility_label(group.clone())
                .tooltip(group.clone())
                .child(sub_item(
                    Icon::new(IconName::Folder).size_4(),
                    group.clone(),
                    count,
                    cx,
                ))
                .selected(main.section == Section::Secrets && main.group.as_ref() == Some(&group))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.go_to_group(group.clone(), window, cx)
                }))
        });
        let groups = v_flex().w_full().flex_none().gap_1().children(groups);
        let pages = v_flex()
            .id("pages")
            .w_full()
            .flex_1()
            .min_h_0()
            .gap_1()
            .overflow_y_scroll()
            .child(item(
                "nav-passwords",
                IconName::KeyRound,
                "Passwords".into(),
                Section::Passwords,
            ))
            .when(grouped, |nav| nav.child(sources))
            .child(item(
                "nav-authenticator",
                IconName::ShieldCheck,
                "Authenticator".into(),
                Section::Authenticator,
            ))
            .child(item(
                "nav-secrets",
                IconName::Braces,
                "Secrets".into(),
                Section::Secrets,
            ))
            .when(has_groups, |nav| nav.child(groups))
            .child(item(
                "nav-check",
                IconName::ListChecks,
                "Password check".into(),
                Section::Check,
            ))
            .child(item(
                "nav-generator",
                IconName::Dices,
                "Generator".into(),
                Section::Generator,
            ))
            .child(item(
                "nav-import",
                IconName::Download,
                "Import".into(),
                Section::Import,
            ))
            .child(item(
                "nav-trash",
                IconName::Trash,
                if trashed == 0 {
                    "Trash".into()
                } else {
                    format!("Trash ({trashed})")
                },
                Section::Trash,
            ));
        v_flex()
            .w(NAVIGATION_WIDTH)
            .h_full()
            .flex_none()
            .p_2()
            .gap_1()
            .bg(cx.theme().sidebar)
            .border_r_1()
            .border_color(cx.theme().sidebar_border)
            .child(
                h_flex()
                    .h(px(36.))
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .pl_3()
                    .pr_1()
                    .window_control_area(WindowControlArea::Drag)
                    .child(wordmark(px(17.), cx))
                    .child(
                        div().occlude().child(
                            Button::new("lock")
                                .ghost()
                                .small()
                                .icon(IconName::Lock)
                                .accessibility_label("Lock")
                                .tooltip("Lock PassLocker (Ctrl+L)")
                                .on_click(cx.listener(|this, _, window, cx| this.lock(window, cx))),
                        ),
                    ),
            )
            .child(pages)
            .children(update.map(|button| div().flex_none().mb_1().child(button)))
            .child(item(
                "nav-settings",
                IconName::Settings,
                "Settings".into(),
                Section::Settings,
            ))
    }
}

impl Render for PassLocker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.move_download(window, cx);
        let content = match &self.screen {
            Screen::Main(main) => {
                let page = match main.section {
                    Section::Authenticator => {
                        self.authenticator_page(main, window, cx).into_any_element()
                    }
                    Section::Passwords | Section::Secrets | Section::Trash => {
                        self.entries_page(main, window, cx).into_any_element()
                    }
                    Section::Check => self.check_page(main, window, cx).into_any_element(),
                    Section::Generator => self.generator_page(main, window, cx).into_any_element(),
                    Section::Import => self.import_page(main, window, cx).into_any_element(),
                    Section::Settings => self.settings_page(main, window, cx).into_any_element(),
                };
                h_flex()
                    .relative()
                    .size_full()
                    .items_start()
                    .child(self.navigation(main, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .pt(TITLE_BAR_HEIGHT)
                            .child(page),
                    )
                    .children(self.modal(main, window, cx))
                    .into_any_element()
            }
            _ => v_flex()
                .size_full()
                .pt(TITLE_BAR_HEIGHT)
                .child(self.gate(window, cx))
                .into_any_element(),
        };
        let small = frame::is_small();
        let beside_navigation = match &self.screen {
            Screen::Main(_) => NAVIGATION_WIDTH,
            _ => px(0.),
        };
        let title_bar = TitleBar::new()
            .window_controls(!small)
            .bg(cx.theme().transparent)
            .border_color(cx.theme().transparent)
            .child(div())
            .when(small, |bar| bar.child(small_window_controls(cx)));
        v_flex()
            .id("passlocker")
            .key_context("PassLocker")
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(|this, _, _, _| this.last_activity = Instant::now()))
            .capture_any_mouse_down(
                cx.listener(|this, _, _, _| this.last_activity = Instant::now()),
            )
            .on_mouse_move(cx.listener(|this, _, _, _| this.last_activity = Instant::now()))
            .on_scroll(cx.listener(|this, _, _, _| this.last_activity = Instant::now()))
            .on_action(cx.listener(|this, _: &LockNow, window, cx| this.lock(window, cx)))
            .on_action(cx.listener(|this, _: &CloseModal, window, cx| this.close_modal(window, cx)))
            .on_action(cx.listener(|this, _: &NewEntry, window, cx| this.new_entry(window, cx)))
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                if let Some(main) = this.main()
                    && matches!(
                        main.section,
                        Section::Passwords
                            | Section::Authenticator
                            | Section::Secrets
                            | Section::Trash
                    )
                {
                    main.search
                        .update(cx, |search, cx| search.focus(window, cx));
                }
            }))
            .relative()
            .child(drag::drag_anywhere())
            .child(content)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(beside_navigation)
                    .right_0()
                    .child(title_bar),
            )
    }
}

pub fn in_main_window(
    app: &WeakEntity<PassLocker>,
    main_window: &mut AsyncWindowContext,
    act: impl FnOnce(&mut PassLocker, &mut Window, &mut Context<PassLocker>),
) -> bool {
    main_window
        .update(|window, cx| app.update(cx, |app, cx| act(app, window, cx)))
        .is_ok_and(|done| done.is_ok())
}

fn until_next_second() -> Duration {
    let since_epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let into_second = Duration::from_nanos(since_epoch.subsec_nanos().into());
    Duration::from_secs(1) - into_second + JUST_AFTER
}

pub fn small_window_controls(cx: &App) -> Div {
    let control = |id, label, icon, area, hovered: Hsla, text: Hsla| {
        h_flex()
            .id(id)
            .role(Role::Button)
            .aria_label(label)
            .w(TITLE_BAR_HEIGHT)
            .h_full()
            .justify_center()
            .hover(|style| style.bg(hovered).text_color(text))
            .occlude()
            .window_control_area(area)
            .child(Icon::new(icon).small())
    };
    let theme = cx.theme();
    h_flex()
        .h_full()
        .child(control(
            "minimize",
            "Minimize",
            IconName::WindowMinimize,
            WindowControlArea::Min,
            theme.secondary_hover,
            theme.secondary_foreground,
        ))
        .child(control(
            "close",
            "Close",
            IconName::WindowClose,
            WindowControlArea::Close,
            theme.danger,
            theme.danger_foreground,
        ))
}

pub fn nav_content(icon: IconName, label: String) -> Div {
    h_flex()
        .w_full()
        .gap_2()
        .child(Icon::new(icon).size_4())
        .child(label)
}

fn sub_item(icon: impl IntoElement, name: String, count: usize, cx: &App) -> Div {
    h_flex()
        .w_full()
        .gap_2()
        .pl_4()
        .child(icon)
        .child(div().flex_1().min_w_0().truncate().child(name))
        .child(
            div()
                .flex_none()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(count.to_string()),
        )
}

pub fn submit_button(id: &'static str, label: &'static str, busy: bool) -> Button {
    Button::new(id)
        .primary()
        .large()
        .w_full()
        .label(label)
        .loading(busy)
        .disabled(busy)
}
