//! Each restart drops the whole app and opens a new window over the same files.
#![allow(
    clippy::disallowed_methods,
    reason = "the test edits a fixture as an outside editor would"
)]
use super::harness::{Exit, Shell};
use super::pages::{library::tests::loaded, run::test_open::open_saved};
use crate::fixtures::{RUN, Seed};
use std::time::Duration;

#[test]
fn a_failed_first_campaign_draft_leads_back_to_its_name() {
    let mut shell = Shell::new("campaign-name-at-risk", Seed::Empty);
    shell.block_draft_writes(None);
    shell.type_in("Campaign name", "Salt Road");
    shell.click("Open the Library");
    shell.press("ctrl-q");
    assert!(shell.shows_text("The new campaign name or folder is not saved."));
    assert!(shell.has_text(|line| line.contains("Keep editing opens Add campaign in Settings")));
    shell.press("escape");
    assert_eq!(shell.page(), crate::Page::Library);
    shell.press("ctrl-q enter");
    assert_eq!(
        shell.page(),
        crate::Page::Library,
        "Enter stays with the Library"
    );
    shell.press("ctrl-q tab enter");
    assert_eq!(shell.page(), crate::Page::Settings);
    shell.expect_unclipped("Campaign name");
    shell.press("ctrl-a ctrl-c");
    assert_eq!(shell.clipboard_text().as_deref(), Some("Salt Road"));
}

#[test]
fn keep_a_conflict_until_next_time() {
    use super::pages::sessions::tests::{new_session_on_page, note_words, session_file};
    const NAME: &str = "keep-conflict";
    let mut shell = Shell::small(NAME, Seed::Campaign);
    new_session_on_page(&mut shell, "Bridge");
    let path = session_file(&mut shell);
    shell.update_and_notify(|root| root.app.sessions.simulate_conflict());
    let outside = std::fs::read(&path).unwrap();
    let mine = note_words(&mut shell);
    shell.press("ctrl-q");
    let size = shell.size();
    assert!(shell.click_to_close("Keep draft and close"));
    let mut shell = shell.restart_after_close(NAME, size);
    shell.show_page(crate::Page::Sessions);
    assert_eq!(note_words(&mut shell), mine);
    assert!(shell.read_app(|app| app.sessions.gv_conflict()));
    assert_eq!(std::fs::read(&path).unwrap(), outside);
    shell.press("ctrl-q");
    let local = shell.read_app(|app| app.ui_store.draft_path(app.campaigns.active_id()).unwrap());
    std::fs::write(&local, "another copy").unwrap();
    assert!(!shell.click_to_close("Keep draft and close"));
    shell.settle();
    shell.expect_no_target("Keep draft and close", "the reviewed local copy is gone");
    assert_eq!(std::fs::read_to_string(local).unwrap(), "another copy");
}

#[test]
fn close_rechecks_a_hidden_package_draft() {
    let mut shell = Shell::new("hidden-package-at-close", Seed::Campaign);
    shell.click_through(&["Library", "Manage packages…"]);
    shell.type_in("Package folder", "Sources/Weather");
    shell.press("escape");
    shell.update_and_notify(|root| root.checkpoint());
    let local = shell.read_app(|app| app.ui_store.draft_path(app.campaigns.active_id()).unwrap());
    std::fs::write(&local, "another copy").unwrap();
    assert!(!shell.close_window(), "the hidden package needs a decision");
    shell.click_through(&["Keep editing", "Package folder"]);
    shell.press("ctrl-a ctrl-c");
    assert_eq!(shell.clipboard_text().as_deref(), Some("Sources/Weather"));
    shell.press("ctrl-q");
    assert!(shell.click_to_close("Close and lose changes"));
    assert_eq!(std::fs::read_to_string(local).unwrap(), "another copy");
}

#[test]
fn a_session_decision_does_not_cover_a_lost_settings_draft() {
    for action in ["Keep draft and close", "Close and lose changes"] {
        let mut shell = Shell::new("settings-at-close", Seed::Campaign);
        super::pages::sessions::tests::new_session_on_page(&mut shell, "Bridge");
        shell.update_app(|app| {
            app.sessions.simulate_conflict();
            app.processing.set_input(Some("table.mic".into()));
        });
        shell.press("ctrl-q");
        let global = shell.read_app(|app| app.ui_store.draft_path(None).unwrap());
        std::fs::write(&global, "outside").unwrap();
        assert!(
            !shell.click_to_close(action),
            "{action} would lose settings"
        );
        shell.settle();
        shell.click("Keep editing");
        assert_eq!(shell.page(), crate::Page::Settings, "{action}");
        assert_eq!(
            std::fs::read_to_string(global).unwrap(),
            "outside",
            "{action}"
        );
    }
}

#[test]
fn an_unfinished_session_survives_quit_and_close_until_cancel() {
    use super::pages::{
        lookup::tests::world_entry,
        sessions::tests::{new_session, session_file},
    };

    const NAME: &str = "unfinished-session";
    let mut shell = Shell::new(NAME, Seed::Campaign);
    shell.click_through(&["Session", "New session"]);
    shell.type_in("Session title", "Crossing the pass");
    // Neither close gets a timer tick. The second must replace the first snapshot.
    for (exit, date) in [(Exit::Quit, "wrong"), (Exit::Close, "2026-03-")] {
        shell.replace_in("Date", date);
        shell = shell.restart(NAME, exit);
        let form = shell
            .update_app(|app| app.sessions.gv_form())
            .expect("the unfinished form");
        assert_eq!(form.title, "Crossing the pass");
        assert_eq!(form.date, date);
        assert!(
            form.creation.reason().is_some(),
            "the invalid date still needs attention"
        );
        assert!(
            shell.selected_session().is_none(),
            "recovery did not create a session"
        );
    }
    shell.click("Session title");
    shell.press("escape");
    assert!(!shell.read_app(|app| app.sessions.gv_form_open()));
    let mut shell = shell.reopen(NAME);
    shell.show_page(crate::Page::Sessions);
    shell.click("New session");
    let form = shell.update_app(|app| app.sessions.gv_form()).unwrap();
    assert_eq!(form.title, "Crossing the pass");
    assert_eq!(form.date, "2026-03-");
    shell.click("Discard draft");
    shell.click("Undo discard of new session");
    assert_eq!(
        shell.update_app(|app| app.sessions.gv_form().unwrap().date),
        "2026-03-"
    );
    shell.click("Discard draft");
    let mut shell = shell.reopen(NAME);
    assert!(
        !shell.read_app(|app| app.sessions.gv_form_open()),
        "cancelled work stays cancelled"
    );

    let ira = world_entry(&mut shell, "NPCs/Ira.md", "Ira", "npc", "");
    let esen = world_entry(&mut shell, "NPCs/Esen.md", "Esen", "npc", "");
    shell.show_page(crate::Page::Sessions);
    new_session(&mut shell, "The crossing");
    shell.click("Play session");
    let file = session_file(&mut shell);
    let before = std::fs::read(&file).unwrap();
    let show = |shell: &mut Shell, id| {
        shell.show_page(crate::Page::World);
        shell.reload_index(Some(id));
        shell.update_and_notify(|root| root.app.world_page.press_note(id));
    };
    for (id, words) in [(ira, "[[Ira]] owes a chart."), (esen, "[[Esen]] waits.")] {
        show(&mut shell, id);
        shell.click("Add thread…");
        shell.replace_in("Thread", words);
    }
    shell.advance_clock(Duration::from_secs(2));
    shell.settle();
    shell.update_app(|app| app.recovery.finish_writes(true));
    let mut shell = shell.restart(NAME, Exit::Crash);
    shell.click_through(&["DM screen", "Resume session"]);
    shell.reload_index(None);
    let subject = shell.campaign().path.join("NPCs/Ira.md");
    let original = std::fs::read(&subject).unwrap();
    std::fs::remove_file(&subject).unwrap();
    shell.reload_index(None);
    shell.click("Drafts saved locally");
    shell.click_starting("Review Thread · Missing World note");
    shell.click("Copy draft");
    assert_eq!(
        shell.clipboard_text().as_deref(),
        Some("[[Ira]] owes a chart."),
        "copy the missing subject’s thread"
    );
    shell.click_through(&[
        "Discard draft",
        "id:close-draft-review",
        "Draft saved locally",
    ]);
    shell.click_starting("Thread · Esen");
    shell.replace_in("Thread", "[[Esen]] waits here.");
    shell.click_through(&["Draft saved locally", "Discarded drafts"]);
    shell.click_starting("Undo discard of Thread");
    std::fs::write(subject, original).unwrap();
    shell.reload_index(None);
    shell.click("Drafts saved locally");
    shell.click_starting("Thread · Ira · ");
    shell.expect_bounds("Thread", "Ira’s unfinished thread survived the crash");
    assert_eq!(
        std::fs::read(&file).unwrap(),
        before,
        "recovery added no task"
    );
    shell.click("Save thread");
    assert!(
        std::fs::read_to_string(&file)
            .unwrap()
            .contains("- [ ] [[Ira]] owes a chart.")
    );
    let mut shell = shell.reopen(NAME);
    shell.click_through(&["DM screen", "Resume session"]);
    show(&mut shell, ira);
    shell.expect_no_target("Thread", "Save retired Ira’s draft");
    shell.click("Draft saved locally");
    shell.expect_bounds(
        "Thread · Esen · Session 1: The crossing",
        "Esen’s session is named",
    );
    shell.press("home enter");
    shell.expect_bounds("Thread", "saving Ira’s draft kept Esen’s draft");
    shell.click("Save thread");
    assert!(
        std::fs::read_to_string(&file)
            .unwrap()
            .contains("- [ ] [[Esen]] waits here."),
        "keep the sibling edit through Undo"
    );
}

#[test]
fn a_recovered_length_follows_the_moved_folder_and_only_its_current_editor() {
    use super::pages::sessions::tests::{new_session_on_page, session_file};
    use crate::sessions::page::FolderAct;

    for (name, exit) in [("length-close", Exit::Close), ("length-quit", Exit::Quit)] {
        let mut shell = Shell::new(name, Seed::Campaign);
        let before = shell.update(|root, _, _| {
            let book = &mut root.app.timeline;
            book.add(crate::timeline::Kind::Travel, None);
            book.save();
            let before = std::fs::read(book.path().unwrap()).unwrap();
            let journey = book.events()[0].clone();
            book.length.type_words(&journey, "two da");
            root.checkpoint();
            before
        });
        let mut shell = shell.restart(name, Exit::Crash);
        // Keep the old editor alive to deliver a delayed clear after reopening.
        let mut old = shell.update(|root, _, _| {
            let app = &mut root.app;
            app.sessions.set_folder_text("Evenings");
            app.sessions.folder_act(&app.timeline, FolderAct::Move);
            let old = std::mem::take(&mut app.timeline);
            root.checkpoint();
            old
        });
        new_session_on_page(&mut shell, "The crossing");
        let file = session_file(&mut shell);
        let saved = std::fs::read(&file).unwrap();
        shell.update(|root, _, _| {
            root.checkpoint();
            root.checkpoint();
        });
        let mut shell = shell.restart(name, exit);
        old.length = Default::default();
        shell.update(|root, _, _| {
            root.checkpoint();
            let file = root.app.recovery.campaign.as_mut().unwrap();
            old.recover(&mut file.drafts);
            file.save(None);
        });
        let mut shell = shell.restart(name, Exit::Crash);
        shell.click("Draft saved locally");
        shell.click_starting("Timeline · How long · ");
        shell.expect_unclipped("How long");
        let path = shell.read_app(|app| {
            let book = &app.timeline;
            let path = book.path().unwrap();
            assert_eq!(book.length.words(&book.events()[0]), "two da");
            path.to_owned()
        });
        assert_eq!(
            path.parent().unwrap(),
            shell.campaign().path.join("Evenings")
        );
        assert_eq!(std::fs::read(path).unwrap(), before, "no length submitted");
        assert_eq!(
            std::fs::read(file).unwrap(),
            saved,
            "the session stays saved"
        );
    }
}

#[test]
fn a_crash_keeps_the_participants_note_and_the_library_edit_separate() {
    const NAME: &str = "two-interrupted-editors";
    const NOTE: &str = "Watch the door";
    let mut shell = Shell::new(NAME, Seed::Campaign);
    open_saved(&mut shell, RUN);
    shell.click_through(&["Ember Cultist", "Correct"]);
    shell.type_in("DM note", NOTE);
    let (key, log) = shell.read_run(|run| {
        (
            run.state().participants[run.page.selected()].key.clone(),
            run.state().log.clone(),
        )
    });

    shell.click("Library");
    loaded(&mut shell);
    shell.click_through(&[
        "id:library-scope",
        "Ashen Marches",
        "Ash Exposure · Rule",
        "Edit Markdown",
        "Markdown editor",
    ]);
    let file = shell.read_app(|app| app.library.open_file().unwrap());
    let before = std::fs::read_to_string(&file).unwrap();
    shell.press("ctrl-end");
    shell.type_text(" Draft ruling.");
    let draft = shell.library_draft();
    assert!(draft.contains("Draft ruling."));
    // Let the recovery timer fire without a capture or close to flush the editors.
    shell.advance_clock(Duration::from_secs(2));
    assert!(shell.read(|root| root.ctx.waker().come_due_of("src/gui/recovery.rs")));
    assert!(!shell.idle_until_closed(super::POLL_EVERY));
    // Wait only for a write the timer started. No checkpoint on the way out.
    shell.update_app(|app| app.recovery.finish_writes(true));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
    let mut shell = shell.restart(NAME, Exit::Crash);
    // A normal quit also keeps both drafts. It must never publish the valid source.
    shell.click("Library");
    loaded(&mut shell);
    assert_eq!(
        shell.library_draft(),
        draft,
        "the Library recovers its own draft after a crash"
    );
    assert_eq!(
        shell
            .read_run(|run| run.note_fields.get(&key).cloned())
            .as_deref(),
        Some(NOTE),
        "the fight recovers the participant’s note after a crash"
    );
    let mut shell = shell.restart(NAME, Exit::Quit);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
    let outside = format!("{before}\nWritten elsewhere.\n");
    std::fs::write(&file, &outside).unwrap();
    shell.read_run(|run| {
        assert_eq!(run.note_fields.get(&key).map(String::as_str), Some(NOTE));
        assert_eq!(run.state().log, log, "recovery never submits the note");
    });
    shell.click_through(&["Ember Cultist", "Correct", "Add note"]);
    assert!(shell.read_run(|run| !run.note_fields.contains_key(&key)));
    // The Library has not loaded yet. Closing must retain its pending recovery.
    let mut shell = shell.reopen(NAME);
    shell.read_run(|run| {
        assert!(!run.note_fields.contains_key(&key), "Add retired this note");
        assert_eq!(
            run.state()
                .log
                .iter()
                .filter(|line| line.contains(NOTE))
                .count(),
            1
        );
    });
    shell.click("Library");
    loaded(&mut shell);
    shell.advance_clock(Duration::from_secs(2));
    shell.settle();
    assert!(shell.library_dirty());
    assert_eq!(shell.library_draft(), draft);
    assert_eq!(
        shell.read_app(|app| app.library.open_file()).as_ref(),
        Some(&file)
    );
    shell.press("ctrl-s");
    assert!(shell.read_app(|app| app.library.disk_changed()));
    assert_eq!(shell.library_draft(), draft);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), outside);
}

#[test]
fn review_missing_journey_layout() {
    let sizes = super::harness::layouts("missing-journey", Seed::Campaign, |shell| {
        let id = shell.update(|root, _, _| {
            let book = &mut root.app.timeline;
            let id = book.add(crate::timeline::Kind::Travel, None);
            book.save();
            let mut missing = book.events()[0].clone();
            missing.id = "old-road".into();
            book.length.type_words(&missing, "three ni");
            root.checkpoint();
            id
        });
        shell.click("Draft saved locally");
        shell.press("enter");
        shell.capture_layout("missing-journey");
        let copy = shell.expect_unclipped("Copy draft");
        shell.click("Copy draft");
        assert_eq!(
            shell.clipboard_text().as_deref(),
            Some("three ni"),
            "copy the lost length"
        );
        shell.update_app(|app| {
            let mut missing = app.timeline.events()[0].clone();
            missing.id = "old-road".into();
            app.timeline.length.type_words(&missing, "three nights");
        });
        shell.click("Discard draft");
        assert!(
            shell.has_text(|words| words.contains("The draft or its source changed.")),
            "refuse to discard newer words"
        );
        shell.click_through(&["id:close-draft-review", "Draft saved locally"]);
        shell.press("enter");
        shell.click_through(&["Discard draft", "id:close-draft-review", "Discarded drafts"]);
        shell.capture_layout("missing-journey-result");
        shell.click_starting("Undo discard of Timeline");
        assert!(
            shell
                .read_app(|app| app.timeline.length.draft("old-road").map(|d| d.0.clone()))
                .as_deref()
                == Some("three nights"),
            "restore the missing journey"
        );
        assert!(
            shell.read_app(|app| app.timeline.position(&id).is_some()),
            "keep the surviving journey"
        );
        copy.size
    });
    assert_eq!(
        sizes.minimum, sizes.full_4k,
        "the short review fits at every size"
    );
}

#[test]
fn thread_write_fault_leads_back_to_the_editor() {
    use super::pages::{lookup::tests::world_entry, sessions::tests::new_session_on_page};
    let mut shell = Shell::small("thread-fault", Seed::Campaign);
    let ira = world_entry(&mut shell, "Ira.md", "Ira", "npc", "");
    new_session_on_page(&mut shell, "Bridge");
    shell.click("Play session");
    shell.show_page(crate::Page::World);
    shell.reload_index(Some(ira));
    shell.update_and_notify(|root| root.app.world_page.press_note(ira));
    shell.block_campaign_drafts();
    shell.click("Add thread…");
    shell.replace_in("Thread", "[[Ira]] owes a chart.");
    shell.click("Library");
    shell.update_and_notify(|root| root.checkpoint());
    shell.click_through(&["Draft not saved", "Review drafts"]);
    shell.capture("thread-fault__menu__960x640");
    shell.press("end enter");
    assert!(
        shell.has_target("Thread"),
        "the fault panel opens the thread by keyboard"
    );
    let local = shell.read_app(|app| app.ui_store.draft_path(app.campaigns.active_id()).unwrap());
    std::fs::remove_dir(local).unwrap();
    shell.update_and_notify(|root| root.checkpoint());
    assert!(
        shell.has_target("Draft saved locally"),
        "a retry confirms the local copy"
    );
}
