# Splat

Splat helps a game master plan encounters for D&D campaigns.

## Language

**Campaign**:
A local campaign managed in Splat, with a name and a folder for its files.
_Avoid_: Project

**D&D Beyond campaign**:
A campaign hosted on D&D Beyond. It can be linked to one local campaign;
a local campaign can have one such link or remain unlinked.

**File act**:
One action that saves, creates or removes one or more files. Its result keeps
the exact bytes before and after the action so Undo can put them back.

**Active campaign**:
The one local campaign currently selected by the user.

**Shared library**:
The collection of reusable packages available across campaigns. Every shared
entry belongs to a package.

**Campaign copy**:
An independently editable copy of a shared entry owned by one campaign. It
retains shared dependencies and may remember its origin; it does not require
the original entry to remain available. A link by a name that the copy and its
origin share opens the copy. A copy in a package is not a campaign copy: a name
it shares with its origin still asks which one.

**Package**:
A collection of reusable game content and rules that a campaign can enable in
whole or in part. Homebrew and externally supplied packages have the same role.
_Avoid_: Source, module

**Package registration**:
The association between a package's identity and its location on this computer,
which makes it available to Splat's shared library.

**Package manifest**:
The identity, description, and collection-level metadata of a package.

**Campaign manifest**:
A campaign's identity, display name, and content configuration, including its
package selections and rule choices, kept with the campaign.

**Source**:
The origin of content or a rule, such as a sourcebook or homebrew author.
A package can include material from multiple sources.

**Package selection**:
The content and rules a campaign enables from a package. Enabling content makes
it available through the package; creating an independent campaign copy is a
separate action.

**Rule**:
A definition of how the game behaves. Rules can be presented for people to read
and used to determine simulation outcomes.

**Rule group**:
A named set of related rules enabled together so that their behavior remains
complete.

**Required dependency**:
Content or rules needed by another enabled entry. A campaign selection includes
these dependencies and is incomplete when one is unavailable.

**Rule conflict**:
Incompatible rules that affect the same behavior. The campaign must explicitly
choose which rule applies; loading order does not decide it.

**My Homebrew**:
The default package for shared content created by the user.

**Copy origin**:
The shared entry from which a campaign copy was made. It records the copy's
history without requiring that original entry to remain available.

**Unsupported rule**:
A rule whose behavior Splat cannot currently simulate. It prevents simulation
that needs that behavior, while the related content remains viewable and editable.

**Core package**:
The package that supplies the campaign's standard game rules. Splat initially
uses the D&D 2024 core package by default.

**Entry**:
An individually identifiable item of package content, such as a creature,
spell, or encounter template. Entries can have the same name without being
the same item.

**Entry reference**:
A reference to a particular entry by UUID or resource key, optionally accompanied
by an Obsidian link for navigation.

**Resource key**:
A readable namespaced identifier such as `dnd2024:spells/bless`, independent of
a note's display name and filesystem location.

**Namespace**:
The name belonging to a package or campaign that qualifies the resource keys
of its content, unique among the owners registered in Splat.

**Identity conflict**:
Two distinct notes claiming the same entry identity, requiring the user to
identify which keeps that identity and which becomes a new entry.

**Unsaved work**:
Words or choices the DM would have to recreate, or an operation that needs a
decision before closing. A local draft keeps unfinished work on this computer
without submitting it.

**Earlier version**:
What a file or a local draft held before Splat replaced or removed it. This
computer keeps it for 30 days, outside the campaign.
_Avoid_: Backup, archive, snapshot

**Draft entry**:
An incomplete or invalid entry retained for editing. Simulations that require
its unresolved content cannot run until the issues are corrected.

**Campaign rule choice**:
A campaign-wide choice of which rule applies when alternatives exist.
An encounter template uses the campaign's choices.

**Mechanic**:
A named game behavior, such as taking a long rest, for which the campaign chooses
the applicable rule. Content using that mechanic follows the campaign's choice.

**Inline control**:
An interactive element within rendered descriptive text that invokes a defined
roll or other supported interaction. Its behavior comes from structured mechanics,
not from interpreting the surrounding prose.

**Action tile**:
One action of a creature or a character, read from its rules text or its sheet:
an attack, a save DC or damage. In a run, a tile arms its action; outside a run,
it previews.

**Armed action**:
An action waiting for targets in a run. Each row shows the chance to hit it; a
click on a row rolls against it and puts the damage in Amount. A player's attack
only targets, and the DM types the damage the player rolled.

**Inspiration rule**:
The rule entry that says what a player character's inspiration does, from the
campaign's packages or notes: a reroll after the roll (SRD 5.2.1) or advantage
before it (SRD 5.1). No ruleset is the default; a campaign with several picks one.

**Encounter participant**:
One particular creature or character taking part in an encounter run, with its
own current combat state. An inline control used during play acts on that participant.

**Combat model**:
The stats, actions, resources, effects, inventory, and consumables used to resolve
combat for both monsters and player characters.

**Encounter template**:
A reusable definition of an encounter's roster, starting setup, and triggered
phases.

**Encounter roster**:
The party members, creatures, or combination of both selected for an encounter,
including participants that enter during a later phase.

**Encounter side**:
A group of participants assigned to the same side of an encounter, independently
of their creature type or membership in a campaign's party.

**Encounter difficulty**:
The word that compares an encounter's XP with the party's XP budget from the campaign's
rules: Low, Moderate, High or Above High. Splat shows it and blocks nothing.
_Avoid_: Rating, challenge.

**Encounter group**:
A reusable, named list of creatures with counts, a default side, and notes, owned by
a campaign. It is for any encounter, or it belongs to one encounter, and then only runs
of that encounter offer it. The DM adds it to a running encounter when it arrives. Each
addition creates new participants. It is not a side, which sorts participants within one
encounter; not a roster, whose participants one encounter always starts with; not a rule group, which enables
rules together; and not an initiative group, which shares a turn order position.
_Avoid_: Team, wave, spawn group

**Made-up creature**:
A creature the DM names and gives HP while a run is open, with no note behind it. It joins
as an encounter group's members do, and it lives only in that run's saved state. It is not a
campaign creature, and it does not become one.
_Avoid_: Temporary creature, custom monster

**Override**:
An explicit change an encounter roster slot or encounter group member builds in to
one creature, such as a custom name or extra HP. It belongs to that slot or member,
is applied when the participant is created, and is always shown beside the value it
replaces. It never changes the creature's entry. To change a creature everywhere,
use a campaign copy.
_Avoid_: Variant, scaling

**Loot**:
What the party can take after a fight. An encounter has its own, in its note's `## Loot` list, and a roster slot
or encounter group member can give its one creature some. A line is words, or a roll on a roll table by its key.
A roll's result stays with its line in the run, and the log has it too. Loot is not an override, because it changes nothing about the creature,
but it is kept beside a slot's overrides and frozen into a run in the same way.
_Avoid_: Treasure, drops

**Encounter phase**:
A part of an encounter governed by triggers that can cause participants to enter
or leave combat. Phases have independent triggers and can overlap.

**Encounter trigger**:
An event or condition that causes a planned change in an encounter, once by
default or repeatedly when explicitly configured.

**World**:
The fictional setting of a campaign, as notes and entries.
_Avoid_: Setting, which is confused with app settings.

**World note**:
A plain Markdown file in a campaign. Its path is its identity. Editing its text adds no Splat fields.

**World entry**:
A note with a Splat identity that represents something in the world.

**NPC**:
A world entry for a person the DM plays. It can point at a stat block, and it is not a creature entry.

**NPC generator**:
A Lookup action that rolls a name and three attributes (look, manner, want) from the campaign's marked tables or built-in lists. Nothing is written until the DM saves the result as an NPC.

**Location**:
A world entry for a place. Locations can be inside other locations.

**Place**:
Where an entry is now. **Here** lists the entries directly in that place.

**Home base**:
Where an entry is based. **Residents** includes entries that are away. Moving an entry leaves its home base in place.

**Line**:
One list item, one paragraph or one table row of a note. A line that links to a page or names it is a fact about that page, and Splat shows it there.
_Avoid_: Mention, backlink.

**Summary**:
The first paragraph of a world entry, which says what the subject is.

**Relationship**:
A named link between World entries. The source entry holds the fact. Both entries show it.

**Visibility**:
The DM's record of what the party knows about an entry. File access stays the same.

**Organization**:
A built-in World type for a group such as a faction, guild or company. It can have a home base.

**Group**:
A world entry that other entries are part of, such as a faction, a team or a Power. Its **members** name it in their own notes.

**Event**:
A World entry about something that happened. The built-in Event type offers When and Until.
A date on any type puts the entry in History. Dates count back from Day 1 of the campaign clock.
_Avoid_: Timeline event, which is a thing that happened in play.

**Log**:
The last heading of a world entry, with one line for each thing that play changed. The DM can also add a line in
their own words, with `Add to Log`.
_Avoid_: Ledger, which is the history of trackers.

**Open question**:
An unticked task line in a world note about a fact the DM has yet to decide. An answer stays on that line.

**Open thread**:
An unchecked task in the session's Open threads or Next time section. A link names a subject of the task.
Carry over brings unfinished threads to the next session. Each session keeps its own copy.

**Storyline**:
A World note about a lead or a goal that can span sessions. Its status describes the party's
intent. A session task can link to it. Completing the task leaves the storyline unchanged.

**Storyline reminder**:
A private prompt for the DM, linked to the person or place where it matters. It stays in the
storyline until the DM removes it or records what happened, even if the party drops the goal.

**Recent play**:
Lines about a subject in session notes and World Logs. A line names its source. A link alone says nothing about who heard it.

**House rule note**:
A rule entry with `implementation: splat:house_rules` whose `splat_members` hold trackers and day marks. It counts nothing until
it is in play.

**Hold**:
In the note editor, the time the left button is held over a drag. The selection follows the pointer, and no
block opens or closes until the release (or a key) ends the hold; then the selection's blocks open.

**In play**:
The campaign's list of active house rule notes (`splat_in_play` in `Campaign.md`), with a switch for each note in
Campaign → Rules and runs. A note that is not in play keeps its history and raises no notice.

**Tracker**:
A named number, defined in a house rule note, with its history in the ledger. A tracker with `per` has one value
for each of its words, its **instances**.

**Quick action**:
A named press that makes one or more linked changes, which undo as one.

**Mark**:
A value that raises a notice when a tracker's value rises past it. A mark never acts.

**Day mark**:
A mark on the campaign's day count, at one day (`at`) or every so many days from a day (`every`, `from`). Its
notice is open while the day count has reached its day and no ledger entry ends it. Days of one mark that are due
together are one Due row.

**Due list**:
The open notices: what a mark raised and the DM has not yet finished with `Done` or `Dismiss`.

**Ledger**:
`Trackers.md` in the campaign's root: one ordered list of tracker acts. It is the trackers' history.

**Tracker history**:
One tracker's entries of the ledger, with its start value, in its house rule note's reader. **Delete** there takes
an entry out of the ledger, with one Undo.

**Trackers**:
The view of the Lookup panel that holds the trackers and the Due list. Ctrl+T shows it and goes back.
_Avoid_: Tracker panel, which would be a third panel beside Lookup and Notes.

**Roll table**:
An existing Markdown table that a marker makes rollable. The marker can say how often a journey rolls it (`per`).
A table with no marker whose first column is a die's ranges rolls in the reader; `Add to roll tables` writes its
marker, so loot, journeys and the NPC generator can roll it by its key.

**Travel check**:
One roll on a marked table for one day or watch of a Travel event, kept with that event by its offset from the
journey's start.
_Avoid_: Random encounter roll, which names no journey.

**Campaign clock**:
The one count of standard hours, computed from the timeline, whatever world the party is on.

**Session**:
One meeting of the table, with its notes in a Markdown file in the campaign's folder.

**Session being played**:
The session started by **Play session**, a fight from the DM screen, live combat or a recording.
Opening setup from Encounters, reading History and preparing a note leave play alone. Quick notes,
automatic World Log entries, party rests, recording and combat share this session.
It stays active until End play or a deliberate switch. After a restart it is still in play, and takes
work again when the DM selects Resume session. A live fight that continues after restart
can already take notes for its session.
_Avoid_: Playing, current session (the one that takes new events, also with no session in play).

**Played session**:
A session with a record of its play: words under What happened, a recording, a fight in the timeline, or play that
ended since Splat opened. A past date alone is no record.

**DM screen**:
The page the DM keeps open at the table: tiles on a grid, each showing part of one session or the campaign. The
session is the one being played, else the one that play would start or resume. Always the full term, never "screen" alone, which means the monitor.
_Avoid_: Dashboard, board.

**Tile**:
One box on the DM screen, with a place and a size on its grid. It shows one of its tabs at a time.
_Avoid_: Widget (a kit part), panel (Lookup, Notes), card.

**Grid**:
One arrangement of tiles on the DM screen. The DM screen holds one or more grids and shows one at a time.
_Avoid_: Desktop, space, page, layout.

**Tab**:
One view in a DM screen tile, such as the party, a note section, or a pinned entry.

**Pin**:
An entry kept as a tab of a tile on the DM screen until the DM closes it.
_Avoid_: Bookmark, favourite.

**Session plan**:
The scenes, fights and groups under the plan heading of a session's note, as the DM wrote them. The note holds
the plan, so that Obsidian sees it too.

**Rewards**:
What the party received in a fight: its loot results and, where the notes use XP, its XP, as one block in the
session note that starts with the fight's Timeline reference. The note owns it; Splat writes it once and never
rewrites it.
_Avoid_: Treasure.

**Scene**:
A task line of a session's plan that is not a fight or a group, with a done mark: a talk, a person to meet, a
place, a secret to reveal.
_Avoid_: Plan item, task, to-do.

**Carry-over**:
The act that adds the last session's recap link, plan lines that were not played and open threads to a
session's note. The note's `carried_from` and `carried_parts` say what it carried. When a paused fight
comes over, `carried_fights` links its run to the new line. Carry-over copies no HP to another session.
Carried state stays inside one session.

**Carried state**:
Each player’s HP and temporary HP from their last fight in the session since a counted long rest.
Without a later fight, that rest gives full HP where Splat knows the maximum. A newer correction
on Party takes priority. A confirmed long rest for one player on their sheet sets aside their
last fight until they fight again or Splat closes.
See [Starting HP and rests](docs/sessions-and-timeline.md#starting-hp-and-rests).

**Party rest**:
A short or long rest the DM takes in play from **Party**, the DM screen or the live session’s **Events**.
It adds a Timeline event and a long rest counts for starting HP. With a connection it asks before
sending the rest once to each eligible sheet on D&D Beyond. A rest for one player goes to that sheet
only. Planning a rest adds a scene reminder. Recording a rest adds a historical event, with a separate
choice to count a long rest for starting HP.

**Order of play**:
The order in which fights were last played and long rests were ruled, across the campaign. Carried state follows
it, and not the order of events in the story. The Timeline keeps it: a fight takes the next place when the DM plays
it. **Continue fight** is offered only for the fight that is last in it.
_Avoid_: Timeline order, which is the story's.

**Session template**:
Markdown a new session's notes start from, built in or owned by the campaign.

**Timeline**:
The campaign's record of what happened in the story, in order. It stands apart from any session.

**Timeline event**:
One encounter, rest, travel interval, day or other major event on the timeline, with a stable
ID that a note can refer to. It can belong to a session.

**Timeline reference**:
A link to one timeline event, `[[Timeline#^id|words]]`. Only Splat follows a link to a Day.
Splat and Obsidian both follow links to other events.

**Recording**:
Audio of a session, captured by the host's recorder and kept beside the campaign's notes.

**Raw transcript**:
The words of a recording as the speech service heard them. Nothing changes it later.

**Clean transcript**:
A raw transcript with its errors corrected and its events marked by an LLM, then checked against
the raw words by a second pass.

**Event marker**:
A suggestion in a transcript, written by an LLM, that a timeline event starts there. It reaches
the timeline only when the DM adds it.

**Encounter sequence**:
A series of encounters with explicit elapsed time and rests, across which
participants retain their HP, resources, inventory, and ongoing effects.

**Encounter run**:
One playthrough or simulation of an encounter, with its own participants,
current HP, spent resources, and active effects. The code calls it a fight.

**Effect**:
Words that the DM pins to one participant of a run. It can have a time (a count
of rounds, or on its turn), a count of uses, a recharge, or an initiative count to
remind at, and the turn that moves it (its clock). It stays in that run,
in the participant's one condition entry: an official condition with a time is
that condition with its count. Splat counts it and shows it, and never removes it.
_Avoid_: Custom condition, timer

**Reminder**:
The words of an effect that has a time, on the run's notice line during its
participant's turn. Words with no time, and the words of an encounter or an older
run, do not remind.

**Retired encounter**:
An encounter template with an ended run, unless it is marked repeatable. It is not a state in its
note. It leaves the ready list and stays reachable from its ended runs in History.
_Avoid_: Archived

**Completion condition**:
An objective or state that ends an encounter automatically when satisfied.
An encounter can also be ended manually.

**End reason**:
The reason an encounter run stopped, such as meeting a completion condition,
a manual ending, or reaching a simulation limit.

**Encounter outcome**:
The result of an encounter run for its sides or objectives, recorded separately
from why the run stopped.

**Simulation trial**:
One automatic evaluation of an encounter or sequence from its selected starting
state, contributing one result to a simulation report.

**Simulation seed**:
The value that initializes a trial's random choices. Reproducing the trial also
requires the same inputs and compatible simulation behavior.

**Seed record**:
Saved metadata for regenerating a simulation trial, including its seed, setup
reference, engine identification, and input fingerprints. It does not preserve
the original inputs or results.

**Initiative method**:
The campaign's rule for establishing turn order, including individual or grouped
initiative.

**Initiative group**:
A set of participants that share an initiative position while retaining their
individual identities and combat state.

**Roster order**:
The explicit order of participants in an encounter roster, used as a stable
fallback when initiative does not decide their order.

**Simulation strategy**:
The policy that selects a participant's combat choices during simulation.
The applicable rules determine which choices are allowed and their outcomes.

**Combat sync**:
The background exchange of a linked character's HP, death saves, conditions, spell slots and limited
uses with D&D Beyond. One switch covers all linked sheets on Party. Each fight has a separate
choice for its linked participants. Refresh party reads sheets without changing either choice.

**Controller**:
The person or strategy that makes a participant's permitted choices. A control
effect can change the controller without changing which creature it controls.

**Party member**:
A character in the campaign's party: a campaign creature note with a character sheet. It is
linked (a copy of a D&D Beyond sheet, in `Characters/D&D Beyond`) or made by hand on the Party
page (in `Characters`, with a `splat_party` mark). A **guest** is a member made by hand who plays
today but is not a member of the campaign. Both kinds count everywhere the party is read.

**Party binding**:
The association between an encounter's party slot and a campaign's party member.
It lets a shared encounter use different parties without owning their characters.

**Creature relationship**:
A source-defined connection between particular creatures, such as a grapple,
summoning, control or possession. Its rules determine the effects and how it ends.

**Form profile**:
The rules for which statistics, health, equipment and effects a creature retains
or changes in another form, including how that form ends.

**Readied spell**:
A spell already cast whose energy is held for a declared trigger. Its remaining
opportunity, Concentration and release follow its rules and the controller's
permitted choices.

**Item definition**:
The reusable description and rules of an item, separate from particular items
carried by creatures or kept in containers.

**Inventory item**:
An item or quantity of identical items held in an inventory, with its own
equipment state. Items with different individual state are tracked separately.

**Container**:
An item that can hold other items, such as a barrel, backpack, or Bag of Holding.
It has its own storage rules and can exist without a creature carrying it.

**Container setup**:
An authored starting configuration for a container and its contents, which can
be used when preparing an encounter or a creature's inventory.
Each placement creates an independent container and contents. Moving an
existing container preserves that container and its contents.

**Container capacity**:
The limits on a container's contents, such as weight, volume, or item count,
as specified by its rules.

**Carried weight**:
The weight an item contributes to its holder, including any effect of its
contents according to the item's rules.

**Inventory row key**:
A stable local identifier for an inventory item or stack within an inventory,
independent of row order and item display name.

**Equipment requirement**:
A condition an inventory item must meet to grant an action or effect, such as
being worn, wielded, or attuned to its bearer.

**Supplied stat**:
A stat given as a stated value, with information about the contributions already
included in that value when known.

**Calculated stat**:
A stat whose value is determined from identified contributions using the
applicable rules.

**Resource pool**:
A named supply spent by one or more abilities, with a current amount, a limit,
and one or more mechanisms for recovery. A creature or item can have several
distinct pools.

**Active effect**:
An ongoing game effect on a participant, with an origin and an end condition.
It can change the participant's effective stats without changing their base stats.

**Effect application**:
A group of related effects produced by one spell casting or ability use.
Its effects can affect different participants and have different end conditions.

**Roll scope**:
The set of targets or resolutions that use one roll result, as specified by
the applicable rule.

**Action resolution**:
The stages through which an ability use selects targets, spends resources,
makes rolls, and applies effects, as required by its rules.

**Action use**:
One attempt to perform an ability by a particular participant, with its selected
targets, costs, outcomes, and any item that grants it. One use can contain
several separate attack resolutions.

**Action budget**:
A limited permission to act, with its own eligible uses and refresh timing.
An extra reaction restricted to opportunity attacks is a separate permission
from an ordinary reaction.

**Damage component**:
One typed contribution to damage, such as the fire part of a hit that also
deals piercing damage. Several components can belong to one damage event.

**Damage event**:
One instance of damage against a participant, with its cause and applicable
components. Its rules determine adjustments and the effects it triggers.

**Standalone roll**:
A roll of an ability's dice expression, or of any dice expression during a run,
that displays a result without using the ability, spending resources, or changing
a participant's state. It goes to the run's Log and is not an Undo step. A later
ability use does not automatically reuse this result.

**Reaction opportunity**:
A point during play at which a qualifying participant can use a reaction,
as specified by that reaction's trigger and timing.

**Nested reaction**:
A reaction triggered during the resolution of another reaction. Its timing
rules determine when it resolves before the interrupted resolution continues.

**Target eligibility**:
The conditions that determine whether a participant can be affected by an
ability or effect, including when those conditions must be checked.

**Targeting assumption**:
An explicit simplification used to determine reachability or affected targets
in a simulation without spatial calculations.

**Stacking key**:
The identity used by rules to match effects that count as the same mechanic
when deciding how their contributions combine.

**Effect tag**:
A category used to describe an effect, such as a spell effect or an AC bonus.
Sharing a tag does not by itself make effects conflict.

**Suppressed effect**:
An ongoing effect whose contribution is temporarily excluded by a stacking rule.
Its duration continues, and it can contribute again if the rule permits.

**Preview roll**:
A roll made while browsing a definition, without changing an encounter
participant or the shared definition.

**Campaign-owned entry**:
Content owned directly by one campaign, either created there or copied from
shared content. It does not need to belong to a package.

**Share to package**:
Make campaign-owned content available in a shared package. The user chooses
whether to create a shared copy or move the existing entry into the package.

**Campaign package**:
The package that holds a campaign's imported definitions when no enabled package
note lists their D&D Beyond ID. It stays in the campaign's folder and is private to that campaign.
_Avoid_: Campaign-owned entry, which the DM creates or copies.

**D&D Beyond ID**:
The provider's identity for a definition, such as `feature:8429477`. A package note
lists the definitions it holds in `splat_dndbeyond_ids`. One note can list many.

**Import route**:
The recorded place of one imported source definition: a note in an enabled
package, or the campaign package. A route stands until the DM approves a change.

**Package reconciliation**:
The check of import routes against the packages that a campaign enables. It lists
definitions that can move to a package, must return to the campaign package, or no
longer have a use. Nothing moves until the DM applies the change.

**Conversion gap**:
A source rule that still needs a complete typed definition or an explicit
interpretation. Extracting its numbers or keeping its prose does not close it.

**Engine gap**:
A specified rule contract for which the engine has no implementation. The list of
implemented contracts is in Rust code, so content cannot close a gap by itself.

**Character check**:
A comparison of a D&D Beyond character with what the SRD rules give for its classes,
levels and choices. It reports differences and changes nothing: D&D Beyond stays the
source of truth.

**Class link**:
A reviewed, source-pinned match between a D&D Beyond class and an SRD class. A class
with no link is not compared, because a name alone does not prove the edition.
