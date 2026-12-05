//! Where a file of the DM's goes when Splat deletes it and no Undo of Splat's can put it back:
//! the system Trash (the freedesktop.org Trash on Linux), else, after the DM agreed, nowhere.
//!
//! [`Bin::of`] decides it once, for one folder, when the DM is asked: the ask's words come from
//! the [`Bin`], and the delete ([`super::discard_seen`], [`super::discard_identified`]) takes the
//! same value, so the words and the act cannot disagree. Only `Bin::of` makes a `Bin`, and a
//! `Bin` deletes only files in the folder it was made for.
//!
//! **Which Trash (Linux).** In this order, the first that passes the probe: the home Trash (`Trash`
//! in `$XDG_DATA_HOME`, else in `~/.local/share`); then the Trash at the top of the folder's disk,
//! `<top>/.Trash/<uid>` when `<top>/.Trash` is a folder with the sticky bit, else
//! `<top>/.Trash-<uid>`. Splat makes those folders when they are missing, as file managers do.
//!
//! **The probe.** A Trash passes only when a file of Splat's own, made in the folder, moves into
//! the Trash's `files` with a no-clobber rename, and its `info` can be written. So the answer is
//! the file system's own, not a guess from device numbers: a second drive, a network share, a
//! bind mount and a btrfs subvolume (where a rename across can fail though the numbers match)
//! each get the Trash a rename reaches. A file system without the no-clobber rename has no Trash
//! here: the ask says the delete is for good. A move to the Trash is that same rename, so the
//! moved file is the file Splat checks: the check of [`super`] runs on it in the Trash. A kill
//! between the move and the check leaves the file in the Trash with its record, so the DM can put
//! it back from there.
//!
//! Elsewhere than on Linux there is no Trash here: every delete is for good, after the ask.
use std::path::{Path, PathBuf};

/// Where the files of one folder go when Splat deletes them. Made only by [`Bin::of`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bin {
    folder: PathBuf,
    /// `None`: the folder's disk has no Trash Splat can use, and a delete is for good.
    trash: Option<Trash>,
}

/// A Trash folder that a file of the bin's folder reaches: `files` and `info` inside it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Trash {
    root: PathBuf,
    /// The top of the disk, for a Trash there: its record names the file from here.
    top: Option<PathBuf>,
}

impl Bin {
    /// Where a file in `folder` goes now. The probe moves a file of Splat's own and makes the
    /// Trash's folders when they are missing; it leaves no file.
    pub fn of(folder: &Path) -> Self {
        Self {
            folder: folder.to_owned(),
            trash: find(folder),
        }
    }

    /// Whether the files go to the Trash (else they are deleted for good).
    pub fn is_trash(&self) -> bool {
        self.trash.is_some()
    }

    /// The Trash for the file at `path` (`None`: a delete for good). A file outside the bin's
    /// folder is refused: the DM was asked about that folder only.
    pub(super) fn for_file(&self, path: &Path) -> std::io::Result<Option<&Trash>> {
        if path.parent() != Some(self.folder.as_path()) {
            return Err(std::io::Error::other(
                "The file is not in the folder the ask was about.",
            ));
        }
        Ok(self.trash.as_ref())
    }

    /// A delete for good of the files in `folder`, for this crate's tests.
    #[cfg(test)]
    pub(super) fn for_good(folder: &Path) -> Self {
        Self {
            folder: folder.to_owned(),
            trash: None,
        }
    }
}

/// The place in the Trash that a file's move takes: its record is written, and `file` is free.
#[derive(Debug)]
pub(super) struct Slot {
    pub(super) file: PathBuf,
    info: PathBuf,
}

impl Slot {
    /// The file is not in the Trash: its record goes too, so the Trash lists no file it lacks.
    /// A file that stays in the Trash keeps its record: drop the slot then.
    #[allow(
        clippy::disallowed_methods,
        reason = "Splat’s own record in the Trash, written by this move and never by a person"
    )]
    pub(super) fn forget(&self) {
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
    /// The top of the disk, for a file the home Trash does not reach.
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

/// The user's data folder, whose `Trash` is the home Trash. It need not be there yet.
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

/// The top of the disk that `folder` is on (test builds: the top a test gives, never a real one).
#[cfg(target_os = "linux")]
fn top_of(folder: &Path) -> Option<PathBuf> {
    #[cfg(any(test, feature = "test-support"))]
    {
        let folder = std::fs::canonicalize(folder).ok()?;
        TEST_TRASH
            .with(|cell| cell.borrow().top.clone())
            .filter(|top| folder.starts_with(top))
    }
    #[cfg(not(any(test, feature = "test-support")))]
    mount_top(folder)
}

/// The highest folder above `folder` (itself included) on the same device: the top of its disk.
/// The probe decides whether a Trash there is reached.
#[cfg(target_os = "linux")]
#[cfg_attr(
    all(feature = "test-support", not(test)),
    allow(dead_code, reason = "test builds give their own top (`TestTrash`)")
)]
fn mount_top(folder: &Path) -> Option<PathBuf> {
    use std::os::unix::fs::MetadataExt;
    let folder = std::fs::canonicalize(folder).ok()?;
    let device = std::fs::metadata(&folder).ok()?.dev();
    let mut top = folder.as_path();
    while let Some(parent) = top.parent() {
        match std::fs::metadata(parent) {
            Ok(meta) if meta.dev() == device => top = parent,
            _ => break,
        }
    }
    Some(top.to_owned())
}

#[cfg(target_os = "linux")]
fn find(folder: &Path) -> Option<Trash> {
    use std::os::unix::fs::PermissionsExt;
    let mut candidates = Vec::new();
    if let Some(data) = data_folder() {
        candidates.push(Trash {
            root: data.join("Trash"),
            top: None,
        });
    }
    if let Some(top) = top_of(folder) {
        let uid = rustix::process::getuid().as_raw();
        let shared = top.join(".Trash");
        if std::fs::symlink_metadata(&shared)
            .is_ok_and(|meta| meta.is_dir() && meta.permissions().mode() & 0o1000 != 0)
        {
            candidates.push(Trash {
                root: shared.join(uid.to_string()),
                top: Some(top.clone()),
            });
        }
        candidates.push(Trash {
            root: top.join(format!(".Trash-{uid}")),
            top: Some(top),
        });
    }
    candidates
        .into_iter()
        .find(|trash| trash.reached_from(folder))
}

#[cfg(not(target_os = "linux"))]
fn find(_folder: &Path) -> Option<Trash> {
    None
}

#[cfg(target_os = "linux")]
impl Trash {
    /// The probe: a file of Splat's own, made in `folder`, moves into `files` with the
    /// no-clobber rename, and goes; `info` can be written. Its folders are made when missing.
    #[allow(
        clippy::disallowed_methods,
        reason = "the probe: Splat’s own empty file, moved into the Trash and removed there"
    )]
    fn reached_from(&self, folder: &Path) -> bool {
        use rustix::fs::{Access, access};
        if self.folders().is_err() || access(self.root.join("info"), Access::WRITE_OK).is_err() {
            return false;
        }
        let Ok(probe) = super::swap_name().tempfile_in(folder) else {
            return false;
        };
        let mut place = tempfile::Builder::new();
        place.prefix(".splat-probe-").disable_cleanup(true);
        match place.make_in(self.root.join("files"), |place| {
            super::swap::rename_noreplace(probe.path(), place)
        }) {
            Ok(moved) => {
                let _ = std::fs::remove_file(moved.path());
                true
            }
            Err(_) => false,
        }
    }

    /// `files` and `info`, made when missing (only the user may read them).
    fn folders(&self) -> std::io::Result<(PathBuf, PathBuf)> {
        use std::os::unix::fs::DirBuilderExt;
        let (files, info) = (self.root.join("files"), self.root.join("info"));
        for folder in [&files, &info] {
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(folder)?;
        }
        Ok((files, info))
    }

    /// A free place in this Trash for the file at `path`, with its record written: the file's
    /// name, else `<stem>.2<.ext>`, `<stem>.3<.ext>`, … A place is free when neither its file nor
    /// its record is there; the record is made new (never over another), so two moves cannot
    /// take one place.
    #[allow(
        clippy::disallowed_methods,
        reason = "a new record in the Trash (create_new): it never replaces a file"
    )]
    pub(super) fn slot(&self, path: &Path) -> std::io::Result<Slot> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let (files, info) = self.folders()?;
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
        for number in 1u32..=10_000 {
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

    /// The top of a disk, as the app finds it: on the folder's device, and the folder above it
    /// (if any) is on another.
    #[test]
    fn the_top_of_a_disk_is_the_highest_folder_on_its_device() {
        use std::os::unix::fs::MetadataExt;
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Campaign/Sessions");
        std::fs::create_dir_all(&folder).unwrap();
        let device = |path: &Path| std::fs::metadata(path).unwrap().dev();
        let top = mount_top(&folder).unwrap();
        assert!(std::fs::canonicalize(&folder).unwrap().starts_with(&top));
        assert_eq!(device(&top), device(&folder));
        if let Some(above) = top.parent() {
            assert_ne!(device(above), device(&top), "{}", top.display());
        }
        // `/proc` is a disk of its own on Linux: its top is itself.
        assert_eq!(
            mount_top(Path::new("/proc/self")).unwrap(),
            Path::new("/proc")
        );
    }
}
