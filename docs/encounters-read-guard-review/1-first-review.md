BLOCK — Closing a restored fight can put its old state back in the encounter list, and the ended-roster check passes with the cache removed.

P1 2 · P2 3 · P3 2

## Evidence

Reviewed all 16 files in `git diff origin/main...gpui/fu-run`, from `4fe99e8ad` to `8965ae837` (+627, −157). The branch worktree was clean. Compared the changed paths with the follow-up commit messages and the egui implementation at `c561881e9`. The branch gate log records passes for formatting and both Clippy commands at this head. The workspace test command had started when I inspected the log. I did not build, run tests, or edit code.

I inspected 38 existing GPUI captures across the six requested scenarios, plus the long-name strip capture. I compared the affected regions with the supplied egui captures where available. The directory has 1200×800 egui references, no 960×640 counterparts, and no same-name `run-arrivals` reference. The corresponding egui `run-add-creature` pictures show that panel. The GPUI narrow samples are encounter list, saved roster, effects on turn, and made-up creature needing HP. Their changed controls appear clear of the scroll and splitter lanes. Read-density buttons set both height and minimum width to 28 px. The screenshots show painted words, not exact hit boxes. The long-name strip picture shows Library with a run open, not the narrow live conflict header.

| Author's item | Result of tracing the change |
| --- | --- |
| 1. Sync notices | Both the live notice and the header use `kit::Message`. Its word/action band gives Log a 16 px gap. The old live code used a 4 px gap between the words' box and Log, so the new geometry assertion distinguishes it. The new full name has a production accessibility fault in finding 4. |
| 2. Ended roster | It has its own cache and counts calls that build visible rows. Width, height, order, current turn, participant names, HP, conditions, side, stat changes, sync and badge facts enter the key. Adding, removing or moving a row changes the inputs. There is no folded-group state in the final list. Fonts and text sizes are fixed theme tokens in this build. Each final row is built from the current order, and the final view does not install the live row-select handler. The key scan, deep clone of the plan, and span construction still visit the full roster on a quiet frame. Finding 2 concerns the claimed proof. |
| 3. Preview roll | The dice and dropped faces reach each preview total's hover. The formatter can also print the old bonus for a supplied changed roll. Finding 3 traces the real sources of those rolls. |
| 4. Ctrl+S | The test starts with a dirty draft, opens the root close prompt, sends Ctrl+S and checks the draft stays dirty. It closes the prompt and proves the same key saves. A menu-only guard in `src/gui/mod.rs:465` would allow the first save. |
| 5. Reads and writes | Once a snapshot exists, a draft save marks the one outstanding receiver. A group save or a draft that writes groups installs a new receiver after the write. A creature save, a group or encounter removal, and their disk-restoring Undos synchronously reload and drop the receiver. Run close, delete, Undo delete, and the Sessions request to refresh runs all reach `read_runs_again`. An open run supplies its live facts over its saved row, including after End or Undo. An outside-file notification replaces the receiver. A marked result starts a fresh full read, so the guard can throw away a result that already saw a save without losing its other disk changes. On campaign switch, reload replaces the receiver and clears the mark before polling. A dirty previous campaign retains ownership and the Encounters page shows the campaign mismatch. Finding 1 covers the first read. |
| 6. Setup places | The ordinal map is local to one render. The next render rebuilds it for the current order, so a displayed place cannot retain an older row or width. It is display-only. The existing Setup controls still capture indices, and tie-move captures order positions. No press handler is stored in the new map. Finding 6 covers a second lookup of the very same place. |
| 7. Run header | Ordinary party sync-off stays on one line at 960. At 1200 the pictured reminders shorten to a pin and count. The added geometry check detects the old overlap with the roster, but does not check the content of the reminders or a long conflict name. See finding 5. |
| 8. Encounter roster | The final missing-entry part now draws its warning icon before its words. Rows reserve the widest Edit/Replace action slot. The narrow saved-roster capture and the mixed Edit/Replace capture show the actions aligned and clear of the bar. The old far-edge facts column and removal of the reserved action slot break the respective geometry checks. See finding 7 for the frame cost. |
| 9. Test waits | Lookup waits on the actual two receivers and returns their results to the ordinary poll. The group save starts a real full read. While it is pending, `ledger_data` uses the existing snapshot, each Edit action captures the group's file path, and `list_act(OpenGroup(path))` opens that path from disk. Installing the same campaign's refreshed snapshot does not clear an open group. The loot suggestion captures its table key. I found no dispatch by a stale list index on either path. The added wait excludes a press during refresh, and the ledger can move when fresh data changes its measured columns or rows. The flake counts do not establish the cause of the missed click. |
| 10. Kit options | Only `Message::whole` is new in this merge diff, in `src/gui/kit/outcome.rs`. Its default is `None`. `Stepper::signed` and `on_enter_or_leave` are on main already, and this branch documents them. I found no stepper implementation change, deleted assertion or new ignore in the merge diff. |

## Findings

### 1. P1 — An ended fight can return to In progress after restart

`src/encounters.rs:4998` — **CONFIRMED from source.** Splat restores the open run before the first frame (`src/lib.rs:345`). The Run page needs only the run, so it is usable while the first Encounters snapshot is pending. Let that worker read the running fight at `src/encounters.rs:2665`, and delay delivery. End and close the restored fight. Close saves the file and removes the live run. Its call to `read_runs_again` returns on the empty snapshot before reaching the new mark at line 5010. The old receiver can then install its unfinished row at line 4524. The ledger puts that row in In progress and offers Resume until another read. The file itself still contains the ending.

**Smallest fix and check.** Mark the outstanding same-campaign read at entry to `read_runs_again`, before the empty-snapshot return. Apply the same ordering to a successful draft save so invalidation does not depend on being able to patch a resident snapshot. Extend `a_read_made_now_ends_the_older_read_in_flight` with a restored run, no snapshot and a controlled receiver. Hold the pre-ending result, end and close the run, then deliver it. Assert that no unfinished row appears and that the replacement read supplies the ended row. The current code accepts the old result and schedules no replacement.

### 2. P1 — The ended-roster check passes when every frame fits all 300 rows

`src/gui/pages/run/captures.rs:1165` — **CONFIRMED from source.** The fit counter increments in `plan_cached` only, at `src/gui/pages/run/roster.rs:249`. Restore the original direct call to `roster::plan` in the ended view, keeping the new visible-row counter. Ten forced frames do ten complete fits. The fit counter stays exactly where the test sampled it, and the existing virtual list still builds fewer than 80 elements. Both assertions pass. The author's cache-clearing mutation exercises a different path.

**Smallest fix and check.** Move the counter into the actual fit function. Extend `run_large_roster` to see the first final fit, then no additional fits on quiet frames. Restore the original direct call to verify this same assertion goes red. Keep the visible-row check independent.

### 3. P2 — No preview that the DM can roll contains “changed from +4”

`src/rolls.rs:864` — **CONFIRMED from source.** Every Reader preview passes zero attack and damage changes to `make`. Only a nonzero change sets `changed_from`. Rolling the modified participant's attack in Run takes the other route at `src/lib.rs:1015`, and the new tile formatter explicitly excludes a run roller at `src/rolls.rs:1653`. A +4 attack with a +1 run adjustment can therefore produce the tested words only in the constructed formatter fixture, not on the preview the DM can hover. The egui preview also passed zero changes. Its formatter supported this input, but that alone does not establish the claimed user-visible behavior.

**Smallest fix and check.** Keep ordinary previews unmodified. Use the kept, adjusted roll for the hover on the run result that actually displays it, or narrow the completion claim to formatter parity and keep the visible run-roll gap open. For the visible fix, extend `run_rolls` to roll the adjusted participant's attack through its tile and target, then inspect the displayed total's tooltip for the rolled dice and the +4 to +5 change. Removing that UI binding must fail the check.

### 4. P2 — The full sync notice and the roll's Log wording have no production accessible name

`src/gui/kit/outcome.rs:130`, `src/gui/pages/reader/entry/tiles.rs:125` — **CONFIRMED from source.** Both implementations pass the full name to `kit::target`. In a normal build that function returns its element unchanged (`src/gui/kit/mod.rs:93`). A mouse user gets the new tooltip. A screen reader gets no explicit full name from this code when the notice shortens, and no Log-line name on the roll total. The screenshot harness can still find the full strings because its probe exists only in tests.

**Smallest fix and check.** Set the accessible label and an appropriate text role on the real element that owns each tooltip. Keep the bounds probe for geometry tests. Extend the notice and Reader cases to inspect the accessibility tree for a shortened notice's full text and for a real preview roll's Log wording. Removing the accessible label while keeping the probe must fail the check.

### 5. P2 — Long names can clip the sync notice in the live header

`src/gui/pages/run/header.rs:378` — **CONFIRMED from source.** At 960, give the conflicted participant a name wider than the space beside Undo. The conflict action gets the full string, its status text can wrap, and its parent clips overflow inside the one-control-high line (lines 323 and 452). A long sync-error name instead gets an unshrinkable, unwrapped box at line 394 and its trailing words are clipped. Neither path chooses a shorter visible name. egui measured the available width, shortened the conflict name with an ellipsis and kept the full hover. Its existing `reminders_take_only_spare_room_and_a_long_conflict_name_shortens` case covers this situation at a 442 px header width.

**Smallest fix and check.** Fit a short visible form in the space actually left by Undo, retaining the full name and the conflict action. Extend the narrow `run_roster_conflict` or `run_effects` fixture with the long egui name. Check the visible label, one-line height, and full clickable bounds within the left band. The current unshortened string fails that check.

### 6. P3 — Setup still searches for every row's place separately

`src/gui/pages/run/setup.rs:424` — **CONFIRMED from source.** After computing the map, every row calls `tie_controls`. Its helper searches `state.order` from the start for that row, before it checks whether tie moves are enabled (`src/encounter_run/view.rs:1660`). An ordered roster of 300 still needs 45,150 index comparisons for that part of a redraw. The Setup header's `tied_count` also searches participants per row when ties are enabled. The added ordinal assertion can catch an off-by-one error, but says nothing about either scan.

**Smallest fix and check.** Build the position map even while some totals are missing. Use it for tie neighbors and only hide the displayed ordinal until all present participants are set. Compute the header's tie count from grouped totals and shared-roll membership in the same pass if claiming linear frame work. Extend `encounter_run_setup` to count order visits for two roster sizes and keep the existing tests for tie direction and for partial totals. The per-row search exceeds a linear bound.

### 7. P3 — The encounter editor measures the whole roster on every redraw

`src/gui/pages/encounters/editor.rs:511` — **CONFIRMED from source.** Even when only the search field changes, `roster_column` walks all rows twice. It splits and shapes every facts line, measures each name, and shapes the same action labels repeatedly. `kit::measure::width` constructs a text run and calls the window text system. The layout assertion checks the resulting width but cannot detect repeated work. This is a new cost in this diff.

**Smallest fix and check.** Keep the two column widths for the draft and the facts that can change their measurement, including row edits, outside reads, party values and font metrics. The available width can still constrain layout on resize. Extend the roster geometry test with a measurement counter. Quiet frames should do no new fitting, and renaming the widest row or switching a row to Replace should update the width. The current code measures again on each frame.

## Required repairs

1. Invalidate the first campaign read when a restored run changes and closes. Cover the race with a controlled receiver.
2. Count real roster fits and show that restoring the old direct call fails the ended-view check.
3. Resolve the claimed visible roll behavior, give fitted words real accessible names, and fit long sync labels within their header.
4. Finish the Setup position reuse and keep the editor's column measurements across unchanged frames, or record the outstanding performance work in the merge scope.

## Known limits

- The supplied captures do not pair a 960 px live header with a long conflict name. Finding 5 follows from the layout and egui source.
- I did not reproduce either intermittent click failure. A deterministic group check could hold the refresh, press Lost's Edit before delivery and assert that Lost's path stays open after delivery. The current wait only exercises delivery before the press.
- I did not run mutation checks or time frames. The counterexamples above follow from the code at the reviewed head. The prior gate log is evidence for the commands it records, not for the proposed new checks.
