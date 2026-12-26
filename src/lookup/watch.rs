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
        self.folders.insert(root.to_owned(), linux::watch(root));
        #[cfg(not(target_os = "linux"))]
        let _ = root;
    }

    /// None means to compare all stamps. Arm the replacement before the
    /// comparison, so a write while reading is in the next batch too.
    pub(super) fn paths(&mut self, root: &Path) -> Option<HashSet<PathBuf>> {
        #[cfg(target_os = "linux")]
        if let Some(folder) = self.folders.get_mut(root) {
            if let Err(linux::Failure::Unreliable(path)) = folder
                && linux::reliable(path) == Some(false)
            {
                return None;
            }
            if let Ok(active) = folder
                && let Some(paths) = active.changes(root)
            {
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
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    use std::{fs, io, os::unix::fs::MetadataExt};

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
                if world::hidden(&path) {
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
                })
                .ok()?;
            }
            Some(paths)
        }
    }

    #[test]
    #[allow(
        clippy::disallowed_methods,
        reason = "a test replaces a directory to stand in for a mount"
    )]
    fn a_mount_below_the_root_needs_a_full_check_without_a_file_event() {
        use crate::file_batch::outside;
        use rustix::net::{SendFlags, send};
        use std::os::{fd::OwnedFd, unix::net::UnixStream};

        // A local socket can send the same POLLPRI event without a privileged mount.
        fn monitor<'a>(watches: &'a mut Watches, root: &Path) -> (UnixStream, &'a mut Inotify) {
            let (source, events) = UnixStream::pair().unwrap();
            let Ok(folder) = watches.folders.get_mut(root).unwrap() else {
                panic!("the local campaign has a watch");
            };
            folder.mounts = OwnedFd::from(events).into();
            (source, &mut folder.events)
        }

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let campaign = Campaign::local(Uuid::nil(), "Harbour", root);
        fs::create_dir(root.join("Share")).unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let mut watches = Watches::start(&[], Some(&campaign));
        let (source, events) = monitor(&mut watches, root);
        // Leave the old directory and its watch intact. A real mount would
        // send none of the events the rename and creation just queued.
        fs::rename(root.join("Share"), root.join(".old")).unwrap();
        let note = "Share/Ferry.md";
        outside::create(root.join(note), "Mistriver.").unwrap();
        assert!(events.read_events(&mut [0; 8192]).unwrap().count() > 0);
        assert_eq!(watches.paths(root), Some(HashSet::new()));
        send(&source, b"!", SendFlags::OOB).unwrap();
        assert_eq!(
            index.changed_on_disk(Some(&mut watches)),
            Changed::note(campaign.id, note),
            "a newly mounted folder can expose notes without an inotify event"
        );
        assert_eq!(watches.paths(root), Some(HashSet::new()));

        // A mount elsewhere does not discard a local change.
        let (source, _) = monitor(&mut watches, root);
        let local = root.join("Pier.md");
        outside::create(&local, "Low tide.").unwrap();
        send(&source, b"!", SendFlags::OOB).unwrap();
        assert_eq!(watches.paths(root), Some(HashSet::from([local])));

        // A lost mount monitor needs a fresh baseline and one complete check.
        drop(monitor(&mut watches, root).0);
        assert_eq!(watches.paths(root), None);
        assert_eq!(watches.paths(root), Some(HashSet::new()));
    }

    #[test]
    #[allow(
        clippy::disallowed_methods,
        reason = "a test removes the stand-in for a mounted folder"
    )]
    fn an_unreliable_mount_is_remembered_between_checks() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let share = root.join("Share");
        symlink("/proc/sys/fs/inotify", &share).unwrap();
        let proc = Campaign::local(Uuid::nil(), "Share", &share);
        let mut watches = Watches::start(&[], Some(&proc));
        let check = |watches: &mut Watches, root: &Path| {
            assert!(watches.paths(root).is_none());
            let cached = watches.folders.get(root);
            assert!(
                matches!(cached, Some(Err(Failure::Unreliable(path))) if path == &share),
                "remember the unreliable mount instead of trying to watch it again"
            );
        };
        check(&mut watches, &share);

        // The same failure below a local root. A fresh walk skips the
        // symlink, so an unnecessary re-arm would treat the root as local.
        let failed = watches.folders.remove(&share).unwrap();
        watches.folders.insert(root.to_owned(), failed);
        check(&mut watches, root);
        check(&mut watches, root);
        fs::remove_file(&share).unwrap();
        fs::create_dir(&share).unwrap();
        assert!(watches.paths(root).is_none(), "scan once after unmounting");
        let note = share.join("Ferry.md");
        crate::file_batch::outside::create(&note, "The ferry returns.").unwrap();
        assert_eq!(watches.paths(root), Some(HashSet::from([note])));
    }
}
