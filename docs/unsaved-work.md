# What Splat keeps when work stops

A draft keeps the work it would take the DM to start again. The number of fields does not matter.
[The design system](design-system.md#keeping-a-draft) gives the rule. [Issue #980](https://github.com/david7a68/splat/issues/980)
has the original audit.

| Work | What Splat saves | What the DM still decides |
| --- | --- | --- |
| Session notes, campaign templates, World text in either reader or a tile, event notes in Plan and Timeline | The file after two seconds without an edit or ten seconds from the first edit, whichever comes first. A failed write keeps a local copy. | Resolve a conflict or retry a failed write. |
| Session details, new session, template name, scene, journey length | Unfinished values, including invalid text, with their session or event | Save details, create, add or finish the length. |
| World and Lookup | Free text fields save on the same schedule as note text, except for Status during play. Local drafts keep pending fields, repairs, Log lines, Storyline outcomes, answers and generated NPCs. Each kind of new note keeps its own fields. | During play, save Status to record the change and its Log line together. Confirm relationship and visibility choices. Save or edit each restored field. Reopen the same kind of note under New. Type `/gen` in the same note to resume its NPC at the current cursor. |
| Open threads | Unfinished tasks for each World entry and session | Open the same entry with that session in play. Save the thread to add the task to the session. |
| Library and campaign packages | Source, repairs, forms, selections and moves excluded from review | Save, create, copy or apply. Check a change made outside Splat before replacing it. |
| Campaign details | Changed name and folder fields for each campaign, even when another form is open | In Settings → Account and campaigns, choose Edit details for that campaign. Save or discard its changes. |
| Settings | Add and import forms, folders, rules and recording instructions. The cookie and API key fields stay out of drafts. | Submit the form. An import waits for the matching campaign in the account. |
| Encounter and group prep | Rosters, overrides, notes, creature edits, loot and rolled previews | Accept the pending choice and save its owner. |
| Party and live run | Characters entered by hand, rest choices, pending arrivals, outcome and each participant’s DM note | Add, save or take the rest. Recovery sends no actions to a sheet. |
| DM screen and Trackers | Pending tile settings, grid names and choices in a Due notice | Reopen the same settings to finish. Save the settings or act on the notice. |

Search terms, dice expressions, targets and live corrections can reset. Once the DM submits an action,
its own file and sync rules apply. Splat still asks about unconfirmed sync, running jobs and file
problems that need a decision.

## Where the work goes

The [window](../src/gui/recovery.rs) checks for changes once a second, after actions and on close.
A crash can lose input since the last successful write. Closing the window and pressing Ctrl+Q take
the same path. When local storage fails, the rail reports the failure and the window asks before
losing work.

[Local storage](../src/recovery.rs) lives beside the UI state on this computer. The file
`drafts-<campaign id>.json` belongs to one campaign. `drafts.json` holds account, campaign details,
Add, import and recording forms, plus Library work started with no campaign open. These files can contain private notes.
They do not travel with the campaign. A checked write replaces only the bytes Splat read.

An [editor](../crates/content/src/recovery.rs) reads its pending work when it has the right owner.
An unloaded editor leaves its draft in place. Save and Discard clear the corresponding entry.
A draft for a missing object can wait for that object to return. Restoring a draft does not press
a button, pick a winner in a conflict or append a second Log line.

## Register an editor

The [registry](../src/unsaved/mod.rs) visits each editor once per checkpoint.
Add an `Editor` variant and give its rows the keys that the page adapter uses.
Keep keys that must restore together in one editor. For example, Session restores forms
before files so that opening a form cannot flush a restored note.

Give the editor a storage scope and a recovery function in `register`. State when it
blocks a campaign change, what it shows in the rail and at close, and what to flush
before closing. A local draft alone can protect work that needs no link or warning of
its own. For a link, give its destination in `CloseWork`. The rail, switcher and
Keep editing use the same destination. The order of the close rows is independent
of the order in which editors restore.

On each visit, an open editor calls `keep` or `unchanged` for the entries it holds.
Leave a missing owner alone so its draft waits for the editor to return.

## How to check recovery

The [restart tests](../src/gui/recovery_tests.rs) open a fresh window on the same files after
normal close, Ctrl+Q and an interruption that skips the close handler. They combine independent
editors and change a file outside Splat. The [close tests](../src/gui/tests.rs) put a directory
at the local draft path to exercise failed writes. The event and note tests advance a clock while
typing and read the file before a pause or close.
