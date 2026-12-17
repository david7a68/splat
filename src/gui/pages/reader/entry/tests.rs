//! The entry views' screenshots and interaction tests, drawn in place of the page at the Library
//! reader's width, with the app's content index for links when the fixture has one.
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use super::{EntryView, Source, index_links, title_with_art};
use crate::fixtures::Seed;
use crate::gui::harness::Shell;
use crate::gui::pages::reader::Preview;
use crate::gui::theme::{L, colors};
use crate::library::view::{Links, NoLinks};
use gpui::{
    InteractiveElement, IntoElement, ParentElement, Pixels, ScrollHandle, Size,
    StatefulInteractiveElement, Styled, div, point, px, size,
};
use splat::content::Entry;
use splat::content::dice_text::{D20, RollLink};
use std::cell::Cell;
use std::rc::Rc;

/// A built-in entry from the 2024 definitions (`definitions/<kind>/<file>.md`).
fn builtin(path: &str) -> Entry {
    let name = path.rsplit('/').next().unwrap_or(path);
    Entry::parse(
        name,
        splat::content::definitions::source_file(path)
            .unwrap_or_else(|| panic!("{path} is a built-in definition")),
    )
    .unwrap_or_else(|error| panic!("{path}: {error}"))
}

/// The width of the Library's reader pane at 1200×800 (as `library-browse__03`).
const READER: f32 = 500.0;

/// Show `entry` as the Library's reader does, in a column `width` wide. Its links are the app's
/// content index when one has loaded; a followed link's entry (its id) goes to `opened`.
fn show_entry(
    shell: &mut Shell,
    width: f32,
    entry: Entry,
    subtitle: &'static str,
    opened: Rc<Cell<Option<uuid::Uuid>>>,
) -> ScrollHandle {
    show_entries(shell, width, (entry, None), subtitle, opened)
}

/// [`show_entry`], with a second entry's view built after the first (as Lookup's is built after
/// the page's reader).
fn show_entries(
    shell: &mut Shell,
    width: f32,
    (entry, also): (Entry, Option<Entry>),
    subtitle: &'static str,
    opened: Rc<Cell<Option<uuid::Uuid>>>,
) -> ScrollHandle {
    let scroll = ScrollHandle::new();
    let column = scroll.clone();
    // One version of each entry's words for the whole test, as a host keeps one.
    let words = crate::design::memo::Revised::new(()).revision();
    let also_words = crate::design::memo::Revised::new(()).revision();
    let preview: Preview = Rc::new(move |root, _, cx| {
        let source = Source {
            path: entry.path.clone(),
            owner: "Built-in".into(),
            folder: Some(crate::lookup::Folder::Builtin),
        };
        let links: Rc<dyn Links> = root
            .app
            .lookup
            .index()
            .map_or_else(|| Rc::new(NoLinks) as Rc<dyn Links>, index_links);
        let opened = opened.clone();
        div()
            .size_full()
            .bg(colors().page)
            .p(L)
            .child(crate::gui::kit::scroll::taking_asks(
                &column,
                div()
                    .id("entry-column")
                    .w(px(width))
                    .h_full()
                    .overflow_y_scroll()
                    .track_scroll(&column)
                    .flex()
                    .flex_col()
                    .child(title_with_art(&entry.name, subtitle, Some(&entry), cx))
                    .child(
                        EntryView::of_words(
                            ("entry", entry.id.as_u128() as u64),
                            words,
                            (&entry.name, Some(&entry), &entry.body),
                            source,
                            links,
                        )
                        .on_open(move |link, _, _| opened.set(Some(link.id)))
                        .jump_in(&column),
                    )
                    .children(also.as_ref().map(|also| {
                        EntryView::of_words(
                            ("also", also.id.as_u128() as u64),
                            also_words,
                            (&also.name, Some(also), &also.body),
                            Source {
                                path: also.path.clone(),
                                owner: "Built-in".into(),
                                folder: Some(crate::lookup::Folder::Builtin),
                            },
                            Rc::new(NoLinks),
                        )
                    })),
            ))
            .into_any_element()
    });
    shell.show_preview(preview);
    scroll
}

/// Scroll until the whole target is inside the reader’s visible column.
fn scroll_to(shell: &mut Shell, scroll: &ScrollHandle, name: &str) {
    let column = scroll.bounds();
    for _ in 0..60 {
        if shell.bounds(name).is_some_and(|bounds| {
            bounds.top() >= column.top() && bounds.bottom() <= column.bottom()
        }) {
            return;
        }
        let offset = scroll.offset();
        scroll.set_offset(point(offset.x, offset.y - px(200.0)));
        shell.settle();
    }
    panic!("{name} never came into view");
}

fn shell(name: &str, seed: Seed, window: Size<Pixels>) -> Shell {
    let mut shell = Shell::with_size(name, seed, window);
    shell.expect_index();
    shell
}

const DEFAULT: (f32, f32) = (1200.0, 800.0);

fn at((w, h): (f32, f32)) -> Size<Pixels> {
    size(px(w), px(h))
}

#[test]
fn creature_stat_block_and_its_dice() {
    // The Library's captures of this entry show the whole page (`library::tests`).
    // A press on an ability's modifier asks for its check; outside a run the preview stream
    // rolls it, and its result is kept for the entry.
    let mut shell = shell("library-browse", Seed::Empty, at(DEFAULT));
    // Another entry's view is built after this one (Lookup's, beside the Library's reader): a
    // press in the first keeps its roll under the first, the one pressed.
    let dragon = builtin("definitions/creatures/adult_black_dragon.md");
    let aboleth = builtin("definitions/creatures/aboleth.md");
    let [dragon_rolls, aboleth_rolls] = [&dragon, &aboleth].map(|entry| {
        crate::rolls::RollSource::file(
            &entry.name,
            crate::lookup::Folder::Builtin,
            crate::lookup::NoteFile::of(entry),
        )
    });
    let both = show_entries(
        &mut shell,
        READER,
        (dragon.clone(), Some(aboleth)),
        "Creature · CR 14 · D&D 2024 · SRD 5.2.1",
        Rc::new(Cell::new(None)),
    );
    let score = shell
        .text_bounds(|text| text == "Passive Perception 21")
        .expect("the score stays with its sense");
    assert_eq!(score.size.height, crate::gui::theme::XL);
    let rolled_for = |shell: &mut Shell, source: &crate::rolls::RollSource, link: &RollLink| {
        shell.read(|root| crate::rolls::plain::preview_words(&root.ctx, source, &[link]))
    };
    let check = RollLink::d20(D20::Check, 6, "Strength");
    let action = crate::rolls::plain::actions_of(&dragon.body)[0].clone();
    let skill = RollLink::d20(D20::Skill, 11, "Perception");
    // An ability's number, an action's tile and a Skills dice link, each pressed in its view.
    let skills = shell.target_starting(crate::gui::harness::Query::link("Perception"));
    let presses = [
        (
            &check,
            format!("{} +6", crate::rolls::link_label(&check)),
            false,
        ),
        (
            &action.1.link,
            crate::rolls::link_label(&action.1.link).to_owned(),
            false,
        ),
        (&skill, skills, true),
    ];
    for (link, name, at_start) in presses {
        scroll_to(&mut shell, &both, &name);
        let bounds = shell.bounds(&name).expect("the target's place");
        if at_start {
            shell.right_click(&name);
            shell.expect_unclipped("Roll with advantage");
            shell.press("escape");
        }
        // A Skills link's target covers its skill's name, at the row's start.
        shell.click_at(if at_start {
            point(bounds.left() + px(8.0), bounds.center().y)
        } else {
            bounds.center()
        });
        assert!(
            rolled_for(&mut shell, &dragon_rolls, link).is_some_and(|p| !p.is_empty()),
            "{link:?} was rolled for the Adult Black Dragon, the entry pressed"
        );
        assert!(
            rolled_for(&mut shell, &aboleth_rolls, link).is_none(),
            "{link:?} is not kept under the entry built last"
        );
        // The press gave it the keyboard: another roll of the entry replaces its result, and
        // Enter rolls it again.
        let other = RollLink::d20(D20::Save, 3, "Wisdom");
        shell.update(|root, _, _| {
            crate::rolls::ask_pressed(&root.ctx, &dragon_rolls, &other, false, false);
        });
        assert!(rolled_for(&mut shell, &dragon_rolls, link).is_none());
        shell.press("enter");
        assert!(
            rolled_for(&mut shell, &dragon_rolls, link).is_some(),
            "{link:?} takes the keyboard, and Enter rolls it"
        );
    }
    // The keyboard goes back to the window, as before the presses.
    shell.update(|root, window, cx| window.focus(&root.focus, cx));
    let scroll = show_entry(
        &mut shell,
        READER,
        builtin("definitions/creatures/adult_black_dragon.md"),
        "Creature · CR 14 · D&D 2024 · SRD 5.2.1",
        Rc::new(Cell::new(None)),
    );
    // In a run, the armed action's tile row says what to do now and offers what can follow; a
    // press on a follow-up goes to the run.
    let armed = crate::rolls::plain::actions_of(&dragon.body)[0]
        .1
        .link
        .clone();
    shell.update_and_notify(|root| {
        let ctx = &root.ctx;
        crate::rolls::set_roller(ctx, Some(0));
        crate::rolls::set_armed(
            ctx,
            Some(crate::rolls::ArmedView {
                link: armed,
                occurrence: None,
                status: "Click a target. Escape stops.".into(),
                actions: vec![("Stop", crate::rolls::ArmedAction::Stop)],
            }),
        );
    });
    // The armed action's follow-up shows under its tiles: `scroll_to` fails the test otherwise.
    scroll_to(&mut shell, &scroll, "Stop");
    shell.capture("reader-armed-tile__01-armed-action-in-a-run__1200x800");
    shell.click("Stop");
    assert_eq!(
        shell.read(|root| crate::rolls::take_armed_action(&root.ctx)),
        Some(crate::rolls::ArmedAction::Stop),
        "Stop goes to the run"
    );
    // Tab from the top through the stat block: each control that takes the keyboard (ability
    // numbers, the Skills links, the action tiles) comes into the column's view.
    shell.update_and_notify(|root| {
        crate::rolls::set_armed(&root.ctx, None);
        crate::rolls::set_roller(&root.ctx, None);
    });
    shell.update(|root, window, cx| window.focus(&root.focus, cx));
    scroll.set_offset(point(px(0.0), px(0.0)));
    shell.settle();
    let column = scroll.bounds();
    let mut reached = Vec::new();
    for _ in 0..90 {
        shell.press("tab");
        let focused = crate::gui::kit::probe::unique_name(|name| {
            name.starts_with(crate::gui::kit::markdown::FOCUSED)
        });
        if let Some(name) = focused {
            let place = shell.bounds(&name).expect("the focused control");
            assert!(
                place.top() >= column.top() && place.bottom() <= column.bottom(),
                "{name} is in view: {place:?} in {column:?}"
            );
            if reached.last() != Some(&name) {
                reached.push(name);
            }
        }
        if reached.iter().any(|name| name.ends_with("Rend")) {
            break;
        }
    }
    assert!(
        reached.iter().any(|name| name.contains("Strength")),
        "Tab reached an ability number: {reached:?}"
    );
    assert!(
        reached.iter().any(|name| name.ends_with("Rend")),
        "Tab reached the Rend tile: {reached:?}"
    );
    shell.press("shift-f10");
    shell.expect_unclipped("Roll with disadvantage");
    shell.press("escape");
    // Issue 982: a stat block with a long section of its own builds only the rows near the
    // view.
    let mut dragon = builtin("definitions/creatures/adult_black_dragon.md");
    dragon.body = format!(
        "{}\n\n## Patrol\n\n{}",
        dragon.body,
        "Room on the road.\n\n".repeat(300)
    )
    .into();
    show_entry(
        &mut shell,
        READER,
        dragon,
        "Creature",
        Rc::new(Cell::new(None)),
    );
    let creature = crate::gui::kit::markdown::rows_built(&mut shell);
    assert!(
        creature.rows >= 300 && creature.built < 100,
        "the stat block builds only the rows near its view: {creature:?}"
    );
}

#[test]
fn class_traits_and_features_open_their_entries() {
    let mut shell = shell("library-browse", Seed::Campaign, at(DEFAULT));
    let opened = Rc::new(Cell::new(None));
    let scroll = show_entry(
        &mut shell,
        READER,
        builtin("definitions/classes/wizard.md"),
        "Class · D&D 2024 · SRD 5.2.1",
        opened.clone(),
    );
    let index = shell
        .read_app(|app| app.lookup.index())
        .expect("the campaign's content index loads");
    let wizard = builtin("definitions/classes/wizard.md");
    let kind = shell
        .text_bounds(|text| text.starts_with("Class ·"))
        .unwrap();
    let traits = shell.text_bounds(|text| text == "Core traits").unwrap();
    assert!(
        traits.top() - kind.bottom() <= L + crate::gui::theme::LINE_GAP,
        "the first heading shares the normal gap after its kind line"
    );
    let first = crate::library::class::features(&wizard, &*index)
        .into_iter()
        .find_map(|feature| Some((feature.target?, feature.name)))
        .expect("the Wizard has a feature in the index");
    // Scroll the feature into view, then press it.
    let name = first.1.clone();
    scroll_to(&mut shell, &scroll, &name);
    shell.click(&name);
    // The press gives the feature's entry by its id, which every host finds in its own entries
    // at the press (a reload between the draw and the press moves places).
    assert_eq!(
        opened.get(),
        Some(index.items[first.0].entry.id),
        "the feature's entry opens"
    );
    // Tab from the top: each feature link that takes the keyboard comes into the column's view,
    // the first feature (below the window at first) too.
    shell.update(|root, window, cx| window.focus(&root.focus, cx));
    scroll.set_offset(point(px(0.0), px(0.0)));
    shell.settle();
    assert!(
        shell
            .bounds(&name)
            .is_none_or(|place| place.top() >= shell.size().height),
        "the feature starts out of view"
    );
    let column = scroll.bounds();
    let ring = format!("{}{name}", crate::gui::kit::markdown::FOCUSED);
    for _ in 0..120 {
        shell.press("tab");
        let focused = crate::gui::kit::probe::unique_name(|focused| {
            focused.starts_with(crate::gui::kit::markdown::FOCUSED)
        });
        if let Some(focused) = focused {
            let place = shell.bounds(&focused).expect("the focused control");
            assert!(
                place.top() >= column.top() && place.bottom() <= column.bottom(),
                "{focused} is in view: {place:?} in {column:?}"
            );
            if focused == ring {
                return;
            }
        }
    }
    panic!("Tab never reached {name}");
}

/// A tile previews the particular cast, including spells absent from the campaign.
#[test]
fn creature_spell_card_layout() {
    use crate::gui::kit::link_card::WAIT;
    use crate::gui::pages::reader::tests::rest_pointer;
    let views = crate::gui::harness::layout(
        "reader-creature-spell",
        Seed::Empty,
        |shell| {
            shell.expect_index();
            let scroll = show_entry(
                shell,
                READER,
                builtin("definitions/creatures/archmage.md"),
                "Creature",
                Rc::new(Cell::new(None)),
            );
            scroll_to(shell, &scroll, "Prestidigitation");
            let tile = shell.expect_unclipped("Prestidigitation");
            rest_pointer(shell, tile.center());
            shell.wait(WAIT + std::time::Duration::from_millis(50));
        },
        |shell| {
            let tile = shell.expect_unclipped("Prestidigitation");
            let card = shell.expect_unclipped("Link card");
            assert!(!card.intersects(&tile));
            assert!(shell.shows_text("Components: V, S"));
            let hint = shell
                .text_bounds(|s| s == "Press the name to read the spell.")
                .expect("what a press does");
            assert!(card.contains(&hint.center()));
            let last = shell.has_text(|s| s.starts_with("Minor Creation."));
            shell.scroll(
                card.center(),
                gpui::ScrollDelta::Lines(point(0., -100.)),
                Default::default(),
            );
            assert!(
                shell.has_text(
                    |s| s.starts_with("Minor Creation.") && s.contains("no monetary worth")
                )
            );
            shell.press("escape");
            shell.expect_no_target("Link card", "Escape closes the card");
            let bolt = shell.scroll_into_view("Lightning Bolt");
            rest_pointer(shell, bolt);
            shell.wait(WAIT + std::time::Duration::from_millis(50));
            let preview = shell.expect_unclipped("Link card");
            assert!(
                shell.shows_text("Level: 7"),
                "show the archmage’s cast level"
            );
            let (_, cast) = shell
                .unique_text(|s, bounds| {
                    preview.contains(&bounds.center()) && s == "DC 17 Dexterity · 12d6 lightning"
                })
                .expect("this cast’s damage and save");
            let printed = shell
                .text_bounds(|s| s == "Printed rules · Level 3")
                .expect("the base level");
            assert!(cast.bottom() <= printed.top());
            let size = shell.size();
            shell.capture(&format!(
                "reader-bolt-preview__layout__{}x{}",
                f32::from(size.width),
                f32::from(size.height)
            ));
            shell.press("escape");
            let scroll = show_entry(
                shell,
                READER,
                builtin("definitions/creatures/ancient_silver_dragon.md"),
                "Creature",
                Rc::new(Cell::new(None)),
            );
            scroll_to(shell, &scroll, "Preview roll Ice Knife · Hit or miss");
            let save = shell.expect_unclipped("Preview roll Ice Knife · Hit or miss");
            let label = shell
                .text_bounds(|s| s.starts_with("Hit or miss · Preview roll"))
                .expect("the second effect");
            assert!(
                label.left() >= save.left() && label.right() <= save.right(),
                "the whole label fits its roll: {label:?} in {save:?}"
            );
            rest_pointer(shell, save.center());
            shell.wait(WAIT + std::time::Duration::from_millis(50));
            let preview = shell.expect_unclipped("Link card");
            shell
                .unique_text(|s, bounds| {
                    preview.contains(&bounds.center()) && s == "DC 23 Dexterity · 3d6 cold"
                })
                .expect("the explosion is its own roll");
            assert!(
                shell.shows_text("Hit or miss: no damage on a success"),
                "the preview explains the explosion"
            );
            assert!(shell.shows_text("Rolls damage only."));
            shell.capture(&format!(
                "reader-knife-preview__layout__{}x{}",
                f32::from(size.width),
                f32::from(size.height)
            ));
            shell.press("escape");
            let scroll = show_entry(
                shell,
                READER,
                builtin("definitions/creatures/pit_fiend.md"),
                "Creature",
                Rc::new(Cell::new(None)),
            );
            scroll_to(shell, &scroll, "Hold Monster");
            let tile = shell.expect_unclipped("Hold Monster");
            rest_pointer(shell, tile.center());
            shell.wait(WAIT + std::time::Duration::from_millis(50));
            let preview = shell.expect_unclipped("Link card");
            assert!(!preview.intersects(&tile));
            assert!(shell.shows_text("DC 21 Wisdom"));
            assert!(shell.shows_text("Components: V, S"));
            assert!(shell.shows_text("Printed rules · Level 5"));
            shell.capture(&format!(
                "reader-replacement-preview__layout__{}x{}",
                f32::from(size.width),
                f32::from(size.height)
            ));
            (card.size.height, last)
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
    let mut shell = shell("reader-spell-read", Seed::Empty, at(DEFAULT));
    let opened = Rc::new(Cell::new(None));
    let scroll = show_entry(
        &mut shell,
        READER,
        builtin("definitions/creatures/archmage.md"),
        "Creature",
        opened.clone(),
    );
    // The target supplies the save. There is no damage roll to preview.
    scroll_to(&mut shell, &scroll, "Detect Thoughts");
    let tile = shell.expect_unclipped("Detect Thoughts");
    crate::gui::pages::reader::tests::rest_pointer(&mut shell, tile.center());
    shell.wait(crate::gui::kit::link_card::WAIT + std::time::Duration::from_millis(50));
    shell.expect_unclipped("Link card");
    assert!(shell.shows_text("Press the name to read the spell."));
    assert!(shell.shows_text("DC 17 Wisdom"));
    shell.click("Detect Thoughts");
    assert_eq!(
        opened.take(),
        Some(builtin("definitions/spells/detect_thoughts.md").id)
    );
    let scroll = show_entry(
        &mut shell,
        READER,
        builtin("definitions/creatures/pit_fiend.md"),
        "Creature",
        opened.clone(),
    );
    let spell = builtin("definitions/spells/fireball.md").id;
    scroll_to(&mut shell, &scroll, "Hold Monster");
    shell.click("Hold Monster");
    assert_eq!(
        opened.take(),
        Some(builtin("definitions/spells/hold_monster.md").id)
    );
    scroll.set_offset(point(px(0.0), px(0.0)));
    shell.settle();
    let read = "Fireball";
    assert!(
        shell.has_target(read),
        "the name reads the spell: {:?}",
        crate::gui::kit::probe::names()
    );
    scroll_to(&mut shell, &scroll, "Fireball");
    let tile = shell.expect_unclipped("Fireball");
    crate::gui::pages::reader::tests::rest_pointer(&mut shell, tile.center());
    shell.wait(crate::gui::kit::link_card::WAIT + std::time::Duration::from_millis(50));
    shell.expect_unclipped("Link card");
    assert!(shell.shows_text("Range: 150 feet"));
    assert!(shell.shows_text("Press the name to read the spell."));
    shell.press("escape");
    let roll = shell.scroll_into_view("Preview roll Fireball");
    crate::gui::pages::reader::tests::rest_pointer(&mut shell, roll);
    shell.wait(crate::gui::kit::link_card::WAIT + std::time::Duration::from_millis(50));
    shell.expect_unclipped("Link card");
    assert!(shell.shows_text("Press to preview this roll."));
    assert_eq!(opened.get(), None);
    shell.press("escape");
    scroll_to(&mut shell, &scroll, read);
    shell.click(read);
    assert_eq!(opened.take(), Some(spell));
    shell.update(|root, window, cx| window.focus(&root.focus, cx));
    let ring = format!("{}{read}", crate::gui::kit::markdown::FOCUSED);
    for _ in 0..120 {
        shell.press("tab");
        if shell.has_target(&ring) {
            shell.press("enter");
            assert_eq!(opened.get(), Some(spell));
            return;
        }
    }
    panic!("Tab never reached {read}");
}

#[test]
fn the_end_sections_open_on_a_press() {
    let mut shell = shell("library-browse", Seed::Empty, at(DEFAULT));
    let scroll = show_entry(
        &mut shell,
        READER,
        builtin("definitions/spells/fireball.md"),
        "Spell · Level 3 · D&D 2024 · SRD 5.2.1",
        Rc::new(Cell::new(None)),
    );
    // What Splat can apply and what the DM handles.
    let support = |shell: &mut Shell| {
        shell.texts().iter().any(|(words, _)| {
            [
                "Splat applies the listed rules.",
                "Apply the rules below by hand.",
                "Read this entry for reference. Apply its rules by hand.",
                "Some rules are missing. Check the source text.",
                "Splat cannot tell which rules it applies here.",
            ]
            .contains(&words.as_str())
        })
    };
    assert!(!support(&mut shell), "the section starts closed");
    // One name for what Splat reads from the entry, as the docs name it: an end section of its
    // own, not inside File and source, and no second "Technical details".
    let key = |shell: &mut Shell| shell.has_text(|words| words.contains("dnd2024:spells/fireball"));
    assert!(!shell.has_target("Technical details"));
    scroll_to(&mut shell, &scroll, "Automatic and manual rules");
    let header = shell.expect_bounds("Automatic and manual rules", "closed header");
    let label = shell
        .text_bounds(|s| s == "Automatic and manual rules")
        .unwrap();
    let next = shell.expect_bounds("File and source", "next header");
    assert_eq!(header.size.height, crate::gui::theme::MIN_TARGET);
    assert_eq!(header.center().y, label.center().y);
    assert_eq!(next.top(), header.bottom());
    shell.click("Automatic and manual rules");
    assert_eq!(
        shell.bounds("Automatic and manual rules").unwrap().size,
        header.size
    );
    assert!(
        support(&mut shell) && !key(&mut shell),
        "Automatic and manual rules opens on its own, with File and source closed"
    );
    shell.click("Automatic and manual rules");
    assert!(!support(&mut shell), "a second press closes it");
    scroll_to(&mut shell, &scroll, "File and source");
    shell.click("File and source");
    assert!(
        key(&mut shell) && !support(&mut shell),
        "where the entry comes from does not hold what Splat applies"
    );
}

/// The words the entry column shows, one part a line (`Shell::texts`), left of `right`.
fn shown(shell: &mut Shell, right: Pixels) -> Vec<String> {
    shell
        .texts()
        .into_iter()
        .filter(|(_, bounds)| bounds.left() < right)
        .map(|(words, _)| words.replace('\u{200A}', ""))
        .collect()
}

/// The reader hides storage sections, empty sections and machine lines, and keeps what a DM
/// reads, at two window sizes; a written spell's and item's facts show once.
#[test]
fn the_reader_hides_storage_and_machine_lines() {
    let body = "## Splat data\n\nStorage only.\n\n## Empty\n\n<!-- hidden -->\n\n## Words\n\nKeep these words.\n\n## Code\n\n`Keep this code`\n";
    for window in [(960.0, 640.0), (1920.0, 1080.0)] {
        let mut shell = shell("reader-hidden", Seed::Empty, at(window));
        let words = crate::design::memo::Revised::new(()).revision();
        // A body with no entry (an unreadable file's words).
        let preview: Preview = Rc::new(move |_, _, _| {
            div()
                .size_full()
                .bg(colors().page)
                .p(L)
                .child(div().w(px(READER)).child(EntryView::of_words(
                    "plain",
                    words,
                    ("Plain", None, body),
                    Source {
                        path: "Plain.md".into(),
                        owner: "Campaign".into(),
                        folder: Some(crate::lookup::Folder::Campaign),
                    },
                    Rc::new(NoLinks),
                )))
                .into_any_element()
        });
        shell.show_preview(preview);
        let text = shown(&mut shell, px(READER + 100.0));
        for hidden in ["Splat data", "Storage only.", "Empty"] {
            assert!(!text.iter().any(|t| t == hidden), "{hidden}: {text:?}");
        }
        for kept in ["Words", "Keep these words.", "Code", "Keep this code"] {
            assert!(text.iter().any(|t| t == kept), "{kept}: {text:?}");
        }
    }
    let mut shell = shell("reader-hidden", Seed::Empty, at(DEFAULT));
    for (kind, fields) in [
        (
            "item",
            "splat_item: {category: wondrous_item, rarity: uncommon, equipment: {attunement: required}}",
        ),
        ("spell", "splat_spell: {level: 1}"),
        (
            "spell",
            "splat_spell: {level: 1, casting_time: {amount: null, unit: ''}, material: ''}",
        ),
        (
            "spell",
            "splat_spell: {level: 1, casting_time: Action, range_text: Self, components: [verbal], duration: '1 minute'}",
        ),
        (
            "item",
            "splat_item: {category: wondrous_item, rarity: uncommon}",
        ),
    ] {
        let written = splat::content::formats::fixture(
            "Fixture.md",
            &format!(
                "splat_id: 00000000-0000-0000-0000-000000000001\nsplat_kind: {kind}\nsplat_name: Rook\n{fields}\n"
            ),
            "\n# Rook\n\nKeep this effect.\n",
        )
        .expect("schema-2 fixture");
        let entry = Entry::parse("Rook.md", &written).unwrap();
        show_entry(
            &mut shell,
            READER,
            entry,
            "Fixture",
            Rc::new(Cell::new(None)),
        );
        let text = shown(&mut shell, px(READER + 100.0));
        // The `## Item` or `## Spell` table is storage: its rows show only as the facts above.
        assert!(
            !text.iter().any(|t| {
                t.contains("%% splat")
                    || ["Field", "Rarity", "School", "Level"].contains(&t.as_str())
            }),
            "{fields}: {text:?}"
        );
        assert!(
            text.iter().any(|t| t.contains("Keep this effect.")),
            "{fields}: {text:?}"
        );
        let once = |words: &str| text.iter().filter(|t| *t == words).count();
        if fields.contains("attunement: required") {
            assert_eq!(
                once("Wondrous Item, Uncommon (Requires Attunement)"),
                1,
                "{text:?}"
            );
        }
        if fields.contains("casting_time: Action") {
            use crate::gui::theme::{Type, TypeFace};
            for (fact, bare) in [
                ("Level: 1", "1"),
                ("Casting time: Action", "Action"),
                ("Range: Self", "Self"),
                ("Components: V", "V"),
                ("Duration: 1 minute", "1 minute"),
            ] {
                assert_eq!(once(fact), 1, "{fact}: {text:?}");
                assert_eq!(once(bare), 0, "a separate value repeats {fact}: {text:?}");
                let value = shell.text_bounds(|s| s == fact).unwrap();
                assert_eq!(
                    value.size.height,
                    Type::Small.line_px(),
                    "{fact} fits on one line of casting facts"
                );
            }
        }
    }
}

/// A followed entry link opens its entry by id and file in the index at the press (World,
/// Lookup and the Run use `EntryLink::place_in`): after a reload that deleted a note before it,
/// the same note; a note whose file is no longer the link's, nothing.
#[test]
fn an_entry_link_finds_its_entry_by_id_and_file() {
    use crate::lookup::ContentIndex;
    let dir = tempfile::tempdir().unwrap();
    let campaign = crate::persistence::Campaign::local(uuid::Uuid::new_v4(), "Sample", dir.path());
    for name in ["Amber Gate", "Cinder Well"] {
        crate::world::create_entry(&campaign, name, &crate::world::WorldType::LOCATION).unwrap();
    }
    let drawn = ContentIndex::load(&[], Some(&campaign)).unwrap();
    let named = |index: &ContentIndex, name: &str| {
        index
            .items
            .iter()
            .position(|item| item.entry.name == name)
            .expect(name)
    };
    let cinder = &drawn.items[named(&drawn, "Cinder Well")].entry;
    let link = super::EntryLink {
        id: cinder.id,
        path: cinder.path.clone(),
        owner: None,
    };
    let amber = &drawn.items[named(&drawn, "Amber Gate")].entry;
    std::fs::remove_file(dir.path().join(&amber.path)).unwrap();
    let now = ContentIndex::load(&[], Some(&campaign)).unwrap();
    let at = link.place_in(&now).expect("the same note");
    assert_eq!(now.items[at].entry.name, "Cinder Well");
    let moved = super::EntryLink {
        path: "Locations/Elsewhere.md".into(),
        ..link
    };
    assert_eq!(moved.place_in(&now), None, "another file opens nothing");
}

/// Check the drawn glyphs against the actual hit areas, including the
/// narrow layout that puts the value under its label.
#[test]
fn skill_names_and_bonuses_share_a_target() {
    use crate::gui::kit::markdown::GLYPHS;
    use crate::gui::theme::MIN_TARGET;
    let mut shell = shell("reader-skills", Seed::Empty, at(DEFAULT));
    for (width, file, a, b) in [
        (500., "aboleth", "History +12", "Perception +10"),
        (380., "ancient_red_dragon", "Perception +16", "Stealth +7"),
        (300., "cultist", "Deception +2", "Religion +2"),
        (220., "adult_black_dragon", "Perception +11", "Stealth +7"),
    ] {
        let [first, second] = [a, b].map(|name| name.replace(' ', "\u{a0}"));
        let words = format!("{first}, {second}");
        GLYPHS.set(Some((words.clone(), None)));
        show_entry(
            &mut shell,
            width,
            builtin(&format!("definitions/creatures/{file}.md")),
            "Creature",
            Rc::new(Cell::new(None)),
        );
        let layout = GLYPHS.take().unwrap().1.expect("the Skills paragraph, with one space after the comma and a no-break space before each bonus");
        let glyph = |i| layout.position_for_index(i).unwrap();
        for name in [first, second] {
            let start = words.find(&name).unwrap();
            let from = glyph(start);
            let to = glyph(start + name.len());
            let target = shell.expect_bounds(&name, "a skill is one roll");
            assert_eq!(from.y, to.y, "{name} stays on one line");
            assert!(target.size.width >= MIN_TARGET && target.size.height >= MIN_TARGET);
            assert!(
                (target.left() - from.x).abs() <= px(1.)
                    && (target.right() - to.x).abs() <= px(1.)
                    && (target.top() - from.y).abs() <= px(1.),
                "{name}: {target:?}, glyphs {from:?} to {to:?}"
            );
        }
    }
}

#[test]
fn reader_heading_gaps() {
    use crate::gui::theme::{HAIRLINE_WIDTH, LINE_GAP, S, XL, XS};
    let mut shell = shell("reader-gaps", Seed::Campaign, at(DEFAULT));
    let gap = |shell: &mut Shell, a: &str, b: &str| {
        let bounds = |shell: &mut Shell, name: &str| {
            shell
                .text_bounds(|s| s.starts_with(name))
                .unwrap_or_else(|| panic!("missing {name}"))
        };
        bounds(shell, b).top() - bounds(shell, a).bottom()
    };
    show_entry(
        &mut shell,
        380.,
        builtin("definitions/creatures/ancient_red_dragon.md"),
        "Creature",
        Rc::new(Cell::new(None)),
    );
    assert_eq!(gap(&mut shell, "Habitat", "Traits"), px(2.) + S + XL);
    assert_eq!(
        gap(&mut shell, "Legendary Resistance", "Actions"),
        px(2.) + XL
    );
    let under_rule = px(2.) + HAIRLINE_WIDTH + XS;
    assert_eq!(
        gap(&mut shell, "Traits", "Legendary Resistance"),
        under_rule + px(18.)
    );
    show_entry(
        &mut shell,
        READER,
        builtin("definitions/subclasses/wizard_wizard_subclass_evoker.md"),
        "Subclass",
        Rc::new(Cell::new(None)),
    );
    assert_eq!(
        gap(&mut shell, "Wizard Spell List", "Subclass features"),
        LINE_GAP + XL
    );
    assert_eq!(
        gap(&mut shell, "Subclass features", "Evocation Savant"),
        under_rule
    );
}
