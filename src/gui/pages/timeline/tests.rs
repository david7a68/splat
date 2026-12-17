//! The Timeline page: add, name, rule, remove and their Undos, the filters, Ctrl+S, a journey's
//! encounter checks, and the captures (`<scenario>__<step>`, paired with the references).
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use crate::fixtures::Seed;
use crate::gui::harness::Shell;
use crate::gui::harness::pointer;
use crate::gui::theme::TypeFace as _;
use crate::timeline::Kind;
use gpui::{point, px, size};
use std::fs;

/// A road table: a Bridge Ambush on 15-17, a toll gang (Shrine of Cinders) on 18-20.
pub(crate) const ROAD: &str = "# Road\n\n## On the road\n\n<!-- splat:rolls key=road dice=1d20 per=day -->\n\n| d20 | On the road |\n| --- | --- |\n| 1-14 | Nothing stirs. |\n| 15-17 | [[Bridge Ambush]] waits by the old quarry gate, where the road narrows between walls of loose stone. |\n| 18-20 | A toll gang blocks the way: [[Shrine of Cinders]]. |\n";

fn events(shell: &mut Shell) -> Vec<crate::timeline::Event> {
    shell.read_app(|app| app.timeline.events().to_vec())
}

fn selected(shell: &mut Shell) -> Option<String> {
    shell.read_app(|app| app.timeline_page.selected.clone())
}

/// The first day: on an empty Timeline `Start with day 1`, else `Add Day`.
fn first_day(shell: &mut Shell) {
    if events(shell).is_empty() {
        shell.click("Start with day 1");
    } else {
        shell.click("Add Day");
    }
    shell.settle();
}

/// The session-notes scenario's Timeline steps: a session's plan adds a Long rest (linked in the
/// note), a Travel and a Major event; on the Timeline a Day named Harvest Eve starts the timeline,
/// and the rest is renamed and placed. Then the Rests filter, and the rest removed while the note
/// still links to it.
#[test]
fn session_notes_timeline_steps() {
    let mut shell = Shell::new("session-notes", Seed::Campaign);
    shell.click("Session");
    crate::gui::pages::sessions::tests::new_session(&mut shell, "Ash on the Road");
    // Step 06: the session's processing has finished before the Timeline steps, so the rail says
    // `Processed` on every page.
    shell.update_and_notify(|root| root.app.sessions.simulate_job_finished());
    shell.click_through(&[
        "Plan",
        "Rest",
        "Add long rest to Timeline",
        "id:plan-add-more-button",
        "Travel",
        "id:plan-add-more-button",
        "Major event",
        "Add to notes: Long rest",
    ]);
    shell.update_app(|app| app.sessions.flush());
    shell.click_through(&["Timeline", "Add Day"]);
    shell.type_text("Harvest Eve");
    shell.click_through(&["Place this event after", "Start of the timeline"]);
    // Session of this event and Show one session are pickers over the sessions: Enter picks the
    // session by its id, and the first row is for none.
    let session = shell.read_app(|app| app.sessions.current());
    assert!(session.is_some(), "Ash on the Road is the session");
    let harvest = |shell: &mut Shell| {
        events(shell)
            .into_iter()
            .find(|event| event.title == "Harvest Eve")
            .and_then(|event| event.own_session())
    };
    shell.click_through(&["Session of this event", "No session"]);
    assert_eq!(harvest(&mut shell), None, "No session takes it out");
    shell.click("Undo change to Session");
    assert_eq!(harvest(&mut shell), session, "the original session is back");
    shell.click_through(&["Session of this event", "No session"]);
    shell.type_in("Session of this event", "ash");
    shell.press("enter");
    assert_eq!(
        harvest(&mut shell),
        session,
        "Enter picks the session by its id"
    );
    shell.type_in("Show one session", "ash");
    shell.press("enter");
    assert_eq!(
        shell.read(|root| root.app.timeline_page.list_filters().session),
        session.map(crate::timeline::page::Session::Named),
        "the list shows that session"
    );
    shell.click_through(&["Show one session", "All sessions"]);
    assert_eq!(
        shell.read(|root| root.app.timeline_page.list_filters().session),
        None
    );
    let rest = events(&mut shell)
        .into_iter()
        .find(|event| event.kind == Kind::LongRest)
        .expect("the plan's rest");
    shell.update_and_notify(|root| root.app.timeline_page.select(Some(rest.id.clone())));
    shell.replace_in("Title", "Rest at the mill");
    shell.type_in("Where", "Old mill");
    shell.press("ctrl-s");
    let now = events(&mut shell);
    assert_eq!(
        now.len(),
        4,
        "a Day, a Long rest, a Travel and a Major event"
    );
    assert_eq!(now[0].title, "Harvest Eve", "the Day starts the timeline");
    let renamed = now.iter().find(|event| event.id == rest.id).unwrap();
    assert_eq!(
        (renamed.title.as_str(), renamed.place.as_str()),
        ("Rest at the mill", "Old mill")
    );
    assert!(renamed.own_session().is_some(), "the rest is the session's");
    // The title was typed letter by letter: the offer names only the old name the note's link
    // says.
    let old = shell.read_app(|app| {
        app.sessions
            .event_link_offer(&app.timeline, &rest.id)
            .map(|offer| offer.old().to_vec())
    });
    assert_eq!(old, Some(vec!["Long rest".to_owned()]));
    let processed = |shell: &mut Shell| {
        shell.has_target("id:rail-recording")
            && shell
                .read_app(|app| app.sessions.recording_detail())
                .as_deref()
                == Some("Processed")
    };
    assert!(
        processed(&mut shell),
        "the rail says Processed on the Timeline page"
    );
    shell.capture("session-notes__18-timeline-event__1200x800");
    let note = crate::gui::pages::sessions::tests::session_file(&mut shell);
    let before_links = fs::read(&note).unwrap();
    shell.click("Update 1 link");
    shell.click(&format!(
        "id:timeline-event-{}-mention-{}",
        rest.id,
        session.unwrap()
    ));
    shell.press("alt-left");
    shell.click("Undo link update");
    assert_eq!(
        fs::read(&note).unwrap(),
        before_links,
        "following a mention keeps Undo"
    );
    let time = |shell: &mut Shell, event: usize, clock: &str| {
        shell.expect_text(crate::gui::harness::Query::under(
            format!("timeline-row-{}", now[event].id),
            clock,
        ))
    };
    let rest_start = time(&mut shell, 1, "00:00");
    let travel_start = time(&mut shell, 2, "08:00");
    assert!(
        rest_start.right() == travel_start.right() && rest_start.bottom() < travel_start.top(),
        "the next event starts eight hours later in the same column"
    );
    // Alternate between the same two rows. Neither navigating to an event nor reading
    // it should require a second click or move the list.
    let targets = [&now[2], &now[1]].map(|event| {
        let row = format!("id:timeline-row-{}", event.id);
        let at = shell.expect_bounds(&row, "the session’s event").center();
        (event, at)
    });
    for (event, at) in targets.into_iter().cycle().take(20) {
        shell.click_at(at);
        let link = shell.expect_bounds("Open this session", "one press opens the source");
        let title = shell.expect_bounds("Title", "the event title");
        assert!(
            selected(&mut shell).as_deref() == Some(event.id.as_str())
                && link.top() >= title.bottom()
                && shell.read_root_window(|root, window, _| root
                    .pages
                    .timeline
                    .list
                    .focused(window))
                && shell.read(|root| root.pages.timeline.form.offset().y) == px(0.0),
            "one click reads {} with the source below Title and focus in the list",
            event.title
        );
    }
    shell.click("Rests");
    assert_eq!(
        selected(&mut shell),
        Some(rest.id.clone()),
        "the rest stays open"
    );
    assert!(processed(&mut shell), "the rail still says Processed");
    shell.capture("session-notes__21-timeline-filtered__1200x800");
    // The receipt counts only session notes, even with another reference in World.
    fs::write(
        shell.campaign().path.join("Mill.md"),
        format!("# Mill\n\n[[Timeline#^{}|The mill]]\n", rest.id),
    )
    .unwrap();
    shell.update_app(|app| app.lookup.refresh());
    shell.click_through(&["All", "More actions for Rest at the mill", "Delete event"]);
    assert_eq!(
        shell.read(|root| root.pages.timeline.list.active(3)),
        Some(1),
        "the journey takes the deleted rest’s place"
    );
    shell.capture("session-notes__22-timeline-removed__1200x800");
    assert!(shell.has_text(|words| words.contains("1 session note still links to it")));
    // A change to How long moves the following event to another day without a change
    // of kind. Place after must show that day before the draft is saved.
    let remaining = events(&mut shell);
    shell.update(|root, _, cx| {
        root.app.timeline_page.select(Some(remaining[1].id.clone()));
        cx.notify();
    });
    shell.click("How long");
    shell.press("ctrl-a");
    shell.type_text("1 day");
    let label = shell.read(|root| super::pickers::event_words(root, &remaining[2].id));
    assert!(
        label
            .as_deref()
            .is_some_and(|words| words.contains("Day 2")),
        "Place after follows a change of duration across midnight: {label:?}"
    );

    let tail = format!("id:timeline-row-{}", remaining[2].id);
    let bottom = shell.expect_unclipped(&tail).bottom();
    assert!(
        shell.has_text(|words| words.contains("Day 2")),
        "the next day has no heading"
    );
    shell.type_in("Search the timeline", "Day 2");
    shell.press("down enter");
    assert_eq!(
        selected(&mut shell).as_deref(),
        Some(remaining[2].id.as_str())
    );
    shell.expect_unclipped(&tail);
    assert!(bottom > px(0.));
    shell.click("Clear timeline search");

    // Choosing a dated session for play does not rewrite its note.
    shell.click_through(&["id:nav-Session", "Edit date"]);
    shell.replace_in("Date", "2020-01-01");
    shell.click("Save session");
    let path = crate::gui::pages::sessions::tests::session_file(&mut shell);
    let before = fs::read(&path).unwrap();
    shell.click_through(&["id:nav-Timeline", "Play this one"]);
    shell.settle();
    assert_eq!(
        shell.update_app(|app| app.sessions.gv_explicit_play()),
        session
    );
    assert!(!shell.has_target("Play this one"));
    assert_eq!(fs::read(&path).unwrap(), before);

    // A day number and an untitled event's kind both supply link labels.
    let (day, travel, number) = shell.update_app(|app| {
        let book = &mut app.timeline;
        let day = book.add(Kind::Day, None);
        let travel = book.add(Kind::Travel, None);
        let number = book.shape().days()[book.position(&day).unwrap()];
        let words = format!("[[Timeline#^{day}|Day {number}]] and [[Timeline#^{day}|Market day]] and [[Timeline#^{travel}|Travel]]");
        app.sessions.gv_note_set(&words);
        app.sessions.flush();
        let earlier = book.add(Kind::Day, None);
        book.place_with_undo(&earlier, &crate::timeline::Place::Start).unwrap();
        book.edit_event(&travel, |event| event.kind = Kind::Event);
        (day, travel, number)
    });
    let original = fs::read_to_string(&path).unwrap();
    let old = format!("Day {number}");
    let new = format!("Day {}", number + 1);
    for (target, from, to) in [
        (day, old.as_str(), new.as_str()),
        (travel, "Travel", "Major event"),
    ] {
        shell.update_and_notify(|root| root.app.timeline_page.select(Some(target.clone())));
        assert!(shell.has_target("Update 1 link"), "offer to change {from}");
        shell.click("Update 1 link");
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            original.replace(&format!("|{from}]]"), &format!("|{to}]]")),
            "change only the generated {from} label"
        );
        shell.click("Undo link update");
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            original,
            "restore the {from} link and custom alias"
        );
    }
}

#[test]
fn add_to_keeps_the_live_session() {
    use crate::gui::pages::sessions::tests::{new_session, new_session_on_page};

    const ADD_TO: &str = "Session for new events";
    for (width, height) in [(960, 1080), (1200, 800), (1920, 1080)] {
        let mut shell = Shell::sized("timeline-live", Seed::Campaign, width as f32, height as f32);
        new_session_on_page(&mut shell, "Harbor");
        let other = shell.read_app(|app| app.sessions.selected().unwrap());
        new_session(&mut shell, "Watch");
        let playing = shell.read_app(|app| app.sessions.selected().unwrap());
        assert_ne!(playing, other);
        shell.click_through(&["Play session", "id:nav-Timeline"]);
        first_day(&mut shell);

        // A manual entry can belong to an earlier session, even during a recording.
        let try_switch = |shell: &mut Shell| {
            for destination in [Some(other), None] {
                shell.update_and_notify(|root| root.app.sessions.send_next_event_to(destination));
                assert_eq!(
                    shell.update_app(|app| app.sessions.timeline_destination()),
                    destination
                );
                assert_eq!(shell.read_app(|app| app.sessions.current()), Some(playing));
                assert_eq!(
                    shell.update_app(|app| app.sessions.gv_explicit_play()),
                    Some(playing)
                );
            }
        };
        shell.type_in(ADD_TO, "harbor");
        shell.expect_bounds(
            "Session for new events choices",
            "the picker opened before recording",
        );
        shell.update_and_notify(|root| {
            let app = &mut root.app;
            app.processing.simulate_input("table.mic");
            app.sessions.gv_ask_to_record();
            let shown = app.sessions.record_request(&app.processing).unwrap();
            app.sessions
                .gv_start_recording(&app.processing, &shown, playing);
        });
        assert!(shell.read_app(|app| app.sessions.recording()));
        shell.expect_unclipped("Session for new events choices");
        shell.capture(&format!("timeline-live__01-recording__{width}x{height}"));
        shell.press("enter");
        assert_eq!(
            shell.update_app(|app| app.sessions.timeline_destination()),
            Some(other)
        );
        shell.screen_reader();
        let clock = shell.read_app(|app| app.sessions.recording_detail().unwrap());
        assert!(
            shell.accessible("Link", &clock)["description"]
                .as_str()
                .unwrap()
                .contains("Session 2: Watch"),
            "the rail names Watch while filing to Harbor"
        );
        try_switch(&mut shell);
        shell.update_and_notify(|root| {
            root.app
                .sessions
                .simulate_recorder_health(crate::recording::Health::Silent)
        });
        assert!(
            shell.accessible("Link", "Recording silence")["description"]
                .as_str()
                .unwrap()
                .contains("Session 2: Watch"),
            "the silent rail names Watch with no destination"
        );

        // Filing an individual event and filtering the list remain independent of Add to.
        shell.type_in("Session of this event", "harbor");
        shell.press("enter");
        assert_eq!(events(&mut shell)[0].own_session(), Some(other));
        if shell.has_target("All events") {
            shell.click("All events");
        }
        shell.type_in("Show one session", "harbor");
        shell.press("enter");
        assert_eq!(
            shell.read_app(|app| app.timeline_page.list_filters().session),
            Some(crate::timeline::page::Session::Named(other))
        );
        assert_eq!(shell.read_app(|app| app.sessions.current()), Some(playing));
        shell.click_through(&["Show one session", "All sessions"]);
        shell.update_and_notify(|root| root.app.sessions.gv_stop_recording(&root.ctx));
        assert!(!shell.read_app(|app| app.sessions.recording()));

        // Resume and an earlier pick reach the app in the same frame, after the polls.
        shell.update_and_notify(|root| {
            let app = &mut root.app;
            let paused = app
                .encounters
                .paused_run()
                .expect("the campaign's paused fight");
            app.sessions.wants_saved_run = Some(paused.path.clone());
            app.sessions.send_next_event_to(Some(other));
        });
        assert_eq!(shell.page(), crate::Page::Run);
        assert_eq!(shell.read_app(|app| app.sessions.current()), Some(playing));
        shell.click_through(&["id:nav-Timeline", ADD_TO]);
        shell.expect_unclipped("Session for new events choices");
        assert_eq!(
            shell.update_app(|app| app.sessions.timeline_destination()),
            Some(playing),
            "leaving Timeline cleared only the manual destination"
        );
        shell.capture(&format!("timeline-live__02-fight__{width}x{height}"));
        shell.press("escape");
        try_switch(&mut shell);
        let (run, turn) = shell.read_run(|run| (run.id(), run.current()));
        shell.click("id:run-strip-next-turn");
        assert_ne!(shell.read_run(|run| run.current()), turn);
        let fight = events(&mut shell)
            .into_iter()
            .find(|e| e.run == Some(run))
            .unwrap();
        assert!(fight.is_in(Some(playing)) && !fight.is_in(Some(other)));

        shell.click_through(&["Back to fight", "Pause fight"]);
        if shell.has_target("Close now") {
            shell.click("Close now");
        }
        shell.click("id:nav-Timeline");
        shell.type_in(ADD_TO, "harbor");
        shell.press("enter");
        assert_eq!(shell.read_app(|app| app.sessions.current()), Some(playing));
        assert_eq!(
            shell.update_app(|app| app.sessions.timeline_destination()),
            Some(other)
        );
        if shell.has_target("Record fight") {
            shell.click("Record fight");
        } else {
            shell.click_through(&["More actions for adding events", "Record fight"]);
        }
        let id = selected(&mut shell).unwrap();
        assert_eq!(
            events(&mut shell)
                .iter()
                .find(|e| e.id == id)
                .unwrap()
                .own_session(),
            Some(other)
        );
        assert_eq!(
            shell.update_app(|app| app.sessions.timeline_destination()),
            Some(other),
            "a second historical entry belongs to the same session"
        );
        shell.click("Add Day");
        let second = selected(&mut shell).unwrap();
        assert_eq!(
            events(&mut shell)
                .iter()
                .find(|event| event.id == second)
                .unwrap()
                .own_session(),
            Some(other)
        );
        assert!(shell.shows_text("Until you leave Timeline"));
        shell.click("Use playing session");
        assert_eq!(
            shell.update_app(|app| app.sessions.timeline_destination()),
            Some(playing)
        );
        shell.update_and_notify(|root| root.app.timeline_page.select(Some(id.clone())));
        assert_eq!(
            shell.update_app(|app| app.sessions.gv_explicit_play()),
            Some(playing)
        );
        shell.update_and_notify(|root| {
            root.app.timeline.edit_event(&id, |event| {
                event.record_play(Some(playing), 1);
            });
        });
        assert!(shell.shows_text("Started in"));
        assert!(
            shell.has_text(|words| words.starts_with("Continued in ") && words.contains("Watch"))
        );
        shell.expect_bounds("Open this session", "the first session has its own link");
        shell.click_through(&[ADD_TO, "No session"]);
        assert_eq!(
            shell.update_app(|app| app.sessions.timeline_destination()),
            None
        );
        assert_eq!(shell.read_app(|app| app.sessions.current()), Some(playing));
    }

    // Without an explicit Play, renumbering a note during a fight must not
    // file the next turn under a different session.
    let mut shell = Shell::new("timeline-live-rescan", Seed::Campaign);
    new_session_on_page(&mut shell, "Harbor");
    let harbor = shell.read_app(|app| app.sessions.gv_selected_note().unwrap().clone());
    new_session(&mut shell, "Watch");
    let watch = shell.read_app(|app| app.sessions.gv_selected_note().unwrap().clone());
    shell.update_and_notify(|root| {
        let app = &mut root.app;
        let paused = app.encounters.paused_run().unwrap();
        app.sessions.wants_saved_run = Some(paused.path.clone());
    });
    shell.click("id:nav-Timeline");
    let (run, turn) = shell.read_run(|run| (run.id(), run.current()));
    crate::sessions::update_details(
        &harbor,
        &harbor.title,
        &harbor.date,
        30,
        &shell.campaign().name,
    )
    .unwrap();
    shell.update_and_notify(|root| root.app.sessions.refresh());
    assert_eq!(
        shell.read_app(|app| app.sessions.gv_notes()[0].id),
        harbor.id
    );
    shell.click("id:run-strip-next-turn");
    assert_ne!(shell.read_run(|run| run.current()), turn);
    let fight = events(&mut shell)
        .into_iter()
        .find(|e| e.run == Some(run))
        .unwrap();
    assert!(fight.is_in(Some(watch.id)) && !fight.is_in(Some(harbor.id)));

    // A temporary absence during sync does not make Harbor the live owner.
    let aside = watch.path.with_extension("away");
    fs::rename(&watch.path, &aside).unwrap();
    shell.update_and_notify(|root| root.app.sessions.refresh());
    assert_eq!(shell.read_app(|app| app.sessions.current()), None);
    assert_eq!(shell.update_app(|app| app.sessions.gv_list_playing()), None);
    fs::rename(&aside, &watch.path).unwrap();
    shell.update_and_notify(|root| root.app.sessions.refresh());
    assert_eq!(shell.read_app(|app| app.sessions.current()), Some(watch.id));
    assert_eq!(shell.read_app(|app| app.sessions.chosen_session()), None);
    shell.click_through(&["Back to fight", "Pause fight"]);
    if shell.has_target("Close now") {
        shell.click("Close now");
    }
    assert_eq!(shell.read_app(|app| app.sessions.current()), Some(watch.id));

    // The same sync gap between fights must keep the owner, too.
    fs::rename(&watch.path, &aside).unwrap();
    shell.update_and_notify(|root| root.app.sessions.refresh());
    assert_eq!(shell.read_app(|app| app.sessions.current()), None);
    shell.click("DM screen");
    shell.expect_unclipped("End play");
    shell.press("ctrl-j");
    assert!(!shell.read_app(|app| app.sessions.gv_panel_takes_words()));
    shell.press("escape");
    fs::rename(&aside, &watch.path).unwrap();
    shell.update_and_notify(|root| root.app.sessions.refresh());
    assert_eq!(
        shell.update_app(|app| app.sessions.gv_played()),
        Some(watch.id)
    );

    // Recording without Play: opening tomorrow's draft must not move tonight's
    // events or quick notes, even when the DM deliberately chose No session.
    for unassigned in [false, true] {
        let mut shell = Shell::new("timeline-recording-prep", Seed::Campaign);
        new_session_on_page(&mut shell, "Tonight");
        let tonight = shell.selected_session().unwrap();
        if unassigned {
            shell.click_through(&["id:nav-Timeline", ADD_TO, "No session", "id:nav-Session"]);
        }
        let destination = Some(tonight);
        shell.update_app(|app| app.processing.simulate_input("table.mic"));
        shell.click_through(&["Record", "Start recording"]);
        assert_eq!(shell.read_app(|app| app.sessions.current()), destination);
        assert_eq!(
            shell.update_app(|app| app.sessions.gv_explicit_play()),
            destination
        );
        new_session(&mut shell, "Tomorrow");
        assert_ne!(shell.selected_session().unwrap(), tonight);
        assert!(shell.read_app(|app| app.sessions.recording()));
        assert_eq!(shell.read_app(|app| app.sessions.current()), destination);
        shell.click("id:nav-Timeline");
        first_day(&mut shell);
        assert_eq!(events(&mut shell)[0].own_session(), destination);
        shell.press("ctrl-j");
        assert!(shell.notes_open());
        assert_eq!(
            shell.read_app(|app| app.sessions.gv_panel_takes_words()),
            destination.is_some()
        );
        assert_eq!(shell.selected_session(), destination);
        shell.update_and_notify(|root| root.app.sessions.gv_stop_recording(&root.ctx));
        assert_eq!(
            shell.update_app(|app| app.sessions.gv_played()),
            destination,
            "Stop recording keeps the session in play"
        );
        assert_eq!(
            shell.read_app(|app| app.sessions.chosen_session()),
            None,
            "the manual Timeline choice never replaces the live destination"
        );
    }
}

/// The two links under a Timeline warning both belong to its file, even after a sync.
#[test]
fn a_copy_disappears_before_its_file_links_are_pressed() {
    for (width, height) in [(1200, 800), (960, 640)] {
        let mut shell = Shell::sized("timeline-copy", Seed::Campaign, width as f32, height as f32);
        shell.click("Timeline");
        let copy = shell.read_app(|app| app.timeline.path().unwrap().with_file_name("A & B.md"));
        let marker = "timeline_version: 2";
        fs::write(&copy, marker).unwrap();
        shell.update_app(|app| app.timeline.reload());
        let show = "Show file: A & B.md";
        let edit = "Edit in Obsidian: A & B.md";
        shell.expect_bounds(show, "the copy has its own file line");
        for link in [edit, show] {
            fs::remove_file(&copy).unwrap();
            shell.click(link);
            assert!(
                shell.read(|root| root.opened_files.is_empty())
                    && shell.shows_text("A & B.md is gone. Nothing to compare.")
                    && shell.shows_text(&copy.display().to_string()),
                "{link} must refuse the missing copy by name"
            );
            shell.expect_no_target(show, "the stale comparison closed immediately");
            assert!(!shell.has_text(|text| text.contains("Another timeline file exists.")));
            if link == edit {
                shell.click("Dismiss file warning");
                assert!(
                    !shell.shows_text("A & B.md is gone. Nothing to compare."),
                    "dismissed"
                );
                fs::write(&copy, marker).unwrap();
                shell.update_app(|app| app.timeline.reload());
            }
        }
        shell.capture(&format!("timeline-copy__missing__{width}x{height}"));
        fs::write(&copy, marker).unwrap();
        shell.update_app(|app| app.timeline.reload());
        shell.click_through(&[edit, show]);
        assert_eq!(
            shell.read(|root| root.opened_files.clone()),
            [
                crate::design::outcome::obsidian_url(&copy),
                crate::design::outcome::file_url(&copy).unwrap()
            ],
            "each link opens the restored copy in its own app"
        );
    }
}

/// The file changed under an edit of the same event: the draft beside the file, aligned, the
/// differing line marked (`kit::DraftComparison`), until the DM chooses. A later change of the
/// file shows in the comparison.
#[test]
fn a_disk_conflict_compares_the_draft_and_the_file() {
    let mut shell = Shell::new("timeline-conflict", Seed::Campaign);
    shell.click("Timeline");
    first_day(&mut shell);
    shell.type_in("Add long rest to Timeline", "Rest at the mill");
    shell.press("ctrl-s");
    let path = shell.read_app(|app| app.timeline.path().map(|p| p.to_path_buf()));
    let path = path.expect("a Timeline file");
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("Rest at the mill"));
    // A write that fails stays failed through a capture: the capture tries no save the app's
    // timer would not make, and the DM's Ctrl+S is the retry.
    use std::os::unix::fs::PermissionsExt;
    let folder = path.parent().unwrap().to_path_buf();
    let open = fs::metadata(&folder).unwrap().permissions();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o555)).unwrap();
    shell.type_in("Where", "Old mill");
    shell.press("ctrl-s");
    fs::set_permissions(&folder, open).unwrap();
    let failed = |shell: &mut Shell| shell.read_app(|app| app.timeline.not_saved());
    assert!(failed(&mut shell), "the write failed");
    shell.capture("timeline-conflict__00-write-failed__1200x800");
    assert!(shell.read_app(|app| app.blocked_switch().unwrap().contains("Timeline")));
    shell.click_through(&["Library", "Timeline not saved"]);
    assert_eq!(shell.page(), crate::Page::Timeline);
    assert!(failed(&mut shell));
    let error = shell.read_app(|app| app.timeline.error.as_ref().unwrap().message.clone());
    assert_eq!(
        shell
            .visible_words()
            .filter(|line| line.contains(&error))
            .count(),
        1,
        "the full save error appears once, with the retry"
    );
    shell.expect_bounds("Try to save again", "retry in the list footer");
    assert!(
        failed(&mut shell),
        "the capture left the failure for the DM"
    );
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        saved,
        "the capture wrote nothing"
    );
    shell.press("ctrl-k");
    shell.capture("timeline-conflict__01-write-failed-beside-lookup__1200x800");
    shell.click("Close Lookup");
    shell.press("ctrl-s");
    assert!(!failed(&mut shell), "Ctrl+S tried again");
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("Old mill"), "and saved the words");
    // The DM renames the rest, and Obsidian renames it too before the DM saves. The outside
    // write comes after the DM's typing: written before it, the file watcher can take the
    // outside name first (no conflict, the DM then edits the newer name), and the test would
    // depend on when the watcher runs.
    shell.replace_in("Title", "Rest at the old mill");
    fs::write(
        &path,
        saved.replace("Rest at the mill", "Rest by the river"),
    )
    .unwrap();
    shell.press("ctrl-s");
    let safe = shell.expect_unclipped("Use disk version");
    let replace = shell.expect_unclipped("Overwrite with my draft…");
    assert!(safe.top() < replace.top() || safe.left() < replace.left());
    assert!(shell.has_text(|words| words.contains("You can undo the reload.")));
    // The rail says it in words its column holds (as `Notes changed`); the hover has them all.
    let names = crate::gui::kit::probe::names();
    assert!(
        names.iter().any(|name| name == "Timeline changed")
            && !names.iter().any(|name| name == "Timeline changed on disk"),
        "the rail's short words: {names:?}"
    );
    shell.capture("timeline__02-disk-conflict__1200x800");
    let texts = |shell: &mut Shell| {
        shell.read(|root| {
            root.pages
                .timeline
                .comparison
                .as_ref()
                .and_then(|kept| kept.review.shown().ok())
                .map(|shown| {
                    let (draft, disk) = shown.texts();
                    (draft.to_string(), disk.to_string())
                })
        })
    };
    assert!(
        !shell.has_target("Next difference")
            && texts(&mut shell).is_some_and(|(draft, disk)| {
                draft.contains("Rest at the old mill") && disk.contains("Rest by the river")
            }),
        "one change, in the shared comparison"
    );
    // The outside edit lands just before the click. It must not become the
    // baseline of the Overwrite the DM pressed on the previous comparison.
    shell.click("Overwrite with my draft…");
    assert!(shell.has_text(|words| words.contains("You cannot undo this.")));
    shell.click("Cancel");
    assert!(shell.read_app(|app| app.timeline.conflict()));
    shell.click("Overwrite with my draft…");
    let at = shell.expect_unclipped("Overwrite with my draft").center();
    let now = fs::read_to_string(&path).unwrap();
    let ford = now.replace("Rest by the river", "Rest by the ford");
    assert_ne!(now, ford);
    fs::write(&path, &ford).unwrap();
    shell.click_at(at);
    assert_eq!(fs::read_to_string(&path).unwrap(), ford);
    assert!(shell.read_app(|app| app.timeline.conflict()));
    assert!(
        texts(&mut shell).is_some_and(|(draft, disk)| {
            draft.contains("Rest at the old mill") && disk.contains("Rest by the ford")
        }),
        "the comparison reads the file again once it changed"
    );
    let (approved, _) = texts(&mut shell).unwrap();
    shell.expect_no_target(
        "Overwrite with my draft",
        "a changed file requires fresh confirmation",
    );
    shell.click_through(&["Overwrite with my draft…", "Overwrite with my draft"]);
    assert_eq!(fs::read_to_string(&path).unwrap(), approved);
    assert!(!shell.read_app(|app| app.timeline.unsaved()));
}

/// T11.2: an event added with the buttons opens with its Title taking the keyboard; its rest
/// ruling changes with Undo; Remove has one Undo; a filter shows how many events show; Ctrl+S
/// saves what was typed.
#[test]
fn add_name_rule_remove_and_save() {
    let mut shell = Shell::new("timeline-events", Seed::Campaign);
    crate::gui::pages::sessions::tests::new_session_on_page(&mut shell, "Camp");
    shell.click("Timeline");
    assert_eq!(shell.page(), crate::Page::Timeline);
    shell.capture("timeline__01-empty__1200x800");
    first_day(&mut shell);
    let before = events(&mut shell).len();
    let day = events(&mut shell)[0].id.clone();
    shell.right_click(&format!("id:timeline-row-{day}"));
    shell.click("Copy link · Splat only");
    assert!(
        shell.shows_text("Copied · Splat only"),
        "the Day receipt keeps its link scope"
    );
    shell.click_through(&["Session for new events", "No session"]);
    shell.click("Add long rest to Timeline");
    let now = events(&mut shell);
    assert_eq!(now.len(), before + 1);
    let rest = now.last().unwrap().clone();
    assert_eq!(rest.kind, Kind::LongRest);
    assert!(!rest.restores && rest.own_session().is_none());
    shell.expect_no_target(
        "Count for starting HP",
        "an unassigned rest cannot supply HP",
    );
    assert!(
        !shell
            .has_text(|line| line.contains("Everyone starts the next fight at full HP in Splat."))
    );
    assert_eq!(
        selected(&mut shell),
        Some(rest.id.clone()),
        "the new event opens"
    );
    shell.expect_bounds("Undo add Long rest", "its result has its Undo");
    assert!(shell.has_text(|line| {
        line.contains("This rest has no session, so it does not change starting HP.")
    }));
    assert!(!shell.has_text(|line| line.contains("Assign a session")));
    // The Title has the keyboard.
    shell.type_text("Rest at the mill");
    shell.press("enter");
    assert!(shell.read_root_window(|root, window, _| root.pages.timeline.list.focused(window)));
    let title = |shell: &mut Shell| {
        shell.read_app(|app| {
            app.timeline
                .events()
                .iter()
                .find(|e| e.id == rest.id)
                .map(|e| e.title.clone())
        })
    };
    assert_eq!(title(&mut shell).as_deref(), Some("Rest at the mill"));
    shell.expect_no_target(
        "Undo add Day 1",
        "editing the rest cannot revive the Day receipt",
    );
    shell.click("1 older result");
    shell.expect_bounds("Undo add Day 1", "the older day retains its Undo");
    shell.click("1 older result");
    shell.type_in("Session of this event", "Camp");
    shell.press("enter");

    // The ruling and its Undo.
    let restores = |shell: &mut Shell| {
        shell.read_app(|app| {
            app.timeline
                .events()
                .iter()
                .find(|e| e.id == rest.id)
                .is_some_and(|e| e.restores)
        })
    };
    assert!(!restores(&mut shell), "assigning a session does not opt in");
    shell.click("Count for starting HP");
    assert!(restores(&mut shell));
    shell.click("Ignore for starting HP");
    assert!(!restores(&mut shell));
    let rule = shell.expect_unclipped("Count for starting HP");
    let undo = shell.expect_unclipped("Undo change to starting HP");
    assert!(
        undo.left()
            > shell
                .expect_unclipped("Resize timeline details column")
                .right()
    );
    assert!(
        rule.bottom()
            < shell
                .expect_bounds("Notes on this event", "the event notes")
                .top()
    );
    shell.press("ctrl-z");
    assert!(restores(&mut shell), "Ctrl+Z in the form undoes the ruling");
    shell.click("Ignore for starting HP");
    shell.capture("session-plan__33-timeline-rest-ruling-off__1200x800");
    shell.click("Undo change to starting HP");
    assert!(restores(&mut shell), "Undo puts the ruling back");

    // Remove and its Undo.
    shell.click("More actions for Rest at the mill");
    shell.click("Delete event");
    assert!(title(&mut shell).is_none(), "the event is gone");
    assert_eq!(selected(&mut shell), None);
    assert_eq!(
        shell.read(|root| root.pages.timeline.list.active(1)),
        Some(0),
        "deleting the last event leaves the day active"
    );
    assert!(shell.read_root_window(|root, window, _| root.pages.timeline.list.focused(window)));
    shell.click("Undo delete Rest at the mill");
    assert_eq!(
        selected(&mut shell),
        Some(rest.id.clone()),
        "Undo reopens the deleted event"
    );
    assert_eq!(title(&mut shell).as_deref(), Some("Rest at the mill"));

    // The list's keys (`kit::Keys`): Down, Down and Enter open the second row's event, known by
    // its id. Shift+F10 opens that row's menu with its first item (Copy link) on the keyboard,
    // and Enter copies the row's link. A right-click on the first row opens the same menu there.
    // Delete removes the active row's event (the first), and the open one stays open; its Undo
    // puts it back.
    let rows = shell.update(|root, _, _| {
        let view = root.app.timeline_page.view(&root.app.timeline);
        let days = crate::timeline::day_numbers(root.app.timeline.events());
        view.rows
            .iter()
            .map(|&index| {
                let event = &root.app.timeline.events()[index];
                (
                    event.id.clone(),
                    crate::timeline::reference(event, days[index]),
                    event.label(days[index]),
                )
            })
            .collect::<Vec<_>>()
    });
    shell.update(|root, window, cx| {
        root.app.timeline_page.select(None);
        let list = root.pages.timeline.list.focus_handle(cx, true);
        window.focus(&list, cx);
        cx.notify();
    });
    shell.press("down down enter");
    assert_eq!(
        selected(&mut shell),
        Some(rows[1].0.clone()),
        "Enter opened row 2"
    );
    shell.press("shift-f10");
    shell.expect_bounds("Delete event", "the row’s menu is open");
    shell.press("enter");
    let clipboard = shell.clipboard_text();
    assert_eq!(
        clipboard,
        Some(rows[1].1.clone()),
        "Copy link had the keyboard"
    );
    shell.expect_no_target("Delete event", "the choice closed the menu");
    assert!(
        shell.shows_text("Copied"),
        "the event shows the common copy receipt"
    );
    shell.update(|root, window, cx| {
        let list = root.pages.timeline.list.focus_handle(cx, true);
        window.focus(&list, cx);
    });
    shell.press("alt-up");
    assert_eq!(
        events(&mut shell)[0].id,
        rows[1].0,
        "Alt+Up moves just this event"
    );
    shell.click(&format!("Undo move {}", rows[1].2));
    assert_eq!(events(&mut shell)[1].id, rows[1].0);
    shell.right_click(&format!("id:timeline-row-{}", rows[0].0));
    shell.expect_bounds("Delete event", "a right-click opens the row’s menu");
    shell.press("escape");
    shell.expect_no_target("Delete event", "Escape closed it");
    let first = rows[0].0.clone();
    let gone = move |shell: &mut Shell| {
        let first = first.clone();
        shell.read(move |root| root.app.timeline.events().iter().all(|e| e.id != first))
    };
    shell.update(|root, window, cx| {
        let list = root.pages.timeline.list.focus_handle(cx, true);
        window.focus(&list, cx);
    });
    shell.press("delete");
    assert!(gone(&mut shell), "Delete removed the active row’s event");
    assert_eq!(
        shell.read(|root| root.pages.timeline.list.active(1)),
        Some(0)
    );
    assert_eq!(
        selected(&mut shell),
        Some(rows[1].0.clone()),
        "the open event stays open"
    );
    shell.click(&format!("Undo delete {}", rows[0].2));
    assert!(!gone(&mut shell), "its Undo puts it back");

    // A filter: the header says how many show.
    shell.click("Days");
    let shown = shell.update_app(|app| app.timeline_page.header_context(&app.timeline));
    assert!(shown.contains(" of "), "{shown}");
    shell.click("All");

    // Issue #513: under a modal (an open menu), Ctrl+S saves nothing.
    let path = shell.read_app(|app| app.timeline.path().map(|p| p.to_path_buf()));
    let path = path.expect("a Timeline file");
    let rest_id = rest.id.clone();
    shell.update_and_notify(|root| {
        if let Some(event) = root.app.timeline.event_mut(&rest_id) {
            event.title = "Rest at the old mill".to_owned();
        }
        root.app.timeline.touch();
        root.app.timeline_page.select(Some(rest_id.clone()));
    });
    shell.click("More actions for Rest at the old mill");
    assert!(
        shell.read_root_window(crate::gui::SplatRoot::modal_open),
        "the menu is open"
    );
    shell.press("ctrl-s");
    let saved = fs::read_to_string(&path).unwrap_or_default();
    assert!(
        !saved.contains("Rest at the old mill"),
        "under a modal, Ctrl+S saves nothing: {saved}"
    );
    shell.press("escape");
    // Issue #1155: while its words wait for the save, the event's row and its title show the
    // mark, from one answer (`Book::event_unsaved`); no other event's row has it. Ctrl+S
    // clears both.
    let marked = |shell: &mut Shell| {
        let row = shell
            .bounds(&format!("id:timeline-row-{rest_id}"))
            .expect("the event's row");
        crate::gui::kit::probe::find_all("Unsaved")
            .iter()
            .any(|mark| row.contains(&mark.center()))
    };
    let title = |shell: &mut Shell| {
        shell
            .bounds(&format!("id:timeline-event-{rest_id}-unsaved"))
            .is_some()
    };
    assert!(marked(&mut shell), "the row has the mark");
    assert!(title(&mut shell), "the title has the mark");
    assert_eq!(
        crate::gui::kit::probe::find_all("Unsaved").len(),
        2,
        "only the edited event's row and title have the mark"
    );

    // Ctrl+S saves now.
    shell.press("ctrl-s");
    let saved = fs::read_to_string(&path).unwrap_or_default();
    assert!(saved.contains("Rest at the old mill"), "{saved}");
    assert!(
        !marked(&mut shell) && !title(&mut shell),
        "the save clears the row's mark and the title's"
    );

    // The open event's column (`timeline_detail_panel`): a drag of its edge moves it, the width is
    // kept for the next start, and Home on its splitter gives the natural width back.
    let splitter = "Resize timeline details column";
    let kept = |shell: &mut Shell| {
        shell.read(|root| root.app.ui_store.saved_width("timeline_detail_panel"))
    };
    let edge = shell.expect_bounds(splitter, "the open event’s splitter");
    let natural = edge.center().x;
    shell.drag(edge.center(), point(natural - px(60.0), edge.center().y));
    let dragged = kept(&mut shell).expect("the dragged width is kept");
    let mut shell = shell.reopen("timeline-events");
    assert_eq!(
        kept(&mut shell),
        Some(dragged),
        "a new start reads the kept width"
    );
    shell.click("Timeline");
    shell.update_and_notify(|root| root.app.timeline_page.select(Some(rest_id.clone())));
    let edge = shell.expect_bounds(splitter, "the open event’s splitter");
    assert!(
        (f32::from(natural - edge.center().x) - 60.0).abs() <= 1.0,
        "after a new start the column has the dragged width: its edge at {:?}, natural {natural:?}",
        edge.center().x
    );
    shell.click_at(edge.center());
    shell.press("home");
    assert_eq!(kept(&mut shell), None, "Home forgets the kept width");
    let edge = shell.expect_bounds(splitter, "the open event’s splitter");
    assert_eq!(
        edge.center().x,
        natural,
        "Home gives the natural width back"
    );
}

#[test]
fn recording_a_rest_leaves_room_to_read_its_session() {
    let views = crate::gui::harness::layout(
        "timeline-record-rest",
        Seed::Campaign,
        |shell| {
            crate::gui::pages::sessions::tests::new_session_on_page(shell, "Camp");
            let session = shell.selected_session().unwrap();
            shell.update_and_notify(|root| {
                for _ in 0..80 {
                    root.app.timeline.add(Kind::Travel, Some(session));
                }
                root.app.sessions.send_next_event_to(Some(session));
            });
            shell.click_through(&["id:nav-Timeline", "Add long rest to Timeline"]);
            shell.scroll_into_view("Count for starting HP");
        },
        |shell| {
            shell.expect_unclipped("Add long rest to Timeline");
            shell.expect_unclipped("Count for starting HP");
            let rest_id = selected(shell).expect("the recorded rest is open");
            shell.expect_unclipped(&format!("id:timeline-row-{rest_id}"));
            assert!(
                shell.has_text(|text| text.starts_with("At top · Session ")),
                "the first session label scrolled away, so the header must carry it"
            );
            let title = shell.expect_unclipped("Title");
            let rows = shell.whole_rows("timeline-row-t-");
            assert!(rows > 0);
            (title.size.width, rows)
        },
    );
    assert!(views.minimum.1 < views.narrow.1);
    assert!(views.compact.1 < views.desktop.1 && views.desktop.1 < views.tall.1);
    assert!(views.narrow.0 < views.desktop.0);
    assert!(views.full_4k.0 >= views.tall.0 && views.full_4k.1 >= views.tall.1);
}

/// Wide rows can show a preview without changing their height. A long note takes the
/// extra height of the detail pane, while the empty editor still starts at three lines.
#[test]
fn timeline_note_room() {
    let views = crate::gui::harness::layout(
        "timeline-note-room",
        Seed::Campaign,
        |shell| {
            shell.click("Timeline");
            first_day(shell);
            shell.click("Add long rest to Timeline");
            shell.update_and_notify(|root| {
                let app = &mut root.app;
                let id = app.timeline_page.selected.clone().unwrap();
                app.timeline.edit_event(&id, |event| {
                    event.title = "Night watch".into();
                    event.notes = "- A watch by the [[Well of gravel|well]].\n".repeat(100);
                });
            });
        },
        |shell| {
            let id = selected(shell).unwrap();
            let row = format!("id:timeline-row-{id}");
            let width = shell.expect_unclipped(&row).size.width;
            assert!(
                !shell.read(|root| root.pages.timeline.list.scroll().is_scrollable()),
                "the two events fit without a scrollbar"
            );
            let form = shell.expect_unclipped("Notes on this event");
            assert!(form.size.height >= crate::gui::theme::Type::Prose.line_px() * 3.);
            shell.expect_unclipped("Close details");
            shell.expect_unclipped("Title");
            assert!(
                !shell.shows_text("Long rest · Night watch"),
                "the heading repeats the visible title"
            );
            let rows = shell.whole_rows("timeline-row-t-");
            let ledger = shell.expect_unclipped(&row);
            let preview = shell.texts().iter().any(|(words, bounds)| {
                words == "A watch by the well." && ledger.contains(&bounds.center())
            });
            // One wheel movement over the form reaches the whole picker.
            let at = shell.scroll_into_view("Where");
            shell.scroll(
                at,
                gpui::ScrollDelta::Pixels(point(px(0.), px(-160.))),
                gpui::Modifiers::default(),
            );
            shell.expect_unclipped("Place this event after");
            shell.click("Close details");
            let full = shell.expect_unclipped(&row).size.width;
            (
                form.size.height,
                width,
                full,
                rows,
                preview,
                form.left(),
                form.bottom(),
            )
        },
    );
    assert!(
        views.desktop.0 > views.compact.0 && views.full_4k.0 > views.desktop.0,
        "a taller detail shows more lines: {views:?}"
    );
    assert!(views.narrow.0 > views.minimum.0 && views.full_4k.0 > views.tall.0);
    assert!(views.full_4k.1 > views.desktop.1 && views.full_4k.5 > px(1920.));
    assert!(
        views.desktop.6 <= px(1080.) && views.tall.6 <= px(2160.) && views.full_4k.6 <= px(2160.)
    );
    assert!(views.desktop.1 > views.compact.1 && views.desktop.1 == views.desktop.2);
    assert!(
        views.desktop.4 && views.full_4k.4 && views.desktop.3 > 0,
        "the wide rows show the preview: {views:?}"
    );
}

#[test]
fn rest_hint_follows_kind_without_replacing_the_duration_or_its_history() {
    let mut shell = Shell::new("timeline-hints", Seed::Campaign);
    shell.click("Timeline");
    first_day(&mut shell);
    shell.click("Add long rest to Timeline");
    let long = "Hint for How long: 8 hours";
    let short = "Hint for How long: 1 hour";
    shell.expect_unclipped(long);
    shell.choose_menu("Kind of event", "Short rest");
    assert_eq!(events(&mut shell)[1].minutes(), 60);
    shell.expect_unclipped(short);
    shell.click("How long");
    shell.click("Undo change to Kind");
    shell.capture("timeline-hints__undo-short-rest__1200x800");
    assert_eq!(
        events(&mut shell)[1].minutes(),
        480,
        "Undo restores the duration on the clock"
    );
    shell.expect_unclipped(long);
    shell.choose_menu("Kind of event", "Short rest");
    shell.choose_menu("Kind of event", "Long rest");
    shell.expect_unclipped(long);
    shell.click("Undo change to Kind");
    shell.expect_unclipped(short);
    shell.click("How long");
    shell.insert_text("3 hours");
    shell.choose_menu("Kind of event", "Long rest");
    assert_eq!(events(&mut shell)[1].duration, "3 hours");
    shell.click("Undo change to Kind");
    assert_eq!(events(&mut shell)[1].duration, "3 hours");
    shell.click("How long");
    shell.press("ctrl-z");
    assert!(events(&mut shell)[1].duration.is_empty());
}

#[test]
fn date_search_and_matching_note_lines_distinguish_identical_titles() {
    let mut shell = Shell::small("timeline-hits", Seed::Campaign);
    shell.click("Timeline");
    shell.update_and_notify(|root| {
        let book = &mut root.app.timeline;
        book.add(Kind::Day, None);
        for (duration, landmark) in [("9 days", "ford"), ("90 days", "mill"), ("", "inn")] {
            let id = book.add(Kind::Travel, None);
            book.edit_event(&id, |event| {
                event.title = "Crossing".into();
                event.duration = duration.into();
                event.notes = format!("The road.\nAnother night.\nCamp by the {landmark}.");
            });
        }
        assert_eq!(book.shape().days(), &[1, 1, 10, 100]);
    });
    for (query, expected) in [
        ("Day 1", vec![0, 1]),
        ("day 10", vec![2]),
        ("Day 100", vec![3]),
    ] {
        shell.replace_in("Search the timeline", query);
        assert_eq!(
            shell.update_app(|app| app.timeline_page.view(&app.timeline).rows.to_vec()),
            expected
        );
    }
    shell.replace_in("Search the timeline", "camp");
    let rows = events(&mut shell);
    shell.click(&format!("id:timeline-row-{}", rows[1].id));
    for (row, landmark) in rows[1..].iter().zip(["ford", "mill", "inn"]) {
        let ledger = shell.expect_unclipped(&format!("id:timeline-row-{}", row.id));
        assert!(ledger.size.width < px(600.));
        shell.expect_text(crate::gui::harness::Query::under(
            format!("timeline-row-{}", row.id),
            &format!("Camp by the {landmark}."),
        ));
    }
    shell.capture("timeline-hits__matching-lines__960x640");

    let deep = &rows[2].id;
    let notes = format!(
        "{}Lanterns at the mill.\n{}",
        "Road.\n".repeat(79),
        "Road.\n".repeat(40)
    );
    shell.update_and_notify(|root| {
        root.app
            .timeline
            .edit_event(deep, |event| event.notes = notes.clone());
    });
    for lookup in [false, true] {
        shell.click("Close details");
        if lookup {
            shell.press("ctrl-k");
        }
        shell.replace_in("Search the timeline", "lanterns");
        shell.click(&format!("id:timeline-row-{deep}"));
        let field = shell.expect_unclipped("Notes on this event");
        let hit = shell.read_root_window(|root, _, cx| {
            root.pages
                .timeline
                .notes
                .editor()
                .bounds_at(notes.find("Lanterns").unwrap(), cx)
        });
        assert!(
            hit.is_some_and(|bounds| field.contains(&bounds.center())),
            "line 80 in view with Lookup {lookup}: {hit:?}"
        );
        if !lookup {
            assert!(
                shell.read_root_window(|root, window, _| root.pages.timeline.list.focused(window)),
                "reading a hit keeps the list keys"
            );
        }
        shell.capture(&format!("timeline-hits__deep-lookup-{lookup}__960x640"));
        if !lookup {
            shell.click("Notes on this event");
            shell.press("ctrl-end left");
            let caret = |shell: &mut Shell| {
                shell.read_root_window(|root, _, cx| root.pages.timeline.notes.editor().caret(cx))
            };
            let before = caret(&mut shell);
            shell.click_through(&["id:nav-Session", "id:nav-Timeline"]);
            assert_eq!(caret(&mut shell), before, "return keeps the editor’s caret");
        }
    }
}

/// The open event at the smallest window: two columns still fit beside the rail.
#[test]
fn an_open_event_at_the_smallest_window() {
    let mut shell = Shell::small("timeline-small", Seed::Campaign);
    shell.click("Timeline");
    first_day(&mut shell);
    shell.click("Add long rest to Timeline");
    shell.capture("session-notes__18-timeline-event__960x640");
    // A row's menu at the narrowest window: under its row, inside the list's column.
    let open = shell
        .read(|root| root.app.timeline_page.selected.clone())
        .expect("the new event is open");
    shell.right_click(&format!("id:timeline-row-{open}"));
    shell.expect_bounds("Delete event", "the row’s menu is open");
    shell.capture("timeline__row-menu__960x640");
    shell.press("escape");

    // An event link is drawn as its label and opens the other event.
    let day = events(&mut shell)
        .into_iter()
        .find(|e| e.kind == Kind::Day)
        .unwrap();
    shell.click("Notes on this event");
    let words = format!("See [[Timeline#^{}|First morning]].", day.id);
    shell.insert_text(&words);
    shell.click(&format!("id:timeline-row-{}", day.id));
    shell.type_in("Notes on this event", "Dawn");
    shell.click(&format!("id:timeline-row-{open}"));
    shell.press("alt-left");
    assert_eq!(
        selected(&mut shell).as_deref(),
        Some(day.id.as_str()),
        "Back opens the previous event"
    );
    shell.press("alt-right");
    assert_eq!(
        selected(&mut shell).as_deref(),
        Some(open.as_str()),
        "Forward restores the rest"
    );
    shell.scroll_into_view("First morning");
    shell.expect_bounds("First morning", "the event link shows its label");
    shell.capture("timeline__event-link__960x640");
    shell.click("First morning");
    assert_eq!(selected(&mut shell), Some(day.id.clone()));
    shell.click("Notes on this event");
    shell.press("ctrl-z");
    let now = events(&mut shell);
    assert_eq!(now.iter().find(|e| e.id == day.id).unwrap().notes, "Dawn");
    assert_eq!(now.iter().find(|e| e.id == open).unwrap().notes, words);

    // Each new note has its own result below the text, even in a short form.
    let field = "Notes on this event";
    let height = shell.expect_bounds(field, "the day's notes").size.height;
    shell.press("ctrl-end");
    for name in ["Ash Tower", "Brook Mill"] {
        shell.type_text(&format!(" [[{name}"));
        shell.expect_unclipped("Create by type…");
        shell.capture(&format!("timeline-short-note__{name}__960x640"));
        shell.press("enter");
        shell.expect_bounds(&format!("Undo add “{name}”"), "the new note has Undo");
    }
    shell.click("Earlier additions (1)");
    let ash = shell.expect_unclipped("Undo add “Ash Tower”");
    let mill = shell.expect_unclipped("Undo add “Brook Mill”");
    let gap = mill.top() - ash.bottom();
    assert!(
        gap >= px(0.) && gap <= crate::gui::theme::Density::Read.control() * 2.,
        "the result and its Undo fit without an empty row: {gap:?}"
    );
    let notes = shell.expect_bounds(field, "both results leave room to type");
    assert_eq!(notes.size.height, height);
    assert!(
        shell
            .expect_bounds("Undo add “Ash Tower”", "below Notes")
            .top()
            >= notes.bottom()
    );
    shell.capture("timeline__new-notes__960x640");
    let dir = shell.read_app(|app| app.campaigns.active_campaign().unwrap().path.join("Notes"));
    assert!(dir.join("Ash Tower.md").exists());
    shell.click(&format!("id:timeline-row-{open}"));
    shell.expect_no_target("Undo add “Ash Tower”", "the result belongs to the day");
    shell.replace_in(field, "Rested");
    shell.click(&format!("id:timeline-row-{}", day.id));
    if !shell.has_target("Undo add “Ash Tower”") {
        shell.click("Earlier additions (1)");
    }
    shell.click("Undo add “Ash Tower”");
    let now = events(&mut shell);
    assert_eq!(
        now.iter().find(|e| e.id == day.id).unwrap().notes,
        "Dawn [[Ash Tower [[Brook Mill]]"
    );
    assert_eq!(now.iter().find(|e| e.id == open).unwrap().notes, "Rested");
    assert!(!dir.join("Ash Tower.md").exists());
    assert!(dir.join("Brook Mill.md").exists());

    // A pending edit keeps the file watcher from reading a sync. Undo must check the event
    // before it removes the linked file, even though the editor still shows the old link.
    let path = shell.update_app(|app| {
        app.timeline.save();
        app.timeline.path().unwrap().to_owned()
    });
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("[[Brook Mill]]"));
    shell.click(field);
    shell.press("ctrl-end");
    shell.type_text(" here");
    let notes = |shell: &mut Shell| {
        events(shell)
            .into_iter()
            .find(|e| e.id == day.id)
            .unwrap()
            .notes
    };
    let pending = notes(&mut shell);
    assert_eq!(pending, "Dawn [[Ash Tower [[Brook Mill]] here");
    let at = shell.scroll_into_view("Undo add “Brook Mill”");
    let permissions = fs::metadata(&path).unwrap().permissions();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    shell.click_at(at);
    shell.settle();
    fs::set_permissions(&path, permissions).unwrap();
    assert!(
        shell.has_target("Undo add “Brook Mill”")
            && dir.join("Brook Mill.md").exists()
            && notes(&mut shell) == pending,
        "an unreadable Timeline keeps the event, file and Undo"
    );
    let at = shell.scroll_into_view("Undo add “Brook Mill”");
    let changed = saved.replace("[[Brook Mill]]", "[[Brook Mill|the mill]]");
    fs::write(&path, &changed).unwrap();
    shell.click_at(at);
    shell.settle();
    assert!(
        dir.join("Brook Mill.md").exists(),
        "a changed event keeps the linked note"
    );
    assert_eq!(notes(&mut shell), pending);
    assert_eq!(fs::read_to_string(&path).unwrap(), changed);
    shell.expect_no_target("Undo add “Brook Mill”", "a changed event ends Undo");
    assert!(
        shell
            .visible_words()
            .any(|line| line.contains("could not verify this event"))
    );

    // Even if the saved link still matches, the book cannot save its removal
    // while a failed write waits for a retry. The linked note must stay.
    use std::os::unix::fs::PermissionsExt;
    fs::write(&path, saved).unwrap();
    shell.click(&format!("id:timeline-row-{open}"));
    shell.click(field);
    shell.press("ctrl-end");
    shell.type_text(" [[Elm Hill");
    shell.press("enter ctrl-s");
    let linked = dir.join("Elm Hill.md");
    assert!(linked.exists());
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("[[Elm Hill]]"));
    let folder = path.parent().unwrap();
    let writable = fs::metadata(folder).unwrap().permissions();
    fs::set_permissions(folder, fs::Permissions::from_mode(0o555)).unwrap();
    shell.type_in("Where", "Old mill");
    shell.press("ctrl-s");
    fs::set_permissions(folder, writable).unwrap();
    assert!(shell.read_app(|app| app.timeline.not_saved()));
    let before = events(&mut shell);
    let at = shell.scroll_into_view("Undo add “Elm Hill”");
    shell.click_at(at);
    shell.settle();
    assert!(linked.exists(), "a failed save keeps the linked note");
    assert_eq!(events(&mut shell), before);
    assert_eq!(fs::read_to_string(path).unwrap(), saved);
    shell.expect_no_target("Undo add “Elm Hill”", "the unsafe Undo ended");
}

/// Choose a travel table on Timeline, commit How long with Enter, then roll,
/// undo a result and clear it. The plan sees the same table and results.
#[test]
fn a_journeys_checks() {
    let mut shell = Shell::new("timeline-checks", Seed::Campaign);
    shell.update_app(|app| {
        let campaign = app.campaigns.active_campaign().unwrap();
        fs::write(campaign.path.join("Road.md"), ROAD).unwrap();
        app.lookup.refresh();
    });
    assert!(
        shell.read_app(|app| app
            .lookup
            .index()
            .is_some_and(|index| !index.loot_sources().tables.is_empty())),
        "the road's table is read"
    );
    // The journey is the session's, added in its plan after a Day, then opened on Timeline.
    crate::gui::pages::sessions::tests::new_session_on_page(&mut shell, "The Crossing");
    crate::gui::pages::sessions::tests::plan_travel_on_new_day(&mut shell);
    let journey = events(&mut shell).last().unwrap().id.clone();
    let event = |shell: &mut Shell| {
        shell.read_app(|app| {
            app.timeline
                .events()
                .iter()
                .find(|e| e.id == journey)
                .cloned()
                .unwrap()
        })
    };
    assert!(
        event(&mut shell).title.is_empty(),
        "a plan journey uses its kind as a fallback"
    );
    // Type continuously in each editor. Read the file before leaving the
    // field, closing, or taking a capture (which flushes pending writes).
    let check_notes = |shell: &mut Shell, letter: &str| {
        let path = shell.update_app(|app| {
            app.timeline.save();
            app.timeline.path().unwrap().to_owned()
        });
        shell.click("Notes on this event");
        shell.press("ctrl-a");
        for interval in 1..=7 {
            for _ in 0..20 {
                shell.type_text(letter);
                shell.advance_clock(std::time::Duration::from_millis(500));
            }
            shell.settle();
            let saved = crate::timeline::parse(&fs::read_to_string(&path).unwrap()).unwrap();
            assert_eq!(
                saved.iter().find(|e| e.id == journey).unwrap().notes,
                letter.repeat(interval * 20)
            );
        }
        // Both views of the event use the note editor. One Undo takes back a
        // picked link as a whole, and the book saves its Markdown.
        shell.press("ctrl-a");
        shell.type_text("See [[");
        shell.expect_bounds("Link picker", "event notes offer campaign links");
        let indexes = || crate::timeline::EVENT_NAMES_MADE.with(std::cell::Cell::get);
        let before = indexes();
        shell.type_text("cinder wolf");
        assert_eq!(
            indexes(),
            before,
            "typing in Notes keeps the event name index"
        );
        shell.press("enter");
        assert_eq!(event(shell).notes, "See [[Cinder Wolf]]");
        shell.press("ctrl-z");
        assert_eq!(event(shell).notes, "See [[cinder wolf");
        shell.press("ctrl-shift-z");
        assert_eq!(event(shell).notes, "See [[Cinder Wolf]]");
        shell.advance_clock(std::time::Duration::from_secs(3));
        shell.settle();
        let saved = crate::timeline::parse(&fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(
            saved.iter().find(|e| e.id == journey).unwrap().notes,
            "See [[Cinder Wolf]]"
        );
    };
    // A plan edit ends the event's Place after Undo, just as a Timeline edit does.
    shell.update_app(|app| {
        let book = &mut app.timeline;
        let day = book.events()[0].id.clone();
        book.place_with_undo(&journey, &crate::timeline::Place::Start)
            .unwrap();
        book.place_with_undo(&journey, &crate::timeline::Place::After(day))
            .unwrap();
        assert_eq!(book.placed_shown().count(), 1);
    });
    shell.click("Travel");
    check_notes(&mut shell, "x");
    assert_eq!(shell.read_app(|app| app.timeline.placed_shown().count()), 0);
    shell.click("Travel");
    shell.click("Timeline");
    shell.update_and_notify(|root| root.app.timeline_page.select(Some(journey.clone())));
    shell.choose_menu("Kind of event", "Major event");
    assert_eq!(event(&mut shell).label(1), "Major event");
    shell.click("Undo change to Kind");
    assert_eq!(event(&mut shell).label(1), "Travel");
    shell.scroll_into_view("Notes on this event");
    let source = shell.expect_bounds("Open this session", "the journey has a session");
    let title = shell.expect_bounds("Title", "the event title");
    let notes = shell.expect_unclipped("Notes on this event");
    let length = shell.expect_bounds("How long", "the journey’s duration");
    assert!(
        length.top() >= title.bottom()
            && source.top() >= length.bottom()
            && source.bottom() <= notes.top(),
        "timing comes first and the link to the session stays above Notes"
    );
    shell.scroll_into_view("Cinder Wolf");
    shell.expect_unclipped("Cinder Wolf");
    shell.capture("timeline__event-link__1200x800");
    // Undo the plan's link from Timeline, even after autosave.
    shell.click("Notes on this event");
    shell.press("ctrl-z");
    assert_eq!(event(&mut shell).notes, "See [[cinder wolf");
    shell.press("ctrl-shift-z");
    assert_eq!(event(&mut shell).notes, "See [[Cinder Wolf]]");
    check_notes(&mut shell, "y");
    let table = format!("id:timeline-checks-{journey}-table-button");
    shell.scroll_into_view(&table);
    assert!(shell.shows_text("Table for new rolls"));
    assert!(shell.shows_text("Changing tables keeps earlier rolls."));
    assert_eq!(
        shell.expect_unclipped("No checks"),
        shell.expect_unclipped(&table)
    );
    shell.click_through(&[&table, "On the road"]);
    shell.expect_bounds("Undo change to table", "the table choice has Undo");
    assert_eq!(event(&mut shell).checks_table.as_deref(), Some("road"));
    // A journey waits for Enter or blur to change the checks schedule.
    shell.type_in("How long", "1 day");
    assert!(shell.shows_text("Unsaved") && event(&mut shell).duration.is_empty());
    shell.press("enter");
    assert_eq!(event(&mut shell).duration, "1 day");
    let manual = "Enter a roll for Day 1";
    for invalid in ["bad", "25"] {
        shell.type_in(manual, invalid);
        shell.press("enter");
        assert_eq!(
            shell.read_app(|app| app.timeline_page.checks.typed(0).to_owned()),
            invalid
        );
        assert!(shell.read_app(|app| app.timeline_page.checks.problem().is_some()));
        shell.type_text("6");
        assert_eq!(
            shell.read_app(|app| app.timeline_page.checks.typed(0).to_owned()),
            "6"
        );
        assert!(shell.read_app(|app| app.timeline_page.checks.problem().is_none()));
        shell.press("enter");
        assert_eq!(event(&mut shell).checks.len(), 1);
        assert!(shell.read_app(|app| app.timeline_page.checks.typed(0).is_empty()));
        shell.click("Undo roll 1 travel check");
    }
    shell.click(&format!("id:timeline-checks-{journey}-roll-0"));
    assert_eq!(event(&mut shell).checks.len(), 1, "one check rolled");
    shell.expect_unclipped("Undo roll 1 travel check");
    // The block is its Undo's scope: Ctrl+Z with the keyboard on Roll presses it.
    shell.press("ctrl-z");
    assert!(event(&mut shell).checks.is_empty(), "Ctrl+Z: Undo roll");
    shell.click(&format!("id:timeline-checks-{journey}-roll-0"));
    assert_eq!(event(&mut shell).checks.len(), 1, "one check rolled");
    shell.capture("travel-checks__07-travel-checks-timeline__1200x800");
    let label = event(&mut shell).checks[0].label.clone();
    shell.click(&format!("id:timeline-checks-{journey}-clear-{label}"));
    assert!(
        event(&mut shell).checks.is_empty(),
        "Clear takes the result"
    );
    shell.type_in(manual, "16");
    shell.press("enter");
    let rolled = event(&mut shell).checks;
    assert!(rolled[0].words.contains("Bridge Ambush"));
    shell.click_through(&["Session of this event", "No session"]);
    shell.type_in("Assign session", "Crossing");
    shell.press("enter");
    shell.expect_bounds("Plan “Bridge Ambush”", "the assigned roll is ready to plan");
    assert_eq!(
        event(&mut shell).checks,
        rolled,
        "assigning a session keeps the roll"
    );
    shell.click(&format!("id:timeline-checks-{journey}-clear-{label}"));
    // Turning checks off hides the roll rows. Its Undo still belongs to this
    // event, including on the journey's other page.
    shell.click(&format!("id:timeline-checks-{journey}-table-button"));
    shell.click("No checks");
    assert_eq!(event(&mut shell).checks_table, None);
    shell.expect_bounds("Undo remove encounter checks", "the table's Undo stays");
    let own = event(&mut shell)
        .own_session()
        .expect("the journey’s session");
    shell.click("Open this session");
    assert_eq!(shell.page(), crate::Page::Sessions);
    assert_eq!(shell.read_app(|app| app.sessions.selected()), Some(own));

    shell.click(&format!("id:plan-event-{journey}"));
    shell.click("Undo remove encounter checks");
    assert_eq!(event(&mut shell).checks_table.as_deref(), Some("road"));
    shell.expect_bounds("Enter a roll for Day 1", "the table is back");
    // A note made from the plan can be undone from the same event on Timeline.
    shell.replace_in("Notes on this event", "[[Ash Tower");
    shell.press("enter");
    assert_eq!(event(&mut shell).notes, "[[Ash Tower]]");
    shell.click(&format!("id:plan-event-timeline-{journey}"));
    let target = shell.campaign().path.join("Notes/Ash Tower.md");
    let bytes = fs::read(&target).unwrap();
    splat_campaign::file_batch::fail_read(Some(&target));
    shell.click("Undo add “Ash Tower”");
    splat_campaign::file_batch::fail_read(None);
    assert_eq!(
        (
            event(&mut shell).notes,
            fs::read(&target).ok(),
            shell.has_target("Undo add “Ash Tower”")
        ),
        ("[[Ash Tower]]".to_owned(), Some(bytes), true),
        "an unreadable target keeps the event, file and Undo together"
    );
    splat_campaign::file_batch::fail_folder_sync(true);
    shell.click("Undo add “Ash Tower”");
    splat_campaign::file_batch::fail_folder_sync(false);
    assert_eq!(event(&mut shell).notes, "[[Ash Tower");
    let warned = shell
        .visible_words()
        .any(|words| words.contains("did not confirm"));
    shell.click("Notes on this event");
    shell.press("ctrl-z");
    let undo = event(&mut shell).notes;
    shell.press("ctrl-shift-z");
    assert_eq!(
        (
            warned,
            target.exists(),
            undo.as_str(),
            event(&mut shell).notes.as_str()
        ),
        (true, false, "[[Ash Tower", "[[Ash Tower"),
        "a folder warning still commits the removal and closes both typing histories"
    );

    // Close while the journey's last edit is still inside the autosave pause.
    shell.press("ctrl-s");
    let path = shell.read_app(|app| app.timeline.path().unwrap().to_owned());
    let saved_notes = || {
        crate::timeline::parse(&fs::read_to_string(&path).unwrap())
            .unwrap()
            .into_iter()
            .find(|event| event.id == journey)
            .unwrap()
            .notes
    };
    let words = "The crossing is clear.";
    shell.replace_in("Notes on this event", words);
    let before_close = saved_notes();
    let mut shell = shell.reopen("timeline-checks");
    assert_eq!(
        [before_close, saved_notes(), event(&mut shell).notes],
        ["[[Ash Tower", words, words],
        "close saves the journey's pending notes and the reopened event reads them"
    );

    shell.click("Timeline");
    shell.update_and_notify(|root| root.app.timeline_page.select(Some(journey.clone())));
    shell.replace_in("How long", "3 days");
    shell.press("enter");
    shell.type_in("Enter a roll for Day 2", "16");
    shell.press("enter");
    let find = |shell: &mut Shell| {
        shell.update_and_notify(|root| {
            root.app.timeline_page.select(None);
            root.app
                .timeline_page
                .edit_filters(|filters| filters.search = "quarry gate".into());
            root.app.lookup.search_for("quarry gate");
        });
        shell.settle();
        let found = shell.update_app(|app| {
            let rows = app.timeline_page.view(&app.timeline);
            let timeline = rows
                .rows
                .iter()
                .any(|&at| app.timeline.events()[at].id == journey);
            let lookup = (0..app.lookup.result_count())
                .any(|row| app.lookup.result_event(row) == Some(&journey));
            (timeline, lookup)
        });
        shell.update_and_notify(|root| root.app.lookup.close());
        found
    };
    let row = format!("id:timeline-row-{journey}");
    assert_eq!(
        find(&mut shell),
        (true, true),
        "both indexes find a saved roll"
    );
    shell.click(&row);
    shell.expect_unclipped("Clear the check for Day 2");
    shell.replace_in("How long", "1 day");
    shell.press("enter");
    assert_eq!(
        find(&mut shell),
        (true, true),
        "both indexes keep a check outside the journey"
    );
    shell.click(&row);
    shell.expect_unclipped("Clear the check for Day 2");
    shell.click("Clear the check for Day 2");
    assert_eq!(
        find(&mut shell),
        (false, false),
        "both indexes drop a cleared check"
    );
    shell.update_and_notify(|root| root.app.timeline_page.select(Some(journey.clone())));
    shell.click("Undo clear Check at 24h");
    assert_eq!(
        find(&mut shell),
        (true, true),
        "both indexes restore the check on Undo"
    );
    shell.update_and_notify(|root| root.app.lookup.search_for("quarry gate"));
    shell.settle();
    let matched = shell.read_app(|app| {
        (0..app.lookup.result_count())
            .find(|&row| app.lookup.result_event(row) == Some(&journey))
            .unwrap()
    });
    shell.click(&format!("id:lookup-result-{matched}"));
    shell.click("Open on the timeline");
    shell.expect_unclipped("Clear the check for Day 2");
}

/// The Add strip keeps Day and Long rest on its line; when the line has no room for every
/// kind, the rarer ones share `More actions for adding events`.
#[test]
fn the_add_strip_shares_more_when_short() {
    let mut wide = Shell::new("timeline-add-strip", Seed::Campaign);
    wide.click("Timeline");
    wide.expect_unclipped("Start with day 1");
    wide.expect_no_target("Add Day", "the first day has just one action");
    assert!(wide.bounds("More actions for adding events").is_none());
    wide.press("ctrl-n");
    assert!(
        events(&mut wide).is_empty(),
        "choosing a kind comes before writing"
    );
    wide.press("enter");
    assert_eq!(
        events(&mut wide)[0].kind,
        Kind::Day,
        "Enter adds the first kind"
    );
    wide.expect_no_target("Show one session", "nothing to filter by");
    wide.expect_no_target("Session of this event", "no empty picker");
    wide.click("Close details");
    wide.click("Days");
    wide.type_in("Search the timeline", "Day");
    wide.click("Add Day");
    assert_eq!(
        wide.read_app(|app| app.timeline_page.list_filters().search.clone()),
        "Day"
    );
    wide.expect_no_target("Restore filters", "the day matches");
    wide.click("Add Travel");
    wide.scroll_into_view("Notes on this event");
    assert!(wide.shows_text("In World, open a table and choose Add to roll tables."));
    let first_travel = selected(&mut wide).unwrap();
    wide.click("Add Travel");
    wide.update_and_notify(|root| {
        root.app
            .timeline_page
            .reveal(&first_travel, &root.app.timeline)
    });
    assert!(
        wide.has_target("Restore filters"),
        "further reveals keep the first filters"
    );
    wide.click("Restore filters");
    assert!(
        wide.read_app(|app| app.timeline_page.list_filters().search == "Day"
            && app.timeline_page.list_filters().kind == crate::timeline::page::Filter::Days)
    );
    wide.click("Close details");
    assert_eq!(selected(&mut wide), None);
    // A single step cannot reorder two events that the filter hides from each other.
    let travel = events(&mut wide).last().unwrap().id.clone();
    wide.click("All");
    wide.click("Clear timeline search");
    wide.click("Record fight");
    wide.click("Add Travel");
    let second = selected(&mut wide).unwrap();
    wide.click(crate::gui::harness::Query::under(
        "timeline-filter",
        "Travel",
    ));
    let before = events(&mut wide);
    wide.click(&format!("id:timeline-row-{second}"));
    wide.press("alt-up");
    assert_eq!(events(&mut wide), before);
    assert_ne!(travel, second);
    wide.click("Show all events");
    wide.expect_unclipped(&format!("id:timeline-row-{second}"));
    wide.click("Close details");
    // At 1200 with Lookup open the strip needs More, but still has room
    // for Travel beside the two actions that always stay on the line.
    wide.press("ctrl-k");
    assert!(wide.lookup_open());
    let more = wide.expect_unclipped("More actions for adding events");
    for action in ["Add Day", "Add long rest to Timeline", "Add Travel"] {
        let button = wide.expect_unclipped(action);
        assert_eq!(
            button.center().y,
            more.center().y,
            "{action} stays on the line"
        );
        assert!(button.right() <= more.left());
    }
    wide.expect_no_target("Add Major event", "the last action goes to More");
    wide.click("More actions for adding events");
    wide.expect_unclipped("Major event");
    wide.expect_unclipped("Record fight");
    assert!(wide.shows_text(super::FIGHT_HELP));
    wide.press("escape");
    let mut shell = Shell::small("timeline-add-strip", Seed::Campaign);
    shell.click("Timeline");
    shell.press("ctrl-k");
    assert!(shell.lookup_open(), "Lookup beside the first event");
    shell.expect_unclipped("Start with day 1");
    shell.expect_unclipped("Other events");
    shell.click("Other events");
    shell.capture("timeline-add-strip__00-first-kinds__960x640");
    assert!(shell.shows_text(super::FIGHT_HELP));
    for kind in [
        "Record fight",
        "Long rest",
        "Short rest",
        "Travel",
        "Major event",
    ] {
        shell.expect_unclipped(kind);
    }
    shell.press("escape");
    shell.click("Close Lookup");
    first_day(&mut shell);
    shell.expect_unclipped("Add short rest to Timeline");
    shell.expect_unclipped("Add long rest to Timeline");
    shell.expect_unclipped("New session");
    assert!(shell.shows_text("No sessions yet"));
    shell.expect_no_target("Show one session", "nothing to filter by");
    shell.click("New session");
    shell.type_text("Opening night");
    shell.click_through(&["Create session", "id:nav-Timeline"]);
    shell.click_through(&["Show one session", "Unassigned"]);
    assert_eq!(
        shell.update_app(|app| app.timeline_page.view(&app.timeline).rows.to_vec()),
        [0]
    );
    shell.click_through(&["Show one session", "All sessions"]);
    shell.press("ctrl-k");
    assert!(shell.lookup_open(), "Lookup beside the page");
    for kept in ["Add Day", "Add long rest to Timeline"] {
        shell.expect_bounds(kept, &format!("{kept} stays on the line"));
    }
    shell.expect_no_target("Record fight", "a manual fight goes to More");
    shell.click("More actions for adding events");
    shell.capture("timeline-add-strip__01-more-add-actions__960x640");
    expect_menu_clear_of_form(&mut shell);
    let menu = shell.expect_unclipped("Record fight");
    assert!(shell.shows_text(super::FIGHT_HELP));
    let lookup = shell.expect_bounds("Resize Lookup column", "Lookup beside the menu");
    let before = events(&mut shell).len();
    shell.click("Record fight");
    let now = events(&mut shell);
    assert_eq!(now.len(), before + 1);
    assert_eq!(
        now.last().unwrap().kind,
        Kind::Encounter,
        "More adds its kind"
    );
    let destination = shell.expect_unclipped("Session for new events");
    let add = shell.expect_unclipped("Add long rest to Timeline");
    assert_eq!(destination.center().y, add.center().y, "one Add line");
    shell.capture("timeline-add-strip__02-fight-beside-lookup__960x640");
    let back = shell.expect_unclipped("All events");
    shell.expect_no_target("Close details", "the single column has one way back");
    let rail = shell.expect_bounds("Resize navigation column", "the rail beside the form");
    assert!(
        menu.right() <= lookup.left() && back.left() >= rail.right(),
        "menu {menu:?} and back {back:?} stay between splitters {rail:?} and {lookup:?}"
    );
}

#[test]
fn a_journey_can_start_the_clock_before_existing_events() {
    let mut shell = Shell::new("timeline-start-clock", Seed::Campaign);
    shell.click_through(&["Timeline", "Other events", "Travel"]);
    assert_eq!(
        events(&mut shell)[0].kind,
        Kind::Travel,
        "Travel can come first"
    );
    shell.type_in("How long", "3 days");
    shell.press("enter");
    let journey = selected(&mut shell).unwrap();
    assert_eq!(shell.read_app(|app| app.timeline.shape().now()), None);
    shell.click("Add day 1 before the first event");
    assert_eq!(events(&mut shell)[1].id, journey);
    assert_eq!(
        shell.read_app(|app| app.timeline.shape().now()),
        Some(3 * 24 * 60)
    );
    shell.click("Undo add Day 1");
    assert_eq!(events(&mut shell)[0].id, journey);
    assert_eq!(shell.read_app(|app| app.timeline.shape().now()), None);
    shell.click("Add Day");
    assert_eq!(shell.read_app(|app| app.timeline.shape().now()), Some(0));
    shell.click("Move day 1 before the first event");
    assert_eq!(
        shell.read_app(|app| app.timeline.shape().now()),
        Some(3 * 24 * 60)
    );
    shell.click("Undo move Day 1");
    assert_eq!(events(&mut shell)[0].id, journey);
    assert_eq!(shell.read_app(|app| app.timeline.shape().now()), Some(0));
}

fn expect_menu_clear_of_form(shell: &mut Shell) {
    let menu = crate::gui::kit::probe::layout::menu_bounds().expect("open Timeline menu");
    let form = shell.read(|root| root.pages.timeline.form.bounds());
    assert!(
        menu.right() <= form.right() - crate::gui::theme::SCROLL_BAR_WIDTH,
        "Timeline menu {menu:?} must leave the scroll bar of {form:?} clear"
    );
}

/// Round 29 G142: after a roll, the check's result and its offers scroll least into view.
#[test]
fn a_rolled_checks_result_comes_into_view() {
    let mut shell = Shell::sized("timeline-checks-reveal", Seed::Campaign, 1200.0, 520.0);
    shell.update_app(|app| {
        let campaign = app.campaigns.active_campaign().unwrap();
        fs::write(campaign.path.join("Road.md"), ROAD).unwrap();
        app.lookup.refresh();
    });
    shell.click("Timeline");
    first_day(&mut shell);
    shell.click("Add Travel");
    let journey = events(&mut shell).last().unwrap().id.clone();
    shell.click_through(&[
        &format!("id:timeline-checks-{journey}-table-button"),
        "On the road",
    ]);
    let table = shell.read_app(|app| {
        app.timeline
            .events()
            .iter()
            .find(|e| e.id == journey)
            .and_then(|e| e.checks_table.clone())
    });
    assert_eq!(table.as_deref(), Some("road"));
    shell.type_in("How long", "6 days");
    shell.press("enter");
    // The last day's roll, made as its Roll makes it, while its line is below the form's room.
    let last = 5 * 24;
    let clear_of = |shell: &mut Shell| {
        let label = shell.read_app(|app| {
            app.timeline
                .events()
                .iter()
                .find(|e| e.id == journey)
                .and_then(|e| e.checks.first().map(|check| check.label.clone()))
        });
        label.and_then(|label| shell.bounds(&format!("id:timeline-checks-{journey}-clear-{label}")))
    };
    shell.update(|root, _, cx| {
        use crate::timeline::checks::{Act, OnTable, Roll};
        let book = &root.app.timeline;
        let owner = OnTable::of(&book.events()[book.position(&journey).unwrap()]);
        let action =
            crate::timeline::page::DetailAct::Checks(Act::Roll(owner, Roll::One(last, None)));
        super::detail::apply(root, &journey, action, cx);
    });
    let clear = clear_of(&mut shell).expect("the result's Clear is drawn");
    let window = shell.size();
    assert!(
        clear.top() >= px(0.0) && clear.bottom() <= window.height,
        "the result is in view: {clear:?} in {window:?}"
    );
    shell.capture("timeline-checks-reveal__01-result-in-view__1200x520");
    shell.update_and_notify(|root| root.pages.timeline.form.set_offset(point(px(0.0), px(0.0))));
    shell.click("More actions for Travel");
    shell.capture("timeline-checks-reveal__02-jump-menu__1200x520");
    expect_menu_clear_of_form(&mut shell);
    shell.click("Jump to encounter checks");
    let table = shell.expect_bounds(
        &format!("id:timeline-checks-{journey}-table-button"),
        "the checks table",
    );
    assert!(
        table.top()
            >= shell
                .expect_bounds("Close details", "the fixed header")
                .bottom()
            && table.bottom() <= window.height,
        "the menu brings the table into view"
    );
    shell.click("More actions for Travel");
    shell.expect_no_target("Jump to encounter checks", "the table is already visible");
}

/// Add extra fields, like the ones a DM can add in Markdown, so the form needs to scroll.
fn long_form(shell: &mut Shell) {
    shell.update_and_notify(|root| {
        let app = &mut root.app;
        let id = app.timeline_page.selected.clone().unwrap();
        app.timeline.edit_event(&id, |event| {
            for day in 1..=20 {
                event.extra.insert(
                    serde_yaml_ng::Value::String(format!("Watch {day}")),
                    serde_yaml_ng::Value::String("The road was quiet.".to_owned()),
                );
            }
        });
    });
}

/// The Title field scrolls with the form. The header stays above it while there is room.
#[test]
fn the_title_line_scrolls_with_the_form_when_room_is_short() {
    for height in [800.0, 270.0] {
        let mut shell = Shell::sized("timeline-short", Seed::Campaign, 1200.0, height);
        shell.click("Timeline");
        first_day(&mut shell);
        shell.click("Add long rest to Timeline");
        long_form(&mut shell);
        let title = |shell: &mut Shell| shell.expect_bounds("Title", "the Title field").top();
        let before = title(&mut shell);
        let header = shell.expect_bounds("Close details", "the form header");
        shell.update_and_notify(|root| {
            root.pages
                .timeline
                .form
                .set_offset(gpui::point(px(0.0), px(-40.0)))
        });
        let after = title(&mut shell);
        assert!(
            after < before,
            "at {height}: the Title moved from {before:?} to {after:?}"
        );
        if height == 800.0 {
            assert_eq!(shell.expect_unclipped("Close details"), header);
        } else {
            shell.capture("timeline-short__01-title-line-scrolls__1200x270");
        }
    }
}

/// Round 26 FG4: a row whose length the clock cannot count says why on hover.
#[test]
fn an_uncounted_length_says_why_on_hover() {
    let mut shell = Shell::new("timeline-uncounted", Seed::Campaign);
    shell.click("Timeline");
    first_day(&mut shell);
    shell.click("Add Travel");
    let journey = events(&mut shell).last().unwrap().id.clone();
    shell.update_and_notify(|root| {
        if let Some(event) = root.app.timeline.event_mut(&journey) {
            event.duration = "a while".to_owned();
        }
        root.app.timeline.touch();
        root.app.timeline_page.select(None);
    });
    let row = shell
        .bounds(&format!("id:timeline-row-{journey}"))
        .expect("the journey's row");
    shell.update(|_, window, cx| {
        window.dispatch_event(pointer::hover(row.center()), cx);
    });
    // Before the hover delay the row shows no tooltip; after it, its words are drawn over the
    // page, so the picture changes.
    let before = shell.capture_pixels("timeline-uncounted__00-row-hover-before-tip__1200x800");
    shell.wait(std::time::Duration::from_secs(1));
    let after = shell.capture_pixels("timeline-uncounted__01-row-hover__1200x800");
    assert_ne!(before, after, "the uncounted length says why on hover");
}

/// M0556: a long Timeline opens at its last event, whole in view, with its first out of view.
/// M0559, M0560: an event opened again, after another, opens its form at its top.
#[test]
fn a_long_timeline_opens_at_its_end_and_a_form_at_its_top() {
    let (mut shell, ids) = long_timeline("timeline-long", size(px(1200.0), px(640.0)));
    let window = shell.size();
    let row = |shell: &mut Shell, at: usize| shell.bounds(&format!("id:timeline-row-{}", ids[at]));
    let last = row(&mut shell, 59).expect("the last event is drawn");
    let before = row(&mut shell, 58).expect("the event before it is drawn");
    assert!(
        last.top() >= before.bottom() && last.bottom() <= window.height,
        "the last event {last:?} is whole in the {window:?} window"
    );
    assert!(
        row(&mut shell, 0).is_none_or(|first| first.bottom() <= px(0.0)),
        "the list moved: the first event is out of view"
    );
    // The form of Stop 57, scrolled; then Stop 56; then Stop 57 again opens at its top.
    let open = |shell: &mut Shell, at: usize| {
        shell.click(&format!("id:timeline-row-{}", ids[at]));
        assert_eq!(selected(shell).as_deref(), Some(ids[at].as_str()));
    };
    let form = |shell: &mut Shell| shell.read(|root| root.pages.timeline.form.offset().y);
    open(&mut shell, 57);
    long_form(&mut shell);
    shell.expect_unclipped("Title");
    assert!(!shell.shows_text("Major event · Stop 57"));
    shell.update_and_notify(|root| {
        root.pages
            .timeline
            .form
            .set_offset(point(px(0.), px(-200.)));
    });
    assert!(
        shell.shows_text("Major event · Stop 57"),
        "the heading lost the scrolled title"
    );
    shell.update_and_notify(|root| root.pages.timeline.form.set_offset(point(px(0.), px(0.))));
    shell.expect_unclipped("Title");
    assert!(
        !shell.shows_text("Major event · Stop 57"),
        "the field has taken the title back"
    );
    shell.update_and_notify(|root| {
        root.pages
            .timeline
            .form
            .set_offset(gpui::point(px(0.0), px(-40.0)))
    });
    assert!(form(&mut shell) < px(0.0), "the form scrolled");
    let scrolled = form(&mut shell);
    shell.click_through(&["id:nav-Session", "id:nav-Timeline"]);
    assert_eq!(form(&mut shell), scrolled, "the same event keeps its place");
    shell.click("Title");
    shell.press("escape");
    assert_eq!(
        selected(&mut shell).as_deref(),
        Some(ids[57].as_str()),
        "Escape leaves only the field"
    );
    assert!(shell.read_root_window(|root, window, _| root.pages.timeline.list.focused(window)));
    shell.press("escape");
    assert_eq!(
        selected(&mut shell),
        None,
        "Escape from the row closes the form"
    );
    open(&mut shell, 56);
    open(&mut shell, 57);
    assert_eq!(
        form(&mut shell),
        px(0.0),
        "opened again, the form is at its top"
    );
    // Review of #817 (`m-p0-search-keeps-form`): a search that hides the open event's row
    // changes the list only; its form keeps its place. #967: the field is one height with and
    // without the keyboard (the kit's frame keeps the focus edge's room), so focus moves nothing
    // on the page; and its placeholder is faint.
    shell.update_and_notify(|root| {
        root.pages
            .timeline
            .form
            .set_offset(gpui::point(px(0.0), px(-40.0)))
    });
    let placeholder = shell.update(|_, _, cx| {
        use gpui_component::ActiveTheme;
        cx.theme().muted_foreground
    });
    assert_eq!(
        placeholder,
        crate::gui::theme::colors().faint,
        "a field's placeholder is faint"
    );
    let kind = shell.expect_bounds("Kind of event", "the form’s Kind");
    // A target lies inside its element's edge: the frame is the target and the hairline edge
    // around it (the focus edge is drawn over it).
    use crate::gui::theme::{CONTROL_HEIGHT, HAIRLINE_WIDTH};
    let field = shell
        .expect_bounds("Search the timeline", "the search field")
        .dilate(HAIRLINE_WIDTH);
    assert_eq!(
        field.size.height, CONTROL_HEIGHT,
        "the search field is one control high, a button's height"
    );
    shell.capture("timeline-long__01-search-at-rest__1200x640");
    shell.click("Search the timeline");
    shell.capture("timeline-long__02-search-focused__1200x640");
    assert_eq!(
        shell
            .bounds("Search the timeline")
            .map(|focused| focused.dilate(HAIRLINE_WIDTH)),
        Some(field),
        "the focused search field keeps its frame"
    );
    assert_eq!(
        shell.bounds("Kind of event"),
        Some(kind),
        "focus on the search moves nothing on the page"
    );
    shell.type_text("Stop 1");
    shell.expect_unclipped("Clear timeline search");
    assert_eq!(
        shell
            .expect_unclipped("Search the timeline")
            .dilate(HAIRLINE_WIDTH),
        field
    );
    shell.press("escape");
    assert!(shell.read_app(|app| app.timeline_page.list_filters().search.is_empty()));
    assert_eq!(shell.bounds("Kind of event"), Some(kind));
    shell.type_text("Stop 1");
    shell.click("Clear timeline search");
    assert!(shell.read_app(|app| app.timeline_page.list_filters().search.is_empty()));
    shell.type_text("Stop 1");
    assert_eq!(
        shell.read_app(|app| app.timeline_page.list_filters().search.clone()),
        "Stop 1"
    );
    assert!(
        row(&mut shell, 57).is_none() && row(&mut shell, 15).is_some(),
        "the search hides the open event’s row"
    );
    assert_eq!(
        shell.bounds("Kind of event"),
        Some(kind),
        "m-p0-search-keeps-form: the form keeps its place"
    );
    // Place after is a picker over the other events. Two events of one name are two rows, told
    // apart by their places in story order; Down, then Enter, picks the second by its id.
    shell.update(|root, _, cx| {
        for at in [3, 40] {
            root.app.timeline.event_mut(&ids[at]).unwrap().title = "Watch change".to_owned();
        }
        cx.notify();
    });
    let search = "Find an event";
    shell.click("Place this event after");
    shell.expect_bounds(search, "Place after opens its search");
    shell.type_text("watch");
    assert!(
        shell.bounds("Watch change · Event 4").is_some()
            && shell.bounds("Watch change · Event 41").is_some(),
        "two events of one name are two rows, told apart by their places"
    );
    shell.press("down");
    let story = |shell: &mut Shell| -> Vec<String> {
        events(shell).into_iter().map(|event| event.id).collect()
    };
    let unmoved = story(&mut shell);
    shell.press("enter");
    let order = story(&mut shell);
    let at = |id: &String| {
        order
            .iter()
            .position(|known| known == id)
            .unwrap_or_else(|| panic!("{id} is in the timeline"))
    };
    assert_eq!(
        at(&ids[57]),
        at(&ids[40]) + 1,
        "Stop 57 now comes after the second Watch change"
    );
    // Issue #1153: Place after leaves its result with Undo. A word edit
    // of an unrelated event B keeps it; its Undo puts the story order back, and B's words stay.
    shell.expect_bounds("Undo move Stop 57", "the move's result has its Undo");
    shell.update(|root, _, cx| {
        root.app.timeline.edit_event(&ids[10], |event| {
            event.notes = "The bell rings twice.".to_owned()
        });
        cx.notify();
    });
    shell.click("Undo move Stop 57");
    assert_eq!(story(&mut shell), unmoved, "Undo puts the story order back");
    assert_eq!(
        events(&mut shell)
            .into_iter()
            .find(|event| event.id == ids[10])
            .map(|event| event.notes),
        Some("The bell rings twice.".to_owned()),
        "the other event's words stay"
    );
    shell.expect_no_target("Undo move Stop 57", "the Undo is used");
    // A move of another event changes the order the first move left: that Undo ends, and the
    // newer move's Undo puts back only its own move.
    let moved = shell.update(|root, _, cx| {
        let book = &mut root.app.timeline;
        book.place_with_undo(&ids[57], &crate::timeline::Place::After(ids[40].clone()))
            .expect("a move");
        let moved: Vec<_> = book.events().iter().map(|event| event.id.clone()).collect();
        book.place_with_undo(&ids[12], &crate::timeline::Place::Start)
            .expect("a move");
        cx.notify();
        moved
    });
    shell.expect_no_target(
        "Undo move Stop 57",
        "the newer move of another event ends the older move's Undo",
    );
    shell.expect_unclipped("Undo move Stop 12");
    shell.click("Undo move Stop 12");
    assert_eq!(story(&mut shell), moved, "only the newer move goes back");
    // Escape gives the keyboard back to the trigger: Enter opens it again.
    shell.click("Place this event after");
    shell.press("escape");
    shell.expect_no_target(search, "Escape closed it");
    shell.press("enter");
    shell.expect_bounds(search, "Enter on its trigger opened it");
    shell.press("escape");
    for at in [3, 40] {
        shell.update_app(|app| app.timeline_page.reveal(&ids[at], &app.timeline));
    }
    crate::gui::tests::history_pair(
        &mut shell,
        "Watch change",
        [("Event 4", ids[3].clone()), ("Event 41", ids[40].clone())],
        |shell| selected(shell).unwrap(),
    );
    // The cost of a letter typed in the open event's notes, an open, a redraw, an arrow and a
    // search of a common letter does not grow with the events: 5,000, then 10,000. The list is
    // made once for each change of the book's events, and an edit of the open event's form
    // makes its one entry again; a search of one run reads the index and tests no name.
    // Issue #1152: a letter typed in the notes, with the list's search empty or in force,
    // and a redraw walk no event: the book's shape (days, starts, places, sessions) stays
    // through a word edit, and the list re-tests the one edited event.
    // Review of PR 1184: a letter under a search that holds most events copies no row and
    // makes no row index; a letter in a journey's title changes its one fight's road day and
    // walks no other event; a letter in a recorded fight's notes reads no carry again.
    use crate::timeline::choices::{LABELS_MADE, ROWS_GIVEN, SEARCHES};
    use splat_content::matching::NAMES_TESTED;
    let count = || {
        [
            LABELS_MADE.with(std::cell::Cell::get),
            NAMES_TESTED.with(std::cell::Cell::get),
            ROWS_GIVEN.with(std::cell::Cell::get),
            SEARCHES.with(std::cell::Cell::get),
            crate::encounters::ledger_rows_walked(),
            crate::timeline::page::ROWS_COPIED.with(std::cell::Cell::get),
            crate::gui::kit::key_list::ROWS_INDEXED.with(std::cell::Cell::get),
        ]
    };
    let cost = |shell: &mut Shell, act: &dyn Fn(&mut Shell)| {
        let before = count();
        act(shell);
        let after = count();
        std::array::from_fn::<usize, 7, _>(|at| after[at] - before[at])
    };
    // Start both scales with the same form, scroll and picker state. A picker
    // opened from a scrolled form can need an extra layout to place its rows.
    let measure =
        |size| {
            let (mut shell, ids) = long_timeline("timeline-long", window);
            shell.click(&format!("id:timeline-row-{}", ids[57]));
            long_form(&mut shell);
            // A journey with one fight played in it, and a recorded fight of the session being played.
            shell.click("Session");
            shell.type_in("New session", "Scale Night");
            shell.click_through(&["Create session", "Timeline"]);
            let (road, in_road, recorded) = shell.update(|root, _, _| {
                let session = root.app.sessions.current();
                assert!(session.is_some(), "a session is being played");
                let book = &mut root.app.timeline;
                let road = book.add(Kind::Travel, None);
                let in_road = book.add(Kind::Encounter, None);
                let recorded = book.add(Kind::Encounter, session);
                for event in book.events_mut() {
                    if event.id == road {
                        event.title = "Road".to_owned();
                    } else if event.id == in_road {
                        event.within = Some(crate::timeline::Within {
                            journey: road.clone(),
                            at: 0,
                        });
                    } else if event.id == recorded {
                        event.run = Some(uuid::Uuid::from_u128(1184));
                    }
                }
                book.touch();
                (road, in_road, recorded)
            });
            let open = |shell: &mut Shell, id: &str, title: bool| {
                let id = id.to_owned();
                shell.update_and_notify(move |root| {
                    root.app.timeline_page.select(Some(id));
                    root.app.timeline_page.focus_title = title;
                });
            };
            // One batch of events, then one touch: `add` touches for each event.
            shell.update(move |root, _, cx| {
                let book = &mut root.app.timeline;
                let from = book.events().len();
                book.events_mut().extend((from..size).map(|at| {
                    crate::timeline::Event::new(format!("t-scale{at}"), Kind::Event, None)
                }));
                book.touch();
                // The list's search starts empty: its own step below sets one.
                root.app
                    .timeline_page
                    .edit_filters(|filters| filters.search.clear());
                cx.notify();
            });
            open(&mut shell, &ids[57], false);
            shell.click("Notes on this event");
            let typed = cost(&mut shell, &|shell| shell.type_text("s"));
            let opened = cost(&mut shell, &|shell| shell.click("Place this event after"));
            let redraw = cost(&mut shell, &|shell| shell.update(|_, _, cx| cx.notify()));
            let key = cost(&mut shell, &|shell| shell.press("down"));
            let search = cost(&mut shell, &|shell| shell.type_text("s"));
            shell.press("escape");
            shell.expect_unclipped("Find an event");
            shell.expect_no_target("Clear search", "the first Escape clears the picker search");
            shell.press("escape");
            shell.expect_no_target("Find an event", "the next Escape closes the empty picker");
            // The list's search in force: the next letter in the notes re-tests the one event.
            shell.update_and_notify(|root| {
                root.app
                    .timeline_page
                    .edit_filters(|filters| filters.search = "stop".to_owned())
            });
            shell.click("Notes on this event");
            let searching = cost(&mut shell, &|shell| shell.type_text("s"));
            let quiet = cost(&mut shell, &|shell| {
                shell.frame_cost(2);
            });
            // A search that holds every added event (their kind's word).
            shell.update_and_notify(|root| {
                root.app
                    .timeline_page
                    .edit_filters(|filters| filters.search = "event".to_owned())
            });
            shell.click("Notes on this event");
            let broad = cost(&mut shell, &|shell| shell.type_text("s"));
            shell.update_and_notify(|root| {
                root.app
                    .timeline_page
                    .edit_filters(|filters| filters.search.clear())
            });
            // A letter in the journey's title.
            open(&mut shell, &road, true);
            let journey = cost(&mut shell, &|shell| shell.type_text("s"));
            let (title, day) = shell.update_app(|app| {
                let _ = app.timeline_page.view(&app.timeline);
                let book = &app.timeline;
                let title = book.events()[book.position(&road).expect("the journey")]
                    .title
                    .clone();
                let day = app.timeline_page.road(&in_road).map(str::to_owned);
                (title, day)
            });
            assert_eq!(
                day,
                Some(format!("Day 1 · {title}")),
                "the fight's road day names the journey's new title"
            );
            // A letter in the recorded fight's notes.
            open(&mut shell, &recorded, false);
            shell.click("Notes on this event");
            let fight = cost(&mut shell, &|shell| shell.type_text("s"));
            let measured = [
                typed, opened, redraw, key, search, searching, quiet, broad, journey, fight,
            ];
            (measured, shell)
        };
    let smaller = measure(5_000).0;
    let (larger, mut shell) = measure(10_000);
    let costs = [smaller, larger];
    let [
        typed,
        opened,
        redraw,
        key,
        search,
        searching,
        quiet,
        broad,
        journey,
        fight,
    ] = costs[0];
    assert_eq!(
        typed,
        [1, 0, 0, 0, 0, 0, 0],
        "a letter in the notes makes the event's one label and walks no event: {costs:?}"
    );
    assert_eq!(
        [
            opened[0], opened[1], opened[4], redraw[0], redraw[1], redraw[3], redraw[4], key[0],
            key[1], key[3], key[4]
        ],
        [0; 11],
        "an open, a redraw and an arrow make no label, test no name and walk no event, and a \
         redraw and an arrow search nothing: {costs:?}"
    );
    assert!(
        redraw[2] > 0 && redraw[2] <= 6 * (crate::gui::kit::picker::PAGE + 1),
        "a redraw asks only for the rows in view: {costs:?}"
    );
    assert_eq!(
        [search[0], search[1], search[3], search[4]],
        [0, 0, 1, 0],
        "a search of a common letter reads the index and tests no name: {costs:?}"
    );
    assert_eq!(
        searching[4], 1,
        "under the list's search, a letter in the notes compares its one event's words: {costs:?}"
    );
    assert_eq!(quiet[4], 0, "a quiet frame walks no event: {costs:?}");
    assert_eq!(
        [broad[4], broad[5], broad[6]],
        [1, 0, 0],
        "under a search that holds most events, a letter compares one event, copies no row \
         and makes no row index: {costs:?}"
    );
    assert_eq!(
        journey[4], 1,
        "a letter in a journey's title walks its one fight: {costs:?}"
    );
    assert_eq!(
        fight[4], 0,
        "a letter in a recorded fight's notes reads no carry again: {costs:?}"
    );
    assert_eq!(
        costs[0], costs[1],
        "a typed letter, an open, a redraw, a key, a search, a letter under the list's search, \
         a quiet frame, a letter under a broad search, in a journey's title and in a recorded \
         fight's notes cost as much at 10,000 events as at 5,000 ([labels made, names tested, \
         rows given, searches, events walked, rows copied, rows indexed]): {costs:?}"
    );
    // With the Notes panel's note editor drawn beside the page and its link picker closed, a
    // letter typed in the event's notes makes no events' name index (`LinkSource::prepare`).
    let given = || crate::gui::links::SOURCES_GIVEN.with(std::cell::Cell::get);
    let names_made = || crate::timeline::EVENT_NAMES_MADE.with(std::cell::Cell::get);
    shell.update_app(|app| {
        app.sessions.gv_start_new_session();
        app.sessions.gv_form_create();
    });
    shell.click("Timeline");
    let (given_before, names_before) = (given(), names_made());
    shell.press("ctrl-j");
    assert!(
        shell.read(|root| root.app.sessions.notes_open
            && matches!(
                root.app.sessions.gv_panel(),
                crate::sessions::page::gpui_facade::PanelState::Note { .. }
            )),
        "the Notes panel opened on a session's note"
    );
    shell.type_in("Notes on this event", "s");
    shell.update(|_, _, cx| cx.notify());
    assert!(
        given() > given_before + 1,
        "the Notes panel's note editor was drawn: {given_before} then {}",
        given()
    );
    assert_eq!(
        names_made(),
        names_before,
        "a closed link picker makes no events' index, with the Notes panel open"
    );
    // Each picker open, at the smallest window: its layer stays clear of the window's edge.
    let (mut shell, ids) = long_timeline("timeline-pickers", size(px(960.0), px(1080.0)));
    crate::gui::pages::sessions::tests::new_session_on_page(&mut shell, "Night");
    shell.click("Timeline");
    shell.click(&format!("id:timeline-row-{}", ids[57]));
    for (name, capture) in [
        ("Place this event after", "01-place-after"),
        ("Session of this event", "02-session-of-the-event"),
        ("Show one session", "03-show-one-session"),
        ("Session for new events", "04-session-for-new-events"),
    ] {
        shell.click(name);
        shell.expect_bounds(&format!("{name} choices"), &format!("{name} opened"));
        shell.capture(&format!("timeline-pickers__{capture}__960x1080"));
        shell.press("escape");
    }
}

/// A Timeline of 60 events, `Stop 00` to `Stop 59`, in a `window` of its own, on its page.
fn long_timeline(name: &str, window: gpui::Size<gpui::Pixels>) -> (Shell, Vec<String>) {
    long_timeline_of(name, window, 60)
}

/// A Timeline of `count` events, `Stop 00` on.
fn long_timeline_of(
    name: &str,
    window: gpui::Size<gpui::Pixels>,
    count: usize,
) -> (Shell, Vec<String>) {
    let mut shell = Shell::with_size(name, Seed::Campaign, window);
    let ids = shell.update_app(|app| {
        let book = &mut app.timeline;
        let mut ids = Vec::with_capacity(count);
        // Build the rows together. Book::add would recalculate all days after every row.
        book.events_mut().extend((0..count).map(|at| {
            let mut event = crate::timeline::fixture_event();
            event.title = format!("Stop {at:02}");
            ids.push(event.id.clone());
            event
        }));
        book.touch();
        ids
    });
    shell.click("Timeline");
    (shell, ids)
}

/// A key in the event list costs the rows on screen (`kit::Keys`), not the timeline's
/// length: the same keys visit as many rows at 5,000 events as at 10,000. The last event is
/// active; an event above it goes, so it moves to another row between draws; Ctrl+C then
/// reaches it, and finding it reads as many ids at 10,000 events as at 5,000.
#[test]
fn a_key_in_a_long_list_costs_the_rows_on_screen() {
    let visits = |count: usize| {
        let (mut shell, ids) = long_timeline_of(
            &format!("timeline-keys-{count}"),
            size(px(1200.0), px(800.0)),
            count,
        );
        shell.update(|root, window, cx| {
            let list = root.pages.timeline.list.focus_handle(cx, true);
            window.focus(&list, cx);
        });
        shell.press("down");
        assert!(
            shell
                .read(|root| root.pages.timeline.list.active(count))
                .is_some_and(|active| active > count - 40),
            "the first move starts in the visible part of the long timeline"
        );
        crate::gui::kit::key_list::take_visits();
        shell.press("down pagedown end up home");
        let keys = crate::gui::kit::key_list::take_visits();
        shell.press("end");
        let last = shell.update_app(|app| {
            let view = app.timeline_page.view(&app.timeline);
            let index = *view.rows.last().expect("rows");
            app.timeline.events()[index].id.clone()
        });
        // Scroll away from the active event. Removing an earlier event must
        // keep the visible event in place and leave Ctrl+C on the active one.
        shell.update(|root, _, _| {
            root.pages
                .timeline
                .list
                .scroll()
                .scroll_to_item_strict(count - 52, gpui::ScrollStrategy::Top);
        });
        let anchor = format!("id:timeline-row-{}", ids[count - 50]);
        let before = shell.expect_unclipped(&anchor);
        let first = ids[0].clone();
        shell.update_app(move |app| app.timeline.remove(&first));
        assert_eq!(shell.expect_unclipped(&anchor), before);
        crate::gui::kit::key_list::take_visits();
        shell.press("ctrl-c");
        let found = crate::gui::kit::key_list::take_visits();
        let link = shell.update_app(move |app| {
            let events = app.timeline.events();
            let days = crate::timeline::day_numbers(events);
            let at = events
                .iter()
                .position(|event| event.id == last)
                .expect("the last event");
            crate::timeline::reference(&events[at], days[at])
        });
        let clipboard = shell.clipboard_text();
        assert_eq!(clipboard, Some(link), "Ctrl+C reached the moved event");
        (keys, found)
    };
    let (small, large) = (visits(5_000), visits(10_000));
    assert!(small.0 > 0, "the keys drew rows");
    assert_eq!(small.0, large.0, "a key costs the rows on screen");
    assert_eq!(
        small.1, large.1,
        "finding the moved event reads as many ids at 10,000 events"
    );
}

/// Narrow (the open event takes the list's place). Review of #817 (`m-p0-back-keeps-list`): an
/// event opened from a row far down the list, then All events: the list is back at its place.
/// Review of #827 (`m-p0-short-detail-footer`): with the Add result and its Undo in the footer,
/// at every height of the sweep the header and the footer leave the form room, or the header
/// scrolls with the form: wheel steps over the form bring its Kind whole into view above the
/// footer.
#[test]
fn narrow_back_keeps_the_list_and_a_short_form_reaches_its_kind() {
    let (mut shell, ids) = long_timeline("timeline-narrow", size(px(600.0), px(600.0)));
    let row = |shell: &mut Shell, at: usize| shell.bounds(&format!("id:timeline-row-{}", ids[at]));
    let place = row(&mut shell, 55).expect("the row of Stop 55, in view");
    shell.click(&format!("id:timeline-row-{}", ids[55]));
    assert_eq!(selected(&mut shell).as_deref(), Some(ids[55].as_str()));
    assert!(
        row(&mut shell, 55).is_none(),
        "the form takes the list’s place"
    );
    shell.click("All events");
    assert_eq!(
        row(&mut shell, 55),
        Some(place),
        "m-p0-back-keeps-list: the list is back at its place"
    );
    for height in (260..=420).step_by(8) {
        let window = size(px(600.0), px(height as f32));
        let (mut shell, _) = long_timeline("timeline-narrow-short", window);
        shell.click_through(&["More actions for adding events", "Major event"]);
        let footer = shell
            .bounds("Undo add Major event")
            .unwrap_or_else(|| panic!("{window:?}: the footer holds the Add result"))
            .top();
        let kind = |shell: &mut Shell| shell.expect_bounds("Kind of event", "the form’s Kind");
        let title = |shell: &mut Shell| shell.expect_bounds("Title", "the Title field").bottom();
        let back = shell.expect_bounds("All events", "All events").bottom();
        let whole = |shell: &mut Shell| {
            let rect = kind(shell);
            rect.top() >= title(shell).max(back) && rect.bottom() <= footer
        };
        let factor = shell.read_app(|app| app.touchpad_speed.factor());
        let mut steps = 0;
        while !whole(&mut shell) && steps < 80 {
            // Over the form's room, towards the Kind: under the back line when the header
            // scrolls with the form, under the Title when it stays.
            let top = if steps % 2 == 0 {
                back
            } else {
                title(&mut shell).max(back)
            };
            let at = gpui::point(window.width / 2.0, (top.min(footer) + footer) / 2.0);
            // 20 px steps: the app multiplies a touchpad's scroll by the DM's speed
            // (`gui::touchpad`), so the step is asked for over that factor.
            let step = px(20.0 / factor);
            let by = if kind(&mut shell).top() < title(&mut shell).max(back) {
                step
            } else {
                -step
            };
            shell.scroll(
                at,
                gpui::ScrollDelta::Pixels(gpui::point(px(0.0), by)),
                gpui::Modifiers::default(),
            );
            steps += 1;
        }
        let reached = kind(&mut shell);
        assert!(
            whole(&mut shell),
            "m-p0-short-detail-footer: at {window:?} the form’s Kind comes whole above the \
             footer at {footer:?}: {reached:?}"
        );
    }
}

/// An open fight's result on its Timeline row is a link back to its run. The link keeps its own
/// keys inside the key list: Tab from the row reaches it, and its Enter goes back to the run in
/// place of the row's Enter.
#[test]
fn an_open_fights_result_links_back_to_its_run() {
    const NAME: &str = "timeline-open-fight";
    let mut shell = Shell::new(NAME, Seed::Campaign);
    crate::gui::pages::run::test_open::open_saved(&mut shell, crate::fixtures::RUN);
    shell.update(|root, _, cx| root.show_page(crate::Page::Timeline, cx));
    let event = shell.read_app(|app| {
        let run = app.timeline_page.open_run.expect("the open run");
        app.timeline
            .events()
            .iter()
            .find(|event| event.run == Some(run))
            .map(|event| event.id.clone())
            .expect("the open fight's event")
    });
    let link = format!("id:timeline-run-{event}");
    shell.expect_bounds(&link, "the result is a link");
    let row = format!("id:timeline-row-{event}");
    shell.click(&row);
    let title = shell.expect_unclipped("Title");
    shell.expect_no_target("Kind of event", "the run owns this fight");
    shell.right_click(&row);
    shell.click("Copy link");
    shell.expect_unclipped(&link);
    assert_eq!(
        shell.expect_unclipped("Title"),
        title,
        "copying does not move the form"
    );
    assert_eq!(
        shell
            .visible_words()
            .filter(|text| *text == "Copied")
            .count(),
        1,
        "one receipt for the fight in the list and form"
    );
    shell.click(&row);
    shell.press("tab enter");
    assert_eq!(
        shell.read(|root| root.app.page),
        crate::Page::Run,
        "the link's Enter went back to the run"
    );

    // The run file advanced a round, but the first write of its Timeline event
    // failed. The restored run must find that event before it reports its round.
    let (run, round) = shell.read_run(|run| (run.id(), run.state().round));
    shell.update(|root, _, _| {
        let book = &mut root.app.timeline;
        let path = book.path().unwrap().to_owned();
        fs::create_dir(&path).unwrap();
        assert!(book.edit_event(&event, |e| {
            e.notes = "The ogre fled.".into();
            e.result = format!("Round {}", round.saturating_sub(1));
        }));
        book.save();
        fs::remove_dir(&path).unwrap();
        assert!(book.not_saved());
        root.checkpoint();
    });
    let mut shell = shell.restart(NAME, crate::gui::harness::Exit::Crash);
    shell.read_app(|app| {
        let mut fights = app.timeline.events().iter().filter(|e| e.run == Some(run));
        let restored = fights.next().expect("the fight returns");
        assert!(fights.next().is_none(), "one event for the open fight");
        assert_eq!(restored.id, event);
        assert_eq!(restored.notes, "The ogre fled.");
        assert_eq!(restored.result, format!("Round {round}"));
    });
}

#[test]
fn linked_fights_keep_their_kind_and_offer_a_separate_rest() {
    let mut shell = Shell::new("timeline-linked", Seed::Plain);
    shell.click("Timeline");
    let fight = events(&mut shell)
        .into_iter()
        .rev()
        .find(|e| e.run.is_some() && e.own_session().is_some())
        .unwrap();
    shell.click(&format!("id:timeline-row-{}", fight.id));
    shell.update_app(|app| {
        let book = &mut app.timeline;
        book.choose(
            &book.of_event(&fight.id),
            crate::timeline::EventChoice::Kind {
                from: Kind::Encounter,
                to: Kind::LongRest,
            },
        );
        book.set_restores(&fight.id, true);
    });
    shell.click("Add long rest after fight");
    shell.click("Count for starting HP");
    let all = events(&mut shell);
    let at = all.iter().position(|event| event.id == fight.id).unwrap();
    let state = crate::timeline::party_state(&all, fight.own_session());
    assert_eq!(
        (&all[at], all[at + 1].kind, state.rested, state.fights.len()),
        (&fight, Kind::LongRest, true, 0)
    );
    shell.click("Undo change to starting HP");
    let next = all.last().unwrap().own_session();
    shell.update_and_notify(|root| {
        root.app.timeline.edit_event(&fight.id, |event| {
            event.record_play(next, 3);
        });
        root.app.sessions.send_next_event_to(next);
        root.app.timeline_page.select(Some(fight.id.clone()));
    });
    let carry = |shell: &mut Shell| {
        let all = events(shell);
        [fight.own_session(), next]
            .map(|session| crate::timeline::party_state(&all, session).fights)
    };
    let before = carry(&mut shell);
    assert!(
        shell.shows_text("Rest · Session 8"),
        "the rest names the continued session before adding"
    );
    shell.click_through(&["Add long rest after fight", "Count for starting HP"]);
    assert_eq!(
        carry(&mut shell),
        [before[0].clone(), vec![]],
        "only Session 8 starts rested"
    );
    shell.click("Undo change to starting HP");
    assert_eq!(
        carry(&mut shell),
        before,
        "Undo restores both sessions’ fight history"
    );
}

#[test]
fn manual_rolls_in_the_plan_and_timeline() {
    use crate::gui::pages::sessions::tests::{new_session_on_page, plan_travel_on_new_day};
    let views = crate::gui::harness::layouts("timeline-rolls", Seed::Campaign, |shell| {
        shell.update_app(|app| {
            let campaign = app.campaigns.active_campaign().unwrap();
            fs::write(campaign.path.join("Road.md"), ROAD).unwrap();
            app.lookup.refresh();
        });
        new_session_on_page(shell, "Ambush");
        let first = shell.selected_session();
        crate::gui::pages::sessions::tests::new_session(shell, "Crossing");
        plan_travel_on_new_day(shell);
        let journey = events(shell).last().unwrap().id.clone();
        shell.update_and_notify(|root| {
            root.app.timeline.edit_event(&journey, |event| {
                event.checks_table = Some("road".into());
                event.duration = "3 days".into();
            });
        });
        shell.click("Travel");
        let checks = |shell: &mut Shell| {
            shell.read_app(|app| {
                app.timeline.events()[app.timeline.position(&journey).unwrap()]
                    .checks
                    .clone()
            })
        };
        for host in ["plan", "timeline"] {
            if host == "timeline" {
                shell.click(&format!("id:plan-event-timeline-{journey}"));
            }
            shell.type_in("Enter a roll for Day 1", "16");
            shell.type_in("Enter a roll for Day 2", "25");
            // Leave room below the centre of the batch button at the plan’s scroll edge.
            let batch = shell.scroll_into_view("Roll empty rows (1)");
            let speed = shell.read_app(|app| app.touchpad_speed.factor());
            shell.scroll(
                batch,
                gpui::ScrollDelta::Pixels(point(px(0.), px(-20. / speed))),
                gpui::Modifiers::default(),
            );
            shell.capture_layout(&format!("manual-checks-{host}"));
            shell.expect_unclipped("Use roll for Day 1");
            shell.expect_unclipped("Roll empty rows (1)");
            if shell.size() == size(px(1200.), px(800.)) {
                shell.click("Roll empty rows (1)");
                assert_eq!(
                    checks(shell)
                        .iter()
                        .map(|check| check.at)
                        .collect::<Vec<_>>(),
                    [Some(48)],
                    "{host} rolls only Day 3"
                );
                shell.click("Use roll for Day 2");
                assert_eq!(checks(shell).len(), 1, "{host} rejects 25 on a d20");
                shell.click("Use roll for Day 1");
                assert!(
                    checks(shell)[0].words.starts_with("16 · "),
                    "{host} records the player's 16"
                );
                shell.click("Clear the check for Day 1");
                shell.click("Clear the check for Day 3");
            }
        }
        let session = shell.selected_session();
        shell.update_and_notify(|root| {
            let book = &mut root.app.timeline;
            let fight = book.add(Kind::Encounter, first);
            book.edit_event(&fight, |event| {
                event.run = Some(uuid::Uuid::from_u128(1));
                event.record_play(session, 1);
            });
            for _ in 0..60 {
                book.add(Kind::Event, None);
            }
            root.app.sessions.send_next_event_to(session);
            root.app.timeline_page.reveal(&fight, book);
        });
        shell.capture_layout("timeline-rest-destination");
        shell.expect_unclipped("Add long rest after fight");
        (
            shell.expect_unclipped("Title").size.width,
            shell.whole_rows("timeline-row-t-"),
        )
    });
    assert!(
        views.desktop.0 > views.narrow.0,
        "width gives the linked fight more title space"
    );
    assert!(
        views.tall.1 > views.desktop.1,
        "height keeps more events beside the fight"
    );
}

#[test]
fn list_formats_timeline() {
    use crate::gui::harness::{list_capture, list_formats};
    list_formats("list-timeline", |shell, size| {
        let path = crate::sessions::folder(&shell.campaign())
            .unwrap()
            .join(crate::timeline::FILE);
        let prose = "The toll keeper has a silver bell.";
        let text = format!("{}\n{prose}\n", fs::read_to_string(&path).unwrap());
        fs::write(&path, &text).unwrap();
        shell.click_through(&["Timeline", "id:timeline-row-t-f3-road"]);
        assert!(shell.has_target("More actions for Old bridge"));
        list_capture(shell, size, "01-timeline-dm-prose");
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
        let changed = text
            .replace("## Day 1:", "## Day 5:")
            .replace("Old bridge", "Stone bridge");
        assert!(changed.contains("Day 5:"));
        fs::write(&path, &changed).unwrap();
        shell.update_app(|app| app.timeline.reload());
        shell.click("id:timeline-row-t-f3-road");
        assert!(shell.has_target("More actions for Stone bridge"));
        list_capture(shell, size, "15-edited-day");
        assert_eq!(fs::read_to_string(&path).unwrap(), changed);
        shell.type_in("Where", "North ford");
        shell.press("ctrl-s");
        let saved = fs::read_to_string(&path).unwrap();
        for words in [
            "## Day 1:",
            "North ford",
            prose,
            "^t-f3-road",
            "Stone bridge",
        ] {
            assert!(saved.contains(words), "{words} in {saved}");
        }
        list_capture(shell, size, "16-renumbered-day");
        shell.update_and_notify(|root| {
            root.app.timeline.edit_event("t-f3-road", |event| {
                event.checks_table = Some(String::new());
            });
        });
        shell.click("More actions for Stone bridge");
        list_capture(shell, size, "17-timeline-checks-menu");
        shell.press("escape");

        // Picking a place is a single field edit. The input keeps the keyboard and its
        // earlier history, including across the book's autosave.
        let location = "North ford bridge";
        crate::world::create_entry(
            &shell.campaign(),
            location,
            &crate::world::WorldType::LOCATION,
        )
        .unwrap();
        shell.update_app(|app| app.lookup.refresh());
        shell.click("Where");
        let where_before = shell.expect_unclipped("Where");
        let after_before = shell.expect_bounds("Place this event after", "the time order");
        shell.press("ctrl-a");
        shell.insert_text("North");
        let use_place = format!("Use {location}");
        shell.expect_unclipped(&use_place);
        assert_eq!(shell.expect_unclipped("Where"), where_before);
        assert_eq!(
            shell.expect_bounds("Place this event after", "the time order"),
            after_before
        );
        list_capture(shell, size, "timeline-location-suggestion");
        let check_place = |shell: &mut Shell, expected: &str| {
            shell.advance_clock(std::time::Duration::from_secs(3));
            shell.settle();
            let place = |rows: Vec<crate::timeline::Event>| {
                rows.into_iter()
                    .find(|event| event.id == "t-f3-road")
                    .unwrap()
                    .place
            };
            assert_eq!(place(events(shell)), expected, "the event follows Where");
            let disk = fs::read_to_string(&path).unwrap();
            assert_eq!(
                place(crate::timeline::parse(&disk).unwrap()),
                expected,
                "autosaved Where"
            );
        };
        shell.press("shift-tab enter");
        check_place(shell, location);
        shell.press("ctrl-z");
        check_place(shell, "North");
        shell.click(&use_place);
        check_place(shell, location);
        shell.press("ctrl-z");
        check_place(shell, "North");
        shell.press("ctrl-z");
        check_place(shell, "North ford");
        shell.press("ctrl-shift-z ctrl-shift-z");
        check_place(shell, location);

        // A reload between a draw and the next key wins, even if it loaded the same
        // words that Undo would have restored. Redo must not put the old value back.
        let disk = fs::read_to_string(&path)
            .unwrap()
            .replace(location, "North");
        fs::write(&path, disk).unwrap();
        shell.update_then_press(
            |root, _, cx| {
                root.app.timeline.reload();
                cx.notify();
            },
            "ctrl-z",
        );
        shell.press("ctrl-shift-z");
        check_place(shell, "North");
    });
}
