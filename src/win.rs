//! Everything that talks to Win32 directly.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use futures::channel::mpsc::UnboundedSender;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::{
    Win32::{
        Foundation::{COLORREF, CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
        Graphics::{
            Dwm::{DWMWA_CLOAK, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute},
            Gdi::{
                BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, GetMonitorInfoW,
                CreateRoundRectRgn, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint, MonitorFromWindow, ReleaseDC,
                SetWindowRgn,
            },
        },
        Storage::FileSystem::{
            CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME,
            FILE_NOTIFY_INFORMATION, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, ReadDirectoryChangesW,
        },
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree},
            Registry::{HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW},
            SystemInformation::GetLocalTime,
            Threading::{AttachThreadInput, CreateMutexW, GetCurrentThreadId},
        },
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            Input::KeyboardAndMouse::{HOT_KEY_MODIFIERS, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey},
            Shell::{
                BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, IShellItemImageFactory, KF_FLAG_DEFAULT,
                SHCreateItemFromParsingName, SHGetKnownFolderItem, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
                DefSubclassProc, SIIGBF_ICONONLY, SetWindowSubclass, ShellExecuteW,
            },
            WindowsAndMessaging::{
                ASFW_ANY, AllowSetForegroundWindow, GWL_EXSTYLE, GetCursorPos, GetForegroundWindow, GetMessageW, GetWindowRect, GetWindowThreadProcessId,
                GWL_STYLE, GetWindowLongPtrW, MSG, PostThreadMessageW, SW_SHOWNORMAL, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
                SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, WM_APP, WM_HOTKEY, WS_CAPTION,
                WS_EX_TOOLWINDOW, WS_EX_WINDOWEDGE, WS_POPUP, HWND_NOTOPMOST, HWND_TOPMOST, LWA_ALPHA, SetLayeredWindowAttributes, WS_EX_LAYERED,
                MA_NOACTIVATE, WM_MOUSEACTIVATE, WS_EX_NOACTIVATE, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
            },
        },
    },
    core::{HSTRING, Interface, PCWSTR, w},
};

use crate::config::parse_hotkey;

/// Messages from Win32 threads (hotkeys, tray, app scan, clipboard) to the UI thread.
pub enum Msg {
    /// A global hotkey, by its index in the list given to `Hotkeys` (the first four are `BINDS`).
    Hotkey(usize),
    HotkeyStatus(usize, Result<(), String>),
    Apps(Vec<App>),
    Tray(TrayCmd),
    /// A new copy, with its PNG when it is an image.
    Clip(crate::clipboard::Entry, Option<Vec<u8>>),
    /// A snippet keyword or emoji shortcode was typed in some app.
    Expand(crate::snippets::Hit),
    /// File search results for one query generation.
    Files(u64, Vec<crate::search::Item>),
    FilesIndexed,
    /// A File Search detail picture (`p:path`) or shell icon (`i:path`) is ready.
    FilePreview(String, Option<Arc<gpui::RenderImage>>),
    /// The selection moved on before that preview started: forget it so it can be asked for again.
    FilePreviewDropped(String),
    /// A clipboard history row's thumbnail (by image id) is ready.
    ClipThumb(String, Option<Arc<gpui::RenderImage>>),
    /// Settings → Files → Rebuild: start the file index over.
    RebuildIndex,
    /// Settings → Calendar → Add Calendar…: open the launcher's Add Calendar form.
    AddCalendar,
    /// Browse Notes' Recently Deleted row: open the launcher on Recently Deleted Notes.
    RecentlyDeletedNotes,
    /// Add Calendar's one fetch finished: the form it came from (`Launcher::form_gen`), the feed
    /// to add, and its events or why it failed.
    CalendarAdded(u64, crate::config::CalendarFeed, Result<Vec<crate::calendar::Event>, String>),
    /// The window's content height changed (compact mode); resize between updates.
    Resize,
    /// Something was installed or removed: the app list should be rescanned.
    AppsChanged,
    /// A script finished: (script index, succeeded, output).
    ScriptDone(usize, bool, String),
    /// A line from the extension host.
    Ext(serde_json::Value),
    /// Extension install progress: (message, Some(ok) when finished).
    Install(String, Option<bool>),
    /// Time to check for extension commands with an `interval`.
    Tick,
    /// A second passed while a timer or stopwatch runs.
    TimerTick,
    /// A translation came back (or failed): the request number (older ones are dropped), what
    /// was asked, whether the launcher was hidden meanwhile, and Google's answer (one translation
    /// per target for the translator view).
    Translated { seq: u64, job: crate::translate::Job, hidden: bool, result: Result<Vec<crate::translate::Translation>, String> },
    /// A calendar fetch finished: each feed's address and its events, or why it failed.
    Calendar(Vec<(String, Result<Vec<crate::calendar::Event>, String>)>),
    /// A word was looked up (or the dictionary could not be fetched): the request number, the word, the answer.
    Defined { seq: u64, word: String, result: Result<Option<crate::dict::Answer>, String> },
    /// Whether the dictionary is downloaded, checked each time the launcher shows.
    DictReady(bool),
    /// The displays' HDR state, read each time the launcher shows and after Toggle HDR: the
    /// read's number (older ones are dropped) and what it found.
    Hdr(u64, Vec<crate::hdr::HdrDisplay>),
    /// A root Define row's subtitle: the request number, the word (lowercase), its first short sense.
    Sense { seq: u64, word: String, sense: Option<String> },
    /// Screenshot search: the scan's number and the index so far, or None when the scan is
    /// over; and how many pictures have had their text read, of how many (None when none are).
    Shots(u64, Option<crate::shots::ShotIndex>, Option<(usize, usize)>),
    /// A screenshot delete finished: its path, the grid cell it was in, and how it went.
    ShotDeleted(PathBuf, usize, Result<(), String>),
    /// A web image finished downloading into the cache.
    ImageReady(std::path::PathBuf),
    /// An extension list (by run) scrolled near its end: ask for the next page.
    LoadMore(u64),
    /// The store index finished loading.
    Store(Vec<crate::ext::StoreEntry>),
    /// Quit Applications: running apps with their icons.
    Running(Vec<(crate::apps::Running, Option<Arc<gpui::RenderImage>>)>),
    /// A browser just connected (see browser.rs): it knows nothing of procast's state yet.
    BrowserUp,
    /// A connected browser's answer (see browser.rs), by connection id.
    Browser(u32, crate::browser::Reply),
    /// An in-process YouTube Music catalog reply (search / browse).
    Music(crate::ytmusic::Reply),
    /// A tray menu item of a menu-bar command was clicked: (run, handler).
    TrayExt(u64, String),
    /// A menu item of the YouTube Music tray icon was clicked (see music_tray.rs): its id.
    TrayMusic(String),
    /// Something needs fixing (an outdated helper); shown as the launcher's notice until fixed.
    Notice(String),
    /// The foreground window changed: its handle, whether it is a game, and its program's file
    /// name in lower case, empty if Windows won't say (see foreground.rs).
    Foreground { hwnd: isize, game: bool, exe: String },
    /// A command's result, or why it failed: shown as a toast (toast.rs). Build it with
    /// `Msg::done`, `Msg::error`, `Msg::info` or `Msg::sticky`.
    Toast(crate::toast::Kind, crate::toast::Stay, String),
    /// Esc was pressed while a sticky toast showed (keys.rs).
    ToastClose,
    /// The Focus pill or notice was clicked (hud.rs).
    Hud(crate::hud::Click),
    /// What the browser is playing now, or None when nothing is (see media.rs).
    NowPlaying(Option<crate::media::NowPlaying>),
}

impl Msg {
    pub fn done(text: impl Into<String>) -> Self {
        Self::toast(crate::toast::Kind::Done, text)
    }

    /// Stays until Esc, a click or the launcher opening; say what to do next.
    pub fn error(text: impl Into<String>) -> Self {
        Self::toast(crate::toast::Kind::Error, text)
    }

    pub fn info(text: impl Into<String>) -> Self {
        Self::toast(crate::toast::Kind::Info, text)
    }

    /// Any kind, staying until dismissed.
    pub fn sticky(kind: crate::toast::Kind, text: impl Into<String>) -> Self {
        Self::Toast(kind, crate::toast::Stay::Sticky, text.into())
    }

    fn toast(kind: crate::toast::Kind, text: impl Into<String>) -> Self {
        Self::Toast(kind, kind.stay(), text.into())
    }
}

pub enum TrayCmd {
    Open,
    Settings,
    EditConfig,
    Quit,
}

#[derive(Clone)]
pub struct App {
    pub name: String,
    /// Parsing name inside shell:AppsFolder (an AUMID or a path/known-folder id).
    pub id: String,
    pub icon: Option<Arc<gpui::RenderImage>>,
}

// ---- hotkeys ------------------------------------------------------------------------

/// What the first four global hotkeys open; the rest run commands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bind {
    Launcher = 1,
    Clipboard = 2,
    Emoji = 3,
    Files = 4,
}

pub const BINDS: [Bind; 4] = [Bind::Launcher, Bind::Clipboard, Bind::Emoji, Bind::Files];

/// Owns RegisterHotKey on a dedicated thread with its own message loop.
/// `set` re-registers everything; failures are reported, never fatal. Empty spec = unbound.
/// RegisterHotKey ids are list index + 1.
pub struct Hotkeys {
    thread: u32,
    wanted: Arc<Mutex<Vec<String>>>,
}

impl Hotkeys {
    pub fn spawn(specs: Vec<String>, tx: UnboundedSender<Msg>) -> Self {
        let wanted = Arc::new(Mutex::new(specs));
        // No thread, so nothing registers; `set` posts to thread 0, which goes nowhere.
        if dev() {
            return Self { thread: 0, wanted };
        }
        let (tid_tx, tid_rx) = std::sync::mpsc::channel();
        let shared = wanted.clone();
        std::thread::spawn(move || unsafe {
            let _ = tid_tx.send(GetCurrentThreadId());
            let mut registered = 0;
            let mut register = || {
                let specs = shared.lock().unwrap().clone();
                for id in 1..=registered.max(specs.len()) as i32 {
                    let _ = UnregisterHotKey(None, id);
                }
                registered = specs.len();
                let mut taken: Vec<(u32, u32)> = vec![];
                for (i, spec) in specs.iter().enumerate() {
                    if spec.trim().is_empty() {
                        continue;
                    }
                    let status = parse_hotkey(spec).and_then(|key| {
                        if taken.contains(&key) {
                            return Err(format!("hotkey {spec} is set twice in procast; change one in Settings → Shortcuts"));
                        }
                        taken.push(key);
                        RegisterHotKey(None, i as i32 + 1, HOT_KEY_MODIFIERS(key.0) | MOD_NOREPEAT, key.1)
                            .map_err(|_| format!("hotkey {spec} is already used by another app; change it in Settings"))
                    });
                    let _ = tx.unbounded_send(Msg::HotkeyStatus(i, status));
                }
            };
            register();
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                match msg.message {
                    WM_HOTKEY if msg.wParam.0 >= 1 => {
                        let _ = tx.unbounded_send(Msg::Hotkey(msg.wParam.0 - 1));
                    }
                    WM_APP => register(),
                    _ => {}
                }
            }
        });
        Self { thread: tid_rx.recv().unwrap_or(0), wanted }
    }

    pub fn set(&self, specs: Vec<String>) {
        *self.wanted.lock().unwrap() = specs;
        unsafe { _ = PostThreadMessageW(self.thread, WM_APP, Default::default(), Default::default()) };
    }
}

// ---- window -------------------------------------------------------------------------

pub fn hwnd(window: &gpui::Window) -> HWND {
    match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => HWND(h.hwnd.get() as _),
        _ => HWND::default(),
    }
}

/// Keep the launcher out of the taskbar and Alt+Tab, and make it frameless: gpui creates a
/// PopUp with style 0, which Windows turns into a captioned window; gpui strips only the top
/// of that frame, leaving a 9 px border left, right and bottom where the acrylic shows through.
pub fn make_tool_window(hwnd: HWND) {
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (ex | WS_EX_TOOLWINDOW.0 as isize) & !(WS_EX_WINDOWEDGE.0 as isize));
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        SetWindowLongPtrW(hwnd, GWL_STYLE, (style & !(WS_CAPTION.0 as isize)) | WS_POPUP.0 as isize);
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

/// A window on top that never takes focus, even when clicked. WS_EX_NOACTIVATE alone is not
/// enough: gpui answers WM_MOUSEACTIVATE with MA_ACTIVATE, so that one message is answered here
/// first. Call on the window's own (UI) thread.
pub fn make_hud(hwnd: HWND) {
    unsafe extern "system" fn no_activate(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
        if msg == WM_MOUSEACTIVATE { LRESULT(MA_NOACTIVATE as isize) } else { unsafe { DefSubclassProc(hwnd, msg, w, l) } }
    }
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | (WS_EX_NOACTIVATE.0 | WS_EX_TOPMOST.0) as isize);
        _ = SetWindowSubclass(hwnd, Some(no_activate), 1, 0);
    }
}

/// A toast's window: a HUD window (`make_hud`) that clicks fall through to whatever is beneath
/// (layered + transparent; fully opaque as a layer, gpui's own alpha does the see-through).
pub fn make_overlay(hwnd: HWND) {
    make_hud(hwnd);
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | (WS_EX_TRANSPARENT.0 | WS_EX_LAYERED.0) as isize);
        _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
    }
}

/// Where an overlay (`make_overlay`) takes clicks: only inside `pill` (physical px in the
/// window, round ends), or nowhere (None). The region also clips what the window shows.
/// Call between updates: it sends the window messages synchronously.
pub fn clickable(hwnd: HWND, pill: Option<[i32; 4]>) {
    unsafe {
        // The system owns the region once set.
        let rgn = pill.map(|[l, t, r, b]| CreateRoundRectRgn(l, t, r + 1, b + 1, b - t, b - t));
        SetWindowRgn(hwnd, rgn, true);
    }
    click_through(hwnd, pill.is_none());
}

/// Whether clicks pass through an overlay (`make_overlay`) to what is beneath.
pub fn click_through(hwnd: HWND, on: bool) {
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & !(WS_EX_TRANSPARENT.0 as isize);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, if on { ex | WS_EX_TRANSPARENT.0 as isize } else { ex });
    }
}

/// Windows 11 rounded corners (no-op on Windows 10). DWM rounds to 8 px (`design::r::WINDOW`),
/// anti-aliased, and clips the acrylic with it; a `SetWindowRgn` at any other radius is jagged.
pub fn round_corners(hwnd: HWND) {
    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWCP_ROUND: i32 = 2;
    // No DWM border: the glass shell draws the rim itself.
    const DWMWA_BORDER_COLOR: u32 = 34;
    const DWMWA_COLOR_NONE: u32 = 0xFFFF_FFFE;
    unsafe {
        _ = DwmSetWindowAttribute(hwnd, windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE(DWMWA_WINDOW_CORNER_PREFERENCE as i32), &DWMWCP_ROUND as *const _ as _, 4);
        _ = DwmSetWindowAttribute(hwnd, windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE(DWMWA_BORDER_COLOR as i32), &DWMWA_COLOR_NONE as *const _ as _, 4);
    }
}

/// The caption bar in procast's theme, not Windows': `bg` behind `text` (COLORREFs, 0x00BBGGRR).
/// The colours need Windows 11; on Windows 10 only the dark/light switch applies.
pub fn title_bar(hwnd: HWND, dark: bool, bg: u32, text: u32) {
    const DWMWA_CAPTION_COLOR: i32 = 35;
    const DWMWA_TEXT_COLOR: i32 = 36;
    let set = |attr, v: u32| unsafe { _ = DwmSetWindowAttribute(hwnd, attr, &v as *const _ as _, 4) };
    set(DWMWA_USE_IMMERSIVE_DARK_MODE, dark as u32);
    set(windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE(DWMWA_CAPTION_COLOR), bg);
    set(windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE(DWMWA_TEXT_COLOR), text);
}

/// Cloaked windows keep their swap chain, so un-cloaking shows the next frame
/// (~15 ms) instead of re-creating the surface (~45 ms) like ShowWindow does.
pub fn cloak(hwnd: HWND, on: bool) {
    let v = on as i32;
    unsafe { _ = DwmSetWindowAttribute(hwnd, DWMWA_CLOAK, &v as *const _ as _, 4) };
}

pub fn foreground() -> HWND {
    unsafe { GetForegroundWindow() }
}

/// Brings `hwnd` to the front with the keyboard, even without the right to take the
/// foreground (a lone Win press comes through the keyboard hook, not a hotkey): a key of
/// procast's own earns that right; failing that, sharing input with the window in front does.
pub fn focus(hwnd: HWND) {
    let front = || unsafe {
        _ = SetForegroundWindow(hwnd);
        GetForegroundWindow() == hwnd
    };
    if front() {
        return;
    }
    // The unassigned key, marked as procast's own: the hook and the snippet expander skip it.
    crate::keys::send(&[(crate::keys::NOTHING, false), (crate::keys::NOTHING, true)]);
    if front() {
        return;
    }
    unsafe {
        let (me, them) = (GetCurrentThreadId(), GetWindowThreadProcessId(GetForegroundWindow(), None));
        if AttachThreadInput(me, them, true).as_bool() {
            _ = SetForegroundWindow(hwnd);
            _ = AttachThreadInput(me, them, false);
        }
    }
}

/// The monitor the launcher opens on: its work area (physical pixels) and DPI scale.
pub struct Screen {
    pub work: RECT,
    pub dpi: f32,
}

impl Screen {
    /// Work-area width in logical pixels.
    pub fn width(&self) -> f32 {
        (self.work.right - self.work.left) as f32 / self.dpi
    }
}

/// `cursor` (under the mouse), `active` (the focused window's) or `primary`.
pub fn screen(pref: &str) -> Screen {
    unsafe {
        let mut pt = POINT::default();
        let mon = match pref {
            "primary" => MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY),
            "active" => MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTONEAREST),
            _ => {
                let _ = GetCursorPos(&mut pt);
                MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST)
            }
        };
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut info);
        let (mut dx, mut dy) = (96, 96);
        let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        Screen { work: info.rcWork, dpi: dx as f32 / 96. }
    }
}

/// Places the window horizontally centred, a quarter down the screen's work area, at
/// `width` × `height` logical pixels.
pub fn place(hwnd: HWND, screen: &Screen, width: f32, height: f32) {
    let (w, h) = ((width * screen.dpi) as i32, (height * screen.dpi) as i32);
    let RECT { left, top, right, bottom } = screen.work;
    let (x, y) = (left + (right - left - w) / 2, top + (bottom - top) / 4);
    unsafe {
        // Crossing onto a monitor with another DPI makes Windows (via GPUI) resize the window
        // to its own suggestion; setting the size again afterwards makes ours stick.
        for _ in 0..2 {
            let mut cur = RECT::default();
            let _ = GetWindowRect(hwnd, &mut cur);
            // Moving/resizing makes GPUI rebuild its surface; skip it when nothing changed.
            if (cur.left, cur.top, cur.right - cur.left, cur.bottom - cur.top) == (x, y, w, h) {
                break;
            }
            let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

/// Places a toast window horizontally centred with its bottom edge on the work area's (just
/// above the taskbar), on top of everything, without activating it.
pub fn place_toast(hwnd: HWND, screen: &Screen, width: f32, height: f32) {
    let (w, h) = ((width * screen.dpi) as i32, (height * screen.dpi) as i32);
    let RECT { left, right, bottom, .. } = screen.work;
    unsafe { _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), left + (right - left - w) / 2, bottom - h, w, h, SWP_NOACTIVATE) };
}

/// Keeps the window above every other one (`on`) or lets it go back among them, without moving
/// or activating it.
pub fn set_topmost(hwnd: HWND, on: bool) {
    unsafe { _ = SetWindowPos(hwnd, Some(if on { HWND_TOPMOST } else { HWND_NOTOPMOST }), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
}

/// The window's place on the screen, physical px.
pub fn rect(hwnd: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe { _ = GetWindowRect(hwnd, &mut r) };
    r
}

/// Moves and sizes a HUD window (physical px), on top of everything, without activating it.
/// Call between updates (see `place`).
pub fn set_rect(hwnd: HWND, r: RECT) {
    unsafe { _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE) };
}

/// A height (physical px) for a window whose top is at `top`, cut to end at the work area's
/// `bottom`; at least 1.
fn fit_height(h: i32, top: i32, bottom: i32) -> i32 {
    h.min(bottom - top).max(1)
}

/// Changes only the window's height (logical px), keeping its top-left corner; never past the
/// bottom of the monitor's work area.
pub fn resize(hwnd: HWND, height: f32) {
    unsafe {
        let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let (mut dx, mut dy) = (96, 96);
        let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let mut cur = RECT::default();
        let _ = GetWindowRect(hwnd, &mut cur);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let mut h = (height * dx as f32 / 96.) as i32;
        if GetMonitorInfoW(mon, &mut info).as_bool() {
            h = fit_height(h, cur.top, info.rcWork.bottom);
        }
        if cur.bottom - cur.top != h {
            let _ = SetWindowPos(hwnd, None, 0, 0, cur.right - cur.left, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

// ---- apps ---------------------------------------------------------------------------

/// Lists shell:AppsFolder: Start-menu desktop apps and Store apps in one place.
pub fn scan_apps() -> Vec<App> {
    let mut apps = Vec::new();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let Ok(folder) = SHGetKnownFolderItem::<IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None) else {
            return apps;
        };
        let Ok(items) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else {
            return apps;
        };
        loop {
            let mut batch = [None];
            let mut fetched = 0;
            if items.Next(&mut batch, Some(&mut fetched)).is_err() || fetched == 0 {
                break;
            }
            let Some(item) = batch[0].take() else { break };
            let (Ok(name), Ok(id)) = (item.GetDisplayName(SIGDN_NORMALDISPLAY), item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING)) else {
                continue;
            };
            let (name_s, id_s) = (name.to_string().unwrap_or_default(), id.to_string().unwrap_or_default());
            CoTaskMemFree(Some(name.0 as _));
            CoTaskMemFree(Some(id.0 as _));
            let lower = name_s.to_lowercase();
            if !name_s.is_empty() && !lower.starts_with("uninstall") && !lower.ends_with("uninstall") {
                apps.push(App { name: name_s, id: id_s, icon: None });
            }
        }
    }
    apps.sort_by_key(|a| a.name.to_lowercase());
    apps.dedup_by(|a, b| a.name == b.name && a.id == b.id);
    apps
}

/// Fills in missing icons. Extraction is ~70 ms per app, so it's split over a few COM
/// threads and done after the names are already searchable.
pub fn load_icons(apps: &mut [App]) {
    let mut missing: Vec<&mut App> = apps.iter_mut().filter(|a| a.icon.is_none()).collect();
    let chunk = missing.len().div_ceil(4).max(1);
    std::thread::scope(|s| {
        for part in missing.chunks_mut(chunk) {
            s.spawn(move || unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                for app in part.iter_mut() {
                    let path = HSTRING::from(if Path::new(&app.id).is_absolute() { app.id.clone() } else { format!("shell:AppsFolder\\{}", app.id) });
                    if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&path, None) {
                        app.icon = icon(&item, ICON_PX);
                    }
                }
            });
        }
    });
}

/// A file's shell icon (programs, documents).
pub fn file_icon(path: &str) -> Option<Arc<gpui::RenderImage>> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
        icon(&item, ICON_PX)
    }
}

/// Source pixels for list icons: 24 logical px look sharp up to 200% scaling.
const ICON_PX: i32 = 48;

/// The shell's icon for an item, as straight-alpha BGRA (what GPUI's RenderImage wants).
fn icon(item: &IShellItem, px: i32) -> Option<Arc<gpui::RenderImage>> {
    unsafe {
        let factory: IShellItemImageFactory = item.cast().ok()?;
        let bmp = factory.GetImage(SIZE { cx: px, cy: px }, SIIGBF_ICONONLY).ok()?;
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: px,
                biHeight: -px, // top-down rows
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut buf = vec![0u8; (px * px * 4) as usize];
        let dc = GetDC(None);
        let rows = GetDIBits(dc, bmp, 0, px as u32, Some(buf.as_mut_ptr() as _), &mut info, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        let _ = DeleteObject(bmp.into());
        if rows == 0 {
            return None;
        }
        // Shell bitmaps are premultiplied.
        for p in buf.chunks_exact_mut(4) {
            let a = p[3] as u32;
            if a != 0 && a != 255 {
                for c in &mut p[..3] {
                    *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
        let frame = image::Frame::new(image::RgbaImage::from_raw(px as u32, px as u32, buf)?);
        Some(Arc::new(gpui::RenderImage::new(vec![frame])))
    }
}

/// The app list with icons, cached so apps are searchable the moment procast starts.
/// Layout: per app, name and id as u32-length strings, then a flag and 48×48 RGBA.
pub fn save_apps(path: &Path, apps: &[App]) -> std::io::Result<()> {
    let mut out = Vec::with_capacity(apps.len() * (ICON_PX * ICON_PX * 4 + 64) as usize);
    for a in apps {
        for s in [&a.name, &a.id] {
            out.extend((s.len() as u32).to_le_bytes());
            out.extend(s.as_bytes());
        }
        match a.icon.as_ref().and_then(|i| i.as_bytes(0)).filter(|b| b.len() == (ICON_PX * ICON_PX * 4) as usize) {
            Some(px) => {
                out.push(1);
                out.extend(px);
            }
            None => out.push(0),
        }
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, out)?;
    std::fs::rename(tmp, path)
}

/// The cached app list; empty when there's no cache or it doesn't parse.
pub fn load_apps(path: &Path) -> Vec<App> {
    let Ok(data) = std::fs::read(path) else { return vec![] };
    let mut at = 0;
    let take = |at: &mut usize, n: usize| -> Option<&[u8]> {
        let b = data.get(*at..*at + n)?;
        *at += n;
        Some(b)
    };
    let text = |at: &mut usize| -> Option<String> {
        let len = u32::from_le_bytes(take(at, 4)?.try_into().ok()?) as usize;
        String::from_utf8(take(at, len)?.to_vec()).ok()
    };
    let mut apps = vec![];
    while at < data.len() {
        let (Some(name), Some(id)) = (text(&mut at), text(&mut at)) else { return vec![] };
        let icon = match take(&mut at, 1) {
            Some([1]) => {
                let Some(px) = take(&mut at, (ICON_PX * ICON_PX * 4) as usize) else { return vec![] };
                let frame = image::Frame::new(image::RgbaImage::from_raw(ICON_PX as u32, ICON_PX as u32, px.to_vec()).unwrap());
                Some(Arc::new(gpui::RenderImage::new(vec![frame])))
            }
            Some([0]) => None,
            _ => return vec![],
        };
        apps.push(App { name, id, icon });
    }
    apps
}

/// Where installs and uninstalls show up: Start Menu shortcuts and Store packages.
pub fn app_dirs() -> Vec<(PathBuf, bool)> {
    let env = |k: &str| std::env::var(k).map(PathBuf::from).ok();
    let menu = |base: PathBuf| base.join("Microsoft").join("Windows").join("Start Menu").join("Programs");
    [env("APPDATA").map(menu).map(|p| (p, true)), env("ProgramData").map(menu).map(|p| (p, true)), env("LOCALAPPDATA").map(|p| (p.join("Packages"), false))]
        .into_iter()
        .flatten()
        .collect()
}

/// Blocks, calling `on_change` with each batch of paths (relative to `dir`) whose file or
/// folder was created, deleted or renamed.
/// An empty batch means changes were lost (buffer overflow): rescan everything.
/// Returns when the folder can't be watched or `on_change` returns false.
// ponytail: synchronous, so a watcher only notices it should stop at the next change.
pub fn watch_dir(dir: &Path, recursive: bool, mut on_change: impl FnMut(Vec<PathBuf>) -> bool) {
    unsafe {
        let Ok(handle) = CreateFileW(
            &HSTRING::from(dir),
            FILE_LIST_DIRECTORY.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        ) else {
            return;
        };
        // u32 elements keep FILE_NOTIFY_INFORMATION records aligned.
        let mut buf = vec![0u32; 16 * 1024];
        loop {
            let mut got = 0u32;
            let ok = ReadDirectoryChangesW(
                handle,
                buf.as_mut_ptr() as _,
                (buf.len() * 4) as u32,
                recursive,
                FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME,
                Some(&mut got),
                None,
                None,
            );
            if ok.is_err() {
                break;
            }
            let mut changes = vec![];
            let mut at = 0usize;
            let mut more = got > 0;
            while more {
                let rec = &*((buf.as_ptr() as *const u8).add(at) as *const FILE_NOTIFY_INFORMATION);
                let name = std::slice::from_raw_parts(rec.FileName.as_ptr(), rec.FileNameLength as usize / 2);
                // 1 added, 2 removed, 4 renamed from, 5 renamed to (3, modified, can't occur with these filters).
                if rec.Action.0 != 3 {
                    changes.push(PathBuf::from(String::from_utf16_lossy(name)));
                }
                more = rec.NextEntryOffset != 0;
                at += rec.NextEntryOffset as usize;
            }
            if got > 0 && changes.is_empty() {
                continue;
            }
            if !on_change(changes) {
                break;
            }
        }
        let _ = CloseHandle(handle);
    }
}

/// "YYYY-MM-DD", "HH:MM" in local time, for snippet placeholders.
pub fn local_date_time() -> (String, String) {
    let t = unsafe { GetLocalTime() };
    (format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay), format!("{:02}:{:02}", t.wHour, t.wMinute))
}

/// Local time as (days since 1970-01-01, hour, "HH:MM"): what the Screen Time sampler files a sample under.
pub fn local_now() -> (i64, u8, String) {
    let t = unsafe { GetLocalTime() };
    (crate::calendar::days_from_civil(t.wYear.into(), t.wMonth.into(), t.wDay.into()), t.wHour as u8, format!("{:02}:{:02}", t.wHour, t.wMinute))
}

/// Unix seconds as "YYYY-MM-DD HH:MM" in local time.
pub fn local_time_of(unix: u64) -> String {
    use windows::Win32::{Foundation::FILETIME, System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime}};
    // FILETIME counts 100 ns steps since 1601.
    let ft = (unix + 11_644_473_600) * 10_000_000;
    let ft = FILETIME { dwLowDateTime: ft as u32, dwHighDateTime: (ft >> 32) as u32 };
    let (mut utc, mut local) = Default::default();
    unsafe {
        if FileTimeToSystemTime(&ft, &mut utc).is_err() || SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_err() {
            return String::new();
        }
    }
    let t: windows::Win32::Foundation::SYSTEMTIME = local;
    format!("{:04}-{:02}-{:02} {:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute)
}

/// Windows Run: a `>` command line, run as `[search] shell` and `terminal` say.
pub fn run(cmdline: &str, s: &crate::config::Search) {
    let (file, args) = run_target(cmdline, &s.shell, s.terminal);
    shell("open", file.into(), args.into());
}

/// The program and arguments for a command line. `run` is Windows Run: the first word (or
/// a "quoted path") is the program. A shell stays open on what the line printed.
fn run_target(line: &str, shell: &str, terminal: bool) -> (String, String) {
    let (file, args) = match shell {
        "cmd" => ("cmd.exe".to_string(), format!("/k {line}")),
        // Encoded, so quotes in the line reach PowerShell as typed.
        "powershell" | "pwsh" => (format!("{shell}.exe"), format!("-NoExit -EncodedCommand {}", base64_utf16(line))),
        _ => {
            let (file, args) = match line.strip_prefix('"').and_then(|l| l.split_once('"')) {
                Some((file, rest)) => (file, rest.trim_start()),
                None => line.split_once(' ').unwrap_or((line, "")),
            };
            return (file.to_string(), args.to_string());
        }
    };
    // Windows Terminal reads `;` as "new tab": escaped, it reaches the shell.
    if terminal { ("wt.exe".into(), format!("{file} {}", args.replace(';', "\\;"))) } else { (file, args) }
}

/// UTF-16LE then base64: what `-EncodedCommand` takes.
fn base64_utf16(s: &str) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = s.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= c.len() { ABC[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

#[cfg(test)]
#[test]
fn run_lines_reach_their_shell() {
    let t = |l, s, wt| run_target(l, s, wt);
    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(t("notepad a.txt", "run", false), pair("notepad", "a.txt"));
    assert_eq!(t(r#""C:\Program Files\x.exe" -v"#, "run", false), pair(r"C:\Program Files\x.exe", "-v"));
    assert_eq!(t("dir", "run", true), pair("dir", ""), "Windows Run has no terminal");
    assert_eq!(t("dir & ver", "cmd", false), pair("cmd.exe", "/k dir & ver"));
    assert_eq!(t("a; b", "cmd", true), pair("wt.exe", r"cmd.exe /k a\; b"));
    assert_eq!(t("ls", "pwsh", false), pair("pwsh.exe", "-NoExit -EncodedCommand bABzAA=="));
    assert_eq!(base64_utf16("Get-Date"), "RwBlAHQALQBEAGEAdABlAA==");
}

#[cfg(test)]
#[test]
#[ignore = "reads this machine's Start menu; run with --ignored"]
fn scan_lists_installed_apps() {
    let t = std::time::Instant::now();
    let mut apps = scan_apps();
    let names = t.elapsed();
    load_icons(&mut apps);
    let with_icon = apps.iter().filter(|a| a.icon.is_some()).count();
    println!("{} apps: names in {names:?}, {with_icon} icons by {:?}; e.g. {:?}", apps.len(), t.elapsed(), apps.iter().take(8).map(|a| &a.name).collect::<Vec<_>>());
    assert!(apps.len() > 10);
    assert!(with_icon * 10 >= apps.len() * 9, "at least 90% of apps should have icons");
}

pub fn launch_app(id: &str) {
    open(&app_open_target(id));
}

/// What ShellExecute opens for a launcher app id: apps from extra folders are plain paths.
fn app_open_target(id: &str) -> String {
    if Path::new(id).is_absolute() { id.to_string() } else { format!("shell:AppsFolder\\{id}") }
}

/// `launch_app`, but waits for ShellExecute and reports its failure. For worker threads only
/// (see `shell`).
pub fn launch_app_wait(id: &str) -> Result<(), String> {
    open_wait(&app_open_target(id))
}

/// Lets whatever procast asks next (a browser) bring its window to the front.
pub fn allow_foreground() {
    unsafe { _ = AllowSetForegroundWindow(ASFW_ANY) };
}

/// `open`, but waits for ShellExecute and reports its failure (a bare name it can't find, say).
/// For worker threads only (see `shell`).
pub fn open_wait(target: &str) -> Result<(), String> {
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let r = ShellExecuteW(None, w!("open"), &HSTRING::from(target), &HSTRING::new(), PCWSTR::null(), SW_SHOWNORMAL);
        if r.0 as isize > 32 { Ok(()) } else { Err(format!("couldn't start {target}")) }
    }
}

/// The program a Start menu entry's shortcut points at (None for Store apps).
pub fn app_target(id: &str) -> Option<String> {
    use windows::Win32::{Storage::EnhancedStorage::PKEY_Link_TargetParsingPath, UI::Shell::IShellItem2};
    if Path::new(id).is_absolute() {
        return Some(id.to_string());
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let item: IShellItem2 = SHCreateItemFromParsingName(&HSTRING::from(format!("shell:AppsFolder\\{id}")), None).ok()?;
        let s = item.GetString(&PKEY_Link_TargetParsingPath).ok()?;
        let out = s.to_string().ok();
        CoTaskMemFree(Some(s.0 as _));
        out.filter(|p| p.to_lowercase().ends_with(".exe"))
    }
}

/// Elevated launch (UAC prompt). Works for desktop apps; Store apps can't be elevated.
pub fn run_as_admin(id: &str) {
    shell("runas", format!("shell:AppsFolder\\{id}").into(), HSTRING::new());
}

/// Runs procast itself elevated with one argument (Windows shows the admin prompt).
pub fn run_self_as_admin(arg: &str) {
    let Ok(exe) = std::env::current_exe() else { return };
    shell("runas", exe.as_os_str().into(), arg.into());
}

/// Opens Explorer with the item selected.
pub fn reveal(path: &str) {
    shell("open", "explorer.exe".into(), format!("/select,\"{path}\"").into());
}

/// The Windows "Open with" picker for a file. OpenAs_RunDLL takes the rest of the command
/// line as the path, so it goes unquoted.
pub fn open_with(path: &str) {
    shell("open", "rundll32.exe".into(), format!("shell32.dll,OpenAs_RunDLL {path}").into());
}

/// ShellExecute for paths, URLs and shell: targets.
pub fn open(target: &str) {
    shell("open", target.into(), HSTRING::new());
}

/// ShellExecute on its own thread, letting the started app take focus. It pumps Windows
/// messages while it works; on the UI thread, a gpui timer run from that pump panics on the
/// App borrow held by the calling action, which aborts procast.
fn shell(verb: &'static str, file: HSTRING, args: HSTRING) {
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        ShellExecuteW(None, &HSTRING::from(verb), &file, &args, PCWSTR::null(), SW_SHOWNORMAL);
    });
}

// ---- process ------------------------------------------------------------------------

/// A dev instance (`PROCAST_DEV` set) runs beside the user's procast: its own instance mutex, and
/// no global hotkeys, keyboard hook, browser host or start-at-login entry. The caller points it at
/// scratch config by setting `APPDATA`, which `config::dir` reads.
pub fn dev() -> bool {
    std::env::var_os("PROCAST_DEV").is_some()
}

/// False when another procast (for a dev instance: another dev instance) is already running.
pub fn single_instance() -> bool {
    let name = if dev() { w!("Local\\procast-dev-instance") } else { w!("Local\\procast-single-instance") };
    unsafe {
        let _ = CreateMutexW(None, true, name);
        GetLastError() != ERROR_ALREADY_EXISTS
    }
}

pub fn set_start_at_login(on: bool) {
    if dev() {
        return;
    }
    let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    unsafe {
        if on {
            let Ok(exe) = std::env::current_exe() else { return };
            let value: Vec<u16> = format!("\"{}\"", exe.display()).encode_utf16().chain([0]).collect();
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, key, w!("procast"), REG_SZ.0, Some(value.as_ptr() as _), (value.len() * 2) as u32);
        } else {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, key, w!("procast"));
        }
        // The entry the app made under its old name.
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, key, &HSTRING::from(crate::config::OLD_NAME));
    }
}

#[cfg(test)]
mod tests {
    use super::fit_height;

    #[test]
    fn a_tall_window_stops_at_the_work_areas_bottom() {
        // 640 logical px at 150% from a quarter down a 1080p work area (taskbar 72 px).
        assert_eq!(fit_height(960, 252, 1008), 756);
        assert_eq!(fit_height(600, 252, 1008), 600, "one that fits keeps its height");
        assert_eq!(fit_height(600, 1010, 1008), 1, "a top past the bottom still leaves a window");
    }
}
