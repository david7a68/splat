# App behavior

This reference describes how Splat behaves across pages. The
[design system](design-system.md) defines the layout rules. The
[user guide](user-guide.md) gives the steps for each task.

## Navigation and narrow windows

- The campaign switcher stays above the sidebar pages. **DM screen** comes
  first: while a session is played it shows the party and the open fight as
  tiles on a grid. F6 and Shift+F6 move between its tiles (each tile is a pane), Alt+1 to Alt+9 go to
  a tile, and Ctrl+PageUp, Ctrl+PageDown and Ctrl+1 to Ctrl+9 change its grid.
  **Keys** (F1) lists them. With no session in play, choose **Resume** for a paused
  fight, **Play session** for the current note, **New session…** or **Arrange**.
  If several fights are paused, **Paused fights** opens the list.
  **Encounters** includes the builder, initiative setup, live fight and results.
  Use **Encounters** to leave a fight open. The strip at the top lets you return to it.
  To put a fight aside, choose **Fight options** then **Pause fight**. Resume it from
  **In progress** in Encounters. Each page keeps its state when you leave it.
  Splat reopens on the last page or the open run, with the window at the size
  and place you left it (on a screen that is still there), and maximized or full
  screen if it was. The window's title
  names the open campaign and the page. `splat --version` prints the version,
  and Settings shows it under About. **Report a problem** opens the issue page
  in your browser and keeps your clipboard intact. Use **Copy system details**
  to copy the version and operating system. Splat sends nothing itself.
- Press F1 or select the keyboard beside **Settings** to open **Keys**.
  The panel lists the current page’s shortcuts first, followed by common shortcuts.
  Ctrl+Alt+1 through Ctrl+Alt+8 open the pages in rail order, from DM screen to Campaign.
  Use Tab to reach **Report a problem** and **Copy system details** after the shortcuts.
  Open it from a note to see editing shortcuts first. Escape closes it. On every
  page Ctrl+Q keeps drafts and quits (both close paths ask before losing work),
  Ctrl+, opens Settings and F11 switches full screen. F6 and Shift+F6 move
  the keyboard to the next and the previous pane (a column, a side panel, a
  tile, the run strip, the rail), and back to the control it had there; they
  wait while a menu, a list of results or a dialog is open. Ctrl+Tab and
  Ctrl+Shift+Tab choose the next and the previous tab, in a row of tabs or in
  the page under it (a field, a list); a small choice such as the touchpad
  speed is no row of tabs. On a first launch it opens
  on Encounters. With no campaign, each page that needs one says what it is
  for. Use **Add campaign** for your first campaign, or **Open a campaign**
  to select one. You can also **Open the Library**. If you want to import a
  campaign, choose **Connect to D&D Beyond…** on the first setup form.
- **Lookup** (Ctrl+K) opens beside any page. With words selected on one line
  in a note, Ctrl+K opens the link picker for those words. Inside a link,
  Ctrl+K lets you change its destination. It also resumes an unfinished
  `[[` link or a Create command with a draft at the caret. When Lookup is
  open, Ctrl+K from another pane selects the search text. From inside
  Lookup, Ctrl+K closes the panel. From Trackers, Ctrl+K returns to Lookup.
  Escape first closes an open menu or dialog. A field on the page can take Escape
  while Lookup stays open. If Notes is waiting, closing Lookup brings Notes back.
  Lookup shows up to five results above the reader, or all six if exactly
  six match. It marks the open result. If two World notes share the exact
  name or alias, choose one by its type and path. To expand the list, choose
  **Show all** or press Down or Page Down past the last visible result.
  Each result marks the search's words, and under its name shows the words
  around them in its text. With no words, Lookup lists the entries you opened
  last in this window; **Clear** keeps the entry it takes away among them.
  While the keyboard is in Lookup, Alt+Left and Alt+Right, or the mouse Back
  and Forward buttons over it, go back and forward in Lookup. Returning
  to a reference restores its search and reading position. Follow a link to a heading
  in the same note and Back returns to the passage you left. If a link matches several
  notes, press Cancel or Escape to keep reading the original.
- Alt+Left and Alt+Right, or the mouse Back and Forward buttons, return to
  pages, World notes, sessions, encounters, Library entries, Timeline events
  and character sheets you opened. Unsaved work stays. Right-click a history
  arrow or focus it and press Shift+F10 to choose an earlier or later visit.
- While a fight is open, other pages show the turn, **Next turn**, **Undo**
  and **Back to fight**.
- Ctrl+S saves the form or document with the keyboard. If Save is blocked,
  correct that form first. From navigation, focus a form when more than one
  has changes. **Draft saved locally** means the computer has a copy.
  Use **Save** to apply the form to its file.
- Ctrl+Z, with no text field in use, presses the newest **Undo …** of the
  pane, panel, tile or form you are working in, and that Undo shows
  **Ctrl+Z**. If you scrolled past it, press Ctrl+Z once to see it and again
  to use it. After a click on empty room, the place you clicked counts. It
  never presses an Undo of another pane. In a text field Ctrl+Z undoes your
  typing. An open menu or dialog takes no Undo. During a fight the Run page
  keeps Ctrl+Z for the run's own Undo.
- Drag a pane divider to resize it. Double-click it to reset it. With its divider
  focused, use Left or Right to resize it in 16 px steps or Home to reset it.
  Splat remembers your widths.
- On **Session**, use the left panel menu to choose a view. Press `Ctrl+Shift+\`
  to show or hide that view. Press `Ctrl+\` to show or hide **All sessions**.
  The panel stays beside the draft and keeps its width when you switch views.
  Choose **Editor** to work on two parts of the same note. Each side scrolls
  independently. Selecting a note in **All sessions** keeps the list open.
- On Timeline, **Add to** sets the session for manual entries until you leave
  Timeline or reset it. **Use playing session** resets the choice without leaving
  Timeline. **Restore filters** brings back filters cleared to show the new event. Day and Record long rest stay visible
  when other actions move into **More**.
  Party tabs and Library reader actions also move into **More**.

## Notes, readers and search

- Edit formatted words directly in a note. Splat keeps the Markdown, including
  line breaks and link destinations. The keyboard, mouse and Undo work across
  the whole note. Ctrl+E shows Markdown throughout the focused editor.
  A section tile shows only its section. Press Ctrl+E again to return with
  the same selection and scroll position. Other editors keep their own view.
  Typing brings the caret back into view after a scroll.
- Drop an image or a link at the insertion caret. A drop keeps all selected
  words, including words out of view. Paste replaces the selection.
- Right-click selected words or press Shift+F10 to see Bold, Italic and Link.
  You can combine Bold and Italic, including on words selected in one table cell.
  With no selection in formatted text, Ctrl+B and Ctrl+I wait for you to type
  before they add Markdown. In Source they add the marks immediately.
- On Session, `Source` and `Formatted` do the same as Ctrl+E. The page
  opens with the draft and, when space permits, a read-only reference on the
  left. Empty headings stay visible during prep. In play, Splat can hide
  unused sections while you work elsewhere in the note.
- Select **Plan** above the draft to show or hide the plan.
  If the plan shows every line under `Plan for tonight`, the editor hides
  the repeated section. When you close the plan, the editor shows a count.
  Use `Source` to see the original lines in place of previews.
- Ctrl+F finds where the keyboard is. The find bar opens below the focused
  session editor. In Library or Lookup, it takes the place of the toolbar
  or search field. Escape brings back the controls
  and any search words. The bar marks matches in the words
  shown, including the block being edited, stat rows and action tiles.
  It ignores case by default and shows the position, such as `3 of 12`.
  In **Find options**, choose **Match case** or **Whole word** to narrow the
  results. Both also apply to Replace and reset when you close Find.
  Enter and Shift+Enter bring the next and previous match into view.
  In a note, Ctrl+Enter or **Find options → Edit match** puts the caret at
  the start of the match so you can type there.
  Escape closes the bar and gives the keyboard back. After a press in a note
  or an entry, Ctrl+F finds in it. This also works after you click a Lookup result
  or press Enter in the search. Elsewhere,
  Ctrl+F puts the keyboard in the page's search field (or Lookup's, while
  Lookup has the keyboard), its words selected. While a dialog or a menu is
  open, Ctrl+F finds only in it, and does nothing to the page under it.
- On Session, `Sections` shows the word count and lists all headings. Both
  `Sections` and `Outline` put the caret below an empty heading.
  Ctrl+J opens a fresh line at the end of `What happened` or, without that
  heading, at the end of the note. Opening the line adds nothing to the file.
- In an editable note, Ctrl+H opens the find bar with a `Replace with` row.
  Tab goes from `Find` to `Replace with`. Shift+Tab goes back to `Find`.
  In `Replace with`, Enter replaces the current match. Ctrl+Alt+Enter or
  `Replace all` replaces every editable match. One Ctrl+Z in the note undoes
  the replacement. Replace skips read-only previews and matches that cross
  formatting (`**bold** word`). It also skips changes that would split a
  table cell or redirect a link.
- A scene is a plan task. Checking it saves the note. Scenes fold together
  when they would push the next fight out of view. A scene linked to a creature
  or NPC can start a fight when no run is open. A checked scene linked to a
  World entry can add a line to its Log, with Undo.
- In the reader, a bold phrase opens Lookup when it resolves to an entry.
  Tab reaches each link. Enter or Space opens it. Inside the block you are
  editing, Ctrl+click or Ctrl+Enter follows a Markdown or wiki link.
  Use `Edit label` on the link's menu to change its words. For embedded
  text marked `Read only`, `Edit link` in the draft selects the reference
  in Source. Each link has its own target, at least 24 px square.
- In Library, **Create entry**, **Copy to…**, **Choose for this campaign** and
  **Delete entry** (on an entry the campaign owns) each leave a result with
  Undo. Undo refuses, with its reason, when a file or the campaign's choices
  changed since. In the search field, Up, Down, Page Up and Page Down move the
  list's active row from the open entry's row, and Enter opens it; the list
  takes Home and End too, and Escape clears the search's words. An entry's row
  copies its link on Ctrl+C, and its menu (Shift+F10 or a right-click) has Copy
  link and Open in Lookup. Back
  shows the list where you left it. A World note or an encounter of the open
  campaign has **Open in World** or **Open in Encounters**. A creature has
  **Open in Lookup**. You can read it before choosing it for your campaign. It stays in Lookup while you open another creature in
  the Library, so you can read the two side by side. In either place, use
  **Start fight** or **Add to fight** for a creature your campaign can use.
- The World list's groups fold: press a group's heading, or use Left and
  Right, Enter or Space on it. Each window keeps its folds for each campaign
  until it closes; a search shows every group open. **Filter notes** keeps
  the notes of a type, a status or a tag. A note you open from anywhere shows
  its row: the filter lets it in and says so, and its group opens. While a
  search has words, each row shows the words around its match.
- A note you just made, with no words yet, raises no suggestion in **Things to
  check**.
- In World and Lookup, select the empty field, an existing status or
  **Change** beside a link. A choice saves that field. Text fields save
  automatically, except for Status during play. Press Enter or Ctrl+S in
  Status to save it with one Log line during play. **Undo** reverses the
  change, its Log line and any note you created for the link. Unfinished
  fields survive Escape and restart. The note body saves independently.
- Filters are available in the Library's All entries, Creatures, Spells and Items, in Library
  search and in encounter search. Filter creatures by habitat, type, size,
  alignment, challenge, movement, senses, languages, resistances, immunities or
  vulnerabilities; spells by level and class; items by rarity. Each kind keeps
  its own filters. A Library search starts with only the current list's filters.
  Changing a filter during a search leaves the list’s choices intact. Remove a filter by selecting
  its chip. Search also accepts terms such as `darkvision`, `habitat:forest`,
  `type:dragon`, `cr:5-10`, `cr:5+`, `immune:fire`, `lang:"deep speech"`,
  `level:3`, `class:ranger` and `rarity:rare`. Habitat `Any` matches every
  habitat.
- Stat block readers show each set value once. A creature's CR supplies missing
  XP and proficiency bonus. Mismatches get a warning unless they describe a
  lair. Built-in creatures get habitat data from `scripts/srd_inputs/habitats.yaml`.

## Fights and rests

- Splat counts missing initiative and ties across the whole roster. Shared
  rolls need no tie ruling. Unread roster rows block **Start fight** and
  **Begin combat**, including starts from the plan and resumed setups.
- **Correct** opens a participant's values and leaves sync as it was. Narrow
  run rows keep the first condition. A shortened turn heading keeps the
  creature's copy number.
- Session and Timeline use the same fight and rest states. An open fight's round
  links back to the run. A long rest's row shows **Full starting HP** or
  **Starting HP unchanged**. Assign a session before counting a rest for starting HP.
  Change the ruling on either page, with Undo.
- After a long rest, saved fights past Setup keep their HP. When you resume a
  Setup saved before that rest, Splat fills the HP of linked party members
  whose maximum HP is known. **Use the saved HP** restores their previous HP
  and temporary HP and offers **Undo use saved HP**.

## Recordings and messages

- The sidebar has one slot for recording or processing. Select it to open the
  recording. A live microphone takes priority over processing. The Session header
  keeps **Stop recording** available. **Show recordings** opens the saved clip.
  The recording row keeps a failure or stop after you dismiss a
  banner. A missing input links to microphone settings.
- **Continue processing** lists the remaining audio parts if the transcript
  is incomplete. **Process again…** requires a complete raw transcript and
  asks before replacing the result. Both actions reuse a complete transcript
  without checking a speech key or sending audio again.
- The sidebar keeps **Processed** and any warning until a later job replaces the
  result. Opening the session clears the unread notice.
- **Delete…** asks first. It moves the recording and the files made from it to
  the system Trash, and the result names each file that moved, stayed or was
  gone. Splat has no Undo for it: put the files back from the Trash. When the
  disk has no Trash, the dialog says that the delete is for good and cannot be
  undone, and its button is **Delete for good**. A delete that the system
  refuses stops at that file. The result names files kept first. Choose **Show files**
  for the full list.
- **Process again…** moves a review or warning that the new result does not have
  to the Trash, and its message says so (or that it is deleted for good where the
  disk has no Trash).
- The run notice leaves room for Undo. The short label keeps the action, amount
  and copy number. Hover for the full text. Sync conflicts appear before
  recording silence, which appears before connection notices.

## Files and recovery

- On window focus, Splat checks campaign notes and registered packages for disk
  changes. Library, Lookup and encounter search reload changed content. If
  a file changed under an unsaved note, Splat keeps the draft. Select
  **Compare changes** to see the first difference. After further edits,
  **Refresh comparison** shows the latest draft.
- A broken or missing package manifest leaves the package's entries available.
  The warning stays on **About**. Campaign names the fault and links to the
  Library repair. A file Splat cannot read at all offers **Show file** and
  **Try again**. Splat keeps the file and any open draft.
- A missing roster creature keeps its last known name, or shows **Missing creature**.
  **Replace…** offers a creature search with CR, HP and AC. **Replace all** starts
  on for rows that use the same missing entry. Replacement keeps row names and
  starting values and offers Undo.
- A typed World entry uses the same note editor in World and Lookup. Both
  share one draft and Undo history. Splat saves it 2 seconds after the DM
  stops, at Ctrl+S, on `Edit in Obsidian` and when the DM leaves the note.
  World saves unsaved words before each change to the file, including a
  value, a Log line, a tick or a rename. Undo keeps those words.
- Typed World notes keep their identity when moved. Links by name also work
  after a plain note moves. If several files match, choose one or select
  **Always use this one** to remember it.
- In World, **Rename** updates matching canvas cards. **Rename and keep alias**
  also saves the old name as an alias. Both actions and **Update links** in
  Library update links and embeds that use the old name. They keep the link
  text, heading and block. A note that changed on disk since Splat read it
  keeps its words and is named in the result. Undo puts back each note that
  still holds what the rename wrote. A note that held other bytes at a reload
  since leaves the Undo for good, and Undo names it.
- **Rename the file** first saves typed words and reads the campaign's files
  again, then follows each link as the reader does. It changes a link that
  names the file by its file name or path (`[[Old]]`, `[[Folder/Old.md#Part]]`)
  and leads to it, in a note's words and in its properties, in every kind of
  campaign note and in the note itself, and a relative Markdown link to the
  file (`[map](Old.md#Door)`). A bare link that also means another note stays
  as it is; a link by an alias stays. Properties that would not read after the
  change stay, and so does a property that names the note without a link; a
  file that cannot be read stays. The result names each of them.
- **Rename the note to** the file's name does not change links by the old name.
  When other notes name the note, the result says so.
- Before a World group change, Splat checks **Part of** on disk. If the field is
  unreadable, it shows the source line. Saving other fields keeps that group
  text intact.
- Repairing duplicate IDs names the file and the encounters that change source.
  A copied package or campaign can register with a new identity. Copy
  registration can also switch encounter and group sources to the copy, keeping
  their names, counts and changes. Each repair offers Undo.
- A file-writing result loses its Undo when the file changes on disk. A copy
  registration result can stay if it has another action, with an explanation
  for the disabled Undo.
