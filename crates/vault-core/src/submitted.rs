use serde::{Deserialize, Serialize};

use crate::{Entry, EntryId, Error, Result, Secret, VaultData, Website};

pub const GENERATED_KEPT: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeneratedPassword {
    pub password: Secret,
    pub website: String,
    pub created_at: u64,
}

pub struct SubmittedLogin<'a> {
    pub website: &'a Website,
    pub username: &'a str,
    pub password: &'a Secret,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Novelty {
    Known,
    New,
    Changed(Vec<EntryId>),
}

impl SubmittedLogin<'_> {
    fn is_by(&self, entry: &Entry) -> bool {
        self.username.to_lowercase() == entry.username.to_lowercase()
    }
}

impl VaultData {
    pub fn novelty_of(&self, login: &SubmittedLogin) -> Novelty {
        if self.never_save.contains(&login.website.host()) {
            return Novelty::Known;
        }
        let saved = self.logins_for(login.website);
        let nameless = login.username.is_empty();
        if saved.iter().any(|entry| {
            entry.password == *login.password
                && (nameless || entry.username.is_empty() || login.is_by(entry))
        }) {
            return Novelty::Known;
        }
        let fit = |entry: &Entry| login.website.fit(&entry.url);
        let changed: Vec<&Entry> = saved
            .into_iter()
            .filter(|entry| !entry.password.is_empty())
            .filter(|entry| nameless || login.is_by(entry))
            .collect();
        let Some(best) = changed.first().map(|entry| fit(entry)) else {
            return Novelty::New;
        };
        let closest = changed.iter().filter(|entry| fit(entry) == best);
        Novelty::Changed(closest.map(|entry| entry.id).collect())
    }

    pub fn save_login(&mut self, login: &SubmittedLogin, now: u64) -> Result<EntryId> {
        if self.novelty_of(login) == Novelty::Known {
            let saved = self.logins_for(login.website);
            let known = saved
                .into_iter()
                .find(|entry| entry.password == *login.password);
            if let Some(entry) = known {
                return Ok(entry.id);
            }
        }
        let mut entry = Entry::new(login.website.host(), now)?;
        entry.url = login.website.origin();
        entry.username = login.username.to_owned();
        entry.password = login.password.clone();
        let id = entry.id;
        self.upsert(entry, now);
        Ok(id)
    }

    pub fn change_password(&mut self, id: EntryId, login: &SubmittedLogin, now: u64) -> Result<()> {
        let mut entry = self
            .logins_for(login.website)
            .into_iter()
            .find(|entry| entry.id == id)
            .cloned()
            .ok_or(Error::EntryNotFound)?;
        entry.password = login.password.clone();
        if entry.username.is_empty() {
            entry.username = login.username.to_owned();
        }
        self.upsert(entry, now);
        Ok(())
    }

    pub fn never_save_for(&mut self, website: &Website) {
        let host = website.host();
        if !self.never_save.contains(&host) {
            self.never_save.push(host);
        }
    }

    pub fn remember_generated(&mut self, password: &Secret, website: &Website, now: u64) {
        let generated = GeneratedPassword {
            password: password.clone(),
            website: website.host(),
            created_at: now,
        };
        self.generated.insert(0, generated);
        self.generated.truncate(GENERATED_KEPT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn website(address: &str) -> Website {
        Website::parse(address).unwrap()
    }

    fn novelty(data: &VaultData, page: &str, username: &str, password: &str) -> Novelty {
        data.novelty_of(&SubmittedLogin {
            website: &website(page),
            username,
            password: &password.into(),
        })
    }

    fn save(data: &mut VaultData, page: &str, username: &str, password: &str) -> EntryId {
        let login = SubmittedLogin {
            website: &website(page),
            username,
            password: &password.into(),
        };
        data.save_login(&login, 5).unwrap()
    }

    #[test]
    fn a_submitted_login_is_compared_with_the_saved_ones() {
        let page = "https://www.example.com/signup?token=1";
        let mut data = VaultData::default();
        assert_eq!(novelty(&data, page, "anna", "one"), Novelty::New);
        let anna = save(&mut data, page, "anna", "one");
        let entry = data.get(anna).unwrap();
        assert_eq!(
            (entry.title.as_str(), entry.url.as_str()),
            ("example.com", "https://www.example.com")
        );

        for username in ["anna", "ANNA", ""] {
            assert_eq!(novelty(&data, page, username, "one"), Novelty::Known);
        }
        assert_eq!(save(&mut data, page, "anna", "one"), anna);
        assert_eq!(novelty(&data, page, "ben", "one"), Novelty::New);
        assert_eq!(
            novelty(&data, page, "anna", "two"),
            Novelty::Changed(vec![anna])
        );
        let ben = save(&mut data, page, "ben", "b");
        assert_eq!(
            novelty(&data, page, "", "two"),
            Novelty::Changed(vec![anna, ben])
        );
        assert_eq!(
            novelty(&data, "https://example.org", "anna", "one"),
            Novelty::New
        );

        let shop = "https://shop.example.com";
        assert_eq!(
            novelty(&data, shop, "anna", "two"),
            Novelty::Changed(vec![anna])
        );
        let other = save(&mut data, shop, "anna", "three");
        assert_ne!(other, anna);
        assert_eq!(
            novelty(&data, shop, "anna", "two"),
            Novelty::Changed(vec![other])
        );
        assert_eq!(
            novelty(&data, page, "anna", "two"),
            Novelty::Changed(vec![anna])
        );
    }

    #[test]
    fn a_changed_password_only_reaches_logins_of_that_website() {
        let mut data = VaultData::default();
        let id = save(&mut data, "https://example.com", "", "one");
        let change = |address: &str, data: &mut VaultData| {
            let login = SubmittedLogin {
                website: &website(address),
                username: "anna",
                password: &"two".into(),
            };
            data.change_password(id, &login, 9)
        };
        assert!(change("https://evil.test", &mut data).is_err());
        assert_eq!(data.get(id).unwrap().password, "one".into());
        change("https://example.com", &mut data).unwrap();
        let entry = data.get(id).unwrap();
        assert_eq!(entry.username, "anna");
        assert_eq!(entry.password, "two".into());
        assert_eq!(entry.old_passwords[0].password, "one".into());
    }

    #[test]
    fn some_websites_are_never_asked_about() {
        let mut data = VaultData::default();
        data.never_save_for(&website("https://www.bank.test/login"));
        data.never_save_for(&website("https://bank.test"));
        assert_eq!(data.never_save, ["bank.test"]);
        assert_eq!(
            novelty(&data, "https://bank.test/x", "a", "b"),
            Novelty::Known
        );
        assert_eq!(
            novelty(&data, "https://my.bank.test", "a", "b"),
            Novelty::New
        );
    }

    #[test]
    fn generated_passwords_are_kept_until_they_are_saved() {
        let page = website("https://example.com/signup");
        let mut data = VaultData::default();
        for number in 0..30 {
            data.remember_generated(&format!("secret {number}").as_str().into(), &page, number);
        }
        assert_eq!(data.generated.len(), GENERATED_KEPT);
        assert_eq!(data.generated[0].website, "example.com");
        let json = serde_json::to_string(&data).unwrap();
        assert_eq!(serde_json::from_str::<VaultData>(&json).unwrap(), data);
        save(&mut data, "https://example.com", "anna", "secret 29");
        assert_eq!(data.generated.len(), GENERATED_KEPT - 1);
        assert_eq!(data.generated[0].password, "secret 28".into());
    }
}
