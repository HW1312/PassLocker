use std::io::{self, Write};

use zeroize::Zeroizing;

use crate::{
    Error, KdfParams, RecoveryKey, Result, VaultData, VaultStore,
    format::{Header, Key},
    random_bytes,
};

pub const MIN_PASSWORD_CHARS: usize = 12;

const PADDING_BLOCK: usize = 4096;

pub struct Vault {
    header: Header,
    key: Key,
    pub data: VaultData,
}

impl Vault {
    pub fn create(password: &str, kdf: KdfParams) -> Result<(Self, RecoveryKey)> {
        check_password(password)?;
        let key = Zeroizing::new(random_bytes()?);
        let (header, recovery) = Header::create(password, &key, kdf)?;
        let vault = Self {
            header,
            key,
            data: VaultData::default(),
        };
        Ok((vault, recovery))
    }

    pub fn unlock(file: &[u8], password: &str) -> Result<Self> {
        let header = Header::parse(file)?;
        let key = header.unwrap_with_password(password)?;
        Self::open(header, key, file)
    }

    pub fn unlock_with_recovery(file: &[u8], recovery: &RecoveryKey) -> Result<Self> {
        let header = Header::parse(file)?;
        let key = header.unwrap_with_recovery(recovery)?;
        Self::open(header, key, file)
    }

    fn open(header: Header, key: Key, file: &[u8]) -> Result<Self> {
        let plaintext = header.open_body(&key, file)?;
        let data = serde_json::from_slice(&plaintext).map_err(|_| Error::Damaged)?;
        Ok(Self { header, key, data })
    }

    pub fn seal(&mut self) -> Result<Vec<u8>> {
        let plaintext = serialize_padded(&self.data)?;
        self.header.seal_body(&self.key, &plaintext)
    }

    pub fn commit<T>(
        &mut self,
        store: &mut VaultStore,
        change: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let header = self.header.clone();
        let data = self.data.clone();
        let result = change(self).and_then(|value| {
            store.save(&self.seal()?)?;
            Ok(value)
        });
        if result.is_err() {
            self.header = header;
            self.data = data;
        }
        result
    }

    pub fn read_backup(&self, file: &[u8]) -> Result<VaultData> {
        let plaintext = Header::parse(file)?.open_body(&self.key, file)?;
        serde_json::from_slice(&plaintext).map_err(|_| Error::Damaged)
    }

    pub fn verify_password(&self, password: &str) -> Result<()> {
        self.header.unwrap_with_password(password).map(drop)
    }

    pub fn change_password(&mut self, new_password: &str, kdf: KdfParams) -> Result<()> {
        check_password(new_password)?;
        self.header.set_password(new_password, &self.key, kdf)
    }

    pub fn replace_recovery_key(&mut self) -> Result<RecoveryKey> {
        self.header.replace_recovery_key(&self.key)
    }
}

fn check_password(password: &str) -> Result<()> {
    if password.chars().count() < MIN_PASSWORD_CHARS {
        return Err(Error::PasswordTooShort(MIN_PASSWORD_CHARS));
    }
    Ok(())
}

fn serialize_padded(data: &VaultData) -> Result<Zeroizing<Vec<u8>>> {
    struct Counter(usize);
    impl Write for Counter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0 += buf.len();
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let mut counter = Counter(0);
    serde_json::to_writer(&mut counter, data).map_err(io::Error::from)?;
    let padded_len = counter.0.next_multiple_of(PADDING_BLOCK);
    let mut plaintext = Zeroizing::new(Vec::with_capacity(padded_len));
    serde_json::to_writer(&mut *plaintext, data).map_err(io::Error::from)?;
    plaintext.resize(padded_len, b' ');
    Ok(plaintext)
}
