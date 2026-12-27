//! Lookup checks files when the window is activated or a sync asks for it.
//! Drain the kernel queue at that point, so a write just before the check
//! cannot still be on its way from another thread.
use super::*;
#[cfg(target_os = "linux")]
use splat_content::watch::Watch;
use std::path::Path;

/// Each folder has its own coverage. A lost watch on one package costs a
/// walk of that package alone.
#[derive(Default)]
pub(super) struct Watches {
    #[cfg(target_os = "linux")]
    folders: HashMap<PathBuf, Watch>,
    #[cfg(all(test, target_os = "linux"))]
    pub(super) retired: Option<std::sync::mpsc::Sender<std::thread::ThreadId>>,
}

#[cfg(all(test, target_os = "linux"))]
impl Drop for Watches {
    fn drop(&mut self) {
        if let Some(retired) = &self.retired {
            let _ = retired.send(std::thread::current().id());
        }
    }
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
        self.folders.insert(root.to_owned(), Watch::start(root));
        #[cfg(not(target_os = "linux"))]
        let _ = root;
    }

    /// None means to compare all stamps. Arm the replacement before the
    /// comparison, so a write while reading is in the next batch too.
    pub(super) fn paths(&mut self, root: &Path) -> Option<HashSet<PathBuf>> {
        #[cfg(target_os = "linux")]
        if let Some(folder) = self.folders.get_mut(root) {
            return folder.paths(root);
        }
        self.arm(root);
        None
    }
}

#[cfg(all(test, target_os = "linux"))]
mod linux {
    use super::*;
    use std::fs;

    #[test]
    #[allow(
        clippy::disallowed_methods,
        reason = "a test replaces a directory to stand in for a mount"
    )]
    fn a_mount_below_the_root_needs_a_full_check_without_a_file_event() {
        use crate::file_batch::outside;
        use rustix::net::{SendFlags, send};

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let campaign = Campaign::local(Uuid::nil(), "Harbour", root);
        fs::create_dir(root.join("Share")).unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let mut watches = Watches::start(&[], Some(&campaign));
        let (source, events) = watches.folders.get_mut(root).unwrap().monitor_for_test();
        // Leave the old directory and its watch intact. A real mount would
        // send none of the events the rename and creation just queued.
        fs::rename(root.join("Share"), root.join(".old")).unwrap();
        let note = "Share/Ferry.md";
        outside::create(root.join(note), "Mistriver.").unwrap();
        assert!(events.read_events(&mut [0; 8192]).unwrap().count() > 0);
        assert_eq!(watches.paths(root), Some(HashSet::new()));
        send(&source, b"!", SendFlags::OOB).unwrap();
        assert_eq!(
            index.changed_on_disk(Some(&mut watches)).0,
            Changed::note(campaign.id, note),
            "a newly mounted folder can expose notes without an inotify event"
        );
        assert_eq!(watches.paths(root), Some(HashSet::new()));

        // A mount elsewhere does not discard a local change.
        let (source, _) = watches.folders.get_mut(root).unwrap().monitor_for_test();
        let local = root.join("Pier.md");
        outside::create(&local, "Low tide.").unwrap();
        send(&source, b"!", SendFlags::OOB).unwrap();
        assert_eq!(watches.paths(root), Some(HashSet::from([local])));

        // A lost mount monitor needs a fresh baseline and one complete check.
        drop(watches.folders.get_mut(root).unwrap().monitor_for_test().0);
        assert_eq!(watches.paths(root), None);
        assert_eq!(watches.paths(root), Some(HashSet::new()));
    }
}
