//! The older form of `Campaign Package/Package.md`, and its one conversion to the current form.
//! Saved formats are `advance once` (`AGENTS.md`): the writer reads the current form only, and a
//! campaign of the older form is converted the first time its manifest is read. This module
//! goes when the owner's campaigns are converted.
//!
//! The older form had no `splat_import_form`, and its campaign routes had no `path`. The
//! conversion gives each campaign route its note's path and writes `splat_import_form: 2`. It
//! changes no other field of the file, and no other file.
use super::*;

/// A route of the older form.
#[derive(Deserialize)]
struct Before {
    name: String,
    kind: String,
    id: Uuid,
    #[serde(default)]
    package: Option<Uuid>,
    #[serde(default)]
    sources: Vec<String>,
    #[serde(default)]
    link: Option<String>,
}

/// Converts the manifest that holds `text` (the bytes read) in place, under the save lock,
/// guarded by those bytes. A campaign route's path is the note with its id inside the campaign
/// package: the one at the path its name gives when it is there, else the first in path order;
/// when no note has the id, the path its name gives. It needs a complete read: while a note
/// cannot be read, the manifest stays as it is, and the error names the file.
pub(super) fn convert(saving: &Saving, campaign: &Path, text: &str) -> Result<(), String> {
    let entry = Entry::parse(MANIFEST, text)?;
    let notes = Notes::read(campaign)?;
    if let Err(unreadable) = notes.complete() {
        return Err(format!(
            "{MANIFEST} is in an older form, and Splat converts it once every note can be read. {}",
            unreadable.words()
        ));
    }
    let before: BTreeMap<String, Before> = match entry.fields.get(ROUTES) {
        Some(value) => serde_yaml_ng::from_value(value.clone())
            .map_err(|e| format!("Invalid campaign package routes: {e}"))?,
        None => BTreeMap::new(),
    };
    let routes: BTreeMap<String, Route> = before
        .into_iter()
        .map(|(key, route)| {
            let place = match route.package {
                Some(package) => Place::Package {
                    package,
                    link: route.link,
                },
                None => {
                    let named = note_path_for(&route.kind, &route.name, route.id);
                    let mut paths: Vec<&str> = notes
                        .entries()
                        .iter()
                        .filter(|entry| entry.id == route.id && in_folder(&entry.path))
                        .map(|entry| entry.path.as_str())
                        .collect();
                    paths.sort_unstable();
                    let path = if paths.contains(&named.as_str()) {
                        named
                    } else {
                        paths.first().map_or(named, |path| (*path).to_owned())
                    };
                    Place::Campaign { path }
                }
            };
            (
                key,
                Route {
                    name: route.name,
                    kind: route.kind,
                    id: route.id,
                    place,
                    sources: route.sources,
                },
            )
        })
        .collect();
    let changes = [
        (FORM, Some(serde_yaml_ng::Value::from(FORM_NOW))),
        (
            ROUTES,
            Some(serde_yaml_ng::to_value(&routes).map_err(|e| e.to_string())?),
        ),
    ];
    let converted = crate::content::formats::patch_model(text, &changes)?;
    replace(saving, &campaign.join(MANIFEST), Some(text), &converted)
}

#[cfg(test)]
mod tests {
    use super::super::tests::tree;
    use super::*;

    #[test]
    fn an_older_manifest_is_converted_once_and_no_other_file_changes() {
        let campaign = tempfile::tempdir().unwrap();
        let campaign_id = Uuid::from_u128(1);
        let (wand, rod, gone) = (Uuid::from_u128(3), Uuid::from_u128(4), Uuid::from_u128(5));
        let folder = campaign.path().join(FOLDER).join("Items");
        fs::create_dir_all(&folder).unwrap();
        let note = |id: Uuid, name: &str| {
            crate::content::formats::fixture(
                "Fixture.md",
                &format!("splat_id: {id}\nsplat_kind: item\nsplat_name: {name}\nsplat_item:\n  category: gear\n"),
                &format!("\n# {name}\n"),
            )
            .unwrap()
        };
        // The wand's note is not at the path its name gives: the conversion finds it by id.
        fs::write(folder.join("Old wand.md"), note(wand, "Wand")).unwrap();
        fs::write(
            campaign.path().join(note_path_for("item", "Rod", rod)),
            note(rod, "Rod"),
        )
        .unwrap();
        let older = crate::content::formats::fixture(
            MANIFEST,
            &format!(
                "splat_id: {}\nsplat_kind: package\nsplat_name: Campaign Package\nsplat_namespace: campaign_package_{}\nsplat_import_routes:\n  item:1:8:\n    name: Wand\n    kind: item\n    id: {wand}\n    sources:\n    - item:1:8\n  hashkey:\n    name: Rod\n    kind: item\n    id: {rod}\n  gone:\n    name: Orb\n    kind: item\n    id: {gone}\n  shared:\n    name: Staff\n    kind: item\n    id: {}\n    package: {}\n    link: ../../package/Staff.md\nsplat_import_moves:\n  item:1:8:\n    from:\n    - route: hashkey\n      entry: {rod}\n      note: {}\n    owed:\n    - {}\n",
                package_id(campaign_id),
                campaign_id.simple(),
                Uuid::from_u128(6),
                Uuid::from_u128(7),
                note_path_for("item", "Rod", rod),
                Uuid::from_u128(8),
            ),
            "\n# Campaign Package\n",
        )
        .unwrap();
        fs::write(campaign.path().join(MANIFEST), &older).unwrap();
        let before = tree(campaign.path());

        let manifest = Manifest::read(&saving(), campaign.path()).unwrap();
        let path = |key: &str| manifest.routes[key].path().map(str::to_owned);
        assert_eq!(
            path("item:1:8").as_deref(),
            Some("Campaign Package/Items/Old wand.md")
        );
        assert_eq!(path("hashkey"), Some(note_path_for("item", "Rod", rod)));
        assert_eq!(path("gone"), Some(note_path_for("item", "Orb", gone)));
        assert_eq!(
            manifest.routes["shared"].place,
            Place::Package {
                package: Uuid::from_u128(7),
                link: Some("../../package/Staff.md".into())
            }
        );
        assert_eq!(manifest.routes["item:1:8"].sources, ["item:1:8"]);
        // The record is as it was.
        assert_eq!(manifest.moves["item:1:8"].owed, [Uuid::from_u128(8)]);
        let after = tree(campaign.path());
        let changed: Vec<&String> = after
            .keys()
            .filter(|path| before.get(*path) != after.get(*path))
            .collect();
        assert_eq!(changed, [MANIFEST], "no other file changed");
        // Once: the file is of the current form now, and a second read changes nothing.
        let text = fs::read_to_string(campaign.path().join(MANIFEST)).unwrap();
        assert!(text.contains("splat_import_form: 2"), "{text}");
        let _ = Manifest::read(&saving(), campaign.path()).unwrap();
        assert_eq!(tree(campaign.path()), after);

        // A form field that is there, but not the number 2, is not the older form: it is an
        // error that names the file and the value, and nothing is written.
        let current = fs::read_to_string(campaign.path().join(MANIFEST)).unwrap();
        assert!(
            current.contains("path=splat_import_moves"),
            "a record in place: {current}"
        );
        for form in ["'2'", "3", "two"] {
            fs::write(
                campaign.path().join(MANIFEST),
                current.replace(
                    "splat_import_form: 2",
                    &format!("splat_import_form: {form}"),
                ),
            )
            .unwrap();
            let before = tree(campaign.path());
            let error = Manifest::read(&saving(), campaign.path()).err().unwrap();
            assert!(
                error.contains(MANIFEST) && error.contains(&format!("splat_import_form: {form}")),
                "{error}"
            );
            assert_eq!(tree(campaign.path()), before, "{form}: nothing written");
        }

        // While a note cannot be read, the manifest stays in the older form, and the error
        // names the file.
        fs::write(campaign.path().join(MANIFEST), &older).unwrap();
        fs::write(
            campaign.path().join("Broken.md"),
            "---\nsplat_schema: [\n---\n",
        )
        .unwrap();
        let error = Manifest::read(&saving(), campaign.path()).err().unwrap();
        assert!(error.contains("Broken.md"), "{error}");
        assert_eq!(
            fs::read_to_string(campaign.path().join(MANIFEST)).unwrap(),
            older
        );
    }
}
