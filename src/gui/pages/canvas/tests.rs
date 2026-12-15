use crate::fixtures::Seed;
use crate::gui::harness::{Shell, layout};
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
            shell.expect_unclipped("Note text");
            kit::probe::whole_targets("Card ", shell.expect_unclipped("Canvas area"))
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
    shell.press("ctrl-a");
    shell.click("Insert link to Mara Venn");
    assert!(
        note_words(&mut shell) == DRAFT
            && shell.has_text(|line| line.contains("Select words on one line")),
        "a multiline selection cannot be replaced by a link"
    );

    // Layout and Place have different owners, even when the arrow ends at the new place.
    shell.click("Card Mara Venn");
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

    // A sync reused Mara’s path for another entry with the same name.
    let replacement = stable_id("another Mara");
    outside::write(
        &mara,
        edited.replace(&stable_id(MARA).to_string(), &replacement.to_string()),
    )
    .unwrap();
    shell.reload_index(Some(replacement));
    assert!(
        shell.has_target("Reconnect") && !shell.has_target("Insert link to Mara Venn"),
        "a reused path needs reconnection"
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
    shell.click("Add note");
    shell.type_text("inner sea");
    shell.press("enter");
    shell.press("enter");
    assert!(
        shell.has_target("Canvas note text"),
        "Enter edits the card just added from search"
    );
    shell.press("escape");
    shell.click("Add note");
    shell.type_text("Missing cargo");
    shell.click("Create storyline");
    shell.insert_text("A barge missed the tide.");
    shell.press("ctrl-s");
    shell.click_through(&["Draw arrow", "Card Setting"]);
    shell.type_text("Lost here?");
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
            shell.click("Add note");
            shell.insert_text("type:npc ");
            let size = shell.size();
            shell.capture(&format!(
                "world-canvas__filter__{}x{}",
                f32::from(size.width),
                f32::from(size.height)
            ));
            shell.expect_unclipped("Find a World note");
            titles
        },
    );
    assert!(
        views.desktop > views.narrow && views.full_4k > views.tall,
        "a wider World canvas reveals more card titles: {views:?}"
    );
    assert!(
        views.narrow > views.minimum && views.tall > views.desktop,
        "a taller World canvas reveals more card titles: {views:?}"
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
    shell.type_text("Lighthouse");
    shell.click("Create note");
    shell.insert_text("The lantern is dark.");
    shell.press("ctrl-s");
    shell.click("Card Lighthouse");
    let dir = shell.campaign().path;
    let original = fs::read(dir.join(BOARD)).unwrap();
    // Choose a position outside the width of the Session pane.
    let header = shell.expect_unclipped("Card Lighthouse").center();
    let across = shell.expect_unclipped("Canvas area").size.width * 0.75;
    shell.drag(header, gpui::point(header.x + across, header.y));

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
}

#[test]
fn world_canvas_add_note() {
    let mut shell = Shell::new("world-canvas-find", Seed::Campaign);
    low_water(&mut shell);
    let dir = shell.campaign().path;
    let words = fs::read_to_string(dir.join(MARA)).unwrap();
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
    shell.click_through(&["Canvases", "Add note"]);
    shell.insert_text("type:npc ");
    let search_only = |shell: &mut Shell| {
        !shell.has_target("Create note") && !shell.has_target("Create storyline")
    };
    let two_npcs = shell.has_target("Nell · Notes/Nell.md") && search_only(&mut shell);
    shell.insert_text("in:\"Old quay\" mentions:Nell vote");
    assert!(
        two_npcs
            && shell.has_target("Mara Venn · Notes/Mara Venn.md")
            && !shell.has_target("Nell · Notes/Nell.md")
            && search_only(&mut shell),
        "filters narrow the canvas matches and never become titles, even with free text"
    );

    // A note can leave the filter while its card and Lookup are both open.
    shell.click("Cancel");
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
