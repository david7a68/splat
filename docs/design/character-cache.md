# Imported character records

Status: implemented for the party viewer, campaign content, and encounter roster.
Campaign copies use the [shared character content schema](character-content.md).
Simulation execution remains separate work.

## Shared creature definition and fetched state

`character::EntitySnapshot` holds these parts:

- `definition`: note-model `splat_kind: creature`, stable `splat_id`, name,
  `splat_creature`, `splat_stats`, `splat_health`, and `splat_resources`.
  Creature, Stat, Health, and Pool reuse the engine's existing types.
- `initial`: current HP, temporary HP, death saves, conditions, inspiration,
  remaining resources, and spent hit dice. Current amounts do not replace pool
  maxima or template stats.
- `inventory`: stable item-instance and definition UUIDs, quantity, source
  container, equipment and attunement state, item definition and source details.
  Two identical items remain separate instances.
- `character`: level, species, classes, checks and proficiency/advantage flags,
  attacks, casting values, senses, defenses, features, and spells.
- `source`: provider IDs, separate retrieval times, a source fingerprint and the
  complete raw-v5 and SCDS records. The raw record holds the modification time
  when the provider supplies it.
- `coverage`: what was supplied, what was normalized locally, and remaining gaps.

The creature UUID derives from the provider and character ID, not the name,
account, or campaign. Item-instance UUIDs include their character and source
instance IDs. Renaming does not change identity.

`EntitySnapshot::entry()` emits the normal Markdown/YAML `Entry` shape and runs
it through the existing creature reader. `splat_initial` carries starting state;
`splat_external` identifies the provider and read-only source. The content reader
recognizes this provenance field. The execution compiler continues to reject
unsupported imported state and provenance rather than treating the record as an
executable character. The manual encounter roster already copies starting state into a run; simulation
requires separate mechanics coverage.

## Data parity

The adapter reads two first-party services:

1. Character v5 supplies descriptions, choices, inventory, slot usage, class
   progression, feature uses, custom values, and other detailed source fields.
2. SCDS supplies calculated abilities and saves, AC, HP, skills and flags,
   initiative, passive senses, speeds, attacks, defenses, and casting values.

SCDS values are stored as supplied stats with `dndbeyond:supplied_total` in
`includes`. The viewer does not recalculate or add modifiers to those totals.
It retains all source fields, including fields not shown in a dedicated panel.

Single-class slot pools use v5 class progression and usage. Feature uses follow
v5 limited-use fields: fixed maxima, ability/proficiency additions or multipliers,
and number used. Source recovery
rules are preserved, but rest execution is not implemented. Multiclass resource
normalization and arbitrary formula-based feature uses remain explicitly marked
as gaps. Computed attacks and spellcasting totals still work for such characters.

The services return independent responses and provide no shared revision token.
A successful combined read is not proof that both services reflect the same edit.
The record keeps both retrieval times; follow-up reads after events allow delayed
computed results to catch up. Missing or invalid required data fails the refresh
and preserves the previous local copy. No guessed stat replaces a missing total.

## Local storage

Application-owned records live at:

```text
$XDG_DATA_HOME/splat/characters/<local-campaign-uuid>/<remote-campaign-id>/<character-id>.json
```

On Linux, the default root is `~/.local/share/splat/characters`. Each version 3
JSON file contains only the two service responses and their source information.
This includes both IDs, both read times and the fingerprint. Every read takes
current HP, temporary HP and death saves from the raw sheet when available.
The calculated totals supply missing groups and maximum HP. A roster refresh
therefore keeps a combat correction while the calculated service catches up.
Splat derives the creature, inventory and sheet again on load through the same
code as a fresh read.

Party names each unreadable, unsupported or misplaced record, keeps the file and
loads the other sheets. Move the file aside and sync again to fetch a fresh copy.
Package moves need all the cached sheets, so a bad record stops the move.
The app also writes a campaign Markdown copy as described below. Neither form
introduces a second authoritative inventory table.
A `roster-index` records the most recently fetched membership; removed members
remain on disk but no longer appear when that roster is loaded offline.

The portrait a player chose on D&D Beyond is kept next to the record, as a square
PNG named `<character-id>-<hash of its address>.png`. A sheet update downloads it once,
without the session, and only from D&D Beyond's own hosts. A new portrait replaces the old
one. If there is no portrait, Party shows the first letter of the character's name. A
failed download shows a warning, and the sheet still updates.

Writes use a private temporary file, flush, and atomic replacement. Invalid or
unsupported existing records are retained and reported. Credentials remain in
the keyring and memory, never in these records. Cached characters can be viewed
offline. The UI distinguishes cached copies from records checked in this session.
An account/campaign change discards active requests and subscriptions; it does not
delete the local campaign's saved records.

## Live updates

Party holds the accepted sheet for each character. The roster, rest and fight
readers deliver confirmed sheets to that store. The editor keeps pending values
and the baseline for its own request. The run owns the current fight.
One publisher checks the writer for every automatic update, including reads
from the offline cache. A manual refresh can save on any computer. Only the
reviewed replacement action can archive a local edit and replace it.

While D&D Beyond is connected and the active campaign is linked, Splat reads
the party on every page. A character update event triggers a read, then a
second read to catch delayed computed values. A read about once a minute
covers missed events. When the stream is down and Party is open, Splat
polls every 15 seconds. Provider errors can delay these reads.

The Rust tests use synthetic data for cache round trips and event routing.
The `live-party` example uses the desktop keyring to read the active campaign's
party from D&D Beyond. It checks the supplied totals, writes and reads a
temporary character cache, and opens the campaign event stream. It sends no edits.

```sh
devenv shell -- cargo run --locked -p splat-party --example live-party
```

[Party transport](../../src/party_sync.rs) · [Combat sync transport](../../src/combat_sync.rs)

## User-side campaign copies

Cache loads and successful sheet reads create `Characters/D&D Beyond/<character name>.md`
in the campaign folder. Later writes follow the sheet's ID, even after a move or rename.
If two files share the ID, Splat names both and waits for the DM to keep one.
The note's model uses the existing creature definition, `splat_initial`, and
`splat_external`. The body includes readable attacks, features, spells and authoritative inventory
tables. Separate item and spell notes supply referenced definitions. Typed
`splat_character` and `splat_import` fields retain sheet details and conversion
gaps. Full provider responses remain only in the private JSON cache. See the
[character content contract](character-content.md) for schema extensions and
publication behavior.

Each file has a checksum for generated content and a Personal notes section.
Refreshes preserve everything after the checksum. A file that fails its checksum, or an
unmanaged file, blocks replacement and produces a visible warning. A copy that Splat cannot
read follows the same checksum, and its properties say which note it is. When they name the note
that the refresh writes there and the generated text is unchanged, the refresh writes it again.
Any other file that Splat cannot read counts as edited, whatever its checksum. A
mention in the body never identifies a sheet. If a file changes during a save,
Splat reads it again. To resume updates, move the edited file aside or choose
**Replace with D&D Beyond sheet**. Splat fetches the character again, keeps each edited
file's exact bytes in an archive, and then replaces it. Personal notes carry over when
the checksum line is still readable. Files without edits do not change their personal
notes, and nothing is written until every check passes. Writes use a temporary file
and atomic replacement, with a check for edits before replacement. External editors can still race the
final rename. Campaign/account cancellation uses the same gate as cache writes.
Removed party members' files remain as historical copies, with their fetch time;
only the current roster appears in the viewer. These files update when records
are loaded or fetched, not while the app is closed.

To publish an existing cache without network access:
`cargo run --example export_campaign_characters -- <local-campaign-uuid> <ddb-campaign-id> <absolute-campaign-folder>`.
