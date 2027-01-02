#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use crate::fixtures::Seed;
use crate::gui::harness::{MouseInput, Query, Shell, pointer};
use crate::gui::pages::sessions::tests::{
    bad_fight_links, change_note_outside, new_session, new_session_on_page, session_file,
};
use crate::gui::theme::{FOCUS_WIDTH, HAIRLINE_WIDTH};
use crate::sessions::page::PlanAct;
use crate::timeline::{Event, Kind, Moment};
use gpui::{px, size};
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;
use uuid::Uuid;

pub(crate) const ROAD: &str = "# Road\n\n## On the road\n\n<!-- splat:rolls key=road dice=1d20 per=day -->\n\n| d20 | On the road |\n| --- | --- |\n| 1-14 | Nothing stirs. |\n| 15-17 | [[Bridge Ambush]] waits by the old quarry gate, where the road narrows between walls of loose stone. |\n| 18-20 | A toll gang blocks the way: [[Shrine of Cinders]]. |\n";
const NOTES: &str = "Notes on this event";
const ADD_TO: &str = "Session for new events";

pub(crate) fn events(shell: &mut Shell) -> Vec<Event> {
    shell.read_app(|app| app.timeline.events().to_vec())
}

pub(crate) fn event(shell: &mut Shell, id: &str) -> Event {
    let events = events(shell);
    events.into_iter().find(|event| event.id == id).unwrap()
}

fn kinds(shell: &mut Shell) -> Vec<Kind> {
    events(shell).iter().map(|event| event.kind).collect()
}

fn ids(shell: &mut Shell) -> Vec<String> {
    events(shell).into_iter().map(|event| event.id).collect()
}

fn file(shell: &mut Shell) -> PathBuf {
    shell.read_app(|app| app.timeline.path().unwrap().to_owned())
}

fn on_disk(path: &Path, id: &str) -> Event {
    let events = crate::timeline::parse(&fs::read_to_string(path).unwrap()).unwrap();
    events.into_iter().find(|event| event.id == id).unwrap()
}

pub(crate) fn sync_story(shell: &mut Shell, outside: &[Event]) -> String {
    let text = crate::timeline::formats::render(outside, &Default::default());
    fs::write(file(shell), &text).unwrap();
    shell.advance_clock(Duration::from_secs(2));
    shell.settle();
    assert!(
        events(shell) == outside,
        "the disk poll ran before the answer"
    );
    shell.settle();
    text
}

fn row(id: &str) -> String {
    format!("id:timeline-row-{id}")
}

#[track_caller]
pub(crate) fn expect_active(shell: &mut Shell, id: &str) {
    let rows = rows(shell);
    let active = shell.read(|root| root.pages.timeline.list.active(rows.len()));
    assert_eq!(ids(shell)[rows[active.unwrap()]], id);
    let event = shell.expect_unclipped(&row(id));
    let ring = shell.expect_unclipped("Keyboard row");
    assert!(ring.contains(&event.center()), "{id}");
}

fn open(shell: &mut Shell, id: &str) {
    let id = id.to_owned();
    shell.update_and_notify(|root| root.app.timeline_page.selected = Some(id));
}

fn show_row(shell: &mut Shell, at: usize) {
    shell.update_and_notify(|root| {
        root.app.timeline.reveal = Some(root.app.timeline.events()[at].id.clone());
    });
}

fn selected(shell: &mut Shell) -> Option<String> {
    shell.read_app(|app| app.timeline_page.selected.clone())
}

fn current_session(shell: &mut Shell) -> Option<Uuid> {
    shell.read_app(|app| app.sessions.current())
}

fn list_focused(shell: &mut Shell) -> bool {
    shell.read_root_window(|root, window, _| root.pages.timeline.list.focused(window))
}

fn rows(shell: &mut Shell) -> Vec<usize> {
    shell.update_app(|app| app.timeline_page.view(&app.timeline).unwrap().to_vec())
}

fn edit(shell: &mut Shell, id: &str, change: impl FnOnce(&mut Event)) {
    shell.update_and_notify(|root| root.app.timeline.edit_event(id, change));
}

fn add_road(shell: &mut Shell) {
    fs::write(shell.campaign().path.join("Road.md"), ROAD).unwrap();
    shell.update_app(|app| app.lookup.refresh());
}

/// Make the folder of the Timeline read-only for the time of `act`.
fn read_only(shell: &mut Shell, act: impl FnOnce(&mut Shell)) {
    let path = file(shell);
    let folder = path.parent().unwrap();
    let kept = fs::metadata(folder).unwrap().permissions();
    fs::set_permissions(folder, fs::Permissions::from_mode(0o555)).unwrap();
    act(shell);
    fs::set_permissions(folder, kept).unwrap();
}

#[test]
fn a_later_deletion_replaces_the_hidden_lists_request() {
    let mut shell = Shell::new("timeline-under-details", Seed::Campaign);
    new_session_on_page(&mut shell, "Camp");
    shell.click("Play session");
    let [a, b, c] = shell.update_app(|app| {
        ["Ford", "Mill", "Gate"].map(|title| {
            let id = app.timeline.add(Kind::Event, None);
            app.timeline.edit_event(&id, |e| e.title = title.into());
            id
        })
    });
    shell.click("Timeline");
    shell.press("ctrl-j");
    shell.click(&row(&b));
    shell.expect_unclipped("All events");
    shell.click("Kind of event");
    shell.press("escape");
    shell.expect_focus("Kind of event");
    shell.press("escape");
    assert!(
        shell.notes_open(),
        "Escape leaves event details before Notes"
    );
    assert_eq!(selected(&mut shell), None);
    shell.click(&row(&b));
    shell.click_through(&["More actions for Mill", "Delete event"]);
    shell.click(&row(&a));
    shell.click("Undo delete Mill");
    assert_eq!(selected(&mut shell).as_ref(), Some(&a));
    shell.click_through(&["More actions for Ford", "Delete event"]);
    shell.press("f12");
    expect_active(&mut shell, &b);
    shell.press("delete");
    assert_eq!(ids(&mut shell), [c]);

    use crate::gui::pages::sessions::tests::{Corner, page_blank};
    let blank = page_blank(&mut shell, Corner::BottomLeft);
    shell.press("home enter");
    shell.click("Title");
    shell
        .update(|_, window, cx| crate::gui::kit::field::compose_in_focused_field("か", window, cx));
    shell.click_at(blank);
    shell.expect_focus("Title");
}

#[test]
fn events_are_added_edited_moved_and_deleted() {
    let mut shell = Shell::new("timeline-events", Seed::Campaign);
    new_session_on_page(&mut shell, "Camp");
    shell.click("Timeline");
    shell.capture("timeline__01-empty__1200x800");
    shell.press("ctrl-n");
    assert!(events(&mut shell).is_empty(), "the DM chooses the kind");
    shell.click(Query::menu("Travel"));
    assert_eq!(kinds(&mut shell), [Kind::Travel]);
    shell.click("Undo add Travel");
    shell.press("ctrl-n enter");
    let day = events(&mut shell)[0].id.clone();
    shell.right_click(&row(&day));
    shell.click("Copy day link for Splat");
    assert!(shell.shows_text("Copied for Splat"));

    shell.click_through(&[ADD_TO, "No session", "Add long rest to Timeline"]);
    let rest = events(&mut shell)[1].clone();
    assert_eq!(rest.kind, Kind::LongRest);
    assert!(!rest.restores && rest.session.is_none());
    assert_eq!(selected(&mut shell), Some(rest.id.clone()));
    shell.expect_no_target("Party starts at full HP", "the rest has no session");
    shell.expect_contains("This rest has no session, so it does not change starting HP.");
    shell.expect_bounds("Undo add Long rest", "the act has its Undo");
    shell.type_text("Rest at the mill");
    shell.press("enter");
    assert!(list_focused(&mut shell));
    shell.capture("timeline-events__named-rest__1200x800");
    expect_active(&mut shell, &rest.id);
    assert_eq!(event(&mut shell, &rest.id).title, "Rest at the mill");

    shell.type_in("Session of this event", "Camp");
    shell.press("enter");
    let restores = |shell: &mut Shell| event(shell, &rest.id).restores;
    assert!(!restores(&mut shell));
    shell.click("Party starts at full HP");
    assert!(restores(&mut shell));
    shell.click("Party starts at full HP");
    shell.press("ctrl-z");
    assert!(restores(&mut shell), "Ctrl+Z takes the last act back");

    for by_key in [false, true] {
        if by_key {
            shell.press("f12");
            expect_active(&mut shell, &rest.id);
            shell.press("delete");
        } else {
            shell.click_through(&["More actions for Rest at the mill", "Delete event"]);
        }
        assert_eq!(kinds(&mut shell), [Kind::Day]);
        assert!(selected(&mut shell).is_none() && list_focused(&mut shell));
        if by_key {
            shell.press("ctrl-z");
        } else {
            shell.click("Undo delete Rest at the mill");
        }
        assert_eq!(selected(&mut shell), Some(rest.id.clone()));
        assert_eq!(event(&mut shell, &rest.id).title, "Rest at the mill");
        assert!(list_focused(&mut shell));
        assert_eq!(
            shell.read(|root| root.pages.timeline.list.active(2)),
            Some(1)
        );
    }

    shell.update(super::close_details);
    shell.press("home down enter");
    assert_eq!(selected(&mut shell), Some(rest.id.clone()));
    shell.update(super::focus_list);
    shell.press("f2");
    shell.expect_focus("Title");
    shell.type_text("Rest at the ford");
    shell.press("enter");
    shell.expect_words("Renamed “Rest at the mill” to “Rest at the ford”.");
    shell.press("ctrl-z");
    assert_eq!(event(&mut shell, &rest.id).title, "Rest at the mill");
    shell.update(super::focus_list);
    shell.press("shift-f10");
    shell.click(Query::menu("Copy link"));
    let link = shell.read(|root| super::event_reference(root, &rest.id));
    assert_eq!(shell.clipboard_text(), link);
    shell.update(super::focus_list);
    shell.press("alt-up");
    assert_eq!(kinds(&mut shell), [Kind::LongRest, Kind::Day]);
    shell.click("Undo move Rest at the mill");
    assert_eq!(kinds(&mut shell), [Kind::Day, Kind::LongRest]);

    // Space opens and stays on the list. A command before the pause takes the ring's row.
    shell.update(super::focus_list);
    for (keys, open, target) in [
        ("home space down", &day, &rest.id),
        ("alt-up", &rest.id, &rest.id),
        ("alt-down", &rest.id, &rest.id),
        ("home space down ctrl-, ctrl-alt-4", &day, &day),
        ("down alt-up", &rest.id, &rest.id),
        ("down space up", &day, &rest.id),
    ] {
        shell.press(keys);
        assert_eq!(selected(&mut shell).as_deref(), Some(open.as_str()));
        expect_active(&mut shell, target);
    }
    assert_eq!(kinds(&mut shell), [Kind::LongRest, Kind::Day]);
    shell.press("delete");
    assert_eq!(ids(&mut shell), std::slice::from_ref(&day));
    shell.click("Undo delete Rest at the mill");
    assert_eq!(kinds(&mut shell), [Kind::LongRest, Kind::Day]);
    assert_eq!(selected(&mut shell).as_ref(), Some(&day));
    shell.press("f12");
    expect_active(&mut shell, &rest.id);
    shell.capture("timeline-events__restored-beside-day__1200x800");
    shell.press("ctrl-z");
    assert_eq!(kinds(&mut shell), [Kind::Day, Kind::LongRest]);
    shell.update(super::focus_list);
    shell.press("home");
    expect_active(&mut shell, &day);
    shell.press("delete");
    assert_eq!(kinds(&mut shell), [Kind::LongRest]);
    shell.click("Undo delete Day 1");
    assert_eq!(kinds(&mut shell), [Kind::Day, Kind::LongRest]);

    open(&mut shell, &rest.id);
    shell.press("ctrl-s");
    let path = file(&mut shell);
    shell.replace_in("Title", "Rest at the old mill");
    let marks = |_: &mut Shell| crate::gui::kit::probe::find_all("Unsaved").len();
    assert_eq!(marks(&mut shell), 2, "the row and the title have the mark");
    shell.press("ctrl-s");
    assert_eq!(on_disk(&path, &rest.id).title, "Rest at the old mill");
    assert_eq!(marks(&mut shell), 0);
}

#[test]
fn undo_names_a_hidden_event_before_taking_its_saved_words() {
    let mut shell = Shell::new("timeline-hidden-undo", Seed::Campaign);
    shell.click_through(&["Timeline", "Start Day 1"]);
    let day = selected(&mut shell).unwrap();
    shell.press("ctrl-n");
    shell.click(Query::menu("Travel"));
    let travel = selected(&mut shell).unwrap();
    shell.type_text("Quarry");
    shell.press("enter");
    shell.type_in(NOTES, "Three lost dwarves");
    shell.press("ctrl-s");
    let path = file(&mut shell);
    let saved = fs::read(&path).unwrap();
    assert_eq!(on_disk(&path, &travel).notes, "Three lost dwarves");
    dismiss(&mut shell);
    shell.click("Days");
    shell.click(&row(&day));
    assert!(list_focused(&mut shell));
    assert_eq!(rows(&mut shell), [0]);
    for keys in ["ctrl-z", "f6 ctrl-z"] {
        shell.press(keys);
        assert_eq!(
            fs::read(&path).unwrap(),
            saved,
            "{keys} only names the change"
        );
        assert_eq!(selected(&mut shell).as_ref(), Some(&day));
        shell.expect_contains("Timeline · Added “Quarry”. Press again to undo.");
    }
    shell.press("ctrl-z");
    assert_eq!(ids(&mut shell), std::slice::from_ref(&day));
    let removed = fs::read(&path).unwrap();
    assert_ne!(removed, saved);
    shell.press("ctrl-shift-z");
    shell.expect_contains("Timeline · Added “Quarry”. Press again to redo.");
    assert_eq!(fs::read(&path).unwrap(), removed);
    shell.press("ctrl-shift-z ctrl-s");
    assert_eq!(fs::read(&path).unwrap(), saved);
    shell.click(&row(&travel));
    shell.press("ctrl-z");
    assert_eq!(ids(&mut shell), [day], "one press from the open event");
    shell.press("ctrl-shift-z ctrl-s");
    assert_eq!(fs::read(&path).unwrap(), saved);

    // The refusal must not consume the event. Its owner is hidden on both tries.
    shell.click(&row(&travel));
    shell.press("ctrl-z");
    assert_eq!(fs::read(&path).unwrap(), removed);
    shell.show_page(crate::Page::World);
    fs::remove_file(&path).unwrap();
    shell.press("ctrl-shift-z ctrl-shift-z");
    assert!(!path.exists(), "Redo must not start a new timeline");
    shell.expect_contains("copy the text from Recent actions");
    shell.capture("timeline-refused-redo__missing-file__1200x800");
    shell.click("Recent actions");
    shell.click_starting("Copy text · Redo failed · ");
    let story = crate::timeline::formats::read(std::str::from_utf8(&saved).unwrap(), None).story;
    let piece = story.pieces.iter().find(|p| p.event.id == travel).unwrap();
    shell.expect_clipboard(&piece.words, "all the original event Markdown");
    assert!(!path.exists());
    fs::write(&path, &removed).unwrap();
    shell.press("ctrl-shift-z");
    shell.expect_contains("Timeline · Added “Quarry”. Press again to redo.");
    assert_eq!(fs::read(&path).unwrap(), removed);
    shell.press("ctrl-shift-z");
    shell.show_page(crate::Page::Timeline);
    shell.press("ctrl-s");
    assert_eq!(fs::read(&path).unwrap(), saved, "same id, place and notes");
}

#[test]
fn redo_names_a_hidden_event_before_deleting_it_again() {
    let mut shell = Shell::new("timeline-hidden-delete", Seed::Campaign);
    shell.click_through(&["Timeline", "Start Day 1"]);
    let day = selected(&mut shell).unwrap();
    shell.type_in(NOTES, "Meet at the ferry.");
    shell.click("Add Travel");
    let travel = selected(&mut shell).unwrap();
    shell.type_text("Quarry");
    shell.type_in(NOTES, "Three lost dwarves");
    shell.press("ctrl-s");
    let path = file(&mut shell);
    let saved = fs::read(&path).unwrap();
    assert_eq!(on_disk(&path, &travel).notes, "Three lost dwarves");
    shell.click(&row(&travel));
    shell.press("delete ctrl-s");
    let removed = fs::read(&path).unwrap();
    assert_ne!(removed, saved);
    assert_eq!(on_disk(&path, &day).notes, "Meet at the ferry.");
    shell.press("ctrl-z ctrl-s");
    assert_eq!(fs::read(&path).unwrap(), saved);
    assert_eq!(selected(&mut shell).as_ref(), Some(&travel));
    shell.press("ctrl-shift-z ctrl-s");
    assert_eq!(fs::read(&path).unwrap(), removed, "one press while open");
    shell.press("ctrl-z ctrl-s");
    shell.click(&row(&day));
    for keys in ["ctrl-shift-z", "f6 ctrl-shift-z"] {
        shell.press(keys);
        assert_eq!(selected(&mut shell).as_ref(), Some(&day));
        assert_eq!(event(&mut shell, &travel).notes, "Three lost dwarves");
        assert_eq!(fs::read(&path).unwrap(), saved);
        shell.expect_contains("Timeline · Deleted “Quarry”");
        shell.expect_contains("Press again to redo.");
    }
    shell.press("ctrl-shift-z ctrl-s");
    assert_eq!(ids(&mut shell), [day]);
    assert_eq!(fs::read(&path).unwrap(), removed);
    shell.press("ctrl-z ctrl-s");
    assert_eq!(fs::read(&path).unwrap(), saved);
}

#[test]
fn a_refused_redo_waits_for_the_other_events_and_keeps_its_turn() {
    let mut shell = Shell::new("timeline-redo-order", Seed::Campaign);
    shell.click_through(&["Timeline", "Start Day 1"]);
    let day = selected(&mut shell).unwrap();
    let [a, b] = ["A bell rang.", "The riders returned."].map(|notes| {
        let id = shell.add_day_to_undo();
        let words = shell.update_app(|app| {
            let book = &mut app.timeline;
            assert!(book.edit_event(&id, |event| event.notes = notes.into()));
            book.acts.next(false).unwrap().label
        });
        (id, words)
    });
    assert_ne!(a.1, b.1);
    shell.press("ctrl-s");
    let path = file(&mut shell);
    let saved = fs::read(&path).unwrap();
    shell.show_page(crate::Page::World);
    shell.press("ctrl-z ctrl-z ctrl-z ctrl-z");
    assert_eq!(ids(&mut shell), [day]);
    let removed = fs::read(&path).unwrap();
    fs::remove_file(&path).unwrap();
    // The first refusal gives the ordinary Redo of B its turn. Then A and B
    // alternate, even though each new refusal replaces the previous message.
    for words in [&a.1, &b.1, &a.1, &b.1] {
        shell.press("ctrl-shift-z");
        shell.expect_contains(&format!("{words} Press again to redo."));
        shell.press("ctrl-shift-z");
        assert!(!path.exists());
    }
    fs::write(&path, removed).unwrap();
    for (id, words) in [a, b] {
        shell.day_after_refusal("redo", &id, &words);
    }
    shell.show_page(crate::Page::Timeline);
    shell.press("ctrl-s");
    assert_eq!(fs::read(&path).unwrap(), saved);
}

#[test]
fn the_kind_gives_the_usual_length_and_its_undo_keeps_a_typed_one() {
    let mut shell = Shell::new("timeline-hints", Seed::Campaign);
    shell.click_through(&["Timeline", "Start Day 1", "Add long rest to Timeline"]);
    shell.expect_unclipped("Hint for How long: 8 hours");
    shell.choose_menu("Kind of event", "Short rest");
    assert_eq!(events(&mut shell)[1].minutes(), 60);
    shell.expect_unclipped("Hint for How long: 1 hour");
    shell.click("World");
    shell.key_down("ctrl-z");
    shell.key_down("ctrl-z");
    shell.key_up("ctrl-z");
    shell.capture("undo__timeline-from-world__1200x800");
    assert_eq!(
        events(&mut shell)[1].minutes(),
        60,
        "a held key only names the change"
    );
    shell.press("f6 ctrl-z");
    assert_eq!(
        events(&mut shell)[1].minutes(),
        60,
        "another input cancels confirmation"
    );
    shell.press("ctrl-z");
    shell.press("ctrl-shift-z");
    assert_eq!(
        events(&mut shell)[1].minutes(),
        480,
        "name the hidden Redo first"
    );
    shell.press("ctrl-shift-z");
    assert_eq!(
        events(&mut shell)[1].minutes(),
        60,
        "confirm each direction once"
    );
    shell.click_through(&["Timeline", "Recent actions", "Undo change to Kind"]);
    assert_eq!(events(&mut shell)[1].minutes(), 480);
    shell.type_in("How long", "3 hours");
    shell.choose_menu("Kind of event", "Short rest");
    shell.click("Undo change to Kind");
    assert_eq!(events(&mut shell)[1].duration, "3 hours");
    shell.click("How long");
    shell.press("ctrl-z");
    assert!(events(&mut shell)[1].duration.is_empty());

    // A double click on an add button is one event.
    let record = shell.scroll_into_view("Record fight");
    shell.click_at_count(record, 1);
    shell.click_at_count(record, 2);
    assert_eq!(events(&mut shell).len(), 3, "one fight more");
    shell.type_text("Brawl at the inn");
    shell.press("ctrl-s");
    let path = file(&mut shell);
    let fight = events(&mut shell).remove(2);
    assert_eq!((fight.kind, fight.run), (Kind::Encounter, None));
    assert_eq!(on_disk(&path, &fight.id), fight);
    shell.expect_bounds("Kind of event", "no run gives the kind");
}

#[test]
fn a_journey_can_start_the_clock_before_existing_events() {
    let mut shell = Shell::new("timeline-start-clock", Seed::Campaign);
    shell.click("Timeline");
    shell.expect_unclipped("Start Day 1");
    shell.expect_no_target("Record fight", "Day 1 comes first");
    shell.choose_menu("Add another event", "Travel");
    shell.type_in("How long", "3 miles");
    shell.expect_contains("Try 3h or 2 days.");
    shell.replace_in("How long", "two days and 24h");
    shell.expect_words("= 3 days");
    assert!(
        !shell.has_text(|text| text.contains("Not counted") || text.contains("Try 3h or 2 days."))
    );
    let (before, after) = ([Kind::Travel, Kind::Day], [Kind::Day, Kind::Travel]);
    shell.click("Start Day 1");
    shell.expect_unclipped("Before the first event");
    shell.capture("timeline-start-clock__choice__1200x800");
    shell.press("escape");
    assert_eq!(kinds(&mut shell), before[..1]);
    shell.click("Start Day 1");
    shell.press("enter");
    assert_eq!(kinds(&mut shell), after);
    shell.click("Undo add Day 1");
    for (action, order, now) in [
        ("Add day 1 before the first event", &after[..], Some(4320)),
        ("Undo add Day 1", &before[..1], None),
        ("Start Day 1", &before, Some(0)),
        ("Move day 1 before the first event", &after, Some(4320)),
        ("Undo move Day 1", &before, Some(0)),
    ] {
        shell.click(action);
        if action == "Start Day 1" {
            shell.click("Here");
        }
        assert_eq!(kinds(&mut shell), order, "{action}");
        let clock = shell.read_app(|app| app.timeline.shape().now.map(Moment::minute));
        assert_eq!(clock, now, "{action}");
    }
    shell.click("Move day 1 before the first event");
    let road = events(&mut shell)[1].id.clone();
    shell.click(&row(&road));
    shell.expect_words("Ends: Day 4, 00:00");
    shell.press("ctrl-s");
    assert_eq!(
        on_disk(&file(&mut shell), &road).duration,
        "two days and 24h"
    );
    shell.capture("timeline-start-clock__journey__1200x800");
    shell.click("Start Day 4");
    shell.capture("timeline-start-clock__arrival__1200x800");
    shell.click("Start Day 5");
    shell.press("ctrl-s");
    let text = fs::read_to_string(file(&mut shell)).unwrap();
    let days: Vec<_> = text
        .lines()
        .filter(|line| line.starts_with("## Day "))
        .collect();
    assert_eq!(
        days,
        ["## Day 1", "## Day 4", "## Day 5"],
        "arrival and the next day"
    );

    // Each answer checks its own gap and ignores changes to the other one.
    for (from, answer, changed, expected) in [
        ("row", "Before the first event", 0, None),
        ("row", "Before the first event", 2, Some(0)),
        ("row", "Here", 2, None),
        ("row", "Here", 0, Some(3)),
        ("toolbar", "Here", 3, None),
        ("toolbar", "Here", 0, Some(4)),
        ("toolbar", "Before the first event", 0, None),
        ("ctrl-n", "Here", 3, None),
    ] {
        let name = format!("day-gap-{from}-{answer}-{changed}");
        let (mut shell, original) = long_timeline(&name, 3);
        shell.press("ctrl-s");
        if from == "row" {
            shell.click(&row(&original[1]));
            shell.press("ctrl-enter home enter");
        } else if from == "ctrl-n" {
            shell.press("ctrl-n home enter");
        } else {
            shell.click("Start Day 1");
        }
        shell.expect_unclipped(answer);
        let mut outside = events(&mut shell);
        outside.insert(changed, crate::timeline::fixture_event());
        let text = sync_story(&mut shell, &outside);
        shell.press(if answer == "Here" {
            "end enter"
        } else {
            "enter"
        });
        if let Some(at) = expected {
            shell.press("ctrl-s");
            let mut saved =
                crate::timeline::parse(&fs::read_to_string(file(&mut shell)).unwrap()).unwrap();
            assert_eq!(saved.remove(at).kind, Kind::Day, "{name}");
            assert!(saved == outside);
        } else {
            shell.expect_contains("The timeline changed. Nothing moved.");
            assert!(events(&mut shell) == outside);
            assert_eq!(fs::read_to_string(file(&mut shell)).unwrap(), text);
        }
    }

    // The clock disappeared on disk before the next poll.
    let day = shell.scroll_into_view(&format!("id:timeline-add-{}", Kind::Day.word()));
    let outside = [event(&mut shell, &road)];
    let text = crate::timeline::formats::render(&outside, &Default::default());
    fs::write(file(&mut shell), &text).unwrap();
    shell.pointer_batch(Vec::from(pointer::click(
        day,
        gpui::MouseButton::Left,
        Default::default(),
        1,
    )));
    shell.settle();
    shell.expect_contains("The timeline changed. Check where Day 1 starts.");
    assert!(events(&mut shell) == outside);
}

#[test]
fn session_notes_link_to_events() {
    let mut shell = Shell::new("session-notes", Seed::Campaign);
    shell.click("Session");
    new_session(&mut shell, "Ash on the Road");
    let session = shell.selected_session().unwrap();
    shell.click_through(&[
        "Events",
        "Rest",
        "Add long rest to Timeline",
        "Add to notes: Long rest",
    ]);
    shell.update_app(|app| app.sessions.flush());
    let rest = events(&mut shell)[0].clone();
    assert_eq!(rest.session, Some(session));
    shell.click_through(&["Timeline", "Start Day 1", "Here"]);
    shell.click_through(&["Session of this event", "No session"]);
    let day = selected(&mut shell).unwrap();
    assert_eq!(event(&mut shell, &day).session, None);
    shell.click("Undo change to Session");
    assert_eq!(event(&mut shell, &day).session, Some(session));
    shell.click_through(&["Session of this event", "No session"]);
    shell.type_in("Show one session", "ash");
    shell.press("enter");
    assert_eq!(rows(&mut shell), [0]);
    shell.click_through(&["Show one session", "No session"]);
    assert_eq!(rows(&mut shell), [1]);
    shell.type_in("Show one session", "all s");
    assert!(!shell.shows_text(&crate::design::no_matches("choices")));
    shell.press("enter");
    assert_eq!(rows(&mut shell), [0, 1], "the fixed choice has these words");

    let note = session_file(&mut shell);
    let before = fs::read_to_string(&note).unwrap();
    open(&mut shell, &rest.id);
    shell.replace_in("Title", "Rest at the mill");
    shell.click("Update 1 link");
    let updated = fs::read_to_string(&note).unwrap();
    assert!(updated.contains("Rest at the mill"), "{updated}");
    shell.capture("session-notes__18-timeline-event__1200x800");
    shell.click(&format!("id:timeline-event-{}-mention-{session}", rest.id));
    assert_eq!(shell.page(), crate::Page::Sessions);
    shell.press("alt-left");
    shell.click_through(&["Recent actions", "Undo link update"]);
    assert_eq!(fs::read_to_string(&note).unwrap(), before);

    shell.click_through(&["More actions for Rest at the mill", "Delete event"]);
    shell.expect_contains("Notes linked to it.");
    shell.capture("session-notes__22-timeline-removed__1200x800");
    shell.click_starting("Open “");
    assert_eq!(shell.page(), crate::Page::Sessions);
    assert_eq!(shell.selected_session(), Some(session));
}

fn undo_result(shell: &mut Shell, label: &str) {
    if !shell.has_target(label) {
        shell.click("Recent actions");
    }
    shell.click(label);
    shell.settle();
}

#[test]
fn a_timeline_refusal_ends_when_the_session_undo_does() {
    use crate::gui::pages::sessions::tests::{WAIT_FOR_UNDO, converted_vault};
    let mut shell = converted_vault("timeline-undo-end");
    let finish = shell.hold_session_undo();
    shell.click_through(&["Timeline", "Start Day 1"]);
    assert!(events(&mut shell).is_empty());
    shell.expect_words(WAIT_FOR_UNDO);
    finish(&mut shell);
    shell.capture("timeline-undo-end__finished__1200x800");
    assert!(!shell.has_text(|words| words.contains(WAIT_FOR_UNDO)));
    assert!(
        events(&mut shell).is_empty(),
        "the refusal never adds an event"
    );
}

/// A conversion Undo may be writing on another thread while the DM chooses a session.
#[test]
fn adding_an_event_waits_for_session_undo() {
    use crate::gui::pages::sessions::tests::{WAIT_FOR_UNDO, converted_vault};
    let mut shell = converted_vault("timeline-during-undo");
    let ford = shell.selected_session().unwrap();
    let path = session_file(&mut shell);
    let converted = fs::read(&path).unwrap();
    shell.click_through(&["id:plan-add-more-button", "Major event"]);
    let old = events(&mut shell)[0].id.clone();
    edit(&mut shell, &old, |e| {
        e.notes = "First  watch.\nA bell rings.".into()
    });
    shell.update_app(|app| app.timeline.save());
    let timeline = file(&mut shell);
    let saved = on_disk(&timeline, &old);
    assert_eq!(saved.session, Some(ford));
    assert_eq!(saved.notes, "First  watch.\nA bell rings.");
    shell.click_through(&["More actions for Major event", "Delete event"]);
    shell.update_app(|app| app.timeline.save());
    assert!(!timeline.exists());
    shell.click("Recent actions");
    let finish = shell.hold_session_undo();
    let undo = "Undo delete Major event";
    undo_result(&mut shell, undo);
    assert!(
        events(&mut shell).is_empty(),
        "Undo restored a deleted event during conversion Undo"
    );
    assert!(!timeline.exists());
    shell.expect_contains(WAIT_FOR_UNDO);
    shell.expect_unclipped(undo);
    shell.capture("timeline-vault__undo-delete__1200x800");
    shell.click_through(&["id:plan-add-more-button", "Major event"]);
    assert!(events(&mut shell).is_empty(), "Session added an event");
    shell.expect_words(WAIT_FOR_UNDO);
    shell.click("Timeline");
    assert_eq!(
        shell.update_app(|app| app.sessions.timeline_destination()),
        Some(ford)
    );
    shell.click("Start Day 1");
    assert!(events(&mut shell).is_empty(), "Timeline added an event");
    shell.expect_words(WAIT_FOR_UNDO);
    shell.capture("timeline-vault__add__1200x800");
    shell.click_through(&[ADD_TO, "No session", "Start Day 1"]);
    let day = selected(&mut shell).unwrap();
    shell.press("ctrl-s");
    finish(&mut shell);
    assert_eq!(ids(&mut shell), [day.as_str()]);
    assert_eq!(on_disk(&timeline, &day).session, None);
    shell.expect_unclipped("Undo add Day 1");
    let kept = fs::read(&timeline).unwrap();
    undo_result(&mut shell, undo);
    assert_eq!(
        ids(&mut shell),
        [day.as_str()],
        "Undo restored a deleted event to a missing session"
    );
    shell.expect_contains("Restore the session");
    shell.expect_unclipped(undo);
    shell.expect_contains("Session 101: The ford (Session 101 - The ford.md)");
    shell.expect_unclipped("Copy session ID");
    shell.capture("timeline-vault__deleted-session-gone__1200x800");
    shell.click("Copy session ID");
    shell.expect_clipboard(
        &ford.to_string(),
        "the original session of the deleted event",
    );
    assert_eq!(fs::read(&timeline).unwrap(), kept);
    fs::write(path, converted).unwrap();
    shell.refresh_sessions();
    undo_result(&mut shell, undo);
    shell.press("ctrl-s");
    assert_eq!(event(&mut shell, &old), saved);
    shell.expect_no_target("Copy session ID", "the original link is back");
    assert_eq!(on_disk(&timeline, &old), saved);
    assert_eq!(on_disk(&timeline, &day).session, None);
}

#[test]
fn undo_delete_can_keep_the_event_after_a_new_conversion() {
    let mut shell = Shell::new("timeline-convert-again", Seed::Campaign);
    let folder = shell.campaign().path.join("Sessions");
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("Session 1 - Ford.md");
    fs::write(&path, "Night 1.\n").unwrap();
    shell.refresh_sessions();
    shell.show_page(crate::Page::Sessions);
    shell.click("Use 1 numbered note as a session");
    let ford = shell.selected_session().unwrap();
    shell.click_through(&["id:plan-add-more-button", "Major event"]);
    let id = events(&mut shell)[0].id.clone();
    edit(&mut shell, &id, |e| {
        e.notes = "First  watch.\nA bell rings.".into()
    });
    shell.update_app(|app| app.timeline.save());
    let timeline = file(&mut shell);
    assert_eq!(on_disk(&timeline, &id).session, Some(ford));
    shell.click_through(&["More actions for Major event", "Delete event"]);
    shell.update_app(|app| app.timeline.save());
    undo_result(&mut shell, "Undo use as sessions");
    assert_eq!(fs::read_to_string(&path).unwrap(), "Night 1.\n");
    shell.click("Use 1 numbered note as a session");
    let other = shell.selected_session().unwrap();
    assert_ne!(ford, other);
    shell.click_through(&["Timeline", ADD_TO, "No session", "Start Day 1"]);
    shell.press("ctrl-s");
    let day = events(&mut shell)[0].clone();
    assert_eq!(day.kind, Kind::Day);
    let undo = "Undo delete Major event";
    undo_result(&mut shell, undo);
    assert_eq!(events(&mut shell).as_slice(), std::slice::from_ref(&day));
    let recover = "Restore without missing links";
    assert!(
        shell.has_target(recover),
        "the deleted notes have no way back"
    );
    shell.expect_contains("Session 1: Ford (Session 1 - Ford.md)");
    let [minimum, narrow, desktop, tall, full, compact] = [
        (960., 640.),
        (960., 1080.),
        (1920., 1080.),
        (1920., 2160.),
        (3840., 2160.),
        (1200., 800.),
    ]
    .map(|(width, height)| {
        shell.resize(width, height);
        shell.capture_layout("timeline-vault-recover");
        shell.expect_unclipped(undo);
        shell.expect_unclipped(recover);
        shell.expect_unclipped("Copy session ID");
        shell.read(|root| root.pages.timeline.form.bounds().size)
    });
    assert!(minimum.height < narrow.height && desktop.height < tall.height);
    assert!(compact.width < desktop.width && desktop.width < full.width);
    assert!(compact.height < desktop.height && desktop.height < full.height);
    shell.click("Copy session ID");
    shell.expect_clipboard(&ford.to_string(), "the new conversion has another ID");
    shell.click(recover);
    shell.press("ctrl-s");
    assert_eq!(event(&mut shell, &day.id), day);
    assert_eq!(on_disk(&timeline, &day.id), day);
    let recovered = on_disk(&timeline, &id);
    assert_eq!(recovered.notes, "First  watch.\nA bell rings.");
    assert_eq!(recovered.session, None);
    assert_eq!(event(&mut shell, &id), recovered);
    assert!(!shell.has_target(recover));
    shell.expect_no_target("Copy session ID", "the DM chose to leave out the link");
    shell.capture("timeline-vault__recovered-event__1200x800");
}

#[test]
fn undo_a_deleted_fight_identifies_each_missing_session() {
    let mut shell = Shell::new("timeline-missing-links", Seed::Campaign);
    let folder = shell.campaign().path.join("Sessions");
    let [north, south] = [71, 72].map(Uuid::from_u128);
    let write = |place: &str, id: Uuid| {
        let dir = folder.join(place);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Watch.md");
        fs::write(
            &path,
            format!("---\nsession_id: {id}\nsession_number: 7\nsession_title: Watch\n---\n"),
        )
        .unwrap();
        path
    };
    let paths = [write("North", north), write("South", south)];
    shell.refresh_sessions();
    shell.click("Timeline");
    let fight = shell.update_app(|app| {
        let book = &mut app.timeline;
        book.add(Kind::Day, None);
        let id = book.add(Kind::Encounter, Some(north));
        book.edit_event(&id, |event| {
            event.title = "First light".into();
            event.run = Some(Uuid::from_u128(73));
            event.record_play(Some(south), 1);
        });
        assert!(book.remove(&id, &[]));
        book.save();
        id
    });
    for path in paths {
        fs::remove_file(path).unwrap();
    }
    shell.refresh_sessions();
    shell.settle();
    let undo = "Undo delete First light";
    undo_result(&mut shell, undo);
    shell.capture_step("timeline-vault__two-missing-sessions");
    for (number, place, id) in [(1, "North", north), (2, "South", south)] {
        shell.expect_contains(&format!("{number}. Session 7: Watch ({place}/Watch.md)"));
        let copy = format!("Copy session ID {number}");
        shell.expect_unclipped(&copy);
        shell.click(&copy);
        shell.expect_clipboard(&id.to_string(), "the ID matches the numbered file");
    }
    write("North", north);
    shell.refresh_sessions();
    shell.settle();
    undo_result(&mut shell, undo);
    shell.expect_no_target("Copy session ID 2", "one link is back");
    shell.click("Copy session ID");
    shell.expect_clipboard(&south.to_string(), "only the southern session is missing");
    shell.click("Restore without missing links");
    let restored = event(&mut shell, &fight);
    assert_eq!(restored.session, Some(north));
    assert!(!restored.is_in(Some(south)));
}

#[test]
fn changing_an_events_session_waits_for_session_undo() {
    use crate::gui::pages::sessions::tests::{WAIT_FOR_UNDO, add_mill, converted_vault};
    let mut shell = converted_vault("timeline-move-during-undo");
    let ford = shell.selected_session().unwrap();
    let (mill, path, words) = add_mill(&mut shell);
    let choose = |shell: &mut Shell, name| {
        shell.type_in("Session of this event", name);
        shell.press("enter");
    };
    shell.click_through(&["id:plan-add-more-button", "Major event", "Timeline"]);
    let old = events(&mut shell)[0].id.clone();
    shell.click(&row(&old));
    assert_eq!(event(&mut shell, &old).session, Some(ford));
    choose(&mut shell, "Mill");
    shell.press("ctrl-s");
    let timeline = file(&mut shell);
    assert_eq!(on_disk(&timeline, &old).session, Some(mill));
    shell.click_through(&["Session", "Recent actions"]);
    let finish = shell.hold_session_undo();
    shell.click("World");
    shell.press("ctrl-z");
    shell.expect_contains("The change is still being saved.");
    shell.click("Timeline");
    let undo = "Undo change to Session";
    undo_result(&mut shell, undo);
    assert_eq!(
        event(&mut shell, &old).session,
        Some(mill),
        "Undo reassigned the disappearing session"
    );
    assert_eq!(on_disk(&timeline, &old).session, Some(mill));
    shell.expect_contains(WAIT_FOR_UNDO);
    shell.expect_unclipped(undo);
    shell.capture("timeline-vault__undo-assign__1200x800");
    shell.click_through(&[ADD_TO, "No session", "Start Day 1", "Here"]);
    let day = selected(&mut shell).unwrap();
    choose(&mut shell, "101");
    assert_eq!(
        event(&mut shell, &day).session,
        None,
        "assigned the disappearing session"
    );
    shell.expect_words(WAIT_FOR_UNDO);
    shell.capture("timeline-vault__assign__1200x800");
    choose(&mut shell, "Mill");
    assert_eq!(event(&mut shell, &day).session, Some(mill));
    shell.press("ctrl-s");
    shell.type_in("Session of this event", "101");
    finish(&mut shell);
    shell.expect_unclipped("Find a session");
    shell.press("enter");
    assert_eq!(event(&mut shell, &day).session, Some(mill));
    assert_eq!(on_disk(&timeline, &day).session, Some(mill));
    shell.replace_in("Title", "At the mill");
    shell.press("ctrl-s");
    shell.click(&row(&old));
    undo_result(&mut shell, undo);
    assert_eq!(
        event(&mut shell, &old).session,
        Some(mill),
        "Undo reassigned a missing session"
    );
    shell.expect_contains("Restore the session");
    shell.expect_unclipped(undo);
    shell.expect_contains("Session 101: The ford (Session 101 - The ford.md)");
    shell.expect_unclipped("Copy session ID");
    shell.capture("timeline-vault__moved-session-gone__1200x800");
    shell.click("Copy session ID");
    shell.expect_clipboard(&ford.to_string(), "the old session, not the new one");
    assert_eq!(on_disk(&timeline, &old).session, Some(mill));
    assert_eq!(on_disk(&timeline, &day).title, "At the mill");
    assert_eq!(fs::read_to_string(path).unwrap(), words);
}

#[test]
fn repeated_session_numbers_keep_the_destination_and_filter_in_view() {
    let views = crate::gui::harness::layouts("timeline-shared-number", Seed::Campaign, |shell| {
        new_session_on_page(shell, "Harbor");
        let harbor = shell.selected_session().unwrap();
        shell.press("ctrl-n");
        shell.type_text("Watch");
        shell.replace_in("Number", "1");
        shell.click("Create session");
        let watch = shell.selected_session().unwrap();
        shell.click_through(&["Play session", "id:nav-Timeline", "Start Day 1"]);
        shell.update(super::close_details);
        shell.update_and_notify(|root| {
            for _ in 0..90 {
                root.app.timeline.add(Kind::Travel, Some(harbor));
            }
            root.app.timeline.save();
        });
        shell.type_in(ADD_TO, "Harbor");
        shell.press("enter");
        let value = shell.expect_unclipped("Session for new events value");
        assert_eq!(shell.drawn_in(value), "Session 1: Harbor");
        shell.expect_unclipped("Use Session 1: Watch");
        shell.capture_layout("timeline-shared-number");
        let rows = shell.whole_rows("timeline-row-t-");
        shell.click("Use Session 1: Watch");
        let value = shell.expect_unclipped("Session for new events value");
        assert_eq!(shell.drawn_in(value), "Session 1: Watch");
        shell.type_in("Show one session", "Harbor");
        shell.press("enter");
        let filter = shell.expect_unclipped("Show one session value");
        assert_eq!(shell.drawn_in(filter), "Session 1: Harbor");
        shell.expect_words("Add to Session 1: Harbor");
        shell.capture_layout("timeline-shared-filter");
        let search = shell.expect_unclipped("Search the timeline");
        if shell.has_target("Add Travel") {
            shell.click("Add Travel");
        } else {
            shell.click("Add event");
            shell.click(Query::menu("Travel"));
        }
        let added = selected(shell).unwrap();
        shell.press("ctrl-s");
        assert_eq!(on_disk(&file(shell), &added).session, Some(harbor));
        assert_eq!(current_session(shell), Some(watch));
        (rows, search.size.width)
    });
    assert!(views.minimum.0 < views.narrow.0 && views.compact.0 < views.desktop.0);
    assert!(views.desktop.0 < views.tall.0);
    assert!(views.minimum.1 < views.full_4k.1 && views.desktop.1 <= views.full_4k.1);
}

#[test]
fn a_matching_session_comes_before_a_partial_command() {
    let mut shell = Shell::new("timeline-session-match", Seed::Campaign);
    new_session_on_page(&mut shell, "Alpine North road");
    let road = shell.selected_session().unwrap();
    new_session(&mut shell, "Watch");
    let playing = shell.selected_session().unwrap();
    shell.click_through(&["Play session", "id:nav-Timeline", "Start Day 1"]);
    let day = events(&mut shell)[0].id.clone();
    shell.click(&row(&day));
    let change = "Session of this event";
    shell.type_in(change, "no");
    shell.press("enter");
    assert_eq!(event(&mut shell, &day).session, Some(road));
    shell.type_in(change, "no");
    shell.press("up enter");
    assert_eq!(event(&mut shell, &day).session, None, "explicit No session");
    shell.type_in(change, "Watch");
    shell.press("enter");
    assert_eq!(event(&mut shell, &day).session, Some(playing));
    shell.type_in(change, "no s");
    shell.press("enter");
    assert_eq!(
        event(&mut shell, &day).session,
        None,
        "only No session matches"
    );

    shell.type_in(ADD_TO, "no");
    shell.press("enter");
    shell.click_through(&["Add Travel", "Add Major event"]);
    let all = events(&mut shell);
    assert_eq!(all.len(), 3);
    assert_eq!([all[1].session, all[2].session], [Some(road); 2]);
    assert_eq!(current_session(&mut shell), Some(playing));
    shell.type_in("Show one session", "al");
    shell.press("enter");
    assert_eq!(rows(&mut shell), [1, 2]);
    shell.type_in("Show one session", "al");
    shell.press("up enter");
    assert_eq!(rows(&mut shell), [0, 1, 2], "explicit All sessions");
}

/// New events go to the chosen session, and play stays in its own.
#[test]
fn add_to_keeps_the_live_session() {
    let mut shell = Shell::new("timeline-live", Seed::Campaign);
    new_session_on_page(&mut shell, "Harbor");
    let other = shell.selected_session().unwrap();
    new_session(&mut shell, "Watch");
    let playing = shell.selected_session().unwrap();
    shell.click_through(&["Play session", "id:nav-Timeline", "Start Day 1"]);
    let destination =
        |shell: &mut Shell| shell.update_app(|app| app.sessions.timeline_destination());
    assert_eq!(destination(&mut shell), Some(playing));
    shell.type_in("Show one session", "Watch");
    shell.press("enter");
    let day = ids(&mut shell).remove(0);
    shell.click(&row(&day));
    shell.press("delete");
    assert!(events(&mut shell).is_empty());
    shell.click_through(&[ADD_TO, "No session", "Start Day 1"]);
    assert_eq!(events(&mut shell)[0].session, None);
    shell.click("Undo add Day 1");
    shell.click_through(&["Use Session 2", "Start Day 1"]);
    shell.type_in(ADD_TO, "harbor");
    shell.press("enter");
    assert_eq!(destination(&mut shell), Some(other));
    assert_eq!(current_session(&mut shell), Some(playing));
    shell.click("Add Travel");
    assert_eq!(events(&mut shell)[1].session, Some(other));
    shell.click_through(&["Show one session", "No session", "Add Travel"]);
    assert_eq!(events(&mut shell).last().unwrap().session, None);
    shell.click_through(&["Show one session", "All sessions", "Add Travel"]);
    let restored = selected(&mut shell).unwrap();
    assert_eq!(event(&mut shell, &restored).session, Some(other));
    shell.click_through(&[ADD_TO, "No session"]);
    shell.type_in("Show one session", "Harbor");
    shell.press("enter");
    shell.expect_contains("Add to Session 1");
    shell.click("Add Major event");
    shell.press("ctrl-s");
    let path = file(&mut shell);
    let inserted = selected(&mut shell).unwrap();
    assert_eq!(on_disk(&path, &inserted).session, Some(other));
    assert_eq!(rows(&mut shell), [1, 2, 3]);
    shell.click_through(&["Show one session", "All sessions"]);
    assert_eq!(destination(&mut shell), None);
    assert_eq!(current_session(&mut shell), Some(playing));
    shell.click("Session");
    if !shell.read_app(|app| app.sessions.agenda_open()) {
        shell.click("id:draft-events");
    }
    shell.click_through(&["Rest", "Add long rest to Timeline"]);
    let added = events(&mut shell)
        .into_iter()
        .find(|e| e.kind == Kind::LongRest)
        .unwrap();
    shell.update_and_notify(|root| {
        super::detail::set_session(root, &added.id, Some(other));
        root.app.sessions.open(other);
    });
    shell.update(|root, window, cx| window.focus(&root.focus, cx));
    let plan = shell
        .read_app(|app| app.sessions.agenda_open() && app.sessions.gv_selected() == Some(other));
    let has_rest = |shell: &mut Shell| events(shell).iter().any(|e| e.id == added.id);
    shell.press("ctrl-z");
    assert_eq!(event(&mut shell, &added.id).session, Some(playing));
    shell.press("ctrl-z");
    let kept = has_rest(&mut shell);
    shell.capture("undo__another-plan__1200x800");
    shell.press("ctrl-z");
    assert!(
        added.session == Some(playing) && plan && kept && !has_rest(&mut shell),
        "confirm another session’s plan"
    );
    shell.click("Timeline");

    shell.update_and_notify(|root| {
        let paused = root.app.encounters.paused_run().unwrap().path.clone();
        root.app.plan_act(PlanAct::WholeRun(paused));
    });
    assert_eq!(shell.page(), crate::Page::Run);
    shell.click("id:nav-Timeline");
    assert_eq!(
        destination(&mut shell),
        Some(playing),
        "leaving the Timeline ends the choice"
    );
    shell.type_in(ADD_TO, "harbor");
    shell.press("enter");
    let run = shell.read_run(|run| run.id());
    shell.click("id:run-strip-next-turn");
    let events = events(&mut shell);
    let fight = events.iter().find(|event| event.run == Some(run)).unwrap();
    assert!(fight.is_in(Some(playing)) && !fight.is_in(Some(other)));
    shell.click("Use Session 2");
    assert_eq!(destination(&mut shell), Some(playing));
    shell.click_through(&[ADD_TO, "No session"]);
    assert_eq!(destination(&mut shell), None);
    assert_eq!(current_session(&mut shell), Some(playing));
}

#[test]
fn a_second_timeline_file_has_links_that_refuse_when_it_is_gone() {
    let mut shell = Shell::new("timeline-copy", Seed::Campaign);
    shell.click("Timeline");
    let copy = file(&mut shell).with_file_name("Timeline & B.md");
    let (show, edit) = (
        "Show file: Timeline & B.md",
        "Edit in Obsidian: Timeline & B.md",
    );
    let write = |shell: &mut Shell| {
        fs::write(&copy, "timeline_version: 3").unwrap();
        shell.update_app(|app| app.timeline.reload());
    };
    write(&mut shell);
    shell.click_through(&[edit, show]);
    assert_eq!(
        shell.read(|root| root.opened_files.clone()),
        [
            crate::gui::kit::file::obsidian_url(&copy),
            crate::gui::kit::file::file_url(&copy).unwrap()
        ]
    );
    fs::remove_file(&copy).unwrap();
    shell.click(edit);
    assert_eq!(shell.read(|root| root.opened_files.len()), 2);
    shell.expect_words("This file is no longer there.");
    shell.expect_no_target(show, "the copy is gone");
}

fn recovery_layout(
    shell: &mut Shell,
    name: &str,
    measure: impl Fn(&mut Shell) -> gpui::Size<gpui::Pixels>,
) {
    let [minimum, narrow, compact, desktop, tall, full] = [
        (960., 640.),
        (960., 1080.),
        (1200., 800.),
        (1920., 1080.),
        (1920., 2160.),
        (3840., 2160.),
    ]
    .map(|(width, height)| {
        shell.resize(width, height);
        shell.capture_layout(name);
        shell.expect_unclipped("Try again");
        shell.expect_unclipped("Copy my draft");
        measure(shell)
    });
    assert!(
        minimum.height < narrow.height && desktop.height < tall.height,
        "{name} shows more lines"
    );
    assert!(
        compact.width < desktop.width && desktop.width < full.width,
        "{name} fits longer lines"
    );
    assert!(
        compact.height < desktop.height && desktop.height < full.height,
        "{name} needs less scrolling"
    );
    shell.resize(1200., 800.);
}

fn keep_draft_after_repair(shell: &mut Shell, path: &Path, repaired: &[u8], draft: &str) {
    shell.click("Try again");
    shell.expect_unclipped("Use disk version");
    assert_eq!(
        fs::read(path).unwrap(),
        repaired,
        "repair waits for a choice"
    );
    shell.click_through(&["Overwrite with my draft", "Replace file"]);
    assert_eq!(fs::read(path).unwrap(), draft.as_bytes());
    assert!(!shell.read_app(|app| app.timeline.not_saved()));
    shell.expect_no_target("1 draft", "the file now has the draft");
}

#[test]
fn a_failed_save_and_a_disk_conflict_keep_both_versions() {
    const NAME: &str = "timeline-conflict";
    let mut shell = Shell::new(NAME, Seed::Campaign);
    shell.click_through(&["Timeline", "Start Day 1", "Add long rest to Timeline"]);
    shell.type_text("Rest at the mill");
    shell.press("ctrl-s");
    let path = file(&mut shell);
    let saved = fs::read_to_string(&path).unwrap();
    read_only(&mut shell, |shell| {
        shell.type_in("Where", "Old mill");
        let open = selected(shell);
        shell.press("enter up");
        shell.wait(Duration::from_millis(150));
        assert_eq!(selected(shell), open);
        let first = ids(shell)[0].clone();
        expect_active(shell, &first);
        shell.expect_words("Kept the event open because it had unsaved changes.");
        shell.press("ctrl-s");
    });
    let failed = |shell: &mut Shell| shell.read_app(|app| app.timeline.not_saved());
    assert!(failed(&mut shell));
    assert_eq!(fs::read_to_string(&path).unwrap(), saved);
    assert!(shell.read_app(|app| app.blocked_switch().unwrap().contains("Timeline")));
    shell.capture("timeline-conflict__00-write-failed__1200x800");
    shell.click_through(&["Library", "Timeline not saved", "Try to save again"]);
    assert!(!failed(&mut shell));
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("Old mill"));

    let river = saved.replace("Rest at the mill", "Rest by the river");
    let conflict = |shell: &mut Shell| {
        shell.replace_in("Title", "Rest at the old mill");
        fs::write(&path, &river).unwrap();
        shell.press("ctrl-s");
        assert!(shell.read_app(|app| app.timeline.conflict()));
        assert_eq!(fs::read_to_string(&path).unwrap(), river);
    };
    conflict(&mut shell);
    shell.expect_unclipped("Use disk version");
    let why = "Choose a version of Timeline.md first.";
    shell.press("f1");
    shell.expect_words(why);
    shell.press("escape");
    assert!(!shell.shows_text(why));
    shell.press("ctrl-n");
    shell.expect_words(why);
    shell.capture("timeline__02-disk-conflict__1200x800");
    shell.click("Overwrite with my draft");
    assert_eq!(fs::read_to_string(&path).unwrap(), river, "it asks first");
    shell.capture("timeline__03-replace-file__1200x800");
    shell.click("Replace file");
    let written = fs::read_to_string(&path).unwrap();
    assert!(written.contains("Rest at the old mill") && !written.contains("river"));
    assert!(!shell.shows_text(why), "the DM chose");

    conflict(&mut shell);
    shell.click("Use disk version");
    assert_eq!(events(&mut shell)[1].title, "Rest by the river");
    shell.click("Undo reload Timeline.md");
    assert_eq!(events(&mut shell)[1].title, "Rest at the old mill");

    shell.click("Use disk version");
    let rest = ids(&mut shell)[1].clone();
    open(&mut shell, &rest);
    shell.click(NOTES);
    let notes = format!("{}Last watch.", "Meet  at the river.\n".repeat(100));
    shell.insert_text(&notes);
    let broken = river.replace("timeline_version: 3", "timeline_version: 2");
    fs::write(&path, &broken).unwrap();
    shell.press("ctrl-s");
    shell.expect_unclipped("Use disk version");
    shell.click("Copy my draft");
    let draft = shell.clipboard_text().unwrap();
    assert_eq!(crate::timeline::parse(&draft).unwrap()[1].notes, notes);

    let mut shell = shell.reopen(NAME);
    for notice in ["Timeline not readable", "Timeline not saved"] {
        shell.click_through(&["Library", notice]);
        shell.expect_unclipped("Your timeline draft");
        let repair = "The timeline file must be repaired first.";
        assert!(!shell.has_text(|s| s.contains(repair)));
        shell.press("ctrl-n");
        shell.expect_contains(repair);
        assert!(events(&mut shell).is_empty());
        assert_eq!(fs::read(&path).unwrap(), broken.as_bytes());
        shell = shell.restart(NAME, crate::gui::harness::Exit::Crash);
    }
    shell.click("Library");
    shell.expect_target("1 draft", "the unreadable Timeline still has a local draft");
    shell.open_draft("Timeline");
    shell.expect_contains("Unsupported timeline version");
    let repair = "The timeline file must be repaired first.";
    assert!(!shell.has_text(|s| s.contains(repair)));
    shell.press("ctrl-n");
    shell.expect_contains(repair);
    assert!(events(&mut shell).is_empty());
    shell.expect_contains("Line 2: Unsupported timeline version (expected 3). Found 2.");
    shell.expect_no_target("Overwrite with my draft", "the file must be repaired first");
    let review = "Your timeline draft";
    let show = "Show file: Timeline.md";
    recovery_layout(&mut shell, "timeline-waiting-draft", |shell| {
        shell.expect_unclipped(show);
        shell.expect_unclipped("Edit in Obsidian: Timeline.md");
        shell.expect_unclipped(review).size
    });
    shell.click(show);
    let url = crate::gui::kit::file::file_url(&path).unwrap();
    assert_eq!(shell.read(|root| root.opened_files.clone()), [url]);
    shell.clip("before".to_owned());
    shell.click(review);
    shell.press("ctrl-a delete ctrl-a ctrl-c");
    shell.expect_clipboard(&draft, "the complete draft is read only");
    shell.clip("other".to_owned());
    shell.click("Copy my draft");
    shell.expect_clipboard(&draft, "Copy includes the whole Timeline after restart");
    shell.press("ctrl-s");
    assert_eq!(fs::read(&path).unwrap(), broken.as_bytes());

    fs::write(&path, &river).unwrap();
    keep_draft_after_repair(&mut shell, &path, river.as_bytes(), &draft);
    assert!(!shell.has_text(|s| s.contains(repair)));
    shell.expect_no_target(show, "the disk file is readable again");
    assert_eq!(event(&mut shell, &rest).notes, notes);
}

#[test]
fn a_session_rename_during_an_edit_keeps_the_timeline_draft() {
    const NAME: &str = "timeline-session-link";
    let mut shell = Shell::new(NAME, Seed::Campaign);
    new_session_on_page(&mut shell, "The quay");
    let session = shell.selected_session().unwrap();
    let note = session_file(&mut shell);
    let link = note.file_stem().unwrap().to_str().unwrap();
    shell.click("Timeline");
    let path = file(&mut shell);
    let file = format!(
        "---\ntimeline_version: 3\n---\n- Travel: **Ferry** ^a\n  - Notes: Go\n  - Session: [[{link}]]\n"
    );
    let missing = file.replace(&format!("[[{link}]]"), "[[Session 2]]");
    fs::write(&path, &missing).unwrap();
    shell.update_and_notify(|root| root.app.timeline.reload());
    shell.settle();
    assert_eq!(event(&mut shell, "a").session, None);
    shell.expect_contains("[[Session 2]] has no unique match. No session is linked.");
    shell.capture("timeline-session-link__missing__1200x800");

    fs::write(&path, &file).unwrap();
    shell.update_and_notify(|root| root.app.timeline.reload());
    shell.settle();
    assert_eq!(event(&mut shell, "a").session, Some(session));
    shell.click_through(&[&row("a"), NOTES]);
    shell.press("ctrl-end");
    shell.type_text(" west");
    let moved = note.with_file_name("Away.md");
    fs::rename(&note, &moved).unwrap();
    shell.update_and_notify(|root| root.app.sessions.refresh());
    shell.settle();
    shell.press("ctrl-s");
    shell.settle();
    assert_eq!(fs::read(&path).unwrap(), file.as_bytes());
    shell.expect_contains("Session link");
    shell.expect_unclipped("Try to save again");
    shell.capture("timeline-session-link__renamed__1200x800");
    shell.advance_clock(Duration::from_secs(3));
    shell.settle();
    let mut shell = shell.restart(NAME, crate::gui::harness::Exit::Crash);
    assert_eq!(event(&mut shell, "a").notes, "Go west");
    assert_eq!(event(&mut shell, "a").session, Some(session));
    fs::rename(moved, note).unwrap();
    shell.update_and_notify(|root| root.app.sessions.refresh());
    shell.settle();
    shell.click("Timeline");
    shell.press("ctrl-s");
    shell.settle();
    assert_eq!(
        fs::read(&path).unwrap(),
        file.replace("Go", "Go west").as_bytes()
    );
    assert_eq!(event(&mut shell.reopen(NAME), "a").session, Some(session));
}

#[test]
fn a_search_reads_days_and_shows_the_line_that_it_found() {
    let mut shell = Shell::small("timeline-hits", Seed::Campaign);
    new_session_on_page(&mut shell, "Harbor");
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
    });
    for (query, found) in [
        ("Day 1", &[0, 1][..]),
        ("day 10", &[2]),
        ("Day 100", &[3]),
        ("camp", &[1, 2, 3]),
    ] {
        shell.replace_in("Search the timeline", query);
        assert_eq!(rows(&mut shell), found, "{query}");
    }
    let ids = ids(&mut shell);
    shell.click(&row(&ids[1]));
    for (id, landmark) in ids[1..].iter().zip(["ford", "mill", "inn"]) {
        shell.expect_text(Query::under(
            format!("timeline-row-{id}"),
            &format!("Camp by the {landmark}."),
        ));
    }
    shell.capture("timeline-hits__matching-lines__960x640");
    let notes = format!(
        "{}Lanterns at the mill.\n{}",
        "Road.\n".repeat(79),
        "Road.\n".repeat(40)
    );
    edit(&mut shell, &ids[2], |event| event.notes = notes.clone());
    shell.click("Close details");
    shell.replace_in("Search the timeline", "lanterns");
    shell.click(&row(&ids[2]));
    assert!(list_focused(&mut shell));
    let field = shell.expect_unclipped(NOTES);
    let hit = shell.read_root_window(|root, _, cx| {
        let editor = root.pages.timeline.notes.editor();
        editor.bounds_at(notes.find("Lanterns").unwrap(), cx)
    });
    assert!(hit.is_some_and(|hit| field.contains(&hit.center())));
    shell.click("Clear timeline search");
    assert_eq!(rows(&mut shell).len(), 4);
    shell.click("Days");
    assert_eq!(rows(&mut shell), [0]);
    shell.update(super::focus_list);
    shell.press("home alt-down");
    assert_eq!(self::ids(&mut shell), ids, "the next event is hidden");
    shell.press("shift-f10");
    shell.expect_contains("The next event is hidden. Clear the filters first.");
    shell.press("escape");
    shell.click("Add Travel");
    assert_eq!(
        rows(&mut shell),
        [0, 4],
        "the new event shows in the filter"
    );
    shell.click("All");
    shell.type_in("Search the timeline", "Dockside");
    shell.click("Add Major event");
    let new = selected(&mut shell).unwrap();
    let fields =
        |s: &mut Shell| ["Search the timeline", "Title"].map(|name| s.expect_unclipped(name));
    let initial = fields(&mut shell);
    shell.expect_unclipped("Show one session");
    for (title, count) in [("Dock", true), ("Dockside chase", false), ("Chase", true)] {
        shell.replace_in("Title", title);
        let outside = shell.has_text(|text| text.contains("1 outside filters"));
        assert_eq!(outside, count, "{title}");
        assert_eq!(fields(&mut shell), initial, "{title}");
        shell.expect_unclipped(&row(&new));
    }

    // A result's menu opens before its preview draws. The previous Find position
    // points to a different line in the long event and past the end of the short one.
    shell.resize(1920., 1080.);
    shell.click("Clear timeline search");
    let road = "A quiet mile.\n\n".repeat(60);
    let target = "À pied.\n\nA tollkeeper.";
    edit(&mut shell, &ids[1], |e| {
        e.notes = road.clone() + "The tollkeeper left."
    });
    edit(&mut shell, &ids[2], |e| {
        e.notes = format!("{target}\n\n{road}")
    });
    edit(&mut shell, &ids[3], |e| e.notes = target.into());
    for id in &ids[2..=3] {
        shell.press("ctrl-k ctrl-a backspace");
        shell.type_text("tollkeeper");
        let [preview, open] = shell.read_app(|app| {
            [&ids[1], id].map(|event| {
                (0..app.lookup.result_count())
                    .find(|&row| app.lookup.result_row(row).unwrap().event.as_ref() == Some(event))
                    .unwrap()
            })
        });
        for _ in 0..preview {
            shell.press("down");
        }
        shell.click("The tollkeeper left.");
        let at = shell.read(|root| root.pages.lookup.jump.find.current_source());
        assert_eq!(at, Some(road.len() + "The ".len()));
        shell.right_click(&format!("id:lookup-result-{open}"));
        shell.click(Query::menu("Open on the timeline"));
        shell.settle();
        assert!(!shell.lookup_open(), "the event gets the whole page");
        assert_eq!(selected(&mut shell).as_ref(), Some(id));
        let mark =
            shell.read_root_window(|root, _, cx| root.pages.timeline.notes.editor().marked(cx));
        assert_eq!(
            mark,
            Some(target.find("A tollkeeper").unwrap()..target.len())
        );
    }
    shell.capture_step("timeline-hits__lookup-opens-short-event");

    // Rail Back returns to the visit that sent us here, even after a different search.
    shell.show_page(crate::Page::World);
    for (words, button, page) in [
        ("tollkeeper", "Open on the timeline", crate::Page::Timeline),
        ("Harbor", "Open this session", crate::Page::Sessions),
    ] {
        shell.press("ctrl-k ctrl-a backspace");
        shell.type_text(words);
        shell.press("enter");
        shell.settle();
        let visit = shell.read_app(|app| app.lookup.visit().unwrap());
        shell.expect_unclipped(button);
        shell.click("id:lookup-open");
        shell.settle();
        assert_eq!(
            (shell.page(), shell.lookup_open()),
            (page, false),
            "{button}"
        );
        shell.press("ctrl-k");
        shell.type_text("Moonbeam");
        shell.expect_entry("Moonbeam", "another search");
        shell.click("Close Lookup");
        shell.click("id:nav-back");
        shell.settle();
        assert_eq!(
            (shell.page(), shell.lookup_open()),
            (crate::Page::World, true)
        );
        assert_eq!(shell.lookup_query(), words);
        assert_eq!(shell.read_app(|app| app.lookup.visit()), Some(visit));
        shell.click("Close Lookup");
    }
}

/// A short hint fits even when it wraps between Outline and Lookup.
#[test]
fn an_empty_event_note_shows_only_the_scroll_it_needs() {
    let views = crate::gui::harness::layouts("empty-event", Seed::Campaign, |shell| {
        new_session_on_page(shell, "The crossing");
        crate::gui::pages::sessions::tests::plan_travel_on_new_day(shell);
        let id = events(shell)[1].id.clone();
        shell.click("Travel");
        shell.choose_menu("Left panel view", "Outline");
        shell.press("ctrl-k");
        shell.expect_unclipped("Resize Lookup column");
        shell.scroll_into_view(NOTES);
        shell.settle();
        let field = shell.expect_unclipped(NOTES);
        let scroll =
            shell.read_root_window(|root, _, cx| root.pages.timeline.notes.editor().scroll(cx));
        let (_, hint) = shell
            .unique_text(|text, at| {
                text == crate::gui::kit::note_editor::EMPTY_HINT && field.contains(&at.center())
            })
            .expect("the event note shows its hint");
        let page = shell.expect_unclipped("Note text");
        assert!(hint.size.height <= scroll.bounds().size.height, "{hint:?}");
        assert_eq!(scroll.max_offset().y, px(0.), "the whole hint fits");
        shell.capture_layout("empty-event-note");

        // Pressing below the hint still starts a note. The last line and the first are reachable.
        shell.click_at(gpui::point(field.center().x, field.bottom() - px(6.)));
        let words = "Meet at dusk.\nCross the ford.\nLight a torch.\nCall the ferry.";
        shell.insert_text(words);
        shell.press("ctrl-end");
        assert_eq!(event(shell, &id).notes, words);
        assert!(
            scroll.offset().y < px(0.),
            "the last line is below the fold"
        );
        shell.capture_layout("event-note-end");
        shell.press("ctrl-home");
        assert_eq!(scroll.offset().y, px(0.));
        (field.size.width, hint.size.height, page.size.height)
    });
    assert!(views.narrow.0 < views.desktop.0, "{views:?}");
    assert!(views.narrow.1 > views.compact.1, "{views:?}");
    assert_eq!(views.compact.1, px(crate::gui::theme::Type::Small.line()));
    assert_eq!(views.compact.1, views.desktop.1, "{views:?}");
    assert!(
        views.minimum.2 < views.narrow.2 && views.desktop.2 < views.tall.2,
        "{views:?}"
    );
}

#[test]
fn event_notes_link_to_events_and_make_notes() {
    let mut shell = Shell::small("timeline-small", Seed::Campaign);
    shell.click_through(&["Timeline", "Start Day 1", "Add event"]);
    shell.click(Query::menu("Long rest"));
    let [day, rest] = ids(&mut shell).try_into().unwrap();
    shell.capture("session-notes__18-timeline-event__960x640");
    shell.click(NOTES);
    let words = format!("See [[Timeline#^{day}|First morning]].");
    shell.insert_text(&words);
    shell.click(&row(&day));
    shell.type_in(NOTES, "Dawn");
    shell.click(&row(&rest));
    shell.press("alt-left");
    assert_eq!(selected(&mut shell), Some(day.clone()));
    shell.press("alt-right");
    assert_eq!(selected(&mut shell), Some(rest.clone()));
    shell.scroll_into_view("First morning");
    shell.capture("timeline__event-link__960x640");
    shell.click("First morning");
    assert_eq!(selected(&mut shell), Some(day.clone()));
    let notes = |shell: &mut Shell, id: &str| event(shell, id).notes;
    shell.click(NOTES);
    shell.press("ctrl-z");
    assert_eq!(
        notes(&mut shell, &day),
        "Dawn",
        "each event has its history"
    );
    assert_eq!(notes(&mut shell, &rest), words);

    shell.press("ctrl-end");
    shell.type_text(" [[Ash Tower");
    shell.expect_unclipped("Create by type…");
    shell.press("enter");
    assert_eq!(notes(&mut shell, &day), "Dawn [[Ash Tower]]");
    let made = shell.campaign().path.join("Notes/Ash Tower.md");
    assert!(made.exists());
    shell.capture("timeline__new-notes__960x640");
    shell.click(&row(&rest));
    shell.expect_no_target("Undo add “Ash Tower”", "the result is the day's");
    shell.click(&row(&day));
    shell.click_through(&["Recent actions", "Undo add “Ash Tower”"]);
    assert_eq!(notes(&mut shell, &day), "Dawn [[Ash Tower");
    assert!(!made.exists());

    // A link with a path leads from the folder of the Timeline, also when the main folder has a
    // note with that name: in the row, in the notes and where Lookup shows the notes.
    let (near, root) = (file(&mut shell), shell.campaign().path);
    assert_ne!(near.parent(), Some(&*root));
    for name in ["Ferry", "Barge"] {
        let note = format!("{name}.md");
        fs::write(root.join(&note), "In the main folder.\n\n## Attic\n").unwrap();
        let words = format!("The {name} by the river.\n\n## Dock\n");
        fs::write(near.with_file_name(note), words).unwrap();
    }
    shell.reload_index(None);
    shell.click(NOTES);
    shell.press("ctrl-home");
    shell.insert_text("By [[./Ferry|boat]] or by [barge](./Barge.md).\n");
    for (link, words) in [
        ("boat", "The Ferry by the river."),
        ("barge", "The Barge by the river."),
    ] {
        shell.click(&row(&rest));
        let at = shell.scroll_into_view(Query::under(format!("timeline-note-{day}"), link));
        for press in [MouseInput::Down, MouseInput::Up] {
            shell.mouse(press, at, Default::default());
        }
        assert!(shell.shows_text(words), "{link} in the row");
        shell.click("Close Lookup");
        shell.click(&row(&day));
        shell.click(Query::under(format!("timeline-event-{day}-notes"), link));
        assert!(shell.shows_text(words), "{link} in the notes");
        shell.press("ctrl-k ctrl-a");
        shell.type_text("by boat or by barge");
        shell.click("id:lookup-result-0");
        shell.click(link);
        shell.settle();
        assert!(shell.shows_text(words), "{link} in Lookup");
        shell.click("Close Lookup");
    }
    shell.click(&row(&day));
    shell.click(NOTES);
    shell.press("ctrl-home");
    shell.insert_text("[scow](./Barge.md) at dusk.\n");
    shell.click(&row(&rest));
    let at = shell.scroll_into_view(Query::under(format!("timeline-note-{day}"), "scow"));
    for press in [MouseInput::Down, MouseInput::Up] {
        shell.mouse(press, at, Default::default());
    }
    let shown = shell.shows_text("The Barge by the river.");
    assert!(shown, "a Markdown link in the row, with no other link");
    shell.click("Close Lookup");
    shell.click(&row(&rest));
    shell.click(NOTES);
    shell.press("ctrl-end");
    shell.type_text(" [[./Ferry#");
    shell.expect_bounds("Link picker", "the headings of the note");
    assert!(shell.shows_text("#Dock"));
    assert!(!shell.shows_text("#Attic"));
    shell.press("escape");
    shell.press("ctrl-a");
    shell.insert_text("![[./Barge]]");
    shell.click(&row(&day));
    shell.click(&row(&rest));
    let start = shell.target_starting("label:Start Day ");
    let [start, add] = [&start, "label:Add event"].map(|label| {
        let words = shell.expect_unclipped(label).left();
        words
            - shell
                .expect_unclipped(label.trim_start_matches("label:"))
                .left()
    });
    assert_eq!(start, add, "the form of the button beside it");
    shell.capture("timeline__embed__960x640");
    assert!(shell.shows_text("The Barge by the river."), "the embed");
    shell.click(&row(&day));

    shell.click(NOTES);
    shell.press("ctrl-end");
    shell.type_text("]] [[Elm Hill");
    shell.press("enter ctrl-s");
    let made = shell.campaign().path.join("Notes/Elm Hill.md");
    let path = file(&mut shell);
    let changed = fs::read_to_string(&path).unwrap();
    let changed = changed.replace("[[Elm Hill]]", "[[Elm Hill|the hill]]");
    let at = shell.scroll_into_view("Undo add “Elm Hill”");
    fs::write(&path, &changed).unwrap();
    shell.click_at(at);
    shell.settle();
    assert!(made.exists(), "the file still links to the note");
    assert_eq!(fs::read_to_string(&path).unwrap(), changed);
}

#[test]
fn notes_save_while_the_dm_types_and_at_the_close() {
    let mut shell = Shell::new("timeline-autosave", Seed::Campaign);
    shell.click_through(&["Timeline", "Start Day 1"]);
    let day = selected(&mut shell).unwrap();
    let path = file(&mut shell);
    shell.click(NOTES);
    for _ in 0..21 {
        shell.type_text("x");
        shell.advance_clock(Duration::from_millis(500));
    }
    shell.settle();
    assert!(
        on_disk(&path, &day).notes.len() >= 19,
        "typing never paused"
    );
    shell.type_text(" [[cinder wolf");
    shell.expect_bounds("Link picker", "the notes offer links");
    shell.press("enter");
    let notes = event(&mut shell, &day).notes;
    assert!(notes.ends_with(" [[Cinder Wolf]]"), "{notes}");
    shell.press("ctrl-z");
    assert!(event(&mut shell, &day).notes.ends_with("[[cinder wolf"));
    shell.press("ctrl-shift-z ctrl-s");

    // A copy of the campaign has an event with the same id.
    let here = shell.campaign();
    crate::gui::tests::add_campaigns(&mut shell, [("copy".into(), "Copy".into())]);
    let all = shell.read_app(|app| app.campaigns.all().to_vec());
    let copy = all
        .into_iter()
        .find(|campaign| campaign.name == "Copy")
        .unwrap();
    let folder = crate::sessions::folder(&copy).unwrap();
    fs::create_dir_all(&folder).unwrap();
    fs::copy(&path, folder.join(crate::timeline::FILE)).unwrap();
    for (campaign, words) in [(&copy, &notes), (&here, &notes)] {
        shell.update_and_notify(|root| root.app.campaigns.open_for_test(campaign));
        open(&mut shell, &day);
        shell.click(NOTES);
        shell.press("ctrl-z");
        assert_eq!(&event(&mut shell, &day).notes, words, "no typing here yet");
        assert!(!shell.shows_text("Nothing more to undo."));
        shell.click(&row(&day));
        assert!(list_focused(&mut shell));
        shell.press("ctrl-z");
        shell.expect_words("Nothing more to undo.");
        shell.press("ctrl-shift-z");
        shell.expect_words("Nothing more to redo.");
        assert!(!shell.shows_text("Nothing more to undo."));
    }
    let mut shell = shell.reopen("timeline-autosave");
    assert_eq!(on_disk(&path, &day).notes, notes);
    assert_eq!(event(&mut shell, &day).notes, notes);
}

#[test]
fn journey_form_layout() {
    let sizes = crate::gui::harness::layouts("journey-form", Seed::Campaign, |shell| {
        add_road(shell);
        shell.click("id:nav-Timeline");
        shell.capture_step("timeline-days__empty");
        shell.update_and_notify(|root| {
            let book = &mut root.app.timeline;
            book.add(Kind::Day, None);
            let id = book.add(Kind::Travel, None);
            book.edit_event(&id, |event| {
                event.title = "Across the salt flats".into();
                event.duration = "3 days".into();
            });
            book.save();
        });
        let id = &events(shell)[1].id;
        shell.click(&row(id));
        let table = format!("id:timeline-checks-{id}-table-button");
        shell.expect_unclipped(&table);
        shell.click_through(&[&table, "On the road"]);
        shell.capture_layout("journey-form");
        shell.expect_unclipped("Enter a roll for Day 1");
        let all = shell.expect_unclipped("Roll all 3");
        let title = shell.expect_bounds("Title", "the form");
        let view = shell.read(|root| root.pages.timeline.form.bounds());
        let beside = shell
            .bounds(NOTES)
            .is_some_and(|notes| notes.left() > title.right());
        let fits = shell
            .bounds("Enter a roll for Day 3")
            .is_some_and(|last| last.bottom() < view.bottom());
        let max_offset = shell.read(|root| root.pages.timeline.form.max_offset().y);
        shell.click("Close details");
        edit(shell, id, |event| {
            event.checks = [(0, "4 · Nothing stirs."), (48, "7 · Nothing stirs.")]
                .map(|(at, words)| crate::timeline::Check::new(at, words.into()))
                .to_vec();
        });
        shell.replace_in("Search the timeline", "day 3 stirs");
        shell.settle();
        assert_eq!(rows(shell), [1], "find the check two days after departure");
        shell.capture_step("timeline-hits__dated-row");
        shell.expect_text(Query::under(
            format!("timeline-row-{id}"),
            "Day 3 · 7 · Nothing stirs.",
        ));
        shell.press("down enter");
        shell.settle();
        shell.expect_unclipped("Clear the check for Day 3");
        shell.capture_step("timeline-hits__dated-check");

        shell.click("Close details");
        // Long enough to need more than the full page at 1920, but to fit at 3840.
        let watch = "7 · Nothing stirs. The watch from the old stone bridge stays on the road at night while the harbour bells call the sailors home and the last carts make their way across the marshes. The guards wait until the tide turns before they light the lamps and lead the last travellers to the ferry at the western watchtower.";
        edit(shell, id, |event| event.checks[1].words = watch.into());
        shell.settle();
        let preview = shell
            .drawn_words()
            .into_iter()
            .find(|(text, _)| text.starts_with("Day 3 · 7 · Nothing stirs."))
            .expect("the result from the matching day")
            .0;
        shell.capture_layout("timeline-hits__long-check");
        shell.click(&row(id));
        shell.expect_unclipped("Clear the check for Day 3");
        shell.click("Close details");

        let drawn_line = |shell: &mut Shell, word: &str| {
            let row = shell.expect_bounds(&row(id), "the matching journey");
            let labels = shell.drawn_words();
            let (_, at) = labels
                .iter()
                .find(|(text, at)| row.contains(&at.center()) && text.contains(word))
                .expect("the search word in the result");
            labels
                .iter()
                .filter(|(_, part)| row.contains(&part.center()) && part.top() == at.top())
                .map(|(text, _)| text.as_str())
                .collect::<String>()
        };
        let matching_line = |shell: &mut Shell, query: &str, capture: &str, word: &str| {
            shell.replace_in("Search the timeline", query);
            shell.capture_layout(capture);
            drawn_line(shell, word)
        };
        let whole_edges = |line: &str| {
            let words = line
                .strip_prefix("Day 3 · ")
                .unwrap()
                .trim_matches('…')
                .trim();
            assert!(
                format!(" {watch} ").contains(&format!(" {words} ")),
                "keep whole words on both sides of the hit: {line}"
            );
        };
        let middle = matching_line(shell, "day 3 harbour", "timeline-hits__middle", "harbour");
        assert!(middle.starts_with("Day 3 · "), "{middle}");
        whole_edges(&middle);
        assert!(
            middle.contains("at night while the harbour bells call"),
            "{middle}"
        );
        let check = matching_line(
            shell,
            "day 3 watchtower",
            "timeline-hits__last-word",
            "watchtower",
        );
        assert!(
            check.starts_with("Day 3 · ") && check.ends_with("watchtower."),
            "{check}"
        );
        whole_edges(&check);
        shell.click(&row(id));
        shell.expect_unclipped("Clear the check for Day 3");
        shell.click("Close details");
        edit(shell, id, |event| {
            event.checks[1].words = watch
                .replace("bridge", "[bridge](Road.md)")
                .replace("watchtower", "[[Beacon|watchtower]]");
        });
        shell.capture_layout("timeline-hits__linked");
        shell.expect_unclipped(Query::under(format!("timeline-note-{id}"), "bridge"));
        shell.expect_contains("western watchtower.");
        let journey = shell.expect_unclipped(&row(id));
        assert!(
            {
                let linked = shell.expect_unclipped(Query::under(
                    format!("timeline-note-{id}"),
                    &format!("Day 3 · {watch}"),
                ));
                linked.intersect(&journey) == linked
            },
            "the whole linked paragraph fits in the journey row"
        );
        for (query, capture, word, shown) in [
            (
                "day 3 road.md",
                "timeline-hits__target",
                "Road.md",
                "Road.md (bridge)",
            ),
            (
                "day 3 beacon",
                "timeline-hits__alias",
                "Beacon",
                "Beacon (watchtower)",
            ),
        ] {
            assert!(
                matching_line(shell, query, capture, word).contains(shown),
                "{query}"
            );
        }
        let long = format!(
            "7 · The ferryman waited at the old stone bridge. {}",
            [watch; 5].join(" ")
        );
        edit(shell, id, |event| event.checks[1].words.clone_from(&long));
        let near = matching_line(shell, "day 3 bridge", "timeline-hits__long-tail", "bridge");
        assert!(
            near.starts_with("Day 3 · ") && near.contains("at the old stone bridge."),
            "{near}"
        );
        if shell.size() == size(px(1200.), px(800.)) {
            shell.click(&row(id));
            shell.press("ctrl-k");
            shell.resize(1280., 800.);
            shell.capture_step("timeline-hits__near-lookup");
            let narrow = drawn_line(shell, "bridge");
            assert!(
                narrow.starts_with("Day 3 · ") && narrow.contains("stone bridge."),
                "{narrow}"
            );
            edit(shell, id, |event| {
                event.checks[1].words = "7 · Two merchants need bridge repairs.".into();
            });
            shell.capture_step("timeline-hits__short-lead-near-lookup");
            let short = drawn_line(shell, "bridge");
            assert!(
                short.starts_with("Day 3 · ") && short.contains("bridge"),
                "{short}"
            );
            shell.click("Close Lookup");
            shell.resize(1200., 800.);
            shell.scroll_into_view("Title");
            shell.click("Close details");
        }
        edit(shell, id, |event| {
            event.checks[1].words = long.replacen("bridge", "[bridge](Road.md)", 1);
        });
        shell.replace_in("Search the timeline", "day 3");
        shell.capture_layout("timeline-hits__day-only");
        shell.expect_unclipped(Query::under(format!("timeline-note-{id}"), "bridge"));
        let journey = shell.expect_unclipped(&row(id));
        let (day, _) = shell
            .unique_text(|text, at| {
                journey.contains(&at.center()) && text.starts_with("Day 3 · 7 · The ferryman")
            })
            .expect("the linked check for Day 3");
        assert!(day.ends_with('…') && day.chars().count() <= 181, "{day}");
        edit(shell, id, |event| {
            event.notes = long.replacen("stone", "wooden", 1)
        });
        let plain = matching_line(shell, "bridge", "timeline-hits__note-tail", "bridge");
        assert!(plain.contains("at the old wooden bridge."), "{plain}");
        let light = watch.replace("watchtower", "lighthouse");
        edit(shell, id, |event| event.notes.clone_from(&light));
        let note = matching_line(
            shell,
            "lighthouse",
            "timeline-hits__last-note-word",
            "lighthouse",
        );
        assert!(note.ends_with("lighthouse."), "{note}");
        edit(shell, id, |event| {
            event.notes.clear();
            event.checks[1].words = "7 · Nothing stirs.".into()
        });
        shell.replace_in("Search the timeline", "");
        new_session_on_page(shell, "The Crossing");
        let session = shell.selected_session().unwrap();
        shell.click("id:nav-Timeline");
        edit(shell, id, |event| {
            event.session = Some(session);
            event.checks[0].words = "16 · [[Bridge Ambush]] waits by the quarry.".into();
        });
        assert_eq!(event(shell, id).session, Some(session));
        shell.click(&row(id));
        shell.settle();
        assert!(
            shell.has_target("Plan “Bridge Ambush” for Day 1"),
            "{:?}",
            crate::gui::kit::probe::names()
        );
        shell.scroll_into_view("Plan “Bridge Ambush” for Day 1");
        shell.expect_unclipped("Plan “Bridge Ambush” for Day 1");
        change_note_outside(shell, |_, text| bad_fight_links(text));
        shell.scroll_into_view("Clear the check for Day 1");
        shell.expect_no_target("Plan “Bridge Ambush” for Day 1", "unreadable fight links");
        shell.expect_contains("carried_fights");
        shell.expect_unclipped("Clear the check for Day 1");
        shell.capture_layout("invalid-carry-journey");
        let scroll = shell.read(|root| root.pages.timeline.form.max_offset().y);
        (
            all.size.width,
            title.size.width,
            max_offset,
            view.size.height,
            beside && fits,
            scroll,
            preview.chars().count(),
            preview.ends_with("western watchtower."),
            (check.chars().count(), note.chars().count()),
            check == format!("Day 3 · {watch}") && note == light,
            (
                near.chars().count(),
                plain.chars().count(),
                journey.size.height,
            ),
        )
    });
    let shown = sizes.map(|view| view.6);
    assert!(
        shown.compact < shown.desktop && shown.desktop < shown.full_4k,
        "{shown:?}"
    );
    assert!(sizes.full_4k.7, "the whole result on the widest screen");
    let long = sizes.map(|view| view.10);
    assert!(
        long.compact.0 < long.desktop.0 && long.desktop.0 < long.full_4k.0,
        "{long:?}"
    );
    assert!(
        long.compact.1 < long.desktop.1 && long.desktop.1 < long.full_4k.1,
        "{long:?}"
    );
    assert!(long.compact.2 > long.full_4k.2, "{long:?}");
    let late = sizes.map(|view| view.8);
    assert!(
        late.compact.0 < late.desktop.0 && late.desktop.0 < late.full_4k.0,
        "{late:?}"
    );
    assert!(
        late.compact.1 < late.desktop.1 && late.desktop.1 < late.full_4k.1,
        "{late:?}"
    );
    assert!(
        sizes.full_4k.9,
        "the whole check and note when their last word matches"
    );
    assert!(sizes.compact.0 < sizes.compact.1, "Roll all fits its words");
    assert!(sizes.compact.1 < sizes.desktop.1);
    assert!(sizes.minimum.2 > sizes.narrow.2 && sizes.compact.2 > sizes.desktop.2);
    assert!(sizes.narrow.1 < sizes.desktop.1, "{sizes:?}");
    assert!(sizes.desktop.3 < sizes.tall.3);
    assert!(sizes.minimum.5 > sizes.narrow.5 && sizes.compact.5 > sizes.desktop.5);
    assert!(
        sizes.full_4k.4,
        "Notes beside the form and all checks in view"
    );
}

// A result in the footer can cover half of the menu at the edge of the form.
fn dismiss(shell: &mut Shell) {
    let close = || crate::gui::kit::probe::find_all("Dismiss this message");
    while let Some(close) = close().first() {
        shell.click_at(close.center());
    }
}

#[test]
fn planning_a_midnight_watch_uses_the_time_on_its_row() {
    for host in ["plan", "timeline"] {
        let mut shell = Shell::new(&format!("midnight-{host}"), Seed::Campaign);
        let watch = ROAD.replace("per=day", "per=watch");
        fs::write(shell.campaign().path.join("Road.md"), watch).unwrap();
        shell.update_app(|app| app.lookup.refresh());
        new_session_on_page(&mut shell, "The Crossing");
        crate::gui::pages::sessions::tests::plan_travel_on_new_day(&mut shell);
        let journey = events(&mut shell)[1].id.clone();
        edit(&mut shell, &journey, |event| {
            event.duration = "2 days".into();
            event.checks_table = Some("road".into());
        });
        shell.click("Travel");
        if host == "timeline" {
            shell.click(&format!("id:plan-event-timeline-{journey}"));
        }
        shell.type_in("Enter a roll for Day 2, 00:00", "16");
        shell.press("enter");
        shell.click("Plan “Bridge Ambush” for Day 2, 00:00");
        shell.expect_words("Day 2, 00:00 · Travel (event 2) · Added “Bridge Ambush” to the plan.");
        shell.expect_unclipped("Undo add Bridge Ambush · Day 2, 00:00 · Travel (event 2)");
    }
}

fn open_road_checks(shell: &mut Shell) {
    let north = ROAD
        .replace("On the road", "Old North Road")
        .replace("key=road", "key=north");
    fs::write(shell.campaign().path.join("North.md"), north).unwrap();
    add_road(shell);
    new_session_on_page(shell, "The Crossing");
    crate::gui::pages::sessions::tests::plan_travel_on_new_day(shell);
}

#[test]
fn pending_rolls_stay_with_their_journey_and_table() {
    let mut shell = Shell::new("pending-journey-rolls", Seed::Campaign);
    open_road_checks(&mut shell);
    let first = events(&mut shell)[1].id.clone();
    let second = shell.update_app(|app| app.timeline.add(Kind::Travel, None));
    for id in [&first, &second] {
        edit(&mut shell, id, |e| {
            e.checks_table = Some("road".into());
            e.duration = "1 day".into();
        });
    }
    shell.click("Travel");
    shell.type_in("Enter a roll for Day 1", "17");
    shell.click(&format!("id:plan-event-timeline-{first}"));
    shell.click(&row(&second));
    shell.expect_target("Roll for Day 2", "the second journey starts empty");
    shell.type_in("Enter a roll for Day 2", "9");
    shell.click(&row(&first));
    shell.expect_target("Use roll for Day 1", "the first journey kept its number");
    shell.click("Use roll for Day 1");
    assert!(
        event(&mut shell, &first).checks[0]
            .words
            .starts_with("17 ·")
    );
    shell.click("Clear the check for Day 1");
    shell.expect_target("Roll for Day 1", "a saved value ended the entry");
    shell.click(&row(&second));
    shell.expect_target("Use roll for Day 2", "the second entry stays independent");
    let table = format!("id:timeline-checks-{second}-table-button");
    shell.click_through(&[&table, "Old North Road"]);
    shell.expect_target("Roll for Day 2", "a new table starts empty");
    shell.press("ctrl-z");
    assert_eq!(
        event(&mut shell, &second).checks_table.as_deref(),
        Some("road")
    );
    shell.expect_target(
        "Roll for Day 2",
        "the old entry was retired by the table change",
    );
}

/// The checks of a journey work in the plan and in the Timeline.
#[test]
fn a_journeys_checks() {
    let mut shell = Shell::new("timeline-checks", Seed::Campaign);
    open_road_checks(&mut shell);
    let journey = events(&mut shell)[1].id.clone();
    edit(&mut shell, &journey, |event| {
        event.duration = "3 days".into()
    });
    shell.click("Travel");
    let checks = |shell: &mut Shell| {
        let checks = event(shell, &journey).checks;
        checks.iter().map(|check| check.at).collect::<Vec<_>>()
    };
    for host in ["plan", "timeline"] {
        if host == "timeline" {
            shell.click(&format!("id:plan-event-timeline-{journey}"));
            assert_eq!(shell.page(), crate::Page::Timeline);
        }
        let table = format!("id:{host}-checks-{journey}-table-button");
        if host == "plan" {
            shell.click("Roll for encounters");
        }
        dismiss(&mut shell);
        shell.scroll_into_view(&table);
        shell.type_in(&table, "no");
        shell.press("enter");
        assert_eq!(
            event(&mut shell, &journey).checks_table.as_deref(),
            Some("north"),
            "{host}: the matching table comes before No checks"
        );
        shell.click_through(&[&table, "On the road"]);
        assert_eq!(
            event(&mut shell, &journey).checks_table.as_deref(),
            Some("road")
        );
        assert!(!shell.shows_text("Changing tables keeps earlier rolls."));
        edit(&mut shell, &journey, |e| e.duration = "2 days".into());
        shell.click("Roll all 2");
        assert_eq!(checks(&mut shell), [Some(0), Some(24)]);
        shell.press("ctrl-z");
        assert!(checks(&mut shell).is_empty(), "one Undo for both rolls");
        for roll in ["7", "16"] {
            let last = "Enter a roll for Day 2";
            shell.type_in("Enter a roll for Day 1", roll);
            let before = shell.expect_unclipped(last);
            let press = shell.expect_unclipped("Use roll for Day 1").center();
            shell.click_at(press);
            let after = shell.expect_unclipped(last);
            let next = shell.expect_unclipped("Roll for Day 2");
            eprintln!(
                "{host} roll {roll}, Day 2 field moved {:?}",
                after.origin - before.origin
            );
            assert!(
                !next.contains(&press),
                "{host}: a second click must miss Day 2"
            );
            let clear = shell.expect_unclipped("Clear the check for Day 1");
            if roll == "7" {
                assert_eq!(before, after, "{host}: a short result fits its own row");
            } else {
                assert!(
                    clear.bottom() <= after.top(),
                    "{host}: space for the full result"
                );
            }
            shell.capture_step(&format!("journey-{host}-last-after-{roll}"));
            shell.click_at_count(press, 2);
            assert_eq!(
                checks(&mut shell),
                [Some(0)],
                "a double click rolled only Day 1"
            );
            shell.click("Clear the check for Day 1");
            assert!(checks(&mut shell).is_empty());
            dismiss(&mut shell);
        }
        edit(&mut shell, &journey, |e| e.duration = "3 days".into());
        if host == "plan" {
            let first = "Enter a roll for Day 1";
            let second = "Enter a roll for Day 2";
            shell.type_in(first, "17");
            shell.click(&format!("id:plan-event-timeline-{journey}"));
            shell.expect_target("Use roll for Day 1", "Timeline has the pending roll");
            shell.click("Roll empty rows (2)");
            assert_eq!(checks(&mut shell), [Some(24), Some(48)]);
            shell.press("ctrl-z");
            assert!(checks(&mut shell).is_empty());
            shell.type_in(second, "9");
            shell.click("id:nav-Session");
            if !shell.has_target(first) {
                shell.click(&format!("id:plan-row-{journey}"));
            }
            shell.expect_target("Use roll for Day 2", "Events has the pending roll");
            shell.click("Roll empty rows (1)");
            assert_eq!(checks(&mut shell), [Some(48)]);
            shell.press("ctrl-z");
            assert!(checks(&mut shell).is_empty());
            shell.click("Use roll for Day 1");
            assert!(
                event(&mut shell, &journey).checks[0]
                    .words
                    .starts_with("17 ·")
            );
            shell.click("Clear the check for Day 1");
            shell.expect_target("Roll for Day 1", "the submitted number is gone");
            shell.expect_target("Use roll for Day 2", "the other entry stays");
            shell.replace_in(second, "");
            dismiss(&mut shell);
        }
        shell.type_in("Enter a roll for Day 1", "16");
        shell.type_in("Enter a roll for Day 2", "25");
        let last = "Enter a roll for Day 3";
        shell.click(last);
        let position = shell.expect_unclipped(last);
        shell.type_text("1");
        shell.expect_focus(last);
        assert_eq!(shell.expect_unclipped(last), position, "{host}: last digit");
        shell.expect_unclipped("Roll empty rows (0)");
        shell.capture(&format!("travel-checks__{host}-filled__1200x800"));
        shell.press("backspace");
        assert_eq!(shell.expect_unclipped(last), position, "{host}: cleared");
        shell.type_text("x");
        shell.press("enter");
        shell.expect_unclipped("Type a whole number.");
        let all = shell.expect_unclipped("Roll empty rows (0)");
        shell.hint_at(
            all.center(),
            "Every row is filled. Clear a field to roll it.",
        );
        shell.press("backspace");
        shell.click("Roll empty rows (1)");
        assert_eq!(
            checks(&mut shell),
            [Some(48)],
            "{host}: only Day 3 was empty"
        );
        shell.expect_words("Day 3 · Travel (event 2) · 1 travel check rolled.");
        shell.expect_unclipped("Undo roll 1 travel check · Day 3 · Travel (event 2)");
        shell.click("Use roll for Day 2");
        assert_eq!(checks(&mut shell).len(), 1, "{host}: a d20 has no 25");
        shell.expect_bounds("Use roll for Day 2", "a refused roll keeps its number");
        let warning = "1d20 rolled 25, and no row has it.";
        shell.expect_unclipped(warning);
        shell.click("Use roll for Day 1");
        shell.expect_unclipped(warning);
        shell.expect_words("Day 1 · Travel (event 2) · 1 travel check rolled.");
        shell.expect_unclipped("Undo roll 1 travel check · Day 1 · Travel (event 2)");
        let first = event(&mut shell, &journey).checks[0].clone();
        assert!(first.words.starts_with("16 · [[Bridge Ambush]]"));
        shell.expect_words("Changing tables keeps earlier rolls.");
        shell.capture(&format!("travel-checks__{host}__1200x800"));
        shell.click_through(&[&table, "No checks"]);
        shell.expect_contains("Clear the results first.");
        shell.press("escape");
        assert_eq!(checks(&mut shell), [Some(0), Some(48)]);
        shell.click("Clear the check for Day 1");
        assert_eq!(checks(&mut shell), [Some(48)]);
        shell.expect_unclipped(warning);
        shell.press("ctrl-z");
        assert_eq!(checks(&mut shell), [Some(0), Some(48)], "{host}: Ctrl+Z");
        shell.expect_unclipped(warning);
        shell.click_through(&["Clear the check for Day 1", "Clear the check for Day 3"]);
        dismiss(&mut shell);
        edit(&mut shell, &journey, |e| {
            e.checks_table = Some("old-road".into())
        });
        shell.scroll_into_view(&table);
        shell.expect_contains(
            "Restore the table with key “old-road” in World or choose another table for new rolls.",
        );
        shell.capture_step(&format!("journey-{host}-missing-table"));
        shell.click_through(&[&table, "On the road"]);
        assert_eq!(
            event(&mut shell, &journey).checks_table.as_deref(),
            Some("road")
        );
        shell.click_through(&[&table, "No checks"]);
        assert_eq!(event(&mut shell, &journey).checks_table, None);
    }

    let table = format!("id:timeline-checks-{journey}-table-button");
    dismiss(&mut shell);
    shell.scroll_into_view(&table);
    shell.click_through(&[&table, "On the road"]);
    shell.replace_in("Enter a roll for Day 2", "16");
    shell.press("enter");
    shell.expect_focus("Enter a roll for Day 3");
    shell.scroll_into_view("Session of this event");
    shell.click_through(&["Session of this event", "No session"]);
    shell.type_in("Assign session", "Crossing");
    shell.press("enter");
    dismiss(&mut shell);
    change_note_outside(&mut shell, |_, text| bad_fight_links(text));
    shell.scroll_into_view("Enter a roll for Day 3");
    shell.expect_no_target(
        "Plan “Bridge Ambush” for Day 2",
        "the plan has unreadable fight links",
    );
    shell.expect_contains("carried_fights");
    shell.capture_step("invalid-carry-timeline");
    change_note_outside(&mut shell, |_, text| {
        text.replace("carried_fights: my notes\n", "")
    });
    // Both checks offer the same fight. Choose the later one by name first.
    shell.replace_in("Enter a roll for Day 1", "16");
    shell.press("enter");
    shell.expect_target("Plan “Bridge Ambush” for Day 1", "the first check");
    shell.click("Plan “Bridge Ambush” for Day 2");
    shell.expect_words("Day 2 · Travel (event 2) · Added “Bridge Ambush” to the plan.");
    shell.expect_unclipped("Undo add Bridge Ambush · Day 2 · Travel (event 2)");
    dismiss(&mut shell);
    shell.scroll_into_view("Enter a roll for Day 3");
    shell.expect_words("In the plan");
    let note = session_file(&mut shell);
    let planned = || {
        fs::read_to_string(&note)
            .unwrap()
            .contains("[[Bridge Ambush]]")
    };
    assert!(planned());

    // The same encounter on Day 1 has its own Plan button and Undo.
    shell.click("Plan “Bridge Ambush” for Day 1");
    shell.expect_words("Day 1 · Travel (event 2) · Added “Bridge Ambush” to the plan.");
    let count = || {
        fs::read_to_string(&note)
            .unwrap()
            .matches("[[Bridge Ambush]]")
            .count()
    };
    assert_eq!(count(), 2);
    shell.click("Undo add Bridge Ambush · Day 1 · Travel (event 2)");
    assert_eq!(count(), 1);
    let after = fs::read_to_string(&note).unwrap();
    assert_eq!(checks(&mut shell), [Some(0), Some(24)]);
    for check in &event(&mut shell, &journey).checks {
        let mark = crate::timeline::checks::RoadMark::new(&journey, check).unwrap();
        assert_eq!(after.contains(&mark.comment()), check.at == Some(24));
    }
    shell.click("Clear the check for Day 1");
    shell.replace_in("How long", "1 day");
    shell.expect_words("Outside this journey now");
    shell.update_and_notify(|root| {
        root.app
            .world_page
            .asks
            .push(crate::requests::Ask::Find("quarry gate".into()))
    });
    shell.settle();
    let found = shell.read_app(|app| {
        let mut rows = 0..app.lookup.result_count();
        rows.find(|&row| app.lookup.result_row(row).unwrap().event.as_ref() == Some(&journey))
    });
    shell.click(&format!("id:lookup-result-{}", found.unwrap()));
    shell.click("Open on the timeline");
    shell.expect_unclipped("Clear the check for Day 2");
}

#[test]
fn journey_table_choices_draw_only_the_visible_rows() {
    use crate::gui::kit::probe;
    use splat_campaign::roll_table::TABLE_NAMES;
    use splat_content::matching::choices::{ROWS_GIVEN, SEARCHES};

    let views = crate::gui::harness::layouts("journey-tables", Seed::Campaign, |shell| {
        let tables: String = (0..256)
            .map(|i| {
                format!("## Ford {i:03}\n\n<!-- splat:rolls key=ford-{i} dice=1d20 per=day -->\n\n| d20 | Sight |\n| --- | --- |\n| 1-20 | A ferry. |\n\n")
            })
            .collect();
        let file = shell.campaign().path.join("Fords.md");
        fs::write(&file, &tables).unwrap();
        shell.reload_index(None);
        new_session_on_page(shell, "The Crossing");
        crate::gui::pages::sessions::tests::plan_travel_on_new_day(shell);
        let journey = events(shell)[1].id.clone();
        edit(shell, &journey, |event| event.duration = "3 days".into());
        shell.click_through(&["Travel", "Roll for encounters"]);
        let mut beside = false;
        let visible = ["plan", "timeline"].map(|host| {
            if host == "timeline" {
                let link = format!("plan-event-timeline-{journey}");
                shell.scroll_into_view(&format!("id:{link}"));
                let words = shell.expect_text(Query::under(link, "Timeline"));
                shell.click_at(words.center());
                assert_eq!(shell.page(), crate::Page::Timeline);
            }
            let table = format!("id:{host}-checks-{journey}-table-button");
            shell.scroll_into_view(&table);
            let field = shell.expect_unclipped(&table);
            if host == "plan" {
                beside = shell
                    .bounds("Note text")
                    .is_some_and(|note| note.left() > field.right());
            }
            let steady = |shell: &mut Shell, visible: usize| {
                let searches = SEARCHES.get();
                let names = TABLE_NAMES.get();
                let rows = shell.frame_work(2, || ROWS_GIVEN.get());
                assert_eq!(SEARCHES.get(), searches, "reuse the search on {host}");
                assert!(TABLE_NAMES.get() - names <= 2, "reuse the names on {host}");
                assert!(
                    rows <= 4 * (visible + 4),
                    "{rows} rows on {host} for {visible} in view"
                );
            };
            steady(shell, 0);
            if host == "timeline" {
                shell.click("How long");
                shell.tab_into(&table, 4);
                shell.press("enter");
            } else {
                shell.click(&table);
            }
            shell.expect_unclipped("Find a roll table");
            shell.capture_layout(&format!("journey-{host}-tables"));
            let list = shell.expect_unclipped("Table for new rolls choices");
            let (mut drawn, mut whole) = (0, 0);
            probe::for_each_target(|name, row| {
                if name.starts_with("Ford ") && !name.ends_with("(checked)") {
                    drawn += 1;
                    whole += usize::from(row.top() >= list.top() && row.bottom() <= list.bottom());
                }
            });
            assert!(
                whole > 0 && drawn <= whole + 2,
                "{drawn} rows on {host} for {whole} in view"
            );
            steady(shell, whole);
            if host == "plan" {
                shell.turn_wheel(list.center(), -20_000.);
                shell.expect_no_target("Ford 000", "the first row has scrolled away");
                shell.expect_unclipped("Ford 255");
                steady(shell, whole);
                shell.click("Ford 255");
                assert_eq!(
                    event(shell, &journey).checks_table.as_deref(),
                    Some("ford-255")
                );
                shell.click(&table);
            }
            shell.expect_focus("Find a roll table");
            let query = if host == "plan" {
                "Ford 254"
            } else {
                "Ford 25"
            };
            shell.fixture_text(query);
            shell.settle();
            shell.capture_layout(&format!("journey-{host}-search"));
            let key = if host == "plan" {
                shell.expect_unclipped("Ford 254");
                "ford-254"
            } else {
                shell.press("down down down down down");
                shell.expect_unclipped("Ford 255");
                "ford-255"
            };
            shell.press("enter");
            shell.expect_no_target("Find a roll table", "Enter chose the table");
            assert_eq!(event(shell, &journey).checks_table.as_deref(), Some(key));
            steady(shell, 0);
            if host == "plan" && shell.size().width == px(1200.) {
                let undo = shell
                    .expect_unclipped("Undo change to table “Ford 254” · Day 1 · Travel (event 2)");
                assert!(
                    undo.bottom() < field.top(),
                    "the free header keeps the result off the form"
                );
            }
            let check_result = |shell: &mut Shell, table: &str, title: &str| {
                shell.settle();
                let bar = shell.expect_unclipped("Window results");
                let undo = format!("Undo change to table “{table}” · Day 1 · {title} (event 2)");
                shell.expect_unclipped(&undo);
                shell.expect_unclipped("id:older-results");
                shell.expect_unclipped(Query::under("current-result", "Dismiss this message"));
                let next = if host == "plan" { "Title" } else { NOTES };
                if host == "plan" {
                    let length = shell.expect_unclipped("How long");
                    assert!(
                        !bar.intersects(&length),
                        "{bar:?} over duration at {length:?}"
                    );
                }
                for control in [
                    "Table for new rolls",
                    "Roll all 3",
                    "Roll for Day 1",
                    "Roll for Day 2",
                    "Roll for Day 3",
                    next,
                ] {
                    let part = shell.expect_unclipped(control);
                    assert!(!bar.intersects(&part), "{bar:?} over {control} at {part:?}");
                }
                let label = if host == "plan" { "Title" } else { "Notes" };
                let (_, caption) = shell
                    .unique_text(|words, at| {
                        words == label && at.left() >= field.left() - HAIRLINE_WIDTH
                    })
                    .expect("the next field label");
                assert!(
                    !bar.intersects(&caption),
                    "{bar:?} over {label} at {caption:?}"
                );
                undo
            };
            check_result(
                shell,
                if host == "plan" {
                    "Ford 254"
                } else {
                    "Ford 255"
                },
                "Travel",
            );
            shell.capture_layout(&format!("journey-{host}-chosen"));
            let name = "Through the drowned forest to the ferry at the old northern crossing";
            let before = event(shell, &journey);
            edit(shell, &journey, |event| {
                event.title = name.into();
                event.notes = "Ask the ferryman about the missing caravan.".into();
            });
            shell.settle();
            shell.click(&table);
            shell.fixture_text("Ford 253");
            shell.settle();
            shell.press("enter");
            let undo = check_result(shell, "Ford 253", name);
            shell.capture_layout(&format!("journey-{host}-long-name"));
            if host == "plan" {
                let bar = shell.expect_unclipped("Window results");
                for part in ["row", "menu-button"] {
                    let heading = shell.expect_unclipped(&format!("id:plan-{part}-{journey}"));
                    assert!(
                        !bar.intersects(&heading),
                        "{bar:?} over {part} at {heading:?}"
                    );
                }
                if shell.size().width == px(1200.) {
                    let title = shell.expect_unclipped("Title");
                    assert!(bar.left() >= title.right());
                    shell.turn_wheel(title.center(), -100.);
                    shell.settle();
                    assert!(shell.expect_unclipped("Title").top() < title.top());
                    assert_eq!(shell.expect_unclipped("Window results"), bar);
                }
            }
            shell.click(&undo);
            assert_eq!(event(shell, &journey).checks_table.as_deref(), Some(key));
            edit(shell, &journey, |event| {
                event.title = before.title;
                event.notes = before.notes;
            });
            shell.settle();
            whole
        });
        // A sync moves the chosen row and gives it the same name as another table.
        shell.click(&format!("id:timeline-checks-{journey}-table-button"));
        shell.expect_unclipped("Ford 255");
        let list = shell.expect_unclipped("Table for new rolls choices");
        let slot = shell.expect_unclipped("Ford 254").top() - list.top();
        fs::write(&file, tables.replace("Ford 255", "Ford 001")).unwrap();
        shell.reload_index(None);
        shell.settle();
        let renamed = "Ford 001 · Fords.md · ford-255";
        // The same slot stays in view. A longer button can leave less room below it.
        let list = shell.expect_unclipped("Table for new rolls choices");
        assert_eq!(shell.expect_unclipped("Ford 253").top() - list.top(), slot);
        shell.turn_wheel(list.center(), -20_000.);
        shell.expect_unclipped("Ford 254");
        // Tab brings the active row into view even after the DM has scrolled away.
        let copies = |shell: &mut Shell| {
            shell
                .drawn_words()
                .iter()
                .filter(|(text, _)| text == renamed)
                .count()
        };
        let before = copies(shell);
        shell.press("tab");
        shell.settle();
        shell.expect_unclipped(renamed);
        shell.capture_layout("journey-timeline-synced");
        assert_eq!(copies(shell), before, "a short name needs no hint");
        shell.press("enter");
        shell.expect_words(renamed);
        assert_eq!(
            event(shell, &journey).checks_table.as_deref(),
            Some("ford-255")
        );
        let field = shell.expect_unclipped("Table for new rolls");
        (beside, field.size.width, visible)
    });
    assert!(
        !views.compact.0 && views.desktop.0 && views.full_4k.0,
        "{views:?}"
    );
    assert!(
        views.desktop.1 > views.compact.1 && views.desktop.1 > views.narrow.1,
        "{views:?}"
    );
    for host in [0, 1] {
        assert!(views.minimum.2[host] < views.narrow.2[host], "{views:?}");
        assert!(views.compact.2[host] < views.desktop.2[host], "{views:?}");
        assert!(views.desktop.2[host] < views.tall.2[host], "{views:?}");
    }
}

/// A plan between Outline and Lookup can be narrower than either panel. Several tables
/// share a heading. A roll of 17 tells us which one we used.
#[test]
fn journey_checks_fit_between_the_panels() {
    use crate::gui::kit::probe;

    let views = crate::gui::harness::layouts("journey-checks", Seed::Campaign, |shell| {
        let heading = "Crossing the river after dark";
        let dice = "2d20kh1+1d4+1d6+5";
        let bridge = "The river by the ruined bridge after nightfall";
        let end = "river-crossing-by-the-ruined-bridge_2";
        let table = |title: &str, key: &str, result: &str| {
            format!(
                "## {title}\n\n<!-- splat:rolls key={key} dice={dice} per=12h -->\n\n| Roll | Sight |\n| --- | --- |\n| 8-35 | {result} |\n"
            )
        };
        let patrol = [
            (
                "harbour-crossing-north-by-the-ruined-bridge",
                "harbour",
                "bridge",
            ),
            (
                "river-crossing-north-by-the-ruined-bridge",
                "north",
                "river",
            ),
            (
                "river-crossing-south-by-the-ruined-bridge",
                "south",
                "river",
            ),
            ("river-crossing-south-by-the-ruined-bridge_2", "_2", "south"),
        ];
        let watch = [
            (
                "river-crossing-north-by-the-ruined-tower",
                "north",
                "ruined",
            ),
            (
                "river-crossing-north-by-the-walled-tower",
                "north",
                "walled",
            ),
            (
                "river-crossing-south-by-the-ruined-tower",
                "south",
                "ruined",
            ),
            (
                "river-crossing-south-by-the-walled-tower",
                "south",
                "walled",
            ),
        ];
        let groups = [("Watch", watch), ("Patrol", patrol)];
        let road: String = groups
            .iter()
            .flat_map(|(title, choices)| {
                choices.iter().map(move |(key, ..)| table(title, key, key))
            })
            .collect();
        fs::write(shell.campaign().path.join("Patrol.md"), road).unwrap();
        for (road, side, result) in [
            ("North", "north", "A wolf howls."),
            ("South", "south", "A ferry arrives."),
        ] {
            let file = shell.campaign().path.join(format!("{road} Road.md"));
            let table = |title: &str, key: &str| table(title, key, result);
            let ford = table(heading, &format!("{side}-ford"));
            let river = table(
                &format!("{heading} at high water"),
                &format!("{side}-river-crossing"),
            );
            let crossing = table(bridge, &format!("{side}-{end}"));
            fs::write(
                file,
                format!("# {road} Road\n\n{ford}\n{river}\n{crossing}"),
            )
            .unwrap();
        }
        shell.reload_index(None);
        new_session_on_page(shell, "The crossing");
        crate::gui::pages::sessions::tests::plan_travel_on_new_day(shell);
        let id = events(shell)[1].id.clone();
        edit(shell, &id, |event| event.duration = "10 days".into());
        shell.click_through(&["Travel", "Roll for encounters"]);
        dismiss(shell);
        shell.choose_menu("Left panel view", "Outline");
        let path = file(shell);
        ["plan", "timeline"].map(|host| {
            if host == "timeline" {
                shell.click(&format!("id:plan-event-timeline-{id}"));
            }
            let field = format!("id:{host}-checks-{id}-table-button");
            let input = "Enter a roll for Day 1";
            let south = format!("{heading} · South Road.md · south-ford");
            shell.press("ctrl-k");
            let lookup = shell.expect_unclipped("Resize Lookup column");
            shell.click(&field);
            shell.type_text("bridge");
            shell.capture_layout(&format!("journey-{host}-bridge"));
            for side in ["North", "South"] {
                let prefix = format!("{}-", side.to_lowercase());
                let key = format!("{prefix}{end}");
                let label = format!("{bridge} · {side} Road.md · {key}");
                let row = shell.expect_unclipped(&label);
                let drawn = shell.drawn_words();
                assert!(
                    drawn.iter().any(|(text, at)| row.contains(&at.center())
                        && text.starts_with(&prefix)
                        && text.ends_with("_2")),
                    "show both ends of {key}"
                );
            }
            let beside_picker = |shell: &mut Shell, words: &str| {
                let menu = probe::layout::menu_bounds().unwrap();
                let hint = shell.expect_text(words.into());
                let chooser = shell.expect_bounds(&field, "the table chooser");
                assert!(
                    !hint.intersects(&menu) && !hint.intersects(&chooser),
                    "keep the choices, search and chooser clear of {hint:?}"
                );
            };
            let south_bridge = format!("{bridge} · South Road.md · south-{end}");
            let row = shell.expect_unclipped(&south_bridge);
            let drawn = shell.drawn_words();
            let shows = |words: &str| {
                drawn
                    .iter()
                    .any(|(text, at)| row.contains(&at.center()) && text.trim() == words)
            };
            let cut =
                !shows(bridge) || !shows("South Road.md ·") || !shows(&format!("south-{end}"));
            shell.pointer_batch(vec![pointer::hover(row.center())]);
            shell.wait(Duration::from_millis(600));
            shell.capture_layout(&format!("journey-{host}-bridge-hover"));
            assert_eq!(
                shell
                    .drawn_words()
                    .iter()
                    .any(|(text, _)| text == &south_bridge),
                cut,
                "hover shows the complete table name when cut"
            );
            if host == "plan" && cut {
                beside_picker(shell, &south_bridge);
            }
            let search = shell.expect_unclipped("Find a roll table");
            shell.pointer_batch(vec![pointer::hover(search.center())]);
            shell.press("down");
            assert!(
                !shell
                    .drawn_words()
                    .iter()
                    .any(|(text, _)| text == &south_bridge)
            );
            shell.tab_into("Table for new rolls choices", 2);
            shell.settle();
            shell.capture_layout(&format!("journey-{host}-bridge-focus"));
            let menu = probe::layout::menu_bounds().unwrap();
            assert!(menu.right() < lookup.left());
            assert_eq!(shell.expect_unclipped(&south_bridge), row);
            assert_eq!(
                shell
                    .drawn_words()
                    .iter()
                    .any(|(text, at)| at.right() < lookup.left() && text == &south_bridge),
                cut,
                "Tab shows the complete table name in the pane when cut"
            );
            if host == "plan" && cut {
                beside_picker(shell, &south_bridge);
            }
            shell.replace_in("Find a roll table", "crossing");
            let check_menu = |shell: &mut Shell| {
                let lookup = shell.expect_unclipped("Resize Lookup column");
                let list = shell.expect_unclipped("Table for new rolls choices");
                assert!(list.right() < lookup.left());
                let drawn = shell.drawn_words();
                for key in [
                    "north-ford",
                    "south-ford",
                    "north-river-crossing",
                    "south-river-crossing",
                ] {
                    assert!(
                        drawn
                            .iter()
                            .any(|(text, at)| list.contains(&at.center()) && text.ends_with(key)),
                        "{host} at {:?} must show {key} in the list",
                        shell.size()
                    );
                }
            };
            // As the plan grows past the width for compact controls the keys must stay distinct.
            if host == "plan" && shell.size().width == px(1200.) {
                // Check both sides of 296 and 560 px in the plan, as well as the wider layouts.
                for width in [1041., 1042., 1096., 1097., 1649., 1650., 1683., 1684.] {
                    shell.resize(width, 800.);
                    shell.capture_step("journey-plan__river-keys");
                    check_menu(shell);
                    let title = format!("{heading} at high water");
                    if width == 1097. {
                        assert!(shell.drawn_words().iter().any(|(text, _)| text == &title));
                    }
                    if width == 1042. {
                        // Only the heading is cut. The hint must still identify its table.
                        assert!(!shell.drawn_words().iter().any(|(text, _)| text == &title));
                        shell.press("down down down");
                        shell.tab_into("Table for new rolls choices", 2);
                        shell.settle();
                        let label = format!("{title} · South Road.md · south-river-crossing");
                        assert!(shell.drawn_words().iter().any(|(text, _)| text == &label));
                        shell.replace_in("Find a roll table", "crossing");
                    }
                }
                shell.resize(1200., 800.);
            }
            shell.capture_layout(&format!("journey-{host}-duplicates"));
            check_menu(shell);
            if host == "plan" {
                shell.click(&south);
            } else {
                shell.press("down enter");
            }
            dismiss(shell);
            shell.scroll_into_view(&field);
            shell.capture_layout(&format!("journey-{host}-dice"));
            let button = shell.expect_unclipped(&field);
            let value = shell.expect_unclipped("Table for new rolls value");
            shell.expect_words(&south);
            shell.expect_contains(&format!("{dice} every 12 hours"));
            let drawn = shell.drawn_words();
            let (words, at) = drawn
                .iter()
                .find(|(s, _)| s.contains(dice))
                .expect("the dice");
            let below = at.top() >= button.bottom();
            let dot = drawn.iter().any(|(s, dot)| {
                s == "·"
                    && dot.center().y >= at.top()
                    && dot.center().y <= at.bottom()
                    && dot.right() <= at.left()
                    && dot.left() >= button.left() - crate::gui::theme::S
            });
            assert!(
                !words.starts_with('·'),
                "no leading dot before wrapped dice"
            );
            assert_eq!(dot, !below, "a dot only beside the table button on {host}");
            if below {
                let caption = shell.expect_text("Table for new rolls".into());
                assert_eq!(at.left(), caption.left(), "align the dice with the field");
            }
            // Scroll past the middle of the first field to see the whole row.
            shell.scroll_into_view("Enter a roll for Day 1, 12:00");
            shell.click(input);
            let before = shell.expect_unclipped(input);
            assert!(value.size.width >= before.size.width, "{value:?}");
            let window = gpui::Bounds::new(Default::default(), shell.size());
            let visible = probe::whole_targets("Enter a roll for ", window);
            shell.type_text("17");
            shell.capture_layout(&format!("journey-{host}-typed"));
            let typed = shell.expect_unclipped(input);
            assert_eq!(
                typed.left(),
                before.left(),
                "typing must keep the field in place"
            );
            let apply = shell.expect_unclipped("Use roll for Day 1");
            assert!(typed.right().max(apply.right()) < lookup.left());

            let rest = "Roll empty rows (19)";
            shell.click(&field);
            shell.press("escape");
            shell.tab_into(rest, 1);
            shell.expect_focus(rest);
            shell.capture_layout(&format!("journey-{host}-empty"));
            let batch = shell.expect_unclipped(rest);
            assert!(batch.right() < lookup.left());
            assert!(shell.expect_unclipped(&field).bottom() <= batch.top());
            assert!(batch.bottom() <= shell.expect_bounds(input, "the first roll").top());
            assert!(shell.drawn_words().iter().any(|(text, _)| text == rest));
            // Scroll past the middle of the last field, as for the first row.
            let last = "Enter a roll for Day 10, 12:00";
            let at = shell.scroll_into_view(last);
            shell.turn_wheel(at, -f32::from(typed.size.height));
            shell.expect_unclipped(last);
            shell.click(last);
            shell.expect_focus(last);
            if shell.size() == size(px(960.), px(640.)) {
                for (typed, why) in [
                    ("x", "Type a whole number.".to_owned()),
                    ("99", format!("{dice} rolled 99, and no row has it.")),
                ] {
                    shell.replace_in(last, typed);
                    // Leave the whole field at the bottom with no room for the warning.
                    let (entry, view) = Query::from(last).control();
                    let speed = shell.read_app(|app| app.touchpad_speed.factor());
                    let gap = view.bottom() - entry.bottom() - crate::gui::theme::XS;
                    shell.turn_wheel(entry.center(), f32::from(gap) / speed);
                    let edge = shell.expect_unclipped(last);
                    assert!(view.bottom() - edge.bottom() <= crate::gui::theme::S);
                    shell.press("enter");
                    shell.expect_focus(last);
                    let reason = shell.expect_unclipped(&why);
                    assert!(reason.top() >= shell.expect_unclipped(last).bottom());
                    shell.capture_step(&format!("journey-{host}-refused-{typed}"));
                }
                shell.replace_in(last, "");
            }
            shell.click(input);
            shell.press("enter");
            dismiss(shell);
            let saved = on_disk(&path, &id);
            assert_eq!(saved.checks_table.as_deref(), Some("south-ford"));
            assert_eq!(saved.checks[0].words, "17 · A ferry arrives.");

            shell.click("Close Lookup");
            shell.click(&field);
            let north = format!("{heading} · North Road.md · north-ford");
            shell.click(&north);
            dismiss(shell);
            shell.scroll_into_view(&field);
            shell.capture_layout(&format!("journey-{host}-earlier"));
            shell.expect_words(&north);
            let clear = shell.expect_unclipped("Clear the check for Day 1");
            let rolled = shell.expect_text("17 · A ferry arrives.".into());
            assert!(
                clear.right() - rolled.left() <= crate::gui::theme::READER_MEASURE,
                "Clear stays beside its result on {host}"
            );
            let batch = shell.expect_unclipped("Roll all 19");
            assert!(shell.expect_unclipped(&field).bottom() <= batch.top());
            let changed = on_disk(&path, &id);
            assert_eq!(changed.checks_table.as_deref(), Some("north-ford"));
            assert_eq!(changed.checks, saved.checks);

            shell.press("ctrl-k");
            shell.scroll_into_view(&field);
            let check_advice = |shell: &mut Shell, state: &str| {
                shell.capture_layout(&format!("journey-{host}-{state}-lookup"));
                let advice = "Changing tables keeps earlier rolls.";
                let (_, drawn) = shell
                    .drawn_words()
                    .into_iter()
                    .find(|(words, _)| words == advice)
                    .expect("the advice about earlier rolls");
                let visible = shell.expect_text(advice.into());
                assert!(
                    probe::layout::unclipped(drawn, visible),
                    "{host}: advice {drawn:?} must fit in {visible:?}"
                );
            };
            check_advice(shell, "earlier");

            // Two sets of four tables in one note. Show all the words that tell them apart.
            shell.click(&field);
            let label = |name, key| format!("{name} · Patrol.md · {key}");
            for (name, choices) in groups {
                shell.replace_in("Find a roll table", name);
                shell.capture_layout(&format!("journey-{host}-{}", name.to_lowercase()));
                let drawn = shell.drawn_words();
                let mut seen = std::collections::HashSet::new();
                for (key, a, b) in choices {
                    let row = shell.expect_unclipped(&label(name, key));
                    let shown = drawn
                        .iter()
                        .find(|(text, at)| {
                            row.contains(&at.center()) && text.contains(a) && text.contains(b)
                        })
                        .map(|(s, _)| s.as_str())
                        .unwrap_or_default();
                    assert!(
                        !shown.is_empty(),
                        "show {a} and {b} in {key} on {host} at {:?}",
                        shell.size()
                    );
                    assert!(seen.insert(shown), "a distinct key on each row");
                    if shell.size().width >= px(1200.) {
                        assert_eq!(shown, key, "show the whole key when there is room");
                    }
                }
            }
            let key = patrol[2].0;
            let full = label("Patrol", key);
            if host == "plan" {
                if shell.size() == size(px(960.), px(640.)) {
                    let row = shell.expect_unclipped(&full);
                    shell.hint_at(row.center(), &full);
                    shell.capture_step("journey-plan__patrol-hover");
                    beside_picker(shell, &full);
                    let search = shell.expect_unclipped("Find a roll table");
                    shell.pointer_batch(vec![pointer::hover(search.center())]);
                    shell.press("down down");
                    shell.tab_into("Table for new rolls choices", 2);
                    shell.settle();
                    shell.capture_step("journey-plan__patrol-focus");
                    beside_picker(shell, &full);
                    assert!(shell.drawn_words().iter().any(|(text, _)| text == &full));
                }
                shell.click(&full);
            } else {
                shell.press("down down enter");
            }
            dismiss(shell);
            let chosen = on_disk(&path, &id);
            assert_eq!(chosen.checks_table.as_deref(), Some(key));
            assert_eq!(chosen.checks, saved.checks);
            edit(shell, &id, |event| event.duration = "1 day".into());
            shell.scroll_into_view("Clear the check for Day 1");
            check_advice(shell, "last");
            shell.click("Close Lookup");
            shell.scroll_into_view("Enter a roll for Day 1, 12:00");
            shell.expect_unclipped("Enter a roll for Day 1, 12:00");
            shell.expect_words("Changing tables keeps earlier rolls.");
            shell.capture_layout(&format!("journey-{host}-last"));
            edit(shell, &id, |event| event.duration = "10 days".into());
            shell.scroll_into_view("Clear the check for Day 1");
            shell.click("Clear the check for Day 1");
            dismiss(shell);
            (button.size, visible)
        })
    });
    assert!(
        views.narrow[0].0.width < views.desktop[0].0.width,
        "{views:?}"
    );
    for host in [0, 1] {
        assert!(views.minimum[host].1 < views.narrow[host].1, "{views:?}");
        assert!(views.compact[host].1 < views.desktop[host].1, "{views:?}");
    }
}

#[test]
fn a_blocked_move_leaves_the_next_visible_title_clear() {
    let views = crate::gui::harness::layouts("timeline-filtered-move", Seed::Campaign, |shell| {
        shell.update_app(|app| {
            let book = &mut app.timeline;
            book.events_mut().extend((0..100).map(|at| {
                let mut event = crate::timeline::fixture_event();
                event.title = format!("Stop {at:02}");
                if at == 1 {
                    event.kind = Kind::Travel;
                } else if at == 2 {
                    event.title = "The ruined mill".into();
                }
                event
            }));
            book.touch();
            book.save();
        });
        shell.click_through(&["Timeline", "Major events"]);
        let ids = ids(shell);
        shell.update(super::focus_list);
        shell.press("home space");
        let title = |shell: &mut Shell| {
            shell.expect_text(Query::under(
                format!("timeline-row-{}", ids[2]),
                "The ruined mill",
            ))
        };
        let before = title(shell);
        shell.press("alt-down");
        let hint = shell.expect_text("The next event is hidden. Clear the filters first.".into());
        let active = shell.expect_unclipped("Keyboard row");
        shell.capture_layout("timeline-filtered-move");
        assert_eq!(title(shell), before, "the list stayed in place");
        assert!(hint.left() > before.right(), "{hint:?} over {before:?}");
        assert!(hint.left() >= active.center().x && hint.right() <= active.right());
        (active.size.width, shell.whole_rows("timeline-row-t-"))
    });
    assert!(views.narrow.0 < views.desktop.0);
    assert!(views.compact.1 < views.desktop.1 && views.desktop.1 < views.tall.1);
}

fn long_timeline(name: &str, count: usize) -> (Shell, Vec<String>) {
    let mut shell = Shell::with_size(name, Seed::Campaign, size(px(1200.), px(640.)));
    shell.update_app(|app| {
        let book = &mut app.timeline;
        book.events_mut().extend((0..count).map(|at| {
            let mut event = crate::timeline::fixture_event();
            event.title = format!("Stop {at:02}");
            event
        }));
        book.touch();
    });
    shell.click("Timeline");
    let ids = ids(&mut shell);
    (shell, ids)
}

fn hover_gap(shell: &mut Shell, id: &str) -> gpui::Point<gpui::Pixels> {
    let above = shell.expect_unclipped(&row(id));
    let point = gpui::point(above.left() - px(4.), above.bottom());
    shell.pointer_batch(vec![pointer::hover(point)]);
    shell.settle();
    let plus = shell.expect_unclipped("id:timeline-insert");
    assert!(
        plus.contains(&point) && plus.right() <= above.left(),
        "{plus:?} {above:?}"
    );
    point
}

#[test]
fn insert_after_the_same_event_by_mouse_menu_or_key() {
    for (way, filtered) in [
        ("spine", false),
        ("menu", false),
        ("key", false),
        ("filtered-key", true),
        ("missing-session", false),
    ] {
        let mut shell = Shell::new(&format!("timeline-insert-{way}"), Seed::Campaign);
        new_session_on_page(&mut shell, "Harbor");
        let harbor = shell.selected_session();
        new_session(&mut shell, "Watch");
        let watch = shell.selected_session();
        new_session(&mut shell, "Gate");
        let playing = shell.selected_session();
        shell.click("Play session");
        shell.update_app(|app| {
            for kind in [
                Kind::Day,
                Kind::Encounter,
                Kind::Travel,
                Kind::Day,
                Kind::Encounter,
            ] {
                let id = app.timeline.add(kind, harbor);
                if kind == Kind::Encounter {
                    app.timeline.edit_event(&id, |e| {
                        e.record_play(watch, 1);
                    });
                }
            }
            if way == "missing-session" {
                let fight = app.timeline.events()[1].id.clone();
                app.timeline
                    .edit_event(&fight, |e| e.session = Some(Uuid::from_u128(72)));
            }
            app.timeline.save();
        });
        shell.click_through(&["id:nav-Timeline", ADD_TO, "No session", "Fights"]);
        if filtered {
            shell.type_in("Show one session", "Watch");
            shell.press("enter");
            shell.expect_contains("Add to Session 2");
        }
        let original = ids(&mut shell);
        let anchor = &original[1];
        shell.click(&row(anchor));
        match way {
            "spine" => {
                let at = hover_gap(&mut shell, anchor);
                shell.click_at(at);
            }
            "menu" => {
                shell.right_click(&row(anchor));
                shell.expect_contains("Ctrl+Enter");
                shell.click("Add event after…");
            }
            _ => shell.press("ctrl-enter"),
        }
        shell.expect_unclipped(Query::menu("Travel"));
        let (caption, destination) = match (way, filtered) {
            ("missing-session", _) => ("Add to No session", None),
            (_, true) => ("Add to Session 2", watch),
            _ => ("Add to Session 1", harbor),
        };
        shell.expect_text(Query::child("timeline-kinds", "layer", caption));
        shell.press("end up enter");
        let new = selected(&mut shell).unwrap();
        let order = ids(&mut shell);
        assert_eq!(
            (&order[1], &order[2], &order[3]),
            (anchor, &new, &original[2]),
            "{way}"
        );
        assert_eq!(rows(&mut shell), [1, 2, 5]);
        shell.expect_contains("1 outside filters");
        shell.expect_unclipped(&row(&new));
        if way == "spine" {
            shell.capture("timeline-insert__filtered__1200x800");
        }
        shell.type_text("X");
        shell.press("enter ctrl-z");
        assert_eq!(ids(&mut shell), original, "the title goes with the event");
        shell.press("ctrl-shift-z");
        shell.press("ctrl-s");
        let saved = on_disk(&file(&mut shell), &new);
        assert_eq!(
            (saved.kind, saved.session, saved.title.as_str()),
            (Kind::Travel, destination, "X")
        );
        assert_eq!(current_session(&mut shell), playing);
        shell.click(&row(anchor));
        shell.press("ctrl-enter end up enter");
        assert_eq!(ids(&mut shell).len(), order.len() + 1);
        shell.press("enter");
        match way {
            "menu" => shell.click(&row(&original[4])),
            "spine" => {
                shell.click(&row(anchor));
                shell.press("down");
                let inserted = ids(&mut shell)[2].clone();
                expect_active(&mut shell, &inserted);
            }
            "key" | "filtered-key" => shell.press("escape"),
            _ => {}
        }
        shell.press("ctrl-z");
        assert_eq!(ids(&mut shell), order);
        assert!(list_focused(&mut shell));
        if way == "menu" {
            expect_active(&mut shell, &original[4]);
            assert_eq!(selected(&mut shell), Some(original[4].clone()));
        } else {
            expect_active(&mut shell, &new);
            shell.press("enter");
            assert_eq!(selected(&mut shell), Some(new));
        }
        if filtered {
            shell.click_through(&["Show one session", "All sessions"]);
        }
        shell.click("Days");
        assert_eq!(rows(&mut shell), [0, 4]);
        assert!(!shell.has_text(|text| text.contains("outside filters")));
        if destination.is_none() {
            shell.click_through(&["All", "Show one session", "No session"]);
            assert_eq!(rows(&mut shell), [2]);
        }
    }
}

#[test]
fn moving_and_adding_follow_the_event_on_disk() {
    let (mut shell, original) = long_timeline("timeline-drag", 60);
    shell.press("ctrl-s");
    let endpoints = |shell: &mut Shell| {
        let from = shell.expect_unclipped(&row(&original[56])).center();
        let above = shell.expect_unclipped(&row(&original[54]));
        (from, gpui::point(from.x, above.bottom() - px(1.)))
    };
    let (from, to) = endpoints(&mut shell);
    shell.mouse(MouseInput::Down, from, Default::default());
    for distance in [4., 5.] {
        let at = gpui::point(from.x, from.y - px(distance));
        shell.mouse(MouseInput::Move, at, Default::default());
        assert_eq!(shell.bounds("Insertion line").is_some(), distance == 5.);
    }
    shell.press("escape");
    shell.release(from);
    let clear = |shell: &mut Shell| {
        shell.update_and_notify(|root| root.app.timeline.acts.clear());
        assert!(!shell.has_text(|w| w.contains("Nothing moved.") || w.contains("Move cancelled.")));
    };
    for escape in ["escape", "shift-escape", "ctrl-escape"] {
        clear(&mut shell);
        shell.hold_and_move(from, to);
        shell.expect_target("Insertion line", "the drag is active");
        shell.press(escape);
        shell.release(to);
        shell.expect_contains("Move cancelled.");
        assert_eq!(ids(&mut shell), original);
    }
    let path = file(&mut shell);
    let mut outside = events(&mut shell);
    for way in [
        "drag",
        "menu",
        "picker",
        "picker-redrawn",
        "insert",
        "insert-redrawn",
    ] {
        clear(&mut shell);
        let (from, to) = endpoints(&mut shell);
        match way {
            "drag" => {
                shell.hold_and_move(from, to);
                shell.expect_target("Insertion line", "the drag is active");
            }
            "menu" => shell.right_click(&row(&original[56])),
            "picker" | "picker-redrawn" => {
                shell.click(&row(&original[56]));
                shell.type_in("Place this event after", "Stop 54");
                shell.press("down");
            }
            _ => {
                shell.click(&row(&original[54]));
                shell.press("ctrl-enter");
            }
        }
        if way == "menu" {
            outside.swap(57, 58);
        } else {
            outside.swap(53, 55);
        }
        let text = if way.ends_with("redrawn") {
            sync_story(&mut shell, &outside)
        } else {
            let text = crate::timeline::formats::render(&outside, &Default::default());
            fs::write(&path, &text).unwrap();
            text
        };
        match way {
            "drag" => shell.release(to),
            "menu" => shell.click("Move down"),
            "picker" | "picker-redrawn" => shell.press("enter"),
            _ => shell.press("end enter"),
        }
        shell.expect_contains("The timeline changed. Nothing moved.");
        assert!(events(&mut shell) == outside, "{way}");
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
    }
    clear(&mut shell);
    shell.click("Search the timeline");
    let (from, _) = endpoints(&mut shell);
    let own = shell.expect_unclipped(&row(&original[56])).top() + px(1.);
    shell.hold_and_move(from, gpui::point(from.x, own));
    shell.release(gpui::point(from.x, own));
    // The drop moves nothing, and the row takes the keyboard from the field.
    assert!(list_focused(&mut shell));
    shell.press("down");
    let next = ids(&mut shell)[57].clone();
    expect_active(&mut shell, &next);
    shell.click(&row(&original[52]));
    let (from, to) = endpoints(&mut shell);
    edit(&mut shell, &original[5], |e| e.notes = "Saved.".into());
    shell.hold_and_move(from, to);
    shell.expect_target("Insertion line", "the drag is active");
    shell.advance_clock(Duration::from_secs(3));
    shell.settle();
    assert_eq!(on_disk(&path, &original[5]).notes, "Saved.");
    shell.settle(); // The new list now has measured rows.
    shell.expect_target("Insertion line", "the drag is active");
    shell.release(to);
    assert_eq!(ids(&mut shell)[55], original[56]);
    assert_eq!(selected(&mut shell).as_ref(), Some(&original[56]));
    assert!(list_focused(&mut shell));
    assert_eq!(
        shell.read(|root| root.pages.timeline.list.active(60)),
        Some(55)
    );
    shell.expect_unclipped(&row(&original[56]));
    edit(&mut shell, &original[52], |e| e.notes = "Kept.".into());
    shell.click("Undo move Stop 56");
    assert_eq!(
        ids(&mut shell),
        outside.iter().map(|e| e.id.clone()).collect::<Vec<_>>()
    );
    shell.press("ctrl-s");
    assert_eq!(on_disk(&path, &original[52]).notes, "Kept.");

    let anchor = &original[56];
    for remove in [false, true] {
        shell.click(&row(anchor));
        let top = shell.expect_unclipped(&row(&original[52])).top();
        shell.press("ctrl-enter");
        let mut outside = events(&mut shell);
        let pos = outside.iter().position(|e| e.id == *anchor).unwrap();
        let mut event = outside.remove(pos);
        if !remove {
            event.title = "New name".into();
            let next = outside.remove(pos);
            outside.insert(54, event);
            outside.insert(55, next);
        }
        let text = crate::timeline::formats::render(&outside, &Default::default());
        fs::write(&path, &text).unwrap();
        shell.press("end enter");
        shell.press("ctrl-s");
        if remove {
            shell.expect_contains("That event is no longer in the timeline.");
            assert_eq!(fs::read_to_string(&path).unwrap(), text);
        } else {
            let new = selected(&mut shell).unwrap();
            assert!(!original.contains(&new));
            let mut order: Vec<_> = outside.iter().map(|e| e.id.clone()).collect();
            order.insert(55, new);
            assert_eq!(ids(&mut shell), order);
            let saved = crate::timeline::parse(&fs::read_to_string(&path).unwrap()).unwrap();
            assert_eq!(saved[54].title, "New name");
            assert_eq!(saved.into_iter().map(|e| e.id).collect::<Vec<_>>(), order);
            assert_eq!(shell.expect_unclipped(&row(&original[52])).top(), top);
        }
    }

    // Both gaps beside the event mean "leave it here". Keep the last real move and its Undo.
    let (mut shell, original) = long_timeline("timeline-same-gaps", 5);
    edit(&mut shell, &original[3], |event| event.kind = Kind::Travel);
    shell.update_app(|app| app.timeline.save());
    shell.click(&row(&original[1]));
    // The mark in the row, the mark in the details and the word beside it.
    let marks = |shell: &mut Shell| {
        let row = format!("{}-unsaved", row(&original[1]));
        let marks = [row, format!("id:timeline-event-{}-unsaved", original[1])];
        let marks = marks.map(|mark| shell.bounds(&mark).is_some());
        (
            marks,
            ["Saving", "Saved"].map(|word| shell.shows_text(word)),
        )
    };
    assert_eq!(marks(&mut shell), ([false; 2], [false, true]));
    shell.press("alt-down");
    assert_eq!(marks(&mut shell), ([true; 2], [true, false]));
    // The mark of a move is no reason to keep the event open: it has no words that can be lost.
    shell.press("down");
    shell.wait(Duration::from_millis(150));
    assert_eq!(selected(&mut shell).as_ref(), Some(&original[3]));
    shell.click(&row(&original[1]));
    let mut moved = original.clone();
    moved.swap(1, 2);
    let results = |shell: &mut Shell| {
        shell.read_app(|app| {
            app.timeline
                .acts
                .newest_first()
                .map(|act| act.id)
                .collect::<Vec<_>>()
        })
    };
    let previous = results(&mut shell);
    assert_eq!(previous.len(), 1);
    for (at, action) in [
        (2, "above"),
        (2, "below"),
        (2, "picker"),
        (0, "above"),
        (0, "alt-up"),
        (4, "alt-down"),
        (2, "filtered-down"),
        (4, "alt-up"),
        (4, "picker"),
        (2, "below"),
    ] {
        let name = row(&moved[at]);
        match action {
            "above" | "below" => {
                let bounds = shell.expect_unclipped(&name);
                let y = if action == "above" {
                    bounds.top() + px(1.)
                } else {
                    bounds.bottom() - px(1.)
                };
                let to = gpui::point(bounds.center().x, y);
                shell.hold_and_move(bounds.center(), to);
                shell.expect_target("Insertion line", "the drag is active");
                shell.release(to);
            }
            "picker" => {
                shell.click_through(&[&name, "Place this event after"]);
                shell.expect_unclipped("Find an event");
                shell.press("enter");
                shell.expect_no_target("Find an event", "Enter closes the picker");
            }
            "filtered-down" => {
                shell.click("Major events");
                assert_eq!(rows(&mut shell), [0, 1, 2, 4]);
                shell.click(&name);
                shell.press("alt-down");
            }
            key => {
                shell.click(&name);
                shell.press(key);
                if at == 0 {
                    shell.expect_words("Already first.");
                    let hint = shell.expect_text("Already first.".into());
                    let title = shell.expect_text("Stop 02".into());
                    let row = shell.expect_unclipped("Keyboard row");
                    assert!(hint.left() > title.right(), "{hint:?} over {title:?}");
                    assert!(hint.left() > row.center().x && hint.right() <= row.right());
                    shell.capture_step("timeline-move__already-first");
                    // A key clears the reason, and so does a press in another place.
                    shell.click("Title");
                    shell.expect_focus("Title");
                    shell.press("escape");
                    shell.expect_unclipped("Keyboard row");
                    assert!(!shell.shows_text("Already first."), "an old reason");
                }
            }
        }
        assert_eq!(ids(&mut shell), moved, "{action} on row {at}");
        assert_eq!(results(&mut shell), previous, "{action} on row {at}");
        shell.expect_contains("Moved “Stop 01” down.");
        shell.expect_unclipped("Undo move Stop 01");
    }
    shell.click("Undo move Stop 01");
    assert_eq!(ids(&mut shell), original);
    shell.press("ctrl-shift-z");
    assert_eq!(ids(&mut shell), moved, "Redo the move after a named Undo");
    shell.press("ctrl-z");
    assert_eq!(ids(&mut shell), original);

    // Dropping a search result gives the keyboard to its new row.
    shell.click("All");
    shell.type_in("Search the timeline", "Stop");
    let from = shell.expect_unclipped(&row(&original[2])).center();
    let above = shell.expect_unclipped(&row(&original[0]));
    shell.drag(from, gpui::point(from.x, above.bottom() - px(1.)));
    assert_eq!(ids(&mut shell), moved);
    assert!(list_focused(&mut shell), "the drag returned to the matches");
    shell.press("f12"); // A key makes the focus ring visible after a drag.
    expect_active(&mut shell, &original[2]);
    shell.press("alt-down");
    assert_eq!(ids(&mut shell), original);
    expect_active(&mut shell, &original[2]);
}

/// The rows above the view are new, and each third one is higher than the others. Each frame counts,
/// so nothing settles between an input and its check.
#[test]
fn the_gap_stays_at_the_pointer_while_the_rows_move() {
    use crate::gui::kit::probe;
    let frame = Duration::from_millis(16);
    let (mut shell, original) = long_timeline("timeline-spine", 90);
    shell.update_and_notify(|root| {
        let book = &mut root.app.timeline;
        for event in book.events_mut().iter_mut().step_by(3) {
            event.notes = "The keeper lights no lantern tonight.".into();
        }
        book.touch();
    });
    let list = shell.expect_unclipped("Events");
    let shown = || -> Vec<_> {
        let rows = original.iter().map(|id| probe::find(&row(id)));
        rows.enumerate()
            .filter_map(|(n, at)| Some((n, at?)))
            .collect()
    };
    // The distance that one turn of the wheel moves the rows.
    let turn = |shell: &mut Shell, position, by| {
        let before = shown();
        let delta = gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(by)));
        shell.input_frame(gpui::PlatformInput::Scroll(gpui::ScrollEvent {
            position,
            delta,
            ..Default::default()
        }));
        let after = shown();
        before.iter().find_map(|(n, was)| {
            let (_, now) = after.iter().find(|(m, _)| m == n)?;
            Some(now.top() - was.top())
        })
    };
    let at_pointer = |at: gpui::Point<gpui::Pixels>, when: &str| {
        let line = probe::find("Insertion line").map(|line| line.top());
        let line = line.unwrap_or_else(|| panic!("no line {when}"));
        let (_, row) = shown()
            .into_iter()
            .find(|(_, row)| at.y <= row.bottom() + px(2.))
            .unwrap();
        let near = (line - row.top()).abs().min((line - row.bottom()).abs());
        assert!(near <= px(3.), "{when}: {line:?} at {row:?}");
        probe::find("id:timeline-insert").unwrap_or_else(|| panic!("no plus {when}"))
    };
    let beside = gpui::point(list.left() + px(300.), list.top() + px(200.));
    let width = || probe::find("Insertion line").map(|line| line.size.width);
    for (y, by) in [30., 120.]
        .into_iter()
        .flat_map(|y| [12., 60., -60., 60., 60., -12., 300., -300.].map(|by| (y, by)))
    {
        let at = gpui::point(list.left() + px(10.), list.top() + px(y));
        shell.input_frame(pointer::hover(at));
        shell.display_frame(frame);
        let was = width();
        turn(&mut shell, at, by);
        let now = width();
        shell.display_frame(frame);
        let next = width();
        // Near the top a gap can be too high for the plus, and a jump shows rows that no frame knew.
        let jump = by.abs() > 100.;
        assert!(
            jump || was.is_none() || now == was || now == next,
            "a turn of {by} at {y}: the line was {was:?}, then {now:?}, then {next:?} wide"
        );
        shell.update_and_notify(|_| ());
        shell.settle();
        assert_eq!(next, width(), "one frame after a turn of {by} at {y}");
    }
    let step = turn(&mut shell, beside, 12.).unwrap();
    let spine = gpui::point(list.left() + px(10.), list.top() + px(200.));
    shell.input_frame(pointer::hover(spine));
    let mut on_plus = 0;
    for turns in 0..12 {
        let plus = at_pointer(spine, "before a turn");
        on_plus += usize::from(plus.contains(&spine));
        let moved = turn(&mut shell, spine, 12.);
        assert_eq!(moved, Some(step), "turn {turns}, the plus at {plus:?}");
        at_pointer(spine, "in the frame of the turn");
    }
    assert!(on_plus > 0, "the wheel turned on the plus");
    let plus = at_pointer(spine, "after the turns").center();
    // The plus still keeps the rest of the mouse from the row under it.
    shell.hint_at(plus, "Add event after…");
    shell.hold_and_move(plus, beside);
    shell.expect_no_target("Insertion line", "a pull on the plus moves no event");
    shell.release(beside);
    assert_eq!(ids(&mut shell), original);
    shell.pointer_batch(vec![pointer::hover(plus)]);
    shell.settle();
    shell.click_at(plus);
    shell.expect_unclipped(Query::menu("Major event"));
    assert!(
        selected(&mut shell).is_none(),
        "the press stays on the plus"
    );
    shell.press("escape");
    // A drag at the edge scrolls up to more new rows.
    let edge = gpui::point(beside.x, list.top() + px(12.));
    let from = shown()[4].1.center();
    shell.hold_and_move(from, beside);
    let part = MouseInput::Move.event(edge, Default::default(), gpui::MouseButton::Left);
    shell.input_frame(part);
    let top = shown()[0].0;
    for nth in 0..90 {
        shell.display_frame(frame);
        assert!(
            probe::find("Insertion line").is_some(),
            "frame {nth} of the drag"
        );
    }
    assert!(shown()[0].0 + 5 < top, "the drag scrolled");
    shell.press("escape");
    shell.release(edge);
    assert_eq!(ids(&mut shell), original);
}

/// The warning of a length has its own line. It comes and goes when the DM leaves the field.
#[test]
fn the_rows_stay_in_place_while_the_dm_types_a_length() {
    let (mut shell, ids) = long_timeline("timeline-typed-length", 4);
    edit(&mut shell, &ids[1], |event| event.kind = Kind::Travel);
    shell.click(&row(&ids[1]));
    let next = |shell: &mut Shell| shell.expect_unclipped(&row(&ids[2])).top();
    let warns = |shell: &mut Shell| shell.has_text(|text| text.contains("Not counted"));
    let types = |shell: &mut Shell, words: &str| {
        let (top, warned) = (next(shell), warns(shell));
        shell.click("How long");
        shell.press("ctrl-a");
        for (at, letter) in words.char_indices() {
            shell.type_text(&letter.to_string());
            let typed = &words[..=at];
            assert_eq!(next(shell), top, "the next row after {typed:?}");
            assert!(warned || !warns(shell), "a warning after {typed:?}");
        }
    };
    let top = next(&mut shell);
    types(&mut shell, "3 miles");
    shell.expect_contains("Try 3h or 2 days.");
    shell.press("enter");
    assert!(warns(&mut shell), "the DM left the field");
    let low = next(&mut shell);
    assert!(low > top, "the warning has its own line");
    types(&mut shell, "3 hours");
    assert!(!warns(&mut shell), "the length counts");
    shell.press("enter");
    assert_eq!(next(&mut shell), top);
    // A press on another row closes the field.
    types(&mut shell, "soon");
    shell.click(&row(&ids[3]));
    assert!(warns(&mut shell), "the field is gone");
    assert_eq!(next(&mut shell), low);
    // The row has its line also while the DM writes in another field.
    shell.click(&row(&ids[1]));
    types(&mut shell, "3 hours");
    shell.press("enter");
    types(&mut shell, "soon");
    shell.click("Title");
    assert!(warns(&mut shell), "the keyboard is in another field");
    types(&mut shell, "3 hours");
    shell.press("enter");
    // With a note beside the list a press takes the keyboard from the field. The row below stays
    // under the pointer until the release.
    shell.resize(1920., 1080.);
    new_session_on_page(&mut shell, "The gate");
    shell.click("Timeline");
    if !shell.has_target("Note text") {
        shell.press("ctrl-j");
    }
    shell.expect_target("Note text", "the note stands beside the list");
    shell.click(&row(&ids[1]));
    types(&mut shell, "soon");
    let below = shell.expect_unclipped(&row(&ids[2]));
    let at = gpui::point(below.center().x, below.top() + px(6.));
    shell.hold_and_move(at, at);
    assert_eq!(next(&mut shell), below.top(), "the row under the press");
    shell.release(at);
    assert_eq!(selected(&mut shell).as_ref(), Some(&ids[2]), "the press");
    assert!(warns(&mut shell));
}

#[test]
fn opening_details_keeps_the_chosen_event_in_place_as_previews_wrap() {
    let (mut shell, ids) = long_timeline("timeline-wrap", 60);
    shell.resize(1920., 1080.);
    shell.update_and_notify(|root| {
        let book = &mut root.app.timeline;
        let notes = "[[Mara]] saw the watchmen gathering by the western wall. The watchmen waited under the willow trees while the merchants hurried down to the water with warm woollen blankets and wagons.";
        let events = book.events_mut();
        events[0].kind = Kind::Day;
        for event in &mut events[1..30] {
            event.notes = notes.into();
        }
        // A dated search keeps the Markdown link in the matching check.
        let check = notes.replace("[[Mara]]", "[Warden Mara](Mara.md)");
        for event in &mut events[30..] {
            event.kind = Kind::Travel;
            event.duration = "15 minutes".into();
            event.checks = vec![crate::timeline::Check::new(0, check.clone())];
        }
        book.touch();
        book.save();
    });
    for (way, search) in [("click", false), ("enter", true)] {
        if search {
            shell.type_in("Search the timeline", "day 1 warden");
        }
        shell.update(super::focus_list);
        shell.press("home");
        for _ in 0..25 {
            shell.press("down");
        }
        // The last whole row must move just enough to fit. The one above can stay put.
        let id = if search {
            &ids[55]
        } else {
            shell.press("up");
            &ids[24]
        };
        shell.settle();
        assert_eq!(selected(&mut shell), None);
        expect_active(&mut shell, id);
        let before = shell.expect_unclipped(&row(id));
        shell.capture_step(&format!("timeline-wrap__{way}-before"));
        if search {
            shell.press("enter");
        } else {
            shell.click_at(gpui::point(before.center().x, before.top() + px(8.)));
        }
        shell.settle();
        assert_eq!(selected(&mut shell).as_ref(), Some(id));
        shell.capture_step(&format!("timeline-wrap__{way}-after"));
        let after = shell.expect_unclipped(&row(id));
        assert!(
            after.size.height > before.size.height,
            "linked preview wraps"
        );
        let bottom = shell.read(|root| {
            let (_, list) = root.pages.timeline.column.as_ref().unwrap();
            list.viewport_bounds().bottom()
        });
        assert_eq!(before.top() + after.size.height > bottom, search, "{way}");
        assert_eq!(
            after.top(),
            before.top().min(bottom - after.size.height),
            "{way}"
        );
        shell.scroll(
            after.center(),
            gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(5000.))),
            Default::default(),
        );
        shell.settle();
        assert!(shell.bounds(&row(id)).is_none(), "free to scroll away");
        shell.click("Close details");
    }
}

/// The last row that shows whole gets a line for its time, and still shows whole.
#[test]
fn a_warning_keeps_the_last_row_whole() {
    let (mut shell, ids) = long_timeline("timeline-warning-edge", 40);
    let rows: Vec<_> = ids.iter().map(|id| row(id)).collect();
    let list = shell.expect_bounds("Events", "the list");
    let whole = |shell: &mut Shell, name: &str| {
        let at = shell.bounds(name);
        at.is_some_and(|at| at.top() >= list.top() && at.bottom() <= list.bottom())
    };
    let last = (0..rows.len()).rfind(|&at| whole(&mut shell, &rows[at]));
    let last = last.expect("a row in view");
    edit(&mut shell, &ids[last], |event| event.kind = Kind::Travel);
    shell.click(&rows[last]);
    shell.type_in("How long", "soon");
    shell.click("Title");
    shell.expect_contains("Not counted");
    assert!(whole(&mut shell, &rows[last]), "the row with its warning");
    shell.capture("timeline-warning-edge__1200x640");
    let before = shell.expect_unclipped(&rows[last]);
    shell.tab_to_active_row("Search the timeline");
    expect_active(&mut shell, &ids[last]);
    assert_eq!(shell.expect_unclipped(&rows[last]), before);
}

#[test]
fn a_long_timeline_opens_at_its_end_and_keeps_its_place() {
    let (mut shell, ids) = long_timeline("timeline-long", 60);
    shell.press("ctrl-s");
    shell.expect_unclipped(&row(&ids[59]));
    assert!(shell.bounds(&row(&ids[0])).is_none());
    shell.click(&row(&ids[57]));
    shell.press("up");
    shell.wait(Duration::from_millis(70));
    shell.press("up");
    shell.wait(Duration::from_millis(60));
    assert_eq!(selected(&mut shell).as_ref(), Some(&ids[57]));
    shell.wait(Duration::from_millis(60));
    assert_eq!(
        selected(&mut shell).as_ref(),
        Some(&ids[55]),
        "the reader follows the last arrow"
    );
    expect_active(&mut shell, &ids[55]);
    shell.press("down down enter");
    shell.expect_focus("Title");
    shell.press("enter");
    shell.press("up ctrl-,");
    shell.wait(Duration::from_millis(150));
    assert_eq!(
        selected(&mut shell).as_ref(),
        Some(&ids[57]),
        "the hidden page stays put"
    );
    shell.press("ctrl-alt-4");
    expect_active(&mut shell, &ids[57]);
    let form = shell.expect_bounds("Kind of event", "the open event");
    shell.type_in("Search the timeline", "Stop 1");
    assert!(shell.bounds(&row(&ids[57])).is_none());
    assert_eq!(shell.bounds("Kind of event"), Some(form));
    shell.press("escape");
    shell.expect_unclipped(&row(&ids[57]));
    shell.click("Title");
    shell.press("escape");
    assert!(list_focused(&mut shell), "Escape leaves the field");
    shell.press("escape");
    assert_eq!(selected(&mut shell), None, "then it closes the event");

    shell.click(&row(&ids[57]));
    shell.click("Place this event after");
    shell.type_text("stop 40");
    shell.press("down enter");
    let order = self::ids(&mut shell);
    assert_eq!(order[41], ids[57]);
    edit(&mut shell, &ids[10], |event| {
        event.notes = "The bell.".into()
    });
    shell.click("Undo move Stop 57");
    assert_eq!(self::ids(&mut shell), ids);
    assert_eq!(event(&mut shell, &ids[10]).notes, "The bell.");
    shell.capture("timeline-long__01-moved-back__1200x640");
    shell.update(super::close_details);
    show_row(&mut shell, 36);
    shell.click(&row(&ids[35]));
    shell.press("f12");
    expect_active(&mut shell, &ids[35]);
    shell.press("delete");
    expect_active(&mut shell, &ids[36]);
    shell.click("Undo delete Stop 35");
    assert_eq!(self::ids(&mut shell), ids);
    let list = shell.expect_unclipped(&row(&ids[35])).center();
    shell.click_at(list);
    shell.update(super::close_details);
    let up = gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(900.)));
    shell.scroll(list, up, gpui::Modifiers::default());
    assert!(shell.bounds(&row(&ids[35])).is_none());
    shell.press("ctrl-, ctrl-alt-4");
    expect_active(&mut shell, &ids[35]);
    shell.scroll(list, up, gpui::Modifiers::default());
    assert!(shell.bounds(&row(&ids[35])).is_none());
    let ring = shell.tab_to_active_row("Search the timeline");
    let active = shell.expect_unclipped(&row(&ids[35]));
    assert!(ring.contains(&active.center()), "the active row shows");

    shell.press("ctrl-s");
    let path = file(&mut shell);
    for filtered in [false, true] {
        shell.update(super::close_details);
        if filtered {
            shell.type_in("Search the timeline", "Stop");
        }
        show_row(&mut shell, 36);
        let mut outside = events(&mut shell);
        let next = outside[36].id.clone();
        shell.click(&row(&next));
        shell.update(super::close_details);
        assert_eq!(
            shell.read(|root| root.pages.timeline.last_list.as_ref().unwrap().1),
            35
        );
        if filtered {
            outside[35].title = "A different name".into();
        } else {
            outside.remove(35);
        }
        let text = crate::timeline::formats::render(&outside, &Default::default());
        fs::write(&path, text).unwrap();
        shell.advance_clock(Duration::from_secs(2));
        shell.settle();
        assert!(
            events(&mut shell) == outside,
            "Timeline read the outside edit"
        );
        shell.expect_unclipped(&row(&next));
        shell.press("enter");
        assert_eq!(selected(&mut shell), Some(next));
    }

    // A search is still active. Delete twice below the first visible row.
    let mut order = self::ids(&mut shell);
    show_row(&mut shell, 38);
    shell.click(&row(&order[39]));
    for _ in 0..2 {
        shell.press("delete");
        order.remove(39);
        assert_eq!(self::ids(&mut shell), order, "deleted the active match");
        assert!(list_focused(&mut shell), "the list kept the keyboard");
        expect_active(&mut shell, &order[39]);
    }

    // After the last match, continue from the previous one.
    shell.press("end delete");
    order.pop();
    assert_eq!(self::ids(&mut shell), order);
    expect_active(&mut shell, order.last().unwrap());

    // The menu belongs to the row under the pointer, even when the open
    // event is off screen. The next key still belongs to that row's neighbour.
    for query in ["Stop", ""] {
        let (mut menu, mut order) = long_timeline(&format!("timeline-menu-{query}"), 60);
        if !query.is_empty() {
            menu.type_in("Search the timeline", query);
        }
        show_row(&mut menu, 57);
        let open = order[57].clone();
        menu.click(&row(&open));
        let point = menu.expect_unclipped(&row(&open)).center();
        let top = gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(5000.)));
        menu.scroll(point, top, gpui::Modifiers::default());
        assert!(menu.bounds(&row(&open)).is_none());
        let place = menu.expect_unclipped(&row(&order[3])).top();
        menu.right_click(&row(&order[3]));
        menu.click("Delete event");
        order.remove(3);
        assert_eq!(self::ids(&mut menu), order);
        assert_eq!(selected(&mut menu).as_ref(), Some(&open));
        assert!(list_focused(&mut menu));
        menu.press("f12");
        expect_active(&mut menu, &order[3]);
        assert_eq!(menu.expect_unclipped(&row(&order[3])).top(), place);
        menu.press("delete");
        order.remove(3);
        assert_eq!(self::ids(&mut menu), order, "Delete after a row menu");
        expect_active(&mut menu, &order[3]);
    }

    // Taking the checked place leaves a hidden event out of the filtered list.
    let (mut shell, ids) = long_timeline("timeline-same-place", 60);
    shell.update_and_notify(|root| {
        let book = &mut root.app.timeline;
        for event in &mut book.events_mut()[..59] {
            event.kind = Kind::Day;
        }
        book.events_mut()[59].kind = Kind::Travel;
        book.touch();
        book.reveal = Some(book.events()[59].id.clone());
    });
    shell.click(&row(&ids[59]));
    shell.click("Days");
    show_row(&mut shell, 20);
    let days = rows(&mut shell);
    assert_eq!(days, (0..59).collect::<Vec<_>>());
    let place = shell.expect_unclipped(&row(&ids[20]));
    shell.click("Place this event after");
    shell.press("enter");
    assert_eq!(self::ids(&mut shell), ids);
    assert_eq!(rows(&mut shell), days);
    assert_eq!(shell.expect_unclipped(&row(&ids[20])), place);
}

#[test]
fn a_key_in_a_long_list_costs_the_rows_on_screen() {
    let visits = |count: usize| {
        let (mut shell, _) = long_timeline(&format!("timeline-keys-{count}"), count);
        shell.update(super::focus_list);
        shell.press("down");
        crate::gui::kit::key_list::take_visits();
        shell.press("down pagedown end up home");
        let visits = crate::gui::kit::key_list::take_visits();
        let width = |shell: &mut Shell| {
            shell.read(|root| {
                let (_, list) = root.pages.timeline.column.as_ref().unwrap();
                let view = list.viewport_bounds().size;
                let total = list.max_offset_for_scrollbar().y + view.height;
                assert!(
                    total >= crate::gui::theme::MIN_TARGET * count as f32,
                    "the bar covers the unseen rows"
                );
                view.width
            })
        };
        let wide = width(&mut shell);
        shell.wait(Duration::from_millis(150));
        assert_eq!(selected(&mut shell), None, "the list is alone");
        shell.press("enter");
        assert!(width(&mut shell) < wide);

        // The first key uses the index made when the Timeline opened.
        use splat_content::matching::DOCUMENTS_TOKENISED;
        DOCUMENTS_TOKENISED.set(0);
        shell.replace_in("Search the timeline", "s");
        let indexed = DOCUMENTS_TOKENISED.get();
        assert_eq!(rows(&mut shell).len(), count, "each title contains Stop");
        assert_eq!(
            indexed, 0,
            "the first letter indexed events on the window thread"
        );
        visits
    };
    let few = visits(5_000);
    assert!(few > 0);
    assert_eq!(few, visits(30_000));
}

#[test]
fn an_open_fight_links_to_its_run_and_a_crash_makes_no_second_event() {
    const NAME: &str = "timeline-open-fight";
    let mut shell = Shell::new(NAME, Seed::Campaign);
    crate::gui::pages::run::tests_open::open_saved(&mut shell, crate::fixtures::RUN);
    shell.update(|root, _, cx| root.show_page(crate::Page::Timeline, cx));
    let run = shell.read_run(|run| run.id());
    let of_run = |shell: &mut Shell| {
        let events = events(shell);
        let mut fights = events.into_iter().filter(|event| event.run == Some(run));
        let fight = fights.next().unwrap();
        assert!(fights.next().is_none(), "one event for the open fight");
        fight
    };
    let fight = of_run(&mut shell).id;
    shell.click(&row(&fight));
    shell.expect_no_target("Kind of event", "the run gives the kind");
    let entry = shell.read_run(|run| run.state().log.last().unwrap().clone());
    shell.click(&row(&fight));
    shell.press("tab enter");
    assert_eq!(shell.page(), crate::Page::Run);
    shell.expect_unclipped("Copy log");
    shell.show_page(crate::Page::Timeline);
    shell.press("ctrl-k");
    shell.click("Open the log");
    assert_eq!(shell.page(), crate::Page::Run);
    shell.expect_unclipped("Copy log");

    let path = file(&mut shell);
    shell.update(|root, _, _| {
        fs::create_dir(&path).unwrap();
        let book = &mut root.app.timeline;
        book.edit_event(&fight, |event| event.notes = "The ogre fled.".into());
        book.save();
        fs::remove_dir(&path).unwrap();
        assert!(book.not_saved());
        root.checkpoint();
    });
    let mut shell = shell.restart(NAME, crate::gui::harness::Exit::Crash);
    let restored = of_run(&mut shell);
    assert_eq!((&restored.id, &*restored.notes), (&fight, "The ogre fled."));
    shell.show_page(crate::Page::Run);
    shell.click_through(&["Fight menu", "Pause fight"]);
    shell.show_page(crate::Page::Timeline);
    open(&mut shell, &fight);
    shell.click("Open the log");
    shell.expect_words(&entry);
    assert!(!shell.read_app(|app| app.encounters.has_run()));

    shell.show_page(crate::Page::Timeline);
    shell.click(&row(&fight));
    shell.press("delete");
    assert!(!ids(&mut shell).contains(&fight));
    let day = shell.add_day_to_undo();
    let words = shell.read_app(|app| app.timeline.acts.of(&day).unwrap().words.clone());
    shell.press("ctrl-z ctrl-z ctrl-s");
    assert_eq!(of_run(&mut shell).notes, "The ogre fled.");
    crate::gui::pages::run::tests_open::open_saved(&mut shell, crate::fixtures::RUN);
    shell.show_page(crate::Page::Timeline);
    shell.press("ctrl-shift-z");
    shell.expect_contains("This fight is open. Close it first.");
    assert_eq!(of_run(&mut shell).notes, "The ogre fled.");
    assert_eq!(on_disk(&path, &fight).notes, "The ogre fled.");
    shell.day_after_refusal("redo", &day, &words);
}

#[test]
fn the_result_opens_the_ended_fights_log() {
    let views = crate::gui::harness::layouts("timeline-log", Seed::History, |shell| {
        crate::gui::pages::encounters::tests::ready(shell);
        shell.show_page(crate::Page::Timeline);
        let fight = events(shell)
            .into_iter()
            .find(|event| event.run.is_some())
            .unwrap();
        let other = shell.update_app(|app| {
            let runs = app.encounters.saved_runs();
            let old = runs
                .iter()
                .find(|run| run.encounter == "Old Mill Raid")
                .unwrap();
            let id = app.timeline.add(Kind::Encounter, None);
            app.timeline.edit_event(&id, |event| {
                event.title = old.encounter.clone();
                event.run = old.id;
            });
            id
        });
        shell.click(&row(&fight.id));
        let log = shell.expect_unclipped("Open the log");
        let rest = shell.expect_unclipped("Add long rest after fight");
        assert!(log.bottom() <= rest.top());
        let width = shell.expect_unclipped("Title").size.width;
        shell.capture_step("timeline-log__result");
        // The save becomes unreadable between listing and opening the log.
        let ink = crate::gui::theme::colors().result;
        let refresh = |shell: &mut Shell| {
            shell.update_app(|app| app.check_files());
            shell.settle();
        };
        let run = fight.run.unwrap();
        let path = shell.read_app(|app| {
            app.encounters
                .saved_files()
                .unique(run)
                .unwrap()
                .path
                .clone()
        });
        let name = path.file_name().unwrap().to_string_lossy();
        let saved = fs::read(&path).unwrap();
        let permissions = fs::metadata(&path).unwrap().permissions();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        shell.click("Open the log");
        let why =
            format!("no permission to read {name}. Give your user account permission to read it.");
        shell.capture_message("timeline-log__permission", ink.error, |line| {
            line.contains(&why)
        });
        shell.click("Close the log");
        fs::set_permissions(&path, permissions).unwrap();
        fs::write(&path, [saved.as_slice(), b" "].concat()).unwrap();
        refresh(shell);
        fs::write(&path, &saved).unwrap();
        shell.click("Open the log");
        shell.capture_message("timeline-log__changed", ink.warning, |line| {
            line.contains("changed. Press F5 to reload the saved fights.")
        });
        shell.click("Close the log");
        refresh(shell);
        fs::write(&path, b"{").unwrap();
        shell.click("Open the log");
        let why = format!("{name}: Invalid saved run");
        shell.capture_message("timeline-log__invalid", ink.error, |line| {
            line.contains(&why)
                && line.contains("Fix the file, then press F5 to reload the saved fights.")
        });
        shell.click("Close the log");
        // Neither an unreadable file nor two files with this ID identify one log.
        let history = |shell: &mut Shell| {
            refresh(shell);
            shell.expect_words(&format!("Result: {}", fight.result));
            shell.expect_no_target("Open the log", "no unique save");
            shell.expect_no_target("Close the log", "no unique save");
        };
        history(shell);
        fs::write(&path, saved).unwrap();
        let twin = path.with_file_name("Twin.json");
        fs::copy(&path, &twin).unwrap();
        history(shell);
        fs::remove_file(twin).unwrap();
        refresh(shell);
        shell.click("Open the log");
        shell.expect_words("Ended in round 1. Outcome: Party won.");
        shell.capture_step("timeline-log__entries");
        shell.scroll_into_view(NOTES);
        let height = shell.expect_bounds(NOTES, "the notes").size.height;
        shell.update(super::close_details);
        shell.click(&row(&other));
        shell.click("Open the log");
        shell.expect_words("Ended in round 1. Outcome: Party fled.");
        assert!(!shell.shows_text("Ended in round 1. Outcome: Party won."));
        (width, height)
    });
    assert!(views.narrow.0 < views.desktop.0);
    assert!(views.compact.1 < views.full_4k.1);
}

#[test]
fn a_journey_crosses_a_day_mark_and_points_to_the_next_one() {
    let views = crate::gui::harness::layouts("timeline-marks", Seed::Campaign, |shell| {
        crate::gui::pages::trackers::tests::race_in_play(shell);
        let note = fs::read_to_string(shell.campaign().path.join("Tournament.md")).unwrap();
        let marks = "> day_marks:
>   start: {name: Departure, at: 1, say: Go.}
>   market: {name: Night market, at: 3, say: Market.}
>   oath: {name: Tribute, at: 9, say: Oath.}
> trackers:";
        let rules = note
            .replace("name: Seals", "name: Tribute")
            .replace("> trackers:", marks);
        shell.outside_change_of("Tournament.md", rules.as_bytes(), |root| {
            root.app.trackers.rules.day_marks.len() == 3
        });
        shell.update_and_notify(|root| {
            let book = &mut root.app.timeline;
            for _ in 0..75 {
                book.add(Kind::Travel, None);
            }
            book.add(Kind::Day, None);
            let road = book.add(Kind::Travel, None);
            book.edit_event(&road, |e| e.duration = "4 days".into());
            book.add(Kind::Day, None);
            book.save();
        });
        shell.show_page(crate::Page::Timeline);
        let due = "Due: Night market, Day 3";
        let upcoming = "Coming up: Tribute, Day 9";
        let events = ids(shell);
        let heading = shell.expect_unclipped(&row(&events[75]));
        let start = shell.expect_unclipped("Due: Departure, Day 1");
        assert!(heading.top() < start.top() && start.bottom() <= heading.bottom());
        let road = shell.expect_unclipped(&row(&events[76]));
        let mark = shell.expect_unclipped(due);
        assert!(road.top() <= mark.top() && road.bottom() >= mark.bottom());
        shell.capture_step("timeline-marks__crossing");
        let rows = shell.whole_rows("timeline-row-t-");
        if shell.size().width == px(1200.) {
            shell.click_through(&[due, "Done: Night market, Day 3"]);
            shell.press("escape");
            shell.expect_no_target(due, "the market is done");
            shell.click(upcoming);
            let note = splat::character::stable_id("Tournament.md");
            shell.expect_focus(&format!("id:trackers-history-{note}-oath"));
            shell.expect_words("Next on Day 9");
        }
        (road.size.width, rows)
    });
    assert!(views.narrow.0 < views.desktop.0 && views.tall.0 < views.full_4k.0);
    assert!(views.compact.1 < views.desktop.1 && views.desktop.1 < views.tall.1);
}

/// Beside a panel the acts stand on one line, so the story starts high. The filters end with the
/// list that they filter.
#[test]
fn the_head_of_the_timeline_leaves_room_for_the_story() {
    let views = crate::gui::harness::layouts("timeline-head", Seed::Campaign, |shell| {
        shell.update_app(crate::gui::pages::sessions::tests::play_new_session);
        shell.update_and_notify(|root| {
            let book = &mut root.app.timeline;
            for day in 0..40 {
                let kind = if day % 5 == 0 {
                    Kind::Day
                } else {
                    Kind::Travel
                };
                book.add(kind, None);
            }
            book.save();
        });
        shell.show_page(crate::Page::Timeline);
        // The buttons after `Start Day 9` stand still when it is `Start Day 10`.
        let next = |shell: &mut Shell| match shell.bounds("Add Major event") {
            Some(next) => next,
            None => shell.expect_unclipped("Add event"),
        };
        let before = next(shell);
        shell.click("Start Day 9");
        shell.expect_unclipped("Start Day 10");
        shell.update(super::close_details);
        assert_eq!(next(shell), before);
        // The list has the lane of its scroll bar.
        let one_edge = |shell: &mut Shell, splitter: Option<&str>| {
            let parts = ["Events", "Show one session"];
            let [list, filter] = parts.map(|part| shell.expect_unclipped(part).right());
            // Each one is measured inside its own border.
            let edges = [list + FOCUS_WIDTH, filter + HAIRLINE_WIDTH];
            assert_eq!(edges[0], edges[1], "one right edge");
            shell.expect_page_edge(edges[0], splitter);
        };
        let above_result = |shell: &mut Shell| {
            shell.settle();
            let events = ids(shell);
            assert!(events.len() >= 3);
            let bar = shell.expect_unclipped("Window results");
            for id in events.iter().rev().take(3) {
                let line = shell.expect_unclipped(&row(id));
                assert!(line.bottom() <= bar.top(), "{line:?} behind {bar:?}");
            }
        };
        above_result(shell);
        shell.capture_step("timeline-head__alone");
        above_result(shell);
        one_edge(shell, None);
        shell.press("ctrl-k");
        assert!(shell.lookup_open());
        above_result(shell);
        shell.capture_step("timeline-head__lookup");
        above_result(shell);
        let search = shell.expect_unclipped("Search the timeline");
        // The tabs are a menu only where they do not fit.
        let menu = shell.bounds("id:timeline-filter-list-button");
        assert_eq!(menu.is_some(), shell.size().width < px(1920.));
        let tabs = menu.unwrap_or_else(|| shell.expect_unclipped("Major events"));
        assert!(search.left() > tabs.right(), "one line");
        assert_eq!(search.center().y, tabs.center().y, "one line");
        one_edge(shell, Some("Resize Lookup column"));
        let day = format!("id:timeline-add-{}", Kind::Day.word());
        let day = shell.expect_unclipped(&day);
        assert_eq!(next(shell).top(), day.top(), "one line");
        let to = shell.expect_unclipped(ADD_TO);
        assert!(to.right() <= day.left(), "beside {ADD_TO}");
        if shell.size().width == px(1200.) {
            shell.click("Add event");
            shell.capture_step("timeline-head__kinds");
            let before = ids(shell).len();
            shell.click(Query::menu("Major event"));
            assert_eq!(ids(shell).len(), before + 1);
            shell.press("ctrl-z");
        }
        shell.whole_rows("timeline-row-t-")
    });
    assert!(views.minimum < views.narrow && views.compact < views.desktop);
    assert!(views.desktop < views.tall);
}

#[test]
fn a_rest_after_a_fight_counts_for_its_session() {
    let mut shell = Shell::new("timeline-linked", Seed::Plain);
    shell.click("Timeline");
    let events = events(&mut shell);
    let mut fights = events.iter().rev();
    let fight = fights.find(|event| event.run.is_some() && event.session.is_some());
    let fight = fight.unwrap().clone();
    shell.click(&row(&fight.id));
    // The fights whose HP counts. No file is read, so the story names each one.
    let fights = |shell: &mut Shell| {
        let id = splat::character::stable_id;
        shell.read_app(|app| {
            let story = app.timeline.hp_story(fight.session, id, |_| None);
            story.missing().to_vec()
        })
    };
    let before = fights(&mut shell);
    assert!(!before.is_empty());
    shell.click("Add long rest after fight");
    shell.expect_contains("The party’s HP stays as it is.");
    shell.click("Start at full HP");
    assert!(fights(&mut shell).is_empty(), "the result has the act");
    shell.expect_words("The party starts the next fight of this session at full HP.");
    shell.press("ctrl-z");
    assert_eq!(fights(&mut shell), before);
    shell.type_in("How long", "overnight");
    shell.expect_words("= 8 hours");
    assert_eq!(fights(&mut shell), before);
    shell.click("Party starts at full HP");
    assert!(fights(&mut shell).is_empty());
    let order = self::events(&mut shell);
    let at = order.iter().position(|event| event.id == fight.id).unwrap();
    assert_eq!(order[at + 1].kind, Kind::LongRest);
    shell.click("Undo change to starting HP");
    assert_eq!(fights(&mut shell), before);
}

#[test]
fn a_place_in_world_completes_where_and_outside_words_stay() {
    let mut shell = Shell::new("timeline-where", Seed::ListFormats);
    let path = crate::sessions::folder(&shell.campaign())
        .unwrap()
        .join(crate::timeline::FILE);
    let prose = "The toll keeper has a silver bell.";
    let text = format!("{}\n{prose}\n", fs::read_to_string(&path).unwrap());
    fs::write(&path, &text).unwrap();
    crate::world::create_made(
        &shell.campaign(),
        "North ford bridge",
        &crate::world::WorldType::LOCATION,
        "",
    )
    .unwrap();
    shell.update_app(|app| {
        app.lookup.refresh();
        app.timeline.reload();
    });
    shell.click_through(&["Timeline", "id:timeline-row-t-f3-road"]);
    assert_eq!(fs::read_to_string(&path).unwrap(), text);
    let place = |shell: &mut Shell| {
        shell.advance_clock(Duration::from_secs(3));
        shell.settle();
        let place = event(shell, "t-f3-road").place;
        assert_eq!(on_disk(&path, "t-f3-road").place, place, "autosaved");
        place
    };
    shell.type_in("Where", "N");
    shell.type_text("orth");
    assert_eq!(
        place(&mut shell),
        "North",
        "typing continues past the first match"
    );
    shell.press("tab");
    shell.expect_focus("Similar places");
    shell.press("ctrl-z");
    assert_eq!(place(&mut shell), "", "Undo on Similar places");
    shell.expect_focus("Where");
    shell.press("ctrl-shift-z tab");
    shell.expect_focus("Similar places");
    assert_eq!(place(&mut shell), "North");
    shell.press("enter");
    shell.expect_unclipped(Query::menu("North ford bridge"));
    shell.press("escape");
    shell.click_through(&["Similar places", "North ford bridge"]);
    assert_eq!(place(&mut shell), "North ford bridge");
    shell.capture("timeline-where__completed__1200x800");
    shell.press("ctrl-z");
    assert_eq!(place(&mut shell), "North", "the choice is a field edit");
    shell.press("tab");
    shell.expect_focus("Similar places");
    shell.press("ctrl-shift-z");
    assert_eq!(
        place(&mut shell),
        "North ford bridge",
        "Redo on Similar places"
    );
    shell.expect_focus("Where");
    shell.press("tab");
    shell.expect_focus("Read North ford bridge");
    shell.capture_step("timeline-where__read");
    shell.press("ctrl-z");
    assert_eq!(place(&mut shell), "North", "Undo on Read");
    shell.expect_focus("Where");
    shell.capture_step("timeline-where__undo");
    shell.press("ctrl-shift-z enter");
    assert!(list_focused(&mut shell), "Enter leaves Where for the event");
    shell.click("id:timeline-place-t-f3-road");
    assert_eq!(
        shell.lookup_entry_name().as_deref(),
        Some("North ford bridge")
    );
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains(prose) && saved.contains("^t-f3-road"));
}

#[test]
fn the_timeline_at_each_window_size() {
    let views = crate::gui::harness::layouts("timeline-layout", Seed::Campaign, |shell| {
        for (name, kind) in [
            ("Mara", crate::world::WorldType::NPC),
            ("Low Quay", crate::world::WorldType::LOCATION),
        ] {
            crate::world::create_made(&shell.campaign(), name, &kind, "").unwrap();
        }
        shell.update_app(|app| app.lookup.refresh());
        new_session_on_page(shell, "The road to the last watchtower");
        let session = shell.selected_session().unwrap();
        shell.update_and_notify(|root| {
            let book = &mut root.app.timeline;
            for day in 1..=17 {
                book.add(Kind::Day, Some(session));
                for stop in 1..=5 {
                    let id = book.add(Kind::Travel, Some(session));
                    book.edit_event(&id, |e| e.title = format!("Mile {}", (day - 1) * 5 + stop));
                }
            }
            for (kind, title, duration, place, notes) in [
                (Kind::Travel, "Across the salt flats", "12 days", "", ""),
                (Kind::Day, "Landfall at Low Quay", "", "", ""),
                (
                    Kind::Event,
                    "A bargain at the docks",
                    "",
                    "Low Quay",
                    "[[Mara]] agreed to hide the crew until winter.",
                ),
                (Kind::ShortRest, "", "", "The bell tower", ""),
                (Kind::Encounter, "Dockside knives", "1 hour", "Low Quay", ""),
                (Kind::Day, "The city falls", "", "", ""),
                (
                    Kind::Event,
                    "The gates open",
                    "",
                    "",
                    "The captain handed over the keys before dawn.",
                ),
            ] {
                let id = book.add(kind, Some(session));
                book.edit_event(&id, |e| {
                    e.title = title.into();
                    e.duration = duration.into();
                    e.place = place.into();
                    e.notes = notes.into();
                });
            }
            book.save();
        });
        shell.click("id:nav-Timeline");
        shell.capture_step("timeline-story__read");
        let heading = shell.text_bounds(|text| text == "The gates open").unwrap();
        let note = shell
            .text_bounds(|text| text.starts_with("The captain handed"))
            .unwrap();
        assert!(
            note.top() >= heading.bottom() && note.left() == heading.left(),
            "notes below their title: {heading:?} {note:?}"
        );
        let events = ids(shell);
        // Check each frame. The next draw can put a note that wrapped over the row below
        // back in place before the pointer moves again.
        let bargain = row(&events[events.len() - 5]);
        let rest = row(&events[events.len() - 4]);
        let story = || {
            use crate::gui::kit::probe;
            let note = probe::text_bounds(|text| text.starts_with("Mara agreed")).unwrap();
            let event = probe::find(&bargain).unwrap();
            (event, note, probe::find(&rest).unwrap())
        };
        let before = story();
        let (event, note, next) = before;
        assert!(note.bottom() <= event.bottom() && event.bottom() <= next.top());
        for at in [
            event.center(),
            note.center(),
            gpui::point(note.left(), event.bottom() - px(0.5)),
            gpui::point(note.left(), event.bottom() + px(0.5)),
            gpui::point(event.left() - px(4.), event.bottom()),
        ] {
            shell.input_frame(pointer::hover(at));
            assert_eq!(story(), before, "pointer moving to {at:?}");
            shell.display_frame(Duration::from_millis(16));
            assert_eq!(story(), before, "pointer at rest at {at:?}");
        }
        let dock = &events[events.len() - 3];
        hover_gap(shell, dock);
        shell.capture_step("timeline-story__gap");
        if shell.size().width == px(960.) && shell.size().height == px(640.) {
            shell.click("id:timeline-insert");
            shell.expect_unclipped(Query::menu("Major event"));
            shell.capture_step("timeline-story__kinds");
            shell.press("escape");
            assert!(selected(shell).is_none(), "the plus leaves the rows alone");
            shell.expect_no_target("id:timeline-insert", "the keyboard does not move the plus");
            shell.press("down enter");
            assert_eq!(selected(shell).as_ref(), Some(&events[events.len() - 2]));
            shell.update(super::close_details);
        }
        let text = shell.expect_unclipped(&row(dock)).center();
        shell.pointer_batch(vec![pointer::hover(text)]);
        shell.settle();
        shell.expect_no_target("id:timeline-insert", "only the spine offers the plus");
        let place = shell.expect_unclipped(&format!("id:timeline-place-{dock}"));
        let menu = Query::from("More actions for Dockside knives")
            .starting()
            .unwrap();
        let button = shell.expect_unclipped(&menu);
        shell.capture_layout("timeline-story__row-actions");
        assert!(
            button.left() >= place.right() && button.left() - place.right() <= crate::gui::theme::L,
            "keep the menu near a short event: {button:?} after {place:?}"
        );
        shell.click_at(button.center());
        shell.expect_unclipped(Query::menu("Copy link"));
        assert_eq!(selected(shell), None, "the button opens only the menu");
        shell.press("escape");
        let height = |shell: &mut Shell, at: usize| {
            shell
                .expect_unclipped(&row(&events[events.len() - at]))
                .size
                .height
        };
        assert_eq!(
            height(shell, 7),
            height(shell, 8),
            "a twelve-day trip takes one line"
        );
        assert!(height(shell, 7) < height(shell, 1));
        let reading = shell.whole_rows("timeline-row-t-");
        let search = shell.expect_unclipped("Search the timeline").size.width;
        shell.expect_unclipped("Mara");
        if shell.size().width == px(1920.) && shell.size().height == px(1080.) {
            let gate = events.last().unwrap();
            shell.click(&row(gate));
            let ctrl = gpui::Modifiers {
                control: true,
                ..Default::default()
            };
            let title = shell
                .text_bounds(|text| text == "A bargain at the docks")
                .unwrap();
            // An event shows nothing beside, so Ctrl+click on its row is a click.
            shell.click_at_with(title.center(), ctrl);
            assert_eq!(selected(shell).as_ref(), Some(&events[events.len() - 5]));
            assert!(!shell.lookup_open());
            shell.click(&row(gate));
            for (button, modifiers) in [
                (gpui::MouseButton::Left, gpui::Modifiers::default()),
                (gpui::MouseButton::Left, ctrl),
                (gpui::MouseButton::Middle, gpui::Modifiers::default()),
            ] {
                let mara = shell.expect_unclipped("Mara").center();
                assert!(!shell.lookup_open());
                shell.button_at(mara, button, modifiers);
                assert!(shell.lookup_open());
                assert_eq!(shell.lookup_entry_name().as_deref(), Some("Mara"));
                assert_eq!(selected(shell).as_ref(), Some(gate));
                shell.press("escape");
            }
            let place =
                shell.expect_unclipped(&format!("id:timeline-place-{}", events[events.len() - 5]));
            shell.click_at_with(place.center(), ctrl);
            assert_eq!(shell.lookup_entry_name().as_deref(), Some("Low Quay"));
            assert_eq!(selected(shell).as_ref(), Some(gate));
            shell.press("escape");
            shell.update(super::focus_list);
            for _ in 0..50 {
                shell.press("tab");
                if shell.bounds("Focus: Mara").is_some() {
                    break;
                }
            }
            shell.expect_unclipped("Focus: Mara");
            shell.press("enter");
            assert_eq!(shell.lookup_entry_name().as_deref(), Some("Mara"));
            shell.press("escape");
            shell.update(super::close_details);
        }
        let filter = shell.expect_unclipped("Show one session");
        shell.type_in("Show one session", "watchtower");
        shell.press("enter");
        assert!(shell.read_app(|app| app.timeline_page.filters.session.is_some()));
        assert_eq!(filter, shell.expect_unclipped("Show one session"));
        shell.click("Major events");
        let gate = events.last().unwrap();
        for words in ["Day 30", "Session 1"] {
            shell.expect_text(Query::under(format!("timeline-row-{gate}"), words));
        }
        shell.click("All");
        // The line above the rows says the day, so no row changes its words at the top.
        let mut read = Vec::new();
        for (top, day) in [(12, 3), (13, 3), (18, 4)] {
            show_row(shell, top + 1);
            let day = format!("Day {day} · Session 1");
            shell.expect_text(Query::under("timeline-place", &day));
            let at = shell.expect_unclipped(&row(&events[top.max(13)]));
            let mut words = shell.drawn_words();
            words.retain(|(_, place)| at.contains(&place.center()));
            read.push(
                words
                    .into_iter()
                    .map(|(words, _)| words)
                    .collect::<Vec<_>>(),
            );
        }
        assert_eq!(read[0], read[1], "the first whole row");
        // A whole line of the last event of Day 3 is left, and then only its empty edge.
        for (gone, day) in [(6., 3), (20., 4)] {
            show_row(shell, 18);
            shell.update_and_notify(|root| {
                let (_, list) = root.pages.timeline.column.as_ref().unwrap();
                list.scroll_by(px(gone));
            });
            let day = format!("Day {day} · Session 1");
            shell.expect_text(Query::under("timeline-place", &day));
        }
        show_row(shell, 0);
        let words = shell.drawn_words();
        let said = words.iter().any(|(words, _)| words == "Day 1 · Session 1");
        assert!(!said, "the first row says it");
        shell.click("Add long rest to Timeline");
        let rest = selected(shell).unwrap();
        edit(shell, &rest, |event| {
            event.title = "The long night by the well of gravel below the old watchtower".into();
            event.duration = "8 hours".into();
            event.restores = true;
            event.notes = "- A watch by the [[Well of gravel|well]].\n".repeat(100);
        });
        shell.capture_layout("timeline-layout");
        if shell.size().width >= px(1920.) {
            shell.expect_unclipped("Place this event after");
        }
        let places = |shell: &mut Shell| {
            let drawn = shell.drawn_words();
            [(5, "Low Quay"), (4, "The bell tower"), (3, "Low Quay")]
                .into_iter()
                .all(|(from_end, place)| {
                    let key = row(&events[events.len() - from_end]);
                    let at = shell.expect_bounds(&key, "the event with a place");
                    drawn
                        .iter()
                        .any(|(words, text)| words == place && at.contains(&text.center()))
                })
        };
        let mut complete = places(shell);
        let facts = [
            "8 hours".to_owned(),
            format!("{} Full starting HP", crate::design::icons::OK),
        ];
        let long = shell.expect_bounds(&row(&rest), "the row of the rest");
        let mut drawn = shell.drawn_words();
        drawn.retain(|(words, at)| long.contains(&at.center()) && !words.starts_with("The long"));
        let whole = drawn.iter().filter(|(words, _)| facts.contains(words));
        let whole = whole.count();
        drawn.retain(|(words, _)| words.ends_with('…') && !words.starts_with("A watch"));
        assert!(drawn.is_empty(), "a fact is whole or not there: {drawn:?}");
        let width = shell.expect_unclipped("Title").size.width;
        for part in ["Add long rest to Timeline", "Close details", &row(&rest)] {
            shell.expect_unclipped(part);
        }
        shell.replace_in("How long", "three hours and");
        shell.expect_contains("Try 3h or 2 days.");
        shell.press("enter");
        let warning = format!(
            "{} Not counted in the day’s time",
            crate::design::icons::WARN
        );
        let long = shell.expect_bounds(&row(&rest), "the row of the rest");
        let mut drawn = shell.drawn_words();
        drawn.retain(|(words, at)| *words == warning && long.contains(&at.center()));
        assert_eq!(drawn.len(), 1, "the row says what is wrong");
        shell.capture_step("timeline-length__warning");
        if shell.size() == size(px(1200.), px(800.)) {
            // The narrowest list that stays beside an open event.
            shell.press("ctrl-k");
            shell.resize(1280., 800.);
            show_row(shell, events.len());
            shell.settle();
            let long = shell.expect_bounds(&row(&rest), "the row beside Lookup");
            let mut drawn = shell.drawn_words();
            drawn.retain(|(_, at)| long.contains(&at.center()));
            assert!(drawn.iter().any(|(words, _)| *words == warning));
            let title = drawn
                .iter()
                .find(|(words, _)| words.starts_with("The long"));
            let (_, title) = title.unwrap_or_else(|| panic!("a title: {drawn:?}"));
            assert!(title.size.width > px(150.), "the title has room: {drawn:?}");
            shell.capture_step("timeline-length__beside-lookup");
            complete &= places(shell);
            shell.click("Close Lookup");
            shell.resize(1200., 800.);
        }
        shell.replace_in("How long", "three hours and 20 min");
        shell.expect_words("= 3 hours 20 minutes");
        shell.expect_unclipped("How long");
        shell.capture_step("timeline-length__read");
        shell.scroll_into_view(NOTES);
        let height = shell.expect_bounds(NOTES, "the notes").size.height;
        let view = (
            height,
            shell.whole_rows("timeline-row-t-"),
            width,
            shell.expect_unclipped("Search the timeline").size.width,
            reading,
            search,
            whole,
            complete,
        );
        // The last row fits exactly until a press on the row above adds the warning.
        shell.press("enter");
        shell.replace_in("How long", "soon");
        shell.update_and_notify(|root| {
            let (_, list) = root.pages.timeline.column.as_ref().unwrap();
            let last = list.bounds_for_item(events.len()).unwrap();
            list.scroll_by(last.bottom() - list.viewport_bounds().bottom());
        });
        shell.settle();
        let before = shell.expect_unclipped(&row(&rest));
        let other = events.last().unwrap();
        shell.click(&row(other));
        shell.settle();
        assert_eq!(selected(shell).as_ref(), Some(other));
        shell.expect_unclipped(&row(other));
        let after = shell.expect_unclipped(&row(&rest));
        assert!(
            after.size.height > before.size.height,
            "the warning has its own line"
        );
        shell.expect_text(Query::under(format!("timeline-row-{rest}"), &warning));
        shell.capture_layout("timeline-warning-after-click");

        shell.click(&row(&rest));
        shell.scroll_into_view("Place this event after");
        shell.type_in("Where", "Low Qua");
        shell.settle();
        let layout = |shell: &mut Shell| {
            let field = shell.expect_unclipped("Where");
            let notes = shell.expect_bounds(NOTES, "long note");
            (field, notes.size.height)
        };
        let before = layout(shell);
        shell.type_text("y");
        shell.capture_layout("timeline-where__exact");
        shell.expect_unclipped(&row(&rest));
        shell.expect_text(Query::under(format!("timeline-row-{rest}"), &warning));
        let link = shell.expect_unclipped("Read Low Quay");
        let exact = layout(shell);
        assert_eq!(
            exact, before,
            "matching a place keeps Where and Notes steady"
        );
        shell.pointer_batch(vec![pointer::hover(link.center())]);
        assert_eq!(layout(shell), exact, "pointing at the link moves nothing");
        shell.press("backspace");
        shell.settle();
        shell.expect_no_target("Read Low Quay", "the name no longer matches");
        assert_eq!(self::event(shell, &rest).place, "Low Qua");
        assert_eq!(
            layout(shell),
            exact,
            "removing a letter keeps Where and Notes steady"
        );
        shell.type_text("y");
        shell.press("tab");
        shell.expect_focus("Read Low Quay");
        shell.press("ctrl-z");
        assert_eq!(
            self::event(shell, &rest).place,
            "Low Qua",
            "Undo on the link"
        );
        shell.expect_focus("Where");
        shell.press("ctrl-shift-z");
        assert_eq!(self::event(shell, &rest).place, "Low Quay");
        shell.press("tab enter");
        shell.expect_unclipped("Close Lookup");
        assert_eq!(shell.lookup_entry_name().as_deref(), Some("Low Quay"));
        view
    });
    assert_eq!(views.full_4k.6, 2, "each fact has room");
    assert!(views.minimum.6 < 2, "the last fact gives way to the title");
    assert!(views.compact.4 < views.desktop.4 && views.desktop.4 < views.tall.4);
    // The search ends with the list.
    assert!(views.tall.5 < views.full_4k.5);
    assert!(views.narrow.2 < views.desktop.2, "more room for the title");
    assert!(
        views.tall.3 < views.full_4k.3,
        "search uses the space beside the filters"
    );
    assert!(views.minimum.1 < views.narrow.1);
    assert!(views.compact.1 < views.desktop.1 && views.desktop.1 < views.tall.1);
    assert!(views.full_4k.0 > views.compact.0);
    let notes = views.map(|view| view.0);
    let places = views.map(|view| view.7);
    assert!(
        notes.compact < notes.desktop && notes.desktop < notes.tall,
        "long Notes use the free height, {notes:?}, places {places:?}"
    );
    assert!(
        [
            places.minimum,
            places.narrow,
            places.compact,
            places.desktop,
            places.tall,
            places.full_4k
        ]
        .into_iter()
        .all(|whole| whole),
        "linked and plain places, also beside Lookup, {places:?}"
    );
}

/// The DM or a sync moves Timeline.md while the page asks which version to keep.
#[test]
fn a_conflict_whose_file_goes_offers_to_save_it_again() {
    let mut shell = Shell::new("slop-timeline-conflict-gone", Seed::Campaign);
    shell.click_through(&["Timeline", "Start Day 1", "Add long rest to Timeline"]);
    shell.type_text("Rest at the mill");
    shell.press("ctrl-s");
    let path = file(&mut shell);
    let saved = fs::read_to_string(&path).unwrap();
    shell.replace_in("Title", "Rest at the old mill");
    let river = saved.replace("Rest at the mill", "Rest by the river");
    fs::write(&path, river).unwrap();
    shell.press("ctrl-s");
    assert!(shell.read_app(|app| app.timeline.conflict()));
    shell.expect_unclipped("Use disk version");
    fs::remove_file(&path).unwrap();
    // Longer than the time between two checks of the file.
    shell.advance_clock(Duration::from_secs(5));
    shell.update_and_notify(|_| ());
    shell.settle();
    let save = "Save this timeline there again";
    shell.expect_target(save, "the DM can save the events where the file is gone");
    shell.click(save);
    let kept = fs::read(&path).unwrap();
    let folder = path.parent().unwrap();
    assert_eq!(folder, shell.campaign().path.join("Sessions"));
    let moved = folder.with_file_name("Away");
    let notes = format!("{}Last light.", "The  mill wheel turns.\n".repeat(100));
    shell.click(NOTES);
    shell.insert_text(&notes);
    fs::rename(folder, &moved).unwrap();
    shell.press("ctrl-s");
    shell.click(save);
    shell.expect_contains("The timeline was not saved.");
    shell.expect_contains(&format!(
        "Restore the missing session folder at {}",
        folder.display()
    ));
    recovery_layout(&mut shell, "timeline-missing-folder", |shell| {
        shell.expect_unclipped(save);
        assert!(!shell.shows_text("No sessions yet"));
        shell.expect_no_target("New session", "the session folder moved");
        let form = shell.read(|root| root.pages.timeline.form.bounds());
        if shell.size() == size(px(1920.), px(2160.)) {
            let search = shell.expect_unclipped("Search the timeline");
            let mut shown = [false; 2];
            for (words, at) in shell.drawn_words() {
                if words == "Session folder not found" {
                    shown[0] |= at.bottom() < search.top();
                    shown[1] |= form.contains(&at.center());
                }
            }
            assert_eq!(shown, [true; 2], "Add to and Session both warn");
        }
        form.size
    });
    shell.click("Copy my draft");
    let draft = shell.clipboard_text().unwrap();
    assert_eq!(crate::timeline::parse(&draft).unwrap()[1].notes, notes);
    assert!(!folder.exists());

    fs::rename(moved, folder).unwrap();
    keep_draft_after_repair(&mut shell, &path, &kept, &draft);
    shell.expect_no_target(save, "the repaired folder took the save");
    shell.refresh_sessions();
    shell.settle();
    shell.expect_words("No sessions yet");
    shell.expect_unclipped("New session");
}
