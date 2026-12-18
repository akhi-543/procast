# Logo in the build, product README, Figma visuals and demo

Date: 2026-12-18. Branch `feat/brand-readme` (worktree `D:\Pro\akscast-brand`, off `main` bddb126).

## Why

procast has a picked logo ("Window p", in the design system since 2026-12-13) that is not in the app, and a README that
reads like an engineering report. The repo page is the product page: it should sell procast in one screen, show it
moving, and get people to the installer.

## Goals

1. The Window p logo is procast's icon everywhere Windows shows one: the exe (Explorer, taskbar, Alt+Tab, Start menu
   shortcut), the tray, the installer.
2. A README that reads like a product landing page: hero, one-line pitch, demo, feature highlights, install. Trimmed hard.
3. README visuals designed in Figma, in the design system's look: hero banner, feature cards, GitHub social preview.
4. A SaaS-style animated demo, made in Figma (motion mock), exported MP4, converted to a GIF for the README.
5. Merged into `main` and pushed. No version bump, no release.

## Non-goals

- No app UI redesign, no change to launcher or Settings screens.
- No new release or installer build (Inno Setup is not installed here; the `.iss` change ships for the next release).
- No benchmarks re-run.

## Anti-goals

- Purple anywhere, a brand hue, or a kind tint on the mark (design system: the mark is monochrome).
- Anything from the local-only work in `D:\Pro\akscast` leaking into this branch.
- A README that claims features procast lacks: the mock may only show features that exist on `main`.
- Raycast's name, logo or art in the visuals. The trademark disclaimer stays in the README.

## Decisions (yours)

- Demo: Figma motion mock, not a screen recording.
- Figma scope: README visuals only (hero, feature cards, social preview), plus the demo.
- Technical content: trim hard. Keep a one-line speed teaser and a three-line build section. Drop the benchmark
  tables, the Raycast comparison table, tests and project layout from the README.
- Ship: merge to `main` and push.

## Approaches considered

| Part | Picked | Others, and why not |
|---|---|---|
| SVG to PNG/ICO | The SVGs are the source; headless Edge renders them, Pillow downsamples and packs the `.ico` | resvg/Inkscape not installed; redrawing in Pillow duplicates the geometry; Figma export makes the build depend on a Figma file |
| Exe icon | `build.rs` + a build dependency (`winresource` or `embed-resource`) embedding `procast.ico` | Calling `rc.exe` by hand is brittle across SDK installs |
| Tray icon | `tray_icon::Icon::from_resource(1, None)`: the exe's own embedded icon, Windows picks the size | A bundled PNG decoded with `image` duplicates the icon and fixes one size |
| Figma to repo | `download_assets` / `export_video` URLs, fetched with curl | Screenshots via the model would cost the image in context |
| MP4 to GIF | ffmpeg two-pass palette, 960 px wide, 15 fps, under 10 MB | GitHub does not play a repo-relative MP4 inline; the MP4 is linked |

## Design details

**Logo** (from the design system's Logo section): 24-unit grid; frame 4,3 to 20,15 at radius 3; snapped region at
6.5,5.5, 5 x 7, radius 1.25, solid; the frame's left edge runs down as the stem to y 21; stroke 2; bowl pane at 20%
(40% on the tile). Below 16 px drop the pane. App icon: the mark in `accent_text` on a monochrome sticker tile
(lighter top, deeper bottom, bright line inside the top edge, shade along the bottom), glyph 64% of the tile,
stroke 2.25. Five SVGs as the design system lists them, under `assets/logo/`, plus `procast.ico`
(16, 20, 24, 32, 40, 48, 64, 256).

**Icon variant in the build**: the white mark on the ink tile (`procast-app-icon-light.svg` in design-system naming:
the Light theme's tile is `accent` #17181c and its glyph `accent_text` #ffffff) for the exe, installer and tray. The
glyph carries the contrast on both taskbar themes and on Explorer's white. GPUI's window class loads icon resource id
`1` (`gpui_ce_windows` `platform.rs` `load_icon`), so the `.ico` is embedded as id 1 and every window picks it up; the
tray loads the same resource (`tray_icon::Icon::from_resource(1, None)`), so there is no separate tray PNG.

**Figma file** "procast: README": pages Hero, Features, Social, Demo. Space Grotesk, design system tokens (glass,
monochrome accent, sticker tiles in kind hues, no purple). Hero 1280 x 640 dark (also the social preview), feature
cards for six highlights: search apps and files, clipboard history, calculator, window management, snippets and emoji,
Raycast store extensions. Exported PNGs at 2x into `docs/readme/`.

**Demo**: one top-level 1280 x 720 frame animated with Figma keyframes, 20 to 30 s: Alt+Space, launcher appears, typing
an app name, then clipboard history, a calculator answer (`10 eur to usd`), a window snapping to a half, emoji, the
extension store, ending on the logo lockup and "Alt+Space". Exported `docs/readme/demo.mp4` and `docs/readme/demo.gif`.

**README** outline: centred logo and name, one-line pitch, badges (kept to three), hero/demo GIF, "Why procast" in three
short lines (fast: 0.14 s cold start, 39x Raycast; native: Rust, no web view; runs Raycast store extensions),
feature highlights with the cards, install (Releases link, Alt+Space), build from source in three lines, license and
the Raycast trademark disclaimer.

## Left to the builders

Copy wording, exact card layouts and animation timing, inside the anti-goals above.

## Done means

`cargo build`, `cargo clippy --all-targets` with zero warnings and `cargo test` green on the branch; the exe shows the
new icon in Explorer; the tray shows it; README renders on GitHub with the hero, GIF and cards; merged to `main`,
pushed.
