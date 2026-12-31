use std::{
    collections::{BTreeSet, HashMap},
    ops::Range,
};

use zxcvbn::{Score, zxcvbn};

use crate::{EntryId, Secret, VaultData, import::site, website::domain};

const SHORTEST_NAME: usize = 5;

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Similar {
    pub id: EntryId,
    pub used_elsewhere: usize,
    pub difference: Range<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PasswordCheck {
    pub checked: usize,
    pub reused: Vec<Vec<EntryId>>,
    pub weak: Vec<(EntryId, Weakness)>,
    pub similar: Vec<[Similar; 2]>,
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
        let similar = similar(logins, by_password.values());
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
            similar,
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

/// Logins for one website with the same password whose usernames differ by a typo.
fn similar<'a>(
    logins: &[Candidate],
    by_password: impl Iterator<Item = &'a Vec<&'a Candidate>>,
) -> Vec<[Similar; 2]> {
    let mut uses: HashMap<String, usize> = HashMap::new();
    for entry in logins {
        *uses.entry(entry.username.to_lowercase()).or_default() += 1;
    }
    let mut found = Vec::new();
    for entries in by_password.filter(|entries| entries.len() > 1) {
        let places: Vec<BTreeSet<String>> = entries
            .iter()
            .map(|entry| {
                entry
                    .websites
                    .iter()
                    .filter_map(|url| domain(url))
                    .collect()
            })
            .collect();
        for (index, first) in entries.iter().enumerate() {
            for (other, second) in entries.iter().enumerate().skip(index + 1) {
                if places[index].is_disjoint(&places[other]) {
                    continue;
                }
                let Some((in_first, in_second)) = typo(&first.username, &second.username) else {
                    continue;
                };
                let side = |entry: &Candidate, difference| Similar {
                    id: entry.id,
                    used_elsewhere: uses[&entry.username.to_lowercase()] - 1,
                    difference,
                };
                let mut pair = [side(first, in_first), side(second, in_second)];
                pair.sort_by_key(|side| std::cmp::Reverse(side.used_elsewhere));
                found.push((first.title.to_lowercase(), pair));
            }
        }
    }
    found.sort_by(|(a, first), (b, second)| (a, first[0].id).cmp(&(b, second[0].id)));
    found.into_iter().map(|(_, pair)| pair).collect()
}

/// Where two names differ if one letter is wrong, missing or swapped with the next.
/// Numbers do not count: anna1 and anna2 are usually two accounts.
fn typo(first: &str, second: &str) -> Option<(Range<usize>, Range<usize>)> {
    let letters = |text: &str| -> Vec<(usize, char)> { text.char_indices().collect() };
    let (a, b) = (letters(first), letters(second));
    let shorter = a.len().min(b.len());
    if shorter < SHORTEST_NAME || a.len().abs_diff(b.len()) > 1 {
        return None;
    }
    let same = |(x, y): (&(usize, char), &(usize, char))| x.1.to_lowercase().eq(y.1.to_lowercase());
    let start = a.iter().zip(&b).take_while(|pair| same(*pair)).count();
    let end = a.iter().rev().zip(b.iter().rev());
    let end = end
        .take(shorter - start)
        .take_while(|pair| same(*pair))
        .count();
    let (left, right) = (&a[start..a.len() - end], &b[start..b.len() - end]);
    let is_typo = match (left, right) {
        ([_], [_]) | ([_], []) | ([], [_]) => true,
        ([a, b], [c, d]) => same((a, d)) && same((b, c)),
        _ => false,
    };
    if !is_typo
        || left
            .iter()
            .chain(right)
            .any(|(_, letter)| letter.is_numeric())
    {
        return None;
    }
    let range = |letters: &[(usize, char)], part: &[(usize, char)], text: &str| {
        let from = letters.get(start).map_or(text.len(), |(at, _)| *at);
        from..part
            .last()
            .map_or(from, |(at, letter)| at + letter.len_utf8())
    };
    Some((range(&a, left, first), range(&b, right, second)))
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
    fn one_wrong_letter_is_a_typo_but_another_number_is_not() {
        let parts = |a: &'static str, b: &'static str| {
            typo(a, b).map(|(left, right)| (&a[left], &b[right]))
        };
        assert_eq!(
            parts("vater123@x.test", "vatee123@x.test"),
            Some(("r", "e"))
        );
        assert_eq!(parts("Annika", "anika"), Some(("n", "")));
        assert_eq!(parts("anna@x.tes", "anna@x.test"), Some(("", "t")));
        assert_eq!(parts("jürgen", "jrügen"), Some(("ür", "rü")));
        assert_eq!(parts("käthe.m", "kathe.m"), Some(("ä", "a")));
        for (a, b) in [
            ("annika", "ANNIKA"),
            ("annika1", "annika2"),
            ("annika", "annika2"),
            ("annika", "monika"),
            ("anna", "anne"),
            ("", ""),
            ("annika", ""),
        ] {
            assert_eq!(parts(a, b), None, "{a} {b}");
        }
    }

    #[test]
    fn a_typo_is_only_suspected_for_one_website_and_password() {
        let mut data = VaultData::default();
        let wrong = add(
            &mut data,
            "A",
            "https://my.shop.test/new",
            "vatee@x.test",
            "x",
        );
        let right = add(&mut data, "B", "https://my.shop.test", "vater@x.test", "x");
        add(&mut data, "C", "bank.test", "Vater@x.test", "y");
        let similar = |data: &VaultData| PasswordCheck::of(&data.passwords_to_check()).similar;
        let side = |id, used_elsewhere| Similar {
            id,
            used_elsewhere,
            difference: 4..5,
        };
        assert_eq!(similar(&data), [[side(right, 1), side(wrong, 0)]]);

        data.get_mut(wrong).unwrap().url = "https://forum.test".into();
        assert!(similar(&data).is_empty());
        data.get_mut(wrong).unwrap().url = "shop.test".into();
        assert_eq!(similar(&data).len(), 1);
        data.get_mut(wrong).unwrap().password = "z".into();
        assert!(similar(&data).is_empty());
        data.get_mut(wrong).unwrap().password = "x".into();
        data.move_to_trash(wrong, 2).unwrap();
        assert!(similar(&data).is_empty());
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
