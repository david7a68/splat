# Repairs after review 2 (branch `apply-journal`, head `0292a909d`)

The lead's gate passed on `0292a909d` (1,641 passed, 0 failed). The second review is
`review-2.md` (BLOCK, 7 P1, 1 P2). It judges R2, R3,
R4, R8 to R13 as fixed. This is the LAST repair round: five small repairs, each at one place. There
will be no third review round; the lead reads your diff and runs the gate. So keep to the rulings,
and do not widen any of them.

## Do these

**R14 (finding 5): a sheet that uses the old place on disk owes a save too.** Today a move's `owed`
list is "cached sheets whose record carries the key and that have a file". Add: every cached sheet
whose FILE now requires one of the move's old ids (`from[..].id`), also when its newer cached
record no longer carries the key. Its save then drops the reference or follows the route. (On
`main`, Apply saved every cached sheet, so this case was right there; the narrow save lost it.)
Test: extend the return-to-campaign test: the cache given to Apply has dropped the item, the file
still uses the package note. After Apply the sheet is in the record's `owed` before the save, and
after the save its file no longer requires the old id. Red run: without the added sheets the record
has no debt and the file still requires the old id while the line says `Moved`.

**R15 (finding 2): "away" is "the route's target does not hold now".** In `finish`, `away` is true
when the new route has a package and the destinations do not hold exactly one selected entry with
that id in that enabled package: the package is not enabled, OR the note is gone from it, OR more
than one file there has the id (reuse the helper of R7). The rule stays as ruled in R7: the sheets
follow the route, the move ends, the old notes and their routes stay,
`Moved { kept: "Its package note is not available now." }` (one wording for the three cases), and the
next check offers the move back. Also: at the commit, the new package route gets its link
(`link_to` from the sheets' folder to the target's path), not `None`, so a sheet saved while the
target is away keeps a link. Tests: extend the "away" case with (a) the target note deleted from a
package that is still enabled, before the first owed save: old note's bytes live, no archive,
record gone, next check offers `ToCampaign`; (b) the route in the committed manifest has its link.
Red runs for both.

**R16 (finding 3): the away branch says only what it sees.** In the away branch, `kept` is set only
for an old note whose file is at its path now. An old note that an earlier Finish already archived
is not "kept". Test: extend the two-holder fixture: fail the clean-up's manifest replace after the
notes were archived (fault point), take the target away, finish again: the outcome has no `kept`,
and the record is gone. Red run.

**R17 (finding 1): no recovery through a linked folder.** `in_package_scope` takes the campaign
root and also refuses a path when `Campaign Package` or any folder on the way to the note is a link
(`symlink_metadata`). Call it before ANY file operation of recovery, the holding-file handling in
`retire` and `finish_holding` included. `holding_files` returns nothing when `Campaign Package`
itself is a link. Test: extend `recovery_stays_inside_the_campaign_package`: the record's note path
goes through a linked folder inside the campaign package to a matching, intact note in another
folder; after Finish that other tree is byte for byte the same and the outcome keeps the note with
the scope reason. Red run.

**R18 (finding 4, second half): another note at a new note's path is not overwritten.** In the
sheet writer's `plan` (`campaign.rs`, where `foreign` is computed): a dependency path whose
occupant has an id and that id is not the new note's id is `foreign`, also when the occupant
parses. So an ordinary save and Apply's dry run stop with the conflict for that path (Apply: the
move is `NotDone`, nothing written), and Replace archives the occupant's bytes before it writes, as
it does for any edited note. The path holds 8 characters of the new id, so no save that works
today meets this. Test: extend the return-to-campaign test with an intact stamped note of another
id at the future local path: Apply refuses the move, whole tree unchanged. Extend one Replace test
the same way: the occupant's bytes are in an archive. Red runs. Run the whole character crate's
tests: no other test may change.

## Not in this change (lead's rulings; name them as known limits in your report)

- Finding 4, first half (two sheets whose items have different names write two files with one id on
  a move back): `main` does the same; it is the sheet writer's path rule.
- Finding 6 (one generated rule with two source keys, and two package notes that each list one
  key): `main` routes by the first matching source too.
- Finding 7 (a hash holder that stays when its key already has a route): ruled correct. That holder
  keeps serving the note that uses it, and nothing of it is moved or removed.
- Finding 8 (P2: an unreadable holder gives no row and no reason): `main` does the same; the page's
  content-issues list names the unreadable file.

## Checks and report

Same working rules. One commit per repair. At the end: fmt, both Clippy forms, and the whole
`cargo.sh test --workspace --no-fail-fast` (GPUI_PORT_REMOTE_SLOTS=0). Report: one line per R14–R18
(commit, test, red run), the gate result, and anything you could not do as ruled.
