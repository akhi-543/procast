//! A low-level keyboard hook for what RegisterHotKey can't do: the Hyper key (one key
//! held = Ctrl+Alt+Shift+Win), double-tapping a modifier or a lone Windows key to open procast, and snippet
//! keywords typed in any app (snippets.rs), and Esc closing a sticky toast (toast.rs).
//! The hook runs only while one of them is on; its callback must stay quick,
//! since every keystroke on the machine passes through it.

use std::{
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use futures::channel::mpsc::UnboundedSender;
use windows::Win32::{
    Foundation::{LPARAM, LRESULT, WPARAM},
    System::Threading::GetCurrentThreadId,
    UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, GetKeyState, GetKeyboardLayout, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
            SendInput, ToUnicodeEx, VIRTUAL_KEY,
        },
        WindowsAndMessaging::{
            CallNextHookEx, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, HHOOK, KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG, PM_NOREMOVE, PeekMessageW,
            PostThreadMessageW, SetTimer, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_APP, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MBUTTONDOWN,
            WM_MOUSEHWHEEL, WM_MOUSEWHEEL, WM_QUIT, WM_RBUTTONDOWN, WM_SYSKEYDOWN, WM_TIMER, WM_XBUTTONDOWN,
        },
    },
};

use crate::{snippets::Expander, win::Msg};

const CTRL: u16 = 0xA2;
const RCTRL: u16 = 0xA3;
const SHIFT: u16 = 0xA0;
const RSHIFT: u16 = 0xA1;
const ALT: u16 = 0xA4;
const RALT: u16 = 0xA5;
const LWIN: u16 = 0x5B;
const RWIN: u16 = 0x5C;
const ESC: u16 = 0x1B;
/// `dwExtraInfo` on every key procast sends, so the hook can tell them from typing.
pub const OURS: usize = 0x7072_6f63;
/// Unassigned virtual key: pressed between Win down and up so Windows doesn't open Start.
pub(crate) const NOTHING: u16 = 0xE8;
/// A tap is a press shorter than this; two taps closer than `GAP` open procast.
const TAP: Duration = Duration::from_millis(250);
const GAP: Duration = Duration::from_millis(400);
/// A Win held alone repeats faster than this; a Win press older than this with no repeat lost
/// its release (Win+L: the release goes to the lock screen, which hooks never see).
const STALE: Duration = Duration::from_millis(1500);

fn hyper_vk(name: &str) -> Option<u16> {
    Some(match name {
        "capslock" => 0x14,
        "rightalt" => RALT,
        "rightctrl" => RCTRL,
        "scrolllock" => 0x91,
        _ => return None,
    })
}

fn tap_vks(name: &str) -> &'static [u16] {
    match name {
        "ctrl" => &[CTRL, RCTRL],
        "shift" => &[SHIFT, RSHIFT],
        "alt" => &[ALT, RALT],
        _ => &[],
    }
}

/// The hook's state machine, separate from Win32 so it can be tested.
#[derive(Default)]
struct State {
    hyper: Option<u16>,
    tap: &'static [u16],
    /// Hyper key is held (its modifiers are down).
    holding: bool,
    /// Another key was pressed while Hyper was held.
    used: bool,
    /// The tap modifier went down at, with no other key since.
    tap_down: Option<Instant>,
    last_tap: Option<Instant>,
    /// A sticky toast is showing: the next bare Esc closes it.
    sticky: bool,
    /// Ctrl, Alt, Shift or Win is held (the hook reads it just before an Esc).
    mods: bool,
    /// A lone Windows key opens procast instead of Start.
    win_key: bool,
    /// The Windows key is held, and (`win_used`) another key, a click or the wheel went down since.
    win_down: bool,
    win_used: bool,
    /// The last Win press or auto-repeat.
    win_at: Option<Instant>,
    /// A lone Win release was swallowed (`Out::WinOpen`): procast opens when its own comes back.
    win_open: bool,
}

/// What the hook should do with one key event.
#[derive(Debug, PartialEq)]
enum Out {
    Pass,
    /// Swallow it and press (true) or release the Hyper modifiers; `nothing` taps the
    /// spare key first so a lone Win release doesn't open Start.
    Hyper { down: bool, nothing: bool },
    Swallow,
    /// Pass it on and open procast: the double tap just completed, or procast's own Win
    /// release (sent for `WinOpen`) came back.
    Open,
    /// Swallow it and close the sticky toast.
    CloseToast,
    /// Swallow this lone Windows key release (Start stays shut) and release Win as procast;
    /// procast opens when that release comes back, so Windows has seen Win go up.
    WinOpen(u16),
}

impl State {
    fn key(&mut self, vk: u16, down: bool, now: Instant) -> Out {
        if down {
            // An open whose release never came back (SendInput blocked) waits no longer.
            self.win_open = false;
        }
        if vk == ESC && down && self.sticky && !self.mods && !self.holding {
            self.sticky = false;
            return Out::CloseToast;
        }
        if Some(vk) == self.hyper {
            return match (down, self.holding) {
                (true, true) => Out::Swallow, // auto-repeat
                (true, false) => {
                    self.holding = true;
                    self.used = false;
                    Out::Hyper { down: true, nothing: false }
                }
                (false, _) => {
                    self.holding = false;
                    Out::Hyper { down: false, nothing: !self.used }
                }
            };
        }
        if self.win_key && (vk == LWIN || vk == RWIN) {
            if down {
                if !self.win_down || self.win_at.is_some_and(|t| now - t > STALE) {
                    self.win_down = true;
                    self.win_used = false;
                }
                self.win_at = Some(now);
            } else if std::mem::take(&mut self.win_down) && !self.win_used {
                self.win_open = true;
                return Out::WinOpen(vk);
            }
            return Out::Pass;
        }
        if down {
            // Any other key, modifiers too: Win+Shift is not a lone Win.
            self.win_used = true;
        }
        if self.tap.contains(&vk) {
            if down {
                self.tap_down.get_or_insert(now);
            } else if let Some(at) = self.tap_down.take() {
                if now - at < TAP {
                    if self.last_tap.is_some_and(|t| now - t < GAP) {
                        self.last_tap = None;
                        return Out::Open;
                    }
                    self.last_tap = Some(now);
                } else {
                    self.last_tap = None;
                }
            }
            return Out::Pass;
        }
        if down {
            self.used = true;
            self.tap_down = None;
            self.last_tap = None;
        }
        Out::Pass
    }

    /// One of procast's own keys came back: the Win release sent for `WinOpen` opens procast.
    fn ours(&mut self, vk: u16, down: bool) -> Out {
        if !down && (vk == LWIN || vk == RWIN) && std::mem::take(&mut self.win_open) { Out::Open } else { Out::Pass }
    }

    /// A key another program sent (AutoHotkey, PowerToys, the touch keyboard): Win plus it is a
    /// shortcut, but it never acts as Hyper, a double tap or the Esc that closes a toast.
    fn injected(&mut self, vk: u16, down: bool) {
        if down && vk != LWIN && vk != RWIN {
            self.win_used = true;
        }
    }

    /// A mouse button went down or the wheel turned: Win+click is a shortcut, not a lone Win.
    fn mouse(&mut self) {
        if self.win_down {
            self.win_used = true;
        }
    }
}

struct Shared {
    state: State,
    expander: Option<Expander>,
    /// The window typing last went to; a new one starts the typed text over.
    window: isize,
    tx: Option<UnboundedSender<Msg>>,
}

static SHARED: Mutex<Shared> =
    Mutex::new(Shared { state: State { hyper: None, tap: &[], holding: false, used: false, tap_down: None, last_tap: None, sticky: false, mods: false, win_key: false, win_down: false, win_used: false, win_at: None, win_open: false }, expander: None, window: 0, tx: None });
static THREAD: Mutex<u32> = Mutex::new(0);

/// Applies the settings: starts the hook when any feature is on, stops it otherwise.
pub fn configure(kb: &crate::config::Keyboard, expander: Option<Expander>, tx: UnboundedSender<Msg>) {
    // A dev instance installs no global keyboard hook (see `win::dev`).
    if crate::win::dev() {
        return;
    }
    let (wanted, rehook) = {
        let mut s = SHARED.lock().unwrap();
        // The mouse hook comes and goes with `win_key`.
        let rehook = s.state.win_key != kb.win_key;
        s.state = State { hyper: hyper_vk(&kb.hyper), tap: tap_vks(&kb.double_tap), win_key: kb.win_key, sticky: s.state.sticky, ..Default::default() };
        s.expander = expander.filter(|x| !x.is_idle());
        s.tx = Some(tx);
        (wanted(&s), rehook)
    };
    run(wanted, rehook);
}

/// A sticky toast showed (true) or closed: while one shows, the hook runs to catch Esc, since
/// the toast never has focus to get it.
pub fn sticky(on: bool) {
    if crate::win::dev() {
        return;
    }
    let wanted = {
        let mut s = SHARED.lock().unwrap();
        s.state.sticky = on;
        wanted(&s)
    };
    run(wanted, false);
}

fn wanted(s: &Shared) -> bool {
    s.state.hyper.is_some() || !s.state.tap.is_empty() || s.state.win_key || s.expander.is_some() || s.state.sticky
}

/// Starts or stops the hook's thread; `rehook` has a running one hook again.
fn run(wanted: bool, rehook: bool) {
    let mut thread = THREAD.lock().unwrap();
    if wanted && *thread == 0 {
        let (tid_tx, tid_rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || unsafe {
            // The queue and the hook come first, so a WM_QUIT posted right after this start
            // always lands (no hook left behind with THREAD at 0). On failure, the id is 0.
            let mut msg = MSG::default();
            _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
            let mut hooks = hook_up();
            if hooks.is_empty() {
                return;
            }
            let _ = tid_tx.send(GetCurrentThreadId());
            // Windows quietly removes a hook whose callback once took too long.
            // ponytail: periodic re-install, a dead hook can last up to 5 minutes.
            SetTimer(None, 0, 5 * 60 * 1000, None);
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                if matches!(msg.message, WM_TIMER | WM_APP) {
                    unhook(&mut hooks);
                    hooks = hook_up();
                }
            }
            unhook(&mut hooks);
        });
        *thread = tid_rx.recv().unwrap_or(0);
    } else if !wanted && *thread != 0 {
        unsafe { _ = PostThreadMessageW(*thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
        *thread = 0;
    } else if rehook && *thread != 0 {
        unsafe { _ = PostThreadMessageW(*thread, WM_APP, WPARAM(0), LPARAM(0)) };
    }
}

/// Installs the keyboard hook, and while `win_key` is on the mouse one; none if the keyboard
/// hook fails.
fn hook_up() -> Vec<HHOOK> {
    let Ok(keys) = (unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), None, 0) }) else { return vec![] };
    let mut hooks = vec![keys];
    if SHARED.lock().unwrap_or_else(PoisonError::into_inner).state.win_key {
        hooks.extend(unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), None, 0) });
    }
    hooks
}

fn unhook(hooks: &mut Vec<HHOOK>) {
    for h in hooks.drain(..) {
        unsafe { _ = UnhookWindowsHookEx(h) };
    }
}

/// Only clicks and the wheel take the lock; moves pass straight on.
unsafe extern "system" fn mouse(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && matches!(wparam.0 as u32, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN | WM_MOUSEWHEEL | WM_MOUSEHWHEEL) {
        SHARED.lock().unwrap_or_else(PoisonError::into_inner).state.mouse();
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let k = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        // Our own SendInput comes back through here; only the Win release sent for `WinOpen`
        // matters. Keys other programs send (the touch keyboard, remote tools) still type snippet
        // keywords and make Win+key a shortcut, but never act as Hyper.
        let injected = k.flags.0 & LLKHF_INJECTED.0 != 0;
        let ours = injected && k.dwExtraInfo == OURS;
        let (vk, down) = (k.vkCode as u16, matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN));
        let (out, tx, hit) = {
            let mut s = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
            if vk == ESC && !ours {
                let held = |vk: u16| unsafe { GetAsyncKeyState(vk as i32) } < 0;
                s.state.mods = [0x10, 0x11, 0x12, LWIN, 0x5C].into_iter().any(held);
            }
            let out = if ours {
                s.state.ours(vk, down)
            } else if injected {
                s.state.injected(vk, down);
                Out::Pass
            } else {
                s.state.key(vk, down, Instant::now())
            };
            let hit = if down && !ours && out == Out::Pass { typed(&mut s, k) } else { None };
            (out, s.tx.clone(), hit)
        };
        if let (Some(hit), Some(tx)) = (hit, &tx) {
            let _ = tx.unbounded_send(Msg::Expand(hit));
        }
        match out {
            Out::Pass => {}
            Out::Open => {
                if let Some(tx) = tx {
                    let _ = tx.unbounded_send(Msg::Hotkey(0));
                }
            }
            Out::Swallow => return LRESULT(1),
            Out::CloseToast => {
                if let Some(tx) = tx {
                    let _ = tx.unbounded_send(Msg::ToastClose);
                }
                return LRESULT(1);
            }
            Out::Hyper { down, nothing } => {
                send_hyper(down, nothing);
                return LRESULT(1);
            }
            Out::WinOpen(vk) => {
                // Tap the spare key, then release Win ourselves: Start only opens on a bare Win.
                // procast opens when that release comes back (`State::ours`).
                send(&[(NOTHING, false), (NOTHING, true), (vk, true)]);
                return LRESULT(1);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Feeds one key press to the snippet expander as the character it types in the focused app.
fn typed(s: &mut Shared, k: &KBDLLHOOKSTRUCT) -> Option<crate::snippets::Hit> {
    let x = s.expander.as_mut()?;
    let fg = unsafe { GetForegroundWindow() };
    if fg.0 as isize != s.window {
        s.window = fg.0 as isize;
        x.reset();
    }
    let held = |vk: u16| unsafe { GetAsyncKeyState(vk as i32) } < 0;
    let (ctrl, alt, win) = (held(0x11), held(0x12), held(LWIN) || held(0x5C));
    match k.vkCode as u16 {
        // Modifiers and lock keys type nothing.
        0x10..=0x12 | 0x14 | 0x5B | 0x5C | 0x90 | 0x91 | SHIFT..=RALT => return None,
        0x08 if !ctrl && !alt => {
            x.backspace();
            return None;
        }
        _ if win || ctrl != alt => {
            // A shortcut (Ctrl+V, Alt+Tab, …), not typing. Ctrl+Alt is AltGr, which types.
            x.reset();
            return None;
        }
        _ => {}
    }
    let mut state = [0u8; 256];
    for vk in [0x10u16, 0x11, 0x12, SHIFT, RSHIFT, CTRL, RCTRL, ALT, RALT] {
        if held(vk) {
            state[vk as usize] = 0x80;
        }
    }
    state[0x14] = (unsafe { GetKeyState(0x14) } & 1) as u8;
    let mut buf = [0u16; 8];
    let hkl = unsafe { GetKeyboardLayout(GetWindowThreadProcessId(fg, None)) };
    // Flag 4: leave the keyboard state (and so dead keys) as the app will need it.
    let n = unsafe { ToUnicodeEx(k.vkCode, k.scanCode, &state, &mut buf, 4, Some(hkl)) };
    let c = (n == 1).then(|| char::from_u32(buf[0] as u32)).flatten().filter(|c| !c.is_control());
    match c {
        Some(c) => x.typed(c),
        // Enter, Tab, arrows, Escape: the caret may be anywhere now.
        None => {
            x.reset();
            None
        }
    }
}

fn send_hyper(down: bool, nothing: bool) {
    let mods = [CTRL, SHIFT, ALT, LWIN];
    let mut keys: Vec<(u16, bool)> = vec![];
    if down {
        keys.extend(mods.iter().map(|&m| (m, false)));
    } else {
        if nothing {
            keys.extend([(NOTHING, false), (NOTHING, true)]);
        }
        keys.extend(mods.iter().rev().map(|&m| (m, true)));
    }
    send(&keys);
}

/// Sends (virtual key, released) events, marked as procast's own.
pub(crate) fn send(keys: &[(u16, bool)]) {
    let key = |&(vk, up): &(u16, bool)| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, dwExtraInfo: OURS, ..Default::default() } },
    };
    let inputs: Vec<INPUT> = keys.iter().map(key).collect();
    unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hyper_and_double_tap() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut s = State { hyper: hyper_vk("capslock"), tap: tap_vks("ctrl"), ..Default::default() };

        // Hyper: press, auto-repeat, another key, release.
        assert_eq!(s.key(0x14, true, ms(0)), Out::Hyper { down: true, nothing: false });
        assert_eq!(s.key(0x14, true, ms(30)), Out::Swallow);
        assert_eq!(s.key(b'K' as u16, true, ms(40)), Out::Pass);
        assert_eq!(s.key(0x14, false, ms(80)), Out::Hyper { down: false, nothing: false });
        // Alone: the spare key stops Start from opening.
        s.key(0x14, true, ms(100));
        assert_eq!(s.key(0x14, false, ms(150)), Out::Hyper { down: false, nothing: true });

        // Double tap: two quick Ctrl taps open; a key in between or a slow press doesn't.
        s.key(CTRL, true, ms(1000));
        assert_eq!(s.key(CTRL, false, ms(1050)), Out::Pass);
        s.key(RCTRL, true, ms(1200));
        assert_eq!(s.key(RCTRL, false, ms(1250)), Out::Open);
        s.key(CTRL, true, ms(2000));
        s.key(CTRL, false, ms(2050));
        s.key(CTRL, true, ms(2100));
        s.key(b'C' as u16, true, ms(2120)); // Ctrl+C
        assert_eq!(s.key(CTRL, false, ms(2150)), Out::Pass);
        s.key(CTRL, true, ms(3000));
        s.key(CTRL, false, ms(3600)); // held, not tapped
        s.key(CTRL, true, ms(3700));
        assert_eq!(s.key(CTRL, false, ms(3750)), Out::Pass);
    }

    #[test]
    fn a_lone_windows_key_opens() {
        let now = Instant::now();
        let mut s = State { win_key: true, ..Default::default() };
        assert_eq!(s.key(LWIN, true, now), Out::Pass, "Win down goes through, so Win+E works");
        assert_eq!(s.key(LWIN, true, now), Out::Pass, "auto-repeat");
        assert_eq!(s.key(LWIN, false, now), Out::WinOpen(LWIN));
        s.key(RWIN, true, now);
        s.key(b'E' as u16, true, now);
        assert_eq!(s.key(RWIN, false, now), Out::Pass, "Win+E is a shortcut, not a lone press");
        assert_eq!(s.key(LWIN, false, now), Out::Pass, "a stray release opens nothing");
        s.key(LWIN, true, now);
        s.key(SHIFT, true, now);
        s.key(SHIFT, false, now);
        assert_eq!(s.key(LWIN, false, now), Out::Pass, "Win+Shift is not a lone Win");
        let mut off = State::default();
        off.key(LWIN, true, now);
        assert_eq!(off.key(LWIN, false, now), Out::Pass, "off: Start as usual");
    }

    #[test]
    fn a_lone_windows_key_opens_once_procasts_release_is_back() {
        let now = Instant::now();
        let mut s = State { win_key: true, ..Default::default() };
        s.key(LWIN, true, now);
        assert_eq!(s.key(LWIN, false, now), Out::WinOpen(LWIN));
        assert!(s.win_open, "the open waits");
        assert_eq!(s.ours(NOTHING, false), Out::Pass, "the spare key opens nothing");
        assert_eq!(s.ours(NOTHING, true), Out::Pass);
        assert_eq!(s.ours(LWIN, false), Out::Open, "procast's own Win release opens");
        assert_eq!(s.ours(LWIN, false), Out::Pass, "only once (Hyper releases Win too)");
        // A release that never came back is forgotten at the next key press.
        s.key(RWIN, true, now);
        s.key(RWIN, false, now);
        s.key(b'A' as u16, true, now);
        assert_eq!(s.ours(RWIN, false), Out::Pass);
    }

    #[test]
    fn a_win_release_lost_to_the_lock_screen_goes_stale() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut s = State { win_key: true, ..Default::default() };
        s.key(LWIN, true, ms(0));
        s.key(b'L' as u16, true, ms(50)); // Win+L locks; the Win release never comes
        s.key(LWIN, true, ms(2050));
        assert_eq!(s.key(LWIN, false, ms(2100)), Out::WinOpen(LWIN), "the first lone Win after unlock opens");

        // Win held alone auto-repeats: still one lone press.
        for n in (3000..=6000).step_by(500) {
            s.key(LWIN, true, ms(n));
        }
        assert_eq!(s.key(LWIN, false, ms(6100)), Out::WinOpen(LWIN));
        // Win+E held: Win stops repeating, and a late release is still a shortcut.
        s.key(LWIN, true, ms(7000));
        s.key(b'E' as u16, true, ms(7050));
        assert_eq!(s.key(LWIN, false, ms(10000)), Out::Pass);
    }

    #[test]
    fn win_and_a_click_is_not_a_lone_win() {
        let now = Instant::now();
        let mut s = State { win_key: true, ..Default::default() };
        s.key(LWIN, true, now);
        s.mouse();
        assert_eq!(s.key(LWIN, false, now), Out::Pass, "Win+click on the taskbar");
        s.mouse();
        s.key(LWIN, true, now);
        assert_eq!(s.key(LWIN, false, now), Out::WinOpen(LWIN), "a click before Win doesn't count");
    }

    #[test]
    fn win_and_a_key_another_program_sends_is_not_a_lone_win() {
        let now = Instant::now();
        let mut s = State { win_key: true, ..Default::default() };
        s.key(LWIN, true, now);
        s.injected(b'E' as u16, true);
        assert_eq!(s.key(LWIN, false, now), Out::Pass, "Win plus a remapped key is a shortcut");
        s.key(LWIN, true, now);
        s.injected(LWIN, true);
        s.injected(b'E' as u16, false);
        assert_eq!(s.key(LWIN, false, now), Out::WinOpen(LWIN), "an injected Win or key-up is not another key");
        // Never Hyper or the toast's Esc.
        let mut h = State { hyper: hyper_vk("capslock"), sticky: true, ..Default::default() };
        h.injected(0x14, true);
        h.injected(ESC, true);
        assert!(!h.holding && h.sticky);
    }

    #[test]
    fn a_sticky_toast_takes_the_first_esc() {
        let now = Instant::now();
        let mut s = State::default();
        assert_eq!(s.key(ESC, true, now), Out::Pass, "no sticky toast: Esc is the app's");
        s.sticky = true;
        assert_eq!(s.key(b'A' as u16, true, now), Out::Pass, "typing goes on");
        assert_eq!(s.key(ESC, false, now), Out::Pass, "a key-up alone does nothing");
        assert_eq!(s.key(ESC, true, now), Out::CloseToast);
        assert!(!s.sticky);
        assert_eq!(s.key(ESC, true, now), Out::Pass, "only the first Esc");

        // A shortcut with Esc (Ctrl+Shift+Esc, Alt+Esc, Win+Esc, Hyper+Esc) is never taken.
        s.sticky = true;
        s.mods = true;
        assert_eq!(s.key(ESC, true, now), Out::Pass, "Ctrl, Alt, Shift or Win held");
        s.mods = false;
        let mut h = State { hyper: hyper_vk("capslock"), sticky: true, ..Default::default() };
        h.key(0x14, true, now);
        assert_eq!(h.key(ESC, true, now), Out::Pass, "Hyper held");
        assert_eq!(h.key(0x14, false, now), Out::Hyper { down: false, nothing: false }, "Hyper+Esc counts as using Hyper");
        assert!(h.sticky, "the toast still waits for a bare Esc");
        assert_eq!(h.key(ESC, true, now), Out::CloseToast);
        assert_eq!(s.key(ESC, true, now), Out::CloseToast, "bare Esc again");
    }
}
