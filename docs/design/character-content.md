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
The [rule conversion registry](character-rule-conversion.md) now supplies typed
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
`splat_party: {guest: bool}`. It has no `splat_external`. Its data block says `Splat data (edit in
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
A different version of a provider item is a different definition, so independently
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
the campaign.

A route stores the source IDs of one generated note in `sources`. A feature and an action
that produce one rule travel together. Separate rules can use the same species note. They keep
their own routes and can return to separate campaign notes.

Saved formats advance once (`AGENTS.md`). On first read Splat converts the manifest in place
to `splat_import_form: 3`. Form 2 keeps its recorded paths. A manifest without a form gets
each missing campaign path from the note with that ID, preferring the expected name, then the
first path in order. With no readable match Splat uses the expected name. A broken file at
another path can therefore leave two copies when repaired. The conversion keeps pending moves
and links and removes an empty move record. Each old package route starts with its
recorded provider ID. A sheet save supplies
the other IDs of the generated note. Splat never infers a group from a shared package entry.
If the same rule already has conflicting routes, the save names them and stops before writing
or clearing an outstanding move. An unknown form stops conversion and names the file.

A package note says which D&D Beyond definitions it holds:

```yaml
splat_dndbeyond_ids:
- feature:8429477
- action:5119104
```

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
2. Otherwise, or if it already has a note in the former `Definitions/<character UUID>/` folder,
   the route goes to the campaign package. The former folder's notes retire as other former
   copies do. Characters share a campaign package note when their definitions generate the same
   note.

When different package notes list IDs of the same generated note, one blocked row names
the IDs. List them together on one note to allow the move. A save keeps the route’s destination.
**Package reconciliation** (`campaign_package::check`)
compares the routes with the enabled packages when a campaign opens, when selections are
saved, when Campaign > Packages reloads, and every five minutes. The sidebar shows how many
changes wait in Campaign > Packages. For a definition that no note lists, the check suggests a
note by its words: the source text of an item or spell must end with them, and a rule's words
must be in the character's species note, or in exactly one other note. Words never move
anything by themselves. `campaign_package::apply` carries out the ticked changes:

- **To a package**: the note gets all the IDs, the route changes, and each sheet that carries the
  definition saves again. The campaign package note goes to an archive once no sheet uses it.
- **Back to the campaign package**: the route changes, and each sheet that carries it saves
  again. The package note keeps its ID and data, because other campaigns can use them. Another
  package that lists the ID stays a choice, so the check offers it.
- **Remove**: no entry refers to the definition. The note goes to an archive, then the route
  goes. A removal names one file by its path and ID: two notes with the same ID block it. A campaign
  route's note is the note at the route's path with the route's ID, and nothing else: a move whose
  note is somewhere else, or whose path holds another note, is blocked and says where it is. A
  removal whose note is not at its path removes only the route. A path in the manifest that is not
  a note in the campaign package refuses the save and names `Package.md` and the route.

Apply is one recoverable operation. **Plan**: a fresh check under the save lock, and a dry run of
every sheet save against the new routes; a choice that changed since the review is stale, and a
sheet that cannot save refuses its moves, before any write. **Commit**: one guarded replace of
`Package.md` writes the new routes and a record of each move (`splat_import_moves`: the old
route, the old note, and the sheets that still owe a save). **Finish**: each sheet that owes a
save saves (any later save of that sheet also pays), the old note goes to its archive, and the
record goes. A failure or a crash after the commit leaves the record, and every later check
shows one row, "finish its move", for it and nothing else for what it names. A removal that
stopped half way leaves a `.md.splat-retiring` file, which the check also offers to finish.
Review checks a waiting sheet once per check, outside the save lock. Apply repeats the check
under the lock. A folder at a sheet’s path record blocks its save and names the path. A
failed removal reports the archive it already made. The last completed move removes the
move record field from the manifest.

One move takes every campaign note that holds its ID, and each old note's route goes only when
that note went to its archive. A move back to the campaign package gives the route its new id
and its note's path, once. A move whose package note is not available when it finishes (its
package is not enabled, the note is gone from it, or two files there have its ID) ends, but keeps
its old notes; the next check offers the move back and the removal. A note that Splat cannot
parse is an ordinary state, but it may use anything, or be any note or sheet: while one does
not parse, no move, removal or payment of a sheet that has no file runs, and each such row names
the first file that cannot be read. A move's holders come from the routes, so one shared move
row stands for all of them, and a holder has no row of its own while it stands. A route that
notes use, whose own note is not found while a file cannot be read, and that no shared move takes
in, is one row, "cannot be checked". A note that parses but whose references cannot be read
still stops every clean-up and removal. Recovery touches no file outside the campaign package,
and none through a linked folder. Apply saves the sheets that carry a moved definition
or still use its old place. Those saves write only the package notes of its moves and leave
former copies for the next refresh. The result says, for each choice, what happened: moved,
removed, stale, unfinished or not done.

A package whose
manifest is not the one registered takes no routes or writes, and a route's note takes no writes
while the campaign does not select it. A save does not overwrite a note of another ID at a new
note's path: it stops with a conflict, and Replace archives that note first. A partial selection counts the entries that its chosen entries require. One save
at a time reads and replaces the manifest, within the app.

To map a definition that the check cannot suggest, add its ID to the right note by hand. An ID on
two notes is blocked until one note has it.

A move is blocked, with its reason shown, when the campaign package's note has edits or
personal notes, when a note that Splat does not generate refers to it, or when a sheet that
uses it has no saved D&D Beyond data.

## Coverage and publication

`splat_import` version 2 records incomplete conversion, unavailable engine adapters,
and required inputs separately, with a fingerprint of the converted mechanics.
Version 1 (`{version: 1, gaps: [{path, reason}]}`) remains readable. Gaps record incomplete conversion
at specific fields. It is valid on creatures, spells and items, and is separate
from the SRD catalogue's source-specific `splat_conversion` contract.
Unknown import versions or malformed gap records fail parsing. Import metadata
cannot enable execution; the current proof compiler rejects it.

All generated entries are parsed and their references validated against local
definitions plus the shared catalogue before publication. The app already loads
the SRD catalogue and pulls dependencies of campaign creatures into its selection
automatically; users do not need to select the entire SRD package. Offline checks
use `verify-content --with-builtin DIRECTORY`. Every existing file's generated checksum is checked before any
replacement. Dependencies publish before the creature, with atomic replacement
per file. Personal notes survive refresh, and edited generated content blocks the
whole character's publication. A disk failure or an editor racing the writes can
still leave some updated dependencies; this is not a multi-file transaction.
The importer retires the former per-character definitions, SRD copies, and matched
item/spell wrappers by saving their exact
bytes as `.md.splat-archive` files, which the content reader does not index.
It keeps copies with personal annotations or references from other current
campaign entries at their original paths, including dependencies of retained
copies. Edited generated content or conflicting archives block publication.
All retirement checks run before writes; archives are created only after the
replacement creature has been saved. This migration never edits shared SRD files.
**Force read** uses the same checks and order. It archives each edited note before it
replaces that note. It archives an edited former copy, unless another entry needs that
copy or the copy has personal notes. Such a copy stays, and its edits become its
generated content. A conflicting archive never changes: the new bytes take the next
unused name, `.md.splat-archive.1` and so on.

A cached record creates the current content on its next publication, and the offline
export example does this without fetching source data. Splat does not read a record
that an earlier version wrote: sync that character once first. Existing creature UUIDs
and note paths stay unchanged.

## Sheet presentation

The generated page puts spells and equipment before the longer feature reference.
Descriptions retain paragraph and list breaks. Shared spell links open the official
SRD PDF at the source page; other spell links point to the note that holds the
definition. The structured spell bindings still use canonical catalogue UUIDs.

The Splat content reader displays named imported inventory tables without the
storage keys and UUID columns. Those columns remain in Markdown source because
they carry the inventory schema. Tables without item names retain all columns.
The Party viewer groups spells by level, keeps casting details visible under each
name, and opens full descriptions on demand. Source and conversion details remain
on the Source & parity tab.
