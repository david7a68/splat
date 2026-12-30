#!/usr/bin/env python3
"""Make labeled sheets or single files of GPUI captures, or compare two runs by decoded pixels.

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
    raise SystemExit("GPUI capture review needs Pillow: run it with devenv shell -- python3.") from None

STATUSES = ("added", "changed", "resized", "unchanged", "missing")
BACKGROUND = "#333333"
# An image viewer shrinks a larger image anyway, and it costs memory.
LIMIT = 8192


def fits(size, what, advice="a smaller --box or --scale"):
    """Refuse an image, a pair or a sheet before it is made."""
    if max(size) > LIMIT:
        raise ValueError(f"{what} would be {size[0]}x{size[1]} px, over {LIMIT}: use {advice}")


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


class View:
    """The part of each capture to show (a box, clamped to the image) and its scale."""

    def __init__(self, box=None, scale=None):
        self.box, self.scale = box, scale
        # Either one keeps each image at its own size on a sheet, in place of a thumbnail.
        self.fixed = box is not None or scale is not None

    def check(self, path, name):
        if self.box is not None:
            with Image.open(path) as image:
                self.area(image.size, name)

    def area(self, size, name):
        width, height = size
        if self.box is None:
            return 0, 0, width, height
        x, y, w, h = self.box
        area = min(x, width), min(y, height), min(x + w, width), min(y + h, height)
        if area[0] == area[2] or area[1] == area[3]:
            raise ValueError(f"--box {x},{y},{w},{h} is outside {name} ({width}x{height})")
        return area

    def scaled(self, size):
        if self.scale is None:
            return size
        size = tuple(max(1, round(n * self.scale)) for n in size)
        fits(size, "an image")
        return size

    def size(self, size, name):
        left, top, right, bottom = self.area(size, name)
        return self.scaled((right - left, bottom - top))

    def zoom(self, image):
        size = self.scaled(image.size)
        if size == image.size:
            return image
        # Enlarged pixels stay whole, so an edge looks as it was drawn.
        return image.resize(size, Image.Resampling.NEAREST if self.scale > 1 else Image.Resampling.LANCZOS)

    def apply(self, image, name):
        if self.box is not None:
            image = image.crop(self.area(image.size, name))
        return self.zoom(image)


def flat(image):
    """The image as it looks on the sheet background, without alpha."""
    if image.mode == "RGB":
        return image
    rgba = image.convert("RGBA")
    board = Image.new("RGB", image.size, BACKGROUND)
    board.paste(rgba, mask=rgba)
    return board


def save(image, path):
    if path.suffix == ".jpg":
        flat(image).save(path, quality=85)
    else:
        image.save(path)


def crop_key(crop):
    return crop.mode, crop.size, sha256(crop.tobytes()).digest()


def layout_report(folder, records, out, suffix):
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
                        seen[key] = f"clip-{len(seen) + 1:04}{suffix}"
                        save(crop, out / seen[key])
                    writer.writerow((seen[key], name, record["test"], item["kind"], item["name"],
                                     edges, item["bounds"], item["room"]))
    print(f"{len(seen)} distinct possible clipping regions in {len(records)} captures")
    print(out / "layout.tsv")


def compare(before, after, view, name):
    with Image.open(before) as old, Image.open(after) as new:
        if old.size != new.size:
            return "resized", None, f"{old.width}x{old.height} -> {new.width}x{new.height}"
        if before.stat().st_size == after.stat().st_size and before.read_bytes() == after.read_bytes():
            # Decode once so identical truncated PNGs still fail review.
            new.load()
            return "unchanged", None, ""
        # With a box only the box counts, and the details keep window coordinates.
        area = view.area(old.size, name)
        left, right = ((image.crop(area) if view.box else image).convert("RGBA") for image in (old, new))
    delta = ImageChops.difference(left, right)
    # RGBA.getbbox() checks only alpha by default, even for opaque screenshots.
    box = reduce(ImageChops.lighter, delta.split()).getbbox()
    if box is None:
        return "unchanged", None, ""

    x, y, end_x, end_y = box
    details = f"x={x + area[0]} y={y + area[1]} w={end_x - x} h={end_y - y}"
    if view.box:
        crops = [left, right]
    else:
        context = (max(0, x - 48), max(0, y - 48),
                   min(left.width, end_x + 48), min(left.height, end_y + 48))
        crops = [left.crop(context), right.crop(context)]
    fits(pair_size(*view.scaled(crops[0].size)), "a pair")
    return "changed", [view.zoom(crop) for crop in crops], details


def comparisons(before, after, names, previous, current, view):
    def read(name):
        # Every capture must hold the box, whatever its result.
        for folder, run in ((before, previous), (after, current)):
            if folder is not None and name in run:
                view.check(folder / name, name)
        if before is None:
            return name, "capture", None, ""
        if name not in previous:
            return name, "added", None, ""
        if name not in current:
            return name, "missing", None, ""
        return name, *compare(before / name, after / name, view, name)

    # Decode in parallel, but number the pairs in filename order. Bound
    # completed crops as well as running jobs, even if every image changed.
    workers = 4
    with ThreadPoolExecutor(max_workers=workers) as pool:
        for start in range(0, len(names), workers * 2):
            yield from pool.map(read, names[start:start + workers * 2])


def pair_size(width, height):
    return 2 * max(64, width) + 12, height + 24


def save_pair(crops, output):
    width = max(64, crops[0].width)
    board = Image.new("RGB", pair_size(*crops[0].size), BACKGROUND)
    draw = ImageDraw.Draw(board)
    for offset, title, crop in zip((4, width + 8), ("Before", "After"), crops):
        draw.text((offset, 4), title, fill="white")
        board.paste(flat(crop), (offset, 20))
    save(board, output)


def sheets(entries, out, columns, view, suffix, *, changes=False):
    """Keep only one sheet and one source image in memory at a time."""
    cells = columns * (6 if changes else columns + 1)
    prefix = "changes" if changes else "sheet"
    for start in range(0, len(entries), cells):
        page = entries[start:start + cells]
        if view.fixed:
            # Each cell fits the largest image of the sheet. The sizes need only the headers.
            sizes = []
            for path, row in page:
                with Image.open(path) as image:
                    sizes.append(view.size(image.size, row["capture"]))
            width = max(200, 8 + max(w for w, _ in sizes))
            preview_height = max(h for _, h in sizes)
        else:
            width = 1620 // columns
            preview_height = width // 3 if changes else width * 2 // 3
        count = (len(page) + columns - 1) // columns
        filename = f"{prefix}-{start // cells + 1:03}{suffix}"
        labels = []
        for path, row in page:
            if changes:
                label = f"{path.stem}  {row['capture']}"
            else:
                row["view"] = filename
                label = path.stem if row["status"] == "capture" else f"{row['status']} {path.stem}"
            lines = fill(label, (width - 8) // 7, break_on_hyphens=False)
            offset = 16 * (1 + lines.count("\n")) if changes or view.fixed else 44
            labels.append((path, row, lines, offset))

        height = preview_height + max(offset for *_, offset in labels) + (12 if changes else 4)
        size = (min(columns, len(page)) * width, count * height)
        fits(size, "a sheet", "fewer --columns, a smaller --box or --scale, or --separate")
        board = Image.new("RGB", size, BACKGROUND)
        draw = ImageDraw.Draw(board)
        y = bottom = 0
        for i, (path, row, lines, offset) in enumerate(labels):
            x = i % columns * width
            if x == 0:
                y = bottom
            draw.multiline_text((x + 4, y + 2), lines, fill="white", spacing=1)
            with Image.open(path) as image:
                if view.fixed:
                    image = view.apply(image, row["capture"])
                else:
                    image.thumbnail((width - 8, preview_height))
                top = y + offset
                # A transparent pixel shows the background, as on a pair, not its colour.
                board.paste(flat(image), (x + (width - image.width) // 2, top))
                bottom = max(bottom, top + image.height + 12) if changes else y + height
        if changes:
            board = board.crop((0, 0, board.width, bottom))
        save(board, out / filename)


def modules(compared, previous, current, out, against):
    """One row per test module, to choose what to open first."""
    statuses = STATUSES if against else ("capture",)
    counts, total = {}, Counter()
    for name, status, _, _ in compared:
        test = (current.get(name) or previous.get(name) or {}).get("test")
        # A folder without captures.jsonl still starts each name with its scenario.
        module = test.rsplit("::", 1)[0] if test else name.split("__", 1)[0]
        counts.setdefault(module, Counter())[status] += 1
        total[status] += 1
    header = ("module", *statuses) if against else ("module", "captures")
    table = [header] + [(module, *(counts[module][s] for s in statuses)) for module in sorted(counts)]
    with (out / "list.tsv").open("w", encoding="utf-8", newline="") as file:
        csv.writer(file, delimiter="\t").writerows(table)
    widths = [max(len(str(row[i])) for row in table) for i in range(len(header))]
    for row in table:
        print("  ".join([str(row[0]).ljust(widths[0])] +
                        [str(cell).rjust(width) for cell, width in zip(row[1:], widths[1:])]))
    print(", ".join(f"{n} {key}" for key, n in sorted(total.items())))
    print(out / "list.tsv")


def review(after, out, before=None, filters=(), layout_only=False, columns=6, view=None,
           jpeg=False, separate=False, listing=False):
    view = view or View()
    suffix = ".jpg" if jpeg else ".png"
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
    compared = comparisons(before, after, sorted(names), previous, current, view)
    if listing:
        modules(compared, previous, current, out, before is not None)
        return
    if (after / "captures.jsonl").exists():
        layout_report(after, {n: current[n] for n in names if n in current}, out, suffix)
    if layout_only:
        return
    rows, previews, pairs = [], [], {}
    for name, status, crops, details in compared:
        row = dict(status=status, capture=name, view="", details=details,
                   test=(current.get(name) or previous.get(name) or {}).get("test"))
        rows.append(row)
        if crops:
            # Group both RGBA crops before compositing them onto the opaque board.
            key = tuple(crop_key(crop) for crop in crops)
            if key not in pairs:
                pair = out / f"pair-{len(pairs) + 1:04}{suffix}"
                save_pair(crops, pair)
                pairs[key] = (pair, row)
            row["view"] = pairs[key][0].name
        elif status != "unchanged":
            folder = before if status == "missing" else after
            previews.append((folder / name, row))

    if separate:
        # A capture of any name cannot replace a pair, a clip or a report.
        singles = out / "captures"
        singles.mkdir()
        for path, row in previews:
            single = singles / (path.stem + suffix)
            with Image.open(path) as image:
                save(view.apply(image, row["capture"]), single)
            row["view"] = single.relative_to(out).as_posix()
        for name in dict.fromkeys(row["view"] for row in rows if row["view"]):
            print(out / name)
    else:
        sheets(previews, out, columns, view, suffix)
        if len(pairs) > 1:
            # Pairs already have their box and scale.
            sheets(list(pairs.values()), out, 2, View(scale=1.0 if view.fixed else None), suffix,
                   changes=True)
            print(f"Distinct changes on {out}/changes-*{suffix}")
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
    return rows


def parse_box(text):
    try:
        box = tuple(int(n) for n in text.split(","))
    except ValueError:
        box = ()
    if len(box) != 4 or min(box[:2]) < 0 or min(box[2:]) < 1:
        raise argparse.ArgumentTypeError(f"{text!r} is not X,Y,W,H in pixels, with W and H above 0")
    return box


def parse_scale(text):
    try:
        factor = float(text)
    except ValueError:
        factor = 0
    if not 0.25 <= factor <= 4:
        raise argparse.ArgumentTypeError(f"{text!r} is not a factor from 0.25 to 4")
    return factor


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
    parser.add_argument("--box", type=parse_box, metavar="X,Y,W,H",
                        help="show only this rectangle of each capture at its own size; with --before, "
                             "compare only it")
    parser.add_argument("--scale", type=parse_scale, metavar="F",
                        help="scale each image or crop by F, from 0.25 to 4")
    parser.add_argument("--jpeg", action="store_true", help="write JPEG images, smaller for an image viewer")
    parser.add_argument("--separate", action="store_true",
                        help="write one image per capture in place of sheets, and print each path")
    parser.add_argument("--list", action="store_true",
                        help="only count captures per test module, and write list.tsv")
    args = parser.parse_args()
    for only, unused in (("layout_only", ("box", "scale", "separate", "list")),
                         ("list", ("scale", "jpeg", "separate"))):
        for name in unused:
            if getattr(args, only) and getattr(args, name) not in (None, False):
                parser.error(f"--{name} has no effect with --{only.replace('_', '-')}")
    try:
        review(args.after, args.out, args.before, args.filter, args.layout_only, args.columns,
               View(args.box, args.scale), args.jpeg, args.separate, args.list)
    except (OSError, ValueError, KeyError, TypeError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
