<p align="center">
  <h1 align="center">procast</h1>
  <p align="center"><b>A fast keyboard launcher for Windows that runs Raycast store extensions.</b><br>
  Native Rust + GPUI. No web view, no Electron.</p>
</p>

<p align="center">
  <img alt="Version 0.2.1" src="https://img.shields.io/badge/version-0.2.1-black.svg?style=for-the-badge">
  <img alt="Windows 11" src="https://img.shields.io/badge/Windows-11-black.svg?style=for-the-badge&logo=windows11&logoColor=fff">
  <img alt="Rust" src="https://img.shields.io/badge/Rust-2024-black.svg?style=for-the-badge&logo=rust&logoColor=fff">
  <a href="LICENSE"><img alt="MIT License" src="https://img.shields.io/badge/License-MIT-black.svg?style=for-the-badge"></a>
</p>

<!-- SCREENSHOT: hero image goes here once the new icon set lands, e.g.
<p align="center"><img src="docs/screenshots/hero.png" width="760"></p>
-->

Press <kbd>Alt</kbd>+<kbd>Space</kbd> (or, if you like, the Windows key alone), type, hit <kbd>Enter</kbd>. Apps, files, clipboard history,
snippets, calculator, window management, system commands, a dozen built-in tools and Raycast store extensions, all from one
search bar. <kbd>Ctrl</kbd>+<kbd>K</kbd> shows every action for the selected item.

- [Speed against Raycast](#speed-procast-vs-raycast-for-windows)
- [Features](#features)
- [Feature comparison with Raycast](#features-procast-vs-raycast-for-windows)
- [Getting started](#getting-started) · [Tests](#tests) · [Project layout](#project-layout)

## Speed: procast vs Raycast for Windows

Measured on 2026-12-14 on one laptop (Intel Core i7-10610U, 16 GB RAM, SSD, Windows 11 Pro):
Raycast for Windows **2.16.2** against a procast **0.2.1** release build of `main`, each with its usual extensions installed.

| | Raycast 2.16.2 | procast 0.2.1 | |
|---|--:|--:|:-:|
| **Cold start**: launch → launcher window ready | 5.35 s | **0.14 s** | 39× faster |
| **Hotkey → launcher in front**, a real key press¹ | 17.6 ms (max 24.5) | **12.5 ms** (max 19.7) | 1.4× faster |
| **Memory**, private bytes, all processes | 449 MB in 10 processes | **250 MB** in 4 processes² | 1.8× less |
| **Memory**, working set | 872 MB | **251 MB** | 3.5× less |
| **Install size** | 543 MB | **43 MB** exe³ | 13× smaller |
| **File search**: query typed → results on screen⁴ | list 69 ms, preview 298 ms | **54 ms**, list and preview | 1.3× to the list, 5.5× to the preview |
| **UI stack** | WPF + WebView2 (React) + Node | Rust + GPUI on DirectX, UI and search in one process | |

Since the last run (2026-11-15, Raycast 2.12.1 against procast 0.1.0), Raycast's cold start went from 9.95 s to 5.35 s
and procast's from 0.57 s to 0.14 s. Memory on both sides barely moved. The hotkey row is new: the old run could not time
Raycast's hotkey at all.

<details>
<summary>How these were measured</summary>

- **Cold start**: kill the app, wait 3 s, start it (Raycast through its Start menu entry), then poll every 2 ms until the
  launcher can paint: for procast its GPUI window exists, for Raycast its window holds the WebView2 render widget.
  Median of 6 runs (Raycast 5.17–5.74 s, procast 0.13–0.14 s). The first run of each came from a cold disk cache:
  Raycast 10.3 s, procast 0.70 s.
- **Hotkey → launcher in front**: a person presses <kbd>Alt</kbd>+<kbd>Space</kbd>; a script polls the key state every
  0.2 ms and times from the moment Space goes down with Alt held until the app's window is in front. 15 presses each,
  after a warm-up press. With injected key presses (procast only) the median is 9 ms over 30 runs.
- **Memory**: three minutes after a fresh start, summed over the app's process tree (private bytes and working set).
- **Install size**: Raycast's `WindowsApps` folder (which ships its own 109 MB `node.exe`) against `procast.exe`.
- **File search**: open the app's file search, clear it, send a whole query in one burst of Unicode key presses, then
  grab the results area every ~33 ms (so ±17 ms) until it stops changing; changes under a small threshold are ignored,
  since procast's glass shows what moves behind it. Median of the queries both apps find files for (`readme` and
  `license`, 3 rounds each after a warm-up). Raycast's index was built for this run with its **Index Files** action.
  procast's index on its own answers in 5–7 ms per query (`cargo test bench_real_index -- --ignored --nocapture`).

¹ Raycast's keyboard hook ignores injected key presses, so both apps were timed from physical presses.<br>
² Launcher 59 MB, whole-drive indexer 48 MB, extension host 142 MB (plus its 1 MB console host). The extension host only
runs while an extension does; without it procast uses 108 MB. Known issue: the extension host's memory grows while
interval background extensions run, so these figures are for a fresh start.<br>
³ Extensions and Quick AI also need Node.js and the `exthost` packages (367 MB, almost all of it the Claude Agent SDK).<br>
⁴ Not the same amount of searching: by default Raycast indexes your user folder (so it found nothing for `cargo toml`
in `D:\Pro`), while procast indexes every drive (308k files). Raycast draws the list first and the preview about
230 ms later; procast draws both in the same frame.

</details>

## Features

**Launcher**
- Fuzzy search over apps (Start Menu, Store apps, portable folders) with frecency ranking; new installs show up on their own
- Global hotkey, the Windows key alone, double-tap <kbd>Ctrl</kbd> / <kbd>Shift</kbd> / <kbd>Alt</kbd>, and a Hyper key (Caps Lock, Right Alt, Right Ctrl or Scroll Lock becomes Ctrl+Alt+Shift+Win)
- A hotkey and an alias for any command, app, quicklink, script or extension, with conflict warnings
- Favourites, hide or disable any item, several reorderable fallback commands (web search, GitHub, …)
- Compact mode (search bar only until you type), search history on <kbd>Up</kbd>, Vim / Emacs navigation keys, game mode
- Shows on the screen with the mouse, the active window, or the primary display

**Calculator**: math, units, dates and currencies (`10 eur to usd`), powered by `fend`, with daily ECB rates cached offline

**Clipboard history**
- Text, images and files, with thumbnails and a detail pane (source app, size, time)
- Text inside copied images is searchable (Windows built-in OCR, offline)
- Pin entries, keep history by count or for 1 hour … 1 year, skip password managers and other apps
- Encrypted at rest with Windows DPAPI

**Snippets and quicklinks**
- Snippets expand as you type anywhere (`;sig`), with `{date}`, `{time}`, `{clipboard}`, `{cursor}`, `{selection}` and `{argument}` placeholders
- Trigger, speed, completion sound, expand-within-words and per-app opt-out settings
- Quicklinks with `{query}`, `{selection}` or `{clipboard}` arguments and favicons

**Emoji**: grid picker (4–16 columns), skin tones, paste or copy; `:thumbsup:` typed anywhere turns into 👍

**File search**
- Whole-drive search over every NTFS drive from the MFT, kept live through the USN journal (optional admin helper)
- Or a live index of chosen folders, with `.gitignore` and glob ignore rules
- Detail pane with preview, size and modified date; index status and rebuild in Settings

**Window management**
- Halves, thirds, two-thirds, quarters, sixths, centre, almost maximise, reasonable size, next display
- Cycling (Left Half again goes ½ → ⅔ → ⅓), window and screen gaps
- Minimise others, close others, move a window to the next virtual desktop, layout presets that arrange several apps at once

**Apps and system**
- App hotkeys: launch, focus existing, or toggle; quit and force-quit; auto-quit idle apps
- Lock, sleep, restart, shut down, sign out, empty bin, dark mode, volume, Wi-Fi and Bluetooth toggles
- Restart Explorer, toggle hidden files, eject USB drives, empty temp, 55 Windows Settings pages
- Windows Run with your choice of cmd, PowerShell or pwsh

**Extensions**
- Runs unmodified Raycast store extensions on procast's own `@raycast/api` runtime: List (with paging), Grid, Detail (with pictures), Form, ActionPanel, navigation, toasts, storage, preferences
- Browse and install the ~1,090 Windows-capable store extensions from the launcher
- Menu-bar extensions become tray icons with live menus; interval background commands run on schedule
- Raycast-style script commands (`@raycast.*` headers, arguments, output modes) from any number of folders

**Browser companion**: search open tabs in Chrome, Edge or Brave and switch to an open tab instead of opening a new one

**Built-in tools**
- **Timers and stopwatch**: `timer 5m tea`; running ones head root search to pause, extend or stop
- **Translator**: Google Translate from the search bar or on the selection (Instant Translate Copy / Paste), with language sets
- **Dictionary**: `define dog`, offline (WordNet, downloaded once), with spelling suggestions and similar words
- **Focus sessions**: block (or allow only) apps and websites for a while, with categories, snooze and a Focus pill; Raycast Focus categories import
- **Calendar**: My Schedule and Join Meeting from ICS feeds (Google, Outlook), with a reminder before each meeting
- **Screenshots**: search your screenshot folders by the text in each picture (Windows OCR), Quick Look, pin, paste the latest
- **Notes**: a floating Markdown notes window with a live editor, search, and recently deleted notes
- **Screen Time**: which apps and websites were in front (idle time skipped), by category, app and site for a day, week or month, in a dashboard inside the launcher. Off by default (`[screen_time] enabled`); websites need the browser companion; **Import Screen Time from micro bot** brings that tracker's history in
- **Typing Practice**: keybr's adaptive lessons in the launcher (letters unlock as each reaches your target speed), plus common words, numbers and source code; **Typing Profile** has speed and accuracy charts, per-key speeds, a practice calendar, and imports keybr exports
- **YouTube Music**: search songs, albums, artists and playlists in-process; your library in a cover grid; Now Playing and quick actions (like, play/pause, next, volume, shuffle, …), each bindable to a hotkey; optional tray player. The YouTube Music Desktop App plays
- **Auto HDR for games**: turns HDR on while a full-screen game is in front

**AI**: Quick AI from the search bar with follow-ups, running the Claude Agent SDK on your own Claude Code login

**Settings and themes**
- Settings window for everything, with a search box (<kbd>Ctrl</kbd>+<kbd>F</kbd>) that finds any setting across every section
- It writes a plain `config.toml` (comments kept) that hot-reloads, so editing by hand works too
- Dark and Light glass themes (follow Windows, or pick one), three interface sizes

## Features: procast vs Raycast for Windows

procast 0.2.1 (`main`, 2026-12-14) against Raycast for Windows 2.16.2. The rows come from a feature-by-feature check of
Raycast 2.12's settings window (2026-11-18), updated from Raycast's changelogs for 2.13 to 2.16 and procast's code.
✅ has it · ◐ partly · ⬜ not yet.
Of the 67 rows below, procast has 39, has 10 in part and lacks 17, and leaves out Raycast's cloud account and sync on purpose;
Raycast lacks 6: YouTube Music on Windows, Screen Time, Typing Practice, open source, a plain-text settings file and a native UI.
The open items are tracked in [TODO.md](TODO.md) and [docs/roadmap.md](docs/roadmap.md).

| Feature | Raycast | procast |
|---|:-:|:-:|
| **Launcher** | | |
| Fuzzy app search with frecency | ✅ | ✅ |
| Global hotkey, double-tap modifier | ✅ | ✅ |
| Hyper key | ✅ | ◐ 4 keys to choose from, Raycast has more |
| Hotkey and alias for any command | ✅ | ✅ |
| Favourites, hide / disable items, fallback commands | ✅ | ✅ |
| Compact mode, search history, Vim / Emacs keys, game mode | ✅ | ✅ |
| Widgets above root search (next meeting, weather, now playing, …) | ✅ new in 2.16 | ⬜ |
| Calculator with units and currencies | ✅ | ✅ |
| Colours, stocks and crypto in the calculator | ✅ new in 2.13–2.16 | ⬜ |
| Light and dark themes | ✅ | ✅ |
| **Clipboard history** | | |
| Text, images and files | ✅ | ✅ |
| OCR search in copied images | ✅ | ✅ |
| Pins, detail pane, keep-for-duration, encrypted at rest | ✅ | ✅ |
| "Never record from" picker listing installed apps | ✅ | ◐ type exe names |
| **Snippets and quicklinks** | | |
| Auto-expand while typing anywhere | ✅ | ✅ |
| `{cursor}` `{selection}` `{argument}` placeholders | ✅ | ✅ |
| Manage in Settings | ✅ | ◐ no disable |
| Quicklinks with arguments, favicons, selected text | ✅ | ✅ |
| Quicklink library of presets | ✅ | ⬜ |
| **Emoji** | | |
| Grid picker, skin tones, paste or copy | ✅ | ✅ |
| Inline `:` picker in any text field | ✅ | ◐ `:name:` expands, no popup |
| **File search** | | |
| Whole-drive NTFS index, live | ✅ | ✅ |
| Detail pane, `.gitignore` rules, index status | ✅ | ✅ |
| Use Everything when installed | ✅ | ⬜ |
| File content search (Windows Search) | ✅ | ⬜ |
| **Window management** | | |
| Halves to sixths, gaps, cycling, next display | ✅ | ✅ |
| Virtual desktops | ✅ | ✅ |
| Layouts that arrange several apps | ✅ | ◐ config only |
| Custom size and position presets | ✅ | ⬜ |
| **Apps and system** | | |
| App hotkeys (launch / focus / toggle), quit, force-quit | ✅ | ✅ |
| Auto-quit idle apps | ✅ | ◐ one duration for all apps |
| Power, volume, Wi-Fi, Bluetooth, Explorer, drives | ✅ | ✅ |
| Windows Settings pages, Windows Run | ✅ | ✅ |
| Script commands | ✅ | ✅ |
| Several script folders, per-script settings in Settings | ✅ | ◐ folders, no per-script settings |
| **Extensions** | | |
| Run Raycast store extensions | ✅ | ✅ |
| Store browser and install | ✅ | ✅ |
| Menu-bar extensions | ✅ | ✅ as tray icons |
| Extension updates, OAuth sign-in, `AI.ask`, developer mode | ✅ | ⬜ |
| **Browser companion** | | |
| Search open tabs, prefer an open tab | ✅ | ✅ |
| Browser history and bookmarks | ✅ | ⬜ |
| **AI** | | |
| Quick AI from the search bar | ✅ | ✅ on your Claude Code login |
| AI chat with saved history | ✅ | ◐ follow-ups, not saved |
| Model choice | ✅ many, local models, own API keys | ◐ Claude Haiku / Sonnet / Opus |
| AI commands, agents, MCP servers, automations | ✅ | ⬜ |
| MCP server, so Claude, Codex or Cursor can use the launcher | ✅ new in 2.13 | ⬜ |
| AI that works in your browser tabs | ✅ new in 2.14 | ⬜ |
| Dictation | ✅ | ⬜ |
| **Built-in tools** | | |
| YouTube Music controls and library | ⬜ (macOS-only store extension) | ✅ |
| Translator, dictionary, calendar | ✅ | ✅ |
| Contacts | ✅ | ⬜ |
| Floating notes, focus sessions, timer, screenshot search | ✅ | ✅ |
| Screen Time (apps and sites, per day, week and month, dashboard) | ⬜ | ✅ |
| Typing Practice and Typing Profile | ⬜ | ✅ |
| Auto HDR | ✅ | ✅ |
| Taskbar widget | ✅ | ⬜ |
| **App** | | |
| Settings window | ✅ | ✅ |
| Search in Settings | ✅ | ✅ |
| Export / import, automatic backups | ✅ weekly backups since 2.13 | ⬜ |
| Installer | ✅ | ✅ |
| Auto-update, About page with diagnostics | ✅ | ⬜ |
| System proxy | ✅ | ◐ translator only |
| Hotkeys over admin windows | ✅ | ⬜ |
| Account, cloud sync, organizations | ✅ | not planned |
| **Openness** | | |
| Open source | ⬜ | ✅ MIT |
| Plain-text settings file, hot-reloaded | ⬜ encrypted SQLite | ✅ `config.toml` |
| Native UI, no web view | ⬜ WPF + WebView2 + Node | ✅ Rust + GPUI |

## Getting started

**Install**: download `procast-setup-<version>.exe` from [Releases](https://github.com/akhi-543/procast/releases) and run it. It installs for your user only (no admin), adds a Start menu entry, and can start procast at sign-in. Uninstall from Settings → Apps. A portable `procast.exe` is attached too.

**Or build from source**. You need
- Windows 11
- [Rust](https://rustup.rs) 1.95 or newer with the MSVC toolchain, Visual Studio 2022 Build Tools ("Desktop development with C++") and the Windows SDK
- [Node.js](https://nodejs.org), npm and git, only for extensions and Quick AI

```powershell
git clone https://github.com/akhi-543/procast.git
cd procast
cargo build --release        # the first build takes 10 to 35 minutes
cd exthost; npm ci; cd ..    # only for extensions and Quick AI
.\target\release\procast.exe
```

Press <kbd>Alt</kbd>+<kbd>Space</kbd>. procast lives in the tray and can start at login (Settings → General).

**Keys**

| Key | Does |
|---|---|
| <kbd>Alt</kbd>+<kbd>Space</kbd> | Open or close procast (the Windows key alone too, once turned on in Settings → General) |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>V</kbd> | Clipboard history |
| <kbd>Enter</kbd> | Run the selected item |
| <kbd>Ctrl</kbd>+<kbd>K</kbd> | All actions for the selected item |
| <kbd>Esc</kbd> | Back, then close |

**Optional setup**
- Whole-drive file search: run **Enable Fast File Search** once (asks for admin), then turn on Settings → Files → Search whole drives
- Extensions: **Browse Extension Store**, or **Install Extension** with a store name (`obsidian`) or a local folder
- Browser tabs and Screen Time websites: run **Set Up Browser Extension**, then in Chrome, Edge or Brave load `%APPDATA%\procast\browser-extension` with "Load unpacked". After updating procast, reload it once on the browser's extensions page
- YouTube Music: run the YouTube Music Desktop App with its companion server on, then approve procast in that app (procast does not launch it). Search needs nothing else. For the full library, set up the browser extension, then run **Import YouTube Music Session**; without it, library shelves ask you to sign in on music.youtube.com. Settings → YouTube Music turns on the tray player
- Quick AI: sign in to [Claude Code](https://claude.com/claude-code) once; procast uses that login

Settings live in `%APPDATA%\procast\config.toml`. Edit them in the Settings window or by hand; changes apply within two seconds.

## Tests

```powershell
cargo build; cargo clippy --all-targets    # both must stay free of warnings
cargo test                                 # unit tests
cd browser; node --test; cd ..             # browser companion
cargo test -- --ignored displays_are_found radios_and_drives_are_found scan_lists_installed_apps   # read this machine, change nothing
```

On 2026-12-14, `main` (0.2.1) built and passed clippy with no warnings; 559 unit tests, 22 browser companion tests
and 11 machine and live checks passed. A local end-to-end script that drives the real launcher (hotkeys, calculator,
window management, clipboard, emoji, snippets, file search, script commands, extensions, store, Settings, theme)
passed 19 of 26 checks: the first clipboard-history open was too slow (below), and 6 checks needed extensions or
menu-bar tray icons this PC doesn't have turned on.

Known issues:
- The first time clipboard history opens after procast starts, it makes a thumbnail of every image clip on the UI
  thread: with 137 image clips (184 MB) that took 8–13 s. Later opens take about 60 ms.
- Light theme warning text on glass over the darkest backdrop reaches 4.39:1 contrast, short of 4.5:1 (an ignored test).

## Project layout

| Path | What |
|---|---|
| `src/` | The launcher: one Rust crate (GPUI window, search, built-in commands, settings, NTFS indexer) |
| `exthost/` | Node sidecar: procast's own `@raycast/api` runtime, extension installer, Quick AI |
| `browser/` | Companion browser extension (native messaging) |
| `installer/` | Inno Setup script for the per-user installer |
| `assets/` | Icons, font, Typing Practice word lists |
| `docs/` | Roadmap, design system, AI research |
| [`PLAN.md`](PLAN.md) | How Raycast for Windows works and how procast differs |

## License

MIT, see [LICENSE](LICENSE). The bundled Space Grotesk font is under the SIL Open Font License ([assets/fonts/OFL.txt](assets/fonts/OFL.txt)).

procast is an independent project, not affiliated with or endorsed by Raycast. "Raycast" is a trademark
of its owner and is used here only to describe compatibility and compare features. No Raycast code,
icons, art or branding are included; extension support comes from implementing the public
`@raycast/api` (MIT type definitions) in procast's own runtime.
