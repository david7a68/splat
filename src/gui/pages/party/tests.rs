//! Party: screenshots of the `party`, `party-bar-crowded` and `empty` scenarios' main
//! states, and the page's flows (choose a member, change the sheet's page, open an entry).
use crate::Page;
use crate::fixtures::Seed;
use crate::gui::harness::Shell;
use crate::gui::harness::pointer;
use gpui::{IntoElement, Styled, px};

pub(crate) fn tab_to_entry(shell: &mut Shell, name: &str) {
    use crate::gui::kit::probe;
    shell.expect_bounds(name, "the sheet has this entry");
    let (bounds, view) = (0..24)
        .find_map(|_| {
            shell.press("tab");
            probe::focused().filter(|(focus, _)| Some(*focus) == probe::find(name))
        })
        .unwrap_or_else(|| panic!("Tab must reach {name}"));
    assert_eq!(bounds.intersect(&view), bounds, "the entry is visible");
}

fn selected_sheet(root: &crate::gui::SplatRoot) -> crate::rolls::RollSource {
    let party = &root.app.party;
    crate::rolls::RollSource::sheet(party.sheet(party.selected_sheet().unwrap()).unwrap())
}

fn party(name: &str) -> Shell {
    let mut shell = Shell::new(name, Seed::Campaign);
    shell.click("Party");
    assert_eq!(shell.page(), Page::Party);
    // The party's sheets are read in the background.
    shell.wait_until("the party's members and the first sheet", |root| {
        !root.app.party.reader.members.is_empty() && sheet_ready(root)
    });
    shell
}

/// The list and the first sheet; a press on another member opens their sheet; the sheet's
/// tabs change its page; a spell row opens its words.
#[test]
fn list_and_sheet() {
    let mut shell = party("party");
    // The six ability scores break evenly, three across where three tiles fit (not four, which
    // would leave two on a line of their own).
    let ability = |shell: &mut Shell, name: &str| {
        let target = crate::gui::kit::probe::first_name(|target| {
            target.starts_with(&format!("{name} "))
                && target[name.len() + 1..].starts_with(['+', '\u{2212}', '-'])
        })
        .unwrap_or_else(|| panic!("{name}'s score rolls"));
        // The save of the same name comes later; the score's tile is the first.
        let _ = shell;
        crate::gui::kit::probe::find_all(&target)[0].origin
    };
    shell.settle();
    let (strength, constitution, intelligence) = (
        ability(&mut shell, "Strength"),
        ability(&mut shell, "Constitution"),
        ability(&mut shell, "Intelligence"),
    );
    assert!(
        constitution.y == strength.y
            && intelligence.y > strength.y
            && (intelligence.x - strength.x).abs() < px(1.0),
        "three across: Str {strength:?}, Con {constitution:?}, Int {intelligence:?}"
    );
    shell.capture("party__01-list-and-sheet__1200x800");
    let members = shell.read_app(|app| {
        app.party
            .reader
            .members
            .iter()
            .map(|member| member.id.clone())
            .collect::<Vec<_>>()
    });
    shell.click(&format!("id:party-member-{}", members[1]));
    assert_eq!(
        shell.read_app(|app| app.party.reader.selected.clone()),
        Some(members[1].clone())
    );
    shell.capture("party__02-second-character__1200x800");
    // The list's keys (`kit::Keys`): the pressed row has the keyboard's place; Up and Enter
    // open the first member, by id. A member has no row command, so Shift+F10 and a right-click
    // open no menu.
    shell.update(|root, window, cx| {
        let list = root.pages.party.members.focus_handle(cx, true);
        window.focus(&list, cx);
    });
    shell.press("up enter");
    assert_eq!(
        shell.read(|root| root.app.party.reader.selected.clone()),
        Some(members[0].clone()),
        "Up and Enter open the first member"
    );
    // Issue 1119: the compare headings' whole names are their names, and the row the keys reach
    // names each value with its whole name; no hover is needed.
    shell.screen_reader();
    for whole in ["Passive Perception", "Passive Insight", "Spell save DC"] {
        shell.accessible("Label", whole);
        assert!(
            crate::gui::kit::probe::names()
                .iter()
                .any(|name| name == whole),
            "the heading {whole}"
        );
    }
    // Tab reaches each heading, and focus shows its whole name, as hover does: the keys press
    // Tab until the box with the words shows.
    for (word, whole) in [("PP", "Passive Perception"), ("DC", "Spell save DC")] {
        let box_name = format!("party-compare-{word}-words");
        shell.expect_no_target(&box_name, &format!("{whole}: no box before focus"));
        let mut presses = 0;
        while shell.bounds(&box_name).is_none() && presses < 80 {
            shell.press("tab");
            presses += 1;
        }
        let shown = shell.bounds(&box_name).expect("focus shows the whole name");
        let heading = shell.bounds(&format!("party-compare-{word}")).unwrap();
        assert!(shown.top() >= heading.bottom(), "{whole} under its heading");
        assert!(
            shell
                .texts()
                .iter()
                .any(|(words, at)| words == whole && shown.contains(&at.center())),
            "the box says {whole}"
        );
        if word == "PP" {
            shell.capture("party__03-heading-focused__1200x800");
        }
    }
    let first = shell.read_app(|app| app.party.reader.members[0].name.clone());
    let row = crate::gui::kit::probe::names()
        .into_iter()
        .find(|name| name.starts_with(&format!("{first} · ")))
        .expect("the first member's row");
    assert!(
        row.contains(" · Passive Perception ") && row.contains(" · Passive Insight "),
        "the row's whole names: {row}"
    );
    shell.press("shift-f10");
    assert!(
        !shell.update(|_, window, cx| crate::gui::kit::menu::any_open(window, cx)),
        "no row menu"
    );
    shell.right_click(&format!("id:party-member-{}", members[1]));
    assert!(!shell.update(|_, window, cx| crate::gui::kit::menu::any_open(window, cx)));
    shell.click(&format!("id:party-member-{}", members[1]));
    for (tab, page, step) in [
        ("Actions", 1, "04-page-actions"),
        ("Spells", 2, "05-page-spells"),
        ("Equipment", 3, "06-page-equipment"),
        ("Features", 4, "07-page-features"),
        ("Background", 5, "08-page-background"),
    ] {
        if !shell.has_target(tab) {
            shell.click_starting("More sheet pages");
        }
        shell.click(tab);
        assert_eq!(shell.read(|root| root.pages.party.page), page, "{tab}");
        shell.capture(&format!("party__{step}__1200x800"));
        if tab == "Actions" {
            let link = shell.read_app(|app| {
                let reader = &app.party.reader;
                splat_party::party::sheet_chips(&reader.sheets[reader.selected.as_ref().unwrap()])
                    [0]
                .link
                .clone()
            });
            tab_to_entry(&mut shell, "Dagger");
            shell.press("enter");
            assert!(shell.read(|root| {
                crate::rolls::plain::preview_words(&root.ctx, &selected_sheet(root), &[&link])
                    .is_some()
            }));
            shell.capture("party__04b-attack-preview__1200x800");
        }
    }
    shell.click("Overview");
    assert_eq!(shell.read(|root| root.pages.party.page), 0);
    // Two descriptions, nine usable attacks and an imported attack with no roll.
    shell.update_app(|app| {
        let id = app.party.reader.selected.clone().unwrap();
        let mut sheet = app.party.sheet(&id).unwrap().clone();
        sheet.source.raw["customActions"] = serde_json::json!([{"name": "Disengage"}]);
        for n in 1..=7 {
            sheet.character.attacks.push(serde_json::json!({
                "name": format!("Spark {n}"), "toHit": 4,
                "damage": {"value": {"diceString": "1d6"}, "type": "Fire"}
            }));
        }
        sheet
            .character
            .attacks
            .push(serde_json::json!({"name": "No roll"}));
        app.party.take_read(id, sheet);
    });
    shell.click("Actions");
    shell.expect_bounds("Attacks 9", "only rollable tiles count");
    shell.expect_bounds("Action descriptions 2", "descriptions count separately");
    shell.type_in("Filter this page", "fire bolt");
    shell.expect_bounds("Attacks 1", "the count follows the visible tile");
    shell.expect_no_target("Dagger", "the filter hides the first tile");
    assert!(shell.shows_text("No action descriptions match this filter."));
    shell.capture("party__04c-filtered-attack__1200x800");
    shell.click("Fire Bolt");
    assert!(
        shell.read(|root| {
            let reader = &root.app.party.reader;
            let sheet = reader.sheet(reader.selected.as_ref().unwrap()).unwrap();
            let attacks = splat_party::party::sheet_chips(sheet);
            crate::rolls::plain::preview_words(
                &root.ctx,
                &selected_sheet(root),
                &[&attacks[1].link],
            )
            .is_some()
        }),
        "the second tile keeps its roll"
    );
    shell.click("Filter this page");
    shell.press("ctrl-a backspace");
    shell.expect_bounds("Attacks 9", "clearing restores the available tiles");
    shell.expect_bounds("Dagger", "the first attack returns");
    shell.expect_bounds("Fire Bolt", "the second attack returns");
    shell.click("Overview");
    // Offline, Refresh explains the age of the visible linked sheet only.
    assert_eq!(
        shell.accessible("Button", "Refresh party")["description"],
        "Not connected · Fetched 3 h ago · Connect to refresh"
    );
    shell.click("Add a character");
    assert_eq!(
        shell.accessible("Button", "Refresh party")["description"],
        "Not connected · Connect to refresh"
    );
    shell.click("Cancel");
    // Review finding 8: a value that wraps in the first column pushes its whole line down, so the
    // next pair stays level.
    let preview: crate::gui::pages::reader::Preview = std::rc::Rc::new(|_, _, _| {
        let cell = |at: usize, lines: f32| {
            crate::gui::kit::target(
                gpui::div().h(crate::gui::theme::L * lines),
                format!("cell {at}"),
            )
            .into_any_element()
        };
        super::sheet::columns(
            vec![cell(0, 3.0), cell(1, 1.0), cell(2, 1.0), cell(3, 1.0)],
            px(480.0),
        )
    });
    shell.show_preview(preview);
    let cell =
        |shell: &mut Shell, at: usize| shell.bounds(&format!("cell {at}")).expect("the cell");
    let cells = [0, 1, 2, 3].map(|at| cell(&mut shell, at));
    assert_eq!(
        cells[1].top(),
        cells[3].top(),
        "the next pair on one line: {cells:?}"
    );
    assert!(cells[1].top() >= cells[0].bottom() && cells[1].top() >= cells[2].bottom());
}

#[test]
fn the_roster_follows_its_splitter() {
    let mut shell = party("party-split");
    for (dx, wide, step) in [(-110.0, false, "01-compact"), (140.0, true, "02-wide")] {
        let edge = shell
            .expect_bounds("Resize party members column", "the splitter")
            .center();
        shell.drag(edge, gpui::point(edge.x + px(dx), edge.y));
        assert_eq!(
            shell.has_target("Passive Insight"),
            wide,
            "the columns follow the splitter"
        );
        shell.expect_bounds("Passive Perception", "PP stays next to AC");
        shell.capture(&format!("party-split__{step}__1200x800"));
    }
}

pub(crate) fn add_cantrip(sheet: &mut splat_character::character::EntitySnapshot) {
    sheet.source.raw["spells"]["class"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "prepared": true,
            "definition": {
                "name": "Ash Veil", "level": 0, "description": "A cloud of ash rises.",
                "range": {"rangeValue": 30}, "concentration": true,
                "activation": {"activationTime": 1, "activationType": 1},
                "damage": {"diceString": "1d4"}
            }
        }));
}

pub(crate) fn read_cantrip(shell: &mut Shell) {
    tab_to_entry(shell, "Ash Veil");
    let facts = "Printed damage: 1d4 · Range: 30 ft · Concentration · Casting time: 1 action";
    assert!(!shell.shows_text(facts));
    shell.press("enter");
    assert!(
        shell.shows_text(facts),
        "all cantrip facts, without Prepared"
    );
    assert!(shell.shows_text("A cloud of ash rises."));
}

#[test]
fn sheet_entries_keep_their_owner_and_keyboard() {
    let mut shell = party("party-disclosures");
    shell.screen_reader();
    shell.click_starting("Iselle Marrowind · ");
    shell.click("Spells");
    shell.type_in("Filter this page", "light");
    shell.press("tab enter");
    assert!(
        shell.shows_text("A small object gives light."),
        "Enter opens the filtered spell"
    );
    assert_eq!(shell.accessible("Button", "Light")["expanded"], true);
    let path = shell.capture("party-disclosures__01-spell__1200x800");
    shell.expect_focus_ring(&path, "Light");
    shell.click("Filter this page");
    shell.press("ctrl-a backspace");
    assert!(
        shell.shows_text("A small object gives light."),
        "clearing the filter keeps Light open"
    );
    shell.press("tab tab space");
    assert_eq!(shell.accessible("Button", "Light")["expanded"], false);
    shell.update_app(|app| {
        let id = app.party.reader.selected.clone().unwrap();
        let mut sheet = app.party.sheet(&id).unwrap().clone();
        add_cantrip(&mut sheet);
        app.party.take_read(id, sheet);
    });
    shell.type_in("Filter this page", "concentration");
    shell.expect_bounds("Cantrips 1", "the hidden details are searchable");
    read_cantrip(&mut shell);
    shell.capture("party-disclosures__02-cantrip__1200x800");
    shell.click_through(&["Features", "Old Contacts · Background"]);
    let words = "Someone in most towns remembers you and will share news.";
    assert!(shell.shows_text(words));
    // Two casters share the same feature. One press per switch, without moving the rows.
    let members = ["Oren Thistlewick · ", "Iselle Marrowind · "].map(|prefix| {
        let target = shell.target_starting(prefix);
        let bounds = shell.expect_bounds(&target, "a visible member");
        (target, bounds)
    });
    for turn in 0..20 {
        let (target, bounds) = &members[turn % 2];
        assert_eq!(shell.bounds(target), Some(*bounds), "switch {turn}");
        shell.click_at(bounds.center());
        let open = turn % 2 == 1;
        assert_eq!(
            shell.accessible("Button", "Old Contacts · Background")["expanded"],
            open
        );
        assert_eq!(
            shell.shows_text(words),
            open,
            "only Iselle’s feature is open"
        );
    }
    // Same name and attack on two linked sheets. Only the character id distinguishes them.
    let [first, second] = shell.update_app(|app| {
        let [first, second] = [1, 2].map(|at| app.party.reader.members[at].id.clone());
        let original = app.party.sheet(&first).unwrap();
        let mut copy = app.party.sheet(&second).unwrap().clone();
        copy.definition
            .splat_name
            .clone_from(&original.definition.splat_name);
        copy.character
            .attacks
            .clone_from(&original.character.attacks);
        app.party.reader.members[2]
            .name
            .clone_from(&copy.definition.splat_name);
        app.party.take_read(second.clone(), copy);
        [first, second].map(|id| format!("id:party-member-{id}"))
    });
    shell.click_through(&[&first, "Actions", "Dagger"]);
    let dagger = shell
        .attack_preview("Dagger")
        .expect("the first sheet rolled");
    shell.click(&second);
    assert_eq!(
        shell.attack_preview("Dagger"),
        None,
        "the second sheet has not rolled"
    );
    shell.click("Dagger");
    let other = shell
        .attack_preview("Dagger")
        .expect("the second sheet rolled");
    assert_ne!(dagger, other);
    shell.click(&first);
    shell.expect_unclipped(&dagger);
    shell.capture("party-disclosures__03-first-dagger__1200x800");
    shell.click(&second);
    shell.expect_unclipped(&other);
    shell.capture("party-disclosures__04-second-dagger__1200x800");
}

/// A campaign with no link asks to link it, and the press opens Campaign → Link and folder.
#[test]
fn not_linked_leads_to_link_page() {
    let mut shell = party("party-unlinked");
    shell.update_app(|app| {
        let _ = app.campaigns.link(None);
    });
    shell.capture("party__11-campaign-not-linked__1200x800");
    shell.click("Connect D&D Beyond");
    assert_eq!(shell.page(), Page::Settings);
}

/// T7: a campaign with no D&D Beyond link has a party made by hand. `Add a character` opens a
/// form; Ctrl+S writes the note, and the member is in the list and the party's glances. An edit
/// whose file changed outside Splat keeps the outside words and the DM's values, with the
/// reason. A wrong note in the folder is named and stops only itself.
#[test]
fn a_party_made_by_hand() {
    // The smallest window is 960 px wide.
    for (w, h) in [(1200.0, 800.0), (960.0, 1080.0)] {
        let mut shell = Shell::with_size(
            &format!("party-by-hand-{w}"),
            Seed::Campaign,
            gpui::size(px(w), px(h)),
        );
        shell.update_app(|app| {
            let _ = app.campaigns.link(None);
        });
        shell.click("Party");
        shell.capture(&format!("party__12-no-party-yet__{w}x{h}"));
        shell.block_campaign_drafts();
        shell.click("id:party-empty-add");
        let type_in = |shell: &mut Shell, field: &str, words: &str| {
            shell.click(field);
            shell.press("ctrl-a");
            shell.type_text(words);
        };
        for (field, words) in [
            ("Name", "Ana Brightwater"),
            ("Level", "3"),
            ("Class", "Fighter"),
            ("Armor class", "16"),
            ("Hit points", "28"),
            ("Initiative", "+2"),
            ("Passive Perception", "13"),
        ] {
            type_in(&mut shell, field, words);
        }
        shell.click("Guest");
        shell.capture(&format!("party__13-new-character__{w}x{h}"));
        shell.press("ctrl-s");
        let root = shell.campaign().path;
        let file = root.join("Characters/Ana Brightwater.md");
        assert!(file.exists(), "Ctrl+S writes the note");
        let (glances, order, error) = shell.read_app(|app| {
            let party = &app.party;
            (
                party
                    .glances(&Default::default())
                    .into_iter()
                    .map(|g| (g.name, g.ac, g.max_hp, g.hp, g.perception))
                    .collect::<Vec<_>>(),
                party.order(),
                party
                    .by_hand
                    .form
                    .as_ref()
                    .and_then(|draft| draft.error.clone()),
            )
        });
        assert_eq!(error, None);
        assert_eq!(
            glances,
            [(
                "Ana Brightwater".to_owned(),
                Some(16),
                Some(28),
                Some(28),
                Some(13)
            )],
            "the party's glances hold the new member"
        );
        assert_eq!(order.len(), 1);
        assert!(
            crate::gui::kit::probe::names()
                .iter()
                .any(|name| name.starts_with("Ana Brightwater · Guest · Fighter · Level 3")),
            "the list's row"
        );
        // PP keeps its labelled column. Insight takes a line with its whole name.
        if w < 1000.0 {
            let pp = shell.expect_bounds("party-compare-PP", "the compact PP column");
            assert!(
                shell.texts().iter().any(|(words, bounds)| words == "13"
                    && (bounds.center().x - pp.center().x).abs() < px(2.0)),
                "13 is under PP"
            );
            assert!(shell.shows_text("Insight —"), "the narrow line’s words");
        }
        shell.capture(&format!("party__14-character-saved__{w}x{h}"));

        // Refocusing refreshes a clean form along with its row. A dirty form
        // keeps its words and warns before an irreversible discard.
        let original = std::fs::read_to_string(&file).unwrap();
        let changed = original.replace("level: 3", "level: 2");
        let path = "Characters/Ana Brightwater.md";
        shell.outside_change_of(path, changed.as_bytes(), |root| {
            root.app.party.by_hand.members()[0].facts.level == Some(2)
        });
        let level = |shell: &mut Shell| {
            shell.read_app(|app| app.party.by_hand.form.as_ref().unwrap().form.level.clone())
        };
        assert_eq!(level(&mut shell), "2", "the clean form follows the note");
        type_in(&mut shell, "Level", "8");
        shell.outside_change_of(path, original.as_bytes(), |root| {
            root.app.party.by_hand.members()[0].facts.level == Some(3)
        });
        assert_eq!(level(&mut shell), "8", "the typed level stays");
        assert!(shell.has_text(|words| words.contains("Ana Brightwater.md changed")));
        let copy = "Characters/Ana (copy).md";
        shell.synced_change_of(copy, original.as_bytes(), |root| {
            root.app.party.by_hand.faults().len() == 2
        });
        shell.click("Discard");
        assert_eq!(level(&mut shell), "8");
        assert!(shell.has_text(|words| words.contains("You cannot undo this.")));
        shell.capture(&format!("party__duplicate-discard__{w}x{h}"));
        shell.click("Keep editing");
        assert_eq!(level(&mut shell), "8");
        shell.expect_no_target("Discard anyway", "Keep editing ends the question");
        shell.click_through(&["Discard", "Discard anyway"]);
        assert!(shell.read_app(|app| app.party.by_hand.form.is_none()));
        for note in [path, copy] {
            assert_eq!(std::fs::read_to_string(root.join(note)).unwrap(), original);
        }
        assert!(matches!(
            splat_campaign::file_batch::remove_read(&root.join(copy), original.as_bytes()),
            splat_campaign::file_batch::Written::Done(_)
        ));
        shell.synced_change_of(path, original.as_bytes(), |root| {
            root.app.party.by_hand.members().len() == 1
        });

        // An edit, then an outside change of the file: Save keeps the outside words.
        type_in(&mut shell, "Level", "4");
        shell.click("Add a character");
        shell.expect_bounds("Save row: Unsaved", "a blocked switch is not a failed save");
        assert!(shell.shows_text(splat_party::members::SAVE_OR_DISCARD));
        assert_eq!(level(&mut shell), "4");
        let outside = format!(
            "{}\nWords from another program.\n",
            std::fs::read_to_string(&file).unwrap()
        );
        // Not yet read by the app: Save meets it.
        splat_campaign::file_batch::outside::write(&file, outside.as_bytes()).unwrap();
        shell.press("ctrl-s");
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            outside,
            "Save keeps the outside words"
        );
        let (error, level) = shell.read_app(|app| {
            let draft = app.party.by_hand.form.as_ref().unwrap();
            (draft.error.clone(), draft.form.level.clone())
        });
        let save_error = error.expect("Save says why");
        assert!(
            save_error.contains(path)
                && save_error.contains("Discard to see the current note")
                && shell.shows_text(&save_error),
            "the failure names the changed file and how to inspect it: {save_error}"
        );
        assert_eq!(level, "4", "the DM's value stays");
        // A new form waits for the unsaved one: the values stay, and the form says why.
        shell.click("Add a character");
        let (error, level) = shell.read_app(|app| {
            let draft = app.party.by_hand.form.as_ref().unwrap();
            (draft.error.clone(), draft.form.level.clone())
        });
        assert_eq!(
            (error.as_deref(), level.as_str()),
            (Some(save_error.as_str()), "4"),
            "an unsaved form stays open"
        );
        assert!(shell.shows_text(splat_party::members::SAVE_OR_DISCARD));
        assert!(
            shell.shows_text(&save_error),
            "the failed save still says why"
        );
        // Ana's row and the form's title line have the unsaved mark: one answer for both.
        let row = shell
            .read(|root| root.app.party.by_hand.members()[0].id)
            .to_string();
        let row = shell
            .bounds(&format!("id:party-member-{row}"))
            .expect("Ana's row");
        let marks = crate::gui::kit::probe::find_all("Unsaved");
        assert_eq!(marks.len(), 2, "the row and the title line: {marks:?}");
        let heading = shell
            .bounds("id:party-hand-unsaved")
            .expect("the form's title line has the mark");
        assert!(
            marks.iter().any(|mark| heading.contains(&mark.center())),
            "the title's mark is one of the two"
        );
        assert!(
            marks.iter().any(|mark| row.contains(&mark.center())),
            "Ana's row has the mark"
        );
        shell.capture(&format!("party__15-changed-on-disk__{w}x{h}"));
        assert!(
            !shell.update(|root, window, cx| root.should_close(window, cx)),
            "closing would lose the character form"
        );
        shell.click("Keep editing");

        // Discard reads the folder again. Then a note whose level is mistyped lands (a sync, found
        // at the app's check of its files): it is named, and Ana stays.
        shell.click("Discard");
        shell.synced_change_of(
        "Characters/Broken.md",
        b"---\nsplat_schema: 2\nsplat_id: 0b6c2c58-8f3e-4d0e-9a51-6c6f1b9c0a11\nsplat_kind: creature\nsplat_name: Broken\nsplat_party: {guest: false}\nsplat_creature: {}\nsplat_character: {level: three, species: '', classes: [], checks: [], senses: [], defenses: {}, casting: {}, attacks: {}, features: {}, spells: {}}\n---\n",
        |root| !root.app.party.by_hand.faults().is_empty(),
    );
        let (members, faults) = shell.read_app(|app| {
            let by_hand = &app.party.by_hand;
            (
                by_hand
                    .members()
                    .iter()
                    .map(|m| m.facts.name.clone())
                    .collect::<Vec<_>>(),
                by_hand
                    .faults()
                    .iter()
                    .map(|f| f.path.clone())
                    .collect::<Vec<_>>(),
            )
        });
        assert_eq!(members, ["Ana Brightwater"]);
        // Discard shows what the file holds now: the outside words stay, and the level is 3.
        let level = shell.read_app(|app| {
            let draft = app.party.by_hand.form.as_ref().unwrap();
            (
                draft.form.level.clone(),
                draft.of.as_ref().unwrap().2.clone(),
            )
        });
        assert_eq!(level.0, "3");
        assert!(level.1.contains("Words from another program."));
        assert_eq!(faults, ["Characters/Broken.md"]);
        assert!(
            shell.has_text(|words| words.starts_with("Characters/Broken.md: ")),
            "the page names the file"
        );
        assert!(
            shell.shows_text("Characters/Broken.md: Level must be a whole number from 1 to 20.")
        );
        shell.expect_bounds(
            "Show file: Characters/Broken.md",
            "open the broken note’s folder",
        );
        // The discarded level keeps its Undo, also after another note's change.
        assert!(
            shell.shows_text("Draft discarded."),
            "Discard leaves its result"
        );
        shell.capture(&format!("party__16-wrong-note__{w}x{h}"));
        shell.click("Undo discard of Ana Brightwater");
        assert_eq!(
            shell.read_app(|app| app.party.by_hand.form.as_ref().unwrap().form.level.clone()),
            "4",
            "Undo discard puts the typed level back"
        );

        // Finding 10 of the review of PR 1110: at 960 px with Lookup open, the form takes the
        // list's place with the page's width, and `Back to the party` gives the list back once
        // the form holds no unsaved values.
        if w < 1000.0 {
            shell.press("ctrl-k");
            assert!(
                shell.update(|root, window, cx| root.side_width(window, cx).is_some()),
                "Lookup is beside the page"
            );
            let name = shell.expect_bounds("Name", "the form's Name field");
            assert!(
                name.size.width >= gpui::px(280.0),
                "the form has room beside Lookup: {name:?}"
            );
            shell.capture(&format!("party__17-lookup-open__{w}x{h}"));
            shell.click("Back to the party");
            assert!(shell.shows_text(splat_party::members::SAVE_OR_DISCARD));
            assert!(
                shell.read_app(|app| app.party.by_hand.dirty()),
                "Back waits for the unsaved level"
            );
            shell.click_through(&["Discard", "Back to the party"]);
            assert!(
                shell.read_app(|app| app.party.by_hand.form.is_none()),
                "Back gives the list back"
            );
            shell.capture(&format!("party__18-lookup-list__{w}x{h}"));
        }
        if w > 1000.0 {
            delete_by_hand(&mut shell, &file);
        }
    }
}

/// Issue 1120: Delete of a member made by hand, by the list's keys. It waits while the
/// member's form has unsaved values. Delete A, delete an unrelated B, Undo A: A's note has its
/// exact bytes back and its row, and B stays deleted. A file that stands at A's path after the
/// Delete stays, and the Undo says why.
fn delete_by_hand(shell: &mut Shell, ana: &std::path::Path) {
    let focus_list = |shell: &mut Shell| {
        shell.update(|root, window, cx| {
            let list = root.pages.party.members.focus_handle(cx, true);
            window.focus(&list, cx);
        });
    };
    // Ana's form has the undone level 4: Delete waits, and the note stays.
    assert!(shell.read(|root| root.app.party.by_hand.dirty()));
    focus_list(shell);
    shell.press("home delete");
    assert!(ana.exists(), "Delete waits for the unsaved form");
    shell.click("Discard");
    // The portrait: the first image the note embeds, found as Obsidian finds it (a short link
    // to a file in another folder of the campaign).
    let mut png = Vec::new();
    image::DynamicImage::new_rgb8(8, 8)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let picture = ana.with_file_name("ana.png");
    splat_campaign::file_batch::outside::write(&picture, &png).unwrap();
    // An image in a comment or in code is not shown, so it is not the portrait; the first
    // shown one is, also in Markdown's own form.
    splat_campaign::file_batch::outside::write(ana.with_file_name("old.png"), &png).unwrap();
    let mut text = std::fs::read_to_string(ana).unwrap();
    text.push_str(
        "\n%% ![[old.png]] %%\n\n`![[old.png]]` in code.\n\n![Ana](ana.png)\n\n![[old.png]]\n",
    );
    shell.synced_change_of("Characters/Ana Brightwater.md", text.as_bytes(), |root| {
        root.app.party.by_hand.members()[0].portrait.is_some()
    });
    let (found, glance) = shell.read_app(|app| {
        let party = &app.party;
        (
            party.by_hand.members()[0].portrait.clone(),
            party.glances(&Default::default())[0].portrait.clone(),
        )
    });
    assert_eq!(
        found.as_deref(),
        Some(picture.as_path()),
        "the embedded image"
    );
    assert_eq!(glance, found, "the party bar's portrait is the same file");
    shell.capture("party__19-portrait__1200x800");
    // B: a second member, made by hand.
    shell.click("Add a character");
    for (field, words) in [
        ("Name", "Bram Oakes"),
        ("Level", "2"),
        ("Class", "Rogue"),
        ("Armor class", "14"),
        ("Hit points", "15"),
        ("Initiative", "+3"),
        ("Passive Perception", "12"),
    ] {
        shell.click(field);
        shell.press("ctrl-a");
        shell.type_text(words);
    }
    // Review P1-1 of PR 1179: Ana stays selected while the new form is open. Her Delete and
    // its Undo leave the new form, its owner another (`FormOf::New`), with its typed values.
    let ana_id = shell.read_app(|app| app.party.by_hand.members()[0].id);
    assert_eq!(
        shell.read(|root| root.app.party.by_hand.selected),
        Some(ana_id)
    );
    let typed = |shell: &mut Shell| {
        shell.read(|root| {
            root.app.party.by_hand.form.as_ref().map(|draft| {
                (
                    draft.of(),
                    draft.form.name.clone(),
                    draft.form.level.clone(),
                )
            })
        })
    };
    let bram_typed = Some((
        splat_party::members::FormOf::New,
        "Bram Oakes".to_owned(),
        "2".to_owned(),
    ));
    focus_list(shell);
    shell.press("home delete");
    assert!(!ana.exists(), "Delete removes A's note");
    assert_eq!(
        typed(shell),
        bram_typed,
        "Delete of A keeps B's typed values"
    );
    shell.click("Undo delete Ana Brightwater");
    assert!(ana.exists(), "Undo puts A back");
    assert_eq!(typed(shell), bram_typed, "Undo of A keeps B's typed values");
    shell.click("Name");
    shell.press("ctrl-s");
    let bram = ana.with_file_name("Bram Oakes.md");
    assert!(
        bram.exists(),
        "B is saved: {:?}",
        shell.read(|root| root
            .app
            .party
            .by_hand
            .form
            .as_ref()
            .and_then(|d| d.error.clone()))
    );
    let ana_bytes = std::fs::read(ana).unwrap();
    // The rows sort by name: Ana, then Bram. Home and Delete remove Ana; again, Bram.
    focus_list(shell);
    shell.press("home delete");
    assert!(!ana.exists(), "Delete removes A's note");
    assert!(bram.exists(), "B stays");
    focus_list(shell);
    shell.press("home delete");
    assert!(!bram.exists(), "Delete removes B's note");
    let names = |shell: &mut Shell| {
        shell.read_app(|app| {
            app.party
                .by_hand
                .members()
                .iter()
                .map(|m| m.facts.name.clone())
                .collect::<Vec<_>>()
        })
    };
    assert!(names(shell).is_empty());
    shell.capture("party__20-deleted__1200x800");
    shell.click("Undo delete Ana Brightwater");
    assert_eq!(
        std::fs::read(ana).unwrap(),
        ana_bytes,
        "Undo puts back A's exact bytes"
    );
    assert!(!bram.exists(), "B stays deleted");
    assert_eq!(names(shell), ["Ana Brightwater"], "A's row is back");
    assert!(
        crate::gui::kit::probe::names()
            .iter()
            .any(|name| name.starts_with("Ana Brightwater · Guest · ")),
        "A's row is on screen"
    );
    // Review P1-2 of PR 1179: a second note with A's id (a sync conflict). First it comes just
    // before Delete, before the list knows it: Delete reads the folder, removes nothing and
    // says why.
    let copy = ana.with_file_name("Ana (sync copy).md");
    splat_campaign::file_batch::outside::write(&copy, &ana_bytes).unwrap();
    focus_list(shell);
    shell.press("home delete");
    assert!(
        ana.exists() && copy.exists(),
        "Delete waits while two notes hold A"
    );
    assert!(
        shell.texts().iter().any(|(words, _)| words
            .contains("Two notes hold Ana Brightwater. Keep one and delete the other.")),
        "Delete says why"
    );
    #[allow(clippy::disallowed_methods, reason = "the DM keeps one copy")]
    std::fs::remove_file(&copy).unwrap();
    shell.update_app(|app| app.check_files());
    assert_eq!(names(shell), ["Ana Brightwater"]);
    // Then it comes after Delete: A is back in the party from the copy, and A's Undo, which
    // would make two notes with one id, waits with its reason.
    focus_list(shell);
    shell.press("home delete");
    assert!(!ana.exists());
    shell.synced_change_of("Characters/Ana (sync copy).md", &ana_bytes, |root| {
        !root.app.party.by_hand.members().is_empty()
    });
    shell.click("Undo delete Ana Brightwater");
    assert!(!ana.exists(), "no second note with A's id");
    assert_eq!(std::fs::read(&copy).unwrap(), ana_bytes, "the copy stays");
    assert!(
        shell
            .texts()
            .iter()
            .any(|(words, _)| words.contains("Another note now holds Ana Brightwater.")),
        "the Undo says why"
    );
    shell.capture("party__21-undo-waits-for-copy__1200x800");
    #[allow(clippy::disallowed_methods, reason = "the DM removes the copy")]
    std::fs::remove_file(&copy).unwrap();
    shell.update_app(|app| app.check_files());
    shell.click("Undo delete Ana Brightwater");
    assert_eq!(
        std::fs::read(ana).unwrap(),
        ana_bytes,
        "then Undo puts A back"
    );
    // Delete A again; another program writes a file at its path; Undo refuses, and that
    // file stays.
    focus_list(shell);
    shell.press("home delete");
    assert!(!ana.exists());
    let outside = b"Words from another program.\n";
    splat_campaign::file_batch::outside::write(ana, outside).unwrap();
    shell.click("Undo delete Ana Brightwater");
    assert_eq!(std::fs::read(ana).unwrap(), outside, "the other file stays");
    assert!(
        shell.texts().iter().any(|(words, _)| words.contains(
            "The character Ana Brightwater was not put back into Characters. Another file now \
             stands where the character note was."
        )),
        "the Undo says why"
    );
    shell.capture("party__22-undo-refused__1200x800");
}

/// The selected member's sheet is read, and a signed-in Party page's sync has started.
fn sheet_ready(root: &crate::gui::SplatRoot) -> bool {
    let party = &root.app.party;
    !party.reader.loading()
        && party
            .reader
            .selected
            .as_ref()
            .is_some_and(|id| party.reader.sheets.contains_key(id))
        && (root.app.settings.campaign_session().1.is_none()
            || party
                .combat()
                .is_some_and(|sync| sync.enabled == party.combat_sync()))
}

/// The Party page of a signed-in DM, with the first member's sheet and its combat sync open.
fn signed_in(name: &str, window: gpui::Size<gpui::Pixels>) -> Shell {
    let mut shell = Shell::with_size(name, Seed::Campaign, window);
    shell.update_app(|app| {
        app.settings.simulate(crate::settings::Account::Connected);
    });
    shell.click("Party");
    shell.wait_until("the first sheet and its combat sync", sheet_ready);
    shell
}

/// A read of the selected character's sheet, with every group the sync panel can edit (the
/// `signed-in` scenario's sheet).
fn read_sheet(shell: &mut Shell) {
    shell.update_app(|app| {
        let id: u64 = app
            .party
            .reader
            .selected
            .as_deref()
            .and_then(|id| id.parse().ok())
            .expect("a selected character");
        let sheet = serde_json::json!({
            "id": id, "canEdit": true, "removedHitPoints": 4, "temporaryHitPoints": 5,
            "inspiration": true, "bonusHitPoints": 0,
            "deathSaves": {"successCount": 0, "failCount": 0}, "conditions": [],
            "currencies": {"cp": 12, "sp": 30, "ep": 0, "gp": 145, "pp": 2},
            "actions": {"class": [{"id": 1, "entityTypeId": 2, "name": "Second Wind", "limitedUse": {"numberUsed": 1}}]},
            "inventory": [
                {"id": 3, "quantity": 18, "definition": {"name": "Crossbow Bolts"}},
                {"id": 4, "quantity": 1, "limitedUse": {"maxUses": 3, "numberUsed": 1}, "definition": {"name": "Wand of Web"}}
            ],
            "creatures": [{"id": 5, "name": "Grit", "removedHitPoints": 2, "temporaryHitPoints": 0, "definition": {"name": "Mastiff", "averageHitPoints": 5}}],
            "classes": [{"id": 6, "level": 6, "hitDiceUsed": 2, "definition": {"name": "Fighter", "hitDice": 10}}]
        });
        app.party.simulate_sheet_read(62, &sheet);
    });
}

fn values(shell: &mut Shell, key: &str, field: &str) -> serde_json::Value {
    shell.read_app(|app| app.party.combat().unwrap().values()[key][field].clone())
}

/// The sync editor on the sheet: before the first read it says what it waits for; after one,
/// every value has − and +, and each press changes that value in the sync.
#[test]
fn party_sync_editor() {
    let mut rooms = Vec::new();
    for (w, h) in [
        (960., 640.),
        (960., 1080.),
        (1200., 800.),
        (1920., 1080.),
        (1920., 2160.),
        (3840., 2160.),
    ] {
        let size = format!("{w}x{h}");
        // Signed in: `signed_in` waits until the combat sync is on (`sheet_ready`).
        let mut shell = signed_in("signed-in", gpui::size(gpui::px(w), gpui::px(h)));
        shell.expect_unclipped("Combat sync");
        shell.expect_unclipped("Refresh party");
        shell.expect_unclipped("Sync");
        shell.click("Sync");
        shell.expect_no_target(
            "Sync this sheet with D&D Beyond",
            "one switch for the party",
        );
        assert!(shell.shows_text("Reading sheet…"));
        let owner = shell.read_app(|app| app.party.selected_owner().unwrap());
        assert!(shell.has_target(&format!(
            "id:party-sync-{}-{}-settings",
            owner.campaign, owner.character
        )));
        shell.capture(&format!("signed-in__05-party-sync-on__{size}"));
        read_sheet(&mut shell);
        shell.expect_unclipped("Check now");
        assert!(shell.shows_text("Synced"));
        assert!(
            shell.has_text(|text| text.starts_with("Last read ") && text.ends_with("Can edit"))
        );
        rooms.push(shell.expect_unclipped("party-sheet-body").size);
        shell.capture(&format!("signed-in__07-party-sync-editable__{size}"));
        let controls = |shell: &mut Shell| {
            ["Check now", "Decrease Current HP", "Increase Current HP"]
                .map(|name| shell.expect_unclipped(name))
        };
        let before = controls(&mut shell);
        let finish = shell.update_app(|app| app.party.editor_mut(owner).unwrap().hold_read());
        assert!(shell.shows_text("Checking…"));
        assert_eq!(
            controls(&mut shell),
            before,
            "the read moved a control at {size}"
        );
        shell.capture(&format!("signed-in__08-party-sync-checking__{size}"));
        shell.update_app(|app| finish(app.party.editor_mut(owner).unwrap()));
        assert!(!shell.shows_text("Checking…"));
        assert_eq!(
            controls(&mut shell),
            before,
            "the reply moved a control at {size}"
        );
        if !shell.has_target("Spells") {
            shell.click("More sheet pages");
        }
        shell.click("Spells");
        shell.expect_bounds("Combat sync", "the other tab keeps the switch");
        shell.expect_no_target("Decrease Current HP", "the other tab closes the editor");
        shell.click_through(&["Overview", "Sync"]);
        shell.click("Short rest…");
        assert!(shell.has_target("Take short rest"));
        assert!(shell.shows_text("This spends no Hit Dice."));
        shell.capture(&format!("signed-in__06-party-short-rest__{size}"));
        shell.click("Increase Fighter (d10)");
        assert!(!shell.shows_text("This spends no Hit Dice."));
        // At 960 × 640 the sheet scrolls: a wheel over a stepper whose well does not have the
        // keyboard scrolls the sheet and leaves the number.
        if h == 640.0 {
            shell.click_through(&["Cancel", "Overview", "Sync"]);
            let temp = values(&mut shell, "hp", "temporaryHitPoints");
            let before = shell.expect_bounds("Temporary HP", "the well");
            shell.scroll(
                before.center(),
                gpui::ScrollDelta::Lines(gpui::point(0.0, -1.0)),
                gpui::Modifiers::default(),
            );
            let after = shell.expect_bounds("Temporary HP", "the well");
            assert!(
                after.top() < before.top(),
                "the wheel scrolled the sheet: {before:?} to {after:?}"
            );
            assert_eq!(
                values(&mut shell, "hp", "temporaryHitPoints"),
                temp,
                "the wheel left the number"
            );
            // With the keyboard, at its limit, the wheel in that direction is the sheet's again.
            shell.click("Death save failures");
            let saves = |shell: &mut Shell| {
                shell.read_app(|app| app.party.combat().unwrap().values().get("death").cloned())
            };
            let failures = saves(&mut shell);
            let before = shell.expect_bounds("Death save failures", "the well");
            shell.scroll(
                before.center(),
                gpui::ScrollDelta::Lines(gpui::point(0.0, -1.0)),
                gpui::Modifiers::default(),
            );
            let after = shell.expect_bounds("Death save failures", "the well");
            assert!(
                after.top() < before.top(),
                "at its limit the wheel scrolled the sheet: {before:?} to {after:?}"
            );
            assert_eq!(
                saves(&mut shell),
                failures,
                "at its limit the wheel left it"
            );
            // Scrolling in the other direction also leaves a focused number alone.
            let before = shell.expect_bounds("Death save failures", "the well");
            shell.scroll(
                before.center(),
                gpui::ScrollDelta::Lines(gpui::point(0.0, 1.0)),
                gpui::Modifiers::default(),
            );
            let after = shell.expect_bounds("Death save failures", "the well");
            assert!(
                after.top() > before.top(),
                "the wheel scrolled the sheet back"
            );
            assert_eq!(
                saves(&mut shell),
                failures,
                "the wheel left the focused well alone"
            );
        } else {
            shell.click("Take short rest");
            assert!(shell.read_app(|app| {
                app.campaign_lock(true)
                    .is_some_and(|why| why.contains("sheet"))
            }));
            shell.press("ctrl-q");
            assert!(shell.has_text(|words| words.contains("sheet action")));
        }
    }
    let [minimum, narrow, compact, desktop, tall, full] = rooms.as_slice() else {
        unreachable!()
    };
    assert!(
        minimum.height < compact.height
            && compact.height < desktop.height
            && minimum.height < narrow.height
            && desktop.height < tall.height,
        "a taller Sync tab shows more of the sheet: {rooms:?}"
    );
    assert!(
        minimum.width < compact.width
            && compact.width < desktop.width
            && desktop.width <= full.width,
        "more room for values and permissions: {rooms:?}"
    );
    // A member made by hand beside the linked ones (each row's HP source).
    // At 960 px with Lookup open, a chosen linked sheet takes the list's place, as the form
    // does (finding 10 of the review of PR 1110).
    for (w, h) in [(1920.0, 1080.0), (960.0, 1080.0)] {
        let size = format!("{w}x{h}");
        let mut shell = signed_in(
            &format!("signed-in-hand-{w}"),
            gpui::size(gpui::px(w), gpui::px(h)),
        );
        shell.capture(&format!("party__23-linked__{size}"));
        assert!(shell.shows_text("Survival"), "all skills fit at {size}");
        assert!(shell.has_text(|s| s.contains("Fetched 3 h ago")));
        shell.click("Add a character");
        assert!(!shell.has_text(|s| s.contains("Fetched")));
        shell.expect_bounds("Refresh party", "the party can still refresh");
        for (field, words) in [
            ("Name", "Bex Hand"),
            ("Armor class", "15"),
            ("Hit points", "22"),
        ] {
            shell.click(field);
            shell.press("ctrl-a");
            shell.type_text(words);
        }
        shell.press("ctrl-s");
        assert_eq!(
            shell.read_app(|app| app.party.by_hand.members().len()),
            1,
            "the member made by hand is saved"
        );
        shell.capture(&format!("signed-in__09-hand-beside-linked__{size}"));
        let linked = shell.read_app(|app| app.party.reader.members[0].id.clone());
        let first = format!("id:party-member-{linked}");
        shell.click(&first);
        read_sheet(&mut shell);
        assert!(shell.shows_text("Connected · Sync reads this sheet"));
        let check_manual = |shell: &mut Shell, member: &str| {
            assert!(shell.shows_text(member));
            assert!(shell.shows_text("Connected"));
            assert!(!shell.has_text(|s| s.contains("Sync reads") || s.contains("Fetched")));
            shell.expect_bounds("Refresh party", "refresh stays on the manual form");
            assert!(shell.read_app(|app| app.party.combat().unwrap().ready()
                && app.party.reader.selected.as_ref() == Some(&linked)));
        };
        shell.click_starting("Bex Hand · ");
        check_manual(&mut shell, "Bex Hand");
        shell.click("Add a character");
        check_manual(&mut shell, "New character");
        shell.click(&first);
        assert!(shell.shows_text("Connected · Sync reads this sheet"));
        shell.click_starting("Bex Hand · ");
        assert!(
            crate::gui::kit::probe::names()
                .iter()
                .any(|name| name.starts_with("Bex Hand · ") && name.contains("Made by hand"))
        );
        // The party bar: the member made by hand's hover names where its HP comes from.
        shell.update_app(|app| app.sessions.party_bar = Some(true));
        shell.click("Session");
        let item =
            crate::gui::kit::probe::first_name(|name| name.starts_with("Bex Hand · HP 22/22"))
                .expect("the bar holds the member made by hand");
        assert!(
            item.contains(splat_party::party_bar::HpFrom::Sheet.words()),
            "its HP is the note's: {item}"
        );
        assert!(
            item.contains("Made by hand") && !item.contains("Sheets fetched"),
            "a manual member has no linked sheet fetch time: {item}"
        );
        let at = shell.bounds(&item).expect("its item").center();
        shell.update(move |_, window, cx| {
            window.dispatch_event(pointer::hover(at), cx);
        });
        for _ in 0..20 {
            shell.wait(std::time::Duration::from_millis(50));
        }
        shell.capture(&format!("signed-in__11-hand-hp-hover__{size}"));
        shell.click("Party");
        if w < 1000.0 {
            shell.press("ctrl-k");
            shell.click("Back to the party");
            assert!(!shell.has_text(|s| s.contains("Sync reads") || s.contains("Fetched")));
            shell.click(&first);
            let overview = shell.bounds("Overview");
            assert!(
                shell.has_target("Back to the party")
                    && overview.is_some_and(|tab| tab.left() < px(400.0)),
                "the chosen sheet takes the list's place: {overview:?}"
            );
            shell.capture(&format!("signed-in__10-lookup-sheet__{size}"));
        }
    }
    // At 960 the sheet's pages do not all fit beside the list: the tabs that fit, then `More sheet
    // pages` on the same line with the rest.
    let mut shell = signed_in("signed-in", gpui::size(gpui::px(960.0), gpui::px(640.0)));
    let more = shell.expect_bounds("More sheet pages", "the pages' menu");
    let overview = shell.expect_bounds("Overview", "the first page's tab");
    assert!(
        (more.center().y - overview.center().y).abs() < px(1.0) && more.right() <= px(960.0),
        "one line of tabs, in the window: {overview:?} {more:?}"
    );
    shell.expect_no_target("Background", "the last page is in the menu");
    // A page from the menu: the menu names it, and its accent underline shows it is chosen.
    let before = more;
    shell.click_through(&["More sheet pages", "Background"]);
    assert_eq!(shell.read(|root| root.pages.party.page), 5);
    // The chosen page in the menu: the trigger's name (its accessible name) says it, and the
    // menu item's checked value, which kit::MenuItem makes both its painted mark and its
    // accessible state from, is Background's alone.
    let more = shell.expect_bounds(
        "More sheet pages, Background chosen",
        "the trigger names the chosen page",
    );
    shell.click("More sheet pages, Background chosen");
    let checked = || {
        crate::gui::kit::probe::names()
            .into_iter()
            .filter(|name| name.ends_with(" (checked)"))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        checked(),
        vec!["Background (checked)".to_owned()],
        "only the chosen page's item is checked"
    );
    // A press outside the open menu would only close it: Escape closes it first.
    shell.press("escape");
    shell.click_through(&["Overview", "More sheet pages"]);
    assert!(
        checked().is_empty() && shell.has_target("Background"),
        "back on Overview, no item in the menu is checked"
    );
    shell.press("escape");
    shell.click_through(&["More sheet pages", "Background"]);
    let accent = gpui::Rgba::from(crate::gui::theme::colors().accent);
    let picture = shell.screenshot();
    let y = (f32::from(more.bottom()) - 1.0) as u32;
    let x = f32::from(more.center().x) as u32;
    let pixel = picture.get_pixel(x, y).0;
    let near = |a: u8, b: f32| (f32::from(a) - b * 255.0).abs() <= 24.0;
    assert!(
        near(pixel[0], accent.r) && near(pixel[1], accent.g) && near(pixel[2], accent.b),
        "the chosen page's underline is under the menu: {pixel:?} at {x},{y}"
    );
    // The button's words are not kit text: its width tells `Background` from `More`.
    assert!(
        more.size.width > before.size.width,
        "the menu shows the chosen page's longer name: {before:?} then {more:?}"
    );
    // A linked party that was read and has no member yet: connected, the page offers no
    // Connect, and the header's Refresh party reads it again.
    shell.update_and_notify(|root| root.app.party.reader.members.clear());
    assert!(
        shell.read_app(|app| app.party.reader.members.is_empty()),
        "the party stays empty until a read"
    );
    assert!(shell.texts().iter().any(
        |(text, _)| text == "No characters yet" || text == "This campaign has no party members"
    ));
    shell.expect_no_target("Connect D&D Beyond", "connected: no Connect");
    shell.expect_bounds("Refresh party", "Refresh reads it again");
    shell.capture("signed-in__08-party-empty__960x640");
}

/// Presses through the editor change the sync's values: HP, inspiration, a condition, a coin,
/// an item's charges, and a short rest that is set up and cancelled.
#[test]
fn party_sync_editor_edits() {
    let mut shell = signed_in(
        "signed-in-edits",
        gpui::size(gpui::px(1200.0), gpui::px(2400.0)),
    );
    shell.click("Sync");
    read_sheet(&mut shell);
    // A short rest is set up in the panel, then cancelled: nothing goes.
    shell.click_through(&["Short rest…", "Increase Fighter (d10)"]);
    assert!(matches!(
        shell.read_app(|app| app.party.combat().unwrap().rest()),
        splat_party::combat_sync::view::Rest::Short { ref dice, .. } if dice[0].1.value == 1
    ));
    shell.click("Cancel");
    assert!(matches!(
        shell.read_app(|app| app.party.combat().unwrap().rest()),
        splat_party::combat_sync::view::Rest::Choose { blocker: None, .. }
    ));
    assert_eq!(values(&mut shell, "hp", "removedHitPoints"), 4);
    shell.click("Decrease Current HP");
    assert_eq!(values(&mut shell, "hp", "removedHitPoints"), 5);
    assert!(shell.read_app(|app| app.party.combat().unwrap().dirty()));
    shell.expect_no_target(
        "Review sheet changes",
        "an ordinary write keeps the editor still",
    );
    shell.click("Increase Temporary HP");
    assert_eq!(values(&mut shell, "hp", "temporaryHitPoints"), 6);
    // Up and Down in a stepper's well step it, as + and − do.
    shell.click("Temporary HP");
    shell.press("up");
    assert_eq!(
        values(&mut shell, "hp", "temporaryHitPoints"),
        7,
        "Up in the well stepped it up"
    );
    shell.press("down down");
    assert_eq!(
        values(&mut shell, "hp", "temporaryHitPoints"),
        5,
        "Down in the well stepped it down"
    );
    // Scrolling never edits, including with the well focused and repeated events in one frame.
    let well = shell.expect_bounds("Temporary HP", "the well").center();
    let notch = |y| gpui::ScrollDelta::Lines(gpui::point(0.0, y));
    shell.scroll(well, notch(1.0), gpui::Modifiers::default());
    assert_eq!(
        values(&mut shell, "hp", "temporaryHitPoints"),
        5,
        "the wheel up left it"
    );
    shell.scroll(well, notch(-1.0), gpui::Modifiers::default());
    shell.scroll(well, notch(-1.0), gpui::Modifiers::default());
    assert_eq!(
        values(&mut shell, "hp", "temporaryHitPoints"),
        5,
        "the wheel down left it"
    );
    // Two notches before the next frame still leave the well alone.
    let wheel = |delta, modifiers| {
        gpui::PlatformInput::Scroll(gpui::ScrollEvent {
            position: well,
            delta,
            modifiers,
            ..Default::default()
        })
    };
    shell.pointer_batch(vec![
        wheel(notch(1.0), gpui::Modifiers::default()),
        wheel(notch(1.0), gpui::Modifiers::default()),
    ]);
    assert_eq!(
        values(&mut shell, "hp", "temporaryHitPoints"),
        5,
        "two notches in one frame left it"
    );
    // A touchpad is a scroll too.
    let height = crate::gui::theme::Density::Read.control();
    shell.scroll(
        well,
        gpui::ScrollDelta::Pixels(gpui::point(px(0.0), height)),
        gpui::Modifiers::default(),
    );
    assert_eq!(
        values(&mut shell, "hp", "temporaryHitPoints"),
        5,
        "a touchpad scroll left it"
    );
    // Ctrl+wheel is a zoom, never a step.
    shell.scroll(well, notch(1.0), gpui::Modifiers::control());
    assert_eq!(
        values(&mut shell, "hp", "temporaryHitPoints"),
        5,
        "Ctrl+wheel left the number"
    );
    shell.press("tab");
    shell.scroll(well, notch(1.0), gpui::Modifiers::default());
    assert_eq!(
        values(&mut shell, "hp", "temporaryHitPoints"),
        5,
        "without the keyboard the wheel leaves the number"
    );
    shell.click("Has inspiration");
    assert_eq!(values(&mut shell, "inspiration", "inspiration"), false);
    shell.click_through(&["Sheet conditions", "Poisoned"]);
    assert!(shell.read_app(|app| {
        app.party.combat().unwrap().values()["conditions"]
            .get("11")
            .is_some()
    }));
    shell.click_through(&["Currency", "Decrease Gold"]);
    assert_eq!(values(&mut shell, "currency", "gp"), 144);
    shell.click_through(&["Inventory · 2 items", "Increase Wand of Web charges spent"]);
    assert_eq!(
        shell.read_app(|app| app.party.combat().unwrap().values()["item/4"]["charges"].clone()),
        2
    );
    // Every − and + of a block share an x, whatever the number (Gold 144 beside 2).
    let lefts: Vec<_> = ["Platinum", "Gold", "Copper"]
        .iter()
        .map(|coin| shell.bounds(&format!("Increase {coin}")).map(|b| b.left()))
        .collect();
    assert!(
        lefts.iter().all(|x| x.is_some() && *x == lefts[0]),
        "{lefts:?}"
    );
    // A rest waits until the changes reach D&D Beyond.
    shell.click("Short rest…");
    assert!(matches!(
        shell.read_app(|app| app.party.combat().unwrap().rest()),
        splat_party::combat_sync::view::Rest::Choose {
            blocker: Some("Wait until your changes reach D&D Beyond."),
            ..
        }
    ));
    // Turning sync off stops it, and it stays off.
    shell.click("Combat sync");
    let name = shell.read_app(|app| app.party.pending_sheets().next().unwrap().name);
    assert!(shell.has_text(|text| text.contains(&name) && text.contains("keeps the edits")));
    shell.press("escape");
    assert!(shell.read_app(|app| app.party.combat_sync()));
    shell.click_through(&["Combat sync", "Stop sync", "Refresh party", "Check now"]);
    assert!(!shell.read_app(|app| app.party.combat().unwrap().enabled));
    shell.wait(std::time::Duration::from_millis(100));
    assert!(!shell.read_app(|app| app.party.combat().unwrap().enabled));
    // Off is the whole party's choice. A different member stays on the Sync tab.
    let members = shell.read_app(|app| {
        let reader = &app.party.reader;
        let first = reader.selected.clone().expect("a selected character");
        let other = reader
            .members
            .iter()
            .map(|member| member.id.clone())
            .find(|id| *id != first && reader.sheets.contains_key(id))
            .expect("a second member with a sheet");
        (first, other)
    });
    shell.click(&format!("id:party-member-{}", members.1));
    shell.wait(std::time::Duration::from_millis(100));
    assert!(
        shell.read_app(|app| app.party.combat().is_some_and(|sync| !sync.enabled)),
        "the other sheet is off too"
    );
    shell.expect_unclipped("Check now");
    shell.expect_no_target("Decrease Current HP", "a check does not enable edits");
    assert!(
        shell.read_app(|app| app.party.unconfirmed()),
        "keep the first member’s changes"
    );
    shell.click(&format!("id:party-member-{}", members.0));
    shell.wait(std::time::Duration::from_millis(100));
    assert!(
        !shell.read_app(|app| app.party.combat().unwrap().enabled),
        "the sheet the DM turned off stays off"
    );
    assert_eq!(values(&mut shell, "hp", "removedHitPoints"), 5);
    assert_eq!(values(&mut shell, "currency", "gp"), 144);
}

/// All three entry points use the same pending values, including when no live
/// sheet can be opened. A review never selects or submits anything by itself.
#[test]
fn party_sheet_review() {
    use crate::rests::Who;
    use crate::settings::Account;
    for w in [960., 1920.] {
        let name = format!("party-sheet-review-{w}");
        let mut shell = signed_in(&name, gpui::size(px(w), px(1080.)));
        let [(a, first), (b, second), (c, _)] = shell.read_app(|app| {
            [0, 1, 2].map(|at| {
                let m = &app.party.reader.members[at];
                (m.id.clone(), m.name.clone())
            })
        });
        shell.update_app(|app| {
            app.sessions.gv_start_new_session();
            app.sessions.gv_form_create();
            let id = app.sessions.selected().unwrap();
            assert!(app.sessions.gv_start_play(id));
            app.sessions.party_bar = Some(true);
        });
        shell.click("Party");
        read_sheet(&mut shell);
        shell.click_through(&["Sync", "Decrease Current HP", "Session"]);
        shell.click_starting(&format!("{second} · HP "));
        assert_eq!(shell.page(), Page::Party);
        assert_eq!(
            shell.read_app(|app| app.party.reader.selected.clone()),
            Some(b.clone())
        );
        assert!(shell.read_app(|app| app.party.combat().unwrap().values().is_empty()));
        read_sheet(&mut shell);
        shell.click_through(&["Increase Temporary HP", "Combat sync"]);
        assert!(shell.has_text(|text| text.contains(&first) && text.contains(&second)));
        shell.capture(&format!("party-sheet-review__06-stop__{w}x1080"));
        shell.click_through(&["Stop sync", "DM screen"]);
        let hold = |shell: &mut Shell, id: &str| {
            shell.update(|root, _, _| root.app.rest_blocker(&Who::One(id.into())))
        };
        assert!(hold(&mut shell, &a).unwrap().contains("Turn on sync"));
        assert!(hold(&mut shell, &b).unwrap().contains("Turn on sync"));
        assert_eq!(hold(&mut shell, &c), None);
        shell.outside_change(
            br#"{"version":1,"grids":[{"id":"table","name":"Table","tiles":[
          {"id":"party","col":0,"row":0,"cols":12,"rows":6,"kind":"party"}]}]}"#,
        );
        shell.expect_unclipped("tile Party");
        shell.press("alt-1 down enter");
        assert_eq!(shell.page(), Page::Party);
        assert_eq!(
            shell.read_app(|app| app.party.reader.selected.clone()),
            Some(a.clone())
        );
        assert_eq!(values(&mut shell, "hp", "removedHitPoints"), 5);
        shell.expect_unclipped("Review sheet changes");
        shell.press("ctrl-q");
        assert!(shell.has_text(|text| text.contains(&first) && text.contains("57/62 HP")));
        assert!(shell.has_text(|text| text.contains(&second) && text.contains("6 temporary HP")));
        shell.capture(&format!("party-sheet-review__01-close__{w}x1080"));
        shell.press("enter");
        assert!(shell.shows_text("HP: 57/62 HP, 5 temporary HP"));
        assert!(shell.shows_text("HP: 58/62 HP, 6 temporary HP"));
        shell.expect_unclipped(&format!("Open Sync for {second}"));
        assert!(!shell.has_text(|text| text.starts_with("D&D Beyond campaign ")));
        shell.capture(&format!("party-sheet-review__02-both__{w}x1080"));
        shell.click(&format!("Open Sync for {second}"));
        shell.expect_unclipped("Check now");
        assert!(!shell.read_app(|app| app.party.combat().unwrap().enabled));
        shell.update_app(|app| app.settings.simulate(Account::NotConnected));
        shell.click("Review sheet changes");
        assert!(shell.shows_text("HP: 57/62 HP, 5 temporary HP"));
        shell.click(&format!("Discard changes to {first}"));
        shell.expect_unclipped("Keep changes");
        shell.expect_unclipped("Discard changes");
        shell.capture(&format!("party-sheet-review__03-offline__{w}x1080"));
        shell.click("Keep changes");
        shell.expect_unclipped("Connect D&D Beyond");
        shell.click("Connect D&D Beyond");
        assert_eq!(shell.page(), Page::Settings);
        // Recover over the same local files with no session. A still needs a
        // choice after permission changes. Its reply cannot end B's edit.
        let mut shell = shell.restart(&name, crate::gui::harness::Exit::Crash);
        shell.click("Party");
        assert_eq!(shell.read_app(|app| app.party.pending_sheets().count()), 2);
        shell.click("Review sheet changes");
        shell.expect_unclipped("Back to the party");
        shell.click("Session");
        shell.expect_unclipped("Sheet changes");
        shell.click("Sheet changes");
        assert_eq!(shell.page(), Page::Party);
        // An empty offline cache does not prove a character left the party.
        shell.wait_until("the cache has settled", |root| {
            !root.app.party.reader.loading()
        });
        shell.update_app(|app| app.party.reader.sheets.clear());
        assert!(shell.read_app(|app| {
            let sheets = app.party.pending_sheets().collect::<Vec<_>>();
            sheets.len() == 2
                && sheets
                    .iter()
                    .all(|sheet| sheet.advice.starts_with("Connect"))
        }));
        assert!(shell.shows_text("HP: 57/62 HP, 5 temporary HP"));
        assert!(shell.shows_text("HP: 58/62 HP, 6 temporary HP"));
        shell.update_app(|app| app.settings.simulate(Account::Connected));
        shell.wait_until("the party is available again", |root| {
            root.app.party.reader.sheets.contains_key(&a)
        });
        shell.click(&format!("Open Sync for {first}"));
        assert!(
            !shell.read_app(|app| app.party.combat_sync()),
            "recovery must keep sync off"
        );
        shell.click("Combat sync");
        assert!(
            shell.read_app(|app| [&a, &b].iter().all(|id| {
                app.party
                    .combat_for(id)
                    .is_some_and(|sync| sync.enabled && !sync.ready())
            })),
            "both wait for fresh reads"
        );
        shell.update_app(|app| {
            let id = a.parse::<u64>().unwrap();
            app.party.simulate_sheet_read(
                62,
                &serde_json::json!({
                    "id":id, "canEdit":false,"removedHitPoints":2,"temporaryHitPoints":1
                }),
            );
        });
        assert_eq!(values(&mut shell, "hp", "removedHitPoints"), 5);
        assert!(shell.read_app(|app| app.party.combat().unwrap().read_only()));
        assert!(shell.shows_text("HP conflict"));
        shell.capture(&format!("party-sheet-review__04-permission__{w}x1080"));
        shell.click("Use D&D Beyond values");
        assert_eq!(values(&mut shell, "hp", "removedHitPoints"), 2);
        assert_eq!(shell.read_app(|app| app.party.pending_sheets().count()), 1);
        shell.click(&format!("id:party-member-{b}"));
        assert!(shell.read_app(|app| app.party.combat().unwrap().enabled));
        shell.expect_unclipped("Check now");
        shell.update_app(|app| {
            let reader = &mut app.party.reader;
            reader.simulate_roster(
                reader
                    .members
                    .iter()
                    .filter(|m| m.id != b)
                    .cloned()
                    .collect(),
            );
        });
        assert_eq!(
            shell.read_app(|app| app.party.reader.selected.clone()),
            Some(a.clone())
        );
        shell.click("Review sheet changes");
        assert!(shell.shows_text("HP: 58/62 HP, 6 temporary HP"));
        assert!(!shell.has_target(&format!("Open Sync for {second}")));
        shell.capture(&format!("party-sheet-review__05-removed__{w}x1080"));
        shell.click_through(&[&format!("Discard changes to {second}"), "Discard changes"]);
        assert!(!shell.read_app(|app| app.party.unconfirmed()));
        assert!(shell.close_window());
    }
}

#[test]
fn party_sheet_campaigns() {
    use crate::fixtures::{CAMPAIGN, QUIET_CAMPAIGN, REMOTE_CAMPAIGN};
    for w in [960., 1920.] {
        let name = format!("party-sheet-campaigns-{w}");
        let mut shell = signed_in(&name, gpui::size(px(w), px(1080.)));
        let (id, record, other) = shell.read_app(|app| {
            let id = app.party.reader.selected.clone().unwrap();
            let other = app
                .campaigns
                .all()
                .iter()
                .find(|c| c.name == QUIET_CAMPAIGN)
                .unwrap()
                .id;
            (id.clone(), app.party.sheet(&id).unwrap().clone(), other)
        });
        read_sheet(&mut shell);
        shell.click_through(&["Sync", "Decrease Current HP"]);
        // The same remote character can move to a second local campaign.
        // Leave the first with no link and switch before its next timer.
        shell.update_app(|app| app.campaigns.link(None).unwrap());
        shell.click("Review sheet changes");
        assert!(shell.shows_text("HP: 57/62 HP, 5 temporary HP"));
        assert!(shell.shows_text("Link the original D&D Beyond campaign to compare these values."));
        shell.capture(&format!("party-sheet-campaigns__01-unlinked__{w}x1080"));
        let cache = crate::hermetic::character_cache().unwrap();
        cache.save(other, &record).unwrap();
        cache
            .save_roster(other, REMOTE_CAMPAIGN, std::slice::from_ref(&id))
            .unwrap();
        shell.click_through(&["id:active-campaign", QUIET_CAMPAIGN]);
        shell.update_app(|app| app.campaigns.link(Some(REMOTE_CAMPAIGN.into())).unwrap());
        shell.wait_until("same character in a different local campaign", sheet_ready);
        assert_eq!(
            shell.read_app(|app| app.party.reader.selected.clone()),
            Some(id)
        );
        assert!(!shell.read_app(|app| app.party.unconfirmed()));
        read_sheet(&mut shell);
        shell.click_through(&[
            "Sync",
            "Increase Temporary HP",
            "id:active-campaign",
            CAMPAIGN,
        ]);
        shell.click("Review sheet changes");
        assert!(shell.shows_text("HP: 57/62 HP, 5 temporary HP"));
        assert!(!shell.shows_text("HP: 58/62 HP, 6 temporary HP"));
        shell.click_through(&["id:active-campaign", QUIET_CAMPAIGN]);
        shell.click("Review sheet changes");
        assert!(shell.shows_text("HP: 58/62 HP, 6 temporary HP"));
        assert!(!shell.shows_text("HP: 57/62 HP, 5 temporary HP"));
        shell.capture(&format!("party-sheet-campaigns__02-returned__{w}x1080"));
        shell.press("ctrl-q");
        assert!(shell.click_to_close("Close now"));
    }
}

/// The sheet's numbers roll: an ability's modifier, a save and a skill ask for their roll,
/// which the frame logic makes a preview away from the run.
#[test]
fn sheet_numbers_roll() {
    use crate::gui::kit::probe;
    use splat::content::dice_text::{D20, RollLink};

    let mut shell = party("party-rolls");
    let (name, check, bonus) = shell.read_app(|app| {
        let id = app
            .party
            .reader
            .selected
            .clone()
            .expect("a selected member");
        let sheet = &app.party.reader.sheets[&id];
        (
            sheet.definition.splat_name.clone(),
            sheet
                .stat("strength_modifier")
                .expect("a strength modifier"),
            sheet.stat("skill_survival").expect("a Survival bonus"),
        )
    });
    let number = format!("Strength {}", crate::design::signed(check));
    let score = shell
        .texts()
        .into_iter()
        .find(|(words, _)| words == "Str: 18")
        .expect("the score")
        .1;
    assert!(
        shell
            .expect_bounds(&number, "the Strength check")
            .contains(&score.center()),
        "the score rolls too"
    );
    shell.click_at(score.center());
    let strength = RollLink::d20(D20::Check, check, "Strength");
    let rolled = shell.read(|root| {
        crate::rolls::plain::preview_words(&root.ctx, &selected_sheet(root), &[&strength])
    });
    assert!(rolled.is_some(), "the press made a preview roll for {name}");
    shell.expect_unclipped(&rolled.unwrap()[0]);
    shell.capture("party-rolls__02-check__1200x800");
    shell.click("id:rail-preview");
    assert!(shell.has_text(|words| words.contains(&name) && words.contains("Strength check")));
    shell.press("escape");

    let skill = format!("Survival {}", crate::design::signed(bonus));
    assert!(
        shell.shows_text("Survival"),
        "the last skill fits in a desk window"
    );
    shell.click("World");
    shell.expect_no_target("id:rail-preview", "leaving the page ends the preview");
    // Keep the scroll and focus check in a window where the last skill starts below the fold.
    let mut shell = Shell::sized("party-rolls", Seed::Campaign, 960.0, 640.0);
    shell.click("Party");
    shell.wait_until("the first sheet", sheet_ready);
    let (bounds, view) = probe::find_in_view(&skill).expect("the last skill");
    assert!(
        bounds.top() >= view.bottom(),
        "Survival starts below the pane"
    );
    let (bounds, view) = (0..60)
        .find_map(|_| {
            shell.press("tab");
            probe::focused().filter(|(focus, _)| Some(*focus) == probe::find(&skill))
        })
        .expect("Tab reaches Survival");
    // GPUI places the probe inside the border. The ring must also fit in the pane.
    let bounds = bounds.dilate(crate::gui::theme::FOCUS_WIDTH);
    assert_eq!(bounds.intersect(&view), bounds, "Tab shows the whole roll");
    let path = shell.capture("party-rolls__01-focused-skill__960x640");
    shell.expect_focus_ring(&path, &skill);
    shell.press("enter");
    let link = RollLink::d20(D20::Skill, bonus, "Survival");
    let result = shell
        .read(|root| crate::rolls::plain::preview_words(&root.ctx, &selected_sheet(root), &[&link]))
        .expect("Enter previews Survival");
    shell.expect_unclipped(&result[0]);
    assert_eq!(
        shell.expect_unclipped(&skill),
        bounds.dilate(-crate::gui::theme::FOCUS_WIDTH)
    );
    shell.capture("party-rolls__03-skill__960x640");
}

/// Technical details: the character check, the optional rules and the campaign content counts.
#[test]
fn technical_details() {
    // A tall window, so the section at the sheet's end is in view without a scroll.
    let mut shell = Shell::with_size(
        "party-technical",
        Seed::Campaign,
        gpui::size(gpui::px(1200.0), gpui::px(2000.0)),
    );
    shell.click("Party");
    shell.wait_until("the first sheet", sheet_ready);
    shell.click("Technical details");
    assert!(shell.read(|root| root.pages.party.checked.is_some()));
    shell.click("Character check");
    shell.capture("party__09-source-and-parity__1200x2000");
}

/// The party bar on the Session page during the fixture's fight: every member whole, fitted by
/// measured widths; while the fight is open, an item keeps its width when its HP gets shorter,
/// so nothing after it moves back (scenario `party-bar-crowded`).
#[test]
fn party_bar_holds_through_a_fight() {
    let mut shell = Shell::new("party-bar-crowded", Seed::Campaign);
    crowded_fight(&mut shell);
    shell.capture("party-bar-crowded__01-three-bloodied__1200x800");
    // The items are measured as they are drawn, so the room after them holds the source's
    // full words.
    shell.expect_bounds("From the open fight", "the source shows in full");
    // A member out of the fight: its own hover names its own source, and the bar's source
    // says the members' sources differ.
    shell.read_app(|app| {
        use splat_party::party_bar::HpFrom;
        let party = &app.party;
        let mut run = app.encounters.run().expect("the run").party_now();
        let out = *run.keys().next().expect("a member in the fight");
        run.remove(&out);
        let glances = party.glances(&run);
        assert!(glances.iter().any(|glance| glance.hp_from == HpFrom::Fight));
        let apart = glances
            .iter()
            .find(|glance| glance.hp_from != HpFrom::Fight)
            .expect("the member out of the fight");
        assert_eq!(
            &apart.stats()[..2],
            &[("AC", apart.ac), ("PP", apart.perception)],
            "the Session bar and DM screen present AC and PP in the Party list's order"
        );
        assert!(
            apart.facts()[0].ends_with(&format!(" · {}", apart.hp_from.words())),
            "its hover names its own source: {}",
            apart.facts()[0]
        );
        assert!(!apart.facts()[0].contains(HpFrom::Fight.words()));
        assert_eq!(
            party.glance_source(&glances).word,
            "From the open fight, else as each sheet says"
        );
        // A member sitting this fight out can still have HP from an earlier one.
        let mut glances = glances;
        let earlier = glances
            .iter_mut()
            .find(|glance| glance.hp_from != HpFrom::Fight)
            .unwrap();
        earlier.hp = Some(5);
        earlier.hp_from = HpFrom::Tonight;
        assert!(earlier.facts()[0].ends_with(HpFrom::Tonight.words()));
        let source = party.glance_source(&glances);
        assert_eq!(
            (source.word.as_str(), source.short),
            ("HP sources vary by character", "Mixed HP")
        );
    });
    let widths = |shell: &mut Shell| {
        shell.read(|root| {
            let hold = root.pages.party.bar_hold.as_ref().expect("a fight's hold");
            format!("{hold:?}")
        })
    };
    let before = widths(&mut shell);
    // Brannoch Vale's temporary HP goes: his item has less to show.
    shell.update_app(|app| {
        let run = app.encounters.run_mut().expect("the run");
        let at = run
            .state
            .participants
            .iter()
            .position(|p| p.name == "Brannoch Vale")
            .expect("Brannoch Vale");
        run.run_command(crate::encounter_run::Command::TempHp(at, 0));
    });
    assert_eq!(
        shell.read_run(|run| {
            run.state
                .participants
                .iter()
                .find(|p| p.name == "Brannoch Vale")
                .map(|p| p.temporary_hp)
        }),
        Some(0)
    );
    let after = widths(&mut shell);
    assert_eq!(
        before, after,
        "the bar holds its level and widths in the fight"
    );
    shell.click_starting("Iselle Marrowind · HP ");
    shell.click("Spells");
    shell.type_in("Filter this page", "light");
    shell.click("Session");
    shell.click_starting("Oren Thistlewick · HP ");
    shell.expect_no_target("Filter this page", "Oren has a short list");
    assert!(
        shell.shows_text("Bless"),
        "Oren’s spells ignore Iselle’s filter"
    );
    shell.click_starting("Iselle Marrowind · ");
    assert!(
        shell.shows_text("Fire Bolt"),
        "a member change cleared the filter"
    );
    shell.click("Add a character");
    shell.type_in("Name", "Mira");
    shell.click("Session");
    shell.click_starting("Oren Thistlewick · HP ");
    assert_eq!(
        shell.read_app(|app| app.party.by_hand.form.as_ref().unwrap().form.name.clone()),
        "Mira"
    );
    assert!(shell.shows_text(splat_party::members::SAVE_OR_DISCARD));
}

/// The fixture's saved run open with three of five players Bloodied and two with temporary HP,
/// then the Session page with the party bar shown and its fight's hold made.
fn crowded_fight(shell: &mut Shell) {
    // A settled shell has the party's sheets: the harness waits for their read in flight
    // (`Shell::settle`).
    assert!(
        shell.read_app(|app| app.party.has_members() && !app.party.reader.loading()),
        "the party's sheets are read before the first step"
    );
    shell.update(|root, _, cx| {
        let campaign = root.app.campaigns.active_campaign().expect("a campaign");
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
        root.app.sessions.party_bar = Some(true);
        // Kestrel is already Bloodied. Two more make three of five; two keep temporary HP.
        let run = root.app.encounters.run_mut().expect("the run");
        for (name, damage) in [("Iselle Marrowind", 8), ("Oren Thistlewick", 23)] {
            let at = run
                .state
                .participants
                .iter()
                .position(|p| p.name == name)
                .expect("a party member");
            let p = &run.state.participants[at];
            let (hp, max) = (p.hp().map(|hp| hp - damage), p.max_hp);
            run.run_command(crate::encounter_run::Command::Health(at, hp, max));
        }
        root.show_page(Page::Run, cx);
    });
    shell.click("Session");
    assert_eq!(shell.page(), Page::Sessions);
    // The party's sheets are read before a frame settles (`Shell::settle`), so the bar shows.
    assert!(
        shell.read(|root| root.pages.party.bar_hold.is_some()),
        "the party bar shows and holds the fight's widths"
    );
}

/// When the window is too narrow for every player, `N more` names the rest. It is a keyboard
/// stop, as each player is reached from the keyboard.
#[test]
fn party_bar_more_takes_keyboard_focus() {
    let mut shell = Shell::with_size(
        "party-bar-crowded",
        Seed::Campaign,
        gpui::size(gpui::px(700.0), gpui::px(640.0)),
    );
    crowded_fight(&mut shell);
    let more = (1..=5)
        .map(|n| format!("{n} more"))
        .find(|words| shell.has_target(words))
        .expect("a narrow bar hides a player behind `N more`");
    // No item is cut: the count ends inside the items' line, which clips.
    let line = shell.expect_bounds("party-bar-items", "the items' line");
    let count = shell.bounds(&more).expect("the count");
    assert!(
        count.right() <= line.right(),
        "`{more}` is whole: {count:?} inside {line:?}"
    );
    let focused = |shell: &mut Shell| {
        shell.update(|root, window, _| {
            root.pages
                .party
                .more_focus
                .as_ref()
                .is_some_and(|focus| focus.is_focused(window))
        })
    };
    let mut presses = 0;
    while !focused(&mut shell) && presses < 60 {
        shell.press("tab");
        presses += 1;
    }
    assert!(focused(&mut shell), "Tab reaches `{more}`");
    // Focus shows the players it hides, as hover does, under the count.
    let list = shell.expect_bounds("party-bar-more-list", "focus shows the hidden players");
    assert!(
        list.top() >= count.bottom(),
        "the list is under `{more}`: {list:?} {count:?}"
    );
    shell.capture("party-bar-crowded__02-more-focused__700x640");
    shell.press("shift-tab");
    let player =
        crate::gui::kit::probe::first_name(|name| name.starts_with("Oren Thistlewick · HP "))
            .expect("the last player before the count");
    assert_eq!(
        player.to_lowercase().matches("from the open fight").count(),
        1,
        "say the source once: {player}"
    );
    let path = shell.capture("party-bar-crowded__03-player-focused__700x640");
    shell.expect_focus_ring(&path, &player);
    shell.press("space");
    assert_eq!(shell.page(), Page::Party);
    assert!(shell.shows_text("Oren Thistlewick"));
}

fn shared_inventory(shell: &mut Shell) {
    shell.update_app(|app| app.settings.simulate(crate::settings::Account::Connected));
    shell.click("Party");
    shell.wait_until("a linked party", sheet_ready);
    shell.update_app(|app| {
        let mut names = vec![
            "Chalk",
            "Hempen rope",
            "Lantern",
            "Piton",
            "Potion of Healing",
            "Rations",
            "Tinderbox",
        ];
        let scrolls = (1..=80)
            .map(|n| format!("Spell scroll {n}"))
            .collect::<Vec<_>>();
        names.extend(scrolls.iter().map(String::as_str));
        app.party.reader.inventory.simulate_containers(&names);
    });
    shell.click("Party inventory");
    shell.settle();
}

#[test]
fn shared_inventory_layout() {
    for (name, adding) in [
        ("party-inventory", false),
        ("party-inventory-catalog", true),
    ] {
        let sizes = crate::gui::harness::layout(
            name,
            Seed::Campaign,
            |shell| {
                shared_inventory(shell);
                if adding {
                    shell.click("Add item");
                }
            },
            |shell| {
                let first = if adding {
                    let back = shell.expect_unclipped("Back to inventory");
                    let splitter = shell.expect_unclipped("Resize party members column");
                    assert!(
                        back.left() >= splitter.right(),
                        "Back to inventory must clear the roster splitter"
                    );
                    shell.expect_unclipped("Search D&D Beyond items");
                    "id:inventory-row-definition-2-1"
                } else {
                    shell.expect_unclipped("Add item");
                    shell.expect_unclipped("Filter party inventory");
                    let bag = shell.expect_unclipped("id:inventory-row-201");
                    let first = shell.expect_unclipped("id:inventory-row-12");
                    let second = shell.expect_unclipped("id:inventory-row-202");
                    assert!(
                        first.top() >= bag.bottom() && first.bottom() <= second.top(),
                        "the lantern belongs under its backpack"
                    );
                    let heading = shell
                        .text_bounds(|s| s == "Backpack #201")
                        .expect("bag name");
                    let item = shell.text_bounds(|s| s == "Lantern").expect("item name");
                    assert!(
                        item.left() >= heading.left() + crate::gui::theme::L,
                        "the item name must sit one level inside its container"
                    );
                    shell.expect_unclipped("id:inventory-row-203");
                    let two = shell.expect_unclipped("id:inventory-row-18");
                    let three = shell.expect_unclipped("id:inventory-row-19");
                    assert!(
                        two.bottom() <= three.top(),
                        "numbered scrolls in reading order"
                    );
                    let detail = shell.text_bounds(|s| s == "4 of 6 charges left").unwrap();
                    let count = shell
                        .texts()
                        .into_iter()
                        .find(|(s, b)| {
                            s == "3" && b.top() >= first.top() && b.bottom() <= first.bottom()
                        })
                        .expect("Lantern quantity")
                        .1;
                    assert!(
                        item.right() <= detail.left() && detail.right() < count.left(),
                        "read name, charges and quantity in order"
                    );
                    assert!(
                        detail.left() - item.left() < px(160.),
                        "the charges belong beside the lantern even on a wide screen"
                    );
                    shell.pointer_batch(vec![pointer::hover(first.center())]);
                    assert_eq!(shell.text_bounds(|s| s == "Lantern"), Some(item));
                    assert_eq!(
                        shell.text_bounds(|s| s == "4 of 6 charges left"),
                        Some(detail)
                    );
                    let input = shell.expect_unclipped("Lantern count in Backpack #201");
                    // The field target starts inside the border. Its words are S further in.
                    assert_eq!(
                        count.left(),
                        input.left() + crate::gui::theme::S,
                        "the number stays in place"
                    );
                    shell.pointer_batch(vec![pointer::hover(bag.center())]);
                    shell.expect_unclipped("Add item to Backpack #201");
                    assert_eq!(shell.text_bounds(|s| s == "Backpack #201"), Some(heading));
                    assert_eq!(shell.text_bounds(|s| s == "Lantern"), Some(item));
                    assert_eq!(shell.expect_unclipped("id:inventory-row-12"), first);
                    "id:inventory-row-10"
                };
                (
                    shell.whole_rows("inventory-row-"),
                    shell.expect_unclipped(first).size.width,
                )
            },
        );
        assert!(
            sizes.minimum.0 > 0
                && sizes.narrow.0 > sizes.minimum.0
                && sizes.compact.0 > sizes.minimum.0
                && sizes.desktop.0 > sizes.compact.0
                && sizes.tall.0 > sizes.desktop.0
                && sizes.full_4k.0 >= sizes.tall.0,
            "a taller inventory shows more complete rows: {sizes:?}"
        );
        assert!(
            sizes.minimum.0 >= 15 && sizes.compact.0 >= 20,
            "one line per item at narrow widths: {sizes:?}"
        );
        if !adding {
            assert!(
                sizes.desktop.0 >= 50 && sizes.tall.0 == 92,
                "long containers use the extra width: {sizes:?}"
            );
        }
        assert!(
            sizes.desktop.1 > sizes.narrow.1
                && sizes.desktop.1 > sizes.compact.1
                && sizes.full_4k.1 >= sizes.tall.1,
            "a wider inventory gives item details more room: {sizes:?}"
        );
    }
    let mut shell = Shell::sized("party-columns", Seed::Campaign, 1920., 1080.);
    shared_inventory(&mut shell);
    let first = shell.expect_unclipped("id:inventory-row-17");
    let next = shell.expect_unclipped("id:inventory-row-57");
    assert!(first.right() < next.left() && first.top() == next.top());
    let lantern = shell.expect_unclipped("id:inventory-row-12");
    let mut quantity = |row: gpui::Bounds<gpui::Pixels>| {
        shell
            .texts()
            .into_iter()
            .find(|(s, b)| s == "3" && row.contains(&b.center()))
            .expect("visible quantity")
            .1
            .left()
    };
    assert!(
        (quantity(lantern) - quantity(first)).abs() <= px(1.),
        "the counts in short groups align with the first column"
    );
    shell.pointer_batch(vec![pointer::hover(next.center())]);
    shell.click("Increase Spell scroll 41 count in Scroll case");
    shell.expect_unclipped("Set to 4");
    shell.capture("party-inventory__columns__1920x1080");
    shell.click("Cancel");
    shell.press("end");
    shell.expect_unclipped("Increase Spell scroll 80 count in Scroll case");
    shell.press("delete");
    assert!(shell.shows_text("Remove Spell scroll 80 from party inventory?"));

    let mut shell = Shell::sized("party-resize", Seed::Campaign, 1600., 900.);
    shared_inventory(&mut shell);
    let drag = |shell: &mut Shell, by| {
        let edge = shell
            .expect_unclipped("Resize party members column")
            .center();
        shell.drag(edge, gpui::point(edge.x + px(by), edge.y));
    };
    drag(&mut shell, -180.);
    let right = shell.expect_unclipped("id:inventory-row-57");
    shell.pointer_batch(vec![pointer::hover(right.center())]);
    shell.click("Increase Spell scroll 41 count in Scroll case");
    shell.click("Cancel");
    shell.press("end");
    let end = shell.expect_unclipped("id:inventory-row-96");
    drag(&mut shell, 260.);
    let moved = shell.expect_unclipped("id:inventory-row-96");
    assert!(moved.size.width > end.size.width, "two columns became one");
}

#[test]
fn shared_inventory_changes() {
    let mut shell = Shell::new("party-inventory-changes", Seed::Campaign);
    shared_inventory(&mut shell);
    shell.click("Collapse Scroll case");
    shell.expect_no_target("id:inventory-row-17", "hide the scrolls");
    shell.expect_unclipped("Expand Scroll case");
    shell.capture("party-inventory__collapsed__1200x800");
    shell.click("Filter party inventory");
    shell.type_text("scroll 24");
    shell.expect_unclipped("id:inventory-row-40");
    shell.press("ctrl-a backspace");
    shell.expect_unclipped("Expand Scroll case");
    shell.click("Expand Scroll case");
    shell.expect_unclipped("id:inventory-row-17");
    shell.click("id:inventory-row-201");
    assert!(shell.shows_text("Item details"));
    shell.expect_no_target("id:inventory-send", "a filled bag cannot be removed");
    shell.capture("party-inventory__filled-bag__1200x800");
    shell.click("Close");
    shell.type_in("Filter party inventory", "rope");
    assert_eq!(
        shell.read_app(|app| app.party.reader.inventory.visible()),
        2
    );
    assert!(
        shell.shows_text("Backpack #202") && shell.shows_text("Loose items"),
        "both locations stay visible in search results"
    );
    shell.capture("party-inventory__filtered__1200x800");
    let place = shell.text_bounds(|s| s == "Backpack #202").unwrap();
    shell.press("down down");
    assert_eq!(shell.text_bounds(|s| s == "Backpack #202"), Some(place));
    shell.expect_unclipped("Increase Hempen rope count in Backpack #202");
    assert!(
        shell.shows_text("Backpack #202"),
        "the hovered stack must keep its location"
    );
    shell.replace_in("Hempen rope count in Backpack #202", "0");
    assert!(
        shell.shows_text("Backpack #202"),
        "name the bag before deleting"
    );
    shell.click("Cancel");
    shell.click("Filter party inventory");
    shell.press("ctrl-a");
    shell.type_text("rope");
    shell.click("Add item");
    shell.type_in("Search D&D Beyond items", "rope");
    shell.capture("party-inventory__catalog__1200x800");
    shell.press("down enter");
    shell.expect_unclipped("Add 1");
    shell.capture("party-inventory__add__1200x800");
    shell.press("escape");
    shell.expect_no_target("Add 1", "Escape cancels the add");
    shell.click("id:inventory-row-definition-2-2");
    shell.click("Increase Quantity");
    shell.click("Add 2");
    shell.settle();
    assert!(
        shell.shows_text("Added 2 × Hempen rope."),
        "the add was confirmed"
    );
    shell.expect_unclipped("Back to inventory");
    shell.press("escape");
    assert_eq!(
        shell.read_app(|app| app.party.reader.inventory.query().to_owned()),
        "rope",
        "restore the inventory filter"
    );
    shell.click("Filter party inventory");
    shell.press("down enter");
    shell.expect_unclipped("Remove 1 of 5");
    shell.capture("party-inventory__remove__1200x800");
    shell.press("enter");
    shell.expect_no_target("Remove 1 of 5", "Enter starts on Cancel");
    shell.click("id:inventory-row-11");
    shell.click("Remove 1 of 5");
    shell.settle();
    assert!(
        shell.shows_text("Removed 1 × Hempen rope."),
        "removed one copy"
    );
    assert_eq!(
        shell.read_app(|app| app.party.reader.inventory.row(0).unwrap().limit()),
        4
    );
    shell.click("Refresh party");
    shell.settle();
    assert_eq!(
        shell.read_app(|app| app.party.reader.inventory.row(0).unwrap().limit()),
        4
    );
    shell.click_through(&["id:inventory-row-11", "Whole stack", "Remove 4 of 4"]);
    shell.settle();
    assert!(
        shell.shows_text("Removed 4 × Hempen rope."),
        "the whole stack was removed"
    );
    assert_eq!(
        shell.read_app(|app| app.party.reader.inventory.row(0).unwrap().limit()),
        2,
        "the copy inside the other bag survived"
    );
    shell.press("escape");
    shell.expect_no_target("Add item", "Escape returns to the roster");
    shell.update_app(|app| {
        app.settings
            .simulate(crate::settings::Account::NotConnected)
    });
    shell.settle();
    assert!(
        shell.read_app(|app| app.party.reader.inventory.count().is_none()),
        "a sign-out clears the list"
    );
}

#[test]
fn shared_inventory_container_actions() {
    let mut shell = Shell::sized("party-bags", Seed::Campaign, 960., 640.);
    shared_inventory(&mut shell);
    let hover = |shell: &mut Shell, id: &str| {
        let at = shell.expect_unclipped(id).center();
        shell.pointer_batch(vec![pointer::hover(at)]);
    };
    let destination = |shell: &mut Shell| {
        shell.expect_unclipped("Put in");
        shell.read_app(|app| {
            let splat_party::inventory::Pane::Confirm(change) = app.party.reader.inventory.pane()
            else {
                panic!("expected an add question");
            };
            change.location().map(|bag| bag.id)
        })
    };
    hover(&mut shell, "id:inventory-row-12");
    shell.capture("party-inventory__item-hover__960x640");
    hover(&mut shell, "id:inventory-row-203");
    shell.expect_unclipped("Add item to Belt pouch");
    hover(&mut shell, "id:inventory-row-201");
    shell.capture("party-inventory__bag-hover__960x640");
    shell.click("Add item to Backpack #201");
    assert!(shell.shows_text("Adding to Backpack #201"));
    shell.type_in("Search D&D Beyond items", "rope");
    shell.press("down enter");
    assert_eq!(destination(&mut shell), Some(201));
    shell.press("escape");
    shell.click("id:inventory-row-definition-2-2");
    shell.capture("party-inventory__bag-add__960x640");
    shell.click("Add 1");
    shell.settle();
    assert!(shell.shows_text("Added 1 × Hempen rope to Backpack #201."));
    shell.click("id:inventory-row-definition-2-2");
    assert_eq!(destination(&mut shell), Some(201), "repeat in the same bag");
    shell.press("escape");
    shell.click("Back to inventory");
    shell.click("id:inventory-row-206");
    shell.click("Remove item");
    shell.settle();
    shell.click("Dismiss inventory result");
    let last = shell.whole_rows("inventory-row-") - 12;
    let last_id = format!("id:inventory-row-{}", 16 + last);
    hover(&mut shell, &last_id);
    shell.click(&format!(
        "Increase Spell scroll {last} count in Scroll case"
    ));
    shell.expect_unclipped("Set to 4");
    shell.click("Cancel");
    hover(&mut shell, "id:inventory-row-16");
    shell.expect_no_target(
        "Increase Tinderbox count in Backpack #202",
        "the item is in use",
    );
    hover(&mut shell, "id:inventory-row-12");
    shell.expect_unclipped("Increase Lantern count in Backpack #201");
    shell.capture("party-inventory__hover__960x640");
    shell.click("Increase Lantern count in Backpack #201");
    shell.capture("party-inventory__adjust__960x640");
    assert!(
        shell.read_app(|app| app
            .party
            .reader
            .inventory
            .adjustment()
            .is_some_and(|(i, n)| i.id == 12 && n == 4)),
        "expected 4 on the Lantern, found {:?}",
        shell.read_app(|app| format!("{:?}", app.party.reader.inventory.adjustment()))
    );
    shell.expect_unclipped("Set to 4");
    shell.click("Set to 4");
    shell.settle();
    assert!(shell.shows_text("Set Lantern in Backpack #201 to 4."));
    hover(&mut shell, "id:inventory-row-12");
    shell.click("Decrease Lantern count in Backpack #201");
    shell.click("Set to 3");
    shell.settle();
    assert!(shell.shows_text("Set Lantern in Backpack #201 to 3."));
    hover(&mut shell, "id:inventory-row-12");
    shell.replace_in("Lantern count in Backpack #201", "17");
    shell.click("Set to 17");
    shell.settle();
    assert!(shell.shows_text("Set Lantern in Backpack #201 to 17."));
    hover(&mut shell, "id:inventory-row-12");
    shell.replace_in("Lantern count in Backpack #201", "0");
    shell.expect_unclipped("Remove all 17");
    shell.capture("party-inventory__zero__960x640");
    shell.click("Cancel");
    shell.expect_unclipped("id:inventory-row-12");
    shell.click("Add item");
    shell.type_in("Search D&D Beyond items", "rope");
    shell.press("down enter");
    assert_eq!(
        destination(&mut shell),
        None,
        "the general Add starts in Loose items"
    );
    shell.click("Put in");
    shell.capture("party-inventory__destination__960x640");
    shell.click("Backpack #201");
    shell.expect_unclipped("Add 1");
    shell.click("Add 1");
    shell.settle();
    assert!(shell.shows_text("Added 1 × Hempen rope to Backpack #201."));
    shell.click("Back to inventory");
    shell.type_in("Filter party inventory", "Backpack #201");
    assert_eq!(
        shell.read_app(|app| app.party.reader.inventory.visible()),
        5,
        "a bag search includes its four stacks"
    );
    shell.capture("party-inventory__bag-search__960x640");
    shell.click("id:inventory-row-206");
    assert!(shell.shows_text("Backpack #201 · 1 in this stack"));
    shell.click("Remove item");
    shell.settle();
    assert!(shell.shows_text("Removed 1 × Hempen rope from Backpack #201."));
    shell.click("Filter party inventory");
    shell.press("ctrl-a backspace");
    shell.click("id:inventory-row-203");
    shell.press("escape");
    shell.press("delete");
    shell.expect_unclipped("Remove item");
    shell.click("Remove item");
    shell.settle();
    shell.expect_no_target("id:inventory-row-203", "the empty pouch was removed");
    shell.right_click("id:inventory-row-201");
    shell.capture("party-inventory__container-menu__960x640");
    shell.press("escape");
    shell.press("shift-f10 down enter");
    assert!(shell.shows_text("Adding to Backpack #201"));
    shell.click("Back to inventory");
    shell.click("Filter party inventory");
    shell.type_text("absent");
    assert!(shell.shows_text("No items match this search."));
    shell.click("Add item");
    shell.type_in("Search D&D Beyond items", "backpack");
    shell.press("down enter");
    shell.expect_no_target("Put in", "containers cannot go inside another container");
    shell.click("Add 1");
    shell.settle();
    shell.click("Back to inventory");
    shell.click("Filter party inventory");
    shell.press("ctrl-a backspace");
    shell.expect_unclipped("id:inventory-row-206");
    hover(&mut shell, "id:inventory-row-12");
    shell.replace_in("Lantern count in Backpack #201", "0");
    shell.click("Remove all 17");
    shell.settle();
    shell.expect_no_target("id:inventory-row-12", "a confirmed zero removes that stack");
}
