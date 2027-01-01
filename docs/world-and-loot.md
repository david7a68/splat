# World notes, trackers and loot

## Find and edit a World note

- Open **World** to browse campaign notes. Press Ctrl+P to search in Lookup from any page.
- Group the list by **Places**, **Types**, **Folders** or **Stories**.
  Select **Show details** to see the place, type and summary of each note.
  Follow Markdown and Obsidian links in the reader. If several files match a
  link, choose one.
- In an editable note, click a missing link or put the caret in it and press
  Ctrl+Enter. Use **Choose existing** to search for the right note or **Create**
  to write a new one. Check its path first. For example, `[[Places/Old Ford]]`
  creates `Places/Old Ford.md`. Labels and links to headings or blocks stay in
  place. Escape leaves the link alone. **Things to check → Notes to write**
  shows where the link occurs. Choose **Repair in** to edit it in that World
  or Session note.
- Search by name or alias. An exact match comes before a partial name or a
  mention in another note. In a field such as **Place**, use the arrows to
  choose between matching files, then press Enter. If a plain note already
  has that name, give it a type in World before you assign it.
- Select an excerpt to open that passage. **Open in World** keeps the passage
  you found in Lookup. Use **Sections** to see the word count, choose a heading
  or choose another match by its heading and line number. Alt+Left and Alt+Right
  also work for jumps within the same note.
- In **Connections**, **Backlinks** shows links to this note. **Mentions**
  shows plain references. Select **Show 5 more**, for example, to see more
  excerpts. Use **Link mention** to add a link there. Use **Undo** to remove it.
- Edit plain notes and typed entries in World or Lookup. Click a line or
  press Tab to edit the formatted words. In an empty note, type at the prompt.
  Editing a plain note keeps its properties and adds no Splat fields.
  Press Ctrl+E to edit the Markdown throughout the note. Press Ctrl+E again to return.
  See how to [edit link labels and format text](sessions-and-timeline.md#edit-notes-and-templates).
  Splat saves the text after two idle seconds or ten seconds from the first
  edit, whichever comes first. It also saves when you press Ctrl+S or leave the note.
  Alt+Left returns to the passage and selection you left. Ctrl+Z undoes typing
  in that note, even after you visit others. Splat keeps this history for
  the last 32 notes you edited, until the file changes or you close the window.
- In a note, Ctrl+F finds text. Press Enter to see the next match.
  Escape closes Find and selects the match if you can edit it.
  Typing replaces the selection. Press Ctrl+Z to undo that change.
  Without an editable match, Escape returns to the note. Ctrl+Enter
  selects an editable match even if you opened Find elsewhere.
  To replace a name, press Ctrl+H and choose **Whole word** and **Match case**
  in **Find options**. One Ctrl+Z in the note undoes **Replace all**.
- **Recent play** shows excerpts from saved notes. Select the source name to
  open the exact passage, even in a read-only session. When you edit a session,
  you can leave the entry open. The excerpts refresh after each save.
  **Updating…** means Splat is still checking the index.
- In **Tasks and questions**, filter by question or source. Select **Answer…** in the
  list or in a note. Select **Save answer** or press Enter or Ctrl+S to add
  your answer and tick the task. Each question keeps its own draft until you
  save or discard it. **Undo** reopens the question with your answer ready
  to edit. Press Ctrl+Shift+Z before editing to save the same answer again.
  For identical questions under one heading, open **Recent actions** to
  find each answer. Undo the most recent one first.
  If a question changes or closes, find the unfinished answer above the list.
  You can edit it or choose **Copy my draft**. Use **Move to another question**
  to give it to an open question in the same note. If none is free, add or
  reopen a question first.
- **Add to Log** keeps the session and day from when you started the line.
  Between sessions it uses the last session with a record of play: a fight, a
  recording or words under **What happened**. A session that you skipped gets
  no line.
  Select the stamp before the line to use the session and day of the moment,
  or to remove them. A line from a scene keeps the session that contains it.
- Open **⋯** on a note or its row for **Copy link** and **Open in Lookup**.
  Select **Rename…**, or press F2 on the row. Enter a new name and select
  **Rename** to move the file and update its links and canvas cards.
  **Rename and keep alias** lets you find the note by its old name too. When
  other notes use that name without a link, the dialog says how many, and Enter
  keeps the alias.
  If the name cannot change, the dialog shows the reason. Escape closes it
  and drops the new name.
  If you moved a note outside Splat, choose **Reconnect** on its card. When
  the note has a unique ID, Splat suggests its new name. Check the path first.
- Select **Delete note** on the same menu, or press Delete on the row.
  Splat moves the file to the Trash. If the disk has no Trash, confirm **Delete
  for good** first. If other files link to the note, Splat asks about the links. Open them from the warning, or use
  **Copy file list** for all paths. **Delete and keep the names as text** removes
  the note and turns each link to it into plain words. Use **Undo** in the footer
  to restore the note and its links while the campaign is open.
- Choose **Edit in Obsidian** under **⋯** on a note.
  Splat tries to save your text first and checks for changes when you return.
  If the write fails, Splat keeps your words. Fix the problem and select **Retry save**.
- A warning above the text tells you if the file or campaign folder is read only.
  Keep typing in your local draft. Make the file or folder writable and press
  Ctrl+S. **Saved** confirms the write.
- The line under the title shows the type and the values of an entry. Press a
  value to change it there. **Status**, **Priority** and **Visibility** open
  a menu. Choose **Clear value** to remove the value. For **Status** and
  **Priority**, choose **Other…** to type your own words.
  To change a link, press the small button after it. The link
  itself opens the note.
- Select **Add field** at the end of the line for a value that the entry does
  not have yet: a place, a group, a status, a stat block or a home base.
  Choosing a result saves that field. A place can be a location or a note of
  your own type, such as `region`. If a note has the name but cannot be the
  value, Splat tells you its type. **Create location** or **Create organization**
  saves the link and creates the note at the path shown. **Create by type…**
  keeps the name so you can choose another type, check the template and set
  a place. **Create and link** saves both changes. **Undo** reverses them together.
  When the value already links to a note that is not there yet, **Create** makes
  that note and keeps your link.
- To fill several values, choose **Add field → Edit text fields**. Use Tab to
  go to the next field. Press Enter or select **Done** to close them.
- A field saves when you press Enter, Escape or Ctrl+S, and when you go to
  another place. While you type, it also saves after two seconds without
  typing or ten seconds from the first change. The note text saves separately.
  During play, the timer does not save **Status**, because a new status adds
  one Log line. **Undo** restores the old status and removes that line.
- Words that Splat cannot save stay in the field. Splat shows the reason with
  **Discard** and **Save**. After a crash, check each restored field and
  select **Save**.
- If the file changes while you write, keep typing in the local draft.
  On a card or a screen tile, select **Choose in Lookup** to review your work.
  **Compare changes** shows the two versions below the editor.
  **Overwrite with my draft** saves your latest words and keeps the properties
  on disk. It offers Undo. If the file changed again while you looked,
  Overwrite writes nothing and shows the new version.
  **Use disk version** opens the file. **Undo reload** brings
  back your draft. If a value changed in the file while you edited it, Splat
  asks which one to keep. If Splat cannot read a value, the warning says how
  to write it. Fix it in Obsidian. You can still save the other fields.

World includes campaign Markdown notes. Session notes, templates, recordings,
tracker and Timeline files, and files in hidden folders have their own views or
stay out of World. Unreadable notes appear under **Cannot be read**.
Select the count above the list to choose a file. **Close note** keeps a repair
draft and leaves your search in place.

## Filter World notes

Use **Filter notes** in World, or the filter button in Lookup or **Add note**
on a canvas. Choose a filter, type a name with or without spaces and press
Enter. To type a filter directly, put quotes around names with spaces.

- `in:Ixdoash` finds notes whose **Place** is Ixdoash or a place inside it.
- `type:npc` finds NPCs. Use quotes around a type with spaces, as in
  `type:"River Pilot"`. In Lookup, `type:` also takes a creature type or a kind:
  `type:undead`, `type:spells`, `type:sessions`.
- `mentions:"Mara Venn"` finds notes that name or link to Mara.

Combine filters with text. A note must have every word, in any order: in its name,
its facts or its text. For example, `in:Ixdoash type:npc reliquary`
finds NPCs in the city or its districts whose notes have “reliquary”.
Choose a suggestion with the arrow keys and Enter. If two notes share a
name, choose the file by its path. Escape closes the suggestions.
In World, open **Filter notes** to remove a typed condition.
In a Lookup tile, open the filter count to remove a filter. Clear all filters
before using the search words to [create a note](#create-a-world-note).

## Arrange notes on a canvas

Open **World** and select **Canvases**. You can start before the first
session. Choose **New canvas** or **New ▾** then **Canvas…**, type a name
and press Enter. Double-click the tab or press F2 on it to rename the canvas.
Choose **Add note** or press Ctrl+N and type a name. Enter adds a clear name or alias match.
If several names match equally well, or only the text matches, press Down
to choose a file before you press Enter. Choose **Create note** for a plain
note, or open **Create by type** and choose **NPC**, **Location**,
**Organization**, **Event** or **Storyline**. Choose **Another type…**
to find a campaign type or enter one of your own. The new card opens for writing
with the [starter headings or template for that type](#create-a-world-note).
For an NPC with the built-in headings, type the summary first.
A World event leaves the play Timeline unchanged.

You can also open **⋯** on a World note or its row and choose **Add to canvas**.
Lookup has the same choice, and you can drag a World note from its results to the place on the board.
Right-click empty space and choose **Add note here…** to put its top left corner there.
An outline shows where the card will go when it fits. You can double-click
another point while searching. After a detour to another card, **Add note**
brings back the search words. A filtered search stays available after you
add a card so you can add another match. **Cancel** clears it.
Matches marked **On canvas** take you to the existing card.

For a quick idea, double-click empty space, or select no card and type. You can also paste text
onto the board with Ctrl+V. The words belong to the canvas. Double-click the
text card or press Enter to edit it. Choose **Done** or press Escape to finish.
Undo on the board takes back all the words from that visit.
To join a new text card to a card, drag from a dot at the edge of that card to empty space and
choose **Text card**, or choose **Add linked text** in its menu. The card and its arrow share one Undo.

To use the idea elsewhere, right-click the text card or press Shift+F10.
Choose **Make a World note…**. Keep the first line as the heading or type
another name to keep all the words below a new heading. Press Enter.
The card stays in place with its arrows. Undo restores the text card and
removes the new note if both files are unchanged and nothing else uses the note.

Drag empty space to pan. Select **Fit** to see how the cards connect.
Use **Find a card** to search by name, type or file. A click selects a
card and keeps the zoom. Select the percentage or press Ctrl+0 to return
to 100%.

Drag a title to move a card. With the title focused, use the arrow
keys to move it, or Shift and an arrow key to move it five steps. Hold
the key to keep moving. Release it to save one move, or press Escape to
cancel. Use
Ctrl+Alt and an arrow key to go to the next card in that direction.

Select a note or text card and drag its lower right corner to change its size.
With the title focused, press Ctrl+Shift and an arrow key. Press Escape to cancel a drag.
Right-click a card or press Shift+F10 and choose **Card colour…**.
Choose one of six colours or **No colour**. On pictures and links the menu
opens straight to the colours. On the name of a group, choose **Group colour…**.

On a note card with room for text, double-click a word to edit there.
Press Enter on the title to return to your last edit or to start at the top
on your first visit. On a compact card, a double-click or Enter opens the
note in World. You can also choose **Open in World** for the full note and
its connections. Press Alt+Left
to return. **Draw arrow** connects two cards without changing either
note’s fields. Press A on a card’s title to choose the other card by name.
Drag from a dot on a card to another card to draw an arrow without a label.
If an arrow is there already, drag from its dot for a new one. Click the dot to select that arrow.
Drop on empty space to choose or create a linked note there. You can also
press Shift+F10 on the card title and choose **Add linked note…**.
Select the line or its label, then choose **Go to target** to visit the
other card. Double-click the line or label to edit its words.

To plan the session, open [**Canvas** beside the session draft](sessions-and-timeline.md#plan-a-session).
You can continue on the same canvas and insert links from its cards.

## Create a World note

Start the summary in the first paragraph. Splat shows it in search results and
on related pages. Each built-in type offers **Tags**, **Aliases**, **Visibility**,
**Relationships** and an image. For the image of a person, select **Add field** →
**Choose portrait…** or **Paste portrait**, or drop a picture file on the title.
Use a semicolon between tags or aliases. Write `\;` for a semicolon inside a name.
The first picture in the text also stands at the title and in the list.

| Type | Fields for this type | Starter headings |
| --- | --- | --- |
| NPC | Occupation, species, pronouns, disposition toward party, role in organization, portrait, home base and stat block. Status starts at **alive**. | Appearance, Personality and mannerisms, Voice, Motivations, Secrets, Background, Log |
| Location | Category, controlled by, population, government, environment, map and connected locations | Description, First impressions, Points of interest, Services, Dangers, Secrets, History, Log |
| Organization | Category, leader, home base (headquarters), disposition toward party, allies, rivals, territory and emblem | Purpose, Beliefs, Goals, Structure and ranks, Resources, Methods, Secrets, History, Log |
| Event | Category, When, Until, participants, caused by, related storyline and outcome | What happened, Causes, Consequences, Different accounts, Secrets, Log |
| Storyline | Category, priority, quest giver, involved parties, relevant locations, parent storyline and reward. Party status starts at **Lead**. | Party plan, Waiting for, Background, Objectives, Clues, Complications, Possible outcomes, Reminders, Log |

**Visibility** records how much the party knows. Choose **DM only**,
**Known to party** or **Partially revealed**. This label does not change who
can open the file or hide any text.

Set a link on one entry. For example, select Mara as the **Leader** of the
City Watch. Open Mara to see the City Watch under **Relationships**.
Change or remove the link on the City Watch page. For a new guild, choose
**Organization**. On a guild or an existing faction, choose **Add member**
and select an NPC. Splat adds the guild to that person’s **Member of** list.
You can undo the change from the guild. For a relationship with your own words,
select **Add field** → **Relationship…**, type `Mentor of` and choose Mara.
You can follow the link from either page. A status like **Missing** follows
the name. If the list says **No existing note matches**, you can create
a note from the link field. Check the folder and file name in the list
before you press Enter.

When you leave a thread unfinished, the drafts menu names the note and
the session. If two sessions have the same number and title, check the
folder and file name after the title. Choose the draft to continue it.
If a different session is in play, you can copy the words or discard the
draft. Play the session that owns the thread to edit it.

New notes use the headings above unless you supply a template. A template or
plain note keeps any status and dates you set. Giving an existing note a type
also keeps the text you already wrote. In World or Lookup, open the menu with
the type under the title and choose another type. The same file
keeps all its values, even those the new type hides. Use **Undo** to restore
the previous type or return to a plain note.

Choose **Note** and leave Type empty for a plain note. Open the menu in
**Type** to choose a type. Use **Organization** for a guild. Select
**Another type…** to find a campaign type such as `faction` or enter a new one.
Check the file and template before you create the note.

To add several notes to the same place, right-click the place in the list and
choose **Show only this place**. For example, choose it on Bellhaven and create
Beacon Hall, then Fog Market. Both belong to Bellhaven. Select **Show all
places** when you are done. With all places in the list, Splat suggests the
current location or the place of the open note. Choose another
place, or select **Clear place** at the end of the list to remove it.
In Lookup and **Add note** on a canvas, choose a place for a typed note
after you enter its name. A new search clears that choice. A generated NPC
keeps its place when you leave the card.

For an event, select **+ When** and enter a date such as `120 years ago`.
Splat counts back from Day 1. Use **+ Until** for the end of a span.
Press Enter to save each date. Leave When blank until you know the date.
A dated entry appears in **History** on the pages it links to.
Creating a World event leaves the play Timeline unchanged.

- In World, open **New** and choose a kind of note. Escape puts the form
  away and the link **Unsaved note** at the top brings it back. Create or discard
  that note before you start another. In **Things to check**, **New note…**
  starts the named note. When Splat makes a note, you can type in its body
  immediately.
- If an unfiltered World search finds no matching title or alias, select
  **Create “name”…** or press Ctrl+N to use the search words as the name.
  This works even when the name appears in the text of another note.
- In Lookup, select **New NPC**, **New location** or **Create by type**
  to use the search name. To give a plain note a type,
  use **Give this note a type**.
- To start each new note of a type with your own headings, put a template
  named for the type, such as `NPC.md`, in the session folder's `Templates`.
  See [Templates](obsidian-file-layouts.md#templates).
- Select **Generate NPC** to roll a name, look, manner and want. Select
  **Reroll** beside one part to roll only that part, or **Reroll all** to try
  again. **Undo reroll** brings back the NPC from before either action.
  Edit any field, check the path and select **Save NPC** to write the note.
  Enter in any field or Ctrl+S also saves the NPC. If another note has the name, the card stays.
  Change the name and save again.
- Choose **Add field → Stat block** to give an NPC combat stats. An NPC
  with a stat block can join the open fight through **Add to fight**. Splat
  uses the NPC's name and leaves the encounter template in place.
  If the NPC is already in the fight, use the link in World or Lookup to go
  to that participant, even during Setup.
  If the NPC needs a stat block, **Add to fight…** opens its search. Type
  the creature’s name and press Enter. Escape clears what you typed.
  When the search is empty, Escape closes it. Press Escape again to close the form.

To use your own generator tables, mark tables in World notes with the keys
`npc-name`, `npc-look`, `npc-manner` or `npc-want`. The first table in path
order wins. Missing or invalid tables fall back to the built-in lists.

## Make a table rollable

A table rolls in World and Lookup when its first column holds a die's ranges
(`1-2`, `3`, `4-6`) that cover every result, or when its header names the dice
(`d6`). A first column headed **Level** rolls only with a marker.
Loot, journeys and the NPC generator need the table’s key. Select
**Add to roll tables** under a rollable table, and Splat writes a roll marker above
it. You can also write the marker yourself. Use numbers or ranges in the first
column and cover every result the dice can roll.

```markdown
<!-- splat:rolls key=gifts dice=1d6 -->

| d6 | The crowd throws |
| --- | --- |
| 1-3 | A knife |
| 4-6 | A potion |
```

Select **Roll** or type a result from your own dice. The result stays under
the table, with **Copy** and **Add to Log**, until the next roll or a change to
the note. During a fight, the result goes in the run log and can be undone.

In Timeline, open a **Travel** event. Under **Encounter checks**, choose a
marked table from **Table for new rolls**. In the session plan, choose
**Roll for encounters** to start checks. On either page, select **Roll** or
type your result and choose **Use roll**. **Roll empty rows** skips results
you have typed. Saved checks stay with the journey. If a result links to an
encounter, you can add it to the plan.

## Set up a house rule and its trackers

1. Open **Trackers** (Ctrl+T) and select **New tracker**. Give it a name and a
   start. Add a goal or a reminder if you want one. The buttons add 1 and
   subtract 1. Change the numbers or give the buttons names. Clear both
   fields of a button to leave it out. **Save tracker** puts the tracker
   in play. Escape keeps your changes in a draft at the top of the list.
   Use the tracker’s menu to edit or delete it. **Open note** takes you
   to the house rule note for tables and other effects.
2. Or write the note yourself: a `rule` note with
   `implementation: splat:house_rules`, its trackers in a
   `splat:yaml path=splat_members` block. In **Campaign → Rules and runs**,
   enable the note under **House rules in play** and save.
3. Press Ctrl+T to open **Trackers**. Press it again to return to your
   reference or close the panel if it was closed before. Splat remembers
   your place in Trackers. When a notice is due, Trackers opens at the top.
   Ctrl+K takes you to the Lookup search.

If the tracker data block contains a YAML comment, the form names the file.
Select **Open note** to make changes there. Splat leaves the whole block
alone, even on Undo. You can still change counts and use the buttons.

Use the quick actions to change a tracker. To set a value directly, select the
value, type the number and press Enter or leave the field. Escape cancels.
If a number is out of range, Splat keeps your entry and shows the current value.
You can switch programs and come back to finish typing.
An action that asks for an amount waits for Enter. A tracker with `per` has
one line per name. A value that crosses a mark raises a **Due** notice.
If you cannot see it, select **Show** at the top to clear the filter
and go to the notice. Review the suggested rolls and changes.
Select **Roll** to let Splat roll on a table. To use your own dice, check the die
shown for that table, enter your result and press Enter or select **Use roll**.
For a table with several names, Trackers shows
who rolls next and how many rolls you made. Select **Done** to apply the checked
changes or **Dismiss** from the menu to skip them. Undo restores your choices.
See an [example house-rule note](design/world-examples/heralds-tournament.md).

If a tracker has two marks at the same value, Splat uses the first. Select **Open note** to
give each mark a different value. Use each table key once per mark. For several rolls on
the same table, put the names together, as in `{table: rival_track, for: [Old Guard, Keyring]}`.

Day marks use the Timeline clock. In `day_marks`, `at: 721` means the start of
Day 721. `every: 30, from: 2` means Day 32, Day 62 and so on. If several days
are due, **Done** names the oldest day and handles that day only.
**Dismiss 2 days of Market**, for example, clears both Market reminders.
Single dates move to **Finished** with the day and outcome. Splat pauses day
notices if it cannot read the Timeline or if its file changed during an unsaved
edit.

Tracker actions save to `Trackers.md`. Select **Add to Timeline** on the latest
result in Trackers or on the DM screen to record it as a Major event. You
can edit the result in the event's Notes. Use **Undo** on a result to reverse
that action while Splat is open. Ctrl+Z takes back one press at a time.
Ctrl+Shift+Z restores the same numbers and rolls. A separate Timeline event
stays until you undo its own addition. If later changes depend on an action, select
**Review delete…** to see them, then **Cancel** or **Delete together**. To remove
an older action, open the tracker's history in its house-rule note. If one press
made several changes, check the sessions and values before deleting them together.
If the entry is gone, check the history for its current values. Press Escape
to return to the tracker.

## Prepare and award loot

1. In the encounter editor, go to [**Encounter loot**](encounters-and-runs.md#prepare-loot)
   below the roster. Type a reward such as `30 gp`, select **All items…**
   to search for an item, or select **Roll on a table…**. For a creature’s
   own loot, select **Edit** on its roster or group row and expand **More changes**.
2. When a creature drops to 0 HP, open its loot from the run. After the fight,
   the ended view lists the encounter's loot and the loot of creatures at 0 HP.
   Select **Roll all** to make the remaining rolls as one Undo step.
3. Select **Copy loot** for a Markdown list. In the session plan, choose
   whether to **Include XP**. Splat takes the default from the last reward
   block in this note or, if there is none, from an earlier session.
   Select **Add rewards** to put the fight link, loot and optional XP in
   **Loot and rewards**. **Undo add rewards** removes this fight’s block.

Splat saves encounter loot in the note under `## Loot`.

```markdown
## Loot

- 30 gp
- [[Potion of Healing]]
- Roll 2× gems
```

[Back to the user guide](user-guide.md).
