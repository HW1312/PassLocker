use vault_core::{Entry, Error, KdfParams, RecoveryKey, Vault, VaultStore, otp::OtpConfig};

const FAST: KdfParams = KdfParams {
    memory_kib: 64,
    passes: 1,
    lanes: 1,
};
const PASSWORD: &str = "correct horse battery";

fn sample() -> (Vault, RecoveryKey) {
    let (mut vault, recovery) = Vault::create(PASSWORD, FAST).unwrap();
    let mut entry = Entry::new("Example Bank", 100).unwrap();
    entry.url = "https://bank.test".into();
    entry.username = "anna@example.com".into();
    entry.password = "S3cr-et-\"\\\u{1f511}".into();
    entry.notes = "PIN is stored elsewhere".into();
    entry.otp = Some(OtpConfig::from_base32("JBSWY3DPEHPK3PXP").unwrap());
    vault.data.upsert(entry, 100);
    (vault, recovery)
}

#[test]
fn round_trip_with_password_and_recovery_key() {
    let (mut vault, recovery) = sample();
    let file = vault.seal().unwrap();
    assert_eq!(Vault::unlock(&file, PASSWORD).unwrap().data, vault.data);

    let printed = recovery.to_text();
    assert_eq!(printed.expose().split('-').count(), 14);
    let typed = RecoveryKey::from_text(&printed.expose().to_lowercase().replace('-', " ")).unwrap();
    assert_eq!(
        Vault::unlock_with_recovery(&file, &typed).unwrap().data,
        vault.data
    );
}

#[test]
fn wrong_credentials_are_rejected() {
    let (mut vault, recovery) = sample();
    let file = vault.seal().unwrap();
    for wrong in ["", "correct horse batterY", "correct horse battery "] {
        assert!(
            matches!(Vault::unlock(&file, wrong), Err(Error::WrongPassword)),
            "{wrong:?}"
        );
    }
    let (_, foreign) = sample();
    assert!(matches!(
        Vault::unlock_with_recovery(&file, &foreign),
        Err(Error::WrongRecoveryKey)
    ));

    let text = recovery.to_text().expose().to_owned();
    let replacement = if text.starts_with('A') { 'C' } else { 'A' };
    let typo = format!("{replacement}{}", &text[1..]);
    assert!(matches!(
        RecoveryKey::from_text(&typo),
        Err(Error::MalformedRecoveryKey)
    ));
    assert!(matches!(
        RecoveryKey::from_text(&text[..20]),
        Err(Error::MalformedRecoveryKey)
    ));
}

#[test]
fn nothing_readable_leaks_into_the_file() {
    let (mut vault, _) = sample();
    let file = vault.seal().unwrap();
    for needle in [
        "Example Bank",
        "bank.test",
        "anna",
        "S3cr",
        "JBSWY3DP",
        "entries",
        PASSWORD,
    ] {
        assert!(
            !file.windows(needle.len()).any(|w| w == needle.as_bytes()),
            "{needle}"
        );
    }
    assert_ne!(file, vault.seal().unwrap());
}

#[test]
fn flipping_any_single_byte_is_detected() {
    let (mut vault, recovery) = sample();
    let file = vault.seal().unwrap();
    let positions = (0..300)
        .chain((300..file.len()).step_by(97))
        .chain(file.len() - 16..file.len());
    for position in positions {
        let mut tampered = file.clone();
        tampered[position] ^= 1;
        if !(26..38).contains(&position) {
            assert!(
                Vault::unlock(&tampered, PASSWORD).is_err(),
                "Byte {position}"
            );
        }
        assert!(
            Vault::unlock_with_recovery(&tampered, &recovery).is_err(),
            "Byte {position}"
        );
    }
    for len in [0, 7, 9, 100, 238, file.len() - 1] {
        assert!(
            Vault::unlock(&file[..len], PASSWORD).is_err(),
            "Length {len}"
        );
    }
}

#[test]
fn absurd_kdf_costs_are_refused_before_any_work() {
    let (mut vault, _) = sample();
    let mut file = vault.seal().unwrap();
    file[26..30].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(
        Vault::unlock(&file, PASSWORD),
        Err(Error::Damaged)
    ));
}

#[test]
fn newer_formats_and_foreign_files_are_named_as_such() {
    let (mut vault, _) = sample();
    let mut file = vault.seal().unwrap();
    file[8] = 2;
    assert!(matches!(
        Vault::unlock(&file, PASSWORD),
        Err(Error::UnsupportedVersion(2))
    ));
    assert!(matches!(
        Vault::unlock(b"%PDF-1.7 ...", PASSWORD),
        Err(Error::NotAVault)
    ));
}

#[test]
fn changing_the_password_keeps_the_recovery_key() {
    let (mut vault, recovery) = sample();
    vault.change_password("a brand new password", FAST).unwrap();
    let file = vault.seal().unwrap();
    assert!(matches!(
        Vault::unlock(&file, PASSWORD),
        Err(Error::WrongPassword)
    ));
    assert!(Vault::unlock(&file, "a brand new password").is_ok());
    assert!(Vault::unlock_with_recovery(&file, &recovery).is_ok());

    let fresh = vault.replace_recovery_key().unwrap();
    let file = vault.seal().unwrap();
    assert!(Vault::unlock_with_recovery(&file, &recovery).is_err());
    assert!(Vault::unlock_with_recovery(&file, &fresh).is_ok());
}

#[test]
fn password_rules_and_unicode() {
    assert!(matches!(
        Vault::create("too short", FAST),
        Err(Error::PasswordTooShort(12))
    ));
    let (mut vault, _) = Vault::create("H\u{e4}mster wheel 1234", FAST).unwrap();
    let file = vault.seal().unwrap();
    assert!(Vault::unlock(&file, "Ha\u{308}mster wheel 1234").is_ok());
}

#[test]
fn trash_and_search() {
    let (mut vault, _) = sample();
    let id = vault.data.active().next().unwrap().id;
    assert_eq!(vault.data.search("BANK", false).len(), 1);
    assert_eq!(
        vault.data.search("S3cr", false).len(),
        0,
        "Passwords are not searched"
    );

    assert!(
        vault.data.purge(id).is_err(),
        "only delete permanently from the trash"
    );
    vault.data.move_to_trash(id, 200).unwrap();
    assert_eq!(
        (vault.data.active().count(), vault.data.trashed().count()),
        (0, 1)
    );
    vault.data.restore_from_trash(id).unwrap();
    assert_eq!(vault.data.active().count(), 1);
    vault.data.move_to_trash(id, 300).unwrap();
    vault.data.purge(id).unwrap();
    assert!(vault.data.get(id).is_none());
}

#[test]
fn debug_output_hides_secrets() {
    let (vault, recovery) = sample();
    let output = format!("{:?} {:?}", vault.data, recovery);
    for secret in ["S3cr-et", "PIN", "JBSWY3DP", recovery.to_text().expose()] {
        assert!(!output.contains(secret));
    }
}

#[test]
fn an_older_backup_can_be_restored_end_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = VaultStore::open(dir.path()).unwrap();
    let (mut vault, recovery) = sample();
    let original = vault.data.clone();
    store.save_new(&vault.seal().unwrap()).unwrap();
    let id = vault.data.active().next().unwrap().id;
    vault.data.move_to_trash(id, 5).unwrap();
    vault.data.purge(id).unwrap();
    store.save(&vault.seal().unwrap()).unwrap();

    let backup = std::fs::read(&store.backups().unwrap()[0]).unwrap();
    assert_eq!(
        Vault::unlock_with_recovery(&backup, &recovery)
            .unwrap()
            .data,
        original
    );
    store.restore(&backup).unwrap();
    assert_eq!(
        Vault::unlock(&store.read().unwrap(), PASSWORD)
            .unwrap()
            .data,
        original
    );
}

#[test]
fn a_failed_commit_leaves_memory_and_disk_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = VaultStore::open(dir.path()).unwrap();
    let (mut vault, _) = sample();
    store.save_new(&vault.seal().unwrap()).unwrap();
    let before = vault.data.clone();
    let id = before.active().next().unwrap().id;

    let failed = vault.commit(&mut store, |vault| {
        vault.data.move_to_trash(id, 9)?;
        Err::<(), _>(Error::EntryNotFound)
    });
    assert!(failed.is_err());
    assert_eq!(vault.data, before);

    std::fs::write(store.vault_path(), b"from someone else").unwrap();
    let failed = vault.commit(&mut store, |vault| {
        vault.data.move_to_trash(id, 9)?;
        vault.change_password("a brand new password", FAST)
    });
    assert!(matches!(failed, Err(Error::ChangedOnDisk)));
    assert_eq!(vault.data, before);
    assert!(vault.verify_password(PASSWORD).is_ok());
}

#[test]
fn backups_stay_readable_after_a_password_change() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = VaultStore::open(dir.path()).unwrap();
    let (mut vault, _) = sample();
    let before = vault.data.clone();
    store.save_new(&vault.seal().unwrap()).unwrap();
    vault
        .commit(&mut store, |vault| {
            vault.change_password("a brand new password", FAST)
        })
        .unwrap();
    let backup = std::fs::read(&store.backups().unwrap()[0]).unwrap();
    assert_eq!(vault.read_backup(&backup).unwrap(), before);
    assert!(vault.verify_password(PASSWORD).is_err());

    let (stranger, _) = sample();
    assert!(stranger.read_backup(&backup).is_err());
}

#[test]
#[ignore = "only measures the real unlock time"]
fn recommended_kdf_timing() {
    let (mut vault, _) = Vault::create(PASSWORD, KdfParams::RECOMMENDED).unwrap();
    let file = vault.seal().unwrap();
    let start = std::time::Instant::now();
    Vault::unlock(&file, PASSWORD).unwrap();
    println!("Unlock: {:?}", start.elapsed());
}
