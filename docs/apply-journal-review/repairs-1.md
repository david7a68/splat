# Repairs after review 1 (branch `apply-journal`, head `e59403d7c`)

The full gate passed on `e59403d7c` (1,638 passed, 0 failed). The review is
`review-1.md` (BLOCK; read it in full, its Evidence
part too: it says what the sweep's assertions do not check). Below is the lead's ruling on each
finding. Do exactly these. Where the ruling says "not in this change", do not build it; name it in
your report as a known limit.

Keep each repair small and at its cause. If one of them needs more than the ruling says, stop and
report.

## Writer (`campaign_package.rs`, `campaign.rs`)

**R1 (finding 5): one record can have several old holders.** Two campaign notes (two hash routes)
can list the same provider key in `sources`. Today that gives two rows with one key and two records
under one key. Change the model, do not patch:
- `Moving` holds `from: Vec<Old>`; `Old { key, id, package, note: Option<String> }`. `Op::ToPackage`
  holds all holders (`from: Vec<Held>`, `notes: Vec<NoteFile>`), in key order.
- The check gives ONE `ToPackage` row per source key, with every route that lists the key; its
  blocked reason is the first reason any holder gives.
- Plan, clean-up, `Busy` and the sweep's S2 follow the list. The clean-up handles each old holder on
  its own (its note, its route).
- The label still counts rows, and every submitted proposal has its own key (assert in `apply` that
  the reviewed keys are distinct; a duplicate key is `Stale`).
- Test: two used local variants of one provider ID, one target: one row, both old paths in the
  record, one line, both notes archived and both hash routes gone when nothing uses them.

**R2 (finding 6): both ends of a record are busy.** The check gives no `ToPackage` row whose target
entry id or target path a record names (`busy.ids` has the new route's id already; test the
candidate `found.id` and `found.path` against it). Make S2 look at the `to` half too, and require
exactly one Finish row per record.

**R3 (finding 4): no clean-up on an incomplete reference read.** `finish` and `remove` use
`required_references(..).unwrap_or_default()`. An error there must stop: in `finish` the move is
`Unfinished` with that error and its record stays; in `remove` every row is `NotDone` with it. In
`remove`, compare the re-read route with the reviewed one BEFORE the note is retired; a changed route
is `NotDone("Its route changed.")` with nothing archived.

**R4 (lead's finding): an old note that stays keeps its route.** In `finish`, the old hash route is
removed only when its note was archived now or was already gone. When `retire` says `Kept` (local
edits, personal notes, another note at its path), the route stays, as on `main`.

**R5 (finding 3): unknown is not absent.**
- `finish`: an owed sheet with no file while the directory read has errors is NOT saved and NOT
  paid: its error is "{path} cannot be read, so Splat cannot tell whether {name} is still there."
  The check's Finish row is blocked with the same words in that state.
- The check blocks every MOVE row too while the directory read has errors (`unreadable`), as it
  does for removals: a note that cannot be read may be a sheet that uses the definition.
  `plan_moves` then needs no rule of its own (the fresh check gives a blocked row, so the choice is
  `Stale`); still, make it return an error if its own directory read has diagnostics.
- Tests: extend the gone-sheet case and the two-sheet fixture with an unreadable note.

**R6 (finding 2): recovery stays inside the campaign package.**
- A record's old note path is used only when it is a relative path of normal components inside
  `Campaign Package/` that ends in `.md`. Otherwise the clean-up keeps it:
  `Moved { kept: "Its record names a path outside the campaign package." }` and touches no file.
- `holding_files` does not follow links (use the entry's file type, not `Path::is_dir`), as the
  content reader does not.
- Test: a record whose note path leaves the campaign (`../other/…`), and a linked folder with a
  holding file: no file outside changes, no row for the linked holding file.

**R7 (finding 1): the destination.**
- A target entry id that more than one file of its package holds blocks the `ToPackage` row:
  "{n} notes in {package} have this identity: {paths}. Keep one." (Test.)
- A package that is not enabled any more when a record finishes: the sheets still follow the route,
  as for any route whose package is away (that is the existing rule, `a_route_keeps_its_link_while_
  its_package_is_away`), and the move ends, BUT the old campaign notes are not archived and their
  routes stay: `Moved { kept: "Its package is not enabled now." }`. The next check then offers the
  move back to the campaign package for that key, and the removal of the old note, as its own rows.
  Say this in the module doc. (Test: commit, stop before the saves, take the package away, finish:
  the old note's bytes are live, no archive, the record is gone, the next check offers
  `ToCampaign`.)
- NOT in this change: the nested `package_write` in `route()`; an owner that changes between the
  index and the write; the sheet writer's rule for another note at a new dependency's path. Name
  them as limits.

**R8 (finding 7): outcomes that are true.**
- `Unfinished` says what is left without guessing the disk: it gets a field for the step
  (`enum Left { Sheets(Vec<String>), CleanUp }` or the like) and the error. Words (page):
  - sheets: `{name} moved, but {sheets} must be saved again: {error} The changes list keeps it until
    it is finished.` Do not say "did not follow".
  - clean-up: `{name} moved, but its move is not finished: {error} The changes list keeps it …`
  - Finish row with none waiting: `{name} ({kind}): finish its move` (no promise of an archive).
- The sheet's name stands once. The save error must not start with the name when the sentence
  already names the sheet (capture 22 says "Ash did not follow: Ash: Could not save…"). With
  several sheets waiting, the error keeps its sheet's name.
- `added` is set only for a move whose own change is in the written text. The archive sentence
  counts distinct archive paths.
- NOT in this change: the archive path of a note that was archived and then could not be renamed
  (the note is still live; the archive is a spare copy).

**R9 (finding 8): the six lost result assertions.** At the six places where `apply(…).unwrap()`
became `.done();` with the value dropped: assert the reviewed line and its exact outcome (`Moved`
with or without an archive, `Stale`, …). Then grep the tests for any other dropped `apply` result.
Red run: change only a returned outcome, keep the disk effects, and see these fail.

**R10 (sweep, from the review's Evidence):** S4 asserts one line per submitted proposal, in order,
with the same proposal; S1 asserts both sheets are present. Add the two-holder case (R1) or the
second move to one package note to the sweep fixture if it stays readable; else say why not.

## Page (`src/campaign_content.rs`, `view.rs`, `src/gui/pages/campaigns/`)

**R11 (capture 22; the kit has the form already): no success mark over what failed.** Follow the
`Payload::Removed` precedent, where the kept result says what was done and a `FaultMessage`
(`ContentFault::LeftWithout`) under it says what was left, for as long as that result lives:
- the kept result line holds only the applied sentences (`N changes applied.` and the archive
  sentence);
- every other sentence (old note stays, unfinished, stale, not done) goes into one fault message in
  the warning tone, tied to the same kept result, in the same order as now;
- when nothing was applied there is NO kept success line: show the fault message alone. Keep the
  report's life the same (through the automatic reload, ended by the next Apply or page result).
  If the result store cannot hold a result with no line, stop and report the options; do not
  invent a tone.
- Update capture 22 and look at it at each size it is taken.

**R12 (finding 10): word the report once.** Build the sentences when the result is accepted and
keep them in the payload (as `RemovedPackage` keeps `words` and `warning`). A redraw formats
nothing. Extend the existing quiet-frame test with a long mixed report and a counter.

**R13 (finding 9): the report ends when its campaign is left.** `Applied` ends at a change of
campaign (add it to the kinds that `forget_discards_of_other_campaigns` ends), and stays through
its own campaign's automatic reload. Extend the existing switch test with A → B → A, also with the
page hidden.

## Checks and report

Same rules as before (`design.md`, Working rules): commits on `apply-journal`, no push, red run for
each new or changed check, `fmt`, both Clippy forms, `test -p splat-character`, the page tests, and
this time the whole `cargo.sh test --workspace --no-fail-fast` once at the end. Report: one line per
R1–R13 (commit, test, red run), the sweep's new fault-point count, and what you left out.
