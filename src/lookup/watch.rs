//! Lookup checks files when the window is activated or a sync asks for it.
//! Drain the kernel queue at that point, so a write just before the check
//! cannot still be on its way from another thread.
use super::*;
use std::path::Path;

/// Each folder has its own coverage. A lost watch on one package costs a
/// walk of that package alone.
#[derive(Default)]
pub(super) struct Watches {
    #[cfg(target_os = "linux")]
    folders: HashMap<PathBuf, linux::Folder>,
}

impl Watches {
    pub(super) fn start(modules: &[Module], campaign: Option<&Campaign>) -> Self {
        let mut watches = Self::default();
        for root in load::roots(modules, campaign) {
            watches.arm(root);
        }
        watches
    }

    fn arm(&mut self, root: &Path) {
        #[cfg(target_os = "linux")]
        if let Some(folder) = linux::Folder::watch(root) {
            self.folders.insert(root.to_owned(), folder);
        }
        #[cfg(not(target_os = "linux"))]
        let _ = root;
    }

    /// None means to compare all stamps. Arm the replacement before the
    /// comparison, so a write while reading is in the next batch too.
    pub(super) fn paths(&mut self, root: &Path) -> Option<HashSet<PathBuf>> {
        #[cfg(target_os = "linux")]
        if let Some(folder) = self.folders.get_mut(root) {
            if let Some(paths) = folder.changes(root) {
                return Some(paths);
            }
            self.folders.remove(root);
        }
        self.arm(root);
        None
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use inotify::{EventMask, Inotify, WatchDescriptor, WatchMask};
    use std::{fs, io, os::unix::fs::MetadataExt};

    pub(super) struct Folder {
        events: Inotify,
        directories: HashMap<WatchDescriptor, PathBuf>,
        identity: (u64, u64),
    }

    fn identity(path: &Path) -> Option<(u64, u64)> {
        let meta = fs::metadata(path).ok()?;
        Some((meta.dev(), meta.ino()))
    }

    impl Folder {
        pub(super) fn watch(root: &Path) -> Option<Self> {
            let mut folder = Self {
                events: Inotify::init().ok()?,
                directories: HashMap::new(),
                identity: identity(root)?,
            };
            folder.add(root, &mut |_| {})?;
            Some(folder)
        }

        /// Watch each directory before listing it. A folder moved in or
        /// created since the last check can already contain notes.
        fn add(&mut self, root: &Path, found: &mut impl FnMut(PathBuf)) -> Option<()> {
            // Network and FUSE mounts can accept a watch but miss remote writes.
            // Check each directory in case a mount starts below the root.
            let kind = rustix::fs::statfs(root).ok()?.f_type;
            if !matches!(
                kind,
                libc::BTRFS_SUPER_MAGIC
                    | libc::EXT4_SUPER_MAGIC
                    | libc::F2FS_SUPER_MAGIC
                    | libc::TMPFS_MAGIC
                    | libc::XFS_SUPER_MAGIC
            ) {
                return None;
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
            let id = self.events.watches().add(root, mask).ok()?;
            if self.directories.insert(id, root.to_owned()).is_some() {
                return None;
            }
            for entry in fs::read_dir(root).ok()? {
                let entry = entry.ok()?;
                let path = entry.path();
                if world::hidden(&path) {
                    continue;
                }
                let kind = entry.file_type().ok()?;
                if kind.is_dir() {
                    self.add(&path, found)?;
                } else if !kind.is_symlink() {
                    found(path);
                }
            }
            Some(())
        }

        pub(super) fn changes(&mut self, root: &Path) -> Option<HashSet<PathBuf>> {
            // Moving an ancestor does not notify its descendants.
            if self.identity != identity(root)? {
                return None;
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
                    if world::hidden(&path) {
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
                })?;
            }
            Some(paths)
        }
    }
}
