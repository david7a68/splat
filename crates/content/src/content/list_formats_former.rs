//! The Roster's former header, without `Count`, and its one conversion to the current form.
//! Saved formats are `advance once` (`AGENTS.md`): the reader, the writer and `owned_table` know
//! only the current header. A campaign's encounter notes of the former form are converted when
//! the campaign loads (`splat_campaign::roster_former`), each once; after that, a note with the
//! former header is an ordinary wrong file (`flag`). This module goes when the owner's campaigns
//! are converted.
//!
//! The conversion adds the Count column after Side, each row's cell `1` (the count each row
//! had), and changes nothing else in the file: not the DM's words, not a row it cannot read.
//! It runs over the notes that the load read (`content_workspace::read_campaign_folder`; the
//! reader marks each with `FlagKind::FormerRoster`, so there is no second walk), and it replaces
//! a file only while the file holds the bytes the load read (`file_batch::write`). A note that
//! does not convert, or that changed since, stays as it is, named by its own flag; it stops only
//! itself. The folder is read again only when a note changed.
use super::{Column, Entry, Flag, FlagKind, owned_table, table};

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
