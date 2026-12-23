"""Run the real mutation command against a small, dependency-free Cargo workspace."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from build_inputs import prepare

RED = Path(__file__).with_name("red_run.py").resolve()
SOURCE = """fn value() -> u8 { 1 }
#[test] fn intended() {
    if let Ok(path) = std::env::var("SPLAT_PROOF_TARGET") {
        let dir = std::path::Path::new(&path);
        if dir.ends_with("base") { std::fs::write(dir.join("base-only"), "").unwrap(); }
    }
    assert_eq!(value(), 1, "wrong value");
}
#[test] fn neighbour() { assert_ne!(value(), 3, "wrong value"); }
"""


class Proof(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.src = self.root / "src/lib.rs"
        self.src.parent.mkdir()
        self.src.write_text(SOURCE)
        (self.root / "Cargo.toml").write_text('[package]\nname="example"\nversion="1.0.0"\nedition="2024"\n')
        (self.root / ".gitignore").write_text("/target/\n/artifacts/\n")
        self.cmd("git", "init", "-q")
        self.cmd("cargo", "generate-lockfile")
        self.cmd("git", "add", ".")
        self.cmd("git", "-c", "user.name=Test", "-c", "user.email=test@example.org", "commit", "-qm", "clean")

    def cmd(self, *args, check=True, **kw):
        return subprocess.run(args, cwd=self.root, check=check, capture_output=True, text=True, **kw)

    def proof(self, value, *extra, name="intended", expect="wrong value", test_filter=""):
        self.src.write_text(SOURCE.replace("{ 1 }", "{ " + value + " }"))
        patch = self.root / "fault.diff"
        patch.write_text(self.cmd("git", "diff").stdout)
        self.src.write_text(SOURCE)
        return self.cmd(sys.executable, RED, "--patch", patch, "--test", name, "--expect", expect,
                        *extra, "--", "cargo", "test", "--locked", "--lib", test_filter,
                        env=dict(os.environ, CARGO_TARGET_DIR=str(self.root / "outside")), check=False)

    def test_isolated_builds(self):
        # Put a broken executable in the seed with newer timestamps than clean source.
        self.src.write_text(SOURCE.replace("{ 1 }", "{ 2 }"))
        self.cmd("cargo", "test", "--locked", "--lib", "--no-run")
        result = self.proof("2")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertFalse((self.root / "outside").exists(), "a redirected target escaped the proof")
        log = (self.root / "artifacts/screenshots/red-fault.log").read_text()
        self.assertEqual([line.split()[1] for line in log.splitlines() if line.startswith("PROOF ")],
                         ["base", "mutant", "restored"])
        self.assertEqual(len(set(line for line in log.splitlines() if line.startswith("EXECUTABLE "))), 2)

        # A change to a patched external dependency must start without any
        # copied outputs, even those outside the workspace.
        (self.root / "target/seed-marker").touch()
        (self.root / "nix").mkdir()
        patch = self.root / "nix/gpui.patch"
        patch.write_text("original")
        self.cmd("git", "add", "nix")
        self.cmd("git", "-c", "user.name=Test", "-c", "user.email=test@example.org", "commit", "-qm", "dependency")
        patch.write_text("changed")
        result = self.proof("2", "--keep")
        self.assertEqual(result.returncode, 0, result.stderr)
        target = self.root / "artifacts/screenshots/red/fault/target"
        markers = [path.relative_to(target).as_posix() for name in ("seed-marker", "base-only")
                   for path in target.glob("*/" + name)]
        self.assertEqual(markers, ["base/base-only"])

    def test_equal_size_edits_with_restored_times(self):
        listing = self.root / "files"
        listing.write_bytes(b"Cargo.toml\0Cargo.lock\0src/lib.rs\0")
        original = self.src.stat().st_mtime_ns

        def run(value, status):
            self.src.write_text(SOURCE.replace("{ 1 }", "{ " + value + " }"))
            os.utime(self.src, ns=(original, original))
            prepare(self.root, listing)
            result = self.cmd("cargo", "test", "--locked", "--lib", check=False)
            self.assertEqual(result.returncode, status, result.stderr)
            return result.stdout

        run("1", 0)
        self.assertIn("intended ... FAILED", run("2", 101))
        run("1", 0)
        # An older checkout can build without updating our record. Restoring
        # the verified bytes and mtime must still retire that executable.
        self.src.write_text(SOURCE.replace("{ 1 }", "{ 2 }"))
        self.cmd("cargo", "test", "--locked", "--lib", "--no-run")
        run("1", 0)
        self.assertIn("neighbour ... FAILED", run("3", 101))

    def test_deleted_files(self):
        """Only a file that no build reads can go without a rebuild."""
        self.src.write_text('''mod part;
#[test] fn notes() {
    include_str!("../read.txt");
    assert_eq!(env!("NOTES"), std::env::var("EXPECT").unwrap());
}
''')
        (self.root / "build.rs").write_text('''fn main() {
    println!("cargo:rerun-if-changed=notes");
    let notes = std::fs::read_dir("notes").unwrap().map(|note| {
        println!("cargo:rerun-if-changed={}", note.unwrap().path().display());
    });
    println!("cargo:rustc-env=NOTES={}", notes.count());
}
''')
        (self.root / "notes").mkdir()
        files = ["Cargo.toml", "Cargo.lock", "build.rs", "src/lib.rs", "src/part.rs",
                 "read.txt", "scratch.txt", "notes/a.md", "notes/b.md"]
        for name in files:
            (self.root / name).touch()

        def run(notes, status=0, delete=None):
            if delete:
                files.remove(delete)
                path = self.root / delete
                folder = path.parent.stat()
                path.unlink()
                # `rsync -a --delete` restores a folder with its old time.
                os.utime(path.parent, ns=(folder.st_atime_ns, folder.st_mtime_ns))
            listing = self.root / "target.files"
            listing.write_bytes(b"".join(name.encode() + b"\0" for name in files))
            prepare(self.root, listing)
            result = self.cmd("cargo", "test", "--locked", "--lib", check=False,
                              env=dict(os.environ, EXPECT=notes))
            self.assertEqual(result.returncode, status, result.stderr)
            return result.stderr

        run("2")
        run("2")  # The first check had no target directory to keep its record in.
        self.assertNotIn("Compiling", run("2", delete="scratch.txt"))
        self.assertIn("Compiling", run("1", delete="notes/b.md"))
        self.assertIn("read.txt", run("1", 101, delete="read.txt"))
        (self.root / "read.txt").touch()
        files.append("read.txt")
        run("1")
        self.assertIn("part", run("1", 101, delete="src/part.rs"))
        cleans = (self.root / "target/.splat-cleans.log").read_text().splitlines()
        self.assertEqual([line.split(" ", 1)[1] for line in cleans], ["no record"])

    def test_rejects_false_proofs(self):
        for value, options, reason in [
            ("2", dict(test_filter="absent"), "no passing test"),
            ("2", dict(name="neighbour"), "intended"),
            ("3", {}, "neighbour"),
            ("2", dict(expect="absent"), "expected assertion"),
            ("1 + 0", {}, "mutant passed"),
            ("unknown", {}, "compile"),
        ]:
            with self.subTest(reason=reason):
                result = self.proof(value, **options)
                self.assertIn(reason, result.stderr)
                self.assertEqual(result.returncode, 1)


if __name__ == "__main__":
    unittest.main()
