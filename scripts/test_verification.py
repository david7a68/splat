"""Check the prediction against an independent run, including on a cache hit."""
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import verification as verify


TESTS = ["a", "module::b"]
LIST = "a: test\nmodule::b: test\n\n2 tests, 0 benchmarks\n"
PASS = """\nrunning 2 tests
test module::b ... ok
test a ... ok

test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s

"""


class Evidence(unittest.TestCase):
    def test_only_a_complete_inventory_can_predict_a_pass(self):
        self.assertEqual(verify.inventory(LIST), TESTS)
        for listing in ("", "0 tests, 0 benchmarks\n", LIST.split("\n\n")[0],
                        LIST.replace("2 tests", "3 tests"), LIST.replace("module::b", "a")):
            with self.subTest(listing=listing), self.assertRaises(ValueError):
                verify.inventory(listing)

    def test_every_listed_test_must_pass_exactly_once(self):
        self.assertTrue(verify.passed(PASS, TESTS, 0))
        self.assertFalse(verify.passed(PASS, TESTS, 1))
        for output in (PASS.split("test result:")[0], PASS.replace("test a ... ok\n", ""),
                       PASS.replace("module::b", "a"), PASS.replace("module::b", "other"),
                       PASS.replace("a ... ok", "a ... FAILED"), PASS.replace("a ... ok", "a ... ignored"),
                       PASS.replace("0 filtered", "1 filtered")):
            with self.subTest(output=output):
                self.assertFalse(verify.passed(output, TESTS, 0))

    def test_untrusted_evidence_is_a_miss(self):
        with tempfile.TemporaryDirectory() as tmp:
            cache = Path(tmp)
            digest, other = "a" * 64, "b" * 64
            entry = cache / f"{digest}.json"
            self.assertIsNone(verify.lookup(cache, digest))
            verify.record(cache, digest, TESTS)
            self.assertEqual(verify.lookup(cache, digest), TESTS)
            valid = entry.read_text()
            (cache / f"{other}.json").write_text(valid)
            self.assertIsNone(verify.lookup(cache, other))
            for data in ("{", "[]", "{}", valid.replace("module::b", "module::c")):
                with self.subTest(data=data):
                    entry.write_text(data)
                    self.assertIsNone(verify.lookup(cache, digest))
            entry.unlink()
            entry.symlink_to(cache / f"{other}.json")
            self.assertIsNone(verify.lookup(cache, digest))


class Verification(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name) / "repo"
        self.root.mkdir()
        env = patch.dict(os.environ, clear=True, PATH=os.environ["PATH"], DEVENV_ROOT=str(self.root))
        env.start()
        self.addCleanup(env.stop)
        self.binary = self.root / "target/debug/deps/splat_canvas-abcd1234abcd1234"
        self.binary.parent.mkdir(parents=True)
        self.binary.write_bytes(b"binary")
        self.binary.with_suffix(".d").write_text("test: test.rs\n")
        self.files = {
            "Cargo.toml": '[package]\nname = "splat-canvas"\nversion = "0.1.0"\n',
            "Cargo.lock": "version = 4\n",
            "docs/design/world-examples/heralds-tournament.md": "Tournament",
            "assets/fonts/example.ttf": "font",
            "tests/fixtures/example.txt": "fixture",
            "src/fixtures/sample.rs": "fn sample() {}",
            "src/gui/mod.rs": "fn unrelated() {}",
            ".gitignore": "/target/\n",
        }
        for name, text in self.files.items():
            file = self.root / name
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_text(text)

    def test_runtime_inputs_include_files_outside_the_binary(self):
        def inputs(package="splat-canvas"):
            return verify.runtime_inputs(self.root, package)

        canvas, design = inputs(), inputs("splat-design")
        for name, text in self.files.items():
            if name in ("src/gui/mod.rs", ".gitignore"):
                continue
            with self.subTest(name=name):
                path = self.root / name
                path.write_text(text.upper())
                self.assertNotEqual(inputs(), canvas)
                path.write_text(text)
        (self.root / "src/gui/mod.rs").write_text("fn renamed() {}")
        self.assertEqual(inputs(), canvas)
        self.assertNotEqual(inputs("splat-design"), design)
        (self.root / "tests/fixtures/example.txt").unlink()
        self.assertNotEqual(inputs(), canvas)
        (self.root / "Cargo.lock").unlink()
        with self.assertRaises((OSError, ValueError)):
            inputs()

    def test_cli_inputs_follow_the_program_it_runs_and_its_dependencies(self):
        for name in ("crates/cli/src/bin/verify-content.rs", "crates/content/src/lib.rs"):
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("fn read() {}")
            packages = ("splat-cli", "future-package", None)
            before = {pkg: verify.runtime_inputs(self.root, pkg) for pkg in packages}
            path.write_text("fn check() {}")
            for package in packages:
                with self.subTest(name=name, package=package):
                    self.assertNotEqual(verify.runtime_inputs(self.root, package), before[package])

    def test_offload_uses_real_files_without_git_and_rejects_incomplete_transfers(self):
        listing = self.root.parent / "sent"
        os.environ.update(OFFLOAD_INPUT_LIST=str(listing), OFFLOAD_INPUT_SHA256="4" * 64)
        names = b"".join(os.fsencode(name) + b"\0" for name in sorted(self.files))
        listing.write_bytes(names)
        before = verify.runtime_inputs(self.root, "splat-canvas")
        asset = self.root / "assets/fonts/example.ttf"
        asset.write_bytes(b"new font")
        self.assertNotEqual(before, verify.runtime_inputs(self.root, "splat-canvas"))
        for data in (b"", names[:-1], names + b"unknown\0"):
            listing.write_bytes(data)
            with self.subTest(data=data), self.assertRaises(ValueError):
                verify.runtime_inputs(self.root, "splat-canvas")
        listing.write_bytes(names)
        asset.unlink()
        with self.assertRaises(ValueError):
            verify.runtime_inputs(self.root, "splat-canvas")

    def test_keys_separate_inputs_even_when_the_binary_path_is_reused(self):
        command = ["cargo", "test", "-p", "splat-canvas"]
        env = {"LANG": "C", "RUSTFLAGS": "-C debuginfo=1"}

        def key(argv=command, settings=env, compiler="rustc 1.100", inputs="tree"):
            return verify.key(self.binary, argv, settings, compiler, inputs)

        first = key()
        self.assertEqual(key(settings=dict(reversed(list(env.items())))), first)
        self.assertNotEqual(key(argv=command + ["--release"]), first)
        self.assertNotEqual(key(settings=dict(env, LANG="en_CA.UTF-8")), first)
        self.assertNotEqual(key(compiler="rustc 1.101"), first)
        self.assertNotEqual(key(inputs="changed"), first)
        original = self.binary.stat()
        self.binary.write_bytes(b"edited")
        os.utime(self.binary, ns=(original.st_atime_ns, original.st_mtime_ns))
        self.assertNotEqual(key(), first)

    def prepare_cli(self):
        # Only Cargo, rustc and the test executable are stand-ins. Use the real runner and cache.
        tools = self.root.parent / "bin"
        tools.mkdir()
        os.environ["PATH"] = str(tools) + os.pathsep + os.environ["PATH"]
        script = self.root / "scripts/verification.py"
        script.parent.mkdir()
        shutil.copyfile(verify.__file__, script)
        driver = f"""#!/usr/bin/env python3
import os, shlex, subprocess, sys
from pathlib import Path
if sys.argv[1:] == ["-Vv"]:
    print("version 1.100.0\\nhost: x86_64-unknown-linux-gnu")
    sys.exit(0)
assert sys.argv[1] == "test" and "--locked" in sys.argv and "splat-canvas" in sys.argv
runner = os.environ["CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER"]
status = subprocess.call([*shlex.split(runner), {str(self.binary)!r}])
sys.exit(101 if Path("target/mode").read_text() == "cargo-error" else status)
"""
        libtest = f"""#!/usr/bin/env python3
from pathlib import Path
import sys
mode = Path("target/mode").read_text()
listing = sys.argv[1:] == ["--list"]
with Path("target/calls").open("a") as calls:
    print("list" if listing else "run", file=calls)
output = {LIST!r} if listing else {PASS!r}
if mode == "different":
    output = output.replace("module::b", "module::c")
if mode == "unstable" and not listing:
    Path("tests/fixtures/example.txt").write_text("changed during run")
if mode == "partial" and not listing:
    output = output.split("test result:")[0]
if mode == "fail" and not listing:
    print("test a ... FAILED")
    sys.exit(1)
print(output, end="")
"""
        for path, code in [(tools / "cargo", driver), (tools / "rustc", driver), (self.binary, libtest)]:
            path.write_text(code)
            path.chmod(0o755)

    def cli(self, mode):
        (self.root / "target/mode").write_text(mode)
        return subprocess.run([sys.executable, "scripts/verification.py", "--package", "splat-canvas"],
                              cwd=self.root, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)

    def test_a_new_commit_with_identical_inputs_predicts_but_still_runs(self):
        def git(*args):
            subprocess.run(["git", "-c", "user.name=Test", "-c", "user.email=test@example.org",
                            *args], cwd=self.root, check=True, capture_output=True)

        self.prepare_cli()
        git("init", "-q")
        git("add", ".")
        git("commit", "-qm", "first")
        first = self.cli("pass")
        self.assertEqual(first.returncode, 0, first.stdout)
        self.assertNotIn("PREDICT PASS", first.stdout)
        git("commit", "--allow-empty", "-qm", "same inputs")
        again = self.cli("pass")
        self.assertEqual(again.returncode, 0, again.stdout)
        self.assertIn("PREDICT PASS", again.stdout)
        failed = self.cli("fail")
        self.assertNotEqual(failed.returncode, 0, failed.stdout)
        self.assertIn("PREDICT PASS", failed.stdout)
        self.assertIn("MISMATCH", failed.stdout)
        calls = (self.root / "target/calls").read_text().splitlines()
        self.assertEqual(calls, ["list", "run"] * 3)
        retry = self.cli("pass")
        self.assertEqual(retry.returncode, 0, retry.stdout)
        self.assertNotIn("PREDICT PASS", retry.stdout)

    def test_child_program_bytes_are_inputs_even_when_the_test_is_unchanged(self):
        self.binary = self.binary.with_name("commands-abcdef")
        self.prepare_cli()
        child = self.root / "target/debug/verify-content"
        info = self.binary.with_suffix(".d")
        info.write_text(f"# env-dep:CARGO_BIN_EXE_verify-content={child}\n")
        child.write_bytes(b"one")
        for change, prediction in [(None, False), (None, True), (b"two", False)]:
            if change:
                child.write_bytes(change)
            result = self.cli("pass")
            self.assertEqual(result.returncode, 0, result.stdout)
            self.assertEqual("PREDICT PASS" in result.stdout, prediction)
        child.unlink()
        for data in (info.read_text(), "", "# env-dep:CARGO_BIN_EXE_verify-content=placeholder"):
            info.write_text(data)
            result = self.cli("pass")
            self.assertNotEqual(result.returncode, 0, result.stdout)
            self.assertNotIn("PREDICT PASS", result.stdout)
            self.assertIn("test a ... ok", result.stdout)

    def test_no_evidence_after_a_partial_run_or_a_change_during_cargo(self):
        self.prepare_cli()
        for mode in ("cargo-error", "partial", "unstable"):
            with self.subTest(mode=mode):
                result = self.cli(mode)
                self.assertNotEqual(result.returncode, 0, result.stdout)
                self.assertIn("test a ... ok", result.stdout)
                self.assertEqual(list((self.root / "target/verification").glob("*.json")), [])

    def test_a_different_inventory_invalidates_a_prediction_even_if_all_pass(self):
        self.prepare_cli()
        first = self.cli("pass")
        self.assertEqual(first.returncode, 0, first.stdout)
        different = self.cli("different")
        self.assertNotEqual(different.returncode, 0, different.stdout)
        self.assertIn("MISMATCH", different.stdout)


if __name__ == "__main__":
    unittest.main()
