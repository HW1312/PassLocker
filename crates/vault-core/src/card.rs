use serde::{Deserialize, Serialize};

use crate::{Entry, EntryKind, Secret, VaultData};

pub const NAME: &str = "Name on the card";
pub const NUMBER: &str = "Card number";
pub const EXPIRES: &str = "Expires";
pub const CODE: &str = "Security code";

const LAST_DIGITS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardPart {
    CardName,
    CardNumber,
    CardMonth,
    CardYear,
    CardCode,
}

impl CardPart {
    pub const ALL: [Self; 5] = [
        Self::CardName,
        Self::CardNumber,
        Self::CardMonth,
        Self::CardYear,
        Self::CardCode,
    ];

    pub fn of(self, card: &Entry) -> Option<Secret> {
        if card.kind != EntryKind::Card {
            return None;
        }
        let field = |label: &str| {
            let field = card.fields.iter().find(|field| field.label == label)?;
            Some(field.value.expose())
        };
        let digits = |label: &str| {
            let digits = field(label)?.chars().filter(char::is_ascii_digit);
            Some(Secret::new(digits.collect::<String>()))
        };
        let value = match self {
            Self::CardName => Secret::new(field(NAME)?.trim()),
            Self::CardNumber => digits(NUMBER)?,
            Self::CardMonth => Secret::new(format!("{:02}", expiry(field(EXPIRES)?)?.0)),
            Self::CardYear => Secret::new(expiry(field(EXPIRES)?)?.1.to_string()),
            Self::CardCode => digits(CODE)?,
        };
        (!value.is_empty()).then_some(value)
    }
}

/// Month and full year.
fn expiry(text: &str) -> Option<(u32, u32)> {
    let groups: Vec<&str> = text
        .split(|letter: char| !letter.is_ascii_digit())
        .filter(|group| !group.is_empty())
        .collect();
    let (month, year) = match groups[..] {
        [year, month] | [year, month, _] if year.len() == 4 => (month, year),
        [month, year] | [_, month, year] => (month, year),
        [both] if matches!(both.len(), 4 | 6) => both.split_at(2),
        _ => return None,
    };
    let full_year = match year.len() {
        2 => 2000 + year.parse::<u32>().ok()?,
        4 => year.parse().ok()?,
        _ => return None,
    };
    let month = month.parse().ok()?;
    let is_possible = (1..=12).contains(&month) && (2000..2100).contains(&full_year);
    is_possible.then_some((month, full_year))
}

pub fn summary(card: &Entry) -> String {
    let number = CardPart::CardNumber.of(card);
    let number = number.as_ref().map_or("", Secret::expose);
    let last = number.len().checked_sub(LAST_DIGITS);
    let last = last.map(|start| format!("•••• {}", &number[start..]));
    let expires = CardPart::CardMonth
        .of(card)
        .zip(CardPart::CardYear.of(card));
    let expires =
        expires.map(|(month, year)| format!("{}/{}", month.expose(), &year.expose()[2..]));
    let known: Vec<String> = last.into_iter().chain(expires).collect();
    known.join(" · ")
}

impl VaultData {
    pub fn cards(&self) -> Vec<&Entry> {
        let mut cards = self.search("", false);
        cards.retain(|entry| {
            entry.kind == EntryKind::Card && CardPart::CardNumber.of(entry).is_some()
        });
        cards
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Field, FieldKind};

    fn card(fields: &[(&str, &str)]) -> Entry {
        let mut card = Entry::new("Bank", 1).unwrap();
        card.kind = EntryKind::Card;
        card.fields = fields
            .iter()
            .map(|(label, value)| Field {
                label: (*label).into(),
                kind: FieldKind::Hidden,
                value: (*value).into(),
            })
            .collect();
        card
    }

    #[test]
    fn impossible_dates_are_left_out() {
        for text in [
            "12/0000", "12/0009", "00/27", "13/27", "0000", "12/9999", "soon",
        ] {
            let card = card(&[(NUMBER, "4111 1111 1111 1234"), (EXPIRES, text)]);
            assert_eq!(CardPart::CardYear.of(&card), None, "{text}");
            assert_eq!(summary(&card), "•••• 1234", "{text}");
        }
    }

    #[test]
    fn dates_are_understood_however_they_were_typed() {
        for text in [
            "12/27",
            "12/2027",
            "12.27",
            "12 - 27",
            "2027-12",
            "1227",
            "122027",
            "31.12.2027",
            "2027-12-31",
        ] {
            assert_eq!(expiry(text), Some((12, 2027)), "{text}");
        }
        assert_eq!(expiry("3/31"), Some((3, 2031)));
        for text in ["", "soon", "13/27", "0/27", "12", "12/7", "12/27/x/1/2"] {
            assert_eq!(expiry(text), None, "{text}");
        }
    }

    #[test]
    fn parts_are_ready_to_fill_in_and_the_pin_is_none_of_them() {
        let card = card(&[
            (NAME, " Anna Muster "),
            (NUMBER, "4111 1111-1111 1234"),
            (EXPIRES, "3/28"),
            (CODE, "987"),
            ("PIN", "5555"),
        ]);
        let parts = CardPart::ALL.map(|part| part.of(&card).unwrap().expose().to_owned());
        assert_eq!(
            parts,
            ["Anna Muster", "4111111111111234", "03", "2028", "987"]
        );
        assert_eq!(summary(&card), "•••• 1234 · 03/28");
    }

    #[test]
    fn incomplete_cards_and_other_entries_give_nothing_away() {
        let empty = card(&[(EXPIRES, "unknown"), (NUMBER, "none")]);
        assert!(CardPart::ALL.iter().all(|part| part.of(&empty).is_none()));
        assert_eq!(summary(&empty), "");
        let mut other = card(&[(NUMBER, "4111111111111234")]);
        let mut data = VaultData::default();
        data.upsert(other.clone(), 1);
        data.upsert(empty, 1);
        assert_eq!(data.cards().len(), 1);
        other.kind = EntryKind::Other;
        assert_eq!(CardPart::CardNumber.of(&other), None);
        data.upsert(other, 1);
        assert!(data.cards().is_empty());
    }
}
