# World and house rules

Status: built, except event types, `every` on a mark at a value, and a value's free-text line. Those three are
proposals. The test case is the Heralds of the End notes (`40-59 Campaigns/42 Heralds of the End` in the vault).
They are early, so this design takes their shape and not their numbers. The
[design system](../design-system.md) has the look and the words of Trackers. [World data](world-data.md) has the
later design of world notes, and [World and rules: later](world-and-rules-later.md) holds what this design defers.

## Summary

- **Name.** The feature is called **World** in the app. "Setting" already means the **Settings** page
  and the campaign's stored options.
- **Prose comes first.** A note with no Splat fields works in Splat, with no change to the file.
  Structure is optional, and the DM adds it one table or number at a time.
- **Splat records and rolls. The DM rules.** Splat never applies a house rule by itself. It shows what
  is due, rolls when asked, and records the result with an undo. This is
  [principle 7](../ux-intent.md).
- **No scripts and no new owner.** A world is ordinary campaign content. Custom rules are `rule`
  entries with closed, typed data.
- **Definition and state stay apart.** A note says what a tracker is. One campaign file says what
  happened to it. This is the same split as encounter template and encounter run.
- **A stated limit beats a rule for a rare case.** Protection against silent data loss stays. Replay
  corners, crash windows and long voyages get a sentence and not a mechanism.
- **Build order follows the campaign.** The Tournament comes first.

## The model

```mermaid
flowchart LR
    subgraph Notes["Definitions: notes"]
        W[World notes and entries]
        T[Roll tables]
        H[House rule notes:<br/>trackers, day marks, event types]
    end
    H -- "in play" --> P[Trackers view<br/>and Due list]
    T --> P
    P -- "the DM acts" --> L[Trackers.md<br/>the ledger]
    TL[Timeline.md] -- "day count" --> P
    W --> LK[Lookup, Reader, encounters]
```

The 12 concepts:

| Concept | One line | Phase |
|---|---|---|
| World note | A plain Markdown file that Splat reads | 1 |
| Roll table | An existing table with a one-line marker above it | 2 |
| House rule note | A `rule` entry that holds members | 3 |
| In play | The manifest's list of active house rule notes | 3 |
| Tracker | A named number, defined in a note | 3 |
| Quick action | A named click that makes one or more linked changes | 3 |
| Mark | A value or a day that raises a notice | 3, 6 |
| Due list | The open notices | 3 |
| Ledger | `Trackers.md`, the history of every tracker | 3 |
| Event type | A campaign's own kind of Timeline event | 4 |
| World entry | A note with an identity. `npc` and `location` have behaviour | 5 |
| Campaign clock | Hours computed from the Timeline | 6 |

## World notes

A **world note** is any Markdown file in the campaign folder with no `splat_` field, unless Splat owns it
for another role: a session note (`session_id`), `Timeline.md`, `Trackers.md`, a session template, a file
under `Recordings`, or anything in a folder whose name starts with a dot. The test is the file's role and
not its folder, because a session folder can be `.`. A world note is not an entry. Its path is its
identity. World and Lookup let the DM edit the formatted text of plain notes and world entries in place.
An editable World entry shows its fields even when empty. The DM can change the status, stat block,
place, home base and groups in the reader. Each field change has its own Undo.

- **Search.** Lookup and the World page search names, headings and body text. A heading is its own
  result: "Gate Mechanics › Reliability".
- **Past play.** Lookup also searches session notes and transcripts, in their own result group.
- **Links.** The Reader follows `[[Verori]]`, `[[Gate Mechanics#Reliability]]` and
  `![[Undercroft Map.png]]`, by shortest path, as Obsidian does. A link to a UUID filename opens that entry.
  If a link matches two files, the Reader shows both and does not guess.
- **Mentions.** A note lists the sessions and notes that link to it or name it as whole words.

Mermaid blocks and fenced tile maps show as code. Splat does not draw them.

## Roll tables

A one-line marker above an existing table makes it rollable. The table stays where it is, and it stays
the only copy. This works in any note, so `Undercroft Tables.md` needs no frontmatter.

```markdown
<!-- splat:rolls key=gifts dice=1d6 -->

| d6 | The crowd throws |
| --- | --- |
| 1 | ... |
| 2–5 | ... |
```

- The first column is a value or a range: `2–5` or `2-5`.
- `dice` is a `Dice` expression. A gap or an overlap is an error on that table only.
- `key` is unique in the campaign.
- Every table has **Roll** and a box for a typed result, because players like to roll their own dice.
- In a run, a roll goes to the run's log with the row's text, on the run's dice, and the run's Undo takes
  it back (`Command::TableRoll`). Outside a run, the result only shows.
- A row has no effect by itself.
- Loot names a table by its key. `Roll 2× gems` in an encounter's `## Loot` list, or in the `Loot` term at the end
  of a roster row's or group member's Changes, rolls on the campaign's `gems` table. These rolls use
  `Command::Loot`, which still works after the run ends. The run keeps each line's results by its place, so two
  lines on one table have their own, and the log has a line for each roll.

This is a marker of its own because `splat:table` needs a key per row and an `order` list, which is too heavy for
a table a person writes.

## House rule notes

A **house rule note** is a `rule` entry with `implementation: splat:house_rules`. It reuses the Library's
Rules section and **Copy to…**, and the document stays one document. A world note becomes a house rule note when it has
these properties and a folded Splat data callout at its end, and it is then put in play. **New tracker** in
Trackers writes to a campaign house rule note in play. If there is none, Splat makes one and puts it in play.
**Make a house rule note** in **Campaign → Rules and runs** starts one with an example tracker.

When the YAML block that holds the trackers contains a comment, use **Open note** to change
definitions. Splat leaves the block untouched, including on Undo. Otherwise a tracker owns the
lines from its key up to the next key, including any blank lines. Editing rewrites just that tracker
and keeps unknown fields. Undo of a deletion puts the original lines above the next surviving
tracker or at the end of the list.

````markdown
---
splat_schema: 2
splat_id: 8d20…
splat_kind: rule
splat_name: Tournament
---

The note's own text.

> [!note]- Splat data (edit in Splat)
> <!-- splat:yaml path=splat_members -->
>
> ```yaml
> trackers: {}
> ```
>
> <!-- splat:yaml path=splat_rule -->
>
> ```yaml
> mechanic: heralds:tournament
> mode: augment
> implementation: splat:house_rules
> parameters: {}
> ```
````

Members live under `splat_members/{trackers,day_marks,event_types}`. Splat writes them as one `splat:yaml` block
in the callout. A DM can also write a block for one part, such as `splat_members/trackers`, anywhere in the body.
Each field has one place, because the reader rejects two blocks that give the same field.

**Keys are plain words.** `tracker: favor`, `table: gifts`, `type: gate_trip`. A key is unique across the notes
in play. A duplicate is a visible error on both members. A word that resolves to nothing is an error on
the member that uses it. So no key lowering or rename logic is needed, and the ledger stays readable.

The limit: two packages cannot both use one word. **Copy to…** does not track these words as dependencies.
After a copy, a word with no target is a visible error. It cannot leak private content, because it is only
a word.

**Validation.** `splat_campaign::trackers` checks members with closed serde types. Each member is checked alone, so a
bad one is reported and the others still work.

## In play

```yaml
splat_in_play:
  - {id: 8d20…}
```

A house rule note can be read whenever it is available. Its trackers, marks and event types are active only
when it is **in play**. Selecting a package must not start its clocks, so this is separate from
`splat_packages`. These are plain entry references, so the dependency visitor already sees them. **Campaign →
Rules and runs** has a switch for each note.

When the Tournament ends, the DM turns its note off. Its history stays, and its notices stop. The limit: a
note turned back on shows the periods it missed, and the DM dismisses them.

## Trackers

A **tracker** is a named number. Its definition is in a note, and its history is in the ledger. The whole
Tournament is in [the example](world-examples/heralds-tournament.md). This part of it shows every field:

```yaml
seals:
  name: Seals
  per: [Party, Old Guard, Keyring, Convicts]
  start: 0
  min: 0
  pin: true
  quick:
    - {label: Take seal, add: 1}
    - {label: Lose seal, add: -1}
  marks:
    - {at: 1, say: First seal. The party reaches level 2. A rival uses its 1-2 seals group.}
    - {at: 3, say: Third seal. The party reaches level 3. A rival uses its 3 seals group.}
```

| Field | Meaning |
|---|---|
| `name` | Required |
| `start` | The first value. A number, or a map from `per` word to number |
| `min` | A hard limit. A quick action that would pass it is blocked, and it says why |
| `goal` | Draws progress and blocks nothing, so the race clock can pass 120 |
| `per` | Give each line a different name. Each line has its own value. With no list, there is one value |
| `pin` | Show under **Pinned** in the Trackers view. The others wait under **More trackers** |
| `quick` | Named actions, so the DM clicks a meaning and not an amount |
| `marks` | Values that raise a notice |

Proposed: every value also has one line of free text beside it, with no field needed: "Coming for the party",
"Operator Rohan, missed 1", "Mirror Maze, Library". The DM changes it, and no rule reads it.

**Quick actions.**

Give each action a different label within its tracker. A repeated line name or label blocks
only that tracker until you rename the duplicate. Use exactly one of `add`, `set` or `changes`.
A `changes` list needs at least one entry. Other trackers can use the same line names and labels.

| Field | Meaning |
|---|---|
| `label` | Required |
| `add` | A number, a dice expression, `ask` or `-ask`. `-ask` subtracts what the DM types |
| `set` | A number |
| `changes` | Several changes, to this or other trackers. They undo as one |
| `table` | Also roll this table. The row's text is recorded with the change |

`Collect soul` moves the clock and fills the jar in one click:

```yaml
- label: Collect soul
  changes: [{add: 10}, {tracker: souls, add: 1}]
```

An action writes one file, so it cannot be half written. Its result has **Undo: <label>** and **Add to Timeline**.
**Add to Timeline** is a second act: it makes a Major event with the action's label in the session being played,
through the normal Timeline add and with the Timeline's own Undo. Undo of the tracker action leaves that event.

A quick action with a `table` rolls on its own dice. The ledger keeps the roll and its row, and the run's Log does
not, because one file owns one fact. A roll from a table's own **Roll** button in a note is a step of the run.

**Limits.** A tracker counts. It does not know who the operator is, enforce one roll per round, or open a gate.
A bought-in rule never changes a quick action's numbers.

## Marks and the Due list

A **mark** raises a notice when a value rises past it. Marks never act.

| Field | Meaning |
|---|---|
| `at` | A value. A repeating step (`every`) is a proposal |
| `say` | The text of the notice |
| `tables` | Tables to roll, with a **Roll** button on the notice. A table can name its rolls, `{table: rival_track, for: [Old Guard, Keyring, Convicts]}`: each press rolls for the next name, and the result starts with it |
| `changes` | Proposed changes, shown on the notice |

Give each mark on a tracker a different `at` value. If a value repeats, Splat uses the first mark
and reports the value and note. Each table key can appear once on a value or day mark. Repeating
a key stops that tracker or day mark until the DM removes the duplicate. Put all names for a
table in one `for` list. Two tables with different keys can share a heading.

The **Due list** holds open notices, oldest first. Each row names its instance: "Old Guard: First seal". Each row has its words, then
one line of actions that ends with **Done**. Proposed `changes` show with a box each, ticked; **Done** applies
the ticked ones and finishes the notice, as one entry. **Dismiss**, in the row's menu, clears the row and
applies nothing. A notice
stays open until then, including after a restart. A table's roll results are listed under the notice. A roll
button names its table by the table's heading, never by its key.

A Due notice is not a turn reminder. A reminder belongs to one participant of one run and is in the run file.
A notice belongs to the campaign and is in the ledger. A mark never makes a
reminder.

**Identity.** A tracker's notice is the change that crossed the mark, plus the mark's value. So undoing the change
removes the notice with no extra rule, and removing an old crossing cannot clear a different one. A notice
fires on each upward crossing, so a reset activation warns again.

**Limits, stated:**

- Retuning `at` can raise notices for past crossings. The DM dismisses them.
- A mark does not fire when a value falls.
- "Whichever comes first" gives two notices, and the DM dismisses the second.

## The ledger

History is in `Trackers.md` in the campaign's root. It is not in the session folder, because changing that folder
moves no files, and values would silently reset. This is its whole schema:

```yaml
---
trackers_version: 1
changes:
- id: c-1a2b3c4d
  tracker: seals
  for: Old Guard
  add: 1
  session: 070eca36-331c-46cc-b5a6-32a6e35265da
- id: c-5e6f7a8b
  tracker: favor
  add: -1
  use: u-77aa01
  roll: "1d6: [4]"
  row: A healing potion
- id: c-6f7a8b9c
  notice: {change: c-1a2b3c4d, at: 1}
  roll: {table: rival_track, for: Old Guard, value: 4, row: Takes a seal.}
  session: 070eca36-331c-46cc-b5a6-32a6e35265da
- id: c-7a8b9c0d
  notice: {change: c-1a2b3c4d, at: 1}
  done: true
  session: 070eca36-331c-46cc-b5a6-32a6e35265da
notes:
  seals/Old Guard: Coming for the party
---
```

A day notice's entries name the day mark and the day: `notice: {mark: month_end, day: 32}`.

`changes` is one ordered list of acts. An act is a tracker change, a roll on a notice, or the end of a notice
(`done` or `dismissed`, with the changes it applied). A notice's state is not stored: a notice is open until
an entry ends it. So removing an entry gives back what it replaced. An entry holds the old value only where
that cannot be worked out: `was` on a `set`.

A tracker change has exactly one of `add` and `set`. Each amount must fit between −2,147,483,648 and
2,147,483,647. The running total uses 64 bits. A notice entry has exactly one table roll, `done: true`
or `dismissed: true`. Splat refuses to write a ledger with conflicting actions. It keeps extra properties
on the ledger and its entries.

A change can also have `for`, `why`, `roll`, `row`, `use` and `session`. `why` is the quick action's label, so the
history can name the act after a restart. `use` joins the changes of
one press, which undo together.

- **The value is a plain sum.** It is `start`, then every change in ledger order. Limits apply at the click and
  never in replay. A value below `min` shows as a problem. So a change that the DM forced stays exactly what
  the DM entered.
- **Moving a Timeline event never changes a value.**
- **Tuning.** Editing `start` corrects the past. To change a value from today, the DM adds a change. The history
  shows the start value at its top.
- **Undo.** The result of an act has **Undo: <label>**. It takes the act's entries out of the file. Undo of an entry
  that raised a notice removes that notice. Redo restores the entries in place, including the original rolls.
  An event added to the Timeline has its own Undo. History ends on campaign change or close.
  When a later change needs the act, Undo refuses with its reason, and **Review delete…** offers to delete both.
- **History.** A tracker's history shows in the house rule note's reader. There **Delete tracker change** takes an
  entry out of the ledger, with Undo and Redo. It takes the others of its press and the entries of each notice it raised,
  so no entry is left naming a notice that is gone. Before deleting two or more entries, show what each changed and its session.
  Delete writes nothing when the entry changed or is gone on disk. Its Undo puts each entry back after the entry it
  followed, so acts made since keep their places. Neither reverses later spending that relied on the old value.
- **Ctrl+Z in a fight** is the run's Undo and never takes back a tracker change. Beside Trackers the run's letter
  keys are off, as beside any Lookup view. A digit goes to Amount.
- **Repair.** A row for an unknown tracker or word stays in the file and shows in a problems list. The DM fixes
  it with find and replace, because the keys are plain words. The Trackers view lists every problem at the end of
  its scroll area; a house rule note's reader lists its own: a definition that cannot be used, and a value below
  its `min` with the tracker, the value and the `min`.
- **Saving.** An act reads `Trackers.md` as it is on disk at the press, and writes it with the shared atomic write and
  its outside-change check. There is no merge: an outside edit stays, and an Undo whose entries changed on disk
  writes nothing. A save that fails records nothing and says so.
- **The Timeline stays the story.** A race makes dozens of changes, and they do not go on the Timeline unless the DM
  presses **Add to Timeline**.

## Event types

This section is a proposal. A campaign needs its own Timeline events: a gate trip, a seal taken, a call home.

```yaml
event_types:
  gate_trip:
    name: Gate trip
    icon: door
    marker: A team goes through a gate to another world.
```

`name` is required. `icon` comes from a closed list in `design::icons`, with the Major event star as its default.
`marker` is one sentence that tells the LLM when to suggest this type.

**The file.** An event stores `kind: event` and `type: gate_trip`. `Kind` stays a closed enum, because an
unknown `kind` makes the whole file unreadable. An unknown type shows its raw word on a working row.

**The version.** Splat reads and writes `timeline_version: 3` only. A custom type does not change the version.

**The page.** Custom types are under **More…** in the Add row, so the row stays short. They count as Major events
in the filters, and search finds them by name. **More… → New event type** asks for a name and an icon, and it
writes to `Rules/Timeline Events.md`, a house rule note that Splat creates and puts in play. This follows
`Rules/Encounter Initiative.md`, and it refuses to overwrite another note at
that path.

**Markers.** Processing adds one line per in-play type with a `marker` when it sends the instructions, so a prompt
the DM edited still gets them. A marker reads `kind="event" type="gate_trip"`. These words reach the LLM only
when the DM selects **Process**. `Event`'s word and icon come from a lookup, and sites that do not use it yet
show "Major event".

Old events keep their name after a note leaves play, because the note is still available. A type never moves the
clock except through `duration`, and it never changes a tracker.

## NPCs and locations

A note gets an identity when something needs to point at it. Choosing a type under **Give this note a type** adds these properties, and the body
does not change.

```yaml
---
splat_schema: 2
splat_id: 5b7e…
splat_kind: world
splat_name: Gravel
splat_type: npc
splat_status: alive
splat_stat_block: dnd2024:creatures/goblin_boss
splat_in: 9c1f…
aliases:
- Champion of the Red Seat
---
```

The properties are flat, so Obsidian's Properties view can edit each one. In the note model they are the
`splat_world` fields `type`, `status`, `creature`, `in` and `aliases`.

| Property | Meaning |
|---|---|
| `splat_type` | A free word. It only groups the World page. Fields give behaviour: see [World data](world-data.md) |
| `aliases` | Other names for search and mentions. This is Obsidian's own property |
| `splat_in` | The place this is in. A location's `splat_in` builds the tree, and a loop is an error |
| `splat_status` | A free word, kept in the note. The page has a control for it. A different status per campaign needs a campaign copy |
| `splat_stat_block` | The stat block. An NPC is not a creature entry, because many NPCs have no stats and many share one |

**Create at the table.** Lookup always shows **New NPC** and **New location** for the typed words, in a fixed row outside
the scrolling results, because a name can also match unrelated prose. That is 3 interactions: open, type, press.
An unresolved link in the Reader offers the same two actions. The note goes to the folder that holds most
entries of its type, or to `NPCs/` or `Locations/` when the campaign has none. See [World data](world-data.md).

**In a fight.** While a run is open, the reader of an NPC or a creature has **Add to fight**. With no run open it has
**Start fight**, which saves an encounter named `Fight with <name>` with the party and the NPC. An NPC with no stat
block joins through the form for a made-up creature. A team of rivals is an encounter group.

**Locations.** A location's page lists the places inside it and the NPCs there. The Timeline's `place` field suggests
locations but stays plain text. An event's detail panel links to the location when the text matches exactly one name or
alias.

**Generating an NPC.** Lookup has **Generate NPC**, which rolls a name and three attributes: look, manner and want. It
writes nothing until **Save NPC**, which uses the same path as **New NPC** and adds the attributes as the note's text. The
words come from the campaign's marked tables (`npc-name`, `npc-look`, `npc-manner`, `npc-want`), because only the
campaign knows how its people are named. A part with no table uses a built-in list. Generating anything else, such as a
location or an encounter, stays out of this design.

**Not in this design:** relationship graphs, other generators, per-player knowledge, and bulk import. People in the notes' tables
stay there until the DM wants a page for one, and search finds them.

## The campaign clock

A campaign has one clock, counted in **standard hours**, whatever world the party is on. It is computed from the Timeline
list and is never stored. A standard day is 24 hours, a month is 30 days and a year is 12 months. A world that differs
can add a field later. In Heralds, a standard day is a day on Thaorivel. There is no time dilation, and adding it later
must not change this clock.

| Event | What it does to the clock |
|---|---|
| First `Day` | Starts Day 1. Durations before it do not count |
| Later `Day` | Marks the day just reached if a duration ended at midnight. Otherwise starts the next day |
| Long rest, short rest | Adds its `duration`, or 8 hours or 1 hour if that is empty |
| Any other event | Adds its `duration`, if it has one |

- **Reading `duration`.** It stays a text field. Splat reads a number, or `a` or `an`, and `minute`, `hour`, `day`, `week`,
  `month` or `year`, singular or plural. It adds exact durations and shows whole hours, so three 20-minute events make one hour. If it
  cannot read the text, such as "a few hours", the clock does not move and the row says so.
- **Day and time.** Each heading starts a day without a stated hour. Count elapsed time from the start of the
  day. After a duration, show the time too. Travel of "1 day" from Day 1 ends at Day 2, 00:00. The next
  heading marks Day 2. Another heading starts Day 3.
- **Shorter time** stays where it already works: rounds in a run, and the race clock as a tracker. A run does not move
  the clock, because a fight is minutes.
- **If `Timeline.md` cannot be read,** or a Timeline edit waits while its file changed, no day notice shows and an act
  on one writes nothing. Trackers gives the reason and `No day mark shows until the Timeline is read.` Marks at a
  value still show and act.

**Day marks.** A mark can use the day count, with `at` or `every` in days:

```yaml
day_marks:
  month_end:
    name: End of month
    every: 30
    from: 2
    say: Move the rival powers. Roll Instability if chaos has begun.
    changes:
      - {tracker: charges, for: Verori, add: 600}
      - {tracker: rp, for: Verori, add: 5}
```

`at: 721` means the start of Day 721. `every: 30, from: 2` means Day 32, Day 62, and so on, so `from` sets where a schedule
counts from. Heralds uses it because the campaign's first day is the Tournament and not Year 1. With no `from`, a
schedule counts from Day 1, the clock's first day. A day mark has no line of its own, so each proposed change names its
`tracker`, and `for:` names the line of a tracker with `per`. `name` is the row's name; with none, the first sentence of
`say`.

A day notice is not stored: it is open while the day count has reached its day and no ledger entry ends it. So a day
that passed while Splat was closed shows at the next start, and a clock that goes back takes away a row whose day is
no longer reached, while a `Done` already in the ledger stays. Splat works the rows out again when the day count, the
definitions or the ledger change, never in each frame. An act reads the Timeline again at the click: when the day
changed, it writes nothing and says so.

Repeats of one mark are one row: "3 days due. Next: Day 32", with **Done: Day 32** (it ends the oldest day) and
**Dismiss 3 days of End of month**. A done period stays done, and moving a
boundary does not reverse its income. An overdue item uses today's values. An
8-month voyage is one Travel event and 8 presses of **Done**. Do not schedule daily changes.

## Interface

**World** joins the sidebar between Timeline and Party. It answers: "What is true in this world?" It has one list of notes
and entries, grouped by world `type` and then by folder, and the Reader.

**Trackers** answers: "What is due, and what are the numbers?" It is a view of the Lookup panel. **Ctrl+T** shows it, and
Ctrl+T again shows what Lookup showed before, or closes Lookup. It holds the Due rows, then the pinned trackers in the
note's order, then **More trackers**, so what is due is in view when it opens. A tracker with `per` has one line for each
name. The rail shows `Due N` on every page while a notice is due. The run has no tracker part of its own. The DM screen
has tiles for what is due and for quick actions. A secret number is secret because it is not pinned: Splat has no view for
players.

## Coverage against Heralds

**The Tournament**

| Rule in the notes | How Splat holds it | What stays with the DM |
|---|---|---|
| Crowd Favor, gift table | Tracker, roll table | Awarding Favor |
| Race clock, bells, flood | Tracker with marks and `goal` | Flood effects on the map |
| Souls | A tracker, linked by **Collect soul** | Whether a creature has a soul |
| Seals and levels | `per` tracker with marks | Seal sources, in its note line. Stolen seals. Levels in D&D Beyond |
| Rival Track, wandering, loot | Roll tables, named on each bell | Applying the result |
| A rival arriving | The encounter group for its seal count | Which seal count applies, and timing |
| Practice Ring | A tracker, with Operator in its note line | Who touches the controls, and when it opens |
| Final score | Elapsed time, souls and Favor are separate trackers | The sum: elapsed − 15 × souls (up to 5) − 5 × Favor |
| Initiative | `splat_rule_choices`, which exists today | None |

**Year 1 and everything else**

| Rule in the notes | How Splat holds it | What stays with the DM |
|---|---|---|
| Powers, history, naming, treaties | World notes | All of it |
| Gate rules | World notes, roll tables where there is a table | Applying them. The forced-trip roll is a list today and needs a table to be rollable |
| Fuel, research points | `per` trackers, by power | Fuel by place and type, in note lines |
| Income | `month_end` | Moving rival powers |
| Noise, Instability | Trackers, a mark, and a day mark | The roll and its results |
| Tech Tree | Prose, with a tracker for research points | Who has what, until unlock lists |
| Normal Magic | Found by search | Applying it, until amendments |
| Soul jar leak | Prose, with a tracker per jar | The arithmetic, because daily changes are not scheduled |
| Home's calls | A day mark and an event type | What a missed call costs, which the notes leave open |
| Days on other planets | The planet's note | What the hour is |

## Alternatives rejected

| Alternative | Why not |
|---|---|
| Lua, WASM or another script language | The design already rules out package code. It cannot be explained to a DM, and it invites Splat to make rulings |
| Parse rules out of prose | The design rules this out, and a wrong guess would be silent |
| A new `setting` owner next to package and campaign | A third owner adds rules and no ability |
| One file per tracker and table | It forces the DM to split `Gate Mechanics.md` into dozens of files |
| A frontmatter schema for NPCs and places (race, age, goals) | Nothing in Splat would read those fields |
| Store state in `Timeline.md` | A race makes dozens of changes, and the Timeline must stay readable as the story |
| Store current values, not a history | Undo across sessions and an honest record would both need another store |
| A separate run tracker store | It needs a second undo, frozen definitions and rules for mixed actions, to give the Practice Ring what a plain tracker gives |
| A tracker panel of its own, beside Lookup and Notes | A third thing would want the one space beside a page. It would need a second rule for which shows, and it would hide the run's stat block more often |
| A tracker action as a step of the run's Undo | A step there that changes `Trackers.md` cannot be kept true after an outside edit |
| Due rows in the session's plan | A notice would show in two places, the plan and the view, with two sets of controls |
| One action writing the ledger and the Timeline | It needs a recovery protocol for a rare crash window. A second click is honest and cannot half fail |
| A new `Kind` variant for custom types | It touches every use of `Kind`, and an unknown value could stop the file's parse |
| Namespaced `#` member keys | They need lowering, self-reference rules, keys on copy and rename support, for a conflict that one DM can see and fix |
