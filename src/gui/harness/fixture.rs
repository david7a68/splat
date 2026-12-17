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
}

/// `name`'s folder and world. The caller has set the scenario's first id.
pub(super) fn open(name: &str, seed: Seed) -> (TempDir, World) {
    BUILT.with_borrow_mut(|built| {
        // While an earlier window still has the folder, this one gets a folder of its own.
        if let Some(built) = built
            .iter()
            .find(|built| built.scenario == name && built.seed == seed && !built.home.exists())
        {
            let home = built.restore();
            let world = World::existing(&home.path().join(name));
            return (home, world);
        }
        let home = tempfile::tempdir().expect("a test folder");
        let world = World::build(&home.path().join(name), &character_cache(), name, seed)
            .unwrap_or_else(|error| panic!("{name}: could not build its world: {error}"));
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
        let home = tempfile::Builder::new()
            .prefix(self.home.file_name().expect("a folder name"))
            .rand_bytes(0)
            .tempdir_in(self.home.parent().expect("the temp folder"))
            .expect("the folder of the window before");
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
        World::cache_sheets(&character_cache(), &self.scenario, self.seed)
            .unwrap_or_else(|error| panic!("{}: its sheets: {error}", self.scenario));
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

#[test]
fn a_later_window_starts_from_the_first_files() {
    const NAME: &str = "fixture-again";
    let files = |folder: &Path| {
        let mut entries = Vec::new();
        read_folder(folder, &mut entries);
        let mut files: Vec<_> = entries
            .into_iter()
            .filter_map(|entry| match entry {
                Entry::File(path, bytes, modified) => Some((path, bytes, modified)),
                Entry::Folder(_) => None,
            })
            .collect();
        files.sort();
        files
    };
    // The shared cache keeps no times.
    let sheets = |world: &World| {
        let campaign = world.app().campaigns.active_id().expect("a campaign");
        let files = files(&character_cache().join(campaign.to_string()));
        files.into_iter().map(|(path, bytes, _)| (path, bytes))
    };
    let open = || {
        hermetic::closed::repeatable_uuids(super::first_uuid(NAME));
        let (home, world) = open(NAME, Seed::Campaign);
        (home, world, hermetic::new_uuid())
    };
    let (home, world, id) = open();
    let first = files(home.path());
    let first_sheets: Vec<_> = sheets(&world).collect();
    // The first window keeps its folder while it is open.
    let (other, ..) = open();
    // The first window's test changes every file and leaves one more.
    for (path, ..) in &first {
        splat_campaign::file_batch::outside::write(path, "changed").unwrap();
    }
    for (path, bytes) in &first_sheets {
        let changed = [bytes, b"\n".as_slice()].concat();
        splat_campaign::file_batch::outside::write(path, changed).unwrap();
    }
    splat_campaign::file_batch::outside::write(home.path().join("extra.md"), "more").unwrap();
    drop((home, other));
    let (home, world, again) = open();
    assert!(
        files(home.path()) == first,
        "the same paths, words and times"
    );
    assert!(sheets(&world).eq(first_sheets), "the same sheets");
    assert_eq!(again, id, "the next id is the same");
}
