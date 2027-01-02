#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use crate::Page;
use crate::fixtures::Seed;
use crate::gui::harness::{Query, Shell};
use crate::gui::kit::npc_card::UNDO_REROLL;
use crate::gui::pages::run::tests_open::open_saved;
use crate::gui::theme::{ICON_SLOT, MIN_TARGET, S, SCROLL_BAR_WIDTH};
use crate::history::Step;
use crate::lookup::panel_view::{ResultRow, Showing};
use crate::lookup::{EntryFile, Lookup, SEARCH_NAME};
use splat_campaign::file_batch::outside;

fn rows(lookup: &Lookup) -> Vec<ResultRow> {
    let rows = 0..lookup.result_count();
    rows.map(|row| lookup.result_row(row).unwrap()).collect()
}

fn expect_document(shell: &mut Shell, name: &str) {
    shell.settle();
    let tree = shell.accessibility_tree();
    let id = tree["gpui_focus"].as_str().expect("GPUI reader focus");
    let focus = &tree["nodes"][id]["aria"];
    assert_eq!(focus["role"], "Document", "{name}");
    assert_eq!(focus["label"], name);
}

/// The file of the open entry.
fn open_file(shell: &mut Shell) -> Option<EntryFile> {
    shell.read_app(|app| match app.lookup.showing() {
        Showing::Entry(at) => app.lookup.index()?.entry_file(at),
        _ => None,
    })
}

/// Two files of one creature of the campaign, as a sync conflict leaves them, with other HP.
fn conflict_wolf(shell: &mut Shell) -> (uuid::Uuid, std::path::PathBuf) {
    let package = crate::gui::pages::library::tests::package_folder(shell);
    let text = std::fs::read_to_string(package.join("Creatures/Cinder Wolf.md")).unwrap();
    let own = splat::content::Entry::parse("Wolf.md", &text).unwrap().id;
    let id = uuid::Uuid::from_u128(0xA5);
    let text = text.replace(&own.to_string(), &id.to_string());
    let text = text.replace("Cinder Wolf", "Ash Wolf");
    let lines = text.split_inclusive('\n');
    let text: String = lines
        .filter(|line| !line.starts_with("splat_key:"))
        .collect();
    let other = text.replace("22 (4d8 + 4)", "90 (12d8 + 36)");
    assert_ne!(other, text);
    let folder = shell.campaign().path;
    let first = folder.join("Ash Wolf.md");
    std::fs::write(&first, text).unwrap();
    std::fs::write(folder.join("Ash Wolf (conflict).md"), other).unwrap();
    shell.reload_index(None);
    let files = shell.read_app(|app| app.lookup.index().unwrap().files_with_id(id).len());
    assert_eq!(files, 2);
    (id, first)
}

fn undo_create(name: &str) -> String {
    format!("Undo create {name}")
}

fn held(shell: &mut Shell) -> splat_content_ui::npc_generator::Generated {
    let held = shell.read(|root| root.app.lookup.generated().cloned());
    held.expect("the held NPC")
}

pub(crate) fn choose_other_campaign(shell: &mut Shell) {
    let other = shell.read_app(|app| {
        let home = app.campaigns.active_campaign().unwrap().id;
        let mut all = app.campaigns.all().iter().map(|campaign| campaign.id);
        all.find(|id| *id != home).expect("a second campaign")
    });
    shell.update_and_notify(|root| root.app.campaigns.choose(Some(other)));
    shell.expect_index();
}

#[test]
fn a_search_wakes_an_idle_window_once() {
    use crate::lookup::{Written, WrittenIn};

    let mut shell = Shell::new("lookup-wake", Seed::Campaign);
    shell.press("ctrl-k");
    shell.expect_index();
    let notes = (0..5_000).map(|at| Written {
        title: format!("Wheel {at}"),
        detail: "Session".into(),
        text: "".into(),
        place: WrittenIn::Session(uuid::Uuid::from_u128(at + 1)),
    });
    shell.update_and_notify(|root| root.app.lookup.set_written(notes.collect()));
    let first = shell.type_before_answer("Wheel");
    let last = shell.type_before_answer(" 4017");
    assert_eq!(first(&mut shell), (false, 0), "the old search was dropped");
    assert!(shell.read_app(|app| app.lookup.search_pending()));
    assert_eq!(last(&mut shell), (true, 1), "one draw with the answer");
    shell.read_app(|app| {
        assert!(!app.lookup.search_pending());
        assert_eq!(app.lookup.result_row(0).unwrap().title, "Wheel 4017");
    });
}

#[test]
fn a_search_by_keys_and_the_way_back() {
    let mut shell = Shell::new("run-lookup", Seed::Campaign);
    let page = shell.page();
    shell.show_page(Page::Timeline);
    shell.show_page(page);
    shell.press("ctrl-k");
    shell.expect_index();
    let mouse = |shell: &mut Shell, on: &str, way| {
        let point = shell.expect_unclipped(on).center();
        let button = gpui::MouseButton::Navigate(way);
        shell.button_at(point, button, gpui::Modifiers::default());
    };
    use gpui::NavigationDirection::{Back, Forward};
    mouse(&mut shell, SEARCH_NAME, Back);
    assert_eq!(shell.page(), page, "Back stops in an empty Lookup");
    mouse(&mut shell, "id:nav-settings", Back);
    assert_eq!(
        shell.page(),
        Page::Timeline,
        "outside Lookup it steps the window"
    );
    shell.click("id:nav-forward");
    shell.click(SEARCH_NAME);
    shell.type_text("fire");
    let count = shell.read_app(|app| app.lookup.match_count());
    let first = shell.lookup_entry_name();
    assert!(first.is_some() && shell.read_app(|app| app.lookup.results_shown()));
    shell.expect_no_target("id:lookup-new-0", "creation stays folded beside a match");
    let kinds = shell
        .read_app(|app| app.lookup.kinds().to_vec())
        .into_iter();
    let kinds: Vec<_> = kinds
        .map(|(kind, count)| format!("{} {count}", kind.label()))
        .collect();
    let mut fit = Vec::new();
    for (width, height, size) in [
        (960., 640., "960x640"),
        (1200., 800., "1200x800"),
        (1920., 1080., "1920x1080"),
    ] {
        shell.resize(width, height);
        // The kinds have one line, so the entry keeps more than half of the height. The kinds with no
        // room are in a menu: all of them beside `New note` in a small window.
        let all = shell.expect_unclipped("id:lookup-show-all");
        let menu = shell.expect_unclipped("Other kinds");
        let (line, rest): (Vec<_>, Vec<_>) = kinds.iter().partition(|kind| shell.has_target(kind));
        assert!(
            (width < 1_920. || !line.is_empty()) && !rest.is_empty(),
            "{size}: {line:?} {rest:?}"
        );
        fit.push(line.len());
        for kind in line {
            let kind = shell.expect_unclipped(kind);
            assert_eq!(kind.center().y, all.center().y, "{size}");
            assert!(
                all.right() <= kind.left() && kind.right() <= menu.left(),
                "{size}"
            );
        }
        assert_eq!(menu.center().y, all.center().y, "{size}");
        assert!(menu.right() <= gpui::px(width - 12.), "{size}: {menu:?}");
        assert!(all.bottom() < gpui::px(height / 2.), "{size}: {all:?}");
        shell.capture(&format!("run-lookup__00b-best-match-and-results__{size}"));
        shell.click("Other kinds");
        for kind in rest {
            let kind = shell.expect_unclipped(kind);
            let clear = gpui::point(gpui::px(width - 8.), gpui::px(height - 8.));
            assert!(
                kind.right() <= clear.x && kind.bottom() <= clear.y,
                "{size}: {kind:?}"
            );
        }
        shell.capture(&format!("run-lookup__00c-other-kinds__{size}"));
        shell.press("escape");
    }
    assert!(fit[2] > fit[0], "a wide window shows more kinds: {fit:?}");
    shell.resize(1200., 800.);
    shell.click(SEARCH_NAME);
    // The wheel reads the entry. It does not fold the results over it.
    let entry = |shell: &mut Shell| {
        shell.update(|root, _, _| {
            let id = root.app.lookup.current_id().expect("the open entry");
            root.pages.lookup.jump.scroll(id).bounds()
        })
    };
    let place = entry(&mut shell).center();
    let down = gpui::ScrollDelta::Lines(gpui::point(0.0, -1.0));
    let saved = |shell: &mut Shell| shell.read_app(|app| app.lookup.recent_to_keep());
    assert!(
        saved(&mut shell).is_empty(),
        "typing only previews the match"
    );
    let read = open_file(&mut shell).unwrap();
    shell.scroll(place, down, gpui::Modifiers::default());
    assert!(shell.read_app(|app| app.lookup.results_shown()));
    assert_eq!(
        saved(&mut shell).get(&shell.campaign().id),
        Some(&vec![crate::lookup::panel_view::Kept::Entry(
            read.id, read.path
        )]),
        "scrolling the preview counts as reading it"
    );
    shell.press("down");
    assert_ne!(
        shell.lookup_entry_name(),
        first,
        "Down opens the next match"
    );
    shell.press("down down down down");
    let (chosen, shown) =
        shell.read_app(|app| (app.lookup.here.highlight.unwrap(), rows(&app.lookup).len()));
    assert_eq!(
        (chosen, shown),
        (5, count),
        "Down goes on past the first rows"
    );
    let link = |shell: &mut Shell, row| {
        shell.read_app(|app| {
            let file = app.lookup.result_row(row).unwrap().file.unwrap();
            let index = app.lookup.index().unwrap();
            index.link_to(index.at_entry_file(&file).unwrap())
        })
    };
    shell.press("shift-f10");
    shell.expect_unclipped(Query::menu("Open in Library"));
    shell.click(Query::menu("Copy link"));
    let copied = link(&mut shell, chosen);
    shell.expect_clipboard(&copied, "the row's menu copies its link");
    // With no selected words, Ctrl+C in the search copies the link of the chosen row.
    shell.click(SEARCH_NAME);
    shell.press("end up ctrl-c");
    let copied = link(&mut shell, chosen - 1);
    shell.expect_clipboard(&copied, "Ctrl+C copies the row");
    shell.click("id:lookup-result-0");
    assert_eq!(shell.lookup_entry_name(), first);
    assert!(!shell.read_app(|app| app.lookup.results_shown()));
    shell.press("alt-left");
    assert_eq!(shell.page(), page, "Back belongs to the reader");
    shell.press("alt-right");
    assert_eq!(shell.lookup_entry_name(), first);
    // Find takes the place of the search, and Escape gives it back.
    let before = entry(&mut shell);
    shell.press("ctrl-f");
    shell.expect_unclipped("Find");
    assert_eq!(entry(&mut shell), before);
    shell.press("escape");
    assert_eq!(shell.lookup_query(), "fire");
    // From the open entry Ctrl+K is the next search. It never closes the panel.
    shell.press("ctrl-k");
    shell.type_text("goblin");
    assert_eq!(
        shell.lookup_query(),
        "goblin",
        "the old words were selected"
    );
    let goblin = shell.lookup_entry_name();
    shell.type_text("zzqx");
    assert!(shell.read_app(|app| app.lookup.showing() == Showing::Nothing));
    shell.press("backspace backspace backspace backspace");
    assert_eq!(shell.lookup_entry_name(), goblin, "the match opens again");
    shell.click("Clear");
    shell.expect_no_target("Clear", "an empty search has nothing to clear");
    assert_eq!(shell.lookup_entry_name(), goblin, "Clear keeps the entry");
    shell.type_text("zzqx");
    shell.click("Clear");
    let recent = shell.read_app(|app| app.lookup.recent());
    assert_eq!(Some(&recent[0].1), goblin.as_ref());
    shell.capture("run-lookup__01-recent-entries__1200x800");
    shell.click("id:lookup-recent-0");
    assert_eq!(shell.lookup_entry_name(), goblin);
    mouse(&mut shell, "id:lookup-back", Back);
    assert_eq!(shell.page(), page, "mouse Back belongs to Lookup");
    assert_eq!(shell.lookup_entry_name().as_ref(), Some(&recent[1].1));
    mouse(&mut shell, "id:lookup-forward", Forward);
    assert_eq!(shell.lookup_entry_name(), goblin);
    shell.press("ctrl-k");
    shell.type_text("Archmage");
    shell.press("enter");
    let reader = entry(&mut shell);
    for _ in 0..30 {
        if shell
            .bounds("Prestidigitation")
            .is_some_and(|b| b.top() >= reader.top() && b.bottom() <= reader.bottom())
        {
            break;
        }
        shell.scroll(
            reader.center(),
            gpui::ScrollDelta::Lines(gpui::point(0., -8.)),
            Default::default(),
        );
    }
    let spell = shell.expect_unclipped("Prestidigitation").center();
    let hover = crate::gui::pages::reader::tests::rest_pointer;
    hover(&mut shell, spell);
    shell.wait(crate::gui::kit::link_card::WAIT + std::time::Duration::from_millis(50));
    let card = shell.expect_unclipped("Link card");
    let over = card.intersect(&reader).center();
    assert!(reader.contains(&over) && card.contains(&over));
    hover(&mut shell, over);
    shell.expect_unclipped("Link card");
    shell.button_at(over, gpui::MouseButton::Navigate(Back), Default::default());
    assert_eq!(shell.page(), page, "Back over the preview stays in Lookup");
    assert_eq!(shell.lookup_entry_name(), goblin);
    // A link to several notes asks. Every way out keeps the entry that was open.
    let (files, label) = shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        let found = index
            .search("dragon")
            .into_iter()
            .map(|at| &index.items[at]);
        let mut found = found.filter(|item| item.entry.kind == "creature");
        let (one, two) = (found.next().unwrap(), found.next().unwrap());
        let files = [one, two].map(|item| crate::lookup::NoteFile::of(&item.entry));
        (files, format!("{} · {}", two.owner, two.entry.path))
    });
    let source = shell.read_app(|app| app.lookup.current_id());
    let several = crate::lookup::card::Destination::Several {
        files: files.to_vec(),
        heading: None,
        words: "Dragon|The den".into(),
    };
    for action in ["Cancel", "Back in Lookup", "escape", &label] {
        shell.update_and_notify(|root| assert!(root.app.lookup.open_destination(&several)));
        shell.expect_words("Dragon|The den");
        match action {
            "escape" => shell.press(action),
            _ => shell.click(action),
        }
        let open = shell.read_app(|app| app.lookup.current_id());
        let chosen = (action == label).then_some(files[1].id());
        assert_eq!(open, chosen.or(source), "{action}");
        assert!(shell.lookup_open());
    }
    // A failed read keeps Lookup working after Try again.
    shell.update_app(|app| app.lookup.stop_reading());
    shell.capture("run-lookup__05-read-failed__1200x800");
    shell.click("Try again");
    shell.expect_index();
    assert!(shell.read_app(|app| app.lookup.error.is_none()));
    let home = shell.campaign().id;
    // Back leaves Moonbeam in Recent, even after the next search replaces Forward.
    for name in ["Levitate", "Moonbeam"] {
        shell.press("ctrl-k");
        shell.type_text(name);
        shell.press("enter");
        shell.expect_entry(name, "read a rule");
    }
    shell.press("alt-left");
    shell.expect_entry("Levitate", "Back");
    // Of two files with one id, Recent keeps the one that the DM opened.
    let (wolf, _) = conflict_wolf(&mut shell);
    shell.update_and_notify(|root| {
        let lookup = &mut root.app.lookup;
        let at = lookup.index().unwrap().files_with_id(wolf)[0];
        lookup.open_position(at);
    });
    let opened = open_file(&mut shell);
    let open = shell.lookup_entry_name();
    let recent = shell.read_app(|app| app.lookup.recent());
    let recent = open.into_iter().chain(recent.into_iter().map(|row| row.1));
    let recent: Vec<String> = recent.take(5).collect();
    assert!(!recent.is_empty());
    assert_eq!(&recent[1..3], ["Levitate", "Moonbeam"]);
    choose_other_campaign(&mut shell);
    assert!(shell.lookup_query().is_empty());
    assert!(shell.read_app(|app| app.lookup.recent().is_empty()
        && !app.lookup.can_step(Step::Back)
        && app.lookup.showing() == Showing::Nothing));
    shell.click(SEARCH_NAME);
    shell.press("escape");
    assert!(!shell.lookup_open());
    // Recent is there again after a restart, in its own campaign.
    let mut shell = shell.reopen("run-lookup");
    shell.press("ctrl-k");
    shell.expect_index();
    shell.expect_no_target("id:lookup-recent-0", "it belongs to the other campaign");
    shell.update_and_notify(|root| root.app.campaigns.choose(Some(home)));
    shell.expect_index();
    let kept = shell.read_app(|app| app.lookup.recent()).into_iter();
    assert_eq!(kept.map(|row| row.1).collect::<Vec<_>>(), recent);
    shell.expect_unclipped("Generate NPC");
    shell.screen_reader();
    let file = &opened.as_ref().unwrap().path;
    let bounds = shell.expect_unclipped("id:lookup-recent-0");
    assert!(
        shell.drawn_in(bounds).contains(file.as_str()),
        "show the chosen Ash Wolf file"
    );
    let wolf = shell.target_starting(&format!("Ash Wolf · {file} · "));
    shell.accessible("ListBoxOption", &wolf);
    shell.capture("run-lookup__06-recent-after-a-restart__1200x800");
    // The search passes its arrows and Enter to Recent.
    shell.press("ctrl-k down");
    shell.capture("run-lookup__07-recent-from-the-search__1200x800");
    shell.press("enter");
    assert_eq!(shell.lookup_entry_name().as_ref(), recent.first());
    assert_eq!(open_file(&mut shell), opened);
    // Enter with no marked row opens nothing, also after Recent opened one.
    shell.press("ctrl-k");
    shell.click("id:lookup-recent-open");
    let next = shell.read_app(|app| app.lookup.recent())[0].1.clone();
    shell.press("ctrl-k enter");
    assert_eq!(shell.lookup_entry_name().as_ref(), recent.first());
    shell.click("id:lookup-recent-0");
    assert_eq!(shell.lookup_entry_name().as_ref(), Some(&next));
    // Down opens what the entry folded: Recent with no words, else the results.
    let last = shell.read_app(|app| app.lookup.recent())[0].1.clone();
    shell.press("ctrl-k down");
    shell.expect_unclipped("Hide recent");
    shell.press("enter");
    assert_eq!(shell.lookup_entry_name().as_ref(), Some(&last));
    shell.press("ctrl-k");
    shell.type_text("goblin");
    shell.press("enter");
    let pin = shell.expect_unclipped("Pin to DM screen");
    let add = shell.expect_unclipped("id:lookup-world-add-to-encounter");
    assert_eq!(pin.center().y, add.center().y, "Pin fits beside Add");
    shell.capture("run-lookup__08-pin-beside-add__1200x800");
    shell.press("ctrl-k");
    shell.update_and_notify(|root| root.app.lookup.close_results());
    assert!(!shell.read_app(|app| app.lookup.results_shown()));
    shell.press("down");
    assert!(shell.read_app(|app| app.lookup.results_shown()), "Down");

    // Recent must tell the two places apart even after a third visit.
    let places = ["North", "South"].map(|folder| {
        let file = format!("{folder}/Reed Ford.md");
        (folder, shell.flat_note(&file, "splat_type: location", ""))
    });
    shell.reload_index(None);
    for keys in ["down enter", "down down enter"] {
        shell.press("ctrl-k backspace");
        shell.type_text("Reed Ford");
        shell.press(keys);
        shell.expect_entry("Reed Ford", "the chosen location");
    }
    shell.press("ctrl-k");
    shell.type_text("Moonbeam");
    shell.press("enter ctrl-k backspace down");
    shell.expect_unclipped("Hide recent");
    shell.capture_step("run-lookup__09-distinct-places");
    let rows = places.map(|(folder, _)| {
        let row = shell.target_starting(&format!("Reed Ford · {folder} · "));
        shell.accessible("ListBoxOption", &row);
        let bounds = shell.expect_unclipped(&row);
        assert!(
            shell
                .drawn_words()
                .iter()
                .any(|(words, at)| { bounds.contains(&at.center()) && words.starts_with(folder) }),
            "the row shows {folder}"
        );
        row
    });
    shell.click(&rows[0]);
    assert_eq!(
        shell.read_app(|app| app.lookup.current_id()),
        Some(places[0].1)
    );
    // North is now open. The lone Reed Ford still needs its folder.
    shell.click("id:lookup-recent-open");
    for (width, height) in [
        (960., 640.),
        (960., 1080.),
        (1920., 1080.),
        (1920., 2160.),
        (3840., 2160.),
        (1200., 800.),
    ] {
        shell.resize(width, height);
        shell.settle();
        let south = shell.target_starting("Reed Ford · South · ");
        shell.accessible("ListBoxOption", &south);
        let bounds = shell.expect_unclipped(&south);
        assert!(shell.drawn_in(bounds).contains("South"));
        shell.capture_layout("lookup-recent-one-namesake");
    }
    shell.press("ctrl-k");
    shell.type_text("fire");
    shell.press("tab");
    shell.expect_focus("Clear");
    shell.press("enter");
    assert_eq!(shell.lookup_query(), "");
    shell.expect_focus(SEARCH_NAME);
    shell.replace_in(SEARCH_NAME, "fire");
    shell.press("tab tab");
    shell.expect_focus("Filter the results");
    shell.press("enter");
    shell.expect_unclipped(Query::menu("Type"));
    shell.press("ctrl-z");
    assert_eq!(shell.lookup_query(), "fire", "Undo in the menu");
    shell.expect_focus(Query::menu("In place"));
    shell.capture_step("run-lookup__filter-after-undo");
    shell.press("escape");
    shell.expect_focus("Filter the results");
    assert_eq!(shell.lookup_query(), "fire", "Escape keeps the search");
    shell.press("ctrl-z");
    assert_eq!(shell.lookup_query(), "", "Undo on the button");
    shell.expect_focus(SEARCH_NAME);
    shell.press("tab");
    shell.expect_focus("Filter the results");
    shell.press("enter ctrl-shift-z");
    assert_eq!(shell.lookup_query(), "", "Redo in the menu");
    shell.expect_focus(Query::menu("In place"));
    shell.press("escape ctrl-shift-z");
    assert_eq!(shell.lookup_query(), "fire", "Redo on the button");
    shell.expect_focus(SEARCH_NAME);
}

/// Each way to an entry, and what the DM then sees: the words in the search, the open entry, its
/// row in the results and where the keyboard is.
#[test]
fn each_way_to_an_entry_shows_the_words_that_go_with_it() {
    let mut shell = Shell::new("ways-to-an-entry", Seed::Campaign);
    shell.screen_reader();
    shell.expect_index();
    let guard = shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        let at = index.creatures_matching("Guard", &[]).get(0).unwrap();
        index.items[at].entry.id
    });
    let creature = format!("  creature: {{id: {guard}}}\n");
    shell.world_entry("NPCs/Rook Ambry.md", "npc", &creature);
    let rule = crate::library::note_text("Storm Notes", "rule", None);
    let file = shell.campaign().path.join("Storm Notes.md");
    std::fs::write(file, rule + "\nSee [[Acid Arrow]].\n").unwrap();
    shell.reload_index(None);
    follow_ways(
        &mut shell,
        "\
press ctrl-k                | [] -, no row, search
type Rook Ambry             | [Rook Ambry] Rook Ambry, row 0, search
press enter                 | [Rook Ambry] Rook Ambry, row 0, entry
click Guard                 | [Rook Ambry] Guard, no row, entry
press ctrl-k                | [Rook Ambry] Guard, no row, search
type wolf                   | [wolf] Wolf, row 0, search
press enter                 | [wolf] Wolf, row 0, entry
press alt-left              | [Rook Ambry] Guard, no row, entry
press alt-left              | [Rook Ambry] Rook Ambry, row 0, entry
press alt-right             | [Rook Ambry] Guard, no row, entry
press alt-right             | [wolf] Wolf, row 0, entry
press ctrl-k                | [wolf] Wolf, row 0, search
click id:lookup-result-1    | [wolf] Cinder Wolf, row 1, entry
press ctrl-k end space      | [wolf ] Cinder Wolf, row 1, search",
    );
    // A link to the second result marks it without accepting it for Enter.
    shell.update_and_notify(|root| {
        let lookup = &mut root.app.lookup;
        let file = lookup.result_row(1).unwrap().file.unwrap();
        let at = lookup.index().unwrap().at_entry_file(&file).unwrap();
        lookup.open_position(at);
    });
    shell.press("ctrl-k");
    shell.expect_entry("Cinder Wolf", "linked row");
    assert_eq!(shell.read_app(|app| app.lookup.here.highlight), Some(1));
    shell.press("enter");
    shell.expect_entry("Wolf", "the best match after a link");
    shell.press("escape");
    shell.click("Library");
    // As in Lookup, a link keeps the words, and no row is marked when the results do not hold the entry.
    follow_ways(
        &mut shell,
        "\
click id:library-search      | [] -, no row, search
type dragon                  | [dragon] Dragon Orb, row 0, search
press down enter             | [dragon] Dragon Scale Mail, row 1, entry
press end space              | [dragon ] Dragon Scale Mail, row 1, search
press enter                  | [dragon ] Dragon Scale Mail, row 1, entry
type storm notes             | [storm notes] Storm Notes, row 0, search
row Storm Notes ·            | [storm notes] Storm Notes, row 0, search
click Items                  | [storm notes] -, no row, search
click id:library-show-hidden | [storm notes] Storm Notes, row 0, search
link Acid Arrow              | [storm notes] Acid Arrow, no row, entry
press alt-left               | [storm notes] Storm Notes, row 0, entry
press alt-right              | [storm notes] Acid Arrow, no row, entry",
    );
    // An entry opens on its own page with the keyboard in its reader. Back shows Lookup again.
    let page = shell.page();
    for (name, to) in [("Rook Ambry", Page::World), ("Cinder Wolf", Page::Library)] {
        shell.press("ctrl-k");
        shell.type_text(name);
        shell.click("id:lookup-open");
        assert_eq!((shell.page(), shell.lookup_open()), (to, false));
        expect_document(&mut shell, name);
        shell.press("ctrl-f");
        shell.expect_target("Find", name);
        shell.expect_unclipped("Find");
        shell.press("escape alt-left");
        assert_eq!((shell.page(), shell.lookup_open()), (page, true), "{name}");
        assert_eq!(shell.lookup_query(), name);
    }
    // Back shows the entry of that visit, not the entry that Lookup showed after it.
    let shown = |shell: &mut Shell| (shell.lookup_entry_name(), shell.lookup_query());
    let seen = |name: &str| (Some(name.to_owned()), name.to_owned());
    shell.press("ctrl-k");
    shell.type_text("Rook Ambry");
    shell.click("id:lookup-open");
    shell.press("ctrl-k");
    shell.type_text("Cinder Wolf");
    assert_eq!(shown(&mut shell), seen("Cinder Wolf"));
    shell.click("Close Lookup");
    shell.press("alt-left");
    assert_eq!((shell.page(), shell.lookup_open()), (page, true));
    assert_eq!(shown(&mut shell), seen("Rook Ambry"));
    shell.update_and_notify(|root| root.app.lookup.go(crate::history::Step::Back));
    assert_eq!(shown(&mut shell), seen("Cinder Wolf"));

    // Two searches can land in different parts of the same note.
    shell.click("Close Lookup");
    shell.show_page(Page::Timeline);
    let filler = "The river winds through the town.\n\n".repeat(48);
    let watch = shell.flat_note(
        "NPCs/Watchkeeper.md",
        "splat_type: npc",
        &format!("{filler}## Silverford\n\n{filler}## Bronzegate\n\n{filler}"),
    );
    shell.reload_index(Some(watch));
    let passage = |shell: &mut Shell| {
        shell.settle();
        shell.update(|root, _, _| {
            let lookup = &root.app.lookup;
            let section = lookup.reading_section().expect("a unique heading");
            assert_eq!(section.id, watch);
            assert_eq!(section.heading.as_deref(), Some(lookup.query()));
            let row = lookup.here.highlight.expect("the row for this heading");
            assert_eq!(lookup.result_row(row).unwrap().title, lookup.query());
            let offset = root.pages.lookup.jump.scroll(watch).offset().y;
            (lookup.query().to_owned(), row, offset)
        })
    };
    let choose = |shell: &mut Shell, heading: &str| {
        shell.press("ctrl-k");
        shell.insert_text(heading);
        shell.press("enter");
        shell.expect_words(heading);
        passage(shell)
    };
    let first = choose(&mut shell, "Silverford");
    shell.click("id:lookup-open");
    assert_eq!(shell.page(), Page::World);
    let second = choose(&mut shell, "Bronzegate");
    assert!(second.2 < first.2 && first.2 < gpui::px(0.));
    shell.click("Close Lookup");
    shell.click("id:nav-back");
    assert_eq!((shell.page(), shell.lookup_open()), (Page::Timeline, true));
    assert_eq!(passage(&mut shell), first, "rail Back restores Silverford");
    shell.click("id:lookup-back");
    assert_eq!(
        passage(&mut shell),
        second,
        "Lookup Back restores Bronzegate"
    );
}

/// Take each step of a table, and compare what the DM sees after it.
fn follow_ways(shell: &mut Shell, table: &str) {
    let mut seen = Vec::new();
    for line in table.lines() {
        let way = line.split('|').next().unwrap();
        let (step, on) = way.trim_end().split_once(' ').unwrap();
        match step {
            "type" => shell.type_text(on),
            "press" => shell.press(on),
            "row" => shell.click_starting(on),
            "link" => shell.click(Query::link(on)),
            _ => shell.click(on),
        }
        let page = shell.page();
        let open = shell.lookup_entry_name();
        let (words, open, row) = shell.read_app(|app| match page {
            Page::Library => {
                let library = &app.library;
                let open = library.open_name().map(str::to_owned);
                (library.view.search.clone(), open, library.selected_row())
            }
            _ => (
                app.lookup.query().to_owned(),
                open,
                app.lookup.here.highlight,
            ),
        });
        let open = open.unwrap_or_else(|| "-".to_owned());
        if on.ends_with("enter") || on.starts_with("id:lookup-result-") {
            if page == Page::Library {
                // Enter from Library search keeps typing there. Ctrl+F goes to the open entry.
                shell.expect_focus("id:library-search");
            } else {
                expect_document(shell, &open);
            }
        }
        let row = row.map_or("no row".to_owned(), |row| format!("row {row}"));
        // Ctrl+F finds in the entry when the entry has the keyboard, else it goes to the search.
        shell.press("ctrl-f");
        let keyboard = match shell.has_target("Find") {
            true => {
                shell.press("escape");
                "entry"
            }
            false => "search",
        };
        seen.push(format!("{way}| [{words}] {open}, {row}, {keyboard}"));
    }
    assert_eq!(seen, table.lines().collect::<Vec<_>>());
}

/// A wide search makes only the rows in view. A row keeps to its own note or event when the
/// notes are read again.
#[test]
fn a_long_list_keeps_its_choice_and_its_place() {
    let mut shell = Shell::new("lookup-escape", Seed::Campaign);
    shell.press("ctrl-k");
    shell.expect_index();
    shell.type_text("spell");
    // A kind shows only its own. The chip takes the kind out again. The kinds with no room on the
    // line are in its menu.
    shell.click("Other kinds");
    let spells = shell.target_starting("Spells ");
    shell.click(&spells);
    let found = shell.read_app(|app| (app.lookup.query().to_owned(), app.lookup.match_count()));
    assert_eq!(found.0, "type:spells spell");
    assert_eq!(format!("Spells {}", found.1), spells);
    shell.expect_no_target(&spells, "one kind needs no choice");
    let chip = shell.target_starting("Remove filter type:spells");
    shell.click(&chip);
    crate::gui::kit::key_list::take_visits();
    shell.click("id:lookup-show-all");
    let count = shell.read_app(|app| app.lookup.result_count());
    assert!(count > 512 && crate::gui::kit::key_list::take_visits() < 200);
    assert!(!shell.has_target(&format!("id:lookup-result-{}", count - 1)));
    shell.update_and_notify(|root| {
        let lookup = &mut root.app.lookup;
        lookup.open_result(lookup.results(), 12);
    });
    let file = shell.read_app(|app| app.lookup.result_row(12).unwrap().file);
    // The entry that the DM chose comes back without the list. The next Ctrl+K opens the list.
    shell.press("escape ctrl-k");
    let list = "id:lookup-result-12";
    assert!(!shell.read_app(|app| app.lookup.results_shown()));
    let open = open_file(&mut shell).map(|open| (open.id, open.path));
    assert_eq!(open, file.clone().map(|file| (file.id, file.path)));
    shell.press("ctrl-k");
    shell.expect_unclipped(list);
    shell.update(|root, _, _| {
        let scroll = root.pages.lookup.result_keys.scroll();
        scroll.scroll_to_item_strict(50, gpui::ScrollStrategy::Top);
    });
    let anchor = shell.expect_unclipped("id:lookup-result-51");
    shell.reload_index(None);
    assert_eq!(shell.expect_unclipped("id:lookup-result-51"), anchor);
    shell.press("enter");
    let selected = shell.read_app(|app| rows(&app.lookup).into_iter().find(|row| row.selected));
    assert_eq!(selected.unwrap().file, file, "Enter keeps the chosen row");
    shell.press("escape");
    let place = |shell: &mut Shell, title: &str, place: &str| {
        shell.update_app(|app| {
            let events = app.timeline.events_mut().iter_mut();
            let mut events = events.filter(|event| event.title == title);
            events.next().unwrap().place = place.to_owned();
            app.timeline.touch();
        });
    };
    shell.update_app(|app| {
        for title in ["Watchfire road", "Watchfire crossing"] {
            app.timeline.add(crate::timeline::Kind::Travel, None);
            app.timeline.events_mut().last_mut().unwrap().title = title.to_owned();
        }
    });
    place(&mut shell, "Watchfire crossing", "Mill");
    shell.press("ctrl-k ctrl-a");
    shell.type_text("Watchfire");
    let preview = shell.read_app(|app| app.lookup.showing());
    shell.right_click("id:lookup-result-1");
    shell.click(Query::menu("Copy link"));
    assert_eq!(shell.read_app(|app| app.lookup.showing()), preview);
    let link = |shell: &mut Shell, row| {
        shell.read_app(|app| {
            let id = app.lookup.result_row(row).unwrap().event.unwrap();
            let at = app.timeline.position(&id).unwrap();
            crate::timeline::reference(&app.timeline.events()[at], app.timeline.shape().days[at])
        })
    };
    let own = link(&mut shell, 1);
    shell.expect_clipboard(&own, "the row copies its own event");
    // The open entry has the mark, also after the menu of another row. Ctrl+C copies the marked row.
    shell.right_click("id:lookup-result-1");
    shell.press("escape");
    shell.click(SEARCH_NAME);
    shell.press("ctrl-c");
    let marked = shell.read_app(|app| rows(&app.lookup).iter().position(|row| row.selected));
    assert_eq!(marked, Some(0));
    let marked = link(&mut shell, 0);
    assert_ne!(marked, own);
    shell.expect_clipboard(&marked, "the marked row");
    let shown = |shell: &mut Shell, place: &str| {
        shell.has_text(|text| text.starts_with(" · ") && text.contains(place))
    };
    assert!(shown(&mut shell, "Mill"));
    shell.click(SEARCH_NAME);
    shell.press("escape");
    place(&mut shell, "Watchfire crossing", "Ford");
    shell.press("ctrl-k");
    assert_eq!(shell.lookup_query(), "Watchfire");
    assert!(shown(&mut shell, "Ford") && !shown(&mut shell, "Mill"));
    // The entry keeps its place while more words leave fewer rows. A choice gives it the room.
    for name in ["Bridge", "Gate", "Mill", "Moor", "Well"] {
        shell.world_entry(&format!("Locations/Quillford {name}.md"), "location", "");
    }
    shell.reload_index(None);
    let found = |shell: &mut Shell| {
        shell.update(|root, _, _| {
            let id = root.app.lookup.current_id().expect("the open entry");
            let top = root.pages.lookup.jump.scroll(id).bounds().top();
            (root.app.lookup.match_count(), top)
        })
    };
    for (width, height) in [(960., 640.), (1200., 800.), (1920., 1080.)] {
        shell.resize(width, height);
        shell.press("ctrl-k ctrl-a");
        shell.type_text("Quillford");
        let (five, top) = found(&mut shell);
        shell.type_text(" M");
        assert_eq!((five, found(&mut shell)), (5, (2, top)), "{width}x{height}");
        shell.capture(&format!("lookup-escape__01-fewer-rows__{width}x{height}"));
        if width == 960. {
            // The button stands at the right edge of the window, and the menu stays in the window.
            let row = shell.expect_unclipped("id:lookup-result-1");
            shell.hint_at(row.center(), "");
            let title = shell.read_app(|app| app.lookup.result_row(1).unwrap().title);
            let subject = shell.target_starting(&format!("{title} · "));
            let more = shell.expect_unclipped(&format!("More actions for {subject}"));
            shell.click_at(more.center());
            shell.expect_unclipped(Query::menu("Copy link"));
            shell.capture("lookup-escape__02-row-menu__960x640");
            shell.press("escape");
        }
        shell.press("enter");
        assert!(found(&mut shell).1 < top, "{width}x{height}");
    }
    // A closed panel opens again with the chosen entry, its unsaved words and no list.
    let mill = open_file(&mut shell).expect("the chosen note");
    shell.click("Text");
    shell.press("ctrl-end");
    shell.type_text(" The wheel turns.");
    shell.click("Close Lookup");
    assert!(!shell.lookup_open());
    shell.press("ctrl-k");
    assert!(!shell.read_app(|app| app.lookup.results_shown()));
    assert_eq!(open_file(&mut shell).as_ref(), Some(&mill));
    let campaign = shell.campaign().id;
    let words = shell.read_app(|app| app.lookup.reader.texts().words(campaign, mill.id));
    assert!(words.is_some_and(|words| words.contains("The wheel turns.")));
    let shown = shell.update(|root, _, cx| {
        let editor = root.pages.lookup.jump.editor(campaign, mill.id);
        editor.read(cx).words.to_string()
    });
    assert!(shown.contains("The wheel turns."), "{shown}");
    // An event opens at the words that found it, as a note does.
    shell.update_app(|app| {
        let event = app.timeline.events_mut().last_mut().unwrap();
        event.notes = "A quiet mile.\n\n".repeat(60) + "The tollkeeper left.\n";
        app.timeline.touch();
    });
    shell.press("ctrl-k ctrl-a");
    shell.type_text("tollkeeper");
    shell.press("enter");
    let showing = shell.read_app(|app| app.lookup.showing());
    assert!(matches!(showing, Showing::Written(_)));
    shell.screen_reader();
    let name = shell.read_app(|app| match showing {
        Showing::Written(at) => app.lookup.written_at(at).unwrap().title.clone(),
        _ => unreachable!(),
    });
    expect_document(&mut shell, &name);
    let scrolled = shell.update(|root, _, _| {
        let view = root.pages.lookup.written.as_ref();
        view.expect("the open event").scroll.offset().y
    });
    assert!(scrolled < gpui::px(0.), "{scrolled:?}");
}

/// Only Save, Discard or a new roll ends the unsaved NPC, and each has its way back.
#[test]
fn an_unsaved_npc_is_held_until_the_dm_ends_it() {
    let mut shell = Shell::new("lookup-npc", Seed::Campaign);
    shell.press("ctrl-k");
    shell.expect_index();
    shell.click("Generate NPC");
    let name = held(&mut shell).name;
    // The keyboard is in the name, and the next words replace it.
    shell.press("backspace");
    shell.expect_words("Type a name first.");
    shell.replace_in("NPC name", &name);
    shell.replace_in("NPC look", "Brass spectacles");
    let made = held(&mut shell);
    // Escape puts the card away first, and then it closes Lookup. The NPC waits.
    shell.press("escape");
    shell.expect_no_target("NPC name", "the card is away");
    assert!(shell.lookup_open());
    shell.press("escape");
    assert!(!shell.lookup_open());
    shell.press("ctrl-k");
    shell.click("id:lookup-unsaved-show");
    assert_eq!(held(&mut shell), made);
    // The card names only a template of the campaign.
    let template = shell.campaign().path.join("Sessions/Templates/NPC.md");
    outside::create(&template, "## Rumour\n").unwrap();
    shell.reload_index(None);
    shell.expect_words("Template · NPC.md");
    // On a case-sensitive disk the second spelling can be a different template.
    let other = template.with_file_name("npc.md");
    if !other.exists() {
        outside::create(&other, "## Secret\n").unwrap();
        // Save checks the files even if the preview has not caught up.
        let why = "NPC.md and npc.md match the same type. Rename one template.";
        shell.click("id:lookup-save-npc");
        shell.expect_contains(why);
        assert_eq!(held(&mut shell), made);
        std::fs::remove_file(&other).unwrap();
        shell.focus_window_again();
        shell.expect_words("Template · NPC.md");
        assert!(!shell.shows_text(why), "repair clears a refused save");
        outside::create(&other, "## Secret\n").unwrap();
        shell.focus_window_again();
        shell.expect_words(why);
        assert!(!shell.has_text(|line| line.starts_with("Will save NPCs/")));
        assert!(!shell.shows_text("Template · NPC.md"));
        assert!(!shell.shows_text("Template · npc.md"));
        let once = |shell: &mut Shell| {
            assert_eq!(
                shell.visible_words().filter(|text| text == why).count(),
                1,
                "the preview owns the explanation after a reload"
            );
        };
        once(&mut shell);
        shell.click("NPC name");
        shell.press("enter");
        once(&mut shell);
        shell.capture("lookup-npc__template-clash__1200x800");
        let path = shell.campaign().path.join(format!("NPCs/{name}.md"));
        assert!(!path.exists());
        assert_eq!(std::fs::read_to_string(&template).unwrap(), "## Rumour\n");
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "## Secret\n");
        std::fs::remove_file(other).unwrap();
        shell.focus_window_again();
        shell.expect_words("Template · NPC.md");
        assert!(!shell.shows_text(why), "the old template fault is gone");
    }
    std::fs::write(&template, [0xff]).unwrap();
    shell.focus_window_again();
    shell.expect_contains("NPC.md as text.");
    assert!(!shell.has_text(|line| line.starts_with("Will save NPCs/")));
    shell.capture("lookup-npc__template-unreadable__1200x800");
    std::fs::write(&template, "## Rumour\n").unwrap();
    let quay = shell.campaign().path.join("Places/Quay.md");
    outside::create(&quay, [0xff]).unwrap();
    let originals = ["NPCs/Fenna.md", "NPCs/Senna.md"].map(|path| {
        shell.world_entry(path, "npc", "");
        shell.campaign().path.join(path)
    });
    shell.focus_window_again();
    shell.expect_words("Template · NPC.md");
    // A sync tool changes the template while the window stays active. Only Quay stays broken.
    shell.expect_unclipped("1 content issue to repair");
    shell.expect_contains("Places/Quay.md");
    shell.click("NPC name");
    let quay_only = ("1 note cannot be read", "1 content issue to repair");
    let broken = ("2 notes cannot be read", "2 content issues to repair");
    let duplicate = (quay_only.0, broken.1);
    let sync = |shell: &mut Shell, bytes: &[u8], (lookup, content): (&str, &str)| {
        std::fs::write(&template, bytes).unwrap();
        shell.advance_clock(std::time::Duration::from_secs(6));
        shell.settle();
        assert_eq!(held(shell), made);
        shell.expect_unclipped("NPC name");
        shell.expect_words(lookup);
        let index = shell.read_app(|app| app.lookup.index().unwrap());
        assert!(
            index
                .broken_world
                .iter()
                .any(|(path, _)| path == "Places/Quay.md")
        );
        if shell.page() == Page::World {
            shell.expect_unclipped(lookup);
        } else {
            shell.expect_unclipped(content);
            shell.expect_contains("Places/Quay.md");
        }
    };
    let good = b"## Rumour\n";
    sync(&mut shell, &[0xff], broken);
    shell.expect_contains("NPC.md as text.");
    shell.capture("lookup-npc__two-unreadable__1200x800");
    sync(&mut shell, good, quay_only);
    shell.expect_words("Template · NPC.md");
    shell.capture("lookup-npc__only-quay__1200x800");

    // Copying a typed note into Templates creates a duplicate, not a read failure.
    // A second copy changes which note is affected without changing either count.
    let [fenna, senna] = originals
        .each_ref()
        .map(|path| std::fs::read(path).unwrap());
    sync(&mut shell, &fenna, duplicate);
    shell.expect_contains("NPCs/Fenna.md");
    shell.capture("lookup-npc__duplicate-template__1200x800");
    sync(&mut shell, &senna, duplicate);
    shell.expect_contains("NPCs/Senna.md");
    sync(&mut shell, good, quay_only);
    shell.expect_words("Template · NPC.md");

    // Valid UTF-8 can still have unreadable properties. The template name stays the same.
    shell.show_page(Page::Campaign);
    shell.expect_unclipped("1 content issue to repair");
    sync(
        &mut shell,
        b"---\nsplat_schema: 2\nsplat_id: [\n---\n",
        broken,
    );
    shell.expect_words("Template · NPC.md");
    let bad_properties = "NPC.md has properties";
    shell.expect_contains(bad_properties);
    assert!(!shell.has_text(|line| line.starts_with("Will save NPCs/")));
    shell.capture("lookup-npc__campaign-properties__1200x800");
    let seen = shell.index_generation();
    shell.advance_clock(std::time::Duration::from_secs(6));
    shell.settle();
    assert_eq!(
        seen,
        shell.index_generation(),
        "the same fault needs no new read"
    );
    sync(&mut shell, good, quay_only);
    shell.expect_words(&format!("Will save NPCs/{name}.md"));
    assert!(!shell.has_text(|line| line.contains(bad_properties)));
    sync(&mut shell, &fenna, duplicate);
    shell.expect_contains("NPC.md is a copy");
    assert!(!shell.has_text(|line| line.starts_with("Will save NPCs/")));
    shell.expect_contains("NPCs/Fenna.md");
    sync(&mut shell, good, quay_only);
    shell.show_page(Page::World);
    sync(&mut shell, &[0xff], broken);
    shell.capture("lookup-npc__world-unreadable__1200x800");
    sync(&mut shell, good, quay_only);
    assert!(
        !shell
            .campaign()
            .path
            .join(format!("NPCs/{name}.md"))
            .exists()
    );
    for file in originals.into_iter().chain([quay]) {
        std::fs::remove_file(file).unwrap();
    }
    shell.show_page(Page::Encounters);
    shell.reload_index(None);
    shell.click("Reroll look");
    let rolled = held(&mut shell);
    assert_ne!(rolled.attributes[0], "Brass spectacles");
    assert_eq!(
        (&rolled.name, &rolled.attributes[1..]),
        (&made.name, &made.attributes[1..])
    );
    shell.press("ctrl-t ctrl-t");
    shell.click(UNDO_REROLL);
    assert_eq!(held(&mut shell), made);
    // Undo belongs to the NPC, also while the search shows another object with a draft.
    shell.click("Reroll all");
    let journey = shell.update_app(|app| {
        let id = app.timeline.add(crate::timeline::Kind::Travel, None);
        app.timeline
            .edit_event(&id, |event| event.notes = "Through Quillgate".into());
        id
    });
    shell.click(SEARCH_NAME);
    shell.type_text("Quillgate");
    shell.click("id:lookup-unsaved-show");
    shell.click(UNDO_REROLL);
    let notes = shell.read_app(|app| {
        let at = app.timeline.position(&journey).unwrap();
        app.timeline.events()[at].notes.clone()
    });
    assert_eq!(
        (held(&mut shell), notes.as_str()),
        (made.clone(), "Through Quillgate")
    );
    shell.expect_no_target(UNDO_REROLL, "the Undo is used up");
    shell.click("Clear");
    assert_eq!(held(&mut shell), made, "Clear ends the search, not the NPC");
    shell.update_app(|app| app.lookup.show_generated());
    shell.click("id:lookup-discard-npc");
    assert!(shell.read(|root| root.app.lookup.generated().is_none()));
    let undo_discard = format!("Undo discard of {name}");
    shell.press("ctrl-t ctrl-t");
    shell.click_through(&["Recent actions", &undo_discard]);
    assert_eq!(held(&mut shell), made);
    // A new location beside it, with its own Undo, which waits while a note names the place.
    shell.click(SEARCH_NAME);
    shell.type_text("Qorvax Wharf");
    shell.click("id:lookup-new-1");
    let folder = shell.campaign().path;
    let wharf = folder.join("Locations/Qorvax Wharf.md");
    assert!(wharf.exists());
    let event = shell.update_app(|app| {
        let event = app.timeline.add(crate::timeline::Kind::Travel, None);
        app.timeline
            .edit_event(&event, |row| row.notes = "Meet at [[Qorvax Wharf]].".into());
        event
    });
    shell.click(&undo_create("Qorvax Wharf"));
    assert!(wharf.exists(), "an unsaved event links to the place");
    shell.update_app(|app| {
        app.timeline.edit_event(&event, |row| {
            row.notes.clear();
            row.place = "Qorvax Wharf".into();
        });
        app.timeline.save();
    });
    shell.click(&undo_create("Qorvax Wharf"));
    assert!(wharf.exists(), "a saved event is at the place");
    shell.expect_contains("Timeline.md links");
    shell.update_app(|app| {
        app.timeline.remove(&event, &[]);
        app.timeline.save();
    });
    shell.click(&undo_create("Qorvax Wharf"));
    assert!(!wharf.exists());
    // Save writes the NPC, and its Undo gives the card back.
    shell.update_app(|app| app.lookup.show_generated());
    let path = folder.join(format!("NPCs/{name}.md"));
    // Save sees a new file before the preview does. A refresh must check
    // the same name again without an edit, for both ways to save.
    let occupied = format!("NPCs/{name}.md already exists.");
    let outside = crate::library::note_text("An outside note", "rule", None);
    outside::create(&path, &outside).unwrap();
    shell.click("id:lookup-save-npc");
    shell.expect_contains(&occupied);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), outside);
    assert_eq!(held(&mut shell), made);
    shell.reload_index(None);
    shell.expect_contains(&occupied);
    std::fs::remove_file(&path).unwrap();
    shell.reload_index(None);
    shell.expect_words(&format!("Will save NPCs/{name}.md"));
    shell.click("id:lookup-save-npc");
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("Brass spectacles")
    );
    shell.click(&undo_create(&name));
    assert!(!path.exists());
    assert_eq!(held(&mut shell), made);
    shell.click("NPC name");
    shell.press("enter");
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("Brass spectacles")
    );
    shell.click(&undo_create(&name));
    assert!(!path.exists());
    assert_eq!(held(&mut shell), made);
    shell.click("id:lookup-discard-npc");
    choose_other_campaign(&mut shell);
    assert!(shell.read_app(|app| app.lookup.acts.is_empty()));
}

#[test]
fn lookup_card_layout() {
    let views = crate::gui::harness::layout(
        "lookup-card",
        Seed::Campaign,
        |shell| {
            shell.show_page(Page::Sessions);
            shell.press("ctrl-k");
            shell.expect_index();
            let entry = shell.read_app(|app| app.lookup.index().unwrap().search("dragon")[0]);
            shell.update_app(|app| app.lookup.open_position(entry));
            for name in ["Back in Lookup", "Open in Library", "Close Lookup"] {
                shell.expect_unclipped(name);
            }
            shell.click("Generate NPC");
            shell.update_and_notify(|root| {
                root.app.lookup.edit_generated(|card| {
                    card.npc.rename(&"Quillback ".repeat(14));
                    let words = "The ferryman wears brass spectacles. ".repeat(6);
                    (0..3).for_each(|part| card.npc.edit_attribute(part, &words));
                });
            });
            shell.click("Reroll look");
        },
        |shell| {
            for name in ["Reroll all", "Discard", UNDO_REROLL] {
                shell.expect_unclipped(name);
            }
            let save = shell.expect_unclipped("Save NPC");
            let want = shell.expect_bounds("NPC want", "the last detail");
            assert!(save.top() - want.bottom() < crate::gui::theme::L * 6.);
            save.top() - shell.expect_unclipped(SEARCH_NAME).bottom()
        },
    );
    assert!(views.narrow > views.minimum, "height shows more details");
    assert!(
        views.full_4k <= views.desktop + crate::gui::theme::L,
        "spare space comes last"
    );
}

#[test]
fn a_new_note_keeps_its_place_and_its_undo() {
    let mut shell = Shell::sized("lookup-new", Seed::Campaign, 960., 1080.);
    let folder = shell.campaign().path;
    let moor = shell.world_entry("Places/Moor.md", "location", "");
    shell.reload_index(None);
    shell.press("ctrl-k");
    shell.expect_index();
    let name = "Zzyzx Qwerty of the Long Grey Marches";
    shell.type_text(name);
    shell.press("enter");
    shell.expect_words(&format!("No entries or notes match “{name}”."));
    for action in [
        format!("New NPC “{name}”"),
        format!("New location “{name}”"),
    ] {
        shell.expect_unclipped(&action);
    }
    shell.capture("lookup-new__02-long-name__960x1080");
    let template = folder.join("Sessions/Templates/Faction.md");
    outside::create(&template, [0xff]).unwrap();
    shell.choose_menu("Create by type", "Another type…");
    shell.insert_text("Faction");
    shell.press("enter");
    shell.expect_contains("Faction.md as text.");
    assert!(!folder.join(format!("Factions/{name}.md")).exists());
    std::fs::write(&template, "## Allies\n").unwrap();
    shell.focus_window_again();
    assert!(!shell.has_text(|line| line.contains("Faction.md as text.")));
    assert!(shell.read_app(|app| app.lookup.here.create_error.is_none()));
    shell.expect_unclipped(&format!("New NPC “{name}”"));
    for query in ["frightened", "type:npc Zzyzx Qwerty"] {
        shell.replace_in(SEARCH_NAME, query);
        shell.expect_no_target("id:lookup-new-0", query);
    }
    // Beside results, the last line of the list offers the note.
    shell.replace_in(SEARCH_NAME, "goblin w");
    shell.expect_no_target("id:lookup-new-0", "the form waits for a press");
    shell.click("Create a new note");
    shell.expect_unclipped("New NPC “Goblin w”");
    shell.capture("lookup-new__04-beside-results__960x1080");
    shell.click("Create a new note");
    shell.replace_in(SEARCH_NAME, "Twilight Guild");
    shell.type_in("Place for new note", "Moor");
    shell.press("enter");
    let place = folder.join("Places/Moor.md");
    let words = std::fs::read(&place).unwrap();
    std::fs::remove_file(&place).unwrap();
    shell.reload_index(None);
    assert!(
        shell.shows_text("Moor · Unavailable"),
        "the missing place keeps its name"
    );
    shell.click("id:lookup-new-1");
    assert!(shell.read_app(|app| app.lookup.here.create_error.is_some()));
    std::fs::write(&place, words).unwrap();
    shell.reload_index(None);
    assert!(
        shell.read_app(|app| app.lookup.here.create_error.is_some()),
        "keep unrelated refusals"
    );
    shell.type_in("Place for new note", "Moor");
    shell.press("enter");
    shell.choose_menu("Create by type", "Create organization");
    let guild = std::fs::read_to_string(folder.join("Organizations/Twilight Guild.md")).unwrap();
    assert!(guild.contains("splat_type: organization") && guild.contains("Moor"));

    // Undo of a new note waits for the words that the DM typed in it.
    shell.replace_in(SEARCH_NAME, name);
    shell.click(&format!("New NPC “{name}”"));
    shell.settle();
    let campaign = shell.campaign().id;
    let id = shell.read_app(|app| app.lookup.current_id().unwrap());
    let writing = shell.update(|root, window, cx| root.pages.lookup.jump.writing(window, cx));
    assert_eq!(writing, Some((campaign, id)), "the new NPC takes the caret");
    shell.update_app(|app| {
        let reader = &mut app.world_page.reader;
        reader.open_log((campaign, id), name, "Keep my line", None);
    });
    let path = folder.join(format!("NPCs/{name}.md"));
    let before = std::fs::read(&path).unwrap();
    shell.click(&undo_create(name));
    assert!(path.exists() && shell.read_app(|app| app.world_page.reader.unsaved(id)));
    shell.expect_contains("unsaved changes");
    shell.capture("lookup-new__03-undo-refused__960x1080");
    shell.expect_contains("Open the note in World to add or discard the Log line.");
    shell.expect_contains("Earlier result (Undo failed)");
    assert_eq!(std::fs::read(&path).unwrap(), before);
    shell.update_app(|app| {
        let index = app.lookup.index().unwrap();
        let reader = &mut app.world_page.reader;
        reader.open_item(&index.items[index.position(id).unwrap()]);
        reader.discard_log();
    });
    shell.click(&undo_create(name));
    assert!(!path.exists());
    shell.settle();
    shell.read_app(|app| {
        let form = app
            .world_page
            .held_form()
            .expect("Lookup returned the name to World");
        assert_eq!(form.name, name);
        assert_eq!(form.note_type, "npc");
    });

    // Undo of a saved card needs room for the card. It does not take another NPC's room.
    shell.replace_in(SEARCH_NAME, "goblin");
    shell.click_through(&["Clear", "Generate NPC"]);
    shell.type_in("Place for new note", "Moor");
    shell.press("enter");
    shell.replace_in("NPC name", "Moor Warden");
    shell.replace_in("NPC want", "A boat of my own");
    shell.press("ctrl-s");
    shell.settle();
    let warden = folder.join("NPCs/Moor Warden.md");
    let written = std::fs::read_to_string(&warden).unwrap();
    assert!(written.contains("Places/Moor"));
    let id = shell.read_app(|app| app.lookup.current_id().unwrap());
    let undo = undo_create("Moor Warden");
    shell.update_app(|app| {
        app.lookup.generate();
        app.lookup.edit_generated(|card| card.npc.rename("Boatman"));
        app.lookup.open_id(id);
    });
    for discarded in [false, true] {
        if discarded {
            shell.update_app(|app| app.lookup.discard_generated());
            shell.update_app(|app| app.lookup.open_id(id));
        }
        shell.click(&undo);
        assert_eq!(
            std::fs::read_to_string(&warden).ok().as_ref(),
            Some(&written)
        );
    }
    shell.click("Undo discard of Boatman");
    assert_eq!(held(&mut shell).name, "Boatman");
    shell.click("id:lookup-save-npc");
    shell.update_app(|app| app.lookup.open_id(id));
    shell.click(&undo);
    assert!(!warden.exists());
    assert_eq!(held(&mut shell).attributes[2], "A boat of my own");
    let place = shell.read_app(|app| {
        let index = app.lookup.index()?;
        app.lookup.generated_card()?.place.as_ref()?.id(&index)
    });
    assert_eq!(place, Some(moor), "the card has its place again");
}

/// After a crash both cards come back, and a missing place waits for the DM.
#[test]
fn a_missing_place_survives_recovery_until_cleared() {
    const NAME: &str = "lookup-recover-place";
    let mut shell = Shell::sized(NAME, Seed::Campaign, 960., 640.);
    shell.show_page(Page::World);
    shell.world_entry("Places/Moor.md", "location", "");
    shell.reload_index(None);
    shell.click_through(&["New ▾", "Generate NPC"]);
    shell.expect_focus("NPC name");
    shell.type_in("Place for new note", "Moor");
    shell.press("enter");
    shell.replace_in("NPC name", "The ferryman");
    shell.show_page(Page::Sessions);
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
    shell.show_page(Page::World);
    shell.reload_index(None);
    shell.update_and_notify(|root| root.app.world_page.open_held());
    for label in ["World", "Lookup"] {
        if label == "Lookup" {
            shell.show_page(Page::Sessions);
            shell.click("Lookup");
            shell.update_and_notify(|root| root.app.lookup.show_generated());
        }
        assert!(shell.has_text(|text| text.contains("Moor") && text.contains("Unavailable")));
        shell.click_through(&["Save NPC", "Place for new note"]);
        shell.capture(&format!("lookup-recover-place__{label}__960x640"));
        if label == "World" {
            shell.click(Query::child("world-new-place", "removal", "Clear place"));
        } else {
            shell.click("Clear place");
        }
        shell.click("Save NPC");
        let held = shell.read_app(|app| match label {
            "World" => app.world_page.held_npc().is_some(),
            _ => app.lookup.generated().is_some(),
        });
        assert!(!held, "{label} saves the card after Clear");
    }
}

fn joined(shell: &mut Shell, name: &str) -> Vec<Option<i64>> {
    shell.read_app(|app| {
        let people = app.encounters.run().unwrap().state().participants.iter();
        let people = people.filter(|p| p.name == name);
        people.map(|p| p.initiative).collect()
    })
}

#[test]
fn same_named_creatures_in_lookup_act_on_the_file_of_the_row() {
    use crate::gui::pages::run::tests::{HOUND_ATTACKS, hounds};

    let mut shell = Shell::new("lookup-hounds", Seed::Campaign);
    let ids = hounds(&mut shell, "  initiative: {value: 2}\n");
    shell.reload_index(None);
    open_saved(&mut shell, crate::fixtures::RUN);
    shell.screen_reader();
    shell.press("ctrl-k");
    shell.type_text("Twin Hound");
    let choices = shell
        .read_app(|app| [0, 1].map(|row| app.lookup.result_row(row).unwrap().file.unwrap().id));
    assert_ne!(choices[0], choices[1]);
    let check = |shell: &mut Shell| {
        for n in 0..2 {
            let file = format!("Twin Hound {n}.md");
            let row = shell.target_starting(&format!("Twin Hound · {file} · "));
            shell.accessible("ListBoxOption", &row);
            let area = shell.expect_unclipped(&row);
            assert!(shell.drawn_in(area).contains(&file));
        }
    };
    check(&mut shell);
    shell.capture_step("lookup-hounds-results");
    assert_eq!(open_file(&mut shell).unwrap().id, choices[0]);
    let pinned = ids.iter().position(|id| *id == choices[1]).unwrap();
    let file = format!("Twin Hound {pinned}.md");
    let title = format!("Twin Hound · {file}");
    shell.right_click("id:lookup-result-1");
    shell.accessible("MenuItem", &format!("Pin to DM screen…. {file}"));
    shell.click(Query::menu("Pin to DM screen…"));
    shell.expect_words(&format!("Pin “{title}” to"));
    for col in [4, 7] {
        let action = format!("New tile at column {col}, row 8");
        let label = format!("bottom column {col}");
        let button = shell.expect_unclipped(&action);
        assert!(
            shell.drawn_in(button).contains(&label),
            "the free place names column {col}"
        );
        shell.click(&action);
        shell.expect_words(&format!("New tile, {label}"));
    }
    shell.click("Add tab to Lookup");
    assert_eq!(
        shell.accessible("Button", "Add tab to Lookup")["description"],
        title
    );
    shell.capture_step("lookup-hounds-pin");
    shell.press("enter");
    shell.expect_contains(&format!("Pinned “{title}”"));
    shell.click(&format!("Undo pin “{title}” in Table, column 9, row 4"));
    assert_eq!(open_file(&mut shell).unwrap().id, choices[0]);
    shell.right_click("id:lookup-result-1");
    assert_eq!(open_file(&mut shell).unwrap().id, choices[0]);
    shell.click(Query::menu("Add to fight"));
    shell.read_run(|run| {
        let mut hounds = run
            .state()
            .participants
            .iter()
            .filter(|p| ids.contains(&p.definition.id));
        let added = &hounds.next().unwrap().definition;
        assert_eq!(added.id, choices[1]);
        let at = ids.iter().position(|id| *id == added.id).unwrap();
        assert!(added.body.contains(HOUND_ATTACKS[at]));
        assert!(hounds.next().is_none());
        assert_eq!(run.undo_label(), format!("Undo: add {title}"));
        assert!(
            run.state()
                .log
                .last()
                .unwrap()
                .starts_with(&format!("{title} joins "))
        );
    });
    for (at, id) in choices.into_iter().enumerate() {
        shell.press("ctrl-k");
        shell.replace_in(SEARCH_NAME, "Twin Hound");
        shell.click(&format!("id:lookup-result-{at}"));
        assert_eq!(open_file(&mut shell).unwrap().id, id);
    }
    shell.press("ctrl-k backspace down");
    let first = ids.iter().position(|id| *id == choices[0]).unwrap();
    let row = shell.target_starting(&format!("Twin Hound · Twin Hound {first}.md · "));
    shell.accessible("ListBoxOption", &row);
    shell.press("ctrl-k");
    shell.type_text("Moonbeam");
    shell.press("enter ctrl-k backspace down");
    shell.expect_unclipped("Hide recent");
    check(&mut shell);
    shell.capture_step("lookup-hounds-recent");
}

// Leave the form at its original size for the rest of the interaction.
const STAT_BLOCK_SIZES: [(f32, f32); 6] = [
    (960., 640.),
    (960., 1080.),
    (1920., 1080.),
    (1920., 2160.),
    (3840., 2160.),
    (1200., 800.),
];

/// Lookup edits an NPC beside a fight as World does. A field change saves the typed text first,
/// so its Undo keeps that text.
#[test]
fn npc_in_lookup() {
    let mut shell = Shell::new("npc-in-lookup", Seed::Campaign);
    shell.expect_index();
    let guard = shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        index.items[index.creatures_matching("Guard", &[]).get(0).unwrap()]
            .entry
            .id
    });
    let place = shell.world_entry("Locations/Watch House.md", "location", "");
    shell.world_entry("Locations/North Gate.md", "location", "");
    let fields = format!("  creature: {{id: {guard}}}\n  in: {{id: {place}}}\n");
    let rook = shell.world_entry("NPCs/Rook Ambry.md", "npc", &fields);
    shell.world_entry("NPCs/Tam Rook.md", "npc", "");
    // A package's entry at the same path is another note.
    let twin = shell.read_app(|app| app.campaigns.modules()[0].path.join("NPCs/Rook Ambry.md"));
    outside::create(&twin, crate::library::note_text("Pack Rook", "rule", None)).unwrap();
    shell.world_entry("NPCs/Mill Warden.md", "npc", "");
    shell.reload_index(None);
    // A fight starts from the words of the note only where it has a stat block to fight with.
    for (name, button) in [("Mill Warden", false), ("Rook Ambry", true)] {
        shell.press("ctrl-k");
        shell.replace_in(SEARCH_NAME, name);
        shell.expect_entry(name, "the note");
        let id = "id:lookup-world-start-fight";
        assert_eq!(shell.has_target(id), button, "{name}");
        shell.click("id:lookup-world-file-more");
        let menu = Query::menu("Start fight").starting().is_some();
        assert_ne!(menu, button, "{name}: one place");
        shell.press("escape");
    }
    shell.update_and_notify(|root| root.app.lookup.close());
    open_saved(&mut shell, crate::fixtures::RUN);
    shell.press("ctrl-k");
    shell.replace_in(SEARCH_NAME, "Rook Ambry");
    for name in ["Guard", "Watch House", "Add to Log", "File and source"] {
        shell.expect_bounds(name, "a part of the NPC");
    }
    shell.capture("npc-in-lookup__01-npc-with-stat-block-and-place__1200x800");
    let changes = [
        "Change type",
        "Change Place",
        "Change Stat block",
        "Add field",
        "Done",
    ];
    // The keys alone reach the fields, and each way out ends on the menu that opened them.
    shell.tab_into("id:lookup-world-file-more", 30);
    shell.expect_focus("id:lookup-world-file-more");
    let ways = ["enter", "escape", "ctrl-s"].map(|out| (out, false));
    for (out, choices) in ways.into_iter().chain([("ctrl-s", true)]) {
        for name in changes {
            shell.expect_no_target(name, "the values are only read");
        }
        shell.press("enter");
        shell.expect_unclipped(Query::menu("Edit fields"));
        shell.press("enter");
        for name in changes {
            shell.expect_bounds(name, "a field of the NPC");
        }
        shell.tab_into("Done", 30);
        shell.expect_focus("Done");
        if choices {
            // A link to several notes shows its choices over the fields.
            shell.update_and_notify(|root| {
                let lookup = &mut root.app.lookup;
                let index = lookup.index().unwrap();
                let files = [0, 1].map(|at| crate::lookup::NoteFile::of(&index.items[at].entry));
                lookup.reader.choose_link(&index, &files, "Rook", None);
            });
            shell.expect_contains("Choose one.");
        }
        shell.press(out);
        let more = shell.bounds("id:lookup-world-file-more");
        let now = crate::gui::kit::probe::focused().map(|(at, _)| at);
        assert_eq!(now, more, "{out}");
        assert!(shell.lookup_open(), "{out}");
    }
    shell.press("escape");
    assert!(shell.read_app(|app| app.lookup.reader.link_choices().is_empty()));
    assert!(shell.lookup_open(), "Escape closes the choices first");
    shell.click("Add Rook Ambry to the fight");
    assert_eq!(
        joined(&mut shell, "Rook Ambry").len(),
        1,
        "one press adds the known stat block"
    );
    for link in ["Guard", "Watch House"] {
        shell.click(link);
        assert_eq!(shell.lookup_entry_name().as_deref(), Some(link));
        if link == "Watch House" {
            let recent = shell.read_app(|app| app.lookup.recent());
            let names: Vec<_> = recent.iter().take(2).map(|row| row.1.as_str()).collect();
            assert_eq!(names, ["Rook Ambry", "Guard"]);
        }
        shell.press("alt-left");
        shell.expect_entry("Rook Ambry", "Alt+Left after a link is Lookup's");
    }
    shell.click("Guard");
    shell.press("ctrl-k enter");
    shell.expect_entry("Rook Ambry", "Enter opens the match of the kept words");
    // The menu of a row has the acts of its entry.
    let fighters = |shell: &mut Shell| shell.read_run(|run| run.state().participants.len());
    shell.press("ctrl-k");
    shell.type_text("Goblin Warrior");
    let before = fighters(&mut shell);
    shell.right_click("id:lookup-result-0");
    shell.expect_unclipped(Query::menu("Pin to DM screen…"));
    shell.capture("npc-in-lookup__05-row-menu-in-a-fight__1200x800");
    shell.click(Query::menu("Add to fight"));
    assert_eq!(fighters(&mut shell), before + 1);
    // It makes the choice of the reader: a person is in the fight one time, and one with no stat
    // block opens the form.
    shell.press("ctrl-k");
    shell.type_text("Rook");
    let row = |shell: &mut Shell, name: &str| {
        let row = shell.read_app(|app| rows(&app.lookup).iter().position(|row| row.title == name));
        format!("id:lookup-result-{}", row.expect(name))
    };
    let person = row(&mut shell, "Rook Ambry");
    shell.right_click(&person);
    shell.expect_unclipped(Query::menu("Copy link"));
    assert_eq!(Query::menu("Add to fight").starting(), None);
    shell.press("escape");
    let person = row(&mut shell, "Tam Rook");
    shell.screen_reader();
    shell.resize(960., 640.);
    shell.right_click(&person);
    shell.click(Query::menu("Add to fight…"));
    assert!(!shell.read_app(|app| app.lookup.results_shown()));
    shell.expect_words("Add Tam Rook to the fight");
    let mut named = Vec::new();
    let [small, narrow, desktop, tall, full, default] = STAT_BLOCK_SIZES.map(|(width, height)| {
        shell.resize(width, height);
        shell.expect_focus("Find a stat block");
        let search = shell.expect_unclipped("Find a stat block");
        let choice = shell.expect_unclipped("Stat block");
        if height == 640. {
            assert!(search.bottom() < choice.top());
        } else {
            assert!(search.top() > choice.bottom());
        }
        shell.capture_step("npc-in-lookup__06-form-from-the-row-menu");
        named.push(shell.drawn_words().into_iter().any(|(text, at)| {
            text == "Stat block for Tam Rook"
                && at.bottom() <= search.top()
                && at.top() >= gpui::px(0.)
        }));
        (
            search.size.width,
            shell.expect_unclipped("Stat block choices").size.height,
        )
    });
    assert!(small.0 < default.0 && default.0 < desktop.0);
    assert!(small.1 < narrow.1 && default.1 < desktop.1 && desktop.1 < tall.1);
    assert!(desktop.1 < full.1);
    assert_eq!(
        named, [true; 6],
        "the picker names the person above the search"
    );
    shell.type_text("Guard");
    shell.expect_words("Stat block for Tam Rook");
    assert_eq!(shell.lookup_query(), "Rook");
    shell.expect_entry(
        "Tam Rook",
        "typing in the stat block picker keeps the person",
    );
    shell.press("escape");
    shell.expect_focus("Find a stat block");
    assert_eq!(shell.lookup_query(), "Rook");
    shell.press("escape");
    shell.expect_focus("Stat block");
    shell.press("escape");
    assert!(shell.lookup_open());
    shell.expect_entry("Tam Rook", "Escape returns to the reader");
    expect_document(&mut shell, "Tam Rook");
    shell.expect_no_target("Stat block", "Escape closed the form");
    shell.click("Add Tam Rook to the fight");
    shell.expect_focus("Find a stat block");
    shell.press("escape");
    shell.click("Cancel");
    // Two files of one creature have other HP. No fight takes one of them by chance.
    let (wolf, first) = conflict_wolf(&mut shell);
    let wolves = |shell: &mut Shell| {
        shell.read_run(|run| {
            let all = run.state().participants.iter();
            let all = all.filter(|one| one.name.starts_with("Ash Wolf"));
            all.map(|one| one.max_hp).collect::<Vec<_>>()
        })
    };
    let before = wolves(&mut shell);
    shell.press("ctrl-k");
    shell.type_text("Ash Wolf");
    const WHY: &str = "Several files have the id of Ash Wolf: ";
    for at in 0..2 {
        let title = shell.read_app(|app| app.lookup.result_row(at).unwrap().title);
        assert_eq!(title, "Ash Wolf");
        shell.right_click(&format!("id:lookup-result-{at}"));
        assert!(shell.has_text(|text| text.starts_with(WHY)), "file {at}");
        shell.click(Query::menu("Add to fight"));
        shell.press("escape");
    }
    shell.click("Add Ash Wolf to the fight");
    let refused = shell.update_app(|app| {
        let (index, npc) = (app.lookup.index().unwrap(), false);
        let (entry, stat_block) = (wolf, wolf);
        let add = crate::world::AddToFight {
            entry,
            stat_block,
            npc,
        };
        app.add_from_reader(&index, &add).unwrap_err()
    });
    for file in ["Ash Wolf.md", "Ash Wolf (conflict).md"] {
        assert!(
            refused.starts_with(WHY) && refused.contains(file),
            "{refused}"
        );
    }
    assert_eq!(wolves(&mut shell), before);
    // The file that stays gives its own HP.
    std::fs::remove_file(first).unwrap();
    shell.reload_index(None);
    let fight = |shell: &mut Shell| shell.read_run(|run| (run.step_count(), run.log_len()));
    let earlier = fight(&mut shell);
    shell.click("Add Ash Wolf to the fight");
    let after = wolves(&mut shell);
    assert_eq!(after.len(), before.len() + 1);
    assert!(after.contains(&Some(90)) && !before.contains(&Some(90)));
    let added = fight(&mut shell);
    assert_eq!(added.0, earlier.0 + 1, "adding the wolf can be undone");
    // A control that goes away leaves the keyboard in Lookup. No key runs the fight behind it.
    shell.press("ctrl-k");
    shell.type_text("dragon");
    let first = shell.lookup_entry_name();
    shell.click("id:lookup-show-all");
    shell.press("down");
    assert_ne!(shell.lookup_entry_name(), first, "Down goes on in the list");
    shell.press("ctrl-k");
    shell.type_text("Rook Ambry");
    shell.press("tab tab enter");
    shell.expect_unclipped(Query::menu("Type"));
    shell.press("ctrl-z");
    assert_eq!(
        shell.lookup_query(),
        "Rook Ambry",
        "the menu keeps the search"
    );
    assert_eq!(fight(&mut shell), added);
    assert_eq!(wolves(&mut shell), after);
    shell.press("escape");
    shell.expect_focus("Filter the results");
    shell.click("Close Lookup");
    shell.press("ctrl-z");
    assert_eq!(wolves(&mut shell), before, "Undo back in the fight");
    assert_eq!(fight(&mut shell), earlier);
    shell.press("ctrl-k");
    shell.type_text("Rook Ambry");
    shell.click("Text");
    shell.press("ctrl-end enter");
    shell.type_text("Owes Nell a favour.");
    shell.edit_fields();
    shell.type_in("Change Place", "North");
    shell.capture("npc-in-lookup__04-place-picker-in-lookup__1200x800");
    shell.click("North Gate");
    let path = shell.campaign().path.join("NPCs/Rook Ambry.md");
    let read = || std::fs::read_to_string(&path).unwrap();
    let saved = read();
    assert!(
        saved.contains("Owes Nell a favour.") && saved.contains("North Gate"),
        "{saved}"
    );
    let undo = "Undo change to Place";
    shell.expect_bounds(undo, "the result is on its own note");
    shell.replace_in(SEARCH_NAME, "Pack Rook");
    assert_eq!(shell.lookup_entry_name().as_deref(), Some("Pack Rook"));
    shell.expect_no_target(undo, "the package's entry has no Undo of Rook's");
    shell.replace_in(SEARCH_NAME, "Rook Ambry");
    shell.expect_no_target(undo, "returning does not replay the message");
    shell.click_through(&["Recent actions", undo]);
    let undone = read();
    assert!(
        !undone.contains("North Gate") && undone.contains("Owes Nell a favour"),
        "{undone}"
    );
    // Ctrl+S saves the text that has the keyboard. World shows another note with typed words.
    shell.press("escape");
    shell.show_page(Page::World);
    shell.update_app(|app| app.world_page.press_note(place));
    shell.click("Text");
    shell.press("ctrl-end");
    shell.type_text(" The lamps stay lit.");
    shell.press("ctrl-k");
    shell.type_text("Rook Ambry");
    shell.click(Query::under(
        ("lookup-entry", rook.as_u128() as u64),
        "Text",
    ));
    shell.press("ctrl-end");
    shell.type_text(" Sleeps at the gate.");
    shell.press("ctrl-s");
    assert!(read().contains("Sleeps at the gate."));
    let house = shell.campaign().path.join("Locations/Watch House.md");
    assert!(
        !std::fs::read_to_string(house)
            .unwrap()
            .contains("The lamps stay lit.")
    );
    let campaign = shell.campaign().id;
    let texts = shell.read_app(|app| app.world_page.reader.texts().clone());
    assert!(texts.unsaved(campaign) > 0);
}

#[test]
fn an_npcs_stat_block_keeps_the_chosen_file_in_world_and_lookup() {
    use crate::gui::pages::run::tests::{HOUND_ATTACKS, hounds};

    let mut shell = Shell::new("npc-hounds", Seed::Campaign);
    let ids = hounds(&mut shell, "  initiative: {value: 2}\n");
    let mill = shell.world_entry("NPCs/Mill Warden.md", "npc", "");
    let bridge = shell.world_entry("NPCs/Bridge Warden.md", "npc", "");
    open_saved(&mut shell, crate::fixtures::RUN);
    shell.show_page(Page::World);
    shell.open_note(mill);
    shell.screen_reader();
    let pick = |shell: &mut Shell, n| {
        shell.type_text("Twin Hound");
        shell.capture_step(&format!("npc-hounds-choices-{n}"));
        for at in 0..2 {
            let file = format!("Twin Hound {at}.md");
            let label = format!("Twin Hound · {file}");
            shell.accessible("ListBoxOption", &label);
            let area = shell.expect_unclipped(Query::from(&label).role(gpui::Role::ListBoxOption));
            assert!(shell.drawn_in(area).contains(&file));
        }
        let choice = format!("Twin Hound · Twin Hound {n}.md");
        shell.click(Query::from(&choice).role(gpui::Role::ListBoxOption));
        choice
    };
    shell.choose_menu("Add field", "Stat block");
    let [small, narrow, desktop, tall, full, default] = STAT_BLOCK_SIZES.map(|(width, height)| {
        shell.resize(width, height);
        shell.expect_focus("Find a stat block");
        shell.expect_unclipped("Find a stat block");
        shell.capture_step("npc-hounds-edit-stat-block");
        shell.expect_unclipped("Stat block choices").size.height
    });
    assert!(small < narrow && default < desktop && desktop < tall);
    assert!(desktop < full);
    let first = pick(&mut shell, 0);
    shell.reload_index(Some(mill));
    shell.accessible("Link", &first);
    shell.expect_contains(&format!("Set Stat block to “{first}”."));
    shell.click("Add Mill Warden to the fight");
    shell.press("ctrl-k");
    shell.replace_in(SEARCH_NAME, "Bridge Warden");
    shell.click("Add Bridge Warden to the fight");
    shell.expect_focus("Find a stat block");
    let second = pick(&mut shell, 1);
    let field = shell.expect_unclipped("Stat block");
    assert!(shell.drawn_in(field).contains("Twin Hound 1.md"));
    shell.capture_step("npc-hounds-chosen");
    shell.type_in("Initiative", "19");
    shell.press("enter");
    shell.settle();
    shell.read_run(|run| {
        for (at, name) in ["Mill Warden", "Bridge Warden"].into_iter().enumerate() {
            let npc = run
                .state()
                .participants
                .iter()
                .find(|p| p.name == name)
                .unwrap();
            assert_eq!(npc.definition.id, ids[at]);
            assert!(npc.definition.body.contains(HOUND_ATTACKS[at]));
        }
    });
    shell.reload_index(Some(bridge));
    shell.accessible("Link", &second);
    shell.click(Query::link(&second));
    assert_eq!(open_file(&mut shell).unwrap().id, ids[1]);
}

/// The form of a new fighter keeps its stat block and initiative when the note or the run
/// cannot be written.
#[test]
fn an_npc_joins_after_a_refused_save() {
    let mut shell = Shell::new("world-add-to-fight", Seed::Campaign);
    shell.expect_index();
    let path = "NPCs/Mill Warden.md";
    let npc = shell.world_entry(path, "npc", "");
    shell.reload_index(Some(npc));
    open_saved(&mut shell, crate::fixtures::RUN);
    shell.show_page(Page::World);
    shell.update_app(|app| app.world_page.press_note(npc));
    shell.click("Add Mill Warden to the fight");
    shell.expect_focus("Find a stat block");
    shell.expect_words("Stat block for Mill Warden");
    shell.type_text("Guard");
    shell.press("enter");
    shell.type_in("Initiative", "x");
    shell.press("enter");
    shell.expect_words("Initiative must be a whole number.");
    shell.replace_in("Initiative", "17");
    let note = shell.campaign().path.join(path);
    let outside = "An outside change.\n";
    std::fs::write(&note, outside).unwrap();
    shell.press("enter");
    shell.expect_contains("To add without saving");
    shell.click("Save this as their stat block");
    let run = shell.read_app(|app| app.encounters.run().unwrap().path().unwrap().to_owned());
    let original = std::fs::read(&run).unwrap();
    std::fs::write(&run, b"outside").unwrap();
    for (file, count) in [(&b"outside"[..], 0), (&original, 1)] {
        std::fs::write(&run, file).unwrap();
        shell.click("Initiative");
        shell.press("enter");
        shell.settle();
        assert_eq!(joined(&mut shell, "Mill Warden"), vec![Some(17); count]);
        assert_eq!(
            shell.has_text(|words| words.contains("changed on disk")),
            count == 0
        );
    }
    assert_eq!(std::fs::read_to_string(&note).unwrap(), outside);

    // In Lookup the note is saved first. The form stays for the run, with one save less.
    let path = "NPCs/Bridge Warden.md";
    let npc = shell.world_entry(path, "npc", "");
    shell.reload_index(Some(npc));
    shell.show_page(Page::World);
    shell.press("ctrl-k");
    shell.type_text("Bridge Warden");
    shell.click("Add Bridge Warden to the fight");
    shell.expect_focus("Find a stat block");
    shell.type_text("Guard");
    shell.press("enter");
    shell.type_in("Initiative", "19");
    let original = std::fs::read(&run).unwrap();
    std::fs::write(&run, b"outside").unwrap();
    shell.press("enter");
    shell.settle();
    let name = run.file_name().unwrap().to_string_lossy();
    let why = format!("{name} changed on disk. Choose how to keep this fight.");
    shell.expect_words(&format!(
        "Bridge Warden was not added to Bridge Ambush. {why}"
    ));
    shell.capture("world-add-to-fight__01-refused-in-lookup__1200x800");
    let note = shell.campaign().path.join(path);
    let linked = std::fs::read_to_string(&note).unwrap();
    assert!(linked.contains("splat_stat_block"), "{linked}");
    assert_eq!(joined(&mut shell, "Bridge Warden"), []);
    std::fs::write(&run, &original).unwrap();
    shell.click("Initiative");
    shell.press("enter");
    shell.settle();
    assert_eq!(joined(&mut shell, "Bridge Warden"), [Some(19)]);
    assert_eq!(std::fs::read_to_string(&note).unwrap(), linked);
}

pub(crate) fn read(shell: &mut Shell, name: &str) {
    let id = shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        let mut items = index.items.iter();
        let item = items.find(|item| item.entry.name == name).expect(name);
        item.entry.id
    });
    shell.update_app(|app| {
        app.lookup.open_id(id);
        app.lookup.focus_search = crate::lookup::SearchFocus::Reader;
    });
    shell.settle();
    assert_eq!(shell.lookup_entry_name().as_deref(), Some(name));
}

/// Each kind of entry prints its facts as the book does, and each result has two lines.
fn entry_looks(shell: &mut Shell) -> usize {
    use crate::gui::pages::reader::tests::rest_pointer;
    for (point, name, facts) in [
        (
            "LOOKUP-03-armor",
            "Breastplate",
            &["Medium Armor", "14 + Dex (max 2)", "20 lb", "400 GP"][..],
        ),
        ("LOOKUP-03-weapon", "Longsword", &["Slashing", "Sap"]),
        (
            "LOOKUP-08-EYE-15-spell",
            "Charm Person",
            &["Level 1 Enchantment", "30 feet", "1 hour"],
        ),
        ("LOOKUP-25-class-table", "Wizard", &["Core Wizard Traits"]),
    ] {
        read(shell, name);
        shell.capture_step(&format!("lookup-looks__{point}"));
        for fact in facts {
            assert!(shell.has_text(|text| text.contains(fact)), "{name}: {fact}");
        }
        assert!(!shell.has_text(|text| text == "Stackable"), "{name}");
    }
    // The traits have no headings, so no empty row stands below their title.
    let table = ["Core Wizard Traits", "Primary Ability"];
    let [title, first] = table.map(|text| shell.expect_text(text.into()));
    assert!(
        first.top() - title.bottom() < MIN_TARGET,
        "{title:?} {first:?}"
    );
    // Each level in the Wizard table has one proficiency bonus.
    let levels = shell
        .visible_words()
        .filter(|word| matches!(word.as_str(), "+2" | "+3" | "+4" | "+5" | "+6"))
        .count();
    if shell.size() == gpui::size(gpui::px(1200.), gpui::px(800.)) {
        let column = shell.update(|root, _, _| {
            let id = root.app.lookup.current_id().unwrap();
            root.pages.lookup.jump.scroll(id)
        });
        crate::gui::pages::reader::tests::drag_table(shell, &column, "Level 9 Slots");
        shell.capture_step("lookup-wizard-last-column");
    }
    // The actions start at the edge of the title, and the picture stays clear of the scroll bar.
    let art = tempfile::tempdir().unwrap();
    let picture = image::DynamicImage::new_rgb8(4, 4);
    picture.save(art.path().join("dragon.png")).unwrap();
    let types = r#"{"splat_art":1,"creature_types":{"dragon":"dragon.png"}}"#;
    let file = art.path().join(splat::content::art::ART_FILE);
    std::fs::write(file, format!("```json\n{types}\n```\n")).unwrap();
    let index = splat::content::art::ArtIndex::load([art.path()]);
    shell.update_and_notify(|root| crate::art::use_index(&root.ctx, index.into()));
    read(shell, "Adult Black Dragon");
    let title = shell.expect_text("Adult Black Dragon".into());
    let picture = shell.expect_bounds("Adult Black Dragon", "the picture");
    let column = shell.update(|root, _, _| {
        let id = root.app.lookup.current_id().unwrap();
        root.pages.lookup.jump.scroll(id).bounds()
    });
    assert!(
        picture.right() + S + SCROLL_BAR_WIDTH <= column.right(),
        "{picture:?} {column:?}"
    );
    shell.expect_bounds("Start a fight with Adult Black Dragon", "the first action");
    // A wider column has room for the actions beside the title.
    if column.size.width < gpui::px(480.) {
        let label = shell.expect_bounds("label:Start fight", "the words of the action");
        assert!(label.top() >= title.bottom(), "{label:?} {title:?}");
        assert_eq!(label.left() - ICON_SLOT, title.left(), "its icon");
    }
    // The hint of an action leaves its name and its rule in view.
    let pointer = shell.scroll_into_view("Rend");
    let tile = shell.expect_bounds("Rend", "an action");
    rest_pointer(shell, pointer);
    shell.wait(std::time::Duration::from_millis(600));
    shell.capture_step("lookup-looks__LOOKUP-26-hint");
    let hint = shell.text_bounds(|text| {
        text.contains("Right-click or press Shift+F10 for advantage or disadvantage.")
    });
    assert!(hint.expect("the hint").bottom() <= tile.top());
    shell.press("ctrl-k");
    shell.type_text("shield");
    shell.capture_step("lookup-looks__LOOKUP-16-24-30-results");
    assert!(!shell.has_text(|text| text.contains("stealth_disadvantage")));
    let texts = shell.texts();
    for row in 0..5 {
        let at = shell.expect_bounds(&format!("id:lookup-result-{row}"), "a result");
        let inside = texts.iter().filter(|(_, text)| at.contains(&text.center()));
        let (above, below): (Vec<_>, Vec<_>) =
            inside.partition(|(_, text)| text.top() < at.center().y);
        let [(second, _)] = below[..] else {
            panic!("row {row} has its second line: {below:?}");
        };
        // A screen reader says both lines, each one time.
        let first: String = above.iter().map(|(words, _)| words.as_str()).collect();
        shell.expect_target(&format!("{first} · {second}"), "the name of the row");
    }
    for (words, shown) in [
        ("stealth_disadvantage false", false),
        ("14 + dex (max 2)", true),
    ] {
        shell.replace_in(SEARCH_NAME, words);
        let count = shell.read_app(|app| app.lookup.match_count());
        assert_eq!(count > 0, shown, "{words}: {count}");
    }
    shell.press("escape");
    levels
}

/// An action prints the paragraph of its note: the links in it open what they name, and a numbered
/// action keeps its number.
#[test]
fn an_action_keeps_the_links_and_the_number_of_its_note() {
    let mut shell = Shell::sized("lookup-action-words", Seed::Campaign, 1200., 800.);
    let wolf = uuid::Uuid::from_u128(0x1ce);
    let actions = "## Actions\n\nBite. *Melee Attack Roll:* +4, reach 5 ft. *Hit:* 7 (2d4 + 2) Piercing damage. See [[./ice_wolf|the wolf]].\n\n1. **Frost Ray.** *Dexterity Saving Throw:* DC 13. *Failure:* 9 (2d8) Cold damage.\n";
    let handler = uuid::Uuid::from_u128(0x1cf);
    for (file, id, name, body) in [
        ("Creatures/ice_wolf.md", wolf, "Ice Wolf", ""),
        (
            "Creatures/Wolf Handler.md",
            handler,
            "Wolf Handler",
            actions,
        ),
    ] {
        let fields = format!(
            "splat_id: {id}\nsplat_kind: creature\nsplat_name: {name}\nsplat_creature: {{size: medium, type: beast}}\nsplat_stats: {{max_hp: {{value: 22}}, armor_class: {{value: 13}}}}\n"
        );
        let body = format!("\n# {name}\n\n{body}");
        let note = splat::content::formats::fixture(file, &fields, &body).unwrap();
        let path = shell.campaign().path.join(file);
        outside::create(&path, note.as_bytes()).unwrap();
    }
    shell.show_page(Page::Sessions);
    shell.press("ctrl-k");
    shell.reload_index(None);
    read(&mut shell, "Wolf Handler");
    shell.click("the wolf");
    let shown = shell.read_app(|app| app.lookup.current_id());
    assert_eq!(shown, Some(wolf), "the link opens the note that it names");
    read(&mut shell, "Wolf Handler");
    shell.expect_words("1. Frost Ray");
}

/// A reader prints the whole rule of each action, with the numbers as rolls. A party member is
/// the sheet with its present HP, never the words of the copy.
#[test]
fn whole_rules_and_party_member_layout() {
    // Words that only one rule of the dragon has.
    const RULES: [&str; 5] = [
        "reach 10 ft.",
        "60-foot-long",
        "within 120 feet",
        "uses Spellcasting to cast Fear",
        "half its Speed",
    ];
    // A rule or a row is whole when its last line is above the foot of the panel.
    let whole = |shell: &mut Shell, at: Option<gpui::Bounds<gpui::Pixels>>| {
        let end = shell.size().height - gpui::px(16.0);
        at.is_some_and(|at| at.bottom() <= end)
    };
    let views = crate::gui::harness::layouts("lookup-rules", Seed::Campaign, |shell| {
        shell.wait_until("the party's sheets", |root| {
            root.app.party.sheet("9100005").is_some() && root.app.party.sheet("9100003").is_some()
        });
        shell.show_page(Page::Sessions);
        shell.press("ctrl-k");
        shell.expect_index();
        read(shell, "Adult Black Dragon");
        shell.capture_step("lookup-rules__01-many-actions");
        let rules = RULES.iter().filter(|words| {
            let rule = shell.unique_text(|text, _| text.contains(*words));
            whole(shell, rule.map(|(_, at)| at))
        });
        let rules = rules.count();
        read(shell, "Archmage");
        shell.capture_step("lookup-rules__02-spellcaster");
        let title = shell.unique_text(|words, _| words == "Archmage");
        let title = title.expect("the title").1.size.height;
        assert!(title < gpui::px(40.), "the title has one line: {title:?}");
        read(shell, "Aboleth");
        shell.press("ctrl-f");
        shell.type_text("grappled");
        assert!(
            shell.has_text(|text| text.contains("the Grappled condition (escape DC 14)")),
            "Find shows the attack that has the word"
        );
        shell.capture_step("lookup-rules__03-find-in-an-action");
        shell.press("escape");
        // A line of facts is one text for Find, and its whole match comes into view.
        let lines = [
            "Senses Darkvision 120 ft.; Passive Perception 20",
            "Skills History +12, Perception +10",
        ];
        let lines = std::collections::BTreeSet::from(lines.map(str::to_owned));
        let (find, scroll) = shell.update(|root, _, _| {
            let id = root.app.lookup.current_id().expect("an open entry");
            let jump = &mut root.pages.lookup.jump;
            (jump.find.clone(), jump.scroll(id))
        });
        let end = gpui::point(gpui::px(0.), -scroll.max_offset().y);
        for from in [gpui::Point::default(), end] {
            scroll.set_offset(from);
            let lost = shell.not_found(&find, &scroll, &lines);
            assert_eq!(lost, Vec::<String>::new(), "from {from:?}");
            shell.expect_words("1 of 1");
        }
        shell.capture_step("lookup-rules__05-find-a-line-of-facts");
        shell.press("escape");

        read(shell, "Kestrel Dunmoor");
        shell.expect_words("HP from the sheet · Sheet last read 3 h ago");
        shell.expect_words("Sheet: Poisoned");
        assert!(
            !shell.has_text(|text| text.starts_with("HP:") || text == "HIT POINTS"),
            "the copy's words stay out"
        );
        shell.capture_step("lookup-rules__04-hero");
        let levels = entry_looks(shell);
        read(shell, "Kestrel Dunmoor");
        let skills = (0..18).filter(|at| {
            let row = shell.bounds(&format!("lookup-skill-row-{at}"));
            whole(shell, row)
        });
        ((rules, skills.count()), levels)
    });
    let levels = views.map(|view| view.1);
    assert!(levels.minimum < levels.narrow && levels.compact < levels.desktop);
    assert!(levels.desktop < levels.tall);
    assert_eq!((levels.tall, levels.full_4k), (20, 20));
    let views = views.map(|view| view.0);
    for (which, small, large) in [
        ("height at 960", &views.minimum, &views.narrow),
        ("height at 1920", &views.desktop, &views.tall),
        ("width at 1080", &views.narrow, &views.desktop),
        ("width at 2160", &views.tall, &views.full_4k),
    ] {
        let more = small.0 <= large.0 && small.1 <= large.1;
        assert!(more, "{which}: {small:?} then {large:?}");
    }
    assert!(views.desktop.0 < views.tall.0, "height shows more rules");
    assert!(views.narrow.1 < views.desktop.1, "width shows more skills");
    assert_eq!((views.tall, views.full_4k), ((5, 18), (5, 18)));
}
