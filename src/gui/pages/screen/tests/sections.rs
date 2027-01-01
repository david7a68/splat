//! Section tabs: windows on a note's one draft. Most of these tests guard the DM's words.
use super::*;
use crate::gui::pages::sessions::tests::{edit_on_disk_then_flush, new_session_on_page, set_note};
use crate::sessions::page::Played;
use crate::world::texts::Place as Host;

/// A session note (invented words).
const WORDS: &str = "# Session\n\n## Plan for tonight\n\n- Meet the miller\n\n\
## What happened\n\nWolves at the ford.\n\nHobb paid the toll.\n\nThe ferry ropes were cut.\n\n\
## Open threads\n\n- Who cut the ropes?\n";

/// A grid `Notes` of section tiles `(id, col, row, cols, rows, settings)`, and a grid `Party`.
fn sections_file(tiles: &[(&str, u16, u32, u16, u32, serde_json::Value)]) -> String {
    let tiles = tiles.iter().map(|(id, col, row, cols, rows, settings)| {
        let mut tab = settings.clone();
        tab["id"] = "view".into();
        tab["kind"] = "section".into();
        serde_json::json!({ "id": id, "col": col, "row": row, "cols": cols, "rows": rows, "tabs": [tab] })
    });
    let party = serde_json::json!({ "id": "party", "col": 0, "row": 0, "cols": 4, "rows": 3,
        "tabs": [{ "id": "view", "kind": "party" }] });
    serde_json::json!({ "version": 2, "grids": [
        { "id": "notes", "name": "Notes", "tiles": tiles.collect::<Vec<_>>() },
        { "id": "party", "name": "Party", "tiles": [party] } ] })
    .to_string()
}

const GATE: &str = "Gate Mechanics.md";
const FERRY: &str = "NPCs/Ferryman.md";

fn tonight(heading: &str) -> serde_json::Value {
    serde_json::json!({ "heading": heading })
}

fn of_note(note: &str, heading: &str) -> serde_json::Value {
    serde_json::json!({ "note": note, "heading": heading })
}

/// The selection and the window of tile `id`'s editor, as bytes of the whole note.
fn read(shell: &mut Shell, id: &str) -> (Range<usize>, Range<usize>) {
    let note = editor(shell, id).expect("an editor");
    shell.inspect(|cx| (note.read(cx).selection, note.window(cx)))
}

/// All that tile `id` shows: its painted words and its open text area.
pub(super) fn shows(shell: &mut Shell, id: &str) -> String {
    let painted = words_in(shell, id);
    let Some(note) = editor(shell, id) else {
        return painted;
    };
    let open = shell.update(move |_, _, cx| {
        let open = note.model(cx, |model| model.seat().is_some());
        open.then(|| note.input(cx).read(cx).value().to_string())
    });
    painted + "\n" + &open.unwrap_or_default()
}

pub(super) fn compose(shell: &mut Shell, id: &str, letters: &'static str) {
    let note = editor(shell, id).expect("an editor");
    shell.update(move |_, window, cx| note.compose(letters, window, cx));
}

pub(super) fn commit(shell: &mut Shell, id: &str, letters: &'static str) {
    let note = editor(shell, id).expect("the editor stays while the DM composes");
    shell.update(move |_, window, cx| note.commit(letters, window, cx));
}

/// The session's note: its file, and its path in the campaign.
fn session_paths(shell: &mut Shell) -> (std::path::PathBuf, String) {
    let (path, campaign) = (session_file(shell), shell.campaign().path);
    let relative = path.strip_prefix(campaign).unwrap();
    (path.clone(), relative.to_string_lossy().into_owned())
}

fn saved(shell: &mut Shell) -> String {
    shell.update_app(|app| app.sessions.save_pending());
    fs::read_to_string(session_file(shell)).unwrap()
}

#[test]
fn a_section_is_a_window_on_its_note() {
    let mut shell = plain_session_screen("screen-section-edges", SIZES[1]);
    let happened = tonight("What happened");
    let threads = tonight("open threads");
    let file = [
        ("happened", 0, 0, 6, 4, happened),
        ("threads", 6, 0, 6, 4, threads),
    ];
    write_screen(&mut shell, &sections_file(&file));
    load_note(&mut shell, WORDS);
    let start = WORDS.find("Wolves").unwrap();
    let end = WORDS.find("\n## Open").unwrap();
    let shown = words_in(&mut shell, "happened");
    assert!(shown.contains("Wolves") && !shown.contains("miller") && !shown.contains("Who cut"));
    shell.expect_tile_text("threads", "Who cut the ropes?", "no regard to case");
    shell.press("alt-1 enter");
    assert_eq!(read(&mut shell, "happened"), (end..end, start..end));
    for (key, selection) in [
        ("ctrl-home", start..start),
        ("up", start..start),
        ("ctrl-end", end..end),
        ("down", end..end),
        ("ctrl-a", start..end),
        ("ctrl-j", end..end),
    ] {
        shell.press(key);
        assert_eq!(read(&mut shell, "happened").0, selection, "{key}");
    }
    shell.expect_note(WORDS, "no key of these writes");
    let saved = shell.expect_unclipped(Query::under("screen-tile-notes-happened-box", "Saved"));
    shell.expect_tile_text("happened", "Saved", "the file is up to date");
    shell.capture("screen-section-edges__01-focused__1920x1080");

    // A heading typed in the window ends it there. The caret's block stays in view.
    shell.type_text("## Later");
    shell.press("enter enter");
    shell.type_text("Rain at dusk.");
    let now = note_words(&mut shell);
    assert!(
        now.contains("cut.\n\n## Later\n\nRain at dusk.\n\n## Open threads"),
        "{now:?}"
    );
    assert!(shows(&mut shell, "happened").contains("Rain at dusk."));
    let path = session_file(&mut shell);
    assert!(!fs::read_to_string(&path).unwrap().contains("## Later"));
    let edited = shell.expect_unclipped(Query::under("screen-tile-notes-happened-box", "Edited"));
    assert_eq!(edited, saved, "a save moves no control in the title");
    shell.expect_tile_text("happened", "Edited", "the draft is ahead of disk");
    shell.press("ctrl-s");
    assert!(fs::read_to_string(&path).unwrap().contains("## Later"));
    shell.expect_tile_text("happened", "Saved", "Ctrl+S wrote this draft");
    shell.press("ctrl-home");
    let left = shows(&mut shell, "happened");
    assert!(!left.contains("Rain at dusk."), "the caret left: {left}");

    // A change of grid keeps the selection and the scroll place.
    shell.press("ctrl-end shift-up");
    let place = |shell: &mut Shell| {
        let offset = tab_state(shell, "happened", |tab| tab.body.offset());
        (read(shell, "happened"), offset)
    };
    let kept = place(&mut shell);
    shell.press("ctrl-pagedown ctrl-pageup");
    assert_eq!(place(&mut shell), kept);
}

/// Each way to Notes writes in the log on the screen. The panel opens when no log takes words.
#[test]
fn notes_on_the_screen_go_to_its_log_and_back() {
    let mut shell = plain_session_screen("screen-notes-key", SIZES[1]);
    let tiles = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
        { "id": "party", "col": 0, "row": 0, "cols": 4, "rows": 5, "tabs": [{ "id": "view", "kind": "party" }] },
        { "id": "log", "col": 4, "row": 0, "cols": 4, "rows": 5, "tabs": [
            { "id": "rolls", "kind": "rolls" },
            { "id": "threads", "kind": "section", "heading": "Open threads" },
            { "id": "view", "kind": "section", "heading": "What happened" } ] } ] } ] }"#;
    write_screen(&mut shell, tiles);
    let words = "## What happened\n\nThe ropes were cut.\n\n## Open threads\n\nWho?\n";
    load_note(&mut shell, words);
    let mut now = words.to_owned();
    let mut writes = |shell: &mut Shell, typed: &str, why: &str| {
        shell.type_text(typed);
        now = now.replacen("\n\n## Open", &format!("\n\n{typed}\n\n## Open"), 1);
        shell.expect_note(&now, why);
        assert!(!shell.notes_open(), "{why}: no panel");
    };
    shell.press("alt-1 ctrl-j");
    shell.expect_tab_of("log", "What happened", "the key shows the hidden log");
    writes(&mut shell, "Fog.", "the key");
    shell.capture("screen-notes-key__01-writes__1920x1080");
    shell.press("ctrl-j");
    shell.expect_tile_focus("party", "a second press gives the keyboard back");
    shell.click("id:nav-notes");
    writes(&mut shell, "Rain.", "the rail");
    // The keyboard left the log, so the next press writes again.
    shell.press("alt-1 ctrl-j ctrl-home alt-1 alt-2 enter ctrl-home ctrl-j");
    writes(
        &mut shell,
        "Snow.",
        "a press after the DM moved the caret opens a line",
    );

    // A press without words changes nothing, also with no line under the heading.
    let bare = "## What happened\n## Open threads\n\nWho?\n";
    for words in [bare, words] {
        load_note(&mut shell, words);
        shell.press("alt-1 ctrl-j");
        shell.expect_note(words, "no word yet");
        shell.press("ctrl-j");
        shell.expect_tile_focus("party", "back");
        shell.expect_note(words, "nothing stays");
    }
    load_note(&mut shell, bare);
    shell.press("ctrl-j");
    shell.type_text("Fog.");
    let typed = "## What happened\nFog.\n## Open threads\n\nWho?\n";
    shell.expect_note(typed, "the first word brings its line");
    shell.press("ctrl-z");
    shell.expect_note(bare, "Undo takes the line too");

    // From another tab of the tile, the second press gives that tab and its caret back.
    shell.click("tab Open threads");
    shell.press("enter");
    shell.type_text("A");
    shell.press("ctrl-j");
    shell.expect_tab_of("log", "What happened", "the log");
    shell.press("ctrl-j");
    shell.expect_tab_of("log", "Open threads", "the tab from before");
    shell.type_text("B");
    let now = note_words(&mut shell);
    assert!(now.contains("AB"), "its editor has the keyboard: {now}");
    let search = tiles.replace(r#""rows": 5"#, r#""rows": 6"#).replace(
        r#""id": "rolls", "kind": "rolls""#,
        r#""id": "search", "kind": "lookup""#,
    );
    write_screen(&mut shell, &search);
    shell.press("ctrl-k ctrl-j");
    shell.expect_tab_of("log", "What happened", "the log over Lookup");
    shell.press("ctrl-j");
    shell.type_text("Rook");
    assert_eq!(shell.lookup_query(), "Rook", "the search has the keyboard");
    // Trackers in the same tile: the field that had the keyboard, and not the search of Lookup.
    shell.press("ctrl-t");
    shell.click("Find a tracker");
    shell.press("ctrl-j");
    shell.expect_tab_of("log", "What happened", "the log over Trackers");
    shell.press("ctrl-j");
    shell.expect_focus("Find a tracker");
    shell.type_text("Moon");
    assert_eq!(shell.lookup_query(), "Rook", "no letter goes to Lookup");
    write_screen(&mut shell, tiles);

    let panel = |shell: &mut Shell, says: bool, why: &str| {
        shell.press("alt-1 ctrl-j");
        assert!(shell.notes_open(), "{why}");
        let waits = "The What happened tile takes words only in play, so Notes opened.";
        assert_eq!(shell.has_text(|text| text == waits), says, "{why}");
        if says {
            shell.capture("screen-notes-key__02-before-play__1920x1080");
        }
        shell.press("ctrl-j");
        assert!(!shell.notes_open(), "{why}");
        assert!(!shell.has_text(|text| text == waits), "{why}");
        shell.expect_tile_focus("party", why);
    };
    shell.click_through(&["End play", "DM screen"]);
    panel(&mut shell, true, "before play");
    shell.click("Play session");
    // The next grid has no log, so the panel opens there. It gives way to the log of the first one.
    let two = sections_file(&[("log", 0, 0, 6, 6, tonight("What happened"))]);
    write_screen(&mut shell, &two);
    shell.press("ctrl-pagedown ctrl-j");
    shell.expect_grid("Party", "the grid without a log");
    shell.type_text("Hail.");
    assert!(shell.notes_open(), "no tile takes the words");
    shell.press("ctrl-pageup");
    assert!(!shell.notes_open(), "the log takes them");
    shell.type_text("Sun.");
    let now = note_words(&mut shell);
    assert!(now.contains("Hail.\n\nSun."), "{now}");
    shell.press("ctrl-pagedown");
    assert!(shell.notes_open(), "the panel comes back");
    shell.press("ctrl-j ctrl-pageup");
    write_screen(&mut shell, &search);
    load_note(&mut shell, "## Open threads\n\nWho?\n");
    panel(&mut shell, false, "no heading");
    shell.click("Arrange");
    shell.press("ctrl-j");
    assert!(shell.notes_open(), "Arrange draws no editor");
}

#[test]
fn a_table_in_a_section_opens_in_its_cells() {
    let mut shell = plain_session_screen("screen-section-table", SIZES[1]);
    let people = [("people", 0, 0, 6, 8, tonight("People"))];
    write_screen(&mut shell, &sections_file(&people));
    let words = "## People\n\n| Name | Race | Features |\n|------|------|----------|\n\
        | Gale | Elf | A silver ring |\n| Guard | Human | |\n## Plans\n\nWait.\n";
    load_note(&mut shell, words);
    // Enter goes to the end of the section. As with Ctrl+End, that is a line under its last table.
    shell.press("alt-1 enter");
    shell.type_text("Rest.");
    let words = words.replace("| |\n## Plans", "| |\n\nRest.\n\n## Plans");
    shell.expect_note(&words, "the line under the table");
    let human = shell.text_bounds(|text| text == "Human").expect("the row");
    shell.click_at(human.center());
    shell.press("tab");
    shell.type_text("Tall");
    shell.expect_note(
        &words.replace("Human | |", "Human |Tall |"),
        "the last cell",
    );
}

/// Tiles A and A2 on one section, B on another, C on the same file by its path, and the Notes
/// panel: one draft. An outside change under it keeps both versions.
#[test]
fn section_tiles_share_the_notes_one_draft() {
    let mut shell = plain_session_screen("screen-section-draft", SIZES[1]);
    load_note(&mut shell, WORDS);
    let (path, relative) = session_paths(&mut shell);
    let tiles = [
        ("a", 0, 0, 4, 5, tonight("What happened")),
        ("a2", 4, 0, 4, 5, tonight("What happened")),
        ("b", 8, 0, 4, 5, tonight("Open threads")),
        ("c", 0, 5, 4, 4, of_note(&relative, "What happened")),
    ];
    write_screen(&mut shell, &sections_file(&tiles));
    shell.expect_index();
    shell.update_app(|app| app.sessions.notes_open = true);
    shell.press("alt-1 enter");
    shell.type_text("Rain.");
    for id in ["a", "a2", "c"] {
        assert!(
            shows(&mut shell, id).contains("Rain."),
            "{id} shows the edit"
        );
    }
    let right = tile_box(&mut shell, "b").right();
    let mut texts = shell.texts().into_iter();
    let in_panel = texts.any(|(words, at)| words.contains("Rain.") && at.left() > right);
    assert!(in_panel, "and the Notes panel");
    let full_title = |shell: &mut Shell, state: &str| {
        let tile = "screen-tile-notes-a-box";
        let caption = "What happened · This session";
        shell.expect_text(Query::under(tile, caption));
        let title = shell.expect_unclipped(Query::under(tile, "tab What happened"));
        let width = shell.read_window(|window, _| super::super::tile::title_width(window, caption));
        assert!(
            title.size.width >= width,
            "{caption} needs {width:?} in {title:?}"
        );
        shell.expect_unclipped(Query::under(tile, state).role(gpui::Role::Status))
    };
    let edited = full_title(&mut shell, "Edited");
    shell.expect_tile_text("a", "Edited", "where the DM typed");
    for id in ["a2", "b", "c"] {
        assert!(
            !words_in(&mut shell, id).contains("Edited"),
            "{id} is not focused"
        );
    }
    shell.capture("screen-section-draft__01-one-edit__1920x1080");
    shell.press("ctrl-s");
    assert_eq!(full_title(&mut shell, "Saved"), edited);

    // A fold is the view's own.
    let folded = note_words(&mut shell).replace("Hobb", "### At the ford\n\nHobb");
    load_note(&mut shell, &folded);
    shell.click(Query::under(
        "screen-tile-notes-a2-box",
        "Section: At the ford",
    ));
    assert!(!shows(&mut shell, "a2").contains("Hobb paid"));
    assert!(shows(&mut shell, "a").contains("Hobb paid"));
    shell.expect_note(&folded, "a fold writes nothing");

    // Ctrl+Z in A takes back the note's last step, made in B.
    let file = saved(&mut shell);
    shell.press("alt-3 enter");
    shell.type_text("Ask Hobb.");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        file,
        "no view writes the file"
    );
    shell.press("alt-1 enter ctrl-z");
    shell.expect_note(&folded, "one history");
    assert!(
        !shows(&mut shell, "b").contains("Ask Hobb."),
        "B's words go back too"
    );

    // Files dropped on a tile go into its section, with their Undo.
    let outside = tempfile::tempdir().unwrap();
    let ford = outside.path().join("Ford.png");
    #[allow(
        clippy::disallowed_methods,
        reason = "a test's file outside the campaign"
    )]
    fs::write(&ford, b"\x89PNG\r\n\x1a\nford").unwrap();
    let ford = ford.to_string_lossy().into_owned();
    let over = tile_box(&mut shell, "a2").center();
    shell.hold_files(over, &[ford.as_str()]);
    let b = tile_box(&mut shell, "b").center();
    shell.release_files(b);
    let now = note_words(&mut shell);
    let embed = now.find("/Ford.png]]").expect("the embed");
    assert!(
        embed > now.find("## Open threads").unwrap(),
        "in B's section: {now:?}"
    );
    shell.click("Undo add “Ford.png”");
    shell.expect_note(&folded, "Undo takes the embed back");

    // An outside change under unsaved words. The draft and the file both stay.
    let file = saved(&mut shell);
    shell.press("alt-3 enter");
    shell.type_text("Fog.");
    let draft = note_words(&mut shell);
    let changed = file.replace("Wolves", "Crows");
    let conflict = shell.update(|root, _, cx| {
        fs::write(&path, &changed).unwrap();
        root.app.sessions.check_files();
        root.app.sessions.save_pending();
        cx.notify();
        root.app.sessions.gv_conflict()
    });
    assert!(conflict, "the DM has a choice");
    shell.expect_tile_text("b", "Changed on disk", "what stopped the save");
    let waits = |shell: &mut Shell| {
        let said = painted(shell).matches("changed on disk.").count();
        assert_eq!(said, 1, "the page says it once, with the choices");
        shell.expect_unclipped("Overwrite with my draft");
    };
    waits(&mut shell);
    shell.type_text(" Mist.");
    shell.press("ctrl-s");
    let more = draft.replace("Fog.", "Fog. Mist.");
    shell.expect_note(&more, "typing goes on in the draft");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        changed,
        "the file stays"
    );
    shell.capture("screen-section-draft__02-conflict__1920x1080");
    shell.update_and_notify(|root| root.app.sessions.notes_open = false);
    waits(&mut shell);
}

/// The input method's letters land where the DM composed them, whatever changes meanwhile.
#[test]
fn a_composition_ends_in_the_words_it_began_in() {
    let mut shell = plain_session_screen("screen-section-compose", SIZES[1]);
    let tiles = [("a", 0, 0, 6, 5, tonight("What happened"))];
    write_screen(&mut shell, &sections_file(&tiles));

    // A sync changes lines around the sentence.
    load_note(&mut shell, WORDS);
    shell.press("alt-1 enter");
    let after = WORDS.find("were cut.").unwrap() + "were cut.".len();
    let note = editor(&mut shell, "a").unwrap();
    shell.update(|_, window, cx| note.set_caret(after, window, cx));
    compose(&mut shell, "a", "か");
    let synced = WORDS
        .replace("Wolves", "Crows")
        .replace("Who cut the ropes?", "Who paid?");
    load_note(&mut shell, &synced);
    commit(&mut shell, "a", "楓");
    let expected = synced.replace("were cut.", "were cut.楓");
    let file = saved(&mut shell);
    assert!(file.ends_with(&expected), "{file:?}");

    // A sync renames the tile's heading.
    compose(&mut shell, "a", "か");
    let path = session_file(&mut shell);
    let renamed = file.replace("## What happened", "## What we saw");
    shell.update_and_notify(|root| {
        fs::write(&path, &renamed).unwrap();
        root.app.sessions.check_files();
    });
    commit(&mut shell, "a", "山");
    assert_eq!(saved(&mut shell), renamed.replace("楓", "楓山"));
    let words = "No “What happened” heading in this session’s note.";
    shell.expect_tile_text("a", words, "only then the tile says it is gone");

    // The DM switches play to a synced session.
    load_note(&mut shell, WORDS);
    let first = shell.selected_session();
    let file = saved(&mut shell);
    shell.press("alt-1 enter");
    shell.type_text("Rain");
    compose(&mut shell, "a", "か");
    let (newer, other_file) = synced_session(&mut shell);
    let other = fs::read_to_string(&other_file).unwrap();
    let played = shell.update_app(|app| app.sessions.gv_played());
    assert_eq!(played, first, "a sync alone does not switch play");
    shell.play_shown(newer);
    assert_eq!(shell.selected_session(), first, "while the DM composes");
    commit(&mut shell, "a", "楓");
    assert_eq!(shell.selected_session(), Some(newer), "then it follows");
    let typed = file.replace("cut.\n\n## Open", "cut.\nRain楓\n## Open");
    assert_eq!(fs::read_to_string(&path).unwrap(), typed);
    assert_eq!(fs::read_to_string(&other_file).unwrap(), other);
    assert!(!shows(&mut shell, "a").contains("Rain"));
}

#[test]
fn the_whole_note_leaves_the_log_to_its_tile() {
    let mut shell = plain_session_screen("screen-whole-note", (1200., 800.));
    let live = r#"{"id":"live","col":0,"row":0,"cols":6,"rows":8,"tabs":[{"id":"view","kind":"current-scene"}]}"#;
    let log = r#"{"id":"log","col":6,"row":0,"cols":6,"rows":4,"tabs":[{"id":"view","kind":"section","heading":"What happened"}]}"#;
    let grid = |tiles: &str| {
        format!(r#"{{"version":2,"grids":[{{"id":"table","name":"Table","tiles":[{tiles}]}}]}}"#)
    };
    write_screen(&mut shell, &grid(&format!("{live},{log}")));
    let name = shell.update_app(|app| {
        let session = app.sessions.on_screen().session().unwrap();
        app.sessions.gv_name_of(session).unwrap()
    });
    let words = format!(
        "# {name}\n\nFog.\n\n## What happened\n\nThe ropes were cut.\n\n## Open threads\n\nWho?\n"
    );
    load_note(&mut shell, &words);
    for part in [
        "Whole note",
        "Fog.",
        "The What happened tile has these words.",
        "Who?",
    ] {
        shell.expect_tile_text("live", part, "the rest of the note");
    }
    shell.expect_tile_text("log", "The ropes were cut.", "the log");
    let texts = shell.texts().into_iter();
    assert_eq!(
        texts
            .filter(|(text, _)| text == "The ropes were cut.")
            .count(),
        1
    );
    shell.capture("screen-whole-note__01-log-beside__1200x800");
    shell.click("Arrange");
    shell.capture_step("screen-whole-note__02-arranged");
    shell.expect_tile_text("log", "The ropes were cut.", "the log in Arrange");
    for part in ["Fog.", "The What happened tile has these words.", "Who?"] {
        shell.expect_tile_text("live", part, "the note in Arrange");
    }
    assert!(!words_in(&mut shell, "live").contains("The ropes were cut."));
    shell.press("ctrl-j");
    assert!(shell.notes_open(), "a visible log in Arrange is read-only");
    shell.press("ctrl-j");
    shell.click("Done");
    // Without that tile, the note is whole.
    write_screen(&mut shell, &grid(live));
    shell.expect_tile_text("live", "The ropes were cut.", "no other tile has it");

    // A task in the log belongs to the title of the tile that shows it.
    let tasks = words.replace(
        "Who?",
        "Who?\n\n```\n- [ ] Example\n```\n\n%%\n- [ ] Hidden\n%%",
    );
    let tasks = tasks.replace("cut.", "cut.\n\n- [x] Check the ropes.");
    load_note(&mut shell, &tasks);
    shell.click_through(&["End play", "DM screen"]);
    write_screen(&mut shell, &grid(&format!("{live},{log}")));
    shell.expect_unclipped(in_table("log", "Done task: Check the ropes."));
    shell.capture("screen-whole-note__02-task-beside__1200x800");
    shell.expect_no_target("Tasks locked", "no task outside the log");
    assert!(in_table("live", "Play to edit").starting().is_none());
    shell.expect_unclipped(in_table("log", "Play to edit"));
    write_screen(&mut shell, &grid(live));
    shell.expect_unclipped(in_table("live", "Done task: Check the ropes."));
    shell.expect_unclipped(in_table("live", "Tasks locked"));
}

/// Before play each tile reads the note of the session on the screen. It opens no note and
/// writes nothing, and Enter says why. A tile in play does the same while another note waits.
#[test]
fn a_tile_that_cannot_write_reads_and_says_why() {
    const TILES: &str = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
        { "id": "live", "col": 0, "row": 0, "cols": 4, "rows": 5, "tabs": [{ "id": "view", "kind": "current-scene" }] },
        { "id": "log", "col": 4, "row": 0, "cols": 4, "rows": 5, "tabs": [
            { "id": "view", "kind": "section", "heading": "What happened" }] },
        { "id": "none", "col": 8, "row": 0, "cols": 4, "rows": 5, "tabs": [
            { "id": "view", "kind": "section", "heading": "Rewards" }] } ] } ] }"#;
    let words = "## Dock\n\n- [ ] Find the key.\n\n## What happened\n\nThe ropes were cut.\n\n- [ ] Count the ropes.\n\n## Rewards\n";
    let mut shell = plain_session_screen("screen-before-play", SIZES[1]);
    write_screen(&mut shell, TILES);
    load_note(&mut shell, words);
    let session = shell.selected_session();
    let path = session_file(&mut shell);
    shell.choose_menu("Choose section", "Dock");
    shell.click("End play");
    // An older session is open in Prep.
    let note = fs::read_to_string(&path).unwrap();
    let older = uuid::Uuid::from_u128(0x5eed_0007);
    let old = note.replace(&session.unwrap().to_string(), &older.to_string());
    let old = old.replace("session_number: 8", "session_number: 7");
    let older_file = path.with_file_name("Session 7.md");
    fs::write(&older_file, old.replace("cut.", "whole.")).unwrap();
    shell.refresh_sessions();
    let open_older = |shell: &mut Shell| {
        shell.update_and_notify(|root| root.app.sessions.open(older));
        shell.click("DM screen");
    };
    open_older(&mut shell);
    shell.screen_reader();
    let reads = |shell: &mut Shell| {
        shell.expect_tile_text("live", "Find the key.", "the first section");
        shell.expect_tile_text("log", "The ropes were cut.", "the log");
        shell.expect_tile_text("none", "Nothing under “Rewards” yet.", "an empty section");
    };
    let first = "Play this session to write here.";
    let tasks = "Play this session to change tasks.";
    let waiting = "Choose what to keep in Session before changing tasks.";
    let locked = |shell: &mut Shell, reason: &str| {
        shell.expect_tile_text("live", "Tasks locked", "only tasks can change here");
        let mark = shell.expect_unclipped(in_table("live", "Tasks locked"));
        assert_eq!(
            shell.accessible("Status", "Tasks locked")["description"],
            reason
        );
        shell.hint_at(mark.center(), reason);
    };
    let tiles = |shell: &mut Shell| ["live", "log", "none"].map(|tile| tile_box(shell, tile));
    let places = tiles(&mut shell);
    let refused = |shell: &mut Shell, why: &str| {
        // The same words can be the focused task's hint. Leave the task to read the refusal.
        if why == tasks || why == waiting {
            shell.pointer_batch(vec![pointer::hover(places[0].center())]);
            shell.press("alt-1");
        }
        if why == first || why == tasks {
            // It lies over the grid with the way to play, so no tile moves under the pointer.
            shell.expect_words(why);
            shell.expect_unclipped(Query::under("window-results", "label:Play session"));
            assert_eq!(tiles(shell), places);
            shell.update_and_notify(|root| root.pages.screen.pinned = None);
            return shell.expect_absent(why, "the next press says it again");
        }
        assert!(footer_words(shell).contains(why), "{why}");
        shell.update_and_notify(|root| _ = root.app.screen.acts.take_refusal());
        shell.expect_absent(why, "the next act says it again");
    };
    // `open` is the note that Session has: not one of the tiles writes in it.
    let refuses = |shell: &mut Shell, open: &std::path::Path, why: &str| {
        let kept = |shell: &mut Shell| {
            let files = [&*path, open].map(|file| fs::read(file).unwrap());
            (files, note_words(shell))
        };
        let before = kept(shell);
        for tile in ["alt-2 enter", "alt-3 enter"] {
            shell.press(tile);
            refused(shell, why);
            shell.type_text("Rain.");
        }
        for (tile, task) in [("alt-1", "Find the key."), ("alt-2", "Count the ropes.")] {
            let task = format!("Open task: {task}");
            let cue = if why == first { tasks } else { waiting };
            assert_eq!(shell.accessible("CheckBox", &task)["description"], cue);
            let at = shell.expect_unclipped(&task);
            shell.hint_at(at.center(), cue);
            shell.click(&*task);
            let reason = if tile == "alt-1" { cue } else { why };
            refused(shell, reason);
            tab_to(shell, tile, &task);
            shell.expect_words(cue);
            shell.press("enter");
            refused(shell, reason);
        }
        shell.update_app(|app| app.sessions.flush());
        assert_eq!(kept(shell), before, "no file and no draft changes");
    };
    reads(&mut shell);
    shell.capture("screen-before-play__01-reads__1920x1080");
    locked(&mut shell, tasks);
    for id in ["log", "none"] {
        shell.expect_tile_text(id, "Play to edit", "before the first press");
    }
    assert_eq!(
        shell.selected_session(),
        Some(older),
        "a tile opens no note"
    );
    shell.click("Open task: Find the key.");
    shell.capture("screen-before-play__03-press__1920x1080");
    refused(&mut shell, tasks);
    refuses(&mut shell, &older_file, first);

    // The form of a new session comes back here, with the keyboard in the tile that had it.
    tab_to(&mut shell, "alt-1", "Open task: Find the key.");
    for leave in ["escape", "Cancel"] {
        shell.press("ctrl-n");
        shell.expect_focus("Session title");
        match leave {
            "escape" => shell.press(leave),
            _ => shell.click(leave),
        }
        assert_eq!(shell.page(), Page::Screen, "{leave}");
        assert!(tile_has_keyboard(&mut shell, "live"), "{leave}");
    }
    // The way back ends when the DM goes to another page.
    shell.press("ctrl-n");
    shell.click_through(&["Timeline", "Session"]);
    shell.press("escape");
    let left = shell.read_app(|app| (app.page, app.sessions.gv_form_open()));
    assert_eq!(left, (Page::Sessions, false));
    shell.click("DM screen");

    // What the Session page showed before gives way to the note of the tile.
    for before in ["the Notes panel", "Templates", "a form with words"] {
        match before {
            "Templates" => shell.click_through(&[
                "Session",
                "id:session-actions-button",
                "Templates",
                "DM screen",
            ]),
            "a form with words" => {
                shell.click("Session");
                shell.press("ctrl-n");
                shell.type_in("Session title", "The mill");
                shell.click("DM screen");
            }
            _ => shell.press("ctrl-j ctrl-j"),
        }
        click_in(&mut shell, "log", "Open note");
        let now = (shell.page(), shell.selected_session());
        assert_eq!(now, (Page::Sessions, session), "{before}");
        shell.type_text("Fog. ");
        shell.update_app(|app| app.sessions.flush());
        let words = fs::read_to_string(&path).unwrap();
        assert!(words.contains("\nFog. The ropes"), "{before}: {words}");
        shell.press("ctrl-z");
        shell.update_app(|app| app.sessions.flush());
        open_older(&mut shell);
    }
    let kept = shell.read_app(|app| !app.sessions.other_forms.is_empty());
    assert!(kept, "the form stays a draft");

    // The words that wait in another note stop the writing, not the reading.
    new_session_on_page(&mut shell, "The mill");
    set_note(&mut shell, "Words in a conflict.\n");
    let mill = session_file(&mut shell);
    edit_on_disk_then_flush(&mut shell);
    // The question about that note takes a line under the page before play and in play.
    shell.click("DM screen");
    let log = tile_box(&mut shell, "log");
    shell.play_shown(session.unwrap());
    assert_eq!(tile_box(&mut shell, "log"), log, "play moves no tile");
    reads(&mut shell);
    let waits = "The note open in Session has unsaved changes.";
    locked(&mut shell, waiting);
    for id in ["log", "none"] {
        shell.expect_tile_text(id, "Read-only", "another note waits for a choice");
    }
    refuses(&mut shell, &mill, waits);
    super::current::take(&mut shell, "live", "Rewards");
    shell.expect_tile_text(
        "live",
        "Nothing under “Rewards” yet.",
        "a section without tasks",
    );
    shell.expect_no_target("Tasks locked", "no task waits here");
    super::current::take(&mut shell, "live", "Dock");
    locked(&mut shell, waiting);
    click_in(&mut shell, "log", "Open note");
    refused(&mut shell, waits);
    assert_eq!(shell.page(), Page::Screen, "and opens no other note");
    shell.capture("screen-before-play__02-another-note-waits__1920x1080");
    shell.click_through(&["Session", "Use disk version", "DM screen"]);
    shell.press("alt-2 enter");
    shell.type_text("Rain.");
    shell.update_app(|app| app.sessions.flush());
    let now = fs::read_to_string(&path).unwrap();
    assert!(
        now.contains("The ropes were cut.") && now.contains("Rain."),
        "{now}"
    );

    // Current section alone opens no note to read. The press on a task opens it.
    write_screen(&mut shell, SCENE);
    open_older(&mut shell);
    let old = fs::read(&older_file).unwrap();
    assert_eq!(shell.selected_session(), Some(older));
    shell.expect_no_target("Read-only", "a task opens the session in play");
    shell.expect_no_target("Tasks locked", "a task opens the session in play");
    assert!(shell.accessible("CheckBox", "Open task: Find the key.")["description"].is_null());
    shell.click("Open task: Find the key.");
    shell.update_app(|app| app.sessions.flush());
    let ticked = now.replace("[ ] Find", "[x] Find");
    assert_eq!(fs::read_to_string(&path).unwrap(), ticked);
    assert_eq!(fs::read(&older_file).unwrap(), old, "the open note stays");
}

#[test]
fn a_heading_that_is_not_there_can_be_added() {
    let mut shell = plain_session_screen("screen-section-missing", SIZES[1]);
    let tiles = [
        ("npcs", 0, 0, 4, 4, tonight("NPCs")),
        ("happened", 4, 0, 4, 4, tonight("What happened")),
    ];
    write_screen(&mut shell, &sections_file(&tiles));
    load_note(&mut shell, WORDS);
    let words = "No “NPCs” heading in this session’s note.";
    shell.expect_tile_text("npcs", words, "the tile says what is missing");
    shell.capture("screen-section-missing__01-no-heading__1920x1080");
    shell.click_through(&["Choose heading…", "Open threads"]);
    shell.expect_note(WORDS, "a choice changes only the tab");
    let undo = undo_named(&mut shell, "Undo change to settings");
    shell.click(&undo);
    shell.click("Add the heading");
    shell.type_text("Hobb.");
    let now = note_words(&mut shell);
    assert!(now.starts_with(WORDS) && now.ends_with("## NPCs\nHobb."));
    shell.press("ctrl-z ctrl-z");
    shell.expect_note(WORDS, "the words, then the heading");

    // The note ends in an open code block: a heading there would be code.
    load_note(&mut shell, "## What happened\n\n```\nlet x = 1;\n");
    shell.expect_tile_text("npcs", "Splat cannot add it", "the reason");
    shell.expect_no_target("Add the heading", "no way to add it");

    // The section's only line goes while the DM writes in it.
    load_note(&mut shell, "## NPCs\nRook\n## Loot\nGold\n");
    shell.press("alt-1 enter");
    load_note(&mut shell, "## NPCs\n## Loot\nGold\n");
    shell.type_text("x");
    shell.expect_note("## NPCs\nx\n## Loot\nGold\n", "never the next heading");
    load_note(&mut shell, "## What happened\n## Loot\nGold\n");
    shell.expect_tile_text("happened", "Nothing under “What happened” yet", "empty");
    let words = shell.text_bounds(|text| text.starts_with("Nothing under “What happened”"));
    shell.click_at(words.unwrap().center());
    shell.type_text("Fog.");
    shell.expect_note(
        "## What happened\nFog.\n## Loot\nGold\n",
        "a click opens it",
    );
    load_note(&mut shell, "## What happened\n## Loot\nGold\n");
    shell.press("alt-1 alt-2 enter");
    shell.type_text("Fog.");
    shell.expect_note("## What happened\nFog.\n## Loot\nGold\n", "Write here");
    // The events so far go in with one press while the section is empty and the caret elsewhere.
    shell.press("alt-1");
    load_note(&mut shell, "## What happened\n## Loot\nGold\n");
    shell.update_app(|app| {
        let session = app.sessions.gv_played();
        app.timeline.add(crate::timeline::Kind::LongRest, session);
    });
    shell.capture("screen-section-missing__02-events__1920x1080");
    shell.click("Arrange");
    shell.expect_tile_text(
        "happened",
        "Nothing under “What happened” yet",
        "in Arrange",
    );
    for link in ["Write here", "Add the events so far"] {
        shell.expect_no_target(link, "Arrange takes no words");
    }
    shell.click("Done");
    shell.click("Add the events so far");
    let now = note_words(&mut shell);
    let words = crate::sessions::section_text(&now, "What happened");
    assert_eq!(words.unwrap().trim(), "- Road to the ford\n- Long rest");
    // The Session page is hidden: the first press names the change.
    shell.press("ctrl-z ctrl-z");
    shell.expect_note("## What happened\n## Loot\nGold\n", "one step");
    // A rest that went in during play does not stand for the next one.
    shell.click("Add the events so far");
    shell.update_app(|app| {
        let session = app.sessions.gv_played();
        app.timeline.add(crate::timeline::Kind::LongRest, session);
    });
    shell.resize(1200., 800.);
    shell.click_through(&["End play", "Add 1 event"]);
    shell.expect_unclipped("Prepare the next session");
    shell.capture("screen-section-missing__03-after-play__1200x800");
    shell.resize(1920., 1080.);
    let now = note_words(&mut shell);
    let words = crate::sessions::section_text(&now, "What happened");
    let rests = "- Road to the ford\n- Long rest\n- Long rest";
    assert_eq!(words.unwrap().trim(), rests);
    let session = shell.selected_session().unwrap();
    assert!(shell.update_app(|app| app.sessions.play_shown(session, &app.timeline).is_ok()));
    shell.click("DM screen");

    // The tile shows the session in play, whatever Sessions has open.
    load_note(&mut shell, WORDS);
    saved(&mut shell);
    let old = shell.selected_session();
    new_session(&mut shell);
    shell.expect_tile_text(
        "happened",
        "Nothing under “What happened” yet",
        "a new note",
    );
    shell.expect_no_target("Add the events so far", "it has no events");
    shell.update_and_notify(|root| root.app.sessions.select(old));
    assert!(!shows(&mut shell, "happened").contains("Wolves at the ford."));
}

#[test]
fn missing_sections_name_both_session_files() {
    let mut shell = plain_session_screen("screen-section-files", SIZES[1]);
    let (_, first) = session_paths(&mut shell);
    let south = crate::gui::pages::sessions::tests::south_session(&mut shell);
    let path = crate::world::indexed_path(&shell.campaign().path, &south.path);
    shell.reload_index(None);
    let tiles = [
        ("first", 0, 0, 6, 5, of_note(&first, "Watch order")),
        ("south", 6, 0, 6, 5, of_note(&path, "Watch order")),
    ];
    write_screen(&mut shell, &sections_file(&tiles));
    let file = crate::sessions::path_name(&south.path);
    for (id, relative) in [("first", file.clone()), ("south", format!("South/{file}"))] {
        let words = format!(
            "No “Watch order” heading in “{} ({relative})”.",
            south.label()
        );
        shell.expect_tile_text(id, &words, "the missing heading names its own file");
    }
    shell.capture_step("screen-section-files__missing");
    let name = crate::sessions::file_stem(&south.path);
    shell.expect_tile_text(
        "south",
        &format!("Watch order · South/{name}"),
        "its own folder",
    );
}

/// Both notes have the same heading and body. Only the source in each title
/// distinguishes them. One of the selected sections shares its strip with Due.
#[test]
fn selected_sections_name_their_files_across_tiles() {
    let sizes = crate::gui::harness::layouts("screen-section-sources", Seed::Plain, |shell| {
        shell.click_through(&["Session", "Play session"]);
        load_note(shell, WORDS);
        let (_, first) = session_paths(shell);
        let south = crate::gui::pages::sessions::tests::south_session(shell);
        let path = crate::world::indexed_path(&shell.campaign().path, &south.path);
        shell.reload_index(None);
        let heading = "What happened";
        let tiles = [
            ("live", 0, 0, 4, 5, tonight(heading)),
            ("first", 4, 0, 4, 5, of_note(&first, heading)),
            ("south", 8, 0, 4, 5, of_note(&path, heading)),
        ];
        let mut file: serde_json::Value = serde_json::from_str(&sections_file(&tiles)).unwrap();
        file["grids"][0]["tiles"][2]["tabs"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({"id": "due", "kind": "due"}));
        write_screen(shell, &file.to_string());
        for id in ["live", "first", "south"] {
            shell.expect_tile_text(id, "Wolves", "the populated section");
        }
        let name = crate::sessions::file_stem(&south.path);
        let south_title = format!("{heading} · South/{name}");
        shell.press("alt-1 enter");
        shell.type_text("Rain.");
        let status = |shell: &mut Shell, state: &str| {
            shell.expect_unclipped(
                Query::under("screen-tile-notes-live-box", state).role(gpui::Role::Status),
            )
        };
        let edited = status(shell, "Edited");
        shell.press("ctrl-s");
        assert_eq!(status(shell, "Saved"), edited);
        shell.capture_layout("screen-section-sources");
        let title = shell.expect_unclipped(Query::under(
            "screen-tile-notes-live-box",
            "tab What happened",
        ));
        if shell.size().width >= px(1920.) {
            shell.expect_tile_text("live", "What happened · This session", "the live log");
            shell.expect_tile_text("south", &south_title, "the file in the strip");
            let first_tile = tile_box(shell, "first");
            let first = shell
                .texts()
                .into_iter()
                .find(|(words, at)| {
                    first_tile.contains(&at.center()) && words.starts_with("What happened · ")
                })
                .unwrap()
                .0;
            assert!(first.ends_with(&name) && first != south_title, "{first}");
            shell.expect_unclipped(&format!("tab {south_title}"));
        }
        (
            title.size.width,
            tile_box(shell, "live").size.height,
            edited.size.width,
        )
    });
    assert!(
        sizes.minimum.1 < sizes.narrow.1 && sizes.desktop.1 < sizes.tall.1,
        "{sizes:?}"
    );
    assert!(
        sizes.compact.0 < sizes.desktop.0 && sizes.desktop.0 < sizes.full_4k.0,
        "{sizes:?}"
    );
    assert_eq!(sizes.minimum.2, crate::gui::kit::status::ICON_WIDTH);
    assert!(sizes.desktop.2 > sizes.minimum.2);
}

#[test]
fn a_session_note_that_does_not_open_is_named() {
    let mut shell = plain_session_screen("screen-section-sync", SIZES[1]);
    let (path, relative) = session_paths(&mut shell);
    let tiles = [
        ("a", 0, 0, 4, 5, tonight("What happened")),
        ("c", 4, 0, 4, 5, of_note(&relative, "Open threads")),
    ];
    write_screen(&mut shell, &sections_file(&tiles));
    load_note(&mut shell, WORDS);
    saved(&mut shell);
    let played = shell.selected_session().unwrap();
    shell.update_app(|app| {
        app.sessions.select(None);
        let mut bytes = fs::read(&path).unwrap();
        bytes.extend_from_slice(b"\xff\xfe");
        fs::write(&path, bytes).unwrap();
    });
    shell.settle();
    // The index and the scan of the folder both leave the broken file out.
    shell.reload_index(None);
    shell.update_and_notify(|root| root.app.sessions.check_files());
    let now = shell.update_app(|app| app.sessions.played_session());
    assert_eq!(now, Played::Session(played));
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    for id in ["a", "c"] {
        shell.expect_tile_text(id, "could not be opened.", "the tile stops");
        shell.expect_tile_text(id, &name, "and names the file");
    }
    shell.capture("screen-section-sync__01-not-opened__1920x1080");
}

const FERRYMAN: uuid::Uuid = uuid::Uuid::from_u128(0x5e55_1011);

/// The played session's note, a World note that Splat writes, and a plain note, on one grid.
fn three_notes(name: &str) -> (Shell, std::path::PathBuf) {
    let mut shell = world_at(name, SIZES[1]);
    playing(&mut shell);
    new_session(&mut shell);
    let ferry = shell.campaign().path.join(FERRY);
    let words = format!(
        "---\nsplat_schema: 2\nsplat_id: {FERRYMAN}\nsplat_kind: world\nsplat_name: Ferryman\n\
         splat_world: {{type: npc, status: alive}}\n---\n\n# Ferryman\n\n## Crossings\n\n\
         The ferry runs at dawn.\n\n## Tolls\n\nTwo coppers a head.\n"
    );
    splat_campaign::file_batch::outside::create(&ferry, words).unwrap();
    shell.reload_index(Some(FERRYMAN));
    let tiles = [
        ("happened", 0, 0, 4, 5, tonight("What happened")),
        ("crossings", 4, 0, 4, 5, of_note(FERRY, "Crossings")),
        ("trips", 8, 0, 4, 6, of_note(GATE, "Forced trips")),
        ("trips-2", 0, 5, 4, 6, of_note(GATE, "Forced trips")),
    ];
    write_screen(&mut shell, &sections_file(&tiles));
    load_note(&mut shell, WORDS);
    (shell, ferry)
}

#[test]
fn sections_of_two_notes_keep_their_own_steps_and_rolls() {
    let (mut shell, ferry) = three_notes("screen-section-notes");
    let shown = words_in(&mut shell, "crossings");
    assert!(shown.contains("at dawn.") && !shown.contains("Two coppers"));
    shell.expect_tile_text("trips", "Read-only", "a plain note before Enter");
    assert!(!shown.contains("Read-only"), "the World note takes words");
    shell.press("alt-3 enter");
    let read_only = "This section is read-only. Open the note in Lookup.";
    shell.expect_painted(read_only, "a plain note is read");
    shell.press("alt-1 enter");
    shell.type_text("Rain.");
    shell.expect_absent(read_only, "the message ends with the next tile");
    shell.press("alt-2 enter");
    assert!(
        !words_in(&mut shell, "crossings").contains("Edited"),
        "a session edit belongs to the session"
    );
    shell.type_text("Fast.");
    shell.press("alt-1 enter ctrl-z");
    shell.expect_note(WORDS, "Undo of A");
    assert!(
        !shows(&mut shell, "happened").contains("Rain."),
        "on screen too"
    );
    assert!(shows(&mut shell, "crossings").contains("Fast."), "B stays");
    shell.press("alt-2 enter ctrl-z");
    assert!(
        !shows(&mut shell, "crossings").contains("Fast."),
        "B's own Undo"
    );

    // Two tiles on one roll table keep two results, and write nothing.
    let gate = shell.campaign().path.join(GATE);
    let before = fs::read(&gate).unwrap();
    let results = || crate::gui::kit::probe::find_all(crate::gui::kit::markdown::ROLL_RESULT);
    shell.click(Query::under("screen-tile-notes-trips-box", "Roll 1d20"));
    assert_eq!(results().len(), 1);
    shell.click(Query::under("screen-tile-notes-trips-2-box", "Roll 1d20"));
    assert_eq!(results().len(), 2);
    shell.update_app(|app| app.world_notes.save_pending());
    assert_eq!(fs::read(&gate).unwrap(), before);
    shell.capture("screen-section-notes__01-two-rolls__1920x1080");

    // A sync leaves the heading twice. Each tile names its own file.
    for (file, heading) in [(&ferry, "Crossings"), (&gate, "Forced trips")] {
        let words = fs::read_to_string(file).unwrap();
        fs::write(file, format!("{words}\n\n## {heading}\n\nAnother place.\n")).unwrap();
    }
    shell.update_app(|app| app.world_notes.check_next_poll());
    shell.reload_index(Some(FERRYMAN));
    shell.click("Show file: NPCs/Ferryman.md");
    let trips = Query::under(
        "screen-tile-notes-trips-2-box",
        "Show file: Gate Mechanics.md",
    );
    shell.click(trips);
    let url = |file| crate::gui::kit::file::file_url(file).unwrap();
    let opened = shell.read(|root| root.opened_files.clone());
    assert_eq!(opened, [url(&ferry), url(&gate)]);
}

#[test]
fn a_world_section_keeps_words_that_are_not_saved() {
    let (mut shell, ferry) = three_notes("screen-section-world");
    let campaign = shell.campaign();
    let texts = shell.read_app(|app| app.world_notes.clone());
    shell.press("alt-2 enter");
    shell.type_text("Beacon.");
    splat_content_ui::note_draft::FAILING_WRITES.set(Some(28));
    shell.press("ctrl-s");
    let failed = shows(&mut shell, "crossings");
    assert!(
        failed.contains("Disk is full") && failed.contains("Beacon."),
        "{failed}"
    );
    splat_content_ui::note_draft::FAILING_WRITES.set(None);
    shell.press("ctrl-s");
    let saved = fs::read_to_string(&ferry).unwrap();
    assert!(saved.contains("Beacon."), "Ctrl+S tries again");

    // An outside change while the DM types.
    shell.type_text("Before.");
    let outside = format!("{saved}Outside.\n");
    fs::write(&ferry, &outside).unwrap();
    shell.press("ctrl-s");
    shell.type_text("After.");
    shell.press("ctrl-s");
    shell.expect_unclipped("Choose in Lookup");
    let draft = texts.words(campaign.id, FERRYMAN).unwrap();
    assert!(draft.contains("Before.After."), "{draft}");
    assert_eq!(fs::read_to_string(&ferry).unwrap(), outside);
    shell.capture("screen-section-world__01-conflict__1920x1080");
    shell.press("alt-1");
    shell.click("Choose in Lookup");
    shell.expect_entry("Ferryman", "the choice opens in Lookup");

    // Sync restores the earlier file while Lookup shows the outside edit.
    fs::write(&ferry, &saved).unwrap();
    shell.click("Use disk version");
    shell.settle();
    assert_eq!(
        texts.words(campaign.id, FERRYMAN),
        Some(draft),
        "Lookup keeps the section draft after another sync"
    );
    assert_eq!(fs::read_to_string(&ferry).unwrap(), saved);
    shell.expect_unclipped("Hide comparison");
    shell.expect_unclipped("Use disk version");
    shell.capture("screen-section-world__02-changed-again__1920x1080");
    texts.reload(campaign.id, FERRYMAN).unwrap();

    // The file goes. The whole draft can be copied, and the other tiles work.
    let held = "## Crossings\n\nHeld words.\n";
    texts.edited(campaign.id, FERRYMAN, Host::World, held);
    fs::remove_file(&ferry).unwrap();
    texts.save_now(campaign.id, FERRYMAN);
    shell.update_and_notify(|_| {});
    shell.click(Query::under(
        "screen-tile-notes-crossings-box",
        "Copy draft text",
    ));
    assert_eq!(shell.clipboard_text().as_deref(), Some(held));
    assert!(editor(&mut shell, "crossings").is_none(), "the tile stops");
    shell.expect_tile_text("trips", "Every forced trip", "only that tile");
}

/// A tile on a plain note shows the live draft of Lookup's editor and does not hold it open.
#[test]
fn a_plain_section_follows_the_draft_in_lookup() {
    let mut shell = world_at("screen-world-draft", SIZES[1]);
    playing(&mut shell);
    shell.expect_index();
    let tiles = [
        ("trips", 0, 0, 4, 7, of_note(GATE, "Forced trips")),
        ("rules", 4, 0, 8, 7, of_note(GATE, "New rules")),
    ];
    write_screen(&mut shell, &sections_file(&tiles));
    let campaign = shell.campaign();
    let path = campaign.path.join(GATE);
    let texts = shell.read_app(|app| app.world_notes.clone());
    let index = shell.read_app(|app| app.lookup.index().unwrap());
    let gate = &index.items[index.at_path(GATE).unwrap()];
    let id = gate.entry.id;
    texts.view(&campaign, gate, Host::Lookup).unwrap();
    let draft = "## Forced trips\n\nCross at dusk.\n\n## New rules\n\nBring a lantern.\n";
    texts.edited(campaign.id, id, Host::Lookup, draft);
    splat_content_ui::note_draft::FAILING_WRITES.set(Some(28));
    texts.save_now(campaign.id, id);
    shell.update_and_notify(|_| {});
    shell.expect_tile_text("trips", "Cross at dusk.", "the live words");
    shell.expect_tile_text("trips", "Disk is full", "and their fault");
    shell.expect_tile_text("rules", "Bring a lantern.", "a new heading");
    assert!(editor(&mut shell, "trips").is_none(), "read-only");
    splat_content_ui::note_draft::FAILING_WRITES.set(None);
    texts.step(campaign.id, id, Host::Lookup, true);
    texts.save_now(campaign.id, id);
    shell.update_and_notify(|_| {});
    shell.expect_tile_text("trips", "Every forced trip", "the draft's Undo");
    texts.view(&campaign, gate, Host::Lookup).unwrap();
    let leaving = "## Forced trips\n\nOn leaving.\n";
    texts.edited(campaign.id, id, Host::Lookup, leaving);
    shell.update_and_notify(|_| {});
    shell.update_and_notify(|_| {});
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.ends_with(leaving), "Lookup left, so it is saved");
}

#[test]
fn the_link_picker_and_the_section_form() {
    let mut shell = world_at("screen-section-states", SIZES[0]);
    playing(&mut shell);
    new_session(&mut shell);
    shell.expect_index();
    let tiles = [
        ("happened", 0, 0, 6, 4, tonight("What happened")),
        ("recap", 9, 0, 3, 3, tonight("Recap")),
        ("gone", 0, 4, 6, 3, of_note("World/Gone.md", "Ships")),
        ("low", 0, 30, 6, 2, tonight("Open threads")),
    ];
    write_screen(&mut shell, &sections_file(&tiles));
    let long = "The road north, rain and mud.\n\n".repeat(12);
    let words = format!(
        "## Recap\n\n\n{}",
        WORDS.replace("Hobb", &format!("{long}Hobb"))
    );
    load_note(&mut shell, &words);
    shell.capture("screen-section-states__01-states__960x1080");
    shell.new_index_in_one_frame();
    shell.settle();

    // The picker opens at the `/`, writes in the one draft, and ends with its tile.
    shell.click("Write here");
    shell.type_text("/lin");
    shell.press("enter");
    shell.type_text("gate");
    shell.press("enter");
    assert!(
        shows(&mut shell, "recap").contains("Gate"),
        "the link is in the draft"
    );
    shell.type_text(" /");
    shell.expect_unclipped("Link picker");
    shell.press("ctrl-2 ctrl-1");
    shell.expect_no_target("Link picker", "a change of grid ends the picker");
    assert!(note_words(&mut shell).contains("]] /"), "the words stay");

    // The wheel scrolls the section, and at its end the grid.
    let body = tab_state(&mut shell, "happened", |tab| tab.body.clone());
    let view = body.bounds();
    let wheel = |lines| gpui::ScrollDelta::Lines(gpui::point(0., lines));
    shell.scroll(view.center(), wheel(-1.), Modifiers::default());
    assert!(body.offset().y < px(0.) && body.bounds() == view);
    shell.scroll(view.center(), wheel(-400.), Modifiers::default());
    shell.scroll(view.center(), wheel(-1.), Modifiers::default());
    assert!(
        body.bounds().top() < view.top(),
        "a new step at the end moves the grid"
    );

    // The form of the section whose note is not there.
    shell.expect_tile_text("gone", "No note at “World/Gone.md”.", "the fault");
    shell.click_through(&["Arrange", "Change section… · Ships"]);
    shell.expect_unclipped("Save without a matching note");
    shell.replace_in("id:screen-section-note", "gate mech");
    shell.click("Gate Mechanics.md");
    shell.expect_painted("Finds “Gate Mechanics”.", "the path names the note");
    shell.click("id:screen-section-heading");
    shell.press("ctrl-a backspace");
    shell.expect_painted("Choose or type a heading.", "Save waits");
    shell.click("id:screen-section-headings");
    shell.capture("screen-section-states__02-headings__960x1080");
    let before = shell.screen_file().read().unwrap();
    shell.click("id:screen-section-heading-choice-Forced trips");
    shell.screen_file().expect_bytes(&before, "a pick fills it");
    shell.click("id:screen-section-headings");
    shell.press("escape");
    shell.click("id:screen-settings-save");
    let file: serde_json::Value =
        serde_json::from_slice(&shell.screen_file().read().unwrap()).unwrap();
    let tab = &file["grids"][0]["tiles"][2]["tabs"][0];
    assert_eq!(
        (&tab["note"], &tab["heading"]),
        (&"Gate Mechanics.md".into(), &"Forced trips".into())
    );
}

/// The file changes while the list of headings is open. The draft that the DM keeps is the pick.
#[test]
fn overwrite_after_a_pick_writes_the_picked_heading() {
    let mut shell = plain_session_screen("section-pick-overwrite", SIZES[0]);
    let words = "## What happened\n\nWolves.\n\n## Open threads\n\n- Who?\n\n## Recap\n\nRain.\n";
    load_note(&mut shell, words);
    let at = |heading: &str| sections_file(&[("note", 0, 0, 6, 6, tonight(heading))]);
    write_screen(&mut shell, &at("What happened"));
    shell.click("Change section…");
    let choice = "id:screen-section-heading-choice-Open threads";
    shell.expect_bounds(choice, "the picker is open before the change");
    write_screen(&mut shell, &at("Recap"));
    shell.expect_bounds(choice, "the picker is open after the change");
    shell.click("id:screen-section-heading-choice-Open threads");
    let changed = "This tile changed in DM screen.json since you opened it.";
    shell.expect_painted(changed, "the DM chooses");
    shell.click("Overwrite with my draft");
    let file: serde_json::Value =
        serde_json::from_slice(&shell.screen_file().read().unwrap()).unwrap();
    let heading = &file["grids"][0]["tiles"][0]["tabs"][0]["heading"];
    assert_eq!(
        heading, "Open threads",
        "the tile gets the heading that the DM picked"
    );
}
