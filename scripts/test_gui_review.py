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
        report = "layout.tsv" if "--layout-only" in args else "report.tsv"
        with (self.out / report).open() as report:
            return {row["capture"]: row for row in csv.DictReader(report, delimiter="\t")}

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

    def test_clips_use_the_current_run_and_keep_every_location(self):
        for name in ("one", "two", "stale"):
            Image.new("RGB", (260, 220), "red").save(self.after / f"{name}.png")
        self.assertIn("captures.jsonl", self.review("--layout-only", success=False))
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
        self.out = self.out.parent / "compared"
        (self.before / "one.png").write_bytes((self.after / "one.png").read_bytes())
        compared = self.review("--before", self.before, "--filter", "gui::pages::example")
        self.assertEqual(compared["one.png"]["status"], "unchanged")


if __name__ == "__main__":
    unittest.main()
