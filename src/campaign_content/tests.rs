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
        self.pending = Some(mpsc::channel().1);
    }

    pub fn wait_for_packages(&mut self) {
        if let Some(load) = &mut self.pending {
            crate::state_context::wait_for_answer(load);
        }
    }

    pub fn hold_apply(&mut self, campaign: Uuid) -> HeldApply {
        self.review.campaign = Some(campaign);
        let (sender, receiver) = mpsc::channel();
        let writing = Some(ResultOrder::step());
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
    crate::hermetic::closed::next_folder(moved.clone());
    assert_eq!(crate::hermetic::pick_folder(Some(temp.path())), Some(moved));
    assert!(crate::hermetic::pick_folder(None).is_none());
}

#[cfg(test)]
fn loaded_page(active: &Campaign) -> CampaignContent {
    CampaignContent {
        active: Some(active.clone()),
        snapshot: Some(load_snapshot(active, &[], &[]).unwrap()),
        ..Default::default()
    }
}

#[test]
fn recovered_choices_wait_for_a_file_that_changed() {
    let (_temp, active) = splat_content_ui::test_support::temp_campaign(|root| {
        let campaign = Campaign::local(Uuid::new_v4(), "Test campaign", root);
        splat_content_ui::test_support::with_document(campaign)
    });
    let mut drafts = Drafts::new(Some(active.id));
    let mut content = loaded_page(&active);
    let package = content.package_rows()[0].id;
    content.toggle_package(package, false);
    // An earlier draft has no unchecked lines. Its enabled choices still count.
    let mut earlier = Drafts::new(Some(active.id));
    let snapshot = content.snapshot.as_ref().unwrap();
    let (claim, _) = earlier.claim::<()>(&content.editor, Kind::PACKAGE_CHOICES);
    claim.update(
        &mut earlier,
        (
            &snapshot.file.selections,
            snapshot.choices.ordered(),
            std::collections::BTreeMap::<Uuid, ()>::new(),
        ),
    );
    earlier.restart();
    let mut recovered = loaded_page(&active);
    recovered.recover(&mut earlier);
    assert!(recovered.save_state().unwrap().can_save());
    assert_eq!(
        recovered.snapshot.unwrap().choices.ordered(),
        snapshot.choices.ordered()
    );
    content.recover(&mut drafts);
    drafts.finish();
    let first_pass = drafts.writer()().0.unwrap();
    drafts.saved();
    content.recover(&mut drafts);
    drafts.finish();
    assert_eq!(
        (drafts.changed(), drafts.writer()().0.unwrap()),
        (false, first_pass)
    );
    drafts.restart();
    let mut manifest = CampaignDocument::load(&active).unwrap();
    let extra = PackageSelection::all(Some("Extra".into()), Uuid::new_v4());
    manifest.selections.push(extra);
    manifest.save().unwrap();
    let mut reopened = loaded_page(&active);
    reopened.recover(&mut drafts);
    assert!(reopened.dirty());
    let waits = reopened.save_state().unwrap().waits;
    assert_eq!(waits.as_deref(), Some(CHANGED_ON_DISK));
    reopened.discard_choices();
    reopened.recover(&mut drafts);
    assert!(!reopened.dirty());
    drafts.restart();
    let mut again = loaded_page(&active);
    again.recover(&mut drafts);
    assert!(!again.dirty() && drafts.is_empty());

    // A change of label alone belongs to the file, even if that entry moved up.
    let mut manifest = CampaignDocument::load(&active).unwrap();
    let named = "[The doorman](splat:dnd2024:creatures/goblin_warrior)";
    manifest.selections[0].selection = Selection::Selected {
        entries: vec![
            EntryRef::id(Uuid::new_v4()),
            EntryRef {
                id: None,
                key: Some("dnd2024:creatures/goblin_warrior".into()),
                link: Some(named.into()),
            },
        ],
    };
    manifest.save().unwrap();
    let mut content = loaded_page(&active);
    let snapshot = content.snapshot.as_mut().unwrap();
    let mut choices = snapshot.choices.ordered();
    let Selection::Selected { entries } = &mut choices[0].selection else {
        panic!()
    };
    entries.remove(0);
    snapshot.set(choices);
    content.recover(&mut drafts);
    drafts.restart();
    let path = active.path.join("Campaign.md");
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains(named));
    fs::write(&path, text.replace("The doorman", "The spy")).unwrap();
    let mut reopened = loaded_page(&active);
    reopened.recover(&mut drafts);
    assert!(reopened.save_state().unwrap().can_save());
    reopened.save_now();
    assert!(!reopened.dirty(), "{:?}", reopened.save_error());
    assert!(fs::read_to_string(path).unwrap().contains(&format!(
        "Only: {}",
        named.replace("The doorman", "The spy")
    )));
}

#[cfg(feature = "test-support")]
pub fn applied_changes_reload_the_catalogue_and_failures_are_shown(
    observe: impl FnOnce(CampaignContent) -> CampaignContent,
) {
    let id = Uuid::new_v4();
    let mut page = CampaignContent::default();
    let held = page.hold_apply(id);
    let mut page = observe(page);
    held.finish();
    assert!(page.finish_check());
    assert!(page.refresh_pending);
    let held = page.hold_apply(id);
    held.vanish();
    assert!(!page.finish_check());
    assert!(page.review.failure.is_some());
}

/// Try Save after all short paths and both longer paths through a second Clear.
/// The package actions have one-way Undo.
#[test]
fn an_outside_link_survives_package_choices() {
    use crate::content_workspace::{IndexedEntry, builtin_manifest};
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Step {
        Clear,
        Undo,
        Save,
        Discard,
        UndoDiscard,
        Outside { label: bool },
        Untick,
        Tick,
        Reload,
    }
    use Step::*;
    let guide = "[The guide](splat:dnd2024:creatures/goblin_boss)";
    let (dir, campaign) = splat_content_ui::test_support::temp_campaign(|root| {
        Campaign::local(Uuid::new_v4(), "Test", root)
    });
    let path = dir.path().join("Campaign.md");
    let entry = builtin_manifest();
    let id = entry.id;
    let mut catalogue = Catalogue::default();
    let [wolf, scout] = ["Wolf", "Scout"].map(|name| {
        let text = crate::library::note_text(name, "creature", None);
        let entry = splat::content::Entry::parse(&format!("{name}.md"), &text).unwrap();
        let creature = entry.id;
        catalogue.entries.insert(
            creature,
            IndexedEntry {
                entry,
                owner: id,
                private: false,
            },
        );
        creature
    });
    catalogue.modules.push(ModuleIndex {
        id,
        name: entry.name.clone(),
        entries: vec![wolf, scout],
        private: false,
    });
    catalogue.entries.insert(
        id,
        IndexedEntry {
            entry,
            owner: id,
            private: false,
        },
    );
    let catalogue = Arc::new(catalogue);
    let whole = CampaignDocument::new(&campaign).unwrap().text;
    let link = format!("[[{wolf}]]");
    let alias = format!("[[{wolf}|The guide]]");
    let selected = whole.replace(&format!("^{id}"), &format!("^{id}\n  - Only: {link}"));
    let read = || {
        Snapshot::new(
            CampaignDocument::load(&campaign).unwrap(),
            catalogue.clone(),
        )
    };
    let file = || fs::read_to_string(&path).unwrap();
    let mut todo = vec![(&whole, vec![]), (&selected, vec![])];
    for label in [false, true] {
        let edit = Outside { label };
        todo.push((
            &selected,
            vec![Clear, Save, Undo, edit, Reload, Clear, Undo],
        ));
        todo.push((
            &selected,
            vec![Clear, Save, edit, Undo, Reload, Clear, Undo],
        ));
    }
    let mut count = 0;
    let mut witnessed = BTreeSet::new();
    let mut lost = Vec::new();
    while let Some((start, steps)) = todo.pop() {
        fs::write(&path, start).unwrap();
        let mut outside = None;
        let mut page = CampaignContent {
            snapshot: Some(read()),
            ..Default::default()
        };
        for &step in &steps {
            match step {
                Clear => page.toggle_package(id, false),
                Untick | Tick => page.toggle_entry(id, scout, step == Tick),
                Undo | UndoDiscard => {
                    if let Some(edit) = outside {
                        witnessed.insert(edit);
                    }
                    let object = if step == Undo {
                        id.to_string()
                    } else {
                        "discard".into()
                    };
                    let act = page.acts.of(object).unwrap().id;
                    design::acts::undo(&mut page, |p| &mut p.acts, act);
                }
                Save => page.save_now(),
                Discard => page.discard_choices(),
                Outside { label } => {
                    let text = file();
                    let enabled = text.contains("- [x]");
                    outside = Some((enabled, label));
                    let words = if label {
                        alias.clone()
                    } else {
                        format!("{link}, {guide}")
                    };
                    assert!(text.contains(&link));
                    fs::write(&path, text.replace(&link, &words)).unwrap();
                }
                Reload => {
                    let (send, load) = mpsc::channel();
                    send.send(Ok(read())).unwrap();
                    page.pending = Some(load);
                    assert!(page.take_load(&Campaigns::default()));
                }
            }
        }
        count += 1;
        if steps.len() < 5 {
            let mut offer = |step| {
                let mut more = steps.clone();
                more.push(step);
                todo.push((start, more));
            };
            offer(Reload);
            let current = page.snapshot.as_ref().unwrap();
            if let Some(choice) = current.choices.chosen(id) {
                offer(Clear);
                if choice.selection == Selection::All {
                    offer(Untick);
                } else if !current.closure.direct.contains(&scout) {
                    offer(Tick);
                }
            }
            if page.acts.of(id).is_some() {
                offer(Undo);
            }
            if page.dirty() {
                offer(Discard);
            }
            if page.acts.of("discard").is_some() {
                offer(UndoDiscard);
            }
            if page.save_state().unwrap().can_save() {
                offer(Save);
            }
            if outside.is_none() && file().contains(&link) {
                offer(Outside { label: false });
                offer(Outside { label: true });
            }
        }
        if let Some((_, label)) = outside {
            page.save_now();
            if !file().contains(if label { alias.as_str() } else { guide }) {
                lost.push(steps);
            }
        }
    }
    eprintln!("{count} package paths, {} failures", lost.len());
    assert_eq!(
        witnessed.len(),
        4,
        "outside edit, Undo and Save: {witnessed:?}"
    );
    assert!(lost.is_empty(), "lost The guide after {lost:?} then Save");
}
