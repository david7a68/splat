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

#[cfg(test)]
fn one_package() -> (tempfile::TempDir, Campaign, CampaignContent, Uuid) {
    let (temp, active) = splat_content_ui::test_support::temp_campaign(|root| {
        let campaign = Campaign::local(Uuid::new_v4(), "Test campaign", root);
        splat_content_ui::test_support::with_document(campaign)
    });
    let content = loaded_page(&active);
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
    let walked = splat::content::work::folders_walked();
    content.toggle_package(package, false);
    assert_eq!(read(), cleared);
    assert!(!content.package_rows()[0].chosen);
    // Words elsewhere in the file are no part of the choice.
    fs::write(&file, format!("{cleared}\nFrom the laptop.\n")).unwrap();
    assert_eq!(undo(&mut content), None);
    assert_eq!(read(), format!("{before}\nFrom the laptop.\n"));
    assert!(content.package_rows()[0].checked);
    assert_eq!(splat::content::work::folders_walked(), walked);

    // The DM gives the task another label. The act and its Undo both stop.
    content.toggle_package(package, false);
    let name = content.package_rows()[0].name.clone();
    let mine = read().replace("- [ ] ", "- [ ] My ");
    fs::write(&file, &mine).unwrap();
    let why = choice_changed(
        &content
            .snapshot
            .as_ref()
            .unwrap()
            .catalogue
            .package_name(package),
    );
    assert_eq!(undo(&mut content), Some(why.clone()), "{name}");
    assert_eq!(content.acts.refusal(), Some(why.as_str()));
    assert!(content.acts.of(package).is_none());
    content.toggle_package(package, true);
    assert_eq!(content.acts.refusal(), Some(why.as_str()));
    assert_eq!(read(), mine);
    assert!(content.refresh_pending);
    // The page reads the file again, and the act keeps the label.
    let mut content = loaded_page(&active);
    content.toggle_package(package, true);
    assert_eq!(read(), mine.replace("- [ ] My ", "- [x] My "));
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
        let load = |content: &mut CampaignContent| {
            let (sender, receiver) = mpsc::channel();
            sender.send(load_snapshot(&active, &[], &[])).unwrap();
            content.pending = Some(receiver);
            content.take_load(&Campaigns::default());
        };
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

#[test]
fn choices_from_an_old_draft_wait_for_the_dm() {
    let (_temp, active, _, package) = one_package();
    let file = active.path.join("Campaign.md");
    let read = || fs::read_to_string(&file).unwrap();
    let before = read();
    let all = vec![PackageSelection::all(None, package)];
    let draft = |work: OldChoices| {
        let mut drafts = Drafts::new(Some(active.id));
        let editor = Editor::default();
        let (claim, _) = drafts.claim::<()>(&editor, Kind::PACKAGE_CHOICES);
        claim.update(&mut drafts, &work);
        drafts.restart();
        let mut content = loaded_page(&active);
        content.recover(&mut drafts);
        (drafts, content)
    };
    let (drafts, content) = draft((all.clone(), all.clone(), BTreeMap::new()));
    assert!(drafts.is_empty() && content.old_draft().is_none());

    let (mut drafts, mut content) = draft((all, Vec::new(), BTreeMap::new()));
    assert!(content.old_draft().is_some() && !drafts.is_empty());
    assert_eq!(read(), before);
    content.discard_old_draft();
    content.recover(&mut drafts);
    assert!(drafts.is_empty() && content.old_draft().is_none());
    let id = content.acts.of("old draft").unwrap().id;
    design::acts::undo(&mut content, |page| &mut page.acts, id);
    content.recover(&mut drafts);
    assert!(content.old_draft().is_some() && !drafts.is_empty());
    content.use_old_draft();
    content.recover(&mut drafts);
    assert_eq!(read(), before.replace("- [x]", "- [ ]"));
    assert!(drafts.is_empty() && content.old_draft().is_none());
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
