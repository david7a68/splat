//! The encounter tile (`Fights and groups`): what tonight's plan has left, and its acts.
use super::*;
use crate::encounter_run::{Command, Run};
use crate::encounters::Reveal;
use crate::fixtures::{GROUP_GOBLINS, GROUP_RIVALS, RUN};
use crate::gui::pages::sessions::tests::bad_fight_links;
use crate::gui::pages::sessions::with_plan;
use crate::gui::pages::timeline::tests::events as timeline_events;

const SHRINE: &str = "Shrine of Cinders";
const TILE: &str = "fights-and-groups";
const TALL: &str = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
        { "id": "fights-and-groups", "col": 0, "row": 0, "cols": 4, "rows": 12, "tabs": [
            { "id": "view", "kind": "encounters" }] } ] } ] }"#;
const OUTCOME: &str = "The cult fled through the crypt with the bell and two captives";

/// Tonight's session with a plan of two fights (each planned twice) and two groups, then each
/// fight played once to its end.
pub(super) fn tonight(name: &str, window: (f32, f32)) -> Shell {
    let mut shell = Shell::sized(name, Seed::Groups, window.0, window.1);
    crate::gui::pages::sessions::tests::new_session_on_page(&mut shell, "Ash on the Road");
    add_to_plan(
        &mut shell,
        &[RUN, RUN, SHRINE, SHRINE, GROUP_GOBLINS, GROUP_RIVALS],
    );
    for name in [RUN, SHRINE] {
        shell.update_and_notify(|root| {
            let campaign = root.app.campaigns.active_campaign().unwrap();
            let path = planned_path(root, name);
            root.app.encounters.run_path(&path, &campaign).unwrap();
            begin(root.app.encounters.run_mut().unwrap());
        });
        shell.update_and_notify(|root| {
            let run = root.app.encounters.run_mut().unwrap();
            run.apply(Command::End(OUTCOME.into())).unwrap();
        });
        shell.update_and_notify(|root| {
            let campaign = root.app.campaigns.active_campaign().unwrap();
            root.app.close_shown_run(&campaign);
        });
    }
    shell.click("DM screen");
    shell
}

fn begin(run: &mut Run) {
    for index in 0..run.state().participants.len() {
        let initiative = Some(20 - index as i64);
        run.apply(Command::Initiative(index, initiative)).unwrap();
    }
    run.apply(Command::Begin).unwrap();
}

fn add_to_plan(shell: &mut Shell, names: &[&str]) {
    shell.update_and_notify(|root| {
        for &name in names {
            root.app
                .sessions
                .add_saved_to_plan(Ok(format!("[[{name}]]")));
        }
    });
}

/// The rows of the encounter tile by their accessible names, from top to bottom.
fn rows(shell: &mut Shell) -> Vec<String> {
    let tile = tile_box(shell, TILE);
    let least = MIN_TARGET + Type::Small.line_px();
    let mut rows = Vec::new();
    crate::gui::kit::probe::for_each_target(|name, bounds| {
        let row = bounds.size.height >= least && bounds.size.height < tile.size.height;
        if row && tile.contains(&bounds.center()) && !name.starts_with("id:") {
            rows.push((bounds.top(), name.to_owned()));
        }
    });
    rows.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    rows.into_iter().map(|(_, name)| name).collect()
}

/// The link on the name of the row whose key has `key` (`fight-<name>`, `group-<name>`).
fn link_of(key: &str) -> String {
    let key = key.to_lowercase();
    let names = crate::gui::kit::probe::names().into_iter();
    let mut names = names.filter(|name| name.starts_with("id:screen-row-link-"));
    names.find(|name| name.contains(&key)).expect("the link")
}

fn in_fight(shell: &mut Shell) -> usize {
    shell.read_run(|run| run.state().participants.len())
}

fn road_tasks(shell: &mut Shell) -> usize {
    shell
        .texts()
        .into_iter()
        .filter(|(text, _)| text == "Watch the road.")
        .count()
}

fn check_plan_space(views: crate::gui::harness::Layout<(usize, gpui::Size<Pixels>)>) {
    assert!(
        views.compact.0 < views.desktop.0 && views.desktop.0 < views.full_4k.0,
        "{views:?}"
    );
    assert!(
        views.minimum.1.height < views.narrow.1.height
            && views.desktop.1.height < views.tall.1.height
    );
    assert!(
        views.compact.1.width < views.desktop.1.width
            && views.desktop.1.width < views.full_4k.1.width
    );
}

#[test]
fn a_bad_fight_link_leaves_the_group_and_rest_in_the_plan() {
    let views = crate::gui::harness::layouts("invalid-carry", Seed::Groups, |shell| {
        crate::gui::pages::sessions::tests::new_session_on_page(shell, "Ash on the Road");
        let more = "- [ ] Watch the road.\n".repeat(80);
        let note = format!(
            "## Plan for tonight\n\n- [[{SHRINE}]]\n- [[{GROUP_GOBLINS}]]\n- [ ] Short rest\n{more}"
        );
        load_note(shell, &note);
        shell.click("Events");
        let start = format!("Start fight: {SHRINE}");
        shell.expect_unclipped(&start);
        shell.click("Events");
        change_note_outside(shell, |_, text| bad_fight_links(text));
        shell.expect_contains("Planned fights are hidden.");
        shell.expect_contains("carried_fights");
        shell.expect_unclipped("Add a fight");
        shell.capture_layout("invalid-carry-closed");
        let closed = road_tasks(shell);
        shell.click("Events");
        shell.expect_no_target(&start, "bad carry links");
        shell.expect_contains("carried_fights");
        shell.expect_unclipped(&format!("More actions for {GROUP_GOBLINS}"));
        shell.expect_unclipped("More actions for Short rest");
        shell.capture_layout("invalid-carry-plan");
        let lines = road_tasks(shell);
        shell.click("DM screen");
        write_screen(shell, TALL);
        shell.expect_tile_text(TILE, "carried_fights", "a problem with the plan");
        shell.expect_unclipped("Open Session to check planned fights");
        shell.expect_unclipped(&format!("Read group: {GROUP_GOBLINS}"));
        shell.expect_no_target(&format!("Start fight for {SHRINE}"), "bad carry links");
        shell.capture_layout("invalid-carry-screen");
        let tile = tile_box(shell, TILE).size;
        change_note_outside(shell, |_, text| {
            text.replace("carried_fights: my notes\n", "")
        });
        shell.expect_unclipped(&format!("Start fight for {SHRINE}"));
        assert_eq!(tile_box(shell, TILE).size, tile);
        ((lines, tile), closed)
    });
    check_plan_space(views.map(|view| view.0));
    assert!(
        views.compact.1 < views.desktop.1 && views.desktop.1 < views.full_4k.1,
        "the warning leaves more road tasks in view at each larger size"
    );
}

#[test]
fn the_same_carry_warning_names_the_same_file_from_another_note() {
    use crate::gui::pages::sessions::tests::{
        external_sessions, new_session_on_page, session_file,
    };
    for outside in [false, true] {
        let mut shell = Shell::new("carry-warning-path", Seed::Groups);
        let folder = outside.then(|| external_sessions(&mut shell));
        new_session_on_page(&mut shell, "Ford");
        let id = shell.selected_session().unwrap();
        let file = session_file(&mut shell);
        assert!(
            folder
                .as_ref()
                .is_none_or(|folder| file.starts_with(folder.path()))
        );
        let warning = format!(
            "Check carried_fights in {}.",
            file.file_name().unwrap().to_str().unwrap()
        );
        load_note(
            &mut shell,
            "## Plan for tonight\n\n- [[Shrine of Cinders]]\n",
        );
        shell.play_shown(id);
        change_note_outside(&mut shell, |_, text| bad_fight_links(text));
        shell.click("Events");
        shell.expect_contains(&warning);
        new_session_on_page(&mut shell, "Landing");
        let landing = shell.selected_session().unwrap();
        assert_ne!(landing, id);
        shell.click("DM screen");
        write_screen(&mut shell, TALL);
        shell.update_and_notify(|root| root.app.sessions.open(landing));
        assert_eq!(shell.selected_session(), Some(landing));
        assert_eq!(shell.explicit_play(), Some(id));
        let scope = if outside { "external" } else { "campaign" };
        shell.capture_step(&format!("invalid-carry-path__{scope}"));
        shell.expect_tile_text(
            TILE,
            &warning,
            "a session file is relative to its own folder",
        );
    }
}

#[test]
fn a_repeated_fight_in_the_plan_and_on_the_screen() {
    let views = crate::gui::harness::layouts("repeated-fight", Seed::Groups, |shell| {
        crate::gui::pages::sessions::tests::new_session_on_page(shell, "Ash on the Road");
        let more = "- [ ] Watch the road.\n".repeat(80);
        let note = format!(
            "## Plan for tonight\n\n- [[{SHRINE}]] at dawn\n- [[{SHRINE}]] at dusk\n{more}"
        );
        load_note(shell, &note);
        shell.click("Events");
        shell.capture_layout("repeated-fight-plan");
        let [first, second] =
            [1, 2].map(|nth| shell.expect_unclipped(&format!("Start fight: {nth} · {SHRINE}")));
        assert!(first.bottom() <= second.top());
        let lines = road_tasks(shell);
        shell.click("DM screen");
        write_screen(shell, TALL);
        shell.capture_layout("repeated-fight-screen");
        let tile = tile_box(shell, TILE);
        let [first, second] = [1, 2].map(|nth| format!("Start fight for {nth} · {SHRINE}"));
        shell.expect_unclipped(&first);
        shell.expect_unclipped(&second);
        shell.click(&second);
        assert_eq!(shell.page(), Page::Run);
        shell.click("DM screen");
        shell.expect_unclipped(&first);
        shell.expect_unclipped(&format!("Back to setup for 2 · {SHRINE}"));
        shell.click("Session");
        let moved =
            format!("## Plan for tonight\n\n- [[{SHRINE}]] at dusk\n- [[{SHRINE}]] at dawn\n");
        load_note(shell, &moved);
        shell.expect_unclipped(&format!("Back to setup: 1 · {SHRINE}"));
        shell.expect_unclipped(&format!("Start fight: 2 · {SHRINE}"));
        load_note(shell, &moved.replace("at dusk", "at noon"));
        for nth in [1, 2] {
            shell.expect_unclipped(&format!("Start fight: {nth} · {SHRINE}"));
        }
        (lines, tile.size)
    });
    check_plan_space(views);
}

#[test]
fn the_encounter_tile_reads_and_starts_what_the_plan_has_left() {
    let mut shell = tonight("screen-encounters", SIZES[1]);
    let planned = [
        format!("Read last fight: {SHRINE}"),
        format!("Read encounter: {RUN}"),
        format!("Read encounter: {SHRINE}"),
        format!("Read group: {GROUP_GOBLINS}"),
        format!("Read group: {GROUP_RIVALS}"),
        format!("Read fight: {RUN}"),
    ];
    assert_eq!(rows(&mut shell), planned, "in the plan's order");
    let result = format!("{OUTCOME} · Round 1");
    shell.expect_tile_text(TILE, &result, "the last fight's result");
    for act in ["Continue fight", "Start fight"] {
        shell.expect_unclipped(&format!("{act} for {SHRINE}"));
    }
    shell.expect_unclipped(&format!("Resume fight for {RUN}"));
    shell.capture("screen-encounters__01-rows__1920x1080");
    let plan_read = |shell: &mut Shell| {
        shell.update_unsettled(|root, _, _| {
            let index = root.app.lookup.index();
            let played = root.app.sessions.gv_played().unwrap();
            let rows = with_plan(root, |sessions, _, book, plan| {
                sessions.plan_rows(played, book, plan.files(), index.as_deref())
            });
            rows.unwrap().ok().unwrap()
        })
    };
    let before = plan_read(&mut shell);
    for _ in 0..2 {
        shell.display_frame(std::time::Duration::from_millis(16));
    }
    let same = std::rc::Rc::ptr_eq(&before, &plan_read(&mut shell));
    assert!(same, "an unchanged frame reads no plan");

    // A name or a row reads here. It starts nothing.
    shell.press("alt-5 down down down down enter");
    shell.expect_entry(GROUP_GOBLINS, "Enter reads the group");
    let link = link_of("continue-");
    shell.click(&link);
    shell.expect_entry(SHRINE, "the name reads the encounter");
    let link = link_of(&format!("fight-{RUN}"));
    shell.click(&link);
    shell.expect_entry(RUN, "a planned fight too");
    let difficulty = shell.read_app(|app| {
        let fights = app.encounters.plan_fights();
        let mut fights = fights.iter().filter(|fight| fight.name == RUN);
        fights.next().unwrap().difficulty.form().unwrap()
    });
    for words in ["Enemies", "AC", "HP", "Difficulty:", &difficulty] {
        shell.expect_tile_text("lookup", words, "Lookup shows what the fight starts with");
    }
    assert_eq!(shell.page(), Page::Screen);
    assert!(!shell.read_app(|app| app.encounters.has_run()));
    shell.click(&format!("Edit group for {GROUP_GOBLINS}"));
    assert_eq!(shell.page(), Page::Encounters);
    shell.expect_unclipped("Group name");
    shell.click_through(&["Back to session", "DM screen"]);

    shell.update_and_notify(|root| {
        let path = planned_path(root, SHRINE);
        let campaign = root.app.campaigns.active_campaign().unwrap();
        let page = &mut root.app.encounters;
        page.list_act(crate::encounters::ListAction::Edit(path), &campaign);
        page.set_count("actor_cultist_1", &Ok(3));
        page.back();
    });
    shell.settle();
    let why = "the roster that Start uses";
    shell.expect_tile_text(TILE, "Draft · XP 800 · Low · 4 × Ember Cultist", why);
    shell.press("alt-5 down down down tab tab enter");
    let open = shell.read_run(|run| run.name.clone());
    assert_eq!((shell.page(), &*open), (Page::Run, SHRINE), "Start fight");
    shell.click("DM screen");
    assert_eq!(rows(&mut shell), planned, "the rows stay with a run open");
    shell.expect_unclipped(&format!("Back to setup for {SHRINE}"));
    let blocked = shell.update(|root, _, _| {
        with_plan(root, |_, _, _, plan| plan.blocked.map(str::to_owned)).flatten()
    });
    let blocked = blocked.expect("why no fight can start");
    shell.press("alt-5 down tab tab enter");
    assert_eq!(shell.page(), Page::Screen, "a blocked fight starts nothing");
    assert!(footer_words(&mut shell).contains(&blocked), "and says why");
    // While the tile has the room, no second line is cut: not beside a blocked button with its
    // icon, and not a long outcome.
    write_screen(&mut shell, TALL);
    shell.press("alt-1");
    let sizes = [
        crate::gui::WINDOW_MIN_SIZE,
        (960., 1080.),
        crate::gui::WINDOW_SIZE,
        (1920., 1080.),
        (1920., 2160.),
        (3840., 2160.),
    ];
    let [minimum, narrow, compact, desktop, tall, full] = sizes.map(|(width, height)| {
        shell.resize(width, height);
        shell.capture_layout("screen-fight-details");
        tile_box(&mut shell, TILE).size
    });
    assert!(minimum.height < narrow.height && desktop.height < tall.height);
    assert!(compact.width < desktop.width && desktop.width < full.width);
    shell.screen_reader();
    let mut taken = Vec::new();
    for width in (1200..=1920).step_by(40) {
        shell.resize(width as f32, 800.);
        let tile = tile_box(&mut shell, TILE);
        let texts = shell.texts().into_iter();
        let second =
            |(text, at): &(String, _)| tile.contains(&Bounds::center(at)) && text.contains(" · ");
        let lines: Vec<_> = texts.filter(second).collect();
        assert_eq!(lines.len(), planned.len(), "{lines:?}");
        if width == 1200 {
            for name in &planned {
                let row = shell.expect_unclipped(name.as_str());
                let (detail, at) = lines
                    .iter()
                    .find(|(_, at)| row.contains(&at.center()))
                    .unwrap();
                assert_eq!(
                    shell.accessible("Button", name)["description"],
                    *detail,
                    "{name}"
                );
                let count = shell.update(|_, window, _| {
                    crate::gui::kit::measure::plain_lines(
                        window,
                        Type::Small,
                        detail,
                        at.size.width,
                    )
                });
                assert!(
                    at.size.height >= Type::Small.line_px() * count as f32,
                    "{detail} in {at:?}"
                );
            }
        }
        for (text, at) in lines {
            let whole = shell
                .update(|_, window, _| crate::gui::kit::measure::width(window, Type::Small, &text));
            let two = at.size.height >= Type::Small.line_px() * 2.;
            assert!(two || whole <= at.size.width, "{width}: {text} in {at:?}");
            taken.push(two);
        }
        if width == 1200 {
            shell.capture("screen-encounters__02-two-lines__1200x800");
            let focus = |shell: &mut Shell, capture: &str| {
                let rivals = &planned[4];
                shell.press("alt-1 down down down down down");
                shell.expect_accessible_focus(rivals);
                shell.capture_step(capture);
                let row = shell.expect_unclipped(rivals.as_str());
                let detail = shell.accessible("Button", rivals);
                let detail = detail["description"].as_str().expect("the roster");
                assert!(detail.ends_with("2 × Cinder Wolf"), "{detail}");
                shell
                    .texts()
                    .into_iter()
                    .any(|(text, at)| text == detail && !row.contains(&at.center()))
            };
            assert!(
                !focus(&mut shell, "screen-encounters__03-row-focus"),
                "the roster fits"
            );
            let low = TALL.replace(r#""rows": 12"#, r#""rows": 3"#);
            write_screen(&mut shell, &low);
            assert!(
                focus(&mut shell, "screen-encounters__04-roster"),
                "show the cut roster"
            );
            write_screen(&mut shell, TALL);
            shell.press("alt-1");
        }
    }
    assert!(taken.contains(&true) && taken.contains(&false));

    // The open fight has one line, with its round and the way back. A second plan of its encounter
    // stays a plan to the results.
    add_to_plan(&mut shell, &[SHRINE]);
    for step in ["setup", "fight", "results"] {
        shell.update_and_notify(|root| {
            let run = root.app.encounters.run_mut().unwrap();
            match step {
                "fight" => begin(run),
                "results" => run.apply(Command::End(OUTCOME.into())).unwrap(),
                _ => {}
            }
        });
        let (back, pending) = if step == "setup" {
            ("1 · ", "2 · ")
        } else {
            ("", "")
        };
        shell.expect_unclipped(&format!("Back to {step} for {back}{SHRINE}"));
        shell.expect_unclipped(&format!("Start fight for {pending}{SHRINE}"));
        shell.expect_tile_text(TILE, "Low · 4 × Ember Cultist", step);
    }

    // With no line left, the fights of the evening stay, the latest first.
    change_note_outside(&mut shell, |_, file| {
        file.replace("[[", "").replace("]]", "")
    });
    let fights = [SHRINE, SHRINE, RUN].map(|name| format!("Read fight: {name}"));
    assert_eq!(rows(&mut shell), fights, "the open one first");
}

/// The DM goes back to an older fight while a newer one waits.
#[test]
fn the_open_fight_stands_over_a_newer_paused_one() {
    let mut shell = Shell::sized("screen-open-first", Seed::Groups, 1200., 800.);
    crate::gui::pages::sessions::tests::new_session_on_page(&mut shell, "Ash on the Road");
    let fight = |shell: &mut Shell| {
        crate::gui::pages::run::tests_open::start(shell, "Encounters/Shrine of Cinders.md");
        shell.update_and_notify(|root| begin(root.app.encounters.run_mut().unwrap()));
        let path = shell.read_run(|run| run.path().unwrap().to_owned());
        pause(shell);
        path
    };
    let older = fight(&mut shell);
    fight(&mut shell);
    shell.update_and_notify(|root| {
        let campaign = root.app.campaigns.active_campaign().unwrap();
        root.app.encounters.open_saved_run(&older, &campaign);
    });
    shell.click("DM screen");
    let [open, paused] = ["Back to fight", "Resume fight"].map(|act| {
        let act = shell.expect_unclipped(&format!("{act} for {SHRINE}"));
        act.top()
    });
    assert!(open < paused, "{open:?} {paused:?}");
}

/// From where the DM can start a fight on the DM screen: three acts of the tile, the bar, its menu
/// and a reader in Lookup.
const WAYS: [&str; 6] = ["Continue", "Start", "Resume", "bar", "menu", "Lookup"];

pub(super) fn fight_by(shell: &mut Shell, way: &str) {
    match way {
        "bar" => shell.click("id:play-resume"),
        "menu" => {
            shell.click("More actions for this session");
            let resume = shell.target_starting("Resume fight · ");
            shell.click(&*resume);
        }
        "Lookup" => {
            let wolf = crate::fixtures::module_entry_id("cinder_wolf");
            shell.update_and_notify(|root| root.app.lookup.open_id(wolf));
            shell.settle();
            shell.click("Start a fight with Cinder Wolf");
        }
        act => {
            let press = shell.target_starting(&format!("{act} fight for "));
            shell.click(&*press);
        }
    }
}

/// Only the fight of the plan is paused, so the bar resumes it.
pub(super) fn one_paused(shell: &mut Shell) {
    shell.update_and_notify(|root| {
        let runs = root.app.encounters.saved_runs();
        let mut runs = runs.iter();
        let other = runs.find(|run| run.encounter == crate::fixtures::RUN_ARENA);
        fs::remove_file(&other.unwrap().path).unwrap();
        read_fights(&mut root.app);
    });
}

fn pause(shell: &mut Shell) {
    shell.update_and_notify(|root| {
        let campaign = root.app.campaigns.active_campaign().unwrap();
        root.app.close_shown_run(&campaign);
    });
    shell.click("DM screen");
}

/// The DM writes in Notes beside a fight and comes back to the grid. Its log takes the next words,
/// and each tile stands as it did before the fight.
#[test]
fn the_log_goes_on_from_the_notes_of_a_fight() {
    let write_in_fight = |shell: &mut Shell| {
        shell.click(&format!("Start fight for {SHRINE}"));
        shell.update_and_notify(|root| begin(root.app.encounters.run_mut().unwrap()));
        shell.press("ctrl-j");
        shell.type_text("The key is brass.");
        shell.click_through(&["Fight menu", "Pause fight"]);
        assert_eq!(shell.page(), Page::Screen);
    };
    let logs = crate::gui::harness::layouts("screen-log-after-fight", Seed::Groups, |shell| {
        crate::gui::pages::sessions::tests::new_session_on_page(shell, "Ash on the Road");
        load_note(shell, "## What happened\n\nThe ropes were cut.\n");
        add_to_plan(shell, &[SHRINE]);
        shell.click("DM screen");
        let tiles = ["party", TILE, "current-scene", "what-happened", "lookup"];
        let places = |shell: &mut Shell| tiles.map(|id| tile_box(shell, id));
        shell.press("alt-1");
        let before = places(shell);
        write_in_fight(shell);
        shell.capture_layout("screen-after-fight");
        let resume = format!("Resume fight for {SHRINE}");
        let button = shell.expect_unclipped(in_table(TILE, &resume));
        let distance = button.left() - tile_box(shell, TILE).left();
        let section = words_in(shell, "current-scene");
        assert_eq!(places(shell), before, "each tile is in its place");
        assert!(!shell.notes_open(), "the grid has the log");
        shell.expect_tile_focus("what-happened", "the caret goes on in the log");
        shell.type_text("It turns.");
        let now = note_words(shell);
        let words = crate::sessions::section_text(&now, "What happened").unwrap();
        let lines: Vec<_> = words.split_whitespace().collect();
        let all = "The ropes were cut. The key is brass. It turns.";
        assert_eq!(lines.join(" "), all, "no word is lost");
        shell.press("ctrl-j");
        assert!(tile_has_keyboard(shell, TILE) || tile_has_keyboard(shell, "party"));

        // The panel waits for the page that has no log. A panel that the DM closed does not come.
        let resume = shell.target_starting("Resume fight for ");
        shell.click(&*resume);
        assert!(shell.notes_open(), "Notes is beside the fight again");
        shell.press("ctrl-j");
        assert!(!shell.notes_open());
        shell.click_through(&["DM screen", "id:run-strip-back"]);
        assert!(!shell.notes_open(), "it stays closed");
        (before[3].size, section, distance)
    });
    let logs = logs.map(|(size, section, distance)| {
        assert!(
            *distance <= crate::gui::theme::READER_MEASURE,
            "Resume must stay beside its short fight. It is {distance:?} from the tile edge."
        );
        assert!(
            section.contains(SHRINE),
            "the next section is tonight’s plan: {section}"
        );
        assert!(!section.contains("The key is brass."), "{section}");
        *size
    });
    assert!(logs.compact.width < logs.desktop.width && logs.desktop.width < logs.full_4k.width);
    assert!(logs.minimum.height < logs.narrow.height && logs.desktop.height < logs.tall.height);

    // Starting play saves the default section, even before the log has its first words.
    let mut shell = Shell::new("screen-empty-log", Seed::Groups);
    crate::gui::pages::sessions::tests::new_session_on_page(&mut shell, "Ash on the Road");
    load_note(&mut shell, "## What happened\n\n");
    add_to_plan(&mut shell, &[SHRINE]);
    shell.click("DM screen");
    write_in_fight(&mut shell);
    shell.expect_tile_text("what-happened", "The key is brass.", "the first words");
    shell.capture_step("screen-first-log__03-started-empty");
    shell.expect_tile_text("current-scene", SHRINE, "the plan beside the new log");

    // The log can be the only section or one that the DM chose.
    let mut shell = Shell::new("screen-first-log", Seed::Groups);
    crate::gui::pages::sessions::tests::new_session_on_page(&mut shell, "Harbor");
    load_note(&mut shell, "## What happened\n\nThe ropes were cut.\n");
    shell.click("DM screen");
    let own = |shell: &mut Shell| {
        shell.expect_tile_text("what-happened", "The ropes were cut.", "the log");
        shell.expect_tile_text(
            "current-scene",
            "The What happened tile has these words.",
            "one copy",
        );
        assert!(!words_in(shell, "current-scene").contains("The ropes were cut."));
    };
    own(&mut shell);
    shell.capture_step("screen-first-log__01-only");
    load_note(
        &mut shell,
        "## What happened\n\nThe ropes were cut.\n\n## The gate\n\nFind the key.\n",
    );
    shell.expect_tile_text("current-scene", "Find the key.", "the next section");
    let arrange = |shell: &mut Shell, shot: &str| {
        shell.click("Arrange");
        shell.capture_step(shot);
        shell.expect_tile_text("what-happened", "The ropes were cut.", "the log in Arrange");
        let shown = words_in(shell, "current-scene");
        shell.click("Done");
        shown
    };
    let plan = arrange(&mut shell, "screen-first-log__04-arrange-plan");
    shell.expect_tile_text("current-scene", "Find the key.", "the plan after Done");
    shell.press("ctrl-shift-pageup");
    own(&mut shell);
    shell.capture_step("screen-first-log__02-chosen");
    let chosen = arrange(&mut shell, "screen-first-log__05-arrange-log");
    own(&mut shell);
    assert!(
        plan.contains("Find the key."),
        "the plan in Arrange: {plan}"
    );
    assert!(
        chosen.contains("The What happened tile has these words."),
        "the chosen log in Arrange: {chosen}"
    );
    for section in [plan, chosen] {
        assert!(
            !section.contains("The ropes were cut."),
            "one copy: {section}"
        );
    }
}

/// The table of a fight that starts on the DM screen: from where, by the state of play. The
/// session of the screen goes in play with it, at the section of the screen. When one of the two
/// cannot start, neither does, and the footer says why.
#[test]
fn a_fight_from_the_screen_takes_its_session_in_play() {
    const NAME: &str = "screen-fight-plays";
    let started = "Play of “Session 1: Ash on the Road” started.";
    let earlier = "Play this session to write here.";
    let now = |shell: &mut Shell| (shell.page(), shell.explicit_play());
    for (at, way) in WAYS.into_iter().enumerate() {
        let name = format!("{NAME}-{at}");
        let mut shell = tonight(&name, SIZES[usize::from(way != "menu")]);
        if way == "bar" {
            // A line for one more fight than the evening has.
            add_to_plan(&mut shell, &[RUN]);
        }
        change_note_outside(&mut shell, |_, file| {
            file.replacen(
                "## What happened\n",
                "## What happened\n\nThe ropes were cut.\n",
                1,
            )
        });
        one_paused(&mut shell);
        let session = shell.selected_session();
        let path = session_file(&mut shell);
        // Session 1 waits after a restart, and a sync brought a newer one.
        let (newer, other) = synced_session(&mut shell);
        let mut shell = shell.reopen(&name);
        let look = |shell: &mut Shell| {
            shell.update_and_notify(|root| root.app.sessions.open(newer));
            shell.click("DM screen");
        };
        look(&mut shell);
        shell.expect_contains("The ropes were cut.");
        let (away, twin) = (path.with_extension("away"), path.with_file_name("Twin.md"));
        let gone = "Splat cannot find this note.";
        if at == 0 {
            // The tiles have read the file that goes, and the Session page has the other note.
            fs::rename(&path, &away).unwrap();
            shell.refresh_sessions();
            shell.expect_painted("The session note is missing", "the tiles");
            shell.expect_absent("The ropes were cut.", "a file that is gone has no words");
            shell.expect_no_target("Open note", "no words, no way to them");
            shell.click("id:play-repair");
            let shown = (shell.page(), shell.selected_session());
            assert_eq!(shown, (Page::Sessions, session), "not the other note");
            shell.expect_contains(gone);
            shell.expect_contains("then press F5");
            shell.expect_unclipped("Open folder");
            shell.expect_unclipped("Back to DM screen");
            shell.capture("screen-fight-plays__04-open-session__1920x1080");
            shell.click("Back to DM screen");
            fs::rename(&away, &path).unwrap();
            shell.press("f5");
            shell.expect_words("The ropes were cut.");
        }

        // Splat reads no session file while a form is open: the press finds what a sync did.
        shell.click("Session");
        shell.press("ctrl-n");
        shell.type_in("Session title", "The mill");
        shell.click("DM screen");
        let refuses = |shell: &mut Shell, why: &str| {
            let waits = play_places(shell);
            assert!(waits[0].is_none() && waits[1].is_some());
            fight_by(shell, way);
            assert_eq!(shell.page(), Page::Screen, "{way}: {why}");
            assert_eq!(play_places(shell), waits, "{way}: {why}");
            assert!(
                !shell.read_app(|app| app.encounters.has_run()),
                "{way}: {why}"
            );
            let says = footer_words(shell);
            assert!(says.contains(why), "{way}: {says}");
            let form = shell.read_app(|app| app.sessions.gv_form_open());
            assert!(form, "{way}: {why}");
        };
        fs::rename(&path, &away).unwrap();
        refuses(&mut shell, &format!("The fight did not start. {gone}"));
        shell.expect_painted(gone, "the bar says why too");
        shell.expect_tile_text(TILE, "The session note is missing", "and the tile");
        if way == "Resume" {
            shell.capture("screen-fight-plays__02-missing__1920x1080");
        }
        fs::rename(&away, &path).unwrap();
        shell.refresh_sessions();
        shell.expect_contains("The ropes were cut.");
        fs::copy(&path, &twin).unwrap();
        refuses(&mut shell, "Two files claim this session");
        if way == "Resume" {
            shell.capture("screen-fight-plays__03-two-files__1920x1080");
        }
        fs::remove_file(&twin).unwrap();
        shell.refresh_sessions();
        if ["Resume", "bar", "menu"].contains(&way) {
            let run = shell.read_app(|app| app.encounters.paused_run().unwrap().path.clone());
            let bytes = fs::read(&run).unwrap();
            fs::remove_file(&run).unwrap();
            refuses(&mut shell, "Splat cannot find");
            fs::write(&run, bytes).unwrap();
            shell.update_and_notify(|root| read_fights(&mut root.app));
        }

        // The other session is open in Prep, and the DM looks at a later section of this one.
        look(&mut shell);
        shell.choose_menu("Sections", "Open threads");
        shell.press("alt-3 enter");
        assert!(footer_words(&mut shell).contains(earlier));
        fight_by(&mut shell, way);
        assert_eq!(now(&mut shell), (Page::Run, session), "{way}");
        shell.expect_words(started);
        if way == "Lookup" {
            shell.capture("screen-fight-plays__01-run__1920x1080");
        }
        let place = shell.read_app(|app| app.sessions.live_place()?.section.clone());
        let place = place.map(|section| section.words);
        assert_eq!(
            place.as_deref(),
            Some("Open threads"),
            "{way}: saved at once"
        );
        shell.update_and_notify(|root| {
            let run = root.app.encounters.run_mut().unwrap();
            if matches!(run.state().phase, crate::encounter_run::Phase::Setup) {
                begin(run);
            }
        });
        let owner = shell.read_app(|app| {
            let run = app.encounters.run().unwrap().id();
            app.timeline.run_session(run)
        });
        assert_eq!(owner, session, "{way}: the session of the fight");
        shell.click("DM screen");
        shell.expect_absent(started, "the line ends with the page");
        shell.expect_absent(earlier, "and the refusal before it");
        assert_eq!(shell.section_title(), "Open threads", "the look stays");
        if ["bar", "menu", "Lookup"].contains(&way) {
            pause(&mut shell);
            if way == "bar" {
                // The fight of tonight comes first, and its plan line can start one more.
                assert_eq!(rows(&mut shell)[0], format!("Read fight: {RUN}"));
                shell.expect_unclipped(&format!("Resume fight for {RUN}"));
                shell.expect_unclipped(&format!("Start fight for {RUN}"));
                shell.capture("screen-fight-plays__07-paused__1920x1080");
            }
            fight_by(&mut shell, way);
            assert_eq!(now(&mut shell), (Page::Run, session), "{way} in play");
            shell.expect_absent(started, "play goes on");
            if way == "bar" {
                // The fight goes on in a second session: the bar and the tile both have it there.
                pause(&mut shell);
                shell.click("End play");
                crate::gui::pages::sessions::tests::new_session_on_page(&mut shell, "The ford");
                shell.click_through(&["Play session", "DM screen"]);
                add_to_plan(&mut shell, &[RUN]);
                let second = shell.explicit_play();
                assert_ne!(second, session);
                shell.expect_no_target("id:play-resume", "a fight of another evening");
                fight_by(&mut shell, "Resume");
                shell.update_and_notify(|root| {
                    root.app.encounters.run_mut().unwrap().next_turn();
                });
                let run = shell.read_run(|run| run.id());
                let owner = shell.read_app(|app| app.timeline.run_session(run));
                assert_eq!(owner, session, "it started in the first session");
                assert!(shell.read_app(|app| app.timeline.run_is_in(run, second)));
                shell.click("Fight menu");
                shell.expect_contains("The ford");
                shell.capture_step("screen-fight-plays__08-later-session");
                shell.press("escape");
                pause(&mut shell);
                assert_eq!(rows(&mut shell)[0], format!("Read fight: {RUN}"));
                shell.expect_unclipped(&format!("Resume fight for {RUN}"));
                fight_by(&mut shell, way);
                assert_eq!(now(&mut shell), (Page::Run, second), "the bar too");
            }
        }
        if at == 0 {
            // In play there is no offer to resume, and the page still names the session.
            shell.click("Session");
            shell.update_and_notify(|root| root.app.sessions.open(newer));
            fs::rename(&path, &away).unwrap();
            for only in [false, true] {
                if only {
                    fs::remove_file(&other).unwrap();
                }
                shell.refresh_sessions();
                if !only {
                    shell.click("id:run-strip-back");
                    shell.press("ctrl-j");
                    shell.expect_unclipped("id:notes-panel-sessions");
                    shell.capture_step("screen-fight-plays__09-panel");
                    shell.click("id:notes-panel-sessions");
                    assert_eq!(shell.selected_session(), session, "the fight's note");
                    shell.expect_contains("then press F5");
                    shell.update_and_notify(|root| root.app.sessions.open(newer));
                }
                shell.click("DM screen");
                shell.expect_unclipped("id:play-repair");
                let links = crate::gui::kit::probe::find_all("Open Session");
                assert_eq!(links.len(), 1, "one route for the missing session");
                shell.click("Open Session");
                let shown = (shell.page(), shell.selected_session());
                assert_eq!(shown, (Page::Sessions, session), "in play too");
                let lost = "Splat cannot find the note of “Session 1: Ash on the Road”.";
                shell.expect_contains(lost);
                shell.expect_contains("then press F5");
                shell.expect_unclipped("Open folder");
                shell.expect_unclipped("Back to DM screen");
                shell.capture(match only {
                    false => "screen-fight-plays__05-in-play__1920x1080",
                    true => "screen-fight-plays__06-only-session__1920x1080",
                });
                shell.click("id:session-actions-button");
                shell.expect_unclipped(Query::menu("New session…"));
                shell.press("escape");
            }
        }
    }

    let mut shell = Shell::sized(NAME, Seed::Groups, SIZES[1].0, SIZES[1].1);
    one_paused(&mut shell);
    shell.click("DM screen");
    for way in ["bar", "Lookup"] {
        fight_by(&mut shell, way);
        assert_eq!(now(&mut shell), (Page::Run, None), "{way} with no session");
        shell.expect_absent("Play of “", "no play starts");
        pause(&mut shell);
    }
}

#[test]
fn a_missing_session_has_one_way_to_repair_and_return() {
    let size = crate::gui::harness::layouts("screen-session-away", Seed::Campaign, |shell| {
        harbour(shell);
        let played = shell.explicit_play().unwrap();
        let file = session_file(shell);
        let away = file.with_extension("away");
        let (newer, _) = synced_session(shell);
        shell.click("Session");
        shell.update_and_notify(|root| root.app.sessions.open(newer));
        fs::rename(&file, &away).unwrap();
        shell.refresh_sessions();
        shell.click("DM screen");
        shell.expect_unclipped("id:play-repair");
        assert_eq!(crate::gui::kit::probe::find_all("Open Session").len(), 1);
        let space = tile_box(shell, "what-happened").size;
        shell.capture_layout("screen-session-away");
        assert_eq!(shell.selected_session(), Some(newer));
        shell.click("Open Session");
        assert_eq!(shell.selected_session(), Some(played));
        shell.expect_contains("The harbour");
        let folder = shell.expect_unclipped("Open folder");
        shell.expect_unclipped("Back to DM screen");
        shell.capture_layout("screen-session-restore");
        let message = shell
            .text_bounds(|s| s.starts_with("Splat cannot find the note of"))
            .unwrap();
        let advice = shell.text_bounds(|s| s.contains("then press F5")).unwrap();
        assert_eq!(advice.left(), message.left());
        // A Link extends the hit area by XS on each side of the words.
        assert_eq!(folder.left() + XS, message.left());
        shell.hint_at(
            folder.center(),
            &file.parent().unwrap().display().to_string(),
        );
        shell.click("Back to DM screen");
        assert_eq!(shell.page(), Page::Screen);

        // The same choice in Notes replaces the one under the bar.
        shell.update_and_notify(|root| root.app.sessions.open(newer));
        shell.press("ctrl-j");
        shell.expect_unclipped("id:notes-panel-sessions");
        assert_eq!(crate::gui::kit::probe::find_all("Open Session").len(), 1);
        shell.capture_layout("screen-session-panel");
        shell.click("id:notes-panel-sessions");
        assert_eq!(shell.selected_session(), Some(played), "the missing note");
        assert!(!shell.notes_open());
        shell.expect_contains("then press F5");

        let repair = "Restore the note in “Sessions”, then press F5.";
        let replies = |shell: &mut Shell| {
            shell
                .texts()
                .iter()
                .filter(|(words, _)| words.contains(repair))
                .count()
        };
        assert_eq!(replies(shell), 1, "the page itself");
        let notes = shell.expect_unclipped("id:nav-notes");
        shell.hint_at(notes.center(), repair);
        assert_eq!(replies(shell), 2, "the Notes hint agrees with the page");
        shell.hint_at(
            folder.center(),
            &file.parent().unwrap().display().to_string(),
        );
        shell.press("ctrl-j");
        assert_eq!(replies(shell), 2, "Ctrl+J names the same repair");
        shell.expect_absent("Choose a session to play", "play is still in progress");
        assert_eq!(shell.selected_session(), Some(played));
        assert_eq!(
            shell.read_app(|app| app.sessions.explicit_play()),
            Some(played)
        );
        shell.expect_unclipped("Open folder");
        shell.expect_unclipped("Back to DM screen");
        shell.capture_layout("screen-session-notes-away");
        space
    });
    assert!(size.minimum.height < size.narrow.height && size.desktop.height < size.tall.height);
    assert!(size.compact.width < size.desktop.width && size.desktop.width < size.full_4k.width);
}

#[test]
fn a_fight_asks_before_reopening_a_past_session() {
    for way in WAYS {
        let name = format!("screen-fight-past-{way}");
        let size = if way == "bar" {
            SIZES[1]
        } else {
            crate::gui::WINDOW_MIN_SIZE
        };
        let mut shell = tonight(&name, size);
        one_paused(&mut shell);
        shell.click("End play");
        let session = shell.selected_session();
        let path = session_file(&mut shell);
        change_note_outside(&mut shell, |_, file| {
            let date = file
                .lines()
                .find(|s| s.starts_with("session_date:"))
                .unwrap();
            file.replacen(date, "session_date: 2025-12-24", 1)
        });
        let before = fs::read(&path).unwrap();
        shell.click("DM screen");
        let events = timeline_events(&mut shell);
        fight_by(&mut shell, way);
        assert_eq!(shell.page(), Page::Screen, "{way} must wait before opening");
        shell.expect_contains("2025-12-24");
        shell.expect_unclipped("Play again");
        shell.expect_unclipped("id:fight-session-new");
        shell.expect_focus("id:fight-session-cancel");
        if way == "Start" {
            shell.capture_step("screen-fight-past__01-ask");
        }
        shell.press("escape");
        assert_eq!(play_places(&mut shell), [None, None]);
        assert!(!shell.read_app(|app| app.encounters.has_run()));
        assert_eq!(timeline_events(&mut shell), events, "{way} adds no event");
        assert_eq!(fs::read(&path).unwrap(), before);
        if way == "Start" {
            fight_by(&mut shell, way);
            shell.click("id:fight-session-new");
            shell.expect_focus("Session title");
            assert_eq!(play_places(&mut shell), [None, None]);
            assert_eq!(timeline_events(&mut shell), events);
            assert_eq!(fs::read(&path).unwrap(), before);
            shell.press("escape");
            shell.click("DM screen");

            // The planned fight can change while the question is open.
            fight_by(&mut shell, way);
            shell.expect_focus("id:fight-session-cancel");
            let bad = bad_fight_links(std::str::from_utf8(&before).unwrap());
            fs::write(&path, &bad).unwrap();
            shell.click("Play again");
            assert_eq!(
                shell.page(),
                Page::Screen,
                "check the plan after the answer"
            );
            assert_eq!(play_places(&mut shell), [None, None]);
            assert!(!shell.read_app(|app| app.encounters.has_run()));
            shell.expect_contains("carried_fights");
            assert_eq!(timeline_events(&mut shell), events);
            assert_eq!(fs::read_to_string(&path).unwrap(), bad);
            fs::write(&path, &before).unwrap();
            shell.update_and_notify(|root| root.app.sessions.check_files());
        }
        fight_by(&mut shell, way);
        shell.click("Play again");
        assert_eq!(
            (shell.page(), shell.explicit_play()),
            (Page::Run, session),
            "{way}"
        );
    }
}

/// Continue fight asks the Timeline. While the Timeline cannot answer, the fight stays ended and
/// no play starts.
#[test]
fn a_fight_that_stays_ended_starts_no_play() {
    let mut shell = tonight("screen-fight-ended", SIZES[1]);
    let session = shell.selected_session();
    fight_by(&mut shell, "Continue");
    let fight = shell.read_run(Run::id);
    let file = shell.read_app(|app| app.timeline.path().unwrap().to_owned());
    let result = || {
        let text = fs::read_to_string(&file).unwrap();
        let events = crate::timeline::formats::read_file(&text, None)
            .unwrap()
            .events;
        events
            .into_iter()
            .find(|event| event.run == Some(fight))
            .unwrap()
            .result
    };
    shell.update_app(|app| app.timeline.save());
    assert_eq!(result(), "Round 1", "Continue replaces the saved outcome");
    shell.update_and_notify(|root| {
        let run = root.app.encounters.run_mut().unwrap();
        while run.state().round < 2 {
            run.next_turn();
        }
        run.apply(Command::End("Party won".into())).unwrap();
    });
    shell.settle();
    pause(&mut shell);
    assert_eq!(result(), "Party won, round 2");
    shell.click_through(&["End play", "DM screen"]);
    let text = fs::read_to_string(&file).unwrap();
    shell.update_app(|app| {
        let id = app.timeline.events()[0].id.clone();
        let words = "The cult fled.";
        app.timeline
            .edit_event(&id, |event| event.notes = words.into());
    });
    fs::write(&file, format!("{text}\nA line of another app.\n")).unwrap();
    let why = "Settle it on the Timeline page";
    for when in ["the press finds the change", "the tile knows it"] {
        shell.click_through(&["Session", "DM screen"]);
        shell.expect_absent(why, "no answer from before");
        if when == "the tile knows it" {
            let press = shell.target_starting("Continue fight for ");
            let at = shell.expect_unclipped(&*press).center();
            shell.hint_at(at, why);
        }
        fight_by(&mut shell, "Continue");
        assert_eq!(shell.page(), Page::Screen, "{when}");
        assert!(!shell.read_app(|app| app.encounters.has_run()), "{when}");
        let no_row = |app: &crate::Splat| matches!(app.encounters.reveal, Some(Reveal::NoRow));
        assert!(!shell.read_app(no_row), "{when}: the list keeps its row");
        assert_eq!(play_places(&mut shell), [None, None], "{when}");
        let says = footer_words(&mut shell);
        assert!(says.contains(why), "{when}: {says}");
    }
    shell.capture("screen-fight-ended__01-timeline__1920x1080");
    shell.click_through(&["Session", "Resume play"]);
    assert_eq!(shell.explicit_play(), session, "End play keeps its Undo");
    shell.click_through(&["End play", "DM screen"]);

    shell.update_app(|app| app.timeline.reload());
    fight_by(&mut shell, "Continue");
    assert_eq!((shell.page(), shell.explicit_play()), (Page::Run, session));
    let state =
        |shell: &mut Shell| shell.read_run(|run| (run.id(), run.ended(), run.state().round));
    let on = (fight, false, 2);
    assert_eq!(state(&mut shell), on, "the same fight goes on in its round");
    shell.click_through(&["Fight menu", "End fight…", "id:run-end-confirm"]);
    assert_eq!(state(&mut shell), (fight, true, 2));
    // The way out names the page where the fight began, and its session stands beside its name.
    shell.click("Fight menu");
    shell.expect_unclipped("View DM screen");
    shell.press("escape");
    let name = shell.read_app(|app| app.sessions.gv_name_of(session.unwrap()).unwrap());
    assert!(shell.has_text(|words| words.ends_with(&format!(" · {name}"))));
    shell.click("Undo: end fight");
    shell.click_through(&["Fight menu", "View DM screen"]);
    assert_eq!(shell.page(), Page::Screen);
    shell.show_page(Page::Run);
    assert_eq!(state(&mut shell), on, "End has its own Undo");
}

#[test]
fn a_group_joins_the_open_fight_and_the_keyboard_keeps_its_line() {
    let mut shell = tonight("screen-group-joins", SIZES[0]);
    shell.click(&format!("Start fight for {SHRINE}"));
    shell.click("DM screen");
    let before = in_fight(&mut shell);
    let add = format!("Add to fight now for {GROUP_GOBLINS}");
    let added = format!("Encounter group {GROUP_GOBLINS} joined: ");
    shell.click(&add);
    assert!(in_fight(&mut shell) > before, "the group joined");
    assert!(footer_words(&mut shell).contains(&added));
    let undo = undo_named(&mut shell, "Undo: add");

    // A sync changed the run's file: Undo changes nothing and says why.
    let file = shell.read_run(|run| run.path().unwrap().to_path_buf());
    let saved = fs::read(&file).unwrap();
    let synced = b"{\"changed\": \"by a sync tool\"}";
    fs::write(&file, synced).unwrap();
    let with_group = in_fight(&mut shell);
    shell.click(&undo);
    assert_eq!(in_fight(&mut shell), with_group);
    let name = file.file_name().unwrap().to_string_lossy();
    let why = format!("{name} changed on disk. Choose how to keep this fight.");
    shell.expect_painted(&why, "the refusal");
    assert_eq!(fs::read(&file).unwrap(), synced, "the sync's bytes stay");
    fs::write(&file, saved).unwrap();
    shell.click(&undo);
    assert_eq!(in_fight(&mut shell), before, "Undo takes the group out");
    shell.expect_absent(&added, "and its line goes");

    // A line before the keyboard's line goes. Enter still acts on its own line.
    shell.press("alt-5 down down down down down");
    shell.expect_row(4, "the last group");
    let unlink = |shell: &mut Shell, name: &str| {
        change_note_outside(shell, |_, file| {
            file.replacen(&format!("[[{name}]]"), name, 1)
        });
    };
    unlink(&mut shell, GROUP_GOBLINS);
    shell.expect_row(3, "the keyboard follows its line");
    shell.press("tab tab enter");
    shell.expect_painted(
        &format!("Encounter group {GROUP_RIVALS} joined: "),
        "its own line",
    );
    shell.update_and_notify(|root| root.app.encounters.run_mut().unwrap().undo());
    unlink(&mut shell, GROUP_RIVALS);
    assert_eq!(row_with_keyboard(&mut shell), None);
    shell.expect_tile_focus(TILE, "the line went, the tile has the keyboard");
    shell.press("enter");
    assert_eq!(in_fight(&mut shell), before, "Enter acts on nothing");
}

#[test]
fn the_encounter_tile_names_files_that_conflict() {
    // A tile of the session's note opens that note, so this grid has none.
    const ONE: &str = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
      { "id": "fights-and-groups", "col": 0, "row": 0, "cols": 6, "rows": 6, "tabs": [{ "id": "view", "kind": "encounters" }] } ] } ] }"#;
    let mut shell = tonight("screen-encounter-files", SIZES[1]);
    write_screen(&mut shell, ONE);
    let path = shell.update(|root, _, _| planned_path(root, RUN));
    let text = fs::read_to_string(shell.campaign().path.join(&path)).unwrap();
    let copy = path.replace(".md", " (conflict).md");
    let renamed = text.replace(
        &format!("splat_name: {RUN}\n"),
        &format!("splat_name: {RUN} at the ford\n"),
    );
    shell.outside_change_of(&copy, renamed.as_bytes(), |root| {
        let fights = root.app.encounters.plan_fights();
        fights.iter().any(|fight| fight.path == copy)
    });
    let shown = rows(&mut shell);
    assert!(
        shown.contains(&format!("{RUN}: 2 files match:")),
        "{shown:?}"
    );
    shell.expect_no_target(&format!("Resume fight for {RUN}"), "no act on either file");
    shell.expect_unclipped(&format!("Open Session for {RUN}"));
    shell.expect_unclipped(&format!("Start fight for {SHRINE}"));

    // The tile reads the played session, whatever session is open on Sessions.
    let tonight = session_file(&mut shell);
    let older = uuid::Uuid::from_u128(0x5eed_0007);
    let note = format!(
        "---\nsession_id: {older}\nsession_number: 0\nsession_title: The Old Road\n\
         session_date: 2025-12-01\n---\n\nNotes.\n"
    );
    fs::write(tonight.with_file_name("Session 0.md"), note).unwrap();
    let rescan =
        |shell: &mut Shell| shell.update_and_notify(|root| root.app.sessions.check_files());
    rescan(&mut shell);
    shell.click("Session");
    shell.choose_menu("Left panel view", "All sessions");
    shell.click(&format!("id:session-row-{older}"));
    shell.click("DM screen");
    assert_eq!(rows(&mut shell), shown);
    assert_eq!(
        shell.selected_session(),
        Some(older),
        "the tile selects nothing"
    );
    let second = tonight.with_file_name("Tonight (conflict).md");
    fs::copy(&tonight, &second).unwrap();
    rescan(&mut shell);
    assert!(
        rows(&mut shell).is_empty(),
        "no old rows as if they were tonight's"
    );
    let words = "Two files claim this session’s note: ";
    shell.expect_tile_text(TILE, words, "the tile names both files");
    fs::remove_file(&second).unwrap();
    rescan(&mut shell);
    assert_eq!(rows(&mut shell), shown, "one file again");
}

/// The file of the planned fight `name`, from the campaign's folder.
fn planned_path(root: &mut SplatRoot, name: &str) -> String {
    let path = with_plan(root, |_, _, _, plan| {
        let mut fights = plan.fights.iter().filter(|fight| fight.name == name);
        fights.next().map(|fight| fight.path.clone())
    });
    path.flatten().expect("the planned fight")
}
