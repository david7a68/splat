# Canvas in Session

This is the interaction design for the [first release](canvas.md). Five
walkthroughs covered spatial planning, a narrow window, keyboard use, a
change of place and writing one session while another is in play.

## Open the workspace

Choose **Canvas** in the [left panel selector](../../src/gui/pages/sessions/selector.rs).
The choice opens the panel even when folded. Leave the session title, draft
and Compare choice where they are. The existing panel toggle hides or
restores the canvas. Keep the draft’s selection and scroll position.

Use about two thirds of the available page for the canvas when the draft
can keep a readable width. Let the DM drag the splitter. Leave Plan with
the draft so the canvas keeps its height. Use extra width to show more
cards and extra height to show more rows of cards.

With no canvases, show **New canvas** and focus the name field when chosen.
Enter creates the canvas and focuses **Add note**. On an empty canvas, show **Add note** at the
same place as on a busy one. Keep the canvas controls above the area that
moves. Give the current canvas a clear selected tab. Keep a **New canvas**
button beside the names. Scroll in either direction to explore the board.
Switching canvases returns to the last view of each one during this visit.

## Work with the notes

1. **Add note** opens a focused search. Show the name, type and path of each
   match. Enter on a match puts that note in view. Preselect a unique
   name or alias. Wait for a choice when names tie or only prose matches.
   Offer **Create note**
   for a plain note and **Create by type** for built-in and custom types.
   Use the search words as the title. Start above the built-in headings
   for an NPC. Otherwise start under the first empty heading
   in the template. Creating a note leaves the draft and Timeline alone.
2. Drag the title or use arrows to move a card. Save once when the DM
   releases the mouse or the arrow key. Ctrl+Alt+arrows visit
   nearby cards without moving them. Press the body to edit its Markdown
   in place. Keep the note’s own autosave, history and conflict warnings.
   Use one active editor. Switching cards leaves the other draft safe.
3. Show **Place**, **Home base** and **Part of** on separate rows when
   present. Choose the value beside **Place** directly. For an empty Place,
   select the card first. Keep the row height the same so the words below
   stay in place. Use World’s picker and Undo.
4. **Draw arrow** on Mara starts “Arrow from Mara”. Choose the target
   card or use **Target**. Press A on a title to open the target picker
   directly. Keep the board still. Type a label such as “Goes home?” and press
   Enter. Escape or **Cancel** drops the arrow. **Add arrow** saves it.
   Or drag from an edge dot to another card to save an arrow without a label.
   Drop on empty space to choose or create the note at that end.
   Show outgoing arrows by label and destination on the source, with
   **Remove arrow** for each.
5. **Insert link** on a card writes into the visible session draft in one
   action. Name both ends in the hint, for example “Insert Mara Venn in
   Session 18”. Keep the action available during editing. Return focus to
   the draft after the link. Use the [editor’s link action](../../src/gui/kit/note_editor/links.rs)
   to preserve selected words as the link text. If the selection cannot
   serve as a label, leave it intact and explain how to select a phrase.
6. **Remove from canvas** removes this placement and its arrows. Undo
   restores the placement and arrows together. The source note stays in
   World. For a missing file, show its path and **Reconnect** on the card.

## Changes from the walkthroughs

| What got in the way | Design decision |
| --- | --- |
| The sample pair of cards spans 970 px. Compare usually stops growing at 640 px. | Let Canvas grow beyond that width. Keep the draft visible so an insertion always has a clear destination. |
| At 960 × 640, Lookup can leave about 220 px for the canvas. Long tab names push actions away. | Collapse overflowing names to a current-canvas picker. Keep Add note and the new canvas button in reach. Use named compact buttons. Let the DM scroll to any part of the card. |
| Choosing a distant target by keyboard lost the source card. | **Find a card** becomes **Target** while drawing. Open it automatically on keyboard activation. Return focus to the source after adding or removing an arrow. |
| Two arrows cross. Mara’s Place and Home base now have the same value. | Let the DM remove an arrow from its source without aiming at a line. Keep Undo for the Place change separate. |
| Returning to Session 18 with Ctrl+J can jump to Session 17 in play. | Bind the action to the visible draft. Recheck that session on press and return directly to its editor. |

Use Tab and Enter or Space for controls. In the card title, arrows move
the card and Enter edits its body. Escape returns to the title. Keep text
Undo local to the editor. A picker reveals the chosen card, even if it
was behind another.
