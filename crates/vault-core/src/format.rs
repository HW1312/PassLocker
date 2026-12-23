use argon2::{Algorithm, Argon2, Block, Params, Version};
use chacha20poly1305::{
    XChaCha20Poly1305,
    aead::{Aead, KeyInit, Payload},
};
use unicode_normalization::UnicodeNormalization;
use zeroize::{Zeroize, Zeroizing};

use crate::{Error, RecoveryKey, Result, random_bytes};

pub(crate) const MAGIC: &[u8; 8] = b"PASSLOCK";
pub(crate) const VERSION: u16 = 1;

const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 24;
const TAG_LEN: usize = 16;
const SALT_LEN: usize = 32;
const VAULT_ID_LEN: usize = 16;
const WRAPPED_LEN: usize = KEY_LEN + TAG_LEN;
const SLOT_LEN: usize = NONCE_LEN + WRAPPED_LEN;

pub(crate) const HEADER_LEN: usize =
    MAGIC.len() + 2 + VAULT_ID_LEN + 12 + SALT_LEN + 2 * SLOT_LEN + NONCE_LEN;

pub(crate) type Key = Zeroizing<[u8; KEY_LEN]>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KdfParams {
    pub memory_kib: u32,
    pub passes: u32,
    pub lanes: u32,
}

impl KdfParams {
    pub const RECOMMENDED: Self = Self {
        memory_kib: 256 * 1024,
        passes: 3,
        lanes: 4,
    };

    fn is_sane(self) -> bool {
        self.memory_kib <= 2 * 1024 * 1024 && self.passes <= 64 && self.lanes <= 16
    }
}

#[derive(Clone)]
pub(crate) struct Slot {
    nonce: [u8; NONCE_LEN],
    wrapped: [u8; WRAPPED_LEN],
}

#[derive(Clone)]
pub(crate) struct Header {
    pub vault_id: [u8; VAULT_ID_LEN],
    pub kdf: KdfParams,
    pub salt: [u8; SALT_LEN],
    pub password_slot: Slot,
    pub recovery_slot: Slot,
    pub body_nonce: [u8; NONCE_LEN],
}

impl Header {
    pub fn create(password: &str, vault_key: &Key, kdf: KdfParams) -> Result<(Self, RecoveryKey)> {
        let vault_id = random_bytes()?;
        let salt = random_bytes()?;
        let password_slot = wrap_with_password(password, &salt, kdf, &vault_id, vault_key)?;
        let recovery = RecoveryKey::generate()?;
        let recovery_slot = wrap(recovery.as_bytes(), RECOVERY_LABEL, &vault_id, vault_key)?;
        let header = Self {
            vault_id,
            kdf,
            salt,
            password_slot,
            recovery_slot,
            body_nonce: [0; NONCE_LEN],
        };
        Ok((header, recovery))
    }

    pub fn set_password(&mut self, password: &str, vault_key: &Key, kdf: KdfParams) -> Result<()> {
        let salt = random_bytes()?;
        self.password_slot = wrap_with_password(password, &salt, kdf, &self.vault_id, vault_key)?;
        self.salt = salt;
        self.kdf = kdf;
        Ok(())
    }

    pub fn replace_recovery_key(&mut self, vault_key: &Key) -> Result<RecoveryKey> {
        let recovery = RecoveryKey::generate()?;
        self.recovery_slot = wrap(
            recovery.as_bytes(),
            RECOVERY_LABEL,
            &self.vault_id,
            vault_key,
        )?;
        Ok(recovery)
    }

    pub fn unwrap_with_password(&self, password: &str) -> Result<Key> {
        let kek = derive_key(password, &self.salt, self.kdf)?;
        unwrap(&kek, PASSWORD_LABEL, &self.vault_id, &self.password_slot)
            .ok_or(Error::WrongPassword)
    }

    pub fn unwrap_with_recovery(&self, recovery: &RecoveryKey) -> Result<Key> {
        unwrap(
            recovery.as_bytes(),
            RECOVERY_LABEL,
            &self.vault_id,
            &self.recovery_slot,
        )
        .ok_or(Error::WrongRecoveryKey)
    }

    pub fn seal_body(&mut self, vault_key: &Key, plaintext: &[u8]) -> Result<Vec<u8>> {
        self.body_nonce = random_bytes()?;
        let mut file = self.to_bytes();
        let ciphertext = cipher(vault_key)
            .encrypt(
                &self.body_nonce.into(),
                Payload {
                    msg: plaintext,
                    aad: &file,
                },
            )
            .map_err(|_| Error::Damaged)?;
        file.extend_from_slice(&ciphertext);
        Ok(file)
    }

    pub fn open_body(&self, vault_key: &Key, file: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        let (header, ciphertext) = file.split_at_checked(HEADER_LEN).ok_or(Error::Damaged)?;
        cipher(vault_key)
            .decrypt(
                &self.body_nonce.into(),
                Payload {
                    msg: ciphertext,
                    aad: header,
                },
            )
            .map(Zeroizing::new)
            .map_err(|_| Error::Damaged)
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEADER_LEN);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&VERSION.to_le_bytes());
        out.extend_from_slice(&self.vault_id);
        out.extend_from_slice(&self.kdf.memory_kib.to_le_bytes());
        out.extend_from_slice(&self.kdf.passes.to_le_bytes());
        out.extend_from_slice(&self.kdf.lanes.to_le_bytes());
        out.extend_from_slice(&self.salt);
        for slot in [&self.password_slot, &self.recovery_slot] {
            out.extend_from_slice(&slot.nonce);
            out.extend_from_slice(&slot.wrapped);
        }
        out.extend_from_slice(&self.body_nonce);
        debug_assert_eq!(out.len(), HEADER_LEN);
        out
    }

    pub fn parse(file: &[u8]) -> Result<Self> {
        let mut reader = Reader(file);
        if reader.take::<8>().ok().as_ref() != Some(MAGIC) {
            return Err(Error::NotAVault);
        }
        let version = u16::from_le_bytes(reader.take()?);
        if version != VERSION {
            return Err(Error::UnsupportedVersion(version));
        }
        let header = Self {
            vault_id: reader.take()?,
            kdf: KdfParams {
                memory_kib: u32::from_le_bytes(reader.take()?),
                passes: u32::from_le_bytes(reader.take()?),
                lanes: u32::from_le_bytes(reader.take()?),
            },
            salt: reader.take()?,
            password_slot: Slot {
                nonce: reader.take()?,
                wrapped: reader.take()?,
            },
            recovery_slot: Slot {
                nonce: reader.take()?,
                wrapped: reader.take()?,
            },
            body_nonce: reader.take()?,
        };
        if !header.kdf.is_sane() {
            return Err(Error::Damaged);
        }
        Ok(header)
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk::<N>().ok_or(Error::Damaged)?;
        self.0 = rest;
        Ok(*head)
    }
}

const PASSWORD_LABEL: &[u8] = b"passlocker/v1/password-slot";
const RECOVERY_LABEL: &[u8] = b"passlocker/v1/recovery-slot";

fn cipher(key: &[u8; KEY_LEN]) -> XChaCha20Poly1305 {
    XChaCha20Poly1305::new(key.into())
}

fn slot_aad(label: &[u8], vault_id: &[u8; VAULT_ID_LEN]) -> Vec<u8> {
    [label, vault_id].concat()
}

fn wrap(
    kek: &[u8; KEY_LEN],
    label: &[u8],
    vault_id: &[u8; VAULT_ID_LEN],
    vault_key: &Key,
) -> Result<Slot> {
    let nonce: [u8; NONCE_LEN] = random_bytes()?;
    let wrapped = cipher(kek)
        .encrypt(
            &nonce.into(),
            Payload {
                msg: vault_key.as_slice(),
                aad: &slot_aad(label, vault_id),
            },
        )
        .ok()
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or(Error::Damaged)?;
    Ok(Slot { nonce, wrapped })
}

fn unwrap(
    kek: &[u8; KEY_LEN],
    label: &[u8],
    vault_id: &[u8; VAULT_ID_LEN],
    slot: &Slot,
) -> Option<Key> {
    let plain = cipher(kek)
        .decrypt(
            &slot.nonce.into(),
            Payload {
                msg: &slot.wrapped,
                aad: &slot_aad(label, vault_id),
            },
        )
        .map(Zeroizing::new)
        .ok()?;
    let mut key = Key::default();
    key.copy_from_slice(plain.get(..KEY_LEN)?);
    Some(key)
}

fn wrap_with_password(
    password: &str,
    salt: &[u8; SALT_LEN],
    kdf: KdfParams,
    vault_id: &[u8; VAULT_ID_LEN],
    vault_key: &Key,
) -> Result<Slot> {
    wrap(
        &*derive_key(password, salt, kdf)?,
        PASSWORD_LABEL,
        vault_id,
        vault_key,
    )
}

fn derive_key(password: &str, salt: &[u8; SALT_LEN], kdf: KdfParams) -> Result<Key> {
    let mut normalized = Zeroizing::new(String::with_capacity(password.len() * 4));
    normalized.extend(password.nfc());

    let params = Params::new(kdf.memory_kib, kdf.passes, kdf.lanes, Some(KEY_LEN))
        .map_err(|_| Error::Damaged)?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);

    let count = argon.params().block_count();
    let mut memory: Vec<Block> = Vec::new();
    memory
        .try_reserve_exact(count)
        .map_err(|_| Error::OutOfMemory)?;
    memory.resize(count, Block::new());

    let mut key = Key::default();
    let result = argon.hash_password_into_with_memory(
        normalized.as_bytes(),
        salt,
        key.as_mut_slice(),
        memory.as_mut_slice(),
    );
    memory.iter_mut().for_each(Zeroize::zeroize);
    result.map_err(|_| Error::Damaged)?;
    Ok(key)
}
