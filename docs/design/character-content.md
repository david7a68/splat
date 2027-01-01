# Imported character content

Imported characters are ordinary creature entries. Matching SRD items,
spells, and features use the shared catalogue's canonical UUID references. Other
definitions follow their [import route](#routes-and-the-campaign-package). The catalogue,
content editor, dependency traversal, and encounter roster use the same reader
as authored content. Structural validity does not grant simulation support.

The private `EntitySnapshot` JSON remains a lossless provider cache, not a second
simulation format. Fresh responses and cached records go through
`content_notes()` when published. Campaign Markdown never embeds that snapshot.
The provider cache retains choices, custom fields, and source data for future
conversion; incomplete semantics are reported rather than inferred from prose.
The [rule conversion registry](character-rule-conversion.md) supplies typed
behavior for the source definitions in the cached party.

## Character fields

Existing fields retain their contracts: `splat_stats` contains supplied totals,
`splat_health` selects character zero-HP policy, `splat_resources` contains limits
and known rest recovery, and `splat_initial` holds fetched current amounts.
`splat_proficiencies` contains training and skill proficiency; languages use
`splat_languages`. Multiclass hit dice use `splat_hit_dice.classes`, mapping a
local class key to `{count, die}`. Starting `hit_dice_spent` uses the same keys.
The original single-pool `{count, die}` shape remains valid for authored creatures.

The typed `splat_character` extension contains:

- `level`, `species`, and `classes` (`name`, `level`, optional `subclass`).
- `checks`: names, existing stat keys, proficiency/expertise/half-proficiency,
  and supplied advantage/disadvantage flags.
- `senses`: names and supplied distance text; `defenses`: resistance, immunity,
  and vulnerability names.
- `casting`: supplied ability modifiers, save DCs and attack bonuses, with the
  source class/feature names associated with each total.
- `attacks`: stable local keys for supplied attack profiles, including attack
  bonus, dice/fixed damage, damage type, range and unresolved-save indication.
  Duplicate source rows remain separate. Profile data is not an ability use.
- `features`: named descriptions, known activation, optional resource-pool key,
  and source identity. Descriptions do not implement rules.
- `spells`: normal spell entry references, preparation flags, slot requirement,
  casting ability, supplied override DC, cast level, and restriction text.
- `campaign_options`: inactive, unselected, active, or unknown Dark Bargain,
  Character Thread, and Runestone selections. Active choices have source IDs
  and references to the converted benefits and costs.
- `background`: the background's name, `custom` when the player wrote it, its
  source key, printed description, `feats` it grants, and `feature`, a key in
  `features` for a background feature that is not a feat (2014 backgrounds). The
  background's proficiencies, choices, feats and spells come in with the rest of
  the sheet, so they are not repeated here.
- `details`: player, alignment, faith, lifestyle, gender, age, height, weight,
  eyes, hair, skin, and experience points when the sheet has some.
- `characteristics`: personality traits, ideals, bonds, flaws and appearance.
- `story`: the sheet's notes: backstory, allies, enemies, organizations,
  personal possessions, other holdings and other notes.
- `coins`: cp, sp, ep, gp and pp.
- `companions`: the sheet's Extras, such as a familiar, mount or Wild Shape form.
  Each has a name, creature, group, active flag, description, the stat block's
  printed AC and HP, and the damage and temporary HP the sheet records. The stat
  block is not converted, so a companion is not an encounter participant.
- `custom_items`: items the player wrote on the sheet, with quantity, weight,
  cost, description and notes. They have no item definition, so they have no
  inventory placement.

Custom actions become `features` entries (`custom_action_ID`) with their gaps.
Empty fields are left out. These parts come from the private cache's character
v5 record, so a cached record gains them on its next publication with no new read.
Alignment, lifestyle and creature group names use the IDs from D&D Beyond's
`api/config/json`; an ID that Splat cannot name is a gap, and the source value
stays in the cache. Sheet text in the Markdown body is escaped: each line's
first ASCII punctuation mark gets a backslash, leading spaces go, and `<!--`
becomes `&lt;!--`. So no sheet text can start a heading, code fence, HTML block,
quote, list or table, or hide or end the generated part. One-line values such
as names and gap reasons also lose their line breaks. The note's Splat data keeps
the text exactly as written.

A weapon attack with sufficient data also produces `splat_actions` with normal
activation, targets, rolls and attack steps. Its source-matched rule bindings specify
equipment and feature interactions; unresolved encounter equipment choices are
required inputs. Spell attack totals never create free
weapon actions: casting costs and effects come from their separate spell rules.

`content::character::Sheet` is the strict serialized contract. The entry reader
checks its shape, local keys, stat/resource references and positive levels.
Normal reference validation resolves all spell and inventory dependencies.

## Party members made by hand

A DM who does not use D&D Beyond makes a party member on the Party page (`Add a character`).
Its note is a creature in the campaign's `Characters` folder, beside the linked copies'
`Characters/D&D Beyond`, with the fields a linked copy has where they apply:
`splat_character` (`level`, and the class as one `classes` row; the sheet's other parts empty),
`splat_stats` (`armor_class`, `max_hp`, `initiative`, `passive_perception`, `passive_insight`,
`passive_investigation`, each `{value: N}`), an empty `splat_creature`, and
`splat_party: {guest: bool}`. When the DM sets conditions, their names are in `splat_initial: {conditions: [...]}`,
as for any creature. It has no `splat_external`. Its data block says `Splat data (edit in
Splat)`. Its id follows the rules of any note, so a sync conflict's second copy is two notes with
one id: the Party page names both files, and neither is a member until the DM keeps one. A note
there that does not read is named and stops only itself.

The form and the reader keep to one check (`members::Form::check`, the only maker of
`members::Values`): a note whose value the form would refuse (a level of 21, hit points over
9,999) is named with the form's reason and is not a member. Save changes only the values the DM
changed, each on its own line(s) in the note (the properties, its own fence or the payload), and
every other byte stays: comments, a stat's `unit` and `includes`, a class's subclass. A note with
two or more classes shows its class and level, and they wait for the note (`Ana has two classes.
Edit them in the note.`). A change Splat cannot make in place is refused with the reason.

`splat_party::members::source` is the one test of "is this note a party member, and where is it
from" (linked or by hand); readers of the party take `members::Facts`. Only what needs D&D Beyond
(sync, Refresh) matches on the source. A by-hand note is a member only directly in the
`Characters` folder of the campaign (its path in the campaign), so a note moved elsewhere
(`Retired/Characters`) is not a member anywhere.

This is a new note form; no campaign needs converting.

## Inventory and dependencies

One marked Markdown inventory table is authoritative for starting placements.
Contained items use `<!-- splat:inventory container=item_SOURCE_ID -->` tables.
Each row retains quantity and attunement. `splat_inventory_details` maps row keys
to stable `instance_id`, provider `source_id`, `source_equipped`, and nullable
`charges_used`. An unknown charge maximum does not become an invented pool.
Beyond's equipped flag does not establish hand allocation; ambiguous items are
carried with an explicit required input. Known equipped body armor is worn.

Item entries contain category, known mass, equipment facts, described properties,
known armor/weapon values and containment facts. The import extends `splat_item`
with descriptive `properties` (`name`, `description`), `armor` (`value`,
`contribution: base|bonus`, optional strength requirement), `weapon` (dice,
modifier/fixed damage, type and ranges), and containment `capacity_weight_lb`
and `description`. These are supplied facts, not granted effects or rebuild rules.

Spell entries contain level, school, components/material text, concentration,
ritual, duration, casting-time amount/unit, range and readable description. A
referenced spell does not imply that its action is implemented.

Characters share one definition when their source definitions generate the same note.
For items and spells, the source facts and prose determine the local identity. Editing
the export report alone leaves that identity intact. A different version of a provider
item is a different definition, so independently
refreshed characters cannot conflict. Repeated instances of the same definition within
a sheet share a definition but retain separate inventory row/instance identities.
Matching SRD definitions are not routed. Item rows keep their separate instance
identities, quantities, equipment, and attunement while sharing one definition; spell
bindings keep character-specific casting details.

## Routes and the campaign package

`Campaign Package/Package.md` is a package manifest in the campaign's folder. Its
`splat_import_routes` records where each definition lives. Definitions with no package note
live under `Campaign Package/{Items,Spells,Rules}/`, and a campaign route stores its note's path
(`path`), so one id has one file whatever name a sheet gives it. A route to a package stores the
package and the note's link. The catalogue lists this package, and its entries are private to
the campaign. If another campaign takes over the destination of a sheet or a definition, Splat
names the file and stops before writing. This check also applies to Replace and Undo.

A route stores the source IDs of one generated note in `sources`. A feature and an action
that produce one rule travel together. Separate rules can use the same species note. They keep
their own routes and can return to separate campaign notes.

An existing manifest must have `splat_import_form: 3`. If the form is missing or
unsupported, Splat names the file and leaves it unchanged. A sheet save supplies the
other IDs of the generated note. Splat never infers a group from a shared package entry.
If the same rule already has conflicting routes, the save names them and stops before writing.

A package note says which D&D Beyond definitions it holds:

```yaml
splat_dndbeyond_ids:
- feature:8429477
- action:5119104
```

An absent or blank field means the note lists no IDs. Put even a single ID in a
list of text values. If a sheet save or move needs to change a note with a malformed
list, Splat names the file and field and keeps the original bytes. A sheet can still
use a complete rule without changing the note.

The IDs are `feature:ID`, `action:ID`, `item:KEY`, and `spell:ID`, the same identities as the
[conversion registry](character-rule-conversion.md). A species note can list every trait it
holds. An ID says where a definition's text lives. It does not prove what the rule does:
rule data stays in the registry, pinned to the source text. So a note with many traits takes
only the IDs. A note that holds one item or spell also takes that definition's rule data and
missing facts in its own fields. Its existing values and words stay, and each save adds them
again if a regenerated package lost them.

A definition with no route takes one when a sheet is saved:

1. Exactly one selected note across enabled packages lists any of its IDs. The route goes
   to that note and Splat adds the remaining IDs.
2. Otherwise, the route goes to the campaign package. Characters share a campaign
   package note when their definitions generate the same note.

When different package notes list IDs of the same generated note, one blocked row names
the IDs. List them together on one note to allow the move. A save keeps the route’s destination.
**Package reconciliation** (`campaign_package::check`)
compares the routes with the enabled packages when a campaign opens, when selections are
saved, when Campaign > Packages reloads, and every five minutes. The sidebar shows how many
changes wait in Campaign > Packages. For a definition that no note lists, the check suggests a
note by its words: the source text of an item or spell must end with them, and a rule's words
must be in the character's species note, or in exactly one other note. Words never move
anything by themselves. `campaign_package::apply` carries out the ticked changes.

- **To a package.** Splat checks that each source still belongs to this campaign. If another
  campaign owns a source, Splat names the file and blocks that move. Otherwise Splat adds
  all the IDs to the destination note, changes the routes, and saves each affected sheet.
  One move covers all campaign notes that hold those IDs.
  The old campaign notes stay in place until the DM approves their removal.
- **Back to the campaign package.** Splat writes the campaign definition before it changes
  the route and saves the sheets. It keeps the shared note and its IDs for other campaigns.
  The review checks the campaign ID before using the choices in `Campaign.md`.
  If this campaign’s file is missing or a checked name has no single match, the review
  holds the moves that depend on that choice. Only a readable package file can rule out
  an alias. A missing, repeated or mistyped list mark can leave a checked box
  in doubt. The same applies to an escaped or formatted box, a damaged tick,
  a broken package link or ID and an entry list with a fault. An empty box
  stays clear even after a second list mark. An `x` just outside the box can
  be a misplaced tick, even before a formatted name. In `[ ]Xanathar` the `X`
  starts a registered name and the box stays clear. Settings keeps that name
  even when Splat cannot read the package file. An ID identifies the package,
  but cannot say whether a stray `x` was meant as a tick. In `[x] [ ]Xanathar`
  the two boxes put the choice in doubt. A pasted choice can have a tick
  before a link or a second box before a bullet, as in `[x] [ ] - Guide`.
  Emphasis can surround the whole paste, as in `[x] **x Guide**` or
  `[x] ***- Guide***`. The tick and title can each have their own marks,
  even inside another pair, as in `[x] _**[x]** **Guide**_`. A word in the middle
  can have its own emphasis before punctuation, as in `[x] Field _Guide_: Book`.
  A checked box can touch the title, as in `**[x]**Field _Guide_`.
  A clear box stays clear in `[ ]X Marks _the_ Spot`, even with a package ID.
  Inline code or unfinished formatting can hide a name.
  A name can include bracketed words, as in `[Homebrew] Monsters` or `Book [II]`.
  A Markdown link can start the name or follow a tag, as in
  `[Homebrew]: [Guide](Guide.md)`. Splat cannot rule out its target, even when
  a space splits the link, a parenthesis is missing or a note follows.
  A matching package name takes priority over a link or formatting marks.
  The X in `[x] _X_ Marks the Spot` or `[x] X Marks _the_ Spot` stays part
  of the registered name, even with a damaged ID.
  If a checked name ends in a package ID without its `^`, the review holds a
  return from that package unless the full name matches a real package.
  A link in ordinary list text does not affect the choice.
  When a selected entry is missing, ambiguous or belongs to another package,
  the review holds returns from the package that lists it under `Only:`. It keeps
  direct choices and the entries they require. The review names the file and line
  to fix. A task with an ID takes priority over a name, but a second ticked task
  with the same ID can put that choice in doubt.
  A different package that lists the ID stays a choice for the next review.
- **Update a sheet.** Splat compares the approved routes for the sheet's saved D&D Beyond
  data with the references in its file. A sheet that still needs an approved definition can
  be saved again. An approved destination stays in use while a sheet still needs it.
- **Remove.** A complete read must show that nothing uses the note. Splat archives an
  unchanged generated note with no personal notes and removes its route, if any. If the
  route's file is absent, only the route goes. Two files with one ID block removal.

Apply checks the choices again under the save lock. A changed choice is stale. Before it
writes, Splat checks that each affected sheet can save with the new routes. This includes
sheets that still refer to the old definition even if their saved data no longer includes it.
A sheet that cannot save blocks its moves. A sheet with no file stays absent.

Splat writes the destinations, then `Package.md`, then the sheets. Each write checks the
file it replaces. A failure can leave some of those changes in place. The result names the
failure and any archive made before a removal stopped. Undo covers the files that Apply
actually changed. After an interruption, review the package again to see which changes
remain. Splat does not resume a move automatically.

A campaign route identifies its note by both path and ID. If a different file has that ID
or a different note occupies the path, Splat blocks the move and names the file.
Paths must stay inside the campaign package and cannot pass through a linked folder.
An unreadable file may refer to any note. It blocks moves and removals until Splat can
check the references. A note whose fields are readable but fail validation blocks only
the checks that depend on it.

A new route needs the registered package and a note that belongs to it. Before the first
write, a sheet save checks the owners of the shared notes it will change. Each write
checks the owner, package ID and original bytes again. An unchanged rule can stay linked
while the DM updates the character's hit points. Apply can update only the shared
rules selected for the move. If the sheet also needs a new link, Splat checks the
owner of that note before saving.
Undo checks the owners of the shared notes that Apply changed. If the check fails,
the DM can repair the folder and try Undo again.

An unselected note takes no writes. A partial selection includes the entries its chosen
entries require. If another note occupies a new campaign note's path, a save stops with
a conflict. Replace archives the other note first. Within the app, only one save at a
time reads and replaces the manifest.

To map a definition that the check cannot suggest, add its ID to the right note by hand. An ID on
two notes is blocked until one note has it.

A move is blocked, with its reason shown, when the campaign package's note has edits or
personal notes, when a note that Splat does not generate refers to it, or when a sheet that
uses it has no saved D&D Beyond data.

## Coverage and publication

Splat writes and reads only `splat_import` version 2. Each report lists missing
conversions, unavailable engine adapters and required inputs separately. An item
or spell without converted mechanics still has a fingerprint of its imported
facts and a gap that names what remains to convert. When a package keeps some
of its own facts, the fingerprint covers the merged result. Splat rejects a
missing or stale fingerprint, a malformed gap or an unsupported version.

Refresh does not convert old reports. A definition keyed by its contents can get
a new path on the first export. If this would leave behind an unreadable definition
that the sheet still references, refresh stops and names the file. Keep the original
file and its personal notes when rebuilding that definition. Check links in other
sheets before removing an old file.

The report is separate from the SRD catalogue's `splat_conversion` field.
Import metadata cannot enable execution.

All generated entries are parsed and their references validated against local
definitions plus the shared catalogue before publication. The app already loads
the SRD catalogue and pulls dependencies of campaign creatures into its selection
automatically; users do not need to select the entire SRD package. Offline checks
use `verify-content --with-builtin DIRECTORY`. Every existing file's generated checksum is checked before any
replacement. Dependencies publish before the creature, with atomic replacement
per file. Personal notes survive refresh, and edited generated content blocks the
whole character's publication. A disk failure or an editor racing the writes can
still leave some updated dependencies; this is not a multi-file transaction.

**Replace with D&D Beyond sheet** uses the same checks and order. It replaces only the edited
notes and versions that Party named. It saves each of them as an
`.md.splat-archive` file before replacing it. If a write fails, the notes already replaced go
back. The content reader skips these files.
If an archive already holds the same words, Splat reuses it. For different words,
Splat uses the next free name, `.md.splat-archive.1` and so on.

The offline export example can publish a current cached record without fetching
source data. Move aside an unsupported cache file and sync that character again.

## Sheet presentation

The generated page puts spells and equipment before the longer feature reference.
Descriptions retain paragraph and list breaks. Shared spell links open the official
SRD PDF at the source page; other spell links point to the note that holds the
definition. The structured spell bindings still use canonical catalogue UUIDs.

The Splat content reader displays named imported inventory tables without the
storage keys and UUID columns. Those columns remain in Markdown source because
they carry the inventory schema. Tables without item names retain all columns.
The Party viewer groups spells by level, keeps casting details visible under each
name, and opens full descriptions on demand. **Copy sheet details** in a member's row
menu gives the source and conversion details.
