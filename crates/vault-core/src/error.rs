use std::io;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("The master password is wrong.")]
    WrongPassword,
    #[error("The recovery key does not match this vault.")]
    WrongRecoveryKey,
    #[error("The recovery key contains a typo or is incomplete.")]
    MalformedRecoveryKey,
    #[error("The master password must be at least {0} characters long.")]
    PasswordTooShort(usize),
    #[error("This is not a PassLocker vault file.")]
    NotAVault,
    #[error("The vault file comes from a newer version of PassLocker (format {0}).")]
    UnsupportedVersion(u16),
    #[error("The vault file is damaged or has been modified.")]
    Damaged,
    #[error("There is not enough free memory for the key derivation.")]
    OutOfMemory,
    #[error("The operating system does not provide random numbers.")]
    Random,
    #[error("PassLocker is already running.")]
    AlreadyOpen,
    #[error("There is already a vault here.")]
    AlreadyExists,
    #[error("The vault file was changed outside of PassLocker. Nothing was overwritten.")]
    ChangedOnDisk,
    #[error("The entry no longer exists.")]
    EntryNotFound,
    #[error("{0}")]
    Attachment(&'static str),
    #[error("{0}")]
    Generator(&'static str),
    #[error("{0}")]
    Otp(&'static str),
    #[error("{0}")]
    Import(&'static str),
    #[error("File access failed: {0}")]
    Io(#[from] io::Error),
}
