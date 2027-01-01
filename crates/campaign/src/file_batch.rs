//! Every write of a campaign file: it replaces only the bytes that Splat read, writes the file
//! whole, and says why when it refuses.
use crate::changes::{Change as Changed, Receipt, Side, changed, completed};
use crate::history::{self, Old};
use sha2::{Digest, Sha256};
pub use splat_content::file_fault::{Act, Failed};
use splat_content::file_fault::{FileFault, shown};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};
use tempfile::{NamedTempFile, TempPath};
pub mod owned;
pub mod trash;
pub mod wav;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change<B = Option<Vec<u8>>, A = Option<Vec<u8>>> {
    pub path: PathBuf,
    pub before: B,
    pub after: A,
}

impl Change {
    pub fn text(path: PathBuf, before: Option<&str>, after: Option<&str>) -> Self {
        let bytes = |text: Option<&str>| text.map(|text| text.as_bytes().to_vec());
        Self {
            path,
            before: bytes(before),
            after: bytes(after),
        }
    }
}

pub trait FileBytes {
    fn bytes(&self) -> Option<&[u8]>;
}

impl<T: AsRef<[u8]>> FileBytes for Option<T> {
    fn bytes(&self) -> Option<&[u8]> {
        self.as_ref().map(T::as_ref)
    }
}

impl FileBytes for String {
    fn bytes(&self) -> Option<&[u8]> {
        Some(self.as_bytes())
    }
}

/// The words of a file: a byte order mark and `\r\n` make no difference.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Print([u8; 32]);

impl Print {
    pub fn of(bytes: &[u8]) -> Self {
        let digest = match std::str::from_utf8(bytes) {
            Ok(text) => {
                let text = text.strip_prefix('\u{feff}').unwrap_or(text);
                Sha256::digest(text.replace("\r\n", "\n"))
            }
            Err(_) => Sha256::digest(bytes),
        };
        Self(digest.into())
    }
}

/// A file too large to read again, by its size, its time and its place on the disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity(u64, Option<SystemTime>, u64);

impl Identity {
    pub fn of(path: &Path) -> io::Result<Self> {
        let meta = fs::symlink_metadata(path)?;
        #[cfg(unix)]
        let inode = std::os::unix::fs::MetadataExt::ino(&meta);
        #[cfg(not(unix))]
        let inode = 0;
        Ok(Self(meta.len(), meta.modified().ok(), inode))
    }
}

/// What Splat read at a path.
#[derive(Clone, Copy)]
pub enum Seen<'a> {
    Absent,
    Bytes(&'a [u8]),
    Print(&'a Print),
    Identity(&'a Identity),
}

impl<'a> From<Option<&'a [u8]>> for Seen<'a> {
    fn from(bytes: Option<&'a [u8]>) -> Self {
        bytes.map_or(Self::Absent, Self::Bytes)
    }
}

impl Seen<'_> {
    /// The bytes at `path` when it is still the file Splat read.
    fn check(self, path: &Path) -> Result<Vec<u8>, Refusal> {
        #[cfg(any(test, feature = "test-support"))]
        if UNREADABLE.with(|slot| slot.borrow().as_deref() == Some(path)) {
            return Err(Refusal::Unreadable(io::ErrorKind::PermissionDenied.into()));
        }
        let read = || fs::read(path).map_err(Refusal::Unreadable);
        let (held, same) = match self {
            Self::Absent => match fs::symlink_metadata(path) {
                Ok(_) => return Err(Refusal::Exists),
                Err(error) if error.kind() == io::ErrorKind::NotFound => (Vec::new(), true),
                Err(error) => return Err(Refusal::Unreadable(error)),
            },
            Self::Bytes(seen) => {
                let held = read()?;
                let same = held == seen;
                (held, same)
            }
            Self::Print(seen) => {
                let held = read()?;
                let same = Print::of(&held) == *seen;
                (held, same)
            }
            Self::Identity(seen) => {
                let now = Identity::of(path).map_err(Refusal::Unreadable)?;
                (Vec::new(), now == *seen)
            }
        };
        same.then_some(held).ok_or(Refusal::Changed)
    }

    /// A writable directory can allow a rename or removal even when the file is read only.
    /// Compare first so a different version still gets the outside-change decision.
    fn check_change(self, path: &Path, after: Option<&[u8]>) -> Written<Vec<u8>> {
        let held = self.check(path)?;
        if !matches!(self, Self::Absent)
            && fs::metadata(path)
                .map_err(Refusal::Unreadable)?
                .permissions()
                .readonly()
        {
            return Err(Refusal::ReadOnly(if after.is_some() {
                Act::Save
            } else {
                Act::Delete
            }));
        }
        Ok(held)
    }
}

#[derive(Debug)]
pub enum Refusal {
    Changed,
    Exists,
    ReadOnly(Act),
    Unreadable(io::Error),
    Io(Failed),
    /// The history has a fault, and these words would be gone for good.
    NotKept(FileFault),
}

impl Refusal {
    pub fn words(&self, path: &Path) -> String {
        match self {
            Self::Changed => format!(
                "{} changed on disk. No outside edit was replaced.",
                shown(path)
            ),
            Self::Exists => format!("{} already exists. No file was replaced.", shown(path)),
            Self::ReadOnly(act) => FileFault::read_only(*act, path).message(),
            Self::Unreadable(error) => FileFault::read(path, error).message(),
            Self::Io(failed) => failed.fault(path).message(),
            Self::NotKept(fault) => history::not_kept(path, fault),
        }
    }

    pub fn missing(&self) -> bool {
        matches!(self, Self::Unreadable(error) if error.kind() == io::ErrorKind::NotFound)
    }

    pub fn changed(&self) -> bool {
        matches!(self, Self::Changed | Self::Exists) || self.missing()
    }

    pub fn fault(&self, path: impl AsRef<Path>) -> Option<FileFault> {
        match self {
            Self::Changed | Self::Exists => None,
            Self::ReadOnly(act) => Some(FileFault::read_only(*act, path)),
            Self::Unreadable(error) => Some(FileFault::read(path, error)),
            Self::Io(failed) => Some(failed.fault(path)),
            Self::NotKept(fault) => Some(fault.clone()),
        }
    }

    fn io(act: Act, error: io::Error) -> Self {
        Self::Io(Failed::new(act)(error))
    }
}

/// Only for messages. Checks and writes always take the original path.
fn display_path<'a>(path: &'a Path, folder: Option<&Path>) -> &'a Path {
    folder
        .and_then(|root| path.strip_prefix(root).ok())
        .unwrap_or(path)
}

pub fn not_saved_because(fault: &FileFault) -> String {
    format!("Not saved. {}. {}", fault.cause(), fault.recovery())
}

/// The bytes at `path` while it holds the words that Splat left there. An Undo gives them to its
/// write, so other line endings stop nothing, and a change after this look stops the write.
pub fn held(path: &Path, words: Option<&[u8]>) -> Written<Option<Vec<u8>>> {
    let print = words.map(Print::of);
    let bytes = print
        .as_ref()
        .map_or(Seen::Absent, Seen::Print)
        .check(path)?;
    Ok(words.map(|_| bytes))
}

/// Whether `path` still holds the words that Splat left there.
pub fn holds(path: &Path, words: Option<&[u8]>) -> Written {
    held(path, words).map(drop)
}

pub type Written<T = ()> = Result<T, Refusal>;

/// The file went away between the read and the write: for one file, that is a change.
fn one_file(refusal: Refusal) -> Refusal {
    match refusal.missing() {
        true => Refusal::Changed,
        false => refusal,
    }
}

/// What an action does with the words that it takes away, before it takes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Loss {
    /// The history keeps them. An ordinary save goes on when it cannot, and the DM hears of the
    /// fault. A removal for good stops.
    Keep,
    /// The history keeps them, or the action stops: an Undo, or a chosen overwrite.
    KeepOrStop,
    /// The same bytes are in another file.
    Copied,
}

impl Loss {
    fn keep(self, old: &[Old<'_>], for_good: bool) -> Result<(), FileFault> {
        match (self, history::keep(old)) {
            (Self::Keep, Err(_)) if !for_good => Ok(()),
            (_, kept) => kept,
        }
    }
}

pub fn write(path: &Path, expected: Option<&[u8]>, after: &[u8]) -> Written {
    replace(path, expected.into(), Some(after), None, Loss::Keep).map(drop)
}

pub fn replace_seen(path: &Path, seen: &Print, after: &[u8]) -> Written {
    replace(path, Seen::Print(seen), Some(after), None, Loss::Keep).map(drop)
}

/// The DM chose to replace the version that they saw.
pub fn overwrite_seen(path: &Path, seen: &Print, after: &[u8]) -> Written {
    replace(path, Seen::Print(seen), Some(after), None, Loss::KeepOrStop).map(drop)
}

pub fn remove_read(path: &Path, read: &[u8]) -> Written<Vec<u8>> {
    replace(path, Seen::Bytes(read), None, None, Loss::Keep)
}

/// The last step of a move by copy: `copy` has the same bytes, whole. The earlier versions go with
/// them, as in `move_new`.
pub fn remove_copied(path: &Path, copy: &Path, copied: &[u8]) -> Written<Vec<u8>> {
    let gone = replace(path, Seen::Bytes(copied), None, None, Loss::Copied)?;
    history::moved(path, copy);
    Ok(gone)
}

/// Read the reviewed file for a move. Removal must still check the bytes it copied.
pub fn read_for_removal(path: &Path, seen: &Print) -> Written<Vec<u8>> {
    Seen::Print(seen).check_change(path, None)
}

/// Take back a file that Splat just made, while it holds what Splat wrote. To delete saved words,
/// use `NoteDeletion`.
pub fn remove_untouched_creation(path: &Path, written: &Print) -> Written {
    replace(path, Seen::Print(written), None, None, Loss::Keep).map(drop)
}

/// A file in the Trash that can go back to its place.
#[derive(Debug)]
pub struct Trashed {
    from: PathBuf,
    slot: trash::Slot,
    print: Print,
}

impl Trashed {
    pub fn path(&self) -> &Path {
        &self.from
    }
}

pub fn trash_seen(path: &Path, seen: &Print, bin: &trash::Bin) -> Written<Option<Trashed>> {
    let trashed = |slot| Trashed {
        from: path.to_owned(),
        slot,
        print: *seen,
    };
    discard(path, Seen::Print(seen), bin).map(|slot| slot.map(trashed))
}

pub fn take_back(trashed: &Trashed) -> Result<(), Refusal> {
    let (file, seen) = (trashed.slot.file.as_path(), Seen::Print(&trashed.print));
    match seen.check(file) {
        // The DM took it out of the Trash by hand.
        Err(reason) if reason.missing() && seen.check(&trashed.from).is_ok() => {}
        Err(reason) => return Err(reason),
        Ok(_) => move_new(file, &trashed.from).map_err(|error| match error.kind() {
            io::ErrorKind::AlreadyExists => Refusal::Exists,
            _ => Refusal::io(Act::Save, error),
        })?,
    }
    trashed.slot.forget();
    sync_parent(&trashed.from);
    Ok(())
}

/// To the Trash if there is one, else for good.
pub fn discard(path: &Path, seen: Seen<'_>, bin: &trash::Bin) -> Written<Option<trash::Slot>> {
    seen.check(path).map_err(one_file)?;
    let slot = bin.slot(path).map_err(|e| Refusal::io(Act::Trash, e))?;
    let into = slot.as_ref().map(|slot| slot.file.as_path());
    if let Err(refusal) = replace(path, seen, None, into, Loss::Keep) {
        slot.iter().for_each(trash::Slot::forget);
        return Err(refusal);
    }
    into.map(sync_parent);
    Ok(slot)
}

pub fn create(path: &Path, bytes: &[u8]) -> io::Result<()> {
    create_dated(path, bytes, None)
}

/// A whole new file waiting for its owner to accept it. Dropping it cancels the write.
pub struct Creation {
    path: PathBuf,
    temp: TempPath,
    print: Print,
}

impl Creation {
    pub fn prepare(path: &Path, bytes: &[u8]) -> io::Result<Self> {
        Ok(Self {
            path: path.to_owned(),
            temp: staged(path, bytes)?.into_temp_path(),
            print: Print::of(bytes),
        })
    }

    /// Keep what Undo needs, without reading a large file again.
    pub fn publish(self) -> Result<(PathBuf, Print), FileFault> {
        publish(&self.path, self.temp, Side::Print(self.print))
            .map_err(|error| FileFault::write(&self.path, &error))?;
        Ok((self.path, self.print))
    }
}

#[allow(
    clippy::disallowed_methods,
    reason = "the one creation of a new campaign file: a no-clobber rename"
)]
fn publish(path: &Path, temp: TempPath, after: Side<'_>) -> io::Result<()> {
    temp.persist_noclobber(path).map_err(|e| e.error)?;
    counted(path, Side::Absent, after);
    Ok(())
}

pub fn create_dated(path: &Path, bytes: &[u8], modified: Option<SystemTime>) -> io::Result<()> {
    let temp = staged(path, bytes)?;
    if let Some(at) = modified {
        temp.as_file().set_modified(at)?;
    }
    publish(path, temp.into_temp_path(), Side::Bytes(bytes))
}

pub fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    rename_new(from, to)?;
    history::moved(from, to);
    counted(from, Side::Unknown, Side::Absent);
    counted(to, Side::Absent, Side::Unknown);
    Ok(())
}

/// A rename that never replaces a file.
#[allow(
    clippy::disallowed_methods,
    reason = "the no-clobber rename of the moves of this module"
)]
fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        use rustix::{
            fs::{CWD, RenameFlags, renameat_with},
            io::Errno,
        };
        match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
            // Some network and FUSE mounts know no such rename: look first, then rename.
            Err(Errno::INVAL | Errno::NOSYS | Errno::OPNOTSUPP)
                if fs::symlink_metadata(to).is_err() =>
            {
                fs::rename(from, to)
            }
            moved => Ok(moved?),
        }
    }
    #[cfg(not(target_os = "linux"))]
    Err(io::Error::other(format!("{from:?} cannot move to {to:?}.")))
}

fn counted(path: &Path, before: Side<'_>, after: Side<'_>) {
    completed(path);
    changed(&Changed {
        path,
        before,
        after,
    });
}

fn replace(
    path: &Path,
    expected: Seen<'_>,
    after: Option<&[u8]>,
    into: Option<&Path>,
    loss: Loss,
) -> Result<Vec<u8>, Refusal> {
    let (before, staged) = stage(path, expected, after).map_err(one_file)?;
    // A recording is too large to read, and a new file takes nothing.
    if loss != Loss::Copied && matches!(expected, Seen::Bytes(_) | Seen::Print(_)) {
        let before = before.as_slice();
        let for_good = after.is_none() && into.is_none();
        loss.keep(
            &[Old {
                path,
                before,
                after,
            }],
            for_good,
        )
        .map_err(Refusal::NotKept)?;
    }
    let held = commit(path, expected, staged, into).map_err(one_file)?;
    completed(path);
    sync_parent(path);
    Ok(held)
}

/// Files that Splat wrote in one action, for its Undo.
#[derive(Clone, Debug)]
pub struct FileAct<B = Option<Vec<u8>>, A = Option<Vec<u8>>> {
    files: Vec<Change<B, A>>,
    receipts: Vec<Receipt>,
}

impl<B: PartialEq, A: PartialEq> PartialEq for FileAct<B, A> {
    fn eq(&self, other: &Self) -> bool {
        self.files == other.files
    }
}

impl<B: Eq, A: Eq> Eq for FileAct<B, A> {}

impl<B, A> FileAct<B, A> {
    /// The act of files that hold their new words already.
    pub fn completed(files: Vec<Change<B, A>>) -> Self {
        let receipts = files.iter().map(|file| Receipt::watch(&file.path));
        Self {
            receipts: receipts.collect(),
            files,
        }
    }

    /// Splat wrote one of the files again.
    pub fn superseded(&self) -> bool {
        self.receipts.iter().any(Receipt::ended)
    }

    pub fn files(&self) -> &[Change<B, A>] {
        &self.files
    }

    pub fn join(&mut self, other: Self) {
        self.files.extend(other.files);
        self.receipts.extend(other.receipts);
    }
}

impl<B: FileBytes, A: FileBytes> FileAct<B, A> {
    pub fn write(files: Vec<Change<B, A>>) -> Result<Self, String> {
        apply(&files)?;
        Ok(Self::completed(files))
    }

    /// Each file that Splat cannot find as this action left it.
    fn faults(&self) -> impl Iterator<Item = (&Path, Refusal)> {
        self.files.iter().filter_map(|file| {
            let why = holds(&file.path, file.after.bytes()).err()?;
            Some((file.path.as_path(), why))
        })
    }

    pub fn changed_file(&self) -> Option<&Path> {
        let mut faults = self.faults();
        Some(faults.find(|(_, why)| why.changed())?.0)
    }

    /// A file with new words that Splat itself saved after this act.
    pub fn saved_since(&self) -> Option<&Path> {
        let again = self.files.iter().zip(&self.receipts);
        let mut again = again.filter(|(_, receipt)| receipt.ended());
        let changed = |file: &Change<B, A>| {
            holds(&file.path, file.after.bytes()).is_err_and(|why| why.changed())
        };
        Some(&again.find(|(file, _)| changed(file))?.0.path)
    }

    pub fn verify(&self) -> Result<(), String> {
        self.verify_relative_to(None)
    }

    /// Check before undoing a related action in another file. The write checks again.
    pub fn verify_undo(&self) -> Result<(), String> {
        self.check_receipts()?;
        for file in &self.files {
            let print = file.after.bytes().map(Print::of);
            let seen = print.as_ref().map_or(Seen::Absent, Seen::Print);
            seen.check_change(&file.path, file.before.bytes())
                .map_err(|why| why.words(&file.path))?;
        }
        Ok(())
    }

    /// Name a failed file as it appears in the caller's folder.
    pub fn verify_relative_to(&self, folder: Option<&Path>) -> Result<(), String> {
        match self.faults().next() {
            Some((path, why)) => Err(why.words(display_path(path, folder))),
            None => Ok(()),
        }
    }

    /// A later write of Splat ends the Undo of words. A removed file can come back as long as its
    /// path is free: the act holds the only copy of its words.
    pub fn check_receipts(&self) -> Result<(), String> {
        self.check_receipts_except(None)
    }

    fn check_receipts_except(&self, restored: Option<&Path>) -> Result<(), String> {
        let mut files = self.files.iter().zip(&self.receipts);
        let again = files.find(|(file, at)| {
            file.after.bytes().is_some()
                && at.ended()
                && !(Some(file.path.as_path()) == restored && file.before.bytes().is_some())
        });
        if let Some((file, _)) = again {
            return Err(Refusal::Changed.words(&file.path));
        }
        Ok(())
    }

    pub fn undo(&self) -> Result<(), String> {
        self.check_receipts()?;
        self.write_back(None)
    }

    fn write_back(&self, folder: Option<&Path>) -> Result<(), String> {
        let back = self.files.iter().rev().map(|file| {
            let before = held(&file.path, file.after.bytes());
            Ok(Change {
                path: file.path.clone(),
                before: before.map_err(|why| why.words(display_path(&file.path, folder)))?,
                after: file.before.bytes(),
            })
        });
        let back = back.collect::<Result<Vec<_>, String>>()?;
        apply_into(&back, &mut [], folder, Loss::KeepOrStop)
    }
}

impl<T: FileBytes> FileAct<T, T> {
    /// Undo or redo the whole change. Only the words (or absence) at each path
    /// decide whether it is safe. Receipts tell readers when to look again.
    pub fn swap(&mut self) -> Result<(), String> {
        self.swap_relative_to(None)
    }

    /// As in `verify_relative_to`, the folder only affects error messages.
    pub fn swap_relative_to(&mut self, folder: Option<&Path>) -> Result<(), String> {
        self.write_back(folder)?;
        self.files.reverse();
        for file in &mut self.files {
            std::mem::swap(&mut file.before, &mut file.after);
        }
        *self = Self::completed(std::mem::take(&mut self.files));
        Ok(())
    }
}

/// A delete command belongs to the file the DM saw. A failed move to Trash
/// must never turn into permission to remove the file in place.
#[derive(Clone, Debug)]
pub struct NoteDeletion {
    path: PathBuf,
    seen: Print,
    destination: Destination,
}

#[derive(Clone, Debug)]
enum Destination {
    Trash(trash::Bin),
    Ask,
    Permanent,
}

impl NoteDeletion {
    pub fn new(path: &Path, seen: Print) -> Self {
        let bin = trash::Bin::of(path.parent().unwrap_or(path));
        let destination = if bin.is_trash() {
            Destination::Trash(bin)
        } else {
            Destination::Ask
        };
        Self {
            path: path.to_owned(),
            seen,
            destination,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn permanent(&self) -> bool {
        !matches!(self.destination, Destination::Trash(_))
    }

    pub fn needs_confirmation(&self) -> bool {
        matches!(self.destination, Destination::Ask)
    }

    /// Only after answering the question about this path and version.
    pub fn confirmed(mut self) -> Self {
        if matches!(self.destination, Destination::Ask) {
            self.destination = Destination::Permanent;
        }
        self
    }

    /// For Redo. A permanent deletion was approved for one attempt only, so the DM gives the
    /// normal `command` again. `file` is its name on the page.
    pub fn again(self, command: &str, file: impl std::fmt::Display) -> Result<Self, String> {
        if self.needs_confirmation() {
            return Err(format!(
                "This disk has no Trash. Choose {command} again to confirm removal of {file}."
            ));
        }
        Ok(self)
    }

    pub fn delete(&self, path: &Path, seen: &Print) -> Result<DeletedNote, String> {
        self.delete_with(path, seen, Vec::new())
    }

    /// World rewrites links and removes their target last, in the same batch.
    pub fn delete_with(
        &self,
        path: &Path,
        seen: &Print,
        edits: Vec<Change>,
    ) -> Result<DeletedNote, String> {
        if path != self.path || seen != &self.seen {
            return Err(Refusal::Changed.words(&self.path));
        }
        let before = Seen::Print(seen)
            .check(path)
            .map_err(|why| one_file(why).words(path))?;
        let note = Change {
            path: path.into(),
            before: Some(before),
            after: None,
        };
        let (_, mut gone) = Self::delete_batch(edits, vec![note], std::slice::from_ref(self))?;
        Ok(gone.pop().expect("one deletion"))
    }

    /// All edits and removals commit together. Each removal has its own
    /// destination and Undo, independent of the edits and the other notes.
    pub fn delete_batch(
        mut edits: Vec<Change>,
        notes: Vec<Change>,
        plans: &[Self],
    ) -> Result<(FileAct, Vec<DeletedNote>), String> {
        if notes.len() != plans.len() || edits.iter().any(|edit| edit.after.is_none()) {
            return Err("Check the files to delete and try again.".into());
        }
        let count = edits.len();
        edits.extend(notes);
        let mut slots = Vec::with_capacity(plans.len());
        let reserve = edits[count..]
            .iter()
            .zip(plans)
            .try_for_each(|(note, plan)| {
                if note.after.is_some()
                    || note.path != plan.path
                    || note.before.as_deref().map(Print::of) != Some(plan.seen)
                {
                    return Err(Refusal::Changed.words(&plan.path));
                }
                slots.push(Reservation {
                    slot: plan.slot()?,
                    moved: false,
                });
                Ok(())
            });
        if let Err(why) = reserve.and_then(|()| apply_into(&edits, &mut slots, None, Loss::Keep)) {
            // Keep the Trash record if a rollback could not put the file back.
            for reservation in slots {
                if let Some(slot) = reservation.slot
                    && (!reservation.moved || matches!(slot.file.try_exists(), Ok(false)))
                {
                    slot.forget();
                }
            }
            return Err(why);
        }
        let deleted = edits
            .drain(count..)
            .zip(slots)
            .map(|(note, slot)| {
                let slot = slot.slot.and_then(|slot| {
                    sync_parent(&slot.file);
                    Some((Identity::of(&slot.file).ok()?, slot))
                });
                DeletedNote {
                    act: FileAct::completed(vec![note]),
                    slot,
                }
            })
            .collect();
        Ok((FileAct::completed(edits), deleted))
    }

    fn slot(&self) -> Result<Option<trash::Slot>, String> {
        match &self.destination {
            Destination::Trash(bin) => bin
                .slot(&self.path)
                .map_err(|error| Refusal::io(Act::Trash, error).words(&self.path)),
            Destination::Permanent => Ok(None),
            Destination::Ask => Err("This disk has no Trash. Confirm the deletion first.".into()),
        }
    }
}

/// Undo keeps its own bytes, even if the desktop empties the Trash.
#[derive(Debug)]
pub struct DeletedNote {
    act: FileAct,
    slot: Option<(Identity, trash::Slot)>,
}

impl DeletedNote {
    pub fn act(&self) -> &FileAct {
        &self.act
    }

    pub fn undo(&self) -> Result<(), String> {
        self.act.undo()?;
        self.clear_trash();
        Ok(())
    }

    /// The caller puts the bytes back: in a folder that moved, or with the time of the file.
    pub fn undo_by<E>(&self, write: impl FnOnce(&[u8]) -> Result<(), E>) -> Result<(), E> {
        write(self.act.files()[0].before.as_deref().expect("deleted file"))?;
        self.clear_trash();
        Ok(())
    }

    pub fn path(&self) -> &Path {
        &self.act.files()[0].path
    }

    pub fn undo_with(&self, mut edits: Vec<Change>) -> Result<(), String> {
        let note = &self.act.files()[0];
        edits.insert(
            0,
            Change {
                path: note.path.clone(),
                before: None,
                after: note.before.clone(),
            },
        );
        apply_into(&edits, &mut [], None, Loss::KeepOrStop)?;
        self.clear_trash();
        Ok(())
    }

    fn clear_trash(&self) {
        if let Some((identity, slot)) = &self.slot
            && Identity::of(&slot.file).ok().as_ref() == Some(identity)
            && let Some(bytes) = self.act.files()[0].before.as_deref()
            && remove_copied(&slot.file, self.path(), bytes).is_ok()
        {
            slot.forget();
        }
    }
}

impl<B: FileBytes> FileAct<B, String> {
    pub fn save(path: &Path, before: B, after: &str) -> Written<Self> {
        write(path, before.bytes(), after.as_bytes()).map(|()| {
            Self::completed(vec![Change {
                path: path.into(),
                before,
                after: after.into(),
            }])
        })
    }
}

impl FileAct<String, String> {
    /// Undo of one file that may have a new name now.
    pub fn restore_at(&self, path: &Path) -> Option<Written> {
        let [file] = self.files.as_slice() else {
            return None;
        };
        if self.superseded() {
            return Some(Err(Refusal::Changed));
        }
        let now = held(path, file.after.bytes()).map_err(one_file);
        let back = Some(file.before.as_bytes());
        Some(now.and_then(|now| {
            let now = now.as_deref().into();
            replace(path, now, back, None, Loss::KeepOrStop).map(drop)
        }))
    }
}

impl FileAct<Option<String>, String> {
    /// Several copies can update links in the same host. Undoing the later one
    /// restores the earlier host words. A new file still needs its own receipt.
    pub fn undo_linked_copy(&self, host: &Path) -> Result<(), String> {
        self.check_receipts_except(Some(host))?;
        self.write_back(None)
    }

    /// The same action, when it replaced one file that was there.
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
            receipts: self.receipts.clone(),
        })
    }
}

/// All of the files, or none of them.
pub fn apply<B: FileBytes, A: FileBytes>(changes: &[Change<B, A>]) -> Result<(), String> {
    apply_into(changes, &mut [], None, Loss::Keep)
}

struct Reservation {
    slot: Option<trash::Slot>,
    moved: bool,
}

/// The last changes remove notes, one per reserved destination.
fn apply_into<B: FileBytes, A: FileBytes>(
    changes: &[Change<B, A>],
    slots: &mut [Reservation],
    folder: Option<&Path>,
    loss: Loss,
) -> Result<(), String> {
    let mut paths = BTreeSet::new();
    let mut files = Vec::new();
    for change in changes {
        let path = &change.path;
        if !paths.insert(path) {
            let file = shown(display_path(path, folder));
            return Err(format!("{file} occurs twice in this save."));
        }
        let before = change.before.bytes();
        let after = change.after.bytes();
        let checked = Seen::from(before).check_change(path, after);
        checked.map_err(|refusal| refusal.words(display_path(path, folder)))?;
        files.push((path.as_path(), before.is_none(), after));
    }
    let staged = stage_all(&files, folder)?;
    let start = changes.len() - slots.len();
    let moved = moves(changes);
    let old = changes.iter().filter_map(|change| {
        Some(Old {
            path: &change.path,
            before: change.before.bytes()?,
            after: change.after.bytes(),
        })
    });
    let old = old.filter(|old| !moved.contains_key(old.path));
    let for_good = changes.iter().enumerate().any(|(index, change)| {
        let trash = index
            .checked_sub(start)
            .and_then(|at| slots[at].slot.as_ref());
        let goes = change.before.bytes().is_some() && change.after.bytes().is_none();
        goes && trash.is_none() && !moved.contains_key(change.path.as_path())
    });
    loss.keep(&old.collect::<Vec<_>>(), for_good)
        .map_err(|fault| format!("Nothing changed. {}", fault.message()))?;
    for (index, (change, temp)) in changes.iter().zip(staged).enumerate() {
        let reservation = index.checked_sub(start).map(|at| &mut slots[at]);
        let into = reservation
            .as_ref()
            .and_then(|r| r.slot.as_ref())
            .map(|s| s.file.as_path());
        let written = commit(&change.path, change.before.bytes().into(), temp, into);
        let Err(refusal) = written else {
            if let Some(reservation) = reservation {
                reservation.moved = true;
            }
            continue;
        };
        let mut words = refusal.words(display_path(&change.path, folder));
        for (at, done) in changes[..index].iter().enumerate().rev() {
            // Restore the original file without replacing a new arrival. If the
            // desktop emptied the Trash, the ordinary rollback still has its bytes.
            if let Some(index) = at.checked_sub(start)
                && let Some(slot) = &slots[index].slot
                && Seen::from(done.before.bytes()).check(&slot.file).is_ok()
                && rename_new(&slot.file, &done.path).is_ok()
            {
                changed(&Changed {
                    path: &done.path,
                    before: Side::Absent,
                    after: done.before.bytes().map_or(Side::Unknown, Side::Bytes),
                });
                continue;
            }
            let now = done.after.bytes().into();
            let back = stage(&done.path, now, done.before.bytes())
                .and_then(|(_, temp)| commit(&done.path, now, temp, None));
            if let Err(why) = back {
                let why = why.words(display_path(&done.path, folder));
                words.push_str(&format!(" Rollback needs repair: {why}"));
            }
        }
        return Err(words);
    }
    for change in changes {
        if change.before.bytes().is_some() || change.after.bytes().is_some() {
            completed(&change.path);
        }
    }
    for (from, to) in moved {
        history::moved(from, to);
    }
    let folders: BTreeSet<_> = paths.iter().filter_map(|path| path.parent()).collect();
    for folder in folders {
        let _ = sync_folder(folder);
    }
    Ok(())
}

/// The files that get a new name: one change makes the file, and another one removes the same bytes.
fn moves<B: FileBytes, A: FileBytes>(changes: &[Change<B, A>]) -> BTreeMap<&Path, &Path> {
    let made = changes
        .iter()
        .filter(|change| change.before.bytes().is_none());
    let made = made.filter_map(|change| Some((change.after.bytes()?, change.path.as_path())));
    let made: HashMap<_, _> = made.collect();
    let gone = changes
        .iter()
        .filter(|change| change.after.bytes().is_none());
    gone.filter_map(|change| Some((change.path.as_path(), *made.get(change.before.bytes()?)?)))
        .collect()
}

pub fn sync_folder(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    fs::File::open(path).and_then(|file| file.sync_all())?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn sync_parent(path: &Path) {
    let _ = path.parent().map(sync_folder);
}

fn staged(path: &Path, bytes: &[u8]) -> io::Result<NamedTempFile> {
    let folder = path
        .parent()
        .ok_or_else(|| io::Error::other("Missing parent folder."))?;
    let mut temp = tempfile::Builder::new();
    let mut temp = temp.prefix(".").suffix(".splat-swap").tempfile_in(folder)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    Ok(temp)
}

/// A new version of a file, whole and beside it, and its bytes.
type Staged<'a> = Option<(TempPath, &'a [u8])>;

/// The bytes that are there, and the new version.
fn stage<'a>(
    path: &Path,
    expected: Seen<'_>,
    after: Option<&'a [u8]>,
) -> Result<(Vec<u8>, Staged<'a>), Refusal> {
    let before = expected.check_change(path, after)?;
    let staged = beside(path, matches!(expected, Seen::Absent), after)?;
    Ok((before, staged))
}

fn beside<'a>(path: &Path, absent: bool, after: Option<&'a [u8]>) -> Result<Staged<'a>, Refusal> {
    let Some(bytes) = after else {
        return Ok(None);
    };
    if let (true, Some(folder)) = (absent, path.parent()) {
        fs::create_dir_all(folder).map_err(|error| Refusal::io(Act::Save, error))?;
    }
    let temp = staged(path, bytes).map_err(|error| Refusal::io(Act::Save, error))?;
    Ok(Some((temp.into_temp_path(), bytes)))
}

/// The new versions of all the files, each beside its file and confirmed by the disk. A disk confirms
/// many files at the same time about as fast as one, so a large batch has up to 32 writers. Each one
/// has one file open at a time. No file moves here.
fn stage_all<'a>(
    files: &[(&Path, bool, Option<&'a [u8]>)],
    folder: Option<&Path>,
) -> Result<Vec<Staged<'a>>, String> {
    const WRITERS: usize = 32;
    let some = |files: &[(&Path, bool, Option<&'a [u8]>)]| {
        let staged = files.iter().map(|&(path, absent, after)| {
            beside(path, absent, after).map_err(|refusal| refusal.words(display_path(path, folder)))
        });
        staged.collect::<Result<Vec<_>, _>>()
    };
    let part = files.len().div_ceil(WRITERS).max(4);
    if files.len() <= part {
        return some(files);
    }
    std::thread::scope(|scope| {
        let parts = files.chunks(part);
        let parts: Vec<_> = parts.map(|part| scope.spawn(move || some(part))).collect();
        let mut staged = Vec::new();
        for part in parts {
            let part = part.join();
            staged.extend(part.unwrap_or_else(|panic| std::panic::resume_unwind(panic))?);
        }
        Ok(staged)
    })
}

/// Compare, then rename at once. Answers the bytes that were there.
#[allow(
    clippy::disallowed_methods,
    reason = "the one replacement of a campaign file, after its compare"
)]
fn commit(
    path: &Path,
    expected: Seen<'_>,
    staged: Staged<'_>,
    into: Option<&Path>,
) -> Result<Vec<u8>, Refusal> {
    #[cfg(test)]
    tests::before_move(path);
    let after = staged.as_ref().map(|(_, bytes)| *bytes);
    let held = expected.check_change(path, after)?;
    let absent = matches!(expected, Seen::Absent);
    let (act, moved) = match (staged, into) {
        (None, _) if absent => return Ok(held),
        (Some((temp, _)), _) if absent => {
            (Act::Save, temp.persist_noclobber(path).map_err(|e| e.error))
        }
        (Some((temp, _)), _) => (Act::Save, temp.persist(path).map_err(|e| e.error)),
        (None, Some(into)) => (Act::Trash, rename_new(path, into)),
        (None, None) => (Act::Delete, fs::remove_file(path)),
    };
    moved.map_err(|error| Refusal::io(act, error))?;
    let before = match expected {
        Seen::Absent => Side::Absent,
        Seen::Identity(_) => Side::Unknown,
        Seen::Bytes(_) | Seen::Print(_) => Side::Bytes(&held),
    };
    changed(&Changed {
        path,
        before,
        after: after.map_or(Side::Absent, Side::Bytes),
    });
    Ok(held)
}

#[cfg(any(test, feature = "test-support"))]
pub mod outside {
    use std::{io, path::Path};

    #[allow(
        clippy::disallowed_methods,
        reason = "test builds only: a fixture or an outside change, never a write of Splat"
    )]
    pub fn write(path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> io::Result<()> {
        std::fs::write(path, bytes)
    }

    pub fn create(path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> io::Result<()> {
        std::fs::create_dir_all(path.as_ref().parent().unwrap())?;
        write(path, bytes)
    }

    #[allow(
        clippy::disallowed_methods,
        reason = "test builds only: another program gives a file a new name"
    )]
    pub fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
        std::fs::rename(from, to)
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static UNREADABLE: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

#[cfg(any(test, feature = "test-support"))]
pub fn fail_read(path: Option<&Path>) {
    UNREADABLE.with(|slot| slot.replace(path.map(Path::to_owned)));
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;
    use std::{cell::RefCell, os::unix::fs::PermissionsExt};

    type Hook = Box<dyn FnMut(&Path)>;

    thread_local! {
        static HOOK: RefCell<Option<Hook>> = RefCell::new(None);
    }

    pub(super) fn before_move(path: &Path) {
        HOOK.with(|hook| {
            if let Some(hook) = hook.borrow_mut().as_mut() {
                hook(path);
            }
        });
    }

    fn with_hook<T>(hook: impl FnMut(&Path) + 'static, body: impl FnOnce() -> T) -> T {
        HOOK.with(|cell| *cell.borrow_mut() = Some(Box::new(hook)));
        let result = body();
        HOOK.with(|cell| *cell.borrow_mut() = None);
        result
    }

    fn sync_installs(path: &Path, bytes: &str) {
        let temp = path.with_extension("sync-tmp");
        fs::write(&temp, bytes).unwrap();
        fs::rename(&temp, path).unwrap();
    }

    fn names(dir: &Path) -> Vec<String> {
        let entries = fs::read_dir(dir).into_iter().flatten();
        let mut names: Vec<String> = entries
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    fn changed_on_disk<T>(outcome: Written<T>) -> bool {
        matches!(outcome, Err(Refusal::Changed))
    }

    #[test]
    fn a_batch_writes_all_of_its_files_or_none() {
        let dir = tempfile::tempdir().unwrap();
        let (first, second) = (dir.path().join("one.md"), dir.path().join("two.md"));
        let initial = FileAct::write(vec![Change::text(first.clone(), None, Some("one"))]).unwrap();
        fs::write(&second, "two").unwrap();
        let changes = [
            Change::text(first.clone(), Some("one"), Some("new one")),
            Change::text(second.clone(), Some("two"), Some("new two")),
        ];
        let permissions = fs::metadata(&second).unwrap().permissions();
        let locked = fs::Permissions::from_mode(0o444);
        fs::set_permissions(&second, locked.clone()).unwrap();
        let new = dir.path().join("new");
        let sibling = Change::text(new.join("three.md"), None, Some("three"));
        let why = apply(&[sibling, changes[1].clone()]).unwrap_err();
        assert!(why.contains("two.md is read only"), "{why}");
        assert!(!new.exists(), "no sibling was staged");
        assert_eq!(
            fs::metadata(&second).unwrap().permissions().mode() & 0o777,
            0o444
        );
        assert_eq!(fs::read(&second).unwrap(), b"two");
        fs::set_permissions(&second, permissions).unwrap();
        let target = second.clone();
        let applied = with_hook(
            move |path| {
                if path == target {
                    sync_installs(path, "DM's edit");
                }
            },
            || apply(&changes),
        );
        assert!(applied.unwrap_err().contains("two.md"));
        assert_eq!(fs::read_to_string(&first).unwrap(), "one");
        assert_eq!(fs::read_to_string(&second).unwrap(), "DM's edit");
        assert_eq!(names(dir.path()), ["one.md", "two.md"]);
        assert!(!initial.superseded(), "a refused batch ends no older Undo");
        initial.undo().unwrap();
        assert!(!first.exists());
        let mut a = FileAct::write(vec![Change::text(first.clone(), None, Some("one"))]).unwrap();
        assert!(initial.superseded() && initial.undo().is_err());
        let removed = Change::text(second.clone(), Some("DM's edit"), None);
        let mut b = FileAct::write(vec![changes[0].clone(), removed]).unwrap();
        let permissions = fs::metadata(&first).unwrap().permissions();
        fs::set_permissions(&first, locked).unwrap();
        assert!(b.swap().unwrap_err().contains("one.md is read only"));
        assert_eq!(fs::read(&first).unwrap(), b"new one");
        assert!(!second.exists(), "a refused Undo restores neither file");
        fs::set_permissions(&first, permissions).unwrap();
        for (step, one, two) in [
            (1, Some("one"), Some("DM's edit")),
            (0, None, Some("DM's edit")),
            (0, Some("one"), Some("DM's edit")),
            (1, Some("new one"), None),
        ] {
            [&mut a, &mut b][step].swap().unwrap();
            assert_eq!(fs::read_to_string(&first).ok().as_deref(), one);
            assert_eq!(fs::read_to_string(&second).ok().as_deref(), two);
        }
        // The words of a removed file come back after another file at its path came and went.
        let print = Print::of(b"Another one");
        fs::write(&second, "Another one").unwrap();
        let gone = NoteDeletion::new(&second, print)
            .confirmed()
            .delete(&second, &print)
            .unwrap();
        let later = FileAct::write(vec![Change::text(second.clone(), None, Some("later"))]);
        assert!(gone.undo().unwrap_err().contains("two.md"));
        assert_eq!(fs::read_to_string(&second).unwrap(), "later");
        later.unwrap().undo().unwrap();
        gone.undo().unwrap();
        assert_eq!(fs::read_to_string(&second).unwrap(), "Another one");
        fs::remove_file(&second).unwrap();
        fs::write(&first, "Outside edit").unwrap();
        assert!(b.swap().unwrap_err().contains("one.md"));
        assert_eq!(fs::read_to_string(&first).unwrap(), "Outside edit");
        assert!(!second.exists(), "the other file stays absent");
    }

    #[test]
    fn a_second_removal_can_stop_the_whole_save() {
        for (trash_first, trash) in [(false, false), (true, true), (true, false), (false, true)] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let [parent, first, second] = ["Arena.md", "A.md", "B.md"].map(|name| root.join(name));
            fs::write(&parent, "Arena").unwrap();
            fs::write(&first, "one").unwrap();
            fs::write(&second, "two").unwrap();
            let plan = |path: &Path, bytes: &[u8], use_trash: bool| {
                trash::set_test_trash(trash::TestTrash {
                    data: use_trash.then(|| root.to_owned()),
                    top: None,
                });
                NoteDeletion::new(path, Print::of(bytes)).confirmed()
            };
            let plans = [
                plan(&first, b"one", trash_first),
                plan(&second, b"two", trash),
            ];
            trash::set_test_trash(Default::default());
            let save = || {
                NoteDeletion::delete_batch(
                    vec![Change::text(parent.clone(), Some("Arena"), Some("Pit"))],
                    vec![
                        Change::text(first.clone(), Some("one"), None),
                        Change::text(second.clone(), Some("two"), None),
                    ],
                    &plans,
                )
            };
            let target = second.clone();
            let held = first.clone();
            let files = root.join("Trash/files");
            let failure = with_hook(
                move |path| {
                    if path == target {
                        assert!(!held.exists(), "the first removal committed");
                        if trash_first {
                            assert_eq!(names(&files), ["A.md"]);
                        }
                        if trash {
                            // The second move cannot reach its destination.
                            fs::create_dir(files.join("B.md")).unwrap();
                        } else {
                            sync_installs(path, "DM’s words");
                        }
                    }
                },
                save,
            );
            assert!(failure.unwrap_err().contains("B.md"));
            assert_eq!(fs::read_to_string(&parent).unwrap(), "Arena");
            assert_eq!(fs::read_to_string(&first).unwrap(), "one");
            assert_eq!(
                fs::read_to_string(&second).unwrap(),
                if trash { "two" } else { "DM’s words" }
            );
            if trash_first || trash {
                assert!(!root.join("Trash/files/A.md").exists());
                assert!(names(&root.join("Trash/info")).is_empty());
            }
        }
    }

    #[test]
    fn a_note_and_its_links_stay_together_when_trash_fails() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        let note = folder.join("Aryn.md");
        let link = folder.join("tavern.md");
        fs::write(&note, "Aryn").unwrap();
        fs::write(&link, "[[Aryn]]").unwrap();
        let seen = Print::of(b"Aryn");
        let plan = NoteDeletion::new(&note, seen);
        assert!(plan.permanent());
        assert!(plan.delete(&note, &seen).is_err());
        assert!(plan.confirmed().delete(&link, &seen).is_err());
        assert_eq!(fs::read_to_string(&note).unwrap(), "Aryn");

        trash::set_test_trash(trash::TestTrash {
            data: Some(folder.to_owned()),
            top: None,
        });
        let plan = NoteDeletion::new(&note, seen);
        trash::set_test_trash(Default::default());
        assert!(!plan.permanent());
        let target = note.clone();
        let remove = || {
            plan.delete_with(
                &note,
                &seen,
                vec![Change::text(link.clone(), Some("[[Aryn]]"), Some("Aryn"))],
            )
        };
        let refused = with_hook(
            move |path| {
                if path == target {
                    sync_installs(path, "Synced");
                }
            },
            remove,
        );
        assert!(refused.unwrap_err().contains("Aryn.md"));
        assert_eq!(fs::read_to_string(&note).unwrap(), "Synced");
        assert_eq!(fs::read_to_string(&link).unwrap(), "[[Aryn]]");
        assert!(names(&folder.join("Trash/info")).is_empty());
        assert!(names(&folder.join("Trash/files")).is_empty());

        fs::write(&note, "Aryn").unwrap();
        let deleted = remove().unwrap();
        let trashed = folder.join("Trash/files/Aryn.md");
        assert_eq!(fs::read_to_string(&trashed).unwrap(), "Aryn");
        fs::remove_file(&trashed).unwrap();
        deleted
            .undo_with(vec![Change::text(
                link.clone(),
                Some("Aryn"),
                Some("[[Aryn]]"),
            )])
            .unwrap();
        assert_eq!(fs::read_to_string(&note).unwrap(), "Aryn");
        assert_eq!(fs::read_to_string(&link).unwrap(), "[[Aryn]]");
    }

    #[test]
    fn a_large_batch_writes_all_of_its_files_or_none() {
        let dir = tempfile::tempdir().unwrap();
        let (folder, locked) = (dir.path().join("many"), dir.path().join("locked"));
        for folder in [&folder, &locked] {
            fs::create_dir_all(folder).unwrap();
        }
        // Each file has its own words, so a file with the words of another one shows.
        let words = |state: &str, n: usize| format!("{state} {n}");
        let mut many: Vec<_> = (0..200)
            .map(|n| (n, folder.join(format!("{n:03}.md"))))
            .map(|(n, path)| Change::text(path, Some(&words("old", n)), Some(&words("new", n))))
            .collect();
        many[120].path = locked.join("120.md");
        many.iter()
            .for_each(|c| fs::write(&c.path, c.before.as_ref().unwrap()).unwrap());
        let whole = |state: &str| {
            for (n, file) in many.iter().enumerate() {
                assert_eq!(fs::read_to_string(&file.path).unwrap(), words(state, n));
            }
            assert_eq!((names(&folder).len(), names(&locked).len()), (199, 1));
        };

        // The new version of one file cannot be written: no file moves.
        let mode = |mode| fs::set_permissions(&locked, fs::Permissions::from_mode(mode)).unwrap();
        mode(0o555);
        let moved = |_: &Path| panic!("a file moved");
        let refused = with_hook(moved, || apply(&many));
        mode(0o755);
        assert!(refused.unwrap_err().contains("120.md"));
        whole("old");

        // One file changes outside after the read: the 120 files before it go back.
        let target = many[120].path.clone();
        let outside = move |path: &Path| {
            if path == target {
                sync_installs(path, "DM's edit");
            }
        };
        let refused = with_hook(outside, || apply(&many));
        assert!(refused.unwrap_err().contains("120.md changed on disk."));
        assert_eq!(fs::read_to_string(&many[120].path).unwrap(), "DM's edit");
        fs::write(&many[120].path, words("old", 120)).unwrap();
        whole("old");
        apply(&many).unwrap();
        whole("new");
    }

    #[test]
    fn a_sync_between_the_check_and_the_move_keeps_its_words() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("Note.md");
        for after in [Some("Splat's words"), None] {
            fs::write(&note, "read").unwrap();
            let refused = with_hook(
                |path| sync_installs(path, "synced words"),
                || match after {
                    Some(after) => changed_on_disk(write(&note, Some(b"read"), after.as_bytes())),
                    None => changed_on_disk(remove_read(&note, b"read")),
                },
            );
            assert!(refused, "{after:?}");
            assert_eq!(fs::read_to_string(&note).unwrap(), "synced words");
            assert_eq!(names(dir.path()), ["Note.md"]);
        }
        let wav = dir.path().join("crash.wav");
        let lengths = wav::Lengths {
            riff: u32::from_le_bytes(*b"AAAA"),
            data_at: 16,
            data: u32::from_le_bytes(*b"BBBB"),
        };
        let repair = || wav::repair_lengths(&wav, |_| Ok(((), Some(lengths))));
        fs::write(&wav, "RIFF0000WAVEdata0000").unwrap();
        with_hook(|path| sync_installs(path, "synced bytes"), repair).unwrap();
        assert_eq!(fs::read_to_string(&wav).unwrap(), "synced bytes");
        fs::write(&wav, "RIFF0000WAVEdata0000").unwrap();
        repair().unwrap();
        assert_eq!(fs::read_to_string(&wav).unwrap(), "RIFFAAAAWAVEdataBBBB");
    }

    #[test]
    fn a_file_goes_to_the_trash_and_comes_back() {
        let dir = tempfile::tempdir().unwrap();
        let folder = fs::canonicalize(dir.path()).unwrap().join("Recordings");
        fs::create_dir_all(&folder).unwrap();
        let audio = folder.join("night 1.wav");
        let data = dir.path().join("home/share");
        let bin = |data: Option<&Path>, top: Option<&Path>| {
            trash::set_test_trash(trash::TestTrash {
                data: data.map(Path::to_owned),
                top: top.map(Path::to_owned),
            });
            let bin = trash::Bin::of(&folder);
            trash::set_test_trash(Default::default());
            bin
        };
        let (gone, kept) = (bin(None, None), bin(Some(&data), None));
        assert!(!gone.is_trash() && kept.is_trash());
        for bin in [&gone, &kept] {
            fs::write(&audio, "the recording").unwrap();
            let seen = Identity::of(&audio).unwrap();
            let refused = with_hook(
                |path| sync_installs(path, "another recording"),
                || changed_on_disk(discard(&audio, Seen::Identity(&seen), bin)),
            );
            assert!(refused && names(&data.join("Trash/files")).is_empty());
            assert_eq!(names(&data.join("Trash/info")), [""; 0]);
            let (seen, synced) = (Identity::of(&audio).unwrap(), folder.join("synced"));
            let time = fs::metadata(&audio).unwrap().modified().unwrap();
            fs::write(&synced, "ANOTHER RECORDING").unwrap();
            let file = fs::File::options().append(true).open(&synced).unwrap();
            file.set_modified(time).unwrap();
            fs::rename(&synced, &audio).unwrap();
            let twin = discard(&audio, Seen::Identity(&seen), bin);
            assert!(changed_on_disk(twin), "the same length and time");
            let seen = Identity::of(&audio).unwrap();
            assert!(discard(&audio, Seen::Identity(&seen), bin).is_ok());
            assert!(names(&folder).is_empty());
        }
        let info = fs::read_to_string(data.join("Trash/info/night 1.wav.trashinfo")).unwrap();
        let at = folder.display();
        assert!(info.starts_with(&format!(
            "[Trash Info]\nPath={at}/night%201.wav\nDeletionDate=20"
        )));
        fs::write(&audio, "the next recording").unwrap();
        let seen = Print::of(b"the next recording");
        let moved = trash_seen(&audio, &seen, &kept).unwrap();
        assert_eq!(
            names(&data.join("Trash/files")),
            ["night 1.2.wav", "night 1.wav"]
        );
        let moved = moved.unwrap();
        fs::write(&audio, "a new file").unwrap();
        assert!(matches!(take_back(&moved), Err(Refusal::Exists)));
        fs::remove_file(&audio).unwrap();
        take_back(&moved).unwrap();
        assert_eq!(fs::read_to_string(&audio).unwrap(), "the next recording");
        assert_eq!(names(&data.join("Trash/info")), ["night 1.wav.trashinfo"]);
        fs::remove_file(&audio).unwrap();
        let top = bin(None, folder.parent());
        fs::write(&audio, "on a second drive").unwrap();
        let seen = Print::of(b"on a second drive");
        discard(&audio, Seen::Print(&seen), &top).unwrap();
        let uid = rustix::process::getuid().as_raw();
        let info = format!(".Trash-{uid}/info/night 1.wav.trashinfo");
        let info = fs::read_to_string(dir.path().join(info)).unwrap();
        assert!(info.contains("\nPath=Recordings/night%201.wav\n"));
        let shared = dir.path().join(".Trash");
        for (mode, moved) in [(0o777, 0), (0o1777, 1)] {
            fs::create_dir_all(&shared).unwrap();
            fs::set_permissions(&shared, fs::Permissions::from_mode(mode)).unwrap();
            fs::write(&audio, "on a shared drive").unwrap();
            let seen = Print::of(b"on a shared drive");
            let top = bin(None, folder.parent());
            discard(&audio, Seen::Print(&seen), &top).unwrap();
            let files = names(&shared.join(format!("{uid}/files")));
            assert_eq!(
                files.len(),
                moved,
                "a Trash of all users has the sticky bit"
            );
        }
        let blocked = dir.path().join("blocked");
        fs::write(&blocked, "a file where the data folder would be").unwrap();
        assert!(!bin(Some(&blocked), None).is_trash());
    }

    #[test]
    fn a_write_replaces_and_removes_only_the_bytes_read() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["Note.md".to_owned(), format!("{}.md", "n".repeat(247))] {
            let note = dir.path().join(&name);
            write(&note, None, b"first").unwrap();
            let again = write(&note, None, b"again");
            assert!(matches!(again, Err(Refusal::Exists)));
            let permissions = fs::metadata(&note).unwrap().permissions();
            fs::set_permissions(&note, fs::Permissions::from_mode(0o444)).unwrap();
            let seen = Print::of(b"first");
            holds(&note, Some(b"first")).unwrap();
            assert!(changed_on_disk(write(&note, Some(b"other"), b"second")));
            let why = replace_seen(&note, &seen, b"second").unwrap_err();
            assert!(why.words(&note).contains("is read only"));
            assert!(
                remove_untouched_creation(&note, &seen)
                    .unwrap_err()
                    .words(&note)
                    .contains(&name)
            );
            assert_eq!(fs::read(&note).unwrap(), b"first");
            fs::set_permissions(&note, permissions).unwrap();
            write(&note, Some(b"first"), b"second").unwrap();
            assert_eq!(names(dir.path()), [name]);
            assert!(changed_on_disk(remove_read(&note, b"first")));
            let removed = remove_read(&note, b"second").unwrap();
            assert_eq!(removed, b"second");
            assert!(changed_on_disk(remove_read(&note, b"second")));
        }
        let run = dir.path().join("run.json");
        let seen = Print::of(b"A\r\n");
        fs::write(&run, "B\n").unwrap();
        assert!(changed_on_disk(remove_untouched_creation(&run, &seen)));
        fs::write(&run, "A\n").unwrap();
        assert!(changed_on_disk(remove_read(&run, b"A\r\n")));
        // An Undo looks at the words, and writes on the bytes of that look only.
        let now = held(&run, Some(b"A\r\n")).unwrap();
        fs::write(&run, "A\r\n").unwrap();
        assert!(changed_on_disk(write(&run, now.as_deref(), b"C\n")));
        assert!(changed_on_disk(holds(&run, Some(b"B\n"))));
        for one_file in [false, true] {
            let act = FileAct::save(&run, String::from("A\r\n"), "C\n").unwrap();
            fs::write(&run, "C\r\n").unwrap();
            match one_file {
                true => act.restore_at(&run).unwrap().unwrap(),
                false => act.undo().unwrap(),
            }
            assert_eq!(fs::read(&run).unwrap(), b"A\r\n");
        }
        fs::write(&run, "A\n").unwrap();
        remove_untouched_creation(&run, &seen).unwrap();
        assert!(!run.exists());
        let (new, other) = (dir.path().join("new.md"), dir.path().join("other.md"));
        create(&new, b"first").unwrap();
        fs::write(&other, "other words").unwrap();
        for taken in [create(&new, b"again"), move_new(&new, &other)] {
            assert_eq!(taken.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        }
        assert_eq!(fs::read_to_string(&new).unwrap(), "first");
        assert_eq!(fs::read_to_string(&other).unwrap(), "other words");
    }

    #[test]
    fn a_refused_note_in_a_new_folder_is_not_called_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        let note = Path::new("Creatures/Mist Cat.md");
        let mode =
            |mode| fs::set_permissions(dir.path(), fs::Permissions::from_mode(mode)).unwrap();
        mode(0o555);
        let refused = write(&dir.path().join(note), None, b"words");
        mode(0o755);
        let words = refused.unwrap_err().words(note);
        assert!(words.contains("save Creatures/Mist Cat.md"), "{words}");
    }
}
