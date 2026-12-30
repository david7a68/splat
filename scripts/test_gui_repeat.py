from pathlib import Path
import json
import tempfile
import unittest
from unittest.mock import patch

from PIL import Image

from gui_repeat import repeat


class Repeat(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name) / "gpui"
        self.folder.mkdir()
        self.manifest = self.folder / "captures.jsonl"

    def render(self, value, level):
        Image.new("RGBA", (4, 4), (10, 20, 30, value)).save(
            self.folder / "one.png", compress_level=level)
        self.manifest.write_text(json.dumps(dict(capture="one.png", test="gui::one")) + "\n")

    def test_fresh_images_and_exact_pixels(self):
        def run(args, *, check):
            self.assertEqual(args, ["gui-test", "one", "two"])
            self.assertTrue(check)
            self.assertFalse(self.manifest.exists())
            self.render(*next(images))

        with patch("gui_repeat.subprocess.run", run):
            images = iter([(255, 0), (255, 9)])
            repeat(self.folder, ["one", "two"])
            images = iter([(255, 0), (254, 0)])
            with self.assertRaisesRegex(ValueError, "1 GUI capture"):
                repeat(self.folder, ["one", "two"])
        self.assertTrue(self.manifest.exists())
        self.assertTrue(list(self.folder.parent.glob("repeat-*/review/pair-*.png")))

    def test_no_capture_cannot_reuse_a_previous_run(self):
        self.render(255, 0)
        with patch("gui_repeat.subprocess.run"), self.assertRaisesRegex(ValueError, "captures.jsonl"):
            repeat(self.folder, ["no-match"])


if __name__ == "__main__":
    unittest.main()
