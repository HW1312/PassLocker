use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Write},
    path::{Path, PathBuf},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use sha2::{Digest, Sha256};

use crate::{Error, Result};

pub const BACKUPS_TO_KEEP: usize = 10;

const VAULT_FILE: &str = "vault.plk";
const TEMP_FILE: &str = "vault.plk.tmp";
const LOCK_FILE: &str = "vault.lock";
const BACKUP_DIR: &str = "backups";
const BACKUP_TEMP_FILE: &str = "backup.tmp";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreState {
    Empty,
    Present,
    BackupsOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    TempHalfWritten,
    TempWritten,
    BackupWritten,
    Replaced,
}

pub struct VaultStore {
    dir: PathBuf,
    known: Option<[u8; 32]>,
    _lock: File,
}

impl VaultStore {
    pub fn open(dir: impl Into<PathBuf>) -> Result<Self> {
        let dir = dir.into();
        fs::create_dir_all(dir.join(BACKUP_DIR))?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join(LOCK_FILE))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(Error::AlreadyOpen),
            Err(TryLockError::Error(error)) => return Err(error.into()),
        }
        for leftover in [
            dir.join(TEMP_FILE),
            dir.join(BACKUP_DIR).join(BACKUP_TEMP_FILE),
        ] {
            remove_if_exists(&leftover)?;
        }
        Ok(Self {
            dir,
            known: None,
            _lock: lock,
        })
    }

    pub fn vault_path(&self) -> PathBuf {
        self.dir.join(VAULT_FILE)
    }

    pub fn state(&self) -> Result<StoreState> {
        Ok(if self.vault_path().try_exists()? {
            StoreState::Present
        } else if self.backups()?.is_empty() {
            StoreState::Empty
        } else {
            StoreState::BackupsOnly
        })
    }

    pub fn read(&mut self) -> Result<Vec<u8>> {
        let bytes = fs::read(self.vault_path())?;
        self.known = Some(hash(&bytes));
        Ok(bytes)
    }

    pub fn save_new(&mut self, bytes: &[u8]) -> Result<()> {
        if self.state()? != StoreState::Empty {
            return Err(Error::AlreadyExists);
        }
        self.known = None;
        self.save(bytes)
    }

    pub fn save(&mut self, bytes: &[u8]) -> Result<()> {
        self.save_with(bytes, |_| Ok(()))
    }

    fn save_with(
        &mut self,
        bytes: &[u8],
        mut at: impl FnMut(Step) -> io::Result<()>,
    ) -> Result<()> {
        let target = self.vault_path();
        let current = read_if_exists(&target)?;
        if current.as_deref().map(hash) != self.known {
            return Err(Error::ChangedOnDisk);
        }

        let temp = self.dir.join(TEMP_FILE);
        write_synced(&temp, bytes, || at(Step::TempHalfWritten))?;
        at(Step::TempWritten)?;

        if let Some(current) = &current {
            self.write_backup(current)?;
            at(Step::BackupWritten)?;
        }

        rename_with_retry(&temp, &target)?;
        self.known = Some(hash(bytes));
        at(Step::Replaced)?;

        let _ = self.prune_backups();
        Ok(())
    }

    pub fn backups(&self) -> Result<Vec<PathBuf>> {
        let mut found = Vec::new();
        for entry in fs::read_dir(self.dir.join(BACKUP_DIR))? {
            let path = entry?.path();
            let is_backup = path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("vault-") && name.ends_with(".plk"));
            if is_backup {
                found.push(path);
            }
        }
        found.sort_unstable_by(|a, b| b.cmp(a));
        Ok(found)
    }

    pub fn restore(&mut self, backup_bytes: &[u8]) -> Result<()> {
        self.known = read_if_exists(&self.vault_path())?.as_deref().map(hash);
        self.save(backup_bytes)
    }

    fn write_backup(&self, bytes: &[u8]) -> Result<()> {
        let dir = self.dir.join(BACKUP_DIR);
        let temp = dir.join(BACKUP_TEMP_FILE);
        write_synced(&temp, bytes, || Ok(()))?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_millis());
        let newest = self
            .backups()?
            .first()
            .and_then(|path| backup_stamp(path))
            .unwrap_or(0);
        let stamp = now.max(newest + 1);
        rename_with_retry(&temp, &dir.join(format!("vault-{stamp:015}.plk")))?;
        Ok(())
    }

    fn prune_backups(&self) -> Result<()> {
        for old in self.backups()?.iter().skip(BACKUPS_TO_KEEP) {
            fs::remove_file(old)?;
        }
        Ok(())
    }
}

pub fn backup_stamp(path: &Path) -> Option<u128> {
    path.file_stem()?
        .to_str()?
        .strip_prefix("vault-")?
        .parse()
        .ok()
}

fn hash(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn read_if_exists(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn remove_if_exists(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn write_synced(path: &Path, bytes: &[u8], halfway: impl FnOnce() -> io::Result<()>) -> Result<()> {
    let (first, second) = bytes.split_at(bytes.len() / 2);
    let mut file = File::create(path)?;
    file.write_all(first)?;
    halfway()?;
    file.write_all(second)?;
    file.sync_all()?;
    drop(file);
    if fs::read(path)? != bytes {
        return Err(io::Error::other("Written data does not match").into());
    }
    Ok(())
}

fn rename_with_retry(from: &Path, to: &Path) -> io::Result<()> {
    let mut attempt = 0;
    loop {
        match fs::rename(from, to) {
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied && attempt < 10 => {
                attempt += 1;
                thread::sleep(Duration::from_millis(20 * attempt));
            }
            result => return result,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn backup_contents(store: &VaultStore) -> Vec<Vec<u8>> {
        store
            .backups()
            .unwrap()
            .iter()
            .map(|path| fs::read(path).unwrap())
            .collect()
    }

    #[test]
    fn crash_at_any_step_leaves_a_complete_old_or_new_file() {
        for crash_at in [
            Step::TempHalfWritten,
            Step::TempWritten,
            Step::BackupWritten,
            Step::Replaced,
        ] {
            let dir = tempfile::tempdir().unwrap();
            let mut store = VaultStore::open(dir.path()).unwrap();
            store.save_new(b"old contents").unwrap();

            let result = store.save_with(b"new contents", |step| {
                if step == crash_at {
                    Err(io::Error::other("crash"))
                } else {
                    Ok(())
                }
            });
            assert!(result.is_err(), "{crash_at:?}");
            drop(store);

            let mut reopened = VaultStore::open(dir.path()).unwrap();
            let expected: &[u8] = if crash_at == Step::Replaced {
                b"new contents"
            } else {
                b"old contents"
            };
            assert_eq!(reopened.read().unwrap(), expected, "{crash_at:?}");
            assert!(!dir.path().join(TEMP_FILE).exists(), "{crash_at:?}");
            reopened.save(b"after the crash").unwrap();
            assert_eq!(reopened.read().unwrap(), b"after the crash");
        }
    }

    #[test]
    fn keeps_the_ten_newest_backups() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = VaultStore::open(dir.path()).unwrap();
        store.save_new(b"0").unwrap();
        for version in 1..=15 {
            store.save(version.to_string().as_bytes()).unwrap();
        }
        let expected: Vec<_> = (5..=14)
            .rev()
            .map(|v: u32| v.to_string().into_bytes())
            .collect();
        assert_eq!(backup_contents(&store), expected);
    }

    #[test]
    fn second_instance_is_refused_until_the_first_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let first = VaultStore::open(dir.path()).unwrap();
        assert!(matches!(
            VaultStore::open(dir.path()),
            Err(Error::AlreadyOpen)
        ));
        drop(first);
        assert!(VaultStore::open(dir.path()).is_ok());
    }

    #[test]
    fn refuses_to_overwrite_a_file_changed_by_someone_else() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = VaultStore::open(dir.path()).unwrap();
        store.save_new(b"mine").unwrap();
        fs::write(store.vault_path(), b"theirs").unwrap();
        assert!(matches!(store.save(b"mine 2"), Err(Error::ChangedOnDisk)));
        assert_eq!(fs::read(store.vault_path()).unwrap(), b"theirs");

        fs::remove_file(store.vault_path()).unwrap();
        assert!(matches!(store.save(b"mine 2"), Err(Error::ChangedOnDisk)));
    }

    #[test]
    fn a_missing_vault_with_backups_is_not_treated_as_empty() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = VaultStore::open(dir.path()).unwrap();
        assert_eq!(store.state().unwrap(), StoreState::Empty);
        store.save_new(b"one").unwrap();
        store.save(b"two").unwrap();
        assert!(matches!(store.save_new(b"x"), Err(Error::AlreadyExists)));

        fs::remove_file(store.vault_path()).unwrap();
        assert_eq!(store.state().unwrap(), StoreState::BackupsOnly);
        assert!(matches!(store.save_new(b"x"), Err(Error::AlreadyExists)));

        store.restore(b"one").unwrap();
        assert_eq!(store.read().unwrap(), b"one");
    }

    #[test]
    fn restoring_keeps_the_replaced_state_as_a_backup() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = VaultStore::open(dir.path()).unwrap();
        store.save_new(b"one").unwrap();
        store.save(b"two").unwrap();
        store.restore(b"one").unwrap();
        assert_eq!(store.read().unwrap(), b"one");
        assert_eq!(backup_contents(&store)[0], b"two");
    }
}
