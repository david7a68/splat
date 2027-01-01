//! The canvas in World and beside a session note, one workflow for each feature.
use crate::canvas::{Board, Card};
use crate::fixtures::Seed;
use crate::gui::harness::{MouseInput, Shell, layout, pointer};
use crate::gui::kit::probe::{self, Query, whole_targets, whole_targets_where};
use crate::gui::pages::sessions::tests::{
    new_session, new_session_on_page, note_words, session_file,
};
use crate::gui::theme::{
    Density, FOCUS_WIDTH, HAIRLINE_WIDTH, S, SCROLL_BAR_WIDTH, Type, TypeFace, XS,
};
use crate::lookup::card::Destination;
use crate::requests::Ask;
use crate::world::files::{Note, Rename};
use gpui::{point, px};
use serde_json::json;
use splat::character::stable_id;
use splat_campaign::file_batch::outside;
use std::fs;
use std::time::Duration;

const BOARD: &str = "Canvases/Low water.canvas";
const MARA: &str = "Notes/Mara Venn.md";
const REACH: &str = "Notes/Fallow Reach.md";
const DRAFT: &str = "## Before the vote\n\nAsk the ferryman about Mara";
const SECOND: Duration = Duration::from_secs(1);

/// An existing campaign canvas. Some cards need a wider or taller window to come into view.
pub(crate) fn low_water(shell: &mut Shell) {
    let cards = [
        ("mara", "Mara Venn", 0, 0, "npc"),
        ("reach", "Fallow Reach", 312, 0, "location"),
        ("vote", "The council vote", 624, 0, "storyline"),
        ("guild", "Iron Factors", 0, 312, "faction"),
        ("quay", "Old quay", 312, 312, "location"),
        ("ledger", "The missing cargo", 624, 312, "lore"),
        ("ferry", "Ferry timetable", 0, 624, "lore"),
        ("witness", "Nell", 0, 936, "npc"),
        ("toll", "Bridge toll", 1248, 0, "lore"),
    ];
    let cards = cards.map(|(id, name, x, y, kind)| {
        let file = format!("Notes/{name}.md");
        let note = stable_id(&file);
        let fields = match id {
            "mara" => "splat_in: '[[Old quay]]'\nsplat_home: '[[Fallow Reach]]'\n",
            _ => "",
        };
        let words = format!(
            "---\nsplat_schema: 2\nsplat_id: {note}\nsplat_kind: world\nsplat_name: {name}\n\
             splat_type: {kind}\n{fields}---\n\nThe tide turned for {name}.\n"
        );
        write(shell, &file, &words);
        json!({"id": id, "type": "file", "file": file, "splatNoteId": note,
               "x": x, "y": y, "width": 276, "height": 280})
    });
    let edge = json!({"id": "trip", "fromNode": "mara", "toNode": "reach", "label": "Goes home?"});
    let board = json!({"nodes": cards, "edges": [edge]});
    write(shell, BOARD, &board.to_string());
    shell.reload_index(Some(stable_id(MARA)));
}

/// `Low water` open in World.
fn world(name: &str, width: f32, height: f32) -> Shell {
    let mut shell = Shell::sized(name, Seed::Campaign, width, height);
    low_water(&mut shell);
    shell.click_through(&["World", "Canvases"]);
    shell
}

fn read(shell: &mut Shell, file: &str) -> String {
    fs::read_to_string(shell.campaign().path.join(file)).unwrap()
}

fn write(shell: &mut Shell, file: &str, words: &str) {
    let path = shell.campaign().path.join(file);
    outside::create(path, words).unwrap();
}

/// Another program changes the canvas, and Splat has not read it when the DM acts next.
fn write_unseen(shell: &mut Shell, words: &str) {
    shell.update_and_notify(|root| root.pages.canvas.follow.hold());
    write(shell, BOARD, words);
}

/// Sync another campaign into the folder, then remove just that file.
fn take_folder(shell: &mut Shell, folder: &str) -> impl FnOnce() + use<> {
    let campaign = shell.campaign();
    let file = format!("{folder}/Game.md");
    let manifest =
        read(shell, "Campaign.md").replace(&campaign.id.to_string(), &stable_id(&file).to_string());
    write(shell, &file, &manifest);
    move || {
        splat_campaign::file_batch::remove_read(&campaign.path.join(file), manifest.as_bytes())
            .unwrap();
    }
}

fn board(shell: &mut Shell) -> Board {
    Board::open(shell.campaign().place(), "Low water").unwrap()
}

/// The file, the position and the note of the card added last.
fn last_card(shell: &mut Shell) -> (String, (i32, i32), String) {
    let board = board(shell);
    let card = board.cards().last().unwrap();
    let words = read(shell, &card.file);
    (card.file.clone(), (card.x, card.y), words)
}

fn selected(shell: &mut Shell) -> Option<String> {
    shell.read(|root| super::selected(root).map(str::to_owned))
}

fn finding(shell: &mut Shell) -> String {
    shell.read(|root| root.pages.canvas.finding().to_owned())
}

fn dismiss_note_filter(shell: &mut Shell, words: &str) {
    let filter = "Filter notes on canvas";
    shell.press("tab tab");
    shell.expect_focus(filter);
    shell.press("enter");
    shell.expect_focus(Query::menu("In place"));
    shell.press("escape");
    assert_eq!(finding(shell), words, "Escape in Filter keeps the search");
    assert!(!shell.read_window(crate::gui::kit::menu::any_open));
    shell.expect_focus(filter);
}

fn hover(shell: &mut Shell, at: gpui::Point<gpui::Pixels>) {
    shell.pointer_batch(vec![pointer::hover(at)]);
    shell.wait(SECOND);
}

/// Read the words and the direction together, including where a ring covers the original head.
/// The rings take the place of the dots only on a selected arrow.
fn short_arrow(shell: &mut Shell, pair: &str, selected: bool) {
    let words = shell.expect_text("Goes home?".into());
    let target = shell.expect_unclipped(&format!("{pair}, Goes home?"));
    assert!(target.contains(&words.center()));
    if !selected {
        for part in ["start", "end"] {
            shell.expect_no_target(&format!("Move the {part} of {pair}"), "not selected");
        }
        return;
    }
    let picture = shell.screenshot();
    for (part, head) in [("start", false), ("end", true)] {
        let hit = shell.expect_unclipped(&format!("Move the {part} of {pair}"));
        assert!(
            !hit.intersects(&words),
            "{part} covers {words:?} at {hit:?}"
        );
        let inside = gpui::Bounds::centered_at(hit.center(), gpui::size(px(4.), px(4.)));
        let accent = crate::gui::theme::colors().accent;
        assert_eq!(
            shell.paints(&picture, inside, accent),
            head,
            "{pair} {part}"
        );
    }
}

fn middle_drag(shell: &mut Shell, from: gpui::Point<gpui::Pixels>, to: gpui::Point<gpui::Pixels>) {
    let half = from + point(px(60.), px(40.)) * 0.5;
    for (input, at) in [
        (MouseInput::Down, from),
        (MouseInput::Move, half),
        (MouseInput::Move, to),
        (MouseInput::Up, to),
    ] {
        let event = input.event(at, Default::default(), gpui::MouseButton::Middle);
        shell.pointer_batch(vec![event]);
        shell.settle();
    }
}

fn pan(shell: &mut Shell, x: f32, y: f32) {
    let at = shell.expect_unclipped("Canvas area").center();
    let alt = gpui::Modifiers::alt();
    shell.scroll(at, gpui::ScrollDelta::Pixels(point(px(x), px(y))), alt);
}

fn rename_mara(root: &mut crate::gui::SplatRoot) -> Option<String> {
    crate::gui::pages::world::protect(root);
    let index = root.app.lookup.index().unwrap();
    let note = Note::of(&index, stable_id(MARA)).unwrap();
    let words = "Mara Vane".into();
    let files = &mut root.app.world_page.files;
    files.rename = Some(Rename {
        note,
        words,
        unlinked: 0,
    });
    files.submit_rename(false);
    files.rename = None;
    files.error.take()
}

fn add_note_here(shell: &mut Shell, at: gpui::Point<gpui::Pixels>) {
    shell.pointer_batch(Vec::from(pointer::click(
        at,
        gpui::MouseButton::Right,
        Default::default(),
        1,
    )));
    shell.click(Query::menu("Add note here…"));
}

fn pick_card(shell: &mut Shell, name: &str) {
    shell.click("Find a card");
    shell.insert_text(name);
    shell.press("enter");
}

#[test]
fn cut_card_titles_keep_their_end_and_number_in_both_pickers() {
    let mut shell = Shell::new("canvas-card-names", Seed::Campaign);
    let east = "Reports from the lighthouse on the northern shore — East";
    let west = "Reports from the lighthouse on the northern shore — West";
    let nodes =
        [("east", east, 0), ("west", west, 300), ("copy", west, 600)].map(|(id, text, x)| {
            json!({
                "id": id, "type": "text", "text": text,
                "x": x, "y": 0, "width": 260, "height": 160
            })
        });
    write(
        &mut shell,
        BOARD,
        &json!({"nodes": nodes, "edges": []}).to_string(),
    );
    shell.reload_index(None);
    shell.click_through(&["World", "Canvases"]);
    shell.screen_reader();
    shell.type_in("Find a card", "reports");
    shell.press("tab tab home");
    shell.expect_accessible_focus(east);
    let check = |shell: &mut Shell, number| {
        let name = format!("{west} {number}");
        shell.expect_accessible_focus(&name);
        let row = shell.expect_unclipped(&name);
        assert!(shell.drawn_in(row).contains('…'));
        let drawn = shell.drawn_words();
        let hints: Vec<_> = drawn
            .iter()
            .filter(|(words, _)| words.starts_with(west) && words.len() > west.len())
            .collect();
        assert_eq!(hints.len(), 1, "one hint for the numbered card");
        assert_eq!(hints[0].0, name);
        let search = shell.expect_unclipped("Find by name, type or file");
        assert!(!hints[0].1.intersects(&search));
        for n in [1, 2] {
            let other = shell.expect_unclipped(&format!("{west} {n}"));
            assert!(!hints[0].1.intersects(&other));
        }
    };
    shell.press("down");
    check(&mut shell, 1);
    shell.capture_step("canvas-card-names__find");
    shell.press("up enter");
    assert_eq!(selected(&mut shell).as_deref(), Some("east"));
    shell.click_through(&["Draw arrow", "Choose target"]);
    shell.type_text("reports");
    shell.press("tab tab home down");
    check(&mut shell, 2);
    shell.capture_step("canvas-card-names__target");
    shell.press("enter");
    shell.type_text("Copy");
    shell.press("enter");
    let saved = board(&mut shell);
    let edge = saved.edges().last().unwrap();
    assert_eq!((&*edge.from, &*edge.to), ("east", "copy"));
}

/// A drag that puts the card exactly under the pointer: Ctrl turns the snap off.
fn drag_exactly(shell: &mut Shell, from: gpui::Point<gpui::Pixels>, to: gpui::Point<gpui::Pixels>) {
    let ctrl = gpui::Modifiers::control();
    shell.mouse(MouseInput::Down, from, Default::default());
    shell.mouse(MouseInput::Move, from + (to - from) * 0.5, ctrl);
    shell.mouse(MouseInput::Move, to, ctrl);
}

#[test]
fn canvas_layout() {
    let views = layout(
        "world-canvas",
        Seed::World,
        |shell| {
            low_water(shell);
            let mut board = board(shell);
            board.add("Setting.md", None, 1920, 0, 276, 280).unwrap();
            shell.click_through(&["World", "Canvases"]);
        },
        |shell| {
            let area = shell.expect_unclipped("Canvas area");
            shell.expect_words("1 canvas");
            let add = shell.expect_unclipped("Add note");
            let tab = shell.expect_unclipped("Low water");
            assert!(
                (tab.center().y - add.center().y).abs() < S,
                "one row of controls"
            );
            shell.click("New ▾");
            shell.expect_unclipped(Query::menu("Canvas…"));
            shell.capture_step("world-canvas__new-menu");
            shell.click(Query::menu("Canvas…"));
            shell.expect_unclipped("Canvas name");
            shell.press("escape");
            let titles = whole_targets("Card ", area);
            let reach = shell.expect_unclipped("Card Fallow Reach");
            shell.expect_words("Location");
            assert!(!shell.shows_text("Set place"));
            let mentions = |shell: &mut Shell| {
                shell
                    .visible_words()
                    .filter(|s| s == "Fallow Reach")
                    .count()
            };
            let before = mentions(shell);
            hover(shell, reach.center());
            assert_eq!(mentions(shell), before, "an uncut title needs no hint");
            shell.capture_step("world-canvas-29__title");
            shell.click("Card Fallow Reach");
            shell.expect_unclipped("Set place");
            shell.capture_step("world-canvas-20__place");
            assert!(!shell.shows_text("Type to add a text card"));
            shell.press("escape");
            shell.expect_focus("Canvas area");
            shell.expect_words("Type to add a text card");
            assert_eq!(shell.expect_unclipped("Canvas area"), area);
            assert_eq!(shell.expect_unclipped("Add note"), add);
            shell.capture_layout("world-canvas__type");
            shell.click("Card Fallow Reach");
            shell.click("Set place");
            shell.expect_unclipped("Find a location");
            shell.press("escape escape");
            shell.click("More actions for Low water");
            shell.capture_step("world-canvas__board-menu");
            shell.press("escape");
            shell.click("Fit");
            assert_eq!(whole_targets("Canvas card ", area), 10, "all cards fit");
            let midpoint = shell
                .expect_unclipped("Mara Venn → Fallow Reach, Goes home?")
                .center();
            hover(shell, midpoint);
            shell.capture_step("world-canvas__fit-links");
            shell.expect_contains("Goes home?");
            let reach = shell.expect_unclipped("Canvas card Fallow Reach");
            let tip = point(reach.left() - FOCUS_WIDTH, reach.center().y);
            let head =
                gpui::Bounds::centered_at(tip - point(S / 2., px(0.)), gpui::size(S, S * 2.));
            let words = shell.expect_text("Goes home?".into());
            assert!(
                !words.intersects(&head),
                "read the direction at Fit: {words:?} over {head:?}"
            );
            assert!(
                shell
                    .expect_unclipped("Mara Venn → Fallow Reach, Goes home?")
                    .contains(&words.center())
            );
            if shell.size().width >= px(1920.) {
                short_arrow(shell, "Mara Venn → Fallow Reach", false);
                shell.click_at(midpoint);
                shell.expect_unclipped("Edit label");
                short_arrow(shell, "Mara Venn → Fallow Reach", true);
                shell.press("escape");
            }
            shell.click("Card Mara Venn");
            shell.click_starting("Actual size");
            shell.right_click("Card Mara Venn");
            shell.expect_unclipped(Query::menu("Copy note file"));
            shell.expect_unclipped(Query::menu("Remove from canvas"));
            shell.capture_step("world-canvas__card-menu");
            shell.press("escape escape");
            shell.type_text("T");
            shell.expect_unclipped("Text card editor");
            shell.insert_text("he ferry leaves at midnight.\nWho knows the signal?");
            shell.expect_primary("Done");
            shell.expect_unclipped("Done");
            let editor = shell.expect_unclipped("Text card editor");
            let around = whole_targets_where("Card ", area, |title| !editor.intersects(&title));
            shell.capture_step("world-canvas-text__write");
            shell.press("escape");
            shell.expect_unclipped("Canvas item The ferry leaves at midnight.");
            shell.capture_step("world-canvas-text__saved");
            shell.press("ctrl-z");
            pick_card(shell, "Mara Venn");
            shell.click("Find a card");
            shell.capture_step("world-canvas-30__find");
            let choice = shell.expect_unclipped("Iron Factors · Faction");
            assert_eq!(choice.size.height, Density::Read.control());
            shell.insert_text("faction");
            let field = shell.expect_unclipped("Find by name, type or file");
            assert!(field.right() < area.right() - SCROLL_BAR_WIDTH);
            let row = shell.expect_unclipped("Iron Factors · Faction");
            assert_eq!(
                row.size.height,
                Density::Read.control(),
                "one line after filtering"
            );
            shell.capture_step("world-canvas__cards");
            shell.press("escape escape");
            shell.click("Add note");
            shell.expect_no_target("Draw arrow", "search has no commands of a card");
            shell.insert_text("The winter market");
            shell.expect_unclipped("Create note");
            shell.expect_unclipped("Place for new note");
            shell.click("Create by type");
            for kind in crate::world::BUILTINS {
                shell.expect_unclipped(kind.command);
            }
            shell.capture_step("world-canvas__types");
            shell.click("Another type…");
            shell.expect_unclipped("Find or enter a type");
            shell.type_text("Harbour");
            let row = shell.target_starting("Use “Harbour”");
            let row = shell.expect_unclipped(&row).size.height;
            assert_eq!(row, Density::Glance.row(), "a row of two lines");
            shell.press("ctrl-a backspace escape");
            shell.expect_unclipped("Find or create a note");
            shell.click("Cancel");
            // The arrow form moves neither the board nor a card.
            let card = shell.expect_unclipped("Card Mara Venn");
            shell.click("Draw arrow");
            shell.click("Choose target");
            shell.insert_text("Iron Factors");
            shell.press("enter");
            let label = shell.expect_unclipped("Arrow label (optional)").center();
            let side = shell.expect_unclipped("Start side");
            assert!(side.top() > label.y && side.size.height >= px(24.));
            let add = shell.expect_unclipped("Add arrow");
            assert!(side.bottom() <= add.top());
            let beside_label =
                whole_targets_where("Card ", area, |title| !side.union(&add).intersects(&title));
            assert_eq!(shell.expect_unclipped("Canvas area"), area);
            assert_eq!(shell.expect_unclipped("Card Mara Venn").origin, card.origin);
            shell.capture_step("world-canvas__arrow-label");
            if shell.size().width >= px(1920.) {
                let far = label - shell.expect_unclipped("Card Iron Factors").center();
                assert!(f32::from(far.x).hypot(far.y.into()) < 420., "{far:?}");
            }
            shell.press("escape");
            shell.click("Add note");
            shell.insert_text("type:npc ");
            shell.capture_step("world-canvas__filter");
            shell.expect_words("On canvas");
            let picker = shell.expect_unclipped("Canvas note picker");
            let picker = picker.dilate(HAIRLINE_WIDTH);
            let beside = whole_targets_where("Card ", area, |title| !picker.intersects(&title));
            shell.click("Cancel");
            // With an arrow, the picker also offers a text card, clear of the notes that it found.
            shell.right_click("Card Mara Venn");
            shell.click(Query::menu("Add linked note…"));
            shell.press("ctrl-a backspace");
            let text = shell.expect_unclipped("Text card");
            let picker = shell.expect_unclipped("Canvas note picker");
            let source = shell.expect_text("From Mara Venn".into());
            assert!(source.left() >= text.right() && picker.contains(&source.bottom_right()));
            shell.expect_unclipped("Find or create a note to link from Mara Venn");
            assert!(text.size.height >= px(24.));
            let mut rows = Vec::new();
            crate::gui::kit::probe::for_each_target(|name, row| {
                let note =
                    name.contains(" · Notes/") && row.size.height == Density::Glance.row() + S;
                if note && picker.contains(&row.bottom_right()) {
                    rows.push(row.top());
                }
            });
            assert!(rows.iter().all(|top| *top >= text.bottom()), "{rows:?}");
            assert!(rows.len() >= 3, "whole notes under the text card: {rows:?}");
            let picker = picker.dilate(HAIRLINE_WIDTH);
            let linked = whole_targets_where("Card ", area, |title| !picker.intersects(&title));
            shell.capture_step("world-canvas__linked-picker");
            shell.click("Cancel");
            shell.type_in("New canvas", "Low water");
            let name = shell.expect_unclipped("Canvas name");
            shell.capture_step("world-canvas-26__name");
            shell.press("enter");
            let reason = shell
                .text_bounds(|words| words == "You already have a canvas named Low water.")
                .unwrap();
            assert!(
                reason.top() >= name.bottom()
                    && reason.top() < name.bottom() + Type::Body.line_px()
            );
            shell.capture_step("world-canvas-25__duplicate");
            shell.replace_in("Canvas name", "Low/water?");
            shell.press("enter");
            shell.expect_contains("/ and ? cannot be in a name.");
            shell.capture_step("world-canvas-25__invalid");
            shell.click("Cancel");
            shell.choose_menu("More actions for Low water", "Remove canvas");
            shell.expect_no_target("Reload canvases", "the folder was read");
            shell.capture_step("world-canvas-27__first");
            shell.type_in("New canvas", "The crossing");
            shell.press("enter");
            shell.expect_unclipped("Add note");
            shell.capture_step("world-canvas-27__empty");
            for title in ["Docks", "Boats", "Guilds", "Harbour", "Tides", "Rumours"] {
                Board::create(shell.campaign().place(), title).unwrap();
            }
            shell.choose_menu("More actions for The crossing", "Reload canvases");
            shell.expect_unclipped("New canvas");
            if shell.size().width >= px(1920.) {
                shell.expect_unclipped("Rumours");
                shell.expect_no_target("Choose canvas", "seven short names fit");
            }
            shell.capture_step("world-canvas-28__switch");
            for i in 1..=24 {
                Board::create(
                    shell.campaign().place(),
                    &format!("Night watch on the harbour {i}"),
                )
                .unwrap();
            }
            shell.choose_menu("More actions for The crossing", "Reload canvases");
            let switch = shell.expect_unclipped("Choose canvas");
            shell.capture_step("world-canvas-28__overflow");
            let around = (around, linked, beside_label);
            (titles, beside, name.size.width, switch.size.width, around)
        },
    );
    assert!(
        views.minimum.4.0 < views.desktop.4.0 && views.desktop.4.0 < views.full_4k.4.0,
        "more neighbours stay visible while writing: {views:?}"
    );
    assert!(
        views.minimum.4.1 < views.desktop.4.1 && views.desktop.4.1 < views.full_4k.4.1,
        "and beside the search for the end of an arrow: {views:?}"
    );
    assert!(
        views.minimum.4.2 < views.desktop.4.2 && views.desktop.4.2 < views.full_4k.4.2,
        "more card titles stay clear of the arrow controls: {views:?}"
    );
    let titles = [&views.minimum, &views.narrow, &views.desktop].map(|view| view.0);
    assert!(views.full_4k.2 <= px(240.), "canvas name spans the page");
    assert!(views.full_4k.3 <= px(280.), "canvas picker spans the page");
    assert!(titles.is_sorted_by(|a, b| a < b), "more titles: {views:?}");
    assert!(
        views.tall.0 > views.desktop.0 && views.full_4k.0 > views.tall.0,
        "a taller and then a wider window shows more titles: {views:?}"
    );
    assert!(
        views.minimum.1 < views.desktop.1 && views.desktop.1 < views.full_4k.1,
        "a larger window keeps more titles beside the search: {views:?}"
    );
}

#[test]
fn arrows_on_the_board() {
    const OUT: &str = "Mara Venn → Fallow Reach, Owes money to";
    const BACK: &str = "Fallow Reach → Mara Venn, Visits";
    let views = layout(
        "world-canvas-arrows",
        Seed::Campaign,
        |shell| {
            low_water(shell);
            let mut file: serde_json::Value = serde_json::from_str(&read(shell, BOARD)).unwrap();
            let cards = file["nodes"].as_array_mut().unwrap();
            cards.pop();
            for (n, card) in cards.iter_mut().enumerate() {
                card["x"] = json!(570 * (n % 4));
                card["y"] = json!(450 * (n / 4));
            }
            file["edges"] = json!([
                {"id":"out","fromNode":"mara","toNode":"reach","label":"Owes money to","color":"2"},
                {"id":"back","fromNode":"reach","toNode":"mara","label":"Visits"},
                {"id":"lost","fromNode":"mara","toNode":"quay","fromSide":"bottom","toSide":"top","label":"Lost the key to the customs house here"},
                {"id":"map","fromNode":"reach","toNode":"ledger","toEnd":"none"},
                {"id":"claim","fromNode":"vote","toNode":"guild","label":"Called by"},
                {"id":"ledger","fromNode":"quay","toNode":"ledger","label":"Holds"},
                {"id":"sails","fromNode":"ledger","toNode":"ferry","label":"Leaves on"},
                {"id":"saw","fromNode":"witness","toNode":"guild","label":"Works for"}
            ]);
            write(shell, BOARD, &file.to_string());
            shell.click_through(&["World", "Canvases"]);
        },
        |shell| {
            let area = shell.expect_unclipped("Canvas area");
            let count = whole_targets("Canvas card ", area);
            let out = shell.expect_unclipped(OUT);
            let back = shell.expect_unclipped(BACK);
            let mara = shell.expect_unclipped("Canvas card Mara Venn");
            hover(shell, mara.center());
            let dot = shell.expect_unclipped("Drag from bottom of Mara Venn");
            assert!(dot.size.width >= px(24.) && dot.size.height >= px(24.));
            shell.capture_step("world-canvas-arrows__dots");
            if shell.size().width == px(1200.) {
                let before = read(shell, BOARD);
                let to = shell.expect_unclipped("Canvas card Fallow Reach").center();
                for stop in [mara.center(), area.origin - point(S, S)] {
                    shell.drag(dot.center(), stop);
                    assert_eq!(read(shell, BOARD), before);
                    hover(shell, mara.center());
                }
                shell.hold_and_move(dot.center(), to);
                shell.capture("world-canvas-arrows__pull__1200x800");
                shell.press("escape");
                shell.release(to);
                assert_eq!(read(shell, BOARD), before);
                shell.click("Card Mara Venn");
                let start = shell
                    .expect_unclipped("Drag from bottom of Mara Venn")
                    .center();
                shell.drag(start, to);
                let saved = board(shell);
                let added = saved.edges().last().unwrap();
                assert_eq!(
                    (&*added.from, &*added.to, &*added.label),
                    ("mara", "reach", "")
                );
                assert!(matches!(added.from_side, Some(crate::canvas::Side::Bottom)));
                assert!(matches!(added.to_side, Some(crate::canvas::Side::Left)));
                shell.click("Undo add arrow “Mara Venn → Fallow Reach”");
                assert_eq!(read(shell, BOARD), before);
                shell.press("escape");
            }
            assert!(back.top() - out.top() >= px(28.) && shell.shows_text("Owes money to"));
            if shell.size().width == px(1200.) {
                let text = shell
                    .text_bounds(|s| s == "Owes money to")
                    .unwrap()
                    .inset(XS);
                let picture = shell.screenshot();
                let scale = picture.width() as f32 / 1200.;
                let ink = picture.enumerate_pixels().any(|(x, y, pixel)| {
                    let at = point(px(x as f32 / scale), px(y as f32 / scale));
                    text.contains(&at)
                        && [233, 151, 63]
                            .iter()
                            .enumerate()
                            .all(|(i, channel)| pixel[i].abs_diff(*channel) <= 8)
                });
                assert!(ink, "the label uses the saved orange");
            }
            shell.click(OUT);
            let bar = shell.expect_unclipped("Canvas actions");
            assert!(bar.bottom() <= out.top() && !bar.intersects(&back));
            shell.capture_step("world-canvas-arrows__selection");
            shell.click("Edit label");
            shell.replace_in("Arrow label (optional)", "Went home");
            let original = read(shell, BOARD);
            let outside = original.replace("Owes money to", "Paid in full");
            write(shell, BOARD, &outside);
            shell.press("enter");
            shell.capture_layout("world-canvas-arrows__conflict");
            let input = shell.expect_unclipped("Arrow label (optional)");
            let replace = shell.expect_unclipped("Replace label");
            let warning = shell
                .text_bounds(|s| s.contains("The label changed to “Paid in full”"))
                .unwrap();
            assert!(
                input.bottom() <= warning.top() && warning.bottom() <= replace.top(),
                "compare at the field before replacing {input:?} {warning:?} {replace:?}"
            );
            let form = input.union(&replace);
            let clear = whole_targets_where("Canvas card ", area, |card| !form.intersects(&card));
            shell.click("Cancel");
            assert_eq!(read(shell, BOARD), outside);
            write(shell, BOARD, &original);
            shell.focus_window_again();
            shell.press("escape");
            shell.click("Fit");
            shell.capture_step("world-canvas-arrows__overview");
            let blank = shell.expect_unclipped("Fallow Reach – The missing cargo");
            assert!(blank.size.width >= px(24.) && blank.size.height >= px(24.));
            if shell.size().width == px(1200.) {
                // These two vertical lines end at the same height. Only the first has wings.
                let picture = shell.screenshot();
                let scale = picture.width() as f32 / 1200.;
                for (target, head) in [
                    ("Canvas card Old quay", true),
                    ("Canvas card The missing cargo", false),
                ] {
                    let card = shell.expect_unclipped(target);
                    let sample = |dx: f32| {
                        let x = (f32::from(card.center().x) + dx) * scale;
                        let y = (f32::from(card.top()) - 6.) * scale;
                        picture.get_pixel(x as u32, y as u32)
                    };
                    let wing = (3..=5).any(|x| sample(x as f32) != sample(10.));
                    assert_eq!(wing, head, "{target}");
                }
                let original = read(shell, BOARD);
                shell.click_at(blank.center());
                shell.expect_target("Remove arrow", "the blank arrow is selected");
                assert!(
                    probe::focused().is_some_and(|(at, _)| at == blank),
                    "the blank arrow has the keyboard"
                );
                shell.press("shift-f10");
                shell.expect_unclipped(Query::menu("Edit label"));
                shell.press("escape delete delete");
                assert!(board(shell).edge("map").is_none() && board(shell).edges().len() == 7);
                shell.press("ctrl-z");
                assert_eq!(read(shell, BOARD), original);
                shell.click_starting("Actual size");
                let start = shell.expect_unclipped("Card Mara Venn").center();
                let old = shell.expect_unclipped(OUT).center();
                shell.hold_and_move(start, start + point(px(44.), px(0.)));
                assert_eq!(shell.expect_unclipped(OUT).center().x, old.x + px(22.));
                shell.press("escape");
                shell.release(start);
                let at = old - point(px(90.), px(-5.));
                shell.click_at(at);
                shell.expect_unclipped("Edit label");
                shell.click_at_count(at, 2);
                shell.expect_unclipped("Save label");
                shell.press("ctrl-escape shift-escape");
                shell.expect_no_target("Canvas actions", "Escape clears the arrow selection");
                shell.click(BACK);
                shell.right_click(OUT);
                shell.press("escape");
                assert!(probe::focused().is_some_and(|(at, _)| Some(at) == probe::find(OUT)));
                shell.press("enter ctrl-a ctrl-c");
                shell.expect_clipboard("Owes money to", "the arrow whose menu closed owns Enter");
                shell.press("escape tab");
                assert!(!shell.shows_text("Lost the key to the customs house here"));
                shell.press("space");
                shell.expect_contains("Lost the key to the customs house here");
                shell.press("enter");
                shell.expect_unclipped("Save label");
                shell.press("escape escape");
                assert_eq!(read(shell, BOARD), original);
                let mut file: serde_json::Value = serde_json::from_str(&original).unwrap();
                let card = shell.expect_unclipped("Canvas card Mara Venn");
                for (choose, keep) in [("out", "back"), ("back", "out")] {
                    // Just after the split both lines are in range. Hit the upper stroke.
                    let at = point(card.right() + px(14.), card.center().y - px(2.));
                    shell.click_at(at);
                    shell.press("delete delete");
                    let after = board(shell);
                    assert!(
                        after.edge(choose).is_none() && after.edge(keep).is_some(),
                        "{choose}"
                    );
                    shell.press("ctrl-z");
                    file["edges"].as_array_mut().unwrap().swap(0, 1);
                    write(shell, BOARD, &file.to_string());
                    shell.focus_window_again();
                }
                for i in 0..300 {
                    let id = format!("far{i}");
                    let far = json!({"id":id,"type":"text","text":"Far","x":3000+500*i,
                                     "y":0,"width":120,"height":100});
                    file["nodes"].as_array_mut().unwrap().push(far);
                    let from = if i == 0 {
                        "guild".to_owned()
                    } else {
                        format!("far{}", i - 1)
                    };
                    file["edges"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!({"id":id,"fromNode":from,"toNode":id}));
                }
                write(shell, BOARD, &file.to_string());
                shell.focus_window_again();
                let checked =
                    shell.read(|root| root.pages.canvas.tab().unwrap().view.arrow_checks());
                assert!(
                    board(shell).edges().len() == 308 && (1..32).contains(&checked),
                    "{checked} arrows examined"
                );
                file["edges"] = json!([{"id":"across","fromNode":"mara","toNode":"vote"}]);
                write(shell, BOARD, &file.to_string());
                shell.focus_window_again();
                let middle = shell.expect_unclipped("Canvas card Fallow Reach").center();
                shell.click_at(middle);
                assert_eq!(
                    selected(shell).as_deref(),
                    Some("reach"),
                    "the middle card is in front"
                );
                shell.press("escape");
                file["nodes"].as_array_mut().unwrap().truncate(2);
                // The label of a short arrow moves clear of the titles on hover.
                let mut short = file.clone();
                short["nodes"][0]["height"] = json!(86);
                short["nodes"][1]["height"] = json!(86);
                short["nodes"][1]["x"] = json!(312);
                short["edges"] =
                    json!([{"id":"trip","fromNode":"mara","toNode":"reach","label":"Goes home?"}]);
                write(shell, BOARD, &short.to_string());
                shell.focus_window_again();
                let name = "Mara Venn → Fallow Reach, Goes home?";
                let away = shell.expect_unclipped("Canvas card Mara Venn").center();
                hover(shell, away);
                let centre = shell.expect_unclipped(name).center();
                for dy in [-9., 11.] {
                    assert!(!shell.shows_text("Goes home?"));
                    let at = centre + point(px(0.), px(dy));
                    hover(shell, at);
                    shell.expect_contains("Goes home?");
                    assert!(!shell.expect_unclipped(name).contains(&at));
                    shell.click_at(at);
                    shell.expect_unclipped("Edit label");
                    shell.click_at_count(at, 2);
                    shell.expect_unclipped("Save label");
                    shell.press("ctrl-escape shift-escape");
                    hover(shell, away);
                }
                file["edges"] = json!([{"id":"up","fromNode":"mara","toNode":"reach","fromSide":"top","toSide":"top","label":"Travels"}]);
                write(shell, BOARD, &file.to_string());
                shell.focus_window_again();
                shell.click("Fit");
                let top = shell.expect_unclipped("Canvas card Mara Venn").top();
                let label = shell.expect_unclipped("Mara Venn → Fallow Reach, Travels");
                assert!(label.bottom() < top, "Fit includes the saved outward sides");
                shell.capture_step("world-canvas-arrows__outward");
                file["nodes"].as_array_mut().unwrap().push(json!({"id":"more","type":"text","text":"Below","x":0,"y":900,"width":100,"height":100}));
                write(shell, BOARD, &file.to_string());
                shell.focus_window_again();
                let gap = shell.expect_unclipped("Canvas area").center();
                shell.drag(gap, gap - point(px(0.), px(60.)));
                let moved = shell.expect_unclipped("Canvas card Mara Venn");
                assert!(
                    moved.top() < top - px(50.),
                    "the path midpoint is above the board"
                );
                let at = point(moved.center().x + px(2.), moved.top() - px(32.));
                shell.button_at(at, gpui::MouseButton::Right, Default::default());
                shell.expect_target("Remove arrow", "the right press chose the visible stroke");
                shell.expect_unclipped(Query::menu("Edit label"));
                shell.press("escape shift-f10");
                shell.expect_unclipped(Query::menu("Edit label"));
                shell.press("escape");
                file["nodes"].as_array_mut().unwrap().push(json!({"id":"named","type":"text","text":"Fallow Reach (2)","x":600,"y":900,"width":180,"height":100}));
                file["edges"] = json!([
                    {"id":"named-edge","fromNode":"mara","toNode":"named"},
                    {"id":"first","fromNode":"mara","toNode":"reach"},
                    {"id":"second","fromNode":"mara","toNode":"reach"}
                ]);
                write(shell, BOARD, &file.to_string());
                shell.focus_window_again();
                shell.click("Card Mara Venn");
                shell.press("shift-f10");
                shell.expect_unclipped(Query::menu("Arrow to Fallow Reach (2)…"));
                shell.expect_unclipped(Query::menu("Arrow 2 to Fallow Reach…"));
                shell.press("end up enter");
                shell.expect_unclipped(Query::menu("Remove arrow"));
                shell.press("end enter");
                let board = board(shell);
                assert!(board.edge("first").is_some() && board.edge("second").is_none());
            }
            (count, clear)
        },
    );
    let clear = views.map(|view| view.1);
    assert!(
        clear.minimum < clear.narrow
            && clear.compact < clear.desktop
            && clear.desktop < clear.full_4k,
        "more cards beside the comparison: {clear:?}"
    );
    let views = views.map(|view| view.0);
    assert!(
        views.narrow < views.desktop && views.desktop < views.full_4k,
        "{views:?}"
    );
}

/// A picture and a web link from another program, on the board of `obsidian_canvas_layout`.
/// The board gets a file and a part of a note too.
fn imported_cards_act_as_the_others(shell: &mut Shell, first: &str) {
    let mut doc: serde_json::Value = serde_json::from_str(first).unwrap();
    let nodes = doc["nodes"].as_array_mut().unwrap();
    nodes.push(json!({"id":"pdf","type":"file","file":"Tolls.pdf","x":20,"y":400,"width":250,"height":60,"plugin":7}));
    nodes.push(json!({"id":"part","type":"file","file":"Setting.md","subpath":"#Tides","x":360,"y":400,"width":250,"height":60}));
    let original = &*doc.to_string();
    write(shell, BOARD, original);
    shell.focus_window_again();
    let picture = "Canvas item River.png";
    let web = "Canvas item https://example.org/river";
    let after = |change: &dyn Fn(&mut serde_json::Value)| {
        let mut doc: serde_json::Value = serde_json::from_str(original).unwrap();
        change(&mut doc);
        doc
    };
    let check = |shell: &mut Shell, change: &dyn Fn(&mut serde_json::Value), why: &str| {
        let saved: serde_json::Value = serde_json::from_str(&read(shell, BOARD)).unwrap();
        assert_eq!(saved, after(change), "{why}");
        shell.press("ctrl-z");
        assert_eq!(read(shell, BOARD), original, "one Undo: {why}");
    };
    // A copy or a lower card can move the view.
    let both_in_view = |shell: &mut Shell| {
        pick_card(shell, "River.png");
        pick_card(shell, "https://example.org/river");
        shell.expect_unclipped(picture);
        shell.press("escape");
    };
    let exact = gpui::Modifiers::control();
    let drag = |shell: &mut Shell, from: gpui::Point<gpui::Pixels>, by: gpui::Point<_>| {
        shell.mouse(MouseInput::Down, from, Default::default());
        shell.mouse(MouseInput::Move, from + by * 0.5, exact);
        shell.mouse(MouseInput::Move, from + by, exact);
        shell.mouse(MouseInput::Up, from + by, exact);
    };
    for (name, id, at) in [
        (picture, "map", 2),
        (web, "url", 3),
        ("Canvas item Tolls.pdf", "pdf", 10),
        ("Canvas item Setting.md#Tides", "part", 11),
    ] {
        pick_card(shell, name.strip_prefix("Canvas item ").unwrap());
        shell.press("escape");
        // The words of the link are a control too. A drag of them moves the card, and opens nothing.
        let from = match id {
            "url" => shell.expect_unclipped("https://example.org/river").center(),
            _ => shell.expect_unclipped(name).center(),
        };
        for again in [false, true] {
            drag(shell, from, point(px(20.), px(12.)));
            let to = |doc: &mut serde_json::Value| {
                let node = &mut doc["nodes"][at];
                node["x"] = json!(node["x"].as_i64().unwrap() + 20);
                node["y"] = json!(node["y"].as_i64().unwrap() + 12);
            };
            check(shell, &to, name);
            assert_eq!(selected(shell).as_deref(), Some(id), "again: {again}");
            shell.expect_no_target("Full-size image", "a drag opens no picture");
        }
        shell.expect_accessible_focus(name);
        shell.press("ctrl-shift-down");
        let taller = |doc: &mut serde_json::Value| {
            let node = &mut doc["nodes"][at];
            node["height"] = json!(node["height"].as_i64().unwrap() + 16);
        };
        check(shell, &taller, "resize by key");
        shell.press("right");
        let right = |doc: &mut serde_json::Value| {
            let node = &mut doc["nodes"][at];
            node["x"] = json!(node["x"].as_i64().unwrap() + 16);
        };
        check(shell, &right, "move by key");
        shell.press("enter");
        shell.expect_no_target("Canvas note picker", "Enter has no words to edit");
        shell.press("ctrl-d");
        let copy = board(shell).cards().last().unwrap().clone();
        assert_eq!(copy.caption(), name.strip_prefix("Canvas item ").unwrap());
        shell.press("ctrl-z");
        assert_eq!(read(shell, BOARD), original);
        shell.press("escape");
    }
    both_in_view(shell);
    // A click on the link selects its card alone, so a drag by the link did not count as one.
    let link = shell.expect_unclipped("https://example.org/river").center();
    shell.click("Card Setting");
    shell.click_at_with(link, gpui::Modifiers::shift());
    shell.expect_unclipped("Remove 2 cards");
    drag(shell, link, point(px(20.), px(12.)));
    shell.expect_unclipped("Remove 2 cards");
    let both = |doc: &mut serde_json::Value| {
        for at in [3, 4] {
            let node = &mut doc["nodes"][at];
            node["x"] = json!(node["x"].as_i64().unwrap() + 20);
            node["y"] = json!(node["y"].as_i64().unwrap() + 12);
        }
    };
    check(shell, &both, "the link moves both cards");
    shell.click_at(link);
    shell.expect_no_target("Remove 2 cards", "a click on the link");
    assert_eq!(selected(shell).as_deref(), Some("url"));
    // Together with a note and by Ctrl+A.
    shell.click("Card Setting");
    let map = shell.expect_unclipped(picture).center();
    shell.click_at_with(map, gpui::Modifiers::shift());
    shell.expect_unclipped("Remove 2 cards");
    shell.capture_step("world-canvas-imported__selected");
    shell.click("Remove 2 cards");
    let rest = |doc: &mut serde_json::Value| {
        let nodes = doc["nodes"].as_array_mut().unwrap();
        nodes.retain(|node| node["id"] != "map" && node["id"] != "here");
        doc["edges"] = json!([]);
    };
    check(shell, &rest, "the arrows go with the cards");
    assert!(shell.campaign().path.join("River.png").exists());
    shell.click("Card Setting");
    shell.press("ctrl-a");
    let count = board(shell).cards().len();
    // All cards, but not the group.
    shell.expect_unclipped(&*format!("Remove {} cards", count - 1));
    shell.press("escape");
    // With Shift or Ctrl, a click on the picture changes only the selection.
    for held in [gpui::Modifiers::shift(), exact] {
        let map = shell.expect_unclipped(picture).center();
        shell.click_at(map);
        shell.expect_target("River.png", "the picture of the selected card opens");
        shell.click_at_with(map, held);
        shell.expect_no_target("Full-size image", "a click with a modifier");
        assert_eq!(selected(shell), None);
    }
    // The first click of a pair selects the card, and the second one opens the picture.
    let map = shell.expect_unclipped(picture).center();
    shell.click_at(map);
    shell.click_at_count(map, 2);
    shell.expect_unclipped("Full-size image");
    shell.press("escape escape");
    // An arrow starts from a picture as from another card.
    shell.click(picture);
    shell.press("a");
    shell.type_text("Verori");
    shell.press("enter enter");
    let edge = board(shell).edges().last().unwrap().clone();
    assert_eq!((&*edge.from, &*edge.to), ("map", "there"));
    shell.right_click(picture);
    shell.expect_unclipped(Query::menu("Arrow to Verori…"));
    shell.press("escape");
    shell.press("ctrl-z escape");
    assert_eq!(read(shell, BOARD), original);
    write(shell, BOARD, first);
    shell.focus_window_again();
}

#[test]
fn obsidian_canvas_layout() {
    let views = layout(
        "world-canvas-obsidian",
        Seed::World,
        |shell| {
            let map = image::RgbImage::from_fn(240, 160, |x, y| {
                let river = 120.0 + 36.0 * (y as f32 / 32.0).sin();
                let bank = (x as f32 - river).abs();
                image::Rgb(if bank < 10.0 {
                    [87u8, 133, 157]
                } else if bank < 14.0 {
                    [220, 191, 139]
                } else {
                    [109, 132, 97]
                })
            });
            let folder = shell.campaign().path;
            map.save(folder.join("River.png")).unwrap();
            fs::create_dir_all(folder.join("Old")).unwrap();
            map.save(folder.join("Old/Canal.png")).unwrap();
            let mut nodes = vec![
                json!({"id":"bank","type":"group","label":"North bank","color":"4","x":0,"y":0,"width":680,"height":360}),
                json!({"id":"tide","type":"text","text":"The tide turns at midnight.","color":"#db9d6a","x":20,"y":48,"width":260,"height":90}),
                json!({"id":"map","type":"file","file":"River.png","x":400,"y":48,"width":240,"height":160}),
                json!({"id":"url","type":"link","url":"https://example.org/river","x":20,"y":168,"width":260,"height":64}),
                json!({"id":"here","type":"file","file":"Setting.md","x":20,"y":268,"width":250,"height":60}),
                json!({"id":"there","type":"file","file":"Powers/Verori.md","color":"6","x":360,"y":268,"width":250,"height":60}),
            ];
            for (text, x, y) in [
                ("South bank", 0, 660),
                ("The ford", 1120, 0),
                ("A ruined mill", 0, 1200),
                ("A path east", 2050, 0),
            ] {
                nodes.push(json!({"id":text, "type":"text","text":text,"x":x,"y":y,"width":200,"height":80}));
            }
            let edges = json!([
                {"id":"cross","fromNode":"here","toNode":"there"},
                {"id":"read","fromNode":"tide","toNode":"map"}
            ]);
            write(
                shell,
                BOARD,
                &json!({"nodes":nodes,"edges":edges}).to_string(),
            );
            shell.reload_index(None);
            shell.click_through(&["World", "Canvases"]);
            shell.wait(SECOND);
        },
        |shell| {
            let area = shell.expect_unclipped("Canvas area");
            let note = shell
                .expect_unclipped("Canvas card Setting")
                .dilate(FOCUS_WIDTH);
            assert!(
                note.size == gpui::size(px(250.), px(60.))
                    && shell.has_text(|text| text.contains("The tide turns at midnight."))
                    && shell.has_text(|text| text.contains("North bank"))
                    && shell.bounds("Canvas item River.png").is_some()
                    && shell.bounds("https://example.org/river").is_some(),
                "the imported items and the small file card share the board at their own sizes: {note:?}"
            );
            let count = whole_targets("Canvas item ", area);
            let original = read(shell, BOARD);
            let mut short: serde_json::Value = serde_json::from_str(&original).unwrap();
            short["nodes"][1]["height"] = json!(48);
            short["nodes"][1]["text"] = json!("[[Setting]]");
            write(shell, BOARD, &short.to_string());
            shell.focus_window_again();
            let link = shell.expect_unclipped(Query::link("Setting"));
            assert!(link.size.height >= px(24.) && link.size.width >= px(24.));
            shell.capture_step("world-canvas-text__one-line");

            // Compare the actual ink, not the unclipped line boxes reported by Markdown.
            // The last card has room for the full Display line with both insets.
            let headings = [("short", 44), ("middle", 48), ("full", 56)];
            let nodes = short["nodes"].as_array_mut().unwrap();
            nodes.retain(|node| node["id"] != "tide" && node["id"] != "url");
            for (i, (id, height)) in headings.iter().enumerate() {
                nodes.push(json!({"id":id, "type":"text", "text":"# Harpy",
                    "x":20, "y":48 + 60 * i, "width":260, "height":height}));
            }
            short["edges"] = json!([]);
            write(shell, BOARD, &short.to_string());
            shell.focus_window_again();
            shell.capture_layout("world-canvas-text__headings");
            let picture = shell.screenshot();
            let ink = headings.map(|(id, _)| {
                let text = shell.expect_bounds(&format!("Canvas text {id}"), "the heading");
                let line = Type::Display.line_px().as_f32() as usize;
                (0..line)
                    .filter(|y| {
                        let at = text.origin + point(px(0.), px(*y as f32));
                        let row = gpui::Bounds::new(at, gpui::size(px(120.), px(1.)));
                        shell.paints(&picture, row, crate::gui::theme::colors().text)
                    })
                    .count()
            });
            assert!(ink[2] > 0, "the reference heading has ink");
            assert_eq!(
                ink, [ink[2]; 3],
                "visible rows of Harpy at 44, 48 and 56 px"
            );
            write(shell, BOARD, &original);
            shell.focus_window_again();
            let tide = "Canvas item The tide turns at midnight.";
            shell.screen_reader();
            shell.accessible("Group", "Canvas Low water");
            shell.accessible("Group", "Canvas item North bank");
            shell.accessible("Group", "Canvas item River.png");
            shell.accessible("Group", "Canvas item https://example.org/river");
            shell.accessible("Link", "https://example.org/river");
            let group = shell.text_bounds(|s| s == "North bank").unwrap();
            shell.click_at_count(group.center(), 2);
            shell.replace_in("Group name", "West bank");
            let outside = original.replace("North bank", "Upper bank");
            write(shell, BOARD, &outside);
            shell.press("enter");
            shell.capture_layout("world-canvas__group-conflict");
            shell.expect_unclipped("Replace name");
            shell.expect_words("The name changed to “Upper bank”.");
            shell.expect_unclipped("Cancel");
            assert_eq!(
                shell.accessible("TextInput", "Group name")["description"],
                "The name changed to “Upper bank”."
            );
            let room = shell.expect_unclipped("Canvas area");
            let comparing = whole_targets("Canvas item ", room);
            shell.click("Cancel");
            assert_eq!(read(shell, BOARD), outside);
            write(shell, BOARD, &original);
            shell.focus_window_again();
            shell.click(tide);
            shell.expect_accessible_focus(tide);
            let grip = shell
                .expect_unclipped("Resize The tide turns at midnight.")
                .center();
            let to = grip + point(px(48.), px(16.));
            shell.hold_and_move(grip, to);
            shell.press("escape");
            shell.release(to);
            assert_eq!(read(shell, BOARD), original, "Escape cancels the resize");
            shell.click(tide);
            shell.drag(grip, to);
            let saved = board(shell);
            let resized = saved.card("tide").unwrap();
            assert_eq!((resized.width, resized.height), (308, 106));
            shell.click("Undo resize card");
            assert_eq!(read(shell, BOARD), original);
            shell.click(tide);
            shell.press("ctrl-shift-right");
            assert_eq!(board(shell).card("tide").unwrap().width, 276);
            shell.press("ctrl-z");
            assert_eq!(read(shell, BOARD), original);
            shell.click(tide);
            shell.press("shift-f10");
            shell.click(Query::menu("Card colour…"));
            for name in [
                "No colour",
                "Red",
                "Orange",
                "Yellow",
                "Green",
                "Cyan",
                "Purple",
            ] {
                shell.expect_unclipped(Query::menu(name));
            }
            shell.press("end enter");
            let purple = read(shell, BOARD);
            let mut expected: serde_json::Value = serde_json::from_str(&original).unwrap();
            expected["nodes"][1]["color"] = json!("6");
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&purple).unwrap(),
                expected
            );
            assert_eq!(selected(shell).as_deref(), Some("tide"));
            let bar = shell.expect_unclipped("Canvas actions");
            let group = shell.text_bounds(|words| words == "North bank").unwrap();
            assert!(
                !bar.intersects(&group),
                "keep the group name visible: {bar:?} over {group:?}"
            );
            assert!(shell.expect_unclipped("Draw arrow").left() - bar.left() < S);
            shell.capture_step("world-canvas-colour__selected");
            shell.right_click(tide);
            shell.click(Query::menu("Card colour…"));
            shell.capture_step("world-canvas-colour__choices");
            shell.click(Query::menu("No colour"));
            assert!(board(shell).card("tide").unwrap().color.is_none());
            shell.click("Undo change card colour");
            assert_eq!(read(shell, BOARD), purple);
            shell.press("ctrl-z");
            assert_eq!(read(shell, BOARD), original, "restore the custom colour");
            if shell.size() == gpui::size(px(960.), px(640.)) {
                shell.right_click("Canvas item River.png");
                shell.expect_unclipped(Query::menu("Remove from canvas"));
                shell.capture_step("world-canvas-imported__menu");
                shell.click(Query::menu("Card colour…"));
                shell.click(Query::menu("Yellow"));
                assert_eq!(
                    board(shell).card("map").unwrap().color.as_deref(),
                    Some("3")
                );
                shell.press("ctrl-z");
                assert_eq!(read(shell, BOARD), original);
                shell.press("ctrl-shift-z");
                assert_eq!(
                    board(shell).card("map").unwrap().color.as_deref(),
                    Some("3")
                );
                shell.right_click("Canvas item River.png");
                shell.click(Query::menu("Card colour…"));
                write_unseen(shell, &original);
                shell.click(Query::menu("Green"));
                shell.expect_contains("Low water.canvas changed");
                assert_eq!(read(shell, BOARD), original);
                shell.press("escape escape");
                imported_cards_act_as_the_others(shell, &original);
            }
            shell.press("escape");
            let mut compact: serde_json::Value = serde_json::from_str(&original).unwrap();
            compact["nodes"].as_array_mut().unwrap().push(json!({
                "id":"label","type":"text","text":"Low tide","x":290,"y":170,"width":120,"height":24
            }));
            write(shell, BOARD, &compact.to_string());
            shell.focus_window_again();
            shell.click("Canvas item Low tide");
            shell.press("enter ctrl-a");
            shell.insert_text("Slack tide");
            let editor = shell.expect_unclipped("Text card editor");
            assert!(
                editor.size.height >= Type::Body.line_px() + S * 2.,
                "a compact label needs one whole line: {editor:?}"
            );
            shell.capture_step("world-canvas-text__compact");
            shell.click("Done");
            let saved = board(shell);
            let label = saved.card("label").unwrap();
            assert_eq!(
                (label.caption(), label.width, label.height),
                ("Slack tide", 120, 24)
            );
            write(shell, BOARD, &original);
            shell.focus_window_again();
            shell.right_click(tide);
            shell.expect_unclipped(Query::menu("Edit text"));
            shell.expect_unclipped(Query::menu("Make a World note…"));
            shell.capture_step("world-canvas-text__menu");
            shell.click(Query::menu("Make a World note…"));
            shell.expect_unclipped("World note name");
            shell.expect_unclipped("Make note");
            shell.capture_step("world-canvas-text__name");
            shell.replace_in("World note name", "Midnight");
            shell.click("Make note");
            let saved = board(shell);
            let file = &saved.card("tide").unwrap().file;
            assert_eq!(
                read(shell, file),
                "# Midnight\n\nThe tide turns at midnight."
            );
            let mut expected: serde_json::Value = serde_json::from_str(&original).unwrap();
            let node = &mut expected["nodes"][1];
            node["type"] = json!("file");
            node["file"] = json!(file);
            node.as_object_mut().unwrap().remove("text");
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&read(shell, BOARD)).unwrap(),
                expected
            );
            let midnight = shell.expect_unclipped("Canvas card Midnight");
            let words = shell.expect_text(Query::from("The tide turns at midnight."));
            assert!(
                midnight.contains(&words.center()),
                "the converted card still shows its words"
            );
            shell.expect_words("Created Midnight.");
            shell.capture_step("world-canvas-text__converted");
            shell.press("ctrl-z");
            assert_eq!(read(shell, BOARD), original);
            assert!(!shell.campaign().path.join(file).exists());
            shell.right_click(tide);
            shell.click(Query::menu("Edit text"));
            let edit = shell.expect_unclipped("Text card editor");
            assert_eq!(edit.dilate(FOCUS_WIDTH).size, gpui::size(px(260.), px(90.)));
            shell.press("ctrl-end");
            shell.insert_text(&"\nMore".repeat(12));
            shell.press("escape");
            assert_eq!(board(shell).card("tide").unwrap().height, 90);
            shell.press("enter ctrl-a");
            shell.insert_text("Dawn");
            shell.press("escape");
            assert_eq!(board(shell).card("tide").unwrap().height, 90);
            shell.press("enter ctrl-a");
            shell.insert_text("Midday");
            write(shell, BOARD, &original);
            shell.advance_clock(SECOND * 2);
            shell.settle();
            shell.expect_unclipped(crate::design::RELOAD_DRAFT);
            shell.capture_step("world-canvas-text__compare");
            shell.click(crate::design::RELOAD_DRAFT);
            // Opening another card keeps Undo until the first edit. A save leaves the visit open.
            pick_card(shell, "South bank");
            shell.press("enter");
            shell.expect_unclipped("Undo discard text · Low water · Midday");
            shell.expect_unclipped("id:canvas-toolbar-undo");
            shell.insert_text(" today");
            shell.settle();
            shell.expect_unclipped("Text card · Edited");
            shell.expect_no_target("id:canvas-toolbar-undo", "the DM is editing another card");
            shell.expect_no_target("Window results", "the draft stays in Recent actions");
            shell.capture_step("world-canvas-obsidian__edit-after-discard");
            shell.press("ctrl-z ctrl-a ctrl-c");
            shell.expect_clipboard("South bank", "Undo acts on the words in the editor");
            shell.press("ctrl-shift-z ctrl-s");
            shell.settle();
            shell.expect_unclipped("Text card · Saved");
            shell.expect_no_target(
                "Undo discard text · Low water · Midday",
                "the same visit continues after Save",
            );
            assert!(read(shell, BOARD).contains("South bank today"));
            shell.press("escape ctrl-z");
            assert_eq!(read(shell, BOARD), original);
            shell.click("Undo discard text · Low water · Midday");
            shell.press("ctrl-shift-z");
            shell.expect_no_target("Review text", "Redo discards only this draft");
            shell.press("ctrl-z");
            shell.click("Review text");
            shell.click("Copy my draft");
            shell.expect_clipboard("Midday", "Undo of discard restores the edited card");
            shell.click(crate::design::RELOAD_DRAFT);
            shell.click("Fit");
            shell.capture_step("world-canvas-obsidian__fit");
            if shell.size() == gpui::size(px(960.), px(640.)) {
                let card = shell.expect_unclipped("Canvas card Setting");
                shell.click("Canvas item River.png");
                shell.expect_no_target("Full-size image", "the first click selects the card");
                shell.click("River.png");
                let image = shell.expect_unclipped("Full-size image");
                let ctrl = gpui::Modifiers::control();
                shell.scroll(
                    image.center(),
                    gpui::ScrollDelta::Pixels(point(px(0.), px(40.))),
                    ctrl,
                );
                assert!(shell.expect_unclipped("Full-size image").size.width > image.size.width);
                shell.press("escape");
                assert_eq!(shell.expect_unclipped("Canvas card Setting"), card);
                shell.press("escape");
                shell.click_starting("Actual size");
                shell.click("Card Setting");
                shell.press("shift-f10");
                shell.capture("world-canvas-obsidian__compact-menu__960x640");
                assert!(
                    shell.has_target("Arrow to Verori…"),
                    "a short card keeps its arrow in its menu"
                );
                shell.press("escape");
                shell.click("Card Setting");
                let dot = shell
                    .expect_unclipped("Drag from bottom of Setting")
                    .center();
                let group = shell.expect_unclipped("Canvas item North bank");
                let gap = group.origin + point(px(330.), px(100.));
                let before = read(shell, BOARD);
                shell.drag(dot, gap);
                shell.expect_unclipped("Find or create a note to link from Setting");
                shell.press("escape");
                assert_eq!(read(shell, BOARD), before);
                shell.drag(dot, gap);
                shell.type_text("Verori");
                shell.press("enter");
                let linked = board(shell);
                assert_eq!(linked.cards().len(), 10);
                assert_eq!(linked.edges().last().unwrap().to, "there");
                shell.click("Undo add arrow “Arrow 2 · Setting → Verori”");
                assert_eq!(read(shell, BOARD), before);
                shell.click("Card Setting");
                shell.drag(dot, group.origin + point(px(80.), px(10.)));
                assert_eq!(board(shell).edges().last().unwrap().to, "bank");
                shell.click("Undo add arrow “Setting → North bank”");
                assert_eq!(read(shell, BOARD), before);
                let mut doc: serde_json::Value = serde_json::from_str(&read(shell, BOARD)).unwrap();
                let nodes = &mut doc["nodes"];
                nodes[0]["background"] = json!("Canal.png");
                nodes[1]["text"] = json!(format!(
                    "{}The ferry leaves.",
                    "Wait for the tide.\n".repeat(12)
                ));
                nodes[2]["file"] = json!("Canal.png");
                nodes[4]["height"] = json!(160);
                write(shell, BOARD, &doc.to_string());
                shell.focus_window_again();
                assert!(
                    shell.has_text(|text| text.contains("Image not found: Canal.png")),
                    "a picture in another folder cannot replace a missing picture"
                );
                shell.click("Canvas item Canal.png");
                assert_eq!(selected(shell).as_deref(), Some("map"));
                shell.expect_no_target("Canal.png", "a missing picture does not open");
                shell.click("Card Setting");
                shell.press("ctrl-alt-up ctrl-alt-up");
                assert_eq!(
                    selected(shell).as_deref(),
                    Some("tide"),
                    "navigation continues through a web card"
                );
                let before = shell.expect_bounds("Canvas text tide", "the full passage");
                shell.press("tab end");
                let after = shell.expect_bounds("Canvas text tide", "the full passage");
                let text = shell.expect_unclipped("Canvas item Wait for the tide.");
                shell.capture("world-canvas-obsidian__reading__960x640");
                assert!(
                    before.bottom() > text.bottom()
                        && after.bottom() <= text.bottom()
                        && after.bottom() > text.top(),
                    "the reading keys reveal the end of the imported text: {before:?} {after:?} {text:?}"
                );
                shell.click("Card Setting");
                shell.press("enter");
                assert!(
                    shell.has_target("Canvas note text"),
                    "an arrow leaves all the room for the editor"
                );
                shell.press("escape");
                doc["edges"].as_array_mut().unwrap().remove(0);
                write(shell, BOARD, &doc.to_string());
                shell.focus_window_again();
                shell.click("Card Setting");
                shell.press("enter");
                assert!(
                    shell.has_target("Canvas note text"),
                    "without the arrow the same card fits the editor"
                );
                shell.press("escape");
                let examined = |shell: &mut Shell| {
                    shell.read(|root| root.pages.canvas.tab().unwrap().view.examined())
                };
                doc["nodes"][0]["width"] = json!(50000);
                write(shell, BOARD, &doc.to_string());
                shell.focus_window_again();
                let before = examined(shell);
                for i in 0..100 {
                    doc["nodes"].as_array_mut().unwrap().push(json!({
                        "id":format!("group{i}"), "type":"group", "label":"Far bank",
                        "x":4000+300*i, "y":0, "width":280, "height":200
                    }));
                    doc["nodes"].as_array_mut().unwrap().push(json!({
                        "id":format!("far{i}"), "type":"text", "text":"Far away", "x": 4000+300*i,
                        "y":0, "width":200, "height":80
                    }));
                    doc["nodes"].as_array_mut().unwrap().push(json!({
                        "id":format!("note{i}"), "type":"file", "file":format!("Far {i}.md"),
                        "x":4000+300*i, "y":100, "width":200, "height":80
                    }));
                }
                write(shell, BOARD, &doc.to_string());
                shell.focus_window_again();
                assert!(
                    before > 1
                        && before == examined(shell)
                        && shell.read(|root| super::board(root).unwrap().cards().len()) == 310,
                    "a large group does not add distant cards to the view search: {before} {}",
                    examined(shell)
                );
                shell.click("Card Setting");
                shell.press("ctrl-a");
                let start = shell.expect_unclipped("Card Setting").center();
                let end = start + point(px(19.), px(15.));
                drag_exactly(shell, start, end);
                assert_eq!(shell.expect_unclipped("Card Setting").center(), end);
                assert!(
                    (1..=2 * before).contains(&examined(shell)),
                    "offscreen cards stay in the grid"
                );
                shell.press("escape");
                shell.release(end);
                // The snap of one card also reads only the cards in view.
                shell.press("escape");
                let snapped = |shell: &mut Shell| {
                    shell.read(|root| root.pages.canvas.tab().unwrap().view.snapped())
                };
                assert_eq!(snapped(shell), 0, "Ctrl reads no other card");
                shell.hold_and_move(start, end);
                assert!((1..=before).contains(&snapped(shell)), "{}", snapped(shell));
                shell.press("escape");
                shell.release(end);
                shell.click("Card Setting");
                shell.press("ctrl-a");
                let edge = shell.expect_bounds("Resize the height of Setting", "the edge");
                let edge = edge.origin + point(px(30.), px(12.));
                shell.hold_and_move(edge, edge + point(px(0.), px(20.)));
                let names = crate::gui::kit::probe::names();
                let drawn = names.iter().filter(|name| *name == "Selection preview");
                assert!(
                    (1..=before).contains(&drawn.count()),
                    "a resize of all the cards draws those in view"
                );
                shell.press("escape");
                shell.release(edge);
                shell.press("escape");
            }
            shell.click_starting("Actual size");
            let imported = read(shell, BOARD);
            let mut doc: serde_json::Value = serde_json::from_str(&imported).unwrap();
            let long = "Clues hidden below the old tower on the far bank of the river";
            doc["nodes"] = json!([
                {"id":"here","type":"file","file":"Setting.md","x":0,"y":0,"width":260,"height":180},
                {"id":"group","type":"group","x":300,"y":0,"width":180,"height":180},
                {"id":"empty","type":"text","text":" ","x":500,"y":0,"width":160,"height":120},
                {"id":"right","type":"text","text":"Clues\nTwo","x":300,"y":200,"width":180,"height":100},
                {"id":"left","type":"text","text":"Clues\nOne","x":0,"y":200,"width":180,"height":100},
                {"id":"south","type":"text","text":long,"x":0,"y":600,"width":180,"height":100},
                {"id":"north","type":"text","text":long,"x":300,"y":400,"width":180,"height":100}
            ]);
            doc["edges"] = json!([]);
            write(shell, BOARD, &doc.to_string());
            shell.focus_window_again();
            for name in ["Unnamed group", "Empty card", "Clues 1", "Clues 2"] {
                shell.accessible("Group", &format!("Canvas item {name}"));
            }
            let undo = shell.expect_unclipped("Undo discard text · Low water · Midday");
            let clear_clue = |shell: &mut Shell, id| {
                shell.settle();
                let words = shell.expect_unclipped(&format!("Canvas text {id}"));
                let result = shell.bounds("Window results");
                assert!(
                    !undo.intersects(&words) && !result.is_some_and(|r| r.intersects(&words)),
                    "the discard must leave the clue clear: {words:?}, {undo:?}, {result:?}"
                );
                assert_eq!(
                    shell.expect_unclipped("Undo discard text · Low water · Midday"),
                    undo
                );
            };
            for arrow in [false, true] {
                if arrow {
                    shell.click("Card Setting");
                    shell.press("a");
                } else {
                    shell.click("Find a card");
                }
                for name in ["Unnamed group", "Empty card"] {
                    shell.expect_words(name);
                }
                let mut last = px(0.);
                for (title, ids) in [("Clues", ["left", "right"]), (long, ["north", "south"])] {
                    for (number, id) in ["1", "2"].into_iter().zip(ids) {
                        let row = shell.expect_unclipped(&format!("{title} {number}"));
                        // The same words can be visible on the board behind the list.
                        let mut part = |words: &str| {
                            shell.expect_text(Query::child(
                                "canvas-cards",
                                format!("row:{id:?}"),
                                words,
                            ))
                        };
                        let name = part(title);
                        let n = part(number);
                        assert!(
                            name.size.width > px(24.)
                                && name.right() <= n.left()
                                && row.contains(&n.center())
                                && n.right() <= row.right()
                                && n.size.width >= px(7.),
                            "{id}: {name:?} {n:?} in {row:?}"
                        );
                        assert!(row.top() > last, "both pickers follow board order");
                        last = row.top();
                    }
                }
                if arrow {
                    shell.press("escape escape");
                } else {
                    shell.capture_step("world-canvas-obsidian__names");
                    // Choose the visible first line without jumping to the card in the list.
                    shell.press("escape");
                    let clue = shell.expect_unclipped("Canvas text north");
                    shell.click_at(point(clue.center().x, clue.top() + XS));
                    assert_eq!(selected(shell).as_deref(), Some("north"));
                    shell.click("Find a card");
                    shell.capture_step("world-canvas-obsidian__compare-clues");
                    clear_clue(shell, "north");
                    shell.click("Clues 2");
                    assert_eq!(selected(shell).as_deref(), Some("right"));
                    shell.expect_accessible_focus("Canvas item Clues 2");
                    clear_clue(shell, "right");
                    let clue = shell.expect_unclipped("Canvas text right");
                    shell.click("Find a card");
                    shell.expect_unclipped("Clues 2");
                    let menu = probe::layout::menu_bounds().expect("Find a card is open");
                    assert_eq!(shell.expect_unclipped("Canvas text right"), clue);
                    assert!(
                        !menu.intersects(&clue),
                        "compare the selected clue at {clue:?} with the list at {menu:?}"
                    );
                    shell.capture_step("world-canvas-obsidian__compare-right");
                    shell.press("escape");
                }
            }
            if shell.size().width == px(1200.) {
                // A draft action already shown here must not appear over another board.
                let other = "Canvases/Upstream.canvas";
                let words = r#"{"nodes":[],"edges":[]}"#;
                write(shell, other, words);
                shell.choose_menu("More actions for Low water", "Reload canvases");
                shell.click("Upstream");
                shell.settle();
                shell.expect_unclipped("More actions for Upstream");
                shell.expect_no_target("Window results", "the discard belongs to Low water");
                shell.click("Low water");
                shell.expect_unclipped("Undo discard text · Low water · Midday");
                splat_campaign::file_batch::remove_read(
                    &shell.campaign().path.join(other),
                    words.as_bytes(),
                )
                .unwrap();
                shell.choose_menu("More actions for Low water", "Reload canvases");
                shell.expect_no_target("Upstream", "the extra canvas is gone");
                // A move takes the toolbar. The earlier discard must not return over the clues.
                let before = read(shell, BOARD);
                shell.click("Card Setting");
                shell.press("right");
                shell.settle();
                assert_ne!(read(shell, BOARD), before);
                shell.expect_unclipped("Undo move card");
                shell.expect_no_target("Window results", "the discard was already shown");
                shell.click("Undo move card");
                assert_eq!(read(shell, BOARD), before);
            }
            doc["nodes"].as_array_mut().unwrap().truncate(1);
            let report = "Reports from the lighthouse on the northern shore of the island";
            for folder in ["West", "East"] {
                let file = format!("{folder}/{report}.md");
                write(shell, &file, "The light is out.");
                doc["nodes"].as_array_mut().unwrap().push(json!({
                    "id":folder,"type":"file","file":file,"x":0,"y":800,"width":180,"height":100
                }));
            }
            let narrow = shell.size() == gpui::size(px(960.), px(640.));
            let ruins = "The Ruins of the Sunken Temple";
            let keeper = "The keeper of the old lighthouse";
            let typed = |file: &str, name: &str, kind: &str| {
                let id = stable_id(file);
                format!(
                    "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: world\nsplat_name: {name}\n\
                     splat_type: {kind}\n---\n\nBy the river.\n"
                )
            };
            if narrow {
                for (id, side) in [("west", "West"), ("first", "East"), ("second", "East")] {
                    let file = format!("{ruins} - {side}/Inn.md");
                    write(shell, &file, "An inn.");
                    doc["nodes"].as_array_mut().unwrap().push(json!({
                        "id":id,"type":"file","file":file,"x":0,"y":900,"width":180,"height":100
                    }));
                }
                for side in ["East", "West"] {
                    let file = format!("{ruins} - {side}/{keeper}.md");
                    write(shell, &file, &typed(&file, keeper, "lore"));
                    doc["nodes"].as_array_mut().unwrap().push(json!({
                        "id":format!("keeper {side}"),"type":"file","file":file,"x":0,"y":900,"width":180,"height":100
                    }));
                    let file = format!("{side}/Locations/Places of Interest/Barn.md");
                    write(shell, &file, "A barn.");
                    doc["nodes"].as_array_mut().unwrap().push(json!({
                        "id":format!("barn {side}"),"type":"file","file":file,"x":0,"y":900,"width":180,"height":100
                    }));
                    for kind in ["Shops", "Taverns"] {
                        let file = format!("{side}/{kind}/By the river/Old/Mill.md");
                        // One of them has a type, which takes room in its row.
                        let words = match file.starts_with("West/Taverns") {
                            true => typed(&file, "Mill", "location"),
                            false => "A mill.".to_owned(),
                        };
                        write(shell, &file, &words);
                        doc["nodes"].as_array_mut().unwrap().push(json!({
                            "id":file,"type":"file","file":file,"x":0,"y":900,"width":180,"height":100
                        }));
                    }
                }
            }
            write(shell, BOARD, &doc.to_string());
            shell.reload_index(None);
            shell.focus_window_again();
            for arrow in [false, true] {
                if arrow {
                    shell.click("Card Setting");
                    shell.press("a");
                    shell.type_text("Reports");
                } else {
                    shell.click("Find a card");
                }
                for folder in ["West", "East"] {
                    let suffix = format!("({folder})");
                    let row = shell.expect_unclipped(&format!("{report} {suffix}"));
                    let mut part = |words: &str| {
                        shell.expect_text(Query::child(
                            "canvas-cards",
                            format!("row:{folder:?}"),
                            words,
                        ))
                    };
                    let name = part(report);
                    let end = part(&suffix);
                    assert!(
                        name.size.width > px(24.)
                            && name.right() <= end.left()
                            && row.contains(&end.center())
                            && end.size.width >= px(36.)
                            && end.right() <= row.right()
                    );
                }
                if !arrow && narrow {
                    let picture = shell.capture_pixels("long-folders__960x640");
                    let scale = picture.width() as f32 / 960.;
                    let pixel = |n| (f32::from(n) * scale).round() as u32;
                    // The text probe reports the whole string even when the row cuts it.
                    // Compare the ink at the end of each suffix, inside its visible box.
                    let mut marks = Vec::new();
                    for (id, end) in [
                        ("west", "West)"),
                        ("first", "East) 1"),
                        ("second", "East) 2"),
                    ] {
                        let suffix = format!("({ruins} - {end}");
                        let row = shell.expect_unclipped(&format!("Inn {suffix}"));
                        let part = shell.expect_text(Query::child(
                            "canvas-cards",
                            format!("row:{id:?}"),
                            &suffix,
                        ));
                        assert!(part.right() <= row.right() && part.size.width >= px(60.));
                        let mut ink = Vec::new();
                        for y in pixel(part.top())..pixel(part.bottom()) {
                            for x in pixel(part.right() - px(60.))..pixel(part.right()) {
                                ink.push(picture.get_pixel(x, y)[0] > 128);
                            }
                        }
                        assert!(
                            ink.contains(&true) && !marks.contains(&ink),
                            "indistinct {end}"
                        );
                        marks.push(ink);
                    }
                    shell.insert_text("Barn");
                    for name in ["Barn (East/…)", "Barn (West/…)"] {
                        shell.expect_unclipped(name);
                    }
                    shell.press("ctrl-a");
                    shell.insert_text("keeper");
                    for side in ["East", "West"] {
                        let suffix = format!("({ruins} - {side})");
                        let row = shell.expect_unclipped(&format!("{keeper} {suffix} · Lore"));
                        let [name, end, kind] = [keeper, &suffix, "Lore"].map(|words| {
                            let row = format!("row:{:?}", format!("keeper {side}"));
                            shell.expect_text(Query::child("canvas-cards", row, words))
                        });
                        // The long name gives way first, and the folder gets the room.
                        assert!(
                            name.size.width > px(24.)
                                && name.size.width < px(50.)
                                && end.size.width > name.size.width * 2.
                                && name.right() <= end.left()
                                && end.right() <= kind.left()
                                && kind.right() <= row.right(),
                            "{name:?} {end:?} {kind:?} in {row:?}"
                        );
                    }
                    shell.capture("long-name-and-folder__960x640");
                    shell.press("ctrl-a");
                    shell.insert_text("Mill");
                    for folder in ["East/Shops", "East/Taverns", "West/Shops"] {
                        shell.expect_unclipped(&format!("Mill ({folder}/…)"));
                    }
                    shell.expect_unclipped("Mill (West/Taverns/…) · Location");
                    let picture = shell.capture_pixels("same-names__960x640");
                    for folder in ["East/Shops", "East/Taverns", "West/Shops", "West/Taverns"] {
                        let file = format!("{folder}/By the river/Old/Mill.md");
                        let row = format!("row:{file:?}");
                        let suffix = format!("({folder}/…)");
                        let part = shell.expect_text(Query::child("canvas-cards", row, &suffix));
                        // A cut suffix starts with the low dots of "…", not with a bracket.
                        let mut start = (pixel(part.top())..pixel(part.center().y)).flat_map(|y| {
                            (pixel(part.left())..pixel(part.left() + px(5.))).map(move |x| (x, y))
                        });
                        assert!(
                            start.any(|(x, y)| picture.get_pixel(x, y)[0] > 128),
                            "the row has room for {suffix}"
                        );
                    }
                }
                if arrow {
                    shell.capture_step("world-canvas-obsidian__folders");
                    shell.press("ctrl-a backspace escape escape");
                    shell.expect_unclipped("Find a card");
                } else {
                    shell.press("escape");
                }
            }
            write(shell, BOARD, &imported);
            shell.focus_window_again();
            board(shell).add("Tiny.md", None, 60000, 0, 60, 60).unwrap();
            shell.focus_window_again();
            shell.click("Fit");
            shell.expect_unclipped("Card Tiny.md");
            let link = shell.expect_unclipped("https://example.org/river");
            assert!(
                link.size.width >= px(24.) && link.size.height >= px(24.),
                "{link:?}"
            );
            (count, comparing)
        },
    );
    let comparing = views.map(|view| view.1);
    assert!(
        comparing.minimum < comparing.narrow
            && comparing.compact < comparing.desktop
            && comparing.desktop < comparing.full_4k,
        "more cards below the group comparison: {comparing:?}"
    );
    let views = views.map(|view| view.0);
    assert!(
        views.minimum < views.narrow
            && views.narrow < views.desktop
            && views.desktop < views.tall
            && views.tall < views.full_4k,
        "extra height and width each reveal more imported cards: {views:?}"
    );
}

#[test]
fn note_actions_at_both_card_sizes() {
    let views = crate::gui::harness::layouts("canvas-note-actions", Seed::Campaign, |shell| {
        low_water(shell);
        shell.click_through(&["World", "Canvases"]);
        note_actions(shell);
        let area = shell.expect_unclipped("Canvas area");
        whole_targets("Canvas card ", area)
    });
    assert!(
        views.compact < views.desktop && views.desktop < views.full_4k,
        "more cards fit beside the plan: {views:?}"
    );
    assert!(
        views.minimum < views.narrow && views.narrow < views.desktop && views.desktop < views.tall,
        "a taller or wider canvas shows more whole cards {views:?}"
    );
}

fn note_actions(shell: &mut Shell) {
    shell.screen_reader();
    let mut doc: serde_json::Value = serde_json::from_str(&read(shell, BOARD)).unwrap();
    let clear = |shell: &mut Shell, name: &str| {
        shell.settle();
        let bar = shell
            .expect_unclipped("Canvas actions")
            .dilate(HAIRLINE_WIDTH);
        let card = shell
            .expect_unclipped(&format!("Canvas card {name}"))
            .dilate(FOCUS_WIDTH);
        assert!(
            !bar.intersects(&card),
            "keep the selected card clear of the bar: {card:?} {bar:?}"
        );
    };
    for session in [false, true] {
        if session {
            new_session_on_page(shell, "The last ferry");
            shell.choose_menu("Left panel view", "Canvas");
        }
        for (width, height) in [(276, 280), (140, 60)] {
            for (file, name) in [(MARA, "Mara Venn"), ("Gone.md", "Gone.md")] {
                let title = &*format!("Card {name}");
                let present = file == MARA;
                let node = &mut doc["nodes"][0];
                node["width"] = json!(width);
                node["height"] = json!(height);
                node["file"] = json!(file);
                write(shell, BOARD, &doc.to_string());
                shell.focus_window_again();
                if width == 140 && !present {
                    let card = shell.expect_unclipped("Canvas card Gone.md");
                    let status = shell.expect_text("Missing note".into());
                    assert!(card.contains(&status.center()));
                }
                if width == 140 || !present {
                    let at = shell.expect_unclipped(title).center()
                        + point(px(0.), if width == 140 { px(30.) } else { px(50.) });
                    shell.click_at(at);
                    assert_eq!(selected(shell).as_deref(), Some("mara"));
                    shell.click_at_with(at, gpui::Modifiers::shift());
                    assert!(selected(shell).is_none());
                }
                shell.right_click(title);
                if !present {
                    let why = "Reconnect the note first.";
                    assert_eq!(shell.visible_words().filter(|s| s == why).count(), 1);
                    for label in ["Copy note", "Copy note file", "Copy note link"] {
                        shell.accessible("MenuItem", &format!("{label}. {why}"));
                    }
                }
                if session && width == 140 {
                    shell.capture_step(if present {
                        "session-canvas__insert-menu"
                    } else {
                        "session-canvas__reconnect-menu"
                    });
                }
                if width == 140 {
                    clear(shell, name);
                }
                let has = |name| Query::menu(name).starting().is_some();
                assert!(
                    has("Card colour…")
                        && has("Draw arrow")
                        && has("Edit note") == (present && width == 276)
                        && has("Open in World") == present
                        && has("Insert link") == (session && present)
                        && has("Reconnect") != present
                        && has("Remove from canvas")
                        && has("Arrow to Fallow Reach · Goes home?…")
                        && shell.has_target("Copy note")
                        && shell.has_target("Copy note link")
                        && shell.has_target("Copy note file"),
                    "the card menu keeps every action: session {session}, width {width}, {file}"
                );
                shell.press("escape");
                assert_eq!(selected(shell).as_deref(), Some("mara"));
                assert_eq!(probe::focused().unwrap().0, shell.expect_unclipped(title));
                if width == 140 {
                    clear(shell, name);
                    let handle = shell.expect_unclipped(title);
                    let words = shell.expect_text(Query::under("canvas-header-mara", name));
                    assert!(
                        words.left() >= handle.left() + FOCUS_WIDTH
                            && words.right() <= handle.right() - FOCUS_WIDTH,
                        "the compact title stays inside its ring: {words:?} in {handle:?}"
                    );
                    if present {
                        shell.capture_step(if session {
                            "session-canvas__selected"
                        } else {
                            "world-canvas__selected"
                        });
                    }
                    shell.press("shift-f10 escape");
                    shell.expect_focus(title);
                    clear(shell, name);
                    if session && present {
                        let card = shell.expect_unclipped("Canvas card Mara Venn");
                        let area = shell.expect_unclipped("Canvas area");
                        shell.click("Find a card");
                        shell.expect_unclipped("Find by name, type or file");
                        let menu = probe::layout::menu_bounds().expect("the open card list");
                        assert_eq!(shell.expect_unclipped("Canvas card Mara Venn"), card);
                        assert!(
                            !menu.intersects(&card)
                                || area.right() - card.right()
                                    < menu.size.width + S + SCROLL_BAR_WIDTH,
                            "leave the selected card clear when the list fits beside it: {menu:?} {card:?} {area:?}"
                        );
                        shell.capture_step("session-canvas__compare-card");
                        shell.press("escape");
                    }
                    if session && !present {
                        // Drag the outer grips to the limits of the viewport. The card's
                        // inner bounds leave out its border and the parts of the grips outside it.
                        let grips = |shell: &mut Shell| {
                            let side = shell.expect_unclipped("Resize the width of Gone.md");
                            let foot = shell.expect_unclipped("Resize the height of Gone.md");
                            shell.expect_unclipped("Resize Gone.md");
                            point(side.right(), foot.bottom())
                        };
                        let from = shell.expect_unclipped(title).center();
                        let area = shell
                            .expect_unclipped("Canvas area")
                            .inset(SCROLL_BAR_WIDTH);
                        let corner = area.bottom_right();
                        let shift = corner - grips(shell);
                        // Ctrl keeps the edges off the lines of the other cards.
                        let exact = gpui::Modifiers::control();
                        shell.mouse(MouseInput::Down, from, Default::default());
                        for part in [0.5, 1.] {
                            shell.mouse(MouseInput::Move, from + shift * part, exact);
                        }
                        assert!(
                            (grips(shell) - corner).magnitude() <= 1.,
                            "the grips follow the drag before release"
                        );
                        shell.capture_step("session-canvas__moving-corner");
                        shell.mouse(MouseInput::Up, from + shift, exact);
                        shell.press("shift-f10 escape");
                        shell.expect_focus(title);
                        clear(shell, name);
                        let moved = grips(shell);
                        assert!((moved - corner).magnitude() <= 1., "{moved:?} {corner:?}");
                        shell.capture_step("session-canvas__corner");
                        let arrow = "Gone.md → Fallow Reach, Goes home?";
                        let label = shell.expect_bounds(arrow, "the label on the curve");
                        let quay = shell.expect_bounds("Canvas card Old quay", "the clue card");
                        assert!(
                            !label.intersects(&quay),
                            "keep the clue on Old quay clear of the label {label:?} {quay:?}"
                        );
                        shell.expect_unclipped(arrow);
                        if shell.size() == gpui::size(px(1200.), px(800.)) {
                            let reach =
                                shell.expect_bounds("Canvas card Fallow Reach", "above Old quay");
                            assert!(
                                label.top() >= reach.bottom() && label.bottom() <= quay.top(),
                                "put the label between the cards {reach:?} {label:?} {quay:?}"
                            );
                            let words = shell.expect_text(Query::from("Goes home?"));
                            assert!(label.contains(&words.center()));
                            shell.click_at(words.center());
                            shell.expect_unclipped("Edit label");
                            shell.press("escape");
                        }
                        if shell.size() == gpui::size(px(960.), px(640.)) {
                            let quay = shell.expect_bounds(
                                "Card Old quay",
                                "the part of the title still in view",
                            );
                            let label = shell.expect_text(Query::from("Goes home?"));
                            assert!(
                                !label.intersects(&quay),
                                "the label {label:?} covers Old quay {quay:?}"
                            );
                            let target =
                                shell.expect_unclipped("Gone.md → Fallow Reach, Goes home?");
                            assert!(target.contains(&label.center()) && !target.intersects(&quay));
                            shell.click_at(label.center());
                            shell.expect_unclipped("Edit label");
                            shell.press("escape");
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn a_session_draft_beside_the_canvas() {
    let mut shell = Shell::sized("session-canvas-prep", Seed::Campaign, 1920., 1080.);
    new_session_on_page(&mut shell, "The crossing");
    let playing = shell.selected_session();
    let live_file = session_file(&mut shell);
    shell.click_through(&["Play session", "Prep"]);
    new_session(&mut shell, "Low water");
    low_water(&mut shell);
    shell.choose_menu("Left panel view", "Canvas");
    let original_plan = note_words(&mut shell);
    let mut wanted = original_plan.clone();
    let mut steps = Vec::new();
    for name in ["Mara Venn", "Fallow Reach", "Mara Venn"] {
        steps.push(wanted.clone());
        shell.click(&*format!("Insert link to {name}"));
        let line = format!("- [[{name}]]");
        crate::sessions::insert_in_plan(&mut wanted, &line).unwrap();
        assert_eq!(
            note_words(&mut shell),
            wanted,
            "one line per link in tonight’s plan"
        );
    }
    assert!(wanted.contains("- [[Mara Venn]]\n- [[Fallow Reach]]\n- [[Mara Venn]]"));
    shell.capture("session-canvas__plan-links__1920x1080");
    shell.insert_text(" arrives");
    let end = wanted.rfind("]]").unwrap() + 2;
    let mut typed = wanted.clone();
    typed.insert_str(end, " arrives");
    assert_eq!(note_words(&mut shell), typed);
    steps.push(wanted);
    for step in steps.into_iter().rev() {
        shell.press("ctrl-z");
        assert_eq!(note_words(&mut shell), step);
    }
    shell.choose_menu("Left panel view", "All sessions");
    shell.update_and_notify(|root| root.app.sessions.gv_note_set(DRAFT));
    let live = fs::read(&live_file).unwrap();
    let original = read(&mut shell, BOARD);
    shell.click("Note text");
    shell.press("ctrl-end shift-left shift-left shift-left shift-left");
    shell.choose_menu("Left panel view", "Canvas");
    shell.click("Edit Mara Venn");
    shell.press("enter");
    shell.press("ctrl-end enter");
    shell.type_text("Nell has the ledger.");
    shell.right_click("Card Mara Venn");
    shell.click("Copy note");
    let copied = shell.clipboard_text().unwrap();
    assert!(copied.trim_end().ends_with("Nell has the ledger."));
    shell.click("Canvas note text");
    shell.press("ctrl-s");
    shell.click("Insert link to Mara Venn");
    assert_eq!(
        note_words(&mut shell),
        DRAFT.replace("Mara", "[[Mara Venn|Mara]]"),
        "the link takes the selection of the draft, held while the card was edited"
    );
    shell.capture("session-canvas__link__1920x1080");
    shell.press("ctrl-z");
    let edited = read(&mut shell, MARA);
    assert_eq!(note_words(&mut shell), DRAFT);
    assert!(edited.contains("Nell has the ledger."), "the card stays");
    assert_eq!(shell.read_app(|app| app.sessions.current()), playing);
    assert_eq!(fs::read(&live_file).unwrap(), live);
    shell.press("ctrl-a");
    shell.click("Insert link to Mara Venn");
    shell.expect_contains("Select words on one line");
    assert_eq!(note_words(&mut shell), DRAFT);

    // A held key moves the card once. Place is a field of the note with its own Undo.
    shell.click("Card Mara Venn");
    let left = shell.expect_unclipped("Card Mara Venn").left();
    let side = shell.expect_bounds("Resize the width of Mara Venn", "its right edge");
    shell.key_down("right");
    shell.key_down("right");
    let moved = shell.expect_unclipped("Card Mara Venn").left();
    assert_eq!(moved, left + px(32.));
    let moved_side = shell.expect_bounds("Resize the width of Mara Venn", "the moving edge");
    assert_eq!(moved_side, side + point(px(32.), px(0.)));
    // The inner part of the handle is over Mara. Fallow Reach covers the far side.
    hover(&mut shell, moved_side.origin + point(XS * 0.5, px(8.)));
    assert_eq!(shell.cursor(), "ResizeLeftRight");
    assert_eq!(read(&mut shell, BOARD), original);
    shell.key_up("right");
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, BOARD), original, "one Undo for the move");
    shell.press("right");
    assert_eq!(board(&mut shell).card("mara").unwrap().x, 16);
    shell.press("enter ctrl-end");
    shell.type_text(" At dusk.");
    let edited = edited.replace("Nell has the ledger.", "Nell has the ledger. At dusk.");
    shell.type_in("Change Place", "Fallow Reach");
    shell.press("enter");
    let closed = !shell.has_target("Canvas note text");
    shell.press("enter");
    let reopened = shell.has_target("Canvas note text");
    shell.press("ctrl-s escape");
    let home = read(&mut shell, MARA);
    assert!(
        closed && reopened && !shell.has_target("Canvas note text") && home.contains("At dusk."),
        "after Place, Enter reopens the draft and Escape closes it: {closed} {reopened} {home}"
    );
    assert!(home.contains("Fallow Reach]]'\nsplat_home: "));
    shell.click("Undo change to Place");
    assert_eq!(
        read(&mut shell, MARA),
        edited,
        "Undo Place keeps the edited prose"
    );

    // Place answers a typed name as in World, and a card makes no new note.
    shell.click("Change Place");
    for (name, why) in [
        (
            "iron factors",
            "“Iron Factors” is not a location. Its type is Faction.",
        ),
        ("Mara Venn", "“Mara Venn” is this note."),
        ("Harbor Gate", "No choices match. Try fewer words."),
    ] {
        shell.press("ctrl-a");
        shell.type_text(name);
        shell.expect_contains(why);
        assert!(
            !shell.has_text(|words| words.starts_with("Create ")),
            "{name}"
        );
        shell.press("enter");
        shell.expect_contains(why);
    }
    shell.press("escape escape");
    assert_eq!(read(&mut shell, MARA), edited, "no name changed the note");
    shell.show_page(crate::Page::Library);
    assert_eq!(shell.library_text(MARA), edited);
    shell.show_page(crate::Page::Sessions);
    shell.click("Card Mara Venn");
    shell.type_in("Change Place", "Fallow Reach");
    shell.press("enter");
    shell.expect_target("Undo change to Place", "the new Place");
    shell.show_page(crate::Page::Library);
    assert_eq!(
        shell.library_text(MARA),
        home,
        "Library missed the card’s new place"
    );
    shell.show_page(crate::Page::Sessions);

    // Neither Undo belongs to another campaign with a canvas of the same name.
    let first = shell.campaign().id;
    let all = shell.read_app(|app| app.campaigns.all().to_vec());
    let second = all.iter().find(|campaign| campaign.id != first).unwrap().id;
    shell.update_and_notify(|root| root.app.campaigns.choose(Some(second)));
    write(&mut shell, BOARD, r#"{"nodes":[{}]}"#);
    new_session_on_page(&mut shell, "High water");
    shell.choose_menu("Left panel view", "Canvas");
    shell.click_through(&["New canvas", "Cancel"]);
    shell.expect_contains("Low water.canvas");
    write(&mut shell, BOARD, "{}");
    shell.click("Reload canvases");
    shell.expect_target("Add note", "the canvas is repaired");
    shell.expect_no_target("Undo move card", "the act of the other campaign");
    shell.update_and_notify(|root| root.app.campaigns.choose(Some(first)));
    shell.click("Session");
    shell.choose_menu("Left panel view", "Canvas");
    shell.click("Card Mara Venn");
    shell.expect_no_target("Undo move card", "a new campaign visit");
    assert_eq!(read(&mut shell, MARA), home, "Place stays");
    shell.expect_no_target("Undo change to Place", "a new campaign visit");
}

#[test]
fn a_card_whose_file_moved_is_reconnected() {
    let mut shell = world("world-canvas-reconnect", 1200., 800.);
    let original = read(&mut shell, BOARD);
    let words = read(&mut shell, MARA);
    let id = stable_id(MARA).to_string();
    let with_id = |of: &str| words.replace(&id, &stable_id(of).to_string());
    // A sync copy has a temporary id, which is never saved on the canvas.
    write(&mut shell, "Notes/Copy.md", &words);
    shell.reload_index(None);
    shell.click("Add note");
    shell.insert_text("Mara Venn");
    shell.press("enter");
    shell.expect_target("Find or create a note", "two notes have this name");
    shell.click("Mara Venn · NPC · Notes/Mara Venn.md");
    shell.expect_contains("shares an ID");
    assert_eq!(read(&mut shell, BOARD), original);
    shell.click("Cancel");
    // The sync gave the path to another note, and moved this one.
    write(
        &mut shell,
        "Notes/Copy.md",
        &words.replace("Mara Venn", "Mara Fell"),
    );
    write(&mut shell, MARA, &with_id("another Mara"));
    shell.reload_index(None);
    shell.expect_no_target("Open Mara Venn in World", "the path has another note");
    shell.expect_unclipped("Card Notes/Mara Venn.md");
    // Sync can repair the ID without changing the path, or move the
    // reference without changing its ID. Neither is the choice we saw.
    for outside in [
        original.replace(&id, &stable_id("another Mara").to_string()),
        original.replace(MARA, "Notes/Other path.md"),
    ] {
        assert_ne!(outside, original);
        shell.click("Reconnect");
        assert_eq!(finding(&mut shell), "Mara Fell");
        write(&mut shell, BOARD, &outside);
        shell.focus_window_again();
        shell.click("Mara Fell · NPC · Notes/Copy.md");
        assert_eq!(read(&mut shell, BOARD), outside, "keep the new reference");
        shell.expect_no_target("Find a World note", "the old choice is no longer valid");
        shell.expect_contains("Low water.canvas changed. Check the card for Notes/Mara Venn.md");
        write(&mut shell, BOARD, &original);
        shell.focus_window_again();
    }
    shell.click("Reconnect");
    assert_eq!(
        finding(&mut shell),
        "Mara Fell",
        "the id gives a suggestion"
    );
    shell.expect_focus("Find a World note");
    dismiss_note_filter(&mut shell, "Mara Fell");
    shell.capture_step("world-canvas__reconnect-after-filter");
    shell.press("shift-tab shift-tab");
    shell.expect_focus("Find a World note");
    assert_eq!(read(&mut shell, BOARD), original);
    let label = original.replace("Goes home?", "By the bridge");
    assert_ne!(label, original);
    write_unseen(&mut shell, &label);
    shell.press("enter");
    assert_eq!(board(&mut shell).edges()[0].label, "By the bridge");
    assert_eq!(
        board(&mut shell).card("mara").unwrap().file,
        "Notes/Copy.md"
    );

    // Card text over an outside change: both versions stay until the DM chooses.
    shell.click("Edit Mara Fell");
    shell.press("enter");
    shell.press("ctrl-end");
    shell.type_text(" Local.");
    let outside = read(&mut shell, "Notes/Copy.md") + " Outside.";
    write(&mut shell, "Notes/Copy.md", &outside);
    shell.press("ctrl-s");
    shell.type_text(" Still local.");
    shell.expect_target("Choose in Lookup", "the card offers the choice");
    let mut shell = shell.reopen("world-canvas-reconnect");
    let campaign = shell.campaign().id;
    let kept = shell.read_app(|app| app.world_notes.words(campaign, stable_id(MARA)));
    assert!(kept.is_some_and(|words| words.ends_with(" Local. Still local.")));
    assert_eq!(read(&mut shell, "Notes/Copy.md"), outside);
    shell.click_through(&["World", "Canvases"]);

    // A second note has the name of Mara's home. The card gives the same reason as World.
    let mut shell = world("world-canvas-several", 1200., 800.);
    let (home, second) = (read(&mut shell, REACH), "Notes/Coast/Fallow Reach.md");
    let own = home.replace(
        &stable_id(REACH).to_string(),
        &stable_id(second).to_string(),
    );
    write(&mut shell, second, &own);
    shell.reload_index(None);
    shell.expect_contains("Fallow Reach · Several notes have this name");
}

#[test]
fn reconnect_visits_the_card_already_linked_to_the_moved_note() {
    let mut shell = world("canvas-reconnect-placement", 1920., 1080.);
    let mut original: serde_json::Value = serde_json::from_str(&read(&mut shell, BOARD)).unwrap();
    original["nodes"].as_array_mut().unwrap().truncate(2);
    original["nodes"][0]["file"] = json!("Notes/Before.md");
    let original = original.to_string();
    write(&mut shell, BOARD, &original);
    shell.focus_window_again();
    // The missing card has an outgoing arrow. The new placement has an incoming one.
    shell.right_click("Card Fallow Reach");
    shell.click("Add linked note…");
    shell.insert_text("Mara Venn");
    shell.press("enter");
    let saved = board(&mut shell);
    let placed = saved.placement(MARA, stable_id(MARA)).unwrap();
    assert_ne!(placed.id, "mara");
    assert_eq!(saved.edges().len(), 2);
    assert_eq!(saved.edges()[0].from, "mara");
    assert_eq!(saved.edges()[1].to, placed.id);
    let linked = read(&mut shell, BOARD);
    shell.click_through(&["Card Notes/Before.md", "Reconnect"]);
    assert_eq!(finding(&mut shell), "Mara Venn");
    shell.expect_unclipped("Mara Venn · NPC · Notes/Mara Venn.md · On canvas");
    shell.capture_step("world-canvas__reconnect-on-canvas");
    shell.press("enter");
    assert_eq!(read(&mut shell, BOARD), linked, "both sets of links stay");
    assert_eq!(selected(&mut shell).as_ref(), Some(&placed.id));
    shell.expect_focus("Card Mara Venn");
    shell.press("ctrl-z");
    assert_eq!(
        read(&mut shell, BOARD),
        original,
        "Undo takes only the placement"
    );
}

#[test]
fn new_notes_start_in_their_world_template() {
    let mut shell = Shell::new("session-canvas-new", Seed::World);
    new_session_on_page(&mut shell, "Low water");
    let draft = note_words(&mut shell);
    shell.choose_menu("Left panel view", "Canvas");
    shell.type_in("New canvas", "Low water");
    shell.press("enter enter");
    shell.expect_unclipped("Find or create a note");
    let picker = shell.bounds("New card position").unwrap();
    shell.type_text("inner sea");
    shell.press("enter");
    shell.expect_target("Create note", "a hit in the prose needs a choice");
    shell.press("down enter");
    // The probes measure inside the borders.
    let card = shell.expect_unclipped("Canvas card Setting");
    let card = card.dilate(FOCUS_WIDTH - HAIRLINE_WIDTH);
    assert_eq!(picker.origin, card.origin);
    assert_eq!(picker.size.width, card.size.width);
    assert!(card.size.height < picker.size.height, "a short note");
    shell.press("enter");
    shell.expect_target("Canvas note text", "Enter edits the new card");
    shell.press("escape");

    let templates = "Sessions/Templates/NPC.md";
    write(&mut shell, templates, "## Rumour\n\n## Secrets\n");
    shell.reload_index(None);
    let timeline = shell.read_app(|app| app.timeline.events().len());
    for (name, item, starts) in [
        ("Missing cargo", "Create storyline", "## Party plan"),
        ("Ferrymen", "Create organization", "## Purpose"),
        ("Mira", "Create NPC", "## Rumour"),
        ("The great flood", "Create event", "## What happened"),
    ] {
        shell.type_in("Add note", name);
        if name == "Mira" {
            let template = shell.campaign().path.join(templates);
            outside::write(&template, [0xff]).unwrap();
            shell.choose_menu("Create by type", item);
            let file = shell.campaign().path.join("NPCs/Mira.md");
            assert!(!file.exists());
            shell.repair_template(&template, Some("## Rumour\n\n## Secrets\n"));
            assert!(!file.exists());
        }
        shell.choose_menu("Create by type", item);
        shell.insert_text("A barge missed the tide.");
        shell.press("ctrl-s");
        let (file, _, text) = last_card(&mut shell);
        let expected = format!("{starts}\n\nA barge missed the tide.\n");
        assert!(text.contains(&expected), "{file}: {text}");
    }
    assert_eq!(shell.read_app(|app| app.timeline.events().len()), timeline);
    assert_eq!(note_words(&mut shell), draft, "the session draft stays");

    // Undo of a new note that has no words takes the note and its card.
    let before = read(&mut shell, BOARD);
    shell.type_in("Add note", "The jetty");
    shell.choose_menu("Create by type", "Location");
    let (file, ..) = last_card(&mut shell);
    // A tool that saves the canvas with other line endings changes no word.
    let made = read(&mut shell, BOARD);
    write(&mut shell, BOARD, &made.replace('\n', "\r\n"));
    shell.click_starting("Undo create");
    assert!(!shell.campaign().path.join(file).exists());
    assert_eq!(read(&mut shell, BOARD), before);
    shell.expect_no_target("Undo add card", "the card went with its note");

    // Draw the frame that starts the index read, before the answer can land.
    shell.type_in("Add note", "West jetty");
    shell.in_window(|window, cx| {
        let key = gpui::Keystroke::parse_with_os("enter", cx.platform_info().os).unwrap();
        window.dispatch_keystroke(key.clone(), cx);
        window.dispatch_event(
            gpui::PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke: key }),
            cx,
        );
        window.refresh();
        window.draw(cx).clear(cx);
        assert!(probe::find("Undo create West jetty").is_some());
        assert!(
            probe::find("Undo add card").is_none(),
            "one result before indexing"
        );
    });
    shell.click("Undo create West jetty");
    assert_eq!(read(&mut shell, BOARD), before);

    // Undo of a move makes the combined creation available again.
    shell.type_in("Add note", "East jetty");
    shell.press("enter");
    let (file, ..) = last_card(&mut shell);
    shell.press("escape");
    shell.click("Card East jetty");
    shell.press("right");
    shell.click("Undo move card");
    shell.click("Undo create East jetty");
    assert_eq!(read(&mut shell, BOARD), before);
    assert!(!shell.campaign().path.join(file).exists());
    // Undo the placement and its note separately. Redo cannot bring back a broken card.
    shell.type_in("Add note", "South jetty");
    shell.choose_menu("Create by type", "Location");
    let (file, ..) = last_card(&mut shell);
    shell.expect_contains("Created South jetty.");
    shell.expect_unclipped("Undo create South jetty");
    shell.expect_no_target("Undo add card", "one result for a new note");
    shell.press("escape escape");
    shell.click_through(&["Recent actions", "Undo add card"]);
    assert_eq!(read(&mut shell, BOARD), before);
    shell.press("ctrl-z");
    shell.expect_contains("Press again to undo.");
    shell.press("ctrl-z");
    assert!(!shell.campaign().path.join(&file).exists());
    shell.press("ctrl-shift-z");
    assert_eq!(read(&mut shell, BOARD), before, "Redo needs the note");
    shell.expect_contains(&format!("Splat cannot find {file}."));
}

#[test]
fn a_double_click_places_a_card() {
    let view = |shell: &mut Shell| shell.read(|root| root.pages.canvas.tab().unwrap().view.place());
    for act in ["escape", "resize", "pan", "replace"] {
        let width = if act == "resize" { 1920. } else { 1200. };
        let mut shell = world(&format!("canvas-linked-{act}"), width, 800.);
        write(&mut shell, "Setting.md", "At the landing.");
        shell.reload_index(None);
        let original = read(&mut shell, BOARD);
        let start = view(&mut shell);
        if act == "replace" {
            shell.click("Add note");
            assert_ne!(view(&mut shell), start);
        }
        shell.right_click(if act == "replace" {
            "Card The council vote"
        } else {
            "Card Mara Venn"
        });
        shell.click("Add linked note…");
        let from = if act == "replace" {
            "The council vote"
        } else {
            "Mara Venn"
        };
        let field = format!("Find or create a note to link from {from}");
        shell.expect_focus(&*field);
        shell.expect_words(&format!("From {from}"));
        let proposed = view(&mut shell);
        let before = shell.expect_unclipped("New card position");
        if act == "resize" {
            shell.resize(960., 640.);
            let preview = shell.expect_unclipped("New card position");
            assert_ne!(preview, before);
            shell.insert_text("Setting");
            shell.press("enter");
            let placed = shell.expect_unclipped("Canvas card Setting");
            assert_eq!(
                placed.dilate(FOCUS_WIDTH).origin,
                preview.dilate(HAIRLINE_WIDTH).origin
            );
            let saved = board(&mut shell);
            let edge = saved.edges().last().unwrap();
            assert_eq!(edge.from, "mara");
            assert_eq!(edge.to, saved.cards().last().unwrap().id);
            assert!(edge.from_side.is_some() && edge.to_side.is_some());
        } else {
            assert_ne!(proposed, start);
            let expected = if act == "pan" {
                pan(&mut shell, -32., 0.);
                let chosen = view(&mut shell);
                assert_ne!(chosen, proposed);
                chosen
            } else {
                start
            };
            shell.press("escape");
            shell.expect_no_target(&field, "Escape cancels linked placement");
            assert_eq!(view(&mut shell), expected, "{act}");
            assert_eq!(read(&mut shell, BOARD), original);
        }
    }
    for act in ["Fit", "Zoom out", "pan"] {
        let mut shell = world(&format!("canvas-cancel-{act}"), 1200., 800.);
        let start = view(&mut shell);
        shell.click("Add note");
        let proposed = view(&mut shell);
        assert_ne!(proposed, start);
        if act == "pan" {
            pan(&mut shell, -32., 0.);
        } else {
            shell.click(act);
        }
        let chosen = view(&mut shell);
        assert_ne!(chosen, proposed, "{act}");
        shell.click("Cancel");
        assert_eq!(
            view(&mut shell),
            chosen,
            "Cancel keeps the view after {act}"
        );
    }
    for act in ["full", "roomy", "resize", "pan"] {
        let width = if act == "full" { 960. } else { 1920. };
        let mut shell = world(&format!("canvas-preview-{act}"), width, 800.);
        write(&mut shell, "Setting.md", "A river town.");
        shell.reload_index(None);
        let title = if act == "full" {
            "Card Fallow Reach"
        } else {
            "Card The council vote"
        };
        shell.click_through(&[title, "Add note"]);
        let before = shell.expect_unclipped("New card position");
        if act == "resize" {
            shell.resize(1200., 800.);
        } else if act == "pan" {
            let gap = shell.expect_unclipped("Card Fallow Reach").origin + point(px(286.), px(9.));
            shell.drag(gap, gap + point(px(510.), px(0.)));
            shell.click("Find or create a note");
        }
        let preview = shell.expect_unclipped("New card position");
        if matches!(act, "resize" | "pan") {
            assert_ne!(preview, before);
        }
        shell.insert_text("Setting");
        shell.press("enter");
        let placed = shell
            .expect_unclipped("Canvas card Setting")
            .dilate(FOCUS_WIDTH);
        assert_eq!(
            placed.origin,
            preview.dilate(HAIRLINE_WIDTH).origin,
            "{act}"
        );
        let (_, at, _) = last_card(&mut shell);
        match act {
            "roomy" => assert_eq!(at, (936, 0), "right of the selected card"),
            "full" => assert!(at.0 >= 900, "beyond the full view: {at:?}"),
            _ => {}
        }
    }
    let mut shell = world("world-canvas-place", 1200., 800.);
    board(&mut shell).move_card("witness", -64, -100).unwrap();
    shell.focus_window_again();
    let original = read(&mut shell, BOARD);
    let gap = shell.expect_unclipped("Card Mara Venn").origin + point(px(286.), px(0.));
    shell.drag(gap, gap - point(px(127.), px(81.)));
    // Measure placement from a card that stays in the same place on screen.
    let beside_quay = |shell: &mut Shell| {
        let quay = shell.expect_unclipped("Card Old quay").origin;
        let at = quay - point(S + FOCUS_WIDTH, XS + FOCUS_WIDTH) + point(px(624.), px(0.));
        add_note_here(shell, at);
        assert_eq!(shell.expect_unclipped("Card Old quay").origin, quay);
    };
    beside_quay(&mut shell);
    shell.capture("world-canvas__placement__1200x800");
    shell.expect_no_target("New card position", "the picker covers the place");
    shell.insert_text("The sandbar");
    shell.type_in("Place for new note", "Old quay");
    shell.press("enter");
    shell.choose_menu("Create by type", "Location");
    shell.insert_text("Visible at low tide.");
    shell.press("ctrl-s");
    let (file, at, text) = last_card(&mut shell);
    assert_eq!(at, (936, 312));
    assert!(text.contains("Old quay]]'"), "{text}");
    assert!(text.contains("## Description\n\nVisible at low tide.\n"));
    let placed = read(&mut shell, BOARD);
    shell.click_through(&["Recent actions", "Undo add card"]);
    assert_eq!(read(&mut shell, BOARD), original);
    shell.press("ctrl-shift-z");
    assert_eq!(read(&mut shell, BOARD), placed, "the note still exists");
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, BOARD), original);
    assert_eq!(
        read(&mut shell, &file),
        text,
        "the note has words and stays"
    );
    // The next search places its card by itself, and a type of the campaign keeps its spelling.
    for (name, kind) in [("Red boats", "River Fleet"), ("Blue boats", "fleet")] {
        shell.click("Add note");
        shell.insert_text(name);
        shell.choose_menu("Create by type", "Another type…");
        shell.insert_text(kind);
        shell.press("enter");
        let (_, at, text) = last_card(&mut shell);
        assert_ne!(at, (936, 312));
        assert!(text.contains("splat_type: river fleet"), "{text}");
    }
    // The search and its Place belong to one canvas.
    pick_card(&mut shell, "Old quay");
    shell.click("Add note");
    shell.insert_text("The sandbanq");
    shell.type_in("Place for new note", "Old quay");
    shell.press("enter");
    shell.click_through(&["Card Old quay", "New canvas"]);
    shell.insert_text("Mid tide");
    shell.press("enter");
    shell.click("Add note");
    assert_eq!(finding(&mut shell), "");
    shell.click_through(&["Cancel", "Low water", "Add note"]);
    shell.press("end backspace");
    shell.insert_text("k");
    shell.choose_menu("Create by type", "Location");
    let (file, _, text) = last_card(&mut shell);
    assert!(file.contains("The sandbank") && text.contains("Old quay]]'"));

    let mut shell = world("canvas-scratch", 1920., 1080.);
    let original = read(&mut shell, BOARD);
    let empty = shell.expect_unclipped("Card Old quay").origin + point(px(624.), px(10.));
    shell.click_at_count(empty, 2);
    shell.expect_unclipped("Text card editor");
    shell.expect_no_target("Text card · Saved", "an empty new card writes nothing");
    shell.press("escape");
    assert_eq!(read(&mut shell, BOARD), original);
    shell.press("shift-f10");
    shell.expect_unclipped(Query::menu("Add note here…"));
    shell.click(Query::menu("Add text"));
    shell.expect_unclipped("Text card editor");
    shell.press("escape");
    shell.click_at_count(empty, 2);
    let mut words = String::new();
    for part in ["What if", " the captain lied?"] {
        shell.insert_text(part);
        words.push_str(part);
        shell.settle();
        shell.expect_unclipped("Text card · Edited");
        shell.expect_no_target("Text card · Saved", "these words have not reached the file");
        shell.advance_clock(SECOND * 2);
        shell.settle();
        shell.expect_unclipped("Text card · Saved");
        shell.expect_no_target("Text card · Edited", "autosave finished");
        let saved = board(&mut shell);
        assert_eq!(saved.cards().len(), 10);
        assert_eq!(saved.cards().last().unwrap().caption(), words);
    }
    let complete = read(&mut shell, BOARD);
    shell.press("escape");
    // Keep the last saved text even when an outside edit rules out the file swap.
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, BOARD), original);
    let outside = original.replace("Goes home?", "Safe passage");
    assert_ne!(outside, original);
    write(&mut shell, BOARD, &outside);
    shell.press("ctrl-shift-z");
    assert_eq!(read(&mut shell, BOARD), outside);
    shell.expect_contains("Low water.canvas changed on disk");
    shell.click("Recent actions");
    let copy = shell.target_starting("Copy text · Redo failed · ");
    shell.expect_unclipped(&copy);
    shell.capture("canvas-refused-redo__copy-text__1920x1080");
    shell.click(&copy);
    shell.expect_clipboard(&words, "the whole visit, including the second save");
    assert_eq!(read(&mut shell, BOARD), outside);
    write(&mut shell, BOARD, &original);
    shell.show_page(crate::Page::Timeline);
    shell.press("ctrl-shift-z");
    shell.expect_contains("Press again to redo.");
    shell.expect_contains("Low water · What if the captain lied? · Added text card.");
    assert_eq!(read(&mut shell, BOARD), original);
    shell.press("ctrl-shift-z");
    assert_eq!(read(&mut shell, BOARD), complete);
    shell.show_page(crate::Page::World);
    let saved = board(&mut shell);
    let card = saved.cards().last().unwrap();
    let id = &card.id;
    let size = card.height;
    shell.click("Canvas item What if the captain lied?");
    shell.press("enter");
    shell.expect_unclipped("Text card editor");
    shell.insert_text(&"\nMore".repeat(7));
    shell.press("escape");
    assert!(board(&mut shell).card(id).unwrap().height > size);
    shell.press("ctrl-z");
    assert_eq!(
        read(&mut shell, BOARD),
        complete,
        "Undo restores the words and size"
    );
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, BOARD), original, "one visit is one Undo");
    shell.press("ctrl-shift-z");
    assert_eq!(read(&mut shell, BOARD), complete);
    let area = shell.expect_unclipped("Canvas area");
    shell.click_at_count(area.bottom_right() - point(px(20.), px(38.)), 2);
    shell.insert_text("On the edge");
    shell.click("Done");
    shell.expect_unclipped("Canvas item On the edge");
    let placed = board(&mut shell);
    let card = placed.cards().last().unwrap();
    let id = &card.id;
    shell.click("Canvas item On the edge");
    shell.press("right");
    let moved = read(&mut shell, BOARD);
    assert!(board(&mut shell).card(id).unwrap().x > card.x);
    shell.press("delete delete");
    let remaining = board(&mut shell);
    assert_eq!(remaining.cards().len(), 10);
    assert!(remaining.card(id).is_none());
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, BOARD), moved);
    // An open card with no words stays open until the key takes the act of another page.
    shell.update_and_notify(|root| drop(root.app.screen.add_grid("Grid 2")));
    shell.click_at_count(area.center() + point(px(0.), px(200.)), 2);
    shell.expect_unclipped("Text card editor");
    shell.press("tab");
    shell.expect_focus("Done");
    shell.press("ctrl-z");
    shell.expect_unclipped("Text card editor");
    shell.expect_contains("Press again to undo.");
    shell.press("ctrl-z");
    shell.expect_no_target("Text card editor", "the key acts");
    assert_eq!(read(&mut shell, BOARD), moved);
    shell.press("escape");
    shell.type_text("@ dusk, a second idea");
    let typed = shell.read(|root| root.pages.canvas.unsaved_text().map(|c| c.words.clone()));
    assert_eq!(
        typed.as_deref(),
        Some("@ dusk, a second idea"),
        "every letter counts"
    );
    shell.advance_clock(SECOND * 2);
    shell.settle();
    shell.press("tab");
    shell.expect_focus("Done");
    shell.press("ctrl-z");
    assert_eq!(
        read(&mut shell, BOARD),
        moved,
        "Undo ends the text visit first"
    );
    shell.press("ctrl-z");
    assert_eq!(board(&mut shell).card(id).unwrap().x, card.x);
    // Card after card: each stands in free space beside the last one.
    shell.press("escape");
    let before = board(&mut shell).cards().len();
    shell.type_text("First idea");
    for (key, words) in [("ctrl-z", ""), ("ctrl-shift-z", "First idea")] {
        shell.press(key);
        let typed = shell.read(|root| root.pages.canvas.unsaved_text().map(|c| c.words.clone()));
        assert_eq!(
            typed.as_deref(),
            Some(words),
            "{key} takes the first letter too"
        );
    }
    shell.press("escape");
    shell.type_text("Second idea");
    // A press on the board, an emptied card and a paste all go on with the row.
    shell.click_at(area.center() + point(px(0.), px(200.)));
    shell.type_text("Mistake");
    shell.press("ctrl-a backspace escape");
    shell.clip("Third idea".to_owned());
    shell.press("ctrl-v escape");
    shell.type_text("Fourth idea");
    shell.click("Done");
    let saved = board(&mut shell);
    let ideas = &saved.cards()[before..];
    let captions: Vec<_> = ideas.iter().map(Card::caption).collect();
    assert_eq!(
        captions,
        ["First idea", "Second idea", "Third idea", "Fourth idea"]
    );
    let rect = |card: &Card| {
        let at = |x, y| point(px(x as f32), px(y as f32));
        gpui::Bounds::new(at(card.x, card.y), at(card.width, card.height).into())
    };
    let second = rect(&ideas[0]).top_right() + point(px(120.), px(0.));
    assert_eq!(rect(&ideas[1]).origin, second, "beside the first");
    for pair in ideas.windows(2) {
        let (last, next) = (rect(&pair[0]), rect(&pair[1]));
        let right = last.top_right() + point(px(120.), px(0.));
        let below = last.bottom_left() + point(px(0.), px(36.));
        assert!([right, below].contains(&next.origin), "{last:?} {next:?}");
        let mut others = saved.cards().iter().filter(|card| card.id != pair[1].id);
        assert!(!others.any(|card| rect(card).intersects(&next)), "{next:?}");
    }
    shell.capture_step("world-canvas-text__card-after-card");
    // Enter puts the caret after the words, and this card stays selected.
    shell.click("Canvas item Second idea");
    shell.press("enter");
    shell.type_text("s");
    shell.press("escape");
    let selected = selected(&mut shell);
    let saved = board(&mut shell);
    let card = saved.card(&ideas[1].id).unwrap();
    assert_eq!(
        (card.caption(), selected),
        ("Second ideas", Some(card.id.clone()))
    );
    // A press on Undo gives the keyboard back to the board.
    shell.press("escape");
    shell.type_text("Fifth idea");
    shell.press("escape");
    shell.click("Undo");
    assert_eq!(board(&mut shell).cards().len(), saved.cards().len());
    shell.type_text("Sixth idea");
    shell.press("escape");
    assert_eq!(
        board(&mut shell).cards().last().unwrap().caption(),
        "Sixth idea"
    );
    // The first press of a double click ends the open visit, and the board stays under the pointer.
    shell.click_at_count(area.top_right() + point(px(-20.), px(20.)), 2);
    shell.type_text("Far idea");
    let before = view(&mut shell);
    let empty = area.origin + point(px(200.), px(605.));
    shell.click_at(empty);
    assert_eq!(view(&mut shell), before, "the board stays in place");
    // A card that a double click made goes on in the same way.
    shell.click_at_count(empty, 2);
    shell.type_text("Seventh idea");
    shell.press("escape");
    shell.type_text("Eighth idea");
    shell.press("escape");
    let saved = board(&mut shell);
    let [seventh, eighth] = saved.cards().last_chunk().unwrap();
    let captions = [seventh.caption(), eighth.caption()];
    assert_eq!(captions, ["Seventh idea", "Eighth idea"]);
    let beside = rect(seventh).top_right() + point(px(120.), px(0.));
    assert_eq!(rect(eighth).origin, beside);
    // A second double click at the same place leaves the first card in view.
    let seventh = shell.expect_unclipped("Canvas item Seventh idea").origin;
    shell.click_at_count(seventh - point(px(2.), px(2.)), 2);
    shell.type_text("Ninth idea");
    shell.press("escape");
    let saved = board(&mut shell);
    let (ninth, others) = saved.cards().split_last().unwrap();
    assert_eq!(ninth.caption(), "Ninth idea");
    let mut others = others.iter().map(rect);
    assert!(!others.any(|card| card.intersects(&rect(ninth))));
    // The card that Splat makes has room for all its words.
    let link = format!("https://example.org/{}", "river/".repeat(16));
    for words in [
        "> Who has the ledger?\n> The ferryman.\n> Ask at dusk.",
        &link,
    ] {
        shell.clip(words.to_owned());
        shell.press("ctrl-v escape");
        let card = board(&mut shell).cards().last().unwrap().id.clone();
        shell.expect_unclipped(&*format!("Canvas text {card}"));
    }
    let before = read(&mut shell, BOARD);
    shell.type_text("The boat sails at noon.");
    shell.settle();
    shell.expect_unclipped("Text card · Edited");
    let done = shell.expect_unclipped("Done");
    shell.press("ctrl-s");
    shell.settle();
    shell.capture_step("world-canvas-text__manual");
    shell.expect_unclipped("Text card · Saved");
    assert_eq!(shell.expect_unclipped("Done"), done);
    assert_eq!(
        board(&mut shell).cards().last().unwrap().caption(),
        "The boat sails at noon."
    );
    shell.press("ctrl-a backspace ctrl-s");
    shell.expect_no_target("Text card · Saved", "clearing this new card removed it");
    assert_eq!(read(&mut shell, BOARD), before);
}

fn pan_away(shell: &mut Shell) {
    let area = shell.expect_unclipped("Canvas area");
    middle_drag(
        shell,
        area.center(),
        area.center() + point(px(2200.), px(1600.)),
    );
    shell.click_at(area.center());
    shell.expect_focus("Canvas area");
}

#[test]
fn a_hidden_step_follows_its_arrow_group_or_pasted_card() {
    for target in ["Mara Venn → Fallow Reach", "Ferry crew", "Signal fire"] {
        let mut shell = world("canvas-hidden-step", 1200., 800.);
        let before = read(&mut shell, BOARD);
        match target {
            "Ferry crew" => {
                shell.update_and_notify(|root| {
                    root.pages
                        .canvas
                        .change(|board| board.group(&["mara".into(), "reach".into()].into()))
                        .unwrap();
                });
                let group = board(&mut shell).cards()[0].id.clone();
                shell.update_and_notify(|root| {
                    root.pages
                        .canvas
                        .change(|board| board.name_group(&group, target))
                        .unwrap();
                });
            }
            "Signal fire" => {
                shell.click("Card Mara Venn");
                let card = json!({"type":"text","id":"fire","text":target,
                    "width":260,"height":100,"x":0,"y":0});
                shell.clip(json!({"nodes":[card],"edges":[]}).to_string());
                shell.press("ctrl-v");
                shell.expect_unclipped("Canvas item Signal fire");
            }
            _ => {
                shell.update_and_notify(|root| {
                    root.pages
                        .canvas
                        .change(|board| board.label("trip", "By boat"))
                        .unwrap();
                });
            }
        }
        shell.settle();
        let saved = read(&mut shell, BOARD);
        assert_ne!(saved, before);
        pan_away(&mut shell);
        shell.expect_no_target("Card Mara Venn", "the view left the changed items");
        shell.press("ctrl-z");
        assert_eq!(read(&mut shell, BOARD), saved, "{target}");
        assert!(shell.has_text(|line| line.contains("Low water")
            && line.contains(target)
            && line.contains("Press again to undo.")));
        shell.press("ctrl-z");
        let undone = read(&mut shell, BOARD);
        assert_ne!(undone, saved, "{target}");
        if target == "Ferry crew" {
            assert_eq!(board(&mut shell).cards()[0].caption(), "");
        } else {
            assert_eq!(undone, before, "{target}");
        }
    }
}

#[test]
fn a_panned_card_needs_confirmation_in_both_hosts() {
    for session in [false, true] {
        let mut shell = Shell::sized("canvas-hidden-card", Seed::Campaign, 1200., 800.);
        low_water(&mut shell);
        if session {
            new_session_on_page(&mut shell, "The crossing");
            shell.choose_menu("Left panel view", "Canvas");
        } else {
            shell.click_through(&["World", "Canvases"]);
        }
        let before = read(&mut shell, BOARD);
        shell.click("Card Mara Venn");
        shell.press("escape");
        shell.type_text("Meet");
        shell.advance_clock(SECOND * 2);
        shell.settle();
        shell.expect_unclipped("Text card · Saved");
        shell.press("ctrl-end");
        shell.insert_text(" at sunset");
        shell.click("Done");
        shell.expect_unclipped("Canvas item Meet at sunset");
        let saved = read(&mut shell, BOARD);
        assert!(saved.contains("Meet at sunset"));
        shell.click("Dismiss this message");
        pan_away(&mut shell);
        shell.expect_no_target(
            "Canvas item Meet at sunset",
            "the whole card left the viewport",
        );
        let view = board_view(&mut shell);
        for (key, verb, from, to) in [
            ("ctrl-z", "undo", &saved, &before),
            ("ctrl-shift-z", "redo", &before, &saved),
        ] {
            shell.press(key);
            assert_eq!(&read(&mut shell, BOARD), from, "first {verb} must ask");
            shell.expect_contains(&format!(
                "Low water · Meet at sunset · Added text card. Press again to {verb}."
            ));
            assert_eq!(
                board_view(&mut shell),
                view,
                "naming the card keeps the view"
            );
            shell.press(key);
            assert_eq!(&read(&mut shell, BOARD), to, "second {verb} acts");
        }
        pick_card(&mut shell, "Meet at sunset");
        shell.expect_unclipped("Canvas item Meet at sunset");
        shell.press("ctrl-z");
        assert_eq!(
            read(&mut shell, BOARD),
            before,
            "visible card takes one press"
        );
    }
}

#[test]
fn text_visits_finish_before_the_next_action() {
    let views = crate::gui::harness::layouts("session-text-at-once", Seed::Campaign, |shell| {
        new_session_on_page(shell, "A tide");
        shell.choose_menu("Left panel view", "Canvas");
        shell.type_in("New canvas", "Low water");
        shell.press("enter");
        shell.screen_reader();
        shell.expect_accessible_focus("Canvas Low water");
        shell.type_text("A ferry at dusk");
        shell.update_and_notify(crate::gui::SplatRoot::checkpoint);
        shell.expect_no_target("id:rail-saved-drafts-trigger", "the card saves itself");
        shell.capture_step("session-canvas-text__write");
        shell.accessible("Status", "Text card · Edited");
        shell.expect_primary("Done");
        let done = shell.expect_unclipped("Done");
        let mark = shell.expect_unclipped("Text card · Edited");
        assert!(
            mark.left() >= done.right() && done.contains(&point(done.center().x, mark.center().y))
        );
        shell.click("Add note");
        let picker = shell.expect_unclipped("New card position");
        let first = shell.expect_unclipped("Canvas item A ferry at dusk");
        assert!(!first.intersects(&picker), "the note needs a new place");
        shell.press("escape");
        shell.capture_step("session-canvas-text__saved");
        shell.click("Canvas item A ferry at dusk");
        shell.expect_accessible_focus("Canvas item A ferry at dusk");
        let start = read(shell, BOARD);
        shell.press("right enter");
        shell.expect_unclipped("Undo move card");
        let moved = read(shell, BOARD);
        assert_ne!(moved, start);
        shell.insert_text(" today");
        shell.settle();
        shell.expect_unclipped("Text card · Edited");
        shell.expect_no_target("Undo move card", "the edit now owns Undo");
        shell.expect_no_target("Window results", "the move was already shown");
        shell.capture_step("session-canvas-text__edit-after-move");
        shell.press("ctrl-z escape");
        assert_eq!(read(shell, BOARD), moved);
        shell.click("Undo move card");
        assert_eq!(read(shell, BOARD), start);
        shell.click("Canvas item A ferry at dusk");
        shell.press("shift-f10");
        shell.accessible("MenuItem", "Draw arrow. Add a second card first.");
        shell.expect_unclipped(Query::menu("Add linked note…"));
        shell.capture_step("session-canvas-text__single-menu");
        shell.press("escape a");
        shell.expect_contains("Add a second card first.");
        shell.expect_no_target("Choose target", "there is no second card");
        shell.capture_step("session-canvas-text__single-key");
        let add = shell.expect_unclipped("Add note");
        shell.press("escape");
        shell.expect_focus("Canvas area");
        assert_eq!(shell.expect_unclipped("Add note"), add);
        let room = shell.expect_unclipped("Canvas area").size;
        let cue = |shell: &mut Shell| {
            shell.shows_text("Type to add a text card") || shell.shows_text("Type for a card")
        };
        assert!(cue(shell));
        shell.capture_layout("session-canvas__type");
        shell.type_text("Another ferry");
        assert!(!cue(shell));
        shell.update_and_notify(crate::gui::SplatRoot::checkpoint_for_close);
        let card = board(shell);
        assert_eq!(card.cards().len(), 2);
        assert!(shell.read(|root| {
            root.pages
                .canvas
                .text_drafts(root.app.campaigns.active_id().unwrap())
                .next()
                .is_none()
        }));
        shell.click("Canvas item A ferry at dusk");
        shell.press("shift-f10");
        shell.click(Query::menu("Make a World note…"));
        shell.expect_unclipped("World note name");
        shell.expect_unclipped("Make note");
        shell.capture_step("session-canvas-text__name");
        shell.press("enter");
        let saved = board(shell);
        let file = &saved.cards()[0].file;
        assert_eq!(read(shell, file), "# A ferry at dusk\n");
        shell.press("ctrl-z");
        shell.expect_unclipped("Canvas item A ferry at dusk");
        shell.press("ctrl-shift-z");
        assert_eq!(read(shell, file), "# A ferry at dusk\n");
        if shell.size().width == px(1200.) {
            shell.click("Note text");
            shell.insert_text("[[A ferry at dusk]]");
            // Redo brought this action back, so it is not the newest one.
            shell.click("Recent actions");
            shell.click_starting("Undo create ");
            shell.expect_contains("stays because you have unsaved changes");
            assert_eq!(read(shell, file), "# A ferry at dusk\n");
        }
        room
    });
    assert!(views.minimum.width < views.compact.width && views.compact.width < views.desktop.width);
    assert!(views.desktop.width < views.full_4k.width);
    assert!(views.minimum.height < views.narrow.height && views.desktop.height < views.tall.height);
}

#[test]
fn a_text_card_and_its_world_note_change_together() {
    let mut shell = world("canvas-make-note", 1200., 800.);
    let menu = || Query::menu("Make a World note…");
    let file = "Notes/The ferry.md";
    let path = shell.campaign().path.join(file);
    let words = "## The ferry\r  Two at dusk.  \n\n[[Old quay]]\n";
    let original = json!({"nodes":[{"id":"idea","type":"text","text":words,
        "x":0,"y":0,"width":276,"height":160,"plugin":{"slot":7}}],"edges":[]})
    .to_string();
    write(&mut shell, BOARD, &original);
    shell.focus_window_again();
    let card = &*shell.target_starting("Canvas item The ferry");
    shell.right_click(card);
    shell.click(menu());
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard("The ferry", "suggest the words of the heading");
    shell.press("escape");
    assert_eq!(read(&mut shell, BOARD), original);
    assert!(!path.exists());
    shell.right_click(card);
    shell.click(menu());
    let outside = format!("{original}\n");
    write(&mut shell, BOARD, &outside);
    shell.focus_window_again();
    shell.click("Make note");
    shell.expect_contains("Low water.canvas changed");
    assert!(!path.exists());
    assert_eq!(read(&mut shell, BOARD), outside);
    shell.click("Cancel");
    shell.right_click(card);
    shell.click(menu());
    shell.replace_in("World note name", "Notes/Mara Venn");
    shell.press("enter");
    shell.expect_contains("Mara Venn.md already exists");
    assert_eq!(read(&mut shell, BOARD), outside);
    shell.replace_in("World note name", "Notes/The ferry");
    let restore = take_folder(&mut shell, "Notes");
    shell.press("enter");
    assert!(
        !path.exists(),
        "a conversion must not write a note in another campaign"
    );
    assert_eq!(read(&mut shell, BOARD), outside);
    shell.expect_contains(file);
    restore();
    shell.press("enter");
    let made = read(&mut shell, BOARD);
    assert!(made.contains("plugin"));
    let note = "# The ferry\n\n  Two at dusk.  \n\n[[Old quay]]\n";
    assert_eq!(read(&mut shell, file), note);
    let other = "Notes/Another.md";
    write(&mut shell, other, "[[The ferry]]");
    shell.click_starting("Undo create");
    shell.expect_contains("Another.md links to this note");
    assert_eq!(read(&mut shell, file), note);
    write(&mut shell, other, "Unrelated");
    let session = "Sessions/Arrival.md";
    let properties = format!(
        "---\nsession_id: {}\nplace: '[[The ferry]]'\n---\n",
        stable_id(session)
    );
    write(&mut shell, session, &properties);
    shell.click_starting("Undo create");
    shell.expect_contains("Arrival.md links to this note");
    assert_eq!(read(&mut shell, BOARD), made);
    assert_eq!(read(&mut shell, file), note);
    write(
        &mut shell,
        session,
        &properties.replace("The ferry", "Old quay"),
    );
    let restore = take_folder(&mut shell, "Canvases");
    shell.click_starting("Undo create");
    assert_eq!(read(&mut shell, BOARD), made);
    assert_eq!(read(&mut shell, file), note);
    shell.expect_contains(BOARD);
    restore();
    shell.click_starting("Undo create");
    assert_eq!(read(&mut shell, BOARD), outside);
    assert!(!path.exists());
    assert_eq!(read(&mut shell, other), "Unrelated");
    shell.press("ctrl-shift-z");
    assert_eq!(read(&mut shell, BOARD), made);
    assert_eq!(read(&mut shell, file), note);
    write(&mut shell, file, "From outside");
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, file), "From outside");
    assert_eq!(read(&mut shell, BOARD), made);

    // A different title exists only in the new note. Undo takes that file away.
    let mut shell = world("canvas-redo-note", 1200., 800.);
    write(&mut shell, BOARD, &original);
    shell.focus_window_again();
    shell.right_click(card);
    shell.click(menu());
    shell.replace_in("World note name", "Notes/Last crossing");
    shell.press("enter");
    let file = "Notes/Last crossing.md";
    let note = "# Last crossing\n\n## The ferry\n  Two at dusk.  \n\n[[Old quay]]\n";
    assert_eq!(read(&mut shell, file), note);
    let made = read(&mut shell, BOARD);
    shell.click_starting("Undo create");
    assert_eq!(read(&mut shell, BOARD), original);
    let outside = original.replace("Two at dusk.", "Three at dawn.");
    assert_ne!(outside, original);
    write_unseen(&mut shell, &outside);
    shell.press("ctrl-shift-z");
    shell.expect_contains("Low water.canvas changed on disk");
    assert_eq!(read(&mut shell, BOARD), outside);
    assert!(!shell.campaign().path.join(file).exists());
    shell.click("Recent actions");
    shell.click_starting("Copy text · Redo failed · ");
    shell.expect_clipboard(note, "the exact new heading and the complete card");
    write(&mut shell, BOARD, &original);
    shell.press("ctrl-shift-z");
    assert_eq!(read(&mut shell, BOARD), made);
    assert_eq!(read(&mut shell, file), note);
}

#[test]
fn a_new_text_card_review_shows_what_will_be_added() {
    let views = layout(
        "canvas-review-new-card",
        Seed::Campaign,
        |shell| {
            low_water(shell);
            shell.click_through(&["World", "Canvases", "Card Mara Venn"]);
            let outside = read(shell, BOARD).replace("Goes home?", "By ferry");
            shell.clip("Wait for the tide.\n".repeat(140));
            shell.press("ctrl-v");
            write(shell, BOARD, &outside);
            shell.focus_window_again();
            shell.click_through(&["Keep draft", "Review text"]);
        },
        |shell| {
            shell.expect_words("This card is not on the current canvas. Saving adds it.");
            shell.expect_unclipped("Add card");
            shell.expect_unclipped("Discard draft");
            let width = shell.expect_unclipped("Your draft").size.width;
            let rows = whole_targets(
                "No line",
                gpui::Bounds::new(Default::default(), shell.size()),
            );
            shell.click("Add card");
            let saved = board(shell);
            assert_eq!(saved.edges()[0].label, "By ferry");
            assert_eq!(
                saved.cards().last().unwrap().caption(),
                "Wait for the tide."
            );
            shell.press("ctrl-z");
            let restored = board(shell);
            assert_eq!(restored.edges()[0].label, "By ferry");
            assert_eq!(restored.cards().len() + 1, saved.cards().len());
            (width, rows)
        },
    );
    assert!(
        views.minimum.0 < views.compact.0
            && views.compact.0 < views.desktop.0
            && views.desktop.0 < views.full_4k.0
            && views.minimum.1 < views.narrow.1
            && views.compact.1 < views.desktop.1
            && views.desktop.1 < views.tall.1,
        "more room for each line and more whole lines of the draft: {views:?}"
    );
}

#[test]
fn a_hidden_discard_names_the_draft_before_redo() {
    let mut shell = world("canvas-hidden-discard", 1200., 800.);
    let other = "Canvases/Upstream.canvas";
    let blank = r#"{"nodes":[],"edges":[]}"#;
    write(&mut shell, other, blank);
    shell.choose_menu("More actions for Low water", "Reload canvases");
    shell.click("Upstream");
    let at = shell.expect_unclipped("Canvas area").center();
    shell.click_at_count(at, 2);
    shell.insert_text("Other shore");
    write(&mut shell, other, &format!("{blank}\n"));
    shell.focus_window_again();
    shell.expect_unclipped("Discard draft");
    shell.click_through(&["Keep draft", "Low water"]);
    for clue in ["First clue", "Last clue"] {
        pick_card(&mut shell, "Mara Venn");
        shell.press("escape");
        shell.type_text(clue);
        let before = read(&mut shell, BOARD);
        write(&mut shell, BOARD, &format!("{before}\n"));
        shell.focus_window_again();
        shell.click("Discard draft");
    }
    let saved = read(&mut shell, BOARD);
    shell.click("Upstream");
    shell.click("Recent actions");
    for clue in ["First clue", "Last clue"] {
        shell.expect_unclipped(&format!("Undo discard text · Low water · {clue}"));
        shell.expect_contains(&format!(
            "Discarded the text card draft “{clue}” from Low water."
        ));
    }
    shell.click("Undo discard text · Low water · First clue");
    let drafts = |shell: &mut Shell| {
        shell.read(|root| {
            root.pages
                .canvas
                .text_drafts(root.app.campaigns.active_id().unwrap())
                .map(|draft| draft.words.clone())
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(drafts(&mut shell), ["First clue", "Other shore"]);
    shell.expect_contains("Text draft kept for Upstream.canvas.");
    shell.press("ctrl-shift-z");
    assert_eq!(drafts(&mut shell), ["First clue", "Other shore"]);
    shell.expect_contains(
        "Discarded the text card draft “First clue” from Low water. Press again to redo.",
    );
    shell.press("ctrl-shift-z");
    assert_eq!(drafts(&mut shell), ["Other shore"]);
    assert_eq!(read(&mut shell, BOARD), saved);
    assert_eq!(read(&mut shell, other), format!("{blank}\n"));
}

#[test]
fn a_text_review_waits_for_a_readable_board() {
    let views = crate::gui::harness::layouts("canvas-review-unreadable", Seed::Campaign, |shell| {
        low_water(shell);
        shell.click_through(&["World", "Canvases", "Card Mara Venn"]);
        shell.press("escape");
        shell.type_text("Low tide");
        shell.press("escape");
        let saved = read(shell, BOARD);
        pick_card(shell, "Low tide");
        shell.press("enter ctrl-a");
        let draft = "By boat at daybreak.\n".repeat(140);
        shell.insert_text(&draft);
        let broken = format!("{saved}!");
        write(shell, BOARD, &broken);
        shell.focus_window_again();
        shell.expect_contains("Cannot read Low water.canvas");
        shell.expect_unclipped("Copy my draft");
        shell.expect_unclipped("Discard draft");
        assert!(!shell.has_text(|words| words.contains("text card is missing")));
        shell.expect_no_target("In the file now", "the disk version is unknown");
        shell.expect_no_target(crate::design::OVERWRITE_DRAFT, "no file to compare");
        shell.expect_no_target("Add card", "no evidence the card is gone");
        shell.capture_layout("canvas-review-unreadable");
        let draft_area = shell.expect_unclipped("Text card draft").size;
        shell.click("Copy my draft");
        shell.expect_clipboard(&draft, "the whole draft survives the read error");
        assert_eq!(read(shell, BOARD), broken);
        write(shell, BOARD, &saved);
        shell.focus_window_again();
        shell.expect_unclipped("In the file now");
        shell.expect_contains("Low tide");
        shell.expect_unclipped(crate::design::OVERWRITE_DRAFT);
        assert_eq!(read(shell, BOARD), saved, "reading again submits nothing");
        draft_area
    });
    assert!(views.minimum.width < views.compact.width && views.compact.width < views.desktop.width);
    assert!(views.desktop.width < views.full_4k.width);
    assert!(views.minimum.height < views.narrow.height && views.desktop.height < views.tall.height);
}

#[test]
fn pasted_text_survives_sync_and_restart() {
    let mut shell = world("canvas-text-sync", 1200., 800.);
    shell.click("Card Mara Venn");
    shell.clip("The harbour".to_owned());
    shell.press("ctrl-v");
    shell.expect_unclipped("Text card editor");
    shell.press("ctrl-end");
    shell.insert_text(" at dawn");
    shell.clip("Check the selected words".to_owned());
    shell.press("ctrl-z");
    shell.expect_target("Text card editor", "Undo belongs to the field");
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard("The harbour", "Undo changes the field");
    shell.press("ctrl-shift-z ctrl-a ctrl-c");
    shell.expect_clipboard("The harbour at dawn", "Redo changes the field");
    shell.press("escape");
    let after = read(&mut shell, BOARD);
    assert!(after.contains("The harbour at dawn"));
    let card = "Canvas item The harbour at dawn";
    shell.right_click(card);
    shell.click(Query::menu("Edit text"));
    shell.press("ctrl-a");
    shell.insert_text("Sunset");
    let outside = after.replace("The harbour at dawn", "High tide");
    write(&mut shell, BOARD, &outside);
    shell.advance_clock(SECOND * 2);
    shell.settle();
    shell.expect_unclipped(crate::design::OVERWRITE_DRAFT);
    shell.expect_no_target("Add card", "the file already has this card");
    shell.click("Copy my draft");
    shell.expect_clipboard("Sunset", "the local words stay");
    assert_eq!(read(&mut shell, BOARD), outside);
    shell.update_and_notify(crate::gui::SplatRoot::checkpoint);
    shell.update_app(|app| app.recovery.finish_writes(true));
    let mut shell = shell.restart("canvas-text-sync", crate::gui::harness::Exit::Crash);
    shell.open_draft("Text card · Low water · Sunset · World");
    assert_eq!(read(&mut shell, BOARD), outside);
    shell.expect_contains("High tide");
    shell.expect_contains("Sunset");
    write(&mut shell, BOARD, &after);
    shell.click(crate::design::OVERWRITE_DRAFT);
    shell.expect_unclipped(crate::design::OVERWRITE_DRAFT);
    assert_eq!(read(&mut shell, BOARD), after, "the file changed again");
    let same = outside.replace("High tide", "Sunset");
    write(&mut shell, BOARD, &same);
    shell.focus_window_again();
    write(&mut shell, BOARD, &after);
    shell.click(crate::design::OVERWRITE_DRAFT);
    shell.expect_unclipped(crate::design::OVERWRITE_DRAFT);
    assert_eq!(
        read(&mut shell, BOARD),
        after,
        "even equal words need a fresh check"
    );
    write(&mut shell, BOARD, &outside);
    shell.focus_window_again();
    shell.click(crate::design::OVERWRITE_DRAFT);
    let json = |s: &str| serde_json::from_str::<serde_json::Value>(s).unwrap();
    assert_eq!(
        json(&read(&mut shell, BOARD)),
        json(&after.replace("The harbour at dawn", "Sunset"))
    );
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, BOARD), outside);
    pick_card(&mut shell, "High tide");
    shell.press("enter ctrl-a");
    shell.insert_text("At dusk with [[Mara Venn]]");
    assert_eq!(shell.update(|root, _, _| rename_mara(root)), None);
    assert!(read(&mut shell, BOARD).contains("At dusk with [[Mara Vane]]"));
    // The card can be absent even after a successful idle save in this visit.
    let mut shell = world("canvas-removed-after-save", 1200., 800.);
    let outside = read(&mut shell, BOARD).replace("Goes home?", "By ferry");
    shell.click("Card Mara Venn");
    shell.press("escape");
    shell.type_text("Low water");
    shell.advance_clock(SECOND * 2);
    shell.settle();
    shell.expect_unclipped("Text card · Saved");
    assert_eq!(
        board(&mut shell).cards().last().unwrap().caption(),
        "Low water"
    );
    let position = |shell: &mut Shell| {
        let frame = board(shell).cards().last().unwrap().frame();
        (frame.x, frame.y)
    };
    let proposed = position(&mut shell);
    shell.press("ctrl-end");
    shell.insert_text(" at dusk");
    write(&mut shell, BOARD, &outside);
    shell.focus_window_again();
    shell.expect_words("This card is not on the current canvas. Saving adds it.");
    shell.expect_no_target(crate::design::OVERWRITE_DRAFT, "the card was removed");
    assert_eq!(read(&mut shell, BOARD), outside);
    shell.click_through(&["Keep draft", "Review text"]);
    shell.expect_unclipped("Add card");
    shell.click("Discard draft");
    shell.click_starting("Undo discard text");
    shell.click("Review text");
    shell.expect_unclipped("Add card");
    assert_eq!(read(&mut shell, BOARD), outside, "review never writes");
    shell.click("Add card");
    assert_eq!(position(&mut shell), proposed);
    let restored = board(&mut shell);
    assert_eq!(
        restored.cards().last().unwrap().caption(),
        "Low water at dusk"
    );
    assert_eq!(restored.edges()[0].label, "By ferry");
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, BOARD), outside);

    let mut shell = world("canvas-recovered", 1200., 800.);
    let before = read(&mut shell, BOARD);
    shell.click("Card Mara Venn");
    shell.press("escape");
    shell.type_text("From the river");
    write(&mut shell, BOARD, &format!("{before}\n"));
    shell.focus_window_again();
    shell.click("Keep draft");
    pick_card(&mut shell, "Mara Venn");
    assert_eq!(selected(&mut shell).as_deref(), Some("mara"));
    shell.click("Review text");
    shell.expect_words("This card is not on the current canvas. Saving adds it.");
    shell.expect_unclipped("Discard draft");
    shell.expect_no_target(crate::design::OVERWRITE_DRAFT, "there is no saved card");
    shell.click("Add card");
    let card = board(&mut shell);
    let saved = card.cards().last().unwrap();
    assert_eq!(saved.caption(), "From the river");
    // A new card is still new after its review, so the next words make the next card.
    assert_eq!(selected(&mut shell), None);
    shell.press("escape");
    let kept = read(&mut shell, BOARD);
    for later in [false, true] {
        shell.type_text("Low road");
        write(&mut shell, BOARD, &format!("{kept}\n"));
        shell.focus_window_again();
        if later {
            shell.click_through(&["Keep draft", "Review text"]);
        }
        shell.choose_menu("More actions for Low water", "Remove canvas");
        shell.expect_words(super::text::CHOOSE_FIRST);
        if later {
            shell.capture("canvas-review-first");
        }
        shell.expect_words("This card is not on the current canvas. Saving adds it.");
        shell.click("Add card");
        let told = shell.shows_text(super::text::CHOOSE_FIRST);
        assert!(!told, "the reason ends with the review");
        shell.type_text("High road");
        shell.press("escape");
        let roads = board(&mut shell);
        let [low, high] = roads.cards().last_chunk().unwrap();
        assert_eq!(
            [low.caption(), high.caption()],
            ["Low road", "High road"],
            "later: {later}"
        );
        write(&mut shell, BOARD, &kept);
        shell.focus_window_again();
    }
    shell.click("Canvas item From the river");
    shell.press("enter ctrl-a");
    shell.insert_text("The other bank");
    let original = read(&mut shell, BOARD);
    write(&mut shell, BOARD, &format!("{original}\n"));
    shell.focus_window_again();
    shell.click(crate::design::RELOAD_DRAFT);
    shell.click("Canvas item From the river");
    shell.press("enter");
    shell.click("Undo discard text · Low water · The other bank");
    shell.expect_contains("already open");
    shell.click("Text card editor");
    shell.insert_text(" today");
    shell.settle();
    shell.expect_unclipped("Text card · Edited");
    shell.expect_contains("already open");
    shell.press("ctrl-z");
    // The draft comes back to its canvas, which has another name now.
    shell.press("escape");
    for name in ["Ebb", "Low water"] {
        let from = shell.read(|root| root.pages.canvas.active.current.clone().unwrap());
        shell.choose_menu(&format!("More actions for {from}"), "Rename canvas…");
        shell.replace_in("Canvas name", name);
        shell.press("enter");
        if name == "Ebb" {
            // Also while the canvas is away.
            shell.choose_menu("More actions for Ebb", "Remove canvas");
            shell.click("Recent actions");
            shell.click_starting("Undo discard text");
            shell.press("ctrl-z");
            shell.expect_unclipped("More actions for Ebb");
            shell.expect_contains("Text draft kept for Ebb.canvas.");
        }
    }
    // Moving a card before discarding a draft must leave the board clear too.
    let before = read(&mut shell, BOARD);
    pick_card(&mut shell, "Mara Venn");
    let start = shell.expect_unclipped("Card Mara Venn").center();
    shell.drag(start, start + point(px(32.), px(0.)));
    let moved = read(&mut shell, BOARD);
    assert_ne!(moved, before);
    shell.expect_unclipped("Undo move card");
    shell.click("Review text");
    shell.click(crate::design::RELOAD_DRAFT);
    shell.settle();
    shell.expect_unclipped("Undo discard text · Low water · The other bank");
    shell.expect_no_target("Window results", "the move was already shown");
    shell.click("Undo discard text · Low water · The other bank");
    assert_eq!(read(&mut shell, BOARD), moved);
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, BOARD), before);

    shell.click("Review text");
    shell.click(crate::design::RELOAD_DRAFT);
    // The named step stays available before this new card enters the board's history.
    let before_add = read(&mut shell, BOARD);
    for autosave in [true, false] {
        shell.expect_unclipped("Undo discard text · Low water · The other bank");
        pick_card(&mut shell, "From the river");
        shell.press("escape");
        shell.type_text("Outer bank");
        shell.settle();
        shell.expect_unclipped("Text card · Edited");
        shell.expect_no_target(
            "Undo discard text · Low water · The other bank",
            "a new card owns Undo too",
        );
        assert_eq!(read(&mut shell, BOARD), before_add);
        if autosave {
            shell.advance_clock(SECOND * 2);
            shell.settle();
            shell.expect_unclipped("Text card · Saved");
            shell.expect_no_target(
                "Undo discard text · Low water · The other bank",
                "the save left the editor open",
            );
        }
        let written = read(&mut shell, BOARD);
        assert_eq!(written.contains("Outer bank"), autosave);
        shell.expect_no_target("Window results", "the discard was already shown");
        shell.expect_unclipped("Recent actions");
        shell.click("Recent actions");
        shell.expect_unclipped("Undo discard text · Low water · The other bank");
        if autosave {
            shell.capture("canvas-text-undo-while-saved");
        }
        shell.click("Undo discard text · Low water · The other bank");
        shell.expect_no_target("Text card editor", "the named Undo ended the visit");
        let after = read(&mut shell, BOARD);
        assert!(after.contains("Outer bank"));
        if autosave {
            assert_eq!(after, written);
        }
        shell.click_through(&["Review text", "Copy my draft"]);
        shell.expect_clipboard("The other bank", "the draft belongs to the first card");
        shell.click("Keep draft");
        shell.press("ctrl-shift-z ctrl-z");
        assert_eq!(read(&mut shell, BOARD), before_add);
    }
    // A later edit owns Undo. The discard stays in history after the edit result fades.
    let saved = read(&mut shell, BOARD);
    shell.expect_unclipped("Undo discard text · Low water · The other bank");
    pick_card(&mut shell, "From the river");
    shell.press("enter ctrl-a");
    shell.expect_unclipped("Text card editor");
    shell.insert_text("Upper river");
    shell.press("escape");
    assert!(read(&mut shell, BOARD).contains("Upper river"));
    shell.wait(SECOND * 9);
    shell.settle();
    shell.expect_no_target(
        "Undo discard text · Low water · The other bank",
        "the edit took the place of the discard",
    );
    let edited = read(&mut shell, BOARD);
    shell.click("Recent actions");
    shell.expect_unclipped("Undo discard text · Low water · The other bank");
    shell.click("Undo discard text · Low water · The other bank");
    assert_eq!(read(&mut shell, BOARD), edited);
    shell.click("Review text");
    shell.click("Copy my draft");
    shell.expect_clipboard("The other bank", "the named Undo keeps the later edit");
    shell.click("Keep draft");
    shell.press("ctrl-shift-z");
    shell.expect_no_target("Review text", "Redo discards only the recovered draft");
    assert_eq!(read(&mut shell, BOARD), edited);
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, BOARD), saved);
    shell.press("ctrl-z");
    shell.click("Review text");
    shell.click("Copy my draft");
    shell.expect_clipboard("The other bank", "Undo still restores the discarded draft");
    shell.click(crate::design::RELOAD_DRAFT);
    shell.click("Canvas item From the river");
    shell.press("enter");
    shell.click("Text card editor");
    shell.press("ctrl-a");
    shell.insert_text("At the bridge");
    shell.update_and_notify(crate::gui::SplatRoot::checkpoint);
    shell.update_app(|app| app.recovery.finish_writes(true));
    let mut shell = shell.restart("canvas-recovered", crate::gui::harness::Exit::Crash);
    shell.open_draft("Text card · Low water · At the bridge · World");
    shell.click("Copy my draft");
    shell.expect_clipboard("At the bridge", "the new words survive a restart");
    shell.click("Keep draft");
    shell.right_click("Canvas item From the river");
    shell.click(Query::menu("Make a World note…"));
    shell.expect_contains("Review the text card draft before making a note.");
    shell.click("Review text");
    shell.click(crate::design::RELOAD_DRAFT);
    shell.right_click("Canvas item From the river");
    shell.click(Query::menu("Make a World note…"));
    shell.expect_unclipped("Undo discard text · Low water · At the bridge");
    shell.click("Undo discard text · Low water · At the bridge");
    shell.click("Make note");
    shell.expect_contains("Review the text card draft before making a note.");
    assert!(
        !shell
            .campaign()
            .path
            .join("Notes/From the river.md")
            .exists()
    );
    shell.click("Cancel");
    move_board(&mut shell, "Low water", "Away");
    shell.choose_menu("More actions for Low water", "Reload canvases");
    pick_card(&mut shell, "From the river");
    shell.press("enter ctrl-a");
    shell.insert_text("At the ford");
    write(&mut shell, "Canvases/Away.canvas", &original);
    shell.focus_window_again();
    shell.click("Keep draft");
    shell.choose_menu("More actions for Away", "Rename canvas…");
    shell.replace_in("Canvas name", "Low water");
    shell.press("enter");
    shell.update_and_notify(crate::gui::SplatRoot::checkpoint);
    shell.update_app(|app| app.recovery.finish_writes(true));
    let mut shell = shell.restart("canvas-recovered", crate::gui::harness::Exit::Crash);
    for words in ["At the ford", "At the bridge"] {
        shell.open_draft(&format!("Text card · Low water · {words} · World"));
        shell.click("Copy my draft");
        shell.expect_clipboard(words, "both versions survive a board rename");
        shell.click("Keep draft");
    }
}

/// Another program gives a canvas another name.
fn move_board(shell: &mut Shell, from: &str, to: &str) {
    let folder = shell.campaign().path.join("Canvases");
    let [from, to] = [from, to].map(|name| folder.join(format!("{name}.canvas")));
    splat_campaign::file_batch::move_new(&from, &to).unwrap();
}

#[test]
fn a_reopened_canvas_offers_only_a_copy_of_the_original_card() {
    for refused_before_reload in [false, true] {
        let mut shell = world("canvas-redo-reopened", 1920., 1080.);
        let original = read(&mut shell, BOARD);
        let empty = shell.expect_unclipped("Card Old quay").origin + point(px(624.), px(10.));
        shell.click_at_count(empty, 2);
        let words = "The ferryman waits for a signal.";
        shell.insert_text(words);
        shell.press("escape ctrl-z");
        assert_eq!(read(&mut shell, BOARD), original);

        if refused_before_reload {
            let outside = original.replace("Goes home?", "Safe passage");
            write(&mut shell, BOARD, &outside);
            shell.press("ctrl-shift-z");
            shell.expect_contains("Try Redo again");
            assert_eq!(read(&mut shell, BOARD), outside);
            write(&mut shell, BOARD, &original);
        }

        // Both the name and every byte return, but the old tab is gone.
        for (from, to) in [("Low water", "Away"), ("Away", "Low water")] {
            move_board(&mut shell, from, to);
            shell.choose_menu(&format!("More actions for {from}"), "Reload canvases");
            shell.expect_unclipped(&format!("More actions for {to}"));
        }
        if refused_before_reload {
            assert!(!shell.has_text(|words| words.contains("Try Redo again")));
        } else {
            shell.press("ctrl-shift-z");
            shell.expect_contains(
                "The original Low water.canvas is not open. Copy the text from Recent actions.",
            );
            assert_eq!(read(&mut shell, BOARD), original);
            shell.capture_step("canvas-redo-reopened__copy-only");
        }
        shell.press("ctrl-shift-z");
        shell.expect_contains("Nothing more to redo.");
        shell.click("Recent actions");
        shell.click_starting("Copy text · Redo failed · ");
        shell.expect_clipboard(words, "the lost tab still owns the whole text card");
        assert_eq!(read(&mut shell, BOARD), original);
    }

    // Undo of creation holds the tab for Redo until that step itself is lost.
    let mut shell = world("canvas-redo-held", 1200., 800.);
    shell.type_in("New canvas", "High water");
    shell.press("enter");
    let file = "Canvases/High water.canvas";
    let blank = read(&mut shell, file);
    let empty = shell.expect_unclipped("Canvas area").center();
    shell.click_at_count(empty, 2);
    let words = "Bring the ferry home.";
    shell.insert_text(words);
    shell.press("escape");
    let with_card = read(&mut shell, file);
    assert!(with_card.contains(words));
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, file), blank);
    shell.press("ctrl-z");
    assert!(!shell.campaign().path.join(file).exists());
    shell.press("ctrl-shift-z ctrl-shift-z");
    assert_eq!(read(&mut shell, file), with_card);
    shell.press("ctrl-z ctrl-z");
    assert!(!shell.campaign().path.join(file).exists());
    let other = read(&mut shell, BOARD);
    write(&mut shell, file, &other);
    shell.choose_menu("More actions for Low water", "Reload canvases");
    shell.press("ctrl-shift-z");
    shell.expect_contains("High water.canvas already exists");
    shell.press("ctrl-shift-z");
    shell.expect_contains("Press again to redo.");
    shell.press("ctrl-shift-z");
    shell.expect_contains(
        "The original High water.canvas is not open. Copy the text from Recent actions.",
    );
    shell.press("ctrl-shift-z");
    shell.expect_contains("Nothing more to redo.");
    shell.click("Recent actions");
    shell.click_starting("Copy text · Redo failed · ");
    shell.expect_clipboard(words, "the discarded creation keeps the card for Copy");
    assert_eq!(read(&mut shell, file), other);

    // A duplicate can already have arrows when the DM first opens it. The
    // words kept on Escape belong to its tab, even across a successful Redo.
    let mut shell = world("canvas-redo-labels", 1200., 800.);
    let original = read(&mut shell, BOARD);
    shell.choose_menu("More actions for Low water", "Duplicate canvas…");
    shell.replace_in("Canvas name", "High water");
    shell.press("enter");
    shell.click_through(&["Mara Venn → Fallow Reach, Goes home?", "Edit label"]);
    shell.replace_in("Arrow label (optional)", "An earlier idea");
    shell.press("escape");
    shell.expect_unclipped("Resume label");
    shell.press("ctrl-z");
    assert!(!shell.campaign().path.join(file).exists());
    shell.press("ctrl-shift-z");
    shell.click("Resume label");
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard("An earlier idea", "the first Redo restores the same tab");
    let label = "The ferryman waits for a signal.";
    shell.replace_in("Arrow label (optional)", label);
    shell.press("escape");
    shell.click_through(&["Card Mara Venn", "Draw arrow", "Card Fallow Reach"]);
    let second = "Return before sunrise.";
    shell.insert_text(second);
    shell.press("escape");
    shell.expect_contains("Label kept on this canvas.");
    assert_eq!(read(&mut shell, file), original);
    shell.press("ctrl-z");
    assert!(!shell.campaign().path.join(file).exists());
    let replacement = original.replace("Goes home?", "Takes the bridge");
    write(&mut shell, file, &replacement);
    shell.choose_menu("More actions for Low water", "Reload canvases");
    shell.press("ctrl-shift-z");
    shell.expect_contains("High water.canvas already exists");
    shell.expect_contains("Copy the text from Recent actions.");
    shell.click("Dismiss this message");
    shell.click("High water");
    shell.expect_no_target("Resume label", "the replacement has its own arrows");
    shell.press("ctrl-shift-z");
    shell.expect_contains("Nothing more to redo.");
    shell.show_page(crate::Page::Timeline);
    shell.click("Recent actions");
    shell.click_starting("Copy text · Redo failed · ");
    shell.expect_clipboard(
        &format!("{label}\n\n{second}"),
        "both latest labels, without the old one",
    );
    assert_eq!(read(&mut shell, file), replacement);
    assert_eq!(read(&mut shell, BOARD), original);
}

fn move_campaign(shell: &mut Shell) -> std::path::PathBuf {
    let campaign = shell.campaign();
    let away = campaign.path.with_extension("away");
    splat_campaign::file_batch::move_new(&campaign.path, &away).unwrap();
    shell.click("Settings");
    crate::hermetic::closed::next_folder(away.clone());
    shell.click(&format!("id:campaign-find-{}", campaign.id));
    assert_eq!(shell.campaign().path, away);
    away
}

#[test]
fn a_text_draft_follows_a_moved_campaign() {
    for move_first in [true, false] {
        let mut shell = world("canvas-moved", 1200., 800.);
        let campaign = shell.campaign();
        let away = campaign.path.with_extension("away");
        let outside = format!("{}\n", read(&mut shell, BOARD));
        for relocate in [move_first, !move_first] {
            if relocate {
                move_campaign(&mut shell);
                shell.click_through(&["World", "Canvases"]);
            } else {
                shell.click("Card Mara Venn");
                shell.press("escape");
                shell.type_text("At the jetty");
                write(&mut shell, BOARD, &outside);
                shell.focus_window_again();
                shell.click("Keep draft");
            }
        }
        let parked = shell.read(|root| root.pages.canvas.parked.len());
        shell.click("Settings");
        let other = shell.read_app(|app| app.campaigns.all()[1].id);
        shell.click(&format!("id:campaign-open-{other}"));
        assert_eq!(shell.campaign().id, other);
        shell.click(&format!("id:campaign-open-{}", campaign.id));
        assert_eq!(shell.campaign().path, away);
        let mut shell = shell.reopen("canvas-moved");
        shell.open_draft("Text card · Low water · At the jetty · World");
        shell.click("Copy my draft");
        shell.expect_clipboard("At the jetty", "the draft follows its campaign");
        assert_eq!(read(&mut shell, BOARD), outside);
        assert_eq!(parked, 0, "the old folder kept a second workspace");
    }
}

#[test]
fn canvas_selection_keyboard_and_file() {
    use crate::gui::pages::sessions::note::visible_editor;
    let mut shell = world("canvas-selection", 1920., 1080.);
    new_session_on_page(&mut shell, "The crossing");
    shell.choose_menu("Left panel view", "Canvas");
    let original = read(&mut shell, BOARD);
    let mut removed: serde_json::Value = serde_json::from_str(&original).unwrap();
    removed["nodes"].as_array_mut().unwrap().remove(0);
    removed["edges"] = json!([]);
    // The fixture writes each node on one line. Removal preserves those bytes.
    let removed = format!(
        "{{\n  \"edges\": [],\n  \"nodes\": {}\n}}\n",
        removed["nodes"]
    );
    let focused = |shell: &mut Shell| {
        if shell.read_root_window(|root, window, cx| {
            visible_editor(root).is_some_and(|editor| editor.focused(window, cx))
        }) {
            return "draft";
        }
        for (title, place) in [
            ("Canvas area", "board"),
            ("Card Mara Venn", "chosen"),
            ("Card Fallow Reach", "other"),
        ] {
            if let Some(bounds) = shell.bounds(title)
                && probe::focused().is_some_and(|(at, _)| at == bounds)
            {
                return place;
            }
        }
        "elsewhere"
    };
    for who in ["chosen", "other"] {
        for removed in 0..2 {
            shell.click("Card Fallow Reach");
            let at = shell.expect_unclipped("Card Mara Venn").center();
            shell.click_at_with(at, gpui::Modifiers::shift());
            shell.expect_unclipped("Remove 2 cards");
            if who == "other" {
                // Between the two cards, clear of the edge that resizes one.
                let gap = at + point(px(196.), px(0.));
                shell.drag(gap, gap + point(px(12.), px(0.)));
                shell.press("tab");
                shell.drag(gap + point(px(12.), px(0.)), gap);
                shell.press("tab");
            }
            assert_eq!(focused(&mut shell), who);
            let mut doc: serde_json::Value = serde_json::from_str(&original).unwrap();
            doc["nodes"].as_array_mut().unwrap().remove(removed);
            doc["edges"] = json!([]);
            write(&mut shell, BOARD, &doc.to_string());
            shell.focus_window_again();
            let lost = (removed == 0) == (who == "chosen");
            assert_eq!(focused(&mut shell), if lost { "board" } else { who });
            assert!(selected(&mut shell).is_none());
            write(&mut shell, BOARD, &original);
            shell.focus_window_again();
        }
    }
    let mut errors = Vec::new();
    for place in ["chosen", "other", "board", "draft"] {
        for act in ["delete", "escape", "click", "wobble", "refresh", "pan"] {
            shell.click("Card Mara Venn");
            // Clear of the edge that resizes the card, also after the board moves 12 px.
            let gap = shell.expect_unclipped("Card Mara Venn").origin + point(px(298.), px(9.));
            if matches!(place, "other" | "board") {
                // At the left limit a pan puts the keyboard on the board without scrolling.
                shell.drag(gap, gap + point(px(12.), px(0.)));
                if place == "other" {
                    shell.press("tab");
                }
            } else if place == "draft" {
                shell.click("Note text");
            }
            assert_eq!(
                (selected(&mut shell).as_deref(), focused(&mut shell)),
                (Some("mara"), place),
                "setup for {act}"
            );
            let (selection, keyboard, file) = match act {
                "click" | "wobble" => {
                    let dx = if act == "click" { 0. } else { 1. };
                    shell.drag(gap, gap + point(px(dx), px(0.)));
                    (None, "board", &original)
                }
                "pan" => {
                    shell.drag(gap, gap - point(px(12.), px(0.)));
                    (Some("mara"), "board", &original)
                }
                "refresh" => {
                    write(&mut shell, BOARD, &removed);
                    shell.focus_window_again();
                    (
                        None,
                        if place == "chosen" { "board" } else { place },
                        &removed,
                    )
                }
                key => {
                    shell.press(key);
                    match (key, place) {
                        ("delete", "chosen") => (None, "board", &removed),
                        ("escape", "chosen" | "other" | "board") => (None, "board", &original),
                        _ => (Some("mara"), place, &original),
                    }
                }
            };
            let got = selected(&mut shell);
            let focus = focused(&mut shell);
            let saved = read(&mut shell, BOARD);
            if got.as_deref() != selection || focus != keyboard || saved != *file {
                errors.push(format!(
                    "{place} / {act}: selection {got:?}, keyboard {focus}, file matches {}",
                    saved == *file
                ));
            }
            if saved != original {
                write(&mut shell, BOARD, &original);
                shell.focus_window_again();
            }
            if act == "pan" {
                shell.drag(gap - point(px(12.), px(0.)), gap);
            }
        }
    }
    assert!(
        errors.is_empty(),
        "selection, keyboard and canvas file: {errors:#?}"
    );
}

#[test]
fn cards_and_arrows_by_key_and_menu() {
    let mut shell = world("world-canvas-navigation", 1200., 800.);
    let saved = read(&mut shell, BOARD);
    let mut file: serde_json::Value = serde_json::from_str(&saved).unwrap();
    file["nodes"].as_array_mut().unwrap().truncate(2);
    for label in ["", "Goes home?"] {
        file["edges"][0]["label"] = json!(label);
        write(&mut shell, BOARD, &file.to_string());
        shell.focus_window_again();
        shell.click("Card Mara Venn");
        let dot = "Drag from right of Mara Venn";
        let handle = shell.expect_unclipped(dot);
        let end = shell.expect_unclipped("Canvas card Mara Venn");
        // A click on the dot selects the arrow under it.
        let at = point(end.right() + px(14.), end.center().y);
        hover(&mut shell, at);
        assert_eq!(shell.expect_unclipped(dot), handle, "unmoved on hover");
        if !label.is_empty() {
            assert!(shell.shows_text(label));
        }
        shell.click_at(at);
        shell.expect_unclipped("Remove arrow");
        shell.press("escape");
        shell.button_at(at, gpui::MouseButton::Right, Default::default());
        shell.expect_unclipped(Query::menu("Reverse"));
        shell.press("escape escape");
        hover(&mut shell, handle.center());
        let to = shell.expect_unclipped("Card Fallow Reach").center();
        shell.drag(handle.center(), to);
        assert_eq!(board(&mut shell).edges().len(), 2, "{label}");
        shell.click(if label.is_empty() {
            "Undo add arrow “Arrow 2 · Mara Venn → Fallow Reach”"
        } else {
            "Undo add arrow “Mara Venn → Fallow Reach”"
        });
    }

    // The dot goes over a short vertical line, but never over the words that show on hover.
    file["nodes"][1]["x"] = json!(0);
    file["nodes"][1]["y"] = json!(312);
    for label in ["", "The last ferry leaves at sunset"] {
        file["edges"][0]["label"] = json!(label);
        write(&mut shell, BOARD, &file.to_string());
        shell.focus_window_again();
        let mara = shell.expect_unclipped("Canvas card Mara Venn");
        hover(&mut shell, mara.center());
        assert_eq!(
            shell.has_target("Drag from bottom of Mara Venn"),
            label.is_empty(),
            "reserve the full hover label"
        );
        if !label.is_empty() {
            hover(&mut shell, point(mara.center().x, mara.bottom() + px(18.)));
            assert!(shell.shows_text(label));
            shell.capture("world-canvas__stacked-long-label__1200x800");
            shell.click_at(point(mara.center().x, mara.bottom() + px(18.)));
            shell.expect_unclipped("Remove arrow");
            let words = shell.expect_text(label.into());
            for part in ["start", "end"] {
                let hit =
                    shell.expect_unclipped(&format!("Move the {part} of Mara Venn → Fallow Reach"));
                let ring = gpui::Bounds::centered_at(hit.center(), gpui::size(px(12.), px(12.)));
                assert!(!ring.intersects(&words), "{part}: {ring:?} over {words:?}");
            }
            shell.press("escape");
        }
    }

    // The top dot would cover the earlier card’s Open control.
    file["edges"] = json!([]);
    file["nodes"][1]["x"] = json!(112);
    file["nodes"][1]["y"] = json!(32);
    write(&mut shell, BOARD, &file.to_string());
    shell.focus_window_again();
    shell.click("Card Fallow Reach");
    let open = shell.expect_unclipped("Open Mara Venn in World");
    hover(&mut shell, open.center());
    shell.click_at(open.center());
    shell.expect_no_target("Canvas area", "the earlier card keeps its Open control");
    shell.press("alt-left");

    file["nodes"].as_array_mut().unwrap().truncate(1);
    write(&mut shell, BOARD, &file.to_string());
    shell.focus_window_again();
    shell.screen_reader();
    shell.click("Card Mara Venn");
    let reason = "Add a second card first.";
    assert_eq!(
        shell.accessible("Button", "Draw arrow")["description"],
        reason
    );
    shell.press("a");
    shell.expect_contains(reason);
    shell.expect_focus("Card Mara Venn");
    shell.right_click("Card Mara Venn");
    shell.accessible("MenuItem", &format!("Draw arrow. {reason}"));
    shell.click(Query::menu("Draw arrow"));
    shell.expect_unclipped(Query::menu("Add linked note…"));
    shell.press("escape");
    shell.press("shift-f10 end up enter");
    let search = "Find or create a note to link from Mara Venn";
    shell.expect_unclipped(search);
    shell.expect_accessible_focus(search);
    shell.type_text("Mara Venn");
    shell.press("enter");
    shell.expect_unclipped("Mara Venn · NPC · Notes/Mara Venn.md · Starting card");
    shell.expect_words("From Mara Venn");
    shell.expect_focus(search);
    assert!(!shell.shows_text("Choose another card for this arrow."));
    assert_eq!(read(&mut shell, BOARD), file.to_string());
    shell.press("ctrl-a");
    shell.type_text("Fallow Reach");
    shell.press("enter");
    let linked = board(&mut shell);
    let arrow = linked.edges().first().unwrap();
    assert_eq!(arrow.from, "mara");
    assert_eq!(arrow.to, linked.cards()[1].id);
    assert!(matches!(arrow.from_side, Some(crate::canvas::Side::Right)));
    shell.click("Undo add card and arrow");
    assert_eq!(read(&mut shell, BOARD), file.to_string());
    write(&mut shell, BOARD, &saved);
    shell.focus_window_again();
    let mut outside = board(&mut shell);
    outside.connect("reach", "mara", "Lives here?").unwrap();
    shell.focus_window_again();
    let original = read(&mut shell, BOARD);
    let note = read(&mut shell, MARA);
    shell.click("Card Fallow Reach");
    shell.press("ctrl-alt-down");
    assert_eq!(selected(&mut shell).as_deref(), Some("quay"));
    shell.press("ctrl-alt-up a");
    assert_eq!(selected(&mut shell).as_deref(), Some("reach"));
    shell.expect_unclipped("Find by name, type or file");
    shell.press("escape");
    shell.click("Cancel");
    shell.right_click("Edit Mara Venn");
    shell.click("Copy note link");
    shell.expect_clipboard("[[Mara Venn]]", "a link to the card's note");
    let mara = shell.campaign().path.join(MARA);
    shell.right_click("Card Mara Venn");
    shell.click("Copy note file");
    assert!(shell.inspect(|cx| matches!(
        cx.read_from_clipboard().unwrap().entries.as_slice(),
        [gpui::ClipboardEntry::ExternalPaths(files)] if files.paths() == [mara]
    )));
    // The menu and Delete remove the card with its arrows, and never the note.
    for keys in ["shift-f10 end enter", "delete"] {
        shell.click("Card Mara Venn");
        shell.press(keys);
        let removed = board(&mut shell);
        assert!(removed.card("mara").is_none() && removed.edges().is_empty());
        shell.expect_focus("Canvas area");
        if keys == "delete" {
            let area = shell.expect_unclipped("Canvas area");
            let edge = point(area.left() - FOCUS_WIDTH / 2., area.center().y);
            let picture = shell.capture_pixels("world-canvas__removed__1200x800");
            assert!(
                shell.has_ink(&picture, edge, crate::gui::theme::colors().well),
                "the board takes the keyboard without a ring around the viewport"
            );
        }
        shell.press("delete");
        assert!(
            selected(&mut shell).is_none()
                && board(&mut shell).card("reach").is_some()
                && probe::focused().is_some_and(|(at, _)| Some(at) == probe::find("Canvas area")),
            "a second Delete leaves the board unselected and the next card safe"
        );
        assert_eq!(read(&mut shell, MARA), note);
        assert!(
            shell.has_text(|text| text.contains("Removed “Mara Venn” and 2 arrows.")),
            "the result names the card and counts the arrows"
        );
        shell.press("ctrl-z");
        assert_eq!(
            read(&mut shell, BOARD),
            original,
            "Undo restores the whole canvas"
        );
        if keys == "delete" {
            assert!(
                probe::focused().is_some_and(|(at, _)| Some(at) == probe::find("Card Mara Venn")),
                "Undo returns the keyboard to the restored card"
            );
            shell.capture("world-canvas__restored__1200x800");
        }
    }
    shell.click("Card Mara Venn");
    shell.press("enter ctrl-end");
    shell.type_text(" The lantern.");
    let title = shell.expect_unclipped("Card Mara Venn");
    let back_to_title = |shell: &mut Shell| {
        for _ in 0..8 {
            shell.press("shift-tab");
            if probe::focused().is_some_and(|(at, _)| at == title) {
                return;
            }
        }
        panic!("Shift+Tab should reach the card title");
    };
    back_to_title(&mut shell);
    shell.press("enter");
    shell.type_text(" Lit.");
    back_to_title(&mut shell);
    shell.press("escape");
    let cleared = selected(&mut shell).is_none()
        && !shell.has_target("Canvas note text")
        && probe::focused().is_some_and(|(at, _)| Some(at) == probe::find("Canvas area"));
    shell.right_click("Card Mara Venn");
    shell.click("Copy note");
    let copied = shell.clipboard_text().unwrap();
    assert!(
        cleared && copied.trim_end().ends_with("The lantern. Lit."),
        "Escape on the title closes its editor and focuses the board, keeping the draft"
    );
    shell.click("Card Mara Venn");
    for (link, id) in [
        ("Mara Venn → Fallow Reach, Goes home?", "reach"),
        ("Fallow Reach → Mara Venn, Lives here?", "mara"),
        ("Mara Venn → Fallow Reach, Goes home?", "reach"),
    ] {
        shell.click(link);
        shell.click("Go to target");
        assert_eq!(selected(&mut shell).as_deref(), Some(id));
    }
    shell.press("enter ctrl-home delete");
    shell.expect_unclipped("Canvas note text");
    assert_eq!(read(&mut shell, BOARD), original, "Delete edits the text");
    shell.press("ctrl-z escape");
    shell.click_through(&["Fallow Reach → Mara Venn, Lives here?", "Remove arrow"]);
    let remaining = board(&mut shell);
    assert_eq!(remaining.edges().len(), 1);
    assert_eq!(remaining.edges()[0].id, "trip");
    shell.expect_contains("Removed arrow “Fallow Reach → Mara Venn, Lives here?”.");
    shell.click("Undo remove arrow “Fallow Reach → Mara Venn, Lives here?”");
    assert_eq!(read(&mut shell, BOARD), original);
    shell.press("ctrl-k");
    shell.click_through(&["Card Mara Venn", "Draw arrow"]);
    assert!(probe::focused().is_some_and(|(at, _)| Some(at) == probe::find("Card Mara Venn")));
    shell.press("escape");
    shell.expect_unclipped("Draw arrow");
    assert!(
        shell.read_app(|app| app.lookup.drawn()),
        "Escape leaves Lookup open"
    );
    shell.press("escape");
    shell.click_through(&["Card Iron Factors", "Draw arrow"]);
    let origin = shell.expect_unclipped("Card Iron Factors").origin;
    let gap = origin + point(px(284.), px(46.));
    shell.drag(gap, gap - point(px(0.), px(40.)));
    assert_eq!(
        shell.expect_unclipped("Card Iron Factors").top(),
        origin.y - px(40.)
    );
    shell.expect_unclipped("Choose target");
    shell.press("shift-escape");
    shell.expect_unclipped("Draw arrow");
    shell.click("Draw arrow");
    let at = shell.expect_unclipped("Canvas area").origin + point(px(5.), px(5.));
    shell.click_at(at);
    shell.expect_unclipped("Draw arrow");
    assert_eq!(read(&mut shell, BOARD), original);
    shell.click_through(&["Draw arrow", "Card Old quay"]);
    shell.type_text("Owns it?");
    shell.press("tab");
    shell.expect_focus("Start side");
    shell.press("enter end");
    shell.expect_focus(Query::menu("Bottom"));
    shell.press("enter shift-tab");
    shell.expect_focus("Arrow label (optional)");
    shell.press("enter");
    let drawn = board(&mut shell);
    let edge = drawn.edges().last().unwrap();
    let ends = (&*edge.from, &*edge.to, &*edge.label);
    assert_eq!(ends, ("guild", "quay", "Owns it?"));
    assert_eq!(edge.from_side, Some(crate::canvas::Side::Bottom));
    assert_eq!(edge.to_side, Some(crate::canvas::Side::Left));

    // The search keeps its words, and Cancel gives the view and the caret back.
    shell.press("ctrl-n");
    shell.type_text("Beacon");
    shell.click("Card Fallow Reach");
    shell.press("ctrl-n");
    assert_eq!(finding(&mut shell), "Beacon");
    shell.click("Cancel");
    pick_card(&mut shell, "Bridge toll");
    let toll = shell.expect_unclipped("Card Bridge toll");
    shell.press("enter ctrl-home right right right escape");
    shell.click_through(&["Add note", "Cancel"]);
    assert_eq!(shell.expect_unclipped("Card Bridge toll"), toll);
    shell.press("enter ctrl-shift-home ctrl-c");
    shell.expect_clipboard("The", "the caret of this card");
}

#[test]
fn a_text_card_reads_as_a_page_and_starts_an_arrow() {
    let mut shell = world("canvas-text-page", 1200., 800.);
    let text = "## The bell\n\nIt rings **nine** times for [[Mara Venn]].\n\n- [ ] Tell the abbot";
    let file = json!({"nodes": [
        {"id":"bell","type":"text","text":text,"x":0,"y":0,"width":276,"height":200},
        {"id":"plain","type":"text","text":"The tide turns.","x":0,"y":320,"width":276,"height":100},
        {"id":"gate","type":"text","text":"Guards: 4\nCaptain: [[Fallow Reach]]\nGate shut at dusk",
         "x":0,"y":440,"width":400,"height":100},
        {"id":"dues","type":"text","text":"| Who | Owes |\n| --- | --- |\n| Oda | nine crowns |",
         "x":440,"y":440,"width":276,"height":100},
    ], "edges": []});
    write(&mut shell, BOARD, &file.to_string());
    shell.focus_window_again();
    let page = |shell: &mut Shell| {
        assert!(
            !shell.has_text(|words| ["##", "**", "[["].iter().any(|mark| words.contains(mark)))
        );
        shell
            .text_bounds(|words| words.contains("The bell"))
            .expect("the heading")
    };
    let heading = page(&mut shell);
    let to = shell
        .expect_unclipped("Canvas item The bell")
        .bottom_right();
    // One mark in a card leaves each of its lines a line.
    let line = |shell: &mut Shell, line: &str| {
        shell
            .text_bounds(|words| words.contains(line))
            .expect("a line of the card")
    };
    let (first, last) = (line(&mut shell, "Guards"), line(&mut shell, "Gate shut"));
    assert!(last.bottom() - first.top() >= px(55.), "{first:?} {last:?}");
    // Words that fit leave nothing to scroll.
    let card = shell.expect_unclipped("Canvas item Guards: 4");
    let words = shell.expect_bounds("Canvas text gate", "the words of the card");
    assert!(
        card.inset(S + FOCUS_WIDTH).bottom() >= words.bottom(),
        "{card:?} {words:?}"
    );
    // A card without a mark has the type of the others.
    let (plain, marked) = (line(&mut shell, "The tide"), line(&mut shell, "Tell the"));
    assert_eq!(plain.size.height, marked.size.height);
    shell.capture("canvas-text-page__01-read__1200x800");
    shell.screen_reader();
    shell.accessible("Group", "Canvas item The bell");
    shell.accessible("Link", "Mara Venn");
    // A drag on the words moves the card.
    let from = heading.center();
    shell.drag(from, from + point(px(40.), px(0.)));
    assert_eq!(board(&mut shell).card("bell").unwrap().x, 40);
    shell.press("ctrl-z");
    // A double click edits at the word under the pointer. So does a second click in a row, and the
    // second press of a quick pair there does not take the word.
    let start =
        |shell: &mut Shell, words: &str| line(shell, words).bottom_left() + point(px(1.), px(-9.));
    let editor = "Text card editor";
    let saved = |shell: &mut Shell, letter: &str, words: &str| {
        shell.expect_unclipped(editor);
        shell.insert_text(letter);
        shell.press("escape");
        let now = read(shell, BOARD);
        assert!(now.contains(words), "{words}: {now}");
        shell.press("ctrl-z");
        assert_eq!(read(shell, BOARD), file.to_string());
    };
    let gate = start(&mut shell, "Gate shut");
    shell.click_at(gate);
    shell.expect_no_target(editor, "one click selects");
    shell.click_at_count(gate, 2);
    saved(&mut shell, "X", "\\nXGate shut at dusk");
    for quick in [false, true] {
        shell.click_at(gate);
        shell.expect_no_target(editor, "the first click after a visit selects");
        shell.click_at(gate);
        if quick {
            shell.click_at_count(gate, 2);
        }
        saved(&mut shell, "Y", "\\nYGate shut at dusk");
    }
    // One click on another card saves the words and selects that card.
    shell.click_at(gate);
    shell.click_at(gate);
    shell.insert_text("W");
    shell.click("Canvas item The tide turns.");
    shell.expect_no_target(editor, "the click ends the visit");
    assert_eq!(selected(&mut shell).as_deref(), Some("plain"));
    shell.expect_accessible_focus("Canvas item The tide turns.");
    assert!(read(&mut shell, BOARD).contains("\\nWGate shut at dusk"));
    shell.press("ctrl-z");
    // A hand that shakes does not move the card. The mark of a task is not in the words.
    let task = start(&mut shell, "Tell the");
    let shaken = |shell: &mut Shell| {
        shell.hold_and_move(task, task + point(px(3.), px(1.)));
        shell.release(task + point(px(3.), px(1.)));
        assert_eq!(read(shell, BOARD), file.to_string());
    };
    shaken(&mut shell);
    shell.expect_no_target(editor, "the first click selects");
    shell.expect_accessible_focus("Canvas item The bell");
    // A click after another press or key is for the keys, or closes a menu.
    shell.right_click("Canvas item The bell");
    shell.click_at(task);
    shell.expect_no_target(editor, "the click closes the menu");
    shell.press("ctrl-0");
    shell.click_at(task);
    shell.expect_no_target(editor, "a key came between the clicks");
    shell.click_at(task);
    saved(&mut shell, "Z", "- [ ] ZTell the abbot");
    // Space on the card is a key. It is not the first of two clicks.
    for count in [1, 2] {
        shell.click_at(task);
        shell.press("space");
        shell.click_at_count(task, count);
        shell.expect_no_target(editor, "Space came between the clicks");
        shell.press("ctrl-0");
    }
    // A table has a caret in each cell.
    let owed = start(&mut shell, "nine crowns");
    shell.click_at(owed);
    shell.click_at(owed);
    saved(&mut shell, "W", "| Oda | Wnine crowns |");
    // An empty cell takes the caret too. A cell that its row does not have gives the end of the row.
    for (first, rest, row, column, typed) in [
        ("", "", "|   | nine | dusk |", "Who", "| X  | nine | dusk |"),
        ("", "", "| Oda |  | dusk |", "Owes", "| Oda | X | dusk |"),
        ("", "", "| Oda | nine |   |", "Since", "| Oda | nine | X  |"),
        ("", "", "| Oda || dusk |", "Owes", "| Oda |X| dusk |"),
        (
            "",
            "",
            r"| O\|a |  | dusk |",
            "Owes",
            r"| O\|a | X | dusk |",
        ),
        ("", "", "| Oda | nine |", "Since", "| Oda | nine |X"),
        ("", "", "| Oda |", "Since", "| Oda |X"),
        (
            "> ",
            "> ",
            "| Oda |  | dusk |",
            "Owes",
            "| Oda | X | dusk |",
        ),
        (
            "- ",
            "  ",
            "| Oda |  | dusk |",
            "Owes",
            "| Oda | X | dusk |",
        ),
        // Without a last bar the end of the row is in its last cell.
        ("", "", "| Oda", "Owes", "| OdaX"),
        // The third column is there only for the row of Mara.
        ("two", "", "| Oda | nine |", "dusk", "| Oda | nine |X"),
    ] {
        let text = |row: &str| match first {
            "two" => format!("| Who | Owes |\n| --- | --- |\n{row}\n| Mara | ten | dusk |"),
            _ => format!("{first}| Who | Owes | Since |\n{rest}| --- | --- | --- |\n{rest}{row}"),
        };
        let mut one = json!({"nodes": [file["nodes"][3]], "edges": []});
        one["nodes"][0]["text"] = json!(text(row));
        write(&mut shell, BOARD, &one.to_string());
        shell.focus_window_again();
        let x = line(&mut shell, column).left() + px(2.);
        let beside = ["Oda", "O|a", "nine"].into_iter();
        let mut beside = beside.filter_map(|words| shell.text_bounds(|shown| shown == words));
        let at = point(x, beside.next().expect("words in the row").center().y);
        drop(beside);
        shell.click_at(at);
        shell.click_at_count(at, 2);
        shell.expect_unclipped(editor);
        shell.insert_text("X");
        shell.press("escape");
        let now = board(&mut shell).card("dues").unwrap().content.clone();
        let crate::canvas::Content::Text(now) = now else {
            panic!("a text card")
        };
        assert_eq!(now, text(typed), "the letter goes into the empty cell");
    }
    write(&mut shell, BOARD, &file.to_string());
    shell.focus_window_again();
    // An arrow by keyboard: its list opens at the card, and the words stay.
    shell.click_at(heading.center());
    shell.expect_accessible_focus("Canvas item The bell");
    shell.press("tab");
    shell.expect_accessible_focus("Mara Venn");
    shell.expect_unclipped(Query::link("Mara Venn"));
    shell.press("a delete");
    shell.expect_accessible_focus("Mara Venn");
    assert_eq!(read(&mut shell, BOARD), file.to_string());
    shell.press("shift-tab");
    shell.expect_accessible_focus("Canvas item The bell");
    shell.press("a");
    assert_eq!(page(&mut shell), heading, "the words stay");
    let list = shell.expect_unclipped("Find by name, type or file");
    assert!(
        list.left() < to.x && (list.top() - to.y).abs() < px(120.),
        "{list:?} {to:?}"
    );
    shell.capture("canvas-text-page__02-arrow__1200x800");
    shell.type_text("tide");
    shell.press("enter");
    shell.type_text("tolls");
    shell.press("enter");
    assert_eq!(board(&mut shell).edges().len(), 1);
    // A press on a card, here on a link in it, ends the arrow there and closes the list of targets.
    shell.click("Canvas item The tide turns.");
    shell.press("a");
    shell.click(Query::link("Mara Venn"));
    shell.type_text("rings for");
    shell.press("enter");
    let edges = board(&mut shell);
    let edge = edges.edges().last().unwrap();
    assert_eq!((&*edge.from, &*edge.to), ("plain", "bell"));
    // The words of an arrow have room beside a new card.
    shell.click_at(heading.center());
    shell.clip("Low water at six.".to_owned());
    shell.press("ctrl-v escape");
    let at = board(&mut shell)
        .cards()
        .last()
        .map(|card| (card.x, card.y));
    assert_eq!(at, Some((276 + 120, 0)));
    // An arrow to empty space goes on with a text card.
    let original = file.to_string();
    write(&mut shell, BOARD, &original);
    shell.focus_window_again();
    let bell = shell.expect_unclipped("Canvas item The bell");
    let pull = |shell: &mut Shell| {
        hover(shell, bell.center());
        let dot = shell.expect_unclipped("Drag from right of The bell");
        let corner = bell.dilate(FOCUS_WIDTH).top_right();
        shell.drag(dot.center(), corner + point(px(160.), px(40.)));
        shell.expect_focus("Find or create a note to link from The bell");
    };
    pull(&mut shell);
    shell.press("tab tab");
    shell.expect_focus("Text card");
    shell.press("enter");
    shell.expect_unclipped("Text card editor");
    shell.press("escape");
    shell.expect_no_target("Text card editor", "Escape ends the visit");
    assert_eq!(
        read(&mut shell, BOARD),
        original,
        "an empty card and no arrow"
    );
    pull(&mut shell);
    shell.insert_text("The abbot");
    shell.capture("world-canvas__linked-text-picker__1200x800");
    shell.resize(960., 640.);
    shell.expect_unclipped("Text card");
    shell.capture("world-canvas__linked-text-picker__960x640");
    shell.resize(1200., 800.);
    shell.click("Text card");
    let editor = shell.expect_unclipped("Text card editor");
    let picture = shell.capture_pixels("world-canvas__linked-text-pending__1200x800");
    assert_eq!(read(&mut shell, BOARD), original, "nothing is saved yet");
    let gap = gpui::Bounds::from_corners(
        point(bell.right() + px(40.), bell.top()),
        point(editor.left() - px(40.), bell.bottom()),
    );
    let line = shell.paints(&picture, gap, crate::gui::theme::colors().accent);
    assert!(line, "a line goes to the card before its first save");
    shell.insert_text(" listens");
    shell.press("escape");
    use crate::canvas::Side;
    let joined_from = |shell: &mut Shell, start: Side, words: &str| {
        let saved = board(shell);
        let card = saved.cards().last().unwrap();
        let [edge] = saved.edges() else {
            panic!("one arrow, got {:?}", saved.edges());
        };
        assert_eq!(
            (&*edge.from, &*edge.to, card.caption()),
            ("bell", &*card.id, words)
        );
        let sides = (edge.from_side, edge.to_side);
        let expected = (Some(start), Some(Side::Left));
        assert_eq!(format!("{sides:?}"), format!("{expected:?}"));
        (card.x, card.y)
    };
    let joined = |shell: &mut Shell, words: &str| joined_from(shell, Side::Right, words);
    assert_eq!(joined(&mut shell, "The abbot listens"), (276 + 160, 40));
    shell.expect_contains("Added text card and arrow.");
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, BOARD), original, "one Undo takes both");
    // The menu puts it where a linked note goes.
    shell.right_click("Canvas item The bell");
    shell.capture("world-canvas__linked-text-menu__1200x800");
    shell.click(Query::menu("Add linked text"));
    shell.type_text("The monks");
    shell.press("escape");
    assert_eq!(joined(&mut shell, "The monks"), (276 + 120, 0));
    shell.press("ctrl-z");
    // The DM empties the saved card, and another program changes the board. The empty card goes with
    // its arrow, also after a later review. A label or an arrow from the other program keeps it.
    let mut expected = file.clone();
    expected["nodes"][0]["color"] = json!("4");
    for way in [
        "now", "later", "label", "arrow", "parallel", "replaced", "colour", "card",
    ] {
        pull(&mut shell);
        shell.click("Text card");
        shell.type_text("Never mind");
        shell.press("ctrl-s");
        joined(&mut shell, "Never mind");
        shell.press("ctrl-a backspace");
        let mut outside: serde_json::Value =
            serde_json::from_str(&read(&mut shell, BOARD)).unwrap();
        outside["nodes"][0]["color"] = json!("4");
        match way {
            "label" => outside["edges"][0]["label"] = json!("Heard at dawn"),
            "parallel" => {
                let mut extra = outside["edges"][0].clone();
                extra["id"] = json!("another");
                extra["color"] = json!("3");
                outside["edges"].as_array_mut().unwrap().push(extra);
            }
            "replaced" => outside["edges"][0]["id"] = json!("another"),
            "colour" => outside["edges"][0]["color"] = json!("3"),
            "card" => {
                let node = outside["nodes"].as_array_mut().unwrap().last_mut().unwrap();
                node["x"] = json!(711);
                node["height"] = json!(347);
                node["color"] = json!("2");
                node["annotation"] = json!("Watch the east gate");
            }
            "arrow" => {
                let mut back = outside["edges"][0].clone();
                back["id"] = json!("back");
                (back["fromNode"], back["toNode"]) =
                    (back["toNode"].clone(), back["fromNode"].clone());
                outside["edges"].as_array_mut().unwrap().push(back);
            }
            _ => {}
        }
        write(&mut shell, BOARD, &outside.to_string());
        shell.focus_window_again();
        if way == "later" {
            shell.click_through(&["Keep draft", "Review text"]);
            // A removal that is refused keeps the choice.
            outside["nodes"][0]["color"] = json!("5");
            write(&mut shell, BOARD, &outside.to_string());
            shell.click(crate::design::OVERWRITE_DRAFT);
            assert_eq!(read(&mut shell, BOARD), outside.to_string());
            expected["nodes"][0]["color"] = json!("5");
        }
        shell.click(crate::design::OVERWRITE_DRAFT);
        let left: serde_json::Value = serde_json::from_str(&read(&mut shell, BOARD)).unwrap();
        if ["now", "later"].contains(&way) {
            assert_eq!(left["nodes"], expected["nodes"], "{way}");
            assert_eq!(left["edges"], json!([]), "{way}");
        } else {
            assert_eq!(left["edges"], outside["edges"], "{way}");
            if way == "card" {
                let mut kept = outside["nodes"].clone();
                kept.as_array_mut().unwrap().last_mut().unwrap()["text"] = json!("");
                assert_eq!(left["nodes"], kept, "overwrite only the words");
            }
            assert_eq!(
                left["nodes"].as_array().unwrap().last().unwrap()["text"],
                ""
            );
        }
        shell.press("ctrl-z");
        assert_eq!(
            read(&mut shell, BOARD),
            outside.to_string(),
            "{way}: one Undo"
        );
        write(&mut shell, BOARD, &original);
        shell.focus_window_again();
    }
    // A card from another program can take the place that the picker had, so the arrow starts again.
    pull(&mut shell);
    write(&mut shell, BOARD, &expected.to_string());
    shell.click("Text card");
    shell.expect_contains("Low water.canvas changed. Draw the arrow again.");
    shell.expect_no_target("Text card editor", "the place is old");
    write(&mut shell, BOARD, &original);
    shell.focus_window_again();
    // The first card goes before the first save: the words stay, without an arrow.
    pull(&mut shell);
    shell.click("Text card");
    shell.type_text("Keep these words");
    let mut gone = file.clone();
    gone["nodes"].as_array_mut().unwrap().remove(0);
    write(&mut shell, BOARD, &gone.to_string());
    shell.focus_window_again();
    shell.click("Add card");
    let saved = board(&mut shell);
    assert_eq!(saved.cards().last().unwrap().caption(), "Keep these words");
    assert!(saved.edges().is_empty(), "{:?}", saved.edges());
    // The arrow comes back with a draft, from the side that the DM chose.
    write(&mut shell, BOARD, &original);
    shell.focus_window_again();
    hover(&mut shell, bell.center());
    let dot = shell.expect_unclipped("Drag from bottom of The bell");
    shell.drag(dot.center(), bell.bottom_right() + point(px(200.), px(60.)));
    shell.click("Text card");
    shell.type_text("Nine rings");
    shell.update_and_notify(crate::gui::SplatRoot::checkpoint);
    shell.update_app(|app| app.recovery.finish_writes(true));
    let mut shell = shell.restart("canvas-text-page", crate::gui::harness::Exit::Crash);
    assert_eq!(read(&mut shell, BOARD), original);
    shell.open_draft("Text card · Low water · Nine rings · World");
    shell.click("Add card");
    joined_from(&mut shell, Side::Bottom, "Nine rings");
    // The link opens its note.
    shell.click(Query::link("Mara Venn"));
    assert!(shell.read_app(|app| app.lookup.drawn()));

    // The middle button pans from a link too. Only a click of it opens the note in Lookup.
    let mut shell = world("canvas-middle-link", 1200., 800.);
    write(&mut shell, BOARD, &file.to_string());
    shell.focus_window_again();
    let link = shell.expect_unclipped(Query::link("Mara Venn")).center();
    let shown = |shell: &mut Shell| {
        use crate::lookup::panel_view::Showing;
        shell.read_app(|app| matches!(app.lookup.showing(), Showing::Entry(_)))
    };
    let by = point(px(60.), px(40.));
    middle_drag(&mut shell, link, link + by);
    let moved = shell.expect_unclipped(Query::link("Mara Venn")).center();
    assert_eq!(moved, link + by);
    assert!(!shown(&mut shell), "a drag only pans");
    middle_drag(&mut shell, moved, moved);
    assert!(
        !shown(&mut shell),
        "also a drag that comes back to the link"
    );
    shell.button_at(moved, gpui::MouseButton::Middle, Default::default());
    assert!(shown(&mut shell), "a click opens the note");
    // A link in the words has its own action, and the click only selects the card.
    for _ in 0..2 {
        shell.click(Query::link("Mara Venn"));
        assert_eq!(selected(&mut shell).as_deref(), Some("bell"));
        shell.expect_no_target("Text card editor", "the link took the click");
    }
    shell.capture("canvas-text-page__link-clicked__1200x800");

    let mut shell = world("canvas-short-link", 1200., 800.);
    shell.screen_reader();
    // A card with room for just one whole link still gives it the keyboard.
    let mut one = json!({"nodes": [file["nodes"][0]], "edges": []});
    one["nodes"][0]["text"] = json!("[[Mara Venn]]");
    for height in [43, 44, 48] {
        one["nodes"][0]["height"] = json!(height);
        write(&mut shell, BOARD, &one.to_string());
        shell.focus_window_again();
        if height < 44 {
            shell.expect_words("[[Mara Venn]]");
            assert!(Query::link("Mara Venn").starting().is_none());
            continue;
        }
        let link = shell.expect_unclipped(Query::link("Mara Venn"));
        assert!(link.size.height >= px(24.));
        shell.click("Canvas item [[Mara Venn]]");
        shell.press("tab");
        shell.expect_accessible_focus("Mara Venn");
        shell.press("shift-tab");
    }
    shell.click(Query::link("Mara Venn"));
    assert!(shown(&mut shell));
    assert_eq!(selected(&mut shell).as_deref(), Some("bell"));
}

#[test]
fn selected_cards_move_and_leave_together() {
    let mut shell = world("canvas-group", 1200., 800.);
    let mut outside = board(&mut shell);
    outside.connect("vote", "reach", "Visits").unwrap();
    outside.connect("quay", "vote", "Stays").unwrap();
    shell.focus_window_again();
    let original = read(&mut shell, BOARD);
    // Two lines use the same side of the same card. Stays runs behind another card.
    for zoom in ["Actual size", "Fit"] {
        shell.click_starting(zoom);
        for (line, other, label) in [
            ("Old quay → The council vote, Stays", "Old quay", "stays"),
            (
                "The council vote → Fallow Reach, Visits",
                "Fallow Reach",
                "visits",
            ),
        ] {
            let at = shell.expect_unclipped(line).center();
            hover(&mut shell, at);
            for state in ["hover", "selected"] {
                if state == "selected" {
                    shell.click(line);
                    let away = shell.expect_unclipped("Card Mara Venn").center();
                    hover(&mut shell, away);
                    shell.expect_unclipped("Edit label");
                }
                let picture = shell.capture_pixels(&format!(
                    "world-canvas__{label}-{}-{state}__1200x800",
                    if zoom == "Fit" { "fit" } else { "actual" }
                ));
                for name in [
                    "Old quay",
                    "The council vote",
                    "Fallow Reach",
                    "The missing cargo",
                ] {
                    let card =
                        shell.expect_bounds(&format!("Canvas card {name}"), "a visible border");
                    let top = card.origin + point(card.size.width / 4., px(0.));
                    let sample = gpui::Bounds::centered_at(top, gpui::size(S, S));
                    let lit = shell.paints(&picture, sample, crate::gui::theme::colors().accent);
                    assert_eq!(
                        lit,
                        name == other || name == "The council vote",
                        "{zoom} {line} {state} at {name}"
                    );
                }
            }
            shell.press("escape");
        }
    }
    shell.click_starting("Actual size");
    assert_eq!(read(&mut shell, BOARD), original);
    let body = shell.expect_unclipped("Edit Mara Venn").center();
    shell.click_at(body);
    shell.expect_no_target("Canvas note text", "one click selects");
    assert_eq!(selected(&mut shell).as_deref(), Some("mara"));
    let shift = gpui::Modifiers::shift();
    let reach = shell.expect_unclipped("Card Fallow Reach").center();
    shell.click_at(reach);
    let kind = shell.text_bounds(|s| s == "NPC").unwrap();
    shell.click_at_with(kind.center(), shift);
    shell.expect_unclipped("Remove 2 cards");
    shell.click_at(body);
    let ctrl = shell.update(|_, _, cx| gpui::Modifiers::secondary_key(cx));
    shell.click_at_with(reach, ctrl);
    shell.expect_unclipped("Remove 2 cards");
    shell.click_at_with(reach, ctrl);
    shell.expect_no_target("Remove 2 cards", "Ctrl+click takes a card out");
    shell.click_at_with(reach, shift);
    shell.expect_unclipped("Remove 2 cards");
    let before = shell.expect_unclipped("Canvas area");
    let delta = point(px(51.), px(32.));
    shell.hold_and_move(body, body + delta);
    assert_eq!(
        shell.expect_unclipped("Card Fallow Reach").center(),
        reach + delta
    );
    shell.release(body + delta);
    assert!(!shell.has_text(|s| s.contains("Moved 2 cards.")));
    shell.expect_unclipped("Undo move 2 cards");
    assert_eq!(shell.expect_unclipped("Canvas area"), before);
    let saved = board(&mut shell);
    for (id, x) in [("mara", 51), ("reach", 363), ("vote", 624)] {
        let card = saved.card(id).unwrap();
        assert_eq!((card.x, card.y), (x, if id == "vote" { 0 } else { 32 }));
    }
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, BOARD), original);
    shell.press("ctrl-z");
    shell.expect_words("Nothing more to undo.");
    assert_eq!(read(&mut shell, BOARD), original);
    shell.press("escape");
    let start = shell.expect_unclipped("Canvas area").origin + point(px(5.), px(5.));
    let end = start + point(px(609.), px(295.));
    for key in ["escape", "shift-escape"] {
        shell.mouse(MouseInput::Down, start, shift);
        shell.mouse(MouseInput::Move, end, shift);
        shell.press(key);
        shell.mouse(MouseInput::Up, end, shift);
        shell.press("delete");
        assert_eq!(read(&mut shell, BOARD), original, "{key} cancels the box");
    }
    shell.mouse(MouseInput::Down, start, shift);
    shell.mouse(MouseInput::Move, end, shift);
    shell.capture("world-canvas__box__1200x800");
    shell.mouse(MouseInput::Up, end, shift);
    shell.expect_unclipped("Remove 2 cards");
    shell.press("right");
    let moved = board(&mut shell);
    assert_eq!(
        (
            moved.card("mara").unwrap().x,
            moved.card("reach").unwrap().x
        ),
        (16, 328)
    );
    let before_removal = read(&mut shell, BOARD);
    // Hover an unrelated arrow while the two cards are still selected.
    let stays = shell.expect_unclipped("Old quay → The council vote, Stays");
    hover(&mut shell, stays.center());
    shell.expect_unclipped("Remove 2 cards");
    let picture = shell.capture_pixels("world-canvas__selection__1200x800");
    let accent = crate::gui::theme::colors().accent;
    for (name, selected) in [
        ("Mara Venn", true),
        ("Fallow Reach", true),
        ("The council vote", false),
        ("Old quay", false),
    ] {
        // Sample a straight run of the top edge away from grips and arrow ports.
        let card = shell.expect_unclipped(&format!("Canvas card {name}"));
        let top = card.origin + point(card.size.width / 4., -FOCUS_WIDTH);
        let lit = (0..24)
            .filter(|&dx| {
                shell.paints(
                    &picture,
                    gpui::Bounds::new(top + point(px(dx as f32), px(0.)), gpui::size(px(1.), S)),
                    accent,
                )
            })
            .count();
        assert!(lit > 0, "{name} lost its outline");
        assert_eq!(lit == 24, selected, "{name} has {lit} accent pixels");
    }
    shell.press("delete delete");
    let rest = board(&mut shell);
    assert!(
        rest.card("mara").is_none()
            && rest.card("reach").is_none()
            && rest.cards().len() == 7
            && rest.edges().len() == 1
            && rest.edges()[0].label == "Stays"
    );
    shell.expect_contains("Removed 2 cards and 2 arrows.");
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, BOARD), before_removal);
    shell.click("Card Old quay");
    shell.press("ctrl-a");
    shell.click("Remove 9 cards");
    assert!(board(&mut shell).cards().is_empty());
    shell.press("ctrl-z");
    assert_eq!(board(&mut shell).cards().len(), 9);

    // A group goes around the chosen cards and behind them. Obsidian takes its fields as they are.
    let before = read(&mut shell, BOARD);
    shell.press("escape");
    shell.click("Card Fallow Reach");
    let mara = shell.expect_unclipped("Edit Mara Venn").center();
    shell.click_at_with(mara, shift);
    // A copy that Splat refuses leaves the board where it is.
    shell.press("ctrl-d");
    shell.expect_contains("Duplicate only the other cards.");
    assert_eq!(shell.expect_unclipped("Edit Mara Venn").center(), mara);
    assert_eq!(read(&mut shell, BOARD), before);
    let rest = shell.expect_unclipped("Group").center();
    shell.click("Group");
    let area = shell.expect_unclipped("Canvas area");
    let frame = shell.bounds("Canvas item ").unwrap();
    assert!(
        area.contains(&frame.origin),
        "the place of the name: {frame:?}"
    );
    shell.type_text("The ferry");
    shell.press("enter");
    let nodes = |shell: &mut Shell| -> Vec<serde_json::Value> {
        let file: serde_json::Value = serde_json::from_str(&read(shell, BOARD)).unwrap();
        file["nodes"].as_array().unwrap().clone()
    };
    let grouped = nodes(&mut shell);
    let frame = &grouped[0];
    assert_eq!(
        (&frame["type"], &frame["label"]),
        (&json!("group"), &json!("The ferry"))
    );
    let edges = |node: &serde_json::Value| {
        let of = |key: &str| node[key].as_i64().unwrap();
        [
            of("x"),
            of("y"),
            of("x") + of("width"),
            of("y") + of("height"),
        ]
    };
    let [left, top, right, bottom] = edges(frame);
    let inside = |node: &&serde_json::Value| {
        let [x, y, to_x, to_y] = edges(node);
        left < x && top < y && to_x < right && to_y < bottom
    };
    let held: Vec<_> = grouped[1..].iter().filter(inside).collect();
    let held: Vec<_> = held
        .iter()
        .map(|node| node["id"].as_str().unwrap())
        .collect();
    assert_eq!(held, ["mara", "reach"]);
    // The cards are still selected. A resize of the group shows and changes the group alone.
    let grip = shell.expect_bounds("Resize the height of The ferry", "the lower edge");
    let grip = area.intersect(&grip).origin + point(px(18.), px(8.));
    shell.hold_and_move(grip, grip + point(px(0.), px(20.)));
    let previews = crate::gui::kit::probe::names();
    let previews = previews.iter().filter(|name| *name == "Selection preview");
    assert_eq!(previews.count(), 1, "the preview of the group");
    shell.press("escape");
    shell.release(grip);
    // The zoom below keeps the point under the pointer.
    hover(&mut shell, rest);
    shell.capture("world-canvas__group__1200x800");
    // The cards leave the name free in a small view too.
    shell.press("ctrl-- ctrl-- ctrl-- ctrl-- ctrl--");
    let name = shell.text_bounds(|text| text == "The ferry").unwrap();
    let card = shell.expect_unclipped("Canvas card Mara Venn");
    assert!(name.bottom() <= card.top(), "{name:?} over {card:?}");
    let bar = shell.expect_unclipped("Canvas actions");
    assert!(!bar.intersects(&name), "{bar:?} over {name:?}");
    hover(&mut shell, card.center());
    shell.capture("world-canvas__group-dots__1200x800");
    let sides = ["top", "right", "bottom", "left"];
    let dots = sides.map(|side| shell.bounds(&format!("Drag from {side} of Mara Venn")));
    assert!(dots.iter().flatten().count() > 0, "a dot shows");
    for dot in dots.iter().flatten() {
        assert!(!dot.intersects(&name), "{dot:?} over {name:?}");
    }
    shell.press("ctrl-0");
    // A group in a group goes over the outer one, whose picture would hide it.
    shell.click("Card Fallow Reach");
    let mara = shell.expect_unclipped("Edit Mara Venn").center();
    shell.click_at_with(mara, shift);
    shell.click("Group");
    shell.press("escape");
    let labels = nodes(&mut shell)[..2].to_vec();
    let labels = labels.iter().map(|node| node["label"].as_str().unwrap());
    assert_eq!(labels.collect::<Vec<_>>(), ["The ferry", ""]);
    shell.press("ctrl-z");
    let name = shell.text_bounds(|text| text == "The ferry").unwrap();
    shell.click_at_count(name.center(), 2);
    shell.type_text("Old ferry");
    shell.press("enter");
    let renamed = nodes(&mut shell);
    assert_eq!(
        renamed[0]["label"], "Old ferry",
        "a double click edits the name"
    );
    assert_eq!(renamed.len(), 10, "and makes no card");
    shell.expect_contains("Renamed group “Old ferry”.");
    shell.expect_unclipped("Undo rename group “Old ferry”");
    // With the keyboard only: the group keeps the keyboard through its form and its menu.
    shell.expect_focus("Canvas item Old ferry");
    shell.press("enter");
    shell.type_text("Ferry");
    shell.press("escape");
    shell.expect_focus("Canvas item Old ferry");
    shell.press("shift-f10");
    for item in ["Rename group…", "Group colour…", "Remove group"] {
        shell.expect_unclipped(Query::menu(item));
    }
    shell.press("escape");
    shell.expect_focus("Canvas item Old ferry");
    assert_eq!(nodes(&mut shell), renamed, "Escape keeps the name");
    // The arrow keys and a drag of the name move the frame and what lies wholly in it. One key or
    // one drag has one Undo.
    let named = read(&mut shell, BOARD);
    let place = |node: &serde_json::Value| (node["x"].as_i64(), node["y"].as_i64());
    let expect_moved = |shell: &mut Shell, by: (i64, i64)| {
        for (was, now) in renamed.iter().zip(nodes(shell)) {
            let moved =
                ["mara", "reach"].contains(&was["id"].as_str().unwrap()) || was["type"] == "group";
            let by = if moved { by } else { (0, 0) };
            let (x, y) = place(was);
            let to = (x.map(|x| x + by.0), y.map(|y| y + by.1));
            assert_eq!(place(&now), to, "{}", was["id"]);
        }
    };
    for (key, by) in [("right", (16, 0)), ("shift-down", (16, 80))] {
        shell.press(key);
        expect_moved(&mut shell, by);
        shell.expect_focus("Canvas item Old ferry");
    }
    shell.press("ctrl-z ctrl-z");
    assert_eq!(read(&mut shell, BOARD), named);
    let name = shell.text_bounds(|text| text == "Old ferry").unwrap();
    let at = name.center();
    shell.drag(at, at + point(px(48.), px(32.)));
    expect_moved(&mut shell, (48, 32));
    shell.press("ctrl-z");
    assert_eq!(
        read(&mut shell, BOARD),
        named,
        "one Undo for the group and its cards"
    );
    // The keyboard and each handle change the frame only, with one Undo.
    shell.click_at(at);
    shell.expect_focus("Canvas item Old ferry");
    shell.capture("world-canvas__group-handles__1200x800");
    let name = shell.text_bounds(|text| text == "Old ferry").unwrap();
    let expect_frame = |shell: &mut Shell, by: [i64; 4], why: &str| {
        let now = nodes(shell);
        let was = edges(&renamed[0]);
        let moved = std::array::from_fn(|n| was[n] + by[n]);
        assert_eq!(edges(&now[0]), moved, "{why}");
        assert_eq!(now[1..], renamed[1..], "{why}: the cards stay");
        shell.expect_focus("Canvas item Old ferry");
        shell.press("ctrl-z");
        assert_eq!(read(shell, BOARD), named, "{why}: one Undo");
    };
    for (keys, by) in [
        ("ctrl-shift-right", [0, 0, 16, 0]),
        ("ctrl-shift-up", [0, 0, 0, -16]),
    ] {
        shell.press(keys);
        expect_frame(&mut shell, by, keys);
    }
    for (handle, by) in [
        ("Resize the left of Old ferry", [32, 0, 0, 0]),
        ("Resize the top of Old ferry", [0, 24, 0, 0]),
        ("Resize the width of Old ferry", [0, 0, 32, 0]),
        ("Resize the height of Old ferry", [0, 0, 0, 24]),
        ("Resize the top left of Old ferry", [32, 24, 0, 0]),
        ("Resize the top right of Old ferry", [0, 24, 32, 0]),
        ("Resize the bottom left of Old ferry", [32, 0, 0, 24]),
        ("Resize Old ferry", [0, 0, 32, 24]),
    ] {
        let grip = shell.bounds(handle).unwrap();
        let drawn = name.inset(px(4.));
        assert!(!grip.intersects(&drawn), "{handle} is clear of the name");
        // The middle of a long edge can be out of the view or under a card or a label.
        let view = area.intersect(&grip);
        let from = view.origin + point(px(18.), px(8.));
        shell.drag(from, from + point(px(32.), px(24.)));
        expect_frame(&mut shell, by, handle);
    }
    shell.press("delete");
    assert_eq!(nodes(&mut shell), renamed[1..], "Delete keeps the cards");
    shell.press("ctrl-z");
    let name = shell.text_bounds(|text| text == "Old ferry").unwrap();
    shell.button_at(
        name.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::default(),
    );
    shell.capture("world-canvas__group-menu__1200x800");
    shell.press("right shift-right");
    assert_eq!(read(&mut shell, BOARD), named, "still behind its menu");
    shell.click("Remove group");
    assert_eq!(nodes(&mut shell).len(), 9, "the cards stay");
    shell.press("ctrl-z ctrl-z ctrl-z ctrl-z");
    assert_eq!(read(&mut shell, BOARD), before, "Undo of each step");
    // An empty group from the menu of the board asks for its name too.
    let at = area.bottom_right() - point(px(40.), px(40.));
    shell.button_at(at, gpui::MouseButton::Right, Default::default());
    shell.click("Add group here…");
    shell.type_text("Far bank");
    shell.press("enter");
    let added = nodes(&mut shell);
    let groups = added.iter().filter(|node| node["type"] == "group");
    let labels: Vec<_> = groups.map(|node| &node["label"]).collect();
    shell.capture("world-canvas__empty-group__1200x800");
    assert_eq!(labels, ["Far bank"]);
    assert_eq!(added.len(), 10);
    shell.expect_focus("Canvas item Far bank");
    shell.expect_target("Resize Far bank", "ready to resize");
    // Shift+2 shows the group that has the keyboard, and leaves the keyboard there.
    let ends = ["Resize the top left of Far bank", "Resize Far bank"];
    shell.press("shift-2");
    let [start, end] = ends.map(|name| shell.expect_unclipped(name).center());
    let middle = shell.expect_unclipped("Canvas area").center();
    assert!(((start + end) * 0.5 - middle).magnitude() <= 8.);
    shell.expect_focus("Canvas item Far bank");
    shell.press("ctrl-z ctrl-z");
    assert_eq!(read(&mut shell, BOARD), before);

    // The name of a group is a part of the board.
    let text = |id: &str, x: i32, y: i32| json!({"id":id,"type":"text","text":id,"x":x,"y":y,"width":120,"height":80});
    let grouped = |label: &str| {
        let group =
            json!({"id":"group","type":"group","label":label,"x":0,"y":0,"width":400,"height":200});
        json!({
            "nodes": [group, text("one", 10, 64), text("two", 200, 64), text("over", 10, -160)],
            "edges": [{"id":"line","fromNode":"over","fromSide":"bottom","toNode":"one","toSide":"top"}]
        })
        .to_string()
    };
    let held = grouped("The north ferry");
    write(&mut shell, BOARD, &held);
    shell.focus_window_again();
    shell.click("Fit");
    let name = shell.text_bounds(|text| text == "The north ferry").unwrap();
    let scale = shell.expect_unclipped("Canvas item one").size.width / px(120.);
    let end = name.origin + point(px(300. * scale), px(100. * scale));
    let from = point(name.right() - S, name.center().y);
    shell.mouse(MouseInput::Down, from, shift);
    shell.mouse(MouseInput::Move, from + (end - from) * 0.5, shift);
    shell.mouse(MouseInput::Move, end, shift);
    shell.mouse(MouseInput::Up, end, shift);
    shell.expect_unclipped("Remove 2 cards");
    // Another box adds its cards. A box, a Shift+click or a Ctrl+click on empty space removes none.
    let over = shell.expect_unclipped("Canvas item over");
    let empty = point(over.right() + px(60.) * scale, over.center().y);
    for end in [over.center(), empty + point(px(20.), px(0.))] {
        shell.mouse(MouseInput::Down, empty, shift);
        shell.mouse(MouseInput::Move, end, shift);
        shell.mouse(MouseInput::Up, end, shift);
        shell.expect_unclipped("Remove 3 cards");
    }
    for held in [shift, ctrl] {
        shell.click_at_with(empty, held);
        shell.expect_unclipped("Remove 3 cards");
    }
    // The selected cards, not the group, and clear of their actions.
    shell.right_click("Canvas item over");
    shell.click(Query::menu("Fit these cards"));
    let actions = shell.expect_unclipped("Canvas actions");
    for id in ["one", "two", "over"] {
        let card = shell.expect_unclipped(format!("Canvas item {id}").as_str());
        assert!(!card.intersects(&actions), "{id}");
    }
    shell.click("Fit");
    let line = shell.expect_unclipped("Canvas item one").center().x;
    shell.click_at(point(line, name.center().y));
    shell.expect_target("Remove arrow", "the arrow takes the click on the name");
    let on_line = point(line, name.center().y);
    shell.drag(on_line, on_line + point(px(48.), px(32.)));
    shell.expect_target("Remove arrow", "and the drag");
    assert_eq!(
        read(&mut shell, BOARD),
        held,
        "none of them moves the group"
    );
    // Another program changes the name while its form is open.
    shell.click_at_count(from, 2);
    shell.type_text("The ferry");
    let changed = grouped("The old ferry");
    write(&mut shell, BOARD, &changed);
    shell.press("enter");
    shell.expect_words("The name changed to “The old ferry”.");
    shell.expect_unclipped("Replace name");
    assert_eq!(read(&mut shell, BOARD), changed);
    shell.press("enter");
    assert_eq!(nodes(&mut shell)[0]["label"], "The ferry");
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, BOARD), changed);
    // Two groups, with the name of the lower one on the ground of the upper one.
    let group = |id: &str, label: &str, x: i32, width: i32| json!({"id":id,"type":"group","label":label,"x":x,"y":0,"width":width,"height":120});
    let groups = json!({"nodes": [
        group("low", "South ferry", 120, 400), group("up", "A", 0, 300), text("one", 300, 300)
    ]});
    write(&mut shell, BOARD, &groups.to_string());
    shell.focus_window_again();
    shell.press("escape ctrl-0");
    let ids = |shell: &mut Shell| -> Vec<String> {
        let ids = nodes(shell).into_iter();
        ids.map(|node| node["id"].as_str().unwrap().to_owned())
            .collect()
    };
    let name = shell.text_bounds(|text| text == "South ferry").unwrap();
    let name = name.center();
    for way in ["click", "menu", "Find a card", "ctrl-alt-up"] {
        match way {
            "click" => shell.click_at(name),
            "menu" => shell.button_at(name, gpui::MouseButton::Right, Default::default()),
            "Find a card" => pick_card(&mut shell, "South ferry"),
            keys => {
                shell.click("Canvas item one");
                shell.press(keys);
            }
        }
        if way == "menu" {
            shell.click(Query::menu("Remove group"));
        } else {
            shell.expect_focus("Canvas item South ferry");
            assert_eq!(
                selected(&mut shell),
                None,
                "{way}: a group has the keyboard only"
            );
            shell.press("delete");
        }
        assert_eq!(ids(&mut shell), ["up", "one"], "{way}");
        shell.press("ctrl-z");
        assert_eq!(read(&mut shell, BOARD), groups.to_string(), "{way}");
    }
    // Shift+2 straight after a step of the keyboard shows the group that has it now, with whole
    // handles. They stay at the frame while it moves.
    let far = json!({"nodes": [group("west", "West bank", 0, 3000), group("east", "East bank", 9000, 3000)]});
    write(&mut shell, BOARD, &far.to_string());
    shell.focus_window_again();
    shell.press("shift-1");
    pick_card(&mut shell, "West bank");
    shell.press("shift-1");
    shell.hurry(|shell| shell.press("ctrl-alt-right shift-2"));
    shell.expect_focus("Canvas item East bank");
    let ends = |shell: &mut Shell| {
        ["Resize the top left of East bank", "Resize East bank"]
            .map(|name| shell.expect_unclipped(name).center())
    };
    let [start, end] = ends(&mut shell);
    let name = shell.text_bounds(|text| text == "East bank").unwrap();
    let by = point(px(0.), px(48.));
    shell.hold_and_move(name.center(), name.center() + by);
    for (now, was) in ends(&mut shell).into_iter().zip([start, end]) {
        assert!((now - was - by).magnitude() <= 1.5, "{was:?} to {now:?}");
    }
    shell.press("escape");
    shell.release(name.center() + by);
    write(&mut shell, BOARD, &groups.to_string());
    shell.focus_window_again();
    shell.click("Fit");
    // A new group takes in no card, so a move of it moves nothing else.
    let one = shell.expect_unclipped("Canvas item one").origin - point(px(20.), px(20.));
    shell.button_at(one, gpui::MouseButton::Right, Default::default());
    shell.click("Add group here…");
    shell.type_text("Far bank");
    shell.press("enter right");
    let mut moved = nodes(&mut shell);
    moved.retain(|node| node["label"] != "Far bank");
    assert_eq!(json!(moved), groups["nodes"]);
    shell.press("ctrl-z ctrl-z ctrl-z");
    assert_eq!(read(&mut shell, BOARD), groups.to_string());
    // The top handle of a group lies over the name of another one, which keeps its click.
    let near = json!({"nodes": [
        group("north", "North ferry", 0, 400), group("south", "South ferry", 0, 400),
        text("one", 0, 300), text("two", 200, 300)
    ]});
    let shifted = |down: i32| {
        let mut near = near.clone();
        near["nodes"][1]["y"] = json!(down);
        near.to_string()
    };
    write(&mut shell, BOARD, &shifted(24));
    shell.focus_window_again();
    pick_card(&mut shell, "South ferry");
    let name = shell.text_bounds(|text| text == "North ferry").unwrap();
    let handle = shell.expect_unclipped("Resize the top of South ferry");
    assert!(handle.contains(&name.center()), "{handle:?} over {name:?}");
    shell.click_at(name.center());
    shell.expect_focus("Canvas item North ferry");
    shell.press("delete");
    assert_eq!(ids(&mut shell), ["south", "one", "two"]);
    shell.press("ctrl-z");
    // An arrow goes to the group whose name shows under the pointer.
    write(&mut shell, BOARD, &shifted(-16));
    shell.focus_window_again();
    shell.click("Canvas item one");
    shell.click("Draw arrow");
    let name = shell.text_bounds(|text| text == "North ferry").unwrap();
    shell.click_at(name.center());
    shell.expect_unclipped("Arrow label (optional)");
    shell.press("enter");
    let saved = board(&mut shell);
    assert_eq!(&*saved.edges()[0].to, "north");
    shell.press("ctrl-z escape");
    // The menu of a group has a row for each arrow that leaves it, above its removal.
    let mut leaves = near.clone();
    leaves["nodes"][1] = text("far", 600, 300);
    leaves["edges"] =
        json!([{"id": "sails", "fromNode": "north", "toNode": "far", "label": "Sails to"}]);
    write(&mut shell, BOARD, &leaves.to_string());
    shell.focus_window_again();
    shell.click("Fit");
    let row = "Arrow to far · Sails to…";
    for key in [false, true] {
        let name = shell.text_bounds(|text| text == "North ferry").unwrap();
        if key {
            shell.click_at(name.center());
            shell.expect_focus("Canvas item North ferry");
            shell.press("shift-f10");
        } else {
            shell.button_at(name.center(), gpui::MouseButton::Right, Default::default());
            shell.capture("world-canvas__group-arrow-menu__1200x800");
        }
        let arrow = shell.expect_unclipped(Query::menu(row));
        let remove = shell.expect_unclipped(Query::menu("Remove group"));
        assert!(arrow.bottom() <= remove.top(), "{arrow:?} above {remove:?}");
        match key {
            true => shell.press("end up enter"),
            false => shell.click(Query::menu(row)),
        }
        shell.expect_unclipped(Query::menu("Heads…"));
        shell.press("end enter");
        assert!(board(&mut shell).edges().is_empty() && ids(&mut shell).len() == 4);
        shell.press("ctrl-z");
        assert_eq!(read(&mut shell, BOARD), leaves.to_string());
    }
    shell.press("escape");
    // Remove the frame, both directions of its arrows, and nothing inside it.
    leaves["nodes"][2] = text("one", 10, 32);
    leaves["nodes"][3] = text("two", 200, 32);
    leaves["edges"].as_array_mut().unwrap().push(json!({
        "id":"returns", "fromNode":"far", "toNode":"north"
    }));
    write(&mut shell, BOARD, &leaves.to_string());
    shell.focus_window_again();
    pick_card(&mut shell, "North ferry");
    shell.press("delete");
    shell.expect_contains("Removed “North ferry” and 2 arrows.");
    assert_eq!(ids(&mut shell), ["far", "one", "two"]);
    assert!(board(&mut shell).edges().is_empty());
    shell.click("Undo remove “North ferry” and 2 arrows");
    assert_eq!(read(&mut shell, BOARD), leaves.to_string());
    write(&mut shell, BOARD, &shifted(-16));
    shell.focus_window_again();
    // A second Delete does not reach the cards that made the group.
    shell.click("Canvas item one");
    let two = shell.expect_unclipped("Canvas item two").center();
    shell.click_at_with(two, shift);
    shell.click("Group");
    shell.type_text("Pier");
    shell.press("enter delete delete");
    assert_eq!(ids(&mut shell), ["north", "south", "one", "two"]);
    shell.press("ctrl-z ctrl-z");
    // The handles of the smallest group are full targets, and none is on another.
    let small = json!({"nodes": [
        {"id":"small","type":"group","label":"Isle","x":400,"y":400,"width":120,"height":60}
    ]});
    write(&mut shell, BOARD, &small.to_string());
    shell.focus_window_again();
    shell.press("escape");
    for _ in 0..8 {
        shell.press("ctrl--");
    }
    pick_card(&mut shell, "Isle");
    let handles = [
        "Resize the left of",
        "Resize the top of",
        "Resize the width of",
        "Resize the height of",
        "Resize the top left of",
        "Resize the top right of",
        "Resize the bottom left of",
        "Resize",
    ];
    let handles = handles.map(|name| shell.expect_unclipped(&*format!("{name} Isle")));
    for (n, handle) in handles.iter().enumerate() {
        let size = handle.size;
        assert!(size.width >= px(24.) && size.height >= px(24.), "{size:?}");
        let next = &handles[n + 1..];
        assert!(
            !next
                .iter()
                .any(|other| handle.inset(px(0.1)).intersects(other)),
            "{n}"
        );
    }
    shell.capture("world-canvas__small-group__1200x800");
    let mut shell = world("canvas-clipped-box", 1200., 800.);
    let gap = shell.expect_unclipped("Card Fallow Reach").origin + point(px(286.), S);
    shell.drag(gap, gap - point(px(300.), px(0.)));
    let reach = shell.expect_unclipped("Card Fallow Reach");
    let corner = reach.origin + point(px(282.), px(80.));
    let rail = point(px(25.), reach.top());
    shell.mouse(MouseInput::Down, corner, shift);
    shell.mouse(MouseInput::Move, rail, shift);
    shell.mouse(MouseInput::Up, rail, shift);
    shell.press("delete");
    let left = board(&mut shell);
    assert!(left.card("mara").is_some() && left.card("reach").is_none());
}

#[test]
fn creating_a_note_waits_if_the_board_changes_campaign() {
    let mut shell = world("canvas-folder-changed", 1200., 800.);
    let campaign = shell.campaign();
    let original = read(&mut shell, BOARD);
    shell.type_in("Add note", "Beacon");
    let restore = take_folder(&mut shell, "Canvases");
    shell.click("Create note");
    assert!(
        !campaign.path.join("Notes/Beacon.md").exists(),
        "check the board before making a separate note"
    );
    assert_eq!(read(&mut shell, BOARD), original);
    shell.expect_contains(BOARD);
    restore();
    let restore = take_folder(&mut shell, "Notes");
    shell.click("Create note");
    assert!(!campaign.path.join("Notes/Beacon.md").exists());
    assert_eq!(read(&mut shell, BOARD), original);
    shell.expect_contains("Notes/Beacon.md");
    restore();
    shell.click("Create note");
    assert_eq!(last_card(&mut shell).0, "Notes/Beacon.md");
}

#[test]
fn a_failed_canvas_search_needs_an_explicit_create() {
    let mut shell = world("canvas-failed-read", 1200., 800.);
    shell.type_in("Add note", "Beacon");
    shell.expect_contains("Press Enter to create");
    let original = read(&mut shell, BOARD);
    let campaign = shell.campaign();
    shell.press("tab");
    shell.expect_focus("Clear search");
    shell.press("enter");
    assert!(!campaign.path.join("Notes/Beacon.md").exists());
    assert_eq!(read(&mut shell, BOARD), original, "Clear adds no card");
    shell.expect_focus("Find or create a note");
    shell.type_text("Beacon");
    shell.expect_contains("Press Enter to create");
    // Another campaign's file in the place of this one stops the whole read.
    let manifest = read(&mut shell, "Campaign.md").replace(
        &campaign.id.to_string(),
        &stable_id("Adventure/Campaign.md").to_string(),
    );
    write(&mut shell, "Campaign.md", &manifest);
    let other = "Adventure/Notes/Beacon.md";
    let note = format!(
        "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: world\nsplat_name: Beacon\n---\n",
        stable_id(other)
    );
    write(&mut shell, other, &note);
    shell.update_app(|app| app.lookup.check_files());
    assert!(shell.read_app(|app| {
        app.lookup
            .error
            .as_deref()
            .is_some_and(|why| why.contains("different ID"))
    }));
    shell.press("enter");
    assert_eq!(
        read(&mut shell, BOARD),
        original,
        "a failed read cannot prove that Beacon is new"
    );
    assert!(!campaign.path.join("Notes/Beacon.md").exists());
    shell.expect_contains("Splat could not read the newest files");
    shell.expect_contains("different ID");

    // Following the write of one new note has not read the copied folder.
    shell.replace_in("Find or create a note", "Lighthouse");
    shell.click("Create note");
    assert_eq!(last_card(&mut shell).0, "Notes/Lighthouse.md");
    shell.expect_unclipped("Canvas note text");
    shell.press("escape");
    let with_lighthouse = read(&mut shell, BOARD);
    shell.type_in("Add note", "Beacon");
    shell.press("enter");
    assert_eq!(
        read(&mut shell, BOARD),
        with_lighthouse,
        "one write cannot make an old index current"
    );
    assert!(!campaign.path.join("Notes/Beacon.md").exists());
    shell.expect_contains("Splat could not read the newest files");
    shell.expect_contains("different ID");
    shell.click("Create note");
    assert!(campaign.path.join("Notes/Beacon.md").is_file());
    assert_eq!(last_card(&mut shell).0, "Notes/Beacon.md");
    assert_eq!(read(&mut shell, other), note);

    // Only the card of that new note had permission to use the last good read.
    let saved = read(&mut shell, BOARD);
    let mut open = board(&mut shell);
    let mut card = crate::canvas::TextCard::new(&open, (0, 0), "Keep this draft".into());
    let refused = card.save(&mut open, (276, 100));
    assert_eq!(
        read(&mut shell, BOARD),
        saved,
        "autosave must not use the explicit Create exception"
    );
    assert!(refused.is_err_and(|why| why.contains("Campaign.md")));
    assert_eq!(card.words, "Keep this draft");
    assert!(open.move_card("mara", 16, 24).is_err());
    assert_eq!(read(&mut shell, BOARD), saved);

    // The editor can keep words locally. Creating the note did not permit a second write.
    let beacon = "Notes/Beacon.md";
    let initial = read(&mut shell, beacon);
    shell.insert_text("The lantern is green.");
    shell.update_app(|app| app.world_notes.save_pending());
    let id = crate::world::note_id(beacon);
    let kept = shell.read_app(|app| app.world_notes.words(campaign.id, id));
    assert_eq!(kept.as_deref(), Some("The lantern is green."));
    assert_eq!(read(&mut shell, beacon), initial);
    assert_eq!(read(&mut shell, other), note);
}

#[test]
fn the_pointer_moves_a_card_and_the_view() {
    let mut shell = Shell::sized("world-canvas-first", Seed::Campaign, 1920., 1080.);
    shell.click_through(&["World", "Canvases", "New canvas"]);
    shell.type_text("Low water");
    // Ctrl+N leaves the open form with its name.
    shell.press("ctrl-n enter");
    shell.click("Add note");
    shell.expect_words("Type a name to create your first note.");
    let name = "Lighthouse above the cliffs of the northern shore";
    let card = format!("Card {name}");
    let edit = format!("Edit {name}");
    let insert = format!("Insert link to {name}");
    shell.type_text("Beacon");
    shell.expect_contains("Press Enter to create");
    shell
        .update(|_, window, cx| crate::gui::kit::field::compose_in_focused_field("岬", window, cx));
    shell.press("enter");
    assert!(
        board(&mut shell).cards().is_empty(),
        "the input method owns Enter"
    );
    let search = "Find or create a note";
    shell.expect_unclipped(search);
    for filled in [true, false] {
        shell.update(|_, window, cx| {
            crate::gui::kit::field::compose_in_focused_field("庭", window, cx);
        });
        shell.press("escape");
        shell.expect_focus(search);
        shell.expect_unclipped(search);
        if filled {
            shell.expect_contains("Beacon");
        }
        shell.press("escape");
        shell.expect_words("Type a name to create your first note.");
        shell.press("escape");
        shell.expect_no_target(search, "the next Escape leaves the form");
        shell.click("Add note");
    }
    shell.click_through(&["Cancel", "Add note"]);
    shell.type_text("Beacon");
    shell.expect_contains("Press Enter to create");
    shell.update_then_press(|root, _, _| root.app.lookup.refresh(), "enter");
    shell.settle();
    assert!(
        board(&mut shell).cards().is_empty(),
        "wait for the new index"
    );
    shell.expect_contains("Press Enter to create");
    let other = "Notes/Coast/Beacon.md";
    write(
        &mut shell,
        other,
        &format!(
            "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: world\nsplat_name: Beacon\n---\n",
            stable_id(other)
        ),
    );
    shell.update_then_press(|root, _, _| root.app.lookup.check_files(), "enter");
    shell.settle();
    assert!(
        board(&mut shell).cards().is_empty(),
        "wait for the disk check before creation"
    );
    shell.expect_contains(other);
    shell.update_then_press(|root, _, _| root.app.lookup.check_files(), "enter");
    shell.settle();
    assert!(
        board(&mut shell).cards().is_empty(),
        "wait for the disk check before placing a match"
    );
    assert!(!shell.campaign().path.join("Notes/Beacon.md").exists());
    shell.press("ctrl-a");
    shell.type_text("Cliffs/../Lamp");
    shell.expect_contains("Use a visible file name");
    shell.press("enter");
    assert!(board(&mut shell).cards().is_empty());
    shell.press("ctrl-a");
    shell.type_text(name);
    shell.expect_contains("Press Enter to create");
    shell.press("enter");
    shell.insert_text("The lantern is dark.");
    shell.press("ctrl-s");
    shell.click(&*card);
    let original = read(&mut shell, BOARD);
    let frame = shell
        .expect_unclipped(&format!("Canvas card {name}"))
        .dilate(FOCUS_WIDTH);
    let dot = shell
        .expect_unclipped(&format!("Drag from right of {name}"))
        .center();
    let landing = frame.origin + point(px(430.), px(100.));
    shell.drag(dot, landing);
    shell.type_text("Docks");
    shell.click("Create note");
    let (file, at, _) = last_card(&mut shell);
    assert_eq!(at, (430, 100));
    let connected = board(&mut shell);
    let edge = connected.edges().last().unwrap();
    assert_eq!(edge.from, connected.cards()[0].id);
    assert_eq!(edge.to, connected.cards()[1].id);
    shell.insert_text("At the harbour.");
    shell.press("ctrl-s");
    // The first words ended the result of the new note. Its card has the older Undo.
    shell.click("Recent actions");
    shell.expect_contains(&file);
    shell.click("Undo add card and arrow");
    assert_eq!(read(&mut shell, BOARD), original);
    assert!(read(&mut shell, &file).contains("At the harbour."));
    shell.click(&*card);
    shell.drag(dot, landing);
    shell.type_text("Docks");
    shell.press("enter");
    assert_eq!(board(&mut shell).edges().len(), 1);
    shell.click("Undo add card and arrow");
    assert_eq!(read(&mut shell, BOARD), original);
    shell.click(&*card);
    // Drag past the width of the Session pane. Escape puts the card back.
    let title = shell.expect_unclipped(&*card).center();
    let across = shell.expect_unclipped("Canvas area").size.width * 0.75;
    let body = shell.expect_unclipped(&*edit);
    let grip = format!("Resize {name}");
    let corner = shell.expect_unclipped(&grip);
    let delta = point(across, px(83.));
    let to = title + delta;
    shell.hold_and_move(title, to);
    assert_eq!(shell.expect_unclipped(&*edit), body + delta);
    assert_eq!(shell.expect_unclipped(&grip), corner + delta);
    shell.capture("world-canvas__drag__1920x1080");
    shell.press("escape");
    shell.release(to);
    assert_eq!(shell.expect_unclipped(&*edit), body);
    assert_eq!(shell.expect_unclipped(&grip), corner);
    assert_eq!(read(&mut shell, BOARD), original);
    shell.hold_and_move(title, to);
    shell.mouse(MouseInput::Move, to, Default::default());
    shell.wait(SECOND);
    shell.release(to);
    assert_eq!(shell.expect_unclipped(&*edit), body + delta);
    let titles = |shell: &mut Shell| shell.visible_words().filter(|s| s == name).count();
    hover(&mut shell, to);
    assert_eq!(titles(&mut shell), 1, "quiet until the pointer leaves");
    shell.pointer_batch(vec![pointer::hover(body.center() + delta)]);
    hover(&mut shell, to);
    assert_eq!(titles(&mut shell), 2, "a new hover shows the full title");
    shell.capture("world-canvas-29__cut__1920x1080");
    // The session shows the same canvas, card and Undo.
    new_session_on_page(&mut shell, "The last ferry");
    shell.choose_menu("Left panel view", "Canvas");
    shell.expect_unclipped(&*insert);
    shell.expect_target("Undo move card", "the last act of this canvas");
    shell.click("World");
    shell.expect_no_target(&insert, "World has no draft");
    shell.click("Undo move card");
    assert_eq!(read(&mut shell, BOARD), original);
    assert!(read(&mut shell, &format!("Notes/{name}.md")).contains("The lantern is dark."));

    shell.click("Fit");
    let gap = shell.expect_unclipped("Canvas area").center();
    let delta = point(px(183.), px(100.));
    let before = shell.expect_unclipped(&*card);
    shell.drag(gap, gap + delta);
    assert_eq!(
        shell.expect_unclipped(&*card),
        before + delta,
        "room above and left on a small board"
    );
    board(&mut shell)
        .add("East.md", None, 360, 0, 276, 280)
        .unwrap();
    shell.focus_window_again();
    shell.click("Card East.md");
    shell.press("ctrl-alt-left");
    let at = shell.expect_unclipped(&*card).center();
    hover(&mut shell, at);
    assert_eq!(titles(&mut shell), 2, "first hover after a keyboard jump");
    let body = shell.expect_unclipped(&*edit).center();
    let end = body + point(px(24.), px(16.));
    shell.drag(body, end);
    assert_ne!(shell.expect_unclipped(&*edit).center(), body);
    shell.press("ctrl-alt-right");
    assert_eq!(
        selected(&mut shell).as_deref(),
        Some(board(&mut shell).cards()[1].id.as_str())
    );
    shell.press("ctrl-alt-left");
    let at = shell.expect_unclipped(&*card).center();
    hover(&mut shell, at);
    assert_eq!(titles(&mut shell), 2, "first hover after a body drop");

    let mut shell = world("world-canvas-pan", 1200., 800.);
    let quay = shell.expect_unclipped("Card Old quay");
    // A sideways swipe over a card moves the board, as one over empty space does.
    let over = shell.expect_unclipped("Edit Mara Venn").center();
    let speed = shell.read_app(|app| app.touchpad_speed.factor());
    for by in [px(-60.), px(60.)] {
        let was = shell.expect_unclipped("Card Old quay").left();
        let delta = gpui::ScrollDelta::Pixels(point(by / speed, px(0.)));
        shell.scroll(over, delta, Default::default());
        assert_eq!(shell.expect_unclipped("Card Old quay").left(), was + by);
    }
    let area = shell.expect_unclipped("Canvas area");
    let from = shell.expect_unclipped("Card Mara Venn").center();
    shell.drag(from, point(from.x, area.bottom() - px(100.)));
    assert_eq!(shell.expect_unclipped("Card Old quay"), quay);
    shell.press("enter");
    let start = shell.expect_unclipped("Card Mara Venn").center();
    let before = board(&mut shell);
    shell.drag(start, start + point(px(50.), px(0.)));
    let after = board(&mut shell);
    let position = |board: &Board| {
        let card = board.card("mara").unwrap();
        (card.x, card.y)
    };
    let (x, y) = position(&before);
    assert_eq!(position(&after), (x + 50, y), "dragging the raised editor");
    shell.click("Undo move card");
    shell.drag(point(from.x, area.bottom() - px(100.)), from);
    let original = read(&mut shell, BOARD);
    shell.click("Card Mara Venn");
    let quay = shell.expect_unclipped("Card Old quay").origin;
    let gap = shell.expect_unclipped("Card Mara Venn").origin + point(px(286.), px(9.));
    let delta = point(px(127.), px(81.));
    shell.drag(gap, gap - delta);
    shell.click_through(&["Add note", "Cancel"]);
    let now = shell.expect_unclipped("Card Old quay").origin;
    assert_eq!(now, quay - delta, "the pan stays");
    let reveal = shell.expect_unclipped("Show selected card · Mara Venn");
    assert!(shell.drawn_in(reveal).contains(crate::gui::icons::ARMED));
    assert_eq!(read(&mut shell, BOARD), original, "a pan writes nothing");
    shell.click("Card Old quay");
    shell.press("shift-right");
    assert_eq!(
        shell.expect_unclipped("Card Old quay").left(),
        now.x + px(80.)
    );
    let title = shell.expect_unclipped("Card Old quay").center();
    let edge = point(area.right() - px(24.), title.y);
    let marker = shell.expect_unclipped("Card The missing cargo");
    shell.hold_and_move(title, edge);
    shell.display_frame(Duration::from_millis(50));
    let halfway = shell.expect_unclipped("Card The missing cargo").left();
    shell.display_frame(Duration::from_millis(50));
    let scrolled = marker.left() - shell.expect_unclipped("Card The missing cargo").left();
    assert!(
        marker.left() > halfway && marker.left() - scrolled < halfway,
        "holding a card near the edge pans the view"
    );
    shell.release(edge);
    let moved = board(&mut shell).card("quay").unwrap().x - 392;
    assert!((px(moved as f32) - (edge.x - title.x + scrolled)).abs() <= px(1.));
    // A wide table in a card takes the swipe over it, and the board stays.
    let words = read(&mut shell, BOARD);
    let mut wide: serde_json::Value = serde_json::from_str(&words).unwrap();
    let row = |cell: &str| format!("| Post | Guard |{}\n", format!(" {cell} |").repeat(8));
    let table = row("Lanterns") + &row("---").replace("Post", "---").replace("Guard", "---");
    let node =
        json!({"id":"watch","type":"text","text":table,"x":0,"y":-260,"width":300,"height":200});
    wide["nodes"].as_array_mut().unwrap().push(node);
    write(&mut shell, BOARD, &wide.to_string());
    shell.focus_window_again();
    shell.click("Fit");
    let was = shell.expect_unclipped("Card Old quay");
    shell.expect_target(
        crate::gui::kit::markdown::table::MORE_COLUMNS,
        "the table is wider than its card",
    );
    let guard = shell.expect_text("Guard".into());
    let left = gpui::ScrollDelta::Pixels(point(px(-60.) / speed, px(0.)));
    shell.scroll(guard.center(), left, Default::default());
    let now = shell.text_bounds(|text| text == "Guard");
    assert!(now.is_none_or(|now| now.left() < guard.left()), "{now:?}");
    assert_eq!(shell.expect_unclipped("Card Old quay"), was);

    // Near a line of another card, a card or its edge snaps to it. Ctrl turns that off, and Shift
    // keeps the drag on one axis.
    let mut shell = world("canvas-snap", 1200., 800.);
    let original = read(&mut shell, BOARD);
    let (none, ctrl) = (gpui::Modifiers::default(), gpui::Modifiers::control());
    let quay = |shell: &mut Shell| {
        let card = board(shell).card("quay").unwrap().clone();
        (card.x, card.y, card.width)
    };
    // Only the frames that the app asks for.
    let hold = |shell: &mut Shell, modifiers: gpui::Modifiers| {
        let key = gpui::ModifiersChangedEvent {
            modifiers,
            ..Default::default()
        };
        let key = gpui::PlatformInput::ModifiersChanged(key);
        shell.hurry(|shell| {
            shell.pointer_batch(vec![key]);
            assert_eq!(shell.has_target("Alignment line"), modifiers == none);
        });
    };
    for (by, held, to) in [
        ((4., 60.), none, (312, 372, 276)),
        ((4., 60.), ctrl, (316, 372, 276)),
        ((50., 20.), gpui::Modifiers::shift(), (362, 312, 276)),
    ] {
        let from = shell.expect_unclipped("Card Old quay").center();
        let end = from + point(px(by.0), px(by.1));
        shell.mouse(MouseInput::Down, from, none);
        shell.mouse(MouseInput::Move, from + (end - from) * 0.5, held);
        shell.mouse(MouseInput::Move, end, held);
        let shown = shell.has_target("Alignment line");
        assert_eq!(shown, held == none, "a line shows where the cards meet");
        if held == none {
            shell.capture("world-canvas__snap__1200x800");
            // The picture follows the key also while the pointer is still.
            let snapped = shell.expect_unclipped("Card Old quay").left();
            for modifiers in [ctrl, none] {
                hold(&mut shell, modifiers);
                let by = if modifiers == ctrl { px(4.) } else { px(0.) };
                assert_eq!(shell.expect_unclipped("Card Old quay").left(), snapped + by);
            }
        }
        shell.mouse(MouseInput::Up, end, held);
        assert_eq!(quay(&mut shell), to, "{held:?}");
        shell.press("ctrl-z");
        assert_eq!(read(&mut shell, BOARD), original);
    }
    // A sync during the drag ends it, and then no line shows.
    let from = shell.expect_unclipped("Card Old quay").center();
    let end = from + point(px(4.), px(60.));
    shell.hold_and_move(from, end);
    shell.expect_target("Alignment line", "before the sync");
    let mut fewer: serde_json::Value = serde_json::from_str(&original).unwrap();
    let nodes = fewer["nodes"].as_array_mut().unwrap();
    nodes.retain(|node| node["id"] != "vote");
    write(&mut shell, BOARD, &fewer.to_string());
    shell.update_unsettled(|root, _, cx| {
        root.pages.canvas.refresh(true);
        cx.notify();
    });
    shell.settle();
    shell.mouse(MouseInput::Move, end + point(px(1.), px(0.)), none);
    shell.expect_no_target("Alignment line", "the drag cannot land");
    shell.release(end);
    assert_eq!(read(&mut shell, BOARD), fewer.to_string());
    write(&mut shell, BOARD, &original);
    shell.focus_window_again();
    // Below 100% an open note is larger than its card, so the edges of the card do not show.
    shell.press("escape ctrl--");
    shell.click("Card Old quay");
    shell.press("enter");
    let from = shell.expect_unclipped("Card Old quay").center();
    let end = from + point(px(4.), px(60.));
    shell.hold_and_move(from, end);
    shell.expect_no_target("Alignment line", "inside the open note");
    shell.release(end);
    assert_eq!(quay(&mut shell), (317, 387, 276));
    shell.press("escape ctrl-z ctrl-0");
    assert_eq!(read(&mut shell, BOARD), original);
    // At 100% the open note leaves the edges of its card where the card goes past the edge of the board.
    shell.click("Card Old quay");
    shell.press("enter");
    let title = shell.expect_unclipped("Card Old quay");
    let area = shell.expect_unclipped("Canvas area");
    let from = title.center();
    let end = from + point(area.right() - title.right() + px(40.), px(-308.));
    shell.hold_and_move(from, end);
    shell.expect_no_target("Alignment line", "past the edge of the board");
    shell.release(end);
    assert_eq!(quay(&mut shell).1, 4);
    shell.press("escape ctrl-z ctrl-0");
    assert_eq!(read(&mut shell, BOARD), original);
    shell.click("Card Old quay");
    let side = shell.expect_bounds("Resize the width of Old quay", "the edge");
    let side = side.origin + point(px(18.), px(60.));
    shell.hold_and_move(side, side + point(px(32.), px(0.)));
    shell.expect_target("Alignment line", "the edge meets another card");
    shell.release(side + point(px(32.), px(0.)));
    assert_eq!(quay(&mut shell), (312, 312, 312));
    shell.press("ctrl-z");
    // A click of a handle near a line changes nothing. The picture of a resize follows Ctrl with
    // the keyboard in the toolbar too.
    let text = |id: &str, x: i32, y: i32, width: i32, height: i32| json!({"id":id,"type":"text","text":id,"x":x,"y":y,"width":width,"height":height});
    let near = json!({"nodes": [
        text("upper", 0, 0, 204, 120), text("lower", 0, 400, 200, 120), text("low", 500, 0, 200, 60)
    ]});
    write(&mut shell, BOARD, &near.to_string());
    shell.focus_window_again();
    shell.press("escape");
    shell.click("Canvas item lower");
    shell.click_starting("Actual size");
    let side = shell.expect_bounds("Resize the width of lower", "the edge");
    let side = side.origin + point(px(18.), px(20.));
    shell.click_at(side);
    assert_eq!(read(&mut shell, BOARD), near.to_string());
    let width = |shell: &mut Shell| board(shell).card("lower").unwrap().width;
    shell.hold_and_move(side, side + point(px(8.), px(0.)));
    let snapped = shell.expect_unclipped("Selection preview").right();
    hold(&mut shell, ctrl);
    assert_eq!(
        shell.expect_unclipped("Selection preview").right(),
        snapped + px(4.)
    );
    shell.mouse(MouseInput::Up, side + point(px(8.), px(0.)), ctrl);
    assert_eq!(width(&mut shell), 208);
    shell.press("ctrl-z");
    // At a low zoom a small card is drawn larger. Its bottom edge is not where the DM sees it.
    shell.press("escape shift-1");
    while shell.expect_unclipped("Canvas item upper").size.width > px(55.) {
        shell.press("ctrl--");
    }
    let low = shell.expect_unclipped("Canvas item low");
    let from = shell.expect_unclipped("Canvas item upper");
    let to = |top: gpui::Pixels| from.center() + point(px(20.), top - from.top());
    shell.hold_and_move(from.center(), to(low.top() + px(4.)));
    shell.expect_target("Alignment line", "the top edges");
    shell.mouse(MouseInput::Move, to(low.top() + px(15.)), none);
    shell.expect_no_target("Alignment line", "inside the small card");
    shell.press("escape");
    shell.release(to(low.top()));
    // At 25% the bottom edge goes up to 116. A snap to 124 shows, and one to 96 would not.
    for (top, height) in [(96, 116), (124, 124)] {
        let cards =
            json!({"nodes": [text("tall", 0, 0, 204, 160), text("beside", 300, top, 200, 160)]});
        write(&mut shell, BOARD, &cards.to_string());
        shell.focus_window_again();
        shell.press("escape shift-1 ctrl-0");
        shell.press(&"ctrl-- ".repeat(7));
        shell.click("Canvas item tall");
        let edge = shell.expect_bounds("Resize the height of tall", "the edge");
        let edge = edge.origin + point(px(6.), edge.size.height / 2.);
        shell.hold_and_move(edge, edge - point(px(0.), px(11.)));
        assert_eq!(shell.has_target("Alignment line"), top == height);
        shell.release(edge - point(px(0.), px(11.)));
        assert_eq!(board(&mut shell).card("tall").unwrap().height, height);
    }
    // A card snaps to a gap of its row, to the gap of a new card and to the middle. Several cards
    // snap by the frame around them, here with the left edge of the one that the DM does not hold.
    let two = |x, y| text("two", x, y, 200, 120);
    let (alone, more) = (vec![], vec!["more"]);
    for (first, second, others, (start, height), by, end, (gaps, edges)) in [
        (
            200,
            two(260, 0),
            &alone,
            ((600, 200), 120),
            (-77, -150),
            (520, 50),
            (2, 0),
        ),
        (
            200,
            two(260, 0),
            &alone,
            ((600, 200), 120),
            (-101, -150),
            (496, 50),
            (1, 0),
        ),
        (
            200,
            two(260, 0),
            &alone,
            ((600, 200), 120),
            (-17, -150),
            (580, 50),
            (1, 0),
        ),
        (
            200,
            two(700, 0),
            &alone,
            ((600, 200), 120),
            (-247, -150),
            (350, 50),
            (2, 0),
        ),
        (
            200,
            two(260, 0),
            &more,
            ((210, 330), 120),
            (4, 150),
            (210, 480),
            (0, 1),
        ),
        // Down, the card leaves the row of the first card, so its gap is the one of the second.
        (
            206,
            two(0, 180),
            &alone,
            ((600, 200), 120),
            (-360, -83),
            (236, 120),
            (1, 1),
        ),
        // Of two gaps at one side, the nearest one counts.
        (
            200,
            two(5, 180),
            &alone,
            ((600, 200), 230),
            (-364, -170),
            (236, 30),
            (1, 0),
        ),
        // Two cards of different rows have no gap, and a card in a gap takes it away.
        (
            200,
            two(260, 160),
            &alone,
            ((600, 200), 230),
            (-77, -170),
            (523, 30),
            (0, 0),
        ),
        (
            200,
            two(210, 0),
            &alone,
            ((600, 200), 120),
            (-361, -170),
            (239, 30),
            (0, 0),
        ),
    ] {
        let nodes = [
            text("one", 0, 0, first, 120),
            second.clone(),
            text("more", 0, 420, 200, 120),
            text("held", start.0, start.1, 200, height),
        ];
        write(&mut shell, BOARD, &json!({ "nodes": nodes }).to_string());
        shell.focus_window_again();
        shell.press("escape ctrl-0 shift-1 ctrl-0");
        for other in others {
            shell.click(&*format!("Canvas item {other}"));
        }
        let from = shell.expect_unclipped("Canvas item held").center();
        if !others.is_empty() {
            shell.click_at_with(from, gpui::Modifiers::shift());
        }
        let to = from + point(px(by.0 as f32), px(by.1 as f32));
        shell.hold_and_move(from, to);
        // A gap has a line and a mark at each end. The edges have one line.
        let mut lines = Vec::new();
        probe::for_each_target(|name, target| {
            if name == "Alignment line" {
                lines.push(target);
            }
        });
        assert_eq!(lines.len(), gaps * 3 + edges, "{second} {by:?}");
        if gaps == 2 {
            shell.capture(&format!("world-canvas__gap-{}__1200x800", second["x"]));
        }
        // The line of a gap goes from one card to the next, and through none.
        let cards = ["one", "two", "held"].map(|id| {
            shell
                .expect_bounds(&*format!("Canvas item {id}"), "a card")
                .dilate(FOCUS_WIDTH)
        });
        let mut across = lines.clone();
        across.retain(|line| gaps > 0 && line.size.width > px(20.) && line.size.width < px(200.));
        assert_eq!(across.len(), gaps, "{lines:?}");
        for line in across {
            let ends = |card: &&gpui::Bounds<gpui::Pixels>| {
                let level = (card.top()..card.bottom()).contains(&line.top());
                level
                    && (card.right() - line.left())
                        .abs()
                        .min((card.left() - line.right()).abs())
                        < px(2.)
            };
            assert_eq!(cards.iter().filter(ends).count(), 2, "{line:?} {cards:?}");
            let inner = line.inset(px(2.));
            let inner = gpui::Bounds::new(inner.origin, gpui::size(inner.size.width, px(1.)));
            assert!(
                !cards.iter().any(|card| card.intersects(&inner)),
                "{line:?} {cards:?}"
            );
        }
        shell.release(to);
        let held = board(&mut shell).card("held").unwrap().clone();
        assert_eq!((held.x, held.y), end, "{second} {by:?}");
    }
    // At 25% the lower card of a selection is drawn longer than it is, so its bottom edge has no gap.
    // Its top edge has one.
    for (under, tops, lines) in [(656, [404, 564], 0), (204, [400, 560], 3)] {
        let nodes = [
            text("under", 340, under, 200, 160),
            text("one", 700, 600, 200, 60),
            text("held", 700, 760, 200, 60),
        ];
        write(&mut shell, BOARD, &json!({ "nodes": nodes }).to_string());
        shell.focus_window_again();
        shell.press("escape shift-1 ctrl-0");
        shell.press(&"ctrl-- ".repeat(7));
        shell.click("Canvas item one");
        let from = shell.expect_unclipped("Canvas item held").center();
        shell.click_at_with(from, gpui::Modifiers::shift());
        let to = from + point(px(-100.), px(-49.));
        shell.hold_and_move(from, to);
        let names = probe::names();
        let shown = names.iter().filter(|name| *name == "Alignment line");
        assert_eq!(shown.count(), lines, "under: {under}");
        shell.release(to);
        let now = ["one", "held"].map(|id| board(&mut shell).card(id).unwrap().y);
        assert_eq!(now, tops, "under: {under}");
    }
    // A sync can take away the other cards during a drag. The drag then changes nothing.
    write(&mut shell, BOARD, &near.to_string());
    shell.focus_window_again();
    shell.press("ctrl-0 shift-1");
    let from = shell.expect_unclipped("Canvas item upper").center();
    let end = from + point(px(80.), px(80.));
    shell.hold_and_move(from, end);
    let left = json!({"nodes": [near["nodes"][0]]}).to_string();
    write(&mut shell, BOARD, &left);
    shell.update_unsettled(|root, _, cx| {
        root.pages.canvas.refresh(true);
        cx.notify();
    });
    shell.settle();
    shell.release(end);
    assert_eq!(read(&mut shell, BOARD), left);
    // The menu of several cards lines them up. To space them takes three.
    let mut sizes: serde_json::Value = serde_json::from_str(&original).unwrap();
    for (id, width) in [("quay", 200), ("vote", 240)] {
        let nodes = sizes["nodes"].as_array_mut().unwrap();
        let card = nodes.iter_mut().find(|node| node["id"] == id).unwrap();
        card["width"] = json!(width);
    }
    let original = sizes.to_string();
    write(&mut shell, BOARD, &original);
    shell.focus_window_again();
    shell.press("escape ctrl-0 shift-1 ctrl-0");
    let align = |shell: &mut Shell, others: &[&str], act: &str| {
        shell.click("Card Old quay");
        for other in others {
            let at = shell.expect_unclipped(*other).center();
            shell.click_at_with(at, gpui::Modifiers::shift());
        }
        let at = shell.expect_unclipped("Card Old quay").center();
        shell.button_at(at, gpui::MouseButton::Right, none);
        shell.click("Align…");
        if others.len() == 1 {
            shell.capture("world-canvas__align__1200x800");
            shell.expect_contains("Select three or more cards.");
        }
        shell.click(act);
    };
    align(&mut shell, &["Card Mara Venn"], "Right edges");
    assert_eq!(quay(&mut shell), (312, 312, 200));
    assert_eq!(board(&mut shell).card("mara").unwrap().x, 236);
    shell.press("ctrl-z");
    shell.press("escape");
    shell.click("Card Old quay");
    shell.press("shift-right");
    let others = ["Card Mara Venn", "Card The council vote"];
    align(&mut shell, &others, "Space evenly across");
    // The same space of 74 is on both sides of it.
    assert_eq!(quay(&mut shell), (350, 312, 200));
    shell.press("ctrl-z ctrl-z");
    assert_eq!(read(&mut shell, BOARD), original);
    // The editor of a text card makes room for Done, so near the bottom it is above its card.
    let mut shell = world("canvas-snap-text", 1200., 800.);
    let text = |id: &str, (x, y): (i32, i32)| json!({"id": id, "type": "text", "text": id, "x": x, "y": y, "width": 200, "height": 100});
    let mut place = |low: i32| {
        let nodes = [
            text("top", (700, 0)),
            text("low", (0, low)),
            text("held", (450, 160)),
        ];
        write(&mut shell, BOARD, &json!({"nodes": nodes}).to_string());
        shell.focus_window_again();
        let area = shell.expect_bounds("Canvas area", "the board");
        (area.bottom() - shell.expect_bounds("Canvas item low", "the card").bottom()).as_f32()
    };
    let low = 300 + place(300) as i32 - 20;
    assert_eq!(place(low).round(), 20.);
    let card = shell.expect_bounds("Canvas item low", "the card");
    shell.click_at(card.center());
    shell.click_at(card.center());
    let field = shell.expect_bounds("Text card editor", "the editor");
    assert!(
        field.bottom() < card.bottom() - px(20.),
        "{field:?} {card:?}"
    );
    let from = shell.expect_unclipped("Canvas item held").center();
    let end = from + point(px(0.), px((low - 160 + 3) as f32));
    shell.hold_and_move(from, end);
    shell.expect_target("Text card editor", "the drag leaves the editor open");
    shell.expect_no_target("Alignment line", "the edges of the card do not show");
    shell.release(end);
    assert_eq!(board(&mut shell).card("held").unwrap().y, low + 3);
}

#[test]
fn the_board_stays_still_at_each_limit() {
    let mut failures = Vec::new();
    let limits = [
        ("origin", 0., 0.),
        ("bottom", 0., -5000.),
        ("right", -5000., 0.),
    ];
    for (place, x, y, fit) in limits
        .into_iter()
        .flat_map(|(place, x, y)| [false, true].map(|fit| (place, x, y, fit)))
    {
        let mut shell = world(&format!("canvas-still-{place}-{fit}"), 1200., 800.);
        image::RgbImage::new(80, 80)
            .save(shell.campaign().path.join("River.png"))
            .unwrap();
        let mut doc = json!({"nodes":[
            {"id":"start","type":"text","text":"Start","x":0,"y":0,"width":60,"height":40},
            {"id":"mara","type":"file","file":MARA,"x":200,"y":210,"width":320,"height":350},
            {"id":"quay","type":"file","file":"Notes/Old quay.md","x":560,"y":210,"width":276,"height":280},
            {"id":"map","type":"file","file":"River.png","x":860,"y":210,"width":96,"height":96},
            {"id":"end","type":"text","text":"End","x":1200,"y":0,"width":60,"height":40}
        ],"edges":[]});
        write(&mut shell, BOARD, &doc.to_string());
        shell.reload_index(None);
        shell.focus_window_again();
        if fit {
            shell.click("Fit");
        }
        let scale = shell.read(|root| root.pages.canvas.tab().unwrap().view.scale());
        assert_eq!(scale < 1., fit);
        // Grow the board beyond the window while keeping the scale set by Fit.
        let area = shell.expect_unclipped("Canvas area");
        let end = &mut doc["nodes"][4];
        end["x"] = json!((f32::from(area.size.width) / scale) as i32);
        end["y"] = json!((f32::from(area.size.height) / scale) as i32);
        write(&mut shell, BOARD, &doc.to_string());
        shell.focus_window_again();
        let marker = |shell: &mut Shell| shell.expect_unclipped("Card Old quay");
        let positions = |shell: &mut Shell| {
            board(shell)
                .cards()
                .iter()
                .map(|c| (c.id.clone(), (c.x, c.y)))
                .collect::<std::collections::BTreeMap<_, _>>()
        };
        let original = positions(&mut shell);
        let first = marker(&mut shell);
        for act in [
            "drop", "edit", "escape", "undo", "left", "edit", "escape", "undo", "top", "undo",
            "arrow", "dismiss", "picture",
        ] {
            pan(&mut shell, x, y);
            let before = marker(&mut shell);
            if act == "drop" {
                assert_eq!(before.left() < first.left(), place == "right");
                assert_eq!(before.top() < first.top(), place == "bottom");
            }
            let mut expected = positions(&mut shell);
            match act {
                "drop" | "left" | "top" => {
                    let from = shell.expect_unclipped("Card Mara Venn").center();
                    let to = match act {
                        "left" => point(area.left() + px(35.), from.y),
                        "top" => point(from.x, area.top() + px(8.)),
                        _ => point(from.x, area.bottom() - px(260.)),
                    };
                    drag_exactly(&mut shell, from, to);
                    shell.mouse(MouseInput::Up, to, gpui::Modifiers::control());
                    let delta = (to - from).map(|side| (f32::from(side) / scale).round() as i32);
                    expected.insert("mara".into(), (200 + delta.x, 210 + delta.y));
                    let grip = shell.expect_bounds("Card Mara Venn", "the grip stays on screen");
                    let bar = shell
                        .expect_unclipped("Canvas actions")
                        .dilate(HAIRLINE_WIDTH);
                    assert!(
                        !bar.intersects(&grip),
                        "{place} {fit} {act}: {grip:?} {bar:?}"
                    );
                    assert!(
                        (grip.center() - to).magnitude() <= 1.,
                        "{place} {fit} {act}: {grip:?} {to:?}"
                    );
                }
                "edit" => {
                    shell.press("enter");
                    shell.expect_unclipped("Canvas note text");
                }
                "escape" => {
                    shell.press("escape");
                    shell.expect_no_target("Canvas note text", "the editor closes");
                }
                "undo" => {
                    shell.click("Undo move card");
                    expected.clone_from(&original);
                }
                "arrow" => {
                    shell.click_through(&["Card Mara Venn", "Draw arrow", "Card Old quay"]);
                    shell.press("enter");
                    assert_eq!(board(&mut shell).edges().len(), 1);
                }
                "dismiss" => shell.click("Dismiss this message"),
                "picture" => {
                    shell.click("Canvas item River.png");
                    shell.click("River.png");
                    shell.expect_unclipped("Full-size image");
                    shell.press("ctrl-- escape");
                }
                _ => unreachable!(),
            }
            let after = marker(&mut shell);
            assert_eq!(positions(&mut shell), expected, "{place}, Fit={fit}, {act}");
            if before != after {
                failures.push(format!("{place}, Fit={fit}, {act}: {before:?} → {after:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn zoom_keeps_the_pointer_and_the_file_coordinates() {
    let mut faults = Vec::new();
    let scale =
        |shell: &mut Shell| shell.read(|root| root.pages.canvas.tab().unwrap().view.scale());
    for undo in [true, false] {
        for act in [
            "Canvases", "move", "card", "only", "two", "create", "rename", "Place", "note",
        ] {
            if matches!(act, "Canvases" | "move") && !undo {
                continue;
            }
            let mut shell = world("canvas-zoom-focus", 1200., 800.);
            match act {
                "move" => {
                    shell.click("Card Old quay");
                    shell.press("right");
                }
                "card" => {
                    let area = shell.expect_unclipped("Canvas area");
                    let title = shell.expect_bounds("Card Ferry timetable", "at the bottom");
                    let end = area.bottom() - SCROLL_BAR_WIDTH - S;
                    let gap = shell.expect_unclipped("Card Old quay").origin + point(px(286.), S);
                    shell.drag(gap, gap + point(px(0.), end - title.bottom()));
                    let title = shell.expect_unclipped("Card Ferry timetable");
                    shell.click_at(title.center());
                    shell.press("delete");
                    let after = shell.expect_unclipped("Canvas area");
                    assert_eq!(area, after, "the result leaves the canvas in place");
                    assert!(title.bottom() <= after.bottom() - SCROLL_BAR_WIDTH);
                }
                "only" | "two" => {
                    if act == "two" {
                        Board::create(shell.campaign().place(), "Low tide").unwrap();
                        shell.choose_menu("More actions for Low water", "Reload canvases");
                    }
                    shell.choose_menu("More actions for Low water", "Remove canvas");
                }
                "create" => {
                    shell.type_in("New canvas", "Mid tide");
                    shell.press("enter");
                }
                "rename" => {
                    shell.choose_menu("More actions for Low water", "Rename canvas…");
                    shell.replace_in("Canvas name", "High water");
                    shell.press("enter");
                }
                "Place" => {
                    shell.click("Card Mara Venn");
                    shell.type_in("Change Place", "Fallow Reach");
                    shell.press("enter");
                }
                "note" => {
                    shell.type_in("Add note", "The jetty");
                    shell.choose_menu("Create by type", "Location");
                }
                _ => {}
            }
            if act != "Canvases" {
                let label = if act == "note" {
                    "Undo create The jetty".to_owned()
                } else {
                    Query::from("Undo ").starting().unwrap()
                };
                let button = shell.expect_unclipped(&label);
                let held = probe::focused();
                if undo {
                    shell.click(&label);
                } else {
                    let dismiss = probe::find_all("Dismiss this message")
                        .into_iter()
                        .min_by_key(|at| (at.center().y - button.center().y).abs())
                        .unwrap();
                    shell.click_at(dismiss.center());
                    if act == "only" {
                        shell.expect_no_target("Canvas area", "no board left");
                        continue;
                    }
                    assert_eq!(probe::focused(), held, "{act}: a press takes no keyboard");
                }
                if act == "note" && !undo {
                    shell.insert_text("A barge missed the tide.");
                    shell.press("ctrl-s");
                    let (file, _, text) = last_card(&mut shell);
                    assert!(text.contains("A barge missed the tide."), "{file}: {text}");
                    continue;
                }
                let expected = match act {
                    "card" if undo => "Card Ferry timetable",
                    "two" if !undo => "More actions for Low tide",
                    // The card that the DM changed, as after Ctrl+Z.
                    "Place" => "Card Mara Venn",
                    _ => "Canvas area",
                };
                if !probe::focused().is_some_and(|(at, _)| Some(at) == probe::find(expected)) {
                    faults.push((act, undo, expected));
                }
                if act == "card" && undo {
                    shell.press("space right");
                    assert_eq!(board(&mut shell).card("ferry").unwrap().x, 16);
                } else if expected == "Canvas area" {
                    let before = shell.read(|root| super::board(root).unwrap().revision());
                    shell.press("right");
                    assert_eq!(
                        shell.read(|root| super::board(root).unwrap().revision()),
                        before,
                        "an arrow on the board cannot move a card"
                    );
                }
            }
            let before = scale(&mut shell);
            let width = || probe::find("Canvas card Old quay").map(|at| at.size.width);
            let card = width();
            shell.press("ctrl--");
            if scale(&mut shell) >= before
                || (matches!(act, "Canvases" | "move") && width() >= card)
            {
                faults.push((act, undo, "Ctrl+minus did not zoom out"));
            }
        }
    }
    let mut shell = world("canvas-hidden", 1920., 1080.);
    new_session_on_page(&mut shell, "Night");
    shell.choose_menu("Left panel view", "Canvas");
    let before = scale(&mut shell);
    shell.click_through(&["id:session-actions-button", "Templates"]);
    shell.press("ctrl--");
    if scale(&mut shell) != before {
        faults.push(("Templates", false, "hidden canvas zoomed"));
    }
    assert!(faults.is_empty(), "{faults:?}");

    let mut shell = world("world-canvas-zoom", 1200., 800.);
    write(&mut shell, "Setting.md", "A river town.");
    shell.reload_index(None);
    let original = read(&mut shell, BOARD);
    let quay = |shell: &mut Shell| {
        shell
            .expect_unclipped("Canvas card Old quay")
            .dilate(FOCUS_WIDTH)
    };
    let original_card = quay(&mut shell);
    let at = original_card.center();
    shell.click("Card Old quay");
    let ctrl = gpui::Modifiers::control();
    shell.scroll(at, gpui::ScrollDelta::Pixels(point(px(0.), px(-40.))), ctrl);
    let smaller = quay(&mut shell);
    assert!(
        smaller.size.width < original_card.size.width && (smaller.center() - at).magnitude() <= 1.,
        "Ctrl+wheel zooms about the pointer: {original_card:?} → {smaller:?}"
    );
    shell.in_window(|window, cx| {
        window.dispatch_event(
            gpui::PlatformInput::Pinch(gpui::PinchEvent {
                position: at,
                delta: 0.15,
                ..Default::default()
            }),
            cx,
        );
    });
    let pinched = quay(&mut shell);
    assert!(
        pinched.size.width > smaller.size.width && (pinched.center() - at).magnitude() <= 1.,
        "pinch holds its centre: {pinched:?}"
    );
    shell.press("ctrl-0");
    assert_eq!(quay(&mut shell).size, original_card.size);
    shell.press("ctrl--");
    assert!(quay(&mut shell).size.width < original_card.size.width);
    shell.press("ctrl-=");
    assert_eq!(quay(&mut shell).size, original_card.size);
    let text = shell.read_app(|app| app.text_size);
    assert_eq!(text, Default::default(), "the canvas took these keys");
    shell.press("shift-1");
    let fit = quay(&mut shell);
    shell.press("ctrl-0 !");
    assert_eq!(quay(&mut shell), fit, "Linux sends ! for Shift+1");
    // Shift+2 puts the selected card in the middle at 100%. The scroll bars take some room.
    shell.press("shift-2");
    let area = shell.expect_unclipped("Canvas area");
    let part = quay(&mut shell);
    assert_eq!(part.size, original_card.size);
    assert!(
        (part.center() - area.center()).magnitude() <= 8.,
        "{part:?} in {area:?}"
    );
    // The middle button pans over a card.
    let by = point(px(60.), px(40.));
    middle_drag(&mut shell, part.center(), part.center() + by);
    assert_eq!(quay(&mut shell).origin, part.origin + by);
    assert_eq!(
        read(&mut shell, BOARD),
        original,
        "the card stays in its place"
    );
    shell.press("@");
    assert_eq!(quay(&mut shell), part, "some layouts send @ for Shift+2");
    shell.press("shift-1");
    assert_eq!(quay(&mut shell), fit);
    // At a low zoom the cards keep their least size, and the furthest one stays whole.
    let card = |id: &str, x: i32, y: i32| json!({"id":id,"type":"text","text":id,"x":x,"y":y,"width":200,"height":120});
    let far =
        json!({"nodes": [card("near", 0, 0), card("east", 20000, 0), card("south", 0, 20000)]});
    write(&mut shell, BOARD, &far.to_string());
    shell.focus_window_again();
    shell.press("ctrl-a shift-2");
    for id in ["near", "east", "south"] {
        shell.expect_unclipped(format!("Canvas item {id}").as_str());
    }
    // A card with the shape of the board leaves no side free. Its actions stay above it.
    let (width, height) = (
        area.size.width.as_f32() * 2.,
        area.size.height.as_f32() * 2.,
    );
    let mut large = card("large", 0, 0);
    (large["width"], large["height"]) = (json!(width as i32), json!(height as i32));
    write(&mut shell, BOARD, &json!({"nodes": [large]}).to_string());
    shell.focus_window_again();
    shell.press("ctrl-a shift-1 ctrl-- ctrl-- ctrl-- shift-2");
    let large = shell.expect_unclipped("Canvas item large");
    let actions = shell.expect_unclipped("Canvas actions");
    assert!(actions.bottom() <= large.top() && large.top() > area.top());
    assert!(large.size.height > area.size.height * 0.8);
    write(&mut shell, BOARD, &original);
    shell.focus_window_again();
    shell.click("Card Old quay");
    shell.press("shift-1");
    assert_eq!(quay(&mut shell), fit);
    shell.expect_unclipped("Canvas card Nell");
    shell.expect_unclipped("Canvas card Bridge toll");
    let title = shell.expect_unclipped("Card Old quay");
    let words = shell.expect_text(Query::under("canvas-header-quay", "Old quay"));
    assert!(
        words.left() >= title.left() + FOCUS_WIDTH && words.right() <= title.right() - FOCUS_WIDTH,
        "the focus ring must leave the compact title clear: {words:?} in {title:?}"
    );
    shell.capture("world-canvas__zoom__1200x800");
    shell.click("Add note");
    shell.press("escape");
    shell.type_in("New canvas", "Flood");
    shell.press("enter");
    shell.expect_unclipped("Actual size · 100%");
    shell.click("Low water");
    assert_eq!(
        quay(&mut shell),
        fit,
        "the tab keeps its scale and position"
    );
    assert_eq!(
        read(&mut shell, BOARD),
        original,
        "zoom never writes the canvas"
    );
    let start = shell.expect_unclipped("Card Old quay").center();
    let delta = point(px(50.), px(42.));
    drag_exactly(&mut shell, start, start + delta);
    shell.mouse(MouseInput::Up, start + delta, gpui::Modifiers::control());
    let saved = board(&mut shell);
    let card = saved.card("quay").unwrap();
    let scale = fit.size.width / original_card.size.width;
    let shift = point(px((card.x - 312) as f32), px((card.y - 312) as f32)) * scale;
    assert!(
        (shift - delta).magnitude() <= 1.
            && (quay(&mut shell).origin - fit.origin - delta).magnitude() <= 1.,
        "the visible and saved moves agree at Fit: {shift:?}"
    );
    shell.press("ctrl-z");
    assert_eq!(quay(&mut shell), fit);
    assert_eq!(read(&mut shell, BOARD), original);
    shell.right_click("Card Old quay");
    shell.expect_unclipped(Query::menu("Remove from canvas"));
    shell.press("escape right");
    assert_eq!(board(&mut shell).card("quay").unwrap().x, 328);
    shell.press("ctrl-z");
    assert_eq!(quay(&mut shell), fit);
    let at = fit.origin + point(fit.size.width + px(8.), px(0.));
    add_note_here(&mut shell, at);
    let picker = shell
        .expect_unclipped("New card position")
        .dilate(HAIRLINE_WIDTH);
    assert!(
        (picker.origin - at).magnitude() <= 1.,
        "the picker opens at the chosen point"
    );
    shell.insert_text("Setting");
    shell.press("enter");
    let added = shell
        .expect_unclipped("Canvas card Setting")
        .dilate(FOCUS_WIDTH);
    assert!(
        (added.origin - at).magnitude() <= 1.,
        "the added card takes the picker's place"
    );
    assert_eq!(quay(&mut shell), fit);
    new_session_on_page(&mut shell, "A narrow crossing");
    shell.choose_menu("Left panel view", "Canvas");
    let edge = shell.expect_unclipped("Resize canvas column").center();
    let left = shell.expect_unclipped("Canvas area").left();
    shell.drag(edge, point(left + px(250.), edge.y));
    shell.click_starting("Actual size");
    pick_card(&mut shell, "Mara Venn");
    shell.press("!");
    shell.expect_unclipped("Card Bridge toll");
    shell.press("escape");
    let start = shell.expect_unclipped("Card Mara Venn").center();
    let marker = shell.expect_unclipped("Card Old quay");
    shell.drag(start, start + point(px(20.), px(20.)));
    shell.expect_unclipped("Flood");
    shell.expect_unclipped("Low water");
    shell.capture("session-canvas__narrow-fit__1200x800");
    let mara = shell.expect_unclipped("Card Mara Venn");
    let nell = shell.expect_unclipped("Card Nell");
    assert!(shell.drawn_in(mara).contains("Ma"), "Fit lost Mara’s name");
    assert_eq!(shell.drawn_in(nell), "Nell");
    assert_eq!(
        shell.expect_unclipped("Card Old quay"),
        marker,
        "a selection keeps a narrow board still"
    );
    for i in 1..=16 {
        Board::create(shell.campaign().place(), &format!("Night {i}")).unwrap();
    }
    shell.choose_menu("More actions for Low water", "Reload canvases");
    shell.expect_unclipped("Choose canvas");
    shell.click("Card Mara Venn");
    let pane = |shell: &mut Shell| {
        shell.in_window(|window, _| crate::gui::kit::pane_step::keyboard_pane(window))
    };
    let canvas = pane(&mut shell).unwrap();
    shell.press("f6");
    assert_ne!(
        pane(&mut shell).unwrap(),
        canvas,
        "the action bar allows F6"
    );
    shell.press("shift-f6");
    assert_eq!(pane(&mut shell).unwrap(), canvas);
    shell.press("ctrl-tab");
    shell.expect_unclipped("More actions for Night 1");
    shell.press("ctrl-shift-tab");
    shell.expect_unclipped("More actions for Low water");
    // The keys also reach the picker from the pane beside the canvas.
    shell.press("f6");
    assert_ne!(pane(&mut shell).unwrap(), canvas);
    shell.press("ctrl-tab");
    shell.expect_unclipped("More actions for Night 1");
    shell.press("ctrl-shift-tab");
    shell.expect_unclipped("More actions for Low water");
    let gone = shell.campaign().path.join("Canvases/Night 10.canvas");
    splat_campaign::file_batch::remove_read(&gone, &fs::read(&gone).unwrap()).unwrap();
    shell.click("Card Mara Venn");
    shell.press("ctrl-tab ctrl-tab");
    shell.expect_contains("Night 10.canvas");
    assert!(probe::focused().is_some_and(|(at, _)| Some(at) == probe::find("Choose canvas")));
    shell.press("ctrl-tab");
    shell.expect_unclipped("More actions for Night 11");
    shell.press("ctrl-shift-tab ctrl-shift-tab ctrl-shift-tab");
    shell.expect_unclipped("More actions for Low water");
    shell.click("World");
    let width = quay(&mut shell).size.width;
    shell.click("Zoom out");
    assert!(
        quay(&mut shell).size.width <= width,
        "zoom out after a narrow Fit"
    );
}

#[test]
fn a_note_joins_a_canvas_from_world_and_by_filter() {
    let mut shell = Shell::new("world-canvas-find", Seed::Campaign);
    low_water(&mut shell);
    write(
        &mut shell,
        "Canvases/Old Nest.canvas",
        r#"{"nodes":[],"edges":[]}"#,
    );
    let named = "splat_type: npc\naliases: [The Factor]";
    let words = read(&mut shell, MARA).replace("splat_type: npc", named);
    write(
        &mut shell,
        MARA,
        &format!("{words}\nAsk [[Nell]] for a vote.\n"),
    );
    shell.reload_index(Some(stable_id(MARA)));
    shell.click("World");
    shell.type_in("Search the world", "Mara Venn");
    shell.click_through(&["Canvases", "New canvas"]);
    shell.type_text("The ferry");
    shell.press("enter");
    shell.click("id:world-view-Notes");
    let search = shell.read_app(|app| app.world_page.at.search.to_owned());
    assert_eq!(search, "Mara Venn", "World keeps its search");
    shell.click_starting("Mara Venn · ");
    for _ in 0..2 {
        shell.click_through(&[
            "More actions for Mara Venn",
            "Add to canvas",
            "id:world-view-Notes",
        ]);
    }
    let campaign = shell.campaign();
    let cards = |name: &str| Board::open(campaign.place(), name).unwrap().cards().len();
    assert_eq!(cards("The ferry"), 1, "a note has one card on a canvas");
    shell.click_through(&["More actions for Mara Venn", "Choose canvas…"]);
    shell.capture("world-canvas__destination__1200x800");
    shell.insert_text("ne");
    shell.press("enter");
    assert_eq!(cards("Old Nest"), 1, "an existing canvas before New canvas");
    shell.click_through(&[
        "id:world-view-Notes",
        "More actions for Mara Venn",
        "Choose canvas…",
    ]);
    shell.type_in("New canvas…", "Newt crossing");
    shell.press("enter");
    assert_eq!((cards("Newt crossing"), cards("The ferry")), (1, 1));
    let menu = ["id:world-view-Notes", "More actions for Mara Venn"];
    shell.click_through(&menu);
    shell.click("Choose canvas…");
    // With the list closed, Ctrl+N is the same choice. A second one gives the keyboard back to the
    // form with its note and its words.
    shell.press("escape ctrl-n");
    shell.type_text("Cave of ");
    shell.press("tab ctrl-n");
    shell.type_text("newts");
    shell.press("enter");
    assert_eq!(cards("Cave of newts"), 1, "the note came along");
    shell.click_through(&menu);
    shell.click("Choose canvas…");
    shell.insert_text("ne");
    shell.press("enter");
    let open = shell.read(|root| root.pages.canvas.active.current.clone());
    assert_eq!(open.as_deref(), Some("Newt crossing"), "it starts with ne");
    shell.click_through(&["The ferry", "Add note"]);
    shell.insert_text("type:npc ");
    shell.expect_target("Nell · NPC · Notes/Nell.md", "a filter");
    shell.expect_no_target("Create note", "a filter is not a name");
    shell.insert_text("in:\"Old quay\" mentions:Nell vote");
    shell.expect_no_target("Nell · NPC · Notes/Nell.md", "a narrower filter");
    shell.expect_no_target("Create by type", "a filter is not a name");
    shell.expect_unclipped("Mara Venn · NPC · Notes/Mara Venn.md · On canvas");
    shell.press("down enter ctrl-n");
    let filter = "type:npc in:\"Old quay\" mentions:Nell vote";
    assert_eq!(finding(&mut shell), filter, "the filter stays");
    dismiss_note_filter(&mut shell, filter);
    shell.capture_step("world-canvas__add-after-filter");
    shell.press("escape");
    assert_eq!(finding(&mut shell), "", "Escape on the Filter button");
    shell.expect_focus("Find or create a note");
    shell.click_through(&["Cancel", "Add note"]);
    shell.insert_text("Mara Venn");
    shell.click("Create by type");
    shell.expect_contains("Mara Venn.md already exists");
    shell.press("escape");
    shell.click("Find or create a note");
    shell.press("ctrl-a");
    shell.insert_text("The Factor");
    shell.expect_unclipped("Mara Venn · The Factor · NPC · Notes/Mara Venn.md · On canvas");
    shell.press("enter");
    shell.expect_no_target("Find or create a note", "the alias finds the card");
    assert_eq!(cards("The ferry"), 1);

    // The menus of Lookup. Another page gives way to the canvas, and Back returns to it.
    find_in_lookup(&mut shell, "Nell");
    let title = "id:lookup-world-file-more";
    let row = "id:lookup-result-0";
    for (page, menu) in [
        (crate::Page::World, title),
        (crate::Page::Timeline, row),
        (crate::Page::Timeline, title),
    ] {
        shell.show_page(page);
        for _ in 0..2 {
            match menu == row {
                true => shell.right_click(menu),
                false => shell.click(menu),
            }
            shell.expect_unclipped(Query::menu("Add to canvas"));
            shell.click(Query::menu("Add to canvas"));
            assert_eq!(shell.page(), crate::Page::World);
            assert_eq!(cards("The ferry"), 2, "{page:?} {menu}");
            shell.expect_focus("Card Nell");
            shell.expect_entry("Nell", "Lookup keeps its place");
        }
        shell.press("ctrl-z");
        assert_eq!(cards("The ferry"), 1, "one Undo");
        assert!(read(&mut shell, "Notes/Nell.md").contains("The tide turned for Nell."));
        if page != crate::Page::World {
            shell.press("alt-left");
            assert_eq!(shell.page(), page, "Back");
        }
    }
    // The open canvas can change while another page is in front.
    let mut ferry = Board::open(campaign.place(), "The ferry").unwrap();
    ferry
        .add(REACH, Some(stable_id(REACH)), 900, 900, 276, 280)
        .unwrap();
    shell.click(title);
    shell.click(Query::menu("Add to canvas"));
    assert_eq!(cards("The ferry"), 3, "the outside card stays");
    // A name in a form waits for the DM.
    shell.choose_menu("More actions for The ferry", "Rename canvas…");
    shell.type_text("The last ferry");
    shell.click(title);
    shell.click(Query::menu("Add to canvas"));
    shell.expect_contains("Save or cancel the name first.");
    find_in_lookup(&mut shell, "Guard");
    shell.right_click(row);
    shell.expect_unclipped(Query::menu("Copy link"));
    shell.expect_no_target("Add to canvas", "a creature of the rules");
}

/// The rows of a search in Lookup, with the best one open.
fn find_in_lookup(shell: &mut Shell, words: &str) {
    shell.press("ctrl-k");
    shell.replace_in(crate::lookup::SEARCH_NAME, words);
    if shell.has_target("Show the results") {
        shell.click("Show the results");
    }
}

const BELL: &str = "Notes/Tide bell.md";

fn tide_bell(shell: &mut Shell) {
    write(shell, BELL, "It rings under water.\n");
    shell.reload_index(None);
}

fn board_view(shell: &mut Shell) -> crate::places::CanvasTarget {
    shell.read(|root| root.pages.canvas.tab().unwrap().view.place())
}

/// The outline of the board says that the note can go there.
fn marked(shell: &mut Shell) -> bool {
    let area = shell.expect_unclipped("Canvas area");
    let picture = shell.screenshot();
    let scale = picture.width() as f32 / f32::from(shell.size().width);
    let pixel = |x: gpui::Pixels| (f32::from(x) * scale) as u32;
    let x = pixel(area.left() + FOCUS_WIDTH * 0.5);
    let [r, g, b, _] = picture.get_pixel(x, pixel(area.center().y)).0;
    let accent = gpui::Rgba::from(crate::gui::theme::colors().accent);
    let near = |a: u8, b: f32| (f32::from(a) / 255. - b).abs() < 0.03;
    near(r, accent.r) && near(g, accent.g) && near(b, accent.b)
}

#[test]
fn a_note_from_lookup_goes_to_the_pointer() {
    let row = "id:lookup-result-0";
    for (width, height) in [(1200., 800.), (1920., 1080.)] {
        let mut shell = Shell::sized("canvas-from-lookup", Seed::Campaign, width, height);
        low_water(&mut shell);
        tide_bell(&mut shell);
        let original = read(&mut shell, BOARD);
        if width == 1200. {
            // The menu names the canvas before the DM visits it.
            shell.resize(960., 640.);
            find_in_lookup(&mut shell, "Tide bell");
            shell.right_click(row);
            shell.expect_unclipped(Query::menu("Add to canvas"));
            shell.expect_contains("Low water");
            shell.capture("canvas-from-lookup__row-menu__960x640");
            shell.press("escape");
            shell.click("id:lookup-world-file-more");
            shell.expect_unclipped(Query::menu("Add to canvas"));
            shell.capture("canvas-from-lookup__title-menu__960x640");
            shell.press("escape");
            shell.resize(width, height);
        }
        new_session_on_page(&mut shell, "The crossing");
        shell.update_and_notify(|root| root.app.sessions.gv_note_set(DRAFT));
        for place in ["session", "world"] {
            match place {
                "session" => shell.choose_menu("Left panel view", "Canvas"),
                _ => shell.click_through(&["World", "Canvases"]),
            }
            find_in_lookup(&mut shell, "Tide bell");
            shell.click("Zoom out");
            pan(&mut shell, -24., -40.);
            let scale = shell.read(|root| root.pages.canvas.tab().unwrap().view.scale());
            assert!(scale < 1., "{scale}");
            let before = board_view(&mut shell);
            let area = shell.expect_unclipped("Canvas area");
            let from = shell.expect_unclipped(row).center();
            let to = area.origin + point(px(61.), px(97.));
            assert!(!marked(&mut shell));
            shell.hold_and_move(from, to);
            assert!(marked(&mut shell), "{place}");
            shell.capture_step(&format!("canvas-from-lookup__{place}-drag"));
            // The edge scrolls for a card of the board only.
            shell.mouse(
                MouseInput::Move,
                area.origin + point(px(9.), px(9.)),
                Default::default(),
            );
            shell.wait(SECOND);
            shell.mouse(MouseInput::Move, to, Default::default());
            shell.expect_no_target("Selection preview", "no box");
            assert_eq!(board_view(&mut shell), before);
            let mara = shell.expect_bounds("Canvas card Mara Venn", "the card at 0, 0");
            shell.release(to);
            shell.capture_step(&format!("canvas-from-lookup__{place}-result"));
            let (file, at, _) = last_card(&mut shell);
            assert_eq!(file, BELL);
            let off = (to - mara.dilate(FOCUS_WIDTH).origin) * (1. / scale);
            let near = |at: i32, off: gpui::Pixels| (at as f32 - f32::from(off)).abs() < 1.5;
            assert!(
                near(at.0, off.x) && near(at.1, off.y),
                "{place}: {at:?} {off:?}"
            );
            let card = shell.expect_bounds("Canvas card Tide bell", "the new card");
            let gap = card.dilate(FOCUS_WIDTH).origin - to;
            assert!(gap.magnitude() < 1.5, "{place}: {gap:?}");
            assert_eq!(board_view(&mut shell), before, "the view stays");
            shell.expect_focus("Card Tide bell");
            shell.press("ctrl-z");
            assert_eq!(read(&mut shell, BOARD), original, "one Undo");
            assert_eq!(read(&mut shell, BELL), "It rings under water.\n");
            if place == "session" {
                assert_eq!(note_words(&mut shell), DRAFT);
            }
        }
    }
}

#[test]
fn a_drop_on_the_board_keeps_all_words() {
    let row = "id:lookup-result-0";
    let mut shell = world("canvas-drop-states", 1920., 1080.);
    tide_bell(&mut shell);
    let twin = stable_id("Notes/Twin lamp.md");
    for file in ["Notes/Twin lamp.md", "Notes/Twin lamp copy.md"] {
        let words = format!(
            "---\nsplat_schema: 2\nsplat_id: {twin}\nsplat_kind: world\nsplat_name: Twin lamp\n---\n"
        );
        write(&mut shell, file, &words);
    }
    shell.reload_index(None);
    let original = read(&mut shell, BOARD);
    let empty = shell.expect_unclipped("Card Mara Venn").origin + point(px(330.), px(700.));
    let count = |shell: &mut Shell| board(shell).cards().len();
    let hold = |shell: &mut Shell, words: &str| {
        find_in_lookup(shell, words);
        let from = shell.expect_unclipped(row).center();
        shell.hold_and_move(from, empty);
    };

    hold(&mut shell, "Tide bell");
    shell.press("escape");
    assert!(!marked(&mut shell), "Escape ends the drag");
    shell.release(empty);
    assert_eq!(read(&mut shell, BOARD), original);
    assert!(shell.lookup_open(), "Escape ends only the drag");

    for (words, why) in [
        (
            "Guard",
            "Only a World note of this campaign can go on a canvas.",
        ),
        ("Twin lamp", "shares an ID with another file."),
    ] {
        hold(&mut shell, words);
        assert!(!marked(&mut shell), "{words}");
        shell.release(empty);
        shell.expect_contains(why);
        assert_eq!(read(&mut shell, BOARD), original, "{words}");
    }

    // A note that is there already, outside the view.
    shell.click("Card Mara Venn");
    pan(&mut shell, 0., -900.);
    hold(&mut shell, "Bridge toll");
    shell.release(empty);
    assert_eq!(selected(&mut shell).as_deref(), Some("toll"));
    shell.expect_focus("Card Bridge toll");
    assert_eq!(read(&mut shell, BOARD), original, "nothing to write");
    shell.click("Fit");
    shell.click("Card Mara Venn");
    let bell = |shell: &mut Shell| {
        let on = board(shell).cards().iter().any(|card| card.file == BELL);
        assert!(on, "the note is on the board");
    };

    // The words of a text card, then those of a note.
    let empty = shell.expect_unclipped("Canvas area").bottom_right() - point(px(420.), px(320.));
    let hold = |shell: &mut Shell, words: &str| {
        find_in_lookup(shell, words);
        let from = shell.expect_unclipped(row).center();
        shell.hold_and_move(from, empty);
    };
    shell.press("escape");
    shell.click_at_count(empty, 1);
    shell.click_at_count(empty, 2);
    shell.type_text("Low tide at nine");
    hold(&mut shell, "Tide bell");
    assert!(marked(&mut shell), "over the open text card too");
    shell.release(empty);
    bell(&mut shell);
    assert!(read(&mut shell, BOARD).contains("Low tide at nine"));
    assert_eq!(count(&mut shell), 11);
    shell.press("ctrl-z");
    assert_eq!(count(&mut shell), 10, "the text card has its own Undo");
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, BOARD), original);

    shell.click("id:canvas-actual");
    shell.click("Edit Mara Venn");
    shell.press("ctrl-end enter");
    shell.type_text("Her rope is wet.");
    hold(&mut shell, "Tide bell");
    let editor = shell.expect_unclipped("Canvas note text").center();
    shell.mouse(MouseInput::Move, editor, Default::default());
    assert!(!marked(&mut shell), "the open note takes a link");
    shell.mouse(MouseInput::Move, empty, Default::default());
    assert!(marked(&mut shell));
    shell.release(empty);
    bell(&mut shell);
    shell.wait(SECOND * 3);
    assert!(read(&mut shell, MARA).contains("Her rope is wet."));
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, BOARD), original);
    shell.click("Edit Mara Venn");
    shell.press("enter");
    hold(&mut shell, "Tide bell");
    shell.mouse(MouseInput::Move, editor, Default::default());
    shell.release(editor);
    shell.press("ctrl-s");
    assert!(read(&mut shell, MARA).contains("[[Tide bell]]"));
    assert_eq!(read(&mut shell, BOARD), original, "a link and no card");
    shell.press("escape");

    // A search keeps its words, an unsaved name waits, and an unfinished arrow ends.
    shell.click("Add note");
    shell.insert_text("Ferr");
    hold(&mut shell, "Tide bell");
    shell.release(empty);
    bell(&mut shell);
    shell.press("ctrl-z");
    shell.click("Add note");
    assert_eq!(finding(&mut shell), "Ferr");
    shell.click("Cancel");
    shell.choose_menu("More actions for Low water", "Rename canvas…");
    shell.replace_in("Canvas name", "High water");
    hold(&mut shell, "Tide bell");
    assert!(!marked(&mut shell), "the name comes first");
    shell.release(empty);
    shell.expect_contains("Save or cancel the name first.");
    assert_eq!(read(&mut shell, BOARD), original);
    let kept = shell.read(|root| {
        matches!(&root.pages.canvas.mode, super::Mode::Form(form) if form.words == "High water")
    });
    assert!(kept, "the form keeps its name");
    shell.click("Canvas name");
    shell.press("escape");
    shell.click_through(&["Card Mara Venn", "Draw arrow"]);
    hold(&mut shell, "Tide bell");
    shell.release(empty);
    bell(&mut shell);
    assert_eq!(board(&mut shell).edges().len(), 1);
    assert!(!shell.read(super::connect_mode));
    shell.press("ctrl-z");

    // Two sections with one heading have no link. Each row still brings the whole note.
    let slack = "Notes/Slack water.md";
    let words = "## Harbour watch\n\nAt dawn.\n\n## Harbour watch\n\nAt dusk.\n";
    write(&mut shell, slack, words);
    shell.reload_index(None);
    let mara = read(&mut shell, MARA);
    for at in 0..2 {
        let row = format!("id:lookup-result-{at}");
        find_in_lookup(&mut shell, "Harbour watch");
        let title = shell.read_app(|app| app.lookup.result_row(at).unwrap().title);
        assert_eq!(title, "Harbour watch");
        shell.right_click(&row);
        shell.click(Query::menu("Add to canvas"));
        assert_eq!(last_card(&mut shell).0, slack, "the menu of row {at}");
        shell.press("ctrl-z");
        assert_eq!(read(&mut shell, BOARD), original);
        shell.click("Edit Mara Venn");
        shell.press("enter");
        find_in_lookup(&mut shell, "Harbour watch");
        let from = shell.expect_unclipped(&*row).center();
        let editor = shell.expect_unclipped("Canvas note text").center();
        shell.hold_and_move(from, editor);
        assert!(marked(&mut shell), "row {at}");
        shell.release(editor);
        assert_eq!(last_card(&mut shell).0, slack, "the drag of row {at}");
        shell.wait(SECOND * 3);
        assert_eq!(read(&mut shell, MARA), mara, "no link in the open note");
        shell.press("ctrl-z");
        assert_eq!(read(&mut shell, BOARD), original);
    }

    // Another note can take the file before Lookup reads it again. A note with an ID can change.
    let eel = "Notes/Eel market.md";
    let typed = |id: &str, words: &str| {
        let id = stable_id(id);
        let front = "splat_schema: 2\nsplat_kind: world\nsplat_type: lore";
        format!("---\n{front}\nsplat_id: {id}\nsplat_name: Eel market\n---\n\n{words}\n")
    };
    write(&mut shell, eel, &typed(eel, "Closed."));
    shell.reload_index(None);
    let refused = "changed or moved. Choose the note again.";
    hold(&mut shell, "Tide bell");
    write(
        &mut shell,
        BELL,
        &typed("Notes/Another.md", "Another note."),
    );
    shell.release(empty);
    assert_eq!(read(&mut shell, BOARD), original, "another note is there");
    shell.expect_contains(refused);
    tide_bell(&mut shell);
    find_in_lookup(&mut shell, "Tide bell");
    shell.right_click(row);
    write(
        &mut shell,
        BELL,
        &typed("Notes/Another.md", "Another note."),
    );
    shell.click(Query::menu("Add to canvas"));
    assert_eq!(read(&mut shell, BOARD), original);
    shell.expect_contains(refused);
    tide_bell(&mut shell);
    hold(&mut shell, "Eel market");
    write(&mut shell, eel, &typed(eel, "Open at dusk."));
    shell.release(empty);
    assert_eq!(last_card(&mut shell).0, eel, "an edit keeps the ID");
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, BOARD), original);

    // The file and the index can change under the drag.
    let other = original.replace("Goes home?", "Safe passage");
    hold(&mut shell, "Tide bell");
    write(&mut shell, BOARD, &other);
    shell.update_and_notify(|root| root.app.lookup.refresh());
    shell.release(empty);
    bell(&mut shell);
    assert!(read(&mut shell, BOARD).contains("Safe passage"));
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, BOARD), other);
    hold(&mut shell, "Tide bell");
    write(&mut shell, BOARD, "{");
    shell.release(empty);
    shell.expect_contains("Cannot read");
    assert_eq!(read(&mut shell, BOARD), "{");
    hold(&mut shell, "Tide bell");
    assert!(
        !marked(&mut shell),
        "no card can go on an unreadable canvas"
    );
    shell.release(empty);
    shell.expect_contains("Cannot read");
    assert_eq!(read(&mut shell, BOARD), "{");
}

#[test]
fn back_and_forward_follow_the_cards() {
    for session in [false, true] {
        let page = if session { "Session" } else { "World" };
        // Beside a note the canvas takes half of the page. This window has room for the cards.
        let name = format!("{page}-canvas-back");
        let mut shell = Shell::sized(&name, Seed::Campaign, 1440., 800.);
        if session {
            new_session_on_page(&mut shell, "Low water");
        }
        low_water(&mut shell);
        let mut outside = board(&mut shell);
        outside.connect("mara", "toll", "Paid?").unwrap();
        match session {
            true => shell.choose_menu("Left panel view", "Canvas"),
            false => shell.click_through(&["World", "Canvases"]),
        }
        let expect = |shell: &mut Shell, id: &str, why: &str| {
            assert_eq!(selected(shell).as_deref(), Some(id), "{why} in {page}");
        };
        // Start with the keyboard on the source. Neither host needs a drag to move an end.
        let saved = read(&mut shell, BOARD);
        shell.click("Card Mara Venn");
        shell.press("shift-f10 end up enter");
        shell.expect_unclipped(Query::menu("Move end…"));
        shell.press("end up enter home down down enter");
        shell.expect_focus("Find by name, type or file");
        shell.expect_words("Move end to the top of…");
        shell.insert_text("Old quay");
        shell.press("enter");
        let changed = board(&mut shell);
        let moved = changed.edges().last().unwrap();
        assert_eq!(
            (&*moved.from, &*moved.to, &*moved.label),
            ("mara", "quay", "Paid?")
        );
        assert_eq!(moved.to_side, Some(crate::canvas::Side::Top));
        shell.press("ctrl-z");
        assert_eq!(read(&mut shell, BOARD), saved);
        shell.right_click("Card Mara Venn");
        shell.click("Arrow to Bridge toll · Paid?…");
        shell.click(Query::menu("Go to target"));
        use gpui::NavigationDirection::{Back, Forward};
        for (title, way, id) in [
            ("Card Bridge toll", Back, "mara"),
            ("Card Mara Venn", Forward, "toll"),
        ] {
            let at = shell.expect_unclipped(title).center();
            shell.button_at(at, gpui::MouseButton::Navigate(way), Default::default());
            expect(&mut shell, id, "mouse side button over the card");
        }
        shell.press("alt-left");
        expect(&mut shell, "mara", "Back");
        shell.press("alt-right");
        expect(&mut shell, "toll", "Forward");
        shell.press("alt-left");
        shell.click("Open Fallow Reach in World");
        shell.expect_target("More actions for Fallow Reach", "the World reader");
        shell.press("alt-left");
        expect(&mut shell, "reach", "Back from the reader");
        // The steps follow a new name, a reconnected card and a removed one.
        shell.right_click("Card Mara Venn");
        shell.click("Arrow to Bridge toll · Paid?…");
        shell.click(Query::menu("Go to target"));
        shell.choose_menu("More actions for Low water", "Rename canvas…");
        shell.replace_in("Canvas name", "High water");
        shell.press("enter");
        shell.right_click("Go back");
        shell.expect_unclipped(&*format!("Mara Venn · High water · {page}"));
        shell.press("escape alt-left enter");
        shell.expect_target("Canvas note text", "Back gives the card the keyboard");
        shell.press("escape");
        shell.click_starting("Undo rename");
        shell.press("alt-right");
        expect(&mut shell, "toll", "Forward after Undo rename");
        pick_card(&mut shell, "Iron Factors");
        outside.refresh().unwrap();
        let nell = "Notes/Nell.md";
        outside
            .reconnect("toll", nell, Some(stable_id(nell)))
            .unwrap();
        shell.focus_window_again();
        shell.right_click("Go back");
        // The reconnected card is above the original Nell card.
        shell.expect_unclipped(&*format!("Nell 1 · Low water · {page}"));
        shell.press("escape alt-left");
        expect(&mut shell, "toll", "the first Nell is the reconnected card");
        shell.press("alt-left");
        outside.remove_cards(&["toll".to_owned()].into()).unwrap();
        shell.press("alt-right");
        expect(&mut shell, "guild", "a removed card is passed over");

        // A group outside the view is a destination even though it is never selected.
        let mut file: serde_json::Value = serde_json::from_str(&read(&mut shell, BOARD)).unwrap();
        file["nodes"].as_array_mut().unwrap().push(json!({
            "id":"bank", "type":"group", "label":"Far bank",
            "x":2400, "y":0, "width":300, "height":200
        }));
        write(&mut shell, BOARD, &file.to_string());
        shell.focus_window_again();
        pick_card(&mut shell, "Far bank");
        shell.expect_focus("Canvas item Far bank");
        shell.press("alt-left");
        expect(&mut shell, "guild", "Back from a group");
        shell.press("alt-right");
        shell.expect_focus("Canvas item Far bank");
        shell.expect_target("Resize Far bank", "Forward restores the group handles");
        assert_eq!(selected(&mut shell), None);

        shell.right_click("Go back");
        shell.click(&*format!("Iron Factors · Low water · {page}"));
        expect(&mut shell, "guild", "Back through the menu");
        shell.press("alt-right");
        shell.expect_focus("Canvas item Far bank");
        shell.expect_target("Resize Far bank", "a menu keeps the source group");
        assert_eq!(selected(&mut shell), None);

        pick_card(&mut shell, "Iron Factors");
        expect(&mut shell, "guild", "leaving a group through the picker");
        shell.press("alt-left");
        shell.expect_focus("Canvas item Far bank");
        shell.expect_target("Resize Far bank", "Back restores the group handles");
        assert_eq!(selected(&mut shell), None);

        let empty = shell.expect_unclipped("Canvas area").bottom_right() - point(px(32.), px(32.));
        shell.click_at(empty);
        shell.expect_focus("Canvas area");
        pick_card(&mut shell, "Iron Factors");
        shell.press("alt-left");
        shell.expect_focus("Canvas area");
        shell.expect_no_target("Resize Far bank", "the board replaced the group");
        pick_card(&mut shell, "Far bank");
        shell.press("alt-left");
        shell.expect_focus("Canvas area");
        shell.press("alt-right");
        shell.expect_focus("Canvas item Far bank");
        shell.press("delete");
        assert!(board(&mut shell).card("bank").is_none());
        shell.press("ctrl-z");
        assert!(board(&mut shell).card("bank").is_some());

        // The back menu shows the same names as Find a card. Moving the
        // cards exchanges their numbers, but each visit keeps its own ID.
        let mut clues = json!({"nodes": [
            {"id":"right","type":"text","text":"Clues\nTwo","x":300,"y":0,"width":180,"height":100},
            {"id":"left","type":"text","text":"Clues\nOne","x":0,"y":0,"width":180,"height":100},
            {"id":"group","type":"group","x":0,"y":200,"width":180,"height":100}
        ],"edges":[]});
        write(&mut shell, BOARD, &clues.to_string());
        shell.focus_window_again();
        for name in ["Clues 1", "Clues 2", "Unnamed group"] {
            pick_card(&mut shell, name);
        }
        shell.right_click("Go back");
        for n in [1, 2] {
            shell.expect_unclipped(&*format!("Clues {n} · Low water · {page}"));
        }
        shell.press("escape");
        clues["nodes"][1]["x"] = json!(600);
        write(&mut shell, BOARD, &clues.to_string());
        shell.focus_window_again();
        shell.right_click("Go back");
        shell.click(&*format!("Clues 2 · Low water · {page}"));
        expect(
            &mut shell,
            "left",
            "the refreshed number follows the original card",
        );
        shell.right_click("Go forward");
        shell.expect_unclipped(&*format!("Unnamed group · Low water · {page}"));
        shell.click(&*format!("Clues 1 · Low water · {page}"));
        expect(&mut shell, "right", "Forward has the same refreshed names");
    }
}

#[test]
fn a_canvas_is_renamed_and_removed_with_undo() {
    let mut shell = world("world-canvas-boards", 1200., 800.);
    let original = read(&mut shell, BOARD);
    let note = read(&mut shell, MARA);
    for how in ["double", "key", "menu"] {
        let at = shell.expect_unclipped("Low water").center();
        match how {
            "double" => shell.click_at_count(at, 2),
            "menu" => {
                shell.right_click("Low water");
                shell.press("escape shift-f10");
                shell.expect_unclipped(Query::menu("Remove canvas"));
                shell.click(Query::menu("Rename…"));
            }
            _ => {
                shell.click_at(at);
                shell.press("f2");
            }
        }
        let name = shell.expect_unclipped("Canvas name");
        assert!(name.size.width <= px(240.));
        shell.press("escape");
        assert_eq!(read(&mut shell, BOARD), original);
    }
    // A copy has the saved words of a card and the fields that Splat does not read.
    let copy = shell.campaign().path.join("Canvases/Low water copy.canvas");
    let plugin = original.replacen('{', "{ \"plugin\" : { \"slot\" : 1.00 },", 1);
    write(&mut shell, BOARD, &plugin);
    shell.focus_window_again();
    shell.click("Card Mara Venn");
    shell.press("escape");
    shell.type_text("Ask the ferryman");
    shell.right_click("Low water");
    shell.expect_unclipped(Query::menu("Remove canvas"));
    shell.capture("world-canvas__duplicate-tab-menu__1200x800");
    shell.click(Query::menu("Duplicate…"));
    shell.expect_focus("Canvas name");
    shell.press("ctrl-c");
    shell.expect_clipboard("Low water copy", "the free name is selected");
    shell.press("escape");
    shell.expect_no_target("Canvas name", "Escape closes the form");
    assert!(!copy.exists());
    let synced = ["copy", "COPY 2", "copy 4"].map(|end| format!("Canvases/Low water {end}.canvas"));
    for file in &synced {
        write(&mut shell, file, "{}");
    }
    shell.right_click("Low water");
    shell.click(Query::menu("Duplicate…"));
    shell.press("ctrl-c");
    shell.expect_clipboard("Low water copy 3", "the first name that sync left free");
    shell.press("escape");
    let folder = shell.campaign().path;
    for file in synced {
        splat_campaign::file_batch::remove_read(&folder.join(file), b"{}").unwrap();
    }
    let source = read(&mut shell, BOARD);
    assert!(source.contains("Ask the ferryman") && source.contains(r#"{ "slot" : 1.00 }"#));
    for (width, height) in [(960., 640.), (1200., 800.)] {
        shell.resize(width, height);
        shell.click("More actions for Low water");
        shell.expect_unclipped(Query::menu("Remove canvas"));
        shell.capture(&format!("world-canvas__duplicate-menu__{width}x{height}"));
        shell.click(Query::menu("Duplicate canvas…"));
        shell.expect_unclipped("Canvas name");
        shell.expect_unclipped("Duplicate");
        shell.capture(&format!("world-canvas__duplicate__{width}x{height}"));
        shell.click("Cancel");
        assert!(!copy.exists());
    }
    shell.choose_menu("More actions for Low water", "Duplicate canvas…");
    shell.replace_in("Canvas name", "Low water");
    shell.press("enter");
    shell.expect_contains("You already have a canvas named Low water.");
    shell.replace_in("Canvas name", "Low water copy");
    write(&mut shell, BOARD, &original);
    shell.press("enter");
    shell.expect_contains("Low water.canvas changed on disk");
    assert!(!copy.exists() && read(&mut shell, BOARD) == original);
    // The board shows this change, so the copy has it, to the byte.
    let source = format!("\r\n {source}\r\n");
    write(&mut shell, BOARD, &source);
    shell.focus_window_again();
    shell.press("enter");
    shell.expect_unclipped("More actions for Low water copy");
    assert_eq!(fs::read_to_string(&copy).unwrap(), source);
    shell.expect_unclipped("Undo create canvas “Low water copy”");
    shell.right_click("Low water");
    shell.click(Query::menu("Duplicate…"));
    shell.press("ctrl-c");
    shell.expect_clipboard("Low water copy 2", "the first copy has its name");
    shell.press("escape");
    shell.click("Low water copy");
    shell.press("ctrl-z");
    assert!(!copy.exists() && read(&mut shell, BOARD) == source);
    write(&mut shell, BOARD, &original);
    shell.focus_window_again();
    // The new card moved the board.
    pick_card(&mut shell, "Mara Venn");
    shell.click("Card Mara Venn");
    // Five separate releases make five steps, with one result on the canvas.
    let mut positions = vec![original.clone()];
    for x in 1..=5 {
        shell.press("right");
        assert_eq!(board(&mut shell).card("mara").unwrap().x, 16 * x);
        positions.push(read(&mut shell, BOARD));
    }
    assert!(
        !shell.has_text(|words| words.contains("older result")),
        "one result for this board"
    );
    shell.click("Undo move card");
    assert_eq!(read(&mut shell, BOARD), positions[4]);
    for (key, steps) in [
        ("ctrl-z", vec![3, 2, 1, 0]),
        ("ctrl-shift-z", vec![1, 2, 3, 4, 5]),
    ] {
        for step in steps {
            shell.press(key);
            assert_eq!(read(&mut shell, BOARD), positions[step], "{key} to {step}");
        }
    }
    shell.click("Party");
    shell.press("ctrl-z");
    shell.expect_contains("Press again to undo.");
    shell.expect_contains("Low water · Mara Venn · Moved card.");
    shell.capture("world-canvas__undo-away__1200x800");
    assert_eq!(read(&mut shell, BOARD), positions[5]);
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, BOARD), positions[4]);
    shell.click("World");
    shell.press("ctrl-z ctrl-z ctrl-z ctrl-z");
    assert_eq!(read(&mut shell, BOARD), original);
    shell.click("Card Mara Venn");
    shell.choose_menu("More actions for Low water", "Rename canvas…");
    shell.replace_in("Canvas name", "High?water/?");
    shell.press("enter");
    shell.expect_contains("? and / cannot be in a name.");
    shell.replace_in("Canvas name", "Heist ?");
    shell.press("enter");
    shell.expect_contains("? cannot be in a name.");
    shell.replace_in("Canvas name", "High water");
    let restore = take_folder(&mut shell, "Canvases");
    shell.press("enter");
    assert!(
        !shell
            .campaign()
            .path
            .join("Canvases/High water.canvas")
            .exists(),
        "a rename must keep another campaign’s board in place"
    );
    assert_eq!(read(&mut shell, BOARD), original);
    shell.expect_contains(BOARD);
    restore();
    shell.press("enter");
    assert_eq!(read(&mut shell, "Canvases/High water.canvas"), original);
    assert_eq!(selected(&mut shell).as_deref(), Some("mara"));
    shell.choose_menu("More actions for High water", "Rename canvas…");
    shell.replace_in("Canvas name", "Half tide");
    // The buttons of Undo wait for a name that the DM types.
    for recent in [false, true] {
        if recent {
            shell.click("Recent actions");
        }
        shell.click_starting("Undo rename");
        let kept = read(&mut shell, "Canvases/High water.canvas");
        assert_eq!(kept, original, "recent: {recent}");
        shell.click("Canvas name");
        shell.press("ctrl-a ctrl-c");
        shell.expect_clipboard("Half tide", "the typed name stays");
    }
    shell.press("escape");
    shell.click_starting("Undo rename");
    assert_eq!(read(&mut shell, BOARD), original);
    let path = shell.campaign().path.join(BOARD);
    // Redo waits for a name that the DM types.
    shell.choose_menu("More actions for Low water", "Rename canvas…");
    shell.replace_in("Canvas name", "Half tide");
    shell.press("ctrl-shift-z");
    shell.expect_contains("Save or cancel the name first.");
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard("Half tide", "the typed name stays");
    assert_eq!(read(&mut shell, BOARD), original);
    shell.press("escape");
    // Only the old file changed. The refusal names it, not the saved new name.
    let outside = original.replace("Goes home?", "Stays on the quay");
    assert_ne!(outside, original);
    write_unseen(&mut shell, &outside);
    shell.press("ctrl-shift-z");
    shell.expect_contains("Low water.canvas changed on disk");
    assert_eq!(read(&mut shell, BOARD), outside);
    assert!(
        !shell
            .campaign()
            .path
            .join("Canvases/High water.canvas")
            .exists()
    );
    shell.click("Recent actions");
    shell.click_starting("Copy text · Redo failed · ");
    shell.expect_clipboard("High water", "the saved name, without the suffix or quotes");
    write(&mut shell, BOARD, &original);
    shell.press("ctrl-shift-z");
    shell.expect_unclipped("More actions for High water");
    assert!(!path.exists() && read(&mut shell, "Canvases/High water.canvas") == original);
    shell.press("ctrl-z");
    let trashed = shell.home().join(".data/Trash/files/Low water.canvas");
    shell.choose_menu("More actions for Low water", "Remove canvas");
    assert!(!path.exists() && read(&mut shell, MARA) == note);
    assert_eq!(
        fs::read_to_string(&trashed).ok().as_ref(),
        Some(&original),
        "the words are in the Trash"
    );
    shell.click_starting("Undo remove");
    assert_eq!(read(&mut shell, BOARD), original);
    assert!(!trashed.exists(), "Undo clears the Trash copy");
    // The board on screen is not the file that would go.
    write_unseen(&mut shell, &outside);
    shell.choose_menu("More actions for Low water", "Remove canvas");
    shell.expect_contains("Low water.canvas changed on disk");
    assert_eq!(read(&mut shell, BOARD), outside);
    write(&mut shell, BOARD, &original);
    shell.focus_window_again();
    shell.without_trash(|shell| {
        shell.choose_menu("More actions for Low water", "Remove canvas");
        assert_eq!(read(shell, BOARD), original, "a question first");
        shell.capture("world-canvas__remove-for-good__1200x800");
        shell.click("Keep the file");
        assert_eq!(read(shell, BOARD), original);
        shell.choose_menu("More actions for Low water", "Remove canvas");
        shell.click("Delete for good");
        assert!(!path.exists() && !trashed.exists());
        shell.click_starting("Undo remove");
        assert_eq!(read(shell, BOARD), original);
        shell.press("ctrl-shift-z");
        shell.expect_contains("This disk has no Trash. Choose Remove canvas again");
        assert_eq!(read(shell, BOARD), original);
    });
    // Reuse the path, free it and put the original tab back, in both directions.
    shell.choose_menu("More actions for Low water", "Remove canvas");
    shell.type_in("New canvas", "Low water");
    shell.press("enter");
    let blank = read(&mut shell, BOARD);
    shell.click_starting("Undo create");
    assert!(!path.exists());
    shell.click("Recent actions");
    shell.click_starting("Undo remove");
    assert!(
        path.exists() && read(&mut shell, BOARD) == original,
        "Undo must restore the removed canvas when its name is free again"
    );
    shell.expect_unclipped("Card Mara Venn");
    for (key, expected) in [
        ("ctrl-shift-z", None),
        ("ctrl-shift-z", Some(&blank)),
        ("ctrl-z", None),
        ("ctrl-z", Some(&original)),
    ] {
        shell.press(key);
        assert_eq!(fs::read_to_string(&path).ok().as_ref(), expected, "{key}");
        assert_eq!(
            shell.has_target("Card Mara Venn"),
            expected == Some(&original)
        );
    }
    // Another canvas took the name: Undo keeps it and says why.
    shell.choose_menu("More actions for Low water", "Remove canvas");
    shell.type_in("New canvas", "Low water");
    shell.press("enter");
    let new = read(&mut shell, BOARD);
    shell.click("1 older result");
    shell.click_starting("Undo remove");
    assert_eq!(read(&mut shell, BOARD), new);
    shell.expect_contains("Low water.canvas already exists");
    shell.capture("world-canvas__undo-name-in-use__1200x800");
    shell.choose_menu("More actions for Low water", "Remove canvas");
    shell.click("Party");
    Board::create(shell.campaign().place(), "Outer harbour").unwrap();
    shell.click("World");
    shell.expect_unclipped("More actions for Outer harbour");
    shell.choose_menu("More actions for Outer harbour", "Remove canvas");
    let old = shell.campaign().path;
    let moved = move_campaign(&mut shell);
    shell.press("ctrl-z ctrl-z");
    assert!(!old.exists(), "Undo recreated the old campaign folder");
    assert!(!moved.join("Canvases/Outer harbour.canvas").exists());

    let mut shell = world("world-canvas-return-to-tab", 1920., 1080.);
    let original = read(&mut shell, BOARD);
    let (second, plan, late) = ("Canvases/Tide.canvas", "Notes/Plan.md", "Notes/Late.md");
    let coded = "Notes/Coded.md";
    // Obsidian opens the canvas from each link that is not code and names the file.
    let links = |name: &str| {
        let coded = name.replace(' ', "%20");
        format!(
            "---\nmap: '[[{name}.canvas]]'\n---\n![[Canvases/{name}.canvas#Pier|{name}]], \
             [[../canvases/{name}.canvas|the map]], \
             `[[Low water.canvas]]`, [[Low water]] and [[Neap.canvas]].\n\
             Meet at [[{name}.canvas|Quay]], [here](../Canvases/{coded}.canvas).\n"
        )
    };
    let tide = |name: &str| {
        let text = format!("By [[{name}.canvas]]");
        json!({"nodes": [
            {"id": "a", "type": "text", "text": text, "x": 0, "y": 0, "width": 240, "height": 180},
            {"id": "b", "type": "file", "file": format!("Canvases/{name}.canvas"),
             "x": 300, "y": 0, "width": 240, "height": 180}
        ], "edges": []})
        .to_string()
    };
    write(&mut shell, plan, &links("Low water"));
    write(&mut shell, second, &tide("Low water"));
    write(&mut shell, coded, "[x](../Canvases/Low%20w%61ter.canvas)\n");
    shell.reload_index(None);
    shell.choose_menu("More actions for Low water", "Reload canvases");
    shell.click_through(&["Card Mara Venn", "Low water"]);
    shell.press("f2 escape right");
    assert_eq!(
        read(&mut shell, BOARD),
        original,
        "Right changes tabs, not the card"
    );
    shell.expect_unclipped("More actions for Tide");
    let rename = |shell: &mut Shell, from: &str, to: &str| {
        shell.choose_menu(&format!("More actions for {from}"), "Rename canvas…");
        shell.replace_in("Canvas name", to);
        shell.press("enter");
    };
    // The menu of a tab acts on its own canvas, not on the open one.
    shell.right_click("Low water");
    shell.click(Query::menu("Remove canvas"));
    assert!(!shell.campaign().path.join(BOARD).exists());
    assert_eq!(read(&mut shell, second), tide("Low water"));
    shell.click_starting("Undo remove");
    assert_eq!(read(&mut shell, BOARD), original);
    // The DM stays on the open canvas, also when another one is the first in the row.
    write(&mut shell, "Canvases/Aft.canvas", &tide("Neap"));
    shell.choose_menu("More actions for Low water", "Reload canvases");
    shell.click("Tide");
    shell.right_click("Low water");
    shell.click(Query::menu("Remove canvas"));
    assert!(!shell.campaign().path.join(BOARD).exists());
    shell.expect_unclipped("More actions for Tide");
    shell.click_starting("Undo remove");
    assert_eq!(read(&mut shell, BOARD), original);
    shell.click("Tide");
    shell.right_click("Low water");
    shell.capture("world-canvas__tab-menu__1920x1080");
    shell.click(Query::menu("Rename…"));
    shell.replace_in("Canvas name", "Quay");
    shell.press("enter");
    assert_eq!(read(&mut shell, "Canvases/Quay.canvas"), original);
    assert!(!shell.campaign().path.join(BOARD).exists());
    assert_eq!(read(&mut shell, plan), links("Quay"));
    assert_eq!(read(&mut shell, second), tide("Quay"));
    assert_eq!(read(&mut shell, coded), "[x](../Canvases/Quay.canvas)\n");
    shell.expect_contains("Renamed “Quay”. Links in 2 files now name it. Updated 1 canvas.");
    // Undo takes back only the links, and names a file with a link that it did not write.
    write(&mut shell, plan, &(links("Quay") + "Wind.\n"));
    write(&mut shell, late, "[[Quay.canvas]]\n");
    for (key, name, kept) in [
        ("ctrl-z", "Low water", true),
        ("ctrl-shift-z", "Quay", false),
    ] {
        shell.press(key);
        assert_eq!(read(&mut shell, plan), links(name) + "Wind.\n", "{key}");
        assert_eq!(read(&mut shell, second), tide(name), "{key}");
        assert_eq!(read(&mut shell, late), "[[Quay.canvas]]\n", "{key}");
        let said = "Kept Notes/Late.md: It still links to Quay.canvas.";
        assert_eq!(shell.has_text(|words| words.contains(said)), kept, "{key}");
        shell.capture(&format!("world-canvas__links-{key}__1920x1080"));
    }
    // With a second canvas of this name, a link needs the folder, or stands in the same folder.
    write(&mut shell, "Handouts/Quay.canvas", &original);
    rename(&mut shell, "Quay", "Ebb");
    let bare = |words: String| words.replace("[[Ebb.canvas", "[[Quay.canvas");
    let now = bare(links("Ebb")) + "Wind.\n";
    assert_eq!(read(&mut shell, plan), now);
    assert_eq!(read(&mut shell, second), tide("Ebb"));
    for file in [late, plan] {
        let why = "Another folder has a Quay.canvas too, so a link without a folder stays.";
        shell.expect_contains(&format!("Kept {file}: {why}"));
    }
    shell.capture("world-canvas__links-same-name__1920x1080");
    // The warning is about this canvas. It goes and comes back with it.
    shell.choose_menu("More actions for Ebb", "Remove canvas");
    assert!(!shell.has_text(|words| words.contains("Kept Notes/")));
    shell.press("ctrl-z");
    shell.expect_contains(&format!("Kept {late}: "));
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, plan), links("Quay") + "Wind.\n");
    assert_eq!(read(&mut shell, second), tide("Quay"));
    // Unsaved words on another canvas stop the rename: the file has a link, or the words have it.
    for (words, outside) in [
        ("Rain", tide("Quay") + "\n"),
        ("At [[Quay.canvas]]", tide("Neap")),
    ] {
        shell.click("Tide");
        pick_card(&mut shell, "By");
        shell.press("escape");
        shell.type_text(words);
        write(&mut shell, second, &outside);
        shell.focus_window_again();
        shell.click("Keep draft");
        shell.click("Quay");
        rename(&mut shell, "Quay", "Low water");
        let why = format!("{second} has unsaved words. Save or discard them first.");
        shell.expect_contains(&why);
        assert_eq!(read(&mut shell, "Canvases/Quay.canvas"), original);
        assert_eq!(read(&mut shell, second), outside);
        shell.press("escape");
    }
}

#[test]
fn a_link_opens_its_canvas() {
    let mut shell = world("world-canvas-link", 1200., 800.);
    let text = "[[High water.canvas|The flood]]\n\n[[Low water.canvas|the ebb]]\n";
    let path = "NPCs/Linker.md";
    let from = shell.flat_note(path, "splat_type: npc", text);
    shell.open_note(from);
    let lost = |shell: &mut Shell| {
        let index = shell.read_app(|app| app.lookup.index()).unwrap();
        matches!(
            index.note_link("High water.canvas", None),
            Destination::Nothing { .. }
        )
    };
    let open = |shell: &mut Shell| shell.read(|root| root.pages.canvas.active.current.clone());
    assert!(lost(&mut shell), "no canvas has the name yet");
    shell.click("Canvases");
    shell.type_in("New canvas", "High water");
    shell.press("enter");
    assert_eq!(open(&mut shell).as_deref(), Some("High water"));
    for (words, canvas) in [("the ebb", "Low water"), ("The flood", "High water")] {
        shell.open_note(from);
        super::super::world::tests::press_link(&mut shell, words);
        shell.expect_unclipped(&format!("More actions for {canvas}"));
        assert_eq!(open(&mut shell).as_deref(), Some(canvas), "{words}");
    }
    shell.capture("world-canvas__opened-by-link__1200x800");
    // From one canvas to another, with no frame but those that the press asks for.
    for canvas in ["Low water", "High water"] {
        shell.update_unsettled(|root, _, cx| {
            let to = Destination::Canvas(canvas.into());
            root.app.world_page.asks.push(Ask::Open(to));
            cx.notify();
        });
        assert_eq!(open(&mut shell).as_deref(), Some(canvas));
    }
    // The canvas goes, and its link has no canvas again.
    shell.choose_menu("More actions for High water", "Remove canvas");
    shell.settle();
    assert!(lost(&mut shell), "the canvas is gone");
    shell.click_starting("Undo remove");
    shell.settle();
    assert!(!lost(&mut shell), "the canvas is back");

    // A rename changes a link in a typed note that Library has already read.
    let original = read(&mut shell, path);
    shell.click("Library");
    assert_eq!(shell.library_text(path), original);
    shell.click("World");
    shell.choose_menu("More actions for High water", "Rename canvas…");
    shell.replace_in("Canvas name", "Flood tide");
    shell.press("enter");
    let check = |shell: &mut Shell, target: &str, expected: &str| {
        assert_eq!(read(shell, path), expected);
        shell.expect_index();
        shell.click("Library");
        shell.read_app(|app| {
            let index = app.lookup.index().unwrap();
            let entry = &index.items[index.position(from).unwrap()].entry;
            assert!(entry.body.contains(target));
            let issues = app.library.loaded.as_ref().unwrap().issues(Some(&index));
            assert_eq!(
                issues.files, 0,
                "after linking to {target}: {:?}",
                issues.rows
            );
        });
        assert_eq!(shell.library_text(path), expected);
    };
    let renamed = original.replace("High water.canvas", "Flood tide.canvas");
    check(&mut shell, "Flood tide.canvas", &renamed);
    shell.click("id:library-search");
    shell.insert_text("Linker");
    let row = shell.target_starting("Linker · ");
    assert!(!row.contains("broken link"), "{row}");
    shell.capture("file-updates__canvas__1200x800");
    shell.click("World");
    write(&mut shell, path, &(renamed + "Wind.\n"));
    shell.press("ctrl-z");
    check(&mut shell, "High water.canvas", &(original + "Wind.\n"));
}

/// Each arrow with the ID of the held one, before and after a write of Splat.
/// Copy, cut, paste and Alt+drag, on one canvas and to another one that has a card of the same note.
#[test]
fn cards_go_to_another_canvas_through_the_clipboard() {
    let mut shell = world("canvas-clipboard", 1200., 800.);
    const OTHER: &str = "Canvases/Upstream.canvas";
    let mara = |id: &str, x: i32| {
        json!({"id":id,"type":"file","file":MARA,"splatNoteId":stable_id(MARA),
               "x":x,"y":60,"width":276,"height":280})
    };
    let words = json!({"id":"tide","type":"text","text":"Low tide","color":"2","x":420,"y":100,
                       "width":160,"height":80,"plugin":{"slot":7}});
    let from = json!({
        "nodes": [
            {"id":"bank","type":"group","label":"West bank","x":400,"y":40,"width":220,"height":180},
            mara("mara", 0), words,
        ],
        "edges": [{"id":"asks","fromNode":"mara","toNode":"tide","label":"Asks","color":"4","plugin":1}],
    });
    let to = json!({
        "nodes": [mara("old", 0), {"id":"gate","type":"text","text":"Gate","x":0,"y":420,"width":200,"height":80}],
        "edges": [], "other": 1,
    });
    let (from, to) = (from.to_string(), to.to_string());
    write(&mut shell, BOARD, &from);
    write(&mut shell, OTHER, &to);
    shell.choose_menu("More actions for Low water", "Reload canvases");
    let doc = |shell: &mut Shell, file: &str| -> serde_json::Value {
        serde_json::from_str(&read(shell, file)).unwrap()
    };
    let shift = gpui::Modifiers::shift();
    let tide = "Canvas item Low tide";
    let copy_both = |shell: &mut Shell| {
        shell.click("Low water");
        shell.click("Card Mara Venn");
        let at = shell.expect_unclipped(tide).center();
        shell.click_at_with(at, shift);
        shell.press("ctrl-c");
    };
    copy_both(&mut shell);
    assert_eq!(read(&mut shell, BOARD), from, "a copy writes nothing");
    shell.expect_clipboard("Mara Venn\n\nLow tide", "words for a text field");
    let cards = shell.inspect(|cx| cx.read_from_clipboard().unwrap().metadata().cloned());
    let cards = cards.unwrap();
    let clip: serde_json::Value = serde_json::from_str(&cards).unwrap();
    let source: serde_json::Value = serde_json::from_str(&from).unwrap();
    assert_eq!(
        clip["nodes"],
        json!([source["nodes"][1], source["nodes"][2]])
    );
    assert_eq!(clip["edges"], source["edges"]);

    // The tab has the keyboard. The note has a card there, so the arrow goes to that card.
    shell.click("Upstream");
    shell.press("ctrl-v");
    shell.expect_contains("Pasted card. Mara Venn is already on this canvas.");
    shell.capture("world-canvas-clipboard__pasted__1200x800");
    let after = doc(&mut shell, OTHER);
    assert_eq!(after["nodes"].as_array().unwrap().len(), 3);
    let mut expected = source["nodes"][2].clone();
    for field in ["id", "x", "y"] {
        expected[field] = after["nodes"][2][field].clone();
    }
    assert_eq!(after["nodes"][2], expected, "every field of the first card");
    assert_ne!(after["nodes"][2]["id"], "tide");
    let mut arrow = source["edges"][0].clone();
    arrow["id"] = after["edges"][0]["id"].clone();
    (arrow["fromNode"], arrow["toNode"]) = (json!("old"), after["nodes"][2]["id"].clone());
    assert_eq!(after["edges"], json!([arrow]));
    assert_eq!(after["other"], 1);
    assert_eq!(
        selected(&mut shell).as_deref(),
        after["nodes"][2]["id"].as_str()
    );
    shell.expect_focus(tide);
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, OTHER), to, "one Undo");
    assert_eq!(read(&mut shell, BOARD), from);

    // At the pointer when no card is there, else beside the others.
    shell.click("Low water");
    shell.click(tide);
    shell.press("ctrl-c");
    shell.click("Upstream");
    let free = shell.expect_unclipped("Canvas area").center() + point(px(60.), px(40.));
    let gate = shell.expect_unclipped("Canvas item Gate");
    for (at, exact) in [(free, true), (gate.center(), false)] {
        hover(&mut shell, at);
        shell.press("ctrl-v");
        let card = shell.expect_unclipped(tide);
        let near = (card.origin - at).magnitude() <= 5.;
        assert_eq!(near, exact, "{card:?} at {at:?}");
        assert!(
            !card.intersects(&gate)
                && !card.intersects(&shell.expect_unclipped("Canvas card Mara Venn"))
        );
        shell.press("ctrl-z");
        assert_eq!(read(&mut shell, OTHER), to);
    }
    shell.press("escape");
    shell.button_at(free, gpui::MouseButton::Right, Default::default());
    shell.click(Query::menu("Paste"));
    assert!((shell.expect_unclipped(tide).origin - free).magnitude() <= 5.);
    let at_pointer = read(&mut shell, OTHER);
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, OTHER), to);
    let changed = to.replace("Gate", "Bridge");
    // An outside revision hides the original step only after Splat has read it.
    for poll in [false, true] {
        shell.update_and_notify(|root| root.pages.canvas.follow.hold());
        write(&mut shell, OTHER, &changed);
        shell.press("ctrl-shift-z");
        assert_eq!(read(&mut shell, OTHER), changed);
        shell.read(|root| {
            let copies = root
                .pages
                .canvas
                .active
                .acts
                .copies()
                .map(|(_, _, text, _)| &**text);
            assert_eq!(
                copies.collect::<Vec<_>>(),
                ["Low tide"],
                "menu paste keeps the whole card"
            );
        });
        if poll {
            shell.update_and_notify(|root| root.pages.canvas.follow.go_to_its_wake());
            shell.expect_target("Canvas item Bridge", "the poll read Upstream");
            shell.update_and_notify(|root| root.pages.canvas.follow.hold());
        }
        write(&mut shell, OTHER, &to);
        shell.press("ctrl-shift-z");
        if poll {
            shell.expect_contains("Press again to redo.");
            assert_eq!(read(&mut shell, OTHER), to);
            shell.press("ctrl-shift-z");
        }
        assert_eq!(read(&mut shell, OTHER), at_pointer);
        shell.press("ctrl-z");
        assert_eq!(read(&mut shell, OTHER), to);
    }

    // JSON Canvas text from another app makes cards too.
    shell.press("escape");
    shell.clip(cards);
    shell.press("ctrl-v");
    assert_eq!(doc(&mut shell, OTHER)["nodes"].as_array().unwrap().len(), 3);
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, OTHER), to);

    // The note is here already: its card is chosen, and nothing is written.
    shell.click("Low water");
    shell.click("Card Mara Venn");
    shell.press("ctrl-c");
    shell.click("Upstream");
    shell.press("ctrl-v");
    shell.expect_contains("Mara Venn is already on this canvas.");
    assert_eq!(selected(&mut shell).as_deref(), Some("old"));
    assert_eq!(read(&mut shell, OTHER), to);

    // A cut of a group takes the cards that move with it.
    shell.click("Low water");
    let name = shell.text_bounds(|text| text == "West bank").unwrap();
    shell.click_at(name.center());
    shell.press("ctrl-x");
    shell.expect_contains("Cut “West bank” and 1 card in it and 1 arrow.");
    let rest = doc(&mut shell, BOARD);
    assert_eq!(rest["nodes"], json!([source["nodes"][1]]));
    shell.click("Upstream");
    hover(&mut shell, free);
    shell.press("ctrl-v");
    let after = doc(&mut shell, OTHER);
    let at = |n: usize, axis: &str| after["nodes"][n][axis].as_i64().unwrap();
    assert_eq!(
        (
            after["nodes"][2]["label"].clone(),
            after["nodes"][3]["text"].clone()
        ),
        (json!("West bank"), json!("Low tide"))
    );
    assert_eq!((at(3, "x") - at(2, "x"), at(3, "y") - at(2, "y")), (20, 60));
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, OTHER), to);
    shell.click("Low water");
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, BOARD), from, "Undo of the cut");

    // A text field gets the words of the card.
    shell.click(tide);
    shell.press("ctrl-c enter ctrl-end");
    shell.type_text(" and ");
    shell.press("ctrl-v escape");
    assert_eq!(
        doc(&mut shell, BOARD)["nodes"][2]["text"],
        "Low tide and Low tide"
    );
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, BOARD), from);

    // A cut takes the words that the DM just typed.
    shell.click(tide);
    shell.press("enter ctrl-end");
    shell.type_text(" now");
    let name = shell.text_bounds(|text| text == "West bank").unwrap();
    shell.button_at(name.center(), gpui::MouseButton::Right, Default::default());
    shell.click(Query::menu("Cut group"));
    let clip = shell.clipboard_text().unwrap();
    assert!(clip.contains("Low tide now"), "{clip}");
    assert_eq!(doc(&mut shell, BOARD)["nodes"].as_array().unwrap().len(), 1);
    shell.press("ctrl-z");
    assert_eq!(doc(&mut shell, BOARD)["nodes"][2]["text"], "Low tide now");
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, BOARD), from);

    // One press is one paste, also when X11 sends the key again.
    shell.click(tide);
    shell.press("ctrl-c");
    shell.key_down("ctrl-v");
    shell.key_down("ctrl-v");
    shell.key_up("ctrl-v");
    assert_eq!(doc(&mut shell, BOARD)["nodes"].as_array().unwrap().len(), 4);
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, BOARD), from);

    // The menu has both actions. JSON that is no canvas stays text.
    shell.click("Low water");
    shell.right_click(tide);
    shell.capture("world-canvas-clipboard__menu__1200x800");
    shell.click(Query::menu("Cut card"));
    assert_eq!(doc(&mut shell, BOARD)["nodes"].as_array().unwrap().len(), 2);
    shell.press("ctrl-z");
    shell.press("escape");
    shell.clip(r#"{"nodes": 7}"#.to_owned());
    shell.press("ctrl-v escape");
    assert_eq!(
        board(&mut shell).cards().last().unwrap().caption(),
        r#"{"nodes": 7}"#
    );
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, BOARD), from);

    // Alt leaves the card in place and drops a copy. A note has no copy.
    let alt = gpui::Modifiers {
        alt: true,
        control: true,
        ..Default::default()
    };
    for (card, by) in [
        (tide, point(px(-20.), px(260.))),
        ("Card Mara Venn", point(px(40.), px(320.))),
    ] {
        let before = shell.expect_unclipped(card);
        let start = before.center();
        shell.mouse(MouseInput::Down, start, Default::default());
        shell.mouse(MouseInput::Move, start + by * 0.5, alt);
        shell.mouse(MouseInput::Move, start + by, alt);
        assert_eq!(shell.expect_unclipped(card), before, "the card stays");
        let landing = shell.expect_unclipped("Selection preview");
        if card == tide {
            assert!((landing.origin - before.origin - by).magnitude() <= 3.);
            shell.capture("world-canvas-clipboard__alt-drag__1200x800");
        }
        shell.mouse(MouseInput::Up, start + by, alt);
        let nodes = doc(&mut shell, BOARD)["nodes"].clone();
        if card == tide {
            let mut copy = source["nodes"][2].clone();
            copy["id"] = nodes[3]["id"].clone();
            (copy["x"], copy["y"]) = (json!(400), json!(360));
            assert_eq!(nodes[3], copy);
            assert_eq!(nodes[2], source["nodes"][2]);
            shell.press("ctrl-z");
        } else {
            shell.expect_contains("Duplicate only the other cards.");
        }
        assert_eq!(read(&mut shell, BOARD), from);
    }

    // Paste keeps the visible note as the lead, even when the clipboard starts
    // with one off screen. With both visible, clipboard order breaks the tie.
    let mut reach = mara("reach", 3000);
    reach["file"] = json!(REACH);
    reach["splatNoteId"] = json!(stable_id(REACH));
    let here = json!({"nodes": [mara("old", 0), reach], "edges": []}).to_string();
    write(&mut shell, OTHER, &here);
    shell.click("Upstream");
    pick_card(&mut shell, "Mara Venn");
    shell.expect_unclipped("Card Mara Venn");
    shell.expect_no_target("Card Fallow Reach", "the first clipboard note is offscreen");
    let mut clip = serde_json::from_str::<serde_json::Value>(&here).unwrap();
    clip["nodes"].as_array_mut().unwrap().reverse();
    shell.clip(clip.to_string());
    for (lead, title) in [("old", "Card Mara Venn"), ("reach", "Card Fallow Reach")] {
        if lead == "reach" {
            shell.click("Fit");
            shell.expect_unclipped("Card Mara Venn");
            shell.expect_unclipped("Card Fallow Reach");
        }
        for _ in 0..8 {
            shell.press("ctrl-v");
            assert_eq!(selected(&mut shell).as_deref(), Some(lead));
            shell.expect_focus(title);
            shell.expect_unclipped("Remove 2 cards");
            assert_eq!(read(&mut shell, OTHER), here);
        }
    }
    write(&mut shell, OTHER, &to);

    // After a campaign switch neither the cut history nor the clipboard
    // can return these words once the DM copies something else.
    copy_both(&mut shell);
    shell.press("ctrl-x");
    assert_eq!(doc(&mut shell, BOARD)["nodes"], json!([source["nodes"][0]]));
    let first = shell.campaign();
    shell.show_page(crate::Page::Timeline);
    let other = shell.read_app(|app| {
        app.campaigns
            .all()
            .iter()
            .find(|c| c.id != first.id)
            .unwrap()
            .id
    });
    shell.update_and_notify(|root| root.app.campaigns.choose(Some(other)));
    assert_eq!(shell.campaign().id, other);
    low_water(&mut shell);
    write(&mut shell, BOARD, &to);
    shell.click_through(&["World", "Canvases", "Low water"]);
    let before = read(&mut shell, BOARD);
    assert_eq!(before, to);
    shell.press("ctrl-v");
    let pasted = read(&mut shell, BOARD);
    assert!(pasted.contains("Low tide") && pasted.contains("Asks"));
    shell.click("Card Mara Venn");
    shell.press("ctrl-c");
    shell.expect_clipboard("Mara Venn", "the clipboard lost the text and arrow");
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, BOARD), before);
    write_unseen(&mut shell, &changed);
    shell.press("ctrl-shift-z");
    shell.expect_contains("Try Redo again");
    assert_eq!(read(&mut shell, BOARD), changed);
    shell.click("Dismiss this message");
    shell.show_page(crate::Page::Timeline);
    shell.click("Recent actions");
    shell.click_starting("Copy text · Redo failed · ");
    shell.expect_clipboard("Low tide\n\nAsks", "the pasted words survive the refusal");
    write(&mut shell, BOARD, &before);
    shell.press("ctrl-shift-z");
    shell.expect_contains("Press again to redo.");
    assert_eq!(read(&mut shell, BOARD), before);
    shell.press("ctrl-shift-z");
    assert_eq!(
        read(&mut shell, BOARD),
        pasted,
        "retry restores the exact paste"
    );
    assert_eq!(fs::read_to_string(first.path.join(OTHER)).unwrap(), to);
}

#[test]
fn held_arrows_follow_only_their_own_arrow() {
    use super::{Ends, Field, Form, SavedWords, Selected, Selection, Tab};
    let root = tempfile::tempdir().unwrap();
    let mut file = Board::create((uuid::Uuid::nil(), root.path()), "Ferry").unwrap();
    let path = root.path().join("Canvases/Ferry.canvas");
    let nodes = ["a", "b", "c"].map(|id| json!({"id": id, "type": "text", "text": id, "x": 0, "y": 0, "width": 90, "height": 60}));
    let (same, turned, other) = (Some(("a", "b")), Some(("b", "a")), Some(("a", "c")));
    let show = |board: &mut Board, arrow: Option<(&str, &str)>| {
        let edges = arrow.map(|(from, to)| json!({"id": "e", "fromNode": from, "toNode": to}));
        let edges: Vec<_> = edges.into_iter().collect();
        outside::write(&path, json!({"nodes": nodes, "edges": edges}).to_string()).unwrap();
        board.refresh().unwrap();
    };
    // Before, after, the ends that stay held, and whether they are those of the arrow.
    let kept = ("a", "b");
    for (before, after, ends, joined) in [
        (same, same, kept, true),
        (same, turned, ("b", "a"), true),
        (same, other, ("a", "c"), true),
        (same, None, kept, false),
        (turned, same, kept, true),
        (turned, turned, ("b", "a"), true),
        (turned, other, ("a", "c"), true),
        (turned, None, kept, false),
        (other, same, kept, false),
        (other, turned, kept, false),
        (other, other, kept, false),
        (other, None, kept, false),
        (None, same, kept, true),
        (None, turned, kept, true),
        (None, other, kept, false),
        (None, None, kept, false),
    ] {
        show(&mut file, before);
        let mut tab = Tab::new(Board::open((uuid::Uuid::nil(), root.path()), "Ferry").unwrap());
        let held = Ends {
            from: "a".into(),
            to: "b".into(),
            lost: false,
        };
        tab.selection = Some(Selection {
            id: "e".into(),
            mode: Selected::Arrow(held.clone()),
        });
        tab.labels.push(Form {
            field: Field::Arrow {
                ends: held,
                edge: String::from("e").into(),
            },
            words: "Late".into(),
            was: SavedWords::Opened(String::new()),
            focus: false,
            name_error: None,
        });
        tab.follow_arrows(|board| show(board, after));
        let Some(Selection {
            mode: Selected::Arrow(selected),
            ..
        }) = &tab.selection
        else {
            panic!("the selection stays");
        };
        let (label, _) = tab.labels[0].field.arrow().unwrap();
        for now in [selected, label] {
            assert_eq!((&*now.from, &*now.to), ends, "{before:?} {after:?}");
            assert_eq!(
                now.edge(&tab.board, "e").is_some(),
                joined,
                "{before:?} {after:?}"
            );
        }
    }
}

#[test]
fn an_arrow_label_is_never_written_over_an_outside_change() {
    let mut shell = world("world-canvas-labels", 1200., 800.);
    let original = read(&mut shell, BOARD);
    let edit = "Mara Venn → Fallow Reach, Goes home?";
    let first = shell.campaign().id;
    let all = shell.read_app(|app| app.campaigns.all().to_vec());
    let second = all.iter().find(|campaign| campaign.id != first).unwrap().id;
    for leave in ["Undo rename", "campaign", "reload"] {
        for changed in [false, true] {
            if leave == "Undo rename" {
                shell.choose_menu("More actions for Low water", "Rename canvas…");
                shell.replace_in("Canvas name", "High water");
                shell.press("enter");
            }
            shell.click_through(&[edit, "Edit label"]);
            let words = format!("At dawn · {leave}");
            if changed {
                shell.replace_in("Arrow label (optional)", &words);
            }
            match leave {
                "Undo rename" => shell.click_starting("Undo rename"),
                "campaign" => {
                    for id in [second, first] {
                        shell.update_and_notify(|root| root.app.campaigns.choose(Some(id)));
                        shell.click_through(&["World", "Canvases"]);
                    }
                }
                _ => {
                    shell.press("escape");
                    move_board(&mut shell, "Low water", "Away");
                    shell.choose_menu("More actions for Low water", "Reload canvases");
                    shell.expect_no_target("Resume label", "another file");
                    move_board(&mut shell, "Away", "Low water");
                    shell.choose_menu("More actions for Away", "Reload canvases");
                }
            }
            shell.expect_unclipped("More actions for Low water");
            let kept = changed && leave != "reload";
            assert_eq!(shell.has_target("Resume label"), kept, "{leave}");
            if kept {
                // A rename of the note writes each canvas, so it waits for the label, also for one
                // that is empty now.
                let waits = format!("{BOARD} has unsaved words. Save or discard them first.");
                for left in [&*words, ""] {
                    let refused = shell.update(|root, _, _| {
                        let mut labels = root.pages.canvas.label_uses();
                        assert_eq!(labels.next().unwrap().words, format!("Goes home?\n{left}"));
                        drop(labels);
                        rename_mara(root)
                    });
                    assert_eq!(refused.as_ref(), Some(&waits), "{left}");
                    shell.click("Resume label");
                    if !left.is_empty() {
                        shell.press("ctrl-a ctrl-c");
                        shell.expect_clipboard(left, leave);
                        shell.press("backspace escape");
                    }
                }
                shell.click("Cancel");
            }
            assert_eq!(read(&mut shell, BOARD), original);
        }
    }
    // A copy has the same arrow IDs. Reusing its name must not join the drafts.
    for reuse in ["new", "outside", "rename", "rename with draft"] {
        let copy = "Canvases/High water.canvas";
        write(&mut shell, copy, &original);
        shell.choose_menu("More actions for Low water", "Reload canvases");
        shell.click_through(&["High water", edit, "Edit label"]);
        shell.replace_in("Arrow label (optional)", "At sunrise");
        shell.press("escape");
        shell.choose_menu("More actions for High water", "Remove canvas");
        if reuse == "new" {
            shell.click_starting("Undo remove");
            shell.click("Resume label");
            shell.press("ctrl-a ctrl-c");
            shell.expect_clipboard("At sunrise", "Undo restores the removed board's label");
            shell.press("escape");
            shell.choose_menu("More actions for High water", "Remove canvas");
            shell.type_in("New canvas", "High water");
            shell.press("enter");
            shell.expect_no_target("Resume label", "a new canvas has no labels");
            shell.click_starting("Undo create");
            shell.press("ctrl-z");
            shell.click("Resume label");
            shell.press("ctrl-a ctrl-c");
            shell.expect_clipboard("At sunrise", "the old canvas keeps its own label");
            shell.press("escape ctrl-shift-z");
            assert!(!shell.campaign().path.join(copy).exists());
            continue;
        }
        if reuse == "outside" {
            move_board(&mut shell, "Low water", "High water");
            shell.choose_menu("More actions for Low water", "Reload canvases");
            shell.expect_no_target("Resume label", "a different file took the name");
            shell.click_through(&[edit, "Edit label"]);
            shell.press("ctrl-a ctrl-c");
            shell.expect_clipboard("Goes home?", "the copy has its own label");
            shell.press("escape");
            move_board(&mut shell, "High water", "Low water");
            shell.choose_menu("More actions for High water", "Reload canvases");
            continue;
        }
        let draft = (reuse == "rename with draft").then_some("At dusk");
        if let Some(words) = draft {
            shell.click_through(&[edit, "Edit label"]);
            shell.replace_in("Arrow label (optional)", words);
            shell.press("escape");
        }
        shell.choose_menu("More actions for Low water", "Rename canvas…");
        shell.replace_in("Canvas name", "High water");
        shell.press("enter");
        for file in [copy, BOARD] {
            if file == BOARD {
                shell.click_starting("Undo rename");
            }
            assert_eq!(read(&mut shell, file), original);
            assert_eq!(shell.has_target("Resume label"), draft.is_some(), "{file}");
            shell.click_through(&[edit, "Edit label"]);
            shell.clip("other".to_owned());
            shell.press("ctrl-a ctrl-c");
            shell.expect_clipboard(draft.unwrap_or("Goes home?"), file);
            shell.press("escape");
        }
        if draft.is_some() {
            shell.click_through(&["Resume label", "Cancel"]);
        }
        shell.expect_no_target("Resume label", "the removed copy left no label");
    }
    Board::create(shell.campaign().place(), "Boats").unwrap();
    shell.choose_menu("More actions for Low water", "Reload canvases");
    // Leave a resumed label by each route. Only explicit Cancel discards it.
    let ends: [fn(&mut Shell); 5] = [
        |shell| shell.press("escape"),
        |shell| shell.click_through(&["Boats", "Low water"]),
        |shell| shell.click("Card Mara Venn"),
        |shell| {
            let card = shell.expect_unclipped("Card Mara Venn").origin;
            shell.click_at(card + point(px(284.), px(0.)));
        },
        |shell| shell.click_through(&["Party", "World"]),
    ];
    for (i, end) in ends.into_iter().enumerate() {
        shell.click_through(&[edit, "Edit label"]);
        let words = format!("Went home · {i}");
        shell.replace_in("Arrow label (optional)", &words);
        shell.press("escape");
        shell.click("Resume label");
        end(&mut shell);
        shell.expect_no_target("Save label", "the form ends");
        shell.click_through(&[edit, "Edit label"]);
        shell.press("ctrl-a ctrl-c");
        shell.expect_clipboard(&words, "the arrow keeps its own words");
        shell.click("Cancel");
        shell.expect_no_target("Resume label", "Cancel discards the label");
        assert_eq!(read(&mut shell, BOARD), original);
    }
    for key in ["escape", "tab tab escape", "shift-escape"] {
        shell.click_through(&[edit, "Edit label"]);
        let words = format!("In the morning · {key}");
        shell.replace_in("Arrow label (optional)", &words);
        shell.press(key);
        shell.expect_unclipped("Resume label");
        shell.click_through(&[edit, "Edit label"]);
        shell.press("ctrl-a ctrl-c");
        shell.expect_clipboard(&words, key);
        shell.click("Cancel");
        assert_eq!(read(&mut shell, BOARD), original);
    }
    // Two unfinished labels, one for an existing arrow and one for a new arrow.
    shell.click_through(&[edit, "Edit label"]);
    shell.replace_in("Arrow label (optional)", "At sunrise");
    shell.press("escape");
    shell.click_through(&["Card Mara Venn", "Draw arrow", "Card Fallow Reach"]);
    shell.insert_text("At dusk");
    shell.press("escape");
    for (open, words) in [
        (&[edit, "Edit label"][..], "At sunrise"),
        (&["Resume label"][..], "At dusk"),
    ] {
        shell.click_through(open);
        shell.press("ctrl-a ctrl-c");
        shell.expect_clipboard(words, "two arrows with the same ends");
        shell.click("Cancel");
    }
    shell.expect_no_target("Resume label", "both labels were cancelled");
    // The label changes outside while the DM types: Save shows it and keeps the DM's words.
    shell.click_through(&[edit, "Edit label"]);
    shell.replace_in("Arrow label (optional)", "Went home");
    let outside = original.replace("Goes home?", "Paid in full");
    write(&mut shell, BOARD, &outside);
    shell.press("enter");
    assert_eq!(read(&mut shell, BOARD), outside);
    shell.expect_contains("Paid in full");
    shell.capture("world-canvas__label-conflict__1200x800");
    shell.expect_unclipped("Replace label");
    shell.replace_in("Arrow label (optional)", "Went home early");
    shell.expect_contains("The label changed to “Paid in full”");
    shell.expect_unclipped("Replace label");
    let newer = outside.replace("Paid in full", "Payment due");
    write(&mut shell, BOARD, &newer);
    shell.press("enter");
    assert_eq!(read(&mut shell, BOARD), newer);
    shell.expect_contains("The label changed to “Payment due”");
    shell.replace_in("Arrow label (optional)", "Went home");
    write(&mut shell, BOARD, &outside);
    shell.press("enter");
    assert_eq!(read(&mut shell, BOARD), outside);
    shell.expect_contains("The label changed to “Paid in full”");
    shell.press("enter");
    let saved = board(&mut shell);
    let edge = saved.edge("trip").unwrap();
    let ends = (&*edge.from, &*edge.to, &*edge.label);
    assert_eq!(ends, ("mara", "reach", "Went home"));
    shell.expect_contains("Changed arrow label “Mara Venn → Fallow Reach, Went home”.");
    shell.click("Undo change to arrow label “Mara Venn → Fallow Reach, Went home”");
    assert_eq!(read(&mut shell, BOARD), outside);
    // Reusing an id with a different end must not arm Delete on that connection.
    shell.click_through(&["Mara Venn → Fallow Reach, Paid in full", "Edit label"]);
    let changed = outside.replace("\"toNode\":\"reach\"", "\"toNode\":\"quay\"");
    write(&mut shell, BOARD, &changed);
    shell.focus_window_again();
    shell.expect_contains("The arrow is no longer on this canvas.");
    shell.press("escape delete");
    assert_eq!(read(&mut shell, BOARD), changed);
    // Nor does it get the unfinished words of the first arrow when Splat moves it to the same cards.
    write(&mut shell, BOARD, &outside);
    shell.focus_window_again();
    shell.click_through(&["Mara Venn → Fallow Reach, Paid in full", "Edit label"]);
    shell.replace_in("Arrow label (optional)", "Too early");
    shell.press("escape");
    write(&mut shell, BOARD, &changed);
    shell.focus_window_again();
    shell.click("Mara Venn → Old quay, Paid in full");
    let from = shell
        .expect_unclipped("Move the end of Mara Venn → Old quay")
        .center();
    let reach = shell.expect_unclipped("Canvas card Fallow Reach");
    shell.drag(from, point(reach.center().x, reach.bottom() - px(12.)));
    assert_eq!(board(&mut shell).edge("trip").unwrap().to, "reach");
    for step in ["", "ctrl-z"] {
        shell.press(step);
        shell.click("Resume label");
        shell.expect_contains("The arrow is no longer on this canvas.");
        shell.press("escape");
    }
    assert_eq!(read(&mut shell, BOARD), changed);
    shell.click_through(&["Resume label", "Cancel"]);
    write(&mut shell, BOARD, &outside);
    shell.focus_window_again();
    // An Undo from another canvas moves the arrow of the file it checks. The words belong to the
    // arrow of a version that was there in between.
    shell.click("Mara Venn → Fallow Reach, Paid in full");
    let from = shell
        .expect_unclipped("Move the end of Mara Venn → Fallow Reach")
        .center();
    let quay = shell.expect_unclipped("Canvas card Old quay");
    shell.drag(from, point(quay.left() + px(12.), quay.center().y));
    let moved = read(&mut shell, BOARD);
    assert_eq!(board(&mut shell).edge("trip").unwrap().to, "quay");
    let between = moved.replace("\"toNode\":\"quay\"", "\"toNode\":\"guild\"");
    assert_ne!(between, moved);
    write(&mut shell, BOARD, &between);
    shell.focus_window_again();
    shell.click_through(&["Mara Venn → Iron Factors, Paid in full", "Edit label"]);
    shell.replace_in("Arrow label (optional)", "Wrong arrow");
    shell.press("escape");
    shell.click("Boats");
    write(&mut shell, BOARD, &moved);
    shell.press("ctrl-z ctrl-z");
    assert_eq!(read(&mut shell, BOARD), outside);
    shell.click("Resume label");
    shell.expect_contains("The arrow is no longer on this canvas.");
    shell.click("Cancel");
    // The arrow goes away outside.
    shell.click_through(&["Mara Venn → Fallow Reach, Paid in full", "Edit label"]);
    shell.replace_in("Arrow label (optional)", "Late");
    let gone = outside.replace("\"trip\"", "\"trip-2\"");
    write(&mut shell, BOARD, &gone);
    shell.focus_window_again();
    shell.expect_contains("The arrow is no longer on this canvas.");
    write(&mut shell, BOARD, &outside);
    shell.focus_window_again();
    assert!(!shell.has_text(|words| words.contains("no longer on this canvas")));
    write(&mut shell, BOARD, &gone);
    shell.focus_window_again();
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard("Late", "the label survives a refresh");
    shell.press("escape");
    shell.clip("other".to_owned());
    shell.click("Resume label");
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard("Late", "the missing arrow keeps its words");
    shell.press("enter");
    shell.expect_contains("The arrow is no longer on this canvas.");
    shell.expect_target("Save label", "the DM's words stay in the form");
    assert_eq!(read(&mut shell, BOARD), gone);
    // A label with the name of a note is no link, so a rename does not wait for it.
    let card = |id: &str, file: &str, x: i32| json!({"id": id, "type": "file", "file": file, "x": x, "y": 0, "width": 276, "height": 280});
    let cards = [
        card("reach", REACH, 0),
        card("quay", "Notes/Old quay.md", 312),
    ];
    let edge = json!({"id": "trip", "fromNode": "reach", "toNode": "quay"});
    let quiet = json!({"nodes": cards, "edges": [edge]}).to_string();
    write(&mut shell, BOARD, &quiet);
    shell.click("Cancel");
    shell.focus_window_again();
    shell.click_through(&["Fallow Reach → Old quay", "Edit label"]);
    shell.replace_in("Arrow label (optional)", "Mara Venn");
    shell.press("escape");
    shell.expect_target("Resume label", "the label is not saved");
    assert_eq!(shell.update(|root, _, _| rename_mara(root)), None);
    assert_eq!(read(&mut shell, BOARD), quiet);
    let named = format!("Kept {BOARD}: An unsaved arrow label still says Mara Venn.");
    let warned = shell.read_app(|app| {
        let mut acts = app.world_page.files.acts.newest_first();
        acts.any(|act| act.words.contains(&named))
    });
    assert!(warned, "the result of the rename names the canvas");
}

#[test]
fn an_outside_change_of_the_canvas_shows() {
    let mut shell = world("world-canvas-refresh", 960., 640.);
    let original = read(&mut shell, BOARD);
    let other = original.replace("Goes home?", "Safe passage");
    shell.click("Card Mara Venn");
    let dot = shell
        .expect_unclipped("Drag from right of Mara Venn")
        .center();
    let reach = shell.expect_unclipped("Card Fallow Reach").center();
    shell.hold_and_move(dot, reach);
    write(&mut shell, BOARD, &other);
    shell.release(reach);
    shell.expect_contains("Draw the arrow again.");
    shell.expect_target(
        "Mara Venn → Fallow Reach, Safe passage",
        "the drop refreshes the board",
    );
    assert_eq!(read(&mut shell, BOARD), other);
    let gap = reach + point(px(0.), px(276.));
    shell.drag(dot, gap);
    shell.type_text("Signal fire");
    write(&mut shell, BOARD, &original);
    shell.click("Create note");
    shell.expect_contains("Low water.canvas changed. Draw the arrow again.");
    shell.expect_no_target("Create note", "the picker of a lost arrow closes");
    assert!(!shell.campaign().path.join("Notes/Signal fire.md").exists());
    assert_eq!(read(&mut shell, BOARD), original);
    shell.click("Card Fallow Reach");
    let actions = |shell: &mut Shell| {
        ["Draw arrow", "Remove from canvas"].map(|name| shell.expect_unclipped(name).left())
    };
    let before = actions(&mut shell);
    pan(&mut shell, 0., -60.);
    shell.expect_unclipped("Show selected card · Fallow Reach");
    assert_eq!(actions(&mut shell), before);
    pan(&mut shell, 0., 60.);
    shell.click("Card Mara Venn");
    let area = shell.expect_unclipped("Canvas area");
    pan(&mut shell, 0., -310.);
    shell.click_through(&["Draw arrow", "Show selected card · Mara Venn"]);
    let source = shell.expect_unclipped("Card Mara Venn");
    assert!(area.contains(&source.center()), "the source is in view");
    shell.press("escape");
    assert_eq!(read(&mut shell, BOARD), original);
    shell.click("Card Mara Venn");
    shell.press("right");
    let changed = read(&mut shell, BOARD).replace("Goes home?", "At sea");
    let reach = shell.expect_unclipped("Card Fallow Reach").center();
    shell.click_at_with(reach, gpui::Modifiers::shift());
    shell.expect_unclipped("Remove 2 cards");
    let end = reach + point(px(25.), px(50.));
    shell.hold_and_move(reach, end);
    assert_eq!(shell.expect_unclipped("Card Fallow Reach").center(), end);
    write(&mut shell, BOARD, &changed);
    shell.update_and_notify(|root| root.pages.canvas.follow.go_to_its_wake());
    shell.expect_target(
        "Mara Venn → Fallow Reach, At sea",
        "the check finds the change",
    );
    shell.expect_no_target("Undo move card", "the canvas changed on disk");
    shell.release(end);
    assert_eq!(read(&mut shell, BOARD), changed);
    shell.expect_contains("The canvas changed on disk. The cards stay where they were.");
    shell.click("Card Mara Venn");
    shell.choose_menu("More actions for Low water", "Rename canvas…");
    shell.replace_in("Canvas name", "Bad/name");
    shell.press("enter");
    let start = shell.expect_unclipped("Card Mara Venn").center();
    let end = start + point(px(30.), px(10.));
    shell.hold_and_move(start, end);
    write(&mut shell, BOARD, &original);
    shell.update_and_notify(|root| root.pages.canvas.follow.go_to_its_wake());
    shell.release(end);
    let refusal = shell
        .text_bounds(|s| s.contains("The canvas changed on disk"))
        .unwrap();
    assert!(refusal.top() >= shell.expect_unclipped("Canvas area").bottom());
    shell.expect_contains("/ cannot be in a name.");
    shell.replace_in("Canvas name", "Low tide");
    shell.expect_contains("The canvas changed on disk");
    assert_eq!(read(&mut shell, BOARD), original);
    shell.press("escape");
    shell.expect_no_target("Canvas name", "Escape closes the form");
    shell.expect_contains("The canvas changed on disk");
    shell.choose_menu("More actions for Low water", "Rename canvas…");
    shell.click("Cancel");
    write(&mut shell, BOARD, "{");
    shell.focus_window_again();
    shell.expect_contains("Cannot read");
    write(&mut shell, BOARD, r#"{"nodes":[]}"#);
    shell.focus_window_again();
    shell.expect_no_target("Card Mara Venn", "removed outside Splat");

    shell.choose_menu("More actions for Low water", "Remove canvas");
    shell.click_starting("Undo remove");
    write(&mut shell, BOARD, &original);
    shell.press("ctrl-shift-z");
    shell.expect_contains("Low water.canvas changed on disk");
    assert_eq!(
        read(&mut shell, BOARD),
        original,
        "Redo keeps the outside edit"
    );
    // The result of a move goes with its canvas, also when a new canvas takes the name.
    for outside in [false, true] {
        write(&mut shell, BOARD, &original);
        shell.focus_window_again();
        shell.click("Card Mara Venn");
        shell.press("shift-right");
        shell.expect_target("Undo move card", "the result of the move");
        if outside {
            move_board(&mut shell, "Low water", "../Away");
        } else {
            shell.choose_menu("More actions for Low water", "Remove canvas");
        }
        shell.type_in("New canvas", "Low water");
        shell.press("enter");
        let names = shell.read(|root| root.pages.canvas.names.clone());
        assert_eq!(names, ["Low water"], "outside: {outside}");
        let stale = shell.read(|root| {
            let canvas = &root.pages.canvas;
            let mut acts = canvas.active.acts.shown(canvas.shown_owners());
            acts.any(|act| act.words.starts_with("Moved "))
        });
        assert!(!stale, "outside: {outside}");
    }
}

#[test]
fn a_card_shows_whole_lines_and_takes_the_caret() {
    let mut shell = world("world-canvas-caret", 1200., 800.);
    let long = "\n## Crossing\n\nWait for the tide.\n".repeat(10);
    for (file, words) in [(MARA, "First line\nSecond line\n"), (REACH, &*long)] {
        let before = read(&mut shell, file);
        let (fields, _) = before.rsplit_once("---").unwrap();
        write(&mut shell, file, &format!("{fields}---\n\n{words}"));
    }
    shell.reload_index(None);
    let lines = |shell: &mut Shell| {
        let body = shell.expect_unclipped("Edit Fallow Reach");
        let mut rows = shell.texts();
        rows.retain(|(words, _)| words.starts_with("Crossing") || words.starts_with("Wait for"));
        let last = |(words, at): &(String, gpui::Bounds<_>)| {
            words.ends_with('…') && at.bottom() <= body.bottom()
        };
        assert!(rows.iter().any(last), "{body:?} {rows:?}");
        rows.len()
    };
    let full = lines(&mut shell);
    let mut outside = board(&mut shell);
    outside.connect("reach", "mara", "Lives here?").unwrap();
    outside.connect("reach", "vote", "Meets here?").unwrap();
    shell.choose_menu("More actions for Low water", "Reload canvases");
    shell.expect_unclipped("Fallow Reach → The council vote, Meets here?");
    shell.capture("world-canvas__excerpt-arrows__1200x800");
    assert_eq!(
        lines(&mut shell),
        full,
        "arrows leave all the prose visible"
    );
    let body = shell.expect_unclipped("Edit Mara Venn").origin;
    let word = body + point(px(1.), Type::Prose.line_px() * 1.5);
    shell.click_at(word);
    shell.click_at_count(word, 2);
    shell.insert_text("New ");
    shell.press("ctrl-s escape");
    let text = read(&mut shell, MARA);
    assert!(text.contains("First line\nNew Second line"), "{text}");
    // The lines of a card that is wider than a note break at the same words when it opens.
    let mut shell = world("world-canvas-wide-card", 1920., 1080.);
    let before = read(&mut shell, MARA);
    let (fields, _) = before.rsplit_once("---").unwrap();
    let words = "oak elm fir ash ".repeat(30);
    write(&mut shell, MARA, &format!("{fields}---\n\n{words}\n"));
    let card = json!({"id": "mara", "type": "file", "file": MARA, "splatNoteId": stable_id(MARA),
                      "x": 0, "y": 0, "width": 900, "height": 280});
    write(&mut shell, BOARD, &json!({"nodes": [card]}).to_string());
    shell.reload_index(None);
    shell.choose_menu("More actions for Low water", "Reload canvases");
    let body = shell.expect_unclipped("Edit Mara Venn");
    assert!(body.size.width > px(800.));
    shell.capture("world-canvas__wide-card-closed__1920x1080");
    for (x, line) in [(0.9, 0.5), (0.1, 1.5), (0.9, 1.5)] {
        let at = body.origin + point(body.size.width * x, Type::Prose.line_px() * line);
        shell.click_at(at);
        shell.click_at_count(at, 2);
        shell.insert_text("Q");
        shell.press("ctrl-s");
        let first = read(&mut shell, MARA);
        if line == 0.5 {
            shell.capture("world-canvas__wide-card-open__1920x1080");
        }
        shell.press("ctrl-z");
        shell.click_at(at);
        shell.insert_text("Q");
        shell.press("ctrl-s");
        assert_eq!(read(&mut shell, MARA), first, "a click on the same letter");
        shell.press("ctrl-z ctrl-s escape");
        // On the selected card the first press of the pair opens the note, and the second adds nothing.
        shell.click_at(at);
        shell.expect_no_target("Canvas note text", "the first click selects");
        shell.click_at(at);
        shell.expect_target("Canvas note text", "the second click edits");
        shell.click_at_count(at, 2);
        shell.insert_text("Q");
        shell.press("ctrl-s");
        assert_eq!(
            read(&mut shell, MARA),
            first,
            "a quick pair on the selected card"
        );
        shell.press("ctrl-z ctrl-s escape");
    }
}

#[test]
fn a_card_larger_than_the_pane_keeps_its_words_clear() {
    let views = crate::gui::harness::layouts("canvas-long-card", Seed::Campaign, |shell| {
        let line = "The ferryman watches the far bank. ".repeat(20);
        let words = format!("Ferry times\n{}", format!("{line}\n").repeat(116));
        let file = json!({"nodes": [
            {"id":"long","type":"text","text":words,"x":0,"y":0,"width":4200,"height":2600},
            {"id":"next","type":"text","text":"Next trip","x":4300,"y":0,"width":180,"height":120}
        ], "edges": []})
        .to_string();
        write(shell, BOARD, &file);
        shell.click_through(&["World", "Canvases"]);
        shell.click_starting("Actual size");
        pan(shell, -64., -100.);
        let at = shell.expect_unclipped("Canvas area").center();
        shell.click_at(at);
        shell.settle();
        assert_eq!(selected(shell).as_deref(), Some("long"));
        shell.capture_step("world-canvas__oversized");
        let area = shell
            .expect_unclipped("Canvas area")
            .inset(SCROLL_BAR_WIDTH);
        let words = shell.expect_bounds("Canvas text long", "the whole timetable");
        let bar = shell
            .expect_unclipped("Canvas actions")
            .dilate(HAIRLINE_WIDTH);
        let visible = words.intersect(&area);
        assert!(visible.contains(&at));
        shell.expect_unclipped("Draw arrow");
        shell.expect_unclipped("Remove from canvas");
        assert_eq!(read(shell, BOARD), file);
        (visible, bar)
    });
    let _ = views.map(|(words, bar)| {
        assert!(
            !bar.intersects(words),
            "the bar {bar:?} covers the timetable {words:?}"
        );
    });
    let width = views.map(|(words, _)| words.size.width);
    let height = views.map(|(words, _)| words.size.height);
    assert!(
        width.narrow < width.desktop && width.tall < width.full_4k,
        "longer lines: {width:?}"
    );
    assert!(
        height.minimum < height.narrow && height.desktop < height.tall,
        "more lines: {height:?}"
    );
}

#[test]
fn a_card_takes_the_height_of_its_words_and_scrolls_without_a_click() {
    let mut shell = world("world-canvas-card-size", 1200., 800.);
    let long = (1..=40).map(|n| format!("Tide {n} turned.\n\n"));
    let long = long.collect::<String>();
    let before = read(&mut shell, MARA);
    let (fields, _) = before.rsplit_once("---").unwrap();
    write(&mut shell, MARA, &format!("{fields}---\n\n{long}"));
    write(&mut shell, "Setting.md", "At the landing.\n");
    let node = json!({"id": "reach", "type": "file", "file": REACH, "splatNoteId": stable_id(REACH),
                      "x": 0, "y": 0, "width": 276, "height": 280, "plugin": {"slot": 7}});
    let first = json!({"nodes": [node], "edges": [], "other": 1}).to_string();
    write(&mut shell, BOARD, &first);
    shell.reload_index(Some(stable_id(MARA)));
    shell.choose_menu("More actions for Low water", "Reload canvases");
    let mut heights = Vec::new();
    for (name, title) in [("Setting", "Card Setting"), ("Mara Venn", "Card Mara Venn")] {
        shell.click("Add note");
        shell.insert_text(name);
        shell.press("enter");
        shell.expect_unclipped(title);
        heights.push(board(&mut shell).cards().last().unwrap().height);
        // The words of the short card fit, and it still opens in place.
        assert!(shell.has_text(|words| words.starts_with("At the landing")));
    }
    let [short, tall] = heights[..] else { panic!() };
    assert!((80..200).contains(&short), "a short note: {short}");
    assert!((360..=400).contains(&tall), "a long note: {tall}");
    shell.click("Card Setting");
    shell.press("enter");
    shell.expect_unclipped("Canvas note text");
    shell.press("escape escape");
    shell.capture("world-canvas__fitted-cards__1200x800");

    let tide = |shell: &mut Shell, n: usize| {
        let words = format!("Tide {n} turned.");
        shell.text_bounds(|text| text.starts_with(&words))
    };
    let card_id = |shell: &mut Shell| board(shell).cards().last().map(|card| card.id.clone());
    let wheel = |shell: &mut Shell, by: f32| {
        let at = shell.expect_unclipped("Card Mara Venn").center() + point(px(0.), px(150.));
        let speed = shell.read_app(|app| app.touchpad_speed.factor());
        let delta = gpui::ScrollDelta::Pixels(point(px(0.), px(by / speed)));
        // The pointer is on the card before the wheel turns.
        hover(shell, at);
        shell.scroll(at, delta, Default::default());
    };
    assert!(tide(&mut shell, 40).is_none(), "the card shows the start");
    assert_ne!(
        selected(&mut shell),
        card_id(&mut shell),
        "no click on the card"
    );
    let title = shell.expect_unclipped("Card Mara Venn");
    let start = tide(&mut shell, 6).unwrap();
    wheel(&mut shell, -60.);
    assert_eq!(
        shell.expect_unclipped("Card Mara Venn"),
        title,
        "the board stays"
    );
    assert_eq!(tide(&mut shell, 6).unwrap().top(), start.top() - px(60.));
    shell.capture("world-canvas__scrolled-card__1200x800");
    let below_title = |shell: &mut Shell| {
        let title = shell.expect_unclipped("Card Mara Venn").top();
        tide(shell, 6).map(|words| words.top() - title)
    };
    let read_to = below_title(&mut shell);
    assert!(read_to.is_some());
    // The place stays after a click on the card, on another card and on the board.
    for name in ["Card Mara Venn", "Card Setting"] {
        shell.click(name);
        assert_eq!(below_title(&mut shell), read_to, "after a click on {name}");
    }
    shell.press("escape");
    let area = shell.expect_unclipped("Canvas area");
    hover(&mut shell, area.bottom_right() - point(px(30.), px(30.)));
    assert_eq!(below_title(&mut shell), read_to, "no selection");
    // It stays while the card is not drawn.
    shell.click("Library");
    shell.expect_no_target("Card Mara Venn", "another page");
    shell.click("World");
    assert_eq!(below_title(&mut shell), read_to, "after a page change");
    // More selected cards change nothing for the wheel.
    shell.click("Card Mara Venn");
    let shift = gpui::Modifiers::shift();
    let setting = shell.expect_unclipped("Card Setting").center();
    shell.click_at_with(setting, shift);
    shell.expect_unclipped("Remove 2 cards");
    wheel(&mut shell, -20.);
    let further = read_to.map(|at| at - px(20.));
    assert_eq!(below_title(&mut shell), further, "the words move");
    shell.expect_unclipped("Remove 2 cards");
    shell.click("Card Mara Venn");
    // The keyboard reads the same words.
    shell.press("tab");
    for _ in 0..8 {
        if probe::focused().is_some_and(|(at, _)| Some(at) == probe::find("Reading area")) {
            break;
        }
        shell.press("tab");
    }
    shell.press("end");
    assert!(tide(&mut shell, 40).is_some(), "the last words of the note");
    shell.expect_reader_frame("world-canvas__reading-card__1200x800", "Tide 39 turned.");

    let before = read(&mut shell, BOARD);
    let frame = |shell: &mut Shell| {
        let board = board(shell);
        let card = board.card("reach").unwrap();
        [card.x, card.y, card.width, card.height]
    };
    shell.click("Card Fallow Reach");
    // The handles at the left and at the top have room on the board.
    let area = shell.expect_unclipped("Canvas area");
    let corner = shell
        .expect_bounds("Canvas card Fallow Reach", "the card")
        .origin;
    let empty = area.bottom_right() - point(px(30.), px(30.));
    middle_drag(
        &mut shell,
        empty,
        empty + (area.origin + point(px(60.), px(60.)) - corner),
    );
    let title = shell.expect_unclipped("Card Fallow Reach");
    shell.capture("world-canvas__resize-handles__1200x800");
    for (edge, by, expected) in [
        ("the width of", (-40., 24.), [0, 0, 236, 280]),
        ("the height of", (24., -40.), [0, 0, 276, 240]),
        ("the left of", (40., 24.), [40, 0, 236, 280]),
        ("the top of", (24., 40.), [0, 40, 276, 240]),
        ("the top left of", (40., 40.), [40, 40, 236, 240]),
        ("the top right of", (-40., 40.), [0, 40, 236, 240]),
        ("the bottom left of", (40., -40.), [40, 0, 236, 240]),
        ("", (-40., -40.), [0, 0, 236, 240]),
    ] {
        let edge = &*format!("Resize {edge} Fallow Reach").replace("  ", " ");
        let target = shell.expect_unclipped(edge);
        assert!(target.size.width >= px(24.) && target.size.height >= px(24.));
        assert!(!target.intersects(&title), "{edge}: {target:?} {title:?}");
        // Below the dot of an arrow at the middle of the edge.
        let at = target.origin + (target.bottom_right() - target.origin) * 0.8;
        shell.drag(at, at + point(px(by.0), px(by.1)));
        assert_eq!(frame(&mut shell), expected, "{edge}");
        let saved: serde_json::Value = serde_json::from_str(&read(&mut shell, BOARD)).unwrap();
        assert_eq!(saved["nodes"][0]["plugin"], json!({"slot": 7}));
        assert_eq!(saved["other"], 1);
        shell.press("ctrl-z");
        assert_eq!(read(&mut shell, BOARD), before, "Undo {edge}");
    }
    // A card beside the selected one keeps its press under the handle.
    let mut doc: serde_json::Value = serde_json::from_str(&before).unwrap();
    let near =
        json!({"id":"near","type":"text","text":"Near","x":0,"y":288,"width":276,"height":80});
    doc["nodes"].as_array_mut().unwrap().insert(1, near);
    write(&mut shell, BOARD, &doc.to_string());
    shell.focus_window_again();
    shell.click("Card Fallow Reach");
    let handle = shell.expect_unclipped("Resize the height of Fallow Reach");
    let near = shell.expect_bounds("Canvas item Near", "the card below");
    let at = point(near.left() + px(40.), near.top() + px(5.));
    assert!(handle.contains(&at));
    let gap = point(at.x, near.top() - px(4.));
    for (at, resizes) in [(gap, true), (at, false), (gap, true)] {
        hover(&mut shell, at);
        let cursor = shell.cursor();
        assert_eq!(cursor == "ResizeUpDown", resizes, "{cursor} at {at:?}");
    }
    drag_exactly(&mut shell, at, at + point(px(0.), px(20.)));
    shell.mouse(
        MouseInput::Up,
        at + point(px(0.), px(20.)),
        gpui::Modifiers::control(),
    );
    assert_eq!(frame(&mut shell), [0, 0, 276, 280], "no resize");
    assert_eq!(board(&mut shell).card("near").unwrap().y, 308);
    // At most zooms the handle is not on whole pixels, and GPUI rounds it. Its last pixels count.
    shell.press("ctrl-z");
    shell.click("Card Fallow Reach");
    for _ in 0..6 {
        shell.press("ctrl--");
        let handle = shell.expect_bounds("Resize the height of Fallow Reach", "the edge");
        let near = shell.expect_bounds("Canvas item Near", "the card below");
        let last = handle.bottom_right() - point(px(0.1), px(0.1));
        for at in [point(handle.left(), last.y), last] {
            assert!(near.contains(&at) && handle.contains(&at));
            hover(&mut shell, at);
            let cursor = shell.cursor();
            assert_ne!(cursor, "ResizeUpDown", "at {at:?} of {handle:?}");
        }
    }
}

#[test]
fn the_wheel_over_a_card_leaves_the_card_that_it_covers() {
    let mut shell = world("world-canvas-covered-card", 1200., 800.);
    let long = (1..=40).map(|n| format!("Tide {n} turned.\n\n"));
    let before = read(&mut shell, MARA);
    let (fields, _) = before.rsplit_once("---").unwrap();
    let long = long.collect::<String>();
    write(&mut shell, MARA, &format!("{fields}---\n\n{long}"));
    let node = |id: &str, file: &str, (x, y): (i32, i32), height: i32| {
        json!({"id": id, "type": "file", "file": file, "splatNoteId": stable_id(file),
               "x": x, "y": y, "width": 276, "height": height})
    };
    // The last card gives the board room to move.
    let nodes = [
        node("mara", MARA, (0, 0), 400),
        node("front", REACH, (150, 200), 140),
        json!({"id": "low", "type": "text", "text": "Low", "x": 0, "y": 2000, "width": 220, "height": 100}),
    ];
    let file = json!({"nodes": nodes, "edges": []}).to_string();
    write(&mut shell, BOARD, &file);
    shell.reload_index(Some(stable_id(MARA)));
    shell.choose_menu("More actions for Low water", "Reload canvases");
    let wheel = |shell: &mut Shell, at, by: f32| {
        let speed = shell.read_app(|app| app.touchpad_speed.factor());
        let delta = gpui::ScrollDelta::Pixels(point(px(0.), px(by / speed)));
        hover(shell, at);
        shell.scroll(at, delta, Default::default());
    };
    // The front card moves only with the board. The words move with the board and in their card.
    let places = |shell: &mut Shell| {
        let words = shell.text_bounds(|text| text.starts_with("Tide 6 turned."));
        let words = words.expect("a line of the note").top();
        (
            shell.expect_unclipped("Canvas card Fallow Reach").top(),
            words,
        )
    };
    let (front, words) = places(&mut shell);
    let back = shell.expect_unclipped("Canvas card Mara Venn");
    let clear = back.bottom_left() + point(px(60.), px(-40.));
    wheel(&mut shell, clear, -40.);
    let read_to = words - px(40.);
    assert_eq!(places(&mut shell), (front, read_to), "the note scrolls");
    shell.click("Card Fallow Reach");
    let over = shell.expect_unclipped("Canvas card Fallow Reach");
    let shared = over.bottom_left() + point(px(60.), px(-30.));
    assert!(back.contains(&shared), "{back:?} is under {shared:?}");
    wheel(&mut shell, shared, -20.);
    assert_eq!(
        places(&mut shell),
        (front - px(20.), read_to - px(20.)),
        "the board moves, and the covered note keeps its place"
    );
    shell.capture("world-canvas__covered-card__1200x800");

    wheel(&mut shell, shared, 20.);
    shell.click("Card Mara Venn");
    let (front, words) = places(&mut shell);
    let reading = shell.expect_unclipped("Reading area");
    let gutter = point(reading.left() - XS, reading.center().y);
    assert!(back.contains(&gutter));
    wheel(&mut shell, gutter, -20.);
    assert_eq!(
        places(&mut shell),
        (front, words - px(20.)),
        "the left gutter scrolls the note"
    );
}

#[test]
fn the_menus_of_an_arrow_and_a_text_card() {
    let mut shell = world("world-canvas-menus", 1200., 800.);
    let original = json!({"nodes": [
        {"id": "a", "type": "text", "text": "Low tide", "color": "4", "plugin": {"slot": 7},
         "x": 0, "y": 0, "width": 220, "height": 100},
        {"id": "b", "type": "text", "text": "High tide", "x": 400, "y": 0, "width": 220, "height": 100}
    ], "edges": [
        {"id": "e", "fromNode": "a", "fromSide": "right", "toNode": "b", "toEnd": "none",
         "fromEnd": "arrow", "label": "Six hours", "plugin": [1, 2]}
    ], "other": 1})
    .to_string();
    write(&mut shell, BOARD, &original);
    shell.focus_window_again();
    let arrow = shell.text_bounds(|words| words == "Six hours").unwrap();
    // The file gives a head to the start of this arrow, and none to its end.
    let ends = ["Low tide", "High tide"].map(|name| shell.bounds(&format!("Canvas item {name}")));
    let [from, to] = ends.map(Option::unwrap);
    let picture = shell.capture_pixels("world-canvas__start-head__1200x800");
    let scale = picture.width() as f32 / 1200.;
    let pixel = |at: gpui::Pixels| (f32::from(at) * scale).round() as u32;
    let heads = [from.right() + px(6.), to.left() - px(6.)].map(|x| {
        let beside = [-4., -3., 3., 4.].map(|y| from.center().y + px(y));
        let ground = picture.get_pixel(pixel(x), pixel(from.center().y + px(12.)));
        beside
            .iter()
            .any(|&y| picture.get_pixel(pixel(x), pixel(y)) != ground)
    });
    assert_eq!(heads, [true, false], "the heads at the start and the end");
    shell.expect_target("Low tide ← High tide, Six hours", "its name says the same");
    shell.screen_reader();
    shell.click("Low tide ← High tide, Six hours");
    assert_eq!(
        shell.accessible("Button", "Go to target")["description"],
        "Go to Low tide"
    );
    shell.click("Go to target");
    assert_eq!(
        selected(&mut shell).as_deref(),
        Some("a"),
        "follow the head"
    );
    shell.press("alt-left");
    assert_eq!(
        selected(&mut shell).as_deref(),
        Some("b"),
        "back to the tail"
    );
    shell.right_click("Canvas item Low tide");
    shell.expect_no_target("Arrow to High tide · Six hours…", "no outgoing arrow");
    shell.press("escape");
    shell.right_click("Canvas item High tide");
    shell.expect_unclipped(Query::menu("Arrow to Low tide · Six hours…"));
    shell.click(Query::menu("Arrow to Low tide · Six hours…"));
    shell.accessible("MenuItem", "Go to target. Low tide");
    shell.click(Query::menu("Go to target"));
    assert_eq!(selected(&mut shell).as_deref(), Some("a"));
    shell.press("escape");
    for undo in [true, false] {
        shell.button_at(arrow.center(), gpui::MouseButton::Right, Default::default());
        if undo {
            shell.capture("world-canvas__arrow-menu__1200x800");
        }
        shell.click(Query::menu("Reverse"));
        let saved: serde_json::Value = serde_json::from_str(&read(&mut shell, BOARD)).unwrap();
        assert_eq!(
            saved["edges"][0],
            json!({"id": "e", "fromNode": "b", "toNode": "a", "toSide": "right", "toEnd": "none",
                   "fromEnd": "arrow", "label": "Six hours", "plugin": [1, 2]})
        );
        assert_eq!(saved["other"], 1);
        // The same arrow stays selected, through the Undo too.
        shell.expect_unclipped("Remove arrow");
        if undo {
            shell.press("ctrl-z");
            assert_eq!(read(&mut shell, BOARD), original);
            shell.expect_unclipped("Remove arrow");
        }
    }
    shell.press("ctrl-z");
    // Its one head is at the start. **One end** keeps it there and writes nothing.
    for (choice, field) in [
        ("One end (checked)", None),
        ("Both ends", Some("toEnd")),
        ("No heads", Some("fromEnd")),
    ] {
        shell.button_at(arrow.center(), gpui::MouseButton::Right, Default::default());
        shell.click(Query::menu("Heads…"));
        shell.click(choice);
        shell.expect_unclipped("Remove arrow");
        if let Some(field) = field {
            let saved: serde_json::Value = serde_json::from_str(&read(&mut shell, BOARD)).unwrap();
            let mut expected: serde_json::Value = serde_json::from_str(&original).unwrap();
            expected["edges"][0].as_object_mut().unwrap().remove(field);
            assert_eq!(saved, expected, "{choice}");
            shell.press("ctrl-z");
        } else {
            shell.expect_no_target("Undo change arrow heads", "nothing changed");
            assert!(
                !probe::names()
                    .iter()
                    .any(|name| name.starts_with("Undo change arrow heads"))
            );
        }
        assert_eq!(read(&mut shell, BOARD), original, "{choice}");
    }
    // Unfinished words stay with the arrow in each direction, and after the Undo.
    let label = |shell: &mut Shell, item: &str| {
        shell.button_at(arrow.center(), gpui::MouseButton::Right, Default::default());
        shell.click(Query::menu(item));
    };
    label(&mut shell, "Edit label");
    shell.replace_in("Arrow label (optional)", "Seven hours");
    shell.press("escape");
    for turn in ["", "Reverse", "ctrl-z"] {
        match turn {
            "" => {}
            "Reverse" => label(&mut shell, turn),
            key => shell.press(key),
        }
        label(&mut shell, "Edit label");
        shell.press("ctrl-a ctrl-c");
        shell.expect_clipboard("Seven hours", turn);
        shell.press("escape");
    }
    shell.click_through(&["Resume label", "Cancel"]);
    shell.expect_no_target("Resume label", "the arrow has one draft");
    assert_eq!(read(&mut shell, BOARD), original);
    // The open form follows an arrow that another program turns around.
    label(&mut shell, "Edit label");
    shell.expect_words("Low tide ← High tide");
    let mut turned: serde_json::Value = serde_json::from_str(&original).unwrap();
    (turned["edges"][0]["fromNode"], turned["edges"][0]["toNode"]) = (json!("b"), json!("a"));
    write(&mut shell, BOARD, &turned.to_string());
    shell.focus_window_again();
    shell.expect_words("High tide ← Low tide");
    shell.press("shift-escape");
    write(&mut shell, BOARD, &original);
    shell.focus_window_again();
    for key in [false, true] {
        shell.right_click("Canvas item Low tide");
        if key {
            shell.press("escape ctrl-d");
        } else {
            shell.capture("world-canvas__text-menu__1200x800");
            shell.click(Query::menu("Duplicate"));
        }
        let after = board(&mut shell);
        let copy = after.cards().last().unwrap();
        assert_eq!(after.cards().len(), 3);
        assert_eq!(selected(&mut shell).as_deref(), Some(&*copy.id));
        assert_ne!((copy.x, copy.y), (0, 0));
        let saved: serde_json::Value = serde_json::from_str(&read(&mut shell, BOARD)).unwrap();
        let mut expected = saved["nodes"][0].clone();
        for field in ["id", "x", "y"] {
            expected[field] = saved["nodes"][2][field].clone();
        }
        assert_eq!(saved["nodes"][2], expected, "every field of the first card");
        shell.press("ctrl-z");
        assert_eq!(read(&mut shell, BOARD), original);
    }

    // With two cards selected, each action is for both, with one Undo.
    let saved = |shell: &mut Shell| -> serde_json::Value {
        serde_json::from_str(&read(shell, BOARD)).unwrap()
    };
    shell.press("escape");
    shell.click_at(from.center());
    shell.click_at_with(to.center(), gpui::Modifiers::shift());
    shell.button_at(to.center(), gpui::MouseButton::Right, Default::default());
    shell.capture("world-canvas__several-menu__1200x800");
    shell.expect_unclipped(Query::menu("Remove 2 cards"));
    for one in [
        "Edit text",
        "Make a World note…",
        "Draw arrow",
        "Add linked text",
        "Add linked note…",
    ] {
        shell.expect_no_target(one, "an action of one card");
    }
    shell.click_through(&["Card colour…", "Red"]);
    let red = saved(&mut shell);
    assert_eq!([0, 1].map(|n| red["nodes"][n]["color"].clone()), ["1", "1"]);
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, BOARD), original);
    let edge = shell.expect_bounds("Resize the height of High tide", "the edge");
    let edge = edge.origin + point(px(30.), px(12.));
    shell.hold_and_move(edge, edge + point(px(0.), px(20.)));
    let previews = crate::gui::kit::probe::names();
    let previews = previews.iter().filter(|name| *name == "Selection preview");
    assert_eq!(previews.count(), 2, "both cards show their new size");
    shell.press("escape");
    shell.release(edge);
    assert_eq!(read(&mut shell, BOARD), original);
    shell.press("ctrl-shift-right");
    let wide = saved(&mut shell);
    assert_eq!(
        [0, 1].map(|n| wide["nodes"][n]["width"].clone()),
        [236, 236]
    );
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, BOARD), original);
    shell.press("ctrl-d");
    let twice = saved(&mut shell);
    let (nodes, edges) = (&twice["nodes"], &twice["edges"]);
    assert_eq!(
        (
            nodes.as_array().unwrap().len(),
            edges.as_array().unwrap().len()
        ),
        (4, 2)
    );
    let apart = |a: usize, b: usize| {
        ["x", "y"].map(|at| nodes[b][at].as_i64().unwrap() - nodes[a][at].as_i64().unwrap())
    };
    assert_eq!(apart(2, 3), apart(0, 1), "the copies keep their places");
    assert_ne!(apart(0, 2), [0, 0]);
    let mut copy = edges[0].clone();
    copy["id"] = edges[1]["id"].clone();
    (copy["fromNode"], copy["toNode"]) = (nodes[2]["id"].clone(), nodes[3]["id"].clone());
    assert_eq!(edges[1], copy, "the arrow between them has a copy");
    shell.press("ctrl-z");
    assert_eq!(read(&mut shell, BOARD), original);
    // This card leaves no room for its copy in the view. An outside change stops the copy first.
    let mut tall: serde_json::Value = serde_json::from_str(&original).unwrap();
    (tall["nodes"][0]["width"], tall["nodes"][0]["height"]) = (json!(900), json!(3000));
    tall["edges"] = json!([]);
    write(&mut shell, BOARD, &tall.to_string());
    shell.focus_window_again();
    shell.click_at(from.center());
    assert_eq!(selected(&mut shell).as_deref(), Some("a"));
    let before = shell.expect_bounds("Canvas item High tide", "the second card");
    tall["nodes"][1]["text"] = json!("High water");
    write(&mut shell, BOARD, &tall.to_string());
    shell.press("ctrl-d");
    shell.expect_contains("The canvas changed on disk. Duplicate the card again.");
    let after = shell.expect_bounds("Canvas item High water", "the outside words show");
    assert_eq!(before, after, "the view stays");
    assert_eq!(read(&mut shell, BOARD), tall.to_string());
    write(&mut shell, BOARD, &original);
    shell.focus_window_again();
    shell.press("escape");

    // A short arrow between two text cards moves its label below the line.
    let mut short: serde_json::Value = serde_json::from_str(&original).unwrap();
    short["nodes"][0]["height"] = json!(86);
    short["nodes"][1]["height"] = json!(86);
    short["nodes"][1]["x"] = json!(256);
    short["edges"] = json!([{"id":"trip","fromNode":"a","toNode":"b","label":"Goes home?"}]);
    write(&mut shell, BOARD, &short.to_string());
    shell.focus_window_again();
    let name = "Low tide → High tide, Goes home?";
    for host in ["world", "session"] {
        if host == "session" {
            new_session_on_page(&mut shell, "The ferry");
            shell.choose_menu("Left panel view", "Canvas");
        }
        let card = shell.expect_unclipped("Canvas item Low tide");
        hover(&mut shell, card.center());
        assert!(!shell.shows_text("Goes home?"));
        let line = shell.expect_unclipped(name);
        hover(&mut shell, line.center());
        let label = shell.expect_unclipped(name);
        assert!(line.bottom() < label.top(), "walk through a real gap");
        short_arrow(&mut shell, "Low tide → High tide", false);
        let gap = point(line.center().x, (line.bottom() + label.top()) / 2.);
        let end = point(label.left() + S, label.top() + XS);
        assert!(card.contains(&end), "the label extends over the card");
        for to in [label.center(), end] {
            hover(&mut shell, line.center());
            let by = to - line.center();
            let steps = (by.magnitude() / 2.).ceil() as usize;
            for n in 1..=steps {
                let at = line.center() + by * (n as f32 / steps as f32);
                shell.pointer_batch(vec![pointer::hover(at)]);
                shell.wait(Duration::from_millis(80));
                assert!(
                    shell.shows_text("Goes home?"),
                    "{host} lost the label at {at:?} on the way to {to:?}"
                );
            }
        }
        shell.expect_words("Goes home?");
        shell.capture_step(&format!("{host}-canvas__short-arrow"));
        hover(&mut shell, card.center());
        assert!(!shell.shows_text("Goes home?"));
        hover(&mut shell, label.center());
        assert!(
            !shell.shows_text("Goes home?"),
            "hidden words have no target"
        );
        hover(&mut shell, line.center());
        hover(&mut shell, gap);
        shell.expect_words("Goes home?");
        shell.button_at(gap, gpui::MouseButton::Right, Default::default());
        shell.expect_unclipped(Query::menu("Add text"));
        shell.press("escape");
        hover(&mut shell, line.center());
        hover(&mut shell, end);
        shell.click_at(end);
        shell.expect_focus(name);
        short_arrow(&mut shell, "Low tide → High tide", true);
        shell.press("enter");
        shell.expect_unclipped("Save label");
        shell.press("ctrl-escape shift-escape");
        let beside = point(end.x, gap.y);
        hover(&mut shell, line.center());
        hover(&mut shell, beside);
        shell.expect_words("Goes home?");
        shell.click_at(beside);
        assert_eq!(selected(&mut shell).as_deref(), Some("a"));
        shell.press("escape");
        assert_eq!(read(&mut shell, BOARD), short.to_string());
    }

    // A second arrow with its midpoint in the gap takes the pointer.
    short["nodes"].as_array_mut().unwrap().push(json!(
        {"id":"c","type":"text","text":"Moon","x":256,"y":28,"width":220,"height":86}
    ));
    short["edges"].as_array_mut().unwrap().push(json!(
        {"id":"next","fromNode":"a","toNode":"c"}
    ));
    write(&mut shell, BOARD, &short.to_string());
    shell.focus_window_again();
    let other = "Low tide → Moon";
    let here = shell.expect_unclipped(other).center();
    let start = shell.expect_unclipped(name);
    hover(&mut shell, start.center());
    shell.expect_words("Goes home?");
    assert!(start.bottom() < here.y && here.y < shell.expect_unclipped(name).top());
    hover(&mut shell, here);
    assert!(!shell.shows_text("Goes home?"));
    shell.click_at(here);
    shell.expect_focus(other);
}

#[test]
fn a_card_with_five_arrows_opens_the_menu_of_each() {
    for (width, height) in [(960., 640.), (1200., 800.)] {
        let size = format!("{width}x{height}");
        let mut shell = world(&format!("world-canvas-arrow-rows-{width}"), width, height);
        let mut file: serde_json::Value = serde_json::from_str(&read(&mut shell, BOARD)).unwrap();
        file["edges"] = json!([
            {"id": "owes", "fromNode": "mara", "toNode": "reach", "label": "Owes money to",
             "color": "#123456", "plugin": [1, 2]},
            {"id": "one", "fromNode": "mara", "toNode": "reach"},
            {"id": "two", "fromNode": "mara", "toNode": "reach"},
            {"id": "key", "fromNode": "mara", "toNode": "quay", "label": "Lost a key at"},
            {"id": "over", "fromNode": "mara", "toNode": "toll", "fromSide": "top", "toSide": "top"}
        ]);
        let original = file.to_string();
        write(&mut shell, BOARD, &original);
        shell.focus_window_again();
        shell.screen_reader();
        let rows = [
            (
                "Arrow to Fallow Reach · Owes money to…",
                "Mara Venn → Fallow Reach, Owes money to",
            ),
            ("Arrow to Fallow Reach…", "Mara Venn → Fallow Reach"),
            (
                "Arrow 2 to Fallow Reach…",
                "Arrow 2 · Mara Venn → Fallow Reach",
            ),
            (
                "Arrow to Old quay · Lost a key at…",
                "Mara Venn → Old quay, Lost a key at",
            ),
            ("Arrow to Bridge toll…", "Mara Venn → Bridge toll"),
        ];
        // The whole menu shows, from its first row to its last.
        shell.click("Card Mara Venn");
        shell.press("shift-f10");
        shell.expect_unclipped(Query::menu("Edit note"));
        shell.expect_unclipped(Query::menu("Remove from canvas"));
        shell.capture(&format!("world-canvas__five-arrows-menu__{size}"));
        for (row, _) in rows {
            shell.expect_unclipped(Query::menu(row));
        }
        shell.press("escape");
        // Each row opens the menu of its arrow by key, also from Fit.
        for zoom in ["Actual size", "Fit"] {
            shell.click_starting(zoom);
            for (n, (_, arrow)) in rows.iter().enumerate() {
                shell.click("Card Mara Venn");
                shell.press("shift-f10 end");
                shell.press(&vec!["up"; rows.len() - n].join(" "));
                shell.press("enter");
                for item in [
                    "Edit label",
                    "Reverse",
                    "Heads…",
                    "Move start…",
                    "Move end…",
                    "Remove arrow",
                ] {
                    shell.expect_unclipped(Query::menu(item));
                }
                shell.press("escape");
                shell.expect_accessible_focus(arrow);
                if matches!(n, 1 | 2) {
                    shell.press("enter");
                    shell.expect_unclipped("Save label");
                    shell.expect_words(arrow);
                    shell.click("Cancel");
                }
            }
        }
        // An arrow above the view comes into it.
        shell.click_starting("Actual size");
        shell.press("escape");
        let over = "Mara Venn → Bridge toll";
        let area = shell.expect_unclipped("Canvas area");
        let card = shell.expect_bounds("Canvas card Mara Venn", "the card");
        let up = area.top() - card.top() - px(60.);
        middle_drag(&mut shell, area.center(), area.center() + point(px(0.), up));
        shell.expect_no_target(over, "the arrow is above the view");
        let card = shell.expect_bounds("Canvas card Mara Venn", "its lower part");
        let at = card.bottom_left() + point(px(40.), px(-20.));
        shell.button_at(at, gpui::MouseButton::Right, Default::default());
        shell.click(Query::menu("Arrow to Bridge toll…"));
        shell.expect_unclipped(Query::menu("Remove arrow"));
        let menu = probe::layout::menu_bounds().expect("the arrow menu");
        shell.expect_no_target(
            "Canvas actions",
            "the menu already offers the arrow actions",
        );
        shell.capture(&format!("world-canvas__arrow-in-view-menu__{size}"));
        shell.press("escape");
        shell.expect_accessible_focus(over);
        let actions = shell.expect_unclipped("Canvas actions");
        let source = shell.expect_bounds("Canvas card Mara Venn", "the visible end");
        assert!(
            (actions.center().x - source.center().x).abs() <= actions.size.width
                && (actions.center().x - menu.left()).abs() <= actions.size.width,
            "the actions and menu belong at the visible end: {actions:?}, {menu:?}, {source:?}"
        );
        shell.capture(&format!("world-canvas__arrow-in-view-actions__{size}"));

        // The colour and the heads, by key. The RGB colour has no tick.
        let owes = rows[0].1;
        shell.click(owes);
        let edge = |shell: &mut Shell| {
            let saved: serde_json::Value = serde_json::from_str(&read(shell, BOARD)).unwrap();
            let mut rest = saved.clone();
            rest["edges"][0] = file["edges"][0].clone();
            assert_eq!(rest, file, "the other items stay");
            saved["edges"][0].clone()
        };
        for (menu, down, choice, field, value) in [
            ("Arrow colour…", 3, "Red", "color", json!("1")),
            ("Arrow colour…", 3, "No colour", "color", json!(null)),
            ("Heads…", 4, "Both ends", "fromEnd", json!("arrow")),
            ("Heads…", 4, "No heads", "toEnd", json!("none")),
        ] {
            shell.press("shift-f10");
            shell.press(&vec!["down"; down].join(" "));
            shell.expect_focus(Query::menu(menu));
            shell.press("enter");
            let names = probe::names();
            let ticks = names.iter().filter(|name| name.ends_with(" (checked)"));
            let ticks: Vec<_> = ticks.map(String::as_str).collect();
            match field {
                "color" => assert!(ticks.is_empty(), "{ticks:?}"),
                _ => assert_eq!(ticks, ["One end (checked)"]),
            }
            if matches!(choice, "Red" | "Both ends") {
                let part = if field == "color" { "colours" } else { "heads" };
                shell.capture(&format!("world-canvas__arrow-{part}__{size}"));
            }
            shell.expect_unclipped(Query::menu(choice));
            let rows = match choice {
                "Red" => "home down",
                "No colour" => "home",
                "Both ends" => "home down",
                _ => "end",
            };
            shell.press(rows);
            shell.expect_focus(Query::menu(choice));
            shell.press("enter");
            let mut expected = file["edges"][0].clone();
            match value.is_null() {
                true => drop(expected.as_object_mut().unwrap().remove(field)),
                false => expected[field] = value,
            }
            assert_eq!(edge(&mut shell), expected, "{choice}");
            shell.expect_accessible_focus(&owes.replace(
                '→',
                match choice {
                    "Both ends" => "↔",
                    "No heads" => "–",
                    _ => "→",
                },
            ));
            if choice == "Red" {
                // The selected arrow shows the colour that the DM chose.
                let arrow = shell.expect_bounds("Canvas area", "the board");
                let picture = shell.capture_pixels(&format!("world-canvas__arrow-red__{size}"));
                let red = crate::gui::theme::color(board(&mut shell).edges()[0].color().unwrap());
                assert!(shell.paints(&picture, arrow, red), "a red arrow");
            }
            if choice == "Both ends" {
                shell.capture(&format!("world-canvas__arrow-both-ends__{size}"));
            }
            shell.press("ctrl-z");
            assert_eq!(read(&mut shell, BOARD), original);
            shell.expect_accessible_focus(owes);
        }
        // A choice for a file that changed outside writes nothing and says so.
        for (n, choices) in [
            &["Arrow colour…", "Green"][..],
            &["Heads…", "No heads"],
            &["Reverse"],
        ]
        .into_iter()
        .enumerate()
        {
            let (last, first) = choices.split_last().unwrap();
            shell.press("shift-f10");
            for choice in first {
                shell.click(Query::menu(choice));
            }
            let outside = original.replace("Lost a key at", &format!("Found {n} keys at"));
            write_unseen(&mut shell, &outside);
            shell.click(Query::menu(last));
            shell.expect_contains("Low water.canvas changed");
            assert_eq!(read(&mut shell, BOARD), outside, "{last}");
            shell.expect_accessible_focus(owes);
        }

        // Card numbers follow the board, even if the bottom card was linked first.
        file["nodes"].as_array_mut().unwrap().truncate(1);
        file["nodes"].as_array_mut().unwrap().extend([
            json!({"id":"lower","type":"text","text":"Clue\nTwo","x":440,"y":200,"width":160,"height":80}),
            json!({"id":"upper","type":"text","text":"Clue\nOne","x":440,"y":0,"width":160,"height":80}),
            json!({"id":"blank","type":"group","x":0,"y":340,"width":160,"height":80}),
        ]);
        file["edges"] = json!([
            {"id":"first","fromNode":"mara","toNode":"lower"},
            {"id":"second","fromNode":"mara","toNode":"upper"},
            {"id":"third","fromNode":"mara","toNode":"lower"},
            {"id":"group","fromNode":"mara","toNode":"blank"}
        ]);
        write(&mut shell, BOARD, &file.to_string());
        shell.focus_window_again();
        shell.click("Fit");
        shell.right_click("Card Mara Venn");
        for row in [
            "Arrow to Clue 2…",
            "Arrow to Clue 1…",
            "Arrow 2 to Clue 2…",
            "Arrow to Unnamed group…",
        ] {
            shell.expect_unclipped(Query::menu(row));
        }
        shell.capture(&format!("world-canvas__numbered-arrows__{size}"));
        shell.click(Query::menu("Arrow to Clue 2…"));
        shell.accessible("MenuItem", "Go to target. Clue 2");
        shell.click(Query::menu("Go to target"));
        assert_eq!(selected(&mut shell).as_deref(), Some("lower"));
        shell.right_click("Card Mara Venn");
        shell.click(Query::menu("Arrow 2 to Clue 2…"));
        shell.click(Query::menu("Remove arrow"));
        shell.expect_contains("Removed arrow “Arrow 2 · Mara Venn → Clue 2”.");
        shell.expect_unclipped("Undo remove arrow “Arrow 2 · Mara Venn → Clue 2”");
        let saved = board(&mut shell);
        assert!(saved.edge("first").is_some() && saved.edge("second").is_some());
        assert!(saved.edge("third").is_none());

        // The same numbers identify a card in its action bar, even without any arrows.
        file["edges"] = json!([]);
        file["nodes"].as_array_mut().unwrap().push(json!({
            "id":"far", "type":"text", "text":"Far", "x":0, "y":2000, "width":160, "height":80
        }));
        write(&mut shell, BOARD, &file.to_string());
        shell.focus_window_again();
        shell.click("Canvas text upper");
        assert_eq!(selected(&mut shell).as_deref(), Some("upper"));
        let remove = shell.expect_unclipped("Remove from canvas");
        shell.hint_at(remove.center(), "Remove Clue 1 and its arrows.");
        shell.click("Draw arrow");
        let cancel = shell.expect_unclipped("Cancel");
        shell.hint_at(cancel.center(), "Cancel the arrow from Clue 1");
        pan(&mut shell, 0., -60.);
        shell.expect_unclipped("Show selected card · Clue 1");
        shell.press("escape");
        let before = read(&mut shell, BOARD);
        for (key, did, undo) in [("delete", "Removed", "remove"), ("ctrl-x", "Cut", "cut")] {
            pick_card(&mut shell, "Clue 1");
            assert_eq!(selected(&mut shell).as_deref(), Some("upper"));
            shell.press(key);
            shell.expect_contains(&format!("{did} “Clue 1”."));
            let remaining = board(&mut shell);
            assert!(remaining.card("upper").is_none() && remaining.card("lower").is_some());
            shell.click(&*format!("Undo {undo} “Clue 1”"));
            assert_eq!(read(&mut shell, BOARD), before);
        }
    }
}

#[test]
fn both_ends_of_a_stacked_arrow_work_at_reduced_zoom() {
    let views = crate::gui::harness::layouts("canvas-stacked-zoom", Seed::Campaign, |shell| {
        low_water(shell);
        let words = "The last ferry leaves at sunset";
        let mut file: serde_json::Value = serde_json::from_str(&read(shell, BOARD)).unwrap();
        file["nodes"][3]["y"] = json!(316);
        file["nodes"].as_array_mut().unwrap().extend([
            json!({"id":"south","type":"text","text":"South","x":0,"y":1600,"width":220,"height":100}),
            json!({"id":"east","type":"text","text":"East","x":2800,"y":0,"width":220,"height":100}),
        ]);
        file["edges"] = json!([{"id":"trip", "fromNode":"mara", "toNode":"guild",
            "fromSide":"bottom", "toSide":"top", "label":words}]);
        let original = file.to_string();
        write(shell, BOARD, &original);
        shell.click_through(&["World", "Canvases"]);
        let area = shell.expect_unclipped("Canvas area");
        let gap = |shell: &mut Shell| {
            let a = shell.expect_bounds("Canvas card Mara Venn", "above the arrow");
            let b = shell.expect_bounds("Canvas card Iron Factors", "below the arrow");
            point(a.center().x, (a.bottom() + b.top()) / 2.)
        };
        for zoom in [100, 75] {
            if zoom == 75 {
                let position = gap(shell);
                shell.in_window(|window, cx| {
                    window.dispatch_event(
                        gpui::PlatformInput::Pinch(gpui::PinchEvent {
                            position,
                            delta: -0.25,
                            ..Default::default()
                        }),
                        cx,
                    );
                });
            }
            shell.expect_unclipped(&format!("Actual size · {zoom}%"));
            let middle = gap(shell);
            hover(shell, middle);
            let ends = [
                "Move the start of Mara Venn → Iron Factors",
                "Move the end of Mara Venn → Iron Factors",
            ];
            for state in ["hover", "selected"] {
                if state == "selected" {
                    shell.click_at(middle);
                    shell.expect_unclipped("Remove arrow");
                }
                shell.capture_layout(&format!("world-canvas__ferry-{zoom}-{state}"));
                let label = shell.expect_text(words.into());
                for name in ["Card Mara Venn", "Card Iron Factors"] {
                    assert!(!label.intersects(&shell.expect_bounds(name, "the card title")));
                }
                if state == "hover" {
                    for name in ends {
                        shell.expect_no_target(name, "too short for rings past the dots");
                    }
                    continue;
                }
                let [start, end] = ends.map(|name| shell.expect_unclipped(name));
                assert!(!start.inset(px(0.5)).intersects(&end));
                for hit in [start, end] {
                    assert!(hit.size.width >= px(24.) && hit.size.height >= px(24.));
                    let ring =
                        gpui::Bounds::centered_at(hit.center(), gpui::size(px(12.), px(12.)));
                    assert!(!ring.intersects(&label), "{zoom}%: {ring:?} over {label:?}");
                }
            }
            for (handle, field) in ends.into_iter().zip(["fromNode", "toNode"]) {
                let from = shell.expect_unclipped(handle).center();
                let to = shell.expect_unclipped("Card Fallow Reach").center();
                shell.drag(from, to);
                let saved: serde_json::Value = serde_json::from_str(&read(shell, BOARD)).unwrap();
                assert_eq!(saved["edges"][0][field], "reach");
                shell.press("ctrl-z");
                assert_eq!(read(shell, BOARD), original);
            }
            shell.press("escape");
        }
        whole_targets("Canvas card ", area) + whole_targets("Canvas item ", area)
    });
    assert!(views.tall < views.full_4k, "{views:?}");
    assert!(
        views.minimum < views.narrow && views.narrow < views.desktop,
        "{views:?}"
    );
    assert!(
        views.compact < views.desktop && views.desktop < views.tall,
        "{views:?}"
    );
}

/// Near the edge of the board a ring moves inside. At each distance and side, with the arrow under
/// the pointer and selected, no ring may reach the target of a dot that shows.
#[test]
fn no_ring_covers_the_target_of_a_dot() {
    let mut shell = world("world-canvas-rings-and-dots", 1200., 800.);
    let text = |id: &str, x: i32, y: i32| json!({"id": id, "type": "text", "text": id, "x": x, "y": y, "width": 220, "height": 100});
    let sides = ["left", "right", "top", "bottom"];
    let facing = ["right", "left", "bottom", "top"];
    let edges = sides.iter().zip(facing).map(|(side, to)| {
        json!({"id": side, "fromNode": "Hub", "fromSide": side, "toNode": *side, "toSide": to})
    });
    let file = json!({"nodes": [
        text("Hub", 0, 0), text("left", -1600, 0), text("right", 1600, 0),
        text("top", 0, -1600), text("bottom", 0, 1600)
    ], "edges": edges.collect::<Vec<_>>()});
    let words = file.to_string();
    write(&mut shell, BOARD, &words);
    shell.focus_window_again();
    pick_card(&mut shell, "Hub");
    shell.press("escape");
    let area = shell.expect_unclipped("Canvas area");
    let overlap = |shell: &mut Shell, place: &str| {
        let bounds = |name: String| shell.bounds(&name);
        let dots = sides.map(|side| format!("Drag from {side} of Hub"));
        let dots: Vec<_> = dots.into_iter().filter_map(bounds).collect();
        let rings = sides.iter().flat_map(|side| {
            ["start", "end"].map(|part| format!("Move the {part} of Hub → {side}"))
        });
        let rings: Vec<_> = rings.filter_map(|name| shell.bounds(&name)).collect();
        for (dot, ring) in dots
            .iter()
            .flat_map(|dot| rings.iter().map(move |r| (dot, r)))
        {
            assert!(
                !dot.inset(px(1.)).intersects(ring),
                "{place}: {ring:?} over {dot:?}"
            );
        }
        rings.len()
    };
    for side in sides {
        let (mut drawn, mut hovered, mut selected) = (0, 0, 0);
        for gap in 0..=64 {
            let gap = px(gap as f32);
            let hub = shell.expect_bounds("Canvas item Hub", "the card in the middle");
            let middle = area.center() - hub.size.center();
            let to = match side {
                "left" => point(area.left() + gap, middle.y),
                "right" => point(area.right() - gap - hub.size.width, middle.y),
                "top" => point(middle.x, area.top() + gap),
                _ => point(middle.x, area.bottom() - gap - hub.size.height),
            };
            let from = area.center() + point(px(200.), px(150.));
            middle_drag(&mut shell, from, from + to - hub.origin);
            let hub = shell.expect_bounds("Canvas item Hub", "the card in the middle");
            assert!(
                (hub.origin - to).magnitude() <= 1.5,
                "{side} {gap}: {hub:?}"
            );
            let out = px(12.);
            let at = match side {
                "left" => point(hub.left() - out, hub.center().y),
                "right" => point(hub.right() + out, hub.center().y),
                "top" => point(hub.center().x, hub.top() - out),
                _ => point(hub.center().x, hub.bottom() + out),
            };
            hover(&mut shell, at);
            hovered += overlap(&mut shell, &format!("{side} {gap} hovered"));
            if let Some(dot) = shell.bounds(&format!("Drag from {side} of Hub")) {
                // The middle of the target draws a new arrow, and the old one stays.
                let empty = hub.center() + point(px(180.), px(120.));
                shell.drag(
                    dot.center(),
                    if side == "right" || side == "bottom" {
                        hub.center() - point(px(180.), px(120.))
                    } else {
                        empty
                    },
                );
                shell.expect_focus("Find or create a note to link from Hub");
                // Close the picker, then clear the selection with its bar.
                shell.press("escape escape");
                assert_eq!(read(&mut shell, BOARD), words, "{side} {gap}");
                drawn += 1;
                hover(&mut shell, at);
                shell.click_at(at);
                shell.expect_unclipped("Remove arrow");
                selected += overlap(&mut shell, &format!("{side} {gap} selected"));
                shell.press("escape");
            }
        }
        // Each state was there to check.
        assert!(
            drawn > 30 && hovered > 0 && selected > 30,
            "{side}: {drawn} {hovered} {selected}"
        );
    }
}

#[test]
fn the_ends_of_an_arrow_move_by_drag() {
    let mut shell = world("world-canvas-arrow-ends", 1200., 800.);
    let text = |id: &str, x: i32, y: i32| json!({"id": id, "type": "text", "text": id, "x": x, "y": y, "width": 220, "height": 100});
    let original = json!({"nodes": [
        {"id": "Docks", "type": "group", "label": "Docks", "x": 0, "y": 260, "width": 240, "height": 160},
        text("Low", 0, 0), text("High", 420, 0), text("Moon", 420, 260)
    ], "edges": [
        {"id": "e", "fromNode": "Low", "fromSide": "right", "toNode": "High", "toSide": "left",
         "label": "Six hours", "color": "4", "plugin": [1, 2]}
    ]});
    let words = original.to_string();
    write(&mut shell, BOARD, &words);
    shell.focus_window_again();
    let edge = |shell: &mut Shell| {
        let saved: serde_json::Value = serde_json::from_str(&read(shell, BOARD)).unwrap();
        saved["edges"][0].clone()
    };
    let with = |changes: &[(&str, &str)]| {
        let mut edge = original["edges"][0].clone();
        for (field, value) in changes {
            edge[*field] = json!(value);
        }
        edge
    };
    let at =
        |shell: &mut Shell, card: &str| shell.expect_unclipped(&*format!("Canvas item {card}"));
    let (low, high, moon) = (
        at(&mut shell, "Low"),
        at(&mut shell, "High"),
        at(&mut shell, "Moon"),
    );
    let end = "Move the end of Low → High";
    shell.expect_no_target(end, "a quiet arrow has no handles");
    // Without a click first: the line under the pointer shows its handles.
    let near = point(high.left() - px(14.), high.center().y);
    hover(&mut shell, near);
    let dot = shell.expect_unclipped(end);
    assert!(dot.size.width >= px(24.) && dot.right() <= high.left() + px(1.));
    shell.expect_unclipped("Move the start of Low → High");
    shell.capture("world-canvas__arrow-ends__1200x800");

    // Nothing lands on empty space, on the card of the other end or after Escape.
    let empty = point(moon.right() + px(60.), moon.center().y);
    for (to, escape) in [
        (empty, false),
        (low.center(), false),
        (moon.center() - point(px(0.), px(20.)), true),
    ] {
        hover(&mut shell, near);
        shell.hold_and_move(dot.center(), to);
        let label = shell.expect_text("Six hours".into()).center();
        let middle = point((low.right() + to.x) / 2., (low.center().y + to.y) / 2.);
        if to == empty {
            assert!(
                label.y > low.center().y + px(20.) && label.y < middle.y,
                "on the line"
            );
        }
        let held = shell.expect_unclipped("Moving end").center();
        match moon.contains(&to) {
            true => assert!(
                (held.y - moon.top()).abs() < px(24.),
                "the side that takes it"
            ),
            false => assert_eq!(held, to, "the dot stays under the pointer"),
        }
        if to == empty {
            shell.capture("world-canvas__arrow-end-loose__1200x800");
        }
        if escape {
            shell.press("escape");
        }
        shell.release(to);
        assert_eq!(read(&mut shell, BOARD), words);
        shell.expect_unclipped("Low → High, Six hours");
        shell.expect_no_target("Moving end", "the drag ended");
    }

    hover(&mut shell, near);
    let start = shell.expect_unclipped("Move the start of Low → High");
    let below = point(px(500.), px(330.));
    shell.hold_and_move(start.center(), below);
    shell.capture("world-canvas__arrow-start-loose__1200x800");
    assert_eq!(shell.expect_unclipped("Moving end").center(), below);
    let label = shell.expect_text("Six hours".into()).center();
    assert!(label.y > high.center().y && label.y < below.y);
    shell.release(below);
    assert_eq!(read(&mut shell, BOARD), words);

    // The curve leaves the board above High. The words and the dot stay in view.
    let top = point(high.center().x, high.top() + px(40.));
    hover(&mut shell, near);
    shell.hold_and_move(dot.center(), top);
    let area = shell.expect_unclipped("Canvas area");
    let held = shell.expect_unclipped("Moving end");
    let label = shell.expect_unclipped("Moving label");
    assert!(area.contains(&held.origin) && !label.intersects(&held));
    shell.capture("world-canvas__arrow-end-edge__1200x800");
    shell.release(top);
    assert_eq!(edge(&mut shell), with(&[("toSide", "top")]));
    let whole = shell.expect_unclipped(end);
    assert!(whole.size.height >= px(24.));
    shell.press("ctrl-z escape");
    assert_eq!(read(&mut shell, BOARD), words);

    // Unfinished words of the label stay with the arrow.
    shell.click_through(&["Low → High, Six hours", "Edit label"]);
    shell.replace_in("Arrow label (optional)", "Seven hours");
    shell.press("escape");
    let left = point(moon.left() + px(12.), moon.center().y);
    let from = shell.expect_unclipped(end).center();
    shell.hold_and_move(from, left);
    shell.capture("world-canvas__arrow-end-pull__1200x800");
    // The line keeps its colour in an accent outline. The words have the accent.
    let picture = shell.screenshot();
    let line = gpui::Bounds::from_corners(low.top_right(), left);
    let green = crate::gui::theme::color(board(&mut shell).edges()[0].color().unwrap());
    assert!(shell.paints(&picture, line, green), "a green line");
    let moving = shell.expect_unclipped("Moving end").center();
    let inside = gpui::Bounds::centered_at(moving, gpui::size(px(4.), px(4.)));
    assert!(shell.paints(&picture, inside, crate::gui::theme::colors().accent));
    shell.release(left);
    assert_eq!(edge(&mut shell), with(&[("toNode", "Moon")]));
    shell.expect_focus("Low → Moon, Six hours");
    shell.expect_unclipped("Remove arrow");
    shell.capture("world-canvas__arrow-end-moved__1200x800");
    for (key, name) in [
        ("ctrl-z", "Low → High, Six hours"),
        ("ctrl-shift-z", "Low → Moon, Six hours"),
    ] {
        shell.press(key);
        shell.expect_unclipped("Remove arrow");
        shell.click_through(&[name, "Edit label"]);
        shell.clip("other".to_owned());
        shell.press("ctrl-a ctrl-c");
        shell.expect_clipboard("Seven hours", key);
        shell.press("escape");
    }
    shell.click_through(&["Resume label", "Cancel"]);

    // Another side of the same card: 20 px from the top is nearer than 30 px from the left.
    shell.click("Low → Moon, Six hours");
    let from = shell
        .expect_unclipped("Move the end of Low → Moon")
        .center();
    let corner = moon.origin + point(px(30.), px(20.));
    shell.hold_and_move(from, corner);
    let held = shell.expect_unclipped("Moving end").center();
    assert!((held.x - moon.center().x).abs() < px(2.) && held.y < moon.top());
    shell.release(corner);
    let moved = [("toNode", "Moon"), ("toSide", "top")];
    assert_eq!(edge(&mut shell), with(&moved));

    // The start moves to a group, and then the end moves while a group holds the start.
    let group = at(&mut shell, "Docks");
    let from = shell
        .expect_unclipped("Move the start of Low → Moon")
        .center();
    shell.drag(from, point(group.right() - px(3.), group.center().y));
    let start = ("fromNode", "Docks");
    assert_eq!(edge(&mut shell), with(&[moved[0], moved[1], start]));
    let from = shell
        .expect_unclipped("Move the end of Docks → Moon")
        .center();
    let bottom = point(high.center().x, high.bottom() - px(8.));
    shell.drag(from, bottom);
    assert_eq!(edge(&mut shell), with(&[start, ("toSide", "bottom")]));
    for _ in 0..4 {
        shell.press("ctrl-z");
    }
    assert_eq!(read(&mut shell, BOARD), words);

    // Each menu move preserves the rest of the arrow. The other end cannot be picked.
    let arrow = "Low → High, Six hours";
    shell.click(arrow);
    shell.press("shift-f10 end up");
    shell.expect_focus(Query::menu("Move end…"));
    shell.press("enter");
    shell.expect_focus(Query::menu("Left"));
    shell.capture("world-canvas__move-side__1200x800");
    shell.press("home down down enter");
    shell.expect_focus("Find by name, type or file");
    shell.expect_words("Move end to the top of…");
    shell.capture("world-canvas__move-picker__1200x800");
    shell.insert_text("Low");
    shell.expect_words("No choices match. Try fewer words.");
    shell.press("escape escape");
    shell.expect_focus(arrow);
    assert_eq!(read(&mut shell, BOARD), words);
    for (command, side, card, fields, focus) in [
        (
            "Move end…",
            "Top",
            "Moon",
            [("toNode", "Moon"), ("toSide", "top")],
            "Low → Moon, Six hours",
        ),
        (
            "Move start…",
            "Bottom",
            "Low",
            [("fromNode", "Low"), ("fromSide", "bottom")],
            arrow,
        ),
    ] {
        shell.press("shift-f10");
        shell.click(Query::menu(command));
        shell.click(Query::menu(side));
        shell.insert_text(card);
        shell.press("enter");
        assert_eq!(edge(&mut shell), with(&fields));
        shell.expect_focus(focus);
        shell.press("ctrl-z");
        shell.expect_focus(arrow);
        assert_eq!(read(&mut shell, BOARD), words);
    }
    shell.press("shift-f10 end up enter home enter");
    shell.insert_text("Moon");
    let changed = words.replace("Six hours", "By night");
    write_unseen(&mut shell, &changed);
    shell.press("enter");
    shell.expect_contains("Low water.canvas changed. Move the arrow again.");
    assert_eq!(read(&mut shell, BOARD), changed);
    write(&mut shell, BOARD, &words);
    shell.focus_window_again();

    // The file changes under the drag.
    let outside = words.replace("Six hours", "At noon");
    shell.click("Low → High, Six hours");
    let from = shell.expect_unclipped(end).center();
    shell.hold_and_move(from, left);
    write(&mut shell, BOARD, &outside);
    shell.release(left);
    shell.expect_contains("Low water.canvas changed. Move the arrow again.");
    assert_eq!(read(&mut shell, BOARD), outside);

    // Two opposite arrows share the sides of the cards. No dot of one covers a dot of the other.
    let mut pair = original.clone();
    pair["nodes"][2]["x"] = json!(320);
    pair["edges"] = json!([
        {"id": "out", "fromNode": "Low", "toNode": "High"},
        {"id": "back", "fromNode": "High", "toNode": "Low"}
    ]);
    write(&mut shell, BOARD, &pair.to_string());
    shell.focus_window_again();
    let (out, back) = ("Low → High", "High → Low");
    let line = shell.expect_unclipped(back).center();
    let low = at(&mut shell, "Low");
    shell.click(out);
    for by in (8..50).step_by(3) {
        // From the shared side of Low to the middle of the other arrow.
        let side = point(low.right(), low.center().y);
        hover(&mut shell, side + (line - side) * (by as f32 / 50.));
        let start = shell.expect_unclipped("Move the start of Low → High");
        if shell.has_target("Move the end of High → Low") {
            let other = shell.expect_unclipped("Move the end of High → Low");
            assert!(!other.intersects(&start), "{by}: {other:?} {start:?}");
        }
    }
    shell.click(back);
    let from = shell
        .expect_unclipped("Move the end of High → Low")
        .center();
    shell.drag(from, moon.center());
    let saved = board(&mut shell);
    let ends = |id: &str| {
        saved
            .edge(id)
            .map(|edge| (edge.from.clone(), edge.to.clone()))
    };
    assert_eq!(ends("out"), Some(("Low".into(), "High".into())));
    assert_eq!(ends("back"), Some(("High".into(), "Moon".into())));

    // Another arrow in the way of one end does not make room for a dot on an arrow that is too
    // short for two. A longer arrow keeps the dot at its free end.
    for (x, y, shows) in [(240, 142, false), (400, 142, true)] {
        let mut near = original.clone();
        near["nodes"] = json!([
            text("Low", 0, 120),
            text("High", x, y),
            text("Moon", 110, 10)
        ]);
        near["nodes"][2]["height"] = json!(100);
        near["edges"] = json!([
            {"id": "long", "fromNode": "Low", "fromSide": "right", "toNode": "Moon", "toSide": "bottom"},
            {"id": "short", "fromNode": "Low", "fromSide": "right", "toNode": "High", "toSide": "left"}
        ]);
        write(&mut shell, BOARD, &near.to_string());
        shell.focus_window_again();
        shell.click("Canvas item Low");
        shell.press("tab space");
        shell.expect_unclipped("Remove arrow");
        let (low, high) = (at(&mut shell, "Low"), at(&mut shell, "High"));
        let middle =
            (point(low.right(), low.center().y) + point(high.left(), high.center().y)) * 0.5;
        hover(&mut shell, middle);
        assert_eq!(shell.has_target("Move the end of Low → High"), shows, "{x}");
        assert!(
            shows || !shell.has_target("Move the start of Low → High"),
            "{x}"
        );
        shell.press("escape escape");
    }

    // Each dot stands at the middle of its edge, also where an arrow starts or ends there.
    let mut full = original.clone();
    full["nodes"] = json!([
        text("Low", 300, 200),
        text("West", 0, 200),
        text("North", 420, 0),
        text("East", 660, 360)
    ]);
    full["edges"] = json!([
        {"id": "w", "fromNode": "West", "fromSide": "right", "toNode": "Low", "toSide": "left", "toEnd": "none"},
        {"id": "n", "fromNode": "Low", "fromSide": "top", "toNode": "North", "toSide": "bottom", "toEnd": "none"},
        {"id": "e", "fromNode": "Low", "fromSide": "right", "toNode": "East", "toSide": "top", "toEnd": "none"}
    ]);
    write(&mut shell, BOARD, &full.to_string());
    shell.focus_window_again();
    let card = at(&mut shell, "Low");
    hover(&mut shell, card.center());
    shell.capture("world-canvas__dots-on-arrows__1200x800");
    let picture = shell.screenshot();
    for side in ["top", "right", "bottom", "left"] {
        let dot = shell.expect_unclipped(&format!("Drag from {side} of Low"));
        let off = dot.center() - card.center();
        let off = if matches!(side, "top" | "bottom") {
            off.x
        } else {
            off.y
        };
        assert!(off.abs() <= px(1.), "{side}: {dot:?} beside {card:?}");
        let out = match side {
            "top" => point(card.center().x, card.top() - XS),
            "right" => point(card.right() + XS, card.center().y),
            "bottom" => point(card.center().x, card.bottom() + XS),
            _ => point(card.left() - XS, card.center().y),
        };
        let inside = gpui::Bounds::centered_at(out, gpui::size(px(2.), px(2.)));
        let accent = crate::gui::theme::colors().accent;
        assert!(
            shell.paints(&picture, inside, accent),
            "{side}: one distance"
        );
    }

    // With the other end out of view, the ring moves inside the board. It leaves the dot free.
    full["nodes"] = json!([
        text("Low", 0, 0),
        text("High", 420, 0),
        text("Moon", 420, 260),
        text("Far", 1900, 0)
    ]);
    full["edges"] = json!([{"id": "e", "fromNode": "Low", "fromSide": "right", "toNode": "High", "toSide": "left"}]);
    write(&mut shell, BOARD, &full.to_string());
    shell.focus_window_again();
    let area = shell.expect_unclipped("Canvas area");
    let from = point(px(900.), px(600.));
    let by = area.left() + px(26.) - at(&mut shell, "High").left();
    middle_drag(&mut shell, from, from + point(by, px(0.)));
    let high = at(&mut shell, "High");
    assert!(
        (high.left() - area.left() - px(26.)).abs() <= px(1.),
        "{high:?}"
    );
    hover(&mut shell, high.center());
    let dot = point(high.left() - XS, high.center().y);
    hover(&mut shell, dot);
    shell.expect_unclipped("Drag from left of High");
    shell.capture("world-canvas__dot-at-board-edge__1200x800");
    let moon = at(&mut shell, "Moon").center();
    shell.drag(dot, moon);
    let saved = board(&mut shell);
    assert_eq!(
        saved.edges().len(),
        2,
        "a drag from a dot draws a new arrow"
    );
    assert_eq!(edge(&mut shell), full["edges"][0], "the first arrow stays");
    assert_eq!(
        (&*saved.edges()[1].from, &*saved.edges()[1].to),
        ("High", "Moon")
    );
    shell.press("ctrl-z escape");
    middle_drag(&mut shell, from + point(by, px(0.)), from);

    // The label fits between the cards, but leaves too little room for the handles past the dots.
    // They show once the arrow is selected.
    for (stacked, gap) in [(true, 36), (true, 26), (false, 76)] {
        let mut short = original.clone();
        if stacked {
            short["nodes"][2] = text("High", 0, 100 + gap);
            short["edges"][0]["fromSide"] = json!("bottom");
            short["edges"][0]["toSide"] = json!("top");
        } else {
            short["nodes"][2]["x"] = json!(220 + gap);
        }
        write(&mut shell, BOARD, &short.to_string());
        shell.focus_window_again();
        let low = at(&mut shell, "Low");
        let high = at(&mut shell, "High");
        let middle = (low.center() + high.center()) * 0.5;
        hover(&mut shell, middle);
        shell.expect_text("Six hours".into());
        for handle in ["Move the start of Low → High", end] {
            shell.expect_no_target(handle, "a dot keeps its place until a click on the arrow");
        }
        shell.click_at(middle);
        shell.expect_unclipped("Remove arrow");
        let label = shell.expect_text("Six hours".into());
        let start = shell.expect_unclipped("Move the start of Low → High");
        let finish = shell.expect_unclipped(end);
        for hit in [start, finish] {
            assert!(hit.size.width >= px(24.) && hit.size.height >= px(24.));
            assert!(!hit.intersects(&label), "{gap}: {hit:?} over {label:?}");
        }
        assert!(!start.inset(px(0.5)).intersects(&finish));
        if stacked && gap == 36 {
            shell.capture("world-canvas__stacked-ends__1200x800");
        }
        for (handle, field) in [
            ("Move the start of Low → High", "fromNode"),
            (end, "toNode"),
        ] {
            let from = shell.expect_unclipped(handle).center();
            let moon = at(&mut shell, "Moon").center();
            shell.drag(from, moon);
            assert_eq!(edge(&mut shell)[field], "Moon");
            shell.press("ctrl-z");
            assert_eq!(edge(&mut shell), short["edges"][0]);
        }
        shell.press("escape");
    }

    // Each dot of a short arrow keeps its whole target, or does not show.
    for (gap, dy, shows) in [(36, 0, true), (26, 0, true), (44, 20, true), (20, 0, false)] {
        let mut short = original.clone();
        short["nodes"][2]["x"] = json!(220 + gap);
        short["nodes"][2]["y"] = json!(dy);
        write(&mut shell, BOARD, &short.to_string());
        shell.focus_window_again();
        let low = at(&mut shell, "Low");
        let middle = point(px(gap as f32), px(dy as f32)) * 0.5;
        shell.click_at(point(low.right(), low.center().y) + middle);
        shell.expect_unclipped("Remove arrow");
        assert_eq!(shell.has_target(end), shows, "{gap}");
        if shows {
            let start = shell.expect_unclipped("Move the start of Low → High");
            let end = shell.expect_unclipped(end);
            let words = shell.expect_text("Six hours".into());
            for dot in [start, end] {
                assert!(dot.size.width >= px(24.) && dot.size.height >= px(24.));
                assert!(!dot.intersects(&words), "{gap}: {dot:?} over {words:?}");
            }
            assert!(
                !start.inset(px(1.)).intersects(&end),
                "{gap}: {start:?} {end:?}"
            );
            let (start, end) = (start.center(), end.center());
            let high = at(&mut shell, "High");
            let here = point(high.left() + px(8.), high.center().y);
            shell.hold_and_move(end, here);
            let label = shell.expect_unclipped("Moving label");
            assert!(
                !label.intersects(&shell.expect_unclipped("Moving end")),
                "{gap}"
            );
            shell.press("escape");
            shell.release(here);
            let moon = at(&mut shell, "Moon").center();
            shell.drag(start, moon);
            assert_eq!(edge(&mut shell)["fromNode"], "Moon");
            shell.press("ctrl-z");
            shell.drag(end, moon);
            assert_eq!(edge(&mut shell)["toNode"], "Moon");
        }
        shell.press("escape");
    }
}

#[test]
fn the_words_of_crossing_arrows_choose_their_own_editor() {
    let mut shell = world("canvas-crossing-arrows", 1200., 800.);
    let mut doc = json!({"nodes":[
        {"id":"mara","type":"text","text":"Mara","x":170,"y":0,"width":140,"height":120},
        {"id":"quay","type":"text","text":"Quay","x":170,"y":180,"width":140,"height":120},
        {"id":"nell","type":"text","text":"Nell","x":0,"y":104,"width":120,"height":120},
        {"id":"toll","type":"text","text":"Toll","x":360,"y":104,"width":100,"height":120}
    ],"edges":[
        {"id":"short","fromNode":"mara","toNode":"quay","label":"Goes home?"},
        {"id":"long","fromNode":"nell","toNode":"toll","label":"Owes"}
    ]});
    let short = "Mara → Quay, Goes home?";
    let long = "Nell → Toll, Owes";
    for host in ["world", "session"] {
        if host == "session" {
            new_session_on_page(&mut shell, "The ferry");
            shell.choose_menu("Left panel view", "Canvas");
        }
        for order in ["first", "last"] {
            let original = doc.to_string();
            write(&mut shell, BOARD, &original);
            shell.focus_window_again();
            for (card, arrow) in [("Canvas item Mara", short), ("Canvas item Nell", long)] {
                shell.click(card);
                shell.press("tab");
                shell.expect_focus(arrow);
                shell.press("escape");
            }
            let away = shell.expect_unclipped("Canvas item Mara").center();
            hover(&mut shell, away);
            assert!(!shell.shows_text("Goes home?"));
            let middle = shell.expect_unclipped(short).center();
            let start = middle - point(px(0.), px(16.));
            // The blue “o” in “home” and the “O” in “Owes” each lie under
            // the other target's transparent margin. Both words are visible.
            let upper = middle + point(px(6.), px(3.));
            let lower = middle + point(px(-12.), px(10.));
            let home = (short, "Goes home?");
            let owes = (long, "Owes");
            for (at, (arrow, word), (other, other_word)) in
                [(upper, home, owes), (lower, owes, home)]
            {
                hover(&mut shell, start);
                assert!(
                    shell.expect_text(word.into()).contains(&at)
                        && !shell.expect_text(other_word.into()).contains(&at)
                        && shell.expect_unclipped(other).contains(&at),
                    "{word} is visible inside the margin of {other}"
                );
                if at == upper {
                    hover(&mut shell, upper);
                    shell.expect_words("Goes home?");
                    shell.capture_step(&format!("{host}-canvas__crossing-short-{order}"));
                }
                shell.click_at(at);
                shell.expect_focus(arrow);
                shell.press("enter ctrl-a ctrl-c");
                shell.expect_unclipped("Save label");
                shell.expect_clipboard(word, "edit the words under the pointer");
                let side = if at == upper { "upper" } else { "lower" };
                shell.capture_step(&format!("{host}-canvas__crossing-{order}-{side}"));
                shell.press("ctrl-escape shift-escape");
            }
            hover(&mut shell, start);
            shell.expect_words("Goes home?");
            hover(&mut shell, lower);
            shell.expect_words("Owes");
            assert!(!shell.shows_text("Goes home?"), "hover moved to Owes");
            assert_eq!(read(&mut shell, BOARD), original);

            // Only the two margins overlap on the way to the question mark.
            let mut margins = doc.clone();
            margins["nodes"][0]["x"] = json!(140);
            margins["nodes"][1]["x"] = json!(140);
            margins["nodes"][1]["y"] = json!(200);
            margins["nodes"][2]["y"] = json!(80);
            margins["nodes"][3]["y"] = json!(80);
            let margins = margins.to_string();
            write(&mut shell, BOARD, &margins);
            shell.focus_window_again();
            let middle = shell.expect_unclipped(short).center();
            let start = middle - point(px(0.), px(13.));
            let margin = middle + point(px(10.), px(-10.));
            let end = middle + point(px(30.), px(-4.));
            hover(&mut shell, start);
            for (arrow, words) in [home, owes] {
                assert!(shell.expect_unclipped(arrow).contains(&margin));
                assert!(!shell.expect_text(words.into()).contains(&margin));
            }
            assert!(shell.expect_text("Goes home?".into()).contains(&end));
            hover(&mut shell, margin);
            shell.capture_step(&format!("{host}-canvas__margin-{order}"));
            assert!(
                shell.shows_text("Goes home?"),
                "lost the label in the shared margin"
            );
            hover(&mut shell, end);
            shell.expect_words("Goes home?");
            shell.click_at(end);
            shell.expect_focus(short);
            shell.press("escape");
            hover(&mut shell, start);
            hover(&mut shell, margin);
            shell.button_at(margin, gpui::MouseButton::Right, Default::default());
            shell.click(Query::menu("Edit label"));
            shell.press("ctrl-a ctrl-c");
            shell.expect_clipboard("Goes home?", "the revealed arrow owns the shared margin");
            shell.press("ctrl-escape shift-escape");
            assert_eq!(read(&mut shell, BOARD), margins);
            doc["edges"].as_array_mut().unwrap().reverse();
        }
    }
}

/// A long note and a copy of a large card are higher than the picker, and cover no other card.
#[test]
fn a_high_card_finds_a_place_of_its_own_height() {
    let mut shell = world("world-canvas-high-card", 1200., 1080.);
    let long = (1..=40).map(|n| format!("Tide {n} turned.\n\n"));
    write(&mut shell, "Setting.md", &long.collect::<String>());
    // Free space for the picker right of the first card, and not for a card of 400 px.
    let text = |id: &str, x: i32, y: i32, width: i32, height: i32| json!({"id": id, "type": "text", "text": id, "x": x, "y": y, "width": width, "height": height});
    let nodes = json!([text("High", 0, 0, 276, 390), text("Low", 312, 340, 276, 80),]);
    let original = json!({"nodes": nodes, "edges": []}).to_string();
    write(&mut shell, BOARD, &original);
    shell.reload_index(None);
    shell.choose_menu("More actions for Low water", "Reload canvases");
    let apart = |shell: &mut Shell, why: &str| {
        let board = board(shell);
        let (new, others) = board.cards().split_last().unwrap();
        assert_eq!(others.len(), 2);
        assert!(new.height >= 360, "{why}: {}", new.height);
        for card in others {
            let clear = new.x >= card.x + card.width
                || card.x >= new.x + new.width
                || new.y >= card.y + card.height
                || card.y >= new.y + new.height;
            assert!(clear, "{why} covers {}", card.id);
        }
    };
    shell.click("Canvas item High");
    shell.click("Add note");
    shell.insert_text("Setting");
    shell.press("enter");
    apart(&mut shell, "a long note");
    for (key, why) in [("ctrl-d", "a copy"), ("ctrl-v", "a long paste")] {
        shell.press("ctrl-z");
        shell.click("Canvas item High");
        if key == "ctrl-v" {
            shell.clip("Tide\n".repeat(30));
        }
        shell.press(key);
        shell.press("escape");
        apart(&mut shell, why);
    }
}
