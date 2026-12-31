# Encounters and runs

## Build an encounter

Select a row in **Encounters** to see its roster, notes and loot. **Resume fight**
opens a saved fight at its current turn. **Edit encounter** opens the prepared encounter.

Search also finds creatures and notes in drafts. When names match, check the folder or file.
Two drafts without files get different numbers while the campaign is open. Check the roster
and difficulty before you choose where to add a creature.

1. Select **New encounter** and enter a name. The roster starts with the
   party from the last saved sheets. In **Party** under **Add participants**,
   remove or add individual members. **Add party** adds missing members.
2. In **Creatures**, search and filter creatures and NPCs with a stat block.
   Select a name to read the stat block in the editor. Choose **Results**
   or press Escape to return to the search. For a separate reader, choose
   **Open in Lookup** from the result’s menu. In a narrow editor, switch
   between **Roster** and **Add participants**. **Recent** puts the last
   twelve creatures you added in this window and campaign first. Hover over
   **Add** to see how the creature would change the starting XP and difficulty.
   Type a count before the name, such as `6 goblin minion`. Enter and **Add** in the
   result or stat block add that many.
   Each World NPC can join once. Two NPCs can share a name and a stat block.
   In **Groups**, **Add** puts available members in the starting roster.
   If a member would repeat a World NPC, the whole group stays out.
   **Keep as a later wave** copies the complete group into this encounter as reinforcements.
   You can edit the copy without changing the original or the starting XP.
3. Add participants and choose their sides. **Party** and **Enemies** are
   hostile to each other. Choose **Other…** to name your own side. A new side
   is hostile to the party. Clear its choice for a neutral side,
   such as bystanders. This changes the whole side. Neutral creatures still
   take turns. They add no difficulty or reward XP.
   A group supplies the choice for a new side. If the encounter or fight
   already has that side, its choice applies to everyone who joins it.
4. Adjust the counts in the roster. Check the XP and difficulty as you go.
   In the roster or a group, adding the same creature again increases the
   last row’s count if the creature has no changes and the side matches.
   To prepare a different version, right-click the search result or press
   **Shift+F10** and choose **Add as a separate row**. In a fight, each
   creature has its own HP and conditions. The campaign sets the initiative rule.
   Expand **Party** to see individual party members.
5. Select **Save encounter**. This writes a Markdown template in the
   [encounter folder](#combat-folders), which defaults to `Encounters/`.
   The first save of a new encounter gives you **Undo create**. If you open another
   encounter, you can still find that action in **Recent actions**. You cannot use it
   to undo a later save.

**Read-aloud and notes** and **Group notes** use the [note editor](sessions-and-timeline.md#edit-notes-and-templates).
Use **Ctrl+B** for bold, **Ctrl+I** for italics and `[[` to link a note.
Each field has its own Undo history. Save the encounter or group to write the changes to its file.

Use Alt+Up or Alt+Down to move a roster row within its block or a member within its group.
To give one of four creatures a name or different HP, choose **Change one** in the row menu.
The new row takes one creature from the four. **Duplicate** adds another four.
Click a count once and type to replace it. **Set to** and **Add** select the number for you. **Make it yours** copies a package creature into the
campaign so you can change it; for a creature the campaign already owns, the menu says **Edit
creature**. **Copy goes here** marks the row that will receive the copy when you save it.
If you remove the row, undo the removal or choose **Use a new row** before you save.
Open **Edit** to set a display name, stats, starting HP, temporary HP,
conditions or a note for that participant. These changes stay with the roster
entry. [Roster change fields](design/campaign-schema.md#overrides)

After refreshing a linked **Party**, press F5 to pick up new local copies. If a roster
entry cannot be read, follow its repair link or remove the entry before starting.

### Prepare loot

Under **Encounter loot**, type a reward and press Enter, or choose one of these actions.

- **All items…** opens a scrolling list. Type in the same field to search the campaign and its
  packages. Filter by rarity, set the quantity and
  use **Add** to add a link, or **Add as text** to keep the words you typed. Select the item
  name to open its source in Lookup.
- **Roll on a table…** lets you choose a campaign roll table. Set the number of rolls.
  Use **Roll now** to preview the results and reroll any you want to change.
  Select **Add to loot** to keep the results. To roll during the fight instead,
  select **Save rolls for play**. You can leave a preview and return to it in the same encounter.

When the picker opens beside the roster, **Participants** brings back the
creature search. To give a creature its own loot, select **Edit** on its
roster or group row and expand **More changes**. Check the name above the field.
When the row has several creatures, each one carries the quantity you enter.

## Prepare an encounter group

An encounter group is a set of creatures you can add together. Use **Groups**
in the builder to find a shared group. **Add** uses all members who can join
now. **Keep as a later wave** copies a group for this fight only. If a member cannot
join, repair the group before copying it.

- Select **New group** in Encounters, or on Session in **Events** under **Group**. Add creatures and set their counts and changes.
- Use **Belongs to** to assign the group to one encounter or make it available
  to any encounter. A group added to the plan stays linked there.
- Choose a **Default side** for the group. To give a member a different side,
  select **Edit** on its row. If the encounter has a rule for that side, the
  editor shows the encounter's name and rule. The group's checkbox sets the
  rule for encounters that have no rule of their own for that side.
- If you leave an encounter without saving it, **Groups** uses the draft's name
  and rules to show the group and its XP. Look for **(draft)** after the encounter
  name. Discard the draft to return to the saved rules. These changes do not
  affect a fight in progress.
- If some members are missing or invalid, the group names each of them with the reason and a
  repair link. In a fight you can still add the others.
- Use **Edit** to change a saved group. In the encounter editor, **Move to another
  encounter…** or **Make available to any encounter** changes its owner on the next save. [Encounter group format](design/campaign-schema.md#encounter-groups)

## Running an encounter as DM

### Set initiative and begin combat

1. Pause or close any other open fight. In **Encounters**, select a fight
   and choose **Start fight** or **Resume fight**. **Start fight** copies the roster and its values into the run.
   Saving the encounter later updates its open run’s **Prep** text. Combat
   values stay as they were.
2. In setup, select a name to inspect a sheet or stat block. **Log** and **Prep**
   apply to the whole fight. Clear **Here** for an absent participant. Enter or
   roll initiative for everyone present. Use the arrows to order tied participants
   when the campaign allows it. A **Shared roll** needs no tie ruling.
3. Use **Edit** in the row menu to fill in missing HP. An absent
   participant needs neither HP nor initiative to begin. Before they arrive,
   set their current and maximum HP in **Edit**; Splat refuses to mark them
   present without it. A missing initiative puts them last until you set it.
   To heal before the fight, for example after a short rest, use **Heal** in
   the row menu, type the amount and press Enter. Healing stops at the
   maximum, and Undo takes it back.
   For a creature, the row menu also chooses how every row of that creature
   starts, in any group or arrival: **Roll initiative** or **Initiative
   score** (10 + its bonus), and **Average HP** or **Rolled HP** (each row rolls
   its own from the stat block's dice). Other creatures in the same group keep
   their values. **Roll NPCs** keeps a score. Each choice is
   one step with Undo, and the run keeps it.
4. Select **Start round 1**. Select **Next turn** to advance. A monster at
   0 HP leaves the turn order and goes to the end of the list. If it still
   acts, choose **Keep its turns** in its row menu. Heroes and NPCs on the
   party's side keep their turns at 0 HP. A healed monster takes its turns
   again. Absent participants keep their initiative and state when they return.

To match a miniature, choose **Short note** in the row menu, type a note
such as `Red base` and select **Set short note**. You can also change it in
**Edit**. The note appears after the name and in the Log. Undo reverses it.

To change initiative during combat, select the total, type the new value and
press Enter. Escape keeps the old value. The current participant keeps its turn.
Moving the current participant takes effect after **Next turn**.
A star marks the current turn on the roster and the DM screen. A chevron marks the next
participant. If the same participant acts again, the star stays.

### Record damage, conditions and effects

- Select a row, type the final amount and press Enter to apply damage.
  **Heal** and **Temp HP** are beside it. A sign says what Enter does: `+5`
  heals 5, `-7` deals 7 and `=20` sets current HP to 20. A sum such as `3+4`
  deals its total. Ctrl+click adds or removes a target.
  If a change fails, Splat keeps the amount and targets and says why.
- A number that you do not apply waits for you. If you select another row or go
  to the next turn, the row shows **Apply 8 damage** and a message below the
  list says for whom it is. To drop a number for one target, open that row’s
  menu and choose **Drop 8 damage…**. **Drop all 4 amounts…** below the list
  includes every waiting amount, even one with no target. Check the amounts
  and names before you confirm.
  You cannot undo a drop. **Apply** still has Undo.
  The number also waits when you pause the fight. If you stop a spell
  while a save is open, the row shows **Save needed: 9 damage**. Select it to
  choose full or half damage, or to drop it. If you typed the number before you
  chose a target, select the target, then **Put 9 damage in Amount**.
- Use a row's half mark to round its damage down for a save.
- For an attack, select it on the creature's card or press Ctrl+1 to Ctrl+9, then
  click the target. The panel says **Hit** or **Miss** and puts the damage of a
  hit in Amount. Press Enter to apply it. If you rule otherwise, select **Make
  it a miss** or **Make it a hit**. To attack the same target, select
  **Bite again against Cinder Wolf 2** or press Alt+Enter. This makes a
  **Normal roll**, even after advantage or disadvantage. **Player rolls**
  means Splat waits for the player. Press Enter to apply the new damage.
  To change targets or roll with advantage or disadvantage, choose the action
  on the card or press its Ctrl+number key. Shift+click the target for
  advantage or Ctrl+click it for disadvantage.
  A natural 20 hits and a natural 1 misses. For a target with no AC, the
  panel shows the total and you decide.
- For a saving throw, click each target or use Ctrl+Up or Ctrl+Down and Space.
  You can include the caster. Click again to remove a target. After you record
  a save yourself, use Ctrl+click or Space to remove that target.
  Select **Roll damage** to see each target's share. A successful save can
  halve the damage or prevent it. When a player rolls at the table, select
  **Failed** or **Saved** on the row, or press F or H. The panel names the row
  that the key answers for, and then goes to the next one. **Others
  failed** records the rest. To change a result, click it on the row and
  answer again. If Splat needs a ruling, use the row menu. Click a mark or
  press H to change it. For one target, type the exact amount. For a group,
  type the full amount before halving. Check each row, then select **Apply**
  or press Enter. Undo restores the targets, rolls and amounts.
- Right-click a participant or press Shift+F10 to open the row menu. Use
  **Mark absent** to skip their turns and **Mark present** to resume them. If it
  is their turn, the turn goes to the next participant.
- To take a creature out of the fight, choose **Remove from fight** in the row
  menu, or press Delete with the keyboard on the row. In a fight, use Tab to go
  from the amount to the list. The row goes, and the Log keeps its lines. Undo
  brings it back with its conditions and effects. If a note, a D&D Beyond
  change or, in a fight, a number still waits for the creature, Splat says what
  to finish first. Loot that you rolled for the creature stays in the rewards.
  The last creature that can take a turn stays: end the fight, or mark another
  one present.
- Select **Conditions** to set official conditions. Select a condition's
  name on the row to open its rule. Use **Edit** for HP and initiative
  corrections, notes or sync. At zero HP, a party member's card
  has death saves. Select **Roll**, read what the die means, then press Enter
  to mark it. Or select a circle to set a count. Damage at zero HP offers
  **Mark 1 failed save** on the row. After three failures the row says
  **Dead**, and that creature has no more turns. Any HP above zero, from a
  heal, a typed value or a D&D Beyond sheet, clears the death saves.
- Use **Effect** or **Other effect…** to write a reminder such as
  `Bless 10 rounds`. A duration counts down at the end of that participant's
  turn. Add `, start of turn` to count at its start, or `, end of Mara’s turn`
  to count on another participant's turn, such as the caster's; that turn's
  reminders name it. `Dodge until the start of its next turn` lasts one turn.
  `Lair action at 20` reminds you when the turn passes initiative 20, once a
  round. The reminder stays beside the turn until the next turn starts. A
  participant with no initiative counts as last.
  `on its turn` repeats a reminder. You choose when to remove the effect.
- A creature's stat block gives its counters when it joins the run: its
  legendary actions, which come back at the start of its turn; each
  `(Recharge 5–6)` action, which rolls at the start of its turn when spent and
  says the result beside the turn; and each `(2/Day)` action, which only goes
  down. The first roll of such an action spends it. A counter
  at 0 stays at 0 until its turn gives the uses back or you select **Refill**
  in the row's menu (Shift+F10), which also spends, marks and rolls them. You
  can change each one as any other effect.
- Each hit on a concentrating row gives it one more save, and you make them in
  order: the row shows the oldest DC, and its menu says how many more are due.
  A failed save ends the rest. The saves stay when you close and reopen the
  fight.
- A fall to 0 HP ends concentration, and no save is due.
- Damage to a concentrating row gives its save's DC on the row. Select the DC to
  roll a creature's save with its Constitution save bonus, or open the row's
  menu (Shift+F10) to roll it or record it. A spell that needs concentration starts it
  on the first roll or ruling. With physical dice, choose **Record hit** or
  **Record miss** in the target’s menu. Applying typed attack damage also
  starts concentration. You can stop before then and keep the old spell.
- Rolled damage of a type that the target resists, is immune or vulnerable to
  shows on its row with the damage after it, such as `Resists fire: 6`. The
  row’s menu puts that number in Amount for an attack. For a save, choose
  the amount for each target in its own menu. A defence with conditions, such as
  `from magic weapons`, shows its words and both numbers. You decide.
- **Copy log** in the Log tab copies the whole log, oldest first, as text.
- Enter a dice expression such as `2d6 + 3` in **Dice**, then select **Roll**.
  **Roll 1**, **Roll 2** and so on count successful rolls since you opened the fight.
  Check the number when two results match.
  Beside Lookup or Notes, Ctrl+Shift+D opens Dice when space is short.
  The roll stays in the log and ends Redo across pages. Undo applies to the preceding change.

You decide on damage modifiers, condition effects, Concentration, death and
recovery, and you can change what a roll gave. Splat records your decisions.

Press F1 to see the shortcuts for the fight. Use letter shortcuts in the roster
or Amount. After you apply an amount, the keyboard stays in Amount, also beside Notes. When Notes
is open, letters typed outside Amount on the fight page go to the note, also from a button. A number
that you began there goes with them (`3 wolves`). If you take it back with Backspace, the next letters still go
to the note. Click Amount to use the letter shortcuts there. Press Escape to leave Amount. A text field, a menu
and the list of conditions keep their letters. Ctrl+Enter goes to the
next turn from Lookup, Trackers and Notes too. With the caret in a link it opens the link.
In Lookup, letters have no effect on combat. A digit goes to Amount from the roster,
from Conditions, and from Lookup when no field has the keyboard. Enter in
Dice rolls again, even when Amount still contains a number.

| Key | Command |
| --- | --- |
| Ctrl+Enter | Next turn |
| Enter or Shift+Enter | Damage or heal by the typed amount; a sign or `=` decides. With an action armed, Enter goes on: roll against the keyboard's row, roll a save's damage, apply it, or end a miss |
| Alt+T | Give the amount as temporary HP. A higher value stays, and a message offers the lower one |
| A | Focus the amount |
| 0 to 9, +, −, - or = | Type an amount. A sign starts a new amount. A digit takes the place of a rolled amount, and of one that Undo brought back. |
| Ctrl+Z | Undo in the fight. The amount comes back, selected. Press Enter to deal it as damage, or Shift+Enter or Alt+T again for healing or temporary HP. After you type in Amount, Ctrl+Z edits the field. In Lookup or Trackers it takes back the latest change of all |
| Ctrl+Shift+Z | Redo the step Undo took back |
| Up or Down | Select another row |
| Ctrl+Up or Ctrl+Down | Move the keyboard's row and keep the targets |
| Space or Ctrl+click | Add the row to the targets, or take it back; with an action armed, Ctrl+click rolls with disadvantage. Beside Notes, Space after a number that you type outside Amount is for the note, until Ctrl+Up or Ctrl+Down |
| H | Switch that target between half and full damage. While a save is open: it is made |
| F | The open save fails |
| Shift+F10 or Menu | The row's menu |
| Shift+click | With an action armed, roll with advantage |
| Escape | Leave the amount on its row, close Edit or Conditions, stop the armed action, or select the current turn |
| C | Conditions, with the keyboard there. Type the first letters, such as `pr`. Enter changes one and closes, Space keeps them open |
| Alt+C | Mark or clear concentration on the keyboard's row. With several targets, choose one creature first |
| Alt+S | Cast the next concentration spell of the keyboard's row that needs no roll |
| Alt+A | Mark the keyboard's row absent or present. For a monster at 0 HP: skip or keep its turns |
| Delete | Remove the keyboard's row from the fight, when the keyboard is in the list |
| E | Effect |
| I or M | Make the attack a hit or a miss. Its damage goes with it |
| Ctrl+1 to 9 | Arm an action for one use. On a linked sheet, Tab to any attack and press Enter or Space. |
| Alt+Enter | Repeat against the same target with a normal roll. Enter applies the damage. |
| Ctrl+G | Add to fight |
| Ctrl+R | Before combat: roll NPC initiative |
| Ctrl+K | Search in Lookup. In a note this can [edit a link](app-behavior.md#navigation-and-narrow-windows) or resume a command |
| Ctrl+P or Ctrl+O | Search in Lookup, even from a note. Escape closes Lookup |
| Ctrl+Shift+K | Look up selected words |
| Ctrl+J | Toggle Notes |
| Ctrl+T | Toggle Trackers |

In setup, Enter in an initiative field goes to the next participant without a
total, and after the last one to **Start round 1**. Type a whole number.
During combat, select an initiative number to change it. Enter applies the
change. Escape or a click away cancels it. **Edit** keeps its own unfinished
entry for each participant.

### Add a creature or group

Open **Add to fight** or press Ctrl+G. Type to search for a creature or enter a name and HP for a
creature that exists only in this run. You can select a participant, then reopen
**Add to fight** to finish the entry. A made-up name can have up to 120 characters.
When you change creatures, the fields keep your edits. Choose **Reset to defaults**
to clear those edits and keep the selected creature.
For a World NPC already in the fight, choose **Show** followed by the name to
go to that participant in Setup or during play.

**Encounter groups** shows how many of the available groups are on the page.
To find another, type its name in **Find a creature or a group**. A group that
belongs to another encounter stays with it. To make a group, type a
new name and choose **Make a group with this name**. With no groups yet,
choose **New group**.

The group shows how much XP it adds. Only hostile members add XP.
If only some of their XP is known, **Adds at least** gives the known amount.
The fight’s rules for a side take precedence over the group’s rules.
**Fight after** shows the new total XP and difficulty when Splat can calculate them.
Check any warnings about members who cannot join.

- If the initiative field says **Roll** or **Side**, select **Add** once
  to roll initiative or use the side’s initiative. You can also drag the
  group onto the initiative list.
- To give the group one total, type it in **Initiative** and press Enter
  or select **Add**. If the field says **Total**, you must enter one.
  If the group cannot join, point at its name to see why. If you can
  type a total, pressing Enter also gives the reason.

A party member who is not in the fight shows under **Party not in the
fight**. Enter their total, or leave it blank to roll their own initiative,
and choose **Add**. Before the fight begins, a blank total stays blank.
You can also choose **Add** beside the name. Check the member’s
[starting HP](sessions-and-timeline.md#starting-hp-and-rests) on Party.
For a member marked absent, choose **Mark present** to use their previous total.
If they have no total, enter one first or leave the field blank to put them last.

A tied arrival offers a move before the other row, such as **Move Wolf before Guard 1**. The
current turn stays active.
Undo removes a group as one step.

### Leave, pause or end a fight

- In the **Fight** menu, choose **View encounters** to leave the fight open. The strip on other pages
  keeps the current turn in view. Choose **Back to fight** to return.
- To put the fight aside, choose **Pause fight** in the same menu.
  To resume it, open **Encounters** and choose **Resume fight** under **In progress**.
  If a save is pending or a change is unsent, review the choice in the dialog.
- Choose **End fight…** to record the outcome.
  In the results, select a linked reward to open the item in Lookup.
  **Close fight** returns to the page where you opened the fight.
- Select a fight in **History** to see the final state. Choose **Log and rewards**
  to review the saved XP and loot, or follow **Whole run** from **Events** on Session.
  Use **Copy rewards** here or after you end a fight to copy XP and loot without changing a note.
  If the fight has no session, choose **Open in Timeline** to assign one.
- To record the award from the results, History or **Events** on Session, check the destination and
  **Include XP**, then select **Add rewards**. If the fight spans game nights,
  use **Choose session** first. Later rolls leave the note unchanged.
  **Undo** on the result removes just that award.
- To keep a played encounter in **Ready to run**, open its
  menu in **History** and choose **Keep in Ready**.
  Each ended run stays in History.
- Use **Undo: end fight** while the ending is the latest step. Use
  **Continue fight** on the ended view or in History to return to the last
  turn and keep recorded loot. **Undo: continue fight** restores the ending.

If a sync leaves two saves of the same fight, compare the files and move the extra copy
out of the run folder before you choose **Continue fight** or redo it. While the results are open,
keep the original file in its place, even after a restart. If you moved the folder, put it back.

**Continue fight** and its Redo require a readable Timeline, the fight's own Timeline
event, and no later fight or long rest. Close other runs first. If a later
fight or rest has happened, open **Encounters → History** and select the fight.
If its encounter still exists, choose **Start another fight**.

## Combat folders

In **Campaign → Link and folder**, enter a path for each folder you want
to change. Each has its own Save button. The defaults are `Encounters/`,
`Encounter Groups/` and `Encounter Runs/`. To put all three under `Combat/`,
you can also set these properties in `Campaign.md`.

```yaml
splat_encounter_folder: Combat/Encounters
splat_group_folder: Combat/Groups
splat_run_folder: Combat/Runs
```

Choose visible folders inside the campaign for encounters and groups.
Splat uses them for new notes, including copies. It still finds existing
notes by `splat_kind` and saves edits in place. To move existing notes, move
them yourself and update any session plan links that use their paths. For
example, change `[[Encounters/Ambush|Ambush]]` to
`[[Combat/Encounters/Ambush|Ambush]]`.

## Run storage and campaign initiative

In **Campaign → Rules and runs**, choose the NPC initiative rule.
Close the fight before changing the run folder. If the old folder contains saved fights, choose
**Move fights and save** to keep them available. **Save without moving** leaves the files in the old
folder and takes those fights out of the list. If the folder or a rule changes in
`Campaign.md` after you edit it, Save waits: choose **Keep my changes**, or
**Discard** to take the file's value. **Edit run folder** on Encounters goes to this field
when Splat cannot use the folder.

Runs save as JSON. If an ordinary save fails, fix the cause shown in the message.
Splat tries again while the fight is open. The message clears when the save succeeds.

If the file changes on disk, Splat names it and waits.
Choose **Save as a new file** to keep both versions and continue in the copy.
To discard the outside changes, choose **Replace the file with this fight**,
then **Replace file**. You cannot undo this. If the file changes again before
you confirm, Splat keeps both versions and asks you to choose again.
If a copy or replacement fails, fix the cause and choose again. Splat never
retries either action on its own.

If the file is gone, choose **Save it again** or close the fight without it.

Undo keeps up to 100 steps, with Redo, while the run is open. They end when
you close the run or Splat. The fight itself stays saved.

For NPC initiative, choose identical NPC groups, individual rolls, one
group per side, or the encounter's initiative groups. **Roll NPCs**
uses the campaign's choice and leaves player totals in place. Use the arrow
beside it to change the rule for one roll.

Clear **Monsters at 0 HP leave the turn order** if dead monsters keep their
turns in your campaign. A fight uses the choice that was saved when it started.

## D&D Beyond combat sync

### Choose what goes to character sheets

**Combat sync** under **Fight options** is on by default for encounters in a linked
campaign. The fight keeps its own choice when you reopen it. With live
sync, linked players start from their sheets. Changes to current
and temporary HP, death saves, official conditions, spent spell slots,
Heroic Inspiration and supported limited uses can go back to those sheets.
Concentration, custom effects, initiative, inventory charges and notes stay
in Splat.

For a test or flashback, turn the encounter option off. The run then starts
from [Party and any starting values you set](sessions-and-timeline.md#starting-hp-and-rests).
In a run, open **Fight** and select **Start combat sync** for all linked players or **Stop sync**
to stop it for everyone. **Combat sync off** by HP means changes stay in this fight
even if the account says **Connected**. A narrow column says **Sync off**.
If the account says **Not connected** and the fight is waiting to sync, open
**Fight** and select **Connect D&D Beyond**.
Use **Edit** to check a player's values. This leaves the fight's sync setting
unchanged. An ended run can finish pending sync
work. If you continue the fight, sync resumes if it was on.

### Review conflicts and unsent changes

- **Sync read-only** means D&D Beyond allows reads for that character. Your
  changes stay in Splat. To change Maximum HP in a run, stop sync first.
- On the first read after starting, reconnecting or reopening Splat, an
  unchanged run value takes the sheet value. When you changed a value and
  the sheet differs, open the conflict and choose which value to keep.
- A sheet change to HP or conditions can remove Undo and Redo steps for that character.
  Steps that depend on the same change also go. Other characters keep their steps.
  The log names removed steps when an earlier action can no longer be undone.
- If the connection ends, **Unsent sheet changes** marks pending changes. Wait for sync
  before closing, or turn it off to cancel queued work. Requests already
  sent can still finish. Check the affected sheet before you repeat a rest or
  restore a character to life. Splat never repeats those requests automatically.
  Unsent spell slots and limited uses can be lost
  when you close the run.

Live writes have yet to be verified with an authenticated character.

[Back to the user guide](user-guide.md).
