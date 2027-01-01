//! Quick actions and Due notices: the trackers' own acts from a tile, with their one result.
use super::*;
use crate::gui::pages::trackers::tests::{change, press_in_view, typed, value, write_ledger};
use crate::trackers::view::AskedIn;

const RACE_ACTIONS: &str = r#"[
  { "tracker": "race_clock", "label": "Enter room", "does": { "add": 10 } },
  { "tracker": "race_clock", "label": "Cistern or Sands", "does": { "add": 20 } },
  { "tracker": "race_clock", "label": "Fight minute", "does": { "add": "ask" } },
  { "tracker": "seals", "for": "Party", "label": "Take seal", "does": { "add": 1 } } ]"#;

const ENTER: &str = "id:screen-table-5:quick-view-quick-race_clock--Enter room";
const CISTERN: &str = "id:screen-table-5:quick-view-quick-race_clock--Cistern or Sands";
const SEAL: &str = "id:screen-table-5:quick-view-quick-seals-Party-Take seal";
const UNAVAILABLE: &str = "Elapsed race time · Fight minute (not in play)";

fn tiles_file() -> String {
    format!(
        r#"{{ "version": 2, "grids": [ {{ "id": "table", "name": "Table", "tiles": [
      {{ "id": "quick", "col": 0, "row": 0, "cols": 4, "rows": 3, "tabs": [{{ "id": "view", "kind": "quick-actions",
        "actions": {RACE_ACTIONS} }}] }},
      {{ "id": "due", "col": 4, "row": 0, "cols": 4, "rows": 4, "tabs": [{{ "id": "view", "kind": "due" }}] }},
      {{ "id": "narrow", "col": 8, "row": 0, "cols": 2, "rows": 1, "tabs": [{{ "id": "view", "kind": "quick-actions",
        "actions": {RACE_ACTIONS} }}] }},
      {{ "id": "none", "col": 0, "row": 3, "cols": 3, "rows": 2, "tabs": [{{ "id": "view", "kind": "quick-actions" }}] }}
    ] }} ] }}"#
    )
}

/// The Tournament's note in play, tonight's session, and the trackers' tiles.
fn race(name: &str, window: (f32, f32)) -> Shell {
    let mut shell = at(name, window);
    show_race(&mut shell);
    shell
}

fn show_race(shell: &mut Shell) {
    crate::gui::pages::trackers::tests::race_in_play(shell);
    crate::gui::pages::trackers::tests::the_race_session(shell);
    shell.click("DM screen");
    write_screen(shell, &tiles_file());
}

fn note(shell: &mut Shell) -> std::path::PathBuf {
    shell.campaign().path.join("Tournament.md")
}

/// An outside edit of the house rule note, read through the app's own check of the files.
fn changed(shell: &mut Shell, words: &str) {
    let before = shell.read_app(|app| format!("{:?}", app.trackers.rules.trackers));
    shell.outside_change_of("Tournament.md", words.as_bytes(), move |root| {
        format!("{:?}", root.app.trackers.rules.trackers) != before
    });
}

/// The Bell's notice proposes a change of the crowd's favor.
fn bell_proposes_favor(shell: &mut Shell) {
    let words = fs::read_to_string(note(shell)).unwrap();
    let bell = "Roll each rival. Check d6 for wandering.\n";
    let more = format!("{bell}>       changes:\n>       - {{tracker: favor, add: 1}}\n");
    changed(shell, &words.replacen(bell, &more, 1));
}

fn clock(shell: &mut Shell) -> i64 {
    value(shell, "race_clock", None)
}

#[test]
fn only_a_whole_quick_action_skips_the_undo_and_redo_question() {
    let mut shell = race("screen-quick-clipped", crate::gui::WINDOW_SIZE);
    write_screen(&mut shell, &tiles_file().replacen(RACE_ACTIONS, "[]", 1));
    shell.press("ctrl-t");
    shell.click(Query::under("trackers-scroll", "Fight minute…"));
    shell.type_text("2");
    shell.press("enter ctrl-t");
    assert_eq!(clock(&mut shell), 2);
    shell.click(Query::under("current-result", "Dismiss this message"));
    for readable in [false, true] {
        if readable {
            write_screen(&mut shell, &tiles_file());
            shell.expect_unclipped(in_table("quick", "Fight minute…"));
        }
        shell.press("alt-2");
        shell.expect_no_target("Undo: Fight minute", "the result is closed");
        let (button, view) = in_table("narrow", "Fight minute…").control();
        assert!(button.intersects(&view) && button.bottom() > view.bottom());
        for (key, verb, before, after) in [("ctrl-z", "undo", 2, 0), ("ctrl-shift-z", "redo", 0, 2)]
        {
            if !readable {
                shell.press(key);
                assert_eq!(clock(&mut shell), before, "only a sliver of the button");
                shell.expect_contains(&format!(
                    "Trackers · Elapsed race time changed to 2. Press again to {verb}."
                ));
            }
            shell.press(key);
            assert_eq!(clock(&mut shell), after, "{verb}, readable: {readable}");
        }
    }

    // The value can also identify this press, but not when the scroll view cuts it.
    let tiles = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
        { "id": "all", "col": 0, "row": 0, "cols": 4, "rows": 2, "tabs": [{ "id": "view", "kind": "trackers" }] },
        { "id": "due", "col": 4, "row": 0, "cols": 4, "rows": 4, "tabs": [{ "id": "view", "kind": "due" }] }
    ] } ] }"#;
    write_screen(&mut shell, tiles);
    shell.press("alt-2");
    let value = "Elapsed race time: 2 / 120";
    let count = shell.expect_unclipped(value);
    let scroll = tab_state(&mut shell, "all", |tab| tab.body.clone());
    shell.update_and_notify(|_| {
        scroll.set_offset(gpui::point(
            px(0.),
            scroll.bounds().top() - count.center().y,
        ));
    });
    shell.settle();
    let (count, view) = Query::from(value).control();
    assert!(count.intersects(&view) && count.top() < view.top());
    shell.press("ctrl-z");
    assert_eq!(clock(&mut shell), 2);
    shell.expect_contains("Press again to undo.");
    shell.update_and_notify(|_| scroll.set_offset(Default::default()));
    shell.settle();
    shell.expect_unclipped(value);
    shell.press("alt-2 ctrl-z");
    assert_eq!(clock(&mut shell), 0);
    shell.press("ctrl-shift-z");
    assert_eq!(clock(&mut shell), 2);
}

#[test]
fn a_quick_action_is_the_trackers_own_act() {
    let mut shell = race("screen-quick", SIZES[1]);
    let newest = |shell: &mut Shell| {
        shell.read_app(|app| Some(app.trackers.ledger.changes.last()?.action.clone()))
    };
    shell.click(ENTER);
    let from_tile = newest(&mut shell);
    result_at_footer(&mut shell, "Undo: Enter room");
    shell.press("f6 ctrl-z");
    assert_eq!(clock(&mut shell), 0, "Undo from another tile");
    shell.press("ctrl-shift-z");
    assert_eq!(clock(&mut shell), 10, "Redo from another tile");
    shell.click("Recent actions");
    result_at_footer(&mut shell, "Undo: Enter room");
    shell.capture("screen-quick__redo__1920x1080");
    shell.press("ctrl-z");
    shell.press("ctrl-t");
    shell.choose_menu("More actions for Elapsed race time", "Edit tracker…");
    shell.type_text("Lap time");
    shell.press("enter");
    shell.expect_bounds("More actions for Lap time", "the renamed tracker");
    shell.press("ctrl-z");
    shell.expect_bounds(
        "More actions for Elapsed race time",
        "Undo belongs to Trackers",
    );
    shell.click(Query::under("trackers-scroll", "Enter room"));
    assert_eq!(newest(&mut shell), from_tile, "one change from both places");
    shell.click("New tracker");
    shell.type_text("Watch");
    shell.press("enter");
    shell.click("Set value: Watch");
    shell.type_text("7");
    assert_eq!(typed(&mut shell).as_deref(), Some("7"));
    shell.choose_menu("More actions for Watch", "Delete tracker");
    assert_eq!(typed(&mut shell), None);
    shell.press("alt-1");
    shell.key_down("1");
    shell.repeat_key("1");
    shell.key_down("1");
    shell.key_up("1");
    assert_eq!(
        clock(&mut shell),
        20,
        "the deleted field no longer owns the digits"
    );
    shell.press("ctrl-z");
    assert_eq!(clock(&mut shell), 10);
    // An amount that waits in Trackers goes when Trackers does, and the digits act again.
    shell.click(Query::under("trackers-scroll", "Fight minute…"));
    shell.type_text("7");
    assert_eq!(typed(&mut shell).as_deref(), Some("7"));
    shell.press("ctrl-k ctrl-k alt-1 1");
    assert_eq!(clock(&mut shell), 20, "a digit presses its action");
    assert_eq!(typed(&mut shell), None);

    // The amount: its digits are the field's, and the field belongs to this tile.
    let fourth = shell.expect_unclipped(SEAL);
    shell.key_down("3");
    shell.repeat_key("3");
    shell.key_down("3");
    // The key comes up in another window. A fresh 3 can type into the field.
    shell.focus_window_again();
    assert_eq!(typed(&mut shell).as_deref(), Some(""));
    shell.key_down("3");
    shell.key_down("3");
    shell.key_up("3");
    assert_eq!(typed(&mut shell).as_deref(), Some("33"));
    shell.press("backspace backspace");
    shell.type_text("2");
    shell.update_app(|app| app.trackers.end_asking(&AskedIn::Trackers, false));
    assert_eq!(typed(&mut shell).as_deref(), Some("2"));
    assert_eq!(shell.expect_unclipped(SEAL), fourth, "nothing moves");
    shell.capture("screen-quick__01-amount__1920x1080");
    shell.expect_tile_text("quick", "Number keys paused", "while the field is open");
    shell.press("tab 1");
    assert_eq!(clock(&mut shell), 20);
    shell.press("shift-tab enter");
    assert_eq!(clock(&mut shell), 22);
    // The field closed, the DM pressed the Undo of a result, or came back from another page: the
    // digits go on.
    shell.press("1");
    assert_eq!(clock(&mut shell), 32, "after an amount");
    shell.press("3 escape 1");
    assert_eq!(clock(&mut shell), 42, "after Escape");
    shell.click("Undo: Enter room");
    assert_eq!(clock(&mut shell), 32, "Undo takes it back");
    shell.press("1");
    assert_eq!(clock(&mut shell), 42, "after an Undo");
    shell.click("Party");
    shell.press("alt-left 1");
    assert_eq!(clock(&mut shell), 52, "after another page");
    shell.press("ctrl-z ctrl-z ctrl-z");
    assert_eq!(clock(&mut shell), 22);

    // The least span keeps a whole button, and Arrange acts on nothing.
    let narrow = "id:screen-table-6:narrow-view-quick-race_clock--Enter room";
    shell.click(narrow);
    assert_eq!(clock(&mut shell), 32);
    let button = shell.expect_unclipped(narrow);
    assert!(tile_box(&mut shell, "narrow").contains(&button.bottom_right()));
    let at = shell.expect_unclipped(ENTER).center();
    shell.click("Arrange");
    shell.expect_no_target(narrow, "a preview has no buttons");
    shell.click_at(at);
    shell.press("1");
    assert_eq!(clock(&mut shell), 32);
    shell.click("Undo: Enter room");
    assert_eq!(clock(&mut shell), 22, "the page's Undo works in Arrange");
    shell.click("Done");

    // Two tiles whose key 1 differs. The amount of the second goes with the page, and the digits
    // are still the second tile's.
    let seals = r#"[
      { "tracker": "seals", "for": "Party", "label": "Take seal", "does": { "add": 1 } },
      { "tracker": "race_clock", "label": "Fight minute", "does": { "add": "ask" } } ]"#;
    let two = format!(
        r#"{{ "version": 2, "grids": [ {{ "id": "table", "name": "Table", "tiles": [
      {{ "id": "quick", "col": 0, "row": 0, "cols": 4, "rows": 3, "tabs": [{{ "id": "view", "kind": "quick-actions",
        "actions": {RACE_ACTIONS} }}] }},
      {{ "id": "seals", "col": 4, "row": 0, "cols": 4, "rows": 3, "tabs": [{{ "id": "view", "kind": "quick-actions",
        "actions": {seals} }}] }} ] }} ] }}"#
    );
    write_screen(&mut shell, &two);
    let taken = |shell: &mut Shell| value(shell, "seals", Some("Party"));
    let before = taken(&mut shell);
    shell.press("alt-2 2");
    shell.type_text("5");
    assert_eq!(typed(&mut shell).as_deref(), Some("5"));
    shell.click("Party");
    shell.press("alt-left 1");
    assert_eq!(
        (taken(&mut shell), clock(&mut shell)),
        (before + 1, 22),
        "the second tile's key 1"
    );

    // The same tracker has a different quick action on the next grid.
    let grids = format!(
        r#"{{ "version": 2, "grids": [
            {{ "id": "table", "name": "Table", "tiles": [
                {{ "id": "quick", "col": 0, "row": 0, "cols": 4, "rows": 3,
                    "tabs": [{{ "id": "view", "kind": "quick-actions", "actions": {RACE_ACTIONS} }}] }} ] }},
            {{ "id": "notes", "name": "Notes", "tiles": [
                {{ "id": "quick", "col": 0, "row": 0, "cols": 4, "rows": 3,
                    "tabs": [{{ "id": "view", "kind": "quick-actions", "actions": {seals} }}] }} ] }} ] }}"#
    );
    write_screen(&mut shell, &grids);
    shell.click(ENTER);
    shell.click(Query::under("current-result", "Dismiss this message"));
    shell.press("ctrl-2 alt-1");
    shell.expect_grid("Notes", "the grid without Enter room");
    shell.expect_no_target("Undo: Enter room", "the result is hidden too");
    shell.press("ctrl-z");
    assert_eq!(clock(&mut shell), 32, "Fight minute is a different action");
    shell.expect_contains("Trackers · Elapsed race time changed to 32. Press again to undo.");
    shell.press("ctrl-1 alt-1 ctrl-z");
    assert_eq!(
        clock(&mut shell),
        22,
        "one press on the grid with Enter room"
    );
    shell.press("ctrl-shift-z");
    assert_eq!(clock(&mut shell), 32);
}

const NEW_EFFECT: &str = "Nothing was recorded for Fight minute. The house rule note changed. Check it. The action has a new effect. Escape cancels the old amount.";
const RETRY: &str = "Nothing was recorded for Fight minute. The house rule note changed. Check it. If the field still shows your number, press Enter to try again.";

fn subtract_minutes(words: &str) -> String {
    words.replace(
        "Fight minute\n>       add: ask",
        "Fight minute\n>       add: -ask",
    )
}

#[track_caller]
fn amount_field(shell: &mut Shell, tile: &str, name: &str, key: &str) -> Bounds<Pixels> {
    shell.settle();
    let field = shell.expect_unclipped(in_table(tile, name).role(gpui::Role::TextInput));
    let words = words_in_box(shell, field);
    let keys = words
        .lines()
        .filter(|word| matches!(*word, "Enter" | "Esc"));
    assert_eq!(keys.collect::<Vec<_>>(), [key], "{name}: {words}");
    field
}

#[test]
fn a_hidden_tracker_undo_asks_first_and_shows_one_refusal_by_the_retry() {
    let mut shell = race("screen-tracker-refusal", SIZES[1]);
    shell.press("ctrl-t");
    press_in_view(&mut shell, "Crowd loves it");
    shell.press("ctrl-t");
    shell.click(Query::under("current-result", "Dismiss this message"));
    shell.press("alt-1 ctrl-z");
    shell.expect_words("Trackers · Crowd Favor changed to 1. Press again to undo.");
    assert_eq!(value(&mut shell, "favor", None), 1);
    let file = note(&mut shell);
    let rules = fs::read_to_string(&file).unwrap();
    fs::write(file, rules.replace("goal: 120", "goal: 121")).unwrap();
    shell.press("ctrl-z");
    shell.settle();
    let why = "The house rule note changed. Check it. Use the Undo button to try again.";
    assert!(footer_words(&mut shell).contains(why));
    assert_eq!(painted(&mut shell).matches(why).count(), 1);
    assert_eq!(value(&mut shell, "favor", None), 1);
    let retry = Query::under("screen-results", "Undo: Crowd loves it");
    shell.expect_unclipped(retry);
    shell.capture_step("screen-tracker-refusal__undo");
    shell.click("Undo: Crowd loves it");
    assert_eq!(value(&mut shell, "favor", None), 0);

    // Each failed write reads the new rule. Change it again before the next Undo.
    write_screen(&mut shell, &tiles_file().replace(RACE_ACTIONS, "[]"));
    shell.press("ctrl-t");
    let actions = ["Enter room", "Crowd loves it", "Take seal: Old Guard"];
    for name in actions {
        press_in_view(&mut shell, name);
    }
    shell.press("ctrl-t");
    shell.click(Query::under("current-result", "Dismiss this message"));
    shell.resize(960., 640.);
    shell.press("alt-2");
    for (at, action) in actions.into_iter().rev().enumerate() {
        shell.press("ctrl-z");
        shell.expect_contains("Press again to undo.");
        let next = rules.replace("goal: 120", &format!("goal: {}", 122 + at));
        fs::write(note(&mut shell), next).unwrap();
        shell.press("ctrl-z");
        shell.settle();
        let name = format!("Undo: {action}");
        shell.expect_unclipped(Query::under("screen-results", &name));
        shell.expect_no_target("Window results", "the reason is beside its retry");
    }
    let scroll = shell.update(|root, _, _| root.pages.screen.result_scroll.clone());
    assert!(
        scroll.offset().y < px(0.),
        "the third refusal was below the fold"
    );
    shell.capture_step("screen-tracker-refusal__third");
}

/// An amount goes only to the action and the session it was typed for.
#[test]
fn an_amount_is_refused_when_its_action_or_session_changed() {
    let mut shell = race("screen-quick-amount", SIZES[1]);
    let file = note(&mut shell);
    let words = fs::read_to_string(&file).unwrap();
    let ledger = shell.read_app(|app| app.trackers.ledger_path()).unwrap();
    let before = fs::read(&ledger).ok();
    let ask = |shell: &mut Shell, amount: &str| {
        shell.press("alt-1 3");
        shell.type_text(amount);
    };
    // The note changed on disk since the app read it.
    fs::write(&file, words.replace("goal: 120", "goal: 121")).unwrap();
    ask(&mut shell, "5");
    shell.press("enter");
    assert_eq!(
        (clock(&mut shell), typed(&mut shell).as_deref()),
        (0, Some("5"))
    );
    assert!(footer_words(&mut shell).contains(RETRY));
    // The same refusal follows the effect in both directions without another key.
    let minus = subtract_minutes(&words);
    let result = |shell: &mut Shell| {
        shell.read_app(|app| app.trackers.acts.newest_first().next().unwrap().id)
    };
    let id = result(&mut shell);
    let field = amount_field(&mut shell, "quick", "Fight minute", "Enter");
    let after = shell.expect_unclipped(SEAL);
    for (rule, advice, key, step) in [
        (&minus, NEW_EFFECT, "Esc", "effect-changed"),
        (&words, RETRY, "Enter", "effect-restored"),
    ] {
        changed(&mut shell, rule);
        shell.expect_words(advice);
        assert_eq!(
            amount_field(&mut shell, "quick", "Fight minute", key),
            field
        );
        assert_eq!(shell.expect_unclipped(SEAL), after);
        assert_eq!(result(&mut shell), id);
        assert_eq!(typed(&mut shell).as_deref(), Some("5"));
        assert_eq!(fs::read(&ledger).ok(), before);
        shell.capture_step(&format!("screen-quick-amount__{step}"));
    }
    shell.press("escape");
    shell.settle();
    shell.expect_words(
        "Nothing was recorded for Fight minute. The house rule note changed. Check it.",
    );
    assert!(!shell.has_text(|words| words.contains("press Enter to try again")));
    // The DM switches the session in play.
    let (newer, _) = synced_session(&mut shell);
    let first = shell.selected_session().unwrap();
    let before = fs::read(&ledger).ok();
    ask(&mut shell, "6");
    shell.play_shown(newer);
    shell.press("enter");
    assert_eq!(fs::read(&ledger).ok(), before, "neither session gets it");
    shell.play_shown(first);
    // The rule changes while the field is open.
    ask(&mut shell, "4");
    let rules = shell.read_app(|app| format!("{:?}", app.trackers.rules.trackers));
    shell.synced_change_of("Tournament.md", minus.as_bytes(), move |root| {
        format!("{:?}", root.app.trackers.rules.trackers) != rules
    });
    amount_field(&mut shell, "quick", "Fight minute", "Esc");
    shell.press("enter");
    assert_eq!(
        (clock(&mut shell), typed(&mut shell).as_deref()),
        (0, Some("4"))
    );
    assert!(footer_words(&mut shell).contains(NEW_EFFECT));
    shell.press("enter");
    assert_eq!(
        fs::read(&ledger).ok(),
        before,
        "the new effect cannot use the old amount"
    );
    shell.capture("screen-quick-amount__01-refused__1920x1080");
    shell.press("escape");
    shell.settle();
    assert_eq!(typed(&mut shell), None);
    assert!(!shell.has_text(|words| words.contains("Escape cancels the old amount")));
    shell.expect_words(
        "Nothing was recorded for Fight minute. The house rule note changed. Check it.",
    );
    shell.capture_step("screen-quick-amount__cancelled");
    assert_eq!(fs::read(&ledger).ok(), before);
    // Both effects still have the same tracker, line and label. Space on the new
    // checkbox adds it without unchecking the old one. Move the old one alone.
    let layout = shell.screen_file();
    let original = layout.read().unwrap();
    click_in(&mut shell, "quick", "Tab actions for Quick actions");
    shell.click(Query::menu("Change actions…"));
    let new = "Fight minute… · Elapsed race time −amount";
    let old = "Fight minute (not in play)";
    shell.expect_unclipped(Query::under("quick-choices", old).role(gpui::Role::CheckBox));
    shell.tab_into(new, 40);
    shell.press("space");
    shell.expect_text(Query::under("quick-order", old));
    shell.expect_text(Query::under("quick-order", "Key 5"));
    shell.tab_into("Move key 3 down", 40);
    shell.press("space");
    shell.expect_focus("Move key 4 down");
    shell.capture_step("screen-quick-amount__both-effects");
    shell.press("ctrl-s");
    let read: serde_json::Value = serde_json::from_slice(&layout.read().unwrap()).unwrap();
    let mut expected: serde_json::Value = serde_json::from_str(RACE_ACTIONS).unwrap();
    let mut replacement = expected[2].clone();
    replacement["does"]["add"] = "-ask".into();
    let actions = expected.as_array_mut().unwrap();
    actions.swap(2, 3);
    actions.push(replacement);
    assert_eq!(read["grids"][0]["tiles"][0]["tabs"][0]["actions"], expected);
    shell.click("Undo change to settings for “Quick actions”");
    layout.expect_bytes(&original, "Undo restores the old order");
    assert_eq!(fs::read(&ledger).ok(), before, "settings never act");
    changed(&mut shell, &words);
    // A rule refresh cannot bring a dismissed refusal back.
    ask(&mut shell, "+06");
    changed(&mut shell, &minus);
    shell.press("enter");
    shell.expect_words(NEW_EFFECT);
    shell.click("Dismiss this message");
    amount_field(&mut shell, "quick", "Fight minute", "Esc");
    changed(&mut shell, &words);
    amount_field(&mut shell, "quick", "Fight minute", "Enter");
    assert_eq!(typed(&mut shell).as_deref(), Some("+06"));
    assert!(shell.read_app(|app| app.trackers.acts.refusal().is_none()));
    assert_eq!(fs::read(&ledger).ok(), before);
    shell.click(in_table("quick", "Fight minute").role(gpui::Role::TextInput));
    // This time Enter is the first to see the different effect.
    fs::write(&file, &minus).unwrap();
    shell.press("enter");
    amount_field(&mut shell, "quick", "Fight minute", "Esc");
    shell.expect_words(NEW_EFFECT);
    assert_eq!(fs::read(&ledger).ok(), before);
    shell.press("escape");
    changed(&mut shell, &words);
    // A sync can remove the action before Enter checks the note.
    let gone = words.replace(">     - label: Fight minute\n>       add: ask\n", "");
    ask(&mut shell, "+07");
    fs::write(&file, &gone).unwrap();
    shell.press("enter");
    shell.settle();
    assert_eq!(typed(&mut shell), None);
    shell.expect_words("You entered “+07”. Nothing was recorded for Fight minute. The house rule note changed. Check it. When the action returns, enter the amount again.");
    shell.capture_step("screen-quick-amount__removed");
    assert_eq!(fs::read_to_string(&file).unwrap(), gone);
    changed(&mut shell, &words);
    assert_eq!(fs::read(&ledger).ok(), before);
    // The rule has no action of that name any more: the question ends, and the keys work.
    ask(&mut shell, "8");
    changed(&mut shell, &words.replace("Fight minute", "Fight round"));
    shell.expect_words("“8” was not used for Fight minute. The house rule note changed. Check it. When the action returns, enter the amount again.");
    shell.capture_step("screen-quick-amount__renamed");
    assert_eq!(typed(&mut shell), None);
    assert!(!shell.shows_text("Number keys paused"));
    changed(&mut shell, &words);
    assert_eq!(fs::read(&ledger).ok(), before);
    // A change of grid ends the field, before the keys that follow it.
    shell.click("Arrange");
    super::arrange::add_grid(&mut shell);
    shell.click("Done");
    shell.press("ctrl-1");
    ask(&mut shell, "17");
    shell.pointer_batch(vec![
        keystroke("ctrl-2"),
        keystroke("5"),
        keystroke("enter"),
    ]);
    assert_eq!((clock(&mut shell), typed(&mut shell)), (0, None));
    // A sync takes the action out of the tile: its field ends and the other keys work.
    shell.press("ctrl-1");
    ask(&mut shell, "3");
    let gone = r#"{ "tracker": "race_clock", "label": "Fight minute", "does": { "add": "ask" } },"#;
    write_screen(&mut shell, &tiles_file().replacen(gone, "", 1));
    assert_eq!(typed(&mut shell), None);
    shell.press("alt-1 1");
    assert_eq!(clock(&mut shell), 10);
}

#[test]
fn an_action_that_is_not_in_play_keeps_its_slot() {
    let mut shell = race("screen-quick-missing", SIZES[1]);
    let words = fs::read_to_string(note(&mut shell)).unwrap();
    let file = shell.screen_file();
    let held = file.read().unwrap();
    changed(
        &mut shell,
        &words.replace(">     - label: Cistern or Sands\n>       add: 20\n", ""),
    );
    shell.expect_tile_text("quick", "Cistern or Sands (not in play)", "it names itself");
    shell.expect_unclipped(in_table(
        "quick",
        "Warning: “Cistern or Sands” is not in play.",
    ));
    shell.capture("screen-quick-missing__01-missing__1920x1080");
    shell.press("alt-1 2 4");
    assert_eq!(clock(&mut shell), 0, "2 does nothing");
    assert_eq!(
        value(&mut shell, "seals", Some("Party")),
        1,
        "4 is still Take seal"
    );
    file.expect_bytes(&held, "the file keeps the reference");
    // Two actions of one label: that tracker stops, the other works.
    changed(
        &mut shell,
        &words.replace("label: Cistern or Sands", "label: Enter room"),
    );
    shell.press("1 4");
    assert_eq!(clock(&mut shell), 0);
    assert_eq!(value(&mut shell, "seals", Some("Party")), 2);
    // A new order in the note: a digit is the tile's slot, not the note's row.
    let rows = [
        ">     - label: Enter room\n>       add: 10\n",
        ">     - label: Cistern or Sands\n>       add: 20\n",
    ];
    let swapped = words.replacen(&rows.concat(), &[rows[1], rows[0]].concat(), 1);
    assert_ne!(swapped, words);
    changed(&mut shell, &swapped);
    shell.press("1");
    assert_eq!(clock(&mut shell), 10, "1 is still Enter room");
    // One label in two trackers: the buttons name their trackers.
    let twins = words.replace("label: Crowd loves it", "label: Fight minute");
    changed(&mut shell, &twins);
    let enter = r#""tracker": "race_clock", "label": "Enter room", "does": { "add": 10 }"#;
    let favor = r#""tracker": "favor", "label": "Fight minute", "does": { "add": 1 }"#;
    write_screen(&mut shell, &tiles_file().replace(enter, favor));
    shell.expect_unclipped(in_table("quick", "Crowd Favor · Fight minute"));
    shell.expect_unclipped(in_table("quick", "Elapsed race time · Fight minute…"));
    shell.press("alt-1 3");
    shell.type_text("+05");
    let label = "Elapsed race time · Fight minute";
    let field = amount_field(&mut shell, "quick", label, "Enter");
    changed(&mut shell, &subtract_minutes(&twins));
    assert_eq!(amount_field(&mut shell, "quick", label, "Esc"), field);
    shell.expect_unclipped(in_table("quick", "Crowd Favor · Fight minute"));
    shell.capture_step("screen-quick-missing__same-label");
    shell.type_text("x");
    shell.press("enter");
    shell.expect_words("The action has a new effect. Escape cancels the old amount.");
    assert_eq!(typed(&mut shell).as_deref(), Some("+05x"));
    shell.capture_step("screen-quick-missing__invalid-amount");
    shell.press("escape");
    shell.expect_tile_text("quick", UNAVAILABLE, "the same slot");
    let narrow = tile_box(&mut shell, "narrow");
    let down = gpui::ScrollDelta::Lines(gpui::point(0., -100.));
    shell.scroll(narrow.center(), down, Modifiers::default());
    assert!(
        shell
            .expect_text(in_table("narrow", UNAVAILABLE))
            .size
            .height
            > Type::Body.line_px()
    );
    shell.capture_step("screen-quick-missing__same-label-closed");
    assert_eq!(clock(&mut shell), 10);

    // Restore both buttons. Their results must still identify the press in Recent actions.
    changed(&mut shell, &twins);
    shell.screen_reader();
    shell.press("alt-1 1 3");
    shell.type_text("5");
    shell.press("enter");
    assert_eq!(clock(&mut shell), 15);
    assert_eq!(value(&mut shell, "favor", None), 1);
    shell.click("id:older-results");
    for tracker in ["Crowd Favor", "Elapsed race time"] {
        let undo = format!("Undo: {tracker} · Fight minute");
        shell.accessible("Button", &undo);
        let button = shell.expect_unclipped(&undo);
        shell.hint_at(button.center(), &undo);
    }
    shell.click("Undo: Crowd Favor · Fight minute");
    assert_eq!(value(&mut shell, "favor", None), 0);
    assert_eq!(clock(&mut shell), 15);
}

/// The form of a Quick actions tab: order, nine at most, a draft, and an outside change.
#[test]
fn quick_actions_are_chosen_in_order_and_kept_as_a_draft() {
    let mut shell = race("screen-quick-settings", crate::gui::WINDOW_MIN_SIZE);
    let file = shell.screen_file();
    let before = file.read().unwrap();
    let chosen = |shell: &mut Shell| {
        let file = shell.screen_file().read().unwrap();
        let file: serde_json::Value = serde_json::from_slice(&file).unwrap();
        let actions = file["grids"][0]["tiles"][3]["tabs"][0]["actions"].clone();
        let actions = actions.as_array().unwrap().iter();
        actions
            .map(|action| action["label"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let (enter, reach) = (
        "Enter room · Elapsed race time +10",
        "Reach Kitchens seal · Elapsed race time +10",
    );
    shell.press("alt-4");
    shell.click("Change actions…");
    let place = shell.expect_unclipped(reach);
    shell.click_through(&[reach, enter]);
    assert_eq!(shell.expect_unclipped(reach), place, "a tick moves no row");
    shell.expect_unclipped("Save actions");
    shell.capture("screen-quick-settings__01-ordered__960x640");
    let mut shell = shell.reopen("screen-quick-settings");
    shell.expect_index();
    file.expect_bytes(&before, "a close writes nothing");
    shell.click("Resume session");
    shell.press("alt-4");
    shell.click("Change actions…");
    shell.click("Move key 2 up");
    shell.press("ctrl-s");
    assert_eq!(chosen(&mut shell), ["Enter room", "Reach Kitchens seal"]);
    shell.click("Undo change to settings for “Quick actions”");
    file.expect_bytes(&before, "Undo gives the exact bytes back");

    // The tab changes outside while the form has ticks: the DM chooses, also after a restart.
    let changed = "This tile changed in DM screen.json since you opened it.";
    let empty = r#""kind": "quick-actions" }] }"#;
    let later = tiles_file().replace(empty, r#""kind": "quick-actions", "later": 1 }] }"#);
    shell.press("alt-4");
    shell.click_through(&["Change actions…", reach]);
    write_screen(&mut shell, &later);
    shell.click("Save actions");
    shell.expect_painted(changed, "a field that Splat does not know");
    file.expect_bytes(later.as_bytes(), "nothing is written");
    shell.capture("screen-quick-settings__02-changed__960x640");
    shell.click("Overwrite with my draft");
    assert_eq!(chosen(&mut shell), ["Reach Kitchens seal"]);
    let words = file.read_to_string().unwrap();
    assert!(words.contains(r#""later":1"#), "the field stays: {words}");
    let words: serde_json::Value = serde_json::from_str(&words).unwrap();
    let tenth = words["grids"][0]["tiles"][3]["tabs"][0]["actions"][0].to_string();
    write_screen(&mut shell, &tiles_file());
    shell.press("alt-4");
    shell.click_through(&["Change actions…", enter]);
    let gone = |n| {
        format!(r#"{{ "tracker": "race_clock", "label": "Gone {n}", "does": {{ "add": {n} }} }}"#)
    };
    let nine = (1..=9).map(gone).collect::<Vec<_>>().join(", ");
    let ten = format!(r#""kind": "quick-actions", "actions": [{nine}, {tenth}] }}] }}"#);
    let outside = tiles_file().replace(empty, &ten);
    write_screen(&mut shell, &outside);
    shell.click("Save actions");
    shell.expect_painted(changed, "why");
    shell.press("escape");
    let mut shell = shell.reopen("screen-quick-settings");
    shell.expect_index();
    shell.click("Resume session");
    click_in(&mut shell, "none", "Tab actions for Quick actions");
    shell.click(Query::menu("Change actions…"));
    shell.expect_unclipped("Keep editing");
    shell.click("Discard");
    file.expect_bytes(outside.as_bytes(), "the outside change stays");

    // The file names ten. The tile shows nine and keeps the tenth in the file.
    click_in(&mut shell, "none", "Tab actions for Quick actions");
    shell.click(Query::menu("Change actions…"));
    shell.expect_painted("This tile shows nine. 1 more is chosen.", "the rest");
    let first = "Gone 1 (not in play)";
    shell.click_through(&[reach, "Move key 1 down", first, reach, "Save actions"]);
    let now = chosen(&mut shell);
    assert_eq!(
        (now.len(), &*now[0], &*now[8]),
        (9, "Gone 2", "Reach Kitchens seal"),
        "the tenth stays, once"
    );
}

/// The draft of a tile that is not there yet is reached from the rail.
#[test]
fn a_new_quick_actions_tile_keeps_its_draft() {
    let name = "screen-new-actions";
    let mut shell = at(name, crate::gui::WINDOW_SIZE);
    crate::gui::pages::trackers::tests::race_in_play(&mut shell);
    shell.click("DM screen");
    let empty = r#"{"version":2,"grids":[{"id":"table","name":"Table","tiles":[]}]}"#;
    write_screen(&mut shell, empty);
    shell.click_through(&["Arrange", "Add tile", "Quick actions"]);
    shell.click("Enter room · Elapsed race time +10");
    let mut shell = shell.reopen(name);
    shell.expect_index();
    shell.open_draft("Table · New quick actions tile · DM screen");
    let file = shell.screen_file();
    file.expect_bytes(empty.as_bytes(), "recovery adds no tile");
    shell.click("Save actions");
    assert!(file.read_to_string().unwrap().contains("Enter room"));
    shell.click("Undo add “Quick actions”");
    file.expect_bytes(empty.as_bytes(), "Undo");

    // Add tile here supplies a cell to the same form. This one sits below
    // every position that automatic placement would use on an empty grid.
    shell.update(|root, window, cx| {
        super::super::arrange::add(
            root,
            "table",
            Some(Kind::QuickActions(Vec::new())),
            Some((7, 4)),
            window,
            cx,
        );
    });
    shell.click_through(&[
        "Enter room · Elapsed race time +10",
        "Reach Kitchens seal · Elapsed race time +10",
    ]);
    let mut shell = shell.reopen(name);
    shell.expect_index();
    shell.open_draft("Table · New quick actions tile · column 8, row 5 · DM screen");
    file.expect_bytes(empty.as_bytes(), "recovery waits for Save");
    shell.click("Save actions");
    let saved: serde_json::Value = serde_json::from_slice(&file.read().unwrap()).unwrap();
    let tile = &saved["grids"][0]["tiles"][0];
    assert_eq!(tile["row"], 4, "the chosen row survives a restart");
    assert_eq!(tile["col"], 7);
    let actions = &tile["tabs"][0]["actions"];
    assert_eq!(actions[0]["label"], "Enter room");
    assert_eq!(actions[1]["label"], "Reach Kitchens seal");
    shell.click("Undo add “Quick actions”");
    file.expect_bytes(empty.as_bytes(), "Undo of the resumed tile");
}

#[test]
fn a_due_notice_keeps_the_rolls_and_the_change_in_sight() {
    let sizes = crate::gui::harness::layout(
        "screen-due-change",
        Seed::Campaign,
        |shell| {
            show_race(shell);
            bell_proposes_favor(shell);
            let words = fs::read_to_string(note(shell)).unwrap();
            let words = words.replacen("name: Elapsed race time", "name: Race", 1);
            let after = " A Brown Bear enters the Pit. Announce the standings. Roll each rival. Check d6 for wandering.";
            changed(shell, &words.replacen(after, "", 1));
            shell.click(CISTERN);
            assert_eq!(shell.due_count(), 1);
        },
        |shell| {
            let row = shell.expect_unclipped(in_table("due", "Open in Trackers: Bell"));
            let review = shell.expect_unclipped(in_table("due", "Review in Trackers: Bell"));
            let drawn = shell.drawn_in(row);
            for part in ["4 rolls to make", "Crowd Favor +1"] {
                assert!(drawn.contains(part), "missing {part} in {drawn}");
            }
            if shell.size().width >= px(1920.) {
                let change = "4 rolls to make · Then Crowd Favor +1";
                let summary = shell.expect_text(in_table("due", change));
                let end = summary.left()
                    + shell.in_window(|window, _| {
                        crate::gui::kit::measure::width(window, Type::Small, change)
                    });
                assert!(
                    review.left() >= end && review.left() - end <= crate::gui::theme::L,
                    "Review {review:?} belongs beside the change ending at {end:?}"
                );
                shell.expect_unclipped(in_table("due", "Dismiss Bell without applying changes"));
            }
            (
                review.top() - row.top(),
                tile_box(shell, "due").bottom() - row.bottom(),
            )
        },
    );
    assert!(
        sizes.narrow.0 > sizes.desktop.0,
        "Review moves beside the text"
    );
    assert!(
        sizes.desktop.1 < sizes.tall.1,
        "more room for later notices"
    );
}

#[test]
fn review_is_the_only_button_to_open_a_pending_roll() {
    let sizes = crate::gui::harness::layouts("screen-due-review", Seed::Campaign, |shell| {
        show_race(shell);
        shell.press("alt-1 2");
        assert_eq!(shell.due_count(), 1);
        let review = "Review in Trackers: Bell";
        let button = shell.expect_unclipped(in_table("due", review));
        let notice = shell.expect_unclipped(in_table("due", "Open in Trackers: Bell"));
        let words = shell.read_app(|app| app.trackers.due_rows[0].words.clone());
        let body = shell.expect_text(in_table("due", &words));
        let summary = shell.expect_text(in_table("due", "4 rolls to make"));
        let remaining = tile_box(shell, "due").bottom() - notice.bottom();
        assert!(body.bottom() <= summary.top() && notice.bottom() >= summary.bottom());
        assert!(
            !words_in(shell, "due")
                .lines()
                .any(|line| line.starts_with("Open"))
        );
        shell.capture_layout("screen-due-review");
        shell.press("alt-2 down tab");
        shell.expect_focus(in_table("due", review));
        shell.press("enter");
        shell.expect_focus("Roll Rival Track");
        assert_eq!(shell.due_count(), 1);
        (
            button.top() - notice.top(),
            notice.size.height,
            body.size.height,
            remaining,
        )
    });
    assert!(sizes.minimum.3 < sizes.narrow.3, "{sizes:?}");
    assert!(sizes.desktop.3 < sizes.tall.3, "{sizes:?}");
    // At the default width the controls must not squeeze the text into more lines.
    assert!(sizes.compact.2 < sizes.narrow.2, "{sizes:?}");
    assert!(sizes.compact.1 < sizes.minimum.1, "{sizes:?}");
    // In a wider tile Review stands beside the notice and the same words take fewer lines.
    assert!(sizes.narrow.0 > sizes.desktop.0, "{sizes:?}");
    assert!(sizes.compact.1 > sizes.desktop.1, "{sizes:?}");
    assert!(sizes.desktop.1 > sizes.full_4k.1, "{sizes:?}");
    for (_, height, words, _) in [sizes.desktop, sizes.tall, sizes.full_4k] {
        assert_eq!(
            height + crate::gui::theme::FOCUS_WIDTH * 2.,
            words + Type::Small.line_px() + crate::gui::theme::S
        );
    }
}

#[test]
fn the_due_tile_is_the_trackers_due_list() {
    let mut shell = race("screen-due", SIZES[1]);
    bell_proposes_favor(&mut shell);
    shell.expect_tile_text("due", super::super::tiles::NOTHING_DUE, "empty");
    shell.click(CISTERN);
    shell.expect_unclipped("Show notice");
    // A rule edit hides this Bell. Both warnings end when the DM repairs the table.
    let original = fs::read_to_string(note(&mut shell)).unwrap();
    let repeated = original.replacen(">       - wander_early", ">       - rival_track", 1);
    changed(&mut shell, &repeated);
    shell.expect_tile_text("due", "Some notices may be missing", "the blocked Bell");
    shell.expect_unclipped("Check rules");
    shell.expect_unclipped(in_table("due", "Open Trackers"));
    assert_eq!(shell.due_count(), 0);
    shell.capture_step("screen-due__repeated-table");
    shell.expect_no_target("Show notice", "the rule edit hid the Bell");
    shell.expect_absent("Bell is due.", "the old result follows the Due tile");
    shell.expect_unclipped("Undo: Cistern or Sands");
    changed(&mut shell, &original);
    shell.expect_no_target("Check rules", "the rule works again");
    shell.expect_absent("Some notices may be missing", "the Bell is back");
    assert_eq!(shell.due_count(), 1);
    shell.expect_unclipped("Show notice");
    shell.expect_contains("Elapsed race time changed to 20. Bell is due.");
    // Rolls wait: Done would end the notice without them.
    let waits = "4 rolls to make · Then Crowd Favor +1";
    shell.expect_tile_text("due", waits, "the rolls");
    shell.expect_unclipped(in_table("due", "Review in Trackers: Bell"));
    shell.expect_unclipped(in_table("due", "Dismiss Bell without applying changes"));
    shell.capture("screen-due__02-rolls__1920x1080");
    let narrow = |shell: &mut Shell, review| {
        // A narrow row has room for a link only beside Done. Keep the menu in both cases.
        let (four, three) = (
            r#""col": 4, "row": 0, "cols": 4"#,
            r#""col": 4, "row": 0, "cols": 3"#,
        );
        write_screen(shell, &tiles_file().replace(four, three));
        let mut links = std::collections::BTreeSet::new();
        for width in (1060..1140).step_by(10).chain((1140..1200).step_by(2)) {
            shell.resize(width as f32, 1080.);
            let tile = tile_box(shell, "due");
            let drawn = shell.drawn_words().into_iter();
            links.extend(
                drawn
                    .filter(|(words, at)| tile.contains(&at.center()) && words.starts_with("Open"))
                    .map(|(words, _)| words),
            );
            let [row, menu] = ["Open in Trackers: Bell", "More actions for Bell"]
                .map(|name| shell.expect_bounds(in_table("due", name), "a part of the row"));
            let room = row.right() - crate::gui::theme::S;
            assert!(
                menu.right() <= room + px(0.5),
                "{width}: {menu:?}, {room:?}"
            );
        }
        if review {
            assert!(links.is_empty(), "{links:?}");
        } else {
            assert!(links.iter().eq(["Open", "Open in Trackers"]), "{links:?}");
        }
        shell.resize(SIZES[1].0, SIZES[1].1);
        write_screen(shell, &tiles_file());
    };
    narrow(&mut shell, true);
    shell.press("alt-2 down enter");
    shell.expect_focus("Roll Rival Track");
    shell.click("Roll Rival Track");
    shell.expect_tile_text("due", "3 rolls to make", "one is made");
    shell.click_starting("Roll Wandering");
    shell.expect_tile_text("due", "2 rolls to make", "Keyring and Convicts wait");
    shell.expect_unclipped(in_table("due", "Review in Trackers: Bell"));
    shell.click("Roll Rival Track");
    shell.expect_tile_text("due", "1 roll to make", "Convicts wait");
    shell.click("Roll Rival Track");
    shell.press("ctrl-t");
    shell.expect_tile_text("due", "Done applies Crowd Favor +1", "the consequence");
    shell.expect_unclipped(in_table("due", "Open in Trackers"));
    shell.capture("screen-due__01-notice__1920x1080");
    narrow(&mut shell, false);
    // The proposal is too long to show. Unticking it adds a link, without a file change.
    let long = original.replace(
        "name: Crowd Favor",
        &format!("name: {}", "Market crowd ".repeat(10)),
    );
    changed(&mut shell, &long);
    let tick = shell.read_app(|app| app.trackers.due_rows[0].checks[0].1.clone());
    let height = |shell: &mut Shell| {
        shell
            .expect_unclipped(in_table("due", "Open in Trackers: Bell"))
            .size
            .height
    };
    shell.expect_unclipped(in_table("due", "Review in Trackers: Bell"));
    let review = height(&mut shell);
    shell.update_and_notify(|root| root.app.trackers.set_ticked(&tick, false));
    shell.settle();
    shell.expect_unclipped(in_table("due", "Done: Bell"));
    shell.expect_unclipped(in_table("due", "Open in Trackers"));
    assert_ne!(height(&mut shell), review);
    shell.update_and_notify(|root| root.app.trackers.set_ticked(&tick, true));
    shell.settle();
    shell.expect_unclipped(in_table("due", "Review in Trackers: Bell"));
    assert_eq!(height(&mut shell), review);
    changed(&mut shell, &original);
    rows::PLACED.set(0);
    shell.display_frame(std::time::Duration::from_millis(16));
    assert_eq!(rows::PLACED.get(), 0, "an unchanged frame reads no notice");
    // Reading opens the notice in Trackers and records nothing. A tick there shows here. Each
    // rival has its roll, so the keyboard goes to the first roll that can still act.
    shell.press("alt-2 down enter");
    let again = shell.target_starting("Roll Wandering");
    shell.expect_focus(&again);
    assert_eq!(shell.due_count(), 1);
    shell.click("Crowd Favor +1");
    shell.expect_tile_text("due", "Done applies no changes", "one list of ticks");
    click_in(&mut shell, "due", "Done: Bell");
    shell.click("Undo: Bell done");
    shell.expect_tile_text("due", "Done applies no changes", "Undo ticks nothing");

    // A second copy of the rejected change needs a fresh choice. A later read
    // cannot clear the question, and Done must do exactly what the tile says.
    let line = ">       - {tracker: favor, add: 1}\n";
    let double = original.replacen(line, &line.repeat(2), 1);
    let again = "Choose the changes again.";
    for note in [&double, &original] {
        changed(&mut shell, note);
        shell.expect_tile_text("due", again, "the number of copies changed");
        shell.expect_tile_text("due", "Done applies no changes", "no +1 was accepted");
    }
    shell.capture("screen-due__choose-again__1920x1080");
    let before = value(&mut shell, "favor", None);
    click_in(&mut shell, "due", "Done: Bell");
    assert_eq!(shell.due_count(), 0);
    assert_eq!(value(&mut shell, "favor", None), before);
    shell.click("Undo: Bell done");
    shell.expect_tile_text("due", again, "Undo restores the pending choice");
    shell.expect_tile_text("due", "Done applies no changes", "the +1 stays off");
    shell.click("Crowd Favor +1");
    shell.expect_tile_text("due", "Done applies Crowd Favor +1", "a fresh choice");
    shell.expect_absent(again, "the DM chose");
    shell.press("ctrl-t alt-2 down tab tab enter");
    let favor = |shell: &mut Shell| value(shell, "favor", None);
    assert_eq!((shell.due_count(), favor(&mut shell)), (0, 1), "Done");
    shell.click(Query::under("current-result", "Dismiss this message"));
    shell.press("alt-1 ctrl-z");
    shell.expect_tile_text("due", super::super::tiles::NOTHING_DUE, "Bell is hidden");
    assert_eq!((shell.due_count(), favor(&mut shell)), (0, 1));
    shell.expect_contains("Press again to undo.");
    shell.press("ctrl-z");
    assert_eq!((shell.due_count(), favor(&mut shell)), (1, 0));
    shell.expect_unclipped(in_table("due", "Done: Bell"));
    shell.press("ctrl-shift-z");
    assert_eq!(
        (shell.due_count(), favor(&mut shell)),
        (0, 1),
        "Bell was in view"
    );
    // B on Trackers: only the newest act has an Undo, and A stays.
    shell.press("ctrl-t");
    shell.click("Crowd loves it");
    shell.expect_no_target("Undo: Bell done", "B is newer");
    shell.click("Undo: Crowd loves it");
    assert_eq!((shell.due_count(), favor(&mut shell)), (0, 1), "A stays");
    shell.click("Recent actions");
    result_at_footer(&mut shell, "Undo: Bell done");
    shell.click("Undo: Bell done");
    shell.press("ctrl-t alt-2 down delete");
    assert_eq!(shell.due_count(), 0, "Delete dismisses");
    shell.click("Undo: Bell dismissed");

    // Two notices: the keyboard stays with its own when the first goes.
    shell.click(CISTERN);
    shell.press("alt-2 down down");
    let finish_first = |shell: &mut Shell| {
        shell.update_and_notify(|root| {
            let now = crate::trackers::clock_now(&mut root.app.timeline);
            let trackers = &mut root.app.trackers;
            let first = trackers.due_rows[0].clone();
            let ticks: Vec<_> = first.checks.into_iter().map(|(_, tick)| tick).collect();
            trackers.press_done(&first.notice, &ticks, now);
        });
    };
    finish_first(&mut shell);
    shell.expect_row(0, "its notice is now the first");
    finish_first(&mut shell);
    assert!(tile_has_keyboard(&mut shell, "due"), "its own is done");
    shell.press("enter");
    assert_eq!(shell.due_count(), 0, "Enter acts on nothing");

    unreadable_ledger(&mut shell, ["due", "quick"]);
    shell.capture_step("screen-due__unreadable-ledger");

    // Done goes after Crowd loves it. The Bell must be due there, even if it is due at the end.
    for name in ["screen-due-redo", "screen-due-reordered"] {
        let mut shell = race(name, SIZES[1]);
        bell_proposes_favor(&mut shell);
        let ledger = shell.read_app(|app| app.trackers.ledger_path().unwrap());
        shell.click(CISTERN);
        shell.press("ctrl-t");
        shell.click("Crowd loves it");
        let before = favor(&mut shell);
        // Rolls wait, so only Trackers has Done.
        press_in_view(&mut shell, "Done: Bell");
        shell.press("ctrl-t");
        assert_eq!(favor(&mut shell), before + 1);
        shell.click("Undo: Bell done");
        let saved = fs::read_to_string(&ledger).unwrap();
        let changed = if name == "screen-due-redo" {
            saved.replacen("add: 20", "add: 10", 1)
        } else {
            let mut outside = shell.read_app(|app| app.trackers.ledger.clone());
            outside.changes.swap(0, 1);
            outside.render(&saved).unwrap()
        };
        assert_ne!(changed, saved);
        fs::write(&ledger, &changed).unwrap();
        shell.press("ctrl-shift-z");
        shell.expect_contains("Trackers.md changed.");
        assert_eq!(favor(&mut shell), before);
        assert_eq!(fs::read_to_string(&ledger).unwrap(), changed);
    }

    // The Bell has closed, but was open at the place where the roll belongs.
    let mut shell = race("screen-due-before-done", SIZES[1]);
    bell_proposes_favor(&mut shell);
    shell.click(CISTERN);
    shell.press("ctrl-t");
    shell.click("Roll Rival Track");
    press_in_view(&mut shell, "Done: Bell");
    shell.press("ctrl-t");
    let recorded = shell.read_app(|app| app.trackers.ledger.clone());
    shell.update_and_notify(|root| {
        let t = &mut root.app.trackers;
        let roll = t
            .acts
            .newest_first()
            .find(|act| act.undo.as_deref() == Some("Undo: Rival Track roll"))
            .unwrap()
            .id;
        assert_eq!(crate::design::acts::undo(t, |t| &mut t.acts, roll), None);
    });
    assert_eq!(
        shell.read_app(|app| app.trackers.ledger.changes.len()),
        recorded.changes.len() - 1
    );
    // Done closed this Bell. The roll no longer has a visible notice of its own.
    let undone = shell.read_app(|app| app.trackers.ledger.clone());
    shell.press("ctrl-shift-z");
    shell.expect_contains("Press again to redo.");
    assert_eq!(shell.read_app(|app| app.trackers.ledger.clone()), undone);
    shell.press("ctrl-shift-z");
    assert_eq!(shell.read_app(|app| app.trackers.ledger.clone()), recorded);
    assert_eq!((shell.due_count(), favor(&mut shell)), (0, 1));
}

#[test]
fn the_trackers_tile_shows_each_value_and_acts() {
    let mut shell = race("screen-trackers-tile", SIZES[1]);
    let layout = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
        { "id": "all", "col": 0, "row": 0, "cols": 4, "rows": 6, "tabs": [{ "id": "view", "kind": "trackers" }] },
        { "id": "wide", "col": 4, "row": 0, "cols": 8, "rows": 4, "tabs": [{ "id": "view", "kind": "trackers" }] }
    ] } ] }"#;
    write_screen(&mut shell, layout);
    let shows = |shell: &mut Shell, value: i64| {
        let name = format!("Elapsed race time: {value} / 120");
        for tile in ["all", "wide"] {
            let count = shell.expect_unclipped(in_table(tile, &name));
            let title = shell.expect_unclipped(in_table(tile, "Elapsed race time"));
            assert!(count.right() - title.left() <= crate::gui::theme::LIST_MEASURE);
        }
    };
    shows(&mut shell, 0);
    click_in(&mut shell, "all", "Enter room");
    shows(&mut shell, 10);
    let buttons = |shell: &mut Shell| {
        ["Enter room", "Collect soul"].map(|name| shell.expect_unclipped(in_table("wide", name)))
    };
    let before = buttons(&mut shell);
    click_in(&mut shell, "wide", "Fight minute…");
    shell.type_text("15");
    assert_eq!(buttons(&mut shell), before);
    shell.capture("screen-trackers-tile__01-amount__1920x1080");
    shell.press("enter");
    shows(&mut shell, 25);
    assert!(tile_has_keyboard(&mut shell, "wide"), "the field closed");
    shell.expect_unclipped(in_table("wide", "Due: Bell"));
    assert_eq!(
        buttons(&mut shell),
        before,
        "the notice follows the actions"
    );
    shell.capture("screen-trackers-tile__02-due__1920x1080");
    shell.resize(960., 640.);
    shell.capture("screen-trackers-tile__03-small__960x640");
    shell.resize(SIZES[1].0, SIZES[1].1);
    click_in(&mut shell, "all", "Due: Bell");
    shell.expect_focus("Roll Rival Track");
    // Party's seals can go below zero.
    let lost = change("c-10000001", "seals", Some("Party"), -3, "Lose seal");
    write_ledger(&mut shell, vec![lost]);
    shell.expect_unclipped(in_table("wide", "Seals · Party: −3"));
    let words = fs::read_to_string(note(&mut shell)).unwrap();
    changed(
        &mut shell,
        &words.replace("label: Crowd loves it", "label: Enter room"),
    );
    shell.screen_reader();
    for tracker in ["Elapsed race time", "Crowd Favor"] {
        shell.accessible("Button", &format!("{tracker} · Enter room"));
    }
    shell.press("ctrl-t");
    // A Trackers tile draws the updated actions. Keep the old amount visible, but do not
    // apply it to a different effect under the same label.
    let ledger = shell.read_app(|app| app.trackers.ledger_path().unwrap());
    let before = fs::read(&ledger).unwrap();
    click_in(&mut shell, "wide", "Fight minute…");
    shell.type_text("+03");
    let minus = subtract_minutes(&words).replace("label: Crowd loves it", "label: Fight minute");
    changed(&mut shell, &minus);
    shell.expect_unclipped(in_table("wide", "Fight minute").role(gpui::Role::TextInput));
    shell.expect_unclipped(in_table("wide", "Fight minute").role(gpui::Role::Button));
    shell.expect_unclipped(in_table("all", "Fight minute…"));
    shell.press("enter");
    shell.settle();
    let reason = "Nothing was recorded for Elapsed race time · Fight minute. The house rule note changed. Check it.";
    shell.expect_words(&format!(
        "{reason} The action has a new effect. Escape cancels the old amount."
    ));
    amount_field(&mut shell, "wide", "Fight minute", "Esc");
    shell.capture_step("screen-trackers-tile__changed-effect");
    assert_eq!(typed(&mut shell).as_deref(), Some("+03"));
    shell.press("escape");
    shell.settle();
    assert_eq!(typed(&mut shell), None);
    shell.expect_words(reason);
    assert!(!shell.has_text(|words| words.contains("Escape cancels the old amount")));
    assert_eq!(fs::read(&ledger).unwrap(), before);
    assert_eq!(clock(&mut shell), 25);
    click_in(&mut shell, "wide", "Fight minute…");
    assert_eq!(typed(&mut shell).as_deref(), Some(""));
    shell.type_text("2");
    shell.settle();
    assert_eq!(typed(&mut shell).as_deref(), Some("2"));
    shell.expect_words(reason);
    assert!(!shell.has_text(|words| words.contains("Escape cancels the old amount")));
    shell.capture_step("screen-trackers-tile__fresh-amount");
    shell.press("enter");
    shell.settle();
    assert_eq!((clock(&mut shell), typed(&mut shell)), (23, None));
    // Restoring the original effect leaves the amount for an explicit retry.
    let before = fs::read(&ledger).unwrap();
    click_in(&mut shell, "wide", "Fight minute…");
    shell.type_text("+03");
    changed(&mut shell, &words);
    shell.press("enter");
    shell.expect_words(NEW_EFFECT);
    changed(&mut shell, &minus);
    shell.expect_words(RETRY);
    amount_field(&mut shell, "wide", "Fight minute", "Enter");
    assert_eq!(typed(&mut shell).as_deref(), Some("+03"));
    assert_eq!(fs::read(&ledger).unwrap(), before);
    shell.capture_step("screen-trackers-tile__effect-restored");
    shell.press("enter");
    assert_eq!((clock(&mut shell), typed(&mut shell)), (20, None));
    let saved = fs::read_to_string(&ledger).unwrap();
    let recorded = crate::trackers::ledger::Ledger::parse(&saved).unwrap();
    assert_eq!(shell.read_app(|app| app.trackers.ledger.clone()), recorded);
    unreadable_ledger(&mut shell, ["all", "wide"]);
    shell.capture_step("screen-trackers-tile__unreadable-ledger");
}

#[test]
fn a_fixed_change_does_not_move_an_open_amount() {
    let sizes = crate::gui::harness::layouts("screen-fixed-amount", Seed::Campaign, |shell| {
        show_race(shell);
        let twins = r#"[
            { "tracker": "race_clock", "label": "Fight minute", "does": { "add": "ask" } },
            { "tracker": "favor", "label": "Fight minute", "does": { "add": 1 } } ]"#;
        let layout = format!(
            r#"{{ "version": 2, "grids": [ {{ "id": "table", "name": "Table", "tiles": [
            {{ "id": "quick", "col": 0, "row": 0, "cols": 5, "rows": 4, "tabs": [{{ "id": "view", "kind": "quick-actions", "actions": {RACE_ACTIONS} }}] }},
            {{ "id": "twins", "col": 0, "row": 4, "cols": 2, "rows": 4, "tabs": [{{ "id": "view", "kind": "quick-actions", "actions": {twins} }}] }},
            {{ "id": "all", "col": 5, "row": 0, "cols": 7, "rows": 12, "tabs": [{{ "id": "view", "kind": "trackers" }}] }}
            ] }} ] }}"#
        );
        write_screen(shell, &layout);
        let original = fs::read_to_string(note(shell))
            .unwrap()
            .replace("label: Crowd loves it", "label: Fight minute");
        changed(shell, &original);
        shell.screen_reader();
        shell.accessible("Button", "Elapsed race time · Fight minute…");
        shell.accessible("Button", "Crowd Favor · Fight minute");
        let fixed = original.replace(
            "Fight minute\n>       add: ask",
            "Fight minute\n>       add: 3",
        );
        let quick = |shell: &mut Shell, active| {
            let button = shell.expect_unclipped(ENTER);
            let digit = words_in_box(shell, button).lines().any(|word| word == "1");
            assert_eq!(digit, active);
            let label = shell.expect_unclipped(in_table("quick", "label:Enter room"));
            let effect = shell.expect_text(in_table("quick", "+10"));
            (button, label, effect)
        };
        shell.press("alt-2");
        let before = quick(shell, false);
        shell.capture_layout("screen-quick-resting");
        shell.press("alt-1");
        assert_eq!(quick(shell, true), before);
        shell.capture_layout("screen-quick-keys");
        let amounts = [("quick", SEAL), ("all", "Collect soul")].map(|(tile, next)| {
            click_in(shell, tile, "Fight minute…");
            shell.type_text("-00005");
            let field = amount_field(shell, tile, "Fight minute", "Enter");
            let caret = || {
                crate::gui::kit::probe::caret()
                    .expect("the amount has the keyboard")
                    .0
            };
            let cursor = caret();
            assert!(field.contains(&cursor.center()));
            let after = shell.expect_unclipped(in_table(tile, next));
            changed(shell, &fixed);
            shell.expect_focus(in_table(tile, "Fight minute").role(gpui::Role::TextInput));
            assert_eq!(amount_field(shell, tile, "Fight minute", "Esc"), field);
            assert_eq!(caret(), cursor);
            assert_eq!(shell.expect_unclipped(in_table(tile, next)), after);
            assert_eq!(typed(shell).as_deref(), Some("-00005"));
            shell.capture_layout(&format!("screen-fixed-amount-{tile}"));
            shell.expect_tile_text(
                "twins",
                UNAVAILABLE,
                "the other tile names the unavailable action",
            );
            let first = shell.expect_unclipped(in_table(tile, "Enter room"));
            let visible = shell.whole_rows("screen-table-3:all-view-quick-");
            changed(shell, &original);
            assert_eq!(amount_field(shell, tile, "Fight minute", "Enter"), field);
            assert_eq!(caret(), cursor);
            shell.press("escape");
            assert_eq!(clock(shell), 0);
            (after.bottom() - first.top(), visible)
        });
        (amounts, remove_both_action_lists(shell, original))
    });
    let height = sizes.map(|(_, height)| *height);
    assert!(height.narrow > height.compact, "{height:?}");
    assert!(height.compact > height.desktop, "{height:?}");
    assert!(height.desktop > height.full_4k, "{height:?}");
    assert_eq!(height.full_4k, Type::Body.line_px());
    for slot in 0..2 {
        let span = sizes.map(|(tiles, _)| tiles[slot].0);
        assert!(span.narrow > span.desktop, "{span:?}");
        assert!(span.desktop >= span.full_4k, "{span:?}");
        let visible = sizes.map(|(tiles, _)| tiles[slot].1);
        assert!(visible.minimum < visible.narrow, "{visible:?}");
        assert!(visible.compact < visible.desktop, "{visible:?}");
        assert_eq!(visible.desktop, visible.tall);
    }
}

/// A sync removes both quick action lists. Measure the taller of the two messages.
fn remove_both_action_lists(shell: &mut Shell, mut gone: String) -> Pixels {
    for end in [">     marks:", ">   souls:"] {
        let start = gone.find(">     quick:").unwrap();
        let stop = gone.find(end).unwrap();
        gone.replace_range(start..stop, "");
    }
    changed(shell, &gone);
    for key in ["race_clock", "favor"] {
        assert!(shell.read_app(|app| app.trackers.rules.def(key).unwrap().quick.is_empty()));
    }
    let names = [UNAVAILABLE, "Crowd Favor · Fight minute (not in play)"];
    let positions = names.map(|name| shell.expect_text(in_table("twins", name)));
    shell.expect_text(in_table("quick", "Fight minute (not in play)"));
    let tile = tile_box(shell, "twins");
    let height = shell
        .texts()
        .into_iter()
        .filter(|(words, at)| tile.contains(&at.center()) && words.ends_with("(not in play)"))
        .map(|(_, at)| at.size.height)
        .max()
        .unwrap();
    let team = shell.expect_unclipped(in_table("all", "Seals · Party"));
    let value = shell.expect_unclipped(in_table("all", "Seals · Party: 0"));
    let action = shell.expect_unclipped(in_table("all", "Take seal: Party"));
    let limit = team.left() + crate::gui::theme::LIST_MEASURE;
    assert!(
        value.right() <= limit && action.right() <= limit,
        "{team:?} {action:?} {value:?}"
    );
    shell.capture_layout("screen-fixed-amount-removed");
    let before = shell.read_app(|app| app.trackers.ledger.clone());
    shell.press("alt-3");
    shell.expect_tile_focus("twins", "the unavailable actions have the keyboard");
    for ((name, place), key) in names.into_iter().zip(positions).zip(["1", "2"]) {
        let label = shell.expect_text(in_table("twins", name));
        assert_eq!(label, place, "showing the reserved digit moves no words");
        let digit = shell.expect_text(in_table("twins", key));
        assert!(
            digit.left() >= label.right()
                && digit.center().y >= label.top()
                && digit.center().y <= label.bottom(),
            "{key} beside {name}"
        );
    }
    shell.capture_layout("screen-fixed-amount-removed-keys");
    shell.press("1 2");
    assert_eq!(typed(shell), None);
    assert_eq!(shell.read_app(|app| app.trackers.ledger.clone()), before);
    click_in(shell, "twins", "Tab actions for Quick actions");
    shell.click(Query::menu("Change actions…"));
    let first = shell.expect_unclipped("Take seal: Party · Seals (Party) +1");
    let down = gpui::ScrollDelta::Lines(gpui::point(0., -100.));
    shell.scroll(first.center(), down, Modifiers::default());
    for (key, name) in ["Key 1", "Key 2"].into_iter().zip(names) {
        shell.expect_unclipped(Query::under("quick-choices", name).role(gpui::Role::CheckBox));
        let key = shell.expect_text(Query::under("quick-order", key));
        assert_eq!(
            shell
                .expect_text(Query::under("quick-order", name))
                .center()
                .y,
            key.center().y,
            "{name}"
        );
    }
    shell.capture_layout("screen-fixed-amount-choices");
    height
}

/// A ledger that cannot be read stops each tile and names the repair.
fn unreadable_ledger(shell: &mut Shell, tiles: [&str; 2]) {
    let ledger = shell.read_app(|app| app.trackers.ledger_path().unwrap());
    fs::write(ledger, "---\ntrackers_version: [\n---\n").unwrap();
    shell.update_and_notify(|root| root.app.trackers.read_disk());
    for id in tiles {
        shell.expect_tile_text(
            id,
            "flow node. The history in the file is safe.",
            "the parser error ends",
        );
        shell.expect_tile_text(id, "Open Trackers (Ctrl+T) to mend it.", "the repair");
    }
}

#[test]
fn a_series_of_day_notices_goes_together_and_a_paused_clock_shows() {
    let mut shell = race("screen-due-series", SIZES[1]);
    let words = fs::read_to_string(note(&mut shell)).unwrap();
    let day = "> day_marks:\n>   market: {name: Market, every: 2, say: Market.}\n> trackers:\n";
    let dated = words.replacen("> trackers:\n", day, 1);
    shell.outside_change_of("Tournament.md", dated.as_bytes(), |root| {
        !root.app.trackers.rules.day_marks.is_empty()
    });
    shell.click(SEAL);
    shell.update_and_notify(|root| {
        let book = &mut root.app.timeline;
        book.touch();
        fs::write(book.path().unwrap(), "Synced.").unwrap();
        book.save();
        let clock = crate::trackers::clock(&root.app.timeline);
        root.app.trackers.follow_clock(clock);
    });
    shell.expect_tile_text("due", "Day notices paused", "beside the notice that works");
    assert_eq!(shell.due_count(), 1);
    shell.update_and_notify(|root| {
        let timeline = &mut root.app.timeline;
        fs::remove_file(timeline.path().unwrap()).unwrap();
        timeline.reload();
        timeline.add(crate::timeline::Kind::Day, None);
        let road = timeline.add(crate::timeline::Kind::Travel, None);
        timeline.event_mut(&road).unwrap().duration = "5 days".into();
        timeline.touch();
        timeline.save();
    });
    assert_eq!(shell.due_count(), 2);
    shell.press("alt-2 down shift-f10");
    shell.click("Dismiss 2 days of Market");
    assert_eq!(shell.due_count(), 1, "the other notice stays");
    shell.click(Query::under("current-result", "Dismiss this message"));
    shell.press("alt-1 ctrl-z");
    assert_eq!(shell.due_count(), 1, "another notice does not show Market");
    shell.expect_contains("Press again to undo.");
    shell.press("ctrl-z");
    assert_eq!(shell.due_count(), 2);
    shell.press("ctrl-shift-z");
    assert_eq!(shell.due_count(), 1, "the series was visible");
}

/// A key on a tile that is out of view shows it. Only the next one acts.
#[test]
fn a_shortcut_reveals_a_hidden_tile_before_it_acts() {
    let mut shell = race("screen-hidden-shortcuts", crate::gui::WINDOW_MIN_SIZE);
    let deep = tiles_file().replace(r#""col": 8, "row": 0"#, r#""col": 8, "row": 30"#);
    write_screen(&mut shell, &deep);
    bell_proposes_favor(&mut shell);
    shell.press("alt-1 alt-down alt-down 2");
    assert_eq!(clock(&mut shell), 0, "the first digit reveals");
    shell.press("2");
    assert_eq!(clock(&mut shell), 20, "the second acts");
    shell.press("alt-2 down alt-down alt-down delete");
    assert_eq!(shell.due_count(), 1);
    shell.press("delete");
    assert_eq!(shell.due_count(), 0);
}

#[test]
fn a_result_stays_clear_of_the_button_that_made_it() {
    let views = crate::gui::harness::layouts("screen-result-clear", Seed::Campaign, |shell| {
        show_race(shell);
        result_above_quick_actions(shell)
    });
    assert!(views.minimum.0 < views.narrow.0, "{views:?}");
    assert!(views.desktop.0 < views.tall.0, "{views:?}");
    assert!(views.narrow.1 < views.desktop.1, "{views:?}");
    assert!(views.compact.1 <= views.desktop.1, "{views:?}");
    assert!(views.desktop.1 <= views.full_4k.1, "{views:?}");
    assert_eq!(views.full_4k.1, 4, "all four actions in view");

    let rows = crate::gui::harness::layouts("screen-trackers-result", Seed::Campaign, |shell| {
        show_race(shell);
        result_above_tracker_actions(shell)
    });
    assert!(
        rows.narrow > rows.desktop && rows.desktop > rows.full_4k,
        "{rows:?}"
    );
    assert_eq!(rows.minimum, rows.narrow);
    assert_eq!(rows.desktop, rows.tall);

    // A result made inside a low tile needs the same room as a grid change.
    let mut shell = race("screen-results-click", SIZES[1]);
    shell.press("ctrl-k");
    let low = format!(
        r#"{{ "version": 2, "grids": [ {{ "id": "table", "name": "Table", "tiles": [
        {{ "id": "party", "col": 0, "row": 4, "cols": 5, "rows": 3, "tabs": [{{ "id": "view", "kind": "party" }}] }},
        {{ "id": "quick", "col": 5, "row": 4, "cols": 4, "rows": 3, "tabs": [{{ "id": "view", "kind": "quick-actions", "actions": {RACE_ACTIONS} }}] }}
        ] }} ] }}"#
    );
    write_screen(&mut shell, &low);
    shell.click(SEAL);
    shell.click(ENTER);
    assert_eq!(clock(&mut shell), 10);
    let latest = shell.expect_unclipped("Window results");
    shell.click("id:older-results");
    shell.settle();
    let open = shell.expect_unclipped("Window results");
    let party = tile_box(&mut shell, "party");
    let quick = tile_box(&mut shell, "quick");
    assert!(open.size.height > latest.size.height);
    assert_eq!(open.bottom(), latest.bottom());
    assert!(
        open.bottom() <= party.top().min(quick.top()),
        "{open:?} over low tiles {party:?}, {quick:?}"
    );
    shell.capture_step("screen-results-click__older");
}

fn usual_result(shell: &mut Shell) -> Bounds<Pixels> {
    // Measure the usual position before the tile can move the result.
    shell.click(ENTER);
    shell.click("Recent actions");
    shell.expect_unclipped("Window results")
}

fn under_result(shell: &mut Shell, action: &str, usual: Bounds<Pixels>) {
    let button = shell.scroll_into_view(action);
    shell.update_and_notify(|root| {
        let scroll = &root.pages.screen.grid("table").scroll;
        let down = usual.center().y - button.y;
        scroll.set_offset(scroll.offset() + gpui::point(px(0.), down));
    });
    shell.wait(std::time::Duration::from_secs(9));
    shell.expect_no_target("Window results", "the first result has gone");
}

fn result_above_tracker_actions(shell: &mut Shell) -> Pixels {
    let usual = usual_result(shell);
    // A tile taller than the window keeps its place through a change of width.
    shell.update_app(|app| app.screen_kept.row_height = Some(120));
    let layout = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
        { "id": "all", "col": 0, "row": 20, "cols": 4, "rows": 12, "tabs": [{ "id": "view", "kind": "trackers" }] }
    ] } ] }"#;
    write_screen(shell, layout);
    under_result(shell, "Collect soul", usual);
    let first = shell.expect_unclipped("Enter room");
    let last = shell.expect_unclipped("Collect soul");
    shell.click_at(last.center());
    assert_eq!(clock(shell), 20);
    shell.expect_focus("Collect soul");
    assert_eq!(shell.expect_unclipped("Collect soul"), last);
    let previous = shell.expect_unclipped("Fight minute…");
    let bar = shell.expect_unclipped("Window results");
    assert!(
        !bar.intersects(&previous),
        "{bar:?} over Fight minute: {previous:?}"
    );
    assert!(
        bar.bottom() <= first.top(),
        "{bar:?} over the row ending at {last:?}"
    );
    shell.capture_layout("screen-trackers-result");
    shell.click_at(last.center());
    assert_eq!(clock(shell), 30);
    shell.wait(std::time::Duration::from_secs(9));
    shell.expect_no_target("Window results", "Enter makes its own result");
    shell.press("enter");
    assert_eq!(clock(shell), 40);
    assert!(shell.expect_unclipped("Window results").bottom() <= first.top());
    shell.press("ctrl-z");
    assert_eq!(clock(shell), 30);
    if shell.size() == gpui::size(px(SIZES[0].0), px(SIZES[0].1)) {
        narrowing_wraps_the_actions(shell, first, last);
        // The previous check left the pointer on the result, holding it open.
        shell.pointer_batch(vec![pointer::hover(first.center())]);
    }
    if shell.size().width == px(SIZES[0].0) {
        // Fit the whole tile. On Enter the tile takes focus and a taller one would scroll.
        shell.update_app(|app| app.screen_kept.row_height = Some(88));
        write_screen(shell, &layout.replace(r#""rows": 12"#, r#""rows": 3"#));
        under_result(shell, "Collect soul", usual);
        let before = clock(shell);
        shell.click("Fight minute…");
        shell.type_text("3");
        shell.press("enter");
        assert_eq!(clock(shell), before + 3);
        assert!(tile_has_keyboard(shell, "all"), "the field closed");
        shell.capture_step("screen-trackers-amount-result");
        let last = shell.expect_unclipped("Collect soul");
        let first = shell.expect_unclipped("Enter room");
        assert!(usual.intersects(&last), "{usual:?} would hide {last:?}");
        let bar = shell.expect_unclipped("Window results");
        assert!(
            !bar.intersects(&last),
            "{bar:?} over {last:?} after an amount"
        );
        assert!(bar.bottom() <= first.top());
        shell.press("ctrl-z");
        assert_eq!(clock(shell), before);
    }
    last.bottom() - first.top()
}

fn narrowing_wraps_the_actions(shell: &mut Shell, first: Bounds<Pixels>, last: Bounds<Pixels>) {
    for moved in [false, true] {
        shell.wait(std::time::Duration::from_secs(9));
        shell.resize(SIZES[1].0, SIZES[1].1);
        shell.click("Enter room");
        let bar = shell.expect_unclipped("Window results");
        assert!(bar.intersects(&last), "{bar:?} would hide {last:?}");
        if moved {
            shell.pointer_batch(vec![pointer::hover(bar.center())]);
        }
        // The test window reports the origin on resize. Keep the pointer where the DM left it.
        shell.in_window(|window, cx| {
            let at = window.mouse_position();
            window.resize(gpui::size(px(SIZES[0].0), px(SIZES[0].1)));
            window.bounds_changed(cx);
            window.dispatch_event(pointer::hover(at), cx);
        });
        shell.expect_focus("Enter room");
        assert_eq!(shell.expect_unclipped("Collect soul"), last);
        let narrow = shell.expect_unclipped("Window results");
        if moved {
            assert_eq!(
                narrow.bottom(),
                bar.bottom(),
                "the pointer is on the result"
            );
        } else {
            assert!(narrow.bottom() <= first.top(), "{narrow:?} over {last:?}");
        }
    }
}

fn result_above_quick_actions(shell: &mut Shell) -> (Pixels, usize) {
    let usual = usual_result(shell);
    // A grid that scrolls can put the button anywhere, also where the result comes.
    let file = tiles_file();
    let low = file.replacen(r#""col": 0, "row": 0"#, r#""col": 0, "row": 48"#, 1);
    let low = low.replacen(r#""col": 4, "row": 0"#, r#""col": 4, "row": 80"#, 1);
    assert_ne!(low, file);
    write_screen(shell, &low);
    let grid = shell.update(|root, _, _| root.pages.screen.grid("table").scroll.bounds());
    under_result(shell, ENTER, usual);
    let button = shell.expect_unclipped(ENTER);
    let at = button.center();
    assert!(usual.contains(&at), "{usual:?} comes over {button:?}");
    let before = clock(shell);
    shell.click_at(at);
    let bar = shell.expect_unclipped("Window results");
    shell.click_at(at);
    assert_eq!(clock(shell), before + 20, "{bar:?} over {button:?}");
    let bar = shell.expect_unclipped("Window results");
    assert!(bar.bottom() <= button.top(), "{bar:?} over {button:?}");
    let undo = shell.target_starting("Undo: ");
    let off = shell.expect_unclipped(&undo).center().y - bar.center().y;
    assert!(off.abs() <= px(1.), "{undo} is {off:?} from the middle");
    shell.capture_step("screen-result-clear");
    let headings = [
        "tab Quick actions",
        "Tab actions for Quick actions",
        "Add tab",
    ]
    .map(|part| (part, shell.expect_unclipped(in_table("quick", part))));
    let visible = shell.whole_rows("screen-table-5:quick-view-quick-");
    let (width, height) = crate::gui::WINDOW_MIN_SIZE;
    if shell.size() == gpui::size(px(width), px(height)) {
        opening_older_results(shell, grid, bar, usual);
    }
    for (part, header) in headings {
        assert!(
            bar.bottom() <= header.top(),
            "{bar:?} over {part}: {header:?}"
        );
    }
    (grid.size.height, visible)
}

fn opening_older_results(
    shell: &mut Shell,
    grid: Bounds<Pixels>,
    bar: Bounds<Pixels>,
    usual: Bounds<Pixels>,
) {
    use crate::gui::theme::{CONTROL_HEIGHT, S};

    // The bar keeps its place when the pointer is on it and another result comes.
    shell.pointer_batch(vec![pointer::hover(bar.center())]);
    shell.update_app(|app| {
        app.screen.add_grid("Grid 2").unwrap();
    });
    shell.expect_target("id:older-results", "the new grid is the newest result");
    let next = shell.expect_unclipped("Window results");
    assert_eq!(next.bottom(), bar.bottom());
    shell.pointer_batch(vec![pointer::hover(grid.origin)]);
    shell.wait(std::time::Duration::from_secs(9));
    shell.expect_no_target("Window results", "the result goes when the pointer leaves");
    // Just under a control the bar opens its list over it, and not away from the pointer.
    let button = shell.expect_unclipped(ENTER);
    shell.update_and_notify(|root| {
        let scroll = &root.pages.screen.grid("table").scroll;
        // The Bell adds a row of actions. Leave that row and its gap below the button.
        let down = usual.top() - CONTROL_HEIGHT - S - button.bottom();
        scroll.set_offset(scroll.offset() + gpui::point(px(0.), down));
    });
    let at = shell.expect_unclipped(ENTER).center();
    shell.click_at(at);
    let bar = shell.expect_unclipped("Window results");
    assert!(bar.top() > at.y, "{bar:?} over {at:?}");
    shell.click("id:older-results");
    let open = shell.expect_unclipped("Window results");
    assert_eq!(open.bottom(), bar.bottom());
    assert!(open.contains(&at), "{open:?} has no room for {at:?}");
}

/// When a row wraps, the next buttons are as useful as the one that was pressed.
fn expect_actions_clear(shell: &mut Shell) {
    let bar = shell.expect_unclipped("Window results");
    for name in [
        "Cistern or Sands",
        "Fight minute…",
        "Collect soul",
        "Set value: Elapsed race time",
    ] {
        let action =
            shell.expect_bounds(Query::under("trackers-scroll", name), "an adjacent action");
        assert!(!bar.intersects(&action), "{bar:?} over {name}: {action:?}");
    }
}

#[test]
fn tracker_controls_in_a_four_column_lookup_tile() {
    let sizes = crate::gui::harness::layouts("tracker-controls", Seed::Campaign, |shell| {
        use crate::gui::kit::measure::width;
        crate::gui::pages::trackers::tests::race_in_play(shell);
        shell.click("DM screen");
        let tile = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
          { "id": "look", "col": 0, "row": 0, "cols": 4, "rows": 12, "tabs": [{ "id": "view", "kind": "lookup" }] }
        ] } ] }"#;
        write_screen(shell, tile);
        shell.press("ctrl-t");
        shell.capture_layout("tracker-tile-actions");
        let party = shell.expect_text(Query::under("trackers-scroll", "Party"));
        let take = shell.expect_bounds("Take seal: Party", "the team action");
        let seals = shell.expect_bounds("Set value: Seals · Party", "the team value");
        assert!(seals.right() - party.left() <= crate::gui::theme::LIST_MEASURE);
        assert_eq!(take.center().y, seals.center().y);
        let team_height = seals.bottom() - party.top();
        let souls = shell.expect_text(Query::under("trackers-scroll", "Souls in the jar"));
        let count = shell.expect_unclipped("Set value: Souls in the jar");
        assert!(
            souls.top() < count.center().y && count.center().y < souls.bottom(),
            "no actions between {souls:?} and {count:?}"
        );
        let end = shell
            .update(|_, window, _| souls.left() + width(window, Type::Strong, "Souls in the jar"));
        assert!(
            (count.left() - end - XS - crate::gui::theme::FOCUS_WIDTH).abs() <= px(1.),
            "{souls:?} to {count:?}"
        );
        for label in [
            "Enter room",
            "Cistern or Sands",
            "Reach Kitchens seal",
            "Alcove rest",
            "Fight minute…",
            "Collect soul",
        ] {
            let button = shell.expect_unclipped(label);
            let words = shell.expect_unclipped(&format!("label:{label}"));
            let needed = shell.update(|_, window, _| width(window, Type::Body, label));
            assert!(
                words.size.width + px(1.) >= needed,
                "{label}: {words:?} needs {needed:?}"
            );
            assert!(button.size.height >= MIN_TARGET);
        }
        let heading = shell.expect_text(Query::under("trackers-scroll", "Elapsed race time"));
        assert!(
            heading.size.height <= Type::Strong.line_px() * 2.,
            "{heading:?}"
        );
        shell.expect_unclipped("Set value: Elapsed race time");
        shell.expect_unclipped("History of Elapsed race time");
        shell.expect_unclipped("More actions for Elapsed race time");
        let first = shell.expect_unclipped("Enter room");
        let span = shell.expect_unclipped("Collect soul").bottom() - first.top();
        let visible = shell.whole_rows("trackers-action-");
        // This Lookup tile is on the left, with room for the hint on its right.
        shell.tab_into("Fight minute…", 16);
        let hint = shell.expect_text("Fight minute… · Elapsed race time +amount".into());
        let more = shell.expect_unclipped("More actions for Elapsed race time");
        assert!(
            hint.left() >= more.right(),
            "{hint:?} over the tile at {more:?}"
        );
        shell.capture_layout("tracker-tile-action-hint");
        shell.click("Cistern or Sands");
        assert_eq!(clock(shell), 20);
        shell.capture_layout("tracker-tile-result");
        expect_actions_clear(shell);
        if shell.size() == gpui::size(px(960.), px(640.)) {
            let bar = shell.expect_unclipped("Window results");
            assert!(!bar.intersects(&tile_box(shell, "look")));
            for action in ["Crowd loves it", "Throw a gift"] {
                let button = shell.expect_unclipped(Query::under("trackers-scroll", action));
                assert!(
                    !bar.intersects(&button),
                    "{bar:?} over {action} at {button:?}"
                );
                shell.tab_into(action, 16);
                shell.expect_focus(action);
                assert!(
                    !shell
                        .expect_unclipped("Window results")
                        .intersects(&shell.expect_unclipped(action))
                );
            }
        }
        shell.click("Undo: Cistern or Sands");
        assert_eq!(clock(shell), 0);
        for n in 1..=2 {
            shell.click_at(first.center());
            assert_eq!(clock(shell), 10 * n);
            shell.expect_focus("Enter room");
            assert_eq!(shell.expect_unclipped("Enter room"), first);
        }
        assert_eq!(shell.due_count(), 1);
        shell.click("Show notice");
        shell.expect_focus("Roll Rival Track");
        let field = shell.target_starting(
            Query::from("Enter a roll for Rival Track").role(gpui::Role::TextInput),
        );
        let empty = shell.expect_unclipped(&field);
        let die = |shell: &mut Shell| shell.expect_text(Query::under("trackers-scroll", "1d6"));
        let before = die(shell);
        assert!(empty.contains(&before.center()));
        let wandering = shell
            .target_starting(Query::from("Enter a roll for Wandering").role(gpui::Role::TextInput));
        let d8 = shell.expect_text(Query::under("trackers-scroll", "1d8"));
        assert!(shell.expect_unclipped(&wandering).contains(&d8.center()));
        shell.type_in(&field, "6");
        shell.expect_focus(&field);
        assert_eq!(shell.expect_unclipped(&field), empty);
        assert_eq!(die(shell), before);
        shell.expect_unclipped("Use roll · Rival Track");
        let bar = shell.expect_unclipped("Window results");
        let done = shell.target_starting("Done: ");
        let finish = shell.expect_unclipped(&done);
        assert!(!bar.intersects(&finish));
        assert!(!bar.intersects(&tile_box(shell, "look")));
        shell.capture_layout("tracker-tile-roll");
        shell.press("enter");
        shell.expect_words("Next Keyring · 1 of 3 rolled");
        let pending =
            crate::gui::pages::trackers::tests::pending_team_value(shell, "tracker-tile-pending");
        (span, visible, pending, team_height)
    });
    assert!(sizes.minimum.1 < sizes.narrow.1, "{sizes:?}");
    assert!(sizes.narrow.0 > sizes.desktop.0, "{sizes:?}");
    assert!(sizes.compact.1 < sizes.desktop.1, "{sizes:?}");
    assert!(sizes.desktop.0 > sizes.full_4k.0, "{sizes:?}");
    assert!(sizes.minimum.2 > sizes.desktop.2, "{sizes:?}");
    assert!(sizes.narrow.3 > sizes.compact.3, "{sizes:?}");
    assert_eq!(sizes.desktop.3, sizes.full_4k.3);
}

#[test]
fn trackers_in_the_lookup_tile_and_the_timeline_result() {
    let mut shell = race("screen-trackers-lookup", SIZES[1]);
    let lookup = r#"{ "id": "none", "col": 0, "row": 4, "cols": 8, "rows": 8, "tabs": [{ "id": "view", "kind": "lookup" }] }"#;
    let file = tiles_file();
    let none = file.find(r#"{ "id": "none""#).unwrap();
    write_screen(&mut shell, &format!("{}{lookup} ] }} ] }}", &file[..none]));
    shell.press("ctrl-t");
    shell.click("History of Elapsed race time");
    shell.press("escape");
    shell.expect_focus("History of Elapsed race time");
    shell.press("ctrl-j");
    assert!(shell.notes_open());
    shell.click("History of Elapsed race time");
    shell.press("alt-4");
    assert!(tile_has_keyboard(&mut shell, "none"));
    shell.press("escape");
    shell.expect_focus("History of Elapsed race time");
    assert!(shell.notes_open(), "the history took Escape first");
    shell.press("escape");
    assert!(!shell.notes_open(), "the next Escape closes Notes");
    shell.click(Query::under("trackers-scroll", "Cistern or Sands"));
    shell.expect_text(Query::under("trackers-sign", "Bell is due"));
    shell.expect_unclipped("id:trackers-show-due");
    let party = shell.expect_text(Query::under("trackers-scroll", "Party"));
    let take = shell.expect_unclipped(Query::under("trackers-scroll", "Take seal: Party"));
    let seals = shell.expect_unclipped("Set value: Seals · Party");
    assert!(party.center().y >= take.top() && party.center().y <= take.bottom());
    assert!(seals.right() - party.left() <= crate::gui::theme::LIST_MEASURE);
    shell.capture("screen-trackers-lookup__hidden__1920x1080");
    let narrow = lookup.replace("\"cols\": 8", "\"cols\": 4");
    shell.resize(960., 640.);
    let bar = shell.expect_unclipped("Window results");
    assert!(!bar.intersects(&tile_box(&mut shell, "none")));
    shell.capture_step("screen-trackers-lookup__resized");
    expect_actions_clear(&mut shell);
    write_screen(&mut shell, &format!("{}{narrow} ] }} ] }}", &file[..none]));
    let find = shell.expect_unclipped("Find a tracker");
    let show = shell.expect_unclipped("id:trackers-show-due");
    assert!(show.top() >= find.bottom(), "each has its own line");
    let bar = shell.expect_unclipped("Window results");
    assert!(!bar.intersects(&tile_box(&mut shell, "none")));
    shell.capture("screen-trackers-lookup__narrow__960x640");
    expect_actions_clear(&mut shell);
    shell.resize(1920., 1080.);
    write_screen(&mut shell, &format!("{}{lookup} ] }} ] }}", &file[..none]));
    shell.click("Show notice");
    shell.expect_focus("Roll Rival Track");
    // A roll that the DM types stays through another act and the rail.
    let field = shell
        .target_starting(Query::from("Enter a roll for Rival Track").role(gpui::Role::TextInput));
    shell.type_in(&field, "6");
    shell.click(Query::under("trackers-scroll", "Enter room"));
    shell.click_through(&[
        "id:nav-trackers",
        "First due notice",
        "Undo: Enter room",
        "Use roll · Rival Track",
    ]);
    assert!(shell.has_text(|words| words.contains(": 6 · ")));
    shell.capture("screen-trackers-lookup__01-notice__1920x1080");
    // The result can go on the Timeline once, with its own Undo.
    let before = shell.event_count();
    shell.click(ENTER);
    shell.click("Add to Timeline");
    assert_eq!(shell.event_count(), before + 1);
    let now = clock(&mut shell);
    let undo = undo_named(&mut shell, "Undo add");
    shell.click(&undo);
    assert_eq!((shell.event_count(), clock(&mut shell)), (before, now));
    shell.click("Recent actions");
    shell.click(Query::under("current-result", "Add to Timeline"));
    shell.click("Show event");
    assert_eq!(shell.page(), Page::Timeline);
    shell.click(&undo);
    shell.click("DM screen");
    shell.press("f6 ctrl-z");
    assert_eq!(clock(&mut shell), now - 10, "one ticket for the event");

    // A pinned section beside Lookup in one tile. Escape in a history goes back to Trackers.
    let rules = note(&mut shell);
    let words = fs::read_to_string(&rules).unwrap();
    fs::write(rules, format!("{words}\n## Prizes\n\nA silver key.\n")).unwrap();
    shell.focus_window_again();
    let pin = r#""tabs": [{ "id": "pin", "kind": "section", "note": "Tournament.md", "heading": "Prizes" }, "#;
    let beside = lookup.replace(r#""tabs": ["#, pin);
    write_screen(&mut shell, &format!("{}{beside} ] }} ] }}", &file[..none]));
    shell.click("tab Prizes");
    shell.expect_tile_text("none", "A silver key.", "the pin");
    click_in(&mut shell, "none", "Open note");
    shell.press("ctrl-t");
    shell.click("History of Elapsed race time");
    shell.press("alt-4 escape");
    assert!(
        shell.trackers_open(),
        "not to the pin that opened the note before"
    );
    shell.expect_focus("History of Elapsed race time");
    shell.press("ctrl-t");

    // The words fit inside the tile, but the outer grid can hide them below its edge.
    let deep = lookup.replace(r#""row": 4"#, r#""row": 30"#);
    write_screen(&mut shell, &format!("{}{deep} ] }} ] }}", &file[..none]));
    // A wide rail has room for the count and the key.
    let count = shell.expect_unclipped("First due notice");
    let key = shell.expect_text(Query::under("rail", "Ctrl+T"));
    assert!(count.right() <= key.left());
    shell.click("First due notice");
    shell.expect_no_target("id:trackers-show-due", "the Bell starts in view");
    let search = shell.expect_unclipped("Find a tracker");
    shell.update_and_notify(|root| {
        let grid = &root.pages.screen.grid("table").scroll;
        let down = grid.bounds().bottom() - search.bottom();
        grid.set_offset(grid.offset() + gpui::point(px(0.0), down));
    });
    shell.expect_unclipped("Find a tracker");
    shell.expect_text(Query::under("trackers-sign", "Bell is due"));
    shell.click("id:trackers-show-due");
    shell.expect_focus("Roll Rival Track");
}
