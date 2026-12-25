use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Child, Command, ExitCode},
    time::{Duration, Instant},
};

use crate::{
    extension, platform, startup,
    update::{self, Release},
};

const PROGRAM: &str = "passlocker.exe";
const NEW_PROGRAM: &str = "passlocker.new.exe";
const OLD_PREFIX: &str = "passlocker.old";
const SHORTCUT: &str = "PassLocker.lnk";
const REGISTER_LIMIT: Duration = Duration::from_secs(60);
const CLEAN_UP_LIMIT: Duration = Duration::from_secs(120);

const INSTALL: &str = "--install-files";
const UPDATE: &str = "--apply-update";
const REMOVE: &str = "--remove-files";
const REGISTER: &str = "--register";
const CLEAN_UP: &str = "--clean-up";

const REJECTED: u8 = 2;
const FAILED: u8 = 3;

pub struct Place {
    pub folder: PathBuf,
    pub menu: PathBuf,
}

impl Place {
    fn get() -> Option<Self> {
        #[cfg(feature = "ui-driver")]
        if let Some(place) = std::env::var_os("PASSLOCKER_TEST_PLACE") {
            let place = PathBuf::from(place);
            return Some(Self {
                folder: place.join("program"),
                menu: place.join("menu"),
            });
        }
        Some(Self {
            folder: platform::program_files()?.join("PassLocker"),
            menu: platform::start_menu()?,
        })
    }

    fn program(&self) -> PathBuf {
        self.folder.join(PROGRAM)
    }

    fn shortcut(&self) -> PathBuf {
        self.menu.join(SHORTCUT)
    }

    fn old_programs(&self) -> Vec<PathBuf> {
        let Ok(files) = fs::read_dir(&self.folder) else {
            return Vec::new();
        };
        files
            .flatten()
            .filter(|file| file.file_name().to_string_lossy().starts_with(OLD_PREFIX))
            .map(|file| file.path())
            .collect()
    }

    fn set_program_aside(&self) -> io::Result<PathBuf> {
        let aside = (0..)
            .map(|number| self.folder.join(format!("{OLD_PREFIX}-{number}.exe")))
            .find(|path| !path.exists())
            .expect("a free name");
        fs::rename(self.program(), &aside)?;
        Ok(aside)
    }

    fn replace_program(
        &self,
        content: &[u8],
        works: impl FnOnce(&Path) -> io::Result<bool>,
    ) -> io::Result<()> {
        fs::create_dir_all(&self.folder)?;
        let (program, new) = (self.program(), self.folder.join(NEW_PROGRAM));
        let mut file = File::create(&new)?;
        file.write_all(content)?;
        file.sync_all()?;
        drop(file);

        let old = if program.exists() {
            Some(self.set_program_aside()?)
        } else {
            None
        };
        let replaced = fs::rename(&new, &program).and_then(|()| match works(&program) {
            Ok(true) => Ok(()),
            Ok(false) => Err(io::Error::other("the new version does not start")),
            Err(error) => Err(error),
        });
        if replaced.is_err() {
            let _ = fs::remove_file(&new);
            let _ = fs::remove_file(&program);
            if let Some(old) = old {
                fs::rename(old, &program)?;
            }
        }
        replaced
    }
}

pub fn installed_program() -> Option<PathBuf> {
    Some(Place::get()?.program())
}

pub fn is_installed() -> bool {
    let same = || {
        let running = fs::canonicalize(std::env::current_exe().ok()?).ok()?;
        Some(running == fs::canonicalize(installed_program()?).ok()?)
    };
    same().unwrap_or(false)
}

pub fn other_instance_runs() -> bool {
    installed_program().is_some_and(|program| platform::runs_elsewhere(&program))
}

pub fn start_installed() -> io::Result<Child> {
    let program = installed_program().ok_or(io::ErrorKind::NotFound)?;
    Command::new(program).spawn()
}

fn elevated(program: &Path, arguments: &str) -> Result<(), String> {
    match platform::run_as_admin(program, arguments) {
        Ok(Some(0)) => Ok(()),
        Ok(Some(code)) if code == u32::from(REJECTED) => {
            Err("The file is not the one GitHub offers and was not installed.".into())
        }
        Ok(Some(_)) => Err("The files could not be replaced. Nothing was changed.".into()),
        Ok(None) => Err("Windows needs your permission for this. Nothing was changed.".into()),
        Err(error) => Err(format!("Windows reported: {}", error.message())),
    }
}

pub fn install() -> Result<(), String> {
    let setup = std::env::current_exe().map_err(|error| error.to_string())?;
    elevated(&setup, INSTALL)
}

pub fn apply(setup: &[u8]) -> Result<(), String> {
    let program = installed_program().ok_or("PassLocker is not installed.")?;
    let folder = std::env::temp_dir().join(format!("PassLocker-Update-{}", std::process::id()));
    let file = folder.join("setup.exe");
    let result = match fs::create_dir_all(&folder).and_then(|()| fs::write(&file, setup)) {
        Ok(()) => elevated(&program, &format!("{UPDATE} \"{}\"", file.display())),
        Err(error) => Err(format!("The download could not be saved: {error}")),
    };
    let _ = fs::remove_file(file);
    let _ = fs::remove_dir(folder);
    result
}

pub fn uninstall() -> Result<(), String> {
    let program = installed_program().ok_or("PassLocker is not installed.")?;
    elevated(&program, REMOVE)?;
    extension::unregister();
    let _ = startup::turn_off();
    Ok(())
}

pub fn run_task(arguments: &[std::ffi::OsString]) -> Option<ExitCode> {
    let task = arguments.first()?.to_str()?;
    if ![INSTALL, UPDATE, REMOVE, REGISTER, CLEAN_UP].contains(&task) {
        return None;
    }
    platform::load_system_libraries_only();
    let done = Place::get()
        .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
        .and_then(|place| match task {
            INSTALL => {
                let content = fs::read(std::env::current_exe()?)?;
                put_in_place(&place, &content)
            }
            UPDATE => {
                let file = arguments.get(1).ok_or(io::ErrorKind::InvalidInput)?;
                let content = fs::read(file)?;
                let newest = update::check().map_err(io::Error::other)?;
                apply_update(&place, &content, newest)
            }
            REMOVE => remove(&place),
            REGISTER => register(&place),
            _ => {
                clean_up(&place);
                Ok(())
            }
        });
    Some(match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) if error.kind() == io::ErrorKind::InvalidData => ExitCode::from(REJECTED),
        Err(_) => ExitCode::from(FAILED),
    })
}

fn apply_update(place: &Place, content: &[u8], newest: Option<Release>) -> io::Result<()> {
    match newest {
        Some(release) if release.matches(content) => put_in_place(place, content),
        _ => Err(io::ErrorKind::InvalidData.into()),
    }
}

fn put_in_place(place: &Place, content: &[u8]) -> io::Result<()> {
    place.replace_program(content, |program| {
        let mut child = Command::new(program).arg(REGISTER).spawn()?;
        let limit = Instant::now() + REGISTER_LIMIT;
        while Instant::now() < limit {
            if let Some(status) = child.try_wait()? {
                return Ok(status.success());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        child.kill()?;
        child.wait()?;
        Ok(false)
    })?;
    if !place.old_programs().is_empty() {
        let _ = Command::new(place.program()).arg(CLEAN_UP).spawn();
    }
    Ok(())
}

fn register(place: &Place) -> io::Result<()> {
    let program = place.program();
    platform::create_shortcut(&place.shortcut(), &program)?;
    platform::register_uninstaller(&program, &update::current_version().to_string())?;
    Ok(())
}

fn clean_up(place: &Place) {
    let limit = Instant::now() + CLEAN_UP_LIMIT;
    loop {
        let left: Vec<_> = place
            .old_programs()
            .into_iter()
            .filter(|old| fs::remove_file(old).is_err())
            .collect();
        if left.is_empty() {
            return;
        }
        if Instant::now() >= limit {
            left.iter().for_each(|old| platform::delete_on_restart(old));
            return;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

fn remove(place: &Place) -> io::Result<()> {
    if place.program().exists() {
        place.set_program_aside()?;
    }
    match fs::remove_file(place.shortcut()) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    platform::unregister_uninstaller()?;
    for old in place.old_programs() {
        if fs::remove_file(&old).is_err() {
            platform::delete_on_restart(&old);
        }
    }
    if fs::remove_dir(&place.folder).is_err() {
        platform::delete_on_restart(&place.folder);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(folder: &Path) -> Place {
        Place {
            folder: folder.join("program"),
            menu: folder.join("menu"),
        }
    }

    #[test]
    fn a_new_version_replaces_the_old_one_and_cleans_up() {
        let folder = tempfile::tempdir().unwrap();
        let place = place(folder.path());
        place.replace_program(b"one", |_| Ok(true)).unwrap();
        assert!(place.old_programs().is_empty());
        place
            .replace_program(b"two", |program| Ok(fs::read(program)? == b"two"))
            .unwrap();
        assert_eq!(fs::read(place.program()).unwrap(), b"two");
        assert_eq!(place.old_programs().len(), 1);
        clean_up(&place);
        let files = fs::read_dir(&place.folder).unwrap().count();
        assert_eq!(files, 1);
    }

    #[test]
    fn a_broken_version_is_rolled_back() {
        let folder = tempfile::tempdir().unwrap();
        let place = place(folder.path());
        assert!(place.replace_program(b"bad", |_| Ok(false)).is_err());
        assert!(!place.program().exists());
        place.replace_program(b"good", |_| Ok(true)).unwrap();
        for broken in [Ok(false), Err(io::Error::other("does not start"))] {
            assert!(place.replace_program(b"bad", |_| broken).is_err());
            assert_eq!(fs::read(place.program()).unwrap(), b"good");
            assert_eq!(fs::read_dir(&place.folder).unwrap().count(), 1);
        }
    }

    #[test]
    fn unknown_files_are_rejected_before_anything_changes() {
        let folder = tempfile::tempdir().unwrap();
        let place = place(folder.path());
        let other = format!("0.3.0 {}", "0".repeat(64)).parse().ok();
        assert!(other.is_some());
        for newest in [other, None] {
            let error = apply_update(&place, b"unknown", newest).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
            assert!(!place.folder.exists());
        }
    }
}
