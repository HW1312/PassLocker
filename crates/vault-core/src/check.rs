use std::collections::{BTreeSet, HashMap};

use zxcvbn::{Score, zxcvbn};

use crate::{EntryId, Secret, VaultData, import::site, website::domain};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Weakness {
    VeryEasy,
    Easy,
}

#[derive(Clone, Debug)]
pub struct Candidate {
    id: EntryId,
    title: String,
    websites: Vec<String>,
    username: String,
    password: Secret,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PasswordCheck {
    pub checked: usize,
    pub reused: Vec<Vec<EntryId>>,
    pub weak: Vec<(EntryId, Weakness)>,
}

impl PasswordCheck {
    pub fn of(logins: &[Candidate]) -> Self {
        let mut weak: Vec<_> = logins
            .iter()
            .filter_map(|entry| Some((entry.id, weakness(entry)?)))
            .collect();
        weak.sort_by_key(|(_, weakness)| *weakness);

        let mut by_password: HashMap<&str, Vec<&Candidate>> = HashMap::new();
        for entry in logins {
            by_password
                .entry(entry.password.expose())
                .or_default()
                .push(entry);
        }
        let mut reused: Vec<Vec<&Candidate>> = by_password
            .into_values()
            .filter(|entries| count_accounts(entries) > 1)
            .collect();
        reused.sort_by_cached_key(|entries| {
            (
                std::cmp::Reverse(entries.len()),
                entries[0].title.to_lowercase(),
                entries[0].id,
            )
        });
        let ids = |entries: Vec<&Candidate>| entries.into_iter().map(|entry| entry.id).collect();
        Self {
            checked: logins.len(),
            reused: reused.into_iter().map(ids).collect(),
            weak,
        }
    }
}

impl VaultData {
    pub fn passwords_to_check(&self) -> Vec<Candidate> {
        let logins = self.search("", false).into_iter();
        logins
            .filter(|entry| !entry.is_secret() && !entry.password.is_empty())
            .map(|entry| Candidate {
                id: entry.id,
                title: entry.title.clone(),
                websites: entry.websites().cloned().collect(),
                username: entry.username.clone(),
                password: entry.password.clone(),
            })
            .collect()
    }
}

/// Entries that share a website and the username belong to the same account.
fn count_accounts(entries: &[&Candidate]) -> usize {
    let mut accounts: Vec<BTreeSet<(String, String)>> = Vec::new();
    for entry in entries {
        let username = entry.username.to_lowercase();
        let places = entry.websites.iter().filter_map(|url| domain(url));
        let mut own: BTreeSet<_> = places.map(|place| (place, username.clone())).collect();
        if own.is_empty() {
            own.insert((entry.title.to_lowercase(), username));
        }
        accounts.retain(|other| {
            let is_other = other.is_disjoint(&own);
            if !is_other {
                own.extend(other.iter().cloned());
            }
            is_other
        });
        accounts.push(own);
    }
    accounts.len()
}

fn weakness(entry: &Candidate) -> Option<Weakness> {
    let places: Vec<String> = entry.websites.iter().map(|url| site(url)).collect();
    let known: Vec<&str> = [entry.title.as_str(), entry.username.as_str()]
        .into_iter()
        .chain(places.iter().map(String::as_str))
        .flat_map(|text| std::iter::once(text).chain(text.split(['.', '@', ' ', '-', '_'])))
        .filter(|text| text.len() > 2)
        .collect();
    match zxcvbn(entry.password.expose(), &known).score() {
        Score::Zero | Score::One => Some(Weakness::VeryEasy),
        Score::Two => Some(Weakness::Easy),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Entry;
    use crate::generator::{PasswordOptions, passphrase, password};

    fn add(
        data: &mut VaultData,
        title: &str,
        url: &str,
        username: &str,
        password: &str,
    ) -> EntryId {
        let mut entry = Entry::new(title, 1).unwrap();
        entry.url = url.into();
        entry.username = username.into();
        entry.password = password.into();
        let id = entry.id;
        data.upsert(entry, 1);
        id
    }

    #[test]
    fn one_account_on_several_websites_is_no_reuse() {
        let mut data = VaultData::default();
        add(&mut data, "A", "https://amazon.de", "anna", "x");
        add(&mut data, "B", "https://amazon.com", "anna", "x");
        let check = |data: &VaultData| PasswordCheck::of(&data.passwords_to_check()).reused.len();
        assert_eq!(check(&data), 1);
        let both = add(&mut data, "C", "https://amazon.de", "anna", "x");
        data.get_mut(both).unwrap().more_urls = vec!["https://amazon.com".into()];
        assert_eq!(check(&data), 0);
        add(&mut data, "D", "https://shop.test", "anna", "x");
        assert_eq!(check(&data), 1);
    }

    #[test]
    fn guessable_passwords_are_found_and_generated_ones_are_not() {
        let mut data = VaultData::default();
        let common = add(&mut data, "Shop", "shop.test", "anna", "password1");
        let own_name = add(&mut data, "Blumenladen", "", "anna", "Blumenladen1");
        for index in 0..20 {
            let strong = password(&PasswordOptions::default()).unwrap();
            add(&mut data, &format!("A{index}"), "", "", strong.expose());
            let words = passphrase(4, "-").unwrap();
            add(&mut data, &format!("B{index}"), "", "", words.expose());
        }
        add(&mut data, "No password", "x.test", "anna", "");
        let check = PasswordCheck::of(&data.passwords_to_check());
        assert_eq!(check.checked, 42);
        assert!(check.reused.is_empty());
        let weak: BTreeSet<_> = check.weak.iter().map(|(id, _)| *id).collect();
        assert_eq!(weak, BTreeSet::from([common, own_name]));
    }

    #[test]
    fn the_same_account_saved_twice_is_not_reuse() {
        let mut data = VaultData::default();
        add(
            &mut data,
            "A",
            "https://accounts.shop.test",
            "anna",
            "same one",
        );
        add(&mut data, "B", "shop.test", "Anna", "same one");
        assert!(
            PasswordCheck::of(&data.passwords_to_check())
                .reused
                .is_empty()
        );
        let other = add(&mut data, "C", "bank.test", "anna", "same one");
        let reused = PasswordCheck::of(&data.passwords_to_check()).reused;
        assert_eq!((reused.len(), reused[0].len()), (1, 3));
        data.move_to_trash(other, 2).unwrap();
        assert!(
            PasswordCheck::of(&data.passwords_to_check())
                .reused
                .is_empty()
        );
    }
}
