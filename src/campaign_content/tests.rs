#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use super::*;

pub struct HeldApply(mpsc::Sender<Checked>);

impl HeldApply {
    pub fn vanish(self) {}

    pub fn finish(self) {
        let done = Some(Change::Applied(Applied::of_lines(vec![])));
        let _ = self.0.send((done, Ok(vec![])));
    }
}

impl CampaignContent {
    pub fn loading(&self) -> bool {
        self.pending.is_some()
    }

    pub fn busy(&self) -> bool {
        self.loading() || self.review.checking()
    }

    pub fn reading_packages(&self, campaigns: &Campaigns) -> bool {
        let open = self.active.as_ref().map(|open| (open.id, &open.path));
        let active = campaigns.active_campaign();
        self.loading() && open == active.as_ref().map(|active| (active.id, &active.path))
    }

    pub fn stop_initial_load(&mut self) {
        self.snapshot = None;
        self.pending = Some(CatalogueRead::new(mpsc::channel().1));
    }

    pub fn wait_for_packages(&mut self) {
        if let Some(load) = &mut self.pending {
            crate::state_context::wait_for_answer(&mut load.answer);
        }
    }

    pub fn hold_apply(&mut self, campaign: Uuid) -> HeldApply {
        self.review.campaign = Some(campaign);
        let (sender, receiver) = mpsc::channel();
        let writing = Some(ResultOrder::step(HasUndo::Later));
        self.review.pending = Some(Check { receiver, writing });
        HeldApply(sender)
    }

    pub fn check_now(&mut self, ctx: &StateContext, campaigns: &Campaigns) {
        if let Some(active) = campaigns.active_campaign()
            && !self.review.checking()
        {
            self.start_check(ctx, campaigns, active, None);
        }
    }
}

#[test]
fn folder_recovery_requires_exactly_one_matching_identity() {
    let temp = tempfile::tempdir().unwrap();
    let old = temp.path().join("original");
    fs::create_dir(&old).unwrap();
    let text = crate::library::note_text("Test", "package", Some("test"));
    fs::write(old.join("Package.md"), &text).unwrap();
    let module = crate::library::local_module(&old).unwrap();
    assert!(relocated_package(&module, &[]).is_none());
    let moved = temp.path().join("moved");
    fs::rename(&old, &moved).unwrap();
    assert_eq!(relocated_package(&module, &[]).unwrap().path, moved);
    let copy = temp.path().join("copy");
    fs::create_dir(&copy).unwrap();
    fs::write(copy.join("Package.md"), text).unwrap();
    assert!(relocated_package(&module, &[]).is_none());
}

#[cfg(test)]
fn loaded_page(active: &Campaign, modules: &[Module]) -> CampaignContent {
    CampaignContent {
        active: Some(active.clone()),
        modules: modules.to_vec(),
        snapshot: Some(load_snapshot(active, modules, &[]).unwrap()),
        ..Default::default()
    }
}

/// The page reads the files again.
#[cfg(test)]
fn read_files(content: &mut CampaignContent, active: &Campaign, modules: &[Module]) {
    let (sender, receiver) = mpsc::channel();
    content.modules = modules.to_vec();
    sender.send(load_snapshot(active, modules, &[])).unwrap();
    content.pending = Some(CatalogueRead::new(receiver));
    content.take_load(&StateContext::new(), &mut Campaigns::default());
}

#[cfg(test)]
fn one_package() -> (tempfile::TempDir, Campaign, CampaignContent, Uuid) {
    let (temp, active) = splat_content_ui::test_support::temp_campaign(|root| {
        let campaign = Campaign::local(Uuid::new_v4(), "Test campaign", root);
        splat_content_ui::test_support::with_document(campaign)
    });
    let content = loaded_page(&active, &[]);
    let package = content.package_rows()[0].id;
    (temp, active, content, package)
}

#[test]
fn an_act_is_in_the_file_at_once_and_its_undo_needs_its_own_words() {
    let (_temp, active, mut content, package) = one_package();
    let file = active.path.join("Campaign.md");
    let read = || fs::read_to_string(&file).unwrap();
    let before = read();
    let cleared = before.replace("- [x]", "- [ ]");
    let undo = |content: &mut CampaignContent| {
        let id = content.acts.of(package).unwrap().id;
        design::acts::undo(content, |page| &mut page.acts, id)
    };
    content.toggle_package(package, false);
    assert_eq!(read(), cleared);
    assert!(!content.package_rows()[0].chosen);
    let walked = splat::content::work::folders_walked();
    // Words elsewhere in the file are no part of the choice.
    fs::write(&file, format!("{cleared}\nFrom the laptop.\n")).unwrap();
    assert_eq!(undo(&mut content), None);
    assert_eq!(read(), format!("{before}\nFrom the laptop.\n"));
    assert!(content.package_rows()[0].checked);
    assert_eq!(splat::content::work::folders_walked(), walked);

    // The DM gives the task another label. The act and its Undo both stop.
    content.toggle_package(package, false);
    let mine = read().replace("- [ ] ", "- [ ] My ");
    fs::write(&file, &mine).unwrap();
    let why = choice_changed(&content.current().unwrap().catalogue.package_name(package));
    assert_eq!(undo(&mut content), Some(why.clone()));
    assert_eq!(content.acts.refusal(), Some(why.as_str()));
    assert!(content.acts.of(package).is_none());
    content.toggle_package(package, true);
    assert_eq!(content.acts.refusal(), Some(why.as_str()));
    assert_eq!(read(), mine);
    assert!(content.refresh_pending);
    // The page reads the file again, and the act keeps the label.
    let mut content = loaded_page(&active, &[]);
    content.toggle_package(package, true);
    assert_eq!(read(), mine.replace("- [ ] My ", "- [x] My "));
}

#[test]
fn a_common_package_search_reads_only_the_requested_rows() {
    use crate::content_workspace::IndexedEntry;
    use splat_content::matching::{NAMES_TESTED, POSTINGS_READ};
    let costs = [25_000, 100_000].map(|size: usize| {
        let owner = Uuid::new_v4();
        let mut catalogue = Catalogue::default();
        let note = |kind, namespace| {
            let text = crate::library::note_text("Ember", kind, namespace);
            splat::content::Entry::parse("Ember.md", &text).unwrap()
        };
        let mut add = |entry: splat::content::Entry| {
            catalogue.entries.insert(
                entry.id,
                IndexedEntry {
                    owner,
                    entry,
                    private: false,
                },
            );
        };
        let mut manifest = note("package", Some("ember"));
        manifest.id = owner;
        add(manifest);
        let examples = [note("rule", None), note("item", None)];
        // Reverse ID order and give the first two entries the same name apart from case.
        let id = |at| Uuid::from_u128((size - at) as u128);
        for at in 0..size {
            let mut entry = examples[at % 2].clone();
            entry.id = id(at);
            entry.name = match at {
                0 => "EMBER road 000000".into(),
                1 => "Ember road 000000".into(),
                _ => format!("Ember road {at:06}"),
            };
            entry.path = format!("{at}.md");
            add(entry);
        }
        catalogue.modules.push(ModuleIndex {
            id: owner,
            name: "Ember".into(),
            entries: (0..size).rev().map(id).collect(),
            private: false,
        });
        let active = Campaign::local(Uuid::new_v4(), "Test", "");
        let mut file = CampaignDocument::new(&active).unwrap();
        file.selections = vec![PackageSelection::all(None, owner)];
        let mut page = CampaignContent {
            module: Some(owner),
            snapshot: Some(Snapshot::new(file, Arc::new(catalogue))),
            ..Default::default()
        };
        let costs = [
            ("e", Section::All),
            ("em", Section::All),
            ("Ember ro", Section::All),
            ("Ember ro", Section::Rules),
        ]
        .map(|(words, kind)| {
            page.search = words.into();
            page.kind = kind;
            POSTINGS_READ.set(0);
            NAMES_TESTED.set(0);
            let start = Instant::now();
            let found = page.found();
            let count = if kind == Section::All { size } else { size / 2 };
            assert_eq!((found.ids.len(), found.chosen), (count, count));
            assert_eq!(
                found.kinds,
                [(Section::Items, size / 2), (Section::Rules, size / 2)]
            );
            for row in (0..8).chain(count - 8..count) {
                let at = if kind == Section::Rules {
                    row * 2
                } else if row < 2 {
                    1 - row
                } else {
                    row
                };
                assert_eq!(found.ids.get(row), Some(&id(at)));
            }
            let cost = (POSTINGS_READ.get(), NAMES_TESTED.get());
            eprintln!(
                "Package {size} {words} {kind:?} {cost:?} in {:?}",
                start.elapsed()
            );
            cost
        });
        page.kind = Section::Spells;
        let empty = page.found();
        assert!(empty.ids.is_empty());
        assert_eq!(
            empty.kinds,
            [
                (Section::Spells, 0),
                (Section::Items, size / 2),
                (Section::Rules, size / 2)
            ]
        );
        costs
    });
    assert!(
        costs
            .iter()
            .flatten()
            .all(|&(places, names)| places == 16 && names == 0),
        "places and names for sixteen package rows at both sizes: {costs:?}"
    );
}

/// A long list costs a fixed number of closures, and no name of a user for each pair of entries.
#[test]
fn a_clear_of_a_long_list_reads_what_the_campaign_needs_once() {
    use splat::content::formats::patch_model;
    use splat::content::work::{EntryWork, entry_work_done};
    const ROWS: usize = 3000;
    let (_temp, active, _, builtin) = one_package();
    let folder = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| {
        fs::write(folder.path().join(format!("{name}.md")), text).unwrap();
    };
    let note = |name: &str| crate::library::note_text(name, "rule", None);
    write(
        "Package",
        &crate::library::note_text("Many", "package", Some("many")),
    );
    // The first id, so that a clear of one entry after the other takes the shared entry first.
    let shared = Uuid::from_u128(1);
    let text = note("Shared");
    let own = splat_content_ui::content_workspace::note_id(&text).unwrap();
    write(
        "Shared",
        &text.replace(&own.to_string(), &shared.to_string()),
    );
    let needs = serde_yaml_ng::to_value([EntryRef::id(shared)]).unwrap();
    let needs = [("splat_requires", Some(needs))];
    for row in 0..ROWS {
        let name = format!("Row {row}");
        let title = if row < 2 { "Twins" } else { &name };
        write(&name, &patch_model(&note(title), &needs).unwrap());
    }
    let many = crate::library::local_module(folder.path()).unwrap();
    let mut content = loaded_page(&active, std::slice::from_ref(&many));
    content.toggle_package(builtin, false);
    content.toggle_package(many.id, true);
    content.module = Some(many.id);
    let entries = content.found().ids.clone();
    let twins: BTreeSet<_> = entries
        .iter()
        .filter_map(|id| {
            let row = content.entry_row(*id)?;
            (row.name == "Twins").then_some(row.subtitle)
        })
        .collect();
    assert_eq!(
        twins,
        BTreeSet::from(["Rule · Row 0.md".to_owned(), "Rule · Row 1.md".to_owned()])
    );
    let mut clear = |search: &str| {
        content.search = search.into();
        let before = entry_work_done();
        content.choose_found(many.id, false);
        let done = |work| entry_work_done()[work as usize] - before[work as usize];
        let work = (done(EntryWork::Closure), done(EntryWork::User));
        let chosen = content.package_rows().into_iter();
        let ticked = chosen.filter(|row| row.id == many.id).map(|row| row.ticked);
        let refusal = content.acts.refusal().map(str::to_owned);
        (work, ticked.sum::<usize>(), refusal)
    };
    let stays = "1 entry stays, because other entries need it.";
    let ((_, names), ticked, refusal) = clear("Shared");
    let refusal = refusal.as_deref();
    assert_eq!((names, ticked, refusal), (ROWS, ROWS + 1, Some(stays)));
    // One closure before the write, and one of the choice as written.
    assert_eq!(clear(""), ((2, 0), 0, None));

    // One tick changes the direct and required lists. Bulk choices include off-screen
    // matches and leave the hidden twin alone.
    content.search = "Twins".into();
    let twins = content.found();
    assert_eq!(twins.ids.len(), 2);
    let twin = twins.ids[0];
    let file = content.entry_row(twin).unwrap().path;
    content.toggle_entry(many.id, twin, true);
    let result = content.acts.of(many.id).unwrap();
    assert_eq!(result.words, format!("Using “Twins · {file}”."));
    assert_eq!(
        result.undo.as_ref().unwrap(),
        &format!("Undo use Twins · {file}")
    );
    assert_eq!(content.found().chosen, 1);
    assert_eq!(twins.chosen, 0);
    content.module = None;
    content.search = "Share".into();
    let needed = content.found();
    assert_eq!((needed.ids.len(), needed.chosen), (1, 0));
    assert_eq!(needed.ids[0], shared);
    content.module = Some(many.id);
    content.search = "Row ".into();
    let rows = content.found();
    assert_eq!((rows.ids.len(), rows.chosen), (ROWS - 2, 0));
    for on in [true, false] {
        content.choose_found(many.id, on);
        assert_eq!(content.found().chosen, if on { ROWS - 2 } else { 0 });
        assert_eq!(content.entry_row(rows.ids[ROWS - 3]).unwrap().checked, on);
        assert!(content.entry_row(twin).unwrap().checked);
        assert!(!content.entry_row(twins.ids[1]).unwrap().checked);
    }
    content.toggle_entry(many.id, twin, false);
    let result = content.acts.of(many.id).unwrap();
    assert_eq!(result.words, format!("Cleared “Twins · {file}”."));
    assert_eq!(
        result.undo.as_ref().unwrap(),
        &format!("Undo clear Twins · {file}")
    );
    content.module = None;
    content.search.clear();
    assert!(content.found().ids.is_empty());
}

/// The label that the DM adds outside is in the file after the next act, whatever came before.
#[test]
fn other_words_in_a_task_end_the_history_of_its_package() {
    for clear in [false, true] {
        let (_temp, active, mut content, package) = one_package();
        let file = active.path.join("Campaign.md");
        let read = || fs::read_to_string(&file).unwrap();
        content.toggle_package(package, false);
        content.toggle_package(package, true);
        let (from, to) = if clear {
            content.toggle_package(package, false);
            ("- [ ] ", "- [ ] My ")
        } else {
            content.module = Some(package);
            let id = content.found().ids[0];
            content.toggle_entry(package, id, false);
            ("  - Only: ", "  - Only: [[My label]], ")
        };
        let load = |content: &mut CampaignContent| read_files(content, &active, &[]);
        // The same words keep the history.
        load(&mut content);
        assert!(content.acts.next(false).is_some());
        let mine = read().replacen(from, to, 1);
        assert_ne!(read(), mine);
        fs::write(&file, &mine).unwrap();
        load(&mut content);
        assert!(content.acts.of(package).is_none(), "clear: {clear}");
        assert!(content.acts.next(false).is_none(), "clear: {clear}");
        assert_eq!(read(), mine);
        // The next act has an Undo again, back to the DM's words.
        content.toggle_package(package, clear);
        assert_ne!(read(), mine);
        let undo = content.acts.next(false).unwrap().id;
        design::acts::undo(&mut content, |page| &mut page.acts, undo);
        assert_eq!(read(), mine);
        assert!(content.acts.next(false).is_none());
    }
}

/// The page still shows the folder as it was before the change outside.
#[test]
fn an_act_stops_when_the_folder_as_it_is_now_does_not_allow_it() {
    let (_temp, active, mut content, package) = one_package();
    let file = active.path.join("Campaign.md");
    let read = || fs::read_to_string(&file).unwrap();
    let before = read();
    content.toggle_package(package, false);
    let cleared = read();
    // A second task. The act before it has no Undo now.
    let row = cleared.lines().find(|line| line.starts_with("- [ ]"));
    let row = format!("{}\n", row.unwrap());
    let two = cleared.replace(&row, &format!("{row}- [ ] Mine ^{package}\n"));
    fs::write(&file, &two).unwrap();
    let undo = |content: &mut CampaignContent| {
        let id = content.acts.next(false).unwrap().id;
        design::acts::undo(content, |page| &mut page.acts, id)
    };
    let name = content.current().unwrap().catalogue.package_name(package);
    assert_eq!(
        undo(&mut content),
        Some(splat::content::list_formats::two_tasks(&name))
    );
    assert_eq!(read(), two);

    // A note that Splat cannot read can need an entry. A clear and its Undo both look.
    fs::write(&file, &cleared).unwrap();
    let mut content = loaded_page(&active, &[]);
    content.toggle_package(package, true);
    assert_eq!(read(), before);
    let broken = active.path.join("Broken.md");
    fs::write(&broken, "---\nsplat_id: [\n---\n").unwrap();
    let why = "Fix Broken.md first.".to_owned();
    assert_eq!(undo(&mut content), Some(why.clone()));
    assert_eq!(read(), before);
    let mut content = loaded_page(&active, &[]);
    fs::remove_file(&broken).unwrap();
    content.toggle_package(package, false);
    assert_eq!(read(), cleared);
    assert_eq!(undo(&mut content), None);
    fs::write(&broken, "---\nsplat_id: [\n---\n").unwrap();
    content.toggle_package(package, false);
    assert_eq!(content.acts.refusal(), Some(why.as_str()));
    assert_eq!(read(), before);

    // The footer names the line of Campaign.md in plain words.
    fs::remove_file(&broken).unwrap();
    let mut content = loaded_page(&active, &[]);
    fs::write(&file, "---\nsplat_id: [\n---\n").unwrap();
    content.toggle_package(package, false);
    let why = "Campaign.md: Line 2 opens a list with [ that never closes. Use the original ID without brackets.";
    assert_eq!(content.acts.refusal(), Some(why));
}

/// A task without an ID can be the one of any package while Splat cannot read one of them. Here
/// it is the task of the other package.
#[test]
fn a_task_without_an_id_has_no_owner_while_splat_cannot_read_a_package() {
    for other in ["Guide", "Northern Guide"] {
        acts_with_a_package_that_splat_cannot_read(other);
    }
}

#[cfg(test)]
fn acts_with_a_package_that_splat_cannot_read(other: &str) {
    let (_temp, active, _, builtin) = one_package();
    let file = active.path.join("Campaign.md");
    let read = || fs::read_to_string(&file).unwrap();
    let original = read();
    let added =
        |text: &str, row: &str| text.replacen("## Packages\n", &format!("## Packages\n{row}"), 1);
    let with_row = |row: &str| added(&original, row);
    let folders = tempfile::tempdir().unwrap();
    let make = |folder: &str, name: &str, notes: &[&str]| {
        let path = folders.path().join(folder);
        fs::create_dir(&path).unwrap();
        let mut text = crate::library::note_text(name, "package", Some(folder));
        if name != "Guide" {
            text = text.replacen("---\n", "---\naliases: [Guide]\n", 1);
        }
        fs::write(path.join("Package.md"), text).unwrap();
        for note in notes {
            let text = crate::library::note_text(note, "item", None);
            fs::write(path.join(format!("{note}.md")), text).unwrap();
        }
        crate::library::local_module(&path).unwrap()
    };
    // The built-in package has a Scout, so a link to that name alone finds two entries.
    let guide = make("guide", "Guide", &["Ash Ranger", "Ash Scout", "Ash Wolf"]);
    let northern = make("northern", other, &["North Ranger"]);
    let modules = [guide.clone(), northern.clone()];
    let twin = make("twin", "Guide", &[]);
    let three = [guide.clone(), northern.clone(), twin];
    let mut campaigns = Campaigns::at(folders.path().join("settings.json"));
    for module in &modules {
        campaigns.register_module(module.clone()).unwrap();
    }
    campaigns.open_for_test(&active);
    let manifest = northern.path.join("Package.md");
    let copy = northern.path.join("Package (conflict).md");
    let gone = folders.path().join("gone");
    let good = fs::read_to_string(&manifest).unwrap();
    let fault = |kind: &str, on: bool| {
        match (kind, on) {
            ("away", true) => fs::rename(&northern.path, &gone),
            ("away", false) => fs::rename(&gone, &northern.path),
            ("two files", true) => fs::write(&copy, &good),
            ("two files", false) => fs::remove_file(&copy),
            (_, true) => fs::write(&manifest, "---\nsplat_id: [\n---\n"),
            (_, false) => fs::write(&manifest, &good),
        }
        .unwrap();
    };
    let note = |content: &mut CampaignContent, name: &str| {
        let entries = &content.current().unwrap().catalogue.entries;
        let mut own = entries.values().filter(|item| item.owner == guide.id);
        let found = own.find(|item| item.entry.name == name);
        found.unwrap().entry.id
    };
    let press = |content: &mut CampaignContent, act: &str| {
        let (scout, wolf) = (note(content, "Ash Scout"), note(content, "Ash Wolf"));
        match act {
            "whole" => content.toggle_package(guide.id, true),
            "only some" => {
                (content.module, content.search) = (Some(guide.id), "Ash Wolf".into());
                content.choose_found(guide.id, true);
            }
            "add one" => {
                let target = crate::content_workspace::PackageEntry::of(
                    &content.current().unwrap().catalogue.entries[&wolf].entry,
                );
                let write = campaigns.choose_in_campaign(active.id, guide.id, Some(&target));
                return write.err();
            }
            "clear one" | "clear the last" => content.toggle_entry(guide.id, scout, false),
            "off" => content.toggle_package(guide.id, false),
            _ => {
                let step = content.acts.next(act == "Redo").unwrap().id;
                return design::acts::undo(content, |page| &mut page.acts, step);
            }
        }
        content.acts.refusal().map(str::to_owned)
    };
    // Sync adds a second claim after the list was drawn. The other package
    // leaves the first file in the catalogue, so presence alone is not enough.
    for bulk in [false, true] {
        let mut page = loaded_page(&active, &modules);
        page.module = Some(guide.id);
        page.search = "Ash".into();
        assert_eq!(page.found().ids.len(), 3);
        let wolf = note(&mut page, "Ash Wolf");
        let scout = note(&mut page, "Ash Scout");
        let choose = |page: &mut CampaignContent| {
            if bulk {
                page.choose_found(guide.id, true);
            } else {
                page.toggle_entry(guide.id, wolf, true);
            }
        };
        let source = guide.path.join("Ash Wolf.md");
        let owner = if bulk { &northern } else { &guide };
        let conflict = owner.path.join("Ash Wolf (conflict).md");
        let wolf_text = fs::read(&source).unwrap();
        let before = original.replacen("---\n", "---\n# From the laptop.\n", 1);
        assert_ne!(before, original);
        fs::write(&file, &before).unwrap();
        fs::write(&conflict, &wolf_text).unwrap();
        choose(&mut page);
        assert_eq!(read(), before, "a disputed entry was chosen, bulk={bulk}");
        let why = page.acts.refusal().expect("disputed file");
        assert!(why.contains("Ash Wolf.md"), "{why}");
        assert!(page.acts.of(guide.id).is_none());
        assert_eq!(page.found().chosen, 0);
        assert_eq!(fs::read(&source).unwrap(), wolf_text);
        assert_eq!(fs::read(&conflict).unwrap(), wolf_text);

        fs::remove_file(&conflict).unwrap();
        choose(&mut page);
        let chosen = read();
        assert!(chosen.contains(&wolf.to_string()), "{chosen}");
        assert!(chosen.contains("# From the laptop.\n"));
        assert_eq!(page.acts.refusal(), None);
        assert!(page.entry_row(wolf).unwrap().checked);
        assert_eq!(page.entry_row(scout).unwrap().checked, bulk);
        assert_eq!(page.found().chosen, if bulk { 3 } else { 1 });

        fs::write(&conflict, &wolf_text).unwrap();
        if bulk {
            page.choose_found(guide.id, false);
            let cleared = read();
            assert_ne!(cleared, chosen);
            assert_eq!(page.found().chosen, 0);
            let id = page.acts.of(guide.id).unwrap().id;
            let undo = |page: &mut CampaignContent| design::acts::undo(page, |p| &mut p.acts, id);
            let why = undo(&mut page).expect("Undo would restore the disputed choice");
            assert!(why.contains("Ash Wolf.md"), "{why}");
            assert_eq!(read(), cleared);
            fs::remove_file(&conflict).unwrap();
            assert_eq!(undo(&mut page), None);
            assert_eq!(read(), chosen);
        } else {
            assert_eq!(press(&mut page, "Undo"), None);
            assert_eq!(read(), before);
            let why = press(&mut page, "Redo").expect("Redo would restore the disputed choice");
            assert!(why.contains("Ash Wolf.md"), "{why}");
            assert_eq!(read(), before);
            fs::remove_file(&conflict).unwrap();
        }

        // Both using the whole package and clearing it replace the individual
        // choice. Undo must check Wolf before restoring that choice.
        if !bulk {
            choose(&mut page);
        }
        assert_eq!(read(), chosen);
        let wolf_link = format!("[[Ash Wolf|Ash Wolf]] %% splat id={wolf} %%");
        assert!(chosen.contains(&wolf_link), "{chosen}");
        let unchanged = |expected: &str| {
            assert_eq!(read(), expected);
            assert_eq!(fs::read(&source).unwrap(), wolf_text);
            assert_eq!(fs::read(&conflict).unwrap(), wolf_text);
        };
        for all in [true, false] {
            page.toggle_package(guide.id, all);
            let switched = read();
            assert_ne!(switched, chosen);
            assert_eq!(switched.contains(&wolf_link), !all);
            assert_eq!(page.found().chosen, if all { 3 } else { 0 });
            let id = page.acts.of(guide.id).unwrap().id;
            let undo = |page: &mut CampaignContent| design::acts::undo(page, |p| &mut p.acts, id);
            fs::write(&conflict, &wolf_text).unwrap();
            let why = undo(&mut page).expect("Undo must check the individual Wolf choice");
            assert!(why.contains("Ash Wolf.md"), "{why}");
            unchanged(&switched);
            fs::remove_file(&conflict).unwrap();
            assert_eq!(undo(&mut page), None);
            assert_eq!(read(), chosen);
            assert!(page.entry_row(wolf).unwrap().checked);
            assert_eq!(page.entry_row(scout).unwrap().checked, bulk);
        }

        // Unticking Scout needs a new individual link for Wolf.
        page.toggle_package(guide.id, true);
        let whole = read();
        assert_eq!(
            page.current().unwrap().chosen(guide.id),
            Some(&Selection::All)
        );
        assert!(!whole.contains(&wolf_link));
        fs::write(&conflict, &wolf_text).unwrap();
        page.toggle_entry(guide.id, scout, false);
        let why = page
            .acts
            .refusal()
            .expect("unticking Scout must check Wolf");
        assert!(why.contains("Ash Wolf.md"), "{why}");
        unchanged(&whole);
        assert!(page.entry_row(scout).unwrap().checked);

        fs::remove_file(&conflict).unwrap();
        page.toggle_entry(guide.id, scout, false);
        let individual = read();
        assert_eq!(page.acts.refusal(), None);
        assert!(individual.contains(&wolf_link), "{individual}");
        assert!(!individual.contains(&scout.to_string()), "{individual}");
        assert!(individual.contains("# From the laptop.\n"));
        assert!(page.entry_row(wolf).unwrap().checked);
        assert!(!page.entry_row(scout).unwrap().checked);
        assert_eq!(page.found().chosen, 2);
        assert_eq!(press(&mut page, "Undo"), None);
        assert_eq!(read(), whole);
        fs::write(&conflict, &wolf_text).unwrap();
        let why = press(&mut page, "Redo").expect("Redo must check Wolf again");
        assert!(why.contains("Ash Wolf.md"), "{why}");
        unchanged(&whole);
        assert!(page.entry_row(scout).unwrap().checked);
        fs::remove_file(&conflict).unwrap();
        fs::write(&file, &original).unwrap();
    }
    // The package file can have another name, beside a `Package.md` that is a plain note.
    let named = northern.path.join("North.md");
    fs::rename(&manifest, &named).unwrap();
    for text in [
        "# What to pack\n".to_owned(),
        crate::library::note_text("Pack", "item", None),
    ] {
        fs::write(&manifest, text).unwrap();
        let unusable = campaigns.package_names().unusable;
        assert!(
            unusable.is_empty(),
            "{:?}",
            unusable.first().map(|p| p.repair)
        );
    }
    fs::rename(&named, &manifest).unwrap();
    // A second manifest may have any filename. Saving a task by alias
    // must agree with the catalogue even after the next reload.
    if other != "Guide" {
        let north = std::slice::from_ref(&northern);
        let before = with_row("- [ ] Guide\n");
        let after = with_row("- [x] Guide\n");
        for case in ["root", "nested", "moved", "new", "changed"] {
            let path = if case == "root" {
                "Core.md"
            } else {
                "Old/Core.md"
            };
            let mut extra = northern.path.join(path);
            fs::create_dir_all(extra.parent().unwrap()).unwrap();
            match case {
                "new" => {}
                "changed" => fs::write(&extra, "# An ordinary note").unwrap(),
                _ => fs::write(&extra, &good).unwrap(),
            }
            fs::write(&file, &before).unwrap();
            let mut content = loaded_page(&active, north);
            match case {
                "moved" => {
                    let moved = extra.with_file_name("Guide.md");
                    fs::rename(&extra, &moved).unwrap();
                    extra = moved;
                }
                "new" | "changed" => fs::write(&extra, &good).unwrap(),
                _ => {}
            }
            for _ in 0..2 {
                content.toggle_package(northern.id, true);
                assert_eq!(read(), before, "{case}: wrote a disputed alias");
                assert!(content.acts.refusal().unwrap().contains("Guide"));
            }
            fs::remove_file(extra).unwrap();
            read_files(&mut content, &active, north);
            content.toggle_package(northern.id, true);
            assert_eq!(read(), after, "{path}");
            read_files(&mut content, &active, north);
            assert_eq!(
                content.current().unwrap().chosen(northern.id),
                Some(&Selection::All)
            );
        }
        fs::write(&file, &original).unwrap();
    }
    for kind in ["away", "broken", "two files"] {
        if other != "Guide" {
            // The only owner of the alias goes away. The history is still there, even if
            // another package changes meanwhile. Only a change to this task ends it.
            let north = std::slice::from_ref(&northern);
            let row = "- [x] Guide\n  - Only: [[North Ranger|Mira's scout]]\n";
            let whole = with_row("- [x] Guide\n");
            fs::write(&file, with_row(row)).unwrap();
            let mut content = loaded_page(&active, north);
            content.toggle_package(northern.id, true);
            assert_eq!(read(), whole, "{kind}");
            let id = content.acts.of(northern.id).unwrap().id;
            let step = |page: &mut CampaignContent| design::acts::undo(page, |p| &mut p.acts, id);
            let next = |page: &mut CampaignContent, redo| page.acts.next(redo).map(|act| act.id);
            fault(kind, true);
            read_files(&mut content, &active, north);
            assert_eq!(next(&mut content, false), Some(id), "{kind}: lost Undo");
            let why = step(&mut content).unwrap();
            assert!(
                why.contains("does not know which package “Guide”"),
                "{kind}: {why}"
            );
            assert_eq!(read(), whole, "{kind}");
            content.toggle_package(builtin, false);
            let kept = original.replace("- [x]", "- [ ]");
            let all = added(&kept, "- [x] Guide\n");
            assert_eq!(read(), all, "{kind}");
            fault(kind, false);
            // While a second package owns the name too, the old history cannot decide
            // which package to change.
            read_files(&mut content, &active, &modules);
            assert_eq!(step(&mut content), Some(choice_changed(other)), "{kind}");
            assert_eq!(read(), all, "{kind}");
            read_files(&mut content, &active, north);
            assert_eq!(step(&mut content), None, "{kind}");
            assert_eq!(read(), added(&kept, row), "{kind}");
            fault(kind, true);
            read_files(&mut content, &active, north);
            assert_eq!(next(&mut content, true), Some(id), "{kind}: lost Redo");
            fault(kind, false);
            read_files(&mut content, &active, north);
            assert_eq!(step(&mut content), None, "{kind}");
            assert_eq!(read(), all, "{kind}");
            fault(kind, true);
            let mine = all.replace("Guide\n", "Guide\n  - Only: [[My choice]]\n");
            fs::write(&file, &mine).unwrap();
            read_files(&mut content, &active, north);
            assert_eq!(content.acts.applied(id), None, "{kind}: changed task");
            assert!(content.acts.of(builtin).is_some(), "{kind}");
            fault(kind, false);
            assert_eq!(read(), mine, "{kind}");
        }
        for act in [
            "whole",
            "only some",
            "add one",
            "clear one",
            "clear the last",
            "off",
            "Undo",
            "Redo",
        ] {
            // The page as it was, the page after it reads the folders again, and that page when
            // the fault is gone and it did not read them since.
            for when in ["as it was", "read again", "mended"] {
                let case = format!("{other}, {kind}, {act}, {when}");
                let more = match act {
                    "clear the last" => "",
                    _ => ", [[Ash Ranger]], [[North Ranger|Mira's scout]]",
                };
                let row = format!("- [x] Guide\n  - Only: [[Ash Scout|Mira's label]]{more}\n");
                fs::write(&file, with_row(&row)).unwrap();
                let mut content = loaded_page(&active, &modules);
                match act {
                    "Undo" => assert_eq!(press(&mut content, "whole"), None, "{case}"),
                    "Redo" => {
                        assert_eq!(press(&mut content, "whole"), None, "{case}");
                        assert_eq!(press(&mut content, "Undo"), None, "{case}");
                    }
                    _ => {}
                }
                let before = read();
                assert!(before.contains(&row), "{case}");
                fault(kind, true);
                if when != "as it was" {
                    read_files(&mut content, &active, &modules);
                }
                // An entry that the page does not show as chosen has nothing to clear. At first two
                // packages have the name. When one of them goes, only its name in Settings is
                // known: with the name “Guide” the page still shows no choice.
                let scout = note(&mut content, "Ash Scout");
                let chosen = content.entry_row(scout).unwrap().checked;
                let clears = act.starts_with("clear");
                let nothing = clears && !chosen;
                let unclear = when == "as it was" || other == "Guide";
                assert_eq!(nothing, clears && unclear, "{case}");
                // The act made a task with the ID, so its Undo needs no name.
                if when != "mended" && act == "Undo" {
                    assert_eq!(press(&mut content, act), None, "{case}");
                    assert_eq!(read(), with_row(&row), "{case}");
                    fault(kind, false);
                    continue;
                }
                if when != "mended" {
                    if !nothing {
                        let why = press(&mut content, act).expect(&case);
                        let words = format!(
                            "Splat cannot read “{other}”, so it does not know which package “Guide” in Campaign.md means."
                        );
                        assert!(why.contains(&words), "{case}: {why}");
                    }
                    assert_eq!(read(), before, "{case}");
                    fault(kind, false);
                    continue;
                }
                fault(kind, false);
                assert_eq!(press(&mut content, act), None, "{case}");
                // The name is the one of two packages, so the act has its own task or none.
                assert!(read().contains(&row), "{case}: {}", read());
                let same = nothing || ["clear the last", "off"].contains(&act);
                assert_eq!(read() == before, same, "{case}");
                // The page showed a choice that the file does not have now.
                assert!(nothing || !same || content.refresh_pending, "{case}");
            }
        }

        // The package itself. Its file can have a name that no package has now.
        // A name that two others have is not its name.
        for (row, refused, modules) in [
            ("- [x] Guide\n", false, &modules[..]),
            ("- [x] Guide\n", false, &three),
            ("- [x] Marches\n", true, &modules),
        ] {
            fs::write(&file, with_row(row)).unwrap();
            let mut content = loaded_page(&active, modules);
            fault(kind, true);
            content.toggle_package(northern.id, true);
            let case = format!("{other}, {kind}, {row}");
            assert_eq!(content.acts.refusal().is_some(), refused, "{case}");
            assert!(read().contains(row), "{case}");
            let own = format!("- [x] {other} ^{}\n", northern.id);
            assert_eq!(read().contains(&own), !refused, "{case}");
            fault(kind, false);
            // The package has its other names again, and its task is the one with its ID.
            if !refused {
                let mut content = loaded_page(&active, modules);
                content.toggle_package(northern.id, false);
                assert_eq!(content.acts.refusal(), None, "{case}");
                assert!(read().contains(row), "{case}");
                assert!(read().contains(&own.replace("[x]", "[ ]")), "{case}");
            }
        }
        fault(kind, true);
        let walked = splat::content::work::folders_walked();
        let names = campaigns.package_names();
        assert!(names.unusable.iter().any(|p| p.id == northern.id), "{kind}");
        let now = splat::content::work::folders_walked();
        assert_eq!(now, walked, "{kind}: an act reads no note of the package");
        if other != "Guide" {
            // Only this package has the name in Settings.
            let row = format!("- [x] {other}\n");
            fs::write(&file, with_row(&row)).unwrap();
            let choices = CampaignDocument::load(&active).unwrap().choices(&names);
            let mut ids = choices.iter().filter_map(|choice| choice.package.id);
            assert!(ids.any(|id| id == northern.id), "{kind}: Remove names it");
            let mut content = loaded_page(&active, &modules);
            content.toggle_package(northern.id, false);
            let cleared = with_row(&row.replace("[x]", "[ ]"));
            assert_eq!(read(), cleared, "{kind}");
            assert_eq!(press(&mut content, "Undo"), None, "{kind}");
            assert_eq!(read(), with_row(&row), "{kind}");
            assert_eq!(press(&mut content, "Redo"), None, "{kind}");
            assert_eq!(read(), cleared, "{kind}");
        }

        // A task with the ID, and a package without a task.
        let row = format!("- [x] Mine ^{}\n", guide.id);
        fs::write(&file, with_row(&row)).unwrap();
        let mut content = loaded_page(&active, &modules);
        assert_eq!(press(&mut content, "off"), None, "{kind}");
        assert_eq!(read(), with_row(&row.replace("[x]", "[ ]")), "{kind}");
        fs::write(&file, &original).unwrap();
        let mut content = loaded_page(&active, &modules);
        assert_eq!(press(&mut content, "whole"), None, "{kind}");
        assert!(
            read().contains(&format!("- [x] Guide ^{}\n", guide.id)),
            "{kind}"
        );
        fault(kind, false);
    }
}

#[test]
fn an_apply_or_an_undo_that_is_not_whole_stays_until_the_dm_closes_it() {
    let (_temp, active, mut content, _) = one_package();
    let file = active.path.join("Campaign Package/Items/Rod.md");
    let line = |content: &CampaignContent| {
        let act = content.acts.of("apply").unwrap();
        (act.words.clone(), act.attention)
    };
    let warning = Some(design::Tone::Warning);
    let why = campaign_package::NotKnown::Changed;
    let applied = Applied::not_known_for_tests(vec![], &file, why);
    assert!(!content.show_applied(ResultOrder::step(HasUndo::Later), applied));
    let words = "Apply did not finish. It has no Undo: a file changed at the same time.";
    assert_eq!(line(&content), (words.to_owned(), warning));
    content.acts.warn(LEFT, "Splat skipped 1 change.");
    assert!(content.show_applied(ResultOrder::step(HasUndo::Later), Applied::of_lines(vec![])));
    assert!(content.refresh_pending);
    assert_eq!(content.acts.refusal(), Some("Nothing was applied."));
    let left = |content: &CampaignContent| content.acts.of(LEFT).is_some();
    assert!(left(&content), "an Apply that wrote nothing leaves it");
    let kept = |kept| Undone::Done {
        kept,
        faults: vec![],
    };
    assert!(!content.show_undone(ResultOrder::step(HasUndo::Later), kept(vec![file.clone()])));
    assert!(!left(&content), "the Undo ends it");
    let words = "Apply undone. Splat kept Rod.md: it changed since the Apply.";
    assert_eq!(line(&content), (words.to_owned(), warning));
    assert!(content.show_undone(ResultOrder::step(HasUndo::Later), kept(vec![])));
    assert_eq!(line(&content), ("Apply undone.".to_owned(), None));

    // The new review can have no rows at all. Use the submitted files.
    let lines = ["East/Rod.md", "West/Rod.md"].map(|path| {
        let mut proposal = Proposal::for_tests(path, "Rod", "item", Move::UpdateSheet, None);
        proposal.review_file = Some((active.id, path.to_owned()));
        campaign_package::Line {
            proposal,
            outcome: Outcome::Stale,
        }
    });
    let applied = Applied::of_lines(lines.into());
    assert!(!content.show_applied(ResultOrder::step(HasUndo::Later), applied));
    let message = content.acts.refusal().unwrap();
    assert!(message.contains("Splat skipped 2 changes"));
    assert!(message.contains("Rod · East/Rod.md"));
    assert!(message.contains("Rod · West/Rod.md"));
}

#[test]
fn a_second_campaign_file_does_not_end_the_choice_of_a_package() {
    let (_temp, active, mut content, _) = one_package();
    let folders = tempfile::tempdir().unwrap();
    let path = folders.path().join("guide");
    fs::create_dir(&path).unwrap();
    let package = crate::library::note_text("Guide", "package", Some("guide"));
    fs::write(path.join("Package.md"), package).unwrap();
    let item = crate::library::note_text("Ash Rod", "item", None);
    fs::write(path.join("Ash Rod.md"), item).unwrap();
    let guide = crate::library::local_module(&path).unwrap();
    let folder = splat::content::read_folder(&path).unwrap();
    let rod = folder.entries.iter().find(|entry| entry.kind == "item");
    let rod = rod.unwrap().id;
    let mut campaigns = Campaigns::at(folders.path().join("settings.json"));
    campaigns.register_module(guide.clone()).unwrap();
    campaigns.open_for_test(&active);
    campaigns
        .choose_in_campaign(active.id, guide.id, None)
        .unwrap();
    // A note of the campaign needs the rod, and the import has it in the package.
    let user = crate::library::note_text("Ash Guard", "creature", None);
    let needs = serde_yaml_ng::to_value([EntryRef::id(rod)]).unwrap();
    let user =
        splat::content::formats::patch_model(&user, &[("splat_requires", Some(needs))]).unwrap();
    fs::write(active.path.join("Ash Guard.md"), user).unwrap();
    fs::create_dir_all(active.path.join("Campaign Package")).unwrap();
    let routes = format!(
        "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: package\nsplat_name: Campaign Package\nsplat_namespace: campaign_package\nsplat_import_form: 3\nsplat_import_routes:\n  \"item:rod\":\n    name: Ash Rod\n    kind: item\n    id: {rod}\n    package: {}\n    sources:\n    - \"item:rod\"\n---\n\n# Campaign Package\n",
        Uuid::new_v4(),
        guide.id
    );
    fs::write(active.path.join("Campaign Package/Package.md"), routes).unwrap();
    let ctx = StateContext::default();
    let moves_back = |content: &mut CampaignContent| {
        content.check_now(&ctx, &campaigns);
        let check = content.review.pending.as_mut().unwrap();
        crate::state_context::wait_for_answer(&mut check.receiver);
        content.finish_check();
        let rows = content.review.rows.iter();
        rows.filter(|row| row.change == Move::ToCampaign)
            .map(|row| row.name.clone())
            .collect::<Vec<_>>()
    };
    let none = Vec::<String>::new();
    assert_eq!(
        moves_back(&mut content),
        none,
        "the campaign uses the package"
    );
    fs::copy(
        active.path.join("Campaign.md"),
        active.path.join("Campaign (conflict).md"),
    )
    .unwrap();
    assert_eq!(
        moves_back(&mut content),
        none,
        "the package is still chosen"
    );
    let why = content.review.failure.as_deref().unwrap();
    assert!(why.contains("Campaign (conflict).md"), "{why}");
}
