"""Predict complete Rust test executables, then run and check every prediction.

Invoke from the workspace root under devenv. Only Cargo calls the private runner.
A receipt describes one observed executable, never a package or a whole command.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import subprocess
import sys
import tempfile


SCRIPT = Path(__file__).resolve()
ROOT = SCRIPT.parents[1]
CACHE = ROOT / "target/verification"
VERSION = 1
HEX = re.compile("[a-f0-9]{64}")
NAME = re.compile(r"[\w:]+")
ERRORS = (OSError, ValueError, subprocess.SubprocessError)


def report(*parts):
    print("shadow:", *parts, file=sys.stderr, flush=True)


def encode(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":")).encode()


def fingerprint(value):
    return hashlib.sha256(encode(value)).hexdigest()


def contents(path):
    info = path.lstat()
    if not stat.S_ISREG(info.st_mode):
        raise ValueError("not a regular file")
    with path.open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    if path.lstat().st_ctime_ns != info.st_ctime_ns:
        raise ValueError("file changed while reading")
    return digest


def tree(root):
    # Offload workers have the working files but usually no Git metadata.
    # Include additions and ignored fixtures too. Never walk outputs or secrets.
    files, runtime, stamps = {}, {}, {}
    excluded = {".git", ".devenv", ".direnv", "secrets", "target", "artifacts", "output"}

    def walk(folder):
        for path in folder.iterdir():
            if folder == root and (path.name in excluded or path.name == ".env"
                                   or path.name.startswith(".env.")):
                continue
            if path.name == "__pycache__" or path.suffix == ".pyc":
                continue
            if path.is_symlink():
                raise ValueError("cannot verify linked input")
            if path.is_dir():
                walk(path)
                continue
            relative = path.relative_to(root)
            name = relative.as_posix()
            info = path.stat()
            stamps[name] = info.st_ctime_ns
            files[name] = [info.st_mode, contents(path)]
            # Cargo already compiled these files into the executable. The design
            # lint also walks them at runtime, independently of Rust imports.
            if (path.suffix != ".rs" or relative.parts[0] not in {"src", "crates"}
                    or "fixtures" in relative.parts or path.name == "build.rs"):
                runtime[name] = files[name]

    walk(root)
    if not {"Cargo.toml", "Cargo.lock"} <= files.keys():
        raise ValueError("missing workspace manifest or lockfile")
    if "OFFLOAD_INPUT_LIST" in os.environ or "OFFLOAD_INPUT_SHA256" in os.environ:
        listing = os.getenv("OFFLOAD_INPUT_LIST")
        if not listing or not HEX.fullmatch(os.getenv("OFFLOAD_INPUT_SHA256", "")):
            raise ValueError("missing Offload input list or transfer digest")
        names = Path(listing).read_bytes().split(b"\0")
        if names.pop() or not names or names != sorted(set(names)):
            raise ValueError("incomplete or ambiguous Offload list")
        sent = set(map(os.fsdecode, names))
        if not {"Cargo.toml", "Cargo.lock"} <= sent <= files.keys():
            raise ValueError("missing files from Offload input list")
    return {"source": fingerprint(files), "runtime": fingerprint(runtime),
            "stamps": fingerprint(stamps)}


def domain(package):
    # Canvas tests read their temporary notes, never Rust source or other
    # workspace programs. Require full source coverage for unexamined packages.
    return "runtime" if package == "splat-canvas" else "source"


def runtime_inputs(root, package, snapshot=None):
    return (snapshot or tree(root))[domain(package)]


def programs(binary):
    """Include programs launched by Cargo integration tests via env!."""
    children = {}
    for line in binary.with_suffix(".d").read_text().splitlines():
        if not line.startswith("# env-dep:CARGO_BIN_EXE_"):
            continue
        name, _, path = line.partition("=")
        if not Path(path).is_absolute() or name in children:
            raise ValueError("ambiguous child program")
        children[name] = [path, contents(Path(path))]
    if binary.name.startswith("commands-") and not children:
        raise ValueError("missing command test dependency")
    return fingerprint(children)


def key(binary, command, env, compiler, inputs, *, explain=False):
    parts = {"version": VERSION, "binary": contents(binary), "command": fingerprint(command),
             "cwd": fingerprint(str(Path.cwd())), "path": fingerprint(str(binary)),
             "environment": fingerprint(dict(env)), "toolchain": compiler, "inputs": inputs}
    digest = fingerprint(parts)
    if explain:
        report(binary.name, "sha256", "key=" + digest, encode(parts).decode())
    return digest


def valid(tests):
    return (isinstance(tests, list) and bool(tests)
            and all(isinstance(name, str) and NAME.fullmatch(name) for name in tests)
            and len(set(tests)) == len(tests))


def inventory(listing):
    lines = [line for line in listing.splitlines() if line]
    if not lines or not re.fullmatch(r"[1-9]\d* tests?, 0 benchmarks", lines[-1]):
        raise ValueError("missing or empty list summary")
    tests = [line.removesuffix(": test") for line in lines[:-1] if line.endswith(": test")]
    if len(lines) != len(tests) + 1 or len(tests) != int(lines[-1].split()[0]) or not valid(tests):
        raise ValueError("unrecognized or duplicate test list")
    return sorted(tests)


def passed(output, tests, status):
    if status or not valid(tests):
        return False
    lines = [line for line in output.splitlines() if line]
    count = len(tests)
    return (len(lines) == count + 2
            and lines[0] == f"running {count} test{'s' if count != 1 else ''}"
            and sorted(lines[1:-1]) == sorted(f"test {name} ... ok" for name in tests)
            and bool(re.fullmatch(
                rf"test result: ok\. {count} passed; 0 failed; 0 ignored; 0 measured; "
                r"0 filtered out; finished in \d+\.\d+s", lines[-1])))


def receipt(digest, tests):
    if not HEX.fullmatch(digest) or not valid(tests):
        raise ValueError("invalid verification evidence")
    observation = [VERSION, digest, sorted(tests)]
    return encode({"observation": observation, "checksum": fingerprint(observation)})


def lookup(cache, digest):
    if not HEX.fullmatch(digest):
        return None
    try:
        path = cache / f"{digest}.json"
        if path.is_symlink() or not path.is_file():
            return None
        data = path.read_bytes()
        tests = json.loads(data)["observation"][2]
        if data == receipt(digest, tests):
            return tests
    except (OSError, ValueError, TypeError, IndexError, KeyError, RecursionError):
        pass
    return None


def record(cache, digest, tests):
    data = receipt(digest, tests)
    cache.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=cache) as tmp:
        path = Path(tmp) / "observation"
        path.write_bytes(data)
        path.replace(cache / f"{digest}.json")


def run_binary(session, argv):
    """Cargo sets the package cwd, loader paths and environment for this runner."""
    settings = json.loads((session / "settings").read_bytes())
    env = dict(os.environ)
    # The invocation's transport paths are not test inputs. Keep them out of
    # both the actual test process and its environment fingerprint.
    for name in (settings["runner"], "OFFLOAD_INPUT_LIST", "OFFLOAD_INPUT_SHA256"):
        env.pop(name, None)
    binary = Path(argv[0]).absolute()
    package = settings["package"] or env.get("CARGO_PKG_NAME")
    inputs = runtime_inputs(ROOT, package, settings)
    try:
        if len(argv) != 1 or not binary.resolve().is_relative_to(ROOT / "target"):
            raise ValueError("filtered command or foreign executable")
        children = programs(binary)
        inputs = fingerprint([inputs, children])
        stamp = binary.stat().st_ctime_ns
        digest = key(binary, settings["command"], env, settings["compiler"], inputs, explain=True)
    except ERRORS:
        report("MISS: unsupported invocation or unreadable executable, running without evidence")
        return subprocess.call(argv, env=env)

    prior = lookup(CACHE, digest)
    report(binary.name, "runtime coverage:", domain(package))
    if prior:
        report("PREDICT PASS", binary.name, len(prior), "tests", fingerprint(prior))
    else:
        reason = ("invalid receipt" if (CACHE / f"{digest}.json").exists()
                  else "no receipt for these inputs")
        report("MISS:", binary.name, reason)

    tests = []
    try:
        listing = subprocess.run([*argv, "--list"], env=env, stdout=subprocess.PIPE,
                                 check=True, timeout=60)
        tests = inventory(listing.stdout.decode())
    except ERRORS:
        report("MISS:", binary.name, "empty, ambiguous or unavailable --list inventory")

    # Never replace this invocation with a prediction, even if --list failed.
    actual = subprocess.run(argv, env=env, stdout=subprocess.PIPE)
    sys.stdout.buffer.write(actual.stdout)
    sys.stdout.flush()
    output = actual.stdout.decode(errors="replace")
    ok = passed(output, tests, actual.returncode)
    reason = ""
    if prior and prior != tests:
        reason = "listed names differ from receipt"
    elif not ok:
        reason = "nonzero exit or incomplete, filtered, ignored or failed tests"
    try:
        if stamp != binary.stat().st_ctime_ns or children != programs(binary):
            reason = "executable changed during run"
    except ERRORS:
        reason = "executable or its dependencies disappeared during run"

    observed = sorted(re.findall(r"^test (\S+) \.\.\. ok$", output, re.M))
    report("OBSERVED", binary.name, "listed", len(tests), fingerprint(tests),
           "passed", len(observed), fingerprint(observed), "exit", actual.returncode)
    if reason:
        report("MISMATCH" if prior else "MISS:", binary.name, reason)
    result = {"key": digest, "tests": tests, "reason": reason, "predicted": bool(prior)}
    with tempfile.NamedTemporaryFile(dir=session, suffix=".result", delete=False) as handle:
        handle.write(encode(result))
    return actual.returncode


def context(package, command):
    if Path(os.environ.get("DEVENV_ROOT", "/")).resolve() != ROOT:
        raise ValueError("use the project devenv shell")
    if (ROOT / "target").is_symlink() or CACHE.is_symlink():
        raise ValueError("linked output directory")
    rustc = subprocess.check_output(["rustc", "-Vv"], text=True)
    cargo = subprocess.check_output(["cargo", "-Vv"], text=True)
    hosts = re.findall(r"^host: ([\w-]+)$", rustc, re.M)
    if len(hosts) != 1 or not cargo.strip():
        raise ValueError("missing or ambiguous compiler identity")
    runner = "CARGO_TARGET_" + hosts[0].upper().replace("-", "_") + "_RUNNER"
    if (runner in os.environ or os.getenv("CARGO_BUILD_TARGET") or os.getenv("RUSTC")
            or os.getenv("SPLAT_GUI_FAST") == "1" or os.getenv("CARGO_TARGET_DIR")):
        raise ValueError("custom runner, toolchain, cross target or fast GUI mode")
    state = tree(ROOT)
    return dict(state, package=package, command=command, runner=runner,
                compiler=fingerprint([rustc, cargo, list(os.uname())]))


def shadow(package):
    command = ["cargo", "test", "--locked", *(["-p", package] if package else ["--workspace"])]
    report("running", *command, "with no test reuse")
    with tempfile.TemporaryDirectory() as tmp:
        session = Path(tmp)
        launcher = [sys.executable, str(SCRIPT), "_run", str(session)]
        try:
            if any(re.search(r"\s", part) for part in launcher):
                raise ValueError("Cargo runner path contains whitespace")
            settings = context(package, command)
            (session / "settings").write_bytes(encode(settings))
        except ERRORS as exc:
            report("MISS: cannot establish inputs:", type(exc).__name__,
                   str(exc) if type(exc) is ValueError else "check files and toolchain")
            return subprocess.call(command) or 2
        env = dict(os.environ)
        env[settings["runner"]] = " ".join(launcher)
        status = subprocess.call(command, env=env)
        results = [json.loads(path.read_bytes()) for path in session.glob("*.result")]
        mismatch = any(r["predicted"] and r["reason"] for r in results)
        if mismatch:
            for result in results:
                if result["reason"] and result["predicted"]:
                    (CACHE / (result["key"] + ".json")).unlink(missing_ok=True)
        if status or mismatch:
            report("no receipts saved: Cargo failed or a prediction disagreed")
            return status or 2
        try:
            stable = settings == context(package, command)
        except ERRORS:
            stable = False
        if not stable:
            report("MISS: workspace or toolchain changed during Cargo, discard this run")
            return 2
        if len({r["key"] for r in results}) != len(results):
            report("MISS: duplicate executable observations")
            return 2
        verified = [r for r in results if not r["reason"]]
        if not verified:
            report("MISS: no complete native test executable observed")
            return 2
        for result in verified:
            record(CACHE, result["key"], result["tests"])
        report("verified", len(verified), "executables,", sum(r["predicted"] for r in verified),
               "matched predictions,", len(results) - len(verified), "without evidence")
        return 0


def main():
    if sys.argv[1:2] == ["_run"]:
        return run_binary(Path(sys.argv[2]), sys.argv[3:])
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    selection = parser.add_mutually_exclusive_group(required=True)
    selection.add_argument("--workspace", action="store_true")
    selection.add_argument("--package", type=str)
    parser.add_argument("--twice", action="store_true", help="run the full command a second time")
    args = parser.parse_args()
    if args.package is not None and not re.fullmatch(r"\w[\w-]*", args.package):
        parser.error("use one package name")
    if Path.cwd() != ROOT:
        parser.error("run from the project root")
    for _ in range(2 if args.twice else 1):
        status = shadow(args.package)
        if status:
            return status
    return 0


if __name__ == "__main__":
    sys.exit(main())
