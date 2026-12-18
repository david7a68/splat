import csv
from hashlib import sha256
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

try:
    from PIL import Image
except ModuleNotFoundError:
    Image = None


@unittest.skipIf(Image is None, "capture review alone needs Pillow")
class CaptureReview(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name)
        self.before, self.after, self.out = root / "before", root / "after", root / "review"
        self.before.mkdir()
        self.after.mkdir()

    def review(self, *args, success=True):
        script = Path(__file__).with_name("gui_review.py")
        result = subprocess.run([sys.executable, script, self.after, "--out", self.out, *args],
                                capture_output=True, text=True)
        if not success:
            self.assertNotEqual(result.returncode, 0)
            return result.stderr
        self.assertEqual(result.returncode, 0, result.stderr)
        self.summary = result.stdout
        report = "layout.tsv" if "--layout-only" in args else "list.tsv" if "--list" in args else "report.tsv"
        key = "module" if report == "list.tsv" else "capture"
        with (self.out / report).open() as report:
            return {row[key]: row for row in csv.DictReader(report, delimiter="\t")}

    def written(self):
        return [Path(line) for line in self.summary.splitlines() if line.endswith((".png", ".jpg"))]

    def test_compares_decoded_pixels_and_keeps_both_views(self):
        old = Image.new("RGBA", (250, 200), "white")
        for name in ("rgb", "shifted", "alpha", "faded", "opaque", "same", "missing", "size"):
            old.save(self.before / f"{name}.png")
        old.convert("RGB").save(self.after / "same.png", compress_level=0)
        old.save(self.after / "added.png")
        old.resize((200, 200)).save(self.after / "size.png")
        # Same red pixel after the edit, but one changed from green instead of white.
        green = old.copy()
        green.putpixel((120, 100), (0, 255, 0, 255))
        green.save(self.before / "green.png")
        red = (255, 0, 0, 255)
        # The opaque and transparent changes look alike on the preview background.
        changes = {"rgb": red, "shifted": red, "green": red, "opaque": (51, 51, 51, 255),
                   "alpha": (255, 255, 255, 0), "faded": (255, 255, 255, 128)}
        for name, color in changes.items():
            new = old.copy()
            new.putpixel((80 if name == "shifted" else 120, 100), color)
            new.save(self.after / f"{name}.png")
        (self.after / "captures.jsonl").write_text("".join(
            json.dumps(dict(capture=p.name, test=f"gui::{p.stem}")) + "\n"
            for p in self.after.glob("*.png")
        ))

        rows = self.review("--before", self.before)
        self.assertEqual({key: row["status"] for key, row in rows.items()}, {
            "rgb.png": "changed", "alpha.png": "changed", "same.png": "unchanged",
            "shifted.png": "changed", "green.png": "changed", "opaque.png": "changed",
            "faded.png": "changed",
            "added.png": "added", "missing.png": "missing", "size.png": "resized",
        })
        self.assertEqual(rows["shifted.png"]["view"], rows["rgb.png"]["view"])
        self.assertEqual(rows["shifted.png"]["test"], "gui::shifted")
        self.assertEqual(rows["rgb.png"]["test"], "gui::rgb")
        self.assertEqual(rows["shifted.png"]["details"], "x=80 y=100 w=1 h=1")
        self.assertEqual(rows["rgb.png"]["details"], "x=120 y=100 w=1 h=1")
        views = {rows[f"{name}.png"]["view"] for name in changes}
        self.assertEqual(len(views), 5)
        self.assertEqual(views, {p.name for p in self.out.glob("pair-*.png")})
        self.assertIn("5 distinct before/after pairs in 6 changed captures", self.summary)
        # The overview follows the first occurrence of each pair in filename order.
        with Image.open(self.out / "changes-001.png") as sheet:
            cell_width, cell_height = sheet.width // 2, sheet.height // 3
            for i, name in enumerate(("alpha", "faded", "green", "opaque", "rgb")):
                view = rows[f"{name}.png"]["view"]
                self.assertEqual(view, f"pair-{i + 1:04}.png")
                with Image.open(self.out / view) as pair:
                    x = i % 2 * cell_width + (cell_width - pair.width) // 2
                    y = i // 2 * cell_height + 16
                    preview = sheet.crop((x, y, x + pair.width, y + pair.height))
                    self.assertEqual(preview.tobytes(), pair.tobytes())
            last = sheet.crop((cell_width, 2 * cell_height, sheet.width, sheet.height))
            self.assertTrue(all(low == high for low, high in last.getextrema()))
        self.assertEqual(rows["size.png"]["details"], "250x200 -> 200x200")
        self.assertEqual(rows["alpha.png"]["details"], "x=120 y=100 w=1 h=1")
        with Image.open(self.out / rows["rgb.png"]["view"]) as pair:
            self.assertLess(pair.width, old.width * 2)
            self.assertLess(pair.height, old.height)
            self.assertEqual(pair.getpixel((4 + 48, 20 + 48)), (255, 255, 255))
            self.assertEqual(pair.getpixel((8 + 97 + 48, 20 + 48)), (255, 0, 0))
        for name in ("added", "missing", "size"):
            self.assertTrue((self.out / rows[f"{name}.png"]["view"]).is_file())

        # With a box only the box counts, and each pair shows all of it from both runs.
        # A capture named like a generated file keeps its own file.
        old.save(self.after / "pair-0001.png")
        with (self.after / "captures.jsonl").open("a") as manifest:
            manifest.write(json.dumps(dict(capture="pair-0001.png", test="gui::named")) + "\n")
        self.out = self.out.parent / "boxed"
        rows = self.review("--before", self.before, "--box", "100,10,140,180", "--scale", "2", "--separate")
        self.assertEqual(rows["shifted.png"]["status"], "unchanged")
        self.assertEqual(rows["rgb.png"]["details"], "x=120 y=100 w=1 h=1")
        with Image.open(self.out / "pair-0001.png") as pair:
            self.assertEqual(pair.size, (2 * 280 + 12, 360 + 24))
        with Image.open(self.out / "captures/pair-0001.png") as single:
            self.assertEqual(single.size, (280, 360))
        self.assertFalse(list(self.out.glob("*-001.png")))
        self.assertEqual(self.written(), [self.out / name for name in (
            "captures/added.png", "pair-0001.png", "pair-0002.png", "pair-0003.png", "captures/missing.png",
            "pair-0004.png", "captures/pair-0001.png", "pair-0005.png", "captures/size.png")])
        with Image.open(self.out / "captures/missing.png") as single:
            self.assertEqual(single.size, (280, 360))
        with Image.open(self.out / rows["rgb.png"]["view"]) as pair:
            self.assertEqual(pair.size, (2 * 280 + 12, 360 + 24))
            # The red pixel at 20,90 in the box covers 2 x 2 pixels, only after the edit.
            self.assertEqual(pair.getpixel((4 + 40, 20 + 180)), (255, 255, 255))
            self.assertEqual(pair.getpixel((288 + 40, 20 + 180)), (255, 0, 0))
            self.assertEqual(pair.getpixel((288 + 41, 20 + 181)), (255, 0, 0))

        # Matching bytes still need to decode successfully.
        self.out = self.out.parent / "truncated"
        data = (self.before / "same.png").read_bytes()
        for folder in (self.before, self.after):
            (folder / "same.png").write_bytes(data[:len(data) // 2])
        self.review("--before", self.before, "--filter", "same", success=False)

    def test_filter_needs_captures_and_output_must_be_fresh(self):
        for name in ("world", "party", "run"):
            Image.new("RGB", (960, 640), "red").save(self.after / f"{name}.png")
        self.assertIn("no PNG", self.review("--filter", "world", "--filter", "absent", success=False))
        rows = self.review("--filter", "world", "--filter", "party", "--columns", "2")
        self.assertEqual(set(rows), {"world.png", "party.png"})
        sheet = self.out / rows["world.png"]["view"]
        with Image.open(sheet) as image:
            self.assertEqual(image.width, 1620)
        self.assertEqual((self.out / "captures.sha256").read_text().splitlines(), [
            f"{sha256(path.read_bytes()).hexdigest()}  {path}"
            for path in (self.after / "party.png", self.after / "world.png")
        ])
        original = sheet.read_bytes()
        self.review(success=False)
        self.assertEqual(sheet.read_bytes(), original)
        self.out = self.out.parent / "large"
        self.assertIn("a sheet would be 11544x", self.review("--scale", "4", "--columns", "3", success=False))
        # A sheet, a pair or an image over the limit stops before it is made. These are small.
        for name in ("tall-one", "tall-two"):
            Image.new("RGB", (10, 1100), "white").save(self.after / f"{name}.png")
        self.out = self.out.parent / "tall"
        self.assertIn("a sheet would be 200x8840 px",
                      self.review("--filter", "tall", "--scale", "4", "--columns", "1", success=False))
        band = Image.new("RGB", (1100, 10), "white")
        band.save(self.before / "band.png")
        for x in (0, 1099):
            band.putpixel((x, 0), (255, 0, 0))
        band.save(self.after / "band.png")
        self.out = self.out.parent / "band"
        self.assertIn("a pair would be 8812x64 px",
                      self.review("--before", self.before, "--filter", "band", "--scale", "4", success=False))
        Image.new("RGB", (2100, 10), "white").save(self.after / "strip.png")
        self.out = self.out.parent / "strip"
        self.assertIn("an image would be 8400x40 px",
                      self.review("--filter", "strip", "--scale", "4", "--separate", success=False))

    def test_clips_use_the_current_run_and_keep_every_location(self):
        for name in ("one", "two", "stale"):
            Image.new("RGB", (260, 220), "red").save(self.after / f"{name}.png")
        self.assertIn("captures.jsonl", self.review("--layout-only", success=False))
        self.assertIn("--box has no effect with --layout-only",
                      self.review("--layout-only", "--box", "0,0,9,9", success=False))
        manifest = self.after / "captures.jsonl"
        def record(name):
            return json.dumps(dict(capture=name, test="gui::pages::example", findings=[
                dict(kind="label", name="Move", bounds=[60, 60, 185, 90], room=[0, 0, 160, 210])
            ])) + "\n"
        manifest.write_text(record("one.png") * 2)
        self.assertIn("duplicate", self.review(success=False))
        manifest.write_text(record("missing.png"))
        self.assertIn("missing capture", self.review(success=False))
        manifest.write_text(record("one.png") + record("two.png"))
        self.assertIn("no PNG", self.review("--filter", "stale", success=False))
        rows = self.review("--layout-only", "--filter", "gui::pages::example")
        self.assertEqual(set(rows), {"one.png", "two.png"})
        self.assertEqual(rows["one.png"]["outside_px"], "right 25.0")
        self.assertEqual(rows["one.png"]["view"], rows["two.png"]["view"])
        with Image.open(self.out / rows["one.png"]["view"]) as crop:
            self.assertEqual(crop.size, (205, 110))
        self.assertFalse(list(self.out.glob("sheet-*.png")))
        self.out = self.out.parent / "jpeg"
        rows = self.review("--layout-only", "--jpeg", "--filter", "gui::pages::example")
        self.assertEqual(rows["one.png"]["view"], "clip-0001.jpg")
        self.out = self.out.parent / "compared"
        (self.before / "one.png").write_bytes((self.after / "one.png").read_bytes())
        compared = self.review("--before", self.before, "--filter", "gui::pages::example")
        self.assertEqual(compared["one.png"]["status"], "unchanged")

    def test_box_and_scale_cut_each_capture_for_a_sheet_or_a_file(self):
        image = Image.new("RGBA", (200, 100), "white")
        image.paste((0, 0, 255, 255), (160, 50, 170, 60))
        image.paste((0, 255, 0, 255), (20, 20, 30, 30))
        wide = "plan__layout__200x100.png"
        image.save(self.after / wide)
        image.crop((0, 0, 120, 100)).save(self.after / "plan__layout__120x100.png")

        # The box stops at the edge of the image.
        rows = self.review("--filter", "200x100", "--box", "150,40,100,30", "--separate")
        self.assertEqual(rows[wide]["view"], f"captures/{wide}")
        self.assertEqual(self.written(), [self.out / "captures" / wide])
        with Image.open(self.out / "captures" / wide) as crop:
            self.assertEqual(crop.size, (50, 30))
            self.assertEqual(crop.tobytes(), image.crop((150, 40, 200, 70)).tobytes())
        self.out = self.out.parent / "enlarged"
        self.review("--filter", "200x100", "--box", "150,40,100,30", "--scale", "2", "--separate")
        with Image.open(self.out / "captures" / wide) as crop:
            self.assertEqual(crop.size, (100, 60))
            whole = image.crop((150, 40, 200, 70)).resize((100, 60), Image.Resampling.NEAREST)
            self.assertEqual(crop.tobytes(), whole.tobytes())
        self.out = self.out.parent / "outside"
        self.assertIn("150,40,100,30 is outside plan__layout__120x100.png",
                      self.review("--box", "150,40,100,30", success=False))

        # A sheet keeps the scaled size, larger here than its thumbnail would be, and the box.
        def colors(*args):
            self.out = self.out.parent / f"sheet-{len(args)}"
            rows = self.review("--filter", "200x100", *args)
            with Image.open(self.out / rows[wide]["view"]) as sheet:
                found = {color: n for n, color in sheet.getcolors(sheet.width * sheet.height)}
            return found.get((0, 0, 255), 0), found.get((0, 255, 0), 0)
        self.assertEqual(colors("--scale", "2"), (400, 400))
        self.assertEqual(colors("--box", "150,40,100,30", "--scale", "2"), (400, 0))

        # JPEG has no alpha, so a capture with alpha needs a background.
        self.out = self.out.parent / "small"
        self.review("--filter", "200x100", "--scale", "0.25", "--separate", "--jpeg")
        self.assertEqual(self.written(), [self.out / "captures/plan__layout__200x100.jpg"])
        with Image.open(self.written()[0]) as small:
            self.assertEqual((small.format, small.size), ("JPEG", (50, 25)))
        # On a sheet too a transparent pixel shows the background, not its colour.
        clear = "clear__layout__40x30.png"
        Image.new("RGBA", (40, 30), (255, 0, 0, 0)).save(self.after / clear)
        def reds(*args):
            self.out = self.out.parent / f"clear-{len(args)}"
            rows = self.review("--filter", "clear", *args)
            with Image.open(self.out / rows[clear]["view"]) as sheet:
                found = sheet.getcolors(sheet.width * sheet.height)
            return sum(n for n, (r, g, _) in found if r > 128 and g < 64)
        self.assertEqual(reds("--jpeg"), 0)
        self.assertEqual(reds(), 0)
        self.out = self.out.parent / "jpeg"
        rows = self.review("--jpeg")
        self.assertEqual({row["view"] for row in rows.values()}, {"sheet-001.jpg"})
        with Image.open(self.out / "sheet-001.jpg") as sheet:
            self.assertEqual(sheet.format, "JPEG")

        for i, value in enumerate((("--box", "1,2,3"), ("--box", "0,0,0,5"), ("--scale", "5"))):
            self.out = self.out.parent / f"refused-{i}"
            self.assertIn("is not", self.review(*value, success=False))

    def test_list_counts_each_test_module_by_decoded_pixels(self):
        white = Image.new("RGB", (40, 30), "white")
        for name in ("world__one", "world__two", "world__wide", "run__same", "gone__old"):
            white.save(self.before / f"{name}__40x30.png")
        white.save(self.after / "world__one__40x30.png")
        white.resize((50, 30)).save(self.after / "world__wide__40x30.png")
        # Other bytes, same pixels.
        white.convert("RGBA").save(self.after / "run__same__40x30.png", compress_level=0)
        white.save(self.after / "run__new__40x30.png")
        red = white.copy()
        red.putpixel((5, 5), (255, 0, 0))
        red.save(self.after / "world__two__40x30.png")
        (self.after / "captures.jsonl").write_text("".join(
            json.dumps(dict(capture=p.name, test=f"gui::pages::{p.stem.split('__')[0]}::tests::t")) + "\n"
            for p in self.after.glob("*.png")
        ))

        rows = self.review("--before", self.before, "--list")
        counts = {module: [int(row[s]) for s in ("added", "changed", "resized", "unchanged", "missing")]
                  for module, row in rows.items()}
        # The manifest gives each module. Without one, a missing capture keeps its scenario.
        self.assertEqual(counts, {
            "gui::pages::run::tests": [1, 0, 0, 1, 0],
            "gui::pages::world::tests": [0, 1, 1, 1, 0],
            "gone": [0, 0, 0, 0, 1],
        })
        with (self.out / "list.tsv").open() as file:
            table = [row for row in csv.reader(file, delimiter="\t")]
        self.assertEqual({p.name for p in self.out.iterdir()}, {"list.tsv"})
        self.assertEqual([line.split() for line in self.summary.splitlines()[:len(table)]], table)

        # Each capture must hold the box, whatever its result. Here only one side of the
        # resized capture is too narrow.
        def outside(case, *args):
            self.out = self.out.parent / f"outside-{case}-{len(args)}"
            return self.review("--before", self.before, "--filter", case, "--box", "45,0,5,5", *args,
                               success=False)
        self.assertIn("is outside world__one__40x30.png", outside("world__one"))
        self.assertIn("is outside world__wide__40x30.png", outside("world__wide", "--list"))
        self.assertIn("is outside gone__old__40x30.png", outside("gone__old", "--list"))
        self.assertIn("is outside run__new__40x30.png", outside("run__new", "--list"))

        self.out = self.out.parent / "counted"
        rows = self.review("--list")
        self.assertEqual({module: row["captures"] for module, row in rows.items()},
                         {"gui::pages::run::tests": "2", "gui::pages::world::tests": "3"})
        self.out = self.out.parent / "refused"
        self.assertIn("--separate has no effect with --list", self.review("--list", "--separate", success=False))


if __name__ == "__main__":
    unittest.main()
