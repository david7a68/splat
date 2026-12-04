//! The one way Splat replaces or removes a file it read: [`write`] for one file, [`apply`] for
//! several. Every caller gives the bytes it read (`None`: no file), and only this module checks
//! them, at the one moment that counts.
//!
//! **How a write keeps outside words (Linux).** The new bytes go whole into a temporary file
//! beside the destination. A replace then swaps that file in (`renameat2(RENAME_EXCHANGE)`), so
//! the file it displaced is in Splat's hands under the temporary name. A remove first moves the
//! file aside under a new name in the same folder (a no-clobber rename). Only then is the
//! displaced file compared with the bytes Splat read: the same bytes go; other bytes (a sync or
//! an editor saved in between) go back to the destination, and the write reports
//! [`Refusal::Changed`]. A [`Displaced`] value is the only way to an outcome, and only the swap
//! makes one, so no path compares and then renames over a file it did not check. A first creation
//! needs no swap: its no-clobber rename refuses a file that is there.
//!
//! **What a kill leaves.** Every file is written whole (a temporary file, then a rename), so no
//! file is damaged. A kill between the swap and the check leaves Splat's new bytes at the
//! destination and the displaced file beside it, under `.<file name>.<random>.splat-swap`: if it
//! held outside words, they are still on disk there. A kill during a remove leaves the file under
//! that name and no file at the destination. Several files after a kill are not whole together
//! (`AGENTS.md` does not ask for it).
//!
//! **The stated limit.** The swap needs Linux and a file system that knows `RENAME_EXCHANGE` and
//! `RENAME_NOREPLACE`. Elsewhere, and on a file system that refuses them (`EINVAL`, `ENOSYS`,
//! `EOPNOTSUPP`: some network and FUSE mounts), the write compares and then renames by path
//! (`compare_then_move`). A sync that lands in the microseconds between the two loses its words
//! there. That decision is made in one place, `swap::take`.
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

/// Puts `after` at `path` (`None`: removes the file) only while the file holds `expected`
/// (`None`: no file is there), then syncs the folder. See the module's text for how.
pub fn write(path: &Path, expected: Option<&[u8]>, after: Option<&[u8]>) -> Result<(), Refusal> {
    holds(path, expected)?;
    commit(stage(path, expected, after)?)?;
    sync_folder(parent(path)?).map_err(Refusal::Io)
}

/// Writes every change, or none. A refusal rolls back only bytes this batch wrote, through the
/// same conditional write.
pub fn apply(changes: &[Change]) -> Result<(), String> {
    let mut paths = std::collections::BTreeSet::new();
    let mut staged = Vec::new();
    for change in changes {
        if !paths.insert(&change.path) {
            return Err(format!(
                "{} occurs twice in this save.",
                change.path.display()
            ));
        }
        let words = |refusal: Refusal| refusal.words(&change.path);
        // An early look: a file that already changed stops the batch before any write.
        holds(&change.path, change.before.as_deref()).map_err(words)?;
        staged.push(
            stage(
                &change.path,
                change.before.as_deref(),
                change.after.as_deref(),
            )
            .map_err(words)?,
        );
    }
    for (index, pending) in staged.into_iter().enumerate() {
        if let Err(refusal) = commit(pending) {
            let mut errors = vec![refusal.words(&changes[index].path)];
            for written in changes[..index].iter().rev() {
                let (expected, after) = (written.after.as_deref(), written.before.as_deref());
                if let Err(refusal) = stage(&written.path, expected, after).and_then(commit) {
                    errors.push(format!(
                        "Rollback needs repair: {}",
                        refusal.words(&written.path)
                    ));
                }
            }
            return Err(errors.join(" "));
        }
    }
    for parent in changes
        .iter()
        .filter_map(|change| change.path.parent())
        .collect::<std::collections::BTreeSet<_>>()
    {
        sync_folder(parent).map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// Flush a directory entry after writing or moving a file.
pub fn sync_folder(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    fs::File::open(path).and_then(|file| file.sync_all())?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn parent(path: &Path) -> Result<&Path, Refusal> {
    path.parent()
        .ok_or_else(|| Refusal::Io(io::Error::other("Missing parent folder.")))
}

/// A read that says whether `path` holds `expected` now. It only looks: the write's own check
/// is the one in `commit`.
fn holds(path: &Path, expected: Option<&[u8]>) -> Result<(), Refusal> {
    let current = match fs::read(path) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(Refusal::Unreadable(error)),
    };
    match (current.as_deref(), expected) {
        (a, b) if a == b => Ok(()),
        (Some(_), None) => Err(Refusal::Exists),
        _ => Err(Refusal::Changed),
    }
}

/// One write, ready: the new bytes whole on disk beside `path`, or `None` for a remove.
struct Pending<'a> {
    path: &'a Path,
    expected: Option<&'a [u8]>,
    staged: Option<tempfile::NamedTempFile>,
}

fn stage<'a>(
    path: &'a Path,
    expected: Option<&'a [u8]>,
    after: Option<&[u8]>,
) -> Result<Pending<'a>, Refusal> {
    let staged = match after {
        Some(bytes) => {
            let parent = parent(path)?;
            if expected.is_none() {
                fs::create_dir_all(parent).map_err(Refusal::Io)?;
            }
            let mut temp = tempfile::Builder::new()
                .prefix(&swap_prefix(path))
                .suffix(SWAP_SUFFIX)
                .tempfile_in(parent)
                .map_err(Refusal::Io)?;
            temp.write_all(bytes)
                .and_then(|()| temp.as_file().sync_all())
                .map_err(Refusal::Io)?;
            Some(temp)
        }
        None => None,
    };
    Ok(Pending {
        path,
        expected,
        staged,
    })
}

/// The temporary names beside `path` (`.<file name>.<random>.splat-swap`): the staged new
/// bytes, and after a swap the file it displaced. Hidden, and named after the file, so a person
/// who looks after a kill finds it.
fn swap_prefix(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    format!(".{name}.")
}

const SWAP_SUFFIX: &str = ".splat-swap";

/// The one conditional file operation: every replace and every remove of [`write`] and
/// [`apply`] (and their rollbacks) ends here.
fn commit(pending: Pending<'_>) -> Result<(), Refusal> {
    let Pending {
        path,
        expected,
        staged,
    } = pending;
    let Some(expected) = expected else {
        // A first creation: nothing to displace. The no-clobber rename refuses a file that is
        // there, at the moment of the rename.
        return match staged {
            Some(temp) => {
                temp.persist_noclobber(path)
                    .map(drop)
                    .map_err(|error| match error.error.kind() {
                        io::ErrorKind::AlreadyExists => Refusal::Exists,
                        _ => Refusal::Io(error.error),
                    })
            }
            None => holds(path, None),
        };
    };
    match swap::take(path, staged) {
        Taken::Displaced(displaced) => displaced.settle(expected),
        Taken::Gone => Err(Refusal::Changed),
        Taken::Failed(error) => Err(Refusal::Io(error)),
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
    Unsupported(Option<tempfile::NamedTempFile>),
}

/// The file a swap took off `path`, now under `aside`. Its only use is [`Displaced::settle`],
/// which compares it with the bytes Splat read: so the outcome of a write exists only after the
/// check of the very file it displaced.
#[must_use]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
struct Displaced<'a> {
    path: &'a Path,
    aside: PathBuf,
    /// The new file a replace swapped in (a remove has none). A swap back can tell it from a
    /// later outside file at `path` by its identity, not its bytes.
    ours: Option<fs::File>,
}

/// The present compare-then-rename form, for a file system without the swap (the stated
/// limit in the module's text). A sync that lands between the compare and the rename loses its
/// words.
fn compare_then_move(
    path: &Path,
    expected: &[u8],
    staged: Option<tempfile::NamedTempFile>,
) -> Result<(), Refusal> {
    holds(path, Some(expected))?;
    #[cfg(test)]
    tests::at(tests::Moment::BeforeMove, path);
    match staged {
        Some(temp) => temp
            .persist(path)
            .map(drop)
            .map_err(|e| Refusal::Io(e.error)),
        None => fs::remove_file(path).map_err(Refusal::Io),
    }
}

#[cfg(target_os = "linux")]
mod swap {
    use super::{Displaced, Refusal, SWAP_SUFFIX, Taken, swap_prefix};
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    use rustix::io::Errno;
    use std::{fs, io, os::unix::fs::MetadataExt, path::Path};

    /// Swaps the staged file in at `path` (a replace), or moves `path` aside (a remove; `staged`
    /// is `None`). The one place that decides between the swap and `compare_then_move`.
    pub(super) fn take(path: &Path, staged: Option<tempfile::NamedTempFile>) -> Taken<'_> {
        #[cfg(test)]
        super::tests::at(super::tests::Moment::BeforeMove, path);
        match staged {
            Some(temp) => match renameat_with(CWD, temp.path(), CWD, path, RenameFlags::EXCHANGE) {
                Ok(()) => {
                    let (ours, mut aside) = temp.into_parts();
                    // The temporary name now holds the displaced file: it must not go on drop.
                    aside.disable_cleanup(true);
                    Taken::Displaced(Displaced {
                        path,
                        aside: aside.to_path_buf(),
                        ours: Some(ours),
                    })
                }
                Err(Errno::NOENT) => Taken::Gone,
                Err(errno) if unsupported(errno) => Taken::Unsupported(Some(temp)),
                Err(errno) => Taken::Failed(errno.into()),
            },
            None => {
                let Some(parent) = path.parent() else {
                    return Taken::Failed(io::Error::other("Missing parent folder."));
                };
                let prefix = swap_prefix(path);
                let mut aside = tempfile::Builder::new();
                aside
                    .prefix(&prefix)
                    .suffix(SWAP_SUFFIX)
                    .disable_cleanup(true);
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

    impl Displaced<'_> {
        /// Compares the displaced file with `expected`. The same bytes go, and the write is
        /// done. Other bytes go back to the destination, and the write is refused.
        pub(super) fn settle(self, expected: &[u8]) -> Result<(), Refusal> {
            #[cfg(test)]
            super::tests::at(super::tests::Moment::Displaced, self.path);
            let refusal = match fs::read(&self.aside) {
                Ok(held) if held == expected => {
                    // The write is done. A spare copy of the read bytes left here loses nothing.
                    let _ = fs::remove_file(&self.aside);
                    return Ok(());
                }
                Ok(_) => Refusal::Changed,
                Err(error) => Refusal::Unreadable(error),
            };
            self.put_back()?;
            Err(refusal)
        }

        /// The displaced file back at `path`, over nothing but Splat's own new file.
        fn put_back(self) -> Result<(), Refusal> {
            let Some(ours) = &self.ours else {
                return self.restore();
            };
            match renameat_with(CWD, &self.aside, CWD, self.path, RenameFlags::EXCHANGE) {
                Ok(()) => {
                    // `aside` holds what was at `path`: Splat's file, or a still later outside
                    // file, which stays beside.
                    let mine = |meta: fs::Metadata| {
                        ours.metadata()
                            .is_ok_and(|ours| (ours.dev(), ours.ino()) == (meta.dev(), meta.ino()))
                    };
                    if fs::symlink_metadata(&self.aside).is_ok_and(mine) {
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
        fn restore(self) -> Result<(), Refusal> {
            match rename_noreplace(&self.aside, self.path) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => self.keep_beside(),
                Err(error) => Err(self.stranded(error)),
            }
        }

        /// Outside words that cannot go back to `path` stay beside it, under a name a person
        /// sees: `<name> (kept <random>).<extension>`.
        fn keep_beside(self) -> Result<(), Refusal> {
            let (Some(parent), Some(stem)) = (self.path.parent(), self.path.file_stem()) else {
                return Err(self.stranded(io::Error::other("Missing parent folder.")));
            };
            let extension = self
                .path
                .extension()
                .map(|extension| format!(".{}", extension.to_string_lossy()))
                .unwrap_or_default();
            let prefix = format!("{} (kept ", stem.to_string_lossy());
            let suffix = format!("){extension}");
            let mut kept = tempfile::Builder::new();
            kept.prefix(&prefix).suffix(&suffix).disable_cleanup(true);
            match kept.make_in(parent, |kept| rename_noreplace(&self.aside, kept)) {
                Ok(_) => Ok(()),
                Err(error) => Err(self.stranded(error)),
            }
        }

        /// The displaced file could not move again: it stays under `aside`, and the words say
        /// where.
        fn stranded(&self, error: io::Error) -> Refusal {
            Refusal::Io(io::Error::other(format!(
                "{error}. The file that was there is kept at {}.",
                self.aside.display()
            )))
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod swap {
    use super::{Displaced, Refusal, Taken};
    use std::path::Path;

    /// No swap on this platform: the write compares, then renames (the stated limit).
    pub(super) fn take(_path: &Path, staged: Option<tempfile::NamedTempFile>) -> Taken<'_> {
        Taken::Unsupported(staged)
    }

    impl Displaced<'_> {
        pub(super) fn settle(self, _expected: &[u8]) -> Result<(), Refusal> {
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

    /// The names in `dir`, sorted.
    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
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
        let error = with_hook(
            move |moment, path| {
                if moment == Moment::BeforeMove && path == target && !done {
                    done = true;
                    sync_installs(path, "DM's edit");
                }
            },
            || apply(&changes),
        )
        .unwrap_err();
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
            let refusal = with_hook(
                |moment, path| {
                    if moment == Moment::BeforeMove {
                        sync_installs(path, "synced words");
                    }
                },
                || write(&note, Some(b"read"), after.map(str::as_bytes)),
            )
            .unwrap_err();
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

    /// A second outside file that lands after the swap, before the displaced file goes back:
    /// both outside files stay. The first goes back to the path; the later one stays beside it,
    /// under a name a person sees, and no hidden file is left.
    #[cfg(target_os = "linux")]
    #[test]
    fn integrity_a_second_sync_after_the_swap_stays_beside() {
        for after in [Some("Splat's words"), None] {
            let dir = tempfile::tempdir().unwrap();
            let note = dir.path().join("Note.md");
            fs::write(&note, "read").unwrap();
            let refusal = with_hook(
                |moment, path| match moment {
                    Moment::BeforeMove => sync_installs(path, "synced words"),
                    Moment::Displaced => sync_installs(path, "later words"),
                },
                || write(&note, Some(b"read"), after.map(str::as_bytes)),
            )
            .unwrap_err();
            assert!(
                matches!(refusal, Refusal::Changed),
                "{after:?}: {refusal:?}"
            );
            let names = names(dir.path());
            assert_eq!(names.len(), 2, "{after:?}: {names:?}");
            let kept = dir.path().join(&names[0]);
            assert!(
                names[0].starts_with("Note (kept ") && names[0].ends_with(").md"),
                "{names:?}"
            );
            assert_eq!(names[1], "Note.md");
            let mut words = [
                fs::read_to_string(&note).unwrap(),
                fs::read_to_string(kept).unwrap(),
            ];
            words.sort();
            assert_eq!(words, ["later words", "synced words"], "{after:?}");
        }
    }

    /// Without an outside change, a replace and a remove go through, and leave no file beside.
    #[test]
    fn a_write_replaces_and_removes_a_file_that_holds_the_bytes_read() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("Note.md");
        write(&note, None, Some(b"first")).unwrap();
        assert!(matches!(
            write(&note, None, Some(b"again")),
            Err(Refusal::Exists)
        ));
        write(&note, Some(b"first"), Some(b"second")).unwrap();
        assert_eq!(fs::read_to_string(&note).unwrap(), "second");
        assert_eq!(names(dir.path()), ["Note.md"]);
        write(&note, Some(b"second"), None).unwrap();
        assert!(names(dir.path()).is_empty());
        assert!(matches!(
            write(&note, Some(b"second"), None),
            Err(Refusal::Changed)
        ));
    }
}
