#!/usr/bin/env python3
"""Make labeled sheets of GPUI captures, or compare two runs by decoded pixels.

Only files in the supplied folders are considered. Use clean folders from runs
with the same filters. Differences are reported for review and do not fail a run.
"""

import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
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


def compare(before, after):
    with Image.open(before) as old, Image.open(after) as new:
        if old.size != new.size:
            return "resized", None, f"{old.width}x{old.height} -> {new.width}x{new.height}"
        if before.stat().st_size == after.stat().st_size and before.read_bytes() == after.read_bytes():
            # Decode once so identical truncated PNGs still fail review.
            new.load()
            return "unchanged", None, ""
        left, right = old.convert("RGBA"), new.convert("RGBA")
    delta = ImageChops.difference(left, right)
    # RGBA.getbbox() checks only alpha by default, even for opaque screenshots.
    box = reduce(ImageChops.lighter, delta.split()).getbbox()
    if box is None:
        return "unchanged", None, ""

    x, y, end_x, end_y = box
    context = (max(0, x - 48), max(0, y - 48),
               min(left.width, end_x + 48), min(left.height, end_y + 48))
    crops = [left.crop(context), right.crop(context)]
    return "changed", crops, f"x={x} y={y} w={end_x - x} h={end_y - y}"


def comparisons(before, after, names, previous, current):
    if before is None:
        for name in names:
            yield name, "capture", None, ""
        return

    def read(name):
        if name not in previous:
            return name, "added", None, ""
        if name not in current:
            return name, "missing", None, ""
        return name, *compare(before / name, after / name)

    # Decode in parallel, but number the pairs in filename order. Bound
    # completed crops as well as running jobs, even if every image changed.
    workers = 4
    with ThreadPoolExecutor(max_workers=workers) as pool:
        for start in range(0, len(names), workers * 2):
            yield from pool.map(read, names[start:start + workers * 2])


def save_pair(crops, output):
    width = max(64, crops[0].width)
    board = Image.new("RGB", (2 * width + 12, crops[0].height + 24), "#333333")
    draw = ImageDraw.Draw(board)
    for offset, title, crop in zip((4, width + 8), ("Before", "After"), crops):
        draw.text((offset, 4), title, fill="white")
        board.paste(crop, (offset, 20), crop)
    board.save(output)


def sheets(entries, out, columns, *, changes=False):
    """Keep only one sheet and one source image in memory at a time."""
    cells = columns * (6 if changes else columns + 1)
    width = 1620 // columns
    preview_height = width // 3 if changes else width * 2 // 3
    prefix = "changes" if changes else "sheet"
    for start in range(0, len(entries), cells):
        page = entries[start:start + cells]
        count = (len(page) + columns - 1) // columns
        filename = f"{prefix}-{start // cells + 1:03}.png"
        labels = []
        for path, row in page:
            if changes:
                label = f"{path.stem}  {row['capture']}"
            else:
                row["view"] = filename
                label = path.stem if row["status"] == "capture" else f"{row['status']} {path.stem}"
            lines = fill(label, (width - 8) // 7, break_on_hyphens=False)
            labels.append((path, lines, 16 * (1 + lines.count("\n")) if changes else 44))

        height = preview_height + max(offset for _, _, offset in labels) + (12 if changes else 4)
        board = Image.new("RGB", (min(columns, len(page)) * width, count * height), "#333333")
        draw = ImageDraw.Draw(board)
        y = bottom = 0
        for i, (path, lines, offset) in enumerate(labels):
            x = i % columns * width
            if x == 0:
                y = bottom
            draw.multiline_text((x + 4, y + 2), lines, fill="white", spacing=1)
            with Image.open(path) as image:
                image.thumbnail((width - 8, preview_height))
                top = y + offset
                board.paste(image, (x + (width - image.width) // 2, top))
                bottom = max(bottom, top + image.height + 12) if changes else y + height
        if changes:
            board = board.crop((0, 0, board.width, bottom))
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
    compared = comparisons(before, after, sorted(names), previous, current)
    for name, status, crops, details in compared:
        row = dict(status=status, capture=name, view="", details=details,
                   test=(current.get(name) or previous.get(name) or {}).get("test"))
        rows.append(row)
        if crops:
            # Group both RGBA crops before compositing them onto the opaque board.
            key = tuple(crop_key(crop) for crop in crops)
            if key not in pairs:
                pair = out / f"pair-{len(pairs) + 1:04}.png"
                save_pair(crops, pair)
                pairs[key] = (pair, row)
            row["view"] = pairs[key][0].name
        elif status != "unchanged":
            folder = before if status == "missing" else after
            previews.append((folder / name, row))

    sheets(previews, out, columns)
    if len(pairs) > 1:
        sheets(list(pairs.values()), out, 2, changes=True)
        print(f"Distinct changes on {out}/changes-*.png")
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
