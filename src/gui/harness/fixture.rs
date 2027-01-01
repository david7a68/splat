//! The files a scenario starts from, built once for each test. A later window of the same
//! scenario gets the same files at the same paths, with the same ids still to come.
use super::{World, character_cache};
use crate::fixtures::Seed;
use crate::hermetic;
use std::cell::RefCell;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use tempfile::TempDir;

/// Own the cached reads for as long as the files, including across restarts.
pub(crate) struct Home(TempDir);

impl Home {
    pub(crate) fn path(&self) -> &Path {
        self.0.path()
    }

    #[cfg(target_os = "linux")]
    fn keep(mut self) -> PathBuf {
        self.0.disable_cleanup(true);
        self.path().to_owned()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        crate::content::work::release_fixture(self.path());
    }
}

struct Built {
    scenario: String,
    seed: Seed,
    home: PathBuf,
    entries: Vec<Entry>,
    next_uuid: u128,
}

enum Entry {
    Folder(PathBuf),
    File(PathBuf, Vec<u8>, SystemTime),
}

thread_local! {
    // Each test has its own thread, so the files go when the test ends.
    static BUILT: RefCell<Vec<Built>> = const { RefCell::new(Vec::new()) };
    #[cfg(target_os = "linux")]
    static FOLDERS: (PathBuf, File) = test_folders();
}

/// A capture can show an absolute path. Keep the same path even when a different
/// worker runs the test. Only another copy of this test waits for the directory.
#[cfg(target_os = "linux")]
fn test_folders() -> (PathBuf, File) {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};

    let root = std::env::temp_dir().join(".splat-gui");
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&root)
        .expect("the private fixture root");
    let info = root.symlink_metadata().unwrap();
    assert!(info.is_dir() && info.mode() & 0o077 == 0);
    assert_eq!(info.uid(), character_cache().metadata().unwrap().uid());

    let thread = std::thread::current();
    let id = super::first_uuid(thread.name().expect("a named GUI test"));
    let dir = root.join(format!("{:08x}", id as u32));
    std::fs::create_dir_all(&dir).expect("the test's fixture directory");
    let lock = File::open(&dir).unwrap();
    lock.lock().expect("exclusive use until the test ends");
    (dir, lock)
}

#[cfg(target_os = "linux")]
#[allow(
    clippy::disallowed_methods,
    reason = "only a crashed test's private fixture"
)]
fn new_home(slot: usize) -> TempDir {
    FOLDERS.with(|(dir, _)| {
        let path = dir.join(slot.to_string());
        if path.exists() {
            restore_folder_access(&path).expect("restore access to interrupted test folders");
            std::fs::remove_dir_all(&path).expect("clear the interrupted test's files");
        }
        home_at(&path)
    })
}

/// A failed save test can leave a read-only directory. Only directories need
/// write access for removal. Never change the target of a fixture's symlink.
#[cfg(target_os = "linux")]
fn restore_folder_access(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let info = path.symlink_metadata()?;
    if info.is_dir() {
        let mut permissions = info.permissions();
        permissions.set_mode(permissions.mode() | 0o700);
        std::fs::set_permissions(path, permissions)?;
        for entry in std::fs::read_dir(path)? {
            restore_folder_access(&entry?.path())?;
        }
    }
    Ok(())
}

impl super::Shell {
    /// A folder outside the campaign whose path can appear in a capture.
    pub(crate) fn external_folder(&self, name: &str) -> TempDir {
        home_at(&self.home().join(name))
    }
}

fn home_at(path: &Path) -> TempDir {
    tempfile::Builder::new()
        .prefix(path.file_name().expect("a folder name"))
        .rand_bytes(0)
        .tempdir_in(path.parent().expect("the temp folder"))
        .expect("a test folder")
}

/// `name`'s folder and world. The caller has set the scenario's first id.
pub(crate) fn open(name: &str, seed: Seed) -> (Home, World) {
    BUILT.with_borrow_mut(|built| {
        // While an earlier window still has the folder, this one gets a folder of its own.
        if let Some(built) = built
            .iter()
            .find(|built| built.scenario == name && built.seed == seed && !built.home.exists())
        {
            let home = Home(built.restore());
            let world = World::existing(&home.path().join(name));
            return (home, world);
        }
        #[cfg(target_os = "linux")]
        let home = Home(new_home(built.len()));
        #[cfg(not(target_os = "linux"))]
        let home = Home(tempfile::tempdir().expect("a test folder"));
        let world = World::build(&home.path().join(name), &character_cache(), name, seed);
        built.push(Built::read(name, seed, home.path()));
        (home, world)
    })
}

impl Built {
    fn read(name: &str, seed: Seed, home: &Path) -> Self {
        let mut entries = Vec::new();
        read_folder(home, &mut entries);
        let next_uuid = hermetic::new_uuid().as_u128();
        hermetic::closed::repeatable_uuids(next_uuid);
        Self {
            scenario: name.to_owned(),
            seed,
            home: home.to_owned(),
            entries,
            next_uuid,
        }
    }

    fn restore(&self) -> TempDir {
        let home = home_at(&self.home);
        for entry in &self.entries {
            match entry {
                Entry::Folder(path) => std::fs::create_dir_all(path),
                // The app can order files by their times, so each keeps its own.
                Entry::File(path, bytes, modified) => {
                    splat_campaign::file_batch::outside::write(path, bytes)
                        .and_then(|()| File::open(path)?.set_modified(*modified))
                }
            }
            .expect("a fixture file");
        }
        // Other tests of this scenario can use its sheets now, so they are written as a build
        // writes them, and never read from here.
        World::cache_sheets(&character_cache(), &self.scenario, self.seed);
        hermetic::closed::repeatable_uuids(self.next_uuid);
        home
    }
}

/// `folder` and all it holds, each folder before its files.
fn read_folder(folder: &Path, entries: &mut Vec<Entry>) {
    entries.push(Entry::Folder(folder.to_owned()));
    for entry in std::fs::read_dir(folder).expect("a fixture folder") {
        let path = entry.expect("a fixture entry").path();
        if path.is_dir() {
            read_folder(&path, entries);
        } else {
            let modified = path.metadata().and_then(|file| file.modified());
            let bytes = std::fs::read(&path).expect("a fixture file");
            entries.push(Entry::File(path, bytes, modified.expect("its time")));
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn fixture_paths_repeat_across_runs_and_live_windows_stay_separate() {
    use crate::content::{keep_campaign_reader, read_campaign};
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::sync::Arc;

    let outside = tempfile::tempdir().unwrap();
    let read_only = std::fs::Permissions::from_mode(0o555);
    std::fs::set_permissions(outside.path(), read_only.clone()).unwrap();
    let run = |interrupt| {
        let target = outside.path().to_owned();
        let permissions = read_only.clone();
        std::thread::Builder::new()
            .name("fixture-paths".into())
            .spawn(move || {
                let (first, _) = open("repeat", Seed::Empty);
                let (second, _) = open("repeat", Seed::Empty);
                assert_ne!(first.path(), second.path());
                let path = first.path().to_owned();
                let parent = File::open(path.parent().unwrap()).unwrap();
                let held = matches!(parent.try_lock(), Err(std::fs::TryLockError::WouldBlock));
                assert!(!path.join("stale").exists());
                // The cache owns the campaign watch even after the last read.
                let owner = Some(uuid::Uuid::nil());
                let other = second.path().join("repeat");
                let _reader = keep_campaign_reader(&other, owner);
                let live = read_campaign(&other, owner).unwrap();
                // Keep eviction by a busy sibling test out of the setup.
                let here = path.join("repeat");
                let reader = keep_campaign_reader(&here, owner);
                let closed = Arc::downgrade(&read_campaign(&here, owner).unwrap());
                assert!(closed.upgrade().is_some());
                drop(reader);
                drop(first);
                assert!(
                    closed.upgrade().is_none(),
                    "the closed fixture still has a cached campaign reader"
                );
                assert!(Arc::ptr_eq(&live, &read_campaign(&other, owner).unwrap()));
                let (restored, _) = open("repeat", Seed::Empty);
                assert_eq!(restored.path(), path);
                assert!(second.path().join("repeat").is_dir());
                if interrupt {
                    let stale = restored.keep().join("stale");
                    std::fs::create_dir(&stale).unwrap();
                    tempfile::NamedTempFile::new_in(&stale)
                        .unwrap()
                        .keep()
                        .unwrap();
                    #[expect(
                        clippy::disallowed_methods,
                        reason = "test that fixture cleanup leaves a linked temporary directory alone"
                    )]
                    symlink(target, stale.join("link")).unwrap();
                    std::fs::set_permissions(stale, permissions).unwrap();
                }
                (path, held)
            })
            .unwrap()
            .join()
            .unwrap()
    };
    let (first, locked) = run(true);
    let (second, relocked) = run(false);
    assert_eq!(first, second, "a fresh run must show the same folder");
    assert!(outside.path().metadata().unwrap().permissions().readonly());
    assert!(
        locked && relocked,
        "concurrent runs must wait for the folder"
    );
}
