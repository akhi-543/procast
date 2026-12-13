//! The settings window. Every row edits one key of config.toml in place (comments and
//! layout kept); the launcher picks the change up through its usual reload.

use std::{
    collections::HashMap,
    sync::{Arc, RwLock},
};

use gpui::{
    AnyElement, Context, Entity, FocusHandle, Focusable, FontWeight, KeyDownEvent, ScrollHandle, SharedString, Subscription, Window, div,
    prelude::*,
};
use futures::channel::mpsc::UnboundedSender;
use gpui_ce_elements::editable_text::{EditableTextState, StringStorage, TextChanged, text_input};

use crate::{
    Dismiss, Launch, NextSection, PrevSection, SelectNext, SelectPrev, config,
    design::{self, g, px},
    ext, menu,
    search::{Icon, Item},
    win::Msg,
};

#[derive(Clone, PartialEq, Debug)]
enum Kind {
    Text,
    Number,
    Bool,
    Hotkey,
    /// One of a few labelled values: a segmented control.
    Choice(&'static [Opt]),
    /// Settings → Screenshots' Column count: a segment per `COLUMN_COUNTS`, each a little grid.
    Columns,
    /// A language code from `translate::LANGUAGES`, picked in a dropdown with search; these
    /// options ("Auto-Detect", "None") lead the list.
    Language(&'static [Opt]),
    /// A list of strings: removable chips plus an Add field.
    List,
    /// A list of strings typed as one comma-separated field ("lunch, focus time").
    Csv,
    /// Settings → Calendar: `[[calendar_feed]]` i (Delete removes it), or None for Add Calendar….
    Feed(Option<usize>),
    /// A list of launcher item keys, shown by item name; entries can only be removed here.
    Keys,
    /// Opens a file.
    Open(&'static str),
    /// A line of live status; nothing to edit.
    Status(Live),
    /// A button that tells the launcher to do something (by name).
    Action(&'static str),
    /// Shortcuts: which kind of item the table lists (not saved).
    Category,
    /// Shortcuts: narrows the table by title (not saved).
    Filter,
    /// Shortcuts: one item (index into `Settings::items`); its input edits the alias.
    Command(usize),
    /// Adds a `[[snippet]]` / `[[quicklink]]` table.
    TableAdd(&'static str),
    /// Copy and Delete for one table of that list.
    TableItem(&'static str, usize),
}

/// What a `Status` row shows.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Live {
    /// The file index line, in the control column.
    Index,
    /// Whether the foreground hook runs, in the row's label.
    Foreground,
    /// Just the label and help: a name to read (Focus categories).
    Nothing,
}

/// What a `Choice` option writes: a string, or a whole number (minutes, days).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Val {
    S(&'static str),
    N(i64),
}

impl Val {
    fn value(self) -> toml_edit::Value {
        match self {
            Val::S(s) => s.into(),
            Val::N(n) => n.into(),
        }
    }

    /// As `config::shown_value` reads it back.
    fn text(self) -> String {
        match self {
            Val::S(s) => s.into(),
            Val::N(n) => n.to_string(),
        }
    }
}

/// An option: its label, then the value it writes.
type Opt = (&'static str, Val);
use Val::{N, S};

const COLOUR_MODES: &[Opt] = &[("System", S("system")), ("Dark", S("dark")), ("Light", S("light"))];
/// Values are what config.toml stores.
const TAP_KEYS: &[Opt] = &[("Off", S("off")), ("Ctrl", S("ctrl")), ("Shift", S("shift")), ("Alt", S("alt"))];
const HYPER_KEYS: &[Opt] = &[("Off", S("off")), ("Caps Lock", S("capslock")), ("Right Alt", S("rightalt")), ("Right Ctrl", S("rightctrl")), ("Scroll Lock", S("scrolllock"))];
const POP_TO_ROOT: &[Opt] = &[("Now", S("immediately")), ("15 s", S("15s")), ("30 s", S("30s")), ("60 s", S("60s")), ("120 s", S("120s")), ("180 s", S("180s")), ("Never", S("never"))];
const CLIPBOARD_KEEP: &[Opt] = &[
    ("By count", S("count")),
    ("1 hour", S("1h")),
    ("1 day", S("1d")),
    ("1 week", S("7d")),
    ("1 month", S("30d")),
    ("3 months", S("90d")),
    ("6 months", S("180d")),
    ("1 year", S("365d")),
    ("Forever", S("unlimited")),
];
/// The column counts Search Screenshots offers.
const COLUMN_COUNTS: [i64; 4] = [3, 4, 5, 6];
const SKIN_TONES: &[Opt] = &[("None", S("none")), ("Light", S("light")), ("Medium light", S("medium_light")), ("Medium", S("medium")), ("Medium dark", S("medium_dark")), ("Dark", S("dark"))];

/// Settings → Typing Practice: the lesson kinds, the share of words that get capitals or
/// punctuation, the letters unlocked by hand, the monospace fonts Windows ships, the speed units.
const TYPING_MODES: &[Opt] = &[("Guided lessons", S("guided")), ("Common words", S("words")), ("Numbers", S("numbers")), ("Source code", S("code"))];
const TYPING_REPEATS: &[Opt] = &[("1", N(1)), ("2", N(2)), ("3", N(3)), ("4", N(4)), ("5", N(5))];
const TYPING_UNLOCKED: &[Opt] = &[("None", N(0)), ("1", N(1)), ("2", N(2)), ("3", N(3)), ("4", N(4)), ("5", N(5)), ("6", N(6)), ("8", N(8)), ("10", N(10)), ("15", N(15)), ("20", N(20))];
const TYPING_PERCENT: &[Opt] = &[("Off", N(0)), ("10%", N(10)), ("25%", N(25)), ("50%", N(50)), ("75%", N(75)), ("100%", N(100))];
const TYPING_LETTERS: &[Opt] = &[("50", N(50)), ("100", N(100)), ("150", N(150)), ("200", N(200)), ("300", N(300))];
const TYPING_FONTS: &[Opt] = &[("Cascadia Mono", S("Cascadia Mono")), ("Consolas", S("Consolas")), ("Courier New", S("Courier New")), ("Lucida Console", S("Lucida Console"))];
const TYPING_WHITESPACE: &[Opt] = &[("No whitespace", S("none")), ("Bar", S("bar")), ("Bullet", S("bullet"))];
const TYPING_CURSORS: &[Opt] = &[("Block", S("block")), ("Box", S("box")), ("Line", S("line")), ("Underline", S("underline"))];
const TYPING_UNITS: &[Opt] = &[("Words per minute", S("wpm")), ("Characters per minute", S("cpm")), ("Words per second", S("wps")), ("Characters per second", S("cps"))];
const TYPING_GOALS: &[Opt] = &[("Off", N(0)), ("10 min", N(10)), ("15 min", N(15)), ("20 min", N(20)), ("30 min", N(30)), ("45 min", N(45)), ("60 min", N(60))];

/// The fields a `[[list]]` table is edited by, with their labels and help.
fn table_fields(list: &str) -> &'static [(&'static str, &'static str, &'static str)] {
    match list {
        "snippet" => &[
            ("name", "Name", "What you search for in procast."),
            ("keyword", "Keyword", "Typed in any app, it turns into the text, e.g. ;sig. Empty: search only."),
            ("text", "Text", "\\n for a new line. {clipboard} {selection} {date} {time} {cursor} {argument name=\"To\"}"),
        ],
        _ => &[
            ("name", "Name", "What you search for in procast."),
            ("keyword", "Keyword", "Type it, a space, then your search, e.g. gh rust."),
            ("url", "Link", "{query} becomes what you type, e.g. https://github.com/search?q={query}. {selection} takes the text selected in the app you came from; {clipboard} what you copied last."),
        ],
    }
}

/// The page a `[[list]]` table is edited on.
fn table_page(list: &str) -> &'static str {
    if list == "snippet" { "Snippets" } else { "Quicklinks" }
}

/// A snippet's text edits on one line, with "\n" for its line breaks.
fn multiline(path: &[String]) -> bool {
    matches!(path, [list, _, field] if list == "snippet" && field == "text")
}

/// The Snippets / Quicklinks page: add, then each table's fields, Copy and Delete.
fn table_rows(list: &'static str, text: &str) -> Vec<Row> {
    let doc = text.trim_start_matches('\u{feff}').parse::<toml_edit::DocumentMut>().ok();
    let count = doc.as_ref().and_then(|d| d.get(list)).and_then(|t| t.as_array_of_tables()).map_or(0, |t| t.len());
    let what = if list == "snippet" { "snippet" } else { "quicklink" };
    let mut out = vec![Row { label: format!("Add a {what}"), help: String::new(), path: vec![], kind: Kind::TableAdd(list), group: format!("{}s", capital(what)), icon: "" }];
    for i in 0..count {
        let name = config::shown_value(text, &[list.into(), i.to_string(), "name".into()]);
        let group = format!("{} {} · {}", capital(what), i + 1, if name.is_empty() { "unnamed" } else { &name });
        for (field, label, help) in table_fields(list) {
            out.push(Row { label: (*label).into(), help: (*help).into(), path: vec![list.into(), i.to_string(), (*field).into()], kind: Kind::Text, group: group.clone(), icon: "" });
        }
        out.push(Row { label: "Copy or delete".into(), help: "Ctrl+D copies it, Delete removes it.".into(), path: vec![], kind: Kind::TableItem(list, i), group, icon: "" });
    }
    out
}

const CATEGORIES: &[&str] = &["All", "Commands", "Applications", "Extensions", "Quicklinks", "Snippets", "Scripts", "Layouts", "Windows Settings"];

/// The Shortcuts category an item belongs to, from its key prefix.
fn category(it: &Item) -> &'static str {
    match it.key.as_deref().and_then(|k| k.split_once(':')).map(|(p, _)| p) {
        Some("cmd") => "Commands",
        Some("ext") => "Extensions",
        Some("ql") => "Quicklinks",
        Some("sn") => "Snippets",
        Some("sc") => "Scripts",
        Some("wl") => "Layouts",
        Some("ms") => "Windows Settings",
        _ => "Applications",
    }
}

fn key_of(it: &Item) -> String {
    it.key.clone().unwrap_or_default()
}

/// Whether `hay` holds every word of `query`, ignoring case: the Shortcuts filter and the
/// settings search.
fn has_words(query: &str, hay: &str) -> bool {
    let hay = hay.to_lowercase();
    query.split_whitespace().all(|w| hay.contains(&w.to_lowercase()))
}

/// A Shortcuts row for item `i`: its alias input, hotkey and on/off switch.
fn command_row(i: usize, it: &Item, group: &str) -> Row {
    let help = [category(it).trim_end_matches('s'), &it.subtitle].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
    Row { label: it.title.clone(), help, path: vec!["launcher".into(), "aliases".into(), key_of(it)], kind: Kind::Command(i), group: group.into(), icon: "" }
}

struct Row {
    label: String,
    help: String,
    path: Vec<String>,
    kind: Kind,
    /// Heading of the card the row sits in; consecutive rows with the same group share one.
    group: String,
    /// A `design::g` name; a row with one takes the `.pc-setrow` recipe. Empty: the older look.
    icon: &'static str,
}

impl Row {
    fn with_icon(self, icon: &'static str) -> Row {
        Row { icon, ..self }
    }
}

const SECTIONS: [&str; 22] = [
    "General",
    "Launcher",
    "Shortcuts",
    "Apps",
    "Clipboard",
    "Snippets",
    "Quicklinks",
    "Emoji",
    "Files",
    "Window",
    "Theme",
    "Extensions",
    "Translator",
    "Screenshots",
    "Focus",
    "Screen Time",
    "Calendar",
    "Notes",
    "Games",
    "Typing Practice",
    "YouTube Music",
    "Advanced",
];
/// The sidebar icon of each section, in `SECTIONS` order. A feature's section takes its
/// command's icon.
const SECTION_ICONS: [&str; 22] = [
    design::g::SLIDERS_HORIZONTAL,
    design::g::SEARCH,
    design::g::KEYBOARD,
    design::g::APP,
    design::g::PASTE,
    design::g::TEXT_CURSOR_INPUT,
    design::g::LINK,
    design::g::EMOJI,
    design::g::FOLDER,
    design::g::WIN_LEFT_HALF,
    design::g::PERSONALIZE,
    design::g::PUZZLE,
    design::g::LANGUAGES,
    design::g::SCAN_SEARCH,
    design::g::SHIELD_CHECK,
    design::g::MONITOR,
    design::g::CALENDAR_CLOCK,
    design::g::NOTEBOOK_PEN,
    design::g::GAMEPAD_2,
    design::g::KEYBOARD,
    design::g::AUDIO,
    design::g::WRENCH,
];

/// A feature section's page header (`.pc-sett__head`): one line on what it does. Its sticker
/// tile is monochrome: Settings never use kind tints.
fn head(section: &str) -> Option<&'static str> {
    Some(match section {
        "Translator" => "Translate text with Google Translate, from the launcher or the selection.",
        "Calendar" => "Today's meetings in search, with a one-key join.",
        "Games" => "Turn HDR on by itself while you play.",
        "Typing Practice" => "Adaptive typing lessons from keybr: options for lessons, typing and how the text looks.",
        "Focus" => "Block distracting apps and websites while you work.",
        "Screen Time" => "See where your time goes, by app, website and category.",
        "Screenshots" => "Find screenshots by the words in them.",
        "Notes" => "Quick notes in a floating window.",
        _ => return None,
    })
}

fn row(label: &str, path: &str, kind: Kind, help: &str) -> Row {
    Row { label: label.into(), help: help.into(), path: path.split('.').map(String::from).collect(), kind, group: String::new(), icon: "" }
}

/// Rows under card headings.
fn groups(list: Vec<(&'static str, Vec<Row>)>) -> Vec<Row> {
    list.into_iter().flat_map(|(g, rows)| rows.into_iter().map(move |r| Row { group: g.into(), ..r })).collect()
}

/// Settings → Focus, after its commands: the categories by name, to read. The built-in ones
/// (a `[[focus_category]]` of the same name gives its lists), then "Your categories".
fn focus_categories(text: &str) -> Vec<Row> {
    let own = config::parse(text).map(|c| c.focus_category).unwrap_or_default();
    crate::focus::categories(&own)
        .into_iter()
        .map(|c| {
            let group = if crate::focus::BUILT_IN.iter().any(|b| b.0.eq_ignore_ascii_case(&c.name)) { "Focus categories" } else { "Your categories" };
            let help = crate::focus::category_line(&c);
            Row { icon: crate::focus::category_icon(&c.name), label: c.name, help, path: vec![], kind: Kind::Status(Live::Nothing), group: group.into() }
        })
        .collect()
}

/// The option a Choice row shows as picked: the stored value's or, for a value it does not
/// offer (a hand-typed 0 Snooze), the default's.
fn choice_at(opts: &[Opt], value: &str, path: &[String]) -> Option<usize> {
    let at = |v: &str| opts.iter().position(|o| o.1.text() == v);
    at(value).or_else(|| at(&config::shown_value("", path)))
}

/// A `Kind::Csv` field's text as the list it saves: "lunch, focus time" -> ["lunch", "focus time"].
fn csv_list(typed: &str) -> Vec<String> {
    typed.split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect()
}

/// A list as `config::shown_value` reads it ("a; b") in a `Kind::Csv` field: "a, b".
fn csv_text(shown: &str) -> String {
    shown.split("; ").filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")
}

/// "snippet" -> "Snippet".
fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// The label a language row shows for `code`.
fn language_label(lead: &[Opt], code: &str) -> String {
    lead.iter().find(|o| o.1.text() == code).map_or_else(|| crate::translate::language_name(code), |o| o.0.to_string())
}

/// A language row's dropdown: its leading options, a rule, every language; the current one selected.
fn language_menu(lead: &[Opt], current: &str) -> menu::Menu {
    let entries = crate::translate::language_entries(lead.iter().map(|o| (o.1.text(), o.0.to_string())));
    // ponytail: opens under the window's top-right corner, not under the row; place it at
    // the row once rows report their bounds.
    let mut m = menu::Menu::new(entries, Some("Search…".into()), menu::Place::Right);
    if let Some(i) = m.entries.iter().position(|e| e.id == current) {
        m.selected = i;
    }
    m
}

fn rows(section: usize, exts: &[ext::Extension], text: &str) -> Vec<Row> {
    match SECTIONS[section] {
        "General" => groups(vec![
            (
                "Startup",
                vec![
                    row("Open at login", "start_at_login", Kind::Bool, "Start procast in the background when you sign in to Windows."),
                    row("Show in system tray", "tray", Kind::Bool, "Keep the procast icon in the notification area, with Open, Settings and Quit."),
                ],
            ),
            (
                "Hotkeys",
                vec![
                    row("Open procast", "hotkey", Kind::Hotkey, "Press anywhere to show or hide the launcher. Click, then press the new keys."),
                    row("Double-tap to open", "keyboard.double_tap", Kind::Choice(TAP_KEYS), "Press this key twice quickly to open procast, besides the hotkey above."),
                    row("Windows key opens procast", "keyboard.win_key", Kind::Bool, "Press the Windows key alone to open procast instead of Start. Win+E and other Windows shortcuts still work. Doesn't work while an administrator window is in front; use the hotkey there."),
                    row("Hyper key", "keyboard.hyper", Kind::Choice(HYPER_KEYS), "Hold this key for Ctrl+Alt+Shift+Win, so Hyper+K style hotkeys never clash with apps. Tapped alone it does nothing."),
                ],
            ),
            (
                "Appearance",
                vec![
                    row("Colour mode", "theme.mode", Kind::Choice(COLOUR_MODES), "System follows the light or dark setting of Windows."),
                    row("Interface size", "size", Kind::Choice(&[("Small", S("small")), ("Default", S("default")), ("Large", S("large"))]), "Scales text, rows and the window together."),
                ],
            ),
            (
                "Window",
                vec![
                    row("Window style", "window_mode", Kind::Choice(&[("Full list", S("expanded")), ("Search bar only", S("compact"))]), "Search bar only keeps the window small until you type or press Down."),
                    row("Favourites under the search bar", "launcher.compact_favorites", Kind::Bool, "With the search bar only style, show your favourites as a row of icons."),
                    row("Width", "width", Kind::Number, "A share of the screen, e.g. 0.5 for half: looks the same on every monitor. Numbers above 1 are pixels."),
                ],
            ),
        ]),
        "Launcher" => groups(vec![
            (
                "Opening",
                vec![
                    row("Show procast on", "monitor", Kind::Choice(&[("Mouse", S("cursor")), ("Focused window", S("active")), ("Main screen", S("primary"))]), "Which monitor the window opens on: the one with the mouse, the one with the window you're using, or the main one."),
                    row("Keep the last search", "launcher.pop_to_root", Kind::Choice(POP_TO_ROOT), "How long procast remembers where you were after it closes. Now always starts fresh."),
                ],
            ),
            (
                "Results",
                vec![
                    row("Match strictness", "launcher.sensitivity", Kind::Choice(&[("Low", S("low")), ("Medium", S("medium")), ("High", S("high"))]), "Low: every word must appear as typed. Medium: drops weak fuzzy matches. High: any fuzzy match."),
                    row("Rows shown", "max_results", Kind::Number, "How many results root search lists at most, e.g. 8."),
                    row("Include files", "launcher.files", Kind::Bool, "Also list matching files below apps and commands."),
                    row("Calculator", "search.calculator", Kind::Bool, "Answer maths, unit and currency conversions as you type (e.g. 5 km in miles)."),
                ],
            ),
            (
                "Keyboard",
                vec![
                    row("Search history", "launcher.history", Kind::Bool, "Up arrow in an empty search bar brings back earlier searches."),
                    row("Escape key", "launcher.escape", Kind::Choice(&[("Go back", S("back")), ("Close", S("close"))]), "Inside a command such as Clipboard History: go back one level, or close the window and start fresh next time."),
                    row("Extra navigation keys", "launcher.navigation", Kind::Choice(&[("Default", S("default")), ("Emacs", S("emacs")), ("Vim", S("vim"))]), "Move without the arrow keys. Emacs: Alt+N/P move, Alt+B back. Vim: Alt+J/K move, Alt+H back."),
                    row("Game mode", "launcher.game_mode", Kind::Bool, "Hotkeys do nothing while a full-screen app or game has focus."),
                ],
            ),
            (
                "Root search items",
                vec![
                    row("Favourites", "launcher.favorites", Kind::Keys, "Pinned to the top of root search. Add one in procast with Ctrl+K → Add to Favorites."),
                    row("Hidden", "launcher.hidden", Kind::Keys, "Left out of results; aliases and hotkeys still work. Hide with Ctrl+K → Hide from Root Search."),
                ],
            ),
            (
                "Windows Run",
                vec![
                    row("Run with", "search.shell", Kind::Choice(&[("Run", S("run")), ("Cmd", S("cmd")), ("Powershell", S("powershell")), ("Pwsh", S("pwsh"))]), "What runs a line typed after >. Run works like Win+R; a shell stays open on what the command printed."),
                    row("In Windows Terminal", "search.terminal", Kind::Bool, "Open that shell as a Windows Terminal tab instead of its own window."),
                ],
            ),
            (
                "When nothing matches",
                vec![
                    row("Fallback commands", "search.fallbacks", Kind::List, "Offered below every search, in this order. \"web\", \"chatgpt\", \"ai\", \"define\" (one-word queries), or the name of a quicklink with {query}."),
                    row("Web search URL", "search.fallback", Kind::Text, "Used by the \"web\" fallback; {query} becomes what you typed."),
                    row("Ask AI model", "ai.model", Kind::Choice(&[("Haiku", S("haiku")), ("Sonnet", S("sonnet")), ("Opus", S("opus"))]), "Used by the \"ai\" fallback, on your Claude Code login. Haiku answers fastest."),
                ],
            ),
        ]),
        "Apps" => groups(vec![
            (
                "Hotkeys",
                vec![row(
                    "An app's hotkey",
                    "apps.hotkey_action",
                    Kind::Choice(&[("New window", S("launch")), ("Switch to it", S("focus")), ("Switch or hide", S("toggle"))]),
                    "When the app is already open, its hotkey (set under Shortcuts) can open a new window, switch to the open one, or switch to it and hide it again if it's already in front.",
                )],
            ),
            (
                "More apps",
                vec![
                    row("Extra folders", "apps.folders", Kind::List, "Programs and shortcuts in these folders are listed as apps, e.g. D:\\Portable."),
                    row("Include subfolders", "apps.deep", Kind::Bool, "Also look up to four folders deep."),
                ],
            ),
            (
                "Quit when unused",
                vec![
                    row("Apps to quit", "apps.auto_quit", Kind::List, "Program file names, e.g. teams.exe. They're asked to close once they haven't been in front for a while."),
                    row("After (minutes)", "apps.auto_quit_minutes", Kind::Number, "How long an app may stay unused, e.g. 60."),
                ],
            ),
        ]),
        "Clipboard" => groups(vec![
            (
                "Clipboard history",
                vec![
                    row("Keep clipboard history", "clipboard.enabled", Kind::Bool, "Remember text, images and files you copy. Stored encrypted, readable only by your Windows account."),
                    row("Hotkey", "clipboard.hotkey", Kind::Hotkey, "Opens clipboard history straight away."),
                    row("Never record from", "clipboard.ignore_apps", Kind::List, "Program file names, e.g. keepass.exe. Copies made in them are not saved."),
                ],
            ),
            (
                "Keeping",
                vec![
                    row("Keep entries for", "clipboard.keep", Kind::Choice(CLIPBOARD_KEEP), "How long copies stay. By count keeps the newest ones below. Pinned entries (Ctrl+K → Pin Entry) always stay; Forever grows on disk."),
                    row("Entries kept", "clipboard.history", Kind::Number, "With By count: the oldest entries are dropped beyond this many, e.g. 500."),
                ],
            ),
            (
                "Images",
                vec![row("Find text in images", "clipboard.ocr", Kind::Bool, "Read the text in copied pictures with Windows' own text recognition (offline), so search finds them.")],
            ),
        ]),
        "Snippets" => {
            let mut r = groups(vec![(
                "Typing anywhere",
                vec![
                    row("Expand keywords", "snippets.expand", Kind::Bool, "Typing a snippet's keyword in any app replaces it with the snippet."),
                    row("Expand", "snippets.trigger", Kind::Choice(&[("Now", S("immediately")), ("After a space", S("delimiter")), ("Space dropped", S("delimiter_discard"))]), "Now: as the keyword's last letter goes in. After a space: once you type a space or punctuation after it, which stays or is dropped."),
                    row("Inside words", "snippets.within_words", Kind::Bool, "Also expand when the keyword ends a longer word (my;sig)."),
                    row("Speed", "snippets.speed", Kind::Choice(&[("Instant", S("instant")), ("Quick", S("quick")), ("Default", S("default")), ("Delayed", S("delayed")), ("Extended", S("extended"))]), "A slower setting gives slow apps time before the text goes in."),
                    row("Sound", "snippets.sound", Kind::Choice(&[("Off", S("off")), ("Default", S("default")), ("Asterisk", S("asterisk")), ("Exclamation", S("exclamation")), ("Question", S("question"))]), "A Windows sound when a snippet goes in."),
                    row("Not in these apps", "snippets.ignore_apps", Kind::List, "Program file names, e.g. code.exe. Keywords typed there stay as they are."),
                ],
            )]);
            r.extend(table_rows("snippet", text));
            r
        }
        "Quicklinks" => {
            let mut r = groups(vec![(
                "Browser",
                vec![row(
                    "Switch to open tab",
                    "search.existing_tab",
                    Kind::Bool,
                    "A quicklink whose page is already open goes to that tab instead of opening another. Needs the procast browser extension (Set Up Browser Extension).",
                )],
            )]);
            r.extend(table_rows("quicklink", text));
            r
        }
        "Emoji" => groups(vec![(
            "Emoji picker",
            vec![
                row("Hotkey", "emoji.hotkey", Kind::Hotkey, "Opens the emoji picker straight away."),
                row("Columns", "emoji.columns", Kind::Number, "Emoji per row in the picker, 4 to 16."),
                row("Enter", "emoji.action", Kind::Choice(&[("Paste", S("paste")), ("Copy", S("copy"))]), "Paste into the app you came from, or only copy."),
                row("Skin tone", "emoji.skin_tone", Kind::Choice(SKIN_TONES), "Used for every emoji that comes in skin tones."),
                row("Shortcodes anywhere", "emoji.shortcodes", Kind::Bool, "Typing :name: in any app (e.g. :thumbsup:) turns into the emoji."),
            ],
        )]),
        "YouTube Music" => groups(vec![(
            "YouTube Music",
            vec![
                row("Enabled", "ytmusic.enabled", Kind::Bool, "Play and control the YouTube Music Desktop App, with in-process search and library.").with_icon(g::AUDIO),
                row("Tray player", "ytmusic.tray", Kind::Bool, "A tray icon with the current track and playback controls.").with_icon(g::PIN),
                row("Column count", "ytmusic.columns", Kind::Columns, "Covers per row in YouTube Music's albums and playlists").with_icon(g::TILES),
                row("Volume step", "ytmusic.volume_step", Kind::Number, "How much Volume Up and Volume Down change the volume, in percent.").with_icon(g::VOLUME_2),
            ],
        )]),
        "Window" => groups(vec![
            (
                "Snapping",
                vec![
                    row("Cycle halves", "window.cycle", Kind::Bool, "Pressing Left Half again makes the window ⅔, then ⅓."),
                    row("Window gap", "window.gap", Kind::Number, "Space between snapped windows, in pixels."),
                    row("Screen gap", "window.screen_gap", Kind::Number, "Space between windows and the screen edges, in pixels."),
                ],
            ),
            (
                "Desktops",
                vec![row("Close empty desktops", "window.auto_close_empty_desktops", Kind::Bool, "Remove a desktop with no windows when you switch away from it.")],
            ),
        ]),
        "Files" => groups(vec![
            (
                "File search",
                vec![
                    row("File search", "files.enabled", Kind::Bool, "Find files and folders by name with Search Files."),
                    row("Hotkey", "files.hotkey", Kind::Hotkey, "Opens file search straight away."),
                ],
            ),
            (
                "Index",
                vec![
                    Row { path: vec![], ..row("Status", "", Kind::Status(Live::Index), "") },
                    Row { path: vec![], ..row("Rebuild index", "", Kind::Action("rebuild-index"), "Crawl the folders again and rescan the whole drives.") },
                ],
            ),
            (
                "Folders",
                vec![
                    row("Folders to search", "files.roots", Kind::List, "Full paths, e.g. D:\\Projects. With none, your user folder is searched."),
                    row("Skip names", "files.exclude", Kind::List, "File or folder names skipped wherever they appear, e.g. node_modules or *.log."),
                    row("Respect .gitignore", "files.gitignore", Kind::Bool, "Skip what .gitignore and .ignore files list. Folders only, not whole-drive search."),
                    row("Include hidden files", "files.hidden", Kind::Bool, "Also find files and folders marked hidden, in folder and whole-drive search."),
                ],
            ),
            (
                "Whole-drive search",
                vec![
                    row("Search whole drives", "files.ntfs", Kind::Bool, "Every NTFS drive, kept up to date live. Run \"Enable Fast File Search\" once first (asks for admin)."),
                    row("Drives", "files.drives", Kind::List, "Letters to index, e.g. C and D. With none, every NTFS drive."),
                    row("Skip folders", "files.skip", Kind::List, "Full paths left out with everything under them; also saves memory."),
                    row("Include removable drives", "files.removable", Kind::Bool, "NTFS drives only; network drives aren't searched."),
                ],
            ),
        ]),
        "Theme" => {
            let mut colours = vec![];
            for (label, key) in [
                ("Background", "background"),
                ("Text", "text"),
                ("Muted text", "muted"),
                ("Accent", "selected"),
            ] {
                colours.push(row(label, &format!("theme.{key}"), Kind::Text, "A colour like #1e1e2e. Leave empty to use the theme's own."));
            }
            groups(vec![("Mode", vec![row("Colour mode", "theme.mode", Kind::Choice(COLOUR_MODES), "System follows the light or dark setting of Windows.")]), ("Colours", colours)])
        }
        "Extensions" => {
            let mut r = groups(vec![
                (
                    "Extensions",
                    vec![
                        row("Background commands", "extensions.background", Kind::Bool, "Let commands that refresh on a schedule (e.g. every 5 minutes) run while procast is closed."),
                        row("Tray icons", "extensions.menu_bar", Kind::Bool, "Show menu-bar commands as icons in the notification area."),
                        row("Node.js", "extensions.node", Kind::Text, "The node program that runs extensions; \"node\" uses the one on your PATH. Needs version 22 or later."),
                        row("Memory per command (MB)", "extensions.memory_mb", Kind::Number, "A command using more than this is stopped, e.g. 256."),
                    ],
                ),
                (
                    "Script commands",
                    vec![row("Script folders", "scripts.dirs", Kind::List, "Raycast-style scripts (.ps1 .py .js .bat .cmd) in these folders become commands, e.g. D:\\Scripts. With none, %APPDATA%\\procast\\scripts.")],
                ),
            ]);
            for x in exts {
                let mut seen = vec![];
                for p in x.prefs.iter().chain(x.commands.iter().flat_map(|c| c.prefs.iter())) {
                    if seen.contains(&p.name) {
                        continue;
                    }
                    seen.push(p.name.clone());
                    let title = if p.title.is_empty() { &p.name } else { &p.title };
                    let kind = if p.kind == "checkbox" { Kind::Bool } else { Kind::Text };
                    let mut help = if p.description.is_empty() { String::new() } else { format!("{} ", p.description) };
                    if p.required {
                        help.push_str("Required.");
                    }
                    r.push(Row {
                        label: format!("{} › {title}", x.title),
                        help,
                        path: vec!["extension".into(), x.name.clone(), p.name.clone()],
                        kind,
                        group: "Extension preferences".into(),
                        icon: "",
                    });
                }
            }
            r
        }
        "Translator" => groups(vec![
            (
                "Languages",
                vec![
                    row("Translate from", "translator.from", Kind::Language(&[("Auto-Detect", S("auto"))]), "The language you type in; Auto-Detect lets Google tell.").with_icon(g::LANGUAGES),
                    row("Primary language", "translator.primary", Kind::Language(&[]), "What Translate turns your text into.").with_icon(g::LANGUAGES),
                    row("Secondary language", "translator.secondary", Kind::Language(&[("None", S(""))]), "A second translation under the first.").with_icon(g::LANGUAGES),
                    row("Fill with selected text", "translator.fill_selection", Kind::Bool, "Translate opens with the text selected in the app you came from.").with_icon(g::TEXT_CURSOR_INPUT),
                    row("Default action", "translator.action", Kind::Choice(&[("Copy", S("copy")), ("Paste", S("paste"))]), "What Enter does with a translation; Ctrl+Enter does the other.").with_icon(g::CLIPBOARD_PASTE),
                    row("Cross-language results first", "translator.cross_first", Kind::Bool, "A translation into the language you typed in goes last.").with_icon(g::ARROW_UP_DOWN),
                    row("HTTP proxy", "translator.proxy", Kind::Text, "Reach Google Translate through this proxy, e.g. http://127.0.0.1:8080. Empty: none.").with_icon(g::NETWORK),
                ],
            ),
            (
                "Dictionary",
                vec![row("Define words", "dictionary.enabled", Kind::Bool, "Type define and a word in root search for its meanings, offline, e.g. define dog. The word list (16 MB) downloads on first use.").with_icon(g::BOOK_OPEN)],
            ),
        ]),
        "Games" => groups(vec![(
            "Games",
            vec![
                row("Auto HDR for games", "games.auto_hdr", Kind::Bool, "On while a full-screen game is in front").with_icon(g::SUN_MEDIUM),
                row("Games", "games.list", Kind::List, "Program file names that always count as games, e.g. eldenring.exe. Full-screen D3D apps and borderless Steam, Epic, Xbox and Riot games are found by themselves.").with_icon(g::GAMEPAD_2),
            ],
        )]),
        "Typing Practice" => groups(vec![
            (
                "Lessons",
                vec![
                    row("Lesson", "typing.mode", Kind::Choice(TYPING_MODES), "Guided lessons add one letter at a time as you get faster; the others type common words, numbers or source code.").with_icon(g::BOOK_OPEN),
                    row("Target speed (WPM)", "typing.target_wpm", Kind::Number, "Words per minute a key must reach to count as learned, e.g. 35.").with_icon(g::GAUGE),
                    row("Recover keys", "typing.recover_keys", Kind::Bool, "Unlock a new key only when the previous keys are also above the target speed.").with_icon(g::ROTATE_CCW),
                    row("Keyboard order", "typing.keyboard_order", Kind::Bool, "Unlock letters in keyboard order (home row first) instead of by how common they are.").with_icon(g::KEYBOARD),
                    row("Natural words", "typing.natural_words", Kind::Bool, "Prefer real words; made-up words fill in when too few real ones fit the letters.").with_icon(g::TYPE),
                    row("Repeat words", "typing.repeat_words", Kind::Choice(TYPING_REPEATS), "How many times each word comes up in a row.").with_icon(g::REPEAT),
                    row("Unlock letters by hand", "typing.unlock_more", Kind::Choice(TYPING_UNLOCKED), "Letters in the lesson beyond the ones you have earned.").with_icon(g::LIST_ORDERED),
                    row("Capital letters", "typing.capitals", Kind::Choice(TYPING_PERCENT), "Share of words that start with a capital letter.").with_icon(g::HEADING),
                    row("Punctuation", "typing.punctuation", Kind::Choice(TYPING_PERCENT), "Share of words followed by punctuation.").with_icon(g::QUOTE),
                    row("Letters per lesson", "typing.lesson_letters", Kind::Choice(TYPING_LETTERS), "How long one lesson is.").with_icon(g::HASH),
                ],
            ),
            (
                "Typing",
                vec![
                    row("Stop on error", "typing.stop_on_error", Kind::Bool, "The cursor waits on a wrong key until you press the right one.").with_icon(g::OCTAGON_X),
                    row("Forgive errors", "typing.forgive_errors", Kind::Bool, "A wrong or skipped letter is fixed by itself once the next letters match.").with_icon(g::ERASER),
                    row("Space skips words", "typing.space_skips_words", Kind::Bool, "Space in the middle of a word jumps to the next word.").with_icon(g::SKIP_FORWARD),
                ],
            ),
            (
                "Text appearance",
                vec![
                    row("Font", "typing.font", Kind::Choice(TYPING_FONTS), "The monospace font of the lesson.").with_icon(g::TYPE),
                    row("Whitespace", "typing.whitespace", Kind::Choice(TYPING_WHITESPACE), "How a space is drawn in the lesson.").with_icon(g::MINUS),
                    row("Cursor", "typing.cursor", Kind::Choice(TYPING_CURSORS), "The shape of the cursor on the next letter.").with_icon(g::TEXT_CURSOR_INPUT),
                    row("Smooth cursor", "typing.smooth_cursor", Kind::Bool, "The cursor glides to the next letter instead of jumping.").with_icon(g::SPARKLES),
                ],
            ),
            (
                "Miscellaneous",
                vec![
                    row("Speed unit", "typing.speed_unit", Kind::Choice(TYPING_UNITS), "How speed is shown in lessons and results.").with_icon(g::TIMER),
                    row("Daily goal", "typing.daily_goal", Kind::Choice(TYPING_GOALS), "Minutes of practice a day to aim for.").with_icon(g::STAR),
                ],
            ),
        ]),
        "Focus" => groups(vec![(
            "Sessions",
            vec![
                row("Snooze duration", "focus.snooze_minutes", Kind::Choice(&[("1 min", N(1)), ("3 min", N(3)), ("5 min", N(5)), ("10 min", N(10))]), "").with_icon(g::COFFEE),
                row("Allow all websites", "focus.allow_all_on_empty_sites", Kind::Bool, "When a browser is allowed but no sites are listed").with_icon(g::GLOBE),
                row("Reopen closed apps", "focus.restore_apps", Kind::Bool, "When the session ends").with_icon(g::ROTATE_CCW),
                row("Play sound", "focus.sound", Kind::Bool, "").with_icon(g::VOLUME_2),
            ],
        )]),
        "Screen Time" => groups(vec![(
            "Screen Time",
            vec![
                row("Track screen time", "screen_time.enabled", Kind::Bool, "Record which app and website is in front, idle time left out. Websites need the procast browser extension.").with_icon(g::MONITOR),
                row("Productive categories", "screen_time.productive", Kind::List, "Focus categories the dashboard counts as productive, e.g. Development.").with_icon(g::THUMBS_UP),
                row("Distracting categories", "screen_time.distracting", Kind::List, "Focus categories the dashboard counts as distracting, e.g. Social.").with_icon(g::THUMBS_DOWN),
                row("Weekly summary", "screen_time.weekly_summary", Kind::Bool, "A notice on Monday with last week's total.").with_icon(g::BELL),
            ],
        )]),
        "Calendar" => {
            let feeds = config::parse(text).map(|c| c.calendar_feed).unwrap_or_default();
            let feed = |i: Option<usize>| {
                let (label, path) = match i {
                    Some(i) => {
                        let f = &feeds[i];
                        (if f.name.trim().is_empty() { crate::calendar::provider(&f.url) } else { f.name.clone() }, vec!["calendar_feed".into(), i.to_string(), "name".into()])
                    }
                    None => ("Add Calendar…".into(), vec![]),
                };
                Row { label, help: String::new(), path, kind: Kind::Feed(i), group: "Calendars".into(), icon: g::CALENDAR_CLOCK }
            };
            let mut out: Vec<Row> = (0..feeds.len()).map(Some).chain([None]).map(feed).collect();
            out.extend(groups(vec![(
                "",
                vec![
                    row("Refresh every", "calendar.refresh_minutes", Kind::Choice(&[("5 min", N(5)), ("15 min", N(15)), ("30 min", N(30)), ("60 min", N(60))]), "How often the ICS feeds are fetched").with_icon(g::REFRESH),
                    row("Remind me before", "calendar.remind_minutes", Kind::Choice(&[("Off", N(0)), ("2 min", N(2)), ("5 min", N(5)), ("10 min", N(10)), ("15 min", N(15)), ("30 min", N(30))]), "A notice with Join, before each meeting with a link").with_icon(g::BELL),
                    row("Confirm before joining", "calendar.confirm_join", Kind::Bool, "Ask before opening the meeting link").with_icon(g::VIDEO),
                    row("Next meeting in search", "calendar.next_in_search", Kind::Bool, "Show the next meeting within 15 minutes at the top of search").with_icon(g::CALENDAR_CLOCK),
                    row("Ignore events with", "calendar.ignore", Kind::Csv, "Comma-separated words; matching events are hidden").with_icon(g::BAN),
                ],
            )]));
            out
        }
        "Screenshots" => groups(vec![(
            "",
            vec![
                row("Column count", "screenshots.columns", Kind::Columns, "Thumbnails per row in Search Screenshots").with_icon(g::TILES),
                row("Folders to search", "screenshots.folders", Kind::List, "Full paths, e.g. D:\\Shots. With none, Pictures\\Screenshots").with_icon(g::FOLDER),
                row("Include all media", "screenshots.all_media", Kind::Bool, "Also list the videos there; their text is not read").with_icon(g::PICTURE),
                row("Text recognition", "screenshots.ocr", Kind::Bool, "Read the text in screenshots with Windows' own OCR, offline").with_icon(g::SCAN_TEXT),
                row("Read cloud-only files", "screenshots.cloud", Kind::Bool, "Downloads OneDrive files to read them").with_icon(g::CLOUD),
                // 1 hour to 1 year, or Forever: what `[screenshots] keep` takes.
                row("Keep screenshots for", "screenshots.keep", Kind::Choice(&CLIPBOARD_KEEP[1..]), "Pinned screenshots are kept").with_icon(g::CLOCK),
            ],
        )]),
        "Notes" => groups(vec![(
            "",
            vec![
                row("Notes folder", "notes.folder", Kind::Text, "One markdown file per note. Empty: %APPDATA%\\procast\\notes").with_icon(g::FOLDER),
                row("Keep deleted notes for", "notes.keep_deleted_days", Kind::Choice(&[("7 days", N(7)), ("30 days", N(30)), ("90 days", N(90))]), "Then Recently Deleted Notes removes them").with_icon(g::ARCHIVE_RESTORE),
            ],
        )]),
        "Shortcuts" => vec![],
        _ => {
            let watcher = if crate::foreground::RUNNING.load(std::sync::atomic::Ordering::Relaxed) { "Foreground watcher: running" } else { "Foreground watcher: stopped" };
            vec![
                Row { label: "Open config.toml".into(), help: format!("Every setting in one text file, with comments: {}. Saved changes apply within 2 seconds.", config::path().display()), path: vec![], kind: Kind::Open("config.toml"), group: "Files".into(), icon: "" },
                Row { label: "Open extensions log".into(), help: "Errors and console output from extensions, plus file index status.".into(), path: vec![], kind: Kind::Open("extensions.log"), group: "Files".into(), icon: "" },
                Row { group: "Debugging".into(), path: vec![], ..row(watcher, "", Kind::Status(Live::Foreground), "Tells Auto HDR and Focus which window is in front.").with_icon(g::EYE) },
            ]
        }
    }
}

/// Whether settings search lists row `r` of section `name`: its label, help, group or section
/// name holds every word of `query`. A Filter row only narrows its page, so never.
fn found(query: &str, name: &str, r: &Row) -> bool {
    r.kind != Kind::Filter && has_words(query, &format!("{} {} {} {name}", r.label, r.help, r.group))
}

/// Settings search: every section's `found` rows, each group titled "Section › Group" (just
/// "Section" when the group has no name or repeats it); then the Shortcuts commands, by name and
/// alias, last because they outnumber the settings.
fn search(query: &str, exts: &[ext::Extension], text: &str, items: &[Item]) -> Vec<Row> {
    let mut out = vec![];
    for (s, name) in SECTIONS.iter().enumerate() {
        for r in rows(s, exts, text) {
            if found(query, name, &r) {
                let group = if r.group.is_empty() || r.group == *name { name.to_string() } else { format!("{name} › {}", r.group) };
                out.push(Row { group, ..r });
            }
        }
    }
    out.extend(items.iter().enumerate().filter(|(_, it)| has_words(query, &format!("{} {}", it.title, it.alias))).map(|(i, it)| command_row(i, it, "Shortcuts")));
    out
}

/// A GPUI keystroke -> the hotkey syntax config.toml uses ("Ctrl+Alt+K").
fn hotkey_from(ev: &KeyDownEvent) -> Option<String> {
    let k = &ev.keystroke;
    let key = match k.key.as_str() {
        "control" | "shift" | "alt" | "platform" | "function" => return None,
        "space" => "Space".to_string(),
        "pageup" => "PageUp".into(),
        "pagedown" => "PageDown".into(),
        "capslock" => "CapsLock".into(),
        s if s.len() == 1 => s.to_uppercase(),
        s => {
            let mut c = s.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        }
    };
    let m = &k.modifiers;
    if m.control && m.alt && m.shift && m.platform {
        return Some(format!("Hyper+{key}"));
    }
    let parts: Vec<&str> = [(m.control, "Ctrl"), (m.alt, "Alt"), (m.shift, "Shift"), (m.platform, "Win")].into_iter().filter(|(on, _)| *on).map(|(_, n)| n).collect();
    Some(parts.into_iter().chain([key.as_str()]).collect::<Vec<_>>().join("+"))
}

pub struct Settings {
    text: String,
    exts: Vec<ext::Extension>,
    /// Every launcher item, for the Shortcuts table.
    items: Vec<Item>,
    category: usize,
    filter: String,
    /// The sidebar's search, as typed; while it has words the content area lists `search`.
    query: String,
    search: Entity<EditableTextState>,
    /// Kept apart from `_subs`, which `build_inputs` clears.
    _search: Subscription,
    /// To tell the launcher what a button asked for.
    tx: UnboundedSender<Msg>,
    /// The file index line, kept current by the launcher.
    index_status: Arc<RwLock<String>>,
    /// When each calendar feed last came, kept current by the launcher.
    feeds: crate::calendar::FeedStatus,
    /// `[launcher]` as last saved: the Shortcuts table reads hotkeys and on/off from here
    /// instead of re-parsing the file for every row.
    launcher: config::Launcher,
    section: usize,
    selected: usize,
    inputs: HashMap<String, Entity<EditableTextState>>,
    recording: bool,
    /// The footer message and whether it is an error.
    status: Option<(bool, String)>,
    focus: FocusHandle,
    _subs: Vec<Subscription>,
    /// The caption bar's colours as last set, with Windows' appearance then, so DWM is called only when either changes.
    dark_caption: Option<(u32, u32, gpui::WindowAppearance)>,
    /// Kept apart from `_subs`, which `build_inputs` clears on every page change.
    _appearance: Subscription,
    /// An open language dropdown; it takes the keys first. Its search text is `menu_input`.
    menu: Option<OpenMenu>,
    menu_input: Entity<EditableTextState>,
    _menu_filter: Subscription,
}

struct OpenMenu {
    menu: menu::Menu,
    /// The setting a pick writes.
    path: Vec<String>,
    scroll: ScrollHandle,
}

impl Settings {
    pub fn new(items: Vec<Item>, tx: UnboundedSender<Msg>, index_status: Arc<RwLock<String>>, feeds: crate::calendar::FeedStatus, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let menu_input = cx.new(|cx| EditableTextState::new(StringStorage::default(), cx));
        let _menu_filter = cx.subscribe(&menu_input, |this, input, _: &TextChanged, cx| {
            if let Some(open) = &mut this.menu {
                open.menu.set_filter(input.read(cx).as_str());
                cx.notify();
            }
        });
        let search = cx.new(|cx| EditableTextState::new(StringStorage::default(), cx));
        let _search = cx.subscribe(&search, |this, input, _: &TextChanged, cx| {
            let query = input.read(cx).as_str().to_string();
            if query != this.query {
                // The results replace the rows: the selected one saves first.
                this.commit(cx);
                this.recording = false;
                this.query = query;
                this.selected = 0;
                this.build_inputs(cx);
                cx.notify();
            }
        });
        let mut this = Self {
            menu: None,
            menu_input,
            _menu_filter,
            query: String::new(),
            search,
            _search,
            text: std::fs::read_to_string(config::path()).unwrap_or_default(),
            tx,
            index_status,
            feeds,
            launcher: config::load().map(|c| c.launcher).unwrap_or_default(),
            exts: ext::scan(),
            items,
            category: 0,
            filter: String::new(),
            // PROCAST_OPEN_SETTINGS=<page> opens on that page (screenshots and checks).
            section: std::env::var("PROCAST_OPEN_SETTINGS").ok().and_then(|s| SECTIONS.iter().position(|x| *x == s)).unwrap_or(0),
            selected: 0,
            inputs: HashMap::new(),
            recording: false,
            status: None,
            focus: cx.focus_handle(),
            _subs: vec![],
            dark_caption: None,
            // gpui doesn't repaint on a Windows theme change: without this the content and the
            // caption wait for an unrelated repaint.
            _appearance: cx.observe_window_appearance(window, |_, _, cx| cx.notify()),
        };
        this.build_inputs(cx);
        this.focus_row(window, cx);
        this
    }

    /// Fresh launcher items when the window is brought back; rows keep their indices
    /// until the section is next entered.
    pub fn set_items(&mut self, items: Vec<Item>) {
        if SECTIONS[self.section] != "Shortcuts" && !self.searching() {
            self.items = items;
        }
    }

    /// Whether the content area lists search results instead of the section.
    fn searching(&self) -> bool {
        !self.query.trim().is_empty()
    }

    /// The launcher wrote config.toml (Add Calendar): the Calendars list shows the new feed.
    /// Every save here reads the file afresh, so this copy only draws rows.
    pub fn reread(&mut self, cx: &mut Context<Self>) {
        if let Ok(text) = crate::focus::text_or_empty(std::fs::read_to_string(config::path())) {
            self.text = text;
        }
        cx.notify();
    }

    fn rows(&self) -> Vec<Row> {
        if self.searching() {
            return search(&self.query, &self.exts, &self.text, &self.items);
        }
        if SECTIONS[self.section] == "Shortcuts" {
            return self.shortcut_rows();
        }
        let section = SECTIONS[self.section];
        let mut out = rows(self.section, &self.exts, &self.text);
        if !matches!(section, "Translator" | "Screenshots" | "Focus" | "Screen Time" | "Notes") {
            return out;
        }
        // Then its commands (their subtitle is the section's name), each with its alias and hotkey.
        out.extend(self.items.iter().enumerate().filter(|(_, it)| it.subtitle == section).map(|(i, it)| Row {
            label: it.title.clone(),
            help: String::new(),
            path: vec!["launcher".into(), "aliases".into(), key_of(it)],
            kind: Kind::Command(i),
            group: "Commands".into(),
            icon: "",
        }));
        if section == "Focus" {
            out.extend(focus_categories(&self.text));
        }
        out
    }

    /// The Shortcuts table: category and filter, then every matching item.
    fn shortcut_rows(&self) -> Vec<Row> {
        let mut out = vec![
            Row { label: "Show".into(), help: "Pick a kind, or press Enter for the next one.".into(), path: vec![], kind: Kind::Category, group: String::new(), icon: "" },
            Row { label: "Find".into(), help: "Type part of a name or alias.".into(), path: vec!["shortcuts-filter".into()], kind: Kind::Filter, group: String::new(), icon: "" },
        ];
        let want = CATEGORIES[self.category];
        for (i, it) in self.items.iter().enumerate() {
            if (want == "All" || category(it) == want) && has_words(&self.filter, &format!("{} {} {}", it.title, it.subtitle, it.alias)) {
                out.push(command_row(i, it, if self.category == 0 { "Everything" } else { CATEGORIES[self.category] }));
            }
        }
        out
    }

    fn build_inputs(&mut self, cx: &mut Context<Self>) {
        self.inputs.clear();
        self._subs.clear();
        for r in self.rows() {
            if matches!(r.kind, Kind::Text | Kind::Number | Kind::List | Kind::Csv | Kind::Command(_)) {
                let value = match r.kind {
                    Kind::Command(i) => self.launcher.aliases.get(&key_of(&self.items[i])).cloned().unwrap_or_default(),
                    // A list's input is its Add field.
                    Kind::List => String::new(),
                    Kind::Csv => csv_text(&config::shown_value(&self.text, &r.path)),
                    _ if multiline(&r.path) => config::shown_value(&self.text, &r.path).replace('\n', "\\n"),
                    _ => config::shown_value(&self.text, &r.path),
                };
                let input = cx.new(|cx| EditableTextState::new(StringStorage::default(), cx));
                input.update(cx, |s, cx| s.emplace(&value, cx));
                self.inputs.insert(r.path.join("."), input);
            }
            if r.kind == Kind::Filter {
                let input = cx.new(|cx| EditableTextState::new(StringStorage::default(), cx));
                input.update(cx, |s, cx| s.emplace(&self.filter, cx));
                self._subs.push(cx.subscribe(&input, |this, input, _: &TextChanged, cx| {
                    this.filter = input.read(cx).as_str().to_string();
                    cx.notify();
                }));
                self.inputs.insert(r.path.join("."), input);
            }
        }
    }

    fn focus_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.rows();
        let handle = rows.get(self.selected).and_then(|r| self.inputs.get(&r.path.join("."))).map(|i| i.focus_handle(cx)).unwrap_or_else(|| self.focus.clone());
        window.focus(&handle, cx);
        cx.notify();
    }

    fn save(&mut self, path: &[String], value: toml_edit::Value, cx: &mut Context<Self>) {
        match config::edit_file(&config::path(), |t| config::write_value(t, path, value)) {
            Ok((cfg, text)) => {
                self.launcher = cfg.launcher;
                self.text = text;
                // Named by its row; a hotkey saved from a Shortcuts row has no row of its own path.
                let rows = self.rows();
                let name = rows.iter().find(|r| r.path == path).or(rows.get(self.selected)).map_or_else(|| path.join("."), |r| r.label.clone());
                self.status = Some((false, format!("{name} saved")));
            }
            Err(e) => self.status = Some((true, e)),
        }
        cx.notify();
    }

    /// Saves the selected text-like row if its input differs from the file.
    fn commit(&mut self, cx: &mut Context<Self>) {
        let rows = self.rows();
        let Some(r) = rows.get(self.selected).filter(|r| r.kind != Kind::Filter) else { return };
        let Some(input) = self.inputs.get(&r.path.join(".")).cloned() else { return };
        let mut typed = input.read(cx).as_str().trim().to_string();
        if multiline(&r.path) {
            typed = typed.replace("\\n", "\n");
        }
        if r.kind == Kind::List {
            // The Add field: append what was typed ("a; b" adds both).
            if typed.is_empty() {
                return;
            }
            let mut list = self.list(&r.path);
            for part in typed.split(';').map(str::trim).filter(|p| !p.is_empty()) {
                if !list.iter().any(|l| l == part) {
                    list.push(part.to_string());
                }
            }
            input.update(cx, |s, cx| s.emplace("", cx));
            return self.save_list(&r.path, list, cx);
        }
        if r.kind == Kind::Csv {
            let list = csv_list(&typed);
            if list != self.list(&r.path) {
                self.save_list(&r.path, list, cx);
            }
            return;
        }
        if typed == config::shown_value(&self.text, &r.path) {
            return;
        }
        let value: toml_edit::Value = match r.kind {
            Kind::Number => match typed.parse::<f64>() {
                // Whole numbers stay integers in the file; fractions (e.g. width 0.5) are floats.
                Ok(n) if n > 0. && n.fract() == 0. => (n as i64).into(),
                Ok(n) if n > 0. => n.into(),
                _ => {
                    self.status = Some((true, format!("{} must be a positive number", r.label)));
                    return cx.notify();
                }
            },
            _ => typed.into(),
        };
        let path = r.path.clone();
        self.save(&path, value, cx);
    }

    /// Adds, copies or deletes a snippet or quicklink, then selects what changed.
    fn edit_table(&mut self, list: &'static str, edit: config::TableEdit, window: &mut Window, cx: &mut Context<Self>) {
        // From search results, first the list's own page: there the new or copied one shows and the
        // selection after a delete stays in that list. Before the edit, so the commit leaving search
        // can't write a stale input onto the row that takes a deleted one's place.
        if self.searching() {
            self.show_section(table_page(list), window, cx);
        }
        let (verb, removed) = match edit {
            config::TableEdit::Add(_) => ("added", None),
            config::TableEdit::Duplicate(_) => ("copied", None),
            config::TableEdit::Replace(..) => ("saved", None),
            config::TableEdit::Remove(i) => ("deleted", Some(i)),
        };
        let text = match config::edit_file(&config::path(), |t| config::edit_table(t, list, edit)) {
            Ok((_, t)) => t,
            Err(e) => {
                self.status = Some((true, e));
                return cx.notify();
            }
        };
        self.text = text;
        self.build_inputs(cx);
        let rows = self.rows();
        let name_rows: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| r.path.len() == 3 && r.path[2] == "name").map(|(i, _)| i).collect();
        // A new one is last; after a delete, the one that took its place (or the new last).
        let at = match removed {
            None => name_rows.last(),
            Some(i) => name_rows.get(i).or(name_rows.last()),
        };
        self.selected = at.copied().unwrap_or(0);
        self.status = Some((false, format!("{} {verb}", capital(list))));
        self.focus_row(window, cx);
    }

    /// Delete (or the row's bin) on calendar `i`: removed only while config.toml still has
    /// that address there; any other failure says no more than "Couldn't save config.toml".
    fn delete_feed(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        // From search results, first the Calendar page with this calendar's row selected (calendars
        // lead it), so the selection after the delete is the next calendar, not an unrelated result.
        if self.searching() {
            self.show_section("Calendar", window, cx);
            self.selected = i;
        }
        let url = config::shown_value(&self.text, &["calendar_feed".into(), i.to_string(), "url".into()]);
        match crate::calendar::save_feeds(&config::path(), |t| crate::calendar::remove_feed(t, i, &url)) {
            Ok((_, text)) => {
                self.text = text;
                self.status = Some((false, "Calendar deleted".into()));
            }
            Err(e) => {
                // The list as the file has it now.
                self.reread(cx);
                self.status = Some((true, e));
            }
        }
        self.selected = self.selected.min(self.rows().len().saturating_sub(1));
        self.focus_row(window, cx);
    }

    /// A list setting's entries (the default when the file doesn't set it).
    fn list(&self, path: &[String]) -> Vec<String> {
        config::shown_value(&self.text, path).split("; ").filter(|s| !s.is_empty()).map(String::from).collect()
    }

    fn save_list(&mut self, path: &[String], list: Vec<String>, cx: &mut Context<Self>) {
        self.save(path, list.iter().map(String::as_str).collect::<toml_edit::Array>().into(), cx);
    }

    /// The × on a list chip.
    fn remove_entry(&mut self, path: Vec<String>, entry: String, cx: &mut Context<Self>) {
        let mut list = self.list(&path);
        list.retain(|e| *e != entry);
        self.save_list(&path, list, cx);
    }

    /// A list chip's ← arrow: one place earlier (fallback order matters).
    fn move_entry_up(&mut self, path: Vec<String>, entry: String, cx: &mut Context<Self>) {
        let mut list = self.list(&path);
        if let Some(i) = list.iter().position(|e| *e == entry).filter(|i| *i > 0) {
            list.swap(i, i - 1);
            self.save_list(&path, list, cx);
        }
    }

    /// The name a list entry shows: an item key becomes the item's title.
    fn entry_label(&self, kind: &Kind, entry: &str) -> String {
        match kind {
            Kind::Keys => self.items.iter().find(|it| it.key.as_deref() == Some(entry)).map_or_else(|| entry.to_string(), |it| it.title.clone()),
            _ => entry.to_string(),
        }
    }

    fn select(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.commit(cx);
        self.recording = false;
        self.selected = i.min(self.rows().len().saturating_sub(1));
        self.focus_row(window, cx);
    }

    /// Opens the section named `name` (the launcher's Add Folder opens Screenshots).
    pub fn show_section(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(i) = SECTIONS.iter().position(|s| *s == name) {
            self.set_section(i, window, cx);
        }
    }

    fn set_section(&mut self, s: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.commit(cx);
        self.recording = false;
        self.menu = None;
        self.section = s % SECTIONS.len();
        self.selected = 0;
        // Inputs are built for every row the table can show.
        self.filter.clear();
        self.category = 0;
        // A section shown ends the search (Esc shows the one it was typed over).
        if !self.query.is_empty() {
            self.query.clear();
            self.search.update(cx, |s, cx| s.emplace("", cx));
        }
        self.build_inputs(cx);
        self.focus_row(window, cx);
    }

    /// Enter / click on a row.
    fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.rows();
        let Some(r) = rows.get(self.selected) else { return };
        let current = config::shown_value(&self.text, &r.path);
        match &r.kind {
            Kind::Bool => {
                let on = current == "true";
                self.save(&r.path, (!on).into(), cx);
            }
            Kind::Choice(opts) => {
                let i = choice_at(opts, &current, &r.path).map_or(0, |i| (i + 1) % opts.len());
                self.save(&r.path, opts[i].1.value(), cx);
            }
            Kind::Columns => {
                let i = COLUMN_COUNTS.iter().position(|n| n.to_string() == current).map_or(0, |i| (i + 1) % COLUMN_COUNTS.len());
                self.save(&r.path, COLUMN_COUNTS[i].into(), cx);
            }
            Kind::Language(lead) => {
                self.menu_input.update(cx, |s, cx| s.emplace("", cx));
                window.focus(&self.menu_input.focus_handle(cx), cx);
                self.menu = Some(OpenMenu { menu: language_menu(lead, &current), path: r.path.clone(), scroll: ScrollHandle::new() });
                cx.notify();
            }
            Kind::Hotkey | Kind::Command(_) => {
                self.commit(cx);
                self.recording = true;
                self.status = Some((false, "Recording a hotkey".into()));
                window.focus(&self.focus, cx);
                cx.notify();
            }
            Kind::Open(file) => crate::win::open(&config::dir().join(file).to_string_lossy()),
            Kind::Text | Kind::Number | Kind::List | Kind::Csv => self.commit(cx),
            Kind::Feed(None) => drop(self.tx.unbounded_send(Msg::AddCalendar)),
            Kind::Feed(Some(_)) => {}
            Kind::Category => {
                self.category = (self.category + 1) % CATEGORIES.len();
                cx.notify();
            }
            Kind::TableAdd(list) => {
                let fields: &[(&str, &str)] = if *list == "snippet" { &[("name", "New snippet"), ("keyword", ""), ("text", "")] } else { &[("name", "New quicklink"), ("keyword", ""), ("url", "https://www.google.com/search?q={query}")] };
                self.edit_table(list, config::TableEdit::Add(fields), window, cx);
            }
            Kind::Action("rebuild-index") => drop(self.tx.unbounded_send(Msg::RebuildIndex)),
            Kind::Action(_) | Kind::Status(_) | Kind::Filter | Kind::Keys | Kind::TableItem(..) => {}
        }
    }

    /// Hands a key to the open dropdown; false when none is open.
    fn menu_key(&mut self, key: menu::Key, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(open) = &mut self.menu else { return false };
        match open.menu.key(key) {
            menu::Event::Picked(i) => self.menu_pick(i, window, cx),
            menu::Event::Closed => self.close_menu(window, cx),
            menu::Event::None => {
                if let Some(k) = open.menu.selected_row() {
                    open.scroll.scroll_to_item(k);
                }
                cx.notify()
            }
        }
        true
    }

    /// Closes the dropdown and saves entry `i` to its setting.
    fn menu_pick(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.menu.take() else { return };
        self.save(&open.path, open.menu.entries[i].id.as_str().into(), cx);
        self.focus_row(window, cx);
    }

    fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        self.focus_row(window, cx);
    }

    /// Where a row's hotkey lives: its own key, or the item's entry under `[launcher.hotkeys]`.
    fn hotkey_path(&self, r: &Row) -> Vec<String> {
        match r.kind {
            Kind::Command(i) => vec!["launcher".into(), "hotkeys".into(), key_of(&self.items[i])],
            _ => r.path.clone(),
        }
    }

    /// The other setting already using this hotkey, by name.
    fn hotkey_owner(&self, spec: &str, except: &[String]) -> Option<String> {
        let want = config::parse_hotkey(spec).ok()?;
        let cfg = config::parse(&self.text).ok()?;
        let builtin = [("hotkey", "Open procast", &cfg.hotkey), ("clipboard.hotkey", "Clipboard History", &cfg.clipboard.hotkey), ("emoji.hotkey", "Emoji", &cfg.emoji.hotkey), ("files.hotkey", "Search Files", &cfg.files.hotkey)];
        let builtin = builtin.into_iter().map(|(p, name, h)| (p.split('.').map(String::from).collect::<Vec<_>>(), name.to_string(), h.clone()));
        let commands = cfg.launcher.hotkeys.iter().map(|(k, h)| {
            let name = self.items.iter().find(|it| it.key.as_deref() == Some(k)).map_or(k.clone(), |it| it.title.clone());
            (vec!["launcher".into(), "hotkeys".into(), k.clone()], name, h.clone())
        });
        builtin.chain(commands).find(|(p, _, h)| p != except && config::parse_hotkey(h).ok() == Some(want)).map(|(_, name, _)| name)
    }

    /// Ctrl+D on a Shortcuts row: switch the item off everywhere, or back on.
    fn toggle_enabled(&mut self, i: usize, cx: &mut Context<Self>) {
        let key = key_of(&self.items[i]);
        let mut list = self.launcher.disabled.clone();
        let off = !list.contains(&key);
        list.retain(|k| *k != key);
        if off {
            list.push(key);
        }
        self.save(&["launcher".into(), "disabled".into()], list.iter().map(String::as_str).collect::<toml_edit::Array>().into(), cx);
        if self.status.as_ref().is_some_and(|(error, _)| !error) {
            self.status = Some((false, format!("{} switched {}", self.items[i].title, if off { "off" } else { "on" })));
        }
    }

    fn is_off(&self, i: usize) -> bool {
        self.launcher.is_disabled(&key_of(&self.items[i]))
    }

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.is_some() {
            return;
        }
        let k = &ev.keystroke;
        // Ctrl+F from anywhere, or a character typed with no text field focused, goes to the search.
        let plain = !(k.modifiers.control || k.modifiers.alt || k.modifiers.platform);
        let typed = k.key_char.as_deref().filter(|c| plain && !c.trim().is_empty() && self.focus.is_focused(window));
        if !self.recording && (typed.is_some() || k.modifiers.control && !k.modifiers.alt && k.key == "f") {
            window.focus(&self.search.focus_handle(cx), cx);
            self.search.update(cx, |s, cx| match typed {
                Some(c) => s.emplace(&format!("{}{c}", self.query), cx),
                None => s.select_document(cx),
            });
            return cx.stop_propagation();
        }
        let rows = self.rows();
        let Some(r) = rows.get(self.selected) else { return };
        if !self.recording {
            match r.kind {
                Kind::Command(i) if k.modifiers.control && k.key == "d" => self.toggle_enabled(i, cx),
                Kind::TableItem(list, i) if k.modifiers.control && k.key == "d" => self.edit_table(list, config::TableEdit::Duplicate(i), window, cx),
                Kind::TableItem(list, i) if k.key == "delete" && !k.modifiers.modified() => self.edit_table(list, config::TableEdit::Remove(i), window, cx),
                Kind::Feed(Some(i)) if k.key == "delete" && !k.modifiers.modified() => self.delete_feed(i, window, cx),
                _ => return,
            }
            return cx.stop_propagation();
        }
        let path = self.hotkey_path(r);
        if matches!(k.key.as_str(), "backspace" | "delete") && !k.modifiers.modified() {
            self.recording = false;
            return self.save(&path, "".into(), cx);
        }
        let Some(spec) = hotkey_from(ev) else { return };
        self.recording = false;
        match config::parse_hotkey(&spec) {
            Ok(_) => match self.hotkey_owner(&spec, &path) {
                Some(owner) => {
                    self.status = Some((true, format!("{spec} is already used by {owner}")));
                    cx.notify();
                }
                None => self.save(&path, spec.into(), cx),
            },
            Err(e) => {
                self.status = Some((true, e));
                cx.notify();
            }
        }
    }

    fn control(&self, r: &Row, on: bool, t: &design::Tokens, me: &gpui::WeakEntity<Self>) -> AnyElement {
        if let Some(color) = swatch(r, t) {
            return div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().size(px(design::CAP)).flex_none().rounded(px(design::r::XS)).border_1().border_color(t.border).bg(color))
                .child(self.input_control(r, on, t, me))
                .into_any_element();
        }
        self.input_control(r, on, t, me)
    }

    fn text_box(&self, r: &Row, on: bool, t: &design::Tokens) -> AnyElement {
        let Some(input) = self.inputs.get(&r.path.join(".")) else { return div().into_any_element() };
        let width = match r.kind {
            Kind::Number => 120.,
            Kind::List | Kind::Csv => 240.,
            Kind::Filter => 320.,
            Kind::Command(_) => 110.,
            _ => 440.,
        };
        design::field(on, t)
            .w(px(width))
            .min_w(px(80.))
            .flex_shrink(1.)
            .child(
                text_input(SharedString::from(format!("set-{}", r.path.join("."))))
                    .state(input.downgrade())
                    .placeholder(match r.kind {
                        Kind::List => "Add an entry…",
                        Kind::Csv => "lunch, focus time",
                        Kind::Filter => "Filter by name or alias…",
                        Kind::Command(_) => "Alias…",
                        _ => "",
                    })
                    .placeholder_color(t.text_faint)
                    .caret_color(t.accent)
                    .w_full()
                    .whitespace_nowrap(),
            )
            .into_any_element()
    }

    fn input_control(&self, r: &Row, on: bool, t: &design::Tokens, me: &gpui::WeakEntity<Self>) -> AnyElement {
        let value = config::shown_value(&self.text, &r.path);
        match &r.kind {
            Kind::Text | Kind::Number | Kind::Csv | Kind::Filter | Kind::Command(_) => self.text_box(r, on, t),
            // Drawn whole by `row_view`.
            Kind::Feed(_) => div().into_any_element(),
            Kind::List | Kind::Keys => {
                let entries = self.list(&r.path);
                let kind = r.kind.clone();
                let ordered = r.path.last().is_some_and(|k| k == "fallbacks");
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .children(entries.iter().enumerate().map(|(n, e)| {
                        let (rm, up) = (me.clone(), me.clone());
                        let (path, path2, e1, e2) = (r.path.clone(), r.path.clone(), e.clone(), e.clone());
                        // An entry is a Field holding its name and its buttons.
                        design::field(false, t)
                            .pr(px(4.))
                            .gap(px(4.))
                            .text_size(px(design::ts::BODY_SM))
                            .child(self.entry_label(&kind, e))
                            .when(ordered && n > 0, |d| {
                                d.child(
                                    div()
                                        .id(SharedString::from(format!("up-{}-{e}", r.path.join("."))))
                                        .size(px(design::CAP + 4.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(design::r::XS))
                                        .hover(|s| s.bg(t.surface_strong))
                                        .on_click(move |_, _, cx| {
                                            cx.stop_propagation();
                                            drop(up.update(cx, |this, cx| this.move_entry_up(path2.clone(), e2.clone(), cx)))
                                        })
                                        .child(design::icon(design::g::BACK, design::ic::SM, t.text_muted)),
                                )
                            })
                            .child(
                                div()
                                    .id(SharedString::from(format!("rm-{}-{e}", r.path.join("."))))
                                    .size(px(design::CAP + 4.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(design::r::XS))
                                    .hover(|s| s.bg(t.surface_strong))
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        drop(rm.update(cx, |this, cx| this.remove_entry(path.clone(), e1.clone(), cx)))
                                    })
                                    .child(design::icon(design::g::CANCEL, design::ic::SM, t.text_muted)),
                            )
                    }))
                    .when(entries.is_empty() && r.kind == Kind::Keys, |d| d.child(div().text_size(px(design::ts::BODY_SM)).text_color(t.text_muted).child("None yet")))
                    .when(r.kind == Kind::List, |d| d.child(self.text_box(r, on, t)))
                    .into_any_element()
            }
            Kind::Bool => design::toggle(value == "true", t).into_any_element(),
            &Kind::Choice(opts) => {
                let me = me.clone();
                let path = r.path.clone();
                let on = choice_at(opts, &value, &r.path);
                choices(opts.iter().map(|o| o.0), on, stacked(&r.kind), t, &r.path.join("."), move |k, cx| {
                    drop(me.update(cx, |this, cx| this.save(&path, opts[k].1.value(), cx)));
                })
            }
            Kind::Columns => design::segment_track(
                COLUMN_COUNTS.map(|n| {
                    let (me, path) = (me.clone(), r.path.clone());
                    design::columns_segment(n as usize, value == n.to_string(), t).id(SharedString::from(format!("{}={n}", r.path.join(".")))).on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        drop(me.update(cx, |this, cx| this.save(&path, n.into(), cx)));
                    })
                }),
                t,
            )
            .into_any_element(),
            Kind::Language(lead) => design::dropdown(design::g::FILTER, &language_label(lead, &value), t).into_any_element(),
            Kind::Hotkey => design::hotkey_control(&value, self.recording && on, t).into_any_element(),
            Kind::Open(_) => design::button("Open", design::Button::Quiet, on, t).into_any_element(),
            Kind::Action(_) => design::button("Rebuild", design::Button::Quiet, on, t).into_any_element(),
            Kind::Status(Live::Index) => div().text_size(px(design::ts::BODY_SM)).text_color(t.text_muted).child(self.index_status.read().unwrap().clone()).into_any_element(),
            Kind::Status(Live::Foreground | Live::Nothing) => div().into_any_element(),
            Kind::TableAdd(_) => design::button("Add", design::Button::Quiet, on, t).into_any_element(),
            &Kind::TableItem(list, i) => {
                let (copy, delete) = (me.clone(), me.clone());
                div()
                    .flex()
                    .gap(px(8.))
                    .child(design::button("Copy", design::Button::Quiet, false, t).id(SharedString::from(format!("copy-{list}-{i}"))).on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        drop(copy.update(cx, |this, cx| this.edit_table(list, config::TableEdit::Duplicate(i), window, cx)))
                    }))
                    .child(design::button("Delete", design::Button::Danger, false, t).id(SharedString::from(format!("delete-{list}-{i}"))).on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        drop(delete.update(cx, |this, cx| this.edit_table(list, config::TableEdit::Remove(i), window, cx)))
                    }))
                    .into_any_element()
            }
            Kind::Category => {
                let me = me.clone();
                choices(CATEGORIES.iter().copied(), Some(self.category), stacked(&r.kind), t, "category", move |k, cx| {
                    drop(me.update(cx, |this, cx| {
                        this.category = k;
                        cx.notify();
                    }));
                })
            }
        }
    }

    /// A Shortcuts row: alias input, hotkey, on/off switch.
    fn command_control(&self, i: usize, r: &Row, on: bool, t: &design::Tokens, me: gpui::WeakEntity<Self>) -> AnyElement {
        let hotkey = self.launcher.hotkeys.get(&key_of(&self.items[i])).cloned().unwrap_or_default();
        let keys = design::hotkey_control(&hotkey, self.recording && on, t).into_any_element();
        let (me2, me3) = (me.clone(), me);
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.))
            .child(self.text_box(r, on, t))
            .child(
                div()
                    .id(("hotkey", i))
                    .flex_none()
                    .flex()
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        drop(me2.update(cx, |this, cx| {
                            if let Some(row) = this.rows().iter().position(|r| r.kind == Kind::Command(i)) {
                                this.select(row, window, cx);
                                this.activate(window, cx);
                            }
                        }))
                    })
                    .child(keys),
            )
            .child(
                div()
                    .id(("enabled", i))
                    .flex_none()
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        drop(me3.update(cx, |this, cx| this.toggle_enabled(i, cx)))
                    })
                    .child(design::toggle(!self.is_off(i), t)),
            )
            .into_any_element()
    }
}

impl Settings {
    /// Rows under their headings, each group in one rounded card.
    fn cards(&self, rows: &[Row], t: &design::Tokens, me: &gpui::WeakEntity<Self>) -> Vec<AnyElement> {
        let mut out = vec![];
        let mut i = 0;
        while i < rows.len() {
            let (group, start) = (rows[i].group.clone(), i);
            while i < rows.len() && rows[i].group == group {
                i += 1;
            }
            if !rows[start].icon.is_empty() {
                // `.pc-sett__group`: the label inside the surface group, a hairline above every row.
                let label = |d: gpui::Div| {
                    d.child(
                        div()
                            .pt(px(design::sp::S8))
                            .px(px(design::sp::S16))
                            .pb(px(design::sp::S4))
                            .font_family(design::FONT_SMALL)
                            .text_size(px(design::ts::SMALL))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text_faint)
                            .child(group.clone()),
                    )
                };
                let labelled = !group.is_empty();
                // flex_none: in the scrolling page a card keeps its height; shrunk, overflow_hidden
                // would clip its rows (a long page like Typing Practice showed one row a card).
                out.push(
                    div()
                        .flex_none()
                        .flex()
                        .flex_col()
                        .rounded(px(design::r::MD))
                        .bg(t.surface)
                        .overflow_hidden()
                        .when(labelled, label)
                        .children((start..i).map(|j| self.row_view(j, &rows[j], labelled || j > start, t, me)))
                        .into_any_element(),
                );
                continue;
            }
            out.push(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .when(!group.is_empty(), |d| d.child(div().px(px(4.)).font_family(design::FONT_SMALL).text_size(px(design::ts::SMALL)).font_weight(FontWeight::SEMIBOLD).text_color(t.text_faint).child(group.clone())))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .rounded(px(design::r::LG))
                            .border_1()
                            .border_color(t.hairline)
                            .bg(t.surface)
                            .overflow_hidden()
                            .children((start..i).map(|j| self.row_view(j, &rows[j], j > start, t, me))),
                    )
                    .into_any_element(),
            );
        }
        out
    }

    fn row_view(&self, i: usize, r: &Row, divider: bool, t: &design::Tokens, me: &gpui::WeakEntity<Self>) -> AnyElement {
        let on = i == self.selected;
        let click = me.clone();
        let stack = stacked(&r.kind);
        let recipe = !r.icon.is_empty();
        let base = div()
            .id(("row", i))
            .relative()
            .when(divider, |d| d.border_t_1().border_color(t.hairline))
            .when(on, |d| design::lozenge(d.rounded(px(if recipe { design::r::MD } else { design::r::LG })), t).child(design::pill(t)))
            .on_click(move |_, window, cx| {
                drop(click.update(cx, |this, cx| {
                    let again = this.selected == i;
                    this.select(i, window, cx);
                    let typed = matches!(this.rows()[i].kind, Kind::Text | Kind::Number | Kind::List | Kind::Csv | Kind::Feed(Some(_)) | Kind::Keys | Kind::Filter | Kind::Command(_) | Kind::Choice(_) | Kind::Columns | Kind::Category);
                    if again && matches!(this.rows()[i].kind, Kind::Command(_)) || !typed {
                        this.activate(window, cx);
                    }
                }))
            });
        if let Kind::Feed(feed) = r.kind {
            let Some(i) = feed else { return base.child(design::feed_add(t)).into_any_element() };
            let field = |f: &str| config::shown_value(&self.text, &["calendar_feed".into(), i.to_string(), f.into()]);
            let url = field("url");
            let ago = self.feeds.read().unwrap().get(&url).map(|at| at.elapsed());
            let sub = [crate::calendar::provider(&url), crate::calendar::updated_text(ago)].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
            let me = me.clone();
            let delete = div().id(("feed-delete", i)).flex().child(design::icon(g::DELETE, design::ic::MD, t.text_faint)).on_click(move |_, window, cx| {
                cx.stop_propagation();
                drop(me.update(cx, |this, cx| this.delete_feed(i, window, cx)));
            });
            return base.child(design::feed_row(crate::calendar::tint(&field("colour")).hue(t), &r.label, &sub, on, delete, t)).into_any_element();
        }
        if recipe {
            // A control too wide for the right edge (lists, long segments) wraps under the title.
            let wide = stack || matches!(r.kind, Kind::List | Kind::Keys);
            return base
                .child(design::set_row(r.icon, &r.label, &r.help, t).when(wide, |d| d.flex_wrap()).child(div().when(wide, |d| d.w_full()).flex().items_center().child(self.control(r, on, t, me))))
                .into_any_element();
        }
        base.flex()
            .map(|d| if stack { d.flex_col().gap(px(8.)) } else { d.items_center().gap(px(16.)) })
            .px(px(16.))
            .py(px(12.))
            .when(matches!(r.kind, Kind::Command(c) if self.is_off(c)), |d| d.text_color(t.text_muted))
            .children(match r.kind {
                Kind::Command(c) => Some(design::icon_view(&self.items[c].icon, t, on)),
                _ => None,
            })
            .child(
                div()
                    .map(|d| if stack { d.w_full() } else { d.w(px(if matches!(r.kind, Kind::Command(_)) { 240. } else { 280. })) })
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().child(r.label.clone()))
                    .children((!r.help.is_empty()).then(|| div().text_size(px(design::ts::SMALL)).line_height(px(16.)).text_color(t.text_muted).child(r.help.clone()))),
            )
            .child(div().map(|d| if stack { d.w_full() } else { d.flex_1() }).min_w_0().flex().items_center().child(match r.kind {
                Kind::Command(c) => self.command_control(c, r, on, t, me.clone()),
                _ => self.control(r, on, t, me),
            }))
            .into_any_element()
    }
}

impl Focusable for Settings {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = config::parse(&self.text).map(|c| c.theme).unwrap_or_default();
        let t = design::Tokens::from_theme(&theme, window);
        // Every mode change re-renders (a save, or the Windows theme through `_appearance`), so this covers them all.
        // Keyed on Windows' appearance too: gpui resets the caption to it when that changes.
        let colorref = |c: gpui::Hsla| {
            let c = gpui::hsla_to_rgba(c);
            let b = |v: f32| (v * 255.).round() as u32;
            b(c.red) | b(c.green) << 8 | b(c.blue) << 16
        };
        let caption = (colorref(t.bg_solid), colorref(t.text), window.appearance());
        if self.dark_caption != Some(caption) {
            crate::win::title_bar(crate::win::hwnd(window), t.dark, caption.0, caption.1);
            self.dark_caption = Some(caption);
        }
        design::scale_settings();
        window.set_rem_size(px(16.));
        let rows = self.rows();
        let me = cx.weak_entity();
        crate::dump_ui(
            "procast-settings.json",
            serde_json::json!({
                "section": SECTIONS[self.section],
                "query": self.query,
                "selected": self.selected,
                "rows": rows.iter().map(|r| &r.label).collect::<Vec<_>>(),
                "recording": self.recording,
                "status": self.status,
                "menu": self.menu.as_ref().map(|o| o.menu.visible().into_iter().map(|i| o.menu.entries[i].label.clone()).collect::<Vec<_>>()),
            }),
        );
        let maximized = window.is_maximized();
        let pop = self.menu.as_ref().map(|open| {
            let me = cx.weak_entity();
            let pick = move |i: usize, window: &mut Window, cx: &mut gpui::App| drop(me.update(cx, |this, cx| this.menu_pick(i, window, cx)));
            let me = cx.weak_entity();
            let outside = move |_: &gpui::MouseDownEvent, window: &mut Window, cx: &mut gpui::App| drop(me.update(cx, |this, cx| this.close_menu(window, cx)));
            let field = open.menu.search.as_ref().map(|placeholder| {
                text_input("settings-menu-search")
                    .state(self.menu_input.downgrade())
                    .placeholder(placeholder.clone())
                    .placeholder_color(t.text_faint)
                    .caret_color(t.accent)
                    .flex_1()
                    .whitespace_nowrap()
                    .into_any_element()
            });
            design::pop_menu(&open.menu, field, &open.scroll, pick, outside, |_, _| None, &t)
        });
        let searching = self.searching();
        let heading = match head(SECTIONS[self.section]).filter(|_| !searching) {
            // `.pc-sett__head`: the sticker tile, the name, the line on what it does.
            Some(line) => div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(design::sp::S12))
                .child(design::icon_tile(&Icon::Vector(SECTION_ICONS[self.section]), &t, false, Some(design::Tint::Accent)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(div().text_size(px(design::ts::HEADING)).font_weight(FontWeight::SEMIBOLD).child(SECTIONS[self.section]))
                        .when(!line.is_empty(), |d| d.child(div().text_size(px(design::ts::BODY_SM)).text_color(t.text_muted).child(line))),
                ),
            None => div().h(px(design::ROW)).flex().flex_none().items_center().font_family(design::FONT_DISPLAY).text_size(px(design::ts::DISPLAY)).font_weight(FontWeight::SEMIBOLD).child(if searching { "Search results" } else { SECTIONS[self.section] }),
        };
        // `.pc-field` at the top of the sidebar.
        let search_field = design::field(self.search.focus_handle(cx).is_focused(window), &t)
            .flex_none()
            .mb(px(4.))
            .gap(px(design::sp::S8))
            .child(design::icon(design::g::SEARCH, design::ic::MD, t.text_muted))
            .child(text_input("settings-search").state(self.search.downgrade()).placeholder("Search settings…").placeholder_color(t.text_faint).caret_color(t.accent).flex_1().min_w_0().whitespace_nowrap());
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .font_family(design::FONT_UI)
            .text_size(px(design::ts::BODY))
            .bg(t.bg_solid)
            .text_color(t.text)
            .key_context("Settings")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| this.on_key(ev, window, cx)))
            .on_action(cx.listener(|this, _: &SelectNext, window, cx| {
                if !this.menu_key(menu::Key::Down, window, cx) {
                    this.select(this.selected + 1, window, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &SelectPrev, window, cx| {
                if !this.menu_key(menu::Key::Up, window, cx) {
                    this.select(this.selected.saturating_sub(1), window, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &NextSection, window, cx| this.set_section(this.section + 1, window, cx)))
            .on_action(cx.listener(|this, _: &PrevSection, window, cx| this.set_section(this.section + SECTIONS.len() - 1, window, cx)))
            .on_action(cx.listener(|this, _: &Launch, window, cx| {
                if !this.menu_key(menu::Key::Enter, window, cx) {
                    this.activate(window, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| {
                if this.menu_key(menu::Key::Esc, window, cx) {
                    return;
                }
                if this.recording {
                    this.recording = false;
                    this.status = Some((false, "Cancelled".into()));
                    cx.notify();
                } else if !this.query.is_empty() {
                    this.set_section(this.section, window, cx);
                } else {
                    this.commit(cx);
                    window.remove_window();
                }
            }))
            .child(title_bar(&t, maximized))
            .child(div().flex_1().min_h_0().flex().child(
                // The name and the search stay put; the sections scroll under them.
                div()
                    .w(px(design::SIDEBAR))
                    .flex_none()
                    .p(px(12.))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .bg(t.surface)
                    .border_r_1()
                    .border_color(t.hairline)
                    .child(div().h(px(design::ROW)).flex_none().px(px(8.)).mb(px(4.)).flex().items_center().gap(px(8.)).child(design::icon(design::g::SETTING, design::ic::LG, t.accent)).child(div().font_weight(FontWeight::SEMIBOLD).child("procast")))
                    .child(search_field)
                    .child(div().id("sections").flex_1().min_h_0().overflow_y_scroll().flex().flex_col().gap(px(4.)).children(SECTIONS.iter().enumerate().map(|(i, name)| {
                        let me = me.clone();
                        // While searching, the results are no one section.
                        let on = i == self.section && !searching;
                        design::selectable(design::CONTROL, on, &t)
                            .id(("section", i))
                            .flex_none()
                            .gap(px(8.))
                            .text_color(if on { t.text } else { t.text_muted })
                            .on_click(move |_, window, cx| drop(me.update(cx, |this, cx| this.set_section(i, window, cx))))
                            .child(design::icon(SECTION_ICONS[i], design::ic::MD, if on { t.text } else { t.text_muted }))
                            .child(*name)
                    }))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("rows")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .p(px(16.))
                            .flex()
                            .flex_col()
                            .gap(px(24.))
                            .child(heading)
                            .children((SECTIONS[self.section] == "Theme" && !searching).then(|| preview(&t)))
                            .children(self.cards(&rows, &t, &me))
                            .children(rows.is_empty().then(|| {
                                if searching { design::empty_state(design::g::SEARCH, "No settings match", "Try another word, e.g. hotkey or theme", &t) } else { div().text_color(t.text_muted).child("Nothing to configure here yet.") }
                            })),
                    )
                    .child(
                        // Key hints, or the last save's outcome.
                        div()
                            .h(px(design::FOOTER))
                            .flex_none()
                            .px(px(16.))
                            .flex()
                            .items_center()
                            .gap(px(16.))
                            .border_t_1()
                            .border_color(t.hairline)
                            .text_size(px(design::ts::BODY_SM))
                            .text_color(t.text_muted)
                            .map(|d| match &self.status {
                                Some((error, m)) => d.gap(px(8.)).child(design::status_dot(if *error { t.danger } else { t.success })).child(div().min_w_0().truncate().text_color(t.text).child(m.clone())),
                                None if SECTIONS[self.section] == "Shortcuts" && !searching => d.child(design::shortcut("Record hotkey", &["↵"], &t)).child(design::vdivider(&t)).child(design::shortcut("Turn on or off", &["Ctrl", "D"], &t)),
                                None => d
                                    .child(design::shortcut("Rows", &["↑", "↓"], &t))
                                    .child(design::vdivider(&t))
                                    .child(design::shortcut("Pages", &["Ctrl", "↑", "↓"], &t))
                                    .child(design::vdivider(&t))
                                    .child(design::shortcut("Change", &["↵"], &t))
                                    .child(div().flex_1())
                                    .child(design::shortcut(if searching { "Clear search" } else { "Close" }, &["Esc"], &t)),
                            }),
                    ),
            ))
            .children(pop)
    }
}

/// The window's caption bar, drawn in the theme. gpui hides the system one
/// (`appears_transparent`); Windows still drags, snaps, minimises, maximises and closes the
/// window through these control areas.
fn title_bar(t: &design::Tokens, maximized: bool) -> impl IntoElement {
    use gpui::WindowControlArea::{Close, Drag, Max, Min};
    let (hover, ink, muted, danger) = (t.hover, t.text, t.text_muted, t.danger);
    let button = move |id: &'static str, area, glyph: &'static str| {
        // Close turns red under the mouse, as on every Windows caption.
        let (bg, on) = if id == "close" { (danger, gpui::white()) } else { (hover, ink) };
        div()
            .id(id)
            .group(id)
            .w(px(46.))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .window_control_area(area)
            .hover(move |s| s.bg(bg))
            .child(design::icon(glyph, design::ic::MD, muted).group_hover(id, move |s| s.text_color(on)))
    };
    // Drag goes on the title only: gpui takes the first control area under the mouse, so a
    // Drag on the whole bar would swallow the buttons.
    div()
        .h(px(design::CONTROL))
        .flex_none()
        .flex()
        .items_center()
        .border_b_1()
        .border_color(t.hairline)
        .child(div().id("drag").window_control_area(Drag).flex_1().min_w_0().h_full().flex().items_center().px(px(12.)).child(div().truncate().text_size(px(design::ts::SMALL)).text_color(muted).child("procast Settings")))
        .child(button("minimise", Min, design::g::MINUS))
        // Two overlapping squares: the restore glyph.
        .child(button("maximise", Max, if maximized { design::g::COPY } else { design::g::SQUARE }))
        .child(button("close", Close, design::g::CANCEL))
}

/// A segmented row (`Choice`, or the Shortcuts `Category`) whose options outrun the control
/// column (more than the spec's five, or long labels) stacks: label and help on top, the track
/// the full row width underneath. Weight is label characters plus 4 per option (its padding);
/// 44 is about the column at the default interface size.
/// ponytail: an estimate, not a measurement; at the large size a row weighing near 44 can still
/// wrap. Measure the column from the viewport if that matters.
fn stacked(kind: &Kind) -> bool {
    let labels: Vec<&str> = match kind {
        Kind::Choice(o) => o.iter().map(|o| o.0).collect(),
        Kind::Category => CATEGORIES.to_vec(),
        _ => return false,
    };
    labels.len() > 5 || labels.iter().map(|l| l.chars().count() + 4).sum::<usize>() > 44
}

/// A segmented control over `labels`, segment `on` lit; clicking one gives `pick` its index.
/// `stretch` spreads the segments over the full width (a stacked row).
fn choices<'a>(labels: impl Iterator<Item = &'a str>, on: Option<usize>, stretch: bool, t: &design::Tokens, id: &str, pick: impl Fn(usize, &mut gpui::App) + Clone + 'static) -> AnyElement {
    design::segment_track(
        labels.enumerate().map(|(k, label)| {
            let pick = pick.clone();
            design::segment(label, on == Some(k), t).when(stretch, |d| d.flex_1().justify_center()).id(SharedString::from(format!("{id}={k}"))).on_click(move |_, _, cx| {
                cx.stop_propagation();
                pick(k, cx)
            })
        }),
        t,
    )
    .when(stretch, |d| d.w_full())
    .into_any_element()
}

/// Theme rows show the colour in use: the override, or the palette's own.
fn swatch(r: &Row, t: &design::Tokens) -> Option<gpui::Hsla> {
    let [section, key] = r.path.as_slice() else { return None };
    if section != "theme" {
        return None;
    }
    Some(match key.as_str() {
        "background" => t.bg,
        "text" => t.text,
        "muted" => t.text_muted,
        "selected" => t.accent,
        _ => return None,
    })
}

/// Theme studio: a small launcher drawn with the current theme, updated as you edit. Built
/// from the launcher's own components, so what you see here is what you get.
fn preview(t: &design::Tokens) -> impl IntoElement {
    use design::{Tint, g, ic, icon, list_row, section_header};
    // Settings is opaque, so the preview shows the launcher's solid body.
    let t = &design::Tokens { glass: false, ..*t };
    let row = |glyph: &'static str, title: &str, sub: &str, tint: Tint, on: bool| list_row(design::icon_tile(&Icon::Vector(glyph), t, on, Some(tint)), title, sub, None, design::ACCESSORY_MAX, on, t);
    let query = div().flex_1().font_family(design::FONT_DISPLAY).text_size(px(design::ts::QUERY)).text_color(t.text_faint).child("Search apps and commands…");
    let keys = |label: &str, keys: &[&str]| design::shortcut(label, keys, t).into_any_element();
    design::glass_window(t)
        .flex_none()
        .child(design::search_bar(design::search_mark(t), query, [], t))
        .child(div().py(px(design::LIST_PAD)).child(row(g::FOLDER, "Search Files", "Files", Tint::File, false)).child(row(g::PASTE, "Clipboard History", "Clipboard", Tint::Paste, true)).child(row(g::WIN_LEFT_HALF, "Left Half", "Window", Tint::Window, false)).child(section_header("Use \"42\" with", None, t)).child(row(g::GLOBE, "Search the web", "", Tint::Web, false)))
        .child(design::action_bar(icon(g::PASTE, ic::MD, Tint::Paste.hue(t)).into_any_element(), "Command", false, vec![keys("Open", &["↵"]), design::vdivider(t).into_any_element(), keys("Actions", &["Ctrl", "K"])], t))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_choice_rows_stack() {
        let labels: Vec<String> = (0..SECTIONS.len()).flat_map(|s| rows(s, &[], "")).filter(|r| stacked(&r.kind)).map(|r| r.label).collect();
        assert_eq!(labels, ["Hyper key", "Keep the last search", "An app's hotkey", "Keep entries for", "Speed", "Sound", "Skin tone", "Keep screenshots for", "Remind me before", "Lesson", "Unlock letters by hand", "Capital letters", "Punctuation", "Font", "Speed unit", "Daily goal"]);
        assert!(stacked(&Kind::Category));
    }

    const FEATURES: [&str; 8] = ["Translator", "Screenshots", "Focus", "Screen Time", "Calendar", "Notes", "Games", "Typing Practice"];

    #[test]
    fn feature_sections_follow_extensions_in_order() {
        let at = SECTIONS.iter().position(|s| *s == "Extensions").unwrap();
        assert_eq!(SECTIONS[at + 1..at + 9], FEATURES);
        assert_eq!(SECTIONS.last(), Some(&"Advanced"));
        assert_eq!(SECTION_ICONS[at + 4], g::MONITOR, "Screen Time takes its command's icon");
    }

    #[test]
    fn every_feature_row_has_an_icon() {
        for name in FEATURES {
            let s = SECTIONS.iter().position(|x| *x == name).unwrap();
            for r in rows(s, &[], "") {
                assert!(!r.icon.is_empty(), "{name} › {}", r.label);
            }
        }
        // Not vacuous: the moved groups landed in their sections.
        for (name, label) in [("Games", "Auto HDR for games"), ("Focus", "Reopen closed apps"), ("Calendar", "Confirm before joining"), ("Translator", "Primary language")] {
            let s = SECTIONS.iter().position(|x| *x == name).unwrap();
            assert!(rows(s, &[], "").iter().any(|r| r.label == label), "{label} in {name}");
        }
        let launcher = rows(SECTIONS.iter().position(|x| *x == "Launcher").unwrap(), &[], "");
        assert!(!launcher.iter().any(|r| ["Games", "Focus", "Calendar"].contains(&r.group.as_str())));
    }

    #[test]
    fn the_screenshots_page_lists_its_six_settings() {
        let s = SECTIONS.iter().position(|x| *x == "Screenshots").unwrap();
        let page = rows(s, &[], "");
        let shown: Vec<(&str, &str)> = page.iter().map(|r| (r.label.as_str(), r.icon)).collect();
        assert_eq!(
            shown,
            [("Column count", g::TILES), ("Folders to search", g::FOLDER), ("Include all media", g::PICTURE), ("Text recognition", g::SCAN_TEXT), ("Read cloud-only files", g::CLOUD), ("Keep screenshots for", g::CLOCK)]
        );
        assert_eq!(head("Screenshots"), Some("Find screenshots by the words in them."));
        assert_eq!((&page[0].kind, &page[1].kind), (&Kind::Columns, &Kind::List));
        let at = |i: usize| config::shown_value("", &page[i].path);
        assert_eq!((at(0), at(2), at(3), at(4)), ("3".into(), "false".into(), "true".into(), "false".into()), "the defaults: 3 across, text on, cloud off");
        assert_eq!(page[5].help, "Pinned screenshots are kept");
        let Kind::Choice(keep) = page[5].kind else { panic!("Keep is a Choice") };
        assert_eq!((keep[0], keep.last().unwrap().1.text()), (("1 hour", S("1h")), "unlimited".into()), "every value the config template documents");
        assert_eq!(choice_at(keep, &at(5), &page[5].path), Some(keep.len() - 1), "unlimited by default");
    }

    #[test]
    fn the_translator_page_lists_its_seven_settings_then_the_dictionary() {
        let s = SECTIONS.iter().position(|x| *x == "Translator").unwrap();
        let shown: Vec<(String, &str)> = rows(s, &[], "").into_iter().map(|r| (r.label, r.icon)).collect();
        let want = [
            ("Translate from", g::LANGUAGES),
            ("Primary language", g::LANGUAGES),
            ("Secondary language", g::LANGUAGES),
            ("Fill with selected text", g::TEXT_CURSOR_INPUT),
            ("Default action", g::CLIPBOARD_PASTE),
            ("Cross-language results first", g::ARROW_UP_DOWN),
            ("HTTP proxy", g::NETWORK),
            ("Define words", g::BOOK_OPEN),
        ];
        assert_eq!(shown, want.map(|(l, i)| (l.to_string(), i)));
        let action = rows(s, &[], "").into_iter().find(|r| r.label == "Default action").unwrap();
        assert!(matches!(action.kind, Kind::Choice(o) if o.iter().map(|o| (o.0, o.1.text())).eq([("Copy", "copy".to_string()), ("Paste", "paste".to_string())])));
        assert_eq!(head("Translator"), Some("Translate text with Google Translate, from the launcher or the selection."));
        assert_eq!(head("General"), None);
    }

    #[test]
    fn the_focus_page_lists_its_four_settings_then_the_categories() {
        let s = SECTIONS.iter().position(|x| *x == "Focus").unwrap();
        let shown: Vec<(String, String, &str)> = rows(s, &[], "").into_iter().map(|r| (r.label, r.help, r.icon)).collect();
        let want = [
            ("Snooze duration", "", g::COFFEE),
            ("Allow all websites", "When a browser is allowed but no sites are listed", g::GLOBE),
            ("Reopen closed apps", "When the session ends", g::ROTATE_CCW),
            ("Play sound", "", g::VOLUME_2),
        ];
        assert_eq!(shown, want.map(|(l, h, i)| (l.to_string(), h.to_string(), i)), "default_minutes stays a config key without a row");
        assert_eq!(head("Focus"), Some("Block distracting apps and websites while you work."));
        let cats = focus_categories("[[focus_category]]\nname = \"Work\"\napps = []\nsites = [\"jira.com\"]\n");
        let shown: Vec<(&str, &str, &str)> = cats.iter().map(|r| (r.group.as_str(), r.label.as_str(), r.icon)).collect();
        assert_eq!(
            shown,
            [
                ("Focus categories", "Messaging", g::MESSAGE_CIRCLE),
                ("Focus categories", "Social", g::USERS),
                ("Focus categories", "Streaming", g::CIRCLE_PLAY),
                ("Focus categories", "Travel", g::PLANE),
                ("Focus categories", "News", g::NEWSPAPER),
                ("Focus categories", "Shopping", g::SHOPPING_CART),
                ("Focus categories", "Gaming", g::GAMEPAD_2),
                ("Focus categories", "Development", g::CODE),
                ("Focus categories", "Productivity", g::NOTEBOOK_PEN),
                ("Focus categories", "Browsing", g::GLOBE),
                ("Focus categories", "Other", g::CIRCLE_HELP),
                ("Your categories", "Work", g::LIST_CHECKS),
            ]
        );
        assert_eq!(cats[11].help, "0 apps · 1 websites");
        assert!(cats.iter().all(|r| r.kind == Kind::Status(Live::Nothing) && r.path.is_empty()), "names to read, nothing to edit");
    }

    #[test]
    fn the_calendar_page_lists_the_calendars_then_its_five_settings() {
        let s = SECTIONS.iter().position(|x| *x == "Calendar").unwrap();
        let text = "[[calendar_feed]]\nurl = \"https://calendar.google.com/a/basic.ics\"\nname = \"Work\"\ncolour = \"paste\"\n";
        let page = rows(s, &[], text);
        let shown: Vec<(&str, &str, &str, &str)> = page.iter().map(|r| (r.group.as_str(), r.label.as_str(), r.help.as_str(), r.icon)).collect();
        let want = [
            ("Calendars", "Work", "", g::CALENDAR_CLOCK),
            ("Calendars", "Add Calendar…", "", g::CALENDAR_CLOCK),
            ("", "Refresh every", "How often the ICS feeds are fetched", g::REFRESH),
            ("", "Remind me before", "A notice with Join, before each meeting with a link", g::BELL),
            ("", "Confirm before joining", "Ask before opening the meeting link", g::VIDEO),
            ("", "Next meeting in search", "Show the next meeting within 15 minutes at the top of search", g::CALENDAR_CLOCK),
            ("", "Ignore events with", "Comma-separated words; matching events are hidden", g::BAN),
        ];
        assert_eq!(shown, want);
        assert_eq!((&page[0].kind, &page[0].path[..]), (&Kind::Feed(Some(0)), &["calendar_feed".to_string(), "0".into(), "name".into()][..]));
        assert_eq!(page[1].kind, Kind::Feed(None));
        let opts = |k: &Kind| if let Kind::Choice(o) = k { o.iter().map(|o| (o.0, o.1.text())).collect::<Vec<_>>() } else { vec![] };
        assert_eq!(opts(&page[2].kind), [("5 min", "5"), ("15 min", "15"), ("30 min", "30"), ("60 min", "60")].map(|(l, v)| (l, v.to_string())));
        assert_eq!(opts(&page[3].kind), [("Off", "0"), ("2 min", "2"), ("5 min", "5"), ("10 min", "10"), ("15 min", "15"), ("30 min", "30")].map(|(l, v)| (l, v.to_string())));
        assert_eq!((&page[4].kind, &page[5].kind, &page[6].kind), (&Kind::Bool, &Kind::Bool, &Kind::Csv));
        assert_eq!(rows(s, &[], "").iter().filter(|r| matches!(r.kind, Kind::Feed(_))).count(), 1, "no calendars: only Add Calendar…");
    }

    #[test]
    fn the_notes_page_lists_its_two_settings() {
        let s = SECTIONS.iter().position(|x| *x == "Notes").unwrap();
        let page = rows(s, &[], "");
        let shown: Vec<(&str, &[String], &str)> = page.iter().map(|r| (r.label.as_str(), r.path.as_slice(), r.icon)).collect();
        let path = |p: &str| p.split('.').map(String::from).collect::<Vec<_>>();
        assert_eq!(shown, [("Notes folder", path("notes.folder").as_slice(), g::FOLDER), ("Keep deleted notes for", path("notes.keep_deleted_days").as_slice(), g::ARCHIVE_RESTORE)]);
        assert_eq!(head("Notes"), Some("Quick notes in a floating window."));
        assert_eq!(page[0].kind, Kind::Text);
        let Kind::Choice(keep) = page[1].kind else { panic!("Keep is a Choice") };
        assert_eq!(keep.iter().map(|o| (o.0, o.1.text())).collect::<Vec<_>>(), [("7 days", "7"), ("30 days", "30"), ("90 days", "90")].map(|(l, v)| (l, v.to_string())));
        assert_eq!(choice_at(keep, &config::shown_value("", &page[1].path), &page[1].path), Some(1), "30 days by default");
        // both keys save and read back
        let text = config::write_value("", &page[1].path, keep[0].1.value()).unwrap();
        let text = config::write_value(&text, &page[0].path, "D:\\Notes".into()).unwrap();
        let cfg = config::parse(&text).unwrap();
        assert_eq!((cfg.notes.keep_deleted_days, cfg.notes.folder.as_str()), (7, "D:\\Notes"));
    }

    #[test]
    fn a_comma_separated_row_saves_a_list() {
        assert_eq!(csv_list("lunch, focus time"), ["lunch", "focus time"]);
        assert_eq!(csv_list(" , lunch,, "), ["lunch"]);
        let path = ["calendar".to_string(), "ignore".into()];
        let text = config::write_value("", &path, csv_list("lunch, focus time").iter().map(String::as_str).collect::<toml_edit::Array>().into()).unwrap();
        assert_eq!(config::parse(&text).unwrap().calendar.ignore, ["lunch", "focus time"]);
        assert_eq!(csv_text(&config::shown_value(&text, &path)), "lunch, focus time");
    }

    #[test]
    fn a_choice_the_options_do_not_offer_shows_the_default() {
        let path = ["focus".to_string(), "snooze_minutes".into()];
        let Kind::Choice(opts) = rows(SECTIONS.iter().position(|x| *x == "Focus").unwrap(), &[], "")[0].kind else { panic!("Snooze is a Choice") };
        assert_eq!(choice_at(opts, "5", &path), Some(2));
        assert_eq!(choice_at(opts, "0", &path), Some(1), "the old \"no snooze\" 0 reads as 3, as Focus uses it");
        assert_eq!(choice_at(opts, "7", &path), Some(1));
    }

    #[test]
    fn a_minutes_choice_writes_an_integer() {
        let focus = rows(SECTIONS.iter().position(|x| *x == "Focus").unwrap(), &[], "");
        let snooze = focus.iter().find(|r| r.path == ["focus", "snooze_minutes"]).unwrap();
        let Kind::Choice(opts) = snooze.kind else { panic!("Snooze is a Choice") };
        assert_eq!(opts.iter().map(|o| o.0).collect::<Vec<_>>(), ["1 min", "3 min", "5 min", "10 min"]);
        let text = config::write_value("[focus]\n", &snooze.path, opts[1].1.value()).unwrap();
        assert!(text.contains("snooze_minutes = 3\n"), "{text}");
        assert_eq!(config::shown_value(&text, &snooze.path), opts[1].1.text(), "the segment reads back as selected");
        // A string choice stays a string.
        let text = config::write_value("", &["emoji".into(), "action".into()], Val::S("copy").value()).unwrap();
        assert!(text.contains("action = \"copy\""), "{text}");
    }

    #[test]
    fn language_menu_leads_with_its_options_and_selects_the_current_one() {
        let m = language_menu(&[("Auto-Detect", Val::S("auto"))], "de");
        assert_eq!((m.entries[0].label.as_str(), m.entries[0].id.as_str()), ("Auto-Detect", "auto"));
        assert!(m.entries[0].rule_after);
        assert_eq!(m.entries.len(), 1 + crate::translate::LANGUAGES.len());
        assert_eq!(m.picked().map(|e| e.id.as_str()), Some("de"));
        assert!(m.search.is_some());
        assert_eq!(language_label(&[("None", Val::S(""))], ""), "None");
        assert_eq!(language_label(&[], "de"), "German");
    }

    #[test]
    fn foreground_row_reads_the_watcher_state() {
        let advanced = SECTIONS.iter().position(|x| *x == "Advanced").unwrap();
        let label = |on| {
            crate::foreground::RUNNING.store(on, std::sync::atomic::Ordering::Relaxed);
            rows(advanced, &[], "").into_iter().find(|r| r.kind == Kind::Status(Live::Foreground)).map(|r| (r.label, r.icon)).unwrap()
        };
        assert_eq!(label(false), ("Foreground watcher: stopped".into(), design::g::EYE));
        assert_eq!(label(true).0, "Foreground watcher: running");
    }

    /// The `Typing Practice` rows.
    fn typing_rows() -> Vec<Row> {
        rows(SECTIONS.iter().position(|x| *x == "Typing Practice").unwrap(), &[], "")
    }

    #[test]
    fn typing_options_write_values_the_config_reads_back() {
        let cfg = config::parse("[typing]\ntarget_wpm = 40").unwrap();
        assert_eq!(cfg.typing.target_wpm, 40.0, "an integer reads into the f64 field");
        let cfg = config::parse("[typing]\ntarget_wpm = 60.4").unwrap();
        assert_eq!(cfg.typing.target_wpm, 60.4);
        let page = typing_rows();
        assert_eq!(page.len(), 19);
        for r in &page {
            if let Kind::Choice(opts) = r.kind {
                for o in opts {
                    let text = config::write_value("", &r.path, o.1.value()).unwrap();
                    let t = config::parse(&text).unwrap().typing;
                    assert_eq!(config::shown_value(&text, &r.path), o.1.text(), "{} › {}", r.label, o.0);
                    // the field holds what the option wrote
                    let held = match r.path[1].as_str() {
                        "mode" => t.mode,
                        "font" => t.font,
                        "whitespace" => t.whitespace,
                        "cursor" => t.cursor,
                        "speed_unit" => t.speed_unit,
                        "repeat_words" => t.repeat_words.to_string(),
                        "unlock_more" => t.unlock_more.to_string(),
                        "capitals" => t.capitals.to_string(),
                        "punctuation" => t.punctuation.to_string(),
                        "lesson_letters" => t.lesson_letters.to_string(),
                        "daily_goal" => t.daily_goal.to_string(),
                        k => panic!("typing.{k} is a Choice the test does not know"),
                    };
                    assert_eq!(held, o.1.text(), "{} › {}", r.label, o.0);
                }
            }
        }
        // Every key of the section is a real `[typing]` key: the template's own value reads back.
        for r in &page {
            assert!(!config::shown_value("", &r.path).is_empty(), "{} has a default in the template", r.label);
        }
    }

    #[test]
    fn a_typing_choice_with_a_value_it_does_not_offer_shows_the_default() {
        let page = typing_rows();
        let row = |key: &str| page.iter().find(|r| r.path[1] == key).unwrap();
        let Kind::Choice(opts) = row("lesson_letters").kind else { panic!("Letters per lesson is a Choice") };
        let path = &row("lesson_letters").path;
        assert_eq!(choice_at(opts, "120", path), Some(1), "an unlisted 120 shows the default 100");
        assert_eq!(choice_at(opts, "200", path), Some(3));
        assert_eq!(row("target_wpm").kind, Kind::Number, "a keybr 60.4 stays as typed");
        assert_eq!(config::shown_value("[typing]\ntarget_wpm = 60.4\n", &row("target_wpm").path), "60.4");
    }

    #[test]
    fn search_finds_rows_across_sections() {
        let win = search("windows key", &[], "", &[]);
        assert_eq!((win[0].path.join("."), win[0].group.as_str()), ("keyboard.win_key".into(), "General › Hotkeys"));
        assert!(search("KEY Windows", &[], "", &[]).iter().any(|r| r.path == ["keyboard", "win_key"]), "any case, any order");
        let hotkeys = search("hotkey", &[], "", &[]);
        let sections: Vec<&str> = hotkeys.iter().filter(|r| r.kind == Kind::Hotkey).map(|r| r.group.split(" › ").next().unwrap()).collect();
        assert_eq!(sections, ["General", "Clipboard", "Emoji", "Files"]);
        assert!(search("zzzz", &[], "", &[]).is_empty());
        assert_eq!(search("weekly summary", &[], "", &[])[0].group, "Screen Time", "a group named like its section is not repeated");
        // Shortcuts commands come last, by name or alias.
        let mut it = Item::new("Clipboard History", "Clipboard", Icon::Vector(g::PASTE), crate::search::Act::App(String::new()));
        (it.key, it.alias) = (Some("cmd:ClipboardHistory".into()), "cbh".into());
        let items = [it];
        let by_alias = search("cbh", &[], "", &items);
        assert_eq!(by_alias.iter().map(|r| (&r.kind, r.group.as_str())).collect::<Vec<_>>(), [(&Kind::Command(0), "Shortcuts")]);
        assert_eq!(search("clipboard history", &[], "", &items).last().map(|r| &r.kind), Some(&Kind::Command(0)));
    }

    #[test]
    fn search_skips_filter_rows() {
        let filter = Row { label: "Find".into(), help: "Type part of a name or alias.".into(), path: vec!["shortcuts-filter".into()], kind: Kind::Filter, group: String::new(), icon: "" };
        assert!(!found("find", "Shortcuts", &filter));
        assert!(found("find", "Shortcuts", &Row { kind: Kind::Text, ..filter }), "the same words find any other row");
    }

    #[test]
    fn a_table_edited_from_search_goes_to_a_page_that_holds_it() {
        // `show_section` ignores a name it doesn't know, which would quietly skip the guard.
        let page = |name: &str| rows(SECTIONS.iter().position(|s| *s == name).expect(name), &[], "[[snippet]]\nname = \"a\"\ntext = \"b\"\n\n[[calendar_feed]]\nurl = \"https://x/a.ics\"\n");
        for list in ["snippet", "quicklink"] {
            assert!(page(table_page(list)).iter().any(|r| r.kind == Kind::TableAdd(list)), "{list}");
        }
        // `delete_feed` selects calendar i as row i.
        assert_eq!(page("Calendar")[0].kind, Kind::Feed(Some(0)));
    }

    #[test]
    fn screen_time_dictionary_and_script_folders_have_rows() {
        let kind = |section: &str, path: &str| rows(SECTIONS.iter().position(|s| *s == section).unwrap(), &[], "").into_iter().find(|r| r.path.join(".") == path).map(|r| r.kind);
        assert_eq!(kind("Screen Time", "screen_time.enabled"), Some(Kind::Bool));
        assert_eq!(kind("Screen Time", "screen_time.productive"), Some(Kind::List));
        assert_eq!(kind("Screen Time", "screen_time.distracting"), Some(Kind::List));
        assert_eq!(kind("Screen Time", "screen_time.weekly_summary"), Some(Kind::Bool));
        assert_eq!(kind("Translator", "dictionary.enabled"), Some(Kind::Bool));
        assert_eq!(kind("Extensions", "scripts.dirs"), Some(Kind::List));
    }

    #[test]
    fn every_row_path_is_a_config_field() {
        // serde ignores a key it doesn't know, so a mistyped path would leave the parsed config as it was.
        let base = config::parse("").unwrap();
        let mut checked = 0;
        for (s, name) in SECTIONS.iter().enumerate() {
            for r in rows(s, &[], "").into_iter().filter(|r| !r.path.is_empty()) {
                let values: Vec<toml_edit::Value> = match &r.kind {
                    Kind::Bool => vec![true.into(), false.into()],
                    Kind::Choice(opts) => opts.iter().map(|o| o.1.value()).collect(),
                    Kind::Number | Kind::Columns => vec![4i64.into(), 7i64.into()],
                    Kind::List | Kind::Csv | Kind::Keys => vec![["zz"].into_iter().collect::<toml_edit::Array>().into()],
                    _ => vec!["zz".into()],
                };
                let read = values.into_iter().any(|v| config::parse(&config::write_value("", &r.path, v).unwrap()).unwrap() != base);
                assert!(read, "{name} › {}: {} is not a config field", r.label, r.path.join("."));
                checked += 1;
            }
        }
        assert!(checked > 100, "only {checked} rows checked");
    }
}
