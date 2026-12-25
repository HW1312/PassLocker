use std::path::{Path, PathBuf};

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Icon, WindowExt,
        button::{Button, ButtonVariants},
        notification::Notification,
        v_flex,
    },
    prelude::*,
    *,
};
use vault_core::{Attachment, EntryId, attachment::LARGEST_FILE};
use zeroize::Zeroizing;

use crate::{
    app::PassLocker,
    entries::Editor,
    platform,
    widgets::{hint, row},
};

const KILOBYTE: f64 = 1024.;

pub fn size_label(bytes: usize) -> String {
    let kilobytes = bytes as f64 / KILOBYTE;
    if kilobytes < KILOBYTE {
        format!("{:.0} KB", kilobytes.ceil())
    } else {
        format!("{:.1} MB", kilobytes / KILOBYTE)
    }
}

fn read_file(path: &Path) -> Result<Attachment, String> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let failed = |error: std::io::Error| format!("“{name}” could not be read: {error}");
    let length = std::fs::metadata(path).map_err(failed)?.len();
    if length > LARGEST_FILE as u64 {
        return Err(format!("“{name}” is larger than 5 MB."));
    }
    let bytes = std::fs::read(path).map(Zeroizing::new).map_err(failed)?;
    Attachment::new(&*name, &bytes).map_err(|error| error.to_string())
}

fn choose_files(cx: &App) -> Task<Vec<PathBuf>> {
    #[cfg(feature = "ui-driver")]
    if let Some(files) = std::env::var_os("PASSLOCKER_TEST_FILES") {
        return Task::ready(std::env::split_paths(&files).collect());
    }
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: true,
        prompt: Some("Add files".into()),
    });
    cx.background_spawn(async move {
        match chosen.await {
            Ok(Ok(Some(paths))) => paths,
            _ => Vec::new(),
        }
    })
}

fn choose_place(name: &str, cx: &App) -> Task<Option<PathBuf>> {
    #[cfg(feature = "ui-driver")]
    if let Some(directory) = std::env::var_os("PASSLOCKER_TEST_SAVE") {
        return Task::ready(Some(PathBuf::from(directory).join(name)));
    }
    let downloads = platform::export_folders()
        .into_iter()
        .next()
        .unwrap_or_default();
    let chosen = cx.prompt_for_new_path(&downloads, Some(name));
    cx.background_spawn(async move {
        match chosen.await {
            Ok(Ok(path)) => path,
            _ => None,
        }
    })
}

impl PassLocker {
    fn add_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = choose_files(cx);
        cx.spawn_in(window, async move |this, cx| {
            let paths = chosen.await;
            let read = cx
                .background_spawn(async move {
                    paths
                        .iter()
                        .map(|path| read_file(path))
                        .collect::<Result<Vec<_>, _>>()
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                if let Err(message) = read.and_then(|files| this.attach(files)) {
                    window.push_notification(Notification::error(message), cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn attach(&mut self, files: Vec<Attachment>) -> Result<(), String> {
        let Some(main) = self.main() else {
            return Ok(());
        };
        let Some(editor) = &mut main.editor else {
            return Ok(());
        };
        let all = [editor.files.as_slice(), &files].concat();
        main.vault
            .data
            .check_room(editor.id(), &all)
            .map_err(|error| error.to_string())?;
        editor.files = all;
        Ok(())
    }

    pub fn save_copy(
        &mut self,
        id: EntryId,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(file) = self
            .main()
            .and_then(|main| main.vault.data.get(id)?.files.get(index).cloned())
        else {
            return;
        };
        let chosen = choose_place(&file.name, cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = chosen.await else { return };
            let written = cx
                .background_spawn(async move {
                    let bytes = file.bytes().map_err(|error| error.to_string())?;
                    std::fs::write(path, &*bytes).map_err(|error| error.to_string())
                })
                .await;
            this.update_in(cx, |_, window, cx| {
                window.push_notification(
                    match written {
                        Ok(()) => Notification::success("Saved. This copy is not encrypted."),
                        Err(message) => Notification::error(message).title("Not saved"),
                    },
                    cx,
                );
            })
            .ok();
        })
        .detach();
    }

    pub fn file_inputs(&self, editor: &Editor, cx: &mut Context<Self>) -> Div {
        let files: Vec<Div> = editor
            .files
            .iter()
            .enumerate()
            .map(|(index, file)| {
                row()
                    .w_full()
                    .child(
                        Icon::new(IconName::Paperclip)
                            .size_4()
                            .flex_none()
                            .text_color(cx.theme().muted_foreground),
                    )
                    .child(div().min_w_0().truncate().child(file.name.clone()))
                    .child(hint(size_label(file.size()), cx).flex_none())
                    .child(div().flex_1())
                    .child(
                        Button::new(("remove-file", index))
                            .ghost()
                            .icon(IconName::Trash)
                            .accessibility_label(format!("Remove {}", file.name))
                            .tooltip("Remove file")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(editor) =
                                    this.main().and_then(|main| main.editor.as_mut())
                                    && index < editor.files.len()
                                {
                                    editor.files.remove(index);
                                    cx.notify();
                                }
                            })),
                    )
            })
            .collect();
        v_flex()
            .w_full()
            .gap_1()
            .child(hint("Files", cx))
            .children(files)
            .child(
                row()
                    .child(
                        Button::new("add-files")
                            .outline()
                            .icon(IconName::Paperclip)
                            .label("Add file …")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.add_files(window, cx)),
                            ),
                    )
                    .child(hint("Encrypted in the vault, up to 5 MB each", cx).text_xs()),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{read_file, size_label};

    #[test]
    fn sizes_are_easy_to_read() {
        for (bytes, label) in [
            (0, "0 KB"),
            (1, "1 KB"),
            (2048, "2 KB"),
            (1024 * 1024, "1.0 MB"),
            (5 * 1024 * 1024, "5.0 MB"),
        ] {
            assert_eq!(size_label(bytes), label);
        }
    }

    #[test]
    fn only_readable_small_files_are_added() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("codes.txt");
        std::fs::write(&path, "1234").unwrap();
        let file = read_file(&path).unwrap();
        assert_eq!((file.name.as_str(), file.size()), ("codes.txt", 4));
        assert!(read_file(directory.path()).is_err());
        let big = std::fs::File::create(&path).unwrap();
        big.set_len(vault_core::attachment::LARGEST_FILE as u64 + 1)
            .unwrap();
        assert_eq!(
            read_file(&path).unwrap_err(),
            "“codes.txt” is larger than 5 MB."
        );
    }
}
