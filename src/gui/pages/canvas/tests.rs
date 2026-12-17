use crate::fixtures::Seed;
use crate::gui::harness::{Shell, layout, pointer};
use crate::gui::kit;
use crate::gui::pages::sessions::tests::{
    new_session, new_session_on_page, note_words, session_file,
};
use serde_json::json;
use splat::character::stable_id;
use splat_campaign::file_batch::outside;
use std::fs;

const BOARD: &str = "Canvases/Low water.canvas";
const MARA: &str = "Notes/Mara Venn.md";
const DRAFT: &str = "## Before the vote\n\nAsk the ferryman about Mara";

/// An existing campaign canvas. Some cards need a wider or taller window to come into view.
fn low_water(shell: &mut Shell) {
    let dir = shell.campaign().path;
    let mut cards = Vec::new();
    for (id, name, x, y, kind, text) in [
        (
            "mara",
            "Mara Venn",
            0,
            0,
            "npc",
            "She needs one more vote before the tide turns.",
        ),
        (
            "reach",
            "Fallow Reach",
            312,
            0,
            "location",
            "Only the ferry crosses the floodplain.",
        ),
        (
            "vote",
            "The council vote",
            624,
            0,
            "storyline",
            "The council meets at the second bell.",
        ),
        (
            "guild",
            "Iron Factors",
            0,
            312,
            "faction",
            "Mara bought the iron on credit.",
        ),
        (
            "quay",
            "Old quay",
            312,
            312,
            "location",
            "Two barges arrived at dawn.",
        ),
        (
            "ledger",
            "The missing cargo",
            624,
            312,
            "lore",
            "The ledger lists three barges.",
        ),
        (
            "ferry",
            "Ferry timetable",
            0,
            624,
            "lore",
            "The last crossing leaves at dusk.",
        ),
        (
            "witness",
            "Nell",
            0,
            936,
            "npc",
            "She saw the third barge at the weir.",
        ),
        (
            "toll",
            "Bridge toll",
            1248,
            0,
            "lore",
            "The bridge keeper charges by weight.",
        ),
    ] {
        let file = format!("Notes/{name}.md");
        let note = stable_id(&file);
        let fields = if file == MARA {
            "splat_in: '[[Old quay]]'\nsplat_home: '[[Fallow Reach]]'\nsplat_part_of: ['[[Iron Factors]]']\n"
        } else {
            ""
        };
        outside::write(
            dir.join(&file),
            format!("---\nsplat_schema: 2\nsplat_id: {note}\nsplat_kind: world\nsplat_name: {name}\nsplat_type: {kind}\n{fields}---\n\n{text}\n"),
        )
        .unwrap();
        cards.push(json!({
            "id": id, "type": "file", "file": file, "splatNoteId": note,
            "x": x, "y": y, "width": 276, "height": 280
        }));
    }
    fs::create_dir_all(dir.join("Canvases")).unwrap();
    let board = json!({
        "nodes": cards,
        "edges": [{"id": "trip", "fromNode": "mara", "toNode": "reach", "label": "Goes home?"}]
    });
    outside::write(dir.join(BOARD), board.to_string()).unwrap();
    shell.reload_index(Some(stable_id(MARA)));
    shell.update_and_notify(|root| root.app.sessions.gv_note_set(DRAFT));
}

#[test]
fn canvas_layout() {
    let views = layout(
        "session-canvas",
        Seed::Campaign,
        |shell| {
            new_session_on_page(shell, "Low water");
            low_water(shell);
            shell.choose_menu("Left panel view", "Canvas");
        },
        |shell| {
            shell.expect_unclipped("Insert link to Mara Venn");
            shell.expect_unclipped("Open Mara Venn in World");
            shell.expect_unclipped("Note text");
            let count = kit::probe::whole_targets("Card ", shell.expect_unclipped("Canvas area"));
            controls(shell, "session", 9);
            count
        },
    );
    assert!(
        views.desktop > views.narrow && views.full_4k > views.tall,
        "more width reveals additional card titles: {views:?}"
    );
    assert!(
        views.tall > views.desktop && views.narrow > views.minimum,
        "more height reveals additional card titles: {views:?}"
    );
}

fn controls(shell: &mut Shell, host: &str, cards: usize) {
    let size = shell.size();
    let capture = |shell: &mut Shell, view: &str| {
        shell.capture(&format!(
            "{host}-canvas__{view}__{}x{}",
            f32::from(size.width),
            f32::from(size.height)
        ));
    };
    shell.click("More actions for Low water");
    capture(shell, "board-menu");
    shell.press("escape");
    shell.click("Overview");
    let count = kit::probe::whole_targets("Show card ", shell.expect_unclipped("Canvas area"));
    capture(shell, "overview");
    let source = shell.expect_unclipped("Show card Mara Venn").center();
    shell.pointer_batch(vec![pointer::hover(source)]);
    shell.wait(std::time::Duration::from_secs(1));
    capture(shell, "overview-links");
    assert!(
        shell.has_text(|text| text.contains("Goes home?")),
        "overview shows the link from Mara"
    );
    assert_eq!(count, cards, "every card fits in Overview at {size:?}");
    shell.click("Show card Mara Venn");
    shell.expect_unclipped("Card Mara Venn");
    shell.right_click("Card Mara Venn");
    for action in [
        "Copy note",
        "Copy note file",
        "Copy note link",
        "Remove from canvas",
    ] {
        shell.expect_unclipped(kit::probe::Query::menu(action));
    }
    capture(shell, "card-menu");
    shell.press("escape");
    shell.click("Cards");
    shell.insert_text("faction");
    let field = shell.expect_unclipped("Find by name, type or file");
    let area = shell.expect_unclipped("Canvas area");
    assert!(
        field.right() < area.right() - crate::gui::theme::SCROLL_BAR_WIDTH,
        "the card picker clears the canvas scroll bar at {size:?}"
    );
    capture(shell, "cards");
    shell.press("escape escape");
    shell.click("Add note");
    capture(shell, "add");
    assert!(
        !shell.has_target("Draw arrow") && !shell.has_target("Remove from canvas"),
        "search must not offer commands for the previous selection"
    );
    shell.insert_text("The winter market");
    shell.expect_unclipped("Create note");
    shell.expect_unclipped("Create by type");
    shell.expect_unclipped("Place for new note");
    shell.click("Create by type");
    for kind in crate::world::BUILTINS {
        shell.expect_unclipped(kind.command);
    }
    shell.expect_unclipped("Another type…");
    assert!(shell.shows_text("World history · Events/"));
    capture(shell, "types");
    shell.click("Another type…");
    shell.expect_unclipped("Find or enter a type");
    capture(shell, "custom");
    shell.press("escape");
    shell.expect_unclipped("Find or create a note");
    shell.click("Cancel");
    let area = shell.expect_unclipped("Canvas area");
    let source = shell.expect_unclipped("Card Mara Venn").origin;
    let body = shell.expect_unclipped("Edit Mara Venn").origin;
    shell.click("Draw arrow");
    shell.expect_unclipped("Choose target");
    assert_eq!(shell.expect_unclipped("Canvas area"), area);
    assert_eq!(shell.expect_unclipped("Card Mara Venn").origin, source);
    assert_eq!(shell.expect_unclipped("Edit Mara Venn").origin, body);
    capture(shell, "choose-target");
    shell.click("Choose target");
    shell.insert_text("Iron Factors");
    shell.press("enter");
    shell.expect_unclipped("Arrow label (optional)");
    shell.expect_unclipped("Add arrow");
    assert_eq!(shell.expect_unclipped("Canvas area"), area);
    assert_eq!(shell.expect_unclipped("Card Mara Venn").origin, source);
    assert_eq!(shell.expect_unclipped("Edit Mara Venn").origin, body);
    capture(shell, "arrow-label");
    if size.width >= gpui::px(1920.) {
        let target = shell.expect_unclipped("Card Iron Factors");
        let label = shell.expect_unclipped("Arrow label (optional)");
        let delta = label.center() - target.center();
        assert!(
            f32::from(delta.x).hypot(f32::from(delta.y)) < 420.,
            "{host} arrow label stays near its target at {size:?}"
        );
    }
    shell.press("escape");
}

#[test]
fn canvas_preparation() {
    let mut shell = Shell::sized("session-canvas-prep", Seed::Campaign, 1920., 1080.);
    new_session_on_page(&mut shell, "The crossing");
    let playing = shell.selected_session();
    let live_file = session_file(&mut shell);
    shell.click_through(&["Play session", "Prep"]);
    new_session(&mut shell, "Low water");
    low_water(&mut shell);
    let live = fs::read(&live_file).unwrap();
    let dir = shell.campaign().path;
    let mara = dir.join(MARA);
    let canvas = dir.join(BOARD);
    let original = fs::read(&canvas).unwrap();

    shell.click("Note text");
    shell.press("ctrl-end shift-left shift-left shift-left shift-left");
    shell.choose_menu("Left panel view", "Canvas");
    shell.click("Edit Mara Venn");
    shell.press("ctrl-end enter");
    shell.type_text("Nell has the ledger.");
    shell.right_click("Card Mara Venn");
    shell.click("Copy note");
    assert!(
        shell
            .clipboard_text()
            .unwrap()
            .trim_end()
            .ends_with("Nell has the ledger.")
    );
    shell.click("Canvas note text");
    shell.press("ctrl-s");
    shell.click("Insert link to Mara Venn");
    assert_eq!(
        note_words(&mut shell),
        DRAFT.replace("Mara", "[[Mara Venn|Mara]]"),
        "the link uses the draft selection held across card editing"
    );
    shell.press("ctrl-z");
    let edited = fs::read_to_string(&mara).unwrap();
    assert!(
        note_words(&mut shell) == DRAFT
            && edited.contains("Nell has the ledger.")
            && shell.read_app(|app| app.sessions.current()) == playing
            && fs::read(&live_file).unwrap() == live,
        "Undo restores only the visible draft and keeps the card edit and live session"
    );
    shell.press("ctrl-end");
    shell.click("Insert link to Mara Venn");
    assert_eq!(note_words(&mut shell), format!("{DRAFT} [[Mara Venn]]"));
    shell.press("ctrl-z");
    assert_eq!(note_words(&mut shell), DRAFT, "Undo includes the separator");
    shell.press("ctrl-a");
    shell.click("Insert link to Mara Venn");
    assert!(
        note_words(&mut shell) == DRAFT
            && shell.has_text(|line| line.contains("Select words on one line")),
        "a multiline selection cannot be replaced by a link"
    );
    shell.click("Open Mara Venn in World");
    assert_eq!(
        shell.read(super::super::world::reading),
        Some(stable_id(MARA))
    );
    shell.press("alt-left");
    shell.expect_unclipped("Insert link to Mara Venn");
    assert_eq!(note_words(&mut shell), DRAFT);

    // Layout and Place have different owners, even when the arrow ends at the new place.
    shell.click("Card Mara Venn");
    let title = shell.expect_unclipped("Card Mara Venn").left();
    shell.key_down("right");
    shell.key_down("right");
    assert_eq!(
        shell.expect_unclipped("Card Mara Venn").left(),
        title + gpui::px(32.)
    );
    assert_eq!(
        fs::read(&canvas).unwrap(),
        original,
        "a held key only moves the preview"
    );
    shell.key_up("right");
    assert_eq!(
        shell.expect_unclipped("Card Mara Venn").left(),
        title + gpui::px(32.)
    );
    shell.press("ctrl-z");
    assert_eq!(
        fs::read(&canvas).unwrap(),
        original,
        "Undo reverses the whole move"
    );
    shell.press("right");
    let moved = fs::read(&canvas).unwrap();
    let board: serde_json::Value = serde_json::from_slice(&moved).unwrap();
    assert!(
        board["nodes"][0]["x"] == 16
            && board["edges"][0]["label"] == "Goes home?"
            && fs::read_to_string(&mara).unwrap() == edited,
        "moving a card changes its position and keeps the question and the note"
    );
    shell.type_in("Change Place", "Fallow Reach");
    shell.press("enter");
    let home = fs::read_to_string(&mara).unwrap();
    assert!(
        home.lines()
            .any(|line| line.starts_with("splat_in:") && line.contains("Fallow Reach"))
            && home.contains("splat_home: '[[Fallow Reach]]'")
            && home.contains("splat_part_of: ['[[Iron Factors]]']")
            && fs::read(&canvas).unwrap() == moved,
        "Place alone changes when Mara goes home"
    );

    // Neither Undo belongs to the other campaign, even on a canvas with the same name.
    let first = shell.campaign().id;
    let second = shell.read_app(|app| {
        app.campaigns
            .all()
            .iter()
            .find(|c| c.id != first)
            .unwrap()
            .clone()
    });
    let other = second.path.join(BOARD);
    fs::create_dir_all(second.path.join("Canvases")).unwrap();
    outside::write(&other, r#"{"nodes":[{}]}"#).unwrap();
    shell.update_and_notify(|root| root.app.campaigns.choose(Some(second.id)));
    new_session_on_page(&mut shell, "High water");
    shell.choose_menu("Left panel view", "Canvas");
    shell.click_through(&["New canvas", "Cancel"]);
    assert!(
        shell.has_text(|line| line.contains("Low water.canvas")),
        "a failed read still names the file after cancelling another action"
    );
    outside::write(&other, "{}").unwrap();
    shell.click("Reload canvases");
    assert!(
        shell.has_target("Add note") && !shell.has_text(|line| line.contains("Low water.canvas")),
        "the repaired canvas replaces the read fault"
    );
    shell.update_and_notify(|root| root.app.campaigns.choose(Some(first)));
    shell.click("Session");
    shell.choose_menu("Left panel view", "Canvas");
    shell.click("Card Mara Venn");
    shell.click("Undo move card");
    assert!(
        fs::read(&canvas).unwrap() == original && fs::read_to_string(&mara).unwrap() == home,
        "undoing a card move restores its canvas and leaves Place alone"
    );
    shell.click("Undo change to Place");
    assert_eq!(
        fs::read_to_string(&mara).unwrap(),
        edited,
        "Place Undo keeps the new prose"
    );

    // A sync copy is searchable under a temporary ID. Never save that ID on the board.
    let copy = shell.campaign().path.join("Notes/Copy.md");
    outside::write(&copy, &edited).unwrap();
    shell.reload_index(None);
    shell.click("Add note");
    shell.insert_text("Mara Venn");
    shell.press("enter");
    assert!(
        shell.has_target("Find or create a note")
            && !shell.has_text(|line| line.contains("shares an ID"))
    );
    shell.click("Mara Venn · NPC · Notes/Mara Venn.md");
    assert!(
        shell.has_text(|line| line.contains("shares an ID"))
            && fs::read(&canvas).unwrap() == original,
        "choosing a sync copy names the conflict without adding a broken card"
    );
    shell.click("Cancel");
    outside::write(
        &copy,
        edited.replace(&stable_id(MARA).to_string(), &stable_id("copy").to_string()),
    )
    .unwrap();

    // A sync reused Mara’s path for another entry with the same name.
    let replacement = stable_id("another Mara");
    outside::write(
        &mara,
        edited.replace(&stable_id(MARA).to_string(), &replacement.to_string()),
    )
    .unwrap();
    shell.reload_index(Some(replacement));
    assert!(
        shell.has_target("Reconnect")
            && !shell.has_target("Insert link to Mara Venn")
            && !shell.has_target("Open Mara Venn in World"),
        "a reused path needs reconnection"
    );
    let broken = shell.expect_unclipped("Card Notes/Mara Venn.md");
    shell.pointer_batch(vec![pointer::hover(broken.center())]);
    shell.wait(std::time::Duration::from_secs(1));
    assert!(
        shell.has_text(|line| line.contains("Enter opens Reconnect")),
        "a missing title explains Enter"
    );
    shell.click("Reconnect");
    shell.expect_unclipped("Find a World note");
    shell.insert_text("A fresh note");
    shell.expect_no_target("Create note", "Reconnect needs an existing file");
    shell.click("Cancel");
    // The actual note has moved to another path. Even a unique ID is
    // only a suggestion until the DM picks it.
    outside::write(&copy, edited.replace("Mara Venn", "Mara Fell")).unwrap();
    shell.reload_index(Some(stable_id(MARA)));
    shell.click("Reconnect");
    assert!(shell.read(|root| root.pages.canvas.actions.words() == "Mara Fell"));
    assert_eq!(fs::read(&canvas).unwrap(), original);
    shell.press("enter");
    let reconnected = crate::canvas::Board::open(&shell.campaign().path, "Low water").unwrap();
    assert_eq!(reconnected.card("mara").unwrap().file, "Notes/Copy.md");
    let repaired = shell.expect_unclipped("Card Mara Fell");
    shell.pointer_batch(vec![pointer::hover(repaired.center())]);
    shell.wait(std::time::Duration::from_secs(1));
    assert!(
        shell.has_text(|line| line.contains("Enter edits")),
        "a reconnected title explains Enter"
    );
    shell.click("Edit Mara Fell");
    shell.press("ctrl-end");
    shell.type_text(" Local.");
    let changed = fs::read_to_string(&copy).unwrap() + " Outside.";
    outside::write(&copy, &changed).unwrap();
    shell.press("ctrl-s");
    shell.type_text(" Still local.");
    assert!(
        shell.has_target("Choose in Lookup")
            && shell
                .read_app(|app| app.world_notes.texts().words(first, stable_id(MARA)))
                .is_some_and(|body| body.ends_with(" Local. Still local."))
            && fs::read_to_string(&copy).unwrap() == changed,
        "typing on the card survives a sync conflict without replacing the outside edit"
    );
}

#[test]
fn canvas_creation() {
    let mut shell = Shell::new("session-canvas-new", Seed::World);
    new_session_on_page(&mut shell, "Low water");
    let draft = note_words(&mut shell);
    shell.choose_menu("Left panel view", "Canvas");
    shell.click("New canvas");
    shell.type_text("Low water");
    shell.press("enter");
    let area = shell.bounds("Canvas area");
    shell.press("enter");
    shell.expect_unclipped("Find or create a note");
    shell.capture("session-canvas__first-note__1200x800");
    assert!(
        area.is_some_and(|before| shell.bounds("Canvas area") == Some(before)),
        "search keeps the empty board in place"
    );
    let picker = shell.bounds("New card position");
    shell.type_text("inner sea");
    shell.press("enter");
    shell.expect_no_target(
        "Canvas card Setting",
        "a prose hit needs an explicit choice",
    );
    assert!(
        shell.has_target("Create note")
            && shell.read(|root| root.pages.canvas.actions.words() == "inner sea")
    );
    shell.press("down");
    shell.reload_index(None);
    shell.press("enter");
    // The probes measure inside the borders.
    use crate::gui::theme::{FOCUS_WIDTH, HAIRLINE_WIDTH};
    assert!(
        shell
            .bounds("Canvas card Setting")
            .is_some_and(|card| { picker == Some(card.dilate(FOCUS_WIDTH - HAIRLINE_WIDTH)) }),
        "the first note replaces the picker in place"
    );
    shell.press("enter");
    assert!(
        shell.has_target("Canvas note text"),
        "Enter edits the card just added from search"
    );
    shell.press("escape");
    shell.click("Add note");
    shell.type_text("Missing cargo");
    shell.choose_menu("Create by type", "Create storyline");
    shell.insert_text("A barge missed the tide.");
    shell.press("ctrl-s");
    shell.click_through(&["Draw arrow", "Card Setting"]);
    shell.type_text("Lost here?");
    shell.right_click("Card Setting");
    shell.press("end enter");
    shell.expect_no_target("Add arrow", "the destination is no longer on the board");
    shell.choose_menu("Resume arrow", "Lost here?");
    assert!(
        shell.has_text(|text| text.contains("Missing card")),
        "resume names the missing endpoint"
    );
    shell.press("escape");
    shell.click("Undo remove card");
    shell.choose_menu("Resume arrow", "Lost here?");
    shell.press("enter");

    let dir = shell.campaign().path;
    let path = "Storylines/Missing cargo.md";
    let story = fs::read_to_string(dir.join(path)).unwrap();
    let saved = crate::canvas::Board::open(&dir, "Low water").unwrap();
    assert!(
        story.contains("splat_type: storyline")
            && story.contains("## Party plan\n\nA barge missed the tide.\n\n## Waiting for")
            && note_words(&mut shell) == draft
            && saved.edges().iter().any(|edge| {
                edge.label == "Lost here?"
                    && saved.card(&edge.from).is_some_and(|card| card.file == path)
                    && saved
                        .card(&edge.to)
                        .is_some_and(|card| card.file == "Setting.md")
            }),
        "the new storyline keeps its prose and points to the note found by its body"
    );

    let timeline = shell.read_app(|app| app.timeline.events().len());
    shell.click("Add note");
    shell.type_text("The great flood");
    shell.click("Create by type");
    shell.press("e enter");
    shell.capture("session-canvas__new-event__1200x800");
    shell.expect_unclipped("Canvas note text");
    shell.insert_text("The river changed course.");
    shell.press("ctrl-s");
    let saved = crate::canvas::Board::open(&dir, "Low water").unwrap();
    let event = saved.cards().last().unwrap();
    let text = fs::read_to_string(dir.join(&event.file)).unwrap();
    assert!(
        event.note_id.is_some()
            && text.contains("splat_type: event")
            && text.contains("## What happened\n\nThe river changed course.\n\n## Causes")
            && shell.shows_text("Event")
            && note_words(&mut shell) == draft
            && shell.read_app(|app| app.timeline.events().len()) == timeline,
        "the card edits a World event and leaves the draft and play Timeline alone"
    );
    shell.click("Open The great flood in World");
    assert_eq!(shell.read(super::super::world::reading), event.note_id);
    shell.press("alt-left");
    for (name, kind, expected) in [
        (
            "Luna",
            crate::world::WorldDefinition::NPC,
            "# Luna\n\nWears red.\n\n## Appearance",
        ),
        (
            "Ferrymen",
            crate::world::WorldDefinition::ORGANIZATION,
            "## Purpose\n\nWears red.",
        ),
    ] {
        shell.click("Add note");
        shell.insert_text(name);
        shell.choose_menu("Create by type", kind.command);
        shell.insert_text("Wears red.");
        shell.press("ctrl-s");
        let board = crate::canvas::Board::open(&dir, "Low water").unwrap();
        let card = board.cards().last().unwrap();
        let text = fs::read_to_string(dir.join(&card.file)).unwrap();
        assert!(
            text.contains(&format!("splat_type: {}", kind.key)) && text.contains(expected),
            "{name} starts in its World template"
        );
    }
    let templates = dir.join("Sessions/Templates");
    fs::create_dir_all(&templates).unwrap();
    outside::write(templates.join("NPC.md"), "## Rumour\n\n## Secrets\n").unwrap();
    shell.reload_index(None);
    shell.click("Add note");
    shell.type_text("Mira");
    shell.choose_menu("Create by type", "Create NPC");
    shell.insert_text("Serves the queen.");
    shell.press("ctrl-s");
    let board = crate::canvas::Board::open(&dir, "Low water").unwrap();
    let card = board.cards().last().unwrap();
    let text = fs::read_to_string(dir.join(&card.file)).unwrap();
    assert!(
        text.contains("## Rumour\n\nServes the queen.\n\n## Secrets"),
        "a campaign NPC template keeps its first prompt"
    );
    // The index can finish loading a new card after the DM returns to the draft.
    shell.update(|root, window, cx| {
        root.pages.canvas.mode = super::Mode::Editing(super::note::State::New);
        super::super::sessions::note::visible_editor(root)
            .unwrap()
            .focus(window, cx);
        cx.notify();
    });
    shell.insert_text("Ask about the river.");
    assert!(note_words(&mut shell).contains("Ask about the river."));
}

#[test]
fn world_canvas_navigation() {
    let mut shell = Shell::new("world-canvas-navigation", Seed::Campaign);
    low_water(&mut shell);
    let dir = shell.campaign().path;
    let mut board = crate::canvas::Board::open(&dir, "Low water").unwrap();
    board.connect("reach", "mara", "Who lives here?").unwrap();
    let original = fs::read(dir.join(BOARD)).unwrap();
    shell.click_through(&["World", "Canvases"]);
    let note = fs::read(dir.join(MARA)).unwrap();
    let body = shell.expect_unclipped("Edit Fallow Reach");
    shell.click("Card Fallow Reach");
    assert_eq!(
        shell.expect_unclipped("Edit Fallow Reach").top(),
        body.top(),
        "Place must not move the prose"
    );
    shell.press("ctrl-alt-down");
    assert!(shell.read(|root| super::selected(root) == Some("quay")));
    shell.press("ctrl-alt-up");
    assert!(shell.read(|root| super::selected(root) == Some("reach")));
    assert_eq!(fs::read(dir.join(BOARD)).unwrap(), original);
    shell.press("a");
    shell.expect_unclipped("Find by name, type or file");
    shell.press("escape");
    shell.click("Cancel");
    shell.right_click("Edit Mara Venn");
    shell.click("Copy note link");
    assert_eq!(shell.clipboard_text().as_deref(), Some("[[Mara Venn]]"));
    shell.right_click("Card Mara Venn");
    shell.click("Copy note file");
    assert!(shell.inspect(|cx| matches!(
        cx.read_from_clipboard().unwrap().entries.as_slice(),
        [gpui::ClipboardEntry::ExternalPaths(files)] if files.paths() == [dir.join(MARA)]
    )));
    shell.click("Card Mara Venn");
    shell.press("shift-f10 enter");
    assert_eq!(
        shell.clipboard_text().unwrap().trim(),
        "She needs one more vote before the tide turns."
    );
    shell.click("Card Fallow Reach");
    shell.right_click("Edit Mara Venn");
    shell.press("end enter");
    let removed = crate::canvas::Board::open(&dir, "Low water").unwrap();
    let without_mara = fs::read(dir.join(BOARD)).unwrap();
    assert!(
        removed.card("mara").is_none()
            && removed.card("reach").is_some()
            && removed.edges().is_empty()
    );
    assert_eq!(fs::read(dir.join(MARA)).unwrap(), note);
    shell.click("Undo remove card");
    assert_eq!(fs::read(dir.join(BOARD)).unwrap(), original);
    shell.click("Card Mara Venn");
    shell.press("delete");
    assert!(shell.read(|root| super::selected(root) == Some("reach")));
    shell.press("enter");
    shell.expect_unclipped("Canvas note text");
    shell.press("escape");
    assert_eq!(
        fs::read(dir.join(BOARD)).unwrap(),
        without_mara,
        "Delete on the title removes the same card as the menu"
    );
    assert_eq!(fs::read(dir.join(MARA)).unwrap(), note);
    shell.press("ctrl-z");
    assert_eq!(fs::read(dir.join(BOARD)).unwrap(), original);
    for step in 0..20 {
        let (link, id) = if step % 2 == 0 {
            ("Goes home? · Fallow Reach", "reach")
        } else {
            ("Who lives here? · Mara Venn", "mara")
        };
        let at = shell.expect_unclipped(link).center();
        shell.click_at(at);
        assert!(shell.read(|root| super::selected(root) == Some(id)));
        if step == 0 || step == 19 {
            shell.capture(&format!("world-canvas__follow-{step}"));
        }
    }
    shell.press("enter");
    shell.expect_unclipped("Canvas note text");
    shell.press("ctrl-home delete");
    shell.expect_unclipped("Canvas note text");
    assert_eq!(fs::read(dir.join(BOARD)).unwrap(), original);
    shell.press("ctrl-z");
    shell.press("escape");
    shell.click("Card Fallow Reach");
    shell.click("Edit label · Goes home? · Fallow Reach");
    shell.replace_in("Arrow label (optional)", "Went home");
    shell.press("enter");
    shell.expect_unclipped("Went home · Fallow Reach");
    shell.click("Undo change to arrow label");
    assert_eq!(
        fs::read(dir.join(BOARD)).unwrap(),
        original,
        "editing a label preserves both endpoints and has exact Undo"
    );
    shell.click("Remove arrow · Goes home? · Fallow Reach");
    assert!(shell.read(|root| super::selected(root) == Some("mara")));
    shell.click("Undo remove arrow");
    shell.press("ctrl-n");
    shell.expect_unclipped("Find or create a note");
    shell.type_text("Beacon");
    shell.click("Card Mara Venn");
    shell.press("ctrl-n");
    shell.expect_unclipped("Find or create a note");
    assert!(shell.read(|root| root.pages.canvas.actions.words() == "Beacon"));
    shell.click("Cancel");
    shell.click("Cards");
    shell.insert_text("faction");
    shell.press("enter");
    shell.expect_unclipped("Card Iron Factors");
    assert!(shell.read(|root| super::selected(root) == Some("guild")));
    shell.click("Cards");
    shell.insert_text("Bridge toll");
    shell.press("enter");
    let toll = shell.expect_unclipped("Card Bridge toll");
    shell.press("enter");
    assert!(
        shell.has_target("Canvas note text"),
        "picking a card leaves its title ready to edit"
    );
    shell.press("ctrl-home right right right escape");
    shell.click("Add note");
    shell.expect_unclipped("Card Bridge toll");
    shell.click("Cancel");
    assert_eq!(shell.expect_unclipped("Card Bridge toll"), toll);
    shell.press("enter");
    assert!(
        shell.has_target("Canvas note text"),
        "Cancel restores the title keyboard"
    );
    shell.press("ctrl-shift-home ctrl-c");
    assert_eq!(
        shell.clipboard_text().as_deref(),
        Some("The"),
        "returning to this card preserved its caret"
    );
    // A press in the temporary view must also land in the reading view.
    shell.press("escape");
    shell.click("Add note");
    let at = shell.expect_unclipped("Canvas area").center();
    shell.scroll(
        at,
        gpui::ScrollDelta::Pixels(gpui::point(gpui::px(1800.), gpui::px(0.))),
        gpui::Modifiers {
            alt: true,
            ..Default::default()
        },
    );
    let edit = shell.expect_unclipped("Edit Mara Venn").center();
    shell.click_at(edit);
    shell.expect_unclipped("Canvas note text");
    shell.expect_unclipped("Card Mara Venn");
    assert_eq!(fs::read(dir.join(BOARD)).unwrap(), original);
}

#[test]
fn world_canvas_layout() {
    let views = layout(
        "world-canvas",
        Seed::World,
        |shell| {
            low_water(shell);
            // In World the canvas also has the space the session draft would occupy.
            let mut board =
                crate::canvas::Board::open(&shell.campaign().path, "Low water").unwrap();
            board.add("Setting.md", None, 1920, 0, 276, 280).unwrap();
            board
                .add("Powers/Verori.md", None, 0, 1248, 276, 280)
                .unwrap();
            shell.click_through(&["World", "Canvases"]);
        },
        |shell| {
            shell.expect_unclipped("Add note");
            let titles = kit::probe::whole_targets("Card ", shell.expect_unclipped("Canvas area"));
            controls(shell, "world", 11);
            shell.click("Add note");
            shell.insert_text("type:npc ");
            let size = shell.size();
            shell.capture(&format!(
                "world-canvas__filter__{}x{}",
                f32::from(size.width),
                f32::from(size.height)
            ));
            shell.expect_unclipped("Find or create a note");
            let picker = shell
                .expect_unclipped("Canvas note picker")
                .dilate(crate::gui::theme::HAIRLINE_WIDTH);
            let beside = kit::probe::whole_targets_where(
                "Card ",
                shell.expect_unclipped("Canvas area"),
                |title| !picker.intersects(&title),
            );
            shell.expect_unclipped("Card Mara Venn");
            assert!(shell.shows_text("On canvas"));
            (titles, beside)
        },
    );
    assert!(
        views.desktop.0 > views.narrow.0 && views.full_4k.0 > views.tall.0,
        "a wider World canvas reveals more card titles: {views:?}"
    );
    assert!(
        views.narrow.0 > views.minimum.0 && views.tall.0 > views.desktop.0,
        "a taller World canvas reveals more card titles: {views:?}"
    );
    assert!(
        views.minimum.1 < views.narrow.1
            && views.narrow.1 < views.compact.1
            && views.compact.1 < views.desktop.1
            && views.desktop.1 < views.tall.1
            && views.tall.1 < views.full_4k.1,
        "a larger canvas keeps more titles beside the same search: {views:?}"
    );
}

#[test]
fn world_canvas_before_a_session() {
    let mut shell = Shell::sized("world-canvas-first", Seed::Campaign, 1920., 1080.);
    shell.click_through(&["World", "Canvases"]);
    for name in ["Crossing", "Low water"] {
        shell.click("New canvas");
        shell.type_text(name);
        shell.press("enter");
    }
    shell.click("Add note");
    assert!(shell.shows_text("Type a name to create your first note."));
    shell.type_text("Lighthouse");
    shell.click("Create note");
    shell.insert_text("The lantern is dark.");
    shell.press("ctrl-s");
    shell.click("Card Lighthouse");
    let dir = shell.campaign().path;
    let original = fs::read(dir.join(BOARD)).unwrap();
    shell.press("delete enter");
    shell.expect_unclipped("Find or create a note");
    shell.click("Cancel");
    shell.click("Undo remove card");
    assert_eq!(fs::read(dir.join(BOARD)).unwrap(), original);
    shell.click("Card Lighthouse");
    // Choose a position outside the width of the Session pane.
    let header = shell.expect_unclipped("Card Lighthouse").center();
    let across = shell.expect_unclipped("Canvas area").size.width * 0.75;
    let body = shell.expect_unclipped("Edit Lighthouse");
    let delta = gpui::point(across, gpui::px(83.));
    let to = header + delta;
    shell.hold_and_move(header, to);
    assert_eq!(shell.expect_unclipped("Card Lighthouse").center(), to);
    assert_eq!(shell.expect_unclipped("Edit Lighthouse"), body + delta);
    assert_eq!(fs::read(dir.join(BOARD)).unwrap(), original);
    shell.capture("world-canvas__drag__1920x1080");
    shell.press("escape");
    shell.release(to);
    assert_eq!(shell.expect_unclipped("Edit Lighthouse"), body);
    assert_eq!(fs::read(dir.join(BOARD)).unwrap(), original);
    shell.hold_and_move(header, to);
    shell.mouse(
        crate::gui::harness::MouseInput::Move,
        to,
        Default::default(),
    );
    let delay = std::time::Duration::from_secs(1);
    let hint = |words: &str| words.contains("Drag or use arrows");
    shell.wait(delay);
    shell.release(to);
    assert_eq!(shell.expect_unclipped("Edit Lighthouse"), body + delta);
    assert!(
        !shell.has_text(hint),
        "a held title has no pending tooltip on release"
    );
    shell.pointer_batch(vec![pointer::hover(to)]);
    shell.wait(delay);
    assert!(
        !shell.has_text(hint),
        "the title stays quiet until the pointer leaves"
    );
    shell.pointer_batch(vec![pointer::hover(body.center() + delta)]);
    shell.pointer_batch(vec![pointer::hover(to)]);
    shell.wait(delay);
    assert!(shell.has_text(hint), "a fresh hover shows the title hint");

    new_session_on_page(&mut shell, "The last ferry");
    shell.choose_menu("Left panel view", "Canvas");
    shell.expect_unclipped("Card Lighthouse");
    shell.expect_unclipped("Insert link to Lighthouse");
    assert!(
        shell.has_target("Remove from canvas") && shell.has_target("Undo move card"),
        "Session inherits the active board, selected card and its last action from World"
    );
    shell.click("World");
    assert!(
        shell.has_target("Card Lighthouse") && !shell.has_target("Insert link to Lighthouse"),
        "World never offers a link into a hidden draft"
    );
    shell.click("Undo move card");
    assert!(
        fs::read(dir.join(BOARD)).unwrap() == original
            && fs::read_to_string(dir.join("Notes/Lighthouse.md"))
                .unwrap()
                .contains("The lantern is dark."),
        "the board Undo survives both page changes and keeps the note created before prep"
    );
    shell.click("Open Lighthouse in World");
    assert!(shell.has_target("More actions for Lighthouse"));
    shell.press("alt-left");
    shell.expect_unclipped("Card Lighthouse");
    shell.press("enter");
    assert!(
        shell.has_target("Canvas note text"),
        "Back restores the card keyboard"
    );
}

#[test]
fn world_canvas_add_note() {
    let mut shell = Shell::new("world-canvas-find", Seed::Campaign);
    low_water(&mut shell);
    let dir = shell.campaign().path;
    let words = fs::read_to_string(dir.join(MARA))
        .unwrap()
        .replace("splat_type: npc", "splat_type: npc\naliases: [The Factor]");
    outside::write(dir.join(MARA), format!("{words}\nAsk [[Nell]].\n")).unwrap();
    shell.reload_index(Some(stable_id(MARA)));
    shell.click("World");
    shell.type_in("Search the world", "Mara Venn");
    shell.click_through(&["Canvases", "New canvas"]);
    shell.type_text("The ferry");
    shell.press("enter");
    shell.click("Outline");
    assert!(
        shell.read_app(|app| app.world_page.search() == "Mara Venn"),
        "returning from Canvases restores the previous World search"
    );
    shell.click_starting("Mara Venn · ");
    for _ in 0..2 {
        shell.click_through(&["More actions for Mara Venn", "Add to canvas"]);
        shell.click("Outline");
    }
    let board = crate::canvas::Board::open(&dir, "The ferry").unwrap();
    assert!(
        matches!(board.cards(), [card] if card.file == MARA),
        "adding a note from the reader twice reuses its placement on the chosen canvas"
    );
    let before = fs::read(dir.join("Canvases/The ferry.canvas")).unwrap();
    shell.click_through(&["More actions for Mara Venn", "Choose canvas…"]);
    shell.capture("world-canvas__destination__1200x800");
    shell.click("New canvas…");
    shell.type_text("Second crossing");
    shell.press("enter");
    assert!(
        matches!(crate::canvas::Board::open(&dir, "Second crossing").unwrap().cards(), [card] if card.file == MARA)
            && fs::read(dir.join("Canvases/The ferry.canvas")).unwrap() == before,
        "the destination alone gains a card"
    );
    shell.click_through(&["Outline", "More actions for Mara Venn", "Choose canvas…"]);
    shell.click("The ferry");
    shell.expect_unclipped("More actions for The ferry");
    shell.click("Add note");
    shell.insert_text("type:npc ");
    let search_only = |shell: &mut Shell| {
        !shell.has_target("Create note")
            && !shell.has_target("Create storyline")
            && !shell.has_target("Create by type")
    };
    let two_npcs = shell.has_target("Nell · NPC · Notes/Nell.md") && search_only(&mut shell);
    shell.insert_text("in:\"Old quay\" mentions:Nell vote");
    assert!(
        two_npcs
            && shell.has_target("Mara Venn · NPC · Notes/Mara Venn.md · On canvas")
            && !shell.has_target("Nell · NPC · Notes/Nell.md")
            && search_only(&mut shell),
        "filters narrow the canvas matches and never become titles, even with free text"
    );

    shell.press("down enter");
    shell.expect_no_target(
        "Find or create a note",
        "choosing a note reveals its placement",
    );
    shell.press("ctrl-n");
    assert!(
        shell.read(|root| root.pages.canvas.actions.words()
            == "type:npc in:\"Old quay\" mentions:Nell vote"),
        "resume the filter to collect another card"
    );
    // A note can leave the filter while its card and Lookup are both open.
    shell.click("Cancel");
    let ferry = dir.join("Canvases/The ferry.canvas");
    let before = fs::read(&ferry).unwrap();
    shell.click("Add note");
    shell.insert_text("Mara Venn");
    shell.click("Create by type");
    assert!(shell.has_text(|line| line.contains("Mara Venn.md already exists")));
    shell.press("escape");
    shell.click("Find or create a note");
    shell.press("enter");
    assert!(
        fs::read(&ferry).unwrap() == before && shell.has_target("Undo add card"),
        "finding a placed note keeps its only card and Undo"
    );
    shell.press("ctrl-n");
    shell.insert_text("The Factor");
    shell.expect_unclipped("Mara Venn · The Factor · NPC · Notes/Mara Venn.md · On canvas");
    shell.press("enter");
    shell.expect_no_target(
        "Find or create a note",
        "a unique alias finds the existing card",
    );
    assert_eq!(fs::read(&ferry).unwrap(), before);
    shell.press("ctrl-k");
    shell.insert_text(r#"in:"Old quay" type:npc"#);
    let found = shell.lookup_entry_name().as_deref() == Some("Mara Venn")
        && !shell.shows_text("Outside these results");
    let before = fs::read_to_string(dir.join(MARA)).unwrap();
    outside::write(
        dir.join(MARA),
        before.replace("[[Old quay]]", "[[Fallow Reach]]"),
    )
    .unwrap();
    shell.reload_index(Some(stable_id(MARA)));
    assert!(
        found
            && shell.lookup_entry_name().as_deref() == Some("Mara Venn")
            && shell.read_app(|app| app.lookup.match_count() == 0)
            && shell.shows_text("Outside these results"),
        "Lookup keeps the reader and explains when its only match moves away"
    );
}

#[test]
fn world_canvas_panning() {
    let mut shell = Shell::new("world-canvas-pan", Seed::Campaign);
    low_water(&mut shell);
    shell.click_through(&["World", "Canvases"]);
    shell.click("Card Mara Venn");
    let area = shell.expect_unclipped("Canvas area");
    let first = shell.expect_unclipped("Card Mara Venn");
    let start = gpui::point(area.left() + gpui::px(302.), first.center().y);
    let delta = gpui::point(gpui::px(127.), gpui::px(81.));
    let path = shell.campaign().path.join(BOARD);
    let original = fs::read(&path).unwrap();
    let before = shell.expect_unclipped("Card Old quay");
    shell.drag(start, start - delta);
    shell.expect_unclipped("Show selected card · Mara Venn");
    shell.click_through(&["Add note", "Cancel"]);
    shell.expect_unclipped("Show selected card · Mara Venn");
    shell.expect_unclipped("Draw arrow");
    assert_eq!(
        shell.expect_unclipped("Card Old quay").origin,
        before.origin - delta
    );
    shell.click_through(&["Overview", "Overview"]);
    assert_eq!(
        shell.expect_unclipped("Card Old quay").origin,
        before.origin - delta,
        "closing the overview keeps the reading position after a pan"
    );
    assert_eq!(fs::read(path).unwrap(), original);
    shell.click("Card Old quay");
    shell.press("shift-right");
    assert_eq!(
        shell.expect_unclipped("Card Old quay").left(),
        before.left() - delta.x + gpui::px(80.)
    );
}

#[test]
fn world_canvas_place_here() {
    use crate::gui::theme::{FOCUS_WIDTH, S, XS};
    use gpui::{point, px};
    let mut shell = Shell::new("world-canvas-place", Seed::World);
    low_water(&mut shell);
    let dir = shell.campaign().path;
    let mut board = crate::canvas::Board::open(&dir, "Low water").unwrap();
    board.move_card("witness", -64, -100).unwrap();
    let original = fs::read(dir.join(BOARD)).unwrap();
    shell.click_through(&["World", "Canvases"]);
    let origin = shell.expect_unclipped("Card Mara Venn").origin;
    let gap = origin + point(px(286.), px(0.));
    shell.drag(gap, gap - point(px(127.), px(81.)));
    // Revealing an added card can pan the board. Locate the same empty
    // point from the current position of its neighbour each time.
    let beside_quay = |shell: &mut Shell| {
        let marker = shell.expect_unclipped("Card Old quay").origin;
        marker - point(S + FOCUS_WIDTH, XS + FOCUS_WIDTH) + point(px(624.), px(0.))
    };
    let at = beside_quay(&mut shell);
    shell.click_at_count(at, 2);
    shell.click("Cancel");
    let quay = shell.bounds("Card Old quay");
    shell.click_at_count(at, 2);
    shell.expect_unclipped("Find or create a note");
    let preview = shell.bounds("Card Old quay");
    assert!(
        quay.is_some_and(|before| preview == Some(before)),
        "opening the picker moved Old quay from {quay:?} to {preview:?}"
    );
    shell.capture("world-canvas__placement__1200x800");
    shell.expect_unclipped("Canvas note picker");
    shell.expect_no_target(
        "New card position",
        "a picker shifted away from the click must not mark a false destination",
    );
    shell.insert_text("Setting");
    let between = shell.expect_unclipped("Card Old quay").origin - point(px(24.), px(0.));
    shell.click_at_count(between, 2);
    shell.expect_unclipped("New card position");
    shell.click_at_count(at, 2);
    assert!(shell.read(|root| root.pages.canvas.actions.words() == "Setting"));
    shell.press("enter");
    let saved = crate::canvas::Board::open(&dir, "Low water").unwrap();
    let card = saved.cards().last().unwrap();
    assert_eq!((&*card.file, card.x, card.y), ("Setting.md", 936, 312));
    shell.click("Undo add card");
    assert_eq!(fs::read(dir.join(BOARD)).unwrap(), original);
    shell.click("Add note");
    shell.insert_text("Setting");
    shell.press("enter");
    let saved = crate::canvas::Board::open(&dir, "Low water").unwrap();
    let card = saved.cards().last().unwrap();
    assert_ne!(
        (card.x, card.y),
        (936, 312),
        "the next search places cards automatically"
    );
    shell.click("Undo add card");
    let at = beside_quay(&mut shell);
    shell.click_at_count(at, 2);
    shell.insert_text("The sandbar");
    shell.type_in("Place for new note", "Old quay");
    shell.press("enter");
    shell.choose_menu("Create by type", "Location");
    shell.capture("world-canvas__new-location__1200x800");
    shell.expect_unclipped("Canvas note text");
    shell.insert_text("Visible at low tide.");
    shell.press("ctrl-s");
    let saved = crate::canvas::Board::open(&dir, "Low water").unwrap();
    let card = saved.cards().last().unwrap();
    let text = fs::read_to_string(dir.join(&card.file)).unwrap();
    assert_eq!((card.x, card.y), (936, 312));
    assert!(
        card.note_id.is_some()
            && text.contains("splat_type: location")
            && text.contains("Old quay")
            && text.contains("## Description\n\nVisible at low tide.\n\n## First impressions"),
        "a new location keeps the double-click position and World starter headings"
    );
    shell.click("Undo add card");
    assert_eq!(fs::read(dir.join(BOARD)).unwrap(), original);
    assert_eq!(fs::read_to_string(dir.join(&card.file)).unwrap(), text);
    for name in ["Red boats", "Blue boats"] {
        shell.click("Add note");
        shell.insert_text(name);
        shell.choose_menu("Create by type", "Another type…");
        shell.insert_text(if name == "Red boats" {
            "River Fleet"
        } else {
            "fleet"
        });
        let expected = shell.read_app(|app| {
            crate::world::new_entry_path(
                app.lookup.index().as_deref(),
                name,
                &crate::world::WorldType::from_words("River Fleet"),
            )
        });
        assert!(
            shell.shows_text(&expected),
            "the custom type previews {expected}"
        );
        shell.press("enter");
        let saved = crate::canvas::Board::open(&dir, "Low water").unwrap();
        let file = &saved.cards().last().unwrap().file;
        let text = fs::read_to_string(dir.join(file)).unwrap();
        assert!(
            text.contains("splat_type: river fleet"),
            "{name} uses the campaign type"
        );
    }

    shell.click("Cards");
    shell.insert_text("Old quay");
    shell.press("enter");
    shell.click("Add note");
    shell.insert_text("The sandbanq");
    shell.type_in("Place for new note", "Old quay");
    shell.press("enter");
    shell.click("Card Old quay");
    shell.click("New canvas");
    shell.insert_text("Mid tide");
    shell.press("enter");
    shell.click("Add note");
    assert!(
        shell.read(|root| root.pages.canvas.actions.place.is_none()),
        "a second board has no Place"
    );
    shell.click_through(&["Cancel", "Low water", "Add note"]);
    shell.press("end backspace");
    shell.insert_text("k");
    shell.choose_menu("Create by type", "Location");
    let saved = crate::canvas::Board::open(&dir, "Low water").unwrap();
    let note = &saved.cards().last().unwrap().file;
    let text = fs::read_to_string(dir.join(note)).unwrap();
    assert!(
        text.contains("Old quay"),
        "the corrected name keeps its Place"
    );
}

#[test]
fn world_canvas_overview_jump() {
    let mut shell = Shell::sized("world-canvas-jump", Seed::Campaign, 960., 640.);
    low_water(&mut shell);
    shell.click_through(&["World", "Canvases", "Overview", "Show card Bridge toll"]);
    shell.expect_unclipped("Card Bridge toll");
    shell.press("enter");
    assert!(shell.has_target("Canvas note text"));
    shell.press("escape alt-left");
    assert!(
        shell.has_target("Card Mara Venn"),
        "Back restores the view before Overview"
    );
    shell.click("Cards");
    shell.insert_text("Bridge toll");
    shell.press("enter alt-left");
    assert!(
        shell.has_target("Card Mara Venn"),
        "Back restores the view before Cards"
    );
}

#[test]
fn canvas_return_after_one_way_jump() {
    for session in [false, true] {
        let mut shell = Shell::new(
            if session {
                "session-canvas-back"
            } else {
                "world-canvas-back"
            },
            Seed::Campaign,
        );
        if session {
            new_session_on_page(&mut shell, "Low water");
        }
        low_water(&mut shell);
        let dir = shell.campaign().path;
        let mut board = crate::canvas::Board::open(&dir, "Low water").unwrap();
        board.connect("mara", "toll", "Paid?").unwrap();
        if session {
            shell.choose_menu("Left panel view", "Canvas");
        } else {
            shell.click_through(&["World", "Canvases"]);
        }
        shell.click("Paid? · Bridge toll");
        shell.expect_unclipped("Card Bridge toll");
        shell.press("alt-left");
        shell.expect_unclipped("Card Mara Venn");
        assert!(
            shell.read(|root| super::selected(root) == Some("mara")),
            "Back from a one-way link. Session = {session}"
        );
        shell.press("alt-right");
        shell.expect_unclipped("Card Bridge toll");

        shell.press("alt-left");
        shell.click("Open Fallow Reach in World");
        let reading = shell.has_target("More actions for Fallow Reach");
        shell.press("alt-left");
        assert!(
            reading
                && shell.has_target("Card Fallow Reach")
                && shell.read(|root| super::selected(root) == Some("reach")),
            "Back restores the card opened in World after a jump. Session = {session}"
        );
        shell.click("Paid? · Bridge toll");
        shell.choose_menu("More actions for Low water", "Rename canvas…");
        shell.replace_in("Canvas name", "High water");
        shell.press("enter");
        shell.right_click("Go back");
        let page = if session { "Session" } else { "World" };
        shell.capture(&format!("{page}-canvas__rename-history__1200x800"));
        assert!(
            shell.has_target(&format!("Mara Venn · High water · {page}")),
            "Back menu follows rename in session {session} {:?}",
            kit::probe::names()
        );
        shell.press("escape alt-left enter");
        assert!(
            shell.has_target("Canvas note text"),
            "Back focuses the source after rename in session {session}"
        );
        shell.press("escape");
        shell.click_starting("Undo rename");
        shell.press("alt-right");
        assert_eq!(
            shell.read(|root| super::selected(root).map(str::to_owned)),
            Some("toll".into()),
            "Forward after Undo rename in session {session}"
        );
        shell.click("Cards");
        shell.insert_text("Iron Factors");
        shell.press("enter");
        board.refresh().unwrap();
        board
            .reconnect("toll", "Notes/Nell.md", Some(stable_id("Notes/Nell.md")))
            .unwrap();
        shell.focus_window_again();
        shell.right_click("Go back");
        assert!(
            shell.has_target(&format!("Nell · Low water · {page}")),
            "Back follows a reconnected file in session {session}"
        );
        shell.press("escape alt-left alt-left");
        board.remove_card("toll").unwrap();
        shell.press("alt-right");
        assert_eq!(
            shell.read(|root| super::selected(root).map(str::to_owned)),
            Some("guild".into()),
            "skip a removed destination in session {session}"
        );
        shell.click("New canvas");
        shell.insert_text("Mid tide");
        shell.press("enter alt-left alt-right");
        assert!(
            shell.has_target("More actions for Mid tide"),
            "Forward follows the new tab in session {session}"
        );
    }
}

#[test]
fn canvas_click_places_the_caret_on_the_second_line() {
    use crate::gui::theme::{Type, TypeFace};
    let mut shell = Shell::new("world-canvas-caret", Seed::Campaign);
    low_water(&mut shell);
    let dir = shell.campaign().path;
    for file in [MARA, "Notes/Fallow Reach.md"] {
        let before = fs::read_to_string(dir.join(file)).unwrap();
        let (fields, _) = before.rsplit_once("---").unwrap();
        outside::write(
            dir.join(file),
            format!("{fields}---\n\nFirst line\nSecond line\n"),
        )
        .unwrap();
    }
    shell.reload_index(None);
    shell.click_through(&["World", "Canvases"]);
    for name in ["Mara Venn", "Fallow Reach"] {
        let body = shell.expect_unclipped(&format!("Edit {name}"));
        shell.click_at(body.origin + gpui::point(gpui::px(1.), Type::Prose.line_px() * 1.5));
        shell.insert_text("New ");
        shell.press("ctrl-s escape");
        let text = fs::read_to_string(dir.join(format!("Notes/{name}.md"))).unwrap();
        assert!(
            text.contains("First line\nNew Second line"),
            "typed where clicked in {name}: {text}"
        );
    }
}

#[test]
fn canvas_board_actions_keep_notes_and_drafts() {
    let mut shell = Shell::new("world-canvas-boards", Seed::Campaign);
    low_water(&mut shell);
    let dir = shell.campaign().path;
    let words = fs::read(dir.join(MARA)).unwrap();
    let before = fs::read(dir.join(BOARD)).unwrap();
    shell.click_through(&[
        "World",
        "Canvases",
        "Card Mara Venn",
        "Draw arrow",
        "Card Old quay",
    ]);
    shell.insert_text("Nearby?");
    shell.press("escape");
    shell.choose_menu("More actions for Low water", "Rename canvas…");
    shell.replace_in("Canvas name", "High water");
    shell.press("enter");
    shell.choose_menu("More actions for High water", "Rename canvas…");
    shell.replace_in("Canvas name", "Half tide");
    shell.press("escape");
    shell.click_starting("Undo rename");
    assert_eq!(
        fs::read(dir.join(BOARD)).unwrap(),
        before,
        "Undo brings the original canvas back"
    );
    shell.choose_menu("More actions for Low water", "Rename canvas…");
    shell.press("ctrl-a ctrl-c");
    assert_eq!(
        shell.clipboard_text().as_deref(),
        Some("Half tide"),
        "Undo rename keeps the next proposed name on this canvas"
    );
    shell.replace_in("Canvas name", "High water");
    shell.press("enter");
    shell.choose_menu("Resume arrow", "Nearby?");
    shell.press("enter");
    let path = dir.join("Canvases/High water.canvas");
    assert!(
        crate::canvas::Board::open(&dir, "High water")
            .unwrap()
            .edges()
            .iter()
            .any(|edge| edge.from == "mara" && edge.to == "quay" && edge.label == "Nearby?"),
        "a parked arrow follows a rename"
    );
    shell.click("Undo add arrow");
    shell.choose_menu("More actions for High water", "Remove canvas");
    assert!(
        !path.exists() && fs::read(dir.join(MARA)).unwrap() == words,
        "only the canvas goes away"
    );
    shell.click_starting("Undo remove");
    assert_eq!(
        fs::read(path).unwrap(),
        before,
        "Undo restores the canvas bytes"
    );
    shell.choose_menu("More actions for High water", "Rename canvas…");
    shell.replace_in("Canvas name", "Half tide");
    shell.press("escape");
    shell.choose_menu("More actions for High water", "Remove canvas");
    shell.click_starting("Undo remove");
    shell.choose_menu("More actions for High water", "Rename canvas…");
    shell.press("ctrl-a ctrl-c escape");
    assert_eq!(
        shell.clipboard_text().as_deref(),
        Some("Half tide"),
        "Undo removal restores the proposed name"
    );
    shell.choose_menu("More actions for High water", "Remove canvas");
    let mut shell = shell.reopen("world-canvas-boards");
    shell.click_through(&["World", "Canvases", "New canvas"]);
    shell.insert_text("High water");
    shell.press("enter");
    shell.choose_menu("More actions for High water", "Rename canvas…");
    shell.press("ctrl-a ctrl-c escape");
    assert_eq!(
        shell.clipboard_text().as_deref(),
        Some("High water"),
        "no inherited rename"
    );
    shell.choose_menu("Resume draft", "Half tide");
    shell.press("ctrl-a ctrl-c");
    assert_eq!(
        shell.clipboard_text().as_deref(),
        Some("Half tide"),
        "copy the orphaned proposal"
    );
    shell.click("Discard draft");
}

#[test]
fn canvas_undo_creation_refreshes_the_open_board() {
    let mut shell = Shell::new("world-canvas-undo", Seed::Campaign);
    shell.click_through(&["World", "Canvases", "New canvas"]);
    shell.type_text("Low water");
    shell.press("enter");
    let dir = shell.campaign().path;
    let original = fs::read(dir.join(BOARD)).unwrap();
    shell.click("Add note");
    shell.insert_text("The jetty");
    shell.choose_menu("Create by type", "Location");
    let path = dir.join(
        &crate::canvas::Board::open(&dir, "Low water")
            .unwrap()
            .cards()[0]
            .file,
    );
    shell.click_starting("Undo create");
    assert!(
        !path.exists()
            && fs::read(dir.join(BOARD)).unwrap() == original
            && !shell.has_target("Reconnect")
            && !shell.has_target("Undo add card"),
        "Undo create removes the untouched note and the visible placement together"
    );
}

#[test]
fn canvas_excerpt_reserves_room_for_connections() {
    let mut shell = Shell::sized("world-canvas-excerpt", Seed::Campaign, 1200., 800.);
    low_water(&mut shell);
    let dir = shell.campaign().path;
    let path = dir.join("Notes/Fallow Reach.md");
    let mut words = fs::read_to_string(&path).unwrap();
    words.push_str(&"\n## Crossing\n\nWait for the tide.\n".repeat(10));
    outside::write(path, words).unwrap();
    shell.reload_index(None);
    shell.click_through(&["World", "Canvases"]);
    let lines = |shell: &mut Shell, view: &str| {
        let body = shell.expect_unclipped("Edit Fallow Reach");
        let rows: Vec<_> = shell
            .texts()
            .into_iter()
            .filter(|(words, _)| {
                words.starts_with("Crossing") || words.starts_with("Wait for the tide.")
            })
            .collect();
        shell.capture(&format!("world-canvas__excerpt-{view}__1200x800"));
        assert!(
            rows.iter()
                .any(|(words, rect)| words.ends_with('…') && rect.bottom() <= body.bottom()),
            "complete lines end with an ellipsis. {view} {body:?} {rows:?}"
        );
        rows.len()
    };
    let full = lines(&mut shell, "plain");
    let mut board = crate::canvas::Board::open(&dir, "Low water").unwrap();
    board.connect("reach", "mara", "Lives here?").unwrap();
    board.connect("reach", "vote", "Meets here?").unwrap();
    shell.choose_menu("More actions for Low water", "Reload canvases");
    shell.expect_unclipped("Meets here? · The council vote");
    assert!(
        lines(&mut shell, "arrows") < full,
        "two outgoing arrows leave less room for prose"
    );
}

#[test]
fn canvas_reveal_and_refresh() {
    for session in [false, true] {
        let host = if session { "session" } else { "world" };
        let mut shell = Shell::sized(
            &format!("{host}-canvas-refresh"),
            Seed::Campaign,
            960.,
            640.,
        );
        if session {
            new_session_on_page(&mut shell, "Low water");
        }
        low_water(&mut shell);
        let path = shell.campaign().path.join(BOARD);
        let before = fs::read_to_string(&path).unwrap();
        if session {
            shell.choose_menu("Left panel view", "Canvas");
        } else {
            shell.click_through(&["World", "Canvases"]);
        }
        shell.click("Card Mara Venn");
        let area = shell.expect_unclipped("Canvas area");
        shell.scroll(
            area.center(),
            gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-310.))),
            gpui::Modifiers {
                alt: true,
                ..Default::default()
            },
        );
        shell.click_through(&["Draw arrow", "Show selected card · Mara Venn"]);
        assert!(
            shell
                .bounds("Card Mara Venn")
                .is_some_and(|rect| area.contains(&rect.center())),
            "reveal the source in {host}"
        );
        shell.click("Choose target");
        shell.insert_text("Iron Factors");
        shell.press("enter");
        shell.expect_unclipped("Add arrow");
        shell.press("escape");
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            before,
            "reveal writes nothing in {host}"
        );
        shell.click("Card Mara Venn");
        shell.press("right");
        let changed = fs::read_to_string(&path)
            .unwrap()
            .replace("Goes home?", "At sea");
        outside::write(&path, &changed).unwrap();
        shell.update_and_notify(|root| {
            root.pages.canvas.follow.go_to_its_wake();
        });
        assert!(
            shell.has_target("At sea · Fallow Reach"),
            "poll sees outside label in {host}"
        );
        shell.expect_no_target("Undo move card", "the layout changed on disk");
        outside::write(&path, "{").unwrap();
        shell.focus_window_again();
        assert!(
            shell.has_text(|line| line.contains("Cannot read")),
            "activation reports broken layout in {host}"
        );
        outside::write(&path, r#"{"nodes":[]}"#).unwrap();
        shell.focus_window_again();
        shell.expect_no_target("Card Mara Venn", "removed outside Splat");
    }
}

#[test]
fn canvas_label_choices() {
    const NAME: &str = "world-canvas-labels";
    let mut shell = Shell::new(NAME, Seed::Campaign);
    low_water(&mut shell);
    let path = shell.campaign().path.join(BOARD);
    shell.click_through(&[
        "World",
        "Canvases",
        "Edit label · Goes home? · Fallow Reach",
    ]);
    shell.press("ctrl-a backspace escape");
    let outside = fs::read_to_string(&path)
        .unwrap()
        .replace("Goes home?", "Paid in full");
    outside::write(&path, &outside).unwrap();
    let mut shell = shell.reopen(NAME);
    shell.click_through(&["World", "Canvases"]);
    shell.choose_menu("Resume arrow", "Clear label");
    shell.press("enter");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        outside,
        "Enter cannot clear an outside label"
    );
    shell.capture("world-canvas__label-conflict__1200x800");
    shell.click("Use mine");
    let board = crate::canvas::Board::open(&shell.campaign().path, "Low water").unwrap();
    let edge = board.edge("trip").unwrap();
    assert_eq!(
        (&*edge.from, &*edge.to, &*edge.label),
        ("mara", "reach", ""),
        "clear keeps both endpoints"
    );
    shell.click("Undo change to arrow label");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        outside,
        "Undo clear restores outside wording"
    );
    shell.click("Edit label · Paid in full · Fallow Reach");
    shell.insert_text("Paid twice");
    shell.press("escape");
    let mut board = crate::canvas::Board::open(&shell.campaign().path, "Low water").unwrap();
    board.connect("guild", "reach", "Due").unwrap();
    shell.choose_menu("Resume arrow", "Paid twice");
    assert!(
        shell.has_target("Save label"),
        "another arrow leaves Save available"
    );
    shell.press("escape");
    board.label("trip", "mara", "reach", "Settled").unwrap();
    shell.choose_menu("Resume arrow", "Paid twice");
    shell.click("Use disk");
    assert!(
        shell.has_target("Settled · Fallow Reach"),
        "Use disk keeps the outside label"
    );
    shell.click("Edit label · Settled · Fallow Reach");
    shell.press("ctrl-a backspace escape");
    shell.click("Remove arrow · Settled · Fallow Reach");
    shell.click("Card Iron Factors");
    shell.click("Edit label · Due · Fallow Reach");
    shell.insert_text("Soon");
    shell.press("escape");
    shell.click("Remove arrow · Due · Fallow Reach");
    shell.click_through(&["Draw arrow", "Card Fallow Reach"]);
    shell.insert_text("Other proposal");
    shell.press("escape");
    let mut shell = shell.reopen(NAME);
    shell.click_through(&["World", "Canvases"]);
    shell.choose_menu("Resume arrow", "Clear label");
    shell.capture("world-canvas__missing-label__1200x800");
    shell.click("Discard draft");
    shell.choose_menu("Resume arrow", "Other proposal");
    shell.press("escape");
    shell.click_starting("Undo discard");
    assert!(
        shell.has_target("Discard draft"),
        "Undo restores the missing arrow’s empty draft"
    );
    shell.press("escape");
    shell.choose_menu("Resume arrow", "Soon");
    shell.click("Discard draft");
    shell.click_starting("Undo discard");
    shell.press("ctrl-a ctrl-c");
    assert_eq!(
        shell.clipboard_text().as_deref(),
        Some("Soon"),
        "Undo restores the missing arrow’s words"
    );
}

#[test]
fn canvas_overview_hint() {
    let mut shell = Shell::sized("canvas-overview-hint", Seed::Campaign, 960., 640.);
    low_water(&mut shell);
    let mut board = crate::canvas::Board::open(&shell.campaign().path, "Low water").unwrap();
    board.move_card("witness", 0, 4000).unwrap();
    shell.click_through(&["World", "Canvases", "Card Mara Venn", "Overview"]);
    let area = shell.expect_unclipped("Canvas area");
    for _ in 0..50 {
        if shell.has_target("Links from Mara Venn") {
            break;
        }
        shell.press("tab");
    }
    shell.expect_unclipped("Links from Mara Venn");
    shell.capture("world-canvas__focused-hint__960x640");
    shell.scroll(
        area.center(),
        gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-500.))),
        gpui::Modifiers {
            alt: true,
            ..Default::default()
        },
    );
    shell.capture("world-canvas__scrolled-hint__960x640");
    assert!(
        shell
            .bounds("Show card Mara Venn")
            .is_none_or(|rect| !rect.intersects(&area)),
        "pan past the focused card"
    );
    shell.expect_no_target("Links from Mara Venn", "the card left the viewport");
    shell.press("enter");
    shell.expect_unclipped("Card Mara Venn");
}
