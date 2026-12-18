"""Build procast.ico from procast-app-icon-light.svg.

Run: python -I assets/logo/make_ico.py <scratch folder>
Needs Pillow and Microsoft Edge (renders the SVG headless). The scratch folder gets the
1024 px renders and contact-sheet.png (every size on white and on #202020).
"""
import re
import subprocess
import sys
import time
from pathlib import Path

from PIL import Image, ImageDraw

EDGE = r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"
HERE = Path(__file__).resolve().parent
SIZES = [16, 20, 24, 32, 40, 48, 64, 256]
SMALL = 20  # at this size and below the glass pane is mush: draw the frame and the snapped region only


def render(svg: str, png: Path, work: Path) -> Image.Image:
    big = svg.replace('width="256" height="256"', 'width="1024" height="1024"', 1)
    html = work / (png.stem + ".html")
    html.write_text(
        '<html><body style="margin:0;background:transparent">'
        f'<div style="width:1024px;height:1024px">{big}</div>'
        "</body></html>",
        encoding="utf-8",
    )
    png.unlink(missing_ok=True)
    subprocess.run(
        [EDGE, "--headless", "--disable-gpu", "--default-background-color=00000000",
         "--window-size=1024,1024", f"--user-data-dir={work / 'edge-profile'}",
         f"--screenshot={png}", html.as_uri()],
        check=True, capture_output=True,
    )
    for _ in range(100):  # Edge can return before the file lands
        if png.exists() and png.stat().st_size > 0:
            break
        time.sleep(0.2)
    return Image.open(png).convert("RGBA").crop((0, 0, 1024, 1024))


def main() -> None:
    work = Path(sys.argv[1]).resolve()
    work.mkdir(parents=True, exist_ok=True)
    svg = (HERE / "procast-app-icon-light.svg").read_text(encoding="utf-8")
    # drop the pane path (the one filled at 0.4)
    paneless = re.sub(r'<path d="[^"]*" fill="currentColor" fill-opacity="0.4"/>', "", svg)
    assert paneless != svg
    full = render(svg, work / "full-1024.png", work)
    bare = render(paneless, work / "paneless-1024.png", work)

    icons = {s: (bare if s <= SMALL else full).resize((s, s), Image.LANCZOS) for s in SIZES}
    icons[256].save(HERE / "procast.ico", format="ICO", sizes=[(s, s) for s in SIZES],
                    append_images=[icons[s] for s in SIZES if s != 256])

    # contact sheet: each size at 4x nearest-neighbour so the pixels are visible, on white and on #202020
    cell = 4
    pad = 8
    row_w = sum(min(s, 64) * cell + pad for s in SIZES) + pad
    sheet = Image.new("RGBA", (row_w, 2 * (64 * cell + 2 * pad)), "white")
    ImageDraw.Draw(sheet).rectangle([0, 64 * cell + 2 * pad, row_w, sheet.height], fill="#202020")
    ico = Image.open(HERE / "procast.ico")
    for r in range(2):
        x = pad
        for s in SIZES:
            shown = min(s, 64)
            ico.size = (s, s)
            img = ico.convert("RGBA").resize((shown * cell, shown * cell), Image.NEAREST)
            sheet.alpha_composite(img, (x, r * (64 * cell + 2 * pad) + pad))
            x += shown * cell + pad
    sheet.save(work / "contact-sheet.png")


if __name__ == "__main__":
    main()
