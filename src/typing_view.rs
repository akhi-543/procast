//! Typing Practice in the launcher (lessons in `typing.rs`), laid out like keybr's practice
//! page: metrics, every key on its speed colour, the current key's numbers, accuracy streaks
//! and the daily goal above the lesson, whose lines that fit sit centred in the space under
//! them, moving up as the cursor goes down. Keys
//! go straight to the lesson (`typing_key`); the `[typing]` options shape how they are taken
//! (`Rules`), how the text looks (`lesson_text`) and which lesson is made (`typing_sync`).

use std::{
    cell::Cell,
    collections::HashMap,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{AnyElement, App, Bounds, Context, HighlightStyle, Hsla, KeyDownEvent, Keystroke, PaintQuad, Pixels, Rgba, StyledText, Window, canvas, div, hsla_to_rgba, point, prelude::*, relative, rgb_to_hsla};

use crate::{
    Confirm, Launcher, Mode, Tone,
    config::Typing,
    design::{FONT_MONO, Tint, Tokens, alpha, g, px, r, sp, ts},
    search::{Act, Icon, Item},
    typing::{self, Data, KeyStat, Lesson, Progress, Rng, Rules, ms_to_wpm},
    win,
};

/// The names column of the indicators.
const LABEL_W: f32 = 96.;
const CHIP_W: f32 = 20.;
const CHIP_H: f32 = 22.;
const GOAL_W: f32 = 520.;
const GOAL_H: f32 = 8.;
/// The lesson's type.
const TEXT_SIZE: f32 = 28.;
const TEXT_LINE: f32 = 42.;
/// The lesson's width: narrower than the window, so it sits in from both sides.
const TEXT_W: f32 = 640.;
/// The most lesson lines shown at once.
const MAX_LINES: usize = 3;
/// How far the box cursor reaches past its character; the lesson's clip leaves room for it.
const EDGE: f32 = 2.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TypingAct {
    NewLesson,
    /// Switch to a lesson mode: `guided`, `words`, `numbers` or `code`.
    Mode(&'static str),
    /// Raise or lower the target speed by this many words per minute.
    Target(i32),
    Reset,
}

/// The lesson modes, with the names Ctrl+K and Settings show.
pub const MODES: [(&str, &str); 4] = [("guided", "Guided Lessons"), ("words", "Common Words"), ("numbers", "Numbers"), ("code", "Source Code")];

fn mode_name(mode: &str) -> &'static str {
    MODES.iter().find(|m| m.0 == mode).map_or(MODES[0].1, |m| m.1)
}

impl TypingAct {
    pub fn label(self) -> &'static str {
        match self {
            TypingAct::NewLesson => "New Lesson",
            TypingAct::Mode(_) => "Change Lesson Mode",
            TypingAct::Target(_) => "Change Target Speed",
            TypingAct::Reset => "Reset Statistics",
        }
    }
}

pub struct TypingState {
    /// Read from `typing.json` the first time Typing Practice opens.
    data: Option<Data>,
    progress: Progress,
    epoch: Instant,
    rng: Rng,
    /// The options the lesson on screen was made with.
    made_with: Typing,
    /// Where the cursor is on screen.
    caret: Rc<Caret>,
}

impl Default for TypingState {
    fn default() -> Self {
        Self { data: None, progress: Progress::default(), epoch: Instant::now(), rng: Rng::from_time(), made_with: Typing::default(), caret: Rc::default() }
    }
}

/// Whether two sets of options make the same kind of lesson: the ones that shape its text.
fn same_lesson(a: &Typing, b: &Typing) -> bool {
    (&a.mode, a.target_wpm, a.recover_keys, a.keyboard_order, a.natural_words, a.repeat_words, a.unlock_more, a.capitals, a.punctuation, a.lesson_letters)
        == (&b.mode, b.target_wpm, b.recover_keys, b.keyboard_order, b.natural_words, b.repeat_words, b.unlock_more, b.capitals, b.punctuation, b.lesson_letters)
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn signed(x: f64, decimals: usize, unit: &str) -> String {
    format!("{}{:.*}{unit}", if x >= 0. { "+" } else { "−" }, decimals, x.abs())
}

fn mean(xs: impl Iterator<Item = f64>) -> Option<f64> {
    let (sum, n) = xs.fold((0., 0), |(s, n), x| (s + x, n + 1));
    (n > 0).then(|| sum / n as f64)
}

/// keybr's key colour: slow red to fast green by speed against the target, mixed in RGB.
fn key_color(confidence: f64, t: &Tokens) -> Hsla {
    let (a, b, k) = (hsla_to_rgba(t.danger), hsla_to_rgba(Tint::Web.hue(t)), confidence.clamp(0., 1.) as f32);
    let mix = |x: f32, y: f32| x + (y - x) * k;
    rgb_to_hsla(Rgba::new(mix(a.red, b.red), mix(a.green, b.green), mix(a.blue, b.blue), 1.))
}

/// What a key does to the lesson.
#[derive(Debug, PartialEq)]
enum Edit {
    /// Characters typed (with Ctrl+Alt too, which is also AltGr).
    Text(String),
    /// Backspace.
    Back,
    /// Ctrl+Backspace.
    BackWord,
}

/// None: not a lesson key.
fn edit(k: &Keystroke) -> Option<Edit> {
    let m = k.modifiers;
    if k.key == "backspace" && !m.alt {
        return Some(if m.control { Edit::BackWord } else { Edit::Back });
    }
    k.key_char.clone().filter(|c| (!m.control || m.alt) && !c.chars().any(char::is_control)).map(Edit::Text)
}

/// The last value and its change against the average before it (keybr's gauge).
fn metric(lessons: &[Lesson], f: fn(&Lesson) -> f64) -> (f64, f64) {
    match lessons.split_last() {
        Some((last, prev)) => (f(last), f(last) - mean(prev.iter().map(f)).unwrap_or(0.)),
        None => (0., 0.),
    }
}

/// `Name: value (delta)`, the delta green when up and red when down.
fn nv(name: &str, value: String, color: Hsla, delta: Option<(String, f64)>, t: &Tokens) -> AnyElement {
    div()
        .flex()
        .flex_none()
        .gap(px(sp::S4))
        .whitespace_nowrap()
        .child(div().text_color(t.text_muted).child(format!("{name}:")))
        .child(div().text_color(color).child(value))
        .when_some(delta, |e, (text, x)| e.child(div().text_color(if x >= 0. { Tint::Web.hue(t) } else { t.danger }).child(format!("({text})"))))
        .into_any_element()
}

/// One indicator line: its name right-aligned in the names column, then the values.
fn row(name: &str, values: Vec<AnyElement>, t: &Tokens) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(sp::S12))
        .min_h(px(CHIP_H))
        .child(div().w(px(LABEL_W)).flex_none().flex().justify_end().text_color(t.text_muted).child(format!("{name}:")))
        .child(div().flex_1().min_w_0().flex().flex_wrap().items_center().gap(px(sp::S12)).children(values))
}

/// A key on its speed colour; locked keys hollow, the focus key ringed in `accent`.
fn chip(stats: &HashMap<char, KeyStat>, cfg: &Typing, c: char, included: bool, focus: bool, t: &Tokens) -> gpui::Div {
    let cap = div()
        .w(px(CHIP_W))
        .h(px(CHIP_H))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(r::XS))
        .border_1()
        .font_family(FONT_MONO)
        .text_size(px(ts::SMALL))
        .child(c.to_ascii_uppercase().to_string());
    let cap = match (included, typing::confidence(stats, c, cfg.target_wpm, false)) {
        (false, _) => cap.border_color(t.hairline).text_color(t.text_faint),
        (true, Some(conf)) => {
            let k = key_color(conf, t);
            cap.bg(alpha(k, 0.5)).border_color(alpha(k, 0.7)).text_color(t.text)
        }
        (true, None) => cap.bg(t.surface_strong).border_color(t.border).text_color(t.text),
    };
    if focus { cap.border_2().border_color(t.accent) } else { cap }
}

impl Launcher {
    pub fn typing_open(&mut self, cx: &mut Context<Self>) {
        self.typing_new();
        self.set_mode(Mode::Typing, cx);
    }

    fn typing_new(&mut self) {
        let (s, cfg) = (&mut self.typing, &self.cfg.typing);
        let text = s.data.get_or_insert_with(typing::load).new_text(cfg, &mut s.rng);
        s.progress = Progress::new(&text, Rules::from(cfg));
        s.made_with = cfg.clone();
        s.caret.snap.set(true);
        s.caret.first.set(0);
    }

    /// Takes in `[typing]` changes made meanwhile (Settings, Ctrl+K): the input rules apply to
    /// the lesson at once, and an option that changes the text starts a new lesson.
    fn typing_sync(&mut self) {
        if self.mode != Mode::Typing || self.typing.data.is_none() {
            return;
        }
        if same_lesson(&self.cfg.typing, &self.typing.made_with) {
            self.typing.progress.rules = Rules::from(&self.cfg.typing);
        } else {
            self.typing_new();
        }
    }

    /// The window's root holds the keys while the lesson shows: the search bar has no text box
    /// here. The ActionPanel's search field and the confirm keep them while open.
    pub fn typing_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.typing_sync();
        if self.mode == Mode::Typing && self.panel.is_none() && self.menu.is_none() && !self.form_focus.is_focused(window) {
            window.focus(&self.form_focus, cx);
        }
    }

    /// A key on the lesson: a character types, Backspace takes back a wrong key. At the end the
    /// lesson is recorded and the next starts. Enter, Esc and Ctrl+K are bindings (`main.rs`).
    pub fn typing_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        if self.mode != Mode::Typing || self.panel.is_some() || self.menu.is_some() {
            return;
        }
        let k = &ev.keystroke;
        if self.confirm.is_some() {
            return;
        }
        let Some(edit) = edit(k) else { return };
        self.typing_sync();
        let now = self.typing.epoch.elapsed().as_secs_f64() * 1000.;
        let p = &mut self.typing.progress;
        match edit {
            Edit::Text(text) => text.chars().for_each(|c| _ = p.key(c, now)),
            Edit::Back => p.clear_char(),
            Edit::BackWord => p.clear_word(),
        }
        if self.typing.progress.done() {
            self.typing_finish();
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn typing_finish(&mut self) {
        let s = &mut self.typing;
        let Some(d) = s.data.as_mut() else { return };
        let cfg = &self.cfg.typing;
        let keys = |d: &Data| typing::lesson_keys(&d.key_stats(), cfg).included;
        let before = keys(d).len();
        let l = d.record(&s.progress.hits, s.progress.elapsed(), unix_now(), Data::text_of(&cfg.mode));
        let unlocked: String = keys(d)[before.min(keys(d).len())..].iter().map(|c| c.to_ascii_uppercase()).collect();
        let mut text = format!("{} · {:.0}% accuracy", typing::speed(l.cpm(), &cfg.speed_unit), l.accuracy() * 100.);
        if cfg.mode == "guided" && !unlocked.is_empty() {
            text += &format!(" · New key: {unlocked}");
        }
        self.status = Some(match typing::save(d) {
            Ok(()) => (Tone::Ok, text),
            Err(e) => (Tone::Error, e),
        });
        self.typing_new();
    }

    pub fn typing_rows(&self) -> Vec<Item> {
        let cfg = &self.cfg.typing;
        let mut it = Item::new("Typing Practice", mode_name(&cfg.mode), Icon::Vector(g::KEYBOARD), Act::Typing(TypingAct::NewLesson));
        it.extra = vec![("New Lesson".into(), Act::Typing(TypingAct::NewLesson))];
        it.extra.extend(MODES.iter().filter(|m| m.0 != cfg.mode).map(|(m, name)| (format!("Practice {name}"), Act::Typing(TypingAct::Mode(m)))));
        it.extra.extend([
            (format!("Raise Target Speed to {:.0} wpm", cfg.target_wpm + 5.), Act::Typing(TypingAct::Target(5))),
            (format!("Lower Target Speed to {:.0} wpm", (cfg.target_wpm - 5.).max(10.)), Act::Typing(TypingAct::Target(-5))),
            ("Reset Statistics".into(), Act::Typing(TypingAct::Reset)),
        ]);
        vec![it]
    }

    /// Writes one `[typing]` option to config.toml and takes the new settings in.
    pub fn typing_set(&mut self, key: &str, value: toml_edit::Value) {
        match crate::config::edit_file(&crate::config::path(), |t| crate::config::write_value(t, &["typing".into(), key.into()], value)) {
            Ok((cfg, _)) => self.cfg = cfg,
            Err(e) => self.status = Some((Tone::Error, e)),
        }
    }

    pub fn typing_act(&mut self, a: TypingAct, cx: &mut Context<Self>) {
        match a {
            TypingAct::NewLesson => {}
            TypingAct::Mode(m) => self.typing_set("mode", m.into()),
            TypingAct::Target(by) => {
                let to = (self.cfg.typing.target_wpm + by as f64).clamp(10., 200.);
                self.typing_set("target_wpm", to.into());
            }
            TypingAct::Reset => {
                let then = |this: &mut Launcher, cx: &mut Context<Launcher>| {
                    if let Some(d) = this.typing.data.as_mut() {
                        d.lessons.clear();
                        this.status = Some(match typing::save(d) {
                            Ok(()) => (Tone::Ok, "Reset typing statistics".into()),
                            Err(e) => (Tone::Error, e),
                        });
                    }
                    this.typing_new();
                    this.refresh(cx);
                };
                let message = "Every lesson result and key speed is deleted.".into();
                self.confirm = Some(Confirm { run: 0, id: 0, title: "Reset Typing Statistics?".into(), message, primary: "Reset".into(), danger: true, then: Some(Box::new(then)) });
                self.selected = 0;
                return self.refresh(cx);
            }
        }
        self.typing_new();
        self.refresh(cx);
    }

    pub fn typing_view(&self, t: &Tokens) -> AnyElement {
        let Some(d) = &self.typing.data else { return div().flex_1().into_any_element() };
        let (cfg, p, caret) = (&self.cfg.typing, &self.typing.progress, &self.typing.caret);
        let (lines, first, fit) = (caret.lines.get().unwrap_or(MAX_LINES), caret.first.get(), caret.clone());
        // The whole lines that fit, the lesson moved up so the cursor's line shows.
        let clip = div()
            .flex_none()
            .w_full()
            .max_w(px(TEXT_W + 2. * EDGE))
            .h(px(TEXT_LINE * lines as f32 + 2. * EDGE))
            .p(px(EDGE))
            .overflow_hidden()
            .child(lesson_text(p, cfg, caret, t).top(px(-TEXT_LINE * first as f32)));
        div()
            .id("typing")
            .flex_1()
            .min_h_0()
            .w_full()
            // Only a window too short for the indicators and one line scrolls.
            .overflow_y_scroll()
            .p(px(sp::S24))
            .flex()
            .flex_col()
            .gap(px(sp::S24))
            .child(indicators(d, cfg, t))
            // The lesson in the middle of the space left under the indicators, measured for
            // the lines the next frame shows.
            .child(
                div()
                    .id("lesson-room")
                    .on_prepaint(move |room, window, _| {
                        let n = Some(fit_lines(room.bounds.size.height / px(TEXT_LINE)));
                        if fit.lines.replace(n) != n {
                            window.request_animation_frame();
                        }
                    })
                    .flex_1()
                    .min_h(px(TEXT_LINE))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .items_center()
                    .child(clip),
            )
            .into_any_element()
    }
}

/// keybr's indicator rows. Guided and Common Words lessons show the letters; Numbers and
/// Source Code lessons the digits or symbols they drill, all unlocked.
fn indicators(d: &Data, cfg: &Typing, t: &Tokens) -> gpui::Div {
    let unit = cfg.speed_unit.as_str();
    let (speed, speed_d) = metric(&d.lessons, |l| l.cpm());
    let (acc, acc_d) = metric(&d.lessons, |l| l.accuracy() * 100.);
    let (score, score_d) = metric(&d.lessons, |l| l.score());
    let metrics = vec![
        nv("Speed", typing::speed(speed, unit), t.text, Some((typing::speed_delta(speed_d, unit), speed_d)), t),
        nv("Accuracy", format!("{acc:.2}%"), t.text, Some((signed(acc_d, 2, "%"), acc_d)), t),
        nv("Score", format!("{score:.0}"), t.text, Some((signed(score_d, 0, ""), score_d)), t),
    ];

    let guided = cfg.mode == "guided";
    let (stats, chips, focus) = match typing::mode_keys(&cfg.mode) {
        Some(chars) => {
            let stats = typing::text_stats(&d.lessons, Data::text_of(&cfg.mode), chars);
            let chips: Vec<gpui::Div> = chars.chars().map(|c| chip(&stats, cfg, c, true, false, t)).collect();
            (stats, chips, None)
        }
        None => {
            let stats = d.key_stats();
            let keys = typing::lesson_keys(&stats, cfg);
            let focus = keys.focus.filter(|_| guided);
            let chips = typing::letter_order(cfg.keyboard_order).into_iter().map(|c| chip(&stats, cfg, c, !guided || keys.included.contains(&c), focus == Some(c), t)).collect();
            (stats, chips, focus)
        }
    };
    let keys = div().flex().flex_wrap().gap(px(sp::S2)).children(chips).into_any_element();
    let current = match focus {
        Some(f) => current_key(&stats, cfg, f, t),
        None => vec![div().text_color(t.text_muted).child("All keys are unlocked.").into_any_element()],
    };

    let streaks = typing::streaks(&d.lessons);
    let streaks = if streaks.is_empty() {
        "No accuracy streaks.".to_string()
    } else {
        let one = |(level, n): &(f64, usize)| format!("{} with {:.0}% accuracy.", if *n == 1 { "One lesson".into() } else { format!("{n} lessons") }, level * 100.);
        streaks.iter().map(one).collect::<Vec<_>>().join(" ")
    };

    let day = |at: u64| win::local_time_of(at).chars().take(10).collect::<String>();
    let today = day(unix_now());
    let today_ms: f64 = d.lessons.iter().rev().take_while(|l| day(l.at) == today).map(|l| l.time).sum();
    let goal = today_ms / (cfg.daily_goal.max(1) as f64 * 60000.);
    let goal_bar = div()
        .flex_1()
        .max_w(px(GOAL_W))
        .h(px(GOAL_H))
        .rounded(px(r::XS))
        .border_1()
        .border_color(t.border)
        .child(div().h_full().w(relative(goal.min(1.) as f32)).rounded(px(r::XS)).bg(t.accent));

    div()
        .flex()
        .flex_col()
        .gap(px(sp::S8))
        .text_size(px(ts::BODY_SM))
        .child(row("Metrics", metrics, t))
        .child(row("All keys", vec![keys], t))
        .child(row("Current key", current, t))
        .child(row("Accuracy", vec![div().text_color(t.text).child(streaks).into_any_element()], t))
        .when(cfg.daily_goal > 0, |c| {
            let label = div().text_color(t.text).child(format!("{:.0}%/{} minutes", goal * 100., cfg.daily_goal)).into_any_element();
            c.child(row("Daily goal", vec![label, goal_bar.into_any_element()], t))
        })
}

/// The focus key, its last and top speed against the target, and its learning rate.
fn current_key(stats: &HashMap<char, KeyStat>, cfg: &Typing, f: char, t: &Tokens) -> Vec<AnyElement> {
    let mut out = vec![chip(stats, cfg, f, true, true, t).into_any_element()];
    let (k, unit) = (stats.get(&f), cfg.speed_unit.as_str());
    let conf = |best| typing::confidence(stats, f, cfg.target_wpm, best);
    // A key's time to type in ms, as characters per minute.
    let cpm = |ms: f64| ms_to_wpm(ms) * 5.;
    match (k.and_then(|k| k.filtered), k.and_then(|k| k.best)) {
        (Some(last), Some(best)) => {
            let pct = |c: Option<f64>| c.map_or(String::new(), |c| format!(" ({:.0}%)", c * 100.));
            out.push(nv("Last speed", format!("{}{}", typing::speed(cpm(last), unit), pct(conf(false))), t.text, None, t));
            out.push(nv("Top speed", format!("{}{}", typing::speed(cpm(best), unit), pct(conf(true))), t.text, None, t));
            let (rate, color) = match k.and_then(typing::learning_rate) {
                Some(x) => (format!("{}/lesson", typing::speed_delta(x * 5., unit)), if x >= 0. { Tint::Web.hue(t) } else { t.danger }),
                None => ("Uncertain".into(), t.text),
            };
            out.push(nv("Learning rate", rate, color, None, t));
        }
        _ => out.push(div().text_color(t.text_muted).child("Not calibrated, need more samples.").into_any_element()),
    }
    out
}

/// How a position of the lesson looks.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Mark {
    /// Typed right the first time.
    Hit,
    /// Typed, after a mistake.
    Miss,
    /// A wrong key waiting for Backspace.
    Garbage,
    /// The next key.
    Cursor,
    /// Not typed yet.
    Next,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Glyph {
    ch: char,
    mark: Mark,
}

/// The lesson as it shows: the positions done, the wrong keys waiting before the cursor (shown
/// only when they pile up, without `stop_on_error`) and the rest.
fn glyphs(p: &Progress) -> Vec<Glyph> {
    let pos = p.pos();
    let mut out = Vec::with_capacity(p.text.len() + p.garbage.len());
    for (i, &ch) in p.text.iter().enumerate() {
        if i == pos && !p.rules.stop_on_error {
            out.extend(p.garbage.iter().map(|g| Glyph { ch: g.char, mark: Mark::Garbage }));
        }
        let mark = match i.cmp(&pos) {
            std::cmp::Ordering::Less if p.hits[i].miss => Mark::Miss,
            std::cmp::Ordering::Less => Mark::Hit,
            std::cmp::Ordering::Equal => Mark::Cursor,
            std::cmp::Ordering::Greater => Mark::Next,
        };
        out.push(Glyph { ch, mark });
    }
    out
}

/// Each word with its trailing space, so a line breaks only after one.
fn split_words(g: &[Glyph]) -> Vec<&[Glyph]> {
    let (mut words, mut start) = (vec![], 0);
    for (i, c) in g.iter().enumerate() {
        if c.ch == ' ' || i + 1 == g.len() {
            words.push(&g[start..=i]);
            start = i + 1;
        }
    }
    words
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    Block,
    Box,
    Line,
    Underline,
}

impl Shape {
    fn of(name: &str) -> Self {
        match name {
            "block" => Shape::Block,
            "line" => Shape::Line,
            "underline" => Shape::Underline,
            _ => Shape::Box,
        }
    }
}

/// How a space is drawn: keybr's bullet, its bar (a low line) or nothing, and whether it shows.
/// Only characters every offered font has: one the font lacks is drawn from a fallback font,
/// whose metrics move that line (U+2581 for the bar did). "None" is a bullet drawn clear, so
/// the space keeps a character's width in every font.
fn space_glyph(whitespace: &str) -> (char, bool) {
    match whitespace {
        "bar" => ('_', true),
        "none" => ('·', false),
        _ => ('·', true),
    }
}

/// Some of a lesson's positions as one text, each in the colour of its mark.
fn run(g: &[Glyph], (space, visible): (char, bool), shape: Shape, t: &Tokens) -> StyledText {
    let color = |c: Hsla| HighlightStyle { color: Some(c), ..Default::default() };
    let (mut s, mut highlights) = (String::new(), vec![]);
    for c in g {
        let shown = if c.ch == ' ' { space } else { c.ch };
        let range = s.len()..s.len() + shown.len_utf8();
        s.push(shown);
        let style = match c.mark {
            // A hidden space stays clear whatever its mark (a wrong one keeps its wash). A clear
            // colour would be blended into the text colour, so it fades out instead.
            _ if c.ch == ' ' && !visible => HighlightStyle { fade_out: Some(1.), background_color: (c.mark == Mark::Miss).then(|| alpha(t.danger, 0.18)), ..Default::default() },
            Mark::Hit => color(t.text_faint),
            Mark::Miss => HighlightStyle { color: Some(t.danger), background_color: Some(alpha(t.danger, 0.18)), ..Default::default() },
            Mark::Garbage => HighlightStyle { color: Some(t.text), background_color: Some(alpha(t.danger, 0.4)), ..Default::default() },
            // The block hides its character, so it is drawn in the colour made for a fill.
            Mark::Cursor => color(if shape == Shape::Block { t.accent_text } else { t.text }),
            Mark::Next if c.ch == ' ' => color(t.text_faint),
            Mark::Next => continue,
        };
        highlights.push((range, style));
    }
    StyledText::new(s).with_highlights(highlights)
}

/// How many whole lesson lines fit in a space `room` lines tall: one to `MAX_LINES`.
fn fit_lines(room: f32) -> usize {
    (room.floor() as usize).clamp(1, MAX_LINES)
}

/// The first lesson line shown when `lines` of its `total` fit and the cursor is on line
/// `cursor`: the line before the cursor's stays in view (when two fit), and at the end the
/// last lines fill the box.
fn first_line(cursor: usize, total: usize, lines: usize) -> usize {
    cursor.saturating_sub(usize::from(lines > 1)).min(total.saturating_sub(lines))
}

/// The lesson in large type in the chosen font, spaces as the chosen mark: typed letters
/// faint, wrong ones in `danger`, the next one under the cursor. Each word wraps as a whole
/// with its trailing space, and full lines are spread to both edges. The cursor is drawn under the text by `Caret`, at the place the
/// cursor character was laid out, so it can glide there.
fn lesson_text(p: &Progress, cfg: &Typing, caret: &Rc<Caret>, t: &Tokens) -> gpui::Div {
    let (shape, space) = (Shape::of(&cfg.cursor), space_glyph(&cfg.whitespace));
    let font = if cfg.font.is_empty() { FONT_MONO.to_string() } else { cfg.font.clone() };
    let glyphs = glyphs(p);
    // A run of glyphs; the cursor character is a box of its own to be found, the rest text on
    // either side of it.
    let piece = |w: &[Glyph]| match w.iter().position(|g| g.mark == Mark::Cursor) {
        Some(i) => {
            let caret = caret.clone();
            let at = div().id("caret").on_prepaint(move |p, _, _| caret.target.set(Some(p.bounds))).child(run(&w[i..=i], space, shape, t));
            div().flex().flex_none().when(i > 0, |d| d.child(run(&w[..i], space, shape, t))).child(at).when(i + 1 < w.len(), |d| d.child(run(&w[i + 1..], space, shape, t)))
        }
        None => div().flex_none().child(run(w, space, shape, t)),
    };
    // A word grows to share its line's free width, and the growth goes to its trailing space,
    // which stays centred in the wider gap: full lines reach both edges.
    let words = split_words(&glyphs).into_iter().map(|w| match w.split_last() {
        Some((last, body)) if last.ch == ' ' => {
            div().flex().flex_grow(1.).child(piece(body)).child(div().flex().flex_grow(1.).justify_center().child(piece(&w[w.len() - 1..])))
        }
        _ => div().flex().flex_grow(1.).child(piece(w)),
    });
    let (caret, glide, color) = (caret.clone(), cfg.smooth_cursor, t.accent);
    let cursor = canvas(|_, _, _| (), move |lesson, (), window, cx| caret.paint(lesson, shape, glide, color, window, cx)).absolute().size_full();
    // The last line is not stretched: this spacer takes nearly all of its free width.
    let end = div().flex_grow(10000.);
    div()
        .relative()
        .w_full()
        .max_w(px(TEXT_W))
        .flex()
        .flex_wrap()
        .font_family(font)
        .text_size(px(TEXT_SIZE))
        .line_height(px(TEXT_LINE))
        .text_color(t.text)
        .child(cursor)
        .children(words)
        .child(end)
}

/// The cursor on screen. The cursor character's box is found while the frame is prepared
/// (`target`), and the cursor drawn after, under the text: it jumps there, or glides from where
/// it was in the time keybr takes (a character at 120 wpm). Its line picks the lesson lines
/// shown around it.
#[derive(Default)]
pub struct Caret {
    target: Cell<Option<Bounds<Pixels>>>,
    /// The glide, in the lesson's own coordinates, so the cursor moves with the text.
    from: Cell<Option<Bounds<Pixels>>>,
    to: Cell<Option<Bounds<Pixels>>>,
    since: Cell<Option<Instant>>,
    /// A new lesson: the cursor appears at its place instead of gliding there.
    snap: Cell<bool>,
    /// How many lesson lines fit under the indicators, as last measured.
    lines: Cell<Option<usize>>,
    /// The first lesson line shown: the lesson moves up this many lines in its clip.
    first: Cell<usize>,
}

const GLIDE: Duration = Duration::from_millis(100);

impl Caret {
    /// Where the cursor is `now`.
    fn here(&self, now: Instant) -> Option<Bounds<Pixels>> {
        let to = self.to.get()?;
        let (Some(from), Some(since)) = (self.from.get(), self.since.get()) else { return Some(to) };
        let k = (now.saturating_duration_since(since).as_secs_f32() / GLIDE.as_secs_f32()).min(1.);
        let lerp = |a: Pixels, b: Pixels| a + (b - a) * k;
        Some(Bounds::new(point(lerp(from.origin.x, to.origin.x), lerp(from.origin.y, to.origin.y)), gpui::size(lerp(from.size.width, to.size.width), lerp(from.size.height, to.size.height))))
    }

    /// Where to draw the cursor for a character laid out at `target`, and whether it is still
    /// on its way (so the next frame is wanted).
    fn place(&self, target: Bounds<Pixels>, now: Instant, glide: bool) -> (Bounds<Pixels>, bool) {
        let (snap, here) = (self.snap.take(), self.here(now));
        if !glide || snap || here.is_none() {
            self.from.set(None);
            self.to.set(Some(target));
            self.since.set(None);
            return (target, false);
        }
        if self.to.get() != Some(target) {
            self.from.set(here);
            self.to.set(Some(target));
            self.since.set(Some(now));
        }
        (self.here(now).unwrap_or(target), self.since.get().is_some_and(|s| now.saturating_duration_since(s) < GLIDE))
    }

    /// Draws the cursor in the `lesson`'s box, and picks the lines the next frame shows.
    fn paint(&self, lesson: Bounds<Pixels>, shape: Shape, glide: bool, color: Hsla, window: &mut Window, cx: &mut App) {
        // No cursor character this frame (the lesson ended): the next place is a fresh start.
        let Some(target) = self.target.take() else { return self.to.set(None) };
        let target = target - lesson.origin;
        let line = |y: Pixels| (y / px(TEXT_LINE)).round() as usize;
        let first = first_line(line(target.origin.y), line(lesson.size.height), self.lines.get().unwrap_or(MAX_LINES));
        let shift = self.first.replace(first) != first;
        let (b, moving) = self.place(target, Instant::now(), glide && !cx.reduce_motion());
        if moving || shift {
            window.request_animation_frame();
        }
        let b = b + lesson.origin;
        let edge = px(EDGE);
        let quad = match shape {
            Shape::Block => PaintQuad::new(b).background(color).corner_radii(px(r::XS)),
            Shape::Box => PaintQuad::new(Bounds::new(point(b.origin.x - edge, b.origin.y - edge), gpui::size(b.size.width + edge * 2., b.size.height + edge * 2.))).border_widths(px(1.5)).border_color(color).corner_radii(px(r::XS)),
            Shape::Line => PaintQuad::new(Bounds::new(point(b.origin.x - edge, b.origin.y), gpui::size(edge, b.size.height))).background(color),
            Shape::Underline => PaintQuad::new(Bounds::new(point(b.origin.x, b.origin.y + b.size.height - edge), gpui::size(b.size.width, edge))).background(color),
        };
        window.paint_quad(quad);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::Modifiers;

    #[test]
    fn metrics_compare_the_last_lesson_with_the_average_before() {
        let lesson = |wpm: f64| Lesson { at: 0, text: typing::Text::Generated, length: (wpm * 5.) as u32, time: 60000., errors: 0, histogram: vec![] };
        assert_eq!(metric(&[], |l| l.cpm()), (0., 0.));
        assert_eq!(metric(&[lesson(40.), lesson(50.), lesson(60.)], |l| l.cpm()), (300., 75.));
        assert_eq!(signed(-8.284, 2, "%"), "−8.28%");
    }

    #[test]
    fn keys_type_and_take_back() {
        let key = |key: &str, ch: Option<&str>, control: bool, alt: bool| Keystroke { modifiers: Modifiers { control, alt, ..Default::default() }, key: key.into(), key_char: ch.map(Into::into) };
        assert_eq!(edit(&key("space", Some(" "), false, false)), Some(Edit::Text(" ".into())));
        assert_eq!(edit(&key("backspace", None, false, false)), Some(Edit::Back));
        assert_eq!(edit(&key("backspace", None, true, false)), Some(Edit::BackWord));
        // AltGr types; Ctrl shortcuts, Enter and arrows are not the lesson's.
        assert_eq!(edit(&key("e", Some("€"), true, true)), Some(Edit::Text("€".into())));
        assert_eq!(edit(&key("c", Some("c"), true, false)), None);
        assert_eq!(edit(&key("enter", Some("\n"), false, false)), None);
        assert_eq!(edit(&key("left", None, false, false)), None);
    }

    #[test]
    fn the_text_shows_what_was_typed_and_what_waits() {
        let marks = |g: &[Glyph]| g.iter().map(|g| format!("{}{}", g.ch, match g.mark { Mark::Hit => "+", Mark::Miss => "-", Mark::Garbage => "*", Mark::Cursor => "|", Mark::Next => "" })).collect::<String>();
        // Wrong keys that pile up show before the cursor; a forgiving, stopping lesson hides them.
        let mut p = Progress::new("ab cd", Rules { stop_on_error: false, forgive_errors: false, space_skips_words: false });
        p.key('a', 0.);
        p.key('x', 100.);
        assert_eq!(marks(&glyphs(&p)), "a+x*b| cd");
        let mut p = Progress::new("ab cd", Rules { stop_on_error: true, forgive_errors: true, space_skips_words: false });
        p.key('a', 0.);
        p.key('x', 100.);
        p.key('b', 200.);
        assert_eq!(marks(&glyphs(&p)), "a+b- |cd");
    }

    #[test]
    fn words_wrap_with_their_space() {
        let p = Progress::new("ab cd e", Rules::default());
        let g = glyphs(&p);
        let words: Vec<String> = split_words(&g).iter().map(|w| w.iter().map(|g| g.ch).collect()).collect();
        assert_eq!(words, ["ab ", "cd ", "e"]);
        assert_eq!(split_words(&[]).len(), 0);
    }

    #[test]
    fn options_are_read_by_name() {
        assert_eq!(space_glyph("bullet"), ('·', true));
        assert_eq!(space_glyph("bar"), ('_', true));
        assert_eq!(space_glyph("none"), ('·', false));
        assert_eq!([Shape::of("block"), Shape::of("box"), Shape::of("line"), Shape::of("underline"), Shape::of("?")], [Shape::Block, Shape::Box, Shape::Line, Shape::Underline, Shape::Box]);
    }

    #[test]
    fn only_options_that_shape_the_text_start_a_new_lesson() {
        let base = Typing::default();
        let same = |c: Typing| same_lesson(&base, &c);
        assert!(same(Typing { cursor: "line".into(), stop_on_error: false, speed_unit: "cpm".into(), font: "Consolas".into(), ..base.clone() }));
        assert!(!same(Typing { mode: "numbers".into(), ..base.clone() }));
        assert!(!same(Typing { target_wpm: 40., ..base.clone() }));
        assert!(!same(Typing { capitals: 20, ..base.clone() }));
        assert!(!same(Typing { lesson_letters: 200, ..base.clone() }));
    }

    #[test]
    fn the_lesson_shows_the_whole_lines_that_fit_one_to_three() {
        // The space under the indicators, in lines: below one still shows the cursor's line.
        assert_eq!([0., 0.4, 1.9, 2., 3.7, 9.].map(fit_lines), [1, 1, 1, 2, 3, 3]);
    }

    #[test]
    fn the_cursor_line_stays_in_view() {
        let firsts = |total: usize, lines: usize| (0..total).map(|c| first_line(c, total, lines)).collect::<Vec<_>>();
        // Three lines of five: the cursor starts on the top line, stays on the second in the
        // middle, and the last three lines fill the box at the end.
        assert_eq!(firsts(5, 3), [0, 0, 1, 2, 2]);
        assert_eq!(firsts(4, 2), [0, 0, 1, 2]);
        // A lesson shorter than the box never moves.
        assert_eq!(firsts(2, 3), [0, 0]);
        // One line: the cursor's.
        assert_eq!(firsts(3, 1), [0, 1, 2]);
    }

    #[test]
    fn the_cursor_glides_in_a_tenth_of_a_second_or_jumps() {
        let at = |x: f32| Bounds::new(point(gpui::px(x), gpui::px(0.)), gpui::size(gpui::px(10.), gpui::px(20.)));
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let c = Caret::default();
        // The first place, and a new lesson's, are jumps.
        assert_eq!(c.place(at(0.), t0, true), (at(0.), false));
        // Then it glides to the next, halfway after 50 ms, there after 100.
        assert_eq!(c.place(at(10.), ms(0), true), (at(0.), true));
        assert_eq!(c.place(at(10.), ms(50), true), (at(5.), true));
        assert_eq!(c.place(at(10.), ms(100), true), (at(10.), false));
        // A new key mid-glide leaves from where the cursor is.
        c.place(at(20.), ms(200), true);
        assert_eq!(c.place(at(30.), ms(250), true).0, at(15.));
        // Jumping: no glide. A restart: no glide either.
        assert_eq!(c.place(at(40.), ms(260), false), (at(40.), false));
        c.snap.set(true);
        assert_eq!(c.place(at(0.), ms(270), true), (at(0.), false));
    }
}
