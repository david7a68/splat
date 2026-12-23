//! The plan of a session, through the window.
use super::*;
use crate::gui::kit::probe;
use crate::sessions::page::RowId;
use std::fs;
use uuid::Uuid;

fn flush(shell: &mut Shell) {
    shell.update_app(|app| app.sessions.flush());
}

fn check_files(shell: &mut Shell) {
    shell.update_and_notify(|root| root.app.sessions.check_files());
}

fn fail_writes(shell: &mut Shell, fail: bool) {
    shell.update_app(|app| app.sessions.gv_fail_note_writes(fail.then_some(28)));
}

/// The bytes of the open session's file.
fn saved(shell: &mut Shell) -> String {
    fs::read_to_string(session_file(shell)).unwrap()
}

/// A new session with its plan open.
fn plan_open(shell: &mut Shell, title: &str) {
    new_session_on_page(shell, title);
    shell.click("Plan");
}

#[test]
fn plan_rewards_layout() {
    let views = crate::gui::harness::layout(
        "plan-rewards",
        Seed::Plain,
        |shell| {
            shell.click("Session");
            expect_fights(shell);
            shell.update_and_notify(|root| {
                let sessions = &mut root.app.sessions;
                let last = |note: &&crate::sessions::Note| {
                    note.label().contains(crate::fixtures::PLAIN_LAST)
                };
                let last = sessions.gv_notes().iter().find(last).unwrap().id;
                sessions.open(last);
            });
            shell.click("Plan");
        },
        |shell| {
            for fight in [crate::fixtures::PLAIN_OLDER, crate::fixtures::PLAIN_PLAYED] {
                shell.expect_unclipped(&format!("Include XP: {fight}"));
            }
            shell.expect_unclipped("Note text").size
        },
    );
    assert!(
        views.tall.height > views.desktop.height,
        "a taller window leaves more of the session note in view"
    );
}

/// Scenes are rows in the note's order. When the rows do not fit, the scenes fold under
/// `N scenes`, which opens them in place.
#[test]
fn plan_scenes_and_their_fold() {
    let scenes = "- [[Bridge Ambush]]\n- [ ] [[Warden Ostrel]]\n- [x] The miller is the informer\n- [[Shrine of Cinders]]\n";
    let rows = |start: &str| {
        let names = probe::names();
        names.iter().filter(|name| name.starts_with(start)).count()
    };
    for (size, name) in [((1200.0, 800.0), "1200x800"), (SMALL, "960x640")] {
        let mut shell = Shell::sized("session-plan-scenes", Seed::Campaign, size.0, size.1);
        let keep = shell.world_entry("Locations/Ashfall Keep.md", "location", "");
        let place = format!("  status: alive\n  in: {{id: {keep}}}\n");
        let warden = shell.world_entry("NPCs/Warden Ostrel.md", "npc", &place);
        let keep_file = shell.campaign().path.join("Locations/Ashfall Keep.md");
        let lines = |words: &str| {
            let lines = (1..=60).map(|at| format!("\n{words}, line {at}.\n"));
            lines.collect::<String>()
        };
        let mut words = fs::read_to_string(&keep_file).unwrap() + &lines("The hall");
        words.push_str(&format!("\n## Cellar\n{}", lines("The cellar")));
        fs::write(&keep_file, words).unwrap();
        shell.reload_index(Some(warden));
        expect_fights(&mut shell);
        plan_open(&mut shell, "The Crossing");
        set_plan_text(&mut shell, scenes);
        shell.expect_words("NPC · alive · Ashfall Keep");

        assert!(shell.has_text(|words| words.starts_with("5 party · ")));
        shell.expect_unclipped("Not done: Warden Ostrel");
        shell.expect_unclipped("Done: The miller is the informer");
        shell.expect_unclipped("id:plan-row-- [[Bridge Ambush]]-0-0");
        let note = shell.expect_unclipped("Note text");
        let rules = probe::find_all("Plan row rule");
        assert!(rules.len() == 4 && rules.iter().all(|rule| rule.right() == note.right()));
        let height = |at: usize| rules[at].top() - rules[at - 1].top();
        assert_eq!(height(3), height(1), "two lines, for a fight or a person");
        let capture = "session-plan-scenes__01-scenes-in-the-plan";
        shell.capture(&format!("{capture}__{name}"));
        if name == "1200x800" {
            // A link of a scene goes to the heading of its note, or to its event.
            let event = shell.update_app(|app| app.timeline.add(crate::timeline::Kind::Day, None));
            shell.replace_in_note(
                "- [ ] [[Warden Ostrel]]\n",
                &format!("- [ ] **Down** the [[Ashfall Keep#Cellar|stairs]]\n- [ ] Recall [[Timeline#^{event}|the oath]]\n"),
            );
            assert!(shell.has_text(|words| words.contains("Down") && !words.contains("**")));
            shell.capture("session-plan-scenes__02-inline-words__1200x800");
            shell.click(Query::under("session-plan", "stairs"));
            assert!(shell.has_text(|words| words == "Cellar"));
            let mut texts = shell.texts().into_iter();
            assert!(
                !texts.any(|(words, at)| words.starts_with("The hall") && at.size.height > px(0.))
            );
            shell.click(Query::under("session-plan", "the oath"));
            assert_eq!(
                shell.read(|root| (root.app.page, root.app.timeline_page.selected.clone())),
                (crate::Page::Timeline, Some(event))
            );
            continue;
        }
        for day in 1..=4 {
            shell.click("id:plan-add-more-button");
            if day == 1 {
                shell.capture("session-plan-scenes__07-start-day__960x640");
            }
            shell.click(&format!("Start Day {day}"));
        }
        shell.expect_unclipped("2 scenes");
        // A new fight comes into view, and the scenes stay folded.
        shell.click("Add a fight");
        shell.click(Query::under("plan-add-fight-picker", "Shrine of Cinders"));
        shell.expect_unclipped("Undo add Shrine of Cinders");
        assert_eq!(rows("id:plan-scene-box-"), 0);
        shell.capture("session-plan-scenes__08-scenes-folded__960x640");
        for (press, shown) in [
            ("2 scenes", 2),
            ("2 scenes", 0),
            ("Fold caret: 2 scenes", 2),
        ] {
            shell.click(press);
            assert_eq!(rows("id:plan-scene-box-"), shown, "{press}");
        }
        shell.click("Add a scene");
        shell.expect_unclipped("id:plan-scene-field");
        shell.expect_unclipped("Link a note");
        shell.expect_unclipped("id:plan-scene-add");
        shell.capture("session-plan-scenes__10-scene-field-in-view__960x640");
    }
    let views = crate::gui::harness::layout(
        "session-scene-only",
        Seed::Campaign,
        |shell| {
            new_session_on_page(shell, "The water rises");
            let mark = |at| if at < 12 { "x" } else { " " };
            let plan = (1..=20).map(|at| format!("- [{}] Check district {at}\n", mark(at)));
            set_plan_text(shell, &plan.collect::<String>());
            shell.click("Plan");
        },
        |shell| {
            for district in [12, 15] {
                shell.expect_unclipped(&*format!("Not done: Check district {district}"));
            }
            assert!(!shell.shows_text("Nothing planned yet."));
            shell.whole_rows("plan-scene-box-")
        },
    );
    assert!(views.minimum < views.narrow && views.compact < views.desktop);
    assert!(views.desktop <= views.tall);
}

/// The note shows the plan whole, each line once. In play no heading goes away.
#[test]
fn the_note_shows_its_plan() {
    let layout = crate::gui::harness::layout(
        "session-plan-in-note",
        Seed::Campaign,
        |shell| {
            captain(shell);
            expect_fights(shell);
            new_session_on_page(shell, "The Crossing");
            let districts = (1..=60).map(|at| format!("- [ ] Check district {at}\n"));
            let plan = format!(
                "- [[Shrine of Cinders]]\n- [ ] Ask [[{VARRA}]] about the toll\n  - He lies about the date\n\nThe ferry leaves at dusk.\n\n"
            );
            set_plan_text(shell, &(plan + &districts.collect::<String>()));
        },
        |shell| {
            let ask = format!("Ask {VARRA} about the toll");
            for words in [&*ask, "He lies about the date", "The ferry leaves at dusk."] {
                let shown = shell.texts().into_iter().filter(|(text, _)| text == words);
                assert_eq!(shown.count(), 1, "{words}");
            }
            let note = shell.expect_unclipped("Note text");
            let lines = shell.texts().into_iter();
            let whole = |at: &gpui::Bounds<gpui::Pixels>| {
                note.top() <= at.top() && at.bottom() <= note.bottom()
            };
            lines
                .filter(|(text, at)| text.starts_with("Check district") && whole(at))
                .count()
        },
    );
    let taller = [layout.minimum, layout.narrow, layout.tall];
    assert!(
        taller.is_sorted_by(|short, tall| short < tall),
        "a taller window shows more of the plan: {taller:?}"
    );

    let mut shell = Shell::new("session-plan-whole", Seed::Campaign);
    let shell = &mut shell;
    new_session_on_page(shell, "The Crossing");
    set_plan_text(shell, "- [ ] Pay the ferryman\n");
    let recap = "## Recap of last time\n";
    shell.replace_in_note(recap, &format!("{recap}\nThe ropes burned.\n"));
    shell.click("Play session");
    shell.show_page(Page::Sessions);
    for heading in ["Secrets and clues", "What happened"] {
        shell.expect_words(heading);
    }
    // Find reaches the words of the plan.
    shell.press("ctrl-f");
    shell.type_text("ferryman");
    shell.expect_words("1 of 1");
    shell.press("escape");

    // A note with no plan section: the panel names the headings that it reads, and Add makes one.
    let own = "The ferry leaves at dusk.\n";
    set_note(shell, own);
    expect_fights(shell);
    shell.click("Plan");
    shell.expect_contains("Splat reads the plan under “Plan for tonight”");
    shell.capture("session-plan-in-note__no-plan-section__1200x800");
    shell.click_through(&["Add a fight", "Shrine of Cinders"]);
    shell.expect_contains("Splat added the section “Plan for tonight”.");
    let link = "[[Encounters/Shrine of Cinders|Shrine of Cinders]]";
    let made = format!("{own}\n## Plan for tonight\n\n- {link}\n");
    shell.expect_note(&made, "the fight has a section");
    shell.capture("session-plan-in-note__section-added__1200x800");
    shell.click("Undo add Shrine of Cinders");
    shell.expect_note(own, "the section goes with the fight");
}

/// An added row comes into view between the Add strip and the footer with its Undo.
#[test]
fn plan_add_reveals_its_row() {
    let mut shell = Shell::sized("session-plan-reveal", Seed::Campaign, SMALL.0, SMALL.1);
    plan_open(&mut shell, TITLE);
    shell.update_and_notify(|root| {
        let session = root.app.sessions.gv_selected();
        for _ in 0..12 {
            root.app.timeline.add(crate::timeline::Kind::Day, session);
        }
    });
    let before = shell.event_count();
    shell.click_through(&["Rest", "Add long rest to Timeline"]);
    let added = timeline_events(&mut shell).last().unwrap().id.clone();
    let row = shell.expect_bounds(&format!("id:plan-row-{added}"), "the new row");
    let undo = shell.expect_unclipped("Undo add Long rest");
    let strip = shell.expect_unclipped("Add a fight");
    assert!(strip.bottom() <= row.top() && row.bottom() <= undo.top());
    shell.capture("session-plan-reveal__01-added-row-in-view__960x640");
    shell.click("Undo add Long rest");
    assert_eq!(shell.event_count(), before);

    expect_fights(&mut shell);
    shell.click_through(&["Add a fight", "Shrine of Cinders"]);
    shell.expect_unclipped("More actions for Shrine of Cinders");
    shell.expect_unclipped("Undo add Shrine of Cinders");
    // The fight's file leaves between the pick and Start.
    let folder = shell.campaign().path.join("Encounters");
    let path = folder.join("Shrine of Cinders.md");
    let moved = path.with_extension("aside");
    fs::rename(&path, &moved).unwrap();
    shell.click("Start fight: Shrine of Cinders");
    assert_eq!(shell.page(), Page::Sessions);
    fs::rename(&moved, &path).unwrap();
    shell.click("Open Encounters");
    assert_eq!(shell.page(), Page::Encounters);
}

/// `Delete the saved run` deletes the file that the row showed, with Undo, and refuses when a
/// sync brought a second file of that run.
#[test]
fn a_saved_run_is_deleted_from_its_row() {
    use splat_encounters_ui::encounters::ListAction;
    let mut shell = Shell::new("plan-resume-sync", Seed::Campaign);
    plan_open(&mut shell, TITLE);
    shell.click_through(&["Add a fight", "Bridge Ambush"]);
    shell.click("Resume fight: Bridge Ambush");
    let path = shell.read_run(|run| run.path().unwrap().to_owned());
    shell.click("Pause fight");
    shell.close_if_asked();
    shell.click("Session");
    if !shell.has_target("Add a fight") {
        shell.click("Plan");
    }
    let target = shell.read_app(|app| app.encounters.saved_files().at(&path).unwrap().target());
    let original = fs::read(&path).unwrap();
    let copy = path.with_file_name("sync copy.json");
    shell.click("More actions for Bridge Ambush");
    fs::write(&copy, &original).unwrap();
    shell.click("Delete the saved run");
    assert!(shell.has_text(|words| words.contains("Several files")));
    let why = shell.update_app(|app| {
        let active = app.campaigns.active_campaign().unwrap();
        app.encounters.list_act(ListAction::Delete(target), &active);
        app.encounters.take_refusal().unwrap_or_default()
    });
    assert!(why.contains("Several files"));
    let files = [&path, &copy].map(|file| fs::read(file).unwrap());
    assert_eq!(files, [&*original; 2]);

    fs::remove_file(&copy).unwrap();
    shell.click_through(&["More actions for Bridge Ambush", "Delete the saved run"]);
    assert!(!path.exists());
    shell.expect_no_target("Resume fight: Bridge Ambush", "its run is gone");
    let undo = shell.target_starting("Undo delete run “Bridge Ambush”");
    let mine = shell.selected_session();
    new_session(&mut shell, "The Ford");
    shell.expect_no_target(&undo, "the result of another session");
    shell.update_and_notify(move |root| root.app.sessions.select(mine));
    shell.click(&undo);
    assert_eq!(fs::read(&path).unwrap(), original);
    shell.expect_unclipped("Resume fight: Bridge Ambush");
}

const FERRY: &str = "- [ ] Meet the ferryman\n";
const DAWN: &str = "- [ ] Cross the ford\n  - at dawn\n";
const DUSK: &str = "- [ ] Cross the ford\n  - at dusk\n";
/// Two rows of one item: they move as one.
const BRIDGE: &str = "- [[Bridge Ambush]], then [[Shrine of Cinders]]\n";
const MOVE_DUSK: &str = "Undo move Cross the ford · 2 of 2";

fn focus_row(shell: &mut Shell, row: &RowId) -> gpui::FocusHandle {
    let focus = shell.read(|root| root.pages.sessions.plan.row_focus[row].clone());
    let handle = focus.clone();
    shell.update(move |_, window, cx| focus.focus(window, cx));
    handle
}

/// The rows change their order by keys, by the menu and by a drag. A move writes only the lines
/// of its item. Undo keeps edits to the rest of the note.
#[test]
fn plan_rows_change_their_order() {
    let mut shell = Shell::sized("session-plan-add", Seed::Campaign, 960.0, 1080.0);
    let shell = &mut shell;
    plan_open(shell, TITLE);
    expect_fights(shell);
    set_plan_text(shell, &[FERRY, DAWN, BRIDGE, DUSK].concat());
    shell.replace_in_note(
        "## What happened\n",
        "## What happened\n\n- [ ] Cross the ford\n",
    );
    flush(shell);
    let (first, path) = (shell.selected_session().unwrap(), session_file(shell));
    let start = saved(shell);
    let order = |rows: [&str; 4]| {
        let plan = [FERRY, DAWN, BRIDGE, DUSK].concat();
        assert!(start.contains(&plan));
        start.replacen(&plan, &rows.concat(), 1)
    };
    let read = || fs::read_to_string(&path).unwrap();
    let dusk = RowId::Item {
        words: DUSK.trim_end().into(),
        nth: 0,
    };

    // Of two equal rows the focused one moves, whole, and the keyboard stays on it. Its Undo
    // stays through a move in another note, and gives the keyboard back.
    let handle = focus_row(shell, &dusk);
    shell.press("alt-up");
    assert_eq!(read(), order([FERRY, DAWN, DUSK, BRIDGE]));
    assert!(shell.update(move |_, window, _| handle.is_focused(window)));
    let jump = |shell: &mut Shell, session| {
        shell.update_and_notify(move |root| root.app.sessions.select(Some(session)));
    };
    new_session(shell, "The Ford");
    let second = shell.selected_session().unwrap();
    set_plan_text(shell, "- [ ] Pay the toll\n- [ ] Wake the miller\n");
    if !shell.has_target("Add a fight") {
        shell.click("Plan");
    }
    shell.click_through(&["More actions for Wake the miller", "Move up"]);
    let other = saved(shell);
    assert!(other.contains("- [ ] Wake the miller\n- [ ] Pay the toll\n"));
    let other_path = session_file(shell);
    jump(shell, first);
    shell.click(MOVE_DUSK);
    assert_eq!(
        (read(), fs::read_to_string(other_path).unwrap()),
        (start.clone(), other)
    );
    let back = shell.read(|root| root.pages.sessions.plan.row_focus[&dusk].clone());
    assert!(shell.update(move |_, window, _| back.is_focused(window)));

    // The button names the latest change. The keyboard reaches both moves.
    focus_row(shell, &dusk);
    shell.press("alt-up");
    shell.click_through(&["More actions for Meet the ferryman", "Move down"]);
    shell.expect_no_target(MOVE_DUSK, "one result for one note");
    shell.press("ctrl-z ctrl-z");
    assert_eq!(read(), start);
    shell.press("ctrl-shift-z ctrl-shift-z");
    assert_eq!(read(), order([DAWN, FERRY, DUSK, BRIDGE]));
    shell.click("Undo move Meet the ferryman");
    let moved = order([FERRY, DAWN, DUSK, BRIDGE]);
    assert_eq!(read(), moved);
    shell.click("More actions for Cross the ford · 2 of 2");
    assert!(shell.shows_text("Includes 1 nested line"));
    shell.click("Remove from plan");
    assert_eq!(read(), moved.replacen(DUSK, "", 1));
    shell.click("Undo remove Cross the ford · 2 of 2");
    assert_eq!(read(), moved);

    // A sync moves another row. Only the move of the ferryman goes back.
    shell.click_through(&["More actions for Meet the ferryman", "Move down"]);
    let synced = order([DAWN, FERRY, BRIDGE, DUSK]);
    fs::write(&path, &synced).unwrap();
    check_files(shell);
    shell.click("Undo move Meet the ferryman");
    assert_eq!(read(), start);
    fs::write(&path, &start).unwrap();
    check_files(shell);

    // A move that the disk refused is written by the next save: at a switch or `Try to save
    // again`. Its Undo keeps words typed after the move.
    for later in ["switch", "retry", "typed"] {
        fail_writes(shell, true);
        focus_row(shell, &dusk);
        shell.press("alt-up");
        assert_eq!(read(), start, "{later}");
        fail_writes(shell, false);
        match later {
            "switch" => {
                jump(shell, second);
                jump(shell, first);
            }
            "retry" => shell.click("Try to save again"),
            _ => {
                let typed = note_words(shell) + "Typed after the move.\n";
                set_note(shell, &typed);
                flush(shell);
                assert!(read().contains("Typed after the move."));
                shell.click(MOVE_DUSK);
                assert_eq!(read(), format!("{start}Typed after the move.\n"));
                shell.capture("session-plan-add__02-kept-typing__960x1080");
                continue;
            }
        }
        assert_eq!(read(), moved, "{later}");
        shell.click(MOVE_DUSK);
        assert_eq!(read(), start, "{later}");
    }
    fs::write(&path, &start).unwrap();
    check_files(shell);

    // Escape ends a drag. A drop moves the row as the keys do.
    let grab = |shell: &mut Shell, name: &str| {
        let menu = shell.expect_bounds(&format!("More actions for {name}"), "the row");
        let first = |text: &str| text == name || name.starts_with(&format!("{text} "));
        let mut texts = shell.texts().into_iter();
        let word = texts.find(|(text, at)| {
            first(text)
                && at.right() < menu.left()
                && (at.center().y - menu.center().y).abs() < px(16.0)
        });
        word.expect(name).1.center()
    };
    let [from, to] = ["Meet the ferryman", "Bridge Ambush"].map(|name| grab(shell, name));
    shell.hold_and_move(from, to);
    shell.capture("session-plan-add__01-row-drag__960x1080");
    shell.press("escape");
    shell.release(to);
    assert_eq!(read(), start);
    shell.drag(from, to);
    assert_eq!(read(), order([DAWN, BRIDGE, FERRY, DUSK]));
    shell.click("Undo move Meet the ferryman");
    assert_eq!(read(), start);
}

/// Events move in the order of the Timeline, past those of other sessions. The Timeline shows
/// the same result and Undo, which keeps an edit of another event.
#[test]
fn plan_events_move_in_the_timeline() {
    let mut shell = Shell::sized("session-plan-events", Seed::Campaign, 960.0, 1080.0);
    let shell = &mut shell;
    plan_open(shell, TITLE);
    let first = shell.selected_session();
    let titles = |shell: &mut Shell| {
        let events = timeline_events(shell).into_iter();
        let ours = events.filter(|event| !event.title.is_empty());
        ours.map(|event| event.title).collect::<Vec<_>>().join(" ")
    };
    let [inn, river] = shell.update(|root, _, cx| {
        let book = &mut root.app.timeline;
        book.events_mut().clear();
        let order = ["Inn", "Road", "River"];
        let [inn, _, river] = order.map(|title| {
            let session = first.filter(|_| title != "Road");
            let id = book.add(crate::timeline::Kind::ShortRest, session);
            book.edit_event(&id, |event| event.title = title.into());
            id
        });
        book.events_mut()
            .sort_by_key(|event| order.iter().position(|at| *at == event.title));
        cx.notify();
        [inn, river]
    });
    shell.click_through(&["More actions for Inn", "Move down"]);
    assert_eq!(titles(shell), "Road River Inn");
    shell.click("Undo move Inn");
    assert_eq!(titles(shell), "Inn Road River");

    focus_row(shell, &RowId::Event(river.clone()));
    shell.press("alt-up");
    assert_eq!(titles(shell), "River Inn Road");
    shell.click_through(&["Timeline", &format!("id:timeline-row-{inn}")]);
    shell.type_in("Where", "South bank");
    shell.click("Undo move River");
    assert_eq!(titles(shell), "Inn Road River");
    let place = |shell: &mut Shell, id: &str| shell.read(|root| event_of(root, id).place);
    assert_eq!(place(shell, &inn), "South bank");
    shell.click("id:nav-Session");
    shell.expect_no_target("Undo move River", "one result on both pages");

    // An event that the note links says so.
    let before = note_words(shell);
    shell.click("Add to notes: River");
    let note = note_handle(shell);
    let caret = shell.inspect(|cx| note.read(cx).selection.end);
    assert!(note_words(shell)[..caret].trim_end().ends_with("]]"));
    shell.expect_no_target("Add to notes: River", "it is in the notes");
    shell.click("Undo add River");
    assert_eq!(note_words(shell), before);
    for link in [
        format!("| Event |\n| --- |\n| [[Timeline#^{river}\\|Rest]] |\n"),
        format!("We rested [by the river](Timeline.md#^{river}).\n"),
    ] {
        shell.expect_bounds("Add to notes: River", "no link");
        set_note(shell, &format!("{before}\n{link}"));
        shell.expect_no_target("Add to notes: River", &link);
        set_note(shell, &before);
    }

    shell.click_through(&["id:plan-add-more-button", "Start Day 1"]);
    shell.click_through(&["Rest", "Add long rest to Timeline"]);
    shell.click_through(&["id:plan-add-more-button", "Major event"]);
    let timed = |shell: &mut Shell| shell.shows_text("Day 1, 08:00");
    let after_rest = timed(shell);
    shell.capture("session-plan-events__after-rest__960x1080");
    shell.click_through(&["More actions for Major event", "Move up"]);
    assert_eq!(
        (after_rest, timed(shell)),
        (true, false),
        "the plan follows the rest"
    );

    let mut narrow = Shell::sized("session-plan-long-day", Seed::Campaign, SMALL.0, SMALL.1);
    plan_open(&mut narrow, TITLE);
    let session = narrow.selected_session();
    narrow.update_app(|app| {
        use crate::timeline::Kind;
        let book = &mut app.timeline;
        book.add(Kind::Day, session);
        let road = book.add(Kind::Travel, session);
        book.edit_event(&road, |event| event.duration = "12344 days".into());
        book.add(Kind::LongRest, session);
        let id = book.add(Kind::Event, session);
        book.edit_event(&id, |event| event.title = "Reach the gates".into());
    });
    narrow.scroll_into_view("More actions for Reach the gates");
    narrow.capture("session-plan-long-day__after-rest__960x640");
}

/// A frame with no change copies no saved run, and a look at the folder reads only new files.
#[test]
fn a_quiet_frame_of_the_plan_does_no_work() {
    let mut shell = Shell::sized("session-plan-quiet", Seed::Campaign, 960.0, 1080.0);
    let shell = &mut shell;
    plan_open(shell, TITLE);
    expect_fights(shell);
    set_plan_text(shell, BRIDGE);
    flush(shell);
    let kept = |root: &mut crate::gui::SplatRoot| root.pages.sessions.saved_runs.clone().unwrap().1;
    let before = shell.update(|root, _, _| kept(root));
    shell.update(|_, _, cx| cx.notify());
    let after = shell.update(|root, _, _| kept(root));
    assert!(std::rc::Rc::ptr_eq(&before, &after), "the saved runs");
    let due = |shell: &mut Shell| {
        let parsed = crate::sessions::folder_read::files_parsed();
        shell.advance_clock(std::time::Duration::from_secs(5));
        shell.update(|_, _, cx| cx.notify());
        crate::sessions::folder_read::files_parsed() - parsed
    };
    due(shell);
    set_plan_text(shell, FERRY);
    flush(shell);
    assert_eq!(due(shell), 0, "the DM's own save");
    let folder = session_file(shell).parent().unwrap().to_owned();
    for number in 0..10 {
        let words = format!(
            "---\nsession_id: {}\nsession_number: 1\nsession_title: Older {number}\nsession_date: 2025-01-01\n---\n\n## What happened\n",
            Uuid::from_u128(9_000 + number)
        );
        fs::write(folder.join(format!("Older {number}.md")), words).unwrap();
    }
    assert_eq!([due(shell), due(shell)], [10, 0]);
}

/// The Scene field: its words wait through Escape, Templates and a close, link a note, and
/// become a row on Enter.
#[test]
fn plan_scene_field() {
    let mut shell = Shell::sized("session-plan-scene", Seed::Campaign, SMALL.0, SMALL.1);
    let shell = &mut shell;
    shell.block_campaign_drafts();
    plan_open(shell, TITLE);
    let line = shell.expect_unclipped("Add a fight").center().y;
    for action in ["Add a group", "Add a scene", "Rest", "More to add"] {
        assert_eq!(shell.expect_unclipped(action).center().y, line, "{action}");
    }
    shell.capture("session-plan-scene__00-created-narrow__960x640");
    // The plan opens with the keyboard on Fight.
    shell.press("enter");
    shell.expect_bounds("New encounter", "the Fight menu");
    shell.press("escape");

    // Each session has its own words and its own text history.
    let first = shell.selected_session().unwrap();
    shell.type_in("Add a scene", "The bridge");
    new_session(shell, "The Ford");
    if !shell.has_target("Add a scene") {
        shell.click("Plan");
    }
    shell.type_in("Add a scene", "The bridge");
    shell.update_and_notify(move |root| root.app.sessions.select(Some(first)));
    shell.click("id:plan-scene-field");
    shell.press("ctrl-z");
    let words = |shell: &mut Shell| {
        let own = |(_, words): (_, &str)| words.to_owned();
        shell.read_app(|app| app.sessions.scene_field().map(own))
    };
    assert_eq!(words(shell).as_deref(), Some("The bridge"));

    let field = "Plan a scene: words, a person or a place";
    shell.type_in(field, "");
    shell.press("ctrl-a backspace enter");
    shell.expect_words("Type the scene first.");
    shell.type_text("Meet the ferryman");
    shell.press("escape");
    shell.expect_no_target(field, "Escape closes the field");
    shell.click_through(&["Add a scene", "Rest", "Plan short rest"]);
    assert!(note_words(shell).contains("- [ ] Short rest"));
    assert_eq!(words(shell).as_deref(), Some("Meet the ferryman"));
    shell.click("Templates");
    assert!(!shell.update(|root, window, cx| root.should_close(window, cx)));
    shell.expect_no_target("Save and close", "a save does not add the scene");
    shell.click_through(&["Keep editing", field]);
    shell.press("enter");
    assert!(note_words(shell).contains("- [ ] Meet the ferryman"));
    shell.type_text("Hunt the");
    shell.type_in("Link a note", "cinder wolf");
    shell.capture("session-plan-scenes__09-scene-link__960x640");
    shell.press("enter");
    shell.click(field);
    shell.press("enter");
    shell.expect_in_note("- [ ] Hunt the [[Cinder Wolf]]", "the pick is a link");
    // `Edit scene` selects the line's words in the note.
    let before = note_words(shell);
    shell.click_through(&["More actions for Meet the ferryman", "Edit scene"]);
    shell.type_text("Ask about the boat");
    let edited = before.replace("Meet the ferryman", "Ask about the boat");
    assert_eq!(note_words(shell), edited);
}

/// A tick and a removal change their own bytes in the file as it is now. A refused save waits in
/// the draft, and an act on a note that also changed outside changes nothing.
#[test]
fn plan_scene_tick_and_remove() {
    let mut shell = Shell::new("session-plan-tick", Seed::Campaign);
    let shell = &mut shell;
    plan_open(shell, TITLE);
    set_plan_text(shell, FERRY);
    flush(shell);
    let path = session_file(shell);
    let outside = saved(shell).replace(FERRY, &format!("{FERRY}- [ ] Pay the toll\n"));
    let campaign = shell.campaign().path;
    let name = path.strip_prefix(&campaign).unwrap().display().to_string();
    // The menu that was open for a scene closes when a sync puts another in its place.
    let sync = |shell: &mut Shell, from: &str, to: &str| {
        let words = saved(shell).replace(from, to);
        shell.synced_change_of(&name, words.as_bytes(), |root| {
            let note = root.app.sessions.gv_note_snapshot();
            note.is_some_and(|note| note.words.contains(to))
        });
    };
    sync(shell, FERRY, &format!("{FERRY}- [ ] Pay the toll\n"));
    shell.click("More actions for Pay the toll");
    sync(shell, "Pay the toll", "Burn the toll");
    shell.expect_no_target("Remove from plan", "the menu of a scene that is gone");
    sync(shell, "Burn the toll", "Pay the toll");
    shell.expect_unclipped("Not done: Pay the toll");
    let done = |words: &str| words.replace("- [ ] Meet", "- [x] Meet");
    shell.click("Not done: Meet the ferryman");
    assert_eq!(saved(shell), done(&outside));
    shell.click("Done: Meet the ferryman");
    assert_eq!(saved(shell), outside);
    // The box in the drawn note is the same task. The note's Ctrl+Z takes that press back.
    shell.click("Open task: Meet the ferryman");
    shell.expect_unclipped("Done: Meet the ferryman");
    shell.focus_note();
    shell.press("ctrl-z ctrl-s");
    assert_eq!(saved(shell), outside);

    // A removal has its own Undo, which stays through other acts and pages.
    shell.click_through(&["More actions for Meet the ferryman", "Remove from plan"]);
    assert_eq!(saved(shell), outside.replace(FERRY, ""));
    let removed = note_words(shell);
    shell.focus_note();
    shell.undo_to_note(&removed, "Ctrl+Z leaves an act to its own Undo");
    let events = shell.event_count();
    shell.click_through(&["Rest", "Add long rest to Timeline"]);
    shell.click_through(&["id:nav-Timeline", "id:nav-Session"]);
    shell.click("Undo remove Meet the ferryman");
    assert_eq!(saved(shell), outside);
    assert_eq!(shell.event_count(), events + 1);

    fail_writes(shell, true);
    shell.click("Not done: Meet the ferryman");
    assert_eq!(saved(shell), outside);
    shell.expect_in_note("- [x] Meet the ferryman", "the tick waits");
    assert!(shell.has_text(|words| words.contains("Disk is full")));
    shell.press("ctrl-\\");
    let row = format!("id:session-row-{}", shell.selected_session().unwrap());
    let row = shell.expect_bounds(&row, "the open session");
    assert!(row.contains(&shell.expect_bounds("Unsaved", "its mark").center()));
    fail_writes(shell, false);
    shell.click("Try to save again");
    shell.expect_no_target("Unsaved", "the save holds the tick");
    assert_eq!(saved(shell), done(&outside));

    let typed = note_words(shell) + "Words being typed.\n";
    set_note(shell, &typed);
    let changed = saved(shell).replace("## What happened", "## What happened\n\nObsidian");
    fs::write(&path, &changed).unwrap();
    shell.click("Done: Meet the ferryman");
    assert_eq!((saved(shell), note_words(shell)), (changed, typed));
    assert!(shell.has_text(|words| words.contains("“Meet the ferryman” was not changed. ")));
}

/// An open Travel row rolls its checks as the Timeline does, and a result plans its fight.
#[test]
fn travel_checks_in_the_plan() {
    let mut shell = Shell::new("travel-checks-plan", Seed::World);
    let road = shell.campaign().path.join("Road.md");
    fs::write(road, crate::gui::pages::timeline::tests::ROAD).unwrap();
    shell.update_app(|app| app.lookup.refresh());
    expect_fights(&mut shell);
    new_session_on_page(&mut shell, "The Crossing");
    plan_travel_on_new_day(&mut shell);
    let journey = timeline_events(&mut shell).last().unwrap().id.clone();
    let event = |shell: &mut Shell| shell.read(|root| event_of(root, &journey));
    shell.expect_no_target("Enter a roll for Day 1", "no checks yet");
    // How long takes the keyboard while the journey has no length.
    shell.click("Roll for encounters");
    shell.type_text("2");
    assert_eq!(event(&mut shell).duration, "2");
    let mut shell = shell.reopen("travel-checks-plan");
    shell.click_through(&["Session", "Plan", "Travel"]);
    let table = |shell: &mut Shell| shell.read(|root| event_of(root, &journey).checks_table);
    let choose = format!("id:plan-checks-{journey}-table-button");
    let choose = [&*choose, "On the road"];
    assert_eq!(table(&mut shell).as_deref(), Some(""));
    shell.click_through(&choose);
    assert_eq!(table(&mut shell).as_deref(), Some("road"));
    shell.click("Undo change to table");
    assert_eq!(table(&mut shell).as_deref(), Some(""));
    shell.click_through(&choose);
    shell.click("How long");
    shell.press("end");
    shell.type_text(" days");
    shell.press("enter");
    assert_eq!(event(&mut shell).duration, "2 days");
    let roll = format!("id:plan-checks-{journey}-roll-0");
    shell.click(&roll);
    assert_eq!(event(&mut shell).checks.len(), 1);
    shell.click("Undo roll 1 travel check");
    assert!(event(&mut shell).checks.is_empty());
    shell.click(&roll);
    shell.type_in("Enter a roll for Day 2", "19");
    shell.press("enter");
    assert_eq!(event(&mut shell).checks.len(), 2);
    let top = shell.read(|root| root.pages.sessions.plan.scroll.offset().y);
    assert_eq!(top, px(0.0), "an act on the open row keeps its place");
    shell.capture("travel-checks__01-travel-checks-rolled__1200x800");
    shell.click("Plan “Shrine of Cinders”");
    shell.expect_in_note("[[Shrine of Cinders]] <!--", "the line names its check");
    shell.capture("travel-checks-plan__04-plan-answer-in-session-plan__1200x800");
    shell.click("Clear the check for Day 2");
    assert_eq!(event(&mut shell).checks.len(), 1);
}

/// A link of the note opens its target: drawn, in source, by keys and in the Notes panel.
#[test]
fn links_of_the_session_note() {
    use crate::gui::harness::MouseInput::{Down, Move, Up};
    let mut shell = Shell::new("session-note-links", Seed::World);
    let shell = &mut shell;
    new_session_on_page(shell, "The Crossing");
    let followed = |shell: &mut Shell| {
        let open = shell.lookup_open();
        shell.update_and_notify(|root| root.app.lookup.open = false);
        open
    };
    let words = "First line.\n\nVisit [[Verori|the rookery]], then [[Verori]] or [the site](https://example.com).\n\nLast line.";
    set_note(shell, words);
    shell.set_note_caret(usize::MAX);
    // A held link follows only at its release on it, in the document that it was pressed in.
    for other_words in [false, true] {
        let link = shell.expect_bounds("the rookery", "the drawn link");
        let at = gpui::point(link.right() - px(1.0), link.center().y);
        let none = gpui::Modifiers::default();
        shell.mouse(Down, at, none);
        let release = if other_words {
            load_note(shell, &words.replace("[[Verori|", "[[Shrine of Cinders|"));
            shell.wait(std::time::Duration::from_millis(250));
            at
        } else {
            gpui::point(at.x + px(2.0), at.y)
        };
        shell.mouse(Move, release, none);
        shell.mouse(Up, release, none);
        assert!(!followed(shell), "other words: {other_words}");
        load_note(shell, words);
        shell.set_note_caret(usize::MAX);
    }
    for (link, opens) in [("the rookery", true), ("Verori", true), ("the site", false)] {
        shell.click(link);
        assert_eq!(followed(shell), opens, "{link}");
    }
    for (link, opens) in [("the rookery", true), ("the site", false)] {
        shell.click_through(&["id:session-source", link, "id:session-source"]);
        assert_eq!(followed(shell), opens, "{link} in source");
    }
    let event = shell.update_app(|app| app.timeline.add(crate::timeline::Kind::Day, None));
    set_note(
        shell,
        &format!("Recall [[timeline#^{event}|the oath]].\n\nLast line."),
    );
    shell.set_note_caret(usize::MAX);
    shell.click("the oath");
    let selected = shell.read(|root| (root.app.page, root.app.timeline_page.selected.clone()));
    assert_eq!(selected, (Page::Timeline, Some(event)));
    shell.click("Session");

    // A reference link whose definition is in another block.
    let words = "First line.\n\n[gate]: <splat-note:Verori>\n\n## What happened\n\nFollow [the moss trail][gate].";
    set_note(shell, words);
    shell.set_note_caret(0);
    shell.click("the moss trail");
    assert!(followed(shell));
    let at = words.find("moss trail").unwrap() + 2;
    let control = gpui::Modifiers {
        control: true,
        ..Default::default()
    };
    let note = shell.focus_note_at(at);
    let spot = shell
        .update(move |_, _, cx| note.bounds_at(at, cx))
        .unwrap();
    shell.click_at_with(spot.center(), control);
    assert!(followed(shell), "Ctrl+click in source");
    // The panel shows the note from What happened: the definition is above its window.
    shell.click("Timeline");
    shell.press("ctrl-j");
    let at = shell.update(|root, window, cx| {
        let note = panel_note_handle(root);
        let at = note.read(cx).words.find("moss trail").unwrap() + 2;
        assert!(note.read(cx).words.find("splat-note").unwrap() < note.window(cx).start);
        note.set_caret(at, window, cx);
        note.focus(window, cx);
        at
    });
    shell.press("ctrl-enter");
    assert!(followed(shell), "Ctrl+Enter in the panel");
    let panel = shell.read(panel_note_handle);
    let spot = shell.inspect(|cx| panel.bounds_at(at, cx)).unwrap();
    shell.click_at_with(spot.center(), control);
    assert!(followed(shell), "Ctrl+click in the panel");
}

fn fight_copy(words: &str, name: &str) -> String {
    let id = words.lines().find(|line| line.starts_with("splat_id:"));
    let copy = words.replace(id.unwrap(), &format!("splat_id: {}", Uuid::new_v4()));
    copy.replace("Bridge Ambush", name)
}

type FightFile<'a> = (String, &'a dyn Fn(&str) -> String);

/// Write these files of the campaign's `Encounters`, made of the words of `Bridge Ambush`, and
/// read them.
fn add_fights(shell: &mut Shell, files: &[FightFile<'_>]) {
    let folder = shell.campaign().path.join("Encounters");
    let words = fs::read_to_string(folder.join("Bridge Ambush.md")).unwrap();
    for (name, make) in files {
        let path = folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, make(&words)).unwrap();
    }
    read_fights(shell);
}

fn read_fights(shell: &mut Shell) {
    shell.update_app(|app| {
        let active = app.campaigns.active_campaign().unwrap().clone();
        let modules = app.campaigns.modules().to_vec();
        app.encounters.refresh_now(&active, &modules);
    });
}

/// `Fight 1` to `Fight 9`: the Fight menu then has a search.
fn more_fights(shell: &mut Shell) {
    for at in 1..=9 {
        let name = format!("Fight {at}");
        let make = |words: &str| fight_copy(words, &name);
        add_fights(shell, &[(format!("{name}.md"), &make)]);
    }
}

/// The menus of a short plan open over the draft below it, clear of the splitter and the scroll
/// bar, and the note does not move.
#[test]
fn plan_add_menu_layout() {
    let clear = |shell: &mut Shell, view, item: gpui::Bounds<gpui::Pixels>| {
        let frame = probe::layout::menu_bounds().expect("the open menu");
        assert!(frame.contains(&item.center()), "{item:?} in {frame:?}");
        let handle = shell.read(|root| super::super::note::handle(root, view).unwrap());
        let column = shell.inspect(|cx| handle.scroll(cx).bounds());
        let lane = column.right() - crate::gui::theme::SCROLL_BAR_WIDTH;
        assert!(frame.right() <= lane, "{frame:?} over {column:?}");
        frame
    };
    let views = crate::gui::harness::layout(
        "session-plan-add-menu",
        Seed::Campaign,
        |shell| {
            new_session_on_page(shell, TITLE);
            more_fights(shell);
            let words = "## Plan for tonight\n\n- [[Bridge Ambush]]\n\n## What happened\n";
            set_note(shell, &long_note(words));
            shell.click_through(&["Plan", "Add a fight"]);
        },
        |shell| {
            let size = shell.size();
            let dims = format!("{}x{}", f32::from(size.width), f32::from(size.height));
            let note = shell.expect_unclipped("Note text");
            shell.expect_unclipped("Find a fight");
            let row = shell.expect_unclipped("Fight 6");
            let menu = clear(shell, super::super::NoteView::Page, row);
            let add = shell.expect_unclipped("Add a fight");
            if size.width >= px(1920.) {
                assert!(menu.right() < note.left() && add.right() < note.left());
            } else {
                assert!(add.bottom() < note.top());
            }
            assert!(row.bottom() > note.top());
            shell.press("escape");
            assert_eq!(shell.expect_unclipped("Note text"), note);
            let side = crate::gui::theme::Density::Read.control();
            for trigger in ["More to add", "More actions for Bridge Ambush"] {
                let shown = shell.expect_unclipped(trigger).size;
                assert_eq!(shown, gpui::size(side, side), "{trigger} at {dims}");
            }
            shell.click("Rest");
            shell.expect_unclipped("Rest party (long, full HP)");
            shell.press("escape");
            // Two editors: the plan and its menus stay in the draft's column.
            shell.choose_menu("Left panel view", "Editor");
            shell.click("Add a fight");
            shell.capture(&format!("session-plan-add-menu__paired__{dims}"));
            let split = shell.expect_unclipped("Resize sessions column");
            let row = shell.expect_unclipped("Fight 6");
            assert!(row.left() > split.right());
            clear(shell, super::super::NoteView::Page, row);
            shell.press("escape");
            shell.click("More actions for Bridge Ambush");
            let remove = shell.expect_unclipped("Remove from plan");
            assert!(shell.expect_unclipped("Edit encounter").bottom() <= remove.top());
            let frame = clear(shell, super::super::NoteView::Page, remove);
            assert!(frame.left() > split.right(), "{frame:?} over {split:?}");
            shell.capture(&format!("session-plan-add-menu__fight-actions__{dims}"));
            let main = shell.expect_unclipped("Note text");
            shell.click("Remove from plan");
            let undo = shell.expect_unclipped("Undo remove Bridge Ambush");
            let after = shell.expect_unclipped("Note text");
            assert!(undo.bottom() <= after.top());
            assert!(after.top() <= main.top() + crate::gui::theme::S);
            main.size
        },
    );
    assert!(views.narrow.height > views.minimum.height);
    assert!(views.desktop.height > views.compact.height);
    assert!(views.tall.height > views.desktop.height);
    assert!(views.desktop.width > views.narrow.width);
    assert!(views.full_4k.width >= views.tall.width);
}

/// The Fight menu: a search from nine fights on, one Tab stop, and a pick that names its file.
#[test]
fn plan_fight_picker_search() {
    use splat_content::matching::choices::{ROWS_GIVEN, SEARCHES};
    let mut shell = Shell::new("session-plan", Seed::Campaign);
    let shell = &mut shell;
    plan_open(shell, TITLE);
    expect_fights(shell);
    let menu = "id:plan-add-fight-button";
    let open = |shell: &mut Shell| {
        let start = SEARCHES.get();
        shell.click(menu);
        let rows = ROWS_GIVEN.get();
        shell.update(|_, _, cx| cx.notify());
        assert_eq!(SEARCHES.get(), start + 1, "one search for one open");
        assert!(ROWS_GIVEN.get() - rows <= 6 * (crate::gui::kit::picker::PAGE + 1));
    };
    open(shell);
    shell.expect_bounds("Bridge Ambush", "the campaign's fight");
    shell.expect_no_target("Find a fight", "two fights need no search");
    shell.press("escape");
    more_fights(shell);
    open(shell);
    shell.press("down tab end");
    let list = shell.expect_bounds("Fights choices", "the list");
    let last = shell.expect_bounds("Shrine of Cinders", "End shows the last row");
    assert!(last.top() >= list.top() && last.bottom() <= list.bottom());
    shell.press("up enter");
    shell.expect_in_note("|Fight 9]]", "Up, then Enter");
    let before = saved(shell);
    shell.type_in(menu, "fight 7");
    shell.expect_no_target("Fight 1", "the search");
    shell.capture("session-plan__02-plan-fight-picker-search__1200x800");
    shell.click("Fight 7");
    shell.expect_unclipped("More actions for Fight 7");
    shell.click("Undo add Fight 7");
    assert_eq!(saved(shell), before);
    // The note's Ctrl+Z takes the picks and the typing back in their order.
    let start = note_words(shell);
    shell.set_note_caret(0);
    shell.focus_note();
    shell.type_text("Birch ");
    let typed = note_words(shell);
    shell.click_through(&[menu, "Bridge Ambush"]);
    assert_ne!(note_words(shell), typed);
    shell.focus_note();
    shell.undo_to_note(&typed, "the pick");
    shell.undo_to_note(&start, "the typing");

    // Two files of one name are two rows. A pick that no link can name is refused in the menu.
    let north = |words: &str| fight_copy(words, "Bridge Ambush");
    let old = |words: &str| words.replace("Bridge Ambush", "Old Bridge");
    let files: [FightFile<'_>; 2] = [
        ("North/Bridge Ambush.md".into(), &north),
        ("Old Bridge.md".into(), &old),
    ];
    add_fights(shell, &files);
    shell.type_in(menu, "bridge ambush");
    shell.expect_bounds("Bridge Ambush · Encounters", "the first file");
    shell.capture("session-plan__03-two-fights-of-one-name__1200x800");
    shell.click("Bridge Ambush · Encounters/North");
    shell.expect_in_note(
        "[[Encounters/North/Bridge Ambush|Bridge Ambush]]",
        "its file",
    );
    let before = note_words(shell);
    shell.type_in(menu, "bridge ambush");
    shell.press("down enter");
    let says = |shell: &mut Shell, why: &str| shell.has_text(|text| text.contains(why));
    let shared = "Another file has the id of Encounters/Bridge Ambush.md";
    assert!(says(shell, shared));
    shell.press("backspace");
    assert!(!says(shell, shared), "new words end the reason");
    shell.expect_bounds("Bridge Ambush · Encounters/North", "the menu stays");
    shell.press("escape escape");
    // The pick is decided on the fights as they are at the press.
    shell.type_in(menu, "fight 9");
    let file = shell.campaign().path.join("Encounters/Fight 9.md");
    shell.update_then_press(
        move |root, _, _| {
            let active = root.app.campaigns.active_campaign().unwrap().clone();
            fs::remove_file(file).unwrap();
            let modules = root.app.campaigns.modules().to_vec();
            root.app.encounters.refresh_now(&active, &modules);
        },
        "enter",
    );
    let gone = "Encounters/Fight 9.md is no longer in the campaign";
    assert!(says(shell, gone));
    shell.expect_note(&before, "a refused pick writes nothing");
}

/// A group assembled in the plan takes the plan's place, keeps its owner, and joins the plan
/// when it is saved. In a fight, the plan's group goes to the fight.
#[test]
fn plan_group_assembly() {
    let mut shell = Shell::new("session-plan-groups", Seed::Groups);
    let shell = &mut shell;
    let is_open = |shell: &mut Shell| shell.read_app(|app| app.encounters.group_open_in_plan());
    // An encounter that is open in Encounters gives its place to the group.
    shell.click(Page::Encounters.name());
    let paused = shell.read_app(|app| app.encounters.paused_run().unwrap().path.clone());
    shell.click(&format!("id:edit:{}", paused.display()));
    new_session_on_page(shell, "The Crossing");
    shell.choose_menu("Left panel view", "Recordings");
    shell.click("Plan");
    expect_fights(shell);
    shell.click("id:plan-add-group-button");
    shell.expect_unclipped(crate::fixtures::GROUP_WATCH);
    shell.capture("session-plan__06-group-menu__1200x800");
    shell.click("New group");
    assert!(is_open(shell) && shell.page() == Page::Sessions);
    shell.type_text("Ash Pack");
    shell.press("ctrl-k");
    shell.expect_unclipped("Back to the plan");
    shell.expect_unclipped("Note text");
    shell.press("escape");
    shell.capture("session-plan-groups__01-plan-group-empty__1200x800");
    shell.click("Discard");
    shell.expect_no_target("Back to the plan", "the plan is back");
    shell.press("ctrl-z");
    assert!(is_open(shell), "Ctrl+Z in the plan takes the discard back");
    shell.type_in("Find a creature", "wolf");
    shell.click_through(&["Add Wolf", "Add Wolf"]);
    shell.capture("session-plan-groups__02-plan-group-assembled__1200x800");

    // Lookup adds a creature to the group that is open in the plan.
    shell.press("ctrl-k");
    shell.type_in(crate::lookup::SEARCH_NAME, "guard");
    shell.wait_until("Lookup finds the Guard", |root| {
        let first = root.app.lookup.result_row(0);
        first.is_some_and(|row| row.title == "Guard")
    });
    shell.press("shift-f10");
    shell.click("Add to Ash Pack");
    let members = shell.read_app(|app| app.encounters.group_members().map(|m| m.len()));
    assert_eq!(members, Some(2));
    shell.press("escape escape");
    // Ctrl+S in another session does not write the hidden group.
    new_session(shell, "At the gate");
    let other = note_words(shell);
    shell.press("ctrl-s");
    shell.expect_note(&other, "the group is of the first session");
    assert!(is_open(shell));
    shell.type_in("Session picker", "The Crossing");
    shell.press("enter");
    shell.expect_unclipped("Back to the plan");
    shell.click("id:group-back");
    assert!(is_open(shell), "an unsaved group holds Back");
    shell.press("ctrl-s");
    assert!(!is_open(shell));
    shell.expect_in_note("Ash Pack", "the saved group joins the plan");
    shell.capture("session-plan-groups__03-plan-group-saved__1200x800");
    shell.click("id:plan-row-- [[Encounter Groups/Ash Pack|Ash Pack]]-0-0");
    shell.expect_words("2 × Wolf");
    shell.click("id:plan-row-- [[Encounter Groups/Ash Pack|Ash Pack]]-0-0");
    assert!(!shell.shows_text("2 × Wolf"));
    shell.click_through(&["Edit group Ash Pack", "id:group-back"]);
    assert!(!is_open(shell), "a saved group lets Back go");

    // The group of the plan takes the keyboard in the fight, and joins only at Enter there.
    let group = crate::fixtures::GROUP_GOBLINS;
    shell.click_through(&["id:plan-add-group-button", group]);
    crate::gui::pages::run::tests_open::open_saved(shell, crate::fixtures::RUN);
    let count = |shell: &mut Shell| shell.read_run(|run| run.state().participants.len());
    let before = count(shell);
    shell.show_page(Page::Sessions);
    shell.click(&format!("Add {group} to fight"));
    assert_eq!(shell.page(), Page::Run);
    shell.expect_unclipped(&format!("Initiative total for {group}"));
    shell.type_text("13");
    assert_eq!(count(shell), before);
}

const VARRA: &str = "Captain Varra Black";

/// Captain Varra at Ashfall Keep, in the index. The file of the captain.
fn captain(shell: &mut Shell) -> std::path::PathBuf {
    let keep = shell.world_entry("Locations/Ashfall Keep.md", "location", "");
    let place = format!("  status: alive\n  in: {{id: {keep}}}\n");
    let varra = shell.world_entry("NPCs/Captain Varra Black.md", "npc", &place);
    shell.reload_index(Some(varra));
    shell.campaign().path.join("NPCs/Captain Varra Black.md")
}

/// A done scene writes a line in the Log of an entry that it links, stamped with its session.
#[test]
fn log_from_play() {
    const WORDS: &str = "told the party who burned the ropes at the ford";
    let mut shell = Shell::new("log-from-play", Seed::Campaign);
    let shell = &mut shell;
    let path = captain(shell);
    let log = || fs::read_to_string(&path).unwrap();
    plan_open(shell, "The Crossing");
    set_plan_text(
        shell,
        &format!("- [x] [[{VARRA}]]\n- [x] [[{VARRA}]]: {WORDS}\n- [ ] [[Ashfall Keep]]\n"),
    );
    flush(shell);
    let short = format!("Add to Log: {VARRA}");
    shell.expect_no_target("Add to Log: Ashfall Keep", "a scene to come has none");
    // A long scene wraps in a narrow plan. Its action stays on its row.
    shell.choose_menu("Left panel view", "Outline");
    let split = shell.expect_unclipped("Resize sessions column").center();
    let right = shell.expect_unclipped("Note text").right();
    let to = gpui::point(right - crate::gui::theme::L - px(420.), split.y);
    shell.drag(split, to);
    shell.expect_unclipped(&short);
    shell.expect_unclipped(&format!("Add to Log: {VARRA}: {WORDS}"));
    shell.capture("log-from-play__01-done-scene-add-to-log__1200x800");
    shell.click("Hide left panel");
    shell.click(&short);
    let field = format!("Log line for {VARRA}");
    shell.expect_bounds(&field, "Lookup opens on the Log");
    shell.type_text("Named the arsonist.");
    shell.press("enter");
    assert!(log().contains("## Log") && log().contains("Named the arsonist."));
    assert!(!note_words(shell).contains("Named the arsonist."));
    shell.capture("log-from-play__02-log-line-added-in-lookup__1200x800");
    shell.click("Close Lookup");
    let marked = |(text, _): &(String, _)| text.ends_with("· Logged this session");
    assert_eq!(shell.texts().iter().filter(|text| marked(text)).count(), 2);
    shell.capture("log-from-play__03-scene-logged__1200x800");
    shell.click("World changes");
    assert!(shell.has_text(|words| words.ends_with(": Named the arsonist.")));
    shell.capture("log-from-play__04-world-changes__1200x800");
    shell.click("World changes");

    // A line that is typed for one session keeps its stamp while another session writes.
    shell.click(&short);
    shell.type_text("Paid the pilot.");
    shell.click("Close Lookup");
    new_session(shell, "The return");
    set_plan_text(shell, &format!("- [x] [[{VARRA}]]: Returned the key.\n"));
    flush(shell);
    let second = format!("Add to Log: {VARRA}: Returned the key.");
    if !shell.has_target(&second) {
        shell.click("Plan");
    }
    shell.click(&second);
    shell.press("enter");
    shell.click(&field);
    shell.press("enter");
    shell.settle();
    let words = log();
    let stamped = |session: &str, line: &str| {
        let mut lines = words.lines();
        lines.any(|at| at.contains(session) && at.contains(line))
    };
    assert!(stamped("Session 2", "Returned the key."), "{words}");
    assert!(stamped("Session 1", "Paid the pilot."), "{words}");
}

/// A scene that links several entries asks which one, by file where the names are equal.
#[test]
fn a_scene_with_two_entries_asks_for_one() {
    const PATHS: [&str; 2] = ["North/Rowan.md", "South/Rowan.md"];
    let name = "Rowan · South/Rowan.md";
    let layout = crate::gui::harness::layout(
        "session-namesakes",
        Seed::Campaign,
        |shell| {
            captain(shell);
            shell.world_entry(PATHS[0], "npc", "");
            let south = shell.world_entry(PATHS[1], "npc", "");
            shell.reload_index(Some(south));
            plan_open(shell, "The bridge");
            set_plan_text(
                shell,
                &format!(
                    "- [x] [[../North/Rowan|Scout]] [[../South/Rowan|Smith]]\n- [ ] [[{VARRA}]]\n{DAWN}{DUSK}"
                ),
            );
            shell.click("Add to Log: Scout Smith");
        },
        |shell| {
            shell.expect_unclipped(Query::menu(name));
            let editor = shell.expect_unclipped("Note text");
            shell.press("escape");
            shell.click(&format!("More actions for {VARRA}"));
            shell.expect_unclipped("Start fight");
            shell.press("escape");
            shell.click("More actions for Cross the ford · 2 of 2");
            shell.capture_layout("session-remove");
            shell.press("escape");
            if shell.size().height == px(640.) {
                shell.click("Add to Log: Scout Smith");
                let folder = shell.campaign().path;
                let read = || PATHS.map(|path| fs::read_to_string(folder.join(path)).unwrap());
                let before = read();
                shell.press("end enter");
                shell.type_text("Met at the ford.");
                shell.press("enter");
                assert!(read()[1].contains("Met at the ford.") && read()[0] == before[0]);
                shell.click("Undo add Log line");
                assert_eq!(read(), before);
                shell.click("Close Lookup");
            }
            editor
        },
    );
    assert!(layout.desktop.left() > layout.narrow.left());
    assert!(layout.full_4k.size.width > layout.tall.size.width);
    assert!(layout.tall.size.height > layout.desktop.size.height);
}

fn start_storyline_from_outline(shell: &mut Shell, original: &str, task: &str) {
    shell.choose_menu("Left panel view", "Outline");
    shell.click("Note text");
    shell.set_note_caret(original.find(task).unwrap());
    shell.click("Make storyline…");
}

/// A storyline made from a task leads to the same notes and headings as the task did.
#[test]
fn storyline_copy_keeps_the_task_destinations() {
    use crate::{lookup::NoteFile, world::Go};
    let mut shell = Shell::new("session-story-copy", Seed::Campaign);
    let shell = &mut shell;
    shell.world_entry("Court.md", "location", "");
    let court = shell.world_entry("Places/Court.md", "location", "");
    new_session_on_page(shell, "The gate");
    let original = "## Garden\n\nA bell. ^bell\n\n- [ ] Check [[#Garden]] and [[#^bell|signal]] at [[../Places/Court|the court]]. ^ask\n";
    set_note(shell, original);
    flush(shell);
    shell.reload_index(Some(court));
    let links = shell.update(|root, _, cx| {
        let owner = crate::gui::links::Host::Session(root.app.sessions.gv_selected());
        crate::gui::links::note_links(root, cx, owner)
    });
    let found = links.sections("../Places/Court").map(|(key, _)| key);
    assert!(matches!(found, Some(crate::gui::kit::NoteKey::File { id, .. }) if id == court));
    assert!(links.sections("./Court").is_none(), "no such sibling");
    start_storyline_from_outline(shell, original, "Check");
    shell.type_text("Gate/Inner/The signal");
    shell.press("enter");
    shell.settle();
    let campaign = shell.campaign().path;
    let story = campaign.join("Gate/Inner/The signal.md");
    let text = fs::read_to_string(&story).unwrap();
    let index = shell.read_app(|app| app.lookup.index().unwrap());
    let destinations = |words: &str, file: &std::path::Path| {
        let from = NoteFile::session(&campaign, file);
        let links = crate::world::visible_links(words);
        let to = links.map(
            |(_, _, target)| match index.resolve_link(&target, Some(&from)) {
                Go::Item(at, heading) => Some((index.items[at].entry.id, heading)),
                Go::Own(heading) => Some((from.id(), heading)),
                _ => None,
            },
        );
        to.collect::<Vec<_>>()
    };
    let task = destinations(original, &session_file(shell));
    assert_eq!(destinations(&text, &story), task);
    shell.undo_to_note(original, "Undo gives the task back");
}

/// A planned fight from its setup to the first turn, with the players' totals typed in order.
#[test]
fn prep_to_table() {
    const PLAYERS: [(&str, &str); 5] = [
        ("Brannoch Vale", "15"),
        ("Iselle Marrowind", "19"),
        ("Kestrel Dunmoor", "21"),
        ("Oren Thistlewick", "11"),
        ("Sable Harrowgate", "13"),
    ];
    // The dice come from the shell's name: this one rolls the cultists 11, a tie with Oren.
    let mut shell = Shell::new("prep-to-table-6", Seed::Campaign);
    let shell = &mut shell;
    plan_open(shell, TITLE);
    expect_fights(shell);
    shell.click_through(&["Add a fight", "Shrine of Cinders"]);
    shell.click("Start fight: Shrine of Cinders");
    assert_eq!(shell.page(), Page::Run);
    shell.capture("prep-to-table__01-run-setup__1200x800");
    shell.click_through(&["More actions for Brannoch Vale", "Correct"]);
    let clears = ["Current HP", "Maximum HP", "Initiative bonus"];
    let clears = clears.map(|label| shell.expect_bounds(&format!("Clear {label}"), label).left());
    assert!(clears.iter().all(|left| *left == clears[0]), "{clears:?}");
    shell.capture("prep-to-table__03-correct-in-setup__1200x800");
    // A player who did not come moves no field, and is not waited for.
    let absent = PLAYERS[0].0;
    let fields = |shell: &mut Shell| {
        PLAYERS.map(|(player, _)| shell.bounds(&format!("Initiative for {player}")))
    };
    let before = fields(shell);
    shell.click(&format!("Here: {absent}"));
    assert_eq!(fields(shell), before);
    assert!(shell.has_text(|words| words.contains("and 3 more need initiative")));
    shell.capture("prep-to-table__04-absent-at-start__1200x800");
    shell.click(&format!("Here: {absent}"));
    shell.click_through(&["Roll NPCs", &format!("Initiative for {absent}")]);
    for (at, (_, total)) in PLAYERS.iter().enumerate() {
        shell.type_text(total);
        if at + 1 < PLAYERS.len() {
            shell.press("enter");
        }
    }
    for (player, total) in PLAYERS {
        let typed = shell.read_run(|run| {
            let mut all = run.state().participants.iter();
            all.find(|p| p.name == player).unwrap().initiative
        });
        assert_eq!(typed.map(|typed| typed.to_string()).as_deref(), Some(total));
    }
    shell.capture("prep-to-table__07-all-initiative-entered__1200x800");
    // A tie moves by its arrow, and the ready line names who goes first.
    let places = || -> Vec<_> {
        let names = probe::names().into_iter();
        names.filter(|name| name.starts_with("Place of ")).collect()
    };
    shell.settle();
    let before = places();
    let tie = shell.target_starting("Move Oren Thistlewick before ");
    shell.click(&tie);
    let after = places();
    assert_ne!(before, after);
    let first = after.iter().find_map(|place| place.strip_suffix(": 1st"));
    let first = first.unwrap().trim_start_matches("Place of ").to_owned();
    assert!(shell.has_text(|words| words.contains(&format!("{first} goes first"))));
    shell.capture("prep-to-table__08-shared-roll-order__1200x800");
    shell.click("Start round 1");
    let phase = shell.read_run(|run| run.state().phase.clone());
    assert_eq!(phase, crate::encounter_run::Phase::Running);
    shell.expect_unclipped("Connect D&D Beyond");
    shell.capture("prep-to-table__09-first-turn__1200x800");
}

/// A saved layout with no tile for the current section, and room for one below the plan.
pub(super) fn saved_grid_without_scene(shell: &mut Shell) {
    shell.click("DM screen");
    shell.outside_change(br#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
        { "id": "players", "col": 0, "row": 0, "cols": 4, "rows": 3, "tabs": [{ "id": "party", "kind": "party" }] },
        { "id": "plan", "col": 4, "row": 0, "cols": 4, "rows": 4, "tabs": [{ "id": "plan", "kind": "encounters" }] },
        { "id": "pin", "col": 8, "row": 0, "cols": 4, "rows": 5, "tabs": [{ "id": "pin", "kind": "section", "heading": "What happened" }] },
        { "id": "book", "col": 0, "row": 3, "cols": 4, "rows": 8, "tabs": [{ "id": "book", "kind": "lookup" }] }
    ] } ] }"#);
}

pub(super) fn add_current_scene(shell: &mut Shell) {
    shell.click_through(&["Arrange", "Add tile"]);
    shell.expect_unclipped("Current section");
    shell.click_through(&["Current section", "Done"]);
    shell.expect_bounds("tile Current section", "the reader has its own tile");
}

const SECTIONS: &str = "## Crossing\n\nMeet [[Rowan]] at the pier. %% [[Spy]] %%\n\n### Current\n\nSlow.\n\n## Tower\n\nWatch the hill.\n\n## What happened\n\n";

/// The outline opens, adds and moves the sections of the note as text steps.
#[test]
fn planner_moves_through_the_sections() {
    for (width, height) in [(960., 640.), (1200., 800.), (1920., 1080.)] {
        let mut shell = Shell::sized("planner", Seed::Campaign, width, height);
        let shell = &mut shell;
        let dims = format!("{width}x{height}");
        new_session_on_page(shell, "The ferry");
        // The first letter in a prompt opens its line and keeps its place.
        for (words, heading, typed) in [
            ("## First\n## Last", "First", "## First\n\nMara\n\n## Last"),
            ("## First\n## Last", "Last", "## First\n## Last\n\nMara"),
        ] {
            set_note(shell, words);
            shell.click_through(&["Sections", heading]);
            assert_eq!(note_words(shell), words);
            let top = |shell: &mut Shell| shell.text_bounds(|line| line == heading).unwrap().top();
            let before = top(shell);
            shell.type_text("Mara");
            assert_eq!((note_words(shell), top(shell)), (typed.to_owned(), before));
            shell.undo_to_note(words, "Undo takes the line too");
        }
        set_note(shell, SECTIONS);
        shell.choose_menu("Left panel view", "Outline");
        shell.click("Crossing");
        shell.expect_bounds(Query::under("outline-scroll", "Rowan"), "a visible link");
        shell.expect_no_target("Spy", "a link in a comment");
        shell.click("What happened");
        let editor = note_handle(shell);
        assert_eq!(shell.inspect(|cx| editor.caret(cx)), SECTIONS.len());
        shell.capture(&format!("planner__00-empty-heading__{dims}"));
        shell.click("Tower");
        shell.choose_menu("Sections", "Crossing");
        shell.capture(&format!("planner__01-outline__{dims}"));
        shell.click("id:outline-pin");
        shell.press("enter");
        shell.click("Undo add “Crossing”");
        shell.expect_no_target("Undo add “Crossing”", "the pin is gone");

        shell.click_through(&["Move section down"]);
        let moved = note_words(shell);
        assert!(moved.starts_with("## Tower\n\nWatch the hill.\n\n## Crossing"));
        assert!(moved.contains("### Current\n\nSlow.\n\n## What happened"));
        shell.undo_to_note(SECTIONS, "a move is a text step");
        shell.click("Tower");
        shell.choose_menu("Sections", "Crossing");
        shell.click("id:outline-add");
        shell.expect_in_note("Slow.\n\n## New section\n\n## Tower", "after the subtree");
        shell.undo_to_note(SECTIONS, "a new section is a text step");

        // Lookup closes at a change of section unless the DM keeps it open.
        shell.press("ctrl-k");
        shell.click_through(&["Keep Lookup open", "Tower"]);
        assert!(shell.lookup_open());
        let up = shell.expect_unclipped("Move section up");
        assert_eq!(
            up.center().y,
            shell.expect_unclipped("Move section down").center().y
        );
        shell.capture(&format!("planner__04-lookup__{dims}"));
        shell.click_through(&["Keep Lookup open", "Crossing"]);
        assert!(!shell.lookup_open());

        // Two sections of one name are told apart, and the outline's row follows a move.
        let twice = SECTIONS.replace("## What", "## Tower\n\nThe other hill.\n\n## What");
        set_note(shell, &twice);
        shell.click("Sections");
        shell.expect_bounds(Query::menu("Tower · 2 of 2"), "the second Tower");
        shell.click(Query::menu("Tower · 1 of 2"));
        shell.click("Move section down");
        let outline = shell.expect_bounds("Session outline", "the outline");
        let ring = (0..20).find_map(|_| {
            shell.press("shift-tab");
            let row = shell.bounds("Keyboard row");
            row.filter(|row| outline.contains(&row.center()))
        });
        let row = Query::under("outline-scroll", "Tower · 2 of 2");
        let row = shell.expect_bounds(row, "the moved Tower");
        assert!(row.contains(&ring.expect("Shift+Tab reaches the outline").center()));
        shell.press("enter");
        let at = note_words(shell).find("Tower\n\nWatch the hill.").unwrap();
        assert_eq!(shell.inspect(|cx| editor.caret(cx)), at);
    }
}

/// Play keeps its own section and session while the DM reads and writes another place in Prep.
#[test]
fn planner_and_play_keep_different_places() {
    for (width, height) in [(960., 1080.), (1920., 2160.)] {
        let mut shell = Shell::sized("planner-play", Seed::Campaign, width, height);
        let shell = &mut shell;
        let dims = format!("{width}x{height}");
        let _outside = (width == 960.).then(|| external_sessions(shell));
        saved_grid_without_scene(shell);
        new_session_on_page(shell, "The ferry");
        set_note(shell, SECTIONS);
        shell.choose_menu("Left panel view", "Outline");
        shell.click_through(&["Tower", "Crossing", "Play session"]);
        assert_eq!(shell.page(), Page::Screen);
        shell.expect_no_target("tile Current section", "Play leaves the layout alone");
        shell.capture(&format!("planner__02-play__{dims}"));
        let place = |shell: &mut Shell| {
            shell.read_app(|app| {
                let tiles = &app.screen.screen().unwrap().grids[0].tiles;
                let mut found = tiles
                    .iter()
                    .filter(|tile| tile.title().words() == "Current section");
                found.next().map(|tile| tile.place)
            })
        };
        add_current_scene(shell);
        shell.expect_no_target("Add Current section tile", "it is open");
        let tile = shell.expect_bounds("tile Current section", "the reader");
        let words = shell.text_bounds(|line| line.contains("Slow.")).unwrap();
        assert!(tile.contains(&words.center()), "with its own heading");
        assert!(!shell.has_text(|line| line.contains("Watch the hill.")));
        let added = place(shell).unwrap();
        shell.click("Arrange");
        shell.press("alt-5 down shift-down enter");
        let resized = place(shell).unwrap();
        assert_eq!(resized.row, added.row + 1);
        assert_eq!(resized.span.rows, added.span.rows + 1);
        shell.capture(&format!("planner__05-resized__{dims}"));
        shell.click("Arrange");
        shell.press("alt-5 delete enter");
        assert!(place(shell).is_none());
        shell.click("Undo remove tile “Current section”");
        assert_eq!(place(shell), Some(resized));

        // Another section in Prep does not move play. `Show in play` does.
        shell.click_through(&["Prep", "Tower", "Return to play"]);
        shell.expect_bounds("Crossing", "play stays");
        shell.click_through(&["Prep", "Show in play"]);
        shell.expect_bounds("Tower", "play follows");
        // The live section stays itself through a rename and a move past its namesake.
        let twice = SECTIONS.replace("## What", "## Tower\n\nThe other hill.\n\n## What");
        for (words, live) in [
            (twice.clone(), "Tower · 1 of 2"),
            (twice.replacen("## Tower", "## Beacon", 1), "Beacon"),
            (twice, "Tower · 1 of 2"),
        ] {
            shell.click("Prep");
            set_note(shell, &words);
            shell.click("Return to play");
            shell.settle();
            shell.expect_bounds(live, "the live section");
            let shown = shell.has_text(|text| text.contains("Watch the hill"));
            assert!(shown, "{live}");
        }
        shell.click("id:play-current");
        shell.expect_bounds("Tower · 1 of 2 (checked)", "the live section is marked");
        shell.capture(&format!("planner__06-headings__{dims}"));
        shell.press("down enter");
        shell.settle();
        assert!(shell.has_text(|line| line.contains("The other hill.")));
        shell.press("ctrl-j");
        shell.type_text("The ferry left.");
        shell.press("escape");
        shell.expect_in_note("The ferry left.", "a quick note is in the same draft");

        // A new session in Prep is not the one in play.
        let live = shell.selected_session();
        shell.click("Prep");
        new_session(shell, "The landing");
        let next = shell.selected_session();
        assert_eq!(shell.read_app(|app| app.sessions.current()), live);
        shell.choose_menu("Left panel view", "Compare");
        assert!(shell.shows_text("Read only"));
        shell.expect_unclipped("Comparison session");
        shell.capture(&format!("planner__03-previous__{dims}"));
        shell.click("Return to play");
        assert_eq!(shell.selected_session(), live);
        shell.click("Prep");
        assert_eq!(shell.selected_session(), next);
        // A live section that left the note is asked for again.
        shell.click("Open Session 1");
        assert_eq!(shell.selected_session(), live);
        set_note(shell, "## Crossing\n\nSlow.\n");
        shell.settle();
        shell.click("Return to play");
        shell.expect_unclipped("Choose section");
    }
}

/// A task becomes a storyline with its words, and a storyline's reminder shows in the section
/// that links its place and is cleared by its Log line.
#[test]
fn storylines_from_a_session_task_and_at_the_table() {
    for (width, height) in [(960., 640.), (960., 1080.), (1920., 1080.)] {
        let mut shell = Shell::sized("story-prep", Seed::Campaign, width, height);
        let shell = &mut shell;
        let dims = format!("{width}x{height}");
        shell.world_entry("Places/Court.md", "location", "");
        let resolved = "  status: resolved\n";
        let story = shell.world_entry("Storylines/The seal.md", "storyline", resolved);
        let folder = shell.campaign().path.join("Storylines");
        let path = folder.join("The seal.md");
        let text = fs::read_to_string(&path).unwrap();
        fs::write(&path, text + "\n## Reminders\n\n- [[../Places/Court|Court]]: A clerk might warn the judge.\n- [[Court]]: Check the wax. ^wax\n").unwrap();
        new_session_on_page(shell, "The writ");
        shell.reload_index(Some(story));
        let original = "## Garden\n\nGo to [[../Places/Court|Court]].\n\n## River\n\nNo clerk. `[[Court]]` %% [[Court]] %%\n\n## Open threads\n\n- [ ] Return the lantern to [[../Places/Court|Court]].  ^lamp-1\n";
        set_note(shell, original);
        start_storyline_from_outline(shell, original, "lantern");
        shell.type_text("A lantern");
        shell.capture(&format!("story-prep__01-title__{dims}"));
        expect_draft_picker(shell);
        shell.expect_unclipped("Storyline title");
        let create = shell.target_starting("Create storyline “A lantern”");
        shell.expect_unclipped(&create);
        if height == 640. {
            continue;
        }
        shell.press("enter");
        shell.settle();
        let now = original.replace("  ^lamp-1", " [[A lantern]]  ^lamp-1");
        assert_eq!(note_words(shell), now);
        let file = fs::read_to_string(folder.join("A lantern.md")).unwrap();
        let start =
            "# A lantern\n\nReturn the lantern to [[../Places/Court|Court]].\n\n## Party plan";
        assert!(file.contains(start), "{file}");
        shell.reload_index(None);

        shell.click_through(&["Garden", "Play session"]);
        shell.settle();
        shell.capture(&format!("story-prep__02-live__{dims}"));
        let next = shell.expect_unclipped("Next · 1 of 2");
        shell.click("Next · 1 of 2");
        assert_eq!(shell.expect_unclipped("Next · 2 of 2").origin, next.origin);
        let wax = "Log outcome for The seal · Court · Check the wax.";
        set_note(shell, &format!("{now}\n## Notes\n\nA bell rings.\n"));
        shell.expect_bounds(wax, "an edit elsewhere keeps the reminder");
        shell.play_action(width as u32, wax);
        shell.expect_bounds("Log and clear", "the Log in Lookup");
        shell.insert_text("The seal is intact.");
        let tile = shell.expect_bounds("tile Current section", "beside Lookup");
        assert!(tile.contains(&shell.expect_unclipped("Current scene · Garden").center()));
        shell.capture(&format!("story-prep__03-lookup__{dims}"));
        shell.press("escape");
        shell.expect_unclipped("Discard Log line");
        shell.press("escape");
        assert!(!shell.lookup_open());
        shell.click_through(&["Lookup", "Log line for The seal"]);
        shell.press("enter");
        shell.settle();
        let saved = fs::read_to_string(&path).unwrap();
        let line = "The seal is intact. · [[Court]] ^wax";
        assert!(saved.contains(line), "{saved}");
        assert!(saved.contains("A clerk might warn") && !saved.contains("Check the wax"));
        shell.wait_until("the other reminder stays", |root| {
            let index = root.app.lookup.index();
            index.is_some_and(|i| i.items[i.position(story).unwrap()].reminders.len() == 1)
        });
        shell.settle();
        shell.expect_bounds("id:story-record-0", "the other reminder");
        shell.click_through(&["id:play-current", "River"]);
        shell.expect_no_target("id:story-record-0", "River links no Court");
    }
}
