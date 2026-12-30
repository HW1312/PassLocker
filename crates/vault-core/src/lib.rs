pub mod attachment;
pub mod card;
pub mod check;
pub mod error;
pub mod format;
pub mod generator;
pub mod import;
pub mod model;
pub mod otp;
pub mod recovery;
pub mod secret;
pub mod store;
pub mod submitted;
pub mod vault;
pub mod website;

pub use attachment::Attachment;
pub use card::CardPart;
pub use check::PasswordCheck;
pub use error::{Error, Result};
pub use format::KdfParams;
pub use model::{Entry, EntryId, EntryKind, Field, FieldKind, Source, VaultData};
pub use recovery::RecoveryKey;
pub use secret::Secret;
pub use store::{StoreState, VaultStore};
pub use submitted::{GeneratedPassword, Novelty, SubmittedLogin};
pub use vault::Vault;
pub use website::Website;

pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

pub(crate) fn random_bytes<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).map_err(|_| Error::Random)?;
    Ok(bytes)
}
