# Splat UX intent

Use this brief to decide what the DM needs. The [design system](design-system.md)
sets the layout and interaction rules. [Development](development.md#gui-tests)
explains how to check the app.

Start with session preparation (W11), live play (W14) and the task you are changing.
The workflow numbers are stable references. Section 8 preserves the original
scenarios so you can trace a design decision back to the task that prompted it.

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

**Scenarios** T1.1 to T1.8 and T16.1 to T16.11.

### W2. Look something up during a run, then return

When a player asks about a spell, the DM needs its text alongside the roster.
Follow a link or search across available sources without changing campaigns.
Return to the same participant and scroll position. A draft open elsewhere
must stay safe and must not block the lookup.

**Scenarios** T2.1 to T2.5.

### W3. Keep player state correct with D&D Beyond

In a linked campaign the DM needs to see which values are current, pending
or in conflict. Show whose sheet needs attention and let the DM choose which
change to keep. A problem with one sheet must leave the rest of the fight
playable. Explain any pending write before the DM closes the app.

**Scenarios** T3.1 to T3.5.

### W4. Start or resume a run

For a planned fight, start with the prepared roster. Keep initiative entries stable
as the DM takes numbers from the players. After an interruption, make the
unfinished fight easy to find and resume on the saved turn with its history.
Keep a paused fight distinct from one that ended. See
[Saving and closing](design-system.md#saving-and-closing) for when the DM
can continue an ended fight.

**Scenarios** T4.1 to T4.6 and T17.1 to T17.8.

### W5. Build an encounter

Compare creature stats and the party's XP budget while building the roster.
Try four players, two copies of a creature and a boss. Add the same creature
twice to increase Count, or choose a separate row to change just one copy.
Inspect a full stat block and save without losing the search or the draft.

**Scenarios** T5.1 to T5.7.

### W6. Read rules and content

Find a monster, class or rule. Follow a related entry and return to the
same passage. The same text should read consistently in the Library, in
Lookup and during a fight, including tables and stat blocks.

**Scenarios** T6.1 to T6.4.

### W7. Read a character sheet

Compare party HP and AC without opening each sheet. Open a character's
spells or stats from the fight and check when the sheet was last updated.
Keep the roster in view.

**Scenarios** T7.1 to T7.3.

### W8. Make content your own and use it

Copy a monster into the campaign, change it and add it to an encounter
already in progress in the editor. Keep the original entry and the open
draft intact. If a save fails, keep the DM's changes and explain how to retry.

**Scenarios** T8.1 to T8.4.

### W9. Choose what a campaign uses

When adding a package, show what it needs and what the campaign will use.
Name a missing dependency or damaged note and provide a path to repair it
without discarding the DM's selections.

**Scenarios** T9.1 to T9.2.

### W10. Set up and switch campaigns

On first launch, make the next step clear for a local or linked campaign.
Keep the Library available without a campaign. When switching campaigns,
identify the destination and explain any work that needs a decision first.

**Scenarios** T10.1 to T10.3.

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

**Scenarios** T11.1 to T11.4, T11.8 to T11.10.

### W12. Record a session and process it later

With the table's consent, start and stop recording and check that the audio
is safe. Later, use the DM's chosen services to transcribe the recording,
clean up the text and draft a summary. The DM decides which suggested events
go on the timeline.

**Scenarios** T11.5 to T11.7.

### W13. Prepare arrivals and add them to a fight

Prepare a group once for a specific encounter or for use anywhere. When
the DM calls for reinforcements, add the group to the running fight in one
step. Show the original stats, each change and anything left to apply by hand.

A creature can also arrive with nothing prepared. The DM finds it in the campaign, or names it and types its
HP, and it follows the same initiative rules as a group. A creature made up this way stays in that one run.

**Scenarios** T13.1 to T13.7, T14.6.

### W14. Run the evening from the DM screen

The DM keeps the DM screen open at the table. The session note and plan supply
material for play. The DM chooses which parts to keep in view alongside the
party, campaign notes and other references.

Try an unplanned visit to a shop. Keep the shop inventory and a table of NPC
names in view together. Find the shopkeeper in Lookup, choose where to pin
the entry, then record what the players did. Check that the DM can return
to the conversation without finding those references again.

The **session being played** starts with Play, Begin combat, resuming a live
fight or starting a recording. Dates suggest a session. Preparation, Setup,
History and a one-off Timeline entry leave play alone. Keep the same session
between fights and after Stop recording until End play or a deliberate switch.
After restart, offer Resume before sending new work to that session.
Show where the party's current numbers came from. See the
[party bar](design-system.md#party-bar) and [DM screen](design-system.md#the-dm-screen).

The DM can mark a planned scene done or start an unplanned fight from a
creature or NPC. After a fight, show the encounter's loot and the loot of
each creature at 0 HP. Let the DM undo each loot roll.

**Scenarios** T12.0 to T12.15 cover the session plan and related actions.
T14.1 to T14.5 cover both `world` and `session-plan`. T14.7 covers the NPC
generator and T14.8 covers loot.

### W15. Keep track of what lasts

On each turn, remind the DM about effects, remaining uses and recharges
without interrupting play. Count down a duration such as “10 rounds” and
repeat a reminder such as “on its turn”. The DM decides when to remove an
effect. Keep a label with no duration until the DM changes it.

**Scenarios** T20.1 to T20.6.

### W16. Close the evening and open the next

Record a change to a person or place once. A status change writes a Log line.
For other events the DM can add a line from the entry or the scene that links
to it. Both appear under World changes for that session.

After a fight, `Add rewards` puts its link, loot and optional XP in the note.
When preparing the next session, let the DM carry over the recap link,
unfinished plans and open threads in one step with Undo. Leave the old note
intact. Start the new session's first fight with HP from the sheets.

**Scenarios** T15.1 to T15.5 and T18.1 to T18.4.

### W17. Run a house rule's numbers

The DM can track a race or a crowd's favour throughout play. Open Trackers
from the current task, change a value, then return. When a value or day
reaches a mark, keep the reminder visible until the DM deals with it. Keep
the history in the campaign so the DM can correct an earlier mistake.

**Scenarios** T19.1 to T19.6.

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
| Active campaign, page, view and chosen column widths | Keep | Restore |
| Open fight | Keep the turn, selection, amount, scroll and Undo | Resume on the current turn with saved Undo steps |
| Combat sync | Keep one choice for Party and one per fight | Keep stopped groups off and read fresh sheets before syncing |
| Library | Keep scope, section, search, entry and scroll | Restore scope and section |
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
| **Run: setup** | Is everyone ready to start? | `Begin combat` | Missing initiative or HP; initiative order; ties | Roll mode, NPC flag, initiative rule in use | Scanning | Missing HP; missing bonus (`Roll` off); no NPCs; tie order locked by rule; absent at start |
| **Run: ended** | What happened? | Close; undo ending if still possible | Outcome, end reason, final round, final HP | Log | Scanning | Undo available or not; controls read-only |
| **Encounters** | What can I run, and what is in progress? | Start or resume a run | Runs in progress with date; templates; roster summary | Run history, new encounter | Scanning | No campaign; loading; load error; no encounters; unreadable run; content issues |
| **Encounter editor** | Is this roster what I want? | Add participant, save | Roster with side and key stats, and each change with its base value; creature results with CR, HP, AC | Overrides, initiative group, reorder, notes | Scanning | New; dirty; saved; validation error; external change; unavailable creature; party-slot binding; needs repair; no party copies; no search results |
| **Group editor** | Is this set of creatures what I want to add? | Add creature, save | Members with counts, and each change with its base value; default side; notes | Overrides, reorder | Scanning | New; dirty; saved; empty; unavailable creature; invalid change |
| **Run: arrivals** | Who can arrive now, and what do they add? | Add one creature, add a group, or drag a group to the list | Each group's name, members, count, XP | Notes, a typed total | Scanning | No groups; a group that cannot be added, with its reason; XP not known 
| **Library: browse/read** | What does this say? | Search, read | Title, type, summary, body; related links | Engine support, source, technical details | Reading | Loading; load error; no results; empty section; invalid note; read-only; unavailable link; validation messages |
| **Library: author** | Is my entry correct and saved? | `Save` | Editor text; parse and validation errors; save state | `Copy to…`, `Discard changes`, `New entry`, packages | Reading | Clean; dirty; saved; invalid note; duplicate identity; external change; name clash; built-in read-only |
| **Lookup** | What does this say, right now? | Type, read | Result name, type; entry text | Open in Library | Glanceable to reading | No results; loading first time; draft elsewhere does not block |
| **Campaign: packages** | What can this campaign use? | Tick, `Save selections` | Package state (all, some, none); required dependencies and reasons; unavailable packages | Entry list and search | Scanning, 2,000+ rows | No manifest; dirty; saved; partial; required locked; unavailable package; content issues; repair blocks save; missing folder |
| **Campaign entries** | What does this campaign own? | Open, edit | Name, kind, text | `Copy to…` | Reading | Empty; no selection; dirty; invalid note repair; save error |
| **Party** | What is this character's state, and how fresh? | Choose member, read | Name, HP, AC, status with age; page content | `Refresh party`, Combat sync, Source & parity | Scanning, then reading | Not linked; no session; offline cached; refreshing; live; polling; no members; no local copy; fetch error; storage warning |
| **Session** | What did we do, and what is next? | Write notes; `New session` | Session list; notes; save state; recording state | Markdown source, events, recordings, templates, folder | Reading | No session; new form; unsaved; changed on disk; save failed; no recorder; recording in another session |
| **Recordings** | Is the audio safe, and what became of it? | `Record`, `Stop recording`, `Process` | Live state and time; each recording's length and state; where Process sends it | Transcript, marked transcript, summary, markers, delete | Glanceable to record, reading after | Consent step; hearing; silent; stalled; stopped by itself; not configured; processing; cancelled; failed; processed |
| **Timeline** | What happened, in what order? | Add an event, read | Days; events in story order; kind; duration, place, result; session | Filters, search, reference, mentions, move, remove | Scanning | Empty; no match; changed on disk; unreadable file; save failed; removed with undo |
| **Sync panel** | Do Splat and D&D Beyond agree? | Resolve conflict | Conflict: Splat value, D&D Beyond value; pending; last match | Slots, limited uses, conditions | Glanceable when in conflict | Off; first read; matching; pending; conflict; read-only; wrong campaign; duplicate character; error; disconnected |
| **Settings: account** | Am I connected? | `Connect`, `Disconnect` | State; error or keyring warning; steps | Trust text | Scanning | Busy; connected; not connected; refresh failed; keyring unavailable; removal failed |
| **Campaign list** | Which campaigns exist, where? | `Open campaign` | Active campaign, folder state, link state | Details, remove | Scanning | None; invalid settings (read-only, blocked); folder unavailable; offline cached name; link conflict; blocked by draft or run |
| **Copy review** | What exactly will this create? | `Create copy` | Destination, name, path; dependencies | Markdown preview | Scanning | Loading; no destination; plan stale; private dependency block; save error; complete with `Close` and `Copy another` |
| **Unsaved on close** | What will I lose? | Return to the work | What is unsaved, and where | Discard and close | Glanceable | Library draft; content draft; encounter draft; run failed to save; pending sync |
| **First launch / no campaign** | What do I do first? | Add campaign | One next step; the Library still works | Connect D&D Beyond | Glanceable | No campaigns; none active; settings invalid |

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

**7. Let the DM rule.** At 0 HP, show the value and leave the participant in
the turn order. The DM decides who is absent and what a condition changes.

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

## 8. Workflow-to-test mapping

These scenarios preserve design targets and historical observations from the
[original research and follow-up designs](https://github.com/david7a68/splat/blob/38e6751c97c519cf72c76d28b67138ca8a75933b/docs/ux-intent.md).
The final column records estimates and results at the time. For current coverage
check the [GUI tests](development.md#gui-tests). The scenario names and
**new** labels refer to the original suite. Where IDs overlap, use the
scenario name as well as the number.

`cost` counts clicks, typed strings, key presses and scroll gestures.
`view` checks visibility or geometry, `keys` checks keyboard use, `state` checks
the result of an action and `look` calls for visual review. The default size
for these scenarios was 960 × 640.

| ID | Observable test | Scenario | Type | Historical baseline |
|---|---|---|---|---|
| T1.1 | `Next turn` takes 1 and is visible with 12 participants | encounter-run | cost, view | 1, pass |
| T1.2 | Damage to a named non-current participant in ≤ 3 (target, type, commit), without leaving or scrolling the list | encounter-run | cost | 4 to 5 |
| T1.3 | Whole roster of 12 and the damage entry are visible together | run-large-roster **new** | view | Fail *(estimate)* |
| T1.4 | After every `Next turn` over a full round of 20, the current row is in view | run-large-roster **new** | view | Fail |
| T1.5 | Official condition on a participant in ≤ 3, without typing the full name | encounter-run | cost | 4, typed |
| T1.6 | `Undo` names the action before it is clicked | encounter-run | state | Fail |
| T1.7 | Next turn, damage, undo, and lookup work by keyboard alone | encounter-run | keys | Fail |
| T1.8 | Round, current, HP, temp, AC, conditions, and concentration read without hover or expansion; 0 HP and absent are distinct without colour | encounter-run | look | Partly |
| T2.1 | From a run, read a spell in ≤ 3. Roster and `Next turn` stay visible and clickable | run-lookup **new** | cost, view | 3 to 4; run hidden |
| T2.2 | Return to the run in ≤ 1. Selection and scroll unchanged | run-lookup **new** | cost, state | 2 |
| T2.3 | Lookup finds built-in, package, and campaign-owned entries with no package switch | run-lookup **new** | state | Fail |
| T2.4 | Spell named in a run stat block opens in ≤ 1 | run-lookup **new** | cost | Fail |
| T2.5 | Lookup works while a Library draft is unsaved. Draft is kept | run-lookup **new** | state | Fail |
| T3.1 | Each synced row shows sync state with nothing expanded | run-sync-conflict **new** | state | Fail |
| T3.2 | A conflict shows on the row and the run strip, does not block `Next turn`, and resolves in ≤ 2 | run-sync-conflict **new** | cost, state | Hidden; 3+ |
| T3.3 | Enable sync for the whole party in ≤ 2 | run-sync-conflict **new** | cost | 2 or 3 per player |
| T3.4 | A message appears when undo history is cleared. Accepted limit: if the list leaves no room for one more line, only the Log records it | run-sync-conflict **new** | state | Fail |
| T3.5 | App close with pending sync warns. A disabled close states its reason | dialogs | state | Fail |
| T4.1 | Cold start with a saved encounter to run setup in ≤ 3 | prep-to-table **new** | cost | 5 |
| T4.2 | Cold start to the interrupted turn in ≤ 2, current participant selected | run-resume **new** | cost, state | 4; first row |
| T4.3 | A player's initiative in ≤ 2. Rows do not move during entry | prep-to-table **new** | cost, state | 3; rows move |
| T4.4 | Unfinished runs show their encounter, date and status, and come first | encounter-build | state | Fail |
| T4.6 | An unfinished run appears only in In progress unless Keep in Ready is on, which blocks Start fight there. A played encounter leaves Ready unless the DM keeps it there. In History, `Keep in Ready…` opens that option for review before Save encounter. Ended runs wait under their session in a collapsed History. Opening one adds nothing to the timeline, and scrolls the list once so its row, the line under Read-only and its whole Final state are in view at 960x640 and 1200x800, also beside an open run (V31) | encounter-history | state | Fail |
| T4.5 | Setup and live views differ clearly. Live has no setup controls | encounter-run | look | Partly |
| T5.1 | Creature results show existing CR, HP, and AC | encounter-build | state | Fail |
| T5.2 | Read a full stat block with the draft open in ≤ 2, without leaving the editor | encounter-build | cost | 5+ |
| T5.3 | Roster of 4 party, 2 + 1 monsters saved in ≤ 10 | encounter-build | cost | About 14 |
| T5.4 | Creature results stay smooth at about 340 rows | encounter-build | state | Not virtualised |
| T5.5 | Edit `Run folder` with no draft, click every enabled button: no panic | encounter-build | state | Panic expected |
| T5.6 | With sync on, the roster shows what the party has now. With it off, the roster says nothing reaches D&D Beyond | encounter-build | state | Fail |
| T5.7 | The editor's roster line ends with the difficulty in one form from the rules data, `XP 400 · Low (up to 2,800)`, wide and narrow; so do a Ready to run row and a planned fight's row, and Arrivals says `Fight after: XP 450 · Low`. The word never gives way: the limit and then the summary give way first, and hover and the accessible name keep the whole line. An opened row says it once. Each `·` of the form has one blank on each side. A fight whose XP or a level is not known says `XP not known` in the word's place; the editor says whose (W1-D2). With no table or no party it is as today. From a planned fight's word, the last line of its menu, `Edit encounter`, opens that encounter's own file in the editor, whose `Back to session` returns to the same session, and the row reads the saved roster (W1-D1) | encounter-build, encounter-difficulty, encounter-groups | state | No route |
| T6.1 | Prose line length ≤ 75 characters at 1200x800 and 1920x1080; reader usable at 960x640 | library-browse | view, look | 760 px cap |
| T6.2 | Back after a link returns to the prior entry and scroll in 1 | library-browse | cost, state | Fail |
| T6.3 | List scroll at 2,065 rows stays at or below today's median | library-browse | state | 2.3 ms debug |
| T6.4 | One reader: same entry looks the same in Library, Lookup, and run | library-browse | look | Fail |
| T7.1 | Open a participant's sheet from the run in ≤ 1, roster still visible | party-from-run **new** | cost, view | 4; hidden |
| T7.2 | Freshness text is visible on every sheet state | party | state | Pass |
| T7.3 | Sync is on with no click, and leaving Party does not stop it. Only a lost connection does, and the rail says so | party | state | Fail |
| T8.1 | Copy a Library entry to the campaign, then add it to an unsaved encounter draft, with no manual reload and no draft loss | library-to-encounter **new** | state, cost | Blocked, about 19 |
| T8.2 | Read another entry while a draft is open | library-author | state | Fail |
| T8.3 | Failed save (invalid note, external change, name clash) keeps the draft and states the fix | library-author | state | Pass |
| T8.4 | Find a campaign-owned entry by search | campaign-content | state | Fail |
| T9.1 | Required dependencies and their reasons are visible with the built-in package open | campaign-content | view | Pass, verify |
| T9.2 | Save disabled by repair states the reason. The repair is reachable without leaving | campaign-content | state | Reason missing |
| T10.1 | First launch shows one next step. Library works with no campaign | empty | state, look | Partly |
| T10.2 | No campaign: each page says what to do, and no page is blank | empty | state | Partly |
| T10.3 | Connect states: busy, error, keyring warning, connected, each with words | settings | state, look | Partly |
| T11.1 | A titled session from a template in ≤ 4, or 2 with no title. The note holds the filled template | session-notes | cost, state | New |
| T11.2 | A long rest on the timeline in ≤ 2, from the session's page | session-notes | cost | New |
| T11.3 | Begin combat adds the fight to the Timeline of the session in play. Reading an older note or preparing a future one leaves play alone | session-notes | state | New |
| T11.4 | An event has a reference. A note can link it, reads as its words, and the event lists the note | session-notes | state | New |
| T11.5 | Recording needs a stated step, and its true state stays in view on every page, including a stall or a stop. Stop keeps the file | session-recording | state | New |
| T11.6 | Process states what is missing, and where audio and words go, before anything is sent. A failure stays in view on every page | session-recording | state | New |
| T11.7 | A marker reaches the timeline only when the DM adds it. What the second pass changed can be read | session-recording | state | New |
| T11.8 | A note during a run in ≤ 2, beside the roster, in the session being played | session-notes | cost, view | New |
| T11.9 | A two-day journey rolls two checks in 1; each is a quoted line of the event in `Timeline.md`, and an older reader keeps a line whose words hold `: `. A shorter length deletes none. A result edited in Obsidian shows its words, and `Clear` removes it. The label is above the table menu; the dice words never start a line with `·`. The act's result has one kept line under the table's line, so it moves no field, and on Timeline at 960x640 it is in view after `Roll`. An event without checks takes its **How long** on each key (plain-evening) | travel-checks **new**, roll-table-author, plain-evening, `t11_9_the_dice_words_never_start_a_line_with_the_separator` | cost, state | New |
| T11.10 | A result that names an encounter is planned in 1, and its `Start fight` is next; `In the plan` shows only while that row is to come. With several tables and no earlier choice, `Roll` waits, and the event holds `Checks table:` through a restart. `No checks` takes the block off. With no marked table, the row's menu is as before. In the open Travel row the checks come before Title and Notes. W5-D1: a fight planned from the day-two check of a two-day journey says `Day 2 of <journey>` on its row, also after a restart; a fresh run begun from that row enters Timeline at Day 2, 00:00, inside the journey, which keeps its days; `Undo: begin combat` gives `Timeline.md` back to the byte; with the check cleared first, the fight follows the last event and the run says so | travel-checks **new**, session-notes, unit tests of the timeline, the checks and the plan | cost, state | New |
| T14.1 | A plain note reads in Splat, with no change to the file | world | state | New |
| T14.2 | A link in a note opens the note it names, as in Obsidian | world | state | New |
| T14.3 | A marked table rolls, with a typed result as well, and its row shows | world | state | New |
| T14.4 | A rule found by its heading, beside a run, in ≤ 2 | world | cost, view | New |
| T14.5 | A new NPC joins the fight, and the run stays on screen | world | state | New |
| T14.7 | The generator gives a name and three attributes, and writes nothing until the DM saves | world | state | New |
| T15.1 | A page shows each line on another page that names it, under that page, and a press opens the line's page | world-facts | state | New |
| T15.2 | A group lists its members, each with what it is | world-facts | state | New |
| T15.3 | A page shows the dated entries that concern it, oldest first | world-facts | state | New |
| T15.4 | A change in play writes one Log line in the entry, the session lists it, and one undo removes the value and the line. Lookup's reader changes a status the same way | world-facts, log-from-play | state | New |
| T15.5 | The World page lists the open questions and the problems, and each opens its page. A question's box ticks that line of its note, with `Undo tick`; a line changed on disk is not ticked | world-facts | state | New |
| T16.1 | An action tile arms in 1, and every row shows the chance to hit it | run-rolls | cost | New |
| T16.2 | A click on a row rolls against it and Enter applies the damage, in 2 | run-rolls | cost | New |
| T16.3 | A second attack against the same target applies in 2 | run-rolls | cost | New |
| T16.4 | An area save against two creatures, then its damage, in ≤ 6 | run-rolls | cost | New |
| T16.5 | Ctrl+number arms an action in 1 | run-rolls | cost | New |
| T16.6 | A player's attack with their own typed damage in ≤ 4 | run-rolls | cost | New |
| T16.7 | A Library tile previews an attack in 1 | run-rolls | cost | New |
| T16.8 | A tile's right-click menu arms an attack with advantage in 2 | run-rolls | cost | New |
| T16.9 | A row's right-click menu rolls against it with disadvantage in 2 | run-rolls | cost | New |
| T16.10 | An attack whose damage depends on a condition asks, then rolls, in 3 | run-rolls | cost | New |
| T16.11 | A row's menu rerolls one die of a player's roll with inspiration in 3 | run-rolls | cost | New |
| T13.1 | The run's group panel lists each group's members and total XP | encounter-groups | state | New |
| T13.2 | A group joins the running fight in ≤ 1 with a roll, or with a typed total. Undo removes every member | encounter-groups | cost, state | New |
| T13.3 | A changed creature shows its base and changed values in the editor and on the run's card, marked as changed | encounter-groups, run-overrides | state | New |
| T13.4 | Dragging a group onto the initiative list adds every member | encounter-groups | state | New |
| T13.5 | A run offers its encounter's groups and those for any encounter, and adds its own in ≤ 1, in setup and in combat. The Encounters page keeps an encounter's own groups in a closed section | encounter-owned-groups | cost, state | New |
| T13.6 | An encounter's editor shows each of its groups in a frame of its own, and builds a new one there, with no other page. It saves with the encounter | encounter-owned-groups | state | New |
| T13.7 | One creature, made up or found, joins the running fight from the Arrivals panel. A made-up creature says what it needs, and copies get numbered names | run-add-creature | cost, state | New |
| T12.1 | A planned fight starts from the session in 1, and Close run comes back there in 1. The plan is words in the note | session-plan | cost, state | New |
| T12.2 | A new run starts each player from the last fight of the session, says so, and goes back to the sheets in 1. A long rest the DM marks starts everyone at full | session-plan | cost, state | New |
| T12.3 | One amount on several targets, with half for those who saved, in 2 once chosen, and one step of undo | session-plan | cost, state | New |
| T12.4 | Dice roll beside the amount in ≤ 3, with the stat block in view | session-plan | cost, view | New |
| T12.5 | Escape selects the current turn. A fight's final HP reads in the plan in 1. Its opened row has `Where`, the Timeline event's own field: the place is typed there in 2 with no page change, Timeline shows it, and at 960x640 the next fight's `Start fight` stays in view (W2-D3); `Log · Whole run · Timeline` has one `S` gap on each side of each `·` at every size (X48) | session-plan | cost, state | New |
| T12.6 | A new session shows what the last one left, with nothing to open | session-plan | state | New |
| T12.7 | Setup and Prep show the read-aloud text. Technical details are closed | session-plan | state | New |
| T12.8 | A condition's rule opens from its word on the row, and is gone again, in 2 | session-plan | cost | New |
| T12.9 | Lookup finds words in a session note and keeps the run in view | session-plan | state, view | New |
| T12.10 | A task line is a scene with a box. A tick changes one character. A plain list line gets no row. The empty plan is as today | session-plan-scenes | cost, state | New |
| T12.11 | A scene's link opens its entry in Lookup in 1, and `Back` returns to an earlier entry | session-plan-scenes | cost | New |
| T12.12 | A reader starts a fight in 1, and a scene row's menu in 2. An NPC with no stat block opens the made-up form with its name and focus in HP. After `Close run`, also after a restart, a second `Start fight` starts the same encounter. `Remove…` and `Undo remove encounter` remove and restore an encounter with no saved run; `Removed encounter <name>.` has the success tone | session-plan-scenes, npc-in-lookup, encounter-build | cost, state | New |
| T12.13 | A scene's row matches a fight row: its words at the fights' title column and the title's size at every width, its first line on a fight title's line and its second line at a fight row's pitch, measured on the painted words (X12); a done scene's words and links muted; a scene whose entry is gone says `Not found` in the warning tone on its second line (X14); a done scene's `Add to Log` on its row has no icon (X29); its menu has `Start fight` first and `Remove from tonight` last, each with its icon; folded scenes' `N scenes` has the section caret | session-plan-scenes | view, state | New |
| T12.14 | The fold counts each row as it is when closed: an opened Travel row with its checks does not fold scenes below the next fight at 1200x800, and the scene just added stays in view at 960x640 while the DM types the next one. `Scene added to tonight.` shows under the field, and no row above it moves; `Undo scene` takes a line of its own only when it is wider than the room after the words (X13). A scene's `Undo remove` stays in reach when the fight before it is played or the scenes fold, and puts back only the scene. A result in the footer never folds the scenes, and a refused `Undo scene` says why in the footer once the field is closed | session-plan-scenes, unit test of the plan | state, view | New |
| T12.15 | Beside the encounter editor, Lookup's reader offers no `Start fight`: the editor's primary one is the one there | encounter-build | view | New |
| T18.1 | A fight's loot reaches the note in 1, with its reference and one Undo, and the note shows the block. The row says `In notes`, also after the heading is renamed. The XP line follows the newest block, and no block that exists is changed; an unreadable note stops that search. A made-up NPC at 0 HP gives an XP line that names the award that is not known; the next block still has an XP line, and the sum leaves that award out. A title that fills the row has the action as the last link of the opened row, at the same row height. Undo of one fight's block, after another act, leaves the other act | session-plan, run-loot | cost, state | New |
| T12.0 | A creature made the campaign's own in ≤ 7, with no page change. Party compares passive scores with no sheet open. A Library save after an encounter save is not a conflict | session-plan | cost, state | New |
| T14.2 | A wrong initiative is corrected during combat, as one step of undo, and the current turn stays | session-plan | state | New |
| T14.3 | Exhaustion is one level with a control, and each step replaces the last | session-plan | state | New |
| T14.4 | A fight planned a second time can start a second time | session-plan | state | New |
| T14.5 | After a restart, Close run goes to the page the run began on, in the session the DM chose | session-plan | state | New |
| T14.6 | A group is assembled in the session's plan, with the note beside it. It is linked in the plan when saved, and comes first in the run's Arrivals panel. With a fight open, its row goes to that panel in 1; a group none of whose members can join offers Edit group instead, so its repair stays the next step | session-plan-groups | cost, state | New |
| T14.8 | A creature at 0 HP with loot says Loot on its row, and its card lists the loot. The ended view lists the encounter's loot and each downed creature's, and a loot roll is one step of undo | run-loot | state | New |
| T14.1 | An interrupted run says Resume, and can be deleted with one step of undo. Ended runs are in the history | session-plan | state | New |
| T17.1 | After Close run and Resume, after a restart and after another page, Undo names and takes back the same step on the same turn, in ≤ 1 | run-continue | cost, state | New |
| T17.2 | An ended fight has one control that takes the ending away: Undo while the ending is the newest step, otherwise Continue fight. Play returns to the turn the fight ended on in 1, and Undo puts the ending back with its loot | run-continue | cost, state | New |
| T17.3 | A closed, ended fight that was played last goes on in ≤ 2 from History and in ≤ 3 from the plan's played row | run-continue | cost, state | New |
| T17.4 | After Continue fight, Timeline, the plan row and the Encounters lists show a live fight. After Undo, and after a second ending, they show an ended one. Close run puts the last result in `Timeline.md` at once | run-continue | state | New |
| T18.2 | A line reaches an entry's Log in ≤ 4 from a done scene, stamped as a **Change** at that moment, and one Undo takes back that line. The header's actions follow section 1.2 of the session-cycle design for titles of 10, 13 and 19 letters in Lookup at 960x640 and 1200x800 and on the World page, and every title keeps its width | log-from-play, world-facts, session-plan-scenes, npc-in-lookup | cost, state | New |
| T17.5 | A run whose saved Undo steps cannot be read opens on its turn, says so once, in the run's message footer, and Undo starts again | run-continue | state | New |
| T17.6 | The ended view, the History row, the sentence that stands where Continue fight would be, and the unread-steps message are whole with Lookup open and closed at 960x640, and none of their actions closes or changes Lookup. Beside Continue fight or its reason, the ended header's Undo keeps its target, on the second line where the title's line has no room for it. In History the line under Read-only is `S` below it and `M` above Final state | run-continue | view, state | New |
| T17.7 | After Continue fight, End encounter starts with the outcome of the ending that Continue removed, selected: Enter keeps it and typing replaces it | run-continue | state | New |
| T17.8 | Continue fight is offered only for the fight that was played last. After a later fight or long rest, and while `Timeline.md` cannot be read, the ended view and History offer no Continue fight and say why in its place. When that is no longer so, the control is back | run-continue | state | New |
| T20.1 | An effect with a count joins a row in 3 by the key; beside Lookup at 960x640 the dock has no room for `Effect`, so the pointer takes the Conditions tab's field in 5 and Ctrl+K shows Lookup again; focus returns to Amount. With the longest name the dock has no `Effect`, and the name keeps its size and words; `E` adds the effect through the Conditions tab's field in 4. `Effect` shows its key only while the key works | run-effects, run-long-names, encounter-run | cost, state | New |
| T20.2 | On its turn the effect's words show on the notice line and the row; `Next turn` does not move. A label shows on no notice | run-effects | state | New |
| T20.3 | A count of 10 says 10, then 9 when its turn ends, says `time is up` at 0, and removes nothing. Undo of `Next turn` gives it back, also after a restart | run-effects | state | New |
| T20.4 | Case D: a conflict on a 16-letter name and three reminders that start with the same words keep the notice line's order, and the reminders take only the room between Review and Undo. No row changes its height for its effects, and a count's slot moves no word | run-effects, run-sync-conflict | view, state | New |
| T20.5 | A use is spent in 1 and a spent recharge rolls in 1, on the row, each as one named Undo step. A counted condition's name opens its rule, and its count opens Conditions | run-effects | cost, state | New |
| T20.6 | Damage to a `Conc` row adds its save DC at the end of its second line until the next step, with no action, notice or new line, and only in the room the effects leave | run-effects | state | New |
| T18.3 | `Carry over` shows only while the session has no event and no run, on the Last time line's one line. It adds the recap link, the plan lines (a paused fight has `Resume`) and the threads in 1, below the DM's words. A written recap is kept. After a copied draft became the embed, `Undo carry over` gives back the draft and both properties as they were. After acts on another page and another session, `Undo carry over` puts back the note's bytes. The formatted note shows the recap under `From <session>` | session-carry-over, session-plan | cost, state | New |
| T18.4 | A note the DM did not act on does not change. A new session with no carry-over is the template, and the last session's note changes only by the DM's own acts | session-carry-over, plain-evening | state | New |
| T19.1 | Ctrl+T opens Trackers at its previous control and reading position. A second press restores the previous Lookup view or closes the panel if it was closed. `Back` returns to the reference Lookup held. Ctrl+K opens Lookup with its search selected, even after Trackers | trackers, run-lookup, nav-state | keys, state | New |
| T19.2 | A quick action takes 1, also on an instance's line. `Undo` steps back through the acts of the session being played, also after a restart. The opposite action corrects a value in 1, and ends a notice the wrong press raised when nothing is recorded on it. A press that raises a Due row keeps the pressed action under the pointer. `Add to Timeline` makes a Major event with the act's label and its line, with `Undo add` | trackers | cost, state | New |
| T19.3 | A value that passes a mark raises a Due row above the trackers and the rail's count, on every page. The Run page shows no tracker part except the rail's count. With no house rule note in play the rail says nothing | trackers, run-lookup | state | New |
| T19.4 | Case D, beside the Session page: three notices with four rolls and the result line are in view with no scroll | trackers | view | New |
| T19.5 | The Timeline's day count raises a day mark's Due row and the rail's count, and raising it writes nothing. Days that pass in one step are one row that says how many, with `Done: Day 32`. A clock that goes back takes the row away and keeps what was done. At 960x640 with Lookup narrow, the row, its `Done` and the result line are in view | trackers | view, state | New |
| T19.6 | The house rule note's reader lists the note's problems, also a value below its `min`, and each tracker's history, folded, with its start value. Only a row with another session's stamp has `Remove` in its menu; Remove takes the entry with its press and the notice it raised, and `Undo remove` puts them back in their places after an unrelated act. An entry changed on disk, a later notice that depends on it, a failed save and an unreadable `Trackers.md` write nothing and say so. Costs 6 from the session page | trackers | cost, state | New |
| G1 | Every disabled control states why, in text or a working tooltip | all | state | Fail |
| G2 | Go through every top-level page and back: each page restores section 3 state | nav-state **new** | state | Fail |
| G3 | No dead nav items | nav-state **new** | state | Fail |
| G4 | All pages have no ergonomics violations at 960x640 and one high density | all | `ergonomics.rs` | Not measured |
| G5 | Read text stays readable under every shipped theme | all | look | Fail on fixed-grey screens |
| G6 | The unchanged evening gives the counts it gave before: each task's page transitions, interactions and path, and no counted act misses its control | none | cost, state | Not measured: no audit tool counts the evening now |
| G7 | The plain campaign differs from its reference only by rows of `docs/design/session-cycle.md` section 2.5, each listed in `src/visual_tests/plain_evening/allowed.json`: every view that `SCREENS` names (pages, readers, open menus, hover texts), every act's words and file writes, and every campaign file by its bytes | plain-evening | view, state | Pass |
