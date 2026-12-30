use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::SystemTime,
};

use gpui_kit::{
    RenderImage,
    assets::IconName,
    component::{ActiveTheme, Icon},
    prelude::*,
    *,
};
use image::{Frame, RgbaImage};
use vault_core::Source;

use crate::platform::{self, Program};

struct Known {
    name: &'static str,
    program: &'static str,
    data: &'static str,
    password_page: &'static str,
}

const KNOWN: [Known; 3] = [
    Known {
        name: "Chrome",
        program: "chrome.exe",
        data: r"Google\Chrome\User Data",
        password_page: "chrome://password-manager/settings",
    },
    Known {
        name: "Brave",
        program: "brave.exe",
        data: r"BraveSoftware\Brave-Browser\User Data",
        password_page: "brave://password-manager/settings",
    },
    Known {
        name: "Edge",
        program: "msedge.exe",
        data: r"Microsoft\Edge\User Data",
        password_page: "edge://settings/autofill/passwords",
    },
];

pub struct Browser {
    pub name: &'static str,
    pub password_page: &'static str,
    pub profiles: Vec<Source>,
    pub favicons: Vec<PathBuf>,
    program: PathBuf,
    icon: Option<Arc<RenderImage>>,
}

impl Browser {
    pub fn open_profile(&self, profile: &Source) -> std::io::Result<()> {
        Command::new(&self.program)
            .arg(format!("--profile-directory={}", profile.profile))
            .spawn()
            .map(drop)
    }
}

pub fn detect() -> Vec<Browser> {
    let Some(base) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else {
        return Vec::new();
    };
    KNOWN
        .iter()
        .filter_map(|known| {
            let state = std::fs::read(base.join(known.data).join("Local State")).ok()?;
            let profiles = profiles(known.name, &state);
            if profiles.is_empty() {
                return None;
            }
            let program = platform::app_path(known.program).filter(|path| path.is_file())?;
            Some(Browser {
                name: known.name,
                password_page: known.password_page,
                favicons: profiles
                    .iter()
                    .map(|profile| {
                        base.join(known.data)
                            .join(&profile.profile)
                            .join("Favicons")
                    })
                    .collect(),
                profiles,
                icon: load_icon(&program),
                program,
            })
        })
        .collect()
}

pub fn name_of(program: &Program) -> String {
    name_of_file(&program.path)
}

pub fn name_of_file(program: &Path) -> String {
    let file = program.file_name().unwrap_or_default();
    let known = KNOWN
        .iter()
        .find(|known| file.eq_ignore_ascii_case(known.program));
    known.map_or_else(
        || file.to_string_lossy().into_owned(),
        |known| known.name.to_owned(),
    )
}

fn profiles(browser: &str, local_state: &[u8]) -> Vec<Source> {
    let state: serde_json::Value = serde_json::from_slice(local_state).unwrap_or_default();
    let Some(cache) = state["profile"]["info_cache"].as_object() else {
        return Vec::new();
    };
    let mut found: Vec<Source> = cache
        .iter()
        .filter(|(folder, _)| !folder.is_empty() && !folder.contains(['/', '\\', '"']))
        .map(|(folder, info)| Source {
            browser: browser.to_owned(),
            profile: folder.clone(),
            name: match info["name"].as_str().map(str::trim) {
                None | Some("") => folder.clone(),
                Some(name) => name.to_owned(),
            },
        })
        .collect();
    let names: Vec<String> = found.iter().map(|source| source.name.clone()).collect();
    for source in &mut found {
        if names.iter().filter(|name| **name == source.name).count() > 1 {
            source.name = format!("{} ({})", source.name, source.profile);
        }
    }
    found.sort_by_cached_key(|source| source.name.to_lowercase());
    found
}

fn load_icon(program: &Path) -> Option<Arc<RenderImage>> {
    const SIZE: u32 = 48;
    let pixels = platform::program_icon(program, SIZE)?;
    let image = RgbaImage::from_raw(SIZE, SIZE, pixels)?;
    Some(Arc::new(RenderImage::new(vec![Frame::new(image)])))
}

pub fn icon(browsers: &[Browser], name: &str, cx: &App) -> AnyElement {
    match browsers
        .iter()
        .find(|browser| browser.name == name)
        .and_then(|browser| browser.icon.clone())
    {
        Some(icon) => img(icon).size_4().flex_none().into_any_element(),
        None => Icon::new(IconName::Globe)
            .size_4()
            .flex_none()
            .text_color(cx.theme().muted_foreground)
            .into_any_element(),
    }
}

type Stamp = (SystemTime, u64);

pub struct ExportWatch {
    pub source: Source,
    pub password_page: &'static str,
    folders: Vec<PathBuf>,
    ignored: HashMap<PathBuf, Stamp>,
    last_seen: HashMap<PathBuf, Stamp>,
}

impl ExportWatch {
    pub fn new(source: Source, password_page: &'static str, folders: Vec<PathBuf>) -> Self {
        Self {
            source,
            password_page,
            ignored: csv_files(&folders),
            last_seen: HashMap::new(),
            folders,
        }
    }

    pub fn poll(&mut self) -> Vec<PathBuf> {
        let current = csv_files(&self.folders);
        let ready = current
            .iter()
            .filter(|(path, stamp)| {
                self.ignored.get(*path) != Some(stamp) && self.last_seen.get(*path) == Some(stamp)
            })
            .map(|(path, _)| path.clone())
            .collect();
        self.last_seen = current;
        ready
    }

    pub fn ignore(&mut self, path: &Path) {
        if let Some(stamp) = self.last_seen.get(path) {
            self.ignored.insert(path.to_owned(), *stamp);
        }
    }
}

fn csv_files(folders: &[PathBuf]) -> HashMap<PathBuf, Stamp> {
    folders
        .iter()
        .filter_map(|folder| std::fs::read_dir(folder).ok())
        .flatten()
        .filter_map(|file| {
            let file = file.ok()?;
            let path = file.path();
            if !path.extension()?.eq_ignore_ascii_case("csv") {
                return None;
            }
            let info = file.metadata().ok()?;
            let stamp = (info.modified().ok()?, info.len());
            info.is_file().then_some((path, stamp))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use vault_core::Source;

    use super::{ExportWatch, profiles};

    #[test]
    fn reads_only_usable_profiles_and_tells_namesakes_apart() {
        let state = r#"{"profile":{"info_cache":{
            "Default":{"name":"Personal","user_name":"x@example.com"},
            "Profile 1":{"name":"Work"},
            "Profile 2":{"name":"Work"},
            "Profile 3":{},
            "..\\\\evil":{"name":"x"}}}}"#;
        let names: Vec<_> = profiles("Chrome", state.as_bytes())
            .into_iter()
            .map(|source| source.name)
            .collect();
        assert_eq!(
            names,
            [
                "Personal",
                "Profile 3",
                "Work (Profile 1)",
                "Work (Profile 2)"
            ]
        );
        assert!(profiles("Chrome", b"broken").is_empty());
        assert!(profiles("Chrome", b"{}").is_empty());
    }

    #[test]
    fn watch_reports_new_and_overwritten_files_once_they_are_complete() {
        let folder = std::env::temp_dir().join(format!("passlocker-watch-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (old, new) = (folder.join("old.csv"), folder.join("new.CSV"));
        std::fs::write(&old, "old").unwrap();
        std::fs::write(folder.join("image.png"), "x").unwrap();
        let source = Source {
            browser: "Chrome".into(),
            profile: "Default".into(),
            name: "Personal".into(),
        };
        let mut watch = ExportWatch::new(source, "", vec![folder.clone()]);
        assert!(watch.poll().is_empty());
        assert!(watch.poll().is_empty());

        std::fs::write(&new, "half").unwrap();
        assert!(watch.poll().is_empty());
        std::fs::write(&new, "half and whole").unwrap();
        assert!(watch.poll().is_empty());
        assert_eq!(watch.poll(), std::slice::from_ref(&new));

        watch.ignore(&new);
        assert!(watch.poll().is_empty());
        std::fs::write(&old, "overwritten").unwrap();
        assert!(watch.poll().is_empty());
        assert_eq!(watch.poll(), [old]);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
