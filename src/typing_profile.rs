//! Typing Profile: keybr.com's Profile page for Typing Practice (`typing.rs` holds the lessons).
//! One scrolling column of cards: all time and today's totals, accuracy streaks, where you stand
//! among keybr's users, every key's progress, the speed charts, the key histograms and heatmap
//! and the practice calendar. The numbers are plain functions up here; the cards come after.
//! Totals and the speed chart take every lesson, as keybr's do; the key charts only letters.

use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    sync::{Arc, OnceLock},
};

use gpui::{AnyElement, Bounds, Context, FontWeight, Hsla, KeyDownEvent, PaintQuad, PathBuilder, Pixels, Rgba, ScrollHandle, Window, canvas, div, hsla_to_rgba, point, prelude::*, relative, rgb_to_hsla, size};
use serde_json::{Value, json};

use crate::{
    Confirm, Launcher, Mode, Tone,
    calendar::{civil_from_days, days_from_civil, weekday},
    config::Typing,
    design::{FONT_MONO, Tint, Tokens, alpha, g, px, r, sp, ts},
    search::{Act, Icon, Item},
    typing::{self, Data, KeyStat, Lesson, Text},
    win::{self, Msg},
};

const AXIS_L: f32 = 58.;
const AXIS_R: f32 = 52.;
const CELL: f32 = 24.;
/// keybr's charts need this many points before they draw anything.
const MIN_DATA: usize = 5;

// ---- the numbers -------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Metric {
    max: f64,
    avg: f64,
}

/// keybr's `makeSummaryStats`: lessons, time, and the top and average of speed (cpm) and
/// accuracy (0..1).
#[derive(Clone, Debug, Default, PartialEq)]
struct Summary {
    count: usize,
    time: f64,
    speed: Metric,
    accuracy: Metric,
}

fn summary<'a>(lessons: impl IntoIterator<Item = &'a Lesson>) -> Summary {
    let mut s = Summary::default();
    for l in lessons {
        s.count += 1;
        s.time += l.time;
        s.speed.max = s.speed.max.max(l.cpm());
        s.speed.avg += l.cpm();
        s.accuracy.max = s.accuracy.max.max(l.accuracy());
        s.accuracy.avg += l.accuracy();
    }
    if s.count > 0 {
        s.speed.avg /= s.count as f64;
        s.accuracy.avg /= s.count as f64;
    }
    s
}

/// "1:05:09": hours, minutes and seconds of typing.
fn duration(ms: f64) -> String {
    let s = (ms / 1000.) as u64;
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

fn percent(x: f64) -> String {
    format!("{:.2}%", x * 100.)
}

/// A lesson's local day number (days since 1970-01-01).
fn local_day(at: u64) -> i64 {
    let s = win::local_time_of(at);
    let n = |r: std::ops::Range<usize>| s.get(r).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
    days_from_civil(n(0..4), n(5..7), n(8..10))
}

/// Typing time in ms per day.
fn day_times(lessons: &[Lesson], days: &[i64]) -> BTreeMap<i64, f64> {
    let mut out = BTreeMap::new();
    for (l, d) in lessons.iter().zip(days) {
        *out.entry(*d).or_insert(0.) += l.time;
    }
    out
}

/// A longest run of lessons (their indices) at an accuracy level.
#[derive(Clone, Debug, PartialEq)]
struct Streak {
    level: f64,
    lessons: Vec<usize>,
}

struct Level {
    level: f64,
    run: Vec<usize>,
}

/// keybr's `MutableStreakList.append` for one lesson, level by level: a run at a level is kept
/// in the next looser one until that one ends, and a finished run goes to `accept`. `k` counts
/// from the loosest level (0) to the strictest; beyond it there is nothing, so false.
fn streak_append(ls: &mut [Level], k: usize, lesson: usize, accuracy: f64, accept: &mut dyn FnMut(f64, Vec<usize>)) -> bool {
    if k == ls.len() {
        return false;
    }
    let started = ls[k].run.len() > ls.get(k + 1).map_or(0, |n| n.run.len());
    if streak_append(ls, k + 1, lesson, accuracy, accept) {
        if started {
            ls[k].run.push(lesson);
        }
        return true;
    }
    if k + 1 < ls.len() {
        let stricter = std::mem::take(&mut ls[k + 1].run);
        if !started {
            ls[k].run.extend(stricter);
        }
    }
    if accuracy >= ls[k].level - 1e-9 {
        ls[k].run.push(lesson);
        return true;
    }
    if started && !ls[k].run.is_empty() {
        accept(ls[k].level, ls[k].run.clone());
    }
    false
}

fn streak_end(ls: &[Level], k: usize, accept: &mut dyn FnMut(f64, Vec<usize>)) {
    if k + 1 < ls.len() {
        streak_end(ls, k + 1, accept);
    }
    if !ls[k].run.is_empty() {
        accept(ls[k].level, ls[k].run.clone());
    }
}

/// keybr's accuracy streaks (`MutableStreakList.findLongest`): the longest unbroken runs of
/// lessons at 100%, 97% and 95% accuracy, the latest of equals; a level without one is left out.
fn longest_streaks(lessons: &[Lesson]) -> Vec<Streak> {
    let mut found: Vec<Streak> = [1., 0.97, 0.95].map(|level| Streak { level, lessons: vec![] }).into();
    let mut accept = |level: f64, run: Vec<usize>| {
        for c in found.iter_mut() {
            if level >= c.level && run.len() >= c.lessons.len() {
                c.lessons = run;
                break;
            }
        }
    };
    let mut ls: Vec<Level> = [0., 0.95, 0.97, 1.].map(|level| Level { level, run: vec![] }).into();
    for (i, l) in lessons.iter().enumerate() {
        streak_append(&mut ls, 0, i, l.accuracy(), &mut accept);
    }
    streak_end(&ls, 0, &mut accept);
    found.retain(|s| !s.lessons.is_empty());
    found
}

/// keybr's histogram of every user's speed (per cpm) or accuracy (per 0.1%): its density and
/// running total.
struct Dist {
    pmf: Vec<f64>,
    cdf: Vec<f64>,
}

impl Dist {
    fn new(samples: &[f64]) -> Self {
        let total: f64 = samples.iter().sum();
        let mut run = 0.;
        Self { pmf: samples.iter().map(|s| s / total).collect(), cdf: samples.iter().map(|s| { run += s / total; run }).collect() }
    }

    fn last(&self) -> f64 {
        (self.pmf.len() - 1) as f64
    }

    /// The share of users below this index.
    fn cdf(&self, index: f64) -> f64 {
        let i = index.round();
        if i < 0. {
            0.
        } else if i > self.last() {
            1.
        } else {
            self.cdf[i as usize]
        }
    }

    /// A share in 0..1 as an index.
    fn scale(&self, x: f64) -> f64 {
        (x * self.last()).round().clamp(0., self.last())
    }

    fn unscale(&self, index: f64) -> f64 {
        index.round().clamp(0., self.last()) / self.last()
    }
}

/// keybr's `smooth`: each value the mean of its neighbours `wnd` either side.
fn smooth_window(data: &[f64], wnd: usize) -> Vec<f64> {
    (0..data.len())
        .map(|i| {
            let (a, b) = (i.saturating_sub(wnd), (i + wnd + 1).min(data.len()));
            data[a..b].iter().sum::<f64>() / (b - a) as f64
        })
        .collect()
}

/// keybr's `bucketize`: every run of `data.len() / buckets` values replaced by its mean.
fn bucketize(data: &[f64], buckets: usize) -> Vec<f64> {
    let mut out = data.to_vec();
    let size = data.len() as f64 / buckets as f64;
    for i in 0..buckets {
        let (a, b) = ((i as f64 * size).floor() as usize, ((i + 1) as f64 * size).floor() as usize);
        if b > a {
            let mean = data[a..b].iter().sum::<f64>() / (b - a) as f64;
            out[a..b].fill(mean);
        }
    }
    out
}

fn speed_dist() -> &'static Dist {
    static D: OnceLock<Dist> = OnceLock::new();
    D.get_or_init(|| {
        let raw: Vec<f64> = serde_json::from_str(include_str!("../assets/typing-dist-speed.json")).unwrap_or_else(|_| vec![1.]);
        Dist::new(&bucketize(&smooth_window(&smooth_window(&smooth_window(&raw, 5), 5), 5), 150))
    })
}

fn accuracy_dist() -> &'static Dist {
    static D: OnceLock<Dist> = OnceLock::new();
    D.get_or_init(|| {
        let raw: Vec<f64> = serde_json::from_str(include_str!("../assets/typing-dist-accuracy.json")).unwrap_or_else(|_| vec![1.]);
        Dist::new(&smooth_window(&smooth_window(&smooth_window(&raw, 5), 5), 5))
    })
}

/// keybr's chart smoothing: an exponential filter, the weight of a new value 1 at smoothness 0
/// and 1/1000 at 1.
fn smooth_series(values: &[f64], smoothness: f64) -> Vec<f64> {
    let a = 1. / 10f64.powf(smoothness * 3.);
    let mut out: Vec<f64> = Vec::with_capacity(values.len());
    for &v in values {
        out.push(out.last().map_or(v, |p| a * v + (1. - a) * p));
    }
    out
}

/// The straight line `(intercept, slope)` through the points; None for fewer than two x values.
fn regression(points: &[(f64, f64)]) -> Option<(f64, f64)> {
    let n = points.len() as f64;
    let (mx, my) = (points.iter().map(|p| p.0).sum::<f64>() / n, points.iter().map(|p| p.1).sum::<f64>() / n);
    let (s1, s2) = points.iter().fold((0., 0.), |(a, b), p| (a + (p.0 - mx) * (p.1 - my), b + (p.0 - mx) * (p.0 - mx)));
    (s2 > 0.).then(|| (my - s1 / s2 * mx, s1 / s2))
}

/// An axis range widened to whole `step`s (keybr's `Range.round`), never empty.
fn nice(lo: f64, hi: f64, step: f64) -> (f64, f64) {
    let (lo, hi) = ((lo / step).floor() * step, (hi / step).ceil() * step);
    if hi > lo { (lo, hi) } else { (lo, lo + step) }
}

/// Five evenly spaced values from `hi` down to `lo`, the labels of a vertical axis.
fn ticks(lo: f64, hi: f64) -> [f64; 5] {
    std::array::from_fn(|i| hi - (hi - lo) * i as f64 / 4.)
}

/// Milliseconds per key as characters per minute.
fn cpm_of(ms: f64) -> f64 {
    60000. / ms
}

/// Each letter's hits, misses and miss/hit ratio (0 where a key has no misses).
fn key_usage(keys: &HashMap<char, KeyStat>, letters: &[char]) -> [Vec<f64>; 3] {
    let hits: Vec<f64> = letters.iter().map(|c| keys.get(c).map_or(0., |k| k.hits as f64)).collect();
    let misses: Vec<f64> = letters.iter().map(|c| keys.get(c).map_or(0., |k| k.misses as f64)).collect();
    let ratio = hits.iter().zip(&misses).map(|(h, m)| if *h > 0. && *m > 0. { m / h } else { 0. }).collect();
    [hits, misses, ratio]
}

/// The share of the daily goal a day's typing time makes up (every practised day counts in full
/// without a goal).
fn effort(ms: f64, goal_minutes: u32) -> f64 {
    if goal_minutes > 0 { ms / 60000. / goal_minutes as f64 } else { 1. }
}

/// keybr fades its colour by the effort; a day with any practice stays visible.
fn shade(effort: f64) -> f32 {
    0.15 + 0.7 * effort.clamp(0., 1.) as f32
}

/// One calendar month: 6 weeks of 7 days, Monday first, each day `(day of month, typing ms)`.
struct Month {
    year: i64,
    month: i64,
    cells: Vec<Option<(u8, Option<f64>)>>,
}

/// The months with lessons (and this one), oldest first.
fn months(days: &BTreeMap<i64, f64>, today: i64) -> Vec<Month> {
    let mut keys: Vec<(i64, i64)> = days.keys().chain([&today]).map(|d| civil_from_days(*d)).map(|(y, m, _)| (y, m)).collect();
    keys.sort();
    keys.dedup();
    keys.into_iter()
        .map(|(year, month)| {
            let first = days_from_civil(year, month, 1);
            let next = days_from_civil(year + i64::from(month == 12), month % 12 + 1, 1);
            let lead = weekday(first) as usize;
            let cells = (0..42).map(|i| (lead..lead + (next - first) as usize).contains(&i).then(|| ((i - lead + 1) as u8, days.get(&(first + (i - lead) as i64)).copied()))).collect();
            Month { year, month, cells }
        })
        .collect()
}

/// "2025-07-26T06:17:16.000Z", keybr's time stamps.
fn iso(at: u64) -> String {
    let (y, m, d) = civil_from_days((at / 86400) as i64);
    let s = at % 86400;
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.000Z", s / 3600, s / 60 % 60, s % 60)
}

/// keybr's export (Profile → Download Data): `typing::import_keybr` reads it back.
fn export_keybr(lessons: &[Lesson]) -> String {
    let results: Vec<Value> = lessons
        .iter()
        .map(|l| {
            let text = match l.text {
                Text::Generated => "generated",
                Text::Natural => "natural",
                Text::Numbers => "numbers",
                Text::Code => "code",
            };
            let histogram: Vec<Value> = l.histogram.iter().map(|s| json!({"codePoint": s.c as u32, "hitCount": s.hits, "missCount": s.misses, "timeToType": s.ms})).collect();
            json!({"layout": "en-us", "textType": text, "timeStamp": iso(l.at), "length": l.length, "time": l.time, "errors": l.errors, "speed": l.cpm(), "histogram": histogram})
        })
        .collect();
    serde_json::to_string(&results).unwrap_or_else(|_| "[]".into())
}

/// Everything the page shows, worked out when it opens.
struct Stats {
    lessons: Vec<Lesson>,
    keys: HashMap<char, KeyStat>,
    all: Summary,
    today: Summary,
    streaks: Vec<Streak>,
    /// Each letter's time to type in every lesson, NaN where it was not typed.
    ms: Arc<HashMap<char, Vec<f32>>>,
    days: BTreeMap<i64, f64>,
    today_day: i64,
}

impl Stats {
    fn new(data: Data, today_day: i64, day_of: impl Fn(u64) -> i64) -> Self {
        let keys = data.key_stats();
        let n = data.lessons.len();
        let ms = keys
            .iter()
            .map(|(&c, k)| {
                let mut row = vec![f32::NAN; n];
                for s in &k.samples {
                    row[s.lesson] = s.ms as f32;
                }
                (c, row)
            })
            .collect();
        let days: Vec<i64> = data.lessons.iter().map(|l| day_of(l.at)).collect();
        let today = summary(data.lessons.iter().zip(&days).filter(|(_, d)| **d == today_day).map(|(l, _)| l));
        Self { all: summary(&data.lessons), today, streaks: longest_streaks(&data.lessons), ms: Arc::new(ms), days: day_times(&data.lessons, &days), today_day, keys, lessons: data.lessons }
    }
}

/// The page's own state: what it shows, and how.
pub struct ProfileState {
    stats: Option<Stats>,
    /// The key under Key Typing Speed.
    key: char,
    /// Relative Accuracy instead of Relative Typing Speed.
    accuracy: bool,
    /// Top instead of average.
    top: bool,
    /// Chart smoothness in tenths.
    smooth: u8,
    scroll: ScrollHandle,
}

impl Default for ProfileState {
    fn default() -> Self {
        Self { stats: None, key: 'e', accuracy: false, top: false, smooth: 5, scroll: ScrollHandle::new() }
    }
}

impl ProfileState {
    /// Tab: the next of Speed average, Speed top, Accuracy average, Accuracy top.
    fn cycle(&mut self, by: i32) {
        let i = (usize::from(self.accuracy) * 2 + usize::from(self.top)) as i32;
        let i = (i + by).rem_euclid(4);
        (self.accuracy, self.top) = (i >= 2, i % 2 == 1);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ProfileAct {
    Reload,
    /// Merge a keybr export (a file the user picks) into the lessons.
    Import,
    /// Write the lessons as a keybr export in Downloads.
    Download,
    Reset,
    /// Relative Typing Speed or Relative Accuracy.
    Chart,
    /// Average or top.
    Period,
    /// Smoothness a step up or down.
    Smooth(i8),
}

impl ProfileAct {
    pub fn label(self) -> &'static str {
        match self {
            ProfileAct::Reload => "Reload Statistics",
            ProfileAct::Import => "Import keybr Data…",
            ProfileAct::Download => "Download Data",
            ProfileAct::Reset => "Reset Statistics",
            ProfileAct::Chart => "Switch Speed and Accuracy",
            ProfileAct::Period => "Switch Average and Top",
            ProfileAct::Smooth(_) => "Change Smoothness",
        }
    }
}

/// The path of a keybr export picked in a Windows file dialog; None when it was cancelled.
fn pick_file() -> Option<PathBuf> {
    use windows::{
        Win32::{
            System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree},
            UI::Shell::{Common::COMDLG_FILTERSPEC, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH},
        },
        core::w,
    };
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let filter = [COMDLG_FILTERSPEC { pszName: w!("keybr export (*.json)"), pszSpec: w!("*.json") }];
        dialog.SetFileTypes(&filter).ok()?;
        dialog.SetTitle(w!("Import keybr Data")).ok()?;
        dialog.SetOptions(FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST).ok()?;
        dialog.Show(None).ok()?;
        let name = dialog.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = name.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(name.0 as _));
        path
    }
}

/// Reads the export, merges it into the saved lessons and saves them: how many were new.
fn import_file(path: &std::path::Path) -> Result<usize, String> {
    let json = std::fs::read_to_string(path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    let lessons = typing::import_keybr(&json)?;
    let mut data = typing::load();
    let added = typing::merge(&mut data, lessons);
    typing::save(&data)?;
    Ok(added)
}

// ---- the window --------------------------------------------------------------------------

impl Launcher {
    /// Opens the page on the saved lessons.
    pub fn profile_open(&mut self, cx: &mut Context<Self>) {
        self.profile_reload();
        self.profile.scroll.set_offset(point(gpui::px(0.), gpui::px(0.)));
        self.set_mode(Mode::TypingProfile, cx);
    }

    /// Reads the lessons again. Practice keeps its own copy until it is opened again: dropping it
    /// makes it read what is saved.
    fn profile_reload(&mut self) {
        self.typing = Default::default();
        self.profile.stats = Some(Stats::new(typing::load(), win::local_now().0, local_day));
        let order = typing::letter_order(self.cfg.typing.keyboard_order);
        if !order.contains(&self.profile.key) {
            self.profile.key = order[0];
        }
    }

    /// The window's root holds the keys, as in Practice: this page has no text box.
    pub fn profile_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == Mode::TypingProfile && self.panel.is_none() && self.menu.is_none() && !self.form_focus.is_focused(window) {
            window.focus(&self.form_focus, cx);
        }
    }

    /// The root's key context: the arrow keys scroll and pick keys, except while Ctrl+K or a
    /// confirm shows, when they move through its rows.
    pub fn profile_context(&self) -> &'static str {
        if self.panel.is_some() || self.confirm.is_some() { "ProfilePanel" } else { "TypingProfile" }
    }

    pub fn profile_rows(&self) -> Vec<Item> {
        let p = &self.profile;
        let n = p.stats.as_ref().map_or(0, |s| s.lessons.len());
        let mut it = Item::new("Typing Profile", format!("{n} lessons"), Icon::Vector(g::GAUGE), Act::TypingProfile(ProfileAct::Reload));
        let chart = if p.accuracy { "Show Relative Typing Speed" } else { "Show Relative Accuracy" };
        let period = if p.top { "Compare Average Speed and Accuracy" } else { "Compare Top Speed and Accuracy" };
        // The first entry is Enter's (the footer and Ctrl+K lead with it).
        it.extra = vec![
            (ProfileAct::Reload.label().into(), Act::TypingProfile(ProfileAct::Reload)),
            (ProfileAct::Import.label().into(), Act::TypingProfile(ProfileAct::Import)),
            (ProfileAct::Download.label().into(), Act::TypingProfile(ProfileAct::Download)),
            (chart.into(), Act::TypingProfile(ProfileAct::Chart)),
            (period.into(), Act::TypingProfile(ProfileAct::Period)),
            ("Smoother Charts".into(), Act::TypingProfile(ProfileAct::Smooth(1))),
            ("Less Smooth Charts".into(), Act::TypingProfile(ProfileAct::Smooth(-1))),
            (ProfileAct::Reset.label().into(), Act::TypingProfile(ProfileAct::Reset)),
        ];
        vec![it]
    }

    /// Changes what the page shows, and the Ctrl+K rows that name it.
    fn profile_set(&mut self, f: impl FnOnce(&mut ProfileState), cx: &mut Context<Self>) {
        f(&mut self.profile);
        self.refresh(cx);
        cx.notify();
    }

    /// The selected key `by` places along, wrapping.
    fn profile_step_key(&mut self, by: i32, cx: &mut Context<Self>) {
        let order = typing::letter_order(self.cfg.typing.keyboard_order);
        let at = order.iter().position(|c| *c == self.profile.key).unwrap_or(0) as i32;
        let key = order[(at + by).rem_euclid(order.len() as i32) as usize];
        self.profile_set(|p| p.key = key, cx);
    }

    fn profile_scroll(&self, to: impl FnOnce(f32, f32, f32) -> f32) {
        let s = &self.profile.scroll;
        let (y, max, page) = (f32::from(s.offset().y), f32::from(s.max_offset().y), f32::from(s.bounds().size.height));
        s.set_offset(point(gpui::px(0.), gpui::px(to(y, max, page).clamp(-max, 0.))));
    }

    /// Arrow keys, Tab, Page Up and Down, Home and End; the bindings in `main.rs` have the rest.
    pub fn profile_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        if self.mode != Mode::TypingProfile || self.panel.is_some() || self.menu.is_some() || self.confirm.is_some() {
            return;
        }
        let k = &ev.keystroke;
        if k.modifiers.control || k.modifiers.alt || k.modifiers.platform {
            return;
        }
        let by = if k.modifiers.shift { -1 } else { 1 };
        match k.key.as_str() {
            "left" => self.profile_step_key(-1, cx),
            "right" => self.profile_step_key(1, cx),
            "tab" => self.profile_set(|p| p.cycle(by), cx),
            "up" => self.profile_scroll(|y, _, _| y + 60.),
            "down" => self.profile_scroll(|y, _, _| y - 60.),
            "pageup" => self.profile_scroll(|y, _, page| y + page - 40.),
            "pagedown" => self.profile_scroll(|y, _, page| y - page + 40.),
            "home" => self.profile_scroll(|_, _, _| 0.),
            "end" => self.profile_scroll(|_, max, _| -max),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub fn profile_act(&mut self, a: ProfileAct, cx: &mut Context<Self>) {
        match a {
            ProfileAct::Reload => self.profile_reload(),
            ProfileAct::Chart => self.profile.accuracy = !self.profile.accuracy,
            ProfileAct::Period => self.profile.top = !self.profile.top,
            ProfileAct::Smooth(by) => self.profile.smooth = (i16::from(self.profile.smooth) + i16::from(by)).clamp(0, 10) as u8,
            ProfileAct::Import => return self.profile_import(cx),
            ProfileAct::Download => {
                self.status = Some(self.profile_download());
            }
            ProfileAct::Reset => {
                let then = |this: &mut Launcher, cx: &mut Context<Launcher>| {
                    this.status = Some(match typing::save(&Data::default()) {
                        Ok(()) => (Tone::Ok, "Reset typing statistics".into()),
                        Err(e) => (Tone::Error, e),
                    });
                    this.profile_reload();
                    this.refresh(cx);
                };
                let message = "Every lesson result and key speed is deleted. Download Data first to keep a copy.".into();
                self.confirm = Some(Confirm { run: 0, id: 0, title: "Reset Typing Statistics?".into(), message, primary: "Reset".into(), danger: true, then: Some(Box::new(then)) });
                self.selected = 0;
                return self.refresh(cx);
            }
        }
        self.refresh(cx);
        cx.notify();
    }

    /// Writes the lessons to Downloads as a keybr export.
    fn profile_download(&self) -> (Tone, String) {
        let Some(s) = &self.profile.stats else { return (Tone::Error, "No statistics yet".into()) };
        let Ok(home) = std::env::var("USERPROFILE") else { return (Tone::Error, "Couldn't find your Downloads folder".into()) };
        let name = format!("typing-data-{}.json", win::local_time_of(typing_now()).chars().take(10).collect::<String>());
        let path = PathBuf::from(home).join("Downloads").join(&name);
        match std::fs::write(&path, export_keybr(&s.lessons)) {
            Ok(()) => (Tone::Ok, format!("Saved {} lessons to Downloads\\{name}", s.lessons.len())),
            Err(e) => (Tone::Error, format!("Could not save {name}: {e}")),
        }
    }

    /// Asks for a keybr export in a file dialog (on its own thread; the launcher closes behind
    /// it, as it does when it loses focus) and merges it into the lessons.
    fn profile_import(&mut self, cx: &mut Context<Self>) {
        let (tx, rx) = futures::channel::oneshot::channel();
        std::thread::spawn(move || {
            let done = std::panic::catch_unwind(|| pick_file().map(|p| import_file(&p))).unwrap_or_else(|_| Some(Err("the import failed".into())));
            let _ = tx.send(done);
        });
        cx.spawn(async move |this, cx| {
            let Ok(Some(done)) = rx.await else { return };
            _ = this.update(cx, |this, cx| {
                let (tone, text) = match done {
                    Ok(n) => (Tone::Ok, format!("Imported {n} lessons")),
                    Err(e) => (Tone::Error, format!("Import: {e}")),
                };
                this.profile_reload();
                if this.visible {
                    this.status = Some((tone, text));
                } else {
                    this.say(if tone == Tone::Ok { Msg::done(text) } else { Msg::error(text) });
                }
                this.refresh(cx);
                cx.notify();
            });
        })
        .detach();
    }
}

fn typing_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

// ---- drawing -----------------------------------------------------------------------------

fn card(t: &Tokens) -> gpui::Div {
    div().flex_none().w_full().mb(px(12.)).p(px(16.)).rounded(px(r::LG)).bg(t.surface).flex().flex_col().gap(px(8.))
}

fn card_title(title: &str, t: &Tokens) -> gpui::Div {
    div().text_size(px(ts::HEADING)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(title.to_string())
}

fn muted(text: impl Into<gpui::SharedString>, t: &Tokens) -> gpui::Div {
    div().text_size(px(ts::SMALL)).text_color(t.text_muted).child(text.into())
}

fn dot(color: Hsla) -> gpui::Div {
    div().size(px(8.)).flex_none().rounded_full().bg(color)
}

/// "Name: value", the value in `text`.
fn name_value(name: &str, value: String, t: &Tokens) -> gpui::Div {
    div().flex().flex_none().gap(px(sp::S4)).whitespace_nowrap().text_size(px(ts::BODY_SM)).child(div().text_color(t.text_muted).child(format!("{name}:"))).child(div().text_color(t.text).font_weight(FontWeight::MEDIUM).child(value))
}

/// A legend entry: a coloured dot and what it marks.
fn legend(color: Hsla, what: &str, t: &Tokens) -> gpui::Div {
    div().flex().items_center().gap(px(6.)).child(dot(color)).child(muted(what.to_string(), t))
}

/// slow (red) to fast (green) by speed against the target, mixed in RGB, as Practice's keys.
fn confidence_rgb(c: f64, slow: Rgba, fast: Rgba) -> Rgba {
    let k = c.clamp(0., 1.) as f32;
    let mix = |x: f32, y: f32| x + (y - x) * k;
    Rgba::new(mix(slow.red, fast.red), mix(slow.green, fast.green), mix(slow.blue, fast.blue), 1.)
}

fn slow_fast(t: &Tokens) -> (Rgba, Rgba) {
    (hsla_to_rgba(t.danger), hsla_to_rgba(Tint::Web.hue(t)))
}

/// A 1 px line over `len` px, `at` px from the left or top.
fn rule(window: &mut Window, b: Bounds<Pixels>, horizontal: bool, at: f32, color: Hsla) {
    let one = gpui::px(1.);
    let rect = if horizontal { Bounds::new(point(b.left(), b.top() + gpui::px(at)), size(b.size.width, one)) } else { Bounds::new(point(b.left() + gpui::px(at), b.top()), size(one, b.size.height)) };
    window.paint_quad(PaintQuad::new(rect).background(color));
}

fn disc(window: &mut Window, x: Pixels, y: Pixels, d: f32, color: Hsla) {
    let d = gpui::px(d);
    window.paint_quad(PaintQuad::new(Bounds::centered_at(point(x, y), size(d, d))).corner_radii(d / 2.).background(color));
}

fn stroke(window: &mut Window, a: (Pixels, Pixels), z: (Pixels, Pixels), width: f32, color: Hsla) {
    let mut path = PathBuilder::stroke(gpui::px(width));
    path.move_to(point(a.0, a.1));
    path.line_to(point(z.0, z.1));
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

/// The labels of a vertical axis, top to bottom, each centred on its grid line.
fn axis(labels: Vec<String>, h: f32, right: bool, t: &Tokens) -> AnyElement {
    div()
        .absolute()
        .top(px(-7.))
        .left(px(0.))
        .right(px(0.))
        .h(px(h + 14.))
        .flex()
        .flex_col()
        .justify_between()
        .text_size(px(ts::CAPTION))
        .text_color(t.text_faint)
        .children(labels.into_iter().map(|l| {
            let row = div().h(px(14.)).flex().items_center().whitespace_nowrap();
            if right { row.pl(px(6.)).child(l) } else { row.justify_end().pr(px(6.)).child(l) }
        }))
        .into_any_element()
}

/// The labels of a horizontal axis, spread evenly.
fn spread(labels: Vec<String>, t: &Tokens) -> AnyElement {
    div().flex().justify_between().text_size(px(ts::CAPTION)).text_color(t.text_faint).children(labels).into_any_element()
}

/// A plot `h` tall with its axes: left and right label columns and a row under it.
fn frame(h: f32, plot: impl IntoElement, empty: bool, left: Vec<String>, right: Vec<String>, bottom: AnyElement, t: &Tokens) -> gpui::Div {
    let side = |w: f32, labels: Vec<String>, right: bool| div().w(px(w)).h(px(h)).flex_none().relative().child(axis(labels, h, right, t));
    let area = div()
        .flex_1()
        .min_w_0()
        .h(px(h))
        .relative()
        .child(plot)
        .when(empty, |d| d.child(div().absolute().top(px(0.)).bottom(px(0.)).left(px(0.)).right(px(0.)).flex().items_center().justify_center().text_size(px(ts::BODY_SM)).text_color(t.text_muted).child("Not enough data yet")));
    div()
        .w_full()
        .flex()
        .flex_col()
        .child(div().flex().my(px(8.)).child(side(AXIS_L, left, false)).child(area).child(side(AXIS_R, right, true)))
        .child(div().flex().child(div().w(px(AXIS_L)).flex_none()).child(div().flex_1().min_w_0().child(bottom)).child(div().w(px(AXIS_R)).flex_none()))
}

/// One series of a line chart.
struct Line {
    /// (x, y) in data units.
    points: Vec<(f64, f64)>,
    /// The y range that fills the plot.
    y: (f64, f64),
    color: Hsla,
    /// A straight trend line through it.
    trend: bool,
}

/// keybr's scatter plots: dots with grid lines, a trend line, and a horizontal target line at `target`
/// (in the first series' units).
fn scatter(lines: Vec<Line>, x: (f64, f64), target: Option<(f64, Hsla)>, t: &Tokens) -> impl IntoElement {
    let (grid, edge) = (t.hairline, t.border);
    canvas(
        |_, _, _| {},
        move |b: Bounds<Pixels>, (), window, _| {
            let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
            for i in 0..5 {
                rule(window, b, true, (h - 1.) * i as f32 / 4., grid);
                rule(window, b, false, (w - 1.) * i as f32 / 4., grid);
            }
            rule(window, b, true, h - 1., edge);
            rule(window, b, false, 0., edge);
            let px_of = |v: f64| b.left() + gpui::px(if x.1 > x.0 { ((v - x.0) / (x.1 - x.0)) as f32 * w } else { w / 2. });
            for (k, line) in lines.iter().enumerate() {
                let py_of = |v: f64| b.top() + gpui::px(h - ((v - line.y.0) / (line.y.1 - line.y.0)) as f32 * h);
                let d = (w / line.points.len().max(1) as f32).clamp(3., 8.);
                for &(vx, vy) in &line.points {
                    disc(window, px_of(vx), py_of(vy), d, alpha(line.color, 0.55));
                }
                if let Some((a, c)) = line.trend.then(|| regression(&line.points)).flatten() {
                    let clamp = |y: f64| y.clamp(line.y.0, line.y.1);
                    stroke(window, (px_of(x.0), py_of(clamp(a + c * x.0))), (px_of(x.1), py_of(clamp(a + c * x.1))), 2., line.color);
                }
                if let Some((v, color)) = target.filter(|_| k == 0) {
                    rule(window, b, true, (h - ((v - line.y.0) / (line.y.1 - line.y.0)) as f32 * h).clamp(0., h - 1.), color);
                }
            }
        },
    )
    .size_full()
}

/// Bars on the key slots of `n` keys: each value over `max`, `margin` px off each side of a slot.
fn key_bars(values: Vec<f64>, max: f64, color: Hsla, t: &Tokens) -> impl IntoElement {
    let (grid, edge) = (t.hairline, t.border);
    canvas(
        |_, _, _| {},
        move |b: Bounds<Pixels>, (), window, _| {
            let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
            for i in 1..4 {
                rule(window, b, true, (h - 1.) * i as f32 / 4., grid);
            }
            let slot = w / values.len().max(1) as f32;
            for (i, v) in values.iter().enumerate().filter(|(_, v)| **v > 0.) {
                let bar = (*v / max).clamp(0., 1.) as f32 * h;
                let rect = Bounds::new(point(b.left() + gpui::px(i as f32 * slot + 3.), b.top() + gpui::px(h - bar)), size(gpui::px((slot - 6.).max(1.)), gpui::px(bar)));
                window.paint_quad(PaintQuad::new(rect).background(color));
            }
            rule(window, b, true, h - 1., edge);
            rule(window, b, false, 0., edge);
        },
    )
    .size_full()
}

/// The letters under a key chart, one to a slot.
fn key_labels(letters: &[char], t: &Tokens) -> gpui::Div {
    div().size_full().flex().font_family(FONT_MONO).text_size(px(ts::CAPTION)).text_color(t.text_muted).children(letters.iter().map(|c| div().flex_1().flex().items_center().justify_center().child(c.to_ascii_uppercase().to_string())))
}

/// A half disc of radius `r` on `(x, y)`, from angle `from` to `to` degrees (y down).
fn half_disc(window: &mut Window, x: f32, y: f32, r: f32, from: f32, color: Hsla) {
    let mut path = PathBuilder::fill();
    for i in 0..=24 {
        let a = (from + 180. * i as f32 / 24.).to_radians();
        let p = point(gpui::px(x + r * a.cos()), gpui::px(y + r * a.sin()));
        if i == 0 { path.move_to(p) } else { path.line_to(p) }
    }
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

/// Each value's share between the smallest and largest, as keybr's heatmap sizes its spots.
fn spot_sizes(values: &[f64]) -> Vec<f32> {
    let used: Vec<f64> = values.iter().copied().filter(|v| *v > 0.).collect();
    let (lo, hi) = (used.iter().copied().fold(f64::MAX, f64::min), used.iter().copied().fold(0., f64::max));
    values.iter().map(|v| if *v <= 0. { 0. } else if hi > lo { ((v - lo) / (hi - lo)) as f32 } else { 0.5 }).collect()
}

/// A US keyboard's letter keys with a spot on each: hits on its top left half, misses on the
/// bottom right. ponytail: letters only, with no number, punctuation or space keys; keybr draws
/// its whole layout. Add a key list for the other keys if they should show.
fn heatmap(keys: &HashMap<char, KeyStat>, t: &Tokens) -> impl IntoElement {
    const UNIT: f32 = 52.;
    let rows = [("qwertyuiop", 0.), ("asdfghjkl", 0.25), ("zxcvbnm", 0.75)];
    let all: Vec<(char, f32, f32)> = rows.iter().enumerate().flat_map(|(row, (names, lead))| names.chars().enumerate().map(move |(i, c)| (c, lead + i as f32 + 0.5, row as f32 + 0.5))).collect();
    let hits = spot_sizes(&all.iter().map(|(c, ..)| keys.get(c).map_or(0., |k| k.hits as f64)).collect::<Vec<_>>());
    let misses = spot_sizes(&all.iter().map(|(c, ..)| keys.get(c).map_or(0., |k| k.misses as f64)).collect::<Vec<_>>());
    let caps = all.iter().map(|(c, x, y)| {
        div()
            .absolute()
            .left(px((x - 0.5) * UNIT + 2.))
            .top(px((y - 0.5) * UNIT + 2.))
            .size(px(UNIT - 4.))
            .rounded(px(r::SM))
            .border_1()
            .border_color(t.border)
            .flex()
            .items_center()
            .justify_center()
            .font_family(FONT_MONO)
            .text_size(px(ts::SMALL))
            .text_color(t.text_muted)
            .child(c.to_ascii_uppercase().to_string())
    });
    let spots: Vec<(f32, f32, f32, f32)> = all.iter().zip(hits.iter().zip(&misses)).map(|((_, x, y), (h, m))| (*x, *y, *h, *m)).collect();
    let (hit, miss) = (Tint::Paste.hue(t), t.danger);
    let spots = canvas(
        |_, _, _| {},
        move |b: Bounds<Pixels>, (), window, _| {
            // The keys are 10 units wide, whatever the interface size.
            let k = f32::from(b.size.width) / 10.;
            let (left, top) = (f32::from(b.left()), f32::from(b.top()));
            // Smaller spots over bigger ones.
            let mut order: Vec<usize> = (0..spots.len()).collect();
            order.sort_by(|a, z| (spots[*z].2 + spots[*z].3).total_cmp(&(spots[*a].2 + spots[*a].3)));
            // Misses on the bottom right half, hits over them on the top left.
            for (hits, from, color) in [(false, -45., miss), (true, 135., hit)] {
                for &i in &order {
                    let (x, y) = (left + spots[i].0 * k, top + spots[i].1 * k);
                    let share = if hits { spots[i].2 } else { spots[i].3 };
                    if share > 0. {
                        // keybr: radius 5 + 15 by share on a key about 50 wide; the half disc is cut on the anti-diagonal, so its radius is that times root 2.
                        half_disc(window, x, y, (5. + 15. * share) * k / 52. * std::f32::consts::SQRT_2, from, alpha(color, 0.7));
                    }
                }
            }
        },
    )
    .absolute()
    .top(px(0.))
    .left(px(0.))
    .size_full();
    div().flex().justify_center().child(div().relative().w(px(10. * UNIT)).h(px(3. * UNIT)).child(spots).children(caps))
}

impl Launcher {
    /// The page: every card, top to bottom.
    pub fn profile_view(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let Some(s) = &self.profile.stats else { return div().flex_1().into_any_element() };
        let (cfg, p) = (&self.cfg.typing, &self.profile);
        let unit = cfg.speed_unit.as_str();
        let letters = typing::letter_order(cfg.keyboard_order);
        div()
            .id("typing-profile")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&p.scroll)
            .p(px(sp::S16))
            .flex()
            .flex_col()
            .child(totals("All Time Statistics", &s.all, unit, t))
            .child(totals("Statistics for Today", &s.today, unit, t))
            .child(streaks_card(s, unit, t))
            .child(self.relative_card(s, unit, t, cx))
            .child(progress_card(s, &letters, cfg, t))
            .child(self.speed_card(s, unit, t, cx))
            .child(self.key_card(s, &letters, cfg, t, cx))
            .child(key_speed_histogram(s, &letters, unit, t))
            .child(key_frequency(s, &letters, t))
            .child(card(t).child(card_title("Key Frequency Heatmap", t)).child(muted("Where you type most and miss most: hits on the top left of a key, misses on the bottom right.", t)).child(heatmap(&s.keys, t)))
            .child(calendar_card(s, cfg, t))
            .into_any_element()
    }

    /// Relative Typing Speed or Relative Accuracy: keybr's histogram of all its users, and where
    /// the average (or top) value sits in it.
    fn relative_card(&self, s: &Stats, unit: &str, t: &Tokens, cx: &mut Context<Self>) -> impl IntoElement {
        let p = &self.profile;
        let (name, what) = (if p.accuracy { "accuracy" } else { "speed" }, if p.top { "top" } else { "average" });
        let value = match (p.accuracy, p.top) {
            (false, false) => s.all.speed.avg,
            (false, true) => s.all.speed.max,
            (true, false) => s.all.accuracy.avg,
            (true, true) => s.all.accuracy.max,
        };
        let d = if p.accuracy { accuracy_dist() } else { speed_dist() };
        // The histogram's index of the value, and the part of the histogram shown.
        let index = if p.accuracy { d.scale(value) } else { value };
        let (lo, hi) = if p.accuracy { (d.scale(0.8), d.scale(1.)) } else { (0., d.last()) };
        let beats = if value > 0. { format!("{:.2}%", d.cdf(index) * 100.) } else { "N/A".into() };
        let range = |v: &[f64]| (v.iter().copied().fold(f64::MAX, f64::min), v.iter().copied().fold(0., f64::max));
        let ((pmf_lo, pmf_hi), (cdf_lo, cdf_hi)) = (range(&d.pmf), range(&d.cdf));
        let shown = if value > 0. && (lo..=hi).contains(&index) { Some((index - lo) / (hi - lo)) } else { None };
        let cdf_share = ((d.cdf(index) - cdf_lo) / (cdf_hi - cdf_lo)).clamp(0., 1.);
        let (bar, line, cdf_color, tx) = (Tint::Paste.hue(t), t.text, Tint::System.hue(t), t.text);
        let plot = canvas(
            |_, _, _| {},
            move |b: Bounds<Pixels>, (), window, _| {
                let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
                let span = hi - lo;
                for i in 0..5 {
                    rule(window, b, true, (h - 1.) * i as f32 / 4., alpha(tx, 0.08));
                    rule(window, b, false, (w - 1.) * i as f32 / 4., alpha(tx, 0.08));
                }
                for i in (lo as usize)..=(hi as usize) {
                    let x = ((i as f64 - lo) / (span + 1.)) as f32 * w;
                    let bw = (w as f64 / span).ceil() as f32;
                    let top = ((d.pmf[i] - pmf_lo) / (pmf_hi - pmf_lo)) as f32 * h;
                    window.paint_quad(PaintQuad::new(Bounds::new(point(b.left() + gpui::px(x.round()), b.top() + gpui::px(h - top.round())), size(gpui::px(bw), gpui::px(top.round())))).background(alpha(bar, 0.8)));
                    let c = ((d.cdf[i] - cdf_lo) / (cdf_hi - cdf_lo)) as f32 * h;
                    window.paint_quad(PaintQuad::new(Bounds::new(point(b.left() + gpui::px(x.round()), b.top() + gpui::px(h - c.round() - 1.)), size(gpui::px(bw), gpui::px(1.)))).background(cdf_color));
                }
                if let Some(x) = shown {
                    rule(window, b, false, (x as f32 * w).round(), line);
                    rule(window, b, true, ((1. - cdf_share) as f32 * h).round().min(h - 1.), cdf_color);
                }
            },
        )
        .size_full();
        let at = |i: usize| lo + (hi - lo) * i as f64 / 4.;
        let bottom: Vec<String> = (0..5).map(|i| if p.accuracy { format!("{:.1}%", d.unscale(at(i)) * 100.) } else { typing::speed(at(i), unit) }).collect();
        let right: Vec<String> = ticks(cdf_lo, cdf_hi).iter().map(|v| format!("{:.0}%", v * 100.)).collect();
        let marker = shown.map(|x| {
            let label = if p.accuracy { percent(value) } else { typing::speed(value, unit) };
            div().absolute().left(relative(x as f32)).bottom(px(4.)).ml(px(5.)).text_size(px(ts::CAPTION)).text_color(t.text).whitespace_nowrap().child(label)
        });
        let share = shown.map(|_| div().absolute().right(px(4.)).bottom(relative(cdf_share as f32)).mb(px(3.)).text_size(px(ts::CAPTION)).text_color(cdf_color).child(format!("{:.2}%", d.cdf(index) * 100.)));
        let tab = |id: &'static str, label: &str, on: bool, set: fn(&mut ProfileState)| crate::design::segment(label, on, t).id(id).on_click(cx.listener(move |this, _, _, cx| this.profile_set(set, cx)));
        let metric = crate::design::segment_track([tab("rel-speed", "Relative Typing Speed", !p.accuracy, |p| p.accuracy = false), tab("rel-acc", "Relative Accuracy", p.accuracy, |p| p.accuracy = true)], t);
        let period = crate::design::segment_track([tab("rel-avg", if p.accuracy { "Average accuracy" } else { "Average speed" }, !p.top, |p| p.top = false), tab("rel-top", if p.accuracy { "Top accuracy" } else { "Top speed" }, p.top, |p| p.top = true)], t);
        card(t)
            .child(card_title(if p.accuracy { "Relative Accuracy" } else { "Relative Typing Speed" }, t))
            .child(muted(format!("A histogram of the {name} of all keybr users, and your position in relation to them. Tab switches the chart."), t))
            .child(div().flex().flex_wrap().gap(px(8.)).child(metric).child(period))
            .child(div().flex().flex_wrap().text_size(px(ts::BODY)).text_color(t.text_muted).child(format!("Your all time {what} {name} beats ")).child(div().text_color(t.text).font_weight(FontWeight::SEMIBOLD).child(beats)).child(" of all other people."))
            .child(frame(240., div().relative().size_full().child(plot).children(marker).children(share), false, vec![], right, spread(bottom, t), t))
            .child(muted("See how you type relative to other users. The higher the bar, the more people type at that level; the amber line adds them up. Your position is the vertical line.", t))
    }

    /// Typing Speed: speed, accuracy and the number of keys over the lessons.
    fn speed_card(&self, s: &Stats, unit: &str, t: &Tokens, cx: &mut Context<Self>) -> impl IntoElement {
        let smoothness = f64::from(self.profile.smooth) / 10.;
        let n = s.lessons.len();
        let series = |f: fn(&Lesson) -> f64| -> Vec<(f64, f64)> { smooth_series(&s.lessons.iter().map(f).collect::<Vec<_>>(), smoothness).into_iter().enumerate().map(|(i, v)| ((i + 1) as f64, v)).collect() };
        let (speed, accuracy, keys) = (series(|l| l.cpm()), series(|l| l.accuracy()), series(|l| l.histogram.len() as f64));
        let span = |v: &[(f64, f64)]| v.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(p.1), hi.max(p.1)));
        let enough = n >= MIN_DATA;
        let (sy, ay, ky) = if enough { (span(&speed), span(&accuracy), span(&keys)) } else { ((0., 1.), (0., 1.), (0., 1.)) };
        let (sy, ay) = (nice(sy.0, sy.1, 5.), nice(ay.0, ay.1, 0.01));
        let ky = nice(ky.0.min(3.), ky.1, 1.);
        let lines = if enough {
            vec![
                Line { points: speed, y: sy, color: Tint::Paste.hue(t), trend: true },
                Line { points: accuracy, y: ay, color: Tint::Web.hue(t), trend: false },
                Line { points: keys, y: ky, color: Tint::System.hue(t), trend: false },
            ]
        } else {
            vec![]
        };
        let bottom: Vec<String> = (0..5).map(|i| format!("{:.0}", 1. + (n.max(2) - 1) as f64 * i as f64 / 4.)).collect();
        let left: Vec<String> = ticks(sy.0, sy.1).iter().map(|v| typing::speed(*v, unit)).collect();
        let right: Vec<String> = ticks(ay.0, ay.1).iter().map(|v| format!("{:.1}%", v * 100.)).collect();
        let plot = scatter(lines, (1., n.max(2) as f64), None, t);
        card(t)
            .child(card_title("Typing Speed", t))
            .child(muted("How overall typing speed changes over time.", t))
            .child(frame(240., plot, !enough, left, right, spread(bottom, t), t))
            .child(self.smoothness_row(t, cx))
            .child(div().flex().flex_wrap().gap(px(12.)).child(muted("Horizontal axis: lesson number. Vertical axis:", t)).child(legend(Tint::Paste.hue(t), "typing speed", t)).child(legend(Tint::Web.hue(t), "typing accuracy", t)).child(legend(Tint::System.hue(t), "number of keys in the lessons", t)))
    }

    /// "Smoothness: − 50% +".
    fn smoothness_row(&self, t: &Tokens, cx: &mut Context<Self>) -> impl IntoElement {
        let step = |id: &'static str, label: &'static str, by: i8| {
            let hover = t.hover;
            div()
                .id(id)
                .size(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(r::SM))
                .bg(t.surface_strong)
                .text_color(t.text)
                .hover(move |d| d.bg(hover))
                .on_click(cx.listener(move |this, _, _, cx| this.profile_act(ProfileAct::Smooth(by), cx)))
                .child(label)
        };
        div().flex().items_center().justify_center().gap(px(8.)).child(muted("Smoothness:", t)).child(step("smooth-less", "−", -1)).child(div().w(px(40.)).flex().justify_center().text_size(px(ts::BODY_SM)).text_color(t.text).child(format!("{}%", self.profile.smooth as u32 * 10))).child(step("smooth-more", "+", 1))
    }

    /// Key Typing Speed: the key chips, the selected key's numbers and its speed over lessons.
    fn key_card(&self, s: &Stats, letters: &[char], cfg: &Typing, t: &Tokens, cx: &mut Context<Self>) -> impl IntoElement {
        let (p, unit) = (&self.profile, cfg.speed_unit.as_str());
        let key = p.key;
        let (slow, fast) = slow_fast(t);
        let chips = letters.iter().map(|&c| {
            let cap = div()
                .id(("pk", c as usize))
                .w(px(28.))
                .h(px(28.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(r::XS))
                .border_1()
                .font_family(FONT_MONO)
                .text_size(px(ts::BODY_SM))
                .text_color(t.text)
                .child(c.to_ascii_uppercase().to_string());
            let cap = match typing::confidence(&s.keys, c, cfg.target_wpm, false) {
                Some(conf) => {
                    let k = rgb_to_hsla(confidence_rgb(conf, slow, fast));
                    cap.bg(alpha(k, 0.5)).border_color(alpha(k, 0.7))
                }
                None => cap.bg(t.surface_strong).border_color(t.border),
            };
            let cap = if c == key { cap.border_2().border_color(t.accent) } else { cap };
            cap.on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| this.profile_set(|p| p.key = c, cx)))
        });
        let stat = s.keys.get(&key);
        let conf = |best| typing::confidence(&s.keys, key, cfg.target_wpm, best);
        let pct = |c: Option<f64>| c.map_or(String::new(), |c| format!(" ({:.0}%)", c * 100.));
        let details = match (stat.and_then(|k| k.filtered), stat.and_then(|k| k.best)) {
            (Some(last), Some(best)) => {
                let (rate, color) = match stat.and_then(typing::learning_rate) {
                    Some(x) => (format!("{}{}/lesson", if x >= 0. { "+" } else { "−" }, typing::speed(x.abs() * 5., unit)), if x >= 0. { Tint::Web.hue(t) } else { t.danger }),
                    None => ("Uncertain".into(), t.text),
                };
                div()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap(px(sp::S16))
                    .child(name_value("Last speed", format!("{}{}", typing::speed(cpm_of(last), unit), pct(conf(false))), t))
                    .child(name_value("Top speed", format!("{}{}", typing::speed(cpm_of(best), unit), pct(conf(true))), t))
                    .child(div().flex().gap(px(sp::S4)).text_size(px(ts::BODY_SM)).child(div().text_color(t.text_muted).child("Learning rate:")).child(div().text_color(color).child(rate)))
            }
            _ => div().flex().justify_center().text_size(px(ts::BODY_SM)).text_color(t.text_muted).child("Not calibrated, need more samples."),
        };
        let smoothness = f64::from(p.smooth) / 10.;
        let raw: Vec<f64> = stat.map(|k| k.samples.iter().map(|x| cpm_of(x.ms)).collect()).unwrap_or_default();
        let points: Vec<(f64, f64)> = smooth_series(&raw, smoothness).into_iter().enumerate().map(|(i, v)| ((i + 1) as f64, v)).collect();
        let enough = points.len() >= MIN_DATA;
        let target = typing::wpm_to_ms(cfg.target_wpm);
        let target_cpm = cpm_of(target);
        let (lo, hi) = points.iter().fold((target_cpm, target_cpm), |(lo, hi), p| (lo.min(p.1), hi.max(p.1)));
        let y = nice(lo, hi, 5.);
        let n = points.len().max(2);
        let left: Vec<String> = ticks(y.0, y.1).iter().map(|v| typing::speed(*v, unit)).collect();
        let bottom: Vec<String> = (0..5).map(|i| format!("{:.0}", 1. + (n - 1) as f64 * i as f64 / 4.)).collect();
        let line = Line { points: if enough { points } else { vec![] }, y, color: Tint::Paste.hue(t), trend: true };
        let plot = scatter(vec![line], (1., n as f64), Some((target_cpm, Tint::Calc.hue(t))), t);
        // The target's label, where its line is.
        let share = ((target_cpm - y.0) / (y.1 - y.0)) as f32;
        let label = div().absolute().right(px(-AXIS_R)).bottom(relative(share)).mb(px(-7.)).w(px(AXIS_R)).pl(px(6.)).text_size(px(ts::CAPTION)).text_color(Tint::Calc.hue(t)).whitespace_nowrap().child(typing::speed(target_cpm, unit));
        card(t)
            .child(card_title("Key Typing Speed", t))
            .child(muted("The typing speed of each key, over the lessons it was typed in. Left and Right pick a key.", t))
            .child(div().flex().flex_wrap().justify_center().gap(px(sp::S4)).children(chips))
            .child(details)
            .child(frame(220., div().relative().size_full().child(plot).child(label), !enough, left, vec![], spread(bottom, t), t))
            .child(self.smoothness_row(t, cx))
            .child(div().flex().flex_wrap().gap(px(12.)).child(muted("Horizontal axis: lesson number. Vertical axis:", t)).child(legend(Tint::Paste.hue(t), "typing speed for the selected key", t)).child(legend(Tint::Calc.hue(t), "target typing speed", t)))
    }
}

/// The six statistics of a span of lessons.
fn totals(title: &str, s: &Summary, unit: &str, t: &Tokens) -> impl IntoElement {
    let speed = |cpm: f64| if cpm > 0. { typing::speed(cpm, unit) } else { "N/A".into() };
    let share = |x: f64| if x > 0. { percent(x) } else { "N/A".into() };
    let tile = |name: &str, value: String| {
        div().flex_1().min_w_0().p(px(12.)).rounded(px(r::LG)).bg(t.surface).flex().flex_col().gap(px(2.)).child(div().truncate().child(muted(name.to_string(), t))).child(div().text_size(px(ts::HEADING)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).whitespace_nowrap().child(value))
    };
    div()
        .flex_none()
        .w_full()
        .mb(px(12.))
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(div().px(px(4.)).text_size(px(ts::HEADING)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(title.to_string()))
        .child(
            // One row of six: each tile takes an equal share however long its label.
            div()
                .flex()
                .gap(px(8.))
                .child(tile("Time", duration(s.time)))
                .child(tile("Lessons", crate::design::thousands(s.count)))
                .child(tile("Top speed", speed(s.speed.max)))
                .child(tile("Average speed", speed(s.speed.avg)))
                .child(tile("Top accuracy", share(s.accuracy.max)))
                .child(tile("Average accuracy", share(s.accuracy.avg))),
        )
}

/// Accuracy Streaks: the longest runs at 100%, 97% and 95%.
fn streaks_card(s: &Stats, unit: &str, t: &Tokens) -> impl IntoElement {
    let rows = s.streaks.iter().map(|k| {
        let run = summary(k.lessons.iter().map(|&i| &s.lessons[i]));
        let chars: u64 = k.lessons.iter().map(|&i| u64::from(s.lessons[i].length)).sum();
        let start = win::local_time_of(s.lessons[k.lessons[0]].at);
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(div().text_size(px(ts::BODY)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(format!("Accuracy threshold: {:.0}%", k.level * 100.)))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x(px(sp::S16))
                    .gap_y(px(sp::S4))
                    .child(name_value("Lessons", crate::design::thousands(k.lessons.len()), t))
                    .child(name_value("Characters", crate::design::thousands(chars as usize), t))
                    .child(name_value("Top speed", typing::speed(run.speed.max, unit), t))
                    .child(name_value("Average speed", typing::speed(run.speed.avg, unit), t))
                    .child(name_value("Start date", start, t)),
            )
    });
    card(t)
        .child(card_title("Accuracy Streaks", t))
        .children(rows)
        .when(s.streaks.is_empty(), |c| c.child(muted("You don’t have any accuracy streaks. Consider completing a lesson with the highest accuracy possible, regardless of typing speed.", t)))
        .child(muted("The longest continuous sequences of lessons with accuracy above a given threshold, with statistics about each. The longer the sequence, the better.", t))
}

/// One key's row in Learning Progress Overview; its label's line is this tall too, so the
/// labels stay level with the rows.
const OVERVIEW_ROW: f32 = 14.;

/// Learning Progress Overview: a row per key, a column per lesson, each coloured by the key's speed.
fn progress_card(s: &Stats, letters: &[char], cfg: &Typing, t: &Tokens) -> impl IntoElement {
    let n = s.lessons.len();
    let (ms, order) = (s.ms.clone(), letters.to_vec());
    let (slow, fast) = slow_fast(t);
    let (target, hair) = (typing::wpm_to_ms(cfg.target_wpm), t.hairline);
    let h = OVERVIEW_ROW * letters.len() as f32;
    // ponytail: a quad per lesson and key, at most one per pixel; thousands of lessons would want runs of one colour merged.
    let plot = canvas(
        |_, _, _| {},
        move |b: Bounds<Pixels>, (), window, _| {
            let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
            let slot = h / order.len().max(1) as f32;
            for (i, c) in order.iter().enumerate() {
                let Some(row) = ms.get(c) else { continue };
                let y = b.top() + gpui::px(i as f32 * slot);
                window.paint_quad(PaintQuad::new(Bounds::new(point(b.left(), y + gpui::px(slot / 2.)), size(b.size.width, gpui::px(1.)))).background(hair));
                let cols = row.len().min(w as usize).max(1);
                for c in 0..cols {
                    let ms = row.get(c * row.len() / cols).copied().unwrap_or(f32::NAN);
                    if ms > 0. {
                        let color = rgb_to_hsla(confidence_rgb(target / f64::from(ms), slow, fast));
                        let x = b.left() + gpui::px(c as f32 * w / cols as f32);
                        window.paint_quad(PaintQuad::new(Bounds::new(point(x, y + gpui::px(2.)), size(gpui::px(w / cols as f32 + 0.5), gpui::px(slot - 4.)))).background(color));
                    }
                }
            }
        },
    )
    .size_full();
    let bottom: Vec<String> = (0..5).map(|i| format!("{:.0}", 1. + (n.max(2) - 1) as f64 * i as f64 / 4.)).collect();
    let left = div().absolute().top(px(0.)).left(px(0.)).right(px(0.)).h(px(h)).flex().flex_col().text_size(px(ts::CAPTION)).line_height(px(OVERVIEW_ROW)).font_family(FONT_MONO).text_color(t.text_muted).children(letters.iter().map(|c| div().h(px(OVERVIEW_ROW)).flex().items_center().justify_end().pr(px(8.)).child(c.to_ascii_uppercase().to_string())));
    let side = div().w(px(AXIS_L)).h(px(h)).flex_none().relative().child(left);
    let enough = n >= MIN_DATA;
    let area = div().flex_1().min_w_0().h(px(h)).relative().child(plot).when(!enough, |d| d.child(div().absolute().top(px(0.)).bottom(px(0.)).left(px(0.)).right(px(0.)).flex().items_center().justify_center().text_size(px(ts::BODY_SM)).text_color(t.text_muted).child("Not enough data yet")));
    card(t)
        .child(card_title("Learning Progress Overview", t))
        .child(muted("The learning progress of all keys.", t))
        .child(div().flex().mt(px(8.)).child(side).child(area).child(div().w(px(AXIS_R)).flex_none()))
        .child(div().flex().child(div().w(px(AXIS_L)).flex_none()).child(div().flex_1().min_w_0().child(spread(bottom, t))).child(div().w(px(AXIS_R)).flex_none()))
        .child(div().flex().flex_wrap().gap(px(12.)).child(muted("Horizontal axis: lesson number. Vertical axis: typing speed for each key,", t)).child(legend(t.danger, "slow", t)).child(legend(Tint::Web.hue(t), "fast", t)))
}

/// Key Typing Speed Histogram: each key's current speed.
fn key_speed_histogram(s: &Stats, letters: &[char], unit: &str, t: &Tokens) -> impl IntoElement {
    let values: Vec<f64> = letters.iter().map(|c| s.keys.get(c).and_then(|k| k.filtered).map_or(0., cpm_of)).collect();
    let top = nice(0., values.iter().copied().fold(0., f64::max), 5.).1;
    let left: Vec<String> = ticks(0., top).iter().map(|v| typing::speed(*v, unit)).collect();
    card(t)
        .child(card_title("Key Typing Speed Histogram", t))
        .child(muted("The average typing speed of each key.", t))
        .child(frame(160., key_bars(values.clone(), top, Tint::Paste.hue(t), t), values.iter().all(|v| *v <= 0.), left, vec![], key_labels(letters, t).h(px(18.)).into_any_element(), t))
}

/// Key Frequency Histogram: hits, misses and their ratio for each key.
fn key_frequency(s: &Stats, letters: &[char], t: &Tokens) -> impl IntoElement {
    let [hits, misses, ratio] = key_usage(&s.keys, letters);
    let empty = hits.iter().all(|v| *v <= 0.);
    let row = |name: &str, values: Vec<f64>, color: Hsla, last: bool, text: fn(f64) -> String| {
        let top = values.iter().copied().fold(0., f64::max);
        let bottom = if last { key_labels(letters, t).h(px(18.)).into_any_element() } else { div().into_any_element() };
        div().flex().flex_col().child(muted(name.to_string(), t)).child(frame(80., key_bars(values, top, color, t), empty, vec![text(top), "0".into()], vec![], bottom, t))
    };
    let count = |v: f64| crate::design::thousands(v as usize);
    card(t)
        .child(card_title("Key Frequency Histogram", t))
        .child(muted("How often each key was hit and missed, and the misses per hit.", t))
        .child(row("Hits", hits, Tint::Paste.hue(t), false, count))
        .child(row("Misses", misses, t.danger, false, count))
        .child(row("Miss / hit ratio", ratio, Tint::System.hue(t), true, |v| format!("{:.1}%", v * 100.)))
}

/// Practice Calendar: the months with lessons, each day shaded by its share of the daily goal.
fn calendar_card(s: &Stats, cfg: &Typing, t: &Tokens) -> impl IntoElement {
    let color = Tint::Web.hue(t);
    let names = ["M", "T", "W", "T", "F", "S", "S"];
    let month = |m: Month| {
        let cells = m.cells.iter().map(|cell| {
            let base = div().size(px(CELL)).flex().items_center().justify_center().rounded(px(r::XS)).text_size(px(ts::CAPTION));
            match cell {
                None => base,
                Some((day, ms)) => {
                    let a = ms.map(|ms| shade(effort(ms, cfg.daily_goal)));
                    let today = civil_from_days(s.today_day) == (m.year, m.month, i64::from(*day));
                    base.text_color(if a.is_some_and(|a| a > 0.55) { t.bg_solid } else { t.text_muted }).when_some(a, |d, a| d.bg(alpha(color, a))).when(today, |d| d.border_1().border_color(t.text)).child(day.to_string())
                }
            }
        });
        div()
            .flex_none()
            .p(px(8.))
            .rounded(px(r::MD))
            .border_1()
            .border_color(t.hairline)
            .flex()
            .flex_col()
            .items_center()
            .gap(px(2.))
            .child(div().text_size(px(ts::SMALL)).text_color(t.text).child(format!("{}/{}", m.year, m.month)))
            .child(div().flex().text_size(px(ts::CAPTION)).text_color(t.text_faint).children(names.map(|n| div().w(px(CELL)).flex().justify_center().child(n))))
            .child(div().w(px(CELL * 7.)).flex().flex_wrap().children(cells))
    };
    let swatches = [0., 0.25, 0.5, 0.75, 1.].map(|e| div().px(px(8.)).py(px(2.)).rounded(px(r::XS)).bg(alpha(color, shade(e))).text_size(px(ts::CAPTION)).text_color(if shade(e) > 0.55 { t.bg_solid } else { t.text_muted }).child(format!("{:.0}%", e * 100.)));
    card(t)
        .child(card_title("Practice Calendar", t))
        .child(muted("The dates of active learning.", t))
        .child(div().flex().flex_wrap().justify_center().gap(px(12.)).children(months(&s.days, s.today_day).into_iter().map(month)))
        .child(div().flex().flex_wrap().items_center().justify_center().gap(px(6.)).child(muted(if cfg.daily_goal > 0 { format!("Daily goal ({} minutes):", cfg.daily_goal) } else { "Any practice:".into() }, t)).children(swatches))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::typing::Sample;

    fn lesson(at: u64, length: u32, errors: u32, time: f64) -> Lesson {
        Lesson { at, text: Text::Generated, length, time, errors, histogram: vec![Sample { c: 'e', hits: length, misses: errors, ms: 200. }] }
    }

    /// A 100-character lesson with `errors` errors.
    fn acc(errors: u32) -> Lesson {
        lesson(0, 100, errors, 30000.)
    }

    #[test]
    fn totals_take_the_top_and_average_of_every_lesson() {
        // 100 chars in 30 s is 200 cpm; 50 in 30 s is 100 cpm.
        let ls = [lesson(0, 100, 0, 30000.), lesson(1, 50, 5, 30000.)];
        let s = summary(&ls);
        assert_eq!((s.count, s.time, s.speed), (2, 60000., Metric { max: 200., avg: 150. }));
        assert_eq!(s.accuracy, Metric { max: 1., avg: 0.95 });
        assert_eq!(summary(&[]), Summary::default());
        assert_eq!(duration(3_909_000.), "1:05:09");
        assert_eq!(duration(0.), "0:00:00");
    }

    #[test]
    fn today_is_the_lessons_of_the_local_day() {
        // Days of 86400 s: lessons at 100 s and 90000 s are on days 0 and 1.
        let data = Data { lessons: vec![lesson(100, 100, 0, 30000.), lesson(90000, 50, 0, 30000.), lesson(90500, 50, 0, 30000.)] };
        let s = Stats::new(data, 1, |at| (at / 86400) as i64);
        assert_eq!((s.all.count, s.today.count), (3, 2));
        assert_eq!(s.today.speed.avg, 100.);
        assert_eq!(s.days.get(&0), Some(&30000.));
        assert_eq!(s.days.get(&1), Some(&60000.));
        assert_eq!(s.ms[&'e'].len(), 3);
    }

    #[test]
    fn streaks_follow_keybrs_find_longest() {
        let ids = |s: &[Streak]| s.iter().map(|s| (s.level, s.lessons.clone())).collect::<Vec<_>>();
        assert_eq!(longest_streaks(&[]), vec![]);
        // The lessons of acc(): 10, 4, 2, 0, 0 errors: 100% for the last two, 97% needs more than
        // the 98% before them, and 95% takes the last four.
        let run = [acc(10), acc(4), acc(2), acc(0), acc(0)];
        assert_eq!(ids(&longest_streaks(&run)), vec![(1., vec![3, 4]), (0.97, vec![2, 3, 4]), (0.95, vec![1, 2, 3, 4])]);
        // A run that is only perfect lessons goes to the 100% level and shows nowhere else (the
        // 97% and 95% candidates are filled only by runs that include a looser lesson).
        assert_eq!(ids(&longest_streaks(&[acc(0), acc(0), acc(0)])), vec![(1., vec![0, 1, 2])]);
        // [1.0, .96]: the perfect lesson is a 100% streak, the pair a 95% one, no 97% run of its own.
        assert_eq!(ids(&longest_streaks(&[acc(0), acc(4)])), vec![(1., vec![0]), (0.95, vec![0, 1])]);
        // The longer of two runs wins, the later of equals.
        let two = [acc(0), acc(5), acc(0), acc(0), acc(5), acc(0), acc(0)];
        assert_eq!(ids(&longest_streaks(&two))[0], (1., vec![5, 6]));
    }

    #[test]
    fn smoothing_and_buckets_match_keybr() {
        assert_eq!(smooth_window(&[1., 2., 3.], 1), vec![1.5, 2., 2.5]);
        assert_eq!(smooth_window(&[1., 4., 1., 4., 1.], 2), vec![2., 2.5, 2.2, 2.5, 2.]);
        assert_eq!(bucketize(&[0., 10., 20., 30., 40.], 4), vec![0., 10., 20., 35., 35.]);
        assert_eq!(bucketize(&[0., 10., 20., 30., 40.], 2), vec![5., 5., 30., 30., 30.]);
        assert_eq!((speed_dist().pmf.len(), accuracy_dist().pmf.len()), (751, 1001));
    }

    #[test]
    fn the_distributions_rank_a_speed() {
        let d = speed_dist();
        assert!((d.cdf[750] - 1.).abs() < 1e-9);
        // Nobody types below 10 cpm; most are below 150 wpm.
        assert_eq!(d.cdf(0.), 0.);
        assert_eq!(d.cdf(-5.), 0.);
        assert_eq!(d.cdf(10_000.), 1.);
        assert!(d.cdf(250.) > d.cdf(150.) && d.cdf(150.) > 0.1, "{} {}", d.cdf(150.), d.cdf(250.));
        let a = accuracy_dist();
        assert_eq!((a.scale(0.8), a.scale(1.), a.scale(2.)), (800., 1000., 1000.));
        assert_eq!(a.unscale(950.), 0.95);
    }

    #[test]
    fn series_are_smoothed_and_fitted() {
        assert_eq!(smooth_series(&[1., 3., 5.], 0.), vec![1., 3., 5.]);
        // Smoothness 1: a new value weighs 1/1000.
        let s = smooth_series(&[10., 20.], 1.);
        assert!((s[1] - 10.01).abs() < 1e-9);
        let (a, b) = regression(&[(1., 3.), (2., 5.), (3., 7.)]).unwrap();
        assert!((a - 1.).abs() < 1e-9 && (b - 2.).abs() < 1e-9);
        assert_eq!(regression(&[(1., 3.)]), None);
        assert_eq!(nice(37., 83., 5.), (35., 85.));
        assert_eq!(nice(40., 40., 5.), (40., 45.));
        assert_eq!(ticks(0., 100.), [100., 75., 50., 25., 0.]);
    }

    #[test]
    fn key_frequencies_count_hits_misses_and_their_ratio() {
        let keys = Data { lessons: vec![lesson(0, 90, 10, 30000.)] }.key_stats();
        let [hits, misses, ratio] = key_usage(&keys, &['e', 'n']);
        assert_eq!((hits, misses, ratio), (vec![90., 0.], vec![10., 0.], vec![10. / 90., 0.]));
        assert_eq!(spot_sizes(&[0., 2., 6.]), vec![0., 0., 1.]);
        assert_eq!(spot_sizes(&[0., 5.]), vec![0., 0.5]);
    }

    #[test]
    fn the_calendar_has_the_months_with_lessons_and_shades_by_goal() {
        // 2025-07-26 is a Saturday: July 2025 starts on a Tuesday.
        let day = days_from_civil(2025, 7, 26);
        let days = BTreeMap::from([(day, 15. * 60000.), (days_from_civil(2025, 5, 3), 1000.)]);
        let ms = months(&days, days_from_civil(2025, 8, 2));
        assert_eq!(ms.iter().map(|m| (m.year, m.month)).collect::<Vec<_>>(), vec![(2025, 5), (2025, 7), (2025, 8)]);
        let july = &ms[1];
        assert_eq!(july.cells.len(), 42);
        assert_eq!((july.cells[0], july.cells[1]), (None, Some((1, None))));
        assert_eq!(july.cells.iter().flatten().count(), 31);
        assert_eq!(july.cells[1 + 25], Some((26, Some(900000.))));
        assert_eq!(effort(15. * 60000., 30), 0.5);
        assert_eq!(effort(1., 0), 1.);
        assert!(shade(0.) < shade(0.5) && shade(0.5) < shade(1.) && shade(7.) == shade(1.));
    }

    #[test]
    fn a_keybr_export_reads_back_as_the_same_lessons() {
        let mut ls = vec![lesson(1753510636, 127, 8, 38084.5), lesson(1753510999, 100, 0, 30000.)];
        ls[1].text = Text::Natural;
        ls[1].histogram.push(Sample { c: ' ', hits: 20, misses: 0, ms: 0. });
        assert_eq!(iso(1753510636), "2025-07-26T06:17:16.000Z");
        assert_eq!(typing::import_keybr(&export_keybr(&ls)).unwrap(), ls);
        assert_eq!(typing::import_keybr(&export_keybr(&[])).unwrap(), vec![]);
    }

    #[test]
    fn tab_cycles_speed_and_accuracy_then_average_and_top() {
        let mut p = ProfileState::default();
        let at = |p: &ProfileState| (p.accuracy, p.top);
        let seen: Vec<_> = (0..5).map(|_| { let s = at(&p); p.cycle(1); s }).collect();
        assert_eq!(seen, vec![(false, false), (false, true), (true, false), (true, true), (false, false)]);
        let mut back = ProfileState::default();
        back.cycle(-1);
        assert_eq!(at(&back), (true, true));
    }
}
