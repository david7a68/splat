# Sessions and the timeline

Use **Session** to write tonight's notes and plan fights. Use **Timeline** to track the order and duration of events.

## Play at the table

- Choose **Play** on the Session page. **Begin combat**, resuming a live
  fight and starting a recording also start play. Splat suggests a session
  dated today. Opening Setup or History leaves play alone.
- The **DM screen** shows the party, scene and notes together. Splat keeps
  saved grids and tiles in `DM screen.json` in the campaign folder
  ([Obsidian file layouts](obsidian-file-layouts.md#dm-screen)).
- Select a player, or press Enter on the party tile, to open the sheet on
  **Party**. Press Enter on the fight's tile, or select its run icon, to open the
  run.
- On **Fights and groups**, press Enter on a fight, or select its action, to
  start it, resume it, or continue the fight played last. Select a fight's name
  to read it in Lookup. While a fight is open, **Add to fight** adds a group to
  it and stays on the screen; **Undo** in the tile takes it out again.
- On a **Party** tile, the cup and bed icons beside a player take a short rest
  or a long rest for that player. **Rest party** and the same icons under the rows
  take one for the whole party. Right-click a player, or press Shift+F10 on
  them, for the same rests when a small tile has no room for the icons.
  Close the run first. A rest for one player needs a connected sheet. When
  the tile says **Splat only**, a party rest stays in Splat.
- A **Quick actions** tile shows the house rules' quick actions you chose in its
  settings, as buttons. Select one, or press its number (1 to 9) while the tile
  has the keyboard, to make it as Trackers does. Its result and **Undo** show at
  the tile's foot. An action that is no longer in play shows its name, muted.
- A **Due** tile lists what Trackers has due. Select a notice, or press Enter on
  it, for **Done**; select **Dismiss**, or press Delete, to dismiss it. Its
  result and **Undo** show at the tile's foot, and on Trackers.
- With more than one grid, select a dot under the grid to show it. Point at a
  dot, or focus it with Tab, to see the grid's outline.
- Select **Arrange** to change the screen: drag a tile to move it, drag its
  corner to resize it, or use the arrow keys (Shift with an arrow resizes,
  Delete removes). **Add tile**, **Add grid**, **Row height** and the grid's
  **⋯** menu are in the band. While you arrange, each tile shows only its
  title and kind. Each change has **Undo**. Escape drops a drag. Select
  **Done**, or press Enter or Escape, to go back to play.

## Plan a session

- Open **Session** to write in the draft. Select its title or press
  **Ctrl+Shift+O** to find another note by number, date, title or text.
- To change the title or number, select the pencil beside the title.
  To change the date, select it above the draft or choose **Change date**
  from the **⋯** menu in the header. Select **Save**, press Ctrl+S or press
  Enter to apply all three fields. Escape keeps the draft for later.
  **Cancel** discards the edit. **Undo** brings the draft back.
- Select **New** to start a draft. With the **Standard session** template, you can
  start typing under **Plan for tonight** straight away.
- Use the menu at the top left to choose **Compare**, **Editor**, **Outline**,
  **Recordings** or **All sessions**. The button beside the menu hides or
  shows the panel. You can also press `Ctrl+Shift+\`. Use `Ctrl+\` to open or
  close **All sessions** directly. The list stays open when you select a
  note. Drag the divider to set the width for all five views. The panel stays
  beside the draft even in a narrow window. Use **Left** or **Right** on
  the divider to resize it. Double-click it or press **Home** to reset it.
- Choose **Editor** to see two parts of the same note. Scroll and search each
  side independently. An edit on either side appears in both. Ctrl+Z undoes
  the last edit to the note from either side.
- On a wide screen, **Compare** opens the previous note on the left. Select its title
  or press **Ctrl+Shift+P** to compare another note. **Alt+Page Up** and
  **Alt+Page Down** step through older and newer notes. The reference is
  read-only. It keeps the line breaks you typed. Your draft and the session
  in play stay where you left them.
- Open **Lookup** on the right with **Ctrl+K**. Select **Play** to open the
  **DM screen**. **Return to play** takes you back to the same live section
  even if you opened another draft.
- Select **Scenes and events** above the draft to see tonight’s plan.
  Select it again to give the draft more room.
- Select **Fight** to add or create an encounter. Splat adds a link such as
  `- [[Encounters/Bridge Ambush|Bridge Ambush]]` under `Plan for tonight`.
  The link opens the file in Obsidian. You can also use a path with `.md`,
  the encounter ID or a unique name. Each link plans one fight.
- Select **Start fight** to enter setup or **Resume** to open a paused fight.
  **Pause fight** in **Run options** returns to the page where you opened it.
  In setup or after the fight ends, choose **Close run**.
- Open a plan row to read the event's title, length, place and notes or the
  fight's final HP and log.
- Select **Scene** to add a task line. Checking a scene saves the note.

The **Add** row has **Fight**, **Group**, **Scene** and **Rest**.
Open its **⋯** menu for **Day**, **Travel** and **Major event**.

**Last time** opens the previous session. It shows a plain text excerpt from
`What happened`, the recording recap, or the first written line of the note,
in that order. Before tonight has any events or runs, select **Carry over** to bring
forward the recap link, unplayed plan lines and open threads. **Undo carry over** restores the
note. The recap appears under `From <session>`. Select the session name to open
the original note.

The **Playing** label marks the active session. Quick notes, automatic World
Log entries, party rests, recordings and fights use this session. Prepare
another session with **Prep**. **Return to play** takes you back to your game.
To change sessions, choose **Switch play to this session** in the other
session’s **⋯** menu. If two notes share a number, Splat names both files.

Play continues between fights and after you stop recording. Select **End play**
on the DM screen to finish. When you reopen Splat, choose **Resume** on the
DM screen to use the same session again or **Dismiss** to forget the offer.

### Starting HP and rests

A new fight starts each player at the HP from their last fight in this
session. A fight counts in every session where you play it. Opening it to
read it adds no session. Conditions stay with the fight. Select **Use the
sheets' HP** to use sheet values instead.

If you switch sessions with a new Setup open and sync off, automatic HP
follows the new session. Setup keeps HP you set or corrected. Choose
**Undo change starting HP** to restore the earlier values.

Open **Rest** in the plan. Choose short or long for each action.

- **Plan** adds a reminder to the session note. Check it off like any other scene.
- **Record** adds an event to the selected session. You can also record a rest
  on **Timeline**. To count a long rest, assign a session, open the event and
  choose **Count for starting HP**. Use **Ignore for starting HP** to keep the
  event without that effect. Recording never changes sheets.
- **Rest party** applies the rest to the session in play and adds its event.
  A long rest starts the next fight at full HP. A short rest spends no Hit Dice.
  The DM screen offers the same actions. Before sending, Splat names the
  characters whose sheets can take the rest. **Undo add Long rest** removes
  the event and its HP ruling. D&D Beyond cannot undo a rest.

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
If you scroll away to check something, press **Ctrl+End** to see the end
of the note again.

Press **Ctrl+E** to see and edit Markdown throughout the note or template
that has the keyboard. Press **Ctrl+E** again to return to formatted text.
In the Notes panel or a section tile, this changes only the part of the note
that the editor shows. You keep your place, selection and Undo history.
Folded sections stay folded. Other editors keep their own view.
On the Session page you can also select **Source** or **Formatted** below the draft.

**Ctrl+C** copies the selected words. Splat can also paste their formatting
when the clipboard keeps it. **Ctrl+Shift+V** pastes plain text. **Ctrl+X**
cuts the Markdown so you can move a sentence with its links. To keep a
link or a style, select the whole link label or all the styled words.
Hidden comments stay in the note. To copy the Markdown as text, switch to
**Source** first.

Drag an image or a Library or Lookup entry into the note. The caret shows
where to drop it. A drop keeps selected words. A paste replaces them.

Use **Headings** to check the word count or jump to a section. Choosing an
empty section from **Headings** or **Outline** puts the caret below
its heading. Splat adds any missing blank lines around your first words
when you type. To rename a heading, click its words. Empty sections stay
visible during prep. In play, Splat can hide unused sections. Choose one
from **Headings** to write in it or use **Source** to see them all.

If **Scenes and events** shows every line under **Plan for tonight**, the
editor hides that section. When you close **Scenes and events**, the note
shows a count instead. Use **Source** to edit the plan lines.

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

Press **Ctrl+H** to find and replace text. Type what you want to find, press
**Tab** and type the replacement. In **Replace with**, press **Enter** to
replace one match or **Ctrl+Alt+Enter** to replace all editable matches.
Leave **Replace with** empty to delete the matched words. **Shift+Tab**
takes you back to **Find**. One **Ctrl+Z** in the note undoes the replacement.
Deleting a whole bold or italic phrase also removes its formatting marks.
Splat skips a replacement that would split a table cell or break a link.
In Formatted, Replace leaves link destinations alone, even if you select
the whole note. To change a destination, switch to **Source**.

Click a task box to tick it. Click a table cell to edit it in place.

In a list, **Enter** starts the next item with a bullet, the next number
or an empty task box. This also works after words in a later paragraph of
an item. If the first bullet would turn the text above it into a heading,
Splat adds a blank line before the list. Press **Enter** on an empty item
to end the list. In a nested list, the item moves out one level.
In a quote, **Enter** continues the quote. A blank quoted line keeps both
paragraphs in the quote. Press **Enter** on an empty quote after a bullet
to keep just the bullet.
**Shift+Enter** adds a plain line break.

Select words and right-click them or press **Shift+F10**. The menu shows
**Bold** (**Ctrl+B**), **Italic** (**Ctrl+I**) and **Link** (**Ctrl+K**).
You can combine bold and italic. Both also work on words selected in one
table cell.
Use **Link** with words on one line to search for a note. Press **F1** and
look under **In a note** for these shortcuts.

Press **Ctrl+B** or **Ctrl+I** again to remove that style. With no selection
in formatted text, press the key and start typing. If you move the caret
before you type, the file stays unchanged. In **Source**, the keys insert
the Markdown marks immediately.

Right-click a link and choose **Edit label** to change its words and keep
its destination. You can also use **Shift+F10** on the link. In the block
you are editing, click to place the caret. To follow the link, use
**Ctrl**+click or press **Ctrl+Enter** with the caret in the link. Elsewhere,
click the link to follow it or click a bold name to open a matching entry
in Lookup. Bold words inside a link follow that link.

**Ctrl+Z** also undoes a recording's summary, a fight or group added to the
plan, or a ticked scene. An action that shows its own **Undo** (rewards, an updated event
link, a removed scene) is taken back only by that **Undo**; after it, and after
a reload or a discard, **Ctrl+Z** starts again from there. Rewards for several
fights can be taken back in any order. When the last one goes, the note is
exactly as it was before the first. Any other saved change to the note ends
these **Undo** actions: your typing, another action, or a change from outside
Splat. Then **Undo** changes nothing, says why, and goes away.

To delete the open note, select **Delete session** from the **⋯** menu
(**Session actions**) in the page header.
Splat moves the note and any copies with the same ID to the system Trash.
If a file changed since Splat read it, Splat keeps it and tells you why.
If the note has Timeline events, fight runs or recordings, Splat asks first
and tells you what stays. These items keep the original ID. A new note with
the same name gets none of them.

**Undo delete** restores the original files and links, even after you delete the
last note. If another file now occupies the same path, Splat leaves it alone
and tells you why it cannot restore the note. On a disk without a Trash,
Splat always asks first. Deletion there is permanent.

The built-in **Standard session** template has a `Secrets and clues` section under
the plan, for what the players may find out tonight. **Carry over** does not
bring it forward: choose again in each prep which secrets stay. Its words are
never the next session's **Last time**, and never go to the service that
processes a recording.
**Page Up** and **Page Down** scroll the note. Open **Templates** from the page header
and use **← Sessions** to return.

Press **Ctrl+J** to write at the end of **What happened** in the current
session. If the heading is missing, you start at the end of the note. On
other pages this opens the **Notes** panel. Splat adds any needed line
breaks with your first words. One **Ctrl+Z** undoes both.

Splat saves notes and templates as Markdown in `Sessions` by default. To move
the folder, open **Campaign → Link and folder**. Splat counts the files that
would stay behind. Choose **Move files and save** to move notes, templates,
events, recordings and processing files. If a file already exists at the
destination, Splat stops the move. **Save without moving** leaves the files
in the old folder. They drop out of view when Splat opens the new folder.

### Insert a link with a slash command

Type `/` at the start of a line or word. Choose **Link a note** to find an
entry, World note or heading. Choose **Generate NPC** and then **Save to World**
to create and link a note. Escape closes the command without inserting a link.
Type `/gen` and press Enter in the same note to resume the NPC draft.
If you choose **Discard**, use **Undo discard** below the note to restore the
name and all the details. A new roll in that note ends this Undo.

### Manage planned fights

Use **Resume** to reopen a saved run. Its menu offers **Start a new run**
and **Delete the saved run**, with Undo for deletion. **Remove from tonight**
removes the plan link and keeps the words around it. To put the fight or group
back, use **Undo** below the plan before you edit that session's note.
Open a played fight for
its final HP, **Log**, **Whole run** and **Timeline** links.

## Adjust the timeline

**Timeline** saves events in story order in `Timeline.md` in the session folder.
The clock starts on the first **Day**. **Day** moves it to the start of the
next day. A long rest adds 8 hours and a short rest adds 1 hour by default.
Use a duration such as `3 days` or `an hour` to set another length. An unreadable
length shows a warning and leaves the clock in place. A fight leaves the clock
in place too.

- Open an event in the plan to edit **Title** and **Notes**, or follow
  **Timeline** to edit **How long** and **Where**. A new plan event starts closed
  and uses its kind as its title. A new Timeline event opens with **Title** focused.
- In **Where**, type a place or select a suggestion. Press **Ctrl+Z** to undo
  the selection and return to the words you typed. Press **Ctrl+Shift+Z** to redo it.
- After you change **Kind** or **Session**, use **Undo change to Kind** or
  **Undo change to Session** below the Timeline list while the event is open.
- In **Notes** on either page, type `[[` to link to a note or event. Select a
  link to follow it. While you edit the link, press **Ctrl+Enter** to follow it.
  If you create a note or add a new image, **Undo add** removes the file and
  restores the text it replaced. This starts a new typing history.
- Use **Place after** to set the order. You can undo a move from the plan or
  Timeline while the event and the order are unchanged. A Day shows only its start time.
- For **Travel**, the plan and Timeline share one **Undo** for the last change
  to encounter checks. This includes picking a table and choosing **No checks**.
- Use **Add to** to choose a session for the next Timeline entry. After you
  add it, the picker returns to the session in play or the suggested session.
  This choice leaves play alone. Combat adds its own event when it begins.
  If you edit that event, undoing **Begin combat** clears its result and keeps
  your edits and links. **Redo** puts the result back on the same event.
- If you start a session during a fight, choose **Move it here** to move that
  fight's Timeline event. **Undo move** restores all its previous sessions.
  You can still use it after editing another event’s location.
- Use **Copy link** to paste a reference such as
  `[[Timeline#^t-1a2b3c4d5e|Rest at the mill]]` in any note. Splat lists the notes
  that link to the event. After a rename, **Update links in notes** updates
  aliases that still use the old title. The Timeline list offers one Undo
  until the next note or event edit, or until you leave Timeline.

## Resolve a changed or missing file

When a note or Timeline file changes on disk during an edit, Splat compares
your draft with the disk version. Use **Next difference** to move between
groups of changed lines.

- On **Session** and in the **Notes** panel, keep writing in **Local draft**
  below the two versions. Splat keeps your edits there until you choose. You
  can still record. Resolve the conflict before opening another session.
  Typing closes the comparison to make room for your draft. Use **Compare changes**
  to see the two versions again. If you close the panel, the warning stays at
  the bottom of the window.
  - **Copy my draft** copies the whole draft as Markdown to the clipboard.
    Both versions stay intact.
  - **Overwrite with my draft** saves your edits. **Undo overwrite** restores
    the previous file if it has not changed again and keeps your local draft.
  - **Reload and lose my draft** opens the disk version. **Undo reload**
    brings your draft back before you edit or switch notes. If the versions still conflict, Splat asks you
    to choose again before it saves.
- For Timeline, use **Overwrite with my timeline** or **Reload and lose my
  timeline**. If the file changes before Overwrite, Splat shows the new
  comparison. Review it and choose again. **Undo reload Timeline.md** brings back your draft and keeps
  unrelated changes on disk. If the edits still conflict, choose which to keep
  again. After a repair, Splat reads the file again and applies the open fight's
  latest result.

Timeline saves preserve unknown properties and fields and comments outside the
event list. Saving may remove comments inside the rewritten list. See
[Timeline's file format](obsidian-file-layouts.md#timeline).

A moved draft can save at its new path. If you copy a session file, choose
**Make `filename` a separate entry**. If a session or run folder is gone, choose its
folder before creating more files.

## Record and process a session

1. Tell the table before you record.
2. Select **Record** on the session. Check the microphone and choose
   **Start recording**. If a different session is in play, choose **Record
   active session** or **Switch and record**. During combat, choose **Pause
   fight** before switching. Select **Stop recording** in the header to finish.
3. In **Settings → Recording and processing**, choose the speech service
   and the service for **Transcript and summary**. Paste the keys each service
   needs. Select **Save settings** (Ctrl+S). Confirm any key replacements.
4. Choose **Recordings** from the left panel menu. On the recording's row,
   select **Process**. Check the service destination
   below the action or on hover before you send it.
5. Review the generated text and suggested events. Use **Add** beside a
   suggestion to put it on the Timeline. You can still use **Undo add** on
   Timeline after you leave **Recordings**, until the event changes.

Splat sends audio for processing when you select **Process**. It uses
`pw-record`, `parecord`, or `arecord` to write 16 kHz mono WAV files under
`Sessions/Recordings/<session id>/`. If Splat closes unexpectedly, its recorder
stops and the file stays. A recording failure appears on its row. Hover for the
recorder's message. If the input is missing, choose **Choose an input**. If the
input is available, use **Record again**. When the WAV is missing, its results
stay listed as **Audio removed**.

If processing stops, select **Continue processing**. To replace a result,
choose **Process again…** and review the confirmation. A complete saved
transcript can be reused without sending audio again.

### What processing sends and saves

Splat keeps a separate key for each provider, service address and task in
the desktop keyring. Switching services keeps your previous keys. In
**Saved services**, you can check the list and remove individual keys.
**Discard** clears pending edits. You cannot undo a discarded key paste.
If a key fails to save, select **Retry saving** before you close Splat.

The speech service receives the audio and the session and campaign names.
A speech service on this computer can work without a key. Splat saves the raw transcript as
`<recording>.transcript.md`. If transcription stops partway through,
**Continue processing** resumes from the next part.

The transcript service receives the raw transcript, session name, notes and
events. It first cleans the text and proposes Timeline events, then checks
that work against the raw transcript and writes the review and summary. The
default uses the Codex CLI with your
Codex sign-in. Anthropic and OpenAI-compatible services are also available.
The raw transcript stays intact. Review the generated text before adding it
to your notes.

[Back to the user guide](user-guide.md).
