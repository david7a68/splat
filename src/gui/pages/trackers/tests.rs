//! Trackers in Lookup's panel: the empty state's route, the Tournament's note in play beside the
//! Session page, a quick action and its Undo, a Due row and `Done`, an amount typed for an action
//! that asks, and the panel's captures (`trackers__*`, paired with the references).
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use crate::fixtures::Seed;
use crate::gui::harness::Shell;
use gpui::px;
use std::fs;

const EXAMPLE: &str = include_str!("../../../../docs/design/world-examples/heralds-tournament.md");

/// A day mark of the Tournament.
const MONTH_END: &str = "> day_marks:\n>   month_end:\n>     name: End of month\n>     every: 30\n>     from: 2\n>     say: Move the rival powers. Pay each team its prize money, and roll Instability if chaos has begun.\n>     changes:\n>     - {tracker: favor, add: 1}\n";

fn table(heading: &str, key: &str, dice: &str, rows: &[(&str, &str)]) -> String {
    let mut text = format!(
        "## {heading}\n\n<!-- splat:rolls key={key} dice={dice} -->\n\n| {} | Result |\n| --- | --- |\n",
        dice.trim_start_matches('1')
    );
    for (value, row) in rows {
        text.push_str(&format!("| {value} | {row} |\n"));
    }
    text.push('\n');
    text
}

/// The vault's Tournament note as the example writes it (with `Fight minute` asking for its
/// amount), its tables, and the note in play, as the switch in Campaign → Rules and runs saves it.
pub(crate) fn race_in_play(shell: &mut Shell) {
    shell.update_app(|app| {
        let campaign = app.campaigns.active_campaign().expect("a campaign");
        let dir = campaign.path.clone();
        let start = EXAMPLE.find("````markdown\n").unwrap() + "````markdown\n".len();
        let end = start + EXAMPLE[start..].find("````").unwrap();
        let id = splat::character::stable_id("Tournament.md");
        let note = EXAMPLE[start..end]
            .replace("<a new UUID>", &id.to_string())
            .replace(
                ">     - label: Fight minute\n>       add: 1",
                ">     - label: Fight minute\n>       add: ask",
            );
        fs::write(dir.join("Tournament.md"), note).unwrap();
        let rival = [
            ("1", "Loses its way in the Kitchens."),
            ("2–5", "Moves one room on."),
            ("6", "Takes a seal and wounds a rival."),
        ];
        let wander = [
            ("1-6", "Nothing comes."),
            ("7-8", "Two Sand Wraiths at the next door."),
        ];
        let tables = [
            table("Rival Track", "rival_track", "1d6", &rival),
            table("Wandering, 0:00 to 0:39", "wander_early", "1d8", &wander),
            table("Wandering, 0:40 to 1:19", "wander_middle", "1d8", &wander),
            table("Wandering, 1:20 and later", "wander_late", "1d8", &wander),
            table("Gifts", "gifts", "1d6", &[("1-6", "A healing potion.")]),
        ];
        fs::write(
            dir.join("Undercroft Tables.md"),
            format!("# Undercroft Tables\n\n{}", tables.concat()),
        )
        .unwrap();
        let catalogue = crate::content_workspace::Catalogue::load(&[], Some(&campaign)).unwrap();
        let mut options = crate::encounter_settings::Options::load(&campaign, &catalogue).unwrap();
        options.rules.in_play.push(id);
        let document = crate::content_workspace::CampaignDocument::load(&campaign).unwrap();
        options.save(&campaign, &document.text).unwrap();
        app.lookup.refresh();
        app.lookup.files_changed = true;
    });
    assert!(
        shell.read_app(|app| app.trackers.in_play()),
        "the note is in play"
    );
}

/// The evening's session: `The Race`, with the Shrine of Cinders planned for tonight, its note
/// saved, on the Session page's plan.
pub(crate) fn the_race_session(shell: &mut Shell) {
    crate::gui::pages::sessions::tests::new_session_on_page(shell, "The Race");
    shell.update_and_notify(|root| {
        let words = root
            .app
            .sessions
            .gv_note_words(&crate::gui::pages::sessions::NoteView::Page)
            .unwrap_or_default();
        let words = words.replace(
            "## Plan for tonight\n",
            "## Plan for tonight\n\n- [[Shrine of Cinders]]\n",
        );
        root.app.sessions.gv_note_set(&words);
        let id = root.app.sessions.selected().unwrap();
        assert!(root.app.sessions.gv_start_play(id));
        root.app.sessions.flush();
    });
}

/// Show the plan beside Lookup.
fn show_plan(shell: &mut Shell) {
    shell.click("Plan");
}

/// The jump must show the control and give it the keyboard, even after a pointer press.
pub(crate) fn expect_focus(shell: &mut Shell, name: &str) {
    shell.settle();
    let target = shell.expect_bounds(name, "the notice control");
    let focused = crate::gui::kit::probe::focused();
    assert!(
        focused.is_some_and(|(bounds, view)| bounds == target && bounds.intersect(&view) == bounds),
        "{name} must have focus in view, got {focused:?} for {target:?}"
    );
}

/// Press `name` in the Trackers view, scrolled first so the target is whole in view, as the DM
/// scrolls to it: the harness presses where a target was laid out, in view or not.
pub(crate) fn press_in_view(shell: &mut Shell, name: &str) {
    reveal_in_view(shell, name);
    shell.click(name);
}

fn reveal_in_view(shell: &mut Shell, name: &str) {
    let target = shell
        .bounds(name)
        .unwrap_or_else(|| panic!("no target named {name:?}"));
    shell.update_and_notify(|root| {
        let scroll = &root.pages.trackers.scroll;
        let (view, now) = (scroll.bounds(), scroll.offset());
        let y = crate::gui::kit::reveal::offset_for(
            target,
            view,
            now.y,
            scroll.max_offset().y,
            crate::gui::kit::reveal::Align::Least,
        );
        scroll.set_offset(gpui::point(now.x, y));
    });
}

pub(crate) fn value(shell: &mut Shell, key: &str, instance: Option<&str>) -> i64 {
    shell.read_app(|app| app.trackers.state.value(&app.trackers.rules, key, instance))
}

/// A typo keeps the field and its keyboard. The caller types the correction directly.
pub(crate) fn mistype_number(shell: &mut Shell) {
    let ledger = shell.read_app(|app| app.trackers.ledger_path().unwrap());
    let before = fs::read(&ledger).unwrap();
    shell.type_text("1O");
    shell.press("enter");
    assert_eq!(fs::read(&ledger).unwrap(), before);
    assert_eq!(
        shell.read_app(|app| app.trackers.test_typed().map(str::to_owned)),
        Some("1O".to_owned())
    );
    assert!(shell.has_text(|s| s.contains("whole number") && s.contains("Escape")));
    shell.press("ctrl-a");
}

/// T19.1: with no house rule note in play, Ctrl+T shows the empty state, whose route shows
/// Campaign → Rules and runs.
#[test]
fn no_note_in_play_routes_to_the_rules() {
    let mut empty = Shell::new("trackers-no-campaign", Seed::Empty);
    let home = empty.page();
    empty.type_in("Campaign name", "Salt");
    empty.press("ctrl-t");
    empty.capture_layout("trackers-campaign-setup");
    empty.click("Go to campaign setup");
    assert_eq!(empty.page(), home, "reuse the visible form");
    empty.press("end");
    empty.type_text(" Road");
    assert_eq!(
        empty.read_app(|app| app.campaigns.form_words().0.to_owned()),
        "Salt Road"
    );
    empty.click("Library");
    empty.press("ctrl-t");
    empty.expect_unclipped("id:trackers-campaign");
    empty.click("id:trackers-campaign");
    assert_eq!(empty.page(), crate::Page::Settings);
    empty.expect_bounds("Campaign name", "Trackers reaches the add form");
    assert_eq!(
        empty.read_app(|app| app.campaigns.form_words().0.to_owned()),
        "Salt Road"
    );
    let mut closed = Shell::small("trackers-closed", Seed::Campaign);
    closed.update_app(|app| app.campaigns.choose(None));
    closed.press("f1");
    assert!(
        closed.shows_text("Open or add a campaign to take notes"),
        "closed campaign help"
    );
    closed.press("escape ctrl-t");
    closed.capture_layout("trackers-closed");
    let button = closed.bounds("id:trackers-campaign").unwrap();
    assert!(
        crate::gui::kit::probe::find_all("Open a campaign").contains(&button),
        "shared picker label"
    );
    closed.click("id:trackers-campaign");
    assert!(
        closed.has_target("Add campaign"),
        "Trackers opened the campaign picker"
    );
    let mut shell = Shell::new("trackers-empty", Seed::Campaign);
    crate::gui::pages::run::test_open::open_saved(&mut shell, crate::fixtures::RUN);
    shell.screen_reader();
    shell.press("ctrl-t");
    let reason = "Pause the fight first. Making a note also puts its rule in play.";
    assert_eq!(
        shell.accessible("Button", MAKE_HOUSE_RULE)["description"],
        reason,
        "Trackers explains the rule switch"
    );
    shell.press("ctrl-t");
    shell.update(|root, _, cx| root.show_page(crate::Page::Campaign, cx));
    shell.update_app(|app| app.set_campaign_tab(crate::CampaignTab::RunSettings));
    assert_eq!(
        shell.accessible("Button", MAKE_HOUSE_RULE)["description"],
        reason,
        "Rules and runs explains the rule switch"
    );
    shell.update(|root, _, cx| root.show_page(crate::Page::Run, cx));
    shell.click_through(&["End fight…", "id:run-end-confirm", "Close fight"]);
    crate::gui::pages::encounters::tests::ready(&mut shell);
    // The rail's Trackers shows it, and hides it again, as Ctrl+T does.
    shell.click("id:nav-trackers");
    assert!(shell.trackers_open(), "the rail shows Trackers");
    shell.expect_bounds("Trackers (open)", "the rail identifies this view");
    shell.expect_no_target("Lookup (open)", "one view at a time");
    shell.click("id:nav-lookup");
    assert!(shell.lookup_open() && !shell.trackers_open());
    shell.expect_bounds("Lookup (open)", "the rail switched to Lookup");
    shell.click("id:nav-lookup");
    assert!(!shell.lookup_open());
    shell.click("id:nav-trackers");
    shell.click("id:nav-trackers");
    assert!(!shell.trackers_open());
    // Opening Trackers gives it the keyboard. A closed panel always opens
    // on Lookup with Ctrl+K, even when it last showed Trackers.
    shell.press("ctrl-t");
    assert!(shell.read_root_window(super::super::lookup::has_keyboard));
    shell.press("escape ctrl-k");
    assert!(
        shell.lookup_open() && !shell.trackers_open(),
        "Ctrl+K opens Lookup after Trackers"
    );
    shell.type_text("goblin");
    assert_eq!(shell.lookup_query(), "goblin");
    let entry = shell
        .lookup_entry_name()
        .expect("Lookup opened a reference");
    shell.press("ctrl-t");
    assert!(shell.trackers_open());
    shell.press("ctrl-k");
    assert!(shell.lookup_open() && !shell.trackers_open());
    assert_eq!(shell.lookup_entry_name(), Some(entry));
    shell.type_text("wolf");
    assert_eq!(
        shell.lookup_query(),
        "wolf",
        "Lookup selected the previous search"
    );
    shell.click("Clear");
    shell.press("escape");
    assert!(!shell.lookup_open());
    shell.press("ctrl-t");
    assert!(shell.read(|root| root.app.lookup.on_trackers()));
    // A campaign with no house rule note: the next step is to make one (#1102), and Rules and
    // runs says the same (`house_rule_step`).
    use crate::trackers::view::{MAKE_HOUSE_RULE, RULES_ROUTE};
    assert!(
        shell.bounds(MAKE_HOUSE_RULE).is_some() && shell.bounds(RULES_ROUTE).is_none(),
        "with no house rule note, the empty state offers to make one"
    );
    shell.capture("trackers__00-no-house-rules__1200x800");
    shell.update(|root, _, cx| root.show_page(crate::Page::Campaign, cx));
    shell.update_app(|app| app.set_campaign_tab(crate::CampaignTab::RunSettings));
    let make_in_rules = format!("id:run-make-rule-{}", campaign_id(&mut shell));
    shell.expect_bounds(&make_in_rules, "Rules and runs offers the same step");
    // The press makes the note with its example tracker and puts it in play, and writes
    // nothing else: the initiative choice and its rule file keep their bytes. Rules and runs
    // shows the result with its Undo.
    let root = shell.read_app(|app| app.campaigns.active_campaign().unwrap().path);
    let initiative = root.join("Rules/Encounter Initiative.md");
    let read = |path: &std::path::Path| fs::read(path).ok();
    let (initiative_before, manifest_before) = (read(&initiative), read(&root.join("Campaign.md")));
    let grouping = |shell: &mut Shell| {
        shell.read(|root| root.app.encounters.run_form().map(|form| form.grouping))
    };
    let grouping_before = grouping(&mut shell);
    shell.update(|root, _, cx| root.show_page(crate::Page::Sessions, cx));
    if !shell.trackers_open() {
        shell.press("ctrl-t");
    }
    shell.press("ctrl-t ctrl-t");
    expect_focus(&mut shell, MAKE_HOUSE_RULE);
    shell.press("enter");
    assert!(
        shell.read(|root| root.app.trackers.in_play()),
        "the new note is in play"
    );
    assert_eq!(
        shell.page(),
        crate::Page::Sessions,
        "making a rule keeps the page"
    );
    assert!(shell.trackers_open());
    assert_eq!(
        read(&initiative),
        initiative_before,
        "the initiative rule file keeps its bytes"
    );
    assert_eq!(
        grouping(&mut shell),
        grouping_before,
        "the initiative choice stays"
    );
    assert!(
        shell
            .bounds("Made House rules and put it in play.")
            .is_some()
            && shell.bounds("Undo add house rule note").is_some(),
        "Trackers shows the result with its Undo"
    );
    let note = fs::read_to_string(root.join("House rules.md")).unwrap();
    assert!(note.contains("implementation: splat:house_rules") && note.contains("Renown"));
    let entry = splat::content::Entry::parse("House rules.md", &note).unwrap();
    let checked = splat::content::validate(std::slice::from_ref(&entry));
    assert!(
        checked.warnings.is_empty() && checked.errors.is_empty(),
        "the new note has no warning: {:?} {:?}",
        checked.warnings,
        checked.errors
    );
    if !shell.read(|root| root.app.lookup.open && root.app.lookup.on_trackers()) {
        shell.press("ctrl-t");
    }
    shell.settle();
    shell.expect_bounds("Good deed", "Trackers shows the example tracker");
    shell.capture("trackers__00b-made-a-house-rule__1200x800");
    shell.expect_unclipped("Edit rule");
    // Its Undo takes back both writes, to the bytes: the note goes, and `Campaign.md` is as it
    // was.
    shell.click("Undo add house rule note");
    assert!(
        !root.join("House rules.md").exists(),
        "Undo removes the note"
    );
    assert_eq!(
        read(&root.join("Campaign.md")),
        manifest_before,
        "Undo puts back the campaign's bytes"
    );
    assert_eq!(read(&initiative), initiative_before);
    assert!(!shell.read(|root| root.app.trackers.in_play()));
    // Made again, for the route below.
    shell.update(|root, _, cx| root.show_page(crate::Page::Campaign, cx));
    shell.update_app(|app| app.set_campaign_tab(crate::CampaignTab::RunSettings));
    shell.click(&make_in_rules);
    assert_eq!(shell.page(), crate::Page::Campaign);
    assert!(shell.read(|root| root.app.campaign_tab() == crate::CampaignTab::RunSettings));
    shell.expect_bounds(
        "Undo add house rule note",
        "the same result is in Rules and runs",
    );
    assert!(shell.read(|root| root.app.trackers.in_play()));
    let rule = root.join("House rules.md");
    let current = fs::read_to_string(&rule).unwrap();
    fs::write(&rule, format!("{current}\nOther words.\n")).unwrap();
    shell.update_app(|app| app.check_files());
    shell.settle();
    shell.expect_no_target(
        "Undo add house rule note",
        "Changed house rules end Undo on reload",
    );
    // Switched off, the note is there to turn on: the next step is the route.
    shell.update(|root, _, cx| root.show_page(crate::Page::Campaign, cx));
    shell.update_app(|app| app.set_campaign_tab(crate::CampaignTab::RunSettings));
    shell.click_through(&["House rules", "Save run settings"]);
    assert!(!shell.read(|root| root.app.trackers.in_play()));
    shell.update(|root, _, cx| root.show_page(crate::Page::Sessions, cx));
    if !shell.read(|root| root.app.lookup.open && root.app.lookup.on_trackers()) {
        shell.press("ctrl-t");
    }
    shell.settle();
    shell.expect_no_target(
        MAKE_HOUSE_RULE,
        "with a note to turn on, the empty state shows its route",
    );
    shell.press("ctrl-t ctrl-t");
    expect_focus(&mut shell, RULES_ROUTE);
    shell.press("enter");
    assert_eq!(shell.page(), crate::Page::Campaign);
    assert!(shell.read_app(|app| app.campaign_tab() == crate::CampaignTab::RunSettings));
}

#[test]
fn edit_the_new_rule_and_return_to_trackers() {
    let mut shell = Shell::new("trackers-edit", Seed::Campaign);
    crate::gui::pages::encounters::tests::ready(&mut shell);
    shell.press("ctrl-t");
    shell.click(crate::trackers::view::MAKE_HOUSE_RULE);
    shell.click("Edit rule");
    crate::gui::pages::library::tests::loaded(&mut shell);
    assert!(
        shell.library_source_open(),
        "Edit rule opens the new note's source"
    );
    let changed = shell
        .library_draft()
        .replace("Good deed", "Help a stranger");
    shell.update_app(move |app| app.library.edit_draft(&changed));
    shell.press("ctrl-s");
    if !shell.trackers_open() {
        shell.press("ctrl-t");
    }
    shell.wait_until("the edited action returned to Trackers", |root| {
        root.app.trackers.rules.trackers.iter().any(|tracker| {
            tracker
                .def
                .as_ref()
                .is_ok_and(|def| def.quick.iter().any(|q| q.label == "Help a stranger"))
        })
    });
    shell.expect_unclipped("Help a stranger");
}

fn campaign_id(shell: &mut Shell) -> uuid::Uuid {
    shell.read(|root| root.app.campaigns.active_campaign().unwrap().id)
}

/// T19.2: a quick action is one press and its result has `Undo: <label>`; a press that passes a
/// mark raises a Due row; `Done` ends it; an action that asks takes a typed amount on Enter, and
/// Escape ends the amount without closing Lookup.
#[test]
fn quick_actions_notices_and_amounts() {
    let mut shell = Shell::new("trackers-race", Seed::Campaign);
    race_in_play(&mut shell);
    the_race_session(&mut shell);
    shell.press("ctrl-t");
    show_plan(&mut shell);
    shell.expect_bounds("Enter room", "the pinned trackers show");
    shell.capture("trackers__02-trackers-beside-the-plan__1200x800");

    // A quick action and its Undo.
    shell.click("Enter room");
    assert_eq!(value(&mut shell, "race_clock", None), 10);
    shell.expect_bounds("Undo: Enter room", "the result has its Undo");
    // Trackers is in Lookup's side panel, one scope: Ctrl+Z with the keyboard on the action
    // presses its result's Undo.
    shell.press("ctrl-z");
    assert_eq!(value(&mut shell, "race_clock", None), 0, "Ctrl+Z: its Undo");

    // A press that passes a mark raises its Due row (the race's Bell); Done ends it. The Due row
    // comes above the action, and the action stays under the still pointer.
    let before = shell.expect_bounds("Cistern or Sands", "the action");
    shell.click("Cistern or Sands");
    let after = shell.expect_bounds("Cistern or Sands", "the action");
    assert!(
        (after.top() - before.top()).abs() < px(1.0),
        "the action stays under the pointer: {before:?} then {after:?}"
    );
    // Toggling leaves the keyboard on the same control. The count jumps separately.
    shell.click("id:nav-trackers");
    assert!(
        !shell.trackers_open(),
        "the rail closes Trackers even with a notice due"
    );
    shell.click("id:nav-trackers");
    expect_focus(&mut shell, "Cistern or Sands");
    let toggle = shell.expect_unclipped("id:nav-trackers");
    let jump = shell.expect_unclipped("First due notice");
    assert!(
        !toggle.contains(&jump.center()),
        "the count has its own target"
    );
    let room = shell.read_window(|window, _| {
        use crate::gui::{kit::measure::width, theme};
        width(window, theme::Type::Body, "Trackers")
            + theme::XS
            + width(window, theme::Type::Small, "Ctrl+T")
    });
    assert!(
        toggle.size.width >= room,
        "the full label and shortcut need a gap beside the count: {toggle:?}, need {room:?}"
    );
    shell.click("First due notice");
    expect_focus(&mut shell, "Roll Rival Track");
    assert_eq!(shell.due_count(), 1);
    shell.expect_bounds("Done: Bell", "the Bell is due");
    shell.expect_no_target("More actions for Bell", "there is no change to dismiss");
    shell.expect_no_target("id:rail-trackers", "the rail has one tracker control");
    let shot = shell.capture_pixels("trackers__03-trackers-a-notice__1200x800");
    shell.expect_ring_color(&shot, "Roll Rival Track", crate::gui::theme::colors().focus);
    // A Due row's controls are named by its notice, not its place in the list.
    let names = crate::gui::kit::probe::names();
    assert!(
        names
            .iter()
            .any(|name| name.starts_with("id:trackers-due-") && name.ends_with("-done"))
            && !names
                .iter()
                .any(|name| name.starts_with("id:trackers-due-0-")),
        "Due ids come from the notice: {names:?}"
    );
    shell.click("Done: Bell");
    assert_eq!(shell.due_count(), 0);
    // Back at the top, the blank room the hold added is gone.
    assert_eq!(
        shell.read(|root| root.pages.trackers.hold.room.get()),
        px(0.0),
        "no blank room the view no longer needs"
    );
    let race = value(&mut shell, "race_clock", None);

    // An action that asks: its field, a typed amount and Enter. Enter is the press: a Due row
    // it raises comes above, and the action keeps its place.
    let before = shell.expect_bounds("Fight minute…", "the action asks for a number");
    shell.click("Fight minute…");
    assert!(
        shell.read_app(|app| app
            .trackers
            .takes_escape(&crate::trackers::view::AskedIn::Trackers)),
        "the field asks"
    );
    mistype_number(&mut shell);
    shell.capture("trackers__03b-check-amount__1200x800");
    shell.type_text("40");
    assert!(!shell.has_text(|s| s.contains("whole number")));
    shell.press("enter");
    assert_eq!(value(&mut shell, "race_clock", None), race + 40);
    assert_eq!(shell.due_count(), 2);
    for at in [40, 60] {
        shell.expect_bounds(
            &format!("Done: Bell at {at} · Elapsed race time"),
            "each Bell has its own name",
        );
    }
    let after = shell.expect_bounds("Fight minute…", "the action asks for a number");
    assert!(
        (after.top() - before.top()).abs() < px(1.0),
        "Enter keeps the action's place: {before:?} then {after:?}"
    );
    // Escape ends a typed amount, not Lookup.
    shell.click("Fight minute…");
    shell.type_text("5");
    shell.click("Find a tracker");
    assert_eq!(
        shell.read_app(|app| app.trackers.test_typed().map(str::to_owned)),
        Some("5".into()),
        "blur keeps a typed tracker command"
    );
    shell.click("Fight minute words");
    shell.press("escape");
    assert!(!shell.read_app(|app| {
        app.trackers
            .takes_escape(&crate::trackers::view::AskedIn::Trackers)
    }));
    assert!(shell.trackers_open(), "Lookup stays");
    assert_eq!(
        value(&mut shell, "race_clock", None),
        race + 40,
        "Escape presses nothing"
    );
    // The typed amount's Undo takes it and its Due row back, so the evening goes on.
    shell.click("Undo: Fight minute");
    assert_eq!(value(&mut shell, "race_clock", None), race);
    assert_eq!(shell.due_count(), 0);

    // A broken file just before Enter must keep the right field through Try again.
    let path = shell.read_app(|app| app.trackers.ledger_path().unwrap());
    for (command, typed) in [("Fight minute…", "17"), ("Set value: Crowd Favor", "37")] {
        let saved = fs::read(&path).unwrap();
        press_in_view(&mut shell, command);
        shell.type_text(typed);
        fs::write(&path, "unreadable ledger").unwrap();
        shell.press("enter");
        fs::write(&path, &saved).unwrap();
        shell.click("Try again");
        assert_eq!(
            shell
                .read_app(|app| app.trackers.test_typed().map(str::to_owned))
                .as_deref(),
            Some(typed),
            "retry keeps {command}"
        );
        assert_eq!(
            fs::read(&path).unwrap(),
            saved,
            "retry only reads {command}"
        );
        if typed == "17" {
            shell.press("enter");
            assert_eq!(
                value(&mut shell, "race_clock", None),
                race + 17,
                "Enter records the amount once"
            );
            shell.click("Undo: Fight minute");
        } else {
            shell.press("escape");
            assert!(
                !shell.read_app(|app| app.trackers.asking_open()),
                "Escape cancels the retained value"
            );
        }
    }
    // The DM types a value (#1103): a press on the value opens its field with the value in it,
    // selected; Enter sets the number typed, and its Undo puts the old value back. Another
    // tracker keeps its value.
    let favor = value(&mut shell, "favor", None);
    let souls = value(&mut shell, "souls", None);
    press_in_view(&mut shell, "Set value: Crowd Favor");
    mistype_number(&mut shell);
    shell.type_text("7");
    shell.press("enter");
    assert_eq!(
        value(&mut shell, "favor", None),
        7,
        "Enter sets the typed value"
    );
    assert_eq!(value(&mut shell, "souls", None), souls);
    shell.expect_bounds("Undo: Crowd Favor change", "the typed value has its Undo");
    // B, an act on another tracker: the typed value keeps its own Undo, by its line.
    press_in_view(&mut shell, "Enter room");
    assert_eq!(value(&mut shell, "race_clock", None), race + 10);
    shell.update_and_notify(|root| {
        let app = &mut root.app;
        crate::trackers::poll(&mut app.trackers, None, None, None, &app.timeline);
    });
    shell.expect_bounds(
        "1 older result",
        "the older value survives a campaign switch",
    );
    shell.click("1 older result");
    assert!(
        shell.bounds("Undo: Crowd Favor change").is_some()
            && shell.bounds("Undo: Enter room").is_some(),
        "the typed value keeps its Undo beside the newest act's"
    );
    shell.capture("trackers__02b-a-typed-value__1200x800");
    // Undo of A, after B: the old value comes back, and B's change stays.
    shell.click("Undo: Crowd Favor change");
    assert_eq!(
        value(&mut shell, "favor", None),
        favor,
        "Undo puts the old value back"
    );
    assert_eq!(
        value(&mut shell, "race_clock", None),
        race + 10,
        "the other tracker keeps B's change"
    );
    assert!(shell.bounds("Undo: Crowd Favor change").is_none());
    shell.click("Undo: Enter room");
    assert_eq!(value(&mut shell, "race_clock", None), race);

    // An older direct set must also undo its Timeline addition first.
    press_in_view(&mut shell, "Set value: Crowd Favor");
    shell.type_text("7");
    shell.press("enter");
    let before = shell.read_app(|app| app.timeline.events().len());
    shell.click("Add to Timeline");
    press_in_view(&mut shell, "Enter room");
    if shell.has_target("1 older result") {
        shell.click("1 older result");
    }
    shell.expect_unclipped("Show event");
    shell.click(crate::gui::harness::Query::under(
        "lookup-panel",
        "Undo add Crowd Favor change",
    ));
    assert_eq!(
        shell.read_app(|app| app.timeline.events().len()),
        before,
        "an older value undoes its own event first"
    );
    shell.click("Undo: Crowd Favor change");
    shell.click("Undo: Enter room");

    // The race reaches 40, the second bell rolls each rival and the wandering table, and two seals
    // are taken: three notices are due.
    press_in_view(&mut shell, "Enter room");
    press_in_view(&mut shell, "Enter room");
    assert_eq!(value(&mut shell, "race_clock", None), 40);
    for _ in 0..3 {
        press_in_view(&mut shell, "Roll Rival Track");
    }
    press_in_view(&mut shell, "Roll Wandering, 0:40 to 1:19");
    press_in_view(&mut shell, "Take seal: Old Guard");
    press_in_view(&mut shell, "Take seal: Party");
    assert_eq!(shell.due_count(), 3);
    // The result names the Party's seal, while the rail leads to the first unfinished roll.
    shell.click("Show notice");
    expect_focus(&mut shell, "Done: First seal for Party");
    shell.click("First due notice");
    expect_focus(&mut shell, "Roll Wandering, 0:40 to 1:19");
    let rival = shell
        .text_bounds(|words| words.starts_with("Convicts: "))
        .unwrap();
    let wander = shell.expect_bounds("Roll Wandering, 0:40 to 1:19", "the second roll");
    assert!(
        rival.bottom() <= wander.top(),
        "each result follows its own roll"
    );
    // The jump put the view at its top. A second visit keeps the same control.
    shell.press("ctrl-t ctrl-t");
    assert!(shell.trackers_open());
    expect_focus(&mut shell, "Roll Wandering, 0:40 to 1:19");
    assert_eq!(
        shell.read(|root| root.pages.trackers.scroll.offset().y),
        px(0.0),
        "the view opens at its top"
    );
    shell.capture("trackers__03-trackers-three-notices__1200x800");
    // A wrong press seen late: the opposite action corrects it; Undo steps back through
    // tonight's acts, newest first, and the second Undo takes the Party's seal out.
    press_in_view(&mut shell, "Lose seal: Party");
    assert_eq!(shell.due_count(), 2);
    shell.click("Undo: Lose seal");
    assert_eq!(shell.due_count(), 3);
    shell.click("Undo: Take seal");
    assert_eq!(shell.due_count(), 2);
    assert_eq!(value(&mut shell, "seals", Some("Party")), 0);

    // The day marks: the month ends every 30 days from Day 2; Day 1, then 61 days on the road. Done
    // ends Day 32, and the road's Undo takes Day 62's row away.
    let note = shell.read_app(|app| {
        app.campaigns
            .active_campaign()
            .unwrap()
            .path
            .join("Tournament.md")
    });
    let text = fs::read_to_string(&note).unwrap();
    fs::write(
        &note,
        text.replacen("> trackers:\n", &format!("{MONTH_END}> trackers:\n"), 1),
    )
    .unwrap();
    shell.update_app(|app| {
        app.lookup.refresh();
        app.lookup.files_changed = true;
    });
    let road = shell.update(|root, _, cx| {
        use crate::timeline::Kind;
        let timeline = &mut root.app.timeline;
        timeline.add(Kind::Day, None);
        let road = timeline.add(Kind::Travel, None);
        timeline.event_mut(&road).unwrap().duration = "61 days".into();
        timeline.touch();
        timeline.save();
        cx.notify();
        road
    });
    shell.settle();
    assert_eq!(shell.due_count(), 3);
    shell.click("First due notice");
    expect_focus(&mut shell, "Crowd Favor +1");
    shell.expect_unclipped("History of End of month");
    shell.click("History of End of month");
    expect_focus(&mut shell, "End of month history");
    // Fold this section before opening Seals in each reader below.
    shell.press("enter");
    assert!(!shell.read(|root| {
        root.pages
            .trackers
            .history_open
            .iter()
            .any(|(_, _, key)| key == "month_end")
    }));
    shell.press("alt-left");
    expect_focus(&mut shell, "History of End of month");
    press_in_view(&mut shell, "Done: End of month, Day 32");
    shell.update_and_notify(|root| {
        root.app.timeline.remove(&road);
        root.app.timeline.save();
    });
    assert_eq!(shell.due_count(), 2);

    // Last week's wrong press, from another session: the Keyring's seal.
    use crate::trackers::ledger::{self, Delta, Entry, Op};
    let wrong = Entry {
        session: Some(uuid::Uuid::from_u128(7)),
        ..Entry::test_change(
            "c-01de5ea1",
            "seals",
            Some("Keyring"),
            Delta::Add { add: 1 },
            Some("Take seal".into()),
        )
    };
    let ledger_path = note.with_file_name(ledger::FILE);
    ledger::commit(&ledger_path, |_| Ok(Op::Restore(vec![(None, wrong)]))).unwrap();
    shell.update_and_notify(|root| root.app.trackers.read_disk());
    assert_eq!(shell.due_count(), 3);
    // The note's reader in Lookup has each tracker's folded history under the note, drawn by
    // the shared World reader.
    // As the DM looks it up: its name typed in Lookup's search, and the found note opened.
    shell.update_and_notify(|root| root.app.lookup.back_from_trackers());
    shell.click(crate::lookup::SEARCH_NAME);
    shell.type_text("Tournament");
    // The search shows its best match, the note; Enter closes the result list.
    shell.press("enter");
    let history = crate::gui::kit::probe::unique_name(|name| name.starts_with("Seals history "))
        .unwrap_or_else(|| {
            panic!(
                "the history of Seals shows: {:?}",
                crate::gui::kit::probe::names()
            )
        });
    assert_eq!(
        history, "Seals history 2",
        "this week's seal and last week's"
    );
    assert_eq!(
        shell.page(),
        crate::Page::Sessions,
        "the plan stays beside Lookup"
    );
    shell.screen_reader();
    assert_eq!(
        shell.accessible("Button", "Seals history")["expanded"],
        false
    );
    shell.click(&history);
    assert_eq!(
        shell.accessible("Button", "Seals history")["expanded"],
        true
    );
    // The state: three notices due, and the Seals history holds the Old Guard's seal and last
    // week's wrong press on the Keyring.
    assert_eq!(shell.due_count(), 3);
    let names = crate::gui::kit::probe::names();
    for words in ["Take seal: Keyring +1", "Take seal: Old Guard +1"] {
        assert!(
            names.iter().any(|name| name.contains(words)),
            "the history shows {words:?}: {names:?}"
        );
    }
    assert!(
        shell.shows_text("This session"),
        "history marks the current session"
    );
    assert!(shell.shows_text("Missing session"));
    shell.capture("trackers__07-tracker-history-in-the-reader__1200x800");
    // Return to Trackers. The shortcut finds the rule by id, unfolds the chosen history
    // and leaves the session in place. An older press can be corrected right here.
    shell.click(&history);
    shell.press("ctrl-t");
    press_in_view(&mut shell, "History of Seals");
    assert_eq!(shell.page(), crate::Page::Sessions);
    expect_focus(&mut shell, "Seals history");
    shell.click("id:tracker-history-c-01de5ea1-more");
    shell.expect_unclipped("Delete tracker change");
    assert!(shell.shows_text("Take seal: Keyring +1"));
    shell.click("Delete tracker change");
    assert_eq!(value(&mut shell, "seals", Some("Keyring")), 0);
    assert_eq!(value(&mut shell, "seals", Some("Old Guard")), 1);
    shell.click("Undo delete Take seal: Keyring +1");
    assert_eq!(value(&mut shell, "seals", Some("Keyring")), 1);
    shell.click("id:lookup-back");
    expect_focus(&mut shell, "History of Seals");
    shell.press("enter");
    expect_focus(&mut shell, "Seals history");
    // A long history builds only the rows in or near the reader's view: the work of a frame
    // does not grow with the history.
    let long: Vec<_> = (0..600)
        .map(|at| {
            (
                None,
                Entry {
                    session: Some(uuid::Uuid::from_u128(7)),
                    ..Entry::test_change(
                        format!("c-long{at:04}"),
                        "seals",
                        Some("Keyring"),
                        Delta::Add { add: 1 },
                        Some(format!("Seal {at:04}")),
                    )
                },
            )
        })
        .collect();
    ledger::commit(&ledger_path, |_| Ok(Op::Restore(long))).unwrap();
    shell.update_and_notify(|root| root.app.trackers.read_disk());
    let built = super::history::ROWS_BUILT.with(std::cell::Cell::get);
    let view = shell.size().height;
    let pitch = crate::gui::theme::Density::Read.control();
    assert!(
        built > 0 && (built as f32) <= 3.0 * (view / pitch) + 2.0,
        "a frame built {built} of 602 rows; three views hold {}",
        3.0 * (view / pitch)
    );
    // Far down the list, the rows in view are built at their places: other rows than before.
    let window = shell.size();
    let in_view = |height| -> Vec<String> {
        crate::gui::kit::probe::names()
            .into_iter()
            .filter(|name| name.starts_with("More actions for Seal "))
            .filter(|name| shell_bounds_in_view(name, height))
            .collect()
    };
    let first = in_view(window.height);
    assert!(!first.is_empty(), "the first rows are in view");
    let starts: Vec<_> = shell
        .texts()
        .into_iter()
        .filter(|(words, _)| words.starts_with("Seal 0"))
        .map(|(_, bounds)| bounds.left())
        .collect();
    assert!(
        starts.len() > 1 && starts.iter().all(|x| *x == starts[0]),
        "the session column stays reserved: {starts:?}"
    );
    let heading = shell.expect_bounds("Seals history 602", "the heading");
    shell.scroll(
        heading.center(),
        gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-6000.0))),
        gpui::Modifiers::default(),
    );
    shell.settle();
    assert!(
        shell
            .bounds("Seals history 602")
            .is_none_or(|moved| moved.bottom() < px(0.0)),
        "the reader scrolled past the heading"
    );
    let rows = in_view(window.height);
    assert!(
        rows.len() > 10 && rows.iter().all(|name| !first.contains(name)),
        "the rows in view after a long scroll are built, and they are not the first rows: {rows:?}"
    );
    // The same history in World's reader too, at its top while Lookup's stays far down: each
    // reader builds the rows in its own view.
    let lookup_left = shell
        .bounds("Seals history 602")
        .map_or(px(0.0), |heading| heading.left());
    shell.update(|root, _, cx| root.show_page(crate::Page::World, cx));
    shell.update_and_notify(|root| {
        root.app
            .world_page
            .press_note(splat::character::stable_id("Tournament.md"))
    });
    let headings = crate::gui::kit::probe::find_all("Seals history 602");
    assert_eq!(headings.len(), 2, "both readers show the history");
    let lookup_left = headings
        .iter()
        .map(|heading| heading.left())
        .fold(lookup_left, |a, b| if b > a { b } else { a });
    let shown = |shell: &mut Shell, lookup: bool| -> Vec<String> {
        let height = shell.size().height;
        crate::gui::kit::probe::names()
            .into_iter()
            .filter(|name| name.starts_with("More actions for Seal "))
            .filter(|name| {
                crate::gui::kit::probe::find_all(name).iter().any(|row| {
                    row.top() >= px(0.0)
                        && row.bottom() <= height
                        && (row.left() >= lookup_left - px(8.0)) == lookup
                })
            })
            .collect()
    };
    assert!(
        shown(&mut shell, false).is_empty(),
        "World starts folded independently of Lookup"
    );
    assert!(!shown(&mut shell, true).is_empty(), "Lookup stays open");
    shell.click(&format!(
        "id:tracker-history-{}-seals",
        splat::character::stable_id("Tournament.md")
    ));
    let world = shown(&mut shell, false);
    let lookup = shown(&mut shell, true);
    assert!(
        world.len() > 3 && lookup.len() > 3 && world.iter().all(|name| !lookup.contains(name)),
        "each reader builds its own rows: World {world:?}, Lookup {lookup:?}"
    );
    // World's reader moves to another note: its range of this history ends, and Lookup's stays.
    let rule = splat::character::stable_id("Tournament.md");
    shell.update_and_notify(|root| {
        let other = root
            .app
            .lookup
            .index()
            .and_then(|index| {
                index
                    .items
                    .iter()
                    .find(|item| item.is_world_note() && item.entry.id != rule)
                    .map(|item| item.entry.id)
            })
            .expect("another World note");
        root.app.world_page.press_note(other);
    });
    let kept = shell.read(|root| {
        let shown = root.pages.trackers.history_shown.borrow();
        let of = |host| {
            shown
                .keys()
                .any(|(reader, note, _)| *reader == host && *note == rule)
        };
        (
            of(crate::gui::pages::world::reader::Host::World),
            of(crate::gui::pages::world::reader::Host::Lookup),
        )
    });
    assert_eq!(
        kept,
        (false, true),
        "World’s range of the history it no longer shows ends; Lookup’s stays"
    );
    assert!(
        !shown(&mut shell, true).is_empty(),
        "Lookup's rows are still built"
    );
    // Closing the history in Lookup ends only its own range.
    shell.click("Seals history 602");
    assert!(
        shell.read(|root| {
            let open = &root.pages.trackers.history_open;
            open.len() == 1
                && open.contains(&(
                    crate::gui::pages::world::reader::Host::World,
                    rule,
                    "seals".to_owned(),
                ))
        }),
        "Lookup closed and World kept its own open section"
    );
    let left = shell.read(|root| {
        root.pages
            .trackers
            .history_shown
            .borrow()
            .keys()
            .filter(|(_, note, key)| *note == rule && key == "seals")
            .count()
    });
    assert_eq!(left, 0, "a closed history keeps no visible range");
}

/// A small set of rules stays readable in one panel. Empty and invalid
/// definitions name their own note or member without hiding the other controls.
#[test]
fn tracker_panel_layout() {
    let sizes = crate::gui::harness::layout(
        "tracker-panel",
        Seed::Campaign,
        |shell| {
            race_in_play(shell);
            let path = shell.read_app(|app| {
                app.campaigns
                    .active_campaign()
                    .unwrap()
                    .path
                    .join("Tournament.md")
            });
            let note = fs::read_to_string(path).unwrap();
            let (before, rest) = note.split_once("> trackers:\n").unwrap();
            let (_, after) = rest.split_once("> ```\n").unwrap();
            let change = |members: &str| format!("{before}{members}> ```\n{after}");
            let empty = change("> trackers: {}\n");
            shell.outside_change_of("Tournament.md", empty.as_bytes(), |root| {
                !root.app.trackers.rules.empty_notes.is_empty()
            });
            shell.press("ctrl-t");
            shell.expect_unclipped("Open note");
            assert!(shell.shows_text("Tournament has no trackers or day marks."));
            let scheduled = change(
                "> day_marks:\n>   market: {name: Market, every: 30, from: 2, say: Market.}\n>   oath: {name: Oath, at: 1, say: Oath.}\n",
            );
            shell.outside_change_of("Tournament.md", scheduled.as_bytes(), |root| {
                root.app.trackers.rules.day_marks.len() == 2
            });
            shell.update_and_notify(|root| {
                root.app.timeline.add(crate::timeline::Kind::Day, None);
                root.app.timeline.save();
            });
            shell.click("Done: Oath, Day 1");
            assert!(
                shell.shows_text("Day 1 · Done"),
                "the completed day keeps its outcome"
            );
            let size = shell.size();
            shell.capture(&format!(
                "tracker-dates__done__{}x{}",
                f32::from(size.width),
                f32::from(size.height)
            ));
            if size.width == px(960.) && size.height == px(640.) {
                let road = shell.update(|root, _, cx| {
                    let timeline = &mut root.app.timeline;
                    let id = timeline.add(crate::timeline::Kind::Travel, None);
                    timeline.event_mut(&id).unwrap().duration = "61 days".into();
                    timeline.touch();
                    timeline.save();
                    cx.notify();
                    id
                });
                shell.settle();
                shell.click("id:trackers-due-market-day-32-more");
                shell.expect_unclipped("Dismiss 2 days of Market");
                shell.capture("tracker-dates__series__960x640");
                shell.press("escape");
                // The 30,001st Market cannot fit in a single ledger action.
                shell.update_and_notify(|root| {
                    let timeline = &mut root.app.timeline;
                    timeline.event_mut(&road).unwrap().duration = "900031 days".into();
                    timeline.touch();
                    timeline.save();
                });
                shell.expect_unclipped("History of Market");
                assert_eq!(
                    (
                        shell.has_text(|line| line.contains("Some notices may be missing")),
                        shell.has_text(|line| line.contains("Next on Day")),
                    ),
                    (true, false),
                    "warn about withheld days and do not forecast a later Market"
                );
                shell.update_and_notify(|root| {
                    root.app.timeline.remove(&road);
                    root.app.timeline.save();
                });
            }
            shell.click("Undo: Oath, Day 1 done");
            shell.click("Find a tracker");
            assert!(
                shell.shows_text("Next on Day 32"),
                "future day marks show their schedule"
            );
            shell.expect_unclipped("History of Market");
            assert!(shell.has_text(|words| {
                words
                    .replace('\u{200A}', "")
                    .eq_ignore_ascii_case("Coming up")
            }));
            shell.type_text("inn");
            shell.expect_no_target("History of Market", "the filter includes day marks");
            shell.press("escape");
            assert!(
                shell.trackers_open(),
                "Escape clears Find before closing Trackers"
            );
            assert_eq!(shell.read(|root| root.pages.trackers.find.clone()), "");
            shell.expect_unclipped("History of Market");
            let grouped =
                change("> trackers:\n>   seals: {name: Seals, pin: true, per: [Party, Keyring]}\n");
            shell.outside_change_of("Tournament.md", grouped.as_bytes(), |root| {
                root.app.trackers.rules.def("seals").is_some()
            });
            assert!(
                !shell
                    .has_text(|words| words.replace('\u{200A}', "").eq_ignore_ascii_case("Pinned"))
            );
            shell.type_text("key");
            assert!(shell.trackers_open());
            shell.expect_unclipped("History of Seals");
            shell.expect_unclipped("Set value: Seals · Keyring");
            shell.expect_no_target("Set value: Seals · Party", "only the matching instance");
            shell.press("escape");
            shell.expect_unclipped("Set value: Seals · Party");
            shell.type_text("party");
            shell.expect_no_target(
                "Set value: Seals · Keyring",
                "Escape kept the search focused",
            );
            shell.type_text("xyz");
            assert!(shell.shows_text(&crate::design::no_matches("trackers")));
            shell.click("Clear tracker search");
            let rules = change(
                "> trackers:\n>   food: {name: Rations, start: 4}\n>   bad: {name: Gold, start: wrong}\n>   good: {name: Water, start: 2}\n",
            );
            shell.outside_change_of("Tournament.md", rules.as_bytes(), |root| {
                root.app.trackers.rules.trackers.len() == 3
            });
            shell.expect_no_target("More trackers", "nothing is pinned");
            shell.expect_unclipped("Close Trackers panel");
            shell.expect_unclipped("History of Rations");
            let first = shell.expect_unclipped("Set value: Rations");
            let warning = shell
                .text_bounds(|words| words.contains("In Tournament, set start to a whole number"))
                .expect("inline invalid tracker");
            let last = shell.expect_unclipped("Set value: Water");
            assert!(
                shell.shows_text("Gold")
                    && first.bottom() <= warning.top()
                    && warning.bottom() <= last.top(),
                "the warning stays between its neighbours"
            );
            shell.expect_unclipped("Open note");
            assert!(!shell.has_text(|words| words.contains("untagged enum")));
            let old_query = shell.lookup_query();
            shell.click("Find a tracker");
            shell.type_text("ration");
            shell.press("ctrl-f");
            shell.type_text("water");
            shell.expect_no_target("Set value: Rations", "local find filters only the trackers");
            shell.expect_unclipped("Set value: Water");
            assert_eq!(shell.lookup_query(), old_query);
            shell.press("escape");
            shell.expect_unclipped("Set value: Rations");
        },
        |shell| {
            use crate::trackers::ledger::{self, Delta, Entry, Op};
            let panel = shell.read(|root| root.pages.trackers.scroll.bounds().size);
            let size = shell.size();
            let suffix = format!("{}x{}", f32::from(size.width), f32::from(size.height));
            // The last resupply changed two stores. Either row exposes the same deletion.
            let ledger = shell.read_app(|app| app.trackers.ledger_path().unwrap());
            let supply = |id: &str, tracker: &str| Entry {
                press: Some("u-10000001".into()),
                session: Some(uuid::Uuid::from_u128(7)),
                ..Entry::test_change(
                    id,
                    tracker,
                    None,
                    Delta::Add { add: 1 },
                    Some("Resupply".into()),
                )
            };
            ledger::commit(&ledger, |_| {
                Ok(Op::Append(vec![
                    supply("c-10000001", "food"),
                    supply("c-10000002", "good"),
                ]))
            })
            .unwrap();
            shell.update_and_notify(|root| root.app.trackers.read_disk());
            shell.click("History of Water");
            expect_focus(shell, "Water history");
            shell.expect_unclipped("id:tracker-history-c-10000002-more");
            assert!(shell.shows_text("Missing session"));
            shell.click("id:tracker-history-c-10000002-more");
            shell.expect_unclipped("Delete 2 tracker changes");
            assert!(shell.shows_text("Resupply: Rations +1, Water +1"));
            shell.capture(&format!("tracker-panel__delete__{suffix}"));
            shell.click("Delete 2 tracker changes");
            assert_eq!(value(shell, "food", None), 4);
            assert_eq!(value(shell, "good", None), 2);
            shell.click("Undo delete Resupply: Rations +1, Water +1");
            assert_eq!(value(shell, "food", None), 5);
            assert_eq!(value(shell, "good", None), 3);
            shell.press("ctrl-t");
            shell.click("Open note");
            assert!(
                !shell.trackers_open()
                    && shell.lookup_entry_name().as_deref() == Some("Tournament"),
                "Open note leaves the panel on the source rule"
            );
            let note = shell.read_app(|app| {
                app.campaigns
                    .active_campaign()
                    .unwrap()
                    .path
                    .join("Tournament.md")
            });
            let fixed = fs::read_to_string(note)
                .unwrap()
                .replace("start: wrong", "start: 5");
            shell.outside_change_of("Tournament.md", fixed.as_bytes(), |root| {
                root.app.trackers.rules.def("bad").is_some()
            });
            shell.press("ctrl-t");
            shell.expect_unclipped("Set value: Gold");
            panel
        },
    );
    assert!(sizes.minimum.height < sizes.narrow.height);
    assert!(sizes.compact.height < sizes.desktop.height);
    assert!(sizes.desktop.height < sizes.full_4k.height);
}

#[test]
fn history_work_follows_the_number_of_changes() {
    use crate::trackers::{
        history::VISITS,
        ledger::{Delta, Entry, NoticeAct, NoticeRef},
    };
    let mut shell = Shell::new("tracker-visits", Seed::Campaign);
    race_in_play(&mut shell);
    for panel in ["closed", "open"] {
        if panel == "open" {
            shell.press("ctrl-t");
        }
        let counts = [512, 1024].map(|n| {
            shell.update_app(|app| {
                let trackers = &mut app.trackers;
                trackers.ledger.changes = (0..n)
                    .flat_map(|i| {
                        let id = format!("raise-{i}");
                        [
                            Entry::test_change(
                                id.clone(),
                                "race_clock",
                                None,
                                Delta::Set { set: 20, was: None },
                                None,
                            ),
                            Entry::test_notice(
                                format!("done-{i}"),
                                NoticeRef::Value { change: id, at: 20 },
                                NoticeAct::Done,
                            ),
                            Entry::test_change(
                                format!("reset-{i}"),
                                "race_clock",
                                None,
                                Delta::Set { set: 0, was: None },
                                None,
                            ),
                        ]
                    })
                    .collect();
                VISITS.set(0);
                trackers.test_settle();
                VISITS.get()
            })
        });
        eprintln!("Tracker history {panel} visits {counts:?}");
        assert_eq!(
            counts,
            [4608, 9216],
            "indexed history visits with panel {panel}"
        );
    }
}

/// A Bell raised before play gets a physical roll in the active session.
#[test]
fn a_physical_roll_and_its_history_review() {
    use crate::trackers::ledger::{self, Delta, Entry, NoticeAct, NoticeRef, Op};
    let sizes = crate::gui::harness::layout(
        "tracker-roll",
        Seed::Campaign,
        |shell| {
            race_in_play(shell);
            the_race_session(shell);
            let path = shell.read_app(|app| app.trackers.ledger_path().unwrap());
            let bell = |id: &str| {
                Entry::test_change(
                    id,
                    "race_clock",
                    None,
                    Delta::Add { add: 20 },
                    Some("Advance".into()),
                )
            };
            ledger::commit(&path, |_| {
                Ok(Op::Append(vec![
                    bell("c-10000001"),
                    Entry::test_notice(
                        "c-10000002",
                        NoticeRef::Value {
                            change: "c-10000001".into(),
                            at: 20,
                        },
                        NoticeAct::Done,
                    ),
                    bell("c-10000003"),
                ]))
            })
            .unwrap();
            shell.update_and_notify(|root| root.app.trackers.read_disk());
            shell.press("ctrl-t");
            shell.click("Find a tracker");
            shell.type_text("floods");
            shell.expect_unclipped("Roll Rival Track");
            let field = "Enter a roll for Rival Track";
            shell.click(field);
            shell.type_text("7");
            shell.press("enter");
            assert!(
                shell.shows_text("Enter a whole number from 1 to 6."),
                "reject an impossible d6"
            );
            shell.replace_in(field, "6");
            shell.press("enter");
            assert!(
                shell.shows_text("Next Keyring · 1 of 3 rolled"),
                "advance just one rival"
            );
            shell.click("Undo: Rival Track roll");
            assert!(
                shell.shows_text("Next Old Guard · 0 of 3 rolled"),
                "Undo reopens the first rival"
            );
            shell.replace_in(field, "6");
            shell.click("Use roll");
            shell.click("Find a tracker");
            shell.press("ctrl-a");
            shell.type_text("wounds");
            shell.expect_unclipped("Roll Rival Track");
            shell.press("escape");
            shell.expect_unclipped(field);
        },
        |shell| {
            let size = shell.size();
            let suffix = format!("{}x{}", f32::from(size.width), f32::from(size.height));
            let panel = shell.read(|root| root.pages.trackers.scroll.bounds().size);
            press_in_view(shell, "History of Elapsed race time");
            let menu = "id:tracker-history-c-10000003-more";
            shell.click(menu);
            let delete = "Delete 2 tracker changes…";
            shell.expect_unclipped(delete);
            shell.capture(&format!("tracker-roll__menu__{suffix}"));
            shell.click(delete);
            assert!(shell.has_text(|s| s.contains("Session 1 · Rolled 6 on Rival Track for Old Guard: Takes a seal and wounds a rival")), "review names the session, table, actor and result");
            shell.expect_unclipped("Delete together");
            shell.capture(&format!("tracker-roll__review__{suffix}"));
            shell.click("Cancel");
            assert_eq!(
                shell.read_app(|app| app.trackers.ledger.changes.len()),
                4,
                "cancel keeps both entries"
            );
            shell.click(menu);
            shell.click(delete);
            shell.click("Delete together");
            assert_eq!(
                shell.read_app(|app| app.trackers.ledger.changes.len()),
                2,
                "delete the press and roll together"
            );
            shell.click("Undo delete Advance: Elapsed race time +20");
            assert_eq!(
                shell.read_app(|app| app
                    .trackers
                    .history_rows("race_clock")
                    .last()
                    .unwrap()
                    .words
                    .clone()),
                "Rolled 6 on Rival Track for Old Guard: Takes a seal and wounds a rival.",
                "Undo delete restores the physical roll"
            );
            panel
        },
    );
    assert!(
        sizes.compact.height < sizes.desktop.height,
        "show more of the race at desktop height"
    );
    assert!(
        sizes.desktop.height < sizes.full_4k.height,
        "show more of the race on a tall screen"
    );
}

/// A roll made after play belongs to the Bell, but not to the earlier press.
/// Keep the same confirmation in the panel, the grid and the Lookup tile.
pub(crate) fn check_later_roll(shell: &mut Shell, capture: &str) {
    shell.update_and_notify(|root| {
        let t = &mut root.app.trackers;
        let played = t.played.take();
        t.roll_notice(
            &t.state.due[0].clone(),
            "rival_track",
            &t.asker(crate::trackers::view::AskedIn::Trackers),
        );
        t.played = played;
        t.test_settle();
    });
    shell.click("Undo: Cistern or Sands and 1 related entry…");
    assert!(
        shell.has_text(|words| words.contains("on Rival Track for Old Guard")),
        "hidden dependent roll"
    );
    shell.expect_unclipped("Undo together");
    shell.capture(capture);
    shell.click("Cancel");
}

/// The panel at the smallest window, with the race in play.
#[test]
fn trackers_at_the_smallest_window() {
    let mut shell = Shell::small("trackers-small", Seed::Campaign);
    race_in_play(&mut shell);
    the_race_session(&mut shell);
    shell.press("ctrl-t");
    show_plan(&mut shell);
    // #1016: the list runs past the window and has no footer: the rule at its foot says so.
    shell.capture("trackers__02-trackers-beside-the-plan__960x640");
    shell.click("Cistern or Sands");
    assert_eq!(shell.due_count(), 1);
    shell.capture("trackers__03-trackers-a-notice__960x640");
    check_later_roll(&mut shell, "trackers__03a-review__960x640");
    let menu = shell.expect_unclipped("More result actions");
    let notice = shell.expect_unclipped("Show notice");
    assert!(
        menu.center().y >= notice.top() && menu.center().y <= notice.bottom(),
        "the result actions stay on one line"
    );
    shell.click("More result actions");
    shell.expect_unclipped("Add to Timeline");
    shell.press("escape");
    shell.click("Show notice");
    expect_focus(&mut shell, "Roll Rival Track");
    shell.press("enter");
    assert!(shell.has_text(|words| words.starts_with("Old Guard: ")));
    assert!(
        shell.has_text(|words| words.starts_with("Keyring: ")),
        "Enter rolls for the next rival"
    );
    shell.capture("trackers__04-rolled__960x640");
    // The control and its place also survive a switch well below the first notice.
    press_in_view(&mut shell, "Crowd loves it");
    expect_focus(&mut shell, "Crowd loves it");
    let y = shell.read(|root| root.pages.trackers.scroll.offset().y);
    assert!(y < px(0.0), "the list scrolled to the action");
    shell.press("ctrl-t");
    assert!(!shell.lookup_open(), "the return destination stayed closed");
    shell.press("ctrl-t");
    expect_focus(&mut shell, "Crowd loves it");
    assert_eq!(shell.read(|root| root.pages.trackers.scroll.offset().y), y);
    shell.click("Undo: Crowd loves it");
    // A typed value has its own link while another line has the newest act.
    press_in_view(&mut shell, "Set value: Seals · Party");
    shell.type_text("1");
    shell.press("enter");
    press_in_view(&mut shell, "Crowd loves it");
    shell.click("1 older result");
    shell.click("Show notice");
    expect_focus(&mut shell, "Done: First seal for Party");
    shell.press("enter");
    shell.expect_no_target("Show notice", "the typed value’s notice is done");
    assert_eq!(value(&mut shell, "favor", None), 1);

    // Two notes can use the same heading. Each button names its table, and only
    // the second roll goes away on Undo.
    let root = shell.read_app(|app| app.campaigns.active_campaign().unwrap().path);
    let tables = root.join("Undercroft Tables.md");
    let text = fs::read_to_string(&tables).unwrap();
    let (first, rest) = text.split_once("## Wandering, 0:00 to 0:39").unwrap();
    fs::write(
        root.join("East Tables.md"),
        format!("# East Tables\n\n## Encounters{rest}"),
    )
    .unwrap();
    shell.synced_change_of(
        "Undercroft Tables.md",
        first.replace("## Rival Track", "## Encounters").as_bytes(),
        |root| {
            let rules = &root.app.trackers.rules;
            rules.table_name("rival_track") == "Encounters"
                && rules.table_name("wander_early") == "Encounters"
        },
    );
    shell.press("ctrl-t");
    assert!(!shell.trackers_open());
    shell.click("First due notice");
    let rival = "Roll Encounters (1, 1d6)";
    let wander = "Roll Encounters (2, 1d8)";
    shell.expect_unclipped(rival);
    assert!(shell.shows_text("For Old Guard, Keyring, Convicts"));
    expect_focus(&mut shell, rival);
    let rival_result = shell.text_bounds(|s| s.starts_with("Old Guard: ")).unwrap();
    assert!(rival_result.bottom() <= shell.expect_bounds(wander, "other source").top());
    reveal_in_view(&mut shell, wander);
    shell.expect_unclipped(wander);
    shell.click(wander);
    assert!(shell.has_text(|s| s.starts_with("Encounters: ")));
    shell.capture("trackers__04b-two-tables__960x640");
    shell.click("Undo: Encounters roll");
    assert!(!shell.has_text(|s| s.starts_with("Encounters: ")));
    assert!(shell.has_text(|s| s.starts_with("Old Guard: ")));
}

/// At play sizes a value has the same edge with a goal, with no actions and on an indented
/// line. Tab reaches the value with no actions, and a repeated press needs no pointer move.
#[test]
fn editable_values_and_repeated_presses() {
    use crate::gui::theme::{FOCUS_WIDTH, M, MIN_TARGET, SCROLL_BAR_WIDTH};
    for (width, height) in [(960, 1080), (1200, 800), (1920, 1080)] {
        let size = format!("{width}x{height}");
        let mut shell = Shell::sized(
            &format!("trackers-values-{size}"),
            Seed::Campaign,
            width as f32,
            height as f32,
        );
        race_in_play(&mut shell);
        the_race_session(&mut shell);
        shell.press("ctrl-t");
        shell.screen_reader();
        let mut edge = None;
        shell.expect_bounds(
            "Set value: Team members left · Old Guard",
            "the other score for Old Guard",
        );
        for name in ["Elapsed race time", "Souls in the jar", "Seals · Old Guard"] {
            let label = format!("Set value: {name}");
            let button = shell
                .expect_bounds(&label, "the whole value is editable")
                .dilate(FOCUS_WIDTH);
            let history_name = name.split(" · ").next().unwrap();
            let history =
                shell.expect_bounds(&format!("History of {history_name}"), "one History column");
            let right = shell.size().width - M - SCROLL_BAR_WIDTH;
            assert!(
                (history.right() - right).abs() <= px(1.),
                "{history_name}: {history:?} must end at {right:?}"
            );
            let right = history.left() - crate::gui::theme::S;
            assert!(
                (button.right() - right).abs() <= px(1.) && button.size.height >= MIN_TARGET,
                "{label} should end at {right:?}, got {button:?}"
            );
            assert!(
                shell.accessible("Button", &label)["description"]
                    .as_str()
                    .is_some_and(|s| s.contains('0')),
                "the current number is accessible"
            );
            let digit = shell
                .unique_text(|words, bounds| words == "0" && button.contains(&bounds.center()))
                .unwrap_or_else(|| {
                    panic!("the current number of {name} is visible in {button:?} at {size}")
                })
                .1;
            assert_eq!(*edge.get_or_insert(digit.right()), digit.right(), "{label}");
        }
        shell.click("Crowd loves it");
        shell.press("tab tab tab");
        expect_focus(&mut shell, "History of Souls in the jar");
        shell.press("enter");
        expect_focus(&mut shell, "Souls in the jar history");
        assert!(
            shell.shows_text("Start: 0"),
            "one start format for every tracker"
        );
        shell.press("alt-left");
        expect_focus(&mut shell, "History of Souls in the jar");
        shell.press("shift-tab");
        let souls = "Set value: Souls in the jar";
        expect_focus(&mut shell, souls);
        let shot = shell.capture_pixels(&format!("trackers__05-value-focus__{size}"));
        shell.expect_focus_ring(&shot, souls);
        let before = shell.expect_unclipped("Take seal: Party");
        let undo = shell.expect_unclipped("Undo: Crowd loves it");
        shell.press("space");
        shell.type_text("18");
        assert_eq!(
            shell.expect_unclipped("Take seal: Party"),
            before,
            "opening a value keeps the next action in place"
        );
        assert_eq!(
            shell.expect_unclipped("Undo: Crowd loves it").size,
            undo.size,
            "editing reserves the Undo key width"
        );
        shell.capture(&format!("trackers__06-editing-value__{size}"));
        shell.press("enter");
        assert_eq!(value(&mut shell, "souls", None), 18);
        // Back aligned the requested history with the top of the panel.
        reveal_in_view(&mut shell, "History of Elapsed race time");
        repeated_presses(&mut shell, |shell| shell.click("Undo: Cistern or Sands"));
    }
}

pub(crate) fn repeated_presses(shell: &mut Shell, undo: impl Fn(&mut Shell)) {
    use crate::gui::theme::{Density, FOCUS_WIDTH, HAIRLINE_WIDTH};
    let next = shell.expect_unclipped("Collect soul");
    shell.type_in("Fight minute…", "2");
    shell.expect_unclipped("Fight minute words");
    assert_eq!(
        shell.expect_unclipped("Collect soul"),
        next,
        "typing an amount keeps the following action in place"
    );
    shell.press("escape");
    // As in expect_focus_ring, the probe lies inside the border. Compare the whole target
    // even when Ctrl+Z turns its hairline into the focus ring.
    let target = |shell: &mut Shell| {
        let inside = shell.expect_bounds("Cistern or Sands", "the quick action");
        let border = (Density::Read.control() - inside.size.height) * 0.5;
        assert!(border == HAIRLINE_WIDTH || border == FOCUS_WIDTH);
        inside.dilate(border)
    };
    let action = target(shell);
    // The third turn shows whether a second one leaves the action where the first did.
    for turn in 1..=3 {
        shell.click_at(action.center());
        assert_eq!(shell.due_count(), 1, "press {turn}");
        assert_eq!(target(shell), action, "press {turn}");
        undo(shell);
        assert_eq!(shell.due_count(), 0, "Undo {turn}");
        assert_eq!(target(shell), action, "Undo {turn}");
    }
}

/// Whether the target `name` was laid out within the window's height.
fn shell_bounds_in_view(name: &str, height: gpui::Pixels) -> bool {
    crate::gui::kit::probe::find(name)
        .is_some_and(|row| row.top() >= px(0.0) && row.bottom() <= height)
}
