# App behavior

This reference describes how Splat behaves across pages. The
[design system](design-system.md) defines the layout rules. The
[user guide](user-guide.md) gives the steps for each task.

## Navigation and narrow windows

- The campaign switcher stays above the pages in the sidebar. **DM screen** comes first: it
  shows the party, your notes and the open fight as tiles on a grid. The bar over the grid names
  the session that the tiles show. Before play the tiles read its note. Choose **Play session** to
  write in it, or **Resume session** if Splat closed during play. The `⋯` menu has
  **New session…**. A paused fight has **Resume fight** in the bar, and **Paused fights** is a
  menu of several. During play the bar has only the fights of that session. A fight that you start there starts play first.
- **Encounters** includes the builder, initiative setup, live fight and results. Open another page
  to leave a fight open: the strip at the top shows the turn, **Next turn**, **Undo turn** and the
  way back. To put a fight aside, choose **Pause fight** on the run page. Resume it from
  **In progress** in Encounters.
- Each page keeps its state when you leave it. Splat reopens on the last page and its open item, or the open run,
  with the window at the size and place you left it, if that screen is still there. On a first
  launch it opens on Encounters. With no campaign, each page that needs one has a form for your
  first campaign, or lists your campaigns when none is open. The Library works without one.
- **Keys** (F1) lists the shortcuts of the place you are in first, then the common ones. It also
  has **Report a problem**, which opens the issue page in your browser, and **Copy system
  details**. Splat sends nothing itself. `splat --version` prints the version, and Settings shows
  it under About Splat.
- Ctrl+Alt+1 through Ctrl+Alt+8 open the pages in sidebar order. F6 and Shift+F6 move the keyboard
  to the next and the previous pane (a column, a side panel, a tile, the run strip, the sidebar)
  and back to the control it had there. They wait while a menu, a list of results or a dialog is
  open. Ctrl+Tab and Ctrl+Shift+Tab choose the next and the previous tab. Ctrl+P and Ctrl+O also
  search in Lookup, Ctrl+W closes the open side panel, F5 reads the files again, and F2
  renames the open World note, Library entry, session or DM screen grid. Ctrl+, opens Settings,
  F11 switches full screen, and Ctrl+Q keeps drafts and quits. Splat asks first if you could lose work.
- **Lookup** (Ctrl+K) opens beside any page. In a note, Ctrl+K links the words selected on one
  line, changes the link at the caret, or resumes an unfinished `[[` link or a Create command.
  Press Ctrl+Shift+K to look the selected words up instead.
  Everywhere else, Ctrl+K goes to the search with its words selected, so your next words are a new
  search. Escape or the **Close** button closes the panel. Escape in a history opened from
  Trackers returns to the tracker first. From Trackers, Ctrl+K returns to Lookup.
  If Notes is waiting, closing Lookup brings Notes back.
- Lookup shows five results above the reader, or all six if exactly six match. Choose **Show all**
  or press Down past the last result for the rest. Each result marks the search's words and shows
  the words around them in its text. A person or a place comes before the sessions that only
  name them, and the newest session comes first. One Latin letter finds only names with a word
  that starts with it. Under the results, press a kind (**Creatures 12**) to see only that kind. Your words stay when you follow a link: choose **Show results** or press Ctrl+K for the list. With no
  words, Lookup lists the entries you opened last in this campaign, also after a restart.
  **Recent** keeps an entry when you go back and follow a different link. If a name or a link matches
  several notes, choose one by its type and path.
- In Lookup, press **Clear** to remove your search words. Escape closes the
  panel and keeps the words for next time. In the Library search field,
  Escape clears the words. If no entries match, you can also press **Clear search**.
- Alt+Left and Alt+Right, or the mouse Back and Forward buttons, return to pages, World notes,
  sessions, encounters, Library entries, Timeline events and character sheets you opened. In
  Lookup they go through what you read there, with the search and the reading position. Unsaved
  work stays. Right-click a history arrow or press Shift+F10 on it to choose a visit.
- Ctrl+S saves the form or document that has the keyboard. If Save is blocked, correct that form
  first. **1 draft** in the sidebar counts work that waits for you, such as an unfinished form.
  Its menu opens each one. Splat saves the text of notes by itself.
- Ctrl+Z takes back the latest change. If you cannot see its page or panel, press once to
  see the change and again to undo it. Ctrl+Shift+Z puts back changes that support Redo.
  A text field that you edited and a running fight on Run each keep their own history. In the panel
  beside the fight the keys take back the latest change of all. A text field
  that you did not edit passes both keys on. A dialog takes neither key.
  An **Undo** button takes back the change it names. Ctrl+Shift+Z restores it if it supports Redo.
  Undo of an inventory count or package Apply opens its page so you see the reply.
  Changing campaigns clears the history.
- Drag a pane divider to resize it. Double-click it to reset it. With its divider
  focused, use Left or Right to resize it in 16 px steps or Home to reset it.
  Splat remembers your widths.
- Where the room is narrow, the actions that do not fit move into **More**.

## Notes, readers and search

- Edit formatted words directly in a note. Splat keeps the Markdown, including line breaks and
  link destinations. Ctrl+E, or `Markdown` and `Formatted`, shows Markdown in the focused editor
  only. The [design system](design-system.md#notes-and-templates) lists the keys of the editor.
- Drop an image or a link at the insertion caret. A drop keeps all selected
  words, including words out of view. Paste replaces the selection.
- A session note shows every heading and the whole plan, before and during play. Only the title
  and date lines of its template hide, and `Markdown` shows them.
- Ctrl+F finds where the keyboard is: in the note, the entry or the Lookup reader that you use or
  pressed last. Elsewhere it goes to the page's search field and selects its words. In a dialog or
  a menu it finds only there. It ignores case by default and shows the position, such as
  `3 of 12`. **Find options** has **Match case** and **Whole word**, which reset when you close
  Find. Enter and Shift+Enter bring the next and the previous match into view.
  If you opened Find in a note, Escape closes the bar and selects the editable match.
  Typing replaces it. Press Ctrl+Z to undo that change. If the match is read-only, there is
  no match or you opened Find elsewhere, Escape gives the keyboard back to the earlier control.
  Ctrl+Enter or **Find options → Edit match** selects an editable match from any starting point.
- In an editable note, Ctrl+H adds a `Replace with` row. Enter in it replaces the current match.
  Ctrl+Alt+Enter or `Replace all` replaces every editable match, and one Ctrl+Z in the note undoes
  it. Replace skips read-only previews and matches that cross formatting (`**bold** word`). It
  also skips changes that would split a table cell or redirect a link.
- On Session, the menu `Sections` shows the word count and lists all headings. Ctrl+J opens a
  fresh line at the end of `What happened` or, without that heading, at the end of the note.
  Opening the line adds nothing to the file.
- In the reader, a bold phrase opens Lookup when it resolves to an entry.
  Tab reaches each link. Enter or Space opens it. Inside the block you are
  editing, Ctrl+Enter follows a Markdown or wiki link. Ctrl+click opens a note beside, in Lookup, from any
  block and any value.
  Use `Edit label` on the link's menu to change its words.
- In Library, **Create entry**, **Copy to…**, **Choose for this campaign** and
  **Delete entry** each leave a result with Undo. Undo refuses, with its reason, when a file or
  the campaign's choices changed since. An entry's row copies its link on Ctrl+C, and its menu
  (Shift+F10 or a right-click) has **Copy link**. For a package note in an Obsidian vault,
  open the entry first to get **Edit in Obsidian** in that menu. After **Delete entry**
  the next entry of the list opens. **Rename…** (F2) gives an entry of the campaign and its file a
  new name and changes the links to it, as in World.
- A World note or an encounter of the open campaign has **Open in World** or **Open in
  Encounters**. Each entry has **Open in Lookup**, where it stays while you open another one in
  the Library, so you can read the two side by side. In either place, use **Start fight** or
  **Add to fight** for a creature your campaign can use. Before a fight, set a separate count in
  each reader. The count stays beside the first action that uses it or beside **More**.
  **Add to** names the selected group or the open encounter. Dragging a Lookup result there
  adds the same number. To choose another encounter or create one, use **Add to encounter…**
  in the menu. Open that encounter to save it.
- In World and Lookup, press a value under the title to change it there, or press the button after
  a link. A choice saves that field, and a text field saves when you leave it. During play, a new
  Status adds one Log line. Undo reverses the change, its Log line and any note you created for the link.
  Splat refuses to change a value that it cannot write back without loss (a comment in a value,
  a Status that it cannot read), and says why. Words that it could not save survive a restart.
- Library lists, Library search and encounter search have filters. Filter creatures by habitat,
  type, size, alignment, challenge, movement, senses, languages, resistances, immunities or
  vulnerabilities; spells by level and class; items by rarity. Each kind keeps its own filters.
  Remove a filter by selecting its chip. Search also accepts terms such as `darkvision`,
  `habitat:forest`, `type:dragon`, `cr:5-10`, `cr:5+`, `immune:fire`, `lang:"deep speech"`,
  `level:3`, `class:ranger` and `rarity:rare`. Habitat `Any` matches every habitat.
- Stat block readers show each set value once. A creature's CR supplies missing
  XP and proficiency bonus. Mismatches get a warning unless they describe a lair.

## Fights and rests

- Splat counts missing initiative and ties across the whole roster. Shared
  rolls need no tie ruling. Unread roster rows block **Start fight** and
  **Start round 1**, including starts from the plan and resumed setups.
- **Edit** opens a participant's values and leaves sync as it was.
- Session and Timeline use the same fight and rest states. A long rest's row shows
  **Full starting HP** or **Starting HP unchanged**. Assign a session before counting a rest for
  starting HP. Change the ruling on either page, with Undo.
- A counted long rest in a future session waits until you play that session or a newer one.
  In the session in play it counts at once. A rest you write by hand in a session that is over
  leaves your corrections in place unless you play that session again.
- A rest leaves a saved fight past setup unchanged. Setup follows
  [Party’s starting HP](sessions-and-timeline.md#starting-hp-and-rests), even when you
  reopen it. With sync off, starting HP set in the encounter takes priority. In a reopened
  setup, **Use the saved HP** restores the previous HP and temporary HP, with Undo.

## Recordings and messages

- The sidebar has one slot for recording or processing. Select it to open the
  recording. A live microphone takes priority over processing. The Session header
  keeps **Stop recording** available, and Ctrl+Shift+R stops it from any page. With no recording, the
  key says what a recording needs. The recording's row
  keeps a failure or a stop.
- **Continue processing** goes on from the parts that are done. **Process again…** needs a
  complete transcript and asks before it replaces the result. If you close Splat during a replacement
  and the summary is still there, choose **Process again…** from the recording’s menu when you return.
  After **Cancel**, you can also choose **Continue processing**. Both ask before repeating the
  two text passes. Neither sends audio again when the transcript is complete.
- **Recording saved**, **Processed** and any warning leave the sidebar once their row is on screen.
- **Delete…** asks first. It moves the recording and the files made from it to
  the system Trash, and the result names each file that is gone and each that stays, with the
  reason. Splat has no Undo for it: put the files back from the Trash. When the
  disk has no Trash, the dialog says that the delete is for good, and its button is
  **Delete for good**.
- In a fight, sync conflicts appear before recording silence, which appears before connection
  notices.

## Files and recovery

### Get words back

Splat keeps the old version of a file for 30 days each time a save or a delete takes words away. The versions
are on this computer only.

1. Open **Settings → Earlier versions**, or choose **Earlier versions** under **⋯** on a note.
2. Search for some of the words, or for the name of the file.
3. Use the arrows beside **Version 2 of 3** to find the version that you want. The words that changed are marked.
4. Select **Copy this version**, or the copy button above a marked change. **Open in Lookup** opens the note
   beside it, so that you can paste. If the file is gone, open its campaign and select **Put the file back**.

Splat does not have words that another program, such as Obsidian or a sync tool, took away. A recording or
a file larger than 32 MB has no earlier version: look for it in the Trash of your computer. If the rail says
**Earlier versions not kept**, select it to see the reason. Your notes still save.

### Changes and repairs

- On window focus, Splat checks campaign notes and registered packages for disk
  changes. Library, Lookup and encounter search reload changed content. If
  a file changed under an unsaved note, Splat keeps both versions and you choose. **Compare
  changes** shows how they differ.
- A broken or missing package manifest leaves the package's entries available. Campaign names the
  fault and links to the Library repair. A file Splat cannot read at all offers **Show file** and
  **Try again**. Splat keeps the file and any open draft.
- A missing roster creature keeps its last known name, or shows **Missing creature**.
  **Replace…** offers a creature search with CR, HP and AC. **Replace all** starts
  on for rows that use the same missing entry. Replacement keeps row names and
  starting values and offers Undo.
- A World entry in World and Lookup shares one draft and one Undo history. Splat saves it 2 seconds
  after you stop, at Ctrl+S, on **Edit in Obsidian** and when you leave the note. Before each other
  change to the file (a value, a Log line, a tick, a rename) it saves the unsaved words.
- Typed World notes keep their identity when moved. Links by name also work
  after a plain note moves. If several files match, choose one or select
  **Always use this one** to remember it.
- In World, **Rename** updates matching canvas cards, and the links in the
  text cards. **Rename and keep alias** also saves the old name as an alias.
  Notes that use the old name without a link stay in **Connections** only with
  the alias, so Enter keeps it when there are such notes.
  Both actions and **Update links** in Library update links and embeds that
  use the old name. They keep the link text, heading and block. A note that
  changed on disk since Splat read it keeps its words and is named in the
  result. Undo of a rename gives each file that is as the rename left it its
  exact words back. In a file that changed since, only the links go back, so
  other words, another event and another rename stay. The same applies when
  the exact words would lead to another note that now has the old name. A file
  that the rename did not write keeps its links. So does a file that changed
  since and had a link with the new name before the rename, because Splat
  cannot tell its links apart. The result stands on the note that came back
  and names each file that keeps the new name. Undo of **Update links** keeps
  a file that changed since, and names it. When a property or an event names
  the note without a link, **Rename** refuses and names that file. It also
  refuses, as does its Undo, while a file that it would write has unsaved
  words. A scene or session form that you left and did not save does not
  count.
- **Rename the file** first saves typed words and reads the campaign's files
  again, then follows each link as the reader does. It changes a link that
  names the file by its file name or path (`[[Old]]`, `[[Folder/Old.md#Part]]`)
  and leads to it, in a note's words and in its properties, in every kind of
  campaign note and in the note itself, in the text cards of a canvas, in the
  session notes also when their folder is outside the campaign, and a relative
  Markdown link to the file (`[map](Old.md#Door)`, `[map][m]` with
  `[m]: Old.md`). A link in a comment (`%% … %%`, `<!-- … -->`) changes too; a
  link in code stays, and so does escaped text (`\[[Old]]`). A Markdown link
  that has a backslash in its file name (`Gate\(East\).md`) stays too. The new
  link leads to the file: when the new name leads to another file from there,
  the link gets the path from the root of the campaign. A bare link that also
  means another note stays as it is; a link by an alias stays. In a World
  field, `[[Old]]` leads to the World note also when the Library has an entry
  with that name. Properties that would not read after the change stay, and so
  does a property that names the note without a link; a file or a session
  folder that cannot be read stays. The result names each of them. A package
  beside the session notes never changes.
- Both renames change only the link in a Timeline check, and keep the rest of
  its line. An event with no id that has the link in its title gets its id in
  the same write. The title of a day that has no `%% splat … %%` line stays,
  and the result says so.
- **Rename the note to** the file's name does not change links by the old name.
  When notes use that name without a link, it stays as an alias. The result
  says so, or says that links were not changed.
- Before a World group change, Splat checks **Part of** (**Member of** on an
  NPC) on disk. If the field is unreadable, it shows the source line. Saving
  other fields keeps that group text intact.
- Repairing duplicate IDs names the file and the encounters that change source.
  A copied package or campaign can register with a new identity. Copy
  registration can also switch encounter and group sources to the copy, keeping
  their names, counts and changes. Each repair offers Undo.
- A result with Undo refuses, with the reason, when the file changed on disk since.
