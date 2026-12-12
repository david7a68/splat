#!/usr/bin/env python3
"""Make labeled sheets of GPUI captures, or compare two runs by decoded pixels.

Only files in the supplied folders are considered. Use clean folders from runs
with the same filters. Differences are reported for review and do not fail a run.
"""

import argparse
from collections import Counter
import csv
from functools import reduce
from hashlib import sha256
import json
from pathlib import Path
from textwrap import fill

try:
    from PIL import Image, ImageChops, ImageDraw
except ModuleNotFoundError:
    raise SystemExit("GPUI capture review requires Python 3 with Pillow.") from None


def captures(folder, *, require_manifest=False):
    if not folder.is_dir():
        raise ValueError(f"no capture folder at {folder}")
    manifest = folder / "captures.jsonl"
    if not manifest.exists():
        if require_manifest:
            raise ValueError(f"layout review needs {manifest}")
        return {p.name: {} for p in folder.glob("*.png") if p.is_file()}
    # The copy back from a build host can leave PNGs from previous runs.
    records = {}
    with manifest.open(encoding="utf-8") as file:
        for line in file:
            record = json.loads(line)
            name = record["capture"]
            if Path(name).name != name or not name.endswith(".png") or not (folder / name).is_file():
                raise ValueError(f"invalid or missing capture {name!r} in {manifest}")
            if name in records:
                raise ValueError(f"duplicate capture {name!r} in {manifest}")
            records[name] = record
    return records


def crop_key(crop):
    return crop.mode, crop.size, sha256(crop.tobytes()).digest()


def layout_report(folder, records, out):
    """A repeated issue with identical pixels needs only one close-up."""
    seen = {}
    with (out / "layout.tsv").open("w", encoding="utf-8", newline="") as file:
        writer = csv.writer(file, delimiter="\t")
        writer.writerow(("view", "capture", "test", "kind", "name", "outside_px", "bounds", "room"))
        for name, record in sorted(records.items()):
            if not record.get("findings"):
                continue
            with Image.open(folder / name) as image:
                for item in record["findings"]:
                    x, y, right, bottom = item["bounds"]
                    left_edge, top_edge, right_edge, bottom_edge = item["room"]
                    lost = (left_edge - x, top_edge - y, right - right_edge, bottom - bottom_edge)
                    edges = ", ".join(f"{edge} {n:.1f}" for edge, n in
                                      zip(("left", "top", "right", "bottom"), lost) if n > 1)
                    box = (max(0, x - 40), max(0, y - 40),
                           min(image.width, right + 40), min(image.height, bottom + 40))
                    crop = image.crop(box)
                    key = crop_key(crop)
                    if key not in seen:
                        seen[key] = f"clip-{len(seen) + 1:04}.png"
                        crop.save(out / seen[key])
                    writer.writerow((seen[key], name, record["test"], item["kind"], item["name"],
                                     edges, item["bounds"], item["room"]))
    print(f"{len(seen)} distinct possible clipping regions in {len(records)} captures")
    print(out / "layout.tsv")


def compare(before, after, out, pairs):
    with Image.open(before) as old, Image.open(after) as new:
        if old.size != new.size:
            return "resized", "", f"{old.width}x{old.height} -> {new.width}x{new.height}"
        if before.stat().st_size == after.stat().st_size and before.read_bytes() == after.read_bytes():
            # Decode once so identical truncated PNGs still fail review.
            new.load()
            return "unchanged", "", ""
        left, right = old.convert("RGBA"), new.convert("RGBA")
    delta = ImageChops.difference(left, right)
    # RGBA.getbbox() checks only alpha by default, even for opaque screenshots.
    box = reduce(ImageChops.lighter, delta.split()).getbbox()
    if box is None:
        return "unchanged", "", ""

    x, y, end_x, end_y = box
    context = (max(0, x - 48), max(0, y - 48),
               min(left.width, end_x + 48), min(left.height, end_y + 48))
    crops = [left.crop(context), right.crop(context)]
    # Group both RGBA crops before compositing them onto the opaque board.
    key = tuple(crop_key(crop) for crop in crops)
    if key not in pairs:
        pairs[key] = f"pair-{len(pairs) + 1:04}.png"
        save_pair(crops, out / pairs[key])
    return "changed", pairs[key], f"x={x} y={y} w={end_x - x} h={end_y - y}"


def save_pair(crops, output):
    width = max(64, crops[0].width)
    board = Image.new("RGB", (2 * width + 12, crops[0].height + 24), "#333333")
    draw = ImageDraw.Draw(board)
    for offset, title, crop in zip((4, width + 8), ("Before", "After"), crops):
        draw.text((offset, 4), title, fill="white")
        board.paste(crop, (offset, 20), crop)
    board.save(output)


def sheets(entries, out, columns):
    """Keep only one sheet and one source image in memory at a time."""
    cells = columns * (columns + 1)
    width = 1620 // columns
    height = 48 + width * 2 // 3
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
            lines = fill(label, (width - 8) // 7, break_on_hyphens=False)
            draw.multiline_text((x + 4, y + 2), lines, fill="white", spacing=1)
            with Image.open(path) as image:
                image.thumbnail((width - 8, height - 48))
                board.paste(image, (x + (width - image.width) // 2, y + 44))
        board.save(out / filename)


def review(after, out, before=None, filters=(), layout_only=False, columns=6):
    current = captures(after, require_manifest=layout_only)
    previous = captures(before) if before is not None else {}
    # A test can change its name, or one folder can predate the manifest.
    names = set()
    for match in filters or [""]:
        found = {name for name in previous.keys() | current.keys()
                 if match in name or any(match in (run.get(name, {}).get("test") or "")
                                         for run in (previous, current))}
        if not found:
            raise ValueError(f"no PNG captures matched {match!r}")
        names.update(found)
    out.mkdir(parents=True, exist_ok=False)
    if (after / "captures.jsonl").exists():
        layout_report(after, {n: current[n] for n in names if n in current}, out)
    if layout_only:
        return
    rows, previews, pairs = [], [], {}
    for name in sorted(names):
        old = before / name if name in previous else None
        new = after / name if name in current else None
        view = details = ""
        if old and new:
            status, view, details = compare(old, new, out, pairs)
        elif before is None:
            status = "capture"
        else:
            status = "added" if new else "missing"
        row = dict(status=status, capture=name, view=view, details=details,
                   test=(current.get(name) or previous.get(name) or {}).get("test"))
        rows.append(row)
        if status in ("capture", "added", "missing", "resized"):
            previews.append((new or old, row))

    sheets(previews, out, columns)
    # Agents often recheck the same set after rebasing without keeping a second copy.
    with (out / "captures.sha256").open("w", encoding="utf-8") as checks:
        for name in sorted(names & current.keys()):
            path = after / name
            digest = sha256(path.read_bytes()).hexdigest()
            checks.write(f"{digest}  {path}\n")
    report = out / "report.tsv"
    with report.open("w", encoding="utf-8", newline="") as file:
        writer = csv.DictWriter(file, ("status", "capture", "view", "details", "test"), delimiter="\t")
        writer.writeheader()
        writer.writerows(rows)
    counts = Counter(row["status"] for row in rows)
    print(", ".join(f"{n} {key}" for key, n in sorted(counts.items())))
    if pairs:
        print(f"{len(pairs)} distinct before/after pairs in {counts['changed']} changed captures")
    print(report)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("after", type=Path, help="folder of GPUI PNG captures")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--before", type=Path, help="compare with this earlier capture folder")
    mode.add_argument("--layout-only", action="store_true", help="only crop possible layout faults")
    parser.add_argument("--out", required=True, type=Path, help="new folder for images and report.tsv")
    parser.add_argument("--filter", action="append", help="filename or test substring, repeat to combine groups")
    parser.add_argument("--columns", type=int, choices=range(1, 7), default=6,
                        help="images per row, fewer for larger previews (default 6)")
    args = parser.parse_args()
    try:
        review(args.after, args.out, args.before, args.filter, args.layout_only, args.columns)
    except (OSError, ValueError, KeyError, TypeError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
