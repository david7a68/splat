#!/usr/bin/env python3
"""Prove a specific Rust assertion by running the same test before, during and after a fault.

Run in a checkout under the normal build lease. See docs/development.md for examples.
"""
import argparse
from collections import Counter
import hashlib
import os
from pathlib import Path
import re
import shlex
import signal
import socket
import subprocess
import sys
import tempfile

TEST = re.compile(r"^test (\S+) \.\.\. (ok|FAILED)$", re.M)
EXECUTABLE = re.compile(r"^EXECUTABLE ([0-9a-f]{64})$", re.M)


class Rejected(Exception):
    """A run that cannot be cited as proof."""


def output(*args, cwd, **kwargs):
    done = subprocess.run(args, cwd=cwd, capture_output=True, text=True, **kwargs)
    if done.returncode:
        raise Rejected(f"{args[0]} {args[1]}: {done.stderr.strip() or done.stdout.strip()}")
    return done.stdout.strip()


def record_executable(executable):
    # Cargo's target runner is invoked with the actual executable and its test arguments.
    path = Path(executable).resolve()
    if not path.is_relative_to(Path(os.environ["SPLAT_PROOF_TARGET"])):
        sys.exit(f"refusing an executable outside the isolated target: {path}")
    with path.open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    print("EXECUTABLE", digest, flush=True)
    os.execv(path, sys.argv[2:])


def verify(text, status, phase, name, expected, baseline):
    tests = TEST.findall(text)
    passed = Counter(test for test, state in tests if state == "ok")
    failed = [test for test, state in tests if state == "FAILED"]
    binaries = sorted(EXECUTABLE.findall(text))
    if phase != "mutant":
        if status or failed:
            raise Rejected(f"{phase} failed with status {status}")
        if not passed:
            raise Rejected(f"{phase}: no passing test")
        if name is None and passed.total() == 1:
            name = next(iter(passed))
        if passed[name] != 1:
            raise Rejected("select exactly one passing test by full name with --test")
        if not binaries:
            raise Rejected(f"{phase}: no executable receipt")
        if baseline and (passed, binaries) != baseline:
            raise Rejected("restored run changed its tests or executable")
        return name, (passed, binaries)
    if not status:
        raise Rejected("mutant passed")
    if re.search(r"^error(?:\[E\d+\]:|: could not compile)", text, re.M):
        raise Rejected("mutant did not compile")
    if failed != [name] or passed + Counter(failed) != baseline[0]:
        raise Rejected(f"expected only {name} to fail on the same tests, got {failed}")
    if not binaries or binaries == baseline[1]:
        raise Rejected("no distinct mutant executable")
    # Only accept the named test's panic. The footer, a build warning and other
    # tests' captured output can all repeat the assertion's words.
    panics = re.findall(
        r"^thread '([^']+)'(?: \(\d+\))? panicked at [^\n]*\n"
        r"([^\n]*(?:\n(?!\n|note: |stack backtrace:|failures:)[^\n]+)*)", text, re.M)
    if len(panics) != 1 or panics[0][0] != name or expected not in panics[0][1]:
        raise Rejected(f"{name} did not panic at the expected assertion")
    return name, baseline


def run_test(command, copy, env, log, timeout):
    with subprocess.Popen(command, cwd=copy, env=env, stdout=log, stderr=subprocess.STDOUT,
                          start_new_session=True) as process:
        try:
            return process.wait(timeout)
        except BaseException:
            # Stop Cargo and its children before removing their worktree, also at Ctrl+C.
            os.killpg(process.pid, signal.SIGKILL)
            raise


def seed_dependencies(source, destination, checkout, head, copy, command, shell, env):
    # Only the ordinary test profile can reuse the warm dependency cache.
    # Patched GPUI crates live outside the workspace. A different Nix
    # source can give them the same package name, version and mtime.
    if any(arg.split("=")[0] in ("--profile", "--release", "-r", "--target") for arg in command):
        return
    if output("git", "diff", "--name-only", head, "--", "nix", "devenv.*",
              "Cargo.lock", "Cargo.toml", "**/Cargo.toml", ".cargo", cwd=checkout):
        return
    output("cp", "-a", "--reflink=auto", source, destination, cwd=copy)
    output(*shell, "cargo", "clean", "--locked", "--workspace", "--target-dir", destination,
           cwd=copy, env=dict(env, CARGO_BUILD_BUILD_DIR=str(destination),
                              CARGO_TARGET_DIR=str(destination)))


def prove(root, copy, head, patch, args, command, log, launcher):
    shell = ["devenv", "shell", "--"] if command[:3] == ["devenv", "shell", "--"] else []
    env = os.environ.copy()
    # The outer checkout's offload receipt does not describe this scratch worktree.
    for key in ("OFFLOAD_INPUT_SHA256", "OFFLOAD_INPUT_LIST", "CARGO_BUILD_BUILD_DIR",
                "CARGO_BUILD_TARGET_DIR", "CARGO_TARGET_DIR"):
        env.pop(key, None)
    rustc = output(*shell, "rustc", "-vV", cwd=copy, env=env)
    host = next(line.split()[1] for line in rustc.splitlines() if line.startswith("host: "))
    runner = "CARGO_TARGET_" + host.upper().replace("-", "_") + "_RUNNER"
    # Cargo splits runner arguments at spaces, including spaces in checkout paths.
    launcher.symlink_to(Path(__file__).resolve())
    env[runner] = f"{launcher} --record-exec"
    print("HEAD", head, "PATCH", hashlib.sha256(patch.encode()).hexdigest(), file=log)
    print("HOST", socket.gethostname(), rustc, file=log)
    print("COMMAND", shlex.join(command), file=log)
    for key in ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "CARGO_BUILD_TARGET"):
        if key in env:
            print(key, repr(env[key]), file=log)
    clean = copy / "target" / "base"
    mutant = copy / "target" / "mutant"
    seeding = (head, copy, command, shell, env)
    seed = root / "target"
    if seed.is_dir() and not seed.is_symlink():
        clean.parent.mkdir(exist_ok=True)
        seed_dependencies(seed, clean, root, *seeding)

    original = output("git", "rev-parse", "HEAD^{tree}", cwd=copy)
    name, baseline = args.test, None
    for phase, target in (("base", clean), ("mutant", mutant), ("restored", clean)):
        if phase != "base":
            reverse = ["--reverse"] if phase == "restored" else []
            output("git", "apply", "--index", *reverse, "-", cwd=copy, input=patch)
        tree = output("git", "write-tree", cwd=copy)
        if (tree == original) != (phase != "mutant"):
            raise Rejected(f"{phase}: unexpected source tree")
        if phase == "mutant":
            seed_dependencies(clean, mutant, copy, *seeding)
        env["CARGO_TARGET_DIR"] = env["CARGO_BUILD_BUILD_DIR"] = env["SPLAT_PROOF_TARGET"] = str(target)
        print("PROOF", phase, "tree", tree, "target", target, file=log, flush=True)
        offset = log.tell()
        status = run_test(command, copy, env, log, args.timeout)
        log.seek(offset)
        text = log.read()
        print("STATUS", status, file=log)
        if (output("git", "diff", "--name-only", cwd=copy)
                or output("git", "ls-files", "--others", "--exclude-standard", cwd=copy)
                or tree != output("git", "write-tree", cwd=copy)):
            raise Rejected(f"{phase}: source changed during test")
        name, baseline = verify(text, status, phase, name, args.expect, baseline)
    return name


def summary_of(patch_text):
    """The patch's first changed file and line, and its first removed and added lines."""
    path, line, removed, added = "?", "?", None, None
    new_line = None
    for raw in patch_text.splitlines():
        if raw.startswith("+++ "):
            path = raw[4:].removeprefix("b/")
        elif raw.startswith("@@"):
            match = re.search(r"\+(\d+)", raw)
            new_line = int(match.group(1)) if match else None
        elif new_line is None or raw.startswith("---"):
            continue
        elif raw.startswith("-"):
            if removed is None:
                removed = raw[1:].strip()
                line = str(new_line) if line == "?" else line
        elif raw.startswith("+"):
            if added is None:
                added = raw[1:].strip()
                line = str(new_line) if line == "?" else line
            new_line += 1
        else:
            new_line += 1
    words = f"{path}:{line}"
    if removed is not None:
        words += f": `{removed[:60]}`"
    if added is not None:
        words += f" → `{added[:60]}`"
    return words


def cell(text):
    return text.replace("|", "\\|").replace("\n", " ")


def main():
    parser = argparse.ArgumentParser(add_help=True)
    parser.add_argument("--patch", required=True)
    parser.add_argument("--expect", required=True)
    parser.add_argument("--head", default="HEAD")
    parser.add_argument("--label")
    parser.add_argument("--summary")
    parser.add_argument("--keep", action="store_true")
    parser.add_argument("command", nargs=argparse.REMAINDER)
    parser.add_argument("--test", help="full Rust test name (optional when the filter selects just one)")
    parser.add_argument("--timeout", type=int, default=900, help="maximum seconds per test run")
    args = parser.parse_args()
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    if not command:
        print("Give the focused command after `--`.", file=sys.stderr)
        return 2
    if not args.expect or args.timeout <= 0:
        parser.error("give a nonempty assertion and a positive timeout")
    if any(arg.split("=")[0] in ("--target-dir", "--artifact-dir", "--config") for arg in command):
        parser.error("the proof runner owns Cargo's output directories and configuration")
    patch_path = Path(args.patch)
    label = args.label or re.sub(r"[^A-Za-z0-9_-]", "-", patch_path.stem)
    if not re.fullmatch(r"[A-Za-z0-9_-]+", label):
        parser.error("labels may contain letters, digits, underscores and hyphens")
    log_path = None
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
    try:
        root = Path(output("git", "rev-parse", "--show-toplevel", cwd="."))
        head = output("git", "rev-parse", "--verify", "--end-of-options", args.head + "^{commit}", cwd=root)
        patch = patch_path.read_text()
        folder = root / "artifacts/screenshots"
        copy = folder / "red" / label
        log_path = folder / f"red-{label}.log"
        folder.mkdir(parents=True, exist_ok=True)
        if copy.exists():
            raise Rejected(f"{copy} is in use")
        output("git", "worktree", "add", "--detach", copy, head, cwd=root)
        try:
            with tempfile.TemporaryDirectory(dir="/tmp") as tmp, log_path.open("w+", errors="replace") as log:
                name = prove(root, copy, head, patch, args, command, log, Path(tmp) / "runner")
        finally:
            if not args.keep:
                output("git", "worktree", "remove", "--force", copy, cwd=root)
    except (Rejected, OSError, subprocess.TimeoutExpired) as error:
        print(f"REJECTED red run ({label}): {error}", file=sys.stderr)
        if log_path is not None:
            print(f"Log: {log_path}", file=sys.stderr)
        return 1
    summary = args.summary or summary_of(patch)
    print(f"| {cell(summary)} | `{cell(shlex.join(command))}` | {cell(name)}: {cell(args.expect)} | `{log_path}` |")
    return 0


if __name__ == "__main__":
    if sys.argv[1:2] == ["--record-exec"]:
        record_executable(sys.argv[2])
    sys.exit(main())
