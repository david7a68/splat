//! Which package a name in `Campaign.md` means, from one reading of the package files.
use super::{Entry, formats::Readable, is_note_file};
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// A package in the settings.
#[derive(Clone, Debug)]
pub struct Registered {
    pub id: Uuid,
    pub name: String,
    pub path: PathBuf,
}

/// The names of the packages, as their folders are now. Each act reads them one time.
#[derive(Default)]
pub struct PackageNames {
    pub registered: Vec<Registered>,
    /// The package files that Splat can use, and the one of the built-in package.
    pub known: Readable,
    /// A registered package that Splat cannot use now. Its names are not known.
    pub unusable: Option<Unusable>,
}

pub struct Unusable {
    pub id: Uuid,
    pub name: String,
    pub repair: &'static str,
}

impl PackageNames {
    pub fn read(registered: Vec<Registered>) -> Self {
        let mut known: Vec<_> = packages(super::builtin::entries()).collect();
        let mut unusable = None;
        for package in &registered {
            match manifest(package) {
                Ok(manifest) => known.push(manifest),
                Err(repair) => {
                    unusable.get_or_insert_with(|| Unusable {
                        id: package.id,
                        name: package.name.clone(),
                        repair,
                    });
                }
            }
        }
        Self {
            known: Readable::new(&known),
            registered,
            unusable,
        }
    }
}

fn packages(entries: &[Entry]) -> impl Iterator<Item = Entry> + '_ {
    let packages = entries.iter().filter(|entry| entry.kind == "package");
    packages.cloned()
}

/// The one package file of the folder, or what the DM must do first.
fn manifest(package: &Registered) -> Result<Entry, &'static str> {
    if !package.path.is_dir() {
        return Err("Bring the folder back");
    }
    let mut found = package_files(&package.path);
    if found.is_empty() {
        // The file can have another name. Only this rare case reads all the notes.
        let folder = super::read_folder(&package.path).ok();
        found.extend(folder.iter().flat_map(|folder| packages(&folder.entries)));
    }
    if found.len() > 1 {
        return Err("Keep one package file in its folder");
    }
    let own = found.pop().filter(|manifest| manifest.id == package.id);
    own.ok_or("Repair its Package.md")
}

/// `Package.md`, and the copies that a sync puts beside it.
fn package_files(root: &Path) -> Vec<Entry> {
    let files = std::fs::read_dir(root).into_iter().flatten().flatten();
    let notes = files.filter_map(|file| {
        let name = file.file_name().to_string_lossy().into_owned();
        if !is_note_file(Path::new(&name)) || !name.to_lowercase().contains("package") {
            return None;
        }
        let text = std::fs::read_to_string(file.path()).ok()?;
        Entry::parse(&name, &text).ok()
    });
    notes.filter(|entry| entry.kind == "package").collect()
}
