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
    pub known: Readable,
    /// The registered packages that Splat cannot use now. Only their names in Settings are known.
    pub unusable: Vec<Unusable>,
}

pub struct Unusable {
    pub id: Uuid,
    pub name: String,
    pub repair: &'static str,
}

impl PackageNames {
    pub fn read(registered: Vec<Registered>) -> Self {
        Self::read_with(registered, None)
    }

    /// Only a single manifest can supply an alias. A second one may have
    /// arrived under any filename since the page read the folder.
    pub(super) fn check_alias(&self, id: Uuid, words: &str) -> Result<(), Unusable> {
        let Some(package) = self.registered.iter().find(|p| p.id == id) else {
            return Ok(());
        };
        if super::links::fold(Readable::bare(words)) == super::links::fold(&package.name) {
            return Ok(());
        }
        let root = &package.path;
        let slot = super::folder_slot(root, None);
        let mut verified = slot.aliases.lock().unwrap_or_else(|e| e.into_inner());
        // Keep a watch only after a successful check. A missed event, a
        // changed file or an unsupported filesystem requires another read.
        if let Some(watch) = verified.as_mut()
            && watch.paths(root).is_some_and(|paths| paths.is_empty())
        {
            return Ok(());
        }
        *verified = None;
        let watch = crate::watch::Watch::start(root);
        let folder = super::read_folder(root).ok();
        let mut files = folder.iter().flat_map(|folder| packages(&folder.entries));
        if let Some(file) = files.next()
            && files.next().is_none()
            && file.id == id
            && Readable::new([&file]).package(words) == Some(id)
        {
            *verified = Some(watch);
            return Ok(());
        }
        Err(Unusable {
            id,
            name: package.name.clone(),
            repair: "Check the package file in its folder",
        })
    }

    /// A copied package and the campaign choice that uses it will be saved together.
    pub fn with_copy(registered: Vec<Registered>, copy: &Entry) -> Self {
        Self::read_with(registered, Some(copy))
    }

    fn read_with(registered: Vec<Registered>, copy: Option<&Entry>) -> Self {
        let mut known: Vec<_> = packages(super::builtin::entries()).collect();
        let mut unusable = Vec::new();
        for package in &registered {
            if let Some(copy) = copy.filter(|entry| entry.id == package.id) {
                known.push(copy.clone());
                continue;
            }
            match manifest(package) {
                Ok(manifest) => known.push(manifest),
                Err(repair) => unusable.push(Unusable {
                    id: package.id,
                    name: package.name.clone(),
                    repair,
                }),
            }
        }
        Self {
            known: known_names(known, &registered),
            registered,
            unusable,
        }
    }
}

/// What a name in `Campaign.md` can mean: these package files. A registered package without one has
/// its name in Settings, so a line with that name does not go to another package.
pub fn known_names(mut files: Vec<Entry>, registered: &[Registered]) -> Readable {
    let manifest = packages(super::builtin::entries()).next();
    for package in registered {
        if let Some(manifest) = &manifest
            && !files.iter().any(|file| file.id == package.id)
        {
            let mut file = manifest.clone();
            (file.id, file.name, file.key) = (package.id, package.name.clone(), None);
            file.fields = Default::default();
            files.push(file);
        }
    }
    Readable::new(&files)
}

fn packages(entries: &[Entry]) -> impl Iterator<Item = Entry> + '_ {
    let packages = entries.iter().filter(|entry| entry.kind == "package");
    packages.cloned()
}

/// The one package file of the folder, or what the DM must do first.
fn manifest(package: &Registered) -> Result<Entry, &'static str> {
    current_manifest(&package.path)?
        .filter(|manifest| manifest.id == package.id)
        .ok_or("Repair its Package.md")
}

/// Read the current package identity without walking a whole package for each edit.
pub fn current_manifest(root: &Path) -> Result<Option<Entry>, &'static str> {
    if !root.is_dir() {
        return Err("Bring the folder back");
    }
    let mut found = package_files(root);
    if found.is_empty() && !unreadable(&root.join("Package.md")) {
        // The file can have another name. Only this rare case reads all the notes.
        let folder = super::read_folder(root).ok();
        found.extend(folder.iter().flat_map(|folder| packages(&folder.entries)));
    }
    if found.len() > 1 {
        return Err("Keep one package file in its folder");
    }
    Ok(found.pop())
}

/// The file is there, and Splat cannot tell what it is. A note of another kind is no fault.
fn unreadable(path: &Path) -> bool {
    match std::fs::read_to_string(path) {
        Ok(text) => {
            let (note, faults) = super::file_reading("Package.md", &text);
            !faults.is_empty() || note && Entry::parse("Package.md", &text).is_err()
        }
        Err(error) => error.kind() != std::io::ErrorKind::NotFound,
    }
}

/// Recheck the files the catalogue found, plus new sync copies of Package.md.
/// Only the paths come from the previous read. Always parse today's contents.
fn package_files(root: &Path) -> Vec<Entry> {
    let slot = super::folder_slot(root, None);
    let prior = slot
        .parsed
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let known = prior
        .iter()
        .flat_map(|folder| folder.package_paths.iter().cloned());
    let files = std::fs::read_dir(root).into_iter().flatten().flatten();
    let copies = files.filter_map(|file| {
        let name = file.file_name().to_string_lossy().into_owned();
        (is_note_file(Path::new(&name)) && name.to_lowercase().contains("package")).then_some(name)
    });
    let paths = known
        .chain(copies)
        .collect::<std::collections::BTreeSet<_>>();
    let notes = paths.into_iter().filter_map(|name| {
        let text = std::fs::read_to_string(root.join(&name)).ok()?;
        Entry::parse(&name, &text).ok()
    });
    notes.filter(|entry| entry.kind == "package").collect()
}
