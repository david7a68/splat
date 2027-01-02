//! The Encounters page's workflows.
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use crate::Page;
use crate::design::Tone;
use crate::encounter_run::{Participant, Run};
use crate::fixtures::Seed;
use crate::gui::harness::{Query, Shell};
use gpui::{px, size};
use splat_content::content::overrides::Change;
use splat_encounters_ui::encounters::{
    CreatureFields, DiskView, Ledger, Roster, RowLine, STATS, Table,
};
use std::sync::Arc;

/// The place, the id and the name of the active row of the encounter list.
fn active_row(shell: &mut Shell) -> Option<(usize, String, String)> {
    shell.settle();
    shell.read(|root| {
        let list = &root.pages.encounters.list;
        let column = list.column.as_ref()?;
        let at = list.keys.active(column.lines.len())?;
        let row = column.row(at)?;
        Some((at, row.id.clone(), row.name.clone()))
    })
}

fn empty_encounter(shell: &mut Shell, path: &str) -> uuid::Uuid {
    let id = shell.update(|_, _, _| crate::hermetic::new_uuid());
    let name = std::path::Path::new(path).file_stem().unwrap().display();
    let fields = format!(
        "splat_id: {id}\nsplat_kind: encounter\nsplat_name: {name}\nsplat_encounter:\n  roster: []\n  sides: {{}}\n  limits: {{rounds: 1}}\n"
    );
    let text = splat::content::formats::fixture(path, &fields, "").unwrap();
    let folder = shell.campaign().path;
    crate::test_support::write_note_fixture(&folder, path, None, &text).unwrap();
    id
}

/// The fighter of this roster row.
fn fighter<'a>(run: &'a Run, key: &str) -> &'a Participant {
    let mut rows = run.state().participants.iter();
    rows.find(|p| p.key == key).unwrap()
}

/// The page after its campaign is read.
pub(crate) fn ready(shell: &mut Shell) {
    shell.show_page(Page::Encounters);
    assert!(shell.read_app(|app| app.encounters.is_read() && !app.encounters.busy()),);
}

fn reads_done(shell: &mut Shell) {
    assert!(
        shell.read_app(|app| !app.lookup.busy() && !app.encounters.busy()),
        "the reads did not end"
    );
}

fn ledger(shell: &mut Shell) -> Arc<Ledger> {
    shell.settle();
    shell.read(|root| Arc::clone(&root.pages.encounters.list.column.as_ref().unwrap().ledger))
}

fn lists(shell: &mut Shell, name: &str) -> bool {
    shell.settle();
    shell.read(|root| {
        let column = root.pages.encounters.list.column.as_ref().unwrap();
        let mut rows = (0..column.lines.len()).filter_map(|at| column.row(at));
        rows.any(|row| row.name == name)
    })
}

#[test]
fn two_drafts_survive_a_third_fight_and_quit() {
    const NAME: &str = "encounter-drafts";
    let mut shell = Shell::new(NAME, Seed::Campaign);
    ready(&mut shell);
    let saved = shell.read_app(|app| app.encounters.saved_names());
    let drafts = [
        ("At the bridge", "A silk scarf"),
        ("Out at sea", "A silver key"),
    ];
    for (name, words) in drafts {
        shell.type_in("New encounter", name);
        let hint = "Read this to the table. Then your tactics.";
        shell.scroll_into_view("Read-aloud and notes");
        shell.expect_words(hint);
        shell.click("Read-aloud and notes");
        shell.expect_words(hint);
        if name == "At the bridge" {
            shell.capture("encounter-drafts__empty-hint__1200x800");
        }
        shell.scroll_into_view("All items for the encounter");
        shell.click("All items for the encounter");
        shell.type_in("Add loot to the encounter", words);
        shell.click("Back to encounters");
        assert!(
            !shell.encounter_editor_open(),
            "Back keeps {name} on the list"
        );
    }
    let file = std::fs::read_to_string(shell.note("Encounters/Shrine of Cinders.md")).unwrap();
    let shrine = splat_content::content::file_id(&file).whole().unwrap();
    shell.click("Start fight for Shrine of Cinders");
    assert_eq!(shell.read_run(|run| run.source), shrine);
    shell.click_through(&["Roll NPC initiative", "Initiative for Brannoch Vale"]);
    for (i, total) in ["15", "19", "21", "11", "13"].into_iter().enumerate() {
        if i > 0 {
            shell.press("enter");
        }
        shell.type_text(total);
    }
    shell.click("Start round 1");
    let run = shell.read_run(|run| run.id());
    let mut shell = shell.restart(NAME, crate::gui::harness::Exit::Quit);
    assert_eq!(shell.read_run(|r| r.id()), run);
    ready(&mut shell);
    assert_eq!(shell.read_app(|app| app.encounters.saved_names()), saved);
    for (name, words) in drafts {
        shell.click(&format!("Show {name}"));
        assert_eq!(shell.draft_name().as_deref(), Some(name));
        shell.click("Add loot to the encounter");
        shell.press("ctrl-a ctrl-c");
        assert_eq!(shell.clipboard_text().as_deref(), Some(words));
        shell.click("Back to encounters");
    }
    // A new encounter with nothing but its name goes on at the name.
    shell.type_in("New encounter", "The ford");
    shell.press("alt-left alt-right");
    shell.expect_focus("Encounter name");
    shell.click("Back to encounters");
    shell.click("Show The ford");
    shell.expect_focus("Encounter name");
    shell.press("ctrl-alt-5 ctrl-alt-2");
    shell.expect_focus("Encounter name");
    // Another page gives the keyboard back to the place where the DM worked.
    shell.press("enter");
    shell.type_text("gob");
    shell.press("ctrl-alt-7 ctrl-alt-2");
    shell.type_text("lin");
    assert_eq!(shell.draft_name().as_deref(), Some("The ford"));
    assert_eq!(
        shell.read_app(|app| app.encounters.search.clone()),
        "goblin"
    );
    shell.click_through(&["Back to encounters", "Show The ford"]);
    shell.expect_focus("Find a creature or party member");
    // A narrow editor shows one part at a time: the one with the search.
    open_encounter(&mut shell, "Shrine of Cinders");
    shell.replace_in("Encounter name", "Shrine of Ash");
    shell.click("Back to encounters");
    shell.resize(960., 640.);
    for name in ["The ford", "Shrine of Ash"] {
        shell.click(&format!("Show {name}"));
        shell.expect_focus("Find a creature or party member");
        shell.click("Back to encounters");
    }
    shell.resize(1200., 800.);
    // The Undo of a discard opens the editor again, at the place where the DM was.
    shell.type_in("New encounter", "The pond");
    shell.click("Discard");
    assert!(!shell.encounter_editor_open());
    shell.press("ctrl-z");
    assert_eq!(shell.draft_name().as_deref(), Some("The pond"));
    shell.expect_focus("Encounter name");
    shell.click("Back to encounters");
    // With more than a name, the next letters do not replace the name.
    for (name, field, words) in [
        ("The mill", "New creature", "Ash Wight"),
        ("The weir", "Read-aloud and notes", "Fog."),
        ("The quay", "Add loot to the encounter", "A bell"),
    ] {
        shell.type_in("New encounter", name);
        shell.scroll_into_view(field);
        shell.type_in(field, words);
        if name == "The quay" {
            shell.press("enter");
        }
        shell.click_through(&["Back to encounters", &format!("Show {name}")]);
        shell.type_text("x");
        assert_eq!(shell.draft_name().as_deref(), Some(name), "{field}");
        shell.click("Back to encounters");
    }
}

#[test]
fn undo_names_a_parked_reader_destination_before_changing_it() {
    undo_parked_roster("encounter-parked-reader", true);
}

#[test]
fn undo_finds_the_parked_finder_step() {
    undo_parked_roster("encounter-parked-finder", false);
}

fn undo_parked_roster(name: &'static str, reader: bool) {
    let mut shell = Shell::new(name, Seed::Campaign);
    let watch = empty_encounter(&mut shell, "Encounters/Watch.md");
    let path = shell.note("Encounters/Watch.md");
    let original = std::fs::read(&path).unwrap();
    let checkpoint = |shell: &mut Shell| {
        crate::unsaved::tests::checkpoint(shell, splat_content::recovery::key::ENCOUNTERS)
    };
    shell.focus_window_again();
    shell.expect_index();
    ready(&mut shell);
    let guard = guard(&shell.campaign());
    if reader {
        shell.update_and_notify(|root| {
            root.app
                .encounters
                .add_to_encounter(Some(watch), guard, 2)
                .unwrap();
        });
    } else {
        open_encounter(&mut shell, "Watch");
        shell.type_in("Find a creature or party member", "Guard");
        shell.click("Add Guard");
        shell.click("Back to encounters");
    }
    open_encounter(&mut shell, "Shrine of Cinders");
    shell.tab_to_active_row("Find a creature or party member");
    let other = shell.read_app(|app| app.encounters.rows(Table::Roster).to_vec());
    let parked = |shell: &mut Shell| {
        shell.read_app(|app| {
            let draft = app.encounters.editor(watch)?.draft.as_ref()?;
            Some(draft.rows.clone())
        })
    };
    let rows = parked(&mut shell).expect("the guard in Watch");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].number(), if reader { 2 } else { 1 });
    assert!(checkpoint(&mut shell).is_some());
    assert_eq!(std::fs::read(&path).unwrap(), original);
    shell.press("ctrl-z");
    assert_eq!(
        parked(&mut shell).as_ref(),
        Some(&rows),
        "hidden Undo must ask first"
    );
    shell.expect_contains("Watch");
    shell.expect_contains("Press again to undo.");
    shell.press("ctrl-z");
    assert_eq!(parked(&mut shell), None, "the clean file leaves the drafts");
    assert!(checkpoint(&mut shell).is_none());
    assert_eq!(std::fs::read(&path).unwrap(), original);
    shell.press("ctrl-shift-z");
    shell.expect_contains("Press again to redo.");
    assert_eq!(parked(&mut shell), None);
    shell.press("ctrl-shift-z");
    assert_eq!(parked(&mut shell), Some(rows));
    assert!(checkpoint(&mut shell).is_some());
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert_eq!(shell.draft_name().as_deref(), Some("Shrine of Cinders"));
    assert_eq!(
        shell.read_app(|app| app.encounters.rows(Table::Roster).to_vec()),
        other
    );
}

#[test]
fn a_draft_resumes_its_fight_and_waits_for_another() {
    let mut shell = Shell::new("empty-draft-start", Seed::Campaign);
    ready(&mut shell);
    let path = shell.note("Encounters/Shrine of Cinders.md");
    let saved = std::fs::read_to_string(&path).unwrap();
    open_encounter(&mut shell, "Shrine of Cinders");
    let rows = shell.roster_lines();
    shell.update_and_notify(|root| {
        for row in &rows {
            root.app.encounters.remove_row(&row.key);
        }
    });
    shell.click("Back to encounters");
    shell.press("ctrl-enter");
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        saved,
        "an empty start wrote the roster"
    );
    assert!(!shell.read_app(|app| app.encounters.has_run()));

    shell.expect_words("Add participants first.");
    let mark = shell.expect_unclipped("Keyboard row");
    assert!(
        shell.texts().iter().any(|(words, at)| {
            words == "Add participants first." && mark.contains(&at.center())
        }),
        "the refusal belongs inside the draft row"
    );
    shell.capture("encounter-drafts__empty-start__1200x800");

    let mut shell = Shell::new("duplicate-draft-start", Seed::Campaign);
    ready(&mut shell);
    let run = shell.read_app(|app| app.encounters.paused_run().unwrap().path.clone());
    let copy = run.with_file_name("Conflict.json");
    let bridge = shell.note("Encounters/Bridge Ambush.md");
    std::fs::copy(&run, &copy).unwrap();
    let files = || [&bridge, &run, &copy].map(|path| std::fs::read(path).unwrap());
    let before = files();
    reload(&mut shell);
    open_encounter(&mut shell, "Bridge Ambush");
    shell.replace_in("Read-aloud and notes", "Keep both.");
    shell.click("Back to encounters");
    shell.press("ctrl-enter");
    assert!(
        !shell.read_app(|app| app.encounters.has_run()),
        "resumed a duplicate"
    );
    assert_eq!(files(), before);
    shell.expect_contains("Keep one file for this fight.");
    let root = shell.campaign().path;
    let explanation = shell
        .visible_words()
        .find(|line| line.contains("Keep one file"))
        .unwrap();
    for path in [&run, &copy] {
        let short = path.strip_prefix(&root).unwrap().display().to_string();
        assert_eq!(explanation.matches(&short).count(), 1);
    }
    assert!(!explanation.contains(&root.display().to_string()));
    let mark = shell.expect_unclipped("Keyboard row");
    let short =
        shell.expect_text("Several files hold this fight. See the encounter details.".into());
    assert!(mark.contains(&short.center()));
    let heading = shell
        .text_bounds(|text| text.starts_with("In progress"))
        .unwrap();
    assert!(short.bottom() <= heading.top());
    let details = shell.expect_unclipped("Selected encounter pane");
    let paths = shell
        .text_bounds(|text| text.contains("Keep one file"))
        .unwrap();
    assert!(
        details.contains(&paths.center()),
        "only the pane names the files"
    );
    shell.capture("encounter-drafts__duplicate-save__1200x800");
    // Both Enter and Delete wait for a single save. Neither key acts on the next row.
    let encounters = shell.read_app(|app| app.encounters.saved_names());
    shell.press("home down");
    let active = |shell: &mut Shell| active_row(shell).unwrap().1;
    let fight = active(&mut shell);
    assert!(fight.starts_with("run:"), "{fight}");
    shell.press("enter");
    assert_eq!(active(&mut shell), fight, "the pressed row");
    shell.press("delete");
    shell.expect_no_target("Delete the fight", "two files hold this fight");
    shell.expect_words("Keep one file for this fight.");
    shell.screen_reader();
    shell.press("shift-f10");
    expect_duplicate_menu(&mut shell);
    shell.press("escape");
    assert_eq!(files(), before);
    let left = shell.read_app(|app| app.encounters.saved_names());
    assert_eq!(left, encounters, "Delete takes no other row");

    let mut other = splat_combat::encounter_run::SavedRun::reopen(&before[2], None).unwrap();
    other.source = uuid::Uuid::from_u128(17);
    other.id = uuid::Uuid::from_u128(18);
    std::fs::write(&copy, serde_json::to_vec(&other).unwrap()).unwrap();
    reload(&mut shell);
    shell.expect_unclipped(&format!("id:edit:{}", run.display()));
    shell.expect_no_target(&format!("id:edit:{}", copy.display()), "no note to edit");
    let [with, without] = [&run, &copy].map(|path| {
        shell
            .expect_unclipped(&format!("id:resume:{}", path.display()))
            .left()
    });
    assert_eq!(with, without, "Resume lines up with and without Edit");
    let shrine = "Encounters/Shrine of Cinders.md";
    for (fight, ready) in [
        ("resume", "ready-start"),
        ("edit", "edit"),
        ("menu", "menu"),
    ] {
        let fight = shell.target_starting(&format!("id:{fight}:{}", run.display()));
        let ready = shell.target_starting(&format!("id:{ready}:{shrine}"));
        let [above, below] = [fight, ready].map(|id| shell.expect_unclipped(&id));
        assert_eq!(
            (above.left(), above.size),
            (below.left(), below.size),
            "a fight and a ready encounter have the same places"
        );
    }

    let mut shell = Shell::new("another-draft-start", Seed::Campaign);
    ready(&mut shell);
    let old = shell.read_app(|app| app.encounters.paused_run().unwrap().id.unwrap());
    open_encounter(&mut shell, "Bridge Ambush");
    let bridge = shell.note("Encounters/Bridge Ambush.md");
    let saved = std::fs::read(&bridge).unwrap();
    shell.click("Encounter name");
    shell.press("ctrl-a backspace");
    assert_eq!(shell.draft_name().as_deref(), Some(""));
    shell.click("Back to encounters");
    shell.press("ctrl-enter");
    shell.expect_words("Enter an encounter name.");
    assert!(
        !shell.encounter_editor_open(),
        "a blocked resume opened the editor"
    );
    assert_eq!(std::fs::read(&bridge).unwrap(), saved);
    shell.click("Show Untitled");
    shell.replace_in("Encounter name", "Bridge Ambush");
    shell.replace_in("Read-aloud and notes", "Raise the drawbridge.");
    shell.click("Back to encounters");
    let menu = shell.read_app(|app| {
        format!(
            "id:menu:{}",
            app.encounters.paused_run().unwrap().path.display()
        )
    });
    shell.click_starting(&menu);
    shell.click("Start another fight");
    assert_ne!(shell.read_run(|run| run.id()), old);
    let bridge = shell.note("Encounters/Bridge Ambush.md");
    assert!(
        std::fs::read_to_string(bridge)
            .unwrap()
            .contains("Raise the drawbridge.")
    );

    let mut shell = Shell::new("encounter-draft-start", Seed::Campaign);
    ready(&mut shell);
    let paused = shell.read_app(|app| app.encounters.paused_run().unwrap().id.unwrap());
    open_encounter(&mut shell, "Bridge Ambush");
    shell.replace_in("Read-aloud and notes", "A rope hangs loose.");
    shell.click_through(&["Back to encounters", "Save and resume"]);
    assert_eq!(shell.read_run(|run| run.id()), paused);
    ready(&mut shell);
    if shell.encounter_editor_open() {
        shell.click("Back to encounters");
    }
    let path = shell.note("Encounters/Shrine of Cinders.md");
    let saved = std::fs::read_to_string(&path).unwrap();
    open_encounter(&mut shell, "Shrine of Cinders");
    shell.replace_in("Read-aloud and notes", "The bell rings.");
    shell.click("Back to encounters");
    shell.expect_words("The bell rings.");
    shell.press("ctrl-enter");
    assert!(!shell.encounter_editor_open());
    shell.click("Save and start");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), saved);
    assert_eq!(shell.read_run(|run| run.id()), paused);
    shell.click("Show Shrine of Cinders");
    assert!(shell.encounter_dirty());
}

fn expect_empty_first_group(shell: &mut Shell) -> usize {
    shell.expect_unclipped("Show group");
    let drawn = shell.drawn_words();
    let (reason, _) = drawn
        .iter()
        .find(|(words, _)| words.contains("Add a creature") && words.contains("Group 1"))
        .unwrap_or_else(|| {
            panic!("the visible reason must give both the action and group number: {drawn:?}")
        });
    reason.chars().count()
}

#[test]
fn blocked_draft_and_group_layout() {
    let sizes = crate::gui::harness::layouts("encounter-blocked", Seed::Campaign, |shell| {
        ready(shell);
        let run = shell.read_app(|app| app.encounters.paused_run().unwrap().path.clone());
        std::fs::copy(&run, run.with_file_name("Conflict.json")).unwrap();
        reload(shell);
        open_encounter(shell, "Bridge Ambush");
        shell.replace_in("Read-aloud and notes", "Keep both.");
        shell.click("Back to encounters");
        shell.update_app(|app| {
            app.encounters.simulate_scale(120, 0);
        });
        shell.settle();
        shell.press("ctrl-enter");
        let row = shell.expect_unclipped("Keyboard row");
        let short =
            shell.expect_text("Several files hold this fight. See the encounter details.".into());
        assert!(row.contains(&short.center()));
        let heading = shell
            .text_bounds(|text| text.starts_with("In progress"))
            .unwrap();
        assert!(row.bottom() <= heading.top());
        shell.capture_layout("encounter-blocked-resume");
        let pane = shell.expect_unclipped("Selected encounter pane");
        let visible = shell
            .visible_words()
            .filter(|words| words.starts_with("Scale fight "))
            .count();
        open_encounter(shell, "Shrine of Cinders");
        let new = "New group for this encounter";
        shell.click_through(&[new, new]);
        shell.replace_in("Group name: New group 2", "New group");
        expect_empty_first_group(shell);
        shell.click("Show group");
        shell.expect_focus("Group name: Group 1 · New group");
        shell.expect_unclipped("Add creatures to Group 1 · New group");
        shell.capture_layout("encounter-blocked-group");
        let adds = shell.whole_rows("add:");
        let long = "The outriders from the northern pass and the scouts at the east gate";
        shell.replace_in("Group name: Group 1 · New group", long);
        shell.replace_in("Group name: New group", long);
        expect_empty_first_group(shell);
        let destination = |shell: &mut Shell| {
            let button = shell.expect_unclipped("Choose where to add creatures");
            let words = shell.drawn_in(button);
            assert!(words.starts_with("Adding to Group 2"), "{words}");
            words.chars().count()
        };
        let shown_destination = destination(shell);
        shell.capture_layout("encounter-blocked-long-group");
        shell.press("ctrl-k");
        shell.expect_index();
        shell.expect_unclipped("Close Lookup");
        let shown = expect_empty_first_group(shell);
        if shell.size().width >= px(1920.) {
            destination(shell);
        }
        shell.capture_layout("encounter-blocked-long-group-lookup");
        shell.click("Close Lookup");
        let count = "id:roster-count:actor_cultist_2-well";
        shell.replace_in(count, "");
        let folder = crate::gui::pages::library::tests::package_folder(shell);
        std::fs::remove_file(folder.join("Creatures/Ember Cultist.md")).unwrap();
        reload(shell);
        shell.click("Show the row");
        shell.expect_focus(count);
        shell.expect_unclipped(count);
        shell.capture_layout("encounter-blocked-count");
        (
            row.size.width,
            pane.size.width,
            visible,
            adds,
            shell.whole_rows("add:"),
            shown,
            shown_destination,
        )
    });
    // The desktop gives part of the finder to the creature reader.
    for shown in [sizes.compact.6, sizes.desktop.6] {
        assert!(sizes.minimum.6 < shown && shown < sizes.full_4k.6);
    }
    assert!(sizes.minimum.5 < sizes.desktop.5 && sizes.desktop.5 <= sizes.full_4k.5);
    assert!(sizes.compact.0 < sizes.desktop.0 && sizes.desktop.0 == sizes.full_4k.0);
    assert!(sizes.desktop.1 < sizes.full_4k.1);
    assert!(
        sizes.minimum.2 < sizes.narrow.2
            && sizes.compact.2 < sizes.desktop.2
            && sizes.desktop.2 < sizes.full_4k.2
    );
    for adds in [sizes.map(|view| view.3), sizes.map(|view| view.4)] {
        assert!(
            adds.minimum < adds.narrow
                && adds.compact < adds.desktop
                && adds.desktop < adds.tall
                && adds.tall <= adds.full_4k,
            "{adds:?}"
        );
    }
}

#[test]
fn encounter_drafts_layout() {
    let sizes = crate::gui::harness::layouts("encounter-drafts", Seed::Campaign, |shell| {
        ready(shell);
        shell.capture_layout("encounter-sides");
        shell.press("ctrl-k");
        shell.expect_index();
        shell.settle();
        let ready_row = shell.expect_unclipped("Select Shrine of Cinders");
        let fact = |shell: &mut Shell, words: &[&str]| {
            shell
                .unique_text(|text, at| words.contains(&text) && ready_row.contains(&at.center()))
                .unwrap_or_else(|| panic!("{words:?} missing from the Ready row beside Lookup"))
                .1
        };
        let rating = fact(shell, &["Low"]);
        let xp = fact(shell, &["400", "XP 400"]);
        if shell.size().width <= px(1200.) {
            assert!(
                xp.top() >= rating.bottom(),
                "a narrow row puts XP below the rating"
            );
        } else {
            assert!(
                xp.right() <= rating.left(),
                "wider lists show XP beside the rating"
            );
        }
        shell.expect_unclipped("Start fight for Shrine of Cinders");
        shell.capture_layout("encounter-ready-lookup");
        shell.click("Close Lookup");
        if shell.size().width >= px(1920.) {
            let left = shell.expect_text("12".into());
            let right = shell.expect_unclipped("id:prepared-creature:2");
            // The ground of the button starts before its words.
            let words = right.left() + crate::gui::theme::XS;
            assert!(
                words - left.right() >= crate::gui::theme::XXL,
                "the party reads beside the enemy’s AC: {left:?}, {right:?}"
            );
        }
        shell.click_through(&["New encounter", "Back to encounters"]);
        assert!(!lists(shell, "New encounter"));
        shell.type_in("New encounter", "The bridge");
        shell.press("escape");
        shell.click("Show The bridge");
        shell.press("enter");
        shell.type_text("2 Cinder Wolf");
        shell.press("enter");
        let cue = "The lantern signals the ambush.";
        shell.replace_in("Read-aloud and notes", cue);
        shell.click("Back to encounters");
        shell.update_app(|app| {
            app.encounters.simulate_scale(120, 0);
        });
        shell.settle();
        shell.capture_layout("encounter-drafts");
        shell.expect_unclipped("Unsaved encounter: The bridge");
        shell.expect_unclipped("Show The bridge");
        let start = shell.expect_unclipped("Save and start");
        let row = shell.expect_unclipped("Select The bridge");
        let pane = shell.expect_unclipped("Selected encounter pane");
        let words = shell.expect_text(cue.into());
        assert!(
            pane.contains(&words.center()) && words.top() >= start.bottom(),
            "the selected draft shows its cue below the actions before any search"
        );
        for region in [row, pane] {
            for fact in ["2 × Cinder Wolf", "XP 400", "2,400 to Moderate"] {
                assert!(
                    shell
                        .texts()
                        .iter()
                        .any(|(text, at)| { text.contains(fact) && region.contains(&at.center()) }),
                    "{fact} missing in {region:?}"
                );
            }
        }
        let list = shell.expect_unclipped("Search encounters, groups and fights by name");
        let visible = shell
            .visible_words()
            .filter(|words| words.starts_with("Scale fight "))
            .count();
        shell.type_in(
            "Search encounters, groups and fights by name",
            "wolf lantern",
        );
        shell.settle();
        let row = shell.expect_unclipped("Select The bridge");
        for region in [row, pane] {
            assert_eq!(
                shell
                    .texts()
                    .iter()
                    .filter(|(text, at)| text == cue && region.contains(&at.center()))
                    .count(),
                1,
                "the draft shows the matching line in {region:?}"
            );
        }
        shell.capture_layout("encounter-draft-match");
        shell.press("escape");
        for creature in ["Cinder Wolf", "Ember Cultist"] {
            shell.click("New encounter");
            shell.press("enter");
            shell.expect_focus("Find a creature or party member");
            shell.type_text(creature);
            shell.press("enter");
            shell.settle();
            assert!(shell.read_app(|app| {
                app.encounters
                    .roster_names()
                    .unwrap()
                    .iter()
                    .any(|name| name == creature)
            }));
            shell.click("Back to encounters");
        }
        shell.type_in(
            "Search encounters, groups and fights by name",
            "New encounter",
        );
        shell.settle();
        let [one, two] = [1, 2].map(|n| format!("New encounter · Draft {n}"));
        shell.capture_layout("encounter-draft-twins");
        for name in [&one, &two] {
            shell.expect_unclipped(&format!("Show {name}"));
        }
        shell.show_page(Page::Library);
        shell.type_in("Search the Library", "Aboleth");
        let row = shell.target_starting("Aboleth · ");
        shell.right_click(&row);
        shell.click(Query::menu("Add to encounter…"));
        shell.settle();
        for name in [&one, &two] {
            shell.expect_unclipped(&format!("Add to {name}"));
        }
        shell.expect_contains("Cinder Wolf");
        shell.expect_contains("Ember Cultist");
        count_has_three_digits(shell, "How many");
        shell.capture_layout("encounter-draft-choices");
        shell.click("Another encounter");
        shell.type_text("New encounter");
        shell.settle();
        for (name, monster) in [(&one, "Cinder Wolf"), (&two, "Ember Cultist")] {
            shell.expect_words(name);
            let row = shell.target_starting(&format!("{name} · 5 party · {monster} · XP 200"));
            shell.expect_unclipped(&row);
        }
        shell.capture_layout("encounter-draft-picker");
        shell.press("enter");
        shell.expect_words(&format!("Added “Aboleth” to the draft of “{one}”."));
        (list.size.width, pane.size, visible)
    });
    assert!(sizes.compact.0 < sizes.desktop.0 && sizes.desktop.0 == sizes.full_4k.0);
    assert!(sizes.desktop.1.width < sizes.full_4k.1.width);
    assert!(
        sizes.minimum.2 > 0
            && sizes.minimum.2 < sizes.narrow.2
            && sizes.compact.2 < sizes.desktop.2
            && sizes.desktop.2 < sizes.full_4k.2,
        "a taller list shows more encounters"
    );
    assert!(
        sizes.minimum.1.height < sizes.narrow.1.height
            && sizes.desktop.1.height < sizes.tall.1.height
    );
}

#[test]
fn encounter_repair_beside_lookup() {
    let sizes = crate::gui::harness::layouts("encounter-repair", Seed::Campaign, |shell| {
        ready(shell);
        let other = shell.read_app(|app| {
            let current = app.campaigns.active_id();
            app.campaigns
                .all()
                .iter()
                .find(|c| Some(c.id) != current)
                .unwrap()
                .id
        });
        shell.update_app(|app| app.campaigns.choose(Some(other)));
        ready(shell);
        shell.expect_words("No encounters yet");
        let name = "Watch over the northern pass.md";
        let [one, two] = ["North", "South"].map(|folder| format!("{folder}/{name}"));
        empty_encounter(shell, &one);
        let copy = std::fs::read_to_string(shell.note(&one)).unwrap();
        crate::test_support::write_note_fixture(&shell.campaign().path, &two, None, &copy).unwrap();
        reload(shell);
        shell.press("ctrl-k");
        shell.expect_index();
        let split = shell.expect_unclipped("Resize Lookup column").center();
        shell.drag(split, gpui::point(split.x - px(48.), split.y));
        let check = |shell: &mut Shell| {
            shell.settle();
            let limit = shell.expect_unclipped("Resize Lookup column").left();
            let limit = shell
                .bounds("Encounters, groups and fights")
                .map_or(limit, |list| list.right().min(limit));
            let message = shell
                .drawn_words()
                .into_iter()
                .find(|(text, _)| text.starts_with("These two files claim"))
                .expect("the duplicate warning");
            assert!(
                message.1.right() <= limit,
                "warning crosses the list edge at {limit:?}: {message:?}"
            );
            for file in [&one, &two] {
                assert!(message.0.contains(file), "missing {file} in {message:?}");
                shell.expect_unclipped(&format!("Show file: {file}"));
            }
            shell.expect_unclipped("Try again");
            message.1.size.height
        };
        let empty = check(shell);
        shell.capture_layout("encounter-repair-empty");
        empty_encounter(shell, "Encounters/Gate.md");
        reload(shell);
        let full = check(shell);
        shell.capture_layout("encounter-repair-list");
        shell.expect_unclipped("Select Gate");
        let list = shell.expect_unclipped("Encounters, groups and fights");
        (empty, full, list.size)
    });
    assert!(sizes.narrow.0 > sizes.desktop.0, "{sizes:?}");
    assert!(sizes.narrow.1 >= sizes.desktop.1, "{sizes:?}");
    assert!(sizes.narrow.2.height > sizes.minimum.2.height);
    assert!(sizes.tall.2.height > sizes.desktop.2.height);
}

#[test]
fn both_encounter_pickers_read_only_the_requested_rows() {
    use crate::gui::kit::PickerSource;
    use splat_content::content::work::{EntryWork, entry_work_done};
    use splat_content::matching::{NAMES_TESTED, POSTINGS_READ};

    let mut shell = Shell::new("encounter-owner-search", Seed::Campaign);
    ready(&mut shell);
    let rows = || entry_work_done()[EntryWork::SearchRow as usize];
    let reads = shell.update(|root, _, _| {
        [2_500, 7_500].map(|more| {
            root.app.encounters.simulate_scale(more, 0);
            let names = root.app.encounters.saved_names();
            [
                ("", true),
                ("a", false),
                ("sc", false),
                ("scale fight", true),
            ]
            .map(|(words, unsaved)| {
                let source = super::editor::GroupOwners { unsaved };
                let expected: Vec<_> = names
                    .iter()
                    .filter(|name| name.to_lowercase().contains(words))
                    .collect();
                assert!(expected.len() >= 2_500);
                let last = expected.len() - 1;
                let before = rows();
                NAMES_TESTED.set(0);
                POSTINGS_READ.set(0);
                let found = source.find(root, words);
                assert_eq!(source.count(&found), expected.len());
                // When the search also matches "Any encounter", prefer a name starting with it.
                if !unsaved {
                    let first = expected
                        .iter()
                        .position(|name| name.to_lowercase().starts_with(words));
                    assert_eq!(source.starting(root, &found, words), first);
                }
                for at in [0, last] {
                    let row = source.rows(root, &found, at..at + 1).pop().unwrap();
                    assert_eq!(row.words.as_ref(), expected[at]);
                    assert_eq!(source.position(root, &found, &row.key), Some(at));
                }
                (rows() - before, POSTINGS_READ.get(), NAMES_TESTED.get())
            })
        })
    });
    eprintln!("Work for blank, a, sc and scale fight at both sizes {reads:?}");
    assert!(
        reads
            .iter()
            .flatten()
            .all(|&(rows, places, names)| (2..=8).contains(&rows) && places <= 12 && names == 0),
        "rows, places and names for two choices at 2,500 and 10,000 encounters: {reads:?}"
    );
}

/// The list: In progress, Ready to run, Groups and History, at both sizes.
#[test]
fn encounter_list() {
    let mut shell = Shell::new("encounter-build", Seed::Campaign);
    ready(&mut shell);
    shell.expect_bounds("Start fight", "a Ready row's Start fight");
    shell.expect_bounds("Resume fight for Bridge Ambush", "the paused run's Resume");
    let before = ledger(&mut shell);
    shell.frame_cost(5);
    assert!(Arc::ptr_eq(&before, &ledger(&mut shell)));
    shell.capture("encounter-build__01-encounter-list__1200x800");
    shell.expect_index();
    shell.press("shift-f10");
    let order = [
        "Pin to DM screen…",
        "Open in Lookup",
        "Copy link",
        "Edit in Obsidian",
        "Show file",
        "Rename…",
        "Delete encounter",
    ];
    let tops = order.map(|action| shell.expect_unclipped(Query::menu(action)).top());
    assert!(tops.is_sorted(), "a row menu has one order: {tops:?}");
    shell.capture("encounter-build__file-menu__1200x800");
    shell.press("escape ctrl-c");
    assert!(
        shell
            .clipboard_text()
            .is_some_and(|link| link.contains("Shrine of Cinders"))
    );
    shell.press("f2");
    shell.expect_focus("New name");
    shell.press("escape");
    shell.press("enter");
    assert_eq!(shell.draft_name().as_deref(), Some("Shrine of Cinders"));
    shell.click("Back to encounters");
    let (encounters, runs) = (200, 200);
    shell.update_app(|app| {
        for run in app.encounters.simulate_scale(encounters, runs) {
            app.timeline.add(crate::timeline::Kind::Encounter, None);
            app.timeline
                .events_mut()
                .last_mut()
                .expect("the new event")
                .run = Some(run);
        }
    });
    assert!(lists(&mut shell, "Scale fight 198"));
    // The last row goes clear of a result, and stays there when the result goes.
    shell.update_app(|app| app.encounters.acts.say("moon", "The moon is up."));
    let bar = shell.expect_unclipped("Window results");
    let rows = || {
        let mut rows = crate::gui::kit::probe::texts();
        let scale = rows.iter().find(|(words, _)| words.starts_with("Scale "));
        let edge = scale.expect("a row").1.left();
        rows.retain(|(_, at)| at.left() == edge);
        rows.into_iter().max_by_key(|(_, at)| at.top())
    };
    // The list learns the height of its rows as they come into view, so one step is not the end.
    let end = gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-1e6)));
    let mut last = None;
    while last != rows() {
        last = rows();
        shell.scroll(gpui::point(px(450.), px(400.)), end, Default::default());
    }
    let near = bar.top() - last.as_ref().expect("the rows").1.bottom();
    assert!(near >= px(0.) && near < px(60.), "{bar:?} over {last:?}");
    shell.wait(std::time::Duration::from_secs(9));
    shell.expect_no_target("Window results", "its time is over");
    assert_eq!(rows(), last);
    // Down and Up walk the rows from the search, and the active row stays in view.
    let height = shell.size().height;
    let active = |shell: &mut Shell| active_row(shell).map(|(at, _, name)| (at, name));
    shell.click("Search encounters, groups and fights by name");
    for _ in 0..12 {
        shell.press("pageup");
    }
    shell.press("down");
    let first = active(&mut shell).expect("Down from the search starts the list");
    for _ in 0..30 {
        let (before, _) = active(&mut shell).unwrap();
        shell.press("down");
        assert!(active(&mut shell).unwrap().0 > before);
        let mark = shell.expect_bounds("Keyboard row", "the active row has its mark");
        assert!(mark.top() >= px(0.0) && mark.bottom() <= height, "{mark:?}");
    }
    shell.press("shift-f10");
    assert!(
        shell.bounds("Delete the saved fight").is_some()
            || shell.bounds("Delete encounter").is_some(),
        "the active row's menu holds its ⋯ items"
    );
    shell.press("escape");
    shell.click("Search encounters, groups and fights by name");
    for _ in 0..30 {
        shell.press("up");
    }
    assert_eq!(active(&mut shell), Some(first));
    // The search reads an index: a key tests only the names its words can be in, and a frame
    // where nothing changed searches nothing.
    let tested = || splat_content::matching::NAMES_TESTED.with(|tested| tested.replace(0));
    let indexed = || splat_content::matching::NAMES_INDEXED.with(|indexed| indexed.replace(0));
    indexed();
    shell.type_in("Search encounters, groups and fights by name", "group 1");
    shell.press("ctrl-,");
    shell.click("Encounters");
    shell.expect_focus("id:encounters-list-search");
    tested();
    shell.type_text("9");
    let names = tested();
    assert!((1..=150).contains(&names), "{names} of 600");
    assert_eq!(indexed(), 0, "a search reads no note again");
    for name in ["Scale group 19", "Scale group 190", "Scale group 199"] {
        assert!(lists(&mut shell, name), "the search keeps {name}");
    }
    for name in ["Scale group 1", "Scale group 20"] {
        assert!(!lists(&mut shell, name), "the search leaves out {name}");
    }
    // The first match of new words is the choice. The DM's own comes back after the search.
    shell.press("down backspace");
    let (_, chosen) = active(&mut shell).unwrap();
    assert_eq!(chosen, "Scale group 1");
    shell.press("escape");
    shell.type_in("Search encounters, groups and fights by name", "group");
    shell.type_text(" 147");
    assert!(
        lists(&mut shell, "Scale group 147") && !lists(&mut shell, "Scale group 14"),
        "the search keeps the keyboard when it changes tabs again"
    );
    shell.press("escape");
    let own = active(&mut shell).expect("the choice of the first tab");
    shell.type_in("Search encounters, groups and fights by name", "SHRINE");
    assert!(
        shell.bounds("Edit Shrine of Cinders").is_some()
            && shell.bounds("More actions for Bridge Ambush").is_none(),
        "the search keeps the rows whose names hold its words, in any case"
    );
    assert_ne!(active(&mut shell).as_ref(), Some(&own));
    // A creature and the notes find an encounter too, and the row says which words it found.
    let search = "Search encounters, groups and fights by name";
    shell.press("escape");
    shell.type_in(search, "cinder wolf");
    assert!(lists(&mut shell, "Bridge Ambush") && !lists(&mut shell, "Shrine of Cinders"));
    shell.expect_words("No ready encounters match “cinder wolf”.");
    shell.capture("encounter-build__only-in-progress__1200x800");
    shell.press("escape");
    shell.type_in(search, "signal");
    assert!(!lists(&mut shell, "Bridge Ambush"));
    assert_eq!(active(&mut shell).unwrap().1, "Shrine of Cinders");
    let row = shell.expect_bounds("Select Shrine of Cinders", "the notes find it");
    let texts = shell.texts();
    let within = |(text, at): &(String, gpui::Bounds<gpui::Pixels>)| {
        text.ends_with("signal fire goes out.") && row.contains(&at.center())
    };
    assert!(
        texts.iter().any(within),
        "the row shows the line of the notes"
    );
    shell.capture("encounter-build__01g-found-in-notes__1200x800");
    for words in ["shrine signal", "ember signal", "FIRE cultist cinders"] {
        shell.press("escape");
        shell.type_in(search, words);
        assert!(
            lists(&mut shell, "Shrine of Cinders") && !lists(&mut shell, "Bridge Ambush"),
            "{words}: one word in the name or a creature, another in the notes"
        );
    }
    shell.press("escape");
    assert!(lists(&mut shell, "Bridge Ambush"),);
    assert_eq!(
        active(&mut shell),
        Some(own),
        "the choice from before the search"
    );
    let mut shell = Shell::new("encounter-build", Seed::Campaign);
    ready(&mut shell);
    // Only a fight line plans a fight: a list's link in any case, a task line that starts with
    // the link or with the path link. A name that two encounters share names neither.
    let campaign = shell.read_app(|app| app.campaigns.active_campaign().unwrap());
    let folder = crate::sessions::folder(&campaign).unwrap();
    let session_text = |number: u32, id: u128, plan: &str| {
        format!(
            "---\nsession_id: {}\nsession_number: {number}\nsession_title: Plans\nsession_date: 2026-02-0{number}\n---\n\n## Plan for tonight\n\n{plan}\n",
            uuid::Uuid::from_u128(id),
        )
    };
    let session = |shell: &mut Shell, number: u32, plan: &str| {
        std::fs::write(
            folder.join(format!("Session {number}.md")),
            session_text(number, u128::from(number) + 9000, plan),
        )
        .unwrap();
        shell.update_app(|app| app.sessions.refresh());
    };
    session(
        &mut shell,
        2,
        "- [[shrine of cinders]]\n- [ ] Talk to [[Hobb the Miller]]",
    );
    session(
        &mut shell,
        3,
        "- [ ] [[Shrine of Cinders]] Bring silver.\n- [[Scale fight 7]]",
    );
    session(
        &mut shell,
        4,
        "- [ ] Warn the scout about [[Shrine of Cinders]]",
    );
    let plans = |shell: &mut Shell| -> Vec<String> {
        shell.settle();
        shell
            .texts()
            .into_iter()
            .map(|(text, _)| text)
            .filter(|text| text.starts_with("Planned in "))
            .collect()
    };
    assert_eq!(plans(&mut shell), ["Planned in Sessions 2 and 3"]);
    session(&mut shell, 3, "- [ ] Rest at the inn");
    session(
        &mut shell,
        5,
        "- [ ] [[Encounters/Shrine of Cinders.md|the shrine]] Bring rope.",
    );
    assert_eq!(plans(&mut shell), ["Planned in Sessions 2 and 5"]);
    shell.click("Select Shrine of Cinders");
    shell.capture("encounter-build__01b-search-and-plans__1200x800");
    shell.click("Session 5");
    assert_eq!(
        shell.read_app(|app| (app.page, app.sessions.gv_selected())),
        (Page::Sessions, Some(uuid::Uuid::from_u128(9005))),
        "the link opens the right session"
    );
    shell.press("alt-left");
    shell.expect_bounds(
        "Session 2",
        "Back restores the selected encounter and its plans",
    );
    for number in [6, 7, 8] {
        session(&mut shell, number, "- [ ] [[Shrine of Cinders]]");
    }
    assert_eq!(
        plans(&mut shell),
        ["Planned in Sessions 2, 5, 6 and 2 more"]
    );
    shell.type_in(search, "session 8");
    assert!(
        lists(&mut shell, "Shrine of Cinders"),
        "the search reads each session, also those that the row counts"
    );
    shell.replace_in(search, "flooded mill");
    assert!(!lists(&mut shell, "Shrine of Cinders"));
    let path = folder.join("Session 8.md");
    let titled = std::fs::read_to_string(&path).unwrap();
    let titled = titled.replace("session_title: Plans", "session_title: The Flooded Mill");
    std::fs::write(&path, titled).unwrap();
    shell.update_app(|app| app.sessions.refresh());
    shell.settle();
    assert!(
        lists(&mut shell, "Shrine of Cinders"),
        "the search finds the title of a session that plans it"
    );
    shell.expect_contains("Session 8: The Flooded Mill");
    shell.press("escape");
    shell.click("Select Bridge Ambush");
    shell.type_in("Search encounters, groups and fights by name", "Shrine");
    shell.press("enter");
    assert_eq!(shell.draft_name().as_deref(), Some("Shrine of Cinders"));
    assert!(!shell.read_app(|app| app.encounters.run().is_some()));
    let mut launch = Shell::new("encounter-launch", Seed::Campaign);
    ready(&mut launch);
    launch.click("Groups");
    launch.expect_words("A group is a set of creatures for any fight, for example a town watch.");
    launch.expect_unclipped("Create a first group");
    launch.capture("encounter-launch__01-no-groups__1200x800");
    launch.click_starting("Ready to run ");
    launch.type_in("Search encounters, groups and fights by name", "Shrine");
    launch.press("ctrl-enter");
    let started = launch.read_run(|run| run.id());
    // The fight that closes is the row that Enter resumes, not the row from before.
    launch.click("Roll NPC initiative");
    launch.show_page(Page::Encounters);
    launch.replace_in("Search encounters, groups and fights by name", "");
    launch.click("Select Bridge Ambush");
    launch.show_page(Page::Run);
    launch.click_through(&["Fight menu", "Close fight"]);
    assert!(!launch.read_app(|app| app.encounters.has_run()));
    launch.press("enter");
    assert_eq!(launch.read_run(|run| run.id()), started);
    // After the end of another fight, Enter opens nothing.
    crate::gui::pages::run::tests_open::open_saved(&mut launch, crate::fixtures::RUN);
    let end = [
        "Fight menu",
        "End fight…",
        "id:run-end-confirm",
        "Close fight",
    ];
    launch.click_through(&end);
    assert_eq!(launch.page(), Page::Encounters);
    launch.capture("encounter-launch__02-after-an-end__1200x800");
    launch.press("enter");
    assert!(!launch.read_app(|app| app.encounters.has_run()) && !launch.encounter_editor_open());
    launch.press("down enter");
    assert!(launch.read_app(|app| app.encounters.has_run()));
    let mut shell = Shell::small("encounter-build", Seed::Campaign);
    ready(&mut shell);
    shell.click_starting("Groups");
    shell.expect_unclipped("Show 1 fight in progress");
    shell.click("Show 1 fight in progress");
    shell.update_app(|app| {
        app.encounters.simulate_scale(12, 10);
    });
    shell.click_starting("Groups");
    shell.expect_unclipped("Show 6 fights in progress");
    shell.expect_unclipped("Select Scale group 0");
    shell.capture("encounter-build__01c-collapsed-fights__960x640");
    shell.click("Show 6 fights in progress");
    let resume = shell.target_starting("id:detail-resume:");
    shell.expect_unclipped(&resume);
    for (w, h) in [(960.0, 640.0), (1920.0, 1080.0)] {
        let mut shell = Shell::sized("encounter-build", Seed::Campaign, w, h);
        ready(&mut shell);
        let note = shell.note("Encounters/Shrine of Cinders.md");
        let notes = "The cultists retreat once the signal fire goes out.";
        let before = std::fs::read_to_string(&note)
            .unwrap()
            .replace(notes, &format!("*{notes}*"));
        std::fs::write(
            &note,
            format!("{before}\n## Loot\n\n- A silver bell\n- [[Veilglass Lantern]]\n- 2× Veilglass Lantern\n"),
        )
        .unwrap();
        reload(&mut shell);
        let paused_notes = "Wolves hold the far bank while the cultist burns the ropes.";
        assert!(shown(&mut shell, notes),);
        assert!(shown(&mut shell, "A silver bell"));
        assert!(shown(&mut shell, "2 × Ember Cultist"));
        let row = shell.bounds("Select Bridge Ambush").unwrap();
        assert!(shell.bounds("Start fight").unwrap().left() > row.right());
        shell.expect_unclipped("Start fight for Shrine of Cinders");
        shell.click_through(&["Select Bridge Ambush", "Groups"]);
        shell.click_starting("Ready to run ");
        assert!(!shown(&mut shell, paused_notes) && !shown(&mut shell, notes));
        let [hurt, next] = wolves_now(&mut shell);
        assert!(
            hurt.contains("HP 13/22") && hurt.contains("Prone") && !hurt.contains("Its turn"),
            "{hurt}"
        );
        assert!(
            next.contains("HP 22/22") && next.contains("Its turn") && !next.contains("Prone"),
            "{next}"
        );
        shell.capture(&format!("encounter-build__01b-paused-now__{w}x{h}"));
        shell.click("Encounter preparation");
        // In a low window the notes lie below the fight.
        let pane = shell.expect_bounds("Selected encounter pane", "the details");
        let down = gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-600.0)));
        shell.scroll(pane.center(), down, gpui::Modifiers::default());
        assert!(shown(&mut shell, paused_notes) && !shown(&mut shell, notes));
        shell.capture(&format!("encounter-build__01c-paused-detail__{w}x{h}"));
        shell.click("Search encounters, groups and fights by name");
        shell.press("down");
        assert!(shown(&mut shell, notes) && !shown(&mut shell, paused_notes));
        // A fight starts with the HP that Party has now.
        shell.expect_words("58/62 +5 temp");
        shell.capture(&format!("encounter-build__01d-ready-loot__{w}x{h}"));
        shell.click_starting("id:details-menu:Encounters/Shrine of Cinders");
        shell.expect_unclipped("Duplicate");
        shell.capture(&format!("encounter-build__01e-ready-actions__{w}x{h}"));
        shell.press("escape");
        shell.click_starting("id:menu:Encounters/Shrine of Cinders");
        shell.capture(&format!("encounter-build__01f-ledger-menu__{w}x{h}"));
        ledger_menu_fits(&mut shell);
        shell.press("escape");
        shell.scroll_into_view("Open 2 × Veilglass Lantern in Lookup");
        shell.click("Open 2 × Veilglass Lantern in Lookup");
        assert_eq!(
            shell.lookup_entry_name().as_deref(),
            Some("Veilglass Lantern")
        );
        if w == 960.0 && h == 640.0 {
            shell.expect_no_target("column encounters_list_panel", "Lookup stacks the details");
            shell.click("Close Lookup");
        }
    }
}

/// A loot link and Ctrl+K both open Lookup over the session's Notes.
#[test]
fn undo_waits_while_lookup_covers_notes() {
    use crate::gui::pages::sessions::tests::{
        new_session_on_page, note_has_keyboard, session_file,
    };
    use std::fs;

    let mut shell = Shell::sized("loot-over-notes", Seed::Campaign, 1920., 1080.);
    ready(&mut shell);
    let encounter = shell.note("Encounters/Shrine of Cinders.md");
    let before = fs::read_to_string(&encounter).unwrap();
    let loot = format!("{before}\n## Loot\n\n- 2× Veilglass Lantern\n");
    fs::write(&encounter, &loot).unwrap();
    reload(&mut shell);
    new_session_on_page(&mut shell, "Ford");
    let file = session_file(&mut shell);
    let copy = file.with_file_name("Second.md");
    let third = file.with_file_name("Third.md");
    let original = fs::read(&file).unwrap();
    fs::copy(&file, &copy).unwrap();
    shell.refresh_sessions();
    shell.click("Make Second.md a separate session");
    let split = fs::read(&copy).unwrap();
    assert_ne!(split, original);
    shell.click("Encounters");
    shell.press("ctrl-j");
    shell.expect_unclipped("Close Notes");
    shell.expect_unclipped("Note text");
    let selected = shell.selected_session().unwrap();
    let link = "Open 2 × Veilglass Lantern in Lookup";
    let refused = "Second.md and Third.md share a session ID. Move Third.md out of the session folder, then try Undo again.";
    // Closing Lookup gives the keyboard back to its opener, even when Notes comes back.
    assert!(note_has_keyboard(&mut shell, true));
    shell.press("ctrl-k");
    shell.expect_unclipped("Close Lookup");
    shell.expect_focus(crate::lookup::SEARCH_NAME);
    shell.press("ctrl-w");
    assert!(note_has_keyboard(&mut shell, true));
    shell.click(link);
    shell.expect_unclipped("Close Lookup");
    shell.expect_unclipped(link);
    shell.press("ctrl-w");
    shell.expect_unclipped("Note text");
    shell.capture("loot-over-notes__opener__1920x1080");
    assert!(
        !note_has_keyboard(&mut shell, true),
        "the waiting note took the keyboard from the loot link"
    );
    shell.expect_focus(link);
    shell.press("enter");
    shell.expect_unclipped("Close Lookup");
    shell.press("escape");
    shell.expect_unclipped("Note text");
    shell.expect_focus(link);
    for by_key in [false, true] {
        shell.click("Note text");
        shell.click(link);
        if by_key {
            shell.press("f6");
            shell.tab_into("Close Lookup", 6);
            shell.expect_focus("Close Lookup");
            shell.press("enter");
        } else {
            shell.click("Close Lookup");
        }
        shell.expect_unclipped("Note text");
        shell.expect_focus(link);
    }
    // Ctrl+K goes into the panel just as F6 does. Closing it returns to the same link.
    shell.click("Note text");
    shell.click(link);
    shell.press("ctrl-k");
    shell.expect_focus(crate::lookup::SEARCH_NAME);
    shell.press("ctrl-w");
    shell.expect_focus(link);
    // A deliberate move to the search survives the close.
    shell.press("enter");
    shell.expect_unclipped("Close Lookup");
    let search = "Search encounters, groups and fights by name";
    shell.click(search);
    shell.expect_focus(search);
    shell.press("ctrl-w");
    shell.expect_unclipped("Note text");
    shell.expect_focus(search);
    // Asking for waiting Notes directly still puts the caret in the note.
    shell.click(link);
    shell.press("ctrl-j");
    assert!(note_has_keyboard(&mut shell, true));
    // A sync removes the opener while the DM is searching. The note is still there.
    shell.click(link);
    shell.click(crate::lookup::SEARCH_NAME);
    fs::write(&encounter, &before).unwrap();
    shell.update_and_notify(|root| root.app.encounters.reload());
    shell.expect_no_target(link, "the loot line went away");
    shell.expect_focus(crate::lookup::SEARCH_NAME);
    shell.press("ctrl-w");
    assert!(note_has_keyboard(&mut shell, true));
    fs::write(&encounter, &loot).unwrap();
    shell.update_and_notify(|root| root.app.encounters.reload());
    shell.expect_unclipped(link);
    for from_loot in [false, true] {
        if from_loot {
            shell.scroll_into_view(link);
            shell.click(link);
            assert_eq!(
                shell.lookup_entry_name().as_deref(),
                Some("Veilglass Lantern")
            );
        } else {
            shell.press("ctrl-k");
        }
        shell.click("Select Shrine of Cinders");
        shell.expect_unclipped("Close Lookup");
        shell.expect_no_target("Close Notes", "Lookup covers Notes");
        assert!(!shell.read_window(|window, _| crate::gui::kit::field::typing(window)));
        shell.press("ctrl-z");
        shell.settle();
        if from_loot {
            shell.capture("loot-over-notes__undo__1920x1080");
        }
        assert!(
            fs::read(&copy).unwrap() == split,
            "first press changed the hidden session"
        );
        shell.expect_contains("Second.md is now a separate session.");
        shell.expect_contains("Press again to undo.");
        shell.expect_unclipped("Notes (waiting)");
        if from_loot {
            // A sync copy arrives before the second press. The reply comes on the next poll.
            fs::copy(&copy, &third).unwrap();
            shell.press("ctrl-z");
            shell.settle();
            shell.expect_words(refused);
            shell.expect_unclipped("Close Lookup");
            shell.expect_no_target("Close Notes", "the refusal stays on the current page");
            shell.capture("loot-over-notes__refused__1920x1080");
            assert_eq!(fs::read(&copy).unwrap(), split);
            assert_eq!(fs::read(&third).unwrap(), split);
        }
        shell.press("escape");
        shell.expect_unclipped("Close Notes");
        shell.expect_no_target("Close Lookup", "Escape closes the visible panel");
        assert_eq!(shell.selected_session(), Some(selected));
    }
    // After the sync copy is removed, one press outside the editor retries the visible action.
    shell.expect_contains(refused);
    shell.expect_unclipped("Note text");
    shell.capture("loot-over-notes__visible__1920x1080");
    fs::remove_file(&third).unwrap();
    shell.click("Select Shrine of Cinders");
    shell.press("ctrl-z");
    shell.settle();
    assert_eq!(fs::read(&copy).unwrap(), original);
    assert_eq!(fs::read(&file).unwrap(), original);
    assert_eq!(fs::read_to_string(&encounter).unwrap(), loot);
}

/// What `Now` tells of the two wolves of Bridge Ambush, in the order of the fight.
fn wolves_now(shell: &mut Shell) -> [String; 2] {
    shell.settle();
    let texts = shell.texts().into_iter().map(|(text, _)| text);
    let all: Vec<_> = texts.collect();
    let now = all.iter().position(|text| text == "Now");
    let texts = &all[now.unwrap_or_else(|| panic!("no Now in {all:?}"))..];
    // The HP follows the name, so each row starts one text before it.
    let starts: Vec<_> = (1..texts.len())
        .filter(|at| texts[*at].starts_with("HP "))
        .map(|at| at - 1)
        .collect();
    let ends = starts.iter().skip(1).copied().chain([texts.len()]);
    let rows = starts.iter().zip(ends);
    let rows = rows.map(|(start, end)| texts[*start..end].join("\n"));
    let wolves: Vec<_> = rows.filter(|row| row.starts_with("Cinder Wolf")).collect();
    let wolves: Result<[String; 2], _> = wolves.try_into();
    wolves.unwrap_or_else(|_| panic!("no two wolves in {texts:?}"))
}

/// A file can hold another fight while the first one is open. Each has its own row.
#[test]
fn a_file_with_another_fight_keeps_its_own_state() {
    let mut shell = Shell::new("encounter-other-fight", Seed::Campaign);
    ready(&mut shell);
    let path = shell.read_app(|app| app.encounters.paused_run().unwrap().path.clone());
    // A double click on the menu button of its row does not open the fight.
    let more = shell.target_starting(&*format!("id:menu:{}", path.display()));
    let more = shell.scroll_into_view(&more);
    shell.click_at_count(more, 1);
    shell.click_at_count(more, 2);
    assert_eq!(
        shell.page(),
        Page::Encounters,
        "a double click on the menu button"
    );
    shell.press("escape");
    shell.click_starting("id:resume:");
    assert_eq!(shell.page(), Page::Run);
    let bytes = std::fs::read(&path).unwrap();
    let mut other: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    other["id"] = uuid::Uuid::from_u128(18).to_string().into();
    other["name"] = "Second Fight".into();
    let all = other["state"]["participants"].as_array_mut().unwrap();
    let hurt = all.iter_mut().find(|p| p["hp"] == 13).unwrap();
    hurt["hp"] = 5.into();
    std::fs::write(&path, serde_json::to_vec(&other).unwrap()).unwrap();
    ready(&mut shell);
    reload(&mut shell);
    let ledger = ledger(&mut shell);
    let ids = ledger.rows.iter().filter(|row| row.id.starts_with("run:"));
    let ids: std::collections::BTreeSet<_> = ids.map(|row| &row.id).collect();
    assert_eq!(ids.len(), 2, "each fight has its own row: {ids:?}");
    for (name, hp) in [
        ("Second Fight", "HP 5/22"),
        ("Bridge Ambush", "HP 13/22"),
        ("Second Fight", "HP 5/22"),
    ] {
        shell.click(&format!("Select {name}"));
        let [hurt, _] = wolves_now(&mut shell);
        assert!(hurt.contains(hp), "{name}: {hurt}");
    }
}

#[test]
fn deleting_an_encounter_without_trash_waits_for_a_choice() {
    use splat_campaign::file_batch::trash::set_test_trash;

    let views = crate::gui::harness::layouts("note-delete", Seed::Plain, |shell| {
        let note = "Encounters/Mill Raid.md";
        empty_encounter(shell, note);
        ready(shell);
        set_test_trash(Default::default());
        shell.click("Select Mill Raid");
        let path = shell.note(note);
        let original = std::fs::read(&path).unwrap();
        shell.press("delete");
        assert!(path.exists(), "Delete needs a choice on this disk");
        shell.expect_unclipped("Keep the file");
        let button = shell.expect_unclipped("Delete for good");
        shell.capture_layout("note-delete");
        shell.press("enter");
        assert_eq!(std::fs::read(&path).unwrap(), original);
        shell.click("Select Mill Raid");
        shell.press("delete escape");
        assert!(path.exists());
        shell.click("Select Mill Raid");
        shell.press("delete");
        shell.click("Delete for good");
        assert!(!path.exists());
        undo_recent(shell, "Undo delete encounter Mill Raid");
        assert_eq!(std::fs::read(&path).unwrap(), original);
        button.origin.x
    });
    // Both choices fit at the minimum. The dialog stays centred as the window grows.
    assert!(views.minimum < views.compact && views.compact < views.desktop);
    assert!(views.desktop < views.full_4k);
    assert_eq!(views.minimum, views.narrow);
    assert_eq!(views.desktop, views.tall);
}

#[test]
fn a_group_without_trash_waits_for_save_and_checks_the_answer_again() {
    use splat_campaign::file_batch::trash::set_test_trash;
    let mut shell = Shell::new("owned-group-delete", Seed::OwnedGroups);
    ready(&mut shell);
    open_encounter(&mut shell, "Shrine of Cinders");
    let group = shell.note("Encounter Groups/Shrine Reserve.md");
    let parent = shell.note("Encounters/Shrine of Cinders.md");
    let saved = std::fs::read_to_string(&group).unwrap();
    let before = std::fs::read(&parent).unwrap();
    set_test_trash(Default::default());
    let remove = |shell: &mut Shell| {
        shell.scroll_into_view("More actions for Shrine Reserve");
        shell.click_through(&["More actions for Shrine Reserve", "Delete group"]);
        assert!(group.exists() && shell.own_groups().is_empty());
    };
    remove(&mut shell);
    shell.replace_in("Encounter name", "Pit");
    shell.press("ctrl-s");
    shell.settle();
    assert!(group.exists(), "Ctrl+S must ask before deleting for good");
    assert_eq!(std::fs::read(&parent).unwrap(), before);
    shell.expect_unclipped("Keep the file");
    shell.expect_unclipped("Delete for good");
    shell.capture("owned-group-delete__confirm__1200x800");
    shell.press("enter");
    shell.settle();
    assert_eq!(shell.own_groups(), [("Shrine Reserve".into(), 1)]);
    remove(&mut shell);
    shell.click("Save encounter");
    let outside = saved.clone() + "\nBy hand.\n";
    std::fs::write(&group, &outside).unwrap();
    shell.click("Delete for good");
    shell.settle();
    assert_eq!(std::fs::read_to_string(&group).unwrap(), outside);
    assert_eq!(std::fs::read(&parent).unwrap(), before);
    std::fs::write(&group, &saved).unwrap();
    shell.click("Save encounter");
    shell.expect_unclipped("Delete for good");
    shell.click("Delete for good");
    shell.settle();
    assert!(!group.exists());
    assert!(std::fs::read_to_string(&parent).unwrap().contains("Pit"));
    undo_recent(&mut shell, "Undo delete group Shrine Reserve");
    shell.settle();
    assert_eq!(std::fs::read_to_string(&group).unwrap(), saved);
    assert_eq!(shell.own_groups(), [("Shrine Reserve".into(), 1)]);
}

#[test]
fn save_and_start_needs_a_fresh_answer_for_each_group() {
    let mut shell = Shell::new("owned-group-start", Seed::OwnedGroups);
    let first = shell.note("Encounter Groups/Shrine Reserve.md");
    let second = shell.note("Encounter Groups/Watch.md");
    let text = std::fs::read_to_string(&first).unwrap();
    let id = splat::content::file_id(&text).whole().unwrap();
    let other = text
        .replace(&id.to_string(), &uuid::Uuid::from_u128(77).to_string())
        .replace("Shrine Reserve", "Watch");
    std::fs::write(&second, &other).unwrap();
    ready(&mut shell);
    reload(&mut shell);
    open_encounter(&mut shell, "Shrine of Cinders");
    splat_campaign::file_batch::trash::set_test_trash(Default::default());
    for name in ["Shrine Reserve", "Watch"] {
        let menu = format!("More actions for {name}");
        shell.scroll_into_view(&menu);
        shell.click_through(&[&menu, "Delete group"]);
    }
    shell.click("Save and start");
    assert!(
        first.exists() && second.exists(),
        "no deletion before the answers"
    );
    shell.click("Delete for good");
    shell.settle();
    assert_eq!(std::fs::read_to_string(&first).unwrap(), text);
    assert_eq!(std::fs::read_to_string(&second).unwrap(), other);
    assert!(!shell.read_app(|app| app.encounters.has_run()));
    shell.expect_unclipped("Keep the file");
    shell.capture("owned-group-start__second__1200x800");
    shell.press("enter");
    shell.settle();
    assert_eq!(shell.own_groups(), [("Watch".into(), 1)]);
    shell.click("Save and start");
    shell.expect_unclipped("Delete for good");
    shell.click("Delete for good");
    shell.settle();
    assert_eq!(shell.page(), Page::Run);
    assert!(!first.exists());
    assert_eq!(std::fs::read_to_string(&second).unwrap(), other);
}

/// The acts of a row: what takes the place of a deleted one, its name and its plan.
#[test]
fn a_row_is_deleted_renamed_and_planned() {
    use crate::gui::pages::sessions::tests::folder_mode;

    let mut shell = Shell::new("encounter-row-acts", Seed::Plain);
    let campaign = shell.campaign();
    let note = |name: &str| format!("Encounters/{name}.md");
    for name in ["Mill Raid", "Watch Post"] {
        empty_encounter(&mut shell, &note(name));
    }
    ready(&mut shell);
    let active = |shell: &mut Shell| active_row(shell).map(|(.., name)| name);
    let runs =
        |shell: &mut Shell| shell.read_app(|app| app.encounters.saved_files().iter().count());
    let saved = runs(&mut shell);

    // The next row of the group takes the place of a deleted one, else the one before it.
    shell.click("Select Mill Raid");
    let mill = std::fs::read(shell.note(&note("Mill Raid"))).unwrap();
    let post = std::fs::read(shell.note(&note("Watch Post"))).unwrap();
    shell.key_down("delete");
    assert_eq!(active(&mut shell).as_deref(), Some("Watch Post"));
    shell.repeat_key("delete");
    shell.key_down("delete");
    shell.key_up("delete");
    assert_eq!(active(&mut shell).as_deref(), Some("Watch Post"));
    assert_eq!(
        std::fs::read(shell.note(&note("Watch Post"))).unwrap(),
        post
    );
    shell.press("delete");
    assert_eq!(active(&mut shell).as_deref(), Some("Shrine of Cinders"));
    // The section is empty now. A paused fight is no neighbour, so the key has nothing to delete.
    shell.press("delete");
    assert_eq!(active(&mut shell), None);
    shell.press("delete");
    assert_eq!(runs(&mut shell), saved);
    shell.capture("encounter-row-acts__01-section-emptied__1200x800");
    shell.click("New encounter");
    shell.press("ctrl-z");
    assert!(
        !shell.note(&note("Shrine of Cinders")).exists(),
        "the editor covers the list"
    );
    shell.expect_contains("Press again to undo.");
    shell.click("Back to encounters");
    for name in ["Shrine of Cinders", "Watch Post", "Mill Raid"] {
        let undo = format!("Undo delete encounter {name}");
        undo_recent(&mut shell, &undo);
        assert_eq!(
            active(&mut shell).as_deref(),
            Some(name),
            "the row that came back"
        );
    }
    let mill_file = shell.note(&note("Mill Raid"));
    assert_eq!(std::fs::read(&mill_file).unwrap(), mill);

    // A fight in progress asks first.
    shell.click("Select Bridge Ambush");
    shell.press("delete");
    shell.expect_words("Delete the fight “Bridge Ambush”?");
    shell.capture("encounter-row-acts__02-delete-fight__1200x800");
    shell.press("escape");
    assert_eq!(runs(&mut shell), saved);
    let fight = shell.read_app(|app| {
        let mut runs = app.encounters.paused_runs();
        runs.find(|run| run.encounter == "Bridge Ambush")
            .unwrap()
            .path
            .clone()
    });
    let trashed = shell.home().join(".data/Trash/files");
    let trashed = trashed.join(fight.file_name().unwrap());
    let kept = std::fs::read(&fight).unwrap();
    shell.press("delete");
    shell.click("Delete the fight");
    assert_eq!(runs(&mut shell), saved - 1);
    assert_eq!(
        std::fs::read(&trashed).ok().as_ref(),
        Some(&kept),
        "the Log and the notes are in the Trash"
    );
    assert_eq!(active(&mut shell).as_deref(), Some("Ambush at the Ropes"));
    shell.expect_words("Deleted the saved fight of “Bridge Ambush”.");
    undo_recent(&mut shell, "Undo delete fight “Bridge Ambush”");
    assert_eq!(runs(&mut shell), saved);
    assert_eq!(active(&mut shell).as_deref(), Some("Bridge Ambush"));
    assert_eq!(std::fs::read(&fight).unwrap(), kept);
    assert!(!trashed.exists(), "Undo clears the Trash copy");
    shell.without_trash(|shell| {
        for (answer, left) in [("Keep the file", saved), ("Delete for good", saved - 1)] {
            shell.click("Select Bridge Ambush");
            shell.press("delete");
            shell.click("Delete the fight");
            assert_eq!(std::fs::read(&fight).unwrap(), kept, "a question first");
            shell.expect_unclipped("Keep the file");
            shell.click(answer);
            assert_eq!(runs(shell), left, "{answer}");
        }
        assert!(!fight.exists() && !trashed.exists());
        undo_recent(shell, "Undo delete fight “Bridge Ambush”");
        assert_eq!(std::fs::read(&fight).unwrap(), kept);
    });

    // The menu button of a row chooses the row, so the next key of the list is for that row.
    shell.click("Select Mill Raid");
    let more = shell.target_starting("id:menu:Encounters/Watch Post.md");
    shell.click(&more);
    shell.press("escape");
    assert_eq!(active(&mut shell).as_deref(), Some("Watch Post"));
    shell.press("f2");
    shell.expect_words("Rename “Watch Post”");
    shell.press("escape");
    // Enter on the button does the same. The keyboard is in the list again after the question.
    let more = shell.target_starting("id:menu:Encounters/Mill Raid.md");
    let reached = (0..12).any(|_| {
        shell.press("shift-tab");
        let at = shell.bounds(&more);
        crate::gui::kit::probe::focused().is_some_and(|(focused, _)| at == Some(focused))
    });
    assert!(reached, "Shift+Tab goes back to the menu button");
    shell.press("enter");
    shell.press("escape f2");
    shell.expect_words("Rename “Mill Raid”");
    shell.press("escape");
    shell.press("f2");
    shell.expect_words("Rename “Mill Raid”");
    shell.press("escape");

    // F2 gives a new name. The file keeps its path.
    shell.click("Select Mill Raid");
    shell.press("f2");
    shell.expect_focus("New name");
    shell.capture("encounter-row-acts__03-rename__1200x800");
    shell.type_text("Burned Mill");
    shell.press("enter");
    assert_eq!(active(&mut shell).as_deref(), Some("Burned Mill"));
    shell.expect_words("Renamed “Mill Raid” to “Burned Mill”.");
    let renamed = std::fs::read_to_string(&mill_file).unwrap();
    assert!(renamed.contains("splat_name: Burned Mill"), "{renamed}");
    // Undo and Redo must also update the clean editor that opened after the rename.
    shell.click("id:edit:Encounters/Mill Raid.md");
    assert_eq!(shell.draft_name().as_deref(), Some("Burned Mill"));
    assert!(!shell.encounter_dirty());
    undo_recent(&mut shell, "Undo rename Burned Mill");
    shell.settle();
    reads_done(&mut shell);
    assert_eq!(std::fs::read(&mill_file).unwrap(), mill);
    assert_eq!(shell.draft_name().as_deref(), Some("Mill Raid"));
    assert!(!shell.encounter_dirty());
    shell.capture("encounter-row-acts__03a-undo-in-editor__1200x800");
    shell.press("ctrl-shift-z");
    shell.settle();
    reads_done(&mut shell);
    assert_eq!(std::fs::read_to_string(&mill_file).unwrap(), renamed);
    assert_eq!(shell.draft_name().as_deref(), Some("Burned Mill"));
    assert!(!shell.encounter_dirty());
    shell.press("alt-left");
    // A plan that says the visible name keeps the fight and the DM's words after a new name.
    let session = crate::sessions::folder(&campaign)
        .unwrap()
        .join("Session 8.md");
    let plan = std::fs::read_to_string(&session).unwrap();
    let with = |link: &str| {
        let after = plan.replacen(
            "## Plan for tonight\n",
            &format!("## Plan for tonight\n\n- {link}\n"),
            1,
        );
        assert_ne!(after, plan);
        after
    };
    std::fs::write(&session, with("[[Burned Mill]]")).unwrap();
    reload(&mut shell);
    let planned = |shell: &mut Shell, name: &str| {
        let ledger = ledger(shell);
        let row = ledger.rows.iter().find(|row| row.name == name);
        row.unwrap().sessions.contains("Session 8")
    };
    assert!(planned(&mut shell, "Burned Mill"));

    // One missed folder listing hides the plan until the next good scan.
    let folder = session.parent().unwrap();
    let before = std::fs::read(&session).unwrap();
    shell.capture_step("encounter-row-acts__plan-before");
    folder_mode(folder, 0o300);
    shell.focus_window_again();
    shell.capture_step("encounter-row-acts__plan-denied");
    folder_mode(folder, 0o700);
    assert!(shell.read_app(|app| app.sessions.folder_missing()));
    assert!(!planned(&mut shell, "Burned Mill"));
    shell.expect_no_target("Session 8", "a stale plan has no link");
    shell.focus_window_again();
    shell.capture_step("encounter-row-acts__plan-restored");
    assert!(shell.read_app(|app| app.sessions.folder_fault().is_none()));
    assert!(planned(&mut shell, "Burned Mill"));
    shell.expect_contains("Next session");
    shell.expect_unclipped("Session 8");
    shell.press("f5");
    shell.capture_step("encounter-row-acts__plan-retry");
    assert!(planned(&mut shell, "Burned Mill"));
    assert_eq!(std::fs::read(&session).unwrap(), before);

    // Four more plans say the old name, one in each form of a link. The last link leads elsewhere.
    let id = splat_content::content::file_id(&renamed).whole().unwrap();
    let more = [
        (9, "[[../Encounters/Mill Raid|Burned Mill]]".to_owned()),
        (10, format!("[[{id}|burned mill]]")),
        (11, "[Burned Mill](../Encounters/Mill%20Raid.md)".to_owned()),
        (12, "[[Encounters/Watch Post|Burned Mill]]".to_owned()),
    ];
    let of = |number: u32| session.with_file_name(format!("Session {number}.md"));
    for (number, link) in &more {
        let id = uuid::Uuid::from_u128((*number).into());
        let front = format!("---\nsession_id: {id}\nsession_number: {number}\n---\n");
        std::fs::write(of(*number), format!("{front}- {link}\n")).unwrap();
    }
    shell.refresh_sessions();
    shell.click("Select Burned Mill");
    shell.press("f2");
    shell.type_text("Old Mill");
    shell.press("enter");
    shell.settle();
    let moved = with("[[Encounters/Mill Raid|Burned Mill]]");
    assert_eq!(std::fs::read_to_string(&session).unwrap(), moved);
    // Sessions 8 to 11 count, and session 12 does not.
    let first = [11, 10, 9].map(|number| format!("Sessions/Session {number}.md"));
    shell.expect_contains(&format!(
        "Links in {} and 1 more still show “Burned Mill”.",
        first.join(", ")
    ));
    shell.capture("encounter-row-acts__03b-link-words__1200x800");
    shell.click("Copy file list");
    let list = [11, 10, 9, 8].map(|number| format!("Sessions/Session {number}.md"));
    assert_eq!(shell.clipboard_text(), Some(list.join("\n")));
    more.iter()
        .for_each(|(number, _)| std::fs::remove_file(of(*number)).unwrap());
    shell.refresh_sessions();
    reload(&mut shell);
    assert!(planned(&mut shell, "Old Mill"));
    // A plain note has the old name too, so a link by that name can mean the place. The dialog and
    // Undo both keep the name.
    let place = campaign.path.join("Places/Old Mill.md");
    splat_campaign::file_batch::outside::create(&place, "The old mill by the river.\n").unwrap();
    std::fs::write(&session, with("[[Old Mill]]")).unwrap();
    reload(&mut shell);
    let old_mill = std::fs::read_to_string(&mill_file).unwrap();
    let kept = "Nothing was renamed. A session plan links “Old Mill” by its name.";
    undo_recent(&mut shell, "Undo rename Old Mill");
    shell.expect_contains(kept);
    assert_eq!(std::fs::read_to_string(&mill_file).unwrap(), old_mill);
    shell.click("Select Old Mill");
    shell.press("f2");
    shell.type_text("New Mill");
    shell.press("enter");
    shell.expect_contains(kept);
    shell.press("escape");
    assert_eq!(std::fs::read_to_string(&mill_file).unwrap(), old_mill);
    let by_name = std::fs::read_to_string(&session).unwrap();
    assert_eq!(by_name, with("[[Old Mill]]"));
    // With one note of that name, Undo moves the link as the rename does.
    std::fs::remove_file(&place).unwrap();
    reload(&mut shell);
    undo_recent(&mut shell, "Undo rename Old Mill");
    shell.settle();
    assert_eq!(std::fs::read_to_string(&mill_file).unwrap(), renamed);
    let moved = with("[[Encounters/Mill Raid|Old Mill]]");
    assert_eq!(std::fs::read_to_string(&session).unwrap(), moved);
    shell.expect_contains("A link in Sessions/Session 8.md still shows “Old Mill”.");
    shell.press("ctrl-shift-z");
    shell.settle();
    assert_eq!(std::fs::read_to_string(&mill_file).unwrap(), old_mill);
    // Two encounters have the old name.
    let other = std::fs::read_to_string(shell.note(&note("Watch Post"))).unwrap();
    let other = other.replace("splat_name: Watch Post", "splat_name: Old Mill");
    std::fs::write(shell.note(&note("Watch Post")), other).unwrap();
    std::fs::write(&session, with("[[Old Mill]]")).unwrap();
    reload(&mut shell);
    shell.expect_contains("Planned by name. 2 encounters have this name.");
    shell.click("Select Old Mill · Encounters/Mill Raid.md");
    shell.press("f2");
    shell.type_text("New Mill");
    shell.press("enter");
    shell.expect_contains(kept);
    assert_eq!(
        std::fs::read_to_string(&session).unwrap(),
        with("[[Old Mill]]")
    );
    shell.press("escape");
    std::fs::write(&session, &plan).unwrap();
    std::fs::write(shell.note(&note("Watch Post")), &post).unwrap();
    std::fs::write(&mill_file, &mill).unwrap();
    reload(&mut shell);
    shell.click("Select Mill Raid");
    // An outside change after the list was read keeps the file.
    shell.press("f2");
    let outside = [mill.as_slice(), b"\nMy words.\n"].concat();
    std::fs::write(&mill_file, &outside).unwrap();
    shell.type_text("Lost Mill");
    shell.press("enter");
    shell.expect_words("“Mill Raid” changed on disk. Nothing was renamed.");
    assert_eq!(std::fs::read(&mill_file).unwrap(), outside);
    shell.press("escape");
    std::fs::write(&mill_file, &mill).unwrap();
    reload(&mut shell);

    // The encounters of the next session stand first, and a row goes into its plan.
    let under = |shell: &mut Shell, name: &str| {
        let ledger = ledger(shell);
        let row = ledger.rows.iter().find(|row| row.name == name);
        row.map(|row| row.under.clone()).unwrap_or_default()
    };
    assert_eq!(under(&mut shell, "Shrine of Cinders"), "Next session");
    assert_eq!(under(&mut shell, "Mill Raid"), "Other encounters");
    shell.click("Select Mill Raid");
    shell.screen_reader();
    shell.expect_accessible_focus("Select Mill Raid");
    shell.press("shift-f10");
    shell.capture("encounter-row-acts__04-row-menu__1200x800");
    shell.click("Plan in Session 8");
    shell.settle();
    let planned = std::fs::read_to_string(&session).unwrap();
    assert!(
        planned.contains("- [[Encounters/Mill Raid|Mill Raid]]\n"),
        "{planned}"
    );
    let near = ledger(&mut shell);
    let near = near.rows.iter().filter(|row| row.under == "Next session");
    let near: Vec<_> = near.map(|row| row.name.as_str()).collect();
    assert_eq!(
        near,
        ["Shrine of Cinders", "Mill Raid"],
        "in the order of the plan"
    );
    shell.capture("encounter-row-acts__05-planned__1200x800");
    undo_recent(&mut shell, "Undo add Mill Raid to the plan");
    assert_eq!(std::fs::read_to_string(&session).unwrap(), plan);
    assert_eq!(under(&mut shell, "Mill Raid"), "Other encounters");
    // Two visits to one tab say which row they showed, and Back shows that row.
    shell.click("Select Mill Raid");
    shell.show_page(Page::World);
    shell.show_page(Page::Encounters);
    shell.click("Select Shrine of Cinders");
    shell.show_page(Page::World);
    shell.right_click("Go back");
    shell.capture("encounter-row-acts__06-visits__1200x800");
    shell.expect_words("Mill Raid");
    shell.expect_words("Shrine of Cinders");
    shell.press("escape alt-left alt-left alt-left");
    assert_eq!(active(&mut shell).as_deref(), Some("Mill Raid"));
    // The menu says the name of now, also after a change that the list did not show.
    shell.press("alt-right alt-right alt-right");
    std::fs::write(&mill_file, &renamed).unwrap();
    shell.update_app(|app| app.encounters.reload());
    shell.settle();
    assert_eq!(shell.read_app(|app| app.page), Page::World);
    shell.right_click("Go back");
    let rows = |shell: &mut Shell| -> Vec<String> {
        let texts = shell.texts();
        let menu = crate::gui::kit::probe::layout::menu_bounds().expect("the menu of Back");
        let items = texts
            .into_iter()
            .filter(|(_, at)| menu.contains(&at.center()));
        // The page behind the menu has words too.
        let known = [
            "Mill Raid",
            "Burned Mill",
            "Shrine of Cinders",
            "New encounter",
        ];
        let rows = items.map(|(words, _)| words);
        rows.filter(|words| known.contains(&words.as_str()))
            .collect()
    };
    assert_eq!(rows(&mut shell), ["Shrine of Cinders", "Burned Mill"]);
    shell.press("escape");
    std::fs::write(&mill_file, &mill).unwrap();
    shell.update_app(|app| app.encounters.reload());
    shell.settle();
    // An editor that another page opened is not what the list showed.
    shell.press("alt-left alt-left alt-left");
    assert_eq!(active(&mut shell).as_deref(), Some("Mill Raid"));
    shell.click_through(&["Session", "Events"]);
    shell.click_through(&["More actions for Shrine of Cinders", "Edit encounter"]);
    assert_eq!(shell.draft_name().as_deref(), Some("Shrine of Cinders"));
    shell.press("alt-left alt-left");
    assert_eq!(active(&mut shell).as_deref(), Some("Mill Raid"));
    // The menu goes to the row that it names, also from an open editor.
    shell.click_through(&["World", "Encounters"]);
    shell.click("id:edit:Encounters/Shrine of Cinders.md");
    shell.right_click("Go back");
    let (_, item) = shell.unique_text(|text, _| text == "Mill Raid").unwrap();
    shell.click_at(item.center());
    assert_eq!(active(&mut shell).as_deref(), Some("Mill Raid"));
    // An untouched form leaves no row. The menu and the step show the row from before it.
    shell.click_through(&["World", "Encounters", "Select Shrine of Cinders"]);
    shell.press("ctrl-n");
    shell.right_click("Go back");
    let nearest = rows(&mut shell).into_iter().next();
    assert_eq!(nearest.as_deref(), Some("Shrine of Cinders"));
    shell.press("escape alt-left");
    assert_eq!(active(&mut shell).as_deref(), Some("Shrine of Cinders"));
    // The list and the Add menu of the plan refuse the same link, with the same reason.
    empty_encounter(&mut shell, "Ash.md");
    let id = shell.update(|_, _, _| crate::hermetic::new_uuid());
    let fields = format!(
        "splat_id: {id}\nsplat_kind: encounter_group\nsplat_name: Ash\nsplat_encounter_group:\n  side: enemies\n  members:\n  - creature: {{key: 'dnd2024:creatures/goblin_warrior'}}\n"
    );
    let path = "Encounters/Ash.md";
    let text = splat::content::formats::fixture(path, &fields, "").unwrap();
    crate::test_support::write_note_fixture(&campaign.path, path, None, &text).unwrap();
    reload(&mut shell);
    shell.click("Select Ash");
    shell.press("shift-f10");
    shell.click("Plan in Session 8");
    shell.expect_contains("More than one fight or group is named Ash");
    assert_eq!(std::fs::read_to_string(&session).unwrap(), plan);

    // A double click acts as Enter.
    let row = shell.expect_bounds("Select Mill Raid", "its row");
    let at = gpui::point(row.left() + px(40.0), row.center().y);
    shell.click_at_count(at, 1);
    assert!(!shell.encounter_editor_open());
    shell.click_at_count(at, 2);
    assert_eq!(shell.draft_name().as_deref(), Some("Mill Raid"));
    // The editor offers the plan too, while the encounter is in none.
    shell.capture("encounter-row-acts__06-editor__1200x800");
    shell.click("Plan in Session 8");
    assert_eq!(std::fs::read_to_string(&session).unwrap(), planned);
    shell.expect_contains("Added “Mill Raid” to the plan of Session 8");
    shell.expect_no_target("Plan in Session 8", "it is in the plan");
    shell.press("ctrl-z");
    assert_eq!(std::fs::read_to_string(&session).unwrap(), plan);
    // The Undo keeps the words that came from outside, and refuses when its line is another.
    let line = "- [[Encounters/Mill Raid|Mill Raid]]";
    shell.click("Plan in Session 8");
    std::fs::write(&session, format!("{planned}Outside.\n")).unwrap();
    shell.press("ctrl-z");
    let kept = std::fs::read_to_string(&session).unwrap();
    assert_eq!(kept, format!("{plan}Outside.\n"));
    std::fs::write(&session, &plan).unwrap();
    reload(&mut shell);
    shell.click("Plan in Session 8");
    let outside = planned.replace(line, "- At dusk: [[Encounters/Mill Raid|Mill Raid]]");
    assert_ne!(outside, planned);
    std::fs::write(&session, &outside).unwrap();
    shell.press("ctrl-z");
    assert_eq!(std::fs::read_to_string(&session).unwrap(), outside);
    shell.expect_contains("Cannot put the text back in “## Plan for tonight”. The text changed.");
    std::fs::write(&session, &plan).unwrap();
    reload(&mut shell);

    shell.resize(960., 640.);
    shell.expect_unclipped("Plan in Session 8");
    shell.expect_unclipped("Start fight");
    shell.capture("encounter-row-acts__07-editor__960x640");
    // The plan waits for the save in its place, so Save stays under the pointer.
    let save = |shell: &mut Shell| shell.expect_unclipped("Save encounter").center();
    let saved = save(&mut shell);
    shell.replace_in("Encounter name", "Mill Raid at dusk");
    assert_eq!(save(&mut shell), saved);
    shell.expect_unclipped("Plan in Session 8");
    shell.click("Plan in Session 8");
    assert_eq!(std::fs::read_to_string(&session).unwrap(), plan);
    shell.capture("encounter-row-acts__08-unsaved__960x640");
    // The same before the first save. A fight in progress has one more button, and no plan.
    shell.click("Discard");
    shell.click("Back to encounters");
    shell.click("New encounter");
    // The empty one goes away, and is no step for Back.
    shell.press("ctrl-n");
    shell.expect_unclipped("Cancel");
    let first = save(&mut shell);
    shell.replace_in("Encounter name", "Toll Bridge");
    // One step back chooses what was open, not the row from before it.
    shell.press("alt-left");
    assert_eq!(active(&mut shell).as_deref(), Some("Toll Bridge"));
    shell.press("alt-right");
    shell.expect_unclipped("Discard");
    assert_eq!(save(&mut shell), first);
    shell.expect_unclipped("Plan in Session 8");
    shell.click("Save encounter");
    assert_eq!(save(&mut shell), first);
    shell.capture("encounter-row-acts__09-new__960x640");
    let bar = shell.expect_unclipped("Window results");
    let sync = shell.expect_unclipped("Combat sync");
    let undo = "Undo create Toll Bridge";
    shell.expect_unclipped(undo);
    shell.click("Back to encounters");
    open_encounter(&mut shell, "Bridge Ambush");
    shell.replace_in("Encounter name", "Bridge Ambush at dawn");
    shell.expect_unclipped("Save encounter");
    shell.expect_no_target("Plan in Session 8", "its fight is in progress");
    shell.capture("encounter-row-acts__10-fight__960x640");
    assert!(!bar.intersects(&sync), "{bar:?} over Combat sync {sync:?}");
    shell.expect_no_target("Window results", "the save belongs to Toll Bridge");
    shell.expect_unclipped("Add loot to the encounter");
    shell.click("Recent actions");
    shell.expect_unclipped(undo);
}

fn ledger_menu_fits(shell: &mut Shell) {
    let search = shell.expect_unclipped("Search encounters, groups and fights by name");
    let right = search.right() - crate::gui::theme::SCROLL_BAR_WIDTH;
    for action in ["Edit encounter", "Duplicate", "Delete encounter"] {
        let item = shell.expect_unclipped(Query::menu(action));
        assert!(
            item.left() >= search.left() && item.right() <= right,
            "{action} crosses the ledger's scroll lane or splitter: {item:?}, right edge {right:?}"
        );
    }
}

fn expect_duplicate_menu(shell: &mut Shell) {
    shell.expect_unclipped(Query::menu("Delete the saved fight"));
    shell.accessible(
        "MenuItem",
        "Delete the saved fight. Keep one file for this fight.",
    );
}

/// History lists ended runs by session; one opens in place, and a file that does not read is
/// named there.
#[test]
fn history_opens_a_run_in_place() {
    let mut shell = Shell::new("encounter-history", Seed::History);
    ready(&mut shell);
    shell.capture("encounter-history__01-encounters-with-history__1200x800");
    shell.type_in(
        "Search encounters, groups and fights by name",
        "Goblin Crossing",
    );
    shell.expect_bounds("Show log and rewards", "search selects History");
    // Back gives the keyboard to the search, and its end still leads to the tab from before it.
    shell.show_page(Page::World);
    shell.press("alt-left");
    shell.expect_bounds("Show log and rewards", "Back shows the row of the visit");
    shell.expect_focus("Search encounters, groups and fights by name");
    shell.click("Clear encounter search");
    shell.expect_no_target("Show log and rewards", "Clear returns to Ready");
    // Who fought finds a fight, also when its encounter is empty now or is gone.
    shell.type_in(
        "Search encounters, groups and fights by name",
        "cinder wolf",
    );
    shell.click_starting("History ");
    for name in ["Goblin Crossing", "Old Mill Raid"] {
        assert!(lists(&mut shell, name), "a Cinder Wolf fought in {name}");
    }
    shell.click("Clear encounter search");
    shell.click_starting("Ready to run ");
    shell.click_starting("History ");
    shell.expect_words("Final state");
    assert!(!shell.has_target("Copy rewards"));
    shell.expect_unclipped("Start another fight");
    shell.expect_words("You cannot start another fight. Add participants first.");
    shell.capture("encounter-history__02-history-open__1200x800");
    let open = shell.target_starting("id:history-open:");
    shell.click(&open);
    let copy = shell.expect_unclipped("Copy rewards").center().y;
    let title = shell.text_bounds(|words| words == "Fight rewards").unwrap();
    assert!((title.center().y - copy).abs() <= gpui::px(1.), "one line");
    shell.capture("encounter-history__02b-final-state__1200x800");
    shell.click(&open);
    assert!(!shell.has_target("Copy rewards"));
    let unread_run = |shell: &mut Shell| {
        let folder = shell.read_app(|app| {
            let campaign = app.campaigns.active_campaign().unwrap();
            app.encounters.run_directory(&campaign).unwrap()
        });
        let broken = folder.join("Broken run.json");
        std::fs::write(&broken, "{ not a run").unwrap();
        reload(shell);
    };
    unread_run(&mut shell);
    let words =
        "Splat cannot read Broken run.json in the run folder. It can hold an unfinished fight.";
    assert!(shown(&mut shell, words));
    shell.capture_message(
        "encounter-history__03-unreadable-run",
        crate::gui::theme::colors().result.error,
        |line| line == words,
    );
    shell.resize(960., 640.);
    shell.capture("encounter-history__03-unreadable-run__960x640");
    shell.resize(1200., 800.);
    shell.type_in("Search encounters, groups and fights by name", "goblin");
    assert!(!shown(&mut shell, words), "another name leaves it out");
    shell.press("escape");
    open_encounter(&mut shell, "Goblin Crossing");
    shell.type_in("Find a creature or party member", "wolf");
    shell.click("Add Wolf");
    shell.click("Back to encounters");
    shell.click_starting("History ");
    assert!(!shown(
        &mut shell,
        "You cannot start another fight. Add participants first."
    ));
    shell.click("Start another fight");
    assert!(shell.read_app(|app| app.encounters.has_run()));

    let mut narrow = Shell::small("encounter-history", Seed::History);
    ready(&mut narrow);
    let note = narrow.campaign().path.join("Encounters/Goblin Crossing.md");
    let before = std::fs::read(&note).unwrap();
    narrow.click_starting("History ");
    narrow.click(Query::under(
        "encounter-details",
        "More actions for Goblin Crossing",
    ));
    narrow.capture("encounter-history__05-keep-ready__960x640");
    narrow.click("Keep in Ready");
    reads_done(&mut narrow);
    assert!(!narrow.encounter_editor_open());
    assert_ne!(std::fs::read(&note).unwrap(), before);
    assert!(shown(&mut narrow, "Kept “Goblin Crossing” in Ready."));
    narrow.click("Undo change to Ready status for Goblin Crossing");
    reads_done(&mut narrow);
    assert_eq!(std::fs::read(&note).unwrap(), before,);
    narrow.click(Query::under(
        "encounter-details",
        "More actions for Goblin Crossing",
    ));
    narrow.click("Keep in Ready");
    reads_done(&mut narrow);
    narrow.click("Ready to run 2");
    narrow.expect_unclipped("Edit Goblin Crossing");
    // The reason for a key that did nothing ends when the keyboard leaves the list.
    let reason = "Its saved fights keep it. Delete them first.";
    narrow.click("Select Goblin Crossing");
    narrow.press("delete");
    narrow.expect_words(reason);
    let more = Query::under("encounter-details", "More actions for Goblin Crossing");
    narrow.click(more);
    narrow.press("escape");
    // The buttons of the rows are stops on the way.
    let back = (0..12).any(|_| {
        narrow.press("shift-tab");
        narrow.has_target("Keyboard row")
    });
    assert!(back, "Shift+Tab goes back to the list");
    assert!(!narrow.shows_text(reason), "an old reason");
    narrow.click_starting("History ");
    let edited = std::fs::read_to_string(&note).unwrap() + "\n";
    std::fs::write(&note, edited).unwrap();
    narrow.update_app(|app| app.check_files());
    narrow.settle();
    reads_done(&mut narrow);
    let edited = std::fs::read(&note).unwrap();
    narrow.click("Undo change to Ready status for Goblin Crossing");
    reads_done(&mut narrow);
    assert_eq!(std::fs::read(&note).unwrap(), edited,);

    let run = narrow.read_app(|app| {
        let runs = app.encounters.saved_runs();
        runs.iter()
            .find(|run| run.encounter == "Goblin Crossing")
            .unwrap()
            .target()
    });
    let id = run.id.unwrap();
    let copies = ["", " (sync conflict)"]
        .map(|suffix| run.path.with_file_name(format!("{id}{suffix}.json")));
    std::fs::rename(run.path, &copies[0]).unwrap();
    std::fs::copy(&copies[0], &copies[1]).unwrap();
    reload(&mut narrow);
    narrow.type_in(
        "Search encounters, groups and fights by name",
        "Goblin Crossing",
    );
    narrow.click_starting("History ");
    narrow.expect_flush("Edit selected encounter", "Edit encounter");
    narrow.capture("encounter-history__06-two-saves__960x640");
    narrow.screen_reader();
    assert_eq!(
        narrow.accessible("Button", "Continue fight")["description"],
        "Keep one file for this fight."
    );
    narrow.expect_unclipped("Show log and rewards");
    narrow.click(Query::under(
        "encounter-details",
        "More actions for Goblin Crossing",
    ));
    expect_duplicate_menu(&mut narrow);
    narrow.capture("encounter-history__07-two-saves-menu__960x640");
    narrow.press("escape");
    for file in copies {
        let short = file
            .strip_prefix(&narrow.campaign().path)
            .unwrap()
            .display()
            .to_string();
        let line = narrow
            .text_bounds(|words| words.contains(&short))
            .expect("the whole file name");
        assert!(
            line.size.height > px(20.),
            "the file name must wrap: {line:?}"
        );
    }
}

fn shown(shell: &mut Shell, words: &str) -> bool {
    shell.settle();
    shell.shows_text(words)
}

/// Choose `Other…` in the side choice whose id starts with `id`, and type `words`.
fn other_side(shell: &mut Shell, id: &str, words: &str) {
    let choice = crate::gui::kit::probe::unique_name(|name| {
        name.starts_with(id) && !name.ends_with(":hostile")
    })
    .expect("the side selector");
    shell.click(&choice);
    shell.type_in("Other…", words);
    shell.press("enter");
}

/// Press an Undo that the newest result can have taken from the foot of the window.
fn undo_recent(shell: &mut Shell, undo: &str) {
    if !shell.has_target(undo) {
        shell.click("Recent actions");
    }
    shell.click(undo);
}

fn older(shell: &mut Shell) {
    let name = crate::gui::kit::probe::unique_name(|name| {
        name.contains(" older result") && !name.contains(':')
    });
    shell.click(&name.expect("older results"));
}

fn first_add(shell: &mut Shell) -> String {
    shell.target_starting(Query::child("encounter-results", "row-0", "id:add:"))
}

fn open_first_roster_menu(shell: &mut Shell) {
    let key = shell.read_app(|app| app.encounters.roster_slots()[0].0.clone());
    shell.click(&format!("id:roster-menu:{key}-button"));
}

/// What the tests read of the model.
impl Shell {
    fn note(&mut self, path: &str) -> std::path::PathBuf {
        self.campaign().path.join(path)
    }

    pub(crate) fn draft_name(&mut self) -> Option<String> {
        self.read_app(|app| app.encounters.draft_name())
    }

    fn roster_lines(&mut self) -> Vec<RowLine> {
        self.update(|root, _, _| super::row::lines(root, Table::Roster))
    }

    /// Whether the open group has unsaved changes.
    fn group_dirty(&mut self) -> Option<bool> {
        self.read_app(|app| Some(app.encounters.open.group.as_ref()?.dirty()))
    }

    /// The groups of the open encounter that stay with it, and their members.
    fn own_groups(&mut self) -> Vec<(String, usize)> {
        self.read_app(|app| {
            let draft = app.encounters.open.draft.as_ref().unwrap();
            let own = draft.groups.iter();
            let own = own.filter(|group| group.owner() == Some(draft.id));
            own.map(|group| (group.name.clone(), group.rows.len()))
                .collect()
        })
    }

    /// The group that takes what the finder adds.
    fn destination(&mut self) -> Option<String> {
        self.read_app(|app| {
            let groups = app.encounters.add_destinations().into_iter();
            groups
                .filter(|(.., on)| *on)
                .map(|(_, name, _)| name)
                .next()
        })
    }

    /// What stops the open editor and what its last acts said.
    fn said(&mut self) -> Vec<(Tone, String)> {
        self.settle();
        self.read_app(|app| {
            let page = &app.encounters;
            let acts = page
                .open
                .row_acts
                .newest_first()
                .chain(page.acts.newest_first());
            let acts = acts.map(|act| {
                let refused = act.object == "\0refused";
                let tone = if refused { Tone::Error } else { Tone::Info };
                (tone, act.words.clone())
            });
            let fault = page.fault().map(|fault| (fault.tone, fault.words));
            fault.into_iter().chain(acts).collect()
        })
    }

    fn creature_form(&mut self) -> Option<(CreatureFields, Option<String>)> {
        self.read_app(|app| {
            let form = app.encounters.creature_form()?;
            Some((form.fields.clone(), form.error.clone()))
        })
    }

    fn creature_open(&mut self) -> bool {
        self.creature_form().is_some()
    }

    fn encounter_disk(&mut self) -> Option<DiskView> {
        self.read_app(|app| Some(app.encounters.disk_views().into_iter().next()?.1))
    }

    fn member_key(&mut self, at: usize) -> String {
        self.read_app(|app| {
            app.encounters.open.group.as_ref().unwrap().rows[at]
                .key
                .clone()
        })
    }

    fn stat(&mut self, key: &str, label: &str) -> Option<Change> {
        let stat = STATS.iter().find(|stat| stat.label == label).unwrap();
        self.read_app(|app| (stat.of)(&app.encounters.changing(key)?.values.ok()?))
    }

    fn roster_names(&mut self) -> Option<Vec<String>> {
        self.read_app(|app| app.encounters.roster_names())
    }

    fn group_members(&mut self) -> Option<Vec<(String, u64)>> {
        self.read_app(|app| app.encounters.group_members())
    }
}

/// The roster's length in the open draft.
fn roster_len(shell: &mut Shell) -> usize {
    shell.roster_names().map_or(0, |names| names.len())
}

#[test]
fn a_refused_encounter_redo_names_the_encounter_and_copies_both_notes() {
    let mut shell = Shell::sized("encounter-redo", Seed::Campaign, 1200., 1800.);
    ready(&mut shell);
    shell.type_in("New encounter", "North Gate");
    shell.click("New group for this encounter");
    shell.type_text("Outriders");
    shell.press("enter");
    shell.type_text("wolf");
    shell.press("enter");
    shell.click("Add notes");
    let words = "Wait for the signal before opening the gate.";
    shell.type_in("Group notes", words);
    shell.click("Save encounter");
    let file = "Encounters/North Gate.md";
    let encounter = shell.note(file);
    let group = shell.note("Encounter Groups/Outriders.md");
    let saved = std::fs::read_to_string(&encounter).unwrap();
    let wave = std::fs::read_to_string(&group).unwrap();
    assert!(wave.contains(words));
    shell.press("ctrl-z");
    assert!(!encounter.exists() && !group.exists());
    empty_encounter(&mut shell, file);
    let other = std::fs::read_to_string(&encounter).unwrap();
    shell.press("ctrl-shift-z");
    shell.expect_contains("copy the text from Recent actions");
    shell.click("Recent actions");
    let copy = "Copy text · Redo failed · Created “North Gate”.";
    shell.expect_unclipped(copy);
    shell.expect_words("Redo failed · Created “North Gate”.");
    shell.capture_step("encounter-redo__named-copy");
    shell.click(copy);
    shell.expect_clipboard(&format!("{saved}\n{wave}"), "both complete files");
    assert_eq!(std::fs::read_to_string(encounter).unwrap(), other);
    assert!(!group.exists());
}

/// A new encounter: its creatures come from the search, it saves, and its deletion and its copy
/// each have their own Undo.
#[test]
fn a_new_encounter_is_built_saved_and_removed() {
    let mut shell = Shell::new("encounter-build", Seed::Campaign);
    ready(&mut shell);
    let before_saved = shell.read_app(|app| app.encounters.saved_names());
    shell.click("New encounter");
    // A form that the DM did not change has nothing to discard.
    shell.expect_words("No changes");
    shell.expect_unclipped("id:encounter-cancel");
    shell.expect_no_target("id:encounter-discard", "nothing is typed");
    shell.capture("encounter-build__01-untouched__1200x800");
    shell.type_text("Ashfall Crossing");
    shell.expect_words("Unsaved");
    shell.expect_unclipped("id:encounter-discard");
    assert_eq!(shell.draft_name(), Some("Ashfall Crossing".to_owned()));
    shell.capture("encounter-build__02-new-encounter__1200x800");
    let before = roster_len(&mut shell);
    shell.key_down("enter");
    shell.repeat_key("enter");
    shell.key_up("enter");
    assert_eq!(
        roster_len(&mut shell),
        before,
        "holding Enter from the name added a creature"
    );
    shell.click("id:participant-party");
    assert!(shown(&mut shell, "Party in roster"));
    shell.capture("encounter-build__02b-party-source__1200x800");
    let party = roster_len(&mut shell);
    let brannoch = shell
        .roster_lines()
        .iter()
        .position(|row| row.name == "Brannoch Vale")
        .unwrap()
        + 1;
    shell.click("Remove Brannoch Vale from roster");
    shell.expect_bounds("Add Brannoch Vale", "the member can return");
    nearby(
        &mut shell,
        "Matching party members",
        "Brannoch Vale",
        "Add Brannoch Vale",
    );
    assert_eq!(roster_len(&mut shell), party - 1);
    shell.click(&format!(
        "Undo remove Brannoch Vale (row {brannoch} of {party}) · Party"
    ));
    assert_eq!(roster_len(&mut shell), party);
    shell.click("id:participant-creatures");
    shell.type_in("Find a creature or party member", "wolf");
    shell.capture("encounter-build__03-find-creature__1200x800");
    shell.click_through(&["id:encounter-search-clear", "CR", "Name"]);
    shell.type_in("Find a creature or party member", "wolf");
    let before = roster_len(&mut shell);
    let add = first_add(&mut shell);
    shell.click(&add);
    assert_eq!(roster_len(&mut shell), before + 1,);
    shell.click_through(&["id:encounter-search-clear", "Recent"]);
    assert_eq!(first_add(&mut shell), add);
    // Enter moves a row up from far down the list, and the list goes with it.
    shell.click("Find a creature or party member");
    shell.press("pagedown pagedown pagedown enter");
    shell.expect_unclipped("Marked creature");
    shell.click_starting("Undo add ");
    shell.click("Name");
    shell.type_in("Find a creature or party member", "wolf");
    shell.click("Find a creature or party member");
    shell.press("enter");
    let last = |shell: &mut Shell| {
        let rows = shell.roster_lines();
        let row = rows.last().unwrap();
        let all: u64 = rows.iter().map(|row| row.count).sum();
        (all as usize, row.name.clone(), row.count)
    };
    let (participants, wolf, count) = last(&mut shell);
    assert_eq!(
        (participants, count, roster_len(&mut shell)),
        (before + 2, 2, before + 1),
        "Enter adds the best match to its last unchanged row"
    );
    shell.click(&format!("Undo add {wolf}"));
    assert_eq!(last(&mut shell), (before + 1, wolf.clone(), 1));
    let keys = |shell: &mut Shell| {
        let rows = shell.roster_lines().into_iter();
        rows.map(|row| row.key).collect::<Vec<_>>()
    };
    let kept = keys(&mut shell);
    shell.right_click(&add);
    shell.expect_unclipped("Add as a separate row");
    shell.click("Add as a separate row");
    // One press takes back the move of the new row, and the next press takes back the row.
    let added = keys(&mut shell);
    let menu = format!("id:roster-menu:{}-button", added.last().unwrap());
    shell.scroll_into_view(&menu);
    shell.click_through(&[&menu, "Move up"]);
    assert_ne!(keys(&mut shell), added);
    shell.press("ctrl-z");
    assert_eq!(keys(&mut shell), added);
    shell.press("ctrl-z");
    assert_eq!(keys(&mut shell), kept, "the second press only asks");
    shell.right_click(&add);
    shell.click("Add as a separate row");
    assert_eq!(roster_len(&mut shell), before + 2,);
    assert_eq!(last(&mut shell), (before + 2, wolf, 1));
    shell.click("id:encounter-search-clear");
    shell.type_in("Find a creature or party member", "wolf");
    let found = shell.update(|root, _, _| {
        let found = root
            .app
            .encounters
            .results(Roster::Encounter, &Default::default());
        let rows = found.rows.iter();
        rows.map(|row| {
            (
                row.name.clone(),
                !row.in_roster && row.unavailable.is_none(),
            )
        })
        .collect::<Vec<_>>()
    });
    shell.press("down");
    shell.press("shift-f10");
    shell.expect_bounds("Open in Lookup", "the active result’s menu");
    shell.press("escape enter");
    let names = shell.roster_names().unwrap_or_default();
    assert_eq!(
        names.len(),
        before + 3,
        "Enter adds the active result: {names:?}"
    );
    assert_eq!(
        names.last(),
        Some(&found[1].0),
        "the second result: {names:?}"
    );
    assert!(
        names.iter().any(|name| name == "Brannoch Vale"),
        "{names:?}"
    );
    shell.expect_no_target("Add party", "no Add party while the party is in");
    shell.capture("encounter-build__04-creatures-added__1200x800");
    assert!(shell.encounter_dirty());
    shell.click("Save encounter");
    assert!(!shell.encounter_dirty(), "Save writes the draft");
    shell.expect_words("Created “Ashfall Crossing”.");
    shell.expect_unclipped("Undo create Ashfall Crossing");
    shell.capture("encounter-build__05-saved__1200x800");
    shell.press("ctrl-z");
    assert!(!shell.encounter_editor_open() && !lists(&mut shell, "Ashfall Crossing"));
    shell.press("ctrl-shift-z");
    assert!(
        lists(&mut shell, "Ashfall Crossing"),
        "Redo puts the file back"
    );
    shell.click("Select Ashfall Crossing");
    shell.press("enter");
    shell.click("id:encounter-back");
    assert!(!shell.encounter_editor_open());
    shell.press("enter");
    assert_eq!(shell.draft_name().as_deref(), Some("Ashfall Crossing"));
    shell.click("id:encounter-back");
    ready(&mut shell);
    let saved = shell.read_app(|app| app.encounters.saved_names());
    assert_eq!(saved.len(), before_saved.len() + 1);
    // The paused run resumed, then back to the list: the new encounter's Ready row menu.
    let resume = shell.target_starting("id:resume:");
    let at = shell.scroll_into_view(&resume);
    shell.click_at_with(at, gpui::Modifiers::control());
    // The row has nothing to show in Lookup, so Ctrl+click on its button is a click.
    assert!(shell.read_app(|app| app.encounters.run().is_some()));
    ready(&mut shell);
    let menu = shell.target_starting("id:menu:Encounters/Ashfall Crossing");
    shell.click(&menu);
    shell.capture("encounter-build__13-encounter-menu-remove__1200x800");
    ledger_menu_fits(&mut shell);
    shell.click("Delete encounter");
    let after = shell.read_app(|app| app.encounters.saved_names());
    assert_eq!(after.len() + 1, saved.len(), "only that encounter goes");
    shell.capture("encounter-build__14-encounter-removed__1200x800");
    shell.click_starting("id:menu:Encounters/Shrine of Cinders");
    shell.click("Delete encounter");
    let left = shell.read_app(|app| app.encounters.saved_names());
    assert_eq!(left.len() + 2, saved.len(), "{left:?}");
    shell.click("1 older result");
    shell.capture("encounter-build__14b-two-encounters-removed__1200x800");
    // × puts the newest result with the older ones, where its Undo stays.
    shell.click("Dismiss this message");
    shell.expect_target("2 older results", "× keeps the Undo");
    shell.expect_no_target("Dismiss this message", "an older result keeps its Undo");
    shell.click("Undo delete encounter Ashfall Crossing");
    let back = shell.read_app(|app| app.encounters.saved_names());
    assert!(back.contains(&"Ashfall Crossing".into()) && back.len() + 1 == saved.len());
    assert!(!shown(&mut shell, "Deleted encounter “Ashfall Crossing”."));
    shell.click("Undo delete encounter Shrine of Cinders");
    assert_eq!(shell.read_app(|app| app.encounters.saved_names()), saved);
    shell.click("Edit Shrine of Cinders");
    shell.click("id:encounter-back");
    ready(&mut shell);
    // Duplicate: a new note with its own id and the next free name, opened, with a result
    // whose Undo removes it. Each copy owns its result: the Undo of the first keeps the
    // second's, and a copy changed since refuses its Undo with the reason.
    let encounters = shell.note("Encounters");
    let id_line = |text: &str| {
        text.lines()
            .find(|line| line.starts_with("splat_id:"))
            .map(str::to_owned)
    };
    let duplicate = |shell: &mut Shell| {
        let menu = shell.target_starting("id:menu:Encounters/Shrine of Cinders.md");
        shell.click(&menu);
        shell.click("Duplicate");
    };
    // The source holds what a copy keeps (its roster, notes and loot) and what it does not: a
    // key (a key names one entry), `Keep in Ready when played`, and `\r\n` line endings.
    let shrine = encounters.join("Shrine of Cinders.md");
    open_encounter(&mut shell, "Shrine of Cinders");
    shell.click_through(&[
        "Keep in Ready when played",
        "Save encounter",
        "id:encounter-back",
    ]);
    ready(&mut shell);
    let plain = std::fs::read_to_string(&shrine).unwrap();
    let marked = plain
        .replacen(
            "\nsplat_name: Shrine of Cinders\n",
            "\nsplat_key: visual:encounters/shrine\nsplat_name: Shrine of Cinders\n",
            1,
        )
        .trim_end()
        .to_owned()
        + "\n\n## Loot\n\n- Iron key\n- 40 gp\n";
    std::fs::write(&shrine, marked.replace('\n', "\r\n")).unwrap();
    reload(&mut shell);
    duplicate(&mut shell);
    shell.press("ctrl-c");
    assert_eq!(
        shell.clipboard_text().as_deref(),
        Some("Shrine of Cinders copy")
    );
    assert_eq!(
        shell.draft_name(),
        Some("Shrine of Cinders copy".to_owned()),
        "the copy opens"
    );
    assert!(
        shown(
            &mut shell,
            "Created “Shrine of Cinders copy” from “Shrine of Cinders”."
        ),
        "the copy's editor shows its result"
    );
    let source = std::fs::read_to_string(&shrine)
        .unwrap()
        .replace("\r\n", "\n");
    let copy = std::fs::read_to_string(encounters.join("Shrine of Cinders copy.md")).unwrap();
    assert_ne!(id_line(&copy), id_line(&source), "the copy has its own id");
    assert!(!copy.contains('\r'), "the copy has `\\n` line endings");
    assert!(source.contains("splat_key") && source.contains("repeatable"));
    assert!(!copy.contains("splat_key") && !copy.contains("repeatable"));
    assert!(copy.contains("- Iron key") && copy.contains("\nsplat_origin: "));
    // Sync adds a real ended fight after the copy opens. A fresh folder read
    // must see it, even though no Markdown changed.
    let (folder, participants) = shell.read_app(|app| {
        let run = app.encounters.run().unwrap();
        let folder = run.path().unwrap().parent().unwrap().to_owned();
        (folder, run.state().participants.clone())
    });
    let fight = crate::encounter_run::write_ended_run(
        shell.campaign().id,
        &folder,
        "Shrine of Cinders copy",
        crate::content_workspace::note_id(&copy).unwrap(),
        "Won",
        participants,
        &copy,
    )
    .unwrap();
    let synced = folder.join(format!("{}.json", fight.id));
    let bytes = std::fs::read(&synced).unwrap();
    shell.click("Undo copy encounter Shrine of Cinders copy");
    assert!(encounters.join("Shrine of Cinders copy.md").exists(),);
    let why = "Shrine of Cinders copy stays. Its saved fights keep it. Delete them first.";
    assert!(shell.has_text(|words| words.starts_with(why)));
    assert_eq!(std::fs::read(&synced).unwrap(), bytes);
    std::fs::remove_file(synced).unwrap();
    shell.click("id:encounter-back");
    ready(&mut shell);
    // The ended fight put its source in History. Duplicate the original in Ready.
    shell.click_starting("Ready to run ");
    duplicate(&mut shell);
    assert_eq!(
        shell.draft_name(),
        Some("Shrine of Cinders copy 2".to_owned()),
        "a second copy takes the next free name"
    );
    shell.click("id:encounter-back");
    ready(&mut shell);
    shell.expect_bounds(
        "Undo copy encounter Shrine of Cinders copy",
        "the refused Undo still offers a retry",
    );
    shell.click("Undo copy encounter Shrine of Cinders copy");
    let names = shell.read_app(|app| app.encounters.saved_names());
    assert!(
        !names.iter().any(|name| name == "Shrine of Cinders copy")
            && names.iter().any(|name| name == "Shrine of Cinders copy 2"),
        "Undo removes its own copy only: {names:?}"
    );
    assert!(shown(
        &mut shell,
        "Created “Shrine of Cinders copy 2” from “Shrine of Cinders”."
    ));
    let second = encounters.join("Shrine of Cinders copy 2.md");
    let changed = format!(
        "{}Words typed in Obsidian.\n",
        std::fs::read_to_string(&second).unwrap()
    );
    std::fs::write(&second, &changed).unwrap();
    shell.click("Undo copy encounter Shrine of Cinders copy 2");
    assert_eq!(
        std::fs::read_to_string(&second).unwrap(),
        changed,
        "a copy changed since keeps its words"
    );
    let why = "Shrine of Cinders copy 2.md changed on disk. No outside edit was replaced.";
    assert!(shell.has_text(|words| words.starts_with(why)));
    std::fs::remove_file(&second).unwrap();
    reload(&mut shell);
    ready(&mut shell);
    assert_eq!(shell.read(|root| root.app.encounters.saved_names()), saved);
    let edit = shell.read_app(|app| {
        format!(
            "id:edit:{}",
            app.encounters.run().unwrap().path().unwrap().display()
        )
    });
    shell.click(&edit);
    assert!(
        !shown(&mut shell, splat_encounters_ui::encounters::BLOCKED_BY_RUN),
        "the editor of the open run's encounter offers Back to fight"
    );
    shell.click("Keep in Ready when played");
    shell.click("Save and return to fight");
    assert_eq!(shell.page(), crate::Page::Run);
    assert!(!shell.encounter_dirty());
    shell.click_through(&["Fight menu", "View encounters"]);
    assert_eq!(shell.page(), Page::Encounters);
    assert!(!shell.encounter_editor_open(),);
    assert!(shell.read_app(|app| app.encounters.run().is_some()));
    shell.click_starting("id:menu:Encounters/Bridge Ambush");
    shell.click("Delete encounter");
    assert_eq!(shell.read_app(|app| app.encounters.saved_names()), saved,);

    // Shared groups can join either encounter. Only the source owns Shrine Reserve.
    let mut shell = Shell::new("encounter-build", Seed::OwnedGroups);
    ready(&mut shell);
    let group = shell.note("Encounter Groups/Shrine Reserve.md");
    let original = std::fs::read(&group).unwrap();
    duplicate(&mut shell);
    reads_done(&mut shell);
    assert!(shown(
        &mut shell,
        "Created “Shrine of Cinders copy” from “Shrine of Cinders”. One group stayed with the original."
    ));
    let groups = |shell: &mut Shell| {
        shell.update(|root, _, _| {
            let page = &mut root.app.encounters;
            assert_eq!(page.find_groups("Rival Team").len(), 1);
            page.open.draft.as_ref().unwrap().groups.len()
        })
    };
    assert_eq!(groups(&mut shell), 0);
    shell.click("id:encounter-back");
    ready(&mut shell);
    shell.click("Undo copy encounter Shrine of Cinders copy");
    ready(&mut shell);
    open_encounter(&mut shell, "Shrine of Cinders");
    assert_eq!(groups(&mut shell), 1);
    assert_eq!(std::fs::read(group).unwrap(), original);
}

/// The roster’s order, each way with its Undo; Discard, Ctrl+S, and Back over unsaved words.
#[test]
fn the_roster_menu_ctrl_s_and_discard_with_undo() {
    let mut shell = Shell::new("encounter-build", Seed::Campaign);
    shell.block_campaign_drafts();
    ready(&mut shell);
    let path = shell.read_app(|app| app.encounters.paused_run().unwrap().path.clone());
    let edit = format!("id:edit:{}", path.display());
    shell.click(&edit);
    let names = shell.roster_names().unwrap_or_default();
    shell.settle();
    shell.expect_no_target("Facts of row 1", "the party starts folded");
    shell.click("id:roster-party");
    shell.expect_bounds("Facts of row 1", "the first party member is available");
    open_first_roster_menu(&mut shell);
    assert!(
        Query::menu("Edit").starting().is_none(),
        "the row already has Edit"
    );
    assert!(shell.shows_text("Alt+Up") && shell.shows_text("Alt+Down"));
    shell.click("Move down");
    let moved = shell.roster_names().unwrap_or_default();
    assert_eq!(moved[1], names[0], "Move down swaps the first two rows");
    assert_eq!(moved[0], names[1]);
    let other = shell.read_app(|app| app.encounters.roster_slots()[0].0.clone());
    shell.update_app(|app| app.encounters.set_initiative_group(&other, "Keep this"));
    shell.click(&format!(
        "Undo move {} (row 1 of {}) · Party to row 2",
        names[0],
        names.len()
    ));
    let restored = shell.read_app(|app| app.encounters.roster_slots());
    assert_eq!(
        (&restored[1].0, restored[1].1.as_deref()),
        (&other, Some("Keep this")),
        "Undo move keeps the other row's edit"
    );
    open_first_roster_menu(&mut shell);
    shell.click("Move down");
    shell.drag_target("Drag row 1", "Drag row 2");
    assert_eq!(shell.roster_names().unwrap(), names,);
    shell.press("alt-up");
    assert_eq!(shell.roster_names().unwrap(), moved,);
    let monster = shell
        .roster_lines()
        .iter()
        .position(|row| !row.party)
        .unwrap();
    let key = shell.read_app(|app| app.encounters.roster_slots()[monster].0.clone());
    let menu = format!("id:roster-menu:{key}-button");
    let count = format!("id:roster-count:{key}-well");
    shell.drag_target(&format!("Drag row {}", monster + 1), "Drag row 1");
    assert_eq!(
        shell.roster_names().unwrap(),
        moved,
        "a drop cannot cross the Party fold"
    );
    shell.click(&menu);
    shell.expect_words("Already first.");
    shell.press("escape");
    shell.replace_in(&count, "4");
    let four = roster_difficulty(&mut shell);
    assert!(four.contains("XP"), "{four}");
    shell.press("alt-up");
    assert_eq!(
        shell.roster_names().unwrap(),
        moved,
        "the first enemy stays first"
    );
    shell.expect_words("Already first.");
    shell.press("alt-down");
    assert_eq!(shell.roster_lines()[monster + 1].key, key);
    assert!(!shell.shows_text("Already first."), "the move succeeded");
    shell.press("alt-up");
    assert_eq!(shell.roster_lines()[monster].key, key);
    shell.press("alt-up");
    shell.expect_words("Already first.");
    shell.click(&menu);
    shell.expect_unclipped("Change one");
    shell.capture("encounter-undo__split-menu__1200x800");
    shell.click("Change one");
    shell.expect_focus("Display name");
    assert!(
        !shell.shows_text("Already first."),
        "a split ends the refusal"
    );
    let split = shell.roster_lines();
    assert_eq!((split[monster].count, split[monster + 1].count), (3, 1));
    assert_eq!(roster_difficulty(&mut shell), four, "a split keeps the XP");
    let source = format!(
        "{} (row {} of {}) · Enemies",
        names[monster],
        monster + 1,
        names.len()
    );
    shell.click(&format!("Undo split {source} from 4"));
    assert_eq!(roster_difficulty(&mut shell), four);
    assert_eq!(shell.roster_lines()[monster].count, 4);
    assert_eq!(shell.roster_names().unwrap(), moved);
    shell.click(&menu);
    shell.click("Duplicate");
    shell.expect_words(&format!("Added 4 × {source}."));
    assert_ne!(roster_difficulty(&mut shell), four, "four more cost XP");
    assert_eq!(roster_len(&mut shell), names.len() + 1);
    let duplicated = shell.roster_names().unwrap_or_default();
    shell.click(&format!("id:roster-count:{key}-more"));
    shell.press("ctrl-z");
    shell.expect_words("The count changed. Use the Undo button for the earlier action.");
    assert_eq!(shell.roster_lines()[monster].count, 5);
    shell.capture("encounter-undo__after-count__1200x800");
    assert_eq!(
        shell.roster_names().unwrap(),
        duplicated,
        "the count keeps the other row"
    );
    shell.click(&format!("Undo add 4 × {source}"));
    assert_eq!(
        shell.roster_lines()[monster].count,
        5,
        "Undo keeps the count edit"
    );
    assert_eq!(shell.roster_names().unwrap(), moved,);
    // Removing the middle row by keyboard goes forward. At the end it goes back.
    let last = shell
        .roster_lines()
        .into_iter()
        .rfind(|line| !line.party)
        .unwrap()
        .key;
    let mut copies = Vec::new();
    for _ in 0..2 {
        let menu = format!("id:roster-menu:{last}-button");
        shell.scroll_into_view(&menu);
        shell.click(&menu);
        shell.click("Duplicate");
        let rows = shell.roster_lines();
        let at = rows.iter().position(|line| line.key == last).unwrap();
        copies.push(rows[at + 1].key.clone());
    }
    for (remove, next) in [(&copies[1], &copies[0]), (&copies[0], &last)] {
        let menu = format!("id:roster-menu:{remove}-button");
        shell.scroll_into_view(&menu);
        shell.click(&menu);
        shell.press("end enter");
        shell.expect_focus(&format!("id:roster-edit:{next}"));
    }
    let first = shell.roster_lines()[0].key.clone();
    shell.scroll_into_view(&format!("id:roster-menu:{first}-button"));
    open_first_roster_menu(&mut shell);
    shell.click("Remove");
    let next = shell.roster_lines()[0].key.clone();
    shell.expect_focus(&format!("id:roster-edit:{next}"));
    shell.click("Discard");
    let back = shell.roster_names().unwrap_or_default();
    assert_eq!(back, names, "Discard brings back the saved encounter");
    shell.click_starting("Undo ");
    let again = shell.roster_names().unwrap_or_default();
    assert_eq!(again[0], names[0], "Undo discard brings back the draft");
    assert!(shell.encounter_dirty());
    open_first_roster_menu(&mut shell);
    assert!(shell.read_window(crate::gui::kit::menu::any_open));
    shell.press("ctrl-s");
    assert!(
        shell.encounter_dirty(),
        "Ctrl+S under an open menu saves nothing"
    );
    shell.press("escape");
    assert!(!shell.close_window());
    shell.press("ctrl-s");
    assert!(
        shell.encounter_dirty(),
        "Ctrl+S under the close prompt saves nothing"
    );
    shell.click("id:close-stay");
    shell.press("ctrl-s");
    assert!(!shell.encounter_dirty(), "Ctrl+S saves");
    let open = |shell: &mut Shell| shell.read_app(|app| app.encounters.open_encounter());
    let first = open(&mut shell).expect("the saved encounter");
    shell.click("id:encounter-back");
    let other = crate::gui::kit::probe::names()
        .into_iter()
        .filter(|name| name.starts_with("id:edit:"))
        .find(|name| *name != edit)
        .expect("a second encounter");
    shell.click(&other);
    let second = open(&mut shell).expect("the second encounter");
    assert_ne!(first, second);
    shell.press("alt-left");
    assert_eq!(open(&mut shell), None,);
    shell.press("alt-left");
    assert_eq!(open(&mut shell), Some(first),);
    shell.click_through(&["id:roster-menu:actor_wolf_1-button", "Move down"]);
    assert!(shell.encounter_dirty());
    shell.press("alt-right");
    assert_eq!(open(&mut shell), None);
    shell.press("alt-left");
    assert_eq!(open(&mut shell), Some(first));
    assert!(shell.encounter_dirty(), "the changes stay");
    shell.press("ctrl-s alt-right");
    assert_eq!(open(&mut shell), None,);
}

/// A group: its members' order, counts, changes, notes and owner, saved to its file.
#[test]
fn a_group_is_edited_and_saved() {
    let mut shell = Shell::new("encounter-groups", Seed::Groups);
    ready(&mut shell);
    groups_tab(&mut shell);
    shell.click("Select Lost Patrol");
    shell.expect_words("Check members");
    assert!(!shell.shows_text("Cannot join"));
    shell.click("1 content issue to repair");
    shell.click_starting("id:menu:Encounter Groups/Rival Team.md");
    shell.expect_unclipped(Query::menu("Pin to DM screen…"));
    shell.click("Duplicate");
    let copy = shell.note("Encounter Groups/Rival Team copy.md");
    assert!(copy.is_file());
    let copied = shell.group_members().unwrap();
    shell.click("Undo copy group Rival Team copy");
    assert!(!copy.exists());
    open_group(&mut shell, "Rival Team");
    assert_eq!(shell.group_members().unwrap(), copied);
    assert_eq!(shell.group_dirty(), Some(false));
    let captain = shell.member_key(0);
    let member = |part: &str, more: &str| format!("id:roster-{part}:{captain}{more}");
    shell.click_through(&[&member("menu", "-button"), "Open in Lookup"]);
    shell.expect_index();
    shell.click("Close Lookup");
    let members = shell.group_members().unwrap_or_default();
    shell.drag_target("Drag row 1", "Drag row 2");
    assert_eq!(shell.group_members().unwrap()[1], members[0],);
    shell.press("alt-up");
    assert_eq!(shell.group_members().unwrap(), members,);
    shell.click(&member("count", "-more"));
    let more = shell.group_members().unwrap_or_default();
    assert_eq!(more[0].1, members[0].1 + 1, "+ adds one to the count");
    shell.click("How many of Rival Captain");
    shell.press("ctrl-a backspace");
    shell.type_text("12");
    let typed = shell.group_members().unwrap_or_default();
    assert_eq!(typed[0].1, 12, "a cleared count takes the typed 12");
    shell.press("enter");
    assert_eq!(shell.group_dirty(), Some(true));
    shell.click(&member("change", ""));
    shell.click_starting("More changes");
    shell.screen_reader();
    let tick = format!("id:changes-condition:Exhaustion:{captain}");
    shell.click(&tick);
    shell.expect_accessible_toggle("Button", "Exhaustion 1", "True");
    shell.click(&tick);
    shell.click_starting("id:changes-how:AC:");
    shell.click(Query::menu("Add"));
    shell.click("Done with changes");
    let changed = shell.stat(&captain, "AC");
    assert!(matches!(changed, Some(Change::Add(_))), "{changed:?}");
    let whole = shell.group_members().unwrap_or_default();
    shell.click(&member("menu", "-button"));
    shell.click("Remove");
    let fewer = shell.group_members().unwrap_or_default();
    assert_eq!(fewer.len() + 1, members.len(),);
    shell.click("Group notes");
    shell.press("ctrl-end");
    shell.type_text(" Watch the bridge.");
    let notes = |shell: &mut Shell| {
        shell.read_app(|app| {
            app.encounters
                .open
                .group
                .as_ref()
                .unwrap()
                .notes
                .as_str()
                .to_owned()
        })
    };
    let typed = notes(&mut shell);
    assert!(typed.ends_with("Watch the bridge."), "{typed:?}");
    shell.click_starting("Undo ");
    let back = shell.group_members().unwrap_or_default();
    assert_eq!(
        back, whole,
        "Undo brings the member back in its place, with its count"
    );
    assert_eq!(
        shell.stat(&captain, "AC"),
        changed,
        "and with its own change"
    );
    assert_eq!(notes(&mut shell), typed, "the notes typed after it stay");
    let belongs = shell.target_starting("id:group-belongs:");
    shell.click(&belongs);
    shell.type_text("cind");
    shell.expect_no_target("Bridge Ambush", "the search filters the encounters");
    shell.press("enter");
    // The group read lands before Lookup finishes reading the same file.
    let root = shell.campaign().path;
    let before = shell.index_generation();
    shell.update_app(|app| app.lookup.hold_reads = true);
    shell.click("Save group");
    assert_eq!(shell.group_dirty(), Some(false), "saved");
    assert!(shell.update_app(|app| app.lookup.wait_for_load()));
    let extra = crate::content::work::reads_in(&root, || {
        shell.update_app(|app| app.lookup.hold_reads = false);
    });
    assert_ne!(before, shell.index_generation());
    assert_eq!(
        extra.folders, 0,
        "the saved group was already read: {extra:?}"
    );
    let id = |path: &str| {
        let text = std::fs::read_to_string(root.join(path)).unwrap();
        let line = text.lines().find(|line| line.starts_with("splat_id: "));
        (line.unwrap()["splat_id: ".len()..].to_owned(), text)
    };
    let (shrine, _) = id("Encounters/Shrine of Cinders.md");
    let (group_id, group) = id("Encounter Groups/Rival Team.md");
    assert!(group.contains(&typed) && group.contains(&shrine), "{group}");
    shell.click_through(&[&member("menu", "-button"), "Duplicate"]);
    shell.choose_menu(&format!("id:group-side:{group_id}"), "Party");
    shell.press("ctrl-z");
    let after = shell.read_app(|app| {
        let group = app.encounters.open.group.as_ref().unwrap();
        (group.more.side.clone(), group.rows.len())
    });
    assert_eq!(after, ("party".into(), whole.len() + 1), "the copy stays");
    shell.click("Discard");
    shell.click("id:group-back");
    assert_eq!(shell.group_dirty(), None);
}

/// An empty group cannot be saved; a creature from the search makes it savable.
#[test]
fn a_new_group_needs_a_creature() {
    let mut shell = Shell::new("encounter-groups", Seed::Groups);
    ready(&mut shell);
    shell.click("New group");
    shell.press("escape");
    assert!(!shell.encounter_editor_open() && !lists(&mut shell, "New group"));
    shell.type_in("New group", "Ash Pack");
    shell.press("escape");
    shell.expect_unclipped("Unsaved group: Ash Pack");
    // Back shows a group on its own tab: from its editor, and where the list had it.
    let on_groups = |shell: &mut Shell, name: &str| {
        let tab = shell.read_app(|app| app.encounter_section);
        assert_eq!(tab, crate::EncounterSection::Groups, "{name}");
        let ledger = ledger(shell);
        let shown = shell.read_app(|app| app.encounters.listed.clone());
        let row = ledger
            .listed(&shown.expect(name))
            .map(|row| row.name.as_str());
        assert_eq!(row, Some(name));
        let keys = shell
            .read_root_window(|root, window, _| root.pages.encounters.list.keys.focused(window));
        assert!(keys, "{name}: the list has the keyboard");
    };
    shell.click("Show Ash Pack");
    shell.press("alt-left");
    on_groups(&mut shell, "Ash Pack");
    shell.click("World");
    shell.press("alt-left");
    on_groups(&mut shell, "Ash Pack");
    shell.click("Show Ash Pack");
    shell.click("Discard");
    shell.expect_words("Discarded the draft of “Ash Pack”.");
    shell.press("ctrl-z");
    assert_eq!(shell.group_members(), Some(Vec::new()));
    shell.click("Save group");
    assert!(!shell.rail_warns(), "an unfinished group only waits");
    assert_eq!(shell.group_members(), Some(Vec::new()),);
    shell.type_in("Find a creature", "wolf");
    shell.click("Add Wolf");
    assert_eq!(shell.group_members().map(|m| m.len()), Some(1));
    let one = shell.group_members().unwrap();
    let header = shell.expect_unclipped("Window results");
    let steady = |shell: &mut Shell| {
        let bar = shell.expect_unclipped("Window results");
        assert!(
            bar.top() > header.bottom() + bar.size.height,
            "room to jump"
        );
        shell.click_at(gpui::point(
            bar.center().x,
            bar.top() - crate::gui::theme::XS,
        ));
        assert_eq!(
            shell.expect_unclipped("Window results"),
            bar,
            "a press beside the bar moved it"
        );
    };
    shell.replace_in("Find a creature", "guard");
    shell.click_through(&["Add Guard", "Recent actions"]);
    shell.expect_unclipped("Undo add Wolf");
    shell.expect_unclipped("Undo add Guard");
    shell.capture("encounter-groups__recent-actions__1200x800");
    steady(&mut shell);
    shell.click("Undo add Guard");
    let next = shell.expect_unclipped("Window results");
    assert!(
        next.top() > header.bottom(),
        "the next Undo stays at the foot"
    );
    shell.click("Find a creature");
    assert_eq!(
        shell.expect_unclipped("Window results").top(),
        header.top(),
        "the short result can return"
    );
    assert_eq!(shell.group_members().as_ref(), Some(&one));
    let long = "Scouts from the north gate and the last defenders of the Deep Roads at Stonebridge";
    shell.replace_in("Group name", long);
    shell.click("Add Guard");
    shell.expect_words(&format!("Added “Guard” to {long}."));
    shell.capture("encounter-groups__long-result__1200x800");
    steady(&mut shell);
    shell.click("Undo add Guard");
    shell.replace_in("Group name", "Ash Pack");
    assert_eq!(shell.group_members().as_ref(), Some(&one));
    shell.replace_in("Find a creature", "wolf");
    shell.press("enter");
    assert_eq!(shell.group_members().unwrap()[0].1, 2);
    shell.replace_in("Group name", "Grey Pack");
    shell.click("Undo add Wolf");
    assert_eq!(shell.group_members(), Some(one));
    shell.update_app(|app| {
        app.lookup.hold_reads = true;
        app.encounters.hold_reads = true;
    });
    shell.press("ctrl-s");
    assert_eq!(shell.group_dirty(), Some(false), "Ctrl+S saves");
    // Leave the group read in its queue until Lookup has handed over its answer.
    shell.update(|root, _, _| {
        let app = &mut root.app;
        assert!(app.lookup.wait_for_load());
        // Other Copy destinations can displace the cached catalogue between replies.
        let campaigns = &app.campaigns;
        assert!(campaigns.all().len() >= 3);
        let others = campaigns
            .all()
            .iter()
            .filter(|c| Some(c.id) != campaigns.active_id());
        for other in others {
            crate::content_workspace::Catalogue::load(campaigns.modules(), Some(other)).unwrap();
        }
        let finish = root.ctx.hold_next_answer();
        app.encounters.hold_reads = false;
        app.encounters.poll(&root.ctx, &app.campaigns);
        app.encounters.hold_reads = true;
        assert!(finish());
        app.lookup.hold_reads = false;
    });
    shell.press("alt-left");
    assert!(!lists(&mut shell, "Grey Pack"));
    shell.press("enter ctrl-enter");
    assert!(!shell.encounter_editor_open() && !shell.read_app(|app| app.encounters.has_run()));
    let extra = crate::content::work::reads_in(&shell.campaign().path, || {
        shell.update_and_notify(|root| root.app.encounters.hold_reads = false);
        shell.settle();
    });
    assert!(lists(&mut shell, "Grey Pack"));
    assert_eq!(extra.folders, 0, "the group read was on its way: {extra:?}");
    shell.press("alt-right");
    shell.settle();
    assert_eq!(
        shell.draft_name().as_deref(),
        Some("Grey Pack"),
        "Forward after Groups"
    );
    shell.replace_in("Group name", "Gray Pack");
    shell.press("alt-left");
    on_groups(&mut shell, "Gray Pack");
    shell.press("alt-right");
    shell.click("Discard");
    shell.press("alt-left");
    on_groups(&mut shell, "Grey Pack");
    shell.press("enter");
    assert_eq!(shell.draft_name().as_deref(), Some("Grey Pack"));
    // After a search from another tab, the button leaves one visit to the list, also while the
    // campaign is read. So one step back is the group.
    shell.press("alt-left");
    shell.click_starting("Ready to run ");
    shell.type_in("Search encounters, groups and fights by name", "Grey Pack");
    open_group(&mut shell, "Grey Pack");
    shell.type_in("Find a creature", "wolf");
    shell.press("enter");
    shell.update_app(|app| app.encounters.hold_reads = true);
    shell.press("ctrl-s");
    shell.click("Back to encounters");
    shell.update_and_notify(|root| root.app.encounters.hold_reads = false);
    shell.settle();
    on_groups(&mut shell, "Grey Pack");
    shell.press("alt-left");
    assert_eq!(shell.draft_name().as_deref(), Some("Grey Pack"));

    // Another program writes the file: the next save of the group writes nothing.
    let file = shell.campaign().path.join("Encounter Groups/Grey Pack.md");
    let outside = std::fs::read_to_string(&file).unwrap() + "Written elsewhere.\n";
    std::fs::write(&file, &outside).unwrap();
    shell.replace_in("Group name", "Ash Pack");
    shell.click("Save group");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), outside);
    assert!(shell.rail_warns(), "its file took no save");
}

/// Both editors at the smallest window.
#[test]
fn the_editors_at_the_smallest_window() {
    let mut shell = Shell::small("encounter-build", Seed::Campaign);
    ready(&mut shell);
    let edit = shell.target_starting("id:edit:Encounters/");
    shell.click(&edit);
    assert!(shell.encounter_editor_open());
    let first = "id:roster-count:actor_cultist_2-more";
    let before = roster_difficulty(&mut shell);
    shell.click(first);
    assert_ne!(roster_difficulty(&mut shell), before,);
    shell.click("id:roster-menu:actor_cultist_2-button");
    shell.expect_unclipped("Change one");
    shell.capture("encounter-build__split-menu__960x640");
    shell.press("escape");
    shell.click("id:roster-count:actor_cultist_2-less");
    assert_eq!(roster_difficulty(&mut shell), before);
    for _ in 0..6 {
        shell.update_and_notify(|root| {
            let (last, _) = root
                .app
                .encounters
                .roster_slots()
                .pop()
                .expect("a roster row");
            root.app.encounters.duplicate_row(&last);
        });
    }
    shell.settle();
    let last = |shell: &mut Shell| shell.roster_lines().pop().expect("the roster’s last row");
    let key = last(&mut shell).key;
    shell.expect_unclipped(&format!("id:roster-edit:{key}"));
    shell.click(&format!("id:roster-edit:{key}"));
    shell.expect_unclipped("Pinned difficulty");
    let side = format!("id:roster-side:{key}");
    let (field, view) =
        crate::gui::kit::probe::find_in_view(&side).expect("the opened form’s first field");
    assert!(
        field.top() >= view.top() && field.bottom() <= view.bottom(),
        "the opened form’s first field {field:?} is whole in the roster’s view {view:?}"
    );
    let mut shell = Shell::small("encounter-groups", Seed::Groups);
    ready(&mut shell);
    open_group(&mut shell, "Rival Team");
    shell.press("alt-left");
    assert_eq!(shell.group_dirty(), None);
    assert_eq!(
        shell.read_app(|app| app.encounter_section),
        crate::EncounterSection::Groups
    );
    shell.press("alt-left");
    assert_eq!(
        shell.read_app(|app| app.encounter_section),
        crate::EncounterSection::Ready
    );
    shell.press("alt-right alt-right");
    assert_eq!(shell.group_dirty(), Some(false));
    other_side(&mut shell, "id:group-side:", "watch");
    shell.expect_unclipped("All members of Watch are hostile to the party");
    shell.capture("encounter-groups__02a-hostile-side__960x640");
}

/// Open the saved encounter `name` as its list's Edit does; with no name, the first one.
pub(crate) fn open_encounter(shell: &mut Shell, name: &str) {
    if name.is_empty() {
        shell.click_starting("id:edit:Encounters/");
    } else {
        let path = format!("Encounters/{name}.md");
        shell.update_and_notify(move |root| {
            let active = root.app.campaigns.active_campaign().unwrap();
            root.app.encounters.list_act(
                splat_encounters_ui::encounters::ListAction::Edit(path.clone()),
                &active,
            );
        });
    }
    shell.settle();
    assert!(shell.encounter_editor_open());
}

fn groups_tab(shell: &mut Shell) {
    let tab = shell.target_starting(Query::from("Groups ").role(gpui::Role::Tab));
    shell.click(&tab);
}

fn open_group(shell: &mut Shell, name: &str) {
    if !shell.read(|root| root.app.encounter_section == crate::EncounterSection::Groups) {
        groups_tab(shell);
    }
    let edit = shell.target_starting(&format!("id:edit-group:Encounter Groups/{name}"));
    shell.click(&edit);
    assert!(shell.group_dirty().is_some());
    shell.settle();
}

/// The open draft's roster rows: each row's name and second line.
fn roster_lines(shell: &mut Shell) -> Vec<(String, String)> {
    let lines = shell.roster_lines().into_iter();
    let row = |line: RowLine| {
        let facts = line.facts.iter().map(|(words, ..)| words.clone());
        let words: Vec<_> = facts.chain(line.changed).collect();
        (line.name, words.join(" · ").replace('\u{a0}', " "))
    };
    lines.map(row).collect()
}

fn expect_sheets(shell: &mut Shell) {
    assert!(
        roster_lines(shell)
            .iter()
            .any(|(_, line)| line.contains('/')),
        "a synced party row shows its sheet's HP"
    );
}

/// A number that is not finished keeps the last valid words of the row, and says so.
#[test]
fn unfinished_ac_keeps_the_other_changes() {
    for (name, group) in [("roster-preview", false), ("member-preview", true)] {
        let mut shell = Shell::small(name, Seed::Groups);
        ready(&mut shell);
        if group {
            open_group(&mut shell, "Rival");
            shell.click_starting("id:roster-change:");
        } else {
            open_encounter(&mut shell, crate::fixtures::RUN_ARENA);
            shell.click_starting("id:roster-change:");
        }
        shell.click_starting("More changes");
        shell.replace_in("AC: value", "-2");
        if !group {
            let starting_hp = |shell: &mut Shell| {
                shell.read_app(|app| {
                    let key = app.encounters.open.expanded.clone().unwrap();
                    app.encounters.starting(&key).unwrap()[0].usual
                })
            };
            assert_eq!(starting_hp(&mut shell), Some(43), "use the changed maximum");
            shell.replace_in("Maximum HP: amount", "-");
            assert_eq!(starting_hp(&mut shell), None, "wait for a valid maximum");
            shell.replace_in("Maximum HP: amount", "10");
            let set_ac = |shell: &mut Shell, ac| {
                shell.update_app(|app| {
                    let key = app.encounters.open.expanded.clone().unwrap();
                    app.encounters
                        .change(&key, |values| values.armor_class = ac);
                });
            };
            set_ac(&mut shell, Some(Change::Add(-99)));
            assert_eq!(starting_hp(&mut shell), Some(43), "a wrong AC keeps the HP");
            set_ac(&mut shell, None);
        }
        shell.press("escape");
        assert!(shell.shows_text("Rival Captain"), "{name} folded name");
        assert!(shell.shows_text("HP\u{a0}43"), "{name} folded HP");
        if group {
            assert!(
                shell.shows_text("Row 1 (Rival Captain): Correct the AC change before saving."),
                "name the member that needs correction"
            );
        }
    }
}

/// Edit, the change link and draft recovery all describe the same folded fields.
#[test]
fn the_row_and_its_fold_show_the_same_changes() {
    const KEY: &str = "actor_cultist_1";
    const NAME: &str = "encounter-fold";
    for (case, words, open) in [
        (
            "valid",
            &[
                "Poisoned",
                "AC 15",
                "Attack +2",
                "Damage +3",
                "Speed 25",
                "Initiative bonus +4",
                "Starting HP 9",
                "Temp HP 2",
                "Group “A”",
                "Note",
                "Loot",
            ][..],
            false,
        ),
        ("missing table", &["Loot · no table lost_gems"][..], true),
        (
            "HP",
            &["starting HP 9 is above the changed maximum of 5"][..],
            true,
        ),
        ("AC", &["AC would become"][..], true),
        ("armor_class", &["Finish AC"][..], true),
        ("hp", &["Finish Starting HP"][..], true),
        ("temporary_hp", &["Finish Temp HP"][..], true),
        ("effect", &["Finish effect"][..], true),
        ("loot", &["Finish loot"][..], true),
    ] {
        let mut shell = Shell::small(NAME, Seed::Campaign);
        ready(&mut shell);
        open_encounter(&mut shell, "Shrine of Cinders");
        shell.update_and_notify(move |root| {
            let page = &mut root.app.encounters;
            page.set_starting(KEY, "hp", Some(&Ok(9)));
            match case {
                "valid" => {
                    page.set_initiative_group(KEY, "A");
                    page.set_starting(KEY, "temporary_hp", Some(&Ok(2)));
                    page.change(KEY, |v| {
                        v.conditions.push("Poisoned".into());
                        v.armor_class = Some(Change::Set(15));
                        v.attack_bonus = Some(2);
                        v.damage_bonus = Some(3);
                        v.speed = Some(Change::Set(25));
                        v.initiative_bonus = Some(Change::Set(4));
                        v.note = Some("Keeps the gate.".into());
                        v.loot = Some("Silver key".into());
                    });
                }
                "missing table" => page.change(KEY, |v| v.loot = Some("Roll lost_gems".into())),
                "HP" => page.change(KEY, |v| v.max_hp = Some(Change::Set(5))),
                "AC" => page.change(KEY, |v| v.armor_class = Some(Change::Add(-99))),
                field => {
                    let value = match field {
                        "armor_class" => "set -",
                        "hp" => "9-",
                        "temporary_hp" => "2-",
                        "effect" => "Slow",
                        _ => "Ring",
                    };
                    page.type_in(KEY, field, Some(value.into()));
                }
            }
        });
        shell.settle();
        let check = |shell: &mut Shell, how: &str| {
            let head = shell.target_starting("More changes");
            for word in words {
                assert!(
                    head.contains(word),
                    "{case} via {how}: {word} missing from {head}"
                );
            }
            assert_eq!(shell.has_target("Other effect"), open, "{case} via {how}");
            head
        };
        shell.click(&format!("id:roster-edit:{KEY}"));
        let head = check(&mut shell, "Edit");
        shell.click("Done with changes");
        shell.click(head.strip_prefix("More changes · ").unwrap());
        check(&mut shell, "link");
        shell = shell.reopen(NAME);
        ready(&mut shell);
        check(&mut shell, "restart");
        if case == "hp" {
            // An edit outside Splat can clear the saved value under the typed one.
            shell.update_and_notify(|root| {
                let draft = root.app.encounters.open.draft.as_mut().unwrap();
                let row = draft.rows.iter_mut().find(|row| row.key == KEY).unwrap();
                row.initial.remove("hp");
            });
            shell.settle();
            let field = format!("id:roster-number:hp:{KEY}-well");
            shell.expect_target(field.as_str(), "the words to correct stay on screen");
        }
        if case == "loot" {
            shell.click_starting("More changes");
            shell.expect_no_target("Other effect", "the DM can fold a known problem");
            shell.update_and_notify(|root| {
                root.app
                    .encounters
                    .change(KEY, |v| v.max_hp = Some(Change::Set(5)));
            });
            shell.settle();
            shell.expect_contains("starting HP 9 is above the changed maximum of 5");
            shell.expect_target("Other effect", "a second problem opens the fold");
        }
        if !open {
            let button = shell.expect_unclipped(&head);
            let title = shell.expect_text(head.as_str().into());
            assert!(
                title.right() <= button.right() + px(1.),
                "the whole summary fits"
            );
            assert!(
                shell
                    .drawn_words()
                    .iter()
                    .any(|(words, _)| words.contains("Ember Cultist (row 6)")),
                "the open row still shows which cultist is being edited"
            );
            shell.capture("encounter-fold__changes__960x640");
        }
    }
}

/// A roster row's changes: its side, a number by Add and Set to, and its display name.
#[test]
fn a_rows_changes_are_edited_in_its_form() {
    let mut shell = Shell::new("run-overrides", Seed::Groups);
    ready(&mut shell);
    open_encounter(&mut shell, crate::fixtures::RUN_ARENA);
    let change = shell.target_starting("id:roster-change:");
    let key = change.trim_start_matches("id:roster-change:").to_owned();
    shell.click(&change);
    let ac = |shell: &mut Shell| shell.stat(&key, "AC");
    let before = ac(&mut shell);
    assert!(shell.has_text(|text| text.starts_with("Changes for ")));
    shell.capture("run-overrides__03-slot-changes-open__1200x800");
    other_side(&mut shell, "id:roster-side:", "night watch");
    other_side(&mut shell, "id:roster-side:", "Night Watch");
    shell.settle();
    let hostile = |shell: &mut Shell| {
        shell.read_app(|app| app.encounters.hostility(Table::Roster, "night watch"))
    };
    assert_eq!(hostile(&mut shell), Some(true), "new sides start hostile");
    shell.click("All members of Night watch are hostile to the party");
    assert_eq!(hostile(&mut shell), Some(false), "the side is now neutral");
    let side = shell.read_app(|app| app.encounters.row(&key).unwrap().side.clone());
    assert_eq!(side, "night watch");
    shell.click_starting("More changes");
    // A stored override can have a level. The button toggles the whole condition.
    shell.update_app(|app| {
        app.encounters
            .change(&key, |values| values.conditions.push("Exhaustion 4".into()));
    });
    let level = shell.read_app(|app| {
        app.encounters
            .changing(&key)
            .unwrap()
            .values
            .unwrap()
            .conditions
    });
    assert!(level.iter().any(|name| name == "Exhaustion 4"));
    let tick = format!("id:changes-condition:Exhaustion:{key}");
    shell.screen_reader();
    shell.scroll_into_view(&tick);
    shell.expect_unclipped("Exhaustion 4");
    shell.expect_accessible_toggle("Button", "Exhaustion 4", "True");
    shell.capture("run-overrides__exhaustion__1200x800");
    shell.click(&tick);
    shell.expect_no_target("Exhaustion 4", "removing it ends the level");
    shell.expect_unclipped("Exhaustion");
    shell.expect_accessible_toggle("Button", "Exhaustion", "False");
    shell.click_starting("id:changes-how:AC:");
    shell.click(Query::menu("Add"));
    assert_eq!(
        ac(&mut shell),
        Some(Change::Add(1)),
        "Add starts at +1 after {before:?}"
    );
    shell.expect_focus("AC: amount");
    shell.click("Increase AC: amount");
    assert_eq!(ac(&mut shell), Some(Change::Add(2)), "+ adds one");
    let inherited = shell.read_app(|app| {
        let form = app.encounters.changing(&key).unwrap();
        form.base.armor_class.unwrap()
    });
    shell.click_starting("id:changes-how:AC:");
    shell.click(Query::menu("Set to"));
    assert_eq!(
        ac(&mut shell),
        Some(Change::Set(inherited + 2)),
        "Set keeps the effective AC"
    );
    shell.click_starting("id:changes-how:AC:");
    shell.click(Query::menu("Add"));
    shell.replace_in("AC: amount", "0");
    assert!(
        shell.shows_text("Enter a change other than zero."),
        "explain zero for Add"
    );
    shell.replace_in("AC: amount", "-");
    shell.press("escape");
    shell.expect_no_target(
        "Done with changes",
        "Escape keeps the unfinished amount and closes the row",
    );
    shell = shell.reopen("run-overrides");
    ready(&mut shell);
    if !shell.has_target("Done with changes") {
        shell.click(&change);
    }
    shell.click("AC: amount");
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard("-", "keep an unfinished amount");
    shell.click_starting("id:changes-how:AC:");
    shell.click(Query::menu("Set to"));
    shell.replace_in("AC: value", "");
    assert_eq!(ac(&mut shell), None, "an empty value waits");
    shell.type_text("1");
    shell.type_text("6");
    assert_eq!(
        ac(&mut shell),
        Some(Change::Set(16)),
        "the second digit reaches the same AC field"
    );
    shell.click_starting("id:changes-how:AC:");
    shell.click(Query::menu("Add"));
    assert!(shell.read(|root| root.app.encounters.encounter_dirty()));
    shell.click("Done with changes");
    shell.expect_no_target("Done with changes", "Done closes the form");
    shell.click(&change);
    shell.type_text("Captain Rook");
    assert!(shell.shows_text("Changes for Captain Rook"));
    shell.press("escape");
    shell.expect_no_target("Done with changes", "Escape closes the form");
    let limit = "あ".repeat(120);
    let over = format!("{limit}x");
    shell.click(&change);
    shell.type_text(&over);
    shell.press("ctrl-s");
    shell = shell.reopen("run-overrides");
    ready(&mut shell);
    assert_eq!(
        shell.read_app(|app| app.encounters.typed(&key, "name").map(str::to_owned)),
        Some(over),
        "a long display name stays in the local draft"
    );
    shell.click("Display name");
    shell.press("ctrl-a");
    shell.type_text(&limit);
    shell.press("ctrl-s");
    reads_done(&mut shell);
    assert!(
        !shell.encounter_dirty(),
        "the corrected 120-character name saves"
    );
}

/// A member's changes, and another creature for a member whose own is gone, with Undo.
#[test]
fn a_members_changes_and_its_replacement() {
    let mut shell = Shell::new("encounter-groups", Seed::Groups);
    ready(&mut shell);
    open_group(&mut shell, "Rival");
    let change = shell.target_starting("id:roster-change:");
    let key = change.trim_start_matches("id:roster-change:").to_owned();
    shell.click(&change);
    assert!(shell.has_target("Maximum HP: how it changes"));
    other_side(&mut shell, "id:changes-side:", "Watch");
    let side = shell.read_app(|app| app.encounters.changing(&key).unwrap().values.unwrap().side);
    assert_eq!(side.as_deref(), Some("Watch"), "the member's side");
    shell.expect_words("XP 600");
    shell.click("All members of Watch are hostile to the party");
    shell.expect_words("XP 400");
    let expect_side = |shell: &mut Shell, side: &str| {
        let field = shell.expect_unclipped("Changed side value");
        shell
            .unique_text(|text, at| text == side && field.contains(&at.center()))
            .expect("the member’s current side");
    };
    expect_side(&mut shell, "Watch");
    shell.capture("encounter-groups__03a-neutral-member__1200x800");
    shell.click("Use group side");
    expect_side(&mut shell, "Rivals");
    shell.expect_no_target("Use group side", "the member now follows the group");
    assert_eq!(
        shell.read_app(|app| app.encounters.changing(&key).unwrap().values.unwrap().side),
        None
    );
    other_side(&mut shell, "id:group-side:", "watch");
    let (side, id) = shell.read_app(|app| {
        let group = app.encounters.open.group.as_ref().unwrap();
        (group.more.side.clone(), group.id)
    });
    assert_eq!(side, "Watch", "the group's Default side");
    shell.expect_words("XP 0");
    assert_eq!(
        shell.read_app(|app| app.encounters.hostility(Table::Group(id), "Watch")),
        Some(false),
        "the group and member share one side"
    );
    shell.click(&format!("id:changes-side:{key}"));
    shell.click(Query::menu("Enemies"));
    shell.click("Done with changes");
    shell.expect_words("XP 200");
    assert!(!shell.has_target("Maximum HP: how it changes"));
    shell.click("Save group");
    shell.click("id:group-back");
    shell.type_in("New encounter", "Night shift");
    shell.type_in("Find a creature or party member", "Wolf");
    shell.click("Add Wolf");
    let wolf = shell.roster_lines().pop().unwrap().key;
    shell.click_through(&["id:participant-groups", "Keep Rival Team as a later wave"]);
    shell.click(&format!("id:roster-edit:{wolf}"));
    shell.click(&format!("id:roster-side:{wolf}"));
    shell.click(Query::menu("Watch"));
    assert_eq!(
        shell.read_app(|app| app.encounters.hostility(Table::Roster, "Watch")),
        Some(false),
        "the group choice brings its relation before the group joins"
    );
    shell.click_through(&["Done with changes", "Add Rival Team"]);
    let captain = shell
        .roster_lines()
        .into_iter()
        .find(|line| line.name == "Rival Captain")
        .unwrap();
    shell.click(&format!("id:roster-edit:{}", captain.key));
    shell.expect_no_target(
        &format!("id:roster-side:{}", captain.key),
        "an override owns the side",
    );
    shell.expect_unclipped("Use row side");
    shell.click(&format!("id:changes-side:{}", captain.key));
    shell.click(Query::menu("Watch"));
    shell.click("Save encounter");
    let saved = std::fs::read_to_string(shell.note("Encounters/Night shift.md")).unwrap();
    let note = splat_content::content::Entry::parse("Encounters/Night shift.md", &saved).unwrap();
    let plan = &note.fields["splat_encounter"];
    let slots = plan["roster"].as_sequence().unwrap();
    let saved_row = |key: &str| slots.iter().find(|slot| slot["key"] == key).unwrap();
    assert_eq!(saved_row(&wolf)["side"], "Watch");
    let slot = saved_row(&captain.key);
    assert_eq!(slot["overrides"]["side"], "Watch");
    assert_eq!(slot["side"], "Watch");
    assert_eq!(
        splat_content::content::sides::encounter(plan["sides"].as_mapping().unwrap(), "Watch"),
        splat_content::content::sides::Role::Neutral
    );
    assert!(!saved.contains("watch"), "{saved}");
    assert_eq!(
        shell.read_app(|app| app.encounters.hostility(Table::Roster, "Watch")),
        Some(false)
    );
    shell.click("Done with changes");
    shell.click("Add Rival Team");
    let other = shell
        .roster_lines()
        .into_iter()
        .rev()
        .find(|line| line.name == "Rival Captain")
        .unwrap();
    assert_ne!(captain.key, other.key);
    shell.click(&format!("id:roster-edit:{}", other.key));
    shell.click(&format!("id:changes-side:{}", other.key));
    shell.click(Query::menu("Party"));
    shell.click("id:encounter-start");
    shell.read_run(|run| {
        let member = fighter(run, &captain.key);
        assert_eq!(member.side, "Watch");
        let ally = fighter(run, &other.key);
        assert_eq!(ally.side, "party");
    });
    ready(&mut shell);
    open_group(&mut shell, "Lost");
    assert!(shell.has_text(|words| words.contains("Maximum HP would become −")));
    shell.target_starting("id:roster-change:");
    let members = shell.group_members().unwrap_or_default();
    shell.click_starting("Replace ");
    shell.type_in("Replacement creature", "not a creature anywhere");
    shell.expect_words("No creatures match “not a creature anywhere”.");
    shell.click("Clear the search");
    shell.type_in("Replacement creature", "not a creature anywhere");
    shell.click("Clear replacement search");
    shell.click_through(&["Next replacements", "Previous replacements"]);
    shell.type_in("Replacement creature", "Ember");
    shell.press("tab");
    shell.expect_focus("Clear replacement search");
    shell.press("enter");
    shell.expect_focus("Replacement creature");
    assert_eq!(
        shell.group_members().unwrap(),
        members,
        "Clear keeps the member"
    );
    shell.type_in("Replacement creature", "Ember");
    shell.expect_bounds("Use Ember Cultist", "the picker offers it");
    shell.press("down up enter");
    let replaced = shell.group_members().unwrap_or_default();
    assert_ne!(replaced, members, "Use replaced the member's creature");
    assert_eq!(shell.group_dirty(), Some(true));
    shell.click_starting("Undo ");
    let back = shell.group_members().unwrap_or_default();
    assert_eq!(back, members, "Undo puts the old creature back");
}

#[test]
fn a_local_party_starts_with_a_new_character() {
    let mut shell = Shell::small("encounter-local-party", Seed::Campaign);
    shell.update_app(|app| {
        app.campaigns.link(None).unwrap();
    });
    ready(&mut shell);
    shell.click_through(&["New encounter", "id:participant-party"]);
    shell.capture("encounter-local-party__empty__960x640");
    shell.expect_words("No party members yet. In Party, choose New character…");
    assert!(!shell.has_text(|words| words.contains("Connect to D&D Beyond")));
    shell.type_in("Find a party member", "Mara");
    shell.settle();
    shell.expect_words("No party members match “Mara”.");
}

/// The name and the action belong to one row, even when that row has a second line.
fn nearby(shell: &mut Shell, list: &str, name: &str, action: &str) {
    let panel = shell.expect_unclipped(list);
    let button = shell.expect_unclipped(action);
    let (_, title) = shell
        .unique_text(|words, at| words == name && panel.contains(&at.center()))
        .unwrap_or_else(|| panic!("no {name} in {list}"));
    assert!(
        title.left() > panel.left() + crate::gui::theme::MARK_WIDTH,
        "{name} needs room for the keyboard bar: {title:?} in {panel:?}"
    );
    // Brannoch has a longer second line and the In roster mark before Remove.
    let distance = button.left() - title.left();
    assert!(
        panel.contains(&button.center())
            && button.top() <= title.bottom()
            && button.bottom() >= title.top()
            && distance >= px(0.)
            && distance <= px(272.),
        "{action} far from its name: {title:?} and {button:?}"
    );
}

/// The Groups tab of the finder shows more as the window grows.
#[test]
fn group_finder_with_eligibility_and_members() {
    let views = crate::gui::harness::layout(
        "encounter-group-members",
        Seed::OwnedGroups,
        |shell| {
            ready(shell);
            let name = "Rival Team";
            let file = shell.note("Encounter Groups/Rival Team.md");
            let text = std::fs::read_to_string(file).unwrap();
            let id = splat_content::content::file_id(&text).whole().unwrap();
            let copy = text.replace(&id.to_string(), &uuid::Uuid::from_u128(78).to_string());
            let path = format!("South/{name}.md");
            crate::test_support::write_note_fixture(&shell.campaign().path, &path, None, &copy)
                .unwrap();
            reload(shell);
            open_encounter(shell, "Shrine of Cinders");
            shell.click("id:participant-groups");
        },
        |shell| {
            nearby(shell, "Matching groups", "Lost Patrol", "Add Lost Patrol");
            shell.expect_unclipped("Add Lost Patrol");
            shell.expect_unclipped("Keep Lost Patrol as a later wave");
            shell.screen_reader();
            shell.tab_to_active_row("Find a group");
            shell.press("home");
            shell.expect_accessible_focus("Goblin Wave");
            shell.press("down");
            shell.expect_accessible_focus("Lost Patrol");
            let size = shell.expect_unclipped("Matching groups").size;
            shell.type_in("Find a group", "Rival Team");
            shell.settle();
            let mut choices = ["Encounter Groups", "South"].map(|folder| {
                let name = format!("Rival Team · {folder}");
                shell.expect_words(&name);
                let add = shell.expect_unclipped(&format!("Add {name}"));
                shell.expect_unclipped(&format!("Keep {name} as a later wave"));
                (add.top(), name)
            });
            shell.capture_layout("encounter-group-twins");
            assert_eq!(shell.expect_unclipped("Matching groups").size, size);
            choices.sort_by_key(|(top, _)| *top);
            shell.tab_to_active_row("Find a group");
            shell.press("home");
            shell.expect_accessible_focus(&choices[0].1);
            shell.press("down");
            shell.expect_accessible_focus(&choices[1].1);
            shell.click("Add Rival Team · South");
            shell.settle();
            shell.expect_words("Added “Rival Team · South” to the roster.");
            shell.click("Keep Rival Team · Encounter Groups as a later wave");
            shell.settle();
            shell.expect_words("Copied “Rival Team · Encounter Groups” for later.");
            shell.expect_unclipped("Undo copy Rival Team · Encounter Groups");
            size
        },
    );
    assert!(
        views.minimum.height < views.narrow.height
            && views.compact.height < views.desktop.height
            && views.desktop.height < views.tall.height
            && views.full_4k.height >= views.tall.height,
        "{views:?}"
    );
    assert!(
        views.compact.width < views.desktop.width && views.desktop.width <= views.full_4k.width
    );
}

/// The list cuts the row a little, and the bar of the result makes the list shorter. No press moves
/// the row.
#[test]
fn a_low_row_of_the_finder_stays_under_the_pointer() {
    let mut shell = Shell::small("encounter-low-row", Seed::Campaign);
    ready(&mut shell);
    open_encounter(&mut shell, "Shrine of Cinders");
    shell.replace_in("Find a creature or party member", "dragon");
    shell.settle();
    let found = shell.update_app(|app| {
        app.encounters
            .results(Roster::Encounter, &Default::default())
    });
    let whole = shell.whole_rows("add:");
    assert!(whole > 2 && found.rows.len() > whole, "{whole}");
    let name = found.rows.get(whole - 1).unwrap().name.clone();
    shell.screen_reader();
    shell.tab_to_active_row("Find a creature or party member");
    shell.press("home down");
    shell.expect_accessible_focus(&found.rows.get(1).unwrap().name);
    let at = shell.expect_unclipped(&format!("Add {name}")).center();
    for count in 1..=3 {
        shell.click_at(at);
        let added = shell.roster_lines().pop().unwrap();
        assert_eq!((added.name, added.count), (name.clone(), count));
        shell.expect_unclipped("Window results");
    }
    // "cr" is on every creature's line. End goes straight to the last result.
    use crate::gui::kit::key_list::take_visits;
    let search = "Find a creature or party member";
    shell.replace_in(search, "c");
    take_visits();
    shell.type_text("r");
    shell.settle();
    let typed = take_visits();
    let found = shell.update_app(|app| {
        assert_eq!(app.encounters.search, "cr");
        app.encounters
            .results(Roster::Encounter, &Default::default())
    });
    assert!(found.rows.len() > 300);
    let last = found.rows.get(found.rows.len() - 1).unwrap().name.clone();
    shell.tab_to_active_row(search);
    take_visits();
    shell.press("end");
    shell.settle();
    let moved = take_visits();
    shell.expect_accessible_focus(&last);
    shell.expect_unclipped(&format!("Add {last}"));
    shell.capture("encounter-low-row__last-creature__960x640");
    eprintln!("creature row IDs after typing and End: {typed}, {moved}");
    assert!(
        typed <= 128 && moved <= 128,
        "creature row IDs after typing and End: {typed}, {moved}"
    );
}

/// Lookup adds to the group that the DM chose, also when the finder is hidden.
#[test]
fn lookup_adds_to_the_chosen_group_with_the_finder_hidden() {
    let mut shell = Shell::small("encounter-destinations", Seed::Campaign);
    ready(&mut shell);
    open_encounter(&mut shell, "Shrine of Cinders");
    let xp = roster_difficulty(&mut shell);
    let new = "New group for this encounter";
    shell.click_through(&[new, new]);
    assert_eq!(shell.destination().as_deref(), Some("New group 2"),);
    shell.replace_in("Group name: New group 2", "New group");
    let choose = "Choose where to add creatures";
    shell.click(choose);
    shell.press("home down enter");
    assert_eq!(
        shell.destination().as_deref(),
        Some("Group 1 · New group"),
        "Home then Down chooses the first card"
    );
    shell.click(choose);
    shell.press("end enter ctrl-k");
    shell.expect_index();
    shell.click_starting("Roster ");
    shell.click(crate::lookup::SEARCH_NAME);
    shell.type_text("Guard");
    let guards = |shell: &mut Shell| {
        shell.read_app(|app| {
            let draft = app.encounters.open.draft.as_ref().unwrap();
            let id = app.lookup.current_id().unwrap();
            draft.groups[1]
                .rows
                .iter()
                .filter(|row| row.creature.as_ref().and_then(|c| c.id) == Some(id))
                .map(|row| row.number())
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(shell.lookup_entry_name().as_deref(), Some("Guard"));
    shell.click("id:lookup-world-add-to-encounter");
    assert_eq!(
        guards(&mut shell),
        [1],
        "the reader uses the selected group"
    );
    assert_eq!(roster_difficulty(&mut shell), xp);
    shell.click("Undo add Guard");
    assert!(guards(&mut shell).is_empty());
    shell.replace_in("How many to fight", "3");
    shell.expect_unclipped("Add 3 × Guard to Group 2 · New group");
    shell.capture("encounter-destinations__01-count__960x640");
    shell.click("Add 3 × Guard to Group 2 · New group");
    assert_eq!(guards(&mut shell), [3]);
    shell.expect_words("Added 3 × “Guard” to Group 2 · New group.");
    shell.click("Undo add Guard");
    assert!(guards(&mut shell).is_empty());
    // The explicit chooser can add to the starting roster without changing the selected group.
    shell.click("id:lookup-world-file-more");
    shell.expect_unclipped(Query::menu("Add to encounter… · 3 creatures"));
    shell.capture("encounter-destinations__02-choose__960x640");
    shell.click(Query::menu("Add to encounter… · 3 creatures"));
    shell.click("Add to Shrine of Cinders");
    let roster = shell.roster_lines().pop().unwrap();
    assert_eq!((roster.name.as_str(), roster.count), ("Guard", 3));
    assert!(guards(&mut shell).is_empty());
    shell.click("Undo add Guard");
    assert_eq!(roster_difficulty(&mut shell), xp);
    shell.click(crate::lookup::SEARCH_NAME);
    shell.press("shift-f10");
    shell.expect_unclipped(Query::menu("Add to encounter… · 3 creatures"));
    shell.click(Query::menu("Add to Group 2 · New group · 3 creatures"));
    assert_eq!(guards(&mut shell), [3]);
    shell.click("Undo add Guard");
    let to = shell.scroll_into_view("id:roster-party");
    if shell.has_target("Show the results") {
        shell.click("Show the results");
    }
    let from = shell.expect_unclipped("id:lookup-result-0").center();
    shell.hold_and_move(from, to);
    shell.expect_words("3 × Guard → Group 2 · New group");
    shell.capture("encounter-destinations__03-drag__960x640");
    shell.release(to);
    assert_eq!(guards(&mut shell), [3]);
    shell.click("Undo add Guard");
    assert!(guards(&mut shell).is_empty());
    shell.replace_in("How many to fight", "1");
    shell.click(crate::lookup::SEARCH_NAME);
    shell.press("shift-f10");
    // Lookup names the second card.
    shell.click(Query::menu("Add to Group 2 · New group"));
    assert_eq!(
        shell
            .own_groups()
            .iter()
            .map(|group| group.1)
            .collect::<Vec<_>>(),
        [0, 1],
        "only the chosen group gets the Guard"
    );
    assert_eq!(
        roster_difficulty(&mut shell),
        xp,
        "a later arrival leaves starting XP alone"
    );
    expect_empty_first_group(&mut shell);
    shell.expect_contains("Add a creature to Group 1 · New group first.");
    shell.click("Show group");
    shell.expect_focus("Group name: Group 1 · New group");
    shell.expect_unclipped("Add creatures to Group 1 · New group");
    shell.expect_target(
        "Add creatures to Group 2 · New group",
        "the other card has its own name",
    );
    assert_eq!(shell.destination().as_deref(), Some("Group 2 · New group"));
    // The draft and the chosen group are still open behind a different page.
    shell.show_page(Page::Party);
    if !shell.lookup_open() {
        shell.press("ctrl-k");
    }
    shell.replace_in("How many to fight", "3");
    shell.click("Add 3 × Guard to Group 2 · New group");
    assert_eq!(guards(&mut shell), [4]);
    shell.expect_words("Added 3 × “Guard” to Group 2 · New group. Count is now 4.");
    shell.expect_unclipped("Open draft");
    shell.click("Undo add Guard");
    assert_eq!(guards(&mut shell), [1]);
    // Lookup shows the row result even though the encounter editor is on another page.
    let add = "Add 3 × Guard to Group 2 · New group";
    shell.click(add);
    shell.expect_unclipped("Undo add Guard");
    assert_eq!(guards(&mut shell), [4]);
    shell.press("ctrl-z");
    assert_eq!(guards(&mut shell), [1], "one press for the visible result");
    // A closed result is still in Recent actions. Opening it makes the change visible again.
    shell.click_through(&[add, "Dismiss this message"]);
    shell.expect_no_target("Undo add Guard", "the result is closed");
    shell.click("Recent actions");
    shell.expect_unclipped("Undo add Guard");
    assert_eq!(guards(&mut shell), [4]);
    shell.press("ctrl-z");
    assert_eq!(
        guards(&mut shell),
        [1],
        "one press with Recent actions open"
    );
    shell.click(add);
    shell.press("ctrl-t");
    shell.expect_no_target("Undo add Guard", "Trackers covers the reader");
    shell.press("ctrl-z");
    assert_eq!(
        guards(&mut shell),
        [4],
        "a hidden change needs confirmation"
    );
    shell.expect_contains("Press again to undo.");
    shell.press("ctrl-z");
    assert_eq!(guards(&mut shell), [1]);
    shell.press("ctrl-t");

    let hidden = |shell: &mut Shell, reason: &str, capture: &str| {
        shell.expect_no_target("Undo add Guard", reason);
        assert!(!shell.read_window(|window, _| crate::gui::kit::field::typing(window)));
        assert_eq!(guards(shell), [4]);
        shell.press("ctrl-z");
        assert_eq!(
            guards(shell),
            [4],
            "{reason} must ask before changing the group"
        );
        shell.expect_words("Encounters · Added 3 × “Guard” to Group 2 · New group. Count is now 4. Press again to undo.");
        shell.capture(capture);
        shell.press("ctrl-z");
        assert_eq!(guards(shell), [1]);
    };
    shell.click_through(&[add, "Dismiss this message"]);
    hidden(
        &mut shell,
        "a dismissed result",
        "encounter-destinations__04-dismissed__960x640",
    );

    // The NPC can cover the result without closing Lookup or losing the draft.
    shell.click_through(&["Clear", "Generate NPC"]);
    shell.replace_in("NPC name", "Brass Herald");
    shell.press("escape");
    shell.replace_in(crate::lookup::SEARCH_NAME, "Guard");
    shell.replace_in("How many to fight", "3");
    shell.click(add);
    shell.expect_unclipped("Undo add Guard");
    shell.click("id:lookup-unsaved-show");
    shell.tab_into("Reroll look", 30);
    hidden(
        &mut shell,
        "the NPC card",
        "encounter-destinations__05-npc__960x640",
    );
    assert_eq!(
        shell.read_app(|app| app.lookup.generated().unwrap().name.clone()),
        "Brass Herald"
    );
}

#[test]
fn starting_hp_and_temp_hp_each_override_party() {
    let mut shell = Shell::new("encounter-carry", Seed::OwnedGroups);
    ready(&mut shell);
    shell.show_page(Page::Party);
    shell.new_member("Bex Hand", "15", "22");
    shell.press("ctrl-s");
    shell.show_page(Page::Encounters);
    reload(&mut shell);
    open_encounter(&mut shell, "Shrine of Cinders");
    shell.click_through(&["id:participant-party", "Add Bex Hand"]);
    shell.click_through(&["id:encounter-sync", "Save encounter"]);
    let party: Vec<_> = shell
        .roster_lines()
        .into_iter()
        .filter(|line| line.party)
        .collect();
    let cases = [
        (Some(9), Some(0), (9, 0)),
        (Some(9), None, (9, 0)),
        (None, Some(5), (7, 5)),
        (None, None, (7, 2)),
        (None, None, (0, 2)),
        // Bex has no sheet.
        (None, None, (7, 2)),
    ];
    assert_eq!(party.len(), cases.len());
    shell.update_app(|app| {
        use splat_party::party::Health;
        for (at, row) in party.iter().enumerate() {
            let (member, hp) = (row.creature.unwrap(), if at == 4 { 0 } else { 7 });
            app.party.set_own(member, Health::Hp, hp);
            app.party.set_own(member, Health::Temp, 2);
        }
        app.party.end_edit();
    });
    shell.settle();
    let campaign = shell.campaign();
    // A reader follows Party for a player who fights on another side.
    let shrine = std::fs::read_to_string(shell.note("Encounters/Shrine of Cinders.md")).unwrap();
    let id = splat_content::content::file_id(&shrine).whole().unwrap();
    let watch = shrine
        .replace(&id.to_string(), "6f1d2f0e-6a0b-4b52-9d0c-3b1f5a7c9e10")
        .replace("Shrine of Cinders", "The turncoat")
        .replacen("| party |", "| watch (player) |", 1);
    assert!(watch.contains("| watch (player) |"), "{watch}");
    std::fs::write(shell.note("Encounters/The turncoat.md"), watch).unwrap();
    reload(&mut shell);
    shell.show_page(Page::Library);
    shell.press("ctrl-k");
    shell.expect_index();
    shell.type_text("The turncoat");
    for hp in [7, 8, 7] {
        shell.update_app(|app| {
            let member = party[0].creature.unwrap();
            app.party
                .set_own(member, splat_party::party::Health::Hp, hp);
            app.party.end_edit();
        });
        shell.settle();
        let start = format!("{hp}/");
        assert!(shell.has_text(|text| text.starts_with(&start)), "{hp} HP");
    }
    shell.capture("encounter-carry__01-reader__1200x800");
    shell.click("Close Lookup");
    shell.show_page(Page::Encounters);
    // The boxes offer what the player gets without them.
    let offered = shell.read_app(|app| app.encounters.starting(&party[0].key).unwrap());
    assert_eq!(offered.map(|value| value.usual), [Some(7), Some(2)]);
    shell.update_app(|app| {
        let page = &mut app.encounters;
        for (row, (hp, temp, _)) in party.iter().zip(cases) {
            page.set_starting(&row.key, "hp", hp.map(Ok).as_ref());
            page.set_starting(&row.key, "temporary_hp", temp.map(Ok).as_ref());
        }
    });
    let lines = shell.roster_lines();
    // The list says the same of the saved encounter.
    shell.click_through(&["Save encounter", "Back to encounters"]);
    let saved: Vec<_> = shell.visible_words().collect();
    open_encounter(&mut shell, "Shrine of Cinders");
    shell.update_app(|app| app.encounters.start(false, &campaign));
    shell.read_run(|run| {
        for (row, (_, _, (hp, temp))) in party.iter().zip(cases) {
            let player = fighter(run, &row.key);
            assert_eq!(
                (player.hp(), player.temporary_hp),
                (Some(hp), temp),
                "{}",
                row.name
            );
            let mut words = format!("{hp}/{}", player.max_hp.unwrap());
            if temp > 0 {
                words += &format!(" +{temp} temp");
            }
            let line = lines.iter().find(|line| line.key == row.key).unwrap();
            let fact = format!("HP {words}").replace(' ', "\u{a0}");
            let facts: Vec<_> = line.facts.iter().map(|(words, ..)| words).collect();
            assert!(
                facts.contains(&&fact),
                "{}: {facts:?}, not {fact}",
                row.name
            );
            assert!(saved.contains(&words), "no {words} among {saved:?}");
        }
    });
    shell.settle();
    shell.expect_contains("Kestrel Dunmoor at 11/41 with 5 temporary HP");
    shell.click("Use the starting HP");
    shell.read_run(|run| {
        let player = fighter(run, &party[2].key);
        assert_eq!((player.hp(), player.temporary_hp), (Some(11), 5));
    });
}

fn open_shrine_reserve(shell: &mut Shell) -> (uuid::Uuid, String, String) {
    ready(shell);
    open_encounter(shell, "Shrine of Cinders");
    shell.read_app(|app| {
        let group = app
            .encounters
            .all_groups()
            .find(|g| g.name == "Shrine Reserve")
            .unwrap();
        (group.id, group.key.to_string(), group.rows[0].key.clone())
    })
}

fn side_editor_choices(shell: &mut Shell) -> usize {
    let width = shell.size().width;
    assert_eq!(
        shell.has_target("Stat block for Aboleth"),
        width >= px(1920.)
    );
    assert_eq!(shell.has_target("Roster column"), width >= px(3840.));
    shell.whole_rows("add:")
}

fn expect_more_choices(rows: crate::gui::harness::Layout<usize>) {
    assert!(
        rows.minimum > 0
            && rows.narrow > rows.minimum
            && rows.desktop >= rows.narrow
            && rows.desktop > rows.compact
            && rows.tall > rows.desktop
            && rows.full_4k >= rows.tall,
        "the taller editors show more complete creature choices: {rows:?}"
    );
}

/// The encounter sets the rule for a side even when the group would choose the opposite.
#[test]
fn group_side_rule_layout() {
    const WATCH: &str = "Shrine of Cinders treats Watch as neutral to the party.";
    const SCOUTS: &str = "Shrine of Cinders treats Scouts as hostile to the party.";
    const FALLBACK: &str = "Treat Watch as hostile by default";
    const MEMBER: &str = "Treat Scouts as hostile by default";
    let measure = |shell: &mut Shell, name: &str| {
        shell.capture_layout(name);
        side_editor_choices(shell)
    };
    let views = crate::gui::harness::layouts("group-side-rule", Seed::OwnedGroups, |shell| {
        let (id, key, member) = open_shrine_reserve(shell);
        shell.update_and_notify(|root| {
            let page = &mut root.app.encounters;
            page.set_default_side(&key, "Watch");
            page.set_hostility(Table::Group(id), "Watch", true);
            page.set_side("actor_cultist_1", "Watch");
            page.set_hostility(Table::Roster, "Watch", false);
            page.set_side("actor_cultist_2", "Scouts");
            page.set_hostility(Table::Roster, "Scouts", true);
        });
        shell.settle();
        shell.scroll_into_view(&format!("id:roster-edit:{member}"));
        let embedded = measure(shell, "encounter-group-side-rule");
        shell.expect_words("XP 0");
        shell.expect_words(WATCH);
        shell.expect_unclipped(FALLBACK);
        shell.expect_no_target(
            "All members of Watch are hostile to the party",
            "the encounter says otherwise",
        );
        shell.screen_reader();
        let fallback = |shell: &mut Shell| {
            shell.accessible("CheckBox", &format!("{FALLBACK}. {WATCH}"))["toggled"].clone()
        };
        assert_eq!(fallback(shell), "True");
        shell.click(&format!("id:group-side:{id}:hostile"));
        assert_eq!(
            fallback(shell),
            "False",
            "the group and encounter now agree"
        );
        shell.expect_words(WATCH);
        shell.expect_words("XP 0");
        shell.press("space");
        assert_eq!(fallback(shell), "True");
        shell.expect_words("XP 0");
        shell.click_through(&["Save encounter", "id:encounter-back"]);

        open_group(shell, "Shrine Reserve");
        shell.expect_words(WATCH);
        shell.expect_words("XP 0");
        assert_eq!(fallback(shell), "True", "the group's choice survived Save");
        let member = shell.member_key(0);
        shell.update_and_notify(|root| {
            let page = &mut root.app.encounters;
            page.set_side(&member, "Scouts");
            page.set_hostility(Table::Group(id), "Scouts", false);
        });
        shell.settle();
        shell.click(&format!("id:roster-edit:{member}"));
        shell.scroll_into_view("Maximum HP: how it changes");
        let alone = measure(shell, "group-member-side-rule");
        shell.expect_unclipped("Use group side");
        shell.expect_words(SCOUTS);
        shell.expect_unclipped(MEMBER);
        assert_eq!(
            shell.accessible("CheckBox", &format!("{MEMBER}. {SCOUTS}"))["toggled"],
            "False"
        );
        shell.expect_words("XP 100");
        shell.click("Done with changes");
        let owner = format!("id:group-belongs:{id}");
        shell.scroll_into_view(&owner);
        for next in ["Bridge Ambush", "Any encounter"] {
            shell.click_through(&[&owner, next]);
            shell.expect_no_target(FALLBACK, "the new owner has no rule for Watch");
            shell.expect_unclipped("All members of Watch are hostile to the party");
            shell.expect_words("XP 0");
        }
        shell.expect_words("A run of any encounter offers this group.");
        shell.click_through(&[&owner, "Shrine of Cinders"]);
        shell.expect_words(WATCH);
        shell.expect_words("XP 100");
        (embedded, alone)
    });
    expect_more_choices(views.map(|v| v.0));
    expect_more_choices(views.map(|v| v.1));
}

#[test]
fn a_group_follows_its_encounters_waiting_draft() {
    use crate::gui::theme::{MIN_TARGET, S, Type, TypeFace};

    let views = crate::gui::harness::layouts("group-owner-draft", Seed::OwnedGroups, |shell| {
        let (id, key, _) = open_shrine_reserve(shell);
        let size = shell.size();
        let tick = format!("id:group-side:{id}:hostile");
        const GUARDS: &str = "Palace guards at the eastern gate of the old city";
        for (tag, side) in [
            ("bystanders", "Bystanders"),
            ("long", "Palace guards at the eastern gate"),
            ("guards", GUARDS),
            ("night", "Night watch"),
        ] {
            shell.update_and_notify(|root| {
                let page = &mut root.app.encounters;
                page.set_default_side(&key, side);
                page.set_hostility(Table::Group(id), side, true);
                page.set_side("actor_cultist_1", side);
                page.set_hostility(Table::Roster, side, false);
            });
            shell.settle();
            shell.scroll_into_view(&tick);
            let bounds = shell.expect_unclipped(&tick);
            let name = format!("group-owner-draft__{tag}");
            if size.width == px(960.) {
                // The press target can fit even if the words cross the gutter into the scroll bar.
                let shot = shell.capture_pixels(&format!("{name}__960x{}", f32::from(size.height)));
                let scale = shot.width() as f32 / f32::from(size.width);
                let pixel = |v| (f32::from(v) * scale) as u32;
                let ink = |left, right, top| {
                    (pixel(top)..pixel(bounds.bottom()))
                        .any(|y| (pixel(left)..pixel(right)).any(|x| shot.get_pixel(x, y)[0] > 160))
                };
                let text = bounds.left() + MIN_TARGET;
                assert!(
                    ink(text, bounds.right(), bounds.top()),
                    "no label for {side}"
                );
                if side == GUARDS {
                    assert!(bounds.size.height > MIN_TARGET, "{side}: {bounds:?}");
                    let second = bounds.top() + Type::Body.line_px();
                    assert!(
                        ink(text, bounds.right(), second),
                        "{side} needs a second line"
                    );
                } else if matches!(side, "Bystanders" | "Night watch") {
                    assert_eq!(bounds.size.height, MIN_TARGET, "{side} fits on one line");
                }
                assert!(
                    !ink(bounds.right(), bounds.right() + S, bounds.top()),
                    "{side} crosses the right edge"
                );
            } else {
                shell.capture_step(&name);
            }
            shell.expect_unclipped(&format!("Treat {side} as hostile by default"));
        }
        shell.click("Save encounter");
        shell.replace_in("Encounter name", "The last vigil");
        shell.update_and_notify(|root| {
            root.app
                .encounters
                .set_hostility(Table::Roster, "Night watch", true)
        });
        shell.settle();
        shell.expect_words("XP 100");
        shell.click("id:encounter-back");
        groups_tab(shell);
        shell.click("Select Shrine Reserve");
        shell.settle();
        shell.capture_step("group-owner-draft__groups");
        let row = shell.expect_unclipped("Select Shrine Reserve");
        let xp = shell.text_bounds(|words| words == "100");
        assert!(
            xp.is_some_and(|xp| row.contains(&xp.center())),
            "the group row shows 100 XP"
        );
        let ledger = ledger(shell);
        let group = ledger.note(id).unwrap();
        assert_eq!(group.under, "For The last vigil (draft)");
        assert!(group.detail().contains("XP 100"), "{}", group.detail());
        shell.expect_words(&group.under);
        shell.expect_words(&group.detail());
        open_group(shell, "Shrine Reserve");
        shell.capture_step("group-owner-draft__waiting");
        let rule = "The last vigil (draft) treats Night watch as hostile to the party.";
        shell.expect_words(rule);
        shell.expect_words("XP 100");
        shell.screen_reader();
        let choice = format!("Treat Night watch as hostile by default. {rule}");
        assert_eq!(shell.accessible("CheckBox", &choice)["toggled"], "True");
        side_editor_choices(shell)
    });
    expect_more_choices(views);
}

/// Groups of an encounter: a copy, a new group, moves to another owner, each with its Undo.
#[test]
fn an_encounters_own_groups() {
    let mut shell = Shell::new("encounter-owned-groups", Seed::OwnedGroups);
    ready(&mut shell);
    shell.expect_words("Groups that can join");
    shell.expect_words("Shrine Reserve");
    shell.expect_unclipped("Start fight for Shrine of Cinders");
    let join = |shell: &mut Shell| {
        shell.settle();
        let texts = shell.texts().into_iter().map(|(text, _)| text);
        let join: Vec<_> = texts.filter(|text| text.contains("With it: ")).collect();
        join.join("\n")
    };
    let words = join(&mut shell);
    assert!(
        words.contains("Goblin Warrior · XP 100 · With it: XP 500"),
        "{words}"
    );
    shell.capture("encounter-owned-groups__01-list-with-groups__1200x800");
    // Only a side against the party makes the fight harder.
    let note = shell.note("Encounter Groups/Shrine Reserve.md");
    let foes = std::fs::read_to_string(&note).unwrap();
    let shrine = std::fs::read_to_string(shell.note("Encounters/Shrine of Cinders.md")).unwrap();
    let shrine = splat_content::content::file_id(&shrine).whole().unwrap();
    for (side, with_it) in [
        ("party", "Goblin Warrior · With it: XP 400"),
        ("Bystanders", "Goblin Warrior · With it: XP 400"),
        ("Rivals", "Goblin Warrior · XP 100 · With it: XP 500"),
    ] {
        let fields = format!(
            "splat_id: {}\nsplat_kind: encounter_group\nsplat_name: Shrine Reserve\nsplat_encounter_group:\n  side: {side}\n  sides: {{Bystanders: neutral, Rivals: hostile}}\n  encounter: {{id: {shrine}}}\n  members:\n  - creature: {{key: 'dnd2024:creatures/goblin_warrior'}}\n    count: 2\n",
            uuid::Uuid::from_u128(77),
        );
        let text = splat::content::formats::fixture("Shrine Reserve.md", &fields, "").unwrap();
        std::fs::write(&note, text).unwrap();
        reload(&mut shell);
        let words = join(&mut shell);
        assert!(words.contains(with_it), "{side}: {words}");
    }
    // A note that Splat cannot read is named with no press. `Try again` reads it after a repair.
    std::fs::write(&note, "---\nsplat_id: [\n---\n").unwrap();
    reload(&mut shell);
    shell.expect_contains(
        "Shrine Reserve.md: The properties at the top of this note cannot be read (line 2).",
    );
    shell.expect_unclipped("Edit in Obsidian: Shrine Reserve.md");
    shell.expect_unclipped("Show file: Shrine Reserve.md");
    shell.capture("encounter-group-joins__file-to-repair__1200x800");
    std::fs::write(&note, foes).unwrap();
    shell.click("Try again");
    ready(&mut shell);
    shell.expect_no_target("Try again", "every note is read, and the section is closed");
    shell.expect_words("Shrine Reserve");
    open_encounter(&mut shell, "Shrine of Cinders");
    expect_sheets(&mut shell);
    let hero = shell
        .roster_lines()
        .into_iter()
        .find(|row| row.party)
        .unwrap()
        .key;
    let change = |shell: &mut Shell, ac| {
        shell.update_app(|app| app.encounters.change(&hero, |v| v.armor_class = ac));
        shell.settle();
    };
    change(&mut shell, Some(Change::Set(23)));
    let line = shell
        .roster_lines()
        .into_iter()
        .find(|row| row.key == hero)
        .unwrap();
    assert!(
        line.facts
            .iter()
            .any(|(word, ..)| word.replace('\u{a0}', " ").starts_with("Sheet AC "))
    );
    assert!(line.changed.unwrap().contains("AC 23"));
    change(&mut shell, None);
    let edit = format!("id:roster-edit:{hero}");
    let hp = format!("id:roster-number:hp:{hero}-well");
    let temp = format!("id:roster-number:temporary_hp:{hero}-well");
    shell.click_through(&["id:encounter-sync", "id:roster-party", &edit]);
    shell.click_starting("More changes");
    for (field, well, value) in [("hp", &hp, "9-"), ("temporary_hp", &temp, "3-")] {
        shell.click(&format!("id:roster-value:{field}:{hero}"));
        shell.replace_in(well, value.trim_end_matches('-'));
        shell.press("end");
        shell.type_text("-");
    }
    assert!(
        shell
            .target_starting("More changes")
            .contains("Starting HP 9")
    );
    assert!(shell.read_app(|app| app.encounters.copy_row_blocked(&hero).is_some()));
    shell.click("id:encounter-sync");
    assert!(shell.read_app(|app| app.encounters.starting(&hero).is_none()));
    assert_eq!(
        shell.read_app(|app| app.encounters.copy_row_blocked(&hero)),
        None
    );
    assert_eq!(
        shell.target_starting("More changes"),
        "More changes",
        "the sheet supplies HP during sync"
    );
    shell.click("Save encounter");
    assert!(
        !shell.encounter_dirty(),
        "hidden numbers do not block Save or Start"
    );
    assert!(shell.read_app(|app| app.encounters.start_button().unwrap().blocked().is_none()));
    shell.click("id:encounter-sync");
    assert_eq!(
        shell.read_app(|app| app.encounters.starting(&hero).unwrap()[0].value),
        Some(9)
    );
    for (well, value) in [(&hp, "9-"), (&temp, "3-")] {
        shell.click(well);
        shell.press("ctrl-a ctrl-c");
        shell.expect_clipboard(value, "switching sync off restores the unfinished number");
    }
    shell.click_through(&["id:encounter-sync", "Start fight"]);
    assert_eq!(shell.page(), Page::Run);
    shell.read_run(|run| {
        let player = fighter(run, &hero);
        assert_eq!((player.hp(), player.temporary_hp), (Some(58), 5));
    });

    let mut shell = Shell::new("encounter-owned-groups", Seed::OwnedGroups);
    ready(&mut shell);
    open_encounter(&mut shell, "Shrine of Cinders");
    shell.capture("encounter-owned-groups__04-encounter-with-its-groups__1200x800");
    shell.click("id:participant-groups");
    shell.type_text("rival");
    let before = roster_len(&mut shell);
    let before_xp = roster_difficulty(&mut shell);
    // A sync puts a group above the chosen one: Enter still adds the chosen one.
    shell.press("down");
    let patrol = std::fs::read_to_string(shell.note("Encounter Groups/Lost Patrol.md")).unwrap();
    let id = patrol.lines().find(|line| line.starts_with("splat_id:"));
    let above = patrol
        .replace(
            id.unwrap(),
            &format!("splat_id: {}", uuid::Uuid::from_u128(0x9a7)),
        )
        .replace("Lost Patrol", "First Rivals");
    std::fs::write(shell.note("Encounter Groups/First Rivals.md"), above).unwrap();
    reload(&mut shell);
    shell.expect_unclipped("Add First Rivals");
    shell.press("enter");
    let starting_xp = roster_difficulty(&mut shell);
    let rows = roster_lines(&mut shell);
    assert_eq!(rows.len(), before + 2);
    assert_eq!(rows[before].0, "Rival Captain");
    assert!(rows[before].1.contains("HP 43") && rows[before].1.contains("Rivals"));
    assert_eq!(shell.roster_lines()[before + 1].count, 2);
    let starting = roster_lines(&mut shell);
    let file = shell.note("Encounter Groups/Rival Team.md");
    let original = std::fs::read(&file).unwrap();
    shell.click("Keep Rival Team as a later wave");
    assert_eq!(roster_lines(&mut shell), starting);
    let copied = |shell: &mut Shell| {
        shell.read_app(|app| {
            let mut groups = app.encounters.all_groups();
            Some(groups.find(|group| group.name == "Rival Team")?.rows.len())
        })
    };
    assert_eq!(copied(&mut shell), Some(2));
    assert!(shown(&mut shell, "Copied “Rival Team” for later."));
    assert_eq!(shell.destination(), None);
    older(&mut shell);
    assert!(shown(&mut shell, "Added “Rival Team” to the roster."));
    assert_eq!(roster_difficulty(&mut shell), starting_xp);
    shell.click("Undo copy Rival Team");
    assert_eq!(copied(&mut shell), None);
    assert_eq!(roster_lines(&mut shell), starting);
    shell.click_through(&["Recent actions", "Undo add Rival Team to the roster"]);
    assert_eq!(roster_len(&mut shell), before);
    assert_eq!(roster_difficulty(&mut shell), before_xp);
    assert_eq!(std::fs::read(file).unwrap(), original);
    let mut shell = Shell::new("encounter-owned-groups", Seed::OwnedGroups);
    ready(&mut shell);
    open_encounter(&mut shell, "Shrine of Cinders");
    shell.click("id:participant-groups");
    shell.type_in("Find a group", "rival");
    shell.click("Keep Rival Team as a later wave");
    let member = shell.read_app(|app| {
        let mut groups = app.encounters.all_groups();
        let group = groups.find(|group| group.name == "Rival Team").unwrap();
        group.rows[0].key.clone()
    });
    shell.expect_bounds("Undo copy Rival Team", "the new copy still has Undo");
    shell.click(&format!("id:roster-edit:{member}"));
    shell.click_starting("More changes");
    shell.type_in("Other effect", "silver-mark");
    shell.press("tab");
    shell.expect_focus("Clear effect");
    shell.press("enter");
    shell.expect_no_target("Remove silver-mark", "Clear adds no effect");
    shell.expect_focus("Other effect");
    shell.type_in("Other effect", "A silver mark");
    shell.expect_no_target("Undo copy Rival Team", "Undo cannot lose the typed effect");
    shell.press("escape");
    shell.expect_no_target("Other effect", "the row is closed");
    shell.click("id:review-encounter-choice");
    shell.expect_unclipped("Other effect");
    shell.press("ctrl-a ctrl-c");
    assert_eq!(shell.clipboard_text().as_deref(), Some("A silver mark"));
    assert_eq!(copied(&mut shell), Some(2));
    // The groups end the roster's column: a tall window shows them whole, so its presses land.
    let mut shell = Shell::sized("encounter-owned-groups", Seed::OwnedGroups, 1200.0, 1800.0);
    // Two encounters of one name in two folders, for Move to.
    let [north, south] = ["North", "South"]
        .map(|folder| empty_encounter(&mut shell, &format!("Encounters/{folder}/Watch Post.md")));
    ready(&mut shell);
    open_encounter(&mut shell, "Shrine of Cinders");
    expect_sheets(&mut shell);
    let count = |shell: &mut Shell| shell.own_groups().len();
    let before = count(&mut shell);
    shell.click("New group for this encounter");
    assert_eq!(count(&mut shell), before + 1,);
    shell.type_text("Ash Hounds");
    shell.press("enter");
    shell.type_text("wolf");
    let hounds = |shell: &mut Shell| {
        shell.read_app(|app| {
            let draft = app.encounters.open.draft.as_ref().unwrap();
            let mut groups = draft.groups.iter();
            let group = groups.find(|group| group.name == "Ash Hounds");
            group.map(|group| group.rows.iter().map(|row| row.number()).sum::<u64>())
        })
    };
    assert_eq!(
        hounds(&mut shell),
        Some(0),
        "after Enter the letters go to the search and not into the name"
    );
    shell.press("enter");
    assert_eq!(
        hounds(&mut shell),
        Some(1),
        "the wolf goes to the new group"
    );
    shell.press("ctrl-a backspace");
    shell.click_through(&[
        "More actions for Shrine Reserve",
        "Make available to any encounter",
    ]);
    // The new group takes what the search adds.
    let roster = roster_len(&mut shell);
    shell.type_in("Find a creature or party member", "wolf");
    let add = first_add(&mut shell);
    shell.click(&add);
    older(&mut shell);
    shell.click("Undo move Shrine Reserve");
    assert_eq!(count(&mut shell), before + 1);
    assert_eq!(roster_len(&mut shell), roster, "the roster did not take it");
    assert_eq!(hounds(&mut shell), Some(2), "the addition stays");
    shell.click("Save encounter");
    assert!(!shell.encounter_dirty(), "Save encounter saves its groups");
    // Two encounters of one name are two rows, told apart by their folders; Down, then Enter,
    // picks the second by its id.
    shell.click("More actions for Ash Hounds");
    shell.type_in("Move to another encounter…", "watch post");
    let rows = [
        ("Watch Post · Encounters/North", north),
        ("Watch Post · Encounters/South", south),
    ]
    .map(|(name, id)| (shell.bounds(name).map(|at| at.origin.y), id));
    assert!(
        rows.iter().all(|(at, _)| at.is_some()),
        "two encounters of one name are two rows: {rows:?}"
    );
    let second = rows
        .iter()
        .max_by(|a, b| a.0.partial_cmp(&b.0).unwrap())
        .map(|(_, id)| *id)
        .unwrap();
    shell.press("down enter");
    assert_eq!(count(&mut shell), before,);
    shell.expect_bounds(
        "Undo move Ash Hounds",
        "a move to another encounter has Undo",
    );
    let folder = if second == north { "North" } else { "South" };
    let destination = format!("Watch Post · Encounters/{folder}");
    let message = format!("Ash Hounds moves to {destination} when you save.");
    let owner = shell.read_app(|app| {
        let mut groups = app.encounters.all_groups();
        groups.find(|group| group.name == "Ash Hounds")?.owner()
    });
    assert_eq!(
        (shown(&mut shell, &message), owner),
        (true, Some(second)),
        "the move names the chosen folder"
    );
    // A moving group's form disappears on Save. Keep both pending fields until each
    // is finished. The encounter's own pending reward stays with the encounter.
    let member = shell.read_app(|app| {
        let mut groups = app.encounters.all_groups();
        let group = groups.find(|group| group.name == "Ash Hounds").unwrap();
        group.rows[0].key.clone()
    });
    shell.click(&format!("id:roster-edit:{member}"));
    shell.click_starting("More changes");
    let field = format!("id:loot-add:{member}");
    shell.type_in(&field, "A copper key");
    shell.press("ctrl-s");
    shell.expect_bounds(
        "Group name: Ash Hounds",
        "Save waits for this member's loot",
    );
    shell.type_in("Other effect", "A silver mark");
    shell.click(&field);
    shell.press("ctrl-a ctrl-c");
    assert_eq!(shell.clipboard_text().as_deref(), Some("A copper key"));
    shell.press("backspace");
    shell.click("Save encounter");
    shell.expect_bounds("Group name: Ash Hounds", "Save waits for the other effect");
    shell.click("Other effect");
    shell.press("ctrl-a ctrl-c");
    assert_eq!(shell.clipboard_text().as_deref(), Some("A silver mark"));
    shell.press("backspace");
    shell.click("Done with changes");
    shell.type_in("Add loot to the encounter", "A separate reward");
    shell.press("enter");
    shell.expect_contains("Added “A separate reward” to encounter loot.");
    shell.click_through(&["Add creatures to Ash Hounds", "Save encounter"]);
    shell.expect_no_target("Group name: Ash Hounds", "the move took effect");
    shell.expect_no_target("Undo move Ash Hounds", "Save ended Undo");
    let note = shell.note("Encounter Groups/Ash Hounds.md");
    let saved = std::fs::read_to_string(note).unwrap();
    assert!(
        saved.contains(&second.to_string()),
        "the group belongs to the second Watch Post by its id: {saved}"
    );
}

fn loot(shell: &mut Shell) -> Vec<String> {
    shell.read_app(|app| app.encounters.open.draft.as_ref().unwrap().loot.clone())
}

/// A saved encounter takes a creature at once, from each place that opens it, and Ctrl+N goes on
/// from it to the next one.
#[test]
fn an_open_encounter_takes_the_first_letters() {
    const SEARCH: &str = "Find a creature or party member";
    let mut shell = Shell::new("encounter-first-letters", Seed::OwnedGroups);
    ready(&mut shell);
    open_encounter(&mut shell, "");
    shell.type_text("wolf");
    assert_eq!(
        shell.read_app(|app| app.encounters.search.clone()),
        "wolf",
        "the letters go to the search of an encounter from the list"
    );
    shell.press("enter");
    assert!(shell.encounter_dirty());
    let first = shell.draft_name();
    shell.press("ctrl-n");
    shell.type_text("Mill Race");
    assert_eq!(shell.draft_name().as_deref(), Some("Mill Race"));
    let waits = shell.read_app(|app| {
        let mut editors = app.encounters.editors();
        editors.any(|open| open.title().map(|(_, name)| name) == first)
    });
    assert!(waits, "the unsaved encounter waits as a draft");
    shell.press("escape");
    open_group(&mut shell, "Shrine Reserve");
    shell.expect_focus("Find a creature");
    shell.press("ctrl-n");
    assert!(shell.group_members().is_some_and(|rows| rows.is_empty()));
    // The narrow editor opens on its roster, and a later look at the search takes no keyboard.
    let mut shell = Shell::sized("encounter-first-letters", Seed::OwnedGroups, 900.0, 640.0);
    ready(&mut shell);
    open_encounter(&mut shell, "");
    shell.expect_no_target(SEARCH, "the roster is on screen first");
    let add = shell.target_starting("Add participants");
    shell.click(&add);
    shell.expect_focus(&add);
}

/// Escape and Enter in the field for loot, and the search for a roll table.
#[test]
fn the_loot_field_says_what_its_keys_do() {
    const FIELD: &str = "Add loot to the encounter";
    const ITEM: &str = "id:loot-suggest-item:";
    let mut shell = Shell::sized("loot-field-keys", Seed::Loot, 1200.0, 1400.0);
    // A second table with the same name and the same dice.
    shell.update_app(|app| {
        let folder = &app.campaigns.active_campaign().unwrap().path;
        let words = std::fs::read_to_string(folder.join("Treasure.md")).unwrap();
        let words = words.replace("# Treasure", "# Hoard\n\n## Treasure");
        let words = words.replace("key=gems", "key=hoard");
        std::fs::write(folder.join("Hoard.md"), words).unwrap();
    });
    shell.reload_index(None);
    ready(&mut shell);
    reads_done(&mut shell);
    open_encounter(&mut shell, crate::fixtures::RUN);
    let before = loot(&mut shell);
    let enter_on = |shell: &mut Shell, name: &str| {
        let row = shell.expect_unclipped(name);
        let mut texts = shell.texts().into_iter();
        texts.any(|(words, at)| words == "Enter" && row.contains(&at.center()))
    };
    shell.type_in(FIELD, "veil");
    let item = shell.target_starting(ITEM);
    let labels = |shell: &mut Shell| {
        let id = super::name_id(item.strip_prefix("id:").unwrap().to_owned());
        [
            shell.expect_unclipped(Query::under(id, "label:Add")).left(),
            shell.expect_unclipped("label:Add as text").left(),
        ]
    };
    let unmarked = labels(&mut shell);
    assert!(enter_on(&mut shell, "Add as text"), "Enter adds the words");
    assert!(!enter_on(&mut shell, &item));
    let creature = first_add(&mut shell);
    assert!(
        !enter_on(&mut shell, &creature),
        "the loot field takes the key"
    );
    shell.click("Find a creature or party member");
    assert!(enter_on(&mut shell, &creature), "Enter adds the creature");
    assert!(!enter_on(&mut shell, "Add as text"));
    shell.click(FIELD);
    shell.press("down");
    assert!(enter_on(&mut shell, &item), "Enter adds the marked item");
    assert_eq!(
        labels(&mut shell),
        unmarked,
        "Enter moves without shifting either label"
    );
    assert!(!enter_on(&mut shell, "Add as text"));
    shell.capture("loot-field-keys__01-marked__1200x1400");
    shell.press("escape");
    assert!(shell.encounter_editor_open(), "the first Escape stays");
    shell.expect_no_target(&item, "Escape closes the suggestions");
    shell.expect_focus(FIELD);
    shell.press("down");
    shell.expect_unclipped(&item);
    // The list of tables takes the place of the suggestions, and the first Escape closes it.
    shell.click("Roll on a table for the encounter");
    shell.click(FIELD);
    shell.press("escape");
    shell.expect_no_target("Find a roll table", "Escape closes the list of tables");
    assert!(shell.encounter_editor_open());
    shell.click(FIELD);
    shell.expect_unclipped(&item);
    shell.press("escape");
    shell.capture("loot-field-keys__02-closed__1200x1400");
    shell.type_text("g");
    let item = shell.target_starting(ITEM);
    shell.press("escape enter");
    shell.expect_no_target(&item, "the words are gone from the field");
    let now = loot(&mut shell);
    assert_eq!(now.last().map(String::as_str), Some("veilg"));
    assert_eq!(now.len(), before.len() + 1);
    shell.type_text("veil");
    shell.press("escape escape");
    assert!(!shell.encounter_editor_open(), "the second Escape leaves");
    open_encounter(&mut shell, crate::fixtures::RUN);
    shell.click("Roll on a table for the encounter");
    shell.expect_focus("Find a roll table");
    shell.type_text("gem");
    shell.expect_unclipped("Choose gems");
    shell.expect_no_target("Choose hoard", "only the gems key matches");
    assert!(
        shell
            .drawn_words()
            .iter()
            .any(|(words, _)| words == "Treasure · Treasure.md · gems · 1d4"),
        "the other Treasure table still has the same name outside the search"
    );
    shell.press("tab");
    shell.expect_focus("Clear table search");
    shell.press("enter");
    shell.expect_focus("Find a roll table");
    shell.expect_no_target("Clear table search", "the query is empty");
    let column = shell.expect_unclipped("Find a roll table");
    let row = shell.expect_unclipped("Choose gems");
    assert_eq!(row.left(), column.left(), "the row starts at its column");
    // A button is no text of the page, so read its label as it is drawn.
    let drawn = shell.drawn_words();
    for table in [
        "Treasure · Treasure.md · gems · 1d4",
        "Treasure · Hoard.md · hoard · 1d4",
    ] {
        let shown = drawn.iter().any(|(words, _)| words == table);
        assert!(shown, "{table}: {drawn:?}");
    }
    shell.capture("loot-field-keys__03-tables__1200x1400");
    shell.type_text("treASURE");
    shell.expect_unclipped("Choose gems");
    shell.expect_unclipped("Choose hoard");
    shell.press("enter");
    shell.expect_unclipped("Choose a different roll table");
    shell.expect_words("Treasure.md");
}

/// In a wide window a list of loot has the room of the stat block, which comes back with the
/// results. The heading says the word of the difficulty once.
#[test]
fn a_list_of_loot_takes_the_place_of_the_stat_block() {
    let mut shell = Shell::sized("loot-beside-creature", Seed::Loot, 1920.0, 1080.0);
    ready(&mut shell);
    reads_done(&mut shell);
    open_encounter(&mut shell, crate::fixtures::RUN);
    shell.type_in("Find a creature or party member", "wolf");
    let block = shell.target_starting("Stat block for ");
    shell.capture("loot-beside-creature__01-creature__1920x1080");
    for open in ["Roll on a table", "All items"] {
        shell.click(&format!("{open} for the encounter"));
        shell.expect_words(&format!("{open} for the encounter"));
        shell.expect_no_target(&block, "the creature has nothing to do with the loot");
        shell.capture(&format!(
            "loot-beside-creature__02-{}__1920x1080",
            open.replace(' ', "-")
        ));
        shell.click("Back to participants");
        shell.expect_unclipped(&block);
    }
    let heading = shell.expect_unclipped("Pinned difficulty");
    let texts = shell.texts().into_iter();
    let said = texts.filter(|(words, at)| words == "Low" && heading.contains(&at.center()));
    assert_eq!(said.count(), 1, "the scale does not repeat the word");
}

/// Results from an earlier version of the table are still waiting for review.
/// The current gems table always rerolls them to an ordinary reward.
#[test]
fn only_visible_roll_results_can_block_adding_loot() {
    use splat_encounters_ui::loot_editor::{NO_SEPARATOR, Roll};
    const NESTED: &str = "A result is empty or names another roll. Add it by hand.";
    let mut shell = Shell::sized("held-loot-results", Seed::Loot, 1920., 1080.);
    ready(&mut shell);
    reads_done(&mut shell);
    open_encounter(&mut shell, crate::fixtures::RUN);
    let held = |shell: &mut Shell, key: &str, last: &str| {
        let roll = Roll {
            table: "gems".into(),
            times: 2,
            results: vec![(1, "A topaz".into()), (2, last.into())],
            ..Roll::default()
        };
        shell.update_and_notify(|root| root.app.encounters.set_loot_roll(key, Some(roll)));
        shell.settle();
    };
    let before = loot(&mut shell);
    let encounter = shell.read_app(|app| app.encounters.open.title().unwrap().0.to_string());
    shell.click("Roll on a table for the encounter");
    held(&mut shell, &encounter, "Roll gems");
    shell.capture_step("held-loot-results__nested");
    shell.click("Add to loot");
    assert_eq!(loot(&mut shell), before);
    shell.expect_words(NESTED);
    shell.click("Decrease loot rolls");
    shell.expect_no_target("Reroll result 2", "only the first result is visible");
    shell.expect_words("A topaz");
    assert!(
        !shell.shows_text(NESTED),
        "the hidden roll no longer blocks Add"
    );
    shell.click("Increase loot rolls");
    shell.expect_words(NESTED);
    shell.replace_in("loot rolls", "0");
    shell.expect_words("Enter 1 to 20.");
    shell.expect_words(NESTED);
    shell.press("escape");
    shell.expect_unclipped("Reroll result 2");
    shell.click("Reroll result 1");
    shell.expect_words(NESTED);
    shell.click("Reroll result 2");
    shell.expect_unclipped("Reroll result 2");
    assert!(
        !shell.shows_text(NESTED),
        "the reroll corrected the second result"
    );
    shell.click("Add to loot");
    let now = loot(&mut shell);
    assert_eq!(now.len(), before.len() + 2);
    assert!(
        now[before.len()..]
            .iter()
            .all(|line| line.ends_with(" gp)"))
    );
    shell.click("Undo add loot");
    assert_eq!(loot(&mut shell), before);

    shell.click("Back to participants");
    let key = shell.roster_lines().pop().unwrap().key;
    shell.click(&format!("id:roster-edit:{key}"));
    shell.click_starting("More changes");
    shell.click(&format!("id:loot-generate:{key}"));
    let carried = shell.read_app(|app| app.encounters.loot(&key));
    held(&mut shell, &key, "A ring; a pearl");
    shell.scroll_into_view("Add to loot");
    shell.capture_step("held-loot-results__separator");
    shell.click("Add to loot");
    shell.expect_words(NO_SEPARATOR);
    assert_eq!(shell.read_app(|app| app.encounters.loot(&key)), carried);
    shell.click("Reroll all");
    shell.scroll_into_view("Add to loot");
    assert!(
        !shell.shows_text(NO_SEPARATOR),
        "both results now fit the roster cell"
    );
    shell.click("Add to loot");
    assert_eq!(
        shell.read_app(|app| app.encounters.loot(&key)).len(),
        carried.len() + 2
    );
    assert_eq!(loot(&mut shell), before);
}

fn one_lantern_source(shell: &mut Shell) {
    shell.expect_unclipped("Add Veilglass Lantern to loot");
    let items = shell.expect_unclipped("Loot items");
    let source = shell
        .texts()
        .into_iter()
        .filter(|(words, at)| words.contains("Ashen Marches") && items.contains(&at.center()))
        .count();
    assert_eq!(source, 1, "the lantern has one source");
}

/// The encounter's loot: words, items and rolls, each with Undo, and unfinished text that stays.
#[test]
fn the_encounters_loot_list() {
    use splat_encounters_ui::loot_editor;
    // The loot ends the roster's column: a tall window shows it and its suggestions whole.
    let mut shell = Shell::sized("run-loot", Seed::Loot, 1200.0, 1400.0);
    ready(&mut shell);
    reads_done(&mut shell);
    open_encounter(&mut shell, crate::fixtures::RUN);
    let before = loot(&mut shell);
    shell.type_in("Add loot to the encounter", "A bell");
    shell.press("tab");
    shell.expect_focus("Clear item");
    shell.press("enter");
    assert_eq!(loot(&mut shell), before, "Clear adds no loot");
    shell.expect_focus("Add loot to the encounter");
    // Enter empties the field, and that is no edit after the act.
    shell.type_in("Add loot to the encounter", "Veilglass");
    shell.press("enter");
    assert_eq!(loot(&mut shell).len(), before.len() + 1);
    shell.press("ctrl-z");
    assert_eq!(loot(&mut shell), before, "Ctrl+Z takes the loot");
    // The letters of the next reward end no step: Ctrl+Z goes back through each act.
    let rows = shell.roster_names();
    let key = shell.roster_lines().pop().unwrap().key;
    shell.click_through(&[&format!("id:roster-menu:{key}-button"), "Duplicate"]);
    let copied = shell.roster_names();
    for reward in ["A bell", "A key"] {
        shell.type_in("Add loot to the encounter", reward);
        shell.press("enter");
    }
    assert_eq!(loot(&mut shell).len(), before.len() + 2);
    shell.press("ctrl-z ctrl-z");
    assert_eq!(
        (loot(&mut shell), shell.roster_names()),
        (before.clone(), copied)
    );
    shell.press("ctrl-z");
    assert_eq!(shell.roster_names(), rows, "Ctrl+Z takes the copy too");
    // A letter that waits goes first, and one press too many in the field takes no reward. An
    // amount that waits is no step.
    for amount in [false, true] {
        shell.type_in("Add loot to the encounter", "A bell");
        shell.press("enter");
        shell.type_in("Add loot to the encounter", "x");
        if amount {
            shell.click("Increase loot quantity");
        } else {
            shell.press("ctrl-z ctrl-z");
            assert_eq!(loot(&mut shell).len(), before.len() + 1);
            shell.press("tab");
        }
        shell.press("ctrl-z");
        assert_eq!(loot(&mut shell), before, "amount: {amount}");
    }
    shell.click_through(&["Decrease loot quantity", "Add loot to the encounter"]);
    shell.press("ctrl-a backspace");
    shell.click_through(&["All items for the encounter", "Increase loot quantity"]);
    shell.type_in("Add loot to the encounter", "Veilglass");
    shell.capture_step("run-loot__lantern");
    one_lantern_source(&mut shell);
    let mark = shell.expect_unclipped("Keyboard row");
    let title = shell.expect_unclipped("Open Veilglass Lantern in Lookup");
    let (_, detail) = shell
        .unique_text(|words, at| words.contains("Ashen Marches") && mark.contains(&at.center()))
        .expect("the item source in the row that Enter adds");
    for line in [title, detail] {
        assert!(
            mark.contains(&line.center())
                && line.left() > mark.left() + crate::gui::theme::MARK_WIDTH,
            "the keyboard bar covers the start of {line:?} in {mark:?}"
        );
    }
    shell.press("enter");
    let link = loot(&mut shell).last().unwrap().clone();
    assert!(loot_editor::single_target(&link).is_some());
    assert_eq!(loot_editor::Reward::parse(&link).count, 2);
    // The letters typed in a closed menu do not go on in the next one: E is Edit, not Remove.
    let (line, added) = (loot(&mut shell).len(), loot(&mut shell));
    let menu = format!("More actions for the encounter loot line {line}");
    shell.click(&menu);
    shell.press("r escape enter e enter");
    assert_eq!(loot(&mut shell), added);
    shell.expect_focus(&format!("the encounter loot line {line}"));
    shell.press("escape");
    shell.expect_focus(&menu);
    shell.click("Undo add loot");
    // Remove the first of two linked items, then edit the one that took its place.
    shell.click("Increase loot quantity");
    shell.type_in("Add loot to the encounter", "Veilglass");
    shell.press("enter");
    shell.type_in("Add loot to the encounter", "Veilglass");
    shell.press("enter");
    let two = loot(&mut shell);
    assert_eq!(two.len(), line + 1);
    assert_ne!(two[line - 1], two[line]);
    shell.click(&menu);
    shell.press("r enter");
    let mut remaining = two.clone();
    remaining.remove(line - 1);
    assert_eq!(loot(&mut shell), remaining);
    shell.expect_focus(&menu);
    shell.press("enter e enter");
    shell.expect_focus(&format!("the encounter loot line {line}"));
    shell.press("escape");
    shell.expect_focus(&menu);
    shell.press("ctrl-z ctrl-z ctrl-z");
    assert_eq!(loot(&mut shell), before);
    for replacement in ["", "A brass key"] {
        shell.type_in("Add loot to the encounter", "Veilglass");
        shell.press("enter");
        shell.click(&menu);
        shell.press("e enter ctrl-a backspace");
        shell.type_text(replacement);
        shell.press("escape");
        shell.expect_focus("All items for the encounter");
        if !replacement.is_empty() {
            assert_eq!(loot(&mut shell).last().unwrap(), replacement);
            shell.click(&format!("Remove the encounter loot line {line}"));
        }
        assert_eq!(loot(&mut shell), before);
    }
    let words = "a key wrapped in blue thread";
    let field = "Add loot to the encounter";
    // Adding a link leaves All items open for the next choice.
    shell.expect_unclipped("Back to participants");
    let place = shell.expect_unclipped(field);
    shell.type_in(field, words);
    assert_eq!(
        shell.expect_unclipped(field),
        place,
        "typing loot moves no field"
    );
    shell.expect_words(crate::design::SaveWord::Unsaved.words());
    shell.expect_focus(field);
    shell.press("escape");
    shell.expect_no_target("Back to participants", "Escape closes All items");
    shell.expect_unclipped("Clear item");
    shell = shell.reopen("run-loot");
    ready(&mut shell);
    reads_done(&mut shell);
    // Escape leaves the description intact. Recovery does not submit it.
    assert_eq!(loot(&mut shell), before);
    shell.click(field);
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard(words, "Escape and a restart keep the exact reward");
    shell.click("Add as text");
    assert_eq!(loot(&mut shell).last().map(String::as_str), Some(words));
    shell.press("ctrl-z");
    assert_eq!(loot(&mut shell), before, "clearing the field keeps Undo");
    shell.click("Roll on a table for the encounter");
    shell.type_in("Find a roll table", "gem");
    shell.press("enter");
    shell.click("Increase loot rolls");
    shell.click("Roll now");
    shell.click("Reroll result 1");
    shell.click("Reroll result 1");
    shell.capture("run-loot__07-preview__1200x1400");
    let results = |shell: &mut Shell| {
        [1, 2].map(|at| {
            let row = shell.expect_unclipped(&format!("Reroll result {at}"));
            shell
                .unique_text(|words, bounds| {
                    words.ends_with(" gp)")
                        && (row.top()..row.bottom()).contains(&bounds.center().y)
                })
                .expect("gem on the preview row")
                .0
        })
    };
    let preview = results(&mut shell);
    assert_eq!(
        preview,
        ["A smoky quartz (50 gp)", "A smoky quartz (50 gp)"]
    );
    assert_eq!(loot(&mut shell), before, "a preview adds no line");
    // The results hold nothing, and stay with their encounter.
    assert!(shell.read_app(|app| !app.encounters.unsaved()));
    shell.replace_in("Encounter name", "Bridge Fight");
    shell.click("Save encounter");
    assert!(shell.read_app(|app| !app.encounters.unsaved()));
    shell.show_page(crate::Page::Timeline);
    shell.show_page(crate::Page::Encounters);
    assert_eq!(results(&mut shell), preview);
    shell = shell.reopen("run-loot");
    ready(&mut shell);
    reads_done(&mut shell);
    assert_eq!(results(&mut shell), preview);
    shell.click("id:encounter-back");
    ready(&mut shell);
    open_encounter(&mut shell, "Shrine of Cinders");
    shell.expect_no_target("Roll now", "the picker belongs to Bridge Ambush");
    shell.click("id:encounter-back");
    shell = shell.reopen("run-loot");
    ready(&mut shell);
    reads_done(&mut shell);
    open_encounter(&mut shell, crate::fixtures::RUN);
    assert_eq!(results(&mut shell), preview);
    // The ring of Cancel is whole, also in a narrow editor.
    shell.resize(960., 640.);
    shell.press("ctrl-k");
    shell.click("Choose a different roll table");
    shell.expect_focus("Find a roll table");
    shell.press("shift-tab");
    shell.expect_focus("Cancel");
    shell.capture("run-loot__08-cancel__960x640");
    shell.expect_unclipped("Cancel");
    shell.press("enter");
    shell.click("Close Lookup");
    shell.resize(1200., 1400.);
    shell.click("Add to loot");
    let found = loot(&mut shell);
    assert_eq!(found.len(), before.len() + 2,);
    shell.click("Undo add loot");
    assert_eq!(loot(&mut shell), before);
    shell.click("Save rolls for play");
    assert_eq!(loot(&mut shell).last().unwrap(), "Roll 2× gems");
    shell.click_through(&["Undo add loot", "Back to participants"]);
    shell.type_in("Add loot to the encounter", "120 gp in a locked coffer");
    shell.press("enter");
    let added = loot(&mut shell);
    assert_eq!(added.len(), before.len() + 1, "Enter adds a line");
    assert_eq!(added.last().unwrap(), "120 gp in a locked coffer");
    shell.type_text("roll");
    let gems = "Add gems to loot".to_owned();
    shell.capture("run-loot__04-loot-table-suggestion__1200x1400");
    shell.click(&gems);
    let rolled = loot(&mut shell);
    assert_eq!(rolled.last().unwrap(), "Roll gems");
    shell.click("Remove the encounter loot line 1");
    assert_eq!(loot(&mut shell).len(), rolled.len() - 1,);
    shell.click("Undo remove loot");
    assert_eq!(loot(&mut shell), rolled, "Undo puts it back");
    // The lines move under the keyboard: the next letters go into the line that had it.
    for words in ["A silver bell", "A silver horn"] {
        shell.type_in("Add loot to the encounter", words);
        shell.press("enter");
    }
    let four = loot(&mut shell);
    shell.click("Remove the encounter loot line 1");
    // The horn. After the Undo the bell is line 3.
    shell.click("the encounter loot line 3");
    shell.expect_focus("the encounter loot line 3");
    shell.click("Undo remove loot");
    shell.type_text("x");
    let mut typed = four.clone();
    typed[3].push('x');
    assert_eq!(loot(&mut shell), typed, "no other line takes the letter");
    shell.press("backspace");
    assert_eq!(loot(&mut shell), four);
    // An empty line goes when the DM leaves it. The next click keeps the keyboard, above and below.
    for (empty, next, then) in [(4, 3, 3), (3, 4, 3)] {
        shell.click(&format!("the encounter loot line {empty}"));
        shell.press("ctrl-a backspace");
        shell.click(&format!("the encounter loot line {next}"));
        assert_eq!(loot(&mut shell).len(), four.len() - 1);
        shell.expect_focus(&format!("the encounter loot line {then}"));
        shell.click("Undo remove loot");
        assert_eq!(loot(&mut shell), four);
    }
    shell.click("Remove the encounter loot line 4");
    shell.click("Remove the encounter loot line 3");
    assert_eq!(loot(&mut shell), rolled);
    // Typing 25 sends two separate changes. Neither blur nor Save accepts its prefix.
    let rolls = format!("Rolls on gems, the encounter loot line {}", rolled.len());
    let last = rolled.len() - 1;
    let items = format!("Quantity for the encounter loot line {last}");
    shell.replace_in(&rolls, "2");
    shell.type_text("5");
    shell.press("tab");
    shell.replace_in(&items, "0");
    shell.press("tab");
    assert_eq!(loot(&mut shell), rolled);
    assert!(shown(&mut shell, "Enter 1 to 20."));
    assert!(shown(&mut shell, "Enter 1 to 999,999."));
    shell.click("Save encounter");
    let saved =
        std::fs::read_to_string(shell.note(&format!("Encounters/{}.md", crate::fixtures::RUN)))
            .unwrap();
    assert!(saved.contains("Roll gems") && !saved.contains("Roll 2× gems"));
    shell.click(&rolls);
    shell.press("ctrl-a ctrl-c");
    assert_eq!(shell.clipboard_text().as_deref(), Some("25"));
    shell.click(&format!("Remove the encounter loot line {last}"));
    shell.click(&format!("Rolls on gems, the encounter loot line {last}"));
    shell.press("ctrl-a ctrl-c");
    assert_eq!(shell.clipboard_text().as_deref(), Some("25"));
    shell.click("Undo remove loot");
    shell.replace_in(&rolls, "20");
    shell.press("tab");
    assert_eq!(loot(&mut shell).last().unwrap(), "Roll 20× gems");
    shell.replace_in(&rolls, "1");
    shell.press("tab");
    assert_eq!(loot(&mut shell), rolled);
    shell.click_starting("Roll gems now for the encounter loot line");
    let gem = shell
        .visible_words()
        .find(|words| words.ends_with(" gp)"))
        .expect("the rolled gem above the table");
    // A second press does not roll the waiting result away.
    shell.click_starting("Roll gems now for the encounter loot line");
    shell.expect_words(&gem);
    shell.click("Replace roll");
    assert_eq!(loot(&mut shell).last(), Some(&gem));
    shell.click("Undo change loot");
    assert_eq!(loot(&mut shell), rolled);
    shell.click("Back to participants");
    // The second of two equal rolls is the one that its results replace.
    shell.type_in("Add loot to the encounter", "roll");
    shell.click(&gems);
    let at = rolled.len() + 1;
    shell.click_starting(&format!("Roll gems now for the encounter loot line {at}"));
    shell.click("Replace roll");
    let replaced = loot(&mut shell);
    assert_eq!(replaced[..rolled.len()], rolled);
    assert_ne!(replaced[rolled.len()], "Roll gems");
    shell.click("Undo change loot");
    let pair = loot(&mut shell);
    shell.click_starting(&format!("Roll gems now for the encounter loot line {at}"));
    shell.click(&format!("Remove the encounter loot line {at}"));
    let changed = "The loot changed. Review the roll as new loot.";
    shell.expect_words(changed);
    shell.expect_no_target("Replace roll", "the chosen roll is gone");
    shell.expect_no_target("Update roll", "saving would also need the original roll");
    shell.expect_unclipped("Add to loot");
    shell.capture_step("run-loot__removed-target");
    shell.click("Undo remove loot");
    assert_eq!(loot(&mut shell), pair);
    assert!(!shown(&mut shell, changed));
    shell.expect_unclipped("Replace roll");
    shell.expect_unclipped("Update roll");
    shell.press("ctrl-shift-z");
    assert_eq!(
        loot(&mut shell),
        rolled,
        "the other equal roll stays for play"
    );
    shell.expect_words(changed);
    shell.click("Add to loot");
    assert_ne!(loot(&mut shell)[at - 1], "Roll gems");
    shell.press("ctrl-z ctrl-z");
    assert_eq!(loot(&mut shell), pair);
    // Move the second roll up by one. Both the surviving lines now have the same words.
    shell.click_starting(&format!("Roll gems now for the encounter loot line {at}"));
    shell.click("Remove the encounter loot line 1");
    shell.click("Replace roll");
    assert_eq!(loot(&mut shell)[0], "Roll gems");
    assert_ne!(loot(&mut shell)[1], "Roll gems");
    shell.press("ctrl-z ctrl-z");
    assert_eq!(loot(&mut shell), pair);
    shell.click("Back to participants");
    // A second click at the same place cannot remove the identical roll that moved up.
    let point = shell
        .expect_unclipped("Remove the encounter loot line 2")
        .center();
    shell.click_at_count(point, 1);
    shell.click_at_count(point, 2);
    assert_eq!(loot(&mut shell), rolled);
    shell.press("ctrl-z");
    assert_eq!(loot(&mut shell), pair);
    shell.click(&format!("Remove the encounter loot line {at}"));
    assert_eq!(loot(&mut shell), rolled);
    shell.click("Remove the encounter loot line 1");
    assert_eq!(loot(&mut shell), ["Roll gems"]);
    shell.replace_in("Add loot to the encounter", "2× silk scarves");
    shell.press("enter");
    let at = loot(&mut shell).len();
    let quantity = format!("Quantity for the encounter loot line {at}");
    shell.type_in("Add loot to the encounter", "5× silk scarves");
    shell.press("enter");
    let scarves = loot(&mut shell);
    let second = format!("Quantity for the encounter loot line {}", at + 1);
    for (bad, removed, expected, original) in
        [(&quantity, at, "5", "2"), (&second, at + 1, "2", "5")]
    {
        shell.replace_in(bad, "0");
        shell.press("tab");
        shell.click(&format!("Remove the encounter loot line {removed}"));
        shell.click(&quantity);
        shell.press("ctrl-a ctrl-c");
        shell.expect_clipboard(expected, "the other line keeps its quantity");
        shell.click("Undo remove loot");
        assert_eq!(loot(&mut shell), scarves);
        shell.replace_in(bad, original);
        shell.press("tab");
    }
    shell.replace_in(&second, "0");
    shell.press("tab");
    shell.click(&format!("Remove the encounter loot line {at}"));
    shell.click(&quantity);
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard("0", "the rejected count follows its own line");
    shell.click("Undo remove loot");
    shell.click(&second);
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard("0", "Undo keeps the rejection on the second line");
    shell.click(&format!("Remove the encounter loot line {}", at + 1));
    shell.type_in("Add loot to the encounter", "a painted token");
    shell.replace_in("loot quantity", "5");
    shell.press("enter ctrl-a backspace");
    shell.expect_words("Enter a whole number.");
    shell.click("Back to encounters");
    open_encounter(&mut shell, crate::fixtures::RUN);
    shell.click("loot quantity");
    shell.expect_words("Enter a whole number.");
    shell.press("escape");
    shell.click("Add as text");
    assert_eq!(loot(&mut shell).last().unwrap(), "5× a painted token");
    shell.type_in("Add loot to the encounter", "a painted token");
    shell.replace_in("loot quantity", "4");
    shell.press("enter");
    shell.click("Undo add loot");
    shell.click("loot quantity");
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard("4", "Undo leaves the next pending quantity alone");
    shell.replace_in(&quantity, "many");
    shell.replace_in("loot quantity", "several");
    shell = shell.reopen("run-loot");
    ready(&mut shell);
    assert_eq!(loot(&mut shell).last().unwrap(), "2× silk scarves");
    shell.click("loot quantity");
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard("several", "a rejected quantity is part of the draft");
    let kept = loot(&mut shell);
    shell.replace_in("loot quantity", "0");
    shell.click("Add as text");
    shell.click("Add loot to the encounter");
    shell.press("enter");
    assert_eq!(loot(&mut shell), kept, "the stepper refuses 0");
    shell.replace_in("loot quantity", "1");
    shell.click("Add loot to the encounter");
    shell.press("enter");
    assert_eq!(loot(&mut shell).last().unwrap(), "a painted token");
    // The line that the roll replaces is gone: the roll is new loot.
    shell.click_starting("Roll gems now for the encounter loot line 1");
    shell.click("Remove the encounter loot line 1");
    let left = loot(&mut shell);
    assert!(shown(&mut shell, changed));
    shell = shell.reopen("run-loot");
    ready(&mut shell);
    reads_done(&mut shell);
    shell.expect_words(changed);
    shell.expect_no_target("Replace roll", "the draft still has no replacement target");
    assert_eq!(loot(&mut shell), left);
    shell.click("Add to loot");
    assert_eq!(loot(&mut shell).len(), left.len() + 1);
    shell.click("Back to participants");
    let line = format!("the encounter loot line {}", left.len() + 1);
    for picker in [
        "All items for the encounter",
        "Roll on a table for the encounter",
    ] {
        shell.click(picker);
        shell.press("enter");
        shell.expect_no_target("Back to participants", "Enter toggles the picker");
        shell.press("enter");
        shell.expect_unclipped("Back to participants");
        shell.press("escape");
        shell.expect_no_target("Back to participants", "Escape leaves only the picker");
        shell.expect_unclipped(picker);
    }
    shell.replace_in(&line, "A topaz");
    shell.press("ctrl-s");
    let path = shell.note(&format!("Encounters/{}.md", crate::fixtures::RUN));
    let saved = std::fs::read_to_string(&path).unwrap();
    let outside = saved.replace("A topaz", "A pearl");
    splat_campaign::file_batch::outside::write(&path, outside.as_bytes()).unwrap();
    shell.update_and_notify(|root| root.app.encounters.reload());
    shell.settle();
    shell.press("end");
    shell.type_text(" ring");
    shell.press("ctrl-s");
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("A pearl ring"),
        "the focused loot line continues from the refreshed words"
    );

    shell.click(&line);
    shell.press("ctrl-a backspace tab");
    assert_eq!(loot(&mut shell), left);
    shell.click("Undo remove loot");
    shell.click(&line);
    shell.press("ctrl-a ctrl-c");
    assert_eq!(
        shell.clipboard_text().as_deref(),
        Some("A pearl ring"),
        "Undo must restore the description, not the deletion"
    );
    assert!(
        !shell.encounter_dirty(),
        "no empty description left to correct"
    );
    // After removal, another Enter acts at the same place.
    let three = loot(&mut shell);
    assert_eq!(three.len(), 3);
    let remove = "Remove the encounter loot line 2";
    shell.click("the encounter loot line 1");
    shell.tab_into(remove, 10);
    shell.press("enter");
    assert_eq!(loot(&mut shell), [three[0].clone(), three[2].clone()]);
    shell.expect_focus(remove);
    shell.press("enter");
    assert_eq!(loot(&mut shell), three[..1]);
    shell.press("ctrl-z ctrl-z");
    assert_eq!(loot(&mut shell), three);

    // Keep the editor mounted. Only the last reward changes in the file.
    let kept = "Quantity for the encounter loot line 2";
    let replaced = "Quantity for the encounter loot line 3";
    for count in [kept, replaced] {
        shell.replace_in(count, "0");
        shell.press("tab");
    }
    shell.click(replaced);
    shell.press("ctrl-a ctrl-c tab");
    shell.expect_clipboard("0", "the pearl has a rejected quantity before refresh");
    let saved = std::fs::read_to_string(&path).unwrap();
    let outside = saved.replace("A pearl ring", "5× silk scarves");
    assert_ne!(outside, saved);
    splat_campaign::file_batch::outside::write(&path, outside.as_bytes()).unwrap();
    shell.update_and_notify(|root| root.app.encounters.reload());
    shell.settle();
    let mut refreshed = three.clone();
    refreshed[2] = "5× silk scarves".into();
    assert_eq!(loot(&mut shell), refreshed);
    shell.click(replaced);
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard("5", "the scarves did not inherit the pearl’s rejection");
    shell.click(kept);
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard("0", "the unchanged line keeps its rejection");
    shell.press("escape");

    let reward = "An amber key with a tiny map of the old tunnels";
    shell.type_in(field, reward);
    shell.click("Add as text");
    assert_eq!(loot(&mut shell).last().unwrap(), reward);
    shell.press("ctrl-z");
    assert_eq!(loot(&mut shell), refreshed);
    assert!(!shell.encounter_dirty());
    shell.click("All items for the encounter");
    shell.expect_unclipped("Back to participants");
    let prose = std::fs::read_to_string(&path)
        .unwrap()
        .replace("## Loot", "## Loot\n\nIn the chest:");
    splat_campaign::file_batch::outside::write(&path, prose.as_bytes()).unwrap();
    shell.update_and_notify(|root| root.app.encounters.reload());
    shell.settle();
    assert!(
        !shell.has_target("Back to participants") && !shell.has_target("Add as text"),
        "the item picker closes when the notes take Loot"
    );
    shell.press("ctrl-shift-z");
    shell.expect_contains("The loot changed.");
    shell.expect_contains("Copy the text from Recent actions.");
    shell.show_page(Page::Timeline);
    shell.settle();
    assert!(
        shell.has_target("Recent actions"),
        "the refused loot must be available to copy on another page"
    );
    shell.click("Recent actions");
    let copy = shell.target_starting("Copy text · Redo failed · ");
    shell.expect_unclipped(&copy);
    shell.capture_step("run-loot__refused-redo");
    shell.click(&copy);
    shell.expect_clipboard(reward, "Undo removed this reward alone");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), prose);
    shell.show_page(Page::Encounters);
    // A press from the old picker can still arrive after the read.
    let key = shell.read_app(|app| app.encounters.open.title().unwrap().0.to_string());
    shell.update(|root, window, cx| {
        let list = super::loot::List::new(root, &key, "the encounter", window);
        root.app
            .encounters
            .type_in(&key, "loot", Some("A gold key".into()));
        super::loot::submit(root, &list, None);
        cx.notify();
    });
    let kept = shell.read_app(|app| app.encounters.typed(&key, "loot") == Some("A gold key"));
    assert!(
        kept && loot(&mut shell).is_empty()
            && shell.shows_text("Loot contains more than a list. Edit it in Read-aloud and notes."),
        "a late Add keeps the typed words and explains the refusal"
    );
}

#[test]
fn loot_names_the_row_of_each_creature_with_the_same_name() {
    let mut shell = Shell::sized("loot-owners", Seed::Loot, 1200., 1400.);
    ready(&mut shell);
    reads_done(&mut shell);
    open_encounter(&mut shell, crate::fixtures::RUN);
    let wolves: Vec<_> = shell
        .roster_lines()
        .into_iter()
        .enumerate()
        .filter(|(_, row)| row.name == "Cinder Wolf")
        .map(|(at, row)| (format!("Cinder Wolf (row {})", at + 1), row.key))
        .collect();
    assert_eq!(wolves.len(), 2);
    for (owner, key) in &wolves {
        let edit = format!("Edit {owner}");
        shell.expect_target(&edit, "Edit tells the two wolves apart");
        shell.click(&edit);
        shell.click_starting("More changes");
        shell.expect_words(&format!("Loot for {owner}"));
        shell.click(&format!("All items for {owner}"));
        shell.expect_words(&format!("Items for {owner}"));
        shell.type_in(&format!("Add loot to {owner}"), "Veilglass");
        shell.click("Increase loot quantity");
        shell.replace_in("loot quantity", "");
        shell.expect_words("Enter a whole number.");
        shell.press("escape");
        shell.click(&format!("Add Veilglass Lantern to {owner}"));
        shell.expect_contains(&format!("Added “2× Veilglass Lantern” to {owner}."));
        let added = shell.read_app(|app| app.encounters.loot(key));
        assert_eq!(added.len(), 1);
        assert!(added[0].contains("Veilglass Lantern"));
        shell.click("Done with changes");
    }
    let held = |shell: &mut Shell| {
        shell.read_app(|app| [0, 1].map(|at| app.encounters.loot(&wolves[at].1)))
    };
    let both = held(&mut shell);
    shell.click("Undo add loot");
    assert_eq!(held(&mut shell), [both[0].clone(), Vec::new()]);
    shell.press("ctrl-shift-z");
    assert_eq!(held(&mut shell), both);
}

// The folder, the file and the words a narrow Library column must keep.
type LootFile = (&'static str, &'static str, &'static str);

fn loot_file_layouts(cases: &[(&str, &str, &[LootFile])]) {
    use crate::gui::harness::layouts;
    use crate::library::{Scope, Section};

    const FIELD: &str = "Add loot to the encounter";
    let check = |shell: &mut Shell, capture: &str, tail: &str, files: &[LootFile]| {
        let root = shell.campaign().path;
        let folders = !files[0].0.is_empty();
        let target = |(folder, file, _): LootFile| {
            let folder = if folders { folder } else { "Northern coast" };
            let file = if file.is_empty() { "Glimmer" } else { file };
            if tail.is_empty() {
                return format!("Items/{folder}/{file}");
            }
            format!("Items/{folder}/{tail}/{file}")
        };
        let hint = |(folder, file, _): LootFile| match (folder, file) {
            ("", _) => format!("{file}.md"),
            (_, "") if tail.is_empty() && !folder.contains('/') => format!("{folder}/"),
            (_, "") if tail.is_empty() => format!("…/{folder}/"),
            (_, "") => format!("…/{folder}/{tail}/"),
            _ => format!("…/{folder}/{tail}/{file}.md"),
        };
        let visible = |drawn: String, (folder, file, cue): LootFile, library: bool| {
            if tail.is_empty() {
                assert!(drawn.contains(cue), "{cue} missing in {drawn} for {folder}");
                return;
            }
            if folders {
                if let Some((first, _)) = folder.split_once('/') {
                    assert!(
                        drawn.contains(first),
                        "{first} missing in {drawn} for {folder}"
                    );
                }
                let expected =
                    if library || folder.ends_with(cue) || folder.contains(&format!(" {cue} ")) {
                        cue
                    } else {
                        folder
                    };
                assert!(
                    drawn.contains(expected),
                    "{expected} missing in {drawn} for {folder}"
                );
            }
            if !file.is_empty() {
                assert!(
                    drawn.contains(&format!("{file}.md")),
                    "{file}.md missing in {drawn}"
                );
            }
        };
        for &item in files {
            let path = format!("{}.md", target(item));
            std::fs::create_dir_all(root.join(&path).parent().unwrap()).unwrap();
            let fields = format!(
                "splat_id: {}\nsplat_kind: item\nsplat_name: Glimmer\nsplat_item: {{category: wondrous_item, rarity: rare}}\n",
                splat::character::stable_id(&path)
            );
            let body = if folders { item.0 } else { item.1 };
            let text = splat::content::formats::fixture(&path, &fields, body).unwrap();
            crate::test_support::write_note_fixture(&root, &path, None, &text).unwrap();
        }
        shell.reload_index(None);
        ready(shell);
        reads_done(shell);
        open_encounter(shell, crate::fixtures::RUN);
        shell.scroll_into_view("All items for the encounter");
        shell.click("All items for the encounter");
        shell.type_in(FIELD, "Glimmer");
        let panel = shell.expect_unclipped("Loot items");
        let title = |item| format!("Glimmer · Campaign · {}", hint(item));
        let link = |item| format!("[[{}|Glimmer]]", target(item));
        let buttons = |shell: &mut Shell, item, paths: &mut std::collections::HashSet<String>| {
            let label = title(item);
            let file = hint(item);
            let end = format!(" · {file}");
            let button = shell.expect_unclipped(&format!("Add {label} to loot"));
            let open = shell.expect_unclipped(&format!("Open {label} in Lookup"));
            let (whole, detail) = shell
                .unique_text(|words, at| {
                    (words.ends_with(&end) || folders && words.starts_with(&file))
                        && at.top() >= open.top()
                        && at.top() <= open.bottom() + px(4.)
                })
                .expect("the file beside the choice");
            assert!(detail.right() < button.left() && open.right() < button.left());
            let drawn = shell.drawn_in(detail);
            if shell.size().width >= px(1920.) {
                assert_eq!(drawn, whole, "the whole detail fits on a desktop");
            }
            if !folders {
                let kept = drawn.strip_prefix('…').unwrap_or(&drawn);
                let omitted = whole
                    .strip_suffix(kept)
                    .expect("the facts nearest the file");
                assert!(
                    omitted.is_empty() || omitted.ends_with(" · "),
                    "cut through a fact before the file: {drawn} in {whole}"
                );
            }
            if tail.is_empty() {
                let path = drawn
                    .split(" · ")
                    .find(|part| part.contains('/'))
                    .expect("visible path");
                assert!(paths.insert(path.to_owned()), "repeated {path} for {label}");
            }
            visible(drawn, item, false);
            button
        };
        shell.capture_layout(capture);
        let mut paths = std::collections::HashSet::new();
        let first = buttons(shell, files[0], &mut paths);
        let second = buttons(shell, files[1], &mut paths);
        assert!(first.bottom() <= second.top() && panel.contains(&second.center()));
        for &item in &files[2..] {
            buttons(shell, item, &mut paths);
        }
        if folders && shell.size().height == px(640.) {
            let path = hint(files[0]);
            let (words, detail) = shell.unique_text(|words, _| words.contains(&path)).unwrap();
            assert!(words.contains("Magic item · Rare · Campaign"));
            shell.hint_at(detail.center(), &words);
            let hints: Vec<_> = shell
                .texts()
                .into_iter()
                .filter(|(text, _)| *text == words)
                .collect();
            assert_eq!(hints.len(), 2, "the detail and its full hover hint");
            // The tip is drawn after the label.
            let tip = hints[1].1;
            for &item in files {
                let label = title(item);
                let open = shell.expect_unclipped(&format!("Open {label} in Lookup"));
                let add = shell.expect_unclipped(&format!("Add {label} to loot"));
                let file = hint(item);
                let (_, line) = shell
                    .unique_text(|words, at| {
                        at != tip
                            && (words.starts_with(&file)
                                || tail.is_empty() && words.ends_with(&format!(" · {file}")))
                    })
                    .expect("the detail under this title");
                let choice = open.union(&add).union(&line);
                assert!(
                    !tip.intersects(&choice),
                    "the file hint {tip:?} covers {label} at {choice:?}"
                );
            }
            shell.capture_step(&format!("{capture}__hint"));
        }
        if folders || shell.size().width == px(1200.) {
            let before = loot(shell);
            shell.screen_reader();
            for &name in files {
                shell.accessible("Button", &format!("Add {} to loot", title(name)));
                shell.accessible("Link", &format!("Open {} in Lookup", title(name)));
            }
            shell.tab_to_active_row(FIELD);
            shell.expect_accessible_focus(&title(files[0]));
            shell.press("down");
            shell.expect_accessible_focus(&title(files[1]));
            shell.press("up");
            shell.press("enter");
            assert_eq!(loot(shell).last(), Some(&link(files[0])));
            shell.expect_contains(&format!("Added “{}” to encounter loot.", title(files[0])));
            shell.press("ctrl-z");
            assert_eq!(loot(shell), before);
            shell.click(FIELD);
            shell.replace_in(FIELD, "Glimmer");
            shell.press("down enter");
            assert_eq!(loot(shell).last(), Some(&link(files[1])));
            if folders {
                shell.capture_layout(&format!("{capture}-added"));
                let link = shell.expect_unclipped(&format!("Open {} in Lookup", title(files[1])));
                assert!(
                    link.size.height <= first.size.height,
                    "one line for Glimmer"
                );
                let mut beside = link;
                beside.origin.x = link.right();
                beside.size.width = panel.left() - link.right();
                visible(shell.drawn_in(beside), files[1], false);
            }
            shell.click("Back to participants");
            let added = title(files[1]);
            shell.expect_unclipped(&format!("Open {added} in Lookup"));
            let line = before.len() + 1;
            shell.click(&format!("More actions for the encounter loot line {line}"));
            shell.click("Remove");
            shell.expect_contains(&format!("Removed {added} from encounter loot."));
            assert_eq!(loot(shell), before);
            if folders {
                shell.click("Dismiss this message");
            }
            shell.type_in(FIELD, "Glimmer");
            shell.scroll_into_view(&format!("Add {} to loot", title(*files.last().unwrap())));
            paths.clear();
            for &item in files {
                buttons(shell, item, &mut paths);
            }
            shell.capture_step(&format!("{capture}__quick"));
            let choice = if tail.is_empty() { files[2] } else { files[1] };
            shell.click(&format!("Add {} to loot", title(choice)));
            assert_eq!(loot(shell).last(), Some(&link(choice)));
            if folders {
                shell.click("Dismiss this message");
                shell.show_page(Page::Library);
                shell.update_and_notify(|root| {
                    root.app.library.choose_scope(Scope::Campaign);
                    root.app.library.choose_section(Section::Items);
                });
                shell.capture_layout(&format!("library-{capture}"));
                paths.clear();
                for &name in files {
                    let row = crate::gui::kit::probe::unique_name(|words| {
                        words.starts_with("Glimmer · ") && words.ends_with(&hint(name))
                    })
                    .expect("the Library row with the full folder");
                    let row = shell.expect_unclipped(&row);
                    let words = shell.drawn_in(row);
                    let facts = words.strip_prefix("Glimmer").expect("the item title");
                    assert!(!facts.trim_start().starts_with('·'), "{words}");
                    if tail.is_empty() {
                        let path = shell
                            .drawn_words()
                            .into_iter()
                            .find(|(text, at)| row.contains(&at.center()) && text.contains('/'))
                            .expect("visible Library path")
                            .0;
                        assert!(paths.insert(path.clone()), "repeated {path} for {name:?}");
                    }
                    visible(words, name, true);
                }
            }
        }
        panel.size
    };
    for &(capture, tail, files) in cases {
        let widths = layouts(capture, Seed::Loot, |shell| {
            check(shell, capture, tail, files)
        });
        assert!(widths.compact.width > widths.minimum.width);
        assert!(
            widths.desktop.height > widths.compact.height
                && widths.full_4k.height > widths.desktop.height
        );
    }
}

#[test]
fn same_named_loot_keeps_whole_facts_before_the_file() {
    loot_file_layouts(&[(
        "loot-files",
        "Salvage found during the third watch/Guardhouse",
        &[("", "Glimmer at night", ""), ("", "Glimmer", "")],
    )]);
}

#[test]
fn same_named_loot_keeps_its_file_in_the_choice_and_after_enter() {
    const TAIL: &str = "Salvage found during the third watch/Guardhouse";
    // Equal titles appear in the order of the stable ids above.
    loot_file_layouts(&[
        (
            "loot-coasts",
            TAIL,
            &[
                ("Northern coast", "", "Northern"),
                ("Southern coast", "", "Southern"),
            ],
        ),
        (
            "loot-both",
            TAIL,
            &[
                ("Southern coast", "G2", "Sou"),
                ("Southern coast", "G", "Sou"),
                ("Northern coast", "G", "Nor"),
                ("Northern coast", "G2", "Nor"),
            ],
        ),
        (
            "loot-long-folders",
            "Watch",
            &[
                (
                    "Treasures gathered from the shores of the distant Westport",
                    "",
                    "Westport",
                ),
                (
                    "Treasures gathered from the shores of the distant Eastport",
                    "",
                    "Eastport",
                ),
                ("Coast", "", "Coast"),
            ],
        ),
        // Watch occurs twice, so its parent must distinguish the two subfolders.
        // The parent also has its own Glimmer, selected with Enter before the child.
        (
            "loot-parent-and-child",
            "",
            &[
                ("Mountain/Watch", "", "Mou"),
                ("Treasures gathered from the shores of Westport", "", "Tre"),
                (
                    "Treasures gathered from the shores of Westport/Watch",
                    "",
                    "Watch",
                ),
            ],
        ),
    ]);
}

#[test]
fn same_named_loot_keeps_the_different_middle_folders_and_words() {
    // Both North and South have both adventures. Neither the first folder nor
    // the last word of the adventure identifies a choice on its own.
    loot_file_layouts(&[
        (
            "loot-four-coasts",
            "Watch",
            &[
                (
                    "North/Relics from the far reaches of the Eastern coast",
                    "",
                    "Eastern",
                ),
                (
                    "South/Relics from the far reaches of the Western coast",
                    "",
                    "Western",
                ),
                (
                    "South/Relics from the far reaches of the Eastern coast",
                    "",
                    "Eastern",
                ),
                (
                    "North/Relics from the far reaches of the Western coast",
                    "",
                    "Western",
                ),
            ],
        ),
        (
            "loot-coast-words",
            "Watch",
            &[
                (
                    "The long voyage along the distant Eastern coast",
                    "",
                    "Eastern",
                ),
                (
                    "The long voyage along the distant Western coast",
                    "",
                    "Western",
                ),
            ],
        ),
    ]);
}

/// The item browser: its quantity, its filter and its link are those of the saved line.
#[test]
fn browse_loot_sources() {
    fn restore_item(shell: &mut Shell, field: &str, name: &str, owner: &str, capture: &str) {
        shell.click("Filter loot by rarity");
        shell.click_starting("Uncommon (");
        shell.click("Increase loot quantity");
        let add = format!("Add {name} Lantern to {owner}");
        if owner == "loot" {
            shell.type_in(field, name);
        } else {
            let all = format!("All items for {owner}");
            shell.click(&all);
            shell.replace_in(field, &format!("{name} Lantern"));
            assert!(
                shell.has_target(&add),
                "quick suggestions include all rarities"
            );
            shell.click(&all);
        }
        shell.expect_no_target(&add, "the package gives the lantern no rarity");
        assert!(
            shell.has_target("Clear rarity"),
            "clear a filtered miss without opening a menu"
        );
        shell.scroll_into_view("Clear rarity");
        shell.expect_unclipped("label:Uncommon");
        shell.expect_unclipped("Clear rarity");
        shell.capture_step(capture);
        shell.click("Clear rarity");
        shell.expect_no_target("Clear rarity", "the filter is off");
        // The creature picker draws its rows inside the scrolling roster.
        // Bring the list back into view before looking for its first row.
        shell.scroll_into_view("Loot items");
        shell.expect_target(&add, "clearing rarity restores the matching item");
        shell.scroll_into_view(&add);
        shell.expect_unclipped(&add);
        assert_eq!(
            shell.whole_rows("loot-suggest-item:"),
            1,
            "the search still limits the results"
        );
    }

    let visible = crate::gui::harness::layout(
        "encounter-item-browser",
        Seed::Loot,
        |shell| {
            ready(shell);
            reads_done(shell);
            open_encounter(shell, crate::fixtures::RUN);
            let field = "Add loot to the encounter";
            shell.scroll_into_view("All items for the encounter");
            let place = shell.expect_unclipped(field);
            shell.expect_words("Encounter loot");
            shell.expect_flush("All items for the encounter", "All items…");
            shell.capture_layout("encounter-loot-field");
            crate::gui::kit::key_list::take_visits();
            shell.click("All items for the encounter");
            let ids = crate::gui::kit::key_list::take_visits();
            // A click paints several frames. Each visit belongs to a row
            // on screen, including the partial rows at the edges.
            let rows = shell.whole_rows("loot-suggest-item:");
            assert!(
                rows > 0 && (rows..=8 * (rows + 4)).contains(&ids),
                "{ids} keyboard visits for {rows} whole rows on opening the item picker"
            );
            assert_eq!(
                shell.expect_unclipped(field),
                place,
                "the loot field stays in the roster"
            );
        },
        |shell| {
            shell.expect_unclipped("Add loot to the encounter");
            let rows = shell.whole_rows("loot-suggest-item:");
            let width = shell.expect_unclipped("Loot items").size.width;
            nearby(
                shell,
                "Loot items",
                "Adamantine Armor",
                "Add Adamantine Armor to loot",
            );
            shell.click("Filter loot by rarity");
            shell.expect_words("Counts include all items.");
            shell.capture_layout("encounter-item-rarity");
            shell.press("escape");
            if shell.size().width == px(1200.) {
                let [item, second] = shell.read(|root| {
                    use splat_encounters_ui::loot_editor::{self, Mode, Search};
                    let catalogue = loot_editor::catalogue(&root.ctx).unwrap();
                    let all =
                        Search::default().find(&catalogue, Mode::Items, "", &Default::default());
                    [20, 1].map(|i| all.items.get(&catalogue, i).unwrap().clone())
                });
                let add = format!("Add {} to loot", item.name);
                shell.expect_no_target(&add, "distant items are not drawn");
                shell.click("Add loot to the encounter");
                for _ in 0..20 {
                    shell.press("down");
                }
                shell.expect_unclipped(&add);
                shell.press("enter");
                assert_eq!(loot(shell).last(), Some(&item.link));
                // Save refreshes the campaign while a different item has the mark.
                shell.click("Add loot to the encounter");
                shell.press("down");
                shell.click("Save encounter");
                reads_done(shell);
                shell.click("Add loot to the encounter");
                shell.press("enter");
                assert_eq!(loot(shell).last(), Some(&second.link));

                // A changed source invalidates the mark, even when its row still fits.
                shell.press("down");
                let path = shell.read_app(|app| {
                    app.campaigns.modules()[0]
                        .path
                        .join("Items/Veilglass Lantern.md")
                });
                let text = std::fs::read_to_string(&path).unwrap();
                let changed = text.replace("Veilglass Lantern", "Amber Lantern");
                splat_campaign::file_batch::outside::write(&path, changed.as_bytes()).unwrap();
                shell.reload_index(None);
                shell.expect_words("The items changed. Choose an item again.");
                let before = loot(shell);
                shell.click("Add loot to the encounter");
                shell.press("enter");
                assert_eq!(loot(shell), before);
                shell.press("down enter");
                assert_eq!(loot(shell).len(), before.len() + 1);
            }
            if shell.size().width == px(960.) {
                shell.click("Filter loot by rarity");
                shell.click_starting("Uncommon (");
                shell.capture_layout("encounter-item-filtered");
                let item = shell.read(|root| {
                    let catalogue = splat_encounters_ui::loot_editor::catalogue(&root.ctx).unwrap();
                    let mut filter = splat_content::content::creature_filter::Filter::default();
                    filter.toggle(
                        splat_content::content::creature_filter::Facet::Rarity,
                        "Uncommon",
                    );
                    catalogue
                        .sources
                        .items
                        .iter()
                        .filter(|item| filter.matches(&item.facts))
                        .min_by_key(|item| &item.lower)
                        .unwrap()
                        .clone()
                });
                shell.expect_unclipped(&format!("Add {} to loot", item.name));
                shell.click("Add loot to the encounter");
                shell.press("enter");
                assert_eq!(loot(shell).last(), Some(&item.link));
                shell.choose_menu("Filter loot by rarity", "Clear rarity");
            }
            shell.click("Back to participants");
            let actor = shell.roster_lines().pop().unwrap();
            let key = actor.key;
            shell.click(&format!("id:roster-count:{key}-more"));
            let owner = format!("{} (each of {})", actor.name, actor.count + 1);
            shell.click(&format!("id:roster-edit:{key}"));
            shell.click_starting("More changes");
            let field = format!("Add loot to {owner}");
            let items = format!("id:loot-items:{key}");
            shell.scroll_into_view(&items);
            shell.expect_unclipped(&field);
            shell.expect_words(&format!("Loot for {owner}"));
            shell.click(&items);
            shell.scroll_into_view("Loot items");
            shell.expect_words(&format!("Items for {owner}"));
            shell.capture_layout("creature-item-browser");
            if shell.size().width <= px(1200.) {
                // The second item's Add button must not stand beside a covered name.
                let add = shell.target_starting("Add Adamantine Armor to ");
                shell.expect_unclipped(&add);
                let (list, mask) = Query::from("Loot items").control();
                let items = list.intersect(&mask);
                let bar = shell.expect_unclipped("Window results");
                assert!(!bar.intersects(&items), "{bar:?} over loot items {items:?}");
            }
            let creature_rows = shell.whole_rows("loot-suggest-item:");
            assert!(creature_rows > 0, "items in a creature row");
            if shell.size().width == px(1200.) {
                let before = loot(shell);
                let held = shell.read_app(|app| app.encounters.loot(&key));
                // The outside edit above renamed the lantern.
                shell.type_in(&field, "Amber Lantern");
                shell.press("enter");
                shell.expect_contains(&format!("Added “Amber Lantern” to {owner}."));
                let now = shell.read_app(|app| app.encounters.loot(&key));
                assert_eq!(now.len(), held.len() + 1);
                assert!(now.last().unwrap().contains("Amber Lantern"));
                assert_eq!(loot(shell), before);
                shell.click("Undo add loot");
                assert_eq!(shell.read_app(|app| app.encounters.loot(&key)), held);
                assert_eq!(loot(shell), before);
            }
            shell.click(&format!("id:loot-generate:{key}"));
            shell.scroll_into_view("Choose gems");
            shell.expect_unclipped("Find a roll table");
            shell.expect_words(&format!("Roll on a table for {owner}"));
            let gems = shell.expect_unclipped("Choose gems");
            if shell.size().width <= px(1200.) {
                let bar = shell.expect_unclipped("Window results");
                assert!(
                    !bar.intersects(&gems),
                    "{bar:?} over the roll table {gems:?}"
                );
            }
            shell.capture_layout("creature-table-browser");
            shell.click(&items);
            let name = if shell.size().width == px(1200.) {
                "Amber"
            } else {
                "Veilglass"
            };
            let held = shell.read_app(|app| app.encounters.loot(&key));
            restore_item(shell, &field, name, &owner, "creature-item-miss");
            shell.click(&format!("Add {name} Lantern to {owner}"));
            let now = shell.read_app(|app| app.encounters.loot(&key));
            assert_eq!(now.len(), held.len() + 1);
            let expected = format!("2× {name} Lantern");
            assert_eq!(
                splat_encounters_ui::loot_editor::shown(now.last().unwrap()),
                Some(expected.as_str())
            );
            shell.click("Undo add loot");
            assert_eq!(shell.read_app(|app| app.encounters.loot(&key)), held);
            shell.press("ctrl-shift-z");
            assert_eq!(
                shell.read_app(|app| app.encounters.loot(&key)),
                now,
                "Redo restores the exact link and quantity"
            );
            shell.press("ctrl-z");
            assert_eq!(shell.read_app(|app| app.encounters.loot(&key)), held);
            (rows, width, creature_rows)
        },
    );
    assert!(visible.compact.1 < visible.desktop.1 && visible.desktop.1 <= visible.full_4k.1);
    assert!(
        visible.tall.2.min(visible.full_4k.2) >= 8
            && visible.tall.2 > visible.desktop.2
            && visible.full_4k.2 > visible.desktop.2,
        "a taller roster shows more items for the same creature: {visible:?}"
    );
    let visible = visible.map(|v| v.0);
    assert!(
        visible.minimum > 0
            && visible.narrow > visible.minimum
            && visible.desktop > visible.compact
            && visible.tall > visible.desktop
            && visible.full_4k >= visible.tall,
        "a taller browser shows more items: {visible:?}"
    );
    let linked = |shell: &mut Shell| {
        ready(shell);
        reads_done(shell);
        open_encounter(shell, crate::fixtures::RUN);
        shell.click("Roll on a table for the encounter");
        shell.click_through(&["Choose gems", "Roll now"]);
        shell.scroll_into_view("Add to loot");
        shell.capture_step("loot-sources__00-preview");
        let die = shell.expect_unclipped("Reroll result 1");
        let (_, gem) = shell
            .unique_text(|words, at| {
                words.ends_with(" gp)") && (die.top()..die.bottom()).contains(&at.center().y)
            })
            .expect("the gem beside its reroll button");
        let gap = gem.left() - die.right();
        assert!(
            gap >= px(0.) && gap <= crate::gui::theme::L,
            "keep the die {die:?} directly before its result {gem:?}"
        );
        shell.click_through(&["Clear roll", "All items for the encounter"]);
        restore_item(
            shell,
            "Add loot to the encounter",
            "Veilglass",
            "loot",
            "loot-sources__01-miss",
        );
        shell.capture_step("loot-sources__02-lantern");
        one_lantern_source(shell);
        shell.click("Add Veilglass Lantern to loot");
        let lines = loot(shell);
        let line = lines.last().expect("an item in the draft");
        assert_eq!(
            splat_encounters_ui::loot_editor::shown(line),
            Some("2× Veilglass Lantern"),
            "the quantity is part of the saved link"
        );
        shell.click("Save encounter");
        let note = shell.note(&format!("Encounters/{}.md", crate::fixtures::RUN));
        assert_eq!(
            splat_content::content::loot::items(&std::fs::read_to_string(&note).unwrap()),
            lines,
            "the saved encounter keeps the displayed item's quantity and target"
        );
        shell.click("Open Veilglass Lantern in Lookup");
        shell.capture_step("loot-sources__03-linked");
        assert!(!shell.has_text(|text| text.contains("The items changed")));
        assert_eq!(
            shell.lookup_entry_name().as_deref(),
            Some("Veilglass Lantern"),
        );
        let header = |shell: &mut Shell| {
            let saved = shell.expect_text(crate::design::SaveWord::Saved.words().into());
            let save = shell.expect_unclipped("Save encounter");
            let split = shell.expect_unclipped("Resize Lookup column").left();
            for button in ["Resume fight", "Start another fight"] {
                let fight = shell.expect_unclipped(button);
                assert!(
                    !saved.intersects(&fight) && !save.intersects(&fight) && fight.right() <= split,
                    "save state {saved:?} and Save {save:?} must clear {button} {fight:?} before Lookup at {split:?}"
                );
            }
            (
                shell.expect_unclipped("Encounter name").top(),
                shell.whole_rows("loot-suggest-item:"),
            )
        };
        let view = header(shell);
        if shell.size().height == px(1400.) {
            for w in [1080., 1140., 1160., 1220., 1260., 1440., 1540., 1600.] {
                shell.resize(w, 1400.);
                header(shell);
            }
            shell.resize(1200., 1400.);
        }
        shell.click("Close Lookup");
        shell.click("id:encounter-back");
        let text = std::fs::read_to_string(&note).unwrap();
        let edited = text.replace("## Loot", "A new clue.\n\n## Loot");
        assert_ne!(edited, text);
        std::fs::write(&note, edited).unwrap();
        reload(shell);
        open_encounter(shell, crate::fixtures::RUN);
        assert_eq!(loot(shell), lines);
        shell.expect_no_target(
            "Undo add loot",
            "the old addition belongs to the previous draft",
        );
        view
    };
    linked(&mut Shell::sized("loot-sources", Seed::Loot, 1200., 1400.));
    let views = crate::gui::harness::layouts("loot-sources", Seed::Loot, linked);
    let top = views.map(|view| view.0);
    let items = views.map(|view| view.1);
    assert!(
        top.compact < top.narrow && top.desktop < top.compact && top.full_4k < top.tall,
        "a wider header needs fewer lines above the name: {top:?}"
    );
    assert!(
        items.narrow > items.minimum && items.tall > items.desktop && items.full_4k >= items.tall,
        "a taller editor shows more items: {items:?}"
    );
}

fn expect_save_key(shell: &mut Shell, owner: &str) {
    let button = shell.expect_unclipped(owner);
    let hints: Vec<_> = shell
        .texts()
        .into_iter()
        .filter(|(text, _)| text == "Ctrl+S")
        .collect();
    assert!(
        matches!(hints.as_slice(), [(_, hint)] if button.contains(&hint.center())),
        "only {owner} should show Ctrl+S: {hints:?}"
    );
}

fn walk_md(folder: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(walk_md(&path));
        } else if path.extension().is_some_and(|ext| ext == "md") {
            found.push(path);
        }
    }
    found
}

/// The creature form: a copy, a made-up creature and its CR, kept as a draft until Save.
#[test]
fn a_creature_made_yours_is_edited_beside_the_roster() {
    // A handwritten roster can have two rows of one creature and no slot comments.
    let mut shell = Shell::new("encounter-copy-position", Seed::Campaign);
    std::fs::write(shell.note("Ember Cultist.md"), "Earlier scouting notes.").unwrap();
    ready(&mut shell);
    let path = shell.note("Encounters/Shrine of Cinders.md");
    let original = std::fs::read_to_string(&path).unwrap();
    let west = original
        .replace("%% splat slot=actor_cultist_1 %%", "West")
        .replace("%% splat slot=actor_cultist_2 %%", "East");
    assert!(west.contains("West") && west.contains("East"), "{west}");
    std::fs::write(&path, &west).unwrap();
    reload(&mut shell);
    open_encounter(&mut shell, "Shrine of Cinders");
    let rows = shell.roster_lines();
    let key = &rows[rows.len() - 2].key;
    shell.click_through(&[&format!("id:roster-menu:{key}-button"), "Make it yours"]);
    shell.type_text("77");
    shell.replace_in("Name", "Ember Cultist");
    shell.expect_contains("a link by name asks which one to open.");
    shell.replace_in("Name", "Ember Cultist copy");
    let rename = west.replace("Shrine of Cinders", "The shrine");
    splat_campaign::file_batch::outside::write(&path, rename.as_bytes()).unwrap();
    shell.update_and_notify(|root| root.app.encounters.reload());
    shell.settle();
    assert!(
        shown(&mut shell, "Copy goes here"),
        "a change to the name leaves the row alone"
    );
    let swap = west
        .replace("West", "Other")
        .replace("East", "West")
        .replace("Other", "East");
    splat_campaign::file_batch::outside::write(&path, swap.as_bytes()).unwrap();
    shell.update_and_notify(|root| root.app.encounters.reload());
    shell.settle();
    assert!(
        shell.has_target("Use a new row"),
        "a line number must not select the other cultist"
    );
    assert_eq!(shell.creature_form().unwrap().0.hp, "77");
    shell.click_through(&["Use a new row", "Save creature"]);
    let names = shell.roster_names().unwrap();
    assert_eq!(
        &names[names.len() - 3..],
        ["Ember Cultist", "Ember Cultist", "Ember Cultist copy"]
    );
    drop(shell);

    let mut shell = Shell::new("encounter-build", Seed::Campaign);
    ready(&mut shell);
    open_encounter(&mut shell, "Shrine of Cinders");
    let campaign = shell.campaign().path;
    let notes = walk_md(&campaign).len();
    let menu = "id:roster-menu:actor_cultist_2-button";
    shell.click(menu);
    shell.expect_unclipped("Make it yours");
    shell.click("Make it yours");
    assert!(shell.creature_open());
    assert_eq!(
        walk_md(&campaign).len(),
        notes,
        "a package creature opens as a draft of its copy: nothing is written before Save"
    );
    assert!(shell.bounds("Save creature").is_some());
    shell.capture("encounter-build__15-make-it-yours__1200x800");
    expect_save_key(&mut shell, "Save creature");
    shell.type_text("77");
    shell.replace_in("Name", "Ember Cultist");
    shell.expect_contains("links by name then open the copy");
    shell.replace_in("Name", "Captain Varra");
    shell.expect_contains("a link by name asks which one to open.");
    shell.replace_in("Name", "Ember Cultist copy");
    // The copy waits with its encounter. One more from a reader does not join the row of the copy.
    let creature = shell.roster_lines().pop().unwrap().creature.unwrap();
    let id = shell.read_app(|app| app.encounters.open.id().unwrap());
    let rows = roster_len(&mut shell);
    open_encounter(&mut shell, "Bridge Ambush");
    shell.update_and_notify(move |root| {
        let page = &mut root.app.encounters;
        page.add_to_encounter(Some(id), creature, 1).unwrap();
    });
    open_encounter(&mut shell, "Shrine of Cinders");
    assert_eq!(roster_len(&mut shell), rows + 1);
    shell.click("Undo add Ember Cultist");
    assert_eq!(roster_len(&mut shell), rows);
    shell = shell.reopen("encounter-build");
    ready(&mut shell);
    assert_eq!(
        walk_md(&campaign).len(),
        notes,
        "recovery did not create the copy"
    );
    assert_eq!(shell.creature_form().unwrap().0.hp, "77");
    assert!(shell.read_app(|app| app.encounters.creature_dirty()));
    // A duplicate has identical slot keys. Only the original owns this discard.
    let undo = "Undo discard of Ember Cultist copy";
    shell.click("Discard creature changes");
    shell.expect_unclipped(undo);
    shell.click("id:encounter-back");
    ready(&mut shell);
    shell.click_starting("id:menu:Encounters/Shrine of Cinders.md");
    shell.click("Duplicate");
    let duplicate = campaign.join("Encounters/Shrine of Cinders copy.md");
    let other = std::fs::read(&duplicate).unwrap();
    shell.expect_no_target(undo, "the duplicate has its own roster");
    shell.click("id:encounter-back");
    ready(&mut shell);
    open_encounter(&mut shell, "Shrine of Cinders");
    shell.click("1 older result");
    shell.click(undo);
    let notes = notes + 1;
    // Both rows hold the same source. The recovered copy follows the moved row.
    let target = |shell: &mut Shell| {
        let mut rows = shell.roster_lines().into_iter().enumerate();
        let marked = |line: &RowLine| line.facts.iter().any(|fact| fact.0 == "Copy goes here");
        rows.find(|(_, line)| marked(line))
            .expect("one marked copy destination")
    };
    let (was, _) = target(&mut shell);
    shell.click_through(&[menu, "Move up"]);
    let (now, moved) = target(&mut shell);
    assert_ne!(was, now);
    // The source changed after the copy was made: the DM decides before the old text is written.
    let source = crate::gui::pages::library::tests::package_folder(&mut shell)
        .join("Creatures/Ember Cultist.md");
    let later = std::fs::read_to_string(&source).unwrap() + "\nA later correction.\n";
    std::fs::write(&source, later).unwrap();
    shell.click("Save creature");
    assert!(shell.creature_open());
    let why = "Ember Cultist changed since you copied it.";
    assert!(shell.has_text(|words| words.starts_with(why)));
    std::fs::remove_file(&source).unwrap();
    shell.click("Save creature");
    let why = "Ember Cultist is gone since you copied it.";
    assert!(shell.creature_open() && shell.has_text(|words| words.starts_with(why)));
    shell.click("Save creature");
    assert!(!shell.creature_open(),);
    assert_eq!(walk_md(&campaign).len(), notes + 1, "Save writes the copy");
    assert_eq!(std::fs::read(duplicate).unwrap(), other);
    let names = shell.roster_names().unwrap();
    assert_eq!(names[now], format!("{} copy", moved.name));
    assert_eq!(names[was], moved.name, "the other row kept its creature");
    let before = roster_len(&mut shell);
    shell.click("New creature");
    assert!(shell.creature_open());
    shell.type_text("Ash Wight");
    for (field, words) in [
        ("Hit points", "27"),
        ("Armor class", "13"),
        ("Initiative bonus", "+3"),
    ] {
        shell.click(field);
        shell.type_text(words);
    }
    expect_save_key(&mut shell, "Save creature");
    shell.click("Save creature");
    let names = shell.roster_names().unwrap_or_default();
    assert_eq!(names.len(), before + 1, "{names:?}");
    assert_eq!(names.last().map(String::as_str), Some("Ash Wight"));
    let file = shell.read_app(|app| {
        let campaign = app.campaigns.active_campaign().unwrap();
        campaign.path.join("Creatures/Ash Wight.md")
    });
    let stat = |name: &str| {
        let words = std::fs::read_to_string(&file).expect("the made-up creature's note");
        let entry = splat_content::content::Entry::parse("Creatures/Ash Wight.md", &words)
            .expect("the made-up creature's note reads");
        let stat = entry.fields["splat_stats"][name]["value"].as_i64();
        let cr = entry.fields["splat_creature"]
            .get("cr_text")
            .and_then(|cr| cr.as_str().map(str::to_owned));
        (stat, cr)
    };
    for (name, value) in [("max_hp", 27), ("armor_class", 13), ("initiative", 3)] {
        assert_eq!(stat(name).0, Some(value), "its {name} is saved");
    }
    // An outside edit between the read and the press must survive Undo.
    let original_file = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("{original_file}\nOutside edit.\n")).unwrap();
    shell.click("Undo make creature Ash Wight");
    assert!(file.exists(), "a creature changed since it was made stays");
    let why = "Ash Wight.md changed on disk. No outside edit was replaced.";
    assert!(shell.has_text(|words| words.starts_with(why)));
    std::fs::write(&file, original_file).unwrap();
    shell.click("Set the CR of Ash Wight");
    assert!(shell.creature_open());
    shell.type_text("1/2");
    expect_save_key(&mut shell, "Save creature");
    let encounter =
        shell.read_app(|app| campaign.join(&app.encounters.open.draft.as_ref().unwrap().path));
    let original = std::fs::read(&encounter).unwrap();
    assert!(shell.encounter_dirty());
    shell.press("ctrl-s");
    assert!(shell.encounter_dirty(), "Ctrl+S saved only the creature");
    assert_eq!(std::fs::read(encounter).unwrap(), original);
    assert_eq!(
        stat("max_hp").1.as_deref(),
        Some("1/2 (XP 100; PB +2)"),
        "the CR is saved in its note, with its XP"
    );
    assert!(shell.bounds("Undo make creature Ash Wight").is_none(),);
    shell.click_through(&["Discard", "id:encounter-back"]);
    ready(&mut shell);
    open_encounter(&mut shell, "Bridge Ambush");
    shell.type_in("New creature", "Bone Rat");
    shell.click("id:creature-discard");
    assert!(!shell.creature_open());
    shell.click("Undo discard of Bone Rat");
    assert_eq!(shell.creature_form().unwrap().0.name, "Bone Rat",);
    for (field, words) in [("Hit points", "0"), ("Armor class", "12")] {
        shell.click(field);
        shell.type_text(words);
    }
    shell.click("Save creature");
    assert!(shell.creature_open());
    assert!(shown(&mut shell, "HP must be from 1 to 1000000."));
    shell.replace_in("Hit points", "4");
    shell.click("Save creature");
    let rat = campaign.join("Creatures/Bone Rat.md");
    assert!(rat.exists(), "the made-up creature is written");
    assert!(shown(&mut shell, "Created “Bone Rat”."));
    let original = std::fs::read(&rat).unwrap();
    let row = shell.read_app(|app| {
        app.encounters
            .open
            .draft
            .as_ref()
            .unwrap()
            .rows
            .last()
            .unwrap()
            .clone()
    });
    // The made creature's result outlives the encounter draft: its note is still there.
    shell.click_through(&["Discard", "id:encounter-back"]);
    ready(&mut shell);
    if !shown(&mut shell, "Created “Bone Rat”.") {
        older(&mut shell);
    }
    assert!(shown(&mut shell, "Created “Bone Rat”."));
    shell.click("Undo make creature Bone Rat");
    assert_eq!(
        std::fs::read(&rat).ok(),
        Some(original),
        "Undo discard still needs the creature"
    );
    shell.expect_contains("Bone Rat stays.");
    undo_recent(&mut shell, "Undo discard of Bridge Ambush");
    assert_eq!(
        shell.read_app(|app| app.encounters.row(&row.key).cloned()),
        Some(row)
    );
    assert_eq!(shell.roster_names().unwrap().last().unwrap(), "Bone Rat");
    undo_recent(&mut shell, "Undo make creature Bone Rat");
    assert!(!rat.exists(), "Undo removes the note it made");
    assert!(!shown(&mut shell, "Created “Bone Rat”."));
}

fn compare_outside_edit(shell: &mut Shell) -> std::path::PathBuf {
    ready(shell);
    open_encounter(shell, "");
    let path = shell.read_app(|app| {
        let active = app.campaigns.active_campaign().unwrap();
        let draft = app.encounters.open.draft.as_ref();
        active.path.join(&draft.unwrap().path)
    });
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("\n## ", "\nAn outside edit.\n\n## ")).unwrap();
    shell.click("Encounter name");
    shell.press("end");
    shell.type_text(" again");
    shell.click("Save encounter");
    path
}

/// The file changed on disk under a draft: Save writes nothing, and the DM chooses.
#[test]
fn a_changed_file_shows_the_draft_beside_it() {
    let mut shell = Shell::new("encounter-build", Seed::Campaign);
    let path = compare_outside_edit(&mut shell);
    shell.click("Back to encounters");
    shell.expect_words("Draft · File changed");
    assert!(shell.rail_warns(), "its file took no save");
    shell.press("ctrl-enter");
    assert!(
        shell.encounter_disk().is_some(),
        "Save and start shows the conflict"
    );
    assert!(shell.has_target("Overwrite with my draft"));
    assert!(shell.has_target("Use disk version"));
    shell.capture("encounter-build__16-encounter-changed-on-disk__1200x800");
    shell.click("Copy my draft");
    let copied = shell.clipboard_text().unwrap_or_default();
    assert!(
        copied == shell.encounter_disk().unwrap().draft
            && copied.contains("Shrine of Cinders again")
            && copied.contains("## Roster")
            && !copied.contains("An outside edit.")
            && shell.shows_text(
                "Overwrite takes the name from your draft and keeps the rest of the file."
            ),
        "copy and explanation distinguish the draft from the file"
    );
    assert!(!shell.shows_text("In the file now"));
    shell.click("Compare source text");
    shell.expect_words("This includes differences in spacing and formatting.");
    assert!(
        shell.shows_text("3 lines differ"),
        "the comparison counts the changed name and inserted paragraph only"
    );
    for _ in 0..8 {
        if shell.shows_text("An outside edit.") || !shell.has_target("Next difference") {
            break;
        }
        shell.click("Next difference");
    }
    shell.expect_words("An outside edit.");
    shell.capture("encounter-build__16b-compare-source__1200x800");
    let later = std::fs::read_to_string(&path)
        .unwrap()
        .replace("An outside edit.", "A second edit.\n\nAn outside edit.");
    std::fs::write(&path, &later).unwrap();
    shell.click("Use disk version");
    shell.settle();
    let view = shell.encounter_disk().expect("a new comparison after sync");
    assert_eq!(view.draft, copied);
    assert_eq!(view.disk.unwrap().1, later);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), later);
    shell.expect_unclipped("Use disk version");
    shell.capture("encounter-conflict__changed-again__1200x800");
    shell.click("Use disk version");
    shell.settle();
    let latest = later.replace("A second edit.", "After another sync.");
    std::fs::write(&path, &latest).unwrap();
    shell.click("Undo discard of Shrine of Cinders again");
    shell.settle();
    let view = shell
        .encounter_disk()
        .expect("Undo restores the draft after sync");
    assert_eq!(view.draft, copied);
    assert_eq!(view.disk.unwrap().1, latest);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), latest);
    shell.expect_unclipped("Use disk version");
    shell.capture("encounter-conflict__undo-after-sync__1200x800");
    shell.click_through(&["Overwrite with my draft", "Replace file"]);
    assert!(shell.encounter_disk().is_none());
    assert!(!shell.encounter_dirty(), "Overwrite saved the draft");
    assert!(!shell.rail_warns());
    assert!(std::fs::read_to_string(&path).unwrap().contains(" again"));
    let append = |shell: &mut Shell, words: &str| {
        shell.click("Read-aloud and notes");
        shell.press("ctrl-end");
        shell.type_text(words);
        shell.press("ctrl-s");
        shell.settle();
        std::fs::read_to_string(&path).unwrap()
    };
    shell.capture("encounter-conflict__01-overwritten__1200x800");
    let saved = append(&mut shell, " My next line.");
    assert!(
        saved.contains("An outside edit. My next line."),
        "the next save keeps outside words"
    );
    let changed = saved.replace("My next line.", "New from disk.");
    splat_campaign::file_batch::outside::write(&path, changed.as_bytes()).unwrap();
    shell.focus_window_again();
    shell.settle();
    shell.capture("encounter-conflict__02-clean-reload__1200x800");
    let saved = append(&mut shell, " More.");
    assert!(
        saved.contains("New from disk. More."),
        "the clean editor follows the file"
    );
    let broken = saved.replace("splat_name: Shrine of Cinders again", "splat_name: ''");
    std::fs::write(&path, broken).unwrap();
    shell.replace_in("Encounter name", "Ashes");
    shell.click_through(&["Save encounter", "Overwrite with my draft", "Replace file"]);
    assert!(
        shell
            .has_text(|s| s.contains("Shrine of Cinders.md") && s.contains("splat_name is empty.")),
        "the comparison names the failed file and reason"
    );
    let repaired = saved.replace("New from disk.", "Repaired.");
    std::fs::write(&path, &repaired).unwrap();
    shell.click_through(&["Overwrite with my draft", "Replace file"]);
    assert_eq!(
        shell
            .encounter_disk()
            .and_then(|disk| disk.disk)
            .map(|(_, text)| text),
        Some(repaired),
        "retry shows the repaired file before writing"
    );
    shell.click_through(&["Overwrite with my draft", "Replace file"]);
    assert!(shell.encounter_disk().is_none());

    // The unfinished effect and its member stay together through a change of count.
    let mut shell = Shell::new("group-outside-count", Seed::Groups);
    ready(&mut shell);
    open_group(&mut shell, "Rival");
    let path = shell.note("Encounter Groups/Rival Team.md");
    let captain = shell.read_app(|app| {
        app.encounters.open.group.as_ref().unwrap().rows[0]
            .key
            .clone()
    });
    shell.click(&format!("id:roster-edit:{captain}"));
    shell.click_starting("More changes");
    shell.type_in("Other effect", "A silver mark");
    shell.click("id:group-back");
    let original = std::fs::read_to_string(&path).unwrap();
    let outside = original.replacen("| 1 |", "| 4 |", 1);
    assert_ne!(outside, original);
    splat_campaign::file_batch::outside::write(&path, outside.as_bytes()).unwrap();
    shell.click("Show Rival Team");
    shell.click("Copy my draft");
    let copied = shell.clipboard_text().unwrap();
    assert!(
        copied.contains("Row 1") && copied.contains("Other effect — A silver mark"),
        "{copied}"
    );
    shell.click("Edit my draft");
    assert_eq!(
        shell
            .read_app(|app| app.encounters.typed(&captain, "effect").map(str::to_owned))
            .as_deref(),
        Some("A silver mark")
    );
    assert_eq!(shell.group_members().unwrap()[0].1, 1);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), outside);
    shell.click("Other effect");
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard("A silver mark", "the member kept the unfinished effect");
    shell.press("enter");
    shell.expect_words("Use one word of letters and hyphens, for example silver-mark.");
    // The Changes cell accepts a hyphenated condition.
    shell.replace_in("Other effect", "Silver-mark");
    shell.press("enter");
    shell.click("Save group");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), outside);
    shell.click_through(&["Overwrite with my draft", "Replace file"]);
    let saved = std::fs::read_to_string(&path).unwrap();
    let file =
        splat_content::content::Entry::parse("Encounter Groups/Rival Team.md", &saved).unwrap();
    let member = &file.fields["splat_encounter_group"]["members"][0];
    assert_eq!(member["count"], 1, "{saved}");
    assert_eq!(
        member["overrides"]["conditions"][1], "Silver-mark",
        "{saved}"
    );

    // Overwrite also takes a roster with unfinished numbers hidden by sync.
    let mut shell = Shell::new("encounter-outside-roster", Seed::OwnedGroups);
    ready(&mut shell);
    open_encounter(&mut shell, "Shrine of Cinders");
    let path = shell.note("Encounters/Shrine of Cinders.md");
    let party: Vec<_> = shell
        .roster_lines()
        .into_iter()
        .filter(|row| row.party)
        .map(|row| row.key)
        .collect();
    let (gone, kept) = (&party[0], &party[1]);
    shell.click("id:encounter-sync");
    shell.update_app(|app| {
        for (key, words) in [(gone, "9-"), (kept, "6-")] {
            app.encounters.set_starting(key, "hp", Some(&Ok(9)));
            app.encounters
                .set_starting(key, "hp", Some(&Err(words.into())));
        }
    });
    shell.click_through(&["id:encounter-sync", "Save encounter"]);
    shell.replace_in("Read-aloud and notes", "The gate is open.");
    let file = std::fs::read_to_string(&path).unwrap();
    let slot = format!("slot={gone} ");
    let outside: String = file
        .split_inclusive('\n')
        .filter(|line| !line.contains(&slot))
        .collect();
    assert_ne!(outside, file);
    splat_campaign::file_batch::outside::write(&path, outside.as_bytes()).unwrap();
    shell.click("Save encounter");
    shell.expect_contains("Overwrite takes the roster, notes from your draft");
    shell.click_through(&["Overwrite with my draft", "Replace file"]);
    shell.read_app(|app| {
        let page = &app.encounters;
        assert!(page.row(gone).is_some());
        assert_eq!(page.typed(gone, "hp"), Some("9-"));
        assert_eq!(page.typed(kept, "hp"), Some("6-"));
        assert!(page.start_button().unwrap().blocked().is_none());
    });
    let saved = std::fs::read_to_string(path).unwrap();
    assert!(saved.contains("The gate is open.") && saved.contains(&slot));
    shell.click_through(&[
        "id:encounter-sync",
        "id:roster-party",
        &format!("id:roster-edit:{gone}"),
    ]);
    shell.click(&format!("id:roster-number:hp:{gone}-well"));
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard("9-", "the restored player’s starting HP can be corrected");
}

#[test]
fn copy_unfinished_forms_after_an_outside_edit() {
    unfinished_forms("encounter-unfinished", Seed::Campaign, false);
    unfinished_forms("encounter-reload", Seed::OwnedGroups, true);
}

fn unfinished_forms(name: &'static str, seed: Seed, take_file: bool) {
    let mut shell = Shell::new(name, seed);
    ready(&mut shell);
    open_encounter(&mut shell, "Shrine of Cinders");
    shell.type_in("New creature", "Ash Wight");
    shell.type_in("Hit points", "27");
    shell.type_in("Armor class", "13");
    shell.click("Save creature");
    shell.click("Set the CR of Ash Wight");
    shell.click("Hit points");
    shell.press("ctrl-a backspace");
    shell.click("Its text, as Markdown");
    shell.click("Creature text");
    shell.press("ctrl-end enter enter");
    shell.type_text("**The watch** waits.");
    let markdown = shell.creature_form().unwrap().0.body;
    assert!(markdown.contains("Hit Points") && markdown.ends_with("**The watch** waits."));
    // The result of the save can lie over the field at the foot.
    shell.click("Dismiss this message");
    shell.replace_in("Read-aloud and notes", "The bells ring.");
    assert_eq!(shell.creature_form().unwrap().0.body, markdown);
    shell.type_in("Add loot to the encounter", "A folded map");
    if take_file {
        shell.replace_in("Group name: Shrine Reserve", "Night watch");
    }
    let paths = ["Encounters/Shrine of Cinders.md", "Creatures/Ash Wight.md"];
    let outside = paths.map(|path| {
        let file = shell.note(path);
        let words = std::fs::read_to_string(&file).unwrap() + "\nOutside words.\n";
        std::fs::write(&file, &words).unwrap();
        (file, words)
    });
    let mut shell = shell.reopen(name);
    ready(&mut shell);
    let files_unchanged = || {
        for (file, words) in &outside {
            assert_eq!(&std::fs::read_to_string(file).unwrap(), words);
        }
    };
    if take_file {
        shell.click("Use disk version");
        let kept = |shell: &mut Shell| {
            assert_eq!(
                shell.creature_form().map(|form| form.0.body),
                Some(markdown.clone()),
                "taking the encounter file keeps the creature"
            );
            assert_eq!(shell.own_groups(), [("Night watch".to_owned(), 1)]);
            shell.expect_words("Cannot compare yet. Enter the hit points.");
        };
        kept(&mut shell);
        shell = shell.reopen(name);
        ready(&mut shell);
        kept(&mut shell);
        files_unchanged();
        return;
    }
    for (form, field, body, reason) in [
        (
            "encounter",
            "A folded map",
            "The bells ring.",
            "Add the loot or clear the field before saving.",
        ),
        (
            "creature",
            "Hit points: \n",
            markdown.as_str(),
            "Enter the hit points.",
        ),
    ] {
        for (w, h) in [(960, 640), (1200, 800)] {
            shell.resize(w as f32, h as f32);
            shell.expect_unclipped("Copy my draft");
            shell.expect_unclipped("Edit my draft");
            shell.expect_words(&format!("Cannot compare yet. {reason}"));
            shell.capture(&format!("encounter-unfinished__{form}__{w}x{h}"));
        }
        shell.click("Copy my draft");
        let copy = shell.clipboard_text().unwrap();
        assert!(
            copy.contains(field) && copy.ends_with(body),
            "{form}: {copy:?}"
        );
        shell.expect_no_target("Compare source text", "the form is not a file");
        shell.expect_no_target("Overwrite with my draft", "repair first");
        shell.click("Edit my draft");
    }
    assert_eq!(shell.creature_form().unwrap().0.body, markdown);
    shell.replace_in("Hit points", "23");
    shell.click("Save creature");
    shell.expect_unclipped("Compare source text");
    let (file, shown) = &outside[1];
    let later = format!("{shown}\nThe gate opens.\n");
    std::fs::write(file, &later).unwrap();
    shell.click("Use disk version");
    shell.settle();
    assert!(
        shell.creature_open(),
        "the second edit keeps the creature draft"
    );
    assert_eq!(shell.creature_form().unwrap().0.body, markdown);
    let view = shell
        .read_app(|app| app.encounters.creature_disk())
        .unwrap();
    assert_eq!(view.disk.unwrap().1, later);
    assert_eq!(std::fs::read_to_string(file).unwrap(), later);
    // Going back to the first file is another change.
    std::fs::write(file, shown).unwrap();
    shell.click("Use disk version");
    shell.expect_unclipped("Use disk version");
    shell.capture("encounter-unfinished__creature-changed-again__1200x800");
    shell.click_through(&["Use disk version", "Clear item", "Save encounter"]);
    shell.expect_unclipped("Compare source text");
    files_unchanged();
}

#[test]
fn encounter_comparison_layout() {
    let warnings =
        crate::gui::harness::layouts("encounter-delete-conflict", Seed::OwnedGroups, |shell| {
            ready(shell);
            open_encounter(shell, "Shrine of Cinders");
            shell.scroll_into_view("More actions for Shrine Reserve");
            shell.click_through(&["More actions for Shrine Reserve", "Delete group"]);
            shell.replace_in("Encounter name", "Pit");
            let file = shell.note("Encounters/Shrine of Cinders.md");
            let outside = std::fs::read_to_string(&file).unwrap() + "\nOutside words.\n";
            std::fs::write(file, outside).unwrap();
            shell.click_through(&["Save encounter", "Use disk version", "Undo discard of Pit"]);
            shell.expect_unclipped("Overwrite with my draft");
            shell.expect_contains(
                "Saving also deletes the group file Encounter Groups/Shrine Reserve.md.",
            );
            // The Undo of the draft is newer than the delete of the group.
            shell.click("Recent actions");
            shell.expect_words("Save to delete the group file for “Shrine Reserve”.");
            let button = shell.expect_unclipped("Undo delete group Shrine Reserve");
            shell.capture_layout("encounter-delete-conflict");
            button.top()
        });
    assert!(
        warnings.minimum < warnings.narrow
            && warnings.compact < warnings.desktop
            && warnings.desktop < warnings.tall,
        "the warning stays at the foot and leaves more height for the comparison"
    );
    let sizes = crate::gui::harness::layouts("encounter-comparison", Seed::Campaign, |shell| {
        compare_outside_edit(shell);
        shell.click("Compare source text");
        shell.capture_layout("encounter-comparison");
        let left = shell.expect_unclipped("In the file now");
        let right = shell.expect_unclipped("Your draft");
        (
            right.left() - left.left(),
            shell.bounds("Encounter comparison").unwrap().size.height,
        )
    });
    assert!(
        sizes.minimum.0 > px(0.)
            && sizes.minimum.0 < sizes.compact.0
            && sizes.compact.0 < sizes.desktop.0
            && sizes.desktop.0 < sizes.full_4k.0
            && sizes.minimum.1 < sizes.narrow.1
            && sizes.compact.1 < sizes.desktop.1
            && sizes.desktop.1 < sizes.tall.1,
        "the file is left and both columns grow with the window"
    );
}

#[test]
fn replacement_names_the_rows_and_keeps_party_slots() {
    let mut shell = Shell::sized("encounter-replacement", Seed::Plain, 1920., 1080.);
    let path = "Encounters/Sentries.md";
    let text = r#"---
splat_schema: 2
splat_id: 00000000-0000-0000-0000-000000000001
splat_kind: encounter
splat_name: Sentries
---

# Sentries

## Roster

| Side | Count | Creature | Name | Changes | Note |
| --- | --- | --- | --- | --- | --- |
| party | 1 |  | East |  |  %% splat slot=actor_one %% |
| party | 1 |  | West |  |  %% splat slot=actor_two %% |
| enemies | 1 | [[Lost scout]] | North |  | %% splat slot=actor_north %% |
| enemies | 1 | [[Lost scout]] | South |  | %% splat slot=actor_south %% |

<!-- splat:yaml path=splat_list_data -->

```yaml
splat_encounter: {slots: {actor_one: {party_slot: lead}, actor_two: {party_slot: scout}}}
```
"#;
    let folder = shell.campaign().path;
    crate::test_support::write_note_fixture(&folder, path, None, text).unwrap();
    ready(&mut shell);
    open_encounter(&mut shell, "Sentries");
    let rows =
        |shell: &mut Shell| shell.read_app(|app| app.encounters.rows(Table::Roster).to_vec());
    let before = rows(&mut shell);
    assert_eq!(before.len(), 4);
    assert_eq!(before[0].party_slot.as_deref(), Some("lead"));
    assert_eq!(before[1].party_slot.as_deref(), Some("scout"));
    shell.expect_no_target("Replace East", "a party slot has no creature to replace");
    shell.expect_no_target("Replace West", "two blank creature cells are not a match");
    let file = std::fs::read_to_string(folder.join(path)).unwrap();
    for all in [true, false] {
        shell.click("Replace North");
        shell.type_in("Replacement creature", "Guard");
        shell.expect_unclipped("Replace the North row and the South row");
        if all {
            shell.capture_step("encounter-replacement__both");
            shell.press("enter");
        } else {
            shell.click("id:replacement-all:actor_north");
            shell.click("Use Guard");
        }
        let after = rows(&mut shell);
        assert_eq!(after[..2], before[..2]);
        assert_eq!(shell.roster_lines()[2].base, "Guard");
        let result = if all {
            assert_eq!(after[2].creature, after[3].creature);
            "Replaced the North row and the South row with Guard."
        } else {
            assert_eq!(after[3], before[3]);
            "Replaced “North” with Guard."
        };
        assert!(
            shell.said().iter().any(|(_, words)| words == result),
            "{result}"
        );
        shell.click("Save encounter");
        assert_eq!(std::fs::read_to_string(folder.join(path)).unwrap(), file);
        shell.click_starting("Undo replace ");
        assert_eq!(rows(&mut shell), before);
    }
    shell.click("Replace North");
    shell.type_in("Replacement creature", "Guard");
    shell.click("id:replacement-all:actor_north");
    shell.click("Use Guard");
    let count = "id:roster-count:actor_north-well";
    shell.replace_in(count, "");
    shell.click_starting("Undo replace ");
    assert_eq!(rows(&mut shell), before);
    shell.expect_contains("Correct the count");
    shell.click("Show the row");
    shell.expect_focus(count);
    shell.capture_step("encounter-replacement__count-after-undo");
    shell.type_text("1");
    shell.expect_no_target(count, "the missing creature has no rejected count now");
    shell.expect_unclipped("Replace North");
    assert_eq!(std::fs::read_to_string(folder.join(path)).unwrap(), file);
}

#[test]
fn creature_copies_keep_their_paths_and_the_next_choice_in_the_finder() {
    let views = crate::gui::harness::layouts("creature-copies", Seed::Campaign, |shell| {
        let id = splat::character::stable_id("watch-hound");
        let campaign = shell.campaign().path;
        let fields = format!(
            "splat_id: {id}\nsplat_kind: creature\nsplat_name: Watch Hound\nsplat_creature: {{size: medium, type: beast}}\nsplat_stats:\n  max_hp: {{value: 9}}\n  armor_class: {{value: 12}}\n"
        );
        for folder in ["North", "South", "East"] {
            let path = format!("{folder}/Watch Hound.md");
            let name = if folder == "East" {
                "East Watch"
            } else {
                "Watch Hound"
            };
            let fields = fields.replace("Watch Hound", name);
            let text = splat::content::formats::fixture(&path, &fields, "").unwrap();
            crate::test_support::write_note_fixture(&campaign, &path, None, &text).unwrap();
        }
        shell.focus_window_again();
        shell.reload_index(None);
        ready(shell);
        open_encounter(shell, "Shrine of Cinders");
        shell.screen_reader();
        shell.type_in("Find a creature or party member", "East Watch");
        reads_done(shell);
        shell.expect_contains("3 files share this ID.");
        shell.expect_contains("2 files will still share the ID.");
        shell.capture_layout("encounter-creature-copies");
        let roster = shell.expect_unclipped("id:encounter-roster-drop").size;
        let action = |folder: &str| format!("Make {folder}/Watch Hound.md a separate entry");
        for folder in ["North", "South", "East"] {
            let button = action(folder);
            shell.scroll_into_view(&button);
            let bounds = shell.expect_unclipped(&button);
            shell.accessible("Button", &button);
            assert_eq!(shell.drawn_in(bounds), "Separate");
            shell.expect_words(&format!("{folder}/Watch Hound.md"));
        }
        shell.click(&action("East"));
        reads_done(shell);
        shell.expect_contains("2 files share this ID.");
        shell.expect_target(&action("North"), "keep repairing the group");
        shell.expect_target(&action("South"), "keep repairing the group");
        shell.expect_no_target(&action("East"), "this copy now has its own ID");
        shell.replace_in("Find a creature or party member", "Guard");
        shell.expect_no_target(&action("North"), "a different search ends the repair");
        roster
    });
    assert!(views.minimum.height < views.narrow.height);
    assert!(views.desktop.height < views.tall.height);
    assert!(
        views.compact.width < views.desktop.width && views.desktop.width <= views.full_4k.width
    );
}

#[test]
fn same_named_creatures_show_their_files_for_add_and_replacement() {
    use crate::gui::pages::run::tests::{HOUND_ATTACKS, twin_hounds};

    let views = crate::gui::harness::layouts("encounter-hound-files", Seed::Campaign, |shell| {
        let cultist = crate::gui::pages::library::tests::package_folder(shell)
            .join("Creatures/Ember Cultist.md");
        std::fs::remove_file(cultist).unwrap();
        let ids = twin_hounds(shell);
        shell.focus_window_again();
        shell.expect_index();
        ready(shell);
        open_encounter(shell, "Shrine of Cinders");
        shell.screen_reader();
        shell.type_in("Find a creature or party member", "Twin Hound");
        let choices = |shell: &mut Shell, act: &str| {
            for at in 0..2 {
                let file = format!("Twin Hound {at}.md");
                let button = format!("{act} Twin Hound · {file}");
                shell.scroll_into_view(&button);
                shell.expect_unclipped(&button);
                shell.expect_words(&file);
                shell.accessible("Button", &button);
                if act == "Add" {
                    shell.accessible("Link", &format!("Twin Hound · {file}"));
                }
            }
        };
        choices(shell, "Add");
        if shell.size().width >= px(1920.) {
            let block = shell.expect_unclipped("Stat block for Twin Hound");
            let title = shell.drawn_in(block);
            assert!(
                title.contains("Twin Hound 0.md") || title.contains("Twin Hound 1.md"),
                "{title}"
            );
        }
        shell.capture_layout("encounter-hound-files-add");
        let roster = shell.expect_unclipped("id:encounter-roster-drop").size;
        let before = shell.roster_lines();
        shell.click("id:roster-edit:actor_cultist_2");
        shell.type_in("Replacement creature", "Twin Hound");
        choices(shell, "Use");
        shell.capture_layout("encounter-hound-files-replace");
        shell.click("Use Twin Hound · Twin Hound 1.md");
        assert!(
            shell
                .said()
                .iter()
                .any(|(_, words)| words.ends_with("with Twin Hound · Twin Hound 1.md."))
        );
        let rows = shell.roster_lines();
        for key in ["actor_cultist_1", "actor_cultist_2"] {
            let old = before.iter().find(|row| row.key == key).unwrap();
            let row = rows.iter().find(|row| row.key == key).unwrap();
            assert_eq!(row.name, old.name, "preserve the display name");
            assert_eq!(row.creature, Some(ids[1]));
            shell.expect_unclipped(&format!(
                "Undo replace {} with Twin Hound · Twin Hound 1.md",
                old.name
            ));
            let number = rows.iter().position(|line| line.key == key).unwrap() + 1;
            shell.accessible(
                "Link",
                &format!(
                    "{} (row {number}) · Twin Hound 1.md · as Twin Hound",
                    old.name
                ),
            );
            let area = shell.expect_unclipped(&format!("Facts of row {number}"));
            let words = shell.drawn_in(area);
            assert!(
                words.contains(&format!("Row {number} · ")) && words.contains("Twin Hound 1.md"),
                "{words}"
            );
        }
        shell.capture_layout("encounter-hound-files-replaced");
        shell.click("id:encounter-start");
        shell.read_run(|run| {
            for key in ["actor_cultist_1", "actor_cultist_2"] {
                let creature = &fighter(run, key).definition;
                assert_eq!(creature.id, ids[1]);
                assert!(creature.body.contains(HOUND_ATTACKS[1]));
            }
        });
        roster
    });
    assert!(views.minimum.height < views.narrow.height);
    assert!(views.desktop.height < views.tall.height);
    assert!(
        views.compact.width < views.desktop.width && views.desktop.width <= views.full_4k.width
    );
}

#[test]
fn a_saved_roster_keeps_each_creatures_file_and_undo_targets_just_one() {
    use crate::gui::pages::run::tests::twin_hounds;

    let mut shell = Shell::new("encounter-hounds-saved", Seed::Campaign);
    let encounter = empty_encounter(&mut shell, "Encounters/Hounds.md");
    let ids = twin_hounds(&mut shell);
    shell.focus_window_again();
    shell.expect_index();
    ready(&mut shell);
    open_encounter(&mut shell, "Hounds");
    shell.screen_reader();
    shell.type_in("Find a creature or party member", "Twin Hound");
    let chosen = |n| format!("Twin Hound · Twin Hound {n}.md");
    let roster = |shell: &mut Shell| {
        shell
            .roster_lines()
            .into_iter()
            .map(|row| row.creature.unwrap())
            .collect::<Vec<_>>()
    };
    for n in [0, 1] {
        shell.click(&format!("Add {}", chosen(n)));
        shell.expect_words(&format!("Added “{}”.", chosen(n)));
    }
    assert_eq!(roster(&mut shell), ids);
    shell.click(&format!("Undo add {}", chosen(1)));
    assert_eq!(roster(&mut shell), [ids[0]]);
    shell.click(&format!("Add {}", chosen(1)));
    shell.click_through(&["Save encounter", "id:encounter-back"]);
    let saved = ledger(&mut shell);
    let detail = saved.note(encounter).unwrap().detail();
    for n in [0, 1] {
        assert!(detail.contains(&chosen(n)), "{detail}");
    }
    open_encounter(&mut shell, "Hounds");
    assert_eq!(roster(&mut shell), ids);
    shell.capture_step("encounter-hounds-saved");
    for (at, row) in shell.roster_lines().iter().enumerate() {
        let file = format!("Twin Hound {at}.md");
        let bounds = shell.expect_unclipped(&format!("Facts of row {}", at + 1));
        assert!(shell.drawn_in(bounds).contains(&file));
        shell.expect_unclipped(&format!("How many of {}", chosen(at)));
        shell.accessible("Button", &format!("Edit {}", chosen(at)));
        shell.click(&format!("id:roster-read:{}", row.key));
        let title = shell.expect_unclipped("Stat block for Twin Hound");
        assert!(shell.drawn_in(title).contains(&file));
        shell.click("Results");
    }
    shell.click(&format!("Increase How many of {}", chosen(1)));
    let counts: Vec<_> = shell.roster_lines().iter().map(|row| row.count).collect();
    assert_eq!(counts, [1, 2]);
}

/// A roster creature's file is deleted outside Splat after the last read. Start and Save read
/// again, refuse, and offer another creature.
#[test]
fn a_creature_deleted_outside_splat_refuses_start_and_save() {
    let mut shell = Shell::new("encounter-deleted-creature", Seed::Campaign);
    let cultist = crate::gui::pages::library::tests::package_folder(&mut shell)
        .join("Creatures/Ember Cultist.md");
    let text = std::fs::read_to_string(&cultist).unwrap();
    let footer = Shell::said;
    let warned = |lines: &[(Tone, String)]| {
        lines
            .iter()
            .any(|(tone, words)| *tone == Tone::Warning && words.contains("Ember Cultist"))
            && lines.iter().all(|(tone, _)| *tone != Tone::Error)
    };
    let cleared = |lines: &[(Tone, String)]| {
        lines
            .iter()
            .all(|(tone, _)| !matches!(tone, Tone::Warning | Tone::Error))
    };
    let repair_and_undo = |shell: &mut Shell, act: &str| {
        if act == "Start fight" {
            shell.click("id:review-encounter-choice");
        } else {
            shell.click("id:roster-edit:actor_cultist_2");
        }
        shell.type_in("Replacement creature", "Cinder");
        shell.click("Use Cinder Wolf");
        let lines = footer(shell);
        assert!(cleared(&lines), "{act}: the replacement ends it: {lines:?}");
        shell.click("Undo replace Ember Cultist");
        let lines = footer(shell);
        assert!(warned(&lines), "{act}: Undo brings it back: {lines:?}");
    };
    ready(&mut shell);
    for act in ["Start fight", "Save encounter"] {
        open_encounter(&mut shell, "Shrine of Cinders");
        if act == "Save encounter" {
            shell.click("Encounter name");
            shell.press("end");
            shell.type_text(" again");
        }
        assert!(cleared(&footer(&mut shell)), "{act}: the roster is whole");
        // No read lands between the deletion and the press.
        shell.update_app(|app| app.encounters.hold_reads = true);
        std::fs::remove_file(&cultist).unwrap();
        let button = if act == "Start fight" {
            "id:encounter-start"
        } else {
            "id:encounter-save"
        };
        shell.click(button);
        shell.update_app(|app| app.encounters.hold_reads = false);
        let lines = footer(&mut shell);
        assert!(
            warned(&lines),
            "{act}: the deleted creature, as a warning: {lines:?}"
        );
        assert_eq!(shell.page(), Page::Encounters, "{act}: no fight started");
        repair_and_undo(&mut shell, act);
        std::fs::write(&cultist, &text).unwrap();
        if act == "Start fight" {
            shell.click("id:encounter-back");
            reload(&mut shell);
        }
    }
    shell.click("id:encounter-back");
    let neighbour = cultist.with_file_name("Cinder Wolf.md");
    let other = std::fs::read_to_string(&neighbour).unwrap();
    std::fs::write(
        &neighbour,
        other.replace("Cinder Wolf", "Ember Cultist Guard"),
    )
    .unwrap();
    reload(&mut shell);
    shell.click("New encounter");
    shell.type_in("Find a creature or party member", "Ember Cultist");
    shell.expect_unclipped("Add Ember Cultist Guard");
    shell.click(Query::child("encounter-results", "row-0", "Ember Cultist"));
    shell.expect_unclipped("Stat block for Ember Cultist");
    std::fs::remove_file(&cultist).unwrap();
    shell.update_and_notify(|root| root.app.encounters.reload());
    shell.settle();
    shell.expect_contains("This creature is no longer in the list.");
    shell.expect_no_target("id:finder-add", "a removed result cannot add its neighbour");
    shell.press("escape");
    shell.expect_unclipped("Find a creature or party member");
    shell.expect_unclipped("Add Ember Cultist Guard");
}

/// The same open draft with and without Lookup.
fn editor_layout(name: &str, roster: Roster) {
    let (seed, notes, search) = match roster {
        Roster::Encounter => (
            Seed::Campaign,
            "Read-aloud and notes",
            "Find a creature or party member",
        ),
        Roster::Group => (Seed::Groups, "Group notes", "Find a creature"),
    };
    #[derive(Clone, Copy, Debug)]
    struct View {
        notes: gpui::Bounds<gpui::Pixels>,
        adds: usize,
    }
    let measure = |shell: &mut Shell, stage: &str| {
        shell.capture_layout(stage);
        View {
            notes: shell.expect_unclipped(notes),
            adds: shell.whole_rows("add:"),
        }
    };
    let lookup_name = format!("{name}-lookup");
    let views = crate::gui::harness::layouts(name, seed, |shell| {
        ready(shell);
        match roster {
            Roster::Encounter => open_encounter(shell, ""),
            Roster::Group => open_group(shell, "Rival Team"),
        }
        let plain = measure(shell, name);
        if roster == Roster::Encounter {
            let lines = roster_lines(shell);
            let (_, facts) = lines
                .iter()
                .find(|(name, _)| name == "Ember Cultist")
                .unwrap();
            assert!(
                !facts.contains("Enemies"),
                "the heading already names the side: {facts}"
            );
            if shell.size().width >= px(1920.) {
                // The notes stand beside the rows when both have their width.
                let beside = shell.has_target("Roster column");
                assert_eq!(beside, shell.size().width >= px(3840.));
                let names = [notes, "Enemies", "Add participants"];
                let tops = names.map(|name| shell.expect_text(name.into()).top());
                let tops = &tops[usize::from(!beside)..];
                assert!(tops.iter().all(|top| *top == tops[0]), "column headings");
            }
        }
        shell.press("ctrl-k");
        shell.expect_index();
        shell.type_text("Guard");
        let lookup = measure(shell, &lookup_name);
        shell.expect_unclipped(crate::lookup::SEARCH_NAME);
        assert_eq!(shell.lookup_query(), "Guard");
        shell.expect_unclipped("How many to fight");
        if roster == Roster::Group {
            let before = shell.group_members().unwrap();
            shell.expect_unclipped("Add Guard to Rival Team");
            shell.click("Add Guard to Rival Team");
            assert_eq!(shell.group_members().unwrap().len(), before.len() + 1);
            shell.click("Undo add Guard");
            assert_eq!(shell.group_members().unwrap(), before);
        }
        shell.click("Close Lookup");
        if roster == Roster::Encounter {
            shell.expect_unclipped(search);
            shell.expect_no_target("Clear creature search", "Lookup left creature search empty");
            assert_eq!(shell.whole_rows("add:"), plain.adds);
            assert!(!shell.encounter_dirty(), "start with a clean note");
        }
        let key = match roster {
            Roster::Encounter => "actor_cultist_1".to_owned(),
            Roster::Group => shell.member_key(0),
        };
        shell.click(&format!("id:roster-edit:{key}"));
        shell.expect_no_target("Other effect", "the row opens with only the common fields");
        let hp = shell.expect_unclipped("Maximum HP: how it changes");
        let label = shell.expect_text("Maximum HP".into());
        let gap = hp.left() - label.right();
        assert!(
            (gap - crate::gui::theme::S).abs() <= px(1.),
            "the menu follows its label: {gap:?}"
        );
        let before = shell.expect_unclipped("Display name");
        shell.replace_in("Display name", "R");
        shell.settle();
        shell.expect_words("Changes for R");
        assert_eq!(
            shell.expect_unclipped("Display name"),
            before,
            "typing moved the field"
        );
        let next = match roster {
            Roster::Encounter => "actor_cultist_2".to_owned(),
            Roster::Group => shell.member_key(1),
        };
        shell.expect_unclipped(&format!("id:roster-edit:{next}"));
        if roster == Roster::Encounter {
            shell.replace_in("Encounter name", "Grey Keep siege");
            shell.click("Display name");
            shell.settle();
            if shell.size().width == px(960.) && shell.size().height == px(640.) {
                let title = shell.expect_unclipped("Encounter name");
                let shot = shell.screenshot();
                let scale = shot.width() as f32 / f32::from(shell.size().width);
                let pixel = |v| (f32::from(v) * scale) as u32;
                let y = pixel(title.bottom() - px(4.));
                let mut line = pixel(title.left() + px(8.))..pixel(title.right() - px(8.));
                assert!(
                    line.any(|x| shot.get_pixel(x, y)[0] > 160),
                    "the tails of g, p and y are cut off"
                );
            }
        }
        shell.capture_layout(&format!("{name}-row"));
        shell.click_starting("More changes");
        shell.expect_bounds("Other effect", "the fold reveals the other fields");
        shell.capture_layout(&format!("{name}-more"));
        let (side, field) = match roster {
            Roster::Encounter => ("roster-side", "Other side for Side"),
            Roster::Group => ("changes-side", "Other side for Changed side"),
        };
        shell.click(&format!("id:{side}:{key}"));
        shell.type_in("Other…", "cultists of Varra");
        shell.scroll_into_view(field);
        let typed = shell.expect_unclipped(field);
        // The fold heading spans the full width of this form.
        let form = shell.expect_bounds(&format!("id:changes-more:{key}"), "the open row");
        assert!(
            typed.size.width >= px(159.) && (typed.right() - form.right()).abs() <= px(1.),
            "the side should reach the edge of its form: {typed:?} in {form:?}"
        );
        shell.capture_layout(&format!("{name}-side"));
        shell.press("enter");
        let actual =
            shell.read_app(|app| app.encounters.row(&key).unwrap().side_now("").to_owned());
        assert_eq!(actual, "cultists of Varra");
        shell.click(notes);
        shell.press("ctrl-end enter enter");
        shell.capture_layout(&format!("{name}-notes"));
        let field = shell.expect_unclipped(notes);
        let (caret, scrolled) = shell.read_root_window(|root, window, cx| {
            let mut open = root.pages.encounters.notes.values();
            let note = open.find(|note| note.focused(window, cx)).unwrap();
            (note.drawn_caret(cx).unwrap(), note.scroll(cx).offset().y)
        });
        assert_eq!(scrolled, px(0.), "the words before the caret stay in view");
        assert!(field.contains(&caret.origin) && field.contains(&caret.bottom_right()));

        let long = if roster == Roster::Group {
            shell.click("Done with changes");
            Some(long_roster_note(shell, roster))
        } else {
            None
        };
        (plain, lookup, long)
    });
    let plain = views.map(|view| view.0);
    let lookup = views.map(|view| view.1);
    if roster == Roster::Group {
        check_long_notes(views.map(|view| view.2.unwrap()));
    }
    for (stage, views) in [(name, &plain), (lookup_name.as_str(), &lookup)] {
        let height = |view: &View| view.notes.size.height;
        let width = |view: &View| view.notes.size.width;
        // Beside a stat block the rows and the notes share one column until both have their width.
        let wider = width(&views.desktop) >= width(&views.compact)
            && width(&views.compact) >= width(&views.narrow)
            && width(&views.full_4k) >= width(&views.tall)
            && height(&views.desktop) >= height(&views.narrow)
            && views.full_4k.notes.top() < views.compact.notes.top();
        let taller = views.desktop.adds > views.compact.adds
            && height(&views.compact) > height(&views.minimum)
            && height(&views.tall) > height(&views.desktop)
            && views.tall.adds > views.desktop.adds
            && views.full_4k.adds >= views.tall.adds;
        assert!(
            wider && taller,
            "{stage}: a line of the notes is not shorter at 1200 than at 960 px, at 1920 than at 1200 or at 3840 than at 1920, where they stand beside the rows ({wider}), taller shows more notes and Add buttons ({taller}): {views:?}"
        );
    }
    assert!(
        plain.minimum.adds > 0 && plain.narrow.adds > plain.minimum.adds,
        "{plain:?}"
    );
    assert_eq!(
        (lookup.minimum.adds, lookup.narrow.adds, lookup.compact.adds),
        (0, 0, 0)
    );
}

/// A long note on a two-row roster must leave the other controls in view
/// whenever they fit with a short note.
#[derive(Clone, Copy, Debug)]
struct LongNote {
    short_scroll: gpui::Pixels,
    long_scroll: gpui::Pixels,
    height: gpui::Pixels,
}

fn long_roster_note(shell: &mut Shell, roster: Roster) -> LongNote {
    let (notes, capture) = match roster {
        Roster::Encounter => ("Read-aloud and notes", "encounter-short-roster"),
        Roster::Group => ("Group notes", "group-short-roster"),
    };
    shell.settle();
    let column = shell.read(|root| root.pages.encounters.roster_scroll.clone());
    let short_scroll = column.max_offset().y;
    let lines = (1..=30)
        .map(|n| format!("Watch {n}. Hold the bridge."))
        .collect::<Vec<_>>();
    shell.replace_in(notes, &lines.join("\n"));
    shell.press("ctrl-end");
    shell.capture_layout(capture);
    let long_scroll = column.max_offset().y;
    let height = shell.expect_unclipped(notes).size.height;
    if roster == Roster::Encounter && long_scroll == px(0.) {
        shell.expect_unclipped("Keep in Ready when played");
    }
    LongNote {
        short_scroll,
        long_scroll,
        height,
    }
}

fn check_long_notes(views: crate::gui::harness::Layout<LongNote>) {
    assert_eq!(views.compact.short_scroll, px(0.), "the short roster fits");
    for view in [
        views.compact,
        views.minimum,
        views.narrow,
        views.desktop,
        views.tall,
        views.full_4k,
    ] {
        if view.short_scroll == px(0.) {
            assert_eq!(
                view.long_scroll,
                px(0.),
                "long notes added a roster scroll: {views:?}"
            );
        }
    }
    assert!(
        views.compact.height < views.desktop.height && views.desktop.height < views.tall.height,
        "{views:?}"
    );
}

/// Compare a creature without losing the roster or typing the search again.
#[test]
fn creature_finder_layout() {
    const SEARCH: &str = "Find a creature or party member";
    let sizes = crate::gui::harness::layouts("creature-finder", Seed::Campaign, |shell| {
        ready(shell);
        shell.type_in("New encounter", "Watchtower siege");
        for name in ["Guard", "Wolf"] {
            shell.replace_in(SEARCH, name);
            shell.click(&format!("Add {name}"));
        }
        shell.click("Clear creature search");
        let long = long_roster_note(shell, Roster::Encounter);
        shell.press("ctrl-home");
        shell.replace_in(
            "Read-aloud and notes",
            concat!(
                "The tower leans over the river.\nA bell tolls twice.\n",
                "The gate is open.\nFresh tracks lead inside.\n",
                "The bridge is slippery.\nA scout waits by the door.\n",
                "The archers have cover.\nThe stairs are rotten.\n",
                "The key hangs on a nail.\nThe roof is open to the sky.\n",
                "The captain knows the password.\nThe ferryman can help."
            ),
        );
        for name in ["Scout", "Bandit", "Goblin Boss", "Goblin Minion"] {
            shell.replace_in(SEARCH, name);
            shell.click(&format!("Add {name}"));
        }
        shell.click("Clear creature search");
        // The party has no stat block. Its list starts where the creatures did.
        let before = shell.expect_unclipped(SEARCH);
        shell.click("id:participant-party");
        let now = shell.expect_unclipped("Find a party member");
        assert_eq!(now.left(), before.left(), "the column stays in its place");
        shell.capture_layout("creature-finder-party");
        nearby(
            shell,
            "Matching party members",
            "Brannoch Vale",
            "Remove Brannoch Vale from roster",
        );
        let party = shell.expect_unclipped("Matching party members").size;
        shell.click("id:participant-creatures");
        let adds = shell.whole_rows("add:");
        shell.replace_in(SEARCH, "goblin");
        shell.settle();
        let wide = shell.size().width >= px(1920.);
        let pinned = shell.expect_unclipped("Pinned difficulty");
        let search = shell.expect_unclipped(SEARCH);
        shell.capture_layout("creature-finder");
        let notes = "Read-aloud and notes";
        let (field, mask) = Query::from(notes).control();
        // Compare the part the DM can read while searching. The whole field can
        // now hold the passage even when the roster itself has to scroll.
        let height = field.intersect(&mask).size.height;
        let (roster, note) = shell.read(|root| {
            let key = root.app.encounters.open.draft.as_ref().unwrap().key;
            let page = &root.pages.encounters;
            (page.roster_scroll.clone(), page.notes[&key].clone())
        });
        let scroll = shell.inspect(|cx| note.scroll(cx));
        assert_eq!(
            scroll.offset().y,
            px(0.),
            "the start of the note stays in view"
        );
        if wide {
            use crate::gui::theme::{S, Type, TypeFace as _};
            let field = shell.expect_unclipped(notes);
            let keep = shell.expect_unclipped("Keep in Ready when played");
            assert!(field.bottom() <= keep.top());
            assert!(
                height >= Type::Prose.line_px() * 12. + S,
                "all twelve lines fit above Fight options: {field:?}, {keep:?}"
            );
        }
        let before = roster.offset();
        if field.bottom() > mask.bottom() {
            shell.scroll(
                roster.bounds().center(),
                gpui::ScrollDelta::Pixels(gpui::point(px(0.), -roster.max_offset().y)),
                Default::default(),
            );
        }
        let whole = shell.expect_unclipped(notes);
        assert_eq!(scroll.offset().y, px(0.), "only the roster has moved");
        shell.read_root_window(|root, _, cx| {
            use crate::gui::theme::{Type, TypeFace as _};
            let draft = root.app.encounters.open.draft.as_ref().unwrap();
            let words = draft.notes.as_str();
            for line in ["The tower leans over the river.", "The ferryman can help."] {
                let at = words.find(line).unwrap() + 2;
                // The text area draws the open paragraph. Markdown draws the rest.
                let point = note
                    .bounds_at(at, cx)
                    .map(|bounds| bounds.origin)
                    .or_else(|| note.drawn_point(at, cx))
                    .unwrap_or_else(|| panic!("{line} is not drawn"));
                assert!(
                    whole.contains(&point) && point.y + Type::Prose.line_px() <= whole.bottom(),
                    "{line} at {point:?} outside the field {whole:?}"
                );
            }
        });
        shell.capture_layout("creature-finder-notes");
        roster.set_offset(before);
        shell.settle();
        let bar = shell.expect_unclipped("Window results");
        for name in [
            "Encounter name",
            "Save encounter",
            SEARCH,
            "Add Goblin Minion",
            "Add loot to the encounter",
            "Read-aloud and notes",
            "Keep in Ready when played",
        ] {
            let (control, mask) = Query::from(name).control();
            let visible = control.intersect(&mask);
            assert!(!bar.intersects(&visible), "{bar:?} over {name} {visible:?}");
        }
        let save = shell.expect_unclipped("Save encounter");
        assert!(bar.top() > save.bottom() && bar.bottom() < pinned.top());
        shell.expect_contains("1 in roster");
        let preview = shell.expect_text("After add · XP 450 · Low".into());
        let mark = shell.expect_unclipped("Marked creature");
        assert!(preview.bottom() < mark.bottom() && preview.right() < mark.right());
        shell.expect_contains("Small fey");
        let title = "Stat block for Goblin Minion";
        let origin = wide.then(|| shell.expect_unclipped(title).origin);
        if let Some(origin) = origin {
            assert!(origin.x > search.right());
        } else {
            shell.expect_no_target(title, "results wait for a press");
        }
        let first_label = |shell: &mut Shell| {
            shell
                .expect_unclipped(Query::child("encounter-results", "row-0", "label:Add"))
                .left()
        };
        let marked = first_label(shell);
        shell.press("down");
        shell.expect_contains("After add · XP 475");
        let unmarked = first_label(shell);
        if let Some(origin) = origin {
            assert_eq!(
                shell
                    .expect_unclipped("Stat block for Goblin Warrior")
                    .origin,
                origin
            );
            shell.type_then_press_unsettled("", "down up up enter");
            let added = shell.roster_lines().pop().unwrap();
            assert_eq!((added.name.as_str(), added.count), ("Goblin Minion", 2));
            assert_eq!(shell.expect_unclipped(title).origin, origin);
            shell.expect_contains("After add · XP 475");
            assert!(roster_difficulty(shell).contains("450"));
            shell.press("enter enter");
        } else {
            shell.expect_unclipped(SEARCH);
            shell.click(Query::child("encounter-results", "row-0", "Goblin Minion"));
            shell.expect_unclipped(title);
            shell.expect_unclipped("Results");
            assert_eq!(shell.expect_unclipped("Pinned difficulty"), pinned);
            shell.capture_layout("creature-finder-read");
            shell.press("escape");
            shell.expect_target(SEARCH, "Escape from Results closes only the reader");
            shell.click(Query::child("encounter-results", "row-0", "Goblin Minion"));
            let name = shell.bounds(title).unwrap().center();
            shell.click_at(name);
            shell.press("escape");
            shell.expect_target(SEARCH, "Escape closes the stat block");
            shell.expect_unclipped(SEARCH);
            shell.press("ctrl-a ctrl-c");
            shell.expect_clipboard("goblin", "Escape returns the search and keyboard");
            shell.press("up enter enter enter");
        }
        shell.expect_contains("4 in roster");
        let minion = shell.roster_lines().pop().unwrap();
        assert_eq!((minion.name.as_str(), minion.count), ("Goblin Minion", 4));
        shell.press("ctrl-a ctrl-c");
        shell.expect_clipboard("goblin", "Enter keeps the search active");
        if shell.size() == size(px(960.), px(640.)) {
            // A repeat adds the count to the result.
            let repeated = shell.expect_unclipped("Window results");
            let loot = shell.expect_unclipped("Add loot to the encounter");
            assert!(
                !repeated.intersects(&loot),
                "{repeated:?} over loot {loot:?}"
            );
        }
        {
            let type_button = shell.expect_unclipped("Filter by Type");
            shell.click("Filter by CR");
            shell.expect_unclipped("Filter CR 1");
            shell.expect_unclipped("Fits the party");
            shell.capture_layout("creature-finder-cr");
            shell.click("Fits the party");
            let most = shell.read_app(|app| app.encounters.rating_that_fits());
            assert!(most.is_some());
            let filter = shell.read(|root| root.ctx.get(super::finder::FILTER).unwrap());
            assert_eq!(filter.challenge, (None, most));
            shell.click("Filter CR 1");
            shell.press("escape");
            shell.expect_unclipped("Remove filter CR 1");
            assert_eq!(
                (unmarked, shell.expect_unclipped("Filter by Type")),
                (marked, type_button),
                "moving the mark and counting CR must keep the Add label and Type button in place"
            );
            shell.click("Filter by Type");
            shell.expect_words("Catalogue counts ignore search and filters.");
            shell.expect_unclipped("Filter Type: Fey");
            shell.capture_layout("creature-finder-type");
            shell.click("Filter Type: Fey");
            shell.press("escape");
            shell.expect_unclipped("Remove filter Type: Fey");
            shell.expect_unclipped("Add Goblin Boss");
            shell.expect_no_target("Add Goblin Minion", "CR excludes the minion");
            shell.click("Clear filters");
            assert_eq!(
                shell.expect_unclipped("Filter by Type"),
                type_button,
                "clearing CR and Type moved Type"
            );
            shell.expect_unclipped("Add Goblin Minion");
            // The button stands lower than in the Library, so the menu has less room.
            shell.click("Filter creatures");
            let menu = gpui::ElementId::from((gpui::ElementId::from("creature-filter"), "menu"));
            let fact = |name| Query::under(menu.clone(), name);
            for name in ["Size", "Alignment", "Movement"] {
                shell.click(fact(name));
            }
            shell.expect_words("Catalogue counts ignore search and filters.");
            let frame = shell
                .read_window(crate::gui::kit::menu::layer_scroll)
                .unwrap();
            assert_eq!(frame.max_offset().y, px(0.), "the frame hides nothing");
            shell.capture_layout("creature-finder-filter");
            let at = shell.expect_bounds(fact("Alignment"), "in view").center();
            let down = gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-2000.)));
            shell.scroll(at, down, gpui::Modifiers::default());
            shell.expect_unclipped(fact("Vulnerabilities"));
            shell.capture_layout("creature-finder-filter-end");
            shell.click("Filter creatures");
        }
        shell.replace_in(SEARCH, "zzzzzzzzzzzzzz");
        shell.expect_no_target(title, "no block for an empty search result");
        shell.click(&format!("id:roster-read:{}", minion.key));
        shell.expect_unclipped(title);
        shell.click("Results");
        shell.press("ctrl-a ctrl-c");
        shell.expect_clipboard("zzzzzzzzzzzzzz", "the roster leaves the query in place");
        if shell.size() == size(px(1200.), px(800.)) {
            shell.replace_in(SEARCH, "goblin");
            let before = roster_difficulty(shell);
            shell.press("down enter");
            assert_ne!(roster_difficulty(shell), before);
            let after = shell.roster_lines().pop().unwrap();
            assert_eq!(after.name, "Goblin Warrior");
            shell.click("Undo add Goblin Warrior");
            assert_eq!(roster_difficulty(shell), before);
            assert!(!shell.roster_lines().iter().any(|row| row.key == after.key));
            assert_eq!(
                shell.read_app(|app| app.encounters.search.clone()),
                "goblin"
            );
            shell.click(SEARCH);
            shell.press("enter");
            assert_eq!(shell.roster_lines().pop().unwrap().name, "Goblin Warrior");
            shell.click("Undo add Goblin Warrior");
            shell.click(Query::child("encounter-results", "row-0", "Goblin Minion"));
            let heading = shell.expect_unclipped(title);
            let edge = |x| gpui::point(x, heading.top() + px(14.));
            shell.drag(
                edge(heading.left() + px(1.)),
                edge(heading.right() - px(1.)),
            );
            shell.press("ctrl-c");
            shell.expect_clipboard("Goblin Minion", "the stat block owns the selection");
            shell.expect_focus("id:finder-back");
            shell.press("escape");
            shell.expect_unclipped(SEARCH);
            shell.click(Query::child("encounter-results", "row-0", "Goblin Minion"));
            shell.click("Add Goblin Minion from stat block");
            assert_eq!(shell.roster_lines().last().unwrap().count, 5);
            shell.press("ctrl-a ctrl-c");
            shell.expect_clipboard("goblin", "Add returns to the search");
            // A book creature with no rating comes after the others of its match.
            shell.replace_in(SEARCH, "undead");
            shell.expect_unclipped("Add Ghast");
            shell.expect_no_target("Add Avatar of Death", "it has no rating");
            shell.replace_in(SEARCH, "avatar of death");
            shell.expect_unclipped("Add Avatar of Death");
            assert!(shell.has_text(|words| words.contains("HP not set")));
        } else {
            shell.replace_in(SEARCH, "goblin minion");
            shell.press("enter");
            assert_eq!(shell.roster_lines().last().unwrap().count, 5);
        }
        // A number before the name is the count, including after opening the stat block.
        shell.replace_in(SEARCH, "6 goblin minion");
        shell.expect_unclipped("Add 6 Goblin Minion");
        shell.expect_text("6 ×".into());
        shell.expect_contains("After add · XP 675");
        shell.capture_layout("creature-finder-count");
        if wide {
            shell.expect_unclipped(title);
            shell.click("Add 6 Goblin Minion");
        } else {
            shell.click(Query::child("encounter-results", "row-0", "Goblin Minion"));
            shell.expect_contains("After add · XP 675");
            shell.expect_unclipped("Add 6 Goblin Minion from stat block");
            shell.expect_text("6 ×".into());
            shell.capture_layout("creature-finder-count-read");
            shell.click("Add 6 Goblin Minion from stat block");
        }
        assert_eq!(shell.roster_lines().last().unwrap().count, 11);
        assert!(roster_difficulty(shell).contains("675"));
        shell.click("Undo add Goblin Minion");
        assert_eq!(shell.roster_lines().last().unwrap().count, 5);
        shell.click(SEARCH);
        shell.press("enter");
        assert_eq!(shell.roster_lines().last().unwrap().count, 11);
        shell.click("Undo add Goblin Minion");
        assert_eq!(shell.roster_lines().last().unwrap().count, 5);
        if shell.size() == size(px(960.), px(640.)) {
            shell.right_click("Add 6 Goblin Minion");
            shell.expect_unclipped(Query::menu("Add 6"));
            shell.expect_unclipped(Query::menu("Add 6 as a separate row"));
            shell.capture_layout("creature-finder-count-menu");
            shell.click(Query::menu("Add 6 as a separate row"));
            let rows = shell.roster_lines();
            assert_eq!(rows.last().unwrap().count, 6);
            assert_eq!(rows[rows.len() - 2].count, 5);
            shell.click("Undo add Goblin Minion");
            assert_eq!(shell.roster_lines().last().unwrap().count, 5);
        }
        if shell.size() == size(px(1920.), px(1080.)) {
            shell.replace_in(SEARCH, "goblin");
            shell.click(Query::child("encounter-results", "row-1", "Goblin Warrior"));
            shell.press("enter");
            assert_eq!(shell.roster_lines().last().unwrap().name, "Goblin Warrior");
            shell.replace_in(SEARCH, "dragon");
            let found = shell.update_app(|app| {
                app.encounters
                    .results(Roster::Encounter, &Default::default())
            });
            let name = &found.rows.get(found.rows.len() - 1).unwrap().name;
            let add = format!("Add {name}");
            shell.expect_no_target(&add, "the last dragon starts out of view");
            let list = shell.expect_unclipped("Results");
            shell.scroll(
                list.center(),
                gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-6000.))),
                Default::default(),
            );
            shell.settle();
            shell.expect_unclipped(&add);
            shell.click(&add);
            shell.expect_unclipped(&format!("Stat block for {name}"));
            shell.press("enter");
            let twice = shell.roster_lines().pop().unwrap();
            assert_eq!((&twice.name, twice.count), (name, 2));

            let notes = "Read-aloud and notes";
            shell.replace_in(notes, &"Hold the bridge.\n".repeat(40));
            shell.press("ctrl-end");
            let place = |shell: &mut Shell| {
                shell.read_root_window(|root, window, cx| {
                    let key = root.app.encounters.open.draft.as_ref().unwrap().key;
                    let note = &root.pages.encounters.notes[&key];
                    assert!(note.focused(window, cx));
                    (note.caret(cx), note.scroll(cx).offset().y)
                })
            };
            let before = place(shell);
            assert!(before.1 < px(0.));
            // Beside the rows, then under them.
            for (window, width) in [(2560., None), (1920., Some(640.)), (1920., None)] {
                shell.resize(window, 1080.);
                shell.update(|_, _, cx| {
                    crate::gui::kit::edge::set_column_width(
                        crate::gui::kit::edge::ADD.key(),
                        width,
                        cx,
                    );
                    cx.notify();
                });
                assert_eq!(shell.has_target("Roster column"), window > 1920.);
                assert_eq!(place(shell).0, before.0);
                assert!(place(shell).1 < px(0.), "the editor stays scrolled");
                if width.is_some() {
                    shell.replace_in(SEARCH, "goblin");
                    shell.click(Query::child("encounter-results", "row-0", "Goblin Minion"));
                    shell.expect_unclipped("Results");
                    shell.click(notes);
                    shell.press("ctrl-end");
                    assert_eq!(place(shell).0, before.0);
                }
            }
            for in_notes in [true, false] {
                shell.resize(1200., 800.);
                shell.click(Query::child("encounter-results", "row-0", "Goblin Minion"));
                shell.expect_unclipped("id:finder-back");
                shell.expect_no_target(SEARCH, "the explicit reader replaces the results");
                if in_notes {
                    shell.click(notes);
                    shell.press("ctrl-end");
                }
                shell.resize(1920., 1080.);
                shell.expect_unclipped(SEARCH);
                shell.expect_unclipped(title);
                if in_notes {
                    assert_eq!(place(shell).0, before.0);
                } else {
                    shell.press("ctrl-a ctrl-c");
                    shell.expect_clipboard("goblin", "the search takes over from Results");
                }
            }
        }
        (adds, search.size.width, party, height, long)
    });
    check_long_notes(sizes.map(|view| view.4));
    assert!(sizes.compact.3 < sizes.desktop.3);
    assert!(sizes.desktop.3 <= sizes.tall.3 && sizes.tall.3 <= sizes.full_4k.3);
    assert!(
        sizes.minimum.2.height < sizes.narrow.2.height
            && sizes.desktop.2.height < sizes.tall.2.height
    );
    assert!(
        sizes.compact.2.width < sizes.desktop.2.width
            && sizes.desktop.2.width <= sizes.full_4k.2.width
    );
    assert!(sizes.minimum.0 < sizes.narrow.0 && sizes.desktop.0 < sizes.tall.0);
    assert!(sizes.minimum.1 < sizes.compact.1 && sizes.desktop.1 < sizes.full_4k.1);
}

/// Each larger window shows more of the encounter, also beside Lookup.
#[test]
fn encounter_editor_layout() {
    editor_layout("encounter-editor", Roster::Encounter);
}

/// The form shows which of two like rows gets the copy, and asks when that row is gone.
#[test]
fn encounter_copy_layout() {
    let menu = "id:roster-menu:actor_cultist_2-button";
    let sizes = crate::gui::harness::layout(
        "encounter-copy",
        Seed::Campaign,
        |shell| {
            ready(shell);
            open_encounter(shell, "Shrine of Cinders");
            shell.click_through(&[
                "id:roster-count:actor_cultist_2-more",
                menu,
                "Make it yours",
            ]);
        },
        |shell| {
            let column = format!("column {}", crate::gui::kit::edge::ADD.key());
            let pane = shell.expect_unclipped(&column);
            shell.expect_unclipped("Save creature");
            shell.expect_unclipped("id:roster-count:actor_cultist_2-more");
            assert!(shown(shell, "Copy goes here"));
            shell.click_through(&[menu, "Remove"]);
            shell.expect_unclipped("Use a new row");
            shell.expect_words("Choose a row for this copy first.");
            let taken = shell.note("Ember Cultist copy.md");
            let copy = shell.note("Ember Cultist copy 2.md");
            std::fs::write(&taken, "Outside words.").unwrap();
            shell.click_through(&["Use a new row", "Save creature"]);
            shell.expect_contains("Save again to use Ember Cultist copy 2.md.");
            shell.expect_unclipped("Save creature");
            assert_eq!(shell.expect_unclipped(&column).size, pane.size);
            assert!(!copy.exists());
            shell.capture_layout("encounter-copy-taken");
            shell.replace_in("Hit points", "62");
            shell.expect_words("Save creature will create Ember Cultist copy 2.md.");
            shell.click("Save creature");
            assert_eq!(std::fs::read_to_string(taken).unwrap(), "Outside words.");
            let row = shell.roster_lines().pop().unwrap();
            assert_eq!(row.name, "Ember Cultist copy");
            shell.click_through(&[
                &format!("id:roster-menu:{}-button", row.key),
                "Edit creature",
            ]);
            shell.replace_in("Hit points", "77");
            let outside = std::fs::read_to_string(&copy).unwrap() + "\nThe gate opens.\n";
            std::fs::write(&copy, &outside).unwrap();
            shell.click("Save creature");
            shell.expect_contains("Hit points in Ember Cultist copy 2.md");
            let draft = shell.read_app(|app| app.encounters.creature_disk().unwrap().draft);
            assert!(draft.ends_with("The gate opens.\n"));
            let entry = splat_content::content::Entry::parse("copy.md", &draft).unwrap();
            assert_eq!(entry.stat("max_hp"), Some(77));
            shell.scroll_into_view("Overwrite with my draft");
            shell.expect_unclipped("Overwrite with my draft");
            assert_eq!(shell.expect_unclipped(&column).size, pane.size);
            shell.capture_layout("encounter-creature-review");
            shell.click("Overwrite with my draft");
            shell.expect_unclipped(Query::menu("Replace file"));
            shell.capture_layout("encounter-creature-confirm");
            shell.press("enter");
            assert_eq!(std::fs::read_to_string(&copy).unwrap(), outside);
            shell.click_through(&["Overwrite with my draft", "Replace file"]);
            assert!(!shell.creature_open());
            assert_eq!(std::fs::read_to_string(&copy).unwrap(), draft);
            pane.size
        },
    );
    assert!(sizes.desktop.width > sizes.compact.width);
    assert!(sizes.narrow.height > sizes.minimum.height);
    assert!(sizes.tall.height > sizes.desktop.height);
    assert_eq!(
        sizes.tall.width, sizes.full_4k.width,
        "the pane stops at the reading measure"
    );
}

/// Each larger window shows more of the group.
#[test]
fn group_editor_layout() {
    editor_layout("group-editor", Roster::Group);
}

/// In the smallest editor the roster and the finder take turns, and Ctrl+S saves the form in
/// view. A width that the DM drags stays.
#[test]
fn the_narrow_editor_takes_turns_and_a_dragged_width_is_kept() {
    let mut shell = Shell::sized("column-resize", Seed::Campaign, 900.0, 640.0);
    ready(&mut shell);
    open_encounter(&mut shell, "");
    let add = shell.target_starting("Add participants");
    shell.click("Encounter name");
    shell.press("enter");
    shell.type_text("Wolf");
    shell.press("ctrl-a ctrl-c");
    assert_eq!(shell.clipboard_text().as_deref(), Some("Wolf"));
    shell.press("backspace");
    shell.click(&add);
    shell.expect_bounds(
        "Find a creature or party member",
        "the Add tab shows the search",
    );
    shell.type_in("New creature", "Mist Cat");
    expect_save_key(&mut shell, "Save creature");
    shell.click_starting("Roster ");
    assert!(
        !shown(&mut shell, "Ctrl+S"),
        "the roster cannot claim the creature's shortcut"
    );
    shell.replace_in("Encounter name", "Moonlit bridge");
    expect_save_key(&mut shell, "Save encounter");
    let notes = walk_md(&shell.campaign().path).len();
    shell.press("ctrl-s");
    assert!(!shell.encounter_dirty(),);
    assert!(shell.read_app(|app| app.encounters.creature_dirty()));
    assert_eq!(
        walk_md(&shell.campaign().path).len(),
        notes,
        "the hidden creature was not created"
    );
    shell.click("This creature");
    expect_save_key(&mut shell, "Save creature");
    let mut shell = Shell::new("column-resize", Seed::Campaign);
    ready(&mut shell);
    let column = crate::gui::kit::edge::ADD.key();
    shell.update(|_, _, cx| crate::gui::kit::edge::set_column_width(column, Some(360.0), cx));
    open_encounter(&mut shell, "");
    let search = shell.bounds("Find a creature or party member").unwrap();
    assert!(
        search.size.width < px(360.0),
        "the search fits the kept width: {search:?}"
    );
    let kept = shell.inspect(|cx| crate::gui::kit::edge::column_width(column, cx));
    assert_eq!(kept, Some(360.0));
}

/// Read the folder again, as `Try again` beside a fault does.
fn reload(shell: &mut Shell) {
    shell.update_app(|app| app.encounters.reload());
    ready(shell);
}

/// A number that does not read is kept as typed, and nothing saves or starts with it.
#[test]
fn unfinished_roster_numbers_wait_for_correction() {
    let mut shell = Shell::new("roster-numbers", Seed::Campaign);
    ready(&mut shell);
    open_encounter(&mut shell, "Shrine of Cinders");
    let path = shell.note("Encounters/Shrine of Cinders.md");
    let text = || std::fs::read_to_string(&path).unwrap();
    let count = "id:roster-count:actor_cultist_2-well";
    shell.replace_in(count, "4");
    let four = roster_difficulty(&mut shell);
    shell.click("Encounter name");
    shell.type_in(count, "1");
    assert_eq!(
        shell.read_app(|app| app.encounters.row("actor_cultist_2").unwrap().number()),
        1
    );
    assert_ne!(roster_difficulty(&mut shell), four);
    shell.replace_in(count, "4");
    shell.press("ctrl-s");
    let outside = text().replace("| 4 |", "| 5 |");
    splat_campaign::file_batch::outside::write(&path, outside.as_bytes()).unwrap();
    shell.update_and_notify(|root| root.app.encounters.reload());
    shell.settle();
    shell.press("ctrl-a ctrl-c tab");
    assert!(
        shell.clipboard_text().as_deref() == Some("5") && !shell.encounter_dirty(),
        "blur cannot submit a count from before the refresh"
    );
    let original = text();
    let hp = "id:roster-number:hp:actor_cultist_2-well";
    let temp = "id:roster-number:temporary_hp:actor_cultist_2-well";
    let edit = "id:roster-edit:actor_cultist_2";
    let before = roster_difficulty(&mut shell);
    shell.replace_in(count, "10");
    assert_ne!(roster_difficulty(&mut shell), before, "typing updates XP");
    let place = shell.expect_unclipped(count);
    shell.type_then_press_unsettled("1", "ctrl-s");
    shell.settle();
    assert_eq!(
        shell.expect_unclipped(count),
        place,
        "the bad count stays put"
    );
    shell.expect_unclipped("Show the row");
    shell.capture("roster-numbers__count-error__1200x800");
    shell.click("id:roster-menu:actor_cultist_2-button");
    for action in ["Change one", "Duplicate"] {
        let item = shell.expect_unclipped(Query::menu(action));
        assert!(
            shell.texts().iter().any(|(text, at)| {
                text == "Correct the count first." && item.contains(&at.center())
            }),
            "{action} explains the unfinished count"
        );
    }
    shell.capture_step("roster-numbers__blocked-copy");
    shell.press("escape");
    assert!(shell.read_app(|app| app.encounters.start_button().unwrap().blocked().is_some()));
    assert!(text() == original, "roster saved a prefix");
    shell.click("id:encounter-start");
    assert!(
        !shell.read_app(|app| app.encounters.has_run()),
        "started with a rejected count"
    );
    shell.replace_in(count, "10");
    shell.click_through(&[edit, "More changes", "id:roster-value:hp:actor_cultist_2"]);
    shell.replace_in(hp, "7-");
    shell.click_through(&["Done with changes", "Save encounter"]);
    assert!(text() == original, "saved unfinished starting HP");
    shell.click("id:roster-menu:actor_cultist_2-button");
    for action in ["Change one", "Duplicate"] {
        let item = shell.expect_unclipped(Query::menu(action));
        assert!(
            shell.texts().iter().any(|(text, at)| {
                text == "Correct Starting HP first." && item.contains(&at.center())
            }),
            "{action} names the rejected number"
        );
    }
    shell.press("escape");
    shell = shell.reopen("roster-numbers");
    ready(&mut shell);
    shell.click(edit);
    shell.click(hp);
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard("7-", "reopen keeps starting HP");
    shell.type_text("7");
    shell.click_starting("More changes");
    shell.click_starting("id:changes-how:Maximum HP:");
    shell.click(Query::menu("Set to"));
    shell.expect_focus("Maximum HP: value");
    shell.type_text("5");
    shell.expect_contains("starting HP 7 is above the changed maximum of 5");
    shell.expect_target(hp, "the new conflict opened the fold");
    shell.click_starting("More changes");
    shell.click("Show the row");
    shell.expect_unclipped(hp);
    shell.click_starting("id:changes-how:Maximum HP:");
    shell.click(Query::menu("Same"));
    shell.click("id:roster-value:temporary_hp:actor_cultist_2");
    shell.replace_in(temp, "3-");
    shell.click_starting("More changes");
    shell.click("Show the row");
    shell.expect_bounds(temp, "Show the row reveals the unfinished number");
    shell.click("id:encounter-start");
    assert!(
        !shell.read_app(|app| app.encounters.has_run()),
        "started with unfinished temporary HP"
    );
    shell.replace_in(temp, "0");
    shell.click("id:encounter-start");
    let rivals = shell.read_run(|run| {
        run.state()
            .participants
            .iter()
            .filter(|p| p.key.starts_with("actor_cultist_2"))
            .map(|p| (p.hp(), p.temporary_hp))
            .collect::<Vec<_>>()
    });
    assert_eq!(
        rivals,
        vec![(Some(7), 0); 10],
        "a fresh fight reads the corrected roster"
    );
}

#[test]
fn a_missing_package_keeps_the_rejected_count_after_reopening() {
    let name = "roster-unavailable";
    let mut shell = Shell::new(name, Seed::Campaign);
    let package = crate::gui::pages::library::tests::package_folder(&mut shell);
    ready(&mut shell);
    open_encounter(&mut shell, "Shrine of Cinders");
    let count = "id:roster-count:actor_cultist_2-well";
    let dozen = "id:roster-count:actor_cultist_1-well";
    shell.replace_in(dozen, "12");
    shell.replace_in(count, "-");
    std::fs::rename(&package, package.with_file_name("away")).unwrap();
    let mut shell = shell.reopen(name);
    ready(&mut shell);
    assert!(shell.roster_lines().iter().any(|line| {
        line.key == "actor_cultist_2" && line.gone.is_some() && line.count_limit == 1
    }));
    shell.click("Show the row");
    shell.expect_focus(count);
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard("-", "recovery keeps the rejected count");
    shell.capture_step("roster-unavailable__recovered-count");
    shell.type_text("1");
    shell.expect_no_target(count, "the count has been corrected");
    assert!(shell.read_app(|app| app.encounters.typed("actor_cultist_2", "count").is_none()));

    let missing = |shell: &mut Shell| {
        shell
            .roster_lines()
            .into_iter()
            .find(|line| line.key == "actor_cultist_1" && line.gone.is_some())
            .expect("the other creature is also unavailable")
    };
    assert_eq!(missing(&mut shell).count, 12);
    shell.replace_in(dozen, "1");
    shell.expect_focus(dozen);
    assert_eq!(
        missing(&mut shell).count_limit,
        12,
        "the first digit keeps the original limit"
    );
    shell.type_text("2");
    assert_eq!(missing(&mut shell).count, 12);
    shell.press("tab");
    assert_eq!(missing(&mut shell).count, 12);
    assert!(shell.read_app(|app| app.encounters.typed("actor_cultist_1", "count").is_none()));
    shell.capture_step("roster-unavailable__two-digits");
}

#[test]
fn mixed_party_and_moving_group_layout() {
    let views = crate::gui::harness::layouts("encounter-mixed-party", Seed::OwnedGroups, |shell| {
        let (id, key, _) = open_shrine_reserve(shell);
        shell.update_and_notify(|root| {
            let page = &mut root.app.encounters;
            page.set_count("actor_cultist_2", &Ok(4));
            page.set_side("actor_cultist_2", "party");
        });
        shell.settle();
        shell.expect_unclipped("id:roster-party");
        shell.expect_words("Party · 5 characters · Levels 5–6 · 4 allies");
        shell.capture_layout("encounter-mixed-party");
        let allies = side_editor_choices(shell);
        shell.update_and_notify(|root| {
            let page = &mut root.app.encounters;
            page.set_owner(id, None);
            page.edit_group(id, |group| group.name = "Shrine Guard".into());
            page.set_default_side(&key, "Watch");
        });
        shell.settle();
        let owner = format!("id:group-belongs:{id}");
        shell.scroll_into_view(&owner);
        shell.expect_unclipped(&owner);
        shell.expect_words("Any encounter");
        shell.expect_unclipped("Undo move Shrine Guard");
        shell.capture_layout("encounter-moving-group");
        let moving = side_editor_choices(shell);
        shell.click("Undo move Shrine Guard");
        shell.expect_no_target(&owner, "the card is back in this encounter");
        assert!(shell.read_app(|app| {
            let page = &app.encounters;
            let group = page.group(id).unwrap();
            group.owner() == page.open_encounter()
                && group.name == "Shrine Guard"
                && group.more.side == "Watch"
                && page.row("actor_cultist_2").unwrap().number() == 4
        }));
        (allies, moving)
    });
    expect_more_choices(views.map(|v| v.0));
    expect_more_choices(views.map(|v| v.1));
}

#[test]
fn allied_creatures_keep_their_count_in_a_saved_fight() {
    let mut shell = Shell::new("roster-allies", Seed::Campaign);
    ready(&mut shell);
    open_encounter(&mut shell, "Shrine of Cinders");
    shell.replace_in("id:roster-count:actor_cultist_2-well", "3");
    shell.click("id:roster-edit:actor_cultist_2");
    shell.click_starting("id:roster-side:");
    shell.click(Query::menu("Party"));
    shell.click("id:roster-count:actor_cultist_2-more");
    shell.expect_words("Party · 5 characters · Levels 5–6 · 4 allies");
    shell.capture("roster-allies__01-allies__1200x800");
    shell.click_through(&["Done with changes", "Save encounter", "id:encounter-back"]);
    shell.click("Select Shrine of Cinders");
    shell.capture("roster-allies__02-saved-allies__1200x800");
    shell.click("Start fight for Shrine of Cinders");
    shell.capture("roster-allies__03-allies-in-setup__1200x800");
    let allies = shell.read_run(|run| {
        run.state()
            .participants
            .iter()
            .filter(|p| p.key.starts_with("actor_cultist_2") && p.side == "party")
            .count()
    });
    assert_eq!(allies, 4, "the fight has all four allies");
}

/// The open roster's difficulty, as its heading says it.
fn roster_difficulty(shell: &mut Shell) -> String {
    shell.read_app(|app| {
        let cost = app.encounters.difficulty();
        let (word, words) = cost.and_then(|cost| cost.of_roster()).unwrap_or_default();
        format!("{} {words}", word.unwrap_or_default())
    })
}

/// The stat block that Rook Ambry uses.
fn guard(campaign: &crate::persistence::Campaign) -> uuid::Uuid {
    let catalogue = crate::content_workspace::Catalogue::load(&[], Some(campaign)).unwrap();
    let mut entries = catalogue.entries.values().map(|entry| &entry.entry);
    let guard = entries.find(|entry| entry.kind == "creature" && entry.name == "Guard");
    guard.unwrap().id
}

/// Make the same encounter from the NPC search for both authoring and combat.
pub(crate) fn add_rook_to_new_encounter(shell: &mut Shell, name: &str) -> String {
    ready(shell);
    let campaign = shell.campaign();
    let guard = guard(&campaign);
    let text = splat_content::content::formats::fixture(
        "Rook.md",
        &format!(
            "splat_id: {}\nsplat_kind: world\nsplat_name: Rook Ambry\nsplat_world:\n  type: npc\n  creature: {{id: {guard}}}\n",
            crate::hermetic::new_uuid()
        ),
        "",
    ).unwrap();
    crate::test_support::write_note_fixture(&campaign.path, "NPCs/Rook Ambry.md", None, &text)
        .unwrap();
    reload(shell);
    shell.type_in("New encounter", name);
    shell.type_in("Find a creature or party member", "Rook Ambry");
    shell.expect_bounds(
        "NPC · as Guard",
        "the result shows which stat block the NPC uses",
    );
    shell.click("Add Rook Ambry");
    let names = shell.roster_names().expect("the encounter editor");
    assert_eq!(
        names
            .iter()
            .filter(|name| name.as_str() == "Rook Ambry")
            .count(),
        1,
        "{names:?}"
    );
    shell.expect_no_target("Add Rook Ambry", "the NPC is already in the roster");
    shell.expect_no_target("How many of Rook Ambry", "one turn for this person");
    text
}

#[test]
fn a_named_guard_links_only_to_the_world_note_the_dm_picks() {
    let mut shell = Shell::small("encounter-named-guard", Seed::Campaign);
    let campaign = shell.campaign();
    let guard = guard(&campaign);
    let ids = ["North", "South"].map(|file| {
        let id = splat::character::stable_id(&format!("visual:named-guard:{file}"));
        let path = format!("NPCs/{file}.md");
        let fields = format!("splat_id: {id}\nsplat_kind: world\nsplat_name: Rook\nsplat_world:\n  type: npc\n  creature: {{id: {guard}}}\n");
        let text = splat::content::formats::fixture(&path, &fields, "").unwrap();
        crate::test_support::write_note_fixture(&campaign.path, &path, None, &text).unwrap();
        id
    });
    empty_encounter(&mut shell, "Encounters/Watch.md");
    shell.focus_window_again();
    shell.expect_index();
    ready(&mut shell);
    open_encounter(&mut shell, "Watch");
    shell.update_and_notify(|root| {
        let page = &mut root.app.encounters;
        page.add_from_reader(guard, 1).unwrap();
        let key = page.rows(Table::Roster)[0].key.clone();
        page.change(&key, |values| {
            values.name = Some("Rook".into());
            values.note = Some("Wait at the gate.".into());
            values.armor_class = Some(Change::Set(17));
        });
    });
    shell.settle();
    shell.click_through(&["Save encounter", "id:encounter-back"]);
    open_encounter(&mut shell, "Watch");
    let original = shell.read_app(|app| app.encounters.rows(Table::Roster)[0].clone());
    let menu = format!("id:roster-menu:{}-button", original.key);
    shell.scroll_into_view(&menu);
    let row = shell.expect_unclipped("Facts of row 1");
    assert!(
        shell
            .drawn_in(row)
            .replace('\u{a0}', " ")
            .contains("No World link")
    );
    shell.click(&menu);
    let choices = ["North", "South"].map(|file| format!("Link to Rook · {file}.md in World"));
    for choice in &choices {
        shell.expect_unclipped(choice);
    }
    shell.capture_step("encounter-named-guard__link");
    shell.click(&choices[1]);
    let mut linked = original.clone();
    linked
        .extra
        .insert("npc_id".into(), ids[1].to_string().into());
    assert_eq!(
        shell.read_app(|app| app.encounters.rows(Table::Roster)[0].clone()),
        linked
    );
    shell.expect_no_target("How many of Rook · South.md", "one turn per person");
    shell.click("Undo link to Rook · South.md");
    assert_eq!(
        shell.read_app(|app| app.encounters.rows(Table::Roster)[0].clone()),
        original
    );
    shell.click_through(&[&menu, &choices[0], "Save encounter", "id:encounter-back"]);
    open_encounter(&mut shell, "Watch");
    let person =
        shell.read_app(|app| app.encounters.rows(Table::Roster)[0].extra["npc_id"].clone());
    assert_eq!(person, ids[0].to_string());

    // Only Undo still needs the link once Watch has gone. The DM can delete North next.
    shell.click("id:encounter-back");
    let watch = campaign.path.join("Encounters/Watch.md");
    let north = campaign.path.join("NPCs/North.md");
    let south = campaign.path.join("NPCs/South.md");
    let roster = std::fs::read(&watch).unwrap();
    let linked = std::fs::read(&north).unwrap();
    let other = std::fs::read(&south).unwrap();
    shell.click_starting("id:menu:Encounters/Watch.md");
    shell.click("Delete encounter");
    shell.settle();
    assert!(!watch.exists());
    assert_eq!(std::fs::read(&north).unwrap(), linked);
    assert_eq!(std::fs::read(&south).unwrap(), other);
    let undo = "Undo delete encounter Watch";
    let held = shell
        .read_app(|app| app.encounters.draft_uses_creature(ids[0]))
        .expect("Undo must still know which NPC the roster uses");
    assert!(held.contains(undo), "{held}");

    shell.show_page(Page::World);
    shell.open_note(ids[0]);
    shell.click(&format!("id:world-note-{}", ids[0].as_u128() as u64));
    shell.press("delete");
    shell.settle();
    assert!(!north.exists(), "an Undo alone must not block Delete");
    assert!(!watch.exists());
    assert_eq!(std::fs::read(&south).unwrap(), other);

    shell.press("ctrl-z");
    shell.settle();
    assert_eq!(std::fs::read(&north).unwrap(), linked);
    assert!(!watch.exists());
    assert_eq!(std::fs::read(&south).unwrap(), other);
    ready(&mut shell);
    undo_recent(&mut shell, undo);
    shell.settle();
    assert_eq!(std::fs::read(&watch).unwrap(), roster);
    assert_eq!(std::fs::read(&north).unwrap(), linked);
    assert_eq!(std::fs::read(&south).unwrap(), other);
}

/// An NPC keeps its own name; Lookup drops add to the roster; a copy of its note is separated.
#[test]
fn an_npc_is_found_and_added_by_its_name() {
    let mut shell = Shell::new("npc-in-encounter", Seed::Campaign);
    let text = add_rook_to_new_encounter(&mut shell, "Rook's ambush");
    let rows = shell.roster_names().unwrap();
    shell.press("end");
    let mark = shell.expect_unclipped("Marked creature");
    shell.press("enter ctrl-a ctrl-c");
    shell.expect_clipboard("Rook Ambry", "a refused add keeps the search");
    shell.expect_contains("In roster");
    assert_eq!(shell.expect_unclipped("Marked creature"), mark);
    assert_eq!(shell.roster_names().unwrap(), rows);
    let campaign = shell.campaign();
    shell.press("ctrl-k");
    shell.expect_index();
    // Lookup reads the campaign again, with the NPC's note written above.
    shell.reload_index(None);
    let result = |shell: &mut Shell, query: &str, wanted: &dyn Fn(&str, &str) -> bool| {
        let mut found = None;
        for _ in 0..200 {
            shell.update_and_notify(|root| root.app.lookup.set_query(query));
            found = shell.read(|root| {
                let lookup = &root.app.lookup;
                let index = lookup.index()?;
                (0..lookup.result_count()).find(|&at| {
                    lookup.result_row(at).is_some_and(|row| {
                        let id = row.file.as_ref().map(|file| file.id);
                        index.items.iter().any(|item| {
                            Some(item.entry.id) == id && wanted(&row.title, &item.entry.kind)
                        })
                    })
                })
            });
            if let Some(row) = found.and_then(|at| shell.bounds(&format!("id:lookup-result-{at}")))
            {
                return row.center();
            }
            shell.wait(std::time::Duration::from_millis(50));
        }
        panic!("{query}: no wanted row among Lookup's results: {found:?}")
    };
    let roster = |shell: &mut Shell| {
        let at = shell.scroll_into_view("id:roster-party");
        assert!(
            shell
                .expect_unclipped("id:encounter-roster-drop")
                .contains(&at)
        );
        at
    };
    let guards = |shell: &mut Shell| {
        shell
            .roster_names()
            .unwrap_or_default()
            .iter()
            .filter(|name| *name == "Guard")
            .count()
    };
    let before = guards(&mut shell);
    let first = result(&mut shell, "Guard", &|title, _| title == "Guard");
    let to = roster(&mut shell);
    shell.drag(first, to);
    assert_eq!(guards(&mut shell), before + 1);
    shell.replace_in(crate::lookup::SEARCH_NAME, "Rook Ambry");
    shell.click("Show the results");
    let from = shell
        .expect_bounds("id:lookup-result-0", "the NPC")
        .center();
    let to = roster(&mut shell);
    shell.drag(from, to);
    assert!(shown(&mut shell, "Already in the roster."));
    shell.click("Close Lookup");
    // A copy of the note claims the same identity. The search offers its repair, with Undo.
    let copy = campaign.path.join("NPCs/Rook copy.md");
    std::fs::write(&copy, &text).unwrap();
    shell.click_through(&["Save encounter", "id:encounter-back"]);
    // In Obsidian the DM links the row to the note itself, which now has two files.
    let file = campaign.path.join("Encounters/Rook's ambush.md");
    let saved = std::fs::read_to_string(&file).unwrap();
    let id = text
        .lines()
        .find_map(|line| line.strip_prefix("splat_id: "));
    let link = format!(
        "| [[NPCs/Rook Ambry\\|Rook Ambry]] %% splat id={} %% |  |",
        id.unwrap()
    );
    let row = saved.lines().find(|line| line.contains("| Rook Ambry |"));
    let row = row.expect("Rook's row uses the stat block of the guard");
    let cells = &row[row.find("| [Guard]").unwrap()..];
    let cells = &cells[..cells.find("| Rook Ambry |").unwrap() + "| Rook Ambry |".len()];
    std::fs::write(&file, saved.replace(cells, &link)).unwrap();
    reload(&mut shell);
    reads_done(&mut shell);
    // The keyboard goes from a removed row to the next one, also when that one needs a repair.
    shell.click_starting("id:edit:Encounters/Rook");
    let rows = shell.roster_lines();
    let [.., rook, last] = &rows[..] else {
        panic!("Rook and a guard")
    };
    let menu = format!("id:roster-menu:{}-button", last.key);
    shell.scroll_into_view(&menu);
    shell.click(&menu);
    shell.press("end enter");
    shell.expect_focus(&format!("id:roster-repair:{}", rook.key));
    shell.press("enter");
    shell.settle();
    assert_eq!(shell.page(), Page::World);
    let original = crate::world::note_id("NPCs/Rook Ambry.md");
    assert_eq!(shell.read_app(|app| app.world_page.at.note), Some(original));
    shell.click("id:nav-Encounters");
    shell.click_through(&["Discard", "id:encounter-back"]);
    shell.click_through(&["New encounter", "Find a creature or party member"]);
    use splat_content::matching::{LINE_LOOKUPS, POSTINGS_READ};
    let (lines, entries) = (LINE_LOOKUPS.get(), POSTINGS_READ.get());
    shell.type_text("Rook");
    reads_done(&mut shell);
    let read = LINE_LOOKUPS.get() - lines;
    let entries = POSTINGS_READ.get() - entries;
    eprintln!("Rook: {read} line lookups, {entries} individual entries");
    assert!(read > 0, "the finder asks the index, not each creature");
    assert_eq!(
        entries, 0,
        "the index answers Rook without reading each hit"
    );
    shell.click_starting("Make Rook copy.md a separate note");
    let separated = std::fs::read_to_string(&copy).unwrap();
    assert_ne!(separated, text, "the copy has an identity of its own");
    assert!(shown(&mut shell, "Rook copy.md is now a separate note."));
    shell.click_starting("Undo separate NPCs/Rook copy.md");
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), text,);
    reads_done(&mut shell);
    shell.click_starting("Make Rook copy.md a separate note");
    std::fs::write(&copy, "Other words.").unwrap();
    shell.click_starting("Undo separate NPCs/Rook copy.md");
    assert_eq!(
        std::fs::read_to_string(&copy).unwrap(),
        "Other words.",
        "Undo keeps words written after the separation"
    );
    // An NPC without its stat block stays in the search and cannot join.
    std::fs::remove_file(&copy).unwrap();
    let other = crate::hermetic::new_uuid().to_string();
    let lost = text.replace(&guard(&campaign).to_string(), &other);
    assert_ne!(lost, text);
    std::fs::write(campaign.path.join("NPCs/Rook Ambry.md"), lost).unwrap();
    shell.click("Cancel");
    reload(&mut shell);
    shell.click_through(&["New encounter", "Find a creature or party member"]);
    shell.type_text("Rook");
    reads_done(&mut shell);
    let before = shell.roster_names();
    shell.click("Add Rook Ambry");
    assert_eq!(shell.roster_names(), before);
    shell.expect_target("Open in World", "the note to repair");

    // The title names the NPC. The subtitle must still identify its stat block's package.
    let wolf = crate::fixtures::module_entry_id("cinder_wolf");
    let rook = text.replace(&guard(&campaign).to_string(), &wolf.to_string());
    std::fs::write(campaign.path.join("NPCs/Rook Ambry.md"), rook).unwrap();
    let fields = format!(
        "splat_id: {}\nsplat_kind: creature\nsplat_name: Cinder Wolf\nsplat_creature: {{size: medium, type: beast}}\nsplat_stats:\n  max_hp: {{value: 9}}\n  armor_class: {{value: 12}}\n",
        crate::hermetic::new_uuid()
    );
    let copy = splat::content::formats::fixture("Wolf.md", &fields, "").unwrap();
    crate::test_support::write_note_fixture(&campaign.path, "Wolf.md", None, &copy).unwrap();
    shell.reload_index(None);
    reload(&mut shell);
    shell.resize(1920., 1080.);
    shell.replace_in("Find a creature or party member", "Rook Ambry");
    reads_done(&mut shell);
    let title = shell.expect_unclipped("Stat block for Rook Ambry");
    let shown = shell.drawn_in(title);
    assert!(shown.contains("Creature · CR 1 · Ashen Marches"), "{shown}");
    shell.capture_step("encounter-npc__stat-source");
}

/// The search offers a creature of a package that the campaign does not use, with Undo.
#[test]
fn use_it_offers_a_creature_from_an_unused_package() {
    crate::hermetic::closed::repeatable_uuids(1);
    let (home, world) = crate::gui::harness::open_fixture("use-it", Seed::Campaign);
    let root = home.path().join("use-it");
    const NAME: &str =
        "Gloam Stalker of the Long Road Through the Drowned Valleys and Its Toll Houses";
    const PACKAGE: &str = "The Long Road Through the Ashen Marches and Beyond";
    let relative = format!("Creatures/{NAME}.md");
    let relative = relative.as_str();
    let text = splat_content::content::formats::fixture(
        relative,
        &format!(
            "splat_id: {}\nsplat_kind: creature\nsplat_name: {NAME}\nsplat_creature: {{size: large, type: fiend, cr_text: '2'}}\nsplat_stats:\n  max_hp: {{value: 40}}\n  armor_class: {{value: 13}}\n  initiative: {{value: 2}}\n",
            uuid::Uuid::from_u128(0x9100_0000_0000_0000_0000_0000_0000_0001)
        ),
        &format!("\n# {NAME}\n"),
    )
    .unwrap();
    let package = root.join("modules/ashen-marches");
    std::fs::write(package.join(relative), text).unwrap();
    let about = package.join("Package.md");
    let words = std::fs::read_to_string(&about).unwrap();
    std::fs::write(&about, words.replace(crate::fixtures::MODULE, PACKAGE)).unwrap();
    let mut shell = Shell::over(world.app(), home, size(px(1200.0), px(800.0)));
    ready(&mut shell);
    shell.click_through(&["New encounter", "Find a creature or party member"]);
    shell.type_text("gloam");
    reads_done(&mut shell);
    shell.capture("encounter-build__17-use-it__1200x800");
    let manifest = shell.note("Campaign.md");
    let before = std::fs::read_to_string(&manifest).unwrap();
    shell.click(&format!("Choose for this campaign: {NAME}"));
    reads_done(&mut shell);
    assert!(
        shell.read_app(|app| app.encounters.searchable_creature(NAME)),
        "Choose puts the creature in the campaign's search"
    );
    // The ring of a long name is whole.
    shell.click("Find a creature or party member");
    let reached = (0..12).any(|_| {
        shell.press("tab");
        let at = shell.bounds(NAME);
        crate::gui::kit::probe::focused().is_some_and(|(focused, _)| at == Some(focused))
    });
    assert!(reached, "Tab goes to the name");
    shell.capture("encounter-build__19-long-name__1200x800");
    shell.expect_unclipped(NAME);
    // A dot stands only between two facts of one line. The long name of the package has its own line.
    shell.click(&format!("Add {NAME}"));
    shell.capture("encounter-build__18-long-package__1200x800");
    let facts = shell.texts();
    let at = |words: &str| {
        let mut found = facts
            .iter()
            .filter(|(text, _)| text.replace('\u{a0}', " ") == words);
        found.next().expect(words).1
    };
    let (cr, ac, package) = (at("CR 2"), at("AC 13"), at(PACKAGE));
    assert!(package.top() >= ac.bottom() && package.left() == cr.left());
    let dots = facts
        .iter()
        .filter(|(words, at)| words == "·" && (cr.top()..cr.bottom()).contains(&at.center().y));
    let dots: Vec<_> = dots
        .map(|(_, at)| at.left())
        .filter(|dot| *dot > cr.left())
        .collect();
    assert!(
        dots.len() == 3 && dots.iter().all(|dot| *dot < ac.left()),
        "{dots:?}"
    );
    shell.press("ctrl-z");
    shell.replace_in("Encounter name", "Still preparing");
    let outside = "\nAn outside edit.\n";
    let chosen = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, chosen + outside).unwrap();
    undo_recent(&mut shell, &format!("Undo choose {NAME}"));
    reads_done(&mut shell);
    assert_eq!(
        std::fs::read_to_string(&manifest).unwrap(),
        before + outside,
        "Undo restores the campaign choices byte for byte"
    );
    assert_eq!(shell.draft_name().as_deref(), Some("Still preparing"));
}

/// A cell that does not read stays as written, blocks only its member, and can be repaired.
#[test]
fn list_formats_group() {
    use crate::gui::harness::list_formats;
    use std::fs;
    list_formats("list-group", |shell| {
        let path = shell.note("Encounter Groups/Bridge guards.md");
        let before = fs::read_to_string(&path).unwrap();
        ready(shell);
        groups_tab(shell);
        shell.scroll_into_view("id:edit-group:Encounter Groups/Bridge guards.md");
        shell.capture_step("list-formats__06-flagged-group");
        crate::gui::pages::sessions::tests::new_session_on_page(shell, "The crossing");
        shell.click_through(&["Events", "id:plan-add-group-button"]);
        shell.click_starting("Bridge guards");
        shell.expect_contains("HP lots");
        shell.capture_step("list-formats__07-group-in-plan");
        crate::gui::pages::run::tests_open::open_saved(shell, crate::fixtures::RUN);
        shell.click("Add to fight");
        shell.press("escape");
        shell.type_in("Find a creature or a group", "Bridge guards");
        shell.expect_contains("HP lots");
        shell.capture_step("list-formats__08-group-in-arrivals");
        shell.press("escape");
        shell.click_through(&["Fight menu", "View encounters"]);
        ready(shell);
        open_group(shell, "Bridge guards.md");
        shell.expect_contains("HP lots");
        assert!(
            shell.has_text(|s| s.contains("Scout (as Goblin Warrior)") && s.contains("HP lots")),
            "the warning identifies the unread member"
        );
        shell.capture_step("list-formats__09-flagged-cell");
        // The DM repairs the cell on disk, then changes it in Splat.
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        shell.click("Back to encounters");
        let corrected = before.replace("HP lots", "HP +2");
        fs::write(&path, &corrected).unwrap();
        reload(shell);
        open_group(shell, "Bridge guards.md");
        shell.click("More actions for Scout");
        assert!(shell.shows_text("Alt+Up") && shell.shows_text("Alt+Down"));
        shell.capture_step("list-formats__10-member-menu");
        shell.press("escape");
        shell.click_starting("id:roster-change:");
        assert!(shell.has_target("Maximum HP: how it changes"));
        shell.capture_step("list-formats__11-repair-cell");
        assert_eq!(fs::read_to_string(&path).unwrap(), corrected);
        shell.replace_in("Maximum HP: amount", "5");
        shell.press("enter");
        shell.click_through(&["Done with changes", "Save group"]);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            before.replace("HP lots", "HP +5")
        );
        shell.capture_step("list-formats__12-repaired-cell");
    });
}

/// A roster row that does not read blocks the start of the fight and names the file.
#[test]
fn list_formats_roster() {
    use crate::gui::harness::list_formats;
    use std::fs;
    list_formats("list-roster", |shell| {
        let campaign = shell.campaign();
        let file = "Encounters/Shrine of Cinders.md";
        let path = campaign.path.join(file);
        let text = fs::read_to_string(&path).unwrap();
        use splat::content::list_formats::{Column, owned_table};
        let table = owned_table(&text, false).unwrap();
        let changes = table
            .cell(table.table.rows.last().unwrap(), Column::Changes)
            .unwrap();
        let mut bad = text.clone();
        bad.replace_range(changes.range.clone(), "HP lots");
        fs::write(&path, &bad).unwrap();
        ready(shell);
        shell.click(&format!("id:edit:{file}"));
        shell.expect_contains("HP lots");
        shell.capture_step("list-formats__13-flagged-roster");
        assert_eq!(fs::read_to_string(&path).unwrap(), bad);
        shell.click("Back to encounters");
        fs::write(&path, &text).unwrap();
        crate::gui::pages::run::tests_open::start(shell, file);
        fs::write(&path, &bad).unwrap();
        shell.update_and_notify(|_| {});
        shell.settle();
        shell.expect_contains("HP lots");
        assert!(shell.read_run(|run| {
            run.setup_blocked()
                .is_some_and(|reason| reason.contains("unread row"))
        }));
        for action in ["Edit in Obsidian", "Show file"] {
            shell.expect_bounds(
                &format!("{action}: {file}"),
                "the setup warning links to its encounter note",
            );
        }
        shell.capture_step("list-formats__14-unread-roster-in-setup");
        assert_eq!(fs::read_to_string(&path).unwrap(), bad);
    });
}

pub(crate) fn count_has_three_digits(shell: &mut Shell, field: &str) {
    let room = shell.expect_unclipped(&format!("{field} words")).size.width;
    let need = shell.read_window(|window, _| {
        crate::gui::kit::measure::digit_width(window, crate::gui::theme::Type::Body) * 3.
    });
    assert!(
        room >= need,
        "{field} clips 101 in {room:?}, needs {need:?}"
    );
}

/// A built-in creature joins the chosen draft from either reader, without writing a note.
#[test]
fn a_creature_joins_an_encounter_from_where_it_is_read() {
    const ASK: &str = "Add to encounter…";
    const FIELD: &str = "How many to fight";
    const SHRINE: &str = "Shrine of Cinders";
    let mut shell = Shell::new("creature-to-encounter", Seed::Plain);
    ready(&mut shell);
    let file = shell.note("Encounters/Shrine of Cinders.md");
    let before = std::fs::read(&file).unwrap();
    shell.show_page(Page::Party);
    shell.press("ctrl-k");
    shell.expect_index();
    shell.type_text("Aboleth");
    assert_eq!(shell.lookup_entry_name().as_deref(), Some("Aboleth"));
    let aboleth = shell.read_app(|app| app.lookup.current_id().unwrap());
    let counts = |shell: &mut Shell, name: &str| {
        shell.read_app(|app| {
            let mut drafts = app
                .encounters
                .editors()
                .filter_map(|open| open.draft.as_ref());
            let Some(draft) = drafts.find(|draft| draft.title() == name) else {
                return Vec::new();
            };
            draft
                .rows
                .iter()
                .filter(|row| row.creature.as_ref().and_then(|c| c.id) == Some(aboleth))
                .map(|row| row.number())
                .collect::<Vec<_>>()
        })
    };
    shell.screen_reader();
    shell.replace_in(FIELD, "101");
    if shell.has_target("Show the results") {
        shell.click("Show the results");
    }
    shell.right_click("id:lookup-result-0");
    shell.capture_step("creature-to-encounter__00-fix-count");
    shell.accessible(
        "MenuItem",
        "Add to encounter…. Correct the creature count first.",
    );
    shell.press("escape");
    shell.replace_in(FIELD, "1");
    if shell.has_target("Show the results") {
        shell.click("Show the results");
    }
    shell.right_click("id:lookup-result-0");
    shell.click(Query::menu(ASK));
    shell.expect_focus("Add to Shrine of Cinders");
    shell.replace_in("How many", "3");
    shell.press("enter ctrl-a backspace");
    shell.expect_words("Enter a whole number.");
    shell.press("escape");
    shell.expect_focus("How many");
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard(
        "3",
        "Escape restores the dialog count and leaves the choice open",
    );
    shell.capture("creature-to-encounter__01-ask-in-lookup__1200x800");
    shell.click("Add to Shrine of Cinders");
    assert_eq!(counts(&mut shell, SHRINE), [3]);
    assert_eq!(std::fs::read(&file).unwrap(), before);
    shell.capture("creature-to-encounter__02-added__1200x800");
    shell.click("Undo add Aboleth");
    assert!(counts(&mut shell, SHRINE).is_empty());
    shell.click("Add Aboleth to an encounter…");
    shell.press("enter");
    shell.click("Open encounter");
    assert_eq!(shell.page(), Page::Encounters);
    assert_eq!(shell.draft_name().as_deref(), Some(SHRINE));
    if !shell.lookup_open() {
        shell.press("ctrl-k");
    }
    shell.click("Add Aboleth to Shrine of Cinders");
    assert_eq!(counts(&mut shell, SHRINE), [2]);
    shell.expect_no_target("Open encounter", "it is on screen");
    shell.click("Undo add Aboleth");
    shell.click("Close Lookup");
    assert_eq!(counts(&mut shell, SHRINE), [1]);

    // The open draft comes first, even after an outside change.
    shell.replace_in("Encounter name", "Duskfall");
    let outside = [before.as_slice(), b"\nThe lantern falls.\n"].concat();
    splat_campaign::file_batch::outside::write(&file, &outside).unwrap();
    shell.show_page(Page::Library);
    shell.type_in("Search the Library", "Aboleth");
    let row = shell.target_starting("Aboleth · ");
    shell.right_click(&row);
    shell.click(Query::menu(ASK));
    shell.expect_focus("id:add-to-place-0");
    shell.capture("creature-to-encounter__03-ask-in-library__1200x800");
    shell.press("enter");
    assert_eq!(counts(&mut shell, "Duskfall"), [2]);
    shell.capture("creature-to-encounter__04-in-the-draft__1200x800");
    shell.click("Undo add Aboleth");
    assert_eq!(counts(&mut shell, "Duskfall"), [1]);
    assert_eq!(std::fs::read(&file).unwrap(), outside);

    // While it is open, the reader adds with one press: as many as the number beside `Start fight`.
    shell.show_page(Page::Party);
    shell.press("ctrl-k");
    shell.replace_in(FIELD, "2");
    shell.capture("creature-to-encounter__06-open-encounter__1200x800");
    shell.click("Add 2 × Aboleth to Duskfall");
    assert_eq!(counts(&mut shell, "Duskfall"), [3]);
    shell.expect_words("Added 2 × “Aboleth” to the draft of “Duskfall”. Count is now 3.");
    shell.click("Undo add Aboleth");
    assert_eq!(counts(&mut shell, "Duskfall"), [1]);
    // The timed result ends but the change is still the latest one.
    shell.click("Add 2 × Aboleth to Duskfall");
    shell.expect_unclipped("Undo add Aboleth");
    shell.wait(std::time::Duration::from_secs(9));
    shell.expect_no_target("Undo add Aboleth", "the result timed out");
    assert_eq!(counts(&mut shell, "Duskfall"), [3]);
    shell.press("ctrl-z");
    assert_eq!(
        counts(&mut shell, "Duskfall"),
        [3],
        "the first press only asks"
    );
    shell.expect_words("Encounters · Added 2 × “Aboleth” to the draft of “Duskfall”. Count is now 3. Press again to undo.");
    shell.capture("creature-to-encounter__06a-expired__1200x800");
    shell.press("ctrl-z");
    assert_eq!(counts(&mut shell, "Duskfall"), [1]);
    shell.click("Close Lookup");
    shell.show_page(Page::Library);

    shell.click(&row);
    shell.expect_unclipped(FIELD);
    if shell.has_target("Add Aboleth to an encounter…") {
        shell.click("Add Aboleth to an encounter…");
    } else {
        shell.click("id:library-more");
        shell.click(Query::menu(ASK));
    }
    shell.click("New encounter with Aboleth");
    assert_eq!(shell.page(), Page::Encounters);
    shell.expect_focus("Encounter name");
    assert_eq!(counts(&mut shell, "New encounter"), [1]);
    shell.capture("creature-to-encounter__05-new__1200x800");
    shell.click("Undo add Aboleth");
    assert!(counts(&mut shell, "New encounter").is_empty());
    assert_eq!(counts(&mut shell, "Duskfall"), [1]);
    // The search of all encounters has a draft that waits for its first save.
    shell.replace_in("Encounter name", "Nightfall");
    shell.click_through(&["Back to encounters", "New encounter", "Encounter name"]);
    shell.press("ctrl-a backspace");
    shell.type_in("Find a creature or party member", "Aboleth");
    shell.press("enter");
    // Also while it is the open one.
    shell.show_page(Page::Library);
    shell.right_click(&row);
    shell.click(Query::menu(ASK));
    shell.click("Another encounter");
    shell.type_text("Untitled");
    shell.press("enter");
    assert_eq!(counts(&mut shell, ""), [2]);
    shell.show_page(Page::Encounters);
    shell.click("Back to encounters");
    open_encounter(&mut shell, SHRINE);
    shell.show_page(Page::Library);
    shell.right_click(&row);
    shell.click(Query::menu(ASK));
    shell.click("Another encounter");
    shell.type_text("Untitled");
    shell.expect_words("Untitled · Not saved yet");
    shell.press("ctrl-a");
    shell.type_text("Nightfall");
    shell.capture("creature-to-encounter__07-search-draft__1200x800");
    shell.press("enter");
    assert_eq!(counts(&mut shell, "Nightfall"), [1]);
}

#[test]
fn start_with_three_and_add_one_more_in_setup() {
    for (width, height) in [
        (960, 640),
        (960, 1080),
        (1200, 800),
        (1920, 1080),
        (1920, 2160),
        (3840, 2160),
    ] {
        let mut shell = Shell::sized(
            "creature-count",
            Seed::Campaign,
            width as f32,
            height as f32,
        );
        ready(&mut shell);
        shell.show_page(Page::Party);
        shell.press("ctrl-k");
        shell.expect_index();
        shell.type_text("Aboleth");
        assert_eq!(shell.lookup_entry_name().as_deref(), Some("Aboleth"));
        let aboleth = shell.read_app(|app| app.lookup.current_id().unwrap());
        shell.replace_in("How many to fight", "3");
        shell.press("enter ctrl-a backspace");
        shell.expect_words("Enter a whole number.");
        shell.press("escape");
        shell.expect_unclipped("Start a fight with 3 × Aboleth");
        count_has_three_digits(&mut shell, "How many to fight");
        shell.capture(&format!("creature-count__01-reader__{width}x{height}"));
        shell.click("Start a fight with 3 × Aboleth");
        assert_eq!(shell.page(), Page::Run);
        if shell.lookup_open() {
            shell.click("Close Lookup");
        }
        let fighting = |shell: &mut Shell| {
            shell.read_run(|run| {
                run.rows()
                    .iter()
                    .filter(|row| row.definition.id == aboleth)
                    .count()
            })
        };
        assert_eq!(fighting(&mut shell), 3);
        let another = shell.read_run(|run| {
            let first = run
                .rows()
                .iter()
                .find(|row| row.definition.id == aboleth)
                .unwrap();
            format!("id:run-setup-another-{}", first.key)
        });
        shell.scroll_into_view(&another);
        shell.expect_unclipped(&another);
        shell.click(&another);
        assert_eq!(fighting(&mut shell), 4);
        shell.capture(&format!("creature-count__02-setup__{width}x{height}"));
        shell.press("ctrl-z");
        assert_eq!(fighting(&mut shell), 3);
    }
}
