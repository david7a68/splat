//! The Encounters page's screenshots and interaction tests. Captures are named
//! `<scenario>__<step>__<w>x<h>` so they pair with the reference captures.
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use crate::Page;
use crate::fixtures::Seed;
use crate::gui::harness::{Query, Shell};
use crate::gui::theme::TypeFace;
use gpui::{point, px, size};
use splat_encounters_ui::encounters::model::Roster;

/// The page after its campaign is read (the read runs on a thread of its own): `settle` waits
/// for each read in flight on its own result, never a clock, and the frames after it take it.
/// Other areas' captures over the Encounters page wait on it too.
pub(crate) fn ready(shell: &mut Shell) {
    shell.show_page(Page::Encounters);
    assert!(
        shell.read_app(|app| app.encounters.loaded() && !app.encounters.busy()),
        "the campaign's encounters are read"
    );
}

/// Every read the page's search waits on (Lookup's index and the campaign's encounters), each
/// carried to its end on its own result by `settle`, never a clock, until none is in flight.
fn reads_done(shell: &mut Shell) {
    assert!(
        shell.read_app(|app| !app.lookup.busy() && !app.encounters.busy()),
        "the reads did not end"
    );
}

/// The list: In progress, Ready to run, Groups and History, at both sizes.
#[test]
fn encounter_list() {
    let mut shell = Shell::new("encounter-build", Seed::Campaign);
    ready(&mut shell);
    shell.expect_bounds("Start fight", "a Ready row's Start fight");
    shell.expect_bounds("Resume fight", "the paused run's Resume");
    // Issue #1048: the ledger's data is kept by the revisions of what it is made from, so a
    // frame where none changed makes none: it walks no saved run, and no encounter, group or
    // Timeline event.
    shell.settle();
    let walked = || {
        (
            crate::encounters::rows_walked(),
            crate::encounters::ledger_rows_walked(),
        )
    };
    let before = walked();
    shell.frame_cost(5);
    assert_eq!(
        walked(),
        before,
        "a quiet frame of the ledger walks no run, encounter, group or event"
    );
    shell.capture("encounter-build__01-encounter-list__1200x800");
    // One build at 200 encounters, each with a group, and 200 runs of them, each with a Timeline
    // event, walks each row a bounded number of times: each question of a row is a look-up,
    // not a search of the others. The count holds the setup's walks too.
    let (encounters, runs) = (200, 200);
    let before = walked();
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
    assert!(
        shell.read(|root| root
            .pages
            .encounters
            .ledger
            .as_ref()
            .is_some_and(|column| column.lists("Scale fight 198"))),
        "the ledger lists the new encounters"
    );
    let (run_walks, other_walks) = (walked().0 - before.0, walked().1 - before.1);
    // The long ledger is a key list of rows of their own heights (`kit::Keys::measured`), which
    // makes only the rows in view. From the search, Down and Up walk the rows of runs,
    // encounters and groups, each known by its file, on past the view and back; the active row
    // comes into view with its mark. The row menu holds the row's ⋯ items. Tab leaves the list
    // where it is: each control it reaches is whole in the window.
    let height = shell.size().height;
    let active = |shell: &mut Shell| {
        shell.read(|root| {
            let page = &root.pages.encounters;
            page.ledger
                .as_ref()
                .and_then(|column| column.active(&page.ledger_keys))
        })
    };
    let top = |shell: &mut Shell| {
        shell.read(|root| {
            root.pages
                .encounters
                .ledger
                .as_ref()
                .map(|column| column.top())
        })
    };
    let mark_in_view = |shell: &mut Shell, at: usize| {
        let mark = shell
            .bounds("Keyboard row")
            .unwrap_or_else(|| panic!("the active row {at} shows its mark"));
        assert!(
            mark.top() >= px(0.0) && mark.bottom() <= height,
            "the active row {at} is in the window: {mark:?}"
        );
    };
    shell.click("Search encounters, groups and fights by name");
    // The selection follows its file when Scale adds a hundred rows above it.
    // Walk back to the start from the search before measuring Down and Up.
    for _ in 0..12 {
        shell.press("pageup");
    }
    shell.press("down");
    let (first_at, first) = active(&mut shell).expect("Down from the search starts the ledger");
    let start_top = top(&mut shell);
    let mut walked = vec![first_at];
    for _ in 0..100 {
        shell.press("down");
        let (at, _) = active(&mut shell).expect("an active row");
        mark_in_view(&mut shell, at);
        walked.push(at);
    }
    let (far, far_name) = active(&mut shell).expect("an active row");
    assert!(
        walked.windows(2).all(|pair| pair[0] < pair[1]) && top(&mut shell) > start_top,
        "Down walked the ledger's rows past the view, one at a time and over the headings: \
         {walked:?}, to {far_name}"
    );
    shell.press("shift-f10");
    assert!(
        shell.bounds("Delete the saved fight").is_some()
            || shell.bounds("Delete encounter").is_some(),
        "the active row's menu holds its ⋯ items"
    );
    shell.press("escape tab");
    let place = top(&mut shell);
    for key in ["tab", "shift-tab"] {
        for _ in 0..80 {
            shell.press(key);
            if let Some((bounds, _)) = crate::gui::kit::probe::focused() {
                assert!(
                    bounds.top() >= px(0.0) && bounds.bottom() <= height,
                    "the control with the keyboard is in the window: {bounds:?}"
                );
            }
        }
        assert_eq!(
            top(&mut shell),
            place,
            "{key} leaves the key list where it is"
        );
    }
    assert_eq!(
        active(&mut shell).map(|(at, _)| at),
        Some(far),
        "Tab leaves the active row as it was"
    );
    shell.click("Search encounters, groups and fights by name");
    for _ in 0..100 {
        shell.press("up");
    }
    assert_eq!(
        active(&mut shell),
        Some((first_at, first.clone())),
        "Up walked the ledger back to {first}"
    );
    mark_in_view(&mut shell, first_at);
    let rows = encounters + runs;
    assert!(
        run_walks <= 6 * rows,
        "a ledger build walks each run a bounded number of times: {run_walks} for {rows} rows"
    );
    let rows = 2 * encounters + runs;
    assert!(
        other_walks <= 6 * rows,
        "a ledger build walks each encounter, group and event a bounded number of times: \
         {other_walks} for {rows} rows"
    );
    // The list's search keeps the rows whose names hold its words, in Ready and in Groups,
    // from one index of the rows' names: a key tests only the names its words can be in, never
    // each of the 600 rows (200 encounters, 200 groups and 200 runs), and the frame after it,
    // with nothing changed, searches nothing.
    let tested = || splat_content::matching::NAMES_TESTED.with(|tested| tested.replace(0));
    let search = shell.expect_unclipped("Search encounters, groups and fights by name");
    shell.type_in("Search encounters, groups and fights by name", "group 1");
    assert_eq!(
        search,
        shell.expect_unclipped("Search encounters, groups and fights by name")
    );
    shell.expect_unclipped("Clear encounter search");
    // The search leaves no run, so Groups' heading is in view.
    shell.click_starting("Groups ");
    shell.click("Search encounters, groups and fights by name");
    tested();
    let work = || super::list::LEDGER_WORK.with(|work| work.take());
    work();
    shell.type_text("9");
    let visited = work().visited;
    let names = tested();
    assert!(
        (1..=150).contains(&names),
        "a key of the search tests the names its words can be in, not a quarter of the rows: \
         {names} of 600"
    );
    // The rows the column lists, in view or not.
    let lists = |shell: &mut Shell, name: &str| {
        shell.settle();
        shell.read(|root| {
            root.pages
                .encounters
                .ledger
                .as_ref()
                .is_some_and(|column| column.lists(name))
        })
    };
    shell.expect_bounds(
        "Edit group Scale group 19",
        "the search's first group is in view",
    );
    for name in ["Scale group 19", "Scale group 190", "Scale group 199"] {
        assert!(lists(&mut shell, name), "the search keeps {name}");
    }
    for name in ["Scale group 1", "Scale group 20"] {
        assert!(!lists(&mut shell, name), "the search leaves out {name}");
    }
    shell.settle();
    tested();
    shell.frame_cost(1);
    assert_eq!(
        tested(),
        0,
        "a frame where nothing changed searches nothing"
    );
    // A quiet frame of the ledger makes only the blocks in view, measures no row, lists no
    // block and makes no session link, at 600 rows and at 1,200 (after the renames below).
    let quiet = |shell: &mut Shell| {
        // Reading the counters resets them.
        shell.sample_frames(2, work).1
    };
    shell.press("escape");
    let small_frame = quiet(&mut shell);
    // One changed note costs the index its own entry, at 600 rows and at 1,200: a renamed
    // encounter is indexed once in the page's list and once in the list's search.
    let indexed = || splat_content::matching::NAMES_INDEXED.with(|indexed| indexed.replace(0));
    let rename = |shell: &mut Shell, from: &str, to: &str| {
        shell.settle();
        indexed();
        work();
        shell.update_app(|app| app.encounters.simulate_encounter_rename(from, to));
        (indexed(), work().measured)
    };
    let small_cost = rename(&mut shell, "Shrine of Cinders", "Shrine of Embers");
    shell.update_app(|app| {
        let _ = app.encounters.simulate_scale(200, 200);
    });
    let large_cost = rename(&mut shell, "Shrine of Embers", "Shrine of Cinders");
    assert_eq!(
        (small_cost.0, large_cost.0),
        (2, 2),
        "a rename indexes its one name, whatever the count of rows"
    );
    assert_eq!(
        (visited, small_cost.1, large_cost.1),
        (11, 1, 1),
        "the search visits only its eleven matches, and a rename measures one row at either size"
    );
    let large_frame = quiet(&mut shell);
    assert!(
        (1..=120).contains(&small_frame.made)
            && large_frame == small_frame
            && (small_frame.measured, small_frame.listed, small_frame.links) == (0, 0, 0),
        "a quiet frame makes the ledger's blocks in view only, the same at 600 rows and at \
         1,200, and measures, lists and links nothing: {small_frame:?} and {large_frame:?}"
    );
    shell.press("escape");
    shell.type_in("Search encounters, groups and fights by name", "SHRINE");
    assert!(
        shell.bounds("Edit Shrine of Cinders").is_some()
            && shell.bounds("More actions for Bridge Ambush").is_none(),
        "the search keeps the rows whose names hold its words, in any case"
    );
    shell.press("escape");
    assert!(
        lists(&mut shell, "Bridge Ambush"),
        "Escape restores all matches"
    );
    // The selected Shrine stays visible at the far end of the list. Walk back
    // to the restored paused row and return to the Shrine for the plan checks.
    for _ in 0..=runs / 10 {
        if shell.has_target("More actions for Bridge Ambush") {
            break;
        }
        shell.press("pageup");
    }
    shell.expect_bounds(
        Query::under("encounters-ledger", "More actions for Bridge Ambush"),
        "Escape clears the search and every row comes back",
    );
    for _ in 0..=runs / 10 {
        if shell.has_target("Edit Shrine of Cinders") {
            break;
        }
        shell.press("pagedown");
    }
    shell.expect_unclipped("Edit Shrine of Cinders");
    // A Ready row says which sessions plan it, from the plans' index, which follows a change
    // of one note. Only a fight line plans a fight, by the plan's own rule: a list's link (in
    // any case), or a task line that starts with the fight's link; a scene line that names it
    // does not. A name that two Ready encounters share names neither, as in the plan.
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
    assert_eq!(
        plans(&mut shell),
        ["Planned in Sessions 2 and 3"],
        "a list's link and a task line that starts with the link plan the fight; a scene does not"
    );
    session(&mut shell, 3, "- [ ] Rest at the inn");
    assert_eq!(
        plans(&mut shell),
        ["Planned in Session 2"],
        "a plan that no longer links it leaves its row"
    );
    let encounters = campaign.path.join("Encounters");
    let source = std::fs::read_to_string(encounters.join("Shrine of Cinders.md")).unwrap();
    let id_line = source
        .lines()
        .find(|line| line.starts_with("splat_id:"))
        .unwrap()
        .to_owned();
    std::fs::write(
        encounters.join("Shrine of Cinders again.md"),
        source.replace(
            &id_line,
            &format!("splat_id: {}", uuid::Uuid::from_u128(9_100)),
        ),
    )
    .unwrap();
    reload(&mut shell);
    assert_eq!(
        (
            plans(&mut shell),
            shell
                .bounds("Edit Shrine of Cinders · Encounters")
                .is_some(),
            shell
                .bounds("Edit Shrine of Cinders · Encounters/Shrine of Cinders again.md")
                .is_some()
        ),
        (Vec::<String>::new(), true, true),
        "a name that two encounters share plans neither"
    );
    std::fs::remove_file(encounters.join("Shrine of Cinders again.md")).unwrap();
    reload(&mut shell);
    assert_eq!(plans(&mut shell), ["Planned in Session 2"]);
    // A link by the fight's path from the campaign's root (as the link picker writes one that
    // its name cannot make sure of) plans it too.
    session(
        &mut shell,
        5,
        "- [ ] [[Encounters/Shrine of Cinders.md|the shrine]] Bring rope.",
    );
    assert_eq!(
        plans(&mut shell),
        ["Planned in Sessions 2 and 5"],
        "a task line that starts with the fight's path link plans it"
    );
    shell.click("Select Shrine of Cinders");
    shell.capture("encounter-build__01b-search-and-plans__1200x800");
    shell.click("Session 5");
    assert_eq!(
        shell.read_app(|app| (app.page, app.sessions.selected())),
        (Page::Sessions, Some(uuid::Uuid::from_u128(9005))),
        "the link opens the right session"
    );
    shell.press("alt-left");
    shell.expect_bounds(
        "Session 2",
        "Back restores the selected encounter and its plans",
    );
    // Narrow a different selection to one Ready fight. Enter needs no arrow first.
    shell.click("Select Bridge Ambush");
    shell.type_in("Search encounters, groups and fights by name", "Shrine");
    shell.press("enter");
    assert_eq!(
        shell.read_app(|app| app.encounters.draft_name()).as_deref(),
        Some("Shrine of Cinders")
    );
    assert!(!shell.read_app(|app| app.encounters.run().is_some()));
    let mut launch = Shell::new("encounter-launch", Seed::Campaign);
    ready(&mut launch);
    launch.type_in("Search encounters, groups and fights by name", "Shrine");
    launch.press("ctrl-enter");
    assert!(
        launch.read_app(|app| app.encounters.run().is_some()),
        "Ctrl+Enter starts the selected Ready fight"
    );
    let mut shell = Shell::small("encounter-build", Seed::Campaign);
    ready(&mut shell);
    shell.capture("encounter-build__01-encounter-list__960x640");
    // Save as new can leave two sessions with the same number, date and title.
    // One lands in the first three links and the other in the menu.
    let folder = crate::sessions::folder(&shell.campaign()).unwrap();
    let file = "The long road through the marshes to the ruined temple of the drowned king.md";
    let other = std::path::Path::new("After the flood").join(file);
    std::fs::create_dir_all(folder.join("After the flood")).unwrap();
    for (number, id, path) in [
        (2, 9002, std::path::Path::new("Session 2.md")),
        (3, 9003, std::path::Path::new("Session 3.md")),
        (5, 9005, std::path::Path::new(file)),
        (5, 9015, other.as_path()),
    ] {
        std::fs::write(
            folder.join(path),
            session_text(number, id, "- [[Shrine of Cinders]]"),
        )
        .unwrap();
    }
    shell.update_app(|app| app.sessions.refresh());
    assert_eq!(
        plans(&mut shell),
        ["Planned in 4 sessions"],
        "count both sessions with the same number"
    );
    shell.expect_unclipped(format!("Session 5 · {file}").as_str());
    shell.click("1 more");
    let item = format!("Session 5 · {}", other.display());
    shell.expect_unclipped(Query::menu(&item));
    shell.capture("encounter-build__01i-plan-names__960x640");
    shell.click(Query::menu(&item));
    assert_eq!(
        shell.read_app(|app| (app.page, app.sessions.selected())),
        (Page::Sessions, Some(uuid::Uuid::from_u128(9015))),
        "the menu opens the session in the named folder"
    );
    shell.press("alt-left");
    std::fs::rename(folder.join(file), folder.join("Before the flood.md")).unwrap();
    shell.update_app(|app| app.sessions.refresh());
    shell.expect_unclipped("Session 5 · Before the flood.md");
    shell.click("Groups");
    shell.press("ctrl-n");
    shell.expect_unclipped("Group name");
    // Another campaign has both groups and paused fights.
    let mut shell = Shell::small("encounter-build", Seed::Campaign);
    ready(&mut shell);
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
    shell.click_starting("Groups");
    shell.press("ctrl-n");
    shell.expect_unclipped("Group name");
    // Preview at each size. A selection changes the note and leaves the editor closed.
    let mut previous_width = px(0.);
    for (w, h) in [
        (960.0, 640.0),
        (960.0, 1080.0),
        (1200.0, 800.0),
        (1920.0, 1080.0),
        (1920.0, 2160.0),
        (3840.0, 2160.0),
    ] {
        let mut shell = Shell::sized("encounter-build", Seed::Campaign, w, h);
        ready(&mut shell);
        let note = shell
            .campaign()
            .path
            .join("Encounters/Shrine of Cinders.md");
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
        assert!(
            shown(&mut shell, notes),
            "the first ready fight shows the note without its emphasis marks"
        );
        assert!(shown(&mut shell, "A silver bell"));
        shell.expect_bounds(
            "Open Veilglass Lantern in Lookup",
            "the ledger resolves loot links",
        );
        assert!(shown(&mut shell, "2 × Ember Cultist"));
        shell.expect_bounds("Ready to run 1", "one ready encounter");
        shell.expect_unclipped("Groups");
        shell.expect_no_target("Groups 0", "an empty tab omits zero");
        let pane = shell.expect_bounds(
            "Selected encounter pane",
            "the preview uses all remaining space",
        );
        if w >= 1200. && h != 2160. || w == 3840. {
            assert!(
                pane.size.width > previous_width,
                "a wider pane fits more sides"
            );
            previous_width = pane.size.width;
        }
        let row = shell.bounds("Select Bridge Ambush").unwrap();
        assert!(shell.bounds("Start fight").unwrap().left() > row.right());
        shell.expect_unclipped("Start fight for Shrine of Cinders");
        shell.click("Select Bridge Ambush");
        shell.click("Groups");
        shell.click_starting("Ready to run ");
        assert_eq!(
            shell
                .read(|root| root.pages.encounters.detail_owner.clone())
                .as_deref()
                .map(|id| id.starts_with("run:")),
            Some(true)
        );
        assert!(shown(&mut shell, paused_notes) && !shown(&mut shell, notes));
        shell.capture(&format!("encounter-build__01c-paused-detail__{w}x{h}"));
        shell.click("Search encounters, groups and fights by name");
        shell.press("down");
        assert!(shown(&mut shell, notes) && !shown(&mut shell, paused_notes));
        shell.capture(&format!("encounter-build__01d-ready-loot__{w}x{h}"));
        shell.expect_unclipped("id:ledger-edit");
        shell.click_starting("id:details-menu:Encounters/Shrine of Cinders");
        let edit = shell.expect_unclipped("id:ledger-edit");
        assert_eq!(
            crate::gui::kit::probe::find_all("Edit encounter"),
            [edit],
            "The details menu must not duplicate Edit"
        );
        shell.expect_unclipped("Duplicate");
        shell.expect_unclipped("Delete encounter");
        shell.capture(&format!("encounter-build__01e-ready-actions__{w}x{h}"));
        shell.press("escape");
        shell.click_starting("id:menu:Encounters/Shrine of Cinders");
        shell.capture(&format!("encounter-build__01f-ledger-menu__{w}x{h}"));
        ledger_menu_fits(&mut shell);
        shell.press("escape");
        shell.click_starting("Select Shrine of Cinders");
        shell.press("shift-f10");
        ledger_menu_fits(&mut shell);
        shell.press("escape");
        shell.scroll_into_view("Open 2 × Veilglass Lantern in Lookup");
        let link = shell.expect_bounds("Open 2 × Veilglass Lantern in Lookup", "the linked loot");
        let source = shell
            .unique_text(|words, bounds| {
                words == "Ashen Marches" && (link.top()..link.bottom()).contains(&bounds.center().y)
            })
            .expect("the linked item's source on the same line")
            .1;
        assert!(
            source.left() >= link.right()
                && source.right() - link.left() <= crate::gui::theme::READER_MEASURE + px(1.),
            "the loot source stays beside its link: {link:?}, {source:?}"
        );
        shell.click("Open 2 × Veilglass Lantern in Lookup");
        assert_eq!(
            shell.lookup_entry_name().as_deref(),
            Some("Veilglass Lantern")
        );
        if w == 960.0 && h == 640.0 {
            let loot = shell.expect_unclipped("Open 2 × Veilglass Lantern in Lookup");
            shell.expect_no_target("column encounters_list_panel", "Lookup stacks the details");
            // The stacked pane fits either the selected loot or the stats. Scroll
            // from the visible link to the top of the pane to check the stats.
            shell.scroll(
                loot.center(),
                gpui::ScrollDelta::Pixels(point(px(0.), px(h))),
                gpui::Modifiers::default(),
            );
            shell.settle();
            shell.expect_unclipped("id:ledger-edit");
            shell.click_starting("id:menu:Encounters/Shrine of Cinders");
            shell.capture("encounter-build__01g-stacked-menu__960x640");
            ledger_menu_fits(&mut shell);
            let right = shell
                .expect_unclipped("Search encounters, groups and fights by name")
                .right();
            let ac = shell
                .texts()
                .into_iter()
                .filter(|(text, _)| text.replace('\u{200a}', "") == "AC")
                .map(|(_, bounds)| bounds)
                .max_by(|a, b| f32::from(a.right()).total_cmp(&f32::from(b.right())))
                .expect("the last stat heading in the details");
            assert!(
                ac.right() < right - crate::gui::theme::SCROLL_BAR_WIDTH,
                "the last stat needs space before the scroll bar: {ac:?}, pane edge {right:?}"
            );
            shell.press("escape");
            shell.click("Close Lookup");
            shell.expect_unclipped("Open 2 × Veilglass Lantern in Lookup");
            shell.expect_unclipped("Resize encounters column");
            let column = shell.expect_unclipped("column encounters_list_panel");
            shell.drag(
                point(column.right(), column.center().y),
                point(column.left(), column.center().y),
            );
            let narrow = shell.expect_unclipped("column encounters_list_panel");
            assert!(narrow.size.width < column.size.width);
            let saved = shell
                .text_bounds(|words| words.contains("Saved ") && words.contains("Paused"))
                .expect("the paused row keeps its save time");
            assert!(
                saved.size.height <= crate::gui::theme::Type::Small.line_px() * 2.0,
                "the paused row uses the space below Resume for its details: {saved:?}"
            );
            shell.click_starting("id:menu:Encounters/Shrine of Cinders");
            shell.capture("encounter-build__01h-narrow-menu__960x640");
            ledger_menu_fits(&mut shell);
        }
    }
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

/// History lists ended runs by session; Open reads one in place and Close closes it.
#[test]
fn history_opens_a_run_in_place() {
    let mut shell = Shell::new("encounter-history", Seed::History);
    ready(&mut shell);
    // History shows its runs only while its tab is selected.
    assert!(
        shell
            .read(|_| crate::gui::kit::probe::names())
            .iter()
            .all(|name| !name.starts_with("id:history-open:")),
        "History starts closed"
    );
    shell.capture("encounter-history__01-encounters-with-history__1200x800");
    shell.type_in(
        "Search encounters, groups and fights by name",
        "Goblin Crossing",
    );
    shell.expect_bounds("Show log and rewards", "search selects History");
    shell.click("Clear encounter search");
    shell.expect_no_target("Show log and rewards", "Clear returns to Ready");
    shell.click_starting("History ");
    shell.expect_bounds("Show log and rewards", "one control for the selected fight");
    assert!(shell.read(|root| {
        root.pages
            .encounters
            .history_recap
            .as_ref()
            .is_some_and(|kept| kept.read.as_ref().is_ok_and(|recap| !recap.rows.is_empty()))
    }));
    assert!(!shell.read_app(|app| app.encounters.history_open()));
    shell.expect_unclipped("Start another fight");
    let refusal = shell.read(|root| {
        root.pages
            .encounters
            .history_recap
            .as_ref()
            .unwrap()
            .read
            .as_ref()
            .unwrap()
            .not_last
            .clone()
    });
    if let Some(reason) = refusal {
        assert!(
            shown(&mut shell, &reason),
            "Continue explains why it waits before opening the log"
        );
    } else {
        shell.expect_unclipped("Continue fight");
    }
    shell.expect_unclipped("Edit selected encounter");
    assert!(shell.shows_text("You cannot start another fight. Add participants first."));
    shell.capture("encounter-history__02-history-open__1200x800");
    let open = shell
        .read(|_| crate::gui::kit::probe::names())
        .into_iter()
        .find(|name| name.starts_with("id:history-open:"))
        .expect("an Open in History");
    shell.click(&open);
    assert!(shell.has_target("Final state") || shell.has_target("Continue fight"));
    assert!(shell.read_app(|app| app.encounters.history_open()));
    shell.capture("encounter-history__02b-final-state__1200x800");
    shell.click(&open);
    assert!(!shell.read_app(|app| app.encounters.history_open()));
    // Issue #1165: a file of the run folder that does not read is named beside In progress,
    // outside its count, and in History's Unreadable group: its base name and a short sentence,
    // the reader's whole words on hover, and Show file for that path. The search keeps it by
    // its name, in both places.
    let unread_run = |shell: &mut Shell| {
        let folder = shell.read_app(|app| {
            let campaign = app.campaigns.active_campaign().unwrap();
            app.encounters.run_directory(&campaign).unwrap()
        });
        let broken = folder.join("Broken run.json");
        std::fs::write(&broken, "{ not a run").unwrap();
        reload(shell);
        broken
    };
    let broken = unread_run(&mut shell);
    let words = "Splat cannot read Broken run.json in the run folder as a run of this campaign. \
                 Whether it holds an unfinished fight is unknown.";
    // The words above History's heading (In progress, beside its rows) and under it (its
    // Unreadable group), and in all.
    let places = |shell: &mut Shell| {
        shell.settle();
        let history = shell
            .expect_unclipped("id:encounters-sections-History")
            .origin
            .y;
        let found: Vec<_> = shell
            .texts()
            .into_iter()
            .filter(|(shown, _)| shown == words)
            .map(|(_, bounds)| bounds.origin.y)
            .collect();
        let above = found.iter().filter(|y| **y < history).count();
        (above, found.len() - above, found.len())
    };
    assert_eq!(
        places(&mut shell),
        (0, 1, 1),
        "the full warning appears once below the fixed tabs"
    );
    shell.expect_bounds("Resume fight", "the paused run stays");
    let show = crate::gui::kit::button::element_name(&gpui::ElementId::NamedChild(
        std::sync::Arc::new(gpui::ElementId::Path(broken.as_path().into())),
        "show".into(),
    ));
    shell.expect_bounds(&show, "Show file for that path");
    let detail = shell
        .read(|_| crate::gui::kit::probe::names())
        .into_iter()
        .find(|name| name.starts_with("Broken run.json: Invalid saved run"));
    assert!(
        detail.is_some(),
        "the reader's whole words are the words' hover"
    );
    shell.capture("encounter-history__03-unreadable-run__1200x800");
    missing_run(&mut shell, &broken, &show, "1200x800");
    // The search keeps the file by its name, in both places, and leaves it out by another.
    shell.type_in("Search encounters, groups and fights by name", "broken");
    assert_eq!(
        places(&mut shell),
        (0, 1, 1),
        "a search of its name keeps it"
    );
    shell.press("escape");
    shell.type_in("Search encounters, groups and fights by name", "goblin");
    assert_eq!(
        places(&mut shell).2,
        0,
        "a search of another name leaves it out"
    );
    shell.press("escape");
    // No empty In progress hint. The unread file still shows.
    let paused = shell.read_app(|app| app.encounters.paused_run().unwrap().path.clone());
    std::fs::remove_file(paused).unwrap();
    reload(&mut shell);
    assert!(
        !shown(
            &mut shell,
            "No unfinished fights yet. Start one from Ready to run."
        ),
        "no unfinished run is known"
    );
    assert_eq!(places(&mut shell), (0, 1, 1), "the file is named beside it");
    let mut narrow = Shell::small("encounter-history", Seed::History);
    ready(&mut narrow);
    let other = unread_run(&mut narrow);
    missing_run(&mut narrow, &other, "Show file", "960x640");
    let note = narrow.campaign().path.join("Encounters/Goblin Crossing.md");
    let before = std::fs::read(&note).unwrap();
    narrow.click_starting("History ");
    let actions = |shell: &mut Shell, toggle: &str| {
        let log = shell.expect_unclipped(toggle);
        let start = shell.expect_unclipped("Start another fight");
        let more = shell.target_starting("id:details-menu:");
        let menu = shell.expect_unclipped(&more);
        assert_eq!(log.center().y, start.center().y);
        assert_eq!(start.center().y, menu.center().y);
        assert!(log.right() <= start.left() && start.right() <= menu.left());
        menu
    };
    let menu = actions(&mut narrow, "Show log and rewards");
    narrow.click("Show log and rewards");
    assert_eq!(actions(&mut narrow, "Hide log and rewards"), menu);
    narrow.click("Hide log and rewards");
    narrow.click(Query::under(
        "encounter-details",
        "More actions for Goblin Crossing",
    ));
    let keep = narrow.expect_unclipped("Keep in Ready");
    let delete = narrow.expect_unclipped("Delete the saved fight");
    assert!(keep.top() < delete.top(), "deletion follows reuse");
    narrow.capture("encounter-history__05-keep-ready__960x640");
    narrow.click("Keep in Ready");
    reads_done(&mut narrow);
    assert!(!narrow.encounter_editor_open());
    assert_ne!(std::fs::read(&note).unwrap(), before);
    assert!(shown(&mut narrow, "Kept “Goblin Crossing” in Ready."));
    narrow.click("Undo change to Ready status for Goblin Crossing");
    reads_done(&mut narrow);
    assert_eq!(
        std::fs::read(&note).unwrap(),
        before,
        "Undo restores the exact note"
    );
    narrow.click(Query::under(
        "encounter-details",
        "More actions for Goblin Crossing",
    ));
    narrow.click("Keep in Ready");
    reads_done(&mut narrow);
    narrow.click("Ready to run 2");
    narrow.expect_unclipped("Edit Goblin Crossing");
    narrow.click_starting("History ");
    narrow.click(Query::under(
        "encounter-details",
        "More actions for Goblin Crossing",
    ));
    narrow.expect_no_target("Keep in Ready", "already in Ready");
    narrow.expect_unclipped(Query::menu("Edit encounter"));
    narrow.press("escape");
    let edited = std::fs::read_to_string(&note).unwrap() + "\n";
    std::fs::write(&note, edited).unwrap();
    narrow.update_app(|app| app.check_files());
    narrow.settle();
    reads_done(&mut narrow);
    assert!(
        !narrow
            .update_app(|app| app
                .encounters
                .list_footer(&crate::design::outcome::PaneFrame::new()))
            .iter()
            .any(|line| line.words == "Kept “Goblin Crossing” in Ready."),
        "A change to the saved plan ends Ready"
    );
}

/// A sync tool removes the file after the row is drawn. Restoration alone never opens it.
fn missing_run(shell: &mut Shell, broken: &std::path::Path, show: &str, size: &str) {
    std::fs::remove_file(broken).unwrap();
    shell.click(show);
    let missing = "This file is no longer there.";
    assert!(
        shown(shell, missing) && shown(shell, &broken.display().to_string()),
        "the warning names the missing run file"
    );
    shell.capture(&format!("encounter-history__04-missing-run__{size}"));
    std::fs::write(broken, "{ not a run").unwrap();
    shell.wait(std::time::Duration::from_secs(2));
    assert!(!shown(shell, missing), "the file is back");
    assert!(
        shell.read(|root| root.opened_files.is_empty()),
        "no automatic launch"
    );
    shell.click(show);
    assert_eq!(
        shell.read(|root| root.opened_files.clone()),
        [crate::design::outcome::file_url(broken).unwrap()],
        "a fresh press opens the restored run once"
    );
    shell.update(|root, _, cx| root.open_file(&crate::gui::kit::OpenFile::Show("Runs".into()), cx));
    assert!(shown(
        shell,
        "This path is incomplete. Check the folder and file name."
    ));
    shell.click("Dismiss file warning");
}

/// Whether the words `words` are laid out in view, whole.
fn shown(shell: &mut Shell, words: &str) -> bool {
    shell.settle();
    shell.shows_text(words)
}

/// Choose `Other…` in the side choice whose id starts with `id`, and type `words` one key at a
/// time (each key draws a frame), then Enter.
fn other_side(shell: &mut Shell, id: &str, words: &str) {
    let choice = crate::gui::kit::probe::unique_name(|name| {
        name.starts_with(id) && !name.ends_with(":hostile")
    })
    .expect("the side selector");
    shell.click(&choice);
    shell.click("Other…");
    shell.type_text(words);
    shell.press("enter");
}

fn first_add(shell: &mut Shell) -> String {
    shell.target_starting(Query::child("encounter-results", "row-0", "id:add:"))
}

fn open_first_roster_menu(shell: &mut Shell) {
    let key = shell.read_app(|app| app.encounters.roster_slots()[0].0.clone());
    shell.click(&format!("id:roster-menu:{key}-button"));
}

/// The roster's length in the open draft.
fn roster_len(shell: &mut Shell) -> usize {
    shell.read_app(|app| app.encounters.roster_names().map_or(0, |names| names.len()))
}

/// New encounter: name it, find a creature, add it twice (Add, then Enter), type over the
/// search for a second creature, save with the button, and go back. With the paused run
/// resumed, the new encounter's Ready row menu removes it; a turn taken between the removal and
/// its Undo stays, and the Undo brings the encounter back, all in one flow.
#[test]
fn a_new_encounter_is_built_saved_and_removed() {
    let mut shell = Shell::new("encounter-build", Seed::Campaign);
    ready(&mut shell);
    let before_saved = shell.read_app(|app| app.encounters.saved_names());
    shell.click("New encounter");
    assert!(shell.encounter_editor_open());
    shell.type_text("Ashfall Crossing");
    assert_eq!(
        shell.read_app(|app| app.encounters.draft_name()),
        Some("Ashfall Crossing".to_owned())
    );
    shell.capture("encounter-build__02-new-encounter__1200x800");
    shell.click("id:participant-party");
    assert!(shown(&mut shell, "Party in roster"));
    shell.capture("encounter-build__02b-party-source__1200x800");
    let party = roster_len(&mut shell);
    shell.press("down enter");
    assert_eq!(
        roster_len(&mut shell),
        party,
        "Enter can only add a party member"
    );
    shell.click("Remove Brannoch Vale from roster");
    shell.expect_bounds("Add Brannoch Vale", "the member can return");
    assert_eq!(roster_len(&mut shell), party - 1);
    shell.click("Undo remove Brannoch Vale");
    assert_eq!(roster_len(&mut shell), party);
    shell.click("Remove Brannoch Vale from roster");
    shell.click("Add Brannoch Vale");
    assert_eq!(roster_len(&mut shell), party);
    shell.click("Undo add Brannoch Vale");
    assert_eq!(roster_len(&mut shell), party - 1);
    shell.click("Undo remove Brannoch Vale");
    assert_eq!(roster_len(&mut shell), party);
    shell.click("id:participant-creatures");
    // Issue #1149: the creature filter's choices are made once for the campaign read, and a
    // frame where nothing changed shares them while the menu is open.
    shell.click("Filter creatures");
    let made = || splat_encounters_ui::encounters::FILTER_CHOICES_MADE.with(std::cell::Cell::get);
    let before = made();
    shell.update(|_, _, cx| cx.notify());
    shell.frame_cost(3);
    assert_eq!(
        made(),
        before,
        "an unchanged frame shares the filter menu's choices"
    );
    assert!(
        made() > 0,
        "the open menu's choices were made: the count above saw the menu"
    );
    shell.click("Filter creatures");
    let search = shell.expect_unclipped("Find a creature or party member");
    shell.type_in("Find a creature or party member", "wolf");
    assert_eq!(
        search,
        shell.expect_unclipped("Find a creature or party member")
    );
    shell.expect_unclipped("Clear creature search");
    shell.expect_unclipped("Best match");
    // Each result's facts are whole: Add starts `L` after the widest of them, here Cinder
    // Wolf's package, never over it.
    let source = shell.expect_bounds("Ashen Marches", "Cinder Wolf's package");
    let add = shell.expect_bounds("Add Cinder Wolf", "Cinder Wolf's Add");
    assert!(
        add.left() >= source.right() + crate::gui::theme::L - px(0.5),
        "Add at {add:?} is clear of the package at {source:?}"
    );
    shell.capture("encounter-build__03-find-creature__1200x800");
    shell.update(|_, window, cx| {
        window.dispatch_event(crate::gui::harness::pointer::hover(add.center()), cx);
    });
    shell.wait(std::time::Duration::from_secs(1));
    let preview = shell
        .text_bounds(|words| words == "After adding Cinder Wolf · XP 200 · Low")
        .expect("the XP preview includes Cinder Wolf");
    assert_eq!(shell.expect_unclipped("Add Cinder Wolf"), add);
    assert!(
        preview.top() >= add.bottom() || preview.bottom() <= add.top(),
        "the XP preview {preview:?} must clear Add {add:?}"
    );
    shell.capture("encounter-build__03a-xp-preview__1200x800");
    // Row 8: a result says its XP beside its CR, and the results can go by challenge rating,
    // lowest first.
    let ratings = |shell: &mut Shell| -> Vec<String> {
        shell.settle();
        shell
            .texts()
            .into_iter()
            .map(|(text, _)| text)
            .filter(|text| text.starts_with("CR ") || text.starts_with("XP "))
            .collect()
    };
    shell.click_through(&[
        "Find a creature or party member",
        "id:encounter-search-clear",
    ]);
    shell.expect_unclipped("Name");
    let by_name = ratings(&mut shell);
    assert!(
        by_name
            .windows(2)
            .any(|pair| pair[0].starts_with("CR ") && pair[1].starts_with("XP ")),
        "a result's XP stands beside its CR: {by_name:?}"
    );
    shell.click("CR");
    let by_cr = ratings(&mut shell);
    assert_eq!(
        (
            by_cr.first().map(String::as_str),
            by_name.first() == by_cr.first()
        ),
        (Some("CR 0"), false),
        "by challenge rating, the lowest rating comes first: {by_cr:?}"
    );
    shell.click("Name");
    shell.type_in("Find a creature or party member", "wolf");
    let before = roster_len(&mut shell);
    let add = first_add(&mut shell);
    shell.click(&add);
    assert_eq!(
        roster_len(&mut shell),
        before + 1,
        "Add puts the creature on the roster"
    );
    shell.click("id:encounter-search-clear");
    shell.click("Recent");
    assert_eq!(first_add(&mut shell), add);
    shell.capture("encounter-build__03b-recent__1200x800");
    shell.click("Name");
    shell.type_in("Find a creature or party member", "wolf");
    // Enter adds the best match as typed, and the search keeps the keyboard.
    shell.click("Find a creature or party member");
    shell.press("enter");
    let last = |shell: &mut Shell| {
        shell.update(|root, _, _| {
            let roster = root
                .app
                .encounters
                .roster_view(&root.ctx, &root.app.party, false)
                .unwrap();
            let row = roster.rows.last().unwrap();
            (roster.count, row.name.clone(), row.count)
        })
    };
    let (participants, wolf, count) = last(&mut shell);
    assert_eq!(
        (participants, count, roster_len(&mut shell)),
        (before + 2, 2, before + 1),
        "Enter adds the best match to its last unchanged row"
    );
    assert!(shown(
        &mut shell,
        &format!("Added “{wolf}”. Count is now 2.")
    ));
    assert_eq!(
        shell.expect_unclipped("Undo"),
        shell.expect_unclipped(&format!("Undo add {wolf}")),
        "the short button keeps the full action as its accessible name"
    );
    shell.capture("encounter-build__03c-added-again__1200x800");
    shell.click(&format!("Undo add {wolf}"));
    assert_eq!(last(&mut shell), (before + 1, wolf.clone(), 1));
    shell.right_click(&add);
    shell.expect_unclipped("Add as a separate row");
    shell.click("Add as a separate row");
    assert_eq!(
        roster_len(&mut shell),
        before + 2,
        "the same creature can start a separate row"
    );
    assert_eq!(last(&mut shell), (before + 2, wolf, 1));
    // A right-click selects its row. Start a fresh search with no active result.
    shell.click("id:encounter-search-clear");
    shell.type_in("Find a creature or party member", "wolf");
    // Down from the search goes into the results (`kit::Keys`), and the active result shows its
    // mark while the search keeps the keyboard; Enter adds the active result, not the best
    // match. Shift+F10 opens the active result's menu, and a right-click on another result
    // opens that one's. A control inside a row keeps its own Enter: with the second result
    // active, Shift+Tab from the list reaches the first result's Add, and Enter adds that one.
    let found = shell.update(|root, _, _| {
        let filter = super::editor::filter(&root.ctx);
        root.app
            .encounters
            .add_view(Roster::Encounter, filter)
            .map_or_else(Vec::new, |add| {
                add.results
                    .iter()
                    .map(|row| {
                        (
                            row.name.clone(),
                            !row.in_roster && row.unavailable.is_none(),
                        )
                    })
                    .collect::<Vec<_>>()
            })
    });
    assert!(
        found.len() >= 2 && found[0].1 && found[1].1 && found[0].0 != found[1].0,
        "two results to add: {found:?}"
    );
    shell.press("down down");
    let mark = shell
        .bounds("Keyboard row")
        .expect("the active result shows its mark");
    let second = shell
        .bounds(&format!("Add {}", found[1].0))
        .expect("the second result's Add");
    assert!(
        mark.top() <= second.top() && second.bottom() <= mark.bottom(),
        "the mark is on the second result: {mark:?} {second:?}"
    );
    shell.press("shift-f10");
    shell.expect_bounds("Open in Lookup", "the active result’s menu");
    shell.press("escape enter");
    let names = shell.read_app(|app| app.encounters.roster_names().unwrap_or_default());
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
    shell.right_click(&format!("Add {}", found[0].0));
    shell.expect_bounds("Open in Lookup", "a right-click opens the same menu");
    shell.press("escape");
    shell.update(|root, window, cx| {
        let list = root.pages.encounters.results.focus_handle(cx, true);
        window.focus(&list, cx);
    });
    shell.press("down shift-tab enter");
    let names = shell.read_app(|app| app.encounters.roster_names().unwrap_or_default());
    assert_eq!(
        (names.len(), names.last()),
        (before + 4, Some(&found[0].0)),
        "Enter on the first result's Add adds the first, not the active row: {names:?}"
    );
    // Two separate Add results for the same name identify their current roster rows.
    let added = shell.update_app(|app| {
        let path = app.campaigns.active_campaign().unwrap().path;
        app.encounters
            .editor_footer(&crate::design::outcome::PaneFrame::new(), &path)
            .into_iter()
            .filter_map(|line| line.undo)
            .map(|undo| (undo.label, undo.visible))
            .collect::<Vec<_>>()
    });
    for row in [before + 2, before + 4] {
        let name = &found[0].0;
        assert!(
            added.contains(&(
                format!("Undo add {name} row {row}"),
                format!("Undo row {row}")
            )),
            "each Add points at its own row: {added:?}"
        );
    }
    // The search has the keyboard again with its words selected: typing replaces them.
    shell.type_text("cultist");
    let add = first_add(&mut shell);
    shell.click(&add);
    let names = shell.read_app(|app| app.encounters.roster_names().unwrap_or_default());
    assert_eq!(names.len(), before + 5, "{names:?}");
    assert_eq!(
        names.last().map(String::as_str),
        Some("Cultist"),
        "the typed words replaced the selected search: {names:?}"
    );
    // A new encounter starts with the party, so Add participants says so.
    assert!(
        names.iter().any(|name| name == "Brannoch Vale"),
        "{names:?}"
    );
    shell.expect_no_target("Add party", "no Add party while the party is in");
    shell.capture("encounter-build__04-creatures-added__1200x800");
    assert!(shell.encounter_dirty());
    shell.click("Save encounter");
    assert!(!shell.encounter_dirty(), "Save writes the draft");
    shell.capture("encounter-build__05-saved__1200x800");
    shell.click("id:encounter-back");
    assert!(!shell.encounter_editor_open());
    ready(&mut shell);
    let saved = shell.read_app(|app| app.encounters.saved_names());
    assert!(
        saved.iter().any(|name| name == "Ashfall Crossing"),
        "{saved:?}"
    );
    assert_eq!(saved.len(), before_saved.len() + 1);
    // The paused run resumed, then back to the list: the new encounter's Ready row menu.
    shell.click("Resume fight");
    assert!(shell.read_app(|app| app.encounters.run().is_some()));
    ready(&mut shell);
    let menu = shell.target_starting("id:menu:Encounters/Ashfall Crossing");
    shell.click(&menu);
    shell.capture("encounter-build__13-encounter-menu-remove__1200x800");
    ledger_menu_fits(&mut shell);
    shell.click("Delete encounter");
    let after = shell.read_app(|app| app.encounters.saved_names());
    assert!(
        !after.iter().any(|name| name == "Ashfall Crossing"),
        "Remove takes the new encounter away: {after:?}"
    );
    assert_eq!(after.len() + 1, saved.len(), "only that encounter goes");
    shell.capture("encounter-build__14-encounter-removed__1200x800");
    // Review of PR 1080: a quiet frame visits each removal's result once for each footer it
    // draws, for its line, and no more: two removals cost twice what one does, never a search
    // of the others for each.
    let looked = |shell: &mut Shell| {
        // An Undo or save in a parallel test can make begin_draw sweep file
        // results in every window. Only compare frames without that work.
        let mut writes = splat_campaign::changes::FileWrites::default();
        writes.changed();
        for _ in 0..10 {
            let visits = shell.frame_work(6, || crate::design::results::projection_work().looked);
            if !writes.changed() {
                return visits;
            }
        }
        panic!("file changes interrupted every sample of the removal footer");
    };
    let one = looked(&mut shell);
    // R5: removing another encounter, an unrelated object, keeps the first one's Undo: each
    // removal has its own result and its own Undo (a group's removal is the same act).
    let menu = shell.target_starting("id:menu:Encounters/Shrine of Cinders");
    shell.click(&menu);
    shell.click("Delete encounter");
    let both_gone = shell.read_app(|app| app.encounters.saved_names());
    shell.click("1 older result");
    assert_eq!(both_gone.len() + 2, saved.len(), "{both_gone:?}");
    assert!(shown(&mut shell, "Deleted encounter “Shrine of Cinders”."));
    assert!(
        shown(&mut shell, "Deleted encounter “Ashfall Crossing”."),
        "the first removal's result stays beside the second's"
    );
    shell.capture("encounter-build__14b-two-encounters-removed__1200x800");
    let two = looked(&mut shell);
    assert!(one > 0, "a quiet frame draws the removal's line");
    assert_eq!(
        two,
        2 * one,
        "quiet frames visit each removal's result once a footer: {one} then {two}"
    );
    // A turn between the removal and its Undo stays.
    shell.show_page(Page::Run);
    let turn = shell.read_run(|run| run.strip().current);
    shell.click("Next turn");
    let next = shell.read_run(|run| run.strip().current);
    assert_ne!(next, turn, "Next turn moves the turn");
    ready(&mut shell);
    shell.click_through(&["1 older result", "Undo delete encounter Ashfall Crossing"]);
    let back: Vec<String> = saved
        .iter()
        .filter(|name| *name != "Shrine of Cinders")
        .cloned()
        .collect();
    assert_eq!(
        shell.read_app(|app| app.encounters.saved_names()),
        back,
        "Ashfall Crossing is back; Shrine of Cinders stays removed"
    );
    // The other removal's result stays, with its Undo; the first one's words go with its data.
    assert!(shown(&mut shell, "Deleted encounter “Shrine of Cinders”."));
    assert!(!shown(&mut shell, "Deleted encounter “Ashfall Crossing”."));
    shell.click("Undo delete encounter Shrine of Cinders");
    assert_eq!(shell.read_app(|app| app.encounters.saved_names()), saved);
    assert_eq!(
        shell.read_run(|run| run.strip().current),
        next,
        "Undo delete encounter leaves the turn taken between"
    );
    // Review of PR 1080: a removal's result belongs to the note, its id and its path. A sync
    // that puts the note back with other words ends it, so the next removal's Undo puts back
    // the newer words; a sync of its id to another path ends it too, and no Undo makes a
    // second note with that id.
    let ashfall = shell.read_app(|app| {
        let campaign = app.campaigns.active_campaign().unwrap();
        campaign.path.join("Encounters/Ashfall Crossing.md")
    });
    let words = std::fs::read_to_string(&ashfall).expect("Ashfall Crossing's file");
    let synced = format!("{words}Synced words.\n");
    let remove_ashfall = |shell: &mut Shell| {
        let menu = shell.target_starting("id:menu:Encounters/Ashfall Crossing");
        shell.click(&menu);
        shell.click("Delete encounter");
        assert!(!ashfall.exists(), "Remove takes the file away");
    };
    remove_ashfall(&mut shell);
    std::fs::write(&ashfall, "Another note without an encounter ID.").unwrap();
    reload(&mut shell);
    assert!(
        !shown(&mut shell, "Deleted encounter “Ashfall Crossing”."),
        "An occupied path ends the removal even without an encounter ID"
    );
    std::fs::write(&ashfall, &synced).unwrap();
    reload(&mut shell);
    remove_ashfall(&mut shell);
    shell.click("Undo delete encounter Ashfall Crossing");
    assert_eq!(
        std::fs::read_to_string(&ashfall).unwrap(),
        synced,
        "Undo puts back the words its own removal took"
    );
    remove_ashfall(&mut shell);
    let moved = ashfall.with_file_name("Ashfall Moved.md");
    std::fs::write(&moved, &synced).unwrap();
    reload(&mut shell);
    assert!(
        !shown(&mut shell, "Deleted encounter “Ashfall Crossing”."),
        "its id at another path ends its removal's result"
    );
    std::fs::rename(&moved, &ashfall).unwrap();
    reload(&mut shell);
    assert_eq!(shell.read_app(|app| app.encounters.saved_names()), saved);
    // Enter opens the selected encounter. Starting a fight always takes a separate choice.
    shell.click("Select Shrine of Cinders");
    assert!(!shell.encounter_editor_open());
    shell.press("enter");
    assert!(shell.encounter_editor_open());
    shell.click("id:encounter-back");
    shell.click("Edit Shrine of Cinders");
    assert!(shell.encounter_editor_open(), "Edit opens the encounter");
    shell.click("id:encounter-back");
    ready(&mut shell);
    // Duplicate: a new note with its own id and the next free name, opened, with a result
    // whose Undo removes it. Each copy owns its result: the Undo of the first keeps the
    // second's, and a copy changed since refuses its Undo with the reason.
    let encounters = shell.read_app(|app| {
        let campaign = app.campaigns.active_campaign().unwrap();
        campaign.path.join("Encounters")
    });
    let id_line = |text: &str| {
        text.lines()
            .find(|line| line.starts_with("splat_id:"))
            .map(str::to_owned)
    };
    let duplicate = |shell: &mut Shell| {
        let menu = shell.target_starting("id:menu:Encounters/Shrine of Cinders.md");
        shell.click(&menu);
        shell.click("Duplicate");
        assert!(shell.read(|root| root.app.encounters.editor_open()));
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
    assert!(plain.contains("repeatable"), "{plain}");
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
    assert_eq!(
        shell.read(|root| root.app.encounters.draft_name()),
        Some("Shrine of Cinders copy".to_owned()),
        "the copy opens"
    );
    assert!(
        shown(
            &mut shell,
            "Made “Shrine of Cinders copy” from “Shrine of Cinders”."
        ),
        "the copy's editor shows its result"
    );
    let source = std::fs::read_to_string(&shrine)
        .unwrap()
        .replace("\r\n", "\n");
    let copy = std::fs::read_to_string(encounters.join("Shrine of Cinders copy.md")).unwrap();
    assert_ne!(id_line(&copy), id_line(&source), "the copy has its own id");
    assert!(!copy.contains('\r'), "the copy has `\\n` line endings");
    let parse = |path: &str, text: &str| splat_content::content::Entry::parse(path, text).unwrap();
    let (from, made) = (
        parse("Encounters/Shrine of Cinders.md", &source),
        parse("Encounters/Shrine of Cinders copy.md", &copy),
    );
    let setup = |entry: &splat_content::content::Entry| {
        let mut setup = entry.fields["splat_encounter"].clone();
        let repeatable = setup.as_mapping_mut().unwrap().remove("repeatable");
        (setup, repeatable)
    };
    let ((from_setup, from_repeat), (made_setup, made_repeat)) = (setup(&from), setup(&made));
    assert_eq!(
        (from.key.is_some(), from_repeat.is_some()),
        (true, true),
        "the source has a key and Keep in Ready when played"
    );
    assert_eq!(
        (made.key.clone(), made_repeat),
        (None, None),
        "the copy has no key, and is not kept in Ready when played"
    );
    assert_eq!(
        made_setup, from_setup,
        "the copy has the same roster and sides"
    );
    let prose = splat_content::content::list_formats::prose;
    assert_eq!(
        prose(&made),
        prose(&from),
        "the copy has the same notes and loot"
    );
    assert!(prose(&made).contains("- Iron key"), "{}", prose(&made));
    assert!(
        copy.contains(&format!("\nsplat_origin: {}\n", from.id)),
        "the copy names its source: {copy}"
    );
    // A saved run of the copy keeps its file: its Undo refuses, as Remove does.
    shell.update_app(|app| {
        app.encounters
            .simulate_ended_run("Shrine of Cinders copy", true);
    });
    shell.click("Undo copy encounter Shrine of Cinders copy");
    assert!(
        encounters.join("Shrine of Cinders copy.md").exists(),
        "a copy a saved run needs stays"
    );
    assert!(shown(
        &mut shell,
        "Nothing was put back. Its saved fights keep it. Delete them first. \
         Made “Shrine of Cinders copy” from “Shrine of Cinders”."
    ));
    shell.update_app(|app| {
        app.encounters
            .simulate_ended_run("Shrine of Cinders copy", false);
    });
    shell.click("id:encounter-back");
    ready(&mut shell);
    duplicate(&mut shell);
    assert_eq!(
        shell.read(|root| root.app.encounters.draft_name()),
        Some("Shrine of Cinders copy 2".to_owned()),
        "a second copy takes the next free name"
    );
    shell.click("id:encounter-back");
    ready(&mut shell);
    shell.expect_no_target(
        "Undo copy encounter Shrine of Cinders copy",
        "the latest copy comes first",
    );
    shell.click_through(&[
        "1 older result",
        "Undo copy encounter Shrine of Cinders copy",
    ]);
    let names = shell.read_app(|app| app.encounters.saved_names());
    assert!(
        !names.iter().any(|name| name == "Shrine of Cinders copy")
            && names.iter().any(|name| name == "Shrine of Cinders copy 2"),
        "Undo removes its own copy only: {names:?}"
    );
    assert!(shown(
        &mut shell,
        "Made “Shrine of Cinders copy 2” from “Shrine of Cinders”."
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
    let refused = "Nothing was put back. Shrine of Cinders copy 2.md changed on disk. No outside \
                   edit was replaced. Check the note first. \
                   Made “Shrine of Cinders copy 2” from “Shrine of Cinders”.";
    assert!(shown(&mut shell, refused));
    reload(&mut shell);
    assert!(
        !shown(&mut shell, refused),
        "Reload ends the changed copy’s result"
    );
    std::fs::remove_file(&second).unwrap();
    reload(&mut shell);
    ready(&mut shell);
    duplicate(&mut shell);
    shell.click("id:encounter-back");
    ready(&mut shell);
    std::fs::remove_file(encounters.join("Shrine of Cinders copy.md")).unwrap();
    reload(&mut shell);
    ready(&mut shell);
    assert!(
        !shown(
            &mut shell,
            "Made “Shrine of Cinders copy” from “Shrine of Cinders”."
        ),
        "A missing copy ends its result"
    );
    assert_eq!(shell.read(|root| root.app.encounters.saved_names()), saved);
    // The editor of the encounter whose run is open says what is true, and offers the next
    // step: Back to fight, not `Pause or close the open fight first.`.
    let edit = shell.read_app(|app| {
        format!(
            "id:edit:{}",
            app.encounters.run().unwrap().path().unwrap().display()
        )
    });
    shell.click(&edit);
    assert!(shell.encounter_editor_open());
    assert!(
        !shown(&mut shell, splat_encounters_ui::encounters::BLOCKED_BY_RUN),
        "the editor of the open run's encounter offers Back to fight"
    );
    // The window strip has its own Back to fight. Check the editor's action.
    let clean_start = shell.expect_unclipped("id:encounter-start");
    assert!(crate::gui::kit::probe::find_all("Back to fight").contains(&clean_start));
    // Keep in Ready brings it to Ready during its run. A changed draft is saved on the way,
    // and the word says so.
    shell.click("Keep in Ready when played");
    let start = shell.expect_unclipped("id:encounter-start");
    assert_eq!(
        start.size.width, clean_start.size.width,
        "Start keeps its width through the first edit"
    );
    assert!(!crate::gui::kit::probe::find_all("Back to fight").contains(&start));
    assert_eq!(start, shell.expect_unclipped("Save and return to fight"));
    shell.click("Save and return to fight");
    assert_eq!(shell.page(), crate::Page::Run);
    // T6: Remove stays in the menu of an encounter that a saved run keeps, blocked: a press
    // removes nothing.
    assert!(!shell.encounter_dirty());
    shell.click("View encounters");
    assert_eq!(shell.page(), Page::Encounters);
    assert!(
        !shell.encounter_editor_open(),
        "a saved draft returns to the list"
    );
    assert!(shell.read_app(|app| app.encounters.run().is_some()));
    shell.click_starting("id:menu:Encounters/Bridge Ambush");
    shell.click("Delete encounter");
    assert_eq!(
        shell.read_app(|app| app.encounters.saved_names()),
        saved,
        "a blocked Remove removes nothing"
    );

    // Shared groups can join either encounter. Only the source owns Shrine Reserve.
    let mut shell = Shell::new("encounter-build", Seed::OwnedGroups);
    ready(&mut shell);
    let group = shell
        .campaign()
        .path
        .join("Encounter Groups/Shrine Reserve.md");
    let original = std::fs::read(&group).unwrap();
    duplicate(&mut shell);
    reads_done(&mut shell);
    assert!(shown(
        &mut shell,
        "Made “Shrine of Cinders copy” from “Shrine of Cinders”. One group stayed with the original."
    ));
    let groups = |shell: &mut Shell| {
        shell.update(|root, _, _| {
            let page = &mut root.app.encounters;
            assert_eq!(page.find_groups("Rival Team").unwrap().len(), 1);
            page.owned_groups(&root.ctx).unwrap().count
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

/// A roster row's menu moves, duplicates and removes it; Ctrl+S saves; Discard brings the
/// saved encounter back and its Undo the draft.
#[test]
fn the_roster_menu_ctrl_s_and_discard_with_undo() {
    let mut shell = Shell::new("encounter-build", Seed::Campaign);
    shell.block_campaign_drafts();
    ready(&mut shell);
    let path = shell.read_app(|app| app.encounters.paused_run().unwrap().path.clone());
    let edit = format!("id:edit:{}", path.display());
    shell.click(&edit);
    assert!(shell.read(|root| root.app.encounters.editor_open()));
    let names = shell.read_app(|app| app.encounters.roster_names().unwrap_or_default());
    // Facts have at least their measured room. The actions stay at the pane edge.
    shell.settle();
    shell.expect_no_target("Facts of row 1", "the party starts folded");
    shell.click("id:roster-party");
    shell.expect_bounds("Facts of row 1", "the first party member is available");
    let edits: Vec<_> = crate::gui::kit::probe::names()
        .into_iter()
        .filter(|name| name.starts_with("id:roster-edit:"))
        .filter_map(|name| shell.bounds(&name))
        .collect();
    assert!(edits.len() >= 2, "each row has its Edit");
    assert!(
        edits.iter().all(|edit| edit.left() == edits[0].left()),
        "one column: {edits:?}"
    );
    let facts: Vec<_> = (1..=names.len())
        .filter_map(|at| shell.bounds(&format!("Facts of row {at}")))
        .collect();
    let widest = facts
        .iter()
        .map(|facts| facts.size.width)
        .fold(px(0.0), gpui::Pixels::max);
    let measured = shell.update(|root, window, _| {
        let ctx = root.ctx.clone();
        let linked = root
            .app
            .campaigns
            .active_campaign()
            .is_some_and(|active| active.dndbeyond_campaign_id.is_some());
        root.app
            .encounters
            .roster_view(&ctx, &root.app.party, linked)
            .map(|roster| {
                roster
                    .rows
                    .iter()
                    .map(|row| super::editor::facts_width(window, row))
                    .fold(px(0.0), gpui::Pixels::max)
            })
            .unwrap_or_default()
    });
    assert!(
        widest > measured,
        "the facts take the spare width before the actions: {widest:?} for {measured:?}"
    );
    assert!(
        facts
            .iter()
            .all(|row| row.size.height == facts[0].size.height),
        "no row's facts wrap: {facts:?}"
    );
    for (facts, edit) in facts.iter().zip(&edits) {
        let gap = f32::from(edit.left() - facts.left() - widest);
        assert!(
            (gap - f32::from(crate::gui::theme::L)).abs() < 1.5,
            "Edit stands L after the widest facts: {gap}"
        );
    }
    // The columns are measured again only when their words change: quiet frames do no
    // measuring; moving a row (its number) does.
    let measured = || super::editor::COLUMNS_MEASURED.get();
    let before = measured();
    shell.frame_cost(5);
    assert_eq!(measured(), before, "quiet frames measure no column");
    // Move the first row down.
    open_first_roster_menu(&mut shell);
    assert!(shell.shows_text("Alt+Up") && shell.shows_text("Alt+Down"));
    shell.click("Move down");
    assert!(measured() > before, "a moved row is measured again");
    let moved = shell.read_app(|app| app.encounters.roster_names().unwrap_or_default());
    assert_eq!(moved[1], names[0], "Move down swaps the first two rows");
    assert_eq!(moved[0], names[1]);
    let other = shell.read_app(|app| app.encounters.roster_slots()[0].0.clone());
    shell.update_app(|app| {
        app.encounters
            .edit_draft(|draft| draft.initiative_group(&other, "Keep this"))
    });
    shell.click(&format!("Undo move {}", names[0]));
    let restored = shell.read_app(|app| app.encounters.roster_slots());
    assert_eq!(
        (&restored[1].0, restored[1].1.as_deref()),
        (&other, Some("Keep this")),
        "Undo move keeps the other row's edit"
    );
    open_first_roster_menu(&mut shell);
    shell.click("Move down");
    shell.drag_target("Drag row 1", "Drag row 2");
    assert_eq!(
        shell.read_app(|app| app.encounters.roster_names().unwrap()),
        names,
        "drag moves the roster row to its target"
    );
    shell.press("alt-up");
    assert_eq!(
        shell.read_app(|app| app.encounters.roster_names().unwrap()),
        moved,
        "the dragged roster row keeps keyboard focus"
    );
    // Characters are unique. The second enemy can still move past the copy.
    open_first_roster_menu(&mut shell);
    shell.expect_no_target("Duplicate", "a character has only one place in the roster");
    shell.press("escape");
    let monster = names.len() - 2;
    let key = shell.read_app(|app| app.encounters.roster_slots()[monster].0.clone());
    shell.click(&format!("id:roster-menu:{key}-button"));
    shell.click("Duplicate");
    assert_eq!(roster_len(&mut shell), names.len() + 1);
    let duplicated = shell.read_app(|app| app.encounters.roster_names().unwrap_or_default());
    shell.click(&format!("Undo add {}", duplicated[monster]));
    assert_eq!(
        shell.read_app(|app| app.encounters.roster_names().unwrap()),
        moved,
        "Undo removes the whole duplicate"
    );
    shell.click(&format!("id:roster-menu:{key}-button"));
    shell.click("Duplicate");
    shell.press("alt-down");
    let shifted = shell.read_app(|app| app.encounters.roster_names().unwrap_or_default());
    assert_eq!(
        shifted[monster + 2],
        duplicated[monster + 1],
        "the duplicate keeps keyboard focus"
    );
    assert_eq!(
        shifted[monster + 1],
        duplicated[monster + 2],
        "Alt+Down moves only the copy"
    );
    shell.press("alt-up");
    assert_eq!(
        shell.read_app(|app| app.encounters.roster_names()),
        Some(duplicated.clone())
    );
    open_first_roster_menu(&mut shell);
    shell.click("Remove");
    assert_eq!(roster_len(&mut shell), names.len());
    shell.click(&format!("Undo remove {}", duplicated[0]));
    assert_eq!(
        shell.read_app(|app| app.encounters.roster_names()),
        Some(duplicated.clone()),
        "Undo restores the first row at the front"
    );
    // Review of PR 1080: each removed row owns its result with the draft, by its own key.
    // Remove two rows and edit a row that stays; Undo of the first removal puts it back at its
    // place, the second stays removed with its own Undo, and the edit stays.
    let rows = shell.read_app(|app| app.encounters.roster_slots());
    let key = |at: usize| rows[at].0.clone();
    let (a, b, survivor) = (key(2), key(3), key(0));
    let (a_name, b_name) = (duplicated[2].clone(), duplicated[3].clone());
    assert_ne!(a_name, b_name, "two rows the Undos can name apart");
    for row in [&a, &b] {
        shell.click(&format!("id:roster-menu:{row}-button"));
        shell.click("Remove");
    }
    shell.update_app(|app| {
        app.encounters
            .edit_draft(|edit| edit.initiative_group(&survivor, "Wolves"));
    });
    assert!(shown(&mut shell, &format!("Removed “{b_name}”.")));
    shell.expect_no_target(
        &format!("Undo remove {a_name}"),
        "an older result starts folded",
    );
    shell.click("3 older results");
    assert!(
        shown(&mut shell, &format!("Removed “{a_name}”.")),
        "removing another row keeps the first row's result"
    );
    shell.click(&format!("Undo remove {a_name}"));
    let slots = shell.read_app(|app| app.encounters.roster_slots());
    let keys: Vec<&String> = slots.iter().map(|(key, _)| key).collect();
    let without_b: Vec<&String> = rows
        .iter()
        .map(|(key, _)| key)
        .filter(|key| **key != b)
        .collect();
    assert_eq!(
        keys, without_b,
        "the first row is back at its place; the second stays out"
    );
    assert_eq!(
        slots[0].1.as_deref(),
        Some("Wolves"),
        "the edit of a row that stayed stays"
    );
    assert!(shown(&mut shell, &format!("Removed “{b_name}”.")));
    shell.click(&format!("Undo remove {b_name}"));
    let slots = shell.read_app(|app| app.encounters.roster_slots());
    assert_eq!(
        slots.iter().map(|(key, _)| key).collect::<Vec<_>>(),
        rows.iter().map(|(key, _)| key).collect::<Vec<_>>(),
        "both rows are back, each at its place"
    );
    open_first_roster_menu(&mut shell);
    shell.click("Remove");
    assert_eq!(roster_len(&mut shell), names.len());
    shell.capture("encounter-build__06-roster-changed__1200x800");
    // Discard: the saved roster comes back, with an Undo that brings the draft back.
    shell.click("Discard");
    let back = shell.read_app(|app| app.encounters.roster_names().unwrap_or_default());
    assert_eq!(back, names, "Discard brings back the saved encounter");
    shell.click_starting("Undo ");
    let again = shell.read_app(|app| app.encounters.roster_names().unwrap_or_default());
    assert_eq!(again[0], names[0], "Undo discard brings back the draft");
    // Ctrl+S waits while a menu is open over the editor: nothing saves beneath it.
    assert!(shell.encounter_dirty());
    open_first_roster_menu(&mut shell);
    assert!(shell.read_window(crate::gui::kit::menu::any_open));
    shell.press("ctrl-s");
    assert!(
        shell.encounter_dirty(),
        "Ctrl+S under an open menu saves nothing"
    );
    shell.press("escape");
    assert!(!shell.read_window(crate::gui::kit::menu::any_open));
    // So does the close prompt, the window's own modal.
    assert!(!shell.close_window());
    shell.press("ctrl-s");
    assert!(
        shell.encounter_dirty(),
        "Ctrl+S under the close prompt saves nothing"
    );
    shell.click("Keep editing");
    // Ctrl+S saves it.
    shell.press("ctrl-s");
    assert!(!shell.encounter_dirty(), "Ctrl+S saves");
    // The window's Back and Forward go between two saved encounters and the list. Unsaved
    // words hold the editor: a step refuses, says why, and the history does not move.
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
    assert_eq!(
        open(&mut shell),
        None,
        "Alt+Left closes the editor to the list"
    );
    shell.press("alt-left");
    assert_eq!(
        open(&mut shell),
        Some(first),
        "Alt+Left opens the first encounter"
    );
    shell.press("alt-right alt-right");
    assert_eq!(
        open(&mut shell),
        Some(second),
        "Alt+Right returns to the second"
    );
    // Back to the first, with the list and the second ahead; unsaved words hold it.
    shell.press("alt-left alt-left");
    assert_eq!(
        open(&mut shell),
        Some(first),
        "Back twice returns to the first"
    );
    shell.click("id:roster-menu:actor_wolf_1-button");
    shell.click("Move down");
    assert!(shell.encounter_dirty());
    shell.press("alt-right");
    assert_eq!(
        open(&mut shell),
        Some(first),
        "Forward keeps the encounter with unsaved changes"
    );
    assert!(shell.encounter_dirty(), "the changes stay");
    shell.press("ctrl-s alt-right");
    assert_eq!(
        open(&mut shell),
        None,
        "after the save, Forward goes where it would have: the list"
    );
    shell.press("alt-right");
    assert_eq!(open(&mut shell), Some(second));
    shell.click("id:roster-menu:actor_cultist_1-button");
    shell.click("Remove");
    assert!(shell.encounter_dirty());
    shell.click_through(&["Timeline", "Party", "id:nav-back"]);
    assert_eq!(shell.page(), crate::Page::Timeline);
    shell.right_click("id:nav-back");
    shell.press("down down enter");
    assert_eq!(shell.page(), crate::Page::Encounters);
    assert_eq!(
        open(&mut shell),
        Some(second),
        "the draft blocks the jump to the first encounter"
    );
    assert!(shell.encounter_dirty());
    shell.click_through(&["id:nav-forward", "id:nav-forward"]);
    assert_eq!(
        shell.page(),
        crate::Page::Party,
        "the blocked jump preserves Forward"
    );
}

/// A saved group (Rival Team) opens from the list with its member's changes in one summary; a
/// member's count changes; a member's removal has an Undo in the footer; Save group writes it; Back
/// returns to the list.
#[test]
fn a_group_is_edited_and_saved() {
    let mut shell = Shell::new("encounter-groups", Seed::Groups);
    ready(&mut shell);
    // Groups shows its members only while its tab is selected.
    shell.settle();
    assert!(
        crate::gui::kit::probe::names()
            .iter()
            .all(|name| !name.starts_with("id:edit-group:")),
        "Groups starts closed"
    );
    shell.click_starting("Groups ");
    // The content issue is a closed warning disclosure with its count.
    assert!(!shell.read(|root| root.pages.encounters.issues_open));
    shell.capture("encounter-groups__01-groups-in-the-list__1200x800");
    shell.click("Select Lost Patrol");
    assert!(shell.shows_text("Check members"));
    assert!(!shell.shows_text("Cannot join"));
    shell.capture("encounter-groups__01b-partial__1200x800");
    shell.click("1 content issue to repair");
    assert!(shell.read(|root| root.pages.encounters.issues_open));
    shell.click_starting("id:menu:Encounter Groups/Rival Team.md");
    shell.click("Duplicate");
    let copy = shell
        .campaign()
        .path
        .join("Encounter Groups/Rival Team copy.md");
    assert!(copy.is_file());
    let copied = shell.read_app(|app| app.encounters.group_members().unwrap());
    shell.click("Undo copy group Rival Team copy");
    assert!(!copy.exists());
    open_group(&mut shell, "Rival Team");
    assert_eq!(
        shell.read_app(|app| app.encounters.group_members().unwrap()),
        copied
    );
    assert_eq!(
        shell.read_app(|app| app.encounters.group_open()),
        Some(false)
    );
    shell.expect_bounds(
        "Changed · 1 to add by hand",
        "a member's changes stay in one summary until their editor opens",
    );
    shell.capture("encounter-groups__02-group-editor__1200x800");
    let count = shell.expect_bounds("How many of Rival Captain", "the first member’s count");
    let edit = shell.expect_bounds("id:member-edit-0", "the first member’s Edit");
    let facts = shell.expect_bounds("Changed · 1 to add by hand", "the member’s details");
    assert!(
        count.top() < facts.bottom() && edit.top() < facts.bottom(),
        "count and Edit share the member row"
    );
    shell.click_through(&["id:member-menu-0-button", "Open in Lookup"]);
    shell.expect_index();
    shell.expect_bounds("Close Lookup", "the renamed member opens its creature");
    shell.click("Close Lookup");
    let members = shell.read_app(|app| app.encounters.group_members().unwrap_or_default());
    assert!(
        shell.shows_text(&format!("{} Rivals", crate::gui::icons::GROUP)),
        "member facts show the side and its icon"
    );
    shell.drag_target("Drag row 1", "Drag row 2");
    assert_eq!(
        shell.read_app(|app| app.encounters.group_members().unwrap())[1],
        members[0],
        "drag moves the group member to its target"
    );
    shell.press("alt-up");
    assert_eq!(
        shell.read_app(|app| app.encounters.group_members().unwrap()),
        members,
        "the dragged member keeps keyboard focus"
    );
    shell.click("id:member-count-1-more");
    shell.click("Undo move Rival Captain");
    let restored = shell.read_app(|app| app.encounters.group_members().unwrap());
    assert_eq!(
        (&restored[0].0, restored[0].1),
        (&members[1].0, members[1].1 + 1),
        "Undo move keeps the other member's count"
    );
    shell.click("id:member-count-0-less");
    shell.drag_target("Drag row 2", "Drag row 1");
    shell.click("id:member-count-0-more");
    let more = shell.read_app(|app| app.encounters.group_members().unwrap_or_default());
    assert_eq!(more[0].1, members[0].1 + 1, "+ adds one to the count");
    // The count's well keeps the DM's words while they type: cleared, then `12`, is 12.
    shell.click("How many of Rival Captain");
    shell.press("ctrl-a backspace");
    shell.type_text("12");
    let typed = shell.read_app(|app| app.encounters.group_members().unwrap_or_default());
    assert_eq!(typed[0].1, 12, "a cleared count takes the typed 12");
    shell.press("enter");
    shell.click_through(&["id:member-menu-0-button", "Duplicate"]);
    let duplicated = shell.read_app(|app| app.encounters.group_members().unwrap());
    assert_eq!(duplicated.len(), typed.len() + 1);
    assert_eq!(duplicated[1], typed[0]);
    shell.click("Undo add Rival Captain");
    assert_eq!(
        shell.read_app(|app| app.encounters.group_members().unwrap()),
        typed
    );
    assert_eq!(
        shell.read_app(|app| app.encounters.group_open()),
        Some(true)
    );
    // A, an unrelated B, Undo of A (AGENTS.md): the member gets a change of its own, is
    // removed, the notes change after it; Undo brings the member back whole (its count and its
    // change) and the notes keep their new words.
    let change = shell.target_starting("id:member-change-");
    let index: usize = change
        .rsplit('-')
        .next()
        .and_then(|at| at.parse().ok())
        .expect("the member's index");
    shell.click(&change);
    shell.click_starting("id:changes-how:AC:");
    shell.click(Query::menu("Add"));
    shell.click("Done with changes");
    let target = shell.update_app(move |app| {
        app.encounters.group_frame(None).unwrap().fields.members[index].target
    });
    let member_ac = move |shell: &mut Shell| {
        shell.read_app(move |app| {
            use splat_encounters_ui::encounters::model::ChangesOf;
            app.encounters
                .changes_form(&ChangesOf::Member(target))
                .and_then(|form| {
                    form.rows
                        .iter()
                        .find(|row| row.label == "AC")
                        .map(|row| (row.how, row.number))
                })
        })
    };
    let changed = member_ac(&mut shell);
    assert_eq!(
        changed.map(|(how, _)| how),
        Some(splat_encounters_ui::encounters::model::ChangeHow::Add),
        "the member's own change"
    );
    let whole = shell.read_app(|app| app.encounters.group_members().unwrap_or_default());
    shell.click(&format!("id:member-menu-{index}-button"));
    shell.click("Remove");
    let fewer = shell.read_app(|app| app.encounters.group_members().unwrap_or_default());
    assert_eq!(
        fewer.len() + 1,
        members.len(),
        "Remove takes the member away"
    );
    shell.capture("encounter-groups__10-group-member-removed-with-undo__1200x800");
    shell.click("Group notes");
    shell.press("ctrl-end");
    shell.type_text(" Watch the bridge.");
    assert!(
        shell.shows_text("Draft only"),
        "Group notes stay in the draft until Save"
    );
    let notes = |shell: &mut Shell| {
        shell.update_app(|app| {
            app.encounters
                .group_frame(None)
                .map(|view| view.fields.notes.snapshot.words)
                .unwrap_or_default()
        })
    };
    let typed = notes(&mut shell);
    assert!(typed.ends_with("Watch the bridge."), "{typed:?}");
    shell.click_starting("Undo ");
    let back = shell.read_app(|app| app.encounters.group_members().unwrap_or_default());
    assert_eq!(
        back, whole,
        "Undo brings the member back in its place, with its count"
    );
    assert_eq!(member_ac(&mut shell), changed, "and with its own change");
    assert_eq!(notes(&mut shell), typed, "the notes typed after it stay");
    shell.click("Group notes");
    shell.press("ctrl-a ctrl-b");
    let bold = format!("**{typed}**");
    assert_eq!(notes(&mut shell).as_ref(), bold, "bold in group notes");
    shell.press("ctrl-z");
    assert_eq!(notes(&mut shell), typed, "Undo takes back only the bold");
    shell.press("ctrl-shift-z");
    assert_eq!(notes(&mut shell).as_ref(), bold, "Redo restores the bold");
    // Belongs to is a searchable picker: part of a name, then Enter, and the group belongs to
    // that encounter. The shrine's id is the one in its note.
    let belongs = shell.target_starting("id:group-belongs:");
    shell.click(&belongs);
    shell.type_text("cind");
    shell.expect_no_target("Bridge Ambush", "the search filters the encounters");
    shell.capture("encounter-groups__11-belongs-to-search__1200x800");
    shell.press("enter");
    shell.click("Save group");
    assert_eq!(
        shell.read_app(|app| app.encounters.group_open()),
        Some(false),
        "saved"
    );
    let root = shell.campaign().path;
    let shrine = std::fs::read_to_string(root.join("Encounters/Shrine of Cinders.md")).unwrap();
    let shrine = splat_content::content::Entry::parse("Encounters/Shrine.md", &shrine).unwrap();
    let text = std::fs::read_to_string(root.join("Encounter Groups/Rival Team.md")).unwrap();
    assert!(text.contains(&bold), "the group saves the formatted words");
    let group =
        splat_content::content::Entry::parse("Encounter Groups/Rival Team.md", &text).unwrap();
    assert_eq!(
        group.fields["splat_encounter_group"]["encounter"]["id"].as_str(),
        Some(shrine.id.to_string().as_str()),
        "the saved group belongs to the shrine: {text}"
    );
    shell.click("id:group-back");
    assert_eq!(shell.read_app(|app| app.encounters.group_open()), None);
}

/// New group: an empty group cannot be saved; a creature from the search makes it savable.
#[test]
fn a_new_group_needs_a_creature() {
    let mut shell = Shell::new("encounter-groups", Seed::Groups);
    ready(&mut shell);
    shell.type_in("New group", "Ash Pack");
    shell.click("Save group");
    assert_eq!(
        shell.read_app(|app| app.encounters.group_members()),
        Some(Vec::new()),
        "an empty group is not saved"
    );
    shell.type_in("Find a creature", "wolf");
    shell.capture("encounter-groups__08-group-find-creature__1200x800");
    shell.click("Add Wolf");
    assert_eq!(
        shell.read_app(|app| app.encounters.group_members().map(|m| m.len())),
        Some(1)
    );
    let one = shell.read_app(|app| app.encounters.group_members().unwrap());
    shell.replace_in("Find a creature", "wolf");
    shell.press("enter");
    assert_eq!(
        shell.read_app(|app| app.encounters.group_members().unwrap()[0].1),
        2
    );
    shell.replace_in("Group name", "Grey Pack");
    shell.capture("encounter-groups__08b-add-again__1200x800");
    shell.click("Undo add Wolf");
    assert_eq!(
        shell.read_app(|app| app.encounters.group_members()),
        Some(one)
    );
    let footer = |shell: &mut Shell| -> Vec<String> {
        shell.update_app(|app| {
            let root_path = app.campaigns.active_campaign().unwrap().path;
            app.encounters
                .group_footer(&crate::design::outcome::PaneFrame::new(), &root_path)
                .into_iter()
                .map(|line| line.words)
                .collect()
        })
    };
    let name = |shell: &mut Shell| {
        shell.update_app(|app| {
            app.encounters
                .group_frame(None)
                .map(|view| view.name)
                .unwrap_or_default()
        })
    };
    // #1210: Save refuses a blank name, and the footer says why only while the name is blank.
    assert_eq!(
        name(&mut shell),
        "Grey Pack",
        "Undo add keeps the name edit"
    );
    shell.click("Group name");
    shell.press("ctrl-a backspace ctrl-s");
    assert_eq!(
        footer(&mut shell),
        ["Enter a group name."],
        "blank name refused"
    );
    shell.type_text("Ash Pack");
    assert_eq!(name(&mut shell), "Ash Pack");
    assert_eq!(
        footer(&mut shell),
        Vec::<String>::new(),
        "a name ends the refusal's words"
    );
    shell.press("ctrl-z");
    assert_eq!(name(&mut shell), "", "Undo takes the typed name away");
    assert_eq!(
        footer(&mut shell),
        ["Enter a group name."],
        "Undo of the name brings the refusal's words back"
    );
    shell.press("ctrl-shift-z");
    assert_eq!(name(&mut shell), "Ash Pack");
    shell.press("ctrl-s");
    let lines = footer(&mut shell);
    assert_eq!(
        shell.read_app(|app| app.encounters.group_open()),
        Some(false),
        "Ctrl+S saves: {lines:?}"
    );
    shell.capture("encounter-groups__09-group-saved__1200x800");
    // A rejected count follows its member through a move and a restart.
    shell.click("id:group-back");
    open_group(&mut shell, "Rival Team");
    let path = shell.campaign().path.join("Encounter Groups/Rival Team.md");
    let text = || std::fs::read_to_string(&path).unwrap();
    let original = text();
    let captain = "How many of Rival Captain";
    shell.replace_in(captain, "101");
    shell.press("ctrl-s");
    shell.click("Save group");
    assert!(text() == original, "group saved a prefix");
    shell.drag_target("Drag row 1", "Drag row 2");
    shell.click_through(&[
        "id:member-menu-1-button",
        "Remove",
        "id:member-count-0-more",
    ]);
    shell.click_starting("Undo remove ");
    shell.capture("encounter-groups__09b-moved-count__1200x800");
    shell = shell.reopen("encounter-groups");
    ready(&mut shell);
    shell.click(captain);
    shell.press("ctrl-a ctrl-c");
    assert_eq!(
        shell.clipboard_text().as_deref(),
        Some("101"),
        "the moved member keeps its count"
    );
    shell.type_text("10");
    shell.press("ctrl-s");
    let saved = text();
    let group =
        splat_content::content::Entry::parse("Encounter Groups/Rival Team.md", &saved).unwrap();
    let members = &group.fields["splat_encounter_group"]["members"];
    assert_eq!(
        members[0]["count"].as_u64(),
        Some(3),
        "Undo keeps the other count"
    );
    assert_eq!(
        members[1]["count"].as_u64(),
        Some(10),
        "the corrected member saves"
    );
}

/// Ordinary results fit beside Add, in one column just inside the scroll lane.
fn compact_adds(shell: &mut Shell) {
    let name = shell.expect_unclipped("Adult Black Dragon");
    let add = shell.expect_unclipped("Add Adult Black Dragon");
    let next = shell.expect_unclipped("Add Adult Blue Dragon");
    let right = shell.expect_unclipped("Results").right() - crate::gui::theme::SCROLL_BAR_WIDTH;
    assert!(
        add.left() >= name.right() && add.top() < name.bottom(),
        "Add {add:?} belongs beside the name {name:?}"
    );
    assert_eq!(add.left(), next.left(), "Add has one column");
    assert!(
        add.right() <= right && right - add.right() <= crate::gui::theme::S,
        "Add ends just inside the scroll lane at {right:?}: {add:?}"
    );
}

/// Both editors at the smallest window.
#[test]
fn the_editors_at_the_smallest_window() {
    let mut shell = Shell::small("encounter-build", Seed::Campaign);
    ready(&mut shell);
    let edit = shell.target_starting("id:edit:Encounters/");
    shell.click(&edit);
    assert!(shell.encounter_editor_open());
    compact_adds(&mut shell);
    shell.capture("encounter-build__09-saved-roster__960x640");
    let first = "id:roster-count:actor_cultist_2-more";
    let before = roster_difficulty(&mut shell);
    shell.click(first);
    assert_ne!(
        roster_difficulty(&mut shell),
        before,
        "inline count changes the XP"
    );
    shell.click("id:roster-count:actor_cultist_2-less");
    assert_eq!(roster_difficulty(&mut shell), before);
    shell.click_through(&["Filter creatures", "Habitat"]);
    shell.capture("encounter-build__09a-habitat__960x640");
    shell.press("escape escape");
    // A form opened low in a long roster comes into view (M0237): the last row's Edit, pressed
    // where the roster's scroll shows it at its foot, brings its first field whole into the
    // roster's view.
    for _ in 0..6 {
        shell.update_and_notify(|root| {
            let (last, _) = root
                .app
                .encounters
                .roster_slots()
                .pop()
                .expect("a roster row");
            root.app.encounters.roster_act(
                &last,
                splat_encounters_ui::encounters::model::RosterAct::Duplicate,
            );
        });
    }
    shell.settle();
    // The last row of the roster, by its key.
    let key = shell.update(|root, _, _| {
        let ctx = root.ctx.clone();
        root.app
            .encounters
            .roster_view(&ctx, &root.app.party, false)
            .and_then(|roster| roster.rows.last().map(|row| row.key.clone()))
            .expect("the roster’s last row")
    });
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
    // A creature's row has a Count, as a group's member has. Its +
    // makes the row bring two. Count says it once, beside the title.
    let count = |shell: &mut Shell| {
        shell.update(|root, _, _| {
            let ctx = root.ctx.clone();
            root.app
                .encounters
                .roster_view(&ctx, &root.app.party, false)
                .and_then(|roster| roster.rows.last().map(|row| (row.count, row.title())))
                .expect("the roster’s last row")
        })
    };
    let (one, title) = count(&mut shell);
    assert_eq!(one, 1);
    assert!(
        !title.starts_with(|c: char| c.is_ascii_digit()),
        "no row number: {title}"
    );
    shell.click(&format!("id:roster-count:{key}-more"));
    let (two, counted) = count(&mut shell);
    assert_eq!(two, 2, "+ counts the row twice");
    assert_eq!(counted, title, "the title does not repeat the Count field");
    shell.capture("encounter-build__09b-roster-count__960x640");
    // The roster's scroll is its draft's: another long encounter, B, opens at its top, and
    // typing in it moves nothing. B is A saved and copied under its own id and name.
    let offset = |shell: &mut Shell| {
        shell.read(|root| f32::from(root.pages.encounters.roster_scroll.offset().y))
    };
    assert!(offset(&mut shell) < -1.0, "A's roster is scrolled down");
    shell.press("ctrl-s");
    assert!(!shell.encounter_dirty());
    shell.update_app(|app| {
        let campaign = app.campaigns.active_campaign().unwrap();
        let a = app.encounters.draft_path().expect("A's file").to_owned();
        let text = std::fs::read_to_string(campaign.path.join(&a)).expect("A's text");
        let text: String = text
            .lines()
            .map(|line| {
                if line.starts_with("splat_id: ") {
                    format!("splat_id: {}", crate::hermetic::new_uuid())
                } else if line.starts_with("splat_name: ") {
                    "splat_name: Long Copy".to_owned()
                } else {
                    line.to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        std::fs::write(campaign.path.join("Encounters/Long Copy.md"), text + "\n")
            .expect("write B");
        let modules = app.campaigns.modules().to_vec();
        app.encounters.refresh_now(&campaign, &modules);
    });
    ready(&mut shell);
    open_encounter(&mut shell, "Long Copy");
    assert_eq!(
        shell.read_app(|app| app.encounters.draft_path().map(str::to_owned)),
        Some("Encounters/Long Copy.md".to_owned())
    );
    assert!(
        offset(&mut shell).abs() < 0.5,
        "B opens at the top before expanding the party"
    );
    shell.click("id:roster-party");
    let (first, view) =
        crate::gui::kit::probe::find_in_view("Facts of row 1").expect("B's first row");
    assert!(
        offset(&mut shell).abs() < 0.5 && view.contains(&first.center()),
        "B opens at its top: offset {}, first row {first:?} in {view:?}",
        offset(&mut shell)
    );
    shell.type_in("Find a creature or party member", "wolf");
    assert!(
        offset(&mut shell).abs() < 0.5,
        "typing in B leaves its roster where it is"
    );
    // The place ends with its draft: B scrolled, closed and opened again starts at its top.
    let row = shell.expect_bounds("Facts of row 1", "B's first row");
    shell.scroll(
        row.center(),
        gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-300.0))),
        gpui::Modifiers::default(),
    );
    assert!(offset(&mut shell) < -1.0, "B's roster is scrolled down");
    shell.click("id:encounter-back");
    assert!(!shell.encounter_editor_open(), "B closes");
    open_encounter(&mut shell, "Long Copy");
    assert!(
        offset(&mut shell).abs() < 0.5,
        "B opened again starts at its top: {}",
        offset(&mut shell)
    );
    // The Add column's results: a long name ends in `…` inside the list, so its ink stops short of
    // its box's edge; a party copy's word widens its cell and never runs into the HP after it; a
    // list longer than its room draws its bar in the lane at its right.
    const LONG: &str =
        "Barrow Guardian of the Cinder Vale and the Long Hollow Road beyond the Salt Gate";
    shell.update_app(|app| {
        let campaign = app.campaigns.active_campaign().unwrap();
        let fields = format!(
            "splat_id: {}\nsplat_kind: creature\nsplat_name: {LONG}\nsplat_creature: {{size: medium, type: undead}}\nsplat_stats:\n  max_hp: {{value: 9}}\n  armor_class: {{value: 12}}\n",
            crate::hermetic::new_uuid()
        );
        let text = splat::content::formats::fixture("Notes/Barrow.md", &fields, "").unwrap();
        crate::test_support::write_note_fixture(&campaign.path, "Notes/Barrow.md", None, &text).unwrap();
        let fields = format!(
            "splat_id: {}\nsplat_kind: world\nsplat_name: Aster\nsplat_world:\n  type: npc\n  creature: {{id: {}}}\n",
            crate::hermetic::new_uuid(),
            crate::hermetic::new_uuid()
        );
        let npc = "NPCs/Aster.md";
        let text = splat_content::content::formats::fixture(npc, &fields, "").unwrap();
        crate::test_support::write_note_fixture(&campaign.path, npc, None, &text).unwrap();
        let modules = app.campaigns.modules().to_vec();
        app.encounters.refresh_now(&campaign, &modules);
    });
    ready(&mut shell);
    // Too narrow for the facts and Add side by side: each Add is on its own line under its
    // result's facts, never over them.
    let name = shell.expect_bounds("Adult Black Dragon", "a result's name");
    let add = shell.expect_bounds("Add Adult Black Dragon", "its Add");
    assert!(
        add.top()
            >= name.bottom() + shell.read(|_| crate::gui::theme::Type::Small.line_px()) - px(0.5),
        "Add at {add:?} is under the facts of the name at {name:?}"
    );
    shell.replace_in("Find a creature or party member", "barrow");
    let name = shell.expect_bounds(LONG, "the long name’s result");
    let picture = shell.screenshot();
    let window = shell.size().width;
    let scale = picture.width() as f32 / f32::from(window);
    let at = |x: gpui::Pixels| (f32::from(x) * scale) as u32;
    let row = at(name.center().y);
    let background = picture.get_pixel(at(name.right()) + 2, row).0;
    let inked = |x: u32| {
        (at(name.top())..at(name.bottom())).any(|y| {
            let pixel = picture.get_pixel(x, y).0;
            (0..3)
                .map(|c| u32::from(pixel[c].abs_diff(background[c])))
                .sum::<u32>()
                > 96
        })
    };
    let last = (at(name.left())..at(name.right()))
        .rev()
        .find(|&x| inked(x))
        .expect("the name is drawn");
    assert!(
        last + at(px(3.0)) < at(name.right()),
        "the long name’s ink ends at {last}, at its box’s edge {}: cut, not ended in …",
        at(name.right())
    );
    // An empty lane here: one result.
    let bottom = at(shell.size().height - px(24.0));
    let lane = |picture: &image::RgbaImage| {
        let (from, to) = (
            at(name.right()),
            at(name.right() + crate::gui::theme::SCROLL_BAR_WIDTH),
        );
        (from..to)
            .flat_map(|x| (at(name.top())..bottom).map(move |y| (x, y)))
            .map(|(x, y)| picture.get_pixel(x, y).0)
            .collect::<Vec<_>>()
    };
    let empty = lane(&picture);
    shell.press("ctrl-a");
    shell.type_text("brannoch");
    let shown = shell.texts();
    let cell = |words: &str| {
        shown
            .iter()
            .find(|(text, _)| text == words)
            .map(|(_, seen)| *seen)
    };
    let (copy, hp) = (cell("Party copy"), cell("HP 62 max"));
    let word = shell.read_window(|window, _| {
        crate::gui::kit::measure::width(window, crate::gui::theme::Type::Small, "Party copy")
    });
    assert!(
        copy.zip(hp).is_some_and(
            |(copy, hp)| copy.left() + word + crate::gui::theme::S <= hp.left() + px(0.5)
        ),
        "Party copy ({word:?} wide at {copy:?}) runs into HP 62 at {hp:?}"
    );
    shell.press("ctrl-a");
    shell.type_text("a");
    let end = shell.read(|root| {
        f32::from(
            root.pages
                .encounters
                .results
                .scroll()
                .0
                .borrow()
                .base_handle
                .max_offset()
                .y,
        )
    });
    assert!(end > 1.0, "the results run past the list’s foot: {end}");
    assert_ne!(
        lane(&shell.screenshot()),
        empty,
        "the list draws its bar in its lane"
    );
    // A missing stat block still has room for the blocked Add and the repair action together.
    shell.replace_in("Find a creature or party member", "Aster");
    let blocked = shell.expect_unclipped("Add Aster");
    let repair = shell.expect_unclipped("Open in World");
    assert!(blocked.right() <= repair.left() && blocked.center().y == repair.center().y);
    shell.capture("encounter-build__09d-unavailable-npc__960x640");
    let mut shell = Shell::small("encounter-groups", Seed::Groups);
    ready(&mut shell);
    open_group(&mut shell, "Rival Team");
    assert_eq!(
        shell.read_app(|app| app.encounters.group_open()),
        Some(false)
    );
    shell.press("alt-left");
    assert_eq!(shell.read_app(|app| app.encounters.group_open()), None);
    assert_eq!(
        shell.read_app(|app| app.encounter_section),
        crate::EncounterSection::Groups
    );
    shell.press("alt-left");
    assert_eq!(
        shell.read_app(|app| app.encounter_section),
        crate::EncounterSection::Ready
    );
    shell.press("alt-right");
    shell.press("alt-right");
    assert_eq!(
        shell.read_app(|app| app.encounters.group_open()),
        Some(false)
    );
    shell.capture("encounter-groups__02-group-editor__960x640");
    other_side(&mut shell, "id:group-side:", "watch");
    shell.settle();
    shell.expect_bounds(
        "All members of Watch are hostile to the party",
        "a custom side has a choice",
    );
    shell.capture("encounter-groups__02a-hostile-side__960x640");
    compact_adds(&mut shell);
    let add = shell.expect_unclipped("Add Adult Black Dragon");
    for _ in 0..20 {
        shell.click_at(add.center());
        assert_eq!(shell.expect_unclipped("Add Adult Black Dragon"), add);
    }
    assert_eq!(
        shell.read_app(|app| app.encounters.group_members().unwrap().last().unwrap().1),
        20
    );
    shell.right_click("Add Adult Black Dragon");
    shell.expect_unclipped("Add as a separate row");
    shell.capture("encounter-groups__02b-separate-row__960x640");
    shell.click("Add as a separate row");
    let members = shell.read_app(|app| app.encounters.group_members().unwrap());
    assert_eq!(members[members.len() - 2].1, 20);
    assert_eq!(members.last().unwrap().1, 1);

    // In a wide editor a result's cells as drawn fit beside its Add: a large HP widens its
    // cell, and the AC after it stays inside the facts, before Add, as does the package after
    // the name.
    let mut shell = Shell::new("encounter-build", Seed::Campaign);
    shell.update_app(|app| {
        let campaign = app.campaigns.active_campaign().unwrap();
        let fields = format!(
            "splat_id: {}\nsplat_kind: creature\nsplat_name: Zorp\nsplat_creature: {{size: huge, type: giant}}\nsplat_stats:\n  max_hp: {{value: 999999}}\n  armor_class: {{value: 12}}\n",
            crate::hermetic::new_uuid()
        );
        let text = splat::content::formats::fixture("Notes/Zorp.md", &fields, "").unwrap();
        crate::test_support::write_note_fixture(&campaign.path, "Notes/Zorp.md", None, &text).unwrap();
        let modules = app.campaigns.modules().to_vec();
        app.encounters.refresh_now(&campaign, &modules);
    });
    ready(&mut shell);
    open_encounter(&mut shell, "");
    shell.type_in("Find a creature or party member", "zorp");
    let add = shell.expect_bounds("Add Zorp", "Zorp's Add");
    let mut cell = |words: &str| shell.expect_text(Query::under("encounter-results", words));
    let (hp, ac) = (cell("HP 999999"), cell("AC 12"));
    let facts_end = add.left() - crate::gui::theme::L + px(0.5);
    assert!(
        hp.right() <= ac.left() + px(0.5) && ac.right() <= facts_end,
        "HP {hp:?} and AC {ac:?} end inside the facts, before Add at {add:?}"
    );
    // The package's name stands on the name's line, after it (the rail's Campaign is
    // elsewhere), so the stats line keeps its room for CR, XP, HP and AC.
    let name = shell.bounds("Zorp").expect("Zorp's name");
    let source = shell.expect_bounds(
        Query::under("encounter-results", "Campaign"),
        "the package in the wide row",
    );
    assert!((source.center().y - name.center().y).abs() < px(4.0));
    assert!(
        source.left() >= name.right() - px(0.5) && source.right() <= facts_end,
        "the package {source:?} follows the name {name:?} and ends before Add at {add:?}"
    );
}

/// Open the saved encounter `name` (`Encounters/<name>.md`) as its list's Edit does; with no
/// name, the first one the list offers.
fn open_encounter(shell: &mut Shell, name: &str) {
    if name.is_empty() {
        shell.click_starting("id:edit:Encounters/");
    } else {
        let path = format!("Encounters/{name}.md");
        shell.update_and_notify(move |root| {
            let active = root.app.campaigns.active_campaign().unwrap();
            root.app.encounters.list_act(
                splat_encounters_ui::encounters::ListAction::Edit(path.clone()),
                &active,
                &root.app.campaigns,
            );
        });
    }
    shell.settle();
    assert!(shell.encounter_editor_open());
}

/// Open the saved group named `name` from the list's Groups.
fn open_group(shell: &mut Shell, name: &str) {
    if !shell.read(|root| root.app.encounter_section == super::list::Section::Groups) {
        shell.click_starting("Groups ");
    }
    let edit = shell.target_starting(&format!("id:edit-group:Encounter Groups/{name}"));
    shell.click(&edit);
    assert!(shell.read_app(|app| app.encounters.group_open().is_some()));
    shell.settle();
}

/// The open draft's roster rows as the view shows them: each row's name and second line.
fn roster_lines(shell: &mut Shell) -> Vec<(String, String)> {
    shell.update(|root, _, _| {
        let ctx = root.ctx.clone();
        let linked = root
            .app
            .campaigns
            .active_campaign()
            .is_some_and(|active| active.dndbeyond_campaign_id.is_some());
        root.app
            .encounters
            .roster_view(&ctx, &root.app.party, linked)
            .map(|roster| {
                roster
                    .rows
                    .iter()
                    .map(|row| {
                        let words: Vec<String> =
                            row.parts.iter().map(|(words, ..)| words.clone()).collect();
                        (row.name.clone(), words.join(" · ").replace('\u{a0}', " "))
                    })
                    .collect()
            })
            .unwrap_or_default()
    })
}

/// The synced party rows show the sheets loaded during setup.
fn expect_sheets(shell: &mut Shell) {
    assert!(
        roster_lines(shell)
            .iter()
            .any(|(_, line)| line.contains('/')),
        "a synced party row shows its sheet's HP"
    );
}

#[test]
fn unfinished_ac_keeps_the_other_changes() {
    for (name, group) in [("roster-preview", false), ("member-preview", true)] {
        let mut shell = Shell::small(name, Seed::Groups);
        ready(&mut shell);
        if group {
            open_group(&mut shell, "Rival");
            shell.click_starting("id:member-change-");
        } else {
            open_encounter(&mut shell, crate::fixtures::RUN_ARENA);
            shell.click_starting("id:roster-change:");
        }
        shell.replace_in("AC: value", "-2");
        shell.scroll_into_view("AC: value");
        shell.capture_layout(name);
        assert!(
            shell.shows_text("Changes for Rival Captain"),
            "{name} title"
        );
        if !group {
            let starting_hp = |shell: &mut Shell| {
                shell.update(|root, _, _| {
                    let roster = root
                        .app
                        .encounters
                        .roster_view(&root.ctx, &root.app.party, false)
                        .unwrap();
                    let form = roster.rows.into_iter().find_map(|row| row.form).unwrap();
                    form.values[0].initial
                })
            };
            assert_eq!(starting_hp(&mut shell), Some(43), "use the changed maximum");
            shell.replace_in("Maximum HP: amount", "-");
            assert_eq!(starting_hp(&mut shell), None, "wait for a valid maximum");
            shell.replace_in("Maximum HP: amount", "10");
        }
        shell.press("escape");
        shell.capture_layout(&format!("{name}-folded"));
        assert!(shell.shows_text("Rival Captain"), "{name} folded name");
        assert!(shell.shows_text("HP\u{a0}43"), "{name} folded HP");
        if group {
            assert!(
                shell.shows_text(
                    "Rival Captain (as Ember Cultist): Correct the AC change before saving."
                ),
                "name the member that needs correction"
            );
        }
    }
}

/// A roster row's changes form: the change words open it; a number's `Add` writes a change;
/// a display name writes one; Done closes it and the row says its change again.
#[test]
fn a_rows_changes_are_edited_in_its_form() {
    use splat_encounters_ui::encounters::model::ChangesOf;
    let mut shell = Shell::new("run-overrides", Seed::Groups);
    ready(&mut shell);
    open_encounter(&mut shell, crate::fixtures::RUN_ARENA);
    shell.capture("run-overrides__02-slot-with-changes__1200x800");
    let change = shell.target_starting("id:roster-change:");
    let key = change.trim_start_matches("id:roster-change:").to_owned();
    shell.click(&change);
    let form = |shell: &mut Shell| {
        let key = key.clone();
        shell.read_app(move |app| {
            app.encounters
                .changes_form(&ChangesOf::Row(key))
                .map(|form| {
                    (
                        form.title.clone(),
                        form.name.clone(),
                        form.rows
                            .iter()
                            .map(|row| (row.label, row.how, row.number))
                            .collect::<Vec<_>>(),
                    )
                })
        })
    };
    let (title, _, before) = form(&mut shell).expect("the row's changes are open");
    assert!(title.starts_with("Changes for "), "{title}");
    let done = shell.expect_bounds("Done with changes", "the form shows its Done");
    assert_eq!(
        crate::gui::kit::probe::find_all("Done with changes"),
        [done],
        "the row has one closer"
    );
    assert_eq!(
        shell.bounds(&format!("id:roster-edit:{key}")),
        Some(done),
        "Done takes the place of Edit"
    );
    shell.capture("run-overrides__03-slot-changes-open__1200x800");
    // A creature's unsubmitted reward belongs to this row, even in the item picker.
    let words = "one brass token";
    let loot_field = shell.target_starting("id:loot-add:changes:");
    shell.scroll_into_view(&loot_field);
    shell.type_in(&loot_field, words);
    shell.click_starting("id:loot-items:changes:");
    shell = shell.reopen("run-overrides");
    ready(&mut shell);
    assert!(
        shell.encounter_editor_open(),
        "the creature's words revived the draft"
    );
    if !shell.has_target("Done with changes") {
        shell.click(&change);
    }
    shell.scroll_into_view(&loot_field);
    shell.click(&loot_field);
    shell.press("ctrl-a ctrl-c");
    assert_eq!(shell.clipboard_text().as_deref(), Some(words));
    assert!(!shell.encounter_dirty(), "recovery left the row alone");
    shell.click("Clear item");
    assert!(shell.read_app(|app| app.encounters.plan_group_blocked().is_none()));
    shell = shell.reopen("run-overrides");
    ready(&mut shell);
    assert!(
        !shell.encounter_editor_open(),
        "Clear left no pending draft"
    );
    open_encounter(&mut shell, crate::fixtures::RUN_ARENA);
    shell.click(&change);
    // The open row's `Other…` side keeps the words typed one key at a time: one side, `night watch`,
    // and no side for each letter.
    other_side(&mut shell, "id:roster-side:", "night watch");
    shell.settle();
    let hostile =
        |shell: &mut Shell| shell.read_app(|app| app.encounters.hostility(None, "night watch"));
    assert_eq!(hostile(&mut shell), Some(true), "new sides start hostile");
    shell.click("All members of Night watch are hostile to the party");
    assert_eq!(hostile(&mut shell), Some(false), "the side is now neutral");
    shell.capture("run-overrides__03a-neutral-side__1200x800");
    let form_sides = shell.update(|root, _, _| {
        let ctx = root.ctx.clone();
        root.app
            .encounters
            .roster_view(&ctx, &root.app.party, false)
            .and_then(|roster| {
                roster
                    .rows
                    .iter()
                    .find_map(|row| row.form.as_ref().map(|f| (f.side.clone(), f.sides.clone())))
            })
    });
    let (side, sides) = form_sides.expect("the open row's form");
    assert_eq!(side, "night watch");
    assert!(
        !sides.iter().any(|side| side == "n" || side == "h"),
        "no letter became a side: {sides:?}"
    );
    // AC: Same → Add, then one more with +.
    shell.click_starting("id:changes-how:AC:");
    shell.click(Query::menu("Add"));
    let (_, _, after) = form(&mut shell).unwrap();
    let ac = after.iter().find(|(label, ..)| *label == "AC").unwrap();
    assert_eq!(
        (ac.1, ac.2),
        (splat_encounters_ui::encounters::model::ChangeHow::Add, 1),
        "Add starts at +1: {before:?} → {after:?}"
    );
    shell.click("Increase AC: amount");
    let (_, _, after) = form(&mut shell).unwrap();
    let ac = after.iter().find(|(label, ..)| *label == "AC").unwrap();
    assert_eq!(ac.2, 2, "+ adds one to the amount");
    let inherited = shell.read_app(|app| {
        app.encounters
            .changes_form(&ChangesOf::Row(key.clone()))
            .unwrap()
            .rows
            .into_iter()
            .find(|row| row.label == "AC")
            .unwrap()
            .inherited
            .unwrap()
    });
    shell.click_starting("id:changes-how:AC:");
    shell.click(Query::menu("Set to"));
    let (_, _, set) = form(&mut shell).unwrap();
    assert_eq!(
        set.iter().find(|row| row.0 == "AC").unwrap().2,
        inherited + 2,
        "Set keeps the effective AC"
    );
    // An invalid addition leaves Set to empty. Typing the first valid digit
    // must keep the keyboard in the same field for the rest of the number.
    shell.click_starting("id:changes-how:AC:");
    shell.click(Query::menu("Add"));
    shell.replace_in("AC: amount", "0");
    assert!(
        shell.shows_text("Enter a change other than zero."),
        "explain zero for Add"
    );
    shell.replace_in("AC: amount", "-");
    shell.press("escape");
    shell = shell.reopen("run-overrides");
    ready(&mut shell);
    if !shell.has_target("Done with changes") {
        shell.click(&change);
    }
    shell.click("AC: amount");
    shell.press("ctrl-a ctrl-c");
    assert_eq!(
        shell.clipboard_text().as_deref(),
        Some("-"),
        "keep an unfinished amount"
    );
    shell.replace_in("AC: amount", "1000");
    shell.click_starting("id:changes-how:AC:");
    shell.click(Query::menu("Set to"));
    shell.replace_in("AC: value", "-2");
    shell.press("escape");
    shell.expect_no_target(
        "Done with changes",
        "Escape keeps the unfinished change and closes the form",
    );
    shell.click(&change);
    shell.click("AC: value");
    shell.press("ctrl-a ctrl-c");
    assert_eq!(
        shell.clipboard_text().as_deref(),
        Some("-2"),
        "keep the rejected AC"
    );
    shell.type_text("1");
    shell.type_text("6");
    let (_, _, set) = form(&mut shell).unwrap();
    assert_eq!(
        set.iter().find(|row| row.0 == "AC").unwrap().2,
        16,
        "the second digit reaches the same AC field"
    );
    shell.replace_in("AC: value", "0");
    shell.press("up");
    let (_, _, raised) = form(&mut shell).unwrap();
    assert_eq!(
        raised.iter().find(|row| row.0 == "AC").unwrap().2,
        1,
        "step from a typed zero AC"
    );
    shell.click_starting("id:changes-how:AC:");
    shell.click(Query::menu("Add"));
    assert!(shell.read(|root| root.app.encounters.encounter_dirty()));
    shell.click("Done with changes");
    assert!(form(&mut shell).is_some(), "the block stays");
    shell.expect_no_target("Done with changes", "Done closes the form");
    // By keyboard: Tab from the encounter's name reaches the change words (their focus ring
    // shows), and Enter opens the form with the keyboard in the display name, its words
    // selected: the DM types at once, and the name is a change of its own.
    // The page scrolls as Tab brings each control into view, so the change words are found
    // where they are now, and the control with the keyboard by the kit's probe.
    let on_change = |shell: &mut Shell| {
        shell.settle();
        let place = shell.bounds(&change);
        crate::gui::kit::probe::focused()
            .zip(place)
            .is_some_and(|((focused, _), place)| focused.contains(&place.center()))
    };
    shell.click("Encounter name");
    let mut reached = false;
    for _ in 0..40 {
        shell.press("tab");
        if on_change(&mut shell) {
            reached = true;
            break;
        }
    }
    assert!(reached, "Tab reaches the change words");
    shell.press("enter");
    shell.type_text("Captain Rook");
    let (title, name, _) = form(&mut shell).unwrap();
    assert_eq!(name, "Captain Rook");
    assert_eq!(title, "Changes for Captain Rook");
    // Escape in each of its text fields closes the form, as Done does.
    for field in [
        "Display name",
        "Note",
        "Other effect",
        "Initiative group (optional)",
        "AC: amount",
    ] {
        if shell.bounds("Done with changes").is_none() {
            shell.click(&change);
        }
        if field != "Display name" {
            shell.click(field);
        }
        shell.press("escape");
        shell.expect_no_target(
            "Done with changes",
            &format!("Escape in {field} closes the form"),
        );
    }
    let rows = roster_lines(&mut shell);
    assert!(
        rows.iter().any(|(name, _)| name == "Captain Rook"),
        "the row shows its changed name: {rows:?}"
    );
    let limit = "あ".repeat(120);
    let over = format!("{limit}x");
    shell.click(&change);
    shell.type_text(&over);
    shell.press("ctrl-s");
    shell = shell.reopen("run-overrides");
    ready(&mut shell);
    assert_eq!(
        form(&mut shell).unwrap().1,
        over,
        "a long display name stays in the local draft"
    );
    if !shell.has_target("Done with changes") {
        shell.click(&change);
    }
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

/// A group's member: its change words open its Changes; a member whose creature is gone
/// offers a replacement picker whose `Use` replaces it with an Undo in the footer.
#[test]
fn a_members_changes_and_its_replacement() {
    let mut shell = Shell::new("encounter-groups", Seed::Groups);
    ready(&mut shell);
    open_group(&mut shell, "Rival");
    let change = shell.target_starting("id:member-change-");
    shell.click(&change);
    assert!(shell.has_target("Maximum HP: how it changes"));
    shell.capture("encounter-groups__03-group-member-changes__1200x800");
    // `Other…` keeps the words typed one key at a time: one side, `night watch`, on Enter, for the
    // member's changed side and the group's Default side.
    let index: usize = change
        .rsplit('-')
        .next()
        .and_then(|at| at.parse().ok())
        .expect("the member's index");
    other_side(&mut shell, "id:changes-side:", "night watch");
    let side = shell.update_app(move |app| {
        use splat_encounters_ui::encounters::model::{ChangesOf, SideView};
        let target = app.encounters.group_frame(None).unwrap().fields.members[index].target;
        match app
            .encounters
            .changes_form(&ChangesOf::Member(target))
            .map(|form| form.side)
        {
            Some(SideView::Group { side, .. }) => side,
            _ => String::new(),
        }
    });
    assert_eq!(side, "night watch", "the member's changed side");
    shell.click("All members of Night watch are hostile to the party");
    shell.capture("encounter-groups__03a-neutral-member__1200x800");
    other_side(&mut shell, "id:group-side:", "night watch");
    let side = shell.update_app(|app| {
        app.encounters
            .group_frame(None)
            .map(|view| view.fields.side)
    });
    assert_eq!(
        side.as_deref(),
        Some("night watch"),
        "the group's Default side"
    );
    assert_eq!(
        shell.read_app(|app| app.encounters.hostility(
            Some(splat_encounters_ui::encounters::model::GroupAt::Open),
            "night watch"
        )),
        Some(false),
        "the group and member share one side"
    );
    shell.click("Done with changes");
    assert!(!shell.has_target("Maximum HP: how it changes"));
    // The save reads the campaign again. A press while that read is in flight acts on the group
    // it names (Edit opens by the group's path), and the read landing after it keeps that
    // group open. Held before Save and finished while held, so the press always comes first,
    // however fast the read is.
    shell.update_app(|app| app.encounters.hold_reads = true);
    shell.click("Save group");
    shell.update_app(|app| app.encounters.wait_for_load());
    shell.click("id:group-back");
    open_group(&mut shell, "Lost");
    let lost = shell.read_app(|app| app.encounters.group_members().unwrap_or_default());
    assert!(
        shell.read_app(|app| app.encounters.busy()),
        "the save's read is still in flight at the press"
    );
    shell.update_app(|app| app.encounters.hold_reads = false);
    reads_done(&mut shell);
    assert_eq!(
        shell.read_app(|app| app.encounters.group_members().unwrap_or_default()),
        lost,
        "Lost stays open as the read lands"
    );
    // The member whose change cannot stand shows the change under its fault.
    let change = shell.target_starting("Maximum HP: ");
    assert!(
        change.contains("−28"),
        "the change under the fault: {change}"
    );
    let members = shell.read_app(|app| app.encounters.group_members().unwrap_or_default());
    shell.click_starting("Replace ");
    shell.type_in("Replacement creature", "not a creature anywhere");
    assert!(shell.shows_text(&crate::design::no_matches("creatures")));
    shell.click("Clear replacement search");
    shell.click_through(&["Next replacements", "Previous replacements"]);
    shell.type_in("Replacement creature", "Ember");
    shell.expect_bounds("Use Ember Cultist", "the picker offers it");
    shell.capture("encounter-groups__12-group-member-replacement-search__1200x800");
    shell.press("down up enter");
    let replaced = shell.read_app(|app| app.encounters.group_members().unwrap_or_default());
    assert_ne!(replaced, members, "Use replaced the member's creature");
    assert_eq!(
        shell.read_app(|app| app.encounters.group_open()),
        Some(true)
    );
    shell.capture("encounter-groups__13-group-member-replaced__1200x800");
    shell.click_starting("Undo ");
    let back = shell.read_app(|app| app.encounters.group_members().unwrap_or_default());
    assert_eq!(back, members, "Undo puts the old creature back");
}

#[test]
fn group_finder_with_eligibility_and_members() {
    let views = crate::gui::harness::layout(
        "encounter-group-members",
        Seed::OwnedGroups,
        |shell| {
            ready(shell);
            open_encounter(shell, "Shrine of Cinders");
            shell.click("id:participant-groups");
            let add = shell.bounds("Add Lost Patrol");
            shell.click("Who can join from Lost Patrol");
            assert_eq!(
                shell.bounds("Add Lost Patrol"),
                add,
                "Add stays in place as eligibility opens"
            );
        },
        |shell| {
            shell.expect_unclipped("Who can join from Lost Patrol");
            shell.expect_unclipped("Add Lost Patrol");
            shell.expect_unclipped("Copy Lost Patrol for later");
            shell.expect_unclipped("Matching groups").size
        },
    );
    assert!(
        views.minimum.height < views.narrow.height
            && views.compact.height < views.desktop.height
            && views.desktop.height < views.tall.height
            && views.full_4k.height >= views.tall.height,
        "{views:?}"
    );

    // A shared prefix must leave both distinguishing words visible at minimum width.
    let mut shell = Shell::small("encounter-group-prefixes", Seed::OwnedGroups);
    let names = [
        ("Lost Patrol", "Lost Patrol East"),
        ("Rival Team", "Lost Patrol West"),
    ];
    for (original, name) in names {
        let path = shell
            .campaign()
            .path
            .join(format!("Encounter Groups/{original}.md"));
        let note = std::fs::read_to_string(&path).unwrap();
        std::fs::write(path, note.replace(original, name)).unwrap();
    }
    ready(&mut shell);
    reload(&mut shell);
    open_encounter(&mut shell, "Shrine of Cinders");
    shell.click("id:participant-groups");
    shell.type_in("Find a group", "Lost Patrol");
    shell.capture_layout("encounter-group-prefixes");
    for (_, name) in names {
        let needed = shell.read_window(|window, _| {
            crate::gui::kit::measure::width(window, crate::gui::theme::Type::Body, name)
        });
        assert!(
            shell
                .text_bounds(|words| words == name)
                .is_some_and(|bounds| bounds.size.width.ceil() >= needed),
            "the full group name fits: {name}"
        );
    }
}

#[test]
fn lookup_adds_to_the_chosen_group_with_the_finder_hidden() {
    let mut shell = Shell::small("encounter-destinations", Seed::Campaign);
    ready(&mut shell);
    open_encounter(&mut shell, "Shrine of Cinders");
    let xp = roster_difficulty(&mut shell);
    let new = "New group for this encounter";
    shell.click_through(&[new, new]);
    assert_eq!(
        shell
            .read_app(|app| app.encounters.add_destination())
            .as_deref(),
        Some("New group 2"),
        "new cards have distinct defaults"
    );
    shell.replace_in("Group name: New group 2", "New group");
    let choose = "Choose where to add creatures";
    shell.click(choose);
    shell.capture("encounter-destinations__01-menu__960x640");
    shell.press("home down enter");
    assert_eq!(
        shell
            .read_app(|app| app.encounters.add_destination())
            .as_deref(),
        Some("Group 1 · New group"),
        "Home then Down chooses the first card"
    );
    shell.click(choose);
    shell.press("end enter");
    shell.press("ctrl-k");
    shell.expect_index();
    shell.click_starting("Roster ");
    shell.click(crate::lookup::SEARCH_NAME);
    shell.type_text("Guard");
    shell.press("shift-f10");
    shell.capture("encounter-destinations__02-lookup__960x640");
    assert!(
        shell.has_target("Add to Group 2 · New group"),
        "Lookup names the second card"
    );
    shell.press("down enter");
    assert_eq!(
        shell.update(|root, _, _| root
            .app
            .encounters
            .owned_groups(&root.ctx)
            .unwrap()
            .cards
            .iter()
            .map(|c| c.fields.members.len())
            .collect::<Vec<_>>()),
        [0, 1],
        "only the chosen group gets the Guard"
    );
    assert_eq!(
        roster_difficulty(&mut shell),
        xp,
        "a later arrival leaves starting XP alone"
    );
}

/// Groups for this encounter: the cards, a new group that takes the search's creatures,
/// Save encounter, and the card's menu. With party sync on, a party row shows the sheet's HP.
#[test]
fn an_encounters_own_groups() {
    let mut shell = Shell::new("encounter-owned-groups", Seed::OwnedGroups);
    ready(&mut shell);
    open_encounter(&mut shell, "Shrine of Cinders");
    expect_sheets(&mut shell);
    shell.capture("encounter-owned-groups__04-encounter-with-its-groups__1200x800");
    shell.click("id:participant-groups");
    shell.expect_bounds("Find a group", "the group search opens in the finder");
    shell.capture("encounter-owned-groups__04b-group-finder__1200x800");
    shell.type_text("lost");
    shell.click("Who can join from Lost Patrol");
    assert!(shell.read(|root| root.pages.encounters.group_preview.is_some()));
    shell.replace_in("Find a group", "rival");
    shell.click_through(&["id:participant-party", "id:participant-groups"]);
    shell.press("ctrl-a ctrl-c");
    assert_eq!(shell.clipboard_text().as_deref(), Some("rival"));
    let before = roster_len(&mut shell);
    let before_xp = roster_difficulty(&mut shell);
    let add = shell.expect_bounds("Add Rival Team", "the group can join");
    shell.click("Who can join from Rival Team");
    assert_eq!(
        shell.bounds("Add Rival Team"),
        Some(add),
        "the details open below Add"
    );
    assert!(shell.read(|root| root.pages.encounters.group_preview.is_some()));
    shell.click("Add Rival Team");
    let starting_xp = roster_difficulty(&mut shell);
    let rows = roster_lines(&mut shell);
    assert_eq!(rows.len(), before + 2);
    assert_eq!(rows[before].0, "Rival Captain");
    assert!(rows[before].1.contains("HP 43") && rows[before].1.contains("Rivals"));
    assert_eq!(
        shell.update(|root, _, _| {
            root.app
                .encounters
                .roster_view(&root.ctx, &root.app.party, true)
                .unwrap()
                .rows[before + 1]
                .count
        }),
        2
    );
    let starting = roster_lines(&mut shell);
    let file = shell.read_app(|app| {
        app.campaigns
            .active_campaign()
            .unwrap()
            .path
            .join("Encounter Groups/Rival Team.md")
    });
    let original = std::fs::read(&file).unwrap();
    shell.click("Copy Rival Team for later");
    assert_eq!(roster_lines(&mut shell), starting);
    let copied = |shell: &mut Shell| {
        shell.update(|root, _, _| {
            let groups = root.app.encounters.owned_groups(&root.ctx).unwrap();
            groups
                .cards
                .iter()
                .find(|card| card.name == "Rival Team")
                .map(|card| card.fields.members.len())
        })
    };
    assert_eq!(copied(&mut shell), Some(2));
    shell.capture("encounter-owned-groups__04c-for-later__1200x800");
    assert!(shown(&mut shell, "Copied “Rival Team” for later."));
    assert_eq!(shell.read_app(|app| app.encounters.add_destination()), None);
    shell.click("1 older result");
    assert!(shown(&mut shell, "Added “Rival Team” to the roster."));
    assert_eq!(roster_difficulty(&mut shell), starting_xp);
    shell.replace_in("Read-aloud and notes", "A bell rings.");
    assert!(
        shell.shows_text("Draft only"),
        "Encounter notes stay in the draft until Save"
    );
    shell.press("ctrl-a ctrl-i");
    let notes = |shell: &mut Shell| {
        shell.update(|root, _, _| {
            root.app
                .encounters
                .roster_view(&root.ctx, &root.app.party, true)
                .unwrap()
                .notes
                .snapshot
                .words
        })
    };
    assert_eq!(
        notes(&mut shell).as_ref(),
        "*A bell rings.*",
        "italics in encounter notes"
    );
    shell.press("ctrl-z");
    shell.click("Undo copy Rival Team");
    assert_eq!(copied(&mut shell), None);
    assert_eq!(roster_lines(&mut shell), starting);
    shell.click("Copy Rival Team for later");
    if !shell.has_target("Undo add Rival Team to the roster") {
        shell.click("1 older result");
    }
    shell.click("Undo add Rival Team to the roster");
    assert_eq!(roster_len(&mut shell), before);
    assert_eq!(roster_difficulty(&mut shell), before_xp);
    assert_eq!(copied(&mut shell), Some(2));
    assert_eq!(notes(&mut shell).as_ref(), "A bell rings.");
    shell.click("Add Rival Team");
    assert_eq!(roster_lines(&mut shell), starting);
    shell.replace_in("Group name: Rival Team", "Rival Scouts");
    shell.expect_no_target("Undo copy Rival Team", "editing the copy ends its Undo");
    shell.replace_in("Group name: Rival Scouts", "Rival Team");
    // A shared group already has this name. The move has to leave its copy editable.
    shell.click_through(&[
        "More actions for Rival Team",
        "Make available to any encounter",
    ]);
    assert_eq!(
        copied(&mut shell),
        Some(2),
        "the conflicting group stays in view"
    );
    shell.scroll_into_view("Group name: Rival Team");
    shell.expect_unclipped("Group name: Rival Team");
    shell.click("Undo move Rival Team");
    shell.click("Save encounter");
    assert!(!shell.encounter_dirty());
    assert_eq!(copied(&mut shell), Some(2));
    assert_eq!(std::fs::read(file).unwrap(), original);
    shell.click("id:participant-creatures");
    // Start from a fresh copy, separate from the rename check above.
    let mut shell = Shell::new("encounter-owned-groups", Seed::OwnedGroups);
    ready(&mut shell);
    open_encounter(&mut shell, "Shrine of Cinders");
    shell.click("id:participant-groups");
    shell.type_in("Find a group", "rival");
    shell.click("Copy Rival Team for later");
    // A pending member edit belongs to the copy even before Add changes its note.
    let member = shell.update(|root, _, _| {
        root.app
            .encounters
            .owned_groups(&root.ctx)
            .unwrap()
            .cards
            .iter()
            .find(|card| card.name == "Rival Team")
            .unwrap()
            .index
    });
    shell.expect_bounds("Undo copy Rival Team", "the new copy still has Undo");
    shell.click(&format!("id:member-edit-{member}-0"));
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
    let (north, south) = shell.update(|root, _, _| {
        let campaign = root.app.campaigns.active_campaign().unwrap();
        let write = |folder: &str| {
            let id = crate::hermetic::new_uuid();
            let path = format!("Encounters/{folder}/Watch Post.md");
            let fields = format!(
                "splat_id: {id}\nsplat_kind: encounter\nsplat_name: Watch Post\nsplat_encounter:\n  roster: []\n  sides: {{}}\n  assumptions: []\n  completion: {{mode: manual}}\n  limits: {{rounds: 1, resolution_events: 1}}\n"
            );
            let text = splat::content::formats::fixture(&path, &fields, "").unwrap();
            crate::test_support::write_note_fixture(&campaign.path, &path, None, &text).unwrap();
            id
        };
        (write("North"), write("South"))
    });
    ready(&mut shell);
    open_encounter(&mut shell, "North/Watch Post");
    open_encounter(&mut shell, "South/Watch Post");
    crate::gui::tests::history_pair(
        &mut shell,
        "Watch Post",
        [("Encounters/North", north), ("Encounters/South", south)],
        |shell| shell.read_app(|app| app.encounters.open_encounter().unwrap()),
    );
    open_encounter(&mut shell, "Shrine of Cinders");
    expect_sheets(&mut shell);
    // Gap 11: the party's rows read the sheets the harness shares (`HP 58/62`).
    let rows = roster_lines(&mut shell);
    assert!(
        rows.iter()
            .any(|(name, line)| name == "Brannoch Vale" && line.contains("HP 58/62")),
        "a synced party row shows its sheet's HP: {rows:?}"
    );
    let count = |shell: &mut Shell| {
        shell.update(|root, _, _| {
            let ctx = root.ctx.clone();
            root.app
                .encounters
                .owned_groups(&ctx)
                .map_or(0, |owned| owned.count)
        })
    };
    let before = count(&mut shell);
    shell.click("New group for this encounter");
    assert_eq!(
        count(&mut shell),
        before + 1,
        "a new group for the encounter"
    );
    shell.capture("encounter-owned-groups__05-new-group-in-the-encounter__1200x1800");
    // The card's picker and the menu change the same owner. Even a nameless, empty
    // group remains editable, and neither move may take the next Add with it.
    shell.press("backspace");
    shell.click_through(&[
        "More actions for the unnamed item",
        "Move to another encounter…",
    ]);
    shell.type_in("Find an encounter", "watch post");
    shell.press("enter");
    shell.expect_unclipped("Group name: ");
    shell.type_in("Group name: ", "Ash Hounds");
    shell.capture("encounter-owned-groups__05b-moving-group__1200x1800");
    shell.click_through(&[
        "More actions for Shrine Reserve",
        "Make available to any encounter",
    ]);
    let roster = roster_len(&mut shell);
    shell.type_in("Find a creature or party member", "wolf");
    let add = first_add(&mut shell);
    shell.click(&add);
    assert_eq!(
        roster_len(&mut shell),
        roster + 1,
        "Add goes to the roster after a move"
    );
    shell.click("2 older results");
    shell.click("Undo move group");
    assert_eq!(count(&mut shell), before, "the other move stands");
    if !shell.has_target("Undo move Shrine Reserve") {
        shell.click("1 older result");
    }
    shell.click("Undo move Shrine Reserve");
    assert_eq!(count(&mut shell), before + 1);
    assert_eq!(
        roster_len(&mut shell),
        roster + 1,
        "Undo kept the unrelated addition"
    );
    shell.expect_unclipped("Group name: Ash Hounds");
    shell.click_starting("Undo add ");
    shell.click("Add creatures to Ash Hounds");
    // The new group takes what the search adds.
    shell.replace_in("Find a creature or party member", "wolf");
    let add = first_add(&mut shell);
    let roster = roster_len(&mut shell);
    shell.click(&add);
    assert_eq!(roster_len(&mut shell), roster, "the roster did not take it");
    let members = shell.update(|root, _, _| {
        let ctx = root.ctx.clone();
        root.app.encounters.owned_groups(&ctx).map(|owned| {
            owned
                .cards
                .iter()
                .find(|card| card.name == "Ash Hounds")
                .map(|card| card.fields.members.len())
        })
    });
    assert_eq!(members, Some(Some(1)), "the new group took the creature");
    shell.capture("encounter-owned-groups__06-creature-added-to-a-group__1200x1800");
    shell.click("Save encounter");
    assert!(!shell.encounter_dirty(), "Save encounter saves its groups");
    shell.capture("encounter-owned-groups__07-encounter-and-group-saved__1200x1800");
    // F6 into a pane not visited yet gives its first control, not the column splitter on its
    // edge: back from the roster into the editor around it.
    let pane = |shell: &mut Shell| {
        shell.read_window(|window, _| crate::gui::kit::pane_step::keyboard_pane(window))
    };
    shell.update(|_, window, cx| window.blur(cx));
    for _ in 0..12 {
        shell.press("shift-f6");
        if pane(&mut shell).is_some_and(|name| name.starts_with("encounter-roster")) {
            break;
        }
    }
    assert!(
        pane(&mut shell).is_some_and(|name| name.starts_with("encounter-roster")),
        "Shift+F6 reaches the roster"
    );
    shell.press("shift-f6");
    assert_eq!(pane(&mut shell).as_deref(), Some("encounter-editor"));
    assert!(
        !shell
            .update(|_, window, cx| crate::gui::kit::pane_step::splitter_has_keyboard(window, cx)),
        "the editor's first control has the keyboard, not the splitter"
    );
    shell.click("More actions for Ash Hounds");
    shell.capture("encounter-owned-groups__08-move-encounter-group-menu__1200x1800");
    shell.click("Make available to any encounter");
    assert_eq!(count(&mut shell), before, "the group left this encounter");
    shell.click_starting("Undo ");
    assert_eq!(count(&mut shell), before + 1, "Undo brings it back");
    // Move to another encounter…: the card's own Belongs to picker, which searches the
    // campaign's encounters by their index. Escape gives the keyboard back to the menu's button.
    let search = "Find an encounter";
    shell.click_through(&["More actions for Ash Hounds", "Move to another encounter…"]);
    shell.expect_bounds(search, "Move to opens the picker");
    shell.press("escape");
    shell.expect_no_target(search, "Escape closed it");
    shell.press("enter");
    shell.expect_bounds(
        "Move to another encounter…",
        "the keyboard went back to the menu's button: Enter opens the menu",
    );
    shell.press("escape");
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
    assert_eq!(
        count(&mut shell),
        before,
        "the group moved out of this encounter"
    );
    shell.expect_bounds(
        "Undo move Ash Hounds",
        "a move to another encounter has Undo",
    );
    let folder = if second == north { "North" } else { "South" };
    let destination = format!("Watch Post · Encounters/{folder}");
    let message = format!("Ash Hounds moves to {destination} when you save.");
    let selected = shell.update(|root, _, _| {
        root.app
            .encounters
            .owned_groups(&root.ctx)?
            .cards
            .into_iter()
            .find(|card| card.name == "Ash Hounds")
            .map(|card| card.fields.belongs_words)
    });
    assert_eq!(
        (shown(&mut shell, &message), selected),
        (true, Some(destination)),
        "the move and Belongs to keep the chosen folder"
    );
    let roster = roster_len(&mut shell);
    shell.update_and_notify(|root| {
        let app = &mut root.app;
        let index = app.lookup.index().unwrap();
        let at = index
            .items
            .iter()
            .position(|item| item.entry.name == "Cinder Wolf")
            .unwrap();
        let file = index.entry_file(at).unwrap();
        assert!(app.encounters.add_dropped(Roster::Encounter, &file));
    });
    shell.settle();
    assert_eq!(
        roster_len(&mut shell),
        roster + 1,
        "a drop goes to the roster after a move"
    );
    shell.click("Undo add Cinder Wolf");
    // A moving group's form disappears on Save. Keep both pending fields until each
    // is finished. The encounter's own pending reward stays with the encounter.
    shell.click(&format!("id:member-edit-{before}-0"));
    let field = shell.target_starting("id:loot-add:changes:");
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
    shell.click("Add creatures to Ash Hounds");
    shell.click("Save encounter");
    shell.expect_no_target("Group name: Ash Hounds", "the move took effect");
    shell.expect_no_target("Undo move Ash Hounds", "Save ended Undo");
    let saved = shell.read_app(|app| {
        let campaign = app.campaigns.active_campaign().unwrap();
        std::fs::read_dir(campaign.path.join("Encounter Groups"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
            .find(|text| text.contains("splat_name: Ash Hounds"))
            .unwrap_or_default()
    });
    assert!(
        saved.contains(&second.to_string()),
        "the group belongs to the second Watch Post by its id: {saved}"
    );
    // The saved ledger keeps the destination distinct even with another reward pending.
    shell.update(|root, _, _| {
        use splat_encounters_ui::encounters::{Story, model::Body};
        let app = &mut root.app;
        let story = Story {
            events: app.timeline.run_events(),
            sessions: &|| app.sessions.links(),
            planned: app.sessions.planned(),
            revision: None,
        };
        let body = app.encounters.ledger_data(&story);
        let Body::Ledger(ledger) = body.as_ref() else {
            panic!("the campaign has a ledger")
        };
        for side in ["North", "South"] {
            let label = format!("Watch Post · Encounters/{side}");
            assert!(
                ledger.ready.iter().any(|row| row.name == label),
                "missing {label}"
            );
        }
        let owner = format!("For Watch Post · Encounters/{folder}");
        assert!(
            ledger.groups.iter().any(
                |set| set.title == owner && set.rows.iter().any(|row| row.name == "Ash Hounds")
            ),
            "Ash Hounds belongs to {owner}"
        );
    });
    // Move to's picker at the smallest window: its layer stays clear of the window's edge.
    let mut shell = Shell::sized("encounter-owned-groups", Seed::OwnedGroups, 960.0, 1080.0);
    ready(&mut shell);
    open_encounter(&mut shell, "Shrine of Cinders");
    let first = shell.update(|root, _, _| {
        let ctx = root.ctx.clone();
        root.app
            .encounters
            .owned_groups(&ctx)
            .and_then(|owned| owned.cards.first().map(|card| card.name.clone()))
            .expect("the encounter's first group")
    });
    let more = format!("More actions for {first}");
    shell.click(&more);
    shell.click("Move to another encounter…");
    shell.expect_bounds(search, "Move to opens the picker");
    shell.capture("encounter-owned-groups__09-move-to-picker__960x1080");
    shell.press("escape");
    // In a short window the card’s menu is at the foot, its Belongs to below the
    // window. Move to, by keys, opens the picker from the `⋯` button, in view.
    let mut shell = Shell::sized("encounter-owned-groups", Seed::OwnedGroups, 960.0, 664.0);
    ready(&mut shell);
    open_encounter(&mut shell, "Shrine of Cinders");
    // With a compact roster, show the party and one extra row to put the menu at the foot.
    shell.click_through(&[
        "id:roster-party",
        "id:roster-menu:actor_cultist_2-button",
        "Duplicate",
    ]);
    let foot = shell.size().height - crate::gui::theme::S;
    let button = shell.bounds(&more).expect("the ⋯ button");
    assert!(
        crate::gui::kit::probe::find_all("Belongs to").is_empty(),
        "owned groups have no redundant destination picker"
    );
    let belongs = crate::gui::kit::probe::find_all("Default side")
        .into_iter()
        .filter(|at| at.top() > button.top())
        .min_by(|a, b| a.top().partial_cmp(&b.top()).unwrap())
        .expect("the card’s side field");
    assert!(
        button.bottom() <= foot && belongs.bottom() >= foot - crate::gui::theme::L,
        "the menu is visible near the bottom edge: {button:?}, {belongs:?}"
    );
    shell.click(&more);
    shell.press("enter");
    let found = shell
        .bounds(search)
        .and_then(|_| crate::gui::kit::probe::find_in_view(search));
    assert!(
        found.is_some_and(|(at, seen)| seen.contains(&at.center())),
        "Move to opens the picker in view while Belongs to is scrolled away: {found:?}"
    );
    shell.capture("encounter-owned-groups__10-move-to-from-the-menu-button__960x664");
    shell.press("escape");
    shell.expect_no_target(search, "Escape closed it");

    // A sync can move the first file after the list arrived. Keep the next card editable.
    for (width, height) in [(960, 1040), (960, 1080), (1200, 800), (1200, 1800)] {
        let mut shell = Shell::sized(
            "encounter-waves",
            Seed::OwnedGroups,
            width as f32,
            height as f32,
        );
        let root = shell.campaign().path;
        let first = "Encounter Groups/First.md";
        let reserve = root.join("Encounter Groups/Shrine Reserve.md");
        let text = std::fs::read_to_string(&reserve).unwrap();
        let id = splat::content::file_id(&text).named().unwrap();
        let earlier = text
            .replace(&id.to_string(), &crate::hermetic::new_uuid().to_string())
            .replace("Shrine Reserve", "First");
        std::fs::write(root.join(first), &earlier).unwrap();
        ready(&mut shell);
        reload(&mut shell);
        std::fs::rename(root.join(first), root.join("Moved.md")).unwrap();
        open_encounter(&mut shell, "Shrine of Cinders");
        assert!(
            shell.has_text(|words| words.contains(first)),
            "the footer names the missing wave"
        );
        let name = "Group name: Shrine Reserve";
        shell.scroll_into_view(name);
        shell.expect_unclipped(name);
        shell.capture(&format!(
            "encounter-waves__01-moved-group__{width}x{height}"
        ));
        shell.replace_in(name, "Rearguard");
        shell.click("Save encounter");
        assert!(
            std::fs::read_to_string(&reserve)
                .unwrap()
                .contains("Rearguard")
        );
        assert_eq!(
            std::fs::read_to_string(root.join("Moved.md")).unwrap(),
            earlier
        );
    }
}

fn loot(shell: &mut Shell) -> Vec<String> {
    shell.update(|root, _, _| {
        root.app
            .encounters
            .roster_view(&root.ctx, &root.app.party, false)
            .expect("a roster is open")
            .loot
            .lines
    })
}

/// The encounter's loot: Enter adds typed words; `roll` offers the campaign's tables, and a
/// table makes a roll line; Remove has an Undo.
#[test]
fn the_encounters_loot_list() {
    // The loot ends the roster's column: a tall window shows it and its suggestions whole.
    let mut shell = Shell::sized("run-loot", Seed::Loot, 1200.0, 1400.0);
    ready(&mut shell);
    // The suggestions read Lookup's index, built in the background: wait on its own result
    // (under a loaded machine the typed words came before it, and no table was offered).
    reads_done(&mut shell);
    assert!(
        shell.read(|root| splat_encounters_ui::loot_editor::sources(&root.ctx).is_some()),
        "the loot sources are read"
    );
    open_encounter(&mut shell, crate::fixtures::RUN);
    let before = loot(&mut shell);
    // A description can be the only unfinished work. It is still a description in
    // Add item, at the default quantity, until Add as text or an explicit clear.
    shell.click("Add item to the encounter");
    shell.click("Increase loot quantity");
    shell.type_in("Add loot to the encounter", "Veilglass");
    shell.press("enter");
    let link = loot(&mut shell).last().unwrap().clone();
    assert!(splat_encounters_ui::loot_editor::single_target(&link).is_some());
    assert_eq!(
        splat_encounters_ui::loot_editor::Reward::parse(&link).count,
        2
    );
    shell.click("Undo add loot");
    shell.click("Increase loot quantity");
    shell.type_in("Add loot to the encounter", "silver bells");
    shell.click("Back to participants");
    shell.expect_unclipped("loot quantity");
    shell.click("Add loot to the encounter");
    shell.press("enter");
    assert_eq!(loot(&mut shell).last().unwrap(), "2× silver bells");
    shell.click("Undo add loot");
    let words = "a key wrapped in blue thread";
    shell.type_in("Add loot to the encounter", words);
    shell.click("Add item to the encounter");
    shell = shell.reopen("run-loot");
    ready(&mut shell);
    reads_done(&mut shell);
    assert_eq!(
        loot(&mut shell),
        before,
        "recovery does not submit the description"
    );
    shell.click("Add as text");
    assert_eq!(loot(&mut shell).last().map(String::as_str), Some(words));
    shell.click("Undo add loot");
    shell.click("Back to participants");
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
    shell.click("Choose a different roll table");
    shell.type_in("Find a roll table", "something else");
    shell.click("Cancel");
    assert_eq!(results(&mut shell), preview);
    shell.expect_unclipped("Reroll result 2");
    assert_eq!(loot(&mut shell), before, "a preview leaves the draft alone");
    // Leave while the preview is the only change. A different encounter cannot inherit it.
    shell.click("id:encounter-back");
    ready(&mut shell);
    open_encounter(&mut shell, "Shrine of Cinders");
    shell.expect_no_target("Add to loot", "the preview belongs to Bridge Ambush");
    shell.click("id:encounter-back");
    shell = shell.reopen("run-loot");
    ready(&mut shell);
    reads_done(&mut shell);
    assert!(!shell.encounter_editor_open());
    open_encounter(&mut shell, crate::fixtures::RUN);
    shell.expect_unclipped("Add to loot");
    // Relaunch with the preview open must neither reroll nor accept it.
    shell = shell.reopen("run-loot");
    ready(&mut shell);
    reads_done(&mut shell);
    assert_eq!(loot(&mut shell), before);
    shell.click("Add to loot");
    let found = loot(&mut shell);
    assert_eq!(
        found.len(),
        before.len() + 2,
        "both results joined the list"
    );
    // The dice give 4, 3, 3, 3, 2. Rerolling both twice would leave a 2.
    // Rerolling just the first keeps the second, even with identical words.
    assert_eq!(
        &found[before.len()..],
        ["A smoky quartz (50 gp)", "A smoky quartz (50 gp)"]
    );
    shell.click("Undo add loot");
    assert_eq!(loot(&mut shell), before);
    shell.click("Save rolls for play");
    assert_eq!(loot(&mut shell).last().unwrap(), "Roll 2× gems");
    shell.click("Undo add loot");
    // A new choice after Add has no preview to keep its rejected count alive.
    shell.replace_in("loot rolls", "25");
    shell.click("Roll now");
    assert!(
        !shell.has_target("Add to loot"),
        "a rejected count cannot draw"
    );
    shell.click("Save rolls for play");
    assert_eq!(
        loot(&mut shell),
        before,
        "a rejected count cannot defer its prefix"
    );
    shell = shell.reopen("run-loot");
    ready(&mut shell);
    reads_done(&mut shell);
    shell.click("loot rolls");
    shell.press("ctrl-a ctrl-c");
    assert_eq!(
        shell.clipboard_text().as_deref(),
        Some("25"),
        "recover the rejected roll count"
    );
    shell.press("escape");
    // Roll garnet and pearl, then ten quartz. The next draw must be the ruby.
    use crate::state_context::Slot;
    use splat_content::dice::Random;
    const DICE: Slot<Random> = Slot::new("loot_preview_dice");
    shell.read(|root| {
        root.ctx.set(
            DICE,
            Random::controlled([1, 2, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 4]),
        )
    });
    shell.click("Roll now");
    shell.replace_in("loot rolls", "1");
    shell.type_text("2");
    shell.press("enter");
    let next = shell.read(|root| root.ctx.get(DICE).unwrap().die(4));
    assert_eq!(next, Ok(4), "typing 12 draws only ten more");
    shell = shell.reopen("run-loot");
    ready(&mut shell);
    reads_done(&mut shell);
    shell.replace_in("loot rolls", "25");
    shell.click("Add to loot");
    assert_eq!(
        loot(&mut shell),
        before,
        "a rejected count cannot add the preview"
    );
    shell.replace_in("loot rolls", "12");
    shell.click("Add to loot");
    let added = loot(&mut shell);
    let mut expected = vec!["A smoky quartz (50 gp)"; 12];
    expected[0] = "A cracked garnet (10 gp)";
    expected[1] = "A river pearl (50 gp)";
    assert_eq!(
        &added[before.len()..],
        expected,
        "typing 12 keeps both original rolls after restart"
    );
    shell.click("Undo add loot");
    shell.click("Roll now");
    shell.replace_in("loot rolls", "2");
    shell.press("tab");
    shell.click("Add to loot");
    assert_eq!(
        loot(&mut shell).len(),
        before.len() + 2,
        "accept only the requested results"
    );
    shell.click("Undo add loot");
    shell.replace_in("loot rolls", "25");
    shell.click("Clear roll");
    shell.click("Roll on a table for the encounter");
    assert_eq!(loot(&mut shell), before);
    shell.type_in("Add loot to the encounter", "120 gp in a locked coffer");
    shell.press("enter");
    let added = loot(&mut shell);
    assert_eq!(added.len(), before.len() + 1, "Enter adds a line");
    assert_eq!(
        added.last().map(String::as_str),
        Some("120 gp in a locked coffer")
    );
    shell.type_text("roll");
    let gems = shell.target_starting("gems");
    shell.capture("run-loot__04-loot-table-suggestion__1200x1400");
    shell.click(&gems);
    let rolled = loot(&mut shell);
    assert_eq!(
        rolled.last().map(String::as_str),
        Some("Roll gems"),
        "{rolled:?}"
    );
    // A roll line has its table menu (`target_starting` fails when it has none).
    shell.target_starting("Table for the encounter loot line");
    shell.capture("run-loot__05-loot-in-the-editor__1200x1400");
    shell.click("Remove the encounter loot line 1");
    assert_eq!(
        loot(&mut shell).len(),
        rolled.len() - 1,
        "Remove takes the line"
    );
    // The removal's Undo stands `L` after its words (`kit::Message::action`, #1178).
    shell.capture("run-loot__06-loot-removed__1200x1400");
    shell.click("Undo remove loot");
    assert_eq!(loot(&mut shell), rolled, "Undo puts it back");
    // Typing 25 sends two separate changes. Neither blur nor Save can accept its prefix.
    let rolls = format!("Rolls on gems, the encounter loot line {}", rolled.len());
    let items = format!("Quantity for the encounter loot line {}", rolled.len() - 1);
    shell.replace_in(&rolls, "2");
    shell.type_text("5");
    shell.press("tab");
    shell.replace_in(&items, "0");
    shell.press("tab");
    assert_eq!(loot(&mut shell), rolled);
    assert!(shown(&mut shell, "Enter 1–20. Esc keeps 1."));
    assert!(shown(&mut shell, "Enter 1–999999. Esc keeps 1."));
    shell.capture("run-loot__08-invalid-counts__1200x1400");
    shell.click("Save encounter");
    let saved = std::fs::read_to_string(
        shell
            .campaign()
            .path
            .join(format!("Encounters/{}.md", crate::fixtures::RUN)),
    )
    .unwrap();
    assert!(saved.contains("Roll gems") && !saved.contains("Roll 2× gems"));
    shell = shell.reopen("run-loot");
    ready(&mut shell);
    reads_done(&mut shell);
    shell.click(&rolls);
    shell.press("ctrl-a ctrl-c");
    assert_eq!(shell.clipboard_text().as_deref(), Some("25"));
    shell.click(&format!(
        "Remove the encounter loot line {}",
        rolled.len() - 1
    ));
    let shifted = format!(
        "Rolls on gems, the encounter loot line {}",
        rolled.len() - 1
    );
    shell.click(&shifted);
    shell.press("ctrl-a ctrl-c");
    assert_eq!(shell.clipboard_text().as_deref(), Some("25"));
    shell.click("Undo remove loot");
    shell.replace_in(&rolls, "20");
    shell.press("tab");
    assert_eq!(loot(&mut shell).last().unwrap(), "Roll 20× gems");
    shell.click(&items);
    shell.press("ctrl-a ctrl-c");
    assert_eq!(shell.clipboard_text().as_deref(), Some("0"));
    shell.press("backspace tab");
    assert!(shown(&mut shell, "Enter 1–999999. Esc keeps 1."));
    shell.click(&items);
    shell.press("escape");
    assert!(!shown(&mut shell, "Enter 1–999999. Esc keeps 1."));
    shell.replace_in(&rolls, "1");
    shell.press("tab");
    assert_eq!(loot(&mut shell), rolled);
    // A replacement belongs to its row even across a pane change, another copy
    // of the same roll, removal of the preceding row and recovery.
    shell.click_starting("Roll gems now for the encounter loot line");
    let gem = shell
        .visible_words()
        .find(|words| words.ends_with(" gp)"))
        .expect("the rolled gem above the table");
    shell.click("Back to participants");
    shell.expect_unclipped("Review roll for the encounter");
    shell.click("Add item to the encounter");
    shell.type_in("Add loot to the encounter", "Roll gems");
    shell.click("Add as text");
    shell.click("Back to participants");
    shell.click("Remove the encounter loot line 1");
    assert_eq!(loot(&mut shell), ["Roll gems", "Roll gems"]);
    shell = shell.reopen("run-loot");
    ready(&mut shell);
    reads_done(&mut shell);
    shell.click("Review roll for the encounter");
    shell.replace_in("loot rolls", "25");
    shell.press("tab");
    shell.click("Reroll result 1");
    shell.click("Reroll all");
    shell.click("Update roll");
    assert_eq!(
        loot(&mut shell),
        ["Roll gems", "Roll gems"],
        "a rejected update leaves both rolls"
    );
    shell.click("Replace roll");
    assert_eq!(
        loot(&mut shell),
        ["Roll gems", "Roll gems"],
        "a rejected replacement leaves both rolls"
    );
    shell.replace_in("loot rolls", "1");
    shell.click("Replace roll");
    assert_eq!(loot(&mut shell), [gem.as_str(), "Roll gems"]);
    shell.click("Undo change loot");
    assert_eq!(loot(&mut shell), ["Roll gems", "Roll gems"]);
    shell.click("Back to participants");
    // Removing the actual target must not retarget the preview to its twin.
    shell.click("Roll gems now for the encounter loot line 1");
    shell.click("Back to participants");
    shell.click("Remove the encounter loot line 1");
    shell.expect_no_target(
        "Review roll for the encounter",
        "the roll left with its row",
    );
    assert_eq!(loot(&mut shell), ["Roll gems"]);
    // While a description is empty, its quantity lives only in the recovered edit.
    // Expanding a different row, removing it and Undo must all follow the same edit.
    shell.type_in("Add loot to the encounter", "2× silk scarves");
    shell.press("enter");
    shell.click("Roll gems now for the encounter loot line 1");
    shell.click("Increase loot rolls");
    shell.click("the encounter loot line 2");
    shell.press("ctrl-a backspace");
    shell = shell.reopen("run-loot");
    ready(&mut shell);
    reads_done(&mut shell);
    assert_eq!(loot(&mut shell), ["Roll gems", ""]);
    shell.click("Replace roll");
    assert_eq!(loot(&mut shell).len(), 3);
    shell.click("Quantity for the encounter loot line 3");
    shell.press("ctrl-a ctrl-c");
    assert_eq!(shell.clipboard_text().as_deref(), Some("2"));
    shell.click("Undo change loot");
    shell.click("Back to participants");
    shell.click("Remove the encounter loot line 1");
    assert_eq!(loot(&mut shell), [""]);
    shell.click("Undo remove loot");
    shell.click("Remove the encounter loot line 2");
    assert_eq!(loot(&mut shell), ["Roll gems"]);
    shell.click("Undo remove loot");
    shell.type_in("the encounter loot line 2", "silver bells");
    assert_eq!(loot(&mut shell), ["Roll gems", "2× silver bells"]);
    // A recovered blank description has no line on which to store the count.
    shell.press("ctrl-a backspace");
    shell = shell.reopen("run-loot");
    ready(&mut shell);
    reads_done(&mut shell);
    assert_eq!(loot(&mut shell), ["Roll gems", ""]);
    let quantity = "Quantity for the encounter loot line 2";
    shell.replace_in(quantity, "4");
    shell.click("Add loot to the encounter");
    shell.click(quantity);
    shell.press("ctrl-a ctrl-c");
    assert_eq!(shell.clipboard_text().as_deref(), Some("4"));
    shell.press("ctrl-a");
    shell.type_text("5000000");
    shell.press("escape");
    // Editing a different description must leave the blank row's quantity alone.
    shell.type_in("Add loot to the encounter", "a scarf");
    shell.press("enter");
    shell.replace_in("the encounter loot line 3", "a blue scarf");
    shell.type_in("the encounter loot line 2", "copper bells");
    assert_eq!(
        loot(&mut shell),
        ["Roll gems", "4× copper bells", "a blue scarf"]
    );
    // The arrow keys choose a suggestion: Down from the field takes the first, Down the next, Up
    // the one before; Enter adds the chosen one, not the words. The lines the suggestions add, top
    // to bottom: a table's roll, an item's link.
    let offered = |shell: &mut Shell| {
        shell.settle();
        let mut found: Vec<(gpui::Pixels, String)> = crate::gui::kit::probe::names()
            .into_iter()
            .filter_map(|name| {
                let line = if let Some(rest) = name.strip_prefix("id:loot-suggest-table:") {
                    format!("Roll {}", rest.rsplit_once(':')?.1)
                } else {
                    // An item's line is its link, `[[…]]`, after the list's key.
                    let rest = name.strip_prefix("id:loot-suggest-item:")?;
                    rest[rest.find("[[")?..].to_owned()
                };
                Some((shell.bounds(&name)?.top(), line))
            })
            .collect();
        found.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        found.into_iter().map(|(_, line)| line).collect::<Vec<_>>()
    };
    const WORDS: &str = "e";
    shell.click("Add loot to the encounter");
    shell.type_text(WORDS);
    let shown = offered(&mut shell);
    shell.press("down down up");
    let before = loot(&mut shell);
    shell.press("enter");
    assert_eq!(
        loot(&mut shell),
        [before, vec![shown[0].clone()]].concat(),
        "Enter adds the suggestion the arrows chose, one line"
    );
    shell.type_text(WORDS);
    shell.press("down down");
    let before = loot(&mut shell);
    shell.press("enter");
    assert_eq!(
        loot(&mut shell),
        [before, vec![shown[1].clone()]].concat(),
        "Down twice chooses the second"
    );
    // Escape lets go of the chosen suggestion, then clears the words.
    shell.type_text(WORDS);
    shell.press("down escape");
    assert_eq!(
        offered(&mut shell),
        shown,
        "the first Escape keeps the words"
    );
    let lines = loot(&mut shell);
    shell.press("escape");
    assert!(
        offered(&mut shell).is_empty(),
        "the second Escape clears them"
    );
    assert_eq!(loot(&mut shell), lines, "Escape adds nothing");
    // A chosen table that a refresh takes away: Enter adds nothing, the words stay, and the
    // choice goes.
    shell.type_text(WORDS);
    shell.press("down");
    assert_eq!(offered(&mut shell)[0], "Roll gems", "the table is chosen");
    let campaign = shell.campaign().path;
    let table = walk_md(&campaign)
        .into_iter()
        .find(|path| {
            std::fs::read_to_string(path).is_ok_and(|text| text.contains("splat:rolls key=gems"))
        })
        .expect("the gems table's note");
    std::fs::remove_file(&table).expect("remove the table");
    shell.reload_index(None);
    let gone = |shell: &mut Shell| {
        shell.read(|root| {
            splat_encounters_ui::loot_editor::sources(&root.ctx)
                .is_some_and(|sources| !sources.tables.iter().any(|t| t.key == "gems"))
        })
    };
    assert!(gone(&mut shell), "the index is read without the table");
    let lines = loot(&mut shell);
    shell.press("enter");
    assert_eq!(loot(&mut shell), lines, "a lost choice adds nothing");
    assert!(
        !offered(&mut shell).is_empty(),
        "the words stay, with their other suggestions"
    );
    shell.replace_in("Add loot to the encounter", "2× silk scarves");
    shell.press("enter");
    let at = loot(&mut shell).len();
    shell.click(&format!("the encounter loot line {at}"));
    shell.press("ctrl-a backspace");
    shell.type_text("silver bells");
    assert_eq!(
        loot(&mut shell).last().unwrap(),
        "2× silver bells",
        "clearing a description to retype it keeps its quantity"
    );
    // Keep the incomplete count apart from the accepted line and the pending addition.
    let quantity = format!("Quantity for the encounter loot line {at}");
    shell.type_in("Add loot to the encounter", "a painted token");
    shell.replace_in(&quantity, "many");
    shell = shell.reopen("run-loot");
    ready(&mut shell);
    shell.click(&quantity);
    shell.press("ctrl-a ctrl-c");
    let copied = shell.update(|_, _, cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some("many"));
    assert_eq!(loot(&mut shell).last().unwrap(), "2× silver bells");
    shell.click("Add loot to the encounter");
    shell.press("enter");
    assert_eq!(loot(&mut shell).last().unwrap(), "a painted token");
}

/// The item browser fits the narrow editor. Its link opens the same item
/// the list keeps, including when a quantity changes the displayed name.
#[test]
fn browse_loot_sources() {
    let visible = crate::gui::harness::layout(
        "encounter-item-browser",
        Seed::Loot,
        |shell| {
            ready(shell);
            reads_done(shell);
            open_encounter(shell, crate::fixtures::RUN);
            shell.click("Add item to the encounter");
        },
        |shell| {
            shell.expect_unclipped("Add loot to the encounter");
            let rows = shell.whole_rows("loot-suggest-item:");
            if shell.size().width == px(960.) {
                shell.click("Filter loot by rarity");
                shell.click_starting("Uncommon (");
                shell.capture_layout("encounter-item-filtered");
            }
            rows
        },
    );
    assert!(
        visible.minimum > 0
            && visible.narrow > visible.minimum
            && visible.desktop > visible.compact
            && visible.tall > visible.desktop
            && visible.full_4k >= visible.tall,
        "a taller browser shows more items: {visible:?}"
    );
    // On a short screen, moving past the last visible item scrolls the picker.
    let mut small = Shell::small("encounter-item-keys", Seed::Loot);
    ready(&mut small);
    reads_done(&mut small);
    open_encounter(&mut small, crate::fixtures::RUN);
    small.click("Add item to the encounter");
    assert!(!small.shows_text(splat_content_ui::library::BUILTIN_NAME));
    small.click("Add loot to the encounter");
    small.press("down down down down down down down down down down");
    let selected = small
        .read(|root| {
            root.pages
                .encounters
                .loot
                .values()
                .find_map(super::loot::LootState::highlighted_item)
        })
        .unwrap();
    let title = splat_encounters_ui::loot_editor::shown(&selected).unwrap();
    small.expect_unclipped(&format!("Add {title} to loot"));
    small.expect_unclipped("Next items");
    small.press("enter");
    assert_eq!(loot(&mut small).last(), Some(&selected));
    small.expect_unclipped("Undo add loot");

    // Lookup leaves one column. Inline page turns must stay above the
    // variable-height rows and below the search field.
    small.press("ctrl-k");
    small.expect_unclipped("Resize Lookup column");
    let field = small.expect_bounds("Add loot to the encounter", "inline search");
    let pager = small.expect_bounds("Next items", "inline page turns");
    let first = crate::gui::kit::probe::names()
        .into_iter()
        .filter(|name| name.starts_with("id:loot-suggest-item:"))
        .map(|name| small.expect_bounds(&name, "item choice").top())
        .reduce(gpui::Pixels::min)
        .expect("the inline list has items");
    assert!(field.bottom() <= pager.top() && pager.bottom() <= first);
    for (width, height) in [(1920, 1080), (960, 1080), (1200, 1400)] {
        let mut shell = Shell::sized("loot-sources", Seed::Loot, width as f32, height as f32);
        ready(&mut shell);
        reads_done(&mut shell);
        open_encounter(&mut shell, crate::fixtures::RUN);
        shell.click("Roll on a table for the encounter");
        if width == 1920 {
            let picker = shell.expect_bounds("Choose gems", "the loot picker");
            let toggle = shell.expect_bounds("Roll on a table for the encounter", "the roster");
            assert!(
                picker.left() > toggle.right(),
                "the picker sits beside the roster"
            );
            shell.click("Back to participants");
            shell.expect_no_target(
                "Choose gems",
                "closing the picker restores the participant pane",
            );
            compact_adds(&mut shell);
            expect_full_width(
                &mut shell,
                "Encounter name",
                "Read-aloud and notes",
                "Find a creature or party member",
                "id:encounter-start-another",
                true,
            );
            shell.capture("encounter-build__09b-participants__1920x1080");
            shell.click_through(&["Filter creatures", "Habitat"]);
            shell.capture("encounter-build__09c-habitat__1920x1080");
            shell.press("escape escape");
            shell.click("Roll on a table for the encounter");
        }
        shell.click("Choose gems");
        shell.click("Roll now");
        shell.scroll_into_view("Add to loot");
        shell.capture(&format!("loot-sources__00-preview__{width}x{height}"));
        shell.click("Add item to the encounter");
        shell.click("Filter loot by rarity");
        shell.capture(&format!("loot-sources__01-rarity__{width}x{height}"));
        shell.click_starting("Uncommon (");
        shell.type_in("Add loot to the encounter", "Veilglass");
        shell.expect_no_target(
            "Add Veilglass Lantern to loot",
            "the package gives the lantern no rarity",
        );
        shell.click("Filter loot by rarity");
        shell.click("Clear rarity");
        shell.click("Increase loot quantity");
        shell.scroll_into_view("Add Veilglass Lantern to loot");
        if shell.has_target("Quick loot") {
            shell.expect_no_target("Clear search", "the disabled mirror offers no Clear");
            shell.expect_unclipped("Clear item");
        }
        shell.capture(&format!("loot-sources__02-found__{width}x{height}"));
        shell.click("Add Veilglass Lantern to loot");
        let lines = loot(&mut shell);
        let line = lines.last().expect("an item in the draft");
        assert_eq!(
            splat_encounters_ui::loot_editor::shown(line),
            Some("2× Veilglass Lantern"),
            "the quantity is part of the saved link"
        );
        shell.click("Add item to the encounter");
        shell.click("Discard");
        shell.expect_no_target("Undo add loot", "the clean draft has no loot action");
        shell.click_starting("Undo discard");
        shell.expect_bounds(
            "Undo add loot",
            "Undo discard restores the draft’s loot action",
        );
        shell.click("Save encounter");
        let note = shell
            .campaign()
            .path
            .join(format!("Encounters/{}.md", crate::fixtures::RUN));
        assert_eq!(
            splat_content::content::loot::items(&std::fs::read_to_string(&note).unwrap()),
            lines,
            "the saved encounter keeps the displayed item's quantity and target"
        );
        shell.click("Open Veilglass Lantern in Lookup");
        shell.capture(&format!("loot-sources__03-linked__{width}x{height}"));
        if width == 1920 {
            expect_full_width(
                &mut shell,
                "Encounter name",
                "Read-aloud and notes",
                "Find a creature or party member",
                "id:encounter-start-another",
                true,
            );
        }
        shell.expect_unclipped("Review roll for the encounter");
        assert_eq!(
            shell.lookup_entry_name().as_deref(),
            Some("Veilglass Lantern"),
            "the selected source opens in Lookup"
        );
        // The file can change outside Splat without changing any item text.
        shell.click("Close Lookup");
        shell.expect_bounds(
            "Undo add loot",
            "the open draft still owns its last addition",
        );
        // Adding an item did not accept the table preview. Keep that choice until Clear.
        assert!(shell.read_app(|app| app.encounters.plan_group_blocked().is_none()));
        shell.expect_unclipped("Review roll");
        shell.click("Review roll for the encounter");
        shell.click_starting("id:loot-clear:encounter:");
        shell.click("Choose a different roll table");
        shell.click("Choose gems");
        shell.click_starting("id:loot-clear:encounter:");
        shell.click("Add item to the encounter");
        shell.click("Increase loot quantity");
        shell.click("Back to participants");
        shell.expect_unclipped("Review item");
        shell.click("Review item for the encounter");
        shell.click("Clear item");
        assert_eq!(loot(&mut shell), lines);
        shell.click("id:encounter-back");
        assert!(
            shell.read(|root| root.pages.encounters.loot.is_empty()),
            "closing the last draft releases its loot searches, previews and Undo"
        );
        let text = std::fs::read_to_string(&note).unwrap();
        let edited = text.replace("## Loot", "A new clue.\n\n## Loot");
        assert_ne!(edited, text);
        std::fs::write(&note, edited).unwrap();
        reload(&mut shell);
        open_encounter(&mut shell, crate::fixtures::RUN);
        assert_eq!(loot(&mut shell), lines);
        shell.expect_no_target(
            "Undo add loot",
            "the old addition belongs to the previous draft",
        );
        if width == 1200 {
            // A rejected quantity by itself must survive a restart, even at the default.
            shell.click("Add item to the encounter");
            shell.replace_in("loot quantity", "0");
            shell = shell.reopen("loot-sources");
            ready(&mut shell);
            reads_done(&mut shell);
            shell.click("loot quantity");
            shell.press("ctrl-a ctrl-c");
            assert_eq!(
                shell.clipboard_text().as_deref(),
                Some("0"),
                "recover the rejected quantity"
            );
            shell.click("Roll on a table for the encounter");
            shell.click("Choose gems");
            shell.click("Save rolls for play");
            assert_eq!(
                loot(&mut shell).last().unwrap(),
                "Roll gems",
                "the other picker still works"
            );
            shell.click("Undo add loot");
            shell.click("Review item for the encounter");
            shell.click("Clear item");
            shell.click("Increase loot quantity");
            shell.type_in("Add loot to the encounter", "Veilglass");
            shell.replace_in("loot quantity", "0");
            shell.click("Add Veilglass Lantern to loot");
            shell.click("Add as text");
            shell.click("Add loot to the encounter");
            shell.press("enter");
            assert_eq!(
                loot(&mut shell),
                lines,
                "no item action may use the earlier quantity"
            );
            shell.click("Back to participants");
            shell.click("Add loot to the encounter");
            shell.press("enter");
            assert_eq!(
                loot(&mut shell),
                lines,
                "Quick refuses the rejected quantity"
            );
            shell.replace_in("loot quantity", "2");
            shell.click("Add as text");
            assert_eq!(
                loot(&mut shell).last().unwrap(),
                "2× Veilglass",
                "the correction keeps the description"
            );
        }
    }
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

/// Every Markdown file under `folder`.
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

/// `Make it yours`: the creature pane in Add participants' place; a changed hit points value
/// makes it Unsaved; Save creature writes the copy and closes the pane.
#[test]
fn a_creature_made_yours_is_edited_beside_the_roster() {
    let mut shell = Shell::new("encounter-build", Seed::Campaign);
    let package = shell.read_app(|app| {
        app.campaigns
            .modules()
            .iter()
            .find(|module| module.name == "Ashen Marches")
            .map(|module| module.path.join("Creatures/Cinder Wolf.md"))
            .expect("the package")
    });
    // The package creature's CR does not read, and its AC is a value the form does not show.
    let wolf = std::fs::read_to_string(&package).unwrap();
    for row in ["| Challenge | 1 (XP 200; PB +2) |", "| Armor Class | 13 |"] {
        assert!(wolf.contains(row), "{wolf}");
    }
    let wolf = wolf
        .replace(
            "| Challenge | 1 (XP 200; PB +2) |",
            "| Challenge | None (see the lair) |",
        )
        .replace("| Armor Class | 13 |", "| Armor Class | None |");
    std::fs::write(&package, wolf).unwrap();
    ready(&mut shell);
    open_encounter(&mut shell, "Shrine of Cinders");
    let campaign = shell.read_app(|app| app.campaigns.active_campaign().unwrap().path);
    let notes = walk_md(&campaign).len();
    let menu = "id:roster-menu:actor_cultist_2-button";
    shell.click(menu);
    shell.expect_unclipped("Make it yours");
    shell.click("Make it yours");
    assert!(shell.read(|root| root.app.encounters.creature_open()));
    assert_eq!(
        walk_md(&campaign).len(),
        notes,
        "a package creature opens as a draft of its copy: nothing is written before Save"
    );
    assert!(shell.bounds("Save creature").is_some());
    shell.capture("encounter-build__15-make-it-yours__1200x800");
    expect_save_key(&mut shell, "Save creature");
    assert_eq!(
        shell.update(|root, _, _| root
            .app
            .encounters
            .creature_view()
            .map(|view| view.save_blocked)),
        Some(None),
        "an unchanged copy can be saved: Save makes the copy"
    );
    // Hit points take the keyboard as the pane opens.
    shell.type_text("77");
    shell = shell.reopen("encounter-build");
    ready(&mut shell);
    assert_eq!(
        walk_md(&campaign).len(),
        notes,
        "recovery did not create the copy"
    );
    let dirty = shell.update_app(|app| {
        app.encounters
            .creature_view()
            .map(|view| (view.hp, view.dirty))
    });
    assert_eq!(dirty, Some(("77".to_owned(), true)));
    // Lookup can still drop the original while the finder shows a pending copy.
    let before = roster_len(&mut shell);
    shell.update_and_notify(|root| {
        let package = root
            .app
            .campaigns
            .modules()
            .iter()
            .find(|module| module.name == crate::fixtures::MODULE)
            .unwrap();
        let cultist = crate::lookup::EntryFile {
            folder: crate::lookup::Folder::Package(package.id),
            path: "Creatures/Ember Cultist.md".to_owned(),
            id: crate::fixtures::module_entry_id("ember_cultist"),
            heading: None,
        };
        assert!(root.app.encounters.add_dropped(Roster::Encounter, &cultist));
    });
    assert_eq!(roster_len(&mut shell), before + 1);
    shell.click("Undo add Ember Cultist");
    assert_eq!(roster_len(&mut shell), before);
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
    shell.click(undo);
    let notes = notes + 1;
    // Both rows hold the same source. The recovered copy follows the moved row.
    let target = |shell: &mut Shell| {
        shell.update(|root, _, _| {
            root.app
                .encounters
                .roster_view(&root.ctx, &root.app.party, false)
                .unwrap()
                .rows
                .into_iter()
                .find(|row| {
                    row.parts
                        .iter()
                        .any(|(words, _, _)| words == "Copy goes here")
                })
                .expect("one marked copy destination")
        })
    };
    let original = target(&mut shell);
    assert_eq!(original.key, "actor_cultist_2");
    shell.click_through(&[menu, "Move up"]);
    let moved = target(&mut shell);
    assert_ne!(original.index, moved.index);
    assert_eq!(original.key, moved.key);
    shell.click_through(&[menu, "Remove"]);
    shell.expect_unclipped("Use a new row");
    shell.click("Hit points");
    shell.press("ctrl-s");
    assert_eq!(
        walk_md(&campaign).len(),
        notes,
        "no save without a destination"
    );
    assert!(shell.read_app(|app| app.encounters.creature_open()));
    shell.click(&format!("Undo remove {}", original.name));
    assert_eq!(target(&mut shell).key, original.key);
    shell.click("Save creature");
    assert!(
        !shell.read_app(|app| app.encounters.creature_open()),
        "Save creature writes it and closes the pane"
    );
    assert_eq!(walk_md(&campaign).len(), notes + 1, "Save writes the copy");
    assert_eq!(std::fs::read(duplicate).unwrap(), other);
    let names = shell.read_app(|app| app.encounters.roster_names().unwrap());
    assert_eq!(names[moved.index], format!("{} copy", original.name));
    assert_eq!(
        names[original.index], original.name,
        "the other row kept its creature"
    );
    // T8: a creature in no package, made up beside the roster. Its name takes the keyboard;
    // its first Save writes it as this campaign's creature and adds it to the roster.
    let before = roster_len(&mut shell);
    shell.click("New creature");
    assert!(shell.read(|root| root.app.encounters.creature_open()));
    shell.type_text("Ash Wight");
    for (field, words) in [
        ("Hit points", "27"),
        ("Armor class", "13"),
        ("Initiative bonus", "+3"),
    ] {
        shell.click(field);
        shell.type_text(words);
    }
    shell.capture("encounter-build__15b-new-creature__1200x800");
    expect_save_key(&mut shell, "Save creature");
    shell.click("Save creature");
    let refused =
        shell.update_app(|app| app.encounters.creature_view().and_then(|view| view.error));
    let names = shell.read_app(|app| app.encounters.roster_names().unwrap_or_default());
    assert_eq!(names.len(), before + 1, "{names:?} {refused:?}");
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
    // R4: with no CR its XP is not known, and its row offers Set CR there; a creature with a
    // CR has none. Set CR opens it at its CR, and its XP then counts.
    shell.expect_bounds(
        "Set the CR of Ash Wight",
        "a creature with no CR offers Set CR",
    );
    let unknown = crate::gui::kit::probe::names()
        .into_iter()
        .filter(|name| name.starts_with("Set the CR of "))
        .count();
    assert_eq!(
        unknown, 1,
        "only the row whose XP is not known offers Set CR"
    );
    let xp = |shell: &mut Shell| roster_difficulty(shell);
    let without = xp(&mut shell);
    assert_eq!(without, "XP 400 · 1 creature has unknown XP");
    shell.capture("encounter-build__15c-set-cr__1200x800");
    // An outside edit between the read and the press must survive Undo.
    let original_file = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("{original_file}\nOutside edit.\n")).unwrap();
    shell.click("Undo make creature Ash Wight");
    assert!(file.exists(), "a creature changed since it was made stays");
    assert!(shown(
        &mut shell,
        "Nothing was put back. Ash Wight.md changed on disk. No outside edit was replaced. \
         Check the note first. Made creature “Ash Wight”."
    ));
    std::fs::write(&file, original_file).unwrap();
    // Its Undo takes away only the row its Save added: a row the DM added keeps the creature.
    let key = shell.read_app(|app| app.encounters.roster_slots().last().unwrap().0.clone());
    shell.click(&format!("id:roster-menu:{key}-button"));
    shell.click("Duplicate");
    shell.click_through(&["1 older result", "Undo make creature Ash Wight"]);
    assert!(
        file.exists(),
        "a creature that a row of the DM's names stays"
    );
    assert!(shown(
        &mut shell,
        "Nothing was put back. Shrine of Cinders depends on it. Remove the Ash Wight row \
         first. Made creature “Ash Wight”."
    ));
    shell.click("Undo add Ash Wight");
    shell.click("Set the CR of Ash Wight");
    assert!(shell.read(|root| root.app.encounters.creature_open()));
    // A focused unchanged creature cannot hand Ctrl+S to the changed encounter.
    expect_save_key(&mut shell, "Save creature");
    shell.press("ctrl-s");
    assert!(shell.encounter_dirty());
    assert!(shell.read_app(|app| app.encounters.creature_open()));
    shell.type_text("1/2");
    expect_save_key(&mut shell, "Save creature");
    let encounter = shell.read_app(|app| campaign.join(app.encounters.draft_path().unwrap()));
    let original = std::fs::read(&encounter).unwrap();
    assert!(shell.encounter_dirty());
    shell.press("ctrl-s");
    assert!(shell.encounter_dirty(), "Ctrl+S saved only the creature");
    assert_eq!(std::fs::read(encounter).unwrap(), original);
    let refused = shell.update_app(|app| {
        app.encounters
            .creature_view()
            .map(|view| (view.cr, view.error))
    });
    assert!(
        shell.bounds("Set the CR of Ash Wight").is_none(),
        "with its CR set, its XP is known: {refused:?} {}",
        std::fs::read_to_string(&file).unwrap()
    );
    let with = xp(&mut shell);
    assert!(
        with.contains("XP 500") && !with.contains("not known"),
        "{with}"
    );
    assert_eq!(
        stat("max_hp").1.as_deref(),
        Some("1/2 (XP 100; PB +2)"),
        "the CR is saved in its note, with its XP"
    );
    assert!(
        shell.bounds("Undo make creature Ash Wight").is_none(),
        "Saving the new CR ends Undo make creature"
    );
    // A creature whose name another entry has says what that does to links, before Save, with
    // the words and rule Copy to campaign uses.
    shell.type_in("New creature", "Cinder Wolf");
    assert!(
        shell.texts().iter().any(|(text, _)| text
            .starts_with("Another entry has the name “Cinder Wolf”.")
            && text.contains("name links ask you to choose.")
            && text.contains("ID links keep their target.")),
        "a taken name warns before Save"
    );
    // A refused open changes no form, no focus and no text: Set CR while this form has changes
    // leaves the keyboard in its name.
    let set_cr = || Query::under("roster-set-cr:actor_wolf_2", "Set the CR of Cinder Wolf");
    shell.click_through(&["Discard creature changes", "Discard", "id:encounter-back"]);
    ready(&mut shell);
    open_encounter(&mut shell, "Bridge Ambush");
    shell.type_in("New creature", "Bone Rat");
    shell.click(set_cr());
    // Keys after it go to no field of the form: the refused open asked for no focus.
    shell.type_text("2");
    let form = shell.update_app(|app| {
        app.encounters
            .creature_view()
            .map(|view| (view.name, view.cr, view.copy_of.map(|(from, _)| from)))
    });
    assert_eq!(
        form,
        Some(("Bone Rat".to_owned(), String::new(), None)),
        "the refused open left the form and its text as they were, and put the keyboard in none of its fields"
    );
    // Discard before the first Save keeps the form for Undo discard.
    shell.click("Discard creature changes");
    assert!(!shell.read(|root| root.app.encounters.creature_open()));
    shell.click("Undo discard of Bone Rat");
    assert_eq!(
        shell.update(|root, _, _| root.app.encounters.creature_view().map(|view| view.name)),
        Some("Bone Rat".to_owned()),
        "Undo discard brings the form back"
    );
    // Hit points take the one check the run's Arrivals uses: 0 is refused with its reason.
    for (field, words) in [("Hit points", "0"), ("Armor class", "12")] {
        shell.click(field);
        shell.type_text(words);
    }
    shell.click("Save creature");
    assert_eq!(
        shell.update(|root, _, _| root
            .app
            .encounters
            .creature_view()
            .and_then(|view| view.error)),
        Some("HP must be from 1 to 1000000.".to_owned()),
        "0 hit points are refused"
    );
    shell.replace_in("Hit points", "4");
    shell.click("Save creature");
    let rat = campaign.join("Creatures/Bone Rat.md");
    assert!(rat.exists(), "the made-up creature is written");
    assert!(shown(&mut shell, "Made creature “Bone Rat”."));
    // Set CR on a package creature opens a draft of its copy: nothing is written, and closing
    // leaves no copy and the row as it was.
    let notes = walk_md(&campaign).len();
    let roster = shell.read_app(|app| app.encounters.roster_names().unwrap_or_default());
    shell.click(set_cr());
    assert_eq!(
        shell.update(|root, _, _| root
            .app
            .encounters
            .creature_view()
            .and_then(|view| view.copy_of.map(|(from, _)| from))),
        Some("Cinder Wolf".to_owned())
    );
    assert!(shown(&mut shell, "Copy of Cinder Wolf"));
    assert_eq!(walk_md(&campaign).len(), notes, "Set CR writes nothing");
    // The copy is work no file has yet: Save makes it as it is, and Discard keeps its Undo.
    assert!(shell.bounds("Done with this creature").is_none());
    shell.click("Discard creature changes");
    assert_eq!(walk_md(&campaign).len(), notes, "closing leaves no copy");
    assert!(shell.bounds("Undo discard of Cinder Wolf copy").is_some());
    assert_eq!(
        shell.read(|root| root.app.encounters.roster_names().unwrap_or_default()),
        roster,
        "closing leaves the row as it was"
    );
    // Its CR takes the keyboard; Save makes the copy, keeps the words the field does not show
    // and the values it does not check, and puts the copy in the row.
    shell.click(set_cr());
    shell.type_text("2");
    shell.click("Save creature");
    assert_eq!(walk_md(&campaign).len(), notes + 1, "Save makes the copy");
    let copy = campaign.join("Cinder Wolf copy.md");
    let words = std::fs::read_to_string(&copy).expect("the copy");
    let entry = splat_content::content::Entry::parse("Cinder Wolf copy.md", &words).unwrap();
    let challenge = entry.fields["splat_creature"]["cr_text"]
        .as_str()
        .map(str::to_owned);
    assert_eq!(
        challenge.as_deref(),
        Some("2 (see the lair; XP 450; PB +2)"),
        "the new CR keeps the DM's words"
    );
    assert_eq!(
        challenge
            .as_deref()
            .and_then(splat_content::content::stat_blocks::challenge_xp),
        Some(450)
    );
    assert!(
        words.contains("| Armor Class | None |"),
        "a value the DM did not change stays as it was, unchecked: {words}"
    );
    assert_eq!(
        crate::gui::kit::probe::unique_name(|name| name.starts_with("Set the CR of Cinder Wolf"))
            .map(|name| name.contains("Cinder Wolf copy")),
        Some(false),
        "the row now names the copy, whose XP is known; the other wolf still offers Set CR"
    );
    // The made creature's result outlives the encounter draft: its note is still there. Each
    // discarded encounter keeps its own Undo: Shrine of Cinders and Bridge Ambush.
    shell.click_through(&["Discard", "id:encounter-back"]);
    ready(&mut shell);
    shell.click(Query::from("3 older results").role(gpui::Role::Button));
    assert!(shown(&mut shell, "Made creature “Bone Rat”."));
    shell.click("Undo make creature Bone Rat");
    assert!(!rat.exists(), "Undo removes the note it made");
    assert!(!shown(&mut shell, "Made creature “Bone Rat”."));
}

/// The encounter's file changed on disk under a draft: Save is refused and the conflict takes
/// the editor's place, with the draft beside the file; Overwrite with my draft saves it.
#[test]
fn a_changed_file_shows_the_draft_beside_it() {
    let mut shell = Shell::new("encounter-build", Seed::Campaign);
    ready(&mut shell);
    open_encounter(&mut shell, "");
    let path = shell.read_app(|app| {
        let active = app.campaigns.active_campaign().unwrap();
        active
            .path
            .join(app.encounters.draft_path().unwrap_or_default())
    });
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("\n## ", "\nAn outside edit.\n\n## ")).unwrap();
    shell.click("Encounter name");
    shell.press("end");
    shell.type_text(" again");
    shell.click("Save encounter");
    assert!(
        shell.read_app(|app| app.encounters.encounter_disk().is_some()),
        "Save found the change on disk"
    );
    assert!(shell.has_target("Overwrite with my draft"));
    assert!(shell.has_target("Use disk version"));
    shell.capture("encounter-build__16-encounter-changed-on-disk__1200x800");
    shell.click("Copy my draft");
    assert_eq!(
        shell.clipboard_text(),
        shell.read_app(|app| app.encounters.encounter_disk().map(|view| view.draft))
    );
    assert!(!shell.shows_text("In the file now"));
    shell.click("Compare source text");
    assert!(shell.shows_text("This includes differences in spacing and formatting."));
    assert!(
        shell.shows_text("1 line differs"),
        "only the name changed, including when the roster has package links"
    );
    for _ in 0..8 {
        if shell.shows_text("An outside edit.") || !shell.has_target("Next difference") {
            break;
        }
        shell.click("Next difference");
    }
    assert!(shell.shows_text("An outside edit."));
    shell.capture("encounter-build__16b-compare-source__1200x800");
    shell.click_through(&["Overwrite with my draft", "Replace file"]);
    assert!(shell.read_app(|app| app.encounters.encounter_disk().is_none()));
    assert!(!shell.encounter_dirty(), "Overwrite saved the draft");
    assert!(std::fs::read_to_string(&path).unwrap().contains(" again"));
}

#[test]
fn source_comparison_uses_the_available_height() {
    let views = crate::gui::harness::layout(
        "encounter-comparison",
        Seed::Campaign,
        |shell| {
            ready(shell);
            open_encounter(shell, "");
            let path = shell.read_app(|app| {
                app.campaigns
                    .active_campaign()
                    .unwrap()
                    .path
                    .join(app.encounters.draft_path().unwrap())
            });
            let mut text = std::fs::read_to_string(&path).unwrap();
            text.push_str(&"\nAnother line outside Splat.".repeat(100));
            std::fs::write(path, text).unwrap();
            shell.click("Encounter name");
            shell.press("end");
            shell.type_text(" again");
            shell.click("Save encounter");
            shell.click("Compare source text");
        },
        |shell| {
            shell
                .expect_bounds("Encounter comparison", "the source is open")
                .size
        },
    );
    assert!(
        views.minimum.height < views.narrow.height
            && views.compact.height < views.desktop.height
            && views.desktop.height < views.tall.height
            && views.desktop.width > views.narrow.width
            && views.full_4k.width >= views.tall.width,
        "{views:?}"
    );
}

/// Issue #1209: a roster creature's file is deleted outside Splat after the editor read the
/// campaign, and Start fight or Save comes before the next read. Each checks a read made at the
/// press, and the footer says the deleted creature in its warning tone, never as a failed act.
/// A replacement ends it through the refusal watch, and the replacement's Undo brings it back.
#[test]
fn a_creature_deleted_outside_splat_refuses_start_and_save() {
    use crate::design::Tone;
    let mut shell = Shell::new("encounter-deleted-creature", Seed::Campaign);
    let cultist = shell.read_app(|app| {
        app.campaigns
            .modules()
            .iter()
            .find(|module| module.name == "Ashen Marches")
            .map(|module| module.path.join("Creatures/Ember Cultist.md"))
            .expect("the package")
    });
    let text = std::fs::read_to_string(&cultist).unwrap();
    let footer = |shell: &mut Shell| {
        shell.settle();
        shell.update_app(|app| {
            let path = app.campaigns.active_campaign().unwrap().path;
            app.encounters
                .editor_footer(&crate::design::outcome::PaneFrame::new(), &path)
                .into_iter()
                .map(|line| (line.tone, line.words))
                .collect::<Vec<_>>()
        })
    };
    // The deleted creature, in its warning tone, and no line in the error tone.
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
    // Replace both rows, then Undo the replacement.
    let repair_and_undo = |shell: &mut Shell, act: &str| {
        if act == "Start fight" {
            shell.click("Replace missing creature");
        } else {
            shell.click("id:roster-edit:actor_cultist_2");
        }
        shell.type_in("Replacement creature", "Cinder");
        shell.click("Use Cinder Wolf");
        let lines = footer(shell);
        assert!(cleared(&lines), "{act}: the replacement ends it: {lines:?}");
        shell.click_starting("Undo ");
        let lines = footer(shell);
        assert!(warned(&lines), "{act}: Undo brings it back: {lines:?}");
    };
    // A group's Save takes the same path: it refuses from its own read, and the page takes that
    // read, so the member's row says the deleted creature (Save's words point there) and the
    // footer says no failure.
    ready(&mut shell);
    shell.type_in("New group", "Cult Cell");
    shell.type_in("Find a creature", "Ember");
    shell.click("Add Ember Cultist");
    shell.replace_in("Find a creature", "Cinder");
    shell.click("Add Cinder Wolf");
    let wolf = cultist.with_file_name("Cinder Wolf.md");
    let wolf_text = std::fs::read(&wolf).unwrap();
    shell.update_app(|app| app.encounters.hold_reads = true);
    std::fs::remove_file(&wolf).unwrap();
    std::fs::remove_file(&cultist).unwrap();
    shell.press("ctrl-s");
    shell.update_app(|app| app.encounters.hold_reads = false);
    let (lines, elsewhere) = shell.update_app(|app| {
        let path = app.campaigns.active_campaign().unwrap().path;
        let encounters = &mut app.encounters;
        let lines: Vec<_> = encounters
            .group_footer(&crate::design::outcome::PaneFrame::new(), &path)
            .into_iter()
            .map(|line| (line.tone, line.words))
            .collect();
        (
            lines,
            encounters.group_frame(None).and_then(|view| view.elsewhere),
        )
    });
    assert!(
        lines.iter().all(|(tone, _)| *tone != Tone::Error),
        "Save group: no failure: {lines:?}"
    );
    assert!(
        elsewhere.is_some(),
        "Save group: the member's row says the deleted creature: {lines:?}"
    );
    assert_eq!(
        shell.read(|root| root.app.encounters.group_open()),
        Some(true),
        "Save group: nothing saved"
    );
    for name in ["Ember Cultist", "Cinder Wolf"] {
        assert!(
            shell.has_target(&format!("Replace {name}")),
            "the repair names {name}"
        );
        assert!(
            shell.has_text(|words| words.contains(name) && words.contains("was deleted")),
            "the row explains the loss of {name}"
        );
    }
    shell.capture("encounter-deleted-creature__00-group-save-refused__1200x800");
    std::fs::write(&wolf, wolf_text).unwrap();
    std::fs::write(&cultist, &text).unwrap();
    shell.click("Discard");
    reload(&mut shell);
    // An unreadable creature has a Library action. Its row cannot open an edit form.
    open_encounter(&mut shell, "Shrine of Cinders");
    shell.update_app(|app| app.encounters.hold_reads = true);
    let broken = text.replacen("splat_name:", "splat_name: [", 1);
    std::fs::write(&cultist, broken).unwrap();
    shell.click("id:encounter-start");
    shell.update_app(|app| app.encounters.hold_reads = false);
    shell.expect_no_target(
        "Replace missing creature",
        "an unreadable creature needs repair",
    );
    shell.expect_bounds(
        "id:roster-repair:actor_cultist_1",
        "a broken creature offers repair",
    );
    let menu = "id:roster-menu:actor_cultist_1-button";
    shell.scroll_into_view(menu);
    let edits = crate::gui::kit::probe::find_all("Edit").len();
    shell.click(menu);
    shell.expect_unclipped("Remove");
    assert_eq!(
        crate::gui::kit::probe::find_all("Edit").len(),
        edits,
        "a repair-only row has no Edit command"
    );
    shell.press("escape");
    std::fs::write(&cultist, &text).unwrap();
    shell.click("id:encounter-back");
    reload(&mut shell);
    for act in ["Start fight", "Save encounter"] {
        ready(&mut shell);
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
        // The page now holds the read that saw the deletion: the act pressed again refuses
        // from it, the ordinary path, and says the same, with the rows' names.
        shell.click(button);
        assert_eq!(
            footer(&mut shell),
            lines,
            "{act}: the same footer as a press after the page read the deletion"
        );
        assert_eq!(
            shell.read(|root| root.app.page),
            Page::Encounters,
            "{act}: no fight started"
        );
        shell.capture(&format!(
            "encounter-deleted-creature__{}-refused__1200x800",
            if act == "Start fight" {
                "01-start"
            } else {
                "02-save"
            }
        ));
        repair_and_undo(&mut shell, act);
        // The creature comes back for the next act, and the list reads it.
        std::fs::write(&cultist, &text).unwrap();
        if act == "Start fight" {
            shell.click("id:encounter-back");
            reload(&mut shell);
        }
    }
}

/// The same open draft with and without Lookup, including the two widths at 2160 px high.
fn editor_layout(name: &str, roster: Roster) {
    let (seed, title, notes, search, action) = match roster {
        Roster::Encounter => (
            Seed::Campaign,
            "Encounter name",
            "Read-aloud and notes",
            "Find a creature or party member",
            "id:encounter-start",
        ),
        Roster::Group => (
            Seed::Groups,
            "Group name",
            "Group notes",
            "Find a creature",
            "Save group",
        ),
    };
    #[derive(Clone, Copy, Debug)]
    struct View {
        notes: gpui::Size<gpui::Pixels>,
        adds: usize,
    }
    let measure = |shell: &mut Shell, stage: &str| {
        shell.capture_layout(stage);
        if matches!(roster, Roster::Group) {
            let side = format!("{} Rivals", crate::gui::icons::GROUP);
            let key = shell.update_app(|app| {
                app.encounters.group_frame(None).unwrap().fields.members[0]
                    .key
                    .clone()
            });
            let start = shell.expect_text(Query::under(format!("roster-drop:{key}"), &side));
            let end = shell
                .text_bounds(|line| line.replace('\u{a0}', " ") == "as Ember Cultist")
                .expect("the member’s base creature");
            let stats = shell.expect_unclipped("Drag row 1");
            let edit = shell.expect_unclipped("id:member-edit-0");
            assert!(
                [stats, start, end]
                    .iter()
                    .all(|part| part.right() <= edit.left()),
                "the member's stats {stats:?} must clear Edit {edit:?}"
            );
        }
        if shell.size().width >= px(1920.0) {
            expect_full_width(shell, title, notes, search, action, true);
        }
        View {
            notes: shell.expect_unclipped(notes).size,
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
        shell.press("ctrl-k");
        shell.expect_index();
        shell.type_text("Guard");
        let lookup = measure(shell, &lookup_name);
        shell.expect_unclipped(crate::lookup::SEARCH_NAME);
        assert_eq!(shell.lookup_query(), "Guard");
        if shell.size().width == px(3840.) {
            let edge = "Resize Lookup column";
            let from = shell.bounds(edge).unwrap().center();
            shell.drag(from, point(from.x - px(64.), from.y));
            let divider = shell.bounds(edge).unwrap().center();
            assert_eq!(divider.x, from.x - px(64.), "Lookup follows its splitter");
            let end = shell.bounds(search).unwrap().right();
            assert!(
                divider.x - end <= crate::gui::theme::XXL * 2.,
                "keep the finder beside Lookup: {end:?} to {divider:?}"
            );
            shell.capture_layout(&format!("{name}-lookup-resized"));
        }
        if roster == Roster::Encounter {
            shell.click("Close Lookup");
            shell.expect_unclipped(search);
            shell.expect_no_target("Clear creature search", "Lookup left creature search empty");
            assert_eq!(shell.whole_rows("add:"), plain.adds);
            creature_filters(shell, name, search);
        }
        (plain, lookup)
    });
    let plain = views.map(|view| view.0);
    let lookup = views.map(|view| view.1);
    for (stage, views) in [(name, &plain), (lookup_name.as_str(), &lookup)] {
        let wider = views.desktop.notes.height > views.narrow.notes.height
            && views.desktop.notes.height > views.compact.notes.height
            && views.full_4k.notes.width > views.tall.notes.width;
        let taller = views.desktop.adds > views.compact.adds
            && views.tall.notes.height > views.desktop.notes.height
            && views.tall.adds > views.desktop.adds
            && views.full_4k.adds >= views.tall.adds;
        assert!(
            wider && taller,
            "{stage}: wider shows more notes ({wider}), taller shows more notes and Add buttons ({taller}): {views:?}"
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

fn creature_filters(shell: &mut Shell, name: &str, search: &str) {
    shell.click_through(&["Filter creatures", "Habitat"]);
    let label = shell.target_starting("Planar (Elemental Plane of Water) (");
    // At minimum height the last visible row straddles the bottom of the menu.
    let (row, menu) = Query::from(&label).control();
    if row.bottom() > menu.bottom() {
        shell.scroll(
            menu.center(),
            gpui::ScrollDelta::Pixels(point(px(0.), -row.size.height)),
            gpui::Modifiers::default(),
        );
    }
    let size = shell.size();
    shell.capture(&format!(
        "{name}__habitat__{}x{}",
        f32::from(size.width),
        f32::from(size.height)
    ));
    let choice = shell.expect_unclipped(&label);
    let words = shell.read_window(|window, _| {
        crate::gui::kit::measure::width(window, crate::gui::theme::Type::Body, &label)
    });
    let needed =
        crate::gui::kit::Checkbox::MARK_SIZE + crate::gui::theme::S + words + crate::gui::theme::XS;
    assert!(
        choice.size.width >= needed
            && choice.right() <= menu.right() - crate::gui::theme::SCROLL_BAR_WIDTH,
        "{label} needs {needed:?} with its checkbox and count in {choice:?}"
    );
    shell.press("escape escape");
    shell.type_in(search, "zzzzmissing");
    reads_done(shell);
    shell.capture(&format!(
        "{name}__no-creatures__{}x{}",
        f32::from(size.width),
        f32::from(size.height)
    ));
    let heading = shell
        .text_bounds(|words| words == "No creatures match")
        .expect("only the missing creatures belong in the heading");
    let advice = shell
        .text_bounds(|words| words.starts_with("Try fewer words."))
        .expect("the search advice is in the body");
    let link = shell.expect_unclipped("Open Campaign packages");
    assert_eq!(heading.left(), advice.left());
    assert!(link.top() >= heading.bottom() + crate::gui::theme::S);
    if link.top() >= advice.bottom() {
        assert_eq!(
            link.left(),
            heading.left(),
            "the wrapped link starts at the text edge"
        );
    }
}

#[test]
fn encounter_editor_layout() {
    editor_layout("encounter-editor", Roster::Encounter);
}

/// The pane shows which of two identical rows will get the copy. Removing the row
/// leaves room for a choice and never silently puts the copy in the other row.
#[test]
fn encounter_copy_layout() {
    use crate::gui::theme::HAIRLINE_WIDTH;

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
            let pane = shell.expect_unclipped(&format!("column {}", super::editor::ADD_PANE));
            let save = shell.expect_unclipped("Save creature");
            let title = shell.expect_unclipped("Encounter name");
            assert!(
                title.size.width >= crate::gui::theme::PANEL_MIN_WIDTH,
                "{title:?}"
            );
            assert!(!shell.has_text(|text| text.starts_with("Save or discard")));
            shell.expect_unclipped("Save and start");
            let name = shell.expect_unclipped("Name");
            // Only Name has a border here. Its probe is inside that hairline.
            shell.expect_unclipped("primary:Save creature");
            assert_eq!(save.right(), name.right() + HAIRLINE_WIDTH);
            let discard = shell.expect_unclipped("Discard creature changes");
            assert!(discard.right() <= save.left() || discard.bottom() <= save.top());
            shell.expect_unclipped("id:roster-count:actor_cultist_2-more");
            assert!(shown(shell, "Copy goes here"));
            shell.click_through(&[menu, "Remove"]);
            shell.expect_unclipped("Use a new row");
            let save = shell.expect_unclipped("Save creature");
            let name = shell.expect_unclipped("Name");
            // Blocked Save and Name are both outlined. Both probes have the inset.
            shell.expect_no_target("primary:Save creature", "the copy has no destination");
            assert_eq!(save.right(), name.right());
            let size = shell.size();
            shell.capture(&format!(
                "encounter-copy__missing-row__{}x{}",
                f32::from(size.width),
                f32::from(size.height)
            ));
            if size.width == px(1200.0) {
                shell.click_through(&["Use a new row", "Save creature"]);
                let names = shell.read_app(|app| app.encounters.roster_names().unwrap());
                assert_eq!(
                    &names[names.len() - 2..],
                    ["Ember Cultist", "Ember Cultist copy"]
                );
            }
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

#[test]
fn group_editor_layout() {
    editor_layout("group-editor", Roster::Group);
}

/// Search and actions stay at the page edge. The roster always touches the search gutter.
fn expect_full_width(
    shell: &mut Shell,
    name: &str,
    notes: &str,
    search: &str,
    action: &str,
    beside: bool,
) {
    use crate::gui::theme::{
        FORM_WIDTH, HAIRLINE_WIDTH, LIST_MEASURE, M, PANEL_MIN_WIDTH, S, SCROLL_BAR_WIDTH, XXL,
    };
    let right = shell.update(|root, window, cx| {
        window.viewport_size().width - root.side_width(window, cx).unwrap_or_default() - M
    });
    let search = shell.expect_unclipped(search);
    let action = shell.expect_unclipped(action);
    let name = shell.expect_unclipped(name);
    let notes = shell.expect_unclipped(notes);
    // A field's target starts one hairline inside its frame.
    let edge = search.left() - HAIRLINE_WIDTH - M - S - SCROLL_BAR_WIDTH;
    assert!(
        (search.right() - action.right()).abs() <= px(1.0)
            && search.right() <= right + px(1.0)
            && (shell.size().width == px(3840.0) || (search.right() - right).abs() <= px(1.0)),
        "the editor fills the page to {right:?}: {action:?}, {search:?}, {name:?}, {notes:?}"
    );
    if beside {
        let roster = shell.expect_unclipped("Roster column");
        if shell.size().width == px(3840.0) {
            assert!(
                name.left() < FORM_WIDTH
                    && notes.left() < FORM_WIDTH
                    && name.top() < action.bottom()
                    && action.top() < name.bottom(),
                "the title lines up with the notes and stays beside the actions: {name:?}, {notes:?}, {action:?}"
            );
        }
        let available = edge - notes.right() - HAIRLINE_WIDTH - XXL;
        assert!(
            (roster.left() - notes.right() - HAIRLINE_WIDTH - XXL).abs() <= px(1.0)
                && (roster.right() - edge).abs() <= px(1.0)
                && (roster.size.width - available.min(LIST_MEASURE)).abs() <= px(1.0),
            "notes, then the roster directly beside search: {notes:?}, {roster:?}, {search:?}"
        );
        assert!(
            name.size.width <= FORM_WIDTH
                && (PANEL_MIN_WIDTH..=FORM_WIDTH).contains(&notes.size.width)
                && notes.top() < search.top()
                && notes.size.height > search.size.height * 6.0,
            "wide editors keep a compact title and a separate writing column: {name:?}, {notes:?}"
        );
    } else {
        assert!(
            (name.right() + HAIRLINE_WIDTH - edge).abs() <= px(1.0)
                && (notes.right() + HAIRLINE_WIDTH - edge).abs() <= px(1.0),
            "{name:?}, {notes:?}"
        );
    }
}

/// Beside Lookup at the smallest window, the roster and Add participants take turns under
/// tabs; a dragged Add participants width is kept for `ui_state`.
#[test]
fn the_narrow_editor_takes_turns_and_a_dragged_width_is_kept() {
    let mut shell = Shell::sized("column-resize", Seed::Campaign, 900.0, 640.0);
    ready(&mut shell);
    open_encounter(&mut shell, "");
    // The roster's tab (`target_starting` fails when it has none).
    shell.target_starting("Roster");
    shell.capture("column-resize__09-roster-follows-add-panel__900x640");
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
    shell.click("New creature");
    shell.type_text("Mist Cat");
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
    assert!(
        !shell.encounter_dirty(),
        "Roster saves the visible encounter"
    );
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
    shell.update(|_, _, cx| {
        crate::gui::kit::edge::set_column_width(super::editor::ADD_PANE, Some(360.0), cx);
        cx.notify();
    });
    open_encounter(&mut shell, "");
    let search = shell.bounds("Find a creature or party member").unwrap();
    assert!(
        search.size.width < px(360.0),
        "the search fits the kept width: {search:?}"
    );
    assert_eq!(
        shell.inspect(|cx| crate::gui::kit::edge::column_width(super::editor::ADD_PANE, cx)),
        Some(360.0)
    );
    shell.capture("column-resize__09-roster-follows-add-panel__1200x800");
    // Home on the splitter forgets the kept width and gives the column its own width again,
    // as in an editor that never had a dragged width.
    let kept = shell.expect_bounds("column encounter_add", "Add participants");
    shell.click_at(point(kept.left(), kept.center().y));
    shell.press("home");
    assert_eq!(
        shell.inspect(|cx| crate::gui::kit::edge::column_width(super::editor::ADD_PANE, cx)),
        None,
        "Home forgets the kept width"
    );
    let home = shell.expect_bounds("column encounter_add", "Add participants");
    let mut fresh = Shell::new("column-resize-natural", Seed::Campaign);
    ready(&mut fresh);
    open_encounter(&mut fresh, "");
    let natural = fresh
        .bounds("column encounter_add")
        .expect("Add participants");
    assert!(
        (home.size.width - natural.size.width).abs() <= px(1.0),
        "Home gives the column its own width: {home:?}, not {natural:?}"
    );
    // The roster takes the room left by a saved width. Home restores the natural width.
    let wide = size(px(1600.0), px(900.0));
    let mut shell = Shell::with_size("column-resize-wide", Seed::Campaign, wide);
    ready(&mut shell);
    shell.update(|_, _, cx| {
        crate::gui::kit::edge::set_column_width(super::editor::ADD_PANE, Some(360.0), cx);
        cx.notify();
    });
    open_encounter(&mut shell, "");
    let kept = shell.expect_bounds("column encounter_add", "Add participants");
    assert!((kept.size.width - px(360.0)).abs() <= px(1.0), "{kept:?}");
    let check_editor = |shell: &mut Shell, beside| {
        expect_full_width(
            shell,
            "Encounter name",
            "Read-aloud and notes",
            "Find a creature or party member",
            "id:encounter-start",
            beside,
        );
    };
    check_editor(&mut shell, true);
    shell.capture("column-resize__09-roster-follows-add-panel__1600x900");
    // Moving notes under the roster keeps the field, including its focus and Undo history.
    let notes = |shell: &mut Shell| {
        shell.update(|root, _, _| {
            root.app
                .encounters
                .roster_view(&root.ctx, &root.app.party, true)
                .unwrap()
                .notes
                .snapshot
                .words
        })
    };
    let before = notes(&mut shell);
    shell.click("Read-aloud and notes");
    shell.press("ctrl-end");
    shell.type_text("!");
    let resize = |shell: &mut Shell, width| {
        shell.update(|_, _, cx| {
            crate::gui::kit::edge::set_column_width(super::editor::ADD_PANE, Some(width), cx);
            cx.notify();
        });
    };
    resize(&mut shell, 640.0);
    assert_eq!(notes(&mut shell).as_ref(), format!("{before}!"));
    shell.press("ctrl-z");
    assert_eq!(notes(&mut shell), before);
    resize(&mut shell, 360.0);
    shell.press("ctrl-k");
    shell.settle();
    let beside = shell.expect_unclipped("column encounter_add");
    assert!(
        beside.right() < kept.right() && beside.size.width == kept.size.width,
        "Lookup moves the saved column without resizing it: {kept:?}, {beside:?}"
    );
    check_editor(&mut shell, false);
    shell.capture("column-resize__09a-roster-beside-lookup__1600x900");
    shell.expect_index();
    shell.type_text("Guard");
    shell.capture("column-resize__09b-lookup-result__1600x900");
    let roster = shell.expect_unclipped("Read-aloud and notes");
    let lookup = shell.expect_unclipped(crate::lookup::SEARCH_NAME);
    assert!(
        roster.size.width >= crate::gui::theme::READER_MEASURE
            && roster.size.width > lookup.size.width,
        "Lookup leaves the roster room to read: {roster:?}, {lookup:?}"
    );
    shell.press("ctrl-k");
    shell.settle();
    check_editor(&mut shell, true);
    shell.click_at(point(kept.left(), kept.center().y));
    shell.press("home");
    assert_eq!(
        shell.inspect(|cx| crate::gui::kit::edge::column_width(super::editor::ADD_PANE, cx)),
        None,
        "Home forgets the kept width"
    );
    shell.expect_bounds(
        "Resize creature search column (focused)",
        "the splitter keeps the keyboard",
    );
    let home = shell.expect_bounds("column encounter_add", "Add participants");
    let mut fresh = Shell::with_size("column-resize-wide-natural", Seed::Campaign, wide);
    ready(&mut fresh);
    open_encounter(&mut fresh, "");
    let natural = fresh
        .bounds("column encounter_add")
        .expect("Add participants");
    assert!(
        (home.size.width - natural.size.width).abs() <= px(1.0),
        "at 1600 px one Home gives the column its own width: {home:?}, not {natural:?}"
    );
}

/// Read the campaign again (the list's Reload from disk) and wait for the read.
fn reload(shell: &mut Shell) {
    shell.click("Reload from disk");
    ready(shell);
}

#[test]
fn unfinished_roster_numbers_wait_for_correction() {
    let mut shell = Shell::new("roster-numbers", Seed::Campaign);
    ready(&mut shell);
    open_encounter(&mut shell, "Shrine of Cinders");
    let path = shell
        .campaign()
        .path
        .join("Encounters/Shrine of Cinders.md");
    let text = || std::fs::read_to_string(&path).unwrap();
    let original = text();
    let count = "id:roster-count:actor_cultist_2-well";
    let hp = "id:roster-number:hp:actor_cultist_2-well";
    let temp = "id:roster-number:temporary_hp:actor_cultist_2-well";
    let edit = "id:roster-edit:actor_cultist_2";
    let before = roster_difficulty(&mut shell);
    shell.replace_in(count, "10");
    assert_ne!(roster_difficulty(&mut shell), before, "typing updates XP");
    shell.type_then_press_unsettled("1", "ctrl-s");
    assert!(text() == original, "roster saved a prefix");
    shell.capture("roster-numbers__00-count__1200x800");
    shell.click("id:encounter-start");
    assert!(
        !shell.read_app(|app| app.encounters.has_run()),
        "started with a rejected count"
    );
    shell.replace_in(count, "10");
    shell.click_through(&[edit, "id:roster-value:hp:actor_cultist_2"]);
    shell.replace_in(hp, "7-");
    shell.click("Done with changes");
    shell.click("Save encounter");
    assert!(text() == original, "saved unfinished starting HP");
    shell = shell.reopen("roster-numbers");
    ready(&mut shell);
    shell.click(edit);
    shell.click(hp);
    shell.capture("roster-numbers__01-starting-hp__1200x800");
    shell.press("ctrl-a ctrl-c");
    assert_eq!(
        shell.clipboard_text().as_deref(),
        Some("7-"),
        "reopen keeps starting HP"
    );
    shell.type_text("7");
    shell.click("id:roster-value:temporary_hp:actor_cultist_2");
    shell.replace_in(temp, "3-");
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
            .filter(|p| p.row_key() == "actor_cultist_2")
            .map(|p| {
                (
                    p.hp(),
                    p.initial.get("temporary_hp").and_then(|v| v.as_i64()),
                )
            })
            .collect::<Vec<_>>()
    });
    assert_eq!(
        rivals,
        vec![(Some(7), Some(0)); 10],
        "a fresh fight reads the corrected roster"
    );
}

/// The open roster's difficulty, as its heading says it.
fn roster_difficulty(shell: &mut Shell) -> String {
    shell.update(|root, _, _| {
        let ctx = root.ctx.clone();
        root.app
            .encounters
            .roster_view(&ctx, &root.app.party, true)
            .map(|roster| {
                roster
                    .difficulty
                    .iter()
                    .map(|(words, _)| words.clone())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default()
    })
}

/// The editor's roster heading says its difficulty, and whose XP is not known
/// (`encounter-difficulty`, with its scenario's creatures and encounters written the same way).
#[test]
fn the_editor_says_the_rosters_difficulty() {
    let mut shell = Shell::new("encounter-difficulty", Seed::Campaign);
    ready(&mut shell);
    let root = shell.campaign().path;
    let creature = |name: &str, cr: Option<&str>| {
        let id = crate::hermetic::new_uuid();
        let relative = format!("Creatures/{name}.md");
        let challenge = cr.map_or_else(String::new, |cr| format!(", cr_text: '{cr}'"));
        let text = splat_content::content::formats::fixture(
            &relative,
            &format!(
                "splat_id: {id}\nsplat_kind: creature\nsplat_name: {name}\nsplat_creature: {{size: large, type: fiend{challenge}}}\nsplat_stats:\n  max_hp: {{value: 120}}\n  armor_class: {{value: 16}}\n  initiative: {{value: 2}}\n"
            ),
            &format!("\n# {name}\n"),
        )
        .unwrap();
        let path = root.join(&relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
        id
    };
    let shrine = std::fs::read_to_string(root.join("Encounters/Shrine of Cinders.md")).unwrap();
    let shrine = splat_content::content::Entry::parse("Encounters/Shrine.md", &shrine).unwrap();
    let setup = shrine.fields["splat_encounter"].clone();
    let cultist: uuid::Uuid = setup["roster"]
        .as_sequence()
        .unwrap()
        .iter()
        .find(|slot| slot["side"] == "enemies")
        .and_then(|slot| slot["creature"]["id"].as_str())
        .unwrap()
        .parse()
        .unwrap();
    let encounter = |name: &str, party: bool, foes: &[uuid::Uuid]| {
        let mut setup = setup.clone();
        let roster = setup["roster"].as_sequence_mut().unwrap();
        roster.retain(|slot| party && slot["side"] == "party");
        for (at, foe) in foes.iter().enumerate() {
            let slot = format!(
                "{{key: actor_foe_{at}, creature: {{id: {foe}}}, side: enemies, controller: {{kind: manual, role: gm}}}}"
            );
            roster.push(serde_yaml_ng::from_str(&slot).unwrap());
        }
        let mut fields = serde_yaml_ng::Mapping::new();
        for (key, value) in [
            (
                "splat_id",
                serde_yaml_ng::Value::from(crate::hermetic::new_uuid().to_string()),
            ),
            ("splat_kind", "encounter".into()),
            ("splat_name", name.into()),
            ("splat_encounter", setup),
        ] {
            fields.insert(key.into(), value);
        }
        let relative = format!("Encounters/{name}.md");
        let text = splat_content::content::formats::fixture(
            &relative,
            &serde_yaml_ng::to_string(&fields).unwrap(),
            "\nWritten for the difficulty scenario.\n",
        )
        .unwrap();
        std::fs::write(root.join(relative), text).unwrap();
    };
    let tyrant = creature("Cinder Tyrant", Some("10"));
    let nameless = creature("Nameless Thing", None);
    encounter("Mill Road", true, &[tyrant, cultist, cultist]);
    // The scenario's Above High case: two tyrants and no party.
    encounter("Court of Cinders", false, &[tyrant, tyrant]);
    encounter("Nameless Visitor", true, &[nameless]);
    reload(&mut shell);
    for name in [
        "Court of Cinders",
        "Mill Road",
        "Nameless Visitor",
        "Shrine of Cinders",
    ] {
        shell.target_starting(&format!("id:edit:Encounters/{name}"));
    }
    shell.capture("encounter-difficulty__01-ready-to-run__1200x800");
    open_encounter(&mut shell, "Mill Road");
    let words = roster_difficulty(&mut shell);
    assert!(words.contains("High"), "the roster says High: {words}");
    shell.capture("encounter-difficulty__03-editor-high__1200x800");
    // One more Ember Cultist takes the fight past High: the line follows the draft at once.
    shell.type_in("Find a creature or party member", "ember cultist");
    shell.click("Add Ember Cultist");
    let words = roster_difficulty(&mut shell);
    assert!(
        words.contains("Above High"),
        "the draft is Above High: {words}"
    );
    shell.click_through(&["Discard", "id:encounter-back"]);
    open_encounter(&mut shell, "Court of Cinders");
    let words = roster_difficulty(&mut shell);
    assert!(words.contains("Above High"), "Court of Cinders: {words}");
    shell.click("id:encounter-back");
    open_encounter(&mut shell, "Nameless Visitor");
    let words = roster_difficulty(&mut shell);
    assert!(
        words == "XP 0 · 1 creature has unknown XP"
            && shell.has_target("Set the CR of Nameless Thing"),
        "the total counts the unknown, and its own row offers repair: {words}"
    );
    shell.capture("encounter-difficulty__05-editor-unknown__1200x800");
}

/// Make the same encounter from the NPC search for both authoring and combat.
pub(crate) fn add_rook_to_new_encounter(shell: &mut Shell, name: &str, capture: bool) -> String {
    ready(shell);
    let campaign = shell.campaign();
    let catalogue = crate::content_workspace::Catalogue::load(&[], Some(&campaign)).unwrap();
    let guard = catalogue
        .entries
        .values()
        .find(|entry| entry.entry.kind == "creature" && entry.entry.name == "Guard")
        .unwrap()
        .entry
        .id;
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
    if capture {
        shell.capture("npc-in-encounter__01-npc-result__1200x800");
    }
    shell.click("Add Rook Ambry");
    let names = shell
        .read_app(|app| app.encounters.roster_names())
        .expect("the encounter editor");
    assert_eq!(
        names
            .iter()
            .filter(|name| name.as_str() == "Rook Ambry")
            .count(),
        1,
        "{names:?}"
    );
    shell.expect_no_target("Add Rook Ambry", "the NPC is already in the roster");
    if capture {
        shell.capture("npc-in-encounter__02-npc-in-roster__1200x800");
    }
    text
}

/// An NPC in the roster keeps its own name. A duplicate NPC note can be separated and undone.
#[test]
fn an_npc_is_found_and_added_by_its_name() {
    let mut shell = Shell::new("npc-in-encounter", Seed::Campaign);
    let text = add_rook_to_new_encounter(&mut shell, "Rook's ambush", true);
    let campaign = shell.campaign();
    // An entry dragged from Lookup onto the roster is added by its Add: the Guard once more. An
    // entry that is no creature does not land; nor does the NPC, in the roster now, as its Add
    // row says In roster.
    shell.press("ctrl-k");
    shell.expect_index();
    // Lookup reads the campaign again, with the NPC's note written above.
    shell.reload_index(None);
    // The row of the first match of `query` whose entry `wanted` names (by its name and kind).
    let result = |shell: &mut Shell, query: &str, wanted: &dyn Fn(&str, &str) -> bool| {
        let mut found = None;
        for _ in 0..200 {
            shell.update_and_notify(|root| root.app.lookup.set_query(query));
            found = shell.read(|root| {
                let lookup = &root.app.lookup;
                let index = lookup.index()?;
                (0..lookup.result_count()).find(|&at| {
                    lookup.result_row(at).is_some_and(|row| match row.to {
                        Some(crate::lookup::card::Destination::Object { id, .. }) => {
                            index.items.iter().any(|item| {
                                item.entry.id == id && wanted(&row.title, &item.entry.kind)
                            })
                        }
                        _ => false,
                    })
                })
            });
            // Found, and drawn.
            if let Some(row) = found.and_then(|at| shell.bounds(&format!("id:lookup-result-{at}")))
            {
                return row.center();
            }
            shell.wait(std::time::Duration::from_millis(50));
        }
        panic!("{query}: no wanted row among Lookup's results: {found:?}")
    };
    // Drop on the roster itself. Its notes also accept drops, as links.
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
            .read(|root| root.app.encounters.roster_names().unwrap_or_default())
            .iter()
            .filter(|name| *name == "Guard")
            .count()
    };
    let before = guards(&mut shell);
    result(&mut shell, "Guard", &|title, _| title == "Guard");
    shell.click(crate::lookup::SEARCH_NAME);
    shell.press("shift-f10");
    shell.expect_unclipped("Add to roster");
    shell.press("down enter");
    assert_eq!(
        guards(&mut shell),
        before + 1,
        "the keyboard adds the active row"
    );
    shell.click("Undo add Guard");
    assert_eq!(guards(&mut shell), before);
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
    shell.click_through(&["1 older result", "Undo add Rook Ambry"]);
    assert!(!shown(&mut shell, "Already in the roster."));
    assert_eq!(
        guards(&mut shell),
        before + 1,
        "Undo of the NPC keeps the Guard"
    );
    assert!(!shell.read_app(|app| {
        app.encounters
            .roster_names()
            .unwrap()
            .contains(&"Rook Ambry".to_owned())
    }));
    shell.click("Undo add Guard");
    assert_eq!(guards(&mut shell), before);
    let count_before = roster_len(&mut shell);
    shell.press("ctrl-k");
    shell.replace_in(crate::lookup::SEARCH_NAME, "Rook Ambry");
    assert_eq!(shell.read_app(|app| app.lookup.match_count()), 1);
    shell.click("Show the results");
    let from = shell
        .expect_bounds("id:lookup-result-0", "the sole result can drag")
        .center();
    let to = roster(&mut shell);
    shell.drag(from, to);
    assert_eq!(roster_len(&mut shell), count_before + 1);
    let from = result(&mut shell, "Guard", &|title, _| title == "Guard");
    let to = roster(&mut shell);
    shell.drag(from, to);
    assert_eq!(
        guards(&mut shell),
        before + 1,
        "the Guard dragged from Lookup is in the roster"
    );
    let count = roster_len(&mut shell);
    let from = result(&mut shell, "fire", &|_, kind| {
        kind != "creature" && kind != "world"
    });
    let to = roster(&mut shell);
    shell.drag(from, to);
    assert_eq!(
        roster_len(&mut shell),
        count,
        "an entry that is no creature does not land on the roster"
    );
    assert!(shown(&mut shell, "Only creatures can join the roster."));
    shell.capture("npc-in-encounter__03-refused-drop__1200x800");
    let rook = shell.read_app(|app| {
        let index = app.lookup.index().expect("the index");
        let at = index
            .items
            .iter()
            .position(|item| item.entry.name == "Rook Ambry")
            .expect("the NPC in the index");
        index.entry_file(at).expect("its file")
    });
    assert_eq!(
        shell.read_app(|app| app.encounters.drop_adds(Roster::Encounter, &rook,)),
        None,
        "the NPC in the roster does not land again"
    );
    shell.click("Close Lookup");

    // FF8: a copy of the note claims the same identity. The search says so with each file's
    // repair; `Make Rook copy.md a separate note` gives the copy its own identity, and the
    // editor's footer keeps the result with its Undo, which writes the copy back.
    let copy = campaign.path.join("NPCs/Rook copy.md");
    std::fs::write(&copy, &text).unwrap();
    shell.click_through(&["Save encounter", "id:encounter-back"]);
    reload(&mut shell);
    reads_done(&mut shell);
    shell.click_through(&["New encounter", "Find a creature or party member"]);
    shell.type_text("Rook");
    reads_done(&mut shell);
    shell.click_starting("Make Rook copy.md a separate note");
    let separated = std::fs::read_to_string(&copy).unwrap();
    assert_ne!(separated, text, "the copy has an identity of its own");
    let footer = |shell: &mut Shell| {
        shell.update_app(|app| {
            let path = app.campaigns.active_campaign().unwrap().path;
            app.encounters
                .editor_footer(&crate::design::outcome::PaneFrame::new(), &path)
                .into_iter()
                .map(|line| line.words)
                .collect::<Vec<_>>()
        })
    };
    assert!(
        footer(&mut shell)
            .iter()
            .any(|words| words == "Rook copy.md is now a separate note."),
        "{:?}",
        footer(&mut shell)
    );
    shell.click_starting("Undo separate Rook copy.md");
    assert_eq!(
        std::fs::read_to_string(&copy).unwrap(),
        text,
        "Undo writes the copy back"
    );
    reads_done(&mut shell);
    shell.click_starting("Make Rook copy.md a separate note");
    std::fs::write(&copy, text).unwrap();
    shell.update_app(|app| app.check_files());
    shell.settle();
    reads_done(&mut shell);
    assert!(
        !footer(&mut shell)
            .iter()
            .any(|words| words == "Rook copy.md is now a separate note."),
        "Reload ends a changed Rook separation"
    );
}

/// No creature matches as typed, but a package the campaign does not use has one: the search
/// says so with `Choose for this campaign`, which asks to use that package's entry (`use_package_entry`).
#[test]
fn use_it_offers_a_creature_from_an_unused_package() {
    // The fixture's unchosen Ash Wraith shares its words with the SRD's Wraith, which the
    // search finds as typed, so it offers nothing to use. A creature of the same
    // package that the campaign did not choose, with a name of its own, is offered.
    crate::hermetic::closed::repeatable_uuids(1);
    let home = tempfile::tempdir().expect("a test folder");
    let root = home.path().join("use-it");
    let world = crate::fixtures::World::build(
        &root,
        &crate::gui::harness::character_cache(),
        "use-it",
        Seed::Campaign,
    )
    .unwrap();
    let relative = "Creatures/Gloam Stalker.md";
    let text = splat_content::content::formats::fixture(
        relative,
        &format!(
            "splat_id: {}\nsplat_kind: creature\nsplat_name: Gloam Stalker\nsplat_creature: {{size: large, type: fiend, cr_text: '2'}}\nsplat_stats:\n  max_hp: {{value: 40}}\n  armor_class: {{value: 13}}\n  initiative: {{value: 2}}\n",
            uuid::Uuid::from_u128(0x9100_0000_0000_0000_0000_0000_0000_0001)
        ),
        "\n# Gloam Stalker\n",
    )
    .unwrap();
    std::fs::write(root.join("modules/ashen-marches").join(relative), text).unwrap();
    let mut shell = Shell::over(world.app(), home, size(px(1200.0), px(800.0)));
    ready(&mut shell);
    shell.click_through(&["New encounter", "Find a creature or party member"]);
    shell.type_text("gloam");
    // Lookup's index, which the search reads, is built in the background.
    reads_done(&mut shell);
    let unused = shell.update(|root, _, _| {
        let ctx = root.ctx.clone();
        root.app
            .encounters
            .unused_creatures(&ctx)
            .into_iter()
            .map(|unused| unused.words)
            .collect::<Vec<_>>()
    });
    assert!(
        unused
            .iter()
            .any(|words| words.starts_with("Gloam Stalker is in ")),
        "the search names the unused package's creature: {unused:?}"
    );
    // The page says one thing: the offer, with no empty state that nothing matched.
    shell.expect_no_target(
        "No creatures match",
        "The package choice and the empty state both show",
    );
    shell.capture("encounter-build__17-use-it__1200x800");
    let manifest = shell.campaign().path.join("Campaign.md");
    let before = std::fs::read(&manifest).unwrap();
    shell.update(|root, _, cx| {
        let missing = uuid::Uuid::nil();
        root.ctx
            .set(crate::requests::USE_PACKAGE_ENTRY, (missing, missing));
        cx.notify();
    });
    shell.settle();
    assert!(
        shell.shows_text("Package is no longer registered."),
        "a refusal stays in the builder"
    );
    shell.click("Choose for this campaign: Gloam Stalker");
    // The campaign now uses the entry, and the search reads its creatures again.
    reads_done(&mut shell);
    assert!(
        shell.read_app(|app| app.encounters.searchable_creature("Gloam Stalker")),
        "Choose puts the creature in the campaign's search"
    );
    shell.click("Encounter name");
    shell.press("ctrl-a");
    shell.type_text("Still preparing");
    shell.click("Undo package choice");
    reads_done(&mut shell);
    assert_eq!(
        std::fs::read(&manifest).unwrap(),
        before,
        "Undo restores the campaign choices byte for byte"
    );
    assert_eq!(
        shell.read_app(|app| app.encounters.draft_name()).as_deref(),
        Some("Still preparing")
    );
}

#[test]
fn list_formats_group() {
    use crate::gui::harness::{list_capture, list_formats};
    use std::fs;
    list_formats("list-group", |shell, size| {
        let path = shell
            .campaign()
            .path
            .join("Encounter Groups/Bridge guards.md");
        let before = fs::read_to_string(&path).unwrap();
        ready(shell);
        shell.click_starting("Groups ");
        shell.scroll_into_view("id:edit-group:Encounter Groups/Bridge guards.md");
        list_capture(shell, size, "06-flagged-group");
        crate::gui::pages::sessions::tests::new_session_on_page(shell, "The crossing");
        shell.click_through(&["Plan", "id:plan-add-group-button"]);
        shell.click("Bridge guards");
        assert!(shell.has_text(|s| s.contains("HP lots")));
        list_capture(shell, size, "07-group-in-plan");
        crate::gui::pages::run::test_open::open_saved(shell, crate::fixtures::RUN);
        shell.click("Add to fight");
        shell.type_in("Find a group", "Bridge guards");
        assert!(shell.has_text(|s| s.contains("HP lots")));
        list_capture(shell, size, "08-group-in-arrivals");
        if size == "1200x800" {
            shell.click("New group “Bridge guards”");
            shell.type_in("Find a creature", "Wolf");
            shell.click_through(&["Add Wolf", "Save group", "id:run-strip-back"]);
            assert!(
                path.with_file_name("Bridge guards 2.md").is_file(),
                "the new shared group saves under a free name"
            );
        } else {
            shell.press("escape");
        }
        shell.click("View encounters");
        ready(shell);
        open_group(shell, "Bridge guards.md");
        assert!(shell.has_text(|s| s.contains("HP lots")));
        assert!(
            shell.has_text(|s| s.contains("Scout (as Goblin Warrior)") && s.contains("HP lots")),
            "the warning identifies the unread member"
        );
        for action in ["Edit in Obsidian", "Show file"] {
            shell.expect_bounds(
                &format!("{action}: Encounter Groups/Bridge guards.md"),
                "the member warning links to its group file",
            );
        }
        compact_adds(shell);
        list_capture(shell, size, "09-flagged-cell");
        // An unread row is an error. Repair the cell on disk, as the DM
        // can in a text editor, then open that member's changes in Splat.
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        shell.click("Back to encounters");
        let corrected = before.replace("HP lots", "HP +2");
        fs::write(&path, &corrected).unwrap();
        reload(shell);
        open_group(shell, "Bridge guards.md");
        shell.click("More actions for Scout");
        assert!(shell.shows_text("Alt+Up") && shell.shows_text("Alt+Down"));
        list_capture(shell, size, "10-member-menu");
        shell.press("escape");
        shell.click("id:member-change-0");
        assert!(shell.has_target("Maximum HP: how it changes"));
        list_capture(shell, size, "11-repair-cell");
        assert_eq!(fs::read_to_string(&path).unwrap(), corrected);
        shell.replace_in("Maximum HP: amount", "5");
        shell.press("enter");
        shell.click_through(&["Done with changes", "Save group"]);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            before.replace("HP lots", "HP +5")
        );
        list_capture(shell, size, "12-repaired-cell");
    });
}

#[test]
fn list_formats_roster() {
    use crate::gui::harness::{list_capture, list_formats};
    use std::fs;
    list_formats("list-roster", |shell, size| {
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
        assert!(shell.has_text(|s| s.contains("HP lots")));
        list_capture(shell, size, "13-flagged-roster");
        assert_eq!(fs::read_to_string(&path).unwrap(), bad);
        shell.click("Back to encounters");
        fs::write(&path, &text).unwrap();
        crate::gui::pages::run::test_open::start(shell, file);
        fs::write(&path, &bad).unwrap();
        shell.update_app(|app| {
            app.encounters
                .run_mut()
                .unwrap()
                .guard_campaign(&campaign.path)
        });
        shell.settle();
        assert!(shell.has_text(|s| s.contains("HP lots")));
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
        list_capture(shell, size, "14-unread-roster-in-setup");
        assert_eq!(fs::read_to_string(&path).unwrap(), bad);
    });
}
