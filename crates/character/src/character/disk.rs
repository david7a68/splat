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

/// Puts `after` at `path` only while the file holds `expected` (`None`: no file): the one
/// conditional write (`splat_campaign::file_batch::write`), which checks the very file it
/// replaces.
pub(super) fn write(path: &Path, expected: Option<&[u8]>, after: &[u8]) -> Written {
    if let Err(error) = point() {
        return Written::Refused(Refusal::Io(splat_campaign::file_batch::Failed::new(
            splat_campaign::file_batch::Act::Save,
        )(error)));
    }
    let written = file_batch::write(path, expected, after);
    noted(path, &written, || Before::of(expected), Some(after));
    written
}

/// What keeps the words of a file that [`remove`] takes away: the archive that holds its exact
/// bytes (only `campaign::archive_copy` makes one), or why the file is Splat's own.
pub(super) enum Kept<'a> {
    Archive(&'a super::campaign::Archive),
    Own(file_batch::OwnFile),
}

/// Removes `path` only while it holds `expected` (`file_batch::remove_read`). The caller says
/// what keeps its words ([`Kept`]). While Apply's record is open, the removed bytes go to it,
/// for Apply's Undo; with no record open, the archive or the file's own reason stands for them.
pub(super) fn remove(path: &Path, expected: &[u8], kept: Kept<'_>) -> Written {
    if let Err(error) = point() {
        return Written::Refused(Refusal::Io(splat_campaign::file_batch::Failed::new(
            splat_campaign::file_batch::Act::Save,
        )(error)));
    }
    // The archive must hold the words now, or the removal waits: the next read archives again.
    if let Kept::Archive(archive) = &kept
        && !archive.holds(expected)
    {
        return Written::Refused(Refusal::Changed);
    }
    let (written, removed) = match file_batch::remove_read(path, expected) {
        Written::Done(removed) => (Written::Done(()), Some(removed)),
        Written::Unsynced(removed, error) => (Written::Unsynced((), error), Some(removed)),
        Written::Refused(refusal) => (Written::Refused(refusal), None),
        Written::NotRestored { kept, error } => (Written::NotRestored { kept, error }, None),
    };
    if let Some(removed) = removed {
        match OPEN.with(|open| open.borrow().is_some()) {
            true => {
                let bytes = removed.into_undo();
                noted(path, &written, || Before::Bytes(bytes), None);
            }
            false => removed.forget_own(match kept {
                Kept::Archive(_) => file_batch::OwnFile::Archived,
                Kept::Own(why) => why,
            }),
        }
    } else {
        noted(path, &written, || Before::Absent, None);
    }
    written
}

/// Adds a write's outcome to the open record.
fn noted(path: &Path, written: &Written, before: impl FnOnce() -> Before, after: Option<&[u8]>) {
    match written {
        Written::Done(()) | Written::Unsynced((), _) => {
            let before = before();
            record(|writes| writes.note(path, before, after, Made::File));
        }
        // What is at the path now is not known: an Undo cannot say what it would put back.
        Written::NotRestored { .. } => {
            record(|writes| writes.mark_not_known(path, NotKnown::Changed))
        }
        Written::Refused(_) => {}
    }
}

/// Puts `bytes` in a file Splat owns and no person edits (a path record, `file_batch::owned`),
/// over what is there; never a note.
pub(super) fn owned(
    file: splat_campaign::file_batch::owned::Owned<'_>,
    bytes: &[u8],
) -> io::Result<()> {
    point()?;
    let path = file.path();
    #[cfg(test)]
    faults::before_write(file);
    // The record's bytes before, read only while a record is open: what is there now.
    let before = recording_open().then(|| Before::read(&path));
    splat_campaign::file_batch::owned::write(file, bytes)?;
    if let Some(before) = before {
        record(|writes| writes.note(&path, before, Some(bytes), Made::File));
    }
    Ok(())
}

/// A new file at `path` holding `bytes`, only if nothing is there (`AlreadyExists`): it never
/// replaces a file (`file_batch::create`).
pub(super) fn create(path: &Path, bytes: &[u8]) -> io::Result<()> {
    point()?;
    splat_campaign::file_batch::create(path, bytes)?;
    record(|writes| writes.note(path, Before::Absent, Some(bytes), Made::Archive));
    Ok(())
}

/// A second name for `from`. Fails when `to` exists, so it never overwrites
/// (`file_batch::link_new`).
pub(super) fn hard_link(from: &Path, to: &Path) -> io::Result<()> {
    point()?;
    splat_campaign::file_batch::link_new(from, to)?;
    if recording_open() {
        let after = std::fs::read(to).ok();
        record(|writes| writes.note(to, Before::Absent, after.as_deref(), Made::File));
    }
    Ok(())
}

/// What a recorded write made at its path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Made {
    /// A note, a manifest, a path record or a holding name.
    File,
    /// A new archive (`archive_copy`): a spare copy that may be deleted at any time.
    Archive,
}

/// What a file held before a record's first write of it. Only a read that found no file says
/// `Absent`; a record that cannot say what a file held says so (`NotKnown`), and has no Undo.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Before {
    Absent,
    Bytes(Vec<u8>),
    NotKnown(NotKnown),
}

impl Before {
    /// What a conditional write confirmed the file held (`expected`).
    fn of(expected: Option<&[u8]>) -> Self {
        expected.map_or(Self::Absent, |bytes| Self::Bytes(bytes.to_vec()))
    }

    /// A read of the file before an unconditional write: only "not found" is `Absent`.
    fn read(path: &Path) -> Self {
        match std::fs::read(path) {
            Ok(bytes) => Self::Bytes(bytes),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Self::Absent,
            Err(_) => Self::NotKnown(NotKnown::Unreadable),
        }
    }

    /// Whether this is the state `bytes` stand for (`None`: no file).
    fn is(&self, bytes: Option<&[u8]>) -> bool {
        match (self, bytes) {
            (Self::Absent, None) => true,
            (Self::Bytes(held), Some(bytes)) => held == bytes,
            _ => false,
        }
    }

    /// The file this state puts back: `Ok(None)` no file; `Err` not known.
    fn file(&self) -> Result<Option<&[u8]>, NotKnown> {
        match self {
            Self::Absent => Ok(None),
            Self::Bytes(bytes) => Ok(Some(bytes)),
            Self::NotKnown(why) => Err(*why),
        }
    }
}

/// Why a record does not know what a file held before the Apply: then the Apply has no Undo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotKnown {
    /// The file could not be read before Apply wrote it.
    Unreadable,
    /// Another program wrote the file while Apply wrote it: between two of its writes, or
    /// during one (an outside file that could not go back).
    Changed,
}

/// One file's change in a record: what it held before the record's first write of it, and
/// after the last (`None`: no file).
#[derive(Clone, PartialEq, Eq)]
struct Net {
    before: Before,
    after: Option<Vec<u8>>,
    made: Made,
}

/// What one Apply wrote, file by file: what each file held before Apply first wrote it and its
/// bytes after Apply last wrote it. Only the helpers of this module add to it (`recording`), as
/// they write, so it holds every write of its Apply, whole or not, and nothing else. A file that
/// ends as it was (a holding name made and dropped) is not in it.
///
/// Cost: the bytes of each changed file twice (before and after), once for each file however
/// often Apply wrote it. A page keeps one record (the last Apply's), and the next Apply's
/// replaces it.
#[derive(Clone, Default, PartialEq, Eq)]
#[must_use = "an Apply’s record is its Undo"]
pub struct Writes {
    files: BTreeMap<PathBuf, Net>,
}

impl std::fmt::Debug for Writes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.files.keys()).finish()
    }
}

impl Writes {
    /// Whether nothing was written: there is nothing to undo.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The paths this record changed, in order (tests and words).
    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        self.files.keys().map(PathBuf::as_path)
    }

    /// The first file whose state before the Apply is not known, and why: while there is one,
    /// the Apply has no Undo.
    pub fn not_known(&self) -> Option<(&Path, NotKnown)> {
        self.files.iter().find_map(|(path, net)| match net.before {
            Before::NotKnown(why) => Some((path.as_path(), why)),
            _ => None,
        })
    }

    /// Adds one write: the file held `before` and now holds `after`. A write whose `before` is
    /// not what this record's last write of the file left means another program wrote it in
    /// between: what the file held before the Apply is then not known.
    fn note(&mut self, path: &Path, before: Before, after: Option<&[u8]>, made: Made) {
        let after = after.map(<[u8]>::to_vec);
        match self.files.get_mut(path) {
            Some(net) => {
                if !before.is(net.after.as_deref()) {
                    net.before = match before {
                        Before::NotKnown(why) => Before::NotKnown(why),
                        _ => Before::NotKnown(NotKnown::Changed),
                    };
                }
                net.after = after;
                if made == Made::Archive {
                    net.made = made;
                }
            }
            None => {
                self.files.insert(
                    path.to_owned(),
                    Net {
                        before,
                        after,
                        made,
                    },
                );
            }
        }
    }

    /// A write that could not put an outside file back: what is at `path` is not known.
    pub(super) fn mark_not_known(&mut self, path: &Path, why: NotKnown) {
        let net = self.files.entry(path.to_owned()).or_insert(Net {
            before: Before::NotKnown(why),
            after: None,
            made: Made::File,
        });
        net.before = Before::NotKnown(why);
    }

    /// Puts back every file this record changed, as one batch (`file_batch::apply`), after a
    /// look: every file must still hold the bytes this record left, in a folder that is still
    /// there (an Undo makes no folder), and `needed` (the caller's question about the batch) must
    /// not refuse. Else nothing changes, and the Undo says which file. Then each archive this
    /// record made goes, only while it still holds the bytes written into it; one that changed
    /// since stays, and the Undo says so. The caller holds the save lock.
    pub(super) fn undo(&self, needed: impl FnOnce(&[Change]) -> Option<Undone>) -> Undone {
        if let Some((path, why)) = self.not_known() {
            return Undone::NotKnown {
                path: path.to_owned(),
                why,
            };
        }
        if let Some(changed) = self.look() {
            return changed;
        }
        let changes: Vec<Change> = self
            .files
            .iter()
            .filter(|(_, net)| net.made == Made::File)
            .map(|(path, net)| Change {
                path: path.clone(),
                before: net.after.clone(),
                after: net.before.file().ok().flatten().map(<[u8]>::to_vec),
            })
            .collect();
        if let Some(refused) = needed(&changes) {
            return refused;
        }
        let mut faults = Vec::new();
        match file_batch::apply(&changes) {
            file_batch::Applied::Done => {}
            file_batch::Applied::Unsynced(words) => faults.push(words),
            // The batch found a file changed at its own swap, after the look: the same answer
            // as the look's, by that file. Another refusal changed nothing, and the Undo stays.
            file_batch::Applied::Refused(words) => {
                return self.look().unwrap_or(Undone::Refused(words));
            }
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
            // The archive this Apply made: it goes while it holds the bytes it was made with.
            let Some(made) = net.after.as_deref() else {
                kept.push(path.clone());
                continue;
            };
            match file_batch::remove_read(path, made).forget_own(file_batch::OwnFile::Undone) {
                Written::Done(()) => {}
                Written::Refused(Refusal::Changed | Refusal::Exists) => kept.push(path.clone()),
                outcome => faults.extend(outcome.words(path)),
            }
        }
        Undone::Done { kept, faults }
    }

    /// The look: the first file that does not hold the bytes this record left, or whose folder
    /// is gone (the campaign folder moved: an Undo makes no folder).
    fn look(&self) -> Option<Undone> {
        let changed = |path: &Path, refusal| {
            Some(Undone::Changed {
                path: path.to_owned(),
                refusal,
            })
        };
        for (path, net) in self.files.iter().filter(|(_, net)| net.made == Made::File) {
            use file_batch::FileState;
            if net.after.is_none()
                && let Some(parent) = path.parent()
            {
                match std::fs::metadata(parent) {
                    Ok(folder) if folder.is_dir() => {}
                    Ok(_) => return changed(path, Refusal::Changed),
                    Err(error) => return changed(path, Refusal::Unreadable(error)),
                }
            }
            match FileState::read(path, net.after.as_deref()) {
                FileState::Holds => {}
                FileState::Changed(_, reason) | FileState::Unknown(_, reason) => {
                    return changed(path, reason);
                }
            }
        }
        None
    }
}

/// What the Undo of an Apply did.
#[must_use]
#[derive(Debug)]
pub enum Undone {
    /// Every file holds what it held before the Apply. `kept`: archives the Apply made that
    /// changed since, so they stay. `faults`: the words of a folder sync that failed, or of an
    /// archive that could not go.
    Done {
        kept: Vec<PathBuf>,
        faults: Vec<String>,
    },
    /// Nothing changed: `path` changed since the Apply, could not be read, or its folder is
    /// gone. The Undo would only refuse again: it ends.
    Changed { path: PathBuf, refusal: Refusal },
    /// Nothing changed: what `path` held before the Apply is not known. The Apply has no Undo.
    NotKnown { path: PathBuf, why: NotKnown },
    /// Nothing changed: the note at `note` would go, and `user` needs what it holds. The Undo
    /// ends.
    Needed { note: PathBuf, user: String },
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
                    outer.note(path, net.before.clone(), net.after.as_deref(), net.made);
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
    writes
        .files
        .retain(|_, net| !net.before.is(net.after.as_deref()));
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
        static BLOCK: Cell<Option<std::path::PathBuf>> = const { Cell::new(None) };
        static AT: Cell<Option<(usize, Kind)>> = const { Cell::new(None) };
        static SEEN: Cell<usize> = const { Cell::new(0) };
    }

    /// A folder appears after preflight, just as the writer reaches this path.
    pub fn block_on_write(path: &std::path::Path) {
        BLOCK.set(Some(path.to_owned()));
    }

    pub(super) fn before_write(file: splat_campaign::file_batch::owned::Owned<'_>) {
        let Some(block) = BLOCK.take() else { return };
        if block != file.path() {
            BLOCK.set(Some(block));
            return;
        }
        splat_campaign::file_batch::owned::remove(file).unwrap();
        std::fs::create_dir_all(block.join("in the way")).unwrap();
    }

    /// From now on, fault point `at` (0 is the next one) fails in this way.
    pub fn arm(at: usize, kind: Kind) {
        AT.with(|cell| cell.set(Some((at, kind))));
        SEEN.set(0);
    }

    /// Ends the schedule. Returns how many fault points were passed since `arm`.
    pub fn disarm() -> usize {
        AT.with(|cell| cell.set(None));
        SEEN.with(Cell::take)
    }

    pub(super) fn point() -> std::io::Result<()> {
        let Some((at, kind)) = AT.get() else {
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
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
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
        for (call, allowed) in [
            ("read_directory(", 1),
            ("read_directory(campaign)", 1),
            ("read_folder(", 2),
            ("read_folder(campaign)", 1),
            ("read_folder(root)", 1),
            ("required_references(", 1),
        ] {
            assert_eq!(
                code.matches(call).count(),
                allowed,
                "campaign_package.rs calls `{call}` outside `Notes::read`: ask `Notes`"
            );
        }
    }

    /// #977: a record holds each file once, from what it held before the first write to its
    /// bytes after the last. A file made and removed in one record is not in it. A record inside
    /// another adds its writes to the outer one. Its Undo refuses a file that was removed since;
    /// then it puts back every file. A record that cannot say what a file held before (another
    /// program wrote it between two writes, or it could not be read) has no Undo that writes.
    #[test]
    fn a_record_holds_each_file_from_before_its_first_write_to_after_its_last() {
        use super::{NotKnown, Undone, Written, create, owned, recording, write};
        use splat_campaign::file_batch::owned::Owned;
        let dir = tempfile::tempdir().unwrap();
        let path_record = || Owned::PathRecord {
            campaign: dir.path(),
            sheet: uuid::Uuid::from_u128(7),
        };
        let (one, two, gone) = (
            dir.path().join("one.md"),
            dir.path().join("two.md"),
            dir.path().join("gone.md"),
        );
        let (record, archive) = (
            path_record().path(),
            dir.path().join("one.md.splat-archive"),
        );
        std::fs::create_dir_all(record.parent().unwrap()).unwrap();
        std::fs::write(&one, "A").unwrap();
        std::fs::write(&two, "B").unwrap();
        std::fs::write(&record, "old place").unwrap();
        let done = |written: Written| assert!(matches!(written, Written::Done(())));
        let ((), outer) = recording(|| {
            done(write(&one, Some(b"A"), b"X"));
            done(write(&one, Some(b"X"), b"Y"));
            done(write(&gone, None, b"held"));
            done(super::remove(
                &gone,
                b"held",
                super::Kept::Own(splat_campaign::file_batch::OwnFile::Generated),
            ));
            owned(path_record(), b"new place").unwrap();
            create(&archive, b"A").unwrap();
            let ((), inner) = recording(|| done(write(&two, Some(b"B"), b"P")));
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
        assert_eq!(outer.not_known(), None);
        std::fs::remove_file(&one).unwrap();
        assert!(
            matches!(
                outer.undo(|_| None),
                Undone::Changed { path, refusal: splat_campaign::file_batch::Refusal::Unreadable(error) }
                    if path == one && error.kind() == std::io::ErrorKind::NotFound
            ),
            "Apply Undo keeps the missing member’s read cause"
        );
        assert_eq!(
            std::fs::read_to_string(&two).unwrap(),
            "P",
            "nothing changed"
        );
        std::fs::write(&one, "Y").unwrap();
        // R6: two.md changes after the look, before the swap. The batch refuses it, and the
        // Undo ends as the look ends: by the file's name.
        let undone = outer.undo(|_| {
            std::fs::write(&two, "S").unwrap();
            None
        });
        assert!(
            matches!(&undone, Undone::Changed { path, refusal: splat_campaign::file_batch::Refusal::Changed } if path == &two),
            "a refusal at the swap names the file: {undone:?}"
        );
        assert_eq!(
            std::fs::read_to_string(&one).unwrap(),
            "Y",
            "nothing changed"
        );
        std::fs::write(&two, "P").unwrap();
        assert!(matches!(
            outer.undo(|_| None),
            Undone::Done { kept, faults } if kept.is_empty() && faults.is_empty()
        ));
        assert_eq!(std::fs::read_to_string(&one).unwrap(), "A");
        assert_eq!(std::fs::read_to_string(&two).unwrap(), "B");
        assert_eq!(std::fs::read_to_string(&record).unwrap(), "old place");
        assert!(
            !gone.exists() && !archive.exists(),
            "the archive it made goes"
        );

        // R1: a sync writes two.md between two writes of one record. What two.md held before
        // the record is not known, so the record has no Undo that writes.
        let ((), synced) = recording(|| {
            done(write(&two, Some(b"B"), b"P"));
            std::fs::write(&two, "S").unwrap();
            done(write(&two, Some(b"S"), b"Q"));
        });
        assert_eq!(
            synced.not_known(),
            Some((two.as_path(), NotKnown::Changed)),
            "an outside write between two writes is not known"
        );
        assert!(matches!(
            synced.undo(|_| None),
            Undone::NotKnown { path, why: NotKnown::Changed } if path == two
        ));
        assert_eq!(
            std::fs::read_to_string(&two).unwrap(),
            "Q",
            "nothing changed"
        );
        // A file that is there and cannot be read before a write is not known either: it is
        // never taken for no file.
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&record, std::fs::Permissions::from_mode(0o000)).unwrap();
        let ((), unread) = recording(|| owned(path_record(), b"third place").unwrap());
        assert_eq!(
            unread.not_known(),
            Some((record.as_path(), NotKnown::Unreadable)),
            "a file that cannot be read is not known"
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
