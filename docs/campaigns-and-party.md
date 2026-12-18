# Campaigns and the party

## Add or switch a campaign

- **Local campaign.** In **Settings**, open the **Add campaign** form if it is
  closed. Enter a **Campaign name** and a **Folder**. You can use **Browse…**
  to choose an existing folder in an Obsidian vault. If you type a folder path,
  select **Check folder**. Browse checks it for you. Select **Add campaign**
  to create a campaign or **Open campaign** to open the one Splat found.
- **D&D Beyond campaign.** After connecting, expand **Add from D&D Beyond**
  and select **Add…** beside the campaign. Splat fills in its name. Check the
  folder and select **Add campaign**. Each D&D Beyond campaign can link to
  one local campaign. If the campaign disappears from the list, open the
  drafts menu to review, copy or discard the unfinished import. Connect and
  refresh to resume it when the campaign returns.
- **Switch or remove.** Use the sidebar switcher to change campaigns. It lists
  your campaigns first, then **Close campaign** if one is open, then **Add campaign**. To remove
  a registration, open **More actions** on its row. The campaign files stay.
- **Campaign page.** It opens on **Packages**, where a campaign gets its
  content: **Add package…** opens **Manage packages** in the Library. During a
  session, each campaign keeps the tab you chose last.
- **Change a link.** Open **Campaign → Link and folder**. In **D&D Beyond
  campaign link**, choose another campaign or select **Not linked**.

Splat reads the campaign manifest on startup or when you select **Reload**.
Opening an existing campaign folder keeps its identity, settings and notes.
If you copied a campaign folder, use **Add as a new campaign** to give it
its own identity. The result offers **Undo add campaign**.

## D&D Beyond connection

1. In **Settings**, select **Connect…** if the sign-in form is closed.
   Select **Open D&D Beyond sign-in**.
2. Sign in to D&D Beyond in your browser.
3. In the browser's developer tools, open **Application** or **Storage**. Under
   cookies for `dndbeyond.com`, copy the value of `CobaltSession`.
4. Paste the value into **Sign-in cookie**. To reconnect at startup, select
   **Remember my D&D Beyond sign-in on this computer**. Select **Connect**.

When a sign-in expires, **Connect** keeps your Remember choice. Splat asks
before a new sign-in replaces or removes a saved one.

Keep the cookie and tokens out of Git. If the keyring is unavailable, you can
connect for the current app session. Splat tells you if it could not save the cookie.

**Disconnect** removes local credentials and leaves your browser sign-in active.
If keyring removal fails, retry from the error.

## Change the party inventory

Connect to D&D Beyond and open a linked campaign. In **Party**, choose **Party inventory**
at the right end of the character ribbon. The list follows changes while it is open.
**Refresh party** checks again. Splat keeps this list in memory until you disconnect or change campaigns.

To change the shared items, you need permission to edit at least one character in the
campaign. You can leave combat sync off.

Loose items come first. Each container shows its stack count. One stack can hold several
copies of an item. Containers with the same name have a number from D&D Beyond. Use that number to tell them apart.
Use the arrow beside a container to hide or show its contents. You can also select the
row and press Shift+F10 for the same choices. Searches include hidden items.
In a wide pane, large groups fill the left column first and then the right. With enough
space you can read the selected character sheet beside the inventory.

- **Find an item.** Above eight rows, filter by item or container name. Enter a bag’s
  name to see its contents. When you find an item by name, the row shows its location.
  If you visit another page, **Back** returns to your filter and position.
- **Add an item.** Choose **Add item…** and search the D&D Beyond catalogue. The count
  beside a result includes copies in containers. Select a result. Use **Put in** to choose
  a shared container if one is available. The default is **Loose items**.
  To add several items to one container, point to its heading and choose **+**.
  With the keyboard, select the container and press Shift+F10, then choose **Add item to**
  followed by the container name. It stays the default until you leave the catalogue.
  Containers and packs go in **Loose items**. Choose **Switch to Loose items** to
  add one while searching from a container.
  Set the quantity, then check the count on
  **Add**. For bundles, this count includes all the items in the bundles.
  Search again to add another item. **Back to inventory** restores your previous filter.
- **Change a count.** Click an item or select it with the arrow keys. Use **−** or **+**,
  or type the new total. Check the location and choose **Set to** to update D&D Beyond.
  You can still review the new count below the list if you filter or close a bag.
  Zero asks to remove all copies in this location. **Cancel** keeps the original count.
  Containers, custom items and items in use have no count controls.
- **Remove items.** Press Delete on the item or choose **Remove…** in its row menu.
  Check the location and quantity. Choose **All copies** to remove them together, then
  confirm. For custom items, remove all copies together. Select an unavailable item to see why.
- **Remove a container.** Empty it first. Move items you want to keep and any coins on
  D&D Beyond. Removing an item in Splat deletes it from the party inventory.
- In either search field, use the arrow keys to choose a row and Enter to review it.
  Escape cancels the question, leaves the catalogue or returns to the roster.

These actions change D&D Beyond immediately after confirmation. Splat cannot undo them.
If the reply is lost, check the quantity before trying again. Splat never resends a change
on its own. Players may need to refresh an open D&D Beyond tab to see the change.
Manage coins, move existing items and create custom items on D&D Beyond.

## Add a character by hand

1. In **Party**, select **New character…** and type the name.
2. Check the level and enter **Armor class** and **Maximum HP**. You can also enter the
   initiative modifier and passive scores. Select **Guest** for a player who joins for the day.
3. Select **Save character** or press Ctrl+S. Splat saves the note in `Characters`.

Select **Delete** beside the character’s name to remove their note. Use **Undo delete**
in the Party footer to put it back.

To bring in other players later, choose **Connect D&D Beyond**. If you are signed in,
choose **Open Link and folder** to link this campaign.

Splat remembers the last character you opened in each campaign. A recovered draft opens
first. In the Session party bar, select a name to open that character. If the bar shows
**N more**, press Enter or click the count to choose one of the other characters.

## Read or refresh character sheets

1. Open **Party** and select a character. Use the picker beside the magnifier to
   find a name, class or condition.
   **Fight** shows conditions in the open fight. **Sheet** shows the last read from D&D Beyond.
2. Choose **Sync** to see when Splat last read the sheet, whether you can
   edit it, and which changes need review. Select **Read now** to read
   this sheet. The tab and its open sections stay open when you select another character.
3. Select **Refresh party** for the latest sheets. If signed out, select
   **Open Settings** or **Connect D&D Beyond**.

**Combat sync** controls all linked sheets in this campaign. When it is off,
reading a sheet or refreshing the party leaves it off. Each fight has its own
sync setting. Splat keeps local copies for offline use and encounter building. To learn
which changes can go back to the sheet, see
[D&D Beyond combat sync](encounters-and-runs.md#dd-beyond-combat-sync).

If a read fails, the character's row shows the age of the last successful read.
Select the character for details. If **Refresh party** is unavailable, focus it
or point to it to see when you can retry.

On the **Stat block**, choose **Filters** to narrow spells by preparation, ritual or concentration.
You can type a name as well. Clear the search text and the spell filter separately.
If you type a filter such as **prepared**, choose **All spells** to remove it.
The same filters work in a fight on the linked sheet’s **Spells** tab.
On **Equipment**, choose **Sheet coins** or **Sheet items** to see the character’s controls on **Sync**.

Open **Unsent sheet changes** to review edits. Follow the action for the affected
sheet to compare the values. Discarding those edits cannot undo a change that
already reached D&D Beyond.

At 0 HP, select **Restore to life…** on the **Sync** tab. Check the name,
choose **1 HP** or **Full HP**, then confirm to send the change to D&D Beyond.

### Replace a locally edited sheet

Editing a generated character note pauses updates and marks the sheet
**Local edits**. Use **Show file** to inspect it. To resume updates, select
**Replace with D&D Beyond sheet**. Sign in if prompted.

Splat keeps your previous version in a `.splat-archive` file beside the note.
It carries over personal notes it can still find. Select **Show file** in
the result to open the archived copy.

### Clean up archives

1. Open **Settings → Account and campaigns**. If a campaign has archives
   older than a week, its row shows a count and the age used for that count.
   Select **Clean up…** to start with that age. You can also select
   **More actions → Clean up archives…** to start at 90 days.
2. The preview lists the copies last changed more than that many days ago.
   Choose 7, 30, 90 or 365 days to update the list.
3. Check the files under each folder on all pages. An archive can hold
   edits that are missing from the current note. **Cancel** keeps all the files.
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
