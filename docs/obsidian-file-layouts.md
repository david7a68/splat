# Obsidian file layouts

Splat reads `splat_schema: 2` and `timeline_version: 2`. It leaves files with
other versions on disk and reports the path and reason. The reader hides
Splat's own front matter. A flagged row stays in its file with a line warning.

Splat keeps no version history for a note. To find an earlier version, check
**File recovery** in Obsidian or the version history in Obsidian Sync.

## Plain notes

A plain note is a Markdown file without a Splat entry type. You can edit its
text in World or Lookup. Splat keeps its properties when it saves the text. The reader shows them in a closed **Properties** section. Its `aliases`
(or `alias`), as one name or a list, are names that links and the search
find. Its `tags` (or `tag`) are words the search finds. If the properties do
not parse, the note still opens, and the reader names the line.

To open or close a folded callout (`> [!secret]- Title`), click the arrow
before the title or use Tab and Enter or Space. The file stays unchanged.
A line that contains only an embed of a note (`![[Note]]` or
`![[Note#Heading]]`) shows that note's words under **From** and a link to it.
**Read only** and a vertical line identify the embedded text.
Embeds inside the shown words show too, three levels deep. An embed that finds
no note, finds two notes with one name, or comes back to a note already shown
says so in its place.

## Campaign words

Splat creates `Campaign words.txt` in the campaign folder the first time you choose
**Add to campaign words**. Use one word per line in UTF-8. Capitalisation does not matter.
You can edit the list in a text editor. Splat reads changes while the campaign is open.
If you use Obsidian Sync, turn on **Sync all other types** to sync this file.

Names in the campaign index and words from registered reference packages count automatically.
They stay in their source files. Removing a package removes its contribution to the dictionary.

## Check files

From the Splat repository, build Splat and run its file checker. Use the path
to a vault, campaign or package.

```sh
devenv shell -- cargo build --locked --bin splat
devenv shell -- ./target/debug/splat check /path/to/folder
```

The checker prints flagged and unreadable files with line numbers and
reasons, followed by totals. Exit status 1 means it found a flagged or
unreadable file. Exit status 2 means the arguments were invalid or it could
not open the folder.

## Stat blocks, spells and items

| Entry | Heading | Table columns |
| --- | --- | --- |
| Creature | `Stat block` | `Stat \| Value` and `Ability \| Score \| Mod \| Save` |
| Spell | `Spell` | `Field \| Value` |
| Item | `Item` | `Field \| Value` |

Edit the table to change a stat. Splat preserves formulas, spacing and other
text. It keeps printed stats in a folded quote callout for reference. It
checks printed modifiers and passive initiative. A bad cell keeps its text
and gets a line warning. The value stays unset. Rejected vitals also show a
warning in the reader.

Table shape hints preserve compound identities and text ranges. Explicit
ritual and concentration rows preserve both true and false values.

### Spell descriptions

Keep the casting facts in the `## Spell` table. Write the spell's effects under
`## Description`. Keep the options, tables, cantrip upgrades and higher-level
casting text there too. Use `###` for headings inside the description.
A new `##` heading, such as `## Personal notes`, ends the description.
Splat keeps the sources in the properties and the mechanics under `## Rule`.

When a campaign opens, Splat adds the heading once to each old spell with a
valid table. An old `## Source text` becomes `## Description`. Splat removes
the repeated casting header only when that section matches the published
spell. It keeps personal notes and checks the generated text of an imported
spell before renewing its checksum. If that check fails or a file changes
during conversion, Splat leaves the file alone.

An external package stays unchanged when you open it. To convert the spells
in a package you maintain, run this command from the Splat repository.

```sh
devenv shell -- cargo run --locked --bin convert-spells -- /path/to/package
```

The command updates spell files in place. It skips converted spells and names
files that need attention. Exit status 1 means a file needs review. Exit status
2 means the arguments were invalid or the folder could not be opened.

## Campaign and World notes

- Campaign files use flat properties, package task items and a Rule/Choice
  table. Clear a package box in Obsidian to disable the package. Splat accepts
  task bullets `-`, `*` and `+`, tab indents, and commas within links.
- A rule choice uses the visible name or link. The next save updates its
  stored ID. An unknown choice gets a line warning.
- World type names are case-insensitive. The built-in values of `splat_type`
  are `npc`, `location`, `organization`, `event` and `storyline`. Custom names still work.
  An Event starts with blank `splat_when` and `splat_until` properties unless
  its template supplies dates. A value such as `12 years ago` counts back from Day 1.
- Use the regular Obsidian `aliases` and `tags` properties. The summary is the
  first paragraph. Use `splat_image` for a campaign image path or wiki link.
  Use `splat_visibility` for `DM only`, `Known to party` or `Partially revealed`.
- Other text fields use `splat_occupation`, `splat_species`, `splat_pronouns`,
  `splat_disposition`, `splat_role`, `splat_category`, `splat_population`,
  `splat_government`, `splat_environment`, `splat_outcome`, `splat_priority`
  and `splat_reward`. Quote numbers such as `'500'` to keep them as text.
- Use a single link for `splat_controlled_by`, `splat_leader`,
  `splat_related_storyline`, `splat_quest_giver` or `splat_parent_storyline`.
  An organization's headquarters uses `splat_home`.
- Use lists of links for `splat_connected_locations`, `splat_allies`,
  `splat_rivals`, `splat_territory`, `splat_participants`, `splat_caused_by`,
  `splat_involved_parties` and `splat_relevant_locations`. Use a list of named
  links for `splat_relationships`. Quote links in YAML. For example, a guild can have
  `splat_leader: '[[Mara]]'` and `splat_relationships: ['Funds [[City Watch]]']`.
  The other pages show these relationships automatically.
- Unique stat block names and
  vault requirement links appear in Properties. Character payloads and
  package routes go in folded Splat data callouts.

## Sessions and runs

Write plan tasks such as `- [ ] [[Bridge Ambush]]`. Splat leaves out the title
property when a session title is empty.

## Templates

Templates are Markdown files in `Templates` in the session folder. Point
Obsidian's core Templates plugin at the same folder to use them there too.
A new session can use any template. A new World note of a type starts from
the template named for its type, such as `NPC.md` or a custom `Faction.md`, if
there is one. If the body starts with the default session heading
`# Session {{number}}: {{title}}`, World uses `# {{title}}` there. The template
file stays unchanged. Splat fills `{{title}}`, `{{date}}`, `{{time}}`, `{{date:<format>}}`
and `{{time:<format>}}` with Obsidian's format words, such as
`{{date:dddd, MMMM Do YYYY}}`. A session template also gets `{{number}}` and
`{{campaign}}`. Splat leaves any other `{{…}}` as written. A template's own
properties stay, and Splat adds its fields to them. A template that holds a
note's identity (a copy of a Splat note, with `splat_id`, `splat_kind` and the
like) makes no note: Splat names the template and those properties.

Splat saves runs as JSON. In Obsidian Sync, enable **other file types** to sync
these files.

## DM screen

The DM screen's grids and tiles are `DM screen.json` in the campaign's root, so a sync carries them to
another computer. In Obsidian Sync, enable **other file types** to sync it. Splat does not need it: without
it the DM screen starts with one grid, `Table`, with Party, Fights and groups, What happened, and Lookup.
Splat writes the file at the first saved change.

```json
{
  "version": 2,
  "grids": [
    { "id": "table", "name": "Table", "tiles": [
      { "id": "party", "col": 0, "row": 0, "cols": 4, "rows": 3,
        "tabs": [{ "id": "view", "kind": "party" }, { "id": "fight", "kind": "run" }] }
    ] }
  ]
}
```

- Each grid has an `id`, a `name` and its `tiles`. Each tile has an `id`, a place in whole cells
  (`col` from 0 to 11, `row` from 0, `cols` and `rows`), and its `tabs` in order.
- Each tab has an `id` within its tile and a `kind` with its settings. A pinned entry has
  `"kind": "entry"` and a `pin` with its `entry` reference and `name`. A `quick-actions` tab keeps
  its ordered `actions` with the same tracker references as the notes. A tab with an unknown kind
  or unreadable settings keeps its fields and shows the fault in its place.
- The active grid and active tabs are kept on this computer. A tile has the minimum span needed
  by every view it holds. On load, Splat brings places inside the columns,
  grows short spans to the minimum, and moves overlapping tiles down to free rows.
- When a campaign opens, Splat converts version 1 with a checked write. Each old kind becomes
  one tab. Entries become one tab per pin in order, and the remembered pin follows its new ID.
  A version 1 edit that arrives while the campaign is open advances on the next successful write.
- A file that does not parse stops only the DM screen, which names the line. A sync conflict's
  copy under another name is ignored.

## Timeline

Splat stores days and events in the Markdown body. The day ID goes in a
`%% splat id=… %%` comment below its heading. The event ID goes at the end of
its list item.

For a fight, `session` is the first session. The `continued_in` field lists
the other session IDs, separated by commas without spaces. A single ID
already forms a list of one, so existing files need no rewrite. The value
`none` means an empty list. The list on the Result line takes precedence
over an older comment below it.

The `order` value in a Splat comment gives the order of fights and live long
rests. When the DM counts a recorded long rest for starting HP, `hp_order`
gives its place for that calculation only. It has no effect on **Continue
fight**. Existing events keep their order and need no rewrite.

## Encounters and groups

Saved encounters use a roster table. Encounter groups use a member table.
Splat names new files after their entries and preserves other tags, properties
and prose when it saves.

- Enter a unique name or `[[Name]]` in the Creature cell. Saving writes a
  named link. If a link contains a pipe, use `\|` in the table. Splat reads both
  escaped and unescaped pipes. The visible link takes precedence over the
  stored ID, which helps resolve moved files.
- Slot keys go in comments in the Note cell. Splat keeps text on both sides
  of the comments. Copying a roster row copies its visible values to a new
  slot. Splat flags a copied party member.
- Use `Side rivals` for a group member's side. In roster Changes, use
  `Start HP 12` for starting HP. Speed accepts `40`, `40 ft` or `40 ft.` and
  saves as `Speed 40 ft.`.
- If a group has an unread row, **Groups**, **Arrivals** and the plan show how
  many members can join. **Edit** opens the regular change form and keeps
  the name and note.

## Character copies and duplicate files

A character copy keeps its identity after a rename. It uses the character's
name once and keeps imported data in a folded section at the end. If Splat
cannot read a copy, a refresh can rewrite it and keep the personal notes if
the generated text still matches its checksum. If the text changed, choose
**Replace with D&D Beyond sheet** to archive the previous file before replacing it.

If you copy a file, the repair names the file that will become a separate
entry. Use **Undo separate entry** beside the result to reverse the repair.
