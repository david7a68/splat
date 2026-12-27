# Splat UX intent

Use this brief to decide what the DM needs. The [design system](design-system.md)
sets the layout and interaction rules. [Development](development.md#gui-tests)
explains how to check the app.

Start with session preparation (W11), live play (W14) and the task you are changing.
Each workflow lists the checks that apply to it in [section 8](#8-design-targets).

## 1. Product intent

**Splat helps a Dungeon Master (DM) prepare and run a D&D 2024 campaign.**
Characters and places can matter as much as combat. A whole evening can pass
without a fight. The DM keeps campaign notes in local Markdown files, often in
an Obsidian vault, and can edit them by hand between visits to Splat.

**The DM makes the rulings.** Splat records the outcome of attacks, conditions
and death. Players manage their own characters. A virtual tabletop with tokens,
map geometry and automatic combat resolution is outside the scope of the app.

**The user.** One DM, working alone on one computer. The campaign can be local
or linked to D&D Beyond, where players can keep their own sheets.

The same DM divides attention differently at the desk and at the table.

| | Desk (between sessions) | Table (live session) |
|---|---|---|
| Attention | On the screen | On the people. The screen gets short looks |
| Time | Long, calm, chosen by the DM | Seconds, while someone talks |
| Interruption | Rare | Constant |
| Task | Read, author, compare, decide | Find state, record a change, look one thing up |
| Failure cost | A small delay | The table waits, and the DM loses the thread |
| Density need | Reading, scanning | Glanceable |

## 2. Workflows

### W1. Run combat, turn by turn

At a glance, the DM needs to know whose turn it is, who goes next and who is
hurt. Several times a round the DM changes HP or conditions, checks a creature's
actions and advances the turn.

Try a crowded fight with more than 12 participants, several conditions and a
spellcaster with a long list of actions. Check that the DM can read a spell,
apply its effects to a different creature and find the next turn without losing
track of the current one.

Bring the current turn into view when the turn advances. Distinguish the target of
an action from the creature taking its turn. An interrupted DM should be able
to check the last change and undo it.

**Targets** T1.1 to T1.8, T12.3 to T12.5, T12.8, T14.2-initiative,
T14.3-exhaustion and T16.1 to T16.11.

### W2. Look something up during a run, then return

When a player asks about a spell, the DM needs its text alongside the roster.
Follow a link or search across available sources without changing campaigns.
Return to the same participant and scroll position. A draft open elsewhere
must stay safe and must not block the lookup.

**Targets** T2.1 to T2.5, T12.9 and T14.4-rule.

### W3. Keep player state correct with D&D Beyond

In a linked campaign the DM needs to see which values are current, pending
or in conflict. Show whose sheet needs attention and let the DM choose which
change to keep. A problem with one sheet must leave the rest of the fight
playable. Explain any pending write before the DM closes the app.

**Targets** T3.1 to T3.5 and T7.3.

### W4. Start or resume a run

For a planned fight, start with the prepared roster. Keep initiative entries stable
as the DM takes numbers from the players. After an interruption, make the
unfinished fight easy to find. Resume on the saved turn with its Log and
reminders. Closing the fight ends its Undo history.
Keep a paused fight distinct from one that ended. See
[Saving and closing](design-system.md#saving-and-closing) for when the DM
can continue an ended fight.

**Targets** T4.1 to T4.6, T11.3, T12.1, T12.2, T14.1-resume,
T14.5-return, T17.1 to T17.4 and T17.6 to T17.8.

### W5. Build an encounter

Compare creature stats and the party's XP budget while building the roster.
Try four players, two copies of a creature and a boss. Add the same creature
twice to increase Count, or choose a separate row to change just one copy.
Inspect a full stat block and save without losing the search or the draft.
Leave several drafts, run another fight and return to each draft by name.

**Targets** T5.1 to T5.7, T12.0-saves and T12.15.

### W6. Read rules and content

Find a monster, class or rule. Follow a related entry and return to the
same passage. The same text should read consistently in the Library, in
Lookup and during a fight, including tables and stat blocks.

**Targets** T6.1 to T6.4, T14.1-note, T14.2-link, T14.3-table and T14.4-rule.

### W7. Read a character sheet

Compare party HP and AC without opening each sheet. Open a character's
spells or stats from the fight and check when the sheet was last updated.
Keep the roster in view.

**Targets** T7.1 to T7.3, T12.0-party and T12.2.

### W8. Make content your own and use it

Copy a monster into the campaign, change it and add it to an encounter
already in progress in the editor. Keep the original entry and the open
draft intact. If a save fails, keep the DM's changes and explain how to retry.

**Targets** T8.1 to T8.5, T12.0-copy and T12.0-saves.

### W9. Choose what a campaign uses

When adding a package, show what it needs and what the campaign will use.
Name a missing dependency or damaged note and provide a path to repair it
without discarding the DM's selections.

**Targets** T8.5, T9.1 and T9.2.

### W10. Set up and switch campaigns

On first launch, make the next step clear for a local or linked campaign.
Keep the Library available without a campaign. When switching campaigns,
identify the destination and explain any work that needs a decision first.

**Targets** T10.1 to T10.3.

### W11. Keep the session's notes and its timeline

Keep the session's notes in the campaign folder. Record encounters, rests,
journeys and major events on one timeline that any note can refer to.

During preparation the DM writes the next note while consulting the previous
one and looking up a person or place. Keep the draft and the DM's place in it
when the reference changes. Try this with a campaign's own Markdown template,
including one with different headings and no fixed order of scenes. The DM
should be able to use familiar Markdown editing commands throughout.

During travel the DM can roll encounter checks from the journey and turn a
result into a planned fight.

**Targets** T11.1 to T11.4, T11.8 to T11.10, T12.6, T12.7, T12.10 to T12.14
and T14.4-replay.

### W12. Record a session and process it later

Ask everyone at the table before recording. Start only if everyone agrees.
Check that the audio is safe and stop in one action. Later, use the DM's
chosen services to transcribe the recording, clean up the text and draft a
summary. The DM decides which suggested events go on the timeline.

**Targets** T11.5 to T11.7.

### W13. Prepare arrivals and add them to a fight

Prepare a group once for a specific encounter or for use anywhere. When
the DM calls for reinforcements, add the group to the running fight in one
step. Show the original stats, each change and anything left to apply by hand.

A creature can also arrive with nothing prepared. The DM finds it in the campaign, or names it and types its
HP, and it follows the same initiative rules as a group. A creature made up this way stays in that one run.

**Targets** T13.1 to T13.7, T14.5-npc and T14.6.

### W14. Run the evening from the DM screen

The DM keeps the DM screen open at the table. The session note and plan supply
material for play. The DM chooses which parts to keep in view alongside the
party, campaign notes and other references.

Try an evening without combat at 960 × 640 and 1920 × 1080. Leave a draft
open for the next session. Play tonight’s market scene.

1. The players visit a shop you did not plan for. Keep the inventory and
   a table of NPC names in view together. Find the shopkeeper in Lookup
   and choose where to pin the entry.
2. Follow a link to another character. Return to the conversation without
   searching again. Record the players’ decision in tonight’s **What
   happened**. Tick the scene and advance a tracker.
3. Close Splat. Resume, check the log and end play. Check that both
   references and the pin stayed in place. Return to the draft with its
   words intact. Check that the previous session did not change.

Name the **session being played**. Start it with **Play session**, a live
fight or a recording. From the plan or the DM screen, **Start fight**
can choose the named session before setup opens. Setup shows where new
work will go, even when there is no session. Dates only suggest a session.
Reading Prep, setup or History and adding a single Timeline event must
leave play alone. Before switching to a different session, show where
new work will go and ask the DM to confirm. Cancel must leave both notes
and the live session unchanged.

Keep the same session between fights and after recording until **End play**
or a deliberate switch. After a restart, offer **Resume session** before
taking new work. A continuing live fight can already take notes for its
own session. Show that destination before the DM writes.
Show where the party's current numbers came from. See the
[party bar](design-system.md#party-bar) and [DM screen](design-system.md#the-dm-screen).

The DM can mark a planned scene done or start an unplanned fight from a
creature or NPC. After a fight, show the encounter's loot and the loot of
each creature at 0 HP. Let the DM undo each loot roll.

**Targets** T11.3, T11.8, T12.1 to T12.16, T14.3-table, T14.4-replay,
T14.5-npc, T14.5-return and T14.6 to T14.8.

### W15. Keep track of what lasts

On each turn, remind the DM about effects, remaining uses and recharges
without interrupting play. Count down a duration such as “10 rounds” and
repeat a reminder such as “on its turn”. The DM decides when to remove an
effect. Keep a label with no duration until the DM changes it.

**Targets** T14.3-exhaustion and T20.1 to T20.6.

### W16. Close the evening and open the next

Record a change to a person or place once. A status change writes a Log line.
For other events the DM can add a line from the entry or the scene that links
to it. Both appear under World changes for that session.

After a fight, `Add rewards` puts its link, loot and optional XP in the note.
When preparing the next session, let the DM carry over the recap link,
unfinished plans and open threads in one step with Undo. Leave the old note
intact. In the first fight, use each player’s sheet unless a rest,
correction or starting value applies. Check the
[source of each value](sessions-and-timeline.md#starting-hp-and-rests).

**Targets** T12.2, T14.8, T15.1 to T15.5 and T18.1 to T18.4.

### W17. Run a house rule's numbers

The DM can track a race or a crowd's favour throughout play. Open Trackers
from the current task, change a value, then return. When a value or day
reaches a mark, keep the reminder visible until the DM deals with it. Keep
the history in the campaign so the DM can correct an earlier mistake.

**Targets** T19.1 to T19.6.

## 3. Information architecture

Keep the active campaign in context as the DM moves between tasks.

### Main pages

- **DM screen** keeps the DM's chosen material at hand during play.
- **Encounters** holds groups, prepared encounters, live fights and fight history.
- **Session** covers preparation, previous notes, templates, recordings and their processing.
- **Timeline** records events in story order across sessions.
- **World** keeps people, places and their connections available across sessions.
- **Party** brings together the players' sheets.
- **Library** brings together built-in, package and campaign entries.
- **Campaign** holds package selections, rules, folder and connection choices.
- **Settings** holds the account connection and campaign list.

### Across pages

Keep a running fight one action away. Open Lookup beside the current task.
Let the DM switch between a reference and Trackers without losing the reference.
Show the active campaign, connection problems and work that needs attention.

### What must persist

| State | Across navigation | Across restart |
|---|---|---|
| Active campaign, page, view, open item, text size and chosen column widths | Keep | Restore; each campaign has its own page and item |
| Open fight | Keep the turn, selection, amount, scroll and Undo | Resume on the current turn; Undo starts again |
| Combat sync | Keep one choice for Party and one per fight | Keep each deliberate stop in effect. Read fresh sheets before sending changes |
| World | Keep the open note, its scroll and the list | Restore the open note, the view and the folds of each campaign |
| Library | Keep scope, section, search, entry and scroll | Restore the page, its view and the open entry |
| Lookup and reading history | Keep the search, entry and path back | A fresh search is fine |
| Unfinished edits | Keep with their owner through navigation and refresh | Restore the [local draft](design-system.md#keeping-a-draft) without submitting it |
| Party | Keep the member, page and filter | Restore the member |

## 4. Per-screen intent

These describe need, not layout. Screens can merge or split.

| Screen | Question it answers | Primary action | Key information, in order | Secondary | Density | States to handle |
|---|---|---|---|---|---|---|
| **DM screen** | What do I need at the table now? | Consult the material kept in view | Session in play, chosen references, party state | Pin a reference, arrange tiles | Glanceable to reading | No session, several possible destinations, missing note or heading |
| **World** | Who or what is involved here? | Find and update a campaign note | Name, description, links to people and places | Consult earlier events | Scanning to reading | Similar names, missing links, outside edits |
| **Run: live** | Whose turn, and who is hurt? | `Next turn`; apply change to a participant | Round, current participant; next up; each row: name, side, HP, temp, AC, conditions, concentration, absent, 0 HP, sync | Current stat block, dice, notes, log, encounter notes | Glanceable | HP unknown; 0 HP; absent; all absent; autosave failed; changed on disk; sync states (section 6); long roster; long names; many conditions |
| **Run: setup** | Is everyone ready to start? | `Start round 1` | Missing initiative or HP; initiative order; ties | Roll mode, NPC flag, initiative rule in use | Scanning | Missing HP; missing bonus (`Roll` off); no NPCs; tie order locked by rule; absent at start |
| **Run: ended** | What happened? | Close; undo ending if still possible | Outcome, end reason, final round, final HP | Log | Scanning | Undo available or not; controls read-only |
| **Encounters** | What can I run, and what is in progress? | Start or resume a run | Runs in progress with date; templates; roster summary | Run history, new encounter | Scanning | No campaign; loading; load error; no encounters; unreadable run; content issues |
| **Encounters: editor** | Is this roster what I want? | Add participant, save | Roster with side and key stats, and each change with its base value; creature results with CR, HP, AC | Overrides, initiative group, reorder, notes | Scanning | New; dirty; saved; validation error; external change; unavailable creature; party-slot binding; needs repair; no party copies; no search results |
| **Group editor** | Is this set of creatures what I want to add? | Add creature, save | Members with counts, and each change with its base value; default side; notes | Overrides, reorder | Scanning | New; dirty; saved; empty; unavailable creature; invalid change |
| **Run: arrivals** | Who can arrive now, and what do they add? | Add one creature, add a group, or drag a group to the list | Group name, members, count, XP added, projected fight XP and difficulty | Notes, a typed initiative total | Scanning | No groups, blocked group with reason, unknown XP |
| **Library: browse/read** | What does this say? | Search, read | Title, type, summary, body; related links | Source, technical details | Reading | Loading; load error; no results; empty section; invalid note; read-only; unavailable link; validation messages |
| **Library: author** | Is my entry correct and saved? | `Save` | Editor text; parse and validation errors; save state | `Copy to…`, `Discard changes`, `New entry`, packages | Reading | Clean; dirty; saved; invalid note; duplicate identity; external change; name clash; built-in read-only |
| **Lookup** | What does this say, right now? | Type, read | Result name, type; entry text; for a party member the HP and conditions now | Open in Library, Open in Party | Glanceable to reading | No results; loading first time; draft elsewhere does not block |
| **Campaign: packages** | What can this campaign use? | Tick (it saves at once) | Package state (all, some, none); required dependencies and reasons; unavailable packages | Entry list, kinds and search | Scanning, 2,000+ rows | No manifest; partial; required locked; unavailable package; content issues; repair blocks save; missing folder |
| **Campaign entries** | What does this campaign own? | Open, edit | Name, kind, text | `Copy to…` | Reading | Empty; no selection; dirty; invalid note repair; save error |
| **Party** | What is this character's state, and how fresh? | Choose member, read | Name, HP, AC, status with age; page content | `Rest`, `Refresh party`, Combat sync | Scanning, then reading | Not linked; no session; offline cached; refreshing; live; polling; no members; no local copy; fetch error; storage warning |
| **Session** | What did we do, and what is next? | Write notes; `New session` | Session list; notes; save state; recording state | Markdown source, events, recordings, templates, folder | Reading | No session; new form; unsaved; changed on disk; save failed; no recorder; recording in another session |
| **Recordings** | Is the audio safe, and what became of it? | `Record`, `Stop recording`, `Process` | Live state and time; each recording's length and state; where Process sends it | Transcript, marked transcript, summary, markers, delete | Glanceable to record, reading after | Consent step; hearing; silent; stalled; stopped by itself; not configured; processing; cancelled; failed; processed |
| **Timeline** | What happened, in what order? | Add an event, read | Days; events in story order; kind; duration, place, result; session | Filters, search, reference, mentions, move, remove | Scanning | Empty; no match; changed on disk; unreadable file; save failed; removed with undo |
| **Sync panel** | Do Splat and D&D Beyond agree? | Resolve conflict | Conflict: Splat value, D&D Beyond value; pending; last match | Slots, limited uses, conditions | Glanceable when in conflict | Off; first read; matching; pending; conflict; read-only; wrong campaign; duplicate character; error; disconnected |
| **Settings: account** | Am I connected? | `Connect`, `Disconnect` | State; error or keyring warning; steps | Trust text | Scanning | Busy; connected; not connected; refresh failed; keyring unavailable; removal failed |
| **Campaign list** | Which campaigns exist, where? | `Open campaign` | Active campaign, folder state, link state | Rename, remove | Scanning | None; invalid settings (read-only, blocked); folder unavailable; offline cached name; link conflict; blocked by draft or run |
| **Copy review** | What will this create? | `Copy` or `Copy N entries` | Destination, names, paths, required entries and why each file is included | `Review files and fields` | Scanning | Loading, no destination, stale review, unavailable file, name clash, save error, result with Undo and `Show the original` |
| **Unsaved on close** | What will I lose? | Go back to the first item, or press Escape to stay here | What is unsaved and where Go back will take me | Save and close; close without saving | Glanceable | Library draft; content draft; encounter draft; run failed to save; pending sync |
| **First launch / no campaign** | What is this, and what do I do first? | Create campaign | One next step; the Library still works | Connect D&D Beyond | Glanceable | No campaigns; none active; settings invalid |

## 5. Design principles

**1. Protect the DM’s attention.** On the DM screen, keep chosen references
in view. During a fight, give the roster priority over navigation. Leave room
for sustained writing and comparison on the Session page.

**2. Show the turn first.** Give priority to the round and current participant, then each
participant's HP and conditions, then the current participant's actions.
Keep these values readable without hover. When the roster overflows, let it
scroll independently of the selected creature's details.

**3. Keep the fight in reach.** Open Lookup, stat blocks, sheets and sync
conflicts beside the initiative list. Keep `Next turn` available.

**4. Act from the row.** Apply damage directly and name the change that Undo
will reverse. Ask for confirmation only when Undo cannot restore the work.

**5. Give prose room.** Use the same reader for an entry wherever it appears.
Aim for 60 to 75 characters per line in rules prose. Keep tables and stat lines
aligned. Session notes and transcripts follow the width the DM chooses.

**6. Show uncertainty.** Mark stale, offline, local-only, unsaved, conflicting,
read-only and unsupported states where the DM looks. Use words or icons as well
as colour. Explain why a control is unavailable.

**7. Let the DM rule.** At 0 HP, show the value. A monster leaves the turn order
in the same step, because the DM goes to the next creature that can act. One
press gives its turns back, and a campaign can turn the rule off. A creature on
the party's side keeps its turns. The DM decides who is absent and what a
condition changes.

## 6. Design direction constraints

Use the [window sizes and layout rules](design-system.md#use-the-available-space)
and [campaign sizes](../AGENTS.md#what-splat-is-built-for) when choosing examples.
Check both a small fight and one large enough to scroll. Include long names,
numbered copies and a participant with several conditions.

Keep common actions reachable by keyboard and by pointer. A DM may have one
hand on the dice. Separate `Next turn` from actions that end the fight. Avoid
bright flashes and unnecessary movement during long sessions in dim rooms.

**Colour meaning.** Colour is one signal, never the only one. Each meaning below is stable across
screens and is not reused for decoration.

| Domain | States that need a distinct meaning |
|---|---|
| Turn | Current; next up; not current |
| HP | Healthy; damaged; Bloodied (half or less); 0 HP; temp HP (separate from HP); unknown (`?`) |
| Participant | Present; absent; concentrating; each condition as a readable label |
| Side | Party; enemies; other named sides, without implying good or bad |
| Sync | Off; first read; matching; pending; conflict; read-only; error |
| Connection | Connected; offline with cached data; refreshing; live; polling |
| Document | Clean; unsaved; saved; invalid; external change; read-only |
| Result | Error; warning; success, each with a word as well as a colour |

Use [campaign terminology](../CONTEXT.md) in the UI. Save file format details
and internal identifiers for troubleshooting.

## 7. Questions for a design review

- Can the DM prepare a session with a custom template and no planned combat?
- Can the DM look up a different reference without losing a draft or hiding
  the information needed to make the next decision?
- Can the DM tell which session, participant or file an action affects?
- After an interruption, can the DM resume without reconstructing work?

## 8. Design targets

Use these targets with the [GUI tests](development.md#gui-tests). They say
what the DM needs. Report any shortfall. Each workflow in section 2 lists
its **Targets**. The numbers are independent. For example, W12 uses T11.5
to T11.7 and W15 uses T20.1 to T20.6. G1 to G5 apply to every workflow.

Earlier references to T12.0 cover three checks. The suffixes `-copy`,
`-party` and `-saves` identify them below. T14.1 through T14.5 each had
two meanings. Keep the original number and use the suffix for the task,
such as T14.1-note or T14.1-resume.

Count one click, key or key chord, typed string, drag or scroll gesture
as one action. Also record the number of characters typed. Count from the
named starting point until the result is visible. For a typed value, include
focus, typing and submission. Report the cost of submission alone too.

For T5.4 and T6.3, compare each long list with a short list of the same
kind that still scrolls. Use the same build, machine, load, window, row
content and scroll gesture. Report list lengths and the median and 95th
percentile time from input to the next frame. Agree on a tolerance before
judging the timings. A count of rows drawn cannot establish speed.

| ID | Target |
|---|---|
| T1.1 | `Next turn` takes 1 and is visible with 12 participants |
| T1.2 | Damage to a named non-current participant in ≤ 3 (target, type, commit), without leaving or scrolling the list |
| T1.3 | Whole roster of 12 and the damage entry are visible together |
| T1.4 | After every `Next turn` over a full round of 20, the current row is in view |
| T1.5 | Official condition on a participant in ≤ 3, without typing the full name |
| T1.6 | `Undo` names the action before it is clicked |
| T1.7 | Next turn, damage, undo, and lookup work by keyboard alone |
| T1.8 | Read the round, current turn, HP, temporary HP, AC, conditions and concentration without hover or expansion, even at 960 × 640. Keep pending saves visible. Distinguish 0 HP and absence without colour. If labels overflow, show a count and reveal all conditions, effects and remaining times in 1. Each hidden label still misses the target |
| T2.1 | From a run, open Lookup, type a spell name and press Enter in ≤ 3. Show the name, level, school and start of the rule beside the roster. Keep the roster and `Next turn` visible and clickable. Make all text available. Count extra steps to find a specific ruling, such as when Moonbeam deals damage |
| T2.2 | From the spell text, return with Escape in ≤ 1. Restore the same roster selection, scroll position and draft |
| T2.3 | Lookup finds built-in, package, and campaign-owned entries with no package switch |
| T2.4 | Spell named in a run stat block opens in ≤ 1 |
| T2.5 | Lookup works while a Library draft is unsaved. Draft is kept |
| T3.1 | Each synced row shows sync state with nothing expanded |
| T3.2 | A conflict shows on the row and the run strip, does not block `Next turn`, and resolves in ≤ 2 |
| T3.3 | Enable sync for the whole party in ≤ 2 |
| T3.4 | A message appears when undo history is cleared. Accepted limit: if the list leaves no room for one more line, only the Log records it |
| T3.5 | App close with pending sync warns. A disabled close states its reason |
| T4.1 | Cold start with a saved encounter to run setup in ≤ 3 |
| T4.2 | Cold start to the interrupted turn in ≤ 2, current participant selected |
| T4.3 | A player's initiative in ≤ 2. Rows do not move during entry |
| T4.4 | Unfinished runs show their encounter, date and status after the drafts |
| T4.5 | Setup and live views differ clearly. Live has no setup controls |
| T4.6 | An unfinished run appears only in In progress and blocks Start fight in Ready. A played encounter leaves Ready unless the DM keeps it there. Opening an ended run adds nothing to the timeline |
| T5.1 | Creature results show existing CR, HP, and AC |
| T5.2 | Read a full stat block with the draft open in ≤ 2, without leaving the editor |
| T5.3 | Roster of 4 party, 2 + 1 monsters saved in ≤ 10 |
| T5.4 | Scroll about 340 creature results smoothly. Compare both timing measures with the short list |
| T5.5 | `Edit run folder` works with an encounter draft open |
| T5.6 | With sync on, the roster shows what the party has now. With it off, the roster says nothing reaches D&D Beyond |
| T5.7 | The roster line, a Ready row, a planned fight’s row and a group in a fight give the difficulty in one form, `XP 400 · Low`. The heading of the roster in the editor says `Low` first, then `XP 400` with the room to the next word. When the room is short, the rating is the last part to go. When XP or a level is not known, say so and name the creature |
| T6.1 | Prose line length ≤ 75 characters at 1200x800 and 1920x1080; reader usable at 960x640 |
| T6.2 | Back after a link returns to the prior entry and scroll in 1 |
| T6.3 | Scroll 100,000 Library notes as fast as the short list on both timing measures |
| T6.4 | One reader: same entry looks the same in Library, Lookup, and run |
| T7.1 | Open a participant's sheet from the run in ≤ 1, roster still visible |
| T7.2 | In every state of a linked sheet, show the age of its last successful read or say it has never been read. Identify the source of each player’s HP separately |
| T7.3 | Start sync for eligible linked sheets in 0 clicks by default. Leaving Party keeps pending work active. A lost connection pauses sync and shows in the sidebar. Stop sync on Party and in one fight separately. After refresh, reconnect and restart, each stays off until the DM turns it on |
| T8.1 | Copy a Library entry to the campaign. Open the chosen editor for that kind or Markdown if it has no form. Add the copy to an unsaved encounter draft without a manual reload or loss of the draft |
| T8.2 | Read another entry while a draft is open |
| T8.3 | Failed save (invalid note, external change, name clash) keeps the draft and states the fix |
| T8.4 | Find a campaign-owned entry by search |
| T8.5 | Copy an entry that needs a private campaign note to a package. Show every file and its source before confirmation. Keep the links between copies. Block an unreadable dependency. Verify `Show the original` and a single Undo for all copied files |
| T9.1 | Required dependencies and their reasons are visible with the built-in package open |
| T9.2 | Save disabled by repair states the reason. The repair is reachable without leaving |
| T10.1 | First launch shows one next step. Library works with no campaign |
| T10.2 | No campaign: each page says what to do, and no page is blank |
| T10.3 | Connect states: busy, error, keyring warning, connected, each with words |
| T11.1 | A titled session from a template in ≤ 4, or 2 with no title. The note holds the filled template |
| T11.2 | From Session, record a long rest on the Timeline in ≤ 2. Count opening Events if needed. Recording alone leaves HP unchanged. Separately test applying the rest now and confirming before sending it to D&D Beyond |
| T11.3 | Prepare one session while playing another. Opening setup from Encounters adds no event. `Start round 1` adds the fight to the Timeline for the session in play. From the plan and the DM screen test `Start fight`, a different destination, a past played session, cancellation and resume after restart. Only the chosen session gets the new fight and notes |
| T11.4 | An event has a reference. A note can link it, reads as its words, and the event lists the note |
| T11.5 | Each start or restart asks for everyone’s agreement in one confirmation that names the microphone. Not now has focus when the question opens. The state stays visible on every page, including silence with elapsed time, a stall or a stop. Stop takes one action and keeps the file |
| T11.6 | Process states what is missing, and where audio and words go, before anything is sent. A failure stays in view on every page |
| T11.7 | A marker reaches the timeline only when the DM adds it. What the second pass changed can be read |
| T11.8 | From a run, press Ctrl+J and type a note beside the roster in ≤ 2. Check the words in the session being played. Enter for another line costs 1 more |
| T11.9 | A two-day journey rolls two checks in 1, and each is a line of the event in `Timeline.md`. A shorter length deletes none. A result edited in Obsidian shows its words |
| T11.10 | A check that names an encounter is planned in 1, and its `Start fight` is next. With several tables and no earlier choice, `Roll` waits. A fight planned from the check of day two says so on its row and enters the Timeline on that day |
| T12.0-copy | From an open built-in creature in Library, make a campaign copy in ≤ 7 without changing pages |
| T12.0-party | Compare the party’s passive scores without opening a sheet |
| T12.0-saves | Save an encounter, then a separate Library entry. Both saves succeed without a conflict |
| T12.1 | A planned fight starts from the session in 1, and Close fight comes back there in 1. The plan is words in the note |
| T12.2 | Show where each player’s HP comes from. In 1 action, return to the sheets in a new setup or to saved HP in a reopened setup. Check the last fight for each player in this session, counted rests, Party corrections, setup edits, encounter overrides and live sync against the [starting HP rule](sessions-and-timeline.md#starting-hp-and-rests) |
| T12.3 | One amount on several targets, with half for those who saved, in 2 once chosen, and one step of undo |
| T12.4 | Dice roll beside the amount in ≤ 3, with the stat block in view |
| T12.5 | Escape selects the current turn. A fight’s final HP and its place read in the session’s **Events** in 1 |
| T12.6 | A new session shows what the last one left, with nothing to open |
| T12.7 | Setup and Prep show the read-aloud text. Technical details are closed |
| T12.8 | A condition's rule opens from its word on the row, and is gone again, in 2 |
| T12.9 | Lookup finds words in a session note and keeps the run in view |
| T12.10 | A task line is a scene with a box. A tick changes one character. A plain list line gets no row |
| T12.11 | A scene's link opens its entry in Lookup in 1, and `Back` returns to an earlier entry |
| T12.12 | A reader starts a fight in 1, and a scene row’s menu in 2. An NPC with no stat block opens the made-up form with its name and focus in HP. After `Close fight`, also after a restart, a second `Start fight` starts the same encounter |
| T12.13 | A scene’s row lines up with a fight row. A done scene is muted. A scene whose entry is gone says `Not found` |
| T12.14 | Folded scenes keep the next fight in view, and the scene just added stays in view while the DM types the next one. A scene’s Undo stays in reach and puts back only that scene |
| T12.15 | Beside the encounter editor, Lookup's reader offers no `Start fight`: the editor's primary one is the one there |
| T12.16 | In W14’s shop scene, pin the shopkeeper from the reader in 3 actions. Choose `Pin…`, a visible destination and `Pin here`. Log the decision with Ctrl+J and typing in 2. Recover both references, the pin and the draft with 0 new searches |
| T13.1 | Show each group’s members, count and added XP beside the projected fight XP and difficulty. Distinguish the two amounts by keyboard as well. Identify any unknown value |
| T13.2 | Add a listed group in ≤ 1 action with a roll or a typed total. Test `Add` with automatic initiative. Manual entry misses the limit. It takes 3 actions to select the field, type and press Enter, or 2 if the field has focus. Enter or `Add` commits an entered total in 1. Undo removes all arrivals in 1 |
| T13.3 | A changed creature shows its base and changed values in the editor and on the run's card, marked as changed |
| T13.4 | Dragging a group onto the initiative list adds every member |
| T13.5 | A run offers its encounter’s groups and those for any encounter, and adds its own in ≤ 1, in setup and in combat |
| T13.6 | An encounter's editor shows each of its groups in a frame of its own, and builds a new one there, with no other page. It saves with the encounter |
| T13.7 | One creature, made up or found, joins the running fight. A made-up creature says what it needs, and copies get numbered names |
| T14.1-note | A plain note reads in Splat, with no change to the file |
| T14.1-resume | An interrupted run offers `Resume fight`, and can be deleted with one step of undo. Ended runs are in the history |
| T14.2-link | A link in a note opens the note it names, as in Obsidian |
| T14.2-initiative | A wrong initiative is corrected during combat, as one step of undo, and the current turn stays |
| T14.3-table | A marked table rolls, with a typed result as well, and its row shows |
| T14.3-exhaustion | Exhaustion is one level with a control, and each step replaces the last |
| T14.4-rule | A rule found by its heading, beside a run, in ≤ 2 |
| T14.4-replay | A fight planned a second time can start a second time |
| T14.5-npc | A new NPC joins the fight, and the run stays on screen |
| T14.5-return | After a restart, Close fight goes to the page the run began on, in the session the DM chose |
| T14.6 | A group is named from the plan of a session and assembled in Encounters. It is linked in the plan when saved. With a fight open, its row leads to the fight in 1. A group with no member that can join offers its repair |
| T14.7 | The generator gives a name and three attributes, and writes nothing until the DM saves |
| T14.8 | After a fight, the DM sees the encounter’s loot and each downed creature’s, and a loot roll is one step of undo |
| T15.1 | A page shows each line on another page that names it, under that page, and a press opens the line's page |
| T15.2 | A group lists its members, each with what it is |
| T15.3 | A page shows the dated entries that concern it, oldest first |
| T15.4 | A change in play writes one Log line in the entry, the session lists it, and one undo removes the value and the line. Lookup's reader changes a status the same way |
| T15.5 | The World page lists the open questions and the problems, and each opens its page. A question’s box ticks that line of its note, with Undo; a line changed on disk is not ticked |
| T16.1 | An action tile arms in 1, and every row shows the chance to hit it |
| T16.2 | A click on a row rolls against it and Enter applies the damage, in 2 |
| T16.3 | A second attack against the same target applies in 2 |
| T16.4 | An area save against two creatures, then its damage, in ≤ 6 |
| T16.5 | Ctrl+number arms an action in 1 |
| T16.6 | A player's attack with their own typed damage in ≤ 4 |
| T16.7 | A Library tile previews an attack in 1 |
| T16.8 | A tile's right-click menu arms an attack with advantage in 2 |
| T16.9 | A row's right-click menu rolls against it with disadvantage in 2 |
| T16.10 | An attack whose damage depends on a condition asks, then rolls, in 3 |
| T16.11 | A row's menu rerolls one die of a player's roll with inspiration in 3 |
| T17.1 | After another page, Undo names and takes back the same step on the same turn, in ≤ 1. After a close or a restart, Resume opens the fight on the same turn |
| T17.2 | An ended fight has one control that takes the ending away: Undo while the ending is the newest step, otherwise Continue fight. Play returns to the turn the fight ended on in 1, and Undo puts the ending back with its loot |
| T17.3 | A closed, ended fight that was played last goes on in ≤ 2 from History and in ≤ 3 from the plan's played row |
| T17.4 | After Continue fight, Timeline, the plan row and the Encounters lists show a live fight. After Undo, and after a second ending, they show an ended one |
| T17.6 | The ended view and the History row stay whole with Lookup open and closed at 960x640, and their actions leave Lookup as it is |
| T17.7 | After Continue fight, End fight starts with the outcome of the ending that Continue removed, selected: Enter keeps it and typing replaces it |
| T17.8 | Continue fight is offered only for the fight that was played last. After a later fight or long rest, and while `Timeline.md` cannot be read, the ended view and History offer no Continue fight and say why in its place. When that is no longer so, the control is back |
| T18.1 | A fight’s loot reaches the note in 1, with its link and one Undo, and the note shows the block. The row says `In notes`. The XP line names an award that is not known. Undo of one fight’s block leaves the others |
| T18.2 | A line reaches an entry’s Log in ≤ 4 from a done scene, and one Undo takes back that line |
| T18.3 | `Carry over` adds the recap link, the plan lines and the threads in 1. It keeps the DM’s words and a written recap, and its Undo gives the note back as it was |
| T18.4 | A note the DM did not act on does not change. A new session with no carry-over is the template, and the last session's note changes only by the DM's own acts |
| T19.1 | Ctrl+T opens Trackers at its previous place, or at the top when a notice is due. If the last control is out of view there, Search takes the keyboard. A second press restores the previous Lookup view or closes the panel if it was closed. Ctrl+K opens Lookup with its search selected, even after Trackers |
| T19.2 | A quick action takes 1, with Undo. The opposite action corrects a value in 1. A press that raises a Due row keeps the pressed action under the pointer. `Add to Timeline` makes a Major event from the act |
| T19.3 | A value that passes a mark raises a Due row above the trackers and the rail’s count, on every page. Trackers names the first hidden notice and offers Show without moving the list. With no house rule note in play the rail says nothing |
| T19.4 | Case D, beside the Session page: three notices with four rolls and the result line are in view with no scroll |
| T19.5 | The Timeline’s day count raises a day mark’s Due row, and raising it writes nothing. Days that pass in one step are one row that says how many. A clock that goes back takes the row away and keeps what was done |
| T19.6 | The house rule note’s reader lists the note’s problems and each tracker’s history. An entry can be removed, with Undo. A file changed on disk or an unreadable `Trackers.md` writes nothing and says so |
| T20.1 | An effect with a count joins a row in 3 by the key. An invalid effect keeps its words and the focus |
| T20.2 | On its turn the effect's words show on the notice line and the row; `Next turn` does not move. A label shows on no notice |
| T20.3 | Start at 10 rounds. End the bearer’s turn at 9. Undo restores 10 while the fight is open. End the turn again and save at 9. Restart at 9 with reminders intact and fresh Undo history. End the bearer’s turn at 8 and undo to 9. At 0 show `time is up` and leave the effect in place |
| T20.4 | A conflict on a long name and three reminders keep the notice line’s order. No row changes its height for its effects |
| T20.5 | A use is spent in 1 and a spent recharge rolls in 1, on the row, each as one named Undo step. A counted condition's name opens its rule, and its count opens Conditions |
| T20.6 | Each hit on a concentrating participant adds a save. Show the oldest DC on the second line. Make the count and each save available by keyboard. Keep effects visible without another line or notice. Retain saves through unrelated steps, turns and restart. Roll or record each in order. A failure or the end of concentration clears the rest. Undo of a hit removes its save |
| G1 | Every disabled control states why, in text or a working tooltip |
| G2 | Go through every top-level page and back: each page restores section 3 state |
| G3 | No dead nav items |
| G4 | All pages keep their controls usable at 960x640 and at one high density |
| G5 | Read text stays readable under every shipped theme |
