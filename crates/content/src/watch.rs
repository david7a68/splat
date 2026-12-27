//! Watch one folder tree. Each reader owns its queue and drains it before
//! checking the files, so there is no delay from a background thread.
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub struct Watch {
    #[cfg(target_os = "linux")]
    folder: linux::Folder,
}

impl Watch {
    /// Start before reading the files. Use the same absolute root for each check.
    pub fn start(root: &Path) -> Self {
        #[cfg(not(target_os = "linux"))]
        let _ = root;
        Self {
            #[cfg(target_os = "linux")]
            folder: linux::watch(root),
        }
    }

    /// Whether the last attempt to watch the tree succeeded. Only `paths`
    /// checks that coverage has held since then.
    pub fn covered(&self) -> bool {
        #[cfg(target_os = "linux")]
        {
            self.folder.is_ok()
        }
        #[cfg(not(target_os = "linux"))]
        {
            false
        }
    }

    /// Drain changed file paths under the absolute root. On `None`, check all
    /// files. Arm a replacement before that check so later writes stay queued.
    pub fn paths(&mut self, root: &Path) -> Option<HashSet<PathBuf>> {
        #[cfg(target_os = "linux")]
        {
            if let Err(linux::Failure::Unreliable(path)) = &self.folder
                && linux::reliable(path) == Some(false)
            {
                return None;
            }
            if let Ok(active) = &mut self.folder
                && let Some(paths) = active.changes(root)
            {
                return Some(paths);
            }
            // Release old watches before requesting replacements.
            self.folder = Err(linux::Failure::Retry);
            self.folder = linux::watch(root);
        }
        #[cfg(not(target_os = "linux"))]
        let _ = root;
        None
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use crate::content::hidden;
    use inotify::{EventMask, Inotify, WatchDescriptor, WatchMask};
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    use std::{collections::HashMap, fs, io, os::unix::fs::MetadataExt};

    pub(super) type Folder = Result<Active, Failure>;

    pub(super) struct Active {
        events: Inotify,
        directories: HashMap<WatchDescriptor, PathBuf>,
        identity: (u64, u64),
        mounts: fs::File,
    }

    pub(super) enum Failure {
        /// Check this path before trying to arm the whole root again.
        Unreliable(PathBuf),
        Retry,
    }

    impl From<io::Error> for Failure {
        fn from(_: io::Error) -> Self {
            Self::Retry
        }
    }

    // Network and FUSE mounts can accept a watch but miss remote writes.
    pub(super) fn reliable(path: &Path) -> Option<bool> {
        let kind = rustix::fs::statfs(path).ok()?.f_type;
        Some(matches!(
            kind,
            libc::BTRFS_SUPER_MAGIC
                | libc::EXT4_SUPER_MAGIC
                | libc::F2FS_SUPER_MAGIC
                | libc::TMPFS_MAGIC
                | libc::XFS_SUPER_MAGIC
        ))
    }

    fn mounts_changed(mounts: &fs::File) -> Option<bool> {
        let mut files = [PollFd::new(mounts, PollFlags::PRI)];
        match poll(&mut files, Some(&Timespec::default())).ok()? {
            0 => Some(false),
            // Linux reports POLLPRI together with POLLERR on a mount change.
            _ if files[0].revents() - PollFlags::ERR == PollFlags::PRI => Some(true),
            _ => None,
        }
    }

    fn identity(path: &Path) -> Option<(u64, u64)> {
        let meta = fs::metadata(path).ok()?;
        Some((meta.dev(), meta.ino()))
    }

    pub(super) fn watch(root: &Path) -> Folder {
        // Establish the baseline before arming any directory. A mount
        // during setup or the stamp walk belongs to the next check.
        let mounts = fs::File::open("/proc/self/mountinfo")?;
        mounts_changed(&mounts).ok_or(Failure::Retry)?;
        let mut folder = Active {
            mounts,
            events: Inotify::init()?,
            directories: HashMap::new(),
            identity: identity(root).ok_or(Failure::Retry)?,
        };
        folder.add(root, &mut |_| {})?;
        Ok(folder)
    }

    impl Active {
        fn directory(&self, root: &Path) -> Result<WatchDescriptor, Failure> {
            if !reliable(root).ok_or(Failure::Retry)? {
                return Err(Failure::Unreliable(root.to_owned()));
            }
            let changes = WatchMask::CREATE
                | WatchMask::MODIFY
                | WatchMask::ATTRIB
                | WatchMask::CLOSE_WRITE
                | WatchMask::MOVE
                | WatchMask::DELETE
                | WatchMask::DELETE_SELF
                | WatchMask::MOVE_SELF;
            let mask = changes | WatchMask::DONT_FOLLOW | WatchMask::ONLYDIR;
            Ok(self.events.watches().add(root, mask)?)
        }

        /// Watch each directory before listing it. A folder moved in or
        /// created since the last check can already contain notes.
        fn add(&mut self, root: &Path, found: &mut impl FnMut(PathBuf)) -> Result<(), Failure> {
            let id = self.directory(root)?;
            if self.directories.insert(id, root.to_owned()).is_some() {
                return Err(Failure::Retry);
            }
            for entry in fs::read_dir(root)? {
                let entry = entry?;
                let path = entry.path();
                if hidden(&path) {
                    continue;
                }
                let kind = entry.file_type()?;
                if kind.is_dir() {
                    self.add(&path, found)?;
                } else if !kind.is_symlink() {
                    found(path);
                }
            }
            Ok(())
        }

        pub(super) fn changes(&mut self, root: &Path) -> Option<HashSet<PathBuf>> {
            // Moving an ancestor does not notify its descendants.
            if self.identity != identity(root)? {
                return None;
            }
            if mounts_changed(&self.mounts)? {
                // A mount can hide a directory without an inotify event.
                // Adding the same watch returns its original descriptor.
                // A mount elsewhere leaves every watch in this root intact.
                for (id, path) in &self.directories {
                    if &self.directory(path).ok()? != id {
                        return None;
                    }
                }
            }
            let mut paths = HashSet::new();
            let mut added = HashSet::new();
            let mut buffer = [0; 8192];
            loop {
                let events = match self.events.read_events(&mut buffer) {
                    Ok(events) => events,
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                    Err(_) => return None,
                };
                for event in events {
                    let lost = EventMask::Q_OVERFLOW
                        | EventMask::UNMOUNT
                        | EventMask::IGNORED
                        | EventMask::DELETE_SELF
                        | EventMask::MOVE_SELF;
                    if event.mask.intersects(lost) {
                        return None;
                    }
                    let path = self.directories.get(&event.wd)?.join(event.name?);
                    if hidden(&path) {
                        continue;
                    }
                    if !event.mask.contains(EventMask::ISDIR) {
                        paths.insert(path);
                    } else if event
                        .mask
                        .intersects(EventMask::CREATE | EventMask::MOVED_TO)
                    {
                        added.insert(path);
                    } else {
                        // A watch no longer names the same readable directory.
                        return None;
                    }
                }
            }
            for dir in added {
                self.add(&dir, &mut |file| {
                    paths.insert(file);
                })
                .ok()?;
            }
            Some(paths)
        }
    }

    #[cfg(feature = "test-support")]
    impl Watch {
        /// Let Lookup simulate a mount change without mounting a filesystem.
        pub fn monitor_for_test(&mut self) -> (std::os::unix::net::UnixStream, &mut Inotify) {
            use std::os::{fd::OwnedFd, unix::net::UnixStream};

            let (source, events) = UnixStream::pair().unwrap();
            let Ok(folder) = &mut self.folder else {
                panic!("the local campaign has a watch");
            };
            folder.mounts = OwnedFd::from(events).into();
            (source, &mut folder.events)
        }
    }

    #[test]
    #[allow(
        clippy::disallowed_methods,
        reason = "a test writes a fixture and removes the stand-in for a mounted folder"
    )]
    fn an_unreliable_mount_is_remembered_between_checks() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let share = root.join("Share");
        symlink("/proc/sys/fs/inotify", &share).unwrap();
        let mut watch = Watch::start(&share);
        let check = |watch: &mut Watch, root: &Path| {
            assert!(watch.paths(root).is_none());
            assert!(!watch.covered());
            assert!(
                matches!(&watch.folder, Err(Failure::Unreliable(path)) if path == &share),
                "remember the unreliable mount instead of trying to watch it again"
            );
        };
        check(&mut watch, &share);

        // The same failure below a local root. A fresh walk skips the
        // symlink, so an unnecessary re-arm would treat the root as local.
        check(&mut watch, root);
        check(&mut watch, root);
        fs::remove_file(&share).unwrap();
        fs::create_dir(&share).unwrap();
        assert!(watch.paths(root).is_none(), "scan once after unmounting");
        assert!(watch.covered());
        let note = share.join("Ferry.md");
        fs::write(&note, "The ferry returns.").unwrap();
        assert_eq!(watch.paths(root), Some(HashSet::from([note])));
    }
}
