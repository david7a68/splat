//! Party: screenshots of the `party`, `party-bar-crowded` and `empty` scenarios' main
//! states, and the page's flows (choose a member, change the sheet's page, open an entry).
use crate::Page;
use crate::fixtures::Seed;
use crate::gui::harness::pointer;
use crate::gui::harness::{Query, Shell};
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
    // Ability checks and saves align down the six rows of the left table.
    let checks = [
        "Strength",
        "Dexterity",
        "Constitution",
        "Intelligence",
        "Wisdom",
        "Charisma",
    ]
    .map(|name| {
        let ability = name.to_lowercase();
        let key = format!("party-check-{ability}");
        let target = shell.target_starting(Query::under(key.clone(), &format!("{name} ")));
        assert!(target[name.len() + 1..].starts_with(['+', '\u{2212}', '-']));
        let check = shell.expect_unclipped(Query::under(key, &target));
        let key = format!("party-save-{ability}");
        let save = shell.target_starting(Query::under(key.clone(), &format!("{name} ")));
        let save = shell.expect_unclipped(Query::under(key, &save));
        assert!(
            check.right() <= save.left() && (check.center().y - save.center().y).abs() < px(1.)
        );
        check
    });
    for pair in checks.windows(2) {
        assert!(
            pair[0].bottom() <= pair[1].top() && pair[0].left() == pair[1].left(),
            "ability rows: {pair:?}"
        );
    }
    let with_temp =
        crate::gui::kit::probe::unique_name(|name| name.starts_with("Brannoch Vale · "))
            .expect("Brannoch's row");
    assert!(
        with_temp.contains(" · HP 58/62 · Temp HP 5 · AC 19 · Passive Perception "),
        "the row speaks the shield value in play order: {with_temp}"
    );
    shell.expect_unclipped("Brannoch Vale Ins");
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
    for (member, source) in [
        ("Brannoch Vale", "Bridge"),
        ("Iselle Marrowind", "Cave"),
        ("Kestrel Dunmoor", "D&D Beyond"),
    ] {
        let row = shell.target_starting(&format!("{member} · "));
        assert!(row.ends_with(&format!("HP from {source}")), "{row}");
    }
    assert!(shell.shows_text("HP from Bridge. Sync shows the D&D Beyond sheet."));
    assert!(!shell.shows_text("HP as of Cave."));
    shell.capture("party__01b-hp-by-character__1200x800");
    shell.update_app(|app| {
        app.party.set_tonight(None);
    });
    shell.click(&format!("id:party-member-{}", members[1]));
    assert_eq!(
        shell.read_app(|app| app.party.reader.selected.clone()),
        Some(members[1].clone())
    );
    shell.capture("party__02-second-character__1200x800");
    shell.click(&format!("id:party-member-{}", members[0]));
    shell.press("down");
    assert_eq!(
        shell.read_app(|app| app.party.reader.selected.clone()),
        Some(members[0].clone()),
        "the list cursor can move without opening a sheet"
    );
    shell.press("alt-left");
    assert_eq!(shell.page(), Page::Party);
    assert_eq!(
        shell.read_app(|app| app.party.reader.selected.clone()),
        Some(members[1].clone()),
        "Back returns to the last explicitly opened sheet"
    );
    // The list's keys (`kit::Keys`): the pressed row has the keyboard's place; Up and Enter
    // open the first member, by id. A member has no row command, so Shift+F10 and a right-click
    // open no menu.
    focus_ribbon(&mut shell);
    shell.press("up");
    // The ribbon names each comparison in full, both to assistive technology
    // and to the keyboard user who focuses the card without hovering it.
    shell.screen_reader();
    let card = shell.expect_unclipped(&format!("id:party-member-{}", members[0]));
    let tip = shell.expect_unclipped(&format!("party-member-{}-words", members[0]));
    assert!(tip.top() >= card.bottom(), "the key tip clears the ribbon");
    for whole in ["Passive Perception", "Passive Insight", "Spell save DC"] {
        assert!(
            shell
                .texts()
                .iter()
                .any(|(words, at)| words.contains(whole) && tip.contains(&at.center())),
            "the focused member explains {whole}"
        );
    }
    shell.capture("party__03-member-focused__1200x800");
    shell.press("enter");
    assert_eq!(
        shell.read(|root| root.app.party.reader.selected.clone()),
        Some(members[0].clone()),
        "Up and Enter open the first member"
    );
    let first = shell.read_app(|app| app.party.reader.members[0].name.clone());
    let row = crate::gui::kit::probe::unique_name(|name| name.starts_with(&format!("{first} · ")))
        .expect("the first member's row");
    assert!(
        row.contains(" · Passive Perception ") && row.contains(" · Passive Insight "),
        "the row's whole names: {row}"
    );
    shell.accessible("ListBoxOption", &row);
    shell.press("shift-f10");
    assert!(
        !shell.read_window(crate::gui::kit::menu::any_open),
        "no row menu"
    );
    shell.right_click(&format!("id:party-member-{}", members[1]));
    assert!(!shell.read_window(crate::gui::kit::menu::any_open));
    shell.click(&format!("id:party-member-{}", members[1]));
    let mut heading_top = None;
    for (tab, page, step) in [
        ("Stat block", 0, "04-page-stat-block"),
        ("Equipment", 3, "06-page-equipment"),
        ("Features", 4, "07-page-features"),
        ("Background", 5, "08-page-background"),
    ] {
        shell.click(tab);
        assert_eq!(shell.read(|root| root.pages.party.page), page, "{tab}");
        let group = match tab {
            "Equipment" => Some("Equipment & coins "),
            "Features" => Some("Features & traits "),
            _ => None,
        };
        if let Some(group) = group {
            let heading = shell.target_starting(group);
            let top = shell.expect_unclipped(&heading).top()
                - shell.expect_unclipped("party-sheet-body").top();
            assert_eq!(
                *heading_top.get_or_insert(top),
                top,
                "{tab} starts at the same inset"
            );
        }
        if tab == "Stat block" {
            shell.expect_unclipped("Shield");
            assert!(!shell.shows_text("Prepared"));
        }
        shell.capture(&format!("party__{step}__1200x800"));
        if tab == "Stat block" {
            let link = shell.read_app(|app| {
                let reader = &app.party.reader;
                splat_party::party::sheet_chips(&reader.sheets[reader.selected.as_ref().unwrap()])
                    [0]
                .link
                .clone()
            });
            shell.expect_unclipped("Attacks 2");
            assert!(shell.shows_text("1 under Spellcasting"));
            assert_eq!(
                crate::gui::kit::probe::find_all("Fire Bolt").len(),
                1,
                "one attack tile for this spell"
            );
            tab_to_entry(&mut shell, "Dagger");
            let before = shell.expect_unclipped("Action descriptions 1");
            shell.press("enter");
            assert_eq!(shell.expect_unclipped("Action descriptions 1"), before);
            assert!(
                shell.has_target("Sheet roll"),
                "attacks answer under the sheet name"
            );
            shell.expect_unclipped("id:rail-preview");
            assert!(shell.read(|root| {
                crate::rolls::plain::preview_words(&root.ctx, &selected_sheet(root), &[&link])
                    .is_some()
            }));
            shell.capture("party__04b-attack-preview__1200x800");
        }
    }
    shell.click("Stat block");
    assert_eq!(shell.read(|root| root.pages.party.page), 0);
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
    let fire_bolt = shell.expect_unclipped("Fire Bolt");
    assert!(shell.shows_text("Action descriptions 0"));
    shell.expect_no_target("Dagger", "the filter hides the first tile");
    assert!(!shell.has_text(|s| s.contains("match this filter.")));
    assert!(!shell.shows_text(no_matches), "the attack matches");
    shell.capture("party__04c-filtered-attack__1200x800");
    crate::gui::pages::reader::tests::rest_pointer(&mut shell, fire_bolt.center());
    shell.wait(crate::gui::kit::link_card::WAIT + std::time::Duration::from_millis(50));
    let card = shell.expect_unclipped("Link card");
    assert!(
        shell
            .unique_text(|words, at| words == "Range: 120 ft" && card.contains(&at.center()))
            .is_some(),
        "the spell card keeps the range supplied only by its attack"
    );
    shell.press("escape");
    for search in ["2d10", "120 ft"] {
        shell.replace_in("Filter this page", search);
        shell.expect_unclipped("Fire Bolt");
    }
    shell.click("Roll Fire Bolt");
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
    shell.replace_in("Filter this page", "disengage");
    assert!(shell.shows_text("Attacks 0"));
    shell.expect_unclipped("Action descriptions 1");
    assert!(shell.shows_text("Disengage"));
    assert!(!shell.shows_text(no_matches), "the description matches");
    for (search, fact) in [
        ("illusion", "School: Illusion"),
        ("v, s", "Components: V, S"),
    ] {
        shell.replace_in("Filter this page", search);
        shell.expect_unclipped(&format!(
            "Ash Veil · 30 ft · Action · Concentration · {fact}"
        ));
    }
    shell.replace_in("Filter this page", "concentration");
    shell.expect_bounds("Cantrips 1", "a negative concentration fact is not a match");
    shell.expect_unclipped("Ash Veil · 30 ft · Action · Concentration");
    shell.replace_in("Filter this page", "concentration: no");
    shell.expect_unclipped("Mage Hand · Concentration: No");
    shell.replace_in("Filter this page", "not on this sheet");
    assert!(shell.shows_text(no_matches));
    shell.expect_unclipped("Clear sheet search");
    shell.click("Filter this page");
    shell.press("ctrl-a backspace");
    shell.expect_bounds("Attacks 9", "clearing restores the available tiles");
    shell.expect_bounds("Dagger", "the first attack returns");
    shell.expect_bounds("Fire Bolt", "the second attack returns");
    shell.click("Stat block");
    // Offline, the connection link replaces Refresh. Only a visible sheet gives an age.
    shell.expect_unclipped("Connect D&D Beyond");
    shell.expect_no_target("Refresh party", "one way to connect");
    assert!(shell.shows_text("Not connected · Sync paused · Last read 3 h ago"));
    shell.click("New character…");
    shell.expect_unclipped("Connect D&D Beyond");
    shell.expect_no_target("Refresh party", "no read while signed out");
    assert!(shell.shows_text("Not connected · Sync paused"));
    assert!(!shell.has_text(|s| s.contains("Last read")));
    shell.click("Cancel");
    shell = shell.reopen("party");
    shell.wait_until("the roster on restart", sheet_ready);
    assert_eq!(
        shell.read_app(|app| app.party.reader.selected.clone()),
        Some(members[1].clone()),
        "the second sheet opens again after a restart"
    );
    shell.update_app(|app| {
        let reader = &mut app.party.reader;
        reader.simulate_roster(vec![reader.members[0].clone()]);
    });
    shell.wait_until("the replacement roster", sheet_ready);
    assert_eq!(
        shell.read_app(|app| app.party.reader.selected.clone()),
        Some(members[0].clone()),
        "the remembered character left this party"
    );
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

fn expect_sheet_color(
    shell: &mut Shell,
    picture: &image::RgbaImage,
    x: gpui::Pixels,
    y: gpui::Pixels,
    color: gpui::Hsla,
) {
    let scale = picture.width() as f32 / f32::from(shell.size().width);
    let at = |v: gpui::Pixels| (f32::from(v) * scale) as u32;
    let actual = picture.get_pixel(at(x), at(y)).0;
    let color = gpui::Rgba::from(color);
    let expected = [color.r, color.g, color.b].map(|v| (v * 255.).round() as u8);
    assert!(
        actual
            .into_iter()
            .zip(expected)
            .all(|(a, b)| a.abs_diff(b) <= 3),
        "expected {expected:?} at {x:?}, {y:?}, found {actual:?}"
    );
}

#[test]
fn linked_sheet_layout() {
    let views = crate::gui::harness::layout_pixels(
        "party-overview",
        Seed::Campaign,
        full_ribbon,
        |shell, picture| {
            let view = shell.expect_unclipped("party-sheet-body");
            let ribbon = shell.expect_unclipped("Party members");
            let bag = shell.expect_unclipped("Party inventory");
            let tab = shell.expect_unclipped("Stat block");
            let score = shell.expect_unclipped("party-score-strength");
            let skill_gap = || {
                let (key, clip) = crate::gui::kit::probe::find_in_view("Skill marks").unwrap();
                clip.right() - crate::gui::theme::SCROLL_BAR_WIDTH - key.right()
            };
            let closed = skill_gap();
            shell.click("Skill marks");
            let open = skill_gap();
            shell.capture_layout("party-overview-key");
            shell.click("Skill marks");
            assert!(
                closed >= crate::gui::theme::XS,
                "Skill marks clear the scroll lane: {closed:?}"
            );
            assert!(
                open >= crate::gui::theme::XS,
                "Hide key clears the scroll lane: {open:?}"
            );
            assert!(ribbon.right() <= bag.left() && ribbon.bottom() <= tab.top());
            let order = shell.read_app(|app| {
                let party = &app.party;
                splat_party::party::skill_order(
                    party.sheet(party.selected_sheet().unwrap()).unwrap(),
                )
            });
            assert_eq!(order.len(), 18);
            let size = shell.size();
            let visible = if size.height == px(640.) { 16 } else { 18 };
            let skills: Vec<_> = order
                .iter()
                .enumerate()
                .map(|(n, index)| {
                    let row = format!("party-skill-row-{index}");
                    if n < visible {
                        shell.expect_unclipped(&row)
                    } else {
                        shell.expect_bounds(&row, "a short pane scrolls to the last skills")
                    }
                })
                .collect();
            assert!(score.right() < skills[0].left() && skills[0].right() <= tab.left());
            assert!(
                skills
                    .windows(2)
                    .all(|rows| rows[0].bottom() <= rows[1].top()
                        && rows[0].left() == rows[1].left())
            );
            let actions = shell.expect_bounds("Party actions", "the action group");
            let casting = shell.expect_bounds("Party spellcasting", "the spell group");
            assert_eq!(
                actions.right() <= casting.left() && casting.top() == actions.top(),
                size.width >= px(1920.),
                "the wider sheet fits spellcasting beside actions: {actions:?}, {casting:?}"
            );
            shell.expect_unclipped("Dagger");
            let marker = shell.expect_unclipped("Cantrips 3");
            let slots = shell.expect_unclipped("Level 1 spell slots · 3/4 remaining");
            let empty = shell.expect_unclipped("Level 2 spell slots · 0/3 remaining");
            if size.width == px(1200.) {
                expect_sheet_color(
                    shell,
                    picture,
                    slots.left() + crate::gui::theme::S / 2.,
                    slots.center().y,
                    crate::gui::theme::colors().muted,
                );
            }
            let missile = shell.expect_unclipped("Magic Missile");
            let level = shell.expect_unclipped("Level 1 spells 2");
            let spell = shell.expect_unclipped("Fire Bolt");
            let roll = shell.expect_unclipped("Roll Fire Bolt");
            let last_cantrip = shell.expect_unclipped("Mage Hand");
            let tile_width = px(160.) - crate::gui::theme::HAIRLINE_WIDTH * 2.;
            assert_eq!(
                [
                    spell.size.width,
                    last_cantrip.size.width,
                    missile.size.width
                ],
                [tile_width; 3],
                "each spell keeps one column, even on a short row"
            );
            assert!(
                marker.bottom() <= spell.top()
                    && (marker.left() - spell.left()).abs() <= crate::gui::theme::HAIRLINE_WIDTH
                    && level.top() - last_cantrip.bottom().max(roll.bottom())
                        >= crate::gui::theme::L
                    && level.bottom() <= missile.top(),
                "the heading starts above its first tile and a wider gap ends the group: \
                 {marker:?}, {spell:?}, {level:?}, {missile:?}"
            );
            assert!(
                level.left() < slots.left()
                    && level.top() <= slots.top()
                    && slots.bottom() <= level.bottom()
                    && empty.top() > missile.bottom()
                    && empty.left() == slots.left()
                    && shell.shows_text("No slots left"),
                "slot markers follow their level: {level:?}, {slots:?}, {empty:?}"
            );
            assert!(
                spell.bottom() <= roll.top()
                    && spell.left() == roll.left()
                    && roll.size.width == spell.size.width
                    && roll.size.height >= crate::gui::theme::MIN_TARGET,
                "the roll is a separate row under the spell: {roll:?}, {spell:?}"
            );
            shell.update_app(|app| {
                let mut wizard = app.party.sheet("9100002").unwrap().clone();
                wizard.source.raw["spells"]["class"][0]["definition"]["description"] =
                    ("<p>Hurl a mote of fire at a creature or object. Make a ranged spell attack.</p>".repeat(48)
                        + "<p>At level 17 the damage increases to 4d10.</p>").into();
                app.party.take_read(wizard);
            });
            shell.click("Fire Bolt");
            shell.settle();
            let grid = shell.expect_unclipped("party-sheet-body");
            let reader = shell.expect_unclipped("Spell reader");
            let heading = shell.expect_unclipped("Spell reader heading");
            let close = shell.expect_unclipped("Close spell");
            let text = shell.expect_unclipped("Reading area");
            assert!(reader.top() >= grid.bottom() && grid.size.height > reader.size.height);
            assert!(heading.top() >= reader.top() && heading.bottom() <= text.top());
            assert!(heading.contains(&close.center()));
            let visible_spell = shell.expect_unclipped("Fire Bolt");
            let visible_roll = shell.expect_unclipped("Roll Fire Bolt");
            assert_eq!(visible_spell.left(), spell.left());
            assert_eq!(visible_spell.size, spell.size);
            assert_eq!(
                visible_roll.bottom(),
                roll.bottom().min(grid.bottom()),
                "move only enough to keep the whole tile in view"
            );
            shell.capture(&format!(
                "party-spell-reader__layout__{}x{}",
                f32::from(size.width),
                f32::from(size.height)
            ));
            if size.height == px(640.) {
                assert!(!shell.shows_text("At level 17 the damage increases to 4d10."));
                tab_to_entry(shell, "Roll Fire Bolt");
                shell.press("space");
                shell.expect_unclipped("Sheet roll");
                tab_to_entry(shell, "Reading area");
                shell.press("end");
                assert!(shell.shows_text("At level 17 the damage increases to 4d10."));
                assert_eq!(shell.expect_unclipped("Spell reader heading"), heading);
                shell.click("Close spell");
                shell.click("Filter stat block");
                tab_to_entry(shell, "Fireball");
                shell.press("enter");
                shell.settle();
                shell.expect_unclipped("Fireball");
                shell.expect_unclipped("Close spell");
                shell.click("Filter stat block");
            }
            shell.click("Close spell");
            for tab in ["Equipment", "Features", "Background"] {
                shell.click(tab);
                let body = shell.expect_unclipped("party-sheet-body");
                assert_eq!(view.left(), body.left());
                assert_eq!(shell.expect_unclipped("party-score-strength"), score);
                assert_eq!(
                    shell.expect_unclipped(&format!("party-skill-row-{}", order[visible - 1])),
                    skills[visible - 1]
                );
                let state = tab.to_lowercase();
                shell.capture(&format!(
                    "party-sheet-{state}__layout__{}x{}",
                    f32::from(size.width),
                    f32::from(size.height)
                ));
            }
            shell.click("Stat block");
            // Two copies have the same printed rules. Only the one from the
            // staff must be cast as a ritual, at a particular level and DC.
            shell.update_app(|app| {
                let mut sheet = app.party.sheet("9100002").unwrap().clone();
                let ward = serde_json::json!({
                    "name": "Ember Ward", "level": 1, "range": {"origin": "Touch"},
                    "activation": {"activationType": 1, "activationTime": 1},
                    "description": "A creature that crosses the ward must make a Wisdom saving throw."
                });
                sheet.source.raw["spells"]["class"].as_array_mut().unwrap().extend([
                    serde_json::json!({"prepared": true, "definition": ward}),
                    serde_json::json!({"prepared": true, "definition": ward,
                        "castOnlyAsRitual": true, "castAtLevel": 3, "overrideSaveDc": 15,
                        "restriction": "While holding the staff"}),
                ]);
                app.party.take_read(sheet);
            });
            shell.click("Filter stat block");
            shell.type_in("Filter this page", "ember ward");
            let normal = shell.target_starting("Ember Ward · Touch · Action");
            let ritual = shell.target_starting("Ember Ward · Touch · Ritual only");
            shell.expect_unclipped(&normal);
            let tile = shell.expect_unclipped(&ritual);
            crate::gui::pages::reader::tests::rest_pointer(shell, tile.center());
            shell.wait(crate::gui::kit::link_card::WAIT + std::time::Duration::from_millis(50));
            shell.expect_unclipped("Link card");
            let facts = [
                "Base casting time: 1 action",
                "Cast at level: 3",
                "Save DC: 15",
                "Restriction: While holding the staff",
            ];
            for fact in facts {
                assert!(shell.shows_text(fact), "{fact} on the card at {size:?}");
            }
            shell.capture(&format!(
                "party-granted-spell__card__{}x{}",
                f32::from(size.width),
                f32::from(size.height)
            ));
            shell.click(&ritual);
            shell.expect_no_target("Link card", "the opened spell replaces the card");
            shell.expect_unclipped(&normal);
            for fact in facts {
                assert!(
                    shell.shows_text(fact),
                    "{fact} in the open spell at {size:?}"
                );
            }
            let heading = shell.expect_unclipped("Spell reader heading");
            let close = shell.expect_unclipped("Close spell");
            assert!(
                heading.top() - tile.bottom() <= crate::gui::theme::L * 3.,
                "the reader follows the filtered tiles: {heading:?} {tile:?}"
            );
            assert!(
                close.left() - heading.left() < crate::gui::theme::READER_MEASURE,
                "Close stays beside the spell title"
            );
            shell.capture(&format!(
                "party-granted-spell__open__{}x{}",
                f32::from(size.width),
                f32::from(size.height)
            ));
            (
                view.size,
                shell.whole_rows("party-member-"),
                text.size.height,
            )
        },
    );
    assert!(
        views.minimum.2 < views.compact.2
            && views.compact.2 < views.desktop.2
            && views.desktop.2 < views.tall.2,
        "a taller reader shows more lines: {views:?}"
    );
    assert!(views.minimum.0.height < views.narrow.0.height);
    assert!(
        views.compact.0.height < views.desktop.0.height
            && views.desktop.0.height < views.tall.0.height
    );
    assert!(
        views.narrow.0.width < views.compact.0.width
            && views.compact.0.width < views.desktop.0.width
    );
    assert!(
        views.minimum.1 > 1
            && views.narrow.1 == views.minimum.1
            && views.narrow.1 < views.compact.1
            && views.compact.1 < views.desktop.1
            && views.desktop.1 == views.tall.1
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
    shell.click("Clear spell filter");
    shell.click("Casting details");
    assert!(shell.has_text(|s| s.contains("Spell text shows the printed numbers.")));
    shell.click("Casting details");
    shell.click("Fire Bolt");
    assert!(shell.shows_text("Hurl a mote of fire at a creature or object."));
    assert!(shell.shows_text("Range: 120 ft"));
    let fire_bolt = shell.expect_unclipped("Fire Bolt");
    crate::gui::pages::reader::tests::rest_pointer(&mut shell, fire_bolt.center());
    shell.wait(crate::gui::kit::link_card::WAIT + std::time::Duration::from_millis(50));
    shell.expect_no_target("Link card", "the attack already has an open description");
    shell.expect_no_target("Sheet roll", "reading a spell does not roll it");
    shell.expect_unclipped("Close spell");
    shell.click("Mage Hand");
    assert!(!shell.shows_text("Hurl a mote of fire at a creature or object."));
    assert!(shell.shows_text("A spectral hand appears within range."));
    shell.click("Close spell");
    shell.expect_no_target("Close spell", "the grid gets the space back");
    let first = card(&mut shell, "9100001");
    let next = card(&mut shell, "9100002");
    assert_eq!(first.top(), next.top());
    assert_eq!(
        first.right(),
        next.left(),
        "the ribbon has no gap between character targets"
    );
    let hp = shell.expect_unclipped("Brannoch Vale HP");
    let ac = shell.expect_unclipped("Brannoch Vale AC");
    assert!(
        hp.right() <= ac.left(),
        "HP comes before AC: {hp:?}, {ac:?}"
    );
    let [pp, insight, dc] =
        ["PP", "Ins", "DC"].map(|label| shell.expect_unclipped(&format!("Brannoch Vale {label}")));
    assert!(pp.right() <= insight.left() && insight.right() <= dc.left());
    let kestrel = shell.target_starting("Kestrel Dunmoor · ");
    assert!(
        kestrel.contains("Bloodied") && kestrel.contains("Poisoned"),
        "{kestrel}"
    );
    let bag = shell.expect_unclipped("Party inventory");
    let tab = shell.expect_unclipped("Stat block");
    let chosen =
        |shell: &mut Shell| shell.read_app(|app| app.party.reader.selected.clone().unwrap());
    shell.scroll(
        next.center(),
        gpui::ScrollDelta::Pixels(gpui::point(px(-12.), px(0.))),
        gpui::Modifiers::default(),
    );
    let moved = card(&mut shell, "9100002");
    assert!(
        moved.left() < next.left() && moved.top() == next.top(),
        "horizontal trackpad scroll: {moved:?}, {next:?}"
    );
    shell.scroll(
        moved.center(),
        gpui::ScrollDelta::Lines(gpui::point(0., -0.5)),
        gpui::Modifiers::default(),
    );
    assert_eq!(
        chosen(&mut shell),
        "9100002",
        "scrolling leaves the sheet alone"
    );
    assert!(
        card(&mut shell, "9100002").left() < moved.left(),
        "a mouse wheel scrolls the ribbon"
    );
    assert_eq!(shell.expect_unclipped("Party inventory"), bag);
    assert_eq!(shell.expect_unclipped("Stat block"), tab);
    shell.capture("party-ribbon__scrolled__960x640");
    focus_ribbon(&mut shell);
    shell.press("end");
    assert_eq!(
        chosen(&mut shell),
        "9100002",
        "End moves the cursor before choosing"
    );
    let last = card(&mut shell, "9100005");
    assert!(last.right() <= bag.left());
    shell.expect_unclipped("Selected sheet name");
    assert!(shell.shows_text("Iselle Marrowind"));
    assert_eq!(shell.expect_unclipped("Stat block"), tab);
    let tip = "party-member-9100005-words";
    shell.expect_unclipped(tip);
    shell.scroll(
        last.center(),
        gpui::ScrollDelta::Pixels(gpui::point(px(4000.), px(0.))),
        Default::default(),
    );
    shell.expect_no_target(
        "id:party-member-9100005",
        "the wheel moves the focused card out of view",
    );
    shell.expect_no_target(tip, "the hint leaves with its card");
    shell.capture("party-ribbon__offscreen__960x640");
    shell.press("left end enter");
    shell.expect_no_target(tip, "choosing a character leaves the tabs clear");
    assert_eq!(chosen(&mut shell), "9100005");
    shell.expect_no_target("Selected sheet name", "the selected card supplies the name");
    shell.capture("party-ribbon__last-member__960x640");
    shell.press("home right enter");
    assert_eq!(chosen(&mut shell), "9100002");
    assert_eq!(card(&mut shell, "9100001"), first);
    shell.press("alt-left");
    assert_eq!(chosen(&mut shell), "9100005");
    assert_eq!(card(&mut shell, "9100005"), last);
    assert_eq!(shell.expect_unclipped("Party inventory"), bag);
    shell.click("Find a party member");
    shell.type_in("Find a character, class or condition", "poisoned");
    shell.press("down enter");
    assert_eq!(chosen(&mut shell), "9100003");
    card(&mut shell, "9100003");
    shell.press("ctrl-k");
    shell.expect_unclipped("Sheet comparisons");
    shell.capture("party-ribbon__lookup__960x640");
    shell.press("escape");
    focus_ribbon(&mut shell);
    shell.press("home right enter");
    assert_eq!(chosen(&mut shell), "9100002");
    shell.press("ctrl-k");
    shell.click("Filter stat block");
    let point = shell.expect_unclipped("party-sheet-body").center();
    shell.scroll(
        point,
        gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-120.))),
        Default::default(),
    );
    let before = shell.expect_bounds("party-stats", "the unfiltered overview");
    shell.type_in("Filter this page", "fire bolt");
    shell.expect_unclipped("Fire Bolt");
    shell.capture("party-ribbon__lookup-match__960x640");
    shell.replace_in("Filter this page", "absent");
    assert!(
        shell.shows_text(&crate::design::no_matches("actions, spells or traits")),
        "the empty result fits beside Lookup"
    );
    shell.capture("party-ribbon__lookup-empty__960x640");
    shell.click("Clear sheet search");
    assert_eq!(
        shell.expect_bounds("party-stats", "the restored overview"),
        before,
        "clearing restores the overview offset"
    );
    shell.click("Filter stat block");
    shell.press("ctrl-k escape");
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
    let clear = shell.expect_unclipped("Clear spell filter");
    shell.type_in("Filter this page", "missile");
    assert_eq!(shell.expect_unclipped("Clear spell filter"), clear);
    shell.expect_unclipped("Clear sheet search");
    shell.expect_no_target("Magic Missile", "the name must also satisfy Ritual");
    shell.click_through(&["Filter spells", "Prepared"]);
    shell.expect_unclipped("Magic Missile");
    shell.click_through(&["Filter spells", "Ritual", "Clear sheet search"]);
    shell.expect_unclipped("Light · Ritual");
    shell.expect_unclipped("Clear spell filter");
    shell.expect_no_target(
        "Spiritual Weapon",
        "a mention in the spell name is not a tag",
    );
    shell.expect_no_target("Ritual Adept", "the filter shows spells only");
    assert!(!shell.shows_text("Spiritual Weapon"));
    assert!(!shell.has_text(|s| s.contains("Ritual Adept")));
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
    pub fireball: bool,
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
        fireball: shell.shows_text("Fireball"),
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
    shell.wait(crate::gui::kit::link_card::WAIT + std::time::Duration::from_millis(50));
    shell.expect_unclipped("Link card");
    assert!(shell.shows_text("A small object gives light."));
    shell.press("enter");
    shell.expect_no_target("Link card", "the sheet opens the description in place");
    assert!(
        shell.shows_text("A small object gives light."),
        "Enter opens the filtered spell"
    );
    assert_eq!(shell.accessible("Button", "Light")["expanded"], true);
    let picture = shell.capture_pixels("party-disclosures__01-spell__1200x800");
    shell.expect_focus_ring(&picture, "Light");
    let panel = shell.expect_unclipped("Spell reader");
    let heading = shell.expect_unclipped("Spell reader heading");
    let c = crate::gui::theme::colors();
    shell.expect_ring_color(&picture, "Spell reader heading", c.hairline);
    assert_eq!(heading.origin, panel.origin);
    assert_eq!(heading.right(), panel.right());

    shell.click("Filter this page");
    shell.press("ctrl-a backspace");
    assert!(
        shell.shows_text("A small object gives light."),
        "clearing the filter keeps Light open"
    );
    let picture = shell.capture_pixels("party-disclosures__01b-unfocused-spell__1200x800");
    shell.expect_ring_color(&picture, "Light", c.selected_mark);
    shell.expect_ring_color(&picture, "Mage Hand", c.raised);
    let light = shell.expect_unclipped("Light");
    expect_sheet_color(
        &mut shell,
        &picture,
        light.left() + crate::gui::theme::XS,
        light.center().y,
        c.selected,
    );
    tab_to_entry(&mut shell, "Light");
    shell.wait(crate::gui::kit::link_card::WAIT + std::time::Duration::from_millis(50));
    shell.expect_no_target(
        "Link card",
        "refocusing an open spell keeps one description",
    );
    shell.press("space");
    assert_eq!(shell.accessible("Button", "Light")["expanded"], false);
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
    shell.expect_unclipped("Aegis");
    shell.expect_unclipped("Magic Missile · Always prepared");
    shell.expect_no_target("Shield · Not prepared", "prepared means available");
    shell.expect_no_target("Arc · Preparation unknown", "unreported preparation");
    shell.expect_no_target("Ash Veil", "cantrips do not need preparation");
    shell.click("Filter spells");
    shell.expect_unclipped("Prepared (checked)");
    shell.click("All spells");
    shell.expect_no_target("Clear sheet search", "All spells replaces the typed filter");
    shell.expect_unclipped("Shield · Not prepared");
    shell.replace_in("Filter this page", "unknown");
    shell.expect_unclipped("Arc · Preparation unknown");
    shell.expect_no_target("Aegis", "the sheet reports this spell as prepared");
    shell.replace_in("Filter this page", "not prepared");
    shell.expect_unclipped("Shield · Not prepared");
    shell.expect_no_target("Magic Missile · Always prepared", "the exact inverse");
    shell.replace_in("Filter this page", "concentration");
    shell.expect_bounds("Cantrips 1", "the hidden details are searchable");
    shell.expect_unclipped("Ash Veil");
    assert!(shell.shows_text("30\u{a0}ft ·\u{a0}Action ·\u{a0}Concentration"));
    assert!(!shell.shows_text("A cloud of ash rises."));
    shell.capture("party-disclosures__02-cantrip__1200x800");
    shell.click("Filter this page");
    shell.press("ctrl-a backspace");
    read_cantrip(&mut shell);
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
    let check_rail = |shell: &mut Shell, result: &str| {
        shell.click("id:rail-preview");
        assert!(
            shell.shows_text(result),
            "the rail shows the selected sheet’s roll"
        );
        shell.press("escape");
    };
    shell.click(&first);
    shell.expect_unclipped(&dagger);
    check_rail(&mut shell, &dagger);
    shell.capture("party-disclosures__03-first-dagger__1200x800");
    shell.click(&second);
    shell.expect_unclipped(&other);
    check_rail(&mut shell, &other);
    shell.capture("party-disclosures__04-second-dagger__1200x800");
    shell.click(&first);
    shell.update_app(|app| {
        let id = app.party.reader.selected.clone().unwrap();
        let mut sheet = app.party.sheet(&id).unwrap().clone();
        for name in ["Aegis", "Gaze"] {
            sheet.character.attacks.push(serde_json::json!({
                "name": name, "saveInfo": {"value": 15, "label": "Wisdom"}
            }));
        }
        app.party.take_read(sheet);
    });
    shell.click("Filter stat block");
    shell.type_in("Filter this page", "aegis");
    shell.expect_no_target("Read Aegis", "the spell itself opens its description");
    let aegis = shell.target_starting("Aegis · DC 15 Wisdom");
    tab_to_entry(&mut shell, &aegis);
    shell.wait(crate::gui::kit::link_card::WAIT + std::time::Duration::from_millis(50));
    let card = shell.expect_unclipped("Link card");
    assert!(shell.shows_text("Press the name to read the spell."));
    assert!(
        shell
            .unique_text(|words, at| words == "DC 15 Wisdom" && card.contains(&at.center()))
            .is_some(),
        "the preview itself shows the save, even when the tile repeats it"
    );
    assert!(!shell.shows_text("Rolls damage only."));
    shell.press("enter");
    shell.expect_no_target("Link card", "the description is open");
    assert_eq!(shell.accessible("Button", &aegis)["expanded"], true);
    assert!(shell.shows_text("No description supplied."));
    shell.replace_in("Filter this page", "gaze");
    shell.expect_unclipped("Gaze · DC 15 Wisdom.");
    assert!(shell.shows_text("Attacks 0"));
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

/// T7: a campaign with no D&D Beyond link has a party made by hand. `New character…` opens a
/// form; Ctrl+S writes the note, and the member is in the list and the party's glances. An edit
/// whose file changed outside Splat keeps the outside words and the DM's values, with the
/// reason. A wrong note in the folder is named and stops only itself.
#[test]
fn a_party_made_by_hand() {
    let mut sizes = Vec::new();
    for (w, h) in [
        (960., 640.),
        (960., 1080.),
        (1200., 800.),
        (1920., 1080.),
        (1920., 2160.),
        (3840., 2160.),
    ] {
        let mut shell = Shell::with_size(
            &format!("party-by-hand-{w}"),
            Seed::Campaign,
            gpui::size(px(w), px(h)),
        );
        shell.update_app(|app| {
            let _ = app.campaigns.link(None);
        });
        shell.click("Party");
        assert!(shell.shows_text("No characters yet"));
        assert_eq!(
            crate::gui::kit::probe::find_all("New character…").len(),
            1,
            "the empty roster has one New character… button"
        );
        shell.capture(&format!("party__12-no-party-yet__{w}x{h}"));
        shell.block_campaign_drafts();
        if w == 1200. {
            shell.press("ctrl-n");
        } else {
            shell.click("id:party-empty-add");
        }
        shell.expect_no_target("Party members", "the first form needs no empty list");
        shell.expect_no_target("New character…", "the first form is already open");
        assert!(shell.shows_text("Name, level, armor class and maximum HP are required."));
        shell.type_text("Ana Brightwater");
        assert_eq!(
            shell.read_app(|app| app.party.by_hand.form.as_ref().unwrap().form.name.clone()),
            "Ana Brightwater"
        );
        shell.replace_in("Level", "21");
        assert!(shell.shows_text("Level must be a whole number from 1 to 20."));
        assert!(!shell.shows_text("Discard to switch campaign."));
        shell.capture(&format!("party__13a-invalid-level__{w}x{h}"));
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
        for (upper, lower) in [
            ("Level", "Armor class"),
            ("Class", "Maximum HP"),
            ("Armor class", "Passive perception"),
            ("Maximum HP", "Passive insight"),
            ("Initiative modifier", "Passive investigation"),
        ] {
            let top = shell.expect_unclipped(Query::under("party-hand-scroll:new", upper));
            let bottom = shell.expect_unclipped(Query::under("party-hand-scroll:new", lower));
            assert!(
                (top.left() - bottom.left()).abs() < px(1.),
                "columns: {top:?} {bottom:?}"
            );
        }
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
        let name = shell.expect_unclipped("Name");
        let save = shell.expect_unclipped("Save character");
        assert!(name.size.width <= crate::gui::theme::READER_MEASURE);
        assert!(
            save.right() <= name.right() + crate::gui::theme::L,
            "{save:?} beside {name:?}"
        );
        shell.expect_unclipped("Delete Ana Brightwater");
        sizes.push((
            name.size.width,
            shell.expect_unclipped("Party members").size.width,
        ));
        // Keep each label with its value in the same card. A missing comparison has a dash.
        if w < 1000.0 {
            let pp = shell.expect_unclipped("Ana Brightwater PP");
            assert!(
                shell
                    .texts()
                    .iter()
                    .any(|(words, at)| words.contains("13") && pp.contains(&at.center())),
                "13 in Ana’s PP cell"
            );
            let row = crate::gui::kit::probe::unique_name(|name| {
                name.starts_with("Ana Brightwater · Guest · ")
            })
            .expect("the guest row");
            assert!(
                row.contains("Passive Insight —") && !row.contains("Spell save DC"),
                "unknown passive scores use one dash in the roster and bar: {row}"
            );
        }
        shell.capture(&format!("party__14-character-saved__{w}x{h}"));
        if w == 1200. {
            shell.click("Connect D&D Beyond");
            shell.press("alt-left");
            shell.update_app(|app| app.settings.simulate(crate::settings::Account::Connected));
            shell.click("Open Link and folder");
            shell.press("alt-left");
            shell.expect_unclipped("Delete Ana Brightwater");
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
            assert!(shell.shows_text("Made by hand · Current HP 9"));
            assert!(
                shell
                    .target_starting("Ana Brightwater · Guest · ")
                    .contains("HP from Bridge Ambush")
            );
            assert_eq!(
                shell.read_app(|app| app.party.by_hand.form.as_ref().unwrap().form.max_hp.clone()),
                "28"
            );
            shell.update_app(|app| {
                app.party.set_tonight(None);
            });
        }
        if w != 1200.0 && !(w == 960.0 && h == 1080.0) {
            continue;
        }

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
        shell.replace_in("Level", "8");
        shell.outside_change_of(path, original.as_bytes(), |root| {
            root.app.party.by_hand.members()[0].facts.level == Some(3)
        });
        assert_eq!(level(&mut shell), "8", "the typed level stays");
        assert!(shell.shows_text("On disk: 3"));
        shell.expect_bounds(
            "Save row: Changed on disk",
            "Save waits while the file differs",
        );
        shell.press("ctrl-s");
        assert_eq!(level(&mut shell), "8");
        assert!(shell.read_app(|app| app.party.by_hand.form.as_ref().unwrap().error.is_none()));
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
        shell.replace_in("Level", "4");
        shell.click("New character…");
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
                && save_error.contains("Discard to load the current note")
                && shell.shows_text(&save_error),
            "the failure names the changed file and how to inspect it: {save_error}"
        );
        assert_eq!(level, "4", "the DM's value stays");
        // A new form waits for the unsaved one: the values stay, and the form says why.
        shell.click("New character…");
        let (error, level) = shell.read_app(|app| {
            let draft = app.party.by_hand.form.as_ref().unwrap();
            (draft.error.clone(), draft.form.level.clone())
        });
        assert_eq!(
            (error.as_deref(), level.as_str()),
            (Some(save_error.as_str()), "4"),
            "an unsaved form stays open"
        );
        assert!(!shell.shows_text(splat_party::members::SAVE_OR_DISCARD));
        assert!(!shell.shows_text("Save or discard to switch campaign."));
        assert!(
            shell.shows_text(&save_error),
            "the failed save still says why"
        );
        // Only the roster needs a mark. The save row already shows the form status.
        let row = shell
            .read(|root| root.app.party.by_hand.members()[0].id)
            .to_string();
        let row = shell
            .bounds(&format!("id:party-member-{row}"))
            .expect("Ana's row");
        let marks = crate::gui::kit::probe::find_all("Unsaved");
        assert_eq!(marks.len(), 1, "only the row needs a mark: {marks:?}");
        shell.expect_no_target("id:party-hand-unsaved", "the form already has a save row");
        assert!(shell.shows_text("On disk: 3"));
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
            shell.shows_text("Discarded the draft."),
            "Discard leaves its result"
        );
        let undo = shell.expect_unclipped("Undo discard of Ana Brightwater");
        let field = shell.expect_unclipped("Name");
        let roster = shell.expect_unclipped("Party members");
        assert!(
            undo.top() > field.bottom() && undo.left() < roster.right(),
            "Undo stays in the page footer: {undo:?} {field:?} {roster:?}"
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
                shell
                    .read_root_window(crate::gui::SplatRoot::side_width)
                    .is_some(),
                "Lookup is beside the page"
            );
            let name = shell.expect_bounds("Name", "the form's Name field");
            let back = shell.expect_unclipped("Back to the party");
            let head = shell.expect_unclipped("party-hand-heading");
            assert!(
                head.top() >= back.bottom() + crate::gui::theme::M,
                "the portrait clears Back: {head:?} {back:?}"
            );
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
    let [min, narrow, compact, desktop, tall, full] = sizes.as_slice() else {
        unreachable!()
    };
    assert!(
        min.1 == narrow.1
            && narrow.1 < compact.1
            && compact.1 < desktop.1
            && desktop.1 == tall.1
            && tall.1 < full.1,
        "the ribbon gains room as the window widens: {sizes:?}"
    );
    assert!(
        min.0 + crate::gui::theme::HAIRLINE_WIDTH * 2.
            == crate::gui::theme::READER_MEASURE - crate::gui::theme::SCROLL_BAR_WIDTH
            && min.0 == compact.0
            && compact.0 == desktop.0
            && desktop.0 == full.0,
        "the fields fill the form up to its scroll bar: {sizes:?}"
    );
}

/// Issue 1120: Delete of a member made by hand, by the list's keys. It waits while the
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
    shell.click("New character…");
    for (field, words) in [
        ("Name", "Bram Oakes"),
        ("Level", "2"),
        ("Class", "Rogue"),
        ("Armor class", "14"),
        ("Maximum HP", "15"),
        ("Initiative modifier", "+3"),
        ("Passive perception", "12"),
    ] {
        shell.replace_in(Query::under("party-hand-scroll:new", field), words);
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
    focus_ribbon(shell);
    shell.press("home delete");
    assert!(!ana.exists(), "Delete removes A's note");
    assert!(shell.shows_text("Deleted “Ana Brightwater”."));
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
    focus_ribbon(shell);
    shell.press("home delete");
    assert!(!ana.exists(), "Delete removes A's note");
    assert!(bram.exists(), "B stays");
    focus_ribbon(shell);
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
    shell.expect_unclipped("Undo delete Bram Oakes");
    shell.click_through(&["1 older result", "Undo delete Ana Brightwater"]);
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
    assert_eq!(names(shell), ["Ana Brightwater"]);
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
    // Delete A from the form. A file another program writes at its path stays.
    shell.click("Delete Ana Brightwater");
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
    assert!(!shell.has_text(|words| words.contains("Deleted “Ana Brightwater”.")));
    shell.expect_bounds("Undo delete Ana Brightwater", "a retry stays available");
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
    let views = crate::gui::harness::layout(
        "party-read",
        Seed::Campaign,
        |shell| {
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
        },
        |shell| {
            let size = shell.size();
            let dims = format!("{}x{}", f32::from(size.width), f32::from(size.height));
            let first = shell.read_app(|app| app.party.reader.members[0].clone());
            let second = shell.read_app(|app| app.party.reader.members[1].clone());
            let details = crate::gui::kit::probe::unique_name(|name| {
                name.starts_with(&format!("{} · ", second.name))
            })
            .unwrap();
            assert!(details.contains("Read failed · 3 h ago"), "{details}");
            assert!(shell.shows_text("Read failed · 3 h ago"));
            assert!(!shell.has_text(|s| s.contains("The second read failed.")));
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
            let before = positions(shell);
            let finish = shell.update_app(|app| app.party.reader.hold_roster());
            assert!(shell.has_text(|s| s.starts_with("Reading…")));
            assert_eq!(positions(shell), before);
            assert!(!shell.shows_text("Already refreshing."));
            use crate::gui::theme::{Type, TypeFace as _};
            let account = shell
                .text_bounds(|s| s == "Connected")
                .expect("account status");
            assert!(
                account.size.height <= Type::Small.line_px(),
                "keep Connected on one line: {account:?}"
            );
            shell.capture(&format!("party-read__refreshing__{dims}"));
            let roster = shell.read_app(|app| app.party.reader.members.clone());
            finish(Ok(roster));
            shell.settle();
            assert_eq!(positions(shell), before);
            shell.click(&format!("id:party-member-{}", second.id));
            assert!(shell.has_text(|s| s.contains("The second read failed.")));
            assert_eq!(positions(shell), before);
            let room = shell.expect_unclipped("party-sheet-body").size;
            shell.capture(&format!("party-read__stale__{dims}"));
            shell.update_app(|app| {
                let record = app.party.sheet(&second.id).unwrap().clone();
                app.party.take_read(record);
            });
            assert!(!shell.has_text(|s| s.contains("The second read failed.")));
            assert_eq!(positions(shell), before);
            shell.update_app(|app| {
                app.party.reader.sheets.remove(&second.id);
            });
            assert!(shell.shows_text("Not read yet. Select Refresh party."));
            let finish = shell.update_app(|app| {
                let reader = &mut app.party.reader;
                reader.members.clear();
                reader.sheets.clear();
                reader.selected = None;
                reader.loaded = false;
                reader.hold_roster()
            });
            assert!(shell.shows_text("Reading the party…"));
            shell.capture(&format!("party-read__first__{dims}"));
            finish(Err("No roster reply.".into()));
            shell.settle();
            assert!(shell.shows_text("Could not read the party"));
            assert!(shell.has_text(|s| s.starts_with("No roster reply. Retry in ")));
            assert!(!shell.has_text(|s| s.contains("See your players’ characters")));
            assert!(!shell.shows_text("This campaign has no party members"));
            shell.expect_unclipped("New character…");
            shell.expect_unclipped("Refresh party");
            shell.screen_reader();
            let refresh = shell.accessible("Button", "Refresh party");
            assert!(
                refresh["description"]
                    .as_str()
                    .unwrap()
                    .starts_with("Retry in ")
            );
            shell.capture(&format!("party-read__failed__{dims}"));
            room
        },
    );
    assert!(
        views.minimum.height < views.compact.height
            && views.compact.height < views.desktop.height
            && views.desktop.height < views.tall.height
            && views.minimum.height < views.narrow.height
    );
    assert!(
        views.minimum.width < views.compact.width
            && views.compact.width < views.desktop.width
            && views.desktop.width <= views.full_4k.width
    );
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
        shell.screen_reader();
        assert_eq!(shell.accessible("Switch", "Combat sync")["toggled"], "True");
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
        let initial = shell.expect_unclipped("Read now");
        shell.capture(&format!("signed-in__05-party-sync-on__{size}"));
        let target = shell.update_app(|app| {
            app.party.simulate_sheet_read(62, &serde_json::json!({
                "id": owner.character, "canEdit": true, "removedHitPoints": 62, "temporaryHitPoints": 0
            }));
            app.party.reader.member_name(&owner.character.to_string()).to_owned()
        });
        shell.expect_no_target("Sheet conditions", "no values for this group");
        shell.expect_no_target("Limited uses spent", "no values for this group");
        shell.click("Restore to life…");
        assert!(!shell.read_app(|app| app.party.combat().unwrap().awaiting_action()));
        assert!(shell.has_text(|s| s.contains(&target) && s.contains("D&D Beyond")));
        shell.expect_unclipped("Restore 1 HP");
        shell.click("Full HP");
        shell.expect_unclipped("Restore full HP");
        shell.expect_unclipped("Cancel");
        assert!(!shell.read_app(|app| app.party.combat().unwrap().awaiting_action()));
        shell.capture(&format!("signed-in__05b-restore-life__{size}"));
        shell.press("escape");
        assert!(!shell.read_app(|app| app.party.combat().unwrap().awaiting_action()));
        shell.expect_no_target("Restore full HP", "Escape cancels the review");
        shell.click("Long rest…");
        assert!(
            shell.read_window(crate::gui::kit::dialog::any_open),
            "a long rest uses the recovery dialog"
        );
        shell.expect_unclipped("Take long rest");
        shell.capture(&format!("signed-in__05c-long-rest__{size}"));
        shell.press("escape");
        assert!(!shell.read_app(|app| app.party.combat().unwrap().awaiting_action()));
        read_sheet(&mut shell);
        shell.expect_unclipped("Read now");
        assert!(shell.shows_text("Matched at last read"));
        assert!(shell.shows_text("Connected · Combat sync on · Last read 3 h ago"));
        assert!(
            shell.has_text(|text| text.starts_with("Last read ") && text.ends_with("Can edit"))
        );
        rooms.push(shell.expect_unclipped("party-sheet-body").size);
        shell.expect_no_target("Spell slots spent", "this fighter has no spell slots");
        shell.expect_no_target("Has inspiration", "the checkbox supplies the label");
        shell.expect_bounds("Inspiration", "the one label");
        shell.capture(&format!("signed-in__07-party-sync-editable__{size}"));
        let controls = |shell: &mut Shell| {
            [
                "Read now",
                "Decrease Current HP",
                "Increase Current HP",
                "Increase Temporary HP",
                "Combat sync",
                "Refresh party",
            ]
            .map(|name| shell.expect_unclipped(name))
        };
        let before = controls(&mut shell);
        assert_eq!(
            before[0], initial,
            "the first sheet read moved Read now at {size}"
        );
        let finish = shell.update_app(|app| app.party.editor_mut(owner).unwrap().hold_read());
        assert!(shell.shows_text("Reading…"));
        assert_eq!(
            controls(&mut shell),
            before,
            "the read moved a control at {size}"
        );
        assert!(
            !shell.shows_text("Sync pending"),
            "a clean read has no pending edit"
        );
        shell.capture(&format!("signed-in__08-party-sync-checking__{size}"));
        shell.update_app(|app| finish(app.party.editor_mut(owner).unwrap()));
        assert!(!shell.shows_text("Reading…"));
        assert_eq!(
            controls(&mut shell),
            before,
            "the reply moved a control at {size}"
        );
        shell.replace_in("Current HP", "99");
        assert_eq!(
            controls(&mut shell),
            before,
            "an invalid value leaves rows in place"
        );
        shell.expect_unclipped("Current HP");
        assert!(
            shell.shows_text("Enter 0 to 62."),
            "show the range at {size}"
        );
        assert!(shell.shows_text("Matched at last read"));
        assert!(!shell.shows_text("Matches D&D Beyond") && !shell.shows_text("Synced"));
        assert!(shell.has_text(|words| words.contains("Press Enter or leave the field")));
        assert_eq!(values(&mut shell, "hp", "removedHitPoints"), 4);
        shell.capture(&format!("signed-in__08b-party-sync-invalid__{size}"));
        shell.press("escape");
        assert!(!shell.shows_text("Enter 0 to 62."));
        shell.update_app(|app| {
            app.party
                .editor_mut(owner)
                .unwrap()
                .simulate_read_error("No reply from this sheet.")
        });
        assert!(shell.shows_text("Read failed · Last read 3 h ago"));
        assert!(shell.shows_text("Read failed · 3 h ago"));
        assert!(shell.shows_text("No reply from this sheet."));
        assert!(shell.has_text(|s| s.starts_with("Retry in ") && s.ends_with(" s")));
        assert!(!shell.shows_text("Reads every 15 seconds"));
        shell.expect_unclipped("Read now");
        assert_eq!(
            controls(&mut shell),
            before,
            "a failed read moved a control at {size}"
        );
        shell.capture(&format!("signed-in__09-sync-error__{size}"));
        let other = shell.read_app(|app| app.party.reader.members[1].id.clone());
        shell.click(&format!("id:party-member-{other}"));
        assert!(
            shell.shows_text("Read failed · 3 h ago"),
            "an off-screen sheet still owns the failure"
        );
        assert!(!shell.shows_text("No reply from this sheet."));
        shell.click(&format!("id:party-member-{}", owner.character));
        assert!(shell.shows_text("No reply from this sheet."));
        shell.click("Read now");
        read_sheet(&mut shell);
        assert!(!shell.shows_text("No reply from this sheet."));
        assert_eq!(
            controls(&mut shell),
            before,
            "a successful retry moved a control at {size}"
        );
        shell.update_app(|app| {
            let sync = app.party.editor_mut(owner).unwrap();
            sync.open_rest(true);
            sync.take_rest().unwrap();
            sync.simulate_lost_action();
        });
        assert!(shell.shows_text("Sync error · Last read 3 h ago"));
        assert_eq!(
            controls(&mut shell),
            before,
            "a lost rest reply moved a control at {size}"
        );
        shell.capture(&format!("signed-in__09b-sync-lost-reply__{size}"));
        assert!(
            shell.has_text(|text| text.starts_with("Next read in ")),
            "the countdown names a read after a lost rest"
        );
        check_dismiss(
            &mut shell,
            "No reply about the rest",
            crate::design::outcome::DISMISS_NAME,
        );
        let follow_up = shell.update_app(|app| {
            app.party
                .editor_mut(owner)
                .unwrap()
                .simulate_failure("Read failed.")
        });
        assert!(follow_up.is_none(), "Party never replays the lost rest");
        read_sheet(&mut shell);
        shell.click(crate::design::outcome::DISMISS_NAME);
        assert_eq!(
            controls(&mut shell),
            before,
            "dismissing the sync result moved a control at {size}"
        );
        shell.click("Equipment");
        shell.expect_bounds("Combat sync", "the other tab keeps the switch");
        shell.expect_no_target("Decrease Current HP", "the other tab closes the editor");
        shell.click_through(&["Stat block", "Sync"]);
        shell.click("Short rest…");
        assert!(
            shell.read_window(crate::gui::kit::dialog::any_open),
            "a short rest uses the recovery dialog"
        );
        let rest_controls = |shell: &mut Shell| {
            [
                "Fighter (d10)",
                "Reset the maximum HP modifier to 0",
                "Increase Fighter (d10)",
                "Cancel",
                "Take short rest",
            ]
            .map(|name| shell.expect_unclipped(name))
        };
        let before = rest_controls(&mut shell);
        assert!(shell.shows_text("This spends no Hit Dice."));
        shell.capture(&format!("signed-in__06-party-short-rest__{size}"));
        shell.replace_in("Fighter (d10)", "12");
        assert!(!shell.shows_text("Correct the Hit Dice amounts or cancel this rest."));
        let invalid = rest_controls(&mut shell);
        assert_eq!(invalid, before, "the range moved a control at {size}");
        let [well, reset, ..] = invalid;
        let range = shell
            .text_bounds(|words| words == "Enter 0 to 4.")
            .expect("Hit Dice range");
        assert!(
            well.bottom() <= range.top() && range.bottom() < reset.top(),
            "the range needs a clear line below the well at {size}"
        );
        shell.capture(&format!("signed-in__06b-short-rest-invalid__{size}"));
        shell.replace_in("Fighter (d10)", "0");
        assert!(!shell.shows_text("Enter 0 to 4."));
        assert_eq!(rest_controls(&mut shell), before, "corrected at {size}");
        shell.click("Increase Fighter (d10)");
        assert!(!shell.shows_text("This spends no Hit Dice."));
        assert_eq!(
            rest_controls(&mut shell),
            before,
            "spending a die at {size}"
        );
        // At 960 × 640 the sheet scrolls: a wheel over a stepper whose well does not have the
        // keyboard scrolls the sheet and leaves the number.
        if h == 640.0 {
            shell.click_through(&["Cancel", "Stat block", "Sync"]);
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
    let mut bars = Vec::new();
    for (w, h) in [
        (960., 640.),
        (960., 1080.),
        (1200., 800.),
        (1920., 1080.),
        (1920., 2160.),
        (3840., 2160.),
    ] {
        let size = format!("{w}x{h}");
        let mut shell = signed_in(
            &format!("signed-in-hand-{w}"),
            gpui::size(gpui::px(w), gpui::px(h)),
        );
        shell.capture(&format!("party__23-linked__{size}"));
        if h >= 1080. {
            assert!(shell.shows_text("Survival"), "all skills fit at {size}");
        }
        assert!(shell.has_text(|s| s.contains("Last read 3 h ago")));
        shell.click("New character…");
        assert!(!shell.has_text(|s| s.contains("Last read")));
        shell.expect_bounds("Refresh party", "the party can still refresh");
        for (field, words) in [
            ("Name", "Bex Hand"),
            ("Armor class", "15"),
            ("Maximum HP", "22"),
        ] {
            shell.replace_in(Query::under("party-hand-scroll:new", field), words);
        }
        shell.press("ctrl-s");
        assert_eq!(
            shell.read_app(|app| app.party.by_hand.members().len()),
            1,
            "the member made by hand is saved"
        );
        shell.capture(&format!("signed-in__09-hand-beside-linked__{size}"));
        let linked = shell.read_app(|app| app.party.reader.members[0].id.clone());
        focus_ribbon(&mut shell);
        shell.press("home enter");
        assert_eq!(
            shell.read_app(|app| app.party.selected_sheet().map(str::to_owned)),
            Some(linked.clone())
        );
        read_sheet(&mut shell);
        assert!(shell.shows_text("Connected · Combat sync on · Last read 3 h ago"));
        let check_manual =
            |shell: &mut Shell, member: &str| {
                assert!(shell.shows_text(member));
                assert!(shell.shows_text("Connected"));
                assert!(!shell.has_text(
                    |s| s.contains("Connected · Combat sync on") || s.contains("Last read")
                ));
                shell.expect_bounds("Refresh party", "refresh stays on the manual form");
                assert!(shell.read_app(|app| app.party.combat().unwrap().ready()
                    && app.party.reader.selected.as_ref() == Some(&linked)));
            };
        focus_ribbon(&mut shell);
        shell.press("end enter");
        check_manual(&mut shell, "Bex Hand");
        shell.click("New character…");
        check_manual(&mut shell, "New character");
        shell.click("Cancel");
        check_manual(&mut shell, "Bex Hand");
        assert!(shell.read_app(|app| app.party.selected_sheet().is_none()
            && app.party.by_hand.selected == Some(app.party.by_hand.members()[0].id)));
        focus_ribbon(&mut shell);
        shell.press("home enter");
        assert!(shell.shows_text("Connected · Combat sync on · Last read 3 h ago"));
        focus_ribbon(&mut shell);
        shell.press("end enter");
        assert!(
            crate::gui::kit::probe::names()
                .iter()
                .any(|name| name.starts_with("Bex Hand · ") && name.contains("Made by hand"))
        );
        // The party bar: the member made by hand's hover names where its HP comes from.
        shell.update_app(|app| app.sessions.party_bar = Some(true));
        shell.click("Session");
        let item =
            crate::gui::kit::probe::unique_name(|name| name.starts_with("Bex Hand · HP 22/22"))
                .expect("the bar holds the member made by hand");
        assert!(
            !item.contains(splat_party::party_bar::HpFrom::Sheet.words()),
            "manual HP has no linked source: {item}"
        );
        assert!(
            item.contains("Made by hand") && !item.contains("Sheets last read"),
            "a manual member has no linked sheet fetch time: {item}"
        );
        let at = shell.bounds(&item).expect("its item").center();
        // Hover updates the party bar. Dispatch with the root free for its listener.
        shell.pointer_batch(vec![pointer::hover(at)]);
        let id = shell.read_app(|app| {
            let party = app.party.glances(&Default::default());
            let short = |name| {
                party
                    .iter()
                    .find(|g| g.name == name)
                    .unwrap()
                    .short_name
                    .as_str()
            };
            assert_eq!((short("Brannoch Vale"), short("Bex Hand")), ("Br.", "Be."));
            assert_eq!(app.party.glance_source(&party).short, "Mixed HP");
            app.party.by_hand.members()[0].id
        });
        let tip = shell.expect_unclipped(&format!("party-bar-details-{id}"));
        let line = shell.expect_unclipped("party-bar-items");
        assert!(
            tip.bottom() <= line.top(),
            "the tip clears HP: {tip:?} {line:?}"
        );
        bars.push(shell.expect_unclipped(&item).size.width);
        shell.capture(&format!("signed-in__11-hand-hp-hover__{size}"));
        shell.click("Party");
        if w == 1200. {
            shell = shell.reopen(&format!("signed-in-hand-{w}"));
            shell.wait_until("the linked members on restart", sheet_ready);
            assert_eq!(
                shell.read_app(|app| app.party.by_hand.selected),
                Some(id),
                "the linked roster must leave the manual choice open"
            );
            shell.expect_unclipped("Delete Bex Hand");
        }
        if w < 1000.0 {
            shell.press("ctrl-k");
            shell.click("Back to the party");
            assert!(
                !shell.has_text(
                    |s| s.contains("Connected · Combat sync on") || s.contains("Last read")
                )
            );
            focus_ribbon(&mut shell);
            shell.press("home enter");
            let overview = shell.bounds("Stat block");
            assert!(
                shell.has_target("Back to the party")
                    && overview.is_some_and(|tab| tab.left() < px(400.0)),
                "the chosen sheet takes the list's place: {overview:?}"
            );
            shell.capture(&format!("signed-in__10-lookup-sheet__{size}"));
        }
    }
    let [minimum, narrow, compact, desktop, tall, full] = bars.as_slice() else {
        unreachable!()
    };
    assert!(
        minimum == narrow
            && minimum <= compact
            && compact <= desktop
            && minimum < desktop
            && desktop == tall
            && desktop <= full,
        "a wider bar keeps more of a name and its stats: {bars:?}"
    );
    // At minimum width the five tabs stay together above the details pane.
    let mut shell = signed_in("signed-in", gpui::size(gpui::px(960.0), gpui::px(640.0)));
    let first = shell.expect_unclipped("Stat block");
    for tab in ["Equipment", "Features", "Background", "Sync"] {
        let button = shell.expect_unclipped(tab);
        assert!(
            (button.center().y - first.center().y).abs() < px(1.) && button.left() >= first.right()
        );
    }
    shell.click("Background");
    assert_eq!(shell.read(|root| root.pages.party.page), 5);
    let chosen = shell.expect_unclipped("Background");
    let accent = gpui::Rgba::from(crate::gui::theme::colors().accent);
    let picture = shell.screenshot();
    let y = (f32::from(chosen.bottom()) - 1.0) as u32;
    let x = f32::from(chosen.center().x) as u32;
    let pixel = picture.get_pixel(x, y).0;
    let near = |a: u8, b: f32| (f32::from(a) - b * 255.0).abs() <= 24.0;
    assert!(
        near(pixel[0], accent.r) && near(pixel[1], accent.g) && near(pixel[2], accent.b),
        "the chosen page's underline is under its tab: {pixel:?} at {x},{y}"
    );
    // Lookup can leave the narrowest two-column layout. The remaining tabs
    // stay reachable from the same line as the stat block.
    {
        let mut shell = signed_in("signed-in-overflow", gpui::size(px(1366.), px(800.)));
        shell.update(|root, window, cx| {
            let width = root.page_width(window, cx) - px(720.);
            crate::gui::kit::edge::set_column_width("lookup", Some(f32::from(width)), cx);
        });
        shell.press("ctrl-k");
        let more = shell.expect_unclipped("More sheet pages");
        let first = shell.expect_unclipped("Stat block");
        assert!(
            (more.center().y - first.center().y).abs() < px(1.0)
                && more.right() <= shell.expect_unclipped("party-sheet-body").right(),
            "one line of tabs, in the window: {first:?} {more:?}"
        );
        shell.expect_no_target("Background", "the last page is in the menu");
        // A page from the menu: the menu names it, and its accent underline shows it is chosen.
        let before = more;
        shell.click("More sheet pages");
        shell.expect_unclipped("Background");
        shell.expect_unclipped("Sync");
        shell.capture("signed-in__09-tab-menu__1366x800");
        shell.click("Background");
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
        shell.click_through(&["Stat block", "More sheet pages"]);
        assert!(
            checked().is_empty() && shell.has_target("Background"),
            "back on Stat block, no item in the menu is checked"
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
    }
    // A linked party that was read and has no member yet: connected, the page offers no
    // Connect. The empty state offers Add and Refresh once each.
    shell.update_and_notify(|root| root.app.party.reader.members.clear());
    assert!(
        shell.read_app(|app| app.party.reader.members.is_empty()),
        "the party stays empty until a read"
    );
    assert!(shell.shows_text("No characters yet"));
    assert_eq!(crate::gui::kit::probe::find_all("New character…").len(), 1);
    assert_eq!(crate::gui::kit::probe::find_all("Refresh party").len(), 1);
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
    shell.replace_in("Fighter (d10)", "12");
    shell.press("enter tab");
    assert!(shell.shows_text("Enter 0 to 4."));
    shell.click("Take short rest");
    assert!(shell.shows_text("Enter 0 to 4."));
    assert!(
        shell.read_app(|app| {
            let sync = app.party.combat().unwrap();
            sync.rejected_dice(6) == Some("12")
                && matches!(sync.rest(), splat_party::combat_sync::view::Rest::Short {
                ref dice, blocker: Some(_), ..
            } if dice[0].1.value == 0)
        }),
        "neither 1 nor 12 can be sent"
    );
    shell.replace_in("Fighter (d10)", "3");
    assert!(matches!(
        shell.read_app(|app| app.party.combat().unwrap().rest()),
        splat_party::combat_sync::view::Rest::Short { ref dice, blocker: None, .. } if dice[0].1.value == 3
    ));
    shell.click("Cancel");
    assert!(matches!(
        shell.read_app(|app| app.party.combat().unwrap().rest()),
        splat_party::combat_sync::view::Rest::Choose { blocker: None, .. }
    ));
    assert_eq!(values(&mut shell, "hp", "removedHitPoints"), 4);
    // A prefix, a malformed number and a number beyond the limit cannot
    // queue an edit, even after a step, Enter and leaving the field.
    for (words, warning) in [("99", "Enter 0 to 62."), ("5x", "Enter a whole number.")] {
        shell.replace_in("Current HP", words);
        assert!(shell.shows_text(warning));
        shell.press("up enter tab");
        assert!(shell.shows_text(warning));
        assert_eq!(values(&mut shell, "hp", "removedHitPoints"), 4);
        assert!(!shell.read_app(|app| app.party.combat().unwrap().dirty()));
    }
    shell.replace_in("Current HP", "62");
    shell.press("tab");
    assert!(shell.shows_text("Sending changes…"));
    shell.screen_reader();
    assert_eq!(
        shell.accessible("Button", "Increase Current HP")["description"],
        "Maximum 62"
    );
    assert!(shell.shows_text("Maximum 62"));
    shell.press("enter");
    assert_eq!(values(&mut shell, "hp", "removedHitPoints"), 0);
    shell.replace_in("Current HP", "58");
    shell.press("enter");
    assert!(!shell.shows_text("Enter 0 to 62."));
    shell.click("Decrease Current HP");
    assert_eq!(values(&mut shell, "hp", "removedHitPoints"), 5);
    assert!(shell.read_app(|app| app.party.combat().unwrap().dirty()));
    shell.expect_no_target(
        "Unsent sheet changes",
        "an ordinary write keeps the editor still",
    );
    shell.click("Increase Temporary HP");
    assert_eq!(values(&mut shell, "hp", "temporaryHitPoints"), 6);
    // Up and Down in a stepper's well step it, as + and − do.
    // Two rapid Up presses add two to the typed number.
    shell.replace_in("Temporary HP", "10");
    shell.in_window(|window, cx| {
        for _ in 0..2 {
            window.dispatch_keystroke(gpui::Keystroke::parse("up").unwrap(), cx);
        }
    });
    assert_eq!(values(&mut shell, "hp", "temporaryHitPoints"), 12);
    shell.replace_in("Temporary HP", "6");
    shell.press("enter");
    assert_eq!(values(&mut shell, "hp", "temporaryHitPoints"), 6);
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
    shell.click("Inspiration");
    assert_eq!(values(&mut shell, "inspiration", "inspiration"), false);
    shell.click_through(&["Sheet conditions", "Poisoned"]);
    assert!(shell.read_app(|app| {
        app.party.combat().unwrap().values()["conditions"]
            .get("11")
            .is_some()
    }));
    shell.click_through(&["Equipment", "Sheet coins"]);
    let coins = shell.expect_unclipped("Coins");
    assert_eq!(
        crate::gui::kit::probe::focused().map(|(r, _)| r),
        Some(coins),
        "Equipment focuses the personal Coins controls"
    );
    shell.click("Decrease Gold");
    assert_eq!(values(&mut shell, "currency", "gp"), 144);
    let [first, second] = shell.read_app(|app| {
        [0, 1].map(|at| format!("id:party-member-{}", app.party.reader.members[at].id))
    });
    shell.click(&second);
    read_sheet(&mut shell);
    shell.expect_unclipped("Decrease Gold");
    shell.expect_unclipped("Poisoned");
    assert_eq!(values(&mut shell, "currency", "gp"), 145);
    shell.click(&first);
    shell.expect_unclipped("Decrease Gold");
    assert_eq!(values(&mut shell, "currency", "gp"), 144);
    shell.click_through(&[
        "Equipment",
        "Sheet items",
        "Increase Wand of Web charges spent",
    ]);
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
    shell.click_through(&["Combat sync", "Stop sync", "Refresh party", "Read now"]);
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
    shell.expect_unclipped("Read now");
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
    assert!(
        shell.has_target("Keep drafts and close"),
        "keep the note and unsent sheet together"
    );
    assert!(
        shell.click_to_close("Keep drafts and close"),
        "close with both backups"
    );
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
        !shell.click_to_close("Keep drafts and close"),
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
        assert!(
            hold(&mut shell, &a)
                .unwrap()
                .contains("Turn on Combat sync")
        );
        assert!(
            hold(&mut shell, &b)
                .unwrap()
                .contains("Turn on Combat sync")
        );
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
        shell.expect_unclipped(Query::under("party-review", "Unsent sheet changes"));
        shell.press("ctrl-q");
        assert!(shell.has_text(|text| text.contains(&first) && text.contains("HP 57/62")));
        assert!(shell.has_text(|text| text.contains(&second) && text.contains("Temp HP 6")));
        shell.capture(&format!("party-sheet-review__01-close__{w}x1080"));
        shell.press("enter");
        assert!(shell.shows_text("HP 57/62 · Temp HP 5"));
        assert!(shell.shows_text("HP 58/62 · Temp HP 6"));
        shell.expect_unclipped("Turn on Combat sync");
        let advice = "Turn on Combat sync for the party to compare the values.";
        assert_eq!(
            shell
                .visible_words()
                .filter(|words| *words == advice)
                .count(),
            1
        );
        shell.expect_unclipped(&format!("Open Sync for {second}"));
        assert!(!shell.has_text(|text| text.starts_with("D&D Beyond campaign ")));
        shell.capture(&format!("party-sheet-review__02-both__{w}x1080"));
        shell.click(&format!("Open Sync for {second}"));
        shell.expect_unclipped("Read now");
        assert!(!shell.read_app(|app| app.party.combat().unwrap().enabled));
        shell.update_app(|app| app.settings.simulate(Account::NotConnected));
        shell.click(Query::under("party-review", "Unsent sheet changes"));
        assert!(shell.shows_text("HP 57/62 · Temp HP 5"));
        shell.click(&format!("Discard changes to {first}"));
        shell.expect_unclipped("Keep the changes");
        shell.expect_unclipped("Discard changes");
        shell.capture(&format!("party-sheet-review__03-offline__{w}x1080"));
        shell.click("Keep the changes");
        shell.expect_unclipped("Connect D&D Beyond");
        shell.click("Connect D&D Beyond");
        assert_eq!(shell.page(), Page::Settings);
        // Recover over the same local files with no session. A still needs a
        // choice after permission changes. Its reply cannot end B's edit.
        let mut shell = shell.restart(&name, crate::gui::harness::Exit::Crash);
        shell.click("Party");
        assert_eq!(shell.read_app(|app| app.party.pending_sheets().count()), 2);
        shell.click(Query::under("party-review", "Unsent sheet changes"));
        shell.expect_unclipped("Back to the party");
        shell.click("Session");
        shell.expect_unclipped("Unsent sheet changes");
        // Closing stops the recording. It keeps the recovered edits for both sheets.
        crate::gui::pages::sessions::tests::new_session(&mut shell, "Keep the recording");
        shell.update_app(|app| app.processing.simulate_input("table.mic"));
        shell.click_through(&["Record this session", "Start recording"]);
        assert!(!shell.close_window());
        shell.expect_unclipped("Stop and close");
        shell.expect_no_target("Close and lose changes", "both sheet drafts are local");
        assert!(shell.has_text(|text| text.contains("keeps unsent sheet changes")));
        shell.press("escape");
        shell.click("Stop recording");
        shell.click("Unsent sheet changes");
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
        assert!(shell.shows_text("HP 57/62 · Temp HP 5"));
        assert!(shell.shows_text("HP 58/62 · Temp HP 6"));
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
        assert!(shell.shows_text("Connected · Conflict · Last read 3 h ago"));
        assert!(shell.shows_text("Conflict · HP from the last full sheet"));
        let roster = crate::gui::kit::probe::unique_name(|name| {
            name.starts_with(&first) && name.contains("HP from the last full sheet")
        })
        .expect("the roster names its HP source during a conflict");
        assert!(roster.contains("HP 58/62 · Temp HP 5"));
        assert!(shell.shows_text("57/62 HP, 5 temporary HP"));
        assert!(shell.shows_text("60/62 HP, 1 temporary HP"));
        shell.capture(&format!("party-sheet-review__04-permission__{w}x1080"));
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
        assert_eq!(
            shell.read_app(|app| app.party.reader.selected.clone()),
            Some(a.clone())
        );
        shell.click(Query::under("party-review", "Unsent sheet changes"));
        assert!(shell.shows_text("HP 58/62 · Temp HP 6"));
        assert!(!shell.has_target(&format!("Open Sync for {second}")));
        let refresh = shell.expect_unclipped("Refresh party");
        let advice = shell
            .text_bounds(|s| s.starts_with("This sheet is unavailable."))
            .unwrap();
        assert!(
            refresh.bottom() <= advice.top(),
            "Refresh applies to the whole party, above unavailable sheets"
        );
        assert!(!shell.has_text(|text| text.starts_with("D&D Beyond campaign ")));
        shell.click("Refresh party");
        assert!(shell.shows_text("HP 58/62 · Temp HP 6"));
        shell.capture(&format!("party-sheet-review__05-removed__{w}x1080"));
        shell.click_through(&[&format!("Discard changes to {second}"), "Discard changes"]);
        assert!(!shell.read_app(|app| app.party.unconfirmed()));
        let result = format!("Discarded unsent sheet changes for “{second}”.");
        assert!(shell.shows_text(&result));
        shell.click(crate::design::outcome::DISMISS_NAME);
        assert!(!shell.shows_text(&result));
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
        shell.click("Unsent sheet changes");
        assert!(shell.shows_text("HP 57/62 · Temp HP 5"));
        assert!(shell.shows_text("Link the original D&D Beyond campaign to compare these values."));
        shell.expect_unclipped("Open Link and folder");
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
        shell.click("Unsent sheet changes");
        assert!(shell.shows_text("HP 57/62 · Temp HP 5"));
        assert!(!shell.shows_text("HP 58/62 · Temp HP 6"));
        shell.click_through(&["id:active-campaign", QUIET_CAMPAIGN]);
        shell.click("Unsent sheet changes");
        assert!(shell.shows_text("HP 58/62 · Temp HP 6"));
        assert!(!shell.shows_text("HP 57/62 · Temp HP 5"));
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
    let score = shell.expect_unclipped("party-score-strength");
    assert!(
        shell
            .texts()
            .iter()
            .any(|(words, at)| words == "18" && score.contains(&at.center())),
        "Strength score inside its check"
    );
    assert!(
        shell
            .expect_bounds(&number, "the Strength check")
            .contains(&score.center()),
        "the score rolls too"
    );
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
    assert!(
        shell.shows_text("Survival"),
        "the last skill fits in a desk window"
    );
    shell.click("World");
    shell.expect_no_target("id:rail-preview", "leaving the page ends the preview");
    // On a short screen the keyboard must reveal the last skill, including its focus ring.
    let mut shell = Shell::sized("party-rolls", Seed::Campaign, 960.0, 640.0);
    shell.click("Party");
    shell.wait_until("the first sheet", sheet_ready);
    let (bounds, view) = probe::find_in_view(&skill).expect("the last skill");
    assert!(
        bounds.bottom() > view.bottom(),
        "the short screen needs a scroll"
    );
    let before_key = bounds.top();
    shell.click("Skill marks");
    shell.expect_unclipped("Skill marks");
    assert!(shell.shows_text("Expertise"));
    let (bounds, view) = probe::find_in_view(&skill).expect("the last skill");
    assert!(
        bounds.top() > before_key && bounds.top() >= view.bottom(),
        "the expanded key pushes Survival below the pane"
    );
    let (bounds, view) = (0..60)
        .find_map(|_| {
            shell.press("tab");
            probe::focused().filter(|(focus, _)| Some(*focus) == probe::find(&skill))
        })
        .expect("Tab reaches Survival");
    // The ring now lies inside the target. The whole target must fit in the pane.
    assert_eq!(bounds.intersect(&view), bounds, "Tab shows the whole roll");
    let picture = shell.capture_pixels("party-rolls__01-focused-skill__960x640");
    shell.expect_ring_color(&picture, &skill, crate::gui::theme::colors().focus);
    shell.press("enter");
    let link = RollLink::d20(D20::Skill, bonus, "Survival");
    let result = shell
        .read(|root| crate::rolls::plain::preview_words(&root.ctx, &selected_sheet(root), &[&link]))
        .expect("Enter previews Survival");
    assert!(!result.is_empty());
    shell.expect_unclipped("id:rail-preview");
    shell.expect_no_target("Roll result", "a roll cannot cover the preceding skill");
    shell.expect_unclipped("Sheet roll");
    assert_eq!(
        shell.expect_unclipped(&skill),
        bounds,
        "the result keeps the whole roll target in place"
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
            .state()
            .participants
            .iter()
            .position(|p| p.name == "Brannoch Vale")
            .expect("Brannoch Vale");
        run.run_command(crate::encounter_run::Command::TempHp(at, 0));
    });
    assert_eq!(
        shell.read_run(|run| {
            run.state()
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
    shell.click("Filter stat block");
    shell.type_in("Filter this page", "light");
    shell.click("Session");
    shell.click_starting("Oren Thistlewick · HP ");
    assert!(shell.read(|root| root.pages.party.search.is_empty()));
    shell.expect_no_target("Filter this page", "switching members closes the filter");
    assert!(
        shell.shows_text("Bless"),
        "Oren’s spells ignore Iselle’s filter"
    );
    shell.click_starting("Iselle Marrowind · ");
    assert!(
        shell.shows_text("Fire Bolt"),
        "a member change cleared the filter"
    );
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
    shell.click("New character…");
    shell.type_in("Name", "Mira");
    shell.click("Session");
    shell.click_starting("Oren Thistlewick · HP ");
    assert_eq!(
        shell.read_app(|app| app.party.by_hand.form.as_ref().unwrap().form.name.clone()),
        "Mira"
    );
    assert!(shell.shows_text(splat_party::members::SAVE_OR_DISCARD));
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
            .unwrap_or_else(|| {
                panic!(
                    "Guest missing from arrivals: {:?}, offered: {:?}",
                    run.error,
                    run.members_to_join()
                        .iter()
                        .map(|m| &m.member.entry.name)
                        .collect::<Vec<_>>()
                )
            });
        run.run_command(crate::encounter_run::Command::Condition(at, "Prone".into()));
        run.run_command(crate::encounter_run::Command::Health(
            at,
            Some(17),
            Some(24),
        ));
    });
    shell.update_app(|app| {
        let first = app.party.reader.members[0].id.clone();
        let mut sheet = app.party.sheet(&first).unwrap().clone();
        sheet.source.fetched_at = crate::hermetic::now() - 3600;
        app.party.take_read(sheet);
        let reader = &mut app.party.reader;
        reader.errors.insert(
            reader.members[1].id.clone(),
            "Read failed for Iselle".into(),
        );
    });
    let fresh = shell.target_starting("Brannoch Vale · HP ");
    let failed = shell.target_starting("Iselle Marrowind · HP ");
    assert!(
        fresh.ends_with("Sheet last read 1 h ago")
            && failed.ends_with("Read failed · Sheet last read 3 h ago"),
        "{fresh} / {failed}"
    );
    shell.click_starting("Iselle Marrowind · HP ");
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
    shell.update_app(|app| {
        let members = &mut app.party.reader.members;
        members[1].name = "Brannoch Cliff".into();
        let party = app.party.glances(&Default::default());
        let first = &party[0];
        let other = &party[1];
        let guest = party.last().unwrap();
        assert_eq!(
            (&*first.first_name, &*other.short_name, &*guest.short_name),
            ("Brannoch V.", "Brannoch C.", "Bre.")
        );
        app.party.reader.members[0].name = "Brenna Vale".into();
        let party = app.party.glances(&Default::default());
        let linked = &party[0];
        let guest = party.last().unwrap();
        assert_eq!(
            (
                &*linked.first_name,
                &*linked.short_name,
                &*guest.first_name,
                &*guest.short_name
            ),
            ("Brenna V.", "Brenna V.", "Brenna", "Brenna")
        );
    });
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
        shell.read_root_window(|root, window, _| {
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
    // Focus shows the players it hides, as hover does, above the count.
    let list = shell.expect_bounds("party-bar-more-list", "focus shows the hidden players");
    assert!(
        list.bottom() <= count.top(),
        "the list is above `{more}`: {list:?} {count:?}"
    );
    shell.capture("party-bar-crowded__02-more-focused__700x640");
    shell.press("shift-tab");
    let player =
        crate::gui::kit::probe::unique_name(|name| name.starts_with("Oren Thistlewick · HP "))
            .expect("the last player before the count");
    assert_eq!(
        player.to_lowercase().matches("from the open fight").count(),
        1,
        "say the source once: {player}"
    );
    let picture = shell.capture_pixels("party-bar-crowded__03-player-focused__700x640");
    shell.expect_focus_ring(&picture, &player);
    shell.press("space");
    assert_eq!(shell.page(), Page::Party);
    assert!(shell.shows_text("Oren Thistlewick"));
    shell.click("Session");
    shell.click(&more);
    let last = shell.read_app(|app| app.party.reader.members.last().unwrap().clone());
    shell.expect_unclipped(&last.name);
    shell.capture("party-bar-crowded__04-hidden-menu__700x640");
    shell.press("escape");
    shell
        .update(|root, window, cx| window.focus(root.pages.party.more_focus.as_ref().unwrap(), cx));
    shell.press("space end enter");
    assert_eq!(shell.page(), Page::Party);
    assert_eq!(
        shell.read_app(|app| app.party.reader.selected.clone()),
        Some(last.id)
    );
}

fn shared_inventory(shell: &mut Shell) {
    inventory_with_loose_scrolls(shell, 0);
}

fn inventory_with_loose_scrolls(shell: &mut Shell, loose_scrolls: usize) {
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
        app.party
            .reader
            .inventory
            .simulate_containers(&names, loose_scrolls);
    });
    shell.click("id:party-shared");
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
                    let before = shell.expect_unclipped("Filter party inventory");
                    shell.click("Add item");
                    let after = shell.expect_unclipped("Search D&D Beyond items");
                    assert_eq!(before.origin, after.origin, "search stays in place");
                }
            },
            |shell| {
                let first = if adding {
                    let back = shell.expect_unclipped("Back to inventory");
                    let ribbon = shell.expect_unclipped("Party members");
                    assert!(
                        back.top() >= ribbon.bottom(),
                        "Back to inventory must clear the ribbon"
                    );
                    let search = shell.expect_unclipped("Search D&D Beyond items");
                    assert!(
                        back.right() <= search.left(),
                        "Back precedes catalogue search"
                    );
                    "id:inventory-row-definition-2-1"
                } else {
                    assert!(shell.shows_text("88 stacks · 4 containers"));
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
                    assert_eq!(
                        item.left() - heading.left(),
                        crate::gui::theme::S,
                        "the item name must sit one step inside its container"
                    );
                    shell.expect_unclipped("id:inventory-row-203");
                    let detail = shell.text_bounds(|s| s == "4 of 6 charges left").unwrap();
                    let count = shell
                        .unique_text(|s, b| s == "3" && first.contains(&b.center()))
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
                    let short = shell.size().height == px(640.);
                    if short {
                        shell.scroll(
                            bag.center(),
                            gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-88.))),
                            Default::default(),
                        );
                    }
                    let two = shell.expect_unclipped("id:inventory-row-18");
                    let three = shell.expect_unclipped("id:inventory-row-19");
                    assert!(
                        two.bottom() <= three.top(),
                        "numbered scrolls in reading order"
                    );
                    if short {
                        shell.scroll(
                            bag.center(),
                            gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(160.))),
                            Default::default(),
                        );
                        assert_eq!(shell.expect_unclipped("id:inventory-row-12"), first);
                    }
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
                    shell.pointer_batch(vec![pointer::hover(first.center())]);
                    shell.replace_in("Lantern count in Backpack #201", "17x");
                    let row = shell.expect_unclipped("id:inventory-row-12");
                    let input = shell.expect_unclipped("Lantern count in Backpack #201");
                    let well = shell
                        .read_window(|window, _| crate::gui::kit::stepper::well_for(window, 3));
                    assert!(
                        input.size.width + crate::gui::theme::HAIRLINE_WIDTH * 2. >= well,
                        "leave room for all three characters of 17x and the caret"
                    );
                    let warning = shell
                        .text_bounds(|words| words == "Enter a whole number.")
                        .expect("explain the invalid count");
                    assert!(
                        row.top() <= warning.top() && warning.bottom() <= row.bottom(),
                        "the warning stays inside its row: {row:?}, {warning:?}"
                    );
                    shell.expect_unclipped("Set count");
                    let size = shell.size();
                    shell.capture(&format!(
                        "party-inventory-invalid__layout__{}x{}",
                        f32::from(size.width),
                        f32::from(size.height)
                    ));
                    shell.replace_in("Lantern count in Backpack #201", "0");
                    let cancel = shell.expect_unclipped("Cancel");
                    let remove = shell.expect_unclipped("Remove all 3");
                    // Button targets are inside the frame. Remove has a hairline and Cancel has none.
                    assert_eq!(
                        cancel.right() + crate::gui::theme::L,
                        remove.left() - crate::gui::theme::HAIRLINE_WIDTH
                    );
                    assert!(shell.shows_text(super::inventory::WARNING));
                    let size = shell.size();
                    shell.capture(&format!(
                        "party-inventory-zero__layout__{}x{}",
                        f32::from(size.width),
                        f32::from(size.height)
                    ));
                    shell.click("Cancel");
                    "id:inventory-row-10"
                };
                let first = shell.expect_unclipped(first);
                let sheet = shell.expect_unclipped("party-sheet-body");
                if shell.size().width >= px(1920.) {
                    assert!(sheet.right() <= first.left(), "inventory on the right");
                } else {
                    assert!(first.right() <= sheet.left(), "inventory in place of stats");
                }
                shell.expect_unclipped("Stat block");
                let count = shell.whole_rows("inventory-row-");
                if !adding {
                    if shell.size().width >= px(1920.) {
                        let gear = shell.expect_unclipped("Heavy Crossbow");
                        assert!(
                            first.left() - gear.right() < crate::gui::theme::READER_MEASURE,
                            "the fighter’s gear stays beside stock"
                        );
                    }
                    shell.type_in("Filter party inventory", "lantern");
                    let lantern = shell.expect_unclipped("id:inventory-row-12");
                    shell.pointer_batch(vec![pointer::hover(lantern.center())]);
                    shell.click("Increase Lantern count in Backpack #201");
                    let set = shell.expect_unclipped("Set to 4");
                    assert!(
                        set.top() - lantern.bottom() <= crate::gui::theme::L * 5.,
                        "the decision follows the short list"
                    );
                    let summary = shell
                        .text_bounds(|s| s == "Lantern in Backpack #201 · 3 → 4")
                        .unwrap();
                    assert!(
                        set.left() - summary.right() < crate::gui::theme::READER_MEASURE / 2.,
                        "the count action stays by its summary"
                    );
                    shell.capture_layout("party-stock-filtered");
                    shell.press("alt-left");
                    assert!(
                        shell.read_app(|app| app.party.reader.inventory.adjustment().is_some())
                    );
                    shell.press("alt-right");
                    shell.expect_unclipped("Set to 4");
                    shell.click_starting("Iselle Marrowind · ");
                    shell.expect_unclipped("party-sheet-body");
                    if shell.size().width >= px(1920.) {
                        let spells = shell.expect_unclipped("Mage Hand");
                        let stock = shell.expect_unclipped("id:inventory-row-12");
                        assert!(
                            stock.left() - spells.right() < crate::gui::theme::READER_MEASURE,
                            "the caster’s spells stay beside stock"
                        );
                    }
                    shell.capture_layout("party-stock-caster");
                    shell.expect_unclipped("Set to 4");
                    shell.press("alt-left");
                    shell.expect_unclipped("Set to 4");
                    assert!(shell.read_app(|app| app.inventory_selected()));
                    shell.press("alt-right");
                    shell.expect_unclipped("party-sheet-body");
                    assert!(!shell.read_app(|app| app.inventory_selected()));
                    shell.expect_unclipped("Set to 4");
                    assert_eq!(
                        shell.read_app(|app| app.party.reader.inventory.query().to_owned()),
                        "lantern"
                    );
                    assert_eq!(
                        shell.expect_unclipped("id:inventory-row-12").origin,
                        lantern.origin
                    );
                    shell.update_app(|app| {
                        app.party.reader.inventory.result =
                            Some(Ok("Added 1 × Hempen rope.".into()))
                    });
                    check_dismiss(shell, "Added 1 × Hempen rope.", "Dismiss inventory result");
                    shell.capture_layout("party-stock-result");
                }
                (count, first.size.width)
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
            .unique_text(|s, b| s == "3" && row.contains(&b.center()))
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

    // With no active row, Left starts at the first bag below two columns of loose items.
    let mut shell = Shell::sized("party-columns-fold", Seed::Campaign, 1920., 1080.);
    inventory_with_loose_scrolls(&mut shell, 12);
    shell.update(|root, window, cx| {
        let party = &root.pages.party;
        let bag = party.stacks.row_of("201").unwrap();
        party
            .stock_list
            .as_ref()
            .unwrap()
            .scroll_to(gpui::ListOffset {
                item_ix: party.inventory.line_for(bag),
                offset_in_item: px(0.),
            });
        party.inventory.focus(window, cx);
        cx.notify();
    });
    shell.press("left");
    shell.expect_unclipped("Expand Backpack #201");

    // Opening Lookup narrows the available space from two item columns to one.
    let mut shell = Shell::sized("party-resize", Seed::Campaign, 1920., 1080.);
    shared_inventory(&mut shell);
    let right = shell.expect_unclipped("id:inventory-row-57");
    shell.pointer_batch(vec![pointer::hover(right.center())]);
    shell.click("Increase Spell scroll 41 count in Scroll case");
    shell.click("Cancel");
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
                    review.change.location().map(|bag| bag.id),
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
    let bag = shell.expect_unclipped("Expand Backpack #201");
    shell.expect_no_target("id:inventory-row-12", "Left folds the lantern’s backpack");
    // Hovering the lantern would reveal its count even if Right left focus on the bag.
    shell.pointer_batch(vec![pointer::hover(bag.center())]);
    shell.press("right right");
    shell.expect_unclipped("Collapse Backpack #201");
    shell.expect_unclipped("Lantern count in Backpack #201");
    // A bag above the keyboard row changes its index. Stay at the bag.
    shell.click("id:inventory-row-17");
    shell.press("end");
    let end = shell.expect_unclipped("id:inventory-row-96").center();
    let scroll_back = |shell: &mut Shell| {
        for _ in 0..10 {
            shell.scroll(
                end,
                gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(420.))),
                gpui::Modifiers::default(),
            );
        }
    };
    scroll_back(&mut shell);
    let bag = shell.expect_unclipped("Collapse Backpack #201").center();
    shell.expect_no_target("id:inventory-row-96", "scrolled away from the last stack");
    for toggle in ["Expand Backpack #201", "Collapse Backpack #201"] {
        shell.click_at(bag);
        assert_eq!(shell.expect_unclipped(toggle).center(), bag);
    }
    // The active stack is offscreen. The list must still receive the next key.
    shell.update(|root, window, cx| root.pages.party.inventory.focus(window, cx));
    shell.press("up");
    shell.expect_unclipped("id:inventory-row-95");
    scroll_back(&mut shell);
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
    shell.replace_in("Quantity", "12");
    shell.press("tab");
    assert!(shell.shows_text("Enter 1 to 10."));
    shell.click("id:inventory-send");
    assert!(shell.read_app(|app| app.party.reader.inventory.rejected_count() == Some("12")));
    shell.replace_in("Quantity", "1");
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
    shell.expect_no_target("Remove 1 of 5", "Enter selects the item");
    shell.expect_unclipped("Increase Hempen rope count in Loose items");
    shell.click("id:inventory-row-11");
    shell.expect_no_target("Remove 1 of 5", "a row click also selects");
    shell.press("delete");
    shell.expect_unclipped("Remove 1 of 5");
    assert!(shell.shows_text(super::inventory::WARNING));
    shell.expect_unclipped("Keep the item");
    shell.capture("party-inventory__remove__1200x800");
    shell.press("enter");
    shell.expect_no_target("Remove 1 of 5", "Enter starts on Keep the item");
    shell.right_click("id:inventory-row-11");
    shell.click("Remove…");
    shell.replace_in("Quantity", "23");
    shell.press("enter tab");
    shell.expect_no_target("Remove 2 of 5", "the prefix cannot be removed");
    shell.click("id:inventory-send");
    assert!(shell.shows_text("Enter 1 to 5."));
    assert!(shell.read_app(|app| app.party.reader.inventory.rejected_count() == Some("23")));
    shell.replace_in("Quantity", "1");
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
    shell.click("id:inventory-row-11");
    shell.press("delete");
    shell.click_through(&["All copies", "Remove 4 of 4"]);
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
            review.change.location().map(|bag| bag.id)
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
    shell.type_in("Search D&D Beyond items", "backpack");
    shell.click_starting("Iselle Marrowind · ");
    shell.expect_unclipped("party-sheet-body");
    shell.click("id:party-shared");
    assert!(shell.shows_text("Adding to Backpack #201"));
    assert_eq!(
        shell.read_app(|app| app.party.reader.inventory.query().to_owned()),
        "backpack"
    );
    shell.click("Search D&D Beyond items");
    assert!(shell.shows_text("Loose items only"));
    shell.press("down enter");
    shell.click("Switch to Loose items");
    shell.read_app(|app| {
        let Some(review) = app.party.reader.inventory.question() else {
            panic!("changing the destination keeps the question open")
        };
        assert!(review.change.location().is_none());
    });
    shell.press("escape");
    shell.click("Search D&D Beyond items");
    shell.press("ctrl-a backspace");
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
    shell.press("delete");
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
    assert!(shell.shows_text("This item is in use"));
    shell.expect_no_target(
        "Increase Tinderbox count in Backpack #202",
        "the item is in use",
    );
    hover(&mut shell, "id:inventory-row-12");
    shell.expect_unclipped("Increase Lantern count in Backpack #201");
    shell.capture("party-inventory__hover__960x640");
    shell.click("Increase Lantern count in Backpack #201");
    assert!(
        shell.shows_text(super::inventory::WARNING),
        "name the remote write before setting a positive total"
    );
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
    shell.click("Collapse Backpack #202");
    shell.expect_unclipped("Set to 4");
    shell.click("Collapse Backpack #201");
    shell.expect_no_target("id:inventory-row-12", "closed bag hides the item");
    shell.expect_unclipped("Set to 4");
    assert!(shell.shows_text("Lantern in Backpack #201 · 3 → 4"));
    shell.type_in("Filter party inventory", "scroll");
    shell.click("id:inventory-row-17");
    shell.press("end");
    let last = shell.expect_unclipped("id:inventory-row-96");
    shell.click("Session");
    shell.press("alt-left");
    assert_eq!(shell.page(), Page::Party);
    assert_eq!(shell.expect_unclipped("id:inventory-row-96"), last);
    assert_eq!(
        shell.read_app(|app| app.party.reader.inventory.query().to_owned()),
        "scroll"
    );
    shell.expect_unclipped("Set to 4");
    assert!(shell.read_app(|app| !app.party.reader.inventory.writing()));
    shell.click("Filter party inventory");
    shell.press("ctrl-a backspace");
    shell.click("Expand Backpack #201");
    shell.click("Expand Backpack #202");
    shell.click("Set to 4");
    shell.settle();
    assert!(shell.shows_text("Set Lantern in Backpack #201 to 4."));
    hover(&mut shell, "id:inventory-row-12");
    shell.click("Decrease Lantern count in Backpack #201");
    shell.click("Set to 3");
    shell.settle();
    assert!(shell.shows_text("Set Lantern in Backpack #201 to 3."));
    hover(&mut shell, "id:inventory-row-12");
    shell.replace_in("Lantern count in Backpack #201", "17x");
    shell.press("tab");
    shell.expect_no_target("Set to 17", "a partial count cannot go");
    shell.click("Set count");
    assert!(shell.read_app(|app| app.party.reader.inventory.rejected_count() == Some("17x")));
    shell.replace_in("Lantern count in Backpack #201", "17");
    shell.click("Set to 17");
    shell.settle();
    assert!(shell.shows_text("Set Lantern in Backpack #201 to 17."));
    hover(&mut shell, "id:inventory-row-12");
    shell.replace_in("Lantern count in Backpack #201", "0");
    shell.expect_unclipped("Remove all 17");
    assert!(shell.shows_text(super::inventory::WARNING));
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
    shell.press("delete");
    assert!(shell.shows_text("Backpack #201 · Quantity 1"));
    shell.click("Remove item");
    shell.settle();
    assert!(shell.shows_text("Removed 1 × Hempen rope from Backpack #201."));
    shell.click("Filter party inventory");
    shell.press("ctrl-a backspace");
    shell.click("id:inventory-row-203");
    shell.expect_no_target("Remove item", "a click on an empty bag selects it");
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
    assert!(shell.shows_text("No items match. Try fewer words."));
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
