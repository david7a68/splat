#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use super::*;

fn note(key: &str, kind: &str, extra: &str, body: &str) -> String {
    let fields = format!(
        "splat_id: {}\nsplat_kind: {kind}\nsplat_key: 'test:{key}'\nsplat_name: Example\n{extra}\n",
        Uuid::new_v4()
    );
    crate::content::formats::fixture("Fixture.md", &fields, body)
        .unwrap_or_else(|_| format!("---\nsplat_schema: 2\n{fields}---\n{body}"))
}

fn parse(key: &str, kind: &str, extra: &str, body: &str) -> Entry {
    Entry::parse(key, &note(key, kind, extra, body)).unwrap()
}

fn table(marker: &str, rows: &str) -> String {
    format!(
        "<!-- splat:inventory{marker} -->\n\n| Key | Item | Quantity | Equipment |\n| --- | --- | --- | --- |\n{rows}\n"
    )
}

/// Each way a file can claim an id, and two files that claim none.
#[test]
fn a_folder_finds_each_file_that_claims_an_id() {
    let id = Uuid::from_u128(7);
    let entry = note("quay", "rule", "", "The quay.\n");
    let own = Entry::parse("Quay.md", &entry).unwrap().id.to_string();
    let entry = entry.replace(&own, &id.to_string());
    let session = format!("---\nsession_id: {id}\nsession_number: 1\n---\n\nRain.\n");
    for (way, text, claims) in [
        ("an entry", entry.clone(), true),
        (
            "a damaged entry",
            entry.replace("splat_kind: rule", "splat_kind: ["),
            true,
        ),
        ("a session", session.clone(), true),
        (
            "a session from Windows",
            session.replace('\n', "\r\n"),
            true,
        ),
        ("with a byte order mark", format!("\u{feff}{session}"), true),
        (
            "a damaged session",
            session.replace("number: 1", "number: ["),
            true,
        ),
        (
            "other properties",
            "---\nmood: dark\n---\n\nRain.\n".into(),
            false,
        ),
        ("no properties", format!("session_id: {id}\n"), false),
    ] {
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(temp.path().join("Other.md"), "The quay.\n").unwrap();
        std::fs::write(temp.path().join("Quay.md"), text).unwrap();
        let folder = read_folder(temp.path()).unwrap();
        assert_eq!(folder.holder(id), claims.then_some("Quay.md"), "{way}");
    }
}

#[test]
fn damaged_frontmatter_with_splat_like_keys_is_reported() {
    let temp = tempfile::tempdir().unwrap();
    for (path, text) in [
        ("No fence.md", "splat_id: lost\nsplat_name: Wolf\n---\nBody"),
        (
            "No prefix.md",
            "---\nschema: 1\nid: lost\nkind: creature\nname: Wolf\n---\nBody",
        ),
    ] {
        std::fs::write(temp.path().join(path), text).unwrap();
    }
    let (entries, errors) = read_directory(temp.path()).unwrap();
    assert!(entries.is_empty());
    assert_eq!(errors.len(), 2);
    assert!(errors.iter().any(|error| error.path == "No fence.md"));
    assert!(errors.iter().any(|error| error.path == "No prefix.md"));
}

#[test]
fn reads_all_seventeen_design_notes_together() {
    let root =
        Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).join("docs/design/examples");
    let (entries, errors) = read_directory(&root).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(entries.len(), 17);
    let report = validate(&entries);
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    let warden = entries.iter().find(|e| e.name == "Test Warden").unwrap();
    assert_eq!(warden.inventory.len(), 7);
    let setup = entries.iter().find(|e| e.name == "Supply Pack").unwrap();
    assert_eq!(setup.inventory[1].container.as_deref(), Some("pouch"));
}

#[test]
fn preserves_unknown_properties_and_body_without_writes() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("note.md");
    let raw = format!(
        "\u{feff}{}",
        note(
            "item",
            "item",
            "splat_item: {}\ntags: [mine]\nsplat_future: {arbitrary: data}",
            "# Prose\n\n`splat:use x`\n"
        )
        .replace('\n', "\r\n")
    );
    std::fs::write(&path, &raw).unwrap();
    std::fs::write(
        temp.path().join("ordinary.md"),
        "```yaml\nsplat_schema: 1\n```\n",
    )
    .unwrap();
    let (entries, errors) = read_directory(temp.path()).unwrap();
    assert!(errors.is_empty());
    assert_eq!(entries.len(), 1);
    assert!(entries[0].fields.get("splat_future").is_some());
    assert_eq!(validate(&entries).warnings.len(), 1);
    assert!(entries[0].body.contains("`splat:use x`"));
    assert_eq!(std::fs::read_to_string(path).unwrap(), raw);
}

#[test]
fn parallel_directory_reads_preserve_order_errors_and_external_edits() {
    let temp = tempfile::tempdir().unwrap();
    let unread = "Latin.md";
    let mut expected = Vec::new();
    let mut broken = vec![unread.to_owned()];
    for i in 0..64 {
        let path = format!("{i:02}.md");
        let raw = if i % 7 == 0 {
            broken.push(path.clone());
            "---\nsplat_schema: 999\n---\n".to_owned()
        } else {
            let raw = note(&format!("item_{i}"), "item", "splat_item: {}", "Original");
            expected.push(Entry::parse(&path, &raw).unwrap());
            raw
        };
        std::fs::write(temp.path().join(path), raw).unwrap();
    }
    for hidden in [".trash", ".stversions"] {
        let folder = temp.path().join(hidden);
        std::fs::create_dir(&folder).unwrap();
        std::fs::copy(temp.path().join("01.md"), folder.join("01.md")).unwrap();
    }
    std::fs::write(temp.path().join(unread), [0xff, 0xfe]).unwrap();
    std::fs::write(temp.path().join("ordinary.md"), "# Ordinary note").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(temp.path().join("01.md"), temp.path().join("link.md")).unwrap();
    for _ in 0..2 {
        let (entries, errors) = read_directory(temp.path()).unwrap();
        assert_eq!(
            serde_json::to_value(entries).unwrap(),
            serde_json::to_value(&expected).unwrap()
        );
        assert_eq!(
            errors.iter().map(|e| &e.path).collect::<Vec<_>>(),
            broken.iter().collect::<Vec<_>>()
        );
        assert!(errors[0].message.contains("UTF-8"));
    }
    let changed = note(
        "replacement",
        "item",
        "splat_item: {}",
        "Changed externally",
    );
    let before = read_folder(temp.path()).unwrap();
    std::fs::write(temp.path().join("01.md"), &changed).unwrap();
    let after = read_folder(temp.path()).unwrap();
    let entries = &after.entries;
    assert!(
        std::ptr::eq(before.text("02.md").unwrap(), after.text("02.md").unwrap()),
        "unchanged notes keep one copy of their source bytes"
    );
    assert_eq!(
        after.errors.iter().map(|e| &e.path).collect::<Vec<_>>(),
        broken.iter().collect::<Vec<_>>()
    );
    assert_eq!(entries[0].key.as_deref(), Some("test:replacement"));
    assert_eq!(
        entries[0].body,
        Entry::parse("replacement", &changed).unwrap().body
    );
}

#[test]
fn the_folder_cache_shrinks_after_a_burst_of_readers() {
    // Evict only these readers. Another test may be between two saves.
    let cache = FolderCache::default();
    let dir = tempfile::tempdir().unwrap();
    let readers: Vec<_> = (0..66)
        .map(|n| cached_slot(&cache, &dir.path().join(n.to_string()), None))
        .collect();
    let held: Vec<_> = readers.iter().map(Arc::downgrade).collect();
    drop(readers);
    cached_slot(&cache, dir.path(), None);
    let remaining = held.iter().filter(|slot| slot.strong_count() > 0).count();
    assert_eq!(remaining, 63, "{remaining} old readers and the new one");
    assert!(held[..3].iter().all(|slot| slot.upgrade().is_none()));
}

#[test]
fn a_package_rechecks_a_campaign_that_changed_during_discovery() {
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let game = root.join("Old/Game.md");
    fs::create_dir(root.join("Old")).unwrap();
    fs::write(&game, note("old", "campaign", "splat_namespace: old", "")).unwrap();
    let snapshot = read_folder(root).unwrap();
    let claim = Manifest::at_path(snapshot.note("Old/Game.md").unwrap()).unwrap();
    // Discovery can finish well after the walk read the campaign.
    for (replacement, blocked) in [
        (Some(""), true),
        (Some("At the inn."), false),
        (None, false),
    ] {
        if let Some(words) = replacement {
            fs::write(&game, words).unwrap();
        } else {
            fs::remove_file(&game).unwrap();
        }
        let mut writer = CampaignPaths::cold(root);
        writer.discovered(BTreeMap::from([claim.clone()]));
        let owners = writer
            .refresh(None, [Path::new("Old")].into_iter(), false)
            .unwrap()
            .unwrap();
        assert_eq!(
            owners.contains("Old/One.md"),
            blocked,
            "after {replacement:?}"
        );
    }

    // A package can be registered between discovery and a cached read.
    let game = root.join("Old/Guest.md");
    let valid = note("old", "campaign", "splat_namespace: old", "");
    fs::write(&game, valid.replacen("---", "\n---", 1)).unwrap();
    let before = read_folder(root).unwrap();
    let _registered = keep_campaign_reader(root, None);
    assert!(Arc::ptr_eq(&before, &read_folder(root).unwrap()));
    fs::write(&game, "").unwrap();
    assert!(
        check_package_note(root, "Old/One.md").is_err(),
        "the cached read forgot the campaign"
    );
    fs::write(&game, "At the inn.").unwrap();
    check_package_note(root, "Old/One.md").unwrap();
}

#[test]
fn a_save_follows_the_campaigns_on_its_path() {
    for compare in [false, true] {
        check_campaign_saves(compare);
    }
}

fn check_campaign_saves(compare: bool) {
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let root = &dir.path().join("Home");
    let campaign = |id| {
        let fields = format!(
            "splat_id: {id}\nsplat_kind: campaign\nsplat_name: Sample\nsplat_namespace: sample\n"
        );
        formats::fixture("Campaign.md", &fields, "").unwrap()
    };
    let owner = Uuid::from_u128(1);
    let own = campaign(owner);
    let visitor = Uuid::from_u128(2);
    let other = campaign(visitor);
    let manifest = root.join("Campaign.md");
    let nested = root.join("Archive/Game.md");
    let path = "Archive/Sessions/One.md";
    fs::create_dir_all(root.join("Archive/Sessions")).unwrap();
    fs::write(&manifest, &own).unwrap();
    fs::write(root.join(path), "At the mill.").unwrap();
    let read = || {
        work::COMPARE_FILES.set(compare);
        read_campaign(root, Some(owner)).unwrap()
    };
    // A save can be the first request for the owner. Only the folders
    // on this path can claim the note. Check the others when we reach them.
    {
        let away = root.join("Elsewhere");
        fs::create_dir(&away).unwrap();
        fs::write(away.join("Game.md"), &other).unwrap();
        let work = || {
            (
                work::folders_walked(),
                work::entry_work_done()[work::EntryWork::FolderNote as usize],
            )
        };
        let (walks, notes) = work();
        check_campaign_note(root, owner, path).unwrap();
        assert_eq!(
            work(),
            (walks, notes + 2),
            "first save read unrelated folders"
        );
        assert!(check_campaign_note(root, owner, "Elsewhere/Two.md").is_err());
        fs::write(away.join("Game.md"), "").unwrap();
        read();
        assert!(check_campaign_note(root, owner, "Elsewhere/Two.md").is_err());
        fs::remove_file(away.join("Game.md")).unwrap();
        assert!(check_campaign_note(root, owner, "Elsewhere/Two.md").is_ok());

        // Pause the loader before its first note, after it listed Archive.
        // A timeout releases it even if the check waits for the whole load.
        let during_read = |save: &dyn Fn()| {
            std::thread::scope(|scope| {
                let (reading, started) = std::sync::mpsc::channel();
                let (done, resume) = std::sync::mpsc::channel();
                let load = scope.spawn(move || {
                    work::BEFORE_NOTE.set(Some(Box::new(move || {
                        reading.send(()).unwrap();
                        let _ = resume.recv_timeout(std::time::Duration::from_secs(3));
                    })));
                    read()
                });
                started.recv().unwrap();
                let (walks, notes) = work();
                save();
                let (after, read) = work();
                let waited = done.send(()).is_err();
                (load.join().unwrap(), (waited, after - walks, read - notes))
            })
        };
        let check = || check_campaign_note(root, owner, path);
        let batch = || check_campaign_files(root, owner, [Path::new(path)].into_iter());
        for i in 0..126 {
            fs::write(away.join(format!("{i}.md")), "The quay.").unwrap();
        }
        let (folder, cost) = during_read(&|| check().unwrap());
        assert!(folder.plain_notes().any(|(name, _)| name == path));
        assert_eq!(
            cost,
            (false, 0, 2),
            "waiting for the loader, campaign walks and notes read on save"
        );

        // The walk finds the same bytes as last time. Only the save saw
        // the new campaign before a sync left its manifest empty.
        let (hidden, (waited, walks, _)) = during_read(&|| {
            fs::write(&nested, &other).unwrap();
            assert!(check().is_err());
            fs::write(&nested, &own).unwrap();
            check().unwrap();
            fs::write(&nested, &other).unwrap();
            assert!(check().is_err());
            fs::write(&nested, "").unwrap();
            assert!(batch().is_err());
            check_campaign_note(root, owner, "Sessions/Two.md").unwrap();
        });
        assert_eq!((waited, walks), (false, 0));
        assert!(!hidden.plain_notes().any(|(name, _)| name == path));
        let before = work();
        assert!(check().is_err());
        if compare {
            assert_eq!(work(), before, "reread the unchanged empty file");
        }
        assert!(batch().is_err());
        fs::write(&nested, "At the quay.").unwrap();
        check().expect("ordinary words released the folder");

        // Only the save finds Game.md. It moves out after the walk and
        // before the next save, with or without another scan in between.
        fs::remove_file(&nested).unwrap();
        let there = "Elsewhere/Two.md";
        let moved = away.join("Game.md");
        fs::write(&moved, campaign(Uuid::from_u128(3))).unwrap();
        let folders = || work::entry_work_done()[work::EntryWork::OwnershipFolder as usize];
        for reload in [false, true] {
            let (loaded, (waited, walks, _)) = during_read(&|| {
                fs::write(&nested, &other).unwrap();
                assert!(check().unwrap_err().contains(path));
            });
            assert_eq!((waited, walks), (false, 0));
            assert!(loaded.other_campaigns.contains(path));
            assert!(loaded.other_campaigns.contains(there));
            fs::remove_file(&nested).unwrap();
            if reload {
                assert!(
                    read().plain_notes().any(|(name, _)| name == path),
                    "a second scan kept a campaign that had moved out"
                );
            }
            let before = work();
            let listed = folders();
            check().expect("a campaign found during the scan moved out before the next save");
            check().unwrap();
            if compare {
                assert_eq!(folders() - listed, 6, "two checks of three ancestors each");
            }
            assert!(
                check_campaign_note(root, owner, there)
                    .unwrap_err()
                    .contains(there)
            );
            assert_eq!(work(), before, "reread unchanged notes after the move");
        }
        fs::remove_file(&moved).unwrap();

        // A move releases the old folder before the first comparison.
        // An error on another path must not release the new one.
        fs::write(&nested, &other).unwrap();
        read();
        let (folder, (waited, walks, _)) = during_read(&|| {
            fs::rename(&nested, &moved).unwrap();
            check().unwrap();
            assert!(check_campaign_note(root, owner, there).is_err());
            fs::write(&moved, "").unwrap();
            fs::write(root.join("Offline"), "A file.").unwrap();
            assert!(
                check_campaign_note(root, owner, "Offline/One.md")
                    .is_err_and(|reason| reason.contains("Offline"))
            );
            assert!(check_campaign_note(root, owner, there).is_err());
            batch().unwrap();
        });
        assert_eq!((waited, walks), (false, 0));
        assert!(folder.plain_notes().any(|(name, _)| name == path));
        assert!(folder.other_campaigns.contains(there));
        assert!(check_campaign_note(root, owner, there).is_err());

        // A failed load must not make every later save reread the same notes.
        let offline = dir.path().join("Offline");
        fs::rename(root, &offline).unwrap();
        fs::write(root, "Offline.").unwrap();
        assert!(read_campaign(root, Some(owner)).is_err());
        fs::remove_file(root).unwrap();
        fs::rename(offline, root).unwrap();
        assert!(check_campaign_note(root, owner, there).is_err());
        fs::remove_file(&moved).unwrap();
        check_campaign_note(root, owner, there).unwrap();
        let before = work();
        check_campaign_note(root, owner, there).unwrap();
        assert_eq!(work(), before, "reread unchanged notes after a failed load");
        fs::remove_dir_all(&away).unwrap();
    }
    read();
    let walks = work::folders_walked();
    let check = || check_campaign_note(root, owner, path);
    check().unwrap();
    fs::write(&nested, &other).unwrap();
    assert!(check().unwrap_err().contains(path));
    check_campaign_note(root, owner, "Sessions/Two.md").unwrap();
    assert_eq!(
        check_campaign_note(root, owner, "Archive/Game.md").unwrap_err(),
        "Archive/Game.md belongs to another campaign. Check the campaign folder."
    );
    // A campaign inside the archive owns its own folder.
    let closer = "Archive/Sessions/Winter.md";
    fs::write(root.join(closer), campaign(Uuid::from_u128(3))).unwrap();
    let why = check().unwrap_err();
    assert!(why.contains(path) && why.contains(closer), "{why}");
    assert!(!why.contains("Archive/Game.md"), "{why}");
    fs::remove_file(root.join(closer)).unwrap();
    fs::write(&nested, &own).unwrap();
    check().expect("An in-place edit restored the same owner");
    fs::write(&nested, &other).unwrap();
    assert!(check().unwrap_err().contains(path));
    fs::remove_file(&manifest).unwrap();
    assert!(check().unwrap_err().contains(path));
    fs::remove_file(&nested).unwrap();
    check().unwrap();
    assert_eq!(work::folders_walked(), walks, "Only the ancestors changed");

    // A completed save replaces one directory entry. Its next check reads no note.
    let reads = || work::entry_work_done()[work::EntryWork::FolderNote as usize];
    let before = reads();
    for words in ["The mill.", "The bridge."] {
        check().unwrap();
        fs::write(root.join("Archive/Sessions/.new"), words).unwrap();
        fs::rename(root.join("Archive/Sessions/.new"), root.join(path)).unwrap();
        campaign_note_written(root, owner, path);
    }
    check().unwrap();
    assert_eq!((work::folders_walked(), reads()), (walks, before));

    // A sync tool may change only the contents of an unrelated file.
    let map = root.join("Archive/Sessions/Map.md");
    fs::write(&map, "The quay.").unwrap();
    read();
    fs::write(&map, &other).unwrap();
    check_campaign_note(root, owner, "Sessions/Two.md").unwrap();
    assert!(
        check().is_err_and(|reason| reason.contains(path)),
        "the map became a different campaign in place"
    );
    fs::write(&map, "The quay.").unwrap();
    check().expect("the ordinary note no longer claims the folder");

    // Do not drop a sibling's update when remembering the save of One.md.
    fs::write(root.join("Archive/Sessions/.new"), "The keep.").unwrap();
    fs::rename(root.join("Archive/Sessions/.new"), root.join(path)).unwrap();
    fs::write(&map, &other).unwrap();
    campaign_note_written(root, owner, path);
    assert!(check().is_err_and(|reason| reason.contains(path)));
    fs::write(&map, "The quay.").unwrap();
    check().unwrap();

    // Discovery, the open campaign and the other campaign each see their own notes.
    let extra = "Archive/Sessions/Item.md";
    fs::write(root.join(extra), note("inn", "item", "splat_item: {}", "")).unwrap();
    fs::write(&manifest, &own).unwrap();
    fs::write(&nested, &other).unwrap();
    let hidden = read();
    assert!(hidden.note(extra).is_none());
    assert!(hidden.text(extra).is_none());
    assert!(!hidden.plain_notes().any(|(name, _)| name == path));
    assert!(read_folder(root).unwrap().note(extra).is_some());
    let visible = read_campaign(root, Some(visitor)).unwrap();
    assert!(visible.note(extra).is_some());
    assert!(visible.plain_notes().any(|(name, _)| name == path));
    assert!(check().unwrap_err().contains(path));

    // A batch checks the bytes even when all the stamps still match.
    let local = Path::new("Sessions/Two.md");
    let batch = || check_campaign_files(root, owner, [local, Path::new(path)].into_iter());
    assert!(batch().unwrap_err().contains(path));
    let before = reads();
    assert!(batch().unwrap_err().contains(path));
    assert!(reads() > before, "read the files again before a deletion");
    fs::remove_file(&nested).unwrap();
    batch().expect("a removed manifest no longer claims its old folder");
    assert!(read().note(extra).is_some());

    // A malformed or temporarily unreadable campaign still owns its notes.
    for damaged in [
        other
            .replace("splat_name: Sample", "splat_name: \"Sample")
            .into_bytes(),
        other.replace("splat_namespace: sample", "").into_bytes(),
        other.replace(&visitor.to_string(), "broken").into_bytes(),
        vec![0xff],
        Vec::new(),
    ] {
        fs::write(&nested, &other).unwrap();
        assert!(check().is_err());
        if let Ok(text) = std::str::from_utf8(&damaged) {
            assert!(Entry::parse("Archive/Game.md", text).is_err(), "{text}");
        }
        fs::write(&nested, &damaged).unwrap();
        assert!(
            check().is_err(),
            "a damaged manifest cannot release the folder"
        );
        assert!(batch().is_err(), "no deletion in the damaged campaign");
        assert!(read().note(extra).is_none());
        assert!(check().is_err());
        check_campaign_note(root, owner, "Sessions/Two.md").unwrap();
        fs::write(&nested, &own).unwrap();
        check().expect("the repaired file belongs to the open campaign");
    }

    // Either a full read or a write can be first to see a damaged opening.
    let mut released = Vec::new();
    for first in ["\n---", "--- ", "x---", "--", " ---", "\u{feff}\n --- \r"] {
        let damaged = other.replacen("---", first, 1);
        assert!(Entry::parse("Archive/Game.md", &damaged).is_err());
        for read_first in [false, true] {
            fs::write(&nested, &other).unwrap();
            assert!(read().note(extra).is_none());
            fs::write(&nested, &damaged).unwrap();
            let visible = read_first && read().note(extra).is_some();
            let save = check().is_ok();
            let delete = batch().is_ok();
            if visible || save || delete || read().note(extra).is_some() {
                released.push((first, read_first));
            }
            fs::write(&nested, "The quay.").unwrap();
            check().expect("ordinary words release the folder");
            assert!(read().note(extra).is_some());
            batch().unwrap();
        }
    }
    assert!(
        released.is_empty(),
        "a damaged manifest cannot release the folder: {released:?}"
    );

    // The ID survives white space around the opening, even on first load.
    for first in ["\n---", "--- ", "\u{feff}\n --- \r"] {
        let damaged = other.replacen("---", first, 1);
        assert!(another_campaign(owner, "Archive/Game.md", &damaged));
        assert!(!another_campaign(visitor, "Archive/Game.md", &damaged));
        fs::write(&nested, damaged).unwrap();
        assert!(read().note(extra).is_none());
        assert!(batch().is_err());
        fs::write(&nested, "---\ntitle: The quay\n---\nMy campaign.").unwrap();
        assert!(read().note(extra).is_some());
        check().unwrap();
    }

    // If only one identifying line remains, keep a known claim. With no
    // history, a line of example text in an ordinary note claims nothing.
    for line in ["splat_kind: campaign", "splat_id: broken"] {
        let words = format!("An example\n{line}\n");
        fs::write(&nested, &words).unwrap();
        assert!(read().note(extra).is_some());
        fs::write(&nested, &other).unwrap();
        assert!(check().is_err());
        fs::write(&nested, &words).unwrap();
        assert!(batch().is_err());
        assert!(read().note(extra).is_none());
        fs::write(&nested, "A different note.").unwrap();
        assert!(read().note(extra).is_some());
        check().unwrap();
    }

    // The broken file can arrive before any read, with no usable ID.
    fs::remove_file(&nested).unwrap();
    read();
    let broken = other.replace("splat_name: Sample", "splat_name: \"Sample");
    assert!(another_campaign(owner, "Archive/Game.md", &broken));
    assert!(!another_campaign(visitor, "Archive/Game.md", &broken));
    fs::write(&nested, &broken).unwrap();
    assert!(read().note(extra).is_none());
    fs::remove_file(&nested).unwrap();
    read();
    fs::write(&nested, other.replace(&visitor.to_string(), "wrong")).unwrap();
    fs::create_dir_all(root.join("Sessions")).unwrap();
    fs::write(
        root.join("Sessions/Example.md"),
        "---\nsplat_id: [\n---\nsplat_kind: campaign\n",
    )
    .unwrap();
    assert!(read().note(extra).is_none());
    let reason = check().unwrap_err();
    assert!(reason.contains("Archive/Game.md"), "{reason}");
    assert!(
        reason.contains("campaign ID") && reason.contains(path),
        "{reason}"
    );
    assert_eq!(
        check_campaign_note(root, owner, "Archive/Game.md").unwrap_err(),
        "Check the campaign ID in Archive/Game.md."
    );
    fs::write(&nested, "").unwrap();
    assert!(check().unwrap_err().contains("Archive/Game.md"));
    assert!(batch().unwrap_err().contains("Archive/Game.md"));
    assert!(read().note(extra).is_none());
    check_campaign_note(root, owner, "Sessions/Two.md").unwrap();
    check_campaign_files(root, owner, [local].into_iter()).unwrap();
    fs::remove_file(&nested).unwrap();
    fs::write(
        &manifest,
        own.replace("splat_name: Sample", "splat_name: \"Sample"),
    )
    .unwrap();
    assert!(read().note(extra).is_some());
    check().expect("damage to the open manifest does not block every note");
    fs::write(&manifest, own.replace(&owner.to_string(), "wrong")).unwrap();
    assert!(read().note(extra).is_some());
    batch().expect("a broken root ID does not claim a foreign campaign");

    // A duplicate sorts before Campaign.md and cannot override either owner.
    fs::write(&manifest, &own).unwrap();
    fs::write(&nested, &other).unwrap();
    fs::create_dir_all(root.join("Archive/Backup")).unwrap();
    let copy = root.join("Archive/Backup/Game.md");
    fs::write(&copy, &own).unwrap();
    assert!(read().note(extra).is_none());
    assert!(batch().is_err());
    fs::write(&manifest, &other).unwrap();
    assert!(check_campaign_note(root, owner, "Sessions/Two.md").is_err());
    assert_eq!(
        check().unwrap_err(),
        "Campaign.md belongs to another campaign. Check the campaign folder."
    );
    fs::remove_file(&copy).unwrap();
    fs::write(&manifest, &own).unwrap();

    // A fresh load remembers a manifest under a custom name, too.
    fs::write(&nested, &own).unwrap();
    read();
    fs::write(&nested, &other).unwrap();
    assert!(check().unwrap_err().contains(path));
    fs::rename(root, dir.path().join("Offline")).unwrap();
    assert!(
        check().is_err(),
        "A missing campaign folder cannot take a save"
    );
}

#[test]
fn rejects_duplicate_yaml_keys_at_any_depth_and_future_schema() {
    for extra in [
        "splat_item: {}\nsplat_name: Again",
        "splat_item: {mass: 1, mass: 2}",
        "splat_item: {}\nsplat_actions: {use: {}, use: {}}",
    ] {
        assert!(
            Entry::parse("bad", &note("bad", "item", extra, "")).is_err(),
            "Accepted {extra}"
        );
    }
    let raw =
        note("bad", "item", "splat_item: {}", "").replace("splat_schema: 2", "splat_schema: 3");
    assert!(Entry::parse("bad", &raw).unwrap_err().contains("must be 2"));
    let wrong_kind =
        |kind| Entry::parse("bad", &note("bad", kind, "splat_item: {}", "")).unwrap_err();
    assert_eq!(
        wrong_kind("ITEM"),
        "Change splat_kind from “ITEM” to “item”."
    );
    assert_eq!(
        wrong_kind("gear"),
        "Splat knows no kind “gear”. Correct splat_kind, for example to creature or item."
    );
}

#[test]
fn detects_duplicate_ids_keys_namespaces_and_bad_references() {
    let original = parse("a", "package", "splat_namespace: test", "");
    let mut duplicate = original.clone();
    duplicate.path = "second.md".into();
    let report = validate(&[original, duplicate]);
    for expected in ["Duplicate UUID", "Duplicate key", "Duplicate namespace"] {
        assert!(report.errors.iter().any(|e| e.message.contains(expected)));
    }
    for reference in [
        "{key: 'test:missing'}",
        "{id: 00000000-0000-0000-0000-000000000001, key: 'test:missing'}",
    ] {
        let entry = parse(
            "a",
            "item",
            &format!("splat_item: {{}}\nsplat_requires: [{reference}]"),
            "",
        );
        assert!(!entry.flags.is_empty() || !validate(&[entry]).errors.is_empty());
    }
}

#[test]
fn copy_origins_may_be_unavailable_but_must_be_valid_references() {
    let copy = parse(
        "copy",
        "item",
        "splat_item: {}\nsplat_origin: {key: 'test:removed'}\nsplat_optional: [{key: 'test:uninstalled'}]\nexternal_metadata: {id: not-a-uuid}",
        "",
    );
    assert!(validate(&[copy]).errors.is_empty());
    let bad = parse(
        "copy",
        "item",
        "splat_item: {}\nsplat_origin: {id: invalid, key: 'test:removed'}",
        "",
    );
    assert!(!bad.flags.is_empty() || !validate(&[bad]).errors.is_empty());
}

#[test]
fn rejects_invalid_inventory_authority_and_containment() {
    let a = table("", "| pack | test:pack | 1 | carried |");
    for body in [
        format!("{a}\n{a}"),
        table("", "| pack | test:pack | 0 | carried |"),
        table(" container=missing", "| child | test:pack | 1 | stored |"),
        table(" container=pack", "| pack | test:pack | 1 | stored |"),
        format!(
            "{}\n{}",
            table(" container=b", "| a | test:pack | 1 | stored |"),
            table(" container=a", "| b | test:pack | 1 | stored |")
        ),
        "<!-- splat:inventory -->\n\nIntervening prose\n\n".to_string() + &a,
    ] {
        assert!(
            Entry::parse("bad", &note("bad", "creature", "splat_creature: {}", &body)).is_err(),
            "Accepted {body}"
        );
    }
}

#[test]
fn validates_stat_alternatives_and_pool_bounds() {
    for extra in [
        "splat_stats: {hp: {value: 10, derive: 10}}",
        "splat_stats: {hp: {}}",
        "splat_resources: {fire: {max: 4, initial: 5}}",
    ] {
        assert!(
            Entry::parse(
                "bad",
                &note(
                    "bad",
                    "creature",
                    &format!("splat_creature: {{}}\n{extra}"),
                    ""
                )
            )
            .map_or(true, |entry| !entry.flags.is_empty())
        );
    }
}

#[test]
fn verifies_separate_item_pools_and_rejects_unknown_or_overfull_pools() {
    let item = parse(
        "wand",
        "item",
        "splat_item: {}\nsplat_resources: {fire: {max: 4}, healing: {max: 2}}",
        "",
    );
    let body = table("", "| wand | test:wand | 1 | carried |");
    for (resources, valid) in [
        ("{fire: 4, healing: 1}", true),
        ("{fire: 5}", false),
        ("{unknown: 1}", false),
        ("{healing: -1}", false),
    ] {
        let actor = parse(
            "actor",
            "creature",
            &format!(
                "splat_creature: {{}}\nsplat_inventory_details: {{wand: {{resources: {resources}}}}}"
            ),
            &body,
        );
        let report = validate(&[item.clone(), actor]);
        assert_eq!(report.errors.is_empty(), valid, "{:?}", report.errors);
    }
}

#[test]
fn rejects_cross_setup_cycles_and_even_empty_tables_with_dual_authority() {
    let item = parse("pack", "item", "splat_item: {containment: {}}", "");
    let mut setup = parse(
        "setup",
        "container",
        "splat_item: {key: 'test:pack'}",
        &table("", "| pack | test:setup | 1 | stored |"),
    );
    assert!(
        validate(&[item.clone(), setup.clone()])
            .errors
            .iter()
            .any(|e| e.message.contains("cycle"))
    );
    setup.inventory.clear();
    let actor = parse(
        "actor",
        "creature",
        "splat_creature: {}",
        &(table("", "| pack | test:setup | 1 | carried |") + "\n" + &table(" container=pack", "")),
    );
    assert!(
        validate(&[item, setup, actor])
            .errors
            .iter()
            .any(|e| e.message.contains("cannot merge"))
    );
}

#[test]
fn body_data_rejects_conflicts_malformed_tables_and_dangling_markers() {
    for body in [
        "<!-- splat:yaml path=splat_item -->\n\n```yaml\n{}\n```",
        "<!-- splat:yaml path=splat_stats -->\n\n```yaml\nstrength: {value: 1, value: 2}\n```",
        "<!-- splat:yaml path=splat_stats -->\n\n```yaml\nstrength: {value: 1}\n",
        "<!-- splat:values path=splat_stats -->\n\nIntervening text\n\n| Field | Value |\n|---|---|\n| strength | 1 |",
        "<!-- splat:values path=splat_stats -->\n\n| Field | Value |\n|---|---|\n| strength | 1 | discarded |",
        "<!-- splat:values path=splat_stats -->\n\n| Field | Value |\n|---|---|\n| strength |",
        "<!-- splat:values path=splat_stats -->\n\n| Field | Value |\n|---|---|\n| strength | 1 |\n| strength | 2 |",
        "<!-- splat:rows path=splat_rule/parameters/rows -->\n\n| Row | value |\n|---|---|\n| 1 | 3 |",
        "<!-- splat:values path=splat_stats -->",
        "<!-- splat:values path=splat_name -->\n\n| Field | Value |\n|---|---|\n| label | changed |",
        "<!-- splat:unknown path=splat_stats -->\n",
    ] {
        assert!(
            Entry::parse("invalid", &note("invalid", "item", "splat_item: {}", body))
                .map_or(true, |entry| !entry.flags.is_empty()),
            "Accepted: {body}"
        );
    }
    let conflict = "<!-- splat:yaml path=splat_stats/strength -->\n\n```yaml\nvalue: 1\n```\n\n<!-- splat:values path=splat_stats/strength -->\n\n| Field | Value |\n|---|---|\n| value | 2 |\n";
    assert!(
        Entry::parse(
            "conflict",
            &note("conflict", "item", "splat_item: {}", conflict)
        )
        .is_err()
    );
}

fn mapped_sample() -> String {
    r#"<!-- splat:table
path: splat_rule/parameters/options
key: Variant
order: [arrows, bolts]
columns:
  Variant: {path: id, type: symbol}
  Weight: {path: mass, type: quantity}
  Price: {path: price, type: quantity}
  Spell: {path: spell, type: reference, optional: true}
  Healing: {path: heal/roll, type: dice, optional: true}
  Note: {path: note, type: string, optional: true}
-->

| Variant | Weight | Price | Spell | Healing | Note |
| --- | --- | --- | --- | --- | --- |
| Bolts | 1½ lb. | 1 GP | [Any display text](elsewhere.md "test:spells/heal") | 2d4+2 | false |
| Arrows | 1 lb | 4 CP | | | |

### This heading can change
<!-- splat:yaml path=splat_rule/parameters/options/@bolts/extra -->

```yaml
requires: held
```
"#
    .into()
}

#[test]
fn mapped_tables_preserve_nested_values_and_stable_rows() {
    let body = mapped_sample();
    let entry = parse("mapped", "rule", "", &body);
    let rule = entry.fields.get("splat_rule").unwrap();
    let expected: Value = serde_yaml_ng::from_str(
        r#"
parameters:
  options:
  - {id: arrows, mass: {value: 1, unit: lb}, price: {value: 4, unit: cp}}
  - id: bolts
    mass: {value: 1.5, unit: lb}
    price: {value: 1, unit: gp}
    spell: {key: 'test:spells/heal'}
    heal: {roll: {count: 2, sides: 4, add: 2}}
    note: 'false'
    extra: {requires: held}
"#,
    )
    .unwrap();
    assert_eq!(rule, &expected);
    // Move the block before its table; the key, not position, binds it.
    let (table, block) = body.split_once("### This heading").unwrap();
    let moved = format!("### This heading{block}\n{table}");
    assert_eq!(
        parse("moved", "rule", "", &moved)
            .fields
            .get(Value::String("splat_rule".into())),
        Some(rule)
    );
}

#[test]
fn mapped_tables_reject_conflicts_bad_codecs_and_unknown_rows() {
    let original = mapped_sample();
    for (from, to) in [
        ("order: [arrows, bolts]", "order: [arrows, arrows]"),
        ("order: [arrows, bolts]", "order: [arrows, missing]"),
        ("@bolts/extra", "@unknown/extra"),
        ("@bolts/extra", "@bolts/mass"),
        ("@bolts/extra", "1/extra"),
        ("1½ lb.", "bad½ lb"),
        ("1½ lb.", "1/0 lb"),
        ("2d4+2", "2d1+2"),
        ("2d4+2", "2d4+oops"),
        ("test:spells/heal", "not-an-identity"),
        ("type: symbol", "type: execute"),
        ("path: price", "path: mass/value"),
        ("| Arrows | 1 lb", "| Bolts | 1 lb"),
        ("| Arrows | 1 lb", "| Arrows | "),
        ("key: Variant", "key: Variant\nkey: Weight"),
    ] {
        let bad = original.replace(from, to);
        assert!(
            Entry::parse("bad", &note("bad", "rule", "", &bad)).is_err(),
            "Accepted {from} -> {to}"
        );
    }
}

#[test]
fn mapped_root_ranges_and_custom_compound_fields_are_lossless() {
    let body = r#"<!-- splat:table
path: splat_rule/parameters/results
key: Key
order: [first, second]
columns:
  Key: {type: key}
  Roll: {path: '', type: range, fields: [start, end]}
  Damage: {path: damage, type: dice, fields: [count, sides, modifier]}
-->

| Key | Roll | Damage |
| --- | --- | --- |
| first | 1–20 | 1d6-2 |
| second | 21 | 2d6 |
"#;
    let e = parse("range", "rule", "", body);
    assert_eq!(e.fields.get("splat_rule").unwrap(),&serde_yaml_ng::from_str::<Value>("parameters: {results: [{start: 1, end: 20, damage: {count: 1, sides: 6, modifier: -2}}, {start: 21, end: 21, damage: {count: 2, sides: 6, modifier: 0}}]}").unwrap());
    assert!(
        Entry::parse(
            "bad",
            &note("bad", "rule", "", &body.replace("1–20", "20–1"))
        )
        .is_err()
    );
}

#[test]
fn mapped_nullable_values_and_sections_preserve_distinctions() {
    let body = r#"<!-- splat:table
path: splat_rule/parameters/rows
key: Key
order: [first, second, third]
columns:
  Key: {type: key}
  Value: {path: value, type: number, optional: true, nullable: true}
  Details: {type: section, optional: true}
-->

| Key | Value | Details |
| --- | --- | --- |
| first | null | [Rules](#^stable "section:first") |
| second | 0.0 | |
| third | | [Rules](#^other "section:third") |

<!-- splat:yaml path=splat_rule/parameters/rows/@first/rule -->

```yaml
mode: immediate
```

<!-- splat:yaml path=splat_rule/parameters/rows/@third/rule -->

```yaml
mode: next_turn
```
"#;
    let entry = parse("nullable", "rule", "", body);
    assert_eq!(entry.fields.get("splat_rule").unwrap(),&serde_yaml_ng::from_str::<Value>("parameters: {rows: [{value: null, rule: {mode: immediate}}, {value: 0.0}, {rule: {mode: next_turn}}]}").unwrap());
    let actual = crate::content::contracts::specification(&entry).unwrap();
    assert_eq!(
        actual["splat_rule"]["parameters"]["rows"][1]["value"].to_string(),
        "0.0"
    );
    for replacement in ["NaN", "infinity", "bad½", "1,2"] {
        assert!(
            Entry::parse(
                "bad",
                &note("bad", "rule", "", &body.replace("0.0", replacement))
            )
            .is_err()
        );
    }
}

#[test]
fn nested_mapped_tables_use_stable_paths_at_each_level() {
    let body = r#"<!-- splat:table
path: splat_rule/parameters/groups/@winter/spells
key: Spell
order: [ice]
columns:
  Spell: {path: spell, type: reference}
-->

| Spell |
| --- |
| [Ice](ice.md "test:spells/ice") |

<!-- splat:table
path: splat_rule/parameters/groups
key: Group
order: [winter, summer]
columns:
  Group: {path: name, type: symbol}
-->

| Group |
| --- |
| Summer |
| Winter |
"#;
    let e = parse("nested", "rule", "", body);
    assert_eq!(e.fields.get("splat_rule").unwrap(),&serde_yaml_ng::from_str::<Value>("parameters: {groups: [{name: winter, spells: [{spell: {key: 'test:spells/ice'}}]}, {name: summer}]}").unwrap());
}
