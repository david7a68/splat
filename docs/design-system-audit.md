# Design audit of Splat’s types and shared UI

This review started at `a8dcea2e4901` on 13 December 2026. It covers the shared rules in
[the design system](design-system.md), [app behaviour](app-behavior.md),
[unsaved work](unsaved-work.md) and the [note contracts](design/README.md).
The [widget guide](design-system.md#widgets) gives the current API.

The biggest risk was using the words a DM sees to decide which object to change. Two packages can
have the same name. A package and a campaign can even have the same UUID. A menu needs the kind
of object and its ID. A distinctive label helps the DM pick one. The writer needs the registered
name, even when the menu also shows a folder.

## Rules now in code

| Rule | Where it lives | What stays with the caller |
| --- | --- | --- |
| A choice keeps its identity when the list changes | [`Dropdown<K>`](../src/gui/kit/menu.rs) uses the key for selection, focus, locks and the press. Only fixed choices can use `new`. | Supply the domain key. Use [`Picker`](../src/gui/kit/picker.rs) for a large list. Recheck writable destinations on submit. |
| Equal names need a visible distinction | [Campaigns](../src/campaigns.rs) finds a distinguishing folder suffix. [Copy](../src/copy_dialog.rs) keeps the label and the registered name separate. | New entry offers the active campaign and packages. Copy also accepts other campaigns. |
| Only one enabled action has the accent | [Buttons](../src/gui/kit/button.rs) share a decision for each window and frame. A [dialog](../src/gui/kit/dialog.rs) owns the foreground. Otherwise Next turn takes priority when present. | Pages nominate eligible actions. Without a reservation the first eligible candidate drawn wins. Colour does not bind Enter. |
| A creation form shows a reason or a preview | [`Creation<P>`](../src/design/layout.rs) builds a preview only when creation is available. [Text fields](../src/gui/kit/field.rs) can show and announce a blocking warning. | A page owns validation, the preview content, focus, and what Escape or Cancel does. |
| An action that waits keeps its space | [`Lock`](../src/design/outcome.rs) carries the reason into [messages](../src/gui/kit/messages.rs). The kit measures it even when hidden. [Message layout](../src/gui/kit/outcome.rs) distinguishes inline, below and per-choice help. | A feature decides when a lock applies and which result owns Undo. |
| A conflict offers the safe choice first | [`Message::draft_choices`](../src/gui/kit/outcome.rs) pairs the controls with `Keep` and `Discard`. [Library](../src/library/model.rs) checks the file and the displayed conflict again on press. | The owner checks bytes, writes the file and keeps the result. See the cases below. |
| A pane has one scroll owner | [`BodyScroll`](../src/gui/kit/panes.rs) distinguishes a fixed body, a kit column and a tracked column with or without a foot rule. [`ColumnId`](../src/gui/kit/edge.rs) pairs a saved key with a splitter name. | A reader keeps its own place. A nested editor or comparison scrolls inside a fixed body. |
| A status goes back to its owner | [`RailAction`](../src/lib.rs) travels with the status. [The rail](../src/gui/rail.rs) dispatches it without matching displayed text. | A group open in a session plan goes back to that plan. World and Lookup each reopen their own NPC. |
| A table fits the editor’s limit | [`Size::checked`](../src/content_ui/src/note_editor/table.rs) is the public way to set dimensions. It rejects zero, overflow and more than 10,000 cells. | The editor still checks the command range and the surrounding Markdown. |
| Each known note kind requires a field | [`required_field`](../crates/content/src/content/mod.rs) supplies both the list of accepted note kinds and the required field. | The parser keeps per-file diagnostics. Saved copies keep their existing validation. |

## Interactions that must stay separate

- **A changed file has several meanings.** Library can retry a read, restore a missing entry or
  save at a moved path. World can return invalid text to repair. Encounter removal has its own
  Undo. A session can copy a draft and a run can save as a new run. Keep these decisions with
  the feature that can check the file and restore the right draft.
- **An accent and a default key have different jobs.** In a close dialog, Save and close can
  have the accent while Enter keeps editing. A picker can focus the list. A progress dialog can
  have no commit. The page behind the dialog must give up its accent in all three cases.
- **Identical words need different treatment in different lists.** Use the raw side value in
  Encounters, World and Run. Only the encounter editor offers Other. A template is identified by
  name. A part of one recording is identified by its part number. A package is identified by ID.
- **Hiding a form can keep a draft.** Escape hides New entry. Cancel clears it. The creation
  state controls what the DM sees, and the Library still decides when the draft ends.

## Further work worth testing

1. **Message and footer size.** Measure long choices and folded results at the minimum window
   size. Try the [footer rule](design-system.md#panes-and-footers) on a short form and a full
   reader. Check that the focused control remains visible after help wraps and that the wheel
   still scrolls the intended area. A reserved reason line costs one line of visible body space.
2. **Title actions.** Try [the placement rules](design-system.md#title-lines) with real button
   widths on both sides of a wrap point. Compare a page, a narrow detail pane and a reader with
   a close control before sharing the whole header.
3. **Save and recovery.** Share a save command where the button and shortcut have the same
   owner and eligibility. Bind each [recovery key](../crates/content/src/recovery.rs) to its
   payload only after checking old drafts, invalid values and an unopened second draft.
   Recovery must never invoke the command.
4. **Repeated controls.** A row’s More menu and recording status are candidates for smaller
   constructors. Check their names, focus and shortcuts in each host. Reader selection, jumps
   and scroll offsets must stay local to the reader.

## How to check a change

Use [the interaction harness and capture review](development.md#gui-tests). The
[Library tests](../src/gui/pages/library/tests.rs) exercise equal names by mouse and keyboard and
read the saved package choice. They also measure the editor above the two repair actions at
six sizes. The [kit tests](../src/gui/tests.rs) move, rename and remove a
focused item, open a dialog, and toggle a waiting action. The
[run layout test](../src/gui/pages/run/tests.rs) checks the active turn alongside a creation form
at six sizes. [The Library model tests](../src/library.rs) replace a disk conflict between
display and press. These checks cover different failures. A matching picture alone cannot tell
which file received the write.
