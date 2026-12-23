//! The rows of a link picker. Every list that offers notes to link takes its rows from here.
use super::{NoteKey, event_row, note_key, note_row};
use crate::gui::SplatRoot;
use crate::gui::kit::PickerRow;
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
        let notes = index.named_with(words, BEST).into_iter().filter_map(note);
        let mut found: Vec<_> = notes.chain(events_found).collect();
        found.sort_unstable();

        let (mut own, mut notes) = (0, Vec::new());
        for (standing, at) in &found {
            if offers.rows.len() > BEST {
                break;
            }
            let row = match at {
                At::Note(_, at) => {
                    notes.push(*at);
                    named_row(index, *at, words)
                }
                At::Event(Reverse(at)) => events.and_then(|events| event_row(events, *at)),
            };
            if offers.add(row) && !standing.book {
                own = offers.rows.len();
            }
        }
        offers.named = offers.rows.len();
        let free = BEST.saturating_sub(offers.named);
        let others = (free > 0).then(|| index.written_with(words, free + 1, &notes));
        let others = others.unwrap_or_default();
        for &at in &others {
            offers.add(note_row(index, at));
        }
        offers.more = offers.rows.len() > BEST;
        offers.rows.truncate(BEST);
        let own_words = others
            .first()
            .is_some_and(|&at| index.items[at].is_private());
        let label = if own_words { "Other matches" } else { "Rules" };
        offers.second_part = (own > 0 && own < offers.rows.len()).then_some((own, label));
        offers
    }

    /// A rule that a book repeats is one row. `true`: the row is new.
    fn add(&mut self, row: Option<PickerRow<NoteKey>>) -> bool {
        let same = |row: &PickerRow<NoteKey>, other: &PickerRow<NoteKey>| {
            (&row.words, &row.detail) == (&other.words, &other.detail)
        };
        let row = row.filter(|row| !self.rows.iter().any(|other| same(row, other)));
        let added = row.is_some();
        self.rows.extend(row);
        added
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
    use crate::gui::pages::sessions::tests::{new_session_on_page, set_note};

    /// The table of the rule: the words, the rows in their order, and the row that Enter takes.
    #[test]
    fn the_rows_of_a_link_picker() {
        let mut shell = Shell::new("link-offers", Seed::Campaign);
        let dir = shell.campaign().path;
        let world = |fields: &str| format!("---\ntype: location\n{fields}---\n");
        for (path, words) in [
            ("Ferry.md", "The toll is two silver.".to_owned()),
            ("Ferryman Oll.md", String::new()),
            ("Old Ferry Landing.md", String::new()),
            ("Wayferry.md", String::new()),
            ("The Abilene Inn.md", String::new()),
            ("Ability Modifier Club.md", String::new()),
            ("Folk/Bran.md", String::new()),
            ("Places/Bran.md", String::new()),
            ("Keep.md", world("aliases: [Iron Door]\n")),
        ] {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, words).unwrap();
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
        for (words, rows, enter) in [
            // The whole name, its start, the start of a later word, a part of a word.
            (
                "ferry",
                &["Ferry", "Ferryman Oll", "Old Ferry Landing", "Wayferry"][..],
                0,
            ),
            // The campaign, then the books.
            (
                "abil",
                &[
                    "Ability Modifier Club",
                    "The Abilene Inn",
                    "| Rules",
                    "Abilities",
                ],
                0,
            ),
            // A whole name comes first. A rule that a book repeats is one row.
            (
                "ability modifier",
                &["Ability Modifier", "Ability Modifier Club", "| Rules"],
                0,
            ),
            ("iron door", &["Keep · Iron Door"], 0),
            // No name has the words: Create is active.
            ("two silver", &["Ferry"], 1),
            ("oll ferryman", &["Ferryman Oll"], 1),
            ("ash tower of glass", &[], 0),
        ] {
            let (mut found, active, _) = offers(&[], words);
            found.truncate(rows.len());
            assert_eq!(
                (found, active),
                (rows.iter().map(|row| row.to_string()).collect(), enter),
                "{words}"
            );
        }
        assert!(offers(&[], "a").2 && offers(&[], "a").0.len() >= BEST);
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
