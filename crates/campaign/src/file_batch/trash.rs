//! The Trash of the desktop, as freedesktop.org describes it.
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// Where the files of one folder go: a Trash on the same disk, if there is one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bin(Option<Trash>);

#[derive(Clone, Debug, PartialEq, Eq)]
struct Trash {
    root: PathBuf,
    /// The top of the disk, for a Trash that is not in the home folder.
    top: Option<PathBuf>,
}

impl Bin {
    pub fn of(folder: &Path) -> Self {
        let (data, top) = places(folder);
        let home = data.map(|data| Trash {
            root: data.join("Trash"),
            top: None,
        });
        let shared = top.as_deref().and_then(shared);
        let own = top
            .as_ref()
            .map(|top| top.join(format!(".Trash-{}", user())));
        let on_disk = [shared, own].into_iter().flatten();
        let on_disk = on_disk.map(|root| Trash {
            root,
            top: top.clone(),
        });
        let mut found = home.into_iter().chain(on_disk);
        Self(found.find(|trash| trash.takes(folder).unwrap_or(false)))
    }

    pub fn is_trash(&self) -> bool {
        self.0.is_some()
    }

    pub(super) fn slot(&self, path: &Path) -> io::Result<Option<Slot>> {
        self.0.as_ref().map(|trash| trash.slot(path)).transpose()
    }
}

#[derive(Debug)]
pub struct Slot {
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

/// The data folder of the user, and the top of the disk that holds `folder`.
#[cfg(any(test, feature = "test-support"))]
fn places(folder: &Path) -> (Option<PathBuf>, Option<PathBuf>) {
    let TestTrash { data, top } = TEST_TRASH.with(|cell| cell.borrow().clone());
    let folder = fs::canonicalize(folder).unwrap_or_default();
    (data, top.filter(|top| folder.starts_with(top)))
}

#[cfg(all(target_os = "linux", not(any(test, feature = "test-support"))))]
fn places(folder: &Path) -> (Option<PathBuf>, Option<PathBuf>) {
    let folder_of = |name| {
        let path = PathBuf::from(std::env::var_os(name)?);
        path.is_absolute().then_some(path)
    };
    let home = || Some(folder_of("HOME")?.join(".local/share"));
    let folder = fs::canonicalize(folder).unwrap_or_default();
    let same = |parent: &&Path| same_disk(parent, &folder).unwrap_or(false);
    let top = folder.ancestors().take_while(same).last();
    let top = top.map(Path::to_owned);
    (folder_of("XDG_DATA_HOME").or_else(home), top)
}

#[cfg(not(any(target_os = "linux", test, feature = "test-support")))]
fn places(_folder: &Path) -> (Option<PathBuf>, Option<PathBuf>) {
    (None, None)
}

#[cfg(unix)]
fn same_disk(one: &Path, other: &Path) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    Ok(fs::metadata(one)?.dev() == fs::metadata(other)?.dev())
}

#[cfg(not(unix))]
fn same_disk(_one: &Path, _other: &Path) -> io::Result<bool> {
    Ok(false)
}

/// The user’s folder in the Trash that all users of a disk share. Such a Trash is a real folder
/// with the sticky bit, so that no user can take the files of another.
#[cfg(unix)]
fn shared(top: &Path) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let trash = top.join(".Trash");
    let found = fs::symlink_metadata(&trash).ok()?;
    let safe = found.is_dir() && found.permissions().mode() & 0o1000 != 0;
    safe.then(|| trash.join(user().to_string()))
}

#[cfg(not(unix))]
fn shared(_top: &Path) -> Option<PathBuf> {
    None
}

#[cfg(target_os = "linux")]
fn user() -> u32 {
    rustix::process::getuid().as_raw()
}

#[cfg(not(target_os = "linux"))]
fn user() -> u32 {
    0
}

impl Trash {
    fn takes(&self, folder: &Path) -> io::Result<bool> {
        let (files, _) = self.folders()?;
        same_disk(&files, folder)
    }

    fn folders(&self) -> io::Result<(PathBuf, PathBuf)> {
        let (files, info) = (self.root.join("files"), self.root.join("info"));
        for folder in [&files, &info] {
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
            builder.recursive(true).create(folder)?;
        }
        Ok((files, info))
    }

    /// A free name in the Trash, with its record.
    fn slot(&self, path: &Path) -> io::Result<Slot> {
        let (files, info) = self.folders()?;
        let folder = fs::canonicalize(path.parent().unwrap_or(path))?;
        let original = folder.join(path.file_name().unwrap_or_default());
        let named = match &self.top {
            Some(top) => original.strip_prefix(top).unwrap_or(&original),
            None => &original,
        };
        let record = format!(
            "[Trash Info]\nPath={}\nDeletionDate={}\n",
            escaped(named),
            deletion_date()
        );
        let part = |part: Option<&std::ffi::OsStr>| {
            part.map_or(String::new(), |part| part.to_string_lossy().into_owned())
        };
        let (stem, extension) = (part(path.file_stem()), part(path.extension()));
        for number in 1u32..=10_000 {
            let mut place = match number {
                1 => stem.clone(),
                _ => format!("{stem}.{number}"),
            };
            if !extension.is_empty() {
                place = format!("{place}.{extension}");
            }
            let slot = Slot {
                file: files.join(&place),
                info: info.join(format!("{place}.trashinfo")),
            };
            if fs::symlink_metadata(&slot.file).is_ok() {
                continue;
            }
            match super::create(&slot.info, record.as_bytes()) {
                Ok(()) => return Ok(slot),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::other("No free name in the Trash."))
    }
}

fn escaped(path: &Path) -> String {
    let mut text = String::new();
    for &byte in path.as_os_str().as_encoded_bytes() {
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

#[cfg(not(target_os = "linux"))]
fn deletion_date() -> String {
    String::new()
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
