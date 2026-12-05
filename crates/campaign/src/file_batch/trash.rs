//! Where a file of the DM's goes when Splat deletes it and no Undo of Splat's can put it back:
//! the system Trash (the freedesktop.org Trash on Linux), else, after the DM agreed, nowhere.
//!
//! [`Bin::of`] decides it once, when the DM is asked: the ask's words come from the [`Bin`], and
//! the delete ([`super::discard_seen`], [`super::discard_identified`]) takes the same value, so the
//! words and the act cannot disagree. A delete for good needs a [`ForGood`], and only `Bin::of`
//! makes one, when the folder's disk has no Trash Splat can use.
//!
//! **Which Trash (Linux).** A file on the disk of the user's data folder (`$XDG_DATA_HOME`, else
//! `~/.local/share`) goes to its `Trash`. A file on another disk (a second drive, a network share)
//! goes to the Trash at the top of that disk: `<top>/.Trash/<uid>` when `<top>/.Trash` is a
//! folder with the sticky bit, else `<top>/.Trash-<uid>`. Splat makes those folders when they are
//! missing, as file managers do. A disk where neither can be written (read-only, no permission)
//! has no Trash, and the delete is for good. A move to the Trash is a rename on one disk, so the
//! moved file is the file Splat checked: the check of [`super`] runs on it in the Trash.
//! A kill between the move and the check leaves the file in the Trash with its record, so the
//! DM can put it back from there.
//!
//! Elsewhere than on Linux there is no Trash here: every delete is for good, after the ask.
use std::path::{Path, PathBuf};

/// Where a file goes when Splat deletes it. Made only by [`Bin::of`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Bin {
    /// The system Trash of the folder's disk. The DM can put the file back from there.
    Trash(Trash),
    /// No Trash on that disk: the delete is for good, and the ask says it cannot be undone.
    ForGood(ForGood),
}

/// The DM was told that this delete is for good. Only [`Bin::of`] makes one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForGood(());

/// A Trash folder that Splat can write: `files` and `info` inside it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trash {
    root: PathBuf,
    /// The top of the disk, for a Trash there: its record names the file from here.
    top: Option<PathBuf>,
}

impl Bin {
    /// Where a file in `folder` goes now. It only looks: it makes no folder.
    pub fn of(folder: &Path) -> Self {
        match find(folder) {
            Some(trash) => Self::Trash(trash),
            None => Self::ForGood(ForGood(())),
        }
    }

    /// Whether the file goes to the Trash (else it is deleted for good).
    pub fn is_trash(&self) -> bool {
        matches!(self, Self::Trash(_))
    }

    /// A delete for good, for this crate's tests.
    #[cfg(test)]
    pub(super) fn for_good() -> Self {
        Self::ForGood(ForGood(()))
    }
}

/// The place in the Trash that a file's move takes: its record is written, and `file` is free.
pub(super) struct Slot {
    pub(super) file: PathBuf,
    info: PathBuf,
}

impl Slot {
    /// The move did not happen: the record goes too, so the Trash lists no file it lacks.
    #[allow(
        clippy::disallowed_methods,
        reason = "Splat’s own record in the Trash, written by this move and never by a person"
    )]
    pub(super) fn forget(self) {
        let _ = std::fs::remove_file(&self.info);
    }
}

/// Test builds: the Trash a test gives, on this thread. With none, there is no Trash, so a test
/// never touches the Trash of the computer it runs on.
#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Debug, Default)]
pub struct TestTrash {
    /// The user's data folder (its `Trash` is the home Trash).
    pub data: Option<PathBuf>,
    /// The top of the disk, for a file that is not on the data folder's disk.
    pub top: Option<PathBuf>,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static TEST_TRASH: std::cell::RefCell<TestTrash> = std::cell::RefCell::default();
}

/// Test builds: the Trash of this thread's deletes from now on.
#[cfg(any(test, feature = "test-support"))]
pub fn set_test_trash(trash: TestTrash) {
    TEST_TRASH.with(|cell| *cell.borrow_mut() = trash);
}

/// The user's data folder, whose `Trash` is the home Trash.
#[cfg(target_os = "linux")]
fn data_folder() -> Option<PathBuf> {
    #[cfg(any(test, feature = "test-support"))]
    return TEST_TRASH.with(|cell| cell.borrow().data.clone());
    #[cfg(not(any(test, feature = "test-support")))]
    {
        let absolute = |value: std::ffi::OsString| {
            let path = PathBuf::from(value);
            path.is_absolute().then_some(path)
        };
        std::env::var_os("XDG_DATA_HOME")
            .and_then(absolute)
            .or_else(|| {
                std::env::var_os("HOME")
                    .and_then(absolute)
                    .map(|home| home.join(".local/share"))
            })
    }
}

/// The top of the disk that `folder` (canonical, on device `device`) is on.
#[cfg(target_os = "linux")]
fn top_of(folder: &Path, device: u64) -> Option<PathBuf> {
    #[cfg(any(test, feature = "test-support"))]
    {
        let _ = device;
        TEST_TRASH
            .with(|cell| cell.borrow().top.clone())
            .filter(|top| folder.starts_with(top))
    }
    #[cfg(not(any(test, feature = "test-support")))]
    {
        use std::os::unix::fs::MetadataExt;
        let mut top = folder;
        while let Some(parent) = top.parent() {
            match std::fs::metadata(parent) {
                Ok(meta) if meta.dev() == device => top = parent,
                _ => break,
            }
        }
        Some(top.to_owned())
    }
}

#[cfg(target_os = "linux")]
fn find(folder: &Path) -> Option<Trash> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let folder = std::fs::canonicalize(folder).ok()?;
    let device = std::fs::metadata(&folder).ok()?.dev();
    if let Some(data) = data_folder()
        && std::fs::metadata(&data).is_ok_and(|meta| meta.dev() == device)
    {
        let root = data.join("Trash");
        return usable(&root).then_some(Trash { root, top: None });
    }
    let top = top_of(&folder, device)?;
    let uid = rustix::process::getuid().as_raw();
    let shared = top.join(".Trash");
    if std::fs::symlink_metadata(&shared)
        .is_ok_and(|meta| meta.is_dir() && meta.permissions().mode() & 0o1000 != 0)
    {
        let root = shared.join(uid.to_string());
        if usable(&root) {
            return Some(Trash {
                root,
                top: Some(top),
            });
        }
    }
    let root = top.join(format!(".Trash-{uid}"));
    usable(&root).then_some(Trash {
        root,
        top: Some(top),
    })
}

#[cfg(not(target_os = "linux"))]
fn find(_folder: &Path) -> Option<Trash> {
    None
}

/// Whether Splat can put a file in the Trash at `root` now: its `files` and `info` folders, or
/// the nearest folder above each that is there, are folders it may write. It only asks.
#[cfg(target_os = "linux")]
fn usable(root: &Path) -> bool {
    use rustix::fs::{Access, access};
    ["files", "info"].iter().all(|inner| {
        let mut at = root.join(inner);
        loop {
            match std::fs::symlink_metadata(&at) {
                Ok(meta) => return meta.is_dir() && access(&at, Access::WRITE_OK).is_ok(),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    if !at.pop() {
                        return false;
                    }
                }
                Err(_) => return false,
            }
        }
    })
}

#[cfg(target_os = "linux")]
impl Trash {
    /// A free place in this Trash for the file at `path`, with its record written: the file's
    /// name, else `<stem>.2<.ext>`, `<stem>.3<.ext>`, … The record is made new (never over
    /// another), so two moves cannot take one place.
    #[allow(
        clippy::disallowed_methods,
        reason = "a new record in the Trash (create_new): it never replaces a file"
    )]
    pub(super) fn slot(&self, path: &Path) -> std::io::Result<Slot> {
        use std::io::Write;
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        let (files, info) = (self.root.join("files"), self.root.join("info"));
        for folder in [&files, &info] {
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(folder)?;
        }
        let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
            return Err(std::io::Error::other("Missing parent folder."));
        };
        let original = std::fs::canonicalize(parent)?.join(name);
        let named = match &self.top {
            Some(top) => original.strip_prefix(top).unwrap_or(&original),
            None => &original,
        };
        let record = format!(
            "[Trash Info]\nPath={}\nDeletionDate={}\n",
            escaped(named),
            deletion_date()
        );
        let stem = Path::new(name)
            .file_stem()
            .unwrap_or(name)
            .to_string_lossy();
        let extension = Path::new(name)
            .extension()
            .map(|extension| format!(".{}", extension.to_string_lossy()))
            .unwrap_or_default();
        for number in 1u32.. {
            let place = if number == 1 {
                name.to_string_lossy().into_owned()
            } else {
                format!("{stem}.{number}{extension}")
            };
            let info_path = info.join(format!("{place}.trashinfo"));
            let mut file = match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&info_path)
            {
                Ok(file) => file,
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            };
            let slot = Slot {
                file: files.join(&place),
                info: info_path,
            };
            // A file with no record (another program's leftover) keeps its place.
            if std::fs::symlink_metadata(&slot.file).is_ok() {
                slot.forget();
                continue;
            }
            if let Err(error) = file
                .write_all(record.as_bytes())
                .and_then(|()| file.sync_all())
            {
                slot.forget();
                return Err(error);
            }
            return Ok(slot);
        }
        Err(std::io::Error::other("No free name in the Trash."))
    }
}

#[cfg(not(target_os = "linux"))]
impl Trash {
    pub(super) fn slot(&self, _path: &Path) -> std::io::Result<Slot> {
        Err(std::io::Error::other("No Trash on this system."))
    }
}

/// A path in a Trash record: each byte but a letter, a digit, `-_.~` and `/` as `%XX`.
#[cfg(target_os = "linux")]
fn escaped(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut text = String::new();
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~/".contains(&byte) {
            text.push(char::from(byte));
        } else {
            text.push_str(&format!("%{byte:02X}"));
        }
    }
    text
}

/// Now, in local time, as a Trash record writes it: `2026-12-05T20:15:00`.
#[cfg(target_os = "linux")]
fn deletion_date() -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs()) as libc::time_t;
    // SAFETY: both pointers are valid for this call, and `tm` is plain data.
    let time = unsafe {
        let mut time: libc::tm = std::mem::zeroed();
        libc::localtime_r(&seconds, &mut time);
        time
    };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        time.tm_year + 1900,
        time.tm_mon + 1,
        time.tm_mday,
        time.tm_hour,
        time.tm_min,
        time.tm_sec
    )
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn a_record_escapes_the_path() {
        assert_eq!(
            escaped(Path::new("/c/Sessions/2026-11-01 19-00 #1.wav")),
            "/c/Sessions/2026-11-01%2019-00%20%231.wav"
        );
        assert_eq!(escaped(Path::new("/c/É")), "/c/%C3%89");
    }
}
