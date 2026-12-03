# The DM screen is a JSON file in the campaign's root

The DM screen's grids, tiles and pins are kept in `DM screen.json` in the campaign's root, not in the UI
state where column widths are. The DM wants one DM screen on every computer, and a sync tool carries only
what is in the campaign's folder. It is JSON, read and written with serde, because nobody edits it by hand
and Obsidian does not need to show it.

## Considered options

- **UI state, by campaign.** No file to conflict, but the DM screen stays on one computer.
- **A Markdown note with a fenced block.** Obsidian would show it, and a DM would have no use for it there.

## Consequences

- It is a saved format: the `advance once` setting in `AGENTS.md` applies to it.
- A sync can change it at any time. Splat replaces it only while it holds the bytes Splat read, and a file
  that does not parse stops only the DM screen.
- What follows the monitor (the row height) and the window (the grid shown, the tab shown) stays in the UI
  state. A place is kept in whole cells of a 12-column grid, so one file fits every window.
