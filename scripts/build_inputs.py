"""Check Cargo's timestamp assumptions under the offload checkout lock."""
import json
import os
from pathlib import Path
import subprocess
import sys
import time


def prepare(root, listing):
    target = root / "target"
    if target.is_symlink() or any(os.environ.get(key) for key in (
        "CARGO_TARGET_DIR", "CARGO_BUILD_TARGET_DIR", "CARGO_BUILD_BUILD_DIR"
    )):
        sys.exit("Splat offload needs the checkout's own target directory")
    # Let Cargo create the directory and mark it as a cache. A later build
    # with no receipt will treat those first outputs as unverified.
    if not target.is_dir():
        return
    stamp = target / ".splat-inputs.json"
    try:
        previous = json.loads(stamp.read_bytes())
    except (FileNotFoundError, ValueError):
        previous = {}

    # Linux ctime changes even if an editor restores both bytes and mtime.
    # An intervening build without this check can have used different bytes.
    current = {}
    earliest = None
    for item in listing.read_bytes().split(b"\0"):
        if not item:
            continue
        name = os.fsdecode(item)
        info = (root / name).lstat()
        current[name] = [info.st_ino, info.st_ctime_ns]
        if previous.get(name) != current[name]:
            if earliest is None or info.st_mtime_ns < earliest:
                earliest = info.st_mtime_ns

    # Cargo trusts mtimes relative to its outputs, not to the previous check.
    # An input can even change between that check and the end of a build.
    # A deleted input needs no rule: Cargo rebuilds what read the file or its folder.
    reason = None
    if not previous:
        reason = "no record"
    elif earliest is not None and any(
        (Path(folder) / name).lstat().st_mtime_ns >= earliest
        for folder, _, names in os.walk(target)
        for name in names
    ):
        reason = "old timestamp"
    if reason:
        # devenv hides this script's output when it succeeds, so keep a record.
        with open(target / ".splat-cleans.log", "a") as log:
            print(time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), reason, file=log)
        subprocess.run(["cargo", "clean", "--locked", "--workspace", "--target-dir", target],
                       cwd=root, check=True, env=dict(os.environ, CARGO_BUILD_BUILD_DIR=str(target)))
    if current != previous:
        tmp = stamp.with_suffix(".tmp")
        tmp.write_text(json.dumps(current))
        tmp.replace(stamp)


if __name__ == "__main__":
    prepare(Path(os.environ["DEVENV_ROOT"]), Path(os.environ["OFFLOAD_INPUT_LIST"]))
