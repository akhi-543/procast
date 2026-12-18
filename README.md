<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo/procast-mark-dark.svg">
    <img alt="procast" src="assets/logo/procast-mark-light.svg" width="72" height="72">
  </picture>
</p>

<h1 align="center">procast</h1>

<p align="center"><b>Press Alt+Space, type, hit Enter.</b><br>
A fast native launcher for Windows that also runs Raycast store extensions.</p>

<p align="center">
  <img alt="Windows 11" src="https://img.shields.io/badge/Windows-11-black.svg?style=flat-square&logo=windows11&logoColor=fff">
  <a href="LICENSE"><img alt="MIT License" src="https://img.shields.io/badge/License-MIT-black.svg?style=flat-square"></a>
  <a href="https://github.com/akhi-543/procast/releases"><img alt="Latest release" src="https://img.shields.io/github/v/release/akhi-543/procast?style=flat-square&color=black"></a>
</p>

<p align="center">
  <a href="https://github.com/akhi-543/procast/releases"><img alt="Download for Windows" src="https://img.shields.io/badge/Download_for_Windows-black.svg?style=for-the-badge&logo=windows11&logoColor=fff"></a>
</p>

<p align="center"><img alt="procast, a launcher over the desktop" src="docs/readme/hero.png" width="760"></p>

<p align="center"><a href="docs/readme/demo.mp4"><img alt="procast demo: search, clipboard, calculator, window management" src="docs/readme/demo.gif" width="760"></a></p>

## Why procast

- **Fast.** It opens in 0.14 s from a cold start. Raycast for Windows 2.16.2 took 5.35 s, which makes procast 39x faster, and it uses 3.5x less memory. Measured on one laptop.
- **Native.** Rust and GPUI. No web view, no Electron.
- **Compatible.** It runs Raycast store extensions unmodified. About 1,090 of them work on Windows, and you install them from the launcher.

## Features

<table>
  <tr>
    <td width="420"><img alt="Search" src="docs/readme/feature-search.png" width="420"><br><b>Search</b><br>Apps, files and commands from one bar. File search covers every NTFS drive.</td>
    <td width="420"><img alt="Clipboard history" src="docs/readme/feature-clipboard.png" width="420"><br><b>Clipboard history</b><br>Text, images and files. Text inside copied images is searchable, and history is encrypted at rest.</td>
  </tr>
  <tr>
    <td width="420"><img alt="Calculator" src="docs/readme/feature-calculator.png" width="420"><br><b>Calculator</b><br>Math, units, dates and currencies. Type <code>10 eur to usd</code> and read the answer.</td>
    <td width="420"><img alt="Window management" src="docs/readme/feature-windows.png" width="420"><br><b>Window management</b><br>Halves, thirds, quarters and sixths, plus layout presets that arrange several apps at once.</td>
  </tr>
  <tr>
    <td width="420"><img alt="Snippets and emoji" src="docs/readme/feature-snippets.png" width="420"><br><b>Snippets and emoji</b><br>Snippets expand as you type in any app. Type <code>:thumbsup:</code> anywhere for 👍, or pick from the emoji grid.</td>
    <td width="420"><img alt="Extensions" src="docs/readme/feature-extensions.png" width="420"><br><b>Extensions</b><br>Browse the Raycast store from the launcher. Menu-bar extensions become tray icons.</td>
  </tr>
</table>

Also built in: timers, translator, dictionary, notes, focus sessions, Screen Time, Typing Practice, YouTube Music, Quick AI and Auto HDR.

## Get started

Download `procast-setup-<version>.exe` from [Releases](https://github.com/akhi-543/procast/releases) and run it. It installs for your user, so it needs no admin rights. Then press <kbd>Alt</kbd>+<kbd>Space</kbd>.

- <kbd>Alt</kbd>+<kbd>Space</kbd> opens procast
- <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>V</kbd> opens clipboard history
- <kbd>Enter</kbd> runs the selected item
- <kbd>Ctrl</kbd>+<kbd>K</kbd> lists every action for it
- <kbd>Esc</kbd> goes back, then closes

## Build from source

```powershell
git clone https://github.com/akhi-543/procast.git
cd procast
cargo build --release   # then run .\target\release\procast.exe
```

You need Windows 11 and Rust 1.95 or newer with the MSVC toolchain. Extensions and Quick AI also need Node.js: run `cd exthost; npm ci`.

## License

MIT, see [LICENSE](LICENSE). The bundled Space Grotesk font is under the SIL Open Font License ([assets/fonts/OFL.txt](assets/fonts/OFL.txt)).

procast is an independent project, not affiliated with or endorsed by Raycast. "Raycast" is a trademark
of its owner and is used here only to describe compatibility and compare features. No Raycast code,
icons, art or branding are included; extension support comes from implementing the public
`@raycast/api` (MIT type definitions) in procast's own runtime.
