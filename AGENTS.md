# Splat: notes for agents

Splat is a Rust and GPUI desktop app for D&D DMs. These notes hold only what you cannot find by looking.

## Where things are

- Code checks and commands: [Check a change](docs/development.md#check-a-change). Run Rust and app checks
  through `devenv shell -- <command>`.
- UI rules: `docs/design-system.md` is the source of truth. When your change alters what it says, change it in
  the same PR. Colours, sizes and type come from tokens (`src/design/lint.rs`). Pages build from the kit
  (`src/gui/kit/`); `docs/design-system.md` (Widgets) says which part to use.
- Domain words: `CONTEXT.md`. UI text is plain English in short, active sentences.

## Maintain the kit as you work

Before changing a control, layout or interaction, find its owner in the
[kit index](docs/design-system.md#choose-a-kit-part). Read the part and search other pages for
the same behaviour, including copies with different names.

1. Compose existing parts when they fit. A page can change without a kit edit.
2. Fix a shared defect in the part and check all callers. If a page has to undo a kit effect
   (for example, restore the scroll position after selecting a row), check the kit API first.
3. Improve the default when the rule applies to all callers. When callers need different
   behaviour, expose the smallest explicit choice and preserve the default for the others.
4. When a second caller needs a local pattern, move the common behaviour into the kit and
   use it in both places. Add a new part only when existing parts cannot express the control.

The kit owns shared sizing, presentation, focus and input. Pages supply data, decisions and
actions. For a local variation, name the requirement that differs. When shared behaviour
changes, update the kit index, the part's row in [The kit](docs/design-system.md#the-kit)
and the relevant [gallery example](docs/development.md#kit-gallery). When a repeated bypass
has a reliable signature, extend the design lint and test both the bypass and a valid use.

## Data integrity

The data is a folder of Markdown notes. One DM uses Splat on it, edits the notes by hand, and may sync them
(Obsidian Sync), so a file can change at any time. Splat gives the three guarantees below. Design and review
to them, and to no stricter bar.

- **Splat keeps words it did not write.** It replaces a file only while the file still holds the bytes Splat
  read. When the file holds other bytes, Splat keeps them and says so. Line endings are not words: Splat
  reads `\r\n` as `\n`, and a note that Splat saves has `\n` line endings. When a file changed under an
  unsaved edit, Splat merges nothing: it keeps both versions, and the DM chooses. Splat's own updates (a
  fight's round) are made again on the new file and never ask.
- **A wrong file stops only itself.** A note that does not parse, a second copy of a note (a sync conflict
  can leave two files with one id) and a mistyped field are ordinary states. Splat names the file, blocks
  only what that file can affect, and keeps the rest of the campaign working.
- **Saved work stays saved.** Write each file whole (a temporary file, then a rename). A crash can lose
  edits since the last write. Save the DM's words automatically after 2 seconds idle or within 10 seconds
  of the first unsaved edit, whichever comes first. A minute is the outer limit. Judge unfinished work by
  what the DM would have to recreate. Keep text and large forms as a
  [local draft](docs/design-system.md#keeping-a-draft) through a close or crash, even with an invalid
  value. A short value that the DM can enter again in a moment (a name, a folder, a number, a menu
  choice) need not survive a close. Recovery never submits an action.
  Keep credentials out of drafts. Searches and temporary commands can wait for the DM to act.
  Ask before closing only when the DM could lose work or an operation needs a decision.
- **Words that go can come back.** Before Splat replaces or removes a file or a draft, it keeps the old
  version for 30 days in the [history](docs/data-integrity.md#the-history) on this computer. The DM finds it in
  **Settings**, **Earlier versions**. When the history has a fault, an ordinary save goes on and the rail says
  so. A delete for good, an Undo and a chosen overwrite of an outside edit stop. A recording and a file
  larger than 32 MB have only the Trash.
- **Accepted limits.** A crash can take about one second of typing in a field that has a draft. A mistake in
  Splat can take nothing for good within 30 days. A change that makes either limit worse needs the owner’s yes.
- **Not guaranteed:** an operation over several files that is whole after a kill (it needs no journal and
  no recovery); two people in one campaign at the same time; a file made to mislead Splat; a kill together
  with an outside change; a folder change that the system cannot confirm after a write. A review finding
  needs a path that one DM, an editor and a sync tool can take.
- **Sort an edge case by what it costs the DM.** A: it can lose the DM's words, and the history cannot give
  them back. Make it impossible by structure, else handle and test it. B: it gives a wrong result, or it takes
  words that the history has. Use the one shared answer: stop, keep both versions, name the file. C: it needs two faults at once, a race of milliseconds, or input that no
  DM types. Write no code and no test for it, and remove such code when you find it.

## Risk-based defect triage

Use the shared `defect-triage` skill when ranking UX findings or reviewing product faults.
Apply the classes below first. Use a DM's preparation or play session as the work period.
State the mode and cutoff. Combine reports of the same effect on the same task. Keep separate
ratings for different effects of a shared control.

- **A** always blocks. Protect the DM’s words even if the fault is rare or predates the change.
  Words that the DM can take from **Earlier versions** are B, and the cutoff applies. A fault in the
  history itself, or a way around it, is A.
- **B** covers wrong results and friction the DM can encounter. In a review apply the cutoff
  to faults the change introduces, makes worse or claims to fix. Report unrelated existing
  faults separately. In an audit include existing faults across the requested workflows.
- **C** stays out of triage. Follow [Data integrity](#data-integrity).

If the skill is unavailable, multiply **occurrence × damage × recovery difficulty**.
Block an affected change at **≤4 in normal development (default) and ≤8 in polish**.
Any zero blocks, even minor friction every session.

| Score | Occurrence | Damage | Recovery difficulty |
| ---: | --- | --- | --- |
| 0 | Every session | Loss of the DM’s work | Recovery is impossible |
| 1 | Often | Significant error, wrong target or blocked task | Hard to notice or correct |
| 2 | Sometimes | Interrupts the task or forces a workaround | Takes several steps |
| 4 | Rare | Minor inconvenience or visual flaw | An obvious retry or Undo suffices, or no action is needed |

Reproduce the fault or trace it in the source. Record the factors, product, reason and decision.
Keep uncertainty out of the arithmetic. State any uncertain assumption and plausible alternative
score. Only when the alternative changes the decision does the lead need an independent rating
of the disputed factor. Record why the lead chose the final rating.

Track deferred faults in issues with the steps and the effect on the DM. Prioritize a score
of 8 for polish, plan improvements at 16 and keep 32 and 64 in the backlog. The cutoff does
not waive a task requirement or a required check.

## What Splat is built for

Use these to decide what a design must cover and what a review may ask for.

**Scale.** Design for a campaign of this size, and stay fast at it:

| Kind | Count |
| --- | ---: |
| Sessions | 1,500 |
| World notes | 20,000 |
| Encounters and groups | 10,000 |
| Timeline events | 30,000 |
| Sheets | 80 |
| Library notes | 100,000 |

With n the count of a kind: a frame where nothing changed costs O(1) in n. A scroll, or a change to one
row, costs O(rows on screen). A search costs less than O(n): it reads an index, not every note, and the
index follows a change in O(changed notes). A load or a sort may cost O(n log n), once at the change and
never on each frame. Nothing costs O(n²). A list that stays small (packages, the rows of one review, the
creatures in one fight) is exempt, and needs no test for it.

- **Archives are spare copies, not data.** A `.splat-archive` file may be deleted at any time, by the DM or
  by a clean-up. Nothing depends on one being there, and no design has to scale with their number.
- **Input.** English first. Text in other scripts through an input method comes second: composed text lands
  where the DM composed it and is saved, and nothing more is required.
- **Screen.** One window for now. Keep its state out of process-wide state. Support mouse and keyboard.
  Design at 1920 × 1080. Support the 960 × 640 minimum, the 1200 × 800 default, and half or all of
  a 1080p or 4K screen. [Use the available space](docs/design-system.md#use-the-available-space)
  to show more useful content and reduce scrolling as the window grows.
- **Keyboard.** The more often the DM touches a surface during play, the more it needs: on the run page,
  Lookup and the note editor, every action has a key path and the common ones a shortcut. Everywhere else
  each control is reached by Tab and acts on Enter or Space, or by the keys its context gives (arrows in a
  list or a menu). A control that only the mouse reaches is a gap: name it in the PR.
- **No earlier version is a reference.** Splat was once drawn with another UI library. That is history, not
  a bar. Say what a missing feature is by what the DM needs, and write no name, comment, test or doc that
  points at the earlier app.
- **Undo.** Ctrl+Z takes back the latest action across pages. Ctrl+Shift+Z puts it back. A focused text field
  and a running fight keep their own histories. If the page or panel is hidden, name the change before
  acting on a second press. An Undo button takes back the named action. Preserve unrelated changes and
  the DM’s exact words. Refuse with a reason when that is unsafe. The history ends when the campaign
  changes or closes. Ask first for an action that has no Undo.

## Saved formats

**Setting: `advance once`.** The owner changes this line; the other value is `keep reading`.

- `advance once`: a change to a saved format (a note's fields, `Package.md`, a run file, the UI state)
  converts the existing campaigns one time, and the code reads the new form only. Say in the PR how a
  campaign gets converted.
- `keep reading`: every form that was on `main` stays readable. A change adds reading code for the old form
  and a test with an old file.

## Fix a fault so it cannot come back

In this order: change the structure so the fault cannot be written (one owner, one path, one function); else
make it a type (a value that only the right code can make); else ban it at compile time (Clippy, the design
lint); a test for the one case comes last. Give an object that has modes an explicit state machine: one
enum for its states and one function for its moves, in place of flags that can disagree.

## Choose code checks

1. Start with the diff that will merge. Code checks apply to changes that can affect a build, program,
   generated output or test. Include the config, lockfiles, assets, content and fixtures those paths
   read. Review prose and comments on their own merits when they have no such effect.
2. Trace each change through callers and dependencies wherever inputs, outputs or effects can change.
   Follow imports, calls and build rules. Also follow shared files, generated output, schemas, saved
   data, environment settings and commands that call a tool. Check both paths for a move and the
   old path for a deletion.
3. Stop at an interface only when you can prove the change has no effect on the other side. Use
   source evidence or a comparison that covers the supported contract, including errors and side effects
   where relevant. A matching signature or one passing case is insufficient. If proof is missing, keep tracing.
4. Run the checks for every domain the trace reaches on the proposed merge source. In the PR, record
   what you traced, why you stopped at each boundary and which checks ran.

## Schedule full checks

For a stack or trial merge, the lead assigns one owner per full suite. Each suite depends on
every unmerged change in its proposed base, even one added only to predict merge order.

- Keep unrelated changes out of each other’s bases so their suites can run in parallel.
- List the unmerged changes in each base. Run focused checks while any of them is under test,
  review or repair. Start the full suite as soon as the base contains each change as merged
  or at the current revision that passed its required checks and review. Finish the suite
  before requesting review of the change under test.
- If a change needs repair, drop obsolete queued runs that include it. Update each dependent
  base once the repairs to changes in that base pass checks and review. In a stack A → B → C,
  if A and B need repair, update B after A passes, then C after B passes.
- When the base moves, repeat the [dependency trace](#choose-code-checks) and all affected checks.
  A squash preserves a pass when the tested tree and check inputs still match.

## Before you ask for review

Apply the rules below to the code and checks your trace reaches.

- **Layout changes.** For each changed layout, use [the six window sizes](docs/development.md#test-a-layout)
  for the same populated state. Assert what improves as width and height increase. Compare the captures
  side by side. In the PR, say what the DM gains from 1200 × 800 to 1920 × 1080 and then to 3840 × 2160.
  Explain any point where the benefit stops. An interaction test can run at one size.
- **Captures are not a gate.** `devenv shell -- gui-test` writes the GPUI pages' captures to
  `artifacts/screenshots/gpui/`, and no test compares them. Look at every capture your change can affect, at
  each size it is taken. An app control or text over a splitter or scroll bar is an app fault; fix the
  clearance. Look at a new or wider menu at the narrowest size yourself. A layout test captures all six
  sizes. A workflow test captures the size it runs at, and any other size where one of its steps looks or
  acts differently. Use each capture name once, so no capture overwrites another.
  Use [the capture review tool](docs/development.md#review-captures-together) for labeled sheets,
  clipping reports and changed regions. Use `shell.expect_unclipped(name)` to check a whole control.
- **A test must be able to fail.** For a bug fix, run the new and changed tests once on the old product code
  ([`scripts/red_on_base.py`](docs/development.md#red-runs) does it and gives a result for each new check).
  At least one must fail, at an assertion about the bug; name it in the PR. Plant no other faults. Read each
  new check, and each one whose setup you edited, and ask which fault would leave it green. Watch for a
  filtered assertion that passes on an empty match, an assertion that reads state before `settle()` lets the
  change land, and a fixture changed so that a check passes.
- **Extend a test before you add one.** When an existing test has the same setup, add the case or the
  assertion there.
- **A gate gets weaker only on purpose.** Delete or loosen an assertion, add `#[ignore]`, or move a check to
  report-only only when the task asks for it. Then say in the PR which fault the old check caught and what
  catches it now, or that the task chose to drop it.
- **State belongs to one object.** When a change clears or replaces a result, an Undo, a draft or cached state,
  ask whose it was: another note's, another reader's, an older action's. Walk each entry point (keyboard,
  search, drag, repair, Undo, a background timer) against each risk state (unsent text, an outside edit, a
  moved or unreadable file, two faults at once). For a result that stays on screen and for an Undo, name the
  owner and the event that ends it. Then test A, an unrelated B, and Undo of A: B's change stays, and A's words
  on screen go back together with A's data.
- **A rule fixed for one caller is not fixed.** Grep the shared helper and local copies of it, and fix every
  caller in the same change. Another screen that shows the same thing is also a caller: a list row and its
  pane, a preview and the live view. A new kit part or check that replaces an old path does the same: grep the
  old path, and list each caller in the PR as moved or as a named gap. Two checks of one condition (a
  result's end and its Undo) call one function.
- **A ban is a list, not a proof.** `clippy.toml` holds the paths that a design part replaces (kept results,
  checked words). A path that goes around a part and is not listed is found by review: add it in
  the same PR.
- **Layout rules that keep getting broken.** Keep every target at least 24 px and clear of splitters.
  Use `kit::button::line` for one or more actions at the text edge and `flush_line` where there is no gutter.
  Choices after a message start at its text, safe first, with exactly 16 px (`L`) before a destructive one.
  Nothing that grows with the content runs every frame.
- **A raised lint count is a decision.** `src/design/lint_allowlist.txt` counts can only shrink on their own, but a
  change that raises a count and its allowance together passes the test. Say in the PR why each raised line is
  needed (a straight apostrophe in file content, a phrase outside its owner), or remove the use.
- **GUI tests.** A focused run (`devenv shell -- gui-test gui::pages::<page>`) covers every page the change can
  affect. [Combine filters and reuse a full run](docs/development.md#gui-tests) on the same source.
  A shell's ids and dice come from a hash of its name (`first_uuid` in `src/gui/harness.rs`). Renaming
  it gives it new ids and dice.
  When the capture harness changes, use [the repeatability check](docs/development.md#check-that-captures-repeat)
  for the full GUI run. It compares two runs of the same source.
- **Headless rendering.** A shell starts its renderer on the first pixel read. Use `capture` or
  `capture_layout` for review pictures. With `gui-test --fast` they still check layout and skip the PNG.
  For a pixel assertion, use `screenshot` or `capture_pixels`. These render in both modes.
