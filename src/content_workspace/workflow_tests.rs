#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use super::*;

#[cfg(feature = "test-support")]
pub fn package_copy_keeps_original_entries_encounters_and_byte_exact_undo(
    temp: &tempfile::TempDir,
    original: &Module,
    campaign: Campaign,
) {
    let copied = temp.path().join("copy");
    fs::create_dir(&copied).unwrap();
    let (entries, errors) = content::read_directory(&original.path).unwrap();
    assert!(errors.is_empty());
    let before: Vec<_> = entries
        .iter()
        .map(|e| {
            let text = fs::read_to_string(original.path.join(&e.path)).unwrap();
            let to = copied.join(&e.path);
            fs::create_dir_all(to.parent().unwrap()).unwrap();
            fs::write(to, &text).unwrap();
            (e.path.clone(), text)
        })
        .collect();
    let copy = PackageCopy::write_owner(&copied, "New Marches", "package").unwrap();
    let modules = [original.clone(), copy.module.clone()];
    let catalogue = Catalogue::load(&modules, Some(&campaign)).unwrap();
    assert!(catalogue.errors.is_empty(), "{:?}", catalogue.errors);
    for entry in &entries {
        assert_eq!(catalogue.entries[&entry.id].owner, original.id);
        assert_eq!(
            fs::read_to_string(original.path.join(&entry.path)).unwrap(),
            before.iter().find(|(p, _)| p == &entry.path).unwrap().1
        );
    }
    let (copies, _) = content::read_directory(&copied).unwrap();
    assert_eq!(copies.len(), entries.len());
    for entry in &copies {
        assert!(
            !entries
                .iter()
                .any(|old| old.id == entry.id || old.key == entry.key)
        );
        assert_eq!(catalogue.entries[&entry.id].owner, copy.module.id);
        for reference in content::required_references(entry).or_stop().unwrap() {
            assert!(catalogue.resolve(&reference).is_ok());
        }
    }
    for name in ["Bridge Ambush", "Shrine of Cinders"] {
        let encounter = catalogue
            .entries
            .values()
            .find(|e| e.entry.name == name)
            .unwrap();
        let refs = content::required_references(&encounter.entry)
            .or_stop()
            .unwrap();
        assert!(!refs.is_empty());
        for reference in refs {
            assert!(catalogue.resolve(&reference).is_ok());
        }
    }
    copy.undo().unwrap();
    for (path, text) in &before {
        assert_eq!(fs::read(copied.join(path)).unwrap(), text.as_bytes());
    }
    let copy = PackageCopy::write_owner(&copied, "New Marches", "package").unwrap();
    fs::write(copied.join("Package.md"), "A later edit").unwrap();
    assert!(copy.undo().is_err());
    let edits = &copy.notes.edits;
    for ((_, path), change) in edits.files.iter().zip(edits.act.files()) {
        if path != "Package.md" {
            let now = fs::read_to_string(copied.join(path)).unwrap();
            assert_eq!(now, change.after);
        }
    }
}
