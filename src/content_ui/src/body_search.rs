//! A disposable full-text index for each source folder and the built-in books.
//! Library and Lookup can hold different snapshots. Rows are immutable while
//! either is open. Each snapshot maps only its own rows to its own positions.
use crate::matching::fts;

/// A book-sized list can answer inline. Larger searches can return tens of
/// thousands of postings for a single keystroke and run on a worker.
pub(crate) const INLINE_LIMIT: usize = 4096;

use crate::{
    content::{self, Entry},
    library::{creature, presentation},
    matching::{Rank, Typed},
};
use pulldown_cmark::{Event, Tag, TagEnd};
use rusqlite::{Connection, OptionalExtension, Result};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, Weak},
};

/// Keep the words of the reader, including custom tables, without indexing
/// link targets, markup, or a marked table or YAML block beside the prose.
pub(crate) fn prose(entry: &Entry) -> String {
    // World searches aliases and the full source. Its previews use only
    // visible reader lines (ContentIndex::match_line).
    if entry.kind == "world" {
        return format!("{} {}", crate::world::aliases(entry).join(" "), entry.body);
    }
    // Strip comments before splitting sections. A hidden heading or
    // roster slot must not become a search result or a preview.
    let visible = crate::note_editor::comments::without_comments(&entry.body);
    let body = if creature::has_stats(entry) {
        creature::without_vitals(entry, &visible)
    } else {
        content::stat_blocks::reading_body(entry, &visible)
    };
    let mut out = crate::library::reader::spell_search(entry);
    for section in presentation::reading_sections(&body, &entry.name) {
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

// Include the fields that control removal of printed vitals.
fn digest(entry: &Entry) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(entry.kind.as_bytes());
    if entry.kind == "spell" {
        hash.update(b"spell display and partial casting facts");
    }
    hash.update([0, creature::has_stats(entry) as u8]);
    if entry.kind == "world" {
        for alias in crate::world::aliases(entry) {
            hash.update(alias.as_bytes());
            hash.update([0]);
        }
    } else {
        for vital in content::stat_blocks::reading_vitals(entry) {
            hash.update([vital.is_some() as u8]);
            hash.update(vital.unwrap_or_default().to_le_bytes());
        }
    }
    hash.update(entry.name.as_bytes());
    hash.update([0]);
    hash.update(entry.body.as_bytes());
    hash.finalize().into()
}

type Root = Option<PathBuf>;
type Slot = Mutex<Option<Store>>;
type Shared = Arc<Slot>;
type Documents<'a> = Vec<(usize, &'a Entry)>;

#[cfg(not(any(test, feature = "test-support")))]
fn cache_path(root: Option<&Path>) -> Option<PathBuf> {
    let dirs = directories::ProjectDirs::from("", "", "splat")?;
    let dir = dirs.cache_dir().join("search");
    if root.is_some_and(|p| dir.starts_with(p)) {
        return None;
    }
    std::fs::create_dir_all(&dir).ok()?;
    let name = root.map_or_else(
        || "books".to_owned(),
        |path| format!("{:x}", Sha256::digest(path.as_os_str().as_encoded_bytes())),
    );
    Some(dir.join(name).with_extension("sqlite"))
}

#[cfg(any(test, feature = "test-support"))]
fn cache_path(_: Option<&Path>) -> Option<PathBuf> {
    None
}

fn shared(root: &Root) -> Shared {
    static STORES: LazyLock<Mutex<HashMap<Root, Weak<Slot>>>> = LazyLock::new(Default::default);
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

/// Each document carries the ASCII letters and digits in its visible prose.
/// Lookup can index single keys without parsing the books again on each load.
type Positions = Vec<(i64, usize, u64)>;

pub(crate) fn letters(text: &str) -> u64 {
    text.bytes()
        .filter(u8::is_ascii_alphanumeric)
        .fold(0, |bits, c| bits | (1 << (c.to_ascii_uppercase() - b'0')))
}

impl Store {
    fn open(path: Option<&Path>, docs: &[(usize, &Entry)]) -> Result<(Self, Positions)> {
        use rusqlite::{ErrorCode, config::DbConfig};
        if let Some(path) = path {
            match Self::build(Some(path), docs) {
                Ok(opened) => return Ok(opened),
                Err(error)
                    if matches!(
                        error.sqlite_error_code(),
                        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
                    ) =>
                {
                    // Reset only a corrupt Splat cache. On a read-only or busy
                    // disk, the same schema and queries work in memory.
                    let reset = || -> Result<()> {
                        let db = Connection::open(path)?;
                        db.set_db_config(DbConfig::SQLITE_DBCONFIG_RESET_DATABASE, true)?;
                        db.execute_batch("VACUUM")
                    };
                    if reset().is_ok()
                        && let Ok(opened) = Self::build(Some(path), docs)
                    {
                        return Ok(opened);
                    }
                }
                Err(_) => {}
            }
        }
        Self::build(None, docs)
    }

    fn build(path: Option<&Path>, docs: &[(usize, &Entry)]) -> Result<(Self, Positions)> {
        let db = match path {
            Some(path) => Connection::open(path)?,
            None => Connection::open_in_memory()?,
        };
        db.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA cache_size=-8192;",
        )?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS docs(id INTEGER PRIMARY KEY, digest BLOB UNIQUE, letters INTEGER)",
        )?;
        // Backfill the disposable cache from visible prose as each old document
        // is attached. Its FTS rows remain valid, including in another snapshot.
        if db.prepare("SELECT letters FROM docs LIMIT 0").is_err() {
            db.execute_batch("ALTER TABLE docs ADD COLUMN letters INTEGER")?;
        }
        db.execute_batch(fts::SCHEMA)?;
        let mut store = Self {
            db,
            vocab: Default::default(),
        };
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
            let existing = lookup
                .query_row([key.as_slice()], |row| {
                    Ok((row.get::<_, i64>(0)?, row.get::<_, Option<u64>>(1)?))
                })
                .optional()?;
            let (id, mask) = if let Some((id, cached)) = existing {
                let mask = if let Some(value) = cached {
                    value
                } else {
                    let mask = letters(&prose(entry).to_lowercase());
                    tx.prepare_cached("UPDATE docs SET letters=? WHERE id=?")?
                        .execute((mask, id))?;
                    mask
                };
                (id, mask)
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
            let mut all = tx.prepare("SELECT id FROM docs ORDER BY id")?;
            let mut live = positions.iter().map(|&(id, _, _)| id).peekable();
            for row in all.query_map([], |row| row.get::<_, i64>(0))? {
                let id = row?;
                while live.peek().is_some_and(|&row| row < id) {
                    live.next();
                }
                if live.peek() != Some(&id) {
                    fts::remove(&tx, id)?;
                    tx.prepare_cached("DELETE FROM docs WHERE id=?")?
                        .execute([id])?;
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

#[cfg(any(test, feature = "test-support"))]
type PendingSource = LazyLock<Option<Source>, Box<dyn FnOnce() -> Option<Source> + Send + Sync>>;

impl Source {
    // A test's store lives in memory. Keep the same immutable entries and positions
    // until a nonempty query needs them. LazyLock drops the inputs after loading
    // and shares the result, including a failed load, with every edited snapshot.
    #[cfg(any(test, feature = "test-support"))]
    fn pending(root: Root, docs: Documents<'_>) -> PendingSource {
        let entries: Vec<_> = docs.into_iter().map(|(at, e)| (at, e.clone())).collect();
        LazyLock::new(Box::new(move || {
            let docs: Vec<_> = entries.iter().map(|(at, e)| (*at, e)).collect();
            Self::load(&root, &docs).ok()
        }))
    }

    // Test windows share one in-memory SQLite index of the embedded books. Lookup
    // and Library give the same entries different positions. Map them without
    // taking the connection lock or attaching every book again.
    #[cfg(any(test, feature = "test-support"))]
    fn books(docs: &[(usize, &Entry)]) -> Option<Self> {
        // Generated fixtures can also use the built-in owner. Avoid loading the
        // books for a test of a synthetic list.
        content::definitions::source_file(&docs.first()?.1.path)?;
        type Books = (Shared, HashMap<[u8; 32], Option<(i64, u64)>>);
        static BOOKS: LazyLock<Option<Books>> = LazyLock::new(|| {
            let entries = content::definitions::entries().ok()?;
            let docs: Vec<_> = entries
                .iter()
                .enumerate()
                .filter(|(_, e)| searchable(e))
                .collect();
            let (store, positions) = Store::open(None, &docs).ok()?;
            // An entry with no visible prose has no SQLite row.
            let mut ids = vec![None; entries.len()];
            for (id, at, mask) in positions {
                ids[at] = Some((id, mask));
            }
            let rows = entries
                .iter()
                .zip(ids)
                .map(|(e, id)| (digest(e), id))
                .collect();
            Some((Arc::new(Mutex::new(Some(store))), rows))
        });
        let (store, rows) = BOOKS.as_ref()?;
        let mut positions = Positions::with_capacity(docs.len());
        for &(at, entry) in docs {
            // Match the same content as Store::attach. Edits can keep the id.
            if let Some((id, mask)) = *rows.get(&digest(entry))? {
                positions.push((id, at, mask));
            }
        }
        positions.sort_unstable();
        Some(Self {
            store: Arc::clone(store),
            positions,
        })
    }

    fn load(root: &Root, docs: &[(usize, &Entry)]) -> Result<Self> {
        #[cfg(any(test, feature = "test-support"))]
        if root.is_none()
            && let Some(books) = Self::books(docs)
        {
            return Ok(books);
        }
        let store = shared(root);
        let mut guard = store.lock().unwrap();
        let positions = if let Some(existing) = guard.as_mut() {
            existing.attach(docs, false)?
        } else {
            let path = cache_path(root.as_deref());
            let (new, positions) = Store::open(path.as_deref(), docs)?;
            *guard = Some(new);
            positions
        };
        drop(guard);
        Ok(Self { store, positions })
    }
}

// A save must not trigger a merge in the shared SQLite index. Keep a
// compact, searchable list of just the changed positions until the next
// load. An older reader shares the base and keeps its own changes.
#[derive(Clone, Default)]
pub(crate) struct Bodies {
    #[cfg(not(any(test, feature = "test-support")))]
    sources: Arc<[Source]>,
    #[cfg(any(test, feature = "test-support"))]
    sources: Arc<[PendingSource]>,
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
                folders
                    .entry(root.map(Path::to_owned))
                    .or_default()
                    .push((at, entry));
            }
        }
        Self {
            #[cfg(not(any(test, feature = "test-support")))]
            sources: folders
                .into_iter()
                .filter_map(|(root, docs)| Source::load(&root, &docs).ok())
                .collect(),
            #[cfg(any(test, feature = "test-support"))]
            sources: folders
                .into_iter()
                .map(|(root, docs)| Source::pending(root, docs))
                .collect(),
            ..Self::default()
        }
    }

    /// The base snapshot, before any calls to change.
    pub fn initial_letters(&self, count: usize) -> Vec<u64> {
        debug_assert!(!self.has_edits());
        let mut masks = vec![0; count];
        for source in self.sources() {
            for &(_, at, mask) in &source.positions {
                masks[at] = mask;
            }
        }
        masks
    }

    fn sources(&self) -> impl Iterator<Item = &Source> {
        let sources = self.sources.iter();
        #[cfg(any(test, feature = "test-support"))]
        let sources = sources.filter_map(|load| load.as_ref());
        sources
    }

    pub fn change(&mut self, at: usize, entry: Option<&Entry>) -> u64 {
        // An empty replacement hides an old hit, including after a deletion.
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

    pub fn search(&self, typed: &Typed) -> HashMap<usize, Rank> {
        let mut hits = HashMap::new();
        if typed.phrase().is_empty() {
            return hits;
        }
        for source in self.sources().filter(|s| !s.positions.is_empty()) {
            let guard = source.store.lock().unwrap();
            if let Some(store) = guard.as_ref() {
                let _ = store.vocab.search(&store.db, typed, |id, rank| {
                    let rows = &source.positions;
                    let first = rows.partition_point(|&(row, _, _)| row < id);
                    for &(_, at, _) in rows[first..].iter().take_while(|&&(row, _, _)| row == id) {
                        hits.entry(at).or_insert(rank);
                    }
                });
            }
        }
        if self.has_edits() {
            hits.retain(|at, _| !self.changed.contains_key(at));
            for (row, rank) in self.edits.text_matches(typed) {
                hits.insert(self.positions[row], rank);
            }
        }
        hits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(text: &str) -> Entry {
        let mut entry = content::definitions::entries()
            .unwrap()
            .iter()
            .find(|e| e.kind == "spell")
            .unwrap()
            .clone();
        entry.body = text.into();
        entry
    }

    #[test]
    fn reopen_reuses_unchanged_rows_and_drops_obsolete_spellings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("body.sqlite");
        let first = entry("A sea of **ink**. Grapple a sailor.");
        let second = entry("A different result.");
        let docs = [(0, &first), (1, &second)];
        crate::file_batch::create(&path, b"broken cache").unwrap();
        let (store, positions) = Store::open(Some(&path), &docs).unwrap();
        assert_eq!(store.db.path(), path.to_str());
        let before = positions.iter().find(|(_, p, _)| *p == 0).unwrap().0;
        assert!(store.db.total_changes() > 0);
        drop(store);
        let (store, again) = Store::open(Some(&path), &docs).unwrap();
        assert_eq!(positions, again);
        assert_eq!(store.db.total_changes(), 0);
        // A cache made before the first-letter index retains its existing FTS rows.
        store
            .db
            .execute_batch("ALTER TABLE docs DROP COLUMN letters")
            .unwrap();
        drop(store);
        let (store, migrated) = Store::open(Some(&path), &docs).unwrap();
        assert_eq!(migrated, positions);
        assert_eq!(
            store.db.total_changes(),
            2,
            "only fill the two missing masks"
        );
        drop(store);
        let changed = entry("A spell of forgetfulness.");
        let (store, positions) = Store::open(Some(&path), &[(1, &first), (2, &changed)]).unwrap();
        assert!(positions.contains(&(before, 1, letters(&prose(&first).to_lowercase()))));
        let mut ids = Vec::new();
        for query in ["result", "forgetfulenss"] {
            store
                .vocab
                .search(&store.db, &Typed::new(query), |id, _| ids.push(id))
                .unwrap();
        }
        assert_eq!(ids.len(), 1);
        assert!(positions.contains(&(ids[0], 2, letters(&prose(&changed).to_lowercase()))));
    }

    #[test]
    fn readers_share_the_books_but_keep_their_own_positions_and_edits() {
        let book = content::definitions::entries()
            .unwrap()
            .iter()
            .find(|e| e.kind == "spell" && !prose(e).trim().is_empty())
            .unwrap();
        let first = Source::books(&[(0, book)]).unwrap();
        let copy = book.clone();
        let next = Source::load(&None, &[(9, book), (3, &copy)]).unwrap();
        let row = first.positions[0].0;
        let mask = letters(&prose(book).to_lowercase());
        assert_eq!(next.positions, [(row, 3, mask), (row, 9, mask)]);
        let mut changed = copy;
        changed.body = "Mauvequartz".into();
        let edited = Bodies::new(std::iter::once((3, None, &changed)));
        let mut removed = edited.clone();
        removed.change(3, None);
        assert!(removed.search(&Typed::new("mauvequartz")).is_empty());
        assert!(edited.search(&Typed::new("mauvequartz")).contains_key(&3));
    }

    #[test]
    fn indexed_prose_ranks_like_text_and_keeps_storage_out() {
        let note = entry(
            "# Reader\n\nA **silver** ink cloud! [Grapple](invisible). O’Brien. Côté. %% splat slot=actor_wolf_1 %%\n\n`%% visible %%`\n\n<!-- splat:yaml path=test -->\n\n```yaml\nsecret: hidden\n```\n\nAfterword.\n\n## Splat data\n\nPrivate.",
        );
        let dir = tempfile::tempdir().unwrap();
        let mut bodies = Bodies::new(std::iter::once((3, Some(dir.path()), &note)));
        let cache = shared(&Some(dir.path().to_owned()));
        let _ = bodies.search(&Typed::new(""));
        assert!(
            cache.lock().unwrap().is_none(),
            "no query needs a store yet"
        );
        let text = prose(&note).to_lowercase();
        for q in [
            "ink cloud",
            "grpaple",
            "graple",
            "silver",
            "cloud of ink",
            "clo si",
            "o’brien",
            "côté",
            "!",
            "cl",
            "afterword",
            "actor_wolf_1",
            "visible",
            "grxppxe",
            "\"",
            "or",
            "-",
            "hidden",
            "secret",
            "private",
            "invisible",
        ] {
            let typed = Typed::new(q);
            let expected = typed.with_text(None, &text, 7);
            assert_eq!(
                bodies.search(&typed).get(&3).copied(),
                expected,
                "{q} in {}",
                text.as_str()
            );
        }
        for q in ["hidden", "secret", "private", "invisible", "actor_wolf_1"] {
            assert!(!text.as_str().contains(q), "{q}");
        }
        assert!(text.as_str().contains("afterword"));
        assert!(text.contains("%% visible %%"));
        assert!(dir.path().read_dir().unwrap().next().is_none());

        // Library saves run on the UI thread. A write to the shared store can
        // force SQLite to merge thousands of pages before the save returns.
        let writes = || cache.lock().unwrap().as_ref().unwrap().db.total_changes();
        let before = writes();
        bodies.change(3, Some(&entry("A violet moon.")));
        let violet = bodies.search(&Typed::new("violet"));
        assert_eq!(
            writes(),
            before,
            "an edit must leave the shared cache alone"
        );
        assert!(violet.contains_key(&3));
        assert!(bodies.search(&Typed::new("ink")).is_empty());
    }
}
