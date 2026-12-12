import csv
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
        with (self.out / "report.tsv").open() as report:
            return {row["capture"]: row for row in csv.DictReader(report, delimiter="\t")}

    def test_compares_decoded_pixels_and_keeps_both_views(self):
        old = Image.new("RGBA", (250, 200), "white")
        for name in ("rgb", "alpha", "same", "missing", "size"):
            old.save(self.before / f"{name}.png")
        old.convert("RGB").save(self.after / "same.png", compress_level=0)
        old.save(self.after / "added.png")
        old.resize((200, 200)).save(self.after / "size.png")
        for name, color in [("rgb", (255, 0, 0, 255)), ("alpha", (255, 255, 255, 0))]:
            new = old.copy()
            new.putpixel((120, 100), color)
            new.save(self.after / f"{name}.png")

        rows = self.review("--before", self.before)
        self.assertEqual({key: row["status"] for key, row in rows.items()}, {
            "rgb.png": "changed", "alpha.png": "changed", "same.png": "unchanged",
            "added.png": "added", "missing.png": "missing", "size.png": "resized",
        })
        self.assertEqual(rows["size.png"]["details"], "250x200 -> 200x200")
        self.assertEqual(rows["alpha.png"]["details"], "x=120 y=100 w=1 h=1")
        with Image.open(self.out / rows["rgb.png"]["view"]) as pair:
            self.assertLess(pair.width, old.width * 2)
            self.assertLess(pair.height, old.height)
            self.assertEqual(pair.getpixel((4 + 48, 20 + 48)), (255, 255, 255))
            self.assertEqual(pair.getpixel((8 + 97 + 48, 20 + 48)), (255, 0, 0))
        for name in ("added", "missing", "size"):
            self.assertTrue((self.out / rows[f"{name}.png"]["view"]).is_file())

    def test_filter_needs_captures_and_output_must_be_fresh(self):
        for name in ("world", "party"):
            Image.new("RGB", (50, 50), "red").save(self.after / f"{name}.png")
        self.assertIn("no PNG", self.review("--filter", "absent", success=False))
        rows = self.review("--filter", "world")
        self.assertEqual(set(rows), {"world.png"})
        sheet = self.out / rows["world.png"]["view"]
        original = sheet.read_bytes()
        self.review(success=False)
        self.assertEqual(sheet.read_bytes(), original)


if __name__ == "__main__":
    unittest.main()
