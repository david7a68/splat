//! Every write of a campaign file: it replaces only the bytes that Splat read, writes the file
//! whole, and says why when it refuses.
use crate::changes::{Change as Changed, Receipt, Side, changed, completed};
use sha2::{Digest, Sha256};
pub use splat_content::file_fault::{Act, Failed};
use splat_content::file_fault::{FileFault, cause, shown};
use std::{
    collections::BTreeSet,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
pub mod owned;
#[cfg(target_os = "linux")]
mod swap;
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

/// The words of a file: a byte order mark and `\r\n` make no difference.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
pub struct Identity {
    len: u64,
    modified: Option<std::time::SystemTime>,
    node: Option<(u64, u64)>,
}

impl Identity {
    pub fn of(path: &Path) -> io::Result<Self> {
        let meta = fs::symlink_metadata(path)?;
        #[cfg(unix)]
        let node = {
            use std::os::unix::fs::MetadataExt;
            Some((meta.dev(), meta.ino()))
        };
        #[cfg(not(unix))]
        let node = None;
        Ok(Self {
            len: meta.len(),
            modified: meta.modified().ok(),
            node,
        })
    }
}

#[derive(Clone, Copy)]
enum Seen<'a> {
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
        let read = |path: &Path| fs::read(path).map_err(Refusal::Unreadable);
        let (held, same) = match self {
            Self::Absent => {
                return match fs::symlink_metadata(path) {
                    Ok(_) => Err(Refusal::Exists),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
                    Err(error) => Err(Refusal::Unreadable(error)),
                };
            }
            Self::Bytes(seen) => {
                let held = read(path)?;
                let same = held == seen;
                (held, same)
            }
            Self::Print(seen) => {
                let held = read(path)?;
                let same = Print::of(&held) == *seen;
                (held, same)
            }
            Self::Identity(seen) => {
                let now = Identity::of(path).map_err(Refusal::Unreadable)?;
                (Vec::new(), now == *seen)
            }
        };
        if same {
            Ok(held)
        } else {
            Err(Refusal::Changed)
        }
    }
}

#[derive(Debug)]
pub enum Refusal {
    Changed,
    Exists,
    Unreadable(io::Error),
    Io(Failed),
}

impl Refusal {
    pub fn words(&self, path: &Path) -> String {
        match self {
            Self::Changed => format!(
                "{} changed on disk. No outside edit was replaced.",
                shown(path)
            ),
            Self::Exists => FileFault::write(path, &io::ErrorKind::AlreadyExists.into()).message(),
            Self::Unreadable(error) => FileFault::read(path, error).message(),
            Self::Io(failed) => failed.fault(path).message(),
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
            Self::Unreadable(error) => Some(FileFault::read(path, error)),
            Self::Io(failed) => Some(failed.fault(path)),
        }
    }

    fn io(act: Act, error: io::Error) -> Self {
        Self::Io(Failed::new(act)(error))
    }
}

pub fn not_saved_because(fault: &FileFault) -> String {
    format!("Not saved. {}. {}", fault.cause(), fault.recovery())
}

/// Whether `path` still holds what Splat read there.
pub fn holds(path: &Path, expected: Option<&[u8]>) -> Result<(), Refusal> {
    Seen::from(expected).check(path).map(drop)
}

#[must_use]
#[derive(Debug)]
pub enum Written<T = ()> {
    Done(T),
    Refused(Refusal),
    NotRestored { kept: PathBuf, error: io::Error },
}

impl<T> Written<T> {
    pub fn map<U>(self, change: impl FnOnce(T) -> U) -> Written<U> {
        match self {
            Self::Done(value) => Written::Done(change(value)),
            Self::Refused(refusal) => Written::Refused(refusal),
            Self::NotRestored { kept, error } => Written::NotRestored { kept, error },
        }
    }

    pub fn words(&self, path: &Path) -> Option<String> {
        match self {
            Self::Done(_) => None,
            Self::Refused(refusal) => Some(refusal.words(path)),
            Self::NotRestored { kept, error } => Some(not_restored_words(path, kept, error)),
        }
    }

    pub fn done(self, path: &Path) -> Result<T, String> {
        let words = self.words(path);
        match self {
            Self::Done(value) => Ok(value),
            _ => Err(words.unwrap_or_default()),
        }
    }

    /// The file went away between the read and the write: for one file, that is a change.
    fn single(self) -> Self {
        match self {
            Self::Refused(refusal) if refusal.missing() => Self::Refused(Refusal::Changed),
            other => other,
        }
    }
}

pub fn not_restored_words(path: &Path, kept: &Path, error: &io::Error) -> String {
    format!(
        "{} changed on disk while Splat wrote it, and the other file could not go back. {} It is kept beside it as {}. Compare the two files.",
        shown(path),
        cause(error),
        shown(kept)
    )
}

pub fn write(path: &Path, expected: Option<&[u8]>, after: &[u8]) -> Written {
    replace(path, expected.into(), Some(after), None)
        .single()
        .map(drop)
}

pub fn replace_seen(path: &Path, seen: &Print, after: &[u8]) -> Written {
    replace(path, Seen::Print(seen), Some(after), None)
        .single()
        .map(drop)
}

pub fn remove_read(path: &Path, read: &[u8]) -> Written<Vec<u8>> {
    replace(path, Seen::Bytes(read), None, None).single()
}

pub fn remove_seen(path: &Path, seen: &Print) -> Written<Vec<u8>> {
    replace(path, Seen::Print(seen), None, None).single()
}

pub fn discard_seen(path: &Path, seen: &Print, bin: &trash::Bin) -> Written {
    discard(path, Seen::Print(seen), bin).map(drop)
}

pub fn discard_identified(path: &Path, seen: &Identity, bin: &trash::Bin) -> Written {
    discard(path, Seen::Identity(seen), bin).map(drop)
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
    discard(path, Seen::Print(seen), bin).map(|slot| {
        slot.map(|slot| Trashed {
            from: path.to_owned(),
            slot,
            print: *seen,
        })
    })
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

fn discard(path: &Path, seen: Seen<'_>, bin: &trash::Bin) -> Written<Option<trash::Slot>> {
    let slot = match bin.for_file(path) {
        Ok(None) => None,
        Ok(Some(trash)) => {
            if let Err(refusal) = seen.check(path) {
                return Written::Refused(refusal).single();
            }
            match trash.slot(path) {
                Ok(slot) => Some(slot),
                Err(error) => return Written::Refused(Refusal::io(Act::Trash, error)),
            }
        }
        Err(error) => return Written::Refused(Refusal::io(Act::Trash, error)),
    };
    let into = slot.as_ref().map(|slot| slot.file.as_path());
    let written = replace(path, seen, None, into).single();
    match (&written, &slot) {
        (Written::Done(_), Some(slot)) => sync_parent(&slot.file),
        (Written::NotRestored { kept, .. }, Some(slot)) if *kept == slot.file => {}
        (_, Some(slot)) => slot.forget(),
        (_, None) => {}
    }
    written.map(|_| slot)
}

pub fn create(path: &Path, bytes: &[u8]) -> io::Result<()> {
    create_dated(path, bytes, None)
}

#[allow(
    clippy::disallowed_methods,
    reason = "the one creation of a new campaign file: a no-clobber rename"
)]
pub fn create_dated(
    path: &Path,
    bytes: &[u8],
    modified: Option<std::time::SystemTime>,
) -> io::Result<()> {
    let temp = staged(path, bytes)?;
    if let Some(at) = modified {
        temp.as_file().set_modified(at)?;
    }
    temp.persist_noclobber(path).map_err(|e| e.error)?;
    counted(path, Side::Absent, Side::Bytes(bytes));
    Ok(())
}

pub fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    swap::rename_new(from, to)?;
    #[cfg(not(target_os = "linux"))]
    return Err(io::ErrorKind::Unsupported.into());
    counted(from, Side::Unknown, Side::Absent);
    counted(to, Side::Absent, Side::Unknown);
    Ok(())
}

#[allow(
    clippy::disallowed_methods,
    reason = "a hard link never replaces a file: it fails when the name is taken"
)]
pub fn link_new(from: &Path, to: &Path) -> io::Result<()> {
    fs::hard_link(from, to)?;
    counted(to, Side::Absent, Side::Unknown);
    Ok(())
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
) -> Written<Vec<u8>> {
    let written = match stage(path, expected, after) {
        Ok(temp) => commit(path, expected, temp.zip(after), into),
        Err(refusal) => return Written::Refused(refusal),
    };
    if let Written::Done(_) = written {
        completed(path);
        sync_parent(path);
    }
    written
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
    fn completed(files: Vec<Change<B, A>>) -> Self {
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
        apply(&files).done()?;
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

    pub fn verify(&self) -> Result<(), String> {
        match self.faults().next() {
            Some((path, why)) => Err(why.words(path)),
            None => Ok(()),
        }
    }

    pub fn undo(&self) -> Result<(), String> {
        if let Some(at) = self.receipts.iter().position(Receipt::ended) {
            return Err(Refusal::Changed.words(&self.files[at].path));
        }
        let back: Vec<_> = self
            .files
            .iter()
            .rev()
            .map(|file| Change {
                path: file.path.clone(),
                before: file.after.bytes(),
                after: file.before.bytes(),
            })
            .collect();
        apply(&back).done()
    }
}

impl FileAct {
    pub fn delete_seen(path: &Path, seen: &Print) -> Result<Self, String> {
        let before = Some(remove_seen(path, seen).done(path)?);
        Ok(Self::completed(vec![Change {
            path: path.into(),
            before,
            after: None,
        }]))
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
            return Some(Written::Refused(Refusal::Changed));
        }
        let (now, back) = (file.after.as_bytes(), file.before.as_bytes());
        Some(replace(path, Seen::Bytes(now), Some(back), None).map(drop))
    }
}

impl FileAct<Option<String>, String> {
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

#[must_use]
#[derive(Debug)]
pub enum Applied {
    Done,
    Refused(String),
    /// Some files were written, and could not all go back.
    NeedsRepair(String),
}

impl Applied {
    pub fn done(self) -> Result<(), String> {
        match self {
            Self::Done => Ok(()),
            Self::Refused(words) | Self::NeedsRepair(words) => Err(words),
        }
    }
}

/// All of the files, or none of them.
pub fn apply<B: FileBytes, A: FileBytes>(changes: &[Change<B, A>]) -> Applied {
    let mut paths = BTreeSet::new();
    let mut staged = Vec::new();
    for change in changes {
        let path = &change.path;
        if !paths.insert(path) {
            return Applied::Refused(format!("{} occurs twice in this save.", shown(path)));
        }
        match stage(path, change.before.bytes().into(), change.after.bytes()) {
            Ok(temp) => staged.push(temp),
            Err(refusal) => return Applied::Refused(refusal.words(path)),
        }
    }
    for (index, (change, temp)) in changes.iter().zip(staged).enumerate() {
        let staged = temp.zip(change.after.bytes());
        let written = commit(&change.path, change.before.bytes().into(), staged, None);
        let Some(mut words) = written.words(&change.path) else {
            continue;
        };
        let mut repair = matches!(written, Written::NotRestored { .. });
        for done in changes[..index].iter().rev() {
            let (now, back) = (done.after.bytes().into(), done.before.bytes());
            let back = match stage(&done.path, now, back) {
                Ok(temp) => commit(&done.path, now, temp.zip(back), None),
                Err(refusal) => Written::Refused(refusal),
            };
            if let Some(why) = back.words(&done.path) {
                repair = true;
                words.push_str(&format!(" Rollback needs repair: {why}"));
            }
        }
        return if repair {
            Applied::NeedsRepair(words)
        } else {
            Applied::Refused(words)
        };
    }
    for change in changes {
        if change.before.bytes().is_some() || change.after.bytes().is_some() {
            completed(&change.path);
        }
    }
    for folder in changes.iter().filter_map(|change| change.path.parent()) {
        let _ = sync_folder(folder);
    }
    Applied::Done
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

fn swap_name() -> tempfile::Builder<'static, 'static> {
    let mut builder = tempfile::Builder::new();
    builder.prefix(".").suffix(".splat-swap");
    builder
}

fn staged(path: &Path, bytes: &[u8]) -> io::Result<tempfile::NamedTempFile> {
    let folder = path
        .parent()
        .ok_or_else(|| io::Error::other("Missing parent folder."))?;
    let mut temp = swap_name().tempfile_in(folder)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    Ok(temp)
}

fn stage(
    path: &Path,
    expected: Seen<'_>,
    after: Option<&[u8]>,
) -> Result<Option<tempfile::TempPath>, Refusal> {
    expected.check(path)?;
    let Some(bytes) = after else {
        return Ok(None);
    };
    if let (Seen::Absent, Some(folder)) = (expected, path.parent()) {
        fs::create_dir_all(folder).map_err(|error| Refusal::io(Act::MakeFolder, error))?;
    }
    let temp = staged(path, bytes).map_err(|error| Refusal::io(Act::Save, error))?;
    Ok(Some(temp.into_temp_path()))
}

type Staged<'a> = Option<(tempfile::TempPath, &'a [u8])>;

fn commit(
    path: &Path,
    expected: Seen<'_>,
    staged: Staged<'_>,
    into: Option<&Path>,
) -> Written<Vec<u8>> {
    let after = staged
        .as_ref()
        .map_or(Side::Absent, |(_, bytes)| Side::Bytes(bytes));
    let written = commit_once(path, expected, staged, into);
    let (before, after) = match (&written, expected) {
        (Written::Refused(_), _) => return written,
        (Written::NotRestored { .. }, _) => (Side::Unknown, Side::Unknown),
        (Written::Done(_), Seen::Absent) => (Side::Absent, after),
        (Written::Done(_), Seen::Identity(_)) => (Side::Unknown, after),
        (Written::Done(held), _) => (Side::Bytes(held), after),
    };
    changed(&Changed {
        path,
        before,
        after,
    });
    written
}

#[allow(
    clippy::disallowed_methods,
    reason = "a first creation: the no-clobber rename refuses a file that is there"
)]
fn commit_once(
    path: &Path,
    expected: Seen<'_>,
    staged: Staged<'_>,
    into: Option<&Path>,
) -> Written<Vec<u8>> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some((_, kept)) =
        NOT_RESTORED.with(|slot| slot.borrow_mut().take_if(|(target, _)| target == path))
    {
        return Written::NotRestored {
            kept,
            error: io::ErrorKind::PermissionDenied.into(),
        };
    }
    match (expected, staged) {
        (Seen::Absent, None) => match expected.check(path) {
            Ok(held) => Written::Done(held),
            Err(refusal) => Written::Refused(refusal),
        },
        (Seen::Absent, Some((temp, _))) => match temp.persist_noclobber(path) {
            Ok(_) => Written::Done(Vec::new()),
            Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
                Written::Refused(Refusal::Exists)
            }
            Err(error) => Written::Refused(Refusal::io(Act::Save, error.error)),
        },
        #[cfg(target_os = "linux")]
        (_, staged) => swap::take(path, expected, staged, into),
        #[cfg(not(target_os = "linux"))]
        (_, staged) => compare_then_move(path, expected, staged, into),
    }
}

/// For a disk with no conditional rename: a change in the moment between the two is not seen.
#[allow(
    clippy::disallowed_methods,
    reason = "the stated limit: compare, then rename, where the swap is missing"
)]
fn compare_then_move(
    path: &Path,
    expected: Seen<'_>,
    staged: Staged<'_>,
    into: Option<&Path>,
) -> Written<Vec<u8>> {
    let held = match expected.check(path) {
        Ok(held) => held,
        Err(refusal) => return Written::Refused(refusal),
    };
    #[cfg(test)]
    tests::before_move(path);
    let (act, moved) = match (staged, into) {
        (Some((temp, _)), _) => (Act::Save, temp.persist(path).map_err(|e| e.error)),
        (None, None) => (Act::Delete, fs::remove_file(path)),
        (None, Some(_)) => (Act::Trash, Err(io::ErrorKind::Unsupported.into())),
    };
    match moved {
        Ok(()) => Written::Done(held),
        Err(error) => Written::Refused(Refusal::io(act, error)),
    }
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
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static UNREADABLE: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
    static NOT_RESTORED: std::cell::RefCell<Option<(PathBuf, PathBuf)>> = const { std::cell::RefCell::new(None) };
}

#[cfg(any(test, feature = "test-support"))]
pub fn fail_next_restore(path: &Path, kept: &Path) {
    NOT_RESTORED.with(|slot| slot.replace(Some((path.into(), kept.into()))));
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
    use std::cell::RefCell;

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
        matches!(outcome, Written::Refused(Refusal::Changed))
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
        let target = second.clone();
        let applied = with_hook(
            move |path| {
                if path == target {
                    sync_installs(path, "DM's edit");
                }
            },
            || apply(&changes),
        );
        assert!(matches!(applied, Applied::Refused(words) if words.contains("two.md")));
        assert_eq!(fs::read_to_string(&first).unwrap(), "one");
        assert_eq!(fs::read_to_string(&second).unwrap(), "DM's edit");
        assert_eq!(names(dir.path()), ["one.md", "two.md"]);
        assert!(!initial.superseded(), "a refused batch ends no older Undo");
        initial.undo().unwrap();
        assert!(!first.exists());
        FileAct::write(vec![Change::text(first.clone(), None, Some("one"))]).unwrap();
        assert!(initial.superseded() && initial.undo().is_err());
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
        fs::write(&wav, "RIFF0000WAVE").unwrap();
        assert!(repair().is_err());
        assert_eq!(fs::read_to_string(&wav).unwrap(), "RIFF0000WAVE");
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
            assert!(names(&folder).is_empty(), "the probe leaves no file");
            bin
        };
        let (gone, kept) = (bin(None, None), bin(Some(&data), None));
        assert!(!gone.is_trash() && kept.is_trash());
        for bin in [&gone, &kept] {
            fs::write(&audio, "the recording").unwrap();
            let seen = Identity::of(&audio).unwrap();
            let refused = with_hook(
                |path| sync_installs(path, "another recording"),
                || changed_on_disk(discard_identified(&audio, &seen, bin)),
            );
            assert!(refused && names(&data.join("Trash/files")).is_empty());
            assert_eq!(names(&data.join("Trash/info")), [""; 0]);
            let seen = Identity::of(&audio).unwrap();
            assert!(matches!(
                discard_identified(&audio, &seen, bin),
                Written::Done(())
            ));
            assert!(names(&folder).is_empty());
        }
        let info = fs::read_to_string(data.join("Trash/info/night 1.wav.trashinfo")).unwrap();
        let at = folder.display();
        assert!(info.starts_with(&format!(
            "[Trash Info]\nPath={at}/night%201.wav\nDeletionDate=20"
        )));
        fs::write(&audio, "the next recording").unwrap();
        let seen = Print::of(b"the next recording");
        let moved = trash_seen(&audio, &seen, &kept).done(&audio).unwrap();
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
        let elsewhere = dir.path().join("night.wav");
        fs::write(&elsewhere, "another folder").unwrap();
        let seen = Print::of(b"another folder");
        assert!(matches!(
            discard_seen(&elsewhere, &seen, &kept),
            Written::Refused(Refusal::Io(_))
        ));
        fs::remove_file(&audio).unwrap();
        let top = bin(None, folder.parent());
        fs::write(&audio, "on a second drive").unwrap();
        let seen = Print::of(b"on a second drive");
        discard_seen(&audio, &seen, &top).done(&audio).unwrap();
        let uid = rustix::process::getuid().as_raw();
        let info = format!(".Trash-{uid}/info/night 1.wav.trashinfo");
        let info = fs::read_to_string(dir.path().join(info)).unwrap();
        assert!(info.contains("\nPath=Recordings/night%201.wav\n"));
        let blocked = dir.path().join("blocked");
        fs::write(&blocked, "a file where the data folder would be").unwrap();
        assert!(!bin(Some(&blocked), None).is_trash());
    }

    #[test]
    fn a_write_replaces_and_removes_only_the_bytes_read() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["Note.md".to_owned(), format!("{}.md", "n".repeat(247))] {
            let note = dir.path().join(&name);
            write(&note, None, b"first").done(&note).unwrap();
            let again = write(&note, None, b"again");
            assert!(matches!(again, Written::Refused(Refusal::Exists)));
            write(&note, Some(b"first"), b"second").done(&note).unwrap();
            assert_eq!(names(dir.path()), [name]);
            assert!(changed_on_disk(remove_read(&note, b"first")));
            let removed = remove_read(&note, b"second").done(&note).unwrap();
            assert_eq!(removed, b"second");
            assert!(changed_on_disk(remove_read(&note, b"second")));
        }
        let run = dir.path().join("run.json");
        let seen = Print::of(b"A\r\n");
        fs::write(&run, "B\n").unwrap();
        assert!(changed_on_disk(remove_seen(&run, &seen)));
        fs::write(&run, "A\n").unwrap();
        assert!(changed_on_disk(remove_read(&run, b"A\r\n")));
        assert_eq!(remove_seen(&run, &seen).done(&run).unwrap(), b"A\n");
        let (new, other) = (dir.path().join("new.md"), dir.path().join("other.md"));
        create(&new, b"first").unwrap();
        fs::write(&other, "other words").unwrap();
        for taken in [
            create(&new, b"again"),
            move_new(&new, &other),
            link_new(&new, &other),
        ] {
            assert_eq!(taken.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        }
        assert_eq!(fs::read_to_string(&new).unwrap(), "first");
        assert_eq!(fs::read_to_string(&other).unwrap(), "other words");
    }
}
