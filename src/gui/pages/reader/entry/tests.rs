//! The entry views' screenshots and interaction tests, drawn in place of the page at the Library
//! reader's width, with the app's content index for links when the fixture has one.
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
    let preview: Preview = Rc::new(move |root, _, cx| {
        let source = Source {
            path: entry.path.clone(),
            owner: "Built-in".into(),
            builtin: true,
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
            .child(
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
                        EntryView::new(
                            ("entry", entry.id.as_u128() as u64),
                            entry.name.clone(),
                            Some(&entry),
                            entry.body.clone(),
                            source,
                            links,
                        )
                        .on_open(move |link, _, _| opened.set(Some(link.id)))
                        .jump_in(&column),
                    )
                    .children(also.as_ref().map(|also| {
                        EntryView::new(
                            ("also", also.id.as_u128() as u64),
                            also.name.clone(),
                            Some(also),
                            also.body.clone(),
                            Source {
                                path: also.path.clone(),
                                owner: "Built-in".into(),
                                builtin: true,
                            },
                            Rc::new(NoLinks),
                        )
                    })),
            )
            .into_any_element()
    });
    shell.update(|root, _, cx| {
        root.pages.reader.preview = Some(preview);
        cx.notify();
    });
    shell.settle();
    scroll
}

/// Scroll the column until the target `name` is wholly in the window, then settle.
fn scroll_to(shell: &mut Shell, scroll: &ScrollHandle, name: &str) {
    let height = shell.size().height;
    for _ in 0..60 {
        if shell
            .bounds(name)
            .is_some_and(|bounds| bounds.top() >= px(0.0) && bounds.bottom() <= height)
        {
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
    // The content index loads in the background.
    for _ in 0..300 {
        if shell.read(|root| root.app.lookup.index().is_some()) {
            break;
        }
        shell.wait(std::time::Duration::from_millis(100));
        // The index loads on a real thread: give it real time too, as a loaded machine needs.
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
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
    let both = show_entries(
        &mut shell,
        READER,
        (dragon.clone(), Some(aboleth)),
        "Creature · CR 14 · D&D 2024 · SRD 5.2.1",
        Rc::new(Cell::new(None)),
    );
    let rolled_for = |shell: &mut Shell, name: &str, link: &RollLink| {
        shell.read(|root| crate::rolls::plain::preview_words(&root.ctx, name, &[link]))
    };
    let check = RollLink::d20(D20::Check, 6, "Strength");
    let action = crate::rolls::plain::actions_of(&dragon.body)[0].clone();
    let skill = RollLink::d20(D20::Skill, 11, "Perception");
    // An ability's number, an action's tile and a Skills dice link, each pressed in its view.
    let skills = crate::gui::kit::probe::names()
        .into_iter()
        .find(|name| name.starts_with("Perception"))
        .expect("the Skills row")
        .to_string();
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
        // A Skills link's target covers its skill's name, at the row's start.
        shell.click_at(if at_start {
            point(bounds.left() + px(8.0), bounds.center().y)
        } else {
            bounds.center()
        });
        assert!(
            rolled_for(&mut shell, "Adult Black Dragon", link).is_some_and(|p| !p.is_empty()),
            "{link:?} was rolled for the Adult Black Dragon, the entry pressed"
        );
        assert!(
            rolled_for(&mut shell, "Aboleth", link).is_none(),
            "{link:?} is not kept under the entry built last"
        );
        // The press gave it the keyboard: another roll of the entry replaces its result, and
        // Enter rolls it again.
        let other = RollLink::d20(D20::Save, 3, "Wisdom");
        shell.update(|root, _, _| {
            crate::rolls::set_entry(&root.ctx, "Adult Black Dragon");
            crate::rolls::ask_pressed(&root.ctx, &other, false, false);
        });
        assert!(rolled_for(&mut shell, "Adult Black Dragon", link).is_none());
        shell.press("enter");
        assert!(
            rolled_for(&mut shell, "Adult Black Dragon", link).is_some(),
            "{link:?} takes the keyboard, and Enter rolls it"
        );
    }
    // A drag across a skill link or a tile rolls nothing (in a run it would roll for the
    // participant). A click after it still rolls.
    let other = RollLink::d20(D20::Save, 3, "Wisdom");
    // The link's own target (`Perception +11`), not its row's.
    let skill_name = crate::gui::kit::probe::names()
        .into_iter()
        .find(|name| name.starts_with("Perception") && !name.contains(','))
        .expect("the Perception link's target")
        .to_string();
    for (link, name) in [
        (&skill, skill_name),
        (
            &action.1.link,
            crate::rolls::link_label(&action.1.link).to_owned(),
        ),
    ] {
        shell.update(|root, _, _| {
            crate::rolls::set_entry(&root.ctx, "Adult Black Dragon");
            crate::rolls::ask_pressed(&root.ctx, &other, false, false);
        });
        scroll_to(&mut shell, &both, &name);
        let bounds = shell.bounds(&name).expect("the target's place");
        let y = bounds.top() + px(10.0);
        shell.drag(
            point(bounds.left() + px(3.0), y),
            point(bounds.right() - px(3.0), y),
        );
        assert!(
            rolled_for(&mut shell, "Adult Black Dragon", link).is_none(),
            "a drag across {name:?} rolls nothing"
        );
        // A press that goes away and comes back to where it went down is no click either.
        let start = point(bounds.left() + px(3.0), y);
        shell.hold_and_move(start, point(start.x + px(40.0), y));
        shell.mouse(
            crate::gui::harness::MouseInput::Move,
            start,
            Default::default(),
        );
        shell.release(start);
        assert!(
            rolled_for(&mut shell, "Adult Black Dragon", link).is_none(),
            "a press out and back on {name:?} rolls nothing"
        );
        // A double click is one click: it rolls once.
        let asks = crate::rolls::ASKS.with(std::cell::Cell::get);
        shell.double_click_at(start);
        assert_eq!(
            crate::rolls::ASKS.with(std::cell::Cell::get),
            asks + 1,
            "a double click on {name:?} rolls exactly once"
        );
        shell.update(|root, _, _| {
            crate::rolls::set_entry(&root.ctx, "Adult Black Dragon");
            crate::rolls::ask_pressed(&root.ctx, &other, false, false);
        });
        shell.click_at(start);
        assert!(
            rolled_for(&mut shell, "Adult Black Dragon", link).is_some(),
            "a click on {name:?} still rolls"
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
    shell.update(|root, _, cx| {
        let ctx = &root.ctx;
        crate::rolls::set_roller(ctx, Some(0));
        crate::rolls::set_armed(
            ctx,
            Some(crate::rolls::ArmedView {
                link: armed,
                occurrence: None,
                status: "Click a target. Escape stops.".into(),
                reserve: String::new(),
                actions: vec![("Stop", crate::rolls::ArmedAction::Stop)],
            }),
        );
        cx.notify();
    });
    shell.settle();
    scroll_to(&mut shell, &scroll, "Stop");
    assert!(
        shell.bounds("Stop").is_some(),
        "the armed action's follow-up shows under its tiles: {:?}",
        crate::gui::kit::probe::names()
    );
    shell.capture("reader-armed-tile__01-armed-action-in-a-run__1200x800");
    shell.click("Stop");
    assert_eq!(
        shell.read(|root| crate::rolls::take_armed_action(&root.ctx)),
        Some(crate::rolls::ArmedAction::Stop),
        "Stop goes to the run"
    );
    // Tab from the top through the stat block: each control that takes the keyboard (ability
    // numbers, the Skills links, the action tiles) comes into the column's view.
    shell.update(|root, _, cx| {
        crate::rolls::set_armed(&root.ctx, None);
        crate::rolls::set_roller(&root.ctx, None);
        cx.notify();
    });
    shell.update(|root, window, cx| window.focus(&root.focus, cx));
    scroll.set_offset(point(px(0.0), px(0.0)));
    shell.settle();
    let column = scroll.bounds();
    let mut reached = Vec::new();
    for _ in 0..90 {
        shell.press("tab");
        let focused = crate::gui::kit::probe::names()
            .into_iter()
            .find(|name| name.starts_with(crate::gui::kit::markdown::FOCUSED));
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
        .read(|root| root.app.lookup.index())
        .expect("the campaign's content index loads");
    let wizard = builtin("definitions/classes/wizard.md");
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
        let focused = crate::gui::kit::probe::names()
            .into_iter()
            .find(|focused| focused.starts_with(crate::gui::kit::markdown::FOCUSED));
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
    assert!(
        shell.bounds("What Splat applies").is_none(),
        "the section starts closed"
    );
    scroll_to(&mut shell, &scroll, "Source and identifiers");
    shell.click("Source and identifiers");
    assert!(
        shell.bounds("What Splat applies").is_some(),
        "the open section shows what is inside it"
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
/// reads, at two window sizes; a written spell's and item's facts show once (egui's
/// `iter_two_reader_hides_reserved_and_empty_sections_but_keeps_readable_content` and
/// `written_spell_and_item_readers_hide_tables_and_machine_lines`).
#[test]
fn the_reader_hides_storage_and_machine_lines() {
    let body = "## Splat data\n\nStorage only.\n\n## Empty\n\n<!-- hidden -->\n\n## Words\n\nKeep these words.\n\n## Code\n\n`Keep this code`\n";
    for window in [(960.0, 640.0), (1920.0, 1080.0)] {
        let mut shell = shell("reader-hidden", Seed::Empty, at(window));
        // A body with no entry (an unreadable file's words), as egui drew it.
        let preview: Preview = Rc::new(move |_, _, _| {
            div()
                .size_full()
                .bg(colors().page)
                .p(L)
                .child(div().w(px(READER)).child(EntryView::new(
                    "plain",
                    "Plain",
                    None,
                    body.to_owned(),
                    Source {
                        path: "Plain.md".into(),
                        owner: "Campaign".into(),
                        builtin: false,
                    },
                    Rc::new(NoLinks),
                )))
                .into_any_element()
        });
        shell.update(|root, _, cx| {
            root.pages.reader.preview = Some(preview);
            cx.notify();
        });
        shell.settle();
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
            for fact in ["Self", "V", "1 minute", "Action"] {
                assert_eq!(once(fact), 1, "{fact}: {text:?}");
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
    let campaign = crate::persistence::Campaign {
        id: uuid::Uuid::new_v4(),
        name: "Sample".into(),
        path: dir.path().into(),
        dndbeyond_campaign_id: None,
        dndbeyond_campaign_name: None,
    };
    for name in ["Amber Gate", "Cinder Well"] {
        crate::world::create_entry(&campaign, name, "location").unwrap();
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
