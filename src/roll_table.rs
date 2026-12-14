//! Roll tables: a one-line marker above a table in any note makes it rollable. A row has no
//! effect by itself. The Markdown reader draws the control, and the app decides whose dice roll.
use crate::state_context::{Key, Slot, StateContext};
use splat::execution::dice::Random;
pub use splat_campaign::roll_table::*;

/// One table's last roll, for the marker key it was rolled with: a marker with another key
/// shows none of it.
#[derive(Clone)]
struct RollState {
    key: String,
    result: RollResult,
}

#[derive(Clone)]
enum RollResult {
    /// The row as written, where 0 is the header.
    Matched {
        words: String,
        row: usize,
    },
    Warning(String),
}

/// The words a reader shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Document {
    /// A note or an entry, by its id.
    Note(uuid::Uuid),
    /// The reader's own words, which are no note (a host that shows one set of words).
    HostWords,
}

/// Whose roll tables these are: one reader (World's, Lookup's, a DM screen tile's) showing one
/// document. Its only maker takes the document, so two notes with the same table (two notes
/// from one template) never share a typed roll or a result, also in one reader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reader(Key);

impl Reader {
    /// The roll tables of `document` in the reader `reader`.
    pub fn new(reader: Key, document: Document) -> Self {
        Self(reader.with(document))
    }

    /// The table whose Roll control starts at source byte `at` of the reader's words and that
    /// is made of `made_of` (its marker and rows, as the reader fingerprints them). A change of
    /// the words moves it with its control (`carry_in`). A table made of other words at the
    /// same byte (a sync replaced it while its note was closed) is another table: it finds none
    /// of the old one's typed roll, result or pending roll.
    pub fn table(self, at: usize, made_of: u64) -> TableKey {
        TableKey(self.0.with((at, made_of)))
    }
}

/// One roll table in one reader's document: the one key of its result AND of its typed roll,
/// so neither can be kept for the table alone or for the reader alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TableKey(Key);

/// One table's roll state. World and Lookup showing the same table keep their own typed roll,
/// result and field (round 26 AE1).
fn roll_state(table: TableKey) -> Slot<RollState> {
    Slot::new("roll_table").with(table.0)
}

/// One table's roll state for the marker key `key`.
fn state_of(ctx: &StateContext, table: TableKey, key: &str) -> Option<RollState> {
    ctx.get(roll_state(table)).filter(|state| state.key == key)
}

/// One table's typed roll, while the DM types it.
fn typed_slot(table: TableKey) -> Slot<String> {
    Slot::new("roll_table_typed").with(table.0)
}

/// One table's typed roll in one reader.
pub fn typed_in(ctx: &StateContext, table: TableKey) -> String {
    ctx.get(typed_slot(table)).unwrap_or_default()
}

/// Keep one table's typed roll in one reader; give the one it had.
pub fn set_typed_in(ctx: &StateContext, table: TableKey, typed: String) -> String {
    let old = typed_in(ctx, table);
    ctx.put(typed_slot(table), (!typed.is_empty()).then_some(typed));
    old
}

/// The pending roll.
const REQUEST: Slot<TableRoll> = Slot::new("roll_table_request");

/// The table that asked for the pending roll, and its marker key, so its result goes back to
/// that reader only.
/// The table that asked for the roll, its key, and its rows' results with their rows as written
/// (`Rolls::rows`), which find the row the result matched.
const REQUESTER: Slot<Requester> = Slot::new("roll_table_requester");

/// The table that asked for a roll, its key, and each row's results with its row as written.
type Requester = (TableKey, String, Vec<(i64, i64, usize)>);

pub fn take_roll(ctx: &StateContext) -> Option<TableRoll> {
    ctx.take(REQUEST)
}

/// Show a roll's result under its table, in the reader that asked for it.
pub fn settle_roll(ctx: &StateContext, result: String) {
    let Some((table, key, ranges)) = ctx.take(REQUESTER) else {
        return;
    };
    let value = result
        .split_whitespace()
        .nth(1)
        .and_then(|word| word.parse().ok());
    let row = value.and_then(|value| {
        ranges
            .iter()
            .find(|(min, max, _)| (*min..=*max).contains(&value))
            .map(|(_, _, row)| *row)
    });
    let result = match row {
        Some(row) => RollResult::Matched { words: result, row },
        None => RollResult::Warning(result),
    };
    ctx.set(roll_state(table), RollState { key, result });
}

/// The roll state of one reader's tables through a change of its words: each move takes the
/// table at its old control to its new one (its typed roll, its result, and the pending roll it
/// asked for), or clears them (none) when the change left the table's control uncertain. All
/// states are taken before any is put, so two tables that move past each other keep their own.
pub fn carry_in(ctx: &StateContext, moves: impl IntoIterator<Item = (TableKey, Option<TableKey>)>) {
    let requester = ctx.get(REQUESTER);
    let moves: Vec<_> = moves
        .into_iter()
        .map(|(from, to)| {
            let kept = (ctx.take(roll_state(from)), ctx.take(typed_slot(from)));
            (kept, from, to)
        })
        .collect();
    for ((state, typed), from, to) in moves {
        if let Some(to) = to {
            ctx.put(roll_state(to), state);
            ctx.put(typed_slot(to), typed);
        }
        if let Some((asked, key, ranges)) = &requester
            && *asked == from
        {
            match to {
                Some(to) => ctx.set(REQUESTER, (to, key.clone(), ranges.clone())),
                None => {
                    ctx.take(REQUESTER);
                    ctx.take(REQUEST);
                }
            }
        }
    }
}

/// The row of the table, as written, that its last result in one reader matched (0 is the
/// header): kept with the result (`settle_roll`), so no draw works it out again.
pub fn matched_in(ctx: &StateContext, reader: TableKey, key: &str) -> Option<usize> {
    match state_of(ctx, reader, key)?.result {
        RollResult::Matched { row, .. } => Some(row),
        RollResult::Warning(_) => None,
    }
}

/// The last result line of a table in one reader.
pub fn result_in(ctx: &StateContext, reader: TableKey, key: &str) -> Option<String> {
    match state_of(ctx, reader, key)?.result {
        RollResult::Matched { words, .. } | RollResult::Warning(words) => Some(words),
    }
}

/// Ask for a roll of a marked table in one reader: `typed` is a roll the DM typed, `None` to
/// roll the dice. Its result comes back to this reader (`settle_roll`). `rows` are the table's
/// checked rows with their rows as written (`table_rows_at`), made once when it was read.
pub fn ask_in(
    ctx: &StateContext,
    reader: TableKey,
    marker: &Marker,
    rows: &[(usize, RollRow)],
    typed: Option<i64>,
) {
    let roll = TableRoll {
        key: marker.key.clone(),
        dice: marker.dice.clone(),
        typed,
        rows: rows.iter().map(|(_, row)| row.clone()).collect(),
    };
    let ranges = rows
        .iter()
        .map(|(at, row)| (row.min, row.max, *at))
        .collect();
    ctx.set(REQUEST, roll);
    ctx.set(REQUESTER, (reader, marker.key.clone(), ranges));
}

/// A typed roll that is not a whole number, in one reader: its result line says so.
pub fn typed_not_a_number_in(ctx: &StateContext, reader: TableKey, key: &str) {
    ctx.set(
        roll_state(reader),
        RollState {
            key: key.to_owned(),
            result: RollResult::Warning(TYPED_NOT_A_NUMBER.to_owned()),
        },
    );
}

/// The result line of a typed roll that is not a whole number.
const TYPED_NOT_A_NUMBER: &str = "Type a whole number.";

/// A press under a table that its reader's host acts on (`Markdown::on_table`).
#[derive(Clone, Debug, PartialEq)]
pub enum TableAct {
    /// `Add to roll tables` under a table that rolls with no marker: write its marker.
    Mark(MarkTable),
    /// `Add to Log` beside a roll's result: these words, for the note's Log.
    Log(String),
}

/// A table to mark, as the reader drew it: its bytes in the words drawn, the revision of those
/// words (`words_revision`), and the marker it reads as (`implied_marker`). The write takes the
/// table at those bytes only while the note still holds the same words (`mark_table`), so a
/// choice made on other words is refused, never moved to another table.
#[derive(Clone, Debug, PartialEq)]
pub struct MarkTable {
    pub range: std::ops::Range<usize>,
    pub revision: u64,
    pub marker: Marker,
}

/// The revision of a note's words, which a choice made on them carries.
pub fn words_revision(words: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    words.hash(&mut hasher);
    hasher.finish()
}

/// A table in a note's words (`note_tables`): its bytes, and whether a roll marker stands right
/// above it.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteTable {
    pub range: std::ops::Range<usize>,
    pub marked: bool,
}

/// The tables of a note's words, in order, as its reader draws them: a table in an Obsidian
/// comment (`%% … %%`, as `note_editor::comments` finds it) is none, and code holds none.
pub fn note_tables(words: &str) -> Vec<NoteTable> {
    use pulldown_cmark::{Event, Options, Tag, TagEnd};
    let hidden = crate::note_editor::comments::comments(words);
    let mut tables = Vec::new();
    let mut marked = false;
    let mut start = None;
    for (event, range) in
        splat_content::markdown_events::offset_events(words, Options::ENABLE_TABLES)
    {
        match event {
            Event::Html(ref text) if start.is_none() => marked = rolls_marker(text).is_some(),
            Event::Start(Tag::Table(_)) => start = Some(range.start),
            Event::End(TagEnd::Table) => {
                if let Some(start) = start.take()
                    && !hidden.iter().any(|comment| comment.contains(&start))
                {
                    tables.push(NoteTable {
                        range: start..range.end,
                        marked,
                    });
                }
                marked = false;
            }
            Event::Start(_) if start.is_none() => marked = false,
            _ => {}
        }
    }
    tables
}

/// The choice to mark the table that starts at byte `start` of `words`. A start that no table
/// of the words has gives a choice that no write takes.
pub fn mark_choice(words: &str, start: usize, marker: Marker) -> MarkTable {
    let range = note_tables(words)
        .into_iter()
        .find(|table| table.range.start == start)
        .map_or(start..start, |table| table.range);
    MarkTable {
        range,
        revision: words_revision(words),
        marker,
    }
}

/// What a refused mark says when the note's words changed after the table was drawn.
pub const MARK_STALE: &str = "The note changed after its table was drawn. Nothing was written. Press Add to roll tables again.";

/// `words` with the choice's marker on the line above its table. The one writer of a marker.
/// It refuses when the words are not the ones the choice was made on, when no unmarked table
/// stands at its bytes, and when the table does not start its own line (in a quote or a list),
/// where a marker line would change what is around it.
pub fn mark_table(words: &str, choice: &MarkTable) -> Result<String, String> {
    if words_revision(words) != choice.revision {
        return Err(MARK_STALE.to_owned());
    }
    if !note_tables(words)
        .iter()
        .any(|table| table.range == choice.range && !table.marked)
    {
        return Err("The table is not in the note as Splat read it. Nothing was written.".into());
    }
    let start = choice.range.start;
    let line_start = words[..start].rfind('\n').map_or(0, |at| at + 1);
    if line_start != start {
        return Err(format!(
            "Splat cannot mark a table inside a quote or a list. Put {} on the line above it.",
            marker_line(&choice.marker)
        ));
    }
    let gap = if start == 0 || words[..start].ends_with("\n\n") {
        ""
    } else {
        "\n"
    };
    Ok(format!(
        "{}{gap}{}\n\n{}",
        &words[..start],
        marker_line(&choice.marker),
        &words[start..]
    ))
}

/// With no run open, a result only shows. It uses dice of its own.
pub fn roll_alone(roll: &TableRoll) -> Result<String, String> {
    roll.resolve(&mut Random::seeded(
        crate::hermetic::new_uuid().as_u128() as u64
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_must_cover_what_its_dice_can_roll() {
        let row = |a: &str, b: &str| vec![a.to_owned(), b.to_owned()];
        let head = row("d6", "Result");
        let good = [head.clone(), row("1", "a"), row("2–5", "b"), row("6", "c")];
        let rows = table_rows("1d6", &good).unwrap();
        assert_eq!(rows[1].min, 2);
        assert_eq!(rows[1].max, 5);
        let gap = [head.clone(), row("1", "a"), row("3-6", "b")];
        assert!(table_rows("1d6", &gap).unwrap_err().contains("gap"));
        let short = [head.clone(), row("1-5", "a")];
        assert!(table_rows("1d6", &short).unwrap_err().contains("up to 6"));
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

    /// A table's result and the roll it is waiting for follow the table through a change of its
    /// reader's words (`carry_in`), and go with it when the change rewrote the table.
    #[test]
    fn a_tables_roll_state_follows_its_control() {
        let ctx = StateContext::new();
        let reader = Reader::new(Key::new("follow"), Document::HostWords);
        let marker = rolls_marker("<!-- splat:rolls key=toll dice=1d2 -->").unwrap();
        let row = |a: &str, b: &str| vec![a.to_owned(), b.to_owned()];
        let table = [
            row("d2", "Toll"),
            row("1", "A copper"),
            row("2", "A silver"),
        ];
        let (at, moved, other) = (
            reader.table(10, 1),
            reader.table(25, 1),
            reader.table(40, 1),
        );
        // A roll asked for, then the words move the table: the result lands at its new place.
        let rows = table_rows_at("1d2", &table).unwrap();
        let marker = marker.unwrap();
        ask_in(&ctx, at, &marker, &rows, Some(2));
        carry_in(&ctx, [(at, Some(moved))]);
        let roll = take_roll(&ctx).expect("the pending roll stays");
        settle_roll(&ctx, roll_alone(&roll).unwrap());
        assert!(result_in(&ctx, moved, "toll").is_some_and(|result| result.contains("silver")));
        assert_eq!(result_in(&ctx, at, "toll"), None);
        // Two tables that move past each other keep their own results.
        typed_not_a_number_in(&ctx, other, "toll");
        carry_in(&ctx, [(moved, Some(other)), (other, Some(moved))]);
        assert!(result_in(&ctx, other, "toll").is_some_and(|result| result.contains("silver")));
        assert_eq!(
            result_in(&ctx, moved, "toll").as_deref(),
            Some(TYPED_NOT_A_NUMBER)
        );
        assert_eq!(matched_in(&ctx, other, "toll"), Some(2));
        typed_not_a_number_in(&ctx, other, "toll");
        assert_eq!(matched_in(&ctx, other, "toll"), None);
        // A typed roll moves with its table.
        set_typed_in(&ctx, moved, "12".to_owned());
        carry_in(&ctx, [(moved, Some(at))]);
        assert_eq!(
            typed_in(&ctx, at),
            "12",
            "the typed roll moved with its table"
        );
        assert_eq!(typed_in(&ctx, moved), "");
        // Another table at the same byte (a sync replaced it while its note was closed): none
        // of the old table's typed roll or result.
        let replaced = reader.table(10, 2);
        assert_eq!(
            (typed_in(&ctx, replaced), result_in(&ctx, replaced, "toll")),
            (String::new(), None),
            "a replaced table finds none of the old one's state"
        );
        // A rewritten table: its result and its pending roll go.
        ask_in(&ctx, other, &marker, &rows, Some(1));
        carry_in(&ctx, [(other, None)]);
        assert_eq!(result_in(&ctx, other, "toll"), None);
        assert!(
            take_roll(&ctx).is_none(),
            "the pending roll went with its table"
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
        assert_eq!(roll_alone(&roll).unwrap(), "Typed 4 on 1d6: A potion");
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
        // A choice made on other words is refused, not moved: the marked note, or a note whose
        // hidden copy of the table (in a comment) came before the drawn one.
        assert_eq!(mark_table(&marked, &second).unwrap_err(), MARK_STALE);
        let hidden = format!("%%\n{same}\n%%\n\n{two}");
        assert_eq!(mark_table(&hidden, &first).unwrap_err(), MARK_STALE);
        // A table no reader draws is no table to choose: copies in a comment and in code.
        let body = format!("%%\n{same}\n%%\n\n```\n{same}\n```\n\n## Gifts\n\n{same}\n");
        assert_eq!(
            note_tables(&body).len(),
            1,
            "the hidden copies are no tables"
        );
        let in_comment = mark_choice(&body, body.find(same).unwrap(), marker.clone());
        assert!(mark_table(&body, &in_comment).is_err());
        let drawn = mark_choice(&body, body.rfind(same).unwrap(), marker.clone());
        assert!(mark_table(&body, &drawn).unwrap().contains(&format!(
            "## Gifts\n\n<!-- splat:rolls key=bees dice=1d2 -->\n\n{same}"
        )));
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
        let first = Reader::new(reader, Document::Note(uuid::Uuid::from_u128(1))).table(0, 1);
        let second = Reader::new(reader, Document::Note(uuid::Uuid::from_u128(2))).table(0, 1);
        let marker = marker.unwrap();
        let rows = table_rows_at(&marker.dice, &table).unwrap();
        ask_in(&ctx, first, &marker, &rows, Some(2));
        take_roll(&ctx).expect("the roll");
        settle_roll(&ctx, "1d2 2 A net".to_owned());
        assert_eq!(
            (
                matched_in(&ctx, first, "gifts"),
                result_in(&ctx, first, "gifts")
            ),
            (Some(2), Some("1d2 2 A net".to_owned())),
            "the note that rolled has its result"
        );
        assert_eq!(
            (
                matched_in(&ctx, second, "gifts"),
                result_in(&ctx, second, "gifts")
            ),
            (None, None),
            "the other note's table has no result"
        );
        // A table written with its later results first: the result's row is the row as
        // written, not its place by result.
        let swapped = vec![table[0].clone(), table[2].clone(), table[1].clone()];
        let rows = table_rows_at(&marker.dice, &swapped).unwrap();
        ask_in(&ctx, second, &marker, &rows, Some(2));
        take_roll(&ctx).expect("the roll");
        settle_roll(&ctx, "1d2 2 A net".to_owned());
        assert_eq!(
            matched_in(&ctx, second, "gifts"),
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
