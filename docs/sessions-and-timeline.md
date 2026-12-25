# Sessions and the timeline

Use **Session** to write tonight's notes and plan fights. Use **Timeline** to track the order and duration of events.

## Play at the table

- Choose **Play session** on the Session page. Starting or resuming a fight and
  starting a recording also start play. Opening History leaves play alone.
- The **DM screen** shows the party, scene and notes together. Before play it
  shows the next session to read, and **Play session** in its bar lets you
  write in the same tiles. Splat keeps
  saved grids and tiles in `DM screen.json` in the campaign folder
  ([Obsidian file layouts](obsidian-file-layouts.md#dm-screen)).
- Select a player, or press Enter on the party tile, to read the sheet in
  Lookup. Press Enter on the fight's tile, or select its run icon, to open the
  run.
- **Fights and groups** has the fights of this session and the rest of its plan. A
  paused fight comes first. Click a row or press Enter to read the encounter in
  Lookup or edit the group. Use Tab to reach **Start fight**, **Resume** or
  **Continue fight**. During a fight, **Add to fight now** adds a group at once
  and keeps the DM screen open. **Undo** takes the group out again.
- On a **Party** tile, the cup and bed icons beside a player take a short rest
  or a long rest for that player. **Short rest** and **Long rest** under the rows
  take one for the whole party. A small
  tile has both in the **Rest party** menu beside its name. Right-click a player,
  or press Shift+F10 on them, for the same rests, to open the player in **Party**
  or to pin the sheet.
  **Rest** at the top of the **Party** page has the party's two rests too.
  Close the fight first. A rest for one player needs a connected sheet. When
  the hint or the menu says **Splat only**, a party rest adds a Timeline event
  immediately. With connected sheets, check the list before you send the rest to
  D&D Beyond.
  Undo removes only the Timeline event and its starting HP rule.
- A **Quick actions** tile shows the house rules' quick actions you chose in its
  settings, as buttons. Select one, or press its number (1 to 9) while the tile
  has the keyboard, to make it as Trackers does. Its result and **Undo** show at
  the tile's foot. An action that is no longer in play shows its name, muted.
- A **Trackers** tile shows each tracker with its value, its goal and its actions.
- On a **Due** tile, select a notice or press Enter to open it in Trackers.
  Choose **Done** to apply the changes you ticked. While rolls wait, the button is
  **Review** and opens the notice in Trackers. Choose **Dismiss** or press
  Delete to dismiss the notice. On a narrow tile, open the row menu to find
  **Dismiss**. The result and **Undo** appear at the foot of the tile and in Trackers.
- Select a grid by name at the bottom of the screen. If the names do not fit,
  open the menu under the current name. Point at a name or focus it with Tab
  to preview the grid. Press Ctrl+1 to Ctrl+9 to open a grid by number.
- Select **Arrange** to move, resize, split or remove a tile. The tiles show
  a preview of their contents. Drag a tile to move it or drag its corner to
  resize it. With the keyboard, use the arrow keys to move, Shift with an
  arrow to resize, or Delete to remove. **Add tile**, **Add grid**,
  **Row height** and the grid’s menu are in the band at the bottom. Ctrl+Z
  takes back your changes one at a time, and Ctrl+Shift+Z makes them again. **Put the
  layout back** gives you the grids from before you chose **Arrange**. Escape cancels a
  drag. Choose **Done** to go back to play.

## Plan a session

- Open **Session** to write in the draft. Select its title or press
  **Ctrl+Shift+O** to find another note by number, title, date or text. The best match
  comes first in that order, and the newest of equal matches.
- To change the title or number, choose **Rename…** from the menu at the end of
  the header. To change the date, select it beside the title. Enter a date as
  YYYY-MM-DD, `today`, or a day and a month such as `3 January`. Splat shows the
  full date under the fields. Use Up or Down to change the date by one day. Select **Save
  session**, press Ctrl+S or press Enter to apply all three fields. Escape or
  **Cancel** discards the edit, with Undo.
- Press **Ctrl+N**, or choose **New session…** from the menu at the end of the
  header, to start a draft. Splat proposes the next likely date from the days
  between your last sessions, and shows the last session beside the form. With
  the **Standard session** template, you can start typing under **Plan for
  tonight** straight away.
- Use the menu at the top left to choose **Compare**, **Editor**, **Outline**,
  **Canvas**, **Recordings** or **All sessions**. The button beside the menu
  hides or shows the panel. You can also press `Ctrl+Shift+\`. Press `Ctrl+\` to
  open **All sessions** and type at once to search it. Press it again to close
  the list and go on in the note. The list stays open when you select a note.
  Drag the divider to set the width. Canvas keeps its own width. The panel stays
  beside the draft even in a narrow window. Use **Left** or **Right** on the
  divider to resize it. Double-click it or press **Home** to reset it.
- Choose **Canvas** to arrange notes beside the draft. It shares your
  [World canvases](world-and-loot.md#arrange-notes-on-a-canvas). Select **New canvas**,
  type a name and press Enter. Double-click empty space for a text card.
  To turn it into a note, choose **Make a World note…** on the card menu.
  **Add note** finds a note by its name or text.
  To use the name for a new card, select **Create note** for a plain note
  or **Create by type** for a World entry. **Another type…** lets you find
  or enter a custom type. **Event** creates a World history
  note and leaves the play Timeline unchanged.
  Click a word on a card to edit there. Drag its title or focus the title
  and use the arrow keys to move the card. Press Enter on the title to
  return to the last place you edited on that card, or to start at the top
  on your first visit. Press Escape to return to the title.
  Drag empty space to pan. Use **Overview** to see the layout or **Cards**
  to find a card by name. You can open a card in World and press Alt+Left
  to return to your draft.
- To try an idea, select a card, choose **Draw arrow** and select a second
  card. Give the arrow a label if useful, then press Enter. To change where a
  character is, select the value beside **Place** and choose a location.
  An arrow alone leaves the character’s place unchanged.
- Choose **Insert link** on each card to add a list of links at the end of
  **Plan for tonight**. The cursor follows each new link. To put a link
  elsewhere, select words in the draft or put the cursor where the link belongs.
  After a word or sentence, Splat adds the space before the link. Undo removes both.
  **Remove from canvas** leaves the note intact.
- Splat stores the layouts in `Canvases/` in the campaign folder. Each
  `.canvas` file uses [JSON Canvas 1.0](https://jsoncanvas.org/spec/1.0/).
  Splat shows Markdown file cards and keeps unsupported items in the file.
  After outside edits, choose **Reload canvases**. If a note moved, choose
  **Reconnect** on its card and select the file in its new location.
- Choose **Editor** to see two parts of the same note. Scroll and search each
  side independently. An edit on either side appears in both. Ctrl+Z undoes
  the last edit to the note from either side.
- On a wide screen, **Compare** opens the previous note on the left. Select its title
  or press **Ctrl+Shift+P** to compare another note. **Alt+Page Up** and
  **Alt+Page Down** step through older and newer notes. The reference is
  read-only. It keeps the line breaks you typed. Your draft and the session
  in play stay where you left them.
- Open **Lookup** on the right with **Ctrl+K**. Select **Play session** to open the
  **DM screen**. **Return to play** takes you back to the same live section
  even if you opened another draft.
- Write the plan in the note, under **Plan for tonight**. Splat also reads a heading of
  your own at level 2 or below: `Plan`, `The plan`, `Tonight`, `Tonight’s plan`,
  `Plan for the session`, `Session plan`, `Prep`, `Session prep`, `Preparation` or
  `Scenes`. The first one is the plan. It ends where another section starts, such as
  **Secrets and clues** or **Open threads**, also at a lower level. A fight or group that you
  link elsewhere in the note is not planned. If the note has none, Splat adds
  `Plan for tonight` when you add a fight or a scene, and says so. Tick, change and
  move the scenes in the note.
- Select **Events** above the draft, or press `Ctrl+Shift+E`, to see the session’s events and
  planned fights. It stays open when you change sessions. The events and the note are one page:
  scroll down to write. The line that you type stays where it is when an event comes or goes.
- Select **Fight** to add or create an encounter. Splat adds a link such as
  `- [[Encounters/Bridge Ambush|Bridge Ambush]]` under `Plan for tonight`.
  The link opens the file in Obsidian. You can also use a path with `.md`,
  the encounter ID or a unique name. Each link plans one fight.
- Select **Start fight** to enter setup or **Resume fight** to open a paused fight.
  **Pause fight** on the run page returns to the page where you opened it.
  In setup, choose **Close fight** in the **Fight** menu. After the fight ends, choose it beside the title.
- Open a row to read the event's title, length, place and notes or the
  fight's final HP and log.
- Select **Scene** to add a task line to the plan. Escape keeps unfinished words for later.
  When a completed scene links a World entry, choose **Add to Log** at the end of its line
  to review a new Log line before you add it.

The add row of **Events** has **Fight**, **Group**, **Scene** and **Rest**.
Its menu has **Day**, **Travel** and **Major event**.
To plan a new fight, open **Fight**, type its name and choose **Create encounter**. You stay in the
plan. Select **Edit** on the row when you want to add its creatures.

**Last time** opens the previous session. It shows a plain text excerpt from
`What happened`, the recording recap, the session’s Timeline events, or the first
written line of the note, in that order. Until you play a fight or record, select **Carry over** to bring
forward the recap link, unplayed plan lines and open threads. It brings all of them or, with a
reason, none. The result has an Undo.

A word after the title says where a session stands: **Planned**, **In play** or
**Played**. Quick notes, automatic World
Log entries, party rests, recordings and fights use the session in play. You can open and prepare
another session at the same time. **Return to play** takes you back to your game.
To change sessions, choose **Switch play to this session** in the other
session’s menu. If two notes share a number, Splat names both files.

Play continues between fights and after you stop recording. Select **End play**
on the Session page or in the play bar to finish. The result offers the next steps. **Add 2 events and 1 new note** (with your
numbers) puts the fights, rests and travel of tonight under **What happened**, and the World notes that you made
during play under **People and places**. **Write what happened** takes you to the end of
that section, and **Prepare the next session** starts a draft of it. If Splat closes during play, it opens
that session again. Choose **Resume session** to go on or **End play** to finish.
**Play session** asks first when you already played a session with a past date.

On the DM screen, the **Current section** tile shows one section of the session’s note, with its name as the
title. Go to the next or the previous section with the buttons in the title, or press **Ctrl+Shift+Page Down**
and **Ctrl+Shift+Page Up** from any tile. Select **Sections** to choose one. **Enter** on the tile opens the note there.

### Starting HP and rests

A new fight starts each player at the HP from their last fight in this
session. A fight counts in every session where you play it. Opening it to
read it adds no session. Conditions stay with the fight. Select **Use the
starting HP** to use the values of the sheet and the encounter instead.

Until the fight starts, Setup has the HP that Party shows: after a rest, a
fight, a change on Party or a switch to another session. This also applies to
a saved Setup that you open again. While live sync is on, the HP comes from
the sheet instead. Setup keeps HP you set or corrected until a newer rest or
fight, or a newer number on Party, also one from the sheet. Undo restores the
earlier values.

Open **Rest** in **Events**. Each part has a short and a long rest.

- **Later** adds a task line to the session note. Tick it there.
- **Already taken** adds an event to the selected session. You can also record a rest
  on **Timeline**. That changes no HP. To start the next fight of that session at full HP, press **Start at full HP** in
  the result, or open the event and tick **Party starts at full HP**. The rest needs a session. In a session that you did not play yet, the
  rest changes no HP in older sessions. It counts for the campaign from when you
  play that session or a newer one. Clear the tick to keep the event without that effect. This
  never changes sheets.
- **Now** applies the rest to the session in play and adds its event. The heading says whether
  it also goes to D&D Beyond. A long rest starts the next fight at full HP. A short rest spends no
  Hit Dice. The DM screen and **Party** offer the same actions. Before sending, Splat gives the
  number of sheets that get the rest and names the characters that it skips. **Undo add Long rest**
  removes the event and its HP ruling. D&D Beyond cannot undo a rest.

To spend Hit Dice, use the character's **Sync** tab on **Party**. A confirmed
long rest for one character from Party or the DM screen makes the next setup
use that player's sheet in place of their last fight until they fight again
or Splat closes. Starting HP set in an encounter takes precedence when sync is
off. When sync is on, the first read can use the sheet's HP or raise a conflict
if it differs from your full-HP ruling.

## Edit notes and templates

Click where you want to write, even in an empty note. Headings, bold text,
italics, inline code and link labels keep their formatting as you type.
Splat saves the note as Markdown and keeps the line you type in view.

Press **Ctrl+E** to see and edit Markdown throughout the note or template
that has the keyboard. Press **Ctrl+E** again to return to formatted text.
In the Notes panel or a section tile, this changes only the part of the note
that the editor shows. You keep your place, selection and Undo history.
Folded sections stay folded. Other editors keep their own view.
On the Session page you can also select **Markdown** or **Formatted** below the draft.

**Ctrl+C** copies the selected words. Splat can also paste their formatting
when the clipboard keeps it. **Ctrl+Shift+V** pastes plain text. **Ctrl+X**
cuts the Markdown so you can move a sentence with its links. To keep a
link or a style, select the whole link label or all the styled words.
Hidden comments stay in the note. To copy the Markdown as text, switch to
**Markdown** first.

Drag an image or a Library or Lookup entry into the note. The caret shows
where to drop it. A drop keeps selected words. A paste replaces them.

Use **Sections** to check the word count or jump to a section. Choosing an
empty section from **Sections** or **Outline** puts the caret below
its heading. Splat adds any missing blank lines around your first words
when you type. To rename a heading, click its words.

A vertical line marks the extent of an embedded passage. **Read only** means
you cannot change that text here. Select the name after **From** to open
the original note. Choose **Edit link** to change the reference in your
draft. This also works when Splat cannot find the note. Press **Ctrl+E**
to see the result.

Splat finds a section, such as **Plan for tonight** or **What happened**, by
its heading at any level, in any case. Splat skips `#` lines inside code
blocks, quotes and lists. The section ends at the next heading of the same
level or higher.

The arrow keys move through the whole note. **Ctrl+Z** undoes edits across
it. A pause of 1.5 seconds starts a new Undo step. Splat also breaks long
stretches of typing into smaller steps. Press **Ctrl+Shift+Z** to redo a step.

Press **Ctrl+F** to find text or **Ctrl+H** to replace it. Select words on
one line first to start with those words. Press **Enter** in **Find** to
see the next match.
Press **Ctrl+Enter** to start writing at the match or **Escape** to return
to your earlier position. Under **Find options**, turn on **Whole word**
and **Match case** to find `Ash` without matching `ash` or `Ashford`.
These choices also apply to replacements until you close Find.

Choose **Replace** if the replacement field is hidden. Type what you want
to find, press **Tab** and type the replacement. In **Replace with**, press **Enter** to
replace one match or **Ctrl+Alt+Enter** to replace all editable matches.
Leave **Replace with** empty to delete the matched words. **Shift+Tab**
takes you back to **Find**. One **Ctrl+Z** in the note undoes the replacement.
Deleting a whole bold or italic phrase also removes its formatting marks.
Splat skips a replacement that would split a table cell or break a link.
In Formatted, Replace leaves link destinations alone, even if you select
the whole note. To change a destination, switch to **Markdown**.

Click a task box to tick it. Click a table cell to edit it in place.

In a list, **Enter** starts the next item with a bullet, the next number
or an empty task box. This also works after words in a later paragraph of
an item. If the first bullet would turn the text above it into a heading,
Splat adds a blank line before the list. Press **Enter** on an empty item
to end the list. In a nested list, the item moves out one level. Press
**Tab** to move an item in one level and **Shift+Tab** to move it out.
Press **Backspace** at the first letter of an item to take away its task
box, then its level, then its bullet. At the first letter of a heading, a
quote or a callout, it takes the mark away and keeps the words.
In a quote, **Enter** continues the quote. A blank quoted line keeps both
paragraphs in the quote. Press **Enter** on an empty quote after a bullet
to keep just the bullet.
**Shift+Enter** adds a plain line break.

Select words and right-click them or press **Shift+F10**. The menu shows
**Bold** (**Ctrl+B**), **Italic** (**Ctrl+I**), **Link** (**Ctrl+K**) and
**Look up** (**Ctrl+Shift+K**), which searches Lookup for the words.
You can combine bold and italic. Both also work on words selected in one
table cell.
Use **Link** with words on one line to search for a note. Press **F1** and
look under **In a note** for these shortcuts.

Press **Ctrl+B** or **Ctrl+I** again to remove that style. With no selection
in formatted text, press the key and type. All words have the style until
you press the key again, press **Enter** or move the caret. In **Markdown**,
the keys insert the Markdown marks immediately.

Type `*`, `_`, `` ` ``, `~`, `(`, `[` or `"` over selected words to put the
marks around them. Type `[[` over them to choose a note to link.

Type `#` after a note name to complete a heading, or `#^` for a block.
Leave out the note name to choose a place in this note. Type `|` and
the words to show before accepting the suggestion.

Right-click a link and choose **Edit label** to change its words and keep
its destination. **Change link** or **Ctrl+K** inside the link changes
the destination. **Remove link** keeps the words. **Open beside** opens
the linked note in Lookup. You can also use **Shift+F10** on the link. In the block
you are editing, click to place the caret. To follow the link, use
**Ctrl**+click or press **Ctrl+Enter** with the caret in the link. Elsewhere,
click the link to follow it or click a bold name to open a matching entry
in Lookup. Bold words inside a link follow that link.

An act of Splat on the note (a fight added to the plan, a ticked scene, rewards, a link update)
has its own **Undo** beside its result. It works while the note holds the words that the act
left. After your typing, another act or a change from outside Splat, it changes nothing and
says why. **Ctrl+Z** in the note steps through your own edits since the last such act.

To delete the open note, select **Delete session** from its menu in the page header.
Splat moves the note and any copies with the same ID to the system Trash.
If a file changed since Splat read it, Splat keeps it and tells you why.
If several files share the session ID, Splat lists them before deleting. To keep both, choose
**Make `filename` a separate session** above the draft. Timeline events,
fight runs and recordings keep the original ID. A new note with
the same name gets none of them.

**Undo delete** restores the original files and links, even after you delete the
last note. If another file now occupies the same path, Splat leaves it alone
and tells you why it cannot restore the note. On a disk without a Trash,
Splat always asks first. Deletion there is permanent.

The built-in **Standard session** template has a `Secrets and clues` section
under the plan, for what the players may find out tonight. **Carry over** does
not bring it forward: choose again in each prep which secrets stay. Its words
are never the next session's **Last time**, and never go to the service that
processes a recording. **Page Up** and **Page Down** scroll the note. Open
**Templates** from the menu at the end of the header. Press Escape or select
**Sessions** to return.

Press **Ctrl+J** to write at the end of **What happened** in the current
session. If the heading is missing, you start at the end of the note. On
the DM screen you write in the **What happened** tile, and a second press
takes the keyboard back to where it was. On other pages, or when no such
tile takes words, this opens the **Notes** panel. Splat adds any needed line
breaks with your first words. One **Ctrl+Z** undoes both.

Splat saves notes and templates as Markdown in `Sessions` by default. To move
the folder, open **Campaign → Link and folder**. Splat counts the files that
would stay behind. Choose **Move files and save** to move them. If a file already exists at the
destination, Splat stops the move. **Save without moving** leaves the files
in the old folder. They drop out of view when Splat opens the new folder.

### Link a name as you write

Type `[[` to see the notes of tonight: the ones this note and the session’s note
link to, then the ones you opened last. Type a name to search the campaign and
the books. Your own notes come first. You can also select words and press Ctrl+K.
Press Enter to accept the highlighted row, or use the arrow keys to choose another.
If no name has your words, Enter creates a plain note. You can still choose one of
the notes that has them in its text.
Press Ctrl+K at an unfinished `[[` link to resume it.

Below it, **Create NPC** and **Create location** make that note at once.
Choose **Create by type…** for another type, or to set a place.
Search the types without typing the name again. Set **Place** if needed. Check the destination
and press Enter. Keep typing to finish the sentence, or press Ctrl+Enter
before you move the caret to follow the new link. Beside a running fight,
it goes to the next turn.

### Insert a link with a slash command

Type `/` at the start of a line or word. Choose **Link a note** to find an
entry, World note or heading. To create a World entry, type `/npc`, `/location`,
`/organization`, `/event` or `/storyline`. Press Enter, type the name and press
Enter again. The link replaces the command. **Undo add** removes the new
note and restores the command if the file and link are unchanged.
Escape closes the command without inserting a link. Press Ctrl+K at the
command to resume a name you started.

To roll a character, choose **Generate NPC** and then **Save NPC**.
Type `/gen` and press Enter in the same note to resume the NPC draft.
If you choose **Discard**, use **Undo discard** below the note to restore the
name and all the details. A new roll in that note ends this Undo.

### Manage planned fights

Use **Resume fight** to reopen a saved fight. Its menu offers **Start another fight**
and **Delete the saved fight**, with Undo for deletion. **Remove from plan**
removes the plan link and keeps the words around it. To put the fight or group
back, use **Undo** below the rows before you edit that session's note.
Open a played fight for
its final HP, **Log**, **Whole run** and **Timeline** links.

## Adjust the timeline

**Timeline** saves events in story order in `Timeline.md` in the session folder.
Choose **Start Day 1** to start the clock. If events already exist, choose **Before the first event**
to count them. Choose **Here** to start after the last event, or after the row where you opened
**Add event after…**. The link above the list can move Day 1
back to the beginning. Each day shows a time only after
an event with a length. The button names the day it will start. After a
one-day journey from Day 1, choose **Start Day 2** to mark the arrival.
Choose **Start Day 3** to go on to the next day.
A long rest adds 8 hours and a short rest adds 1 hour by default.
Type a length such as `3h`, `ninety minutes`, `an hour and a half` or `2 days and 4 hours`.
Splat shows the time it counts under **How long** and saves your words. It counts
`overnight` and `all night` as 8 hours. If it cannot read the whole length, it warns
you and leaves the clock in place. A fight with no length leaves the clock in place too.

- Open an event in **Events** to edit **Title** and **Notes**, or follow
  **Timeline** to edit **How long** and **Where**. A new event there starts closed
  and shows its current kind until you give it a title. A new Timeline event opens with **Title** focused.
- In **Where**, type a place or select a suggestion. Press **Ctrl+Z** to undo
  the selection and return to the words you typed. Press **Ctrl+Shift+Z** to redo it.
- After you change **Kind** or **Session**, use **Undo change to Kind** or
  **Undo change to Session** below the event details.
- In **Notes** on either page, type `[[` to link to a note or event. Select a
  link to follow it. While you edit the link, press **Ctrl+Enter** to follow it.
  A link with a path, such as `[[./Ferry]]`, starts from the folder of the
  Timeline file when that folder is in the campaign. `![[Ferry]]` shows the
  words of the note in the event.
  If you create a note or add a new image, **Undo add** removes the file and
  restores the text it replaced. This starts a new typing history.
- Press **Escape** or choose **Close details** to return to the list. Search for a
  date such as `Day 3` to see only that day. An event matches when it holds each word, in any
  order: `ferry varra day 3`. `session 7` finds the events of that session. Open a match to see the line
  in **Notes** or the saved encounter check. Lookup finds these checks too.
  Choose **No session** to find events without a session. Use the arrow
  keys and Enter to open a result.
- Use **Ctrl+N** to choose an event to add. To fill a gap, point at the line beside the events and
  press **+**, choose **Add event after…** on the row above or press **Ctrl+Enter** on that row.
  The new event goes immediately after that row. A session filter sets its session. With no session
  filter it takes the row’s session. Undo takes you to the next visible event or the last one left.
  The words you type in a new event belong to it until your next action. One **Ctrl+Z** in the list
  removes the event with those words, and **Ctrl+Shift+Z** brings both back.
- Press **F2** or choose **Rename…** on an event to change its title. **Undo rename** puts the old title back.
- Use **Alt+Up** or **Alt+Down** on an event to move it one place. Drag it to the gap or use
  **Place after** to move it farther. Press **Escape** to cancel a drag. You can undo a move from **Events** or
  Timeline while the event and the order are unchanged. If a sync splits the two events around
  a gap, choose the gap again before you move or insert an event.
- For **Travel**, go to **Encounter checks** and select **Table for new rolls**.
  Before the first day, checks show the time since departure, such as **After 8 hours**.
  Choose **Roll**, or type a die result and press Enter or **Use roll**.
  **Roll empty rows** skips the results you typed. Two tables with
  the same heading show their source file. **Events** and Timeline share **Undo** for the last change
  to encounter checks. This includes picking a table and choosing **No checks**.
  If you have no tables, open a table in World and choose **Add to roll tables**.
  If a roll links to an encounter or group, use **Assign session** to choose a
  session for the journey. Then you can plan the encounter without rolling again.
- Use **Add to** to file manual entries in another session or choose **No session**.
  A session filter sets **Add to** for as long as the filter is on. Clear it to return to your choice.
  This choice lasts until you leave Timeline or use the link beside it. Play stays in the same session.
  Events outside the filters stay in the list until you change a filter. Combat
  adds its own event when it begins. If you edit that event, Undo of the start clears its result
  and keeps your edits and links. **Redo** puts the result back on the same event.
- Use **Record fight** for a manual record. Where the buttons do not fit on one line, choose **Add event**,
  then **Fight**. To plan a fight, use the session plan.
  A fight linked to combat keeps its kind. A long rest after it goes in the session where
  the fight started. To use a session where it continued, filter by that session first.
  Choose **Add long rest after this fight**,
  then **Start at full HP** if the rest should restore HP in that session.
- If you start a session during a fight, choose **Move it here** to move that
  fight's Timeline event. **Started in** identifies the first session and
  **Continued in** links to later sessions. **Undo move** restores the previous sessions.
  You can still use it after editing another event’s location.
- Use **Copy link** in the event menu, or press **Ctrl+C** on its row. Only Splat
  can follow a Day link. Paste a reference such as
  `[[Timeline#^t-1a2b3c4d5e|Rest at the mill]]` in any note. Splat lists the session notes
  that link to the event. When the title, day number or kind changes,
  **Update 3 links** changes links that still use the old label, with Undo. Splat checks the notes
  before restoring them.
- **Delete event** lists the session notes that still link to the event. You can
  open each one. Its Undo restores that event, even after another deletion.
- You can write your own text below an event in `Timeline.md`. Indent it by four spaces, also after
  an empty line. It moves with the event. **Delete event** deletes it too and tells you so, and
  Undo restores it. Text that is not indented stays where it is. If the last line above your text is
  **Notes**, **Place**, **Duration** or **Result**, your text reads as more words of that field. Below a
  **Result** that Splat wrote, it also stops the updates of the round.
- **Notes** can hold code between code marks (three backticks). Splat keeps the indent and the empty lines in it,
  also while the code has no end mark. Code marks can hide the lines below them. Then Splat refuses to save a
  change of that event, and the message names the code marks. This occurs when marks in your own text below the
  event have no end. It also occurs when **Notes** start with code and the other fields of the event have a tab or
  four spaces before them: put a line of words before the code.
- When an event has two **Notes** lines or two **Result** lines, Splat shows the words of both. In a field with
  one value, such as **Place**, the last line counts. The other line stays in the file as your own text.

## Resolve a changed or missing file

When a file changes on disk while you edit it, Splat keeps your draft.
If several groups of lines changed, use **Previous difference** and
**Next difference** to move between them. You can copy one change from
either side of the comparison.

- On **Session** and in the **Notes** panel, keep writing in the local draft.
  Select **Compare changes** to see both versions and **Hide comparison** to close them.
  You can still play and record. The DM screen shows your draft. The warning stays at the bottom of the window
  when you close the panel. Until you choose, Splat adds no rewards to this note and ticks no rest in it.
  Resolve the conflict before opening another session.
  - **Copy my draft** copies the whole draft as Markdown to the clipboard.
    Both versions stay intact.
  - **Use disk version** opens the file. Its Undo brings your draft back. If the versions still
    conflict, Splat asks you to choose again before it saves.
  - **Overwrite with my draft** saves your latest edits. Its Undo
    restores the previous file if it has not changed again and keeps your
    local draft.
- On Timeline, any change on disk under an unsaved edit asks: Splat merges
  nothing. **Use disk version** reloads the file, with Undo while the file has not changed
  again. **Overwrite with my draft** asks first, because you cannot undo this write.
  The open fight's own updates never ask: after a change or a repair, Splat
  reads the file again. It updates an empty **Result**, “Round 2” or “Ended in round 2”
  for any round number. For “Party won, round 2”, the outcome must match
  an outcome saved with that fight, including punctuation. The run keeps each outcome
  even after **Continue** or **Undo end fight**. Splat keeps other words, extra lines under **Result**
  and repeated **Result** fields, even when you undo the start of the fight.

Timeline saves keep unknown properties, fields and your own lines, around and
inside each event. Splat rewrites only the field lines it changes. Deleting an
event also takes the lines nested under it, and **Undo** puts them back. See
[Timeline's file format](obsidian-file-layouts.md#timeline).

A moved draft can save at its new path. If a session or run folder is gone, choose its
folder before creating more files.

## Record and process a session

1. Tell the table before you record.
2. Select **Record** on the session. Check the microphone. Choose
   **Start recording**. If a different session is in play, choose **Record
   active session** or **Switch and record**. During combat, choose **Pause
   fight** before switching. Press **Ctrl+Shift+R** on any page or select
   **Stop recording** in the header to finish.
3. In **Settings → Recording and processing**, choose the speech service
   and the service for **Transcript and summary**. Paste the keys each service
   needs. Select **Save settings** (Ctrl+S). Confirm any key replacements.
4. Choose **Recordings** from the left panel menu. On the recording’s row, check which service will receive the
   audio and text before you select **Process**. You can keep working.
5. Select **Summary** or **Transcript** on the row to read the result. **Working files**
   holds the raw transcript and the steps between. Review the generated text and
   suggested events. Use **Add** beside a suggestion to put it on the Timeline. You can still use **Undo add** on
   Timeline after you leave **Recordings**, until the event changes.

Splat sends audio for processing when you select **Process**. It uses
`pw-record`, `parecord`, or `arecord` to write 16 kHz mono WAV files under
`Sessions/Recordings/<session id>/`. If Splat closes unexpectedly, its recorder
stops and the file stays. A recording failure appears on its row. Hover for the
recorder's message. If the input is missing, choose **Choose an input**. If the
input is available, use **Record again**. When the WAV is missing, its results
stay listed as **Audio removed**. To listen, choose **Open audio** in the row's menu or **Open audio** while reading the text. In **Find**, select **Go to
match** to read that part or add the matched event. Escape returns to your
previous place. Choose **Show in folder** in the row menu
to find a saved recording or open its folder if the file has moved.

If processing stops, select **Continue processing**. To replace a result,
choose **Process again…** and review the confirmation. This requires the
complete saved transcript. Splat reuses it without sending audio again or
asking for a speech key.

### What processing sends and saves

Splat keeps a separate key for each provider, service address and task in
the desktop keyring. Switching services keeps your previous keys. In
**Saved keys**, you can check the list and remove individual keys.
**Discard** clears pending edits. You cannot undo a discarded key paste.
If a key fails to save, select **Try again** before you close Splat.

The speech service receives the audio. If the speech model accepts a prompt,
Splat also sends the session and campaign names and up to 500 characters of
earlier transcript text with each part. A speech service on this computer can
work without a key. Splat saves the raw transcript as
`<recording>.transcript.md`. If transcription stops partway through,
**Continue processing** resumes from the next part.

The transcript service receives the raw transcript, session name, notes and
events. It first cleans the text and proposes Timeline events, then checks
that work against the raw transcript and writes the review and summary.
If review fails, continuing can also send the saved clean transcript, including
any edits you made to it. Process again starts from the raw transcript.
Check the service and the files listed for each recording before you start.

The default uses the Codex CLI with your
Codex sign-in. Anthropic and OpenAI-compatible services are also available.
The raw transcript stays intact. Review the generated text before adding it
to your notes.

[Back to the user guide](user-guide.md).
