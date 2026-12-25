//! Everything that talks to Windows directly.

use std::{
    collections::BTreeSet,
    ffi::{OsStr, OsString, c_void},
    fs,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

use airtwine_core::Battery;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use windows::{
    Data::Xml::Dom::XmlDocument,
    Foundation::{IPropertyValue, TypedEventHandler},
    UI::Notifications::{ToastActivatedEventArgs, ToastNotification, ToastNotificationManager},
    Win32::{
        Foundation::{
            CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, WPARAM,
        },
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize},
            DataExchange::{AddClipboardFormatListener, COPYDATASTRUCT},
            LibraryLoader::GetModuleHandleW,
            Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
            Registry::{
                HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegDeleteTreeW,
                RegGetValueW, RegSetKeyValueW,
            },
            SystemInformation::{GetLocalTime, GetTickCount},
            Threading::{
                CreateMutexW, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
                QueryFullProcessImageNameW,
            },
        },
        UI::{
            Accessibility::{HWINEVENTHOOK, SetWinEventHook},
            Input::KeyboardAndMouse::{
                GetLastInputInfo, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
                LASTINPUTINFO, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_WIN, RegisterHotKey,
                SendInput, UnregisterHotKey, VIRTUAL_KEY, VK_CONTROL, VK_V,
            },
            Shell::{
                FOLDERID_Downloads, ILFree, KF_FLAG_DEFAULT, QUNS_BUSY, QUNS_PRESENTATION_MODE,
                QUNS_RUNNING_D3D_FULL_SCREEN, SHGetKnownFolderPath, SHOpenFolderAndSelectItems,
                SHParseDisplayName, SHQueryUserNotificationState,
                SetCurrentProcessExplicitAppUserModelID, ShellExecuteW,
            },
            WindowsAndMessaging::{
                ASFW_ANY, AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW,
                DispatchMessageW, EVENT_SYSTEM_FOREGROUND, EnumWindows, FindWindowW,
                GetForegroundWindow, GetMessageW, GetWindowTextLengthW, GetWindowThreadProcessId,
                IsWindowVisible, MSG, PBT_APMPOWERSTATUSCHANGE, PBT_APMRESUMEAUTOMATIC,
                PostMessageW, RegisterClassW, SW_SHOWNORMAL, SendMessageW, SetForegroundWindow,
                WINDOW_EX_STYLE, WINDOW_STYLE, WINEVENT_OUTOFCONTEXT, WM_APP, WM_CLIPBOARDUPDATE,
                WM_COPYDATA, WM_HOTKEY, WM_POWERBROADCAST, WNDCLASSW,
            },
        },
    },
    core::{BOOL, HSTRING, IInspectable, Interface, PCWSTR, PWSTR, Ref, h, w},
};

use crate::{quiet::Kind, text::TEXT};

const CLASS: PCWSTR = w!("AirtwineBackground");
const SHOW: u32 = WM_APP + 1;
const KEYS: u32 = WM_APP + 2;
const FILES: usize = 1;
const APP_ID: PCWSTR = w!("Airtwine");
/// Who the notifications are from. The shortcut in the start menu has the same name.
const TOAST_ID: PCWSTR = w!("io.github.airtwine");
const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");

#[derive(Clone, Debug)]
pub enum Signal {
    /// The program was started a second time.
    Show,
    /// The same with `--panel`.
    Panel,
    /// The same with files to send.
    Files(Vec<PathBuf>),
    Power,
    Resumed,
    /// Something new is in the clipboard.
    Copied,
    /// The keys for the clipboard history.
    History,
    /// Another program is in front.
    Front,
}

static ON_SIGNAL: OnceLock<Box<dyn Fn(Signal) + Send + Sync>> = OnceLock::new();

/// `false` when Airtwine already runs. The other one is then told what this one was started for.
pub fn claim_single_instance(data: &Path, wish: &Signal) -> bool {
    // Another data folder is another device, which helps while trying things out.
    let name = HSTRING::from(format!("Airtwine {}", data.display()).replace('\\', "/"));
    // SAFETY: plain calls. The mutex stays open on purpose until the process ends.
    unsafe {
        let taken =
            CreateMutexW(None, false, &name).is_err() || GetLastError() == ERROR_ALREADY_EXISTS;
        if taken && let Ok(window) = FindWindowW(CLASS, &title(data)) {
            // Only the program in front may hand the front to another one.
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            match wish {
                Signal::Files(paths) => send_paths(window, paths),
                _ => {
                    let panel = matches!(wish, Signal::Panel);
                    let _ = PostMessageW(Some(window), SHOW, WPARAM(panel.into()), LPARAM(0));
                }
            }
        }
        !taken
    }
}

fn send_paths(window: HWND, paths: &[PathBuf]) {
    // No path contains a zero.
    let mut text: Vec<u16> = Vec::new();
    for path in paths {
        text.extend(path.as_os_str().encode_wide().chain([0]));
    }
    let data = COPYDATASTRUCT {
        dwData: FILES,
        cbData: (text.len() * 2) as u32,
        lpData: text.as_ptr().cast_mut().cast(),
    };
    // SAFETY: Windows copies the text before this returns.
    unsafe {
        SendMessageW(
            window,
            WM_COPYDATA,
            None,
            Some(LPARAM(&raw const data as isize)),
        );
    }
}

fn title(data: &Path) -> HSTRING {
    HSTRING::from(data.as_os_str())
}

/// An invisible window that hears about the battery, about waking up and about a second start.
pub fn listen(data: &Path, on_signal: impl Fn(Signal) + Send + Sync + 'static) {
    let _ = ON_SIGNAL.set(Box::new(on_signal));
    let title = title(data);
    thread::spawn(move || {
        // SAFETY: the class and the window belong to this thread, which runs their messages.
        let done = unsafe {
            (|| -> windows::core::Result<()> {
                let module = GetModuleHandleW(None)?;
                let class = WNDCLASSW {
                    lpfnWndProc: Some(on_message),
                    hInstance: module.into(),
                    lpszClassName: CLASS,
                    ..Default::default()
                };
                RegisterClassW(&class);
                let window = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    CLASS,
                    &title,
                    WINDOW_STYLE(0),
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    Some(module.into()),
                    None,
                )?;
                AddClipboardFormatListener(window)?;
                // Comes to this thread, with its messages.
                SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    None,
                    Some(on_front),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                );
                WINDOW.store(window.0 as usize, Ordering::Relaxed);
                register_keys(window);
                let mut message = MSG::default();
                while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                    DispatchMessageW(&message);
                }
                Ok(())
            })()
        };
        if let Err(err) = done {
            tracing::warn!("no background window: {err}");
        }
    });
}

/// The hidden window, once it is there.
static WINDOW: AtomicUsize = AtomicUsize::new(0);
static WANTED: Mutex<Option<Keys>> = Mutex::new(None);

/// What opens the clipboard history. `Win+V` belongs to Windows.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Keys {
    CtrlAltV,
    WinAltV,
    None,
}

pub fn set_history_keys(keys: Keys) {
    *WANTED.lock().unwrap() = Some(keys);
    let window = WINDOW.load(Ordering::Relaxed);
    if window != 0 {
        // Only the thread of the window may take the keys.
        // SAFETY: a plain message to this program's own window.
        let _ = unsafe { PostMessageW(Some(HWND(window as _)), KEYS, WPARAM(0), LPARAM(0)) };
    }
}

fn register_keys(window: HWND) {
    let modifiers = match *WANTED.lock().unwrap() {
        Some(Keys::CtrlAltV) => Some(MOD_CONTROL | MOD_ALT),
        Some(Keys::WinAltV) => Some(MOD_WIN | MOD_ALT),
        Some(Keys::None) | None => None,
    };
    // SAFETY: called on the thread that owns the window.
    unsafe {
        let _ = UnregisterHotKey(Some(window), 1);
        if let Some(modifiers) = modifiers
            && let Err(err) = RegisterHotKey(Some(window), 1, modifiers | MOD_NOREPEAT, 'V'.into())
        {
            tracing::warn!("another program has these keys: {err}");
        }
    }
}

extern "system" fn on_message(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let signal = match (message, w.0 as u32) {
        (WM_COPYDATA, _) => received_paths(l).map(Signal::Files),
        (SHOW, 0) => Some(Signal::Show),
        (SHOW, _) => Some(Signal::Panel),
        (WM_POWERBROADCAST, PBT_APMPOWERSTATUSCHANGE) => Some(Signal::Power),
        (WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC) => Some(Signal::Resumed),
        (WM_CLIPBOARDUPDATE, _) => Some(Signal::Copied),
        (WM_HOTKEY, _) => Some(Signal::History),
        (KEYS, _) => {
            register_keys(window);
            None
        }
        _ => None,
    };
    if let (Some(signal), Some(tell)) = (signal, ON_SIGNAL.get()) {
        tell(signal);
    }
    // SAFETY: passes on exactly what Windows handed in.
    unsafe { DefWindowProcW(window, message, w, l) }
}

extern "system" fn on_front(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    if let Some(tell) = ON_SIGNAL.get() {
        tell(Signal::Front);
    }
}

fn received_paths(data: LPARAM) -> Option<Vec<PathBuf>> {
    // SAFETY: with this message Windows passes a structure that stays valid until it is answered.
    let text = unsafe {
        let data = (data.0 as *const COPYDATASTRUCT).as_ref()?;
        if data.dwData != FILES || data.lpData.is_null() {
            return None;
        }
        std::slice::from_raw_parts(data.lpData.cast::<u8>(), data.cbData as usize)
    };
    // Nobody promises that the letters start at an even address.
    let text: Vec<u16> = text
        .as_chunks::<2>()
        .0
        .iter()
        .map(|two| u16::from_le_bytes(*two))
        .collect();
    let paths = text.split(|c| *c == 0).filter(|path| !path.is_empty());
    Some(paths.map(|path| OsString::from_wide(path).into()).collect())
}

pub fn is_in_front(window: *mut c_void) -> bool {
    // SAFETY: takes nothing and only returns a number.
    unsafe { GetForegroundWindow() }.0 == window
}

pub fn window_in_front() -> usize {
    // SAFETY: takes nothing and only returns a number.
    unsafe { GetForegroundWindow() }.0 as usize
}

/// Such as `chrome.exe`.
pub fn program_in_front() -> Option<String> {
    // SAFETY: takes nothing and only returns a number.
    program_of(unsafe { GetForegroundWindow() })
}

fn program_of(window: HWND) -> Option<String> {
    let mut name = [0; 1024];
    let mut size = name.len() as u32;
    // SAFETY: Windows writes at most `size` letters, and the handle is closed again.
    unsafe {
        let mut id = 0;
        GetWindowThreadProcessId(window, Some(&mut id));
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?;
        let got = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(name.as_mut_ptr()),
            &mut size,
        );
        let _ = CloseHandle(process);
        got.ok()?;
    }
    let path = PathBuf::from(OsString::from_wide(&name[..size as usize]));
    Some(path.file_name()?.to_string_lossy().to_lowercase())
}

/// Every program with a window that a person would see.
pub fn open_programs() -> Vec<String> {
    extern "system" fn on_window(window: HWND, all: LPARAM) -> BOOL {
        // SAFETY: `all` is the set below, which outlives the call.
        unsafe {
            if IsWindowVisible(window).as_bool() && GetWindowTextLengthW(window) > 0 {
                let all = &mut *(all.0 as *mut BTreeSet<String>);
                all.extend(program_of(window));
            }
        }
        true.into()
    }
    let mut all = BTreeSet::new();
    // SAFETY: calls back only until it returns.
    let _ = unsafe { EnumWindows(Some(on_window), LPARAM(&raw mut all as isize)) };
    for not_real in [
        "applicationframehost.exe",
        "textinputhost.exe",
        "airtwine.exe",
    ] {
        all.remove(not_real);
    }
    all.into_iter().collect()
}

/// Presses Ctrl+V in the window that was in front before.
pub fn paste_into(window: usize) {
    let key = |key: VIRTUAL_KEY, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    Default::default()
                },
                ..Default::default()
            },
        },
    };
    thread::sleep(Duration::from_millis(60));
    if window_in_front() != window {
        // SAFETY: Windows checks whether the window still exists.
        let _ = unsafe { SetForegroundWindow(HWND(window as _)) };
        thread::sleep(Duration::from_millis(80));
    }
    // Better nothing than the text in a wrong place.
    if window_in_front() == window {
        let keys = [
            key(VK_CONTROL, false),
            key(VK_V, false),
            key(VK_V, true),
            key(VK_CONTROL, true),
        ];
        // SAFETY: a complete list of key strokes with its right size.
        unsafe { SendInput(&keys, size_of::<INPUT>() as i32) };
    }
}

/// How long nobody has touched the mouse or the keyboard.
pub fn untouched() -> Duration {
    let mut last = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: a structure with its right size, and a call that only returns a number.
    let (known, now) = unsafe { (GetLastInputInfo(&mut last), GetTickCount()) };
    // Both start again at 0 after 49 days.
    let passed = if known.as_bool() {
        now.wrapping_sub(last.dwTime)
    } else {
        0
    };
    Duration::from_millis(passed.into())
}

/// A game, a film or a presentation fills the screen.
pub fn is_full_screen() -> bool {
    // SAFETY: takes nothing and only returns a number.
    let state = unsafe { SHQueryUserNotificationState() };
    state.is_ok_and(|state| {
        [
            QUNS_BUSY,
            QUNS_RUNNING_D3D_FULL_SCREEN,
            QUNS_PRESENTATION_MODE,
        ]
        .contains(&state)
    })
}

/// `None` on a computer without a battery.
pub fn battery() -> Option<Battery> {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: Windows fills the structure it is given.
    unsafe { GetSystemPowerStatus(&mut status) }.ok()?;
    // 128: no battery, 255: unknown.
    (status.BatteryFlag < 128 && status.BatteryLifePercent <= 100).then(|| Battery {
        percent: status.BatteryLifePercent.into(),
        charging: status.ACLineStatus == 1,
        // Windows does not say how warm it is.
        hot: false,
    })
}

// ---- Shell ----

/// A web page or a file. The caller makes sure that it is one of the two.
pub fn open(what: &OsStr) {
    let what = HSTRING::from(what);
    thread::spawn(move || {
        with_com(|| {
            // SAFETY: every string outlives the call.
            let code = unsafe {
                ShellExecuteW(
                    None,
                    w!("open"),
                    &what,
                    PCWSTR::null(),
                    PCWSTR::null(),
                    SW_SHOWNORMAL,
                )
            };
            // Above 32 means success, for historical reasons.
            if code.0 as usize <= 32 {
                tracing::warn!("Windows could not open it, code {}", code.0 as usize);
            }
        });
    });
}

/// Shows the file in Explorer.
pub fn reveal(path: &Path) {
    let path = HSTRING::from(path.as_os_str());
    thread::spawn(move || {
        with_com(|| {
            let mut item = std::ptr::null_mut();
            // SAFETY: Windows allocates `item`, which is freed below.
            unsafe {
                match SHParseDisplayName(&path, None, &mut item, 0, None) {
                    Ok(()) => {
                        if let Err(err) = SHOpenFolderAndSelectItems(item, None, 0) {
                            tracing::warn!("cannot show the file: {err}");
                        }
                        ILFree(Some(item));
                    }
                    Err(err) => tracing::warn!("cannot find the file: {err}"),
                }
            }
        });
    });
}

pub fn with_com<T>(work: impl FnOnce() -> T) -> T {
    // SAFETY: the thread is ours and ends right after.
    unsafe {
        let started = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let done = work();
        if started {
            CoUninitialize();
        }
        done
    }
}

pub fn downloads() -> PathBuf {
    // SAFETY: Windows allocates the text and it is freed after being copied.
    let known = unsafe {
        SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None).map(|text| {
            let path = std::ffi::OsString::from_wide(text.as_wide());
            CoTaskMemFree(Some(text.0.cast::<c_void>()));
            PathBuf::from(path)
        })
    };
    known.unwrap_or_else(|_| {
        let home = std::env::var_os("USERPROFILE").unwrap_or_default();
        Path::new(&home).join("Downloads")
    })
}

/// Makes Windows ask before it runs a program that came from the phone.
pub fn mark_if_runnable(path: &Path) {
    const RUNNABLE: [&str; 57] = [
        "7z",
        "appinstaller",
        "application",
        "appx",
        "bat",
        "chm",
        "cmd",
        "com",
        "cpl",
        "docm",
        "dotm",
        "exe",
        "gadget",
        "hta",
        "img",
        "inf",
        "iso",
        "jar",
        "jnlp",
        "js",
        "jse",
        "lnk",
        "msc",
        "msi",
        "msix",
        "msp",
        "one",
        "pif",
        "potm",
        "ppam",
        "ppsm",
        "pptm",
        "ps1",
        "py",
        "pyw",
        "pyz",
        "rar",
        "reg",
        "scf",
        "scr",
        "sldm",
        "tar",
        "url",
        "vb",
        "vbe",
        "vbs",
        "vhd",
        "vhdx",
        "ws",
        "wsc",
        "wsf",
        "wsh",
        "xlam",
        "xll",
        "xlsm",
        "xltm",
        "zip",
    ];
    let extension = path.extension().unwrap_or_default().to_ascii_lowercase();
    if RUNNABLE.iter().any(|known| extension == *known) {
        // What is in the common box is read-only, and then Windows takes no mark either.
        let rights = fs::metadata(path).map(|info| info.permissions());
        let locked = rights.ok().filter(|rights| rights.readonly());
        if let Some(rights) = &locked {
            let mut open = rights.clone();
            #[allow(clippy::permissions_set_readonly_false)]
            open.set_readonly(false);
            let _ = fs::set_permissions(path, open);
        }
        let mut mark = path.as_os_str().to_owned();
        mark.push(":Zone.Identifier");
        if let Err(err) = fs::write(mark, "[ZoneTransfer]\r\nZoneId=3\r\n") {
            tracing::debug!("not marked, probably no NTFS: {err}");
        }
        if let Some(rights) = locked {
            let _ = fs::set_permissions(path, rights);
        }
    }
}

// ---- Registry ----

pub fn starts_with_windows() -> bool {
    // SAFETY: only asks whether the value exists.
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            APP_ID,
            RRF_RT_REG_SZ,
            None,
            None,
            None,
        )
    }
    .is_ok()
}

pub fn set_starts_with_windows(on: bool) -> Result<()> {
    if on {
        let program = std::env::current_exe()?;
        let mut command = std::ffi::OsString::from("\"");
        command.push(program);
        command.push("\" --hidden");
        write_registry(RUN_KEY, APP_ID, &command)
    } else if starts_with_windows() {
        // SAFETY: deletes this program's own value.
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, APP_ID) }.ok()?;
        Ok(())
    } else {
        Ok(())
    }
}

fn write_registry(key: PCWSTR, name: PCWSTR, value: &OsStr) -> Result<()> {
    let letters: Vec<u16> = value.encode_wide().chain([0]).collect();
    let bytes = letters.len() * 2;
    // SAFETY: `letters` holds exactly `bytes` bytes.
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            REG_SZ.0,
            Some(letters.as_ptr().cast()),
            bytes.try_into()?,
        )
    }
    .ok()
    .context("cannot write the registry")
}

const EXPLORER: PCWSTR = w!(r"Software\Classes\*\shell\Airtwine");

/// Whether files have "Send to phone" in their menu in the Explorer.
pub fn is_in_explorer() -> bool {
    // SAFETY: only asks whether the value exists.
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            EXPLORER,
            w!("MUIVerb"),
            RRF_RT_REG_SZ,
            None,
            None,
            None,
        )
    }
    .is_ok()
}

pub fn set_in_explorer(on: bool) -> Result<()> {
    if on {
        let program = std::env::current_exe()?.display().to_string();
        write_registry(EXPLORER, w!("MUIVerb"), TEXT.explorer.as_ref())?;
        write_registry(EXPLORER, w!("Icon"), format!("\"{program}\"").as_ref())?;
        let command = w!(r"Software\Classes\*\shell\Airtwine\command");
        let line = format!("\"{program}\" \"%1\"");
        write_registry(command, PCWSTR::null(), line.as_ref())
    } else if is_in_explorer() {
        // SAFETY: deletes this program's own key.
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, EXPLORER) }.ok()?;
        Ok(())
    } else {
        Ok(())
    }
}

/// Minutes since midnight on the clock of this computer.
pub fn minute_of_day() -> u16 {
    // SAFETY: takes nothing and cannot fail.
    let now = unsafe { GetLocalTime() };
    now.wHour * 60 + now.wMinute
}

// ---- Notifications ----

/// Windows shows notifications only for programs that it knows by name.
pub fn register_for_toasts(data: &Path) {
    let key = w!(r"Software\Classes\AppUserModelId\io.github.airtwine");
    if let Err(err) = write_registry(key, w!("DisplayName"), OsStr::new("Airtwine")) {
        tracing::warn!("no notifications: {err:#}");
    }
    // It only takes a picture from a file.
    let icon = data.join("icon.png");
    let written = std::fs::write(&icon, include_bytes!("../icons/icon.png"));
    let done = written
        .map_err(Into::into)
        .and_then(|()| write_registry(key, w!("IconUri"), icon.as_os_str()));
    if let Err(err) = done {
        tracing::warn!("notifications without icon: {err:#}");
    }
    // SAFETY: sets a name for this process only.
    let _ = unsafe { SetCurrentProcessExplicitAppUserModelID(TOAST_ID) };
}

/// Clicks only arrive while the object is alive, so the last few are kept.
static TOASTS: Mutex<Vec<ToastNotification>> = Mutex::new(Vec::new());
const KEPT_TOASTS: usize = 40;

#[derive(Default)]
pub struct Toast<'a> {
    pub title: &'a str,
    pub body: &'a str,
    pub silent: bool,
    /// The app on the phone.
    pub from: &'a str,
    pub picture: Option<&'a Path>,
    pub can_reply: bool,
    /// Offers to be quiet, behind the three dots. Windows takes five buttons in all.
    pub mutes: &'a [(Kind, &'static str, String)],
    /// Stays until somebody takes or refuses the call.
    pub is_call: bool,
    pub can_answer: bool,
    /// The same one again replaces it. At most 64 letters.
    pub id: &'a str,
}

pub enum Clicked {
    Open,
    Reply(String),
    /// And for how long.
    Mute(Kind, &'static str),
    /// Takes the call, or refuses it.
    Answer(bool),
}

pub fn toast(title: &str, body: &str, silent: bool, on_click: impl Fn() + Send + 'static) {
    let plain = Toast {
        title,
        body,
        silent,
        ..Default::default()
    };
    show_toast(&plain, move |_| on_click());
}

pub fn show_toast(what: &Toast, on_click: impl Fn(Clicked) + Send + 'static) {
    let shown = (|| -> windows::core::Result<()> {
        let mut extra = String::new();
        if !what.from.is_empty() {
            extra += &format!(
                "<text placement=\"attribution\">{}</text>",
                escape(what.from)
            );
        }
        if let Some(picture) = what.picture {
            let picture = picture.to_string_lossy().replace('\\', "/");
            let picture = escape(&format!("file:///{picture}"));
            extra += &format!("<image placement=\"appLogoOverride\" src=\"{picture}\"/>");
        }
        let mut actions = String::new();
        if what.can_reply {
            actions += &format!(
                "<input id=\"reply\" type=\"text\" placeHolderContent=\"{}\"/>\
                 <action content=\"{}\" arguments=\"reply\" hint-inputId=\"reply\"/>",
                TEXT.reply, TEXT.send
            );
        }
        for (kind, how_long, label) in what.mutes {
            let which = if *kind == Kind::App { "app" } else { "talk" };
            actions += &format!(
                "<action content=\"{}\" arguments=\"mute-{which}-{how_long}\" placement=\"contextMenu\"/>",
                escape(label)
            );
        }
        if what.can_answer {
            actions += &format!(
                "<action content=\"{}\" arguments=\"accept\"/>\
                 <action content=\"{}\" arguments=\"refuse\"/>",
                TEXT.accept, TEXT.refuse
            );
        }
        let kind = match what.is_call {
            true => " scenario=\"incomingCall\"",
            false => "",
        };
        let mut after = String::new();
        if !actions.is_empty() {
            after += &format!("<actions>{actions}</actions>");
        }
        if what.silent {
            after += r#"<audio silent="true"/>"#;
        }
        let xml = XmlDocument::new()?;
        xml.LoadXml(&HSTRING::from(format!(
            "<toast{kind}><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text>\
             {extra}</binding></visual>{after}</toast>",
            escape(what.title),
            escape(what.body)
        )))?;
        let toast = ToastNotification::CreateToastNotification(&xml)?;
        if !what.id.is_empty() {
            toast.SetTag(&what.id.into())?;
            toast.SetGroup(TOAST_GROUP)?;
        }
        toast.Activated(&TypedEventHandler::new(
            move |_, args: Ref<IInspectable>| {
                on_click(args.as_ref().and_then(typed_reply).unwrap_or(Clicked::Open));
                Ok(())
            },
        ))?;
        // SAFETY: a constant, null-terminated text.
        let id = unsafe { TOAST_ID.to_hstring() };
        ToastNotificationManager::CreateToastNotifierWithId(&id)?.Show(&toast)?;
        let mut kept = TOASTS.lock().unwrap();
        kept.push(toast);
        let extra = kept.len().saturating_sub(KEPT_TOASTS);
        kept.drain(..extra);
        Ok(())
    })();
    if let Err(err) = shown {
        tracing::warn!("notification not shown: {err}");
    }
}

const TOAST_GROUP: &HSTRING = h!("phone");

fn typed_reply(args: &IInspectable) -> Option<Clicked> {
    let args: ToastActivatedEventArgs = args.cast().ok()?;
    match args.Arguments().ok()?.to_string().as_str() {
        "reply" => {}
        "mute-talk-hour" => return Some(Clicked::Mute(Kind::Person, "hour")),
        "mute-talk-always" => return Some(Clicked::Mute(Kind::Person, "always")),
        "mute-app-hour" => return Some(Clicked::Mute(Kind::App, "hour")),
        "mute-app-always" => return Some(Clicked::Mute(Kind::App, "always")),
        "accept" => return Some(Clicked::Answer(true)),
        "refuse" => return Some(Clicked::Answer(false)),
        _ => return None,
    }
    let typed = args.UserInput().ok()?.Lookup(h!("reply")).ok()?;
    let text = typed.cast::<IPropertyValue>().ok()?.GetString().ok()?;
    let text = text.to_string_lossy();
    (!text.trim().is_empty()).then_some(Clicked::Reply(text))
}

/// Also from the notification centre.
pub fn remove_toast(id: &str) {
    // SAFETY: a constant, null-terminated text.
    let app = unsafe { TOAST_ID.to_hstring() };
    // Fails when there is none, which is just as well.
    let _ = ToastNotificationManager::History()
        .and_then(|history| history.RemoveGroupedTagWithId(&id.into(), TOAST_GROUP, &app));
}

fn escape(text: &str) -> String {
    let mut safe = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '&' => safe.push_str("&amp;"),
            '<' => safe.push_str("&lt;"),
            '>' => safe.push_str("&gt;"),
            '"' => safe.push_str("&quot;"),
            '\'' => safe.push_str("&apos;"),
            // XML has no way to write these.
            _ if letter.is_control() => safe.push(' '),
            _ => safe.push(letter),
        }
    }
    safe
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_name_cannot_change_the_notification() {
        assert_eq!(
            escape("a</text>&\"\u{1}'"),
            "a&lt;/text&gt;&amp;&quot; &apos;"
        );
    }

    #[test]
    fn marks_programs_only() {
        let folder = std::env::temp_dir().join(format!("airtwine-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        for (name, marked) in [("a.EXE", true), ("a.docm", true), ("a.jpg", false)] {
            let path = folder.join(name);
            fs::write(&path, "x").unwrap();
            let mut rights = fs::metadata(&path).unwrap().permissions();
            rights.set_readonly(true);
            fs::set_permissions(&path, rights.clone()).unwrap();
            mark_if_runnable(&path);
            assert!(fs::metadata(&path).unwrap().permissions().readonly());
            #[allow(clippy::permissions_set_readonly_false)]
            rights.set_readonly(false);
            fs::set_permissions(&path, rights).unwrap();
            let mark = format!("{}:Zone.Identifier", path.display());
            assert_eq!(fs::read(mark).is_ok(), marked, "{name}");
        }
        fs::remove_dir_all(folder).unwrap();
    }
}
