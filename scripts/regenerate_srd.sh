#!/usr/bin/env bash
# Regenerate every SRD note from the pinned PDF, re-pinning reviewed specs when only formatting moved.
set -euo pipefail
# The restore below would delete an unstaged edit. A line with only a new pin is work of this script.
if ! git diff --quiet -I '^ *source_sha256: [0-9a-f]{64}$' -- scripts/srd_inputs; then
    echo "scripts/srd_inputs has edits that are not staged. Stage them with git add, then run this again." >&2
    exit 1
fi
cargo build --locked --bin format-notes
python3 scripts/import_srd.py --pdf builtin/srd-5.2.1.pdf
# The pins of the last run go back to the committed notes, which the next step compares.
git checkout -- scripts/srd_inputs
python3 scripts/repin_srd_sources.py HEAD
python3 scripts/convert_srd_definitions.py > /dev/null
python3 scripts/import_srd.py --pdf builtin/srd-5.2.1.pdf --check > /dev/null
python3 scripts/convert_srd_definitions.py --check > /dev/null
echo regenerated
