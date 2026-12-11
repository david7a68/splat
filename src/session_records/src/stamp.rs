//! The Sessions folder and its Timeline use the same test for a quiet file.

use std::{
    fs,
    time::{Duration, SystemTime},
};

/// The coarsest file time a folder may keep (some file systems keep two seconds). A file read
/// less than this after its last change is read again at the next scan, so a change in the
/// same tick as that read, with the same length, is never kept as the older read.
const TICK: Duration = Duration::from_secs(2);

/// What a stat of a file says. Its length, its modification time, and (where the system keeps
/// it) the time its inode changed, which a sync tool that sets the modification time back
/// cannot set: a write changes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
    changed: Option<SystemTime>,
}

impl Stamp {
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
        }
    }

    /// Whether a read at `now` is past the file's last change by a tick: the stamp then names
    /// those bytes.
    pub fn settled(&self, now: SystemTime) -> bool {
        [self.modified, self.changed]
            .into_iter()
            .flatten()
            .max()
            .is_some_and(|newest| newest + TICK <= now)
    }
}
