use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString, assets::Assets, assets::icon_assets};

icon_assets!(
    OwnIcons,
    [
        ArrowDownWideNarrow,
        BellOff,
        Blocks,
        Braces,
        CalendarClock,
        CameraOff,
        ClipboardCheck,
        ClipboardPaste,
        CreditCard,
        Database,
        DatabaseBackup,
        Dices,
        Download,
        FileCode,
        FolderInput,
        IdCard,
        Keyboard,
        KeyRound,
        LifeBuoy,
        ListChecks,
        Lock,
        Palette,
        Paperclip,
        Pencil,
        Power,
        Puzzle,
        QrCode,
        ScanQrCode,
        Server,
        ShieldCheck,
        SquareCheckBig,
        Star,
        StarFill,
        StickyNote,
        Store,
        Terminal,
        Ticket,
        Timer,
        Trash,
        Undo2,
        Wifi
    ]
);

pub const LOGO: &str = "logo.svg";

pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == LOGO {
            return Ok(Some(Cow::Borrowed(include_bytes!("../assets/logo.svg"))));
        }
        match OwnIcons.load(path)? {
            Some(icon) => Ok(Some(icon)),
            None => Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut found = Assets.list(path)?;
        found.extend(OwnIcons.list(path)?);
        Ok(found)
    }
}
