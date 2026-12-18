# Logo in the build, product README, Figma visuals and demo: Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** procast ships with its Window p icon, and its GitHub page reads like a product page with Figma-made visuals and an animated demo.

**Architecture:** Logo SVGs are the source; a script renders them to `procast.ico`, which `build.rs` embeds as icon resource 1 (GPUI windows and the tray both load id 1). README visuals and the demo are designed in one Figma file and exported into `docs/readme/`. The README is rewritten around them.

**Tech Stack:** Rust 2024, `winresource` build dependency, Python 3.12 + Pillow, headless Edge, Figma MCP (`use_figma`, `download_assets`, `export_video`), ffmpeg.

**Spec:** `docs/superpowers/specs/2026-12-18-brand-readme-design.md`

## Global Constraints

- Work only in `D:\Pro\akscast-brand` (branch `feat/brand-readme`). Never touch `D:\Pro\akscast` (local-only work, must never be pushed).
- Cargo: `CARGO_TARGET_DIR=D:/Pro/akscast-brand/target` on every cargo command, so the user's running `D:\Pro\akscast\target\debug\procast.exe` is not touched.
- Subagents do not commit. The coordinator commits each task after review (parallel tasks share one index).
- No purple anywhere. No brand hue: the mark is monochrome (`accent`), never kind-tinted.
- Colours, type and radii come from the design system: https://claude.ai/artifact/41jrDsMRQpkkm5fnMMRWPc (slug `1865d288-d715-4dd2-b3dc-7b0690f3c3f3`; read `project/api/tokens.md`, `project/README.md`, `project/components/Launcher/preview.html`, `project/components/bundle.css`). Typeface Space Grotesk only (400, 500, 600).
- Name is lowercase: procast. Command titles Title Case, everything else sentence case, no exclamation marks.
- Only show features that exist on `main` (list in the old README at `git show bddb126:README.md`).
- No Raycast logo, art or UI in any visual. The README keeps the trademark disclaimer verbatim.
- Never name the services the pre-push hook guards (it rejects the push).
- Build bar: `cargo build`, `cargo clippy --all-targets` with zero warnings, `cargo test` green.

## Review Focus

- High-DPI tray (150%, 200%): the tray icon must be crisp, not a blurry upscaled 16 px. `from_resource(1, None)` lets Windows pick from the `.ico`; check the `.ico` holds 16, 20, 24, 32, 40, 48, 64, 256.
- 16 and 20 px icon frames must drop the pane (design rule) and still read as a p: check by eye in the contact sheet (Task 1 step 3).
- Light taskbar and white Explorer background: the ink tile must still read. Contact sheet shows each size on white and on #202020.
- README in GitHub's light and dark themes: the header mark uses `<picture>` with `prefers-color-scheme` so it never vanishes.
- Demo GIF weight: under 10 MB or GitHub will not render it inline; target under 6 MB.

---

### Task 1: Logo assets and icon in the build

**Files:**
- Create: `assets/logo/procast-mark.svg`, `procast-mark-dark.svg`, `procast-mark-light.svg`, `procast-app-icon-dark.svg`, `procast-app-icon-light.svg`, `assets/logo/procast.ico`, `assets/logo/make_ico.py`, `assets/logo/README.md`
- Create: `build.rs`
- Modify: `Cargo.toml` (`[build-dependencies] winresource`), `Cargo.lock`
- Modify: `src/main.rs:7334-7347` (`tray_icon_image`)
- Modify: `installer/procast.iss` (`[Setup]`: `SetupIconFile=..\assets\logo\procast.ico`)
- Modify: `assets/icons/README.md` only if it mentions the logo; `TODO.md` tick if a logo item exists

**Interfaces:**
- Produces: `assets/logo/procast-mark-dark.svg` and `procast-mark-light.svg` (README header), `assets/logo/procast-app-icon-light.svg` (README, Figma). Icon resource id `1` in `procast.exe`.

Geometry, verbatim from the design system (24-unit viewBox):
- Pane: `M4 15V6a3 3 0 0 1 3-3h10a3 3 0 0 1 3 3v6a3 3 0 0 1-3 3Z`, fill currentColor at 0.2 (0.4 on the tile), no stroke
- Frame and stem: `M4 21V6a3 3 0 0 1 3-3h10a3 3 0 0 1 3 3v6a3 3 0 0 1-3 3H4`, stroke 2 (2.25 on the tile), round caps and joins, no fill
- Snapped region: `<rect x="6.5" y="5.5" width="5" height="7" rx="1.25">`, solid
- Mark colours: dark theme #f4f5f7, light theme #17181c; master strokes `currentColor`.
- App icon tile, 256 x 256, radius 0.286 x size (73.2): vertical gradient from mix(hue 80%, white) at 0%, hue at 55%, mix(hue 82%, black) at 100%; inner top line max(1, size/40) px in `edge`; inner bottom shade 0.072 x size in `press`. Glyph 64% of the tile, centred, colour `accent_text`. Dark tile: hue #f4f5f7, edge #ffffff4d, press #00000059, glyph #131417. Light tile: hue #17181c, edge #ffffffe6, press #00000052, glyph #ffffff.

- [ ] **Step 1: Write the five SVGs** with the geometry above. Inset shadows become plain shapes (a top line, a bottom band clipped to the tile) so any SVG renderer draws them.
- [ ] **Step 2: Write `assets/logo/make_ico.py`**: renders `procast-app-icon-light.svg` with headless Edge (`C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe --headless --disable-gpu --default-background-color=00000000 --window-size=1024,1024 --screenshot=<png> <html wrapping the svg at 1024 px>`) into a scratch folder, makes a pane-less variant for 16 and 20 px, downsamples with Pillow LANCZOS, writes `procast.ico` with sizes 16, 20, 24, 32, 40, 48, 64, 256, and writes `contact-sheet.png` (each size on white and on #202020) to the scratch folder given as argv[1]. Run with `python -I assets/logo/make_ico.py <scratch>`.
- [ ] **Step 3: Check the contact sheet by eye** (Read the PNG): p reads at 16 px on both backgrounds, edges clean, no white fringe. Expected: Pillow reports 8 sizes in the `.ico` (`python -I -c "from PIL import Image; print(Image.open('assets/logo/procast.ico').info['sizes'])"`).
- [ ] **Step 4: `build.rs`**: on `target_os = "windows"`, `winresource::WindowsResource::new().set_icon_with_id("assets/logo/procast.ico", "1").compile()`, plus `cargo:rerun-if-changed=assets/logo/procast.ico` and `cargo:rerun-if-changed=build.rs`. Confirm in the `winresource` source which call sets id 1 (`set_icon` may already use 1).
- [ ] **Step 5: Replace `tray_icon_image()`** body with `TrayImage::from_resource(1, None).expect("procast.ico is embedded by build.rs")` and update its doc comment; delete the disc drawing.
- [ ] **Step 6: Installer**: add `SetupIconFile=..\assets\logo\procast.ico` under `[Setup]`.
- [ ] **Step 7: `assets/logo/README.md`**: five lines, what each file is, how to regenerate the `.ico`.
- [ ] **Step 8: Build, lint, test**

Run (Git Bash, from the worktree): `export CARGO_TARGET_DIR=D:/Pro/akscast-brand/target; cargo build 2>&1 | tail -3; cargo clippy --all-targets 2>&1 | tail -3; cargo test 2>&1 | grep -E "test result|FAILED|panicked"`
Expected: no `warning:` lines, `Finished`, every `test result: ok`. First build takes 10 to 35 minutes: run it in the background.
- [ ] **Step 9: Check the exe has the icon**: extract it, e.g. PowerShell `[System.Drawing.Icon]::ExtractAssociatedIcon('D:\Pro\akscast-brand\target\debug\procast.exe').ToBitmap().Save('<scratch>\exe-icon.png')`, then Read the PNG. Expected: the white p on the ink tile. Do not launch procast (the user's copy is running; single instance).
- [ ] **Step 10: Report** files changed, `.ico` sizes, build/clippy/test summary lines, the paths of the contact sheet and exe-icon PNGs. Do not commit.

### Task 2: README visuals in Figma

**Files:**
- Create: `docs/readme/hero.png`, `docs/readme/social-preview.png`, `docs/readme/feature-search.png`, `feature-clipboard.png`, `feature-calculator.png`, `feature-windows.png`, `feature-snippets.png`, `feature-extensions.png`

**Interfaces:**
- Consumes: logo geometry from Task 1 (copy the SVG markup from Task 1's geometry block; do not wait for Task 1).
- Produces: Figma file "procast: README" in team `team::1431160650817360016` with pages Hero, Features, Social, Demo; a `Launcher` component (glass window: SearchBar, rows with IconTile, ActionBar) on a page named Components, built so Task 3 can reuse it. Report the file key, page ids and the component's node id.

- [ ] **Step 1: Load skills** `figma:figma-use` and `figma:figma-create-new-file`, then `create_new_file` (design, plan key above), then `create_session`.
- [ ] **Step 2: Read the design system** files named in Global Constraints, and `assets/icons/*.svg` in the worktree for row icons (Lucide, `currentColor`).
- [ ] **Step 3: Build the `Launcher` component** from the design system: 750 wide, `bar` 56, `row` 40, `footer` 40, `tile` 28 sticker IconTiles in kind tints, neutral grey selected lozenge with the 3 x 16 accent pill, glass body over a backdrop, Space Grotesk. Dark theme.
- [ ] **Step 4: Hero, 1280 x 640, dark**: logo lockup (mark 1.33 x name size, gap a third of it), the line "The fast launcher for Windows." (or a tighter line in the same voice), a sub-line naming Raycast store extensions, the `Launcher` on an abstract backdrop of soft blurred shapes in the kind tints (teal #4fc4cf, amber #f2b65a, blue #6aa8ff, green #6fd19c; no purple), and the Alt + Space KeyCaps. Leave a 40 px safe margin.
- [ ] **Step 5: Social preview**: the hero re-laid for GitHub's crop (1280 x 640, key content inside the central 1200 x 600). Export at 1x, under 1 MB.
- [ ] **Step 6: Six feature cards, 640 x 400 each**, same backdrop language, each a title (Title Case), one sentence, and a cropped `Launcher` state: Search (apps and files, frecency), Clipboard History (text, images, OCR search), Calculator (`10 eur to usd` with an answer card), Window Management (a window snapping to the left half; use the `win-` icons), Snippets and Emoji (`;sig` expanding, emoji grid), Extensions (store list, "~1,090 Windows-capable extensions").
- [ ] **Step 7: Check every frame** with `get_screenshot` against the anti-goals (no purple, no hue on the mark, text at least 4.5:1, nothing clipped).
- [ ] **Step 8: Export** each frame with `download_assets` (`defaultFormat: png`, `defaultScale: 2` for hero and cards, `1` for social preview), fetch each URL with `curl -sSL -o`, and confirm with `python -I -c "from PIL import Image; ..."` that sizes are right. If a 2x PNG is over 1.5 MB, re-save it with Pillow `optimize=True` or as 1x.
- [ ] **Step 9: Report** file key, URL, node ids, exported file list with pixel sizes and bytes. Do not commit.

### Task 3: Animated demo in Figma

**Files:**
- Create: `docs/readme/demo.mp4`, `docs/readme/demo.gif`

**Interfaces:**
- Consumes: Task 2's Figma file key, Demo page id and `Launcher` component id.

- [ ] **Step 1: Load skills** `figma:figma-use` and `figma:figma-use-motion`; reuse Task 2's file (`create_session` with its key).
- [ ] **Step 2: Build one top-level frame, 1280 x 720**, on the Demo page, dark backdrop as in the hero.
- [ ] **Step 3: Animate with keyframes, 20 to 30 s, beats of about 3 s**: Alt + Space KeyCaps press; launcher appears; "fire" typed, Firefox row selected; clipboard history with an image row; `10 eur to usd` with the answer card; Left Half run and a stand-in window snapping left; `:thumbsup:` turning into 👍; the extension store list; end card with the logo lockup, "Alt + Space" and "github.com/akhi-543/procast". Each beat carries a short caption (sentence case). Motion: quick, eased, no bounce; state changes snap like the app.
- [ ] **Step 4: Check** with `get_motion_context` and screenshots at each beat.
- [ ] **Step 5: Export** with `export_video` (`quality: high`, `fps: 30`), poll with `jobId` until done, `curl -sSL -o docs/readme/demo.mp4 <url>`.
- [ ] **Step 6: GIF**: `ffmpeg -y -i docs/readme/demo.mp4 -vf "fps=15,scale=960:-1:flags=lanczos,palettegen=stats_mode=diff" <scratch>/pal.png` then `ffmpeg -y -i docs/readme/demo.mp4 -i <scratch>/pal.png -lavfi "fps=15,scale=960:-1:flags=lanczos[x];[x][1:v]paletteuse=dither=bayer:bayer_scale=4" docs/readme/demo.gif`. Expected: under 6 MB; if over, drop to 12 fps or 800 px wide.
- [ ] **Fallback if Figma keyframes or `export_video` are not available on this plan**: make one frame per beat, export each with `download_assets` at 1x, and build the MP4 with ffmpeg (`-loop 1 -t 3` per still, `xfade=transition=fade:duration=0.3` between them), then step 6. Say in the report which path was used.
- [ ] **Step 7: Report** path used, durations, file sizes, Figma node id. Do not commit.

### Task 4: Product README

**Files:**
- Modify: `README.md` (full rewrite)

**Interfaces:**
- Consumes: file names from Tasks 1 to 3 (exactly as listed in their Files blocks).

Outline, in order:
1. Centred header: `<picture>` with `assets/logo/procast-mark-dark.svg` for `prefers-color-scheme: dark` and `procast-mark-light.svg` otherwise, 72 px, then "procast" and a one-line pitch.
2. Three badges at most (Windows 11, MIT, latest release), then a Download button-style link to Releases.
3. `docs/readme/hero.png`, then `docs/readme/demo.gif` linked to `docs/readme/demo.mp4`.
4. "Why procast": three short lines: fast (opens in 0.14 s cold, 39x Raycast for Windows 2.16.2; 3.5x less memory), native (Rust + GPUI, no web view), runs Raycast store extensions unmodified.
5. Features: the six cards in a two-column HTML table (`width="420"`), each with its title as alt text. Then one short line listing the other built-ins (timers, translator, dictionary, notes, focus sessions, Screen Time, Typing Practice, YouTube Music, Quick AI, Auto HDR).
6. Get started: download the installer from Releases, press <kbd>Alt</kbd>+<kbd>Space</kbd>. Five keys at most.
7. Build from source: three lines (`git clone`, `cargo build --release`, run).
8. License and the trademark disclaimer, verbatim from the old README.

Dropped (trim hard): benchmark tables and methods, the Raycast comparison table, tests, project layout, optional setup details. No links to them.

- [ ] **Step 1: Write `README.md`** to the outline. Run the copy through `humanizer` rules: no "seamless", "powerful", "blazing", no rule-of-three padding, no em-dash chains.
- [ ] **Step 2: Check links**: every relative path in README exists or is listed in Tasks 1 to 3's Files blocks; `grep -n "](#" README.md` finds no anchor to a removed section.
- [ ] **Step 3: Report** the word count and the list of image paths used. Do not commit.

### Task 5: Integrate and ship (coordinator)

- [ ] **Step 1:** Review each task's diff (reviewer subagent per task), fix findings, commit per task with Conventional Commit messages ending in the attribution line.
- [ ] **Step 2:** Final build bar on the branch (Task 1 step 8 command).
- [ ] **Step 3:** Render README locally (`gh markdown` or open on the pushed branch) and look at it in light and dark.
- [ ] **Step 4:** `git switch main && git merge --no-ff feat/brand-readme -m "Merge branch 'feat/brand-readme': Window p logo in the build, product README with Figma visuals and demo"`, then `git push origin main` (pre-push hook runs; never `--no-verify`).
- [ ] **Step 5:** Tell the user: social preview must be uploaded by hand in GitHub Settings → General → Social preview; installer icon ships with the next installer build.
