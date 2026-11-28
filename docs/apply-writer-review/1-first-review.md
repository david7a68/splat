BLOCK — Apply can write to a destination the DM never approved and can leave a character sheet and its route out of sync.

**P1 5 · P2 1 · P3 2**

## Evidence

Reviewed all 11 files in `git diff origin/main...gpui/fu-library`, from `4fe99e8ad` to `2f685dba0` (+1,160/−79), the follow-up commit messages, and the author's report. Compared the Apply controls, worker, sheet layout, issue section and Library scenarios with `egui-main` at `c561881e9`. The branch makes the existing reconciliation writer reachable from GPUI. Findings 1–3 concern that shared writer or its result, which egui also used. Finding 4 concerns the GPUI window that now starts those writes.

- **Apply and ownership.** The blocked row shows its reason. Both button refusals match egui. Zero ticked now says “Apply changes”. The click sets the pending receiver and applying flag before spawning the worker. A second press cannot start a second worker. While a background check alone is pending, the button can look enabled and a press returns without writing, as in egui. The worker owns the captured campaign path. The normal switch controls consult the Apply lock, and completion discards a result for a different active campaign ID. The progress message is present in source. The test waits for completion and does not assert that intermediate frame. Both egui and GPUI give the Apply result no Undo. The Undo visible in capture 20 belongs to the earlier selection discard. The next page result or Apply ends the previous plain Apply result. See `src/campaign_content.rs:313,821,934,989,1035`, `src/lib.rs:487`, `src/gui/pages/campaigns/packages.rs:425`, and `egui-main:src/campaign_content.rs:926,1769`.
- **Entry list and costs.** The new cache belongs to the loaded snapshot, selected package UUID and lowercase search. The catalogue determines membership and order. The current selection closure supplies each visible row's check and lock. A reload clears the snapshot before loading its replacement. Registration and Library writes, and outside changes detected by Lookup, request a refresh of a clean page. A dirty page keeps its existing catalogue and IDs together. The link and box capture the entry UUID, and the box also captures the module UUID. I found no path that reuses an old row index to act on another entry. The quiet-frame test detects an extra sort if cache reuse is removed. It does not measure row construction. See `src/campaign_content/view.rs:154,656,698`, `src/campaign_content.rs:1069,1162,1206`, `src/lib.rs:1472`, and `src/gui/pages/campaigns/packages.rs:825`.
- **Party, Settings and test helpers.** The tile breakpoints and the start of each column match egui's formula. The last column gets the remaining room, including at the two-tile width. The test measures the three-across case at 1200 px. Party and the Run sheet both use this layout. The Settings tests send Enter after focus moves and check the resulting open or closed state. The recording test starts at the request flag that the Session action sets. `check_now`, `ENTRY_SORTS` and its increment, and `Library::open_path` are all gated by test or test-support. The root enables those crate features in dev-dependencies.
- **Red-run claims.** By inspection, removing the Apply start leaves Old Rod on disk. Bypassing the sort cache runs the instrumented sort on a redraw. Restoring free wrap moves Intelligence onto the first line in the tested layout. Forcing the issue section closed hides the rule repair in the new fixture. Removing the input focus request or the Sign-in header's focus handling defeats the corresponding Enter assertion. The stated “14 sorts” is the author's measurement. I did not repeat any red run. The three-dot diff removes no assertions or test gates.
- **Captures.** Inspected 40 existing GPUI images. They include all 26 new Library images and both new Campaign images, for **28 new images in total**. The five Library series contribute 3, 3, 6, 9 and 5. There is no separate delete-entry 07 PNG in either set. egui requested a state comparison after Undo there. Also inspected Campaign 01–04 and 11–13, Party 01, 02, 08 and 09, and the Run sheet 02. Compared the 36 same-name, same-size egui references. Also inspected the 1200×800 egui references for both tall GPUI sheet images. Campaign 19 and 20 have no egui reference. The 1200 px Party overview shows Intelligence under Strength. Campaign 19 shows the blocked Kept Rod and enabled Old Rod. Campaign 20 shows Old Rod gone and Kept Rod still blocked.
- **Gate.** The supplied `gate-fu-library.log` identifies the reviewed head. Format, both Clippy runs and the workspace test command all exited zero. The log ends with `GATE fu-library done fail=0`. I ran no build or test. `git diff --check` was clean.

## Findings

### 1. P1 — Apply can route a sheet to a different note from the one approved

`src/campaign_content/view.rs:1092` — **CONFIRMED, traced from source.** The click sends only the provider source key. The worker loads current destinations from disk. Its fresh check accepts any unblocked proposal with that key, then writes the new destination's entry and package IDs into the route. A source key identifies neither the requested operation nor its target. See `src/campaign_content.rs:1049` and `crates/character/src/character/campaign_package.rs:875,960,987,1002`.

**Walk-through.** The review shows a move to Rod A. Before Apply starts its disk check, an outside edit makes Rod B the only enabled match for the same provider ID. The old review is still on screen. Apply now accepts B, can add fields to B, and saves the character pointing to B. A newly blocked or missing proposal is filtered out, but a different unblocked target passes. There is a second window after the worker indexes the destination. `package_write` parses the current occupant at the indexed path without verifying that its UUID is the indexed UUID (`campaign_package.rs:632`).

**Smallest fix and red check.** Carry the approved operation and stable source/target identities into Apply. Compare them to the fresh proposal and verify the target file's identity on the bytes used for the write. Return changed proposals for review. Extend `an_existing_note_waits_for_review_then_moves_when_applied` with a second eligible note. Transfer the match to B after reviewing A, then apply the original choice. Assert that the sheet, route and both target files retain their prior contents.

### 2. P1 — A failed sheet save commits a route whose destination does not exist

`crates/character/src/character/campaign_package.rs:1026` — **CONFIRMED, traced from source.** Apply persists the route manifest before saving the character sheets. The first sheet failure returns before cleanup. The next check can describe a different action from the one that failed.

**Walk-through.** Start with a sheet that uses a shared rod. Disable its package and review “move back to the campaign package”. Change the generated heading of the character sheet on disk, keeping its UUID and references. Apply changes the manifest to a new campaign-local rod ID. The sheet writer detects the local edit and exits before publishing its staged local note or sheet. On disk the sheet still names the shared rod. The local rod does not exist, but the manifest points to it. The follow-up check finds no users of the new ID and offers to remove it. The existing retry test exercises a Forget operation, which does not change the route before the sheet save. See `campaign_package.rs:860,897,1014,1032,1561` and `crates/character/src/character/campaign.rs:225,253,291`.

**Smallest fix and red check.** Validate the affected sheets before publishing changed routes and preserve a recoverable operation across a later write failure. Extend `a_failed_apply_can_run_again` with the return-to-campaign fixture. Force the edited-sheet refusal. Check sheet bytes, route and both note paths. After resolving the conflict, retry the same move and check that the saved sheet points to the existing local note.

### 3. P1 — The footer can report an archive when Apply made none

`src/campaign_content.rs:689` — **CONFIRMED, traced from source.** Change an eligible Old Rod by adding personal notes after reviewing it and before Apply rechecks it. The worker skips it, returns `Ok(0)`, and the footer formats an empty count followed by “ applied. The old notes are archived beside their paths.” The note remains live and there is no archive. If the edit arrives after the initial eligibility check, `retire` can return false and the loop still returns the original chosen count. Even a successful move back from a shared package need not retire a local file. See `campaign_package.rs:960,1077,1101,1107`, `src/design/components.rs:183` and `src/campaign_content.rs:1017`.

**Smallest fix and red check.** Return actual completed operations and archives from the worker, with an explicit outcome when all choices went stale. Extend `packages_review_and_apply` by adding personal words to the selected file after review. Assert that the file retains those words, no archive appears, the proposal becomes blocked, and the footer reports zero changes without an archive claim. Keep the existing one-archive success assertion.

### 4. P1 — Closing the last window can interrupt Apply between file writes

`src/gui/mod.rs:276` — **CONFIRMED, traced from source.** The close guard checks dirty selections and drafts. An in-progress Apply alone allows close. Closing the last window quits the app (`src/gui/mod.rs:101`). The Apply worker is a detached thread (`src/campaign_content.rs:1048`).

**Walk-through.** Start a move with clean selections and close the window while it says “Applying changes”. Quitting after the route write and before the sheet save leaves the split state in finding 2. Quitting between the rename and archive inside `retire` can instead leave the only original at `.md.splat-retiring` (`campaign_package.rs:1123,1135`). The app already holds a campaign switch until Apply finishes.

**Smallest fix and red check.** Defer the final close while the Apply worker owns pending writes, including after a discard-and-close request. Use the existing held receiver setup from `applied_changes_reload_the_catalogue_and_failures_are_shown` with the window-close assertion used by `src/gui/tests.rs:905`. On an otherwise clean app, close must wait during Apply and succeed once the result is handled.

### 5. P1 — Several new capture checks pass when the named reader or footer state is missing

`src/gui/pages/library/tests.rs:1696` — **CONFIRMED, seen in capture and traced from source.** Book 02 actually shows trailing YAML and licence text. Its egui reference shows the printed stat block and the changed HP. Ctrl+End passed the intended passage. Book 03 checks that Read mode is set and that the *draft* contains the changed printed HP. It still passes if the reader displays that 180 instead of the table's 150. The current Book 03 image does show 150. The capture helper settles and writes a PNG without an image assertion (`src/gui/harness.rs:417`).

**Other instances of the same gap.** Package About 08 checks dirty state and the Undo target, but deleting or reordering its refusal still passes (`library/tests.rs:1128`). Delete-entry 04 resolves a hand-written `[[Cinder Wolf]]` through Lookup and would pass if the reader omitted those words (`:1327`). Package-to-table 07 inspects the template still held in the draft. Leaving the editor open or dropping the reader body still passes (`:1893`). The corresponding egui scenarios explicitly inspected the reader words or footer order. Other steps do have positive evidence, including the shared copy's new UUID and rewritten reference, restored draft text, the new encounter ID and the saved creature's HP.

**Smallest fix and red check.** Extend those existing scenarios at the capture site. Reveal and assert the printed passage in Book 02. Check the reader's table HP of 150, the absence of printed HP 180, and the later saved HP of 180. Check the ordered visible write result and refusal, the reader's missing-link text, and the visible spell body in Read mode. A reader that paints the printed HP, a footer that omits the refusal, and a Read action that leaves the spell editor open must each fail the corresponding check.

### 6. P2 — The issue list can hide the first Campaign.md flag or reopen against the DM's choice

`src/gui/pages/campaigns/packages.rs:547` — **CONFIRMED, traced from source.** The state uses the displayed heading. When there is no affected encounter, the heading uses the sum of errors and flags (`src/campaign_content/view.rs:358`). egui used the presence of Campaign.md flags in the section ID and kept that state as the count changed (`egui-main:src/campaign_content.rs:3346`).

**Walk-through.** Open then close a one-error section. Replace that error with one Campaign.md rule flag in the next reload. The heading is still “1 content issue to repair”, so the first flag stays hidden. Conversely, close the section with one flag, then add another flag. The new heading reopens it.

**Smallest fix and red check.** Keep the DM's choice by flag presence, as egui did. Extend `packages_choose_and_discard` with the unchanged-count transition, then close the flagged section and increase its count. Check the visibility of “Choose in Rules and runs” in both states.

### 7. P3 — The page rebuilds every change-to-review row on each redraw

`src/campaign_content/view.rs:1029` — **CONFIRMED, traced from source.** A long review reformats every proposal, clones keys and reasons, and counts the selected rows on every draw. The GPUI page then creates every row before clipping the list to 220 px (`src/gui/pages/campaigns/packages.rs:450,483`). Scrolling a different part of the same page repeats the work. egui retained the review lines and keys until the proposals or ticks changed. The new entry-sort counter measures the separate package-entry list.

**Smallest fix and red check.** Keep the review text and selected count for the current proposals and ticks. Build controls for the visible rows. Extend `packages_review_and_apply` with more proposals than fit. Check that quiet redraws do not reformat the set or construct all its rows, and that toggling one changes the count.

### 8. P3 — A wrapped Party detail puts the next pair on different lines

`src/gui/pages/party/sheet.rs:363` — **CONFIRMED, traced from source.** Each column lays out its children independently. In Background → Details, a long value that wraps in the first column pushes down only that column's next value. egui allocated one horizontal row per pair and specifically tested this case in `wrapped_sheet_cells_keep_the_next_pair_on_one_row`. The new test checks ability-tile positions and does not cover paired rows. Short values in the supplied captures align.

**Smallest fix and red check.** Keep the new widths and top-to-bottom item order, but render each horizontal pair or triple in one row. Extend `party::tests::list_and_sheet` with a detail value that wraps at the tested width. Assert that the next left and right cells have the same top coordinate and both start below the wrapped value.

## Required repairs

1. Bind Apply to the operation and the actual destination the DM reviewed.
2. Preserve a consistent, retryable move across a sheet-save failure and wait for the worker before quitting.
3. Report only completed changes and archives.
4. Make the named Library capture checks fail on the visible faults described above, and recapture Book 02.
5. Restore the issue section's flag-based state.

## Known limits

- Findings about disk and close timing follow concrete source paths. I did not interrupt a live process, inject disk failures, run the app, or modify code.
- Review covered the supplied capture sizes. The tally of 40 includes 1200×1600 and 1200×2000 sheet views. It does not establish how the layouts behave at every window width. Findings 7 and 8 need no timing or visual estimate to identify the source behavior.
