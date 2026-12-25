//! The entry views, drawn in place of the page at the Library reader's width.
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use super::{EntryView, Source, title_with_art};
use crate::fixtures::Seed;
use crate::gui::harness::Shell;
use crate::gui::kit::link_card::WAIT;
use crate::gui::kit::markdown::FOCUSED;
use crate::gui::pages::reader::Preview;
use crate::gui::pages::reader::tests::rest_pointer;
use crate::gui::theme::{L, MIN_TARGET, S, colors};
use crate::library::view::{Links, NoLinks};
use gpui::{IntoElement, ParentElement, ScrollHandle, Styled, div, point, px};
use splat::content::Entry;
use splat::content::dice_text::{self, D20, RollLink};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

/// The width of the Library's reader pane at 1200×800.
const READER: f32 = 500.0;

type Opened = Rc<Cell<Option<uuid::Uuid>>>;

/// A built-in entry from the 2024 definitions (`<kind>/<file>.md`).
fn builtin(path: &str) -> Entry {
    let name = path.rsplit('/').next().unwrap();
    let text = splat::content::definitions::source_file(&format!("definitions/{path}.md"));
    Entry::parse(name, text.expect(path)).unwrap()
}

/// Show each entry as the Library's reader does, one under the other. A followed link's entry
/// goes to the second result.
fn show(shell: &mut Shell, width: f32, entries: Vec<Entry>) -> (ScrollHandle, Opened) {
    use gpui::{InteractiveElement, StatefulInteractiveElement};
    let (scroll, opened) = (ScrollHandle::new(), Opened::default());
    let (column, followed) = (scroll.clone(), opened.clone());
    let words = crate::design::memo::Revised::new(()).revision();
    let preview: Preview = Rc::new(move |root, _, cx| {
        let index = root.app.lookup.index();
        let links = index.map_or_else(|| Arc::new(NoLinks) as Arc<dyn Links>, |index| index as _);
        let reader = div().id("entry-column").w(px(width) + S).h_full();
        // The room of a scroll column before the text edge.
        let reader = reader.ml(-S).pl(S);
        let mut reader = reader.overflow_y_scroll().track_scroll(&column);
        for entry in &entries {
            let source = Source {
                path: entry.path.clone(),
                owner: "Built-in".into(),
                folder: Some(crate::lookup::Folder::Builtin),
            };
            let id = ("entry", entry.id.as_u128() as u64);
            let text = (entry.name.as_str(), Some(entry), &*entry.body);
            let opened = followed.clone();
            let view = EntryView::of_words(id, words, text, source, links.clone())
                .on_open(move |link, _, _| opened.set(Some(link.id)))
                .jump_in(&column);
            let title = title_with_art(&entry.name, "Fixture", Some(entry), cx);
            reader = reader.child(title).child(view);
        }
        let (before, after) = crate::gui::kit::scroll::takes_asks(&column, gpui::Axis::Vertical);
        let column = div().size_full().child(before).child(reader).child(after);
        let pane = crate::gui::kit::Pane::form("entry-pane")
            .fixed()
            .child(column);
        let page = div().size_full().bg(colors().page).p(L);
        page.child(pane).into_any_element()
    });
    shell.show_preview(preview);
    (scroll, opened)
}

/// Scroll until the whole target is inside the reader’s visible column.
fn scroll_to(shell: &mut Shell, scroll: &ScrollHandle, name: &str) -> gpui::Bounds<gpui::Pixels> {
    let column = scroll.bounds();
    for _ in 0..60 {
        let bounds = shell.bounds(name);
        let inside = |b: &gpui::Bounds<_>| b.top() >= column.top() && b.bottom() <= column.bottom();
        if let Some(bounds) = bounds.filter(inside) {
            return bounds;
        }
        let offset = scroll.offset();
        scroll.set_offset(point(offset.x, offset.y - px(200.0)));
        shell.settle();
    }
    panic!("{name} never came into view");
}

/// Press Tab until the control has the keyboard. Each control on the way comes into view.
fn tab_to(shell: &mut Shell, scroll: &ScrollHandle, name: &str) {
    shell.update(|root, window, cx| window.focus(&root.focus, cx));
    scroll.set_offset(point(px(0.0), px(0.0)));
    shell.settle();
    let column = scroll.bounds();
    for _ in 0..120 {
        shell.press("tab");
        let ring = crate::gui::kit::probe::unique_name(|name| name.starts_with(FOCUSED));
        if let Some(ring) = ring {
            let place = shell.bounds(&ring).unwrap();
            let shown = place.top() >= column.top() && place.bottom() <= column.bottom();
            assert!(shown, "{ring}: {place:?} in {column:?}");
            if ring.ends_with(name) {
                return;
            }
        }
    }
    panic!("Tab never reached {name}");
}

/// A roll belongs to the entry that was pressed, and the control keeps the keyboard.
#[test]
fn creature_stat_block_and_its_dice() {
    let mut shell = Shell::new("library-browse", Seed::Empty);
    shell.expect_index();
    let dragon = builtin("creatures/adult_black_dragon");
    let aboleth = builtin("creatures/aboleth");
    let (scroll, _) = show(&mut shell, READER, vec![dragon.clone(), aboleth]);
    let rolled = |shell: &mut Shell| {
        let rolled = |app: &crate::Splat| (**app.number_preview().unwrap()).clone();
        let rolled = shell.read_app(rolled);
        let name = format!("{} · {}", rolled.entry, rolled.name);
        let line = shell.expect_unclipped("Roll result");
        let named = |words: &str, at: gpui::Bounds<_>| words == name && line.contains(&at.center());
        assert!(shell.unique_text(named).is_some(), "{name} in {line:?}");
        (name, rolled.totals)
    };
    // A number between words shows that it rolls. In a column each number rolls: no marks.
    let picture = shell.capture_pixels("library-browse__03b-stat-block-rolls__1200x800");
    let numbers = [
        "Initiative +12",
        "Hit Points 195 (17d12 + 85)",
        "Strength +6",
        "Dexterity save +7",
    ];
    let dotted = numbers.map(|name| {
        let target = shell.expect_unclipped(name);
        let number = |words: &str, at: gpui::Bounds<_>| {
            name.ends_with(words) && target.contains(&at.center())
        };
        let (_, mut foot) = shell.unique_text(number).expect(name);
        // Only the place of the dots: in a low line the digits stand just above them.
        let low = foot.size.height < MIN_TARGET;
        let strip = px(if low { 2.0 } else { 4.0 });
        foot.origin.y = foot.bottom() - strip;
        foot.size.height = strip;
        shell.paints(&picture, foot, colors().rule)
    });
    assert_eq!(dotted, [true, true, false, false], "dots of {numbers:?}");
    let action = crate::rolls::plain::actions_of(&dragon.body)[0]
        .1
        .link
        .clone();
    for (name, roll) in [
        ("Initiative +12", "Initiative check"),
        ("Hit Points 195 (17d12 + 85)", "Hit Points, 17d12+85"),
        ("Strength +6", "Strength check"),
        ("Dexterity save +7", "Dexterity save"),
        ("Perception +11", "Perception"),
        ("Rend", "Rend"),
    ] {
        if !name.starts_with("Hit") {
            shell.right_click(name);
            shell.expect_unclipped("Roll with advantage");
            shell.press("escape");
        }
        let bounds = scroll_to(&mut shell, &scroll, name);
        shell.click_at(point(bounds.left() + px(8.0), bounds.center().y));
        let wanted = format!("Adult Black Dragon · {roll}");
        let (said, first) = rolled(&mut shell);
        assert_eq!(said, wanted);
        shell.press("enter");
        let (said, second) = rolled(&mut shell);
        assert_eq!(said, wanted, "Enter rolls {name} again");
        assert_ne!(first, second, "{name}: each press has its own dice");
    }
    shell.capture("reader-roll-answer__01-dragon__1200x800");
    shell.click("Hide roll");
    shell.expect_no_target("Roll result", "the DM hid the answer");
    // The name has its recharge or its uses beside it.
    scroll.set_offset(point(px(0.0), px(0.0)));
    shell.settle();
    for (name, ready) in [("Acid Breath", "Recharge 5–6"), ("Dominate Mind", "2/Day")] {
        let row = scroll_to(&mut shell, &scroll, name);
        let beside =
            |words: &str, at: gpui::Bounds<_>| words == ready && row.contains(&at.center());
        assert!(shell.unique_text(beside).is_some(), "{name}: {ready}");
    }
    tab_to(&mut shell, &scroll, "Rend");
    shell.press("shift-f10");
    shell.expect_unclipped("Roll with disadvantage");
    shell.press("escape");
    // In a run the armed action says what to do now. Its press goes to the run.
    let arm = |shell: &mut Shell, words, act| {
        shell.update_and_notify(|root| {
            let armed = crate::rolls::ArmedView {
                link: action.clone(),
                occurrence: None,
                status: "Click a target. Escape stops.".into(),
                actions: vec![(words, act)],
            };
            let row = crate::rolls::RunRow {
                armed: Some(armed),
                ..Default::default()
            };
            crate::rolls::set_run_row(&root.ctx, Some(row));
        });
    };
    let rolls = crate::rolls::ArmedAction::RollDamage;
    let taken = |shell: &mut Shell| shell.read(|root| crate::rolls::take_armed_action(&root.ctx));
    arm(&mut shell, "Roll damage", rolls);
    let at = scroll_to(&mut shell, &scroll, "Roll damage").center();
    shell.click_at_count(at, 1);
    assert_eq!(taken(&mut shell), Some(rolls));
    arm(&mut shell, "Reroll damage", rolls);
    shell.click_at_count(at, 2);
    assert_eq!(taken(&mut shell), None, "a double click rolls one time");
    arm(&mut shell, "Stop", crate::rolls::ArmedAction::Stop);
    scroll_to(&mut shell, &scroll, "Stop");
    shell.capture("reader-armed-tile__01-armed-action-in-a-run__1200x800");
    shell.click("Stop");
    let stop = Some(crate::rolls::ArmedAction::Stop);
    assert_eq!(taken(&mut shell), stop);
    // Also in the narrow layout that puts the value under its label, a skill is one target.
    for (width, file, skills) in [
        (380., "ancient_red_dragon", ["Perception +16", "Stealth +7"]),
        (220., "adult_black_dragon", ["Perception +11", "Stealth +7"]),
    ] {
        show(
            &mut shell,
            width,
            vec![builtin(&format!("creatures/{file}"))],
        );
        for name in skills {
            let target = shell.expect_bounds(name, "a skill is one roll").size;
            assert!(target.width >= MIN_TARGET && target.height >= MIN_TARGET);
        }
    }
    // A comment is not a rule: the name and the number roll what is printed.
    shell.update_and_notify(|root| crate::rolls::set_run_row(&root.ctx, None));
    let mut dragon = dragon;
    let whole = dragon.body.clone();
    let printed = "Melee Attack Roll: +5, reach 5 ft. Hit: 7 (2d4 + 2) Piercing damage.";
    for hidden in [
        "%%Old Melee Attack Roll: __+7__.%%",
        "%%\n\n## Old\n\nSnap. Melee Attack Roll: +7, reach 5 ft.\n\n%%",
    ] {
        dragon.body = format!("{whole}\n\nSnap. {hidden} {printed}\n").into();
        let (scroll, _) = show(&mut shell, READER, vec![dragon.clone()]);
        // The name rolls the attack and its damage, the number the attack only.
        for (name, count) in [("Snap", 2), ("+5", 1), ("Snap", 2)] {
            scroll_to(&mut shell, &scroll, name);
            shell.click(name);
            let (said, totals) = rolled(&mut shell);
            assert_eq!(said, "Adult Black Dragon · Snap", "{hidden}: {name}");
            assert_eq!(totals.len(), count, "{hidden}: {name}: {totals:?}");
            assert!(totals[0].1.ends_with(" + 5"), "{hidden}: {totals:?}");
            shell.click("Hide roll");
            shell.expect_no_target("Roll result", "each press makes its own answer");
        }
        assert!(!shell.has_text(|text| text.contains("+7")), "{hidden}");
    }
    dragon.body = whole;
    let patrol = "Room on the road.\n\n".repeat(300);
    dragon.body = format!("{}\n\n## Patrol\n\n{patrol}", dragon.body).into();
    show(&mut shell, READER, vec![dragon]);
    let rows = crate::gui::kit::markdown::rows_built(&mut shell);
    assert!(rows.rows >= 300 && rows.built < 100, "{rows:?}");
}

#[test]
fn class_traits_and_features_open_their_entries() {
    let mut shell = Shell::new("library-browse", Seed::Campaign);
    shell.expect_index();
    let wizard = builtin("classes/wizard");
    let index = shell.read_app(|app| app.lookup.index()).unwrap();
    let features = crate::library::class::features(&wizard, &*index).into_iter();
    let mut features = features.filter_map(|feature| Some((feature.target?, feature.name)));
    let (target, name) = features.next().expect("a feature in the index");
    let (scroll, opened) = show(&mut shell, READER, vec![wizard]);
    shell.expect_words("Core Wizard Traits");
    scroll_to(&mut shell, &scroll, &name);
    shell.click(&name);
    assert_eq!(opened.take(), Some(index.items[target].entry.id));
    tab_to(&mut shell, &scroll, &name);
    shell.press("enter");
    assert_eq!(opened.take(), Some(index.items[target].entry.id));
}

/// A tile previews the particular cast, including spells absent from the campaign.
#[test]
fn creature_spell_card_layout() {
    let shown = WAIT + std::time::Duration::from_millis(50);
    let views = crate::gui::harness::layout(
        "reader-creature-spell",
        Seed::Empty,
        |shell| {
            shell.expect_index();
            let (scroll, _) = show(shell, READER, vec![builtin("creatures/archmage")]);
            let tile = scroll_to(shell, &scroll, "Prestidigitation");
            rest_pointer(shell, tile.center());
            shell.wait(shown);
        },
        |shell| {
            let tile = shell.expect_unclipped("Prestidigitation");
            let card = shell.expect_unclipped("Link card");
            assert!(!card.intersects(&tile) && shell.shows_text("Components: V, S"));
            let hint = "Press the name to read the spell.";
            let hint = shell.text_bounds(|s| s == hint).unwrap();
            assert!(card.contains(&hint.center()));
            let last = |shell: &mut Shell| shell.has_text(|s| s.contains("no monetary worth"));
            let whole = last(shell);
            let down = gpui::ScrollDelta::Lines(point(0., -100.));
            shell.scroll(card.center(), down, Default::default());
            assert!(last(shell), "the wheel reaches the end of the spell");
            shell.press("escape");
            shell.expect_no_target("Link card", "Escape closes the card");
            let size = shell.size();
            let size = format!("{}x{}", f32::from(size.width), f32::from(size.height));
            for (creature, name, words) in [
                (
                    "archmage",
                    "Lightning Bolt",
                    [
                        "DC 17 Dexterity · 12d6 lightning",
                        "Printed rules · Level 3",
                    ],
                ),
                (
                    "ancient_silver_dragon",
                    "Roll Ice Knife · Hit or miss",
                    ["DC 23 Dexterity · 3d6 cold", "Rolls damage only."],
                ),
                (
                    "pit_fiend",
                    "Hold Monster",
                    ["DC 21 Wisdom", "Printed rules · Level 5"],
                ),
            ] {
                let entry = builtin(&format!("creatures/{creature}"));
                let (scroll, _) = show(shell, READER, vec![entry]);
                let tile = scroll_to(shell, &scroll, name);
                rest_pointer(shell, tile.center());
                shell.wait(shown);
                let card = shell.expect_unclipped("Link card");
                assert!(!card.intersects(&tile), "{name}");
                for words in words {
                    let inside =
                        |s: &str, b: gpui::Bounds<_>| s == words && card.contains(&b.center());
                    assert!(shell.unique_text(inside).is_some(), "{name}: {words}");
                }
                shell.capture(&format!("reader-{creature}-preview__layout__{size}"));
                shell.press("escape");
            }
            (card.size.height, whole)
        },
    );
    assert!(views.minimum.0 < views.tall.0, "{views:?}");
    assert!(
        !views.minimum.1 && views.tall.1 && views.full_4k.1,
        "{views:?}"
    );
}

#[test]
fn rollable_spells_can_be_read_without_rolling() {
    // Use the built-in source alone. A campaign can also define Fireball.
    let mut shell = Shell::new("reader-spell-read", Seed::Empty);
    shell.expect_index();
    let fiend = builtin("creatures/pit_fiend");
    let (scroll, opened) = show(&mut shell, READER, vec![fiend]);
    for (name, spell) in [("Hold Monster", "hold_monster"), ("Fireball", "fireball")] {
        let asks = crate::rolls::ASKS.get();
        scroll_to(&mut shell, &scroll, name);
        shell.click(name);
        let id = Some(builtin(&format!("spells/{spell}")).id);
        assert_eq!(opened.take(), id);
        tab_to(&mut shell, &scroll, name);
        shell.press("enter");
        assert_eq!((opened.take(), crate::rolls::ASKS.get()), (id, asks));
    }
    let roll = shell.scroll_into_view("Roll Fireball");
    rest_pointer(&mut shell, roll);
    shell.wait(WAIT + std::time::Duration::from_millis(50));
    shell.expect_words("Press to roll this.");
    assert_eq!(opened.get(), None);
}

/// Dice in a book's words roll. The rules that the words name are links, and a rule has no link to
/// itself.
#[test]
fn printed_rules_roll_and_link() {
    let mut shell = Shell::new("reader-rules", Seed::Empty);
    shell.expect_index();
    let (scroll, _) = show(&mut shell, READER, vec![builtin("spells/fireball")]);
    scroll_to(&mut shell, &scroll, "8d6");
    shell.click("8d6");
    shell.expect_unclipped("Roll result");
    shell.expect_words("Fireball · 8d6");
    shell.capture("reader-rules__01-fireball__1200x800");
    // Dice in a table have the dots of a roll too, and a ground only under the pointer.
    let ring = vec![builtin("items/ring_of_shooting_stars")];
    let (scroll, _) = show(&mut shell, READER, ring);
    let die = scroll_to(&mut shell, &scroll, "4d12");
    rest_pointer(&mut shell, point(px(1.0), px(1.0)));
    let picture = shell.capture_pixels("reader-rules__01b-table__1200x800");
    rest_pointer(&mut shell, die.center());
    let under = shell.capture_pixels("reader-rules__01c-pointer__1200x800");
    let scale = picture.width() as f32 / f32::from(shell.size().width);
    // The ground of a box: the colour that most of its points have.
    let ground = |picture: &image::RgbaImage, bounds: gpui::Bounds<gpui::Pixels>| {
        let at = |v: gpui::Pixels| (f32::from(v) * scale) as u32;
        let mut points = std::collections::BTreeMap::<_, usize>::new();
        for x in at(bounds.left())..at(bounds.right()) {
            for y in at(bounds.top())..at(bounds.bottom()) {
                *points.entry(picture.get_pixel(x, y).0).or_default() += 1;
            }
        }
        points
            .into_iter()
            .max_by_key(|(_, count)| *count)
            .unwrap()
            .0
    };
    let beside = die + point(die.size.width + px(8.0), px(0.0));
    let page = ground(&picture, beside);
    assert_eq!(ground(&picture, die), page, "a box behind 4d12 at rest");
    assert_ne!(ground(&under, die), page, "no box under the pointer");
    let under_at = die;
    let mut foot = die;
    foot.origin.y = die.bottom() - px(7.0);
    foot.size.height = px(7.0);
    let dots = shell.paints(&picture, foot, colors().rule);
    assert!(dots, "4d12 looks like plain text");
    rest_pointer(&mut shell, point(px(1.0), px(1.0)));
    tab_to(&mut shell, &scroll, "4d12");
    let die = shell.expect_bounds("4d12", "the keyboard is on it");
    let on_it = shell.capture_pixels("reader-rules__01d-keyboard__1200x800");
    assert_eq!(
        ground(&on_it, die),
        ground(&under, under_at),
        "the box of the pointer"
    );
    let rules = ["glossary/unconscious_condition", "glossary/hazard"].map(builtin);
    show(&mut shell, READER, rules.to_vec());
    // The text can name one rule more than once, each time as a link.
    let links = crate::gui::kit::probe::find_all;
    for name in ["Incapacitated", "Prone", "Burning", "Falling"] {
        assert!(!links(name).is_empty(), "{name}: a link to the rule");
    }
    assert!(!shell.has_target("Unconscious"), "no link to its own rule");
    shell.capture("reader-rules__02-links__1200x800");
    let prone = links("Prone")[0];
    rest_pointer(&mut shell, prone.center());
    shell.wait(WAIT + std::time::Duration::from_millis(50));
    shell.expect_unclipped("Link card");
    shell.click_at(prone.center());
    assert!(shell.lookup_open());
    shell.expect_words("Prone [Condition]");
    // Two chapters have “Actions”. The words say which one.
    shell.click("Close Lookup");
    show(&mut shell, READER, vec![builtin("glossary/bonus_action")]);
    shell.click("Actions");
    let index = shell.read_app(|app| app.lookup.index()).unwrap();
    let actions = index.position(builtin("rules/actions").id).unwrap();
    let shown = shell.read_app(|app| app.lookup.showing());
    assert_eq!(shown, crate::lookup::panel_view::Showing::Entry(actions));
    let named = |text: &str| -> Vec<String> {
        let links = index.rule_links(text, None).into_iter();
        links.map(|(at, _)| text[at].to_owned()).collect()
    };
    for (text, links) in [
        (
            "See also “Equipment” (“Armor” and “Weapons”).",
            &["Armor", "Weapons"][..],
        ),
        ("See also “Spells.”", &[]),
        ("See also “Speed.”", &["Speed"]),
        ("See also “Character Creation” (“Actions”).", &[]),
    ] {
        assert_eq!(
            named(text),
            links,
            "{text}: no link when two rules stay possible"
        );
    }
    let fireball = builtin("spells/fireball").id;
    shell.update_app(|app| app.lookup.open_id(fireball));
    for (width, height) in [(960., 640.), (1200., 800.), (1920., 1080.)] {
        shell.resize(width, height);
        shell.settle();
        shell.click("8d6");
        shell.expect_unclipped("Roll result");
        shell.capture(&format!("reader-rules__03-lookup__{width}x{height}"));
    }
}

#[test]
fn the_end_sections_open_on_a_press() {
    let mut shell = Shell::new("library-browse", Seed::Empty);
    shell.expect_index();
    let (scroll, _) = show(&mut shell, READER, vec![builtin("spells/fireball")]);
    const RULES: &str = "Automatic and manual rules";
    let key = |shell: &mut Shell| shell.has_text(|words| words.contains("dnd2024:spells/fireball"));
    let support = |shell: &mut Shell| {
        let said = [
            "Splat applies",
            "by hand.",
            "Check the source text",
            "Splat cannot",
        ];
        shell.has_text(|words| said.iter().any(|said| words.contains(said)))
    };
    for (name, open) in [
        (RULES, (true, false)),
        (RULES, (false, false)),
        ("File and source", (false, true)),
    ] {
        let header = scroll_to(&mut shell, &scroll, name);
        assert!(header.size.height >= MIN_TARGET);
        shell.click(name);
        assert_eq!((support(&mut shell), key(&mut shell)), open, "{name}");
    }
}

/// The reader hides storage, empty sections and machine lines. A written entry's facts show once.
#[test]
fn the_reader_hides_storage_and_machine_lines() {
    let mut shell = Shell::new("reader-hidden", Seed::Empty);
    shell.expect_index();
    let body = "\n# Rook\n\n## Splat data\n\nStorage only.\n\n## Empty\n\n<!-- hidden -->\n\n## Words\n\nKeep these words.\n\n## Code\n\n`Keep this code`\n";
    for (kind, fields, facts) in [
        (
            "item",
            "splat_item: {category: wondrous_item, rarity: uncommon, mass: {value: 3, unit: lb}, properties: Finesse, equipment: {attunement: required, attunement_requirement_text: a Druid}}",
            &[
                "Wondrous Item, Uncommon (Requires Attunement by a Druid)",
                "Properties",
                "Finesse",
                "Weight",
                "3 lb",
            ][..],
        ),
        (
            "spell",
            "splat_spell: {level: 1, casting_time: {amount: null, unit: ''}, material: ''}",
            &[],
        ),
        (
            "spell",
            "splat_spell: {level: 1, casting_time: Action, range_text: Self, components: [verbal], duration: '1 minute'}",
            &[
                "Level 1",
                "Casting Time",
                "Action",
                "Range",
                "Self",
                "Components",
                "V",
                "Duration",
                "1 minute",
            ],
        ),
    ] {
        let id = uuid::Uuid::new_v4();
        let fields = format!("splat_id: {id}\nsplat_kind: {kind}\nsplat_name: Rook\n{fields}\n");
        let written = splat::content::formats::fixture("Rook.md", &fields, body).unwrap();
        show(
            &mut shell,
            READER,
            vec![Entry::parse("Rook.md", &written).unwrap()],
        );
        let text: Vec<String> = shell.texts().into_iter().map(|(words, _)| words).collect();
        let once = |words: &str| text.iter().filter(|t| *t == words).count();
        for kept in ["Words", "Keep these words.", "Code", "Keep this code"]
            .iter()
            .chain(facts)
        {
            assert_eq!(once(kept), 1, "{kept}: {text:?}");
        }
        for hidden in [
            "Splat data",
            "Storage only.",
            "Empty",
            "Field",
            "Rarity",
            "School",
            "Level",
        ] {
            assert_eq!(once(hidden), 0, "{hidden}: {text:?}");
        }
        assert!(!text.iter().any(|t| t.contains("%% splat")), "{text:?}");
        // Each value starts at one edge beside its label.
        let mut edges = Vec::new();
        let labelled = facts.get(1..).unwrap_or_default();
        for fact in labelled.chunks(2) {
            let [label, value] = fact else { continue };
            let [label, value] = [label, value].map(|part| shell.text_bounds(|s| s == *part));
            let (label, value) = (label.unwrap(), value.unwrap());
            assert!(
                (label.center().y - value.center().y).abs() < px(2.),
                "{fact:?}"
            );
            edges.push(value.left());
        }
        edges.dedup();
        assert_eq!(edges.len(), usize::from(!labelled.is_empty()), "{edges:?}");
    }
}

/// The words of a rule without its roll links.
fn printed(words: &str) -> String {
    let mut parts = words.split("](<splat-roll:");
    let mut plain = parts.next().unwrap().to_owned();
    for part in parts {
        let shown = plain.rfind('[').unwrap();
        plain.remove(shown);
        plain.push_str(part.split_once(">)").unwrap().1);
    }
    plain.replace('\u{a0}', " ")
}

/// Every reader prints the whole rule after an action's name. A printed die rolls itself: each
/// damage link holds the dice and the type that its words print.
#[test]
fn combat_saves_distinguish_targets_from_independent_rolls() {
    use crate::rolls::{link_label, plain};
    use splat::content::dice_text::plain_dice;
    let ctx = crate::state_context::StateContext::new();
    let text = |source: &str| {
        let chips = plain::actions_of(source);
        let (chip, source) = (&chips[0].1, plain::numbered(source).1);
        super::stat_block::action_text(&ctx, source, chip, link_label(&chip.link))
    };
    // The name and the bonus roll one attack, in each style of the note.
    for style in ["", "*", "**", "_", "__", "***"] {
        let bite = format!(
            "Bite. Melee Attack Roll: {style}+5{style}, reach 5 ft. Hit: 7 (2d4 + 2) Piercing damage."
        );
        let RollLink::D20 { what, bonus, .. } = &plain::actions_of(&bite)[0].1.link else {
            panic!("{style}: the name rolls no attack");
        };
        assert_eq!((what, *bonus), (&D20::Attack, 5), "{style}");
        let words = text(&bite);
        let (_, number) = words.split_once("[+5](<").expect(&words);
        let number = RollLink::from_destination(number.split_once(">)").unwrap().0);
        let number = number.expect("a roll");
        assert_eq!(number, RollLink::d20(*what, *bonus, "Bite"), "{style}");
    }
    let breath = text("Fire Breath. Dexterity Saving Throw: DC 12. Failure: 17 (5d6) Fire damage.");
    assert!(breath.contains("Saving Throw: DC 12."), "{breath}");
    assert!(breath.contains("[17\u{a0}(5d6)]"), "{breath}");
    let save = plain::actions_of(
        "Fire Breath. Dexterity Saving Throw: DC 12. Failure: 17 (5d6) Fire damage.",
    );
    let hint = plain::roll_tiles(&ctx, &[(None, save[0].1.clone())])[0]
        .tip
        .join(" ");
    assert_eq!(
        hint, "Roll 5d6 fire: Fire Breath damage.",
        "no target saves here"
    );
    let claw = "Claw. Melee Attack Roll: +4, reach 5 ft. Hit: 4 (1d4 + 2) Slashing damage. Constitution Saving Throw: DC 10. Failure: The target is Paralyzed.";
    let read = text(claw);
    assert!(read.contains("[+4]") && !read.contains("target]"), "{read}");
    crate::rolls::set_run_row(&ctx, Some(Default::default()));
    let fight = text(claw);
    assert!(fight.contains("DC 10 ([Choose a target]"), "{fight}");
    crate::rolls::set_run_row(&ctx, None);
    // The words of the note stay as they are, and a link holds no roll.
    for (source, shown) in [
        (
            "2. **Gaze.** *Wisdom Saving Throw:* DC 13. See [[./ice_wolf|the wolf]] and [a 7 (2d6) roll](dice_2.md).",
            "*Wisdom Saving Throw:* DC 13. See [[./ice_wolf|the wolf]] and [a 7 (2d6) roll](dice_2.md).",
        ),
        (
            "**Bite. Melee Attack Roll:** +5, reach 5 ft. A * marks the spot.",
            "**Melee Attack Roll:** [+5]",
        ),
        (
            "***Bite* (Recharge 6).** _Hit:_ 3 `1d6_a` Cold damage. *Strength Saving Throw:* DC 9.",
            "_Hit:_",
        ),
    ] {
        let words = text(source);
        assert!(words.starts_with(shown), "{source}: {words}");
    }
    // Bold or italic words in a damage are one roll with it. A note link behind stays a link.
    for (hit, shown) in [
        ("**7** (2d4 + 2)", "Hit: [7 (2d4 + 2)]("),
        ("*7 (2d4 + 2)*", "Hit: *[7 (2d4 + 2)]("),
        ("7 (**2d4 + 2**)", "Hit: [7 (2d4 + 2)]("),
        ("**7 (2d4** + 2)", "Hit: [7 (2d4 + 2)]("),
    ] {
        let after = " Piercing damage. See **the [[./ice_wolf|wolf]]**.";
        let words = text(&format!("Bite. Hit: {hit}{after}")).replace('\u{a0}', " ");
        assert!(
            words.starts_with(shown) && words.ends_with(after),
            "{hit}: {words}"
        );
        assert_eq!(words.matches("](<splat-roll:").count(), 1, "{words}");
    }
    let two = "Bite. Melee Attack Roll: +5, reach 5 ft. Hit: 7 (2d6) Piercing damage. A wet target takes 3 (1d6) Cold damage plus 2 (1d4) Acid damage.".to_owned();
    let index = crate::lookup::ContentIndex::load(&[], None).unwrap();
    let creatures = index.items.iter().map(|item| &item.entry);
    let creatures = creatures.filter(|entry| entry.kind == "creature");
    let mut damage = 0;
    for body in creatures.map(|entry| entry.body.to_string()).chain([two]) {
        for (at, chip) in plain::actions_of(&body).iter() {
            let (.., source) = dice_text::paragraphs(&body).nth(*at).unwrap();
            let source = plain::numbered(source).1;
            let words = super::stat_block::action_text(&ctx, source, chip, link_label(&chip.link));
            let whole = printed(&words);
            assert!(source.replace('\u{a0}', " ").ends_with(&whole), "{whole}");
            let title = crate::design::reader::run_in_title(&chip.text).unwrap();
            let before = &source[..source.len() - whole.len()];
            let before = before.replace(['*', '_'], "");
            assert_eq!(before.trim(), format!("{title}."));
            for (at, _) in words.match_indices("](<splat-roll:") {
                let shown = &words[words[..at].rfind('[').unwrap() + 1..at];
                let (link, after) = words[at + 3..].split_once(">)").unwrap();
                let Some(RollLink::Damage { parts, .. }) = RollLink::from_destination(link) else {
                    continue;
                };
                let dice = shown.split_once('(').map_or(shown, |(_, dice)| dice);
                assert_eq!(
                    parts[0].dice,
                    plain_dice(dice).trim_end_matches(')'),
                    "{words}"
                );
                let kind = parts[0].kind.iter().flat_map(|kind| kind.split(' ')).next();
                let kind = kind.map_or("damage".into(), str::to_lowercase);
                assert!(
                    after.trim_start().to_lowercase().starts_with(&*kind),
                    "{words}"
                );
                damage += 1;
            }
        }
    }
    assert!(damage > 500, "{damage}");
}

/// A section with a roll table and the words below the data that Splat wrote are part of the note.
#[test]
fn the_words_of_the_dm_show_for_each_kind() {
    let mut shell = Shell::new("reader-words-below", Seed::Empty);
    shell.expect_index();
    let data = "> [!note]- Splat data (edit in Splat)\n> <!-- splat:yaml path=splat_parameters -->\n> \n> ```yaml\n> cast_level:\n>   type: integer\n> ```\n";
    let generated = "<!-- splat-generated-sha256:0 -->\n";
    let loot = "## Loot\n\nRoll at dusk.\n\n<!-- splat:rolls key=gems dice=1d2 -->\n\n| d2 | Gem |\n| --- | --- |\n| 1 | Pearl |\n| 2 | Ruby |";
    let described = "## Description\n\nThe air glows red.";
    let sourced = "## Source text\n\nThe air glows red.";
    let ruled = format!(
        "{sourced}\n\n## Rule\n\n<!-- splat:values path=splat_rule -->\n\n| Field | Value |\n| --- | --- |\n| ` mechanic ` | ` test:ember ` |"
    );
    let spell = format!(
        "## Spell\n\n| Field | Value |\n| --- | --- |\n| Level | 1 |\n| School | Evocation |\n\n{described}"
    );
    let creature =
        format!("## Creature\n\n| Field | Value |\n| --- | --- |\n| AC | 12 |\n\n{sourced}");
    for (kind, body, below) in [
        ("spell", &*spell, data),
        ("spell", &spell, generated),
        ("spell", &ruled, data),
        ("item", &ruled, data),
        ("creature", &creature, data),
        ("rule", &ruled, data),
    ] {
        let id = uuid::Uuid::new_v4();
        let written = format!(
            "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: {kind}\nsplat_name: Ember\n---\n\n# Ember\n\n{loot}\n\n{body}\n\n{below}\nBest from above.\n"
        );
        let entry = Entry::parse("Ember.md", &written).unwrap();
        show(&mut shell, READER, vec![entry]);
        let words: Vec<_> = shell.visible_words().collect();
        for kept in [
            "Loot",
            "Roll at dusk.",
            "Pearl",
            "The air glows red.",
            "Best from above.",
        ] {
            let count = words.iter().filter(|words| **words == *kept).count();
            assert_eq!(count, 1, "{kind}: {kept}: {words:?}");
        }
        if kind == "item" {
            shell.capture("reader-own-words");
        }
    }
}
