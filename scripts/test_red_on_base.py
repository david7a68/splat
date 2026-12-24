"""Run the command on a branch of a small Cargo workspace."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import unittest

RED = Path(__file__).with_name("red_on_base.py").resolve()
OLD = {
    "src/lib.rs": """#[path = "../parts/dice.rs"]
pub mod dice;
pub mod gone;
pub fn hp(hit: i32) -> i32 { 10 - hit }
#[cfg(test)]
mod tests;
""",
    "parts/dice.rs": """pub fn most(count: u32) -> u32 { count * 6 }
#[cfg(test)]
mod tests {
    #[test] fn a_die() { assert_eq!(super::most(1), 6); }
}
""",
    "src/gone.rs": "pub fn gone() {}\n#[cfg(test)]\nmod tests;\n",
    "src/gone/tests.rs": "#[test] fn was_here() { assert!(true); }\n",
    "src/tests.rs": """use crate::hp;
#[test] fn a_hit() { assert_eq!(hp(3), 7); }
#[test] fn stays() { assert_eq!(hp(0), 10, "no hit"); assert!(hp(1) == 9); }
""",
}
NEW = {
    "src/lib.rs": OLD["src/lib.rs"].replace("mod gone", "mod moved").replace("10 - hit }", "(10 - hit).max(0) }\npub fn dead(hp: i32) -> bool { hp == 0 }"),
    "src/gone.rs": None, "src/gone/tests.rs": None,
    "src/moved.rs": "#[test] fn a_move() { assert!(true); }\n",
    "parts/dice.rs": """pub fn most(count: u32) -> u32 { count.min(9) * 6 }
pub fn sides() -> u32 { 6 }
#[cfg(test)]
mod tests {
    #[test] fn a_die() { assert_eq!(super::most(1), 6); }
    #[test] fn many_dice() {
        assert_eq!(super::most(10), 54, "at most nine");
        (super::most(10) < 55).then_some(()).unwrap();
    }
    #[test] fn a_side() { assert_eq!(super::sides(), 6); }
}
""",
    "src/tests.rs": """use crate::{dead, hp};
fn lowest() -> i32 {
    hp(99)
}
#[test] fn a_hit() { assert_eq!(hp(3), 7); }
#[test] fn stays() { assert_eq!(hp(0), 10, "no hit"); }
#[test] fn a_large_hit() {
    assert!(hp(4) > 0, "lives");
    assert_eq!(
        lowest(), 0,
        "never below zero"
    );
    if hp(1) > 0 { assert!(hp(6) > 0) }
    let left = u32::try_from(lowest()).unwrap();
    assert_eq!(left, 0);
}
#[test] fn a_hit_of_five() { assert_eq!(hp(5), 5); }
#[test] fn it_is_dead() { assert!(dead(0)); }
fn check_dead(hp: i32) { assert!(dead(hp)); }
#[test] fn a_helper_checks() { check_dead(0); }
fn is_dead() -> bool { dead(0) }
#[test] fn a_helper_in_a_check() { assert!(is_dead()); }
#[test] fn a_setup_stops() { let left = u32::try_from(lowest()).unwrap(); assert_eq!(left, 0); }
""",
}


class OnBase(unittest.TestCase):
    def test_each_new_check_has_its_own_result(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)

            def cmd(*args):
                return subprocess.run(args, cwd=root, check=True, capture_output=True, text=True)

            def commit(files):
                for path, text in files.items():
                    (root / path).parent.mkdir(parents=True, exist_ok=True)
                    (root / path).write_text(text) if text is not None else (root / path).unlink()
                cmd("git", "add", ".")
                cmd("git", "-c", "user.name=Test", "-c", "user.email=test@example.org", "commit", "-qm", "work")

            cmd("git", "init", "-qb", "main")
            (root / "Cargo.toml").write_text('[package]\nname="example"\nversion="1.0.0"\nedition="2024"\n')
            (root / ".gitignore").write_text("/target/\n/artifacts/\n")
            (root / "Cargo.lock").write_text('version = 4\n\n[[package]]\nname = "example"\nversion = "1.0.0"\n')
            commit(OLD)
            cmd("git", "switch", "-qc", "branch")
            commit(NEW)
            copy, edit = root / "artifacts/screenshots/red/on-base", NEW["src/lib.rs"] + "// not committed\n"
            (copy / "target").mkdir(parents=True)  # What a killed run can leave.
            (root / "src/lib.rs").write_text(edit)
            done = subprocess.run([sys.executable, RED, "main"], cwd=root, capture_output=True, text=True)
            self.assertEqual(done.returncode, 0, done.stderr)
            said = [" ".join(line.split()) for line in done.stdout.splitlines()]
            for line in [
                "NO BUILD it_is_dead (src/tests.rs:18)",
                "NO BUILD tests::a_helper_checks",
                "NO BUILD tests::a_helper_in_a_check",
                "22 no build assert!(is_dead())",
                "STOPS tests::a_setup_stops",
                "NOT RUN src/moved.rs: the old code does not have this file",
                "FAILS tests::a_large_hit",
                '8 passes assert!(hp(4) > 0, "lives")',
                '9 fails assert_eq!( lowest(), 0, "never below zero" )',
                "13 passes assert!(hp(6) > 0)",
                "15 not reached assert_eq!(left, 0)",
                "PASSES tests::a_hit_of_five <- proves nothing about the change",
                "NO BUILD a_side (parts/dice.rs:10)",
                "PASSES tests::stays <- it has no new check of its own",
                "FAILS dice::tests::many_dice",
                "stopped at src/tests.rs:14: called", "stopped at parts/dice.rs:8: called",
                '7 fails assert_eq!(super::most(10), 54, "at most nine")',
                "src/tests.rs:3 assert!(hp(1) == 9)",
                "9 new or changed tests, 2 of them pass on the old code.",
            ]:
                self.assertTrue(any(row.startswith(line) for row in said), f"{line}\n\n{done.stdout}")
            self.assertFalse(any("a_die" in line or "tests::a_hit " in line + " " for line in said), done.stdout)
            self.assertFalse(copy.exists())

            cargo, child = root / "artifacts/cargo", root / "artifacts/child"
            cargo.write_text(f"#!/bin/sh\nsleep 99 &\necho $! > {child}.new; mv {child}.new {child}; wait\n")
            cargo.chmod(0o755)
            run = subprocess.Popen([sys.executable, RED, "main"], cwd=root, stdout=subprocess.DEVNULL,
                                   env=dict(os.environ, PATH=f"{cargo.parent}:{os.environ['PATH']}"))
            while not child.exists() and run.poll() is None:
                time.sleep(.01)
            run.terminate()
            self.assertEqual(run.wait(30), 143)
            time.sleep(1)
            self.assertFalse(Path("/proc", child.read_text().strip()).exists(), "the build ends with the command")
            self.assertFalse(copy.exists())
            self.assertEqual((root / "src/lib.rs").read_text(), edit)


if __name__ == "__main__":
    unittest.main()
