---
name: splat-review
description: Splat code review of a PR, branch, commit or diff. Use it whenever someone asks to review, check, approve or merge a Splat change.
---

# Splat review

Review the change as the lead who must merge it. Another agent wrote it and may be wrong. Report only what
you can show. Read source at the reviewed commit, list the author's claims, and test each against the code.

## What this repository's reviews most often missed

- **Use of space.** For each changed layout, what does the DM gain from 1200 × 800 to 1920 × 1080,
  and then to 3840 × 2160? Compare the same populated state side by side at all six sizes in
  `docs/development.md` (Test a layout). Check width and height separately. Look for scrolling,
  cut-off text or hidden controls that the spare room could remove. Check that the test measures
  useful content across sizes and that any limit has a reason, such as readable line length.
  Report missing sizes, missing proof and unexplained limits as required repairs.
- **Captures are not a gate.** `devenv shell -- gui-test` writes the GPUI pages' captures to
  `artifacts/screenshots/gpui/`, and no test compares them. Look at each capture the change can affect, at each
  size it is taken. An app control or text over a splitter or scroll bar is an app fault. For a new or wider
  menu, look at its capture at the narrowest size, or work out from source where it sits at that width.
- **A proof must be able to fail.** For each new check, and each existing check whose setup the change edited,
  ask whether it would also pass on the old code or with the fault put back. Look for filtered assertions that
  pass on an empty match, `expect_same` with no asserted change before it, and a fixture changed so that a
  check passes.
- **A gate gets weaker only on purpose.** For each deleted or loosened assertion, new `#[ignore]`, or check
  moved to report-only, name the fault it caught and what catches it now. If the task asked for the change (a
  test simplification, a removed feature), confirm that the remaining check still fails on that fault, and list
  any coverage the task chose to drop as a known limit. A weakening that the task did not ask for, or that the
  PR does not state, is a BLOCK.
- **State belongs to one object.** When a change clears or replaces a result, an Undo, a draft or cached
  state, ask whose it was: another note's, another reader's, an older action's. Walk each entry point (keyboard,
  search, drag, repair, Undo, a background timer) against each risk state (unsent text, an outside edit, a
  moved or unreadable file, two faults at once). For a result that stays on screen and for an Undo, name the
  owner and the event that ends it. Then walk A, an unrelated B, and Undo of A: B's change stays, and A's
  words on screen go back together with A's data.
- **Kit ownership.** For each changed interaction or layout, check “Choose a kit part” in
  `docs/design-system.md`, the part and equivalent controls on other pages. BLOCK when a page
  recreates kit behaviour, adds a second implementation of a reusable interaction, or works
  around a shared fault that remains in the kit. Cite the existing API or both implementations
  and show which rule they share.
  Accept composition and local choices that serve a distinct requirement. A possible future
  caller alone is no reason to demand a new abstraction.
- **Shared rules.** Check all callers and local copies. Look at every screen that shows the
  same thing, including a row and its pane, a preview and the live view.
- **Layout rules reviewers keep finding broken:** every target at least 24 px and clear of splitters; a quiet
  action that starts a line uses the kit’s row alignment; choices after a message start at its text, safe first, with
  exactly 16 px (`L`) before a destructive one; tokens only; nothing that grows with the content runs every
  frame.

## Report

```
MERGE <head> or BLOCK <head> — one sentence with the reason.
Evidence: what you read (diff range, gate log, report) and what was missing.
Review mode and cutoff.
Findings (at most five, blockers first, then lowest score first), each:
  file:line — what a DM loses or sees. CONFIRMED | PLAUSIBLE, traced from source | seen in capture.
  For product faults give the class and decision. For B show occurrence × damage × recovery difficulty and the score.
  If uncertain, give the assumption and alternative score. Flag a change of decision for independent review.
  Walk-through: start, action, result. Smallest fix. The check that goes red.
Required repairs: numbered, only what must change before merge.
Known limits: non-blocking notes, one line each.
```

For the check that goes red, extend an existing test that has the same setup before you ask for a new one.

For product findings use `defect-triage` with [Splat's classes and fallback](../../../AGENTS.md#risk-based-defect-triage).
Compare the same steps on the base. Put deferred and unrelated existing class B faults under
Known limits with steps for an issue. Withhold approval until the lead resolves any disputed cutoff.

Return BLOCK for a blocking finding, another required repair or missing proof. An undeclared weaker
gate, a false claim on a save or state path, or a proof that cannot fail still blocks independently.
Return MERGE only when no required work remains. List optional suggestions separately.
