use serde::{Deserialize, Serialize};

use crate::{Attachment, Error, GeneratedPassword, Result, Secret, otp::OtpConfig, random_bytes};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct EntryId([u8; 16]);

impl EntryId {
    pub fn generate() -> Result<Self> {
        random_bytes().map(Self)
    }
}

impl From<EntryId> for String {
    fn from(id: EntryId) -> Self {
        data_encoding::HEXLOWER.encode(&id.0)
    }
}

impl TryFrom<String> for EntryId {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        data_encoding::HEXLOWER
            .decode(value.as_bytes())
            .ok()
            .and_then(|bytes| bytes.try_into().ok())
            .map(Self)
            .ok_or("invalid entry ID")
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub browser: String,
    pub profile: String,
    pub name: String,
}

impl Source {
    pub fn is_same_profile(&self, other: &Self) -> bool {
        self.browser == other.browser && self.profile == other.profile
    }
}

/// The names in the file must never change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    #[default]
    Login,
    Card,
    Wifi,
    Identity,
    Note,
    ApiKey,
    Token,
    OauthClient,
    SshKey,
    Env,
    Database,
    Server,
    RecoveryCodes,
    Other,
}

impl EntryKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Login => "Password",
            Self::Card => "Payment card",
            Self::Wifi => "Wi-Fi",
            Self::Identity => "ID document",
            Self::Note => "Secure note",
            Self::ApiKey => "API key",
            Self::Token => "Access token",
            Self::OauthClient => "OAuth client",
            Self::SshKey => "SSH key",
            Self::Env => ".env file",
            Self::Database => "Database",
            Self::Server => "Server",
            Self::RecoveryCodes => "Recovery codes",
            Self::Other => "Other",
        }
    }

    pub fn is_everyday(self) -> bool {
        matches!(self, Self::Card | Self::Wifi | Self::Identity | Self::Note)
    }

    fn is_login(&self) -> bool {
        *self == Self::Login
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldKind {
    Text,
    Hidden,
    Block,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    pub label: String,
    pub kind: FieldKind,
    pub value: Secret,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OldPassword {
    pub password: Secret,
    pub replaced_at: u64,
}

pub const OLD_PASSWORDS_KEPT: usize = 10;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: EntryId,
    #[serde(default, skip_serializing_if = "EntryKind::is_login")]
    pub kind: EntryKind,
    pub title: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub favorite: bool,
    #[serde(default)]
    pub url: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub more_urls: Vec<String>,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: Secret,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub old_passwords: Vec<OldPassword>,
    #[serde(default)]
    pub notes: Secret,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub otp: Option<OtpConfig>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<Field>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<Attachment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<Source>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub environment: String,
    pub created_at: u64,
    pub updated_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted_at: Option<u64>,
}

impl Entry {
    pub fn new(title: impl Into<String>, now: u64) -> Result<Self> {
        Ok(Self {
            id: EntryId::generate()?,
            kind: EntryKind::Login,
            title: title.into(),
            favorite: false,
            url: String::new(),
            more_urls: Vec::new(),
            username: String::new(),
            password: Secret::default(),
            old_passwords: Vec::new(),
            notes: Secret::default(),
            otp: None,
            fields: Vec::new(),
            files: Vec::new(),
            sources: Vec::new(),
            group: String::new(),
            environment: String::new(),
            created_at: now,
            updated_at: now,
            deleted_at: None,
        })
    }

    pub fn is_secret(&self) -> bool {
        !self.kind.is_login()
    }

    pub fn websites(&self) -> impl Iterator<Item = &String> {
        std::iter::once(&self.url)
            .chain(&self.more_urls)
            .filter(|url| !url.is_empty())
    }

    pub fn is_code_only(&self) -> bool {
        self.otp.is_some() && self.password.is_empty()
    }

    pub fn is_from(&self, source: &Source) -> bool {
        self.sources
            .iter()
            .any(|other| other.is_same_profile(source))
    }

    fn keep_old_password(&mut self, before: &mut Self, now: u64) {
        self.old_passwords = std::mem::take(&mut before.old_passwords);
        if self.password == before.password {
            return;
        }
        self.old_passwords
            .retain(|old| old.password != self.password);
        if !before.password.is_empty() {
            let old = OldPassword {
                password: before.password.clone(),
                replaced_at: now,
            };
            self.old_passwords.insert(0, old);
            self.old_passwords.truncate(OLD_PASSWORDS_KEPT);
        }
    }

    fn matches(&self, needle_lowercase: &str) -> bool {
        [&self.title, &self.username, &self.group, &self.environment]
            .iter()
            .any(|field| field.to_lowercase().contains(needle_lowercase))
            || self
                .websites()
                .any(|url| url.to_lowercase().contains(needle_lowercase))
            || (self.is_secret() && self.kind.label().to_lowercase().contains(needle_lowercase))
            || self
                .files
                .iter()
                .any(|file| file.name.to_lowercase().contains(needle_lowercase))
            || self.fields.iter().any(|field| {
                field.kind == FieldKind::Text
                    && field
                        .value
                        .expose()
                        .to_lowercase()
                        .contains(needle_lowercase)
            })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultData {
    #[serde(default)]
    entries: Vec<Entry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    auto_lock_minutes: Option<u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_screenshots: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check_updates: Option<bool>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub browser_extension: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trusted_browsers: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub leave_codes_uncopied: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub never_save: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub generated: Vec<GeneratedPassword>,
}

impl VaultData {
    pub fn auto_lock_minutes(&self) -> u64 {
        self.auto_lock_minutes.unwrap_or(5).clamp(1, 60)
    }

    pub fn set_auto_lock_minutes(&mut self, minutes: u64) {
        self.auto_lock_minutes = Some(minutes);
    }

    pub fn get(&self, id: EntryId) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    pub fn active(&self) -> impl Iterator<Item = &Entry> {
        self.entries
            .iter()
            .filter(|entry| entry.deleted_at.is_none())
    }

    pub fn trashed(&self) -> impl Iterator<Item = &Entry> {
        self.entries
            .iter()
            .filter(|entry| entry.deleted_at.is_some())
    }

    pub fn search(&self, query: &str, in_trash: bool) -> Vec<&Entry> {
        let needle = query.trim().to_lowercase();
        let mut hits: Vec<_> = self
            .entries
            .iter()
            .filter(|entry| entry.deleted_at.is_some() == in_trash && entry.matches(&needle))
            .collect();
        hits.sort_by_cached_key(|entry| {
            (
                !entry.favorite,
                entry.title.to_lowercase(),
                entry.username.to_lowercase(),
            )
        });
        hits
    }

    pub fn sources(&self) -> Vec<(Source, usize)> {
        let mut found: Vec<(Source, usize)> = Vec::new();
        for source in self.active().flat_map(|entry| &entry.sources) {
            match found
                .iter_mut()
                .find(|(known, _)| known.is_same_profile(source))
            {
                Some((_, count)) => *count += 1,
                None => found.push((source.clone(), 1)),
            }
        }
        found.sort_by_cached_key(|(source, _)| {
            (
                source.browser.to_lowercase(),
                source.name.to_lowercase(),
                source.profile.clone(),
            )
        });
        found
    }

    pub fn groups(&self) -> Vec<(String, usize)> {
        let mut found: Vec<(String, usize)> = Vec::new();
        for entry in self.active().filter(|entry| !entry.group.is_empty()) {
            match found.iter_mut().find(|(name, _)| *name == entry.group) {
                Some((_, count)) => *count += 1,
                None => found.push((entry.group.clone(), 1)),
            }
        }
        found.sort_by_cached_key(|(name, _)| name.to_lowercase());
        found
    }

    pub fn rename_group(&mut self, from: &str, to: &str, now: u64) -> String {
        let to = self.known_group(to, |entry| entry.group != from);
        for entry in self.entries.iter_mut().filter(|entry| entry.group == from) {
            entry.group.clone_from(&to);
            entry.updated_at = now;
        }
        to
    }

    pub fn move_to_group(&mut self, ids: &[EntryId], group: &str, now: u64) -> Result<()> {
        let group = self.known_group(group, |_| true);
        for id in ids {
            let entry = self.get_mut(*id)?;
            if entry.group != group {
                entry.group.clone_from(&group);
                entry.updated_at = now;
            }
        }
        Ok(())
    }

    pub fn move_to_source(&mut self, ids: &[EntryId], source: Option<&Source>) -> Result<()> {
        for id in ids {
            self.get_mut(*id)?.sources = source.cloned().into_iter().collect();
        }
        Ok(())
    }

    fn known_group(&self, name: &str, counts: impl Fn(&Entry) -> bool) -> String {
        let name = name.trim();
        self.entries
            .iter()
            .filter(|entry| counts(entry))
            .find(|entry| entry.group.to_lowercase() == name.to_lowercase())
            .map_or(name, |entry| &entry.group)
            .to_owned()
    }

    pub(crate) fn add_source(&mut self, id: EntryId, source: &Source) -> Result<()> {
        let entry = self.get_mut(id)?;
        if !entry.is_from(source) {
            entry.sources.push(source.clone());
        }
        Ok(())
    }

    pub(crate) fn rename_source(&mut self, current: &Source) {
        for source in self.entries.iter_mut().flat_map(|entry| &mut entry.sources) {
            if source.is_same_profile(current) {
                source.name.clone_from(&current.name);
            }
        }
    }

    pub fn upsert(&mut self, mut entry: Entry, now: u64) {
        entry.updated_at = now;
        entry.group = self.known_group(&entry.group, |other| other.id != entry.id);
        self.generated
            .retain(|generated| generated.password != entry.password);
        match self
            .entries
            .iter_mut()
            .find(|existing| existing.id == entry.id)
        {
            Some(existing) => {
                entry.keep_old_password(existing, now);
                *existing = entry;
            }
            None => self.entries.push(entry),
        }
    }

    pub fn set_favorite(&mut self, id: EntryId, favorite: bool) -> Result<()> {
        self.get_mut(id)?.favorite = favorite;
        Ok(())
    }

    pub fn move_to_trash(&mut self, id: EntryId, now: u64) -> Result<()> {
        self.get_mut(id)?.deleted_at = Some(now);
        Ok(())
    }

    pub fn restore_from_trash(&mut self, id: EntryId) -> Result<()> {
        self.get_mut(id)?.deleted_at = None;
        Ok(())
    }

    pub fn purge(&mut self, id: EntryId) -> Result<()> {
        let index = self
            .entries
            .iter()
            .position(|entry| entry.id == id && entry.deleted_at.is_some())
            .ok_or(Error::EntryNotFound)?;
        self.entries.remove(index);
        Ok(())
    }

    pub(crate) fn get_mut(&mut self, id: EntryId) -> Result<&mut Entry> {
        self.entries
            .iter_mut()
            .find(|entry| entry.id == id)
            .ok_or(Error::EntryNotFound)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_survive_saving_and_hidden_values_are_not_searched() {
        let mut data = VaultData::default();
        let mut entry = Entry::new("Payments", 1).unwrap();
        let login = serde_json::to_string(&entry).unwrap();
        assert!(!login.contains("kind") && !login.contains("fields"));

        entry.kind = EntryKind::OauthClient;
        entry.fields = [
            (FieldKind::Text, "client-42"),
            (FieldKind::Hidden, "hush"),
            (FieldKind::Block, "line one\nline two\n"),
        ]
        .map(|(kind, value)| Field {
            label: "Label".into(),
            kind,
            value: value.into(),
        })
        .into();
        data.upsert(entry, 1);

        let json = serde_json::to_string(&data).unwrap();
        assert!(json.contains(r#""kind":"oauth_client""#));
        assert_eq!(serde_json::from_str::<VaultData>(&json).unwrap(), data);

        assert_eq!(data.search("CLIENT-42", false).len(), 1);
        assert_eq!(data.search("oauth", false).len(), 1);
        assert!(data.search("hush", false).is_empty());
        assert!(data.search("line one", false).is_empty());
    }

    #[test]
    fn replaced_passwords_are_kept_newest_first() {
        let mut data = VaultData::default();
        let mut entry = Entry::new("Shop", 1).unwrap();
        let id = entry.id;
        let old = |data: &VaultData| -> Vec<(String, u64)> {
            data.get(id)
                .unwrap()
                .old_passwords
                .iter()
                .map(|old| (old.password.expose().to_owned(), old.replaced_at))
                .collect()
        };
        data.upsert(entry.clone(), 1);
        for (password, now) in [("one", 2), ("two", 3), ("two", 4), ("three", 5)] {
            entry.password = password.into();
            data.upsert(entry.clone(), now);
        }
        assert_eq!(old(&data), [("two".into(), 5), ("one".into(), 3)]);
        assert!(data.search("two", false).is_empty());

        let json = serde_json::to_string(&data).unwrap();
        assert_eq!(serde_json::from_str::<VaultData>(&json).unwrap(), data);

        entry.password = "one".into();
        data.upsert(entry.clone(), 6);
        assert_eq!(old(&data), [("three".into(), 6), ("two".into(), 5)]);

        for now in 10..30 {
            entry.password = format!("password {now}").as_str().into();
            data.upsert(entry.clone(), now);
        }
        assert_eq!(old(&data).len(), OLD_PASSWORDS_KEPT);
        assert_eq!(old(&data)[0], ("password 28".into(), 29));
    }

    #[test]
    fn groups_are_counted_searched_and_renamed() {
        let mut data = VaultData::default();
        for (title, group, environment) in [
            ("Deploy key", "GitHub", ""),
            ("Actions token", "github ", ""),
            ("Database", "Project 1", "Staging"),
            ("Loose", "", ""),
        ] {
            let mut entry = Entry::new(title, 1).unwrap();
            assert!(!serde_json::to_string(&entry).unwrap().contains("group"));
            entry.kind = EntryKind::ApiKey;
            entry.group = group.into();
            entry.environment = environment.into();
            data.upsert(entry, 1);
        }
        let json = serde_json::to_string(&data).unwrap();
        assert_eq!(serde_json::from_str::<VaultData>(&json).unwrap(), data);
        let groups = |data: &VaultData| data.groups();
        assert_eq!(
            groups(&data),
            [("GitHub".to_owned(), 2), ("Project 1".to_owned(), 1)]
        );
        assert_eq!(data.search("staging", false).len(), 1);
        assert_eq!(data.search("github", false).len(), 2);

        assert_eq!(data.rename_group("GitHub", "GITHUB", 2), "GITHUB");
        assert_eq!(data.rename_group("Project 1", "github", 2), "GITHUB");
        assert_eq!(groups(&data), [("GITHUB".to_owned(), 3)]);
        assert_eq!(data.search("loose", false)[0].group, "");
    }

    #[test]
    fn several_entries_move_together() {
        let mut data = VaultData::default();
        let mut ids = Vec::new();
        for title in ["One", "Two", "Three"] {
            let mut entry = Entry::new(title, 1).unwrap();
            entry.group = if title == "Three" { "Work" } else { "" }.into();
            ids.push(entry.id);
            data.upsert(entry, 1);
        }
        data.move_to_group(&ids[..2], " work", 5).unwrap();
        assert_eq!(data.groups(), [("Work".to_owned(), 3)]);
        data.move_to_group(&ids[1..], "", 6).unwrap();
        assert_eq!(data.groups(), [("Work".to_owned(), 1)]);
        assert_eq!(data.get(ids[0]).unwrap().updated_at, 5);

        let source = Source {
            browser: "Chrome".into(),
            profile: "Default".into(),
            name: "Work".into(),
        };
        data.move_to_source(&ids, Some(&source)).unwrap();
        assert_eq!(data.sources(), [(source, 3)]);
        data.move_to_source(&ids[..1], None).unwrap();
        assert_eq!(data.sources()[0].1, 2);
        let unknown = EntryId::generate().unwrap();
        assert!(data.move_to_source(&[unknown], None).is_err());
    }

    #[test]
    fn more_websites_are_saved_and_searched() {
        let mut data = VaultData::default();
        let mut entry = Entry::new("Shop", 1).unwrap();
        assert!(!serde_json::to_string(&entry).unwrap().contains("more_urls"));
        entry.url = "https://shop.de".into();
        entry.more_urls = vec!["https://shop.com".into()];
        assert_eq!(entry.websites().count(), 2);
        data.upsert(entry, 1);
        assert_eq!(data.search("shop.com", false).len(), 1);
        let json = serde_json::to_string(&data).unwrap();
        assert_eq!(serde_json::from_str::<VaultData>(&json).unwrap(), data);
    }

    #[test]
    fn favorites_come_first() {
        let mut data = VaultData::default();
        let mut ids = Vec::new();
        for title in ["Apple", "Bank", "Car"] {
            let entry = Entry::new(title, 1).unwrap();
            assert!(!serde_json::to_string(&entry).unwrap().contains("favorite"));
            ids.push(entry.id);
            data.upsert(entry, 1);
        }
        data.set_favorite(ids[2], true).unwrap();
        let titles = |data: &VaultData| -> Vec<String> {
            let found = data.search("", false).into_iter();
            found.map(|entry| entry.title.clone()).collect()
        };
        assert_eq!(titles(&data), ["Car", "Apple", "Bank"]);
        let json = serde_json::to_string(&data).unwrap();
        assert_eq!(serde_json::from_str::<VaultData>(&json).unwrap(), data);
        data.set_favorite(ids[2], false).unwrap();
        assert_eq!(titles(&data), ["Apple", "Bank", "Car"]);
    }

    #[test]
    fn everyday_kinds_and_files_survive_saving() {
        for (kind, name) in [
            (EntryKind::Card, "card"),
            (EntryKind::Wifi, "wifi"),
            (EntryKind::Identity, "identity"),
            (EntryKind::Note, "note"),
        ] {
            assert!(kind.is_everyday() && !EntryKind::ApiKey.is_everyday());
            let mut entry = Entry::new("x", 1).unwrap();
            entry.kind = kind;
            entry.files = vec![Attachment::new("Scan.pdf", b"%PDF").unwrap()];
            let json = serde_json::to_string(&entry).unwrap();
            assert!(json.contains(&format!(r#""kind":"{name}""#)));
            assert_eq!(serde_json::from_str::<Entry>(&json).unwrap(), entry);
            let mut data = VaultData::default();
            data.upsert(entry, 1);
            assert_eq!(data.search("scan", false).len(), 1);
        }
    }

    #[test]
    fn auto_lock_defaults_to_five_minutes_and_stays_in_range() {
        let mut data: VaultData = serde_json::from_str(r#"{"entries":[]}"#).unwrap();
        assert_eq!(data.auto_lock_minutes(), 5);
        assert!(!data.allow_screenshots);
        assert_eq!(data.check_updates, None);
        data.set_auto_lock_minutes(30);
        let json = serde_json::to_string(&data).unwrap();
        let mut data: VaultData = serde_json::from_str(&json).unwrap();
        assert_eq!(data.auto_lock_minutes(), 30);
        data.set_auto_lock_minutes(0);
        assert_eq!(data.auto_lock_minutes(), 1);
        data.set_auto_lock_minutes(u64::MAX);
        assert_eq!(data.auto_lock_minutes(), 60);
    }
}
