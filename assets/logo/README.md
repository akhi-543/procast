procast logo: the "Window p" mark (a glass pane with one snapped region, the stem making the p).
- `procast-mark.svg`: the mark in `currentColor`; `procast-mark-dark.svg` (#f4f5f7, for dark backgrounds) and `procast-mark-light.svg` (#17181c, for light backgrounds) are the fixed-colour copies for the README header.
- `procast-app-icon-dark.svg` and `procast-app-icon-light.svg`: the 256 px app icon tile for dark and light themes (light-theme tile = ink tile, white glyph).
- `procast.ico`: 16, 20, 24, 32, 40, 48, 64 and 256 px from the light tile (16 and 20 drop the pane); `build.rs` embeds it as icon resource 1 and the installer uses it.
- `make_ico.py`: regenerates `procast.ico` from the light tile with headless Edge and Pillow: `python -I assets/logo/make_ico.py <scratch folder>` (the folder also gets `contact-sheet.png`).
- Monochrome by design: never tint the mark.
