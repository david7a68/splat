# Edit a table in a note

[Issue #986](https://github.com/david7a68/splat/issues/986) applies to ordinary Markdown tables
in editable notes and campaign templates. Read-only views keep the Reader's controls.

## Start with a size

On a line of its own, type `/4x3` and press Enter. The table has four rows and three columns.
The first row holds the headings. Type the first heading, then press Tab to move across the row.

| Command | Result |
| --- | --- |
| `/table` or **Insert table** in the slash menu | 3 × 3 |
| `/4x3` or `/table 4x3` | 4 rows × 3 columns |
| `/4x` | “Type the number of columns.” |
| `/0x3` | “Use at least 1 row and 1 column.” |

Accept `x`, `X` and `×`. Show the dimensions once. For sizes up to 6 × 6, show them beside
a grid with a marked header. For larger sizes, use the command hint. Accept at most 10,000 cells. An incomplete or invalid size
cannot create a table. Escape keeps the typed text. Enter on a bare slash ends the line.

Only offer a table where a Markdown block can start. Keep the other slash commands available
in prose and cells. Insert blank lines as needed to keep nearby prose outside the table.
The Markdown separator never counts as a row. A one-row table has just the header and separator.

## Edit in place

Click a cell to edit its Markdown at the pointer. Draw a focus ring inside that cell.
Keep the other cells in place. A long link can wrap when its Markdown appears, so the
pinned column and the scrolling columns must grow to the same row height.

Hover over the table to show two continuous strips, each with one centred **+**. Keep
the strips visible while editing a cell. Hover over a heading or a first-column cell to
show a button inside its right edge. The first heading has both **+↓** and **+→**.

| Click | Insert | Start typing in |
| --- | --- | --- |
| Right strip | Column at the end | New heading |
| Bottom strip | Row at the end | First cell of the new row |
| **+** inside a heading | Column to its right | New heading |
| **+** inside the first column | Row below it | First cell of the new row |

Reserve space for the controls so hovering moves no text. Each target is at least
`MIN_TARGET` wide and high. Keep the bottom strip above the horizontal scroll bar and
the bottom-right corner clear. Show an accent line at the insertion point and a hint
that names the action. Dragging across a control must leave the note unchanged.

## Use the keyboard

| Key in a cell | Action |
| --- | --- |
| Tab or Shift+Tab | Move forward or back in reading order. At either end, follow normal focus order. |
| Up or Down | Keep the nearest text position in the same column. Move into adjacent prose at the edges. |
| Enter | Move down in the same column. Stay in the last row. |
| Ctrl+Alt+Up or Down | Insert a row above or below. The header stays first. |
| Ctrl+Alt+Left or Right | Insert a column to the left or right. |
| Shift+F10 or right-click | Open the cell menu with all four directions and **Edit table as Markdown**. |
| Escape, then Tab | Leave the note. Escape closes an open picker or menu first. |
| Ctrl+Z or Ctrl+Shift+Z | Undo or redo. Each insertion is one step, separate from typing. |

Movement never adds data. The strips and buttons add no Tab stops.

## Keep the Markdown

The note owns the text and undo history. Each cell refers to a range in that note.
Cancel an insertion if the note changed after the user chose the target. Undo restores
the original text, including the slash command. Redo returns to the new cell.

Keep existing spacing, alignment marks and outer pipes. Add a pipe where a blank edge
cell needs one. Escape a literal pipe as `\|`. For example, after typing a pipe between
A and B and adding a column after Post, only the new bytes appear.

```md
| Watch   | Post |  | Signal |
| :---    | --- | --- | ---: |
| Second  | A\|B |  | Two bells |
```

Use source for multiline paste, deletion, selections across cells, roll and inventory
tables, rows with extra cells and tables without a reliable source range. In short rows,
keep explicit cells editable and block column insertion.
