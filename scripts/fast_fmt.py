"""`cargo fmt` for this workspace, one file at a time.

`cargo fmt` gives rustfmt every crate in one process, which reads all files on one thread. This
gives rustfmt each file on its standard input, several at once, and skips a file whose exact
bytes the same rustfmt already passed. The arguments are `--check` and `--all`; the `cargo`
wrapper in devenv.nix sends every other call to Cargo.
"""
import difflib
import hashlib
import json
import os
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import tomllib


def rust_files(root):
    listing = os.environ.get("OFFLOAD_INPUT_LIST")
    if listing:  # an offload worker's copy has no git directory
        names = Path(listing).read_bytes()
    else:
        names = subprocess.run(
            ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard", "*.rs"],
            cwd=root, check=True, stdout=subprocess.PIPE).stdout
    found = {os.fsdecode(name) for name in names.split(b"\0") if name.endswith(b".rs")}
    return sorted(name for name in found if (root / name).is_file())


def edition_of(folder, root, known):
    if folder not in known:
        manifest = folder / "Cargo.toml"
        if manifest.is_file():
            known[folder] = tomllib.loads(manifest.read_text())["package"]["edition"]
        elif folder == root:
            sys.exit("fast_fmt: no Cargo.toml above a Rust file")
        else:
            known[folder] = edition_of(folder.parent, root, known)
    return known[folder]


def write_whole(path, data):
    handle, name = tempfile.mkstemp(dir=path.parent, prefix=".fmt-")
    with os.fdopen(handle, "wb") as out:
        out.write(data)
    if path.exists():
        shutil.copymode(path, name)
    os.replace(name, path)


def run(root, check):
    rustfmt = os.path.realpath(shutil.which("rustfmt"))
    settings = [rustfmt]
    for name in ("rustfmt.toml", ".rustfmt.toml"):
        if (root / name).is_file():
            settings.append((root / name).read_text())
    editions = {}
    record = root / ".devenv" / "formatted.json"
    try:
        passed = set(json.loads(record.read_bytes()))
    except (FileNotFoundError, ValueError, TypeError):
        passed = set()

    def one(name):
        """The digest to record, and what to print about the file. No digest (None) is a failure."""
        path = root / name
        edition = edition_of(path.parent, root, editions)
        before = path.read_bytes()
        digest = hashlib.sha256(repr((settings, edition, before)).encode()).hexdigest()
        if digest in passed:
            return digest, ""
        done = subprocess.run([rustfmt, "--edition", edition], cwd=root, input=before,
                              stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        if done.returncode:
            return None, done.stderr.decode(errors="replace").replace("<stdin>", name)
        if done.stdout == before:
            return digest, ""
        if check:
            return None, "".join(difflib.unified_diff(
                before.decode().splitlines(True), done.stdout.decode().splitlines(True),
                name, name + " (formatted)"))
        if path.read_bytes() != before:
            return None, f"{name}: changed while rustfmt read it. Not formatted; run it again.\n"
        write_whole(path, done.stdout)
        # rustfmt can want a second pass over its own output. Only bytes that came back unchanged
        # go into the record.
        return "", ""

    with ThreadPoolExecutor(min(8, os.cpu_count() or 1)) as pool:
        results = list(pool.map(one, rust_files(root)))
    now = {digest for digest, _ in results if digest}
    if now != passed and record.parent.is_dir():
        write_whole(record, json.dumps(sorted(now)).encode())
    sys.stderr.write("".join(text for _, text in results))
    return 1 if any(digest is None for digest, _ in results) else 0


if __name__ == "__main__":
    if set(sys.argv[1:]) - {"--check", "--all", "--"}:
        sys.exit("usage: fast_fmt.py [--all] [--check]")
    sys.exit(run(Path(__file__).resolve().parents[1], "--check" in sys.argv[1:]))
