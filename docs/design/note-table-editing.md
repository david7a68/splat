# Edit a table in a note

Design for [#986](https://github.com/david7a68/splat/issues/986), with row and column insertion.
Applies to ordinary Markdown tables in campaign templates and editable notes in Sessions, World, Lookup and DM screen sections.

## Create a table

On a blank line, type `/4x3` and press Enter. The note now has four visible rows and three
columns. The first row holds the headings. The caret is in the first heading, ready to type.
Tab moves across the headings and then into the first body row.

Use the note's existing `/` picker. Add **Insert table** after **Generate NPC**, with the hint
“3 × 3 · Type /4x3 to choose a size” Keep the other commands in their current
order. Enter on a bare slash still ends the line.

| Input | Picker result |
| --- | --- |
| `/table` or choosing **Insert table** | A default 3 × 3 table |
| `/4x3` or `/table 4x3` | **Insert table** · 4 rows × 3 columns · First row is the header |
| `/4x` | “Type the number of columns.” |
| `/0x3` | “Use at least 1 row and 1 column.” |

Read rows first, then columns. Accept `x`, `X` and `×`. Keep the picker open through
partial sizes. Show the dimensions in words as the DM types. A small grid in the result
shows the shape with its header marked. Use the counts alone if the grid would not fit.
The preview never changes the note. Check both counts and limit the table to 10,000 cells before allocating it. Never round or truncate the requested size.

Offer this block command only when it occupies a line of its own where ordinary Markdown
can start a table. Keep the other slash commands available in prose and cells. A fraction,
a path, a slash in code or a size inside an existing table stays text. No incomplete or
invalid size creates a table. Escape closes the picker and keeps the typed text.

Click the result or press Enter on a complete command. Replace only the command, adding
blank lines if needed to keep adjacent prose outside the table. Use empty cells with outer
pipes and one `---` per column in the Markdown separator. The separator never counts as a
row. A one-row table has just the header and separator. Add no placeholder text to the file.
Ctrl+Z restores the exact command and surrounding text. Redo restores the table.

## At the table

Click **North gate** to change the post for the second watch. The caret lands where you clicked.
Only that cell shows its Markdown. The other watches stay in place. To add a fourth watch,
click anywhere on the strip below the table. Type its name in the new row.

Keep the Reader's type, row rules and scroll position. Allow for the buttons when fitting
columns. Draw a focus ring inside the active cell. Opening a cell keeps the column widths. Wrap longer text within its column as
you type. Widen a column for a word that cannot fit. Fit the columns again when leaving
the table. Keep the active cell in view.

## Add a row or column

Hover over the table to reveal two continuous strips, each with one centred **+**.
Click anywhere on a strip to extend the table at that edge. For a specific position,
hover over a heading or a cell in the first column. A small **+** appears inside the cell
at its right edge. Hover over that button to see the insertion line.

| Target | Preview and action | Caret after the click |
| --- | --- | --- |
| Right strip, full table height | Add a column after the last column | New column heading |
| Bottom strip, full table width | Add a row below the last row | First cell of the new row |
| **+** inside a heading | Insert a column immediately to its right | New column heading |
| **+** inside a first-column body cell | Insert a row immediately below it | First cell of the new row |

For example, hover over **Second**, then click the **+** inside that cell. A blank row opens
between Second and Third. The top-left cell has two buttons side by side after its text.
**+↓** inserts the first body row after the Markdown separator. **+→** inserts the second column.
The last heading and last first-column cell give the same result as the matching strip.

Show the buttons only while the pointer is inside their cell, including over a button.
Keep the strips visible while the pointer is over the table or its controls, or a cell has keyboard focus. The bottom-right corner stays empty. A click must
start and end on the same control. Dragging a selection across a control inserts nothing.
Read has no insertion controls.

Keep each strip and button at least **MIN_TARGET** wide and high. Fit the text first.
Use space already available after a heading or first-column label, including space left
by a wider cell in the same column. Allow for two buttons in the top-left cell. Widen a
column only by the space still missing. Centre the buttons vertically. Keep
the text, caret, splitters, fold controls and scroll bars clear. The bottom strip sits between the
last row and the horizontal scroll bar. Centre each strip's **+** in its visible length.
The column buttons scroll with their headings. The row buttons stay inside the fixed
first column.

Use quiet buttons and an **accent** line along the insertion edge. A button's hint and
accessible name say what it will do, such as “Insert row below row 2” or “Insert column
to the right of column 2”. Use column numbers so blank or repeated headings are clear. Hover never
moves the caret, changes the layout or scrolls the table. A click brings the new cell
into view.

## Keyboard

| Key in a cell | Action |
| --- | --- |
| Tab / Shift+Tab | Next / previous cell in reading order, including headings. At either end, continue in the note's normal focus order. |
| Up / Down | Same column in the previous / next row. At the top or bottom, move into adjacent prose if present. |
| Enter | Move down one row in the same column. Stay in the last row. |
| Ctrl+Alt+Up / Down | Insert a row above / below the active row. |
| Ctrl+Alt+Left / Right | Insert a column to the left / right of the active column. |
| Shift+F10 or right-click | Open the menu for the active cell or the cell under the pointer. |
| Escape, then Tab | Leave the note from any cell, as in a list item. Escape closes an open picker or menu first. |
| Ctrl+Z / Ctrl+Shift+Z | Undo / redo in the note. One insertion is one step, separate from typing. |

Every cell's menu lists **Insert row above**, **Insert row below**, **Insert column left**
and **Insert column right** with their shortcuts, then **Edit table as source**. On a heading,
block **Insert row above** with “The header must stay first.” Inserting above the first
body row puts the new row below the separator. Inserting left of the first column is valid.

Tab lands at the start of a cell. Vertical moves keep the nearest text position. Skip the
Markdown separator. Movement never adds data. The strips and cell buttons add no Tab stops. List the shortcuts
in Keys and the cell menu. In source, keep the current note keys. Move out of the table to
return to the drawn view. Deletion stays a source edit.

## Keep the Markdown

The note draft owns the text, selection and history. A cell is a range in that text. Keep
formatting marks editable within the active cell. A literal pipe typed or pasted into a cell
is stored as `\|`. Treat an existing escape as one unit. A multiline paste offers **Edit table
as source** and leaves the clipboard and cell intact.

For example, type a pipe between A and B, then add a column after Post. The spaces around
the watch and the alignment of Signal stay exactly as written.

```md
| Watch   | Post | Signal |
| :---    | --- | ---: |
| Second  | AB | Two bells |
```

```md
| Watch   | Post |  | Signal |
| :---    | --- | --- | ---: |
| Second  | A\|B |  | Two bells |
```

- Change only the cell's content bytes. Keep its surrounding spaces, other cells, optional
  outer pipes, quote or list prefixes, comments and line endings under the usual note rules.
- Insert a row as one new line with the table's prefix and one empty cell per column. Insert
  a column as one empty cell in each row and one neutral delimiter in the separator. Add an
  outer pipe where needed to make a new empty edge cell explicit. Never align existing text.
- Use source for inventory and roll tables (including inferred rolls), transformed fields,
  selections across cells and any target without a reliable source range. Preserve extra
  cells in uneven rows. Use source when a row has more cells than the header. When a row
  has fewer, keep the explicit cells editable and block column insertion.

## Implementation and checks

Extend the shared command matcher in `note_editor::moves::links`. Use one size parser for
matching, preview and insertion. Keep incomplete input such as `/4` and `/table 4x` alive
when the picker checks the typed range. Use the same revision guard as a link pick. A changed
draft or a caret moved away from the command cancels the pick.

Extend the note model's existing mode and move function. Derive the active cell from the
note selection and the current parse. Share the row scan behind `excess_cells` to record content,
padding and delimiter ranges, including empty cells. The Reader's word maps alone cannot
locate an empty cell. Use the Reader's recorded cell bounds for clicks, focus and insertion
lines. Reuse the note's one text input. Cache the mapping with the parsed table.

Route clicks, keys and menu actions through the same note move. Finish composition and take
pending text first. Check the target against the current draft revision before changing it.
If an outside edit invalidated the target, cancel the insertion and say “The table changed.
Choose the row or column again.” Apply all column changes together in one history entry.
Use normal autosave and conflict handling. No new file format is needed.

Check the proposal with these cases before shipping.

1. Open a short cell, hover both strips and both cell buttons, then leave. Compare the next paragraph's position
   and the note bytes before and after. Repeat beside a splitter and on a scrolled table.
2. Navigate both ways across the header and last row. Try an empty cell, a wrapped row,
   a link with an escaped pipe and a table without outer pipes. Compare exact saved text.
3. Click both ends and the centre of each strip. Each click appends once. Check that only
   two strips remain as the table grows. Try both buttons on the top-left cell, then a
   middle and last position on each axis. Compare with menu and keyboard insertion.
   Check focus, type, undo typing, then undo insertion. Redo both. Keep other notes intact.
4. Change the file during composition and between press and release. No insertion may land
   on a different row. Check source fallback on roll, inventory and uneven tables.
5. Type both size forms one key at a time. Check 4 × 3, 1 × 1, incomplete, zero and
   oversized inputs, Escape, Undo, Redo and an outside edit before Enter. Read the saved
   Markdown back with prose on both sides. Check that bare slash and existing commands
   still work. Try all four menu directions, including the header and first column.
