use sha2::{Digest, Sha256};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::{Error, Result, Secret, random_bytes};

const KEY_LEN: usize = 32;
const CHECKSUM_LEN: usize = 3;

#[derive(Clone, PartialEq, Eq, Zeroize, ZeroizeOnDrop)]
pub struct RecoveryKey([u8; KEY_LEN]);

impl RecoveryKey {
    pub(crate) fn generate() -> Result<Self> {
        random_bytes().map(Self)
    }

    pub(crate) fn as_bytes(&self) -> &[u8; KEY_LEN] {
        &self.0
    }

    pub fn to_text(&self) -> Secret {
        let mut raw = Zeroizing::new([0u8; KEY_LEN + CHECKSUM_LEN]);
        raw[..KEY_LEN].copy_from_slice(&self.0);
        raw[KEY_LEN..].copy_from_slice(&checksum(&self.0));
        let encoded = Zeroizing::new(data_encoding::BASE32_NOPAD.encode(raw.as_slice()));
        let mut text = String::with_capacity(encoded.len() + encoded.len() / 4);
        for (index, character) in encoded.chars().enumerate() {
            if index > 0 && index % 4 == 0 {
                text.push('-');
            }
            text.push(character);
        }
        Secret::new(text)
    }

    pub fn from_text(text: &str) -> Result<Self> {
        let mut cleaned = Zeroizing::new(String::with_capacity(text.len()));
        for character in text.chars() {
            match character.to_ascii_uppercase() {
                '-' => {}
                c if c.is_whitespace() => {}
                '0' => cleaned.push('O'),
                '1' => cleaned.push('I'),
                '8' => cleaned.push('B'),
                c => cleaned.push(c),
            }
        }
        let raw = data_encoding::BASE32_NOPAD
            .decode(cleaned.as_bytes())
            .map(Zeroizing::new)
            .map_err(|_| Error::MalformedRecoveryKey)?;
        if raw.len() != KEY_LEN + CHECKSUM_LEN {
            return Err(Error::MalformedRecoveryKey);
        }
        let mut key = Self([0u8; KEY_LEN]);
        key.0.copy_from_slice(&raw[..KEY_LEN]);
        if checksum(&key.0) != raw[KEY_LEN..] {
            return Err(Error::MalformedRecoveryKey);
        }
        Ok(key)
    }
}

impl std::fmt::Debug for RecoveryKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RecoveryKey(***)")
    }
}

fn checksum(key: &[u8; KEY_LEN]) -> [u8; CHECKSUM_LEN] {
    let mut hasher = Sha256::new();
    hasher.update(b"passlocker/recovery-checksum/v1");
    hasher.update(key);
    let digest = hasher.finalize();
    [digest[0], digest[1], digest[2]]
}
