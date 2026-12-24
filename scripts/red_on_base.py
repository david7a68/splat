#!/usr/bin/env python3
"""Run the tests that a branch adds or changes on the code that the branch started from.

Only the test code of the branch goes on the old product code. Each new check there writes down its
result and the test goes on. See docs/development.md, "Red runs".
"""
import argparse
from collections import Counter
from functools import lru_cache
import json
import os
from pathlib import Path
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import textwrap
import tomllib

from red_run import Rejected, TEST, output, run_test, seed_dependencies

WORDS = re.compile(r"""//[^\n]*|/\*.*?\*/|\bb?r(\#*)".*?"\1|b?"(?:\\.|[^"\\])*"|b?'(?:\\.[^']*|[^\\'])'""", re.S)
TEST_ONLY = re.compile(r"#\[cfg\((?:any\(|all\()?test\b[^\n]*\]")
MODULE = re.compile(r"((?:^ *#\[[^\n]*\n)*)^ *(?:pub(?:\([^)]*\))? +)?mod (\w+) *([;{])", re.M)
CHECK = re.compile(r"\b(?:assert(?:_eq|_ne)?!|[\w.]+\.expect_\w+) *\(")
LIMIT = 3600  # seconds for one build or one run
UNBUILT = "does not build on the old code"
FUNCTION = re.compile(r"\bfn +(\w+)")
# Errors that the closure around a check makes. The check itself is good.
OWN = "E0267 E0282 E0373 E0381 E0382 E0499 E0500 E0501 E0502 E0503 E0505 E0506 E0507 E0524 E0594 E0596 E0597 E0716 E0728".split()
BEFORE = "{ let red = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| { "
AFTER = """ })); let why = match &red { Ok(()) => String::new(), Err(e) => e.downcast_ref::<String>().cloned()
.or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default() };
let line = format!("{}\\t{}\\t%s\\t{}\\n", std::thread::current().name().unwrap_or("?"),
if red.is_ok() { "passes" } else { "fails" }, why.replace(['\\n', '\\t'], " "));
std::io::Write::write_all(&mut std::fs::File::options().append(true).create(true)
.open(std::env::var_os("SPLAT_RED_LOG").unwrap()).unwrap(), line.as_bytes()).unwrap(); }""".replace("\n", " ")
brief = lambda text: textwrap.shorten(text, 150, placeholder=" …")


@lru_cache(None)
def plain(text):
    """The code with a space for each letter of a comment or a string."""
    return WORDS.sub(lambda m: re.sub(r"[^\n]", " ", m[0]), text)


def close(code, at):
    """The end of the bracket that opens at `at`."""
    depth = 0
    for end in range(at, len(code)):
        depth += (code[end] in "([{") - (code[end] in ")]}")
        if not depth:
            return end + 1
    return len(code)


def item_end(code, at):
    """The end of the item that starts at `at`."""
    short = re.match(r"\s*(?:pub(?:\([^)]*\))? +)?(?:use|static|type|const(?! +fn))\b", code[at:])
    while at < len(code) and code[at] != ";":
        if code[at] == "{" and not short:
            return close(code, at)
        at = close(code, at) if code[at] in "([{" else at + 1
    return at + 1


def same(text):
    """The words of a check or a function, whatever its line breaks are."""
    return re.sub(r",(?=[)\]}])", "", re.sub(r"\s+", "", text))


class Source:
    """The test code of one file, and what of it the old code cannot take."""

    def __init__(self, path, text, whole):
        self.path, self.text, self.whole = path, text, whole
        self.code = plain(text)
        self.parts = [(0, len(text))] if whole else [
            (m.start(), item_end(self.code, self.after_attributes(m.end())))
            for m in TEST_ONLY.finditer(self.code) if self.code[m.start() - 1:m.start()] in ("", "\n")]
        self.functions = [(m[1], m.start(), item_end(self.code, m.end()))
                          for m in FUNCTION.finditer(self.code) if self.holds(m.start())]
        self.checks = [(m.start(), close(self.code, m.end() - 1))
                       for m in CHECK.finditer(self.code) if self.holds(m.start())]
        self.edits, self.lost = {}, {}

    def holds(self, at):
        return any(start <= at < end for start, end in self.parts)

    def after_attributes(self, at):
        while m := re.compile(r"\s*#(?=\[)").match(self.code, at):
            at = close(self.code, m.end())
        return at

    def line(self, at):
        return self.text.count("\n", 0, at) + 1

    def head_of(self, at):
        """The start of a function with its attributes and comments."""
        start = self.text.rfind("\n", 0, at) + 1
        while start and re.match(r"\s*(#\[.*\]\s*$|//)", self.text[self.text.rfind("\n", 0, start - 1) + 1:start]):
            start = self.text.rfind("\n", 0, start - 1) + 1
        return start

    def name_of(self, function, module):
        """The name of a test in the test binary."""
        around = [m[2] for m in MODULE.finditer(self.code) if m[3] == "{" and m.start() < function[1] < close(self.code, m.end() - 1)]
        return "::".join([*module, *around, function[0]])

    def is_test(self, function):
        return "#[test]" in self.code[self.head_of(function[1]):function[1]]

    def soften(self, check):
        start, end = check
        stands = self.code[:start].rstrip()[-1:] in (";", "{", "}") and self.code[end:].lstrip()[:1] == ";"
        if stands and not re.search(r"\?\s*[;.,)]|\breturn\b|\.await\b", self.code[start:end]):
            site = f"{self.path}:{self.line(start)}"
            self.edits[start, end] = BEFORE + self.text[start:end] + ";" + AFTER % site

    def cannot_take(self, at, end, code, why):
        """Leaves out the smallest part around an error, if there is one."""
        soft = next((e for e in self.edits if e[0] <= at < e[1] and self.edits[e].startswith(BEFORE)), None)
        if soft and code in OWN:
            del self.edits[soft]
            return
        function = max((f for f in self.functions if f[1] <= at < f[2]), key=lambda f: f[1], default=None)
        if function:
            name, start, stop = function
            body = self.code.index("{", start)
            while item_end(self.code, start) != close(self.code, body):
                body = self.code.index("{", body + 1)
            whole = (self.head_of(start), stop)
            if (body, stop) in self.edits:
                self.edits[whole] = "\n" * self.text.count("\n", *whole)
            else:
                words = json.dumps(f"`{name}` {UNBUILT}: {why}", ensure_ascii=False)
                rows = "\n" * self.text.count("\n", body, stop)
                self.edits[body, stop] = '{ panic!("{}", ' + words + "); " + rows + "}"
            self.lost.setdefault(name, why)
            return
        use = next((m for m in re.finditer(r"\buse\b[^;]*;", self.code) if m.start() <= at < m.end()), None)
        if not use:
            return
        after = re.match(r"\s*,", self.code[end:])
        one = "{" in self.code[use.start():at] and (at, end) not in self.edits
        where = (at, end + (after.end() if after else 0)) if one else use.span()
        self.edits[where] = "\n" * self.text.count("\n", *where)

    def write(self, copy):
        """Puts the test code in the old file, and keeps the place of each piece."""
        file = copy / self.path
        out = "" if self.whole else file.read_text()
        for start, end in reversed([] if self.whole else Source(self.path, out, False).parts):
            out = out[:start] + out[end:]
        self.pieces = []
        for at, part_end in self.parts:
            out += "" if not out or out.endswith("\n") else "\n"
            pieces = []
            for (start, end), words in sorted(self.edits.items(), key=lambda e: (e[0][0], -e[0][1])):
                if at <= start and end <= part_end:
                    pieces += [(self.text[at:start], at, True)]
                    if words.startswith(BEFORE):
                        pieces += [(BEFORE, start, False), (self.text[start:end], start, True)]
                        words = words[len(BEFORE) + end - start:]
                    pieces += [(words, end - 1, False)]
                    at = end
            for words, place, own in [*pieces, (self.text[at:part_end], at, True)]:
                self.pieces.append((len(out), len(out) + len(words), place, own))
                out += words
        self.out = out
        file.parent.mkdir(parents=True, exist_ok=True)
        if not file.exists() or file.read_text() != out:
            file.write_text(out)

    def from_copy(self, line, column=1):
        """The place in the branch of a place in the copy, or None in the old code."""
        at = sum(len(row) + 1 for row in self.out.split("\n")[:line - 1]) + column - 1
        return next((place + (at - start) * own for start, end, place, own in self.pieces if start <= at < end), None)


def modules(files, manifests):
    """For each source file: its package, its test target, its module and whether only tests have it."""
    owners = {}

    def walk(path, package, target, module, test, flat):
        if path not in files or path in owners:
            return
        owners[path] = (package, target, module, test)
        folder, text = Path(path).parent, files[path]
        mods = list(MODULE.finditer(plain(text)))
        for m in (m for m in mods if m[3] == ";"):
            around = [o for o in mods if o[3] == "{" and o.start() < m.start() < close(plain(text), o.end() - 1)]
            names = [*(o[2] for o in around), m[2]]
            own = any(TEST_ONLY.search(o[1]) for o in [*around, m])
            at = re.search(r'#\[path = "([^"]+)"\]', text[m.start(1):m.end(1)])
            base = (folder if flat else folder / Path(path).stem).joinpath(*names[:-1])
            choices = [folder / at[1]] if at else [base / f"{m[2]}.rs", base / m[2] / "mod.rs"]
            for choice in map(os.path.normpath, choices):
                walk(choice, package, target, (*module, *names), test or own, bool(at) or choice.endswith("/mod.rs"))

    for path, text in manifests.items():
        manifest, folder = tomllib.loads(text), Path(path).parent
        if "package" in manifest:
            name = manifest["package"]["name"]
            walk(os.path.normpath(folder / manifest.get("lib", {}).get("path", "src/lib.rs")), name, None, (), False, True)
            for file in files:
                if Path(file).parent == folder / "tests":
                    walk(file, name, Path(file).stem, (), True, True)
    return owners


def build(copy, command, env, sources):
    """Builds the old code with the new test code. What does not build leaves the test code."""
    # A module of `#[path = "../x.rs"]` has the dots in its name.
    place = lambda span: os.path.normpath(span["file_name"])
    for _ in range(12):
        with tempfile.TemporaryFile("w+", errors="replace") as log:
            status = run_test([*command, "--no-run", "--message-format=json"], copy, env, log, LIMIT)
            log.seek(0)
            lines = log.read().splitlines()
        if not status:
            return
        errors, moved = [], False
        for line in lines:
            message = json.loads(line).get("message") if line.startswith("{") else None
            if not isinstance(message, dict) or message.get("level") != "error" or not message["spans"]:
                continue
            code = (message["code"] or {}).get("code", "")
            why = f"{code} {message['message']}".strip()
            errors.append(why)
            for span in sorted(message["spans"], key=lambda s: not s["is_primary"]):
                while place(span) not in sources and span["expansion"]:
                    span = span["expansion"]["span"]
                source = sources.get(place(span))
                at = source and source.from_copy(span["line_start"], span["column_start"])
                if at is not None:
                    before = dict(source.edits)
                    source.cannot_take(at, at + span["column_end"] - span["column_start"], code, why)
                    moved |= before != source.edits
                    break
            else:
                errors[-1] += f" ({place(message['spans'][0])}:{message['spans'][0]['line_start']})"
        if not moved:
            break
        for source in sources.values():
            source.write(copy)
    raise Rejected("the old code does not build with the new test code:\n  " + "\n  ".join(errors[:5] or lines[-15:]))


def chosen(source, old_functions):
    """The tests that are new or changed, also through a function of the same file that they call."""
    changed = {f[0] for f in source.functions if same(source.text[f[1]:f[2]]) not in old_functions}
    calls = {f[0]: set(re.findall(r"\b\w+\b", source.code[source.code.index("(", f[1]):f[2]]))
             for f in source.functions}
    while more := {name for name, words in calls.items() if words & changed} - changed:
        changed |= more
    return [f for f in source.functions if f[0] in changed]


def compare(root, copy, base, log):
    # Names the copy's own Git data: without it Git would take the checkout around the copy.
    git = lambda *words: output("git", "--git-dir=.git", *words, cwd=copy)
    read = lambda pattern: {p: (copy / p).read_text() for p in git("ls-files", pattern).splitlines() if (copy / p).is_file()}
    owners_of = lambda files: modules(files, read("*Cargo.toml"))
    changed = git("diff", "--name-only", "--no-renames", base, "HEAD").splitlines()
    new = read("*.rs")
    new_owners = owners_of(new)
    others = {p: (copy / p).read_bytes() for p in changed
              if p not in new and "tests" in Path(p).parts and (copy / p).is_file()}
    git("checkout", "-q", "--detach", "--force", base)
    old = read("*.rs")
    old_owners = owners_of(old)
    in_tests = lambda path, owners: path in owners and owners[path][3]
    still = {owner[:3] for owner in new_owners.values()}

    sources, before = {}, []
    for path in (p for p in changed if p.endswith(".rs")):
        if path in old:
            before.append(Source(path, old[path], in_tests(path, old_owners)))
        if path not in new:
            # Old product code can still name the file, unless the module has another file now.
            if in_tests(path, old_owners) and old_owners[path][:3] in still:
                (copy / path).unlink()
        elif in_tests(path, new_owners) or path in old:
            source = Source(path, new[path], in_tests(path, new_owners))
            if source.parts or before and before[-1].path == path and before[-1].parts:
                sources[path] = source
        elif "#[test]" in new[path]:
            print(f"NOT RUN  {path}: the old code does not have this file")
    for path, words in others.items():
        (copy / path).parent.mkdir(parents=True, exist_ok=True)
        (copy / path).write_bytes(words)

    old_functions = {same(s.text[a:b]) for s in before for _, a, b in s.functions}
    old_checks = Counter(same(s.text[a:b]) for s in before for a, b in s.checks)
    new_checks = Counter(same(s.text[a:b]) for s in sources.values() for a, b in s.checks)
    fresh = new_checks - old_checks
    for source in sources.values():
        source.fresh = [c for c in source.checks if same(source.text[c[0]:c[1]]) in fresh]
        source.chosen = chosen(source, old_functions)
        for check in source.fresh:
            source.soften(check)
        source.write(copy)
    owners = owners_of({**old, **{path: source.out for path, source in sources.items()}})
    texts = {f"{s.path}:{s.line(a)}": s.text[a:b] for s in sources.values() for a, b in s.fresh}
    jobs = {}
    for source in sources.values():
        if any(map(source.is_test, source.chosen)):
            jobs.setdefault(owners.get(source.path, (None, None))[:2], []).append(source)

    shell = ["devenv", "shell", "--"] if (copy / "devenv.nix").exists() else []
    env = {k: v for k, v in os.environ.items() if not k.startswith(("OFFLOAD_INPUT", "CARGO_BUILD_", "CARGO_TARGET_DIR"))}
    results = copy / "target" / "red-checks.tsv"
    env.update(SPLAT_GUI_FAST="1", SPLAT_RED_LOG=str(results))
    seed = root / "target"
    if seed.is_dir() and not seed.is_symlink():
        seed_dependencies(seed, copy / "target", root, base, copy, [], shell, env)
    (copy / "target").mkdir(exist_ok=True)
    results.write_text("")
    tests, passes, broken = 0, 0, []
    for (package, target), group in jobs.items():
        command = [*shell, "cargo", "test", "--locked", "-p", str(package), *(["--test", target] if target else ["--lib"])]
        try:
            if package:
                build(copy, command, env, sources)
        except Rejected as error:
            broken.append(f"{package}: {error}")
            for source in group:
                source.lost = {function[0]: "its crate does not build, see the end" for function in source.functions}
        wanted = {}
        for source in group:
            for function in filter(source.is_test, source.chosen):
                tests += 1
                if package and function[0] not in source.lost:
                    wanted[source.name_of(function, owners[source.path][2])] = (source, function)
                else:
                    why = source.lost.get(function[0], "the old code does not have its module")
                    print(f"NO BUILD  {function[0]} ({source.path}:{source.line(function[1])})\n    {why}")
        if not wanted:
            continue
        offset = log.tell()
        run_test([*command, "--", "--exact", *wanted], copy, env, log, LIMIT)
        log.seek(offset)
        states = dict(TEST.findall(text := log.read()))
        rows = [line.split("\t") for line in results.read_text().splitlines()]
        for name, (source, function) in sorted(wanted.items()):
            if name not in states:
                print(f"NOT RUN  {name}: the run has no result for it")
                continue
            passed, seen, last = states[name] == "ok", {}, None
            for _, state, site, why in (row for row in rows if row[0] == name):
                last, state = site, "no build" if UNBUILT in why else state
                if seen.get(site, ("passes",))[0] == "passes":
                    seen[site] = (state, why)
            stop = None if passed else stop_of(name, text, source)
            here = stop and stop[0] == source.path and source.line(function[1]) <= stop[1] <= source.line(function[2])
            own = [c for c in source.fresh if function[1] <= c[0] < function[2]]
            for start, end in own:
                # A check that stays as it was stops the test, so the place of the stop says what it did.
                first, final = source.line(start), source.line(end)
                state = ("not reached" if (start, end) in source.edits else "passes" if passed or here and final < stop[1]
                         else "not known" if not here else "fails" if first <= stop[1] else "not reached")
                seen.setdefault(f"{source.path}:{first}", (state, ""))
            found = {state for state, _ in seen.values()}
            unbuilt = "no build" in found or stop and UNBUILT in stop[2]
            verdict = "FAILS" if "fails" in found else "NO BUILD" if unbuilt else "PASSES" if passed else "STOPS"
            passes += verdict == "PASSES"
            note = "  <- proves nothing about the change" if own else "  <- it has no new check of its own"
            print(f"{verdict}  {name}{note if verdict == 'PASSES' else ''}")
            for site, (state, why) in sorted(seen.items(), key=lambda row: (row[0].split(":")[0], int(row[0].split(":")[1]))):
                print(f"    {site.split(':')[-1]:>5} {state:<11} {brief(texts[site])}" + (f"\n{'':>12}{brief(why)}" if why else ""))
            if stop:
                after = f" after line {last.split(':')[-1]}" if last and stop[0] != source.path else ""
                print(f"    stopped{after} at {stop[0]}:{stop[1]}: {brief(stop[2])}")
    gone = old_checks - new_checks
    if gone:
        print("\nChecks of the old code that are gone or changed:")
    for source in before:
        for start, end in source.checks:
            if gone[same(source.text[start:end])] > 0:
                gone[same(source.text[start:end])] -= 1
                print(f"  {source.path}:{source.line(start)}  {brief(source.text[start:end])}")
    print(f"\n{tests} new or changed tests, {passes} of them pass on the old code.")
    if broken:
        raise Rejected("\n".join(broken))


def stop_of(name, text, source):
    """The file, line and words of the panic that ended a test."""
    found = re.findall(rf"^thread '{re.escape(name)}'(?: \(\d+\))? panicked at (\S+?):(\d+):(\d+):\n(.*)", text, re.M)
    if not found:
        return None
    path, line, column, why = os.path.normpath(found[-1][0]), *found[-1][1:]
    at = source.from_copy(int(line), int(column)) if path == source.path else None
    return path, int(line) if at is None else source.line(at), why


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("base", help="the branch or commit that the work goes to, for example origin/main")
    args = parser.parse_args()
    try:
        root = Path(output("git", "rev-parse", "--show-toplevel", cwd="."))
        base = output("git", "merge-base", args.base, "HEAD", cwd=root)
        copy = root / "artifacts/screenshots/red/on-base"
        copy.parent.mkdir(parents=True, exist_ok=True)
        signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
        if copy.exists():  # A run that was killed left it.
            shutil.rmtree(copy)
            output("git", "worktree", "prune", cwd=root)
        output("git", "worktree", "add", "--detach", copy, "HEAD", cwd=root)
        try:
            with (root / "artifacts/screenshots/red-on-base.log").open("w+", errors="replace") as log:
                compare(root, copy, base, log)
        finally:
            output("git", "worktree", "remove", "--force", copy, cwd=root)
    except (Rejected, OSError, subprocess.TimeoutExpired) as error:
        print(f"No answer: {error}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
