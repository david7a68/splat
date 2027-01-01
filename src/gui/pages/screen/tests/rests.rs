//! Rests from the party tile, D&D Beyond's answers, and its rolls.
use super::*;
use crate::settings::Account::{Connected, NotConnected};
use crate::timeline::Kind as Event;

const FILE: &str = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
  { "id": "wide", "col": 0, "row": 0, "cols": 12, "rows": 4, "tabs": [{ "id": "view", "kind": "party" }] },
  { "id": "narrow", "col": 0, "row": 4, "cols": 3, "rows": 5, "tabs": [{ "id": "view", "kind": "party" }] } ] } ] }"#;
const LONG: &str = "id:screen-table-4:wide-view-party-long";
const REFUSED: &str = "This sign-in cannot edit this character on D&D Beyond.";

/// Signed in to D&D Beyond with every sheet read, tonight's session in play and no fight open.
fn resting(name: &str) -> Shell {
    let mut shell = at(name, SIZES[1]);
    connect(&mut shell);
    new_session(&mut shell);
    write_screen(&mut shell, FILE);
    shell
}

fn connect(shell: &mut Shell) {
    shell.update_app(|app| app.settings.simulate(Connected));
    shell.wait_until("the party's sheets", |root| {
        let reader = &root.app.party.reader;
        let mut members = reader.members.iter();
        !reader.loading()
            && !reader.members.is_empty()
            && members.all(|member| reader.sheets.contains_key(&member.id))
    });
}

fn members(shell: &mut Shell) -> Vec<(String, String)> {
    shell.read_app(|app| {
        let members = app.party.reader.members.iter();
        members
            .map(|member| (member.id.clone(), member.name.clone()))
            .collect()
    })
}

/// How many events of `kind` the Timeline has.
fn count(shell: &mut Shell, kind: Event) -> usize {
    shell.read_app(|app| {
        let events = app.timeline.events().iter();
        events.filter(|event| event.kind == kind).count()
    })
}

/// The long rests of the Timeline, the oldest first.
fn long_rests(shell: &mut Shell) -> Vec<String> {
    shell.read_app(|app| {
        let events = app.timeline.events().iter();
        let rests = events.filter(|event| event.kind == Event::LongRest);
        rests.map(|event| event.id.clone()).collect()
    })
}

/// How many times the page says `words`.
fn said(shell: &mut Shell, words: &str) -> usize {
    painted(shell).matches(words).count()
}

fn rests(shell: &mut Shell) -> usize {
    count(shell, Event::LongRest) + count(shell, Event::ShortRest)
}

fn receipt(shell: &mut Shell) -> (crate::design::ResultOrder, String) {
    shell.read_app(|app| app.rest_said(&crate::rests::AskedIn::Party).words.unwrap())
}

/// Each sheet takes the rest on its way, but not `failing`.
fn answer(shell: &mut Shell, failing: &[&str]) {
    for (id, _) in members(shell) {
        let taken = match failing.contains(&id.as_str()) {
            true => Err(REFUSED.to_owned()),
            false => Ok(()),
        };
        shell.update_app(move |app| app.simulate_rest_answer(&id, taken));
    }
    shell.wait(std::time::Duration::from_millis(50));
}

#[test]
fn a_party_rest_asks_and_undo_takes_only_its_event() {
    let mut shell = resting("screen-rests");
    let party = members(&mut shell);
    let sheets = party.len();
    let (last, name) = party.last().cloned().unwrap();
    shell.click(LONG);
    let ask = format!(
        "Take a long rest for the party? It goes to {sheets} sheets on D&D Beyond, which cannot undo it."
    );
    assert_eq!(said(&mut shell, &ask), 1, "one ask for two tiles");
    assert!(rests(&mut shell) == 0, "nothing before the answer");
    shell.capture("screen-rests__01-ask__1920x1080");
    shell.click("Take long rest");
    assert_eq!(rests(&mut shell), 1);
    answer(&mut shell, &[&last]);
    let fault = format!("{name}’s sheet did not take the long rest: {REFUSED}");
    assert_eq!(painted(&mut shell).matches(&fault).count(), 1);
    shell.capture("screen-rests__02-result__1920x1080");
    let took = format!(
        "D&D Beyond took the long rest for {} of {sheets} sheets.",
        sheets - 1
    );
    shell.expect_painted(&took, "the count");
    shell.click("Dismiss this message");
    shell.expect_absent(&fault, "the DM read it");
    shell.expect_painted(&took, "the sheet that refused stays in the count");
    // A, an unrelated B, and Undo of A.
    let before = count(&mut shell, Event::Day);
    shell.update_and_notify(|root| {
        let played = root.app.sessions.gv_played();
        root.app.timeline.add(Event::Day, played);
    });
    shell.click("Undo add Long rest");
    let now = (rests(&mut shell), count(&mut shell, Event::Day));
    assert_eq!(now, (0, before + 1));
    shell.expect_painted(&took, "what the sheets said stays");
    // The DM writes in the event: its Undo ends. The next question does not come under a result.
    shell.wait(std::time::Duration::from_secs(9));
    shell.update_app(|app| app.screen.add_grid("Grid 2").unwrap());
    shell.expect_unclipped("Window results");
    shell.click(LONG);
    let foot = shell.expect_unclipped("DM screen results");
    let bar = shell.bounds("Window results");
    let clear = |bar: Bounds<Pixels>| !bar.intersects(&foot);
    assert!(bar.is_none_or(clear), "{bar:?} over {foot:?}");
    shell.wait(std::time::Duration::from_secs(9));
    shell.expect_no_target("Window results", "it goes away by itself");
    shell.click("Take long rest");
    answer(&mut shell, &[]);
    shell.update_and_notify(|root| {
        let timeline = &mut root.app.timeline;
        let rest = timeline
            .events()
            .iter()
            .rfind(|event| event.kind == Event::LongRest);
        let id = rest.unwrap().id.clone();
        timeline.edit_event(&id, |event| event.notes = "We camp.".into());
    });
    shell.expect_no_target("Undo add Long rest", "it would take the DM's words");
    assert_eq!(rests(&mut shell), 1);

    // The reason of a sheet stays through the rest of another member, and ends when it takes one.
    load_note(&mut shell, "## Plan for tonight\n\n- [ ] Long rest\n");
    let file = session_file(&mut shell);
    let earlier = long_rests(&mut shell);
    shell.click_through(&[LONG, "Take long rest"]);
    answer(&mut shell, &[&last]);
    for (at, left) in [(0, 1), (sheets - 1, 0)] {
        let (id, name) = party[at].clone();
        // The result of the rest before can lie over the last row until it goes.
        shell.wait(std::time::Duration::from_secs(9));
        shell.expect_no_target("Window results", "it goes away by itself");
        let row = row_press(&mut shell, "table", "narrow", at);
        shell.right_click(&row);
        shell.click_through(&[&format!("Long rest for {name}…"), "Take long rest"]);
        shell.update_app(move |app| app.simulate_rest_answer(&id, Ok(())));
        shell.wait(std::time::Duration::from_millis(50));
        assert_eq!(said(&mut shell, &fault), left, "after the rest of {name}");
    }
    // The plan that kept a tick needs the reason, even after a different player's rest.
    let individual = receipt(&mut shell);
    assert!(individual.1.contains(&name));
    let original = shell.explicit_play().unwrap();
    shell.click("End play");
    assert_eq!(shell.explicit_play(), None);
    let ticked = fs::read_to_string(&file).unwrap();
    assert!(ticked.contains("- [x] Long rest"));
    let mine = ticked.replace("- [x] Long rest", "- [x] Long rest in the mill");
    fs::write(&file, &mine).unwrap();
    shell.click_through(&["Timeline", "Recent actions", "Undo add Long rest"]);
    assert_eq!(long_rests(&mut shell), earlier);
    assert_eq!(fs::read_to_string(&file).unwrap(), mine);
    assert_eq!(receipt(&mut shell), individual);
    shell.click("Session");
    let kept = "The plan keeps “Long rest” as it is.";
    let dismiss_plan = || Query::under("session-rests", "Dismiss this message");
    assert_eq!(shell.selected_session(), Some(original));
    shell.expect_painted(kept, "the plan explains Undo after End play");
    shell.expect_unclipped(dismiss_plan());
    shell.capture("screen-rests__06-ended-plan__1920x1080");
    shell.click("Resume play");
    assert_eq!(shell.explicit_play(), Some(original));
    shell.expect_painted(kept, "the warning belongs to this plan");
    shell.expect_unclipped(dismiss_plan());
    shell.capture("screen-rests__05-earlier-plan__1920x1080");
    shell.click_through(&["DM screen", "End play"]);
    new_session(&mut shell);
    let other = shell.explicit_play().unwrap();
    assert_ne!(other, original);
    shell.click("Session");
    assert_eq!(shell.selected_session(), Some(other));
    shell.expect_absent(kept, "the other plan did not keep a tick");
    shell.update_and_notify(move |root| root.app.sessions.open(original));
    assert_eq!(shell.selected_session(), Some(original));
    assert_eq!(shell.explicit_play(), Some(other));
    shell.expect_painted(kept, "the warning stays while another session is in play");
    shell.expect_unclipped(dismiss_plan());
    shell.click("id:plan-add-rest-button");
    shell.click_starting("Rest party (long");
    shell.expect_no_target("Take long rest", "this plan is not in play");
    let plan = crate::rests::AskedIn::Plan(original);
    assert!(shell.read_app(|app| app.rests.asked(&plan).is_none()));
    shell.press("escape");
    assert_eq!(long_rests(&mut shell), earlier);
    assert_eq!(receipt(&mut shell), individual);
    shell.click(dismiss_plan());
    shell.expect_absent(kept, "the DM dismissed the plan warning");
    shell.click("DM screen");
    assert_eq!(receipt(&mut shell), individual);
    shell.expect_absent(kept, "the warning ended on both pages");
    assert_eq!(fs::read_to_string(&file).unwrap(), mine);

    // Two sheets refuse: each has its reason, also in the smallest window.
    shell.click_through(&[LONG, "Take long rest"]);
    answer(&mut shell, &[&party[0].0, &party[1].0]);
    shell.resize(960., 640.);
    for (_, name) in &party[..2] {
        let fault = format!("{name}’s sheet did not take the long rest: {REFUSED}");
        shell.expect_painted(&fault, "the reason of each sheet");
    }
    shell.capture("screen-rests__04-two-refused__960x640");
    let dismiss = crate::gui::kit::probe::find_all("Dismiss this message");
    assert_eq!(dismiss.len(), 2, "each sheet has its own Dismiss");
    assert!(dismiss[0].bottom() <= dismiss[1].top());
    let refused = |i: usize| {
        format!(
            "{}’s sheet did not take the long rest: {REFUSED}",
            party[i].1
        )
    };
    shell.click_at(dismiss[0].center());
    shell.expect_absent(&refused(0), "the first refusal was dismissed");
    shell.expect_painted(&refused(1), "the other player still needs help");
    shell.expect_painted(
        "D&D Beyond took the long rest for 3 of 5 sheets.",
        "same receipt",
    );
    shell.click("Undo add Long rest");
    shell.expect_painted(&refused(1), "Undo only removes the Timeline event");
    shell.expect_absent(&refused(0), "Undo does not revive a dismissed refusal");
    shell.resize(1920., 1080.);
    // The reason of a refused Undo ends with the next rest.
    shell.click_through(&[LONG, "Take long rest"]);
    answer(&mut shell, &[]);
    let why = "The rest changed on disk.";
    shell.update_and_notify(|root| {
        let acts = &mut root.app.timeline.acts;
        let rest = acts.newest_first().next().unwrap().id;
        acts.blocked(rest, "The rest changed on disk.");
    });
    shell.expect_painted(why, "the reason of the Undo");
    shell.click_through(&[LONG, "Take long rest"]);
    answer(&mut shell, &[]);
    shell.click("Undo add Long rest");
    shell.expect_absent(why, "it was the reason of an older rest");
}

#[test]
fn a_rest_in_another_campaign_leaves_the_sheet_and_plan_warnings_alone() {
    use crate::fixtures::{CAMPAIGN, QUIET_CAMPAIGN};
    let mut shell = resting("screen-rest-campaigns");
    load_note(&mut shell, "## Plan for tonight\n\n- [ ] Long rest\n");
    let file = session_file(&mut shell);
    let (id, name) = members(&mut shell)[0].clone();
    shell.click_through(&[LONG, "Take long rest"]);
    answer(&mut shell, &[&id]);
    let ticked = fs::read_to_string(&file).unwrap();
    assert!(ticked.contains("- [x] Long rest"));
    let mine = ticked.replace("- [x] Long rest", "- [x] Long rest at the tower");
    fs::write(&file, &mine).unwrap();
    shell.click("Undo add Long rest");
    let failed = format!("{name}’s sheet did not take the long rest: {REFUSED}");
    let kept = "The plan keeps “Long rest” as it is.";
    shell.expect_painted(&failed, "the sheet refused the rest");
    shell.expect_painted(kept, "the reminder changed");

    for rest in [false, true] {
        shell.click_through(&["id:active-campaign", QUIET_CAMPAIGN, "Party"]);
        shell.expect_absent(&failed, "another campaign's sheet");
        shell.expect_absent(kept, "another campaign's plan");
        if rest {
            shell.new_member("Ana", "15", "22");
            shell.press("ctrl-s");
            new_session(&mut shell);
            shell.click_through(&["Party", "Rest party", "Rest party (short, no Hit Dice)"]);
            assert_eq!(count(&mut shell, Event::ShortRest), 1);
        }
        shell.click_through(&["id:active-campaign", CAMPAIGN, "Party"]);
        shell.expect_painted(&failed, "the sheet has not been asked again");
        shell.expect_painted(kept, "the first plan still needs attention");
        shell.expect_no_target("Undo add Short rest", "Undo ends with the campaign");
        assert_eq!(rests(&mut shell), 0);
        assert_eq!(fs::read_to_string(&file).unwrap(), mine);
    }
    shell.expect_painted(&format!("Session 1 · {kept}"), "Party names the first plan");
    let buttons = crate::gui::kit::probe::find_all("Dismiss this message");
    assert_eq!(buttons.len(), 2, "each reason has its own Dismiss");
    shell.capture("screen-rest-campaigns__returned__1920x1080");
    shell.click_at(buttons[1].center());
    shell.expect_absent(kept, "only the plan message was dismissed");
    shell.expect_painted(&failed, "the player still needs help");
}

#[test]
fn older_results_above_one_party_tile_leave_rests_and_hp_clear() {
    let mut shell = at("screen-rest-older", (1920., 1070.));
    connect(&mut shell);
    new_session(&mut shell);
    shell.update_app(|app| app.settings.simulate(NotConnected));
    let low = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
        { "id": "wide", "col": 0, "row": 5, "cols": 6, "rows": 3, "tabs": [{ "id": "view", "kind": "party" }] }
    ] } ] }"#;
    write_screen(&mut shell, low);
    shell.update_app(|app| {
        app.screen_kept.row_height = Some(100);
        app.screen.add_grid("Grid 2").unwrap();
    });
    shell.wait(std::time::Duration::from_secs(9));
    let long = shell.expect_unclipped(LONG);
    let short = shell.expect_unclipped(&LONG.replace("long", "short"));
    shell.click_at(long.center());
    assert_eq!(rests(&mut shell), 1);
    let closed = shell.expect_unclipped("Window results");
    let row = row_press(&mut shell, "table", "wide", 4);
    let hp = shell.expect_unclipped(&row);
    shell.capture_step("screen-rest-older__closed");
    shell.click("id:older-results");
    shell.settle();
    let open = shell.expect_unclipped("Window results");
    assert!(open.size.height > closed.size.height);
    assert_eq!(open.bottom(), closed.bottom());
    for target in [hp, short, long] {
        assert!(!open.intersects(&target), "{open:?} over {target:?}");
    }
    shell.capture_step("screen-rest-older__open");
    shell.click("id:older-results");
    assert_eq!(shell.expect_unclipped("Window results"), closed);
    shell.click("Undo add Long rest");
    assert_eq!(rests(&mut shell), 0);
}

#[test]
fn rest_refusals_layout() {
    let views = crate::gui::harness::layouts("rest-refusals", Seed::Campaign, |shell| {
        connect(shell);
        new_session(shell);
        write_screen(shell, FILE);
        let party = members(shell);
        shell.click_through(&[LONG, "Take long rest"]);
        answer(shell, &[&party[0].0, &party[1].0]);
        shell.capture_layout("rest-refusals-screen");
        let footer = shell.expect_unclipped("DM screen results");
        assert_eq!(
            crate::gui::kit::probe::find_all("Dismiss this message").len(),
            2
        );
        shell.click("Party");
        shell.capture_layout("rest-refusals-party");
        assert_eq!(shell.whole_rows("party-page-rest-dismiss"), 2);
        let sheet = shell.expect_unclipped("party-sheet-body");
        shell.click("Session");
        shell.capture_layout("rest-refusals-plan");
        assert_eq!(shell.whole_rows("session-plan-rest-dismiss"), 2);
        (footer.top(), sheet.size)
    });
    assert!(views.minimum.0 < views.narrow.0 && views.desktop.0 < views.tall.0);
    assert!(views.narrow.1.width < views.desktop.1.width);
    assert!(
        views.compact.1.height < views.desktop.1.height
            && views.desktop.1.height < views.tall.1.height
    );
    assert!(views.tall.1.width < views.full_4k.1.width);
}

#[test]
fn a_row_rests_one_player_and_an_offline_party_rests_in_splat() {
    let mut shell = resting("screen-rest-one");
    let (id, name) = members(&mut shell)[0].clone();
    shell.press("alt-1 down tab");
    assert!(
        !tile_has_keyboard(&mut shell, "wide"),
        "Tab reaches the row's rests"
    );
    shell.press("shift-tab shift-f10");
    shell.capture("screen-rest-one__01-menu__1920x1080");
    let open = shell.expect_unclipped(Query::menu("Open in Party"));
    let short = format!("Short rest for {name}…");
    assert!(open.top() < shell.expect_unclipped(Query::menu(&short)).top());
    shell.click(Query::menu(&short));
    let ask = format!(
        "Take a short rest for {name}? It goes to {name}’s sheet on D&D Beyond, which cannot undo it."
    );
    shell.expect_painted(&ask, "the ask");
    shell.click("Cancel");
    shell.expect_absent("Take a short rest", "Cancel");
    let row = row_press(&mut shell, "table", "narrow", 0);
    shell.right_click(&row);
    shell.click(&format!("Long rest for {name}…"));
    shell.click("Take long rest");
    shell.update_app(move |app| app.simulate_rest_answer(&id, Ok(())));
    shell.wait(std::time::Duration::from_millis(50));
    shell.expect_painted(
        &format!("D&D Beyond took the long rest for {name}."),
        "the answer",
    );
    assert_eq!(rests(&mut shell), 0, "one player's rest is no event");
    shell.expect_no_target("Undo add Long rest", "and has no Undo");

    // A sheet goes between the ask and the answer: the DM sees the new list first.
    shell.click(LONG);
    let (unread, other) = members(&mut shell)[1].clone();
    shell.update_app(move |app| app.party.reader.sheets.remove(&unread));
    shell.click("Take long rest");
    assert!(rests(&mut shell) == 0);
    shell.expect_painted(
        &format!("The rest skips {other} on D&D Beyond."),
        "the new list",
    );
    // Then no sheet can take it: the reason has the place of the question.
    let sheets = shell.update_app(|app| std::mem::take(&mut app.party.reader.sheets));
    shell.click("Take long rest");
    let stopped = "No player’s sheet can take a rest now.";
    shell.expect_painted(stopped, "the reason");
    shell.expect_no_target("Take long rest", "only Cancel is left");
    shell.capture("screen-rest-one__03-stopped__1920x1080");
    // The reason goes when it is no longer true. Until then it stays, and Cancel ends it.
    shell.update_app(|app| app.party.reader.sheets = sheets.clone());
    shell.expect_absent(stopped, "a sheet can take the rest again");
    shell.click(LONG);
    shell.update_app(|app| app.party.reader.sheets.clear());
    shell.click("Take long rest");
    shell.expect_painted(stopped, "the reason");
    shell.click("Cancel");
    shell.expect_absent(stopped, "Cancel");
    assert!(rests(&mut shell) == 0);
    shell.update_app(|app| app.party.reader.sheets = sheets);

    shell.update_app(|app| app.settings.simulate(NotConnected));
    let last = row_press(&mut shell, "table", "narrow", 4);
    let last = shell.expect_unclipped(&last);
    let rest = shell.expect_unclipped(in_table("narrow", "Long rest"));
    let gap = rest.top() - last.bottom();
    assert!((px(0.)..=crate::gui::theme::L).contains(&gap), "{gap:?}");
    // A tile with little more room than the two buttons still has them.
    shell.resize(1010., 800.);
    shell.expect_unclipped(in_table("narrow", "Short rest"));
    let long = shell.expect_unclipped(in_table("narrow", "Long rest"));
    let spare = tile_box(&mut shell, "narrow").right() - long.right();
    assert!(spare < px(16.), "{spare:?}");
    shell.capture("screen-rest-one__04-narrow__1010x800");
    shell.resize(1920., 1080.);
    let at = shell.expect_unclipped(LONG).center();
    shell.hint_at(at, "Rest party (long, full HP) · Splat only");
    click_in(&mut shell, "wide", "Tab actions for Party");
    let goes = shell.visible_words().filter(|words| words == "Splat only");
    assert_eq!(goes.count(), 2, "each rest in the menu says where it goes");
    shell.capture("screen-rest-one__04-tab-menu__1920x1080");
    shell.press("escape");
    // The rest ticks its reminder in the session in play, not in the one that the DM reads.
    load_note(&mut shell, "## Plan for tonight\n\n- [ ] Long rest\n");
    let played = session_file(&mut shell);
    let (read, other) = synced_session(&mut shell);
    shell.update_and_notify(move |root| root.app.sessions.select(Some(read)));
    let files = || [&played, &other].map(|file| fs::read_to_string(file).unwrap());
    let [before, unread] = files();
    // The note in play becomes unreadable after the list was drawn.
    fs::write(&played, [0xff]).unwrap();
    assert_eq!(shell.selected_session(), Some(read));
    shell.click(LONG);
    assert_eq!(rests(&mut shell), 1, "the party still rested");
    assert_eq!(fs::read(&played).unwrap(), [0xff]);
    assert_eq!(fs::read_to_string(&other).unwrap(), unread);
    let why = "Splat could not check “Long rest” in the plan.";
    shell.expect_painted(&crate::sessions::path_name(&played), "the note to check");
    shell.expect_painted(why, "the reminder was not checked");
    shell.capture("screen-rest-one__07-unreadable__1920x1080");
    shell.click("Undo add Long rest");
    assert_eq!(rests(&mut shell), 0);
    shell.expect_absent(why, "Undo ends the warning with its rest");
    fs::write(&played, &before).unwrap();
    // Redo brings the unchecked event back. One player's rest does not check the plan.
    shell.press("ctrl-shift-z ctrl-shift-z");
    assert_eq!(rests(&mut shell), 1);
    shell.expect_painted(why, "Redo brought the unchecked event back");
    let original = shell.explicit_play().unwrap();
    connect(&mut shell);
    let row = row_press(&mut shell, "table", "narrow", 0);
    shell.right_click(&row);
    shell.click_through(&[&short, "Take short rest"]);
    answer(&mut shell, &[]);
    let individual = receipt(&mut shell);
    assert!(individual.1.contains(&name));
    assert_eq!(rests(&mut shell), 1, "the party rest is still there");
    shell.expect_painted(why, "the player did not check the reminder");
    shell.click("Party");
    shell.expect_painted(&format!("Session 1 · {why}"), "Party names the plan");
    shell.click("Session");
    shell.update_and_notify(|root| root.app.sessions.open(read));
    shell.expect_absent(why, "the other plan was not checked");
    shell.update_and_notify(|root| root.app.sessions.open(original));
    shell.expect_painted(why, "the failed check belongs to the original plan");
    shell.capture("screen-rest-one__08-unchecked-plan__1920x1080");
    let dismiss = || Query::under("session-rests", "Dismiss this message");
    let button = shell.expect_unclipped(dismiss());
    shell.hint_at(button.center(), "Dismiss the plan message for Session 1");
    shell.click(dismiss());
    shell.expect_absent(why, "dismissed on Session");
    shell.click("DM screen");
    shell.expect_absent(why, "dismissed on the DM screen too");
    assert_eq!(receipt(&mut shell), individual);
    assert_eq!(files(), [before.clone(), unread.clone()]);
    shell.click_through(&[
        "Timeline",
        "Recent actions",
        "Undo add Long rest",
        "DM screen",
    ]);
    assert_eq!(rests(&mut shell), 0);
    assert_eq!(receipt(&mut shell), individual);
    assert_eq!(files(), [before.clone(), unread.clone()]);
    shell.update_app(|app| app.settings.simulate(NotConnected));
    shell.click(LONG);
    assert_eq!(rests(&mut shell), 1, "no ask: nothing leaves Splat");
    assert!(!shell.read_app(|app| app.rests.waiting()));
    let ticked = [before.replace("- [ ] Long", "- [x] Long"), unread.clone()];
    assert_eq!(files(), ticked);
    shell.click("Party");
    let old = "From the sheet, which says 58/62 HP. A long rest in Splat fills only HP.";
    shell.expect_words(old);
    shell.capture("screen-rest-one__02-party__1920x1080");
    shell.click("DM screen");
    // Lookup has the values of the Party page after the rest and after its Undo.
    shell.press("ctrl-k");
    shell.expect_index();
    crate::gui::pages::lookup::tests::read(&mut shell, &name);
    let hp = |shell: &mut Shell, words: &str| {
        let line = shell.expect_bounds("Sheet comparisons", "the member's numbers");
        let inside = |text: &str, at: gpui::Bounds<_>| text == words && line.contains(&at.center());
        assert!(shell.unique_text(inside).is_some(), "HP {words}");
    };
    hp(&mut shell, "62");
    shell.expect_contains("HP after the long rest");
    shell.expect_words(old);
    shell.capture("screen-rest-one__03-lookup__1920x1080");
    shell.click_through(&["Recent actions", "Undo add Long rest"]);
    assert_eq!(rests(&mut shell), 0);
    assert_eq!(files(), [before.clone(), unread], "the tick goes back too");
    hp(&mut shell, "58");
    shell.expect_contains("HP from the sheet");
    assert!(!shell.shows_text(old));
    shell.press("ctrl-k escape");
    shell.click("Party");
    assert!(!shell.has_text(|words| words.contains("A long rest in Splat")));
    shell.click("DM screen");
    // Redo ticks again. A line that the DM changed since stays, and the pane says why.
    shell.press("ctrl-shift-z ctrl-shift-z");
    assert_eq!((rests(&mut shell), files()), (1, ticked.clone()));
    let mine = ticked[0].replace("Long rest", "Long rest in the mill");
    fs::write(&played, &mine).unwrap();
    shell.click_through(&["Recent actions", "Undo add Long rest"]);
    assert_eq!((rests(&mut shell), &files()[0]), (0, &mine));
    shell.expect_painted("The plan keeps “Long rest” as it is.", "the reason");
    shell.capture("screen-rest-one__06-kept__1920x1080");
    fs::write(&played, &before).unwrap();
    // A double click is one rest. A later press is one more, and the line counts them.
    shell.click(LONG);
    let at = shell.expect_unclipped(LONG).center();
    shell.click_at_count(at, 2);
    let first = long_rests(&mut shell);
    assert_eq!(first.len(), 1, "the second click of a double click");
    tab_within(&mut shell, 32, "alt-1", LONG);
    shell.press("enter enter");
    let made = long_rests(&mut shell);
    assert!(made.starts_with(&first), "{made:?}");
    let one = "Added “Long rest” to Session 1.";
    for (left, line) in [
        (3, "Added 3 long rests to Session 1."),
        (2, "Added 2 long rests to Session 1."),
        (1, one),
    ] {
        let stay = long_rests(&mut shell);
        assert_eq!(stay, made[..left], "each Undo takes the last one back");
        if left < 3 {
            shell.click("Recent actions");
        }
        assert_eq!(said(&mut shell, line), 1, "{line}");
        if left == 2 {
            shell.capture("screen-rest-one__05-two-rests__1920x1080");
            shell.press("ctrl-z");
        } else {
            shell.click("Undo add Long rest");
        }
    }
    assert_eq!((rests(&mut shell), said(&mut shell, "Added ")), (0, 0));
    shell.click(LONG);
    shell.click(&LONG.replace("long", "short"));
    let short = "Added “Short rest” to Session 1.";
    assert_eq!(said(&mut shell, short), 1, "each kind has its own count");
    shell.press("ctrl-z");
    assert_eq!(count(&mut shell, Event::LongRest), 1);
    // The line of the long rest went, so the first press names it.
    shell.press("ctrl-z ctrl-z");
    assert_eq!(rests(&mut shell), 0);
    // A rest that goes outside Splat has no Undo, and the next one does not count it.
    let path = shell.update_app(|app| {
        app.timeline.add(Event::Day, None);
        app.timeline.save();
        app.timeline.path().unwrap().to_owned()
    });
    let without = fs::read(&path).unwrap();
    shell.click(LONG);
    let gone = long_rests(&mut shell);
    shell.update_app(|app| app.timeline.save());
    fs::write(&path, without).unwrap();
    shell.update_and_notify(|root| {
        root.app.timeline.read_if_changed();
    });
    let undo = "Undo add Long rest";
    shell.expect_no_target(undo, "the event is gone");
    shell.press("ctrl-z ctrl-z");
    let why = "The event is no longer in the Timeline.";
    let lines = |shell: &mut Shell| [why, one].map(|line| said(shell, line));
    assert_eq!(lines(&mut shell), [1, 0], "the refusal alone");
    shell.expect_no_target(undo, "it was refused");
    shell.click(LONG);
    assert_eq!(lines(&mut shell), [0, 1], "one rest is there");
    let new = long_rests(&mut shell);
    assert!(new.len() == 1 && new != gone, "{new:?}");
    shell.click(undo);
    assert_eq!((rests(&mut shell), lines(&mut shell)), (0, [0, 0]));
    let redo_in_fight = |shell: &mut Shell| {
        playing(shell);
        shell.show_page(Page::Timeline);
        shell.press("ctrl-shift-z");
        shell.expect_contains("Close the open fight before a rest.");
        assert_eq!(rests(shell), 0, "Redo also checks the open fight");
    };
    redo_in_fight(&mut shell);
    shell.click("DM screen");
    shell.click(LONG);
    assert!(rests(&mut shell) == 0, "an open fight blocks a rest");

    let mut shell = resting("screen-rest-short");
    shell.update_app(|app| app.settings.simulate(NotConnected));
    shell.click("id:screen-table-4:wide-view-party-short");
    assert_eq!(count(&mut shell, Event::ShortRest), 1);
    shell.click("Undo add Short rest");
    assert_eq!(rests(&mut shell), 0);
    redo_in_fight(&mut shell);

    // Restoring an old rest is not taking a new one.
    let id = shell.update_app(|app| {
        app.timeline
            .add_long_rest(app.sessions.gv_played().unwrap())
    });
    shell.click(&format!("id:timeline-row-{id}"));
    shell.press("delete");
    assert_eq!(rests(&mut shell), 0);
    shell.press("ctrl-z");
    assert!(shell.read_app(|app| app.timeline.position(&id).is_some()));
}

/// `Choose Hit Dice…` goes to a sheet whose editor has not started. The dice open after its first
/// read, but not after the DM has left the sheet or turned Combat sync off. A rest that a restart brings
/// back keeps its amounts. The reason of a sheet that refused a rest stays until the sheet gets one.
#[test]
fn chosen_hit_dice_open_after_the_first_read_of_the_sheet() {
    let name = "screen-rest-dice";
    let mut shell = resting(name);
    let party = members(&mut shell);
    let ask = |shell: &mut Shell, at: usize| {
        shell.click("DM screen");
        let row = row_press(shell, "table", "narrow", at);
        shell.right_click(&row);
        shell.click(&format!("Short rest for {}…", party[at].1));
    };
    let read = |shell: &mut Shell, at: usize| {
        let id = party[at].0.clone();
        shell.wait_until("the editor of the sheet", move |root| {
            let party = &root.app.party;
            party.selected_sheet() == Some(id.as_str()) && party.combat().is_some()
        });
        shell.expect_no_target("Take short rest", "the sheet is not read yet");
        shell.update_app(crate::gui::pages::party::tests::receive_sheet);
    };
    let ways: [&[&str]; 3] = [
        &[],
        &["DM screen", "Party"],
        &["Combat sync", "Combat sync"],
    ];
    for (at, leave) in (1..).zip(ways) {
        let id = &party[at].0;
        assert!(shell.read_app(|app| app.party.combat_for(id).is_none()));
        ask(&mut shell, at);
        shell.click("Choose Hit Dice…");
        assert_eq!(shell.page(), Page::Party);
        shell.click_through(leave);
        read(&mut shell, at);
        if leave.is_empty() {
            shell.expect_unclipped("Increase Fighter (d10)");
            shell.expect_unclipped("Take short rest");
            shell.capture("screen-rest-dice__01-dice__1920x1080");
            shell.click("Cancel");
        } else {
            shell.expect_no_target("Take short rest", "the wait ended");
        }
    }
    shell.click_through(&["id:party-sheet-sync", "Short rest…"]);
    shell.replace_in("Fighter (d10)", "12");
    let drafts = |shell: &mut Shell| {
        shell.advance_clock(std::time::Duration::from_secs(2));
        shell.settle();
    };
    drafts(&mut shell);
    shell.update_app(|app| app.recovery.finish_writes(true));
    let mut shell = shell.restart(name, crate::gui::harness::Exit::Crash);
    connect(&mut shell);
    ask(&mut shell, 3);
    shell.click("Choose Hit Dice…");
    read(&mut shell, 3);
    // Before the next second's checkpoint.
    shell.click("Reset the maximum HP modifier to 0");
    drafts(&mut shell);
    shell.expect_words("Enter 0 to 4.");
    let blocker = shell.read_app(|app| app.party.combat().unwrap().form_blocker());
    let wrong = "Correct the Hit Dice amounts or cancel this rest.";
    assert_eq!(blocker, Some(wrong), "the amount stays wrong");
    // The editor of a sheet does not start while Combat sync is off.
    shell.update_app(|app| app.party.request_combat_sync(false));
    ask(&mut shell, 3);
    let dice = shell.expect_unclipped("Choose Hit Dice…");
    let why = "Turn on Combat sync in Party to choose Hit Dice.";
    shell.hint_at(dice.center(), why);
    shell.capture("screen-rest-dice__02-sync-off__1920x1080");
    let hint = shell.expect_text(why.into());
    for action in [dice, shell.expect_unclipped("Take short rest")] {
        assert!(!hint.intersects(&action), "{hint:?} over {action:?}");
    }
    shell.click("Choose Hit Dice…");
    assert_eq!(shell.page(), Page::Screen);

    // A sheet that refused a rest keeps its reason until it gets one.
    shell.click("Cancel");
    shell.update_app(|app| app.party.request_combat_sync(true));
    let (id, who) = party[1].clone();
    let row = row_press(&mut shell, "table", "narrow", 1);
    shell.right_click(&row);
    shell.click_through(&[&format!("Long rest for {who}…"), "Take long rest"]);
    shell.update_app(move |app| app.simulate_rest_answer(&id, Err(REFUSED.to_owned())));
    shell.wait(std::time::Duration::from_millis(50));
    ask(&mut shell, 1);
    shell.click("Choose Hit Dice…");
    read(&mut shell, 1);
    shell.click_through(&["Cancel", "DM screen"]);
    let fault = format!("{who}’s sheet did not take the long rest: {REFUSED}");
    shell.expect_painted(&fault, "the sheet got no rest");
    shell.click_through(&["Party", "id:party-sheet-sync", "Short rest…"]);
    shell.click_through(&["Take short rest", "DM screen"]);
    shell.expect_absent(&fault, "the sheet got a rest");
}

/// Rolls that arrive as the live stream sends them.
fn rolls(shell: &mut Shell, ids: std::ops::Range<usize>, who: &str, private: bool) {
    rolls_of(shell, 12, ids, who, private);
}

/// Rolls with this total.
pub(crate) fn rolls_of(
    shell: &mut Shell,
    total: i32,
    ids: std::ops::Range<usize>,
    who: &str,
    private: bool,
) {
    shell.update_and_notify(|root| {
        for id in ids {
            let (scope, target) = if private {
                ("userId", "7")
            } else {
                ("gameId", "12")
            };
            let packet = serde_json::json!({ "gameId": "12", "id": id,
                "eventType": "dice/roll/fulfilled", "messageScope": scope, "messageTarget": target,
                "data": { "context": { "name": who }, "action": "Stealth", "rolls": [
                    { "rollType": "check", "diceNotationStr": "1d20+4",
                      "result": { "total": total, "values": [8] } }] } });
            root.app
                .party
                .reader
                .simulate_message(&packet.to_string(), "12", "7");
        }
    });
}

#[test]
fn beyond_rolls_show_in_their_tab_and_on_the_band() {
    let mut shell = at("screen-beyond-rolls", crate::gui::WINDOW_MIN_SIZE);
    shell.click("DM screen");
    new_session(&mut shell);
    shell.update_app(|app| app.settings.simulate(NotConnected));
    shell.click("tab Rolls");
    shell.click("Open Settings");
    assert_eq!(shell.page(), Page::Settings);
    shell.click_through(&["DM screen", "tab What happened"]);
    shell.update_app(|app| app.settings.simulate(Connected));
    let unread = |shell: &mut Shell| shell.read_app(|app| app.party.reader.rolls.unread());
    let before = shell.expect_unclipped("tab Rolls");
    rolls(&mut shell, 1..3, "Sable", false);
    rolls(&mut shell, 3..4, "Kestrel", true);
    assert_eq!(unread(&mut shell), 3);
    assert_eq!(
        shell.expect_unclipped("tab Rolls"),
        before,
        "the count moves nothing"
    );
    shell.expect_unclipped("Private roll. Show recent D&D Beyond rolls");
    shell.press("alt-r");
    shell.expect_unclipped("Recent D&D Beyond rolls");
    shell.expect_painted("Private · 1d20+4 · rolled 8", "the detail");
    shell.capture("screen-beyond-rolls__01-history__960x640");
    shell.press("escape");
    rolls(&mut shell, 4..30, "Oren", false);
    shell.click("tab Rolls");
    assert_eq!(unread(&mut shell), 0, "the tab shows them");
    // The reading place stays when a roll arrives. The top reads it.
    let place = |shell: &mut Shell| tab_state(shell, "what-happened", |tab| tab.body.offset().y);
    shell.press("alt-3 pagedown");
    let down = place(&mut shell);
    rolls(&mut shell, 30..31, "Sable", false);
    assert_eq!((place(&mut shell), unread(&mut shell)), (down, 1));
    shell.press("home");
    assert_eq!(unread(&mut shell), 0);
    shell.click("Arrange");
    rolls(&mut shell, 31..32, "Iselle", false);
    assert_eq!(unread(&mut shell), 1, "a preview reads nothing");
    shell.click("Done");
    // The line has room for the three names, and none to spare.
    write_screen(&mut shell, super::play::CROWDED);
    shell.click_through(&["tab Rolls", "tab Secrets and clues"]);
    let tabs = |shell: &mut Shell| {
        let names = ["Secrets and clues", "Open threads", "Rolls"];
        names.map(|name| shell.expect_unclipped(&format!("tab {name}")))
    };
    let still = (0, tabs(&mut shell));
    assert_eq!((unread(&mut shell), tabs(&mut shell)), still);
    rolls(&mut shell, 40..41, "Sable", false);
    assert_eq!((unread(&mut shell), tabs(&mut shell)), (1, still.1));
}

/// In a low window the question of the plan comes where the results stand.
#[test]
fn a_rest_asked_in_a_low_plan_closes_the_result_there() {
    let mut shell = resting("session-plan-rest-low");
    shell.show_page(crate::Page::Sessions);
    shell.resize(1040., 640.);
    shell.choose_menu("Left panel view", "Editor");
    shell.press("ctrl-k");
    shell.update_app(|app| {
        for gate in ["north", "east", "south", "west"] {
            app.sessions
                .acts
                .say(gate, format!("The {gate} gate is shut."));
            app.sessions.acts.owned_by(uuid::Uuid::nil());
        }
    });
    shell.click("id:older-results");
    let bar = shell.expect_unclipped("Window results");
    shell.click("id:plan-add-rest-button");
    shell.click_starting("Rest party (long");
    let ask = shell.expect_unclipped("Take long rest");
    shell.capture("session-plan-rest-low__1040x640");
    assert!(ask.intersects(&bar), "{ask:?} is not where {bar:?} was");
    shell.expect_no_target("Window results", "the question came under it");
}
