//! `Pin to DM screen`: the map of places, from any page.
use super::super::arrange;
use super::super::placement::{Outcome, Side, Zone, best, outcome, zones};
use super::super::viewport::{Drawn, Scene};
use super::*;
use crate::screen::{Place, Rect, Section, Target};
use serde_json::{Value, json};

const FILE: &str = r#"{"version":2,"grids":[{"id":"table","name":"Table","tiles":[
    {"id":"left","col":0,"row":0,"cols":6,"rows":6,"tabs":[{"id":"party","kind":"party"}]},
    {"id":"right","col":6,"row":0,"cols":6,"rows":6,"tabs":[{"id":"due","kind":"due"},{"id":"run","kind":"run"}]},
    {"id":"lower","col":0,"row":6,"cols":6,"rows":3,"tabs":[{"id":"fight","kind":"run"},{"id":"other","kind":"party"}]}
]},{"id":"other","name":"Table","tiles":[]}]}"#;

fn open(shell: &mut Shell, target: Target, heading: &str) {
    let heading = heading.into();
    let kind = Kind::Section(Section { target, heading });
    shell.update(|root, window, cx| super::super::placement::open(root, kind, window, cx));
    shell.settle();
}

fn market(shell: &mut Shell) {
    open(shell, Target::ThisSession, "Market");
}

fn says(shell: &mut Shell, start: &str) -> bool {
    shell.has_text(|text| text.starts_with(start))
}

#[test]
fn the_map_adds_a_tab_a_tile_or_a_split() {
    let mut shell = playing_screen("map", crate::gui::WINDOW_MIN_SIZE, FILE);
    let file = shell.screen_file();
    market(&mut shell);
    shell.expect_unclipped("Pin here");
    shell.click("id:pin-grid");
    shell.press("down enter");
    shell.expect_unclipped("2 · Table");
    shell.press("escape");
    market(&mut shell);
    shell.press("home right");
    shell.capture("screen-map__01-split__960x640");
    shell.press("enter");
    assert_eq!(
        place_of(&mut shell, "left").unwrap().span.cols,
        3,
        "a split"
    );
    let undo = undo_named(&mut shell, "Undo add");
    shell.click(&undo);
    file.expect_bytes(FILE.as_bytes(), "both tiles go back");
    market(&mut shell);
    shell.click("Add tab to Due +1");
    assert!(says(&mut shell, "New tab in Due"));
    shell.press("enter");
    let pinned = file.read().unwrap();
    market(&mut shell);
    shell.press("enter");
    file.expect_bytes(&pinned, "the same section is not pinned twice");
    open(&mut shell, Target::Note("Other.md".into()), "Market");
    shell.expect_target("Pin here", "another note may have that heading");
    shell.press("escape");
    let undo = undo_named(&mut shell, "Undo add");
    shell.click(&undo);
    file.expect_bytes(FILE.as_bytes(), "Undo gives the exact bytes back");

    // The file changes under the open map.
    shell.click("Arrange");
    market(&mut shell);
    let outside = FILE.replace("Table", "Elsewhere");
    write_screen(&mut shell, &outside);
    shell.press("right enter");
    file.expect_bytes(outside.as_bytes(), "an old map places nothing");
    shell.click("Refresh map");
    shell.press("escape");
    shell.click("Tile actions for “Party”");
    shell.click("Swap with “Due +1”");
    assert_eq!(place_of(&mut shell, "left").unwrap().col, 6);
    shell.press("ctrl-z");
    file.expect_bytes(outside.as_bytes(), "Undo of a swap");
}

/// From Lookup and from a session's outline. The heading is checked in the file at the press.
#[test]
fn a_pin_checks_its_heading_when_it_is_placed() {
    let mut shell = world_at("screen-pin-section", SIZES[1]);
    playing(&mut shell);
    shell.expect_index();
    write_screen(&mut shell, LOOKUP_GRIDS);
    let file = shell.screen_file();
    let note = shell.campaign().path.join("Keep.md");
    let words = "# Keep\n\n## Vault\n\nThe vault is under the keep.\n";
    fs::write(&note, words).unwrap();
    shell.reload_index(None);
    shell.press("ctrl-k");
    shell.type_text("Vault");
    shell.click("Pin section…");
    let before = file.read().unwrap();
    for changed in [
        format!("{words}\n## Vault\n\nAnother.\n"),
        words.replace("Vault", "Cellar"),
    ] {
        fs::write(&note, changed).unwrap();
        shell.press("enter");
        file.expect_bytes(&before, "a heading that is twice or gone");
    }
    shell.expect_painted("This heading is gone. Choose another section.", "why");
    fs::write(&note, words).unwrap();
    shell.click("Try again");
    shell.expect_painted("The vault is under the keep.", "the pin shows the section");

    // A heading that only the draft has.
    crate::gui::pages::sessions::tests::new_session_on_page(&mut shell, "The keep");
    let session = session_file(&mut shell);
    let saved = fs::read(&session).unwrap();
    shell.update_and_notify(|root| {
        root.app
            .sessions
            .gv_note_set("## Ramparts\n\nTwo guards.\n")
    });
    shell.choose_menu("Left panel view", "Outline");
    shell.click_through(&["Ramparts", "id:outline-pin"]);
    shell.press("enter");
    assert!(file.read_to_string().unwrap().contains("Ramparts"));
    assert_eq!(fs::read(&session).unwrap(), saved, "a pin saves no note");
}

/// An entry that has a tab already: the map selects it, and the first pin keeps its Undo.
#[test]
fn an_entry_that_is_pinned_is_selected() {
    let mut shell = world_at("screen-pin-existing", SIZES[1]);
    playing(&mut shell);
    shell.expect_index();
    const TILES: &str = r#"{"version":2,"grids":[{"id":"table","name":"Table","tiles":[
        {"id":"look","col":0,"row":0,"cols":6,"rows":8,"tabs":[{"id":"lookup","kind":"lookup"}]},
        {"id":"other","col":6,"row":0,"cols":6,"rows":8,"tabs":[{"id":"due","kind":"due"}]}]}]}"#;
    write_screen(&mut shell, TILES);
    let file = shell.screen_file();
    shell.press("ctrl-k");
    shell.type_text("Verori");
    let to = tile(&mut shell, "Due").center();
    let pin = shell.scroll_into_view("Pin to DM screen");
    shell.drag(pin, to);
    shell.settle();
    shell.expect_tab_of("other", "Verori", "a drop on a tile adds a tab");
    let held = file.read().unwrap();
    let undo = undo_named(&mut shell, "Undo pin");
    shell.click("tab Due");
    let verori = shell.read_app(|app| app.lookup.current_id().unwrap());
    shell.show_page(Page::Library);
    shell.update_app(|app| app.lookup.open_id(verori));
    shell.scroll_into_view("Pin to DM screen");
    shell.click_through(&["Pin to DM screen", "Select existing tab in Due +1"]);
    shell.capture("screen-pin-existing__01-existing__1920x1080");
    shell.press("enter");
    shell.expect_painted("Selected “Verori” in Table, with “Due”.", "the answer");
    assert_eq!(shell.page(), Page::Library);
    file.expect_bytes(&held, "nothing is written");
    shell.show_page(Page::Screen);
    shell.expect_tab_of("other", "Verori", "it is in front");
    shell.click(&undo);
    file.expect_bytes(TILES.as_bytes(), "the pin's own Undo");
}

/// Two pages of tiles, one over the other: a grid that scrolls at the least window.
pub(super) const TALL: &str = r#"{"version":2,"grids":[{"id":"table","name":"Table","tiles":[
    {"id":"fights","col":0,"row":0,"cols":6,"rows":8,"tabs":[{"id":"view","kind":"encounters"}]},
    {"id":"party","col":6,"row":0,"cols":6,"rows":8,"tabs":[{"id":"view","kind":"party"}]},
    {"id":"clues","col":0,"row":8,"cols":6,"rows":7,"tabs":[{"id":"view","kind":"section","heading":"Clues"}]},
    {"id":"names","col":6,"row":8,"cols":6,"rows":7,"tabs":[{"id":"view","kind":"section","heading":"Names"}]}
]}]}"#;

/// Only what the DM watches during play, each at its usual size.
const WATCHED: &str = r#"{"version":2,"grids":[{"id":"table","name":"Table","tiles":[
    {"id":"party","col":0,"row":0,"cols":4,"rows":3,"tabs":[{"id":"view","kind":"party"}]},
    {"id":"scene","col":4,"row":0,"cols":4,"rows":7,"tabs":[{"id":"view","kind":"current-scene"}]},
    {"id":"lookup","col":8,"row":0,"cols":4,"rows":7,"tabs":[{"id":"view","kind":"lookup"}]},
    {"id":"fight","col":0,"row":3,"cols":4,"rows":4,"tabs":[{"id":"view","kind":"run"}]}]}]}"#;

/// The tiles that the DM sees, each with its shown tab, and if the grid scrolls. A tile is in view
/// whole. In a grid that scrolls, its title is.
pub(super) fn in_view(shell: &mut Shell) -> (Vec<(String, String)>, bool) {
    let (tiles, area, scrolls) = shell.update(|root, _, _| {
        let Some(View::Grid(shown)) = super::super::view(root) else {
            panic!("a grid")
        };
        let scroll = &root.pages.screen.grid("table").scroll;
        let (area, scrolls) = (scroll.bounds(), scroll.max_offset().y > px(0.5));
        let tiles = shown.grid.tiles.iter().map(|tile| {
            let tab = super::super::selected(root, &shown.key(&tile.id), tile);
            (tile.id.clone(), tab.expect("a tab").id.clone())
        });
        (Vec::from_iter(tiles), area, scrolls)
    });
    let tiles = tiles.into_iter().filter(|(tile, _)| {
        let mut at = tile_box(shell, tile);
        if scrolls {
            at.size.height = MIN_TARGET;
        }
        area.contains(&at.origin) && at.right() <= area.right() && at.bottom() <= area.bottom()
    });
    (tiles.collect(), scrolls)
}

/// The place that Pin and Add tile choose, in each layout and window. Each tile that the DM saw
/// stays in view with the tab it showed, and the new one is there with them.
#[test]
fn a_new_tile_is_seen_and_puts_nothing_out_of_view() {
    type At = (u16, u32, u16, u32);
    let (least, usual) = (crate::gui::WINDOW_MIN_SIZE, crate::gui::WINDOW_SIZE);
    let full = WATCHED.replace("\"rows\":3", "\"rows\":4");
    let full = full.replace(
        "\"row\":3,\"cols\":4,\"rows\":4",
        "\"row\":4,\"cols\":4,\"rows\":3",
    );
    let (full, watched, tall, gap) = (Some(&*full), Some(WATCHED), Some(TALL), Some(TWO_GRIDS));
    // The starter, with its log as a file can name it. The editor finds it by this name too.
    let named = layout(&[
        tile_of("party", (0, 0, 4, 3), &["party"]),
        tile_of("scene", (4, 0, 4, 3), &["current-scene"]),
        tile_of("log", (4, 3, 4, 4), &["# What Happened", "rolls"]),
        tile_of("fights", (0, 3, 4, 4), &["encounters"]),
        tile_of("lookup", (8, 0, 4, 7), &["lookup"]),
    ]);
    // Two short tiles over a tall one: a part of the tall one is taller than the view.
    let over = layout(&[
        tile_of("party", (0, 0, 4, 2), &["party"]),
        tile_of("rolls", (4, 0, 4, 2), &["rolls"]),
        tile_of("fights", (0, 2, 8, 8), &["encounters"]),
        tile_of("lookup", (8, 0, 4, 10), &["lookup"]),
    ]);
    // Scrolled to the party, with free room beside it.
    let middle = layout(&[
        tile_of("party", (0, 4, 4, 3), &["party"]),
        tile_of("fight", (0, 7, 4, 2), &["run"]),
        tile_of("lookup", (8, 0, 4, 9), &["lookup"]),
    ]);
    let (named, over, middle) = (Some(&*named), Some(&*over), Some(&*middle));
    // In the starter: beside the list of fights, beside the log, then a tab on the first pin.
    let beside: &[At] = &[(0, 5, 4, 2), (4, 5, 4, 2), (0, 5, 4, 2)];
    let below: &[At] = &[(0, 7, 4, 5), (4, 7, 4, 5)];
    // The pins, then `Due` from Add tile: free room, a part of a tile, height from each tile, or
    // a tab on the list of fights when no more rows fit.
    let cases: [(&str, Option<&str>, _, &[At], At); 15] = [
        ("minimum", None, least, beside, (0, 3, 4, 2)),
        ("narrow", None, SIZES[0], beside, (0, 7, 3, 2)),
        ("compact", None, usual, beside, (0, 7, 3, 2)),
        ("desktop", None, SIZES[1], beside, (0, 7, 3, 2)),
        ("tall", None, (1920., 2160.), below, (8, 7, 3, 3)),
        ("full_4k", None, (3840., 2160.), below, (8, 7, 3, 3)),
        ("fight", None, usual, beside, (0, 7, 3, 2)),
        ("gap", gap, usual, &[(8, 0, 4, 5)], (5, 2, 3, 3)),
        ("watched", watched, SIZES[1], &[(0, 5, 4, 2)], (0, 7, 3, 2)),
        ("full", full, usual, &[(0, 7, 4, 2)], (4, 7, 3, 2)),
        ("scrolled", tall, least, &[(0, 8, 6, 3)], (6, 8, 6, 3)),
        ("chosen", tall, least, &[(3, 0, 3, 8)], (9, 0, 3, 8)),
        ("named", named, usual, beside, (0, 7, 3, 2)),
        ("over", over, least, &[(4, 0, 4, 2)], (4, 2, 4, 8)),
        ("middle", middle, least, &[(4, 4, 4, 4)], (4, 6, 4, 2)),
    ];
    let mut pins = Vec::new();
    for (name, file, size, places, due) in cases {
        let mut shell = at(&format!("screen-in-view-{name}"), size);
        harbour(&mut shell);
        if let Some(file) = file {
            write_screen(&mut shell, file);
        }
        match name {
            "scrolled" => shell.press("alt-3"),
            "chosen" | "over" => shell.update_app(|app| app.screen_kept.row_height = Some(112)),
            "middle" => shell.update_and_notify(|root| {
                root.app.screen_kept.row_height = Some(112);
                let to = gpui::point(px(0.), px(-512.));
                root.pages.screen.grid("table").scroll.set_offset(to);
            }),
            // The strip of a fight takes room too.
            "fight" | "watched" | "full" => playing(&mut shell),
            _ => {}
        }
        let look = |shell: &mut Shell, how: &str| {
            let (tiles, scrolls) = in_view(shell);
            let long = [tall, over, middle].contains(&file);
            assert_eq!(scrolls, long, "{name}, {how}: a scroll bar");
            tiles
        };
        let check = |shell: &mut Shell, before: &[(String, String)], place, words: &str| {
            let now = look(shell, words);
            let new: Vec<_> = now.iter().filter(|tile| !before.contains(tile)).collect();
            let [(new, _)] = &new[..] else {
                panic!("{name}, {words}: one new tab in view, not {new:?}")
            };
            let at = place_of(shell, new).unwrap();
            let at = (at.col, at.row, at.span.cols, at.span.rows);
            assert_eq!(at, place, "{name}, {words}");
            let others = |all: &[(String, String)]| {
                let others = all.iter().filter(|(tile, _)| tile != new);
                Vec::from_iter(others.cloned())
            };
            assert_eq!(others(&now), others(before), "{name}, {words}: the others");
            shell.expect_tile_focus(new, words);
            shell.expect_tile_text(new, words, name);
            now
        };
        let start = look(&mut shell, "the start");
        assert!(start.len() > 1, "{name}: {start:?}");
        shell.click("Arrange");
        shell.click_through(&["Add tile", "Section", "What happened", "Done"]);
        // `Done` does not move the view, so the part of the tall tile can have it.
        let added = if file == over { due } else { places[0] };
        check(&mut shell, &start, added, "The ferryman");
        shell.click("Undo add “What happened”");
        let mut before = look(&mut shell, "Undo");
        assert_eq!(before, start, "{name}: Undo");
        for (at, place) in places.iter().enumerate() {
            open(&mut shell, Target::ThisSession, &format!("Market {at}"));
            shell.press("enter");
            let words = format!("No “Market {at}” heading");
            before = check(&mut shell, &before, *place, &words);
        }
        let pin = focused_tile(&mut shell).expect("the pin");
        pins.push(tile_box(&mut shell, &pin).size);
        shell.click_through(&["Arrange", "Add tile", "Due", "Done"]);
        check(&mut shell, &before, due, "Nothing is due.");
        let (width, height) = size;
        shell.capture(&format!("screen-in-view__{name}__{width}x{height}"));
    }
    let [minimum, narrow, compact, desktop, tall, full_4k, ..] = pins[..] else {
        unreachable!()
    };
    assert!(minimum.height < narrow.height && compact.height < desktop.height);
    assert!(compact.width < desktop.width && desktop.height < tall.height);
    assert!(tall.width < full_4k.width);
}

/// A tile at (column, row, columns, rows). A tab is a kind, or `# ` and the heading of a section.
fn tile_of(id: &str, (col, row, cols, rows): (u32, u32, u32, u32), tabs: &[&str]) -> Value {
    let tabs = tabs.iter().enumerate().map(|(at, tab)| {
        let id = format!("tab{at}");
        match tab.strip_prefix("# ") {
            Some(heading) => json!({"id": id, "kind": "section", "heading": heading}),
            None => json!({"id": id, "kind": tab}),
        }
    });
    let tabs: Vec<_> = tabs.collect();
    json!({"id": id, "col": col, "row": row, "cols": cols, "rows": rows, "tabs": tabs})
}

fn layout(tiles: &[Value]) -> String {
    let grid = json!({"id": "table", "name": "Table", "tiles": tiles});
    json!({"version": 2, "grids": [grid]}).to_string()
}

/// Cut an area of 12 columns in parts. Most of them get a tile, with one tab or two.
fn random_layout(random: &mut impl FnMut(u32) -> u32) -> String {
    let kinds = [
        "party",
        "encounters",
        "run",
        "due",
        "rolls",
        "quick-actions",
        "current-scene",
        "# What Happened",
        "# Clues",
        "# Names",
    ];
    let (mut parts, mut tiles) = (vec![(0, 0, 12, 4 + random(14))], Vec::new());
    let mut lookup = random(2) == 0;
    while let Some((col, row, cols, rows)) = parts.pop() {
        let whole = tiles.is_empty() && parts.is_empty();
        match random(5) {
            0 | 1 if cols >= 6 => {
                let left = 3 + random(cols - 5);
                parts.push((col, row, left, rows));
                parts.push((col + left, row, cols - left, rows));
            }
            2 if rows >= 4 => {
                let top = 2 + random(rows - 3);
                parts.push((col, row, cols, top));
                parts.push((col, row + top, cols, rows - top));
            }
            3 if !whole => {}
            _ => {
                let mut tabs = vec![kinds[random(10) as usize]];
                if lookup && cols >= 4 && rows >= 6 {
                    (lookup, tabs[0]) = (false, "lookup");
                }
                if random(4) == 0 {
                    tabs.push(kinds[random(10) as usize]);
                }
                let id = format!("tile{}", tiles.len());
                tiles.push(tile_of(&id, (col, row, cols, rows), &tabs));
            }
        }
    }
    layout(&tiles)
}

/// The result that the app expects of a new tab in place `at`, or in the one that it chooses. No
/// other place, and no free cells of the grid, hide less: a covered tile that the DM watches, then
/// the titles that go and a covered tab that is no pin.
fn expected(shell: &mut Shell, kind: &Kind, at: Option<u32>) -> (usize, Outcome) {
    shell.update(|root, window, cx| {
        let grid = root.app.screen.screen().unwrap().grid("table").unwrap();
        let scene = Scene::of(root, grid, window, cx);
        let (zones, kind) = (zones(&scene, Some(kind)), Some(kind));
        let titles = |drawn: &Drawn| {
            let (width, height) = drawn.view;
            let tiles = drawn.tiles.iter().filter(move |(_, Rect { x, y, .. })| {
                *x > -1. && x + 24. < width && *y > -1. && y + 27. < height
            });
            tiles.map(|(id, _)| id.clone()).collect::<Vec<_>>()
        };
        let before = titles(&scene.now);
        let is_pin = |kind: &Kind| match kind {
            Kind::Section(section) => section.heading != "What Happened",
            _ => false,
        };
        let hides = |zone: &Zone| {
            let result = outcome(&scene, zone, kind)?;
            let after = titles(&result.after);
            let gone = before.iter().chain([&result.tile]);
            let gone = gone.filter(|id| !after.contains(id)).count();
            let tile = grid.tile(&result.tile).filter(|_| zone.side == Side::Tab);
            let watched = tile.is_some_and(|tile| {
                tile.tabs.iter().any(|tab| match &tab.kind {
                    Kind::Party | Kind::CurrentScene | Kind::Run | Kind::Lookup => true,
                    Kind::Section(section) => section.heading == "What Happened",
                    _ => false,
                })
            });
            let front = tile.and_then(|tile| scene.front(tile));
            let covers = front.is_some_and(|front| !is_pin(front) || !kind.is_some_and(is_pin));
            Some((watched, gone + usize::from(covers)))
        };
        let chosen = best(&scene, &zones, kind);
        let cells = (0..=grid.end_row()).flat_map(|row| (0..12).map(move |col| (col, row)));
        let least = kind.map(|kind| kind.spec().least).expect("a kind");
        let free = cells.filter_map(|(col, row)| Place::new(col, row, least));
        let free = free.filter(|place| grid.is_free(*place, None));
        let all = zones.iter().cloned().chain(free.map(Zone::free));
        let hidden = hides(&zones[chosen]).expect("a place for it");
        for zone in all {
            let less = hides(&zone).is_some_and(|other| other < hidden);
            assert!(
                !less,
                "{hidden:?} of {:?}, not {:?}",
                zones[chosen].place, zone.place
            );
        }
        // Lookup opens beside the page when a tab covers it. That place is never chosen.
        let covers_lookup = |at: usize| {
            let zone = &zones[at];
            let tile = outcome(&scene, zone, kind).and_then(|result| grid.tile(&result.tile));
            zone.side == Side::Tab && tile.is_some_and(crate::screen::Tile::has_lookup)
        };
        let at = at.map(|at| at as usize % zones.len());
        let at = at.filter(|at| !covers_lookup(*at)).unwrap_or(chosen);
        let result = outcome(&scene, &zones[at], kind).expect("a place for it");
        assert!(titles(&result.after).contains(&result.tile), "its title");
        (at, result)
    })
}

/// The page draws each tile where the outcome has it.
#[track_caller]
fn draws(shell: &mut Shell, result: &Outcome, before: &[String], why: &str) {
    let view = shell.update(|root, _, _| root.pages.screen.grid("table").scroll.bounds());
    let ids = ids_of(shell);
    let near = |a: Pixels, b: f32| (f32::from(a) - b).abs() <= 1.;
    let (width, height) = result.after.view;
    let sizes = (view.size.width, view.size.height);
    assert!(
        near(sizes.0, width) && near(sizes.1, height),
        "{why}: the view {sizes:?}, not {:?}",
        result.after.view
    );
    assert_eq!(ids.len(), result.after.tiles.len(), "{why}");
    for (id, rect) in &result.after.tiles {
        let id = ids.iter().find(|other| match before.contains(id) {
            true => *other == id,
            false => !before.contains(other),
        });
        let at = tile_box(shell, id.expect("the tile"));
        let same = near(at.left() - view.left(), rect.x)
            && near(at.top() - view.top(), rect.y)
            && near(at.size.width, rect.width)
            && near(at.size.height, rect.height);
        assert!(same, "{why}: {id:?} in {view:?} is at {at:?}, not {rect:?}");
    }
}

fn ids_of(shell: &mut Shell) -> Vec<String> {
    shell.read_app(|app| {
        let tiles = &app.screen.screen().unwrap().grids[0].tiles;
        tiles.iter().map(|tile| tile.id.clone()).collect()
    })
}

/// The place of a new tab is chosen by its result. The result is what the page then draws.
#[test]
fn the_expected_result_of_a_place_is_what_the_page_draws() {
    let mut seed = 0x5eed_u32;
    let mut random = |below: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed % below
    };
    for (name, size) in [
        ("least", crate::gui::WINDOW_MIN_SIZE),
        ("usual", crate::gui::WINDOW_SIZE),
        ("wide", SIZES[1]),
    ] {
        let mut shell = at(&format!("screen-expected-{name}"), size);
        harbour(&mut shell);
        for count in 0..16 {
            let file = random_layout(&mut random);
            write_screen(&mut shell, &file);
            // Beside a panel in the least window, a result wraps and takes a line more.
            if name != "least" && random(3) == 0 {
                shell.press("ctrl-k");
            }
            let height = (random(3) == 0).then(|| 48 + 4 * random(19) as u16);
            let mut steps = |most| px(-120. * random(most) as f32);
            let from = gpui::point(steps(3), steps(6));
            let tracker = random(3) == 0;
            shell.update_and_notify(|root| {
                root.app.trackers.acts.clear();
                if tracker {
                    root.app.trackers.acts.say("torch", "The torch is out.");
                }
                root.app.screen_kept.row_height = height;
                root.pages.screen.grid("table").scroll.set_offset(from);
            });
            shell.settle();
            let why = |act: &str| format!("{name} {count}, {act}, {height:?}, {from:?}: {file}");
            for (heading, zone) in [("Market", None), ("Harbour", Some(random(40)))] {
                let kind = Kind::Section(Section {
                    target: Target::ThisSession,
                    heading: heading.to_owned(),
                });
                let before = ids_of(&mut shell);
                let (at, result) = expected(&mut shell, &kind, zone);
                open(&mut shell, Target::ThisSession, heading);
                // The first pin goes where the map has it.
                if zone.is_some() {
                    shell.update(|root, _, _| {
                        root.pages.screen.placement.as_mut().unwrap().at = at;
                    });
                }
                shell.press("enter");
                draws(&mut shell, &result, &before, &why(heading));
            }
            shell.click("Arrange");
            shell.update_and_notify(|root| {
                root.pages
                    .screen
                    .grid("table")
                    .scroll
                    .set_offset(Default::default());
            });
            let before = ids_of(&mut shell);
            // A tile for the Lookup in the panel closes the panel: the page then gets wider.
            let kind = match shell.read_app(|app| app.lookup.place()) {
                crate::lookup::Place::Closed => Kind::Lookup,
                _ => Kind::Rolls,
            };
            let (_, result) = expected(&mut shell, &kind, None);
            shell.update(|root, window, cx| {
                arrange::add(root, "table", Some(kind), window, cx);
            });
            shell.settle();
            shell.click("Done");
            draws(&mut shell, &result, &before, &why("Add tile"));
            if shell.has_target("Add Current section tile") {
                let before = ids_of(&mut shell);
                let (_, result) = expected(&mut shell, &Kind::CurrentScene, None);
                shell.click("Add Current section tile");
                draws(&mut shell, &result, &before, &why("the band"));
            }
        }
    }
}
