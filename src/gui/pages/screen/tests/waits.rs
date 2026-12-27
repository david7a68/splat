//! A note that waits for the DM's choice: play, the fight, the tiles and a rest go on, and nothing
//! writes in its file.
use super::encounters::{fight_by, one_paused, tonight};
use super::*;
use crate::gui::harness::Exit;
use crate::gui::pages::sessions::tests::edit_on_disk_then_flush;
use crate::timeline::Kind as Event;

const NOTE: &str = "## The pier\n\n- [ ] Warn the clerk.\n\n## What happened\n\nThe ropes were cut.\n\n## Plan for tonight\n\n- [ ] Long rest\n";
const TILES: &str = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
  { "id": "scene", "col": 0, "row": 0, "cols": 4, "rows": 5, "tabs": [{ "id": "view", "kind": "current-scene" }] },
  { "id": "log", "col": 4, "row": 0, "cols": 4, "rows": 5, "tabs": [
    { "id": "view", "kind": "section", "heading": "What happened" }] },
  { "id": "party", "col": 8, "row": 0, "cols": 4, "rows": 5, "tabs": [{ "id": "view", "kind": "party" }] } ] } ] }"#;

/// Which note waits, and why.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Waits {
    /// The file of the session on the screen changed under unsaved words.
    Changed,
    /// That file moved.
    Moved,
    /// The file of another session changed, and the Session page has that note.
    Another,
}

/// Where the words of the open note stand, and the session on the screen with its file.
struct Table {
    shell: Shell,
    played: uuid::Uuid,
    file: std::path::PathBuf,
    /// The file of the note that waits.
    held: std::path::PathBuf,
}

fn waiting(name: &str, waits: Waits) -> Table {
    let mut shell = tonight(name, SIZES[1]);
    one_paused(&mut shell);
    write_screen(&mut shell, TILES);
    load_note(&mut shell, NOTE);
    let mut played = shell.selected_session().unwrap();
    let mut file = session_file(&mut shell);
    let mut held = file.clone();
    shell.click("End play");
    if waits == Waits::Another {
        let older = played;
        (played, file) = synced_session(&mut shell);
        shell.update_and_notify(move |root| root.app.sessions.open(older));
    }
    let typed = NOTE.replace("cut.", "cut. The bell rang.");
    shell.update_app(|app| app.sessions.gv_note_set(&typed));
    if waits == Waits::Moved {
        held = file.with_file_name("Moved.md");
        fs::rename(&file, &held).unwrap();
        file.clone_from(&held);
        shell.update_and_notify(|root| root.app.sessions.flush());
    } else {
        edit_on_disk_then_flush(&mut shell);
    }
    assert!(
        shell.read_app(|app| app.sessions.gv_locked()),
        "the note waits"
    );
    assert_eq!(note_words(&mut shell), typed);
    Table {
        shell,
        played,
        file,
        held,
    }
}

/// The table of a note that waits: why, by the way into play. Play starts, the tiles show and take
/// the words of the draft, and the file has what it had. Then the DM chooses.
#[test]
fn play_goes_on_while_a_note_waits() {
    use Waits::*;
    let ways = [
        (Changed, "DM screen"),
        (Changed, "Session"),
        (Changed, "fight"),
        (Moved, "DM screen"),
        (Moved, "Session"),
        (Moved, "fight"),
        (Another, "DM screen"),
        (Another, "fight"),
    ];
    for (at, (waits, way)) in ways.into_iter().enumerate() {
        let of = format!("{waits:?}, {way}");
        let name = format!("screen-waits-{at}");
        let Table {
            mut shell,
            played,
            file,
            held,
        } = waiting(&name, waits);
        let before = [&file, &held].map(|file| fs::read_to_string(file).unwrap());
        let outline = (waits, way) == (Changed, "Session");
        if outline {
            shell.choose_menu("Left panel view", "Outline");
            shell.click("id:outline-add");
        }
        let words = note_words(&mut shell);
        assert_eq!(
            words.contains("## New section"),
            outline,
            "{of}: the outline"
        );
        shell.click(if way == "Session" { way } else { "DM screen" });
        if way == "fight" {
            fight_by(&mut shell, "bar");
            assert_eq!(shell.page(), Page::Run, "{of}");
        } else {
            shell.click("Play session");
            assert_eq!(shell.page(), Page::Screen, "{of}");
        }
        assert_eq!(shell.explicit_play(), Some(played), "{of}");
        assert_eq!(note_words(&mut shell), words, "{of}: the draft stays");
        if way == "fight" {
            let run = shell.update(|root, _, _| {
                let run = root.app.encounters.run_mut().unwrap();
                run.apply(crate::encounter_run::Command::End("They fled.".into()))
                    .unwrap();
                run.id()
            });
            shell.update_and_notify(|root| {
                let campaign = root.app.campaigns.active_campaign().unwrap();
                root.app.close_shown_run(&campaign);
            });
            let event = shell.read_app(|app| {
                let events = app.timeline.events().iter();
                let mut events = events.filter(|event| event.run == Some(run));
                events
                    .next()
                    .map(|event| (event.session, event.result.clone()))
            });
            let (session, result) = event.expect("the event of the fight");
            assert_eq!(session, Some(played), "{of}");
            assert!(result.contains("They fled."), "{of}: {result}");
            shell.click("DM screen");
        }

        // The tiles show the draft. The DM writes and ticks in it.
        shell.press("alt-2 enter");
        if waits == Another {
            let says = footer_words(&mut shell);
            let why = "The note open in Session has unsaved changes.";
            assert!(says.contains(why), "{of}: {says}");
        } else {
            shell.expect_tile_text("log", "The bell rang.", &of);
            shell.type_text("Fog. ");
            shell.click("Open task: Warn the clerk.");
            let now = note_words(&mut shell);
            assert!(
                now.contains("Fog. ") && now.contains("[x] Warn"),
                "{of}: {now}"
            );
            shell.press("ctrl-s");
            shell.click_starting("Undo task");
            assert_eq!(note_words(&mut shell), now, "{of}: the DM ticks again");
            shell.expect_contains("Choose in the note first.");
        }
        if waits == Changed && way == "DM screen" {
            shell.capture("screen-waits__01-changed__1920x1080");
        }

        // The rest is on the Timeline. The tick waits with the note, and the line says so.
        shell.click(in_table("party", "Long rest"));
        let rests = shell.read_app(|app| {
            let events = app.timeline.events().iter();
            events.filter(|event| event.kind == Event::LongRest).count()
        });
        assert_eq!(rests, 1, "{of}");
        let not_ticked = "“Long rest” is not ticked in the plan. The note of Session 1: ";
        let said = painted(&mut shell).contains(not_ticked);
        assert_eq!(said, waits != Another, "{of}");
        if waits == Changed && way == "DM screen" {
            shell.capture("screen-waits__02-rest__1920x1080");
            shell.click_starting("id:screen-tile-table-party-pane-rest-dismiss");
            shell.expect_absent(not_ticked, "the DM read it");
        } else if waits == Changed && way == "Session" {
            shell.update_and_notify(|root| {
                let book = &mut root.app.timeline;
                let rest = book.events().iter().find(|e| e.kind == Event::LongRest);
                let id = rest.unwrap().id.clone();
                assert!(book.edit_event(&id, |event| event.notes = "At the tower".into()));
            });
            shell.expect_absent(not_ticked, "the event changed");
        } else if waits == Moved && way == "Session" {
            shell.click(in_table("party", "Short rest"));
            assert!(shell.read_app(|app| {
                app.timeline
                    .events()
                    .iter()
                    .any(|e| e.kind == Event::ShortRest)
            }));
            shell.expect_absent(not_ticked, "a new rest in the same plan");
        }
        let after = [&file, &held].map(|file| fs::read_to_string(file).unwrap());
        let ticked = before[0].replace("[ ] Long", "[x] Long");
        let wanted = if waits == Another {
            &ticked
        } else {
            &before[0]
        };
        assert_eq!(&after[0], wanted, "{of}: the file of the session in play");
        assert_eq!(after[1], before[1], "{of}: the file that waits");

        // A reload in play keeps its Undo, also when the screen opens the note of its session.
        let mine = note_words(&mut shell);
        if waits != Moved {
            let waited = shell.selected_session().unwrap();
            shell.click_through(&["Session", "Use disk version", "DM screen"]);
            assert_eq!(shell.selected_session(), Some(played), "{of}");
            shell.click("Session");
            shell.update_and_notify(move |root| root.app.sessions.open(waited));
            shell.click("Recent actions");
            shell.click_starting("Undo reload");
            assert_eq!(note_words(&mut shell), mine, "{of}: the reload in play");
            assert!(shell.read_app(|app| app.sessions.gv_conflict()), "{of}");
            shell.click("DM screen");
        }

        // The same choice as before play, on each page.
        shell.click("End play");
        assert_eq!(shell.explicit_play(), None, "{of}");
        assert_eq!(note_words(&mut shell), mine, "{of}");
        shell.click("Resume play");
        assert_eq!(
            shell.explicit_play(),
            Some(played),
            "{of}: Undo of End play"
        );
        shell.click("Return to play");
        assert_eq!(shell.page(), Page::Screen, "{of}");
        shell.click("End play");
        if waits == Moved {
            shell.click_starting("Save my draft to ");
        } else {
            shell.click("Use disk version");
            let disk = note_words(&mut shell);
            assert!(before[1].ends_with(&disk), "{of}: {disk}");
            shell.click_starting("Undo reload");
            assert_eq!(note_words(&mut shell), mine, "{of}");
            shell.click("Overwrite with my draft");
        }
        assert!(!shell.read_app(|app| app.sessions.gv_locked()), "{of}");
        let kept = fs::read_to_string(&held).unwrap();
        assert!(kept.ends_with(&mine), "{of}: {kept}");
    }
}

/// Words that the DM types during play in a note that waits come back after a crash.
#[test]
fn words_in_a_note_that_waits_come_back_after_a_crash() {
    const NAME: &str = "screen-waits-crash";
    let Table {
        mut shell, file, ..
    } = waiting(NAME, Waits::Changed);
    let before = fs::read(&file).unwrap();
    shell.click_through(&["DM screen", "Play session"]);
    shell.press("alt-2 enter");
    shell.type_text("Fog. ");
    let mine = note_words(&mut shell);
    assert!(mine.contains("Fog. "));
    // Only the timer of the local draft runs. Nothing is written on the way out.
    shell.advance_clock(std::time::Duration::from_secs(2));
    assert!(!shell.idle_until_closed(crate::gui::POLL_EVERY));
    shell.update_app(|app| app.recovery.finish_writes(true));
    let mut shell = shell.restart(NAME, Exit::Crash);
    shell.click("Session");
    assert_eq!(note_words(&mut shell), mine);
    assert!(shell.read_app(|app| app.sessions.gv_conflict()));
    assert_eq!(fs::read(&file).unwrap(), before);
    shell.click_through(&["DM screen", "Resume session"]);
    shell.expect_tile_text("log", "Fog.", "play goes on in the draft");
}

/// A file can go away between a keystroke and the next save. The draft still takes words.
#[test]
fn a_missing_file_leaves_the_playing_draft_writable() {
    let sizes = crate::gui::harness::layouts("screen-session-draft", Seed::Campaign, |shell| {
        harbour(shell);
        load_note(shell, NOTE);
        let file = session_file(shell);
        let away = file.with_extension("away");
        let saved = fs::read(&file).unwrap();
        shell.press("ctrl-j");
        shell.type_text("Fog.");
        fs::rename(&file, &away).unwrap();
        shell.press("ctrl-s f5");
        assert!(sections::shows(shell, "what-happened").contains("Fog."));
        shell.expect_unclipped("Save my draft as a new file");
        shell.capture_layout("screen-session-draft");
        let size = tile_box(shell, "what-happened").size;
        shell.type_text(" Wind.");
        assert!(note_words(shell).contains("Fog. Wind."));
        shell.expect_absent(
            "Restore the note to write here.",
            "the draft still takes words",
        );
        shell.expect_no_target("id:play-repair", "the draft has its own choices");
        shell.click("Timeline");
        shell.press("ctrl-j");
        shell.expect_words("Session 1: The harbour");
        shell.capture_layout("screen-session-draft-panel");
        shell.type_text("The bell rang.");
        assert!(note_words(shell).contains("The bell rang."));
        assert_eq!(fs::read(away).unwrap(), saved);
        assert!(!file.exists());
        size
    });
    assert!(sizes.minimum.height < sizes.narrow.height && sizes.desktop.height < sizes.tall.height);
    assert!(sizes.compact.width < sizes.desktop.width && sizes.desktop.width < sizes.full_4k.width);
}

/// Two files of one session stop play. The line names both, and its link goes to the repair.
#[test]
fn two_files_of_one_session_stop_play_until_the_dm_chooses() {
    let mut shell = plain_session_screen("screen-waits-two", SIZES[0]);
    let session = shell.selected_session();
    let file = session_file(&mut shell);
    let name = crate::sessions::path_name(&file);
    shell.click_through(&["End play", "DM screen"]);
    let twin = file.with_file_name("Twin.md");
    fs::copy(&file, &twin).unwrap();
    shell.refresh_sessions();
    let line = shell.text_bounds(|text| {
        text.starts_with("Two files claim this session’s note: ")
            && [&*name, "Twin.md"].iter().all(|file| text.contains(file))
            && text.ends_with("Choose on the Session page first.")
    });
    assert!(line.is_some(), "{}", painted(&mut shell));
    shell.capture("screen-waits__03-two-files__960x1080");
    for page in ["DM screen", "Session"] {
        shell.click_through(&[page, "Play session"]);
        assert_eq!(shell.explicit_play(), None, "{page}");
    }
    shell.click_through(&["DM screen", "id:play-repair"]);
    let shown = (shell.page(), shell.selected_session());
    assert_eq!(shown, (Page::Sessions, session));
    shell.expect_unclipped(&format!("Make {name} a separate session"));
    shell.click("Make Twin.md a separate session");
    assert_eq!(session_file(&mut shell), file);
    shell.click_through(&["DM screen", "Play session"]);
    assert_eq!(shell.explicit_play(), session);
}

/// Each way to a new session says why it waits while a note does, and opens no form.
#[test]
fn a_new_session_says_why_it_waits() {
    let mut shell = at("screen-waits-played", SIZES[0]);
    shell.click_through(&["DM screen", "New session"]);
    shell.type_in("Session title", "Harbor raid");
    shell.replace_in("Date", "2025-12-24");
    shell.click("Create session");
    shell.update_app(|app| app.sessions.flush());
    shell.click_through(&["DM screen", "Play session", "End play"]);
    shell.update_app(|app| app.sessions.gv_note_set("The bell rang.\n"));
    edit_on_disk_then_flush(&mut shell);
    assert!(
        shell.read_app(|app| app.sessions.gv_locked()),
        "the note waits"
    );
    shell.click_through(&["DM screen", "Play session"]);
    shell.expect_contains("Its date is 2025-12-24.");
    let new = shell.expect_unclipped("id:play-question-new").center();
    // The DM gets the reason, as on the other New session buttons. The key says it too.
    let why = "Other sessions wait until you choose what to keep.";
    shell.hint_at(new, why);
    shell.press("escape ctrl-n");
    assert_eq!(shell.page(), Page::Screen);
    shell.expect_words(why);
    let reload = |shell: &mut Shell| {
        shell.update_app(|app| {
            let revision = app.sessions.editor_draft(false).unwrap().revision();
            app.sessions
                .draft_act(false, revision, crate::sessions::page::DraftAct::Reload);
        });
        assert_eq!(shell.page(), Page::Screen);
        assert!(!shell.read_app(|app| app.sessions.gv_locked()));
    };
    reload(&mut shell);
    assert!(
        !shell.shows_text(why),
        "a settled note no longer blocks Ctrl+N"
    );

    // A refusal that replaced the first one has its own reason to stay.
    shell.update_app(|app| app.sessions.gv_note_set("The bell rang again.\n"));
    edit_on_disk_then_flush(&mut shell);
    shell.press("ctrl-n");
    shell.expect_words(why);
    let other = "Choose a tile first.";
    shell.update_app(|app| app.screen.acts.refuse(other));
    reload(&mut shell);
    shell.expect_words(other);
    shell.update_app(|app| app.sessions.gv_note_set("The bell stopped.\n"));
    edit_on_disk_then_flush(&mut shell);
    shell.click("Session");
    shell.press("ctrl-n");
    shell.expect_words(why);
    shell.update_app(|app| {
        assert_eq!(app.sessions.acts.take_refusal().as_deref(), Some(why));
    });
    assert!(!shell.shows_text(why), "the shortcut’s reason has gone");
    shell.click("Prepare the next session");
    assert_eq!(shell.page(), Page::Sessions);
    assert!(shell.read_app(|app| app.sessions.form.is_none()));
    shell.expect_words(why);
    // With its only file gone, the Timeline has no session to offer.
    let file = session_file(&mut shell);
    fs::remove_file(file).unwrap();
    shell.update_app(|app| app.sessions.check_files());
    shell.click("Timeline");
    let new = shell
        .expect_unclipped("id:timeline-create-session")
        .center();
    shell.hint_at(new, why);
    shell.click_at(new);
    assert_eq!(shell.page(), Page::Timeline);
    assert!(shell.read_app(|app| app.sessions.form.is_none()));
}
