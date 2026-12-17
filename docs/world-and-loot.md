# World notes, trackers and loot

## Find and edit a World note

- Open **World** to browse campaign notes. Press Ctrl+K to search from any page.
  Follow Markdown and Obsidian links in the reader. If several files match a
  link, choose one. If none match, Splat offers to create a note.
- Edit plain notes and typed entries in World or Lookup. Click a line or
  press Tab to edit the formatted words. In an empty note, type at the prompt.
  Editing a plain note keeps its properties and adds no Splat fields.
  Press Ctrl+E to edit the Markdown throughout the note. Press Ctrl+E again to return.
  See how to [edit link labels and format text](sessions-and-timeline.md#edit-notes-and-templates).
  Splat saves the text
  2 seconds after you stop, when you press Ctrl+S and when you leave the note.
  Ctrl+Z undoes your typing.
- **Recent play** shows excerpts from saved notes. When you edit a session,
  you can leave the entry open. The excerpts refresh after each save.
  **Updating…** means Splat is still checking the index.
- In **Questions**, filter by question or source. Select **Answer…** in a note
  to keep the text in view. Press Enter or Ctrl+S to save the answer and resolve
  the question. Escape keeps the draft. Each question has its own draft.
- **Add to Log** keeps the session and day from when you started the line.
  If the current session or day changes, you can select the new stamp
  before saving. A line from a scene keeps the session that contains it.
- Open **⋯** on a note or its row for **Copy link** and **Open in Lookup**.
  Select **Rename…**, or press F2 on the row. Enter a new
  name and select **Rename** to move the file and update its links. Escape
  keeps the new name as a draft. Open **Rename…** again to finish or discard it.
  If the name cannot change, the dialog stays open and shows the reason.
- Select **Delete note** on the same menu, or press Delete on the row. Splat
  keeps the note if a link or a draft needs it. Open the linking note from the
  warning. Use **More files** for the next links or **Copy file list** for all
  paths. Use **Undo** in the footer to restore a deleted note while Splat is
  open. Use **Older** and **Newer** to find another deletion.
- Use **Edit in Obsidian** on the file line or under **⋯** on a typed note.
  Splat tries to save your text first. If a file is read-only, Splat keeps your words.
  Make the file writable and select **Retry save**.
- Change a typed entry where you read it. Use the plus buttons below the
  existing values for common fields. On an NPC you can add a place, group,
  status, stat block or home base. Select **Add field** for the other fields
  for this type. Select **Change** beside a value to edit it. Choosing a result
  saves that field. **Create location** or **Create organization** saves the link and makes
  the new note. **Undo** reverses both changes.
- Select **Change** beside a status. Press Enter or Ctrl+S in that field, or select
  **Save status**. Escape closes an unchanged field and keeps unfinished
  words. Your note text saves independently.
- If the file changed on disk while you had unsaved words, compare your draft
  with the disk version. **Overwrite with my draft** saves your words and keeps
  the values on disk. It offers Undo. If the file changed again while you
  looked, Overwrite writes nothing and shows the new version.
  **Reload and lose my draft** uses the disk version. **Undo reload** brings
  back your draft. If its text still conflicts with the file, Splat asks you
  to choose again before it saves. If the saved status changed while you
  edited it, Splat asks which value to keep.
  If **Part of** is invalid, fix its group links in Obsidian. You can still save
  other fields.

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
  `type:"River Pilot"`.
- `mentions:"Mara Venn"` finds notes that name or link to Mara.

Combine filters with text. The words must match as one phrase.
For example, `in:Ixdoash type:npc reliquary`
finds NPCs in the city or its districts whose notes match “reliquary”.
Choose a suggestion with the arrow keys and Enter. If two notes share a
name, choose the file by its path. Escape closes the suggestions.
In World, open **Filter notes** to remove a typed condition under **Edit search**.
In a Lookup tile, open the filter count to remove a filter. If a plain name has
no matches in the outline, select **Create note…** to use it for a new note.

## Arrange notes on a canvas

Open **World** and select **Canvases**. You can start before the first
session. Select **New canvas**, type a name and press Enter. Choose **Add note**
and type a name. Pick an existing note, choose **Create note** for a plain
note, or open **Create by type** and choose **NPC**, **Location**,
**Organization**, **Event** or **Storyline**. Choose **Another type…**
to find a campaign type or enter one of your own. The new card opens for writing
with the [starter headings or template for that type](#create-a-world-note).
A World event leaves the play Timeline unchanged.

You can also open **⋯** on a World note or its row and choose **Add to canvas**.
Double-click empty space to put the top left corner of a new card there.
When the board fits beside search, an outline shows where the card will go.
Matches marked **On canvas** take you to the existing card. Search stays
beside the board when there is room for both.

Drag empty space to pan. Select **Overview** to see how the cards connect.
Choose a card to return to reading size, or use **Cards** to find it by
name, type or file. Drag a title to move a card. With the title focused, use the arrow
keys to move it, or Shift and an arrow key to move it five steps.

Select the card’s text or press Enter on its title to edit. For the full
note and its connections, use **Open in World** on the card. Press Alt+Left
to return. **Draw arrow** connects two cards without changing either
note’s fields. Select the arrow label to go to the other card.

To plan the session, open [**Canvas** beside the session draft](sessions-and-timeline.md#plan-a-session).
You can continue on the same canvas and insert links from its cards.

## Create a World note

Start the summary in the first paragraph. Splat shows it in search results and
on related pages. Each built-in type offers **Tags**, **Aliases**, **Visibility**,
**Relationships** and an image. Enter the image path within the campaign,
such as `Art/Watch.png`. Use a semicolon between tags, aliases or named
relationships. Write `\;` for a semicolon inside a name. For a relationship, type
the role and select **Link a note**. Choose by path when two names match.
Enter the next role to add another relationship, then save the field.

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
Change or remove the link on the City Watch page. To list members, set
**Part of** on each member. For a relationship with your own words,
select **Add field** → **Relationships** and enter `Mentor of [[Mara]]`.
You can follow the link from either page.

New notes use the headings above unless you supply a template. A template or
plain note keeps any status and dates you set. Giving an existing note a type
also keeps the text you already wrote.

Choose **Note** and leave Type empty for a plain note, or enter a type of
your own. Existing types such as `faction` keep their names.

For an event, select **+ When** and enter a date such as `120 years ago`.
Splat counts back from Day 1. Use **+ Until** for the end of a span.
Press Enter to save each date. Leave When blank until you know the date.
A dated entry appears in **History** on the pages it links to.
Creating a World event leaves the play Timeline unchanged.

- In World, open **New** and choose a kind of note. Escape puts your work
  away. Choose the same kind again to resume it, including after a restart.
  In **Things to check**, **New note…** starts the named note. Use **Continue**
  to switch back to a draft you started earlier.
  When Splat makes a note, you can type in its body immediately.
- Select **New NPC** or **New location** in Lookup to use the search name.
  Splat saves the note in `NPCs/` or `Locations/`. To give a plain note a type,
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
- Use **+ Stat block** to give an NPC combat stats. An NPC
  with a stat block can join the open fight through **Add to fight**. Splat
  uses the NPC's name and leaves the encounter template in place.

To use your own generator tables, mark tables in World notes with the keys
`npc-name`, `npc-look`, `npc-manner` or `npc-want`. The first table in path
order wins. Missing or invalid tables fall back to the built-in lists.

## Make a table rollable

A table rolls in World and Lookup when its first column holds a die's ranges
(`1-2`, `3`, `4-6`) that cover every result, or when its header names the dice
(`d6`). Loot, journeys and the NPC generator need the table's key: select
**Add to roll tables** under the table, and Splat writes a roll marker above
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
the note. During a fight, the result goes in the run log and can be undone. In Timeline, **Roll for encounters** on
a Travel row uses the campaign's marked encounter tables. Results stay with
that journey. If a result links an encounter, you can add it to the plan.

## Set up a house rule and its trackers

1. Open **Trackers** (Ctrl+T). With no house rule note, select **Make a house
   rule note**. Splat writes `House rules.md` with an example tracker and puts
   it in play. Select **Edit rule** on the result to change the example in
   Library. Save the note and press Ctrl+T to return to Trackers.
2. Or write the note yourself: a `rule` note with
   `implementation: splat:house_rules`, its trackers in a
   `splat:yaml path=splat_members` block. In **Campaign → Rules and runs**,
   enable the note under **House rules in play** and save.
3. Press Ctrl+T to open **Trackers**. Press it again to return to your
   reference or close the panel if it was closed before. Splat remembers
   your place in Trackers. Ctrl+K takes you to the Lookup search.

Use the quick actions to change a tracker. To set a value directly, select the
value, type the number and press Enter. A tracker with `per` has one line
per name. A value that crosses a mark raises a **Due** notice. Review the
suggested rolls and changes. For a table with several names, Trackers shows
who rolls next and how many rolls you made. Select **Done** to apply the checked
changes or **Dismiss** from the menu to skip them. Undo restores your choices. After a restart, select the changes again before you press **Done**. [Example house-rule note](design/world-examples/heralds-tournament.md)

Day marks use the Timeline clock. In `day_marks`, `at: 721` means the start of
Day 721. `every: 30, from: 2` means Day 32, Day 62 and so on. If several days
are due, **Done** names the oldest day and handles that day only.
**Dismiss 2 days of Market**, for example, clears both Market reminders.
Single dates move to **Finished** with the day and outcome. Splat pauses day notices if it cannot read the Timeline or if its file has changed
during an unsaved edit.

Tracker actions save to `Trackers.md`. Select **Add to Timeline** on the latest
result in Trackers or on the DM screen to record it as a Major event. You
can edit the result in the event's Notes. Use **Undo** to reverse the latest
action in the session, even after restarting. If that would also remove later
rolls or changes, review them by session and select **Cancel** or **Undo together**. To remove an older action, open the
tracker's history in its house-rule note. If a later notice depends on the old
action, remove the dependent entry first. If a save fails, resolve the error
before trying again.

## Prepare and award loot

1. In the encounter editor, go to **Loot** below the roster. Type a reward
   such as `30 gp`, select **Add item** to search the Library, or select **Roll on a table**. For
   loot carried by one creature, open **Changes** on its roster or group row.
2. When a creature drops to 0 HP, open its loot from the run. After the fight,
   the ended view lists the encounter's loot and the loot of creatures at 0 HP.
   Select **Roll all** to make the remaining rolls as one Undo step.
3. Select **Copy loot** for a Markdown list. From the session plan, select
   **Add rewards** to add the fight link, XP and loot to **Loot and rewards**.
   **Undo rewards** removes that block. Delete the XP line from the latest
   block to leave XP out of future blocks.

Splat saves encounter loot in the note under `## Loot`.

```markdown
## Loot

- 30 gp
- [[Potion of Healing]]
- Roll 2× gems
```

[Back to the user guide](user-guide.md).
