use std::sync::LazyLock;

use zeroize::Zeroizing;

use crate::{Error, Result, Secret};

const LOWER: &str = "abcdefghijklmnopqrstuvwxyz";
const UPPER: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const DIGITS: &str = "0123456789";
const SYMBOLS: &str = "!#$%&*+-=?@_.:;,";
const AMBIGUOUS: &str = "Il1O0o|";

pub const MIN_LENGTH: usize = 8;
pub const MAX_LENGTH: usize = 128;
pub const MIN_WORDS: usize = 4;
pub const MAX_WORDS: usize = 12;

static WORDS: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    include_str!("../assets/eff_large_wordlist.txt")
        .lines()
        .filter_map(|line| line.split_whitespace().nth(1))
        .collect()
});

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PasswordOptions {
    pub length: usize,
    pub lower: bool,
    pub upper: bool,
    pub digits: bool,
    pub symbols: bool,
    pub avoid_ambiguous: bool,
}

impl Default for PasswordOptions {
    fn default() -> Self {
        Self {
            length: 20,
            lower: true,
            upper: true,
            digits: true,
            symbols: true,
            avoid_ambiguous: false,
        }
    }
}

impl PasswordOptions {
    fn classes(&self) -> Vec<Vec<char>> {
        [
            (self.lower, LOWER),
            (self.upper, UPPER),
            (self.digits, DIGITS),
            (self.symbols, SYMBOLS),
        ]
        .into_iter()
        .filter(|(enabled, _)| *enabled)
        .map(|(_, class)| {
            class
                .chars()
                .filter(|c| !self.avoid_ambiguous || !AMBIGUOUS.contains(*c))
                .collect()
        })
        .collect()
    }

    pub fn entropy_bits(&self) -> f64 {
        let alphabet: usize = self.classes().iter().map(Vec::len).sum();
        self.length as f64 * (alphabet.max(1) as f64).log2()
    }
}

pub fn password(options: &PasswordOptions) -> Result<Secret> {
    if !(MIN_LENGTH..=MAX_LENGTH).contains(&options.length) {
        return Err(Error::Generator(
            "The length must be between 8 and 128 characters.",
        ));
    }
    let classes = options.classes();
    if classes.is_empty() {
        return Err(Error::Generator("Select at least one character type."));
    }
    let alphabet: Vec<char> = classes.concat();
    loop {
        let mut candidate = Zeroizing::new(String::with_capacity(options.length));
        for _ in 0..options.length {
            candidate.push(alphabet[random_index(alphabet.len())?]);
        }
        if classes
            .iter()
            .all(|class| candidate.contains(class.as_slice()))
        {
            return Ok(Secret::new(candidate.as_str()));
        }
    }
}

pub fn passphrase(words: usize, separator: &str) -> Result<Secret> {
    if !(MIN_WORDS..=MAX_WORDS).contains(&words) {
        return Err(Error::Generator("A passphrase needs 4 to 12 words."));
    }
    let mut phrase = Zeroizing::new(String::with_capacity(words * (16 + separator.len())));
    for index in 0..words {
        if index > 0 {
            phrase.push_str(separator);
        }
        phrase.push_str(WORDS[random_index(WORDS.len())?]);
    }
    Ok(Secret::new(phrase.as_str()))
}

pub fn passphrase_entropy_bits(words: usize) -> f64 {
    words as f64 * (WORDS.len() as f64).log2()
}

fn random_index(bound: usize) -> Result<usize> {
    let bound = u32::try_from(bound).map_err(|_| Error::Random)?;
    let limit = u32::MAX - u32::MAX % bound;
    loop {
        let value = u32::from_le_bytes(crate::random_bytes()?);
        if value < limit {
            return Ok((value % bound) as usize);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_has_the_requested_length_and_every_class() {
        for length in [MIN_LENGTH, 20, MAX_LENGTH] {
            for _ in 0..200 {
                let options = PasswordOptions {
                    length,
                    ..Default::default()
                };
                let password = password(&options).unwrap();
                assert_eq!(password.expose().chars().count(), length);
                for class in [LOWER, UPPER, DIGITS, SYMBOLS] {
                    assert!(password.expose().chars().any(|c| class.contains(c)));
                }
            }
        }
    }

    #[test]
    fn disabled_and_ambiguous_characters_never_appear() {
        let options = PasswordOptions {
            length: 128,
            symbols: false,
            avoid_ambiguous: true,
            ..Default::default()
        };
        for _ in 0..50 {
            let password = password(&options).unwrap();
            assert!(
                !password
                    .expose()
                    .chars()
                    .any(|c| SYMBOLS.contains(c) || AMBIGUOUS.contains(c))
            );
        }
    }

    #[test]
    fn impossible_options_are_rejected() {
        let none = PasswordOptions {
            lower: false,
            upper: false,
            digits: false,
            symbols: false,
            ..Default::default()
        };
        assert!(password(&none).is_err());
        assert!(
            password(&PasswordOptions {
                length: 7,
                ..Default::default()
            })
            .is_err()
        );
        assert!(passphrase(3, "-").is_err());
    }

    #[test]
    fn word_list_is_complete_and_unique() {
        let unique: std::collections::HashSet<_> = WORDS.iter().collect();
        assert_eq!((WORDS.len(), unique.len()), (7776, 7776));
        assert_eq!(passphrase(6, " ").unwrap().expose().split(' ').count(), 6);
    }

    #[test]
    fn random_index_is_roughly_uniform() {
        let mut counts = [0u32; 10];
        for _ in 0..100_000 {
            counts[random_index(10).unwrap()] += 1;
        }
        assert!(
            counts.iter().all(|count| (9_300..10_700).contains(count)),
            "{counts:?}"
        );
    }
}
