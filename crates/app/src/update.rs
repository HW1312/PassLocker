use std::{
    fmt,
    str::FromStr,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
};

use sha2::{Digest, Sha256};

use crate::http::{self, HttpError};

const RELEASES: &str = "https://github.com/HW1312/PassLocker/releases";
const SETUP: &str = "PassLocker-Setup.exe";
const NEWEST: &str = "update.txt";
const MAX_NEWEST: usize = 1024;
const MAX_SETUP: usize = 200 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub [u32; 3]);

impl FromStr for Version {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, ()> {
        let mut numbers = [0; 3];
        let mut parts = text.split('.');
        for number in &mut numbers {
            let part = parts.next().ok_or(())?;
            if !part.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(());
            }
            *number = part.parse().map_err(|_| ())?;
        }
        match parts.next() {
            None => Ok(Self(numbers)),
            Some(_) => Err(()),
        }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    sha256: String,
}

impl FromStr for Release {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, ()> {
        let mut words = text.split_whitespace();
        let (Some(version), Some(sha256), None) = (words.next(), words.next(), words.next()) else {
            return Err(());
        };
        let valid = sha256.len() == 64 && sha256.bytes().all(|byte| byte.is_ascii_hexdigit());
        valid.then_some(()).ok_or(())?;
        Ok(Self {
            version: version.parse()?,
            sha256: sha256.to_lowercase(),
        })
    }
}

impl Release {
    pub fn matches(&self, setup: &[u8]) -> bool {
        let hash = Sha256::digest(setup);
        let hash: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
        hash == self.sha256
    }
}

pub fn current_version() -> Version {
    #[cfg(feature = "ui-driver")]
    if let Ok(version) = std::env::var("PASSLOCKER_TEST_VERSION") {
        return version.parse().expect("test version");
    }
    env!("CARGO_PKG_VERSION").parse().expect("package version")
}

fn releases() -> String {
    #[cfg(feature = "ui-driver")]
    if let Ok(address) = std::env::var("PASSLOCKER_TEST_RELEASES") {
        return address;
    }
    RELEASES.to_owned()
}

fn describe(error: HttpError) -> String {
    match error {
        HttpError::Status(status) => format!("GitHub answered with error {status}."),
        HttpError::TooLarge => "The download is larger than expected.".into(),
        HttpError::Cancelled => "Cancelled.".into(),
        HttpError::Connection => "GitHub cannot be reached. Are you online?".into(),
    }
}

pub fn check() -> Result<Option<Release>, String> {
    let address = format!("{}/latest/download/{NEWEST}", releases());
    let answer = match http::get(&address, MAX_NEWEST, |_, _| true) {
        Ok(answer) => answer,
        Err(HttpError::Status(404)) => return Ok(None),
        Err(error) => return Err(describe(error)),
    };
    let release: Release = String::from_utf8_lossy(&answer)
        .parse()
        .map_err(|()| "GitHub sent an unexpected answer.")?;
    Ok((release.version > current_version()).then_some(release))
}

#[derive(Default)]
pub struct Transfer {
    received: AtomicUsize,
    total: AtomicUsize,
    cancelled: AtomicBool,
}

impl Transfer {
    pub fn part(&self) -> Option<f32> {
        let total = self.total.load(Relaxed);
        (total > 0).then(|| (self.received.load(Relaxed) as f32 / total as f32).min(1.))
    }

    pub fn megabytes(&self) -> usize {
        self.received.load(Relaxed) / 1_000_000
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Relaxed);
    }
}

pub fn download(release: &Release, transfer: &Transfer) -> Result<Vec<u8>, String> {
    let address = format!("{}/download/v{}/{SETUP}", releases(), release.version);
    http::get(&address, MAX_SETUP, |received, total| {
        transfer.received.store(received, Relaxed);
        transfer.total.store(total.unwrap_or(0), Relaxed);
        !transfer.cancelled.load(Relaxed)
    })
    .map_err(describe)
}

pub fn verify(release: &Release, setup: &[u8]) -> Result<(), String> {
    let message = "The download is damaged or was changed. Nothing was installed.";
    release
        .matches(setup)
        .then_some(())
        .ok_or_else(|| message.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELLO: &str = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";

    #[test]
    fn only_the_announced_file_matches() {
        let release: Release = format!("0.3.0 {HELLO}\n").parse().unwrap();
        assert_eq!(release.version, Version([0, 3, 0]));
        assert!(release.matches(b"hello"));
        assert!(!release.matches(b"hello!"));
        assert_eq!(
            format!("0.3.0 {}", HELLO.to_uppercase()).parse(),
            Ok(release)
        );
        for wrong in ["", "0.3.0", "0.3.0 abc", "<html>", &format!("x {HELLO}")] {
            assert_eq!(wrong.parse::<Release>(), Err(()), "{wrong}");
        }
        assert_eq!(format!("0.3.0 {HELLO} more").parse::<Release>(), Err(()));
    }

    #[test]
    fn versions_compare_by_number() {
        let version = |text: &str| text.parse::<Version>();
        assert!(version("0.10.0") > version("0.9.9"));
        assert!(version("1.0.0") > version("0.99.99"));
        assert_eq!(version("1.2.3").unwrap().to_string(), "1.2.3");
        for wrong in [
            "", "1", "1.2", "1.2.3.4", "1.2.x", "+1.2.3", "1.2.-3", "1..3",
        ] {
            assert_eq!(version(wrong), Err(()), "{wrong}");
        }
        assert!(current_version() >= Version([0, 1, 0]));
    }
}
