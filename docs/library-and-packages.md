# Library and packages

## Find an entry

1. Open **Library**. The active campaign stays selected.
2. Choose **This campaign can use**, **Made for this campaign**, **Everything on this
   computer** or one package.
3. Search by name, text, path or section. Choose a kind such as **Creatures** to
   narrow the results. The best match opens. When another kind also has matches, the list
   says how many. Choose that line to see them with the same words.
   With no search, **All kinds** starts with the entries that you opened last and the
   entries made for this campaign.
4. To choose from a list, press a heading such as **CR** or **Level** to sort by it.
   Press it again to turn the order around. **Filter** keeps only the entries that you
   need, for example the spells with Concentration or the items without Attunement.

Library and Lookup both search the text of entries. For example, search for
`ink cloud` to find Giant Octopus. You can type the words in any order.
Matches with a spelling correction come last.

In the Library, in Lookup, in World, and in the lists that add a creature or an item to an encounter:

- An entry must have every word, each in its name, its facts or its text. `ooze that splits`
  finds Black Pudding: Ooze is its type, and its text says `split`. Encounters does not read
  the text.
- `cr 3`, `level 3` and `ac 15` find the entries with that number, and the text that says it.
  `cr 3-5` finds a range.
- `type:spells`, or another kind, leaves out the other entries. `type:undead` does the same with a
  creature type.
- A number is whole and keeps its sign: `+1` does not find `+10`, and `15` does not find `150`.
- Small words such as `the`, and the words of a question such as `how does`, count only when
  the name or the text has your whole search.
- Names come first, then facts, then text.

Splat keeps a search index in its user cache, outside the campaign and package
folders. You can delete the index with Splat closed. Splat builds it again from
the Markdown files when you open the app.

The built-in D&D 2024 SRD is read-only. At the end of an entry, open **Automatic
and manual rules** to see which rules you must apply by hand. Open **File and source**
to see where the entry comes from. Use **Edit** to change a creature, a
spell or an item of your own in a form, and **Markdown** to change the
whole note as text or to read the text of a built-in entry.
[Built-in SRD source package](srd-import.md)

Readers accept links such as `[[Name]]`, `[[Name#Heading]]` and `[[Name|text]]`.
For a link by name, a campaign copy takes the place of its original when
both match. If several entries still match, choose one. A link by ID keeps
its destination. Use Alt+Left and Alt+Right
to go back and forward. These keys follow Lookup’s history while the keyboard
is in Lookup. Elsewhere they follow the window’s history. In Library, use
Alt+Left after a link to a heading to return to your place, even in the same entry.

Use **Open in Lookup** to keep one entry in view as you browse others
in Library. Right-click a row or press Shift+F10 for **Copy link** and other actions.
To edit a package note in an Obsidian vault, open the entry in Library first.
Then choose **Edit in Obsidian** from the row menu.

From a creature’s row menu or open entry, use **Start fight** to start a fight with it.
During a fight, **Add to fight** adds it to the current fight. Use **Undo**
in Library or on the run to take it back.

## Add or create a package

1. To start a new package, open **Library** and choose **Manage packages…** in the **⋯** menu at the end of
   its header. With no campaign open, it stands beside **New entry…**. To enter a folder, open
   **Campaign → Packages → Add package…**.
2. To add a package, choose a folder with one `Package.md` file. Keep package and
   campaign folders separate.
3. To create a package, enter its name. Check the new path or use **Browse…**
   to choose its parent folder. **Discard** offers Undo and leaves Package folder alone.

On a package’s About page, **Use whole package now** saves the choice immediately and includes the entries
that you add later. **Undo package choice** puts the earlier choices back.

Splat writes a package manifest to `Package.md`. **Remove from Splat** keeps the files,
names the encounters that lose creatures, and has an Undo. If the result gives
a count of more names, choose **Show all names** to see the campaigns, encounters
and groups that used the package. You can reopen the list from **Recent actions**.
If a package moves, use **Find the folder…** from Campaign to locate it. If
you copied the folder, use **Add as a new package** to keep both packages.

### Repair a manifest

Open the package's **About** page for its warning. **Write the manifest again**
restores a missing manifest. If the file reads as text but has invalid
properties, repair it in the Library editor. You can also replace it with a
basic manifest: the help beside the button names the fields it drops, and the
result has an Undo. If Splat cannot read the file as UTF-8 text, use
**Show file** to locate it and **Try again** after fixing it.

If `Package.md` holds another note, move it before writing a new manifest.
Splat leaves the note in place until you move it.

## Create, choose or share an entry

- Select **New entry…** and check the kind and path before saving. Use **Choose
  for this campaign** to make the entry available from encounter search.
- In **Campaign → Packages**, choose the whole package or individual entries.
  A whole package includes the entries that you add later. Each change goes into
  `Campaign.md` at once and has an Undo. To change many entries, pick a kind or
  search, then select **Choose** or **Clear** with the number of entries. An entry
  with a lock stays, because other entries need it. Select an entry name or press
  Enter to read it in Lookup. Use the checkbox or press Space in the list to change your choice.
  If you untick an entry in a whole package, new entries
  will no longer be included automatically.
- **Included automatically** lists requirements you have not chosen directly. Open
  a row’s menu to see which notes need it.
- Select **Copy to…** to make an independent copy. Check the destination.
  A package copy can include private campaign entries. Check which note
  needs each entry and where each file will go. Open
  **Review files and fields** and check each file before you share it.
  Choose **Copy** for one file. For several files the button shows the
  count, such as **Copy 2 entries**. Splat links the copies to each other.
  Before copying, Escape keeps the form for next time. **Clear changes**
  resets it and offers **Undo clear**.
- The copy opens in your chosen editor, or in **Markdown** if the entry
  has no form. The result offers **Undo** and **Show the original**.
  For a creature, use **Add to** with the name of the open encounter or
  group. Undo the addition before you undo the copy.

Splat routes imported D&D Beyond definitions to enabled package notes that list
their IDs in `splat_dndbeyond_ids`. Other definitions go into the **Campaign
Package** folder. Review proposed moves under **Campaign → Packages**. To apply
just one change, select **Clear all**, tick that change and select
**Apply 1 change**. Enter or Space on a change ticks or unticks it for review.
Apply archives and removes the unused notes you tick. Removing an unused import
link alone leaves the notes in place. If Apply skips a change, check the named
file before you try again. For a change on hold, open the note in Library and use
Alt+Left to return to the review.

If Splat names `splat_dndbeyond_ids`, open the named note. Keep each ID on
its own line under the field, with a dash and a space before it. Put quotes
around a number so it stays text. Keep the other IDs and try the change again.

[Imported character content](design/character-content.md)

## Repair an entry or recover a draft

- For invalid Markdown or YAML, select **Fix in editor** to go to the
  error line. If only some lines of the properties are gone, select **Add the
  missing lines**: Splat keeps the lines that are there. If the note lost its
  `splat_id`, it gets a new one, so choose the entry again where you used it.
  If Splat cannot read the file at all, use **Show file** and **Try again**.
- If a file changed on disk, compare the draft and disk versions. Choose
  **Overwrite with my draft** or **Use disk version**. **Discard**
  offers **Undo discard** until the next edit or disk change.
- If a file was deleted, use **Save my draft again** or **Close entry and
  lose draft**. If it moved, compare the two paths. Confirm the new location
  before replacing the file.
- When a creature’s modifier or save stays fixed, the form shows its value
  below the scores. Change it in **Markdown**.
- If a spell’s **Duration** says “Concentration” alone, before a comma or
  before “up to” and a time, set **Concentration** to **Yes** or remove
  “Concentration” and any comma after it from **Duration** before saving.
  The reader, spell card and search follow the **Concentration** field.
- If the first heading differs from the entry’s name, for example after a rename in
  Obsidian, select **Use** with the name to change the heading. While you edit a creature,
  Splat also compares its **Hit Points** and **Armor Class** lines with the stat block.
  Select **Use** with the printed number to change the stat block. Both offer Undo.
- If two files share an identity, select **Make `filename` a separate entry**.
  Review which encounters would change source. If a rule keeps a creature’s ID, use **Replace**
  in the named encounters to select a creature. The repair offers Undo.
  World and the encounter finder can separate files in the campaign, including its **Campaign Package**
  folder. Use Library when a registered package has a copy. Library checks the open campaign
  and all registered packages before it changes a file.

Each entry keeps its own draft while you open other entries and pages, and
through a restart. Its row has the **Unsaved** mark, and the draft comes back
when you open the entry. Save or discard the drafts before switching
campaigns. To check several files at once, use the
[read-only file checker](obsidian-file-layouts.md#check-files).

[Back to the user guide](user-guide.md).
