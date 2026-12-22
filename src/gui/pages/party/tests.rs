//! Party: screenshots of the `party`, `party-bar-crowded` and `empty` scenarios' main
//! states, and the page's flows (choose a member, change the sheet's page, open an entry).
use crate::Page;
use crate::fixtures::Seed;
use crate::gui::harness::pointer;
use crate::gui::harness::{Query, Shell};
use gpui::px;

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

impl Shell {
    #[track_caller]
    fn expect_member(&mut self, id: &str, reason: &str) {
        assert_eq!(
            self.read_app(|app| app.party.reader.selected.clone())
                .as_deref(),
            Some(id),
            "{reason}"
        );
    }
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
    let with_temp =
        crate::gui::kit::probe::unique_name(|name| name.starts_with("Brannoch Vale · "))
            .expect("Brannoch's row");
    assert!(
        with_temp.contains(" · HP 58/62 · Temp HP 5 · AC 19 · Passive Perception "),
        "the row speaks the shield value in play order: {with_temp}"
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
    shell.update_app(|app| {
        use std::collections::BTreeMap;
        let party = &mut app.party;
        let [a, b] = [0, 1].map(|i| party.sheet(&members[i]).unwrap().definition.splat_id);
        let mut tonight = splat_party::party::Tonight::new(0, false);
        tonight.after_fight(
            uuid::Uuid::from_u128(1),
            "Bridge",
            BTreeMap::from([(a, (7, 1))]),
        );
        tonight.after_fight(
            uuid::Uuid::from_u128(2),
            "Cave",
            BTreeMap::from([(b, (4, 0))]),
        );
        party.set_tonight(Some(tonight));
        let bars = party.glances(&Default::default());
        assert_eq!(party.glance_source(&bars).short, "Mixed HP");
        assert!(bars[0].facts()[0].ends_with("after Bridge"));
        assert!(bars[1].facts()[0].ends_with("after Cave"));
    });
    shell.expect_words("HP from Bridge. Sync shows the D&D Beyond sheet.");
    let row = shell.target_starting("Iselle Marrowind · ");
    assert!(row.ends_with("HP from Cave"), "{row}");
    shell.capture("party__01b-hp-by-character__1200x800");
    shell.update_app(|app| {
        app.party.set_tonight(None);
    });
    shell.click(&format!("id:party-member-{}", members[1]));
    shell.expect_member(&members[1], "selected member");
    shell.capture("party__02-second-character__1200x800");
    shell.click(&format!("id:party-member-{}", members[0]));
    shell.press("down");
    shell.expect_member(
        &members[0],
        "the list cursor can move without opening a sheet",
    );
    shell.press("alt-left");
    assert_eq!(shell.page(), Page::Party);
    shell.expect_member(
        &members[1],
        "Back returns to the last explicitly opened sheet",
    );
    // The pressed row has the keyboard's place: Up and Enter open the first member, by id.
    focus_ribbon(&mut shell);
    shell.press("up");
    shell.capture("party__03-member-focused__1200x800");
    shell.press("enter");
    shell.expect_member(&members[0], "Up and Enter open the first member");
    shell.click(&format!("id:party-member-{}", members[1]));
    for (tab, page, step) in [
        ("Stat block", 0, "04-page-stat-block"),
        ("Equipment", 3, "06-page-equipment"),
        ("Features", 4, "07-page-features"),
        ("Background", 5, "08-page-background"),
    ] {
        shell.click(tab);
        assert_eq!(shell.read(|root| root.pages.party.page), page, "{tab}");
        if tab == "Stat block" {
            shell.expect_unclipped("Shield");
            assert!(!shell.shows_text("Prepared"));
        }
        shell.capture(&format!("party__{step}__1200x800"));
        if tab == "Stat block" {
            shell.expect_unclipped("Attacks 2");
            shell.expect_words("1 under Spellcasting");
            tab_to_entry(&mut shell, "Dagger");
            shell.press("enter");
            shell.expect_target("Sheet roll", "attacks answer under the sheet name");
            shell.expect_unclipped("id:rail-preview");
            shell.capture("party__04b-attack-preview__1200x800");
        }
    }
    shell.click("Stat block");
    // Two descriptions, nine usable attacks and an imported attack with no roll.
    shell.update_app(|app| {
        let id = app.party.reader.selected.clone().unwrap();
        let mut sheet = app.party.sheet(&id).unwrap().clone();
        sheet.source.raw["customActions"] = serde_json::json!([{"name": "Disengage"}]);
        sheet.source.raw["spells"]["class"][1]["definition"]["concentration"] = false.into();
        add_cantrip(&mut sheet);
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
        app.party.take_read(sheet);
    });
    shell.click("Filter stat block");
    shell.expect_bounds("Attacks 9", "only rollable tiles count");
    shell.expect_bounds("Action descriptions 2", "descriptions count separately");
    let no_matches = "No actions, spells or traits match. Try fewer words.";
    shell.type_in("Filter this page", "fire bolt");
    shell.expect_unclipped("Attacks 1");
    shell.expect_words("Action descriptions 0");
    shell.expect_no_target("Dagger", "the filter hides the first tile");
    assert!(!shell.shows_text(no_matches), "the attack matches");
    shell.capture("party__04c-filtered-attack__1200x800");
    for search in ["2d10", "120 ft"] {
        shell.replace_in("Filter this page", search);
        shell.expect_unclipped("Fire Bolt");
    }
    shell.replace_in("Filter this page", "disengage");
    shell.expect_words("Attacks 0");
    shell.expect_unclipped("Action descriptions 1");
    shell.expect_words("Disengage");
    assert!(!shell.shows_text(no_matches), "the description matches");
    shell.replace_in("Filter this page", "illusion");
    shell.expect_unclipped("Ash Veil · 30 ft · Action · Concentration · School: Illusion");
    shell.replace_in("Filter this page", "concentration");
    shell.expect_bounds("Cantrips 1", "a negative concentration fact is not a match");
    shell.expect_unclipped("Ash Veil · 30 ft · Action · Concentration");
    shell.replace_in("Filter this page", "not on this sheet");
    shell.expect_words(no_matches);
    shell.expect_unclipped("Clear sheet search");
    shell.click("Filter this page");
    shell.press("ctrl-a backspace");
    shell.expect_bounds("Attacks 9", "clearing restores the available tiles");
    shell.click("Stat block");
    // Offline, the connection link replaces Refresh.
    shell.expect_unclipped("Connect D&D Beyond");
    shell.expect_no_target("Refresh party", "one way to connect");
    shell.expect_words("Not connected · Sync paused · Last read 3 h ago");
    shell = shell.reopen("party");
    shell.wait_until("the roster on restart", sheet_ready);
    shell.expect_member(&members[1], "the second sheet opens again after a restart");
    shell.update_app(|app| {
        let reader = &mut app.party.reader;
        reader.simulate_roster(vec![reader.members[0].clone()]);
    });
    shell.wait_until("the replacement roster", sheet_ready);
    shell.expect_member(&members[0], "the remembered character left this party");
}

/// A full party overflows at every window width. Keep both ends real sheets:
/// a jump, wheel or key must reach the same sheet as a click.
fn full_ribbon(shell: &mut Shell) {
    shell.update_app(|app| app.settings.simulate(crate::settings::Account::Connected));
    shell.click("Party");
    shell.wait_until("the first linked sheet", sheet_ready);
    shell.update_app(|app| {
        let members = &mut app.party.reader.members;
        let last = members.pop().unwrap();
        for n in members.len()..79 {
            members.push(splat_party::party_sync::Member {
                id: (9200000 + n).to_string(),
                name: format!("Player {n}"),
                level: Some(3),
            });
        }
        members.push(last);
        app.party.reader.glances_changed();
        let mut wizard = app.party.sheet("9100002").unwrap().clone();
        for (level, left, max) in [(1, 3, 4), (2, 0, 3), (3, 2, 2)] {
            let key = format!("spell_slots_{level}");
            wizard.definition.splat_resources.insert(
                key.clone(),
                splat_content::combat::Pool {
                    name: format!("Level {level} spell slots"),
                    level: Some(level),
                    kind: Some("spell_slot".to_owned()),
                    initial: None,
                    max,
                },
            );
            wizard.initial.resources.insert(key, left);
        }
        app.party.take_read(wizard);
    });
    shell.click_starting("Iselle Marrowind · ");
}

/// The sheet at the six sizes: the ribbon, the scores, the skills in reading order, the
/// actions and the spells keep clear of each other, and a larger window shows more.
#[test]
fn linked_sheet_layout() {
    let views =
        crate::gui::harness::layout("party-overview", Seed::Campaign, full_ribbon, |shell| {
            let view = shell.expect_unclipped("party-sheet-body");
            let ribbon = shell.expect_unclipped("Party members");
            let bag = shell.expect_unclipped("Party inventory");
            let tab = shell.expect_unclipped("Stat block");
            assert!(ribbon.right() <= bag.left() && ribbon.bottom() <= tab.top());
            let order = shell.read_app(|app| {
                let party = &app.party;
                splat_party::party::skill_order(
                    party.sheet(party.selected_sheet().unwrap()).unwrap(),
                )
            });
            let visible = if shell.size().height == px(640.) {
                16
            } else {
                18
            };
            let skills: Vec<_> = order[..visible]
                .iter()
                .map(|index| shell.expect_unclipped(&format!("party-skill-row-{index}")))
                .collect();
            let score = shell.expect_unclipped("party-score-strength");
            assert!(score.right() < skills[0].left() && skills[0].right() <= tab.left());
            assert!(
                skills
                    .windows(2)
                    .all(|rows| rows[0].bottom() <= rows[1].top())
            );
            let actions = shell.expect_bounds("Party actions", "the action group");
            let casting = shell.expect_bounds("Party spellcasting", "the spell group");
            assert_eq!(
                actions.right() <= casting.left() && casting.top() == actions.top(),
                shell.size().width >= px(1920.),
                "the wider sheet fits spellcasting beside actions: {actions:?}, {casting:?}"
            );
            shell.expect_unclipped("Level 1 spell slots · 3/4 remaining");
            shell.expect_unclipped("Level 2 spell slots · 0/3 remaining");
            shell.click("Fire Bolt");
            shell.settle();
            let reader = shell.expect_unclipped("Spell reader");
            assert!(reader.top() >= shell.expect_unclipped("party-sheet-body").bottom());
            shell.expect_unclipped("Fire Bolt");
            shell.capture_step("party-spell-reader__layout");
            shell.click("Close spell");
            for tab in ["Equipment", "Features", "Background"] {
                shell.click(tab);
                shell.capture_step(&format!("party-sheet-{}__layout", tab.to_lowercase()));
            }
            (view.size, shell.whole_rows("party-member-"))
        });
    assert!(
        views.minimum.0.height < views.compact.0.height
            && views.compact.0.height < views.desktop.0.height
            && views.desktop.0.height < views.tall.0.height
    );
    assert!(
        views.minimum.1 > 1
            && views.minimum.1 < views.compact.1
            && views.compact.1 < views.desktop.1
            && views.tall.1 < views.full_4k.1,
        "the ribbon fits more complete cards as it widens: {views:?}"
    );
}
fn focus_ribbon(shell: &mut Shell) {
    shell.update(|root, window, cx| {
        let list = root.pages.party.members.focus_handle(cx, true);
        window.focus(&list, cx);
    });
}

#[test]
fn the_ribbon_scrolls_and_reveals_the_chosen_member() {
    let mut shell = Shell::sized("party-split", Seed::Campaign, 960., 640.);
    full_ribbon(&mut shell);
    let card =
        |shell: &mut Shell, id: &str| shell.expect_unclipped(&format!("id:party-member-{id}"));
    shell.click("Filter spells");
    shell.expect_unclipped("Prepared");
    shell.expect_unclipped("Concentration");
    shell.capture("party-ribbon__spell-filter__960x640");
    shell.click("Prepared");
    shell.expect_no_target("Fire Bolt", "the cantrip needs no preparation");
    shell.expect_unclipped("Magic Missile");
    shell.click_through(&["Clear sheet search", "Casting details"]);
    shell.expect_contains("Spell text shows the printed numbers.");
    shell.click_through(&["Casting details", "Fire Bolt"]);
    shell.expect_words("Hurl a mote of fire at a creature or object.");
    shell.expect_words("Range: 120 ft");
    shell.expect_unclipped("Close spell");
    shell.click("Mage Hand");
    assert!(!shell.shows_text("Hurl a mote of fire at a creature or object."));
    shell.expect_words("A spectral hand appears within range.");
    shell.click("Close spell");
    shell.expect_no_target("Close spell", "the grid gets the space back");
    let first = card(&mut shell, "9100001");
    let next = card(&mut shell, "9100002");
    let kestrel = shell.target_starting("Kestrel Dunmoor · ");
    assert!(
        kestrel.contains("Bloodied") && kestrel.contains("Poisoned"),
        "{kestrel}"
    );
    let chosen =
        |shell: &mut Shell| shell.read_app(|app| app.party.reader.selected.clone().unwrap());
    shell.scroll(
        next.center(),
        gpui::ScrollDelta::Pixels(gpui::point(px(-12.), px(0.))),
        gpui::Modifiers::default(),
    );
    let moved = card(&mut shell, "9100002");
    assert!(moved.left() < next.left() && moved.top() == next.top());
    let last = card(&mut shell, "9100005");
    shell.expect_unclipped("Selected sheet name");
    shell.expect_words("Iselle Marrowind");
    shell.press("left end enter");
    assert_eq!(chosen(&mut shell), "9100005");
    shell.capture("party-ribbon__last-member__960x640");
    shell.press("home right enter");
    assert_eq!(chosen(&mut shell), "9100002");
    assert_eq!(card(&mut shell, "9100001"), first);
    shell.press("alt-left");
    assert_eq!(chosen(&mut shell), "9100005");
    assert_eq!(card(&mut shell, "9100005"), last);
    shell.click("Find a party member");
    shell.type_in("Find a character, class or condition", "poisoned");
    shell.press("down enter");
    assert_eq!(chosen(&mut shell), "9100003");
    card(&mut shell, "9100003");
    // A filter keeps the page's place, also beside Lookup.
    shell.press("ctrl-k");
    shell.expect_unclipped("Sheet comparisons");
    shell.click("Filter stat block");
    let point = shell.expect_unclipped("party-sheet-body").center();
    shell.scroll(
        point,
        gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-120.))),
        Default::default(),
    );
    let before = shell.expect_bounds("party-stats", "the unfiltered overview");
    shell.type_in("Filter this page", "absent");
    shell.expect_words(&crate::design::no_matches("actions, spells or traits"));
    shell.capture("party-ribbon__lookup-empty__960x640");
    shell.click("Clear sheet search");
    assert_eq!(shell.expect_bounds("party-stats", "the overview"), before);
    shell.click("Filter stat block");
    shell.press("ctrl-k escape");
    shell.click_starting("Iselle Marrowind · ");
    shell.update_app(|app| {
        let mut wizard = app.party.sheet("9100002").unwrap().clone();
        let spells = &mut wizard.source.raw["spells"]["class"];
        spells[2]["definition"]["ritual"] = true.into();
        spells.as_array_mut().unwrap().push(serde_json::json!({
            "definition": {"name": "Spiritual Weapon", "level": 2}
        }));
        app.party.take_read(wizard);
    });
    shell.click_through(&["Filter spells", "Ritual"]);
    shell.expect_unclipped("Light · Ritual");
    shell.replace_in("Filter this page", "ritual: missile");
    shell.expect_no_target("Magic Missile", "the name must also satisfy Ritual");
    shell.click_through(&["Filter spells", "Prepared"]);
    shell.expect_unclipped("Magic Missile");
    shell.click_through(&["Filter spells", "All spells"]);
    shell.expect_unclipped("Magic Missile");
    shell.click("Clear sheet search");
    shell.click_through(&["Filter spells", "Ritual"]);
    shell.expect_unclipped("Light · Ritual");
    shell.expect_no_target(
        "Spiritual Weapon",
        "a mention in the spell name is not a tag",
    );
    shell.expect_no_target("Ritual Adept", "the filter shows spells only");
    shell.click("id:party-shared");
    shell.expect_unclipped("Add item");
}

pub(crate) fn add_cantrip(sheet: &mut splat_character::character::EntitySnapshot) {
    sheet.source.raw["spells"]["class"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "prepared": true,
            "definition": {
                "name": "Ash Veil", "level": 0, "school": "illusion", "components": [1, 2],
                "description": "<p>A cloud of ash rises.</p><p><strong>Drifting ash.</strong> The cloud follows a creature you can see within range. While the cloud lasts, each footprint the creature leaves behind fills with grey ash.</p>",
                "range": {"rangeValue": 30}, "concentration": true,
                "activation": {"activationTime": 1, "activationType": 1},
                "damage": {"diceString": "1d4"}
            }
        }));
}

pub(crate) fn read_cantrip(shell: &mut Shell) {
    tab_to_entry(shell, "Ash Veil");
    assert!(!shell.shows_text("Printed damage: 1d4"));
    assert!(!shell.shows_text("A cloud of ash rises."));
    shell.press("enter");
    expect_cantrip(shell);
}

#[derive(Debug)]
pub(crate) struct CantripLayout {
    pub height: gpui::Pixels,
    pub second_level: bool,
}

/// The imported cantrip must read the same in Party and in the linked sheet beside a fight.
fn expect_cantrip(shell: &mut Shell) {
    let words: Vec<_> = shell.visible_words().collect();
    for fact in [
        "Printed damage: 1d4",
        "Range: 30 feet",
        "Concentration: Yes",
        "Casting time: 1 action",
        "Level: Cantrip",
        "School: Illusion",
        "Components: V, S",
        "A cloud of ash rises.",
    ] {
        assert_eq!(
            words.iter().filter(|s| *s == fact).count(),
            1,
            "{fact}: {words:?}"
        );
    }
    assert!(
        !words.iter().any(|s| s.contains("Prepared")),
        "cantrips need no preparation: {words:?}"
    );
}

pub(crate) fn cantrip_layout(shell: &mut Shell) -> CantripLayout {
    expect_cantrip(shell);
    let spell = shell.expect_unclipped("Ash Veil");
    let next = shell.expect_bounds("Magic Missile", "the level one spell after the cantrips");
    CantripLayout {
        height: next.top() - spell.top(),
        second_level: shell.shows_text("Web"),
    }
}

#[test]
fn sheet_entries_keep_their_owner_and_keyboard() {
    let mut shell = party("party-disclosures");
    shell.screen_reader();
    shell.click_starting("Iselle Marrowind · ");
    shell.click("Filter stat block");
    shell.type_in("Filter this page", "light");
    // A nonempty filter has its own Clear button before the first result.
    shell.expect_unclipped("Clear sheet search");
    tab_to_entry(&mut shell, "Light");
    shell.press("enter");
    assert!(
        shell.shows_text("A small object gives light."),
        "Enter opens the filtered spell"
    );
    assert_eq!(shell.accessible("Button", "Light")["expanded"], true);
    shell.capture("party-disclosures__01-spell__1200x800");

    shell.press("space");
    assert_eq!(shell.accessible("Button", "Light")["expanded"], false);
    shell.click("Clear sheet search");
    shell.click("Filter stat block");
    shell.update_app(|app| {
        let id = app.party.reader.selected.clone().unwrap();
        let mut sheet = app.party.sheet(&id).unwrap().clone();
        add_cantrip(&mut sheet);
        sheet.source.raw["spells"]["class"][3]["prepared"] = false.into();
        sheet.source.raw["spells"]["class"][4]["alwaysPrepared"] = true.into();
        sheet.source.raw["spells"]["class"]
            .as_array_mut()
            .unwrap()
            .extend([
                serde_json::json!({"prepared": true, "definition": {"name":"Aegis", "level":1}}),
                serde_json::json!({"definition": {"name":"Arc", "level":1}}),
            ]);
        app.party.take_read(sheet);
    });
    shell.expect_unclipped("Shield · Not prepared");
    shell.expect_unclipped("Magic Missile · Always prepared");
    shell.type_in("Filter this page", "prepared");
    shell.expect_unclipped("Magic Missile · Always prepared");
    shell.expect_no_target("Shield · Not prepared", "prepared means available");
    shell.expect_no_target("Arc · Preparation unknown", "unreported preparation");
    shell.replace_in("Filter this page", "unknown");
    shell.expect_unclipped("Arc · Preparation unknown");
    shell.expect_no_target("Aegis", "the sheet reports this spell as prepared");
    shell.replace_in("Filter this page", "not prepared");
    shell.expect_unclipped("Shield · Not prepared");
    shell.expect_no_target("Magic Missile · Always prepared", "the exact inverse");
    shell.replace_in("Filter this page", "concentration");
    shell.expect_bounds("Cantrips 1", "the hidden details are searchable");
    shell.expect_unclipped("Ash Veil");
    shell.expect_words("30\u{a0}ft ·\u{a0}Action ·\u{a0}Concentration");
    assert!(!shell.shows_text("A cloud of ash rises."));
    shell.capture("party-disclosures__02-cantrip__1200x800");
    shell.click("Filter this page");
    shell.press("ctrl-a backspace");
    read_cantrip(&mut shell);
    shell.click_through(&["Features", "Old Contacts · Background"]);
    let words = "Someone in most towns remembers you and will share news.";
    shell.expect_words(words);
    // Two casters share the same feature. One press per switch, without moving the rows.
    let members = ["Oren Thistlewick · ", "Iselle Marrowind · "].map(|prefix| {
        let target = shell.target_starting(prefix);
        let bounds = shell.expect_bounds(&target, "a visible member");
        (target, bounds)
    });
    for turn in 0..4 {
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
        app.party.take_read(copy);
        [first, second].map(|id| format!("id:party-member-{id}"))
    });
    shell.click_through(&[&first, "Stat block", "Dagger"]);
    let dagger = shell
        .attack_preview("Dagger")
        .expect("the first sheet rolled");
    shell.click(&second);
    assert_eq!(
        shell.attack_preview("Dagger"),
        None,
        "the second sheet has not rolled"
    );
    shell.expect_no_target("id:rail-preview", "the unrolled sheet has no rail result");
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
/// T7: a campaign with no D&D Beyond link has a party made by hand. `New character…` opens a
/// form; Ctrl+S writes the note, and the member is in the list and the party's glances. An edit
/// whose file changed outside Splat keeps the outside words and the DM's values, with the
/// reason. A wrong note in the folder is named and stops only itself.
#[test]
fn a_party_made_by_hand() {
    let mut shell = Shell::sized("party-by-hand", Seed::Campaign, 960., 640.);
    shell.update_app(|app| {
        let _ = app.campaigns.link(None);
    });
    shell.click("Party");
    shell.expect_words("No characters yet");
    shell.capture("party__12-no-party-yet__960x640");
    shell.block_campaign_drafts();
    shell.press("ctrl-n");
    shell.expect_words("Name, level, armor class and maximum HP are required.");
    shell.type_text("Ana Brightwater");
    assert_eq!(
        shell.read_app(|app| app.party.by_hand.form.as_ref().unwrap().form.name.clone()),
        "Ana Brightwater"
    );
    shell.replace_in("Level", "21");
    shell.expect_words("Level must be a whole number from 1 to 20.");
    shell.capture("party__13a-invalid-level__960x640");
    for (field, words) in [
        ("Level", "3"),
        ("Class", "Fighter"),
        ("Armor class", "16"),
        ("Maximum HP", "28"),
        ("Initiative modifier", "+2"),
        ("Passive perception", "13"),
    ] {
        shell.replace_in(Query::under("party-hand-scroll:new", field), words);
    }
    shell.click("Guest");
    shell.capture("party__13-new-character__960x640");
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
    shell.target_starting("Ana Brightwater · Guest · Fighter · Level 3");
    shell.expect_bounds("Delete Ana Brightwater", "the form can delete its note");
    shell.capture("party__14-character-saved__960x640");
    shell.update_app(|app| {
        let member = app.party.by_hand.members()[0].id;
        let mut tonight = splat_party::party::Tonight::new(0, false);
        tonight.after_fight(
            uuid::Uuid::from_u128(1),
            "Bridge Ambush",
            std::collections::BTreeMap::from([(member, (9, 3))]),
        );
        app.party.set_tonight(Some(tonight));
    });
    shell.expect_words("Made by hand · Current HP 9");
    assert!(
        shell
            .target_starting("Ana Brightwater · Guest · ")
            .contains("HP from Bridge Ambush")
    );
    shell.update_app(|app| {
        app.party.set_tonight(None);
    });

    // A clean form follows its note. A dirty form keeps its words and says so.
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
    shell.replace_in("Level", "8");
    shell.outside_change_of(path, original.as_bytes(), |root| {
        root.app.party.by_hand.members()[0].facts.level == Some(3)
    });
    assert_eq!(level(&mut shell), "8", "the typed level stays");
    shell.expect_words("On disk: 3");
    shell.expect_words("Changed on disk");
    shell.press("ctrl-s");
    assert_eq!(level(&mut shell), "8");
    shell.expect_contains("The note changed.");
    let copy = "Characters/Ana (copy).md";
    shell.synced_change_of(copy, original.as_bytes(), |root| {
        root.app.party.by_hand.faults().len() == 2
    });
    assert_eq!(level(&mut shell), "8");
    shell.expect_contains("Two notes hold Ana Brightwater.");
    shell.expect_no_target("Keep my edits", "neither note is the character's");
    shell.capture("party__duplicate-discard__960x640");
    shell.click("Discard my edits");
    assert!(shell.read_app(|app| app.party.by_hand.form.is_none()));
    for note in [path, copy] {
        assert_eq!(std::fs::read_to_string(root.join(note)).unwrap(), original);
    }
    assert!(splat_campaign::file_batch::remove_read(&root.join(copy), original.as_bytes()).is_ok());
    shell.synced_change_of(path, original.as_bytes(), |root| {
        root.app.party.by_hand.members().len() == 1
    });

    // An edit, then an outside change that the app has not read: Save meets it.
    shell.replace_in("Level", "4");
    shell.click("New character…");
    assert!(shell.shows_text(splat_party::members::SAVE_OR_DISCARD));
    let outside = format!("{original}\nWords from another program.\n");
    splat_campaign::file_batch::outside::write(&file, outside.as_bytes()).unwrap();
    shell.press("ctrl-s");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), outside);
    shell.expect_contains("The note changed.");
    assert_eq!(level(&mut shell), "4", "the DM's value stays");
    shell.capture("party__15-changed-on-disk__960x640");
    assert!(
        !shell.update(|root, window, cx| root.should_close(window, cx)),
        "closing would lose the character form"
    );
    shell.click("Keep editing");
    // Loading reads the folder again. Then a note whose level is mistyped lands (a sync, found
    // at the app's check of its files): it is named, and Ana stays.
    shell.click("Load the file");
    shell.synced_change_of(
        "Characters/Broken.md",
        b"---\nsplat_schema: 2\nsplat_id: 0b6c2c58-8f3e-4d0e-9a51-6c6f1b9c0a11\nsplat_kind: creature\nsplat_name: Broken\nsplat_party: {guest: false}\nsplat_creature: {}\nsplat_character: {level: three, species: '', classes: [], checks: [], senses: [], defenses: {}, casting: {}, attacks: {}, features: {}, spells: {}}\n---\n",
        |root| !root.app.party.by_hand.faults().is_empty(),
    );
    assert_eq!(level(&mut shell), "3", "the file's level");
    shell.expect_words("Characters/Broken.md: Level must be a whole number from 1 to 20.");
    shell.capture("party__16-wrong-note__960x640");
    shell.click("Undo discard Ana Brightwater");
    assert_eq!(
        shell.read_app(|app| app.party.by_hand.form.as_ref().unwrap().form.level.clone()),
        "4",
        "Undo discard puts the typed level back"
    );

    // With Lookup open at 960 px, the form takes the list's place.
    shell.press("ctrl-k");
    assert!(
        shell
            .read_root_window(crate::gui::SplatRoot::side_width)
            .is_some(),
        "Lookup is beside the page"
    );
    let name = shell.expect_bounds("Name", "the form's Name field");
    assert!(
        name.size.width >= gpui::px(280.0),
        "the form has room beside Lookup: {name:?}"
    );
    shell.capture("party__17-lookup-open__960x640");
    shell.click("Back to the party");
    assert!(shell.shows_text(splat_party::members::SAVE_OR_DISCARD));
    assert!(
        shell.read_app(|app| app.party.by_hand.dirty()),
        "Back waits for the unsaved level"
    );
    // The outside words are still not in the draft that the Undo put back.
    shell.click_through(&["Load the file", "Back to the party"]);
    assert!(
        shell.read_app(|app| app.party.by_hand.form.is_none()),
        "Back gives the list back"
    );
    shell.press("ctrl-k");
    delete_by_hand(&mut shell, &file);
}

/// Issue 1120
/// member's form has unsaved values. Delete A, delete an unrelated B, Undo A: A's note has its
/// exact bytes back and its row, and B stays deleted. A file that stands at A's path after the
/// Delete stays, and the Undo says why.
fn delete_by_hand(shell: &mut Shell, ana: &std::path::Path) {
    // Ana's form has the undone level 4: Delete waits, and the note stays.
    shell.click("Delete Ana Brightwater");
    assert!(ana.exists(), "the visible Delete waits too");
    assert!(shell.read(|root| root.app.party.by_hand.dirty()));
    focus_ribbon(shell);
    shell.press("home delete");
    assert!(ana.exists(), "Delete waits for the unsaved form");
    shell.click("Load the file");
    // The portrait: the first image the note embeds, found as Obsidian finds it (a short link
    // to a file in another folder of the campaign).
    let mut png = Vec::new();
    image::DynamicImage::new_rgb8(8, 8)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let picture = ana.with_file_name("ana.png");
    splat_campaign::file_batch::outside::write(&picture, &png).unwrap();
    let mut text = std::fs::read_to_string(ana).unwrap();
    text.push_str("\n%% ![[old.png]] %%\n\n`![[old.png]]` in code.\n\n![Ana](ana.png)\n");
    shell.synced_change_of("Characters/Ana Brightwater.md", text.as_bytes(), |root| {
        root.app.party.by_hand.members()[0].portrait.is_some()
    });
    let found = shell.read_app(|app| app.party.glances(&Default::default())[0].portrait.clone());
    assert_eq!(
        found.as_deref(),
        Some(picture.as_path()),
        "the embedded image"
    );
    // The form of a new member keeps its typed values through Ana's Delete and its Undo.
    shell.click("New character…");
    shell.replace_in("Name", "Bram Oakes");
    let typed = |shell: &mut Shell| {
        shell.read(|root| {
            root.app
                .party
                .by_hand
                .form
                .as_ref()
                .map(|draft| draft.form.name.clone())
        })
    };
    let ana_bytes = std::fs::read(ana).unwrap();
    focus_ribbon(shell);
    shell.press("home delete");
    shell.expect_words("Deleted “Ana Brightwater”.");
    assert_eq!(typed(shell).as_deref(), Some("Bram Oakes"));
    shell.capture("party__20-deleted__960x640");
    shell.click("Undo delete Ana Brightwater");
    assert_eq!(std::fs::read(ana).unwrap(), ana_bytes, "the exact bytes");
    assert_eq!(typed(shell).as_deref(), Some("Bram Oakes"));
    shell.target_starting("Ana Brightwater · Guest · ");
    // Review P1-2 of PR 1179: a second note with A's id (a sync conflict). First it comes just
    // before Delete, before the list knows it: Delete reads the folder, removes nothing and
    // says why.
    let copy = ana.with_file_name("Ana (sync copy).md");
    splat_campaign::file_batch::outside::write(&copy, &ana_bytes).unwrap();
    focus_ribbon(shell);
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
    // Then it comes after Delete: A is back in the party from the copy, and A's Undo, which
    // would make two notes with one id, waits with its reason.
    focus_ribbon(shell);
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
    #[allow(clippy::disallowed_methods, reason = "the DM removes the copy")]
    std::fs::remove_file(&copy).unwrap();
    shell.update_app(|app| app.check_files());
    shell.click("Undo delete Ana Brightwater");
    assert_eq!(
        std::fs::read(ana).unwrap(),
        ana_bytes,
        "then Undo puts A back"
    );
    // Delete A from the form. A file another program writes at its path stays.
    shell.click("Delete Ana Brightwater");
    assert!(!ana.exists());
    let outside = b"Words from another program.\n";
    splat_campaign::file_batch::outside::write(ana, outside).unwrap();
    shell.click("Undo delete Ana Brightwater");
    assert_eq!(std::fs::read(ana).unwrap(), outside, "the other file stays");
    assert!(
        shell.has_text(|words| words.contains("already exists. No file was replaced.")),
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
    shell.update_app(receive_sheet);
}

pub(crate) fn receive_sheet(app: &mut crate::Splat) {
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
}

fn values(shell: &mut Shell, key: &str, field: &str) -> serde_json::Value {
    shell.read_app(|app| app.party.combat().unwrap().values()[key][field].clone())
}

pub(crate) fn check_dismiss(shell: &mut Shell, prefix: &str, dismiss: &str) {
    use crate::gui::{kit::measure, theme};
    let (words, at) = shell
        .texts()
        .into_iter()
        .find(|(text, _)| text.contains(prefix))
        .expect("the result");
    let width = shell.read_window(|window, _| measure::width(window, theme::Type::Body, &words));
    let close = shell.expect_unclipped(dismiss);
    assert!(
        close.left() - at.left() <= width + theme::L,
        "Dismiss stays near {prefix}"
    );
}

/// Keep the selected sheet and the roster fixed while the reader refreshes, fails
/// and recovers. Every reply travels through the same queue as an online read.
#[test]
fn party_read_feedback() {
    let mut shell = Shell::new("party-read", Seed::Campaign);
    shell.update_app(|app| app.settings.simulate(crate::settings::Account::Connected));
    shell.click("Party");
    shell.wait_until("the selected sheet", sheet_ready);
    shell.update_app(|app| {
        let reader = &mut app.party.reader;
        reader.errors.insert(
            reader.members[1].id.clone(),
            "The second read failed.".into(),
        );
    });
    let first = shell.read_app(|app| app.party.reader.members[0].clone());
    let second = shell.read_app(|app| app.party.reader.members[1].clone());
    let details = crate::gui::kit::probe::unique_name(|name| {
        name.starts_with(&format!("{} · ", second.name))
    })
    .unwrap();
    assert!(details.contains("Read failed · 3 h ago"), "{details}");
    shell.expect_words("Read failed · 3 h ago");
    let positions = |shell: &mut Shell| {
        [
            "Combat sync",
            "Refresh party",
            "New character…",
            "Stat block",
            &format!("id:party-member-{}", first.id),
        ]
        .map(|name| shell.expect_unclipped(name).origin)
    };
    let before = positions(&mut shell);
    let finish = shell.update_app(|app| app.party.reader.hold_roster());
    assert!(shell.has_text(|s| s.starts_with("Reading…")));
    assert_eq!(positions(&mut shell), before);
    assert!(!shell.shows_text("Already refreshing."));
    shell.capture_step("party-read__refreshing");
    let roster = shell.read_app(|app| app.party.reader.members.clone());
    finish(Ok(roster));
    shell.settle();
    assert_eq!(positions(&mut shell), before);
    shell.click(&format!("id:party-member-{}", second.id));
    shell.expect_contains("The second read failed.");
    assert_eq!(positions(&mut shell), before);
    shell.capture_step("party-read__stale");
    shell.update_app(|app| {
        let record = app.party.sheet(&second.id).unwrap().clone();
        app.party.take_read(record);
    });
    assert!(!shell.has_text(|s| s.contains("The second read failed.")));
    assert_eq!(positions(&mut shell), before);
    shell.update_app(|app| {
        app.party.reader.sheets.remove(&second.id);
    });
    shell.expect_words("Not read yet. Select Refresh party.");
    let finish = shell.update_app(|app| {
        let reader = &mut app.party.reader;
        reader.members.clear();
        reader.sheets.clear();
        reader.selected = None;
        reader.loaded = false;
        reader.hold_roster()
    });
    shell.expect_words("Reading the party…");
    shell.capture_step("party-read__first");
    finish(Err("No roster reply.".into()));
    shell.settle();
    shell.expect_words("Could not read the party");
    assert!(shell.has_text(|s| s.starts_with("No roster reply. Retry in ")));
    assert!(!shell.shows_text("This campaign has no party members"));
    shell.expect_unclipped("New character…");
    shell.expect_unclipped("Refresh party");
    shell.capture_step("party-read__failed");
}

/// The sync editor on the sheet
/// every value has − and +, and each press changes that value in the sync.
#[test]
fn party_sync_editor() {
    let mut shell = signed_in("signed-in", gpui::size(px(960.), px(640.)));
    shell.click("Sync");
    shell.expect_words("Reading sheet…");
    let owner = shell.read_app(|app| app.party.selected_owner().unwrap());
    let target = shell.update_app(|app| {
        app.party.simulate_sheet_read(
            62,
            &serde_json::json!({
                "id": owner.character, "canEdit": true, "removedHitPoints": 62, "temporaryHitPoints": 0
            }),
        );
        app.party
            .reader
            .member_name(&owner.character.to_string())
            .to_owned()
    });
    shell.expect_no_target("Sheet conditions", "no values for this group");
    let waiting =
        |shell: &mut Shell| shell.read_app(|app| app.party.combat().unwrap().awaiting_action());
    shell.click("Restore to life…");
    assert!(shell.has_text(|s| s.contains(&target) && s.contains("D&D Beyond")));
    shell.click("Full HP");
    shell.expect_unclipped("Restore full HP");
    shell.capture("signed-in__05b-restore-life__960x640");
    shell.press("escape");
    shell.expect_no_target("Restore full HP", "Escape cancels the review");
    shell.click("Long rest…");
    shell.expect_unclipped("Take long rest");
    shell.capture("signed-in__05c-long-rest__960x640");
    shell.press("escape");
    assert!(!waiting(&mut shell), "a review sends nothing");
    read_sheet(&mut shell);
    shell.expect_words("Matched at last read");
    shell.expect_words("Connected · Combat sync on · Last read 3 h ago");
    shell.expect_no_target("Spell slots spent", "this fighter has no spell slots");
    shell.capture("signed-in__07-party-sync-editable__960x640");
    // A read, its reply and a failed read leave every control in its place.
    let controls = |shell: &mut Shell| {
        [
            "Read now",
            "Decrease Current HP",
            "Increase Temporary HP",
            "Combat sync",
            "Refresh party",
        ]
        .map(|name| shell.expect_unclipped(name))
    };
    let before = controls(&mut shell);
    let finish = shell.update_app(|app| app.party.editor_mut(owner).unwrap().hold_read());
    shell.expect_words("Reading…");
    assert_eq!(controls(&mut shell), before, "the read");
    shell.update_app(|app| finish(app.party.editor_mut(owner).unwrap()));
    shell.update_app(|app| {
        app.party
            .editor_mut(owner)
            .unwrap()
            .simulate_read_error("No reply from this sheet.")
    });
    assert_eq!(controls(&mut shell), before, "a failed read");
    shell.expect_words("Read failed · Last read 3 h ago");
    shell.expect_words("No reply from this sheet.");
    shell.capture("signed-in__09-sync-error__960x640");
    let other = shell.read_app(|app| app.party.reader.members[1].id.clone());
    shell.click(&format!("id:party-member-{other}"));
    shell.expect_words("Read failed · 3 h ago");
    assert!(!shell.shows_text("No reply from this sheet."));
    shell.click(&format!("id:party-member-{}", owner.character));
    shell.click("Read now");
    read_sheet(&mut shell);
    assert!(!shell.shows_text("No reply from this sheet."));
    // A rest whose reply is lost is never sent again.
    shell.update_app(|app| {
        let sync = app.party.editor_mut(owner).unwrap();
        sync.open_rest(true);
        sync.take_rest().unwrap();
        sync.simulate_lost_action();
    });
    shell.expect_words("Sync error · Last read 3 h ago");
    shell.expect_contains("No reply about the rest");
    let follow_up = shell.update_app(|app| {
        app.party
            .editor_mut(owner)
            .unwrap()
            .simulate_failure("Read failed.")
    });
    assert!(follow_up.is_none(), "Party never replays the lost rest");
    read_sheet(&mut shell);
    shell.click(crate::design::outcome::DISMISS_NAME);
    shell.click("Short rest…");
    shell.expect_words("This spends no Hit Dice.");
    shell.replace_in("Fighter (d10)", "12");
    shell.expect_words("Enter 0 to 4.");
    shell.capture("signed-in__06b-short-rest-invalid__960x640");
    shell.replace_in("Fighter (d10)", "0");
    shell.click("Take short rest");
    assert!(shell.read_app(|app| {
        app.campaign_lock(true)
            .is_some_and(|why| why.contains("sheet"))
    }));
    shell.press("ctrl-q");
    shell.expect_contains("sheet action");
}

/// A member made by hand beside the linked ones: each names where its HP comes from, the
/// choice of member holds through a restart, and beside Lookup a sheet takes the list's place
/// with at most two rows of tabs.
#[test]
fn a_member_by_hand_beside_the_linked_ones() {
    let mut shell = signed_in("signed-in-hand", gpui::size(px(960.), px(640.)));
    shell.expect_contains("Last read 3 h ago");
    shell.click("New character…");
    for (field, words) in [
        ("Name", "Bex Hand"),
        ("Armor class", "15"),
        ("Maximum HP", "22"),
    ] {
        shell.replace_in(Query::under("party-hand-scroll:new", field), words);
    }
    shell.press("ctrl-s");
    let id = shell.read_app(|app| app.party.by_hand.members()[0].id);
    shell.capture("signed-in__09-hand-beside-linked__960x640");
    focus_ribbon(&mut shell);
    shell.press("home enter");
    read_sheet(&mut shell);
    shell.expect_words("Connected · Combat sync on · Last read 3 h ago");
    focus_ribbon(&mut shell);
    shell.press("end enter");
    shell.click_through(&["New character…", "Cancel"]);
    shell.expect_words("Bex Hand");
    assert!(!shell.has_text(|s| s.contains("Combat sync on") || s.contains("Last read")));
    shell.expect_bounds("Refresh party", "refresh stays on the manual form");
    assert!(shell.read_app(|app| app.party.selected_sheet().is_none()
        && app.party.by_hand.selected == Some(id)
        && app.party.combat().unwrap().ready()));
    shell.update_app(|app| app.sessions.party_bar = Some(true));
    shell.click("Session");
    let item = shell.target_starting("Bex Hand · HP 22/22");
    assert!(
        item.contains("Made by hand") && !item.contains("from the sheet"),
        "manual HP has no linked source: {item}"
    );
    let at = shell.bounds(&item).expect("its item").center();
    // Hover updates the party bar. Dispatch with the root free for its listener.
    shell.pointer_batch(vec![pointer::hover(at)]);
    let tip = shell.expect_unclipped(&format!("party-bar-details-{id}"));
    assert!(tip.bottom() <= shell.expect_unclipped("party-bar-items").top());
    shell.capture("signed-in__11-hand-hp-hover__960x640");
    shell.click("Party");
    shell = shell.reopen("signed-in-hand");
    shell.wait_until("the linked members on restart", sheet_ready);
    assert_eq!(
        shell.read_app(|app| app.party.by_hand.selected),
        Some(id),
        "the linked roster must leave the manual choice open"
    );
    shell.press("ctrl-k");
    shell.click("Back to the party");
    focus_ribbon(&mut shell);
    shell.press("home enter");
    shell.expect_unclipped("Back to the party");
    let first = shell.expect_unclipped("Stat block");
    for tab in ["Equipment", "Features", "Background", "Sync"] {
        let tab = shell.expect_unclipped(tab);
        assert!(
            tab.top() - first.top() <= first.size.height + crate::gui::theme::S,
            "two rows of tabs at most: {first:?} {tab:?}"
        );
    }
    shell.capture("signed-in__10-lookup-sheet__960x640");
    shell.click("Background");
    assert_eq!(shell.read(|root| root.pages.party.page), 5);
    shell.press("ctrl-k");
    // A linked party that was read and has no member yet offers no second connection.
    shell.update_and_notify(|root| root.app.party.reader.members.clear());
    shell.expect_no_target("Connect D&D Beyond", "connected: no Connect");
    shell.expect_bounds("Refresh party", "Refresh reads it again");
}
/// Presses through the editor change the sync's values: HP, inspiration, a condition, a coin,
/// an item's charges, and a short rest that is set up and cancelled.
#[test]
fn party_sync_editor_edits() {
    let mut shell = signed_in("signed-in-edits", gpui::size(px(1200.), px(2400.)));
    shell.click("Sync");
    read_sheet(&mut shell);
    // A wrong amount of Hit Dice cannot go, and neither can the amount before it.
    shell.click_through(&["Short rest…", "Increase Fighter (d10)"]);
    shell.replace_in("Fighter (d10)", "12");
    shell.click("Take short rest");
    shell.expect_words("Enter 0 to 4.");
    assert!(shell.read_app(|app| app.party.combat().unwrap().form_blocker().is_some()));
    shell.click("Cancel");
    // A malformed number and one beyond the limit queue no edit, also after a step, Enter and
    // leaving the field.
    for (words, warning) in [("99", "Enter 0 to 62."), ("5x", "Enter a whole number.")] {
        shell.replace_in("Current HP", words);
        shell.press("up enter tab");
        shell.expect_words(warning);
        assert_eq!(values(&mut shell, "hp", "removedHitPoints"), 4);
        assert!(!shell.read_app(|app| app.party.combat().unwrap().dirty()));
    }
    shell.replace_in("Current HP", "58");
    shell.press("enter");
    shell.click("Decrease Current HP");
    assert_eq!(values(&mut shell, "hp", "removedHitPoints"), 5);
    shell.replace_in("Temporary HP", "10");
    shell.press("up up down");
    assert_eq!(values(&mut shell, "hp", "temporaryHitPoints"), 11);
    // Scrolling never edits, also with the well focused.
    let well = shell.expect_bounds("Temporary HP", "the well").center();
    for y in [1., -1.] {
        let notch = gpui::ScrollDelta::Lines(gpui::point(0., y));
        shell.scroll(well, notch, gpui::Modifiers::default());
        assert_eq!(values(&mut shell, "hp", "temporaryHitPoints"), 11);
    }
    shell.click("Inspiration");
    assert_eq!(values(&mut shell, "inspiration", "inspiration"), false);
    shell.click_through(&["Sheet conditions", "Poisoned"]);
    assert!(!values(&mut shell, "conditions", "11").is_null() || shell.shows_text("Poisoned"));
    shell.click_through(&["Equipment", "Sheet coins and items"]);
    let coins = shell.expect_unclipped("Coins");
    assert_eq!(
        crate::gui::kit::probe::focused().map(|(r, _)| r),
        Some(coins),
        "Equipment focuses the Coins controls"
    );
    shell.click("Decrease Gold");
    let [first, second] = shell.read_app(|app| {
        [0, 1].map(|at| format!("id:party-member-{}", app.party.reader.members[at].id))
    });
    shell.click(&second);
    read_sheet(&mut shell);
    assert_eq!(values(&mut shell, "currency", "gp"), 145);
    shell.click(&first);
    assert_eq!(values(&mut shell, "currency", "gp"), 144);
    shell.click("Increase Wand of Web charges spent");
    assert_eq!(values(&mut shell, "item/4", "charges"), 2);
    // A rest waits until the changes reach D&D Beyond.
    shell.click("Short rest…");
    shell.expect_contains("Wait until your changes reach D&D Beyond.");
    // Off is the whole party's choice. It keeps the edits, and a read does not turn it on.
    shell.click("Combat sync");
    shell.expect_contains("keeps the edits");
    shell.press("escape");
    assert!(shell.read_app(|app| app.party.combat_sync()));
    shell.click_through(&["Combat sync", "Stop sync", "Refresh party", "Read now"]);
    for member in [&second, &first] {
        shell.click(member);
        shell.wait(std::time::Duration::from_millis(100));
        assert!(shell.read_app(|app| app.party.combat().is_some_and(|sync| !sync.enabled)));
        shell.expect_no_target("Decrease Current HP", "a check does not enable edits");
    }
    assert_eq!(values(&mut shell, "hp", "removedHitPoints"), 5);
    assert_eq!(values(&mut shell, "currency", "gp"), 144);
}

#[test]
fn keep_a_conflict_and_unsent_sheet_together() {
    use crate::gui::pages::sessions::tests::{new_session_on_page, note_words};
    let name = "party-keep-conflict";
    let mut shell = signed_in(name, gpui::size(px(1200.), px(800.)));
    read_sheet(&mut shell);
    shell.click_through(&["Sync", "Decrease Current HP", "Combat sync", "Stop sync"]);
    new_session_on_page(&mut shell, "Bridge");
    shell.update_and_notify(|root| root.app.sessions.simulate_conflict());
    let mine = note_words(&mut shell);
    let size = shell.size();
    shell.press("ctrl-q");
    shell.expect_unclipped("Review sheet changes");
    assert!(shell.click_to_close("Close now"));
    let mut shell = shell.restart_after_close(name, size);
    shell.show_page(Page::Sessions);
    assert_eq!(note_words(&mut shell), mine, "restore the conflict");
    assert!(
        shell.read_app(|app| app.party.unconfirmed()),
        "the sheet is still unsent"
    );
    shell.press("ctrl-q");
    let local = shell.read_app(|app| app.ui_store.draft_path(app.campaigns.active_id()).unwrap());
    #[allow(
        clippy::disallowed_methods,
        reason = "simulate a replacement of the reviewed fixture"
    )]
    std::fs::write(local, "outside").unwrap();
    assert!(
        !shell.click_to_close("Close now"),
        "refuse a replaced backup with a sheet"
    );
}

/// All three entry points use the same pending values, including when no live
/// sheet can be opened. A review never selects or submits anything by itself.
#[test]
fn party_sheet_review() {
    use crate::rests::Who;
    use crate::settings::Account;
    // A new read can settle the last conflict before a press on its rail link.
    // The link still belongs to the sheet that supplied it.
    {
        let mut shell = signed_in("party-conflict-ended", gpui::size(px(1200.), px(800.)));
        read_sheet(&mut shell);
        let owner = shell.update_app(|app| {
            let owner = app.party.selected_owner().unwrap();
            let sync = app.party.editor_mut(owner).unwrap();
            let mut hp = sync.values()["hp"].clone();
            hp["removedHitPoints"] = 6.into();
            sync.hold_conflict("hp", hp);
            owner
        });
        shell.click("Library");
        let at = shell.expect_unclipped("Unsent sheet changes").center();
        shell.update_unsettled(|root, _, _| {
            let party = &mut root.app.party;
            party.editor_mut(owner).unwrap().use_remote("hp");
            assert!(!party.unconfirmed());
            party.choose(party.reader.members[1].id.clone());
            assert_ne!(party.selected_owner(), Some(owner));
        });
        shell.pointer_batch(
            pointer::click(at, gpui::MouseButton::Left, gpui::Modifiers::default(), 1).into(),
        );
        assert_eq!(shell.page(), Page::Party);
        assert_eq!(
            shell.read_app(|app| app.party.selected_owner()),
            Some(owner)
        );
        shell.expect_unclipped("Read now");
    }
    let name = "party-sheet-review";
    let mut shell = signed_in(name, gpui::size(px(960.), px(1080.)));
    let [(a, first), (b, second), (c, _)] = shell.read_app(|app| {
        [0, 1, 2].map(|at| {
            let m = &app.party.reader.members[at];
            (m.id.clone(), m.name.clone())
        })
    });
    shell.update_app(|app| {
        crate::gui::pages::sessions::tests::play_new_session(app);
        app.sessions.party_bar = Some(true);
    });
    shell.click("Party");
    read_sheet(&mut shell);
    shell.click_through(&["Sync", "Decrease Current HP", "Session"]);
    shell.click_starting(&format!("{second} · HP "));
    assert_eq!(shell.page(), Page::Party);
    shell.expect_member(&b, "selected member");
    assert!(shell.read_app(|app| app.party.combat().unwrap().values().is_empty()));
    read_sheet(&mut shell);
    shell.click_through(&["Increase Temporary HP", "Combat sync"]);
    assert!(shell.has_text(|text| text.contains(&first) && text.contains(&second)));
    shell.click_through(&["Stop sync", "DM screen"]);
    for (id, held) in [(&a, true), (&b, true), (&c, false)] {
        let why = shell.update_app(|app| app.rest_blocker(&Who::One(id.clone())));
        assert_eq!(
            why.is_some_and(|why| why.contains("Turn on Combat sync")),
            held
        );
    }
    shell.outside_change(
            br#"{"version":2,"grids":[{"id":"table","name":"Table","tiles":[
          {"id":"party","col":0,"row":0,"cols":12,"rows":6,"tabs":[{"id":"view","kind":"party"}]}]}]}"#,
        );
    shell.expect_unclipped("tile Party");
    shell.press("alt-1 down enter");
    assert_eq!(shell.page(), Page::Party);
    shell.expect_member(&a, "selected member");
    assert_eq!(values(&mut shell, "hp", "removedHitPoints"), 5);
    shell.expect_unclipped(Query::under("party-review", "Unsent sheet changes"));
    shell.press("ctrl-q");
    assert!(shell.has_text(|text| text.contains(&first) && text.contains("HP: 57/62 HP")));
    assert!(shell.has_text(|text| text.contains(&second) && text.contains("6 temporary HP")));
    shell.capture("party-sheet-review__01-close__960x1080");
    shell.press("enter");
    shell.expect_words("HP: 57/62 HP, 5 temporary HP");
    shell.expect_words("HP: 58/62 HP, 6 temporary HP");
    shell.expect_unclipped(&format!("Open Sync for {second}"));
    shell.capture("party-sheet-review__02-both__960x1080");
    shell.click(&format!("Open Sync for {second}"));
    shell.expect_unclipped("Read now");
    assert!(!shell.read_app(|app| app.party.combat().unwrap().enabled));
    shell.update_app(|app| app.settings.simulate(Account::NotConnected));
    shell.click(Query::under("party-review", "Unsent sheet changes"));
    shell.expect_words("HP: 57/62 HP, 5 temporary HP");
    shell.click(&format!("Discard changes to {first}"));
    shell.click(&format!("Undo discard {first}"));
    shell.expect_words("HP: 57/62 HP, 5 temporary HP");
    shell.click("Connect D&D Beyond");
    assert_eq!(shell.page(), Page::Settings);
    // Recover over the same local files with no session. A still needs a
    // choice after permission changes. Its reply cannot end B's edit.
    let mut shell = shell.restart(name, crate::gui::harness::Exit::Crash);
    shell.click("Party");
    assert_eq!(shell.read_app(|app| app.party.pending_sheets().count()), 2);
    shell.click(Query::under("party-review", "Unsent sheet changes"));
    shell.click_through(&["Session", "Unsent sheet changes"]);
    assert_eq!(shell.page(), Page::Party);
    // An empty offline cache does not prove a character left the party.
    shell.wait_until("the cache has settled", |root| {
        !root.app.party.reader.loading()
    });
    shell.update_app(|app| app.party.reader.sheets.clear());
    shell.expect_words("HP: 57/62 HP, 5 temporary HP");
    shell.expect_words("HP: 58/62 HP, 6 temporary HP");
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
    shell.expect_words("HP conflict");
    shell.expect_words("Connected · Conflict · Last read 3 h ago");
    shell.expect_words("Conflict · HP from the last full sheet");
    shell.expect_words("57/62 HP, 5 temporary HP");
    shell.expect_words("60/62 HP, 1 temporary HP");
    shell.capture("party-sheet-review__04-permission__960x1080");
    let choice = shell.read_app(|app| {
        let row = app
            .party
            .combat()
            .unwrap()
            .conflict_rows()
            .into_iter()
            .find(|row| row.key == "hp")
            .unwrap();
        format!(
            "{} · {} · {}",
            app.party.reader.member_name(&a),
            row.title,
            row.use_label
        )
    });
    shell.click(&choice);
    assert_eq!(values(&mut shell, "hp", "removedHitPoints"), 2);
    assert_eq!(shell.read_app(|app| app.party.pending_sheets().count()), 1);
    shell.click(&format!("id:party-member-{b}"));
    assert!(shell.read_app(|app| app.party.combat().unwrap().enabled));
    shell.expect_unclipped("Read now");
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
    shell.expect_member(&a, "selected member");
    shell.click(Query::under("party-review", "Unsent sheet changes"));
    shell.expect_words("HP: 58/62 HP, 6 temporary HP");
    assert!(!shell.has_target(&format!("Open Sync for {second}")));
    shell.click("Refresh party");
    shell.expect_words("HP: 58/62 HP, 6 temporary HP");
    shell.capture("party-sheet-review__05-removed__960x1080");
    shell.click(&format!("Discard changes to {second}"));
    assert!(!shell.read_app(|app| app.party.unconfirmed()));
    shell.expect_words(&format!("Discarded unsent sheet changes for “{second}”."));
}

#[test]
fn party_sheet_campaigns() {
    use crate::fixtures::{CAMPAIGN, QUIET_CAMPAIGN, REMOTE_CAMPAIGN};
    let name = "party-sheet-campaigns";
    let mut shell = signed_in(name, gpui::size(px(960.), px(1080.)));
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
    shell.click("Unsent sheet changes");
    shell.expect_words("HP: 57/62 HP, 5 temporary HP");
    shell.expect_words("Link the original D&D Beyond campaign to compare these values.");
    shell.expect_unclipped("Open Link and folder");
    shell.capture("party-sheet-campaigns__01-unlinked__960x1080");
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
    shell.click("Unsent sheet changes");
    shell.expect_words("HP: 57/62 HP, 5 temporary HP");
    assert!(!shell.shows_text("HP: 58/62 HP, 6 temporary HP"));
    shell.click_through(&["id:active-campaign", QUIET_CAMPAIGN]);
    shell.click("Unsent sheet changes");
    shell.expect_words("HP: 58/62 HP, 6 temporary HP");
    assert!(!shell.shows_text("HP: 57/62 HP, 5 temporary HP"));
    shell.capture("party-sheet-campaigns__02-returned__960x1080");
    shell.press("ctrl-q");
    assert!(shell.click_to_close("Close now"));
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
    let score = shell.expect_unclipped("party-score-strength");
    shell.right_click(&number);
    shell.expect_unclipped("Roll with advantage");
    shell.press("escape");
    shell.expect_no_target("Sheet roll", "closing the mode menu keeps the dice still");
    shell.click_at(score.center());
    let strength = RollLink::d20(D20::Check, check, "Strength");
    let rolled = shell
        .read(|root| {
            crate::rolls::plain::preview_words(&root.ctx, &selected_sheet(root), &[&strength])
        })
        .expect("pressing the score previews Strength");
    let answer = shell.expect_unclipped("Sheet roll");
    assert!(answer.bottom() <= shell.expect_unclipped("party-sheet-body").top());
    assert!(shell.shows_text(&rolled[0]));
    shell.expect_unclipped("id:rail-preview");
    shell.expect_no_target("Roll result", "the rail leaves other modifiers clear");
    shell.capture("party-rolls__02-check__1200x800");
    shell.click("id:rail-preview");
    assert!(shell.has_text(|words| words.contains(&name) && words.contains("Strength check")));
    shell.press("escape");

    let skill = format!("Survival {}", crate::design::signed(bonus));
    shell.click("World");
    shell.expect_no_target("id:rail-preview", "leaving the page ends the preview");
    // On a short screen the keyboard must reveal the last skill, including its focus ring.
    let mut shell = Shell::sized("party-rolls", Seed::Campaign, 960.0, 640.0);
    shell.click("Party");
    shell.wait_until("the first sheet", sheet_ready);
    let (bounds, view) = (0..60)
        .find_map(|_| {
            shell.press("tab");
            probe::focused().filter(|(focus, _)| Some(*focus) == probe::find(&skill))
        })
        .expect("Tab reaches Survival");
    assert_eq!(bounds.intersect(&view), bounds, "Tab shows the whole roll");
    shell.press("enter");
    let link = RollLink::d20(D20::Skill, bonus, "Survival");
    let result = shell
        .read(|root| crate::rolls::plain::preview_words(&root.ctx, &selected_sheet(root), &[&link]))
        .expect("Enter previews Survival");
    assert!(!result.is_empty());
    shell.expect_unclipped("id:rail-preview");
    shell.expect_no_target("Roll result", "a roll cannot cover the preceding skill");
    shell.expect_unclipped("Sheet roll");
    shell.capture("party-rolls__03-skill__960x640");
}

/// The party bar on the Session page during the fixture's fight. The fight's HP and conditions
/// show in the bar, the list and the sheet, and leave them with the fight.
#[test]
fn the_party_shows_the_fights_values_until_it_ends() {
    let mut shell = Shell::new("party-bar-crowded", Seed::Campaign);
    crowded_fight(&mut shell);
    shell.capture("party-bar-crowded__01-three-bloodied__1200x800");
    // Brannoch Vale's temporary HP goes: his item has less to show.
    shell.update_app(|app| {
        let run = app.encounters.run_mut().expect("the run");
        let at = run
            .state()
            .participants
            .iter()
            .position(|p| p.name == "Brannoch Vale")
            .expect("Brannoch Vale");
        run.run_command(crate::encounter_run::Command::TempHp(at, 0));
    });
    shell.update_app(|app| {
        let run = app.encounters.run_mut().unwrap();
        let at = run
            .state()
            .participants
            .iter()
            .position(|p| p.name == "Iselle Marrowind")
            .unwrap();
        run.run_command(crate::encounter_run::Command::Condition(at, "Prone".into()));
        let mut sheet = app.party.sheet("9100002").unwrap().clone();
        sheet.initial.conditions = vec![serde_json::json!({"name": "Frightened"})];
        app.party.take_read(sheet);
    });
    shell.click_starting("Iselle Marrowind · HP ");
    let card = shell.target_starting("Iselle Marrowind · ");
    assert!(
        card.contains("Fight: Prone") && card.contains("Sheet: Frightened"),
        "{card}"
    );
    assert!(card.contains("HP 19/38"), "Iselle has fight HP: {card}");
    let brannoch = shell.target_starting("Brannoch Vale · ");
    assert!(
        !brannoch.contains("Temp HP"),
        "cleared fight HP must not return from the sheet"
    );
    assert!(
        shell.shows_text("HP from the open fight. Sync shows the D&D Beyond sheet."),
        "the sheet identifies the open fight"
    );
    shell.capture("party-bar-crowded__02-open-sheet__1200x800");
    shell.update_app(|app| {
        app.encounters
            .run_mut()
            .unwrap()
            .run_command(crate::encounter_run::Command::End("Victory".into()));
    });
    let card = shell.target_starting("Iselle Marrowind · ");
    assert!(
        !card.contains("Fight:") && card.contains("Sheet: Frightened"),
        "{card}"
    );
    assert!(
        !card.contains("the open fight"),
        "ending the fight retires the fight source"
    );
}
#[test]
fn find_a_guest_by_their_fight_condition() {
    let mut shell = party("party-fight-guest");
    shell.click("New character…");
    for (field, words) in [
        ("Name", "Brenna"),
        ("Armor class", "14"),
        ("Maximum HP", "26"),
    ] {
        shell.replace_in(Query::under("party-hand-scroll:new", field), words);
    }
    shell.click("Guest");
    shell.press("ctrl-s");
    shell.settle();
    crowded_fight(&mut shell);
    shell.update_app(|app| {
        let id = app.party.by_hand.members()[0].id;
        app.encounters.run_reads(Default::default());
        let run = app.encounters.run_mut().unwrap();
        run.member_totals.insert(id, "12".into());
        run.member_joins(id, None);
        let at = run
            .state()
            .participants
            .iter()
            .position(|p| p.definition.id == id)
            .expect("the guest arrived");
        run.run_command(crate::encounter_run::Command::Condition(at, "Prone".into()));
        run.run_command(crate::encounter_run::Command::Health(
            at,
            Some(17),
            Some(24),
        ));
    });
    shell.click("Find a party member");
    shell.type_in("Find a character, class or condition", "prone");
    shell.press("down enter");
    shell.expect_unclipped("Delete Brenna");
    assert!(
        shell.shows_text("Made by hand · Current HP 17 from the open fight"),
        "the guest uses fight HP"
    );
    assert!(
        shell
            .target_starting("Brenna · Guest · ")
            .contains("HP 17/24"),
        "the guest’s maximum comes from the fight"
    );
    shell.capture("party-guest__fight__1200x800");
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
                .state()
                .participants
                .iter()
                .position(|p| p.name == name)
                .expect("a party member");
            let p = &run.state().participants[at];
            let (hp, max) = (p.hp().map(|hp| hp - damage), p.max_hp);
            run.run_command(crate::encounter_run::Command::Health(at, hp, max));
        }
        root.show_page(Page::Run, cx);
    });
    shell.click("Session");
    assert_eq!(shell.page(), Page::Sessions);
    // The party's sheets are read before a frame settles (`Shell::settle`), so the bar shows.
    shell.expect_bounds("party-bar-items", "the party bar shows");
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
    let count = shell.bounds(&more).expect("the count");
    let focused = |shell: &mut Shell| shell.has_target("party-bar-more-list");
    let mut presses = 0;
    while !focused(&mut shell) && presses < 60 {
        shell.press("tab");
        presses += 1;
    }
    assert!(focused(&mut shell), "Tab reaches `{more}`");
    // Focus shows the players it hides, as hover does, above the count.
    let list = shell.expect_bounds("party-bar-more-list", "focus shows the hidden players");
    assert!(
        list.bottom() <= count.top(),
        "the list is above `{more}`: {list:?} {count:?}"
    );
    shell.capture("party-bar-crowded__02-more-focused__700x640");
    shell.press("shift-tab");
    shell.target_starting("Oren Thistlewick · HP ");
    shell.press("space");
    assert_eq!(shell.page(), Page::Party);
    shell.expect_words("Oren Thistlewick");
    shell.click("Session");
    shell.click(&more);
    let last = shell.read_app(|app| app.party.reader.members.last().unwrap().clone());
    shell.expect_unclipped(&last.name);
    shell.capture("party-bar-crowded__04-hidden-menu__700x640");
    shell.press("escape");
    while !focused(&mut shell) {
        shell.press("tab");
    }
    shell.press("space end enter");
    assert_eq!(shell.page(), Page::Party);
    assert_eq!(
        shell.read_app(|app| app.party.reader.selected.clone()),
        Some(last.id)
    );
}

fn bag_of(change: &splat_party::inventory::Change) -> Option<u64> {
    match change {
        splat_party::inventory::Change::Add(_, _, bag) => bag.as_ref().map(|bag| bag.id),
        splat_party::inventory::Change::Leave(..) => None,
    }
}

/// The counts wait half a second for more presses. Then they go to D&D Beyond.
#[track_caller]
fn count_goes(shell: &mut Shell, words: &str) {
    shell.wait_until("the count went", |root| {
        !root.app.party.reader.inventory.writing()
    });
    shell.expect_words(words);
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
        app.party.reader.inventory.simulate_containers(&names, 0);
    });
    shell.click("id:party-shared");
    shell.settle();
}

#[test]
fn shared_inventory_layout() {
    let sizes = crate::gui::harness::layout(
        "party-inventory",
        Seed::Campaign,
        shared_inventory,
        |shell| {
            shell.expect_words("88 stacks · 4 containers");
            let first = shell.expect_unclipped("id:inventory-row-10");
            let sheet = shell.expect_unclipped("party-sheet-body");
            if shell.size().width >= px(1920.) {
                assert!(sheet.right() <= first.left(), "inventory on the right");
            } else {
                assert!(first.right() <= sheet.left(), "inventory in place of stats");
            }
            let bag = shell.expect_unclipped("id:inventory-row-201");
            let lantern = shell.expect_unclipped("id:inventory-row-12");
            assert!(
                lantern.top() >= bag.bottom(),
                "the lantern belongs under its backpack"
            );
            let count = shell.whole_rows("inventory-row-");
            shell.click("Add item");
            shell.expect_unclipped("id:inventory-row-definition-2-1");
            shell.capture_step("party-inventory-catalog__layout");
            shell.click("Back to inventory");
            count
        },
    );
    assert!(
        sizes.minimum >= 15
            && sizes.narrow > sizes.minimum
            && sizes.compact > sizes.minimum
            && sizes.desktop > sizes.compact
            && sizes.tall == 92,
        "a taller inventory shows more complete rows: {sizes:?}"
    );
}

/// The list keeps the DM's stack, search and bag while Lookup and a sheet take its place.
#[test]
fn shared_inventory_keeps_its_place() {
    // Opening Lookup narrows the available space from two item columns to one.
    let mut shell = Shell::sized("party-resize", Seed::Campaign, 1920., 1080.);
    shared_inventory(&mut shell);
    shell.click("id:inventory-row-57");
    shell.press("end");
    let end = shell.expect_unclipped("id:inventory-row-96");
    shell.press("ctrl-k");
    let moved = shell.expect_unclipped("id:inventory-row-96");
    assert!(moved.size.width > end.size.width, "two columns became one");
    shell.click_starting("Iselle Marrowind · ");
    shell.click("id:party-shared");
    shell.press("delete");
    assert!(
        shell.shows_text("Remove Spell scroll 80 from party inventory?"),
        "the next key acts on the same stack after returning from a sheet"
    );
    shell.press("escape home");
    shell.right_click("id:inventory-row-201");
    shell.click("Add item to Backpack #201…");
    shell.type_in("Search D&D Beyond items", "scroll 7");
    shell.press("down down");
    for history in [true, false] {
        shell.click_starting("Iselle Marrowind · ");
        if history {
            shell.press("alt-left");
        } else {
            shell.click("id:party-shared");
        }
        shell.press("enter");
        assert_eq!(
            shell.read_app(|app| {
                let inventory = &app.party.reader.inventory;
                let review = inventory.question()?;
                Some((
                    inventory.query().to_owned(),
                    review.change.name().to_owned(),
                    bag_of(&review.change),
                ))
            }),
            Some((
                "scroll 7".to_owned(),
                "Spell scroll 70".to_owned(),
                Some(201)
            )),
            "returning by history={history} keeps the search, selected definition and bag"
        );
        shell.press("escape");
    }
    // Escape closes Lookup first. The catalogue keeps its search until
    // the next Escape returns to the stock list.
    shell.press("escape");
    assert!(!shell.read_app(|app| app.lookup.drawn()));
    shell.expect_unclipped("Search D&D Beyond items");
    shell.press("escape");
    shell.expect_unclipped("Filter party inventory");
}

#[test]
fn shared_inventory_changes() {
    let mut shell = Shell::new("party-inventory-changes", Seed::Campaign);
    shared_inventory(&mut shell);
    shell.click("id:inventory-row-12");
    shell.press("left left");
    shell.expect_unclipped("Expand Backpack #201");
    shell.expect_no_target("id:inventory-row-12", "Left folds the lantern’s backpack");
    shell.press("right right");
    shell.expect_unclipped("Collapse Backpack #201");
    shell.expect_unclipped("Lantern count in Backpack #201");
    shell.click("Collapse Scroll case");
    shell.expect_no_target("id:inventory-row-17", "hide the scrolls");
    shell.expect_unclipped("Expand Scroll case");
    shell.capture("party-inventory__collapsed__1200x800");
    shell.click("Expand Scroll case");
    shell.expect_unclipped("id:inventory-row-17");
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
    shell.click("Add item");
    shell.type_in("Search D&D Beyond items", "rope");
    shell.capture("party-inventory__catalog__1200x800");
    shell.press("down enter");
    shell.expect_unclipped("Add 1");
    shell.capture("party-inventory__add__1200x800");
    shell.press("escape");
    shell.expect_no_target("Add 1", "Escape cancels the add");
    shell.click("id:inventory-row-definition-2-2");
    shell.replace_in("Quantity", "12");
    shell.press("tab");
    shell.expect_words("Enter 1 to 10.");
    shell.click("id:inventory-send");
    let rejected = |app: &crate::Splat| {
        let question = app.party.reader.inventory.question();
        question.and_then(|review| review.rejected.clone())
    };
    assert_eq!(shell.read_app(rejected).as_deref(), Some("12"));
    shell.replace_in("Quantity", "1");
    shell.click_through(&["Increase Quantity", "Add 2"]);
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
    shell.expect_no_target("Remove all 5", "Enter selects the item");
    shell.click("Increase Hempen rope count in Loose items");
    shell.click("id:inventory-row-11");
    shell.expect_no_target("Remove all 5", "a row click also selects");
    shell.replace_in("Hempen rope count in Loose items", "4");
    shell.press("enter");
    count_goes(&mut shell, "Set Hempen rope in Loose items to 4.");
    let first = |app: &crate::Splat| app.party.reader.inventory.stack(0).unwrap().quantity;
    assert_eq!(shell.read_app(first), 4);
    shell.click("Refresh party");
    shell.settle();
    assert_eq!(shell.read_app(first), 4);
    shell.click("Undo set Hempen rope");
    count_goes(&mut shell, "Set Hempen rope in Loose items to 5.");
    assert_eq!(shell.read_app(first), 5, "Undo puts the count back");
    shell.click("id:inventory-row-11");
    shell.press("delete");
    shell.expect_unclipped("Remove all 5");
    assert!(shell.shows_text(super::inventory::WARNING));
    shell.expect_unclipped("Keep the item");
    shell.capture("party-inventory__remove__1200x800");
    shell.press("enter");
    shell.expect_no_target("Remove all 5", "Enter starts on Keep the item");
    shell.right_click("id:inventory-row-11");
    shell.click_through(&["Remove…", "Remove all 5"]);
    shell.settle();
    assert!(
        shell.shows_text("Removed 5 × Hempen rope."),
        "the whole stack was removed"
    );
    assert_eq!(
        shell.read_app(|app| app.party.reader.inventory.stack(0).unwrap().quantity),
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
    // A sheet remembered by Back must not take the inventory's place.
    shell.click_starting("Iselle Marrowind · ");
    shell.click("id:party-shared");
    let hover = |shell: &mut Shell, id: &str| {
        let at = shell.expect_unclipped(id).center();
        shell.pointer_batch(vec![pointer::hover(at)]);
    };
    let destination = |shell: &mut Shell| {
        shell.expect_unclipped("Put in");
        shell.read_app(|app| {
            let Some(review) = app.party.reader.inventory.question() else {
                panic!("expected an add question");
            };
            bag_of(&review.change)
        })
    };
    hover(&mut shell, "id:inventory-row-201");
    shell.capture("party-inventory__bag-hover__960x640");
    shell.click("Add item to Backpack #201");
    shell.expect_words("Adding to Backpack #201");
    shell.type_in("Search D&D Beyond items", "backpack");
    shell.click_starting("Iselle Marrowind · ");
    shell.expect_unclipped("party-sheet-body");
    shell.click("id:party-shared");
    shell.expect_words("Adding to Backpack #201");
    assert_eq!(
        shell.read_app(|app| app.party.reader.inventory.query().to_owned()),
        "backpack"
    );
    shell.click("Search D&D Beyond items");
    shell.expect_words("Loose items only");
    shell.press("down enter");
    shell.expect_words("Containers and packs go in Loose items.");
    shell.read_app(|app| {
        let review = app.party.reader.inventory.question().unwrap();
        assert!(bag_of(&review.change).is_none());
    });
    shell.press("escape");
    shell.click("Search D&D Beyond items");
    shell.press("ctrl-a backspace");
    shell.type_in("Search D&D Beyond items", "rope");
    shell.press("down enter");
    assert_eq!(destination(&mut shell), Some(201));
    shell.press("escape");
    shell.click("id:inventory-row-definition-2-2");
    shell.click("Add 1");
    shell.settle();
    shell.expect_words("Added 1 × Hempen rope to Backpack #201.");
    shell.click("Back to inventory");
    hover(&mut shell, "id:inventory-row-16");
    shell.expect_words("This item is in use");
    shell.expect_no_target(
        "Increase Tinderbox count in Backpack #202",
        "the item is in use",
    );
    hover(&mut shell, "id:inventory-row-12");
    shell.click("Increase Lantern count in Backpack #201");
    shell.click("Collapse Backpack #201");
    shell.expect_no_target("id:inventory-row-12", "closed bag hides the item");
    count_goes(&mut shell, "Set Lantern in Backpack #201 to 4.");
    shell.click("Expand Backpack #201");
    hover(&mut shell, "id:inventory-row-12");
    shell.replace_in("Lantern count in Backpack #201", "17x");
    shell.press("tab");
    shell.expect_words("Enter a whole number.");
    assert!(shell.read_app(|app| !app.party.reader.inventory.writing()));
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
    shell.expect_words("Added 1 × Hempen rope to Backpack #201.");
    shell.click("Back to inventory");
    shell.type_in("Filter party inventory", "Backpack #201");
    assert_eq!(
        shell.read_app(|app| app.party.reader.inventory.visible()),
        5,
        "a bag search includes its four stacks"
    );
    shell.capture("party-inventory__bag-search__960x640");
    shell.click("Filter party inventory");
    shell.press("ctrl-a backspace");
    shell.click("id:inventory-row-203");
    shell.press("delete");
    shell.click("Remove item");
    shell.settle();
    shell.expect_no_target("id:inventory-row-203", "the empty pouch was removed");
    shell.right_click("id:inventory-row-201");
    shell.capture("party-inventory__container-menu__960x640");
    shell.press("escape shift-f10 down enter");
    shell.expect_words("Adding to Backpack #201");
    shell.click("Back to inventory");
    shell.type_in("Filter party inventory", "absent");
    shell.expect_words("No items match. Try fewer words.");
    shell.click("Add item");
    shell.type_in("Search D&D Beyond items", "backpack");
    shell.press("down enter");
    shell.expect_no_target("Put in", "containers cannot go inside another container");
    shell.click("Add 1");
    shell.settle();
    shell.click_through(&["Back to inventory", "Filter party inventory"]);
    shell.press("ctrl-a backspace");
    shell.expect_unclipped("id:inventory-row-206");
    hover(&mut shell, "id:inventory-row-12");
    shell.click("id:inventory-row-12");
    shell.press("delete");
    shell.click("Remove all 17");
    shell.settle();
    shell.expect_no_target("id:inventory-row-12", "the stack is gone");
}
