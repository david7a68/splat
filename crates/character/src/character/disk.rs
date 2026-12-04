//! Every write of the campaign writers (`campaign.rs`, `campaign_package.rs`) goes through these
//! helpers. Each one first passes a fault point. In test builds a schedule on this thread can make
//! the Nth fault point fail (an I/O error) or panic (the process died there), so a test can stop
//! Apply at each write in turn (`faults`). In other builds a fault point is nothing.
//!
//! A raw write call outside this module fails the test `every_write_passes_a_fault_point`.
//!
//! **The record of an Apply.** While `recording` runs a body on a thread, each helper below adds
//! the write it made to that thread's open record ([`Writes`]): only this module can add to one,
//! so a write of Apply that is not in its record cannot exist. Apply runs on one thread (the
//! check's worker); a save on another thread (a sheet refresh) is not part of it and is not
//! recorded.
use splat_campaign::file_batch::{self, Change, Refusal, Written};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

/// Puts `after` at `path` (`None`: removes the file) only while the file holds `expected`
/// (`None`: no file): the one conditional write (`splat_campaign::file_batch::write`), which
/// checks the very file it replaces or removes.
pub(super) fn write(path: &Path, expected: Option<&[u8]>, after: Option<&[u8]>) -> Written {
    if let Err(error) = point() {
        return Written::Refused(Refusal::Io(error));
    }
    let written = file_batch::write(path, expected, after);
    match &written {
        Written::Done(()) | Written::Unsynced((), _) => {
            record(|writes| writes.note(path, expected, after, Made::File));
        }
        // What is at the path now is not known: an Undo cannot say what it would put back.
        Written::NotRestored { .. } => record(|writes| {
            writes.unknown.get_or_insert_with(|| path.to_owned());
        }),
        Written::Refused(_) => {}
    }
    written
}

/// Puts a staged file at `path`, over what is there: only for a file Splat owns and no person
/// edits (a path record), never a note.
pub(super) fn persist(temp: tempfile::NamedTempFile, path: &Path) -> io::Result<()> {
    point()?;
    // The record's bytes, read only while a record is open: before, what is there now.
    let bytes = recording_open().then(|| (read(path), read(temp.path())));
    temp.persist(path).map(drop).map_err(|e| e.error)?;
    if let Some((before, after)) = bytes {
        record(|writes| writes.note(path, before.as_deref(), after.as_deref(), Made::File));
    }
    Ok(())
}

/// Puts a staged file at `path` only if nothing is there. On failure the staged file comes back.
pub(super) fn persist_new(
    temp: tempfile::NamedTempFile,
    path: &Path,
) -> Result<(), tempfile::PersistError> {
    if let Err(error) = point() {
        return Err(tempfile::PersistError { error, file: temp });
    }
    let after = recording_open().then(|| read(temp.path()));
    temp.persist_noclobber(path).map(drop)?;
    if let Some(after) = after {
        record(|writes| writes.note(path, None, after.as_deref(), Made::Archive));
    }
    Ok(())
}

/// A second name for `from`. Fails when `to` exists, so it never overwrites.
pub(super) fn hard_link(from: &Path, to: &Path) -> io::Result<()> {
    point()?;
    std::fs::hard_link(from, to)?;
    if recording_open() {
        let after = read(to);
        record(|writes| writes.note(to, None, after.as_deref(), Made::File));
    }
    Ok(())
}

/// The bytes at `path`; `None`: no file there, or none that can be read (an Undo then refuses
/// at its own look).
fn read(path: &Path) -> Option<Vec<u8>> {
    std::fs::read(path).ok()
}

/// What a recorded write made at its path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Made {
    /// A note, a manifest, a path record or a holding name.
    File,
    /// A new archive (`archive_copy`): a spare copy that may be deleted at any time.
    Archive,
}

/// One file's change in a record: its bytes before the record's first write of it, and after
/// the last (`None`: no file).
#[derive(Clone, PartialEq, Eq)]
struct Net {
    before: Option<Vec<u8>>,
    after: Option<Vec<u8>>,
    made: Made,
}

/// What one Apply wrote, file by file: each file's bytes before Apply first wrote it and after
/// Apply last wrote it. Only the helpers of this module add to it (`recording`), as they write,
/// so it holds every write of its Apply, whole or not, and nothing else. A file that ends with
/// the bytes it had (a holding name made and dropped) is not in it.
///
/// Cost: the bytes of each changed file twice (before and after), once for each file however
/// often Apply wrote it. A page keeps one record (the last Apply's), and the next Apply's
/// replaces it.
#[derive(Clone, Default, PartialEq, Eq)]
#[must_use = "an Apply's record is its Undo"]
pub struct Writes {
    files: BTreeMap<PathBuf, Net>,
    /// A write whose outside file could not go back (`Written::NotRestored`): what is at that
    /// path is not known, so the Undo refuses.
    unknown: Option<PathBuf>,
}

impl std::fmt::Debug for Writes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Writes")
            .field("files", &self.files.keys().collect::<Vec<_>>())
            .field("unknown", &self.unknown)
            .finish()
    }
}

impl Writes {
    /// Whether nothing was written: there is nothing to undo.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.unknown.is_none()
    }

    /// The paths this record changed, in order (tests and words).
    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        self.files.keys().map(PathBuf::as_path)
    }

    /// Adds one write: the file held `before` and now holds `after`.
    fn note(&mut self, path: &Path, before: Option<&[u8]>, after: Option<&[u8]>, made: Made) {
        let after = after.map(<[u8]>::to_vec);
        match self.files.get_mut(path) {
            // The next write of a file this record wrote: its first bytes stay.
            Some(net) if net.after.as_deref() == before => {
                net.after = after;
                if made == Made::Archive {
                    net.made = made;
                }
            }
            // Another program wrote the file between two writes of this Apply: the Undo puts
            // back that program's bytes, not the ones before it.
            Some(net) => {
                *net = Net {
                    before: before.map(<[u8]>::to_vec),
                    after,
                    made,
                };
            }
            None => {
                self.files.insert(
                    path.to_owned(),
                    Net {
                        before: before.map(<[u8]>::to_vec),
                        after,
                        made,
                    },
                );
            }
        }
    }

    /// Puts back every file this record changed, as one batch (`file_batch::apply`): only while
    /// each still holds the bytes this record left, else nothing changes and the Undo says
    /// which file changed. Then each archive this record made goes, only while it still holds
    /// the bytes written into it; one that changed since stays, and the Undo says so. The
    /// caller holds the save lock.
    pub(super) fn undo(&self) -> Undone {
        if let Some(path) = &self.unknown {
            return Undone::Changed {
                path: path.clone(),
                refusal: Refusal::Changed,
            };
        }
        // The look: a file that changed since the Apply stops the Undo before any write, by
        // its typed reason. The batch checks each file again, at its own swap.
        for (path, net) in self.files.iter().filter(|(_, net)| net.made == Made::File) {
            let now = match std::fs::read(path) {
                Ok(bytes) => Some(bytes),
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => {
                    return Undone::Changed {
                        path: path.clone(),
                        refusal: Refusal::Unreadable(error),
                    };
                }
            };
            if now != net.after {
                let refusal = if net.after.is_none() {
                    Refusal::Exists
                } else {
                    Refusal::Changed
                };
                return Undone::Changed {
                    path: path.clone(),
                    refusal,
                };
            }
        }
        let changes: Vec<Change> = self
            .files
            .iter()
            .filter(|(_, net)| net.made == Made::File)
            .map(|(path, net)| Change {
                path: path.clone(),
                before: net.after.clone(),
                after: net.before.clone(),
            })
            .collect();
        let mut faults = Vec::new();
        match file_batch::apply(&changes) {
            file_batch::Applied::Done => {}
            file_batch::Applied::Unsynced(words) => faults.push(words),
            file_batch::Applied::Refused(words) => return Undone::Refused(words),
            file_batch::Applied::NeedsRepair(words) => return Undone::NeedsRepair(words),
        }
        let mut kept = Vec::new();
        for (path, net) in self
            .files
            .iter()
            .filter(|(_, net)| net.made == Made::Archive)
        {
            // An archive is a spare copy: one that is gone already is no change to put back.
            if !path.exists() {
                continue;
            }
            match file_batch::write(path, net.after.as_deref(), None) {
                Written::Done(()) => {}
                Written::Refused(Refusal::Changed | Refusal::Exists) => kept.push(path.clone()),
                outcome => faults.extend(outcome.words(path)),
            }
        }
        Undone::Done { kept, faults }
    }
}

/// What the Undo of an Apply did.
#[must_use]
#[derive(Debug)]
pub enum Undone {
    /// Every file holds its bytes from before the Apply. `kept`: archives the Apply made that
    /// changed since, so they stay. `faults`: the words of a folder sync that failed, or of an
    /// archive that could not go.
    Done {
        kept: Vec<PathBuf>,
        faults: Vec<String>,
    },
    /// Nothing changed: `path` changed since the Apply (or could not be read). The Undo would
    /// only refuse again: it ends.
    Changed { path: PathBuf, refusal: Refusal },
    /// Nothing changed: the system refused a write. The Undo stays.
    Refused(String),
    /// A rollback did not finish: the words name each file. The files are not what the record
    /// says: the Undo ends.
    NeedsRepair(String),
}

thread_local! {
    /// The record open on this thread (`recording`).
    static OPEN: RefCell<Option<Writes>> = const { RefCell::new(None) };
}

fn recording_open() -> bool {
    OPEN.with(|open| open.borrow().is_some())
}

fn record(add: impl FnOnce(&mut Writes)) {
    OPEN.with(|open| {
        if let Some(writes) = open.borrow_mut().as_mut() {
            add(writes);
        }
    });
}

/// Runs `body` with a record open on this thread, and gives back every write the helpers of
/// this module made during it. The record closes also when `body` unwinds. A record opened
/// inside another adds its writes to the outer one too.
pub(super) fn recording<T>(body: impl FnOnce() -> T) -> (T, Writes) {
    /// Closes the record and opens the outer one again, also on an unwind.
    struct Close(Option<Option<Writes>>);
    impl Close {
        fn take(&mut self) -> Writes {
            let outer = self.0.take().unwrap_or_default();
            let inner = OPEN.with(|open| open.replace(outer)).unwrap_or_default();
            record(|outer| {
                for (path, net) in &inner.files {
                    outer.note(path, net.before.as_deref(), net.after.as_deref(), net.made);
                }
                if outer.unknown.is_none() {
                    outer.unknown.clone_from(&inner.unknown);
                }
            });
            inner
        }
    }
    impl Drop for Close {
        fn drop(&mut self) {
            if self.0.is_some() {
                let _ = self.take();
            }
        }
    }
    let outer = OPEN.with(|open| open.replace(Some(Writes::default())));
    let mut close = Close(Some(outer));
    let value = body();
    let mut writes = close.take();
    writes.files.retain(|_, net| net.before != net.after);
    (value, writes)
}

#[cfg(not(test))]
fn point() -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
fn point() -> io::Result<()> {
    faults::point()
}

/// The fault schedule of this thread (tests only).
#[cfg(test)]
pub(super) mod faults {
    use std::cell::Cell;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    pub enum Kind {
        /// The write returns an I/O error.
        Error,
        /// The process dies at the write: it unwinds with a `Died` payload.
        Panic,
    }

    /// The payload of a fault point's unwind.
    pub struct Died;

    thread_local! {
        static AT: Cell<Option<(usize, Kind)>> = const { Cell::new(None) };
        static SEEN: Cell<usize> = const { Cell::new(0) };
    }

    /// From now on, fault point `at` (0 is the next one) fails in this way.
    pub fn arm(at: usize, kind: Kind) {
        AT.with(|cell| cell.set(Some((at, kind))));
        SEEN.with(|cell| cell.set(0));
    }

    /// Ends the schedule. Returns how many fault points were passed since `arm`.
    pub fn disarm() -> usize {
        AT.with(|cell| cell.set(None));
        SEEN.with(Cell::take)
    }

    pub(super) fn point() -> std::io::Result<()> {
        let Some((at, kind)) = AT.with(Cell::get) else {
            return Ok(());
        };
        let seen = SEEN.with(|cell| {
            let seen = cell.get();
            cell.set(seen + 1);
            seen
        });
        if seen != at {
            return Ok(());
        }
        match kind {
            Kind::Error => Err(std::io::Error::other(format!("fault point {at}"))),
            // No panic hook: the sweep stops Apply at many points, quietly.
            Kind::Panic => std::panic::resume_unwind(Box::new(Died)),
        }
    }
}

#[cfg(test)]
mod tests {
    /// The calls that write a file. Only this module may make them.
    const RAW: [&str; 6] = [
        ".persist(",
        "persist_noclobber(",
        "fs::rename(",
        "fs::remove_file(",
        "fs::write(",
        "fs::hard_link(",
    ];

    /// The campaign package writer reads the campaign's notes in one place (`Notes::read`),
    /// so a negative fact can come only from a complete read. Two other readers read other
    /// facts (`Destinations::owner`, `indexed`). A new reader fails this test.
    #[test]
    fn one_reader_of_the_campaigns_notes() {
        let source = include_str!("campaign_package.rs");
        let code = source
            .split("\n#[cfg(test)]\nmod tests")
            .next()
            .unwrap_or(source);
        for (call, allowed) in [("read_directory(", 3), ("required_references(", 1)] {
            assert_eq!(
                code.matches(call).count(),
                allowed,
                "campaign_package.rs calls `{call}` outside `Notes::read`: ask `Notes`"
            );
        }
    }

    /// #977: a record holds each file once, from its bytes before the first write to its bytes
    /// after the last. A file made and removed in one record is not in it. A file that another
    /// program wrote between two writes goes back to that program's bytes, not further. A
    /// record inside another adds its writes to the outer one. Its Undo refuses a file that was
    /// removed since; then it puts back every file.
    #[test]
    fn a_record_holds_each_file_from_before_its_first_write_to_after_its_last() {
        use super::{Undone, Written, persist, persist_new, recording, write};
        use std::io::Write as _;
        let dir = tempfile::tempdir().unwrap();
        let (one, two, gone) = (
            dir.path().join("one.md"),
            dir.path().join("two.md"),
            dir.path().join("gone.md"),
        );
        let (record, archive) = (
            dir.path().join(".path"),
            dir.path().join("one.md.splat-archive"),
        );
        std::fs::write(&one, "A").unwrap();
        std::fs::write(&two, "B").unwrap();
        std::fs::write(&record, "old place").unwrap();
        let staged = |bytes: &str| {
            let mut temp = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
            temp.write_all(bytes.as_bytes()).unwrap();
            temp
        };
        let done = |written: Written| assert!(matches!(written, Written::Done(())));
        let ((), outer) = recording(|| {
            done(write(&one, Some(b"A"), Some(b"X")));
            done(write(&one, Some(b"X"), Some(b"Y")));
            done(write(&gone, None, Some(b"held")));
            done(write(&gone, Some(b"held"), None));
            persist(staged("new place"), &record).unwrap();
            persist_new(staged("A"), &archive).unwrap();
            let ((), inner) = recording(|| {
                done(write(&two, Some(b"B"), Some(b"P")));
                // A sync writes two.md between two writes of the record.
                std::fs::write(&two, "S").unwrap();
                done(write(&two, Some(b"S"), Some(b"Q")));
            });
            assert_eq!(
                inner.paths().collect::<Vec<_>>(),
                [two.as_path()],
                "the inner record holds its write"
            );
        });
        assert_eq!(
            outer.paths().collect::<Vec<_>>(),
            [
                record.as_path(),
                one.as_path(),
                archive.as_path(),
                two.as_path()
            ],
            "every helper's write is in the record, a file made and removed is not, and the \
             inner record is in the outer"
        );
        std::fs::remove_file(&one).unwrap();
        assert!(matches!(
            outer.undo(),
            Undone::Changed { path, refusal: splat_campaign::file_batch::Refusal::Changed } if path == one
        ));
        assert_eq!(
            std::fs::read_to_string(&two).unwrap(),
            "Q",
            "nothing changed"
        );
        std::fs::write(&one, "Y").unwrap();
        assert!(
            matches!(outer.undo(), Undone::Done { kept, faults } if kept.is_empty() && faults.is_empty())
        );
        assert_eq!(std::fs::read_to_string(&one).unwrap(), "A");
        assert_eq!(
            std::fs::read_to_string(&two).unwrap(),
            "S",
            "the sync's words"
        );
        assert_eq!(std::fs::read_to_string(&record).unwrap(), "old place");
        assert!(
            !gone.exists() && !archive.exists(),
            "the archive it made goes"
        );
    }

    #[test]
    fn every_write_passes_a_fault_point() {
        for (name, source) in [
            ("campaign.rs", include_str!("campaign.rs")),
            ("campaign_package.rs", include_str!("campaign_package.rs")),
            (
                "campaign_package_former.rs",
                include_str!("campaign_package_former.rs"),
            ),
        ] {
            // The writers' own code: their tests write fixtures as they like.
            let code = source
                .split("\n#[cfg(test)]\nmod tests")
                .next()
                .unwrap_or(source);
            for raw in RAW {
                assert!(
                    !code.contains(raw),
                    "{name} writes with `{raw}` outside `disk`: use a `disk` helper"
                );
            }
        }
    }
}
