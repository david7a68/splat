# Rolling from the stat block and the sheet

Status: built.

The DM rolls a creature's or a character's attacks, saves, checks and damage
without leaving the run, as in a tactics game. A stat block prints each action
whole, with its rolls in the line. A character's sheet shows its attacks as
**tiles**. In a run an action or a tile arms: each row shows the
chance to hit it, and a click on a row rolls against it. Enter applies the
damage in Amount. Players roll their own dice: a party member's
attack only targets the row, and the DM types what the player says. Outside a
run a tile previews. The numbers in tables (an ability, a save, a skill) still
roll.

The glossary names the two kinds of roll:

- A **standalone roll** in a run. It goes to the Log. It does not use the
  ability, spend a resource, or change a participant by itself.
- A **preview roll** outside a run, while the DM reads a definition. It changes
  nothing and is not saved.

## Principles

1. **Act on the rows.** An armed action targets roster rows, and its results show
   on them: the chance to hit, `10 damage`, or a save in the AC cell (ux-intent
   principle 4). The verdict of an attack is in the panel, in its largest text. Damage
   goes into the dock's Amount, and the dock applies it as it applies any typed amount.
2. **Nothing floats.** No card or popover covers text. The armed action's status
   and next steps are under its tiles.
3. **The printed text is the base.** A tile takes its numbers from the printed
   rules text (`splat::content::dice_text`): `Attack Roll: +4`, the damage groups
   of its hit, `Dexterity Saving Throw: DC 14`. Structured data is not consistent
   enough (114 of the 336 built-in creatures have no `attack_bonus:` line). A
   run's attack and damage changes are added.
4. **The DM decides.** Splat compares the total with the target's AC and says `Hit`
   or `Miss`. The DM rules on cover, a Shield spell and other effects with one press:
   `Make it a miss` or `Make it a hit`. A roll alone never changes HP.
5. **Players roll their own dice.** For a party member, a tile targets but does
   not roll; `Roll for them` rolls if the player wants. A save's character
   targets roll at the table, and the DM uses their half mark.
6. **Standalone rolls are history, not steps.** A roll is not an Undo step, and
   Undo never removes it from the Log.

## Tiles

In a stat block, each rules paragraph with an attack, a save DC or damage has a
row with its name and its roll, then the whole text, in printed order.
Spellcasting stays prose, with its spell links. A character's sheet shows its
attacks as tiles, on Party and in Lookup, with the rule in the tile's hover and
keyboard focus. A tile has an icon
(sword for an attack, shield for a save, fire for damage), its name, its number
in a run (Ctrl+1 to Ctrl+9 arm it), its numbers (`+4 · 2d4+2 piercing, 1d6 fire`
or `DC 12 Dexterity · 2d6 fire`), and, when the text says, where it lands and
what a save does (`Reach 5 ft`, `10-ft emanation · half on a success`). Damage
with a condition follows as `or 2d6+2 slashing` or `plus 1d4 slashing`. In a
run, a creature changed for the encounter shows the numbers Splat rolls (`+4 ·
1d6+3 slashing` for Attack +1 and Damage +1); hover adds the printed ones.

A right-click on a tile or on a number that rolls a d20 opens a menu under it,
headed with what it rolls (`Bite`, `Dexterity save`): `Roll`, `Roll with
advantage`, `Roll with disadvantage`, and, by a campaign rule that gives
advantage for inspiration, `Roll with inspiration (advantage)` when the
character has it.

### An attack

1. Click `Bite` (Shift: advantage, Ctrl: disadvantage), or press Ctrl+1. It is
   armed: its tile is marked, the panel stays on the attacker, and every other
   row shows the chance to hit it, such as `60% to hit`. Armed with advantage or
   disadvantage, the hint and each row say so: `With advantage. Click a target…`
   and `84% to hit · advantage`.
2. Click the target's row (Shift or Ctrl for advantage or disadvantage), or move
   the keyboard to it and press Enter. The attack and its damage roll; a natural 20
   rolls critical damage. The panel says `Hit · 17 vs AC 13 · 10 damage`, the row
   says `10 damage` and Amount has 10. Below AC the panel says `Miss · 11 vs AC 13`
   and Amount stays empty. A natural 20 hits and a natural 1 misses, whatever the AC
   is. If AC is unknown, the panel says `17 to hit`, gives no verdict and fills Amount.
3. `Make it a miss` (M) empties Amount. `Make it a hit` (I) puts the damage there.
4. Enter applies the amount in one step that the DM can undo, or ends a miss. The
   row shows `−10` beside its new HP until the next step. The action is no longer
   armed. `Bite again against Cinder Wolf 2` or Alt+Enter uses a normal roll
   against the same target. The line below says `Normal roll` or `Player rolls`.
   Advantage, disadvantage and inspiration apply to one attack. To choose a
   different mode or target, press the tile or Ctrl+1 and choose the target
   as in step 2. Enter applies the hit.
   `Stop`, Next turn or another row ends an
   attack before its damage, and the damage of a hit then waits on its row. Escape
   first leaves the damage there, and a second Escape ends the attack. When the DM
   applies the damage from the row, the attack is done too.

A right-click on a target row opens a menu under the row, headed `Bite against
Cinder Wolf 2`: `Roll`, `Roll with advantage`, `Roll with disadvantage`. For a
save it has the same choices for that creature's save; for a player's attack it rolls
for them. Shift+F10 on the focused row, tile or number opens the same menu, so
every choice in it, the inspiration reroll too, works from the keyboard.

### Damage that depends on a condition

The printed text can put a condition on damage: `or 6 (1d8 + 2) Piercing damage
if the target is Bloodied` replaces the damage, and `plus 2 (1d4) Slashing damage
if the attack roll had Advantage` adds to it. The run settles what it can tell:
the roll's advantage, and whether the target or the attacker is Bloodied. For
anything else, such as `if the goat moved 20+ feet straight toward the target`,
the attack rolls first. A miss asks nothing. A hit, or a miss that the DM makes a hit, opens a question
under the row before its damage rolls: `Which applies?`, `None applies · 2d6+2 bludgeoning`, the condition
with `2d8+2 bludgeoning` and `Cancel`. After `Cancel`, Enter asks again, or the DM types the damage. In the
built-in creatures, 16 attacks have such damage; 3 need the question.

### A save's damage

A save's damage is what a failure takes at once: the damage in the first
sentence after `Failure:`. Damage in a later sentence is another effect at
another time (`takes 10 (3d6) Acid damage at the start of each of its turns`),
so it is not rolled with the save; it stays in the tile's hover.  Older text without
the label uses the damage after the DC in its sentence, and never the damage
before it, which is the hit's.

One later form is read as a condition: `If the target has 20 Hit Points or
fewer, it drops to 0 Hit Points. Otherwise, the target takes 13 (3d8) Psychic
damage` rolls only for a target with more than 20 HP. `Roll damage` settles a
condition when every target gives the same answer. When they differ, or the
run cannot tell, the question opens under the first target's row, because one
roll of damage cannot be both. When the answer gives no damage, the rows say
`No damage · see the text` and Amount is cleared, so Enter cannot apply an
amount from before.

### Inspiration

No ruleset comes first. The engine runs inspiration contracts with the
parameters their rule entries give, and a campaign takes its rule from its
packages and notes (`splat::content::inspiration`):

- `dnd2024:glossary_heroic_inspiration` (SRD 5.2.1, Heroic Inspiration): reroll
  one die immediately after rolling it, and use the new roll.
- `dnd2014:inspiration` (SRD 5.1, Inspiration): advantage on an attack roll, a
  saving throw or an ability check, chosen before the roll. Its parameters are
  `expend: {timing: when_making_d20_test, grants: advantage, applies_to:
  [attack_roll, saving_throw, ability_check]}`.

With one such rule, the campaign uses it. With several, campaign settings shows
`Inspiration rule`, saved in `splat_rule_choices` under `splat:inspiration`. A
chosen rule that is gone, such as a deleted note, is no choice; the other
settings still load.
With none, a run offers no inspiration. A run keeps the rule it started with.

Only a player character with inspiration is offered it: by the synced D&D Beyond
sheet, or else by the last read of their sheet. The run remembers each spend, by
participant, in the run file, until D&D Beyond confirms that the sheet shows no
inspiration. A value that waits to be sent, or that a read-only sheet cannot
take, is not a confirmation. A synced sheet is sent `No inspiration` at once, or
when its sync next can take it (a sync that starts later, or reconnects). A read
that still shows inspiration is older than the spend and does not give it back;
after the sheet has shown none, a new grant counts again. A grant the DM made
in the panel that still waits to be sent is spent with it.

- **Reroll rule.** After the run rolls for a player (`Roll for them`, or a
  check, save, skill or dice from the sheet), a right-click on the row with the
  result shows `Inspiration: reroll one die` and each die of that roll: `4 on
  the d20`, `8 on 1d8+4 slashing`. Equal faces of one roll are one line, lowest
  first, at most 8. The new die stands, its keep and totals are made again
  (`Dice::reroll`), Amount takes the new damage, and the Log gives the old and the
  new face and only the roll that changed. On an attack, the damage rolls again only when
  the d20 begins or ends a critical hit. A save's damage rolled for a player is
  one roll for all of its targets: each target's row offers its dice, and the
  targets and half marks stay. The roll of an attack or a save stands only while
  the same action is armed against the same targets; `Stop`, a change of targets or
  a selection by the keys ends it for good. A new die of the damage keeps the DM's
  `Make it a hit`; a new d20 gives a new verdict. The next step of the run that succeeds
  (an applied amount, Next turn) ends the chance to reroll.
- **Advantage rule.** The tile, number or target menu offers `with inspiration
  (advantage)`; the roll has advantage and the Log says inspiration was expended.
  It pays for one roll: the armed action's next roll has no advantage from it.

### A save

1. Click `Ember Burst`. Click each target or move to it with Ctrl+Up or
   Ctrl+Down and press Space. Include the caster if the spell catches them.
   Click or press Space again to remove a target and its save, even the last one.
   A creature with a known modifier rolls at once. The row menu can reroll
   with advantage or disadvantage. Record a player's or missing save there.
2. A success can mean half damage, rounded down, or no damage. If the rule
   is unclear, wait for the DM to choose full, half or no damage.
   A new save changes only that row's mark. The row menu also has `Save made`,
   `Save failed`, `No damage` and `Full damage`.
3. `Roll damage` makes one roll for all targets. Each row shows its share,
   such as `Saved · 1 damage (half)` or `Failed · 3 damage`. Click a mark or
   press H to change it. For one target, Amount shows the exact share. For
   several, Amount gives the full damage before halving. The DM can type a
   replacement. A damage reroll replaces Amount, also a typed one, and keeps the marks.
   If damage depended on a condition, changing the targets clears that roll.
   Selecting another row outside the action also clears the roll.
4. Apply or Enter finishes the save. The tile disarms, and the rows show their
   AC again and the change of their HP. The panel and the dock go back to the caster.
   Undo of the damage arms the save again as it was, with each save, the
   damage in Amount and each row's result.

### A player's attack

A party member's tile targets without rolling: click the row, then type the
damage the player says, and press Enter. M records a miss and I a hit, and both start
a spell that needs concentration. `Roll for them` rolls
instead.

### Checks, saves and skills

A number in a table rolls at once in a run, and its result shows on the
actor's row. Outside a run, a tile or a number previews: its result shows beside
the action or the number, and nothing is saved.

## Engine and data

- `Dice` has keep-highest and keep-lowest (`2d20kh1`, `2d20kl1`), so advantage is
  an ordinary expression. The dock's dice field accepts it too.
- `rolls::make` rolls an action: an attack and its damage, a save's damage, or a
  single d20 or dice roll, with the run's changes. Each roll keeps
  every die, which were dropped, the natural d20 and the total; the Log line and
  the row's result are made from it.
- `Run::record` writes a roll's Log lines outside the steps, so Undo keeps the
  lines and never repeats the dice.
- The run keeps the armed action (`Armed`), each save (`saves`) and the words of a
  row's own roll (`badges`). An attack has three stages (`Stage`): it aims, it is
  rolled (`Strike`: its row, verdict, total and damage), or it is done and keeps
  its target for the next attack. An attack or a
  save has an id (`Armed::id`), and its number (`Run::numbers`) has the same one, so
  neither can name an old one. On another row the action is another attack, with
  another id. The change of a row's HP comes from the last step.
- Next turn, Escape or `Stop` disarms. The step that applies the damage of an armed
  action keeps the action as it stood (`Cast`), so Undo gives it back and Redo ends it
  again. The step that casts a spell names the attack or the save (`Step::spells`), so
  after Undo of that step the damage starts the spell again.
- `no_order_of_acts_deals_a_number_twice_or_without_its_spell` plays 20,000 acts in
  random order and compares the run with what a person at the table would remember.
- Results are kept by the row's place in the roster. Rows join only at its end,
  and only Undo of their arrival takes them away, so a place is one participant
  for as long as it shows a result. A move changes the turn order, not the
  places.
- While an action is armed, the panel and its D&D Beyond sheet stay on the actor,
  so a player's tiles and `Roll for them` stay when the dock moves to the target.
- `dice_text` marks a damage part's condition (`When`: its words, and whether it
  replaces or adds); `dice_text::resolve` picks the parts whose conditions hold.
- `rolls::actions` is the one list of an entry's actions, remembered by its text,
  so a frame that draws the same text parses nothing. A tile's number is its
  place in the whole entry's list, in every section and in a searched sheet, and
  Ctrl+number arms from the same list. Spellcasting is not in it.
- Chips come from `rolls::chips` over the rules text: each paragraph with a
  run-in title, skipping printed quotes, tables and headings. A test checks every
  built-in creature: each `Attack Roll:` and each damage group is found.

## Transitions

What each event does to an armed action, the results on the rows, a save's
rolls in the AC cells, and Amount. Where Amount is left or cleared, a number
that is not applied waits on its row: [A number is never lost](../design-system.md#header-and-selected-participant).
The tests are in `src/encounter_run/rolling.rs`.

| Event | Armed action | Results on rows | Saves in AC cells | Amount and targets |
| --- | --- | --- | --- | --- |
| Arm (tile, Ctrl+number, menu) | This action; the panel stays on the actor | The last action's go; each row shows its chance | Go | The actor is selected |
| Roll against a row (attack) | Rolled: it aims at no other row | That row shows its damage. The chances go | — | The row is the target. Amount has the damage, and is empty for a miss |
| `Make it a miss`, `Make it a hit` | Stays rolled | The row's damage goes or comes back | — | Amount is empty, or has the damage. A typed amount stays for a hit |
| Click or press Space on a save's target | Stays armed | Shows its share when Amount has damage | Its save until removed | The row joins or leaves the targets. The last target stays |
| `Roll damage` (save) | Stays armed | Each target: what Enter gives it | Stay | Amount has the damage |
| Enter, attack | Done. `Bite again` offers a normal roll against the named target or waits for a player’s roll | The change of HP, until the next step | — | Cleared. One Undo step, or none for a miss. The target stays |
| Undo of an attack's damage | Rolled, as it was | Its damage again | — | The target as it was, and the damage in Amount, also when it was applied from the row |
| Apply or Enter, save | Disarms | The change of HP, until the next step | AC returns | Cleared. The caster is selected. One Undo step |
| Undo of a save's damage | The save again | What Enter gives each target again | Back | Targets, halves and Amount as they were (beside Lookup or Notes, Amount stays empty, as after every step) |
| Undo of a hit that the DM typed beside the action | Goes on. A save waits behind `Resume` | Unchanged | — | The words, targets and halves of that hit |
| Undo of another step | Unchanged | Unchanged (rolls are history) | Unchanged | — |
| Another row, by click or key | An attack that is rolled or done ends | The damage of a hit waits on its row | — | The new row |
| The next action | That action | The last action's go | Go | The actor is selected |
| `Stop` or Escape | Disarms | The damage of a hit or a save waits on its rows | Go with the action | Cleared. The actor is selected |
| Next turn | Disarms | Go | Go | Cleared |
| Undo of Next turn | Stays disarmed | Stay away | — | — |
| A row moved (tie order, an arrival moved before) | Unchanged | Stay with their participant | Stay | Unchanged |
| A row taken away (Undo of its arrival) | Ends if it was the actor's | That row's go; others keep theirs | That row's go | That row leaves the targets |

## Later

- Keyboard: a key to step through target rows while an action is armed.
- A situational bonus, such as Bless.
- Gaining or giving inspiration.
- Damage at a later time, such as at the start of each turn, as its own roll.
- Recharge: `(Recharge 5–6)` rolls a d6 against the range.
- Multiattack: one press for all of its attacks. Its structured data has at
  least three shapes.
- Clearing the targets at or above the DC, for features that do no damage on a
  success.
- Reminders of conditions that can change a roll. These need a table of which
  conditions affect which rolls, and come close to a ruling.
- Upcast spell damage.
- Sending rolls to the D&D Beyond game log, opt-in. The write path still needs verification.

## Out of scope

Automatic damage, resistance and condition
rules, spending resources, 3D dice and sound, and a player-facing view. These
belong to automatic combat resolution, which remains later work.
