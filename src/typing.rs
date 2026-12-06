//! Typing Practice's lessons, ported from keybr.com. Each lesson is kept the way keybr exports
//! it (length, time, errors and a per-character histogram), and every key's speed is rebuilt
//! from those lessons through keybr's exponential filter. Keys unlock in keybr's English order
//! as each reaches the target speed, and every lesson drills the weakest key. Words come from
//! keybr's English list (`assets/typing-words-en.json`), with pseudo-words when too few fit.
//! Numbers and Source Code lessons come from keybr's number and C/C++ generators. Lessons are
//! typed through keybr's text input rules (`Progress`), and saved to `typing.json` beside
//! `config.toml`; the options are `[typing]` there.

use std::{collections::HashMap, path::PathBuf, sync::OnceLock};

use serde::{Deserialize, Serialize};

use crate::config::Typing;

/// keybr's English letter order: the first six start unlocked, the rest unlock by speed.
pub const LETTERS: &str = "eniarltosudycghpmkbwfzvxqj";
const MIN_KEYS: usize = 6;
/// keybr's filter factor for a key's time to type.
const ALPHA: f64 = 0.1;
/// A gap longer than this is a pause, not a key's speed.
const MAX_KEY_MS: f64 = 5000.;
/// Common Words draws from the most frequent words of the list.
const COMMON: usize = 300;
/// keybr fits a key's learning rate to its last 30 lessons.
const RATE_SAMPLES: usize = 30;

/// What a lesson's text was, as keybr names it (`textType`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Text {
    /// Guided lessons.
    #[default]
    Generated,
    /// Common words.
    Natural,
    Numbers,
    Code,
}

impl Text {
    /// Letter lessons feed the keys' speeds; numbers and code do not.
    pub fn letters(self) -> bool {
        matches!(self, Text::Generated | Text::Natural)
    }
}

/// One character's share of a lesson: correct and wrong presses and its mean time to type
/// (0 when no press was timed).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub c: char,
    pub hits: u32,
    pub misses: u32,
    pub ms: f64,
}

/// A finished lesson, as keybr records a result.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lesson {
    /// Unix seconds.
    pub at: u64,
    pub text: Text,
    /// Characters typed.
    pub length: u32,
    /// Milliseconds from the first key to the last.
    pub time: f64,
    pub errors: u32,
    pub histogram: Vec<Sample>,
}

impl Lesson {
    /// Characters per minute.
    pub fn cpm(&self) -> f64 {
        if self.time > 0. { self.length as f64 / (self.time / 1000.) * 60. } else { 0. }
    }
    pub fn accuracy(&self) -> f64 {
        if self.length > 0 { (self.length.saturating_sub(self.errors)) as f64 / self.length as f64 } else { 0. }
    }
    /// keybr's score: speed times distinct characters, over errors plus one, by length.
    pub fn score(&self) -> f64 {
        self.cpm() * self.histogram.len() as f64 / (self.errors as f64 + 1.) * (self.length as f64 / 50.)
    }
}

/// `typing.json`: every lesson, oldest first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Data {
    pub lessons: Vec<Lesson>,
}

/// One lesson's point for a key: its index in `Data::lessons`, the time to type that lesson
/// and the filtered time after it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeySample {
    pub lesson: usize,
    pub ms: f64,
    pub filtered: f64,
}

/// A key's speed over every letter lesson.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KeyStat {
    /// Filtered and best filtered milliseconds per keystroke.
    pub filtered: Option<f64>,
    pub best: Option<f64>,
    pub hits: u32,
    pub misses: u32,
    pub samples: Vec<KeySample>,
}

/// The guided lesson's keys: unlocked (by speed, or by hand: `forced`) and the one to drill.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Keys {
    pub included: Vec<char>,
    pub forced: Vec<char>,
    pub focus: Option<char>,
}

fn path() -> PathBuf {
    crate::config::dir().join("typing.json")
}

pub fn load() -> Data {
    std::fs::read_to_string(path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn save(d: &Data) -> Result<(), String> {
    let text = serde_json::to_string(d).map_err(|e| e.to_string())?;
    std::fs::write(path(), text).map_err(|e| format!("Could not save typing practice: {e}"))
}

/// Words per minute -> milliseconds per character (a word is five characters).
pub fn wpm_to_ms(wpm: f64) -> f64 {
    60000. / (wpm * 5.)
}

pub fn ms_to_wpm(ms: f64) -> f64 {
    60000. / (ms * 5.)
}

/// A speed in characters per minute, shown in `[typing] speed_unit`: "58.2wpm", "291cpm",
/// "0.97wps" or "4.85cps".
pub fn speed(cpm: f64, unit: &str) -> String {
    match unit {
        "cpm" => format!("{cpm:.0}cpm"),
        "wps" => format!("{:.2}wps", cpm / 300.),
        "cps" => format!("{:.2}cps", cpm / 60.),
        _ => format!("{:.1}wpm", cpm / 5.),
    }
}

/// A change of speed in characters per minute, signed, in the user's unit: "+1.2wpm".
pub fn speed_delta(cpm: f64, unit: &str) -> String {
    format!("{}{}", if cpm >= 0. { "+" } else { "−" }, speed(cpm.abs(), unit))
}

/// The keys a Numbers lesson drills, and the symbols a Source Code lesson does (keybr's
/// `Letter.digits` and `Letter.programming`).
pub const DIGITS: &str = "0123456789";
pub const SYMBOLS: &str = "(){}\"',;[]:.=+-*/%|&!?<>_#@$^~\\`";

/// The letter order's counterpart in Numbers and Source Code lessons: the keys they drill.
pub fn mode_keys(mode: &str) -> Option<&'static str> {
    match mode {
        "numbers" => Some(DIGITS),
        "code" => Some(SYMBOLS),
        _ => None,
    }
}

/// The letter order: by frequency, or home row, top row, then the rest (each row
/// still by frequency) with `keyboard_order`.
pub fn letter_order(keyboard_order: bool) -> Vec<char> {
    let mut v: Vec<char> = LETTERS.chars().collect();
    if keyboard_order {
        v.sort_by_key(|c| if "asdfghjkl".contains(*c) { 0 } else if "qwertyuiop".contains(*c) { 1 } else { 2 });
    }
    v
}

/// Every letter's speed, replayed lesson by lesson through keybr's filter.
pub fn key_stats(lessons: &[Lesson]) -> HashMap<char, KeyStat> {
    stats_of(lessons, |l| l.text.letters(), LETTERS)
}

/// The speed of each of `chars` over the lessons of one text type (digits in Numbers lessons,
/// symbols in Source Code lessons).
pub fn text_stats(lessons: &[Lesson], text: Text, chars: &str) -> HashMap<char, KeyStat> {
    stats_of(lessons, |l| l.text == text, chars)
}

fn stats_of(lessons: &[Lesson], keep: impl Fn(&Lesson) -> bool, chars: &str) -> HashMap<char, KeyStat> {
    let mut out: HashMap<char, KeyStat> = HashMap::new();
    for (i, l) in lessons.iter().enumerate().filter(|(_, l)| keep(l)) {
        for s in &l.histogram {
            if !chars.contains(s.c) {
                continue;
            }
            let k = out.entry(s.c).or_default();
            k.hits += s.hits;
            k.misses += s.misses;
            if s.ms > 0. && s.ms < MAX_KEY_MS {
                let f = k.filtered.map_or(s.ms, |f| f + ALPHA * (s.ms - f));
                k.filtered = Some(f);
                k.best = Some(k.best.map_or(f, |b| b.min(f)));
                k.samples.push(KeySample { lesson: i, ms: s.ms, filtered: f });
            }
        }
    }
    out
}

/// A key's speed as a share of the target (1 = at target); its best ever with `best`.
pub fn confidence(stats: &HashMap<char, KeyStat>, key: char, target_wpm: f64, best: bool) -> Option<f64> {
    let k = stats.get(&key)?;
    let t = if best { k.best } else { k.filtered }?;
    Some(wpm_to_ms(target_wpm) / t)
}

/// keybr's guided rule: six keys, then `unlock_more` forced ones, then every key that once
/// reached the target, then one new key once all included keys have (or, with
/// `recover_keys`, once all are above it now). The focus is the weakest included key.
pub fn lesson_keys(stats: &HashMap<char, KeyStat>, cfg: &Typing) -> Keys {
    let conf = |k: char, best: bool| confidence(stats, k, cfg.target_wpm, best).unwrap_or(0.);
    let max = MIN_KEYS + cfg.unlock_more as usize;
    let mut keys = Keys::default();
    for k in letter_order(cfg.keyboard_order) {
        let n = keys.included.len();
        if n < MIN_KEYS {
            keys.included.push(k);
        } else if n < max {
            keys.included.push(k);
            keys.forced.push(k);
        } else if conf(k, true) >= 1. || keys.included.iter().all(|&i| conf(i, !cfg.recover_keys) >= 1.) {
            keys.included.push(k);
        }
    }
    let weak = |k: char| conf(k, !cfg.recover_keys);
    keys.focus = keys.included.iter().copied().filter(|&k| weak(k) < 1.).min_by(|a, b| weak(*a).total_cmp(&weak(*b)));
    keys
}

/// keybr's learning rate: words per minute gained per lesson over the key's last 30 lessons,
/// only when the fit explains at least half their spread.
/// ponytail: straight-line fit; keybr fits up to a cubic over the latest unbroken session.
pub fn learning_rate(stat: &KeyStat) -> Option<f64> {
    let s = &stat.samples[stat.samples.len().saturating_sub(RATE_SAMPLES)..];
    if s.len() < 5 {
        return None;
    }
    let ys: Vec<f64> = s.iter().map(|k| ms_to_wpm(k.filtered)).collect();
    let n = ys.len() as f64;
    let (mx, my) = ((n - 1.) / 2., ys.iter().sum::<f64>() / n);
    let (mut sxy, mut sxx, mut syy) = (0., 0., 0.);
    for (i, y) in ys.iter().enumerate() {
        let (dx, dy) = (i as f64 - mx, y - my);
        sxy += dx * dy;
        sxx += dx * dx;
        syy += dy * dy;
    }
    let r2 = if syy == 0. { 1. } else { sxy * sxy / (sxx * syy) };
    (r2 >= 0.5).then_some(sxy / sxx)
}

/// keybr's accuracy streaks: lessons in a row up to the latest at 100%, 97% and 95%
/// accuracy; a looser level shows only when it runs longer than the stricter one.
pub fn streaks(lessons: &[Lesson]) -> Vec<(f64, usize)> {
    let mut out: Vec<(f64, usize)> = vec![];
    for level in [1., 0.97, 0.95] {
        let n = lessons.iter().rev().take_while(|l| l.accuracy() >= level - 1e-9).count();
        if n > out.last().map_or(0, |s| s.1) {
            out.push((level, n));
        }
    }
    out
}

impl Data {
    pub fn key_stats(&self) -> HashMap<char, KeyStat> {
        key_stats(&self.lessons)
    }

    /// A new lesson for the current mode and options.
    pub fn new_text(&self, cfg: &Typing, rng: &mut Rng) -> String {
        let pool = match cfg.mode.as_str() {
            "numbers" => return numbers_text(rng),
            "code" => return code_text(rng),
            "words" => words()[..COMMON].to_vec(),
            _ => {
                let keys = lesson_keys(&self.key_stats(), cfg);
                word_pool(words(), &keys.included, keys.focus, cfg.natural_words, rng)
            }
        };
        make_text(&pool, cfg, rng)
    }

    /// The text type a lesson in `mode` is recorded as.
    pub fn text_of(mode: &str) -> Text {
        match mode {
            "words" => Text::Natural,
            "numbers" => Text::Numbers,
            "code" => Text::Code,
            _ => Text::Generated,
        }
    }

    /// Folds a finished lesson in: per character, its correct and wrong presses and its mean
    /// time over the timed correct ones.
    pub fn record(&mut self, hits: &[Hit], ms: f64, at: u64, text: Text) -> Lesson {
        let mut histogram: Vec<Sample> = vec![];
        let mut timed: HashMap<char, (f64, u32)> = HashMap::new();
        for h in hits {
            let i = histogram.iter().position(|s| s.c == h.char).unwrap_or_else(|| {
                histogram.push(Sample { c: h.char, hits: 0, misses: 0, ms: 0. });
                histogram.len() - 1
            });
            if h.miss {
                histogram[i].misses += 1;
            } else {
                histogram[i].hits += 1;
                if let Some(t) = h.ms.filter(|t| *t > 0. && *t < MAX_KEY_MS) {
                    let e = timed.entry(h.char).or_default();
                    e.0 += t;
                    e.1 += 1;
                }
            }
        }
        for s in &mut histogram {
            if let Some((sum, n)) = timed.get(&s.c) {
                s.ms = sum / *n as f64;
            }
        }
        histogram.sort_by_key(|s| s.c);
        let lesson = Lesson { at, text, length: hits.len() as u32, time: ms, errors: hits.iter().filter(|h| h.miss).count() as u32, histogram };
        self.lessons.push(lesson.clone());
        lesson
    }
}

/// keybr's export (Profile → Download Data): its results as lessons, oldest first.
pub fn import_keybr(json: &str) -> Result<Vec<Lesson>, String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Hist {
        code_point: u32,
        hit_count: u32,
        miss_count: u32,
        time_to_type: f64,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Result {
        text_type: String,
        time_stamp: String,
        length: u32,
        time: f64,
        errors: u32,
        histogram: Vec<Hist>,
    }
    let results: Vec<Result> = serde_json::from_str(json).map_err(|e| format!("Not a keybr export: {e}"))?;
    let mut out: Vec<Lesson> = results
        .into_iter()
        .filter_map(|r| {
            let text = match r.text_type.as_str() {
                "generated" => Text::Generated,
                "natural" => Text::Natural,
                "numbers" => Text::Numbers,
                "code" => Text::Code,
                _ => return None,
            };
            let histogram = r.histogram.into_iter().filter_map(|h| Some(Sample { c: char::from_u32(h.code_point)?, hits: h.hit_count, misses: h.miss_count, ms: h.time_to_type })).collect();
            Some(Lesson { at: iso_to_unix(&r.time_stamp)?, text, length: r.length, time: r.time, errors: r.errors, histogram })
        })
        .collect();
    out.sort_by_key(|l| l.at);
    Ok(out)
}

/// "2025-07-26T06:17:16.000Z" -> Unix seconds.
fn iso_to_unix(s: &str) -> Option<u64> {
    let n = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, m, d, hh, mm, ss) = (n(0..4)?, n(5..7)?, n(8..10)?, n(11..13)?, n(14..16)?, n(17..19)?);
    // Days from the civil date (Howard Hinnant's algorithm).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let days = era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468;
    u64::try_from(days * 86400 + hh * 3600 + mm * 60 + ss).ok()
}

/// Adds lessons not already there (same time), keeping the oldest first.
pub fn merge(d: &mut Data, lessons: Vec<Lesson>) -> usize {
    let before = d.lessons.len();
    for l in lessons {
        if !d.lessons.iter().any(|o| o.at == l.at) {
            d.lessons.push(l);
        }
    }
    d.lessons.sort_by_key(|l| l.at);
    d.lessons.len() - before
}

// ---- text ------------------------------------------------------------------------------

/// keybr's English word list, most frequent first.
pub fn words() -> &'static [String] {
    static WORDS: OnceLock<Vec<String>> = OnceLock::new();
    WORDS.get_or_init(|| serde_json::from_str(include_str!("../assets/typing-words-en.json")).unwrap_or_default())
}

/// xorshift64*: lessons only need variety, not a crate.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed | 1)
    }
    pub fn from_time() -> Self {
        Self::new(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64))
    }
    /// In 0..1.
    pub fn next(&mut self) -> f64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11) as f64 / (1u64 << 53) as f64
    }
    pub fn index(&mut self, len: usize) -> usize {
        ((self.next() * len as f64) as usize).min(len.saturating_sub(1))
    }
}

/// Order-2 letter model over the word list: (previous two letters) -> (next, count); '$' ends.
/// ponytail: order 2 from the word list; keybr ships a trained order-4 model per language.
fn chain() -> &'static HashMap<(char, char), Vec<(char, u32)>> {
    static CHAIN: OnceLock<HashMap<(char, char), Vec<(char, u32)>>> = OnceLock::new();
    CHAIN.get_or_init(|| {
        let mut m: HashMap<(char, char), HashMap<char, u32>> = HashMap::new();
        for w in words() {
            let s: Vec<char> = "^^".chars().chain(w.chars()).chain(['$']).collect();
            for i in 2..s.len() {
                *m.entry((s[i - 2], s[i - 1])).or_default().entry(s[i]).or_default() += 1;
            }
        }
        m.into_iter().map(|(k, v)| (k, v.into_iter().collect())).collect()
    })
}

fn pseudo_word(allowed: &[char], focus: Option<char>, rng: &mut Rng) -> Option<String> {
    for _ in 0..100 {
        let mut w: Vec<char> = vec![];
        while w.len() < 10 {
            let n = w.len();
            let key = (if n >= 2 { w[n - 2] } else { '^' }, if n >= 1 { w[n - 1] } else { '^' });
            let options: Vec<&(char, u32)> = chain().get(&key).into_iter().flatten().filter(|(c, _)| allowed.contains(c) || (*c == '$' && n >= 3)).collect();
            let total: u32 = options.iter().map(|o| o.1).sum();
            if total == 0 {
                break;
            }
            let mut r = rng.next() * total as f64;
            let c = options.iter().find(|o| {
                r -= o.1 as f64;
                r < 0.
            });
            match c {
                Some((c, _)) if *c != '$' => w.push(*c),
                _ => break,
            }
        }
        if w.len() >= 3 && focus.is_none_or(|f| w.contains(&f)) {
            return Some(w.into_iter().collect());
        }
    }
    None
}

/// With `natural`, words of three letters or more that use only `included` and contain
/// `focus`, pseudo-words filling in up to 15; otherwise pseudo-words only (keybr's
/// "Prefer natural words").
pub fn word_pool(words: &[String], included: &[char], focus: Option<char>, natural: bool, rng: &mut Rng) -> Vec<String> {
    let fits = |w: &&String| w.len() > 2 && focus.is_none_or(|f| w.contains(f)) && w.chars().all(|c| included.contains(&c));
    let mut pool: Vec<String> = if natural { words.iter().filter(fits).take(1000).cloned().collect() } else { vec![] };
    let want = if natural { 15 } else { 100 };
    for _ in 0..want * 10 {
        if pool.len() >= want {
            break;
        }
        if let Some(w) = pseudo_word(included, focus, rng)
            && !pool.contains(&w)
        {
            pool.push(w);
        }
    }
    if pool.is_empty() {
        pool.push(focus.or(included.first().copied()).unwrap_or('e').to_string());
    }
    pool
}

/// Random words from the pool until `lesson_letters`: never the same word twice in a row
/// (each repeated `repeat_words` times), `capitals`% capitalised, `punctuation`% followed
/// by a mark, a capital after each full stop.
pub fn make_text(pool: &[String], cfg: &Typing, rng: &mut Rng) -> String {
    let mut out: Vec<String> = vec![];
    let (mut letters, mut last, mut sentence_start) = (0, usize::MAX, true);
    let (caps, punct) = (cfg.capitals.min(100) as f64 / 100., cfg.punctuation.min(100) as f64 / 100.);
    while letters < cfg.lesson_letters.max(10) as usize {
        let i = rng.index(pool.len());
        if pool.len() > 1 && i == last {
            continue;
        }
        last = i;
        for _ in 0..cfg.repeat_words.clamp(1, 5) {
            let mut w = pool[i].clone();
            letters += w.chars().count();
            if rng.next() < caps || (punct > 0. && sentence_start) {
                let mut c = w.chars();
                w = c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default();
            }
            sentence_start = false;
            if rng.next() < punct {
                let end = [".", ",", "?", "!", ";", ":"][rng.index(6)];
                w.push_str(end);
                sentence_start = matches!(end, "." | "?" | "!");
            }
            out.push(w);
        }
    }
    out.join(" ")
}

// ---- typing ----------------------------------------------------------------------------

/// One position's first attempt: the expected character, the time since the keystroke
/// before (None for the first), and whether it was wrong.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub char: char,
    pub ms: Option<f64>,
    pub miss: bool,
}

/// keybr's three text input options (`[typing] stop_on_error`, `forgive_errors` and
/// `space_skips_words`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    pub stop_on_error: bool,
    pub forgive_errors: bool,
    pub space_skips_words: bool,
}

impl From<&Typing> for Rules {
    fn from(c: &Typing) -> Self {
        Self { stop_on_error: c.stop_on_error, forgive_errors: c.forgive_errors, space_skips_words: c.space_skips_words }
    }
}

/// What a key did (keybr's `Feedback`): advanced cleanly, advanced after an error, or did not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feedback {
    Succeeded,
    Recovered,
    Failed,
}

/// A wrong key that did not move the cursor: kept until Backspace (or a forgiven pattern).
#[derive(Clone, Debug, PartialEq)]
pub struct Garbage {
    pub char: char,
    at: f64,
    ms: Option<f64>,
}

/// A wrong key pattern is forgiven when this many keys after it match the text (keybr's
/// `recoverBufferLength`), and at most this many wrong keys are kept (`garbageBufferLength`).
const RECOVER: usize = 3;
const GARBAGE: usize = 10;

/// A lesson being typed, keybr's `TextInput`: the keys so far become `hits` (one per position
/// reached, wrong when its first attempt was), wrong keys wait in `garbage`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    pub text: Vec<char>,
    pub rules: Rules,
    pub hits: Vec<Hit>,
    pub garbage: Vec<Garbage>,
    /// An error (or a Backspace) since the cursor last moved: the next position counts as a miss.
    typo: bool,
    /// When each hit happened, in ms.
    stamps: Vec<f64>,
    /// The last keystroke, for the time the next key took.
    last: Option<f64>,
}

impl Progress {
    pub fn new(text: &str, rules: Rules) -> Self {
        Self { text: text.chars().collect(), rules, ..Self::default() }
    }

    /// The cursor: how many positions are done.
    pub fn pos(&self) -> usize {
        self.hits.len()
    }

    pub fn done(&self) -> bool {
        !self.text.is_empty() && self.pos() >= self.text.len()
    }

    /// Milliseconds from the first position done to the last (keybr's lesson time).
    pub fn elapsed(&self) -> f64 {
        self.stamps.first().zip(self.stamps.last()).map_or(0., |(a, b)| b - a)
    }

    /// One position done, as keybr's `addStep`; a first position has no time to type.
    fn step(&mut self, char: char, at: f64, ms: Option<f64>, miss: bool) {
        if self.pos() < self.text.len() {
            self.hits.push(Hit { char, ms: if self.hits.is_empty() { None } else { ms }, miss });
            self.stamps.push(at);
        }
    }

    /// A character key at `now` ms: keybr's `appendChar`.
    /// ponytail: keybr also takes a curly quote for its straight one; lessons here are ASCII.
    pub fn key(&mut self, c: char, now: f64) -> Feedback {
        let ms = self.last.map(|l| now - l);
        self.last = Some(now);
        let Some(&expected) = self.text.get(self.pos()) else { return Feedback::Succeeded };
        let rules = self.rules;
        if expected != ' ' && c == ' ' {
            // Space skips the rest of the word, but not at its start unless an error is pending.
            if rules.space_skips_words && ((self.pos() > 0 && self.text[self.pos() - 1] != ' ') || self.typo) {
                self.skip_word(now);
                return Feedback::Recovered;
            }
            // Otherwise a space where none belongs is ignored, unless it is part of an error.
            if self.garbage.is_empty() && !self.typo {
                return Feedback::Succeeded;
            }
        }
        if expected == c && (rules.forgive_errors || self.garbage.is_empty()) {
            let typo = self.typo;
            self.step(expected, now, ms, typo);
            self.garbage.clear();
            self.typo = false;
            return if typo { Feedback::Recovered } else { Feedback::Succeeded };
        }
        self.typo = true;
        if (!rules.stop_on_error || rules.forgive_errors) && self.garbage.len() < GARBAGE {
            self.garbage.push(Garbage { char: c, at: now, ms });
        }
        if rules.forgive_errors && (self.replaced() || self.skipped()) { Feedback::Recovered } else { Feedback::Failed }
    }

    /// Backspace: takes back a wrong key, and marks the next position wrong.
    pub fn clear_char(&mut self) {
        self.garbage.pop();
        self.typo = true;
    }

    /// Ctrl+Backspace: takes back the wrong keys and the word's positions.
    pub fn clear_word(&mut self) {
        self.garbage.clear();
        while self.pos() > 0 && self.text[self.pos() - 1] != ' ' {
            self.hits.pop();
            self.stamps.pop();
        }
        self.typo = true;
    }

    /// The rest of the word, and its space, are done as misses (the space as a hit).
    fn skip_word(&mut self, at: f64) {
        while self.pos() < self.text.len() && self.text[self.pos()] != ' ' {
            self.step(self.text[self.pos()], at, Some(0.), true);
        }
        if self.pos() < self.text.len() {
            self.step(' ', at, Some(0.), false);
        }
        self.garbage.clear();
        self.typo = false;
    }

    /// `x` for `a` with the next three keys right: "xbcd" for "abcd".
    fn replaced(&mut self) -> bool {
        let n = self.pos();
        if n + RECOVER + 1 > self.text.len() || self.garbage.len() < RECOVER + 1 || (0..RECOVER).any(|i| self.text[n + i + 1] != self.garbage[i + 1].char) {
            return false;
        }
        self.recover(1);
        true
    }

    /// `a` left out with the next three keys right: "bcd" for "abcd".
    fn skipped(&mut self) -> bool {
        let n = self.pos();
        if n + RECOVER + 1 > self.text.len() || self.garbage.len() < RECOVER || (0..RECOVER).any(|i| self.text[n + i + 1] != self.garbage[i].char) {
            return false;
        }
        self.recover(0);
        true
    }

    /// The position under the cursor is a miss; the garbage from `from` on are real keys.
    fn recover(&mut self, from: usize) {
        let garbage = std::mem::take(&mut self.garbage);
        self.step(self.text[self.pos()], garbage[0].at, Some(0.), true);
        for g in &garbage[from..] {
            self.step(g.char, g.at, g.ms, false);
        }
        self.typo = false;
    }
}

// ---- numbers and code ------------------------------------------------------------------

/// keybr's Numbers lesson: words of 3 to 6 digits, no digit twice in a row, the first one
/// following Benford's law, until 50 digits.
fn numbers_text(rng: &mut Rng) -> String {
    const BENFORD: [f64; 9] = [0.301, 0.176, 0.125, 0.097, 0.079, 0.067, 0.058, 0.051, 0.046];
    let (mut words, mut digits) = (vec![], 0);
    while digits < 50 {
        let len = (3. + rng.next() * 4.) as usize;
        let mut word = String::new();
        let mut last = 10;
        for i in 0..len {
            let d = loop {
                let d = if i == 0 {
                    let mut r = rng.next() * BENFORD.iter().sum::<f64>();
                    BENFORD.iter().position(|w| {
                        r -= w;
                        r < 0.
                    }).map_or(9, |p| p + 1)
                } else {
                    rng.index(10)
                };
                if d != last {
                    break d;
                }
            };
            last = d;
            word.push(char::from_digit(d as u32, 10).unwrap_or('0'));
        }
        digits += len;
        words.push(word);
    }
    words.join(" ")
}

/// A grammar rule's right side (keybr-code's `Prod`).
enum Prod {
    Lit(String),
    Seq(Vec<Prod>),
    Alt(Vec<Prod>),
    /// Taken half of the time.
    Opt(Box<Prod>),
    Ref(String),
}

#[derive(Debug, PartialEq)]
enum Tok {
    Name(String),
    Lit(String),
    /// `_`: a space that is only written between two other pieces of text.
    Sep,
    Arrow,
    Punct(char),
}

fn lex(src: &str) -> Vec<Tok> {
    let c: Vec<char> = src.chars().collect();
    let name = |c: char| c.is_ascii_alphanumeric() || "-._".contains(c);
    let (mut toks, mut i) = (vec![], 0);
    while i < c.len() {
        match c[i] {
            ch if ch.is_whitespace() => i += 1,
            '/' if c.get(i + 1) == Some(&'/') => i += c[i..].iter().position(|&ch| ch == '\n').unwrap_or(c.len() - i),
            '"' => {
                let mut s = String::new();
                i += 1;
                while i < c.len() && c[i] != '"' {
                    // Only a backslash makes `n` and `t` a line break and a tab.
                    let escaped = c[i] == '\\';
                    if escaped {
                        i += 1;
                    }
                    s.push(match c.get(i) {
                        Some('n') if escaped => '\n',
                        Some('t') if escaped => '\t',
                        Some(&ch) => ch,
                        None => break,
                    });
                    i += 1;
                }
                i += 1;
                toks.push(Tok::Lit(s));
            }
            '-' if c.get(i + 1) == Some(&'>') => {
                toks.push(Tok::Arrow);
                i += 2;
            }
            '_' if !c.get(i + 1).is_some_and(|&n| name(n)) => {
                toks.push(Tok::Sep);
                i += 1;
            }
            ch if ch.is_ascii_alphanumeric() => {
                let n = c[i..].iter().take_while(|&&x| name(x)).count();
                toks.push(Tok::Name(c[i..i + n].iter().collect()));
                i += n;
            }
            ch => {
                toks.push(Tok::Punct(ch));
                i += 1;
            }
        }
    }
    toks
}

/// keybr-code's grammar syntax: `name -> a b | c ;` with `"literal"`, `_`, `( )`, `[ ]` and
/// `{ :class(x) ... }` (the class only colours the text in keybr, so it is dropped here).
fn parse_grammar(src: &str) -> HashMap<String, Prod> {
    struct P {
        toks: Vec<Tok>,
        at: usize,
    }
    impl P {
        fn punct(&mut self, c: char) -> bool {
            let hit = matches!(self.toks.get(self.at), Some(Tok::Punct(x)) if *x == c);
            self.at += hit as usize;
            hit
        }
        fn alt(&mut self) -> Prod {
            let mut alts = vec![self.seq()];
            while self.punct('|') {
                alts.push(self.seq());
            }
            if alts.len() == 1 { alts.remove(0) } else { Prod::Alt(alts) }
        }
        fn seq(&mut self) -> Prod {
            let mut seq = vec![];
            loop {
                let p = match self.toks.get(self.at) {
                    Some(Tok::Lit(s)) => Prod::Lit(s.clone()),
                    Some(Tok::Sep) => Prod::Lit(" ".into()),
                    Some(Tok::Name(n)) => Prod::Ref(n.clone()),
                    Some(Tok::Punct('(')) => {
                        self.at += 1;
                        let p = self.alt();
                        self.punct(')');
                        seq.push(p);
                        continue;
                    }
                    Some(Tok::Punct('[')) => {
                        self.at += 1;
                        let p = self.alt();
                        self.punct(']');
                        seq.push(Prod::Opt(Box::new(p)));
                        continue;
                    }
                    Some(Tok::Punct('{')) => {
                        // `{ :class(name)`
                        self.at += 6;
                        let p = self.alt();
                        self.punct('}');
                        seq.push(p);
                        continue;
                    }
                    _ => break,
                };
                self.at += 1;
                seq.push(p);
            }
            if seq.len() == 1 { seq.remove(0) } else { Prod::Seq(seq) }
        }
    }
    let mut p = P { toks: lex(src), at: 0 };
    let mut rules = HashMap::new();
    while let Some(Tok::Name(name)) = p.toks.get(p.at) {
        let name = name.clone();
        p.at += 2; // name ->
        let rule = p.alt();
        p.punct(';');
        rules.insert(name, rule);
    }
    rules
}

/// keybr's Source Code lesson for C/C++: function prototypes and bodies generated from the
/// grammar, written until 200 characters.
/// ponytail: C/C++ only, without keybr's syntax colours or its other 14 grammars; add a
/// grammar in `assets/` per language and a syntax option to take more.
fn code_text(rng: &mut Rng) -> String {
    static GRAMMAR: OnceLock<HashMap<String, Prod>> = OnceLock::new();
    let rules = GRAMMAR.get_or_init(|| parse_grammar(include_str!("../assets/typing-code-cpp.g")));
    /// What is written so far; the separator is added only when more text follows it.
    struct Out {
        text: String,
        sep: String,
        len: usize,
    }
    const LIMIT: usize = 200;
    struct Stop;
    impl Out {
        fn push(&mut self, s: &str) -> Result<(), Stop> {
            let n = s.chars().count();
            if s == " " {
                if !self.text.is_empty() {
                    if self.len + n > LIMIT {
                        return Err(Stop);
                    }
                    self.sep = s.into();
                }
            } else if n > 0 {
                if self.len + self.sep.chars().count() + n > LIMIT {
                    return Err(Stop);
                }
                self.len += self.sep.chars().count() + n;
                self.text += &(std::mem::take(&mut self.sep) + s);
            }
            Ok(())
        }
    }
    /// Walks a rule; an alternative never repeats the choice it made last time at that place.
    fn visit(p: &Prod, rules: &HashMap<String, Prod>, rng: &mut Rng, out: &mut Out, last: &mut HashMap<usize, usize>) -> Result<(), Stop> {
        match p {
            Prod::Lit(s) => out.push(s)?,
            Prod::Seq(v) => v.iter().try_for_each(|p| visit(p, rules, rng, out, last))?,
            Prod::Alt(v) => {
                let key = v.as_ptr() as usize;
                let i = loop {
                    let i = rng.index(v.len());
                    if v.len() == 1 || last.get(&key) != Some(&i) {
                        break i;
                    }
                };
                last.insert(key, i);
                visit(&v[i], rules, rng, out, last)?;
            }
            Prod::Opt(p) => {
                if rng.next() < 0.5 {
                    visit(p, rules, rng, out, last)?;
                }
            }
            Prod::Ref(n) => {
                if let Some(p) = rules.get(n) {
                    visit(p, rules, rng, out, last)?;
                }
            }
        }
        Ok(())
    }
    let mut out = Out { text: String::new(), sep: String::new(), len: 0 };
    while out.push(" ").is_ok() {
        if visit(&Prod::Ref("start".into()), rules, rng, &mut out, &mut HashMap::new()).is_err() {
            break;
        }
    }
    out.text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Typing {
        Typing::default()
    }

    /// A lesson where each of `keys` was typed at `wpm`.
    fn lesson(keys: &str, wpm: f64) -> Lesson {
        let histogram = keys.chars().map(|c| Sample { c, hits: 10, misses: 0, ms: wpm_to_ms(wpm) }).collect();
        Lesson { at: 0, text: Text::Generated, length: 100, time: 60000., errors: 0, histogram }
    }

    #[test]
    fn fresh_learner_gets_six_keys_and_drills_them() {
        let d = Data::default();
        let keys = lesson_keys(&d.key_stats(), &cfg());
        assert_eq!((keys.included, keys.focus), (vec!['e', 'n', 'i', 'a', 'r', 'l'], Some('e')));
        let mut rng = Rng::new(7);
        let pool = word_pool(words(), &['e', 'n', 'i', 'a', 'r', 'l'], Some('e'), true, &mut rng);
        assert!(pool.len() >= 15 && pool.iter().all(|w| w.contains('e') && w.chars().all(|c| "eniarl".contains(c))), "{pool:?}");
        let text = make_text(&pool, &cfg(), &mut rng);
        assert!(text.replace(' ', "").len() >= 100 && text.chars().all(|c| "eniarl ".contains(c)));
        // Pseudo-words only without natural words.
        let pseudo = word_pool(words(), &['e', 'n', 'i', 'a', 'r', 'l'], Some('e'), false, &mut rng);
        assert!(pseudo.len() >= 15);
    }

    const STOP: Rules = Rules { stop_on_error: true, forgive_errors: false, space_skips_words: false };
    const FORGIVE: Rules = Rules { stop_on_error: true, forgive_errors: true, space_skips_words: false };
    const ALL: Rules = Rules { stop_on_error: true, forgive_errors: true, space_skips_words: true };
    /// Wrong keys pile up until Backspace.
    const PILE: Rules = Rules { stop_on_error: false, forgive_errors: false, space_skips_words: false };

    /// `text` typed key by key, a hundred ms apart.
    fn type_keys(text: &str, rules: Rules, keys: &str) -> Progress {
        let mut p = Progress::new(text, rules);
        for (i, c) in keys.chars().enumerate() {
            p.key(c, i as f64 * 100.);
        }
        p
    }

    /// keybr's way of showing the steps: `!` before a miss.
    fn steps(p: &Progress) -> String {
        p.hits.iter().map(|h| format!("{}{}", if h.miss { "!" } else { "" }, h.char)).collect::<Vec<_>>().join("|")
    }

    #[test]
    fn typing_to_the_end_times_each_key() {
        let p = type_keys("abcd", ALL, "abcd");
        assert!(p.done());
        assert_eq!((steps(&p), p.elapsed()), ("a|b|c|d".into(), 300.));
        // The first key has no time to type; the others are the time since the key before.
        assert_eq!(p.hits.iter().map(|h| h.ms).collect::<Vec<_>>(), vec![None, Some(100.), Some(100.), Some(100.)]);
        assert!(!Progress::new("", ALL).done());
    }

    #[test]
    fn stop_on_error_waits_for_the_right_key_and_counts_one_miss() {
        let mut p = Progress::new("tie", STOP);
        let fed: Vec<_> = [('t', 1000.), ('x', 1200.), ('y', 1300.), ('i', 1400.), ('e', 1500.)].iter().map(|&(c, t)| p.key(c, t)).collect();
        assert_eq!(fed, [Feedback::Succeeded, Feedback::Failed, Feedback::Failed, Feedback::Recovered, Feedback::Succeeded]);
        // One miss at the second position however many wrong keys; the wrong keys are not kept.
        assert_eq!(p.hits, vec![Hit { char: 't', ms: None, miss: false }, Hit { char: 'i', ms: Some(100.), miss: true }, Hit { char: 'e', ms: Some(100.), miss: false }]);
        assert!(p.garbage.is_empty() && p.done());
        assert_eq!(p.elapsed(), 500.);
        // The wrong key does not move the cursor.
        let p = type_keys("ab", STOP, "xxx");
        assert_eq!((p.pos(), p.hits.len()), (0, 0));
    }

    #[test]
    fn without_stop_on_error_wrong_keys_pile_up_until_backspace() {
        let mut p = type_keys("abc", PILE, "xa");
        assert_eq!((p.pos(), p.garbage.iter().map(|g| g.char).collect::<String>()), (0, "xa".into()));
        // Even the right key waits for the pile to go.
        p.clear_char();
        assert_eq!(p.key('a', 300.), Feedback::Failed);
        p.clear_char();
        p.clear_char();
        p.clear_char();
        assert_eq!(p.key('a', 400.), Feedback::Recovered);
        assert_eq!(steps(&p), "!a");
        // Ten wrong keys at most are kept.
        let p = type_keys("abc", PILE, &"x".repeat(100));
        assert_eq!(p.garbage.len(), 10);
        // A clean Backspace in the middle of a word still marks the next key.
        let mut p = type_keys("abc", PILE, "a");
        p.clear_char();
        p.key('b', 500.);
        assert_eq!(steps(&p), "a|!b");
    }

    #[test]
    fn forgive_errors_takes_inserted_skipped_and_replaced_keys() {
        // An extra key before the right one.
        let mut p = Progress::new("abc", FORGIVE);
        assert_eq!(p.key('x', 100.), Feedback::Failed);
        assert_eq!(p.key('a', 200.), Feedback::Recovered);
        p.key('b', 300.);
        p.key('c', 400.);
        assert_eq!((steps(&p), p.done()), ("!a|b|c".into(), true));
        // A key left out: "bcd" for "abcd".
        let mut p = Progress::new("abcd", FORGIVE);
        assert_eq!(p.key('b', 100.), Feedback::Failed);
        assert_eq!(p.key('c', 200.), Feedback::Failed);
        assert_eq!(p.key('d', 300.), Feedback::Recovered);
        assert_eq!((steps(&p), p.done(), p.elapsed()), ("!a|b|c|d".into(), true, 200.));
        // A wrong key in place of the right one: "xbcd".
        let p = type_keys("abcd", FORGIVE, "xbcd");
        assert_eq!((steps(&p), p.done()), ("!a|b|c|d".into(), true));
        // Without forgiving the same keys go nowhere.
        let p = type_keys("abcd", STOP, "xbcd");
        assert_eq!((p.pos(), p.done()), (0, false));
        // Too few keys to be sure: the cursor waits.
        let p = type_keys("abcd", FORGIVE, "xbc");
        assert_eq!(p.pos(), 0);
        // Near the end of the text there is no room to check, so no forgiving.
        let p = type_keys("ab", FORGIVE, "xb");
        assert_eq!(p.pos(), 0);
    }

    #[test]
    fn forgiven_keys_are_misses_and_the_rest_are_hits() {
        let mut d = Data::default();
        let p = type_keys("abcd", FORGIVE, "xbcd");
        let l = d.record(&p.hits, p.elapsed(), 0, Text::Generated);
        assert_eq!((l.length, l.errors), (4, 1));
        assert_eq!(l.histogram[0], Sample { c: 'a', hits: 0, misses: 1, ms: 0. });
        assert_eq!(l.histogram[1].hits, 1);
    }

    #[test]
    fn a_stray_space_is_ignored_unless_spaces_skip_words() {
        let mut p = Progress::new("abc", FORGIVE);
        for (i, c) in "a bc".chars().enumerate() {
            p.key(c, i as f64);
        }
        // The space at the start of a word and in its middle did nothing.
        assert_eq!((steps(&p), p.garbage.len()), ("a|b|c".into(), 0));
        // In the middle of an error it counts as a wrong key.
        let p = type_keys("abc", FORGIVE, "x ");
        assert_eq!(p.garbage.iter().map(|g| g.char).collect::<String>(), "x ");
        // A space the text asks for is typed.
        assert_eq!(steps(&type_keys("a b", FORGIVE, "a b")), "a| |b");
    }

    #[test]
    fn space_skips_the_rest_of_a_word() {
        // Mid-word: the rest are misses, the space is a hit, and the next word starts.
        let p = type_keys("ab cd", ALL, "a ");
        assert_eq!((steps(&p), p.pos()), ("a|!b| ".into(), 3));
        assert_eq!(p.hits[1].ms, Some(0.));
        // At the start of a word (or the text), a space is ignored.
        let p = type_keys("ab cd", ALL, " ab ");
        assert_eq!(steps(&p), "a|b| ");
        let p = type_keys("ab cd", ALL, "ab  ");
        assert_eq!(steps(&p), "a|b| ");
        // After an error even the first key of a word is skipped from.
        let p = type_keys("abc", ALL, "x ");
        assert_eq!((steps(&p), p.done()), ("!a|!b|!c".into(), true));
        // Skipping the last word ends the lesson.
        let p = type_keys("x abc", ALL, "x a ");
        assert_eq!((steps(&p), p.done()), ("x| |a|!b|!c".into(), true));
        // The misses are the lesson's errors.
        let mut d = Data::default();
        let l = d.record(&p.hits, p.elapsed(), 0, Text::Generated);
        assert_eq!((l.length, l.errors), (5, 2));
    }

    #[test]
    fn space_skipping_combines_with_the_other_rules() {
        // Wrong keys piling up are dropped by the skip, and the word's positions are misses.
        let p = type_keys("x abc", Rules { stop_on_error: false, forgive_errors: true, space_skips_words: true }, "x axx ");
        assert_eq!((steps(&p), p.garbage.len(), p.done()), ("x| |a|!b|!c".into(), 0, true));
        // With the pile on and no forgiving, a skip still needs no Backspace.
        let p = type_keys("ab cd", Rules { stop_on_error: false, forgive_errors: false, space_skips_words: true }, "xy ");
        assert_eq!((steps(&p), p.garbage.len()), ("!a|!b| ".into(), 0));
    }

    #[test]
    fn backspace_takes_back_a_word_and_marks_the_next_key() {
        let mut p = type_keys("ab cd", ALL, "ab c");
        p.clear_word();
        // Back to the start of the word, and the next key counts as a miss.
        assert_eq!(p.pos(), 3);
        p.key('c', 500.);
        assert_eq!(steps(&p), "a|b| |!c");
        // Ctrl+Backspace on a space at the start of a word reaches no further back.
        let mut p = type_keys("ab cd", ALL, "ab ");
        p.clear_word();
        assert_eq!(p.pos(), 3);
        // Backspace never takes back a right key.
        let mut p = type_keys("ab", ALL, "a");
        p.clear_char();
        assert_eq!(p.pos(), 1);
    }

    #[test]
    fn numbers_follow_keybr() {
        let mut rng = Rng::new(3);
        for _ in 0..20 {
            let text = numbers_text(&mut rng);
            let words: Vec<&str> = text.split(' ').collect();
            assert!(words.iter().all(|w| (3..=6).contains(&w.len()) && w.chars().all(|c| c.is_ascii_digit()) && !w.starts_with('0')), "{text}");
            assert!(words.iter().all(|w| w.as_bytes().windows(2).all(|p| p[0] != p[1])), "{text}");
            assert!(text.replace(' ', "").len() >= 50);
        }
        // Benford: ones lead the most numbers.
        let mut leads = |d: char| (0..300).filter(|_| numbers_text(&mut rng).starts_with(d)).count();
        assert!(leads('1') > leads('9') * 2);
        let cfg = Typing { mode: "numbers".into(), ..cfg() };
        assert!(Data::default().new_text(&cfg, &mut rng).chars().all(|c| c.is_ascii_digit() || c == ' '));
        assert_eq!(Data::text_of("numbers"), Text::Numbers);
    }

    #[test]
    fn code_comes_from_keybrs_cpp_grammar() {
        let g = parse_grammar(include_str!("../assets/typing-code-cpp.g"));
        fn refs<'a>(p: &'a Prod, out: &mut Vec<&'a str>) {
            match p {
                Prod::Ref(n) => out.push(n),
                Prod::Seq(v) | Prod::Alt(v) => v.iter().for_each(|p| refs(p, out)),
                Prod::Opt(p) => refs(p, out),
                Prod::Lit(_) => {}
            }
        }
        let mut used = vec![];
        g.values().for_each(|p| refs(p, &mut used));
        assert!(used.iter().all(|n| g.contains_key(*n)), "{:?}", used.iter().filter(|n| !g.contains_key(**n)).collect::<Vec<_>>());
        assert!(g.len() > 20);
        let mut rng = Rng::new(11);
        for _ in 0..30 {
            let text = code_text(&mut rng);
            assert!((20..=200).contains(&text.chars().count()), "{text}");
            assert!(text.contains('(') && !text.starts_with(' ') && !text.ends_with(' ') && !text.contains("  "), "{text}");
            // Plain `t` and `n` in the grammar stay letters (they once became a tab and a line break).
            assert!(!text.chars().any(char::is_control), "{text:?}");
        }
        assert_eq!(lex(r#""std\tx\n""#), vec![Tok::Lit("std\tx\n".into())]);
        assert_ne!(code_text(&mut rng), code_text(&mut rng));
        let cfg = Typing { mode: "code".into(), ..cfg() };
        assert!(!Data::default().new_text(&cfg, &mut rng).is_empty());
        assert_eq!(mode_keys("code"), Some(SYMBOLS));
    }

    #[test]
    fn numbers_and_symbols_have_their_own_key_speeds() {
        let hist = |c, ms| Sample { c, hits: 5, misses: 0, ms };
        let number = Lesson { at: 0, text: Text::Numbers, length: 50, time: 10000., errors: 0, histogram: vec![hist('7', 300.), hist('e', 100.)] };
        let letters = lesson("e", 40.);
        let lessons = vec![number, letters];
        let digits = text_stats(&lessons, Text::Numbers, DIGITS);
        assert_eq!(digits.len(), 1);
        assert_eq!(digits[&'7'].filtered, Some(300.));
        // Numbers lessons leave the letters alone.
        assert_eq!(key_stats(&lessons)[&'e'].samples.len(), 1);
    }

    #[test]
    fn speeds_show_in_the_chosen_unit() {
        assert_eq!(speed(291., "wpm"), "58.2wpm");
        assert_eq!(speed(291., "cpm"), "291cpm");
        assert_eq!(speed_delta(6., "wpm"), "+1.2wpm");
        assert_eq!(speed_delta(-300., "wps"), "−1.00wps");
        assert_eq!(speed_delta(0., "cps"), "+0.00cps");
    }

    #[test]
    fn guided_keys_follow_keybr() {
        let c = cfg();
        // All six at 70 wpm: the seventh (t) unlocks and is the focus.
        let d = Data { lessons: vec![lesson("eniarl", 70.)] };
        let keys = lesson_keys(&d.key_stats(), &c);
        assert_eq!((keys.included.len(), keys.focus), (7, Some('t')));
        // Unlock more forces keys in; keyboard order puts the home row first.
        let more = Typing { unlock_more: 2, ..cfg() };
        assert_eq!(lesson_keys(&Data::default().key_stats(), &more).forced, vec!['t', 'o']);
        assert_eq!(&letter_order(true)[..3], &['a', 'l', 's']);
        // A learned key that slowed down blocks new keys only with recover_keys.
        let d = Data { lessons: vec![lesson("eniarl", 70.), lesson("t", 70.), lesson("e", 5.)] };
        assert_eq!(lesson_keys(&d.key_stats(), &c).included.len(), 8);
        let recover = Typing { recover_keys: true, ..cfg() };
        let keys = lesson_keys(&d.key_stats(), &recover);
        assert_eq!((keys.included.len(), keys.focus), (7, Some('e')));
    }

    #[test]
    fn recording_and_scoring_match_keybr() {
        let mut d = Data::default();
        // 50 characters, 5 distinct, 1 miss, in 10 s: 300 cpm, score 300 * 5 / 2 * 1.
        let hits: Vec<Hit> = "abcde".repeat(10).chars().enumerate().map(|(i, c)| Hit { char: c, ms: Some(200.), miss: i == 3 }).collect();
        let l = d.record(&hits, 10000., 0, Text::Generated);
        assert_eq!((l.cpm(), l.accuracy(), l.score()), (300., 0.98, 750.));
        assert_eq!(l.histogram[3], Sample { c: 'd', hits: 9, misses: 1, ms: 200. });
        // Speeds 20, 21, ... wpm: about one wpm gained per lesson (filtered, so a little less).
        let d = Data { lessons: (20..40).map(|w| lesson("e", w as f64)).collect() };
        assert!(learning_rate(&d.key_stats()[&'e']).unwrap() > 0.5);
        let acc = |errors| Lesson { errors, ..lesson("e", 30.) };
        assert_eq!(streaks(&[acc(10), acc(4), acc(2), acc(0), acc(0)]), vec![(1., 2), (0.97, 3), (0.95, 4)]);
    }

    #[test]
    fn keybr_exports_import_once() {
        let json = r#"[{"layout":"en-us","textType":"generated","timeStamp":"2025-07-26T06:17:16.000Z","length":127,"time":38084,"errors":8,"speed":200.08,
            "histogram":[{"codePoint":32,"hitCount":23,"missCount":1,"timeToType":227},{"codePoint":97,"hitCount":19,"missCount":2,"timeToType":167}]}]"#;
        let lessons = import_keybr(json).unwrap();
        assert_eq!(lessons[0].at, 1753510636);
        assert_eq!(lessons[0].histogram[1], Sample { c: 'a', hits: 19, misses: 2, ms: 167. });
        let mut d = Data::default();
        assert_eq!(merge(&mut d, lessons.clone()), 1);
        assert_eq!(merge(&mut d, lessons), 0);
        let back: Data = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        assert_eq!(back, d);
    }
}
