//! The one way Splat replaces or removes a file it read: [`write`] for one file, [`remove_read`]
//! and [`remove_seen`] (with the bytes for an Undo, in a [`Removed`]) and [`replace_seen`] for a
//! file a list or a dialog showed,
//! [`apply`] for several, and [`discard_seen`] and [`discard_identified`] for a file of the DM's
//! that no Undo can put back: it goes to the system Trash, or, after the DM agreed, nowhere
//! ([`trash::Bin`]). Every caller gives what it read
//! (the bytes, the [`Print`] of the bytes a row or a dialog was drawn from, or a large file's
//! [`Identity`]; `None`: no file), and only this module checks it, at the one moment that counts.
//!
//! **Every other change to a file in a campaign folder is here too.** A new file that never
//! replaces one ([`create`]), a move or a second name that never replaces one ([`move_new`],
//! [`link_new`]), a WAV header's lengths written in place through the handle that measured the
//! file ([`wav`]), and the short list of files that hold no words of a person ([`owned`]). Clippy
//! bans the raw calls
//! (`std::fs::write`, `remove_file`, `rename`, `tempfile`'s `persist` and their like) everywhere
//! else (`clippy.toml`); a function that writes outside a campaign folder (the config and cache
//! folders, a test's fixtures) allows the ban with its reason.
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
use crate::changes::Side;
use sha2::{Digest, Sha256};
pub use splat_content::file_fault::{Act, Failed};
use splat_content::file_fault::{FileFault, cause, shown, system_said};
pub mod owned;
pub mod trash;
pub mod wav;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change<B = Option<Vec<u8>>, A = Option<Vec<u8>>> {
    pub path: PathBuf,
    pub before: B,
    pub after: A,
}

/// A whole file or its absence. Text edits keep their string type through Undo.
pub trait FileBytes: sealed::Side + Clone {
    fn bytes(&self) -> Option<&[u8]>;
}

mod sealed {
    pub trait Side {}
    impl Side for Option<Vec<u8>> {}
    impl Side for Option<&[u8]> {}
    impl Side for Option<String> {}
    impl Side for String {}
}

impl FileBytes for Option<&[u8]> {
    fn bytes(&self) -> Option<&[u8]> {
        *self
    }
}

impl FileBytes for Option<Vec<u8>> {
    fn bytes(&self) -> Option<&[u8]> {
        self.as_deref()
    }
}

impl FileBytes for String {
    fn bytes(&self) -> Option<&[u8]> {
        Some(self.as_bytes())
    }
}

impl FileBytes for Option<String> {
    fn bytes(&self) -> Option<&[u8]> {
        self.as_deref().map(str::as_bytes)
    }
}

impl<B: FileBytes, A: FileBytes> Change<B, A> {
    fn inverse(&self) -> Change<Option<&[u8]>, Option<&[u8]>> {
        Change {
            path: self.path.clone(),
            before: self.after.bytes(),
            after: self.before.bytes(),
        }
    }
}

/// A reload can prove a change even when another file could not be read.
pub enum FileState<'a> {
    Holds,
    Changed(&'a Path, Refusal),
    Unknown(&'a Path, Refusal),
}

impl<'a> FileState<'a> {
    /// One file of a result, or its expected absence. Keep the reason for the press.
    pub fn read(path: &'a Path, expected: Option<&[u8]>) -> Self {
        match holds(path, expected.map(Seen::Bytes)) {
            Ok(()) => Self::Holds,
            Err(reason @ Refusal::Unreadable(_)) if !reason.missing() => {
                Self::Unknown(path, reason)
            }
            Err(reason) => Self::Changed(path, reason),
        }
    }

    /// Only a confirmed change ends a result. Undo checks the files again.
    pub fn changed_file(self) -> Option<&'a Path> {
        match self {
            Self::Holds | Self::Unknown(..) => None,
            Self::Changed(path, _) => Some(path),
        }
    }

    /// An action that depends on the bytes must wait for a successful read.
    pub fn verify(self, action: Action<'_>) -> Result<(), String> {
        match self {
            Self::Holds => Ok(()),
            Self::Changed(path, reason) | Self::Unknown(path, reason) => {
                Err(reason.explain(path, action))
            }
        }
    }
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

/// The length and SHA-256 of a file's exact bytes. For an attachment, a move or an Undo,
/// a byte-order mark or a line ending is a change too.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BytesPrint {
    len: u64,
    digest: [u8; 32],
}

impl BytesPrint {
    /// The print of exactly `bytes`.
    pub fn of(bytes: &[u8]) -> Self {
        Self {
            len: bytes.len() as u64,
            digest: Sha256::digest(bytes).into(),
        }
    }
}

/// What Splat saw of a large file (a recording) without reading its bytes: the file's identity
/// on the file system (its device and inode: a rename keeps them, and a file that a sync puts at
/// the path is a new inode), its length and its times. One `stat`, whatever the file's size.
/// Unix's change time catches an in-place write even when a sync puts the modification time back.
/// The move itself changes that time, so only the check before the move can use it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    len: u64,
    modified: Option<std::time::SystemTime>,
    /// Device and inode; elsewhere than on Unix, length and time only.
    node: Option<(u64, u64)>,
    #[cfg(unix)]
    changed: (i64, i64),
}

impl Identity {
    /// The identity of the file at `path` now (a symbolic link itself, not its target).
    pub fn of(path: &Path) -> io::Result<Self> {
        let meta = fs::symlink_metadata(path)?;
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        #[cfg(unix)]
        let node = Some((meta.dev(), meta.ino()));
        #[cfg(not(unix))]
        let node = None;
        Ok(Self {
            len: meta.len(),
            modified: meta.modified().ok(),
            node,
            #[cfg(unix)]
            changed: (meta.ctime(), meta.ctime_nsec()),
        })
    }
}

/// What Splat read of a file: its exact bytes, a row's print of them, or a large file's identity.
#[derive(Clone, Copy)]
enum Seen<'a> {
    Bytes(&'a [u8]),
    Print(&'a Print),
    BytesPrint(&'a BytesPrint),
    Identity(&'a Identity),
}

/// What a check of a file on disk found.
enum Found {
    /// The file holds what Splat saw: the bytes it holds (none for an identity or absence).
    Holds(Option<Vec<u8>>),
    /// The file holds something else.
    Other,
}

fn same_bytes(expected: &[u8], held: &[u8]) -> bool {
    expected == held
}

impl Seen<'_> {
    /// The file Splat moved aside has a new change time. Its inode, length and modification
    /// time must still match. Every check at the original name compares all the fields.
    #[cfg(target_os = "linux")]
    fn displaced(self, at: &Path) -> io::Result<Found> {
        if let Self::Identity(seen) = self {
            let moved = Identity::of(at)?;
            return Ok(
                if (Identity {
                    changed: seen.changed,
                    ..moved
                }) == *seen
                {
                    Found::Holds(None)
                } else {
                    Found::Other
                },
            );
        }
        self.found(at)
    }

    /// Whether the file at `at` holds what Splat saw. A large file's identity is checked with one
    /// `stat`; the others read the file.
    fn found(self, at: &Path) -> io::Result<Found> {
        let held = match self {
            Self::Identity(seen) => {
                return Ok(if Identity::of(at)? == *seen {
                    Found::Holds(None)
                } else {
                    Found::Other
                });
            }
            Self::Bytes(_) | Self::Print(_) | Self::BytesPrint(_) => fs::read(at)?,
        };
        let holds = match self {
            Self::Bytes(seen) => same_bytes(seen, &held),
            Self::Print(seen) => *seen == Print::of(&held),
            Self::BytesPrint(seen) => *seen == BytesPrint::of(&held),
            Self::Identity(_) => false,
        };
        Ok(if holds {
            Found::Holds(Some(held))
        } else {
            Found::Other
        })
    }
}

/// Why a write did not happen. In each case the file keeps the bytes it held.
#[derive(Debug)]
pub enum Refusal {
    /// The file holds other bytes than the ones Splat read, or it is gone.
    Changed,
    /// A new file's path is taken.
    Exists,
    /// The read failed. A batch or Undo also keeps NotFound here.
    Unreadable(io::Error),
    /// The system refused: its error, with the act that failed (save, delete, make the
    /// folder), set where the call failed.
    Io(Failed),
}

/// What the DM was doing when the guard refused. A caller supplies names, never a sentence.
#[derive(Clone, Copy, Debug)]
pub enum Action<'a> {
    Write,
    Edit(&'a str),
    Manifest(&'a str),
    Entry,
    CopyInto(&'a Path),
    UndoLink { root: &'a Path, link: &'a Path },
    UpdateLinks,
    SeparateSession,
    RestoreSession,
    RestoreEntry,
    RestoreTemplate(&'a str),
    RestoreTrash,
    Delete(&'a str),
    RemoveNote,
    DeleteRun,
    UndoCreation,
    ChooseCopy,
    RemoveEncounter(&'a str),
    RemoveNoteNamed(&'a str),
    RemoveImage(&'a str),
    CreateNote(&'a str),
    Rename,
    Move,
    Process,
    KeepEdit,
}

pub const ENTRY_CHANGED: &str = "This entry changed on disk.";

/// A save row already names its note. Give the cause and recovery once.
pub fn not_saved_because(fault: &FileFault) -> String {
    format!("Not saved. {}. {}", fault.cause(), fault.recovery())
}

pub fn not_created_because(fault: &FileFault) -> String {
    format!("Not created. {}. {}", fault.cause(), fault.recovery())
}

impl Refusal {
    pub fn words(&self, path: &Path) -> String {
        self.explain(path, Action::Write)
    }

    /// Preserve the failed operation and recovery. Only a conflict needs the action’s
    /// own next step. A missing input to a batch is a read fault, even on Undo.
    pub fn explain(&self, file: &Path, action: Action<'_>) -> String {
        use Action::*;
        let path = match action {
            Edit(name) | Manifest(name) | CreateNote(name) => Path::new(name),
            CopyInto(root) | UndoLink { root, .. } => file.strip_prefix(root).unwrap_or(file),
            _ => file,
        };
        let name = shown(path);
        if let Some(fault) = self.fault(path) {
            return match action {
                RestoreTrash => format!("Not put back. {}", fault.message()),
                Delete(_) => format!("Not deleted. {}", fault.message()),
                RestoreTemplate(_) => not_created_because(&fault),
                SeparateSession | RestoreSession if matches!(self, Self::Io(_)) => {
                    not_saved_because(&fault)
                }
                Rename => format!("{} Nothing was renamed.", fault.headline()),
                _ => fault.message(),
            };
        }
        if matches!(self, Self::Exists) {
            return match action {
                Entry | CopyInto(_) => {
                    "A note with this name already exists. Choose another name.".into()
                }
                RestoreEntry => format!(
                    "{} is taken by another file now. Nothing was undone.",
                    path.display()
                ),
                RestoreTemplate(title) => format!("A template named “{title}” already exists."),
                RestoreTrash => format!(
                    "Not put back. A file named “{name}” is in its place now. Look at it first."
                ),
                Rename => format!("{name} already exists. Nothing was renamed."),
                KeepEdit => format!(
                    "{name} is there already, so Splat kept it. Process again to replace it."
                ),
                Process => format!("{name} already exists. Processing stopped and kept your edit."),
                _ => FileFault::write(path, &io::ErrorKind::AlreadyExists.into()).message(),
            };
        }
        match action {
            Edit(_) => format!("{name} changed on disk. Reload before trying again."),
            Manifest(_) => format!("{name} changed on disk. Reload before undoing."),
            UndoLink { link, .. } if file != link => {
                "The copy changed on disk. Keep it, and change the link in Markdown.".into()
            }
            Entry | CopyInto(_) | UndoLink { .. } => ENTRY_CHANGED.into(),
            UpdateLinks => {
                "It changed on disk since Splat read it, so its links stay as they are.".into()
            }
            SeparateSession => "This session changed on disk. Reload before trying again.".into(),
            RestoreSession => "This session changed on disk. Undo did not replace it.".into(),
            RestoreTrash => format!(
                "Not put back. “{name}” is no longer in the Trash as Splat left it. Look for it in the Trash."
            ),
            Delete(title) => {
                format!("Not deleted. “{title}” changed on disk. Look at it again, then delete it.")
            }
            RemoveNote => "The note changed on disk. Nothing was removed.".into(),
            DeleteRun => "The saved run changed on disk. Nothing was deleted.".into(),
            ChooseCopy => format!("{} changed since the copy was saved.", path.display()),
            UndoCreation => format!("{name} changed since it was made. Nothing was undone."),
            RemoveEncounter(title) => {
                format!("{title} changed since it was made. Nothing was removed.")
            }
            RemoveNoteNamed(title) => {
                format!("“{title}” changed or moved since Splat made it, so it stays.")
            }
            RemoveImage(title) => {
                format!("“{title}” changed or moved since Splat saved it, so it stays.")
            }
            Rename => format!("{name} changed on disk. Nothing was renamed."),
            Move => format!(
                "{} changed during the move and stays in the old folder.",
                path.display()
            ),
            Process => format!("{name} changed on disk. Processing stopped and kept your edit."),
            KeepEdit => format!(
                "{name} changed on disk, so Splat kept your edit. Process again to replace it."
            ),
            Write | RestoreEntry | RestoreTemplate(_) | CreateNote(_) => {
                format!("{name} changed on disk. No outside edit was replaced.")
            }
        }
    }

    /// A single write may have unsaved words. Ask the editor to resolve a missing
    /// baseline as a conflict. Batches and Undo have no new words and report the read.
    fn single(self) -> Self {
        if self.missing() { Self::Changed } else { self }
    }

    /// A failed read proved the expected file was absent.
    pub fn missing(&self) -> bool {
        matches!(self, Self::Unreadable(error) if error.kind() == io::ErrorKind::NotFound)
    }

    /// The system's fault, with the act that failed; `None` for a changed or taken file.
    pub fn fault(&self, path: impl AsRef<Path>) -> Option<FileFault> {
        match self {
            Self::Changed | Self::Exists => None,
            Self::Unreadable(error) => Some(FileFault::read(path, error)),
            Self::Io(failed) => Some(failed.fault(path)),
        }
    }

    /// The system's error, when the system refused.
    pub fn error(&self) -> Option<&io::Error> {
        match self {
            Self::Changed | Self::Exists => None,
            Self::Unreadable(error) | Self::Io(Failed { error, .. }) => Some(error),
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
    /// Change the returned value of a completed write, including one whose folder sync failed.
    fn map<U>(self, change: impl FnOnce(T) -> U) -> Written<U> {
        match self {
            Self::Done(value) => Written::Done(change(value)),
            Self::Unsynced(value, error) => Written::Unsynced(change(value), error),
            Self::Refused(refusal) => Written::Refused(refusal),
            Self::NotRestored { kept, error } => Written::NotRestored { kept, error },
        }
    }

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
    format!("{} — {}", shown(path), unconfirmed(error))
}

/// The editor or a link report can already name the affected file.
pub fn unconfirmed(error: &io::Error) -> String {
    let words = "Saved, but the system did not confirm it. Save again before you close Splat.";
    match system_said(&error.to_string()) {
        Some(said) => format!("{words} {said}"),
        None => words.to_owned(),
    }
}

/// The words for an outside file that could not go back to `path`.
pub fn not_restored_words(path: &Path, kept: &Path, error: &io::Error) -> String {
    format!(
        "{} changed on disk while Splat wrote it, and the other file could not go back. {} It is kept beside it as {}. Compare the two files.",
        shown(path),
        cause(error),
        shown(kept)
    )
}

/// Puts `after` at `path` only while the file holds `expected` (`None`: no file is there), then
/// syncs the folder. See the module's text for how. It never removes a file: a removal goes by
/// [`remove_read`] or [`remove_seen`], whose [`Removed`] keeps the bytes for an Undo.
pub fn write(path: &Path, expected: Option<&[u8]>, after: &[u8]) -> Written {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(kept) = NOT_RESTORED.with(|slot| {
        slot.borrow_mut()
            .take_if(|(target, _)| target == path)
            .map(|(_, kept)| kept)
    }) {
        return Written::NotRestored {
            kept,
            error: io::ErrorKind::PermissionDenied.into(),
        };
    }
    write_seen(path, expected.map(Seen::Bytes), Some(after)).map(drop)
}

/// The exact bytes a removal took from a file, for its Undo. Only [`remove_read`] and
/// [`remove_seen`] make one. It leaves only as the bytes an Undo keeps ([`Removed::into_bytes`])
/// or, for a file of Splat's own that no person wrote, by [`Removed::forget_own`] with the kind
/// of file it was: a removal of a file of the DM's with no Undo does not compile by accident
/// (#1113). A file of the DM's that no Undo puts back goes by [`discard_seen`], after the DM
/// agreed ([`trash::Bin`]).
#[must_use = "a removed file needs an Undo: keep its bytes in the action’s result, or say it was Splat’s own file (`forget_own`)"]
#[derive(Debug, PartialEq, Eq)]
pub struct Removed {
    bytes: Vec<u8>,
}

/// Why a removal may forget the bytes it took: they are Splat's own, or they are kept
/// elsewhere. Each caller names one; no person's words are lost by any of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnFile {
    /// An Undo takes back a file its act made, while the file holds the bytes that act wrote.
    Undone,
    /// An act that failed part way takes back a file it made a moment ago, while the file holds
    /// the bytes it wrote.
    RolledBack,
    /// A move's source: its bytes are at the move's destination now.
    Moved,
    /// A file only Splat writes, which holds nothing a person typed (a setup nobody touched, a
    /// result Splat made again).
    Generated,
    /// A recording that holds no sound.
    EmptyRecording,
    /// A copy Splat generated, whose exact bytes an archive beside it holds now (the sheet
    /// refresh's and the package review's retired copies).
    Archived,
    /// A second name Splat gave a file for one step of a removal, while the file it names is
    /// still at its first name (an edit in place changed both names).
    SecondName,
}

impl Removed {
    /// The exact bytes removed, for the action's Undo that puts the file back. Give them to the
    /// Undo's result in the same expression; a caller that drops them deletes the DM's words.
    #[must_use = "the removed bytes are the action’s Undo: keep them in its result"]
    pub fn into_undo(self) -> Vec<u8> {
        self.bytes
    }

    /// A file of Splat's own: nothing keeps its bytes. `why` says which kind it was.
    pub fn forget_own(self, why: OwnFile) {
        let _ = why;
    }
}

/// Removes the file at `path` only while it holds `read` (the bytes Splat read), and gives back
/// the exact bytes it removed in a [`Removed`], for an Undo.
pub fn remove_read(path: &Path, read: &[u8]) -> Written<Removed> {
    removed(write_seen(path, Some(Seen::Bytes(read)), None))
}

/// Removes the file at `path` only while it holds the words `seen` was made from (the read that
/// drew a row), and gives back the exact bytes it removed in a [`Removed`], for an Undo. It never
/// reads the file to make its own baseline.
pub fn remove_seen(path: &Path, seen: &Print) -> Written<Removed> {
    removed(write_seen(path, Some(Seen::Print(seen)), None))
}

/// Undo a creation while its exact bytes remain. A missing file ends the
/// receipt and must keep its read cause, unlike a single edit.
pub fn remove_created(path: &Path, written: &[u8]) -> Written<Removed> {
    removed(guarded(path, Some(Seen::Bytes(written)), None, None))
}

/// Removes the file at `path` only while it holds exactly the bytes
/// `seen` was made from, and gives back the exact bytes it removed in a [`Removed`].
pub fn remove_seen_bytes(path: &Path, seen: &BytesPrint) -> Written<Removed> {
    removed(guarded(path, Some(Seen::BytesPrint(seen)), None, None))
}

impl Written<Removed> {
    /// [`Removed::forget_own`] for a removal that was done: the outcome with no bytes.
    pub fn forget_own(self, why: OwnFile) -> Written {
        self.map(|removed| removed.forget_own(why))
    }
}

fn removed(written: Written<Option<Vec<u8>>>) -> Written<Removed> {
    written.map(|bytes| Removed {
        bytes: bytes.unwrap_or_default(),
    })
}

/// Puts `after` at `path` only while the file holds the words `seen` was made from (what a dialog
/// showed the DM before the DM agreed to replace it). It never reads the file to make its own
/// baseline. It never removes the file: a file the DM agreed to lose goes by [`discard_seen`].
pub fn replace_seen(path: &Path, seen: &Print, after: &[u8]) -> Written {
    write_seen(path, Some(Seen::Print(seen)), Some(after)).map(drop)
}

/// Deletes a file of the DM's that no Undo of Splat's can put back, only while it holds the
/// words `seen` was made from (what the ask showed): it goes to `bin`, the Trash or, when the DM
/// agreed to it, nowhere. The one way to such a delete, with [`discard_identified`].
pub fn discard_seen(path: &Path, seen: &Print, bin: &trash::Bin) -> Written {
    discard(path, Seen::Print(seen), bin)
}

/// [`discard_seen`] for a large file (a recording), only while it is the file Splat looked at
/// (`seen`, taken when the DM was asked): the same file, length and time. It reads none of the
/// file's bytes. A file that a sync put there since stays, and the delete is refused.
pub fn discard_identified(path: &Path, seen: &Identity, bin: &trash::Bin) -> Written {
    discard(path, Seen::Identity(seen), bin)
}

/// A file that [`trash_seen`] moved to the Trash: where it was, its place in the Trash, and the
/// print of its exact bytes. Only `trash_seen` makes one; [`take_back`] puts the file back.
#[derive(Debug)]
pub struct Trashed {
    from: PathBuf,
    slot: trash::Slot,
    print: BytesPrint,
}

impl Trashed {
    /// Where the file was, and goes back to.
    pub fn path(&self) -> &Path {
        &self.from
    }
}

/// [`discard_seen`] for a file that an Undo of Splat's puts back: it goes to the Trash, and the
/// answer says where (`Done(Some(_))`). With no Trash for the folder (`bin.is_trash()` false),
/// the file goes for good, as the ask said, and the answer holds nothing to put back.
pub fn trash_seen(path: &Path, seen: &Print, bin: &trash::Bin) -> Written<Option<Trashed>> {
    discard_into(path, Seen::Print(seen), bin).map(|moved| {
        moved.map(|(slot, bytes)| Trashed {
            from: path.to_owned(),
            slot,
            print: BytesPrint::of(&bytes),
        })
    })
}

/// Move back only the exact file that went to the Trash, never over an occupied name.
/// On retry after a partial Undo, only a missing Trash entry and an exact match at home
/// count as already restored. A folder sync error is a warning after the move succeeded.
pub fn take_back(trashed: &Trashed) -> Result<Option<io::Error>, Refusal> {
    let in_trash = trashed.slot.file.as_path();
    let expected = Some(Seen::BytesPrint(&trashed.print));
    match holds(in_trash, None) {
        Ok(()) => {
            match holds(&trashed.from, expected) {
                Err(Refusal::Changed) => return Err(Refusal::Exists),
                result => result?,
            }
            trashed.slot.forget();
            return Ok(None);
        }
        Err(Refusal::Exists) => holds(in_trash, expected)?,
        Err(reason) => return Err(reason),
    }
    match move_new(in_trash, &trashed.from) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            return Err(Refusal::Exists);
        }
        Err(error) => return Err(Refusal::Io(Failed::new(Act::Save)(error))),
    }
    trashed.slot.forget();
    Ok(parent(&trashed.from).and_then(synced).err())
}

/// A move to the Trash is the remove's own move: the file goes into its place in the Trash with
/// the no-clobber rename (the probe of [`trash::Bin::of`] proved it works there), and the check
/// runs on the moved file. A file that holds other bytes comes back, as a remove's does, and its
/// record in the Trash goes; a file that cannot come back stays in the Trash with its record.
/// The bin refuses a file outside its folder.
fn discard(path: &Path, seen: Seen<'_>, bin: &trash::Bin) -> Written {
    discard_into(path, seen, bin).map(drop)
}

/// The slot and the bytes checked after the move. A recording checked by identity
/// returns no bytes and has no Undo.
fn discard_into(
    path: &Path,
    seen: Seen<'_>,
    bin: &trash::Bin,
) -> Written<Option<(trash::Slot, Vec<u8>)>> {
    let trash = match bin.for_file(path) {
        Ok(trash) => trash,
        Err(error) => return Written::Refused(Refusal::Io(Failed::new(Act::Trash)(error))),
    };
    let into = match trash {
        None => None,
        Some(trash) => {
            if let Err(refusal) = holds(path, Some(seen)) {
                return Written::Refused(refusal.single());
            }
            match trash.slot(path) {
                Ok(slot) => Some(slot),
                Err(error) => return Written::Refused(Refusal::Io(Failed::new(Act::Trash)(error))),
            }
        }
    };
    let written = write_seen_into(
        path,
        Some(seen),
        None,
        into.as_ref().map(|slot| slot.file.as_path()),
    );
    let mut moved = None;
    if let Some(slot) = into {
        match &written {
            Written::Done(_) | Written::Unsynced(..) => {
                if let Some(files) = slot.file.parent() {
                    let _ = synced(files);
                }
                moved = Some(slot);
            }
            // The file stayed in its place in the Trash: it keeps its record, so the
            // desktop can put it back.
            Written::NotRestored { kept, .. } if *kept == slot.file => {}
            Written::Refused(_) | Written::NotRestored { .. } => slot.forget(),
        }
    }
    written.map(|bytes| moved.zip(bytes))
}

/// A new file at `path` holding `bytes`, whole: a temporary file beside it, synced, then a rename
/// that refuses a file that is there (`AlreadyExists`), even one that arrives at the last moment.
/// It never replaces a file. The caller syncs the folder when it needs to.
pub fn create(path: &Path, bytes: &[u8]) -> io::Result<()> {
    create_dated(path, bytes, None)
}

/// [`create`], with the file's time of change set to `modified` (an Undo that puts a file back
/// as it was).
#[allow(
    clippy::disallowed_methods,
    reason = "the one creation of a new campaign file: a no-clobber rename"
)]
pub fn create_dated(
    path: &Path,
    bytes: &[u8],
    modified: Option<std::time::SystemTime>,
) -> io::Result<()> {
    let mut temp = swap_name().tempfile_in(parent(path)?)?;
    temp.write_all(bytes)
        .and_then(|()| temp.as_file().sync_all())?;
    if let Some(at) = modified {
        temp.as_file().set_modified(at)?;
    }
    temp.persist_noclobber(path).map_err(|e| e.error)?;
    counted(path, Side::Absent, Side::Bytes(bytes));
    Ok(())
}

/// Moves the file at `from` to `to` in one step, and never replaces a file at `to`: Linux's
/// `RENAME_NOREPLACE` refuses with `AlreadyExists`, even for a file that arrives at the last
/// moment. A move takes the file's bytes with it, so no words are lost. A move across file
/// systems fails with `EXDEV`. Elsewhere than on Linux, and on a file system without the flag,
/// it fails as `Unsupported` (or the system's `EINVAL`), and the caller copies or links.
pub fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    let moved = swap::rename_noreplace(from, to);
    #[cfg(not(target_os = "linux"))]
    let moved: io::Result<()> = Err(io::ErrorKind::Unsupported.into());
    moved?;
    counted(from, Side::Unknown, Side::Absent);
    counted(to, Side::Absent, Side::Unknown);
    Ok(())
}

/// A second name `to` for the file at `from` (a hard link). It fails when `to` exists, so it never
/// replaces a file.
#[allow(
    clippy::disallowed_methods,
    reason = "a hard link never replaces a file: it fails when the name is taken"
)]
pub fn link_new(from: &Path, to: &Path) -> io::Result<()> {
    fs::hard_link(from, to)?;
    counted(to, Side::Absent, Side::Unknown);
    Ok(())
}

/// Hands `changes` a change that did not go through [`commit`] (a creation, a move, a link, an
/// owned file, a WAV's lengths): every operation of this module that changed a file counts it
/// once, here or in `commit`. `Unknown`: the operation did not read the bytes.
fn counted(path: &Path, before: Side<'_>, after: Side<'_>) {
    crate::changes::completed(path);
    crate::changes::changed(&crate::changes::Change {
        path,
        before,
        after,
    });
}

fn write_seen(
    path: &Path,
    expected: Option<Seen<'_>>,
    after: Option<&[u8]>,
) -> Written<Option<Vec<u8>>> {
    write_seen_into(path, expected, after, None)
}

/// [`write_seen`]; a remove with `into` moves the file there (its place in the Trash) in place
/// of a name beside it, and leaves it there.
fn write_seen_into(
    path: &Path,
    expected: Option<Seen<'_>>,
    after: Option<&[u8]>,
    into: Option<&Path>,
) -> Written<Option<Vec<u8>>> {
    match guarded(path, expected, after, into) {
        Written::Refused(reason) => Written::Refused(reason.single()),
        outcome => outcome,
    }
}

fn guarded(
    path: &Path,
    expected: Option<Seen<'_>>,
    after: Option<&[u8]>,
    into: Option<&Path>,
) -> Written<Option<Vec<u8>>> {
    let pending = match holds(path, expected).and_then(|()| stage(path, expected, after)) {
        Ok(pending) => Pending { into, ..pending },
        Err(refusal) => return Written::Refused(refusal),
    };
    match commit(pending) {
        Committed::Done(bytes) => {
            crate::changes::completed(path);
            match parent(path).and_then(synced) {
                Ok(()) => Written::Done(bytes),
                Err(error) => Written::Unsynced(bytes, error),
            }
        }
        Committed::Refused(refusal) => Written::Refused(refusal),
        Committed::NotRestored { kept, error } => Written::NotRestored { kept, error },
    }
}

/// The files of one completed act. The same changes guard the result on reload and
/// its Undo at the press. A folder warning means the act did happen.
///
/// Only a completed write supplies a record. A proposed change cannot stand in for it.
///
/// ```
/// use splat_campaign::file_batch::{Change, FileAct};
/// fn save(change: Change) -> Result<FileAct, String> {
///     FileAct::write(vec![change])
/// }
/// ```
/// ```compile_fail
/// use splat_campaign::file_batch::{Change, FileAct};
/// fn save(change: Change) -> Result<FileAct, String> {
///     Ok(FileAct { files: vec![change], warning: None })
/// }
/// ```
#[derive(Clone, Debug)]
pub struct FileAct<B = Option<Vec<u8>>, A = Option<Vec<u8>>> {
    files: Vec<Change<B, A>>,
    warning: Option<String>,
    receipts: Vec<std::sync::Arc<crate::changes::Receipt>>,
}

// A subsequent write ends an action without changing the record of what it wrote.
impl<B: PartialEq, A: PartialEq> PartialEq for FileAct<B, A> {
    fn eq(&self, other: &Self) -> bool {
        self.files == other.files && self.warning == other.warning
    }
}

impl<B: Eq, A: Eq> Eq for FileAct<B, A> {}

impl<B, A> FileAct<B, A> {
    fn completed(files: Vec<Change<B, A>>, warning: Option<String>) -> Self {
        let receipts = files
            .iter()
            .map(|file| crate::changes::Receipt::watch(&file.path))
            .collect();
        Self {
            files,
            warning,
            receipts,
        }
    }

    /// A later completed write touched at least one of this action's files.
    pub fn superseded(&self) -> bool {
        self.superseded_file().is_some()
    }

    fn superseded_file(&self) -> Option<usize> {
        self.receipts.iter().position(|receipt| receipt.ended())
    }
}

impl FileAct {
    pub fn write(files: Vec<Change>) -> Result<Self, String> {
        Self::write_with(files, |_| Action::Write)
    }

    /// A listing kept a fingerprint. Keep the actual bytes taken at the press.
    pub fn delete_seen(path: &Path, seen: &Print, action: Action<'_>) -> Result<Self, String> {
        let removed = remove_seen(path, seen);
        let (bytes, warning) = match removed {
            Written::Done(file) => (file.into_undo(), None),
            Written::Unsynced(file, error) => {
                (file.into_undo(), Some(unsynced_words(path, &error)))
            }
            Written::Refused(reason) => return Err(reason.explain(path, action)),
            Written::NotRestored { kept, error } => {
                return Err(not_restored_words(path, &kept, &error));
            }
        };
        Ok(Self::completed(
            vec![Change {
                path: path.into(),
                before: Some(bytes),
                after: None,
            }],
            warning,
        ))
    }
}

impl<B: FileBytes, A: FileBytes> FileAct<B, A> {
    pub fn join(&mut self, other: Self) {
        self.files.extend(other.files);
        self.receipts.extend(other.receipts);
        if let Some(words) = other.warning {
            self.warning = Some(match self.warning.take() {
                Some(first) => format!("{first} {words}"),
                None => words,
            });
        }
    }
}

impl<B: FileBytes> FileAct<B, String> {
    /// A note editor needs the typed refusal to open its conflict choices.
    pub fn save(
        path: &Path,
        before: B,
        after: &str,
        warning: fn(&io::Error) -> String,
    ) -> Written<Self> {
        let outcome = write(path, before.bytes(), after.as_bytes());
        let words = match &outcome {
            Written::Unsynced((), error) => Some(warning(error)),
            _ => None,
        };
        outcome.map(|()| {
            Self::completed(
                vec![Change {
                    path: path.into(),
                    before,
                    after: after.into(),
                }],
                words,
            )
        })
    }
}

impl FileAct<String, String> {
    /// Put one replacement back at the editor’s current path. A batch has no single target.
    pub fn restore_at(&self, path: &Path) -> Option<Written> {
        let [file] = self.files.as_slice() else {
            return None;
        };
        if self.superseded() {
            return Some(Written::Refused(Refusal::Changed));
        }
        Some(
            guarded(
                path,
                Some(Seen::Bytes(file.after.as_bytes())),
                Some(file.before.as_bytes()),
                None,
            )
            .map(drop),
        )
    }
}

impl FileAct<Option<String>, String> {
    pub fn replacement(&self) -> Option<FileAct<String, String>> {
        let [change] = self.files.as_slice() else {
            return None;
        };
        Some(FileAct {
            files: vec![Change {
                path: change.path.clone(),
                before: change.before.clone()?,
                after: change.after.clone(),
            }],
            warning: self.warning.clone(),
            receipts: self.receipts.clone(),
        })
    }
}

impl<B: FileBytes, A: FileBytes> FileAct<B, A> {
    pub fn write_with<'a>(
        files: Vec<Change<B, A>>,
        action: impl Fn(usize) -> Action<'a>,
    ) -> Result<Self, String> {
        let warning =
            apply_with(&files, |i, reason, path| reason.explain(path, action(i))).done()?;
        Ok(Self::completed(files, warning))
    }

    pub fn warning(&self) -> Option<&str> {
        self.warning.as_deref()
    }

    pub fn files(&self) -> &[Change<B, A>] {
        &self.files
    }

    pub fn file_state(&self) -> FileState<'_> {
        let mut state = FileState::Holds;
        for file in &self.files {
            match FileState::read(&file.path, file.after.bytes()) {
                FileState::Holds => {}
                unknown @ FileState::Unknown(..) => state = unknown,
                changed @ FileState::Changed(..) => return changed,
            }
        }
        state
    }

    pub fn undo(&self) -> Result<Option<String>, String> {
        self.undo_with(|_, _| Action::Write)
    }

    pub fn undo_with<'a>(
        &self,
        mut action: impl FnMut(usize, &Refusal) -> Action<'a>,
    ) -> Result<Option<String>, String> {
        // A press can arrive between a worker's write and the next draw.
        if let Some(at) = self.superseded_file() {
            let reason = Refusal::Changed;
            return Err(reason.explain(&self.files[at].path, action(at, &reason)));
        }
        let back: Vec<_> = self.files.iter().rev().map(Change::inverse).collect();
        apply_with(&back, |i, refusal, path| {
            refusal.explain(path, action(back.len() - 1 - i, refusal))
        })
        .done()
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
    apply_with(changes, |_, refusal, path| refusal.words(path))
}

fn apply_with<B: FileBytes, A: FileBytes>(
    changes: &[Change<B, A>],
    mut words: impl FnMut(usize, &Refusal, &Path) -> String,
) -> Applied {
    let mut paths = std::collections::BTreeSet::new();
    let mut staged = Vec::new();
    for change in changes {
        if !paths.insert(&change.path) {
            return Applied::Refused(format!(
                "{} occurs twice in this save.",
                shown(&change.path)
            ));
        }
        let before = change.before.bytes().map(Seen::Bytes);
        // An early look: a file that already changed stops the batch before any write.
        match holds(&change.path, before)
            .and_then(|()| stage(&change.path, before, change.after.bytes()))
        {
            Ok(pending) => staged.push(pending),
            Err(refusal) => return Applied::Refused(words(staged.len(), &refusal, &change.path)),
        }
    }
    for (index, pending) in staged.into_iter().enumerate() {
        let path = &changes[index].path;
        let (mut errors, mut repair) = match commit(pending) {
            Committed::Done(_) => continue,
            Committed::Refused(refusal) => (vec![words(index, &refusal, path)], false),
            Committed::NotRestored { kept, error } => {
                (vec![not_restored_words(path, &kept, &error)], true)
            }
        };
        for written in changes[..index].iter().rev() {
            let (expected, after) = (written.after.bytes(), written.before.bytes());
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
    // A refused batch may have written and rolled back several members.
    // Publish only once every member has committed.
    for change in changes {
        if change.before.bytes().is_some() || change.after.bytes().is_some() {
            crate::changes::completed(&change.path);
        }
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

/// Test builds: a file written the way a person, an editor or a sync tool writes it (a test
/// campaign's fixtures, an outside change), with no check. The one write of test-support code.
#[cfg(any(test, feature = "test-support"))]
pub mod outside {
    use std::{io, path::Path};

    /// `bytes` into the file at `path`, as `std::fs::write` puts them.
    #[allow(
        clippy::disallowed_methods,
        reason = "test builds only: a fixture or an outside change, never a write of Splat"
    )]
    pub fn write(path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> io::Result<()> {
        std::fs::write(path, bytes)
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
    if FAILING_SYNC.get() {
        return Err(io::Error::other("folder sync failed (test)"));
    }
    sync_folder(folder)
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static UNREADABLE: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
    static FAILING_SYNC: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static NOT_RESTORED: std::cell::RefCell<Option<(PathBuf, PathBuf)>> = const { std::cell::RefCell::new(None) };
}

/// Return a stranded outside file on the next write to this path on this thread.
#[cfg(any(test, feature = "test-support"))]
pub fn fail_next_restore(path: &Path, kept: &Path) {
    NOT_RESTORED.with(|slot| slot.replace(Some((path.into(), kept.into()))));
}

/// Simulate a permission failure for one path on this thread until cleared.
#[cfg(any(test, feature = "test-support"))]
pub fn fail_read(path: Option<&Path>) {
    UNREADABLE.with(|slot| slot.replace(path.map(Path::to_owned)));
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

/// Keep the read error even when a missing file proves a change. For an expected
/// absence, a dangling link still occupies the name. Commit checks again.
fn observe(path: &Path, expected: Option<Seen<'_>>) -> io::Result<Found> {
    #[cfg(any(test, feature = "test-support"))]
    if UNREADABLE.with(|slot| slot.borrow().as_deref() == Some(path)) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    if let Some(seen) = expected {
        return seen.found(path);
    }
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(Found::Other),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Found::Holds(None)),
        Err(error) => Err(error),
    }
}

/// Keep the cause until the caller knows whether there are unsaved words.
fn holds(path: &Path, expected: Option<Seen<'_>>) -> Result<(), Refusal> {
    match observe(path, expected) {
        Ok(Found::Holds(_)) => Ok(()),
        Ok(Found::Other) if expected.is_none() => Err(Refusal::Exists),
        Ok(Found::Other) => Err(Refusal::Changed),
        Err(error) => Err(Refusal::Unreadable(error)),
    }
}

/// One write, ready: the new bytes whole on disk beside `path`, or `None` for a remove.
struct Pending<'a> {
    path: &'a Path,
    expected: Option<Seen<'a>>,
    staged: Option<(tempfile::TempPath, &'a [u8])>,
    /// A remove's place in the Trash: the file moves there and stays.
    into: Option<&'a Path>,
}

fn stage<'a>(
    path: &'a Path,
    expected: Option<Seen<'a>>,
    after: Option<&'a [u8]>,
) -> Result<Pending<'a>, Refusal> {
    let staged = match after {
        Some(bytes) => {
            let saving = |error| Refusal::Io(Failed::new(Act::Save)(error));
            let parent = parent(path).map_err(saving)?;
            if expected.is_none() {
                fs::create_dir_all(parent)
                    .map_err(|error| Refusal::Io(Failed::new(Act::MakeFolder)(error)))?;
            }
            let mut temp = swap_name().tempfile_in(parent).map_err(saving)?;
            temp.write_all(bytes)
                .and_then(|()| temp.as_file().sync_all())
                .map_err(saving)?;
            Some((temp.into_temp_path(), bytes))
        }
        None => None,
    };
    Ok(Pending {
        path,
        expected,
        staged,
        into: None,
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
    use crate::changes::{Change, changed};
    let (path, creates) = (pending.path, pending.expected.is_none());
    let after = match &pending.staged {
        Some((_, bytes)) => Side::Bytes(bytes),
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

#[allow(
    clippy::disallowed_methods,
    reason = "a first creation: the no-clobber rename refuses a file that is there"
)]
fn commit_once(pending: Pending<'_>) -> Committed {
    let Pending {
        path,
        expected,
        staged,
        into,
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
                Err(error) => Committed::Refused(Refusal::Io(Failed::new(Act::Save)(error.error))),
            },
            None => match holds(path, None) {
                Ok(()) => Committed::Done(None),
                Err(refusal) => Committed::Refused(refusal),
            },
        };
    };
    let act = match (&staged, into) {
        (Some(_), _) => Act::Save,
        (None, Some(_)) => Act::Trash,
        (None, None) => Act::Delete,
    };
    match swap::take(path, staged, into) {
        Taken::Displaced(displaced) => displaced.settle(expected),
        Taken::Gone => Committed::Refused(Refusal::Unreadable(io::ErrorKind::NotFound.into())),
        Taken::Failed(error) => Committed::Refused(Refusal::Io(Failed::new(act)(error))),
        // A move to the Trash is never the compare-then-rename: `take` refuses it there.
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
    Unsupported(Option<(tempfile::TempPath, &'a [u8])>),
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
    /// `aside` is the file's place in the Trash: a remove leaves it there.
    trashed: bool,
}

/// The present compare-then-rename form, for a file system without the swap (the stated
/// limit in the module's text). A sync that lands between the compare and the rename loses its
/// words.
#[allow(
    clippy::disallowed_methods,
    reason = "the stated limit: compare, then rename, where the swap is missing"
)]
fn compare_then_move(
    path: &Path,
    expected: Seen<'_>,
    staged: Option<(tempfile::TempPath, &[u8])>,
) -> Committed {
    let held = match expected.found(path) {
        Ok(Found::Holds(held)) => held,
        Ok(Found::Other) => return Committed::Refused(Refusal::Changed),
        Err(error) => return Committed::Refused(Refusal::Unreadable(error)),
    };
    #[cfg(test)]
    tests::at(tests::Moment::BeforeMove, path);
    let act = if staged.is_some() {
        Act::Save
    } else {
        Act::Delete
    };
    let moved = match staged {
        Some((temp, _)) => temp.persist(path).map_err(|e| e.error),
        None => fs::remove_file(path),
    };
    match moved {
        Ok(()) => Committed::Done(held),
        Err(error) => Committed::Refused(Refusal::Io(Failed::new(act)(error))),
    }
}

#[cfg(target_os = "linux")]
mod swap {
    use super::{Committed, Displaced, Found, Refusal, Seen, Taken, swap_name};
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    use rustix::io::Errno;
    use std::{fs, io, os::unix::fs::MetadataExt, path::Path};

    /// Swaps the staged file in at `path` (a replace), or moves `path` aside (a remove; `staged`
    /// is `None`). The one place that decides between the swap and `compare_then_move`.
    #[allow(
        clippy::disallowed_methods,
        reason = "the swap: only this module moves a file it checks"
    )]
    pub(super) fn take<'a>(
        path: &'a Path,
        staged: Option<(tempfile::TempPath, &'a [u8])>,
        into: Option<&Path>,
    ) -> Taken<'a> {
        #[cfg(test)]
        super::tests::at(super::tests::Moment::BeforeMove, path);
        if let (None, Some(into)) = (&staged, into) {
            // A move to the Trash: its place there, which `trash::Trash::slot` found free.
            return match rename_noreplace(path, into) {
                Ok(()) => Taken::Displaced(Displaced {
                    path,
                    aside: into.to_owned(),
                    ours: None,
                    trashed: true,
                }),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Taken::Gone,
                // Without the no-clobber rename (or across disks) the move is refused: a plain
                // rename could move a file nobody checked, over a file in the Trash.
                Err(error) => Taken::Failed(error),
            };
        }
        match staged {
            Some((temp, written)) => {
                // Pin this inode through the swap and any restore. Other staged files
                // need only their temporary names.
                let ours = match fs::File::open(&temp) {
                    Ok(file) => file,
                    Err(error) => return Taken::Failed(error),
                };
                match renameat_with(CWD, &*temp, CWD, path, RenameFlags::EXCHANGE) {
                    Ok(()) => {
                        let mut aside = temp;
                        // The temporary name now holds the displaced file: it must not go on
                        // drop.
                        aside.disable_cleanup(true);
                        Taken::Displaced(Displaced {
                            path,
                            aside: aside.to_path_buf(),
                            ours: Some((ours, written)),
                            trashed: false,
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
                        trashed: false,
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

    #[allow(
        clippy::disallowed_methods,
        reason = "the no-clobber rename of the moves of this module"
    )]
    pub(super) fn rename_noreplace(from: &Path, to: &Path) -> io::Result<()> {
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
        same && fs::read(at).is_ok_and(|held| super::same_bytes(written, &held))
    }

    impl Displaced<'_> {
        /// Compares the displaced file with `expected`. A file that holds it goes, and the write
        /// is done. Other bytes go back to the destination, and the write is refused.
        #[allow(
            clippy::disallowed_methods,
            reason = "the displaced file goes only after its compare said it holds what Splat read"
        )]
        pub(super) fn settle(self, expected: Seen<'_>) -> Committed {
            #[cfg(test)]
            super::tests::at(super::tests::Moment::Displaced, self.path);
            let refusal = match expected.displaced(&self.aside) {
                Ok(Found::Holds(held)) => {
                    // The write is done. The displaced file goes only now, after the compare
                    // said it holds what Splat read; a spare copy left by a failed removal holds
                    // those same words and loses nothing. A file in the Trash stays there.
                    if !self.trashed {
                        let _ = fs::remove_file(&self.aside);
                    }
                    return Committed::Done(held);
                }
                Ok(Found::Other) => Refusal::Changed,
                Err(error) => Refusal::Unreadable(error),
            };
            match self.put_back() {
                Ok(()) => Committed::Refused(refusal),
                Err(not_restored) => not_restored,
            }
        }

        /// The displaced file back at `path`, over nothing but Splat's own new file.
        #[allow(
            clippy::disallowed_methods,
            reason = "the swap back: only this module moves a file it checked"
        )]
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
        staged: Option<(tempfile::TempPath, &'a [u8])>,
        into: Option<&Path>,
    ) -> Taken<'a> {
        // No Trash here (`trash::Bin::of`), so no move to one.
        if into.is_some() {
            return Taken::Failed(std::io::ErrorKind::Unsupported.into());
        }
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
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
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

    #[cfg(target_os = "linux")]
    #[test]
    fn a_batch_closes_the_staged_files_before_the_first_swap() {
        let dir = tempfile::tempdir().unwrap();
        let folder = fs::canonicalize(dir.path()).unwrap();
        let paths = (0..64)
            .map(|i| folder.join(format!("{i}.md")))
            .collect::<Vec<_>>();
        let staged = paths
            .iter()
            .map(|path| stage(path, None, Some(b"after")).unwrap())
            .collect::<Vec<_>>();
        let open = fs::read_dir("/proc/self/fd")
            .unwrap()
            .filter_map(|entry| fs::read_link(entry.unwrap().path()).ok())
            .filter(|target| target.starts_with(&folder))
            .count();
        assert_eq!(open, 0, "Open descriptors for staged files");
        drop(staged);
    }

    #[test]
    fn integrity_d26_a_second_file_conflict_rolls_back_the_first() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("one.md");
        let second = dir.path().join("two.md");
        let initial = FileAct::write(vec![Change::text(first.clone(), None, Some("one"))]).unwrap();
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
        assert_eq!(fs::read_to_string(&first).unwrap(), "one");
        assert_eq!(fs::read_to_string(&second).unwrap(), "DM's edit");
        assert_eq!(names(dir.path()), ["one.md", "two.md"]);
        fs::write(&second, "two").unwrap();
        let target = second.clone();
        let applied = with_hook(
            move |moment, path| {
                if moment == Moment::BeforeMove && path == target {
                    fs::remove_file(path).unwrap();
                }
            },
            || apply(&changes),
        );
        assert!(
            matches!(&applied, Applied::Refused(reason) if reason.starts_with("Splat cannot find two.md."))
                && fs::read(&first).unwrap() == b"one"
                && !second.exists(),
            "A missing file at commit names the read fault and rolls back the first: {applied:?}"
        );
        assert!(
            !initial.superseded(),
            "a rollback preserves the previous action"
        );
        initial.undo().unwrap();
        let ended = initial.superseded();
        let next = FileAct::write(vec![Change::text(first.clone(), None, Some("one"))]).unwrap();
        assert!(
            ended && initial.undo().is_err() && !next.superseded(),
            "Undo ends only the earlier action even when its bytes return"
        );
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
                || match after {
                    Some(after) => write(&note, Some(b"read"), after.as_bytes()),
                    None => remove_read(&note, b"read").forget_own(OwnFile::Undone),
                },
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

        // A large file deleted by the identity Splat took when the DM was asked: a sync that
        // installs another file at that moment keeps its words. The same for a delete for good
        // and a move to the Trash; a refused move leaves nothing in the Trash.
        let dir = tempfile::tempdir().unwrap();
        // The data folder is not there yet: the home Trash is made in it.
        let data = dir.path().join("home/share");
        let folder = dir.path().join("Recordings");
        fs::create_dir_all(&folder).unwrap();
        let audio = folder.join("night.wav");
        let in_trash = |inner: &str| {
            let at = data.join("Trash").join(inner);
            if at.exists() { names(&at) } else { Vec::new() }
        };
        for trash in [false, true] {
            trash::set_test_trash(trash::TestTrash {
                data: trash.then(|| data.clone()),
                top: None,
            });
            let bin = trash::Bin::of(&folder);
            assert_eq!(bin.is_trash(), trash);
            assert_eq!(bin == trash::Bin::for_good(&folder), !trash);
            assert!(names(&folder).is_empty(), "the probe leaves no file");
            fs::write(&audio, "the recording").unwrap();
            // A sync can write in place and restore the old modification time.
            let seen = Identity::of(&audio).unwrap();
            let modified = fs::metadata(&audio).unwrap().modified().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(20));
            fs::write(&audio, "new recording").unwrap();
            fs::File::open(&audio)
                .unwrap()
                .set_modified(modified)
                .unwrap();
            assert!(
                matches!(
                    discard_identified(&audio, &seen, &bin),
                    Written::Refused(Refusal::Changed)
                ),
                "a same-length rewrite with the old modification time stays"
            );
            assert_eq!(fs::read_to_string(&audio).unwrap(), "new recording");
            let seen = Identity::of(&audio).unwrap();
            let refusal = refused(with_hook(
                |moment, path| {
                    if moment == Moment::BeforeMove {
                        sync_installs(path, "another recording");
                    }
                },
                || discard_identified(&audio, &seen, &bin),
            ));
            assert!(matches!(refusal, Refusal::Changed), "{trash}: {refusal:?}");
            assert_eq!(fs::read_to_string(&audio).unwrap(), "another recording");
            assert_eq!(names(&folder), ["night.wav"]);
            assert!(
                in_trash("files").is_empty() && in_trash("info").is_empty(),
                "{trash}"
            );
            // The file the DM was shown goes, and a file with the same bytes is another file.
            let seen = Identity::of(&audio).unwrap();
            sync_installs(&audio, "another recording");
            assert!(matches!(
                refused(discard_identified(&audio, &seen, &bin)),
                Refusal::Changed
            ));
            let seen = Identity::of(&audio).unwrap();
            done(discard_identified(&audio, &seen, &bin));
            assert!(names(&folder).is_empty());
        }
        // In the Trash: the file whole, and its record names where it was and when.
        assert_eq!(in_trash("files"), ["night.wav"]);
        assert_eq!(
            fs::read_to_string(data.join("Trash/files/night.wav")).unwrap(),
            "another recording"
        );
        let record = fs::read_to_string(data.join("Trash/info/night.wav.trashinfo")).unwrap();
        let original = fs::canonicalize(&folder).unwrap().join("night.wav");
        let head = format!("[Trash Info]\nPath={}\nDeletionDate=", original.display());
        let date = record
            .strip_prefix(&head)
            .unwrap_or_else(|| panic!("{record}"));
        let shape: String = date
            .chars()
            .map(|c| if c.is_ascii_digit() { '0' } else { c })
            .collect();
        assert_eq!(shape, "0000-00-00T00:00:00\n", "{record}");
        // A second file of that name takes the next free place, and so does a file that is in
        // the Trash with no record; a file seen by its words goes too.
        fs::write(data.join("Trash/files/night.2.wav"), "another program's").unwrap();
        fs::write(&audio, "the next recording").unwrap();
        let print = Print::of(b"the next recording");
        done(discard_seen(&audio, &print, &trash::Bin::of(&folder)));
        assert_eq!(
            in_trash("files"),
            ["night.2.wav", "night.3.wav", "night.wav"]
        );
        assert_eq!(
            in_trash("info"),
            ["night.3.wav.trashinfo", "night.wav.trashinfo"]
        );
        assert_eq!(
            fs::read_to_string(data.join("Trash/files/night.3.wav")).unwrap(),
            "the next recording"
        );
        // A bin deletes only in the folder it was made for.
        let elsewhere = dir.path().join("night.wav");
        fs::write(&elsewhere, "a file in another folder").unwrap();
        let print = Print::of(b"a file in another folder");
        assert!(matches!(
            refused(discard_seen(&elsewhere, &print, &trash::Bin::of(&folder))),
            Refusal::Io(_)
        ));
        assert!(elsewhere.exists());
        fs::remove_file(&elsewhere).unwrap();
        // A file that a sync put there comes back; when it cannot (the folder went read-only),
        // it stays in the Trash with its record, and the result names it there.
        {
            use std::os::unix::fs::PermissionsExt;
            fs::write(&audio, "the recording").unwrap();
            let seen = Identity::of(&audio).unwrap();
            let bin = trash::Bin::of(&folder);
            let locked = folder.clone();
            let outcome = with_hook(
                move |moment, path| match moment {
                    Moment::BeforeMove => sync_installs(path, "a synced take"),
                    Moment::Displaced => {
                        fs::set_permissions(&locked, fs::Permissions::from_mode(0o500)).unwrap()
                    }
                },
                || discard_identified(&audio, &seen, &bin),
            );
            fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
            let Written::NotRestored { kept, .. } = outcome else {
                panic!("not stranded: {outcome:?}");
            };
            assert_eq!(kept, data.join("Trash/files/night.4.wav"));
            assert_eq!(fs::read_to_string(&kept).unwrap(), "a synced take");
            assert!(data.join("Trash/info/night.4.wav.trashinfo").exists());
        }
        // A file on another disk goes to the Trash at the top of that disk, which Splat makes.
        let uid = rustix::process::getuid().as_raw();
        trash::set_test_trash(trash::TestTrash {
            data: None,
            top: Some(fs::canonicalize(dir.path()).unwrap()),
        });
        fs::write(&audio, "on a second drive").unwrap();
        let seen = Identity::of(&audio).unwrap();
        done(discard_identified(&audio, &seen, &trash::Bin::of(&folder)));
        let top = dir.path().join(format!(".Trash-{uid}"));
        assert_eq!(names(&top.join("files")), ["night.wav"]);
        let record = fs::read_to_string(top.join("info/night.wav.trashinfo")).unwrap();
        assert!(record.contains("\nPath=Recordings/night.wav\n"), "{record}");
        // A Trash that a rename from the folder cannot reach (another file system) fails the
        // probe, and so does one that cannot be made: no Trash, and the ask says "for good".
        let shm = tempfile::tempdir_in("/dev/shm").expect("/dev/shm on this Linux");
        assert_ne!(
            {
                use std::os::unix::fs::MetadataExt;
                fs::metadata(shm.path()).unwrap().dev()
            },
            {
                use std::os::unix::fs::MetadataExt;
                fs::metadata(&folder).unwrap().dev()
            },
            "the test needs /dev/shm on another file system than the temp folder"
        );
        let blocked = dir.path().join("blocked");
        fs::write(&blocked, "a file where the data folder would be").unwrap();
        for data in [shm.path().to_owned(), blocked] {
            trash::set_test_trash(trash::TestTrash {
                data: Some(data.clone()),
                top: None,
            });
            assert!(!trash::Bin::of(&folder).is_trash(), "{}", data.display());
            assert!(names(&folder).is_empty(), "the probe leaves no file");
        }
        assert!(names(&shm.path().join("Trash/files")).is_empty());
        // No Trash a test gives: none, and never the Trash of this computer.
        trash::set_test_trash(trash::TestTrash::default());
        assert!(!trash::Bin::of(&folder).is_trash());
        let dir = tempfile::tempdir().unwrap();

        // Lengths measured on one file never reach a file a sync installs before the write.
        const LENGTHS: wav::Lengths = wav::Lengths {
            riff: u32::from_le_bytes(*b"AAAA"),
            data_at: 16,
            data: u32::from_le_bytes(*b"BBBB"),
        };
        let wav = dir.path().join("crash.wav");
        fs::write(&wav, "RIFF0000WAVEdata0000").unwrap();
        let patched = with_hook(
            |moment, path| {
                if moment == Moment::BeforeMove {
                    sync_installs(path, "synced bytes");
                }
            },
            || {
                wav::repair_lengths(&wav, |file| {
                    let mut held = String::new();
                    io::Read::read_to_string(file, &mut held).map_err(|e| e.to_string())?;
                    Ok((held, Some(LENGTHS)))
                })
            },
        );
        assert_eq!(patched.as_deref(), Ok("RIFF0000WAVEdata0000"));
        assert_eq!(fs::read_to_string(&wav).unwrap(), "synced bytes");
        // Without a sync, the lengths land at their places in the file it measured.
        fs::write(&wav, "RIFF0000WAVEdata0000").unwrap();
        let patched = wav::repair_lengths(&wav, |_| Ok(((), Some(LENGTHS))));
        assert_eq!(patched, Ok(()));
        assert_eq!(fs::read_to_string(&wav).unwrap(), "RIFFAAAAWAVEdataBBBB");
        // A length outside the file is refused, and nothing is written.
        fs::write(&wav, "RIFF0000WAVE").unwrap();
        let outside = wav::Lengths {
            data_at: 12,
            ..LENGTHS
        };
        assert!(wav::repair_lengths(&wav, |_| Ok(((), Some(outside)))).is_err());
        assert_eq!(fs::read_to_string(&wav).unwrap(), "RIFF0000WAVE");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn trash_undo_checks_the_bytes_that_moved() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("One.md");
        trash::set_test_trash(trash::TestTrash {
            data: Some(dir.path().join(".data")),
            top: None,
        });
        let bin = trash::Bin::of(dir.path());
        trash::set_test_trash(Default::default());

        // The row and a sync agree on the words. Only the move saw the new line ending.
        fs::write(&note, "One\n").unwrap();
        let moved = with_hook(
            |moment, path| {
                if moment == Moment::BeforeMove {
                    sync_installs(path, "One\r\n");
                }
            },
            || done(trash_seen(&note, &Print::of(b"One\n"), &bin)).unwrap(),
        );
        let slot = &moved.slot.file;
        fs::write(slot, "One\n").unwrap();
        assert!(
            matches!(take_back(&moved), Err(Refusal::Changed))
                && !note.exists()
                && fs::read(slot).unwrap() == b"One\n",
            "Undo keeps a line ending edit in the Trash"
        );
        fs::write(slot, "One\r\n").unwrap();
        assert!(
            take_back(&moved).is_ok() && fs::read(&note).unwrap() == b"One\r\n",
            "Undo restores the bytes displaced by the move"
        );
        fail_read(Some(slot));
        let refused = take_back(&moved);
        fail_read(None);
        assert!(
            matches!(refused, Err(Refusal::Unreadable(e)) if e.kind() == io::ErrorKind::PermissionDenied),
            "An unreadable Trash path is not a completed restore"
        );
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
                    || match after {
                        Some(after) => write(&note, Some(b"read"), after.as_bytes()),
                        None => remove_read(&note, b"read").forget_own(OwnFile::Undone),
                    },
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
            done(write(&note, None, b"first"));
            assert!(matches!(
                refused(write(&note, None, b"again")),
                Refusal::Exists
            ));
            done(write(&note, Some(b"first"), b"second"));
            assert_eq!(fs::read_to_string(&note).unwrap(), "second");
            assert_eq!(names(dir.path()), std::slice::from_ref(&name));
            assert_eq!(done(remove_read(&note, b"second")).into_undo(), b"second");
            assert!(names(dir.path()).is_empty());
            assert!(matches!(
                refused(remove_read(&note, b"second")),
                Refusal::Changed
            ));
        }

        let run = dir.path().join("run.json");
        fs::write(&run, "A\r\n").unwrap();
        assert!(
            matches!(
                remove_read(&run, b"A\n"),
                Written::Refused(Refusal::Changed)
            ),
            "Exact bytes distinguish line endings"
        );
        let row = Print::of(b"A\r\n");
        fs::write(&run, "B\n").unwrap();
        assert!(matches!(refused(remove_seen(&run, &row)), Refusal::Changed));
        assert_eq!(fs::read_to_string(&run).unwrap(), "B\n", "B stays");
        // Line endings are not words: the row's print still holds after a change of them.
        fs::write(&run, "A\n").unwrap();
        assert_eq!(done(remove_seen(&run, &row)).into_undo(), b"A\n");
        assert!(names(dir.path()).is_empty());

        // A new file never replaces one, and neither does a move or a second name.
        let new = dir.path().join("new.md");
        create(&new, b"first").unwrap();
        let taken = create(&new, b"again").unwrap_err();
        assert_eq!(taken.kind(), io::ErrorKind::AlreadyExists);
        let other = dir.path().join("other.md");
        fs::write(&other, "other words").unwrap();
        #[cfg(target_os = "linux")]
        {
            let taken = move_new(&new, &other).unwrap_err();
            assert_eq!(taken.kind(), io::ErrorKind::AlreadyExists);
        }
        let taken = link_new(&new, &other).unwrap_err();
        assert_eq!(taken.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&new).unwrap(), "first");
        assert_eq!(fs::read_to_string(&other).unwrap(), "other words");
        fs::remove_file(&new).unwrap();
        fs::remove_file(&other).unwrap();

        fail_folder_sync(true);
        let outcome = write(&run, None, b"new");
        let unsynced = |file: &Path| {
            FileAct::write(vec![Change::text(file.into(), None, Some("words"))]).unwrap()
        };
        let mut joined = unsynced(&new);
        let another = unsynced(&other);
        fail_folder_sync(false);
        let expected = format!(
            "{} {}",
            joined.warning().unwrap(),
            another.warning().unwrap()
        );
        joined.join(another);
        assert_eq!(
            joined.warning(),
            Some(expected.as_str()),
            "Joining keeps both folder warnings"
        );
        let missing = Err(io::ErrorKind::NotFound);
        let blocked = Err(io::ErrorKind::PermissionDenied);
        let absent = dir.path().join("missing/note.md");
        assert!(
            matches!(
                write(&absent, Some(b"read"), b"draft"),
                Written::Refused(Refusal::Changed)
            ),
            "A single save asks about a missing baseline"
        );
        let replacement = FileAct::write_with(
            vec![Change {
                path: new.clone(),
                before: "words".to_owned(),
                after: "saved".to_owned(),
            }],
            |_| Action::Write,
        )
        .unwrap();
        assert!(
            matches!(replacement.restore_at(&absent), Some(Written::Refused(reason)) if reason.missing()),
            "A replacement Undo keeps the missing read cause"
        );
        replacement.undo().unwrap();
        for (path, expected, denied, observed, guard) in [
            (&new, Some("words"), false, Ok(true), "holds"),
            (&new, Some("words\r\n"), false, Ok(false), "changed"),
            (&new, None, false, Ok(false), "exists"),
            (&absent, None, false, Ok(true), "holds"),
            (&absent, Some(""), false, missing, "missing"),
            (&new, Some("words"), true, blocked, "unreadable"),
            (&new, None, true, blocked, "unreadable"),
        ] {
            fail_read(denied.then_some(path));
            let expected = expected.map(|text| Seen::Bytes(text.as_bytes()));
            let read = observe(path, expected)
                .map(|found| matches!(found, Found::Holds(_)))
                .map_err(|error| error.kind());
            let refusal = match holds(path, expected) {
                Ok(()) => "holds",
                Err(Refusal::Changed) => "changed",
                Err(Refusal::Exists) => "exists",
                Err(reason) if reason.missing() => "missing",
                Err(Refusal::Unreadable(_)) => "unreadable",
                Err(Refusal::Io(_)) => "write error",
            };
            assert_eq!(
                (read, refusal),
                (observed, guard),
                "Read cause and write decision for {path:?}"
            );
        }
        fail_read(Some(&new));
        assert!(
            joined
                .file_state()
                .verify(Action::Write)
                .unwrap_err()
                .contains("new.md"),
            "A dependent action waits for the unreadable file"
        );
        fs::write(&other, "outside").unwrap();
        assert_eq!(
            joined.file_state().changed_file(),
            Some(other.as_path()),
            "An unreadable member cannot hide another file's change"
        );
        fs::remove_file(&other).unwrap();
        assert_eq!(
            joined.file_state().changed_file(),
            Some(other.as_path()),
            "A missing member confirms a change despite another read fault"
        );
        fail_read(None);
        assert!(
            joined
                .file_state()
                .verify(Action::Write)
                .unwrap_err()
                .starts_with("Splat cannot find other.md."),
            "A missing member names the file on verification"
        );
        assert_eq!(
            Refusal::Changed.explain(&new, Action::UndoCreation),
            "new.md changed since it was made. Nothing was undone.",
            "Undo creation hides the absolute receipt path"
        );
        let kept = dir.path().join("kept.md");
        let rollback: Written = Written::NotRestored {
            kept,
            error: io::ErrorKind::PermissionDenied.into(),
        };
        for (words, expected) in [
            (Refusal::Exists.words(&new), "new.md already exists."),
            (
                Refusal::Exists.explain(&new, Action::Entry),
                "A note with this name already exists. Choose another name.",
            ),
            (
                Refusal::Changed.words(&new),
                "new.md changed on disk. No outside edit was replaced.",
            ),
            (
                Refusal::Unreadable(io::ErrorKind::PermissionDenied.into()).words(&new),
                "Splat has no permission to read new.md.",
            ),
            (
                rollback.words(&new).unwrap(),
                "kept.md. Compare the two files.",
            ),
        ] {
            assert!(
                words.contains(expected),
                "Refusal words for {expected} got {words}"
            );
        }
        assert!(matches!(outcome, Written::Unsynced((), _)), "{outcome:?}");
        assert_eq!(
            fs::read_to_string(&run).unwrap(),
            "new",
            "the change is on disk"
        );
    }
}
