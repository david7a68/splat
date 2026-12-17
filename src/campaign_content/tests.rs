#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use super::*;
use splat::character::campaign_package::Move;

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
use splat_content_ui::test_support::with_document;

fn campaign(root: &std::path::Path) -> Campaign {
    let campaign = Campaign::local(uuid::Uuid::new_v4(), "Test campaign", root);
    with_document(campaign)
}

/// What `pick` reads from each kept result of `campaign`, newest first.
fn kinds_and<T>(
    content: &CampaignContent,
    campaign: Uuid,
    pick: impl Fn(&Payload) -> Option<T>,
) -> Vec<T> {
    content
        .results
        .newest_first(&campaign)
        .filter_map(|shown| pick(&shown.value().payload))
        .collect()
}

#[cfg(test)]
fn has(content: &CampaignContent, campaign: Uuid, kind: PageResult) -> bool {
    !kinds_and(content, campaign, |payload| {
        (payload.kind() == kind).then_some(())
    })
    .is_empty()
}

#[cfg(test)]
fn repair_discards(content: &CampaignContent, campaign: Uuid) -> Vec<String> {
    kinds_and(content, campaign, |payload| match payload {
        Payload::RepairDiscard { path, .. } => Some(path.clone()),
        _ => None,
    })
}

fn finished(content: &mut CampaignContent, checked: Checked) {
    let active = content.reconcile.campaign;
    finished_in(content, checked, active);
}

/// The check completes while `active` is the open campaign.
fn finished_in(content: &mut CampaignContent, checked: Checked, active: Option<Uuid>) {
    let tx = content.reconcile.begin(false);
    tx.send(checked).unwrap();
    content.finish_check(active);
}

#[test]
fn iter8_e_campaign_deleted_manifest_action_does_not_guess_a_filename() {
    for filename in ["Package.md", "Module.md"] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("campaign");
        fs::create_dir(&root).unwrap();
        let active = campaign(&root);
        let package = temp.path().join("package");
        fs::create_dir(&package).unwrap();
        fs::write(
            package.join("Package.md"),
            crate::library::note_text("Test", "package", Some("test")),
        )
        .unwrap();
        let module = crate::library::local_module(&package).unwrap();
        if filename == "Module.md" {
            fs::rename(module.path.join("Package.md"), module.path.join(filename)).unwrap();
        }
        let mut campaigns = Campaigns::at(temp.path().join("settings.json"));
        campaigns.register_module(module.clone()).unwrap();
        let mut empty = CampaignContent {
            active: Some(active.clone()),
            snapshot: Some(
                load_snapshot(&active, std::slice::from_ref(&module))
                    .1
                    .unwrap(),
            ),
            ..Default::default()
        };
        empty.select_package(module.id);
        let row = |page: &CampaignContent| {
            page.package_rows(&campaigns)
                .into_iter()
                .find(|row| row.id == module.id)
                .unwrap()
        };
        assert_eq!(empty.package_view().unwrap().count, 0);
        assert!(!row(&empty).checked);
        empty.toggle_package(active.id, module.id, true);
        assert!(row(&empty).checked);
        assert_eq!(row(&empty).detail, "Future additions included");
        empty.toggle_package(active.id, module.id, false);
        assert!(!row(&empty).checked);
        fs::remove_file(module.path.join(filename)).unwrap();
        let malformed = temp.path().join("unreadable");
        let bad = crate::library::create_module(&malformed, "Test", "malformed").unwrap();
        campaigns.register_module(bad.clone()).unwrap();
        fs::write(
            malformed.join("Package.md"),
            "---\nsplat_schema: 2\nsplat_id: [\n---\n",
        )
        .unwrap();
        let missing = module.id;
        let invalid = bad.id;
        let content = CampaignContent {
            snapshot: Some(load_snapshot(&active, &[module, bad]).1.unwrap()),
            ..Default::default()
        };
        // Round 26 FD1: the page's footer says the warnings; the package list's rows follow.
        let mut messages = design::outcome::Messages::new();
        let unavailable = content.package_warnings_of(&campaigns).unavailable;
        content.package_messages(&mut messages, &campaigns, &unavailable);
        let lines = messages.into_plain();
        let rows = content.package_rows(&campaigns);
        let mark = |id| rows.iter().find(|row| row.id == id).unwrap().mark;
        assert_eq!(
            mark(missing),
            Some((design::Tone::Warning, "Manifest deleted"))
        );
        assert_eq!(
            mark(invalid),
            Some((design::Tone::Error, "Manifest cannot be read"))
        );
        let rendered = lines
            .iter()
            .flat_map(|line| {
                std::iter::once(line.words.clone())
                    .chain(line.help.iter().cloned())
                    .chain(line.choices.iter().map(|choice| choice.words.clone()))
            })
            .chain(rows.iter().flat_map(|row| {
                [
                    row.name.clone(),
                    row.detail.clone(),
                    row.mark
                        .map(|(_, words)| words.to_owned())
                        .unwrap_or_default(),
                    row.note.clone().unwrap_or_default(),
                ]
            }))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(rendered.contains("Write the manifest again"), "{rendered}");
        assert!(
            rendered.contains("The package manifest was deleted."),
            "{rendered}"
        );
        assert!(!rendered.contains("Missing YAML frontmatter"), "{rendered}");
        for guess in [
            "Package.md was deleted",
            "Module.md was deleted",
            "Write Package.md again",
            "Write Module.md again",
        ] {
            assert!(!rendered.contains(guess), "{rendered}");
        }
    }
}

/// Wave 2 d (C) review: outside words that start with a path or a file name keep its
/// spelling (`Sentence::outside` makes a first letter a capital): checked words come first.
#[test]
fn outside_words_keep_a_path_s_spelling() {
    use design::outcome::Fault;
    let words = |fault: ContentFault<'_>| fault.cause().as_str().to_owned();
    // `ManifestWrite::undo`'s refusal, as a failed Undo puts it in the page's errors.
    let undo = undo_failed("package.md changed on disk. Reload before undoing.");
    assert_eq!(
        words(ContentFault::Error(&undo)),
        "Undo did not work: package.md changed on disk. Reload before undoing."
    );
    // A load error that starts with the note's path.
    assert_eq!(
        words(ContentFault::Error("notes/a.md: Missing YAML frontmatter")),
        "Problem: notes/a.md: Missing YAML frontmatter."
    );
    assert_eq!(
        words(ContentFault::Error("No such file (os error 2)")),
        "No such file (os error 2)."
    );
}

#[test]
fn package_counts_share_one_form() {
    assert_eq!(
        package_count(2065, 0, 2065, true),
        "All chosen · 2,065 entries"
    );
    assert_eq!(package_count(0, 0, 6, false), "None chosen · 6 entries");
    assert_eq!(package_count(5, 1, 6, false), "4 of 6 chosen · 1 required");
    assert_eq!(package_count(6, 1, 6, false), "5 of 6 chosen · 1 required");
    assert_eq!(package_count(3, 3, 6, false), "0 of 6 chosen · 3 required");
    assert_eq!(package_count(6, 0, 6, false), "6 of 6 chosen");
    assert_eq!(package_count(0, 0, 0, false), "None chosen");
    assert_eq!(package_count(0, 0, 0, true), "Future additions included");
}

#[test]
fn an_unclosed_list_names_and_marks_its_opening_line() {
    let text = "---\nsplat_schema: 2\nsplat_kind: [\n---\n";
    let (problem, line) = repair_problem("Notes/Broken.md", text);
    assert_eq!(line, Some(3));
    assert_eq!(
        problem.as_deref(),
        Some("Line 3 opens a list with [ that never closes.")
    );
    // Round 23 FA3: the save row asks Save's own question, the one World's repair asks. A
    // draft Save refuses names its cause; one Save writes has none.
    let active = campaign(std::path::Path::new("/nonexistent/splat-campaign"));
    let refusal = |draft: &str| Repair::new("Notes/Broken.md".into(), draft.into(), &active);
    assert_eq!(
        refusal(text).refusal.as_deref(),
        Some("Line 3 opens a list with [ that never closes.")
    );
    assert_eq!(refusal(text).error_line, Some(3));
    let rule = crate::library::note_text("Broken", "rule", None);
    assert_eq!(refusal(&rule).refusal, None);
    // A draft that parses but takes an identity settings own is still refused.
    let ownership = Some("Keep campaign ownership consistent with settings.".to_owned());
    let package = crate::library::note_text("Broken", "package", Some("broken"));
    assert_eq!(refusal(&package).refusal, ownership);
    let other = crate::library::note_text("Broken", "campaign", Some("broken"));
    assert_eq!(refusal(&other).refusal, ownership);
    let own = other.replace(
        &splat::content::Entry::parse("Campaign.md", &other)
            .unwrap()
            .id
            .to_string(),
        &active.id.to_string(),
    );
    assert_eq!(refusal(&own).refusal, None);
    // Round 23 review: the check runs when the draft changes, and the change ends this
    // repair's failed Save.
    let mut repair = refusal(&rule);
    repair.failure = Some("This file is read only.".into());
    let mut checks = 0;
    let _ = repair.draft.replace(package.clone());
    repair.draft_changed(&active, &mut checks);
    assert_eq!(
        (repair.refusal, repair.failure, checks),
        (ownership.clone(), None, 1)
    );
    // Round 24 SA1, FA1: Save asks again before it writes. A refusal found then (here the
    // note now belongs to another campaign) is Invalid with its cause, not `Not saved.`.
    let mut repair = refusal(&own);
    assert_eq!(repair.refusal, None);
    let elsewhere = Campaign {
        id: uuid::Uuid::new_v4(),
        ..active.clone()
    };
    assert!(!repair.save(&elsewhere));
    assert_eq!((repair.refusal, repair.failure), (ownership, None));
    // A write that fails on the disk is the failed Save, and only it.
    let mut repair = refusal(&rule);
    assert!(!repair.save(&active));
    assert_eq!(repair.refusal, None);
    assert!(repair.failure.is_some(), "{:?}", repair.failure);
}

#[test]
fn a_check_reaches_the_sidebar_and_the_review_list_and_changes_nothing() {
    let (temp, active) = temp_campaign(campaign);
    let campaigns = Campaigns::at(temp.path().join("settings.json"));
    let mut content = CampaignContent::default();
    content.set_check_owner(Some(active.id));
    assert_eq!(content.review_detail(), None);
    let proposal = |key: &str, blocked: Option<&str>| {
        Proposal::for_tests(
            key,
            "Witch Bolt",
            "spell",
            Move::ToPackage("Player's Handbook".into()),
            blocked,
        )
    };
    finished(
        &mut content,
        Checked::review(Ok(vec![
            proposal("a", None),
            proposal("b", Some("It has personal notes.")),
        ])),
    );
    assert_eq!(content.review_detail().as_deref(), Some("1 to review"));
    // T2 (#968): a route that cannot be checked while a note cannot be read is its own row,
    // with its reason and no box.
    finished(
        &mut content,
        Checked::review(Ok(vec![
            Proposal::for_tests(
                "c",
                "Wand",
                "item",
                Move::Unknown,
                Some("Wand.md cannot be read, so Splat cannot tell whether it uses this."),
            ),
            Proposal::for_tests("d", "Hearth Rules", "rule_group", Move::Forget, None),
        ])),
    );
    let Some(view::Review::List { rows, .. }) = content.review() else {
        panic!("the review lists the row");
    };
    // #1096: the kind in the DM's words (the one table of kinds), not the file's code word.
    assert_eq!(
        rows.rows
            .iter()
            .map(|row| row.words.as_str())
            .find(|words| words.starts_with("Hearth Rules")),
        Some("Hearth Rules (rule group): remove; no current entry uses it")
    );
    assert_eq!(
        (
            rows.rows[1].words.as_str(),
            rows.rows[1].blocked.as_deref(),
            rows.rows[1].chosen
        ),
        (
            "Wand (item): cannot be checked",
            Some("Wand.md cannot be read, so Splat cannot tell whether it uses this."),
            false
        )
    );
    finished(
        &mut content,
        Checked::review(Ok(vec![
            proposal("a", None),
            proposal("b", Some("It has personal notes.")),
        ])),
    );
    assert!(!content.refresh_pending);
    // Reading the page starts nothing. Only the DM's click applies a change.
    let _ = content.issues(&active);
    let _ = content.package_rows(&campaigns);
    let _ = content.footer_lines(&campaigns, &active);
    assert!(content.reconcile.pending.is_none());

    let mut drafts = splat_content::recovery::Drafts::new(Some(active.id));
    let Some(view::Review::List { rows: current, .. }) = content.review() else {
        panic!("the new check is ready");
    };
    content.select_changes(&rows, false);
    content.toggle_change(&rows, 0);
    content.toggle_change(&current, 1);
    assert!(
        content.reconcile.declined.is_empty(),
        "only current, available rows can change"
    );
    content.toggle_change(&current, 0);
    content.select_changes(&current, true);
    finished(&mut content, Checked::review(Err("Check failed".into())));
    assert!(content.review().is_none() && content.review_detail().is_none());
    content.recover(&mut drafts);
    drafts.restart();
    let mut reopened = CampaignContent::default();
    reopened.set_check_owner(Some(Uuid::new_v4()));
    reopened.recover(&mut drafts);
    assert!(reopened.reconcile.declined.is_empty());
    reopened.set_check_owner(Some(active.id));
    reopened.recover(&mut drafts);
    finished(
        &mut reopened,
        Checked::review(Ok(vec![proposal("b", None), proposal("a", None)])),
    );
    let Some(view::Review::List { rows, .. }) = reopened.review() else {
        panic!("the check is ready");
    };
    assert!(rows.rows[0].chosen && !rows.rows[1].chosen);
    reopened.toggle_change(&rows, 1);
    reopened.recover(&mut drafts);
    assert!(drafts.is_empty());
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
        repair_discards(&content, active.id).is_empty(),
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
        reopened.save_bar().unwrap().repair.as_deref(),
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

/// #973: a broken note blocks only what it can affect. A note that fails a check after its fields
/// read is known: one that names nothing leaves Save selections open, and one that requires an
/// entry keeps that entry, and only it, chosen, needed by its name and file. A file of which
/// nothing is known (properties that do not parse, bytes that are not text) may need anything: it
/// locks Save, and no write of the choices (Save, Ctrl+S, Remove from this campaign) drops one.
#[test]
fn a_broken_note_blocks_only_what_it_requires() {
    let (temp, active) = temp_campaign(campaign);
    // Registration fills in campaign metadata. Finish it before taking any file baseline.
    let mut campaigns = Campaigns::at(temp.path().join("settings.json"));
    campaigns.open_for_test(&active);
    fs::create_dir_all(temp.path().join("Notes")).unwrap();
    let page = || {
        let mut content = loaded_page(&active);
        // The DM unticks every package.
        let snapshot = content.snapshot.as_mut().unwrap();
        snapshot.document.replace(&snapshot.catalogue, Vec::new());
        content
    };
    let load = || {
        let mut content = page();
        let bar = content.save_bar().expect("a save row");
        let required = content.snapshot.as_ref().unwrap().closure.required.clone();
        (content.repairs.len(), bar, required)
    };
    let note = |name: &str, fields: &str| {
        format!(
            "---\nsplat_schema: 2\nsplat_id: {}\nsplat_name: {name}\nsplat_kind: world\nsplat_type: place\nsplat_stats: 3\n{fields}---\n",
            Uuid::new_v4()
        )
    };
    // A built-in entry that requires nothing itself.
    let catalogue = Catalogue::load(&[], None).unwrap();
    let needed = catalogue.modules[0]
        .entries
        .iter()
        .copied()
        .find(|id| {
            catalogue.selectable(*id)
                && splat::content::required_references(&catalogue.entries[id].entry)
                    .or_stop()
                    .is_ok_and(|references| references.is_empty())
        })
        .expect("a built-in entry");

    fs::write(temp.path().join("Notes/Plain.md"), note("Plain", "")).unwrap();
    let (repairs, bar, required) = load();
    assert_eq!(repairs, 1, "the broken note is in repair");
    assert!(bar.changed && bar.repair.is_none(), "Save stays open");
    assert!(required.is_empty(), "{required:?}");

    fs::write(
        temp.path().join("Notes/Tower.md"),
        note("Old Tower", &format!("splat_needs:\n  id: {needed}\n")),
    )
    .unwrap();
    let (repairs, bar, required) = load();
    assert_eq!(repairs, 2);
    assert!(bar.repair.is_none(), "Save stays open");
    assert_eq!(
        required.into_iter().collect::<Vec<_>>(),
        [(
            needed,
            ["Old Tower (Notes/Tower.md)".to_owned()]
                .into_iter()
                .collect()
        )],
        "only what the broken note requires stays chosen, by its name and file"
    );

    let mut editing = page();
    editing.save_bar().unwrap();
    let module = catalogue.entries[&needed].owner;
    editing.toggle_entry(module, needed, true);
    assert!(
        !editing
            .snapshot
            .as_ref()
            .unwrap()
            .closure
            .direct
            .contains(&needed),
        "a broken file keeps its required entry locked"
    );

    // Bytes that are not text: no repair editor can open it, and it still locks Save.
    let bad = temp.path().join("Notes/Bad.md");
    fs::write(&bad, [0xff, 0xfe, 0x00]).unwrap();
    let (repairs, bar, _) = load();
    assert_eq!(repairs, 2, "no editor for bytes that are not text");
    assert_eq!(
        bar.repair.as_deref(),
        Some("Fix Notes/Bad.md first."),
        "a file that is not text locks Save"
    );
    fs::remove_file(&bad).unwrap();

    // A saved, unavailable package lets Remove reach the writer on a clean page.
    let mut saved = CampaignDocument::load(&active).unwrap();
    let gone = PackageSelection::all(Some("Gone".into()), Uuid::new_v4());
    saved.selections.push(gone.clone());
    saved.save().unwrap();
    let manifest = temp.path().join("Campaign.md");
    let before = fs::read(&manifest).unwrap();
    let pending_page = || {
        let mut content = loaded_page(&active);
        let snapshot = content.snapshot.as_mut().unwrap();
        snapshot
            .document
            .replace(&snapshot.catalogue, vec![gone.clone()]);
        content
    };
    let remove = |content: &mut CampaignContent, reason: &str| {
        let snapshot = content.snapshot.as_ref().unwrap();
        let choices = snapshot.document.ordered();
        let index = choices.iter().position(|s| s == &gone).unwrap();
        content.package_press(
            &StateContext::new(),
            &campaigns,
            ContentPress::Remove(index),
        );
        assert_eq!(
            content.failure_words(),
            Some(reason),
            "Remove says why it waits"
        );
        let document = &content.snapshot.as_ref().unwrap().document;
        assert_eq!(
            document.selections, saved.selections,
            "a refused removal restores the saved selection"
        );
        assert_eq!(document.ordered(), choices, "Remove keeps the draft");
    };
    let wait = "Save or discard package selections first.";

    fs::write(
        temp.path().join("Notes/Broken.md"),
        "---\nsplat_schema: 2\nsplat_id: [\n---\n",
    )
    .unwrap();
    let (repairs, bar, _) = load();
    assert_eq!(repairs, 3);
    assert_eq!(bar.repair.as_deref(), Some("Fix Notes/Broken.md first."));
    // Save (as Ctrl+S) and Remove both leave pending choices alone.
    let mut content = pending_page();
    content.save_now();
    remove(&mut content, wait);
    remove(&mut loaded_page(&active), "Fix Notes/Broken.md first.");
    assert_eq!(
        fs::read(&manifest).unwrap(),
        before,
        "no write of the choices drops one while a file of unknown content stands"
    );

    // A fresh read after a successful repair must retain other pending work,
    // including the original bytes of a repair another program is editing.
    let mut pending = page();
    pending.edit_repair(
        repair_key(&pending, "Notes/Plain.md").draft(),
        "draft in another editor",
    );
    let corrected = crate::library::note_text("Broken", "rule", None);
    let stale = repair_key(&pending, "Notes/Broken.md");
    pending.edit_repair(stale.draft(), &corrected);
    pending.save_repair(&StateContext::new(), &campaigns, stale);
    assert!(!pending.loading(), "an older Save cannot write new words");
    pending.save_repair(
        &StateContext::new(),
        &campaigns,
        repair_key(&pending, "Notes/Broken.md"),
    );
    assert_eq!(
        fs::read_to_string(temp.path().join("Notes/Broken.md")).unwrap(),
        corrected
    );
    pending.wait_for_packages();
    pending.take_load(&campaigns, &active);
    assert!(!pending.loading());
    assert!(
        !pending
            .repairs
            .iter()
            .any(|repair| repair.path == "Notes/Broken.md")
    );
    assert!(
        pending
            .repairs
            .iter()
            .any(|repair| repair.path == "Notes/Plain.md"
                && repair.draft.as_str() == "draft in another editor")
    );
    let bar = pending.save_bar().unwrap();
    assert!(
        bar.changed && bar.repair.is_none(),
        "the fresh dependency check unlocks Save"
    );
    assert_eq!(
        fs::read(&manifest).unwrap(),
        before,
        "the pending choices have not been written"
    );

    // #1085: a note that parses, whose requirements Splat cannot read, may need any package.
    // It changes outside Splat after the page loaded: Save and Remove ask the files at the
    // write, and neither drops a choice.
    fs::remove_file(temp.path().join("Notes/Broken.md")).unwrap();
    let mut content = pending_page();
    assert!(content.save_bar().unwrap().repair.is_none(), "Save is open");
    let mut clean = loaded_page(&active);
    // A note that parses: only its `splat_requires` is unread (`Requirements::Unknown`).
    fs::write(
        temp.path().join("Notes/Ledger.md"),
        note("Ledger", "splat_requires: [srd:items/rope, 12]\n").replace("splat_stats: 3\n", ""),
    )
    .unwrap();
    let ledger = splat::content::read_folder(temp.path()).unwrap();
    assert!(
        ledger.unknown().next().is_none()
            && matches!(
                splat::content::required_references(ledger.note("Notes/Ledger.md").unwrap()),
                splat::content::Requirements::Unknown(_)
            ),
        "Ledger parses, and its requirements are unknown"
    );
    content.save_now();
    assert_eq!(content.failure_words(), Some("Fix Notes/Ledger.md first."));
    remove(&mut content, wait);
    remove(&mut clean, "Fix Notes/Ledger.md first.");
    assert_eq!(
        fs::read(&manifest).unwrap(),
        before,
        "no write of the choices drops one while a note's requirements are unknown"
    );
    let (_, bar, _) = load();
    assert_eq!(bar.repair.as_deref(), Some("Fix Notes/Ledger.md first."));

    // Link and folder writes the same file as Packages. The next Save keeps
    // that folder, the pending choices and an unrelated repair.
    fs::remove_file(temp.path().join("Notes/Ledger.md")).unwrap();
    let folder = splat::content::formats::patch_model(
        std::str::from_utf8(&before).unwrap(),
        &[("splat_group_folder", Some("New groups".into()))],
    )
    .unwrap();
    fs::write(&manifest, folder).unwrap();
    pending.refresh_destination(temp.path());
    let ctx = StateContext::new();
    pending.prepare(&ctx, &campaigns, None);
    pending.wait_for_packages();
    pending.prepare(&ctx, &campaigns, None);
    assert!(pending.selections_changed());
    pending.save_now();
    let saved = CampaignDocument::load(&active).unwrap();
    assert!(saved.text.contains("New groups"));
    assert!(
        saved.selections.is_empty(),
        "folder changes must not invalidate pending choices"
    );
    assert!(
        pending
            .repairs
            .iter()
            .any(|r| r.draft.as_str() == "draft in another editor")
    );
}

#[test]
fn closure_follows_a_selection_change() {
    let (_temp, active) = temp_campaign(campaign);
    let catalogue = Catalogue::load(&[], None).unwrap();
    let document = CampaignDocument::load(&active).unwrap();
    let mut content = CampaignContent {
        active: Some(active.clone()),
        snapshot: Some(Snapshot::new(document, catalogue)),
        ..Default::default()
    };
    // The page's save row reads the closure again when the selections changed (`save_bar`).
    let frame = |content: &mut CampaignContent| {
        let _ = content.save_bar();
    };
    let before = view::CATALOGUE_READ.get();
    frame(&mut content);
    assert_eq!(
        view::CATALOGUE_READ.get(),
        before,
        "the same selections keep the closure"
    );
    let direct =
        |content: &CampaignContent| content.snapshot.as_ref().unwrap().closure.direct.len();
    assert!(
        direct(&content) > 0,
        "a new campaign uses the built-in package"
    );
    let snapshot = content.snapshot.as_mut().unwrap();
    snapshot.document.replace(&snapshot.catalogue, Vec::new());
    frame(&mut content);
    assert_eq!(direct(&content), 0);

    // Issue #979: "Filter entries…" reads the names its words can be in, not every entry of the
    // package. The same package at 1,000 and at 100,000 entries (the Library's design size)
    // reads the same names for each search, and finds what reading every name finds.
    let catalogue = &content.snapshot.as_ref().unwrap().catalogue;
    let package = catalogue.modules[0].id;
    let model = catalogue.modules[0]
        .entries
        .iter()
        .find(|id| catalogue.selectable(**id) && matches!(splat::content::required_references(&catalogue.entries[id].entry), splat::content::Requirements::Known(refs) if refs.is_empty()))
        .map(|id| catalogue.entries[id].clone())
        .expect("an entry to copy");
    let names_read = || view::NAMES_READ.get();
    let tested = || splat_content::matching::NAMES_TESTED.replace(0);
    let mut counts = Vec::new();
    for size in [1_000_u128, 100_000] {
        let Snapshot {
            document,
            mut catalogue,
            ..
        } = content.snapshot.take().unwrap();
        let edited = Arc::make_mut(&mut catalogue);
        // Each entry has its own id, key, name and file, as in a converted book.
        let named = ["Smugglers Den", "Old Mill", "Mill Pond"]
            .into_iter()
            .map(str::to_owned)
            .chain((0..size).map(|at| format!("Grey Stone Marker {at}")));
        let mut ids = Vec::new();
        for (at, name) in named.enumerate() {
            let id = Uuid::from_u128((1 << 100) + at as u128);
            let mut entry = model.clone();
            entry.entry.id = id;
            entry.entry.key = Some(format!("entry-{at}"));
            entry.entry.path = format!("Entries/Entry {at}.md");
            entry.entry.name = name;
            edited.entries.insert(id, entry);
            ids.push(id);
        }
        let require = |entry: &mut crate::content_workspace::IndexedEntry, targets: &[Uuid]| {
            entry.entry.fields.insert(
                "splat_requires".into(),
                serde_yaml_ng::to_value(
                    targets
                        .iter()
                        .copied()
                        .map(EntryRef::id)
                        .collect::<Vec<_>>(),
                )
                .unwrap(),
            );
        };
        for (at, targets) in [
            (4, vec![ids[5]]),
            (6, vec![ids[7]]),
            (7, vec![ids[6]]),
            (8, vec![ids[9], ids[10]]),
            (9, vec![ids[11]]),
            (10, vec![ids[11]]),
        ] {
            require(edited.entries.get_mut(&ids[at]).unwrap(), &targets);
        }
        require(
            edited.entries.get_mut(&ids[size as usize - 1]).unwrap(),
            &ids[..size as usize - 1],
        );
        edited.modules[0].entries = ids;
        // A reload: the snapshot, and its index of each package, made once in the load.
        content.snapshot = Some(Snapshot::new(document.into_inner(), catalogue));
        content.module = Some(package);
        let independent = Uuid::from_u128(1 << 100);
        let reads = view::CATALOGUE_READ.get();
        for checked in [true, false] {
            content.toggle_entry(package, independent, checked);
            frame(&mut content);
            assert_eq!(
                (
                    direct(&content),
                    content.entry_row(independent).unwrap().checked
                ),
                (usize::from(checked), checked)
            );
        }
        assert_eq!(
            view::CATALOGUE_READ.get() - reads,
            2,
            "one visit per independent choice at {size}"
        );
        // The same edit with another 99,999 choices already on disk.
        use crate::content_workspace::reference_work;
        let catalogue = content.snapshot.as_ref().unwrap().catalogue.clone();
        let ids = &catalogue.modules[0].entries;
        let mut saved = CampaignDocument::load(&active).unwrap();
        let mut entries = ids[..size as usize - 1]
            .iter()
            .copied()
            .map(EntryRef::id)
            .collect::<Vec<_>>();
        entries.push(EntryRef::id(Uuid::from_u128(0xdead)));
        saved.selections = vec![PackageSelection {
            name: Some("Book".into()),
            package: EntryRef::id(package),
            selection: Selection::Selected { entries },
        }];
        let mut drafts = splat_content::recovery::Drafts::new(Some(active.id));
        let snapshot = Snapshot::new(saved, catalogue.clone());
        let mut page = CampaignContent {
            active: Some(active.clone()),
            saved_selections: snapshot.document.choices.base().clone(),
            snapshot: Some(snapshot),
            ..Default::default()
        };
        let mut tick = |page: &mut CampaignContent, at: usize, checked: bool, limit: usize| {
            reference_work::take();
            let before = view::CATALOGUE_READ.get();
            page.toggle_entry(package, ids[at], checked);
            frame(page);
            page.recover(&mut drafts);
            drafts.finish();
            let work = reference_work::take();
            let visits = view::CATALOGUE_READ.get() - before;
            eprintln!(
                "size {size} tick {at} {checked}: resolved, copied, compared, encoded {work:?}, graph rows {visits}"
            );
            assert_eq!(
                work, [0; 4],
                "a tick and checkpoint visit no other references"
            );
            assert!(
                (1..=limit).contains(&visits),
                "work follows affected graph rows: {visits} vs {limit}"
            );
            let snapshot = page.snapshot.as_ref().unwrap();
            let choices = snapshot.document.ordered();
            let full = catalogue.closure(&choices, active.id);
            let counts = Counted::new(&catalogue, &full);
            assert!(
                snapshot.closure.direct == full.direct
                    && snapshot.closure.required == full.required
                    && snapshot.closure.users == full.users
                    && snapshot.closure.errors == full.errors
                    && snapshot.counted.chosen == counts.chosen,
                "incremental choices differ from full closure at {at}"
            );
            if at == 0 && !checked {
                let writer = drafts.writer();
                let encoded = std::thread::spawn(move || {
                    reference_work::take();
                    let _ = writer().unwrap();
                    reference_work::take()[3]
                })
                .join()
                .unwrap();
                let _ = drafts.writer()().unwrap();
                assert_eq!(
                    (encoded, reference_work::take()[3]),
                    (2 * size as usize + 1, 0),
                    "the writer encodes one revision once"
                );
            }
            if checked && at < size as usize - 1 {
                assert!(
                    !page.selections_changed()
                        && drafts.is_empty()
                        && choices == *page.saved_selections,
                    "reticking restores the saved order and clears the draft"
                );
            }
        };
        for at in [
            0,
            size as usize / 2,
            size as usize - 2,
            4,
            8,
            12,
            13,
            14,
            15,
        ] {
            let limit = if at == 8 { 4 } else { 2 };
            tick(&mut page, at, false, limit);
            tick(&mut page, at, true, limit);
        }
        // A root needing every entry affects the whole book when it changes.
        tick(&mut page, size as usize - 1, true, ids.len());
        tick(&mut page, size as usize - 1, false, ids.len());
        tick(&mut page, 6, false, 2);
        tick(&mut page, 7, false, 2);
        for at in [4, 6, 8] {
            content.toggle_entry(package, ids[at], true);
            frame(&mut content);
            let snapshot = content.snapshot.as_ref().unwrap();
            let full = catalogue.closure(&snapshot.document.ordered(), active.id);
            assert_eq!(
                snapshot.closure.required, full.required,
                "live pair, cycle and diamond at {at}"
            );
            content.toggle_entry(package, ids[at], false);
            frame(&mut content);
            assert!(
                content
                    .snapshot
                    .as_ref()
                    .unwrap()
                    .closure
                    .required
                    .is_empty(),
                "the last root releases its dependencies at {at}"
            );
        }
        drop(page);
        drop(catalogue);
        // Every entry of the package is needed by the campaign's entries: "Find a needed entry"
        // reads the needed names' index, made with the closure (`Snapshot::close`).
        let snapshot = content.snapshot.as_mut().unwrap();
        let mut closure = std::mem::take(&mut snapshot.closure);
        for id in &snapshot.catalogue.modules[0].entries {
            closure
                .required
                .insert(*id, ["Harbour Watch".to_owned()].into());
        }
        tested();
        snapshot.close(closure);
        assert_eq!(
            tested(),
            size as usize + 3,
            "the needed names are read once, with the closure"
        );
        let reads = view::CATALOGUE_READ.get();
        for _ in 0..3 {
            let _ = content.save_bar();
            assert_eq!(content.package_view().unwrap().count, size as usize + 3);
            assert_eq!(
                content.context(),
                design::count(
                    size as usize + 3,
                    "package entry available",
                    "package entries available"
                )
            );
        }
        assert_eq!(
            view::CATALOGUE_READ.get(),
            reads,
            "the two headers use the kept counts"
        );
        let mut row = Vec::new();
        for words in ["mill", "MILL P", "smugglers d", "stone", "ill", "Mile"] {
            content.set_search(words);
            let found = content.needed_found();
            let read = tested();
            let _ = content.needed_found();
            assert_eq!(tested(), 0, "{words:?}: a frame keeps the needed matches");
            let names: Vec<String> = (0..found.len())
                .map(|at| content.needed_row(&found, at).unwrap().name)
                .collect();
            let snapshot = content.snapshot.as_ref().unwrap();
            let mut every: Vec<&str> = snapshot
                .closure
                .required
                .keys()
                .map(|id| snapshot.catalogue.entries[id].entry.name.as_str())
                .filter(|name| name.to_lowercase().contains(&words.to_lowercase()))
                .collect();
            every.sort_by_key(|name| name.to_lowercase());
            assert_eq!(names, every, "{words:?} finds what every needed name finds");
            if words != "stone" {
                row.push((words, read, names.len()));
                assert!(read <= 2, "{words:?} reads its needed matches only: {read}");
            }
        }
        for words in ["mill", "MILL P", "smugglers d", "stone", "ill", "Mile"] {
            content.set_search(words);
            let before = names_read();
            let found = content.entry_ids();
            let read = names_read() - before;
            let snapshot = content.snapshot.as_ref().unwrap();
            let names: Vec<&str> = found
                .iter()
                .map(|id| snapshot.catalogue.entries[id].entry.name.as_str())
                .collect();
            let mut every: Vec<&str> = snapshot.catalogue.modules[0]
                .entries
                .iter()
                .map(|id| snapshot.catalogue.entries[id].entry.name.as_str())
                .filter(|name| name.to_lowercase().contains(&words.to_lowercase()))
                .collect();
            every.sort_by_key(|name| name.to_lowercase());
            assert_eq!(names, every, "{words:?} finds what every name finds");
            if words != "stone" {
                row.push((words, read, names.len()));
                assert!(read <= 2, "{words:?} reads its matches only: {read}");
            }
        }
        counts.push(row);
    }
    assert_eq!(
        counts[0], counts[1],
        "the reads do not grow with the package"
    );
}

#[test]
fn undo_discard_stays_in_its_campaign() {
    let temp = tempfile::tempdir().unwrap();
    let (first, second) = (
        campaign(&temp.path().join("a")),
        campaign(&temp.path().join("b")),
    );
    let campaigns = Campaigns::at(temp.path().join("settings.json"));
    let ctx = StateContext::new();
    let mut content = CampaignContent {
        active: Some(first.clone()),
        ..Default::default()
    };
    let broken = "---\nsplat_id: [\n---\n";
    fs::create_dir_all(&first.path).unwrap();
    fs::write(first.path.join("note.md"), broken).unwrap();
    content
        .repairs
        .push(Repair::new("note.md".into(), broken.into(), &first));
    let repair_discard = |stamp, path: &str, text: &str| Payload::RepairDiscard {
        baseline: broken.into(),
        stamp,
        path: path.into(),
        text: text.into(),
    };
    new_result!(
        content,
        Payload::Discarded {
            file: first.path.join("Campaign.md"),
            selections: Vec::new(),
            baseline: None,
            conflicting_choices: None,
        }
    );
    // Wave 2 d (C): each discard is a kept result with its own Undo, in the store's order.
    // Round 26: two repairs' discards, each with its own Undo. A (note.md), then B
    // (other.md); Undo of A in the real footer restores A only: B's result and its Undo stay.
    new_result!(content, repair_discard(0, "note.md", "words"));
    new_result!(content, repair_discard(1, "other.md", "more"));
    {
        // The page's footer as the GPUI page builds it, and a press of an Undo in it.
        let undo_of = |content: &CampaignContent, label: &str| {
            content
                .footer_lines(&campaigns, &first)
                .iter()
                .find(|line| line.undo.as_ref().is_some_and(|undo| undo.label == label))
                .and_then(|line| line.press_undo())
        };
        assert!(undo_of(&content, "Undo discard of other.md").is_some());
        let press = undo_of(&content, "Undo discard of note.md").expect("A's Undo");
        splat_content_ui::file_batch::fail_read(Some(&first.path.join("note.md")));
        content.footer_press(&ctx, &campaigns, &first, press);
        splat_content_ui::file_batch::fail_read(None);
        assert!(
            content
                .answer
                .as_ref()
                .is_some_and(|answer| answer.words.contains("note.md"))
                && undo_of(&content, "Undo discard of note.md").is_some(),
            "an unreadable repair names the note and keeps Undo"
        );
        let press = undo_of(&content, "Undo discard of note.md").unwrap();
        content.footer_press(&ctx, &campaigns, &first, press);
        assert_eq!(
            repair_discards(&content, first.id),
            ["other.md"],
            "Undo of A ends A only"
        );
        assert!(
            undo_of(&content, "Undo discard of note.md").is_none()
                && undo_of(&content, "Undo discard of other.md").is_some(),
            "B keeps its result and its Undo"
        );
    }
    new_result!(content, repair_discard(2, "note.md", "words"));
    content.reload(&ctx, &campaigns, first.clone());
    assert!(
        has(&content, first.id, PageResult::Discarded),
        "a refresh keeps it"
    );
    assert_eq!(
        repair_discards(&content, first.id).len(),
        2,
        "a refresh keeps both"
    );
    content.reload(&ctx, &campaigns, second);
    assert!(!has(&content, first.id, PageResult::Discarded));
    assert!(repair_discards(&content, first.id).is_empty());

    // Round 23 FA8: the discard belongs to Campaign.md as it was read. The same file keeps
    // it; a changed or missing file ends it.
    let folder = temp.path().join("c");
    fs::create_dir(&folder).unwrap();
    let active = campaign(&folder);
    let document = CampaignDocument::load(&active).unwrap();
    content.active = Some(active.clone());
    let discarded = || Payload::Discarded {
        file: active.path.join(&document.path),
        selections: Vec::new(),
        baseline: document.baseline.clone(),
        conflicting_choices: None,
    };
    new_result!(content, discarded());
    content
        .forget_discard_of_changed_file(active.id, Ok(&CampaignDocument::load(&active).unwrap()));
    assert!(
        has(&content, active.id, PageResult::Discarded),
        "the same file keeps it"
    );
    let file = active.path.join(&document.path);
    splat_content_ui::file_batch::fail_read(Some(&file));
    content.forget_discard_of_changed_file(active.id, Err(&"Read failed".into()));
    splat_content_ui::file_batch::fail_read(None);
    assert!(
        has(&content, active.id, PageResult::Discarded),
        "an unreadable manifest keeps discarded choices"
    );
    fs::write(
        &file,
        format!("{}\nA later note.\n", fs::read_to_string(&file).unwrap()),
    )
    .unwrap();
    content
        .forget_discard_of_changed_file(active.id, Ok(&CampaignDocument::load(&active).unwrap()));
    assert!(
        !has(&content, active.id, PageResult::Discarded),
        "a changed file ends it"
    );
    new_result!(content, discarded());
    fs::remove_file(&file).unwrap();
    let missing = CampaignDocument::load(&active).map(|_| ()).unwrap_err();
    content.forget_discard_of_changed_file(active.id, Err(&missing));
    assert!(
        !has(&content, active.id, PageResult::Discarded),
        "a missing file ends it"
    );
}
/// Wave 2 d (C) review: each recovery's Undo owns its own folder and registration. A finds
/// P and Q; B finds P again; back in A, A's P result is gone (its Undo would put back the
/// registration B's replaced), A's Q line names A's folder and its Undo acts on A's data, and
/// B keeps its result.
#[test]
fn a_recovery_undo_keeps_its_own_campaign_and_folder() {
    use crate::content_workspace::PackageSelection;
    use design::outcome::plain::{ChoiceForm, PlainLine};
    struct Page {
        content: CampaignContent,
        campaigns: Campaigns,
        /// The Campaign page is not drawn (another page is open); its `tick` still runs.
        hidden: bool,
        /// How often the app read Lookup and Encounters again for the page's written choices
        /// (`choices_written`, taken by `Splat::route`).
        refreshed: usize,
        ctx: StateContext,
    }
    impl Page {
        /// One frame as the GPUI app runs it: `tick` on any page, the Packages tab's reads
        /// while it is shown, then the app's own steps after the page (`lib.rs`).
        fn frame(&mut self) {
            self.content.tick(&self.ctx, &self.campaigns);
            if !self.hidden {
                let _ = self.content.prepare(&self.ctx, &self.campaigns, None);
                let _ = self.content.save_bar();
            }
            let _ = self.content.apply_package_change(&mut self.campaigns);
            if std::mem::take(&mut self.content.choices_written) {
                self.refreshed += 1;
            }
        }
        /// The page's footer, in its order.
        fn lines(&self) -> Vec<PlainLine<ContentPress>> {
            let active = self.campaigns.active_campaign().unwrap();
            self.content.footer_lines(&self.campaigns, &active)
        }
        /// Where the first line whose words contain `words` stands in the footer.
        fn message(&self, words: &str) -> Option<usize> {
            self.lines()
                .iter()
                .position(|line| line.words.contains(words))
        }
        /// Where the line with the Undo `label` stands.
        fn undo(&self, label: &str) -> Option<usize> {
            self.lines()
                .iter()
                .position(|line| line.undo.as_ref().is_some_and(|undo| undo.label == label))
        }
        fn press(&mut self, press: design::outcome::Press<ContentPress>) {
            let active = self.campaigns.active_campaign().unwrap();
            self.content
                .footer_press(&self.ctx, &self.campaigns, &active, press);
        }
        fn press_undo(&mut self, label: &str) {
            let at = self.undo(label).unwrap_or_else(|| panic!("no {label}"));
            let press = self.lines()[at].press_undo().expect("the Undo is open");
            self.press(press);
        }
        /// The first line's choice `words` (Watch's `Find the folder…`: the list's order).
        fn press_choice(&mut self, words: &str) {
            let press = self
                .lines()
                .iter()
                .find_map(|line| {
                    let at = line
                        .choices
                        .iter()
                        .position(|choice| choice.words == words)?;
                    line.press_choice(at)
                })
                .unwrap_or_else(|| panic!("no choice {words}"));
            self.press(press);
        }
        /// Waits on the loader itself, not on the clock: its answer (or its end) is received
        /// here and handed back for the page to take in its next frame.
        fn settle(&mut self) {
            for _ in 0..50 {
                self.frame();
                self.frame();
                if let Some(rx) = self.content.pending.take() {
                    let (tx, again) = mpsc::channel();
                    if let Ok(loaded) = rx.recv() {
                        tx.send(loaded).unwrap();
                    }
                    self.content.pending = Some(again);
                } else if !self.content.refresh_pending {
                    self.frame();
                    return;
                }
            }
            panic!("the page did not load");
        }
        fn answer(&self) -> Option<String> {
            self.content
                .answer
                .as_ref()
                .map(|answer| answer.words.clone())
        }
    }
    crate::hermetic::closed::clear_next_folder();
    let temp = tempfile::tempdir().unwrap();
    let packages = temp.path().join("packages");
    let package = |folder: &str, name: &str| {
        let path = packages.join(folder);
        fs::create_dir_all(&path).unwrap();
        fs::write(
            path.join("Package.md"),
            crate::library::note_text(name, "package", Some(&name.to_lowercase())),
        )
        .unwrap();
        crate::library::local_module(&path).unwrap()
    };
    let (watch, toll) = (package("watch", "Watch"), package("toll", "Toll"));
    let mut campaigns = Campaigns::at(temp.path().join("settings.json"));
    campaigns.register_module(watch.clone()).unwrap();
    campaigns.register_module(toll.clone()).unwrap();
    let open = |folder: &str| {
        let root = temp.path().join(folder);
        fs::create_dir(&root).unwrap();
        let active = campaign(&root);
        let mut document = CampaignDocument::load(&active).unwrap();
        for module in [&watch, &toll] {
            document
                .selections
                .push(PackageSelection::all(Some(module.name.clone()), module.id));
        }
        document.save().unwrap();
        active
    };
    let (first, second) = (open("a"), open("b"));
    campaigns.open_for_test(&second);
    campaigns.open_for_test(&first);
    let mut page = Page {
        content: CampaignContent::default(),
        campaigns,
        hidden: false,
        refreshed: 0,
        ctx: StateContext::new(),
    };
    let moved = |page: &mut Page, from: &str, to: &str| {
        fs::rename(packages.join(from), packages.join(to)).unwrap();
        page.content.refresh_destination(&packages.join(to));
        page.settle();
    };
    let pick = |page: &mut Page, folder: &str| {
        crate::hermetic::closed::next_folder(packages.join(folder));
        page.press_choice("Find the folder…");
        page.settle();
    };
    let registered = |page: &Page, id: Uuid| {
        page.campaigns
            .modules()
            .iter()
            .find(|module| module.id == id)
            .map(|module| module.path.clone())
    };
    page.settle();
    // Ruling R21 (G45): the repairs, then the links, then `Remove from this campaign` last, in
    // the lose form (the kit draws it `L` after the others).
    moved(&mut page, "watch", "watch-moved");
    let file = first.path.join("Campaign.md");
    let original = fs::read(&file).unwrap();
    page.content.toggle_package(first.id, toll.id, false);
    let locked = page
        .lines()
        .into_iter()
        .flat_map(|line| line.choices)
        .find(|choice| choice.words == "Remove from this campaign")
        .unwrap();
    assert!(
        locked.lock.reason().is_some(),
        "Remove waits for pending Toll"
    );
    page.content
        .package_press(&page.ctx, &page.campaigns, ContentPress::Remove(1));
    assert_eq!(
        fs::read(&file).unwrap(),
        original,
        "removal cannot save Toll"
    );
    page.content.discard_choices();
    page.press_choice("Remove from this campaign");
    page.settle();
    page.press_undo("Undo remove Watch");
    page.settle();
    assert_eq!(
        fs::read(&file).unwrap(),
        original,
        "Undo restores Watch and leaves Toll checked"
    );
    FOLDER_WALKS.set(0);
    for _ in 0..20 {
        page.frame();
        let _ = page.lines();
    }
    assert_eq!(
        FOLDER_WALKS.get(),
        0,
        "drawing a moved package does no folder walks"
    );
    let order = [
        "Use this folder",
        "Find the folder…",
        "Technical details",
        "Remove from this campaign",
    ];
    let line = page
        .lines()
        .into_iter()
        .find(|line| line.choices.iter().any(|c| c.words == "Find the folder…"))
        .expect("the moved folder's message");
    let words: Vec<&str> = line
        .choices
        .iter()
        .map(|choice| choice.words.as_str())
        .filter(|words| order.contains(words))
        .collect();
    assert_eq!(
        words, order,
        "the moved-folder choices are not in the order repairs, links, Remove"
    );
    assert_eq!(
        line.choices.last().map(|choice| choice.form),
        Some(ChoiceForm::Lose)
    );
    // Ruling Q-x (G149): A = the refusal of a wrong pick for Watch, B = Toll's package fault.
    // A is the answer to the last act, so it is first; B stays; A ends when its cause ends.
    moved(&mut page, "toll", "toll-a");
    pick(&mut page, "toll-a");
    let refusal =
        "The folder toll-a/ holds a different package. Choose the folder that holds Watch.";
    let shown = page.message(refusal).expect("the refusal");
    let fault = page
        .message("Toll moved from ")
        .expect("Toll's fault stays beside the refusal");
    let watch_fault = page
        .message("Watch moved from ")
        .expect("Watch's fault stays");
    assert!(
        shown < fault && shown < watch_fault,
        "the refusal {shown} is not first, above the package faults {watch_fault}, {fault}"
    );
    // Watch comes back to its folder outside Splat, with no press: the refusal's cause ends,
    // and the refusal with it. Toll's fault stays.
    moved(&mut page, "watch-moved", "watch");
    assert!(page.message(refusal).is_none());
    assert!(page.message("Toll moved from ").is_some());
    moved(&mut page, "watch", "watch-a");
    // The newest failed answer first, whatever its kind: a kept result whose Undo will fail
    // (the package choices it would restore are not the file's), then a refusal (first,
    // above that older result), then the failed Undo: its error is first and the refusal
    // is gone.
    {
        let content = &mut page.content;
        new_result!(
            content,
            Payload::Removed(RemovedPackage {
                name: "Gone".into(),
                words: removal_words("Gone", &Default::default()).0,
                warning: None,
                before: Vec::new(),
                after: Vec::new(),
                users: Default::default(),
            })
        );
    }
    page.frame();
    pick(&mut page, "toll-a");
    let kept = page.undo("Undo remove Gone").expect("the kept result");
    let shown = page.message(refusal).expect("the refusal");
    assert!(
        shown < kept,
        "the refusal {shown} is not above the older kept result {kept}"
    );
    page.press_undo("Undo remove Gone");
    page.settle();
    let failed = "Package selections changed. Review them here.";
    let error = page.message(failed).expect("the failed Undo says why");
    let kept = page
        .undo("Undo remove Gone")
        .expect("the kept result stays");
    assert!(
        error < kept && page.message(refusal).is_none(),
        "the failed Undo's error {error} is not first above {kept}, or the refusal stays"
    );
    // The campaign file, as the page last read it; a line added outside Splat makes the next
    // write of it fail, and the file put back lets the same act succeed.
    let file = {
        let document = &page.content.snapshot.as_ref().unwrap().document;
        document.campaign.path.join(&document.path)
    };
    let text = fs::read_to_string(&file).unwrap();
    let outside = format!("{text}\nA line written outside Splat.\n");
    // A refusal, then a failed `Save selections`: the save's failure replaces the refusal and
    // leads the footer; its successful retry ends it.
    pick(&mut page, "toll-a");
    assert!(page.message(refusal).is_some());
    let snapshot = page.content.snapshot.as_mut().unwrap();
    let mut choices = snapshot.document.ordered();
    choices[1].name = Some("Toll of the old road".into());
    snapshot.document.replace(&snapshot.catalogue, choices);
    fs::write(&file, &outside).unwrap();
    page.frame();
    let refreshed = page.refreshed;
    page.content.save_now();
    page.settle();
    assert_eq!(page.refreshed, refreshed, "a failed save wrote no choices");
    let failed = page.answer().expect("the failed save is the newest answer");
    let error = page.message(&failed).expect("the failed save says why");
    let kept = page.undo("Undo remove Gone").expect("the kept result");
    assert!(
        page.message(refusal).is_none() && error < kept,
        "the failed save {error} does not lead above {kept}, or the refusal stays"
    );
    fs::write(&file, &text).unwrap();
    page.content.save_now();
    page.settle();
    assert!(
        page.answer().is_none() && page.message(&failed).is_none(),
        "the successful save did not end its failed try"
    );
    assert_eq!(page.refreshed, refreshed + 1, "the save refreshed");
    // A removal's Undo that fails (the file changed outside Splat), then its successful retry
    // (the file put back): the success ends the failure it stored.
    let text = fs::read_to_string(&file).unwrap();
    {
        let content = &mut page.content;
        let selections = content
            .snapshot
            .as_ref()
            .unwrap()
            .document
            .selections
            .clone();
        new_result!(
            content,
            Payload::Removed(RemovedPackage {
                name: "Gone".into(),
                words: removal_words("Gone", &Default::default()).0,
                warning: None,
                before: selections.clone(),
                after: selections,
                users: Default::default(),
            })
        );
    }
    fs::write(&file, format!("{text}\nA line written outside Splat.\n")).unwrap();
    page.frame();
    let refreshed = page.refreshed;
    page.press_undo("Undo remove Gone");
    page.settle();
    let failed = page.answer().expect("the failed Undo is the newest answer");
    assert!(page.message(&failed).is_some());
    assert_eq!(page.refreshed, refreshed, "a failed Undo wrote no choices");
    fs::write(&file, &text).unwrap();
    page.press_undo("Undo remove Gone");
    page.settle();
    assert_eq!(page.refreshed, refreshed + 1, "the Undo refreshed");
    assert!(
        page.answer().is_none()
            && page.message(&failed).is_none()
            && page.undo("Undo remove Gone").is_none(),
        "the successful Undo did not end its failed try"
    );
    // A refusal, and a round trip to another campaign while the page is hidden: the change
    // of campaign ends the stored answer, not only its words on screen.
    pick(&mut page, "toll-a");
    assert!(page.message(refusal).is_some());
    page.hidden = true;
    page.campaigns.open_for_test(&second);
    page.frame();
    page.frame();
    page.campaigns.open_for_test(&first);
    page.frame();
    page.frame();
    assert!(
        page.content.answer.is_none(),
        "a refused pick of the first campaign outlived a change of campaign"
    );
    page.hidden = false;
    page.settle();
    assert!(page.message(refusal).is_none());
    // A newer act answers: the refusal of a second wrong pick ends when Watch is found.
    pick(&mut page, "toll-a");
    assert!(page.message(refusal).is_some());
    pick(&mut page, "watch-a");
    assert!(page.message(refusal).is_none());
    assert!(page.message("Toll moved from ").is_some());
    // A finds Watch in watch-a/ and Toll in toll-a/.
    pick(&mut page, "toll-a");
    assert!(
        page.undo("Undo recover Watch in packages/watch-a/")
            .is_some()
    );
    assert!(page.undo("Undo recover Toll in packages/toll-a/").is_some());
    // B: Watch moved again, and B finds it in watch-b/.
    page.campaigns.open_for_test(&second);
    page.settle();
    moved(&mut page, "watch-a", "watch-b");
    pick(&mut page, "watch-b");
    assert!(
        page.undo("Undo recover Watch in packages/watch-b/")
            .is_some()
    );
    // Back in A: no line names B's folder, and A's Watch result ended with B's recovery.
    page.campaigns.open_for_test(&first);
    page.settle();
    for gone in [
        "Undo recover Watch in packages/watch-b/",
        "Undo recover Watch in packages/watch-a/",
    ] {
        assert!(
            page.undo(gone).is_none(),
            "A shows {gone}: an Undo that is not A's to act on"
        );
    }
    // A's Toll line names A's folder, and its Undo acts on A's data: Toll's registration
    // goes back to toll/; Watch stays where B found it.
    page.press_undo("Undo recover Toll in packages/toll-a/");
    page.settle();
    assert_eq!(registered(&page, toll.id), Some(toll.path.clone()));
    assert_eq!(registered(&page, watch.id), Some(packages.join("watch-b")));
    assert!(page.undo("Undo recover Toll in packages/toll-a/").is_none());
    // B keeps its result and its Undo.
    page.campaigns.open_for_test(&second);
    page.settle();
    assert!(
        page.undo("Undo recover Watch in packages/watch-b/")
            .is_some()
    );
    // Another page changes the folder between the press and the write.
    page.press_undo("Undo recover Watch in packages/watch-b/");
    let seen = page.campaigns.registered_module(watch.id).unwrap().clone();
    let replacement = Module {
        path: packages.join("watch-c"),
        ..seen.clone()
    };
    fs::rename(&seen.path, &replacement.path).unwrap();
    page.campaigns
        .restore_module(replacement.clone(), Some(&seen))
        .unwrap();
    let _ = page.content.apply_package_change(&mut page.campaigns);
    assert_eq!(
        page.campaigns.registered_module(watch.id),
        Some(&replacement),
        "a delayed recovery Undo cannot replace the new folder"
    );
    page.frame();
    assert!(
        page.undo("Undo recover Watch in packages/watch-b/")
            .is_none(),
        "the old folder no longer offers Undo"
    );

    // The automatic read after each write must leave its own warning visible.
    let manifest = replacement.path.join("Package.md");
    fs::remove_file(&manifest).unwrap();
    page.content.refresh_destination(&replacement.path);
    page.settle();
    splat_content_ui::file_batch::fail_folder_sync(true);
    page.press_choice("Write the manifest again");
    page.settle();
    let written = page.message("the system did not confirm it");
    page.press_undo("Undo write Package.md");
    page.settle();
    splat_content_ui::file_batch::fail_folder_sync(false);
    assert!(
        written.is_some()
            && page.message("the system did not confirm it").is_some()
            && page.undo("Undo write Package.md").is_none()
            && !manifest.exists(),
        "Package manifest warnings survive refresh and Undo is spent"
    );
}

/// AD1: `Undo package removal` goes when the file's package choices changed after it.
#[test]
fn iter14_e_changed_choices_end_undo_package_removal() {
    use crate::content_workspace::{CampaignDocument, PackageSelection};
    let temp = tempfile::tempdir().unwrap();
    for folder in ["a", "b"] {
        fs::create_dir(temp.path().join(folder)).unwrap();
    }
    let active = campaign(&temp.path().join("a"));
    let other = campaign(&temp.path().join("b"));
    let selection = |name: &str| PackageSelection::all(Some(name.into()), uuid::Uuid::new_v4());
    let mut document = CampaignDocument::load(&active).unwrap();
    let before = vec![selection("Gone")];
    document.selections = Vec::new();
    document.save().unwrap();
    let removed = || RemovedPackage {
        name: "Gone".into(),
        words: removal_words("Gone", &Default::default()).0,
        warning: None,
        before: before.clone(),
        after: Vec::new(),
        users: Default::default(),
    };
    let mut content = CampaignContent {
        active: Some(active.clone()),
        ..Default::default()
    };
    new_result!(content, Payload::Removed(removed()));
    // A reload of the file as the removal left it keeps Undo, and other edits keep it too.
    let file = active.path.join(&document.path);
    let text = format!("{}\nA later note.\n", fs::read_to_string(&file).unwrap());
    fs::write(&file, &text).unwrap();
    content.forget_changed_removal(&CampaignDocument::load(&active).unwrap());
    assert!(content.removal(active.id).is_some());
    // The file's package choices changed outside Splat: the result and its Undo go.
    let mut changed = CampaignDocument::load(&active).unwrap();
    changed.selections.push(selection("Added in Obsidian"));
    changed.save().unwrap();
    let bytes = fs::read(&file).unwrap();
    content.forget_changed_removal(&CampaignDocument::load(&active).unwrap());
    assert!(content.removal(active.id).is_none());
    assert_eq!(fs::read(&file).unwrap(), bytes, "the check writes nothing");
    // A removal from another campaign is not judged by this campaign's file.
    content.active = Some(other.clone());
    new_result!(content, Payload::Removed(removed()));
    content.forget_changed_removal(&CampaignDocument::load(&active).unwrap());
    assert!(content.removal(other.id).is_some());
}

#[test]
fn finding_a_package_rejects_another_packages_folder() {
    let dir = tempfile::tempdir().unwrap();
    let expected = dir.path().join("expected");
    let other = dir.path().join("other");
    fs::create_dir(&expected).unwrap();
    fs::create_dir(&other).unwrap();
    let text = crate::library::note_text("Ashen Marches", "package", Some("ashen"));
    let entry =
        splat_content_ui::test_support::write_note_fixture(&expected, "Package.md", None, &text)
            .unwrap();
    let text = crate::library::note_text("Other package", "package", Some("other"));
    splat_content_ui::test_support::write_note_fixture(&other, "Package.md", None, &text).unwrap();
    let reference = EntryRef::id(entry.id);
    assert_eq!(
        find_package_folder(&reference, Some("Ashen Marches"), &expected)
            .unwrap()
            .name,
        "Ashen Marches"
    );
    // Round 23 FE3: the fault comes first and names the picked folder and the package.
    let folder = other.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(
        find_package_folder(&reference, Some("Ashen Marches"), &other).unwrap_err(),
        format!(
            "The folder {folder}/ holds a different package. Choose the folder that holds Ashen Marches."
        )
    );
}
#[cfg(feature = "test-support")]
pub fn applied_changes_reload_the_catalogue_and_failures_are_shown(
    observe_switch: impl FnOnce(CampaignContent) -> CampaignContent,
) {
    use splat::character::campaign_package::Line;
    let mut content = CampaignContent::default();
    let line = |name: &str, outcome: Outcome| Line {
        proposal: Proposal::for_tests("key", name, "item", Move::Forget, None),
        outcome,
    };
    let archive = std::path::PathBuf::from("/c/Campaign Package/Items/Rod.md.splat-archive");
    let report = Applied::of_lines(vec![
        line(
            "Rod",
            Outcome::Moved {
                archived: vec![archive.clone()],
                kept: None,
            },
        ),
        // Two removals of one file share its one archive: one archive in the words.
        line(
            "Orb",
            Outcome::Removed {
                archived: Some(archive.clone()),
            },
        ),
        line(
            "Lamp",
            Outcome::Moved {
                archived: Vec::new(),
                kept: Some("Ash still uses it.".into()),
            },
        ),
        line(
            "Staff",
            Outcome::Unfinished {
                left: Left::Sheets(vec!["Ash".into(), "Birch".into()]),
                error: "Birch: Could not save campaign copy.".into(),
            },
        ),
        line(
            "Bell",
            Outcome::Unfinished {
                left: Left::CleanUp,
                error: "Bell 1234.md changed during the save".into(),
            },
        ),
        line("Stray", Outcome::Stale),
        line("Cup", Outcome::Stale),
        line(
            "Wand",
            Outcome::NotDone {
                reason: "Another note is at Rod.md.".into(),
                added: Some("/p/Items/Staff.md".into()),
                archived: Some(archive),
            },
        ),
    ]);
    finished(&mut content, Checked::applied(Ok(report.clone())));
    assert!(content.refresh_pending);
    assert_eq!(content.review_detail(), None);
    let applied = kinds_and(&content, Uuid::nil(), |payload| match payload {
        Payload::Applied(applied) => Some(applied.applied.clone()),
        _ => None,
    });
    assert_eq!(applied, std::slice::from_ref(&report));
    let words = |applied: &Applied| {
        let (done, left) = applied_words(applied);
        (
            done.map(|done| done.as_str().to_owned()),
            left.map(|left| left.as_str().to_owned()),
        )
    };
    // What was applied, and apart from it, each outcome that was not, in one order. Only a
    // move or a removal counts, and the archives are counted by their paths.
    assert_eq!(
        words(&report),
        (
            Some("3 changes applied. The old note is archived beside its path.".to_owned()),
            Some(
                "Lamp moved. Its old note stays: Ash still uses it. \
                 Staff moved, but Ash and Birch must be saved again: Birch: Could not save campaign copy. \
                 Fix the problem and select Apply again. \
                 Bell moved, but its move is not finished: Bell 1234.md changed during the save. \
                 Fix the problem and select Apply again. \
                 2 changes changed after the review and were not applied. \
                 Wand was not changed: Another note is at Rod.md. \
                 Staff.md took its D&D Beyond data. \
                 Its note is archived at Rod.md.splat-archive."
                    .to_owned()
            )
        )
    );
    let stale = Applied::of_lines(vec![line("Cup", Outcome::Stale)]);
    assert_eq!(
        words(&stale),
        (
            None,
            Some("1 change changed after the review and was not applied.".to_owned())
        )
    );
    finished(
        &mut content,
        Checked::applied(Err("A sheet has local edits.".into())),
    );
    // Ruling Q-x: the failed Apply is the newest answer, first in the footer.
    assert_eq!(
        content.answer.as_ref().map(|answer| answer.words.as_str()),
        Some("A sheet has local edits.")
    );
    // An Apply started in campaign A that completes after the DM opened campaign B belongs
    // to A: its failure and its proposals are dropped, never shown in B, and B's check is
    // due again.
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    content.answer = None;
    content.reconcile.campaign = Some(a);
    finished_in(
        &mut content,
        Checked::applied(Err("A sheet has local edits.".into())),
        Some(b),
    );
    assert!(
        content.answer.is_none(),
        "A's late failure leads B's footer: {:?}",
        content
            .answer
            .as_ref()
            .map(|answer| (answer.campaign, &answer.words))
    );
    assert_eq!(content.reconcile.campaign, None, "B's check is due");
    // A -> B -> A before the Apply completes: the change of campaign (run by `tick`, also
    // while the page is hidden) drops the pending completion; the old one never enters A's
    // new visit.
    let temp = tempfile::tempdir().unwrap();
    let (first, second) = (
        campaign(&temp.path().join("a")),
        campaign(&temp.path().join("b")),
    );
    content.active = Some(first.clone());
    content.reconcile.campaign = Some(first.id);

    let tx = content.reconcile.begin(false);
    content.forget_discards_of_other_campaigns(Some(&second));
    content.forget_discards_of_other_campaigns(Some(&first));
    let _ = tx.send(Checked::applied(Err("A sheet has local edits.".into())));
    content.finish_check(Some(first.id));
    assert!(
        content.answer.is_none() && content.reconcile.pending.is_none(),
        "an Apply from A's earlier visit entered A's new state"
    );
    // The page loaded A and is hidden; the DM opens B. Each tick runs the campaign change and
    // then starts a check when one is due (`check_due`, as `tick` does): N ticks start one
    // check for B, and it is never cancelled by the page's own, older campaign.
    content.active = Some(first.clone());
    let mut senders = Vec::new();
    let mut starts = 0;
    for _ in 0..10 {
        content.forget_discards_of_other_campaigns(Some(&second));
        if content.check_due(second.id) {
            content.reconcile.campaign = Some(second.id);
            let tx = content.reconcile.begin(false);
            senders.push(tx);
            starts += 1;
        }
    }
    assert_eq!(
        starts, 1,
        "ticks on a hidden page started {starts} checks for B"
    );
    // B's check completes while the page holds A; the DM returns to A, whose own check then
    // fails: A never shows B's proposals (the check's stored data ends with its campaign).
    let witch = || {
        Proposal::for_tests(
            "witch-bolt",
            "Witch Bolt",
            "spell",
            Move::ToPackage("Player's Handbook".into()),
            None,
        )
    };
    finished_in(
        &mut content,
        Checked::review(Ok(vec![witch()])),
        Some(second.id),
    );
    assert!(content.review_detail().is_some(), "B's proposals are B's");
    content.forget_discards_of_other_campaigns(Some(&first));
    assert!(
        !matches!(content.reconcile.latest, LastCheck::Changes(_))
            && content.review_detail().is_none(),
        "back in A, B's proposals show while A's own check runs"
    );
    assert!(content.check_due(first.id));
    content.set_check_owner(Some(first.id));
    finished_in(
        &mut content,
        Checked::review(Err("The campaign package check stopped.".into())),
        Some(first.id),
    );
    assert!(
        !matches!(content.reconcile.latest, LastCheck::Changes(_))
            && content.review_detail().is_none(),
        "A shows B's proposals after its own check failed"
    );
    // R13: an Apply's report is its campaign's. It stays while A is open (its own reload keeps
    // it, in the page tests), and leaving A ends it, also on a hidden page's ticks: back in A,
    // the old report does not come back.
    content.active = Some(first.clone());
    content.set_check_owner(Some(first.id));
    finished_in(
        &mut content,
        Checked::applied(Ok(report.clone())),
        Some(first.id),
    );
    let has_report = |content: &CampaignContent| applied_of(&content.results, first.id).is_some();
    content.forget_discards_of_other_campaigns(Some(&first));
    assert!(has_report(&content), "A keeps its report while A is open");
    for _ in 0..3 {
        content.forget_discards_of_other_campaigns(Some(&second));
    }
    content.forget_discards_of_other_campaigns(Some(&first));
    assert!(
        !has_report(&content),
        "A's report came back after A -> B -> A"
    );
    // An Apply runs in A: the campaign switch is refused with its reason, a campaign change
    // does not cancel it, and its failure answers in A when it completes.
    content.set_check_owner(Some(first.id));
    let tx = content.reconcile.begin(true);
    let mut content = observe_switch(content);
    content.forget_discards_of_other_campaigns(Some(&second));
    assert!(
        content.applying(),
        "a campaign change cancelled a running Apply"
    );
    tx.send(Checked::applied(Err("A sheet has local edits.".into())))
        .unwrap();
    content.finish_check(Some(first.id));
    assert_eq!(
        content
            .answer
            .as_ref()
            .map(|answer| (answer.campaign, answer.words.as_str())),
        Some((first.id, "A sheet has local edits.")),
        "the Apply's failure answers in its own campaign"
    );
}

/// #1117: Remove counts every note that uses the package, also after the package moved. The
/// note links to a creature as Lookup inserts a link that no name finds (by id); the page keeps
/// what the package held when it last saw it. A page that never saw the package says it cannot
/// tell, never that nothing uses it.
#[test]
fn removal_of_a_moved_package_names_its_users() {
    use crate::content_workspace::{CampaignDocument, PackageSelection};
    use splat_content_ui::test_support::write_note_fixture;
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path().join("ashen");
    let camp = temp.path().join("camp");
    fs::create_dir_all(folder.join("Creatures")).unwrap();
    fs::create_dir_all(camp.join("Notes")).unwrap();
    let manifest = crate::library::note_text("Ashen Marches", "package", Some("ashen"));
    let package = write_note_fixture(&folder, "Package.md", None, &manifest).unwrap();
    let wolf = crate::library::note_text("Cinder Wolf", "creature", None);
    let wolf = write_note_fixture(&folder, "Creatures/Cinder Wolf.md", None, &wolf).unwrap();
    let module = Module {
        id: package.id,
        name: "Ashen Marches".into(),
        path: folder.clone(),
    };
    let active = campaign(&camp);
    let choose = || {
        let mut document = CampaignDocument::load(&active).unwrap();
        document.selections = vec![PackageSelection::all(
            Some("Ashen Marches".into()),
            package.id,
        )];
        document.save().unwrap();
    };
    choose();
    let ambush = format!(
        "{}\nTwo [[{}|Cinder Wolf]] wait.\n",
        crate::library::note_text("Ambush", "world", None),
        wolf.id
    );
    write_note_fixture(&camp, "Notes/Ambush.md", None, &ambush).unwrap();
    let modules = [module];
    let load = |content: &mut CampaignContent| {
        let (repairs, snapshot) = load_snapshot(&active, &modules);
        let snapshot = snapshot.unwrap();
        content.uses.loaded(&snapshot);
        content.saved_selections = snapshot.document.choices.base().clone();
        content.snapshot = Some(snapshot);
        content.repairs = repairs;
    };
    let mut content = CampaignContent {
        active: Some(active.clone()),
        ..Default::default()
    };
    load(&mut content);
    // An outside edit while the package choices have a draft: the page does not load, and what
    // the notes use follows the edit all the same.
    let saved = content.saved_selections.as_ref().clone();
    let snapshot = content.snapshot.as_mut().unwrap();
    snapshot.document.replace(&snapshot.catalogue, Vec::new());
    let den = format!(
        "{}\n![[Cinder Wolf]]\n",
        crate::library::note_text("Den", "world", None)
    );
    write_note_fixture(&camp, "Notes/Den.md", None, &den).unwrap();
    content.refresh_destination(&camp);
    assert!(
        !content.refresh_pending,
        "the draft keeps the page from loading"
    );
    let started = Instant::now();
    loop {
        content.uses.follow(&StateContext::new(), &active);
        if content.uses.pending.is_none() && !content.uses.stale {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "the reading ends"
        );
        std::thread::yield_now();
    }
    let users = content
        .uses
        .of(&saved[0], &content.snapshot.as_ref().unwrap().catalogue);
    assert_eq!(
        users.notes.len(),
        2,
        "the draft does not stop the answer: {users:?}"
    );
    let snapshot = content.snapshot.as_mut().unwrap();
    snapshot.document.replace(&snapshot.catalogue, saved);
    // The package moves: Splat cannot find it, and the page still knows what it held.
    fs::rename(&folder, temp.path().join("moved")).unwrap();
    let mut fresh = CampaignContent {
        active: Some(active.clone()),
        ..Default::default()
    };
    load(&mut content);
    let campaigns = Campaigns::at(temp.path().join("settings.json"));
    let mut many = CampaignContent {
        active: Some(active.clone()),
        ..Default::default()
    };
    load(&mut many);
    let users = Arc::new(Usage::new(
        package.id,
        PackageUsers {
            notes: (1..=10_000)
                .map(|at| (Some(Uuid::from_u128(at)), format!("Note {at}")))
                .collect(),
            ..Default::default()
        },
    ));
    let generation = many.uses.files.as_ref().unwrap().generation();
    many.uses
        .answers
        .lock()
        .unwrap()
        .push((EntryRef::id(package.id), generation, users.clone()));
    let action = |page: &CampaignContent, label: &str| {
        page.footer_lines(&campaigns, &active)
            .into_iter()
            .find_map(|line| {
                line.press_choice(
                    line.choices
                        .iter()
                        .position(|choice| choice.words == label)?,
                )
            })
            .unwrap()
    };
    LABEL_COPIES.set(0);
    let mut controls = 0;
    for _ in 0..20 {
        let rows = many.footer_lines(&campaigns, &active);
        controls += rows
            .iter()
            .flat_map(|line| &line.choices)
            .filter(|choice| choice.words.starts_with("Open "))
            .count();
    }
    eprintln!(
        "10,000 users over 20 draws: {controls} Open controls, {} label copies",
        LABEL_COPIES.get()
    );
    assert_eq!(
        LABEL_COPIES.get(),
        0,
        "quiet draws reuse cached user labels"
    );
    assert_eq!(controls, 80, "only four note actions per draw");
    let ctx = StateContext::new();
    for label in ["Last notes", "Open Note 10000"] {
        let press = action(&many, label);
        many.footer_press(&ctx, &campaigns, &active, press);
    }
    assert_eq!(
        many.open_lookup,
        Some(Uuid::from_u128(10_000)),
        "the last note still opens"
    );
    let warning = |content: &mut CampaignContent| {
        content.package_press(&StateContext::new(), &campaigns, ContentPress::Remove(0));
        let removed = content.removal(active.id).expect("the removal's result");
        (
            removed.users.clone(),
            removed.warning.as_ref().map(|w| w.as_str().to_owned()),
        )
    };
    let (users, words) = warning(&mut content);
    assert_eq!(
        (users.notes.len(), words.as_deref()),
        (2, Some("Ambush and Den now use entries Splat cannot find.")),
        "{users:?}"
    );
    // The choice again, for a page that never saw the package.
    choose();
    load(&mut fresh);
    let (users, words) = warning(&mut fresh);
    assert!(users.partial, "{users:?}");
    assert_eq!(
        words.as_deref(),
        Some("Splat cannot tell which notes now use entries it cannot find.")
    );
    // #1085: a note whose requirements Splat cannot read may use the entries: the words name
    // its file, beside the notes that use them.
    let unknown = super::PackageUsers {
        notes: vec![(None, "Den".into())],
        partial: false,
        unknown: vec!["Notes/Ledger.md".into()],
    };
    assert_eq!(
        super::users_words(&unknown, false).map(|w| w.as_str().to_owned()),
        Some(
            "Den uses its entries. Splat cannot read what Ledger.md needs, so it may use them."
                .into()
        )
    );
}
