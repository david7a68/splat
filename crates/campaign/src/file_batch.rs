//! The one way Splat replaces or removes a file it read: [`write`] for one file, [`remove_seen`]
//! for a file a list showed, [`apply`] for several. Every caller gives what it read (the bytes,
//! or the [`Print`] of the bytes a row was drawn from; `None`: no file), and only this module
//! checks it, at the one moment that counts.
//!
//! **How a write keeps outside words (Linux).** The new bytes go whole into a temporary file
//! beside the destination. A replace then swaps that file in (`renameat2(RENAME_EXCHANGE)`), so
//! the file it displaced is in Splat's hands under the temporary name. A remove first moves the
//! file aside under a new name in the same folder (a no-clobber rename). Only then is the
//! displaced file compared with what Splat read: a file that holds it goes; other bytes (a sync
//! or an editor saved in between) go back to the destination, and the write is refused. A
//! [`Displaced`] value is the only way to an outcome, and only the swap makes one, so no path
//! compares and then renames over a file it did not check. A first creation needs no swap: its
//! no-clobber rename refuses a file that is there.
//!
//! **Splat's own file.** After a refused swap, the swap back brings back whatever is at the
//! destination. It is Splat's staged file only when it has the staged file's identity AND still
//! holds the bytes Splat wrote (`is_ours`); anything else (a later sync, or an editor that wrote
//! into the staged file in place) stays beside the note under a name a person sees.
//!
//! **What a kill leaves.** Every file is written whole (a temporary file, then a rename), so no
//! file is damaged. A kill between the swap and the check leaves Splat's new bytes at the
//! destination and the displaced file beside it, under `.<random>.splat-swap`: if it held
//! outside words, they are still on disk there. A kill during a remove leaves the file under that
//! name and no file at the destination. Several files after a kill are not whole together
//! (`AGENTS.md` does not ask for it).
//!
//! **The stated limit.** The swap needs Linux and a file system that knows `RENAME_EXCHANGE` and
//! `RENAME_NOREPLACE`. Elsewhere, and on a file system that refuses them (`EINVAL`, `ENOSYS`,
//! `EOPNOTSUPP`: some network and FUSE mounts), the write compares and then renames by path
//! (`compare_then_move`). A sync that lands in the microseconds between the two loses its words
//! there. That decision is made in one place, `swap::take`.
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

pub struct Change {
    pub path: PathBuf,
    pub before: Option<Vec<u8>>,
    pub after: Option<Vec<u8>>,
}

impl Change {
    pub fn text(path: PathBuf, before: Option<&str>, after: Option<&str>) -> Self {
        Self {
            path,
            before: before.map(|s| s.as_bytes().to_vec()),
            after: after.map(|s| s.as_bytes().to_vec()),
        }
    }
}

/// The fingerprint of a file's words as a list read them: their length and SHA-256. A row keeps
/// it in place of the bytes, so a remove from the row checks the file the row was drawn from.
/// Line endings and a byte-order mark are not words (`AGENTS.md`): `\r\n` counts as `\n`, and a
/// leading BOM is skipped, in text that is UTF-8. A collision of SHA-256 is not a path one DM,
/// an editor and a sync tool can take.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Print {
    len: u64,
    digest: [u8; 32],
}

impl Print {
    /// The print of `bytes` as they were read.
    pub fn of(bytes: &[u8]) -> Self {
        let words = match std::str::from_utf8(bytes) {
            Ok(text) => {
                let text = text.strip_prefix('\u{feff}').unwrap_or(text);
                if text.contains('\r') {
                    std::borrow::Cow::Owned(text.replace("\r\n", "\n").into_bytes())
                } else {
                    std::borrow::Cow::Borrowed(text.as_bytes())
                }
            }
            Err(_) => std::borrow::Cow::Borrowed(bytes),
        };
        Self {
            len: words.len() as u64,
            digest: Sha256::digest(&words).into(),
        }
    }
}

/// What Splat read of a file: its exact bytes, or a row's print of them.
#[derive(Clone, Copy)]
enum Seen<'a> {
    Bytes(&'a [u8]),
    Print(&'a Print),
}

impl Seen<'_> {
    fn holds(self, bytes: &[u8]) -> bool {
        match self {
            Self::Bytes(seen) => seen == bytes,
            Self::Print(seen) => *seen == Print::of(bytes),
        }
    }
}

/// Why a write did not happen. In each case the file keeps the bytes it held.
#[derive(Debug)]
pub enum Refusal {
    /// The file holds other bytes than the ones Splat read, or it is gone.
    Changed,
    /// A new file's path is taken.
    Exists,
    /// The file is there and cannot be read: its error.
    Unreadable(io::Error),
    /// The system refused: its error.
    Io(io::Error),
}

impl Refusal {
    /// The refusal in words that name `path`.
    pub fn words(&self, path: &Path) -> String {
        match self {
            Self::Changed | Self::Exists => format!(
                "{} changed on disk. No outside edit was replaced.",
                path.display()
            ),
            Self::Unreadable(error) | Self::Io(error) => format!("{}: {error}", path.display()),
        }
    }
}

/// What a conditional write did. Each arm asks for its own handling, so there is no plain `Ok`:
/// a caller that treats `Unsynced` as a refusal, or `NotRestored` as either, is wrong.
#[must_use]
#[derive(Debug)]
pub enum Written<T = ()> {
    /// The change is on disk and its folder is synced. `T`: what the write gives back (the
    /// bytes a remove took).
    Done(T),
    /// The change IS on disk (move the baseline, keep the Undo), but the folder sync failed, so
    /// a crash may still lose it: show the error.
    Unsynced(T, io::Error),
    /// Nothing changed: why.
    Refused(Refusal),
    /// An outside file could not go back where it was: it is kept at `kept`, and the path holds
    /// Splat's new bytes, nothing, or another outside file. Show both paths, and read the path
    /// again before the next write.
    NotRestored { kept: PathBuf, error: io::Error },
}

impl<T> Written<T> {
    /// The words for a refusal or a fault, naming `path`; `None` when the write is done and
    /// synced.
    pub fn words(&self, path: &Path) -> Option<String> {
        match self {
            Self::Done(_) => None,
            Self::Unsynced(_, error) => Some(unsynced_words(path, error)),
            Self::Refused(refusal) => Some(refusal.words(path)),
            Self::NotRestored { kept, error } => Some(not_restored_words(path, kept, error)),
        }
    }
}

/// The words for a write that is on disk but whose folder was not synced.
pub fn unsynced_words(path: &Path, error: &io::Error) -> String {
    format!(
        "{} was saved, but the system did not confirm it ({error}). Save again before you close Splat.",
        path.display()
    )
}

/// The words for an outside file that could not go back to `path`.
pub fn not_restored_words(path: &Path, kept: &Path, error: &io::Error) -> String {
    format!(
        "{} changed on disk while Splat wrote it, and the other file could not go back ({error}). It is kept at {}. Compare the two files.",
        path.display(),
        kept.display()
    )
}

/// Puts `after` at `path` (`None`: removes the file) only while the file holds `expected`
/// (`None`: no file is there), then syncs the folder. See the module's text for how.
pub fn write(path: &Path, expected: Option<&[u8]>, after: Option<&[u8]>) -> Written {
    match write_seen(path, expected.map(Seen::Bytes), after) {
        Written::Done(_) => Written::Done(()),
        Written::Unsynced(_, error) => Written::Unsynced((), error),
        Written::Refused(refusal) => Written::Refused(refusal),
        Written::NotRestored { kept, error } => Written::NotRestored { kept, error },
    }
}

/// Removes the file at `path` only while it holds the words `seen` was made from (the read that
/// drew a row), and gives back the exact bytes it removed (for an Undo). It never reads the
/// file to make its own baseline.
pub fn remove_seen(path: &Path, seen: &Print) -> Written<Vec<u8>> {
    match write_seen(path, Some(Seen::Print(seen)), None) {
        Written::Done(bytes) => Written::Done(bytes.unwrap_or_default()),
        Written::Unsynced(bytes, error) => Written::Unsynced(bytes.unwrap_or_default(), error),
        Written::Refused(refusal) => Written::Refused(refusal),
        Written::NotRestored { kept, error } => Written::NotRestored { kept, error },
    }
}

fn write_seen(
    path: &Path,
    expected: Option<Seen<'_>>,
    after: Option<&[u8]>,
) -> Written<Option<Vec<u8>>> {
    let pending = match holds(path, expected).and_then(|()| stage(path, expected, after)) {
        Ok(pending) => pending,
        Err(refusal) => return Written::Refused(refusal),
    };
    match commit(pending) {
        Committed::Done(bytes) => match parent(path).and_then(synced) {
            Ok(()) => Written::Done(bytes),
            Err(error) => Written::Unsynced(bytes, error),
        },
        Committed::Refused(refusal) => Written::Refused(refusal),
        Committed::NotRestored { kept, error } => Written::NotRestored { kept, error },
    }
}

/// What a batch did.
#[must_use]
#[derive(Debug)]
pub enum Applied {
    /// Every change is on disk, and each folder is synced.
    Done,
    /// Every change IS on disk, but a folder sync failed: move the baselines, show the words.
    Unsynced(String),
    /// Nothing changed: every write the batch made was rolled back. The words.
    Refused(String),
    /// A rollback did not finish, or an outside file could not go back: the words name each
    /// file. Read the files again before the next write.
    NeedsRepair(String),
}

impl Applied {
    /// `Ok(None)`: done. `Ok(Some(words))`: done, and these words show the folder sync's fault
    /// after the caller's own done-work (its baseline, its Undo). `Err(words)`: refused, or a
    /// repair is needed; the caller's baseline stays.
    pub fn done(self) -> Result<Option<String>, String> {
        match self {
            Self::Done => Ok(None),
            Self::Unsynced(words) => Ok(Some(words)),
            Self::Refused(words) | Self::NeedsRepair(words) => Err(words),
        }
    }
}

/// Writes every change, or none. A refusal rolls back only bytes this batch wrote, through the
/// same conditional write.
pub fn apply(changes: &[Change]) -> Applied {
    let mut paths = std::collections::BTreeSet::new();
    let mut staged = Vec::new();
    for change in changes {
        if !paths.insert(&change.path) {
            return Applied::Refused(format!(
                "{} occurs twice in this save.",
                change.path.display()
            ));
        }
        let before = change.before.as_deref().map(Seen::Bytes);
        // An early look: a file that already changed stops the batch before any write.
        match holds(&change.path, before)
            .and_then(|()| stage(&change.path, before, change.after.as_deref()))
        {
            Ok(pending) => staged.push(pending),
            Err(refusal) => return Applied::Refused(refusal.words(&change.path)),
        }
    }
    for (index, pending) in staged.into_iter().enumerate() {
        let path = &changes[index].path;
        let (mut errors, mut repair) = match commit(pending) {
            Committed::Done(_) => continue,
            Committed::Refused(refusal) => (vec![refusal.words(path)], false),
            Committed::NotRestored { kept, error } => {
                (vec![not_restored_words(path, &kept, &error)], true)
            }
        };
        for written in changes[..index].iter().rev() {
            let (expected, after) = (written.after.as_deref(), written.before.as_deref());
            let words = match stage(&written.path, expected.map(Seen::Bytes), after).map(commit) {
                Ok(Committed::Done(_)) => continue,
                Err(refusal) | Ok(Committed::Refused(refusal)) => refusal.words(&written.path),
                Ok(Committed::NotRestored { kept, error }) => {
                    not_restored_words(&written.path, &kept, &error)
                }
            };
            repair = true;
            errors.push(format!("Rollback needs repair: {words}"));
        }
        let words = errors.join(" ");
        return if repair {
            Applied::NeedsRepair(words)
        } else {
            Applied::Refused(words)
        };
    }
    let mut faults = Vec::new();
    for parent in changes
        .iter()
        .filter_map(|change| change.path.parent())
        .collect::<std::collections::BTreeSet<_>>()
    {
        if let Err(error) = synced(parent) {
            faults.push(unsynced_words(parent, &error));
        }
    }
    if faults.is_empty() {
        Applied::Done
    } else {
        Applied::Unsynced(faults.join(" "))
    }
}

/// Flush a directory entry after writing or moving a file.
pub fn sync_folder(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    fs::File::open(path).and_then(|file| file.sync_all())?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// The folder sync of this module's writes; a test can make it fail.
fn synced(folder: &Path) -> io::Result<()> {
    #[cfg(any(test, feature = "test-support"))]
    if FAILING_SYNC.with(std::cell::Cell::get) {
        return Err(io::Error::other("folder sync failed (test)"));
    }
    sync_folder(folder)
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static FAILING_SYNC: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Tests: from now on, on this thread, the folder sync of every conditional write fails (after
/// the change is on disk), until `false`.
#[cfg(any(test, feature = "test-support"))]
pub fn fail_folder_sync(fail: bool) {
    FAILING_SYNC.with(|cell| cell.set(fail));
}

fn parent(path: &Path) -> Result<&Path, io::Error> {
    path.parent()
        .ok_or_else(|| io::Error::other("Missing parent folder."))
}

/// A read that says whether `path` holds `expected` now. It only looks: the write's own check
/// is the one in `commit`.
fn holds(path: &Path, expected: Option<Seen<'_>>) -> Result<(), Refusal> {
    let current = match fs::read(path) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(Refusal::Unreadable(error)),
    };
    match (current, expected) {
        (None, None) => Ok(()),
        (Some(_), None) => Err(Refusal::Exists),
        (None, Some(_)) => Err(Refusal::Changed),
        (Some(current), Some(seen)) if seen.holds(&current) => Ok(()),
        (Some(_), Some(_)) => Err(Refusal::Changed),
    }
}

/// One write, ready: the new bytes whole on disk beside `path`, or `None` for a remove.
struct Pending<'a> {
    path: &'a Path,
    expected: Option<Seen<'a>>,
    staged: Option<(tempfile::NamedTempFile, &'a [u8])>,
}

fn stage<'a>(
    path: &'a Path,
    expected: Option<Seen<'a>>,
    after: Option<&'a [u8]>,
) -> Result<Pending<'a>, Refusal> {
    let staged = match after {
        Some(bytes) => {
            let parent = parent(path).map_err(Refusal::Io)?;
            if expected.is_none() {
                fs::create_dir_all(parent).map_err(Refusal::Io)?;
            }
            let mut temp = swap_name().tempfile_in(parent).map_err(Refusal::Io)?;
            temp.write_all(bytes)
                .and_then(|()| temp.as_file().sync_all())
                .map_err(Refusal::Io)?;
            Some((temp, bytes))
        }
        None => None,
    };
    Ok(Pending {
        path,
        expected,
        staged,
    })
}

/// The temporary names beside a file (`.<random>.splat-swap`): the staged new bytes, and after a
/// swap the file it displaced. Hidden, and short whatever the file's name, so a name near the
/// system's limit still has room.
fn swap_name() -> tempfile::Builder<'static, 'static> {
    let mut builder = tempfile::Builder::new();
    builder.prefix(".").suffix(".splat-swap");
    builder
}

/// What `commit` did, before the folder sync.
enum Committed {
    /// The change is on disk; for a replace or remove, the bytes it displaced.
    Done(Option<Vec<u8>>),
    Refused(Refusal),
    NotRestored {
        kept: PathBuf,
        error: io::Error,
    },
}

/// The one conditional file operation: every replace and every remove of this module (and its
/// rollbacks) ends here. It also hands the change to `changes`, with its bytes before and after,
/// when the file may hold other bytes than before: the change landed, or a restore did not
/// finish. A refusal leaves the file as it was, so it hands over nothing.
fn commit(pending: Pending<'_>) -> Committed {
    use crate::changes::{Change, Side, changed};
    let (path, creates) = (pending.path, pending.expected.is_none());
    let after = match &pending.staged {
        Some((_, bytes)) => Side::Bytes(*bytes),
        None => Side::Absent,
    };
    let committed = commit_once(pending);
    let before = match &committed {
        Committed::Done(Some(displaced)) => Some(Side::Bytes(displaced)),
        // A first creation; with no new bytes either, nothing was there and nothing was made.
        Committed::Done(None) if creates => matches!(after, Side::Bytes(_)).then_some(Side::Absent),
        Committed::Done(None) | Committed::NotRestored { .. } => Some(Side::Unknown),
        Committed::Refused(_) => None,
    };
    if let Some(before) = before {
        let after = match committed {
            Committed::NotRestored { .. } => Side::Unknown,
            _ => after,
        };
        changed(&Change {
            path,
            before,
            after,
        });
    }
    committed
}

fn commit_once(pending: Pending<'_>) -> Committed {
    let Pending {
        path,
        expected,
        staged,
    } = pending;
    let Some(expected) = expected else {
        // A first creation: nothing to displace. The no-clobber rename refuses a file that is
        // there, at the moment of the rename.
        return match staged {
            Some((temp, _)) => match temp.persist_noclobber(path) {
                Ok(_) => Committed::Done(None),
                Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
                    Committed::Refused(Refusal::Exists)
                }
                Err(error) => Committed::Refused(Refusal::Io(error.error)),
            },
            None => match holds(path, None) {
                Ok(()) => Committed::Done(None),
                Err(refusal) => Committed::Refused(refusal),
            },
        };
    };
    match swap::take(path, staged) {
        Taken::Displaced(displaced) => displaced.settle(expected),
        Taken::Gone => Committed::Refused(Refusal::Changed),
        Taken::Failed(error) => Committed::Refused(Refusal::Io(error)),
        Taken::Unsupported(staged) => compare_then_move(path, expected, staged),
    }
}

/// What the swap did.
enum Taken<'a> {
    /// The destination's file is aside: only its check ends the write.
    Displaced(Displaced<'a>),
    /// No file is at the destination: nothing was written.
    Gone,
    /// The system refused: nothing was written.
    Failed(io::Error),
    /// No swap here (another platform, or a file system without it): the staged bytes back.
    Unsupported(Option<(tempfile::NamedTempFile, &'a [u8])>),
}

/// The file a swap took off `path`, now under `aside`. Its only use is [`Displaced::settle`],
/// which compares it with what Splat read: so the outcome of a write exists only after the
/// check of the very file it displaced.
#[must_use]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
struct Displaced<'a> {
    path: &'a Path,
    aside: PathBuf,
    /// The new file a replace swapped in, and the bytes Splat wrote into it (a remove has none).
    ours: Option<(fs::File, &'a [u8])>,
}

/// The present compare-then-rename form, for a file system without the swap (the stated
/// limit in the module's text). A sync that lands between the compare and the rename loses its
/// words.
fn compare_then_move(
    path: &Path,
    expected: Seen<'_>,
    staged: Option<(tempfile::NamedTempFile, &[u8])>,
) -> Committed {
    let held = match fs::read(path) {
        Ok(held) if expected.holds(&held) => held,
        Ok(_) => return Committed::Refused(Refusal::Changed),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Committed::Refused(Refusal::Changed);
        }
        Err(error) => return Committed::Refused(Refusal::Unreadable(error)),
    };
    #[cfg(test)]
    tests::at(tests::Moment::BeforeMove, path);
    let moved = match staged {
        Some((temp, _)) => temp.persist(path).map(drop).map_err(|e| e.error),
        None => fs::remove_file(path),
    };
    match moved {
        Ok(()) => Committed::Done(Some(held)),
        Err(error) => Committed::Refused(Refusal::Io(error)),
    }
}

#[cfg(target_os = "linux")]
mod swap {
    use super::{Committed, Displaced, Refusal, Seen, Taken, swap_name};
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    use rustix::io::Errno;
    use std::{fs, io, os::unix::fs::MetadataExt, path::Path};

    /// Swaps the staged file in at `path` (a replace), or moves `path` aside (a remove; `staged`
    /// is `None`). The one place that decides between the swap and `compare_then_move`.
    pub(super) fn take<'a>(
        path: &'a Path,
        staged: Option<(tempfile::NamedTempFile, &'a [u8])>,
    ) -> Taken<'a> {
        #[cfg(test)]
        super::tests::at(super::tests::Moment::BeforeMove, path);
        match staged {
            Some((temp, written)) => {
                match renameat_with(CWD, temp.path(), CWD, path, RenameFlags::EXCHANGE) {
                    Ok(()) => {
                        let (ours, mut aside) = temp.into_parts();
                        // The temporary name now holds the displaced file: it must not go on
                        // drop.
                        aside.disable_cleanup(true);
                        Taken::Displaced(Displaced {
                            path,
                            aside: aside.to_path_buf(),
                            ours: Some((ours, written)),
                        })
                    }
                    Err(Errno::NOENT) => Taken::Gone,
                    Err(errno) if unsupported(errno) => Taken::Unsupported(Some((temp, written))),
                    Err(errno) => Taken::Failed(errno.into()),
                }
            }
            None => {
                let Some(parent) = path.parent() else {
                    return Taken::Failed(io::Error::other("Missing parent folder."));
                };
                let mut aside = swap_name();
                aside.disable_cleanup(true);
                match aside.make_in(parent, |aside| rename_noreplace(path, aside)) {
                    Ok(aside) => Taken::Displaced(Displaced {
                        path,
                        aside: aside.path().to_owned(),
                        ours: None,
                    }),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => Taken::Gone,
                    Err(error)
                        if error
                            .raw_os_error()
                            .map(Errno::from_raw_os_error)
                            .is_some_and(unsupported) =>
                    {
                        Taken::Unsupported(None)
                    }
                    Err(error) => Taken::Failed(error),
                }
            }
        }
    }

    fn unsupported(errno: Errno) -> bool {
        [Errno::INVAL, Errno::NOSYS, Errno::OPNOTSUPP].contains(&errno)
    }

    fn rename_noreplace(from: &Path, to: &Path) -> io::Result<()> {
        renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE).map_err(Into::into)
    }

    /// Whether the file at `at` is Splat's staged file: the identity of `ours` AND still the
    /// bytes Splat wrote into it. A file that is the same inode but was written in place holds
    /// someone's words, and is not Splat's to remove.
    fn is_ours(at: &Path, ours: &fs::File, written: &[u8]) -> bool {
        let identity = |meta: &fs::Metadata| (meta.dev(), meta.ino());
        let same = match (fs::symlink_metadata(at), ours.metadata()) {
            (Ok(there), Ok(ours)) => identity(&there) == identity(&ours),
            _ => false,
        };
        same && fs::read(at).is_ok_and(|held| held == written)
    }

    impl Displaced<'_> {
        /// Compares the displaced file with `expected`. A file that holds it goes, and the write
        /// is done. Other bytes go back to the destination, and the write is refused.
        pub(super) fn settle(self, expected: Seen<'_>) -> Committed {
            #[cfg(test)]
            super::tests::at(super::tests::Moment::Displaced, self.path);
            let refusal = match fs::read(&self.aside) {
                Ok(held) if expected.holds(&held) => {
                    // The write is done. The displaced file goes only now, after the compare
                    // said it holds what Splat read; a spare copy left by a failed removal holds
                    // those same words and loses nothing.
                    let _ = fs::remove_file(&self.aside);
                    return Committed::Done(Some(held));
                }
                Ok(_) => Refusal::Changed,
                Err(error) => Refusal::Unreadable(error),
            };
            match self.put_back() {
                Ok(()) => Committed::Refused(refusal),
                Err(not_restored) => not_restored,
            }
        }

        /// The displaced file back at `path`, over nothing but Splat's own new file.
        fn put_back(self) -> Result<(), Committed> {
            let Some((ours, written)) = &self.ours else {
                return self.restore();
            };
            match renameat_with(CWD, &self.aside, CWD, self.path, RenameFlags::EXCHANGE) {
                Ok(()) => {
                    // `aside` holds what was at `path`: Splat's file, or someone's words, which
                    // stay beside.
                    if is_ours(&self.aside, ours, written) {
                        let _ = fs::remove_file(&self.aside);
                        Ok(())
                    } else {
                        self.keep_beside()
                    }
                }
                // Something removed Splat's file at `path` in the meantime.
                Err(Errno::NOENT) => self.restore(),
                Err(errno) => Err(self.stranded(errno.into())),
            }
        }

        /// `aside` back at `path` with a no-clobber rename; a file that is there now stays.
        fn restore(self) -> Result<(), Committed> {
            match rename_noreplace(&self.aside, self.path) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => self.keep_beside(),
                Err(error) => Err(self.stranded(error)),
            }
        }

        /// Outside words that cannot go back to `path` stay beside it, under a name a person
        /// sees: `<name> (kept <random>).<extension>`, the name cut short when it would pass the
        /// system's limit.
        fn keep_beside(self) -> Result<(), Committed> {
            let (Some(parent), Some(stem)) = (self.path.parent(), self.path.file_stem()) else {
                return Err(self.stranded(io::Error::other("Missing parent folder.")));
            };
            let extension = self
                .path
                .extension()
                .map(|extension| format!(".{}", extension.to_string_lossy()))
                .unwrap_or_default();
            let stem = stem.to_string_lossy();
            let room = 240usize.saturating_sub(extension.len() + " (kept 000000)".len());
            let mut cut = stem.len().min(room);
            while !stem.is_char_boundary(cut) {
                cut -= 1;
            }
            let prefix = format!("{} (kept ", &stem[..cut]);
            let suffix = format!("){extension}");
            let mut kept = tempfile::Builder::new();
            kept.prefix(&prefix).suffix(&suffix).disable_cleanup(true);
            match kept.make_in(parent, |kept| rename_noreplace(&self.aside, kept)) {
                Ok(_) => Ok(()),
                Err(error) => Err(self.stranded(error)),
            }
        }

        /// The displaced file could not move again: it stays under `aside`.
        fn stranded(&self, error: io::Error) -> Committed {
            Committed::NotRestored {
                kept: self.aside.clone(),
                error,
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod swap {
    use super::{Committed, Displaced, Seen, Taken};
    use std::path::Path;

    /// No swap on this platform: the write compares, then renames (the stated limit).
    pub(super) fn take<'a>(
        _path: &'a Path,
        staged: Option<(tempfile::NamedTempFile, &'a [u8])>,
    ) -> Taken<'a> {
        Taken::Unsupported(staged)
    }

    impl Displaced<'_> {
        pub(super) fn settle(self, _expected: Seen<'_>) -> Committed {
            unreachable!("only the swap makes a displaced file")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// The moments a test can act at.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) enum Moment {
        /// A write is about to move a file it read: between the old compare and its rename
        /// (`compare_then_move`), and just before the swap (`swap::take`).
        BeforeMove,
        /// The swap is done and the displaced file is not checked yet (`Displaced::settle`).
        Displaced,
    }

    type Hook = Box<dyn FnMut(Moment, &Path)>;

    thread_local! {
        static HOOK: RefCell<Option<Hook>> = RefCell::new(None);
    }

    pub(super) fn at(moment: Moment, path: &Path) {
        HOOK.with(|hook| {
            if let Some(hook) = hook.borrow_mut().as_mut() {
                hook(moment, path);
            }
        });
    }

    /// Runs `body` with `hook` at each moment, on this thread.
    fn with_hook<T>(hook: impl FnMut(Moment, &Path) + 'static, body: impl FnOnce() -> T) -> T {
        HOOK.with(|cell| *cell.borrow_mut() = Some(Box::new(hook)));
        let result = body();
        HOOK.with(|cell| *cell.borrow_mut() = None);
        result
    }

    /// Writes `bytes` at `path` the way a sync tool does: whole, then a rename over the path.
    fn sync_installs(path: &Path, bytes: &str) {
        let temp = path.with_extension("sync-tmp");
        fs::write(&temp, bytes).unwrap();
        fs::rename(&temp, path).unwrap();
    }

    /// Writes `bytes` into the file at `path` the way an editor that saves in place does: the
    /// same file, truncated and written.
    fn edits_in_place(path: &Path, bytes: &str) {
        fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .create(true)
            .open(path)
            .and_then(|mut file| file.write_all(bytes.as_bytes()))
            .unwrap();
    }

    /// The names in `dir`, sorted.
    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    fn refused<T: std::fmt::Debug>(outcome: Written<T>) -> Refusal {
        match outcome {
            Written::Refused(refusal) => refusal,
            other => panic!("not refused: {other:?}"),
        }
    }

    fn done<T: std::fmt::Debug>(outcome: Written<T>) -> T {
        match outcome {
            Written::Done(value) => value,
            other => panic!("not done: {other:?}"),
        }
    }

    #[test]
    fn integrity_d26_a_second_file_conflict_rolls_back_the_first() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("one.md");
        let second = dir.path().join("two.md");
        fs::write(&first, "one").unwrap();
        fs::write(&second, "two").unwrap();
        let changes = [
            Change::text(first.clone(), Some("one"), Some("new one")),
            Change::text(second.clone(), Some("two"), Some("new two")),
        ];
        let target = second.clone();
        let mut done = false;
        let applied = with_hook(
            move |moment, path| {
                if moment == Moment::BeforeMove && path == target && !done {
                    done = true;
                    sync_installs(path, "DM's edit");
                }
            },
            || apply(&changes),
        );
        let Applied::Refused(error) = applied else {
            panic!("not refused: {applied:?}");
        };
        assert!(error.contains("two.md"));
        assert_eq!(fs::read_to_string(first).unwrap(), "one");
        assert_eq!(fs::read_to_string(second).unwrap(), "DM's edit");
        assert_eq!(names(dir.path()), ["one.md", "two.md"]);
    }

    /// #1007: a sync that installs a file at the moment Splat moves a file it read keeps its
    /// words. The write is refused, the sync's bytes stay at the path, and Splat's new bytes are
    /// not there. The same for a replace and a remove; no file is left beside.
    #[test]
    fn integrity_a_sync_between_the_check_and_the_move_keeps_its_words() {
        for after in [Some("Splat's words"), None] {
            let dir = tempfile::tempdir().unwrap();
            let note = dir.path().join("Note.md");
            fs::write(&note, "read").unwrap();
            let refusal = refused(with_hook(
                |moment, path| {
                    if moment == Moment::BeforeMove {
                        sync_installs(path, "synced words");
                    }
                },
                || write(&note, Some(b"read"), after.map(str::as_bytes)),
            ));
            assert!(
                matches!(refusal, Refusal::Changed),
                "{after:?}: {refusal:?}"
            );
            assert_eq!(
                fs::read_to_string(&note).unwrap(),
                "synced words",
                "{after:?}"
            );
            assert_eq!(names(dir.path()), ["Note.md"], "{after:?}");
        }
    }

    /// A second outside change that lands after the swap, before the displaced file goes back:
    /// both outside versions stay. The first goes back to the path; the later one stays beside
    /// it, under a name a person sees, and no hidden file is left. The later change is a sync
    /// (a new file at the path) or an editor that writes in place into the file at the path,
    /// which is then Splat's staged file: its identity alone does not make it Splat's (R2).
    #[cfg(target_os = "linux")]
    #[test]
    fn integrity_a_second_sync_after_the_swap_stays_beside() {
        type Later = fn(&Path, &str);
        let later: [(&str, Later); 2] = [("sync", sync_installs), ("in place", edits_in_place)];
        for (how, later) in later {
            for after in [Some("Splat's words"), None] {
                let case = format!("{how}, {after:?}");
                let dir = tempfile::tempdir().unwrap();
                let note = dir.path().join("Note.md");
                fs::write(&note, "read").unwrap();
                let refusal = refused(with_hook(
                    move |moment, path| match moment {
                        Moment::BeforeMove => sync_installs(path, "synced words"),
                        Moment::Displaced => later(path, "later words"),
                    },
                    || write(&note, Some(b"read"), after.map(str::as_bytes)),
                ));
                assert!(matches!(refusal, Refusal::Changed), "{case}: {refusal:?}");
                let names = names(dir.path());
                assert_eq!(names.len(), 2, "{case}: {names:?}");
                let kept = dir.path().join(&names[0]);
                assert!(
                    names[0].starts_with("Note (kept ") && names[0].ends_with(").md"),
                    "{case}: {names:?}"
                );
                assert_eq!(names[1], "Note.md");
                let mut words = [
                    fs::read_to_string(&note).unwrap(),
                    fs::read_to_string(kept).unwrap(),
                ];
                words.sort();
                assert_eq!(words, ["later words", "synced words"], "{case}");
            }
        }
    }

    /// Without an outside change, a replace and a remove go through, and leave no file beside;
    /// a name near the system's limit (250 bytes) too (R5). A remove by a row's print checks the
    /// file the row was drawn from and gives back the bytes it removed; a file that changed
    /// since the row was drawn stays (R1). A folder sync that fails after the change reports the
    /// change as on disk, never as a refusal (R3).
    #[test]
    fn a_write_replaces_and_removes_a_file_that_holds_the_bytes_read() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["Note.md".to_owned(), format!("{}.md", "n".repeat(247))] {
            let note = dir.path().join(&name);
            done(write(&note, None, Some(b"first")));
            assert!(matches!(
                refused(write(&note, None, Some(b"again"))),
                Refusal::Exists
            ));
            done(write(&note, Some(b"first"), Some(b"second")));
            assert_eq!(fs::read_to_string(&note).unwrap(), "second");
            assert_eq!(names(dir.path()), std::slice::from_ref(&name));
            done(write(&note, Some(b"second"), None));
            assert!(names(dir.path()).is_empty());
            assert!(matches!(
                refused(write(&note, Some(b"second"), None)),
                Refusal::Changed
            ));
        }

        let run = dir.path().join("run.json");
        fs::write(&run, "A\r\n").unwrap();
        let row = Print::of(b"A\r\n");
        fs::write(&run, "B\n").unwrap();
        assert!(matches!(refused(remove_seen(&run, &row)), Refusal::Changed));
        assert_eq!(fs::read_to_string(&run).unwrap(), "B\n", "B stays");
        // Line endings are not words: the row's print still holds after a change of them.
        fs::write(&run, "A\n").unwrap();
        assert_eq!(done(remove_seen(&run, &row)), b"A\n");
        assert!(names(dir.path()).is_empty());

        fail_folder_sync(true);
        let outcome = write(&run, None, Some(b"new"));
        fail_folder_sync(false);
        assert!(matches!(outcome, Written::Unsynced((), _)), "{outcome:?}");
        assert_eq!(
            fs::read_to_string(&run).unwrap(),
            "new",
            "the change is on disk"
        );
    }
}
