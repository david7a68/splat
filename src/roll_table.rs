//! The roll of a marked table: what the DM typed, the press and its result, in one reader.
use crate::state_context::{Key, Slot, StateContext};
use splat::execution::dice::Random;
pub use splat_campaign::roll_table::*;

#[derive(Clone, Debug, PartialEq)]
pub struct RollResult {
    pub words: String,
    /// The row as written, where 0 is the header.
    pub row: Option<usize>,
}

/// World and Lookup keep their own rolls of one table, and two notes from one template share none.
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

pub struct PendingRoll {
    table: TableKey,
    roll: TableRoll,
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
            Ok(resolved) => (resolved.line, resolved.row),
            Err(error) => (error, None),
        };
        let row = row.and_then(|at| self.source_rows.get(at).copied());
        ctx.set(result_slot(self.table), RollResult { words, row });
    }
}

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

#[derive(Clone, Debug, PartialEq)]
pub enum TableAct {
    Mark(MarkTable),
    Log(String),
}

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

/// Only while they are the words that the reader drew.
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

pub fn roll_alone(roll: &TableRoll) -> Result<ResolvedRoll, String> {
    let seed = crate::hermetic::new_uuid().as_u128() as u64;
    roll.resolve(&mut Random::seeded(seed))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `d2,Gift;1,A net` as a header and its rows.
    fn table(text: &str) -> Vec<Vec<String>> {
        let row = |row: &str| row.split(',').map(str::to_owned).collect();
        text.split(';').map(row).collect()
    }

    #[test]
    fn a_table_without_a_marker_must_imply_its_dice() {
        for (text, dice) in [
            ("d6,Gift;1,a;2–5,b;6,c", Some("1d6")),
            ("Roll,Gift;1–2,a;3,b;4–6,c", Some("1d6")),
            ("2d4,Sum;2-5,a;6-8,b", Some("2d4")),
            ("Roll,Gift;1-2,a;4-6,b", None),
            ("Roll,Gift;1-3,a;4-7,b", None),
            ("Roll,Gift;1-6,a", None),
            ("Roll,Gift;1,a;Two,b", None),
            ("d6,Gift;1-3,a;4-5,b", None),
        ] {
            let found = implied_marker(&table(text)).map(|marker| marker.dice);
            assert_eq!(found.as_deref(), dice, "{text}");
        }
        let bad = table_rows("1d6", &table("d6,Gift;2 to 5,a"));
        assert!(bad.unwrap_err().contains("not “2 to 5”"));
    }

    #[test]
    fn a_marker_names_one_table_and_goes_only_on_the_words_the_reader_drew() {
        let table = "| d2 | Gift |\n|---|---|\n| 1 | [[Wolf Pack]] `howls` |\n| 2 | A net |\n";
        let note = format!(
            "## On the `road`\n\n<!-- splat:rolls key=gifts dice=1d2 per=4h -->\n\n{table}\n<!-- splat:rolls key=lost dice=1d2 -->\n\nWords break the link.\n\n{table}"
        );
        let indexed =
            crate::world::with_named_links(&note, &Default::default(), &Default::default(), false);
        let tables = tables_in([("Road.md", &*note), ("Other.md", &*indexed)]);
        assert_eq!(tables.len(), 1, "the first table with a key decides it");
        let found = &tables[0];
        assert_eq!((found.name(), &*found.dice), ("On the road", "1d2"));
        assert_eq!((found.per.hours(), found.rows.len()), (4, 2));
        for note in [&note, &indexed] {
            let table = &tables_in([("Road.md", &**note)])[0];
            assert_eq!(table.rows[0].text, "Wolf Pack howls");
            assert_eq!(table.linked_words(1), Some("[[Wolf Pack]] howls"));
        }
        for bad in ["key=gifts", "dice=1d6"] {
            let line = format!("<!-- splat:rolls {bad} -->");
            assert!(rolls_marker(&line).unwrap().is_err(), "{bad}");
        }

        for (per, hours) in [("day", 24), ("watch", 8), ("4h", 4), ("0h", 24)] {
            let line = format!("<!-- splat:rolls key=gifts dice=1d6 per={per} -->");
            let per = rolls_marker(&line).unwrap().unwrap().per;
            assert_eq!(per.hours(), hours);
        }

        let two = format!("Intro.\n{table}\n{table}");
        let (key, dice) = ("bees".into(), "1d2".into());
        let marker = Marker {
            key,
            dice,
            per: Per::Day,
        };
        let choice = |words: &str, at| mark_choice(words, at, marker.clone());
        let second = choice(&two, two.rfind(table).unwrap());
        let marked = mark_table(&two, &second).unwrap();
        let line = "<!-- splat:rolls key=bees dice=1d2 -->\n\n";
        assert_eq!(marked, format!("Intro.\n{table}\n{line}{table}"));
        assert_eq!(mark_table(&marked, &second).unwrap_err(), MARK_STALE);
        let first = mark_table(&two, &choice(&two, two.find(table).unwrap())).unwrap();
        assert_eq!(first, format!("Intro.\n\n{line}{table}\n{table}"));
        let quoted = "> | d2 | A |\n> |---|---|\n> | 1 | a |\n> | 2 | b |\n";
        assert!(
            mark_table(quoted, &choice(quoted, 2))
                .unwrap_err()
                .contains("inside a quote")
        );
    }

    #[test]
    fn two_notes_with_one_table_keep_their_own_results() {
        let ctx = crate::state_context::StateContext::new();
        let marker = rolls_marker("<!-- splat:rolls key=gifts dice=1d2 -->")
            .unwrap()
            .unwrap();
        // The row is the one as written, also when the table lists its results backwards.
        let table = table("d2,Gift;2,A net;1,A knife");
        let rows = table_rows_at(&marker.dice, &table).unwrap();
        let (first, second) = (Key::new("reader").with(1), Key::new("reader").with(2));
        ask_in(&ctx, first, &marker, &rows, Some(2));
        take_roll(&ctx)
            .unwrap()
            .settle(&ctx, |roll| roll_alone(&roll));
        let result = result_in(&ctx, first).unwrap();
        assert_eq!(
            (&*result.words, result.row),
            ("Typed 2 on 1d2: A net", Some(1))
        );
        assert!(result_in(&ctx, second).is_none());
    }
}
