use std::{
    collections::HashSet,
    ffi::OsString,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Component, Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::{
    Win32::{
        Foundation::{
            CloseHandle, ERROR_CANCELLED, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND,
            ERROR_SUCCESS, FILETIME, GlobalFree, HANDLE, HGLOBAL, HLOCAL, HWND, LPARAM, LocalFree,
            POINT, RECT,
        },
        Graphics::Gdi::{
            BI_BITFIELDS, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap,
            CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, EnumDisplayMonitors, GetDC,
            GetDIBits, HDC, HMONITOR, MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint, ReleaseDC,
            SRCCOPY, SelectObject,
        },
        Security::{
            Authorization::{
                ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
            },
            DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, SetKernelObjectSecurity,
        },
        Storage::FileSystem::{MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW},
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoTaskMemFree, CoUninitialize, IPersistFile,
            },
            DataExchange::{
                CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber,
                OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
            },
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories},
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock},
            Registry::{
                HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_DWORD, REG_ROUTINE_FLAGS, REG_SZ,
                REG_VALUE_TYPE, RRF_RT_REG_BINARY, RRF_RT_REG_SZ, RegDeleteKeyValueW,
                RegDeleteTreeW, RegGetValueW, RegSetKeyValueW,
            },
            RemoteDesktop::{
                WTS_CURRENT_SESSION, WTS_SESSIONSTATE_LOCK, WTSFreeMemory, WTSINFOEXW,
                WTSQuerySessionInformationW, WTSSessionInfoEx,
            },
            Threading::{
                GetCurrentProcess, GetExitCodeProcess, GetProcessTimes, INFINITE, OpenProcess,
                PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
                WaitForSingleObject,
            },
        },
        UI::{
            Shell::{
                FOLDERID_CommonPrograms, FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads,
                FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86, IShellLinkW, KF_FLAG_DEFAULT,
                SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHDefExtractIconW, SHELLEXECUTEINFOW,
                SHGetKnownFolderPath, ShellExecuteExW, ShellLink,
            },
            WindowsAndMessaging::{
                DestroyIcon, EnumWindows, FindWindowW, GetCursorPos, GetIconInfo,
                GetWindowThreadProcessId, HICON, ICONINFO, IsIconic, IsWindowVisible, SW_HIDE,
                SW_SHOWNORMAL, SetWindowDisplayAffinity, ShowWindow, WDA_EXCLUDEFROMCAPTURE,
                WDA_MONITOR, WDA_NONE,
            },
        },
    },
    core::{BOOL, GUID, Interface, PCWSTR, PWSTR, Result, w},
};

const CF_UNICODETEXT: u32 = 13;
const CF_DIB: u32 = 8;
const BMP_HEADER: usize = 14;

pub fn protect_process() -> Result<()> {
    let rules = w!("D:P(A;;0x101001;;;OW)(A;;GA;;;SY)");
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: Windows allocates `descriptor`; it is freed exactly once.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            rules,
            SDDL_REVISION_1,
            &mut descriptor,
            None,
        )?;
        let applied =
            SetKernelObjectSecurity(GetCurrentProcess(), DACL_SECURITY_INFORMATION, descriptor);
        LocalFree(Some(HLOCAL(descriptor.0)));
        applied
    }
}

pub fn handle(window: &impl HasWindowHandle) -> Option<HWND> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as *mut _)),
        _ => None,
    }
}

pub fn is_shown(window: &impl HasWindowHandle) -> bool {
    // SAFETY: The handle belongs to the window, which is still open.
    handle(window).is_some_and(|window| unsafe {
        IsWindowVisible(window).as_bool() && !IsIconic(window).as_bool()
    })
}

pub fn hide(window: &impl HasWindowHandle) {
    if let Some(window) = handle(window) {
        // SAFETY: The handle belongs to the window, which is still open.
        let _ = unsafe { ShowWindow(window, SW_HIDE) };
    }
}

pub fn display_with_mouse() -> u64 {
    let mut mouse = POINT::default();
    // SAFETY: `mouse` is a valid target.
    unsafe {
        let _ = GetCursorPos(&mut mouse);
        MonitorFromPoint(mouse, MONITOR_DEFAULTTOPRIMARY).0 as u64
    }
}

pub fn wait_for_taskbar(limit: Duration) {
    let until = Instant::now() + limit;
    // SAFETY: Only looks for a window by the name of its class.
    while unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.is_err() && Instant::now() < until {
        thread::sleep(Duration::from_millis(250));
    }
}

pub fn set_capture_blocked(window: &impl HasWindowHandle, blocked: bool) -> Result<()> {
    let window = handle(window).ok_or_else(windows::core::Error::from_thread)?;
    // SAFETY: The handle belongs to the window, which is still open.
    unsafe {
        if !blocked {
            return SetWindowDisplayAffinity(window, WDA_NONE);
        }
        SetWindowDisplayAffinity(window, WDA_EXCLUDEFROMCAPTURE)
            .or_else(|_| SetWindowDisplayAffinity(window, WDA_MONITOR))
    }
}

struct OpenedClipboard;

impl OpenedClipboard {
    fn open() -> Result<Self> {
        let mut attempt = 0;
        loop {
            match unsafe { OpenClipboard(None) } {
                Ok(()) => return Ok(Self),
                Err(error) if attempt >= 10 => return Err(error),
                Err(_) => {
                    attempt += 1;
                    thread::sleep(Duration::from_millis(10));
                }
            }
        }
    }

    fn set(&self, format: u32, bytes: &[u8]) -> Result<()> {
        // SAFETY: The block holds `bytes.len()` bytes and is freed unless Windows took it over.
        unsafe {
            let block: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
            let target = GlobalLock(block).cast::<u8>();
            if target.is_null() {
                let error = windows::core::Error::from_thread();
                let _ = GlobalFree(Some(block));
                return Err(error);
            }
            target.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
            let _ = GlobalUnlock(block);
            if let Err(error) = SetClipboardData(format, Some(HANDLE(block.0))) {
                let _ = GlobalFree(Some(block));
                return Err(error);
            }
        }
        Ok(())
    }
}

impl Drop for OpenedClipboard {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipboardTicket(u32);

pub fn copy_secret(text: &str) -> Result<ClipboardTicket> {
    let mut utf16: Vec<u8> = text
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    let result = (|| {
        let clipboard = OpenedClipboard::open()?;
        unsafe { EmptyClipboard()? };
        let no = 0u32.to_le_bytes();
        for name in [
            w!("ExcludeClipboardContentFromMonitorProcessing"),
            w!("CanIncludeInClipboardHistory"),
            w!("CanUploadToCloudClipboard"),
        ] {
            clipboard.set(register_format(name)?, &no)?;
        }
        clipboard.set(CF_UNICODETEXT, &utf16)
    })();
    utf16.fill(0);
    std::hint::black_box(&utf16);
    result?;
    Ok(ClipboardTicket(unsafe { GetClipboardSequenceNumber() }))
}

pub fn is_still_copied(ticket: ClipboardTicket) -> bool {
    // SAFETY: Only asks for a number.
    unsafe { GetClipboardSequenceNumber() == ticket.0 }
}

pub fn clear_clipboard(ticket: ClipboardTicket) {
    if !is_still_copied(ticket) {
        return;
    }
    if let Ok(_clipboard) = OpenedClipboard::open() {
        let _ = unsafe { EmptyClipboard() };
    }
}

pub fn clipboard_picture() -> Option<Vec<u8>> {
    let _clipboard = OpenedClipboard::open().ok()?;
    // SAFETY: Windows owns the block, which stays valid while the clipboard is open.
    let picture = unsafe {
        let block = HGLOBAL(GetClipboardData(CF_DIB).ok()?.0);
        let start = GlobalLock(block).cast::<u8>();
        if start.is_null() {
            return None;
        }
        let picture = std::slice::from_raw_parts(start, GlobalSize(block)).to_vec();
        let _ = GlobalUnlock(block);
        picture
    };
    bmp_file(&picture)
}

/// The clipboard holds a bitmap without the header that a file starts with.
fn bmp_file(picture: &[u8]) -> Option<Vec<u8>> {
    let number = |at: usize| Some(u32::from_le_bytes(*picture.get(at..)?.first_chunk()?));
    let (header, compression, used) = (number(0)?, number(16)?, number(32)?);
    let bits = u16::from_le_bytes(*picture.get(14..)?.first_chunk()?);
    let colors = match (used, bits) {
        (0, 1..=8) => 1 << bits,
        (used, _) => used,
    };
    let is_plain = header as usize == size_of::<BITMAPINFOHEADER>();
    let masks = if is_plain && compression == BI_BITFIELDS.0 {
        12
    } else {
        0
    };
    let before = u32::try_from(BMP_HEADER).ok()?;
    let pixels = colors
        .checked_mul(4)?
        .checked_add(masks)?
        .checked_add(header)?
        .checked_add(before)?;
    let length = u32::try_from(picture.len()).ok()?.checked_add(before)?;
    let mut file = Vec::with_capacity(length as usize);
    file.extend(b"BM");
    for number in [length, 0, pixels] {
        file.extend(number.to_le_bytes());
    }
    file.extend(picture);
    Some(file)
}

pub struct Screen {
    pub width: u32,
    pub height: u32,
    pub brightness: Vec<u8>,
}

pub fn screens() -> Vec<Screen> {
    unsafe extern "system" fn note(_: HMONITOR, _: HDC, place: *mut RECT, found: LPARAM) -> BOOL {
        // SAFETY: `found` points to the list below, which outlives the enumeration.
        unsafe { (*(found.0 as *mut Vec<RECT>)).push(*place) };
        true.into()
    }
    let mut places: Vec<RECT> = Vec::new();
    // SAFETY: `note` only runs during this call and is the only one using `places`.
    let _ =
        unsafe { EnumDisplayMonitors(None, None, Some(note), LPARAM(&raw mut places as isize)) };
    places.into_iter().filter_map(picture_of).collect()
}

fn picture_of(place: RECT) -> Option<Screen> {
    let (width, height) = (place.right - place.left, place.bottom - place.top);
    let (columns, rows) = (u32::try_from(width).ok()?, u32::try_from(height).ok()?);
    let mut pixels = vec![0u8; columns as usize * rows as usize * 4];
    // SAFETY: All handles are released here and the buffer has the size in the header.
    let lines = unsafe {
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        let before = SelectObject(memory, bitmap.into());
        let source = Some(screen);
        let copied = BitBlt(
            memory, 0, 0, width, height, source, place.left, place.top, SRCCOPY,
        );
        SelectObject(memory, before);
        let lines = if copied.is_ok() {
            GetDIBits(
                screen,
                bitmap,
                0,
                rows,
                Some(pixels.as_mut_ptr().cast()),
                &mut top_down(width, height),
                DIB_RGB_COLORS,
            )
        } else {
            0
        };
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        lines
    };
    let brightness = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| {
            let [blue, green, red, _] = pixel.map(u32::from);
            ((red * 299 + green * 587 + blue * 114) / 1000) as u8
        })
        .collect();
    pixels.fill(0);
    std::hint::black_box(&pixels);
    (lines == height).then_some(Screen {
        width: columns,
        height: rows,
        brightness,
    })
}

fn top_down(width: i32, height: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    }
}

fn register_format(name: PCWSTR) -> Result<u32> {
    match unsafe { RegisterClipboardFormatW(name) } {
        0 => Err(windows::core::Error::from_thread()),
        format => Ok(format),
    }
}

pub fn session_is_locked() -> bool {
    let mut buffer = PWSTR::null();
    let mut length = 0u32;
    // SAFETY: Size and level are checked before the union is read.
    unsafe {
        let queried = WTSQuerySessionInformationW(
            None,
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut buffer,
            &mut length,
        );
        if queried.is_err() || buffer.is_null() {
            return false;
        }
        let mut locked = false;
        if length as usize >= size_of::<WTSINFOEXW>() {
            let info = buffer.0.cast::<WTSINFOEXW>().read_unaligned();
            locked = info.Level == 1
                && info.Data.WTSInfoExLevel1.SessionFlags == WTS_SESSIONSTATE_LOCK as i32;
        }
        WTSFreeMemory(buffer.0.cast());
        locked
    }
}

pub fn wide(text: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

pub fn app_path(program: &str) -> Option<PathBuf> {
    let key = wide(format!(
        r"Software\Microsoft\Windows\CurrentVersion\App Paths\{program}"
    ));
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
        .into_iter()
        .find_map(|root| {
            let path = registry_text((root, PCWSTR(key.as_ptr())), PCWSTR::null())?;
            Some(PathBuf::from(path.trim_matches('"')))
        })
}

fn read_registry(
    (root, key): (HKEY, PCWSTR),
    name: PCWSTR,
    kind: REG_ROUTINE_FLAGS,
) -> Option<([u16; 1024], usize)> {
    let mut buffer = [0u16; 1024];
    let mut bytes = size_of_val(&buffer) as u32;
    let target = Some(buffer.as_mut_ptr().cast());
    // SAFETY: `bytes` states the real buffer size.
    let status = unsafe { RegGetValueW(root, key, name, kind, None, target, Some(&mut bytes)) };
    (status == ERROR_SUCCESS).then_some((buffer, bytes as usize))
}

pub fn registry_text(key: (HKEY, PCWSTR), name: PCWSTR) -> Option<String> {
    let (buffer, _) = read_registry(key, name, RRF_RT_REG_SZ)?;
    let length = buffer.iter().position(|unit| *unit == 0)?;
    let text = OsString::from_wide(&buffer[..length]);
    Some(text.to_string_lossy().into_owned())
}

pub fn registry_bytes(key: (HKEY, PCWSTR), name: PCWSTR) -> Option<Vec<u8>> {
    let (buffer, length) = read_registry(key, name, RRF_RT_REG_BINARY)?;
    let bytes = buffer.into_iter().flat_map(u16::to_le_bytes);
    Some(bytes.take(length).collect())
}

fn known_folder(id: &GUID) -> Option<PathBuf> {
    // SAFETY: Windows allocates the path; it is freed exactly once.
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let folder = PathBuf::from(OsString::from_wide(path.as_wide()));
        CoTaskMemFree(Some(path.0.cast()));
        Some(folder)
    }
}

pub fn export_folders() -> Vec<PathBuf> {
    [&FOLDERID_Downloads, &FOLDERID_Desktop, &FOLDERID_Documents]
        .into_iter()
        .filter_map(known_folder)
        .collect()
}

pub fn program_files() -> Option<PathBuf> {
    known_folder(&FOLDERID_ProgramFiles)
}

pub fn only_admins_can_change(program: &Path) -> bool {
    let folders = [&FOLDERID_ProgramFiles, &FOLDERID_ProgramFilesX86];
    cfg!(feature = "ui-driver")
        || folders
            .into_iter()
            .filter_map(known_folder)
            .any(|folder| is_inside(program, &folder))
}

fn is_inside(program: &Path, folder: &Path) -> bool {
    let lower = |path: &Path| PathBuf::from(path.to_string_lossy().to_lowercase());
    let has_detours = program
        .components()
        .any(|part| matches!(part, Component::ParentDir));
    !has_detours && lower(program).starts_with(lower(folder))
}

pub fn start_menu() -> Option<PathBuf> {
    known_folder(&FOLDERID_CommonPrograms)
}

pub fn load_system_libraries_only() {
    // SAFETY: Only sets a flag for libraries loaded later.
    let _ = unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) };
}

pub fn run_as_admin(program: &Path, arguments: &str) -> Result<Option<u32>> {
    let (file, parameters) = (wide(program), wide(arguments));
    let verb = if cfg!(feature = "ui-driver") {
        w!("open")
    } else {
        w!("runas")
    };
    let mut call = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: verb,
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(parameters.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: The strings outlive the call, and the process handle is closed exactly once.
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let started = ShellExecuteExW(&mut call);
        if com.is_ok() {
            CoUninitialize();
        }
        match started {
            Err(error) if error.code() == ERROR_CANCELLED.to_hresult() => return Ok(None),
            started => started?,
        }
        let mut code = 0;
        WaitForSingleObject(call.hProcess, INFINITE);
        let read = GetExitCodeProcess(call.hProcess, &mut code);
        let _ = CloseHandle(call.hProcess);
        read.map(|()| Some(code))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Program {
    pub id: u32,
    pub path: PathBuf,
    started: u64,
}

impl Program {
    pub fn of(id: u32) -> Option<Self> {
        let mut buffer = [0u16; 1024];
        let mut length = buffer.len() as u32;
        let mut times = [FILETIME::default(); 4];
        // SAFETY: `length` states the real size, and the handle is closed exactly once.
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?;
            let path = PWSTR(buffer.as_mut_ptr());
            let [created, exited, kernel, user] = &mut times;
            let read = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, path, &mut length)
                .and_then(|()| GetProcessTimes(process, created, exited, kernel, user));
            let _ = CloseHandle(process);
            read.ok()?;
        }
        let started = times[0];
        Some(Self {
            id,
            path: OsString::from_wide(&buffer[..length as usize]).into(),
            started: u64::from(started.dwHighDateTime) << 32 | u64::from(started.dwLowDateTime),
        })
    }

    pub fn current() -> Option<Self> {
        Self::of(std::process::id())
    }

    pub fn parent(&self) -> Option<Self> {
        let (_, parent) = processes().into_iter().find(|(id, _)| *id == self.id)?;
        Self::of(parent).filter(|parent| parent.started <= self.started)
    }

    pub fn is_named(&self, name: &str) -> bool {
        self.path
            .file_name()
            .is_some_and(|own| own.eq_ignore_ascii_case(name))
    }
}

fn processes() -> Vec<(u32, u32)> {
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut found = Vec::new();
    // SAFETY: `entry` states its real size, and the handle is closed exactly once.
    unsafe {
        let Ok(processes) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return found;
        };
        let mut more = Process32FirstW(processes, &mut entry).is_ok();
        while more {
            found.push((entry.th32ProcessID, entry.th32ParentProcessID));
            more = Process32NextW(processes, &mut entry).is_ok();
        }
        let _ = CloseHandle(processes);
    }
    found
}

fn processes_with_windows() -> HashSet<u32> {
    unsafe extern "system" fn note(window: HWND, found: LPARAM) -> BOOL {
        let mut process = 0;
        // SAFETY: `found` points to the set below, which outlives the enumeration.
        unsafe {
            GetWindowThreadProcessId(window, Some(&mut process));
            (*(found.0 as *mut HashSet<u32>)).insert(process);
        }
        true.into()
    }
    let mut found = HashSet::new();
    // SAFETY: `note` only runs during this call and is the only one using `found`.
    let _ = unsafe { EnumWindows(Some(note), LPARAM(&raw mut found as isize)) };
    found
}

pub fn runs_elsewhere(program: &Path) -> bool {
    let program = program.to_string_lossy().to_lowercase();
    let with_windows = processes_with_windows();
    processes()
        .into_iter()
        .filter(|(id, _)| *id != std::process::id() && with_windows.contains(id))
        .filter_map(|(id, _)| Program::of(id))
        .any(|other| other.path.to_string_lossy().to_lowercase() == program)
}

pub fn create_shortcut(shortcut: &Path, program: &Path) -> Result<()> {
    let (shortcut, target) = (wide(shortcut), wide(program));
    let folder = wide(program.parent().unwrap_or(program));
    // SAFETY: The strings outlive the calls, and COM is released after the last object.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let save = || -> Result<()> {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(PCWSTR(target.as_ptr()))?;
            link.SetWorkingDirectory(PCWSTR(folder.as_ptr()))?;
            link.SetDescription(w!("PassLocker"))?;
            link.cast::<IPersistFile>()?
                .Save(PCWSTR(shortcut.as_ptr()), true)
        };
        let saved = save();
        CoUninitialize();
        saved
    }
}

const UNINSTALLER: (HKEY, PCWSTR) = if cfg!(feature = "ui-driver") {
    (HKEY_CURRENT_USER, w!(r"Software\PassLocker-Test"))
} else {
    (
        HKEY_LOCAL_MACHINE,
        w!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\PassLocker"),
    )
};

pub fn register_uninstaller(program: &Path, version: &str) -> Result<()> {
    let folder = program.parent().unwrap_or(program);
    let texts = [
        (w!("DisplayName"), "PassLocker".to_owned()),
        (w!("DisplayVersion"), version.to_owned()),
        (w!("DisplayIcon"), program.display().to_string()),
        (w!("Publisher"), "HW1312".to_owned()),
        (w!("InstallLocation"), folder.display().to_string()),
        (
            w!("UninstallString"),
            format!("\"{}\" --uninstall", program.display()),
        ),
    ];
    let kilobytes = std::fs::metadata(program).map_or(0, |file| file.len() / 1024) as u32;
    let numbers = [
        (w!("NoModify"), 1),
        (w!("NoRepair"), 1),
        (w!("EstimatedSize"), kilobytes),
    ];
    for (name, text) in texts {
        set_registry_text(UNINSTALLER, name, &text)?;
    }
    for (name, number) in numbers {
        set_registry(UNINSTALLER, name, REG_DWORD, &u32::to_le_bytes(number))?;
    }
    Ok(())
}

fn set_registry(
    (root, key): (HKEY, PCWSTR),
    name: PCWSTR,
    kind: REG_VALUE_TYPE,
    data: &[u8],
) -> Result<()> {
    // SAFETY: The length matches the data.
    unsafe {
        let data = (data.as_ptr().cast(), data.len() as u32);
        RegSetKeyValueW(root, key, name, kind.0, Some(data.0), data.1).ok()
    }
}

pub fn set_registry_text(key: (HKEY, PCWSTR), name: PCWSTR, text: &str) -> Result<()> {
    let bytes: Vec<u8> = wide(text).into_iter().flat_map(u16::to_le_bytes).collect();
    set_registry(key, name, REG_SZ, &bytes)
}

pub fn delete_registry_value((root, key): (HKEY, PCWSTR), name: PCWSTR) -> Result<()> {
    // SAFETY: Only called for values that belong to PassLocker.
    match unsafe { RegDeleteKeyValueW(root, key, name) } {
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(()),
        status => status.ok(),
    }
}

fn delete_registry((root, key): (HKEY, PCWSTR)) -> Result<()> {
    // SAFETY: Only called for keys that belong to PassLocker.
    match unsafe { RegDeleteTreeW(root, key) } {
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(()),
        status => status.ok(),
    }
}

const BROWSERS: &[&str] = if cfg!(feature = "ui-driver") {
    &["Chromium"]
} else {
    &[
        r"Google\Chrome",
        r"Microsoft\Edge",
        r"BraveSoftware\Brave-Browser",
        "Chromium",
    ]
};

fn browser_keys(host: &str) -> impl Iterator<Item = Vec<u16>> {
    BROWSERS
        .iter()
        .map(move |browser| wide(format!(r"Software\{browser}\NativeMessagingHosts\{host}")))
}

pub fn register_browser_host(host: &str, manifest: &Path) -> Result<()> {
    let manifest = manifest.to_string_lossy();
    browser_keys(host).try_for_each(|key| {
        let key = (HKEY_CURRENT_USER, PCWSTR(key.as_ptr()));
        set_registry_text(key, PCWSTR::null(), &manifest)
    })
}

pub fn unregister_browser_host(host: &str) -> Result<()> {
    browser_keys(host)
        .try_for_each(|key| delete_registry((HKEY_CURRENT_USER, PCWSTR(key.as_ptr()))))
}

pub fn unregister_uninstaller() -> Result<()> {
    delete_registry(UNINSTALLER)
}

pub fn delete_on_restart(path: &Path) {
    let path = wide(path);
    // SAFETY: The path outlives the call.
    let _ = unsafe {
        MoveFileExW(
            PCWSTR(path.as_ptr()),
            PCWSTR::null(),
            MOVEFILE_DELAY_UNTIL_REBOOT,
        )
    };
}

pub fn program_icon(program: &Path, size: u32) -> Option<Vec<u8>> {
    let file = wide(program);
    let mut icon = HICON::default();
    // SAFETY: All handles are released here and the buffer has the size in `header`.
    unsafe {
        let extracted = SHDefExtractIconW(PCWSTR(file.as_ptr()), 0, 0, Some(&mut icon), None, size);
        if extracted.is_err() || icon.is_invalid() {
            return None;
        }
        let mut info = ICONINFO::default();
        let read = GetIconInfo(icon, &mut info);
        let _ = DestroyIcon(icon);
        read.ok()?;

        let mut pixels = vec![0u8; (size * size * 4) as usize];
        let mut header = top_down(size as i32, size as i32);
        let screen = GetDC(None);
        let lines = GetDIBits(
            screen,
            info.hbmColor,
            0,
            size,
            Some(pixels.as_mut_ptr().cast()),
            &mut header,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, screen);
        let _ = DeleteObject(info.hbmColor.into());
        let _ = DeleteObject(info.hbmMask.into());
        let visible = pixels.iter().skip(3).step_by(4).any(|alpha| *alpha != 0);
        (lines == size as i32 && visible).then_some(pixels)
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::{
        DataExchange::IsClipboardFormatAvailable,
        StationsAndDesktops::{CreateWindowStationW, SetProcessWindowStation},
    };

    use super::*;

    fn clipboard_text() -> Option<String> {
        let _clipboard = OpenedClipboard::open().unwrap();
        unsafe {
            let block = HGLOBAL(GetClipboardData(CF_UNICODETEXT).ok()?.0);
            let text = PCWSTR(GlobalLock(block).cast()).to_string().unwrap();
            let _ = GlobalUnlock(block);
            Some(text)
        }
    }

    fn drop_debug_privilege() {
        use windows::Win32::{
            Foundation::{CloseHandle, HANDLE},
            Security::{
                AdjustTokenPrivileges, LookupPrivilegeValueW, SE_DEBUG_NAME,
                TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
            },
            System::Threading::OpenProcessToken,
        };
        let mut token = HANDLE::default();
        let mut privileges = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            ..Default::default()
        };
        unsafe {
            let access = TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY;
            OpenProcessToken(GetCurrentProcess(), access, &mut token).unwrap();
            LookupPrivilegeValueW(None, SE_DEBUG_NAME, &mut privileges.Privileges[0].Luid).unwrap();
            AdjustTokenPrivileges(token, false, Some(&privileges), 0, None, None).unwrap();
            CloseHandle(token).unwrap();
        }
    }

    #[test]
    fn other_programs_cannot_open_the_process_for_reading_or_writing() {
        use windows::Win32::{
            Foundation::CloseHandle,
            System::Threading::{
                GetCurrentProcessId, OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_CREATE_THREAD,
                PROCESS_DUP_HANDLE, PROCESS_TERMINATE, PROCESS_VM_READ, PROCESS_VM_WRITE,
            },
        };
        const WRITE_DAC: PROCESS_ACCESS_RIGHTS = PROCESS_ACCESS_RIGHTS(0x0004_0000);
        let can_open = |rights| unsafe {
            OpenProcess(rights, false, GetCurrentProcessId())
                .map(|handle| CloseHandle(handle).unwrap())
                .is_ok()
        };
        let forbidden = [
            PROCESS_VM_READ,
            PROCESS_VM_WRITE,
            PROCESS_CREATE_THREAD,
            PROCESS_DUP_HANDLE,
            WRITE_DAC,
        ];
        drop_debug_privilege();
        assert!(forbidden.into_iter().all(can_open));
        protect_process().unwrap();
        assert!(!forbidden.into_iter().any(can_open));
        assert!(can_open(PROCESS_TERMINATE));
    }

    #[test]
    #[ignore = "only measures how long reading the real screens takes"]
    fn screen_reading_timing() {
        let start = std::time::Instant::now();
        let screens = screens();
        assert!(!screens.is_empty());
        println!("{} screens read in {:?}", screens.len(), start.elapsed());
        for screen in screens {
            let shades: std::collections::HashSet<u8> = screen.brightness.iter().copied().collect();
            let start = std::time::Instant::now();
            let _ =
                vault_core::otp::parse_qr_pixels(screen.width, screen.height, screen.brightness);
            let (width, height) = (screen.width, screen.height);
            println!(
                "{width}x{height}, {} shades, searched in {:?}",
                shades.len(),
                start.elapsed()
            );
        }
    }

    #[test]
    fn only_programs_in_protected_folders_count() {
        let inside = |program: &str| is_inside(Path::new(program), Path::new(r"C:\Program Files"));
        assert!(inside(
            r"c:\program files\Google\Chrome\Application\chrome.exe"
        ));
        assert!(!inside(r"C:\Program Files Fake\chrome.exe"));
        assert!(!inside(r"C:\Program Files\..\Users\me\chrome.exe"));
        assert!(!inside(r"C:\Users\me\AppData\Local\chrome.exe"));
    }

    #[test]
    fn copies_are_marked_private_and_cleared_only_if_still_ours() {
        const FULL_ACCESS: u32 = 0x000F_037F;
        unsafe {
            let station = CreateWindowStationW(None, 0, FULL_ACCESS, None).unwrap();
            SetProcessWindowStation(station).unwrap();
        }

        let first = copy_secret("Pässwörd \u{1f511}").unwrap();
        assert_eq!(clipboard_text().as_deref(), Some("Pässwörd \u{1f511}"));
        for name in [
            w!("ExcludeClipboardContentFromMonitorProcessing"),
            w!("CanIncludeInClipboardHistory"),
            w!("CanUploadToCloudClipboard"),
        ] {
            let format = register_format(name).unwrap();
            assert!(unsafe { IsClipboardFormatAvailable(format) }.is_ok());
        }

        let second = copy_secret("something else").unwrap();
        clear_clipboard(first);
        assert_eq!(clipboard_text().as_deref(), Some("something else"));
        clear_clipboard(second);
        assert_eq!(clipboard_text(), None);

        assert_eq!(clipboard_picture(), None);
        let picture: Vec<u8> = [40u32, 1, 1, 32 << 16 | 1, 0, 0, 0, 0, 0, 0, 0x00FF_FFFF]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        {
            let clipboard = OpenedClipboard::open().unwrap();
            unsafe { EmptyClipboard() }.unwrap();
            clipboard.set(CF_DIB, &picture).unwrap();
        }
        let file = clipboard_picture().unwrap();
        assert_eq!(&file[..2], b"BM");
        assert_eq!(file[10..14], 54u32.to_le_bytes());
        assert_eq!(file[14..][..picture.len()], picture);
        assert_eq!(bmp_file(&picture[..20]), None);
    }
}
