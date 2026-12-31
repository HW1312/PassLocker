use std::collections::HashMap;

use zeroize::Zeroize;

use crate::{
    Entry, EntryId, Error, Result, Secret, Source, VaultData,
    otp::{self, OtpAccount, OtpConfig},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportStatus {
    New,
    Duplicate,
    Conflict,
}

#[derive(Clone, Debug)]
pub struct ImportItem {
    pub entry: Entry,
    pub status: ImportStatus,
    pub same_as: Option<EntryId>,
    pub code_for_note: Option<Secret>,
    pub new_websites: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct ImportPreview {
    pub items: Vec<ImportItem>,
    pub empty_rows: usize,
    pub codes: usize,
}

impl ImportPreview {
    pub fn count(&self, status: ImportStatus) -> usize {
        self.items
            .iter()
            .filter(|item| item.status == status)
            .count()
    }

    pub fn unusable_codes(&self) -> usize {
        self.codes_for_notes(false)
    }

    pub fn other_codes(&self) -> usize {
        self.codes_for_notes(true)
    }

    fn codes_for_notes(&self, usable: bool) -> usize {
        self.items
            .iter()
            .filter(|item| item.code_for_note.is_some() && item.entry.otp.is_some() == usable)
            .count()
    }

    pub fn new_websites(&self) -> usize {
        self.items.iter().map(|item| item.new_websites.len()).sum()
    }

    pub fn apply(self, data: &mut VaultData, source: Option<&Source>, now: u64) -> Result<usize> {
        let mut added = 0;
        for mut item in self.items {
            if let Some(code) = &item.code_for_note {
                let entry = match item.same_as {
                    Some(id) => data.get_mut(id)?,
                    None => &mut item.entry,
                };
                entry.notes = with_code(&entry.notes, code);
            }
            let id = match item.same_as {
                Some(id) => {
                    let known = data.get_mut(id)?;
                    if known.otp.is_none() && item.entry.otp.is_some() {
                        known.otp = item.entry.otp;
                        known.updated_at = now;
                    }
                    if !item.new_websites.is_empty() {
                        known.more_urls.append(&mut item.new_websites);
                        known.updated_at = now;
                    }
                    id
                }
                None => {
                    let id = item.entry.id;
                    data.upsert(item.entry, now);
                    added += 1;
                    id
                }
            };
            if let Some(source) = source {
                data.add_source(id, source)?;
            }
        }
        if let Some(source) = source {
            data.rename_source(source);
        }
        Ok(added)
    }
}

fn with_code(notes: &Secret, code: &Secret) -> Secret {
    let line = format!("One-time code from the import: {}", code.expose());
    if notes.expose().contains(&line) {
        notes.clone()
    } else {
        Secret::new(format!("{}\n\n{line}", notes.expose()).trim_start())
    }
}

/// Other password managers join several addresses with commas, but an address
/// can contain commas too.
fn split_websites(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for part in text.split(',') {
        match found.last_mut() {
            Some(before) if !starts_address(part.trim()) => {
                before.push(',');
                before.push_str(part);
            }
            _ => found.push(part.trim_start().to_owned()),
        }
    }
    for address in &mut found {
        *address = address.trim_end_matches(',').trim().to_owned();
    }
    found.retain(|address| !address.is_empty());
    found.sort_by_key(|address| !is_web(address));
    found
}

fn is_web(address: &str) -> bool {
    let scheme = address.split_once("://").map(|(scheme, _)| scheme);
    scheme.is_none_or(|scheme| ["http", "https"].contains(&scheme.to_lowercase().as_str()))
}

fn starts_address(text: &str) -> bool {
    if let Some((scheme, _)) = text.split_once("://") {
        return scheme.starts_with(|first: char| first.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|letter| letter.is_ascii_alphanumeric() || "+-.".contains(letter));
    }
    let host = text.split(['/', '?', '#', ':']).next().unwrap_or(text);
    let is_host = host
        .chars()
        .all(|letter| letter.is_alphanumeric() || "-.".contains(letter));
    is_host && psl::domain(host.as_bytes()).is_some_and(|domain| domain.suffix().is_known())
}

#[derive(Default)]
struct Columns {
    title: Option<usize>,
    url: Option<usize>,
    username: Option<usize>,
    password: Option<usize>,
    notes: Option<usize>,
    email: Option<usize>,
    code: Option<usize>,
}

impl Columns {
    fn detect(headers: &csv::StringRecord) -> Result<Self> {
        let mut columns = Self::default();
        for (index, header) in headers.iter().enumerate() {
            let slot = match header.trim().to_lowercase().as_str() {
                "name" | "title" => &mut columns.title,
                "url" | "website" | "login_uri" => &mut columns.url,
                "username" | "login_username" => &mut columns.username,
                "password" | "login_password" => &mut columns.password,
                "note" | "notes" | "extra" => &mut columns.notes,
                "email" => &mut columns.email,
                "totp" | "login_totp" | "otpauth" | "otpurl" | "otp" => &mut columns.code,
                _ => continue,
            };
            slot.get_or_insert(index);
        }
        if columns.password.is_none() || (columns.url.is_none() && columns.title.is_none()) {
            return Err(Error::Import(
                "This does not look like a password export (columns url, username and password are missing).",
            ));
        }
        Ok(columns)
    }
}

pub fn preview_csv(bytes: &[u8], existing: &VaultData, now: u64) -> Result<ImportPreview> {
    let text = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let mut reader = csv::ReaderBuilder::new().from_reader(text);
    let unreadable = |_| Error::Import("The CSV file is damaged or not UTF-8 encoded.");
    let columns = Columns::detect(reader.headers().map_err(unreadable)?)?;

    let mut known: HashMap<(String, String), Vec<(Secret, EntryId)>> = HashMap::new();
    for entry in existing.active().filter(|entry| !entry.is_secret()) {
        for key in account_keys(entry) {
            let same = known.entry(key).or_default();
            same.push((entry.password.clone(), entry.id));
        }
    }

    let mut codes: HashMap<EntryId, OtpConfig> = existing
        .active()
        .filter_map(|entry| Some((entry.id, entry.otp.clone()?)))
        .collect();

    let mut preview = ImportPreview::default();
    for record in reader.records() {
        let record = record.map_err(unreadable)?;
        let field = |column: Option<usize>| column.and_then(|i| record.get(i)).unwrap_or("");
        let mut websites = split_websites(field(columns.url)).into_iter();
        let url = websites.next().unwrap_or_default();
        let username = match field(columns.username).trim() {
            "" => field(columns.email).trim(),
            username => username,
        };
        let password = field(columns.password);
        let code = field(columns.code).trim();
        if username.is_empty() && password.is_empty() && code.is_empty() {
            preview.empty_rows += 1;
            continue;
        }

        let title = match field(columns.title).trim() {
            "" => site(&url),
            title => title.to_owned(),
        };
        let mut entry = Entry::new(title, now)?;
        entry.url = url;
        entry.more_urls = websites.collect();
        entry.username = username.to_owned();
        entry.password = Secret::new(password);
        entry.otp = read_code(code);
        entry.notes = Secret::new(field(columns.notes));

        let keys = account_keys(&entry);
        let mut passwords = keys.iter().filter_map(|key| known.get(key)).flatten();
        let is_known = passwords.clone().next().is_some();
        let same_as = passwords
            .find(|(password, _)| *password == entry.password)
            .map(|(_, id)| *id);
        let status = match same_as {
            Some(_) => ImportStatus::Duplicate,
            None if is_known => ImportStatus::Conflict,
            None => ImportStatus::New,
        };
        let id = same_as.unwrap_or(entry.id);
        let mut new_websites = Vec::new();
        let websites: Vec<_> = entry.websites().cloned().collect();
        for (index, key) in keys.into_iter().enumerate() {
            let same = known.entry(key).or_default();
            if same.iter().any(|(_, known)| *known == id) {
                continue;
            }
            same.push((entry.password.clone(), id));
            if same_as.is_some() {
                new_websites.extend(websites.get(index).cloned());
            }
        }
        let had_code = codes.contains_key(&id);
        if let Some(code) = &entry.otp
            && !had_code
        {
            codes.insert(id, code.clone());
            preview.codes += 1;
        }
        let is_shown = entry.otp.is_some() && codes.get(&id) == entry.otp.as_ref();
        let code_for_note = (!is_shown && !code.is_empty()).then(|| Secret::new(code));
        preview.items.push(ImportItem {
            entry,
            status,
            same_as,
            code_for_note,
            new_websites,
        });
    }
    Ok(preview)
}

fn read_code(text: &str) -> Option<OtpConfig> {
    let mut accounts = otp::parse(text).ok()?.accounts;
    (accounts.len() == 1).then(|| accounts.remove(0).config)
}

pub fn preview_csv_file(
    path: &std::path::Path,
    existing: &VaultData,
    now: u64,
) -> Result<ImportPreview> {
    let mut bytes = std::fs::read(path)?;
    let preview = preview_csv(&bytes, existing, now);
    bytes.zeroize();
    preview
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OtpTarget {
    Attach(EntryId),
    New,
    Duplicate,
}

pub fn match_otp(accounts: Vec<OtpAccount>, data: &VaultData) -> Vec<(OtpAccount, OtpTarget)> {
    let mut known: Vec<_> = data
        .active()
        .filter_map(|entry| entry.otp.clone())
        .collect();
    let mut taken: Vec<EntryId> = Vec::new();
    let mut matched = Vec::with_capacity(accounts.len());
    for account in accounts {
        let target = if known.contains(&account.config) {
            OtpTarget::Duplicate
        } else {
            let mut candidates = data.active().filter(|entry| {
                !entry.is_secret()
                    && entry.otp.is_none()
                    && !taken.contains(&entry.id)
                    && belongs_to(&account, entry)
            });
            match (candidates.next(), candidates.next()) {
                (Some(only), None) => {
                    taken.push(only.id);
                    OtpTarget::Attach(only.id)
                }
                _ => OtpTarget::New,
            }
        };
        known.push(account.config.clone());
        matched.push((account, target));
    }
    matched
}

pub fn apply_otp(
    matched: Vec<(OtpAccount, OtpTarget)>,
    data: &mut VaultData,
    now: u64,
) -> Result<usize> {
    let mut changed = 0;
    for (account, target) in matched {
        let mut entry = match target {
            OtpTarget::Duplicate => continue,
            OtpTarget::Attach(id) => data.get(id).ok_or(Error::EntryNotFound)?.clone(),
            OtpTarget::New => {
                let title = if account.issuer.is_empty() {
                    &account.account
                } else {
                    &account.issuer
                };
                let mut entry = Entry::new(title.as_str(), now)?;
                entry.username = account.account;
                entry
            }
        };
        entry.otp = Some(account.config);
        data.upsert(entry, now);
        changed += 1;
    }
    Ok(changed)
}

fn belongs_to(account: &OtpAccount, entry: &Entry) -> bool {
    let compact = |text: &str| -> String {
        text.to_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric())
            .collect()
    };
    let issuer = compact(&account.issuer);
    issuer.chars().count() >= 3
        && entry.username.to_lowercase() == account.account.to_lowercase()
        && (entry
            .websites()
            .any(|url| compact(&site(url)).contains(&issuer))
            || compact(&entry.title).contains(&issuer))
}

/// One for every website, in the same order.
fn account_keys(entry: &Entry) -> Vec<(String, String)> {
    let mut places: Vec<String> = entry.websites().map(|url| site(url)).collect();
    if places.is_empty() {
        places.push(entry.title.to_lowercase());
    }
    let username = entry.username.to_lowercase();
    let keys = places.into_iter().map(|place| (place, username.clone()));
    keys.collect()
}

pub fn site(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host = host
        .rsplit_once('@')
        .map_or(host, |(_, host)| host)
        .to_lowercase();
    host.strip_prefix("www.")
        .map_or(host.clone(), str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHROME: &str = "name,url,username,password,note\n\
        example.com,https://www.example.com/login,anna@example.com,\"pa\"\"ss,wort\",\n\
        shop.test,https://shop.test/,anna,secret1,\"Line 1\nLine 2\"\n\
        empty.test,https://empty.test/,,,\n";

    fn statuses(preview: &ImportPreview) -> Vec<ImportStatus> {
        preview.items.iter().map(|item| item.status).collect()
    }

    #[test]
    fn reads_quoted_fields_and_multiline_notes() {
        let preview = preview_csv(CHROME.as_bytes(), &VaultData::default(), 1).unwrap();
        assert_eq!(preview.empty_rows, 1);
        assert_eq!(statuses(&preview), [ImportStatus::New, ImportStatus::New]);
        assert_eq!(preview.items[0].entry.password.expose(), "pa\"ss,wort");
        assert_eq!(preview.items[1].entry.notes.expose(), "Line 1\nLine 2");
    }

    #[test]
    fn second_browser_only_adds_what_is_new() {
        let mut data = VaultData::default();
        assert_eq!(
            preview_csv(CHROME.as_bytes(), &data, 1)
                .unwrap()
                .apply(&mut data, None, 1)
                .unwrap(),
            2
        );

        let edge = "\u{feff}name,url,username,password,note\r\n\
            Example,https://example.com/account?x=1,Anna@Example.com,\"pa\"\"ss,wort\",\r\n\
            shop.test,https://shop.test/,anna,secret2,\r\n\
            new.test,https://new.test/,anna,x,\r\n\
            new.test,https://new.test/elsewhere,anna,x,\r\n";
        let preview = preview_csv(edge.as_bytes(), &data, 2).unwrap();
        assert_eq!(
            statuses(&preview),
            [
                ImportStatus::Duplicate,
                ImportStatus::Conflict,
                ImportStatus::New,
                ImportStatus::Duplicate
            ]
        );
        assert_eq!(preview.apply(&mut data, None, 2).unwrap(), 2);
        assert_eq!(data.active().count(), 4);
    }

    #[test]
    fn codes_come_along_from_other_password_managers() {
        let secret = "JBSWY3DPEHPK3PXP";
        let bitwarden = format!(
            "folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,login_totp\n\
            ,,login,Shop,Hi,,0,\"https://shop.de/a,b,https://shop.com\",anna,one,{secret}\n\
            ,,login,Mail,,,0,https://mail.test,anna,two,\n\
            ,,login,Steam,Hi,,0,https://steam.test,anna,three,steam://{secret}\n\
            ,,note,Text,Hello,,0,,,,\n"
        );
        let mut data = VaultData::default();
        let old = "url,username,password\nhttps://shop.de/a,anna,one\n\
            https://steam.test,anna,three\n";
        let preview = preview_csv(old.as_bytes(), &data, 1).unwrap();
        assert_eq!((preview.codes, preview.unusable_codes()), (0, 0));
        preview.apply(&mut data, None, 1).unwrap();

        let preview = preview_csv(bitwarden.as_bytes(), &data, 2).unwrap();
        assert_eq!((preview.codes, preview.unusable_codes()), (1, 1));
        assert_eq!((preview.empty_rows, preview.items.len()), (1, 3));
        assert_eq!(preview.apply(&mut data, None, 2).unwrap(), 1);
        let entry = |data: &VaultData, name: &str| data.search(name, false)[0].clone();
        assert!(entry(&data, "shop.de").otp.is_some());
        assert_eq!(
            entry(&data, "steam").notes.expose(),
            format!("One-time code from the import: steam://{secret}")
        );
        let again = preview_csv(bitwarden.as_bytes(), &data, 3).unwrap();
        assert_eq!(again.codes, 0);
        let before = data.clone();
        assert_eq!(again.apply(&mut data, None, 3).unwrap(), 0);
        assert_eq!(data, before);

        let mut fresh = VaultData::default();
        preview_csv(bitwarden.as_bytes(), &fresh, 1)
            .unwrap()
            .apply(&mut fresh, None, 1)
            .unwrap();
        let shop = entry(&fresh, "shop");
        assert_eq!(shop.url, "https://shop.de/a,b");
        assert_eq!(shop.more_urls, ["https://shop.com"]);
        assert!(
            entry(&fresh, "steam")
                .notes
                .expose()
                .starts_with("Hi\n\nOne-time code")
        );
    }

    #[test]
    fn several_addresses_are_told_apart_from_commas_in_one() {
        for (text, expected) in [
            (
                "https://a.com, https://b.com",
                vec!["https://a.com", "https://b.com"],
            ),
            (
                "androidapp://com.shop,https://shop.com",
                vec!["https://shop.com", "androidapp://com.shop"],
            ),
            ("shop.de,shop.com/login", vec!["shop.de", "shop.com/login"]),
            ("https://a.com/x,y?z=1,2", vec!["https://a.com/x,y?z=1,2"]),
            ("https://a.com/x,1.2.html", vec!["https://a.com/x,1.2.html"]),
            ("https://a.com,", vec!["https://a.com"]),
            ("", vec![]),
        ] {
            assert_eq!(split_websites(text), expected, "{text}");
        }
    }

    #[test]
    fn nothing_of_a_known_login_gets_lost() {
        let (old, new) = ("JBSWY3DPEHPK3PXP", "GEZDGNBVGY3TQOJQ");
        let mut data = VaultData::default();
        let import = |data: &mut VaultData, rows: &str| {
            let csv = format!("url,username,password,totp\n{rows}");
            let preview = preview_csv(csv.as_bytes(), data, 1).unwrap();
            let seen = (preview.codes, preview.other_codes(), preview.new_websites());
            (seen, preview.apply(data, None, 2).unwrap())
        };
        let first = format!("https://shop.de,anna,x,{old}\n");
        assert_eq!(import(&mut data, &first), ((1, 0, 0), 1));
        let second = format!("\"https://shop.de,https://shop.com\",anna,x,{new}\n");
        assert_eq!(import(&mut data, &second), ((0, 1, 1), 0));
        let entry = data.search("shop", false)[0].clone();
        assert_eq!(entry.more_urls, ["https://shop.com"]);
        assert_eq!(entry.otp, read_code(old));
        assert!(entry.notes.expose().contains(new));

        let before = data.clone();
        assert_eq!(import(&mut data, &second), ((0, 1, 0), 0));
        assert_eq!(
            import(&mut data, "https://www.shop.com/a,Anna,x,\n"),
            ((0, 0, 0), 0)
        );
        assert_eq!(data, before);
    }

    #[test]
    fn every_manager_names_its_columns_differently() {
        let code = "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&digits=8";
        for csv in [
            format!("Group,Title,Username,Password,URL,Notes,TOTP\nRoot,A,anna,x,a.test,,{code}\n"),
            format!("Title,Url,Username,Password,OTPAuth,Notes\nA,a.test,anna,x,{code},\n"),
            format!("url,username,password,totp,extra,name\na.test,anna,x,{code},,A\n"),
            format!(
                "type,name,url,email,username,password,note,totp\nlogin,A,a.test,anna,,x,,{code}\n"
            ),
        ] {
            let mut data = VaultData::default();
            let preview = preview_csv(csv.as_bytes(), &data, 1).unwrap();
            assert_eq!(preview.codes, 1, "{csv}");
            preview.apply(&mut data, None, 1).unwrap();
            let entry = data.search("a.test", false)[0];
            assert_eq!(
                (entry.title.as_str(), entry.username.as_str()),
                ("A", "anna")
            );
            assert_eq!(entry.otp.as_ref().unwrap().digits, 8);
        }
    }

    #[test]
    fn sources_group_entries_by_browser_profile() {
        let source = |browser: &str, name: &str| Source {
            browser: browser.into(),
            profile: "Default".into(),
            name: name.into(),
        };
        let import = |data: &mut VaultData, csv: &str, source: &Source| {
            let preview = preview_csv(csv.as_bytes(), data, 1).unwrap();
            preview.apply(data, Some(source), 1).unwrap()
        };
        let mut data = VaultData::default();
        let (chrome, brave) = (source("Chrome", "Personal"), source("Brave", "Work"));
        assert_eq!(import(&mut data, CHROME, &chrome), 2);
        let csv = "url,username,password\nhttps://shop.test/,anna,secret1\n\
            https://shop.test/x,anna,secret1\nhttps://new.test/,anna,x\n";
        assert_eq!(import(&mut data, csv, &brave), 1);
        assert_eq!(data.sources(), [(brave.clone(), 2), (chrome.clone(), 2)]);
        let shared = data.search("shop.test", false)[0];
        assert!(shared.is_from(&chrome) && shared.is_from(&brave));
        assert_eq!(shared.sources.len(), 2);

        let renamed = source("Chrome", "Home");
        assert_eq!(import(&mut data, CHROME, &renamed), 0);
        assert_eq!(data.sources(), [(brave, 2), (renamed, 2)]);
    }

    #[test]
    fn password_case_and_spaces_are_preserved() {
        let csv = "url,username,password\nhttps://a.test,u, Aa \nhttps://a.test,u, aa \n";
        let preview = preview_csv(csv.as_bytes(), &VaultData::default(), 1).unwrap();
        assert_eq!(preview.items[0].entry.password.expose(), " Aa ");
        assert_eq!(
            statuses(&preview),
            [ImportStatus::New, ImportStatus::Conflict]
        );
    }

    #[test]
    fn foreign_or_broken_files_are_rejected_as_a_whole() {
        let empty = VaultData::default();
        assert!(preview_csv(b"date,amount\n2026,5\n", &empty, 1).is_err());
        assert!(preview_csv(b"", &empty, 1).is_err());
        assert!(preview_csv(b"url,username,password\na,b,c\na,b\n", &empty, 1).is_err());
        assert!(preview_csv(b"url,username,password\na,b,\xff\n", &empty, 1).is_err());
    }

    #[test]
    fn otp_accounts_attach_only_when_unambiguous() {
        let mut data = VaultData::default();
        let csv = "name,url,username,password\n\
            github.com,https://github.com/login,anna,x\n\
            Mail,https://mail.test/,anna,x\n\
            Mail,https://mail.test/old,anna,y\n";
        preview_csv(csv.as_bytes(), &data, 1)
            .unwrap()
            .apply(&mut data, None, 1)
            .unwrap();
        let account = |issuer: &str, account: &str, secret: &str| OtpAccount {
            issuer: issuer.into(),
            account: account.into(),
            config: crate::otp::OtpConfig::from_base32(secret).unwrap(),
        };
        let accounts = vec![
            account("GitHub", "Anna", "AAAAAAAAAAAAAAAA"),
            account("GitHub", "anna", "BBBBBBBBBBBBBBBB"),
            account("Mail", "anna", "CCCCCCCCCCCCCCCC"),
            account("GitHub", "bert", "AAAAAAAAAAAAAAAA"),
        ];
        let matched = match_otp(accounts.clone(), &data);
        let targets: Vec<_> = matched.iter().map(|(_, target)| *target).collect();
        assert!(matches!(
            targets[..],
            [
                OtpTarget::Attach(_),
                OtpTarget::New,
                OtpTarget::New,
                OtpTarget::Duplicate
            ]
        ));
        assert_eq!(apply_otp(matched, &mut data, 2).unwrap(), 3);
        assert_eq!(data.active().count(), 5);
        assert_eq!(data.search("github.com", false)[0].password.expose(), "x");
        assert_eq!(
            apply_otp(match_otp(accounts, &data), &mut data, 3).unwrap(),
            0
        );
    }

    #[test]
    fn secrets_are_never_mixed_up_with_logins() {
        let mut data = VaultData::default();
        let mut key = Entry::new("example.com", 1).unwrap();
        key.kind = crate::EntryKind::ApiKey;
        key.url = "https://example.com".into();
        key.username = "anna@example.com".into();
        data.upsert(key, 1);
        let preview = preview_csv(CHROME.as_bytes(), &data, 2).unwrap();
        assert_eq!(preview.count(ImportStatus::New), 2);
        let account = OtpAccount {
            issuer: "Example".into(),
            account: "anna@example.com".into(),
            config: crate::otp::parse("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP")
                .unwrap()
                .accounts
                .remove(0)
                .config,
        };
        assert_eq!(match_otp(vec![account], &data)[0].1, OtpTarget::New);
    }

    #[test]
    fn site_ignores_path_and_www_but_not_subdomain_or_port() {
        assert_eq!(site("https://www.Example.com/a?b#c"), "example.com");
        assert_eq!(site("http://user@localhost:8080/x"), "localhost:8080");
        assert_ne!(site("https://a.example.com"), site("https://b.example.com"));
    }
}
