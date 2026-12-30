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
    url: String,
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
            .filter(|entries| {
                entries
                    .iter()
                    .map(|entry| account(entry))
                    .collect::<BTreeSet<_>>()
                    .len()
                    > 1
            })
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
                url: entry.url.clone(),
                username: entry.username.clone(),
                password: entry.password.clone(),
            })
            .collect()
    }
}

fn account(entry: &Candidate) -> (String, String) {
    let place = domain(&entry.url).unwrap_or_else(|| entry.title.to_lowercase());
    (place, entry.username.to_lowercase())
}

fn weakness(entry: &Candidate) -> Option<Weakness> {
    let place = site(&entry.url);
    let known = [entry.title.as_str(), entry.username.as_str(), &place];
    let known: Vec<&str> = known
        .into_iter()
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
