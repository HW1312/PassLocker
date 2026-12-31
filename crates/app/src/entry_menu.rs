use gpui_kit::{
    assets::IconName,
    component::menu::{PopupMenu, PopupMenuItem},
    *,
};
use vault_core::{Entry, EntryId, FieldKind, unix_now};

use crate::{
    app::PassLocker,
    entries::{in_sentence, web_link},
};

type Act = fn(&mut PassLocker, EntryId, &mut Window, &mut Context<PassLocker>);

pub fn entry_menu(
    this: WeakEntity<PassLocker>,
    entry: &Entry,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    let id = entry.id;
    let in_trash = entry.deleted_at.is_some();
    let favorite = entry.favorite;
    let has_username = !entry.is_secret() && !entry.username.is_empty();
    let has_password = !entry.is_secret() && !entry.password.is_empty();
    let has_code = entry.otp.is_some();
    let link = entry.websites().find_map(|url| web_link(url));
    let secret = entry
        .fields
        .iter()
        .position(|field| field.kind != FieldKind::Text)
        .map(|index| (index, entry.fields[index].label.clone()));
    move |menu, _, _| {
        let item = |label: &'static str, icon: IconName, act: Act| {
            let this = this.clone();
            PopupMenuItem::new(label)
                .icon(icon)
                .on_click(move |_, window, cx| {
                    this.update(cx, |this, cx| act(this, id, window, cx)).ok();
                })
        };
        if in_trash {
            return menu
                .item(item("Restore", IconName::Undo2, PassLocker::restore))
                .separator()
                .item(
                    item(
                        "Delete permanently …",
                        IconName::Trash,
                        PassLocker::purge_entry,
                    )
                    .danger(),
                );
        }
        let mut menu = menu;
        if has_username {
            menu = menu.item(item(
                "Copy username",
                IconName::User,
                PassLocker::copy_username,
            ));
        }
        if has_password {
            menu = menu.item(item(
                "Copy password",
                IconName::Copy,
                PassLocker::copy_password,
            ));
        }
        if let Some((index, label)) = secret.clone() {
            let this = this.clone();
            menu = menu.item(
                PopupMenuItem::new(format!("Copy {}", in_sentence(&label)))
                    .icon(IconName::Copy)
                    .on_click(move |_, window, cx| {
                        let read =
                            move |entry: &Entry| Some(entry.fields.get(index)?.value.clone());
                        this.update(cx, |this, cx| this.copy_field(id, &label, read, window, cx))
                            .ok();
                    }),
            );
        }
        if has_code {
            menu = menu.item(item(
                "Copy one-time code",
                IconName::ShieldCheck,
                PassLocker::copy_code,
            ));
        }
        if let Some(link) = link.clone() {
            menu = menu.item(
                PopupMenuItem::new("Open website")
                    .icon(IconName::ExternalLink)
                    .on_click(move |_, _, cx| cx.open_url(&link)),
            );
        }
        let (star, label) = if favorite {
            (IconName::StarFill, "Remove from favorites")
        } else {
            (IconName::Star, "Add to favorites")
        };
        menu.separator()
            .item(item(label, star, PassLocker::toggle_favorite))
            .item(item("Edit", IconName::Pencil, PassLocker::edit_entry))
            .separator()
            .item(item("Move to trash", IconName::Trash, PassLocker::trash_entry).danger())
    }
}

impl PassLocker {
    pub fn copy_username(&mut self, id: EntryId, window: &mut Window, cx: &mut Context<Self>) {
        self.copy_field(id, "Username", crate::entries::username, window, cx);
    }

    fn copy_password(&mut self, id: EntryId, window: &mut Window, cx: &mut Context<Self>) {
        self.copy_field(id, "Password", crate::entries::password, window, cx);
    }

    pub fn copy_code(&mut self, id: EntryId, window: &mut Window, cx: &mut Context<Self>) {
        let read = |entry: &Entry| entry.otp.as_ref()?.code_at(unix_now()).ok();
        self.copy_field(id, "One-time code", read, window, cx);
    }

    fn edit_entry(&mut self, id: EntryId, window: &mut Window, cx: &mut Context<Self>) {
        self.open_entry(id, cx);
        self.edit_selected(window, cx);
    }
}
