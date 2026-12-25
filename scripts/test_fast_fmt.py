"""Check scripts/fast_fmt.py against Cargo's own formatter on a small workspace."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

SCRIPT = Path(__file__).with_name("fast_fmt.py")
MANIFEST = '[package]\nname = "NAME"\nversion = "0.1.0"\nedition = "2024"\n'


class FastFmt(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.env = {key: value for key, value in os.environ.items() if not key.startswith("OFFLOAD_")}
        self.put("Cargo.toml", '[workspace]\nmembers = ["inner"]\n' + MANIFEST.replace("NAME", "outer"))
        self.put("inner/Cargo.toml", MANIFEST.replace("NAME", "inner"))
        self.put("src/lib.rs", "pub mod deep;\n")
        self.put("src/deep.rs", "pub fn deep() {}\n")
        self.put("inner/src/lib.rs", "pub fn inner() {}\n")
        (self.root / ".devenv").mkdir()
        (self.root / "scripts").mkdir()
        shutil.copy(SCRIPT, self.root / "scripts")
        self.put(".gitignore", "/.devenv/\n/target/\n")
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)

    def put(self, name, text):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)

    def texts(self):
        return {str(path.relative_to(self.root)): path.read_text() for path in self.root.rglob("*.rs")}

    def fast(self, *args):
        return subprocess.run(["python3", self.root / "scripts/fast_fmt.py", *args], cwd=self.root,
                              env=self.env, capture_output=True, text=True)

    def cargo(self, *args):
        # The full path passes by the wrapper of devenv.nix.
        cargo = Path(shutil.which("rustfmt")).with_name("cargo")
        return subprocess.run([cargo, "fmt", *args], cwd=self.root, env=self.env, capture_output=True, text=True)

    def test_agrees_with_cargo(self):
        self.assertEqual((self.fast("--check").returncode, self.cargo("--check").returncode), (0, 0))
        for name in ("src/deep.rs", "inner/src/lib.rs"):
            with self.subTest(name=name):
                good = (self.root / name).read_text()
                self.put(name, good + "fn  late( ){let x=vec![1,2];}\n")
                bad = self.texts()
                checked = self.fast("--check")
                self.assertEqual((checked.returncode, self.cargo("--check").returncode), (1, 1))
                self.assertIn(name, checked.stderr)
                self.assertEqual(self.texts(), bad, "--check changed a file")
                self.assertEqual(self.fast().returncode, 0)
                ours = self.texts()
                self.put(name, bad[name])
                self.cargo()
                self.assertEqual(ours, self.texts())
                self.assertEqual(self.fast("--check").returncode, 0)

    def test_a_file_that_needs_two_passes_is_not_recorded_after_one(self):
        self.put("src/deep.rs", "use crate::lookup::{ContentIndex,\n\n /* a\n   b */NoteFile, card::Destination};\n")
        self.assertEqual(self.fast().returncode, 0)
        once = self.texts()
        self.assertEqual((self.fast("--check").returncode, self.cargo("--check").returncode), (1, 1))
        self.assertEqual(self.fast().returncode, 0)
        self.assertNotEqual(self.texts(), once)
        self.assertEqual((self.fast("--check").returncode, self.cargo("--check").returncode), (0, 0))

    def test_a_syntax_error_names_the_file_and_keeps_it(self):
        self.put("src/deep.rs", "pub fn deep( {\n")
        for args in ((), ("--check",)):
            result = self.fast(*args)
            self.assertEqual(result.returncode, 1)
            self.assertIn("src/deep.rs:1", result.stderr)
        self.assertEqual((self.root / "src/deep.rs").read_text(), "pub fn deep( {\n")

    def test_the_record_ends_with_the_settings(self):
        self.put("src/deep.rs", "pub fn deep() {\n    let _x = 1;\n}\n")
        self.assertEqual(self.fast("--check").returncode, 0)
        self.assertEqual(self.fast("--check").returncode, 0)
        self.put("rustfmt.toml", "tab_spaces = 2\n")
        self.assertEqual((self.fast("--check").returncode, self.cargo("--check").returncode), (1, 1))


if __name__ == "__main__":
    unittest.main()
