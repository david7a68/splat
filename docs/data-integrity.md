# Who protects each change?

Start with [Splat’s guarantees](../AGENTS.md#data-integrity). Assume one DM, a text editor and a sync tool.
For each action, identify whose work could be lost, who can change it and what proves it is safe to proceed.

| Data | Responsible code | What it must do |
| --- | --- | --- |
| Markdown and personal notes | The format reader and editor | Report a bad file or a duplicate identity at its path. Keep unrelated notes usable. Preserve words outside the edit. |
| A file on disk | The guarded writer in `file_batch` | Check the original bytes, including absence for a new file. Write a whole file. Refuse a stale write. When an action over several files stops part way, put the first ones back, and name a file that could not go back. |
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

## Choose the smallest proof that covers the risk

- **A. The DM could lose work.** First make the loss impossible by construction. For a remaining
  risk, test the owner at the failure point. Compare actual file bytes and the recoverable draft.
- **B. The DM could get a wrong result.** Check the shared decision once. For example, a changed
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
