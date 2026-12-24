//! The first steps of a campaign, and each state in which the grid keeps its place.
use super::super::start::{First, first};
use super::*;
use crate::screen::{New, Section};
use crate::sessions::DEFAULT_FOLDER;

const STEP: &str = "Build an encounter";

/// A campaign that the DM made a moment ago.
fn new_campaign(name: &str) -> Shell {
    let mut shell = Shell::new(name, Seed::Empty);
    shell.type_in("Campaign name", "Salt Road");
    shell.press("enter");
    shell
}

fn write(shell: &mut Shell, path: &str, words: &str) {
    let path = shell.campaign().path.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, words).unwrap();
}

/// The steps never hide what the DM has, or a fault. Each state is on the disk before Splat starts.
#[test]
fn the_steps_show_only_for_a_campaign_that_uses_nothing_yet() {
    type Make = fn(&mut Shell);
    let states: [(&str, bool, Make); 11] = [
        ("new", true, |_| {}),
        ("session", false, |shell| {
            shell.click_through(&["New session", "Create session"]);
        }),
        ("event", false, |shell| {
            shell.click_through(&["Timeline", "Start Day 1"]);
        }),
        ("pin", false, |shell| {
            let heading = "Open threads".to_owned();
            let section = Kind::Section(Section {
                heading,
                ..Section::log()
            });
            shell.update_app(|app| {
                let pin = New::tab("party", section);
                app.screen.add("table", pin, None).unwrap();
            });
        }),
        ("arranged", false, |shell| {
            shell.update_app(|app| app.screen.rename_grid("table", "Fights").unwrap());
        }),
        ("tiles", false, |shell| shell.click("Show the tiles")),
        ("broken-campaign", false, |shell| {
            write(shell, "Campaign.md", "---\nsplat_id: [\n---\n");
        }),
        ("broken-session", false, |shell| {
            let file = format!("{DEFAULT_FOLDER}/Session 1.md");
            write(shell, &file, "---\nsession_id: [\n---\nThe bell rang.\n");
        }),
        ("broken-session-below", false, |shell| {
            let file = format!("{DEFAULT_FOLDER}/Arc 1/Session 1.md");
            write(shell, &file, "---\nsession_id: [\n---\nThe bell rang.\n");
        }),
        ("broken-timeline", false, |shell| {
            let file = format!("{DEFAULT_FOLDER}/{}", crate::timeline::FILE);
            write(shell, &file, "---\nsplat_type: [\n---\n");
        }),
        ("broken-screen", false, |shell| {
            write(shell, "DM screen.json", BROKEN)
        }),
    ];
    for (state, steps, make) in states {
        let name = format!("first-{state}");
        let mut shell = new_campaign(&name);
        make(&mut shell);
        let mut shell = shell.reopen(&name);
        shell.show_page(Page::Screen);
        shell.settle();
        assert_eq!(shell.has_target(STEP), steps, "{state}");
        match state {
            "broken-screen" => shell.expect_words("Splat cannot read line 3 of DM screen.json."),
            "new" => {}
            _ => _ = shell.expect_unclipped("tile Party"),
        }
    }

    // A fight, saved and then open.
    let mut shell = at("first-fight", SIZES[1]);
    shell.click("DM screen");
    shell.expect_no_target(STEP, "a saved fight");
    playing(&mut shell);
    shell.expect_no_target(STEP, "a running fight");
}

#[test]
fn a_first_read_that_runs_or_fails_shows_no_steps() {
    let mut shell = new_campaign("first-read");
    let seen = shell.update(|root, _, _| {
        let known = first(root);
        root.app.encounters = Default::default();
        let failed = first(root);
        root.app.encounters.reload();
        [known, failed, first(root)]
    });
    assert_eq!(seen, [First::Steps, First::Grid, First::Reading]);
}

/// `Show the tiles` gives the built-in tiles to the DM. A pin and its Undo leave them there.
#[test]
fn show_the_tiles_keeps_them() {
    let mut shell = new_campaign("first-tiles");
    let file = shell.campaign().path.join("DM screen.json");
    shell.click("Show the tiles");
    shell.expect_unclipped("tile Party");
    shell.expect_words("The DM screen shows its tiles.");
    shell.capture("first-tiles__01-shown__1200x800");
    let kept = fs::read(&file).unwrap();
    shell.update_app(|app| app.screen.rename_grid("table", "Fights").unwrap());
    shell.press("ctrl-z");
    assert_eq!(fs::read(&file).unwrap(), kept, "the tiles stay the DM's");
    shell.press("ctrl-z");
    assert!(!file.exists());
    shell.expect_unclipped(STEP);
    shell.press("ctrl-shift-z");
    assert_eq!(fs::read(&file).unwrap(), kept, "Redo");
    shell.expect_unclipped("tile Party");

    // A change after the Undo starts from a campaign with no tiles of its own.
    shell.press("ctrl-z");
    shell.update_app(|app| app.screen.rename_grid("table", "Fights").unwrap());
    assert!(file.exists());
    shell.press("ctrl-z");
    assert!(!file.exists(), "no tiles stay after both");
    shell.expect_unclipped(STEP);
}
