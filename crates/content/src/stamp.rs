//! One test for a file that changed.

#[cfg(all(feature = "test-support", target_os = "linux"))]
use std::{collections::BTreeSet, path::PathBuf, sync::Mutex};
use std::{
    fs,
    path::Path,
    time::{Duration, SystemTime},
};

/// The coarsest file time of a file system. A file read less than this after its last change is
/// read again at the next scan.
const TICK: Duration = Duration::from_secs(2);

/// The background reads of one test campaign.
#[cfg(all(feature = "test-support", target_os = "linux"))]
pub static VISITED: Mutex<Option<(PathBuf, BTreeSet<PathBuf>)>> = Mutex::new(None);

/// What a stat of a file says. A sync tool can set the modification time back, but not the time
/// its inode changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
    changed: Option<SystemTime>,
    #[cfg(unix)]
    inode: u64,
}

impl Stamp {
    pub fn at(path: &Path) -> Option<Self> {
        #[cfg(all(feature = "test-support", target_os = "linux"))]
        if let Some((root, paths)) = VISITED.lock().unwrap().as_mut()
            && let Ok(relative) = path.strip_prefix(root)
        {
            paths.insert(relative.to_owned());
        }
        fs::metadata(path).ok().as_ref().map(Self::of)
    }

    pub fn of(meta: &fs::Metadata) -> Self {
        #[cfg(unix)]
        let changed = {
            use std::os::unix::fs::MetadataExt;
            u64::try_from(meta.ctime()).ok().map(|seconds| {
                SystemTime::UNIX_EPOCH
                    + Duration::new(seconds, u32::try_from(meta.ctime_nsec()).unwrap_or(0))
            })
        };
        #[cfg(not(unix))]
        let changed = None;
        Self {
            len: meta.len(),
            modified: meta.modified().ok(),
            changed,
            #[cfg(unix)]
            inode: std::os::unix::fs::MetadataExt::ino(meta),
        }
    }

    /// Whether the stamp names the bytes that a read at `now` found.
    pub fn settled(&self, now: SystemTime) -> bool {
        [self.modified, self.changed]
            .into_iter()
            .flatten()
            .max()
            .is_some_and(|newest| newest + TICK <= now)
    }
}
