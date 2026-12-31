//! Each restart drops the whole app and opens a new window over the same files.
#![allow(
    clippy::disallowed_methods,
    reason = "the test edits a fixture as an outside editor would"
)]
use super::harness::{Exit, Query, Shell};
use super::pages::library::tests::{loaded, scope};
use super::pages::run::tests_open::open_saved;
use crate::encounter_run::Field;
use crate::fixtures::{RUN, Seed};
use std::time::Duration;

#[test]
fn an_unsubmitted_campaign_name_lasts_for_this_window() {
    let mut shell = Shell::new("campaign-name-at-risk", Seed::Empty);
    shell.block_draft_writes(None);
    shell.type_in("Campaign name", "Salt Road");
    shell.click("Look at the Library first");
    assert_eq!(
        shell.read_app(|app| app.campaigns.form_words().0.to_owned()),
        "Salt Road"
    );
    assert!(shell.close_window());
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
    let mut shell = shell.restart(NAME, Exit::Quit);
    shell.show_page(crate::Page::Sessions);
    assert_eq!(note_words(&mut shell), mine);
    assert!(shell.read_app(|app| app.sessions.gv_conflict()));
    assert_eq!(std::fs::read(&path).unwrap(), outside);
    let local = shell.read_app(|app| app.ui_store.draft_path(app.campaigns.active_id()).unwrap());
    std::fs::write(&local, "another copy").unwrap();
    assert!(!shell.close_window(), "the local copy is gone");
    shell.expect_unclipped("id:close-stay");
    assert_eq!(std::fs::read_to_string(local).unwrap(), "another copy");
}

#[test]
fn close_rechecks_a_hidden_package_draft() {
    let mut shell = Shell::new("hidden-package-at-close", Seed::Campaign);
    shell.screen_reader();
    shell.click("Library");
    super::pages::library::tests::manage_packages(&mut shell);
    shell.type_in("Package folder", "Sources/Weather");
    shell.press("escape");
    shell.update_and_notify(|root| root.checkpoint());
    let local = shell.read_app(|app| app.ui_store.draft_path(app.campaigns.active_id()).unwrap());
    std::fs::write(&local, "another copy").unwrap();
    assert!(!shell.close_window(), "the hidden package needs a decision");
    let package = "“Sources/Weather” in Library has unsaved changes.";
    shell.expect_words(package);
    shell.expect_unclipped(Query::link(package));
    shell.expect_unclipped("Go back to Sources/Weather in Library");
    shell.expect_accessible_focus("Go back to Sources/Weather in Library");
    shell.click_through(&["id:close-stay", "Package folder"]);
    shell.press("ctrl-a ctrl-c");
    assert_eq!(shell.clipboard_text().as_deref(), Some("Sources/Weather"));
    shell.press("escape");
    shell.click("id:library-new");
    shell.replace_in("id:library-new-folder", "Creatures/Ash");
    shell.press("ctrl-q");
    let unnamed = "“New entry” in Library has unsaved changes.";
    shell.expect_unclipped(Query::link(unnamed));
    shell.accessible("Link", unnamed);
    shell.press("escape");
    shell.type_in("Entry name", "Ember cat");
    shell.click_through(&["Party", "id:party-add"]);
    shell.type_in("Name", "Taryn");
    shell.press("ctrl-q");
    let entry = "“Ember cat” in Library has unsaved changes.";
    let character = "“Taryn” in Party has unsaved changes.";
    for line in [package, entry, character] {
        shell.expect_words(line);
        shell.expect_unclipped(Query::link(line));
        shell.accessible("Link", line);
    }
    shell.capture("hidden-package-at-close__forms__1200x800");
    shell.click(Query::link(entry));
    shell.click("Entry name");
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard("Ember cat", "the close link opens its own form");
    shell.press("ctrl-q");
    assert!(shell.click_to_close("Close without saving"));
    assert_eq!(std::fs::read_to_string(local).unwrap(), "another copy");
}

#[test]
fn a_saved_conflict_does_not_cover_a_lost_settings_draft() {
    let mut shell = Shell::new("settings-at-close", Seed::Campaign);
    super::pages::sessions::tests::new_session_on_page(&mut shell, "Bridge");
    shell.update_app(|app| {
        app.sessions.simulate_conflict();
        app.processing.set_input(Some("table.mic".into()));
    });
    shell.update_and_notify(|root| root.checkpoint());
    let global = shell.read_app(|app| app.ui_store.draft_path(None).unwrap());
    std::fs::write(&global, "outside").unwrap();
    assert!(!shell.close_window(), "closing would lose settings");
    shell.click("id:close-stay");
    assert_eq!(shell.page(), crate::Page::Settings);
    assert_eq!(std::fs::read_to_string(global).unwrap(), "outside");
}

#[test]
fn an_unfinished_session_survives_quit_and_close_until_cancel() {
    use super::pages::sessions::tests::{new_session, session_file};

    const NAME: &str = "unfinished-session";
    let mut shell = Shell::new(NAME, Seed::Campaign);
    shell.click_through(&["Session", "New session"]);
    shell.type_in("Session title", "Crossing the pass");
    // Neither close gets a timer tick. The second must replace the first snapshot.
    for (exit, date) in [(Exit::Quit, "wrong"), (Exit::Close, "2026-03-")] {
        shell.replace_in("Date", date);
        shell = shell.restart(NAME, exit);
        let form = shell
            .update_app(|app| app.sessions.form.clone())
            .expect("the unfinished form");
        assert_eq!(form.title, "Crossing the pass");
        assert_eq!(form.date, date);
        assert!(
            shell.read_app(|app| app
                .sessions
                .form_ready(app.lookup.index().as_deref())
                .is_err()),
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
    shell.expect_unclipped("Unsaved session Crossing the pass");
    let resume = shell.expect_unclipped("Continue session draft");
    assert_eq!(shell.drawn_in(resume), "Continue session draft…");
    shell.expect_no_target("New session", "the only new form already has words");
    shell.capture("session-new__held__1200x800");
    shell.click_starting("Unsaved session");
    shell.expect_unclipped("Session title");
    shell.press("escape");
    shell.click("Continue session draft");
    let form = shell.update_app(|app| app.sessions.form.clone()).unwrap();
    assert_eq!(form.title, "Crossing the pass");
    assert_eq!(form.date, "2026-03-");
    shell.click("Discard");
    shell.expect_unclipped("New session");
    shell.expect_words("Discarded the draft of “Crossing the pass”.");
    shell.click("Undo discard of Crossing the pass");
    assert_eq!(
        shell.update_app(|app| app.sessions.form.clone().unwrap().date),
        "2026-03-"
    );
    shell.click("Discard");
    let mut shell = shell.reopen(NAME);
    assert!(
        !shell.read_app(|app| app.sessions.gv_form_open()),
        "cancelled work stays cancelled"
    );

    let ira = shell.world_entry("NPCs/Ira.md", "npc", "");
    let esen = shell.world_entry("NPCs/Esen.md", "npc", "");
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
    shell.click("id:rail-saved-drafts-trigger");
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
        "id:rail-saved-drafts-trigger",
    ]);
    shell.click_starting("Thread · Esen");
    shell.replace_in("Thread", "[[Esen]] waits here.");
    shell.click_through(&["id:rail-saved-drafts-trigger", "Discarded drafts"]);
    shell.click_starting("Undo discard of Thread");
    std::fs::write(subject, original).unwrap();
    shell.reload_index(None);
    shell.click("id:rail-saved-drafts-trigger");
    shell.click("Thread · Ira · Session 1: The crossing · World");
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
    shell.click("id:rail-saved-drafts-trigger");
    shell.expect_bounds(
        "Thread · Esen · Session 1: The crossing · World",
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

    // The Scene field of a session whose note went away has no page.
    shell.click_through(&["Session", "Events"]);
    shell.type_in("Add a scene", "The toll bridge");
    let session = shell.selected_session().unwrap();
    let label = format!("Scene · The toll bridge · Session 1: The crossing · {session}");
    let id = session.to_string();
    let expect_id = |shell: &mut Shell| {
        assert!(
            shell
                .drawn_words()
                .iter()
                .any(|(text, _)| text.contains(&id))
        );
    };
    let text = std::fs::read(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    shell.refresh_sessions();
    let review = |shell: &mut Shell| {
        shell.click("id:rail-saved-drafts-trigger");
        shell.click_starting("Review The toll bridge · Session");
        shell.expect_words(&label);
        expect_id(shell);
        shell.expect_unclipped("Copy draft");
        shell.expect_unclipped("Discard draft");
    };
    review(&mut shell);
    shell.capture("unfinished-session__scene-review__1200x800");
    shell.resize(960., 640.);
    expect_id(&mut shell);
    shell.capture_step("unfinished-session__scene-review");
    shell.click("Copy draft");
    shell.expect_clipboard("The toll bridge", "the words of the scene");
    shell.click("Discard draft");
    let undo = format!("Undo discard of {label}");
    let result = format!("Discarded the draft of “{label}”.");
    shell.expect_unclipped(&result);
    shell.expect_unclipped(&undo);
    shell.capture_step("unfinished-session__scene-undo");
    shell.resize(1200., 800.);
    shell.expect_unclipped(&result);
    shell.expect_unclipped(&undo);
    shell.capture_step("unfinished-session__scene-undo");
    shell.click(&undo);
    review(&mut shell);
    shell.click("id:close-draft-review");
    std::fs::write(&file, text).unwrap();
    shell.refresh_sessions();
    shell.show_page(crate::Page::Timeline);
    shell.click("id:rail-saved-drafts-trigger");
    shell.click_starting("The toll bridge · Session");
    shell.click("Plan a scene: words, a person or a place");
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard("The toll bridge", "Undo put the words back");
}

#[test]
fn a_crash_keeps_the_participants_note_and_the_library_edit_separate() {
    const NAME: &str = "two-interrupted-editors";
    const NOTE: &str = "Watch the door";
    let mut shell = Shell::new(NAME, Seed::Campaign);
    open_saved(&mut shell, RUN);
    shell.click_through(&["Ember Cultist", "Edit"]);
    shell.type_in("Note", NOTE);
    let (key, log) = shell.read_run(|run| {
        (
            run.state().participants[run.page.selected].key.clone(),
            run.state().log.clone(),
        )
    });

    // Another page asks for words in Lookup and for a participant of the run.
    shell.show_page(crate::Page::Timeline);
    shell.expect_index();
    shell.update_and_notify(|root| {
        crate::markdown_view::send_lookup_link(&root.ctx, "unknown crossing".to_owned());
        let arrival = crate::Ask::Arrival(1);
        root.app.world_page.reader.asks.push(arrival);
    });
    assert!(shell.lookup_open() && shell.page() == crate::Page::Run);
    assert_eq!(
        shell.read_app(|app| app.lookup.query().to_owned()),
        "unknown crossing"
    );
    assert_eq!(shell.read_run(|run| run.page.selected), 1);
    shell.press("escape");

    shell.click("Library");
    loaded(&mut shell);
    scope(&mut shell, "Ashen Marches");
    shell.click_through(&["Ash Exposure · Rule", "Markdown", "Markdown editor"]);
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
            .read_run(|run| run.typed(&key, Field::Note).map(str::to_owned))
            .as_deref(),
        Some(NOTE),
        "the fight recovers the participant’s note after a crash"
    );
    let mut shell = shell.restart(NAME, Exit::Quit);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
    let outside = format!("{before}\nWritten elsewhere.\n");
    std::fs::write(&file, &outside).unwrap();
    shell.read_run(|run| {
        assert_eq!(run.typed(&key, Field::Note), Some(NOTE));
        assert_eq!(run.state().log, log, "recovery never submits the note");
    });
    shell.click_through(&["Ember Cultist", "Edit", "Add note"]);
    assert!(shell.read_run(|run| run.typed(&key, Field::Note).is_none()));
    // The Library has not loaded yet. Closing must retain its pending recovery.
    let mut shell = shell.reopen(NAME);
    shell.read_run(|run| {
        assert!(
            run.typed(&key, Field::Note).is_none(),
            "Add retired this note"
        );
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
    assert!(shell.read_app(|app| app.library.disk.is_some()));
    assert!(shell.rail_warns(), "its file took no save");
    assert_eq!(shell.library_draft(), draft);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), outside);
}

#[test]
fn thread_write_fault_leads_back_to_the_editor() {
    use super::pages::sessions::tests::new_session_on_page;
    let mut shell = Shell::small("thread-fault", Seed::Campaign);
    let ira = shell.world_entry("Ira.md", "npc", "");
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
    shell.click("Draft not saved");
    shell.expect_words("Thread · Ira · Session 1: Bridge");
    shell.press("escape");
    shell.click("1 draft");
    shell.capture("thread-fault__menu__960x640");
    shell.press("end enter");
    assert!(
        shell.has_target("Thread"),
        "the fault panel opens the thread by keyboard"
    );
    let local = shell.read_app(|app| app.ui_store.draft_path(app.campaigns.active_id()).unwrap());
    std::fs::remove_dir(&local).unwrap();
    shell.update_and_notify(|root| root.checkpoint());
    shell.expect_no_target("Draft not saved", "a retry confirms the local copy");
    shell.expect_unclipped("1 draft");
    let copy = std::fs::read_to_string(local).unwrap();
    assert!(copy.contains("[[Ira]] owes a chart."), "{copy}");
}
