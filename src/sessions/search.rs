//! Search one read of the session folder. A session keeps its index position
//! through renames and renumbering. The list alone decides the display order.
use super::Note;
use crate::matching::{
    Columns, Labels, LiteralWordIndex, LiteralWords,
    order::{Order, Ordered},
    shelf::RoaringBitmap,
    words,
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};
use uuid::Uuid;

#[derive(Default)]
struct Places {
    by_id: HashMap<Uuid, usize>,
    /// The id and the index position at each place in the list, newest first.
    notes: Vec<(Uuid, u32)>,
    by_position: HashMap<u32, usize>,
}

/// Each group is one rank, with the newest sessions last inside the index.
#[derive(Default)]
pub struct Matches {
    places: Arc<Places>,
    groups: Vec<Ordered>,
}

impl Matches {
    pub fn len(&self) -> usize {
        self.groups.iter().map(Ordered::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.groups.iter().all(Ordered::is_empty)
    }

    pub fn get(&self, mut row: usize) -> Option<usize> {
        for group in &self.groups {
            if row < group.len() {
                let position = group.get(group.len() - 1 - row)?;
                return self.places.by_position.get(&position).copied();
            }
            row -= group.len();
        }
        None
    }

    pub fn id(&self, row: usize) -> Option<Uuid> {
        Some(self.places.notes[self.get(row)?].0)
    }

    pub fn place_of(&self, id: Uuid) -> Option<usize> {
        self.places.by_id.get(&id).copied()
    }

    pub fn row_of_id(&self, id: Uuid) -> Option<usize> {
        self.row_of(self.place_of(id)?)
    }

    pub fn row_of(&self, place: usize) -> Option<usize> {
        let (_, position) = *self.places.notes.get(place)?;
        let mut end = 0;
        for group in &self.groups {
            end += group.len();
            if let Some(row) = group.row_of(position) {
                return Some(end - 1 - row);
            }
        }
        None
    }

    pub fn remove(&mut self, place: usize) {
        if let Some((_, position)) = self.places.notes.get(place) {
            for group in &mut self.groups {
                group.remove(*position);
            }
        }
    }
}

/// The copies of one session share a position in separate indexes.
/// This keeps two files from supplying half a query each.
#[derive(Default)]
struct Session {
    position: u32,
    files: HashMap<PathBuf, (usize, LiteralWords)>,
    vacant: Vec<usize>,
}

#[derive(Default)]
pub(super) struct Search {
    places: Arc<Places>,
    order: Order,
    all: Ordered,
    sessions: HashMap<Uuid, Session>,
    vacant: Vec<u32>,
    numbers: HashMap<u32, RoaringBitmap>,
    names: Labels,
    dates: Columns,
    copies: Vec<LiteralWordIndex>,
    /// A new session gets its position once the folder is in order.
    added: Vec<(Uuid, PathBuf, LiteralWords)>,
}

impl Search {
    pub(super) fn shared_number(&self, number: u32) -> bool {
        self.numbers.get(&number).is_some_and(|rows| rows.len() > 1)
    }

    pub(super) fn rows(&self) -> &HashMap<Uuid, usize> {
        &self.places.by_id
    }

    pub(super) fn forget(&mut self, path: &Path, id: Uuid) {
        let Some(session) = self.sessions.get_mut(&id) else {
            return;
        };
        if let Some((copy, old)) = session.files.remove(path) {
            self.copies[copy].replace(session.position, &old, &LiteralWords::default());
            session.vacant.push(copy);
        }
    }

    pub(super) fn put(&mut self, path: &Path, note: &Note, body: &str) {
        let text = format!("{}\n{}\n{body}", note.label(), note.date).to_lowercase();
        let text = LiteralWords::new(&text);
        if self.sessions.contains_key(&note.id) {
            self.index_file(note.id, path.to_owned(), text);
        } else {
            self.added.push((note.id, path.to_owned(), text));
        }
    }

    fn index_file(&mut self, id: Uuid, path: PathBuf, text: LiteralWords) {
        let session = self.sessions.get_mut(&id).expect("a listed note");
        let next = session.files.len();
        let (copy, old) = session.files.entry(path).or_insert_with(|| {
            (
                session.vacant.pop().unwrap_or(next),
                LiteralWords::default(),
            )
        });
        if *copy == self.copies.len() {
            self.copies.push(LiteralWordIndex::default());
        }
        self.copies[*copy].replace(session.position, old, &text);
        *old = text;
    }

    fn rename(&mut self, position: u32, old: Option<&Note>, new: Option<&Note>) {
        if let Some(old) = old
            && let Some(group) = self.numbers.get_mut(&old.number)
        {
            group.remove(position);
            if group.is_empty() {
                self.numbers.remove(&old.number);
            }
        }
        if let Some(new) = new {
            self.numbers.entry(new.number).or_default().insert(position);
        }
        let names = |note: &Note| {
            vec![
                note.title.trim().to_lowercase(),
                note.label().to_lowercase(),
            ]
        };
        let old_names = old.map(names).unwrap_or_default();
        let new_names = new.map(names).unwrap_or_default();
        self.names
            .replace(position as usize, &old_names, &new_names);
        self.dates.replace(
            position as usize,
            old.map_or("", |n| &n.date),
            new.map_or("", |n| &n.date),
        );
    }

    pub(super) fn sort(&mut self, old: &[Note], notes: &[Note]) {
        if old == notes {
            return;
        }
        let rows: HashMap<_, _> = notes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
        for note in old.iter().filter(|n| !rows.contains_key(&n.id)) {
            let session = self.sessions.remove(&note.id).expect("a listed note");
            self.rename(session.position, Some(note), None);
            self.vacant.push(session.position);
        }
        // Ordinary additions follow the previous evening, in one run of positions.
        for note in notes.iter().rev() {
            let before = self.rows().get(&note.id).map(|&i| &old[i]);
            if before == Some(note) {
                continue;
            }
            let next = self.sessions.len() as u32;
            let session = self.sessions.entry(note.id).or_insert_with(|| Session {
                position: self.vacant.pop().unwrap_or(next),
                ..Session::default()
            });
            let position = session.position;
            self.rename(position, before, Some(note));
        }
        let notes: Vec<_> = notes
            .iter()
            .map(|n| (n.id, self.sessions[&n.id].position))
            .collect();
        let positions = notes.iter().rev().map(|&(_, position)| position);
        self.order = Order::of(positions.clone());
        self.all = self.order.select(positions.collect());
        let by_position = notes
            .iter()
            .enumerate()
            .map(|(i, &(_, position))| (position, i))
            .collect();
        self.places = Arc::new(Places {
            by_id: rows,
            notes,
            by_position,
        });
        for (id, path, text) in std::mem::take(&mut self.added) {
            self.index_file(id, path, text);
        }
    }

    pub(super) fn find(&self, query: &str) -> Matches {
        let mut matches = Matches {
            places: self.places.clone(),
            groups: Vec::new(),
        };
        let parts: Vec<_> = words(query).collect();
        let Some((&first, rest)) = parts.split_first() else {
            matches.groups.push(self.all.clone());
            return matches;
        };
        let mut found = RoaringBitmap::new();
        for copy in &self.copies {
            let mut rows = copy.holding(first);
            for &part in rest {
                rows &= copy.holding(part);
            }
            found |= rows;
        }
        if found.is_empty() {
            return matches;
        }
        // Keep the session at its best rank. A copy can match the words,
        // but the number, label and date belong to the listed note.
        let mut best = |rows: &RoaringBitmap| {
            let kept = &found & rows;
            if !kept.is_empty() {
                found -= &kept;
                matches.groups.push(self.order.select(kept));
            }
        };
        let number = query.strip_prefix("session").unwrap_or(query);
        if let Ok(n) = number.trim_start_matches([' ', '#']).parse::<u32>()
            && let Some(rows) = self.numbers.get(&n)
        {
            best(rows);
        }
        for rows in self.names.link_ranks(query) {
            best(&rows);
        }
        let mut labels = self.names.holding(first);
        let mut dated = &labels | self.dates.holding(first);
        for &part in rest {
            let name = self.names.holding(part);
            dated &= &name | self.dates.holding(part);
            labels &= name;
        }
        best(&labels);
        best(&dated);
        if !found.is_empty() {
            matches.groups.push(self.order.select(found));
        }
        matches
    }
}
