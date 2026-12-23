//! The rows of a link picker. Every list that offers notes to link takes its rows from here.
use super::{NoteKey, SPLAT_ONLY, event_row, note_key, note_row};
use crate::gui::SplatRoot;
use crate::gui::kit::{PickerRow, picker::Detail};
use crate::lookup::{ContentIndex, NoteFile, card::Destination, panel_view::Shown};
use crate::timeline::EventNames;
use crate::world::{Role, visible_links};
use std::cmp::Reverse;

pub(crate) const BEST: usize = 8;

/// The notes of tonight that stay in reach: enough for a page of the list and for equal names.
const NEAR: usize = 32;

/// Where a name stands in the list. The least is the first.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Standing {
    /// A whole name comes first, also the name of a rule.
    partial: bool,
    book: bool,
    /// How well the name fits, then its length.
    fit: (u8, usize),
    of: Of,
    /// The place among the notes of tonight.
    near: usize,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Of {
    World,
    Other,
    Event,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum At {
    Note(u32, usize),
    /// The latest event first.
    Event(Reverse<usize>),
}

/// The rows for the typed words, in their order.
#[derive(Default)]
pub(crate) struct Offers {
    pub rows: Vec<PickerRow<NoteKey>>,
    pub second_part: Option<(usize, &'static str)>,
    /// More rows match than the list shows.
    pub more: bool,
    /// The rows with a name that holds the words.
    named: usize,
}

impl Offers {
    /// `near`: the notes of tonight, which are the rows while no words are typed.
    pub fn new(
        index: &ContentIndex,
        events: Option<&EventNames>,
        near: &[NoteKey],
        words: &str,
    ) -> Self {
        let near = near.iter().filter_map(|key| match key {
            NoteKey::File { id, path } => index.at_file(*id, path),
            NoteKey::Event { .. } => None,
        });
        let near: Vec<usize> = near.collect();
        let mut offers = Self::default();
        if words.is_empty() {
            let rows = near.iter().filter_map(|&at| note_row(index, at));
            offers.rows = rows.take(BEST).collect();
            offers.named = offers.rows.len();
            return offers;
        }
        let standing = |fit: (u8, usize), book, of, near| Standing {
            partial: fit.0 > 0,
            book,
            fit,
            of,
            near,
        };
        let note = |at: usize| {
            let item = &index.items[at];
            let (fit, _) = item.name_fit(words)?;
            let of = if item.in_world() {
                Of::World
            } else {
                Of::Other
            };
            let near = near.iter().position(|&note| note == at);
            let near = near.unwrap_or(usize::MAX);
            let at = At::Note(index.place_in_order(at), at);
            Some((standing(fit, !item.is_private(), of, near), at))
        };
        let events_found = events.map(|events| events.find(words)).unwrap_or_default();
        let events_found = events_found.into_iter().map(|(fit, at)| {
            let standing = standing(fit, false, Of::Event, usize::MAX);
            (standing, At::Event(Reverse(at)))
        });
        let notes = index.named_with(words, BEST + 1).into_iter();
        let mut found: Vec<_> = notes.filter_map(note).chain(events_found).collect();
        found.sort_unstable();

        // Whether each row is from a book.
        let (mut books, mut notes) = (Vec::new(), Vec::new());
        for (Standing { book, .. }, at) in &found {
            if books.len() > BEST {
                break;
            }
            match at {
                At::Note(_, at) => {
                    notes.push(*at);
                    offers.add(index, *at, named_row(index, *at, words));
                }
                At::Event(Reverse(at)) => {
                    let row = events.and_then(|events| event_row(events, *at));
                    offers.rows.extend(row);
                }
            }
            books.resize(offers.rows.len(), *book);
        }
        offers.named = books.len();
        let own = books.iter().rposition(|book| !book).map(|at| at + 1);
        if books.len() <= BEST {
            for at in index.written_with(words, &notes) {
                if books.len() > BEST {
                    break;
                }
                let book = !index.items[at].is_private();
                offers.add(index, at, note_row(index, at));
                books.resize(offers.rows.len(), book);
            }
        }
        offers.more = books.len() > BEST;
        offers.tell_apart(events);
        offers.rows.truncate(BEST);
        books.truncate(BEST);
        // The first part ends with the campaign's own names, else with the names of the books.
        let first = own.unwrap_or(offers.named);
        let second = books.get(first..).unwrap_or_default();
        let label = match (second.contains(&true), second.contains(&false)) {
            (true, true) => "Rules and other matches",
            (true, false) => "Rules",
            (false, _) => "Other matches",
        };
        let parts = first > 0 && !second.is_empty() && books.contains(&false);
        offers.second_part = parts.then_some((first, label));
        offers
    }

    /// The text of a rule that a book repeats is one row. Everything else has a row of its own.
    fn add(&mut self, index: &ContentIndex, at: usize, row: Option<PickerRow<NoteKey>>) {
        let item = &index.items[at];
        let rule = !item.is_private() && item.entry.kind == "rule";
        let again = |row: &_| rule && self.rows.iter().any(|other| alike(row, other));
        let row = row.filter(|row| !again(row));
        self.rows.extend(row);
    }

    /// Rows that look the same show their file, or the number that the Timeline gives the event.
    fn tell_apart(&mut self, events: Option<&EventNames>) {
        let rows = self.rows.iter().enumerate();
        let twin = |row| self.rows.iter().filter(|other| alike(row, other)).count() > 1;
        let twins: Vec<_> = rows
            .filter(|(_, row)| twin(row))
            .map(|(at, _)| at)
            .collect();
        for at in twins {
            let row = &mut self.rows[at];
            let own = match &row.key {
                NoteKey::File { path, .. } => Some(path.to_string()),
                NoteKey::Event { id } => {
                    let place = events.and_then(|events| events.place(id));
                    place.map(|place| format!("Event {}", place + 1))
                }
            };
            if let (Some(own), Some(Detail::Words(detail))) = (own, &mut row.detail) {
                let rest = detail.strip_prefix(SPLAT_ONLY);
                let only = if rest.is_some() { SPLAT_ONLY } else { "" };
                *detail = format!("{only}{own} · {}", rest.unwrap_or(detail)).into();
            }
        }
    }

    /// The row that Enter takes: the first one. When no name holds the words, it is Create, which
    /// stands after the rows.
    pub fn enter(&self, creates: bool) -> usize {
        match self.named == 0 && creates {
            true => self.rows.len(),
            false => 0,
        }
    }
}

fn alike(row: &PickerRow<NoteKey>, other: &PickerRow<NoteKey>) -> bool {
    (&row.words, &row.detail) == (&other.words, &other.detail)
}

fn named_row(index: &ContentIndex, at: usize, words: &str) -> Option<PickerRow<NoteKey>> {
    let mut row = note_row(index, at)?;
    if let Some((_, Some(alias))) = index.items[at].name_fit(words) {
        row.words = format!("{} · {alias}", row.words).into();
    }
    Some(row)
}

/// The DM's own notes of tonight: the ones that the text around the caret links to, the nearest
/// first, then the links of its note and of the session's note, then the notes opened last.
pub(crate) fn near(
    root: &SplatRoot,
    from: Option<&NoteFile>,
    (before, after): (&str, &str),
) -> Vec<NoteKey> {
    let app = &root.app;
    let Some(index) = app.lookup.index() else {
        return Vec::new();
    };
    let linked = |text: &str, from: Option<&NoteFile>| -> Vec<usize> {
        let to = |(.., target): (usize, bool, String)| match index.note_link(&target, from) {
            Destination::Object { id, path, .. } => index.at_file(id, &path),
            _ => None,
        };
        visible_links(text).filter_map(to).collect()
    };
    let mut found = linked(before, from);
    found.reverse();
    found.extend(linked(after, from));
    let session = session_file(root, app.sessions.current());
    for file in from.into_iter().chain(&session) {
        let item = index.at_file(file.id(), file.path());
        let lines = item.into_iter().flat_map(|at| &index.items[at].lines);
        found.extend(lines.flat_map(|line| line.resolved_targets(&index, file)));
    }
    found.extend(app.lookup.current_id().and_then(|id| index.position(id)));
    let looked = app.lookup.recent().into_iter();
    found.extend(looked.filter_map(|(shown, ..)| match shown {
        Shown::Entry(file) => index.at_entry_file(&file).ok(),
        _ => None,
    }));
    let opened = root.places.world_notes();
    found.extend(opened.filter_map(|id| index.position(id)));

    let host = from.and_then(|file| index.at_file(file.id(), file.path()));
    let mut seen = std::collections::HashSet::new();
    let own = found.into_iter().filter(|&at| {
        let item = &index.items[at];
        let own = item.is_private() && item.note_role() != Some(Role::Transcript);
        own && Some(at) != host && seen.insert(at)
    });
    own.take(NEAR).map(|at| note_key(&index, at)).collect()
}

/// The note of a session.
pub(super) fn session_file(root: &SplatRoot, session: Option<uuid::Uuid>) -> Option<NoteFile> {
    let sessions = &root.app.sessions;
    let note = sessions.gv_notes().get(sessions.place_of(session?)?)?;
    crate::gui::pages::sessions::note::document(&root.app.campaigns, &note.path)
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures in a temporary folder"
    )]
    use super::*;
    use crate::fixtures::Seed;
    use crate::gui::harness::Shell;
    use crate::gui::pages::library::tests::package_folder;
    use crate::gui::pages::sessions::tests::{new_session_on_page, set_note};

    /// The table of the rule: the words, the rows in their order, and the row that Enter takes.
    #[test]
    fn the_rows_of_a_link_picker() {
        let mut shell = Shell::new("link-offers", Seed::Campaign);
        let dir = shell.campaign().path;
        let world = |fields: &str| format!("---\ntype: location\n{fields}---\n");
        const TOLL: &str = "The toll is two silver. A hobgoblin captain takes it.";
        let reeds: Vec<_> = (1..=8).map(|n| format!("Reed Tower {n}")).collect();
        let towers = reeds
            .iter()
            .map(|name| (format!("{name}.md"), String::new()));
        for (path, words) in [
            ("Ferry.md", TOLL.to_owned()),
            ("Goblin Toll.md", String::new()),
            ("Siege of Reedmere.md", String::new()),
            ("Ferryman Oll.md", String::new()),
            ("Old Ferry Landing.md", String::new()),
            ("Wayferry.md", String::new()),
            ("The Abilene Inn.md", String::new()),
            ("Ability Modifier Club.md", String::new()),
            ("Folk/Bran.md", String::new()),
            ("Places/Bran.md", String::new()),
            ("Keep.md", world("aliases: [Iron Door]\n")),
        ]
        .map(|(path, words)| (path.to_owned(), words))
        .into_iter()
        .chain(towers)
        {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, words).unwrap();
        }
        let book = package_folder(&mut shell);
        let guards = [(1, "Guard.md"), (2, "Night Guard.md")];
        let guards = guards.map(|(id, file)| (uuid::Uuid::from_u128(id), file));
        for (id, file) in guards {
            let fields = format!(
                "splat_id: {id}\nsplat_kind: creature\nsplat_name: Bell Guard\nsplat_creature: {{cr_text: '1 (XP 200; PB +2)'}}\n"
            );
            let words = splat::content::formats::fixture(file, &fields, "").unwrap();
            std::fs::write(book.join(file), words).unwrap();
        }
        shell.reload_index(None);
        let index = shell.read(|root| root.app.lookup.index().expect("the index"));
        let key = |path: &str| {
            let at = index.at_path(path).expect(path);
            note_key(&index, at)
        };
        // `|` stands for the label. The number is the row that Enter takes.
        let offers = |near: &[NoteKey], words: &str| {
            let offers = Offers::new(&index, None, near, words);
            let mut rows: Vec<_> = offers
                .rows
                .iter()
                .map(|row| row.words.to_string())
                .collect();
            if let Some((at, label)) = offers.second_part {
                rows.insert(at, format!("| {label}"));
            }
            (rows, offers.enter(true), offers.more)
        };
        let reeds: Vec<_> = reeds.iter().map(String::as_str).collect();
        // The words, the rows, the row that Enter takes, and whether more rows match.
        let table = [
            // The whole name, its start, the start of a later word, a part of a word.
            (
                "ferry",
                &["Ferry", "Ferryman Oll", "Old Ferry Landing", "Wayferry"][..],
                0,
                false,
            ),
            // The campaign, then the books.
            (
                "abil",
                &[
                    "Ability Modifier Club",
                    "The Abilene Inn",
                    "| Rules",
                    "Abilities",
                    "Ability Check",
                    "Ability Checks",
                    "Ability Checks",
                    "Ability Scores",
                    "Ability Scores",
                ],
                0,
                true,
            ),
            // A whole name comes first. A rule that a book repeats is one row.
            (
                "ability modifier",
                &[
                    "Ability Modifier",
                    "Ability Modifier Club",
                    "| Rules",
                    "Ability Modifiers",
                    "Determine Ability Modifiers",
                    "Ability Score and Modifier",
                ],
                0,
                false,
            ),
            // Names of the campaign and of the books, then a text of the campaign.
            (
                "goblin",
                &[
                    "Goblin Toll",
                    "| Rules and other matches",
                    "Goblin Boss",
                    "Goblin Minion",
                    "Goblin Warrior",
                    "Hobgoblin Captain",
                    "Hobgoblin Warrior",
                    "Ferry",
                ],
                0,
                false,
            ),
            // A name in a book, then a text of the campaign.
            (
                "hobgoblin captain",
                &["Hobgoblin Captain", "| Other matches", "Ferry"],
                0,
                false,
            ),
            // Only the books.
            ("hobgoblin w", &["Hobgoblin Warrior"], 0, false),
            // Eight names, and a ninth that has the words later.
            ("reed t", &reeds, 0, false),
            ("reed", &reeds, 0, true),
            ("iron door", &["Keep · Iron Door"], 0, false),
            // No name has the words: Create is active.
            ("two silver", &["Ferry"], 1, false),
            ("oll ferryman", &["Ferryman Oll"], 1, false),
            ("ash tower of glass", &[], 0, false),
        ];
        let found = table.map(|(words, ..)| {
            let (rows, enter, more) = offers(&[], words);
            (words, rows, enter, more)
        });
        let expected = table.map(|(words, rows, enter, more)| {
            let rows: Vec<_> = rows.iter().map(|row| row.to_string()).collect();
            (words, rows, enter, more)
        });
        for (found, expected) in found.into_iter().zip(expected) {
            assert_eq!(found, expected);
        }
        // Two creatures of a book with one name are two rows, each with its file.
        let rows = Offers::new(&index, None, &[], "bell guard").rows;
        let rows = rows.into_iter().map(|row| match (row.key, row.detail) {
            (NoteKey::File { id, .. }, Some(Detail::Words(detail))) => (id, detail.to_string()),
            (key, _) => panic!("{key:?}"),
        });
        let expected = guards.map(|(id, file)| {
            let detail = format!("Splat only · {file} · Creature · CR 1 · Ashen Marches");
            (id, detail)
        });
        assert_eq!(rows.collect::<Vec<_>>(), expected);
        // Two notes with one name: the note of tonight comes first.
        for near in ["Places/Bran", "Folk/Bran"].map(key) {
            let rows = Offers::new(&index, None, std::slice::from_ref(&near), "bran").rows;
            assert_eq!((&rows[0].key, &*rows[1].words), (&near, "Bran"));
        }

        // Without words, the list has the notes of tonight: the links of the text, the nearest
        // first, those of the session's note, then the notes opened last. The books stay out.
        let ferry = index.at_path("Ferry").unwrap();
        let ferry = index.items[ferry].entry.id;
        shell.click("World");
        shell.update_and_notify(move |root| root.app.world_page.press_note(ferry));
        new_session_on_page(&mut shell, "The gate");
        set_note(&mut shell, "Meet [[Ferryman Oll]] at the [[Keep]].");
        shell.press("ctrl-s");
        shell.reload_index(None);
        let near = shell.read(|root| {
            near(
                root,
                None,
                ("[[Keep]] [[Fireball]] [[Wayferry]] ", " [[Places/Bran]]"),
            )
        });
        let index = shell.read(|root| root.app.lookup.index().expect("the index"));
        let rows = Offers::new(&index, None, &near, "").rows;
        let rows: Vec<_> = rows.iter().map(|row| row.words.to_string()).collect();
        assert_eq!(rows, ["Wayferry", "Keep", "Bran", "Ferryman Oll", "Ferry"]);
    }
}
