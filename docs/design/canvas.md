# Campaign canvases

A DM can start with a person, an event or a page of rough ideas. Arrange the
pieces in Splat, try a few connections and put the useful ones into the
[session draft](../sessions-and-timeline.md#plan-a-session). The campaign
keeps the pieces for another night.

## First release

Make each action available by mouse and keyboard.

- Open a canvas beside the draft from Session. Keep Compare available for
  last time’s notes. Create named campaign canvases and switch tabs
  without losing the draft’s selection, scroll position or unsaved words.
- Double-click empty space to write a text card or paste words onto the board.
  Close the editor with Escape. One Undo takes back the whole visit.
- Find an existing World note by name or words. Show paths for matches.
  Create a plain note, a built-in World type or a type of your own here.
  Paste a paragraph from the draft or write directly on the card. All views
  of a note share its text, autosave and typing history.
- Move cards freely and reach cards outside the view. Draw a connection,
  give it a label and remove it again. Removing a card takes its connections
  off this canvas and leaves its file alone.
- Show **Place**, **Home base** and **Part of** as distinct values when
  present. Change **Place** explicitly through the same checks and Undo as
  World. Moving a card or drawing an arrow leaves every field alone.
- Insert a [checked link](../design-system.md#links-in-a-note) into the
  visible draft in one action. Before the DM places the cursor, add a line
  to tonight’s plan for each link. Keep selected words as the link text where
  the editor permits it. If the destination changes mid-action, stop.
  Preparing another session leaves the session being played alone.

## What to verify

Six simulated prep sessions led to these checks.

| Starting point | Successful outcome |
| --- | --- |
| A page of rough ideas | Copy a paragraph into a new storyline and keep the original words. |
| The council vote | Connect two factions to the vote. Postpone it once in its note. Both possible outcomes remain on the canvas. |
| Mara’s next move | Draw “Goes home?” to Fallow Reach, then change Place to Fallow Reach. Undo the move. Home base, group membership and the question survive. |
| The river trade | Keep the tide rule and a missing cargo clue together. Use the clue on the towpath without assigning it to a scene. |
| Session 17 in play | Assemble Session 18 from two canvases. Undo a link in Session 18 and return to Session 17. |
| Returning after sync | A missing file keeps its card and arrows. A conflicting draft keeps both versions. An unaffected card still works. |

## Files

Save placements and visual connections in [JSON Canvas 1.0](https://jsoncanvas.org/spec/1.0/).
Each note card refers to a Markdown file by its exact campaign path. Its ID
belongs to that placement. Draw the sizes, colours and positions from the file.
A text card stores its own words. Keep its JSON until the DM edits it.
**Make a World note…** changes that node to a file card in the same write
as the new note. Keep its ID, placement, size, colour and arrows. Undo both together.
The menu changes the colour of one item, including a group, link, picture
or other file reference. Keep the rest of its JSON, including unfamiliar fields. Name a missing
path and let the DM choose a replacement without losing the connections.
Apply the [campaign file guarantees](../../AGENTS.md#data-integrity) to both
files. Recovery never submits an action.

## Independent follow-ups

- **Writing** — Extract selected text into a note and insert live excerpts.
- **Connections** — Draw lines from fields or sentences and offer handles
  for frequently edited fields. Derive the lines from the notes.
- **Workspace** — Add long-form note tabs, saved view positions and editing of
  groups and media cards.
- **Continuity** — Explore dated milestones and nested storylines if a DM
  still loses track of active leads across sessions.
