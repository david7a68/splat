BLOCK — two marker rows can still save the same row’s facts, a restored Notes panel can take the plan’s rewards caret, and three save checks and one Read check leave gaps.

## Evidence

I reviewed the full three-dot diff from `origin/main` at `f7268cca6` to `gpui/fu-sessions` at `b7910301b` (20 files, +1439/−163), the shared brief, the first review at `5e16978d6`, the repair commits, both parents’ versions of the conflicted test, and the corresponding egui tests at `c561881e9`. I traced the affected code into GPUI 0.3.14, the timeline parser and store, the two note readers, the draft writers, the tracker ledger, and the Encounters snapshot.

I inspected 27 GPUI captures and 12 egui references. Recording steps 25 and 26 show one marked line and its event. Tracker step 07 shows two rows in one reader. The World and Session captures cover both available window sizes. The captures do not show a duplicate marker, a restored panel receiving a rewards jump, or the embedded sentence checked below. The existing gate log for this head ends with `fail=0`. Formatting, both Clippy commands and `test --workspace --no-fail-fast` all returned zero. I did not build, run tests, or modify code. Red outcomes below are predictions from source. The mutation results quoted in the commits are the author’s runs.

### Eight findings from the first review

1. **NOT FIXED — recording marker.** A path and unique key survive the tested insertion, and an absent key loses Add. The two distinct times in `session_recording_states` catch both the old slot lookup and first-text-match implementation. Two markers can still have the same key, and the line is still inferred from rendered strings. See finding A.
2. **FIXED — ordinary World and Lookup Save eligibility.** Both key handlers use `draft_can_save`, which checks the campaign and `save_offer`. The shared form uses the same offer. Restoring the old Log veto leaves “ready now” unwritten. Restoring the dirty-only rule writes under the conflict choices once the baseline bytes return. The two keyboard checks would fail. The changed test drops a separate button check. See finding E.
3. **NOT FIXED — last input before Save.** Both tests now require the new words on disk, and a handoff deferred to a task can miss Save. A handoff at the next draw can still pass. The commit discloses the limit, but the checked-in helper and both tests claim one frame. The merged note test also loses its independent proof of the first retry. See findings B and C.
4. **NOT FIXED — Read embeds.** Three calls with one index must produce identical output, three additional cache visits, and zero additional preparations. Removing the cache return fails that check. The four filename spellings are covered. Dropping the whole rendered embed fails the GUI check, but dropping only its body passes. See finding D.
5. **FIXED — count actual tracker rows.** `history_row` increments the counter at construction (`src/gui/pages/trackers/history.rs:249`). Building all 602 controls before slicing exceeds the bound in `quick_actions_notices_and_amounts`. The scroll check also requires nonempty, disjoint sets of identifiable rows. The counter measures one render of a history reader.
6. **FIXED — two readers’ visible rows.** Both callers pass their `Host`. Lookup and World read and write separate ranges for the same note and member. Restoring the shared key makes the deep and top views compete again, and the named test requires visible, disjoint row names on both sides. It stops before Remove and Undo. Their handlers still use the ledger entry and removal ticket. Range lifetime is a separate issue in finding G.
7. **NOT FIXED — rewards caret ownership.** The original direct Ctrl+J case is repaired. A successful Undo invalidates the stored revision, and selection of another session clears the jump. Removing the revision or focus check fails its corresponding model assertion. The model test sets a flag directly and never opens a panel. Restoring Notes after Lookup still lets the panel consume the page’s jump. See finding F.
8. **FIXED — first plan after a saved-run reread.** `take_run_list` revises the list on success and error. Both synchronous installations publish the new facts (`src/encounters.rs:4732`, `:4997`). `plan_add_and_undo` warms the cache, moves a saved run out and back, rereads each time, and checks the plan inside the same update before another poll. Removing publication in `read_runs_again` fails the first absence check. The test examines the exact path supplied to the plan. It does not independently exercise `reload_snapshot`.

### Save routing and state

The ordinary form has three save entry points. World’s page key is in `src/gui/pages/world/mod.rs:185`, Lookup’s field key in `src/gui/pages/world/reader.rs:219`, and the shared button in `src/gui/pages/world/panes.rs:1136`. The campaign must own the draft. Lookup owns the shortcut only while its Status or Text field has focus. The root gives modals and a focused Notes panel priority, then routes to Lookup or the page (`src/gui/mod.rs:470`). An enabled Lookup button can be clicked from another focus position. Its key hint is subject to that existing focus rule.

| Form state | Button and shortcut when the form owns the action |
| --- | --- |
| Clean | `NoChanges` disables the button through `DraftState::save_blocked` and keeps the key from closing the form. The test checks that the form stays open. |
| Changed | Both call `save_draft`. A normal successful write closes the form. A live run changes the button weight only. |
| Log line open | A changed form can save by either path. `holds` adds the reason, and `cancels` supplies Cancel text. Neither sets a save block (`src/design/save_row.rs:468`, `:564`). The Log field has its own owner. |
| Conflict | `draft.disk` produces both `Choosing` and the comparison. The form returns before it draws the save row. A key for this draft cannot save it, including after an outside edit restores the baseline. Overwrite and Reload are explicit choices. |
| Removed or unreadable file | With the old index, both ordinary paths reread the file. A missing file, permission error or invalid UTF-8 returns an error and reinserts the draft (`src/world/edit.rs:309`, `:1026`). Once its ID leaves the index, the ordinary edit form is unavailable and `lost_drafts` retains the dirty draft for its campaign. The removal test checks absence on disk and form ownership before reindexing. It does not read the retained words or simulate unreadable bytes. |
| Another campaign | `editing`, `draft_view`, `draft_can_save`, and `save_draft` check ownership. The writer checks the campaign again. A dirty reader blocks the normal campaign switch (`src/lib.rs:501`). I found no ordinary save path in these states that drops the current draft’s unsaved text. |

The form’s button still has a general-purpose state machine, and its click uses the offer from the draw. For this form the only input to that machine which disables an ordinary Save is the change flag derived from the offer. I found no second production Log veto or dirty-only shortcut. The World test checks the conflict and failed-file paths on the keyboard, while the existing two-reader Lookup test proves that saving a focused Lookup edit leaves the World draft intact.

## Findings

### A. P1 — accepting the second recording marker can save the first marker’s place and duration

**CONFIRMED from source.** `src/sessions/gpui_facade.rs:2919` resolves Add with the first equal key. The key consists of the recording’s filename stem, timestamp, wire kind and title (`crates/campaign/src/timeline.rs:531`). Repeated words alone or a repeated timestamp alone do not force a collision. Matching all four does. The parser accepts every occurrence. The processing instructions explicitly use the nearest time heading, so distinct events can share a timestamp (`src/processing.rs:83`).

Put two same-kind, same-title suggestions under that heading. Give them different places or durations. Both rows display their own facts. Click Add on the second. The first match supplies the place and duration written to the event (`src/timeline.rs:1480`), and both rows then resolve to that one event. The old indexed row action at least took the pressed row’s payload before the first add. The recording path scopes the press, but the persisted timeline key has no session or recording directory.

The line has a second source of ambiguity. `list_recordings` concatenates parsed markers from the marked transcript and the summary (`src/sessions.rs:998`). `open_reading` computes the occurrence from that saved list, then reads the marked file afresh (`src/sessions/page.rs:4002`). `ShownPart::of` counts matching *rendered strings*, including ordinary prose with the same bold words (`:420`). Insert an equally titled marker before the target in the same part after the list was loaded but before opening the time link. The saved occurrence now points to the earlier line. A summary-only marker can also have a time link even when the marked file has no corresponding comment. Once open, the reader holds a snapshot of its parts. A later refresh with distinct surviving keys is safe in the author’s tested case.

**Repair and check.** Resolve a marker’s source comment and byte span in the text actually opened. Bind each press to its recording and distinguishable marker facts, retain compatibility for existing timeline events, and withdraw an ambiguous stale action. Extend `session_recording_states` with equal times and titles but different places and durations, then assert the second row’s exact saved facts. Also insert an equal display line before opening a stale row and verify the action sits beside the intended transcript sentence.

### B. P1 — the merged note test can pass when the first Ctrl+S retry does nothing

**CONFIRMED from source.** At `src/gui/pages/sessions/tests.rs:1042` the test presses Ctrl+S after lifting the write failure. It then types a suffix and saves a second time before reading the file. Deleting the first retry leaves a failed draft holding the old words. Typing changes those words, and the second Ctrl+S can save the entire draft from Failed (`src/sessions.rs:1552`, `:1608`). The final check can pass. Main read the file immediately after the first retry. The failed-write and capture checks still prove that the capture preserves the failure and bytes.

**Repair and check.** Immediately after the first retry, assert the saved state and the pre-suffix words on disk. Then keep the suffix step and its own disk assertion. Skipping the first retry must fail before another key is sent.

### C. P1 — the input helper promises a draw-free save that it cannot verify

**CONFIRMED from source.** `src/gui/harness.rs:593` and `:610` promise no intervening draw. The two callers repeat the one-frame claim (`src/gui/pages/sessions/tests.rs:1043`, `:1312`). The helper sends every down and up in a separate outer window update. In pinned `gpui-pre 0.3.14`, the headless context sets test mode (`app/headless_app_context.rs:92`). Finishing the outer update flushes effects, and test mode draws dirty windows (`app.rs:1443`, `:2281`). Key dispatch can also draw a dirty window before routing the next key (`window.rs:6537`). The author’s limit is real for this input path.

The existing subscription calls `on_change` while handling the change event (`src/gui/kit/field.rs:98`). Deferring it to a foreground task can leave Save with stale words because the helper does not drive the executor between keys. Deferring it only to a dirty-window draw can pass. The reported note mutation failed at an earlier typing assertion, so it does not establish that the note’s suffix assertion caused that failure. There is no demonstrated loss of final letters in the current production writer.

**Repair and check.** Describe the actual event and task ordering in the helper and both callers. Keep the exact suffix checks. To claim the stronger ordering, observe the owner’s words when the change event finishes, before the next draw, or test that boundary separately. A draw-only handoff must fail the stronger assertion. Keep the egui one-frame limitation explicit if it cannot be reproduced through normal GPUI input.

### D. P1 — Read can show a source link with no embedded text and pass both tests

**CONFIRMED from source.** `src/gui/pages/sessions/tests.rs:885` checks for any target ending in `-from`. The source link and the Markdown containing the embedded words are separate children (`src/gui/pages/sessions/note.rs:427`, `:436`). Remove only the latter. The DM sees the link, the GUI check still finds it, and the facade test still reads the expected text. The egui test queried the displayed sentence. Both GPUI fixtures also insert the custom recap directly and skip the carry action in this scenario, so the missing repair button alone cannot prove that Carry over preserved the recap.

**Repair and check.** In `session_carry_over_offered`, carry the custom recap through the real action and assert that its original link survives. Check the exact source link and distinctive text through the rendered Markdown, for example with a unique actionable link inside the embedded source paragraph. Dropping the body while retaining the From link must turn this check red. Retain the filename and cache assertions.

### E. P1 — the World test no longer checks the Save button with an open Log line

**CONFIRMED from source.** `src/gui/pages/world/tests.rs:533` replaces main’s click on **Save changes** with Ctrl+S. If the form mistakenly disables the button only when `view.log_waits` is true, the new keyboard path still writes “ready now”. Main’s click and disk assertion caught exactly that regression. The remaining click tests cover other states, and the Lookup Log test clicks Cancel on a clean form. The present production button works.

**Repair and check.** Exercise both actions with an open Log line in `world_edit_round_trip`. Reopen the form and use distinct edits for the button and key. Assert each write and form closure independently. A button-only Log veto must fail the click case, and a key-only veto must fail the shortcut case.

### F. P2 — restoring Notes after Lookup can still move the typing caret into rewards

**CONFIRMED from source.** On another page, open Notes for the current session, then open Lookup. The app remembers that Notes gave way (`src/lib.rs:843`). With Lookup still open, go to the current session’s Plan with the note editor hidden and add rewards. Return to the other page while Lookup remains open. Leaving Sessions sets `focus_notes` to the false `notes_open` flag (`src/lib.rs:1589`, `src/sessions/page.rs:3634`). Close Lookup. `notes_come_back` restores Notes with `refocus_note` alone (`src/sessions/page.rs:3705`). The session and draft revision still match.

The panel uses its own editor handle, but `gv_take_focus` leaves the jump in place on refocus alone. The next block consumes it for the panel, subtracts the panel prefix, and moves that handle’s selection (`src/sessions/gpui_facade.rs:1339`, `src/gui/pages/sessions/note.rs:275`). Now typing goes into the rewards block. The author’s test calls both operations with `in_panel = false`. There is also a second Write control. The normal header Write toggle calls `gv_toggle_reading`, which only flips a flag (`src/gui/pages/sessions/session.rs:162`, `src/sessions/gpui_facade.rs:370`). Only the empty reader’s Write link calls `gv_write`, which clears the jump.

**Repair and check.** Give the jump to the page editor alone and expire it when the DM requests another typing position. Apply that rule to the header Write control too. Extend the existing panel or `plain_evening_states` case with the Lookup round trip, type unique words, and assert their position under What happened and the exact unchanged rewards block. Keep the ordinary page reveal and Undo tests.

### G. P3 — visible-range entries accumulate after tracker histories close

**CONFIRMED from source.** `src/gui/pages/trackers/history.rs:204` inserts a range per host, note and member. Collapsing the history removes only its open flag (`:134`). No path removes a stored range when the note, campaign, or history changes. Only expanded histories that reach layout add entries. Looking at ordinary notes adds none. A long-lived window retains every distinct expanded key, and revisiting one can start from its old range. Current rows are fetched again, clamped to the current length and corrected at prepaint. I found no stale ledger entry or incorrect Remove caused by retaining a range.

**Repair and check.** Limit retained ranges to histories currently shown by each host. In the existing two-reader test, switch notes or collapse a history and check that its range is released while the other reader’s active range remains correct.

## Required repairs

1. Resolve recording actions and line positions from the intended marker, including equal keys and changed source files.
2. Restore the independent retry assertion from main and the open-Log Save button case alongside the new key cases.
3. Align the input test’s stated guarantee with the event boundary it measures, and check the rendered embed’s own content after carry-over.
4. Scope the rewards jump to the page editor and cover panel restoration and the normal Write control.

## Known limits

- The tracker map lifetime is a separate, non-blocking cleanup. The two-reader test checks settled geometry and never presses Remove or Undo in that arrangement.
- On an open marked reading, membership still scans and formats keys up to the chosen marker on each draw (`src/sessions/gpui_facade.rs:3017`). The current marker test measures line placement, with no bound on this work.
- The saved-run test measures list rebuilds. The open run still constructs live facts on each call and again on a cache miss. The group Back change adds diagnostics and leaves the intermittent failure unexplained.
