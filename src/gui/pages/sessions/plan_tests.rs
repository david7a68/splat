//! The plan of a session, through the window.
use super::*;

#[test]
fn plan_rewards_layout() {
    let views = crate::gui::harness::layout(
        "plan-rewards",
        Seed::Plain,
        |shell| {
            shell.click("Session");
            expect_fights(shell);
            let last = shell.read_app(|app| {
                app.sessions
                    .gv_notes()
                    .iter()
                    .find(|note| note.label().contains(crate::fixtures::PLAIN_LAST))
                    .unwrap()
                    .id
            });
            shell.update_and_notify(|root| root.app.sessions.gv_choose(last));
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

/// Scenes in the plan: task lines are rows in the note's order;
/// where the closed rows with the scenes do not fit the plan, the scenes fold under `N scenes`
/// on the heading's line, which opens them in place and closes them again.
#[test]
fn plan_scenes_and_their_fold() {
    // An NPC at a place, linked by a scene, and a done scene in plain words.
    let scenes = "- [[Bridge Ambush]]\n- [ ] [[Warden Ostrel]]\n- [x] The miller is the informer\n- [[Shrine of Cinders]]\n";
    for (size, name) in [((1200.0, 800.0), "1200x800"), (SMALL, "960x640")] {
        let mut shell = Shell::with_size(
            "session-plan-scenes",
            Seed::Campaign,
            gpui::size(px(size.0), px(size.1)),
        );
        let keep = shell.world_entry("Locations/Ashfall Keep.md", "location", "");
        let warden = shell.world_entry(
            "NPCs/Warden Ostrel.md",
            "npc",
            &format!("  status: alive\n  in: {{id: {keep}}}\n"),
        );
        // The Keep's Cellar is far down its note, so a link to it shows where it opens.
        let keep_file = shell.read_app(|app| {
            let campaign = app.campaigns.active_campaign().unwrap().path;
            campaign.join("Locations/Ashfall Keep.md")
        });
        let mut keep_words = std::fs::read_to_string(&keep_file).expect("the Keep's file");
        for at in 1..=60 {
            keep_words.push_str(&format!("\nThe hall's stone, line {at}.\n"));
        }
        keep_words.push_str("\n## Cellar\n\nSteps go down into the dark.\n");
        for at in 1..=60 {
            keep_words.push_str(&format!("\nThe cellar's stone, line {at}.\n"));
        }
        std::fs::write(&keep_file, keep_words).expect("the Keep's longer note");
        shell.reload_index(Some(warden));
        expect_fights(&mut shell);
        new_session_on_page(&mut shell, "The Crossing");
        set_plan_text(&mut shell, scenes);
        shell.click("Plan");
        // The scene's link finds its NPC, with its kind, status and place; Tonight counts the
        // four rows under it.
        let (count, scene) = shell.update(|root, _, _| {
            let index = root.app.lookup.index();
            super::super::with_plan(root, |sessions, _, book, plan| {
                let view = sessions.gv_plan(book, plan, index.as_deref());
                let scene = view.rows.iter().find_map(|(row, _)| match row {
                    crate::sessions::page::PlanRow::Scene(scene)
                        if scene.words.contains("Warden Ostrel") =>
                    {
                        Some((scene.detail.clone(), scene.not_found))
                    }
                    _ => None,
                });
                (sessions.gv_plan_count(book, plan, index.as_deref()), scene)
            })
            .expect("a plan")
        });
        assert_eq!(count, 4, "{name}: Tonight counts four rows");
        assert_eq!(
            scene,
            Some((Some("NPC · alive · Ashfall Keep".to_owned()), false)),
            "{name}: the scene's entry is found"
        );
        let folded = |shell: &mut Shell| {
            shell.update(|root, _, _| {
                let index = root.app.lookup.index();
                super::super::with_plan(root, |sessions, _, book, plan| {
                    sessions.gv_plan(book, plan, index.as_deref()).fold
                })
                .flatten()
            })
        };
        assert_eq!(folded(&mut shell), None, "{name}: the scenes fit the plan");
        if name == "1200x800" {
            let original = note_words(&mut shell);
            set_note(
                &mut shell,
                &original.replace("[[Shrine of Cinders]]", "[[Bridge Ambush]]"),
            );
            let second = crate::gui::kit::probe::unique_name(|name| {
                name.starts_with("id:plan-fight-open-") && name.ends_with("-1")
            })
            .expect("a second row for the same fight");
            shell.click(&second);
            let open = shell.update(|root, _, _| {
                let index = root.app.lookup.index();
                super::super::with_plan(root, |sessions, _, book, plan| {
                    sessions
                        .gv_plan(book, plan, index.as_deref())
                        .rows
                        .iter()
                        .filter_map(|(row, _)| {
                            if let crate::sessions::page::PlanRow::Fight(fight) = row {
                                Some(fight.open)
                            } else {
                                None
                            }
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap()
            });
            assert_eq!(open, [false, true]);
            shell.click(&second);
            set_note(&mut shell, &original);
        }
        // A lead wider than its slot lost its left edge to the plan's scroll mask.
        shell.expect_unclipped("Not done: Warden Ostrel");
        shell.expect_unclipped("Done: The miller is the informer");
        let fight = shell.target_starting("id:plan-fight-open-Encounters/Bridge Ambush.md-0");
        shell.expect_unclipped(&fight);
        let note = shell.expect_unclipped("Note text");
        let rules = crate::gui::kit::probe::find_all("Plan row rule");
        assert_eq!(rules.len(), 4);
        assert!(
            rules.iter().all(|rule| rule.right() == note.right()),
            "plan dividers reach the note edge"
        );
        shell.capture(&format!(
            "session-plan-scenes__01-scenes-in-the-plan__{name}"
        ));
        if name == "1200x800" {
            // A scene's link goes where its whole target says: a note at its heading, and a
            // Timeline event by its id.
            // An event of no session: the plan's rows stay as they are.
            let event = shell.update(|root, _, cx| {
                let id = root.app.timeline.add(crate::timeline::Kind::Day, None);
                cx.notify();
                id
            });
            let words = note_words(&mut shell);
            set_note(
                &mut shell,
                &words.replace(
                    "- [ ] [[Warden Ostrel]]\n- [x] The miller is the informer\n",
                    &format!(
                        "- [ ] **Down** the [[Ashfall Keep#Cellar|stairs]] with a [map](https://example.org)\n- [ ] Recall [[Timeline#^{event}|the oath]]\n"
                    ),
                ),
            );
            // The formatted note hides these plan lines while Plan is open.
            shell.expect_unclipped("map");
            assert!(shell.has_text(|words| words.contains("Down") && !words.contains("**")));
            shell.capture("session-plan-scenes__02-inline-words__1200x800");
            shell.expect_unclipped("stairs");
            shell.expect_unclipped("the oath");
            shell.click("stairs");
            let shown = shell.read(|root| {
                let crate::lookup::panel_view::Showing::Entry(at) = root.app.lookup.showing()
                else {
                    return None;
                };
                let index = root.app.lookup.index()?;
                index.items.get(at).map(|item| item.entry.id)
            });
            assert_eq!(shown, Some(keep), "the scene's link opens Ashfall Keep");
            // Lookup shows the note at its Cellar: the heading is in view, and no line above it.
            let texts = shell.texts();
            let cellar = texts.iter().any(|(words, _)| words == "Cellar");
            let above = texts
                .iter()
                .filter(|(words, bounds)| {
                    words.starts_with("The hall's stone") && bounds.size.height > px(0.0)
                })
                .count();
            assert!(
                cellar && above == 0,
                "the scene's link opens Ashfall Keep at its Cellar: heading shown {cellar}, \
                 {above} lines above it shown"
            );
            assert_ne!(
                shell.read(|root| root.app.timeline_page.selected.clone()),
                Some(event.clone()),
                "the event is not shown before its link is pressed"
            );
            shell.click("the oath");
            assert_eq!(
                shell.read(|root| (root.app.page, root.app.timeline_page.selected.clone())),
                (crate::Page::Timeline, Some(event)),
                "the scene's event link shows that event on the Timeline"
            );
            continue;
        }
        // By the fold step, the plan has a third scene.
        shell.replace_in_note(
            "- [x] The miller is the informer\n",
            "- [x] The miller is the informer\n- [ ] Pay the toll\n",
        );
        // More rows than the plan holds with its scenes: they fold, the next fight in view.
        for _ in 0..4 {
            shell.click_through(&["id:plan-add-more-button", "Day"]);
        }
        assert_eq!(
            folded(&mut shell),
            Some((3, true)),
            "{name}: the scenes give way to the rows"
        );
        let scene_rows = || {
            crate::gui::kit::probe::names()
                .iter()
                .filter(|name| name.starts_with("id:plan-scene-box-"))
                .count()
        };
        assert_eq!(scene_rows(), 0, "{name}: folded scenes draw no rows");
        shell.capture(&format!("session-plan-scenes__08-scenes-folded__{name}"));
        // `3 scenes` opens them in place, and closes them again.
        shell.click("3 scenes");
        assert_eq!(folded(&mut shell), Some((3, false)));
        assert_eq!(scene_rows(), 3, "the scenes show");
        shell.click("3 scenes");
        assert_eq!(folded(&mut shell), Some((3, true)));
        shell.click("Fold caret: 3 scenes");
        assert_eq!(scene_rows(), 3, "the caret also opens the scenes");
    }
}

/// After an add, the row after the new one scrolls into view above the plan's footer, so its action needs no extra gesture.
#[test]
fn plan_add_reveals_its_row() {
    let mut shell = Shell::sized("session-plan-reveal", Seed::Campaign, SMALL.0, SMALL.1);
    new_session_on_page(&mut shell, TITLE);
    shell.click("Plan");
    // A long plan: many days, made as the Timeline makes them, with no reveal of their own.
    shell.update_and_notify(|root| {
        let session = root.app.sessions.gv_selected();
        for _ in 0..12 {
            root.app.timeline.add(crate::timeline::Kind::Day, session);
        }
    });
    shell.click_through(&["Rest", "Add long rest to Timeline"]);
    let added = timeline_events(&mut shell).last().unwrap().id.clone();
    let row = shell
        .bounds(&format!("id:plan-event-{added}"))
        .expect("the new row is drawn");
    let undo = shell.expect_unclipped("Undo add Long rest");
    let strip = shell.expect_unclipped("Add a fight");
    assert!(
        strip.bottom() <= row.top(),
        "the Add strip stays above the last row"
    );
    assert!(
        row.top() >= px(0.0) && row.bottom() <= undo.top(),
        "the added row is in view above the footer: {row:?}, footer at {undo:?}"
    );
    shell.capture("session-plan-reveal__01-added-row-in-view__960x640");
    expect_fights(&mut shell);
    shell.click_through(&["Add a fight", "Shrine of Cinders"]);
    shell.expect_unclipped("More actions for Shrine of Cinders");
    shell.expect_unclipped("Undo add Shrine of Cinders");
    // An editor moves the encounter file between the picker and Start.
    let path = shell.read_app(|app| {
        app.campaigns
            .active_campaign()
            .unwrap()
            .path
            .join("Encounters/Shrine of Cinders.md")
    });
    let moved = path.with_extension("aside");
    std::fs::rename(&path, &moved).unwrap();
    shell.click("Start fight: Shrine of Cinders");
    assert_eq!(shell.page(), crate::Page::Sessions);
    shell.expect_unclipped("Open Encounters");
    std::fs::rename(&moved, &path).unwrap();
    shell.click("Open Encounters");
    assert_eq!(shell.page(), crate::Page::Encounters);
}

#[test]
fn a_sync_after_resuming_from_plan_stops_both_deletes() {
    use splat_encounters_ui::encounters::ListAction;
    use std::fs;
    let mut shell = Shell::new("plan-resume-sync", Seed::Campaign);
    new_session_on_page(&mut shell, TITLE);
    shell.click_through(&[
        "Plan",
        "Add a fight",
        "Bridge Ambush",
        "Resume fight: Bridge Ambush",
    ]);
    let path = shell.read_run(|run| run.path().unwrap().to_owned());
    shell.click("Pause fight");
    shell.close_if_asked();
    shell.click("Session");
    if !shell.has_target("Add a fight") {
        shell.click("Plan");
    }
    shell.click("More actions for Bridge Ambush");
    let target = shell.read_app(|app| app.encounters.saved_files().at(&path).unwrap().target());
    let original = fs::read(&path).unwrap();
    let copy = path.with_file_name("sync copy.json");
    fs::write(&copy, &original).unwrap();
    let expect_both = |site: &str| {
        assert_eq!(
            fs::read(&path).unwrap(),
            original,
            "{site} keeps the resumed fight"
        );
        assert_eq!(
            fs::read(&copy).unwrap(),
            original,
            "{site} keeps the restored copy"
        );
    };
    shell.click("Delete the saved run");
    assert!(
        shell.has_text(|words| words.contains("Several files")),
        "Plan explains the restored duplicate"
    );
    expect_both("Plan");
    // Dispatch the other host's command with the same row that was on screen before sync.
    let why = shell.update_app(|app| {
        let active = app.campaigns.active_campaign().unwrap();
        app.encounters.list_act(ListAction::Delete(target), &active);
        app.encounters.take_refusal().unwrap_or_default()
    });
    assert!(
        why.contains("Several files"),
        "Encounters explains the restored duplicate"
    );
    expect_both("Encounters");
}

/// The plan's rows change their order by keys, by the row menu and by a drag. Each move keeps
/// the record of its write: its Undo puts back the bytes (or the story order) from before, only
/// while the file holds what the move wrote. Part of `plan_add_and_undo`.
fn plan_order(shell: &mut Shell) {
    use crate::sessions::page::RowId;
    let read = |path: &std::path::Path| std::fs::read_to_string(path).expect("the note's file");
    let first = shell.selected_session().expect("the session");
    // Two items with one line, each with its own nested line; the Log holds the same line.
    let plan = "## Plan for tonight\n\n- [ ] Meet the ferryman\n- [ ] Cross the ford\n  - at dawn\n- [[Bridge Ambush]]\n- [ ] Cross the ford\n  - at dusk\n";
    let words = note_words(shell);
    set_note(
        shell,
        &words.replace("## Plan for tonight\n", plan).replace(
            "## What happened\n",
            "## What happened\n\n- [ ] Cross the ford\n",
        ),
    );
    shell.update_app(|app| app.sessions.flush());
    expect_fights(shell);
    let path = session_file(shell);
    let start = read(&path);
    let expect_file = |expected: &str, why: &str| {
        assert_eq!(read(&path), expected, "{why}");
    };
    assert!(start.contains(plan), "the plan as written: {start}");
    let (meet, dawn, bridge, dusk) = (
        "- [ ] Meet the ferryman\n",
        "- [ ] Cross the ford\n  - at dawn\n",
        "- [[Bridge Ambush]]\n",
        "- [ ] Cross the ford\n  - at dusk\n",
    );
    let order = |items: [&str; 4]| -> String {
        start.replacen(&format!("{meet}{dawn}{bridge}{dusk}"), &items.concat(), 1)
    };
    // A second session, with its own note: its rows are B, in another file.
    new_session(shell, "The Ford");
    let second = shell.selected_session().expect("the session");
    shell.replace_in_note(
        "## Plan for tonight\n",
        "## Plan for tonight\n\n- [ ] Pay the toll\n- [ ] Wake the miller\n",
    );
    shell.update_app(|app| app.sessions.flush());
    let second_path = session_file(shell);
    // Events of the first session around one of the second: A, X, B in story order.
    let (inn, river) = shell.update(|root, _, cx| {
        let book = &mut root.app.timeline;
        let mut add = |title: &str, session: uuid::Uuid| {
            let event = book.add(crate::timeline::Kind::ShortRest, Some(session));
            book.events_mut()
                .iter_mut()
                .find(|e| e.id == event)
                .expect("the event")
                .title = title.into();
            event
        };
        let events = (
            add("Rest at the inn", first),
            add("Rest on the road", second),
            add("Rest by the river", first),
        );
        book.touch();
        cx.notify();
        (events.0, events.2)
    });
    let open = |shell: &mut Shell, session: uuid::Uuid| {
        shell.choose_menu("Left panel view", "All sessions");
        shell.click(&format!("id:session-row-{session}"));
        shell.expect_unclipped("Add a fight");
    };
    open(shell, first);
    let focus_row = |shell: &mut Shell, row: RowId| {
        let handle = shell.read(|root| {
            root.pages
                .sessions
                .plan
                .row_focus
                .get(&row)
                .cloned()
                .expect("the row's focus")
        });
        let focus = handle.clone();
        shell.update(move |_, window, cx| focus.focus(window, cx));
        handle
    };
    let dusk_row = RowId::Item {
        line: "- [ ] Cross the ford".into(),
        nth: 1,
    };

    // A: Alt+Up on the second of two equal rows moves that one, with its nested line, and only
    // its bytes: the Log's line of the same words stays. The keyboard stays on it.
    let handle = focus_row(shell, dusk_row.clone());
    shell.press("alt-up");
    let after_a = order([meet, dawn, dusk, bridge]);
    expect_file(&after_a, "Alt+Up moved the focused row whole");
    assert!(
        shell.update(move |_, window, _| handle.is_focused(window)),
        "the keyboard stays on the moved row"
    );
    shell.expect_unclipped("Not done: Cross the ford · at dusk");
    // B, unrelated, in another file: a row of the second session moves by its menu.
    open(shell, second);
    let second_start = read(&second_path);
    shell.click_through(&["More actions for Wake the miller", "Move up"]);
    let after_b = read(&second_path);
    assert_ne!(after_b, second_start, "Move up moved the miller");
    // Undo of A puts back A's bytes; B's file keeps B.
    open(shell, first);
    shell.click("Undo move Cross the ford · at dusk");
    expect_file(&start, "Undo move put back the bytes from before");
    assert_eq!(read(&second_path), after_b, "B's move stays");
    // The Undo's button is gone: the keyboard goes to the row it moved back.
    let back = shell.read(|root| root.pages.sessions.plan.row_focus.get(&dusk_row).cloned());
    let back = back.expect("the row's focus");
    assert!(
        shell.update(move |_, window, _| back.is_focused(window)),
        "Undo move gives the keyboard to the row it moved back"
    );

    // Two moves in one note: the second ends the first's Undo, and its own Undo is exact.
    let handle = focus_row(shell, dusk_row.clone());
    shell.press("alt-up");
    let first_move = read(&path);
    drop(handle);
    shell.click_through(&["More actions for Meet the ferryman", "Move down"]);
    assert_eq!(read(&path), order([dawn, meet, dusk, bridge]));
    shell.expect_no_target(
        "Undo move Cross the ford · at dusk",
        "a later move of the same note ends the older Undo",
    );
    shell.click("Undo move Meet the ferryman");
    expect_file(&first_move, "the second Undo puts back its own bytes");

    shell.click("More actions for Cross the ford · at dusk");
    assert!(
        shell.shows_text("Includes 1 nested line"),
        "removal names the nested line"
    );
    shell.click("Remove from plan");
    expect_file(
        &first_move.replacen(dusk, "", 1),
        "only dusk and its instruction leave",
    );
    shell.click("Undo remove Cross the ford · at dusk");
    expect_file(&first_move, "Undo restores both items beside one another");

    // A reorder outside Splat that keeps every name: the Undo refuses, keeps the file, and
    // stays.
    shell.click_through(&["More actions for Meet the ferryman", "Move down"]);
    let moved = read(&path);
    assert_eq!(moved, order([dawn, meet, dusk, bridge]));
    let synced = order([dawn, meet, bridge, dusk]);
    std::fs::write(&path, &synced).expect("the outside edit");
    shell.update_and_notify(|root| root.app.sessions.check_files());
    shell.expect_no_target("Undo move Meet the ferryman", "the note changed since");
    expect_file(&synced, "the outside order stays");
    std::fs::write(&path, &start).expect("the plan as it was");
    shell.update_and_notify(|root| root.app.sessions.check_files());

    // A jump to another session (Lookup, a link) saves the note first; the list's rows wait
    // while a save failed, so they are not this path.
    let jump = |shell: &mut Shell, session: uuid::Uuid| {
        shell.update_and_notify(move |root| root.app.sessions.select(Some(session)));
    };
    let fail_move = |shell: &mut Shell| {
        shell.update_app(|app| app.sessions.gv_fail_note_writes(Some(28)));
        let _handle = focus_row(shell, dusk_row.clone());
        shell.press("alt-up");
    };
    // A move whose save failed is written when the DM opens another session; the draft that
    // made it is gone when the DM comes back. Its Undo puts back the bytes from before the move
    // at once: the move holds the record of the write that wrote it.
    fail_move(shell);
    shell.update_app(|app| app.sessions.gv_fail_note_writes(None));
    jump(shell, second);
    expect_file(
        &order([meet, dawn, dusk, bridge]),
        "the switch wrote the move",
    );
    open(shell, first);
    shell.click("Undo move Cross the ford · at dusk");
    expect_file(
        &start,
        "the Undo of a move written at a switch puts back the file's bytes",
    );
    // A move whose own save failed is written by Try to save again; its Undo then puts back the
    // file's bytes at once, as a move saved at once does.
    fail_move(shell);
    expect_file(&start, "the failed save wrote nothing");
    shell.update_app(|app| app.sessions.gv_fail_note_writes(None));
    shell.click("Try to save again");
    expect_file(
        &order([meet, dawn, dusk, bridge]),
        "Try to save again wrote the move",
    );
    shell.click("Undo move Cross the ford · at dusk");
    expect_file(
        &start,
        "the Undo of a move saved late puts back the file's bytes at once",
    );
    // Words typed after a move whose save failed end its Undo.
    fail_move(shell);
    shell.update_app(|app| app.sessions.gv_fail_note_writes(None));
    let typed = format!("{}Words typed after the move.\n", note_words(shell));
    set_note(shell, &typed);
    shell.update_app(|app| app.sessions.flush());
    let saved = read(&path);
    assert!(saved.contains("Words typed after the move."), "{saved}");
    shell.expect_no_target(
        "Undo move Cross the ford · at dusk",
        "words typed after the move end its Undo",
    );
    std::fs::write(&path, &start).expect("the plan as it was");
    shell.update_and_notify(|root| root.app.sessions.check_files());
    // Events A, X, B, with X of the other session: A down goes after B, and its Undo gives
    // back the whole story order.
    let story = |shell: &mut Shell| {
        shell.read_app(|app| {
            let events = app.timeline.events().iter();
            events.map(|event| event.id.clone()).collect::<Vec<_>>()
        })
    };
    let before = story(shell);
    shell.click_through(&["More actions for Rest at the inn", "Move down"]);
    let mut expected = before.clone();
    let at = expected.iter().position(|id| *id == inn).expect("the inn");
    let inn_id = expected.remove(at);
    let river_at = expected
        .iter()
        .position(|id| *id == river)
        .expect("the river");
    expected.insert(river_at + 1, inn_id);
    assert_eq!(story(shell), expected, "the inn went after the river");
    shell.click("Undo move Rest at the inn");
    assert_eq!(story(shell), before, "Undo move gave back the story order");

    // Where the DM takes a row with the mouse: its name (or first word), on the line of its menu
    // button.
    let grab = |shell: &mut Shell, name: &str| {
        let menu = shell
            .bounds(&format!("More actions for {name}"))
            .unwrap_or_else(|| panic!("the menu of {name}"));
        shell
            .unique_text(|text, at| {
                // A scene's words are laid out one by one: its first word.
                (text == name || name.starts_with(&format!("{text} ")))
                    && at.right() < menu.left()
                    && (f32::from(at.center().y) - f32::from(menu.center().y)).abs() < 16.0
            })
            .map(|(_, at)| at.center())
            .unwrap_or_else(|| panic!("the name of {name}: {:?}", shell.texts()))
    };
    // A drag held over a row marks where the row will land; Escape ends it, and nothing moves.
    let from = grab(shell, "Meet the ferryman");
    let to = grab(shell, "Bridge Ambush");
    shell.hold_and_move(from, to);
    assert!(
        shell.inspect(|cx| cx.has_active_drag()),
        "a press and a move on a row start a drag"
    );
    shell.capture("session-plan-add__01-row-drag__960x1080");
    shell.press("escape");
    assert!(
        !shell.inspect(|cx| cx.has_active_drag()),
        "Escape ends the drag"
    );
    shell.release(to);
    expect_file(&start, "a drag ended by Escape moves nothing");
    // A drop moves the row as the keys do, and its Undo puts it back.
    shell.drag(from, to);
    expect_file(
        &order([dawn, bridge, meet, dusk]),
        "the dropped scene takes the place of the row it was dropped on",
    );
    shell.click("Undo move Meet the ferryman");
    expect_file(&start, "Undo move put the dropped scene back");
    // An event dropped on a plan item lands nowhere.
    let before = story(shell);
    let from = grab(shell, "Rest at the inn");
    shell.drag(from, to);
    expect_file(&start, "an event does not land among the note's items");
    assert_eq!(
        story(shell),
        before,
        "the dropped event stayed where it was"
    );
    // An event the note links shows it is in the notes (the words' links, read once per change
    // of the words); an event it does not link keeps Add to notes.
    let before_link = read(&path);
    shell.click("Add to notes: Rest at the inn");
    shell.expect_unclipped("Undo add Rest at the inn");
    let note = note_handle(shell);
    let caret = shell.inspect(|cx| note.read(cx).selection.end);
    let draft = note_words(shell);
    assert!(
        draft[..caret].trim_end().ends_with("]]"),
        "the editor shows the inserted link"
    );
    assert_ne!(read(&path), before_link);
    shell.click("Undo add Rest at the inn");
    expect_file(&before_link, "the plan restores the exact note");
    shell.click("Add to notes: Rest at the inn");
    assert!(
        shell.bounds("Add to notes: Rest at the inn").is_none() && shell.shows_text("In notes"),
        "the linked event's row says it is in the notes: {:?}",
        shell.texts()
    );
    shell.expect_bounds(
        "Add to notes: Rest by the river",
        "an event the note does not link keeps Add to notes",
    );
    // The same for a link in a table's row (its bar written `\|`) and for a Markdown block link
    // to the Timeline.
    let words = note_words(shell);
    for (form, linked) in [
        (
            "a table row",
            format!("{words}\n| Event |\n| --- |\n| [[Timeline#^{river}\\|Rest]] |\n"),
        ),
        (
            "a Markdown block link",
            format!("{words}\nWe rested [by the river](Timeline.md#^{river}).\n"),
        ),
    ] {
        set_note(shell, &linked);
        assert!(
            shell.bounds("Add to notes: Rest by the river").is_none(),
            "an event linked in {form} says it is in the notes: {:?}",
            shell.texts()
        );
        set_note(shell, &words);
        assert!(shell.bounds("Add to notes: Rest by the river").is_some());
    }

    // A plan move replaces that event's Add. Both pages press the same Undo, and a
    // different event's location edit survives it.
    shell.click_through(&["Rest", "Add long rest to Timeline"]);
    let added = story(shell);
    let rest = added
        .iter()
        .find(|id| !before.contains(id))
        .unwrap()
        .clone();
    shell.expect_bounds("Undo add Long rest", "the plan just added the rest");
    let _focus = focus_row(shell, RowId::Event(rest.clone()));
    shell.press("alt-up");
    let moved = story(shell);
    assert_ne!(moved, added);
    shell.expect_no_target("Undo add Long rest", "the move replaces the rest’s Add");
    shell.expect_bounds("Undo move Long rest", "the plan shows the move");
    shell.click("Timeline");
    shell.click(&format!("id:timeline-row-{river}"));
    shell.type_in("Where", "South bank");
    shell.expect_unclipped("Undo move Long rest");
    shell.click("Undo move Long rest");
    assert_eq!(story(shell), added, "Timeline undoes the plan move");
    assert_eq!(
        shell.read_app(
            |app| app.timeline.events()[app.timeline.position(&river).unwrap()]
                .place
                .clone()
        ),
        "South bank"
    );
    shell.click("id:nav-Session");
    shell.expect_no_target("Undo move Long rest", "the plan has no second Undo");
    let _focus = focus_row(shell, RowId::Event(rest.clone()));
    shell.press("alt-up");
    assert_eq!(story(shell), moved);
    shell.expect_bounds("Undo move Long rest", "the new move can be undone");
    shell.click("Timeline");
    shell.click(&format!("id:timeline-row-{rest}"));
    shell.type_in("Where", "Mill");
    // Finish the Timeline write before the session-folder timer checks below.
    shell.press("ctrl-s");
    let path = shell.read_app(|app| app.timeline.path().unwrap().to_owned());
    let saved = crate::timeline::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(
        saved.iter().find(|event| event.id == rest).unwrap().place,
        "Mill"
    );
    assert_eq!(
        saved.iter().find(|event| event.id == river).unwrap().place,
        "South bank"
    );
    shell.click("id:nav-Session");
    shell.expect_no_target(
        "Undo move Long rest",
        "editing the moved event ends its Undo",
    );
    assert_eq!(story(shell), moved);
}

/// The plan's Add strip adds an event, and the footer's Undo takes it back; the plan's rows
/// change their order (`plan_order`).
#[test]
fn plan_add_and_undo() {
    let mut shell = Shell::sized("session-plan-add", Seed::Campaign, 960.0, 1080.0);
    new_session_on_page(&mut shell, TITLE);
    shell.click("Plan");
    let before = shell.event_count();
    shell.click_through(&["Rest", "Add long rest to Timeline"]);
    assert_eq!(shell.event_count(), before + 1);
    shell.click("Undo add Long rest");
    assert_eq!(
        shell.event_count(),
        before,
        "the footer's Undo takes the added event back"
    );
    plan_order(&mut shell);
    // A run list read again at once (a plan's Delete or its Undo reads it before the next
    // poll) reaches the plan in the same frame: its kept copy is not the old list. The saved
    // runs are read with the campaign's fights, so they are read first.
    expect_fights(&mut shell);
    shell.update(|root, _, _| {
        let campaign = root
            .app
            .campaigns
            .active_campaign()
            .expect("a campaign")
            .clone();
        let paths = |root: &mut crate::gui::SplatRoot| {
            super::super::with_plan(root, |_, _, _, plan| {
                plan.saved_runs
                    .iter()
                    .map(|run| run.path.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
        };
        let before = paths(root);
        let run = before.first().expect("the campaign's saved run").clone();
        let aside = campaign.path.join("Run kept aside.json");
        move_run_outside(&run, &aside);
        root.app.encounters.read_runs_again(&campaign);
        assert!(
            !paths(root).contains(&run),
            "the first plan after the list was read again has no deleted run"
        );
        move_run_outside(&aside, &run);
        root.app.encounters.read_runs_again(&campaign);
        assert!(
            paths(root).contains(&run),
            "the first plan after the list was read again has the restored run"
        );
    });
    // A quiet frame of the Session page copies no saved runs: the plan's inputs are made from
    // what the last frame kept, however many parts read the plan.
    super::super::SAVED_RUNS_COPIED.set(0);
    shell.update(|_, _, cx| cx.notify());
    assert_eq!(
        super::super::SAVED_RUNS_COPIED.get(),
        0,
        "a quiet frame copied the saved runs"
    );
    // A quiet frame reads no note's headings and walks no note's blocks: the plan, its rows'
    // places and road days, previews and the note's links are kept for the words. The plan
    // holds a link in a heading, a link line and a code block.
    set_plan_text(
        &mut shell,
        "### [[Bridge Ambush]] at dusk\n\n- [[Bridge Ambush]]\n\n```\n- [ ] An example\n```\n",
    );
    shell.update_app(|app| app.sessions.flush());
    shell.expect_index();
    // Close the section to give the draft its full height.
    shell.click("Plan");
    let note = note_handle(&mut shell);
    for source in [false, true] {
        if shell.inspect(|cx| note.is_source(cx)) != source {
            shell.click("id:session-source");
        }
        assert_eq!(shell.inspect(|cx| note.is_source(cx)), source);
        shell.settle();
        // The DM's own save, then the page's timers come due: the clock moves past the folder
        // scan (5 s), and so past the look at the disk (1 s). The folder's read followed the save
        // in its frame, and a read of the same bytes parses nothing, so the due frame parses no
        // file.
        let due = |shell: &mut Shell| {
            let parsed = crate::sessions::folder_read::files_parsed();
            shell.advance_clock(std::time::Duration::from_secs(5));
            shell.update(|_, _, cx| cx.notify());
            crate::sessions::folder_read::files_parsed() - parsed
        };
        // The timers come due once, so the folder's read holds every file the test changed
        // before (the book's own file, the plan's edit).
        due(&mut shell);
        let saved = format!("{}\nSaved (Source: {source}).\n", note_words(&mut shell));
        set_note(&mut shell, &saved);
        shell.update_app(|app| app.sessions.flush());
        assert_eq!(
            due(&mut shell),
            0,
            "the timers due after the DM's own save (Source: {source}) parse no file"
        );
        // More sessions, older than tonight's: the frame that finds them parses each once.
        let path = session_file(&mut shell);
        let folder = path.parent().expect("the session folder");
        let older = |numbers: std::ops::Range<u128>| {
            for number in numbers {
                std::fs::write(
                    folder.join(format!("Older {source} {number}.md")),
                    format!(
                        "---\nsession_id: {}\nsession_number: 1\nsession_title: Older {number}\n\
                         session_date: 2025-01-01\n---\n\n## What happened\n\nRain.\n",
                        uuid::Uuid::from_u128(9_000 + number + if source { 100 } else { 0 })
                    ),
                )
                .unwrap();
            }
        };
        for numbers in [0..10, 10..20] {
            older(numbers);
            assert_eq!(due(&mut shell), 10, "the scan parses each new session once");
            assert_eq!(due(&mut shell), 0, "a due scan parses no file");
        }
    }
}

#[test]
fn scene_undo_follows_its_session() {
    let mut shell = Shell::new("session-scene-undo", Seed::Campaign);
    new_session_on_page(&mut shell, "The crossing");
    let other = session_file(&mut shell);
    new_session(&mut shell, "The bell");
    let file = session_file(&mut shell);
    set_plan_text(
        &mut shell,
        "- [ ] Meet the ferryman\n- [ ] Stop the barges\n",
    );
    shell.press("ctrl-s");
    let before = std::fs::read(&file).unwrap();
    let draft = note_words(&mut shell);
    shell.click("Plan");
    let remove = |shell: &mut Shell| {
        shell.click_through(&["More actions for Meet the ferryman", "Remove from plan"]);
    };
    remove(&mut shell);
    shell.click("id:last-time-link");
    set_plan_text(&mut shell, "- [ ] Check the ferry\n");
    shell.press("ctrl-s");
    let edited = std::fs::read(&other).unwrap();
    shell.press("alt-left");
    let undo = "Undo remove Meet the ferryman";
    shell.click(undo);
    assert_eq!(
        (
            note_words(&mut shell),
            std::fs::read(&file).unwrap(),
            std::fs::read(other).unwrap()
        ),
        (draft, before, edited)
    );
    remove(&mut shell);
    let outside = std::fs::read_to_string(&file).unwrap() + "The tide turned.\n";
    std::fs::write(&file, &outside).unwrap();
    shell.click(undo);
    assert_eq!(std::fs::read_to_string(file).unwrap(), outside);
}

#[test]
fn scene_only_plan_layout() {
    let views = crate::gui::harness::layout(
        "session-scene-only",
        Seed::Campaign,
        |shell| {
            new_session_on_page(shell, "The water rises");
            let plan: String = (1..=20)
                .map(|i| {
                    let mark = if i < 12 { "x" } else { " " };
                    format!("- [{mark}] Check district {i}\n")
                })
                .collect();
            set_plan_text(shell, &plan);
            shell.click("Plan");
        },
        |shell| {
            shell.expect_unclipped("Not done: Check district 12");
            assert!(!shell.shows_text("Nothing planned yet."));
            let visible = shell.whole_rows("plan-scene-box-");
            if shell.size().height == px(640.) {
                shell.replace_in_note(
                    "## Plan for tonight\n",
                    "## Plan for tonight\n- [[Bridge Ambush]]\n",
                );
                shell.expect_unclipped("20 scenes");
                shell.expect_unclipped("More actions for Bridge Ambush");
            }
            visible
        },
    );
    assert!(views.minimum < views.narrow && views.compact < views.desktop);
    assert_eq!((views.desktop, views.tall, views.full_4k), (20, 20, 20));
}

/// A scene typed in the Scene field becomes a plan row; ticking it marks it done in the note.
#[test]
fn plan_scene_add_and_tick() {
    let mut shell = Shell::new("session-plan-scene", Seed::Campaign);
    shell.block_campaign_drafts();
    new_session_on_page(&mut shell, TITLE);
    shell.click("Plan");
    let first = shell.expect_unclipped("Add a fight");
    for action in ["Add a group", "Add a scene", "Rest", "More to add"] {
        let button = shell.expect_unclipped(action);
        assert_eq!(
            first.center().y,
            button.center().y,
            "{action} stays on the Add line"
        );
    }
    // On entering the plan, Enter opens the Add strip's Fight.
    shell.screen_reader();
    shell.press("enter");
    shell.expect_bounds("New encounter", "the keyboard is on the plan's Fight");
    assert_eq!(
        shell.accessible("Button", "New encounter")["description"],
        "Open Encounters to create a fight"
    );
    shell.press("escape");
    // Opening Plan gives Fight the keyboard at the minimum size too.
    let mut narrow = Shell::sized(
        "session-plan-scene-narrow",
        Seed::Campaign,
        SMALL.0,
        SMALL.1,
    );
    new_session_on_page(&mut narrow, TITLE);
    narrow.click("Plan");
    narrow.capture("session-plan-scene__00-created-narrow__960x640");
    narrow.press("enter");
    assert!(
        narrow.bounds("New encounter").is_some(),
        "at the narrow size too, the keyboard is on the plan's Fight: {:?}",
        crate::gui::kit::probe::names()
    );
    narrow.press("escape");
    // Two sessions can have identical unfinished scenes. A jump from the
    // second to the first must retire the second text field's Undo history.
    let first = narrow.read_app(|app| app.sessions.gv_selected().unwrap());
    narrow.type_in("Add a scene", "The bridge");
    new_session(&mut narrow, "The Ford");
    if !narrow.has_target("Add a scene") {
        narrow.click("Plan");
    }
    narrow.type_in("Add a scene", "The bridge");
    narrow.update_and_notify(move |root| root.app.sessions.select(Some(first)));
    narrow.click("id:plan-scene-field");
    narrow.press("ctrl-z");
    let scene = narrow.update(|root, _, _| {
        super::super::with_plan(root, |sessions, _, book, plan| {
            sessions.gv_plan(book, plan, None).scene_field.unwrap().1
        })
        .unwrap()
    });
    assert_eq!(scene, "The bridge", "each scene owns its text history");
    drop(narrow);
    // The Scene field takes the keyboard as it opens.
    shell.click("Add a scene");
    assert_eq!(
        shell.accessible("Button", "Add")["description"],
        "Type the scene first."
    );
    shell.press("enter");
    shell.expect_words("Type the scene first.");
    shell.type_text("Meet the ferryman");
    shell.press("escape");
    shell.expect_no_target(
        "Plan a scene: words, a person or a place",
        "Escape parks this scene",
    );
    shell.click("Add a scene");
    shell.click_through(&["Rest", "Plan short rest"]);
    let planned = note_words(&mut shell);
    assert!(planned.contains("- [ ] Short rest"));
    assert!(
        !planned.contains("Meet the ferryman"),
        "the unfinished scene stays in its field"
    );
    shell.click("Templates");
    assert!(
        !shell.update(|root, window, cx| root.should_close(window, cx)),
        "a scene waits for Add, even while Templates shows"
    );
    assert!(shell.bounds("Save and close").is_none());
    shell.click_through(&["Keep editing", "Plan a scene: words, a person or a place"]);
    shell.press("enter");
    assert!(note_words(&mut shell).contains("- [ ] Meet the ferryman"));
    let before = note_words(&mut shell);
    shell.click_through(&["More actions for Meet the ferryman", "Edit scene"]);
    shell.type_text("Ask about the boat");
    assert_eq!(
        note_words(&mut shell),
        before.replace("Meet the ferryman", "Ask about the boat")
    );
    shell.press("ctrl-z");
    assert_eq!(note_words(&mut shell), before);
    // The Scene field links a person or a place with the note editor's picker: a pick puts the
    // link after the words, and the scene's row links the note.
    shell.type_in("Add a scene", "Hunt the");
    shell.type_in("Link a note", "cinder wolf");
    shell.capture("session-plan-scenes__09-scene-link__1200x800");
    shell.press("enter");
    shell.click("Plan a scene: words, a person or a place");
    shell.press("enter");
    let words = note_words(&mut shell);
    assert!(
        words.contains("- [ ] Hunt the [[Cinder Wolf]]"),
        "the scene links the note: {words:?}"
    );
    let path = session_file(&mut shell);
    let read = || std::fs::read_to_string(&path).expect("the note's file");
    // An edit outside Splat a moment before is in the words that the tick changes: the tick
    // changes one character, and the outside words stay.
    let outside = read().replace(
        "- [ ] Meet the ferryman\n",
        "- [ ] Meet the ferryman\n- [ ] Pay the toll\n",
    );
    let campaign = shell.read_app(|app| app.campaigns.active_campaign().unwrap().path);
    let name = path
        .strip_prefix(&campaign)
        .expect("the note is in the campaign")
        .to_string_lossy()
        .into_owned();
    shell.outside_change_of(&name, outside.as_bytes(), |root| {
        root.app
            .sessions
            .gv_note_snapshot()
            .is_some_and(|note| note.words.contains("- [ ] Pay the toll"))
    });
    // The scene's box, as the DM presses it: found by its name at the press, open or done.
    let tick = |shell: &mut Shell| {
        let name = crate::gui::kit::probe::unique_name(|name| {
            name == "Not done: Meet the ferryman" || name == "Done: Meet the ferryman"
        })
        .expect("the scene's box");
        shell.click(&name);
    };
    tick(&mut shell);
    assert!(note_words(&mut shell).contains("- [x] Meet the ferryman"));
    let ticked = read();
    assert_eq!(ticked, outside.replace("- [ ] Meet the", "- [x] Meet the"));
    // A tick is its own Undo.
    tick(&mut shell);
    assert_eq!(read(), outside, "a second tick takes the first back");
    // B9: a press on the box in the drawn note changes the same byte, saves as any edit does, the
    // plan shows it, and Ctrl+Z puts the byte back. Each box's name says its line.
    shell.expect_no_target(
        "Open task: Pay the toll",
        "the formatted note omits the plan shown beside it",
    );
    shell.click("id:session-source");
    shell.expect_bounds(
        "Open task: Pay the toll",
        "the drawn note shows the outside line's box",
    );
    shell.click("Open task: Meet the ferryman");
    assert!(note_words(&mut shell).contains("- [x] Meet the ferryman"));
    assert!(
        crate::gui::kit::probe::names()
            .iter()
            .any(|name| name == "Done: Meet the ferryman"),
        "the plan shows the box done"
    );
    shell.press("ctrl-s");
    assert_eq!(read(), ticked, "the same words as the plan's own tick");
    shell.focus_note();
    shell.press("ctrl-z");
    shell.expect_in_note("- [ ] Meet the ferryman", "Ctrl+Z put the byte back");
    shell.press("ctrl-s");
    assert_eq!(read(), outside);
    shell.click("id:session-source");
    // A: `Remove from plan` takes the scene's line out of the note file at once.
    shell.click_through(&["More actions for Meet the ferryman", "Remove from plan"]);
    assert_eq!(
        read(),
        outside.replace("- [ ] Meet the ferryman\n", ""),
        "the removed scene's line, and only it, left the note"
    );
    // T4: an act with its result line and `Undo remove` owns its Undo alone: Ctrl+Z in the note
    // takes back neither the removal nor anything before it.
    let removed = note_words(&mut shell);
    shell.focus_note();
    shell.undo_to_note(&removed, "Ctrl+Z leaves an act's words to its own Undo");
    // B: unrelated acts. A long rest is added, and a fight of tonight begins; the DM leaves
    // the page and comes back. A's `Undo remove` stays in reach (W6-D1).
    let events = shell.event_count();
    shell.click_through(&["Rest", "Add long rest to Timeline"]);
    assert_eq!(shell.event_count(), events + 1);
    let fight = shell.update(|root, _, cx| {
        let session = root.app.sessions.gv_selected();
        let book = &mut root.app.timeline;
        let fight = book.add(crate::timeline::Kind::Encounter, session);
        let event = book
            .events_mut()
            .iter_mut()
            .find(|e| e.id == fight)
            .expect("the fight");
        event.title = "Ford".into();
        event.run = Some(uuid::Uuid::from_u128(7));
        book.touch();
        cx.notify();
        fight
    });
    shell.click_through(&["id:nav-Timeline", "id:nav-Session"]);
    // Undo of A puts back the scene alone: the file is as it was before the removal, with the
    // outside words, and B's events stay on the Timeline.
    shell.click("Undo remove Meet the ferryman");
    assert_eq!(read(), outside, "Undo remove puts back only the scene");
    assert!(
        shell.read_app(|app| app.timeline.events().iter().any(|e| e.id == fight)),
        "the fight stays"
    );
    assert_eq!(shell.event_count(), events + 2, "B's events stayed");
    // Words shown on one line of the page: a scene's words are laid out one by one, so the
    // texts at one height are read left to right.
    let shown = |shell: &mut Shell, words: &str| {
        shell.settle();
        let mut texts = shell.texts();
        texts.sort_by(|(_, a), (_, b)| {
            (f32::from(a.top()).round(), f32::from(a.left()))
                .partial_cmp(&(f32::from(b.top()).round(), f32::from(b.left())))
                .expect("a place")
        });
        let mut lines: Vec<(f32, String)> = Vec::new();
        for (text, at) in texts {
            let top = f32::from(at.top()).round();
            match lines.last_mut() {
                Some((y, line)) if *y == top => {
                    line.push(' ');
                    line.push_str(&text);
                }
                _ => lines.push((top, text)),
            }
        }
        lines.iter().any(|(_, line)| line.contains(words))
    };
    // Scenes follow the disk: an outside edit of the note, and the next look at the disk, change
    // the plan's scenes with no act.
    assert!(!shown(&mut shell, "Cross at dawn"));
    let with_scene = read().replace(
        "- [ ] Meet the ferryman\n",
        "- [ ] Meet the ferryman\n- [ ] Cross at dawn\n",
    );
    std::fs::write(&path, &with_scene).expect("the outside edit");
    shell.update_and_notify(|root| root.app.sessions.check_files());
    assert!(
        shown(&mut shell, "Cross at dawn"),
        "the outside edit's scene is in the plan: {:?}",
        shell.texts()
    );
    // A failed save of a scene act says so, and the tick waits in the draft; the file keeps its
    // words until a save holds.
    shell.update_app(|app| app.sessions.gv_fail_note_writes(Some(28)));
    tick(&mut shell);
    assert_eq!(read(), with_scene, "the failed write changed nothing");
    shell.expect_in_note("- [x] Meet the ferryman", "the tick waits in the draft");
    assert!(
        shown(
            &mut shell,
            "The note of Session 1: Ash on the Road was not saved. Disk is full. Free some space on the disk, then try again."
        ),
        "the failed save says so: {:?}",
        shell.texts()
    );
    shell.press("ctrl-\\");
    // The open session's row ends with the draft mark while its work waits.
    let id = shell.selected_session().expect("the open session");
    let row = format!("id:session-row-{id}");
    let row = shell.bounds(&row).expect("the open session's row");
    let mark = shell.bounds("Unsaved").expect("the row's draft mark");
    assert!(
        row.contains(&mark.center()),
        "the draft mark is on the open session's row"
    );
    shell.update_app(|app| app.sessions.gv_fail_note_writes(None));
    shell.click("Try to save again");
    shell.expect_no_target("Unsaved", "a saved note's row has no draft mark");
    shell.expect_unclipped("Add a scene");
    let ticked = with_scene.replace("- [ ] Meet the", "- [x] Meet the");
    assert_eq!(read(), ticked, "the save holds the tick");
    assert!(
        !shown(&mut shell, "was not ticked"),
        "a saved tick still shows a refusal: {:?}",
        shell.texts()
    );
    // Unsaved typed words and a changed file: the act changes nothing and says why.
    let typed = format!("{}Words being typed.\n", note_words(&mut shell));
    set_note(&mut shell, &typed);
    let changed = read().replace("## What happened", "## What happened\n\nObsidian");
    std::fs::write(&path, &changed).expect("the outside edit");
    tick(&mut shell);
    assert_eq!(read(), changed, "the refused act wrote nothing");
    let refusal = "The scene “Meet the ferryman” was not unticked in Session 1: Ash on the Road. \
                   The session note has unsaved words, and its file changed on disk. Choose \
                   which words to keep in the session note first.";
    assert!(
        shown(&mut shell, refusal),
        "the refusal says why: {:?}",
        shell.texts()
    );
}

/// Gap 1 of the port: an open Travel row of the plan shows its encounter
/// checks under it, as the Timeline does: `Roll for encounters` from the row's menu, How long
/// with its range, a roll and its result with Undo, a typed roll, and a result's
/// `Plan “<name>”`, which adds the fight to tonight's plan.
#[test]
fn travel_checks_in_the_plan() {
    let mut shell = Shell::new("travel-checks-plan", Seed::World);
    shell.update_app(|app| {
        let campaign = app.campaigns.active_campaign().unwrap();
        std::fs::write(
            campaign.path.join("Road.md"),
            crate::gui::pages::timeline::tests::ROAD,
        )
        .unwrap();
        app.lookup.refresh();
    });
    expect_fights(&mut shell);
    new_session_on_page(&mut shell, "The Crossing");
    plan_travel_on_new_day(&mut shell);
    let journey = timeline_events(&mut shell).last().unwrap().id.clone();
    let event = |shell: &mut Shell| {
        timeline_events(shell)
            .into_iter()
            .find(|event| event.id == journey)
            .unwrap()
    };
    shell.expect_no_target(
        "Enter a roll for Day 1",
        "a Travel row shows no checks until the DM asks",
    );
    shell.click("Roll for encounters");
    assert!(event(&mut shell).checks_table.is_some(), "the block shows");
    // How long has the keyboard while the journey has no length.
    shell.type_text("2");
    assert_eq!(
        shell.read(|root| event_of(root, &journey).duration.clone()),
        "2",
        "How long takes the keyboard"
    );
    // The app restarts here, which ends the page's results (`Travel added`, the checks' start). The
    // event holds the block through the restart, with no table chosen yet.
    let mut shell = shell.reopen("travel-checks-plan");
    shell.click_through(&["Session", "Plan"]);
    assert!(
        !crate::gui::kit::probe::names()
            .iter()
            .any(|name| name.starts_with("Undo add")),
        "the Add's result ended with the restart"
    );
    shell.click("Travel");
    assert_eq!(
        event(&mut shell).checks_table.as_deref(),
        Some(""),
        "the journey's checks wait for a table after a restart"
    );
    shell.click(&format!("id:plan-checks-{journey}-table-button"));
    shell.click("On the road");
    assert_eq!(event(&mut shell).checks_table.as_deref(), Some("road"));
    shell.click("Undo change to table");
    assert_eq!(event(&mut shell).checks_table.as_deref(), Some(""));
    shell.click(&format!("id:plan-checks-{journey}-table-button"));
    shell.click("On the road");
    assert_eq!(event(&mut shell).checks_table.as_deref(), Some("road"));
    // The journey takes its length on Enter, and the block has a line a day.
    shell.click("How long");
    shell.press("end");
    shell.type_text(" days");
    shell.press("enter");
    assert_eq!(event(&mut shell).duration, "2 days");
    shell.expect_bounds("Enter a roll for Day 2", "a line for each day");
    // A roll, its result with Undo, and the Undo.
    shell.click(&format!("id:plan-checks-{journey}-roll-0"));
    assert_eq!(event(&mut shell).checks.len(), 1, "one check rolled");
    shell.click("Undo roll 1 travel check");
    assert!(
        event(&mut shell).checks.is_empty(),
        "Undo takes the roll back"
    );
    // Day 1 rolled, Day 2 a player's 16, which the plan can take.
    shell.click(&format!("id:plan-checks-{journey}-roll-0"));
    shell.type_in("Enter a roll for Day 2", "16");
    shell.press("enter");
    assert_eq!(event(&mut shell).checks.len(), 2, "both days have a result");
    assert!(shell.has_target("Plan “Bridge Ambush”"));
    // The acts on the open row keep the plan where it was, as a reveal of the row's own line does:
    // Tonight, the Add strip and Day 1 stay in view.
    assert_eq!(
        shell.read(|root| root.pages.sessions.plan.scroll.offset().y),
        px(0.0),
        "the plan is not scrolled to the open row's top"
    );
    shell.capture("travel-checks__01-travel-checks-rolled__1200x800");
    shell.click_through(&["Clear the check for Day 2", "Clear the check for Day 1"]);
    assert!(
        event(&mut shell).checks.is_empty(),
        "Clear takes each result off"
    );
    // A player's roll, typed: the toll gang, which the plan can take.
    shell.type_in("Enter a roll for Day 2", "19");
    shell.press("enter");
    assert_eq!(
        event(&mut shell).checks.len(),
        1,
        "the typed roll is a result"
    );
    shell.click("Plan “Shrine of Cinders”");
    shell.expect_in_note("[[Shrine of Cinders]]", "the plan line is in the note");
    // Its row says the day it is played on, from the journey's check (W5-D1).
    let day = shell.update(|root, _, _| {
        let index = root.app.lookup.index();
        super::super::with_plan(root, |sessions, _, book, plan| {
            sessions
                .gv_plan(book, plan, index.as_deref())
                .rows
                .into_iter()
                .find_map(|(row, _)| match row {
                    crate::sessions::page::PlanRow::Fight(fight)
                        if fight.name == "Shrine of Cinders" =>
                    {
                        let second = match fight.second(false) {
                            crate::sessions::page::SecondLine::Words { words, .. } => words,
                            crate::sessions::page::SecondLine::State(state) => state.to_owned(),
                        };
                        Some((fight.day, second))
                    }
                    _ => None,
                })
        })
        .flatten()
    });
    let (day, second) = day.expect("the fight's row");
    assert_eq!(day.as_deref(), Some("Day 2 · Travel"));
    // The plan rows' one order: the day first, then the fight's own facts.
    assert!(
        second.starts_with("Day 2 · Travel · "),
        "the day starts the second line: {second:?}"
    );
    shell.capture("travel-checks-plan__04-plan-answer-in-session-plan__1200x800");
    // A press on a drawn note link opens its note in Lookup, with or without an alias.
    // A web link does not go to Lookup.
    set_note(
        &mut shell,
        "First line.\n\nVisit [[Verori|the rookery]], then [[Verori]] or [the site](https://example.com).\n\nLast line.",
    );
    // The caret in the last line, so the links are drawn before the open block.
    shell.set_note_caret(usize::MAX);
    let close = |shell: &mut Shell| {
        shell.update_and_notify(|root| {
            root.app.lookup.open = false;
        });
    };
    // R1: a held link follows only at its release in the document it was pressed in: not just
    // off the link, not after a load of other words.
    let original = note_words(&mut shell);
    for case in ["just off", "other words"] {
        use crate::gui::harness::MouseInput::{Down, Move, Up};
        let link = shell.expect_bounds("the rookery", "the drawn link");
        let at = gpui::point(link.right() - gpui::px(1.0), link.center().y);
        let none = gpui::Modifiers::default();
        shell.mouse(Down, at, none);
        let release = match case {
            "just off" => gpui::point(at.x + gpui::px(2.0), at.y),
            _ => {
                load_note(
                    &mut shell,
                    &original.replace("[[Verori|", "[[Shrine of Cinders|"),
                );
                shell.wait(std::time::Duration::from_millis(250));
                at
            }
        };
        shell.mouse(Move, release, none);
        shell.mouse(Up, release, none);
        assert!(!shell.lookup_open(), "R1: a held link, {case}");
        if shell.lookup_open() {
            close(&mut shell);
        }
        load_note(&mut shell, &original);
        shell.set_note_caret(usize::MAX);
    }
    for words in ["the rookery", "Verori"] {
        shell.click(words);
        assert!(shell.lookup_open(), "a press on {words:?} opens its note");
        close(&mut shell);
    }
    shell.click("the site");
    assert!(!shell.lookup_open(), "a web link does not go to Lookup");
    shell.click_through(&["id:session-source", "the rookery"]);
    assert!(
        shell.lookup_open(),
        "the link still opens its note with source on"
    );
    close(&mut shell);
    shell.click("the site");
    assert!(!shell.lookup_open(), "a web link still goes outside Lookup");
    shell.click("id:session-source");
    // The editor and plan use the same link rule (`Destination::of_link`). A Timeline link
    // shows that event on the Timeline, in any case.
    let event = shell.update(|root, _, cx| {
        let id = root.app.timeline.add(crate::timeline::Kind::Day, None);
        cx.notify();
        id
    });
    set_note(
        &mut shell,
        &format!("First line.\n\nRecall [[timeline#^{event}|the oath]].\n\nLast line."),
    );
    shell.set_note_caret(usize::MAX);
    shell.click("the oath");
    assert_eq!(
        shell.read(|root| (root.app.page, root.app.timeline_page.selected.clone())),
        (crate::Page::Timeline, Some(event)),
        "a press on an event's link shows that event on the Timeline"
    );
    shell.click("Session");
    // S6: a reference link whose definition is in another block works drawn, by Ctrl+click in
    // its source, and by Ctrl+Enter with the caret in it; Ctrl+Enter elsewhere does nothing and
    // adds no line.
    new_session(&mut shell, "Evening at the pine gate");
    let words = "First line.\n\nFollow [the moss trail][gate].\n\n[gate]: <splat-note:Verori>\n\nLast line.";
    set_note(&mut shell, words);
    shell.set_note_caret(0);
    shell.click("the moss trail");
    assert!(shell.lookup_open(), "the drawn reference link works");
    close(&mut shell);
    let at = words.find("moss trail").unwrap() + 2;
    let note = shell.focus_note_at(at);
    let spot = shell
        .update(move |_, _, cx| note.bounds_at(at, cx))
        .unwrap();
    let key = gpui::Modifiers {
        control: true,
        ..Default::default()
    };
    let p = spot.center();
    let q = gpui::point(p.x + gpui::px(1.0), p.y);
    shell.mouse(crate::gui::harness::MouseInput::Down, p, key);
    shell.mouse(crate::gui::harness::MouseInput::Move, q, key);
    shell.mouse(crate::gui::harness::MouseInput::Up, q, key);
    assert!(
        shell.lookup_open(),
        "the same link works by Ctrl+click in source"
    );
    close(&mut shell);
    shell.focus_note_at(at);
    shell.press("ctrl-enter");
    assert!(
        shell.lookup_open(),
        "Ctrl+Enter in the link's source follows it"
    );
    shell.type_text("x");
    let mut edited = words.to_owned();
    edited.insert(at, 'x');
    shell.expect_note(&edited, "the next word stays in the draft");
    shell.press("ctrl-z");
    assert_eq!(note_words(&mut shell), words);
    close(&mut shell);
    shell.focus_note_at(2);
    shell.press("ctrl-enter");
    assert!(
        !shell.lookup_open(),
        "Ctrl+Enter outside a link follows nothing"
    );
    shell.expect_note(words, "Ctrl+Enter adds no line");
    // T5: in the Notes panel, Ctrl+Enter resolves a link against the whole note (its reference above What happened).
    {
        new_session_on_page(&mut shell, "The alder gate");
        let words =
            "[gate]: <splat-note:Verori>\n\n## What happened\n\nFollow [the alder trail][gate].";
        set_note(&mut shell, words);
        shell.click("Timeline");
        shell.press("ctrl-j");
        shell.update(|root, window, cx| {
            let note = panel_note_handle(root);
            let read = note.read(cx);
            let at = read.words.find("alder trail").unwrap() + 2;
            // The reference lies above the panel's window: not drawn there.
            let reference = read.words.find("splat-note:Verori").unwrap();
            assert!(reference < note.window(cx).start);
            note.set_caret(at, window, cx);
            note.focus(window, cx);
        });
        shell.press("ctrl-enter");
        assert!(
            shell.lookup_open(),
            "panel link resolves against its session note"
        );
        close(&mut shell);
        shell.expect_bounds("Note text", "the panel is visible");
        let at = shell.update(|root, window, cx| {
            let note = panel_note_handle(root);
            let at = note.read(cx).words.find("alder trail").unwrap() + 2;
            note.set_caret(at, window, cx);
            note.focus(window, cx);
            at
        });
        let panel = shell.read(panel_note_handle);
        let target = shell.inspect(|cx| panel.bounds_at(at, cx)).unwrap();
        shell.click_at_with(
            target.center(),
            gpui::Modifiers {
                control: true,
                ..Default::default()
            },
        );
        assert!(
            shell.lookup_open(),
            "Ctrl+click follows the panel source link"
        );
        close(&mut shell);
        shell.update(|root, window, cx| {
            let note = panel_note_handle(root);
            note.set_caret(0, window, cx);
            note.focus(window, cx);
        });
        shell.expect_bounds("Note text", "the panel is visible");
        let panel = shell.read(panel_note_handle);
        let point = shell
            .inspect(|cx| panel.drawn_point(at, cx))
            .expect("the source byte in the drawn reference");
        shell.click_at(gpui::point(
            point.x,
            point.y + crate::gui::theme::Type::Prose.line_px() / 2.0,
        ));
        assert!(
            shell.lookup_open(),
            "the drawn panel link follows its reference above the window"
        );
    }
}

fn fight_copy(words: &str, name: &str) -> String {
    words
        .lines()
        .map(|line| {
            if line.starts_with("splat_id:") {
                format!("splat_id: {}", uuid::Uuid::new_v4())
            } else {
                line.replace("Bridge Ambush", name)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Copies of the campaign's `Bridge Ambush` named `Fight 1` to `Fight {count}`, each with its
/// own id, read again at once: the Fight menu then lists more than `FIGHT_SEARCH_FROM`.
fn more_fights(shell: &mut Shell, count: usize) {
    shell.update_app(|app| {
        let active = app.campaigns.active_campaign().unwrap().clone();
        let folder = active.path.join("Encounters");
        let words = std::fs::read_to_string(folder.join("Bridge Ambush.md")).unwrap();
        for at in 1..=count {
            let name = format!("Fight {at}");
            let copy = fight_copy(&words, &name);
            std::fs::write(folder.join(format!("{name}.md")), copy).unwrap();
        }
        let modules = app.campaigns.modules().to_vec();
        app.encounters.refresh_now(&active, &modules);
    });
}

/// A short plan leaves the rest of the page to the editor. Its menu can cross
/// that boundary without moving the note or covering a splitter.
#[test]
fn plan_add_menu_layout() {
    let menu_frame = |shell: &mut Shell, view, item: gpui::Bounds<gpui::Pixels>| {
        let frame = crate::gui::kit::probe::layout::menu_bounds().expect("the open Plan menu");
        assert!(frame.contains(&item.center()), "{item:?} in {frame:?}");
        let handle = shell.read(|root| super::super::note::handle(root, view).expect("the editor"));
        let column = shell.inspect(|cx| handle.scroll(cx).bounds());
        let lane = column.right() - crate::gui::theme::SCROLL_BAR_WIDTH;
        assert!(
            frame.right() <= lane,
            "the whole menu {frame:?} must stay clear of the scroll bar in {column:?}"
        );
        frame
    };
    let views = crate::gui::harness::layout(
        "session-plan-add-menu",
        Seed::Campaign,
        |shell| {
            new_session_on_page(shell, TITLE);
            more_fights(shell, 9);
            set_note(
                shell,
                &long_note("## Plan for tonight\n\n- [[Bridge Ambush]]\n\n## What happened\n"),
            );
            shell.click_through(&["Plan", "Add a fight"]);
        },
        |shell| {
            let size = shell.size();
            let dims = format!("{}x{}", f32::from(size.width), f32::from(size.height));
            let note = shell.expect_unclipped("Note text");
            shell.expect_unclipped("Find a fight");
            let row = shell.expect_unclipped("Fight 6");
            let menu = menu_frame(shell, super::super::NoteView::Page, row);
            if size.width >= px(1920.) {
                assert!(menu.right() < note.left(), "the plan uses its own column");
                assert!(shell.expect_unclipped("Add a fight").right() < note.left());
            } else {
                assert!(shell.expect_unclipped("Add a fight").bottom() < note.top());
            }
            assert!(
                row.bottom() > note.top(),
                "the menu has room below a one-row plan"
            );
            shell.press("escape");
            assert_eq!(shell.expect_unclipped("Note text"), note);
            // The Add strip and an object row use the same square, even next to a wide editor.
            let side = crate::gui::theme::Density::Read.control();
            for trigger in ["More to add", "More actions for Bridge Ambush"] {
                assert_eq!(
                    shell.expect_unclipped(trigger).size,
                    gpui::size(side, side),
                    "overflow trigger {trigger} at {dims}"
                );
            }
            shell.click("Rest");
            shell.expect_unclipped("Plan short rest");
            shell.expect_unclipped("Rest party (long, full HP)");
            shell.press("escape");
            shell.choose_menu("Left panel view", "Editor");
            shell.click("Add a fight");
            shell.capture(&format!("session-plan-add-menu__paired__{dims}"));
            let split = shell.expect_unclipped("Resize sessions column");
            let left = shell.expect_unclipped("Left note text");
            let row = shell.expect_unclipped("Fight 6");
            menu_frame(shell, super::super::NoteView::Left, row);
            assert!(row.right() < split.left() && row.bottom() > left.top());
            shell.press("escape");
            let before = note_words(shell);
            let file = session_file(shell);
            shell.update_app(|app| app.sessions.flush());
            let bytes = std::fs::read(&file).unwrap();
            shell.click("More actions for Bridge Ambush");
            let edit = shell.expect_unclipped("Edit encounter");
            let remove = shell.expect_unclipped("Remove from plan");
            let frame = menu_frame(shell, super::super::NoteView::Page, edit);
            assert!(frame.left() > split.right(), "{frame:?} over {split:?}");
            assert!(edit.bottom() <= remove.top());
            assert!(
                edit.left() > split.right() && remove.left() > split.right(),
                "row actions stay over the right editor"
            );
            shell.capture(&format!("session-plan-add-menu__fight-actions__{dims}"));
            shell.click("Remove from plan");
            let undo = shell.expect_unclipped("Undo remove Bridge Ambush");
            let after = shell.expect_unclipped("Left note text");
            assert!(
                undo.bottom() <= after.top(),
                "Undo stays clear of the editor"
            );
            assert!(
                after.top() <= left.top() + crate::gui::theme::S,
                "an empty plan gives the space back: {after:?} after {left:?}"
            );
            shell.expect_no_target("More actions for Bridge Ambush", "the row left the plan");
            shell.capture(&format!("session-plan-add-menu__removed__{dims}"));
            assert_eq!(
                note_words(shell),
                before.replace("- [[Bridge Ambush]]\n", "")
            );
            assert_ne!(std::fs::read(&file).unwrap(), bytes);
            let events = timeline_events(shell).len();
            shell.click_through(&["More to add", "Day", "Undo remove Bridge Ambush"]);
            shell.expect_no_target("Undo remove Bridge Ambush", "Undo ends its result");
            shell.expect_unclipped("More actions for Bridge Ambush");
            assert_eq!(note_words(shell), before);
            assert_eq!(std::fs::read(&file).unwrap(), bytes);
            assert_eq!(
                timeline_events(shell).len(),
                events + 1,
                "the new day stays"
            );
            left.size
        },
    );
    assert!(views.narrow.height > views.minimum.height);
    assert!(views.desktop.height > views.compact.height);
    assert!(views.tall.height > views.desktop.height);
    assert!(views.desktop.width > views.narrow.width);
    assert!(views.full_4k.width >= views.tall.width);
}

/// The plan's Fight menu: a search shows only once the campaign has more
/// than `FIGHT_SEARCH_FROM` fights, takes the keyboard as the menu opens, and lists the fights
/// that hold its words; a chosen fight joins the plan and the search empties.
#[test]
fn plan_fight_picker_search() {
    let mut shell = Shell::new("session-plan", Seed::Campaign);
    new_session_on_page(&mut shell, TITLE);
    shell.click("Plan");
    expect_fights(&mut shell);
    // The picker's work, counted from before an open: an open searches once, and a settled
    // redraw with the menu open searches nothing and asks only for the rows in view. Two
    // fights, then eleven.
    let work = || {
        use splat_content::matching::choices::{ROWS_GIVEN, SEARCHES};
        (SEARCHES.get(), ROWS_GIVEN.get())
    };
    let open_and_redraw = |shell: &mut Shell| {
        let start = work();
        shell.click("id:plan-add-fight-button");
        let opened = work();
        shell.update(|_, _, cx| cx.notify());
        let redrawn = work();
        let (searches, rows) = (redrawn.0 - opened.0, redrawn.1 - opened.1);
        assert_eq!(
            (opened.0 - start.0, searches),
            (1, 0),
            "an open searches once, a redraw not at all (open, redraw)"
        );
        assert!(
            rows <= 6 * (crate::gui::kit::picker::PAGE + 1),
            "a redraw asks only for the rows in view: {rows}"
        );
    };
    open_and_redraw(&mut shell);
    assert!(shell.has_target("Bridge Ambush"));
    shell.expect_no_target("Find a fight", "two fights need no search");
    shell.press("escape");
    more_fights(&mut shell, 9);
    open_and_redraw(&mut shell);
    shell.expect_bounds("Find a fight", "eleven fights get a search");
    // #979: the list is one Tab stop with one active row. Down in the search makes the first
    // row active; Tab moves to the list (not to a row), End brings the last row into view, and
    // Enter chooses the active row.
    let last = "Shrine of Cinders";
    shell.expect_no_target(last, "the last row is out of view at first");
    shell.press("down tab end");
    let (list, shown) = (
        shell.expect_bounds("Fights choices", "the list"),
        shell.expect_bounds(last, "End brings the last row into view"),
    );
    assert!(
        shown.top() >= list.top() && shown.bottom() <= list.bottom(),
        "the last row is whole in view: {shown:?} {list:?}"
    );
    // The menu is a popover, whose Up and Down walk its stops; in its list they are the list's:
    // Up makes the row before active, and the keyboard stays in the list.
    shell.press("up enter");
    let words = note_words(&mut shell);
    assert!(
        words.contains("Fight 9") && !words.contains("Shrine of Cinders"),
        "Up in the list makes the row before active, and Enter chooses it: {words}"
    );
    shell.type_in("id:plan-add-fight-button", "fight 7");
    shell.expect_unclipped("Fight 7");
    assert!(!shell.has_target("Fight 1"));
    assert!(!shell.has_target("Bridge Ambush"));
    shell.capture("session-plan__02-plan-fight-picker-search__1200x800");
    let path = session_file(&mut shell);
    let before_pick = std::fs::read(&path).unwrap();
    shell.click("Fight 7");
    shell.expect_unclipped("More actions for Fight 7");
    shell.click("Undo add Fight 7");
    assert_eq!(
        std::fs::read(&path).unwrap(),
        before_pick,
        "Undo restores the previous pick"
    );
    shell.type_in("id:plan-add-fight-button", "fight 7");
    shell.click("Fight 7");
    shell.expect_in_note("Fight 7", "the chosen fight joins the plan");
    shell.click("id:plan-add-fight-button");
    shell.expect_bounds("Bridge Ambush", "the search emptied");
    shell.press("escape");
    // A picker insertion has a checked Undo. The editor also keeps this step
    // in sequence with the typing that came before it.
    let before_typing = note_words(&mut shell);
    let note = note_handle(&mut shell);
    let focus = note.clone();
    shell.update(move |_, window, cx| {
        focus.set_caret(0, window, cx);
        focus.focus(window, cx);
    });
    shell.type_text("Birch ");
    let before = note_words(&mut shell);
    shell.click_through(&["id:plan-add-fight-button", "Bridge Ambush"]);
    assert_ne!(note_words(&mut shell), before, "the picker wrote its line");
    shell.update(move |_, window, cx| note.focus(window, cx));
    shell.undo_to_note(&before, "Ctrl+Z takes the picker's line back");
    shell.undo_to_note(&before_typing, "and then the typing before it");
    shell.click_through(&["id:plan-add-fight-button", "Bridge Ambush"]);
    let first = note_words(&mut shell);
    shell.type_in("id:plan-add-fight-button", "fight 8");
    shell.click("Fight 8");
    let second = note_words(&mut shell);
    assert_ne!(first, second);
    shell.press("ctrl-j");
    shell.focus_note();
    shell.expect_note(&second, "Ctrl+J only moved the caret");
    shell.type_text("Finch");
    assert!(note_words(&mut shell).contains("## What happened\n\nFinch\n\n"));
    shell.undo_to_note(&second, "Ctrl+Z takes the words and their spacing back");
    shell.undo_to_note(&first, "Undo of Fight 8 keeps the prior pick");
    // Ctrl+J moved the caret without closing the actions above the draft.
    shell.expect_unclipped("Add a fight");
    // Only the original shares its ID with Old Bridge. The other file can be chosen by path.
    shell.update(|root, _, _| {
        let active = root.app.campaigns.active_campaign().unwrap().clone();
        let folder = active.path.join("Encounters");
        let words = std::fs::read_to_string(folder.join("Bridge Ambush.md")).unwrap();
        let copy = fight_copy(&words, "Bridge Ambush");
        std::fs::create_dir_all(folder.join("North")).unwrap();
        std::fs::write(folder.join("North/Bridge Ambush.md"), copy).unwrap();
        std::fs::write(
            folder.join("Old Bridge.md"),
            words.replace("Bridge Ambush", "Old Bridge"),
        )
        .unwrap();
        let modules = root.app.campaigns.modules().to_vec();
        root.app.encounters.refresh_now(&active, &modules);
    });
    shell.type_in("id:plan-add-fight-button", "bridge ambush");
    for name in [
        "Bridge Ambush · Encounters",
        "Bridge Ambush · Encounters/North",
    ] {
        shell.expect_bounds(name, &format!("{name} is a row"));
    }
    shell.capture("session-plan__03-two-fights-of-one-name__1200x800");
    shell.click("Bridge Ambush · Encounters/North");
    shell.expect_in_note(
        "[[Encounters/North/Bridge Ambush|Bridge Ambush]]",
        "the pick names the file in North even with two equal display names",
    );
    shell.type_in("id:plan-add-fight-button", "bridge ambush");
    let before = note_words(&mut shell);
    // The words laid out in view (`Shell::texts`): the menu's reason, or a message.
    let says = |shell: &mut Shell, why: &str| shell.has_text(|text| text.contains(why));
    shell.press("down enter");
    shell.expect_note(&before, "a shared ID plans nothing");
    // A refusal keeps the menu: its words, its rows and the keyboard, and it says why there.
    assert!(
        says(
            &mut shell,
            "Another file has the id of Encounters/Bridge Ambush.md"
        ),
        "the pick says why: {:?}",
        shell.texts()
    );
    shell.expect_bounds(
        "Bridge Ambush · Encounters/North",
        "the menu stays open with its rows",
    );
    // The search kept its words and the keyboard: seven backspaces leave "bridge", which
    // lists Old Bridge and not Fight 1; new words end the reason.
    for _ in 0.." ambush".len() {
        shell.press("backspace");
    }
    assert!(
        shell.bounds("Old Bridge").is_some() && shell.bounds("Fight 1").is_none(),
        "the search kept its words: {:?}",
        crate::gui::kit::probe::names()
    );
    assert!(
        !says(&mut shell, "Another file has the id of"),
        "new words end the reason"
    );
    for _ in 0.."bridge".len() {
        shell.press("backspace");
    }
    shell.type_text("old bridge");
    shell.press("enter");
    shell.expect_note(&before, "a copy that keeps the fight's id plans nothing");
    assert!(
        says(
            &mut shell,
            "Another file has the id of Encounters/Old Bridge.md"
        ),
        "the pick says why: {:?}",
        shell.texts()
    );
    // Clear the failed search before leaving the menu and returning to its button.
    shell.press("escape");
    shell.expect_unclipped("Find a fight");
    shell.expect_no_target("Clear search", "the failed search is empty");
    assert!(!says(&mut shell, "Another file has the id of"));
    shell.press("escape");
    shell.expect_no_target("Find a fight", "Escape closed the menu");
    shell.press("enter");
    shell.expect_bounds("Find a fight", "Enter on the button opened it again");
    // A pick is decided against the newest fights, not the rows the menu last drew: Fight 9
    // leaves the campaign after the menu drew its row, and Enter lands before a frame.
    shell.type_text("fight 9");
    let before = note_words(&mut shell);
    shell.update_then_press(
        |root, _, _| {
            let active = root.app.campaigns.active_campaign().unwrap().clone();
            std::fs::remove_file(active.path.join("Encounters/Fight 9.md")).unwrap();
            let modules = root.app.campaigns.modules().to_vec();
            root.app.encounters.refresh_now(&active, &modules);
        },
        "enter",
    );
    shell.expect_note(&before, "a fight that left plans nothing");
    assert!(
        says(
            &mut shell,
            "Encounters/Fight 9.md is no longer in the campaign"
        ),
        "the pick says why: {:?}",
        shell.texts()
    );
    shell.press("escape");
    // At the smallest window both menus open clear of the window's edge and the splitter.
    let mut shell = Shell::sized("session-plan", Seed::Groups, 960.0, 1080.0);
    new_session_on_page(&mut shell, TITLE);
    shell.click("Plan");
    expect_fights(&mut shell);
    shell.click("id:plan-add-fight-button");
    shell.expect_unclipped("Shrine of Cinders");
    shell.capture("session-plan__05-fight-menu__960x1080");
    shell.press("escape");
    shell.click("id:plan-add-group-button");
    shell.expect_bounds("Groups choices", "the Group menu lists the groups");
    shell.expect_unclipped(crate::fixtures::GROUP_WATCH);
    shell.capture("session-plan__06-group-menu__960x1080");
    let group = crate::fixtures::GROUP_GOBLINS;
    shell.click(group);
    crate::gui::pages::run::test_open::open_saved(&mut shell, crate::fixtures::RUN);
    let (id, before) = shell.read_run(|run| {
        let group = run
            .groups
            .as_ref()
            .unwrap()
            .iter()
            .find(|row| row.name == group)
            .unwrap();
        (group.id, run.state().participants.len())
    });
    shell.show_page(Page::Sessions);
    shell.click(&format!("Add {group} to fight"));
    assert_eq!(shell.page(), Page::Run);
    shell.expect_unclipped(&format!("Initiative total for {group}"));
    shell.type_text("13");
    assert!(
        shell.read_run(|run| {
            run.state().participants.len() == before
                && run.group_totals.get(&id).is_some_and(|words| words == "13")
        }),
        "the chosen group takes the keyboard without joining"
    );
}

/// A group assembled in the plan: New group opens the group editor
/// in the plan's place, on the Session page, with its back line to the plan; Discard has its
/// Undo in the plan's footer; Ctrl+S saves it and links it in the plan.
#[test]
fn plan_group_assembly() {
    let mut shell = Shell::new("session-plan-groups", Seed::Groups);
    // A saved encounter left open in Encounters: the group in the plan is the roster on screen,
    // and its Add and a drop on it go to the group, never to that encounter.
    shell.click(Page::Encounters.name());
    let paused = shell.read_app(|app| app.encounters.paused_run().unwrap().path.clone());
    shell.click(&format!("id:edit:{}", paused.display()));
    assert!(shell.encounter_editor_open());
    new_session_on_page(&mut shell, "The Crossing");
    shell.choose_menu("Left panel view", "Recordings");
    shell.click("Plan");
    expect_fights(&mut shell);
    shell.click_through(&["id:plan-add-group-button", "New group"]);
    assert!(shell.read_app(|app| app.encounters.group_open_in_plan()));
    assert_eq!(shell.page(), crate::Page::Sessions);
    assert!(shell.has_target("Back to the plan"));
    shell.type_text("Ash Pack");
    // Lookup keeps Recordings, the active group and the note visible.
    shell.press("ctrl-k");
    shell.expect_unclipped("Back to the plan");
    shell.expect_unclipped("Note text");
    shell.expect_unclipped("Hide left panel");
    shell.expect_words("No audio yet");
    shell.press("escape");
    shell.capture("session-plan-groups__01-plan-group-empty__1200x800");
    assert!(!shell.has_text(|text| text.contains("Save or discard this group first")));

    // Discard closes it; the plan's footer has its Undo, which opens it again.
    shell.click("Discard");
    assert!(!shell.read_app(|app| app.encounters.group_open_in_plan()));
    shell.expect_no_target("Back to the plan", "the plan is back");
    // The Undo is the plan's, and the keyboard is in the plan: Ctrl+Z presses it.
    shell.press("ctrl-z");
    assert!(shell.read_app(|app| app.encounters.group_open_in_plan()));

    shell.type_in("Find a creature", "wolf");
    // Two wolves.
    shell.click_through(&["Add Wolf", "Add Wolf"]);
    assert_eq!(
        shell.read_app(|app| app.encounters.group_members().map(|m| m.len())),
        Some(1)
    );
    shell.capture("session-plan-groups__02-plan-group-assembled__1200x800");
    shell.click_through(&["Templates", "Group draft"]);
    shell.expect_unclipped("Back to the plan");
    // The group's save belongs to the open editor in the first session.
    new_session(&mut shell, "At the gate");
    let other = note_words(&mut shell);
    shell.click("Session picker");
    shell.press("escape ctrl-s");
    shell.expect_note(&other, "a hidden group cannot write to another note");
    assert!(shell.read_app(|app| app.encounters.group_open_in_plan()));
    shell.type_in("Session picker", "The Crossing");
    shell.press("enter");
    shell.expect_unclipped("Back to the plan");

    // A creature dragged from Lookup onto the group: one member more, and the open encounter
    // stays as it was.
    shell.press("ctrl-k");
    let mut found = None;
    for _ in 0..200 {
        shell.update_and_notify(|root| root.app.lookup.set_query("Guard"));
        found = shell.read_app(|app| {
            let lookup = &app.lookup;
            (0..lookup.result_count()).find(|&at| {
                lookup
                    .result_row(at)
                    .is_some_and(|row| row.title == "Guard")
            })
        });
        if found.is_some_and(|at| shell.has_target(&format!("id:lookup-result-{at}"))) {
            break;
        }
        shell.wait(std::time::Duration::from_millis(50));
    }
    let at = found.expect("the Guard among Lookup's results");
    shell.click(crate::lookup::SEARCH_NAME);
    shell.press("shift-f10");
    assert!(
        shell.has_target("Add to Ash Pack"),
        "Lookup names the group in the plan"
    );
    shell.press("escape");
    let from = shell
        .expect_bounds(&format!("id:lookup-result-{at}"), "the Guard's row")
        .center();
    // Beside Lookup the group editor shows one pane at a time: its members.
    shell.update_and_notify(|root| {
        root.app.encounters.pane = splat_encounters_ui::encounters::NarrowPane::Roster;
    });
    let to = shell
        .expect_bounds("id:group-members-drop", "the group's members")
        .center();
    shell.drag(from, to);
    assert_eq!(
        shell.read_app(|app| app.encounters.group_members().map(|m| m.len())),
        Some(2),
        "the Guard dropped on the group is its member"
    );
    assert!(
        shell.read_app(|app| app.encounters.draft.is_none()),
        "the group took the place of the saved encounter"
    );
    shell.click("Close Lookup");
    shell.click_through(&["id:group-back", "Note text", "id:group-back"]);
    shell.press("ctrl-s");
    assert!(
        !shell.read_app(|app| app.encounters.group_open_in_plan()),
        "Ctrl+S saves the group and closes it"
    );
    shell.expect_in_note("Ash Pack", "the saved group joins the plan");
    shell.expect_bounds(
        "Edit group Ash Pack",
        "the saved group is a row of the plan",
    );
    shell.capture("session-plan-groups__03-plan-group-saved__1200x800");
    shell.click("Ash Pack");
    assert!(!shell.read_app(|app| app.encounters.group_open_in_plan()));
    shell.expect_words("2 × Wolf");
    shell.click("Ash Pack");
    assert!(!shell.shows_text("2 × Wolf"));
    set_plan_text(&mut shell, "- [ ] Keep watch");
    shell.update_app(|app| app.sessions.flush());
    let path = session_file(&mut shell);
    let before = std::fs::read_to_string(&path).unwrap();
    assert!(before.find("Keep watch").unwrap() < before.find("Ash Pack").unwrap());
    shell.click("More actions for Ash Pack");
    let up = shell.expect_unclipped("Move up");
    let remove = shell.expect_unclipped("Remove from plan");
    assert!(up.bottom() <= remove.top());
    shell.click("Move up");
    let moved = std::fs::read_to_string(&path).unwrap();
    assert!(moved.find("Ash Pack").unwrap() < moved.find("Keep watch").unwrap());
    shell.click("Undo move Ash Pack");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before);

    // Back waits while a new group is unsaved; once the saved group opens again unchanged,
    // Back returns to the plan.
    let group = shell.target_starting("id:plan-add-group-button");
    shell.click(&group);
    shell.click_through(&["New group", "id:group-back"]);
    assert!(
        shell.read_app(|app| app.encounters.group_open_in_plan()),
        "an unsaved group holds Back"
    );
    shell.click_through(&["Discard", "Edit group Ash Pack"]);
    assert!(shell.read_app(|app| app.encounters.group_open_in_plan()));
    // What holds Back, said when it stays open (a flake under full-suite load that no run
    // here repeated): the drafts that hold it, and the reads still in flight.
    let holds = |root: &crate::gui::SplatRoot| {
        use crate::design::{DraftOwner, Unsaved};
        let page = &root.app.encounters;
        format!(
            "group held {}, creature held {}, Encounters read in flight {}",
            DraftOwner::unsaved(page, Unsaved::Group),
            DraftOwner::unsaved(page, Unsaved::Creature),
            page.busy()
        )
    };
    let before = shell.read(holds);
    shell.click("id:group-back");
    assert!(
        !shell.read_app(|app| app.encounters.group_open_in_plan()),
        "Back closes the saved group. Before Back: {before}. After: {}",
        shell.read(holds)
    );
    assert_eq!(shell.page(), crate::Page::Sessions);
}

/// `log-from-play` (T18.2): a done scene that links one World entry has `Add to Log` on its row; it
/// opens Lookup on the entry with its Log field, and Enter writes the line under the entry's Log
/// heading, with its result in Lookup.
#[test]
fn log_from_play() {
    const VARRA: &str = "Captain Varra Black";
    const WORDS: &str = "told the party who burned the ropes at the ford";
    const TYPED: &str = "Told the party who burned the ropes.";
    let subjects = |app: &mut crate::Splat| {
        let dir = app.campaigns.active_campaign().unwrap().path.clone();
        let keep = Shell::write_world_entry(&dir, "Locations/Ashfall Keep.md", "location", "");
        Shell::write_world_entry(
            &dir,
            "NPCs/Captain Varra Black.md",
            "npc",
            &format!("  status: alive\n  in: {{id: {keep}}}\n"),
        );
        app.lookup.refresh();
        dir.join("NPCs/Captain Varra Black.md")
    };
    let mut shell = Shell::new("log-from-play", Seed::Campaign);
    let path = shell.update_app(subjects);
    new_session_on_page(&mut shell, "The Crossing");
    shell.click("Plan");
    set_plan_text(
        &mut shell,
        &format!("- [x] [[{VARRA}]]\n- [x] [[{VARRA}]]: {WORDS}\n- [ ] [[Ashfall Keep]]\n"),
    );
    shell.update_app(|app| app.sessions.flush());
    let short = format!("Add to Log: {VARRA}");
    shell.expect_bounds(
        &short,
        "a done scene with one entry has Add to Log on its row",
    );
    shell.expect_no_target("Add to Log: Ashfall Keep", "a scene still to come has none");
    // The longer scene can wrap. Its action stays on its row at both widths.
    let long = format!("Add to Log: {VARRA}: {WORDS}");
    shell.expect_unclipped(&long);
    shell.choose_menu("Left panel view", "Outline");
    let split = shell.expect_unclipped("Resize sessions column").center();
    let right = shell.expect_unclipped("Note text").right();
    shell.drag(
        split,
        gpui::point(right - crate::gui::theme::L - px(420.), split.y),
    );
    assert_eq!(shell.expect_unclipped("Note text").size.width, px(420.));
    shell.expect_unclipped(&short);
    shell.expect_unclipped(&long);
    shell.capture("log-from-play__01-done-scene-add-to-log__1200x800");
    assert!(
        !shell.has_text(|text| text.contains("Logged this session")),
        "no row says Logged before the Log holds a line"
    );
    shell.click(&format!("More actions for {VARRA}: {WORDS}"));
    shell.expect_no_target(
        "id:plan-menu-scene-0-1-Add to Log",
        "the longer scene needs no second menu action",
    );
    shell.press("escape");
    shell.click("Hide left panel");
    shell.click(&short);
    let field = format!("Log line for {VARRA}");
    shell.expect_bounds(&field, "Lookup opens on the entry's Log field");
    shell.type_text(TYPED);
    shell.press("enter");
    let logged = std::fs::read_to_string(&path).unwrap();
    assert!(
        logged.contains("## Log") && logged.contains(TYPED),
        "the entry's note gains the line under its Log heading: {logged:?}"
    );
    assert!(
        !note_words(&mut shell).contains(TYPED),
        "the session note gains none"
    );
    shell.click_through(&["Close Lookup", "Lookup"]);
    shell.capture("log-from-play__02-log-line-added-in-lookup__1200x800");
    // Back on the plan, the entry's facts say its Log holds a line of this session, on both of
    // its rows (a Log line does not say which scene it came from), and Add to Log stays.
    shell.click("Close Lookup");
    let logged_rows = |shell: &mut Shell| {
        shell
            .texts()
            .iter()
            .filter(|(text, _)| text.ends_with("· Logged this session"))
            .count()
    };
    assert_eq!(
        logged_rows(&mut shell),
        2,
        "both rows of the logged entry say Logged this session"
    );
    shell.expect_bounds(&short, "Add to Log stays on the row for another line");
    shell.capture("log-from-play__03-scene-logged__1200x800");
    shell.click("World changes");
    assert_eq!(
        shell
            .texts()
            .iter()
            .filter(|(words, _)| words.contains(TYPED))
            .count(),
        1
    );
    shell.click("World changes");
    set_note(
        &mut shell,
        &format!("## Plan for tonight\n\n- [x] [[{VARRA}]] [[Ashfall Keep]]: {WORDS}\n"),
    );
    let scene = format!("{VARRA} Ashfall Keep: {WORDS}");
    shell.click(&format!("More actions for {scene}"));
    shell.expect_unclipped(&format!("Start fight with {VARRA}"));
    shell.press("escape");
    shell.click(&format!("Add to Log: {scene}"));
    shell.click(Query::menu("Ashfall Keep"));
    shell.expect_unclipped("Log line for Ashfall Keep");
    shell.press("enter");
    shell.click("Close Lookup");
    set_note(
        &mut shell,
        &format!("## Plan for tonight\n\n- [x] [[{VARRA}]]\n"),
    );
    shell.click("World changes");
    shell.capture("log-from-play__04-world-changes__1200x800");
    assert!(shell.has_text(|words| words.contains(WORDS)));

    shell.click("World changes");
    shell.click(&short);
    shell.type_text("Paid the pilot.");
    shell.click("Close Lookup");
    new_session(&mut shell, "The return");
    set_plan_text(
        &mut shell,
        &format!("- [x] [[{VARRA}]]: Returned the key.\n"),
    );
    shell.update_app(|app| app.sessions.flush());
    let second = format!("Add to Log: {VARRA}: Returned the key.");
    if !shell.has_target(&second) {
        shell.click("Plan");
    }
    shell.click(&second);
    shell.press("enter");
    shell.settle();
    let after = std::fs::read_to_string(&path).unwrap();
    assert!(
        after
            .lines()
            .any(|line| line.contains("Session 2") && line.contains("Returned the key.")),
        "second scene keeps its stamp: {after}"
    );
    shell.click(&field);
    shell.press("enter");
    shell.settle();
    let both = std::fs::read_to_string(&path).unwrap();
    assert!(
        both.lines()
            .any(|line| line.contains("Session 1") && line.contains("Paid the pilot.")),
        "original scene keeps its stamp: {both}"
    );

    // A one-row plan lends the menu the draft below. A click alone would
    // scroll a clipped item into view before pressing it.
    let over_note = crate::gui::harness::layout(
        "session-log-target",
        Seed::Campaign,
        |shell| {
            shell.update_app(subjects);
            new_session_on_page(shell, "The tide");
            shell.click("Plan");
            set_plan_text(shell, &format!("- [x] [[{VARRA}]] [[Ashfall Keep]]\n"));
            shell.click(&format!("Add to Log: {VARRA} Ashfall Keep"));
        },
        |shell| {
            let item = shell.expect_unclipped(Query::menu("Ashfall Keep"));
            shell.expect_unclipped("Note text").intersects(&item)
        },
    );
    assert!(over_note.minimum && over_note.compact && !over_note.desktop);
}

#[test]
fn namesakes_in_a_completed_scene() {
    const NORTH: &str = "North/Rowan.md";
    const SOUTH: &str = "South/Rowan.md";
    let layout = crate::gui::harness::layout(
        "session-namesakes",
        Seed::Campaign,
        |shell| {
            shell.world_entry(NORTH, "npc", "");
            let south = shell.world_entry(SOUTH, "npc", "");
            new_session_on_page(shell, "The bridge");
            shell.reload_index(Some(south));
            shell.click("Plan");
            set_plan_text(
                shell,
                "- [x] [[../North/Rowan|Scout]] [[../South/Rowan|Smith]]\n- [ ] Cross the ford\n  - at dawn\n- [ ] Cross the ford\n  - at dusk\n",
            );
            shell.click("Add to Log: Scout Smith");
        },
        |shell| {
            let name = "Rowan · South/Rowan.md";
            shell.expect_unclipped(Query::menu(name));
            let editor = shell.expect_unclipped("Note text");
            shell.press("escape");
            shell.click("More actions for Cross the ford · at dusk");
            shell.capture_layout("session-remove");
            shell.press("escape");
            if shell.size().height == px(640.) {
                shell.click("Add to Log: Scout Smith");
                let directory = shell.campaign().path;
                let read = || {
                    [NORTH, SOUTH]
                        .map(|path| std::fs::read_to_string(directory.join(path)).unwrap())
                };
                let before = read();
                shell.press("end enter");
                shell.type_text("Met at the ford.");
                shell.press("enter");
                assert!(
                    read()[1].contains("Met at the ford."),
                    "End reaches the southern Rowan"
                );
                assert_eq!(read()[0], before[0], "North stays untouched");
                shell.click("Undo add Log line");
                assert_eq!(read(), before, "Undo restores the two namesakes");
                shell.click("Close Lookup");
                shell.replace_in_note(
                    "[[../North/Rowan|Scout]] [[../South/Rowan|Smith]]",
                    "[[../South/Rowan|Smith]] [[../North/Rowan|Scout]]",
                );
                shell.click_through(&["Add to Log: Smith Scout", name]);
                shell.type_text("Gave directions.");
                shell.press("enter");
                assert!(
                    read()[1].contains("Gave directions."),
                    "reversing links keeps the same target"
                );
            }
            editor
        },
    );
    assert!(
        layout.desktop.left() > layout.narrow.left(),
        "the wider notebook gives the plan a separate column"
    );
    assert!(
        layout.full_4k.size.width > layout.tall.size.width,
        "the 4K notebook has more writing space beside the plan"
    );
    assert!(
        layout.tall.size.height > layout.desktop.size.height,
        "the taller notebook shows more of the draft"
    );
}

fn start_storyline_from_outline(shell: &mut Shell, original: &str, task: &str) {
    shell.choose_menu("Left panel view", "Outline");
    shell.click("Note text");
    shell.update(|root, window, cx| {
        page_note_handle(root).set_caret(original.find(task).unwrap(), window, cx)
    });
    shell.settle();
    shell.click("Make storyline…");
}

#[test]
fn storyline_copy_keeps_the_task_destinations() {
    let mut shell = Shell::new("session-story-copy", Seed::Campaign);
    shell.world_entry("Court.md", "location", "");
    let court = shell.world_entry("Places/Court.md", "location", "");
    new_session_on_page(&mut shell, "The gate");
    let original = "## Garden\n\nA bell. ^bell\n\n- [ ] Check [[#Garden]] and [[#^bell|signal]] at [[../Places/Court|the court]]. ^ask\n";
    set_note(&mut shell, original);
    shell.update_app(|app| app.sessions.flush());
    shell.reload_index(Some(court));
    let links = shell.update(|root, _, cx| {
        let owner = crate::gui::links::Host::Session(root.app.sessions.gv_selected());
        crate::gui::links::note_links(root, cx, owner)
    });
    assert!(
        matches!(links.sections("../Places/Court"), Some((crate::gui::kit::NoteKey::File{id, ..}, _)) if id == court),
        "heading suggestions use the linked Court"
    );
    assert!(
        links.sections("./Court").is_none(),
        "a missing sibling does not suggest the root Court"
    );
    start_storyline_from_outline(&mut shell, original, "Check");
    shell.type_text("Gate/Inner/The signal");
    shell.press("enter");
    shell.settle();
    let path = shell.campaign().path;
    let source = crate::lookup::NoteFile::session(&path, &session_file(&mut shell));
    let text = std::fs::read_to_string(path.join("Gate/Inner/The signal.md")).unwrap();
    let copy = crate::lookup::NoteFile::session(&path, &path.join("Gate/Inner/The signal.md"));
    let index = shell.read_app(|app| app.lookup.index().unwrap());
    let destinations = |words: &str, from: &crate::lookup::NoteFile| {
        crate::world::visible_links(words)
            .map(
                |(_, _, target)| match index.resolve_link(&target, Some(from)) {
                    crate::world::Go::Item(at, heading) => {
                        Some((index.items[at].entry.id, heading))
                    }
                    crate::world::Go::Own(heading) => Some((from.id(), heading)),
                    _ => None,
                },
            )
            .collect::<Vec<_>>()
    };
    assert_eq!(
        destinations(&text, &copy),
        destinations(original, &source),
        "the story links back to the session and the named Court"
    );
    shell.undo_to_note(original, "Undo restores the original task and its block ID");
}

/// `prep-to-table` (T4.1-T4.3): a planned encounter's run from setup to its first turn: the setup,
/// a row's menu, NPC initiative rolled, each player's total typed (Enter goes to the next player
/// with none), and Start round 1.
#[test]
fn prep_to_table() {
    const PLAYERS: [(&str, &str); 5] = [
        ("Brannoch Vale", "15"),
        ("Iselle Marrowind", "19"),
        ("Kestrel Dunmoor", "21"),
        ("Oren Thistlewick", "11"),
        ("Sable Harrowgate", "13"),
    ];
    // The shell's dice come from its name (`first_uuid`): this name rolls the cultists 11, so
    // Oren's typed 11 ties with them (`⚠ 3 tied`).
    let mut shell = Shell::new("prep-to-table-6", Seed::Campaign);
    shell.update(|root, _, cx| {
        let campaign = root.app.campaigns.active_campaign().unwrap().clone();
        let modules = root.app.campaigns.modules().to_vec();
        root.app.encounters.refresh_now(&campaign, &modules);
        root.app
            .encounters
            .run_path("Encounters/Shrine of Cinders.md", &campaign)
            .unwrap();
        root.show_page(crate::Page::Run, cx);
    });
    let phase = |shell: &mut Shell| {
        shell.read_app(|app| app.encounters.run().map(|run| run.state().phase.clone()))
    };
    assert_eq!(phase(&mut shell), Some(crate::encounter_run::Phase::Setup));
    shell.capture("prep-to-table__01-run-setup__1200x800");
    shell.click("More actions for Brannoch Vale");
    shell.capture("prep-to-table__02-setup-row-menu__1200x800");
    // 03: the menu's Correct… opens that participant's correction fields in the panel; ties
    // stay on the roster.
    shell.click("Correct");
    let (panel, selected) = shell.read_run(|run| {
        (
            run.page.panel(),
            run.state().participants[run.page.selected()].name.clone(),
        )
    });
    assert_eq!(panel, crate::encounter_run::Panel::Record);
    assert_eq!(selected, "Brannoch Vale");
    let (bonus, view) = crate::gui::kit::probe::find_in_view("Initiative bonus")
        .expect("the Correct tab’s initiative bonus");
    assert!(
        view.contains(&bonus.center()),
        "the initiative bonus {bonus:?} is in view {view:?}"
    );
    // The values, and each one's Clear, start at one x.
    let clears_line_up = |shell: &mut Shell| {
        let clears = ["Current HP", "Maximum HP", "Initiative bonus"].map(|label| {
            shell
                .bounds(&format!("Clear {label}"))
                .map(|clear| clear.left())
        });
        assert!(
            clears
                .iter()
                .all(|left| left.is_some() && *left == clears[0]),
            "each Clear starts at one x: {clears:?}"
        );
    };
    clears_line_up(&mut shell);
    shell.capture("prep-to-table__03-correct-in-setup__1200x800");
    // With values of one and four digits (HP 9 of 1,000), each Clear still starts at one x.
    shell.update_and_notify(|root| {
        let run = root.app.encounters.run_mut().unwrap();
        let at = run.page.selected();
        run.run_command(crate::encounter_run::Command::Health(
            at,
            Some(9),
            Some(1000),
        ));
    });
    clears_line_up(&mut shell);
    shell.update_and_notify(|root| root.app.encounters.run_mut().unwrap().undo());
    shell.update_and_notify(|root| {
        root.app
            .encounters
            .run_mut()
            .unwrap()
            .page
            .show(crate::encounter_run::Panel::Encounter);
    });

    // 04: a player who did not arrive is marked in setup: no field moves, Add to fight keeps
    // its place under a longer Undo, and the absent player is not counted among those who
    // still need initiative.
    let (absent, _) = PLAYERS[0];
    let fields = |shell: &mut Shell| {
        PLAYERS.map(|(player, _)| {
            shell
                .bounds(&format!("Initiative for {player}"))
                .map(|field| field.left())
        })
    };
    let before = (fields(&mut shell), shell.bounds("Add to fight"));
    shell.click(&format!("Here: {absent}"));
    assert!(
        shell.read_run(|run| {
            run.state()
                .participants
                .iter()
                .any(|p| p.name == absent && !p.present)
        }),
        "{absent} is absent"
    );
    assert!(before.0.iter().all(Option::is_some) && before.1.is_some());
    assert_eq!(
        (fields(&mut shell), shell.bounds("Add to fight")),
        before,
        "marking a player absent moves no field and not Add to fight"
    );
    assert!(
        crate::gui::kit::probe::names()
            .iter()
            .any(|name| name.starts_with(&format!("Undo: mark {absent} absent"))),
        "Undo names the act: {:?}",
        crate::gui::kit::probe::names()
    );
    assert!(
        shell.has_text(
            |words| words.contains("and 3 more need initiative") && !words.contains(absent)
        ),
        "the absent player is not counted: {:?}",
        shell.texts()
    );
    shell.capture("prep-to-table__04-absent-at-start__1200x800");
    shell.click(&format!("Here: {absent}"));
    assert!(
        shell.read_run(|run| {
            run.state()
                .participants
                .iter()
                .any(|p| p.name == absent && p.present)
        }),
        "one press marks {absent} back"
    );
    shell.click("Roll NPCs");
    shell.capture("prep-to-table__05-npcs-rolled__1200x800");
    for (at, (player, total)) in PLAYERS.iter().enumerate() {
        let field = format!("Initiative for {player}");
        if at != PLAYERS.len() / 2 {
            shell.click(&field);
        }
        shell.type_text(total);
        if at == 0 {
            shell.capture("prep-to-table__06-first-player-initiative__1200x800");
        }
        // Enter goes to the next player who has no initiative.
        if at + 1 == PLAYERS.len() / 2 {
            shell.press("enter");
        }
    }
    let totals = shell.read_run(|run| {
        run.state()
            .participants
            .iter()
            .filter(|p| !p.npc)
            .map(|p| (p.name.clone(), p.initiative))
            .collect::<Vec<_>>()
    });
    for (player, total) in PLAYERS {
        assert!(
            totals.iter().any(|(name, initiative)| name == player
                && initiative.map(|i| i.to_string()).as_deref() == Some(total)),
            "{player} has {total}: {totals:?}"
        );
    }
    // Oren's 11 ties with the cultists' shared 11, and Setup says so under its title: the note's
    // name is its count (`run::setup`), so "3 tied" is Oren and both cultists.
    shell.expect_bounds("3 tied", "Setup shows the tie note");
    // Each initiative field shows its two digits whole.
    for (player, total) in PLAYERS {
        let room = shell
            .bounds(&format!("Initiative for {player} words"))
            .unwrap_or_else(|| panic!("{player}’s initiative field"))
            .size
            .width;
        let digits = shell.read_window(|window, _| {
            crate::gui::kit::measure::width(window, crate::gui::theme::Type::Body, total)
        });
        assert!(
            room >= digits,
            "{player}’s field has {room:?} for {total} ({digits:?})"
        );
    }
    shell.capture("prep-to-table__07-all-initiative-entered__1200x800");
    // 08: a tie arrow moves a tied row, its Undo names the row and its direction, the places
    // change, and the ready line names who goes first.
    let places = || {
        crate::gui::kit::probe::names()
            .into_iter()
            .filter(|name| name.starts_with("Place of "))
            .collect::<Vec<_>>()
    };
    shell.settle();
    let before = places();
    let tie = crate::gui::kit::probe::unique_name(|name| {
        name.starts_with("Move Oren Thistlewick before ")
    })
    .unwrap_or_else(|| panic!("a tie arrow: {:?}", crate::gui::kit::probe::names()));
    shell.click(&tie);
    let after = places();
    assert_ne!(before, after, "the places change");
    assert!(
        crate::gui::kit::probe::names().iter().any(|name| {
            name.starts_with("Undo: move ") && (name.ends_with(" up") || name.ends_with(" down"))
        }),
        "the tie’s Undo names the row and its direction: {:?}",
        crate::gui::kit::probe::names()
    );
    let first = after
        .iter()
        .find_map(|place| place.strip_prefix("Place of ")?.strip_suffix(": 1st"))
        .expect("a first place")
        .to_owned();
    assert!(
        shell.has_text(|words| words.contains(&format!("{first} goes first"))),
        "the ready line names {first}: {:?}",
        shell.texts()
    );
    shell.capture("prep-to-table__08-shared-roll-order__1200x800");
    shell.click("Start round 1");
    assert_eq!(
        phase(&mut shell),
        Some(crate::encounter_run::Phase::Running)
    );
    shell.expect_unclipped("Sync on · Not connected");
    shell.expect_unclipped("Stop sync");
    shell.expect_unclipped("Connect D&D Beyond");
    shell.capture("prep-to-table__09-first-turn__1200x800");
}

/// A campaign where the DM has saved a layout without a scene reader. The
/// free space below the plan lets the DM move a new reader or make it taller.
pub(super) fn saved_grid_without_scene(shell: &mut Shell) {
    shell.click("DM screen");
    shell.outside_change(br#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
        { "id": "players", "col": 0, "row": 0, "cols": 4, "rows": 3, "tabs": [{ "id": "party", "kind": "party" }] },
        { "id": "plan", "col": 4, "row": 0, "cols": 4, "rows": 4, "tabs": [{ "id": "plan", "kind": "encounters" }] },
        { "id": "pin", "col": 8, "row": 0, "cols": 4, "rows": 5, "tabs": [{ "id": "pin", "kind": "section", "heading": "What happened" }] },
        { "id": "book", "col": 0, "row": 3, "cols": 4, "rows": 8, "tabs": [{ "id": "book", "kind": "lookup" }] }
    ] } ] }"#);
}

/// Add the reader through the same catalogue as any other tile.
pub(super) fn add_current_scene(shell: &mut Shell) {
    shell.click_through(&["Arrange", "Add tile"]);
    shell.expect_unclipped("Current section");
    shell.click_through(&["Current section", "Done"]);
    shell.expect_bounds("tile Current section", "the reader has its own tile");
}

#[test]
fn planner_and_play_keep_different_places() {
    for (width, height) in [(960., 1080.), (1200., 800.), (1920., 1080.), (1920., 2160.)] {
        let dims = format!("{}x{}", width as u32, height as u32);
        let mut shell = Shell::sized(&format!("planner-{dims}"), Seed::Campaign, width, height);
        let _outside = (width == 960.).then(|| external_sessions(&mut shell));
        saved_grid_without_scene(&mut shell);
        new_session_on_page(&mut shell, "The ferry");
        let prompts = note_words(&mut shell);
        shell.click_through(&["Sections", "Secrets and clues"]);
        shell.expect_note(&prompts, "opening a prompt is a move");
        let top = |shell: &mut Shell| {
            shell
                .text_bounds(|line| line == "Secrets and clues")
                .expect("the active prompt")
                .top()
        };
        let before = top(&mut shell);
        shell.type_text("X");
        assert_eq!(top(&mut shell), before, "the first letter keeps its place");
        shell.expect_words("Recap of last time");
        shell.expect_words("People and places");
        shell.click_through(&["Sections", "People and places"]);
        shell.type_text("Mara");
        assert_eq!(
            note_words(&mut shell),
            prompts
                .replace("## Secrets and clues\n\n", "## Secrets and clues\n\nX\n\n")
                .replace(
                    "## People and places\n\n",
                    "## People and places\n\nMara\n\n"
                )
        );
        shell.capture(&format!("planner__prompts__{dims}"));
        if width == 960. {
            // Opening a line between adjacent headings or at an unterminated
            // last heading changes nothing until typing. Undo restores both.
            let adjacent = "## First\n## Last";
            set_note(&mut shell, adjacent);
            for (heading, expected) in [
                ("First", "## First\n\nMara\n\n## Last"),
                ("Last", "## First\n## Last\n\nMara"),
            ] {
                shell.click_through(&["Sections", heading]);
                assert_eq!(note_words(&mut shell), adjacent);
                shell.type_text("Mara");
                assert_eq!(note_words(&mut shell), expected);
                shell.press("ctrl-z");
                assert_eq!(note_words(&mut shell), adjacent);
            }
        }
        let initial = "## Crossing\n\nMeet [[Rowan]] at the pier. %% [[Spy]] %%\n\n### Current\n\nSlow.\n\n## Tower\n\nWatch the hill.\n\n## What happened\n\n";
        set_note(&mut shell, initial);
        shell.choose_menu("Left panel view", "Outline");
        shell.click("Crossing");
        // The missing link also has a repair action in the note.
        shell.expect_bounds(
            Query::under("outline-scroll", "Rowan"),
            "the outline lists the visible link",
        );
        shell.expect_no_target("Spy", "the outline omits links inside comments");
        // The outline and the note can show the same label. Only count the heading
        // inside the note when checking which prompts are visible.
        let heading_in_note = |shell: &mut Shell| {
            let note = shell.expect_bounds("Note text", "the note's frame");
            shell
                .texts()
                .iter()
                .any(|(text, at)| text == "What happened" && note.contains(&at.center()))
        };
        assert!(heading_in_note(&mut shell), "prep keeps the empty prompt");
        shell.click("What happened");
        let editor = note_handle(&mut shell);
        assert!(shell.read_window(|window, cx| editor.focused(window, cx)));
        assert_eq!(shell.inspect(|cx| editor.caret(cx)), initial.len());
        assert_eq!(note_words(&mut shell), initial);
        assert!(
            shell.shows_text("What happened") && heading_in_note(&mut shell),
            "the empty heading stays in the note before the first letter"
        );
        shell.capture(&format!("planner__00-empty-heading__{dims}"));
        shell.type_text("The ferryman left.");
        assert!(note_words(&mut shell).ends_with("## What happened\n\nThe ferryman left."));
        if width == 960. {
            set_note(
                &mut shell,
                "## Plan for tonight\n\n- [ ] Find the ferryman.\n",
            );
            let editor = note_handle(&mut shell);
            shell.update(move |_, window, cx| editor.set_caret(0, window, cx));
            assert!(
                shell.shows_text("1 scene, in the plan"),
                "the editor keeps the plan summary when the outline replaces the plan"
            );
        }
        set_note(&mut shell, initial);
        shell.click("Tower");
        shell.choose_menu("Sections", "Crossing");
        shell.capture(&format!("planner__01-outline__{dims}"));
        shell.end_of_note();
        shell.click("Link a note at the cursor");
        shell.expect_bounds("Link picker", "the link is chosen in the note editor");
        shell.type_text("Rowan");
        shell.press("escape");
        shell.expect_note(initial, "cancelling writes no link marks");
        shell.click("id:outline-pin");
        shell.press("enter");
        assert_eq!(shell.page(), Page::Sessions);
        shell.click("Undo add “Crossing”");
        shell.expect_no_target(
            "Undo add “Crossing”",
            "Undo ran without leaving preparation",
        );
        shell.press("ctrl-k");
        shell.screen_reader();
        let unlocked = shell.accessible("Button", "Keep Lookup open");
        assert_eq!(unlocked["toggled"], "False");
        assert_eq!(
            unlocked["description"],
            "Keep Lookup open while you change sections"
        );
        shell.click("Keep Lookup open");
        let locked = shell.accessible("Button", "Keep Lookup open");
        assert_eq!(locked["toggled"], "True");
        assert_eq!(
            locked["description"],
            "Close Lookup when you change sections"
        );
        shell.click("Tower");
        assert!(
            shell.lookup_open(),
            "the lock holds Lookup through a scene change"
        );
        if width == 960. {
            let play = shell.expect_unclipped("Play session");
            let templates = shell.expect_unclipped("Templates");
            let selector = shell.expect_unclipped("Left panel view");
            let toggle = shell.expect_unclipped("Hide left panel");
            assert!(
                play.center().y == templates.center().y && selector.center().y == toggle.center().y,
                "the page actions and the left panel controls each keep one row beside Lookup"
            );
        }
        let up = shell.expect_unclipped("Move section up");
        let down = shell.expect_unclipped("Move section down");
        assert_eq!(up.center().y, down.center().y);
        shell.capture(&format!("planner__04-lookup__{dims}"));
        shell.click_through(&["Keep Lookup open", "Crossing"]);
        assert!(
            !shell.lookup_open(),
            "an unlocked Lookup gives the draft its room"
        );
        shell.click("Move section down");
        assert!(
            note_words(&mut shell).starts_with("## Tower\n\nWatch the hill.\n\n## Crossing"),
            "the sibling moved"
        );
        shell.expect_in_note(
            "### Current\n\nSlow.\n\n## What happened",
            "the child stayed with its parent",
        );
        shell.undo_to_note(initial, "outline move is a text step");
        shell.click("Tower");
        shell.choose_menu("Sections", "Crossing");
        shell.expect_bounds(
            "New section",
            "adding a heading differs from adding a plan scene",
        );
        shell.click("id:outline-add");
        shell.expect_in_note(
            "Slow.\n\n## New section\n\n## Tower",
            "scene follows selected subtree",
        );
        shell.press("ctrl-z");
        shell.click("Tower");
        shell.choose_menu("Sections", "Crossing");
        shell.click("Play session");
        assert_eq!(shell.page(), Page::Screen);
        shell.capture(&format!("planner__02-play__{dims}"));
        shell.expect_no_target("tile Current section", "Play leaves the layout alone");
        assert!(
            !shell.has_text(|line| line.contains("Slow.")),
            "no reader above the grid"
        );
        shell.expect_unclipped("Add Current section tile");
        for control in ["Expand section", "Shrink section", "Hide section"] {
            shell.expect_no_target(control, "Arrange owns the size of the scene");
        }
        let place = |shell: &mut Shell, title: &str| {
            shell.read_app(|app| {
                app.screen.screen().unwrap().grids[0]
                    .tiles
                    .iter()
                    .find(|tile| tile.title().words() == title)
                    .expect("the tile is on Table")
                    .place
            })
        };
        let pin = place(&mut shell, "What happened");
        add_current_scene(&mut shell);
        shell.expect_no_target(
            "Add Current section tile",
            "the current reader is already open",
        );
        let added = place(&mut shell, "Current section");
        let scene = shell.expect_bounds("tile Current section", "the added reader");
        let words = shell.text_bounds(|line| line.contains("Slow.")).unwrap();
        assert!(
            scene.contains(&words.center()),
            "the child heading belongs to Crossing"
        );
        assert!(!shell.has_text(|line| line.contains("Watch the hill.")));
        shell.click("Arrange");
        shell.press("alt-5 down shift-down enter");
        // The grid scrolls to reveal the resized tile in a short window.
        let resized = place(&mut shell, "Current section");
        assert_eq!(resized.row, added.row + 1);
        assert_eq!(resized.span.rows, added.span.rows + 1);
        let room = shell.expect_bounds("tile Current section", "the resized reader");
        assert!(room.size.height > scene.size.height);
        assert_eq!(place(&mut shell, "What happened"), pin, "the pin stays put");
        shell.capture(&format!("planner__05-resized__{dims}"));
        shell.click("Arrange");
        shell.press("alt-5 delete enter");
        shell.expect_no_target("tile Current section", "Delete removes the reader");
        shell.expect_unclipped("Crossing");
        assert!(!shell.has_text(|line| line.contains("Slow.")));
        shell.click("Undo remove tile “Current section”");
        assert_eq!(place(&mut shell, "Current section"), resized);
        shell.expect_contains("Slow.");
        shell.click_through(&["Prep", "Tower"]);
        assert!(!heading_in_note(&mut shell), "play hides the unused prompt");
        shell.click("What happened");
        shell.press("enter");
        assert!(
            heading_in_note(&mut shell),
            "keep the active prompt in play"
        );
        shell.press("ctrl-z");
        shell.click_through(&["Tower", "Return to play"]);
        assert!(
            shell.has_target("Crossing"),
            "consulting another section does not advance play"
        );
        shell.click_through(&["Prep", "Show in play"]);
        assert!(
            shell.has_target("Tower"),
            "explicit switch changes the live scene"
        );
        shell.click("Prep");
        let repeated = initial.replace(
            "## What happened",
            "## Tower\n\nThe other hill.\n\n## What happened",
        );
        set_note(&mut shell, &repeated);
        shell.click("Sections");
        shell.expect_no_target("Tower", "the Headings menu distinguishes duplicate names");
        shell.expect_bounds(Query::menu("Tower · 1 of 2"), "the first place in the note");
        shell.expect_bounds(
            Query::menu("Tower · 2 of 2"),
            "the second place in the note",
        );
        shell.press("escape");
        set_note(&mut shell, &repeated.replacen("## Tower", "## Beacon", 1));
        shell.click("Return to play");
        shell.settle();
        assert!(
            shell.has_target("Beacon") && shell.has_text(|text| text.contains("Watch the hill")),
            "renaming the live scene keeps it in play even when another Tower remains"
        );
        shell.click("Prep");
        set_note(&mut shell, &repeated);
        shell.click("Move section down");
        // The editor keeps the keyboard to rename the moved heading. When we tab
        // back, the outline must follow the same Tower past its namesake.
        let note = note_handle(&mut shell);
        assert!(shell.in_window(|window, cx| note.focused(window, cx)));
        let outline = shell.expect_bounds("Session outline", "the outline stays open");
        let mark = (0..20)
            .find_map(|_| {
                shell.press("shift-tab");
                shell
                    .bounds("Keyboard row")
                    .filter(|row| outline.contains(&row.center()))
            })
            .expect("Shift+Tab reaches the outline");
        let moved = shell.expect_bounds(
            Query::under("outline-scroll", "Tower · 2 of 2"),
            "the moved Tower",
        );
        assert!(moved.contains(&mark.center()), "the ring follows the move");
        shell.press("enter");
        let at = note_words(&mut shell)
            .find("Tower\n\nWatch the hill.")
            .unwrap();
        assert_eq!(
            shell.inspect(|cx| note.caret(cx)),
            at,
            "Enter opens the moved Tower"
        );
        shell.click("Return to play");
        assert!(
            shell.has_text(|text| text.contains("Watch the hill")),
            "moving a scene past another of the same name keeps the live scene"
        );
        shell.expect_bounds(
            "Tower · 2 of 2",
            "the live button distinguishes both headings",
        );
        shell.click("id:play-current");
        shell.expect_bounds("Tower · 2 of 2 (checked)", "the current section is marked");
        shell.capture(&format!("planner__06-headings__{dims}"));
        shell.press("up enter");
        shell.settle();
        assert!(
            shell.has_target("Tower · 1 of 2")
                && shell.has_text(|line| line.contains("The other hill."))
        );
        shell.click("id:play-current");
        shell.expect_bounds(
            "Tower · 1 of 2 (checked)",
            "the menu follows the keyboard choice",
        );
        shell.press("down enter");
        shell.settle();
        assert!(
            shell.has_target("Tower · 2 of 2")
                && shell.has_text(|line| line.contains("Watch the hill."))
        );
        shell.click("Prep");
        set_note(&mut shell, initial);
        shell.settle();
        shell.click("Return to play");
        shell.press("ctrl-j");
        shell.type_text("The ferry left.");
        shell.press("escape");
        shell.expect_in_note("The ferry left.", "quick notes use the same draft");
        let live = shell.selected_session();
        shell.click("Prep");
        new_session(&mut shell, "The landing");
        let next = shell.selected_session();
        assert_ne!(live, next);
        assert_eq!(
            shell.read_app(|app| app.sessions.current()),
            live,
            "a new draft does not become the live session"
        );
        shell.choose_menu("Left panel view", "Compare");
        shell.capture(&format!("planner__03-previous__{dims}"));
        shell.expect_unclipped("Comparison session");
        shell.expect_unclipped("Session picker");
        assert!(
            shell.shows_text("Read only"),
            "the previous note cannot be edited"
        );
        let words = note_words(&mut shell);
        shell.click("Hide left panel");
        shell.expect_no_target("Comparison session", "the previous reader closed");
        assert_eq!(shell.selected_session(), next);
        assert_eq!(note_words(&mut shell), words);
        shell.click("Show left panel");
        assert!(
            shell.has_text(|text| text.contains("Watch the hill")),
            "the full previous note is available while drafting"
        );
        shell.click("Return to play");
        assert_eq!(shell.selected_session(), live);
        assert!(shell.has_target("Tower"));
        shell.click("Prep");
        assert_eq!(
            shell.selected_session(),
            next,
            "prep remembers the other draft"
        );
        shell.click("Open Session 1");
        assert_eq!(shell.page(), Page::Sessions);
        assert_eq!(
            shell.selected_session(),
            live,
            "the lower action opens the live note in prep"
        );
        if width == 1200. {
            set_note(&mut shell, &repeated);
            shell.settle();
            shell.click("Return to play");
            shell.expect_unclipped("Tower · 1 of 2");
            shell.click("Prep");
            set_note(
                &mut shell,
                &repeated.replace("## Tower\n\nWatch the hill.\n\n", ""),
            );
            shell.settle();
            shell.click("Return to play");
            shell.expect_unclipped("Choose section");
        }
    }
}

#[test]
fn storylines_from_a_session_task_and_at_the_table() {
    for (width, height) in [
        (960, 640),
        (960, 1080),
        (1200, 800),
        (1920, 1080),
        (1920, 2160),
        (3840, 2160),
    ] {
        let mut shell = Shell::sized("story-prep", Seed::Campaign, width as f32, height as f32);
        let court = shell.world_entry("Places/Court.md", "location", "");
        let story = shell.world_entry(
            "Storylines/The seal.md",
            "storyline",
            "  status: resolved\n",
        );
        let path = shell.campaign().path.join("Storylines/The seal.md");
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str("\n## Reminders\n\n- [[../Places/Court|Court]]: A clerk might warn the judge.\n- [[Court]]: Check the wax. ^wax\n");
        std::fs::write(&path, &text).unwrap();
        new_session_on_page(&mut shell, "The writ");
        shell.reload_index(Some(story));
        let original = "## Garden\n\nGo to [[../Places/Court|Court]].\n\n## River\n\nNo clerk. `[[Court]]` %% [[Court]] %%\n\n## Open threads\n\n- [ ] Return the lantern to [[../Places/Court|Court]].  ^lamp-1\n";
        set_note(&mut shell, original);
        start_storyline_from_outline(&mut shell, original, "lantern");
        shell.type_text("A lantern");
        shell.capture(&format!("story-prep__01-title__{width}x{height}"));
        expect_draft_picker(&mut shell);
        shell.expect_unclipped("Storyline title");
        shell.expect_unclipped("Place for new note");
        let create = shell.target_starting("Create storyline “A lantern”");
        shell.expect_unclipped(&create);
        if height == 640 || height == 2160 {
            continue;
        }
        shell.press("enter");
        shell.settle();
        let now = note_words(&mut shell);
        assert_eq!(
            now,
            original.replace("  ^lamp-1", " [[A lantern]]  ^lamp-1"),
            "the task keeps its words, destination and block ID"
        );
        let file =
            std::fs::read_to_string(shell.campaign().path.join("Storylines/A lantern.md")).unwrap();
        let (_, body) = crate::sessions::split_note(&file).unwrap();
        assert!(
            body.trim_start().starts_with(
                "# A lantern\n\nReturn the lantern to [[../Places/Court|Court]].\n\n## Party plan"
            ),
            "the task belongs below the story's title: {body}"
        );
        shell.wait_until("created a typed story with the original words", |root| {
            root.app.lookup.index().is_some_and(|i| {
                let crate::world::Go::Item(at, _) = i.resolve_link("A lantern", None) else {
                    return false;
                };
                crate::world::stories::is_story(&i.items[at])
                    && i.items[at].entry.body.contains("Return the lantern")
            })
        });
        shell.click_through(&["Garden", "Play session"]);
        let threads = shell.update_app(|app| {
            app.sessions
                .open_threads(&app.lookup.index().unwrap())
                .unwrap()
        });
        assert_eq!(
            threads
                .on(court)
                .first()
                .map(|thread| thread.words.as_str()),
            Some("Return the lantern to Court. A lantern"),
            "the Court thread shows the task without the final block ID"
        );
        shell.expect_bounds(
            "tile Current section",
            "the starter grid includes the reader",
        );
        shell.settle();
        shell.expect_bounds(
            "Log outcome for The seal · Court · A clerk might warn the judge.",
            "a resolved story can still prompt the DM",
        );
        shell.capture(&format!("story-prep__02-live__{width}x{height}"));
        let next = shell.expect_unclipped("Next · 1 of 2");
        shell.click("Next · 1 of 2");
        assert_eq!(
            shell.expect_unclipped("Next · 2 of 2").origin,
            next.origin,
            "the next reminder stays under the pointer"
        );
        let second = "Log outcome for The seal · Court · Check the wax.";
        shell.expect_bounds(second, "the name identifies the second prompt at Court");
        set_note(&mut shell, &format!("{now}\n## Notes\n\nA bell rings.\n"));
        shell.expect_bounds(second, "editing Notes keeps the selected Garden reminder");
        shell.play_action(width, second);
        shell.expect_bounds("Log and clear", "the live prompt opens the Log in Lookup");
        shell.insert_text("The seal is intact.");
        let tile = shell.expect_bounds("tile Current section", "the scene stays beside Lookup");
        let heading = shell.expect_unclipped("Current scene · Garden");
        assert!(
            tile.contains(&heading.center()),
            "show Garden by the passage while Lookup shows The seal"
        );
        shell.capture(&format!("story-prep__03-lookup__{width}x{height}"));
        shell.press("escape");
        shell.expect_unclipped("Discard Log line");
        shell.press("escape");
        assert!(!shell.lookup_open(), "the next Escape closes Lookup");
        shell.click_through(&["Lookup", "Log line for The seal"]);
        shell.press("enter");
        shell.settle();
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(
            saved.contains("The seal is intact. · [[Court]] ^wax")
                && saved.contains("A clerk might warn")
                && !saved.contains("Check the wax"),
            "recording from play clears only the selected reminder: {saved}"
        );
        shell.wait_until("the other cue stays in play", |root| {
            root.app
                .lookup
                .index()
                .is_some_and(|i| i.items[i.position(story).unwrap()].reminders.len() == 1)
        });
        shell.settle();
        shell.expect_bounds(
            "id:story-record-0",
            "the other cue is still in the live scene",
        );
        shell.click_through(&["id:play-current", "River"]);
        shell.expect_no_target("id:story-record-0", "changing scene clears the live prompt");
        shell.click("id:lookup-story-more-button");
        let cue = shell.expect_unclipped("Court · A clerk might warn the judge.");
        assert_eq!(
            cue,
            shell.expect_unclipped(
                "Log outcome for The seal · Court · A clerk might warn the judge."
            ),
            "the short menu choice keeps its storyline in the accessible name"
        );
    }
}
