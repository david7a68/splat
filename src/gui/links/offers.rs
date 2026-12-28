//! The rows of a link picker. Every list that offers notes to link takes its rows from here.
use super::{NoteKey, event_row, note_key, note_row};
use crate::gui::SplatRoot;
use crate::gui::kit::{PickerRow, picker::Detail};
use crate::lookup::card::first_words;
use crate::lookup::{ContentIndex, Item, NoteFile, PathEnds, panel_view::Shown};
use crate::timeline::EventNames;
use crate::world::{Role, lines::linked_notes};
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
    Canvas,
    Event,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum At {
    Note(u32, usize),
    Canvas(usize),
    /// The latest event first.
    Event(Reverse<usize>),
}

/// A note field takes only notes. An editor can link to canvases and events too.
pub(crate) enum Targets<'a> {
    Notes,
    All(Option<&'a EventNames>),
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
    /// `near`: the notes of tonight, which are the rows while no words are typed. `from`: the note
    /// that the link stands in. It has the words of its own link, so only its name offers it.
    pub fn new(
        index: &ContentIndex,
        targets: Targets<'_>,
        near: &[NoteKey],
        from: Option<&NoteFile>,
        words: &str,
    ) -> Self {
        let near = near.iter().filter_map(|key| match key {
            NoteKey::File { id, path } => index.at_file(*id, path),
            _ => None,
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
        // One result past the visible rows is enough to show there are more
        // and distinguish equal names at the bottom of the page.
        let page = BEST + 1;
        let (events, canvases) = match targets {
            Targets::Notes => (None, None),
            Targets::All(events) => (events, Some(index.canvases_named(words))),
        };
        let events_found = events
            .into_iter()
            .flat_map(|events| events.find(words))
            .take(page)
            .map(|(fit, at)| {
                let standing = standing(fit, false, Of::Event, usize::MAX);
                (standing, At::Event(Reverse(at)))
            });
        let canvases_found = canvases.into_iter().flatten().take(page).map(|(fit, at)| {
            let standing = standing(fit, false, Of::Canvas, usize::MAX);
            (standing, At::Canvas(at))
        });
        let notes = index.named_with(words, &near, page).into_iter();
        let found = notes.filter_map(note).chain(events_found);
        let mut found: Vec<_> = found.chain(canvases_found).collect();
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
                    offers.rows.extend(named_row(index, *at, words));
                }
                At::Canvas(at) => {
                    let name = gpui::SharedString::from(index.canvases()[*at].clone());
                    offers.rows.push(PickerRow {
                        key: NoteKey::Canvas { name: name.clone() },
                        words: name,
                        detail: Some(Detail::Words("Canvas".into())),
                    });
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
        notes.extend(from.and_then(|from| index.at_file(from.id(), from.path())));
        // The list is full: one match more is enough, and its place does not count.
        let another = books.len() == BEST && index.is_written_with(words, &notes);
        if books.len() < BEST {
            for at in index.written_with(words, &notes) {
                if books.len() > BEST {
                    break;
                }
                let book = !index.items[at].is_private();
                offers.rows.extend(note_row(index, at));
                books.resize(offers.rows.len(), book);
            }
        }
        offers.more = another || books.len() > BEST;
        offers.tell_apart(index, events);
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

    /// Rows that would look the same say first what differs: the number that the Timeline gives an
    /// event, the words of a rule, the file of another entry.
    fn tell_apart(&mut self, index: &ContentIndex, events: Option<&EventNames>) {
        let item = |row: &PickerRow<NoteKey>| match &row.key {
            NoteKey::File { id, path } => Some(&*index.items[index.at_file(*id, path)?]),
            _ => None,
        };
        let own = |row: &PickerRow<NoteKey>| {
            let look = |row: &PickerRow<NoteKey>| (row.words.clone(), row.detail.clone());
            let all = self.rows.iter().filter(|other| look(other) == look(row));
            if all.clone().count() < 2 {
                return None;
            }
            if let NoteKey::Event { id } = &row.key {
                return Some(format!("Event {}", events?.place(id)? + 1));
            }
            let (item, all) = (item(row)?, all.filter_map(item).collect::<Vec<_>>());
            let paths: Vec<_> = all.iter().map(|item| item.entry.path.as_str()).collect();
            let ends = PathEnds::new(&paths);
            let file = |item: &Item| {
                let path = item.entry.path.as_str();
                ends.own(path).unwrap_or(path).to_owned()
            };
            let words = (item.entry.kind == "rule").then(|| own_words(item, &all, first_words));
            words.flatten().or_else(|| own_words(item, &all, file))
        };
        let own: Vec<_> = self.rows.iter().map(own).collect();
        for (row, own) in self.rows.iter_mut().zip(own) {
            if let (Some(own), Some(Detail::Words(detail))) = (own, &mut row.detail) {
                *detail = format!("{own} · {detail}").into();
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

/// The text of an entry without the words that the texts of `all` start with. `None`: one text is the
/// start of another, so it has no words of its own.
fn own_words(item: &Item, all: &[&Item], text: impl Fn(&Item) -> String) -> Option<String> {
    let own = text(item);
    let all: Vec<_> = all.iter().map(|item| text(item)).collect();
    let starts = |one: &String| all.iter().filter(|other| other.starts_with(one)).count() > 1;
    if all.iter().any(starts) {
        return None;
    }
    let same = |other: &String| {
        let both = own.chars().zip(other.chars());
        let same = both.take_while(|(own, other)| own == other);
        same.map(|(own, _)| own.len_utf8()).sum::<usize>()
    };
    let same = all.iter().map(same).min()?;
    let in_word = |c: char| c.is_alphanumeric() || matches!(c, '\'' | '’');
    Some(match own[..same].trim_end_matches(in_word).len() {
        0 => own,
        shared => format!("…{}", &own[shared..]),
    })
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
    let mut found = linked_notes(before, &index, from);
    found.reverse();
    found.extend(linked_notes(after, &index, from));
    let session = session_file(root, app.sessions.current());
    for file in from.into_iter().chain(&session) {
        let item = index.at_file(file.id(), file.path());
        let lines = item.into_iter().flat_map(|at| &index.items[at].lines);
        found.extend(lines.flat_map(|line| line.resolved_targets(&index, Some(file))));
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
    use splat_campaign::file_batch::outside;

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
            ("Siege of Reedmere.md", "Reed tents burned.\n".into()),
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
            outside::create(path, words).unwrap();
        }
        let book = package_folder(&mut shell);
        const NORTH: &str = "Creatures/City Watch/Northern District";
        const DRAGON: &str = "Creatures/Ancient Red Dragon of the Wyrmwood";
        let joined = |with: &str, end: &str| format!("{DRAGON} {end}.md").replace(' ', with);
        for (id, file, name, words) in [
            (1, format!("{NORTH}/Day.md"), "Bell Guard", None),
            (2, format!("{NORTH}/Night.md"), "Bell Guard", None),
            (3, format!("{DRAGON} - Lair.md"), "Wyrmwood Drake", None),
            (4, format!("{DRAGON} - Flight.md"), "Wyrmwood Drake", None),
            (12, joined("-", "Lair"), "Wyrmwood Wyrm", None),
            (13, joined("-", "Flight"), "Wyrmwood Wyrm", None),
            (14, joined("_", "Lair"), "Wyrmwood Worm", None),
            (15, joined("_", "Flight"), "Wyrmwood Worm", None),
            (5, "Rules/Toll.md".into(), "Bell Toll", Some("It tolls.")),
            (
                6,
                "Rules/Old/Toll.md".into(),
                "Bell Toll",
                Some("It tolls."),
            ),
            (7, "Rules/Rope.md".into(), "Bell Rope", Some("Pull it.")),
            (
                8,
                "Rules/Old Rope.md".into(),
                "Bell Rope",
                Some("Pull it. It breaks."),
            ),
            (
                9,
                "Rules/Owl 1.md".into(),
                "Owl Sight",
                Some("You can see in magical darkness."),
            ),
            (
                10,
                "Rules/Owl 2.md".into(),
                "Owl Sight",
                Some("You can see in magical fog."),
            ),
            (
                11,
                "Rules/Owl 3.md".into(),
                "Owl Sight",
                Some("You can see in darkness."),
            ),
            (16, "Rules/Dark.md".into(), "Bell Dark", Some("It's dark.")),
            (
                17,
                "Rules/Darker.md".into(),
                "Bell Dark",
                Some("It'll be dark."),
            ),
        ] {
            let kind = match words {
                Some(_) => "rule\nsplat_rule: {}",
                None => "creature\nsplat_creature: {cr_text: '1 (XP 200; PB +2)'}",
            };
            let id = uuid::Uuid::from_u128(id);
            let fields = format!("splat_id: {id}\nsplat_kind: {kind}\nsplat_name: {name}\n");
            let words = words.unwrap_or_default().to_owned() + "\n";
            let words = splat::content::formats::fixture(&file, &fields, &words);
            let path = book.join(file);
            outside::create(path, words.unwrap()).unwrap();
        }
        shell.reload_index(None);
        let index = shell.read(|root| root.app.lookup.index().expect("the index"));
        let key = |path: &str| {
            let at = index.at_path(path).expect(path);
            note_key(&index, at)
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
            // A whole name comes first. Each entry of a book has its own row.
            (
                "ability modifier",
                &[
                    "Ability Modifier",
                    "Ability Modifier",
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
            // Names of the campaign and of the books, then a text of the campaign, then a goblinoid.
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
                    "Bugbear Stalker",
                ],
                0,
                true,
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
            // Eight names, then with a text that has the words, then with a ninth name.
            ("reed tower", &reeds, 0, false),
            ("reed t", &reeds, 0, true),
            ("reed", &reeds, 0, true),
            ("iron door", &["Keep · Iron Door"], 0, false),
            // No name has the words: Create is active.
            ("two silver", &["Ferry"], 1, false),
            ("oll ferryman", &["Ferryman Oll"], 1, false),
            ("ash tower of glass", &[], 0, false),
        ];
        let found = table.map(|(words, ..)| {
            let offers = Offers::new(&index, Targets::Notes, &[], None, words);
            let mut rows: Vec<_> = offers
                .rows
                .iter()
                .map(|row| row.words.to_string())
                .collect();
            // `|` stands for the label. The number is the row that Enter takes.
            if let Some((at, label)) = offers.second_part {
                rows.insert(at, format!("| {label}"));
            }
            (words, rows, offers.enter(true), offers.more)
        });
        let expected = table.map(|(words, rows, enter, more)| {
            let rows: Vec<_> = rows.iter().map(|row| row.to_string()).collect();
            (words, rows, enter, more)
        });
        for (found, expected) in found.into_iter().zip(expected) {
            assert_eq!(found, expected);
        }
        // Rows that would look the same say first what differs. In the book of the rules:
        let twins = |words: &str| {
            let rows = Offers::new(&index, Targets::Notes, &[], None, words)
                .rows
                .into_iter();
            let rows = rows.filter(|row| row.words.eq_ignore_ascii_case(words));
            let rows = rows.map(|row| match (row.key, row.detail) {
                (NoteKey::File { id, path }, Some(Detail::Words(detail))) => {
                    (id, path, detail.to_string())
                }
                (key, _) => panic!("{key:?}"),
            });
            rows.collect::<Vec<_>>()
        };
        for (words, expected) in [
            (
                "ability modifier",
                [
                    ("ability_modifier.md", "An ability check is named for"),
                    ("ability_modifier_3.md", "The Attack Roll Abilities table"),
                    ("ability_modifier_2.md", "Saving throws are named for"),
                ],
            ),
            (
                "difficulty class",
                [
                    ("difficulty_class.md", "…of an ability check represents"),
                    ("difficulty_class_2.md", "…for a saving throw is"),
                    ("glossary/difficulty_class.md", "Splat only · Glossary"),
                ],
            ),
        ] {
            let found = twins(words);
            let mut rows = found.iter().zip(expected);
            let same = rows.all(|((_, path, detail), (file, own))| {
                path.ends_with(file) && detail.starts_with(own)
            });
            assert!(same && found.len() == expected.len(), "{words}: {found:#?}");
        }
        // The words without those that all of them start with. Else the end of the path, in the
        // same way.
        const CREATURE: &str = "Splat only · Creature · CR 1 · Ashen Marches";
        const RULE: &str = "Splat only · Rule · Ashen Marches";
        for (words, detail, expected) in [
            (
                "bell guard",
                CREATURE,
                &[(1, "Day.md"), (2, "Night.md")][..],
            ),
            (
                "wyrmwood drake",
                CREATURE,
                &[(3, "…Lair.md"), (4, "…Flight.md")],
            ),
            (
                "wyrmwood wyrm",
                CREATURE,
                &[(12, "…Lair.md"), (13, "…Flight.md")],
            ),
            (
                "wyrmwood worm",
                CREATURE,
                &[(14, "…Lair.md"), (15, "…Flight.md")],
            ),
            (
                "bell toll",
                RULE,
                &[(5, "Rules/Toll.md"), (6, "Old/Toll.md")],
            ),
            ("bell rope", RULE, &[(7, "Rope.md"), (8, "Old Rope.md")]),
            (
                "owl sight",
                RULE,
                &[
                    (9, "…magical darkness."),
                    (10, "…magical fog."),
                    (11, "…darkness."),
                ],
            ),
            (
                "bell dark",
                RULE,
                &[(16, "It's dark."), (17, "It'll be dark.")],
            ),
        ] {
            let found = twins(words).into_iter();
            let found: Vec<_> = found.map(|(id, _, detail)| (id, detail)).collect();
            let expected = expected.iter();
            let expected =
                expected.map(|(id, own)| (uuid::Uuid::from_u128(*id), format!("{own} · {detail}")));
            assert_eq!(found, expected.collect::<Vec<_>>(), "{words}");
        }
        // A link does not offer the note that it stands in for the words of the link itself.
        let own = NoteFile::of(&index.items[index.at_path("Ferry").unwrap()].entry);
        let rows = Offers::new(&index, Targets::Notes, &[], Some(&own), "hobgoblin captain").rows;
        assert!(rows.iter().all(|row| &*row.words != "Ferry"));
        assert_eq!(rows.len(), 1);
        // Two notes with one name: the note of tonight comes first.
        for near in ["Places/Bran", "Folk/Bran"].map(key) {
            let rows = Offers::new(
                &index,
                Targets::Notes,
                std::slice::from_ref(&near),
                None,
                "bran",
            )
            .rows;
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
                (
                    "# [[Goblin Toll]]\n\n| [[Siege of Reedmere]] |\n| --- |\n\n\
                     [[Keep]] [[Fireball]] [him](Wayferry.md) ",
                    " [[Places/Bran]]",
                ),
            )
        });
        let index = shell.read(|root| root.app.lookup.index().expect("the index"));
        let rows = Offers::new(&index, Targets::Notes, &near, None, "").rows;
        let rows: Vec<_> = rows.iter().map(|row| row.words.to_string()).collect();
        let text = ["Wayferry", "Keep", "Siege of Reedmere", "Goblin Toll"];
        let others = ["Bran", "Ferryman Oll", "Ferry"];
        assert_eq!(rows, [&text[..], &others].concat());
    }
}
