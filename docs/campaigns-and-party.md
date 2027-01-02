# Campaigns and the party

## Add or switch a campaign

- **Local campaign.** On **Welcome to Splat**, type a **Campaign name**.
  For another campaign, select **Add campaign…** in **Settings**.
  Check the **Folder** or use **Browse…** to choose one in an Obsidian
  vault. Select **Create campaign** or, if Splat found a campaign there,
  **Open campaign**. On the welcome page, **Open an existing folder…**
  opens a campaign as soon as you choose its folder.
- **D&D Beyond campaign.** After connecting, expand **Add from D&D Beyond**
  and select **Add…** beside the campaign. Splat fills in its name. Check the
  folder. Select **Create campaign** for a new campaign or **Open and link**
  for an existing local campaign. Each D&D Beyond campaign can link to
  one local campaign. If the campaign disappears from the list, open the
  drafts menu to review, copy or discard the unfinished import. Connect and
  refresh to resume it when the campaign returns.
- **Switch or remove.** Use the sidebar switcher to change campaigns. It lists
  your campaigns first, then **Close campaign** if one is open, then **Add campaign**. Splat saves
  your notes before the change, and unfinished forms wait for their campaign. When something needs
  a decision first, the menu says what and opens it. To remove
  a registration, open **More actions** on its row. The campaign files stay.
- **Rename.** Open **More actions** on the campaign's row and select **Rename…**. Type the name and press
  Enter. Escape keeps the old name. The folder keeps its name.
- **Move the folder.** Move it in your file manager. The campaign's row then says that the folder is
  missing. Select **Choose the new folder…** there, or in **Campaign → Packages** or **Link and folder**.
  **Create campaign folder** asks before it creates an empty folder. It cannot restore your notes.
  You can still choose the original folder until the empty folder has a campaign file.
- **Campaign page.** It opens on **Packages**, where a campaign gets its
  content: **Add package…** opens **Manage packages** in the Library. During a
  session, each campaign keeps the tab you chose last.
- **Change a link.** Open **Campaign → Link and folder**. In **D&D Beyond
  campaign link**, choose another campaign or select **Not linked**.
  **Not in list** means the last successful refresh did not include the saved link.
  Check the campaign numbers when names match. Splat keeps the saved link until you change it.
  Use **Undo link campaign** to restore the previous link.

Splat reads the notes, packages and rules of the open campaign again when you
come back to its window. It also takes the name of each campaign from its
**Campaign.md**. Choose **Settings → Campaigns and account → Reload from disk**
if a sync changes files while Splat is in front. Your unsaved work stays.

If you type an unknown `splat_kind` such as `campain`, keep the campaign’s `splat_id`.
Splat can still name the file and tell you to use `campaign`, even after a rename.
**Campaign → Packages** offers **Repair** for this typo only if Splat already recognized
that file as this campaign in the open window. If there is no **Repair** button, correct
the file in your editor and select **Try again**.

Opening an existing campaign folder keeps its identity, settings and notes.
If you copied a campaign folder, use **Add as a new campaign** to give it
its own identity. The new campaign cannot resume fights saved with the original
campaign ID. If its session or run folder points outside the copy, update
`splat_session_folder` or `splat_run_folder` in the copied `Campaign.md`.
Choose folders inside the copy and use paths without symbolic links.
If Splat names another campaign inside the copy, move that campaign out
before you try again. If sync emptied its file, restore it before you move it.
Starting over or switching to a D&D Beyond import in the same window keeps
that folder protected. After Splat adds the copy, it offers **Undo add campaign**.

## D&D Beyond connection

1. In **Settings**, select **Connect…** if the sign-in form is closed.
   Select **Open D&D Beyond sign-in**.
2. Sign in to D&D Beyond in your browser.
3. In the browser's developer tools, open **Application** or **Storage**. Under
   cookies for `dndbeyond.com`, copy the value of `CobaltSession`.
4. Paste the value into **Sign-in cookie**. To check it, press Tab and then Space on **Show**.
   Use Left and Right to scroll. Home and End go to the first and last characters.
   The cookie hides when you leave the button. To reconnect at startup, select
   **Remember my D&D Beyond sign-in on this computer**. Select **Connect**.

When a sign-in expires, **Connect** can try again with the previous cookie.
The field stays empty so you can paste a new one. Clear the field or undo the paste to
retry the previous sign-in. **Cancel** clears both cookies from the form.
**Connect** keeps your Remember choice. Splat asks before a new sign-in replaces or
removes a saved one.

Keep the cookie and tokens out of Git. If the keyring is unavailable, you can
connect for the current app session. Splat tells you if it could not save the cookie.

**Disconnect** removes local credentials and leaves your browser sign-in active.
If keyring removal fails, retry from the error.

## Change the party inventory

Connect to D&D Beyond and open a linked campaign. In **Party**, choose **Party inventory**
beside the characters. In a narrow window it is above them. The list follows changes while it is open.
**Refresh party** checks again. Splat keeps this list in memory until you disconnect or change campaigns.

To change the shared items, you need permission to edit at least one character in the
campaign. You can leave combat sync off.

Loose items come first. Each container shows its stack count. One stack can hold several
copies of an item. Containers with the same name have a number from D&D Beyond that tells them
apart. Use the arrow beside a container to hide or show its contents. Searches include hidden
items. With enough space you can read the selected character sheet beside the inventory.

- **Find an item.** Filter by item or container name. Enter a bag’s name to see its contents.
  When you find an item by name, the row shows its location.
- **Add an item.** Choose **Add item** and search the D&D Beyond catalogue. The count
  beside a result includes copies in containers. Select a result, set the quantity, and use
  **Put in** to choose a shared container if one is available. For bundles, the count on
  **Add** includes all the items in the bundles. To add several items to one container, point to
  its heading and choose **+**, or select it with the arrow keys first. Containers and packs go
  in **Loose items**. **Back to inventory** restores your previous filter.
- **Change a count.** Click an item or select it with the arrow keys. Use **−** or **+**,
  or type the new total. Splat sends the new count after a short wait and offers Undo. If the
  stack changed since, Undo says so and changes nothing.
- **Remove items.** Press Delete on the item or choose **Remove…** in its row menu. This
  removes the whole stack. To keep some copies, lower the count instead.
- **Remove a container.** Empty it first. Move items you want to keep and any coins on
  D&D Beyond.

An item that Splat cannot change shows the reason with a warning icon. Click it to see its
details. For any item, press Enter or choose **Details…** in its row menu. In either search
field, use the arrow keys to choose a row first. Escape goes one step back.

Splat asks before it adds or removes items, because it cannot undo those changes.
If the reply is lost, check the quantity before trying again. Splat never resends a change
on its own. Players may need to refresh an open D&D Beyond tab to see the change.
Manage coins, move existing items and create custom items on D&D Beyond. **Coins, moves ↗** at the
top of the inventory goes there.

## Add a character by hand

1. In **Party**, select **New character** and type the name.
2. Check the level and enter **Armor class** and **Maximum HP**. You can also enter the
   initiative modifier and passive scores. Select **Guest** to show that word beside the
   character. Delete the character when the player leaves.
   To leave an empty form, press Escape.
3. Select **Save character** or press Ctrl+S. Splat saves the note in `Characters`.

Select **Delete character** to move the note to the system Trash. If the disk has no Trash, confirm
**Delete for good**. Undo in the Party footer puts the note back. To remove
a linked character, remove it from the D&D Beyond campaign, then select **Refresh party**.

To bring in other players later, choose **Connect D&D Beyond**. If you are signed in,
choose **Open Link and folder** to link this campaign.

Splat remembers the last character you opened in each campaign. A recovered draft opens
first. In the Session party bar, select a name to open that character. If the bar shows
**N more**, press Enter or click the count to choose one of the other characters.

## Read or refresh character sheets

1. Open **Party** and select a character. When the party does not fit in the window, use
   **Find member** to search by name, class or condition.
   **Fight** shows conditions in the open fight. **Sheet** shows the last read from D&D Beyond.
2. Select an underlined value to change it: HP, conditions, Inspiration, slots, uses, coins, an
   item or a companion. Type a number and press Enter. Press Escape to leave the value as it
   was. **Undo** takes the change back. During a fight, change the HP and conditions in the
   fight. When you cannot change a value, the same press says why.
   To take damage between fights, type **−9**; to heal, type **+5**. Without a connection, and
   for a character that you made by hand, Splat keeps the HP for the next fight. When you
   connect again, choose **Send Splat’s value** or **Use D&D Beyond’s value**.
   With sync on, select the sync status at the top right of the sheet to review
   changes or send a rest. See [Starting HP and rests](sessions-and-timeline.md#starting-hp-and-rests)
   to check the HP or spend Hit Dice.
   Lookup and the DM screen use the same numbers as **Party**. **Last read**
   gives the age of the sheet. **Open in Party** goes to the character.
   To write about a character, such as a secret or what the player wants, select **Add notes**
   beside its name. Splat makes the World note “*name* notes” and opens it in Lookup. When
   another note has that title, the new one gets a number. The same place then opens it again
   as **Notes**, also after you give the note another title.
3. Select **Refresh party** for the latest sheets. If you are signed out, the same place
   offers **Connect D&D Beyond**.

**Combat sync** controls all linked sheets in this campaign. If you lose the
connection while sync is on, the switch stays on and the sidebar says **Sync paused**.
Reconnect in **Settings** to resume sync. If you turned sync off, reading a sheet
or refreshing the party leaves it off. Each fight has its own sync setting.

Splat keeps local copies for offline use and encounter building. To learn
which changes can go back to the sheet, see
[D&D Beyond combat sync](encounters-and-runs.md#dd-beyond-combat-sync).

The Party header shows the age of the open sheet, even when you are offline.
If a read fails, the character’s card or row shows a warning and the age of
that character’s last successful read. Select the character for details. If **Refresh party**
is unavailable, focus it or point to it to see when you can retry.

On the **Stat block**, type in the search field to find an action, a spell or a trait. For a
character with spells, choose **Filters** to add preparation, ritual or concentration to the search.
The filter stays when you clear the field. Choose **All spells** to end it.
Your words stay in the field when you change to **Equipment** and back.
Select a spell to read it, and press Escape to close it.
In a larger window, equipment and then the background stand beside the actions and spells.

To report a problem with a sheet, right-click the character and choose **Copy sheet details**.

Open **Unsent sheet changes** to review edits. If you stopped sync, turn
**Combat sync** back on in **Party** to compare the values. Choose **Open sheet**
to see the affected sheet. **Discard** has an Undo, but it cannot take back a change that
already reached D&D Beyond.

At 0 HP, select the words at the end of the sheet's tab row, then **Restore to life…**. Check the name, then choose
**Restore 1 HP** or **Restore full HP** to send the change to D&D Beyond.

### Replace a locally edited sheet

Editing a generated character note pauses updates and marks the sheet
**Local edits**. Use **Show file** to inspect it. To resume updates, select
**Replace with D&D Beyond sheet**. Sign in if prompted.

Splat keeps your previous version in a `.splat-archive` file beside the note.
It carries over personal notes it can still find. Select **Show file** in
the result to open the archived copy.

### Clean up archives

1. Open **Settings → Campaigns and account**. If a campaign has archives, its row shows a
   count of those older than 90 days, else 30, else 7. Select **Clean up…**. With no count, use
   **More actions → Clean up archives…**.
2. The preview lists the copies last changed more than that many days ago.
   Choose 7, 30, 90 or 365 days to update the list.
3. Check the files under each folder. An archive can hold edits that are missing from the
   current note. **Keep the archives** closes the preview and changes nothing.
4. Confirm to remove all the listed copies. Splat uses the system Trash where
   possible. It warns you before it deletes any files permanently. There is
   no Undo in Splat.

Splat skips files that changed since the preview and reports any problems.
It never runs this clean-up automatically.

### Share a vault between computers

One computer at a time saves automatic sheet updates to a shared vault.
`Characters/Sheet writer.md` records which one. Other computers can still
read sheets. **Refresh party** can save from any computer.

A new claim waits one minute before saving. Another computer can take over
about 10 minutes after the writer stops, if the clocks agree. If Splat warns
that the writer note already belongs to another purpose, move that note to
let automatic saves resume.

## Local settings

Splat stores local settings in `$XDG_CONFIG_HOME/splat/settings.json`, or
`~/.config/splat/settings.json` on Linux when that variable is unset.
Credentials stay in the keyring and memory.

Splat reads settings version 4. Each campaign registration stores its folder
and expected ID. The settings file also records which campaign is open.
Splat reads the campaign name and D&D Beyond link from the campaign manifest.
Removing the link ID there disconnects the campaign on reload.

Splat leaves invalid files and files with a different version untouched.
If you edit the settings file outside Splat, reload before saving from the app.

[Back to the user guide](user-guide.md).
