//! Lookup: screenshots of the panel beside a page, and its flows: Ctrl+K
//! opens it with the field focused, typing finds and opens the best match, the arrows move
//! through the results, Back returns, Escape closes.
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use crate::fixtures::Seed;
use crate::gui::harness::pointer;
use crate::gui::harness::{Query, Shell};

#[test]
fn search_open_and_back() {
    let mut shell = Shell::new("run-lookup", Seed::Campaign);
    let page = shell.page();
    shell.show_page(crate::Page::Timeline);
    shell.show_page(page);
    shell.press("ctrl-k");
    assert!(shell.lookup_open());
    shell.expect_index();
    let mouse = |shell: &mut Shell, direction| {
        let point = shell.expect_unclipped(crate::lookup::SEARCH_NAME).center();
        shell.button_at(
            point,
            gpui::MouseButton::Navigate(direction),
            gpui::Modifiers::default(),
        );
    };
    use gpui::NavigationDirection::{Back, Forward};
    assert!(!shell.read_app(|app| app.lookup.can_step(crate::history::Step::Back)));
    mouse(&mut shell, Back);
    assert_eq!(shell.page(), page, "Back stops in an empty Lookup");
    let outside = shell.expect_unclipped("id:nav-settings").center();
    shell.button_at(
        outside,
        gpui::MouseButton::Navigate(Back),
        gpui::Modifiers::default(),
    );
    assert_eq!(
        shell.page(),
        crate::Page::Timeline,
        "mouse Back outside Lookup steps the window"
    );
    mouse(&mut shell, Forward);
    assert_eq!(
        shell.page(),
        crate::Page::Timeline,
        "Forward stops in an empty Lookup"
    );
    shell.click("id:nav-forward");
    assert_eq!(shell.page(), page);
    shell.click(crate::lookup::SEARCH_NAME);
    shell.capture("run-lookup__00-empty-search__1200x800");
    let search = shell.expect_unclipped(crate::lookup::SEARCH_NAME);
    shell.type_text("fire");
    assert_eq!(shell.expect_unclipped(crate::lookup::SEARCH_NAME), search);
    assert!(search.contains(&shell.expect_unclipped("id:lookup-search-clear").center()));
    assert_eq!(
        shell.read(|root| root.app.lookup.query().to_owned()),
        "fire"
    );
    let count = shell.read_app(|app| app.lookup.match_count());
    // The best match opens while the others stay listed.
    assert!(shell.read_app(|app| matches!(
        app.lookup.showing(),
        crate::lookup::panel_view::Showing::Entry(_)
    )));
    assert!(shell.read_app(|app| app.lookup.results_shown()));
    shell.expect_no_target(
        "id:lookup-new-0",
        "creation stays folded while reading a match",
    );
    let (at, title) = shell.read_app(|app| {
        app.lookup
            .result_rows()
            .into_iter()
            .enumerate()
            .find_map(|(at, row)| row.line.is_none().then_some((at, row.title)))
            .expect("a result with no excerpt")
    });
    let row = shell.expect_unclipped(&format!("id:lookup-result-{at}"));
    let (_, title) = shell
        .unique_text(|words, bounds| words == title && row.contains(&bounds.center()))
        .expect("the title in its own row");
    assert!(
        (row.center().y - title.center().y).abs() <= gpui::px(1.0),
        "a title without an excerpt is centered in its row"
    );
    shell.capture("run-lookup__00b-best-match-and-results__1200x800");
    // Wheel input belongs to the reader. Even at its edge it must not move
    // the whole entry by collapsing the results above it.
    let entry = shell.update(|root, _, _| {
        let id = root.app.lookup.current_id().expect("the open entry");
        root.pages.lookup.jump.scroll(id).bounds()
    });
    let first_row = shell.expect_unclipped("id:lookup-result-0");
    shell.scroll(
        entry.center(),
        gpui::ScrollDelta::Lines(gpui::point(0.0, -1.0)),
        gpui::Modifiers::default(),
    );
    assert!(
        shell.read_app(|app| app.lookup.results_shown()),
        "scrolling the reader keeps the result list open"
    );
    assert_eq!(shell.expect_unclipped("id:lookup-result-0"), first_row);
    shell.press("enter");
    assert!(
        !shell.read_app(|app| app.lookup.results_shown()),
        "Enter closes the list"
    );
    // Ctrl+F in the entry opens its find bar. The bar is inside Lookup, so Ctrl+K there closes
    // Lookup, as from anywhere inside it; Ctrl+K again opens it.
    let viewport = |shell: &mut Shell| {
        shell.update(|root, _, _| {
            let id = root.app.lookup.current_id().expect("the open entry");
            root.pages.lookup.jump.scroll(id).bounds()
        })
    };
    let before = viewport(&mut shell);
    shell.press("ctrl-f");
    assert!(
        shell.read(|root| root.pages.lookup.jump.find.is_open()),
        "Enter gives Ctrl+F to the entry without a click"
    );
    shell.expect_unclipped("Find");
    assert_eq!(
        viewport(&mut shell),
        before,
        "finding in Lookup keeps the reader still"
    );
    shell.press("escape");
    assert_eq!(viewport(&mut shell), before);
    assert_eq!(shell.lookup_query(), "fire");
    shell.click_at(entry.center());
    shell.press("ctrl-f");
    shell.expect_unclipped("Find");
    shell.press("ctrl-k");
    assert!(
        !shell.lookup_open(),
        "Ctrl+K from the find bar closes Lookup"
    );
    shell.press("ctrl-k");
    assert!(shell.lookup_open());
    shell.click(crate::lookup::SEARCH_NAME);
    shell.type_text("s");
    shell.press("backspace");
    assert!(shell.read_app(|app| app.lookup.results_shown()));
    let first = shell.read(entry_name);
    shell.press("down");
    let second = shell.read(entry_name);
    assert_ne!(first, second, "Down opens the next match");
    let wait = crate::gui::kit::link_card::WAIT + std::time::Duration::from_millis(50);
    shell.wait(wait);
    shell.expect_no_target("Link card", "the selected result is already in the reader");
    let field = shell.read_window(|window, cx| window.focused(cx)).unwrap();
    shell.press("tab");
    shell.wait(wait);
    shell.expect_no_target("Link card", "the field no longer has the keyboard");
    assert!(
        !shell.read_window(|window, _| field.is_focused(window)),
        "Tab leaves the search field"
    );
    shell.press("shift-tab");
    assert!(
        shell.read_window(|window, _| field.is_focused(window)),
        "Shift+Tab returns to the search field"
    );
    // Continue past the preview without leaving the search field.
    assert!(count > 6, "fire finds more than the list shows: {count}");
    shell.press("down down down down");
    let (chosen, shown) = shell.read_app(|app| {
        let lookup = &app.lookup;
        (
            lookup.highlighted().expect("the arrow chose a result"),
            lookup.result_rows().len(),
        )
    });
    assert!(
        chosen == 5 && shown == count,
        "Down expands the preview and selects the sixth result: row {chosen} of {shown}"
    );
    // The active result's menu (Shift+F10 from the field): Copy link copies its `[[link]]`.
    let link = shell.read_app(move |app| {
        let lookup = &app.lookup;
        let id = lookup.result_id(chosen).expect("the active row");
        let position: usize = id
            .strip_prefix("Entry(")
            .and_then(|id| id.strip_suffix(')'))
            .and_then(|position| position.parse().ok())
            .expect("an entry");
        lookup.index().expect("the index").link_to(position)
    });
    shell.press("shift-f10");
    shell.expect_bounds("Copy link", "the result's menu is open");
    shell.press("enter");
    let clipboard = shell.clipboard_text();
    assert_eq!(clipboard, Some(link), "Copy link copied the result's link");
    shell.expect_copied_on(&format!("id:lookup-result-{chosen}"));
    // A press on a row reads it and closes the list.
    shell.click("id:lookup-result-0");
    assert_eq!(shell.read(entry_name), first);
    assert!(!shell.read_app(|app| app.lookup.results_shown()));
    // An explicit activation keeps history and Find in the resulting reader.
    let in_lookup =
        |shell: &mut Shell| shell.update(|root, window, cx| super::has_keyboard(root, window, cx));
    assert!(in_lookup(&mut shell));
    shell.press("alt-left");
    assert_eq!(shell.page(), page, "Back belongs to the clicked reader");
    shell.press("alt-right");
    assert_eq!(shell.read(entry_name), first);
    shell.press("ctrl-f");
    shell.expect_unclipped("Find");
    shell.press("escape");
    shell.update(|root, window, cx| window.focus(&root.focus, cx));
    assert!(!in_lookup(&mut shell));
    shell.press("ctrl-k");
    assert!(shell.lookup_open(), "Ctrl+K keeps Lookup open");
    assert!(
        in_lookup(&mut shell),
        "Ctrl+K puts the keyboard in the field"
    );
    // The results again: the press chose row 0 for the key list too, so Enter reads it, not
    // the row the arrows left.
    shell.update_and_notify(|root| root.app.lookup.open_results());
    shell.press("enter");
    assert_eq!(
        shell.read(entry_name),
        first,
        "Enter reads the row the press chose"
    );
    shell.press("escape");
    assert!(
        !shell.lookup_open(),
        "Escape after a row press closes Lookup"
    );
    // A search and all its arrow previews are one visit. Open two copies
    // explicitly to exercise the distinct Recent rows below.
    shell.update_app(|app| {
        let index = app.lookup.index().unwrap();
        let copies = index
            .search("fire bolt")
            .into_iter()
            .filter(|&at| index.items[at].entry.name == "Fire Bolt")
            .take(2)
            .collect::<Vec<_>>();
        assert_eq!(copies.len(), 2);
        for at in copies {
            app.lookup.open_position(at);
        }
        app.lookup.set_query("fire");
        app.lookup.close_results();
        app.lookup.close();
    });
    // Ctrl+K opens on the last words, selected, so typing replaces them.
    shell.press("ctrl-k");
    shell.type_text("goblin");
    assert_eq!(
        shell.lookup_query(),
        "goblin",
        "the old words were selected"
    );
    // Words that find nothing show no entry, and so no action of one.
    let goblin = shell.read(entry_name);
    assert!(goblin.is_some(), "goblin opens an entry");
    shell.type_text("zzqx");
    assert_eq!(shell.read_app(|app| app.lookup.match_count()), 0);
    assert!(
        shell.read_app(|app| matches!(
            app.lookup.showing(),
            crate::lookup::panel_view::Showing::Nothing
        )),
        "Nothing found shows no entry"
    );
    for _ in 0.."zzqx".len() {
        shell.press("backspace");
    }
    assert_eq!(shell.read(entry_name), goblin, "the match opens again");
    // With the keyboard in the field, Ctrl+K closes Lookup; once more opens it on its words.
    shell.press("ctrl-k");
    assert!(!shell.lookup_open(), "Ctrl+K in the field closes");
    shell.press("ctrl-k");
    assert!(shell.lookup_open());
    // Clear empties the field and the reader; then Generate NPC holds an unsaved NPC.
    shell.click("Clear");
    assert!(shell.read_app(|app| matches!(
        app.lookup.showing(),
        crate::lookup::panel_view::Showing::Nothing
    )));
    // With no words, Lookup lists the entries this window opened last, newest first, each
    // place once: the one Clear took off the screen leads. A press opens one again.
    let recent = shell.read_app(|app| app.lookup.recent());
    let titles: Vec<&str> = recent.iter().map(|row| row.title.as_str()).collect();
    assert_eq!(
        titles.first().copied(),
        goblin.as_deref(),
        "the entry Clear took away leads the recent entries: {titles:?}"
    );
    assert!(
        (2..=5).contains(&recent.len())
            && recent
                .iter()
                .enumerate()
                .all(|(at, row)| recent[..at].iter().all(|other| other.recent != row.recent)),
        "a few recent entries, each place once: {titles:?}"
    );
    // Two entries of one title (Fire Bolt, opened from two packages) both stay, and each drawn
    // row says what tells it apart.
    let shared: Vec<String> = recent
        .iter()
        .filter(|row| titles.iter().filter(|title| **title == row.title).count() > 1)
        .map(|row| format!("{} · {}", row.title, row.detail))
        .collect();
    assert!(
        shared.len() >= 2
            && shared
                .iter()
                .enumerate()
                .all(|(at, name)| !shared[..at].contains(name) && shell.bounds(name).is_some()),
        "rows of one title each show what tells them apart: {shared:?} of {titles:?}"
    );
    assert!(shell.bounds("id:lookup-recent-1").is_some());
    shell.capture("run-lookup__01-recent-entries__1200x800");
    shell.click("id:lookup-recent-1");
    assert_eq!(
        shell.read(entry_name),
        Some(recent[1].title.clone()),
        "a recent entry opens"
    );
    shell.expect_no_target("id:lookup-recent-0", "the reader folds Recent");
    shell.expect_unclipped("Generate NPC");
    shell.click("id:lookup-recent-open");
    shell.expect_unclipped("id:lookup-recent-0");
    shell.click("Hide recent");
    // The entry Back would open, picked from an empty reader, is that step: Back then goes on
    // to the one before it, and Forward returns.
    shell.click(crate::lookup::SEARCH_NAME);
    shell.type_text("goblin");
    shell.click("Clear");
    let recent = shell.read_app(|app| app.lookup.recent());
    shell.click("id:lookup-recent-0");
    assert_eq!(shell.read(entry_name), Some(recent[0].title.clone()));
    shell.capture("run-lookup__01a-before-mouse-back__1200x800");
    let lookup_hint = |shell: &mut Shell, expected: &str| {
        let back = shell.expect_unclipped("id:lookup-back");
        shell.expect_unclipped("Close Lookup");
        shell.update(|_, window, cx| {
            window.dispatch_event(pointer::hover(back.center()), cx);
        });
        shell.wait(std::time::Duration::from_secs(1));
        let shown = shell.shows_text(expected);
        shell.update(|_, window, cx| {
            window.dispatch_event(
                pointer::hover(gpui::point(gpui::px(1.0), gpui::px(1.0))),
                cx,
            );
        });
        shown
    };
    shell.click(crate::lookup::SEARCH_NAME);
    assert!(
        lookup_hint(&mut shell, "Back in Lookup (Alt+Left)"),
        "Lookup shows the key while it owns Back"
    );
    shell.update(|root, window, cx| window.focus(&root.focus, cx));
    assert!(
        lookup_hint(&mut shell, "Back in Lookup"),
        "the window now owns Back"
    );
    mouse(&mut shell, Back);
    assert_eq!(shell.page(), page, "mouse Back belongs to Lookup");
    shell.capture("run-lookup__01b-mouse-back__1200x800");
    shell.expect_unclipped("Forward in Lookup");
    shell.expect_unclipped("Close Lookup");
    assert_eq!(
        shell.read(entry_name),
        Some(recent[1].title.clone()),
        "Back after a recent entry goes to the one before it"
    );
    mouse(&mut shell, Forward);
    assert_eq!(shell.page(), page, "mouse Forward belongs to Lookup");
    shell.capture("run-lookup__01c-mouse-forward__1200x800");
    assert_eq!(
        shell.read(entry_name),
        Some(recent[0].title.clone()),
        "Forward returns to the recent entry"
    );
    // Back to an empty reader for Generate NPC.
    assert_eq!(shell.lookup_query(), "");
    shell.click_through(&["Clear entry", "Generate NPC"]);
    let npc = shell.read_app(|app| app.lookup.generated_name().map(str::to_owned));
    // Reroll want rolls the want again; the name and the other parts stay (#1104).
    let held = |shell: &mut Shell| {
        shell
            .read(|root| root.app.lookup.generated().cloned())
            .expect("the held NPC")
    };
    shell.click("NPC name");
    shell.press("ctrl-a backspace");
    assert!(shell.shows_text("Type a name first."));
    shell.replace_in("NPC name", npc.as_deref().unwrap());
    assert!(shell.has_text(|words| words.starts_with("Will save ") && words.ends_with(".md")));
    shell.replace_in("NPC look", "Brass spectacles");
    let before = held(&mut shell);
    assert_eq!(before.attributes[0], "Brass spectacles");
    for _ in 0..16 {
        shell.click("Reroll want");
        if held(&mut shell).attributes[2] != before.attributes[2] {
            break;
        }
    }
    let after = held(&mut shell);
    assert_ne!(after.attributes[2], before.attributes[2], "Reroll want");
    assert_eq!(
        (&after.name, &after.attributes[..2]),
        (&before.name, &before.attributes[..2]),
        "the name and the other parts stay"
    );
    // Reroll all on Lookup's card, and its Undo: the NPC from before comes back.
    let undo = crate::gui::kit::npc_card::UNDO_REROLL;
    shell.click("Reroll look");
    assert_ne!(held(&mut shell).attributes[0], "Brass spectacles");
    shell.press("ctrl-t ctrl-t");
    shell.click(undo);
    assert_eq!(
        held(&mut shell),
        after,
        "a single reroll restores the custom look"
    );
    let discard = shell.expect_unclipped("id:lookup-discard-npc").center();
    shell.click("Reroll all");
    assert_eq!(
        shell.expect_unclipped("id:lookup-discard-npc").center(),
        discard
    );
    // The search previews a different object. Its draft and the held card keep their own words.
    let journey = shell.update_app(|app| {
        let id = app.timeline.add(crate::timeline::Kind::Travel, None);
        app.timeline
            .edit_event(&id, |event| event.notes = "Through Quillgate".into());
        id
    });
    shell.click(crate::lookup::SEARCH_NAME);
    shell.type_text("Quillgate");
    shell.click("id:lookup-unsaved-show");
    shell.click(undo);
    assert_eq!(
        (
            held(&mut shell),
            shell.read_app(|app| {
                let row = app.timeline.position(&journey).unwrap();
                app.timeline.events()[row].notes.clone()
            })
        ),
        (after.clone(), "Through Quillgate".to_owned()),
        "Undo reroll all restores the NPC and leaves the other draft intact"
    );
    shell.click("Clear");
    shell.expect_no_target(undo, "the Undo is used up");
    // Discard lets the NPC go with its Undo, which brings it back whole, card and all.
    shell.click("id:lookup-discard-npc");
    assert!(
        shell.read(|root| root.app.lookup.generated().is_none()),
        "Discard lets the NPC go"
    );
    let undo_discard = crate::design::outcome::UndoStep::of(
        crate::design::outcome::Verb::Discard,
        after.name.clone(),
    )
    .label();
    shell.capture("run-lookup__04b-npc-discarded__1200x800");
    shell.click(&undo_discard);
    assert_eq!(
        held(&mut shell),
        after,
        "Undo discard brings the NPC back whole"
    );
    assert!(
        shell.bounds(&undo_discard).is_none() && shell.bounds("Reroll all").is_some(),
        "the Undo is used up, and the card is the view again"
    );
    shell.click(crate::lookup::SEARCH_NAME);
    shell.type_text("goblin");
    assert!(
        shell.read(entry_name).is_some(),
        "the search opens an entry over the card"
    );
    // Emptying the field from the keyboard keeps the entry and the unsaved NPC.
    for _ in 0.."goblin".len() {
        shell.press("backspace");
    }
    assert_eq!(shell.lookup_query(), "");
    assert_eq!(
        shell.read_app(|app| app.lookup.generated_name().map(str::to_owned)),
        npc,
        "the unsaved NPC stays"
    );
    shell.expect_no_target("Generate NPC", "the held NPC owns this slot");
    // Each shorter word opens its own best match; the last one stays on screen.
    assert!(shell.read(entry_name).is_some(), "an entry stays on screen");
    // Clear empties the search, and the unsaved NPC stays held: it is not the search's.
    shell.type_text("goblin");
    shell.click("Clear");
    assert_eq!(
        shell.read_app(|app| app.lookup.generated_name().map(str::to_owned)),
        npc,
        "Clear keeps the unsaved NPC"
    );
    shell.replace_in(crate::lookup::SEARCH_NAME, "???");
    shell.click("id:lookup-new-1");
    shell.click("Clear");
    shell.update_app(|app| app.lookup.show_card());
    assert!(
        shell.read_app(|app| app.lookup.create_error().is_none()),
        "the location refusal belongs to its search"
    );
    // A new location made while the NPC is held keeps it: only Save, Discard or a new roll
    // ends it.
    shell.click(crate::lookup::SEARCH_NAME);
    shell.type_text("Qorvax Wharf");
    shell.click("id:lookup-new-1");
    let campaign = shell.campaign().path;
    assert!(
        campaign.join("Locations/Qorvax Wharf.md").exists(),
        "New location made the note"
    );
    assert_eq!(
        shell.read_app(|app| app.lookup.generated_name().map(str::to_owned)),
        npc,
        "a new location keeps the unsaved NPC"
    );
    let undo = |name: &str| {
        crate::design::outcome::UndoStep::of(crate::design::outcome::Verb::Create, name).label()
    };
    shell.settle();
    shell.expect_unclipped(&undo("Qorvax Wharf"));
    shell.capture("run-lookup__04c-location__1200x800");
    // Both an unsaved link and a location named by Where protect the note.
    let location = campaign.join("Locations/Qorvax Wharf.md");
    let event = shell.update_app(|app| {
        let event = app.timeline.add(crate::timeline::Kind::Travel, None);
        app.timeline.edit_event(&event, |row| {
            row.notes = "Meet at [[Qorvax Wharf]].".into();
        });
        event
    });
    shell.click(&undo("Qorvax Wharf"));
    assert!(
        location.exists(),
        "the unsaved Timeline note needs the location"
    );
    shell.update_app(|app| {
        app.timeline.edit_event(&event, |row| {
            row.notes.clear();
            row.place = "Qorvax Wharf".into();
        });
    });
    shell.click(&undo("Qorvax Wharf"));
    assert!(
        location.exists(),
        "the unsaved Where field needs the location"
    );
    shell.update_app(|app| app.timeline.save());
    shell.click(&undo("Qorvax Wharf"));
    assert!(
        location.exists(),
        "the saved Where field needs the location"
    );
    assert!(shell.has_text(|words| words.contains("Timeline.md links")));
    shell.update_app(|app| {
        app.timeline.remove(&event);
        app.timeline.save();
    });
    shell.click(&undo("Qorvax Wharf"));
    assert!(!campaign.join("Locations/Qorvax Wharf.md").exists());
    shell.update_app(|app| app.lookup.show_card());
    assert_eq!(held(&mut shell), after);
    shell.click("id:lookup-save-npc");
    shell.settle();
    let path = campaign.join("NPCs").join(format!("{}.md", after.name));
    assert!(path.exists());
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("Brass spectacles")
    );
    shell.click(&undo(&after.name));
    assert!(!path.exists());
    assert_eq!(held(&mut shell), after);
    shell.expect_unclipped("id:lookup-save-npc");
    shell.capture("run-lookup__04d-restored__1200x800");
    // A read of the content that fails offers Try again, which reads the content again.
    shell.update_app(|app| app.lookup.stop_reading());
    assert!(shell.read_app(|app| app.lookup.error().is_some()));
    assert!(
        !shell.shows_text("Reading content…"),
        "a failed read does not say it is reading"
    );
    shell.capture("run-lookup__05-read-failed__1200x800");
    shell.click("Try again");
    shell.expect_index();
    assert!(shell.read_app(|app| app.lookup.error().is_none()));
    let undo = crate::gui::kit::npc_card::UNDO_REROLL;
    // Help takes the first card to World. A second card stays in Lookup.
    shell.update_app(|app| app.lookup.show_card());
    shell.click("Reroll look");
    shell.click(crate::lookup::USE_OWN_NAMES);
    shell.click(undo);
    let world_card = |shell: &mut Shell| {
        shell.read_app(|app| {
            app.world_page
                .card(&app.lookup.index().unwrap())
                .unwrap()
                .npc
        })
    };
    assert_eq!(
        world_card(&mut shell),
        after,
        "names help keeps the previous Look"
    );
    shell.press("ctrl-k");
    shell.click("Generate NPC");
    shell.replace_in(Query::under("lookup-panel", "NPC look"), "Silver whistle");
    let second = held(&mut shell);
    shell.click(Query::under("lookup-panel", "Reroll look"));
    shell.click(crate::lookup::USE_OWN_NAMES);
    assert_eq!(
        world_card(&mut shell),
        after,
        "help leaves the World NPC alone"
    );
    shell.press("ctrl-k");
    shell.click(Query::under("lookup-panel", undo));
    assert_eq!(held(&mut shell), second, "help returns Lookup's full card");
    // Visiting Trackers keeps the Discard's Undo.
    let discard = |shell: &mut Shell| {
        shell.update_app(|app| app.lookup.show_card());
        shell.click("id:lookup-discard-npc");
        let name = shell.read_app(|app| app.lookup.discarded_name().map(str::to_owned));
        let undo = crate::design::outcome::UndoStep::of(
            crate::design::outcome::Verb::Discard,
            name.expect("Discard keeps the NPC for its Undo"),
        )
        .label();
        shell.expect_bounds(&undo, "Discard offers its Undo");
        undo
    };
    let undo_discard = discard(&mut shell);
    shell.update_app(|app| app.lookup.toggle_trackers());
    shell.update_app(|app| app.lookup.toggle_trackers());
    shell.expect_unclipped(&undo_discard);
    // Another campaign ends it, so it cannot restore the NPC there.
    shell.update_app(|app| app.lookup.generate());
    let undo_discard = discard(&mut shell);
    let (home, other) = shell.read_app(|app| {
        let home = app.campaigns.active_campaign().unwrap().id;
        let other = app
            .campaigns
            .all()
            .iter()
            .map(|campaign| campaign.id)
            .find(|id| *id != home)
            .expect("a second campaign");
        (home, other)
    });
    for campaign in [other, home] {
        shell.update_and_notify(|root| root.app.campaigns.choose(Some(campaign)));
    }
    assert!(
        shell.read_app(|app| app.lookup.discarded_name().is_none())
            && shell.bounds(&undo_discard).is_none(),
        "a campaign change ends the Discard's Undo"
    );
}

/// Escape in the search field closes Lookup.
#[test]
fn escape_in_the_field_closes() {
    let mut shell = Shell::new("lookup-escape", Seed::Campaign);
    // At its narrowest, Lookup's result rows shorten their details by whole words, never inside a
    // word. Long names leave little room for their details.
    let campaign = shell.campaign().path;
    for name in [
        "Firelit Watchkeeper of the Gates",
        "Firelit Warden of the Eastern Road",
        "Firelit Keeper of the Long Winter",
        "Firelit Keeper of the Long Winter Night",
    ] {
        std::fs::write(
            campaign.join(format!("{name}.md")),
            crate::library::note_text(name, "rule", None),
        )
        .unwrap();
    }
    shell.focus_window_again();
    shell.update(|_, _, cx| crate::gui::kit::edge::set_column_width("lookup", Some(0.0), cx));
    shell.press("ctrl-k");
    shell.expect_index();
    shell.type_text("firelit");
    assert_eq!(
        shell.read_app(|app| app
            .lookup
            .result_rows()
            .iter()
            .filter(|row| row.title.starts_with("Firelit"))
            .count()),
        4
    );
    let details: Vec<String> = shell.read_app(|app| {
        app.lookup
            .result_rows()
            .into_iter()
            .map(|row| row.detail)
            .collect()
    });
    let shown: Vec<String> = shell
        .texts()
        .into_iter()
        .filter_map(|(text, _)| text.strip_prefix(" · ").map(str::to_owned))
        .collect();
    assert!(
        shown.iter().any(|words| words.ends_with('…')),
        "a detail is shortened at this width: {shown:?} {:?}",
        shell.read_app(|app| app
            .lookup
            .result_rows()
            .into_iter()
            .map(|r| (r.title, r.detail))
            .collect::<Vec<_>>())
    );
    for words in &shown {
        let fitted = details.iter().any(|detail| {
            detail == words
                || words.strip_suffix('…').is_some_and(|kept| {
                    detail.starts_with(kept)
                        && detail[kept.len()..].starts_with(' ')
                        && !kept.trim_end().ends_with('·')
                })
        });
        assert!(fitted, "{words:?} is a row's detail cut at a whole word");
    }
    // Show all of a wide search lists hundreds of rows: they are measured once, and frames
    // with the same results and room measure nothing again.
    shell.press("ctrl-a");
    shell.type_text("a");
    let measured = |shell: &mut Shell| shell.read(|root| root.pages.lookup.measured);
    let before = measured(&mut shell);
    let indexed = crate::gui::kit::key_list::ROWS_INDEXED.get();
    shell.click("id:lookup-show-all");
    let rows = shell.read_app(|app| app.lookup.result_count());
    assert!(rows > 512, "Show all lists many rows: {rows}");
    let once = measured(&mut shell);
    assert!(
        crate::gui::kit::key_list::ROWS_INDEXED.get() - indexed < 200,
        "Show all builds only visible keys"
    );
    // A row is made, and its detail fitted, only when it comes into view.
    assert!(
        once - before < 200,
        "Show all fits only the rows in view: {} measures for {rows} rows",
        once - before
    );
    // Only the rows in view are made: the last row is not, until the list scrolls to it.
    shell.expect_bounds("id:lookup-result-5", "a row in view is made");
    assert!(
        !shell.has_target(&format!("id:lookup-result-{}", rows - 1)),
        "Show all makes only the rows in view"
    );
    for _ in 0..3 {
        shell.update(|_, window, _| window.refresh());
    }
    assert_eq!(
        measured(&mut shell),
        once,
        "unchanged frames measure no result row again"
    );
    // Choose beyond the first page, then reopen on the same words. Enter
    // must read that reference even when the list reuses the same matches.
    let chosen = 12;
    shell.update_and_notify(|root| {
        let lookup = &mut root.app.lookup;
        lookup.results().open(lookup, chosen);
    });
    let reference = shell.read_app(|app| app.lookup.result_id(chosen).expect("a match"));
    shell.press("escape ctrl-k");
    let selected = |shell: &mut Shell| {
        shell.read(|root| {
            let lookup = &root.app.lookup;
            let row = root
                .pages
                .lookup
                .result_keys
                .active(lookup.result_count())?;
            lookup
                .result_row(row)?
                .selected
                .then(|| lookup.result_id(row))
                .flatten()
        })
    };
    assert_eq!(
        selected(&mut shell).as_ref(),
        Some(&reference),
        "reopen on the selected row"
    );
    shell.expect_unclipped(&format!("id:lookup-result-{chosen}"));
    // A fresh reading of the same files keeps both the search's keyboard
    // choice and the place the user has scrolled to.
    shell.update(|root, _, _| {
        root.pages
            .lookup
            .result_keys
            .scroll()
            .scroll_to_item_strict(50, gpui::ScrollStrategy::Top);
    });
    let anchor = shell.expect_unclipped("id:lookup-result-51");
    shell.reload_index(None);
    assert_eq!(shell.expect_unclipped("id:lookup-result-51"), anchor);
    assert_eq!(selected(&mut shell).as_ref(), Some(&reference));
    shell.press("enter");
    assert_eq!(
        selected(&mut shell),
        Some(reference),
        "Enter keeps the reference"
    );
    shell.press("escape");
    assert!(!shell.lookup_open());
    // The review's walk-through: two Timeline events found by one word, at the Mill. One moves
    // to the Ford while Lookup is closed; Lookup opens again on the same words, with the same
    // count and width, and that row says Ford, not Mill.
    shell.update_app(|app| {
        let timeline = &mut app.timeline;
        for title in ["Watchfire road", "Watchfire crossing"] {
            timeline.add(crate::timeline::Kind::Travel, None);
            let event = timeline.events_mut().last_mut().expect("the new event");
            event.title = title.to_owned();
            event.place = "Mill".to_owned();
        }
    });
    let place_shown = |shell: &mut Shell, place: &str| {
        shell.has_text(|text| text.starts_with(" · ") && text.contains(place))
    };
    shell.press("ctrl-k ctrl-a");
    shell.type_text("Watchfire");
    let count = shell.read_app(|app| app.lookup.match_count());
    let preview = shell.read_app(|app| app.lookup.showing());
    shell.right_click("id:lookup-result-1");
    shell.click(Query::menu("Copy link"));
    shell.expect_copied_on("id:lookup-result-1");
    assert_eq!(
        shell.read_app(|app| app.lookup.showing()),
        preview,
        "copy leaves the first event open"
    );
    let from_menu = shell.clipboard_text();
    shell.click(crate::lookup::SEARCH_NAME);
    shell.press("down shift-f10");
    shell.click(Query::menu("Copy link"));
    shell.expect_copied_on("id:lookup-result-1");
    assert_eq!(
        shell.clipboard_text(),
        from_menu,
        "both keys and pointer copy the second event"
    );
    let event_link = |shell: &mut Shell| {
        shell.read_app(|app| {
            let crate::lookup::panel_view::Showing::Written(at) = app.lookup.showing() else {
                panic!("expected an event")
            };
            let crate::lookup::WrittenIn::Event(id) = &app.lookup.written_at(at).unwrap().place
            else {
                panic!("expected an event")
            };
            let at = app.timeline.position(id).unwrap();
            crate::timeline::reference(&app.timeline.events()[at], app.timeline.shape().days()[at])
        })
    };
    assert_eq!(
        shell.clipboard_text(),
        Some(event_link(&mut shell)),
        "the row copies its own event"
    );
    assert!(
        place_shown(&mut shell, "Mill") && !place_shown(&mut shell, "Ford"),
        "both events show the Mill"
    );
    shell.press("escape");
    shell.update_app(|app| {
        let event = app
            .timeline
            .events_mut()
            .iter_mut()
            .find(|event| event.title == "Watchfire crossing")
            .expect("the second event");
        event.place = "Ford".to_owned();
    });
    shell.press("ctrl-k");
    assert_eq!(shell.lookup_query(), "Watchfire");
    assert_eq!(shell.read_app(|app| app.lookup.match_count()), count);
    assert!(
        place_shown(&mut shell, "Ford"),
        "the moved event's row says Ford: {:?}",
        shell
            .visible_words()
            .filter(|text| text.starts_with(" · "))
            .collect::<Vec<_>>()
    );
    shell.replace_in(crate::lookup::SEARCH_NAME, "Watchfire crossing");
    shell
        .update(|_, _, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("Before".into())));
    shell.click("id:lookup-copy-event");
    assert_eq!(
        shell.clipboard_text(),
        Some(event_link(&mut shell)),
        "the reader copies the single event"
    );
    shell.click("Show the results");
    shell.expect_unclipped("id:lookup-result-0");
    let other = shell.read_app(|app| {
        let home = app.campaigns.active_campaign().unwrap().id;
        app.campaigns
            .all()
            .iter()
            .find(|campaign| campaign.id != home)
            .unwrap()
            .id
    });
    assert!(shell.read_app(|app| matches!(
        app.lookup.showing(),
        crate::lookup::panel_view::Showing::Written(_)
    )));
    shell.update_and_notify(|root| root.app.campaigns.choose(Some(other)));
    shell.expect_index();
    assert!(
        shell.lookup_query().is_empty(),
        "a different campaign has its own search"
    );
    assert!(shell.read_app(|app| app.lookup.recent().is_empty()
        && app.lookup.showing() == crate::lookup::panel_view::Showing::Nothing));
    shell.click(crate::lookup::SEARCH_NAME);
    shell.type_text("Watchfire");
    assert!(
        !place_shown(&mut shell, "Ford"),
        "the old event is gone from search"
    );
    shell.press("escape");
}

/// A link to several package files works even before a campaign is open.
#[test]
fn lookup_reader_layout() {
    let views = crate::gui::harness::layout(
        "lookup-reader",
        Seed::Empty,
        |shell| {
            shell.press("ctrl-k");
            shell.expect_index();
            let (ids, label) = shell.read_app(|app| {
                assert!(app.lookup.campaign().is_none());
                let index = app.lookup.index().unwrap();
                let mut entries = index
                    .search("dragon")
                    .into_iter()
                    .map(|at| &index.items[at])
                    .filter(|item| !item.owner.is_empty() && item.entry.kind == "creature");
                let one = entries.next().expect("first package entry");
                let two = entries.next().expect("second package entry");
                (
                    vec![
                        crate::lookup::NoteFile::of(&one.entry),
                        crate::lookup::NoteFile::of(&two.entry),
                    ],
                    format!("{} · {}", two.owner, two.entry.path),
                )
            });
            let chosen = ids[1].id();
            let source = ids[0].id();
            let several = crate::lookup::card::Destination::Several {
                files: ids,
                heading: Some("Lair".into()),
                words: "Dragon#Lair|The den".into(),
            };
            shell.update_and_notify(|root| root.app.lookup.open_id(source));
            let choose = |shell: &mut Shell| {
                shell.update_and_notify(|root| assert!(root.app.lookup.open_destination(&several)));
                shell.expect_unclipped("Cancel");
                assert!(shell.shows_text("Dragon#Lair|The den"));
            };
            for action in ["Cancel", "Back in Lookup", "escape"] {
                choose(shell);
                if action == "escape" {
                    shell.press(action);
                } else {
                    shell.click(action);
                }
                assert!(shell.lookup_open());
                assert!(shell.read_app(|app| app.lookup.reader.link_choices().is_empty()));
                assert_eq!(shell.read_app(|app| app.lookup.current_id()), Some(source));
            }
            choose(shell);
            shell.click(&label);
            assert_eq!(shell.read_app(|app| app.lookup.current_id()), Some(chosen));
            let arrows = |shell: &mut Shell| {
                ["id:lookup-back", "id:lookup-forward"].map(|id| shell.expect_unclipped(id))
            };
            let slots = arrows(shell);
            shell.click("Back in Lookup");
            assert_eq!(slots, arrows(shell));
            assert_eq!(shell.read_app(|app| app.lookup.current_id()), Some(source));
            shell.click("Forward in Lookup");
            assert_eq!(shell.read_app(|app| app.lookup.current_id()), Some(chosen));
        },
        |shell| {
            let divider = shell.expect_unclipped("Resize Lookup column");
            for action in ["Campaign name", "Add campaign", "id:campaign-browse-add"] {
                let control = shell.expect_unclipped(action);
                assert!(
                    control.right() <= divider.left(),
                    "{action} overlaps Lookup"
                );
            }
            shell.expect_unclipped("Back in Lookup");
            shell.expect_unclipped("Close Lookup");
            shell.expect_unclipped("Open in Library");
            shell.expect_unclipped("Clear entry");
            shell.update(|root, _, _| {
                let id = root.app.lookup.current_id().unwrap();
                root.pages.lookup.jump.scroll(id).bounds().size
            })
        },
    );
    assert!(views.narrow.height > views.minimum.height);
    assert!(views.desktop.height > views.compact.height);
    assert!(views.tall.height > views.desktop.height);
    assert!(
        views.desktop.width >= views.compact.width && views.full_4k.width >= views.desktop.width
    );
}

/// A short card ends beside its actions. The details scroll when space runs out.
#[test]
fn lookup_card_layout() {
    let views = crate::gui::harness::layout(
        "lookup-card",
        Seed::Campaign,
        |shell| {
            shell.show_page(crate::Page::Sessions);
            shell.press("ctrl-k");
            shell.expect_index();
            let close = shell.expect_unclipped("Close Lookup");
            let entries = shell.read_app(|app| {
                let index = app.lookup.index().unwrap();
                index
                    .search("dragon")
                    .into_iter()
                    .filter(|&at| index.items[at].entry.kind == "creature")
                    .take(3)
                    .collect::<Vec<_>>()
            });
            assert_eq!(entries.len(), 3);
            for at in entries {
                shell.update_app(|app| app.lookup.open_position(at));
            }
            shell.click("Back in Lookup");
            shell.expect_unclipped("Back in Lookup");
            shell.expect_unclipped("Forward in Lookup");
            shell.expect_unclipped("Open in Library");
            shell.expect_unclipped("Keep Lookup open");
            assert_eq!(shell.expect_unclipped("Close Lookup"), close);
            shell.click("Clear entry");
            shell.click("Generate NPC");
            shell.update_and_notify(|root| {
                root.app.lookup.set_generated_name(&"Quillback ".repeat(14));
                for part in 0..3 {
                    root.app.lookup.set_generated_attribute(
                        part,
                        &"The ferryman wears brass spectacles. ".repeat(6),
                    );
                }
            });
            shell.click("Reroll look");
            shell.expect_unclipped(crate::gui::kit::npc_card::UNDO_REROLL);
        },
        |shell| {
            shell.expect_unclipped("Reroll all");
            shell.expect_unclipped("Discard");
            let save = shell.expect_unclipped("Save NPC");
            let want = shell.expect_bounds("NPC want", "the last detail");
            assert!(
                save.top() - want.bottom() < crate::gui::theme::L * 6.,
                "keep the save path close to Want"
            );
            let height = save.top() - shell.expect_unclipped(crate::lookup::SEARCH_NAME).bottom();
            let path =
                "People and customs in the ferry districts and the highlands of the north.md";
            let file = shell.campaign().path.join(path);
            std::fs::write(file, "<!-- splat:rolls key=npc-name dice=1d2 -->\n\n| d2 | Name |\n|---|---|\n| 1-2 | Ferryman |\n\n<!-- splat:rolls key=npc-want dice=1d6 -->\n\n| d6 | Want |\n|---|---|\n| 1 | Tally |\n").unwrap();
            shell.reload_index(None);
            shell.click("Reroll all");
            let open = format!("Open {path}");
            shell.scroll_into_view(&open);
            shell.expect_unclipped(&open);
            shell.expect_unclipped("Save NPC");
            shell.expect_unclipped(crate::gui::kit::npc_card::UNDO_REROLL);
            let size = shell.size();
            shell.capture(&format!(
                "lookup-card__sources__{}x{}",
                f32::from(size.width),
                f32::from(size.height)
            ));
            height
        },
    );
    assert!(
        views.narrow > views.minimum,
        "height reveals more details until the card fits"
    );
    assert!(
        views.full_4k <= views.desktop + crate::gui::theme::L,
        "spare space stays after the card"
    );
}

/// Nothing found says so, and offers New NPC for the typed name.
#[test]
fn nothing_found_offers_new_entries() {
    let mut shell = Shell::new("lookup-new", Seed::Campaign);
    std::fs::write(
        shell.campaign().path.join("Quay.md"),
        "# Quay\n\nVisit Qorvax Pier.\n",
    )
    .unwrap();
    shell.reload_index(None);
    shell.press("ctrl-k");
    shell.expect_index();
    shell.type_text("Qorvax Pier");
    assert_eq!(shell.read_app(|app| app.lookup.match_count()), 1);
    assert!(!shell.shows_text("Show 1 result"));
    shell.click("Show the results");
    shell.expect_unclipped("id:lookup-result-0");
    shell.click("Create a new note");
    shell.expect_unclipped("New NPC “Qorvax Pier”");
    shell.click("New location “Qorvax Pier”");
    assert!(
        shell
            .campaign()
            .path
            .join("Locations/Qorvax Pier.md")
            .exists()
    );
    shell.click(crate::lookup::SEARCH_NAME);
    shell.press("ctrl-a");
    shell.type_text("Zzyzx Qwerty");
    assert_eq!(shell.read_app(|app| app.lookup.match_count()), 0);
    assert!(shell.has_target("New NPC “Zzyzx Qwerty”"));
    shell.press("enter");
    assert!(shell.has_text(|text| text.contains("No entries or notes match. Try fewer words.")));
    assert!(shell.has_text(|text| text == "Create “Zzyzx Qwerty”"));
    // #979: whether the name is new is worked out with the matches, once for the words; a quiet
    // frame asks no index for the name (counted where the indexes answer it).
    let looked = || crate::lookup::NAMES_LOOKED_UP.get();
    let before = looked();
    assert!(before > 0, "the typed words were looked up");
    shell.frame_cost(3);
    assert_eq!(looked(), before, "a quiet frame looks up no name");
    assert!(shell.has_target("New NPC “Zzyzx Qwerty”"));
    shell.capture("lookup-new__01-nothing-found__1200x800");
    // A name an entry has without its kind tag (`Frightened [Condition]`) is no new name.
    shell.press("ctrl-a");
    shell.type_text("frightened");
    assert!(
        shell.read_app(|app| app.lookup.new_name()).is_none(),
        "an entry has the name"
    );
    for query in ["type:npc ", "type:npc Zzyzx Qwerty"] {
        shell.replace_in(crate::lookup::SEARCH_NAME, query);
        shell.press("enter");
        assert!(
            shell.read_app(|app| app.lookup.match_count() == 0 && app.lookup.new_name().is_none())
                && !shell.has_target("id:lookup-new-0"),
            "a filtered search never offers to create a note named {query:?}"
        );
    }
    shell.replace_in(crate::lookup::SEARCH_NAME, "Twilight Guild");
    shell.type_in("Place for new note", "Qorvax Pier");
    shell.press("enter");
    let pier = shell.campaign().path.join("Locations/Qorvax Pier.md");
    let words = std::fs::read(&pier).unwrap();
    std::fs::remove_file(&pier).unwrap();
    shell.reload_index(None);
    assert!(
        shell.shows_text("Qorvax Pier · Unavailable"),
        "a named creation keeps its missing place"
    );
    shell.click("id:lookup-new-1");
    assert!(
        shell.read_app(|app| app.lookup.create_error().is_some()),
        "a missing parent blocks the named creation"
    );
    std::fs::write(pier, words).unwrap();
    shell.reload_index(None);
    shell.type_in("Place for new note", "Qorvax Pier");
    shell.press("enter");
    assert!(
        shell.read_app(|app| app.lookup.create_error().is_none()),
        "a replacement ends the named refusal"
    );
    shell.click("Create by type");
    assert!(
        shell.has_text(|words| words.contains("No type or place")),
        "Plain note explains the omission"
    );
    shell.press("escape");
    shell.choose_menu("Create by type", "Create organization");
    let guild = shell
        .campaign()
        .path
        .join("Organizations/Twilight Guild.md");
    let created = std::fs::read_to_string(guild).unwrap();
    assert!(created.contains("splat_type: organization"));
    assert!(created.contains("Qorvax Pier"));
    // Even a long name leaves both actions on one line. Each keeps its full accessible name.
    let mut shell = Shell::with_size(
        "lookup-new",
        Seed::Campaign,
        gpui::size(gpui::px(960.0), gpui::px(1080.0)),
    );
    shell.press("ctrl-k");
    shell.expect_index();
    let name = "Zzyzx Qwerty of the Long Grey Marches";
    shell.type_text(name);
    let npc = shell
        .bounds(&format!("New NPC “{name}”"))
        .expect("New NPC for the long name");
    let place = shell
        .bounds(&format!("New location “{name}”"))
        .expect("New location for the long name");
    assert!(
        place.top() == npc.top() && place.left() == npc.right() + crate::gui::theme::S,
        "the actions share one line at 960 px: {npc:?} {place:?}"
    );
    // Both targets end inside the panel's text edge. Clear now sits inside the field.
    let edge = shell
        .expect_bounds(crate::lookup::SEARCH_NAME, "field edge")
        .right();
    assert!(shell.expect_unclipped("Clear").right() < edge);
    for action in [npc, place] {
        assert!(
            action.right() <= edge + gpui::px(0.5),
            "{action:?} ends at the text edge {edge:?}"
        );
    }
    for (action, word) in [(npc, "New NPC"), (place, "New location")] {
        let whole = format!("{word} “{name}”");
        let tipped = |shell: &mut Shell| shell.text_bounds(|words| words == whole);
        assert!(tipped(&mut shell).is_none(), "no hover yet on {word}");
        shell.update(|_, window, cx| {
            window.dispatch_event(pointer::hover(action.center()), cx);
        });
        shell.wait(std::time::Duration::from_secs(1));
        let tip = tipped(&mut shell).expect("the hover shows the whole words");
        assert!(
            tip.top() >= npc.bottom().max(place.bottom())
                || tip.bottom() <= npc.top().min(place.top()),
            "{word} hint {tip:?} must clear both actions {npc:?} {place:?}"
        );
        if action == npc {
            shell.capture("lookup-new__02-long-name__960x1080");
        }
    }
    shell.click(&format!("New NPC “{name}”"));
    shell.settle();
    let campaign = shell.campaign();
    let path = campaign.path.join(format!("NPCs/{name}.md"));
    let undo =
        crate::design::outcome::UndoStep::of(crate::design::outcome::Verb::Create, name).label();
    let id = shell.read_app(|app| app.lookup.current_id().unwrap());
    assert!(
        shell.update(
            |root, window, cx| root.pages.lookup.jump.writing(window, cx)
                == Some((campaign.id, id))
        ),
        "The new NPC takes the caret in Lookup"
    );
    shell.update_app(|app| {
        app.world_page
            .reader
            .open_log(campaign.id, id, name, "Keep my line")
    });
    shell.expect_unclipped(&undo);
    shell.click(&undo);
    assert!(path.exists() && shell.read_app(|app| app.world_page.reader.unsaved(id)));
    assert!(shell.has_text(|words| words.contains("unsaved changes")));
    let title = shell
        .text_bounds(|words| words == name)
        .expect("the new NPC's title");
    assert!(title.right() <= edge, "the whole title fits: {title:?}");
    shell.capture("lookup-new__03-undo-refused__960x1080");
    shell.update_app(|app| {
        app.world_page
            .reader
            .discard_log(campaign.id, id, "Keep my line")
    });
    shell.click(&undo);
    assert!(!path.exists());
    let moor = world_entry(&mut shell, "Places/Moor.md", "Moor", "location", "");
    shell.reload_index(None);
    shell.click(crate::lookup::SEARCH_NAME);
    shell.replace_in(crate::lookup::SEARCH_NAME, "goblin");
    shell.click_through(&["Clear", "Generate NPC"]);
    shell.type_in("Place for new note", "Moor");
    shell.press("enter");
    let location = campaign.path.join("Places/Moor.md");
    let data = std::fs::read(&location).unwrap();
    std::fs::remove_file(&location).unwrap();
    shell.reload_index(None);
    shell.capture("lookup-new__04-unavailable__960x1080");
    assert!(
        shell.has_text(|text| text.contains("Moor") && text.contains("Unavailable")),
        "the unverified place remains named"
    );
    shell.click("Save NPC");
    shell.click("Place for new note");
    shell.capture("lookup-new__05-clear-place__960x1080");
    shell.click("Clear place");
    assert!(
        shell.read_app(|app| app.lookup.create_error().is_none()),
        "clearing the place clears the refusal"
    );
    std::fs::write(&location, data).unwrap();
    shell.reload_index(None);
    shell.type_in("Place for new note", "Moor");
    shell.press("enter");
    shell.replace_in("NPC name", "Moor Warden");
    shell.replace_in("NPC want", "A boat of my own");
    shell.press("ctrl-s");
    shell.settle();
    let warden = campaign.path.join("NPCs/Moor Warden.md");
    assert!(warden.exists(), "Save writes the warden");
    let written = std::fs::read_to_string(&warden).unwrap();
    assert!(
        written.contains("Places/Moor"),
        "Save writes the warden’s place"
    );
    let id = shell.read_app(|app| app.lookup.current_id().unwrap());
    let undo =
        crate::design::outcome::UndoStep::of(crate::design::outcome::Verb::Create, "Moor Warden")
            .label();
    // Start a second card after the press but before the window takes the answer.
    shell.update(|root, _, cx| {
        let index = root.app.lookup.index().unwrap();
        let item = &index.items[index.position(id).unwrap()];
        let press = root
            .app
            .world_page
            .footer_plain(
                &crate::design::outcome::PaneFrame::new(),
                Some((item, None)),
                &index,
                &campaign,
                |_, _| (),
            )
            .into_iter()
            .filter_map(|line| line.press_undo())
            .find(|press| press.id == crate::world::FooterAct::UndoCreation(id))
            .unwrap();
        root.undo_creation(id, press.ticket, cx);
        root.app.lookup.generate();
        root.app.lookup.set_generated_name("Boatman");
    });
    shell.settle();
    assert_eq!(
        std::fs::read_to_string(&warden).ok(),
        Some(written.clone()),
        "a card started during the check needs its slot"
    );
    shell.update_app(|app| {
        app.lookup.discard_generated();
        app.lookup.open_id(id);
    });
    shell.click(&undo);
    assert_eq!(
        std::fs::read_to_string(&warden).ok(),
        Some(written),
        "Lookup needs room to restore the warden"
    );
    shell.update_app(|app| app.lookup.undo_discard_generated());
    assert_eq!(
        shell
            .read_app(|app| app.lookup.generated_name().map(str::to_owned))
            .as_deref(),
        Some("Boatman"),
        "the later discard still has its Undo"
    );
    shell.click("id:lookup-save-npc");
    shell.update_app(|app| app.lookup.open_id(id));
    shell.click(&undo);
    assert!(!warden.exists(), "saving Boatman frees the slot for Undo");
    assert_eq!(
        shell.read_app(|app| app.lookup.generated().unwrap().attributes[2].clone()),
        "A boat of my own",
        "Undo restores the warden’s Want"
    );
    assert_eq!(
        shell.read_app(|app| app
            .lookup
            .generated_place()
            .and_then(|p| p.id(app.lookup.index()?.as_ref()))),
        Some(moor),
        "Undo restores the warden’s place"
    );
}

/// After a restart a retained parent can be missing in both creation hosts.
#[test]
fn a_missing_place_survives_recovery_until_cleared() {
    const NAME: &str = "lookup-recover-place";
    let mut shell = Shell::sized(NAME, Seed::Campaign, 960., 640.);
    shell.show_page(crate::Page::World);
    world_entry(&mut shell, "Places/Moor.md", "Moor", "location", "");
    shell.reload_index(None);
    shell.click_through(&["New ▾", "Generate NPC"]);
    shell.type_in("Place for new note", "Moor");
    shell.press("enter");
    shell.replace_in("NPC name", "The ferryman");
    shell.show_page(crate::Page::Sessions);
    shell.press("ctrl-k");
    shell.click("Generate NPC");
    shell.click(Query::under("lookup-panel", "Place for new note"));
    shell.type_text("Moor");
    shell.press("enter");
    shell.replace_in(Query::under("lookup-panel", "NPC name"), "The toll keeper");
    shell.advance_clock(std::time::Duration::from_secs(2));
    shell.settle();
    shell.update_app(|app| app.recovery.finish_writes(true));
    std::fs::remove_file(shell.campaign().path.join("Places/Moor.md")).unwrap();
    let mut shell = shell.restart(NAME, crate::gui::harness::Exit::Crash);
    shell.show_page(crate::Page::World);
    shell.reload_index(None);
    shell.update_and_notify(|root| root.app.world_page.press_show_held());
    for label in ["World", "Lookup"] {
        if label == "Lookup" {
            shell.show_page(crate::Page::Sessions);
            shell.click("Lookup");
            shell.update_and_notify(|root| root.app.lookup.show_card());
        }
        assert!(
            shell.has_text(|text| text.contains("Moor") && text.contains("Unavailable")),
            "{label} names the missing place on recovery"
        );
        shell.click("Save NPC");
        shell.click("Place for new note");
        shell.capture(&format!("lookup-recover-place__{label}__960x640"));
        shell.expect_no_target(
            "Clear place (checked)",
            "the unavailable place is still set",
        );
        if label == "World" {
            shell.click(Query::child("world-new-place", "clear", "Clear place"));
        } else {
            shell.click("Clear place");
        }
        shell.click("Save NPC");
        shell.settle();
        let held = shell.read_app(|app| {
            if label == "World" {
                app.world_page.has_generated()
            } else {
                app.lookup.generated().is_some()
            }
        });
        assert!(!held, "{label} saves the recovered card after Clear");
    }
}

/// A World entry of `kind` at `path` in the open campaign.
pub(crate) fn world_entry(
    shell: &mut Shell,
    path: &str,
    name: &str,
    kind: &str,
    fields: &str,
) -> uuid::Uuid {
    let id = splat::character::stable_id(path);
    let file = shell.read_app(|app| app.campaigns.active_campaign().unwrap().path.join(path));
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(
        file,
        splat::content::formats::fixture(
            "World.md",
            &format!(
                "splat_id: {id}\nsplat_kind: world\nsplat_name: {name}\nsplat_world:\n  type: {kind}\n{fields}"
            ),
            &format!("\n# {name}\n\nA note for tonight.\n"),
        )
        .unwrap(),
    )
    .unwrap();
    id
}

/// The fixture's run in progress, opened as Resume opens it.
fn open_run(shell: &mut Shell) {
    shell.update(|root, _, cx| {
        let campaign = root.app.campaigns.active_campaign().unwrap();
        let modules = root.app.campaigns.modules().to_vec();
        root.app.encounters.refresh_now(&campaign, &modules);
        let path = root
            .app
            .encounters
            .saved_runs()
            .iter()
            .find(|run| run.encounter == crate::fixtures::RUN)
            .expect("the fixture's saved run")
            .path
            .clone();
        root.app.encounters.open_saved_run(&path, &campaign);
        root.show_page(crate::Page::Run, cx);
    });
    assert!(shell.read_app(|app| app.encounters.has_run()));
}

/// Lookup uses the same inline fields as World. A field change saves pending prose first
/// so its Undo preserves that text.
#[test]
fn npc_in_lookup() {
    let mut shell = Shell::new("npc-in-lookup", Seed::Campaign);
    shell.expect_index();
    let guard = shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        index
            .items
            .iter()
            .find(|item| item.entry.name == "Guard")
            .map(|item| item.entry.id)
            .expect("the Guard stat block")
    });
    let place = world_entry(
        &mut shell,
        "Locations/Watch House.md",
        "Watch House",
        "location",
        "",
    );
    let rook = world_entry(
        &mut shell,
        "NPCs/Rook Ambry.md",
        "Rook Ambry",
        "npc",
        &format!("  creature: {{id: {guard}}}\n  in: {{id: {place}}}\n"),
    );
    shell.reload_index(Some(rook));
    open_run(&mut shell);
    shell.press("ctrl-k");
    shell.type_text("Rook Ambry");
    assert_eq!(shell.read(entry_name).as_deref(), Some("Rook Ambry"));
    shell.expect_no_target("Edit Rook Ambry", "The fields are already here");
    for name in [
        "Change Status",
        "Change Home base",
        "Change Part of",
        "Add Rook Ambry to the fight",
        "Add to Log",
        "Change Stat block",
        "Change Place",
        "Guard",
        "Watch House",
        "File and source",
    ] {
        shell.expect_bounds(name, &format!("{name} shows"));
    }
    shell.capture("npc-in-lookup__01-npc-with-stat-block-and-place__1200x800");
    // The run behind Lookup has a separate Add to fight… button.
    let add = shell.expect_unclipped("Add Rook Ambry to the fight");
    assert!(
        crate::gui::kit::probe::find_all("Add to fight").contains(&add)
            && !crate::gui::kit::probe::find_all("Add to fight…").contains(&add),
        "a known stat block adds immediately from Lookup"
    );
    // Add to fight: one press, and Rook joins the run under his own name.
    shell.click("Add Rook Ambry to the fight");
    assert!(
        shell.read_app(|app| app.encounters.run().is_some_and(|run| run
            .state()
            .participants
            .iter()
            .any(|p| p.name == "Rook Ambry"))),
        "Rook Ambry joined the run"
    );
    // The run's Undo takes him back, so the run is as it was before the link below.
    let undo = crate::gui::kit::probe::unique_name(|name| {
        name.starts_with("Undo") && name.contains("add Rook Ambry")
    })
    .expect("the run's Undo of the add");
    shell.click(&undo);
    assert!(
        shell.read_app(|app| app.encounters.run().is_some_and(|run| !run
            .state()
            .participants
            .iter()
            .any(|p| p.name == "Rook Ambry"))),
        "Undo takes Rook Ambry out of the run"
    );
    // The stat block link opens the Guard, a creature, with its stat block, and adds nothing.
    shell.click("Guard");
    assert_eq!(shell.read(entry_name).as_deref(), Some("Guard"));
    shell.expect_bounds("File and source", "the Guard reads as an entry");
    shell.capture("npc-in-lookup__02-npc-stat-block-link__1200x800");
    shell.click_through(&["id:lookup-back", "Watch House"]);
    assert_eq!(shell.read(entry_name).as_deref(), Some("Watch House"));
    shell.capture("npc-in-lookup__03-npc-place-link__1200x800");
    // Rook moves and makes a promise; the DM writes both down without leaving the fight.
    let north = world_entry(
        &mut shell,
        "Locations/North Gate.md",
        "North Gate",
        "location",
        "",
    );
    shell.reload_index(Some(north));
    shell.click("id:lookup-back");
    assert_eq!(shell.read(entry_name).as_deref(), Some("Rook Ambry"));
    shell.click("Text");
    shell.press("ctrl-end enter");
    shell.type_text("Never names the captain. Owes Nell a favour.");
    shell.type_in("Change Place", "North");
    shell.expect_unclipped("North Gate");
    shell.capture("npc-in-lookup__04-place-picker-in-lookup__1200x800");
    shell.click("North Gate");
    shell.expect_no_target("Find a location", "The chosen place closes the picker");
    shell.expect_no_target("Save changes", "The field commits when chosen");
    let path = shell.read_app(|app| {
        app.campaigns
            .active_campaign()
            .unwrap()
            .path
            .join("NPCs/Rook Ambry.md")
    });
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(
        saved.contains("Never names the captain. Owes Nell a favour.")
            && saved.contains("North Gate")
            && !saved.contains(&place.to_string())
            && !saved
                .split("## Log")
                .next()
                .unwrap()
                .contains("Watch House"),
        "The field commit writes the new place and line: {saved}"
    );
    shell.reload_index(Some(rook));
    shell.expect_bounds(
        "Undo change to Place",
        "the result has its Undo in Lookup's footer",
    );
    shell.capture("npc-in-lookup__05-npc-edit-saved-in-lookup__1200x800");
    // A package's entry at the same relative path is another note: Rook's Undo is not its, and
    // shows again on Rook (the result's owner is the item on screen: `world::NoteOwner`).
    let twin = shell.read_app(|app| app.campaigns.modules()[0].path.join("NPCs/Rook Ambry.md"));
    std::fs::create_dir_all(twin.parent().unwrap()).unwrap();
    std::fs::write(&twin, crate::library::note_text("Pack Rook", "rule", None)).unwrap();
    shell.reload_index(None);
    shell.click(crate::lookup::SEARCH_NAME);
    shell.press("ctrl-a");
    shell.type_text("Pack Rook");
    assert_eq!(shell.read(entry_name).as_deref(), Some("Pack Rook"));
    assert!(
        crate::gui::kit::probe::names()
            .iter()
            .all(|name| !name.starts_with("Undo change to")),
        "a package's entry at Rook's path shows no Undo of Rook's: {:?}",
        crate::gui::kit::probe::names()
    );
    shell.press("ctrl-a");
    shell.type_text("Rook Ambry");
    assert_eq!(shell.read(entry_name).as_deref(), Some("Rook Ambry"));
    // Rook's Undo shows on Rook again: the press fails the test when it is not drawn.
    shell.click("Undo change to Place");
    let undone = std::fs::read_to_string(&path).unwrap();
    assert!(
        !undone.contains("North Gate") && undone.contains("Owes Nell a favour"),
        "Undo takes the place back and keeps the typed words: {undone}"
    );
    // Ctrl+S goes to the text whose editor has the keyboard, Lookup's before the page's.
    // The World page shows the Watch House, Lookup shows Rook; each has typed words.
    shell.press("escape");
    shell.update(|root, _, cx| root.show_page(crate::Page::World, cx));
    shell.click(&format!("id:world-note-{}", place.as_u128() as u64));
    shell.click("Text");
    shell.press("ctrl-end");
    shell.type_text(" The lamps stay lit.");
    shell.press("ctrl-k");
    shell.type_text("Rook Ambry");
    assert_eq!(shell.read(entry_name).as_deref(), Some("Rook Ambry"));
    shell.expect_no_target("Edit Rook Ambry", "No separate form in Lookup");
    // Both editors are present. Only Rook’s editor in Lookup should receive these words.
    let texts = crate::gui::kit::probe::find_all("Text");
    assert_eq!(texts.len(), 2, "both texts are drawn");
    shell.click(Query::under(
        ("lookup-entry", rook.as_u128() as u64),
        "Text",
    ));
    shell.press("ctrl-end");
    shell.type_text(" Sleeps at the gate.");
    shell.press("ctrl-s");
    let house = shell.read_app(|app| {
        app.campaigns
            .active_campaign()
            .unwrap()
            .path
            .join("Locations/Watch House.md")
    });
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("Sleeps at the gate."),
        "Ctrl+S in Lookup's text saves Lookup's note"
    );
    assert!(
        !std::fs::read_to_string(&house)
            .unwrap()
            .contains("The lamps stay lit."),
        "and not the page's"
    );
    assert!(
        shell.read_app(|app| app.world_page.reader.texts().any_unsaved()),
        "the page's text keeps its words"
    );
}

/// The fight form retains the chosen source and the initiative if saving the NPC fails.
#[test]
fn npc_joins_from_world() {
    let name = "world-add-to-fight";
    npc_joins(
        Shell::new(name, Seed::Groups),
        "1200x800",
        "adding Goblin Wave",
    );
    npc_joins(
        Shell::new(name, Seed::Campaign),
        "1200x800",
        "Replace the file with this fight",
    );
    npc_joins(
        Shell::small(name, Seed::Campaign),
        "960x640",
        "Save as a new file",
    );
}

fn npc_joins(mut shell: Shell, size: &str, choice: &str) {
    shell.expect_index();
    let path = "NPCs/Mill Warden.md";
    let npc = world_entry(&mut shell, path, "Mill Warden", "npc", "");
    shell.reload_index(Some(npc));
    open_run(&mut shell);
    shell.show_page(crate::Page::World);
    shell.update_app(|app| app.world_page.press_note(npc));
    let add = shell.expect_unclipped("Add Mill Warden to the fight");
    assert!(
        crate::gui::kit::probe::find_all("Add to fight…").contains(&add),
        "an NPC without a stat block opens a form"
    );
    shell.click("Add Mill Warden to the fight");
    shell.click("Stat block");
    shell.type_text("zzzzzz");
    assert!(shell.shows_text("No choices match. Try fewer words."));
    shell.replace_in("Find a stat block", "Guard");
    shell.press("enter");
    shell.expect_unclipped("Stat block value");
    shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        let at = index.creatures_matching("Guard", 1)[0];
        let item = &index.items[index.position(npc).unwrap()];
        let form = app.world_page.reader.join_view(item, &index, None).unwrap();
        assert_eq!(
            form.stat_block,
            Some((at, format!("Guard · {}", index.items[at].owner))),
            "the chosen stat block keeps its source"
        );
    });
    shell.type_in("Initiative", "x");
    let fault = "Initiative must be a whole number.";
    assert!(
        shell.shows_text(fault),
        "show the correction as soon as the field is invalid"
    );
    shell.press("enter");
    shell.expect_unclipped("Initiative");
    shell.replace_in("Initiative", "17");
    assert!(!shell.shows_text(fault));
    let file = shell.campaign().path.join(path);
    let outside = "An outside change.\n";
    std::fs::write(&file, outside).unwrap();
    shell.press("enter");
    assert!(shell.has_text(|text| text.contains("To add without saving")));
    assert_eq!(shell.page(), crate::Page::World);
    let participants = |shell: &mut Shell| {
        shell.read_app(|app| {
            app.encounters
                .run()
                .unwrap()
                .state()
                .participants
                .iter()
                .filter(|p| p.name == "Mill Warden")
                .count()
        })
    };
    assert_eq!(participants(&mut shell), 0);
    shell.click("Save this as their stat block");
    let run_path = shell.read_app(|app| app.encounters.run().unwrap().path().unwrap().to_owned());
    let original = std::fs::read(&run_path).unwrap();
    std::fs::write(&run_path, b"outside").unwrap();
    shell.click("Initiative");
    shell.press("enter");
    shell.settle();
    shell.expect_unclipped("Initiative");
    let refused = shell.page() == crate::Page::World
        && participants(&mut shell) == 0
        && shell.has_text(|words| words.contains("changed on disk"));
    assert!(
        refused,
        "World keeps the unsaved link and reports the run refusal"
    );
    std::fs::write(&run_path, original).unwrap();
    shell.click("Initiative");
    shell.press("enter");
    assert_eq!(participants(&mut shell), 1);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), outside);

    // In Lookup the note succeeds first. Its refresh must leave one editable form.
    let path = "NPCs/Bridge Warden.md";
    let npc = world_entry(&mut shell, path, "Bridge Warden", "npc", "");
    shell.reload_index(Some(npc));
    shell.show_page(crate::Page::World);
    // World has an independent unfinished form for the same NPC.
    shell.update_app(|app| {
        use crate::world::model::{JoinAct, TitleAct};
        let index = app.lookup.index().unwrap();
        let item = &index.items[index.position(npc).unwrap()];
        let campaign = app.campaigns.active_campaign();
        let reader = &mut app.world_page.reader;
        reader.press_title(TitleAct::AddToFight(None), item, &index, campaign.as_ref());
        reader.join_act(
            JoinAct::Initiative("14".into()),
            item,
            &index,
            campaign.as_ref(),
        );
    });
    shell.press("ctrl-k");
    shell.type_text("Bridge Warden");
    shell.click("Add Bridge Warden to the fight");
    shell.click("Stat block");
    shell.type_text("Guard");
    shell.press("enter");
    shell.type_in("Initiative", "19");
    let original = shell.read_app(|app| app.encounters.run().unwrap().id());
    let saved_run = std::fs::read(&run_path).unwrap();
    let note = shell.campaign().path.join(path);
    let before = std::fs::read(&note).unwrap();
    let mut linked = None;
    use crate::Page::{Run, World};
    enum Step {
        Adding,
        Refused,
        Resolved,
        Retry,
    }
    // The save choice disappears when the note succeeds. The form goes
    // only when the run also succeeds.
    for (step, form_open, save, refused, count, page) in [
        (Step::Adding, true, Some(true), false, 0, World),
        (Step::Refused, true, None, true, 0, World),
        (Step::Resolved, true, None, false, 0, Run),
        (Step::Retry, false, None, false, 1, Run),
    ] {
        match step {
            Step::Adding => {}
            Step::Refused => {
                std::fs::write(&run_path, b"outside").unwrap();
                let focus = shell.read_window(|window, cx| window.focused(cx)).unwrap();
                shell.press("enter");
                assert!(
                    shell.read_window(|window, _| focus.is_focused(window)),
                    "refused NPC Enter keeps initiative focus"
                );
                shell.settle();
                shell.expect_unclipped("Initiative");
                linked = Some(std::fs::read(&note).unwrap());
                if choice != "adding Goblin Wave" {
                    shell.capture(&format!("world-add-to-fight__01-refused-in-lookup__{size}"));
                }
            }
            Step::Resolved => {
                shell.click("Close Lookup");
                shell.click("Back to fight");
                if choice == "adding Goblin Wave" {
                    std::fs::write(&run_path, &saved_run).unwrap();
                    let count = |shell: &mut Shell| {
                        shell.read_app(|app| {
                            app.encounters.run().unwrap().state().participants.len()
                        })
                    };
                    let before = count(&mut shell);
                    shell.press("ctrl-g");
                    shell.click("Find a group");
                    shell.type_text(crate::fixtures::GROUP_GOBLINS);
                    shell.press("enter");
                    shell.type_in("Initiative total for Goblin Wave", "12");
                    shell.press("enter");
                    assert_eq!(
                        count(&mut shell),
                        before + 3,
                        "the other group joins after the original bytes return"
                    );
                } else {
                    shell.click(choice);
                }
                shell.press("ctrl-k");
                shell.type_text("Bridge Warden");
                let copied = shell.read_app(|app| app.encounters.run().unwrap().id() != original);
                assert!(
                    copied == (choice == "Save as a new file")
                        && shell.has_target("Undo change to Stat block"),
                    "{choice} keeps the note Undo and adopts the selected file"
                );
            }
            Step::Retry => {
                shell.click("Initiative");
                shell.press("enter");
            }
        }
        let (form, world, joined) = shell.read_app(|app| {
            let index = app.lookup.index().unwrap();
            let item = &index.items[index.position(npc).unwrap()];
            let reader = &app.lookup.reader;
            let campaign = app.campaigns.active_campaign().unwrap();
            let form = reader.join_view(item, &index, Some(&campaign));
            let form = form.is_some() == form_open
                && form.is_none_or(|view| {
                    reader
                        .title_facts(item, &index, Some(&campaign))
                        .add
                        .is_none()
                        && view.initiative == "19"
                        && view.side == "enemies"
                        && view.save == save
                        && view
                            .stat_block
                            .is_some_and(|(_, name)| name.starts_with("Guard"))
                });
            let joined = app
                .encounters
                .run()
                .unwrap()
                .state()
                .participants
                .iter()
                .filter(|p| p.name == "Bridge Warden")
                .map(|p| p.initiative)
                .collect::<Vec<_>>();
            let world = app
                .world_page
                .reader
                .join_view(item, &index, Some(&campaign))
                .map(|view| view.initiative);
            (form, world, joined)
        });
        let file = std::fs::read(&note).unwrap();
        let kept = linked
            .as_ref()
            .map_or(file == before, |bytes| *bytes != before && file == *bytes);
        let reason = shell.has_text(|words| words.contains("changed on disk"));
        assert_eq!(
            (form, world.as_deref(), kept, reason, joined, shell.page()),
            (true, Some("14"), true, refused, vec![Some(19); count], page),
            "Lookup and World forms, note, refusal, roster and page at {size} after {}",
            match step {
                Step::Adding => "choosing the stat block",
                Step::Refused => "the note refresh",
                Step::Resolved => choice,
                Step::Retry => "retrying the saved link",
            }
        );
    }
}

fn entry_name(root: &crate::gui::SplatRoot) -> Option<String> {
    let crate::lookup::panel_view::Showing::Entry(at) = root.app.lookup.showing() else {
        return None;
    };
    root.app
        .lookup
        .index()
        .and_then(|index| index.items.get(at).map(|item| item.entry.name.clone()))
}

/// FD6: a result row shortens by whole parts. The kind goes first, then the parts after the fault.
/// The file stays whole while the fault shortens to whole words and then to its mark; the file is
/// cut last. No cut is inside a word or ends on a separator before `…`. The measure here is one
/// unit a character.
#[test]
fn result_detail_shortens_by_whole_parts() {
    use super::panel::fitted_detail;
    use crate::gui::icons;
    let width = |text: &str| format!(" · {text}").chars().count();
    let room = |text: &str| width(text);
    let fit = |detail: &str, room: usize| fitted_detail(detail, &|text| width(text) <= room);
    let mark = icons::WARN;
    let fault = format!("{mark} Same note in two files");
    let path = "NPCs/Rook Ambry copy.md";
    let detail = format!("{path} · NPC · {fault} · Campaign");
    // A cut keeps whole words of `whole` and ends with `…`.
    let whole_cut = |cut: &str, whole: &str| {
        cut.strip_suffix('…').is_some_and(|kept| {
            whole.starts_with(kept)
                && whole[kept.len()..].starts_with(' ')
                && !kept.trim_end().ends_with('·')
        })
    };
    assert_eq!(fit(&detail, room(&detail)), detail, "whole");
    let no_kind = format!("{path} · {fault} · Campaign");
    assert_eq!(fit(&detail, room(&no_kind)), no_kind, "kind first");
    let file_and_fault = format!("{path} · {fault}");
    assert_eq!(
        fit(&detail, room(&file_and_fault)),
        file_and_fault,
        "then after the fault"
    );
    let cut = fit(&detail, room(&file_and_fault) - 1);
    let rest = cut
        .strip_prefix(&format!("{path} · "))
        .unwrap_or_else(|| panic!("the file stays whole: {cut:?}"));
    assert!(
        whole_cut(rest, &fault),
        "the fault ends on a whole word: {cut:?}"
    );
    let file_and_mark = format!("{path} · {mark}");
    assert_eq!(
        fit(&detail, room(&file_and_mark)),
        file_and_mark,
        "the mark stays"
    );
    let short = fit(&detail, room(&file_and_mark) - 1);
    let file = short
        .strip_suffix(&format!(" · {mark}"))
        .unwrap_or_else(|| panic!("the mark stays: {short:?}"));
    assert!(
        whole_cut(file, path),
        "the file ends on a whole word: {short:?}"
    );
    assert_eq!(fit(&detail, 4), "", "no room");
    assert_eq!(fit("", 200), "", "empty");
    let first = format!("{fault} · World note · Campaign");
    assert_eq!(fit(&first, room(&fault)), fault, "fault first");
    let first_cut = fit(&first, room(&fault) - 1);
    assert!(whole_cut(&first_cut, &fault), "{first_cut:?}");
    let plain = "Monster · CR 1/4 · Small humanoid (goblinoid) · SRD 5.1";
    let plain_cut = fit(plain, room("Monster · CR 1/4 · Small humanoid"));
    assert!(whole_cut(&plain_cut, plain), "{plain_cut:?}");
    let long =
        format!("NPCs/The Venerable Watchkeeper of the Northern Gate copy.md · NPC · {fault}");
    let long_cut = fit(&long, room(&format!("NPCs/The Venerable… · {mark}")));
    assert_eq!(
        long_cut,
        format!("NPCs/The Venerable… · {mark}"),
        "long file"
    );
}
