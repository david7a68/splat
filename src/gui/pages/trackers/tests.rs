//! Trackers in Lookup's panel, and the histories in a rule's reader.
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use crate::fixtures::Seed;
use crate::gui::harness::{Query, Shell};
use crate::trackers::ledger::{self, Action, Delta, Entry, NoticeAct, NoticeRef, Op};
use gpui::px;
use std::fs;
use std::os::unix::fs::PermissionsExt;

const EXAMPLE: &str = include_str!("../../../../docs/design/world-examples/heralds-tournament.md");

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
pub(crate) fn write_race(campaign: &crate::persistence::Campaign) {
    let dir = &campaign.path;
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
    let catalogue = crate::content_workspace::Catalogue::load(&[], Some(campaign)).unwrap();
    let mut options = crate::encounter_settings::Options::load(campaign, &catalogue).unwrap();
    options.rules.in_play.as_mut().unwrap().push(id);
    let document = crate::content_workspace::CampaignDocument::load(campaign).unwrap();
    options.save(campaign, &document.text).unwrap();
}

/// A sync leaves a readable manifest with a name in place of the rule list.
pub(crate) fn wrong_rule_list(saved: &str) -> String {
    let wrong = saved.replacen(
        "splat_in_play:",
        "splat_in_play: Renown\nsplat_old_list:",
        1,
    );
    assert_ne!(wrong, saved);
    wrong
}

pub(crate) fn race_in_play(shell: &mut Shell) {
    shell.update_app(|app| {
        write_race(&app.campaigns.active_campaign().expect("a campaign"));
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
        let id = root.app.sessions.gv_selected().unwrap();
        assert!(root.app.sessions.play_shown(id, &root.app.timeline).is_ok());
        root.app.sessions.flush();
    });
}

/// Press `name` in the Trackers view, scrolled into view first.
pub(crate) fn press_in_view(shell: &mut Shell, name: &str) {
    let target = shell
        .bounds(name)
        .unwrap_or_else(|| panic!("no target named {name:?}"));
    shell.update_and_notify(|root| {
        use crate::gui::kit::reveal::{Align, offset_for};
        let scroll = &root.pages.trackers.hold.scroll;
        let (now, most) = (scroll.offset(), scroll.max_offset().y);
        let y = offset_for(target, scroll.bounds(), now.y, most, Align::Least);
        scroll.set_offset(gpui::point(now.x, y));
    });
    shell.click(name);
}

/// Splat puts the keyboard in a field after some actions. Ctrl+Z still takes back the action. A
/// field that the DM edited keeps the key, also when no edit is left to take back.
#[test]
fn only_an_edited_field_keeps_undo() {
    let mut shell = Shell::new("trackers-undo-from-a-field", Seed::Campaign);
    race_in_play(&mut shell);
    the_race_session(&mut shell);
    shell.press("ctrl-t");
    shell.click("Cistern or Sands");
    assert_eq!(shell.due_count(), 1);
    press_in_view(&mut shell, "Done: Bell");
    let find = "Find a tracker";
    shell.expect_focus(find);
    shell.press("ctrl-z");
    assert_eq!(shell.due_count(), 1, "Undo of Done from the empty search");
    shell.press("ctrl-shift-z");
    assert_eq!(shell.due_count(), 0);
    shell.type_in(find, "favor");
    shell.press("ctrl-z ctrl-z ctrl-z");
    shell.expect_focus(find);
    assert!(shell.read(|root| root.pages.trackers.find.is_empty()));
    let kept = (shell.due_count(), value(&mut shell, "race_clock", None));
    assert_eq!(kept, (0, 20), "the search keeps the key");
    shell.press("ctrl-t");

    let scene = "Plan a scene: words, a person or a place";
    shell.click_through(&["Events", "Add a scene", scene]);
    shell.type_text("Meet the ferryman");
    shell.press("enter");
    shell.expect_focus(scene);
    let task = "Open task: Meet the ferryman";
    shell.expect_target(task, "the scene is in the plan");
    shell.press("ctrl-z");
    shell.expect_no_target(task, "Undo from the empty scene field");

    shell.click("Timeline");
    let titles = |shell: &mut Shell| {
        shell.read_app(|app| {
            let events = app.timeline.events().iter();
            events.map(|event| event.title.clone()).collect::<Vec<_>>()
        })
    };
    for add in ["Start Day 1", "Add long rest to Timeline"] {
        let before = titles(&mut shell);
        shell.click(add);
        shell.expect_focus("Title");
        let after = titles(&mut shell);
        assert_eq!(after.len(), before.len() + 1);
        shell.press("ctrl-z");
        assert_eq!(titles(&mut shell), before, "Undo of {add} from the title");
        shell.press("ctrl-shift-z");
        assert_eq!(titles(&mut shell), after, "Redo of {add}");
    }
    let before = titles(&mut shell);
    shell.type_in("Title", "Camp");
    assert_ne!(titles(&mut shell), before);
    shell.press("ctrl-z ctrl-z ctrl-z");
    assert_eq!(titles(&mut shell), before, "the title keeps the key");
    assert!(!shell.shows_text("Nothing more to undo."));
}

/// The control stays under the pointer while a notice above it comes or goes.
fn press_in_place(shell: &mut Shell, name: &str, due: usize) {
    let at = shell.scroll_into_view(name);
    let before = shell.expect_bounds(name, "before the press").top();
    shell.click_at(at);
    assert_eq!(shell.due_count(), due);
    let after = shell.expect_bounds(name, "after the press").top();
    assert!(
        (after - before).abs() < px(1.0),
        "{name}: {before:?} then {after:?}"
    );
}

pub(crate) fn value(shell: &mut Shell, key: &str, instance: Option<&str>) -> i64 {
    shell.read_app(|app| app.trackers.state.value(&app.trackers.rules, key, instance))
}

/// The words in the open number field.
pub(crate) fn typed(shell: &mut Shell) -> Option<String> {
    shell.read_app(|app| {
        app.trackers
            .asking
            .as_ref()
            .map(|asking| asking.typed.clone())
    })
}

fn ledger_file(shell: &mut Shell) -> std::path::PathBuf {
    shell.read_app(|app| app.trackers.ledger_path().unwrap())
}

/// Try again reads the restored file without submitting the number.
fn repair_ledger(shell: &mut Shell, before: &[u8], expected: &str) {
    let ledger = ledger_file(shell);
    assert_eq!(fs::read(&ledger).unwrap(), b"unreadable ledger");
    fs::write(&ledger, before).unwrap();
    shell.click("Try again");
    assert_eq!(typed(shell).as_deref(), Some(expected));
    assert_eq!(fs::read(&ledger).unwrap(), before);
}

/// Entries that another session or a sync wrote.
pub(crate) fn write_ledger(shell: &mut Shell, entries: Vec<Entry>) {
    ledger::commit(&ledger_file(shell), None, |_| Ok(Op::Append(entries))).unwrap();
    shell.update_and_notify(|root| root.app.trackers.read_disk());
}

pub(crate) fn change(id: &str, tracker: &str, line: Option<&str>, add: i32, label: &str) -> Entry {
    Entry {
        session: Some(uuid::Uuid::from_u128(7)),
        ..Entry::test_change(id, tracker, line, Delta::Add { add }, Some(label.into()))
    }
}

/// Go to the next campaign days by a Travel event.
fn travel(shell: &mut Shell, days: &str) -> String {
    use crate::timeline::Kind;
    let days = format!("{days} days");
    let road = shell.update(|root, _, cx| {
        let timeline = &mut root.app.timeline;
        let road = timeline.add(Kind::Travel, None);
        timeline.event_mut(&road).unwrap().duration = days;
        timeline.touch();
        timeline.save();
        cx.notify();
        road
    });
    shell.settle();
    road
}

fn run_settings(shell: &mut Shell) {
    shell.update(|root, _, cx| root.show_page(crate::Page::Campaign, cx));
    shell.update_app(|app| app.set_campaign_tab(crate::CampaignTab::RunSettings));
}

/// The empty states: no campaign, no house rule note, and none in play.
#[test]
fn the_first_house_rule() {
    use crate::trackers::view::{MAKE_HOUSE_RULE, RULES_ROUTE};
    let mut empty = Shell::new("trackers-no-campaign", Seed::Empty);
    empty.press("ctrl-t");
    empty.expect_focus("id:trackers-campaign");
    empty.click("Library");
    empty.expect_words("Create a campaign to use its trackers.");
    empty.click("id:trackers-campaign");
    assert_eq!(empty.page(), crate::Page::Encounters);
    empty.expect_bounds("Campaign name", "Trackers reaches the add form");

    let mut shell = Shell::new("trackers-empty", Seed::Campaign);
    crate::gui::pages::encounters::tests::ready(&mut shell);
    shell.click("id:nav-trackers");
    shell.expect_bounds("Trackers (open)", "the rail shows Trackers");
    shell.click("id:nav-lookup");
    assert!(shell.lookup_open() && !shell.trackers_open());
    shell.press("ctrl-t");
    shell.expect_focus("New tracker");
    shell.capture("trackers__00-no-house-rules__1200x800");
    let mut campaign = shell.campaign();
    let root = campaign.path.with_file_name("Moved campaign");
    let manifest = fs::read(campaign.path.join("Campaign.md")).unwrap();
    shell.press("enter");
    shell.type_text("Suspicion");
    shell.replace_in("Start", "2?");
    shell.type_in("Button 1", "Watch");
    shell.type_in("Goal", "6");
    shell.type_in("Remind me at", "1");
    shell.type_in("Message", "Send a guard");
    shell.press("escape");
    shell.update_and_notify(|view| {
        view.checkpoint_for_close();
        fs::rename(&campaign.path, &root).unwrap();
        campaign.path = root.clone();
        view.app.campaigns.remove_from_splat(campaign.id);
        view.app.campaigns.open_for_test(&campaign);
    });
    assert_eq!(
        shell.read_app(|app| app.tracker_forms.drafts.len()),
        1,
        "one draft after a folder move"
    );
    shell = shell.reopen("trackers-empty");
    shell.open_draft("Suspicion · Trackers");
    shell.press("ctrl-s");
    shell.expect_words("Enter a whole number for Start.");
    shell.replace_in("Start", "2");
    shell.capture_step("tracker-form__resume");
    shell.press("ctrl-s");
    assert!(shell.read_app(|app| app.trackers.in_play()));
    let note = root.join("House rules.md");
    let words = fs::read_to_string(&note).unwrap();
    assert!(
        [
            "name: Suspicion",
            "start: 2",
            "label: Watch",
            "goal: 6",
            "at: 1",
            "say: Send a guard"
        ]
        .iter()
        .all(|w| words.contains(w)),
        "{words}"
    );
    shell.expect_focus("More actions for Suspicion");
    shell.capture("trackers__00b-made-a-house-rule__1200x800");
    let hint = shell.expect_text("More actions for Suspicion".into());
    let value = shell.expect_unclipped("Set value: Suspicion");
    for label in ["2", "/ 6"] {
        let words = shell.expect_text(Query::under("trackers-scroll", label));
        assert!(
            value.contains(&words.center()),
            "{words:?} outside {value:?}"
        );
        assert!(
            !hint.intersects(&words),
            "{hint:?} covers {label} at {words:?}"
        );
    }
    shell.click("Undo new tracker");
    assert!(!root.join("House rules.md").exists());
    assert_eq!(fs::read(root.join("Campaign.md")).unwrap(), manifest);

    // Rules and runs still offers the example. Switched off, the note is there to turn on.
    run_settings(&mut shell);
    let make = format!("id:run-make-rule-{}", shell.campaign().id);
    shell.click(&make);
    shell.expect_bounds("Good deed", "Trackers shows the example tracker");
    shell.expect_focus("Edit rule");
    assert_eq!(shell.page(), crate::Page::Campaign);
    shell.expect_bounds(
        "Undo add house rule note",
        "the result is beside the setting",
    );
    shell.click_through(&["House rules", "Save run settings"]);
    assert!(!shell.read_app(|app| app.trackers.in_play()));
    shell.update(|root, _, cx| root.show_page(crate::Page::Sessions, cx));
    if !shell.trackers_open() {
        shell.press("ctrl-t");
    }
    shell.expect_no_target(MAKE_HOUSE_RULE, "there is a note to turn on");
    shell.click(RULES_ROUTE);
    assert_eq!(shell.page(), crate::Page::Campaign);
    shell.click("House rules");
    let pending = "“House rules” is switched on but not saved.";
    shell.expect_contains(pending);
    assert!(!shell.read_app(|app| app.trackers.in_play()));
    shell.capture("trackers__pending-rule__1200x800");
    shell.click_through(&[RULES_ROUTE, "Save run settings"]);
    shell.expect_unclipped("Good deed");
    shell.click("House rules");
    shell.expect_contains("“House rules” is switched off but not saved.");
    shell.expect_unclipped("Good deed");
    shell.click("House rules");
    // A duplicated switch stops only the change to the list. Name the actual file.
    let manifest = root.join("Campaign.md");
    let winter = root.join("Winter.md");
    let original = fs::read_to_string(&note).unwrap();
    let id = splat::content::Entry::parse("House rules.md", &original)
        .unwrap()
        .id;
    let saved = fs::read_to_string(&manifest).unwrap();
    let row = format!("- id: {id}");
    let duplicate = saved.replacen(&row, &format!("{row}\n{row}"), 1);
    assert_ne!(saved, duplicate);
    fs::rename(&manifest, &winter).unwrap();
    fs::write(&winter, &duplicate).unwrap();
    shell = shell.reopen("trackers-empty");
    run_settings(&mut shell);
    shell.wait_until("the house rule", |root| {
        root.app.encounters.house_rule_notes() == Some(1)
    });
    shell.settle();
    shell.click_through(&["House rules", "Save run settings"]);
    shell.expect_contains("Winter.md");
    shell.expect_contains("twice");
    assert!(!shell.has_text(|words| words.contains("Campaign.md")));
    shell.capture("trackers__duplicate-rule__1200x800");
    assert!(shell.read_app(|app| app.encounters.settings_unsaved()));
    assert_eq!(fs::read_to_string(&winter).unwrap(), duplicate);
    assert!(!manifest.exists());
    fs::write(&winter, &saved).unwrap();
    shell.focus_window_again();
    shell.click("Save run settings");
    assert!(!shell.read_app(|app| app.encounters.settings_unsaved()));
    assert!(!shell.read_app(|app| app.trackers.in_play()));
    assert!(!fs::read_to_string(&winter).unwrap().contains(&row));
    assert_eq!(fs::read_to_string(&note).unwrap(), original);
    assert!(!manifest.exists());
    // A damaged reference cannot settle a pending switch to off.
    fs::write(&winter, &saved).unwrap();
    shell.focus_window_again();
    shell.click("House rules");
    assert!(shell.read_app(|app| app.encounters.settings_unsaved()));
    let wrong = saved.replacen(&row, "- id: Renown", 1);
    assert_ne!(wrong, saved);
    fs::write(&winter, &wrong).unwrap();
    shell.focus_window_again();
    shell.press("ctrl-s");
    shell.expect_contains("splat_in_play");
    shell.expect_contains("Winter.md");
    shell.expect_contains("Fix the house rule list before saving");
    shell.expect_unclipped("Save run settings");
    shell.capture("trackers__unread-rule-switch__1200x800");
    assert!(shell.read_app(|app| app.encounters.settings_unsaved()));
    assert_eq!(fs::read_to_string(&winter).unwrap(), wrong);
    shell.click_through(&["Discard", "Undo discard of Run settings"]);
    assert!(shell.read_app(|app| app.encounters.settings_unsaved()));
    fs::write(&winter, &saved).unwrap();
    shell.focus_window_again();
    shell.click("Save run settings");
    assert!(!shell.read_app(|app| app.encounters.settings_unsaved()));
    assert!(!fs::read_to_string(&winter).unwrap().contains(&row));
    assert_eq!(fs::read_to_string(&note).unwrap(), original);
}

#[test]
fn undo_the_first_tracker_in_a_copy_leaves_the_original_campaign_alone() {
    let mut shell = Shell::new("trackers-copy", Seed::Campaign);
    crate::gui::pages::encounters::tests::ready(&mut shell);
    shell.press("ctrl-t");
    shell.click("New tracker");
    shell.type_text("Suspicion");
    shell.click("Save tracker");
    let mut copy = shell.campaign();
    let original = copy.path.clone();
    copy.path = original.with_file_name("Copied campaign");
    fs::create_dir(&copy.path).unwrap();
    let files = ["Campaign.md", "House rules.md"];
    let before = files.map(|name| fs::read(original.join(name)).unwrap());
    for name in files {
        fs::copy(original.join(name), copy.path.join(name)).unwrap();
    }
    shell.update_and_notify(|view| {
        view.app.campaigns.remove_from_splat(copy.id);
        view.app.campaigns.open_for_test(&copy);
        view.app.read_files_again();
    });
    if !shell.trackers_open() {
        shell.press("ctrl-t");
    }
    // The copy has no run folder. The page says so in the place of the result, which closes.
    shell.expect_unclipped("Edit run folder");
    shell.expect_no_target("Undo new tracker", "a message came under it");
    shell.click_through(&["Recent actions", "Undo new tracker"]);
    assert_eq!(shell.campaign().path, copy.path);
    for (name, bytes) in files.into_iter().zip(before) {
        assert_eq!(
            fs::read(original.join(name)).unwrap(),
            bytes,
            "Undo in a copy changed the original {name}"
        );
    }
    let rule = fs::read_to_string(copy.path.join("House rules.md")).unwrap();
    assert!(!rule.contains("Suspicion") && rule.contains("trackers:"));
}

/// One Undo too many takes the tracker too. Redo gives it back and then its counts: for the first
/// tracker, with the note that Splat made, and for one more in that note.
#[test]
fn redo_brings_a_tracker_back_with_its_counts() {
    let mut shell = Shell::new("trackers-redo", Seed::Campaign);
    crate::gui::pages::encounters::tests::ready(&mut shell);
    shell.press("ctrl-t");
    let folder = shell.campaign().path;
    let files = ["Campaign.md", "House rules.md"].map(|name| folder.join(name));
    let read = || files.each_ref().map(|file| fs::read(file).ok());
    let count = |shell: &mut Shell, name: &str| {
        shell.read_app(|app| {
            let (rules, state) = (&app.trackers.rules, &app.trackers.state);
            let named = rules.trackers.iter().find(|one| {
                let def = one.def.as_ref();
                def.is_ok_and(|def| def.name == name)
            });
            named.map(|one| state.value(rules, &one.key, None))
        })
    };
    let start = read();
    for name in ["Tide", "Moon"] {
        let before = read();
        shell.click("New tracker");
        shell.type_text(name);
        shell.type_in("Button 1", &format!("{name} rises"));
        shell.click("Save tracker");
        let made = read();
        let press = format!("{name} rises");
        shell.click_through(&[&press, &press]);
        assert_eq!(count(&mut shell, name), Some(2));
        shell.press("ctrl-z ctrl-z ctrl-z");
        assert_eq!(read(), before, "{name} is gone");
        assert_eq!(count(&mut shell, name), None);
        shell.press("ctrl-shift-z");
        assert_eq!(read(), made, "{name} is back");
        assert_eq!(count(&mut shell, name), Some(0));
        shell.press("ctrl-shift-z ctrl-shift-z");
        assert_eq!(count(&mut shell, name), Some(2), "with its counts");
    }
    // The second tracker goes and the first one keeps its count. Then the first one goes too, with
    // the note that Splat made for it.
    shell.press("ctrl-z ctrl-z ctrl-z");
    let both = ["Tide", "Moon"].map(|name| count(&mut shell, name));
    assert_eq!(both, [Some(2), None]);
    shell.press("ctrl-z ctrl-z ctrl-z");
    assert_eq!(read(), start);
}

#[test]
fn undo_names_the_discarded_tracker() {
    let mut shell = Shell::new("tracker-draft-names", Seed::Campaign);
    crate::gui::pages::encounters::tests::ready(&mut shell);
    shell.press("ctrl-t");
    for name in ["Tide", "Moon"] {
        shell.click("New tracker");
        shell.type_text(name);
        shell.click("Discard draft");
        shell.expect_words(&format!("Discarded the draft of “{name}”."));
    }
    shell.click("id:older-results");
    shell.expect_unclipped("Undo discard of Moon");
    shell.click("Undo discard of Tide");
    shell.expect_unclipped("Draft · Tide");
    shell.expect_no_target("Draft · Moon", "only Tide was restored");

    // A blank rename and a new, unnamed tracker are different drafts.
    shell.click_through(&["Draft · Tide", "Save tracker"]);
    shell.choose_menu("More actions for Tide", "Edit tracker…");
    shell.press("ctrl-a delete escape");
    shell.click("New tracker");
    shell.replace_in("Start", "7");
    shell.press("escape");
    shell.expect_unclipped("Draft · Tide");
    shell.expect_unclipped("Draft · New tracker");
    shell.open_draft("Tide · Trackers");
    shell.expect_words("Edit tracker · Tide");
    shell.click("Discard draft");
    shell.expect_no_target("Draft · Tide", "the rename was discarded");
    shell.expect_unclipped("Draft · New tracker");
    shell.click("Undo discard of Tide");
    shell.expect_unclipped("Draft · New tracker");
    shell.click("Draft · Tide");
    shell.expect_words("Edit tracker · Tide");
    shell.click("Save tracker");
    shell.expect_words("Give the tracker a name.");
}

#[test]
fn change_a_tracker() {
    for (name, undo) in [
        ("Suspicion", "Undo new tracker"),
        ("Alarm", "Undo edit tracker"),
    ] {
        let mut shell = Shell::new("tracker-undo-draft", Seed::Campaign);
        crate::gui::pages::encounters::tests::ready(&mut shell);
        shell.press("ctrl-t");
        shell.click("New tracker");
        shell.type_text("Suspicion");
        shell.press("enter");
        if name == "Alarm" {
            shell.choose_menu("More actions for Suspicion", "Edit tracker…");
            shell.type_text(name);
            shell.press("enter");
        }
        let note = shell.campaign().path.join("House rules.md");
        let original = fs::read_to_string(&note).unwrap();
        shell.choose_menu(&format!("More actions for {name}"), "Edit tracker…");
        shell.type_text("Patrols");
        shell.press("escape");
        shell.click(undo);
        shell.expect_contains("Finish or discard the tracker draft first.");
        shell.expect_unclipped("Open note");
        assert_eq!(fs::read_to_string(&note).unwrap(), original);
        fs::remove_file(&note).unwrap();
        shell.reload_index(None);
        shell.click(undo);
        let offers = |app: &crate::Splat| {
            let mut acts = app.tracker_forms.acts.newest_first();
            acts.any(|act| !act.offers.is_empty())
        };
        assert!(!shell.read_app(offers), "the note went away outside");
        shell.expect_contains("A house rule note in play is not found");
        shell.expect_no_target("Open note", "there is no note to open");
        shell.expect_unclipped(crate::trackers::view::RULES_ROUTE);
        fs::write(&note, &original).unwrap();
        shell.reload_index(None);
        shell.click("Draft · Patrols");
        shell.click("Discard draft");
        if name == "Suspicion" {
            shell.click_through(&[undo, "Undo discard of Patrols"]);
            shell.expect_contains("The house rules changed.");
            shell.expect_no_target("Draft · Patrols", "the tracker no longer exists");
            shell.expect_no_target("Open note", "the note no longer exists");
        } else {
            shell.choose_menu("More actions for Alarm", "Edit tracker…");
            shell.type_text("Watch");
            shell.press("escape");
            shell.click("Undo discard of Patrols");
            shell.expect_contains("There is a newer draft.");
            shell.expect_unclipped("Draft · Watch");
            shell.expect_no_target("Draft · Patrols", "keep the newer draft");
        }
    }
    let mut shell = Shell::new("tracker-changes", Seed::Campaign);
    crate::gui::pages::encounters::tests::ready(&mut shell);
    shell.press("ctrl-t");
    shell.click("New tracker");
    shell.type_text("Suspicion");
    shell.type_in("Remind me at", "1");
    shell.type_in("Message", "Send a guard");
    shell.click("Save tracker");
    shell.expect_focus("More actions for Suspicion");
    shell.click("+1");
    let view = shell.read(|root| root.pages.trackers.hold.scroll.bounds());
    let up = gpui::ScrollDelta::Pixels(gpui::point(px(0.0), view.size.height));
    shell.scroll(view.center(), up, gpui::Modifiers::default());
    shell.expect_unclipped("Done: Send a guard");
    let note = shell.campaign().path.join("House rules.md");
    let read = || fs::read_to_string(&note).unwrap();
    let original = read()
        .replace("path=splat_members -->", "path=splat_members/trackers -->")
        .replace("> trackers:\n", "");
    let commented = original.replace("start: 0", "start: 0 # Keep the count");
    fs::write(&note, &commented).unwrap();
    shell.choose_menu("More actions for Suspicion", "Edit tracker…");
    shell.expect_contains("House rules.md has comments");
    shell.click("id:tracker-open-note");
    assert_eq!(shell.lookup_entry_name().as_deref(), Some("House rules"));
    shell.press("ctrl-t");
    shell.choose_menu("More actions for Suspicion", "Delete tracker");
    shell.expect_contains("House rules.md has comments");
    shell.expect_unclipped("Open note");
    shell.click("New tracker");
    shell.expect_contains("House rules.md has comments");
    shell.type_text("Rations");
    let blocked = |shell: &mut Shell| shell.read_app(|app| app.tracker_forms.blocked().is_some());
    assert!(blocked(&mut shell), "Save tracker says why it waits");
    shell.press("enter");
    shell.expect_contains("House rules.md has comments");
    assert_eq!(read(), commented);
    fs::write(&note, &original).unwrap();
    shell.reload_index(None);
    assert!(!blocked(&mut shell), "the comment is gone");
    shell.click("Save tracker");
    assert!(read().contains("name: Rations"), "{}", read());
    shell.click("Undo new tracker");
    assert_eq!(read(), original);
    shell.choose_menu("More actions for Suspicion", "Edit tracker…");
    shell.type_text("Alarm");
    // A sync can damage the campaign list while the tracker draft is open.
    let campaign = shell.campaign().path.join("Campaign.md");
    let saved = fs::read_to_string(&campaign).unwrap();
    let wrong = wrong_rule_list(&saved);
    fs::write(&campaign, &wrong).unwrap();
    shell.press("enter");
    shell.expect_contains("splat_in_play");
    shell.expect_contains("Campaign.md");
    assert_eq!(read(), original);
    assert_eq!(fs::read_to_string(&campaign).unwrap(), wrong);
    fs::write(&campaign, &saved).unwrap();
    shell.press("enter");
    assert_eq!(
        read(),
        original.replace("Suspicion", "Alarm"),
        "rename alone"
    );
    shell.click("New tracker");
    shell.type_text("Rations");
    shell.type_in("Remind me at", "1");
    shell.press("enter");
    shell.click_through(&["Recent actions", "Undo edit tracker"]);
    let both = read();
    assert!(
        both.contains("name: Rations")
            && both.contains("name: Suspicion")
            && !both.contains("Alarm"),
        "{both}"
    );
    shell.choose_menu("More actions for Rations", "Delete tracker");
    assert_eq!(read(), original, "remove only Rations");
    shell.expect_focus("More actions for Suspicion");
    shell.click("Undo delete tracker");
    assert_eq!(read(), both, "restore Rations");
    shell.choose_menu("More actions for Rations", "Edit tracker…");
    shell.type_text("Meals");
    shell.replace_in("Remind me at", "3");
    shell.press("enter");
    let edited = read();
    assert!(
        edited.contains("Meals reached 3.") && edited.contains("Send a guard"),
        "reminders after a rename"
    );
    shell.choose_menu("More actions for Suspicion", "Edit tracker…");
    shell.type_text("Patrols");
    let outside = edited.replace("Suspicion", "Guards");
    fs::write(&note, &outside).unwrap();
    shell.press("enter");
    assert!(
        shell.has_text(|s| s.contains("changed")) && read() == outside,
        "outside edit wins"
    );
    shell.press("escape");
    shell.click("Draft · Patrols");
    shell.press("ctrl-c");
    assert_eq!(
        shell.clipboard_text().as_deref(),
        Some("Patrols"),
        "recover a refused edit"
    );
    shell.press("escape");
    // Another rule in play can use the same key. It has its own draft and Undo.
    let id = shell.read_app(|app| app.trackers.rules.trackers[0].note.to_string());
    let other = crate::character::stable_id("Other.md").to_string();
    let dir = shell.campaign().path;
    let copy = outside.replace(&id, &other).replace("Guards", "Wards");
    fs::write(dir.join("Other.md"), &copy).unwrap();
    let manifest = dir.join("Campaign.md");
    fs::write(
        &manifest,
        fs::read_to_string(&manifest).unwrap().replace(&id, &other),
    )
    .unwrap();
    shell.update_app(|app| app.read_files_again());
    shell.choose_menu("More actions for Wards", "Edit tracker…");
    shell.type_text("Wardens");
    shell.press("enter");
    assert!(
        fs::read_to_string(dir.join("Other.md"))
            .unwrap()
            .contains("name: Wardens")
            && read() == outside,
        "the second rule owns its edit"
    );
    shell.click("Undo edit tracker");
    assert_eq!(
        fs::read_to_string(dir.join("Other.md")).unwrap(),
        copy,
        "the second rule owns its Undo"
    );
    // The new note is read after the DM went on to another number.
    let wards = crate::trackers::view::TrackerLine {
        tracker: shell.read_app(|app| app.trackers.rules.trackers[0].key.clone()),
        line: None,
    };
    shell.click("New tracker");
    shell.type_text("Tide");
    shell.update_then_press(|_, _, _| {}, "enter");
    shell.update_and_notify(|root| root.app.trackers.ask_value(wards, 0, &super::HERE));
    shell.expect_bounds("More actions for Tide", "the note is read");
    shell.expect_focus("Set value: Wards");
    shell.press("escape");
    shell.click("Undo new tracker");
    // A flow mapping is readable. When it cannot take a new row, use the next rule.
    let (head, body) = original.split_once(">   tracker_").unwrap();
    let end = &body[body.find("> ```").unwrap()..];
    let flow = format!("{head}> {{favor: {{name: Favor}}}}\n{end}");
    fs::write(&note, &flow).unwrap();
    let live = fs::read_to_string(&manifest).unwrap();
    fs::write(
        &manifest,
        live.replace(&other, &format!("{id}\n- id: {other}")),
    )
    .unwrap();
    shell.update_app(|app| app.read_files_again());
    shell.expect_bounds("More actions for Favor", "the first rule is in play");
    shell.click("New tracker");
    shell.type_text("Torches");
    shell.press("enter");
    assert_eq!(read(), flow);
    assert!(
        fs::read_to_string(dir.join("Other.md"))
            .unwrap()
            .contains("name: Torches")
    );
    shell.click("Undo new tracker");
    assert_eq!(fs::read_to_string(dir.join("Other.md")).unwrap(), copy);
    // A reminder without words of its own says one time what the value reached.
    shell.click("New tracker");
    shell.type_text("Hunger");
    shell.type_in("Remind me at", "2");
    shell.press("enter");
    for (typed, words) in [
        ("2", "Hunger reached 2."),
        (
            "1",
            "Hunger changed to 1. Hunger reached 2 is no longer due.",
        ),
        ("5", "Hunger changed to 5. Hunger reached 2."),
    ] {
        shell.click("Set value: Hunger");
        shell.type_text(typed);
        shell.press("enter");
        let said = shell.read_app(|app| {
            let act = app.trackers.acts.newest_first().next();
            act.map(|act| act.words.clone())
        });
        assert_eq!(said.as_deref(), Some(words));
    }
    // The name can have a period, and the tracker can have a line for each name.
    let signs = |shell: &mut Shell| {
        shell.read_app(|app| {
            let rows = app.trackers.due_rows.iter();
            rows.map(|row| row.is_due()).collect::<Vec<_>>()
        })
    };
    shell.click("New tracker");
    shell.type_text("Dr. Vale");
    shell.type_in("Remind me at", "2");
    shell.press("enter");
    shell.click("Set value: Dr. Vale");
    shell.type_text("2");
    shell.press("enter");
    let due = [
        "Send a guard is due",
        "Hunger reached 2",
        "Dr. Vale reached 2",
    ];
    assert_eq!(signs(&mut shell), due);
    let made = fs::read_to_string(dir.join("Other.md")).unwrap();
    let name = made.lines().find(|line| line.ends_with("name: Hunger"));
    let name = name.unwrap();
    let per = name.replace("name: Hunger", "per: [Harpers]");
    let lines = made.replace(name, &format!("{name}\n{per}"));
    fs::write(dir.join("Other.md"), lines).unwrap();
    shell.update_app(|app| app.read_files_again());
    shell.click("Set value: Hunger · Harpers");
    shell.type_text("2");
    shell.press("enter");
    assert!(signs(&mut shell).contains(&"Hunger for Harpers reached 2".to_owned()));
    // Trackers over Lookup: the search fields stand in one place, and one button leads back.
    shell.press("ctrl-t ctrl-k");
    shell.type_text("wolf");
    let lookup = shell.expect_bounds("Search everything", "the search of Lookup");
    shell.press("ctrl-t");
    let trackers = shell.expect_bounds("Find a tracker", "the search of Trackers");
    assert_eq!(trackers.top(), lookup.top());
    shell.expect_no_target("Back", "`Lookup` leads there");
    shell.capture("tracker-changes__over-lookup__1200x800");
    shell.screen_reader();
    for tracker in ["Wards", "Meals", "Dr. Vale"] {
        for change in ["+1", "−1"] {
            shell.accessible("Button", &format!("{tracker} · {change}"));
        }
    }
    shell.click("id:trackers-lookup");
    shell.expect_focus("Search everything");

    // The rule stays in play while sync puts a second campaign around it.
    let old = dir.join("Old");
    fs::create_dir(&old).unwrap();
    let rules = old.join("Rules.md");
    fs::rename(dir.join("Other.md"), &rules).unwrap();
    let before = fs::read(&rules).unwrap();
    shell.reload_index(None);
    shell.press("ctrl-t");
    shell.type_in("Find a tracker", "Wards");
    let owner = old.join("Game.md");
    let game = crate::library::note_text("Other", "campaign", Some("other"));
    fs::write(&owner, &game).unwrap();
    shell.choose_menu("More actions for Wards", "Delete tracker");
    assert!(
        fs::read(&rules).unwrap() == before,
        "Delete changed another campaign’s rule"
    );
    shell.expect_contains("Old/Rules.md belongs to another campaign");
    shell.capture("tracker-changes__other-campaign__1200x800");
    fs::remove_file(&owner).unwrap();
    shell.choose_menu("More actions for Wards", "Delete tracker");
    let deleted = fs::read(&rules).unwrap();
    assert!(deleted != before);
    fs::write(&owner, game).unwrap();
    shell.click("Undo delete tracker");
    assert!(
        fs::read(&rules).unwrap() == deleted,
        "Undo changed another campaign’s rule"
    );
    shell.expect_contains("Old/Rules.md belongs to another campaign");
    fs::remove_file(owner).unwrap();
    shell.click("Undo delete tracker");
    assert_eq!(fs::read(&rules).unwrap(), before);
}

#[test]
fn undo_names_the_team_that_took_the_seal() {
    let mut shell = Shell::new("tracker-team-undo", Seed::Campaign);
    race_in_play(&mut shell);
    shell.screen_reader();
    shell.press("ctrl-t");
    let teams = ["Old Guard", "Keyring"];
    for team in teams {
        press_in_view(&mut shell, &format!("Take seal: {team}"));
    }
    let counts = |shell: &mut Shell| teams.map(|team| value(shell, "seals", Some(team)));
    assert_eq!(counts(&mut shell), [1, 1]);
    shell.click("id:older-results");
    for team in teams {
        let undo = format!("Undo: Take seal: {team}");
        shell.accessible("Button", &undo);
        let button = shell.expect_unclipped(&undo);
        shell.hint_at(button.center(), &undo);
    }
    shell.click("Undo: Take seal: Old Guard");
    assert_eq!(counts(&mut shell), [0, 1]);
    shell.expect_unclipped("Undo: Take seal: Keyring");
}

/// Each tracker press has its own Undo.
#[test]
fn quick_actions_amounts_and_values() {
    let mut shell = Shell::new("trackers-race", Seed::Campaign);
    race_in_play(&mut shell);
    the_race_session(&mut shell);
    shell.press("ctrl-t");
    shell.click("Events");
    shell.capture("trackers__02-trackers-beside-the-plan__1200x800");
    // The page shows the start of play. The key names it, and one press does not end play.
    shell.press("ctrl-z");
    shell.expect_contains("started. Press again to undo.");
    shell.expect_words("In play");
    let enter = shell.expect_unclipped("Enter room");
    shell.hint_at(enter.center(), "Elapsed race time +10");
    shell.click("Enter room");
    assert_eq!(value(&mut shell, "race_clock", None), 10);
    // The amount is of the session, so the start of its play stays.
    shell.click_through(&["Recent actions", "Undo start of play"]);
    shell.expect_contains("Something was written in this session since play started.");
    shell.expect_words("In play");
    // The result of the amount goes above the reason, and above the buttons of the note there.
    let result = shell.expect_unclipped("Window results");
    for tool in ["Markdown", "id:session-outline-button"] {
        let tool = shell.expect_unclipped(tool);
        assert!(result.bottom() <= tool.top(), "{result:?} over {tool:?}");
    }
    // The find field of the note stands above those buttons.
    shell.click("Note text");
    shell.press("ctrl-f");
    let find = shell.expect_unclipped("Find");
    let result = shell.expect_unclipped("Window results");
    assert!(result.bottom() <= find.top(), "{result:?} over {find:?}");
    // Escape closes the field, and the next one leaves the note.
    shell.press("escape escape");
    shell.press("escape ctrl-t");
    shell.expect_focus("Enter room");
    shell.press("ctrl-t");
    assert!(!shell.trackers_open());
    shell.press("ctrl-t");
    shell.expect_focus("Enter room");
    shell.click("Enter room");
    shell.press("ctrl-z ctrl-z");
    assert_eq!(
        value(&mut shell, "race_clock", None),
        0,
        "both tracker presses"
    );
    // The start of play is the oldest act of the page.
    // The DM took both amounts back, so the start can go too. The key names it first.
    shell.press("ctrl-z");
    shell.expect_contains("started. Press again to undo.");
    shell.expect_words("In play");
    shell.press("ctrl-z");
    shell.expect_words("Planned");
    shell.press("ctrl-z");
    shell.expect_words("Nothing more to undo.");
    shell.expect_focus("Enter room");
    // Redo restores each press in turn, including the result that a later press hid.
    let file = ledger_file(&mut shell);
    for expected in [10, 20] {
        shell.press("ctrl-shift-z");
        assert_eq!(
            value(&mut shell, "race_clock", None),
            expected,
            "Redo Enter room"
        );
        shell.click("Recent actions");
        shell.expect_unclipped("Undo: Enter room");
    }
    shell.click("Enter room");
    let three = fs::read(&file).unwrap();
    for expected in [20, 10, 0] {
        shell.press("ctrl-z");
        assert_eq!(value(&mut shell, "race_clock", None), expected);
    }
    shell.expect_no_target("Show notice", "Undo took the Bell away");
    shell.expect_no_target("Add to Timeline", "no press remains");
    for expected in [10, 20, 30] {
        shell.press("ctrl-shift-z");
        assert_eq!(value(&mut shell, "race_clock", None), expected);
        shell.click("Recent actions");
        assert_eq!(shell.bounds("Show notice").is_some(), expected == 20);
        shell.expect_unclipped("Add to Timeline");
    }
    assert_eq!(fs::read(&file).unwrap(), three);
    shell.press("ctrl-z ctrl-z ctrl-z");
    // A sync gives the actions another order. Ctrl+T comes back to the action, not to its place.
    shell.press("ctrl-t");
    let words = fs::read_to_string(shell.campaign().path.join("Tournament.md")).unwrap();
    let [first, second] = [("Enter room", 10), ("Cistern or Sands", 20)]
        .map(|(label, add)| format!(">     - label: {label}\n>       add: {add}\n"));
    let swapped = words.replace(&format!("{first}{second}"), &format!("{second}{first}"));
    assert_ne!(words, swapped);
    let rules = |root: &crate::gui::SplatRoot| format!("{:?}", root.app.trackers.rules.trackers);
    let before = shell.read_app(|app| format!("{:?}", app.trackers.rules.trackers));
    let read = move |root: &crate::gui::SplatRoot| rules(root) != before;
    shell.outside_change_of("Tournament.md", swapped.as_bytes(), read);
    shell.press("ctrl-t");
    shell.expect_focus("Enter room");

    let field = "Set value: Crowd Favor";
    // A press on a result does not leave the field, so no new result comes under the pointer.
    press_in_view(&mut shell, "Enter room");
    press_in_view(&mut shell, field);
    shell.type_text("7");
    let undo = "Undo: Enter room";
    let at = shell.expect_unclipped(undo).center();
    shell.mouse(
        crate::gui::harness::MouseInput::Down,
        at,
        Default::default(),
    );
    assert_eq!(value(&mut shell, "favor", None), 0);
    assert_eq!(shell.expect_unclipped(undo).center(), at);
    shell.release(at);
    assert_eq!(value(&mut shell, "race_clock", None), 0);
    assert_eq!(value(&mut shell, "favor", None), 0);
    assert_eq!(typed(&mut shell).as_deref(), Some("7"));
    shell.press("tab");
    assert_eq!(value(&mut shell, "favor", None), 7);
    shell.click("Undo: Crowd Favor change");
    press_in_view(&mut shell, field);
    shell.type_text("7");
    shell.click("Crowd loves it");
    assert_eq!(value(&mut shell, "favor", None), 8);
    shell.press("ctrl-z");
    assert_eq!(value(&mut shell, "favor", None), 7);
    shell.press("ctrl-z");
    assert_eq!(value(&mut shell, "favor", None), 0);

    press_in_view(&mut shell, field);
    shell.type_text("-1");
    shell.press("tab");
    shell.click("Crowd loves it");
    assert_eq!(value(&mut shell, "favor", None), 1);
    assert_eq!(typed(&mut shell).as_deref(), Some("-1"));
    let reason = "Nothing was recorded for Crowd Favor. Crowd Favor cannot go below 0.";
    shell.expect_text(Query::under("trackers-scroll", reason));
    shell.capture("trackers__refused-value__1200x800");
    shell.replace_in(field, "3");
    assert!(!shell.shows_text(reason));
    shell.press("escape");
    shell.click("Undo: Crowd loves it");
    // An open field that the DM did not edit follows an Undo, and the next number takes its place.
    shell.click("Crowd loves it");
    shell.click("Crowd loves it");
    press_in_view(&mut shell, field);
    shell.click("Undo: Crowd loves it");
    assert_eq!(typed(&mut shell).as_deref(), Some("1"));
    shell.type_text("5");
    shell.press("enter");
    assert_eq!(value(&mut shell, "favor", None), 5);
    shell.press("ctrl-z ctrl-z");
    assert_eq!(value(&mut shell, "favor", None), 0);

    let ledger = ledger_file(&mut shell);
    let before = fs::read(&ledger).unwrap();
    // Even when the properties are valid, check the words in the body.
    let legacy = b"---\ntrackers_version: 1\n---\nRen\xe9e\n";
    fs::write(&ledger, legacy).unwrap();
    shell.update_and_notify(|root| root.app.trackers.read_disk());
    shell.expect_contains("save it as UTF-8");
    shell.expect_unclipped("Try again");
    shell.expect_unclipped("Show file");
    shell.capture_step("trackers__unreadable-body");
    assert_eq!(fs::read(&ledger).unwrap(), legacy);
    fs::write(&ledger, &before).unwrap();
    shell.click("Try again");
    // An action that asks: a typo keeps the field, Escape closes it, Enter applies it.
    shell.click("Fight minute…");
    shell.type_text("1O");
    shell.press("enter");
    assert_eq!(fs::read(&ledger).unwrap(), before);
    assert!(shell.has_text(|words| words.contains("whole number")));
    shell.capture("trackers__03b-check-amount__1200x800");
    shell.press("escape");
    assert_eq!(typed(&mut shell), None);
    assert!(shell.trackers_open(), "Escape ends the amount, not Lookup");
    shell.type_in("Fight minute…", "40");
    shell.click("Find a tracker");
    assert_eq!(
        typed(&mut shell).as_deref(),
        Some("40"),
        "a typed amount stays"
    );
    shell.type_in("Find a tracker", "favor");
    assert_eq!(typed(&mut shell), None, "a search can hide the field");
    shell.click("Clear tracker search");
    shell.click("Fight minute…");
    shell.type_text("40");
    // A ledger that cannot be read keeps the typed words through Try again.
    fs::write(&ledger, "unreadable ledger").unwrap();
    shell.press("enter");
    fs::write(&ledger, &before).unwrap();
    shell.click("Try again");
    assert_eq!(typed(&mut shell).as_deref(), Some("40"));
    shell.press("enter");
    assert_eq!(value(&mut shell, "race_clock", None), 40);
    for at in [20, 40] {
        let name = format!("Done: Bell at {at} · Elapsed race time");
        shell.expect_bounds(&name, "each Bell has its own name");
    }
    press_in_view(&mut shell, "Done: Bell at 20 · Elapsed race time");
    assert_eq!(shell.due_count(), 1);
    shell.expect_focus("Roll Rival Track");
    shell.press("ctrl-z");
    assert_eq!(shell.due_count(), 2);
    shell.click_through(&["Recent actions", "Undo: Fight minute"]);
    assert_eq!(
        (value(&mut shell, "race_clock", None), shell.due_count()),
        (0, 0)
    );

    // A typed value (A), an unrelated act (B), then Undo of A.
    press_in_view(&mut shell, "Set value: Crowd Favor");
    shell.type_text("7");
    shell.press("enter");
    shell.expect_focus("Set value: Crowd Favor");
    press_in_view(&mut shell, "Enter room");
    shell.click("1 older result");
    shell.capture("trackers__02b-a-typed-value__1200x800");
    shell.click("Undo: Crowd Favor change");
    assert_eq!(value(&mut shell, "favor", None), 0);
    assert_eq!(value(&mut shell, "race_clock", None), 10, "B stays");
    // The same ID with new words stays on disk. The old Undo can work again after a repair.
    let edited = fs::read_to_string(&ledger)
        .unwrap()
        .replace("Enter room", "Walk");
    fs::write(&ledger, &edited).unwrap();
    shell.click("Undo: Enter room");
    shell.expect_contains("Undo would remove an edited entry. Check Elapsed race time history.");
    shell.expect_unclipped("Undo: Enter room");
    shell.capture_step("trackers__edited-press");
    assert_eq!(fs::read_to_string(&ledger).unwrap(), edited);
    // A sync took the act away: Undo refuses and says why.
    fs::write(&ledger, &before).unwrap();
    shell.click("Undo: Enter room");
    assert!(shell.has_text(|words| words.contains("Trackers.md changed.")));
    shell.settle();
    shell.expect_contains("Trackers.md changed. An entry is missing.");
    shell.expect_contains("Earlier result (Undo failed) · Elapsed race time changed to 10.");
    assert!(!shell.has_text(|words| words.contains("Check the new values, then press again.")));
    shell.expect_no_target("Undo: Enter room", "the entry is gone");
    shell.capture_step("trackers__missing-press");
    assert_eq!(fs::read(&ledger).unwrap(), before);

    // The Timeline event is a second act, with its own Undo.
    let count = shell.event_count();
    press_in_view(&mut shell, "Crowd loves it");
    assert!(!shell.has_text(|words| words.contains("An entry is missing.")));
    shell.click("Add to Timeline");
    assert_eq!(shell.event_count(), count + 1);
    let event = |shell: &mut Shell| {
        shell.read_app(|app| {
            app.timeline
                .events()
                .iter()
                .find(|event| event.title == "Crowd loves it")
                .cloned()
                .unwrap()
        })
    };
    let added = event(&mut shell);
    shell.expect_focus(Query::under("window-results", "Show event"));
    let undo_add = || "Undo add Crowd loves it";
    shell.expect_no_target("Add to Timeline", "the event is there");
    shell.click_through(&["Recent actions", "Undo: Crowd loves it"]);
    assert_eq!(
        (shell.event_count(), value(&mut shell, "favor", None)),
        (count + 1, 0)
    );
    shell.expect_contains("stays on the Timeline.");
    assert_eq!(event(&mut shell), added);
    shell.capture("trackers__undo-keeps-event__1200x800");
    shell.press("ctrl-shift-z");
    assert_eq!(
        (shell.event_count(), value(&mut shell, "favor", None)),
        (count + 1, 1)
    );
    shell.expect_no_target("Add to Timeline", "Redo must not offer a second event");
    assert_eq!(event(&mut shell), added);
    // The Timeline page takes the event away, brings it back, and takes it away again.
    for there in [false, true, false] {
        shell.update_and_notify(|root| {
            let book = &mut root.app.timeline;
            let mut events = book.events().iter();
            let event = events.find(|event| event.title == "Crowd loves it");
            if let Some(event) = event.map(|event| event.id.clone()) {
                book.remove(&event, &[]);
            } else {
                let act = book.acts.newest_first().next().unwrap().id;
                book.undo(act);
            }
        });
        if !there {
            shell.click("Recent actions");
        }
        let offered = shell.bounds("Add to Timeline").is_some();
        assert_eq!(offered, !there);
    }
    shell.click("Add to Timeline");
    // The Timeline's file changed: the Undo keeps its line and says why.
    shell.update_app(|app| app.timeline.save());
    let timeline = shell.read_app(|app| app.timeline.path().unwrap().to_owned());
    let saved = fs::read(&timeline).unwrap();
    fs::write(&timeline, "---\nbroken: [\n---\n").unwrap();
    shell.click(undo_add());
    assert!(shell.has_text(
        |words| words.contains("Added “Crowd loves it” to the Timeline.")
            && words.contains("Timeline.md")
    ));
    shell.expect_contains("Earlier result (Undo failed) · Added “Crowd loves it” to the Timeline.");
    // The refusal takes room in each place that has the event: the plan and the trackers.
    let refused = || Query::under("lookup-panel", undo_add());
    shell.capture("trackers__08-undo-add-refused__1200x800");
    fs::write(&timeline, &saved).unwrap();
    let folder = timeline.parent().unwrap();
    fs::set_permissions(folder, fs::Permissions::from_mode(0o555)).unwrap();
    shell.click(refused());
    assert!(shell.has_text(|words| words.contains("The timeline was not saved. ")));
    assert_eq!(
        shell.event_count(),
        count + 1,
        "the refused event stays for retry"
    );
    assert_eq!(fs::read(&timeline).unwrap(), saved);
    fs::set_permissions(folder, fs::Permissions::from_mode(0o755)).unwrap();
    shell.click(refused());
    let left = fs::read_to_string(&timeline).unwrap();
    assert!(!left.contains("Crowd loves it") && shell.event_count() == count);
    shell.click("Recent actions");
    shell.expect_bounds("Add to Timeline", "the act can be added again");
    assert_eq!(value(&mut shell, "favor", None), 1);

    // Leaving an edited value records it once. A closed panel still has global Undo.
    let unchanged = fs::read(&ledger).unwrap();
    press_in_view(&mut shell, field);
    shell.type_text("2");
    shell.focus_window_again();
    assert_eq!(fs::read(&ledger).unwrap(), unchanged);
    shell.type_text("5");
    assert_eq!(typed(&mut shell).as_deref(), Some("25"));
    shell.press("escape");
    assert_eq!(fs::read(&ledger).unwrap(), unchanged);

    for leave in ["tab", "click", "another", "ctrl-t", "close", "ctrl-k"] {
        press_in_view(&mut shell, field);
        shell.type_text("7");
        match leave {
            "click" => shell.click("Find a tracker"),
            "another" => press_in_view(&mut shell, "Set value: Elapsed race time"),
            "close" => shell.click("Close Trackers panel"),
            _ => shell.press(leave),
        }
        assert_eq!(value(&mut shell, "favor", None), 7, "{leave}");
        if leave == "another" {
            assert_eq!(typed(&mut shell).as_deref(), Some("0"));
            shell.press("escape");
        }
        assert_eq!(typed(&mut shell), None);
        if shell.trackers_open() {
            shell.click("Undo: Crowd Favor change");
        } else {
            if leave == "ctrl-k" {
                shell.press("escape");
            }
            if leave == "ctrl-t" {
                use crate::gui::pages::sessions::tests::note_words;
                let note = note_words(&mut shell);
                shell.type_text("The gate");
                assert_ne!(note_words(&mut shell), note);
                shell.press("ctrl-z");
                assert_eq!(note_words(&mut shell), note);
                assert_eq!(value(&mut shell, "favor", None), 7);
            }
            shell.click("id:nav-Timeline");
            let seven = fs::read(&ledger).unwrap();
            shell.press("ctrl-z");
            shell.expect_contains("Trackers · Crowd Favor changed to 7. Press again to undo.");
            assert_eq!(fs::read(&ledger).unwrap(), seven);
            assert_eq!(value(&mut shell, "favor", None), 7, "{leave}");
            shell.press("ctrl-z");
            assert_eq!(value(&mut shell, "favor", None), 1, "{leave}");
            if leave == "ctrl-k" {
                // On the starter grid Lookup is visible, but Crowd Favor is not.
                let one = fs::read(&ledger).unwrap();
                shell.click("DM screen");
                shell.press("alt-1");
                assert!(!shell.trackers_open());
                shell.press("ctrl-shift-z");
                assert_eq!(
                    fs::read(&ledger).unwrap(),
                    one,
                    "name the hidden Redo first"
                );
                shell.expect_contains("Trackers · Crowd Favor changed to 7. Press again to redo.");
                shell.press("ctrl-shift-z");
                assert_eq!(fs::read(&ledger).unwrap(), seven);
                shell.press("ctrl-t ctrl-t alt-1");
                assert!(!shell.trackers_open());
                if shell.has_target("Undo: Crowd Favor change") {
                    shell.click(Query::under("current-result", "Dismiss this message"));
                }
                shell.expect_no_target("Undo: Crowd Favor change", "its result is hidden");
                shell.press("ctrl-z");
                assert_eq!(
                    fs::read(&ledger).unwrap(),
                    seven,
                    "name the hidden Undo first"
                );
                shell.expect_contains("Trackers · Crowd Favor changed to 7. Press again to undo.");
                shell.press("ctrl-z");
                assert_eq!(fs::read(&ledger).unwrap(), one);
                shell.click("id:nav-Timeline");
            }
            shell.press("ctrl-t");
        }
        assert_eq!(value(&mut shell, "favor", None), 1, "{leave}");
    }
    let before = fs::read(&ledger).unwrap();
    press_in_view(&mut shell, field);
    shell.press("tab");
    assert_eq!(typed(&mut shell), None);
    press_in_view(&mut shell, field);
    shell.type_text("7x");
    shell.press("tab");
    shell.expect_contains("Type a whole number");
    assert_eq!(typed(&mut shell).as_deref(), Some("7x"));
    fs::write(&ledger, "unreadable ledger").unwrap();
    shell.update_and_notify(|root| root.app.trackers.read_disk());
    shell.expect_no_target(field, "the file hides the invalid field");
    shell.expect_text(Query::under(
        "trackers-scroll",
        "“7x” is not valid for Crowd Favor. Closing Trackers will not save it. Fix the file and choose Try again.",
    ));
    shell.expect_text(Query::under(
        "trackers-scroll",
        "When the field returns, type a whole number.",
    ));
    shell.capture_step("trackers__hidden-invalid");
    repair_ledger(&mut shell, &before, "7x");
    press_in_view(&mut shell, field);
    shell.press("escape");
    assert_eq!(typed(&mut shell), None);
    press_in_view(&mut shell, field);
    shell.type_text("8");
    shell.press("escape");
    assert_eq!(fs::read(&ledger).unwrap(), before);

    // When the field goes away, the unwritten number and its reason stay together.
    for (number, leave, reason) in [
        ("-1", "field", "Crowd Favor cannot go below 0."),
        ("2x", "search", "Type a whole number."),
        ("-2", "close", "Crowd Favor cannot go below 0."),
    ] {
        press_in_view(&mut shell, field);
        shell.type_text(number);
        match leave {
            "field" => {
                press_in_view(&mut shell, "Set value: Elapsed race time");
                assert_eq!(typed(&mut shell).as_deref(), Some("0"));
                shell.press("escape");
            }
            "search" => shell.type_in("Find a tracker", "time"),
            _ => shell.press("ctrl-t ctrl-t"),
        }
        let words = if number == "2x" {
            format!("“{number}” was not set for Crowd Favor. {reason}")
        } else {
            format!("You entered “{number}”. Nothing was recorded for Crowd Favor. {reason}")
        };
        shell.expect_contains(&words);
        assert_eq!(fs::read(&ledger).unwrap(), before);
        if leave == "search" {
            shell.capture_step("trackers__unwritten-value");
            shell.click("Clear tracker search");
        }
    }

    // Tab reaches the field before the next check. Only Enter retries the write.
    let why = "Nothing was recorded for Crowd Favor. Trackers.md cannot be read: Trackers.md has no properties block at its top.";
    let count = |bytes: &[u8]| ledger::parse_bytes(Some(bytes)).unwrap().changes.len();
    for retry in [false, true] {
        press_in_view(&mut shell, field);
        shell.type_text("9");
        fs::write(&ledger, "unreadable ledger").unwrap();
        shell.press("tab");
        shell.settle();
        shell.expect_no_target(field, "the unreadable ledger hides the field");
        shell.expect_text(Query::under("trackers-scroll", why));
        if !retry {
            shell.capture_step("trackers__refused-before-check");
        }
        shell.expect_text(Query::under(
            "trackers-scroll",
            "“9” was not saved for Crowd Favor. Closing Trackers will not retry. Fix the file and choose Try again. Then press Enter in the field.",
        ));
        repair_ledger(&mut shell, &before, "9");
        shell.expect_text(Query::under(
            "trackers-scroll",
            "Trackers.md is readable again. Press Enter to retry.",
        ));
        shell.expect_text(Query::under("trackers-scroll", "Earlier error"));
        if retry {
            press_in_view(&mut shell, field);
            shell.expect_text(Query::under("trackers-scroll", why));
            shell.expect_focus(field);
            shell.capture_step("trackers__retry-restored");
            shell.press("enter");
            assert_eq!(count(&fs::read(&ledger).unwrap()), count(&before) + 1);
            assert_eq!(value(&mut shell, "favor", None), 9);
            shell.click("Undo: Crowd Favor change");
        } else {
            shell.press("ctrl-t");
            assert_eq!(fs::read(&ledger).unwrap(), before);
            shell.press("ctrl-t");
        }
        assert_eq!(value(&mut shell, "favor", None), 1);
    }

    // The check runs on Tab's frame, or has already hidden the field when Tab arrives.
    // In both cases closing makes the first attempt.
    for check_first in [false, true] {
        let before = fs::read(&ledger).unwrap();
        press_in_view(&mut shell, field);
        shell.type_text("9");
        fs::write(&ledger, "unreadable ledger").unwrap();
        shell.advance_clock(std::time::Duration::from_secs(1));
        if check_first {
            shell.settle();
            shell.expect_no_target(field, "the check hid the field before Tab");
        }
        shell.press("tab");
        shell.expect_no_target(field, "the file is unreadable");
        shell.expect_text(Query::under(
            "trackers-scroll",
            "“9” is pending for Crowd Favor. Splat will try to save it when you close Trackers.",
        ));
        assert!(!shell.shows_text(why));
        repair_ledger(&mut shell, &before, "9");
        shell.press("ctrl-t");
        assert_eq!(count(&fs::read(&ledger).unwrap()), count(&before) + 1);
        shell.press("ctrl-t");
        assert_eq!(value(&mut shell, "favor", None), 9);
        shell.click("Undo: Crowd Favor change");
        assert_eq!(value(&mut shell, "favor", None), 1);
    }

    // The button can disappear between drawing it and checking the rule on a press.
    let note = shell.campaign().path.join("Tournament.md");
    let saved = fs::read_to_string(&note).unwrap();
    let gone = saved.replace(&second, "");
    let before = fs::read(&ledger).unwrap();
    fs::write(&note, &gone).unwrap();
    press_in_view(&mut shell, "Cistern or Sands");
    shell.settle();
    shell.expect_no_target("Cistern or Sands", "the note no longer has that action");
    shell.expect_words("Nothing was recorded for Cistern or Sands. The house rule note changed. Check it. Try again if the action is still available.");
    shell.capture_step("trackers__quick-removed");
    assert_eq!(fs::read_to_string(&note).unwrap(), gone);
    fs::write(&note, &saved).unwrap();
    shell.focus_window_again();
    shell.expect_target("Cistern or Sands", "the action is back");
    assert_eq!(fs::read(&ledger).unwrap(), before);

    // The rule changes before close, or before a Tab that leaves a refused value open.
    let goal = saved.replace("goal: 120", "goal: 121");
    press_in_view(&mut shell, field);
    shell.type_text("+06");
    fs::write(&note, &goal).unwrap();
    shell.press("ctrl-t ctrl-t");
    shell.settle();
    shell.expect_words("You entered “+06”. Nothing was recorded for Crowd Favor. The house rule note changed. Check it. Enter the value again.");
    assert_eq!(typed(&mut shell), None);
    assert_eq!(fs::read(&ledger).unwrap(), before);
    shell.capture_step("trackers__rule-on-close");
    press_in_view(&mut shell, field);
    shell.type_text("+07");
    fs::write(&note, &saved).unwrap();
    shell.press("tab");
    shell.settle();
    shell.expect_words("Nothing was recorded for Crowd Favor. The house rule note changed. Check it. If the field still shows your number, press Enter to try again.");
    assert_eq!(typed(&mut shell).as_deref(), Some("+07"));
    shell.capture_step("trackers__rule-value-open");
    let hint = shell.expect_text("History of Crowd Favor".into());
    let collect = shell.expect_unclipped("Collect soul");
    assert!(!hint.intersects(&collect), "{hint:?} over {collect:?}");
    shell.press("ctrl-t ctrl-t");
    shell.settle();
    shell.expect_words("You entered “+07”. Nothing was recorded for Crowd Favor. The house rule note changed. Check it. Enter the value again.");
    assert_eq!(typed(&mut shell), None);
    assert_eq!(fs::read(&ledger).unwrap(), before);
    shell.capture_step("trackers__rule-value-closed");

    // A button can stay while its old amount field closes. Try Enter first, then a rule refresh first.
    press_in_view(&mut shell, "Fight minute…");
    shell.type_text("+03");
    let minus = saved.replace("add: ask", "add: -ask");
    fs::write(&note, &minus).unwrap();
    shell.press("enter");
    shell.settle();
    shell.expect_words("You entered “+03”. Nothing was recorded for Fight minute. The house rule note changed. Check it. The action has a new effect. Choose it again to enter an amount.");
    assert_eq!(typed(&mut shell), None);
    shell.expect_unclipped("Fight minute…");
    shell.capture_step("trackers__rule-new-effect");
    assert_eq!(fs::read(&ledger).unwrap(), before);
    shell.click("Fight minute…");
    assert_eq!(typed(&mut shell).as_deref(), Some(""));
    shell.type_text("4x");
    fs::write(&note, &saved).unwrap();
    shell.focus_window_again();
    shell.settle();
    shell.expect_words("“4x” was not used for Fight minute. The house rule note changed. Check it. The action has a new effect. Choose it again to enter a whole number.");
    assert_eq!(typed(&mut shell), None);
    shell.capture_step("trackers__rule-new-effect-invalid");
    shell.click("Fight minute…");
    shell.type_text("+05");
    let fixed = saved.replace("add: ask", "add: 1");
    fs::write(&note, &fixed).unwrap();
    shell.focus_window_again();
    shell.settle();
    shell.expect_words("“+05” was not used for Fight minute. The house rule note changed. Check it. The action has a new effect. It no longer asks for an amount.");
    shell.expect_unclipped("Fight minute");
    assert_eq!(typed(&mut shell), None);
    shell.capture_step("trackers__rule-fixed-effect");
    assert_eq!(fs::read_to_string(&note).unwrap(), fixed);
    assert_eq!(fs::read(&ledger).unwrap(), before);
    fs::write(&note, &saved).unwrap();
    shell.focus_window_again();

    // Losing the definition ends the edit. Reading the ledger cannot help.
    let wrong_list =
        "Winter.md: “splat_in_play” must be a list of house rules. Give each rule a valid “id”.";
    for (file, reason, focus_first) in [
        (
            "Tournament.md",
            "The house rule note changed. Check it.",
            false,
        ),
        (
            "Campaign.md",
            "Campaign.md cannot be read: Splat cannot read the properties: did not find expected node content at line 2 column 1, while parsing a flow node.",
            false,
        ),
        ("Winter.md", wrong_list, false),
        ("Winter.md", wrong_list, true),
    ] {
        let path = shell.campaign().path.join(file);
        if file == "Winter.md" && !focus_first {
            fs::rename(shell.campaign().path.join("Campaign.md"), &path).unwrap();
            shell.focus_window_again();
        }
        let original = fs::read_to_string(&path).unwrap();
        let before = fs::read(&ledger).unwrap();
        press_in_view(&mut shell, field);
        shell.type_text(if focus_first { "+08" } else { "+09" });
        let broken = if file == "Winter.md" {
            wrong_rule_list(&original)
        } else {
            "---\nname: [\n---\n".to_owned()
        };
        fs::write(&path, &broken).unwrap();
        let start = if focus_first {
            shell.focus_window_again();
            "“+08” was not set for Crowd Favor."
        } else {
            "You entered “+09”. Nothing was recorded for Crowd Favor."
        };
        shell.press("tab");
        shell.settle();
        let lost = format!("{start} {reason} When the tracker returns, enter the value again.");
        shell.expect_words(&lost);
        shell.expect_unclipped(Query::under("lookup-panel", "Dismiss this message"));
        shell.expect_no_target(field, "the tracker is no longer defined");
        shell.expect_no_target("Try again", "this button reads only Trackers.md");
        if file == "Tournament.md" {
            shell.expect_words("Tournament.md cannot be read: Splat cannot read the properties: did not find expected node content at line 2 column 1, while parsing a flow node.");
            shell.expect_unclipped("Open note");
            shell.capture_step("trackers__rule-unreadable");
        } else {
            shell.expect_text(Query::under("trackers-scroll", &format!(
                "{reason} Splat shows no tracker and records nothing until you fix the campaign file. It reads the notes again when its window gets focus."
            )));
            if file == "Winter.md" {
                assert!(!shell.has_text(|words| words.contains("Winter.md cannot be read")));
                shell.capture_step(if focus_first {
                    "trackers__rule-list-refreshed"
                } else {
                    "trackers__invalid-rule-list"
                });
            } else {
                shell.capture_step("trackers__campaign-unreadable");
            }
        }
        assert_eq!(fs::read(&path).unwrap(), broken.as_bytes());
        assert_eq!(fs::read(&ledger).unwrap(), before);
        fs::write(&path, &original).unwrap();
        shell.focus_window_again();
        shell.expect_target(field, "the rule is back");
        shell.expect_words(&lost);
        assert_eq!(typed(&mut shell), None);
        assert_eq!(value(&mut shell, "favor", None), 1);
        assert_eq!(fs::read(&ledger).unwrap(), before);
    }

    // A press belongs to Trackers even when Undo meets the rule change on Timeline.
    press_in_view(&mut shell, "Crowd loves it");
    let pressed = fs::read(&ledger).unwrap();
    shell.press("ctrl-t");
    shell.click("id:nav-Timeline");
    fs::write(&note, &goal).unwrap();
    shell.press("ctrl-z");
    shell.expect_words("Trackers · Crowd Favor changed to 2. Press again to undo.");
    shell.press("ctrl-z");
    shell.settle();
    shell.expect_words(
        "Trackers · The house rule note changed. Check it. Use the Undo button to try again.",
    );
    shell.expect_no_target("Undo: Crowd loves it", "the panel is closed");
    assert_eq!(fs::read(&ledger).unwrap(), pressed);
    shell.capture_step("trackers__hidden-press-undo");
    shell.press("ctrl-t");
    shell.expect_unclipped("Undo: Crowd loves it");
    shell.click("Undo: Crowd loves it");
    assert_eq!(fs::read(&ledger).unwrap(), before);
}

/// Two active rules trade the same valid definitions without sharing an edit.
#[test]
fn a_tracker_moves_between_two_house_rule_notes() {
    let mut shell = Shell::new("tracker-rule-owner", Seed::Campaign);
    race_in_play(&mut shell);
    let dir = shell.campaign().path;
    let note = dir.join("Tournament.md");
    let original = fs::read_to_string(&note).unwrap();
    let first = crate::character::stable_id("Tournament.md");
    let other = crate::character::stable_id("Other.md");
    let second = dir.join("Other.md");
    let extra = crate::encounter_settings::house_rule_note_text(other, "Other");
    fs::write(&second, &extra).unwrap();
    let manifest = dir.join("Campaign.md");
    let live = fs::read_to_string(&manifest).unwrap();
    fs::write(
        &manifest,
        live.replace(&first.to_string(), &format!("{first}\n- id: {other}")),
    )
    .unwrap();
    shell.focus_window_again();
    shell.press("ctrl-t");
    press_in_view(&mut shell, "Good deed");
    let ledger = ledger_file(&mut shell);
    let before = fs::read(&ledger).unwrap();
    let start = original.find(">   race_clock:").unwrap();
    let end = original.find(">   souls:").unwrap();
    let moved = &original[start..end];
    let split = original.replace(moved, "");
    let together = extra.replace(">   renown:", &format!("{moved}>   renown:"));

    // Enter sees the move first. Only a fresh amount can reach the new rule.
    press_in_view(&mut shell, "Fight minute…");
    shell.type_text("+03");
    fs::write(&note, &split).unwrap();
    fs::write(&second, &together).unwrap();
    shell.press("enter");
    shell.settle();
    shell.expect_words("You entered “+03”. Nothing was recorded for Fight minute. The house rule note changed. Check it. Choose the action in Trackers and enter the amount again.");
    assert_eq!(typed(&mut shell), None);
    assert_eq!(fs::read(&ledger).unwrap(), before);
    shell.expect_unclipped("Fight minute…");
    shell.capture_step("trackers__moved-amount");
    let hint = shell.expect_text("Fight minute… · Elapsed race time +amount".into());
    let favor = shell.expect_text(Query::under("trackers-scroll", "Crowd Favor"));
    assert!(!hint.intersects(&favor), "{hint:?} over {favor:?}");
    shell.type_in("Fight minute…", "3");
    shell.press("enter");
    assert_eq!(value(&mut shell, "race_clock", None), 3);

    // A refresh sees the move back first. The same value button is already usable.
    let field = "Set value: Crowd Favor";
    let recorded = fs::read(&ledger).unwrap();
    press_in_view(&mut shell, field);
    shell.type_text("+04");
    fs::write(&note, &original).unwrap();
    fs::write(&second, &extra).unwrap();
    shell.focus_window_again();
    shell.settle();
    shell.expect_words("“+04” was not set for Crowd Favor. The house rule note changed. Check it. Enter the value again.");
    assert_eq!(typed(&mut shell), None);
    assert_eq!(fs::read(&ledger).unwrap(), recorded);
    shell.expect_unclipped(field);
    shell.capture_step("trackers__moved-value");
    shell.click(field);
    shell.type_text("4");
    shell.press("enter");
    assert_eq!(value(&mut shell, "favor", None), 4);
    shell.click("Undo: Crowd Favor change");
    assert_eq!(fs::read(&ledger).unwrap(), recorded);

    press_in_view(&mut shell, "Fight minute…");
    shell.type_text("4x");
    fs::write(&note, &split).unwrap();
    fs::write(&second, &together).unwrap();
    shell.focus_window_again();
    shell.settle();
    shell.expect_words("“4x” was not used for Fight minute. The house rule note changed. Check it. Choose the action in Trackers and type a whole number.");
    assert_eq!(typed(&mut shell), None);
    shell.expect_unclipped("Fight minute…");
    shell.capture_step("trackers__moved-amount-invalid");
    assert_eq!(fs::read(&ledger).unwrap(), recorded);

    // A move can also replace the effect. Never offer a field the button no longer has.
    shell.type_in("Fight minute…", "5");
    fs::write(&note, original.replace("add: ask", "add: 1")).unwrap();
    fs::write(&second, &extra).unwrap();
    shell.press("enter");
    shell.settle();
    shell.expect_words("You entered “5”. Nothing was recorded for Fight minute. The house rule note changed. Check it. The action has a new effect. It no longer asks for an amount.");
    shell.expect_unclipped("Fight minute");
    assert_eq!(typed(&mut shell), None);
    assert_eq!(fs::read(&ledger).unwrap(), recorded);
    assert_eq!(value(&mut shell, "renown", None), 1);
}

/// The warning names the team and keeps the number as entered in both hosts.
pub(crate) fn pending_team_value(shell: &mut Shell, capture: &str) -> gpui::Pixels {
    let ledger = ledger_file(shell);
    let before = fs::read(&ledger).unwrap();
    let field = "Set value: Seals · Party";
    shell.type_in("Find a tracker", "Party");
    shell.click(field);
    shell.expect_focus(field);
    shell.type_text("+09");
    fs::write(&ledger, "unreadable ledger").unwrap();
    shell.update_and_notify(|root| root.app.trackers.read_disk());
    shell.capture_layout(capture);
    shell.expect_contains("at its top. The history in the file is safe.");
    let status = shell.expect_text(Query::under(
        "trackers-scroll",
        "“+09” is pending for Seals (Party). Splat will try to save it when you close Trackers.",
    ));
    shell.expect_unclipped("Try again");
    shell.expect_unclipped("Show file");
    repair_ledger(shell, &before, "+09");
    shell.expect_unclipped(Query::from(field).role(gpui::Role::TextInput));
    // Escape in the search clears the filter. Escape in the number cancels the edit.
    shell.click(field);
    shell.expect_focus(field);
    shell.press("escape");
    assert_eq!(typed(shell), None);
    assert_eq!(fs::read(&ledger).unwrap(), before);
    // A cleared value can be hidden before it loses focus.
    shell.click(field);
    shell.expect_focus(field);
    shell.press("ctrl-a delete");
    assert_eq!(typed(shell).as_deref(), Some(""));
    fs::write(&ledger, "unreadable ledger").unwrap();
    shell.update_and_notify(|root| root.app.trackers.read_disk());
    shell.expect_no_target(field, "the file hides the empty field");
    shell.capture_layout(&format!("{capture}-empty"));
    shell.expect_text(Query::under(
        "trackers-scroll",
        "The value for Seals (Party) is empty. Closing Trackers will not save it. Fix the file and choose Try again.",
    ));
    shell.expect_unclipped("Try again");
    shell.expect_unclipped("Show file");
    repair_ledger(shell, &before, "");
    shell.click(field);
    shell.press("enter");
    shell.expect_text(Query::under(
        "trackers-scroll",
        "The value is empty. Current value · 0",
    ));
    shell.expect_contains("Type a whole number.");
    shell.click("Clear tracker search");
    shell.expect_contains("The value for Seals (Party) was empty. Type a whole number.");
    assert_eq!(fs::read(&ledger).unwrap(), before);
    status.size.height
}

/// A notice: its jump, its rolls, its changes, Done and Undo, at the smallest window.
#[test]
fn a_notice_from_its_mark_to_done() {
    let mut shell = Shell::small("trackers-small", Seed::Campaign);
    race_in_play(&mut shell);
    the_race_session(&mut shell);
    shell.press("ctrl-t");
    shell.click("Events");
    shell.capture("trackers__02-trackers-beside-the-plan__960x640");
    // Put the button against the top edge. Two clicks at the same point must both act.
    let button = shell.expect_bounds("Cistern or Sands", "raise another Bell");
    shell.update_and_notify(|root| {
        let scroll = &root.pages.trackers.hold.scroll;
        let top = scroll.offset().y + scroll.bounds().top() - button.top();
        scroll.set_offset(gpui::point(px(0.0), top));
    });
    let at = shell.expect_unclipped("Cistern or Sands");
    shell.click_at(at.center());
    assert_eq!(shell.expect_unclipped("Cistern or Sands"), at);
    shell.click_at(at.center());
    assert_eq!(shell.due_count(), 2);
    shell.screen_reader();
    for at in [20, 40] {
        let bell = format!("Bell at {at} · Elapsed race time");
        shell.accessible(
            "Button",
            &format!("{bell} · Roll Rival Track (1d6) · Old Guard"),
        );
        shell.accessible(
            "TextInput",
            &format!("Enter a roll for Rival Track (1d6) · {bell} · Old Guard"),
        );
    }
    shell.press("ctrl-z ctrl-z");
    assert_eq!(shell.due_count(), 0);
    shell.click("Cistern or Sands");
    assert_eq!(shell.due_count(), 1);
    for name in ["Undo: Cistern or Sands", "Show notice", "Add to Timeline"] {
        shell.expect_unclipped(name);
    }
    shell.expect_unclipped("id:trackers-show-due");
    shell.expect_text(Query::under("trackers-sign", "Bell is due"));
    shell.capture("trackers__hidden-bell__960x640");
    shell.press("ctrl-t ctrl-t");
    shell.expect_focus("Cistern or Sands");
    shell.expect_unclipped("Roll Rival Track");
    shell.expect_no_target("id:trackers-show-due", "the Bell is in view");
    let menu = "More actions for Seals";
    shell.tab_into(menu, 30);
    shell.expect_focus(menu);
    shell.expect_unclipped("id:trackers-show-due");
    shell.press("ctrl-t ctrl-t");
    shell.expect_unclipped("Roll Rival Track");
    shell.expect_focus("Find a tracker");
    shell.click_through(&["Recent actions", "Show notice"]);
    shell.expect_focus("Roll Rival Track");
    shell.capture("trackers__03-trackers-a-notice__960x640");
    // A physical die: a wrong one rolls nothing.
    shell.expect_accessible_focus("Bell · Roll Rival Track (1d6) · Old Guard");
    let field = "Enter a roll for Rival Track (1d6) · Bell · Old Guard";
    shell.accessible("TextInput", field);
    shell.type_in(field, "7");
    shell.expect_accessible_focus(field);
    shell.accessible("Button", "Bell · Use roll · Rival Track (1d6) · Old Guard");
    shell.press("enter");
    assert!(shell.shows_text("Enter a whole number from 1 to 6."));
    shell.press("escape");
    assert!(shell.trackers_open(), "Escape clears the roll first");
    shell.press("escape");
    assert!(
        !shell.trackers_open(),
        "the empty field lets the panel close"
    );
    shell.press("ctrl-t");
    shell.replace_in(field, "6");
    shell.press("enter");
    assert!(shell.shows_text("Next Keyring · 1 of 3 rolled"));
    shell.click("Undo: Rival Track roll");
    assert!(shell.shows_text("Next Old Guard · 0 of 3 rolled"));
    shell.press("ctrl-shift-z");
    assert!(shell.shows_text("Next Keyring · 1 of 3 rolled"));
    shell.capture("trackers__redo-roll__960x640");
    shell.click_through(&["Recent actions", "Undo: Rival Track roll"]);
    shell.click("Roll Rival Track");
    // The list stands still after a wrong die, also with the last result out of view.
    let field = "Enter a roll for Rival Track (1d6) · Bell · Keyring";
    shell.replace_in(field, "7");
    let at = shell.expect_bounds(field, "the die is typed there");
    shell.press("enter");
    assert_eq!(shell.expect_bounds(field, "nothing was rolled"), at);
    shell.press("escape");
    shell.capture("trackers__04-rolled__960x640");
    // The press that raised the notice waits for the roll made on it.
    shell.click("2 older results");
    shell.click("Undo: Cistern or Sands");
    assert!(shell.has_text(|words| words.contains("Undo or delete “Rival Track roll")));
    assert_eq!(value(&mut shell, "race_clock", None), 20);
    // Review uses the history when opened. A sync can change an earlier count,
    // or edit one of the entries that the refused Undo would remove.
    let ledger = ledger_file(&mut shell);
    let original = fs::read_to_string(&ledger).unwrap();
    let sync = |shell: &mut Shell, text: &str| {
        fs::write(&ledger, text).unwrap();
        shell.update_and_notify(|root| root.app.trackers.read_disk());
    };
    let shifted = original.replacen(
        "changes:\n",
        "changes:\n- {id: c-0b51de01, tracker: race_clock, add: 1}\n",
        1,
    );
    sync(&mut shell, &shifted);
    assert_eq!(value(&mut shell, "race_clock", None), 21);
    shell.click("Review delete…");
    shell.expect_contains("This session: Elapsed race time changed to 21.");
    shell.click("Cancel");
    let edited = original.replace("Cistern or Sands", "Walk");
    assert_ne!(edited, original);
    sync(&mut shell, &edited);
    shell.click("Review delete…");
    shell.expect_no_target("Delete together", "the original entry has changed");
    shell.expect_contains("Trackers.md changed. Check the tracker’s history.");
    assert_eq!(fs::read_to_string(&ledger).unwrap(), edited);
    sync(&mut shell, &original);
    shell.click("Undo: Cistern or Sands");
    // Its button shows what would go too, with the session of each change.
    shell.click("Review delete…");
    let what = "also removes these changes. This session: Rolled";
    assert!(shell.has_text(|words| words.contains(what)));
    shell.capture("trackers__05-review-delete__960x640");
    // Open results leave half the pane: Tab and the wheel still reach each tracker.
    shell.click("Cancel");
    shell.click("Find a tracker");
    for name in ["Enter room", "Cistern or Sands"] {
        shell.tab_into(name, 20);
        shell.expect_focus(name);
    }
    shell.scroll_into_view("Roll Rival Track");
    shell.click("Review delete…");
    shell.click("Delete together");
    assert_eq!(
        (value(&mut shell, "race_clock", None), shell.due_count()),
        (0, 0)
    );
    shell.click("Undo delete Cistern or Sands: Elapsed race time +20");
    assert_eq!(shell.due_count(), 1);
    press_in_view(&mut shell, "Done: Bell");
    assert_eq!(shell.due_count(), 0);
    shell.expect_focus("Find a tracker");
    shell.press("ctrl-t");
    shell.press("ctrl-t");
    shell.expect_focus("Find a tracker");
    shell.click_through(&["Recent actions", "Undo: Bell done"]);
    assert_eq!(shell.due_count(), 1);
    shell.type_in("Find a tracker", "favor");
    shell.expect_no_target("Roll Rival Track", "the filter hides the Bell");
    shell.click("id:trackers-show-due");
    shell.expect_focus("Roll Rival Track");
    // After the last name the keyboard goes on, and no dead button stands over the results.
    let rolled = |shell: &mut Shell| shell.read_app(|app| app.trackers.due_rows[0].rolls[0].key.2);
    let before = rolled(&mut shell);
    for _ in before..3 {
        shell.click("Roll Rival Track");
    }
    shell.expect_no_target("Roll Rival Track", "each name has its roll");
    let next = shell.read_app(|app| app.trackers.due_rows[0].rolls[1].label.clone());
    shell.expect_focus(&next);
    shell.capture("trackers__04b-all-rolled__960x640");
    // A key that takes back a roll of a hidden notice shows the notice.
    shell.type_in("Find a tracker", "favor");
    shell.expect_no_target("Done: Bell", "the filter hides the Bell");
    // Tab goes past the button in the search field, where Ctrl+Z belongs to the words.
    shell.press("tab tab ctrl-z");
    assert_eq!(rolled(&mut shell), 2);
    shell.expect_unclipped("Roll Rival Track");
    // The steps below need a roll that is still to make.
    for _ in before..2 {
        shell.press("ctrl-z");
    }
    assert_eq!(rolled(&mut shell), before);

    // Two tables with one heading: each button names its place and its die.
    let root = shell.campaign().path;
    let text = fs::read_to_string(root.join("Undercroft Tables.md")).unwrap();
    let (first, rest) = text.split_once("## Wandering, 0:00 to 0:39").unwrap();
    let east = format!("# East Tables\n\n## Encounters{rest}");
    fs::write(root.join("East Tables.md"), east).unwrap();
    let west = first.replace("## Rival Track", "## Encounters");
    shell.synced_change_of("Undercroft Tables.md", west.as_bytes(), |root| {
        let rules = &root.app.trackers.rules;
        ["rival_track", "wander_early"].map(|key| rules.table_name(key)) == ["Encounters"; 2]
    });
    // The count stands after the word. The bell and the word have one place with any count.
    shell.screen_reader();
    let rail = |shell: &mut Shell, due: usize| {
        let row = shell.read_app(|app| app.trackers.due_rows[0].clone());
        shell.update_app(|app| {
            app.trackers.due_rows = (0..due)
                .map(|i| {
                    let mut copy = row.clone();
                    let NoticeRef::Value { change, .. } = &mut copy.notice.id else {
                        panic!("a notice from a change to the race clock")
                    };
                    *change = format!("c-{i:08}");
                    copy
                })
                .collect();
        });
        let parts = ["icon of Trackers", "word of Trackers"];
        let places = parts.map(|part| shell.expect_unclipped(part));
        if due == 0 {
            shell.expect_no_target("First due notice", "nothing is due");
        } else {
            let count = shell.expect_unclipped("First due notice");
            assert!(places[1].right() <= count.left() && count.size.width >= px(24.));
            assert!(count.right() <= shell.expect_unclipped("id:nav-lookup").right());
        }
        shell.update_app(|app| app.trackers.due_rows = vec![row]);
        places
    };
    let places = [0, 1, 99, 100].map(|due| rail(&mut shell, due));
    // The word gives room to the count, so its right edge can move.
    let starts = places.map(|places| places.map(|part| part.origin));
    assert_eq!(starts, [starts[0]; 4]);
    shell.click("First due notice");
    shell.expect_focus("Roll Encounters (1, 1d6)");
    press_in_view(&mut shell, "Roll Encounters (2, 1d8)");
    let answer = shell
        .text_bounds(|words| words.starts_with("Encounters: "))
        .expect("second table result");
    let view = shell.read(|root| root.pages.trackers.hold.scroll.bounds());
    assert_eq!(
        view.intersect(&answer),
        answer,
        "the second table's answer is in view"
    );
    // A later action replaces the result. The heading still offers the hidden notice.
    press_in_view(&mut shell, "Crowd loves it");
    shell.expect_text(Query::under("trackers-sign", "Bell is due"));
    shell.expect_unclipped("id:trackers-show-due");
    shell.click("id:trackers-show-due");
    shell.expect_focus("Roll Encounters (1, 1d6)");

    // Open at the first notice even after using the last button far below it.
    press_in_view(&mut shell, "Take seal: Convicts");
    shell.press("ctrl-t ctrl-t");
    shell.expect_focus("Find a tracker");
    assert_eq!(
        shell.read(|root| root.pages.trackers.hold.scroll.offset().y),
        px(0.0)
    );
    shell.expect_contains("A Brown Bear enters the Pit");
    press_in_view(&mut shell, "Lose seal: Convicts");
    shell.click_through(&["id:nav-trackers", "id:nav-trackers"]);
    shell.expect_focus("Find a tracker");
    shell.expect_contains("A Brown Bear enters the Pit");
    assert_eq!(shell.due_count(), 1);
    shell.click("Roll Encounters (1, 1d6)");
    press_in_view(&mut shell, "Crowd loves it");
    shell.click("id:older-results");
    shell.expect_bounds(
        "Undo: Lose seal: Convicts",
        "older results share the short pane",
    );
    shell.click("id:trackers-show-due");
    shell.expect_focus("Roll Encounters (1, 1d6)");
    shell.expect_contains("A Brown Bear enters the Pit");
    shell.capture("trackers__show-long-notice__960x640");

    // With older results open, the second table barely fits. Reveal the new
    // answer even when the first one has scrolled out of view.
    let die = "Enter a roll for Encounters (2, 1d8) · Bell";
    let roll = if shell.has_text(|s| s.starts_with("Encounters: 8 ")) {
        "7"
    } else {
        "8"
    };
    press_in_view(&mut shell, die);
    shell.type_in(die, roll);
    shell.press("enter");
    let result = format!("Encounters: {roll} ");
    let answer = shell
        .text_bounds(|s| s.starts_with(&result))
        .expect("the typed result");
    let view = shell.read(|root| root.pages.trackers.hold.scroll.bounds());
    assert_eq!(view.intersect(&answer), answer);
    shell.capture("trackers__second-table__960x640");
    // A sync adds results while the DM is about to roll. The new one is the last.
    let file = ledger_file(&mut shell);
    let before = fs::read(&file).unwrap();
    press_in_view(&mut shell, "Roll Encounters (2, 1d8)");
    let last = shell.read_app(|app| app.trackers.ledger.changes.last().cloned());
    let mut other = last.unwrap();
    let Action::Notice {
        act: NoticeAct::Roll(roll),
        ..
    } = &mut other.action
    else {
        panic!("the last act is the roll");
    };
    roll.value = 0;
    let synced = (10..50).map(|n| Entry {
        id: format!("c-0b51de{n}"),
        ..other.clone()
    });
    let sync = || ledger::commit(&file, None, |_| Ok(Op::Append(synced.collect()))).unwrap();
    shell.update_then_press(|_, _, _| _ = sync(), "enter");
    shell.settle();
    let mut results = shell.drawn_words();
    results.retain(|(words, _)| words.starts_with("Encounters: "));
    let last = results
        .last()
        .map(|(words, _)| !words.starts_with("Encounters: 0 "));
    assert_eq!(last, Some(true), "the new result is in view: {results:?}");
    fs::write(&file, before).unwrap();
    shell.update_and_notify(|root| root.app.trackers.read_disk());

    // Three notices take more room than the panel has. The heading names the first one out of view.
    for due in [2, 3] {
        press_in_view(&mut shell, "Cistern or Sands");
        assert_eq!(shell.due_count(), due);
        shell.expect_text(Query::under(
            "trackers-sign",
            "Bell at 20 · Elapsed race time is due",
        ));
    }
    let in_view = |shell: &mut Shell, words: &str| {
        use crate::gui::theme::{Type, TypeFace as _};
        let view = shell.read(|root| root.pages.trackers.hold.scroll.bounds());
        let line = Type::Body.line_px();
        let at = shell.text_bounds(|text| text.contains(words));
        at.is_some_and(|at| view.contains(&at.origin) && at.top() + line <= view.bottom())
    };
    shell.click("id:trackers-show-due");
    assert!(in_view(&mut shell, "A Brown Bear enters the Pit"));
    let later = [(40, "The Cistern floods"), (60, "The Sands turn to mire")];
    let mut later = later.into_iter();
    let hidden = later.find(|(_, words)| !in_view(&mut shell, words));
    let (at, words) = hidden.expect("a notice is out of view");
    let sign = format!("Bell at {at} · Elapsed race time is due");
    shell.expect_text(Query::under("trackers-sign", &sign));
    shell.capture("trackers__second-bell__960x640");
    shell.click("id:trackers-show-due");
    assert!(in_view(&mut shell, words), "Show leads to {words:?}");

    // A change that the DM unticked leads back to its notice, with the keyboard on it.
    let note = shell.campaign().path.join("Tournament.md");
    let text = fs::read_to_string(&note).unwrap();
    let wagon = "> day_marks:\n>   wagon:\n>     name: Supply wagon\n>     at: 1\n>     \
                 say: The wagon arrives.\n>     changes:\n>     - {tracker: favor, add: 1}\n";
    let marked = text.replacen("> trackers:\n", &format!("{wagon}> trackers:\n"), 1);
    shell.synced_change_of("Tournament.md", marked.as_bytes(), |root| {
        root.app.trackers.rules.day_marks.len() == 1
    });
    shell.update_app(|app| app.timeline.add(crate::timeline::Kind::Day, None));
    assert_eq!(shell.due_count(), 4);
    let change = shell.update_app(|app| {
        let mut rows = app.trackers.due_rows.iter();
        let (words, tick) = rows.find_map(|row| row.checks.first().cloned()).unwrap();
        app.trackers.set_ticked(&tick, false);
        words
    });
    shell.press("ctrl-t");
    shell.open_draft("Changes left unchecked · Trackers");
    shell.expect_unclipped(&*change);
    shell.expect_focus(&*change);

    // A new choice before the one with the keyboard must not take the next Space.
    let first = ">     - {tracker: favor, add: 1}";
    let more = marked.replace(
        first,
        &format!(">     - {{tracker: favor, add: 2}}\n{first}"),
    );
    shell.synced_change_of("Tournament.md", more.as_bytes(), |root| {
        root.app.trackers.due_rows[0].checks.len() == 2
    });
    shell.expect_focus(&*change);
    shell.capture("trackers__synced-choices__960x640");
    shell.press("space");
    assert_eq!(shell.read_app(|app| app.trackers.first_unticked()), None);

    // Focus the second +1. Moving +2 past it must keep both the tick and the
    // keyboard with this copy, so that Space acts on it alone.
    let other = ">     - {tracker: favor, add: 2}";
    let twice = more.replace(other, &format!("{first}\n{other}"));
    shell.synced_change_of("Tournament.md", twice.as_bytes(), |root| {
        root.app.trackers.due_rows[0].checks.len() == 3
    });
    let chosen = |shell: &mut Shell| {
        shell.read_app(|app| {
            let checks = app.trackers.due_rows[0].checks.iter();
            checks
                .map(|(_, tick)| app.trackers.ticked(tick))
                .collect::<Vec<_>>()
        })
    };
    shell.click("Crowd Favor +2");
    shell.press("tab space");
    assert_eq!(chosen(&mut shell), [true, false, false]);
    let reordered = marked.replace(first, &format!("{first}\n{first}\n{other}"));
    shell.synced_change_of("Tournament.md", reordered.as_bytes(), |root| {
        root.app.trackers.due_rows[0].checks[2].0 == "Crowd Favor +2"
    });
    assert_eq!(
        chosen(&mut shell),
        [true, false, false],
        "moving +2 re-ticked a +1"
    );
    assert!(shell.focused_names().contains(&change));
    shell.capture("trackers__repeated-choice__960x640");
    shell.press("space");
    assert_eq!(chosen(&mut shell), [true, true, false]);

    // The DM can still apply the surviving +1 after a fresh choice.
    shell.press("space");
    let single = reordered.replacen(&format!("{first}\n"), "", 1);
    shell.synced_change_of("Tournament.md", single.as_bytes(), |root| {
        root.app.trackers.due_rows[0].checks.len() == 2
    });
    let again = "Choose the changes again.";
    shell.expect_contains(again);
    assert_eq!(chosen(&mut shell), [false, false]);
    shell.expect_unclipped(&change);
    let done = "Done: Supply wagon, Day 1";
    shell.expect_unclipped(done);
    shell.capture("trackers__choose-again__960x640");
    shell.click(&change);
    assert_eq!(chosen(&mut shell), [true, false]);
    assert!(!shell.has_text(|words| words.contains(again)));
    let before = value(&mut shell, "favor", None);
    shell.click(done);
    assert_eq!(value(&mut shell, "favor", None), before + 1);
}

fn expect_delete_together(shell: &mut Shell) {
    use crate::gui::theme::{HAIRLINE_WIDTH, L};

    shell.expect_focus("Cancel");
    // The probe measures inside each frame. Check the gap between the frames.
    let [cancel, delete] = ["Cancel", "Delete together"]
        .map(|label| shell.expect_unclipped(label).dilate(HAIRLINE_WIDTH));
    assert_eq!(delete.left() - cancel.right(), L);
}

/// The histories under the rule's note: long ones build the rows in view only, in each reader,
/// and a row's menu deletes the change with what needs it.
#[test]
fn histories_in_the_readers() {
    let mut shell = Shell::new("trackers-history", Seed::Campaign);
    race_in_play(&mut shell);
    the_race_session(&mut shell);
    shell.press("ctrl-t");
    // The same press made two changes. Review both, even when neither raised a notice.
    press_in_view(&mut shell, "Collect soul");
    press_in_view(&mut shell, "History of Elapsed race time");
    let menu = "More actions for Collect soul: +10";
    shell.click_through(&[menu, "Delete 2 tracker changes…"]);
    expect_delete_together(&mut shell);
    shell.expect_contains("This session: Elapsed race time changed to 10.");
    shell.expect_contains("Souls in the jar changed to 1.");
    shell.capture_step("tracker-roll__same-press");
    shell.press("enter");
    assert_eq!(value(&mut shell, "race_clock", None), 10);
    assert_eq!(value(&mut shell, "souls", None), 1);
    shell.resize(960., 640.);
    shell.click(menu);
    shell.expect_unclipped(Query::menu("Delete 2 tracker changes…"));
    shell.capture_step("tracker-roll__same-press-menu");
    shell.click("Delete 2 tracker changes…");
    expect_delete_together(&mut shell);
    shell.capture_step("tracker-roll__same-press");
    shell.click("Delete together");
    shell.resize(1200., 800.);
    assert_eq!(value(&mut shell, "race_clock", None), 0);
    assert_eq!(value(&mut shell, "souls", None), 0);
    shell.click("Undo delete Collect soul: Elapsed race time +10, Souls in the jar +1");
    assert_eq!(value(&mut shell, "race_clock", None), 10);
    assert_eq!(value(&mut shell, "souls", None), 1);
    shell.click("id:lookup-back");
    press_in_view(&mut shell, "Take seal: Old Guard");
    write_ledger(
        &mut shell,
        vec![change(
            "c-01de5ea1",
            "seals",
            Some("Keyring"),
            1,
            "Take seal",
        )],
    );
    press_in_view(&mut shell, "History of Seals");
    shell.expect_focus("Seals history");
    for words in ["Take seal: Keyring +1", "Take seal: Old Guard +1"] {
        shell.expect_words(words);
    }
    assert!(shell.shows_text("This session") && shell.shows_text("Missing session"));
    shell.capture("trackers__07-tracker-history-in-the-reader__1200x800");
    let rules = shell.campaign().path.join("Tournament.md");
    let original = fs::read_to_string(&rules).unwrap();
    let ledger = ledger_file(&mut shell);
    let before = fs::read(&ledger).unwrap();
    shell.click("id:tracker-history-c-01de5ea1-more");
    fs::write(&rules, original.replace("goal: 120", "goal: 121")).unwrap();
    shell.click("Delete tracker change");
    shell.settle();
    shell.expect_words("“Take seal: Keyring +1” was not deleted. The house rule note changed. Check it. If the entry is still in the history, open its menu to try again.");
    assert_eq!(fs::read(&ledger).unwrap(), before);
    shell.capture_step("trackers__rule-delete");
    shell.click("id:tracker-history-c-01de5ea1-more");
    shell.click("Delete tracker change");
    assert_eq!(value(&mut shell, "seals", Some("Keyring")), 0);
    assert_eq!(value(&mut shell, "seals", Some("Old Guard")), 1);
    let after = fs::read(&ledger).unwrap();
    fs::write(&rules, &original).unwrap();
    shell.click("Undo delete Take seal: Keyring +1");
    shell.settle();
    shell.expect_contains("The house rule note changed. Check it. Use the Undo button to try again. Earlier result (Undo failed)");
    shell.expect_unclipped("Undo delete Take seal: Keyring +1");
    assert_eq!(fs::read(&ledger).unwrap(), after);
    shell.capture_step("trackers__rule-undo-delete");
    shell.click("Undo delete Take seal: Keyring +1");
    assert_eq!(value(&mut shell, "seals", Some("Keyring")), 1);
    assert_eq!(fs::read(&ledger).unwrap(), before);

    // The global key must point back to this note. The panel alone has no such button.
    shell.click_through(&[
        "id:tracker-history-c-01de5ea1-more",
        "Delete tracker change",
    ]);
    assert_eq!(fs::read(&ledger).unwrap(), after);
    shell.press("ctrl-k escape");
    shell.click("id:nav-Timeline");
    assert!(!shell.lookup_open() && !shell.trackers_open());
    fs::write(&rules, original.replace("goal: 120", "goal: 121")).unwrap();
    shell.press("ctrl-z");
    shell.settle();
    shell.expect_words(
        "Lookup · Tournament · Deleted “Take seal: Keyring +1”. Press again to undo.",
    );
    shell.capture_step("trackers__hidden-delete-prompt");
    shell.press("ctrl-z");
    shell.settle();
    let undo = "Undo delete Take seal: Keyring +1";
    shell.expect_words("Lookup · Tournament · The house rule note changed. Check it. Use the Undo button to try again.");
    shell.expect_no_target(undo, "the reader is closed");
    shell.capture_step("trackers__hidden-delete-undo");
    shell.press("ctrl-t");
    shell.expect_no_target(undo, "only the Tournament note owns this deletion");
    press_in_view(&mut shell, "History of Seals");
    shell.expect_unclipped(undo);
    assert_eq!(fs::read(&ledger).unwrap(), after);
    shell.click(undo);
    assert_eq!(value(&mut shell, "seals", Some("Keyring")), 1);
    assert_eq!(value(&mut shell, "seals", Some("Old Guard")), 1);
    assert_eq!(fs::read(&ledger).unwrap(), before);
    shell.click("id:lookup-back");
    shell.expect_focus("History of Seals");
    shell.press("enter");
    shell.click("id:tracker-history-c-01de5ea1-more");
    shell.press("escape");
    assert!(!shell.trackers_open(), "the menu took the first Escape");
    shell.press("escape");
    shell.expect_focus("History of Seals");
    shell.press("enter ctrl-k escape");
    assert!(!shell.lookup_open(), "Escape in the search closes Lookup");
    shell.press("ctrl-t");
    press_in_view(&mut shell, "History of Seals");

    let long = (0..600).map(|at| {
        let label = format!("Seal {at:04}");
        change(
            &format!("c-long{at:04}"),
            "seals",
            Some("Keyring"),
            1,
            &label,
        )
    });
    write_ledger(&mut shell, long.collect());
    let built = |shell: &mut Shell| {
        shell.settle();
        let names = crate::gui::kit::probe::names().into_iter();
        let rows = names.filter(|name| name.starts_with("More actions for Seal "));
        rows.collect::<Vec<_>>()
    };
    let first = built(&mut shell);
    assert!(!first.is_empty() && first.len() < 150, "{}", first.len());
    let heading = shell.expect_bounds("Seals history 602", "the heading");
    let down = gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-6000.0)));
    shell.scroll(heading.center(), down, gpui::Modifiers::default());
    let far = built(&mut shell);
    assert!(far.len() > 10 && far.iter().all(|name| !first.contains(name)));
    // World's reader shows the same history from its top.
    let note = splat::character::stable_id("Tournament.md");
    shell.update(|root, _, cx| root.show_page(crate::Page::World, cx));
    shell.update_and_notify(move |root| root.app.world_page.press_note(note));
    shell.click(&format!("id:tracker-history-{note}-seals"));
    if built(&mut shell).iter().all(|name| !first.contains(name)) {
        shell.click(&format!("id:tracker-history-{note}-seals"));
    }
    let both = built(&mut shell);
    assert!(
        both.iter().any(|name| first.contains(name)),
        "World's first rows"
    );
}

#[test]
fn history_names_the_session_before_a_single_delete() {
    use crate::gui::pages::sessions::tests::{new_session_on_page, south_session};

    let mut shell = Shell::new("tracker-history-folders", Seed::Campaign);
    race_in_play(&mut shell);
    new_session_on_page(&mut shell, "Harbor");
    let first = shell.selected_session().unwrap();
    let south = south_session(&mut shell);
    let file = crate::sessions::path_name(&south.path);
    let press = |id: &str, session| Entry {
        session: Some(session),
        ..change(id, "favor", None, 1, "Crowd loves it")
    };
    write_ledger(
        &mut shell,
        vec![
            press("c-00000001", first),
            press("c-00000002", south.id),
            press("c-00000003", south.id),
        ],
    );
    shell.click("DM screen");
    shell.resize(960., 640.);
    shell.press("ctrl-t");
    press_in_view(&mut shell, "History of Crowd Favor");
    shell.expect_focus("Crowd Favor history");
    for (row, folder) in [(1, ""), (2, "South/"), (3, "South/")] {
        shell.tab_into(&format!("id:tracker-history-c-{row:08}-more"), 3);
        shell.press("enter");
        let item = shell.expect_unclipped(Query::menu("Delete tracker change"));
        let words = format!("Session 1: Harbor ({folder}{file}) · Crowd loves it: Crowd Favor +1");
        let detail = shell.expect_text((&words).into());
        assert!(
            item.contains(&detail.center()),
            "{detail:?} outside {item:?}"
        );
        if row == 3 {
            shell.capture_step("tracker-history__shared-session");
        }
        shell.press("escape");
    }
    assert_eq!(value(&mut shell, "favor", None), 3);
}

/// A deletion that takes a later roll with it asks first.
#[test]
fn delete_a_press_with_its_roll() {
    let mut shell = Shell::new("tracker-roll", Seed::Campaign);
    race_in_play(&mut shell);
    the_race_session(&mut shell);
    let raised = NoticeRef::Value {
        change: "c-10000001".into(),
        at: 20,
    };
    write_ledger(
        &mut shell,
        vec![
            change("c-10000001", "race_clock", None, 20, "Advance"),
            Entry::test_notice("c-10000002", raised, NoticeAct::Done),
            change("c-10000003", "race_clock", None, 20, "Advance"),
        ],
    );
    shell.press("ctrl-t");
    let field = shell
        .target_starting(Query::from("Enter a roll for Rival Track").role(gpui::Role::TextInput));
    shell.type_in(&field, "6");
    shell.click("Use roll · Rival Track");
    press_in_view(&mut shell, "History of Elapsed race time");
    let count = |shell: &mut Shell| shell.read_app(|app| app.trackers.ledger.changes.len());
    let menu = "id:tracker-history-c-10000003-more";
    shell.click_through(&[menu, "Delete 2 tracker changes…"]);
    let roll = "Rolled 6 on Rival Track for Old Guard: Takes a seal and wounds a rival";
    assert!(shell.has_text(|words| words.contains("also removes") && words.contains(roll)));
    shell.expect_contains("Missing session: Elapsed race time changed to 40.");
    assert!(
        !shell.has_text(|words| words.contains("Bell is due.")),
        "the old press should not report a current notice"
    );
    shell.expect_contains("This session: Rolled 6 on Rival Track");
    expect_delete_together(&mut shell);
    shell.capture("tracker-roll__review__1200x800");
    shell.click("Cancel");
    assert_eq!(count(&mut shell), 4, "Cancel keeps both");
    shell.click_through(&[menu, "Delete 2 tracker changes…", "Delete together"]);
    assert_eq!(count(&mut shell), 2);
    shell.click("Undo delete Advance: Elapsed race time +20");
    assert_eq!(count(&mut shell), 4);
}

fn race_action_rows(shell: &mut Shell) -> usize {
    let buttons = [
        "Enter room",
        "Cistern or Sands",
        "Reach Kitchens seal",
        "Alcove rest",
        "Fight minute…",
        "Collect soul",
    ]
    .map(|name| shell.expect_unclipped(name));
    1 + buttons
        .windows(2)
        .filter(|pair| pair[0].top() < pair[1].top())
        .count()
}

#[test]
fn widening_trackers_keeps_the_actions_in_reach() {
    let mut shell = Shell::new("tracker-width", Seed::Campaign);
    race_in_play(&mut shell);
    shell.press("ctrl-t");
    let mut previous = usize::MAX;
    let least = crate::design::PANEL_MIN_WIDTH;
    for width in [least, 384., 409., 412., 432., 488., 504., 520., 536., 560.] {
        let at = shell.expect_unclipped("Resize Lookup column").center();
        let to = gpui::point(shell.size().width - px(width), at.y + px(24.));
        shell.drag(at, to);
        assert_eq!(
            shell.read_root_window(crate::gui::SplatRoot::side_width),
            Some(px(width))
        );
        let rows = race_action_rows(&mut shell);
        assert!(
            rows <= previous && rows <= 3,
            "{width}: {previous} to {rows} rows"
        );
        previous = rows;
        let last = shell.expect_unclipped("Collect soul");
        shell.click("Fight minute…");
        shell.type_text("17");
        shell.expect_focus("Fight minute");
        assert_eq!(typed(&mut shell).as_deref(), Some("17"));
        assert_eq!(shell.expect_unclipped("Collect soul"), last);
        shell.press("escape");
        shell.expect_focus("Fight minute…");
    }
    assert!(previous < 3, "the wider panel fits more buttons on a line");

    let path = shell.campaign().path.join("Tournament.md");
    let long = "Elapsed race time since the party and all three rivals entered the Kitchens";
    let note = fs::read_to_string(path)
        .unwrap()
        .replace("Elapsed race time", long);
    shell.outside_change_of("Tournament.md", note.as_bytes(), |root| {
        root.app
            .trackers
            .rules
            .def("race_clock")
            .is_some_and(|def| def.name == long)
    });
    let title = shell.expect_text(Query::under("trackers-scroll", long));
    let first = shell.expect_unclipped("Enter room");
    assert!(title.bottom() <= first.top(), "{title:?} over {first:?}");
    shell.expect_unclipped(&format!("Set value: {long}"));
    assert_eq!(race_action_rows(&mut shell), previous);
}

/// Day marks, wrong and empty rules, and the search, at the six sizes.
#[test]
fn tracker_panel_layout() {
    let sizes = crate::gui::harness::layout(
        "tracker-panel",
        Seed::Campaign,
        |shell| {
            race_in_play(shell);
            shell.press("ctrl-t");
            shell.capture_step("trackers__teams");
            let rows = race_action_rows(shell);
            if shell.size().width >= px(1200.) {
                assert!(rows <= 3, "{rows} rows of race actions");
            }
            let more = "More actions for Elapsed race time";
            shell.tab_into(more, 16);
            shell.expect_focus(more);
            shell.capture_layout("tracker-panel-menu-hint");
            let hint = shell.expect_text(more.into());
            let pane = shell.read(|root| root.pages.trackers.hold.scroll.bounds());
            assert!(hint.right() <= pane.left(), "{hint:?} over {pane:?}");
            let count = shell.expect_unclipped("Set value: Elapsed race time");
            assert!(!hint.intersects(&count), "{hint:?} over {count:?}");
            let button = shell.expect_unclipped(more);
            assert!(!hint.intersects(&button), "{hint:?} over {button:?}");
            let take = shell.expect_bounds("Take seal: Old Guard", "the team action");
            let team_value = shell.expect_bounds("Set value: Seals · Old Guard", "the team value");
            let next = shell.expect_bounds("Take seal: Keyring", "the next team");
            let lose = shell.expect_bounds("Lose seal: Old Guard", "the other action");
            let (_, name) = shell
                .unique_text(|text, b| text == "Old Guard" && b.top() < next.top())
                .expect("team name");
            assert_eq!(take.center().y, team_value.center().y);
            assert_eq!(take.center().y, lose.center().y);
            assert!(
                name.center().y >= take.top() && name.center().y <= take.bottom(),
                "{name:?} {take:?}"
            );
            assert!(
                next.top() - take.top() < take.size.height * 2.,
                "{take:?} {next:?}"
            );
            // Keep a rejected entry and show the saved count as it changes.
            let field = "Set value: Crowd Favor";
            press_in_view(shell, field);
            shell.type_text("-1");
            shell.press("tab");
            press_in_view(shell, "Crowd loves it");
            let refused = |shell: &mut Shell, now| {
                shell.settle();
                let words = format!("Could not set “-1”. Current value · {now}");
                let shown = shell.expect_text(Query::under("trackers-scroll", &words));
                assert!(shown.top() >= shell.expect_unclipped(field).bottom());
                assert_eq!(typed(shell).as_deref(), Some("-1"));
                assert_eq!(value(shell, "favor", None), now);
            };
            refused(shell, 1);
            shell.capture_layout("tracker-refused");
            shell.click("Undo: Crowd loves it");
            refused(shell, 0);
            // Correct the refusal back to the opening value after another press.
            press_in_view(shell, "Crowd loves it");
            refused(shell, 1);
            shell.replace_in(field, "0");
            shell.press("enter");
            assert_eq!(value(shell, "favor", None), 0);
            shell.press("ctrl-z");
            assert_eq!(value(shell, "favor", None), 1);
            shell.press("ctrl-z");
            assert_eq!(value(shell, "favor", None), 0);
            press_in_view(shell, field);
            shell.replace_in(field, "3");
            shell.press("escape");
            let pending = pending_team_value(shell, "tracker-panel-pending");
            if shell.size().width >= px(1920.) {
                use crate::gui::theme::{Type, TypeFace as _};
                assert_eq!(pending, Type::Small.line_px());
            }
            shell.press("ctrl-t");
            let path = shell.campaign().path.join("Tournament.md");
            let note = fs::read_to_string(path).unwrap();
            let (before, rest) = note.split_once("> trackers:\n").unwrap();
            let (_, after) = rest.split_once("> ```\n").unwrap();
            let change = |members: &str| format!("{before}{members}> ```\n{after}");
            let team = change(
                "> trackers:\n>   seals: {name: Seals, per: [Party], start: 9, goal: 100, quick: [{label: Take seal, add: 1}, {label: Lose seal, add: -1}]}\n",
            );
            shell.outside_change_of("Tournament.md", team.as_bytes(), |root| {
                root.app
                    .trackers
                    .rules
                    .def("seals")
                    .is_some_and(|def| def.goal == Some(100))
            });
            shell.press("ctrl-t");
            let buttons = |shell: &mut Shell| {
                ["Take seal: Party", "Lose seal: Party"].map(|name| shell.expect_unclipped(name))
            };
            let before = buttons(shell);
            shell.click("Take seal: Party");
            assert_eq!(value(shell, "seals", Some("Party")), 10);
            assert_eq!(buttons(shell), before);
            shell.click("Set value: Seals · Party");
            assert_eq!(buttons(shell), before);
            shell.press("escape");
            let no_goal = team.replace("goal: 100, ", "");
            shell.outside_change_of("Tournament.md", no_goal.as_bytes(), |root| {
                root.app
                    .trackers
                    .rules
                    .def("seals")
                    .is_some_and(|def| def.goal.is_none())
            });
            let before = buttons(shell);
            for (start, press, end) in [
                ("99", "Take seal: Party", 100),
                ("-9", "Lose seal: Party", -10),
            ] {
                shell.click("Set value: Seals · Party");
                shell.type_text(start);
                shell.press("enter");
                assert_eq!(buttons(shell), before);
                shell.click(press);
                assert_eq!(value(shell, "seals", Some("Party")), end);
                assert!(shell.shows_text(&crate::design::whole(end)));
                assert_eq!(buttons(shell), before);
            }
            shell.press("ctrl-t");
            let empty = change("> trackers: {}\n");
            shell.outside_change_of("Tournament.md", empty.as_bytes(), |root| {
                !root.app.trackers.rules.empty_notes.is_empty()
            });
            shell.press("ctrl-t");
            shell.expect_words("No trackers yet");
            shell.expect_unclipped("New tracker");
            shell.capture_step("tracker-panel__none-yet");
            shell.expect_unclipped("Open note");
            shell.expect_words("Tournament has no trackers or day marks.");
            let repeated = change(
                "> trackers:\n>   seals: {name: Seals, per: [Party], marks: [{at: 2, say: Ask.}, {at: 2, say: Wait.}]}\n>   race: {name: Race, marks: [{at: 5, say: Bell., tables: [gifts, gifts]}]}\n",
            );
            shell.outside_change_of("Tournament.md", repeated.as_bytes(), |root| {
                root.app.trackers.rules.def("seals").is_some()
            });
            shell.expect_contains("Splat uses the first");
            shell.expect_no_target("Set value: Race", "the repeated table needs repair");
            shell.expect_unclipped("Set value: Seals · Party");
            let note = splat::character::stable_id("Tournament.md");
            for at in 0..2 {
                shell.expect_unclipped(&format!("id:trackers-note-{note}-problem-{at}"));
            }
            shell.capture_step("tracker-panel__repeated-rules");
            shell.expect_words("Race: The mark at 5 repeats table “gifts”. Keep one entry.");
            shell.choose_menu("More actions for Seals", "Edit tracker…");
            shell.expect_unclipped("Save tracker");
            shell.expect_no_target("Remind me at", "the form cannot replace both marks");
            shell.press("escape");
            let rules = change(
                "> day_marks:\n>   market: {name: Market, every: 30, from: 2, say: Market.}\n>   oath: {name: Oath, at: 1, say: Oath.}\n> trackers:\n>   food: {name: Rations, start: 9, quick: [{label: Eat, add: -1}, {label: Buy, add: 1}], marks: [{at: 10, say: Full.}]}\n>   bad: {name: Gold, start: wrong}\n>   seals: {name: Seals, per: [Party, Keyring]}\n",
            );
            shell.outside_change_of("Tournament.md", rules.as_bytes(), |root| {
                root.app.trackers.rules.day_marks.len() == 2
            });
            shell.update_and_notify(|root| {
                root.app.timeline.add(crate::timeline::Kind::Day, None);
                root.app.timeline.save();
            });
            shell.click("Done: Oath, Day 1");
            assert!(shell.shows_text("Day 1 · Done") && shell.shows_text("Next on Day 32"));
        },
        |shell| {
            let panel = shell.read(|root| root.pages.trackers.hold.scroll.bounds().size);
            let wrong = "In Tournament, set start to a whole number";
            assert!(shell.has_text(|words| words.starts_with("Gold: ") && words.contains(wrong)));
            shell.expect_no_target("Check rules", "Gold has no marks");
            shell.expect_unclipped("Set value: Rations");
            shell.expect_unclipped("History of Rations");
            let [party, keyring] = ["Party", "Keyring"]
                .map(|team| shell.expect_unclipped(&format!("Set value: Seals · {team}")));
            let name = shell.expect_text(Query::under("trackers-scroll", "Keyring"));
            let end = shell.update(|_, window, _| {
                use crate::gui::{kit::measure::width, theme::Type};
                name.left() + width(window, Type::Strong, "Keyring")
            });
            assert_eq!(party.left(), keyring.left());
            assert!(
                (keyring.left() - end - super::XS - crate::gui::theme::FOCUS_WIDTH).abs() <= px(1.),
                "{name:?} to {keyring:?}"
            );
            // The number stands beside its buttons, as in a tracker with several lines.
            let [number, buy] =
                ["Set value: Rations", "Buy"].map(|part| shell.expect_unclipped(part));
            assert!((number.center().y - buy.center().y).abs() < px(4.));
            assert!(buy.right() < number.left() && number.left() - buy.right() < px(80.));
            press_in_place(shell, "Buy", 1);
            shell.expect_unclipped("id:trackers-show-due");
            shell.capture_step("tracker-panel__hidden");
            press_in_place(shell, "Eat", 0);
            press_in_place(shell, "Buy", 1);
            let undone = shell.expect_bounds("Buy", "before Undo").top();
            shell.click("Undo: Buy");
            let after = shell.expect_bounds("Buy", "after Undo").top();
            assert!(
                (after - undone).abs() < px(1.0),
                "{undone:?} then {after:?}"
            );
            // From the top, with the notice in view.
            press_in_place(shell, "Buy", 1);
            let up = gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(6000.0)));
            let view = shell.read(|root| root.pages.trackers.hold.scroll.bounds());
            shell.scroll(view.center(), up, gpui::Modifiers::default());
            shell.expect_unclipped("Done: Full");
            shell.capture_step("tracker-panel__notice");
            press_in_place(shell, "Eat", 0);
            shell.capture_step("tracker-panel__held");
            shell.click("More actions for Rations");
            shell.capture_step("tracker-form__menu");
            shell.click(Query::menu("Edit tracker…"));
            shell.expect_unclipped("Save tracker");
            shell.capture_step("tracker-form__edit");
            shell.press("escape");
            let path = shell.campaign().path.join("Tournament.md");
            let original = fs::read_to_string(&path).unwrap();
            fs::write(
                &path,
                original.replace("> trackers:", "> trackers: # manual"),
            )
            .unwrap();
            shell.choose_menu("More actions for Rations", "Edit tracker…");
            shell.expect_unclipped("id:tracker-open-note");
            shell.expect_contains("Tournament.md has comments");
            shell.capture_step("tracker-form__comments");
            shell.press("escape");
            fs::write(&path, original).unwrap();
            // The search: a line, a tracker, a day mark, nothing.
            shell.type_in("Find a tracker", "key");
            shell.expect_unclipped("Set value: Seals · Keyring");
            shell.expect_no_target("Set value: Seals · Party", "only the line that matches");
            shell.expect_no_target("History of Market", "the search includes day marks");
            shell.replace_in("Find a tracker", "xyz");
            shell.expect_words("No trackers match “xyz”.");
            shell.press("escape");
            assert!(shell.trackers_open(), "Escape clears the search first");
            // Two days of one mark are due.
            let road = travel(shell, "61");
            assert_eq!(shell.due_count(), 1);
            shell.click("id:trackers-due-market-day-32-more");
            shell.capture_step("tracker-panel__series");
            shell.click("Dismiss 2 days of Market");
            assert_eq!(shell.due_count(), 0);
            assert!(!shell.has_text(|words| words.contains("Some notices may be missing")));
            shell.update_and_notify(|root| {
                root.app.timeline.event_mut(&road).unwrap().duration = "999999 days".into();
                root.app.timeline.touch();
                root.app.timeline.save();
            });
            assert!(shell.has_text(|words| words.contains("Some notices may be missing")));
            let path = shell.campaign().path.join("Tournament.md");
            let extra: String = (0..80)
                .map(|i| format!(">   supply_{i}: {{name: Supply {i}}}\n"))
                .collect();
            let note = fs::read_to_string(path)
                .unwrap()
                .replace("> trackers:\n", &format!("> trackers:\n{extra}"));
            shell.outside_change_of("Tournament.md", note.as_bytes(), |root| {
                root.app.trackers.rules.def("supply_79").is_some()
            });
            shell.capture_step("tracker-panel__supplies");
            let rows = shell.whole_rows("tracker-more-supply_");
            let menu = "More actions for Supply 79";
            shell.type_in("Find a tracker", "Supply 79");
            shell.choose_menu(menu, "Edit tracker…");
            shell.click("Save tracker");
            shell.expect_no_target("Clear tracker search", "Save clears the filter");
            shell.expect_focus(menu);
            let long =
                "The supplies that the caravan of the northern guild still owes to the party";
            shell.choose_menu(menu, "Edit tracker…");
            shell.type_text(long);
            shell.press("enter");
            let menu = format!("More actions for {long}");
            shell.expect_focus(&*menu);
            shell.expect_unclipped(&*menu);
            (panel, rows)
        },
    );
    assert!(sizes.narrow.0.width < sizes.desktop.0.width);
    assert_eq!(sizes.desktop.0.width, sizes.full_4k.0.width);
    for (smaller, larger) in [
        (sizes.minimum, sizes.narrow),
        (sizes.compact, sizes.desktop),
        (sizes.desktop, sizes.tall),
        (sizes.desktop, sizes.full_4k),
    ] {
        assert!(smaller.0.height < larger.0.height);
        assert!(
            smaller.1 > 0 && smaller.1 < larger.1,
            "{smaller:?} to {larger:?}"
        );
    }
}
