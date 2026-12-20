//! Focus sessions: for a set time, listed apps are closed the moment they take focus (or, in
//! allow mode, every app but the listed ones), and listed websites are redirected by the
//! browser companion. The session lives in `%APPDATA%\procast\focus.json`, so a restart keeps it.
//! Everything here is plain data and decisions; main.rs acts on them.

use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    time::{Duration, Instant, SystemTime},
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::WindowsAndMessaging::{GetWindowThreadProcessId, PostMessageW, WM_CLOSE},
};

use crate::{config::FocusCategory, design::g};

/// Never closed or redirected, whatever the lists say: procast itself and the Windows shell.
/// ApplicationFrameHost draws every Store app, so it can't tell them apart.
const NEVER: &[&str] = &[
    "procast.exe",
    "explorer.exe",
    "shellexperiencehost.exe",
    "searchhost.exe",
    "startmenuexperiencehost.exe",
    "lockapp.exe",
    "applicationframehost.exe",
    "textinputhost.exe",
    "shellhost.exe",
    "credentialuibroker.exe",
];

/// While a session runs, the browser is given the site filter again this often: it forgets it
/// when its extension restarts.
const RESEND: Duration = Duration::from_secs(15);

/// A blocked app that comes back within this long is left alone: it is most likely the "save
/// changes?" box of the window just closed.
const SAVE_PROMPT: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// The listed apps and sites are off limits.
    Block,
    /// Only the listed apps and sites are allowed.
    Allow,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub title: String,
    pub mode: Mode,
    /// Lower-case program file names.
    pub apps: Vec<String>,
    /// Lower-case domains.
    pub sites: Vec<String>,
    /// Length in minutes (Restart starts over with it); 0 = no limit.
    pub minutes: u32,
    /// Wall-clock end while a timed session runs; None while paused (and with no limit).
    pub until: Option<SystemTime>,
    /// Paused: what was left (timed) or how long it had run (no limit).
    pub paused_left: Option<Duration>,
    /// Wall-clock start while a no-limit session runs (moved forward by pauses); None otherwise.
    #[serde(default)]
    pub since: Option<SystemTime>,
    /// Apps allowed until the time, by file name.
    #[serde(default)]
    pub snoozed: HashMap<String, SystemTime>,
    /// Allow mode with no sites listed lets every site through (`[focus] allow_all_on_empty_sites`).
    #[serde(default)]
    pub allow_empty_sites: bool,
    /// Full paths of the apps Focus closed, to reopen at the end (`[focus] restore_apps`).
    #[serde(default)]
    pub closed: Vec<String>,
    /// What the Block field held (`Picks` ids), for the row's "Blocking 3 categories" and Edit.
    #[serde(default)]
    pub picks: Vec<String>,
}

/// How much Extend adds.
const EXTEND: Duration = Duration::from_secs(300);

fn after(now: SystemTime, d: Duration) -> SystemTime {
    now.checked_add(d).unwrap_or(now)
}

impl Session {
    pub fn new(title: &str, mode: Mode, apps: &[String], sites: &[String], minutes: u32, allow_empty_sites: bool, now: SystemTime) -> Self {
        let clean = |l: &[String], f: fn(&str) -> String| l.iter().map(|s| f(s)).filter(|s| !s.is_empty()).collect();
        Self {
            title: title.trim().to_string(),
            mode,
            apps: clean(apps, norm_app),
            sites: clean(sites, norm_page),
            minutes,
            until: (minutes > 0).then(|| after(now, Duration::from_secs(minutes as u64 * 60))),
            paused_left: None,
            since: (minutes == 0).then_some(now),
            snoozed: HashMap::new(),
            allow_empty_sites,
            closed: vec![],
            picks: vec![],
        }
    }

    pub fn unlimited(&self) -> bool {
        self.minutes == 0
    }

    /// Counting (not paused), and so blocking. A timed session whose time is up (`expired`)
    /// keeps blocking until it is completed or extended.
    pub fn running(&self) -> bool {
        self.until.is_some() || self.since.is_some()
    }

    pub fn expired(&self, now: SystemTime) -> bool {
        self.until.is_some_and(|u| now >= u)
    }

    /// Time left in a timed session (zero with no limit).
    pub fn left(&self, now: SystemTime) -> Duration {
        if self.unlimited() {
            return Duration::ZERO;
        }
        self.paused_left.or_else(|| self.until.map(|u| u.duration_since(now).unwrap_or_default())).unwrap_or_default()
    }

    /// How long a no-limit session has run (zero for a timed one).
    pub fn elapsed(&self, now: SystemTime) -> Duration {
        if !self.unlimited() {
            return Duration::ZERO;
        }
        self.paused_left.or_else(|| self.since.map(|s| now.duration_since(s).unwrap_or_default())).unwrap_or_default()
    }

    pub fn pause(&mut self, now: SystemTime) {
        if let Some(u) = self.until.take() {
            self.paused_left = Some(u.duration_since(now).unwrap_or_default());
        } else if let Some(s) = self.since.take() {
            self.paused_left = Some(now.duration_since(s).unwrap_or_default());
        }
    }

    pub fn resume(&mut self, now: SystemTime) {
        if let Some(d) = self.paused_left.take() {
            if self.unlimited() {
                self.since = Some(now.checked_sub(d).unwrap_or(now));
            } else {
                self.until = Some(after(now, d));
            }
        }
    }

    /// Starts over with the full length.
    pub fn restart(&mut self, now: SystemTime) {
        if self.unlimited() {
            self.since = Some(now);
        } else {
            self.until = Some(after(now, Duration::from_secs(self.minutes as u64 * 60)));
        }
        self.paused_left = None;
        self.snoozed.clear();
    }

    /// Five more minutes, running or paused; a session with no limit has nothing to extend.
    pub fn extend(&mut self, now: SystemTime) {
        if let Some(u) = &mut self.until {
            *u = after((*u).max(now), EXTEND);
        } else if !self.unlimited()
            && let Some(left) = &mut self.paused_left
        {
            *left += EXTEND;
        }
    }

    /// What Toggle starts again.
    pub fn preset(&self) -> Preset {
        Preset { title: self.title.clone(), mode: self.mode, apps: self.apps.clone(), sites: self.sites.clone(), minutes: self.minutes, picks: self.picks.clone() }
    }

    /// Lets `key` (an app's file name) through for `mins` minutes. The overlay's choices are 1, 3, 5, 10.
    pub fn snooze(&mut self, key: &str, mins: u8) {
        self.snoozed.insert(key.to_lowercase(), after(SystemTime::now(), Duration::from_secs(mins as u64 * 60)));
    }

    /// Whether the program `exe` (file name) has to close now. An empty name (a protected
    /// process Windows won't name) is unknown, never blocked. Allow mode with no apps listed
    /// blocks nothing.
    pub fn blocked_app(&self, exe: &str, now: SystemTime) -> bool {
        let exe = exe.to_lowercase();
        if !self.running() || exe.is_empty() || NEVER.contains(&exe.as_str()) || self.snoozed.get(&exe).is_some_and(|&t| now < t) {
            return false;
        }
        let listed = self.apps.contains(&exe);
        match self.mode {
            Mode::Block => listed,
            Mode::Allow => !self.apps.is_empty() && !listed,
        }
    }

    /// The website filter the browser applies right now, if any.
    fn site_rule(&self) -> Option<(Mode, &[String])> {
        let nothing = self.sites.is_empty() && (self.mode == Mode::Block || self.allow_empty_sites);
        (self.running() && !nothing).then_some((self.mode, &self.sites[..]))
    }

    /// Whether `site` (a host or a full URL) is off limits: a listed domain (or a subdomain of
    /// it) or page in block mode, anything else in allow mode. Allow mode with no sites blocks
    /// every site unless `allow_empty_sites`.
    pub fn blocked_site(&self, site: &str) -> bool {
        let Some((mode, sites)) = self.site_rule() else { return false };
        (mode == Mode::Block) == sites.iter().any(|s| covers(s, site))
    }

    /// The root row: title, and time left as a timer says it (with no limit, the time run as
    /// a stopwatch says it): "23:10 left", "Paused · 23:10".
    pub fn row(&self, now: SystemTime) -> (String, String) {
        let time = crate::timers::fmt_duration(if self.unlimited() { self.elapsed(now) } else { self.left(now) });
        let r = crate::timers::Row { id: 0, title: String::new(), stopwatch: self.unlimited(), paused: self.paused_left.is_some(), done: false, time };
        (self.title.clone(), r.accessory())
    }
}

/// A session's settings, kept for the next Toggle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub title: String,
    pub mode: Mode,
    pub apps: Vec<String>,
    pub sites: Vec<String>,
    pub minutes: u32,
    #[serde(default)]
    pub picks: Vec<String>,
}

impl Preset {
    pub fn start(self) -> Start {
        Start { title: self.title, minutes: self.minutes, filter: Some((self.mode, self.apps, self.sites)), picks: self.picks }
    }
}

/// The minutes Snooze allows: `[focus] snooze_minutes` when it is one of Settings' 1, 3, 5
/// or 10; anything else (0, the old "no snooze", included) is the default 3.
pub fn snooze_for(configured: u8) -> u8 {
    if [1, 3, 5, 10].contains(&configured) { configured } else { 3 }
}

/// The pill's time: "23:10", "00:57", "1:02:03". Minutes keep two digits, so the pill only
/// changes width when an hour comes or goes.
pub fn pill_text(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{:02}:{:02}", s / 60, s % 60) }
}

/// Whether the browser is due the site filter again: a session counts down and the last push
/// (None: never) is `RESEND` old.
pub fn resend_due(running: bool, last: Option<Instant>, now: Instant) -> bool {
    running && last.is_none_or(|l| now.duration_since(l) >= RESEND)
}

/// A file's text, where a missing file is just empty. Any other failure (a UTF-16 file, a
/// sharing violation) is an error, so nothing is ever written over text that could not be read.
pub fn text_or_empty(read: std::io::Result<String>) -> Result<String, String> {
    match read {
        Ok(t) => Ok(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("Could not read config.toml: {e}")),
    }
}

/// Writes to `<file>.tmp` first, then renames over the file, so a crash never leaves half a file.
pub fn write_atomic(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    fs::write(&tmp, text).and_then(|_| fs::rename(&tmp, path))
}

/// The message that gives the browser companion the site filter (or switches it off), and
/// the minutes its blocked page's Snooze lets a site through.
pub fn sites_message(session: Option<&Session>, snooze: u8) -> Value {
    match session.and_then(Session::site_rule) {
        Some((mode, sites)) => json!({"t": "focusSites", "mode": if mode == Mode::Block { "block" } else { "allow" }, "sites": sites, "snooze": snooze}),
        None => json!({"t": "focusSites", "mode": "off", "sites": [], "snooze": snooze}),
    }
}

/// "Discord.EXE" -> "discord.exe"; a path keeps its file name; "slack" and a Mac "Slack.app"
/// both become "slack.exe".
pub fn norm_app(s: &str) -> String {
    let name = s.trim().rsplit(['\\', '/']).next().unwrap_or_default().to_lowercase();
    let name = name.strip_suffix(".app").unwrap_or(&name);
    if name.is_empty() || name.ends_with(".exe") { name.to_string() } else { format!("{name}.exe") }
}

/// "https://www.Reddit.com/r/rust?x" -> "reddit.com".
pub fn norm_site(s: &str) -> String {
    let s = s.trim().to_lowercase();
    let s = s.rsplit("://").next().unwrap_or_default();
    let host = s.split(['/', '?', '#']).next().unwrap_or_default();
    let host = host.rsplit('@').next().unwrap_or_default().split(':').next().unwrap_or_default();
    host.trim_matches('.').strip_prefix("www.").unwrap_or(host.trim_matches('.')).to_string()
}

/// A site rule that may name one page: "https://www.GitHub.com/Rust-Lang/rust/?tab=x" ->
/// "github.com/rust-lang/rust". A YouTube video (also from youtu.be) is "youtube.com/watch?v=<id>",
/// the id keeping its case; a link with no path is just the domain.
pub fn norm_page(s: &str) -> String {
    let t = s.trim();
    let t = t.split_once("://").map_or(t, |(_, r)| r);
    let cut = t.find(['/', '?', '#']).unwrap_or(t.len());
    let host = norm_site(&t[..cut]);
    let after = t[cut..].split('#').next().unwrap_or_default();
    let (path, query) = after.split_once('?').unwrap_or((after, ""));
    let path = path.trim_end_matches('/');
    let video = |id: &str| format!("youtube.com/watch?v={id}");
    if host == "youtu.be" && !path.is_empty() {
        return video(path.trim_start_matches('/'));
    }
    if (host == "youtube.com" || host.ends_with(".youtube.com")) && path.eq_ignore_ascii_case("/watch")
        && let Some(id) = query.split('&').find_map(|p| p.strip_prefix("v=")).filter(|v| !v.is_empty())
    {
        return video(id);
    }
    format!("{host}{}", path.to_lowercase())
}

/// Whether a site rule (a domain, or `norm_page` form for one page) covers `url`: the domain or
/// a subdomain of it, and for a page rule that page or one under it.
fn covers(rule: &str, url: &str) -> bool {
    let (rh, rp) = rule.split_once('/').unwrap_or((rule, ""));
    let page = if rp.is_empty() { norm_site(url) } else { norm_page(url) };
    let (ph, pp) = page.split_once('/').unwrap_or((&page, ""));
    (ph == rh || ph.ends_with(&format!(".{rh}"))) && (rp.is_empty() || pp == rp || pp.starts_with(&format!("{rp}/")))
}

/// The domain of an http(s) link; None for anything else.
pub fn host_of(url: &str) -> Option<String> {
    let u = url.trim().to_lowercase();
    (u.starts_with("http://") || u.starts_with("https://")).then(|| norm_site(&u)).filter(|h| !h.is_empty())
}

/// "Notepad" for "notepad.exe".
pub fn app_label(exe: &str) -> String {
    let stem = exe.strip_suffix(".exe").unwrap_or(exe);
    let mut c = stem.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// The system "ding" when a session's time is up.
pub fn beep() {
    crate::timers::beep();
}

/// Asks a window to close (the program may ask to save first) and returns the full path of
/// its program, empty if unknown.
pub fn close_window(hwnd: isize) -> String {
    let hwnd = HWND(hwnd as *mut _);
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    let path = crate::apps::exe_path(pid).unwrap_or_default();
    unsafe { _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    path
}

// ---- the running state ---------------------------------------------------------------

/// What `focus.json` holds.
#[derive(Default, Serialize, Deserialize)]
struct Saved {
    session: Option<Session>,
    preset: Option<Preset>,
}

/// The session and where it is saved.
#[derive(Default)]
pub struct Focus {
    pub session: Option<Session>,
    /// The settings of the latest session started, for Toggle.
    pub preset: Option<Preset>,
    path: Option<PathBuf>,
    /// When the browser last got the site filter.
    pushed: Option<Instant>,
    /// The last app Focus closed: file name, full path, when.
    last: Option<(String, String, Instant)>,
    /// The session's time was up at the last `time_up`.
    up: bool,
}

impl Focus {
    pub fn load(path: PathBuf) -> Self {
        let saved: Saved = fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        Self { session: saved.session, preset: saved.preset, path: Some(path), ..Default::default() }
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        if self.session.is_none() && self.preset.is_none() {
            return drop(fs::remove_file(path));
        }
        let saved = Saved { session: self.session.clone(), preset: self.preset.clone() };
        let _ = write_atomic(path, &serde_json::to_string(&saved).unwrap_or_default());
    }

    /// Starts, replaces or (None) ends the session; a new one is also kept as the preset.
    pub fn set(&mut self, session: Option<Session>) {
        if let Some(s) = &session {
            self.preset = Some(s.preset());
        }
        self.session = session;
        self.save();
    }

    /// Changes the session (if any) and saves.
    pub fn update(&mut self, f: impl FnOnce(&mut Session)) {
        if let Some(s) = &mut self.session {
            f(s);
            self.save();
        }
    }

    /// The tick is needed while a session counts (a paused one does not).
    pub fn ticking(&self) -> bool {
        self.session.as_ref().is_some_and(Session::running)
    }

    /// True once when the session's time runs out: the moment for the notice's sound. The
    /// session stays, still blocking, until it is completed or extended.
    pub fn time_up(&mut self, now: SystemTime) -> bool {
        let up = self.session.as_ref().is_some_and(|s| s.expired(now));
        let first = up && !self.up;
        self.up = up;
        first
    }

    pub fn push_due(&self, now: Instant) -> bool {
        resend_due(self.ticking(), self.pushed, now)
    }

    /// Notes that the browser just got the site filter.
    pub fn pushed(&mut self, now: Instant) {
        self.pushed = Some(now);
    }

    /// False for an app just closed (see `SAVE_PROMPT`).
    pub fn fresh(&self, exe: &str, now: Instant) -> bool {
        self.last.as_ref().is_none_or(|(e, _, at)| e != exe || now.duration_since(*at) > SAVE_PROMPT)
    }

    /// Notes an app Focus closed; with `restore` its path is kept for the end of the session.
    pub fn closed_app(&mut self, exe: &str, path: String, restore: bool, now: Instant) {
        if restore && !path.is_empty() {
            self.update(|s| {
                if !s.closed.contains(&path) {
                    s.closed.push(path.clone());
                }
            });
        }
        self.last = Some((exe.to_string(), path, now));
    }

    /// The last app Focus closed: file name and path.
    pub fn last_closed(&self) -> Option<(String, String)> {
        self.last.as_ref().map(|(e, p, _)| (e.clone(), p.clone()))
    }

    /// The domain of `url` if the session keeps that page out now.
    pub fn blocked_url(&self, url: &str) -> Option<String> {
        let host = host_of(url)?;
        self.session.as_ref().is_some_and(|s| s.blocked_site(url)).then_some(host)
    }
}

// ---- what the launcher asks ----------------------------------------------------------

/// A session as asked for. `filter` None: the third answer was empty. `picks`: what the Block
/// field held (`Picks` ids).
#[derive(Debug, PartialEq)]
pub struct Start {
    pub title: String,
    pub minutes: u32,
    pub filter: Option<(Mode, Vec<String>, Vec<String>)>,
    pub picks: Vec<String>,
}

/// The categories every install has: name, icon, apps, sites. A `[[focus_category]]` of the
/// same name takes its place. Development, Productivity, Browsing and Other are Screen Time's
/// (micro bot's lists); `Other` holds entries that override a broader suffix rule.
pub const BUILT_IN: &[(&str, &str, &[&str], &[&str])] = &[
    ("Messaging", g::MESSAGE_CIRCLE, &["discord.exe", "slack.exe", "telegram.exe", "whatsapp.exe", "signal.exe"], &["discord.com", "slack.com", "web.whatsapp.com", "web.telegram.org", "messenger.com"]),
    ("Social", g::USERS, &[], &["facebook.com", "instagram.com", "x.com", "twitter.com", "tiktok.com", "reddit.com", "linkedin.com", "threads.net", "bsky.app"]),
    ("Streaming", g::CIRCLE_PLAY, &["spotify.exe"], &["youtube.com", "netflix.com", "twitch.tv", "primevideo.com", "disneyplus.com"]),
    ("Travel", g::PLANE, &[], &["booking.com", "airbnb.com", "expedia.com", "skyscanner.net"]),
    ("News", g::NEWSPAPER, &[], &["news.google.com", "cnn.com", "bbc.com", "nytimes.com", "theguardian.com"]),
    ("Shopping", g::SHOPPING_CART, &[], &["amazon.com", "ebay.com", "etsy.com", "aliexpress.com"]),
    ("Gaming", g::GAMEPAD_2, &["steam.exe", "epicgameslauncher.exe", "battle.net.exe", "riotclientservices.exe"], &["store.steampowered.com", "epicgames.com"]),
    ("Development", g::CODE, &["code.exe", "cursor.exe", "devenv.exe", "pycharm64.exe", "idea64.exe", "webstorm64.exe", "studio64.exe", "sublime_text.exe", "notepad++.exe", "windowsterminal.exe", "cmd.exe", "powershell.exe", "pwsh.exe", "wezterm-gui.exe", "docker desktop.exe", "postman.exe"], &["github.com", "gitlab.com", "bitbucket.org", "stackoverflow.com", "stackexchange.com", "developer.mozilla.org", "npmjs.com", "pypi.org", "docs.python.org", "rust-lang.org", "crates.io", "huggingface.co", "kaggle.com", "colab.research.google.com", "leetcode.com", "hackerrank.com", "geeksforgeeks.org", "w3schools.com", "vercel.com", "netlify.com", "console.cloud.google.com", "aws.amazon.com", "localhost", "127.0.0.1"]),
    ("Productivity", g::NOTEBOOK_PEN, &["winword.exe", "excel.exe", "powerpnt.exe", "onenote.exe", "notepad.exe", "notion.exe", "obsidian.exe", "acrobat.exe", "acrord32.exe", "explorer.exe", "claude.exe", "figma.exe", "chatgpt.exe"], &["docs.google.com", "drive.google.com", "sheets.google.com", "slides.google.com", "calendar.google.com", "classroom.google.com", "notion.so", "office.com", "sharepoint.com", "figma.com", "canva.com", "overleaf.com", "arxiv.org", "scholar.google.com", "wikipedia.org", "claude.ai", "chatgpt.com", "gemini.google.com", "perplexity.ai", "coursera.org", "udemy.com", "nptel.ac.in", "khanacademy.org", "deeplearning.ai", "codechef.com", "monkeytype.com", "keybr.com"]),
    ("Browsing", g::GLOBE, &["chrome.exe", "msedge.exe", "firefox.exe", "brave.exe", "opera.exe", "vivaldi.exe", "ardia.exe"], &["google.com", "bing.com", "duckduckgo.com"]),
    ("Other", g::CIRCLE_HELP, &[], &[]),
];

/// The built-in categories (each replaced by the user's own of that name), then the user's others.
pub fn categories(own: &[FocusCategory]) -> Vec<FocusCategory> {
    let strings = |l: &[&str]| l.iter().map(|s| s.to_string()).collect();
    let built = BUILT_IN.iter().map(|&(name, _, apps, sites)| category(own, name).cloned().unwrap_or_else(|| FocusCategory { name: name.into(), apps: strings(apps), sites: strings(sites) }));
    let rest = own.iter().filter(|c| !BUILT_IN.iter().any(|b| b.0.eq_ignore_ascii_case(&c.name)));
    built.chain(rest.cloned()).collect()
}

/// A category's lists, counted: "5 apps · 5 websites".
pub fn category_line(c: &FocusCategory) -> String {
    format!("{} apps · {} websites", c.apps.len(), c.sites.len())
}

/// A category's icon: the built-in one by name, `list-checks` for the user's own.
pub fn category_icon(name: &str) -> &'static str {
    BUILT_IN.iter().find(|b| b.0.eq_ignore_ascii_case(name.trim())).map_or(g::LIST_CHECKS, |b| b.1)
}

pub fn category<'a>(cats: &'a [FocusCategory], name: &str) -> Option<&'a FocusCategory> {
    cats.iter().find(|c| c.name.eq_ignore_ascii_case(name.trim()))
}

/// The Block field's tokens in the order picked, as ids: "cat:<name>", "app:<exe>", "site:<host>" or, for one
/// page, "site:<host>/<path>".
/// The form keeps them as its value, one per line.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picks(pub Vec<String>);

impl Picks {
    pub fn of(value: &str) -> Self {
        Picks(value.lines().filter(|l| !l.is_empty()).map(String::from).collect())
    }

    pub fn value(&self) -> String {
        self.0.join("\n")
    }

    pub fn add(&mut self, id: &str) {
        if !self.0.iter().any(|p| p == id) {
            self.0.push(id.to_string());
        }
    }

    pub fn remove(&mut self, id: &str) {
        self.0.retain(|p| p != id);
    }

    pub fn pop(&mut self) -> Option<String> {
        self.0.pop()
    }
}

/// A token's icon and name.
pub fn pick_look(id: &str) -> (&'static str, String) {
    match id.split_once(':') {
        Some(("cat", name)) => (category_icon(name), name.to_string()),
        Some(("app", exe)) => (g::APP, app_label(exe)),
        Some((_, site)) => (if site.contains('/') { g::LINK } else { g::GLOBE }, site.to_string()),
        None => (g::GLOBE, id.to_string()),
    }
}

/// Typed text in the Block menu (or the Block box) that names a program ("steam.exe") or looks
/// like a website ("x.com"), as its id: "app:steam.exe", "site:x.com", or for a link to one page "site:x.com/page".
pub fn typed_pick(s: &str) -> Option<String> {
    let s = s.trim();
    if s.to_lowercase().ends_with(".exe") {
        return Some(format!("app:{}", norm_app(s)));
    }
    (s.contains('.') && !s.contains(' ')).then(|| norm_page(s)).filter(|p| p.split('/').next().is_some_and(|h| h.contains('.'))).map(|p| format!("site:{p}"))
}

/// "Messaging, steam.exe, reddit.com" as ids: a category's name, a program, or a website.
pub fn pick_ids(text: &str, cats: &[FocusCategory]) -> Result<Vec<String>, String> {
    list(text)
        .iter()
        .map(|p| match category(cats, p) {
            Some(c) => Ok(format!("cat:{}", c.name)),
            None => typed_pick(p).ok_or_else(|| format!("No category named {p}. Create it first")),
        })
        .collect()
}

/// The ids as `pick_ids` reads them.
pub fn picks_text(ids: &[String]) -> String {
    ids.iter().map(|id| id.split_once(':').map_or(id.as_str(), |(_, v)| v)).collect::<Vec<_>>().join(", ")
}

/// The programs and websites the ids stand for (a category's lists from `cats`).
pub fn resolve(ids: &[String], cats: &[FocusCategory]) -> (Vec<String>, Vec<String>) {
    let (mut apps, mut sites) = (vec![], vec![]);
    for id in ids {
        match id.split_once(':') {
            Some(("cat", name)) => {
                if let Some(c) = category(cats, name) {
                    apps.extend(c.apps.iter().cloned());
                    sites.extend(c.sites.iter().cloned());
                }
            }
            Some(("app", exe)) => apps.push(exe.to_string()),
            Some(("site", host)) => sites.push(host.to_string()),
            _ => {}
        }
    }
    (apps, sites)
}

/// The Duration menu's presets.
pub const DURATIONS: [&str; 5] = ["25 min", "50 min", "1 hour", "1 hour 30 minutes", "No limit"];

/// A length in the Duration field: "90" (minutes), "1h30", "1 hour 30 minutes", "50 min";
/// Some(None) is no limit ("No limit", "0"); None does not parse.
pub fn parse_minutes(s: &str) -> Option<Option<u32>> {
    let s = s.trim();
    if s.eq_ignore_ascii_case("no limit") {
        return Some(None);
    }
    if let Ok(n) = s.parse::<u32>() {
        return Some((n > 0).then_some(n));
    }
    let secs = crate::timers::parse_duration(s)?.as_secs();
    u32::try_from(secs.div_ceil(60)).ok().map(Some)
}

/// Minutes as the Duration field shows them: "25 min", "1 hour 30 minutes", "No limit" (0).
pub fn minutes_label(m: u32) -> String {
    let (h, r) = (m / 60, m % 60);
    let hours = if h == 1 { "1 hour".to_string() } else { format!("{h} hours") };
    match (h, r) {
        (0, 0) => "No limit".into(),
        (0, r) => format!("{r} min"),
        (_, 0) => hours,
        (_, r) => format!("{hours} {r} minutes"),
    }
}

/// The session row's subtitle: "Blocking 3 categories", "Allowing 1 app, 2 websites". A
/// session from before picks were kept counts its lists.
pub fn blocking_line(s: &Session) -> String {
    let count = |p: &str| s.picks.iter().filter(|id| id.starts_with(p)).count();
    let (cats, apps, sites) = if s.picks.is_empty() { (0, s.apps.len(), s.sites.len()) } else { (count("cat:"), count("app:"), count("site:")) };
    let n = |k: usize, one: &str, many: &str| (k > 0).then(|| format!("{k} {}", if k == 1 { one } else { many }));
    let parts: Vec<String> = [n(cats, "category", "categories"), n(apps, "app", "apps"), n(sites, "website", "websites")].into_iter().flatten().collect();
    let verb = if s.mode == Mode::Block { "Blocking" } else { "Allowing" };
    format!("{verb} {}", if parts.is_empty() { "nothing".to_string() } else { parts.join(", ") })
}

/// Edit Focus Session's boxes, from the session: goal, minutes, and what it blocks (a session
/// from before picks were kept: its programs and websites).
pub fn edit_seed(s: &Session) -> Vec<String> {
    let listed = || s.apps.iter().map(|a| format!("app:{a}")).chain(s.sites.iter().map(|h| format!("site:{h}"))).collect::<Vec<_>>();
    let block = picks_text(&if s.picks.is_empty() { listed() } else { s.picks.clone() });
    let block = if s.mode == Mode::Allow && !block.is_empty() { format!("{block} allow") } else { block };
    vec![s.title.clone(), s.minutes.to_string(), block]
}

/// The answers to Start or Edit: title, minutes, and "<categories, apps, sites> [allow|block]".
pub fn parse_start(got: &[String], cats: &[FocusCategory], default_minutes: u32) -> Result<Start, String> {
    let answer = |i: usize| got.get(i).map_or("", |s| s.trim());
    let title = if answer(0).is_empty() { "Focus".to_string() } else { answer(0).to_string() };
    let minutes = match answer(1) {
        "" => default_minutes,
        t => parse_minutes(t).ok_or("Type a length: 25, 1h30, 1 hour 30 minutes, or 0 for no limit")?.unwrap_or(0),
    };
    let mut words: Vec<&str> = answer(2).split_whitespace().collect();
    let mode = match words.last().map(|w| w.to_lowercase()).as_deref() {
        Some("allow") => Some(Mode::Allow),
        Some("block") => Some(Mode::Block),
        _ => None,
    };
    if mode.is_some() {
        words.pop();
    }
    let picks = pick_ids(&words.join(" "), cats)?;
    let filter = (mode.is_some() || !picks.is_empty()).then(|| {
        let (apps, sites) = resolve(&picks, cats);
        (mode.unwrap_or(Mode::Block), apps, sites)
    });
    Ok(Start { title, minutes, filter, picks })
}

/// "a, b ;c" -> ["a", "b", "c"].
fn list(s: &str) -> Vec<String> {
    s.split([',', ';']).map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect()
}

/// The answers to Create Category: name, apps, sites.
pub fn parse_category(got: &[String]) -> Result<FocusCategory, String> {
    let answer = |i: usize| got.get(i).map_or("", |s| s.trim());
    if answer(0).is_empty() {
        return Err("Name is required".into());
    }
    let (apps, sites) = (list(answer(1)).iter().map(|a| norm_app(a)).collect(), list(answer(2)).iter().map(|s| norm_site(s)).filter(|s| !s.is_empty()).collect());
    Ok(FocusCategory { name: answer(0).to_string(), apps, sites })
}

/// Raycast's export: an array of `{name, apps, websites}`. An app is a name or an object with
/// `exe`, `path` or `name`; the name of a Mac app becomes the same-named .exe, which only
/// matches when the Windows program is called the same.
pub fn import(json: &str) -> Result<Vec<FocusCategory>, String> {
    let v: Value = serde_json::from_str(json.trim_start_matches('\u{feff}')).map_err(|e| format!("Not a focus categories file: {e}"))?;
    let all = v.as_array().ok_or("Not a focus categories file: expected a list")?;
    let strs = |v: &Value, f: fn(&str) -> String| -> Vec<String> {
        v.as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| e.as_str().or_else(|| ["exe", "path", "name"].iter().find_map(|k| e[k].as_str())))
            .map(f)
            .filter(|s| !s.is_empty())
            .collect()
    };
    let cats: Vec<FocusCategory> = all
        .iter()
        .filter_map(|c| Some(FocusCategory { name: c["name"].as_str()?.trim().to_string(), apps: strs(&c["apps"], norm_app), sites: strs(&c["websites"], norm_site) }))
        .filter(|c| !c.name.is_empty())
        .collect();
    if cats.is_empty() { Err("No categories in that file".into()) } else { Ok(cats) }
}

/// Appends `[[focus_category]]` tables to config.toml's text, leaving comments alone. Categories
/// whose name is already there are skipped. Returns the new text and how many were added.
pub fn add_categories(text: &str, cats: &[FocusCategory]) -> Result<(String, usize), String> {
    let mut doc = text.trim_start_matches('\u{feff}').parse::<toml_edit::DocumentMut>().map_err(|e| format!("config.toml: {e}"))?;
    if !doc.contains_key("focus_category") {
        doc.insert("focus_category", toml_edit::Item::ArrayOfTables(Default::default()));
    }
    let tables = doc["focus_category"].as_array_of_tables_mut().ok_or("focus_category is not a list of [[focus_category]] tables in config.toml")?;
    let mut added = 0;
    for c in cats {
        if tables.iter().any(|t| t.get("name").and_then(|n| n.as_str()).is_some_and(|n| n.eq_ignore_ascii_case(&c.name))) {
            continue;
        }
        let mut t = toml_edit::Table::new();
        t.insert("name", toml_edit::value(c.name.as_str()));
        t.insert("apps", toml_edit::value(toml_edit::Array::from_iter(c.apps.iter().map(String::as_str))));
        t.insert("sites", toml_edit::value(toml_edit::Array::from_iter(c.sites.iter().map(String::as_str))));
        tables.push(t);
        added += 1;
    }
    Ok((doc.to_string(), added))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_ins_include_screen_time_categories() {
        let cats = categories(&[]);
        for name in ["Development", "Productivity", "Browsing", "Other"] {
            assert!(category(&cats, name).is_some(), "{name}");
        }
        assert!(category(&cats, "Browsing").unwrap().apps.iter().any(|a| a == "chrome.exe"));
        assert!(category(&cats, "Other").unwrap().sites.is_empty());
    }

    fn session(mode: Mode, apps: &[&str], sites: &[&str], now: SystemTime) -> Session {
        let own = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        Session::new("Write", mode, &own(apps), &own(sites), 25, false, now)
    }

    fn mins(n: u64) -> Duration {
        Duration::from_secs(n * 60)
    }

    #[test]
    fn block_mode_blocks_listed_apps_only_while_running() {
        let now = SystemTime::now();
        let mut s = session(Mode::Block, &["Notepad.exe"], &[], now);
        assert!(s.blocked_app("notepad.exe", now));
        assert!(s.blocked_app("NOTEPAD.EXE", now), "case does not matter");
        assert!(!s.blocked_app("code.exe", now), "unlisted apps are fine");
        assert!(s.blocked_app("notepad.exe", now + mins(26)), "still blocking after the time is up, until Complete");
        s.pause(now + mins(5));
        assert!(!s.blocked_app("notepad.exe", now + mins(6)), "not while paused");
        s.resume(now + mins(10));
        assert!(s.blocked_app("notepad.exe", now + mins(11)));
        assert_eq!(s.left(now + mins(10)), mins(20), "a pause stops the clock");
    }

    #[test]
    fn allow_mode_blocks_unlisted_apps_but_never_the_shell() {
        let now = SystemTime::now();
        let s = session(Mode::Allow, &["code.exe"], &[], now);
        assert!(s.blocked_app("discord.exe", now));
        assert!(!s.blocked_app("code.exe", now));
        for shell in [
            "procast.exe",
            "explorer.exe",
            "ShellExperienceHost.exe",
            "searchhost.exe",
            "startmenuexperiencehost.exe",
            "lockapp.exe",
            "applicationframehost.exe",
            "textinputhost.exe",
            "shellhost.exe",
            "credentialuibroker.exe",
        ] {
            assert!(!s.blocked_app(shell, now), "{shell}");
        }
        assert!(!s.blocked_app("", now), "an unnamed process is unknown, not blocked");
        let all = session(Mode::Block, &["explorer.exe", "procast.exe"], &[], now);
        assert!(!all.blocked_app("explorer.exe", now) && !all.blocked_app("procast.exe", now), "even when listed");
        let empty = session(Mode::Allow, &[], &[], now);
        assert!(!empty.blocked_app("discord.exe", now), "an empty allowlist blocks no app");
    }

    #[test]
    fn snooze_lets_an_app_through_for_a_while() {
        let now = SystemTime::now();
        let mut s = session(Mode::Block, &["notepad.exe"], &[], now);
        s.snooze("Notepad.exe", 3);
        assert!(!s.blocked_app("notepad.exe", now + Duration::from_secs(60)));
        assert!(s.blocked_app("notepad.exe", now + mins(4)), "blocked again afterwards");
        s.snooze("notepad.exe", 3);
        s.restart(now);
        assert!(s.blocked_app("notepad.exe", now), "restart clears snoozes");
    }

    #[test]
    fn sites_match_by_domain_suffix() {
        let now = SystemTime::now();
        let s = session(Mode::Block, &[], &["https://www.reddit.com/"], now);
        assert_eq!(s.sites, ["reddit.com"]);
        assert!(s.blocked_site("www.reddit.com"));
        assert!(s.blocked_site("reddit.com"));
        assert!(s.blocked_site("Old.Reddit.com"));
        assert!(!s.blocked_site("notreddit.com"));
        assert!(!s.blocked_site("reddit.com.evil.org"));
        let allow = session(Mode::Allow, &[], &["docs.rs"], now);
        assert!(!allow.blocked_site("docs.rs") && !allow.blocked_site("a.docs.rs"));
        assert!(allow.blocked_site("reddit.com"));
    }

    #[test]
    fn a_link_to_one_page_is_a_page_rule() {
        assert_eq!(norm_page("https://www.YouTube.com/watch?v=dQw4w9WgXcQ&t=30&list=PL1#x"), "youtube.com/watch?v=dQw4w9WgXcQ");
        assert_eq!(norm_page("https://youtu.be/dQw4w9WgXcQ?si=abc"), "youtube.com/watch?v=dQw4w9WgXcQ");
        assert_eq!(norm_page("m.youtube.com/watch?v=dQw4w9WgXcQ"), "youtube.com/watch?v=dQw4w9WgXcQ");
        assert_eq!(norm_page("https://GitHub.com/Rust-Lang/rust/?tab=x"), "github.com/rust-lang/rust");
        assert_eq!(norm_page("https://www.reddit.com/"), "reddit.com");
        assert_eq!(norm_page("reddit.com"), "reddit.com");
        assert_eq!(norm_page("https://www.google.com/url?q=https://youtube.com/watch?v=X"), "google.com/url");
        assert_eq!(norm_page(&norm_page("https://youtu.be/dQw4w9WgXcQ")), "youtube.com/watch?v=dQw4w9WgXcQ", "idempotent");
    }

    #[test]
    fn a_page_rule_covers_its_page_and_the_ones_under_it() {
        let v = "youtube.com/watch?v=dQw4w9WgXcQ";
        assert!(covers(v, "https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=5"));
        assert!(covers(v, "https://music.youtube.com/watch?v=dQw4w9WgXcQ"));
        assert!(!covers(v, "https://www.youtube.com/watch?v=other"));
        assert!(!covers(v, "https://www.youtube.com/"));
        assert!(covers("reddit.com/r/rust", "https://old.reddit.com/r/Rust/comments/1"));
        assert!(!covers("reddit.com/r/rust", "https://reddit.com/r/rustlang"));
        assert!(!covers("reddit.com/r/rust", "https://notreddit.com/r/rust"));
        assert!(covers("music.youtube.com", "https://music.youtube.com/watch?v=x"), "a whole-site rule matches the real host");
        assert!(!covers("music.youtube.com", "https://www.youtube.com/watch?v=x"));
    }

    #[test]
    fn allow_mode_with_one_video_lets_only_it_through() {
        let s = Session::new("Watch", Mode::Allow, &[], &["https://youtu.be/dQw4w9WgXcQ".into()], 25, false, SystemTime::now());
        assert_eq!(s.sites, ["youtube.com/watch?v=dQw4w9WgXcQ"]);
        assert!(!s.blocked_site("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=1"));
        assert!(s.blocked_site("https://www.youtube.com/watch?v=other") && s.blocked_site("youtube.com"));
        let f = Focus { session: Some(s), ..Default::default() };
        assert_eq!(f.blocked_url("https://www.youtube.com/shorts/x").as_deref(), Some("youtube.com"));
    }

    #[test]
    fn a_typed_link_keeps_its_page() {
        assert_eq!(typed_pick("https://www.youtube.com/watch?v=dQw4w9WgXcQ").as_deref(), Some("site:youtube.com/watch?v=dQw4w9WgXcQ"));
        assert_eq!(typed_pick("Reddit.com").as_deref(), Some("site:reddit.com"));
        assert_eq!(pick_look("site:github.com/rust-lang/rust"), (g::LINK, "github.com/rust-lang/rust".into()));
        assert_eq!(pick_look("site:x.com").0, g::GLOBE);
    }

    #[test]
    fn allow_mode_with_no_sites_blocks_every_site_unless_told_otherwise() {
        let now = SystemTime::now();
        let strict = session(Mode::Allow, &["code.exe"], &[], now);
        assert!(strict.blocked_site("example.com"));
        assert_eq!(sites_message(Some(&strict), 3)["mode"], "allow");
        let mut open = strict.clone();
        open.allow_empty_sites = true;
        assert!(!open.blocked_site("example.com"));
        assert_eq!(sites_message(Some(&open), 3)["mode"], "off");
        let none = session(Mode::Block, &["a.exe"], &[], now);
        assert!(!none.blocked_site("example.com"), "block mode with nothing listed blocks nothing");
    }

    #[test]
    fn the_browser_message_follows_the_session() {
        let now = SystemTime::now();
        let mut s = session(Mode::Block, &[], &["x.com", "reddit.com"], now);
        assert_eq!(sites_message(Some(&s), 3), json!({"t": "focusSites", "mode": "block", "sites": ["x.com", "reddit.com"], "snooze": 3}));
        s.pause(now);
        assert_eq!(sites_message(Some(&s), 3)["mode"], "off", "paused: sites are free");
        assert_eq!(sites_message(None, 5)["snooze"], 5);
    }

    #[test]
    fn links_are_judged_by_their_domain() {
        let now = SystemTime::now();
        let f = Focus { session: Some(session(Mode::Block, &[], &["reddit.com"], now)), ..Default::default() };
        assert_eq!(f.blocked_url("https://www.reddit.com/r/rust?x=1"), Some("reddit.com".into()));
        assert_eq!(f.blocked_url("https://user@old.reddit.com:443/"), Some("old.reddit.com".into()));
        assert_eq!(f.blocked_url("https://example.com/reddit.com"), None);
        assert_eq!(f.blocked_url("mailto:a@reddit.com"), None);
        assert_eq!(f.blocked_url("C:\\reddit.com"), None);
    }

    #[test]
    fn names_are_normalised() {
        assert_eq!(norm_app(r"C:\Games\Foo.EXE"), "foo.exe");
        assert_eq!(norm_app("Slack"), "slack.exe");
        assert_eq!(norm_app("/Applications/Slack.app"), "slack.exe");
        assert_eq!(norm_app("  "), "");
        assert_eq!(norm_site("HTTPS://WWW.X.com/home"), "x.com");
        assert_eq!(norm_site("x.com:8080"), "x.com");
        assert_eq!(norm_site("ünï.example"), "ünï.example", "no byte slicing");
        assert_eq!(app_label("notepad.exe"), "Notepad");
        assert_eq!(app_label("éa.exe"), "Éa");
    }

    #[test]
    fn the_row_shows_time_left_or_paused() {
        let now = SystemTime::now();
        let mut s = session(Mode::Block, &[], &[], now);
        assert_eq!(s.row(now), ("Write".into(), "25:00 left".into()));
        s.pause(now + mins(5));
        assert_eq!(s.row(now + mins(9)).1, "Paused · 20:00");
    }

    #[test]
    fn start_answers_parse() {
        let cats = vec![FocusCategory { name: "Deep Work".into(), apps: vec!["discord.exe".into()], sites: vec!["x.com".into()] }];
        let ask = |a: [&str; 3]| parse_start(&a.map(String::from), &cats, 25);
        assert_eq!(ask(["", "", ""]), Ok(Start { title: "Focus".into(), minutes: 25, filter: None, picks: vec![] }));
        let s = ask(["Essay", "50", "deep work"]).unwrap();
        assert_eq!((s.title.as_str(), s.minutes), ("Essay", 50));
        assert_eq!(s.filter, Some((Mode::Block, vec!["discord.exe".into()], vec!["x.com".into()])));
        assert_eq!(s.picks, ["cat:Deep Work"]);
        assert_eq!(ask(["", "1 hour 30 minutes", ""]).unwrap().minutes, 90);
        assert_eq!(ask(["", "1h", "Deep Work ALLOW"]).unwrap().minutes, 60);
        assert!(matches!(ask(["", "", "Deep Work allow"]).unwrap().filter, Some((Mode::Allow, ..))));
        assert_eq!(ask(["", "", "allow"]).unwrap().filter, Some((Mode::Allow, vec![], vec![])));
        assert!(ask(["", "", "nope"]).unwrap_err().contains("No category named nope"));
        assert_eq!(ask(["", "0", ""]).unwrap().minutes, 0, "0 is no limit");
        assert!(ask(["", "soon", ""]).is_err());
    }

    #[test]
    fn a_category_is_typed_or_imported() {
        let typed = parse_category(&["Social".into(), "Discord, slack.exe".into(), "https://www.reddit.com, x.com".into()]).unwrap();
        assert_eq!((typed.apps, typed.sites), (vec!["discord.exe".to_string(), "slack.exe".into()], vec!["reddit.com".to_string(), "x.com".into()]));
        assert!(parse_category(&[" ".into()]).is_err());
        let sample = r#"[
            {"name": "Social", "apps": [{"name": "Slack", "path": "/Applications/Slack.app"}, "Discord"], "websites": ["facebook.com", "https://www.x.com/home"]},
            {"name": "News", "apps": [], "websites": ["bbc.co.uk"]},
            {"apps": ["nameless"]}
        ]"#;
        let cats = import(sample).unwrap();
        assert_eq!(cats.len(), 2, "a category without a name is skipped");
        assert_eq!((cats[0].name.as_str(), cats[0].apps.clone(), cats[0].sites.clone()), ("Social", vec!["slack.exe".to_string(), "discord.exe".into()], vec!["facebook.com".to_string(), "x.com".into()]));
        assert!(import("{}").is_err() && import("nonsense").is_err() && import("[]").is_err());
    }

    #[test]
    fn categories_are_added_to_config_text_once() {
        let cats = import(r#"[{"name": "Social", "apps": ["discord"], "websites": ["x.com"]}]"#).unwrap();
        let (text, n) = add_categories("# mine\n[focus]\nsound = true\n", &cats).unwrap();
        assert_eq!(n, 1);
        assert!(text.starts_with("# mine"));
        let c = crate::config::parse(&text).unwrap();
        assert_eq!(c.focus_category, cats);
        let (again, n) = add_categories(&text, &cats).unwrap();
        assert_eq!((n, again), (0, text));
    }

    #[test]
    fn a_session_survives_a_restart_and_the_closed_apps_are_kept() {
        let path = crate::test_dir("focus-test.json");
        let now = SystemTime::now();
        let mut f = Focus::load(path.clone());
        assert!(f.session.is_none());
        f.set(Some(session(Mode::Block, &["notepad.exe"], &[], now)));
        f.closed_app("notepad.exe", r"C:\Windows\notepad.exe".into(), true, Instant::now());
        f.closed_app("notepad.exe", r"C:\Windows\notepad.exe".into(), true, Instant::now());
        let back = Focus::load(path.clone());
        assert_eq!(back.session, f.session);
        assert_eq!(back.session.as_ref().unwrap().closed, [r"C:\Windows\notepad.exe"], "once");
        assert!(!PathBuf::from(format!("{}.tmp", path.display())).exists());
        f.set(None);
        let back = Focus::load(path.clone());
        assert!(back.session.is_none() && back.preset.is_some(), "the settings stay for Toggle");
        let mut fresh = Focus { path: Some(path.clone()), ..Default::default() };
        fresh.set(None);
        assert!(!path.exists(), "nothing to keep, no file");
    }

    #[test]
    fn a_paused_session_survives_a_restart_still_paused() {
        let path = crate::test_dir("focus-paused-test.json");
        let now = SystemTime::now();
        for minutes in [25, 0] {
            let mut f = Focus::load(path.clone());
            let mut s = Session::new("Write", Mode::Block, &["notepad.exe".into()], &[], minutes, false, now);
            s.pause(now + mins(5));
            f.set(Some(s));
            let back = Focus::load(path.clone());
            let s = back.session.as_ref().unwrap();
            assert_eq!(Some(s), f.session.as_ref());
            assert!(!back.ticking() && s.paused_left == Some(if minutes == 0 { mins(5) } else { mins(20) }));
            assert!(!s.blocked_app("notepad.exe", now + mins(60)), "paused stays paused across the restart");
        }
        let _ = fs::remove_file(path);
    }

    #[test]
    fn toggle_starts_again_with_the_last_settings() {
        let path = crate::test_dir("focus-preset-test.json");
        let now = SystemTime::now();
        let mut f = Focus::load(path.clone());
        assert!(f.preset.is_none());
        f.set(Some(Session::new("Essay", Mode::Allow, &["Code.exe".into()], &["docs.rs".into()], 50, false, now)));
        f.set(None);
        let start = Focus::load(path.clone()).preset.unwrap().start();
        assert_eq!(start, Start { title: "Essay".into(), minutes: 50, filter: Some((Mode::Allow, vec!["code.exe".into()], vec!["docs.rs".into()])), picks: vec![] });
        let _ = fs::remove_file(path);
    }

    #[test]
    fn a_session_with_no_limit_never_ends_but_can_pause() {
        let now = SystemTime::now();
        let mut s = session(Mode::Block, &["notepad.exe"], &[], now);
        s = Session::new("Open", s.mode, &s.apps, &s.sites, 0, false, now);
        assert!(s.unlimited() && s.running() && s.until.is_none());
        let later = now + mins(60 * 24);
        assert!(s.running() && !s.expired(later) && s.blocked_app("notepad.exe", later));
        assert_eq!(s.row(now + mins(3)), ("Open".into(), "3:00".into()), "the time run, like a stopwatch");
        s.pause(now + mins(5));
        assert!(!s.running() && !s.blocked_app("notepad.exe", later), "paused: not blocking");
        assert_eq!(s.row(later).1, "Paused · 5:00", "a pause stops the clock");
        s.resume(now + mins(10));
        assert_eq!(s.elapsed(now + mins(12)), mins(7));
        assert!(s.blocked_app("notepad.exe", now + mins(12)));
        s.restart(now + mins(20));
        assert_eq!(s.elapsed(now + mins(21)), mins(1));
        assert_eq!(sites_message(Some(&s), 3)["mode"], "off", "nothing listed, nothing to filter");
    }

    #[test]
    fn snooze_is_one_of_its_four_lengths_and_anything_else_reads_as_3() {
        assert_eq!([1, 3, 5, 10].map(snooze_for), [1, 3, 5, 10]);
        assert_eq!((snooze_for(0), snooze_for(7)), (3, 3), "no Off: 0 (the old \"no snooze\") and unknown lengths are the default");
    }

    #[test]
    fn the_pill_shows_the_time_as_a_clock() {
        assert_eq!(pill_text(Duration::from_secs(23 * 60 + 10)), "23:10");
        assert_eq!(pill_text(Duration::from_secs(57)), "00:57", "two digits of minutes, so the pill keeps its width");
        assert_eq!(pill_text(Duration::from_secs(3723)), "1:02:03");
    }

    #[test]
    fn time_up_keeps_the_session_blocking_until_it_is_completed() {
        let now = SystemTime::now();
        let mut f = Focus { session: Some(session(Mode::Block, &["notepad.exe"], &["x.com"], now)), ..Default::default() };
        assert!(!f.time_up(now + mins(24)), "not yet");
        let late = now + mins(26);
        assert!(f.time_up(late), "the notice (and its sound) once");
        assert!(!f.time_up(late + mins(1)), "only once");
        let s = f.session.as_ref().expect("the session stays until Complete, Extend or the notice's close");
        assert!(s.expired(late) && f.ticking());
        assert!(s.blocked_app("notepad.exe", late) && s.blocked_site("x.com"));
        assert_eq!(sites_message(Some(s), 3)["mode"], "block");
        f.update(|s| s.extend(late));
        assert!(!f.time_up(late), "extended: running again");
        assert!(f.time_up(late + mins(6)), "and up again five minutes on");
    }

    #[test]
    fn the_site_filter_is_repeated_only_while_counting_down_and_every_15_seconds() {
        let t = Instant::now();
        let s15 = Duration::from_secs(15);
        assert!(!resend_due(false, None, t), "paused or no session: never");
        assert!(!resend_due(false, Some(t), t + s15 * 4));
        assert!(resend_due(true, None, t), "never pushed: now");
        assert!(!resend_due(true, Some(t), t + Duration::from_secs(14)));
        assert!(resend_due(true, Some(t), t + s15));
        assert!(resend_due(true, Some(t), t + Duration::from_secs(31)), "a late tick still catches up");
        let mut f = Focus { session: Some(session(Mode::Block, &[], &["x.com"], SystemTime::now())), ..Default::default() };
        assert!(f.push_due(t));
        f.pushed(t);
        assert!(!f.push_due(t + Duration::from_secs(1)) && f.push_due(t + s15));
        f.update(|s| s.pause(SystemTime::now()));
        assert!(!f.push_due(t + s15 * 9), "a paused session is not ticking");
    }

    #[test]
    fn only_a_missing_config_counts_as_empty() {
        use std::io::{Error, ErrorKind};
        assert_eq!(text_or_empty(Ok("a = 1".into())), Ok("a = 1".into()));
        assert_eq!(text_or_empty(Err(Error::from(ErrorKind::NotFound))), Ok(String::new()));
        for kind in [ErrorKind::InvalidData, ErrorKind::PermissionDenied, ErrorKind::Other] {
            assert!(text_or_empty(Err(Error::from(kind))).is_err(), "{kind:?}");
        }
        let path = crate::test_dir("atomic-test.toml");
        write_atomic(&path, "one").unwrap();
        write_atomic(&path, "two").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "two");
        assert!(!PathBuf::from(format!("{}.tmp", path.display())).exists());
        let _ = fs::remove_file(path);
    }

    #[test]
    fn durations_parse_in_every_form_the_form_offers() {
        for (s, want) in [
            ("90", Some(Some(90))),
            ("1h30", Some(Some(90))),
            ("1 hour 30 minutes", Some(Some(90))),
            ("50 min", Some(Some(50))),
            ("2 hours", Some(Some(120))),
            ("No limit", Some(None)),
            ("no limit", Some(None)),
            ("0", Some(None)),
            ("soon", None),
            ("5x", None),
            ("", None),
        ] {
            assert_eq!(parse_minutes(s), want, "{s}");
        }
        assert_eq!([25, 50, 60, 90, 0].map(minutes_label), DURATIONS, "the menu's presets");
        assert_eq!(DURATIONS.map(parse_minutes), [Some(Some(25)), Some(Some(50)), Some(Some(60)), Some(Some(90)), Some(None)], "and read back");
    }

    #[test]
    fn the_session_row_says_what_it_blocks() {
        let now = SystemTime::now();
        let ids = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let mut s = session(Mode::Block, &[], &[], now);
        assert_eq!(blocking_line(&s), "Blocking nothing");
        s.picks = ids(&["cat:Messaging", "cat:Social", "cat:Streaming"]);
        assert_eq!(blocking_line(&s), "Blocking 3 categories");
        s.picks = ids(&["app:discord.exe"]);
        assert_eq!(blocking_line(&s), "Blocking 1 app");
        s.picks = ids(&["cat:Social", "app:a.exe", "site:x.com", "site:y.com"]);
        assert_eq!(blocking_line(&s), "Blocking 1 category, 1 app, 2 websites");
        s.mode = Mode::Allow;
        s.picks = ids(&["cat:News", "cat:Travel"]);
        assert_eq!(blocking_line(&s), "Allowing 2 categories");
        let old = session(Mode::Block, &["notepad.exe"], &["x.com", "y.com"], now);
        assert_eq!(blocking_line(&old), "Blocking 1 app, 2 websites", "a session from before picks counts its lists");
    }

    #[test]
    fn built_in_categories_have_their_icons_and_a_user_category_of_the_same_name_wins() {
        let own = vec![
            FocusCategory { name: "Social".into(), apps: vec!["x.exe".into()], sites: vec![] },
            FocusCategory { name: "Work".into(), apps: vec![], sites: vec!["jira.com".into()] },
        ];
        let all = categories(&own);
        assert_eq!(all.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Messaging", "Social", "Streaming", "Travel", "News", "Shopping", "Gaming", "Development", "Productivity", "Browsing", "Other", "Work"]);
        assert_eq!((all[1].apps.clone(), all[1].sites.clone()), (vec!["x.exe".to_string()], vec![]), "the user's lists, not the built-in ones");
        assert_eq!(categories(&[])[0].apps, ["discord.exe", "slack.exe", "telegram.exe", "whatsapp.exe", "signal.exe"]);
        use crate::design::g;
        let icons: Vec<&str> = all.iter().map(|c| category_icon(&c.name)).collect();
        assert_eq!(icons, [g::MESSAGE_CIRCLE, g::USERS, g::CIRCLE_PLAY, g::PLANE, g::NEWSPAPER, g::SHOPPING_CART, g::GAMEPAD_2, g::CODE, g::NOTEBOOK_PEN, g::GLOBE, g::CIRCLE_HELP, g::LIST_CHECKS]);
    }

    #[test]
    fn extend_adds_five_minutes_running_or_paused() {
        let now = SystemTime::now();
        let mut s = session(Mode::Block, &[], &[], now);
        s.extend(now);
        assert_eq!(s.left(now), Duration::from_secs(25 * 60 + 300));
        s.pause(now);
        s.extend(now);
        assert_eq!(s.left(now), Duration::from_secs(25 * 60 + 600));
        let mut open = Session::new("Open", Mode::Block, &[], &[], 0, false, now);
        open.extend(now);
        assert_eq!((open.until, open.elapsed(now)), (None, Duration::ZERO), "no limit: nothing to extend");
    }

    #[test]
    fn tokens_are_picked_and_removed() {
        let mut p = Picks::of("");
        p.add("cat:Messaging");
        p.add("cat:Social");
        p.add("cat:Messaging");
        assert_eq!(p.0, ["cat:Messaging", "cat:Social"], "once each, in the order picked");
        let mut back = Picks::of(&p.value());
        assert_eq!(back, p, "the form value round-trips");
        back.remove("cat:Messaging");
        assert_eq!(back.0, ["cat:Social"]);
        assert_eq!((back.pop(), back.pop()), (Some("cat:Social".into()), None), "Backspace takes the last one");
        use crate::design::g;
        assert_eq!(pick_look("cat:Social"), (g::USERS, "Social".into()));
        assert_eq!(pick_look("app:discord.exe"), (g::APP, "Discord".into()));
        assert_eq!(pick_look("site:x.com"), (g::GLOBE, "x.com".into()));
    }

    #[test]
    fn picks_are_typed_resolved_and_shown_as_text() {
        let cats = categories(&[]);
        let ids = pick_ids("Messaging, steam.exe, https://www.Reddit.com/", &cats).unwrap();
        assert_eq!(ids, ["cat:Messaging", "app:steam.exe", "site:reddit.com"]);
        assert_eq!(picks_text(&ids), "Messaging, steam.exe, reddit.com");
        let (apps, sites) = resolve(&ids, &cats);
        assert!(apps.contains(&"discord.exe".to_string()) && apps.contains(&"steam.exe".to_string()));
        assert!(sites.contains(&"discord.com".to_string()) && sites.contains(&"reddit.com".to_string()));
        assert!(pick_ids("nope", &cats).unwrap_err().contains("No category named nope"));
        assert_eq!((typed_pick("x.com"), typed_pick("https://www.Reddit.com/")), (Some("site:x.com".into()), Some("site:reddit.com".into())));
        assert_eq!((typed_pick("reddit"), typed_pick("two words.com"), typed_pick("x.")), (None, None, None));
        assert_eq!((typed_pick("Steam.EXE"), typed_pick("battle.net.exe")), (Some("app:steam.exe".into()), Some("app:battle.net.exe".into())), "a program, never a website");
    }

    #[test]
    fn edit_starts_from_the_session_and_reads_back_as_it() {
        let cats = categories(&[]);
        let mut s = Session::new("Write", Mode::Allow, &[], &[], 50, false, SystemTime::now());
        s.picks = vec!["cat:Social".into(), "site:x.com".into()];
        let seed = edit_seed(&s);
        assert_eq!(seed, ["Write", "50", "Social, x.com allow"]);
        let back = parse_start(&seed, &cats, 25).unwrap();
        assert_eq!((back.title.as_str(), back.minutes, back.picks.clone()), ("Write", 50, s.picks.clone()));
        assert!(matches!(back.filter, Some((Mode::Allow, _, ref sites)) if sites.contains(&"x.com".to_string())));
        let old = Session::new("Old", Mode::Block, &["notepad.exe".into()], &["x.com".into()], 25, false, SystemTime::now());
        assert_eq!(edit_seed(&old)[2], "notepad.exe, x.com", "a session from before picks keeps its lists");
    }

    #[test]
    fn an_app_that_comes_straight_back_is_left_alone() {
        let mut f = Focus::default();
        let t = Instant::now();
        assert!(f.fresh("notepad.exe", t));
        f.closed_app("notepad.exe", String::new(), false, t);
        assert!(!f.fresh("notepad.exe", t + Duration::from_secs(1)));
        assert!(f.fresh("code.exe", t + Duration::from_secs(1)));
        assert!(f.fresh("notepad.exe", t + Duration::from_secs(4)));
        assert_eq!(f.last_closed().map(|l| l.0), Some("notepad.exe".into()));
    }
}
