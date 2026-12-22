//! The roll of a marked table: what the DM typed, the press and its result, in one reader.
use crate::state_context::{Key, Slot, StateContext};
use splat::execution::dice::Random;
pub use splat_campaign::roll_table::*;

/// A table's last roll. Only one that found its row offers Copy and Add to Log.
#[derive(Clone, Debug, PartialEq)]
pub struct RollResult {
    pub words: String,
    /// The row as written, where 0 is the header.
    pub row: Option<usize>,
}

/// One table in one reader's document: World and Lookup keep their own rolls of the same table,
/// and two notes from one template share none.
pub type TableKey = Key;

fn result_slot(table: TableKey) -> Slot<RollResult> {
    Slot::new("roll_table").with(table)
}

fn typed_slot(table: TableKey) -> Slot<String> {
    Slot::new("roll_table_typed").with(table)
}

pub fn result_in(ctx: &StateContext, table: TableKey) -> Option<RollResult> {
    ctx.get(result_slot(table))
}

pub fn typed_in(ctx: &StateContext, table: TableKey) -> String {
    ctx.get(typed_slot(table)).unwrap_or_default()
}

pub fn set_typed_in(ctx: &StateContext, table: TableKey, typed: String) {
    ctx.set(typed_slot(table), typed);
}

const REQUEST: Slot<PendingRoll> = Slot::new("roll_table_request");

/// A press, until whoever owns the dice rolls it.
pub struct PendingRoll {
    table: TableKey,
    roll: TableRoll,
    /// The place of each of its rows in the table as written.
    source_rows: Vec<usize>,
}

pub fn take_roll(ctx: &StateContext) -> Option<PendingRoll> {
    ctx.take(REQUEST)
}

impl PendingRoll {
    pub fn settle(
        self,
        ctx: &StateContext,
        resolve: impl FnOnce(TableRoll) -> Result<ResolvedRoll, String>,
    ) {
        let (words, row) = match resolve(self.roll) {
            Ok(resolved) => resolved.into_parts(),
            Err(error) => (error, None),
        };
        let row = row.and_then(|at| self.source_rows.get(at).copied());
        ctx.set(result_slot(self.table), RollResult { words, row });
    }
}

/// Ask for a roll: `typed` is the DM's own, and none rolls the dice.
pub fn ask_in(
    ctx: &StateContext,
    table: TableKey,
    marker: &Marker,
    rows: &[(usize, RollRow)],
    typed: Option<i64>,
) {
    let (source_rows, rows) = rows.iter().cloned().unzip();
    let roll = TableRoll {
        key: marker.key.clone(),
        dice: marker.dice.clone(),
        typed,
        rows,
    };
    let pending = PendingRoll {
        table,
        roll,
        source_rows,
    };
    ctx.set(REQUEST, pending);
}

pub fn typed_not_a_number_in(ctx: &StateContext, table: TableKey) {
    let (words, row) = ("Type a whole number.".to_owned(), None);
    ctx.set(result_slot(table), RollResult { words, row });
}

/// A press under a table that its reader's host acts on (`Markdown::on_table`).
#[derive(Clone, Debug, PartialEq)]
pub enum TableAct {
    /// Write the marker of a table that has none.
    Mark(MarkTable),
    /// These words go to the note's Log.
    Log(String),
}

/// A table to mark, by its place in the words that its reader drew.
#[derive(Clone, Debug, PartialEq)]
pub struct MarkTable {
    start: usize,
    revision: u64,
    pub marker: Marker,
}

fn words_revision(words: &str) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    words.hash(&mut hasher);
    hasher.finish()
}

pub fn mark_choice(words: &str, start: usize, marker: Marker) -> MarkTable {
    MarkTable {
        start,
        revision: words_revision(words),
        marker,
    }
}

pub const MARK_STALE: &str = "The note changed after its table was drawn. Nothing was written. Press Add to roll tables again.";

/// `words` with the marker on the line above its table, only while they are the words that the
/// reader drew.
pub fn mark_table(words: &str, choice: &MarkTable) -> Result<String, String> {
    if words_revision(words) != choice.revision {
        return Err(MARK_STALE.to_owned());
    }
    let marker = marker_line(&choice.marker);
    let (before, table) = words.split_at(choice.start);
    if !before.is_empty() && !before.ends_with('\n') {
        return Err(format!(
            "Splat cannot mark a table inside a quote or a list. Put {marker} on the line above it."
        ));
    }
    let gap = if before.is_empty() || before.ends_with("\n\n") {
        ""
    } else {
        "\n"
    };
    Ok(format!("{before}{gap}{marker}\n\n{table}"))
}

/// With no run open, a table rolls dice of its own.
pub fn roll_alone(roll: &TableRoll) -> Result<ResolvedRoll, String> {
    let seed = crate::hermetic::new_uuid().as_u128() as u64;
    roll.resolve(&mut Random::seeded(seed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_without_a_marker_must_imply_its_dice() {
        let row = |a: &str, b: &str| vec![a.to_owned(), b.to_owned()];
        let head = row("d6", "Result");
        let good = [head.clone(), row("1", "a"), row("2–5", "b"), row("6", "c")];
        // With no marker, a table rolls when it reads safely as a die table: its header names
        // the dice, or its first column covers 1 to a die's size. Anything else is plain.
        let implied = |rows: &[Vec<String>]| implied_marker(rows).map(|m| (m.key, m.dice));
        assert_eq!(
            implied(&good),
            Some(("result".to_owned(), "1d6".to_owned())),
            "a d6 header"
        );
        let roll = |rows: &[(&str, &str)]| {
            std::iter::once(row("Roll", "Gift on the road"))
                .chain(rows.iter().map(|(a, b)| row(a, b)))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            implied(&roll(&[("1–2", "a"), ("3", "b"), ("4–6", "c")])),
            Some(("gift_on_the_road".to_owned(), "1d6".to_owned())),
            "ranges that cover 1 to 6"
        );
        let two = [row("2d4", "Sum"), row("2-5", "a"), row("6-8", "b")];
        assert_eq!(implied(&two).map(|(_, dice)| dice).as_deref(), Some("2d4"));
        for (plain, why) in [
            (roll(&[("1-2", "a"), ("4-6", "b")]), "a gap"),
            (roll(&[("1-3", "a"), ("4-7", "b")]), "7 is no die"),
            (roll(&[("1-6", "a")]), "one row"),
            (roll(&[("1", "a"), ("Two", "b")]), "words"),
            (
                vec![head.clone(), row("1-3", "a"), row("4-5", "b")],
                "short of the header's d6",
            ),
        ] {
            assert_eq!(implied(&plain), None, "{why} is a plain table");
        }
    }

    #[test]
    fn a_bad_first_column_is_named_in_curly_quotes() {
        let row = |a: &str, b: &str| vec![a.to_owned(), b.to_owned()];
        let words = [row("d6", "Result"), row("2 to 5", "a")];
        assert_eq!(
            table_rows("1d6", &words).unwrap_err(),
            "The first column must be a number or a range such as 2-5, not “2 to 5”."
        );
    }

    #[test]
    fn a_typed_result_finds_its_row_without_dice() {
        let roll = TableRoll {
            key: "gifts".into(),
            dice: "1d6".into(),
            typed: Some(4),
            rows: vec![RollRow {
                min: 1,
                max: 6,
                text: "A potion".into(),
            }],
        };
        assert_eq!(
            roll_alone(&roll).unwrap().line(),
            "Typed 4 on 1d6: A potion"
        );
    }

    #[test]
    fn a_marker_finds_the_table_right_after_it_and_no_later_one() {
        let note = "<!-- splat:rolls key=gifts dice=1d2 -->\n\n| d2 | Gift |\n|---|---|\n| 1 | A `knife` |\n| 2 | A net |\n\nWords.\n\n| Plain | Table |\n|---|---|\n| a | b |\n\n<!-- splat:rolls key=lost dice=1d2 -->\n\nWords break the link.\n\n| d2 | Lost |\n|---|---|\n| 1-2 | c |\n";
        let found = marked_tables(note);
        assert_eq!(found.len(), 1);
        let (marker, rows) = &found[0];
        let marker = marker.as_ref().unwrap();
        assert_eq!(
            (marker.key.as_str(), marker.dice.as_str()),
            ("gifts", "1d2")
        );
        assert_eq!(rows.len(), 3, "the heading row and two more");
        assert_eq!(rows[1], ["1", "A knife"]);
        assert_eq!(table_rows("1d2", rows).unwrap()[1].text, "A net");
        // The descriptor that names a table outside its note: its note, its heading, its key
        // and its dice. A heading belongs to the tables under it until the next one.
        let headed = format!("# Gifts\n\n## On the `road`\n\n{note}\n## Empty\n");
        let tables = tables_in([("World/Road.md", headed.as_str()), ("Other.md", note)]);
        assert_eq!(tables.len(), 1, "the first table with a key decides it");
        let table = &tables[0];
        assert_eq!(
            (
                table.path.as_str(),
                table.heading.as_deref(),
                table.key.as_str(),
                table.dice.as_str()
            ),
            ("World/Road.md", Some("On the road"), "gifts", "1d2")
        );
        assert_eq!((table.rows.len(), table.fault()), (2, None));
        assert_eq!((table.name(), &table.per), ("On the road", &Per::Day));
        // A row's words keep a link to an encounter, so a journey's result can offer it.
        let linked = "<!-- splat:rolls key=road dice=1d2 -->\n\n| d2 | Road |\n|---|---|\n| 1 | [[Wolf Pack]] pick up the trail. |\n| 2 | Quiet. |\n";
        assert_eq!(
            tables_in([("Road.md", linked)])[0].linked_words(1),
            Some("[[Wolf Pack]] pick up the trail.")
        );
        // The campaign's index holds a note's links as Markdown links: the row's words read as
        // before, and its linked words name the note again.
        let indexed = crate::world::with_links(linked, &Default::default());
        let table = &tables_in([("Road.md", indexed.as_str())])[0];
        assert_eq!(
            (table.rows[0].text.as_str(), table.linked_words(1)),
            (
                "Wolf Pack pick up the trail.",
                Some("[[Wolf Pack]] pick up the trail.")
            )
        );
        let plain = &tables_in([("World/Other.md", note)])[0];
        assert_eq!((plain.heading.as_deref(), plain.name()), (None, "Other"));
        // The one writer of a marker takes the table at the bytes the reader chose, on the
        // words it chose them on: of two equal tables, the one pressed.
        let same = "| d2 | A |\n|---|---|\n| 1 | a |\n| 2 | b |";
        let two = format!("Intro.\n{same}\n\n{same}\n");
        let marker = Marker {
            key: "bees".into(),
            dice: "1d2".into(),
            per: Per::Day,
        };
        let second = mark_choice(&two, two.rfind(same).unwrap(), marker.clone());
        let marked = mark_table(&two, &second).unwrap();
        assert_eq!(
            marked,
            format!("Intro.\n{same}\n\n<!-- splat:rolls key=bees dice=1d2 -->\n\n{same}\n")
        );
        assert_eq!(marked_tables(&marked).len(), 1);
        // The first table follows a line of words: a blank line keeps the words a paragraph.
        let first = mark_choice(&two, two.find(same).unwrap(), marker.clone());
        assert!(
            mark_table(&two, &first)
                .unwrap()
                .starts_with("Intro.\n\n<!-- splat:rolls")
        );
        // A choice made on other words is refused, not moved.
        assert_eq!(mark_table(&marked, &second).unwrap_err(), MARK_STALE);
        let quoted = "> | d2 | A |\n> |---|---|\n> | 1 | a |\n> | 2 | b |\n";
        let choice = mark_choice(quoted, 2, marker.clone());
        assert!(
            mark_table(quoted, &choice)
                .unwrap_err()
                .contains("inside a quote")
        );
    }

    /// Two notes with one table (two notes from one template) in one reader keep their own
    /// results: the reader's key holds the document.
    #[test]
    fn two_notes_with_one_table_keep_their_own_results() {
        let ctx = crate::state_context::StateContext::new();
        let marker = rolls_marker("<!-- splat:rolls key=gifts dice=1d2 -->\n").unwrap();
        let table = vec![
            vec!["d2".to_owned(), "Gift".to_owned()],
            vec!["1".to_owned(), "A knife".to_owned()],
            vec!["2".to_owned(), "A net".to_owned()],
        ];
        let reader = Key::new("reader");
        let first = reader.with(1);
        let second = reader.with(2);
        let marker = marker.unwrap();
        let rows = table_rows_at(&marker.dice, &table).unwrap();
        ask_in(&ctx, first, &marker, &rows, Some(2));
        take_roll(&ctx)
            .expect("the roll")
            .settle(&ctx, |roll| roll_alone(&roll));
        assert_eq!(
            (
                result_in(&ctx, first).and_then(|result| result.row),
                result_in(&ctx, first).map(|result| result.words)
            ),
            (Some(2), Some("Typed 2 on 1d2: A net".to_owned())),
            "the note that rolled has its result"
        );
        assert!(
            result_in(&ctx, second).is_none(),
            "the other note's table has no result"
        );
        // A table written with its later results first: the result's row is the row as
        // written, not its place by result.
        let swapped = vec![table[0].clone(), table[2].clone(), table[1].clone()];
        let rows = table_rows_at(&marker.dice, &swapped).unwrap();
        ask_in(&ctx, second, &marker, &rows, Some(2));
        take_roll(&ctx)
            .expect("the roll")
            .settle(&ctx, |roll| roll_alone(&roll));
        assert_eq!(
            result_in(&ctx, second).and_then(|result| result.row),
            Some(1),
            "the matched row is the one written for 2"
        );
    }

    #[test]
    fn markers_need_their_key_and_dice() {
        let marker = |per: &str| {
            rolls_marker(&format!("<!-- splat:rolls key=gifts dice=1d6{per} -->\n"))
                .unwrap()
                .unwrap()
        };
        assert_eq!(
            marker(""),
            Marker {
                key: "gifts".to_owned(),
                dice: "1d6".to_owned(),
                per: Per::Day
            }
        );
        // F9: the interval, with its words after the dice. A word that cannot be read rolls one
        // check each day, and says so.
        for (per, read, hours, words) in [
            (" per=day", Per::Day, 24, "each day"),
            (" per=watch", Per::Watch, 8, "each watch"),
            (" per=4h", Per::Hours(4), 4, "every 4 hours"),
            (" per=1h", Per::Hours(1), 1, "every hour"),
            (" per=0h", Per::NotRead("0h".into()), 24, "each day"),
            (
                " per=fortnight",
                Per::NotRead("fortnight".into()),
                24,
                "each day",
            ),
        ] {
            let found = marker(per).per;
            assert_eq!(
                (&found, found.hours(), found.words().as_str()),
                (&read, hours, words)
            );
        }
        assert!(matches!(
            rolls_marker("<!-- splat:rolls key=gifts -->"),
            Some(Err(_))
        ));
        assert!(rolls_marker("<!-- splat:inventory -->").is_none());
    }
}
