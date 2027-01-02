# Who protects each change?

Start with [Splat’s guarantees](../AGENTS.md#data-integrity). Assume one DM, a text editor and a sync tool.
For each action, identify whose work could be lost, who can change it and what proves it is safe to proceed.

| Data | Responsible code | What it must do |
| --- | --- | --- |
| Markdown and personal notes | The format reader and editor | Report a bad file or a duplicate identity at its path. Keep unrelated notes usable. Preserve words outside the edit. |
| A file on disk | The guarded writer in `file_batch` | Check the original bytes, including absence for a new file. Write a whole file. Refuse a stale write. When an action over several files stops part way, put the first ones back, and name a file that could not go back. |
| The version that a write takes away | The history, which `file_batch` calls | Keep the old version on this computer before the new one takes its place. Give it back without a change to the current version. |
| An unsaved edit | The draft owner and recovery store | Keep substantial work locally even when invalid. Keep both versions after an outside edit. Only the DM can choose to overwrite. Recovery never submits an action. |
| An update Splat computes | The action that knows the object | Recompute on the latest file when safe. Stop if the object has changed meaning or cannot be identified. |
| A result, Undo or background reply | The object’s store and its caller | Bind it to the object, scope and action that issued it. A stale press or reply must leave a newer action alone. Undo checks the affected object and restores its exact words. |
| A derived index or disposable cache | Its builder | Rebuild from the source. Keep the source and any local work intact. A cache that holds the only copy of a choice is saved work. |
| A remote change | The service adapter | A missing reply can mean the service acted. Read back or ask for a decision before repeating a change that could apply twice. |

For Markdown, keep the bytes read from disk for comparison and whole-file Undo. Use LF for editing.
Opening a campaign does not rewrite the notes. Saving an edit writes LF. Only the file boundary
needs to distinguish CRLF from LF.

A successful rename completes a local save. Splat requests directory sync, but a failed request
does not make the edit pending again. When moving by copying, confirm the destination before
deleting the source. Several files can change separately. A crash between them does not require
a transaction journal.

## The history

[`splat_campaign::history`](../crates/campaign/src/history.rs) keeps each version of a file or a draft that a
write of `file_batch` takes away. A mistake in Splat then takes no words for good. The versions are in
`history.sqlite`, beside the drafts. They stay on this computer for 30 days, and only this user can read them.

- **One door.** Each replacement and each removal goes through `file_batch`, which calls `history::keep`
  before its last check and its rename. The draft files take the same way, with one version for each draft.
  A page calls nothing. New code that changes files another way also goes around the history, so the bans in
  `clippy.toml` protect it.
- **All of the words.** The history leaves nothing out because another file seems to have the same words.
  One rule saves space: when the DM only types more, the newer version takes the place of the older one,
  because it has all of its words. Only `remove_copied`, the last step of a move by copy, keeps nothing.
- **One note, one history.** A note keeps its versions through each new file name. The history stores its
  `splat_id` or `session_id`. A rename or a move by Splat, also to another disk, takes the versions of a
  file to its new path, because a plain note from Obsidian, a canvas and a fight have no such id.
- **An ID counts in one place.** A copied campaign has the same IDs. `Owners` in `src/earlier.rs` gives each
  path its campaign, its package or its folder, and two paths are one note only when that is the same.
  A folder that is gone is an exception: it can be the old place of a campaign that the DM moved.
- **A search does not stop a save.** A list and a search read the file on their own connection. They go
  through each version of the last 30 days: about 6 ms for 10,000 versions. No index is necessary.
- **A fault of the history.** An ordinary save goes on. The rail shows **Earlier versions not kept** until the
  next version is kept. A delete for good, an Undo and a chosen overwrite stop and say why. A move to the
  Trash goes on, because the Trash has the words. A damaged history moves aside to `history-damaged-1.sqlite`,
  and a new one starts.
- **Each Undo and each chosen overwrite is covered.** `Acts::undo_result` runs each Undo and Redo of a page in
  `history::undo`. None of them starts while the history can keep nothing, because some only change a draft
  that an ordinary save writes later. The Undo of a fight and of a package update write at once, so they run
  in `history::or_stop`: each write of `file_batch` in it stops at a fault.
  A page that overwrites an outside edit calls `history::keep_first` before it takes the DM's choice.
- **Restore.** **Earlier versions** in Settings compares a version with the file, copies it, or puts it back.
  It puts a file only into the open campaign, its session folder or a package, when no file is at the path
  and no other file has the note. Undo and Redo make the same checks. It never replaces a file.

These are the limits:

- Text that saves itself is only in its editor until the first save, for ten seconds at most. A crash can take
  that. A field that has a local draft is safe after about one second.
- Work that no page gives to the drafts, such as the labels on a canvas, goes with a crash. A new form without
  a draft key has the same gap.
- The history has what Splat takes away. What Obsidian or a sync tool takes away is not there.
- A recording, and any file larger than 32 MB, has the Trash alone.
- A clock that is wrong by a month can end versions early. That needs two faults at once, so nothing guards it.
- In a JSON or canvas file, a change of numbers or of the order makes no version: it is the state of a fight
  or the place of a card, not words.
- A private note that the DM deletes stays in the history for 30 days.

## Choose the smallest proof that covers the risk

- **A. The DM could lose work, and the history cannot give it back.** First make the loss impossible by construction. For a remaining
  risk, test the owner at the failure point. Compare actual file bytes and the recoverable draft.
- **B. The DM could get a wrong result, or must take words from the history.** Check the shared decision once. For example, a changed
  file blocks a stale save, keeps both versions and names the file. At the page, check the object,
  message and choices only where that page can get them wrong.
- **C. A second independent fault, a millisecond race or implausible input is required.** Omit the
  special case and its test. An ordinary sync conflict or an invalid hand edit is a single event.

For a shared Undo, change A, change unrelated B, then undo A. Check that A returns and B stays,
including on screen where the page owns that state. Test a different input path separately when
it can bypass the owner. A keyboard shortcut and a button that call the same command can share
the command’s failure tests.

Use coverage to find unanswered questions. A percentage cannot say which words are safe.
Before deleting a check, name the failure it caught and the structure or remaining check that
covers it, or explain why its guarantee has been retired.
