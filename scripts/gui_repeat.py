#!/usr/bin/env python3
"""Run the same GUI tests twice and fail if their captures differ."""

import argparse
from pathlib import Path
import subprocess
import tempfile

from gui_review import captures, review


def repeat(folder, filters):
    def run():
        # A successful test filter with no captures leaves the old manifest in place.
        manifest = folder / "captures.jsonl"
        manifest.unlink(missing_ok=True)
        subprocess.run(["gui-test", *filters], check=True)
        records = captures(folder, require_manifest=True)
        if not records:
            raise ValueError("the GUI tests produced no captures")
        return records

    first = run()
    with tempfile.TemporaryDirectory(dir=folder.parent) as previous:
        before = Path(previous)
        for name in [*first, "captures.jsonl"]:
            (folder / name).rename(before / name)
        run()
        # Keep the second run and its review, including both sides of each changed region.
        out = Path(tempfile.mkdtemp(prefix="repeat-", dir=folder.parent)) / "review"
        rows = review(folder, out, before)
        differences = [row for row in rows if row["status"] != "unchanged"]
        if differences:
            for row in differences:
                print(row["status"], row["capture"], row["details"], row["test"])
            raise ValueError(f"{len(differences)} GUI captures differed between runs")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("filters", nargs="*", help="optional GUI test name substrings")
    args = parser.parse_args()
    try:
        repeat(Path("artifacts/screenshots/gpui"), args.filters)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error)) from None
