# What Splat keeps when work stops

A draft keeps the work it would take the DM to start again. The number of fields does not matter.
[The design system](design-system.md#keeping-a-draft) gives the rule.

| Work | What Splat saves | What the DM still decides |
| --- | --- | --- |
| Session notes, campaign templates, World text in either reader or a tile, event notes in Events and Timeline | The file after two seconds without an edit or ten seconds from the first edit, whichever comes first. A failed write keeps a local copy. | Resolve a conflict or retry a failed write. |
| Session details, new session, scene | Unfinished values, including invalid text, with their session or event | Save details, create or add. |
| World and Lookup | Free text fields save on the same schedule as note text, except for Status during play. Local drafts keep pending fields, repairs, Log lines, Storyline outcomes, a new note’s form, answers and generated NPCs. | During play, leave the Status field to record the change and its Log line together. Save or discard each restored field. **Unfinished answers** opens **Tasks and questions**. Type `/gen` in the same note to resume its NPC at the current cursor. |
| Text on a canvas | The card saves after two seconds without an edit or ten seconds from the first edit. A local draft keeps unsaved words for that card. | Choose **Review text** or open the draft from the rail. Compare it with the file, then use, copy or discard the draft. |
| Open threads | Unfinished tasks for each World entry and session | Open the same entry with that session in play. Save the thread to add the task to the session. |
| Library and campaign packages | One draft for each entry, repairs, forms, selections and moves excluded from review | Open the entry again to go on with its draft. Save, create, copy or apply. Check a change made outside Splat before replacing it. |
| Settings | Rules and recording instructions. Credentials stay out of drafts. | Submit the form. |
| Encounter and group prep | Rosters, overrides, notes, creature edits, loot and rolled previews | Accept the pending choice and save its owner. |
| Party and live run | Characters entered by hand, rest choices, pending arrivals, outcome, each participant’s note and effect, and the numbers that are not applied | Add, save, apply or take the rest. After the fight, review, copy or discard unfinished notes, effects and arrivals from the rail. Recovery sends no actions to a sheet. |
| DM screen and Trackers | Pending tile settings and choices in a Due notice | Reopen the same settings to finish. Save the settings or act on the notice. |

Short inputs can reset when the window closes. These include names and folders for a campaign
or import, a template name, a grid name, a short note and an unsubmitted initiative value.
Keep these values when they are part of a substantial draft. Search terms, dice expressions
and temporary commands need no recovery.

On close, Splat checks the local copy of each unsaved note and keeps it. On reopening, the DM resolves
any conflict in the editor. A missing or old copy, or a running job, still needs a decision before closing.

## Where the work goes

The [window](../src/gui/recovery.rs) checks for changes once a second, after actions and on close.
A crash can lose input since the last successful write. Closing the window and pressing Ctrl+Q take
the same path. When local storage fails, the rail reports the failure and the window asks before
losing work.

[Local storage](../src/recovery.rs) lives beside the UI state on this computer. The file
`drafts-<campaign id>.json` belongs to one campaign. `drafts.json` holds recording instructions
and Library work started with no campaign open. These files can contain private notes.
They do not travel with the campaign. A checked write replaces only the bytes Splat read.
When a draft goes or loses words, [the history](data-integrity.md#the-history) keeps its last version for 30 days.

An [editor](../crates/content/src/recovery.rs) reads its pending work when it has the right owner.
An unloaded editor leaves its draft in place. Save and Discard clear the corresponding entry.
A draft for a missing object can wait for that object to return. Restoring a draft does not press
a button, pick a winner in a conflict or append a second Log line.

## Add an editor

An editor joins in two places in [the window's list](../src/unsaved/mod.rs).

`Splat::collect_drafts` visits every open editor once a second and before the window leaves. Add the
editor's `recover(drafts)` there. The order matters only where one editor restores another's owner: Session
restores its forms before its files. In `recover`, the editor calls `drafts.claim` with its key from
`recovery::key`. The claim comes back with the work that waited, if any. Give the claim its present state
with `claim.changes(drafts, changed, || work)`, or call `resolved` after a save or a discard. An entry that
no editor claims waits for its owner, and no other save touches it. An entry that another open editor holds
gives a claim that writes nothing.

`editors` gives one `Work` row for each piece of unsaved work: its name in the drafts menu, the line in the
close dialog, the place it leads to, the key of its local draft, whether Save can run, and what it does to a
change of the campaign (`Lock`). `Writes` is text that Splat saves by itself: it has no row in the rail or the
switcher. `Copy` waits in the local draft. The rail, the switcher and `Go back` in the close dialog read these rows. Work with
no line closes without a question while its local copy is safe.

`Work::new` takes the act that puts this one object on screen, with its key in the act: a run path, a session, a
source. A page alone is not enough, because the page can show other work. `Recovery::file_of` gives the draft
file that owns a kind of work. With no campaign open, that is the global file for the Library.

Each act that can change the open campaign calls `leave_campaign` in [the window](../src/gui/recovery.rs)
first. It writes the text, copies the forms, and says why the campaign must stay when one of them is not safe.

## How to check recovery

The [restart tests](../src/gui/recovery_tests.rs) open a fresh window on the same files after
normal close, Ctrl+Q and an interruption that skips the close handler. They combine independent
editors and change a file outside Splat. The [close tests](../src/gui/tests.rs) put a directory
at the local draft path to exercise failed writes. The event and note tests advance a clock while
typing and read the file before a pause or close.
