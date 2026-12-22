# Splat data design

These notes hold the schema of Splat's content notes and the proposals that build on it. Splat reads and writes the
notes, and a DM runs a fight by hand. A simulator that executes the mechanics is a proposal, and no code runs them.

Built: the content reader and editor, the [SRD import](../srd-import.md) and its
[catalogue](../srd-definitions.md), the [character cache](character-cache.md) with its
[campaign copies](character-content.md), the [character check](character-rule-conversion.md#character-check),
encounters, groups and runs, [rolling](rolling.md), [world notes](world-data.md) and
[trackers](world-and-house-rules.md).

Read these current contracts in order:

1. [Schema overview and first worked slice](schema-draft.md).
2. [Mechanics](mechanics-schema.md): typed expressions, operations, events,
   budgets, effects, casting, mastery and source-specific outcomes.
3. [State](state-schema.md): health, items, relationships, forms and lifecycle.
4. [Campaign and storage](campaign-schema.md): owners, party bindings, phases,
   strategies, sequences, fingerprints and edit recovery.
5. [Official action-resolution rules](action-resolution.md): rule authority,
   timing, expenditure and the user's two scope/ruling decisions.

Review [the complete notes](examples/README.md), [the encounter trace](encounter-trace.md),
[the schema checks](schema-checks.md), and [coverage of all 34 families](schema-coverage.md).

## Field index

All notes require `splat_schema`, `splat_id`, `splat_kind`, `splat_name`; optional
common fields are `splat_key`, `splat_sources`, `splat_origin`, `splat_requires`,
`splat_optional`, and `splat_requires_mechanics`. Required references must resolve
to enabled content in the permitted ownership scope. Unknown engine contracts
block the affected use even if the note parses.

| Kind | Required kind-specific data | Optional supported groups |
| --- | --- | --- |
| package | `splat_namespace` | `splat_placement` |
| campaign | `splat_namespace` | `splat_packages`, `splat_rule_choices`, `splat_party`, `splat_placement` |
| creature | `splat_creature`, stats required by its selected mechanics | `splat_stats`, `splat_proficiencies`, `splat_hit_dice`, `splat_senses`, `splat_languages`, `splat_health`, `splat_initial`, `splat_resources`, `splat_actions`, `splat_effects`, `splat_budgets`, `splat_limits`, `splat_traits`, `splat_forms`, `splat_relationships`, `splat_attack_options`, `splat_inventory_details`, marked inventory tables |
| item | `splat_item` definition | Common mechanics groups above where relevant, plus `splat_parameters` |
| spell | `splat_spell`, `splat_actions` | `splat_parameters`, local effects/rolls/resources as declared |
| effect | `splat_effect` | `splat_parameters` |
| container | `splat_item` EntryRef | `splat_initial`, `splat_inventory_details`, marked inventory tables |
| encounter | `splat_encounter` | All encounter fields defined in Campaign schema |
| encounter_group | `splat_encounter_group` | `side`, optional `encounter`, ordered `members`, with their counts and overrides |
| world | `splat_world` mapping | See the World note schema |
| sequence | `splat_sequence` | Explicit encounter bindings, elapsed/rest steps |
| rule | `splat_rule` | Source attribution and typed implementation parameters |
| rule_group | `splat_rule_group` | Required/optional dependency metadata |
| strategy | `splat_strategy` | Registered policy parameters and declared priorities |
| seed | `splat_seed` | Common metadata; no runtime state or log |
| reference | `splat_reference`, with `executable: false` | Source excerpts; see [import contract](../srd-import.md) |

Optional does not mean unnecessary to execute: a creature without a required
save stat is an editable draft but cannot resolve that save. Draft validity,
reference validity and simulation capability are separate checks.

## Earlier decision records

[Packages](packages.md), [combat](combat.md), [storage](storage.md),
[containers](containers.md), and [the original creature example](creature-example.md)
retain the interview decisions and their earlier illustrative fields. Their
old statements that a schema detail is still open are superseded by the current
contracts above. Agreed scope and user preferences remain in force.

## What is deliberately outside this schema version

Maps/geometry/pathfinding; persisted runs/results/logs; package publishing,
distribution or updates; arbitrary package scripts; automatic interpretation
of readied spells; and a complete encoded catalogue of every published option.
The schema retains unsupported-rule diagnostics rather than silently omitting
mechanics. The Hydra capacity ruling and manual readied-spell tracking remain.

[Markdown layout](markdown-layout.md) defines editable tables and local YAML blocks,
with identity in frontmatter and generated verification records in package reports.

[World and house rules](world-and-house-rules.md) describes roll tables, trackers and the campaign clock.
[World data](world-data.md) describes how world notes keep one home for each fact.
[World and rules: later](world-and-rules-later.md) holds the parts that they defer.

[Rolling](rolling.md) describes rolls of checks, saves, attacks and damage from a stat block or a character sheet.

[Canvases](canvas.md) and [their use beside a session](canvas-ux.md) describe the canvas, and
[Edit a table in a note](note-table-editing.md) describes the table editor.

The [conversion status contract](conversion-status.md) separates an incomplete conversion from a rule that no code
runs.
