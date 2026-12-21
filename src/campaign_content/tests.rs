#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use super::*;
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
    assert_eq!(
        crate::hermetic::pick_folder_from(Some(temp.path())),
        Some(moved)
    );
    assert!(crate::hermetic::pick_folder().is_none());
}
#[cfg(test)]
use splat_content_ui::test_support::temp_campaign;
#[cfg(test)]
use splat_content_ui::test_support::with_document;

#[cfg(test)]
fn campaign(root: &std::path::Path) -> Campaign {
    let campaign = Campaign::local(uuid::Uuid::new_v4(), "Test campaign", root);
    with_document(campaign)
}
#[cfg(test)]
fn loaded_page(active: &Campaign) -> CampaignContent {
    let (repairs, snapshot) = load_snapshot(active, &[]);
    let snapshot = snapshot.unwrap();
    CampaignContent {
        active: Some(active.clone()),
        saved_selections: snapshot.document.choices.base().clone(),
        snapshot: Some(snapshot),
        repairs,
        ..Default::default()
    }
}
#[cfg(test)]
fn repair_key(content: &CampaignContent, path: &str) -> crate::design::text_draft::DraftKey {
    content
        .repairs
        .iter()
        .find(|row| row.path == path)
        .unwrap()
        .draft
        .key()
}
#[test]
fn recovered_choices_and_repairs_keep_their_own_files() {
    let (temp, active) = temp_campaign(campaign);
    let mut drafts = splat_content::recovery::Drafts::new(Some(active.id));
    fs::create_dir_all(temp.path().join("Notes")).unwrap();
    let broken = "---\nsplat_schema: 2\nsplat_id: [\n---\n";
    let first = "Notes/First.md";
    let second = "Notes/Second.md";
    for path in [first, second] {
        fs::write(temp.path().join(path), broken).unwrap();
    }
    let mut content = loaded_page(&active);
    let module = content.saved_selections[0].package.id.unwrap();
    content.toggle_package(active.id, module, false);
    let repair = crate::library::note_text("First", "rule", None);
    let stale = repair_key(&content, first);
    content.edit_repair(stale.draft(), &repair);
    content.edit_repair(repair_key(&content, second).draft(), "unfinished");
    content.discard_repair(stale);
    assert!(
        content.acts.of(first).is_none(),
        "an older Discard cannot drop new words"
    );
    content.recover(&mut drafts);
    drafts.finish();
    let first_pass = drafts.writer()().unwrap();
    drafts.saved();
    content.recover(&mut drafts);
    drafts.finish();
    assert_eq!(
        (drafts.changed(), drafts.writer()().unwrap()),
        (false, first_pass),
        "an idle package checkpoint keeps both drafts"
    );
    drafts.restart();
    let outside = crate::library::note_text("Outside", "rule", None);
    fs::write(temp.path().join(first), &outside).unwrap();
    let mut manifest = CampaignDocument::load(&active).unwrap();
    manifest
        .selections
        .push(PackageSelection::all(Some("Extra".into()), Uuid::new_v4()));
    manifest.save().unwrap();
    let mut reopened = loaded_page(&active);
    reopened.recover(&mut drafts);
    assert!(reopened.selections_changed());
    assert_eq!(
        reopened.save_bar().unwrap().waits.as_deref(),
        Some(recovery::CHANGED)
    );
    drafts.finish();
    reopened.recover(&mut drafts);
    drafts.finish();
    let row = reopened
        .repairs
        .iter_mut()
        .find(|r| r.path == first)
        .unwrap();
    assert_eq!(row.draft.as_str(), repair);
    assert!(!row.save(&active));
    assert_eq!(
        fs::read_to_string(temp.path().join(first)).unwrap(),
        outside
    );
    reopened.discard_repair(repair_key(&reopened, first));
    reopened.discard_choices();
    reopened.recover(&mut drafts);
    assert!(
        !reopened.selections_changed(),
        "an idle poll did not rearm the old draft"
    );
    drafts.restart();
    let mut again = loaded_page(&active);
    again.recover(&mut drafts);
    assert!(!again.selections_changed());
    assert_eq!(
        again
            .repairs
            .iter()
            .map(|row| (row.path.as_str(), row.draft.as_str()))
            .collect::<Vec<_>>(),
        [(second, "unfinished")]
    );
    again.discard_repair(repair_key(&again, second));
    again.recover(&mut drafts);
    assert!(drafts.is_empty());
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
    assert!(page.finish_check(Some(id)));
    assert!(page.refresh_pending);
    let held = page.hold_apply(id);
    held.vanish();
    assert!(!page.finish_check(Some(id)));
    assert!(matches!(page.reconcile.latest, LastCheck::Failed(_)));
}
