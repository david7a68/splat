//! A full-text index for each source folder and the built-in books, which can be made again at any time.
//! Its rows are immutable, and each snapshot maps its rows to its own positions.
use crate::{
    content::{self, Entry},
    library::presentation,
    matching::{
        fts,
        shelf::{Form, RoaringBitmap, Texts},
    },
};
use pulldown_cmark::{Event, Tag, TagEnd};
use rusqlite::{Connection, OptionalExtension, Result};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, Weak},
};

pub(crate) const INLINE_LIMIT: usize = 4096;

/// Goes up when a kept row holds other words for the same note, so that Splat makes it again.
const PROSE: u8 = 6;

/// The words of an entry that a reader shows: no comment, and no HP that Splat wrote in a sheet.
pub(crate) fn visible_body(entry: &Entry) -> String {
    let body = content::generated::searched_body(entry);
    crate::note_editor::comments::without_comments(&body).into_owned()
}

pub(crate) fn prose(entry: &Entry) -> String {
    if entry.kind == "world" {
        return format!("{} {}", crate::world::aliases(entry).join(" "), entry.body);
    }
    let body = content::stat_blocks::reading_body(entry, &visible_body(entry));
    let mut out = crate::library::reader::facts_search(entry);
    for section in presentation::reading_sections(&body, &entry.name) {
        if crate::library::reader::represented_item_source(entry, section.body) {
            continue;
        }
        let source = if content::has_data_marker(section.body) {
            section.body.to_owned()
        } else {
            presentation::overview_markdown(section.body)
        };
        let mut marked = false;
        let mut skip = 0;
        let start = out.len();
        for (event, range) in content::note_events(&source) {
            if range.start < skip {
                continue;
            }
            match event {
                Event::Html(raw) | Event::InlineHtml(raw) => {
                    marked |= content::has_data_marker(&raw)
                }
                Event::Start(Tag::Table(_) | Tag::CodeBlock(_)) if marked => {
                    skip = range.end;
                    marked = false;
                }
                Event::Start(Tag::Heading {
                    level: pulldown_cmark::HeadingLevel::H1,
                    ..
                }) => skip = range.end,
                Event::Text(text) | Event::Code(text) => out.push_str(&text),
                Event::End(
                    TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::TableCell | TagEnd::Item,
                )
                | Event::SoftBreak
                | Event::HardBreak => out.push('\n'),
                _ => {}
            }
        }
        if out.len() > start {
            if section.title != "Overview"
                && !(entry.kind == "spell" && content::spell::is_description(&section.title))
            {
                out.insert_str(start, &format!("{}\n", section.title));
            }
            out.push('\n');
        }
    }
    out
}

fn digest(entry: &Entry) -> [u8; 32] {
    digest_of(PROSE, entry)
}

fn digest_of(prose: u8, entry: &Entry) -> [u8; 32] {
    let shown = if entry.kind == "world" {
        format!("{:?}", crate::world::aliases(entry))
    } else {
        let vitals = content::stat_blocks::reading_vitals(entry);
        format!("{:?}", vitals.collect::<Vec<_>>())
    };
    let (kind, name, body) = (&entry.kind, &entry.name, &*entry.body);
    Sha256::digest(format!("{prose}\0{kind}\0{shown}\0{name}\0{body}")).into()
}

/// A folder, and whether these are its World notes. Lookup searches them in its own index, so its
/// first snapshot must not discard the rows that Library needs.
type Root = (Option<PathBuf>, bool);
type Slot = Mutex<Option<Store>>;
type Shared = Arc<Slot>;
type Documents<'a> = Vec<(usize, &'a Entry)>;

#[cfg(not(any(test, feature = "test-support")))]
fn cache_path((root, world): &Root) -> Option<PathBuf> {
    let dirs = directories::ProjectDirs::from("", "", "splat")?;
    let dir = dirs.cache_dir().join("search-v2");
    if root.as_ref().is_some_and(|p| dir.starts_with(p)) {
        return None;
    }
    std::fs::create_dir_all(&dir).ok()?;
    let name = root.as_ref().map_or_else(
        || "books".to_owned(),
        |path| format!("{:x}", Sha256::digest(path.as_os_str().as_encoded_bytes())),
    );
    let kind = if *world { "world.sqlite" } else { "sqlite" };
    Some(dir.join(name).with_extension(kind))
}

#[cfg(any(test, feature = "test-support"))]
fn cache_path(_: &Root) -> Option<PathBuf> {
    None
}

fn shared(root: &Root) -> Shared {
    static STORES: LazyLock<Mutex<HashMap<Root, Weak<Slot>>>> = LazyLock::new(Default::default);
    static BOOKS: LazyLock<Shared> = LazyLock::new(Default::default);
    if root.0.is_none() {
        return BOOKS.clone();
    }
    let mut stores = STORES.lock().unwrap();
    stores.retain(|_, store| store.strong_count() > 0);
    let slot = stores.entry(root.clone()).or_default();
    if let Some(store) = slot.upgrade() {
        return store;
    }
    let store = Shared::default();
    *slot = Arc::downgrade(&store);
    store
}

struct Store {
    db: Connection,
    vocab: fts::Vocabulary,
}

type Positions = Vec<(i64, usize, u64)>;

pub(crate) fn letters(text: &str) -> u64 {
    text.bytes()
        .filter(u8::is_ascii_alphanumeric)
        .fold(0, |bits, c| bits | (1 << (c.to_ascii_uppercase() - b'0')))
}

impl Store {
    fn open(path: Option<&Path>, docs: &[(usize, &Entry)]) -> Result<(Self, Positions)> {
        use rusqlite::{ErrorCode::*, config::DbConfig};
        let Some(path) = path else {
            return Self::build(Connection::open_in_memory()?, docs);
        };
        let build = || Self::build(Connection::open(path)?, docs);
        let built = build().or_else(|error| {
            let code = error.sqlite_error_code();
            if !matches!(code, Some(DatabaseCorrupt | NotADatabase)) {
                return Err(error);
            }
            let db = Connection::open(path)?;
            db.set_db_config(DbConfig::SQLITE_DBCONFIG_RESET_DATABASE, true)?;
            db.execute_batch("VACUUM")?;
            build()
        });
        // On a read-only or busy disk the same queries work in memory.
        built.or_else(|_| Self::open(None, docs))
    }

    fn build(db: Connection, docs: &[(usize, &Entry)]) -> Result<(Self, Positions)> {
        db.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA cache_size=-8192;
            CREATE TABLE IF NOT EXISTS docs(id INTEGER PRIMARY KEY, digest BLOB UNIQUE, letters INTEGER NOT NULL)",
        )?;
        db.execute_batch(fts::SCHEMA)?;
        let vocab = Default::default();
        let mut store = Self { db, vocab };
        let positions = store.attach(docs, true)?;
        store.vocab = fts::Vocabulary::load(&store.db)?;
        Ok((store, positions))
    }

    fn attach(&mut self, docs: &[(usize, &Entry)], first: bool) -> Result<Positions> {
        let tx = self.db.transaction()?;
        let mut positions = Positions::with_capacity(docs.len());
        let mut added = BTreeSet::new();
        let mut lookup = tx.prepare("SELECT id, letters FROM docs WHERE digest=?")?;
        let mut insert = tx.prepare("INSERT INTO docs(digest,letters) VALUES(?,?)")?;
        for &(at, entry) in docs {
            let key = digest(entry);
            let existing = lookup.query_row([key.as_slice()], |row| Ok((row.get(0)?, row.get(1)?)));
            let (id, mask) = if let Some(row) = existing.optional()? {
                row
            } else {
                let text = prose(entry).to_lowercase();
                if text.trim().is_empty() {
                    continue;
                }
                let mask = letters(&text);
                insert.execute((key.as_slice(), mask))?;
                let id = tx.last_insert_rowid();
                fts::insert(&tx, id, &text, (!first).then_some(&mut added))?;
                (id, mask)
            };
            positions.push((id, at, mask));
        }
        drop((lookup, insert));
        positions.sort_unstable();
        // Only the first snapshot after close can discard old versions safely.
        if first {
            let live: BTreeSet<i64> = positions.iter().map(|&(id, _, _)| id).collect();
            // In another order, a large removal takes ten times as long.
            let mut all = tx.prepare("SELECT id FROM docs ORDER BY id")?;
            let ids = all.query_map([], |row| row.get(0))?;
            for id in ids.collect::<Result<Vec<i64>>>()? {
                if !live.contains(&id) {
                    fts::remove(&tx, id)?;
                    tx.execute("DELETE FROM docs WHERE id=?", [id])?;
                }
            }
        }
        tx.commit()?;
        if !first {
            self.vocab.add(added.iter().map(String::as_str));
        }
        Ok(positions)
    }
}

struct Source {
    store: Shared,
    positions: Positions,
}

#[cfg(not(any(test, feature = "test-support")))]
type Loaded = Option<Source>;
/// Most tests search nothing: their stores wait for the first query.
#[cfg(any(test, feature = "test-support"))]
type Loaded = LazyLock<Option<Source>, Box<dyn FnOnce() -> Option<Source> + Send + Sync>>;

impl Source {
    #[cfg(not(any(test, feature = "test-support")))]
    fn of(root: Root, docs: Documents<'_>) -> Loaded {
        Self::load(&root, &docs).ok()
    }

    #[cfg(any(test, feature = "test-support"))]
    fn of(root: Root, docs: Documents<'_>) -> Loaded {
        let entries: Vec<_> = docs.into_iter().map(|(at, e)| (at, e.clone())).collect();
        LazyLock::new(Box::new(move || {
            let docs: Vec<_> = entries.iter().map(|(at, e)| (*at, e)).collect();
            Self::load(&root, &docs).ok()
        }))
    }

    fn load(root: &Root, docs: &[(usize, &Entry)]) -> Result<Self> {
        let store = shared(root);
        let mut guard = store.lock().unwrap();
        let positions = if let Some(existing) = guard.as_mut() {
            existing.attach(docs, false)?
        } else {
            let path = cache_path(root);
            let (new, positions) = Store::open(path.as_deref(), docs)?;
            *guard = Some(new);
            positions
        };
        drop(guard);
        Ok(Self { store, positions })
    }
}

/// A save must not trigger a merge in the shared index, so the changed positions have their own
/// until the next load.
#[derive(Clone, Default)]
pub(crate) struct Bodies {
    sources: Arc<[Loaded]>,
    changed: imbl::HashMap<usize, usize>,
    positions: imbl::Vector<usize>,
    edits: crate::matching::SearchIndex,
}

fn searchable(entry: &Entry) -> bool {
    entry.kind == "world"
        || !matches!(entry.kind.as_str(), "package" | "campaign" | "reference")
            && !entry.body.trim().is_empty()
}

impl Bodies {
    pub fn new<'a>(entries: impl Iterator<Item = (usize, Option<&'a Path>, &'a Entry)>) -> Self {
        let mut folders = HashMap::<Root, Documents>::new();
        for (at, root, entry) in entries {
            if searchable(entry) {
                let world = root.is_some() && entry.kind == "world";
                let folder = folders.entry((root.map(Path::to_owned), world));
                folder.or_default().push((at, entry));
            }
        }
        Self {
            sources: folders
                .into_iter()
                .map(|(root, docs)| Source::of(root, docs))
                .collect(),
            ..Self::default()
        }
    }

    fn sources(&self) -> impl Iterator<Item = &Source> {
        self.sources.iter().filter_map(|load| load.as_ref())
    }

    pub fn change(&mut self, at: usize, entry: Option<&Entry>) -> u64 {
        let row = *self.changed.entry(at).or_insert_with(|| {
            self.positions.push_back(at);
            self.positions.len() - 1
        });
        let mut mask = 0;
        self.edits.replace(row, |add| {
            if let Some(entry) = entry.filter(|e| searchable(e)) {
                let text = prose(entry).to_lowercase();
                mask = letters(&text);
                add(&text);
            }
        });
        mask
    }

    pub fn has_edits(&self) -> bool {
        !self.changed.is_empty()
    }
}

impl Texts for Bodies {
    fn holding(&self, forms: &[Form], of: Option<&RoaringBitmap>) -> RoaringBitmap {
        let mut found = RoaringBitmap::new();
        if forms.is_empty() {
            return found;
        }
        let place = |at: usize| u32::try_from(at).expect("fewer than 2^32 notes");
        for source in self.sources().filter(|s| !s.positions.is_empty()) {
            let guard = source.store.lock().unwrap();
            let Some(store) = guard.as_ref() else {
                continue;
            };
            let rows = &source.positions;
            let _ = fts::holding(&store.db, forms, |id| {
                let first = rows.partition_point(|&(row, _, _)| row < id);
                let same = rows[first..].iter().take_while(|&&(row, _, _)| row == id);
                found.extend(same.map(|&(_, at, _)| place(at)));
            });
        }
        if self.has_edits() {
            for &at in self.changed.keys() {
                found.remove(place(at));
            }
            let edited = self.edits.holding(forms, None);
            found.extend(edited.iter().map(|row| place(self.positions[row as usize])));
        }
        if let Some(of) = of {
            found &= of;
        }
        found
    }

    fn vocabulary(&self, read: &mut dyn FnMut(&fts::Vocabulary)) {
        for source in self.sources().filter(|s| !s.positions.is_empty()) {
            if let Some(store) = source.store.lock().unwrap().as_ref() {
                read(&store.vocab);
            }
        }
        if self.has_edits() {
            self.edits.vocabulary(read);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matching::asked::Asked;
    use crate::matching::shelf::{Answer, Shelf};

    fn spell() -> &'static Entry {
        let entries = content::definitions::entries().unwrap().iter();
        let mut spells = entries.filter(|entry| entry.kind == "spell");
        spells
            .find(|spell| !prose(spell).trim().is_empty())
            .unwrap()
    }

    fn entry(text: &str) -> Entry {
        let mut entry = spell().clone();
        entry.body = text.into();
        entry
    }

    /// The rows of one store.
    struct Rows<'a>(&'a Store);

    impl Texts for Rows<'_> {
        fn holding(&self, forms: &[Form], _: Option<&RoaringBitmap>) -> RoaringBitmap {
            let mut found = RoaringBitmap::new();
            let add = |id: i64| found.extend(u32::try_from(id));
            fts::holding(&self.0.db, forms, add).unwrap();
            found
        }

        fn vocabulary(&self, read: &mut dyn FnMut(&fts::Vocabulary)) {
            read(&self.0.vocab);
        }
    }

    #[test]
    fn a_reopened_store_keeps_its_rows_and_drops_old_words() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("body.sqlite");
        let first = entry("A sea of **ink**. Grapple a sailor.");
        let second = entry("A different result.");
        let docs = [(0, &first), (1, &second)];
        crate::file_batch::create(&path, b"broken cache").unwrap();
        let (store, positions) = Store::open(Some(&path), &docs).unwrap();
        assert!(store.db.total_changes() > 0);
        drop(store);
        let (store, again) = Store::open(Some(&path), &docs).unwrap();
        assert_eq!((positions, store.db.total_changes()), (again, 0));
        drop(store);
        let changed = entry("A spell of forgetfulness.");
        let (store, positions) = Store::open(Some(&path), &[(1, &first), (2, &changed)]).unwrap();
        let mut ids = Vec::new();
        for query in ["result", "forgetfulenss"] {
            let found = Shelf::default().search(Asked::read(query), &Rows(&store));
            ids.extend(found.found().map(i64::from));
        }
        assert_eq!(ids.len(), 1);
        assert!(positions.contains(&(ids[0], 2, letters(&prose(&changed).to_lowercase()))));
        // A row of the version before numbers had marks at their ends.
        let save = entry("A DC 15 save.");
        let text = prose(&save).to_lowercase();
        let key = digest_of(5, &save);
        let added = "INSERT INTO docs(digest,letters) VALUES(?,?)";
        store
            .db
            .execute(added, (key.as_slice(), letters(&text)))
            .unwrap();
        let id = store.db.last_insert_rowid();
        fts::insert(&store.db, id, &text, None).unwrap();
        store
            .db
            .execute("DELETE FROM literals WHERE rowid=?", [id])
            .unwrap();
        let plain = "INSERT INTO literals(rowid,body) VALUES(?,?)";
        store.db.execute(plain, (id, &text)).unwrap();
        drop(store);
        let (store, positions) = Store::open(Some(&path), &[(3, &save)]).unwrap();
        let mut ids = Vec::new();
        fts::holding(&store.db, &[Form::Text("15".into())], |id| ids.push(id)).unwrap();
        assert_eq!(ids, [positions[0].0]);
    }

    #[test]
    fn indexed_prose_reads_like_text_and_keeps_storage_out() {
        let note = entry(
            "# Reader\n\nA **silver** ink cloud, 15 DC 150! [Grapple](invisible). O’Brien. Côté. %% splat slot=actor_wolf_1 %%\n\n`%% visible %%`\n\n<!-- splat:yaml path=test -->\n\n```yaml\nsecret: hidden\n```\n\nAfterword.\n\n## Splat data\n\nPrivate.",
        );
        let dir = tempfile::tempdir().unwrap();
        let mut bodies = Bodies::new(std::iter::once((3, Some(dir.path()), &note)));
        let cache = shared(&(Some(dir.path().to_owned()), false));
        let mut place = entry("A place.");
        place.kind = "world".into();
        let both = [&note, &place].map(|note| (0, Some(dir.path()), note));
        assert_eq!(Bodies::new(both.into_iter()).sources.len(), 2);
        let find = |texts: &dyn Fn(Asked) -> Answer, words: &str| {
            let found = texts(Asked::read(words));
            (!found.typed.is_empty(), !found.close.is_empty())
        };
        let shelf = Shelf::default();
        find(&|asked| shelf.search(asked, &bodies), "");
        assert!(cache.lock().unwrap().is_none(), "no query needs a store");
        let text = prose(&note).to_lowercase();
        let shown = "ink cloud,grpaple,graple,cloud of ink,clo si,o’brien,côté,!,cl,afterword,visible,grxppxe,\",or,-,dc 15,dc 150,15,5,50";
        let hidden = "hidden,secret,private,invisible,actor_wolf_1";
        let plain = crate::matching::SearchIndex::new(1, |_, add| add(&text));
        let mut hits = 0;
        for q in shown.split(',').chain(hidden.split(',')) {
            let expected = find(&|asked| shelf.search(asked, &plain), q);
            assert_eq!(
                find(&|asked| shelf.search(asked, &bodies), q),
                expected,
                "{q}"
            );
            hits += usize::from(expected != (false, false));
        }
        assert_eq!(hits, 15);
        let numbers = ["dc 15", "dc 150"].map(|q| find(&|asked| shelf.search(asked, &bodies), q));
        assert_eq!(numbers, [(false, false), (true, false)], "15 DC 150");
        assert!(!hidden.split(',').any(|q| text.contains(q)));
        assert!(text.contains("afterword") && text.contains("%% visible %%"));
        assert!(dir.path().read_dir().unwrap().next().is_none());
        // A write to the shared store can hold the window for a long time.
        let writes = || cache.lock().unwrap().as_ref().unwrap().db.total_changes();
        let before = writes();
        bodies.change(3, Some(&entry("A violet moon.")));
        let find = |words: &str| find(&|asked| shelf.search(asked, &bodies), words);
        assert_eq!(
            [find("violet"), find("ink")],
            [(true, false), (false, false)]
        );
        assert_eq!(writes(), before);
    }

    #[test]
    fn a_save_keeps_what_the_words_and_numbers_of_a_note_find() {
        let dir = tempfile::tempdir().unwrap();
        let notes = [
            "Climb it with `DC 15`, or wait.",
            "DC 15… or 5.",
            "Area 1.2",
            "DC 150 for 1,500 gp",
            "2d6+1 damage",
            "+15 to hit, 15/day",
            "From the SRD 5.2.1.",
        ];
        let notes = notes.map(|text| {
            let mut note = entry(text);
            note.kind = "world".into();
            note
        });
        let rows = notes.iter().enumerate();
        let mut bodies = Bodies::new(rows.map(|(at, note)| (at, Some(dir.path()), note)));
        for saved in [false, true] {
            for (at, note) in notes.iter().enumerate().filter(|_| saved) {
                bodies.change(at, Some(note));
            }
            for (words, expected) in [
                ("dc 15", &[0, 1][..]),
                ("dc 1", &[]),
                ("15", &[0, 1, 5]),
                ("+15", &[5]),
                ("+1", &[4]),
                ("1", &[4]),
                ("2", &[4]),
                ("1.2", &[2]),
                ("5", &[1]),
                ("5.2.1", &[6]),
                ("5.2", &[]),
                ("150", &[3]),
                ("1,500 gp", &[3]),
                ("500", &[]),
            ] {
                let found = bodies.holding(&[Form::Text(words.into())], None);
                let found: Vec<_> = found.iter().collect();
                assert_eq!(found, expected, "{words}, saved: {saved}");
            }
        }
    }
}
