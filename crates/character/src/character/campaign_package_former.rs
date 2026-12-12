//! The older form of `Campaign Package/Package.md`, and its one conversion to the current form.
//! Saved formats are `advance once` (`AGENTS.md`): the writer reads the current form only, and a
//! campaign of the older form is converted the first time its manifest is read. This module
//! goes when the owner's campaigns are converted.
//!
//! Unversioned manifests need campaign paths. Form 2 already has those paths.
//! Both need the source IDs of package routes. Keep pending moves and all other fields.
use super::*;

/// A route of the older form.
#[derive(Deserialize)]
struct Before {
    name: String,
    kind: String,
    id: Uuid,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    package: Option<Uuid>,
    #[serde(default)]
    sources: Vec<String>,
    #[serde(default)]
    link: Option<String>,
}

/// Converts the manifest that holds `text` (the bytes read) in place, under the save lock,
/// guarded by those bytes. A campaign route's path comes from the notes that were read: the
/// note with its id at the path its name gives, else the first note with its id inside the
/// campaign package in path order, else the path its name gives. A file that cannot be read
/// counts as not being the note: if it was, the DM gets a second file at the named path after
/// the next save, and the rule for two notes with one id names both once it is repaired.
pub(super) fn convert(saving: &Saving, campaign: &Path, text: &str) -> Result<(), String> {
    let entry = Entry::parse(MANIFEST, text)?;
    // What was read is enough: an unreadable file counts as not being the note, so one wrong
    // file does not stop every sheet save of the campaign.
    let notes = if entry.fields.contains_key(FORM) {
        None
    } else {
        Some(Notes::read(campaign, KeyScope::Campaign)?)
    };
    let before: BTreeMap<String, Before> = match entry.fields.get(ROUTES) {
        Some(value) => serde_yaml_ng::from_value(value.clone())
            .map_err(|e| format!("Invalid campaign package routes: {e}"))?,
        None => BTreeMap::new(),
    };
    let routes: BTreeMap<String, Route> = before
        .into_iter()
        .map(|(key, mut route)| {
            let place = match (route.package, &notes) {
                (Some(package), _) => {
                    // The old writer stored only this one source on a package route.
                    // Preserve it. Only a generated note proves more IDs belong together.
                    if !route.sources.contains(&key) {
                        route.sources.push(key.clone());
                    }
                    Place::Package {
                        package,
                        link: route.link,
                    }
                }
                (None, None) => Place::Campaign {
                    path: route
                        .path
                        .ok_or_else(|| format!("{MANIFEST} has no path for {key}."))?,
                },
                (None, Some(notes)) => {
                    let named = note_path_for(&route.kind, &route.name, route.id);
                    // From the index of ids: no walk of every note for each route.
                    let path = if notes.route_note(route.id, &named).here().is_some() {
                        named
                    } else {
                        notes
                            .with_id(route.id)
                            .filter(|entry| in_folder(&entry.path))
                            .map(|entry| entry.path.as_str())
                            .min()
                            .map_or(named, str::to_owned)
                    };
                    Place::Campaign { path }
                }
            };
            Ok((
                key,
                Route {
                    name: route.name,
                    kind: route.kind,
                    id: route.id,
                    place,
                    sources: route.sources,
                },
            ))
        })
        .collect::<Result<_, String>>()?;
    let mut changes = vec![
        (FORM, Some(serde_yaml_ng::Value::from(FORM_NOW))),
        (
            ROUTES,
            Some(serde_yaml_ng::to_value(&routes).map_err(|e| e.to_string())?),
        ),
    ];
    if entry
        .fields
        .get(MOVES)
        .and_then(serde_yaml_ng::Value::as_mapping)
        .is_some_and(|moves| moves.is_empty())
    {
        changes.push((MOVES, None));
    }
    let converted = crate::content::formats::patch_model(text, &changes)?;
    replace(saving, &campaign.join(MANIFEST), Some(text), &converted)
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::super::tests::tree;
    use super::*;

    /// The conversion reads the index of ids: doubling the notes and the routes no more than
    /// doubles the walk (a walk of every note for each route would quadruple it).
    #[test]
    fn the_conversion_walks_the_notes_once() {
        let walk = |count: u128| {
            let campaign = tempfile::tempdir().unwrap();
            let folder = campaign.path().join(FOLDER).join("Items");
            fs::create_dir_all(&folder).unwrap();
            let mut routes = String::new();
            for at in 0..count {
                let id = Uuid::from_u128(100 + at);
                fs::write(
                    folder.join(format!("Thing {at}.md")),
                    crate::content::formats::fixture(
                        "Fixture.md",
                        &format!("splat_id: {id}\nsplat_kind: item\nsplat_name: Thing {at}\nsplat_item:\n  category: gear\n"),
                        "",
                    )
                    .unwrap(),
                )
                .unwrap();
                routes.push_str(&format!(
                    "  key{at}:\n    name: Thing {at}\n    kind: item\n    id: {id}\n"
                ));
            }
            let older = crate::content::formats::fixture(
                MANIFEST,
                &format!(
                    "splat_id: {}\nsplat_kind: package\nsplat_name: Campaign Package\nsplat_namespace: campaign_package_x\nsplat_import_routes:\n{routes}",
                    Uuid::from_u128(9)
                ),
                "\n# Campaign Package\n",
            )
            .unwrap();
            fs::write(campaign.path().join(MANIFEST), older).unwrap();
            super::super::proof::WALKED.set(0);
            let manifest = Manifest::read(&saving(), campaign.path()).unwrap();
            assert_eq!(manifest.routes.len() as u128, count);
            super::super::proof::WALKED.get()
        };
        let (once, twice) = (walk(40), walk(80));
        assert!(
            twice <= 2 * once,
            "40 notes and routes: {once} places; 80: {twice}"
        );
    }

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
        assert_eq!(manifest.routes["shared"].sources, ["shared"]);
        // The record is as it was.
        assert_eq!(manifest.moves["item:1:8"].owed, [Uuid::from_u128(8)]);
        // The whole trees: only the manifest changed, and no file came or went.
        let after = tree(campaign.path());
        let mut expected = before.clone();
        expected.insert(MANIFEST.to_owned(), after[MANIFEST].clone());
        assert_eq!(after, expected, "no other file changed");
        // Once: the file is of the current form now, and a second read changes nothing.
        let text = fs::read_to_string(campaign.path().join(MANIFEST)).unwrap();
        assert!(text.contains("splat_import_form: 3"), "{text}");
        let _ = Manifest::read(&saving(), campaign.path()).unwrap();
        assert_eq!(tree(campaign.path()), after);

        // Form 2 already has paths. Never guess a replacement from a renamed file.
        let second = text
            .replace("splat_import_form: 3", "splat_import_form: 2")
            .replace("Old wand.md", "Missing wand.md")
            .replace(">   sources:\n>   - shared\n", "");
        assert!(!second.contains("- shared"), "{second}");
        fs::write(campaign.path().join(MANIFEST), &second).unwrap();
        let converted = Manifest::read(&saving(), campaign.path()).unwrap();
        assert_eq!(
            converted.routes["item:1:8"].path(),
            Some("Campaign Package/Items/Missing wand.md")
        );
        assert_eq!(converted.routes["shared"].sources, ["shared"]);
        assert_eq!(converted.moves, manifest.moves);
        // A form-2 campaign that already finished its moves needs no journal.
        let empty = crate::content::formats::patch_model(
            &second,
            &[(
                MOVES,
                Some(serde_yaml_ng::Value::Mapping(Default::default())),
            )],
        )
        .unwrap();
        assert!(empty.contains(MOVES));
        fs::write(campaign.path().join(MANIFEST), empty).unwrap();
        let clean = Manifest::read(&saving(), campaign.path()).unwrap();
        assert!(!clean.moves_field);
        assert_eq!(clean.routes, converted.routes);
        fs::write(campaign.path().join(MANIFEST), &text).unwrap();

        // A form field that is there, but not a known number, is not the older form: it is an
        // error that names the file and the value, and nothing is written.
        let current = fs::read_to_string(campaign.path().join(MANIFEST)).unwrap();
        assert!(
            current.contains("path=splat_import_moves"),
            "a record in place: {current}"
        );
        for form in ["'2'", "4", "two"] {
            fs::write(
                campaign.path().join(MANIFEST),
                current.replace(
                    "splat_import_form: 3",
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

        // A note that cannot be read does not stop the conversion: the paths come from the
        // notes that were read, the broken file keeps its bytes, and a sheet save works.
        fs::write(campaign.path().join(MANIFEST), &older).unwrap();
        let broken = "---\nsplat_schema: [\n---\n";
        fs::write(campaign.path().join("Broken.md"), broken).unwrap();
        // The first read of the older form is a sheet save's: it converts and saves.
        super::super::tests::character(301, "Cedar", &[(30, "Lamp", "A small brass lamp.")])
            .save_campaign_copy_to(campaign.path(), &Destinations::new(campaign_id, Vec::new()))
            .unwrap();
        let manifest = Manifest::read(&saving(), campaign.path()).unwrap();
        assert_eq!(
            manifest.routes["item:1:8"].path(),
            Some("Campaign Package/Items/Old wand.md")
        );
        assert_eq!(
            manifest.routes["gone"].path(),
            Some(note_path_for("item", "Orb", gone).as_str())
        );
        let text = fs::read_to_string(campaign.path().join(MANIFEST)).unwrap();
        assert!(text.contains("splat_import_form: 3"), "{text}");
        assert_eq!(
            fs::read_to_string(campaign.path().join("Broken.md")).unwrap(),
            broken
        );
    }
}
