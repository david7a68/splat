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
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, OnceLock, Weak},
};

/// Keep the words of the reader, including custom tables, without indexing
/// link targets, markup, or a marked table or YAML block beside the prose.
pub(crate) fn prose(entry: &Entry) -> String {
    if entry.kind == "world" {
        return format!("{} {}", crate::world::aliases(entry).join(" "), entry.body);
    }
    let body = if creature::has_stats(entry) {
        creature::without_vitals(entry, &entry.body)
    } else {
        content::stat_blocks::reading_body(entry, &entry.body)
    };
    let mut out = String::new();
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
            if section.title != "Overview" {
                out.insert_str(start, &format!("{}\n", section.title));
            }
            out.push('\n');
        }
    }
    out
}

// Bump the cache directory version when extraction or tokenization changes.
// Include the fields that control removal of printed vitals.
fn digest(entry: &Entry) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(entry.kind.as_bytes());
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
    let dir = dirs.cache_dir().join("search-v2");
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

type Positions = BTreeSet<(i64, usize)>;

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
            "CREATE TABLE IF NOT EXISTS docs(id INTEGER PRIMARY KEY, digest BLOB UNIQUE)",
        )?;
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
        let mut positions = Positions::new();
        let mut added = BTreeSet::new();
        for &(at, entry) in docs {
            let key = digest(entry);
            let existing = tx
                .prepare_cached("SELECT id FROM docs WHERE digest=?")?
                .query_row([key.as_slice()], |row| row.get(0))
                .optional()?;
            let id = if let Some(id) = existing {
                id
            } else {
                let text = prose(entry).to_lowercase();
                if text.trim().is_empty() {
                    continue;
                }
                tx.prepare_cached("INSERT INTO docs(digest) VALUES(?)")?
                    .execute([key.as_slice()])?;
                let id = tx.last_insert_rowid();
                fts::insert(&tx, id, &text, (!first).then_some(&mut added))?;
                id
            };
            positions.insert((id, at));
        }
        // Only the first snapshot after close can discard old versions safely.
        if first {
            let mut all = tx.prepare("SELECT id FROM docs")?;
            for row in all.query_map([], |row| row.get::<_, i64>(0))? {
                let id = row?;
                if positions.range((id, 0)..=(id, usize::MAX)).next().is_none() {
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

impl Source {
    fn load(root: &Root, docs: &[(usize, &Entry)]) -> Result<Self> {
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

// FTS5 can append a batch in one segment when rows arrive in rowid order.
// A deletion still hides the original text at that position.
type Pending = BTreeMap<usize, Option<String>>;

#[derive(Default)]
pub(crate) struct Bodies {
    sources: Vec<Source>,
    pending: OnceLock<Mutex<Pending>>,
    edits: Mutex<Edits>,
}

// Library saves run on the UI thread. Writing even one row to the shared
// FTS5 tables can force a large merge. Index only the edited rows here,
// by Library position. The next load updates the shared cache on a worker.
#[derive(Default)]
struct Edits {
    replaced: HashSet<usize>,
    index: Option<Store>,
}

impl Edits {
    fn apply(&mut self, pending: Pending) -> Result<()> {
        if pending.is_empty() {
            return Ok(());
        }
        let store = match &mut self.index {
            Some(store) => store,
            None => self.index.insert(Store::build(None, &[])?.0),
        };
        let tx = store.db.transaction()?;
        for &at in pending.keys() {
            if !self.replaced.insert(at) {
                fts::remove(&tx, at as i64 + 1)?;
            }
        }
        let mut added = BTreeSet::new();
        for (at, text) in pending {
            if let Some(text) = text {
                fts::insert(&tx, at as i64 + 1, &text, Some(&mut added))?;
            }
        }
        tx.commit()?;
        store.vocab.add(added.iter().map(String::as_str));
        Ok(())
    }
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
            sources: folders
                .into_iter()
                .filter_map(|(root, docs)| Source::load(&root, &docs).ok())
                .collect(),
            ..Self::default()
        }
    }

    pub fn change(&self, at: usize, entry: Option<&Entry>) {
        let text = entry
            .filter(|e| searchable(e))
            .map(|e| prose(e).to_lowercase());
        // Keep only the last change at each position, including a deletion.
        self.pending
            .get_or_init(Default::default)
            .lock()
            .unwrap()
            .insert(at, text);
    }

    pub fn has_edits(&self) -> bool {
        self.pending.get().is_some()
    }

    pub fn search(&self, typed: &Typed) -> HashMap<usize, Rank> {
        let mut hits = HashMap::new();
        if typed.phrase().is_empty() {
            return hits;
        }
        for source in self.sources.iter().filter(|s| !s.positions.is_empty()) {
            let guard = source.store.lock().unwrap();
            if let Some(store) = guard.as_ref() {
                let _ = store.vocab.search(&store.db, typed, |id, rank| {
                    for &(_, at) in source.positions.range((id, 0)..=(id, usize::MAX)) {
                        hits.entry(at).or_insert(rank);
                    }
                });
            }
        }
        if let Some(pending) = self.pending.get() {
            // Only searches take the index lock. Release the queue before
            // touching SQLite so the next save never waits for a merge.
            let mut edits = self.edits.lock().unwrap();
            let batch = std::mem::take(&mut *pending.lock().unwrap());
            let _ = edits.apply(batch);
            hits.retain(|at, _| !edits.replaced.contains(at));
            if let Some(store) = &edits.index {
                let _ = store.vocab.search(&store.db, typed, |id, rank| {
                    hits.entry((id - 1) as usize).or_insert(rank);
                });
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
        let before = positions.iter().find(|(_, p)| *p == 0).unwrap().0;
        assert!(store.db.total_changes() > 0);
        drop(store);
        let (store, again) = Store::open(Some(&path), &docs).unwrap();
        assert_eq!(positions, again);
        assert_eq!(store.db.total_changes(), 0);
        drop(store);
        let changed = entry("A spell of forgetfulness.");
        let (store, positions) = Store::open(Some(&path), &[(1, &first), (2, &changed)]).unwrap();
        assert!(positions.contains(&(before, 1)));
        let mut ids = Vec::new();
        for query in ["result", "forgetfulenss"] {
            store
                .vocab
                .search(&store.db, &Typed::new(query), |id, _| ids.push(id))
                .unwrap();
        }
        assert_eq!(ids.len(), 1);
        assert!(positions.contains(&(ids[0], 2)));
    }

    #[test]
    fn indexed_prose_ranks_like_text_and_keeps_storage_out() {
        let note = entry(
            "# Reader\n\nA **silver** ink cloud! [Grapple](invisible). O’Brien. Côté.\n\n<!-- splat:yaml path=test -->\n\n```yaml\nsecret: hidden\n```\n\nAfterword.\n\n## Splat data\n\nPrivate.",
        );
        let dir = tempfile::tempdir().unwrap();
        let bodies = Bodies::new(std::iter::once((3, Some(dir.path()), &note)));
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
        for q in ["hidden", "secret", "private", "invisible"] {
            assert!(!text.as_str().contains(q), "{q}");
        }
        assert!(text.as_str().contains("afterword"));
        assert!(dir.path().read_dir().unwrap().next().is_none());

        // Library saves run on the UI thread. A write to the shared store can
        // force SQLite to merge thousands of pages before the save returns.
        let cache = shared(&Some(dir.path().to_owned()));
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
