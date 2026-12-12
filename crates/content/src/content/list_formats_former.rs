//! One-time campaign conversion for roster headers and side declarations.
//! The reader flags former notes so the load can convert both changes in one
//! checked write. See `splat_campaign::roster_former`. Keep the roster cells
//! intact, including any rows that the reader cannot understand.
use super::super::sides;
use super::{Column, Entry, Flag, FlagKind, Mapping, Value, owned_table, table};

/// A former setup can contain an implicit empty list. Names alone default
/// to hostile. A version distinguishes a deliberate empty list on all subsequent loads.
pub(super) fn read_sides(model: &mut Mapping, flags: &mut Vec<Flag>) {
    if let Some(version) = model.remove("side_rules") {
        if version.as_u64() != Some(1) {
            flags.push(Flag::new(
                1,
                "Unknown side rules. Check the encounter data.".into(),
            ));
        }
        return;
    }
    if advance_sides(model) {
        flags.push(Flag::of(
            FlagKind::FormerSides,
            1,
            "The encounter’s side rules need conversion. Reload the campaign.".into(),
        ));
    }
}

fn advance_sides(model: &mut Mapping) -> bool {
    let Some(sides) = model.get_mut("sides").and_then(Value::as_mapping_mut) else {
        return false;
    };
    let names: Vec<_> = sides
        .keys()
        .filter_map(Value::as_str)
        .filter(|name| sides::custom(name) && sides::encounter(sides, name) == sides::Role::Neutral)
        .map(str::to_owned)
        .collect();
    if names.is_empty() {
        return false;
    }
    for name in names {
        sides::set(sides, &name, true);
    }
    true
}

/// Patch the sides and their names, even on a note with a broken roster row. Refuse
/// the write if the conversion changes any other part of the model.
pub fn convert_sides(path: &str, text: &str) -> Result<String, String> {
    let before = Entry::parse(path, text)?;
    let mut fields = Mapping::new();
    super::super::markdown::read(text, &mut fields)?;
    let data = fields
        .entry(Value::from("splat_list_data"))
        .or_insert_with(|| Value::Mapping(Mapping::new()))
        .as_mapping_mut()
        .ok_or("Invalid encounter data.")?;
    let model = data
        .entry(Value::from("splat_encounter"))
        .or_insert_with(|| Value::Mapping(Mapping::new()))
        .as_mapping_mut()
        .ok_or("Invalid encounter setup.")?;
    let sides = before.fields["splat_encounter"]["sides"]
        .as_mapping()
        .ok_or("Missing sides.")?;
    let stored = model
        .entry(Value::from("sides"))
        .or_insert_with(|| Value::Mapping(Mapping::new()))
        .as_mapping_mut()
        .ok_or("Invalid encounter sides.")?;
    stored.extend(sides.clone());
    model.insert("side_rules".into(), 1.into());
    let names = Value::Sequence(sides.keys().cloned().collect());
    let text = if super::super::front(text)?.fields.get("splat_sides") == Some(&names) {
        text.to_owned()
    } else {
        super::patch_fields(text, &[("splat_sides", Some(names))])?
    };
    let after = super::patch_data(&text, data)?;
    let checked = Entry::parse(path, &after)?;
    // Rows without a saved key take their line number, which can move when the
    // name list grows. Compare their contents independently of that number.
    let values = |mut entry: Entry| {
        if let Some(rows) = entry.fields["splat_encounter"]["roster"].as_sequence_mut() {
            for row in rows {
                if row["key"]
                    .as_str()
                    .is_some_and(|key| key.starts_with("actor_line_"))
                {
                    row["key"] = Value::Null;
                }
            }
        }
        entry.fields.clone()
    };
    if checked
        .flags
        .iter()
        .any(|f| f.kind == FlagKind::FormerSides)
        || *values(checked) != *values(before)
    {
        return Err("Could not convert the encounter’s sides.".into());
    }
    Ok(after)
}

/// The former header.
const HEADER: &[Column] = &[
    Column::Side,
    Column::Creature,
    Column::Name,
    Column::Changes,
    Column::Note,
];

/// The Roster of the former header in `text`, if it has one.
fn former(text: &str) -> Option<super::super::layout::Table> {
    let headers: Vec<&str> = HEADER.iter().map(|c| c.word()).collect();
    table(text, "Roster", &headers)
}

/// Whether the note's Roster has the former header (and so is not read).
pub fn holds(text: &str) -> bool {
    former(text).is_some()
}

/// What the reader says of a Roster with the former header: the note is a wrong file until the
/// DM adds the column.
pub(super) fn flag() -> Flag {
    Flag::of(
        FlagKind::FormerRoster,
        1,
        "The Roster has no Count column. Add a Count column after Side, with 1 in each row.".into(),
    )
}

/// The note `text`, as read, in the current form: its Roster takes the Count column after Side,
/// each row's cell `1`, and its line endings are `\n`. `Ok(None)`: its Roster does not have the
/// former header. `Err`: the note does not convert, with the reason; it stays as it is.
pub fn convert(path: &str, text: &str) -> Result<Option<String>, String> {
    let text = text.replace("\r\n", "\n");
    let Some(roster) = former(&text) else {
        return Ok(None);
    };
    // After the `|` that ends a line's first cell, from `from` on; or the line's end, for a row
    // of one cell with no `|` after it. Never past the line.
    let after_first = |from: usize| -> (usize, &'static str) {
        let end = text[from..].find('\n').map_or(text.len(), |n| from + n);
        match text[from..end].find('|') {
            Some(n) => (from + n + 1, ""),
            None => (end, " |"),
        }
    };
    let mut inserts = Vec::new();
    let header = roster.header.first().ok_or("The Roster has no header.")?;
    inserts.push((after_first(header.range.end), " Count |"));
    // The delimiter row: its first cell ends at its second `|`, or its first when the line has
    // no leading `|`.
    let line = text[header.range.end..]
        .find('\n')
        .map(|n| header.range.end + n + 1)
        .ok_or("The Roster has no delimiter row.")?;
    let lead = text[line..].trim_start_matches([' ', '\t']);
    let from = if lead.starts_with('|') {
        line + (text[line..].len() - lead.len()) + 1
    } else {
        line
    };
    inserts.push((after_first(from), " --- |"));
    for row in &roster.rows {
        let first = row.first().ok_or("A Roster row has no cells.")?;
        inserts.push((after_first(first.range.end), " 1 |"));
    }
    let mut out = text.clone();
    for ((at, close), words) in inserts.into_iter().rev() {
        out.insert_str(at, words);
        out.insert_str(at, close);
    }
    // The current reader takes the converted Roster, with as many rows.
    let entry = Entry::parse(path, &out)?;
    let now = owned_table(&out, false);
    if entry
        .flags
        .iter()
        .any(|flag| flag.kind == FlagKind::FormerRoster)
        || now.is_none_or(|now| now.table.rows.len() != roster.rows.len())
    {
        return Err("Splat could not add the Count column to its Roster.".into());
    }
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A note of the former form, with the DM's words, an escaped `|` in a cell and a row the
    /// reader cannot read: the conversion adds only the Count column, the reader takes the rows
    /// it took before, the bad row stays as it was (with its cell), and a second pass changes
    /// nothing.
    #[test]
    fn a_former_roster_takes_the_count_column_and_nothing_else() {
        let fields = "---\r\nsplat_schema: 2\r\nsplat_id: 00000000-0000-0000-0000-000000000001\r\n\
                      splat_kind: encounter\r\nsplat_name: Rook\r\n---\r\n";
        let body = "\r\n# Rook\r\n\r\nThe bridge groans. | Not a table.\r\n\r\n## Roster\r\n\r\n\
                    | Side | Creature | Name | Changes | Note |\r\n\
                    | --- | --- | --- | --- | --- |\r\n\
                    | enemies | [[Rook]] | Rook \\| the first | | |\r\n\
                    | enemies | [[Rook]] |\r\n\
                    | party | [[Rook]] | | | |\r\n\r\nAfter the table.\r\n";
        let old = format!("{fields}{body}");
        assert!(holds(&old));
        assert!(
            Entry::parse("Rook.md", &old)
                .unwrap()
                .flags
                .iter()
                .any(|flag| flag.kind == FlagKind::FormerRoster),
            "the reader does not read the former header"
        );
        let new = convert("Rook.md", &old).unwrap().expect("a former Roster");
        let wanted = old
            .replace("\r\n", "\n")
            .replace("| Side | Creature |", "| Side | Count | Creature |")
            .replace(
                "| --- | --- | --- | --- | --- |",
                "| --- | --- | --- | --- | --- | --- |",
            )
            .replace("| enemies | [[Rook]]", "| enemies | 1 | [[Rook]]")
            .replace("| party | [[Rook]]", "| party | 1 | [[Rook]]");
        assert_eq!(new, wanted, "only the Count column is added");
        let bare = new.replace(
            "splat_name: Rook",
            "splat_name: Rook\nsplat_sides: [enemies]",
        );
        let bare = Entry::parse("Rook.md", &bare).unwrap();
        assert_eq!(
            bare.fields["splat_encounter"]["sides"]["enemies"]["hostile_to"],
            Value::Sequence(Vec::new()),
            "a bare built-in never names a missing target"
        );
        // A hand-edited roster can omit the party entirely. The conversion keeps
        // its unread row and creates the side the new hostile target refers to.
        let custom = new
            .replace(
                "splat_name: Rook",
                "splat_name: Rook\nsplat_sides: {watch: {hostile_to: []}}",
            )
            .replace("| party |", "| watch |")
            .replace("| enemies |", "| watch |");
        let advanced = convert_sides("Rook.md", &custom).unwrap();
        let converted = Entry::parse("Rook.md", &advanced).unwrap();
        let sides = &converted.fields["splat_encounter"]["sides"];
        assert!(
            sides.get("party").is_some() && sides["watch"]["hostile_to"][0] == "party",
            "the party is a declared target"
        );
        assert!(
            advanced.contains("| watch | 1 | [[Rook]] |\n"),
            "the unread row survives"
        );
        let entry = Entry::parse("Rook.md", &new).unwrap();
        let roster = entry.fields["splat_encounter"]["roster"]
            .as_sequence()
            .unwrap();
        assert_eq!(roster.len(), 2, "the two whole rows read");
        assert_eq!(
            roster[0]["overrides"]["name"].as_str(),
            Some("Rook | the first")
        );
        assert_eq!(
            entry.flags.len(),
            1,
            "the bad row stays a fault: {:?}",
            entry.flags
        );
        assert_eq!(
            convert("Rook.md", &new),
            Ok(None),
            "a second pass changes nothing"
        );
    }
}
