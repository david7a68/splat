# SRD 5.2.1 definition conversion

The whole catalogue is converted: **1,970 typed rule specifications**, plus
**95 informational entries**. All **2,065** inventoried entries are accounted
for, and no `source_rules` conversion gaps remain. Rust code implements 35 of the
contracts, all for the [character check](design/character-rule-conversion.md#character-check);
the other 1,935 are data that the readers show.

| Content | Definitions |
| --- | ---: |
| Creatures | 336 |
| Spells | 339 |
| Magic items | 258 |
| Glossary entries | 155 |
| Classes / subclasses | 12 / 12 |
| Class feature entries | 232 |
| Backgrounds / species / feats | 4 / 9 / 17 |
| Ordinary equipment, including weapons and armor | 157 |
| Class progression tables | 12 |
| Other rule sections | 522 |

The [coverage inventory](../builtin/dnd2024-definitions/coverage.json) records
definition keys, source pages, status, engine gaps and note hashes. The specifications live once in the
note bodies. The authored interface of each rule (its inputs, outputs, events and engine capabilities)
stays in the `contract` block of its [reviewed specification](../scripts/srd_inputs/specifications/).
Splat ships no generated registry of these interfaces.

## What was converted

Each rule-bearing note contains a source-specific registered rule contract
with explicit parameters in [marked tables and local YAML blocks](design/markdown-layout.md).
Frontmatter holds identity and source citations. These parameters include targets, save and attack outcomes,
scaling, choices, traits, conditions, durations, resources, recovery, forms,
spell grants, equipment effects, inventory capacities, restrictions and exceptions.
Source prose alone does not make a note specified.

The converter reads [reviewed specifications](../scripts/srd_inputs/specifications/)
stored as Markdown with YAML front matter.
The converter merges these specifications with the original stat/header/table
extraction to produce the built-in Markdown library. Each spell stores its casting
facts once in the `## Spell` table. `## Description` holds the complete rules text,
including choices, tables, creature stat blocks, cantrip upgrades and higher-level
effects. The spell's `splat_origin` points to the reference note with the printed
header and page links. `splat_sources` gives the page numbers. The input documents
cite the bundled official CC-BY SRD. Splat ships no third-party mechanical database.

All 240 class progression rows retain their numeric columns and have typed
feature grants. Warlock Pact Magic remains distinct from ordinary spell slots.
All 38 weapons and 13 armor/shield rows retain their values and have typed usage
rules. Item and spell variants, random tables, species legacy tables, pack
contents, spell lists, traps, hazards and character options are encoded within
the definitions that own them. Variants can be parameters/options within one
entry; the count does not imply each variant has a separate UUID.

Several source extractions mixed table columns into neighboring notes. Research
used the original page layout to place those mechanics under the right owner,
including the Apparatus of the Crab controls, species tables, and Giant Fly's
neighboring item prose. Source references and the PDF remain unchanged.

## Edited reading text

[`scripts/srd_inputs/reading.yaml`](../scripts/srd_inputs/reading.yaml) supplies
reviewed reading summaries and explicit links, starting with Bard Subclass.
Regeneration adds these as optional `splat_reading` metadata and preserves the
published source body. Each summary pins its source hash; conversion fails if
that source changes or an entry or link target is unknown. Update a summary and
its hash only after comparing the published wording. Do not paraphrase rules in
the renderer. Reading metadata is excluded from mechanical fingerprints and
required dependencies.

## Creature habitats

The SRD does not print a creature's habitat. The 2024 Monster Manual prints one
under each stat block, for example `Habitat: Underdark, Underwater`.
[`scripts/srd_inputs/habitats.yaml`](../scripts/srd_inputs/habitats.yaml) gives
each SRD creature its habitat and Monster Manual page, or `null` for the six
stat blocks that only a spell or feature prints. Conversion adds the value as
the creature's `Habitat` row and cites the page in `splat_sources`. Conversion
fails if a creature is missing from the file or the file names an unknown
creature. The values came from a community transcription of the Monster Manual
(the 5etools `bestiary-xmm.json` data). Check a changed value against the book
before you commit it.

Library and the encounter creature search use the habitat with the creature's
other facts ([search terms](app-behavior.md#notes-readers-and-search)).

## Conversion is distinct from engine support

A **conversion gap** means a rule lacks a complete typed specification. There
are none in this catalogue. An **engine gap** means that no Rust code implements the
contract. The `engine_gaps` field in the coverage names every contract that a definition
requires. [`content::adapters`](../crates/content/src/content/adapters.rs) lists the implemented
ones, so the generated notes and saved character copies stay unchanged when a gap closes.

The 35 implemented contracts are the 12 progression tables, 12 subclasses and 11 subclass
selection features. [`character::build`](../crates/character/src/character/build.rs) handles what they
specify and rejects unknown fields. It returns results and never changes a character's state.

Related contracts stay open because they ask for more:

- Class notes also specify inventory changes and tool choices.
- Ability Score Improvement and Epic Boon also specify feat grants and their effects.
- Wizard Subclass also specifies spellbook copying.
- A feature's own behavior: the table grants Rage, but Rage's contract is still a gap.

The source-specific contracts are specifications, not plugins. Their parameters are data, never
scripts. Splat has no engine that plays a definition: the live run reads attacks, saves and
damage from the stat blocks and spells. A change to a content declaration cannot register code.

## Source rulings and required inputs

The Young White Dragon's Intelligence save modifier is **−2**. Page 340 of
the PDF prints an unsigned `2`. The project ruled on 2026-11-01 that this was
a printing error. `source.txt` preserves the printed value. The converter
uses the correction in [the transcription patches](../scripts/srd_inputs/transcription_patches.json).

Narrow source ambiguities are explicit case inputs or rule selections, not
invented defaults or generic manual-resolution fallbacks:

- Creation: duration for minerals absent from its material-duration table.
- Flesh to Stone: whether its initial failed save counts toward the three failures.
- Control Weather: time to restore normal weather gradually after the spell ends.
- Ioun Stone: absorption of a spell larger than the remaining lifetime budget.
- Land vehicles: differing travel-pace statements on pages 12 and 192.

[`scripts/srd_inputs/adjudications.yaml`](../scripts/srd_inputs/adjudications.yaml) lists these cases.
Normal source-authorized GM choices, such as Wish's Reshape Reality mode, remain explicit choices.
The truncated Telekinesis example adds no guessed rule.

## Reproduce and verify

From the repository root, with Python, PyYAML and Poppler available:

```sh
devenv shell -- cargo build --locked --bin format-notes
devenv shell -- python3 scripts/convert_srd_definitions.py --check
devenv shell -- python3 -m unittest discover -s scripts -p 'test_*.py'
devenv shell -- cargo run --locked --bin verify-content
```

The conversion command requires a research specification for every entry.
`--allow-partial` is a development option that cannot pass the final conversion
gate. Omit `--check` to regenerate. Regeneration refuses to overwrite edited
notes or remove unknown files. It does not write campaign data.

Mapped tables keep variants, pack contents, spell references and their usage
limits, and simple roll results together. Stable row keys attach complex details.
The reader rebuilds the same typed specifications from them. Where a source table says the same
as a mapped table, the note keeps the mapped one, with its citations.
