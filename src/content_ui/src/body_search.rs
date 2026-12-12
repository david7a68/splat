//! A disposable full-text index for each source folder and the built-in books.
//! Library and Lookup can hold different snapshots. Rows are immutable while
//! either is open. Each snapshot maps only its own rows to its own positions.
mod fts;

/// A book-sized list can answer inline. Larger searches can return tens of
/// thousands of postings for a single keystroke and run on a worker.
pub(crate) const INLINE_LIMIT: usize = 4096;

use crate::{
    content::{self, Entry},
    library::{creature, presentation},
    matching::{Rank, Typed, words},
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
    let dir = dirs.cache_dir().join("search-v1");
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
                fts::insert(&tx, id, &text)?;
                if !first {
                    added.extend(words(&text).map(str::to_owned));
                }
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
                    for sql in [
                        "DELETE FROM terms WHERE rowid=?",
                        "DELETE FROM literals WHERE rowid=?",
                        "DELETE FROM docs WHERE id=?",
                    ] {
                        tx.prepare_cached(sql)?.execute([id])?;
                    }
                }
            }
        }
        tx.commit()?;
        if !first {
            self.vocab.add(added);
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

#[derive(Default)]
pub(crate) struct Bodies {
    sources: HashMap<Root, Source>,
    // Removing an old position needs no disk read, even if the cache has disappeared.
    ids: Vec<i64>,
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
        let mut bodies = Self::default();
        for (root, docs) in folders {
            bodies.include(root, &docs);
        }
        bodies
    }

    fn include(&mut self, root: Root, docs: &[(usize, &Entry)]) {
        let Ok(source) = Source::load(&root, docs) else {
            return;
        };
        for &(id, at) in &source.positions {
            if self.ids.len() <= at {
                self.ids.resize(at + 1, 0);
            }
            self.ids[at] = id;
        }
        if let Some(existing) = self.sources.get_mut(&root) {
            existing.positions.extend(source.positions);
        } else {
            self.sources.insert(root, source);
        }
    }

    pub fn change(
        &mut self,
        at: usize,
        old: Option<&crate::library::Note>,
        new: Option<&crate::library::Note>,
    ) {
        if let Some(note) = old
            && let Some(id) = self.ids.get_mut(at)
            && let Some(source) = self.sources.get_mut(&note.owner.root().map(Path::to_owned))
        {
            source.positions.remove(&(*id, at));
            *id = 0;
        }
        if let Some(note) = new
            && let Some(entry) = note.entry.as_ref().filter(|e| searchable(e))
        {
            self.include(note.owner.root().map(Path::to_owned), &[(at, entry)]);
        }
    }

    pub fn search(&self, typed: &Typed) -> HashMap<usize, Rank> {
        let mut hits = HashMap::new();
        if typed.phrase().is_empty() {
            return hits;
        }
        for source in self.sources.values().filter(|s| !s.positions.is_empty()) {
            let guard = source.store.lock().unwrap();
            if let Some(store) = guard.as_ref() {
                let _ = store.vocab.search(&store.db, typed, |id, rank| {
                    for &(_, at) in source.positions.range((id, 0)..=(id, usize::MAX)) {
                        hits.entry(at).or_insert(rank);
                    }
                });
            }
        }
        hits
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matching::TextWords;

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
        let text = TextWords::new(prose(&note).to_lowercase());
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
    }
}
