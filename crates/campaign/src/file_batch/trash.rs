//! The Trash of the desktop, as freedesktop.org describes it.
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bin {
    folder: PathBuf,
    trash: Option<Trash>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Trash {
    root: PathBuf,
    top: Option<PathBuf>,
}

impl Bin {
    pub fn of(folder: &Path) -> Self {
        Self {
            folder: folder.to_owned(),
            trash: find(folder),
        }
    }

    pub fn is_trash(&self) -> bool {
        self.trash.is_some()
    }

    pub(super) fn for_file(&self, path: &Path) -> io::Result<Option<&Trash>> {
        if path.parent() != Some(self.folder.as_path()) {
            let why = "The file is not in the folder the ask was about.";
            return Err(io::Error::other(why));
        }
        Ok(self.trash.as_ref())
    }
}

#[derive(Debug)]
pub(super) struct Slot {
    pub(super) file: PathBuf,
    info: PathBuf,
}

impl Slot {
    #[allow(
        clippy::disallowed_methods,
        reason = "Splat’s own record in the Trash, written by this move and never by a person"
    )]
    pub(super) fn forget(&self) {
        let _ = fs::remove_file(&self.info);
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Debug, Default)]
pub struct TestTrash {
    pub data: Option<PathBuf>,
    pub top: Option<PathBuf>,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static TEST_TRASH: std::cell::RefCell<TestTrash> = std::cell::RefCell::default();
}

#[cfg(any(test, feature = "test-support"))]
pub fn set_test_trash(trash: TestTrash) {
    TEST_TRASH.with(|cell| *cell.borrow_mut() = trash);
}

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

#[cfg(target_os = "linux")]
fn top_of(folder: &Path) -> Option<PathBuf> {
    #[cfg(any(test, feature = "test-support"))]
    {
        let folder = fs::canonicalize(folder).ok()?;
        TEST_TRASH
            .with(|cell| cell.borrow().top.clone())
            .filter(|top| folder.starts_with(top))
    }
    #[cfg(not(any(test, feature = "test-support")))]
    mount_top(folder)
}

#[cfg(target_os = "linux")]
#[cfg_attr(
    all(feature = "test-support", not(test)),
    allow(dead_code, reason = "test builds give their own top (`TestTrash`)")
)]
fn mount_top(folder: &Path) -> Option<PathBuf> {
    use std::os::unix::fs::MetadataExt;
    let folder = fs::canonicalize(folder).ok()?;
    let device = fs::metadata(&folder).ok()?.dev();
    let mut top = folder.as_path();
    while let Some(parent) = top.parent() {
        match fs::metadata(parent) {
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
        if fs::symlink_metadata(&shared)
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
            super::swap::rename_new(probe.path(), place)
        }) {
            Ok(moved) => {
                let _ = fs::remove_file(moved.path());
                true
            }
            Err(_) => false,
        }
    }

    fn folders(&self) -> io::Result<(PathBuf, PathBuf)> {
        use std::os::unix::fs::DirBuilderExt;
        let (files, info) = (self.root.join("files"), self.root.join("info"));
        for folder in [&files, &info] {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(folder)?;
        }
        Ok((files, info))
    }

    #[allow(
        clippy::disallowed_methods,
        reason = "a new record in the Trash (create_new): it never replaces a file"
    )]
    pub(super) fn slot(&self, path: &Path) -> io::Result<Slot> {
        use std::{io::Write, os::unix::fs::OpenOptionsExt};
        let (files, info) = self.folders()?;
        let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
            return Err(io::Error::other("Missing parent folder."));
        };
        let original = fs::canonicalize(parent)?.join(name);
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
            let mut file = match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&info_path)
            {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            };
            let slot = Slot {
                file: files.join(&place),
                info: info_path,
            };
            if fs::symlink_metadata(&slot.file).is_ok() {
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
        Err(io::Error::other("No free name in the Trash."))
    }
}

#[cfg(not(target_os = "linux"))]
impl Trash {
    pub(super) fn slot(&self, _path: &Path) -> io::Result<Slot> {
        Err(io::Error::other("No Trash on this system."))
    }
}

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
