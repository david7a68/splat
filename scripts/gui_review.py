#!/usr/bin/env python3
"""Make labeled sheets of GPUI captures, or compare two runs by decoded pixels.

Only files in the supplied folders are considered. Use clean folders from runs
with the same filters. Differences are reported for review and do not fail a run.
"""

import argparse
from collections import Counter
import csv
from functools import reduce
from pathlib import Path
from textwrap import fill

try:
    from PIL import Image, ImageChops, ImageDraw
except ModuleNotFoundError:
    raise SystemExit("GPUI capture review requires Python 3 with Pillow.") from None


def captures(folder, match):
    if not folder.is_dir():
        raise ValueError(f"no capture folder at {folder}")
    return {p.name: p for p in folder.glob("*.png") if match in p.name and p.is_file()}


def compare(before, after, output):
    with Image.open(before) as old, Image.open(after) as new:
        if old.size != new.size:
            return "resized", f"{old.width}x{old.height} -> {new.width}x{new.height}"
        left, right = old.convert("RGBA"), new.convert("RGBA")
    delta = ImageChops.difference(left, right)
    # RGBA.getbbox() checks only alpha by default, even for opaque screenshots.
    box = reduce(ImageChops.lighter, delta.split()).getbbox()
    if box is None:
        return "unchanged", ""

    x, y, end_x, end_y = box
    context = (max(0, x - 48), max(0, y - 48),
               min(left.width, end_x + 48), min(left.height, end_y + 48))
    crops = [left.crop(context), right.crop(context)]
    width = max(64, crops[0].width)
    board = Image.new("RGB", (2 * width + 12, crops[0].height + 24), "#333333")
    draw = ImageDraw.Draw(board)
    for offset, title, crop in zip((4, width + 8), ("Before", "After"), crops):
        draw.text((offset, 4), title, fill="white")
        board.paste(crop, (offset, 20), crop)
    board.save(output)
    return "changed", f"x={x} y={y} w={end_x - x} h={end_y - y}"


def sheets(entries, out):
    """Keep only one sheet and one source image in memory at a time."""
    columns, rows = 6, 7
    cells = columns * rows
    width, height = 270, 216
    for start in range(0, len(entries), cells):
        page = entries[start:start + cells]
        count = (len(page) + columns - 1) // columns
        board = Image.new("RGB", (min(columns, len(page)) * width, count * height), "#333333")
        draw = ImageDraw.Draw(board)
        filename = f"sheet-{start // cells + 1:03}.png"
        for i, (path, row) in enumerate(page):
            row["view"] = filename
            x, y = i % columns * width, i // columns * height
            label = path.stem if row["status"] == "capture" else f"{row['status']} {path.stem}"
            lines = fill(label, 41, break_on_hyphens=False)
            draw.multiline_text((x + 4, y + 2), lines, fill="white", spacing=1)
            with Image.open(path) as image:
                image.thumbnail((width - 8, height - 48))
                board.paste(image, (x + (width - image.width) // 2, y + 44))
        board.save(out / filename)


def review(after, out, before=None, match=""):
    current = captures(after, match)
    previous = captures(before, match) if before is not None else {}
    names = sorted(previous.keys() | current.keys())
    if not names:
        raise ValueError(f"no PNG captures matched {match!r}")
    out.mkdir(parents=True, exist_ok=False)
    rows, previews = [], []
    for name in names:
        old, new = previous.get(name), current.get(name)
        view = details = ""
        if old and new:
            pair = out / f"pair-{len(rows) + 1:04}.png"
            status, details = compare(old, new, pair)
            if status == "changed":
                view = pair.name
        elif before is None:
            status = "capture"
        else:
            status = "added" if new else "missing"
        row = dict(status=status, capture=name, view=view, details=details)
        rows.append(row)
        if status in ("capture", "added", "missing", "resized"):
            previews.append((new or old, row))

    sheets(previews, out)
    report = out / "report.tsv"
    with report.open("w", encoding="utf-8", newline="") as file:
        writer = csv.DictWriter(file, ("status", "capture", "view", "details"), delimiter="\t")
        writer.writeheader()
        writer.writerows(rows)
    counts = Counter(row["status"] for row in rows)
    print(", ".join(f"{n} {key}" for key, n in sorted(counts.items())))
    print(report)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("after", type=Path, help="folder of GPUI PNG captures")
    parser.add_argument("--before", type=Path, help="compare with this earlier capture folder")
    parser.add_argument("--out", required=True, type=Path, help="new folder for images and report.tsv")
    parser.add_argument("--filter", default="", help="only filenames containing this text")
    args = parser.parse_args()
    try:
        review(args.after, args.out, args.before, args.filter)
    except (OSError, ValueError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
