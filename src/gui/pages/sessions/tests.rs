//! Screenshots and interaction tests of the Session page. Captures pair with the references
//! by name (`<scenario>__<step>__<w>x<h>`).
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use crate::Page;
use crate::fixtures::Seed;
use crate::gui::harness::{Query, Shell};
use crate::gui::theme::TypeFace;
use crate::recording::Health;
use gpui::px;

const TITLE: &str = "Ash on the Road";
const SMALL: (f32, f32) = (960.0, 640.0);

impl Shell {
    fn session_named(&mut self, title: &str) -> Option<crate::sessions::Note> {
        self.read_app(|app| {
            app.sessions
                .gv_notes()
                .iter()
                .find(|note| note.title == title)
                .cloned()
        })
    }

    fn replace_in_note(&mut self, old: &str, new: &str) {
        let words = note_words(self);
        set_note(self, &words.replace(old, new));
    }

    fn session_form(&mut self) -> crate::sessions::page::Form {
        self.read_app(|app| app.sessions.form.clone().unwrap())
    }

    fn played_session(&mut self) -> Option<uuid::Uuid> {
        self.update_app(|app| app.sessions.gv_played())
    }

    fn explicit_play(&mut self) -> Option<uuid::Uuid> {
        self.update_app(|app| app.sessions.gv_explicit_play())
    }

    fn event_count(&mut self) -> usize {
        self.read_app(|app| app.timeline.events().len())
    }

    fn end_of_note(&mut self) {
        self.click("Note text");
        self.press("ctrl-end");
    }

    fn focus_note(&mut self) {
        let note = note_handle(self);
        self.update(|_, window, cx| note.focus(window, cx));
    }

    fn set_note_caret(&mut self, at: usize) -> crate::gui::kit::NoteHandle {
        let note = note_handle(self);
        self.update(|_, window, cx| note.set_caret(at, window, cx));
        note
    }

    fn focus_note_at(&mut self, at: usize) -> crate::gui::kit::NoteHandle {
        let note = note_handle(self);
        self.update(|_, window, cx| {
            note.set_caret(at, window, cx);
            note.focus(window, cx);
        });
        note
    }

    fn close_if_asked(&mut self) {
        if self.has_target("Close now") {
            self.click("Close now");
        }
    }

    #[track_caller]
    fn expect_note(&mut self, expected: &str, reason: &str) {
        assert_eq!(note_words(self), expected, "{reason}");
    }

    #[track_caller]
    fn undo_to_note(&mut self, expected: &str, reason: &str) {
        self.press("ctrl-z");
        self.expect_note(expected, reason);
    }

    #[track_caller]
    fn expect_in_note(&mut self, part: &str, reason: &str) {
        let note = note_words(self);
        assert!(
            note.contains(part),
            "{reason}: missing {part:?} in {note:?}"
        );
    }

    #[track_caller]
    fn expect_note_end(&mut self, end: &str, reason: &str) {
        let note = note_words(self);
        assert!(
            note.ends_with(end),
            "{reason}: expected {end:?} at the end of {note:?}"
        );
    }

    // At minimum width, exercise keyboard access for the same action.
    #[track_caller]
    fn play_action(&mut self, width: u32, target: &str) {
        if width == 960 {
            use crate::gui::kit::probe;
            assert!(
                (0..32).any(|_| {
                    self.press("tab");
                    probe::focused().is_some_and(|(focus, _)| Some(focus) == probe::find(target))
                }),
                "Tab reaches {target}"
            );
            self.press("enter");
        } else {
            self.click(target);
        }
    }
}

/// The plan shows the fights loaded during setup.
fn expect_fights(shell: &mut Shell) {
    assert!(
        shell.update_app(|app| !app.encounters.plan_kept().fights.is_empty()),
        "the campaign's fights are read"
    );
}

/// A session made through the form.
pub(crate) fn new_session(shell: &mut Shell, title: &str) {
    create_session(shell, title, Shell::type_text);
}

/// A title that sets up the same fixture at several window sizes.
pub(crate) fn fixture_session(shell: &mut Shell, title: &str) {
    create_session(shell, title, Shell::fixture_text);
}

fn create_session(shell: &mut Shell, title: &str, enter: fn(&mut Shell, &str)) {
    shell.click("New session");
    enter(shell, title);
    shell.click("Create session");
}

/// Create a session with the form defaults in one app update.
pub(crate) fn create_default_session(app: &mut crate::Splat) {
    app.sessions.gv_start_new_session();
    app.sessions.gv_form_create(&app.timeline);
}

pub(crate) fn play_new_session(app: &mut crate::Splat) {
    create_default_session(app);
    let id = app.sessions.gv_selected().unwrap();
    assert!(app.sessions.gv_start_play(id));
}

/// Open Sessions and create a session through the form.
pub(crate) fn new_session_on_page(shell: &mut Shell, title: &str) {
    shell.click("Session");
    new_session(shell, title);
}

/// Exercise the same workflows with a folder outside the campaign.
pub(crate) fn external_sessions(shell: &mut Shell) -> tempfile::TempDir {
    let outside = tempfile::tempdir().unwrap();
    shell.update_app(|app| {
        app.sessions
            .set_folder_text(outside.path().to_str().unwrap());
        app.sessions
            .folder_act(&app.timeline, crate::sessions::page::FolderAct::Save);
    });
    shell.settle();
    outside
}

/// Add a day and a journey through the plan's Add menu.
pub(crate) fn plan_travel_on_new_day(shell: &mut Shell) {
    shell.click("Plan");
    shell.click_through(&[
        "id:plan-add-more-button",
        "Day",
        "id:plan-add-more-button",
        "Travel",
    ]);
}

/// The open note's words, as its draft holds them.
pub(crate) fn note_words(shell: &mut Shell) -> String {
    shell.read_app(|app| {
        app.sessions
            .gv_note_words(&super::NoteView::Page)
            .unwrap_or_default()
    })
}

fn panel_words(shell: &mut Shell) -> String {
    shell.read_app(|app| {
        app.sessions
            .gv_note_words(&super::NoteView::Panel)
            .unwrap_or_default()
    })
}

/// `words` with two short paragraphs and forty lines more under `What happened`: taller than
/// any column, so a drag can scroll it (invented words).
fn long_note(words: &str) -> String {
    let lines: String = (1..=40)
        .map(|n| format!("Lantern line {n} of the night watch.\n\n"))
        .collect();
    words.replacen(
        "## What happened\n",
        &format!("## What happened\n\nThe ferryman waits by the reeds.\n\nGulls circle the mast.\n\n{lines}"),
        1,
    )
}

/// The open session note's file.
pub(crate) fn session_file(shell: &mut Shell) -> std::path::PathBuf {
    shell
        .read_app(|app| {
            app.sessions
                .gv_selected_note()
                .map(|note| note.path.clone())
        })
        .expect("the open note")
}

/// A sync tool has moved a run file or its folder outside Splat.
pub(crate) fn move_run_outside(from: &std::path::Path, to: &std::path::Path) {
    std::fs::rename(from, to).expect("an outside move of a run fixture");
}

/// Save the open note, edit its file, then run the disk check that reloads it.
pub(crate) fn change_note_outside(
    shell: &mut Shell,
    change: impl FnOnce(&mut Shell, &str) -> String,
) {
    shell.update_app(|app| app.sessions.flush());
    let path = session_file(shell);
    let file = std::fs::read_to_string(&path).expect("the note's file");
    std::fs::write(&path, change(shell, &file)).expect("the outside edit");
    shell.update_and_notify(|root| root.app.sessions.check_files());
}

/// Replace the saved body by an outside edit, keeping the rest of the file.
pub(crate) fn load_note_from_disk(
    shell: &mut Shell,
    words: &str,
    read_words: fn(&mut Shell) -> String,
) {
    change_note_outside(shell, |shell, file| {
        let body = read_words(shell);
        let prefix = file
            .strip_suffix(body.as_str())
            .expect("the file holds the saved words");
        format!("{prefix}{words}")
    });
}

fn load_note(shell: &mut Shell, words: &str) {
    load_note_from_disk(shell, words, note_words);
    shell.expect_note(words, "the disk check loaded the words");
}

/// The open note's words, as the DM's edit in the editor would leave them.
fn set_note(shell: &mut Shell, words: &str) {
    shell.update_and_notify(|root| root.app.sessions.gv_note_set(words));
}

fn edit_on_disk_then_flush(shell: &mut Shell) {
    shell.update_and_notify(|root| {
        root.app.sessions.simulate_disk_change();
        root.app.sessions.flush();
    });
}

/// Insert the fixture's plan text in the open session note.
fn set_plan_text(shell: &mut Shell, plan: &str) {
    let words = note_words(shell);
    set_note(
        shell,
        &words.replace(
            "## Plan for tonight\n",
            &format!("## Plan for tonight\n\n{plan}"),
        ),
    );
}

fn selected_label(shell: &mut Shell) -> Option<String> {
    shell.read_app(|app| {
        app.sessions
            .gv_selected_note()
            .map(crate::sessions::Note::label)
    })
}

#[test]
fn plain_evening_states() {
    let mut shell = Shell::new("plain-evening", Seed::Plain);
    shell.click("Session");
    expect_fights(&mut shell);
    shell.expect_contains("2 scenes and 1 event, in the plan");
    shell.capture("plain-evening__01-session-tonight__1200x800");
    shell.click_through(&["Plan", "Road to the ford"]);
    let before = shell.expect_unclipped("Note text");
    assert!(before.size.height >= crate::gui::theme::Type::Body.line_px() * 4.);
    assert!(
        before.size.height >= crate::gui::theme::Type::Prose.line_px() * 10.,
        "an open journey leaves ten lines to write"
    );
    shell.capture("plain-evening__02-session-tonight: Travel row open__1200x800");
    shell.click("More note space");
    assert!(shell.expect_unclipped("Note text").size.height > before.size.height);
    shell.click("More plan space");
    assert_eq!(shell.expect_unclipped("Note text"), before);
    shell.click_through(&["Road to the ford", "Shrine of Cinders"]);
    shell.capture("plain-evening__03-session-tonight: planned fight open__1200x800");
    // Gap 4: the opened played fight shows how it ended: each player's
    // final HP, `Log · Whole run · Timeline`, and the Log under them while it is open.
    use crate::fixtures::{PLAIN_LAST, PLAIN_PLAYED};
    let last = shell
        .read_app(|app| {
            app.sessions
                .gv_notes()
                .iter()
                .find(|note| note.label().contains(PLAIN_LAST))
                .map(|note| note.id)
        })
        .expect("the last session");
    shell.update_and_notify(|root| root.app.sessions.gv_choose(last));
    shell.expect_unclipped("Add a scene");
    shell.click(PLAIN_PLAYED);
    for words in ["Log", "Whole run", "Timeline", "Where"] {
        if words == "Timeline" {
            let key = shell.target_starting("id:plan-fight-timeline-");
            shell.expect_bounds(
                Query::under(key.trim_start_matches("id:").to_owned(), words),
                "the played fight’s Timeline link",
            );
        } else {
            shell.expect_bounds(words, &format!("the played fight's block shows {words}"));
        }
    }
    let names = crate::gui::kit::probe::names();
    assert!(
        names
            .iter()
            .any(|name| name.starts_with("Brannoch Vale: 58/62 HP")),
        "its players' final HP show, each with its whole line: {names:?}"
    );
    shell.capture("plain-evening__04-session-last: played fight open__1200x800");
    shell.settle();
    let reads = splat_campaign::encounter_run::body_reads();
    shell.frame_cost(3);
    assert_eq!(
        splat_campaign::encounter_run::body_reads(),
        reads,
        "an expanded fight reads no run bodies on redraw"
    );
    shell.click("Log");
    assert!(
        shell.read_app(|app| app.sessions.gv_fight_log_open()),
        "Log opens the log"
    );
    shell.capture("plain-evening__04-session-last: played fight log__1200x800");
    // `Add rewards` writes the block under `Loot and rewards`, and the note beside the plan
    // shows it: its caret goes to the block's last line (review 2, finding 4).
    let rewards = shell.target_starting("Add rewards: The Toll Bridge Brawl");
    shell.click(&rewards);
    let words = note_words(&mut shell);
    let heading = words
        .find("## Loot and rewards")
        .expect("the rewards heading");
    let note = note_handle(&mut shell);
    let caret = shell.inspect(|cx| note.read(cx).selection.end);
    let block = &words[heading..caret];
    let fight = rewards.trim_start_matches("Add rewards: ");
    assert!(
        caret > heading
            && block.contains(&format!("|{fight}]]"))
            && words[caret..].starts_with('\n'),
        "the caret {caret} ends the block's last line under the heading at {heading}: {block:?}"
    );
    // B4: the request to show the caret opened that block and brought it into view.
    let (open, bounds) = shell.inspect(|cx| {
        (
            note.model(cx, |model| model.seat().map(|seat| seat.range())),
            note.caret_bounds(cx),
        )
    });
    let open = open.expect("the block is open");
    assert!(
        open.contains(&(caret - 1)),
        "the rewards block is open: {open:?}"
    );
    let frame = shell.expect_bounds("Note text", "the note's frame");
    let bounds = bounds.expect("the caret is drawn");
    assert!(
        bounds.top() >= frame.top() && bounds.bottom() <= frame.bottom(),
        "the caret {bounds:?} is in view in {frame:?}"
    );
    // A sync edits the same file, then leaves two files with its ID.
    let path = shell.read_app(|app| {
        app.encounters
            .saved_runs()
            .iter()
            .find(|row| row.encounter == PLAIN_PLAYED)
            .unwrap()
            .path
            .clone()
    });
    let mut file: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let brannoch = file["state"]["participants"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|row| row["name"] == "Brannoch Vale")
        .unwrap();
    brannoch["hp"] = 57.into();
    std::fs::write(&path, file.to_string()).unwrap();
    shell.update_app(|app| app.check_files());
    shell.settle();
    assert!(
        crate::gui::kit::probe::names()
            .iter()
            .any(|name| name.starts_with("Brannoch Vale: 57/62 HP")),
        "the same file has new HP"
    );
    let twin = path.with_file_name("Twin.json");
    std::fs::copy(&path, &twin).unwrap();
    shell.update_app(|app| app.check_files());
    shell.settle();
    assert!(
        shell.has_text(|words| words.contains("Several files use run")),
        "name the ambiguous fight"
    );
    std::fs::remove_file(twin).unwrap();
    shell.update_app(|app| app.check_files());
    shell.settle();
    let reads = splat_campaign::encounter_run::body_reads();
    shell.show_page(Page::Campaign);
    shell.show_page(Page::Sessions);
    shell.settle();
    assert_eq!(
        splat_campaign::encounter_run::body_reads(),
        reads,
        "switching pages reads no run bodies"
    );
    new_session(&mut shell, "The Shrine");
    assert!(
        selected_label(&mut shell).is_some_and(|label| label.ends_with("The Shrine")),
        "the new session is made and selected"
    );
    shell.capture("plain-evening__16-session-new__1200x800");
}

#[test]
fn combat_starts_play_but_setup_and_reading_history_do_not() {
    use crate::encounter_run::Command;
    let mut shell = Shell::new("play-combat", Seed::Campaign);
    new_session_on_page(&mut shell, "Today");
    let today = shell.selected_session().unwrap();
    crate::gui::pages::run::test_open::start(&mut shell, "Encounters/Shrine of Cinders.md");
    assert_eq!(shell.played_session(), None);
    assert!(shell.read_app(|app| app.sessions.play_lock().is_none()));
    shell.update_and_notify(|root| {
        let run = root.app.encounters.run_mut().unwrap();
        for index in 0..run.state().participants.len() {
            run.apply(Command::Initiative(index, Some(20 - index as i64)))
                .unwrap();
        }
    });
    shell.click("Start round 1");
    assert_eq!(shell.played_session(), Some(today));
    assert!(shell.read_app(|app| app.sessions.play_lock().is_some()));
    shell.update_and_notify(|root| {
        root.app
            .encounters
            .run_mut()
            .unwrap()
            .apply(Command::End("Party won".into()))
            .unwrap();
    });
    let path = shell.read_run(|run| run.path().unwrap().to_owned());
    shell.click("Close fight");
    assert_eq!(shell.played_session(), Some(today));
    shell.click_through(&["DM screen", "End play"]);
    shell.update_and_notify(|root| {
        let campaign = root.app.campaigns.active_campaign().unwrap();
        root.app.encounters.open_saved_run(&path, &campaign);
    });
    assert!(!shell.read_app(|app| app.encounters.has_run()));
    shell.show_page(crate::Page::Encounters);
    shell.expect_words("Final state");
    assert_eq!(shell.played_session(), None);
    assert!(shell.read_app(|app| app.sessions.play_lock().is_none()));
}

#[test]
fn carry_whole_scenes_and_open_threads() {
    let mut shell = Shell::new("session-carry-tasks", Seed::Campaign);
    let rowan = shell.world_entry("NPCs/Rowan.md", "npc", "");
    new_session_on_page(&mut shell, "Dawn");
    shell.reload_index(Some(rowan));
    let dusk = "- [ ] Cross the ford\n  - at dusk\n    - Bring rope";
    set_note(
        &mut shell,
        &format!(
            "## Plan for tonight\n- [x] Cross the ford\n  - at dawn\n{dusk}\n\n## Open threads\n- [ ] Ask [[Rowan]]\n"
        ),
    );
    new_session(&mut shell, "Night");
    shell.click("Plan");
    set_plan_text(&mut shell, "- [ ] Ask [[Rowan]]\n");
    shell.click_through(&["Carry over", "Play session"]);
    let thread = |shell: &mut Shell| {
        shell.update_app(|app| {
            app.sessions
                .open_threads(&app.lookup.index().unwrap())
                .unwrap()
                .on(rowan)
                .first()
                .cloned()
        })
    };
    assert_eq!(
        thread(&mut shell).map(|t| t.words).as_deref(),
        Some("Ask Rowan"),
        "a planned scene cannot stand in for a World thread"
    );
    shell.click_through(&["End play", "Not done: Ask Rowan"]);
    new_session(&mut shell, "Morning");
    let path = session_file(&mut shell);
    let before = std::fs::read(&path).unwrap();
    shell.click("Carry over");
    let body = note_words(&mut shell);
    assert_eq!(
        crate::sessions::section_text(&body, "Plan for tonight").as_deref(),
        Some(dusk),
        "only dusk survives two carries, once and whole"
    );
    shell.click("Undo carry over from Session 2");
    assert_eq!(
        std::fs::read(&path).unwrap(),
        before,
        "Undo restores the exact destination"
    );
    shell.click_through(&["Carry over", "Play session"]);
    let task = thread(&mut shell).expect("the unfinished thread reaches Morning");
    let session = shell.selected_session().unwrap();
    shell.update_app(|app| {
        app.sessions.change_thread(
            &app.lookup.index().unwrap(),
            session,
            rowan,
            crate::sessions::page::threads::Edit::Complete(task),
        )
    });
    assert!(
        thread(&mut shell).is_none(),
        "completing the carried task retires the World thread"
    );
}

fn review_job(root: &mut crate::gui::SplatRoot, seconds: u64) {
    root.app
        .sessions
        .simulate_job(crate::processing::Progress::Asking {
            pass: crate::processing::Pass::Review,
            seconds,
        });
}

fn fail_recording_review(shell: &mut Shell, reason: &str) {
    shell.update_and_notify(|root| {
        review_job(root, 9);
        root.app.sessions.simulate_job_end(Err(reason.into()));
    });
}

// Interaction tests: the main flows, driven through presses and keys.

/// A jump opens one cell and keeps the exact position in the session draft.
pub(crate) fn expect_table_caret(shell: &mut Shell, row: usize, column: usize, target: &str) {
    shell.settle();
    let note = note_handle(shell);
    let at = note_words(shell).find(target).expect("target in the note");
    shell.inspect(|cx| {
        assert_eq!(
            note.model(cx, |model| model.active_cell().map(|c| (c.row, c.column))),
            Some((row, column)),
            "open the cell containing {target}"
        );
        assert_eq!(note.caret(cx), at);
    });
}

fn review_saved_body(shell: &mut Shell) -> String {
    let file = std::fs::read_to_string(session_file(shell)).unwrap();
    let saved = crate::sessions::body_of(&file).to_owned();
    assert_eq!(saved, note_words(shell));
    saved
}

/// Two selected lines a drop must keep (invented words).
const TWO_LINES: &str = "Gulls circle the mast.\nThe ferryman waits by the reeds.";

/// Drag from `from` onto a selection. Insert the link to `file` at the pointer, as the one
/// writer writes it (`written_link`), and
/// that link opens `file` (and its heading); one Ctrl+Z puts the words back.
fn dropped_link(
    shell: &mut Shell,
    from: gpui::Point<gpui::Pixels>,
    file: &crate::lookup::EntryFile,
) {
    // The panel's note, else the page's.
    let note = shell.read(|root| {
        super::note::handle(root, super::NoteView::Panel)
            .filter(|_| root.app.sessions.notes_open)
            .unwrap_or_else(|| page_note_handle(root))
    });
    let before = note_words(shell);
    let window = shell.inspect(|cx| note.window(cx));
    let start = before.find(TWO_LINES).expect("the two lines");
    let end = start + TWO_LINES.len();
    assert!(
        window.start <= start && end <= window.end,
        "the two lines are in what the note shows"
    );
    shell.update({
        let note = note.clone();
        move |_, window, cx| note.select(start..end, window, cx)
    });
    let at = start + TWO_LINES.find("ferryman").unwrap();
    let to = shell.inspect(|cx| {
        note.bounds_at(at, cx)
            .expect("a place inside the selection")
            .center()
    });
    assert!(shell.expect_unclipped("Note text").contains(&to));
    shell.drag(from, to);
    let link = shell.read_app(|app| {
        let index = app.lookup.index().expect("the index");
        crate::gui::links::written_entry_link(
            &index,
            file,
            None,
            splat_content_ui::note_editor::LinkContext::Prose,
        )
        .expect("a link")
        .text()
        .to_owned()
    });
    let linked = note_words(shell);
    assert_eq!(
        linked,
        format!("{}{link}{}", &before[..at], &before[at..]),
        "the link lands at the pointer and keeps both selected lines"
    );
    let target = link
        .trim_start_matches("[[")
        .trim_end_matches("]]")
        .split('|')
        .next()
        .unwrap()
        .to_owned();
    let opens = shell.read_app(|app| {
        app.lookup
            .index()
            .expect("the index")
            .note_link(&target, None)
    });
    assert!(
        matches!(
            &opens,
            crate::lookup::card::Destination::Object { path, heading, .. }
                if *path == file.path && *heading == file.heading
        ),
        "the dropped link opens the entry's own file: {link} opens {opens:?}, not {file:?}"
    );
    shell.undo_to_note(&before, "one Ctrl+Z takes the dropped link back");
}

/// A press on no control inside the run page: above its dock (the Amount row), at the page
/// area's right, below the last row of the roster.
pub(crate) fn run_blank(shell: &mut Shell) -> gpui::Point<gpui::Pixels> {
    let amount = shell.expect_bounds("Amount", "the run's Amount");
    let right = page_blank(shell, Corner::BottomRight);
    gpui::point(right.x, amount.top() - gpui::px(48.0))
}

/// A corner of the page area, inside its padding (the page's content fills the page area).
#[derive(Clone, Copy, Debug)]
pub(crate) enum Corner {
    BottomLeft,
    BottomRight,
}

/// A press on no control inside the page's own body: a bottom corner of the page area.
pub(crate) fn page_blank(shell: &mut Shell, corner: Corner) -> gpui::Point<gpui::Pixels> {
    use crate::gui::theme::{M, S};
    shell.update(|root, window, cx| {
        let viewport = window.viewport_size();
        let y = viewport.height - S - gpui::px(8.0);
        let x = match corner {
            Corner::BottomLeft => root.rail_width(window, cx) + M + gpui::px(8.0),
            Corner::BottomRight => {
                viewport.width - root.side_width(window, cx).unwrap_or_default() - M - gpui::px(8.0)
            }
        };
        gpui::point(x, y)
    })
}

fn expect_draft_picker(shell: &mut Shell) -> gpui::Size<gpui::Pixels> {
    let note = note_handle(shell);
    let mut room = shell.inspect(|cx| note.scroll(cx).bounds());
    room.size.width -= crate::gui::theme::SCROLL_BAR_WIDTH;
    let picker = shell.expect_unclipped("Link picker");
    assert_eq!(
        picker.intersect(&room),
        picker,
        "picker outside the draft {room:?}"
    );
    picker.size
}

/// The event `id` as the Timeline holds it.
fn event_of(root: &crate::gui::SplatRoot, id: &str) -> crate::timeline::Event {
    root.app
        .timeline
        .events()
        .iter()
        .find(|event| event.id == id)
        .cloned()
        .expect("the event")
}

/// The events of the selected session's plan, as the Timeline holds them.
fn timeline_events(shell: &mut Shell) -> Vec<crate::timeline::Event> {
    shell.read_app(|app| app.timeline.events().to_vec())
}

#[test]
fn npc_in_a_split_draft() {
    let cards = crate::gui::harness::layout(
        "session-split-npc",
        Seed::Campaign,
        |shell| {
            new_session_on_page(shell, "At the ford");
            set_note(shell, "## Watch\n\nAsk the guard.\n\nWho holds the key?");
            shell.choose_menu("Left panel view", "Outline");
            shell.end_of_note();
            shell.type_text(" /gen");
            shell.press("enter");
        },
        |shell| {
            let card = expect_draft_picker(shell);
            shell.expect_unclipped("NPC name");
            shell.expect_unclipped("Save NPC");
            shell.expect_unclipped("Reroll all");
            // The last field must remain reachable when the fields scroll.
            shell.press("tab tab tab tab tab tab tab");
            shell.expect_unclipped("NPC want");
            shell.press("shift-tab shift-tab shift-tab shift-tab shift-tab shift-tab");
            shell.expect_unclipped("NPC name");
            card
        },
    );
    assert!(
        cards.narrow.width < cards.desktop.width,
        "more room for the NPC fields"
    );
    assert!(
        cards.minimum.height < cards.narrow.height,
        "more NPC fields in view"
    );
}

#[test]
fn discarded_npc_layout() {
    let views = crate::gui::harness::layout(
        "session-npc-discard",
        Seed::Campaign,
        |shell| {
            shell.expect_index();
            new_session_on_page(shell, "Watch at the ford");
            set_note(shell, &long_note("At the crossing.\n\n## What happened\n"));
            shell.click("Note text");
            shell.press("ctrl-home end");
            shell.type_text(" /gen");
            shell.press("enter");
            shell.replace_in("NPC name", "Nessa Grey");
            shell.click("Discard");
        },
        |shell| {
            let frame = shell.expect_unclipped("Note text");
            // A result now lives inside the frame. Check the actual text
            // viewport for overlap and the outer frame for movement.
            let note = note_handle(shell);
            let editor = shell.inspect(|cx| note.scroll(cx).bounds());
            let undo = shell.expect_unclipped("Undo discard of Nessa Grey");
            assert!(
                undo.top() >= editor.bottom(),
                "the Undo action {undo:?} clears the editor {editor:?}"
            );
            let visible = shell
                .visible_words()
                .filter(|line| line.starts_with("Lantern line"))
                .count();
            assert!(visible > 0);
            shell.click("Hide NPC reminder");
            shell.expect_no_target("Undo discard of Nessa Grey", "the receipt is hidden");
            assert_eq!(
                shell.expect_unclipped("Note text"),
                frame,
                "hiding the receipt keeps the frame still"
            );
            let restored = shell.inspect(|cx| note.scroll(cx).bounds());
            assert!(
                restored.size.height > editor.size.height,
                "hiding the receipt returns space to the text"
            );
            shell.click("Note text");
            shell.press("ctrl-end enter");
            shell.type_text("/");
            for command in [
                "Create NPC",
                "Create location",
                "Create organization",
                "Create event",
                "Create storyline",
            ] {
                let row = shell.target_starting(command);
                shell.expect_unclipped(&row);
            }
            shell.capture_step("session-commands__menu");
            shell.type_text("org");
            shell.press("enter");
            shell.expect_unclipped("Organization name");
            shell.type_text("The watch");
            let choice = shell.target_starting("Create organization “The watch”");
            let bounds = shell.expect_unclipped(&choice);
            assert!(bounds.size.height >= crate::gui::theme::Density::Glance.row());
            shell.capture_step("session-commands__name");
            shell.press("escape");
            assert!(note_words(shell).ends_with("/org"));
            shell.click("Undo discard of Nessa Grey");
            shell.expect_unclipped("NPC name");
            shell.press("escape");
            shell.click("Hide NPC reminder");
            shell.expect_no_target("Resume NPC", "the draft is still held for /gen");
            (frame.size.width, visible)
        },
    );
    assert!(views.minimum.1 < views.narrow.1);
    assert!(views.compact.1 < views.desktop.1 && views.desktop.1 < views.tall.1);
    assert_eq!(views.tall.1, views.full_4k.1);
    assert_eq!(views.minimum.0, views.narrow.0);
    assert!(views.minimum.0 < views.compact.0);
    assert!(views.compact.0 < views.desktop.0);
    assert_eq!(views.desktop.0, views.tall.0);
    assert!(views.tall.0 < views.full_4k.0);
}

fn expect_aligned_editors(shell: &mut Shell) {
    shell.settle();
    let left = shell.expect_unclipped("Left note text");
    let main = shell.expect_unclipped("Note text");
    assert_eq!(left.bottom(), main.bottom(), "one bottom edge");
}

/// The note's editor of the open session on the page.
fn note_handle(shell: &mut Shell) -> crate::gui::kit::NoteHandle {
    shell.read(page_note_handle)
}

fn page_note_handle(root: &crate::gui::SplatRoot) -> crate::gui::kit::NoteHandle {
    super::note::page_editor(root).expect("the note's editor")
}

fn panel_note_handle(root: &crate::gui::SplatRoot) -> crate::gui::kit::NoteHandle {
    super::note::handle(root, super::NoteView::Panel).expect("the panel's editor")
}

/// A campaign where the DM has saved a layout without a scene reader. The
/// free space below the plan lets the DM move a new reader or make it taller.
fn saved_grid_without_scene(shell: &mut Shell) {
    shell.click("DM screen");
    shell.outside_change(br#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
        { "id": "players", "col": 0, "row": 0, "cols": 4, "rows": 3, "tabs": [{ "id": "party", "kind": "party" }] },
        { "id": "plan", "col": 4, "row": 0, "cols": 4, "rows": 4, "tabs": [{ "id": "plan", "kind": "encounters" }] },
        { "id": "pin", "col": 8, "row": 0, "cols": 4, "rows": 5, "tabs": [{ "id": "pin", "kind": "section", "heading": "What happened" }] },
        { "id": "book", "col": 0, "row": 3, "cols": 4, "rows": 8, "tabs": [{ "id": "book", "kind": "lookup" }] }
    ] } ] }"#);
}

/// Add the reader through the same catalogue as any other tile.
fn add_current_scene(shell: &mut Shell) {
    shell.click_through(&["Arrange", "Add tile"]);
    shell.expect_unclipped("Current section");
    shell.click_through(&["Current section", "Done"]);
    shell.expect_bounds("tile Current section", "the reader has its own tile");
}

/// The draft ends one page gutter before Lookup or the window edge.
fn expect_draft_edge(shell: &mut Shell, edge: gpui::Pixels) {
    shell.expect_no_target("Resize note column", "the draft has no separate splitter");
    assert_eq!(
        shell.expect_unclipped("Note text").right() + crate::gui::theme::M,
        edge
    );
}

#[test]
fn notebook_layout() {
    const CROSSING: &str = "Before dawn, the ferryman found a second set of tracks on the bank. \
        They led from the water to the locked gate at the foot of the tower. \
        The watch captain had the only key, but the guards heard a bell inside. \
        When the party reached the gate, the tracks had vanished and the river had risen \
        to the first step.";
    let views = crate::gui::harness::layout(
        "session-notebook",
        Seed::Campaign,
        |shell| {
            shell.click("Session");
            fixture_session(shell, "Watch at the ford");
            let size = shell.size();
            shell.capture_step("session-notebook__template");
            let recap = shell
                .text_bounds(|line| line == "Recap of last time")
                .expect("the first heading in Formatted");
            shell.click("id:session-source");
            shell.capture_step("session-notebook__template-source");
            let source = shell
                .text_bounds(|line| line == "## Recap of last time")
                .expect("the first heading in Source");
            assert!(
                (source.top() - recap.top()).abs() < px(2.),
                "Source must start at the same session body: {recap:?} vs {source:?}"
            );
            shell.click("id:session-source");
            set_note(
                shell,
                &format!(
                    "## What happened\n\nMara led the party across the flooded ford. The ferryman refused their silver and asked for news of his brother instead.\n\n## At the old mill\n\nThere was salt on the windowsill. A dry rope led from the mill wheel into the reeds.\n\n{CROSSING}\n\n- A brass key with a blue ribbon\n- The watch captain’s seal\n\n## Open threads\n\nWho rings the bell when the tide turns?"
                ),
            );
            shell.click("New session");
            shell.expect_unclipped("Session title");
            shell.expect_unclipped("Search the sessions");
            assert!(
                shell.shows_text("Session 1: Watch at the ford"),
                "the list identifies the prior session"
            );
            assert!(
                shell.has_text(|line| line.starts_with("2026-01-01")),
                "the prior date stays in the list"
            );
            assert!(
                !shell.has_text(
                    |line| line.contains("Watch at the ford") && line.contains("2026-01-01")
                ),
                "the new form has no duplicate heading"
            );
            shell.capture_step("session-notebook__new");
            shell.fixture_text("The drowned bell");
            shell.click("Create session");
            set_note(
                shell,
                "## The flooded chapel\n\nThe bell sounds twice beneath the water. At low tide, the tip of the steeple breaks the surface.\n\n**Mara** knows a dry path through the crypt. She wants the captain’s seal before she will lead the way.\n\n## Secrets and clues\n\n- The ferryman’s brother lit a lamp in the tower last night.\n- The brass key opens the west door.\n- Fresh tracks lead back to the mill.\n\n## At the table\n\nAsk who stays with the boat as the water rises.\n\n## Open threads\n\nWhere did the missing watch go?",
            );
            shell.press("ctrl-s");
            shell.settle();
            shell.expect_no_target("Search the sessions", "the list opens on demand");
            shell.expect_no_target("id:plan-add-fight-button", "start in the draft");
            shell.expect_no_target("Session outline", "no fixed outline");
            shell.capture_step("session-notebook__pair");
            expect_draft_edge(shell, size.width);
            let toggle = shell.expect_unclipped("Source");
            shell.click("id:session-source");
            shell.capture_step("session-notebook__source");
            assert_eq!(
                shell.expect_unclipped("Formatted"),
                toggle,
                "the toggle stays in the same place in both views"
            );
            shell.click("id:session-source");
            shell.press("ctrl-k");
            shell.wait_until("the guard is indexed", |root| {
                root.app.lookup.index().is_some() && !root.app.lookup.busy()
            });
            shell.type_text("Guard");
            shell.press("enter");
            shell.click("Keep Lookup open");
        },
        |shell| {
            let draft = shell.expect_unclipped("Note text");
            let automatic = shell.has_target("Comparison session");
            let title = shell.expect_unclipped("Session picker");
            let lookup = shell.expect_unclipped("Keep Lookup open");
            let divider = shell.expect_unclipped("Resize Lookup column");
            assert!(
                divider.left() - draft.left() <= crate::gui::theme::PANEL_DRAG_MAX_WIDTH * 2.,
                "keep Lookup beside the writing area: {draft:?} to {divider:?}"
            );
            let size = shell.size();
            let capture = |shell: &mut Shell, view: &str| {
                shell.capture_step(&format!("session-notebook__{view}"));
            };
            let original = note_words(shell);
            let selected = shell.selected_session();
            shell.click("Left panel view");
            capture(shell, "selector");
            shell.expect_no_target("Add a fight", "planning actions stay closed in the draft");
            for item in [
                "Compare",
                "Editor",
                "Outline",
                "Canvas",
                "Recordings",
                "All sessions",
            ] {
                shell.expect_unclipped(Query::menu(item));
            }
            shell.click(Query::menu("Compare"));
            capture(shell, "reference");
            let previous = shell.expect_unclipped("Comparison session");
            shell.expect_unclipped("Open compared session");
            if size == gpui::size(px(SMALL.0), px(SMALL.1)) {
                shell.screen_reader();
                assert_eq!(
                    shell.accessible("ComboBox", "Comparison session")["value"],
                    "Session 1: Watch at the ford",
                    "the comparison uses the session label"
                );
            }
            for arrow in ["Older session", "Newer session"] {
                let nav = shell.expect_unclipped(arrow);
                assert!(
                    nav.top() >= previous.bottom() || nav.left() >= previous.right(),
                    "navigation leaves room for the comparison title"
                );
                assert!(
                    nav.top() < previous.bottom() && nav.bottom() > previous.top(),
                    "arrows share the picker row"
                );
            }
            let split = shell.expect_unclipped("Resize sessions column");
            assert!(
                previous.size.width >= super::LIST_MIN - crate::gui::theme::L,
                "room for the reference picker: {previous:?}, splitter {split:?}"
            );
            let writing = shell.expect_unclipped("Note text");
            let last = shell.expect_unclipped("id:last-time-link");
            assert!(last.left() >= writing.left());
            let identifier = shell.read_window(|window, _| {
                crate::gui::kit::measure::width(window, crate::gui::theme::Type::Body, "Session 1…")
            });
            assert!(
                last.size.width >= identifier,
                "Last time keeps the session number"
            );
            let carry = shell.expect_unclipped("Carry over");
            assert!(carry.left() >= last.right() || carry.top() >= last.bottom());
            assert!(previous.right() < split.left() && split.right() < writing.left());
            assert!(writing.left() - split.right() <= crate::gui::theme::L);
            let divider = shell.expect_unclipped("Resize Lookup column");
            expect_draft_edge(shell, divider.center().x);
            assert!(shell.expect_unclipped("Note state").left() >= writing.left());
            let toggle = shell.expect_unclipped("Hide left panel");
            if size == gpui::size(px(1200.), px(800.)) {
                for at in 0..4 {
                    shell.click_at(toggle.center());
                    let shown = at % 2 == 1;
                    let name = if shown {
                        "Hide left panel"
                    } else {
                        "Show left panel"
                    };
                    assert_eq!(toggle.center(), shell.expect_unclipped(name).center());
                    assert_eq!(shell.has_target("Comparison session"), shown);
                }
            }
            shell.press("ctrl-shift-\\");
            capture(shell, "folded");
            shell.expect_no_target("Comparison session", "folded panel");
            assert_eq!(
                toggle.center(),
                shell.expect_unclipped("Show left panel").center()
            );
            assert_eq!(lookup, shell.expect_unclipped("Keep Lookup open"));
            assert_eq!(title, shell.expect_unclipped("Session picker"));
            shell.press("ctrl-shift-\\");
            shell.expect_unclipped("Comparison session");
            shell.expect_no_target("Edit session details", "edit the title or date directly");
            shell.expect_unclipped("Rename session");
            shell.expect_unclipped("Edit date");
            shell.click("More actions for this session");
            capture(shell, "actions");
            let lookup_edge = shell.expect_unclipped("Resize Lookup column");
            for item in ["Edit date…", "Delete session"] {
                let action = shell.expect_unclipped(item);
                assert!(
                    action.right() <= lookup_edge.left(),
                    "{item} {action:?} crosses the Lookup splitter {lookup_edge:?}"
                );
            }
            shell.press("escape");
            shell.click("Rename session");
            capture(shell, "rename");
            let title_field = shell.expect_unclipped("Session title");
            let number = shell.expect_unclipped("Number");
            let date = shell.expect_unclipped("Date");
            assert!(number.bottom() <= date.top() && title_field.bottom() <= date.top());
            assert!(
                !shell.shows_text("Session 2: The drowned bell"),
                "the title is already in the field"
            );
            shell.expect_unclipped("Save session");
            shell.expect_unclipped("Cancel");
            let below = shell.expect_unclipped("Note text");
            assert!(date.bottom() <= below.top());
            assert_eq!(
                below.top(),
                writing.top(),
                "rename keeps the draft in place"
            );
            shell.expect_unclipped("Carry over");
            shell.expect_words("recap and 1 open thread");
            shell.expect_unclipped("Left panel view");
            shell.press("ctrl-j");
            assert!(shell.lookup_open());
            shell.expect_unclipped("Session title");
            shell.expect_contains("Press Escape to keep the draft");
            shell.click_through(&["Cancel", "Edit date"]);
            capture(shell, "date");
            let menu = shell.expect_unclipped("More actions for this session");
            let record = shell.expect_unclipped("Record this session");
            assert!(
                menu.top() < record.bottom() && record.top() < menu.bottom(),
                "the session menu stays on the recording action’s row"
            );
            shell.expect_unclipped("Date");
            shell.expect_unclipped("Save session");
            shell.expect_unclipped("Note state");
            shell.expect_words("Note saved");
            shell.press("escape");
            shell.expect_unclipped("Session picker");
            shell.expect_unclipped("Keep Lookup open");
            assert_eq!(shell.selected_session(), selected);
            assert_eq!(note_words(shell), original);
            for (name, view, target) in [
                ("Editor", "editor", "Left note text"),
                ("Outline", "outline", "Session outline"),
                ("All sessions", "list", "Search the sessions"),
                ("Recordings", "recordings", "Hide left panel"),
            ] {
                shell.choose_menu("Left panel view", name);
                capture(shell, view);
                let left = shell.expect_unclipped(target);
                if name != "Editor" {
                    assert_eq!(
                        split,
                        shell.expect_unclipped("Resize sessions column"),
                        "{view}"
                    );
                    assert_eq!(writing, shell.expect_unclipped("Note text"), "{view}");
                }
                if name == "Editor" {
                    let writing = shell.expect_unclipped("Note text");
                    assert!(left.size.width >= crate::gui::theme::PANEL_MIN_WIDTH);
                    let stacked = left.bottom() < writing.top();
                    if stacked {
                        assert_eq!(left.size.width, writing.size.width);
                        shell.expect_no_target(
                            "Resize sessions column",
                            "both editors use the full width",
                        );
                    } else {
                        assert!(
                            left.right() < shell.expect_unclipped("Resize sessions column").left()
                        );
                        expect_aligned_editors(shell);
                    }
                    shell.expect_unclipped("Source in left editor");
                    shell.click("Left note text");
                    shell.press("ctrl-h");
                    shell.type_text("Mara");
                    capture(shell, "editor-replace");
                    shell.expect_unclipped("Replace with");
                    shell.expect_unclipped("Replace all");
                    assert_eq!(writing, shell.expect_unclipped("Note text"));
                    assert_eq!(left, shell.expect_unclipped("Left note text"));
                    shell.press("escape");
                    shell.expect_unclipped("Carry over");
                    shell.expect_words("recap and 1 open thread");
                    shell.click("Plan");
                    capture(shell, "editor-events");
                    shell.expect_unclipped("Add a scene");
                    if stacked {
                        let upper = shell.expect_unclipped("Left note text");
                        assert!(upper.bottom() < shell.expect_unclipped("Note text").top());
                    } else {
                        expect_aligned_editors(shell);
                    }
                    shell.click("Plan");
                }
                if name == "Outline" {
                    shell.click("Secrets and clues");
                    let story = shell.expect_unclipped("Make storyline…");
                    let pin = shell.expect_unclipped("id:outline-pin");
                    assert!(
                        story.right() + crate::gui::theme::S <= pin.left()
                            || story.bottom() <= pin.top()
                    );
                    assert!(story.right() < split.left() && pin.right() < split.left());
                    capture(shell, "outline-actions");
                }
                if name == "All sessions" {
                    let note = shell.expect_unclipped("Note text");
                    let list = shell.expect_unclipped("id:session-list-keys");
                    assert!(list.right() < note.left());
                    let cue = shell
                        .text_bounds(|line| line == "Takes new events")
                        .expect("destination");
                    let needs = shell.read_window(|window, _| {
                        crate::gui::kit::measure::width(
                            window,
                            crate::gui::theme::Type::Small,
                            "Takes new events",
                        )
                    });
                    assert!(
                        cue.size.width + px(1.) >= needs,
                        "the date leaves space for the destination: {cue:?}"
                    );
                    shell.click("Plan");
                    capture(shell, "events");
                    let add = shell.expect_unclipped("Add a scene");
                    for action in ["Add a fight", "Add a group", "Rest", "More to add"] {
                        assert_eq!(add.center().y, shell.expect_unclipped(action).center().y);
                    }
                    if size.width <= px(1200.) {
                        assert!(
                            shell.expect_unclipped("Note text").size.width > writing.size.width
                        );
                        shell.press("ctrl-\\");
                    }
                    shell.expect_unclipped("Search the sessions");
                    shell.expect_unclipped("Note text");
                    shell.click("Plan");
                }
                shell.expect_unclipped("Left panel view");
                assert_eq!(shell.selected_session(), selected);
            }
            let reference = automatic.then(|| {
                shell.choose_menu("Left panel view", "Compare");
                let paragraph = |shell: &mut Shell| {
                    shell
                        .text_bounds(|line| line == CROSSING)
                        .expect("the crossing")
                        .size
                };
                let text = paragraph(shell);
                shell.drag(
                    split.center(),
                    gpui::point(
                        previous.left() + crate::gui::theme::PANEL_MIN_WIDTH,
                        split.center().y,
                    ),
                );
                assert!(
                    text.height < paragraph(shell).height,
                    "the wider default saves a line"
                );
                (previous.size.width, text.width)
            });
            (draft.size, reference, below.size)
        },
    );
    assert!(views.minimum.1.is_none() && views.narrow.1.is_none() && views.compact.1.is_none());
    let desktop = views.desktop.1.expect("comparison at desktop width");
    let wide = views.full_4k.1.expect("comparison at full width");
    assert_eq!(views.tall.1, Some(desktop));
    assert!(
        wide.0 > desktop.0 && wide.1 > desktop.1,
        "the title and the paragraph use the extra width: {desktop:?} to {wide:?}"
    );
    assert_eq!(
        (
            views.desktop.0.width > views.narrow.0.width,
            views.tall.0.height > views.desktop.0.height
        ),
        (true, true),
        "extra width and height each give the draft more room"
    );
    assert!(views.full_4k.0.height >= views.tall.0.height);
    assert!(views.full_4k.0.width > views.desktop.0.width);
    assert!(views.desktop.0.width > crate::gui::theme::READER_MEASURE + px(100.));
    assert!(views.desktop.2.width > views.narrow.2.width);
    assert!(views.tall.2.height > views.desktop.2.height);
}

fn resize_notebook(shell: &mut Shell, width: f32) {
    fn check_lookup(shell: &mut Shell) {
        let before = shell.expect_unclipped("Note text");
        shell.press("ctrl-k");
        shell.expect_unclipped("Comparison session");
        let after = shell.expect_unclipped("Note text");
        assert_eq!(before.left(), after.left(), "the draft starts in place");
        let divider = shell.expect_unclipped("Resize Lookup column").center();
        expect_draft_edge(shell, divider.x);
        let to = gpui::point(divider.x - px(64.), divider.y);
        shell.drag(divider, to);
        assert_eq!(
            shell.expect_unclipped("Note text").right(),
            after.right() - px(64.)
        );
        if shell.size().width == px(1920.) {
            shell.capture("session-notebook__lookup-resized__1920x1080");
        }
        shell.press("right");
        assert_eq!(
            shell.expect_unclipped("Note text").right(),
            to.x + crate::gui::theme::L - crate::gui::theme::M
        );
        shell.press("home");
        assert_eq!(shell.expect_unclipped("Note text"), after);
        shell.press("escape");
        assert_eq!(
            shell.expect_unclipped("Note text"),
            before,
            "closing Lookup restores the full draft width"
        );
    }

    let splitter = "Resize sessions column";
    let edge = shell.expect_unclipped(splitter);
    let start = shell.expect_unclipped("Comparison session");
    let by = if width == 1920. { px(96.) } else { -px(96.) };
    let to = gpui::point(edge.center().x + by, edge.center().y);
    shell.drag(edge.center(), to);
    let moved = shell.expect_unclipped(splitter);
    assert_eq!(moved.center().x, to.x);
    let reader = shell.expect_unclipped("Comparison session");
    assert_eq!(reader.left(), start.left());
    assert_eq!(reader.size.width, start.size.width + by);
    assert!(shell.expect_unclipped("Newer session").right() <= moved.left());
    assert!(moved.right() <= shell.expect_unclipped("Note text").left());
    shell.press("ctrl-k");
    assert_eq!(shell.expect_unclipped(splitter).center().x, to.x);
    shell.press("escape");
    shell.click_at(moved.center());
    shell.press("right");
    assert_eq!(
        shell.expect_unclipped(splitter).center().x,
        to.x + crate::gui::theme::L
    );
    shell.press("home");
    assert_eq!(shell.expect_unclipped(splitter), edge);

    expect_draft_edge(shell, px(width));
    check_lookup(shell);
    if width == 2560. {
        // Keep the saved left panel width and retire the standalone draft width.
        shell.update(|_, _, cx| {
            use crate::gui::kit::edge;
            let mut widths = edge::column_widths(cx);
            widths.insert("session_comparison".into(), 720.);
            widths.insert("session_note_frame".into(), 960.);
            edge::restore_column_widths(widths, cx);
            assert_eq!(edge::column_width(edge::SESSIONS.key(), cx), Some(720.));
            assert_eq!(edge::column_width("session_comparison", cx), None);
            assert_eq!(edge::column_width("session_note_frame", cx), None);
        });
        shell.settle();
        let editor = shell.expect_unclipped("Note text");
        assert!(editor.size.width > px(960.));
        expect_draft_edge(shell, px(width));
        check_lookup(shell);
    }
}

#[test]
fn notebook_navigation() {
    fn expect_left_picker(shell: &mut Shell) {
        let picker = crate::gui::kit::probe::layout::menu_bounds().expect("session choices");
        let split = shell.expect_unclipped("Resize sessions column");
        let edge = split.center().x - crate::gui::theme::S - crate::gui::theme::SCROLL_BAR_WIDTH;
        assert!(
            picker.right() <= edge,
            "the picker {picker:?} stays clear of the reader’s scroll bar before {split:?}"
        );
    }

    for width in [960., 1440., 1920., 2560.] {
        let mut shell = Shell::sized("notebook-navigation", Seed::Campaign, width, 1080.);
        new_session_on_page(&mut shell, "Reeds");
        set_note(&mut shell, "An ivory ring.\n\nFog rose.\nMara left.\n");
        let first = shell.selected_session();
        let reeds = session_file(&mut shell);
        new_session(&mut shell, "The crossing");
        let crossing =
            long_note("## What happened\n\nThe turnstile broke.\n\nRepair the turnstile.\n");
        set_note(&mut shell, &crossing);
        let crossing_file = session_file(&mut shell);
        let second = shell.selected_session();
        shell.click_through(&["Play session", "Prep"]);
        new_session(&mut shell, "Bell tower");
        let draft = shell.selected_session();
        let custom = "Just a sentence.\n\n## Loose ends\n\nRemember the bell.\n";
        set_note(&mut shell, custom);
        shell.settle();
        assert_eq!(shell.has_target("Comparison session"), width >= 1440.);
        shell.capture(&format!("session-notebook__draft__{width}x1080"));
        if width >= 1920. {
            resize_notebook(&mut shell, width);
        }
        shell.click("Note text");
        shell.press("ctrl-shift-p");
        shell.expect_unclipped("Find a session to compare");
        expect_left_picker(&mut shell);
        shell.capture(&format!("session-notebook__compare__{width}x1080"));
        shell.type_text("ivory");
        shell.expect_words("An ivory ring.");
        shell.press("enter");
        shell.expect_unclipped("Find");
        shell.expect_words("1 of 1");
        shell.press("escape");
        shell.expect_words("An ivory ring.");
        let lines = shell
            .text_bounds(|words| words == "Fog rose.\nMara left.")
            .expect("the previous session keeps Enter inside a paragraph");
        assert!(
            lines.size.height >= crate::gui::theme::Type::ProseCompact.line_px() * 2.,
            "the previous session shows both lines"
        );
        shell.click_at(lines.center());
        shell.press("ctrl-f");
        shell.type_text("ivory");
        assert!(
            shell.shows_text("1 of 1"),
            "Find searches the compared session"
        );
        shell.expect_no_target("Replace", "the comparison is read-only");
        shell.click("Newer session");
        shell.press("alt-pageup");
        assert!(
            shell.shows_text("1 of 1"),
            "returning to Reeds restores its search"
        );
        shell.click("Find");
        shell.press("escape");
        shell.click("Newer session");
        let start = shell
            .text_bounds(|line| line.contains("Lantern line 1 of"))
            .expect("the reference starts at the top");
        shell.scroll(
            start.center(),
            gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-6.))),
            gpui::Modifiers::default(),
        );
        shell.settle();
        let place = shell
            .text_bounds(|line| line.contains("Lantern line 1 of"))
            .expect("the scrolled line stays in view");
        assert!(place.top() < start.top(), "only the reference scrolled");
        shell.end_of_note();
        let editor = note_handle(&mut shell);
        let caret = shell.inspect(|cx| editor.caret(cx));
        shell.press("ctrl-shift-\\");
        shell.expect_no_target("Comparison session", "fold the scrolled reader");
        shell.press("ctrl-shift-\\");
        assert_eq!(shell.inspect(|cx| editor.caret(cx)), caret);
        assert_eq!(
            shell.text_bounds(|line| line.contains("Lantern line 1 of")),
            Some(place),
            "reopening restores the reference scroll position"
        );
        if width == 1440. {
            let saved = std::fs::read(&reeds).unwrap();
            std::fs::write(&reeds, [0xff]).unwrap();
            shell.update_and_notify(|root| root.app.sessions.refresh());
            shell.press("alt-pageup");
            shell.expect_contains("Splat could not read Session 1: Reeds.");
            shell.expect_unclipped("Try again");
            std::fs::write(&reeds, saved).unwrap();
            shell.click("Try again");
            shell.expect_words("An ivory ring.");
            shell.click("Note text");
            shell.press("alt-pagedown");
        }
        shell.press("alt-pageup");
        shell.expect_words("An ivory ring.");
        shell.press("alt-pagedown");
        shell.expect_contains("Lantern line");
        assert_eq!(
            shell.text_bounds(|line| line.contains("Lantern line 1 of")),
            Some(place),
            "the reference keeps its place"
        );
        shell.press("ctrl-shift-p");
        shell.type_text("turnstile");
        shell.expect_words("The turnstile broke.");
        shell.press("enter");
        shell.settle();
        let hit = shell
            .text_bounds(|line| line == "The turnstile broke.")
            .expect("deep reference hit");
        assert!(
            hit.top() >= shell.expect_unclipped("Comparison session").bottom()
                && hit.bottom() <= shell.expect_unclipped("Find").top()
        );
        shell.click("Next match");
        shell.settle();
        assert_eq!(shell.selected_session(), draft);
        assert_eq!(note_words(&mut shell), custom);
        assert_eq!(shell.explicit_play(), second);
        let changed = width == 2560.;
        if changed {
            let file = std::fs::read_to_string(&crossing_file).unwrap();
            std::fs::write(
                &crossing_file,
                file.replace("Repair the", "Check and repair the"),
            )
            .unwrap();
        }
        shell.click("Open compared session");
        assert_eq!(
            shell.selected_session(),
            second,
            "Open edits the note on the left"
        );
        let opened = note_handle(&mut shell);
        let caret = shell.inspect(|cx| opened.caret(cx));
        let hit = crossing.rfind("turnstile").unwrap();
        if changed {
            assert_ne!(caret, hit, "a changed file invalidates the old position");
        } else {
            assert_eq!(caret, hit, "Open follows the second reference match");
        }
        assert_eq!(shell.explicit_play(), second);
        if width == 960. {
            shell.press("ctrl-k");
            shell.click("Keep Lookup open");
            shell.press("ctrl-\\");
            shell.expect_unclipped("Note text");
            shell.expect_unclipped("Search the sessions");
        }
        shell.press("ctrl-shift-o");
        shell.expect_unclipped("Find a session");
        expect_left_picker(&mut shell);
        shell.capture(&format!("session-notebook__picker__{width}x1080"));
        if width != 960. {
            continue;
        }
        // Both earlier titles match "reeds" in their title or body. Pick the unique phrase.
        shell.type_text("ivory ring");
        shell.expect_words("An ivory ring.");
        shell.press("enter");
        assert_eq!(shell.selected_session(), first);
        let editor = note_handle(&mut shell);
        assert_eq!(shell.inspect(|cx| editor.caret(cx)), "An ".len());
        shell.expect_unclipped("Note text");
        shell.expect_unclipped("Search the sessions");
        assert_eq!(shell.explicit_play(), second);
        shell.click("Timeline");
        shell.press("ctrl-j");
        assert!(shell.notes_open());
        assert_eq!(shell.selected_session(), second);
        shell.click("Session");
        assert_eq!(
            shell.selected_session(),
            first,
            "quick notes leave the prep draft selected"
        );
        shell.press("ctrl-shift-o");
        shell.type_text("Bell tower");
        shell.press("enter");
        shell.expect_note(custom, "the original draft reopens intact");
    }
}

fn conflict(shell: &mut Shell) -> bool {
    shell.read_app(|app| app.sessions.gv_conflict())
}

fn has_words(shell: &mut Shell, words: &str) -> bool {
    shell.has_text(|text| text.contains(words))
}

/// Both versions stay until the DM chooses, on the page and in the Notes panel.
#[test]
fn a_conflict_keeps_both_versions() {
    for (panel, (width, height)) in [(false, (1200., 800.)), (true, SMALL)] {
        let mut shell = Shell::sized("session-conflict", Seed::Campaign, width, height);
        shell.block_campaign_drafts();
        new_session_on_page(&mut shell, TITLE);
        let path = session_file(&mut shell);
        set_note(&mut shell, &long_note("# Ash\n\n## What happened\n"));
        shell.update_app(|app| app.sessions.flush());
        if panel {
            shell.click("Timeline");
            shell.press("ctrl-j");
        }
        shell.end_of_note();
        shell.type_text("Typed before the outside edit.");
        edit_on_disk_then_flush(&mut shell);
        assert!(conflict(&mut shell));
        let outside = std::fs::read(&path).unwrap();
        shell.expect_unclipped("Note text");
        shell.click("Compare changes");
        shell.expect_unclipped("Session note comparison");
        shell.capture(&format!("session-conflict__{width}x{height}"));
        shell.end_of_note();
        shell.type_text(" Still writing.");
        shell.press("ctrl-s");
        assert_eq!(std::fs::read(&path).unwrap(), outside);
        shell.click("Refresh comparison");
        let draft = note_words(&mut shell);
        assert!(draft.ends_with("outside edit. Still writing."));
        shell.click("Copy my draft");
        assert_eq!(shell.clipboard_text().as_deref(), Some(draft.as_str()));
        let owner = selected_label(&mut shell).unwrap();
        shell.click("Use disk version");
        assert!(note_words(&mut shell).contains("Written in Obsidian."));
        shell.click(&format!("Undo reload {owner}"));
        shell.expect_note(&draft, "Undo of a reload gives the draft back");
        shell.click("Overwrite with my draft");
        assert!(!conflict(&mut shell));
        assert!(std::fs::read_to_string(&path).unwrap().ends_with(&draft));
        shell.click(&format!("Undo overwrite {owner}"));
        shell.press("ctrl-s");
        assert_eq!(std::fs::read(&path).unwrap(), outside);
        shell.expect_note(&draft, "Undo of an overwrite keeps the draft");
        assert!(conflict(&mut shell));
        // The file changes again after the DM looked.
        let newer = [&outside[..], b"New departure.\n"].concat();
        std::fs::write(&path, &newer).unwrap();
        shell.click("Overwrite with my draft");
        assert_eq!(std::fs::read(&path).unwrap(), newer);
        shell.click("Compare changes");
        assert!(has_words(&mut shell, "New departure."));
    }
}

/// A template's conflict is its own; the note's stays beside it.
#[test]
fn a_template_conflict_is_its_own() {
    let mut shell = Shell::new("template-conflict", Seed::Campaign);
    new_session_on_page(&mut shell, TITLE);
    shell.click_through(&["Templates", "New template"]);
    shell.type_text("Journey");
    shell.press("ctrl-s");
    let file = shell.read_app(|app| app.sessions.editor_draft(true).unwrap().path.clone());
    shell.click("Template text");
    shell.press("ctrl-end");
    shell.type_text("The road forks.");
    let original = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("{original}\nA new crossing.")).unwrap();
    shell.update_and_notify(|root| {
        root.app.sessions.gv_save_template();
        root.app.sessions.simulate_conflict();
    });
    shell.click("Compare changes");
    shell.expect_unclipped("Template comparison");
    shell.expect_contains("Template “Journey” changed on disk.");
    shell.click("Copy my draft");
    assert!(shell.clipboard_text().unwrap().ends_with("The road forks."));
    shell.click("Use disk version");
    assert!(shell.read_app(|app| {
        app.sessions.gv_conflict() && app.sessions.gv_conflict_texts(true).is_none()
    }));
    shell.click("Notes changed");
    let note = note_words(&mut shell);
    shell.click("Copy my draft");
    assert_eq!(shell.clipboard_text(), Some(note));
}

#[test]
fn close_retries_the_note_and_the_template() {
    let mut shell = Shell::new("session-close-drafts", Seed::Campaign);
    shell.block_campaign_drafts();
    new_session_on_page(&mut shell, TITLE);
    let note = session_file(&mut shell);
    shell.click_through(&["Templates", "New template"]);
    shell.type_text("Journey");
    shell.press("ctrl-s");
    let template = shell.read_app(|app| app.sessions.editor_draft(true).unwrap().path.clone());
    shell.click("Template text");
    shell.press("ctrl-end");
    shell.type_text("A future journey.");
    set_note(&mut shell, "The party arrived.");
    let close = |shell: &mut Shell| {
        shell.update(|root, window, cx| {
            splat_content_ui::note_draft::FAILING_WRITES.with(|code| {
                code.set(Some(28));
                let closes = root.should_close(window, cx);
                code.set(None);
                closes
            })
        })
    };
    shell.update_app(|app| app.sessions.gv_fail_note_writes(Some(28)));
    assert!(!close(&mut shell));
    assert!(shell.has_text(|text| text.starts_with("Disk is full.")));
    shell.expect_unclipped("Template “Journey” is not saved.");
    shell.expect_unclipped("Notes in “Session 1: Ash on the Road” are not saved.");
    shell.capture("session-close__01-retry__1200x800");
    let read = |path: &std::path::Path| std::fs::read_to_string(path).unwrap();
    shell.click("Save and close");
    assert!(read(&template).ends_with("A future journey."));
    assert!(!read(&note).contains("The party arrived."));
    shell.click("Keep editing");
    shell.expect_unclipped("Note text");
    shell.press("ctrl-q");
    shell.update_app(|app| app.sessions.gv_fail_note_writes(None));
    assert!(shell.click_to_close("Save and close"));
    assert!(read(&note).contains("The party arrived."));
}

#[test]
fn a_form_creates_and_edits_a_session() {
    let mut shell = Shell::new("session-form-flow", Seed::Campaign);
    shell.block_campaign_drafts();
    shell.click("Session");
    shell.capture("session-notes__01-sessions-empty__1200x800");
    shell.click("New session");
    shell.type_text(TITLE);
    shell.replace_in("Number", " 12 ");
    assert!(shell.has_text(|line| line.starts_with("Will create Session 12 ")));
    shell.replace_in("Number", "1");
    shell.replace_in("Date", "2026-02-29");
    shell.press("enter");
    shell.expect_words("Enter a valid date as YYYY-MM-DD.");
    shell.replace_in("Date", "2024-03-01");
    shell.press("down");
    assert_eq!(shell.session_form().date, "2024-02-29");
    shell.capture("session-notes__02-session-form__1200x800");
    shell.press("escape");
    shell.click("New session");
    assert_eq!(shell.session_form().title, TITLE, "Escape keeps the form");
    shell.press("ctrl-s");
    let template = note_words(&mut shell);
    shell.type_text("Find Mara");
    let plan = "## Plan for tonight\n\n";
    shell.expect_note(
        &template.replace(plan, &format!("{plan}Find Mara\n\n")),
        "the first words go into the plan",
    );
    shell.undo_to_note(&template, "one step");
    let id = shell.selected_session();
    shell.replace_in("Rename session", "The Crossing");
    shell.click("Save session");
    shell.click("Rename session");
    shell.replace_in("Number", "7");
    shell.press("enter");
    assert_eq!(shell.selected_session(), id);
    let label = selected_label(&mut shell).unwrap();
    assert_eq!(label, "Session 7: The Crossing");
    let path = session_file(&mut shell);
    shell.click("Edit date");
    shell.replace_in("Date", "2026-03-03");
    shell.press("ctrl-s");
    let read = || std::fs::read_to_string(&path).unwrap();
    assert!(read().contains("2026-03-03"));
    shell.replace_in("Edit date", "wrong");
    shell.press("ctrl-s");
    shell.replace_in("Session title", "Mountain pass");
    shell.click_through(&["Cancel", &format!("Undo discard of details for {label}")]);
    let restored = shell.session_form();
    assert_eq!(
        (restored.title.as_str(), restored.date.as_str()),
        ("Mountain pass", "wrong")
    );
    shell.replace_in("Session title", "The Crossing");
    shell.press("ctrl-q");
    assert!(!shell.has_target("Save and close"), "the date is not valid");
    shell.press("escape");
    shell.replace_in("Date", "2026-03-04");
    shell.press("ctrl-q");
    let before = read();
    let outside = before.replace("The Crossing", "The Spire");
    std::fs::write(&path, &outside).unwrap();
    shell.click("Save and close");
    assert_eq!(read(), outside);
    shell.expect_unclipped("Keep editing");
    std::fs::write(&path, before).unwrap();
    assert!(shell.click_to_close("Save and close"));
    assert!(read().contains("2026-03-04"));
}

/// Each session keeps its own form, in the close prompt and in the saved drafts.
#[test]
fn resume_the_chosen_session_form() {
    let mut shell = Shell::sized("session-form-resume", Seed::Campaign, SMALL.0, SMALL.1);
    shell.block_campaign_drafts();
    new_session_on_page(&mut shell, "Mill");
    shell.click("Edit date");
    shell.replace_in("Date", "2026-05-01");
    shell.press("escape");
    new_session(&mut shell, "Ford");
    shell.type_in("New session", "Tower");
    shell.press("escape");
    shell.click("Edit date");
    shell.replace_in("Date", "2026-05-02");
    shell.press("ctrl-q");
    shell.type_in("The new session “Tower” is not made yet.", "s");
    let form = |shell: &mut Shell| (shell.session_form().title, shell.session_form().date);
    assert_eq!(form(&mut shell).0, "Towers");
    shell.press("ctrl-q");
    shell.click("Changes to “Session 2: Ford” are not saved.");
    assert_eq!(form(&mut shell), ("Ford".into(), "2026-05-02".into()));
    let path = shell.read_app(|app| app.ui_store.draft_path(app.campaigns.active_id()).unwrap());
    std::fs::remove_dir(path).unwrap();
    shell.update_and_notify(|root| root.checkpoint());
    shell.click_through(&["id:rail-saved-drafts-trigger", "Resume Session 1: Mill"]);
    assert_eq!(form(&mut shell), ("Mill".into(), "2026-05-01".into()));
    shell.click_through(&["id:rail-saved-drafts-trigger", "Resume New session"]);
    assert_eq!(form(&mut shell).0, "Towers");
}

/// Typed words reach the file: after a failed write, an outside edit and a composition.
#[test]
fn typed_words_reach_the_file() {
    let mut shell = Shell::new("session-note-typing", Seed::Campaign);
    shell.block_campaign_drafts();
    new_session_on_page(&mut shell, TITLE);
    let path = session_file(&mut shell);
    let read = || std::fs::read_to_string(&path).unwrap();
    shell.end_of_note();
    shell.type_then_press_unsettled("Wolves at the ford.", "ctrl-s");
    assert!(read().ends_with("Wolves at the ford."));
    // The first words after a step of the run start a paragraph, in one Undo step.
    let before = note_words(&mut shell);
    let step = |shell: &mut Shell| {
        shell.update_and_notify(|root| root.app.sessions.after_a_step_back_to_note(false));
    };
    for (keys, words, expected) in [
        ("", "Pine", "\n\nPine"),
        ("ctrl-b", "Ford", "\n\n**Ford**"),
        ("enter", "", "\n"),
        ("left right", "!", "!"),
    ] {
        step(&mut shell);
        shell.press(keys);
        shell.type_text(words);
        shell.expect_note(&format!("{before}{expected}"), keys);
        shell.undo_to_note(&before, "one step");
    }
    // A failed write waits for the DM's retry.
    shell.type_text(" Ogre.");
    shell.update_app(|app| app.sessions.gv_fail_note_writes(Some(28)));
    shell.press("ctrl-s");
    let saved = read();
    shell.expect_unclipped("Try to save again");
    shell.press("ctrl-\\");
    let row = shell.target_starting(&format!("Session 1: {TITLE} · "));
    assert!(row.ends_with(super::SWITCH_BLOCKED));
    shell.update_app(|app| app.sessions.gv_fail_note_writes(None));
    assert_eq!(read(), saved);
    shell.press("ctrl-s");
    assert!(read().ends_with(" Ogre."));
    // An outside edit goes through a selection: the next key erases nothing.
    let sentence = "The scout reached the red tower at noon.";
    load_note(&mut shell, &format!("## What happened\n\n{sentence}\n"));
    let body = note_words(&mut shell);
    let from = body.find("ower at noon").unwrap();
    let note = note_handle(&mut shell);
    shell.update(|_, window, cx| note.select(from..from + 12, window, cx));
    load_note(&mut shell, &body.replace("red tower", "mill"));
    shell.type_text("X");
    shell.press("ctrl-s");
    let typed = review_saved_body(&mut shell);
    assert_eq!(
        typed.replacen('X', "", 1),
        body.replace("red tower", "mill")
    );
    // A new load ends the Undo of the words before it.
    let loaded = "Old ending.\n";
    load_note(&mut shell, loaded);
    shell.press("ctrl-z ctrl-z");
    shell.expect_note(loaded, "Undo stops at the load");
}

/// Composed letters stay in the session and in the sentence where they were composed.
#[test]
fn a_composition_lands_where_it_was_composed() {
    let mut shell = Shell::new("session-composition", Seed::Campaign);
    shell.click("Session");
    let original = "## What happened\n\nA kite landed.\n";
    let at = original.find("kite").unwrap();
    let twin = original.replace("A kite landed.", "A kite rose.\nA kite landed.");
    let around = format!("North.\n{original}South.\n");
    for (title, range, incoming, commit, composed) in [
        ("Pond", at..at + 4, twin, "楓", "楓 landed"),
        (
            "Gull",
            at + 4..at + 4,
            around.clone(),
            "楓",
            "kite楓 landed",
        ),
        ("Lark", at..at + 4, around, "", "kite landed"),
    ] {
        new_session(&mut shell, title);
        load_note(&mut shell, original);
        let note = note_handle(&mut shell);
        shell.update(|_, window, cx| {
            note.focus(window, cx);
            note.select(range, window, cx);
            note.compose("か", window, cx);
        });
        load_note(&mut shell, &incoming);
        shell.update(move |_, window, cx| note.commit(commit, window, cx));
        shell.press("ctrl-s");
        assert_eq!(
            review_saved_body(&mut shell),
            incoming.replace("kite landed", composed),
            "{title}"
        );
    }
    let path = session_file(&mut shell);
    let note = note_handle(&mut shell);
    shell.update(move |_, window, cx| {
        note.focus(window, cx);
        note.compose("桜", window, cx);
    });
    shell.click("id:last-time-link");
    assert!(!note_words(&mut shell).contains('桜'));
    assert!(std::fs::read_to_string(path).unwrap().contains('桜'));
}

/// The list: search in names and words, keys, twins, and the row of the keyboard.
#[test]
fn the_list_finds_and_opens_sessions() {
    let mut shell = Shell::new("session-list", Seed::Campaign);
    new_session_on_page(&mut shell, TITLE);
    let folder = session_file(&mut shell).parent().unwrap().to_path_buf();
    let write = |id: u128, number: usize, file: &str, words: &str| {
        let id = uuid::Uuid::from_u128(id);
        let text = format!(
            "---\nsession_id: {id}\nsession_number: {number}\nsession_title: Mill\n\
             session_date: 2026-02-01\n---\n\n## What happened\n\n{words}\n"
        );
        std::fs::write(folder.join(file), text).unwrap();
    };
    for number in 2..62 {
        write(
            1_000 + number as u128,
            number,
            &format!("{number}.md"),
            "Lantern.",
        );
    }
    write(70, 70, "Session 70.md", "The ferryman waits.");
    write(71, 70, "Session 70 (copy).md", "Gulls.");
    shell.update_and_notify(|root| root.app.sessions.refresh());
    shell.press("ctrl-\\");
    let twin = |file: &str| format!("Session 70: Mill · 2026-02-01 · {file}");
    shell.expect_unclipped(&twin("Session 70.md"));
    shell.expect_unclipped(&twin("Session 70 (copy).md"));
    let field = "Search the sessions";
    shell.type_in(field, "ferryman");
    shell.expect_unclipped(&format!("{} · The ferryman waits.", twin("Session 70.md")));
    shell.expect_no_target(&twin("Session 70 (copy).md"), "it has other words");
    shell.capture("session-list__01-search__1200x800");
    shell.press("down enter");
    assert_eq!(shell.selected_session(), Some(uuid::Uuid::from_u128(70)));
    let editor = note_handle(&mut shell);
    let at = shell.inspect(|cx| editor.caret(cx));
    assert_eq!(note_words(&mut shell).find("ferryman"), Some(at));
    // The keyboard's row stays on its session while the list changes under it.
    shell.click(field);
    shell.press("down");
    write(80, 80, "Session 80.md", "The ferryman sleeps.");
    write(71, 70, "Session 70 (copy).md", "The ferryman rows back.");
    shell.update_and_notify(|root| root.app.sessions.refresh());
    shell.expect_unclipped("Session 80: Mill · 2026-02-01 · The ferryman sleeps.");
    shell.expect_unclipped(&format!(
        "{} · The ferryman rows back.",
        twin("Session 70 (copy).md")
    ));
    shell.press("enter");
    assert_eq!(shell.selected_session(), Some(uuid::Uuid::from_u128(70)));
    shell.replace_in(field, "nothing here");
    shell.expect_words("No sessions match. Try fewer words.");
    shell.press("escape");
    assert!(shell.read_app(|app| app.sessions.list_search.is_empty()));
    shell.click(&format!("id:session-row-{}", uuid::Uuid::from_u128(71)));
    shell.press("f2");
    let owner = shell.session_form().owner();
    assert_eq!(owner, Some(uuid::Uuid::from_u128(71)));
    shell.click("Cancel");
    shell.press("ctrl-\\");
    shell.expect_no_target(field, "the list folds");
}

/// Undo of a delete puts back the exact bytes. A file that a sync changed stays.
#[test]
fn session_delete_and_undo() {
    let mut shell = Shell::new("session-delete", Seed::Campaign);
    new_session_on_page(&mut shell, "Ford");
    shell.click("Plan");
    shell.click_through(&["Rest", "Add long rest to Timeline"]);
    new_session(&mut shell, "Mill");
    new_session(&mut shell, "Gate");
    shell.update_app(|app| app.sessions.flush());
    let [ford, mill, gate] =
        ["Ford", "Mill", "Gate"].map(|title| shell.session_named(title).unwrap());
    let open = |shell: &mut Shell, id: uuid::Uuid| {
        shell.update_and_notify(|root| root.app.sessions.gv_choose(id));
    };
    let read = |path: &std::path::Path| std::fs::read(path).unwrap();
    let refresh = |shell: &mut Shell| shell.update_and_notify(|root| root.app.sessions.refresh());
    let (more, undo_ford, undo_mill) = (
        "More actions for this session",
        "Undo delete Session 1: Ford",
        "Undo delete Session 2: Mill",
    );
    open(&mut shell, gate.id);
    open(&mut shell, ford.id);
    let ford_bytes = read(&ford.path);
    shell.type_in("Add a scene", "Meet the ferryman");
    shell.press("escape");
    shell.click_through(&[more, "Delete session"]);
    assert!(has_words(&mut shell, "Its 1 Timeline event stays."));
    let trash = shell.home().join(".data/Trash/files");
    let gone = trash.join(ford.path.file_name().unwrap());
    assert!(!ford.path.exists() && read(&gone) == ford_bytes);
    assert_eq!(shell.selected_session(), Some(mill.id), "the next row");
    shell.press("alt-left");
    assert_eq!(shell.selected_session(), Some(gate.id));
    shell.capture("session-delete__02-deleted__1200x800");
    // A sync changed the file after the read.
    let mill_bytes = read(&mill.path);
    let synced = b"---\nsession_id: 7\n---\n\nAnother note's words.\n";
    shell.update_and_notify(|root| {
        std::fs::write(&mill.path, synced).unwrap();
        root.app.sessions.ask_to_delete(&root.app.timeline, mill.id);
    });
    assert_eq!(read(&mill.path), synced);
    assert!(has_words(&mut shell, "changed on disk"));
    std::fs::write(&mill.path, &mill_bytes).unwrap();
    refresh(&mut shell);
    // Another session's delete keeps this Undo. A file at the old path holds it back.
    open(&mut shell, mill.id);
    shell.click_through(&[more, "Delete session", "1 older result"]);
    std::fs::write(&ford.path, "Other words.\n").unwrap();
    shell.click(undo_ford);
    assert_eq!(read(&ford.path), b"Other words.\n");
    assert!(has_words(
        &mut shell,
        "already exists. No file was replaced."
    ));
    std::fs::remove_file(&ford.path).unwrap();
    shell.click(undo_ford);
    assert!(read(&ford.path) == ford_bytes && !gone.exists() && !mill.path.exists());
    assert_eq!(shell.selected_session(), Some(ford.id));
    shell.click("Add a scene");
    shell.press("ctrl-a ctrl-c escape");
    assert_eq!(shell.clipboard_text().as_deref(), Some("Meet the ferryman"));
    shell.click(undo_mill);
    assert_eq!(read(&mill.path), mill_bytes);
    // Two files with one id: the question names both, and a stop half-way keeps its Undo.
    let copy = mill.path.with_file_name("Session 2 - Mill (copy).md");
    std::fs::write(&copy, &mill_bytes).unwrap();
    refresh(&mut shell);
    open(&mut shell, mill.id);
    let note = shell.session_named("Mill").unwrap();
    let (first, second) = (note.path, note.also[0].clone());
    shell.click_through(&[more, "Delete session…"]);
    for path in [&first, &second] {
        assert!(has_words(
            &mut shell,
            path.file_name().unwrap().to_str().unwrap()
        ));
    }
    shell.capture("session-delete__01-ask__1200x800");
    std::fs::write(&second, "The copy's words, changed.\n").unwrap();
    shell.click("Delete all files");
    assert!(!first.exists() && second.exists());
    shell.click(undo_mill);
    assert_eq!(read(&first), mill_bytes);
    std::fs::write(&second, &mill_bytes).unwrap();
    refresh(&mut shell);
    open(&mut shell, mill.id);
    shell.click_through(&[more, "Delete session…", "Delete all files"]);
    assert!(!first.exists() && !second.exists());
    std::fs::write(&second, "In the way.\n").unwrap();
    shell.click(undo_mill);
    assert!(first.exists() && read(&second) == b"In the way.\n");
    std::fs::remove_file(&second).unwrap();
    shell.click(undo_mill);
    assert_eq!(read(&second), mill_bytes, "the second press takes the rest");
    std::fs::remove_file(&copy).unwrap();
    refresh(&mut shell);
    // A disk with no Trash.
    open(&mut shell, gate.id);
    splat_campaign::file_batch::trash::set_test_trash(Default::default());
    shell.click_through(&[more, "Delete session"]);
    assert!(has_words(&mut shell, "This disk has no Trash"));
    shell.expect_unclipped("Delete for good");
    shell.click("Keep the session");
    assert!(gate.path.exists());
    splat_campaign::file_batch::trash::set_test_trash(
        splat_campaign::file_batch::trash::TestTrash {
            data: Some(shell.home().join(".data")),
            top: None,
        },
    );
    // The last delete keeps its Undo on the empty page. A search does not open a hidden note.
    shell.choose_menu("Left panel view", "All sessions");
    shell.type_in("Search the sessions", "Gate");
    open(&mut shell, gate.id);
    shell.click_through(&[more, "Delete session"]);
    assert_eq!(shell.selected_session(), None);
    shell.click("Clear session search");
    for id in [mill.id, ford.id] {
        open(&mut shell, id);
        shell.click_through(&[more, "Delete session"]);
    }
    assert!(has_words(&mut shell, "No session notes yet"));
    shell.capture("session-delete__03-empty-undo__1200x800");
    shell.click(undo_ford);
    assert_eq!(read(&ford.path), ford_bytes);
}

/// Templates: a built-in one customized, a new one, delete with Undo, and one Undo history each.
#[test]
fn templates_keep_their_words() {
    let mut shell = Shell::new("session-templates", Seed::Campaign);
    shell.click_through(&["Session", "Templates"]);
    shell.capture("session-notes__29-templates-built-in__1200x800");
    shell.click("Customize");
    shell.expect_words("Session {{number}}: {{title}}");
    for name in ["Travel", "Downtime"] {
        shell.click("New template");
        shell.type_text(name);
        shell.press("enter");
    }
    let words = |shell: &mut Shell| {
        shell.read_app(|app| app.sessions.editor_draft(true).unwrap().body.to_string())
    };
    let path = shell.read_app(|app| app.sessions.editor_draft(true).unwrap().path.clone());
    let read = |path: &std::path::Path| std::fs::read_to_string(path).unwrap();
    let empty = words(&mut shell);
    shell.click("Template text");
    shell.press("ctrl-end");
    shell.type_text("D");
    shell.press("backspace");
    shell.click("id:template-row-Travel");
    assert_eq!(words(&mut shell), empty);
    shell.click("Template text");
    shell.press("ctrl-z");
    assert_eq!(words(&mut shell), empty, "each template has its own Undo");
    shell.click_through(&["id:template-row-Downtime", "Template text"]);
    shell.press("ctrl-end");
    shell.type_then_press_unsettled("Market day.", "ctrl-s");
    assert!(read(&path).ends_with("Market day."));
    // Delete takes only the words that Splat read; Undo gives exactly them back.
    let synced = "# Downtime\r\n\nSynced words.\n";
    shell.update_and_notify(|root| {
        std::fs::write(&path, synced).unwrap();
        root.app.sessions.gv_delete_template("Downtime");
    });
    assert_eq!(read(&path), synced);
    assert!(has_words(&mut shell, "Downtime.md changed on disk."));
    shell.update_and_notify(|root| root.app.check_files());
    shell.click("id:template-delete");
    assert!(!path.exists());
    std::fs::write(&path, "Another computer’s template.").unwrap();
    shell.click("Undo delete Downtime");
    assert_eq!(read(&path), "Another computer’s template.");
    std::fs::remove_file(&path).unwrap();
    shell.click("Undo delete Downtime");
    assert_eq!(read(&path), synced);
    // A name made by hand keeps its path, and the row menu deletes its own row.
    let hand = path.with_file_name("Town  notes.md");
    let market = "# Town  notes\r\n\nMarket stalls.\n";
    std::fs::write(&hand, market).unwrap();
    shell.update_and_notify(|root| root.app.sessions.refresh());
    shell.click("id:template-row-Downtime");
    shell.right_click("id:template-row-Town  notes");
    shell.click(Query::menu("Delete"));
    assert!(!hand.exists() && read(&path) == synced);
    shell.click_through(&["id:template-row-Downtime", "Template text"]);
    shell.press("ctrl-end");
    shell.type_text(" Edited.");
    shell.click("Undo delete Town  notes");
    assert_eq!(read(&hand), market);
    shell.click("id:template-row-Town  notes");
    shell.press("delete");
    assert!(!hand.exists());
    // The new session form names a template that it cannot read, and reads it again.
    let standard = path.with_file_name("Standard session.md");
    std::fs::write(&standard, [0xff]).unwrap();
    shell.click_through(&["Sessions", "New session"]);
    shell.type_text("The gate");
    shell.press("ctrl-s");
    shell.expect_contains("Standard session.md");
    shell.capture("session-template-choices__01-read-error__1200x800");
    std::fs::write(&standard, "## In the market\n").unwrap();
    shell.click("Try again");
    shell.expect_contains("In the market");
    shell.type_in("Create session", "Light the lamps.");
    shell.expect_note_end("## In the market\n\nLight the lamps.", "the first prompt");
}

fn select_in_panel(shell: &mut Shell, words: &str) {
    shell.update(|root, window, cx| {
        let note = panel_note_handle(root);
        let at = note.read(cx).words.find(words).expect("the words");
        note.select(at..at + words.len(), window, cx);
        note.focus(window, cx);
    });
}

/// Ctrl+J shows the part from What happened. Its keys never reach the plan above it.
#[test]
fn the_notes_panel_shows_one_part_of_the_note() {
    let mut shell = Shell::new("session-notes-panel", Seed::Campaign);
    new_session_on_page(&mut shell, TITLE);
    let plan = "Old plan.\n\n";
    let sample = format!("{plan}## What happened\n\n- [ ] Fetch rope.\n\nThe bell rang.\n");
    load_note(&mut shell, &sample);
    shell.end_of_note();
    shell.type_text("Page.");
    shell.click("Timeline");
    shell.press("ctrl-j ctrl-z");
    shell.expect_note(&sample, "one typing history over all views");
    assert!(panel_words(&mut shell).starts_with("## What happened"));
    assert!(!shell.shows_text("Old plan."));
    shell.capture("session-notes__38-notes-panel__1200x800");
    shell.press("ctrl-home backspace shift-left");
    shell.expect_note(&sample, "no key goes above the part");
    shell.press("ctrl-a");
    shell.type_text("Reed.");
    shell.expect_note(&format!("{plan}Reed."), "the plan stays");
    shell.press("ctrl-z");
    // A write above the part keeps the selected words.
    select_in_panel(&mut shell, "bell");
    set_note(&mut shell, &format!("Ash and fir.\n\n{sample}"));
    shell.click("Lookup");
    shell.press("escape");
    shell.type_text("gong");
    let gong = format!("Ash and fir.\n\n{}", sample.replace("bell", "gong"));
    shell.expect_note(&gong, "the word replaces its selection");
    // The typed heading: both letters land together, and then the whole note shows.
    shell.update(|root, window, cx| {
        let note = panel_note_handle(root);
        let at = note.read(cx).words.find("What happened").unwrap();
        note.set_caret(at, window, cx);
    });
    shell.type_text("XY");
    let typed = gong.replace("What happened", "XYWhat happened");
    shell.expect_note(&typed, "both letters");
    assert_eq!(panel_words(&mut shell), typed);
    set_note(&mut shell, &gong);
    // A load ends the panel's Undo. The app's own words are a step of it.
    shell.press("ctrl-end");
    shell.type_text("Owl.");
    shell.press("ctrl-s ctrl-j");
    change_note_outside(&mut shell, |_, file| format!("{file}Outside words.\n"));
    let loaded = note_words(&mut shell);
    assert!(shell.update_app(|app| app.sessions.simulate_add_to_note("A summary.")));
    shell.press("ctrl-j");
    shell.press("ctrl-z ctrl-z ctrl-z");
    shell.expect_note(&loaded, "Undo stops at the load");
    // A rename in the note's links changes only the links.
    let crew = "- [[Oar crew]]\n\n## What happened\n\nA bell.\n\n## Open threads\n\n[[Oar crew]]\n";
    load_note(&mut shell, crew);
    shell.update_and_notify(|root| root.app.sessions.rename_links("Oar crew", "Reed crew"));
    let renamed = crew.replace("Oar", "Reed");
    shell.expect_note(&renamed, "the links follow");
    shell.press("ctrl-j ctrl-j");
    shell.type_text("A heron.");
    shell.expect_note(
        &renamed.replace("A bell.", "A bell.\n\nA heron."),
        "under What happened",
    );
    shell.press("escape escape");
    assert!(!shell.notes_open());
}

/// Beside every page, words with no control of their own go into the note.
#[test]
fn words_beside_a_page_go_into_the_note() {
    let mut shell = Shell::new("session-stray-words", Seed::Campaign);
    new_session_on_page(&mut shell, TITLE);
    shell.click_through(&["Play session", "Timeline"]);
    shell.press("ctrl-j");
    for page in [
        Page::Timeline,
        Page::Encounters,
        Page::World,
        Page::Party,
        Page::Library,
        Page::Campaign,
        Page::Settings,
        Page::Screen,
        Page::Run,
    ] {
        if page == Page::Run {
            crate::gui::pages::run::test_open::open_saved(&mut shell, crate::fixtures::RUN);
        } else {
            shell.click(page.name());
        }
        if !shell.notes_open() {
            shell.press("ctrl-j");
        }
        let blank = match page {
            Page::Run => run_blank(&mut shell),
            Page::Library => page_blank(&mut shell, Corner::BottomRight),
            Page::Screen => {
                let party = shell.expect_bounds("tile Party", "the party tile");
                let next = shell.expect_bounds("tile Fights and groups", "the tile below");
                gpui::point(party.center().x, (party.bottom() + next.top()) / 2.0)
            }
            _ => page_blank(&mut shell, Corner::BottomLeft),
        };
        shell.click_at(blank);
        let platform = shell.read(|root| root.pages.sessions.note.platform_text.clone());
        let platform = platform.unwrap_or_else(|| panic!("{page:?} gives a text input"));
        let composed = format!("仮名{}", page.name());
        shell.update(|_, window, cx| {
            use gpui::InputHandler as _;
            let mut platform = platform.input_handler(cx);
            platform.replace_and_mark_text_in_range(None, "kana", None, window, cx);
            platform.replace_text_in_range(None, &composed, window, cx);
        });
        shell.click_at(blank);
        let typed = format!("Typed beside {}", page.name());
        shell.type_text(&typed);
        shell.click_at(blank);
        let pasted = format!("Pasted beside {}", page.name());
        shell.update(|_, _, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(pasted.clone()));
        });
        shell.press("ctrl-v ctrl-s");
        let saved = review_saved_body(&mut shell);
        for words in [&composed, &typed, &pasted] {
            assert!(
                saved.contains(words.as_str()),
                "{page:?}: {words} in {saved:?}"
            );
        }
        assert!(!saved.contains("kana"));
    }
    // A Library entry and a heading in Lookup, dropped on the note, become their links.
    let folder = shell.campaign().path;
    std::fs::write(folder.join("Keep.md"), "# Keep\n\n## Floodgate\n\nRust.\n").unwrap();
    shell.reload_index(None);
    let words = format!("## What happened\n\n{TWO_LINES}\n");
    load_note(&mut shell, &words);
    shell.click(Page::Library.name());
    let (row, file) = shell.read(|root| {
        let library = &root.app.library;
        (0..library.found().map_or(0, |found| found.len()))
            .filter_map(|row| library.entry_row(row, None))
            .find_map(|row| Some((row.at, row.file?)))
            .expect("a Library row with an entry")
    });
    let from = shell.expect_bounds(&format!("id:library-row-{row}"), "the row");
    dropped_link(&mut shell, from.center(), &file);
    shell.press("ctrl-j");
    shell.click(Page::Sessions.name());
    shell.press("ctrl-k");
    shell.type_text("Floodgate");
    let found = |app: &crate::Splat| {
        (0..app.lookup.result_count()).find_map(|at| {
            let file = app.lookup.result_row(at)?.file?;
            (file.heading.as_deref() == Some("Floodgate")).then_some((at, file))
        })
    };
    shell.wait_until("the heading's result", |root| found(&root.app).is_some());
    let (at, file) = shell.read_app(found).unwrap();
    let from = shell.expect_bounds(&format!("id:lookup-result-{at}"), "the result");
    dropped_link(&mut shell, from.center(), &file);
}

/// The two full editors share the draft and its Undo. Each keeps its own place.
#[test]
fn two_editors_share_one_draft() {
    let mut shell = Shell::sized("session-two-editors", Seed::Campaign, 1920., 1080.);
    new_session_on_page(&mut shell, TITLE);
    let words = long_note("The ferryman returned.\n\n## What happened\n");
    set_note(&mut shell, &words);
    shell.choose_menu("Left panel view", "Editor");
    shell.click("Note text");
    shell.press("ctrl-home");
    shell.click("Left note text");
    shell.press("ctrl-home");
    shell.type_then_press_unsettled("At dusk. ", "ctrl-s");
    let edited = format!("At dusk. {words}");
    assert_eq!(review_saved_body(&mut shell), edited);
    shell.click("Note text");
    shell.undo_to_note(&words, "Undo crosses the editors");
    shell.press("ctrl-shift-z ctrl-home");
    shell.click("Left note text");
    shell.press("ctrl-end ctrl-e");
    let left =
        shell.read(|root| super::note::handle(root, super::NoteView::Left).expect("the left one"));
    let page = note_handle(&mut shell);
    shell.inspect(|cx| {
        assert_eq!((left.caret(cx), page.caret(cx)), (edited.len(), 0));
        assert!(left.is_source(cx) && !page.is_source(cx));
        assert!(left.scroll(cx).offset().y < px(0.) && page.scroll(cx).offset().y == px(0.));
    });
    shell.capture("session-two-editors__1920x1080");
    shell.click_through(&["Hide left panel", "Show left panel"]);
    assert_eq!(shell.inspect(|cx| left.caret(cx)), edited.len());
}

fn tab_to(shell: &mut Shell, target: &str) {
    let at = shell.expect_unclipped(target).center();
    assert!(
        (0..80).any(|_| {
            shell.press("tab");
            crate::gui::kit::probe::focused().is_some_and(|(focus, _)| focus.contains(&at))
        }),
        "Tab reaches {target}"
    );
}

/// Record asks first, on the keyboard too, and names the input and the folder.
#[test]
fn record_asks_first_and_stop_is_always_in_reach() {
    let mut shell = Shell::new("record-consent", Seed::Campaign);
    new_session_on_page(&mut shell, "Watch");
    shell.update_app(|app| app.processing.simulate_input("table.mic"));
    tab_to(&mut shell, "Record this session");
    shell.press("enter");
    shell.expect_contains("Table microphone");
    shell.expect_contains("until you choose Process");
    shell.press("escape");
    shell.expect_no_target("Start recording", "Escape closes the question");
    assert!(!shell.read_app(|app| app.sessions.recording()));
    shell.press("enter");
    shell.capture("recording__01-consent__1200x800");
    shell.press("enter");
    shell.update_app(|app| app.sessions.simulate_recorder_health(Health::Hearing));
    assert_eq!(
        shell.read_app(|app| app.blocked_switch()),
        Some("Stop the recording to change campaigns.")
    );
    // Stop keeps the field in use: Lookup with the close prompt open, a composition, a question.
    shell.press("ctrl-k");
    shell.type_text("Ash");
    shell.press("ctrl-q");
    assert!(
        shell.has_target("Stay here"),
        "recording holds the close prompt"
    );
    shell.press("ctrl-shift-r");
    shell.settle();
    shell.type_text("es");
    assert_eq!(shell.lookup_query(), "Ashes");
    shell.press("ctrl-k");
    shell.click_through(&["Record", "Start recording"]);
    set_note(&mut shell, "Forest ");
    let note = note_handle(&mut shell);
    shell.update(|_, window, cx| {
        note.focus(window, cx);
        note.set_caret("Forest ".len(), window, cx);
        note.compose("fi", window, cx);
    });
    shell.press("ctrl-shift-r ctrl-shift-r");
    assert!(!shell.read_app(|app| app.sessions.recording()));
    shell.update(|_, window, cx| note.commit("fi", window, cx));
    shell.type_text("re");
    shell.expect_note("Forest fire", "Stop keeps the composition and the focus");
    shell.choose_menu("Left panel view", "Recordings");
    let first = shell.read_app(|app| app.sessions.recordings[0].path.clone());
    let menu = format!("id:recording-menu-button-{}", first.display());
    shell.click_through(&["Record", "Start recording", &menu, "Delete…"]);
    shell.press("ctrl-shift-r ctrl-shift-r");
    assert!(
        shell.has_target("Keep the recording") && !shell.read_app(|app| app.sessions.recording()),
        "Stop leaves the question open, and a second Stop starts nothing"
    );
}

/// Recording another session than the one in play: the DM chooses which session gets the audio,
/// and a running fight stays until the DM pauses it.
#[test]
fn recording_from_another_session_keeps_the_fight_until_pause() {
    let mut shell = Shell::new("record-other-session", Seed::Campaign);
    new_session_on_page(&mut shell, "Ferry");
    let ferry = shell.selected_session().unwrap();
    new_session(&mut shell, "Tower");
    let tower = shell.selected_session().unwrap();
    shell.click("Edit date");
    shell.replace_in("Date", "2026-01-08");
    shell.click("Save session");
    crate::gui::pages::run::test_open::open_saved(&mut shell, crate::fixtures::RUN);
    assert_eq!(shell.played_session(), Some(ferry));
    shell.update_app(|app| app.processing.simulate_input("table.mic"));
    shell.click_through(&["Session", "Record"]);
    let draft = note_words(&mut shell);
    shell.expect_no_target("Switch and record", "a fight is still running");
    shell.expect_contains("Ferry");
    shell.capture("record-other-session__1200x800");
    shell.click("Not now");
    assert!(!shell.read_app(|app| app.sessions.recording()));
    shell.click_through(&["Record", "Record active session"]);
    let label = |shell: &mut Shell| {
        shell.read_app(|app| app.sessions.recording_label().unwrap().to_owned())
    };
    assert_eq!(label(&mut shell), "Session 1: Ferry");
    tab_to(&mut shell, "Stop recording of Session 1: Ferry");
    shell.press("enter");
    assert!(!shell.read_app(|app| app.sessions.recording()));
    shell.click_through(&["Record", "Change input"]);
    shell.press("enter");
    shell.click("Desk microphone");
    shell.press("ctrl-s");
    shell.click("id:nav-Session");
    shell.expect_contains("Desk microphone");
    shell.click("Record active session");
    shell.update(|root, _, cx| root.show_page(crate::Page::Run, cx));
    shell.type_in("Ember Cultist", "1");
    shell.press("ctrl-shift-r");
    shell.type_text("2");
    assert!(
        shell.read_run(|run| run.amount() == "12")
            && !shell.read_app(|app| app.sessions.recording()),
        "Stop leaves the fight and its field in place"
    );
    shell.press("escape");
    shell.click_through(&["Session", "Record", "Pause fight"]);
    shell.close_if_asked();
    assert!(!shell.read_app(|app| app.encounters.has_run() || app.sessions.recording()));
    assert_eq!(shell.played_session(), Some(ferry));
    shell.click("Switch and record");
    assert_eq!(label(&mut shell), "Session 2: Tower");
    shell.click("Stop recording");
    assert_eq!(shell.played_session(), Some(tower));
    assert_eq!(note_words(&mut shell), draft);
}

/// The note, its folder or the WAV can change under a live recording. Stop stays in reach, no
/// byte is lost, and the note's own choice waits.
#[test]
fn a_live_recording_survives_outside_changes() {
    let mut shell = Shell::new("recording-conflict", Seed::Campaign);
    let outside = external_sessions(&mut shell);
    new_session_on_page(&mut shell, "Night watch");
    let session = shell.selected_session().unwrap();
    shell.update_app(|app| app.processing.simulate_input("table.mic"));
    shell.click("Record");
    let storage = outside.path().join(crate::sessions::RECORDINGS);
    shell.expect_contains(&storage.to_string_lossy());
    shell.click("Start recording");
    set_note(&mut shell, "Keep this draft.");
    shell.choose_menu("Left panel view", "Recordings");
    edit_on_disk_then_flush(&mut shell);
    assert!(shell.read_app(|app| app.sessions.gv_conflict()));
    let path = session_file(&mut shell);
    let disk = std::fs::read(&path).unwrap();
    shell.update_and_notify(|root| root.app.sessions.simulate_recorder_health(Health::Stalled));
    shell.expect_contains("stopped saving audio");
    shell.capture("recording__02-conflict-stalled__1200x800");
    tab_to(&mut shell, "Stop recording");
    shell.press("enter");
    assert!(shell.read_app(|app| !app.sessions.recording() && app.sessions.gv_conflict()));
    let recordings = crate::sessions::list_recordings(outside.path(), session);
    assert!(matches!(recordings.as_slice(), [only] if only.path.starts_with(storage)));
    let (_, context) = shell
        .update_app(|app| app.sessions.processing_context(&app.timeline))
        .expect("the open draft supplies the context");
    assert!(context.contains("Keep this draft.") && !context.contains("Written in Obsidian."));
    // A restart after a stall uses the saved input, not the one that waits in Settings.
    shell.click_through(&["Record", "Start recording"]);
    shell.update_and_notify(|root| {
        root.app.processing.set_input(Some("table.mic".into()));
        root.app.processing.save_settings();
        root.app.processing.set_input(Some("desk.mic".into()));
        root.app.sessions.simulate_recorder_health(Health::Stalled);
    });
    shell.click_starting("Record again:");
    assert!(shell.read_app(|app| app.sessions.simulated_recording_input() == Some("table.mic")));
    shell.press("ctrl-shift-r");
    shell.expect_note("Keep this draft.", "a restart keeps the draft");
    assert_eq!(std::fs::read(&path).unwrap(), disk, "and the outside edit");

    let live = |name: &str| {
        let mut shell = Shell::new(name, Seed::Campaign);
        new_session_on_page(&mut shell, "Night watch");
        shell.update_app(|app| app.processing.simulate_input("table.mic"));
        shell.click_through(&["Record", "Start recording"]);
        shell.choose_menu("Left panel view", "Recordings");
        let file = session_file(&mut shell);
        (shell, file)
    };
    let (mut shell, file) = live("recording-missing-note");
    set_note(&mut shell, "Keep this draft.");
    std::fs::remove_file(&file).unwrap();
    shell.update_and_notify(|root| {
        root.app.sessions.flush();
        root.app.sessions.scan_folder_now();
    });
    shell.click("Stop recording");
    assert!(!shell.read_app(|app| app.sessions.recording()));

    let (mut shell, file) = live("recording-folder-moved");
    let folder = file.parent().unwrap();
    std::fs::rename(folder, folder.with_file_name("Moved sessions")).unwrap();
    shell.update_and_notify(|root| root.app.sessions.refresh());
    shell.expect_unclipped("Edit session folder");
    shell.update_and_notify(|root| root.app.sessions.simulate_recorder_health(Health::Stalled));
    shell.expect_no_target("Record again", "the session folder is missing");
    tab_to(&mut shell, "Stop recording");
    shell.press("enter");
    shell.expect_contains("check the Recordings folder");
    assert!(!folder.exists(), "Stop makes no folder at the old place");

    let (mut shell, file) = live("recording-renamed");
    let session = shell.selected_session().unwrap();
    let original = crate::sessions::list_recordings(file.parent().unwrap(), session)
        .remove(0)
        .path;
    let renamed = original.with_file_name("table.wav");
    let bytes = std::fs::read(&original).unwrap();
    std::fs::rename(&original, &renamed).unwrap();
    shell.update_and_notify(|root| root.app.sessions.check_files());
    shell.expect_bounds(
        "Stop recording first.",
        "the renamed WAV cannot be processed yet",
    );
    shell.click(&format!("id:recording-menu-button-{}", renamed.display()));
    shell.click("Delete…");
    shell.expect_no_target(
        "Delete recording",
        "the recorder may still write to this file",
    );
    shell.press("escape");
    shell.click("World");
    shell.press("ctrl-shift-r");
    shell.expect_contains("could not verify the recording");
    assert_eq!(std::fs::read(renamed).unwrap(), bytes);
}

/// The recorder stops by itself, or is not there at all.
#[test]
fn a_recorder_that_stops_says_why() {
    let mut shell = Shell::new("recorder-stops", Seed::Campaign);
    new_session_on_page(&mut shell, "Camp");
    shell.click_through(&["Record", "Start recording"]);
    shell.choose_menu("Left panel view", "Recordings");
    shell.update_and_notify(|root| {
        root.app
            .sessions
            .simulate_recorder_health(Health::Stopped("device busy".to_owned()))
    });
    let retry = shell.target_starting("Record again:");
    shell.click(&retry);
    assert!(
        !shell.read_app(|app| app.sessions.recording()),
        "it asks first"
    );
    shell.click_through(&["Start recording", "Stop recording"]);
    shell.expect_no_target(&retry, "the later recording settled it");
    assert!(shell.has_text(|text| text.starts_with("Reason: ") && text.contains("device busy")));
    shell.update_and_notify(|root| root.app.processing.simulate_no_recorder());
    shell.click("Recording settings");
    shell.expect_contains("No recorder found.");
}

/// A finished recording: Process names what it sends, the texts open at a marker or a match, and
/// a marker goes on the Timeline once.
#[test]
fn process_read_and_add_markers() {
    let mut shell = Shell::new("recording-process", Seed::Campaign);
    new_session_on_page(&mut shell, "The Bridge");
    shell.click_through(&["Record", "Start recording", "Stop recording"]);
    shell.choose_menu("Left panel view", "Recordings");
    let recording = shell.read_app(|app| app.sessions.recordings[0].path.clone());
    shell.expect_unclipped("Save an OpenAI key in Settings");
    shell.update_and_notify(|root| root.app.processing.simulate_keys());
    set_note(
        &mut shell,
        "## What happened\n\nAn unsaved line.\n\n## Secrets and clues\n\nDo not share this.",
    );
    shell.click("Preview notes and events");
    assert!(
        shell.has_text(
            |words| words.contains("An unsaved line.") && !words.contains("Do not share this.")
        ),
        "the preview shows the draft without its secrets"
    );
    shell.press("escape");
    // Which part goes out: all, the parts that are left, or only text.
    let raw = crate::processing::transcript_path(&recording);
    for (parts, words) in [(3, "parts 2 to 3"), (1, "The audio is not sent again.")] {
        std::fs::write(
            &raw,
            format!("---\ntranscript_parts_done: 1\ntranscript_parts: {parts}\n---\n\nA rider."),
        )
        .unwrap();
        shell.update_and_notify(|root| root.app.sessions.refresh_recordings());
        shell.expect_contains(words);
    }
    std::fs::remove_file(&raw).unwrap();
    shell.update_and_notify(|root| root.app.sessions.refresh_recordings());
    shell.expect_contains("earlier transcript text");
    shell.click_starting("Process:");
    shell.capture("recording__03-processed__1200x800");

    // A Timeline file that cannot be read keeps its bytes.
    let wolves = "Add to Timeline: Wolves at the bridge (0)";
    let timeline = shell.read_app(|app| app.timeline.path().unwrap().to_owned());
    shell.click_through(&[wolves, "Undo add Wolves at the bridge"]);
    shell.update_app(|app| app.timeline.save());
    let saved = std::fs::read(&timeline).unwrap();
    std::fs::write(&timeline, "invalid: [").unwrap();
    shell.update_and_notify(|root| root.app.timeline.reload());
    shell.click(wolves);
    assert_eq!(std::fs::read(&timeline).unwrap(), b"invalid: [");
    std::fs::write(&timeline, saved).unwrap();
    shell.update_and_notify(|root| root.app.timeline.reload());
    shell.click(wolves);
    shell.expect_no_target(wolves, "one marker is one event");
    shell.click("Undo add Wolves at the bridge");
    shell.expect_unclipped(wolves);

    // Two markers with one name differ by their facts, and each opens at its own line.
    let marked = crate::processing::marked_path(&recording);
    let ford = r#"<!-- splat:event kind="short_rest" at="00:12:00" title="Camp" place="Ford" duration="1 hour" -->"#;
    let mill = ford.replace("Ford", "Mill");
    let long = "Along the river.\n\n".repeat(65);
    let words = |one: &str, two: &str| {
        format!(
            "## 00:00:00\n\nBefore.\n\n## 00:10:00\n\n{one}\nFirst watch.\n\n{long}{two}\nSecond watch.\n\n{long}The ferry arrived.\n\n{long}"
        )
    };
    std::fs::write(&marked, words(&mill, ford)).unwrap();
    shell.update_and_notify(|root| root.app.sessions.refresh_recordings());
    shell.click(&format!("id:marker-at-{}-1", recording.display()));
    let drawn = |shell: &mut Shell, words: &str| {
        shell.settle();
        shell.visible_words().any(|line| line.contains(words))
    };
    assert!(drawn(&mut shell, "Second watch.") && !drawn(&mut shell, "First watch."));
    shell.capture("recording__04-marker__1200x800");
    shell.click("Open audio");
    assert_eq!(
        shell.read(|root| root.opened_files.last().cloned()),
        crate::design::outcome::file_url(&recording)
    );
    shell.focus_window_again();
    shell.type_in("Find in recording", "ferry");
    shell.click("Go to match");
    assert!(drawn(&mut shell, "The ferry arrived."));
    shell.click("Back to recordings");
    // The file changes after the row was drawn: the old row adds nothing.
    let count = |shell: &mut Shell| shell.read_app(|app| app.timeline.events().len());
    let before = count(&mut shell);
    std::fs::write(&marked, words(ford, &mill)).unwrap();
    shell.click("Add to Timeline: Camp (1)");
    assert_eq!(count(&mut shell), before);
    shell.expect_contains("The recording changed.");
    std::fs::write(&marked, words(&mill, ford)).unwrap();
    shell.update_and_notify(|root| root.app.sessions.refresh_recordings());
    shell.click("Add to Timeline: Camp (1)");
    let saved = crate::timeline::parse(&std::fs::read_to_string(&timeline).unwrap()).unwrap();
    let camp = saved.iter().find(|event| event.place == "Ford").unwrap();
    let key = serde_json::json!([
        shell.selected_session().unwrap(),
        recording.file_stem().unwrap().to_str().unwrap(),
        "00:12:00",
        "short_rest",
        "Camp",
        "Ford",
        "1 hour"
    ]);
    assert_eq!(camp.marker, key.to_string(), "the saved key of the marker");
    shell.expect_unclipped("Add to Timeline: Camp (0)");

    // A summary that cannot be read adds no words to the notes.
    let summary = crate::processing::summary_path(&recording);
    let good = std::fs::read(&summary).unwrap();
    std::fs::write(&summary, [0xff_u8]).unwrap();
    shell.click("Summary");
    shell.expect_no_target("Add to notes", "there is no text to add");
    std::fs::write(&summary, good).unwrap();
    shell.click("Try again");
    shell.expect_unclipped("Add to notes");
}

/// Process again and Delete take only the files that the DM saw.
#[test]
fn a_synced_summary_survives_process_again_and_delete() {
    use splat_campaign::file_batch::trash::{TestTrash, set_test_trash};
    let mut shell = Shell::new("recording-delete", Seed::Campaign);
    new_session_on_page(&mut shell, "The Bridge");
    shell.update_app(|app| app.processing.simulate_keys());
    shell.click_through(&["Record", "Start recording", "Stop recording"]);
    shell.choose_menu("Left panel view", "Recordings");
    shell.click_starting("Process:");
    let recording = shell.read_app(|app| app.sessions.recordings[0].path.clone());
    let summary = crate::processing::summary_path(&recording);
    shell.expect_contains("“Session 1: The Bridge” is processed.");
    let menu = format!("id:recording-menu-button-{}", recording.display());
    shell.click_through(&[&menu, "Process again…"]);
    std::fs::write(&summary, "The synced summary.").unwrap();
    shell.click("Replace the results");
    assert!(!has_words(&mut shell, "is processed"));
    assert_eq!(
        std::fs::read_to_string(&summary).unwrap(),
        "The synced summary."
    );

    let data = recording
        .ancestors()
        .find(|folder| folder.join(".data").is_dir())
        .unwrap()
        .join(".data");
    set_test_trash(TestTrash {
        data: None,
        top: None,
    });
    shell.click_through(&[&menu, "Delete…"]);
    shell.expect_contains("for good. You cannot undo this.");
    shell.click("Keep the recording");
    set_test_trash(TestTrash {
        data: Some(data.clone()),
        top: None,
    });
    shell.click_through(&[&menu, "Delete…"]);
    shell.expect_contains("to the Trash.");
    shell.capture("recording__05-delete__1200x800");
    std::fs::write(&summary, "The summary synced again.").unwrap();
    shell.click("Delete recording");
    let name = summary.file_name().unwrap().to_string_lossy();
    shell.expect_contains(&format!("Kept {name}: changed after you chose Delete."));
    assert_eq!(
        std::fs::read_to_string(&summary).unwrap(),
        "The summary synced again."
    );
    assert!(!recording.exists());
    assert!(
        data.join("Trash/files")
            .join(recording.file_name().unwrap())
            .exists()
    );
}

/// A failed or cancelled job says so on each page, leads to its own clip, and goes on from there.
#[test]
fn a_failed_job_goes_on_from_its_own_clip() {
    let mut shell = Shell::new("recording-failed", Seed::Campaign);
    new_session_on_page(&mut shell, "Failed processing");
    let first = shell.selected_session().unwrap();
    shell.update_app(|app| app.processing.simulate_keys());
    let record = ["Record", "Start recording", "Stop recording"];
    shell.click_through(&record);
    shell.click_through(&record);
    let busy = "The service is busy. Wait, then choose Continue processing.";
    fail_recording_review(&mut shell, busy);
    shell.expect_contains("(2)");
    let clip = shell.read_app(|app| app.sessions.recordings[0].path.clone());
    new_session(&mut shell, "Another evening");
    shell.click("World");
    shell.expect_contains("Processing “Session 1: Failed processing” failed.");
    shell.capture("recording__06-failed-elsewhere__1200x800");
    shell.click("Open in Session");
    assert_eq!(shell.selected_session(), Some(first));
    // The DM wrote a summary while the job waited. It stays.
    let summary = crate::processing::summary_path(&clip);
    let own = "---\nsummary_model: \"test\"\n---\n\nThe DM’s own recap.\r\n";
    std::fs::write(&summary, own).unwrap();
    shell.update_and_notify(|root| root.app.sessions.refresh_recordings());
    shell.click_starting("Continue processing:");
    assert_eq!(std::fs::read_to_string(&summary).unwrap(), own);

    fail_recording_review(&mut shell, crate::processing::CANCELLED);
    shell.expect_contains("cancelled");
    // A job outlives its note: closing Splat still asks to stop it.
    shell.update(|root, _, cx| {
        review_job(root, 9);
        let sessions = &mut root.app.sessions;
        std::fs::remove_file(&sessions.gv_selected_note().unwrap().path).unwrap();
        sessions.refresh();
        cx.notify();
    });
    shell.press("ctrl-q");
    shell.expect_unclipped("Stop and close");
}

/// Write every waiting draft to the recovery files, as the timers do.
fn checkpoint(shell: &mut Shell) {
    shell.update_app(|app| app.sessions.flush());
    shell.advance_clock(std::time::Duration::from_secs(3));
    shell.settle();
    shell.update_app(|app| app.recovery.finish_writes(true));
}

/// The commands in the note make World entries and images. Each has its own Undo.
#[test]
fn the_note_makes_and_links_world_entries() {
    let mut shell = Shell::new("session-slash", Seed::Campaign);
    let dir = shell.campaign().path;
    for (folder, words) in [("Folk", "The smith."), ("Places", "A village.")] {
        std::fs::create_dir_all(dir.join(folder)).unwrap();
        std::fs::write(
            dir.join(folder).join("Bran.md"),
            format!("# Bran\n\n{words}\n"),
        )
        .unwrap();
    }
    shell.reload_index(None);
    new_session_on_page(&mut shell, TITLE);
    set_note(&mut shell, "Met");
    shell.end_of_note();
    shell.type_text(" [[cinder wolf");
    shell.press("enter");
    assert_eq!(note_words(&mut shell), "Met [[Cinder Wolf]]");
    // Two notes with one name: the link names the one that the DM chose.
    shell.type_text(" [[bran");
    shell.click_starting("Bran · World note · Places/Bran.md");
    shell.press("ctrl-s");
    assert_eq!(
        review_saved_body(&mut shell),
        "Met [[Cinder Wolf]] [[Places/Bran|Bran]]"
    );
    shell.capture("session-slash__01-links__1200x800");
    for (command, kind, folder, name) in [
        ("npc", "npc", "NPCs", "Flint Myer"),
        ("loc", "location", "Locations", "Glass Fort"),
        ("story", "storyline", "Storylines", "Break the ice"),
    ] {
        let before = note_words(&mut shell);
        shell.type_text(&format!(" /{command}"));
        let typed = note_words(&mut shell);
        shell.press("enter");
        shell.type_text(name);
        shell.press("enter");
        let path = dir.join(folder).join(format!("{name}.md"));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(&format!("splat_type: {kind}\n")), "{text}");
        assert_eq!(note_words(&mut shell), format!("{before} [[{name}]]"));
        shell.click(&format!("Undo add “{name}”"));
        assert!(!path.exists());
        shell.expect_note(&typed, "Undo gives the command back");
        shell.end_of_note();
    }
    // Selected words stay as the label of the new note.
    set_note(&mut shell, "Ask the smith");
    shell.end_of_note();
    shell.press("shift-left shift-left shift-left shift-left shift-left ctrl-k");
    shell.replace_in("Find a note", "Oren Vale");
    shell.press("enter");
    assert!(dir.join("Notes/Oren Vale.md").is_file());
    shell.expect_note("Ask the [[Oren Vale|smith]]", "the selection is the label");
    // An outside edit takes the command away: nothing that waited goes over the new words.
    load_note(&mut shell, "Beacon ");
    shell.focus_note_at(7);
    shell.type_text("/");
    shell.press("ctrl-s");
    load_note(&mut shell, "Beacon Q");
    shell.press("enter ctrl-s");
    assert!(review_saved_body(&mut shell).contains("Beacon Q"));
}

/// Pasted images go beside the note. Undo takes one embed and its own file.
#[test]
fn a_pasted_image_has_its_own_undo() {
    let mut shell = Shell::new("session-image", Seed::Campaign);
    new_session_on_page(&mut shell, TITLE);
    load_note(&mut shell, "Map:\n");
    shell.focus_note_at(5);
    let folder = session_file(&mut shell).parent().unwrap().to_owned();
    let campaign = shell.campaign().path;
    let inside = folder
        .strip_prefix(&campaign)
        .unwrap()
        .display()
        .to_string();
    let stamp = crate::hermetic::image_stamp();
    let (first, second) = (
        format!("Pasted image {stamp}.webp"),
        format!("Pasted image {stamp} 1.webp"),
    );
    let bytes = [
        b"RIFF\x04\0\0\0WEBPfirst".as_slice(),
        b"RIFF\x04\0\0\0WEBPsecond",
    ];
    for bytes in bytes {
        let image = gpui::Image::from_bytes(gpui::ImageFormat::Webp, bytes.to_vec());
        shell.update(move |_, _, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_image(&image));
        });
        shell.press("ctrl-v");
    }
    let both = format!("Map:\n![[{inside}/{first}]]![[{inside}/{second}]]");
    assert_eq!(note_words(&mut shell), both);
    assert_eq!(std::fs::read(folder.join(&first)).unwrap(), bytes[0]);
    shell.capture("session-image__1200x800");
    shell.click("Earlier additions (1)");
    shell.click(&format!("Undo add “{first}”"));
    let left = format!("Map:\n![[{inside}/{second}]]");
    assert_eq!(note_words(&mut shell), left);
    assert!(!folder.join(&first).exists() && folder.join(&second).exists());
    let edited = [bytes[1], b"more"].concat();
    std::fs::write(folder.join(&second), &edited).unwrap();
    shell.click(&format!("Undo add “{second}”"));
    shell.expect_note(&left, "a changed image keeps its embed");
    assert_eq!(std::fs::read(folder.join(&second)).unwrap(), edited);
    shell.expect_contains(&format!("{second} changed on disk."));
}

/// The NPC card belongs to its session. It comes back after a crash, and only Save writes.
#[test]
fn an_npc_card_survives_a_crash_and_a_discard() {
    let mut shell = Shell::new("session-npc", Seed::Campaign);
    let npcs = shell.campaign().path.join("NPCs");
    new_session_on_page(&mut shell, "Moss gate");
    set_note(&mut shell, "At dusk.");
    shell.end_of_note();
    shell.type_text(" /gen");
    shell.press("enter tab");
    shell.press("ctrl-a backspace enter");
    shell.expect_words("Type a name first.");
    shell.type_text("Mey Thistle");
    shell.replace_in("NPC look", "A red coat");
    shell.click("Reroll all");
    shell.click(crate::gui::kit::npc_card::UNDO_REROLL);
    shell.capture("session-npc__1200x800");
    let path = session_file(&mut shell);
    checkpoint(&mut shell);
    let outside = format!(
        "{}\n\nA new trail.",
        std::fs::read_to_string(&path).unwrap()
    );
    std::fs::write(&path, &outside).unwrap();
    let mut shell = shell.restart("session-npc", crate::gui::harness::Exit::Crash);
    shell.click("id:rail-saved-drafts-trigger");
    shell.click_starting("NPC · Mey Thistle · Session 1:");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), outside);
    shell.end_of_note();
    let before = note_words(&mut shell);
    shell.click("Resume NPC");
    let file = npcs.join("Mey Thistle.md");
    assert!(!file.exists(), "opening a draft writes nothing");
    shell.click("NPC name");
    shell.press("ctrl-s");
    assert!(
        std::fs::read_to_string(&file)
            .unwrap()
            .contains("A red coat")
    );
    assert_eq!(note_words(&mut shell), format!("{before} [[Mey Thistle]]"));
    shell.expect_no_target("Resume NPC", "Save ends the draft");
    // A copy with the same id: Undo keeps both files and the link.
    let copy = npcs.join("Mey copy.md");
    std::fs::copy(&file, &copy).unwrap();
    shell.reload_index(None);
    shell.click("Undo add “Mey Thistle”");
    assert!(file.exists() && note_words(&mut shell).ends_with("[[Mey Thistle]]"));
    std::fs::remove_file(copy).unwrap();
    shell.reload_index(None);
    shell.click("Undo add “Mey Thistle”");
    shell.expect_note(&before, "Undo takes the link and its space");
    assert!(!file.exists());

    shell.end_of_note();
    shell.type_text(" /gen");
    shell.press("enter");
    shell.replace_in("NPC name", "Nessa Grey");
    shell.click("Discard");
    let undo = "Undo discard of Nessa Grey";
    shell.expect_unclipped(undo);
    let first = shell.selected_session();
    new_session(&mut shell, "Evening tide");
    shell.expect_no_target(undo, "the other session has no discarded NPC");
    shell.expect_no_target("Resume NPC", "and no card");
    shell.update_and_notify(move |root| root.app.sessions.select(first));
    shell.click(undo);
    shell.expect_contains("Will save NPCs/Nessa Grey.md");
}

/// A name typed for a new entry waits through Escape and a crash, for its own task.
#[test]
fn interrupted_entry_names() {
    let mut shell = Shell::new("entry-names", Seed::Campaign);
    let dir = shell.campaign().path;
    new_session_on_page(&mut shell, "The bridge");
    let tasks = "- [ ] Cross the bridge. ^west\n- [ ] Follow the tide. ^east\n\n";
    set_note(&mut shell, tasks);
    shell.end_of_note();
    shell.type_text("/loc");
    shell.press("enter");
    shell.type_text("The Three Crows");
    shell.press("escape");
    shell.choose_menu("Left panel view", "Outline");
    let story = |shell: &mut Shell, at: usize| {
        shell.set_note_caret(at);
        shell.settle();
        shell.click("Make storyline…");
    };
    for (at, name) in [(9, "Salt road"), (tasks.find("tide").unwrap(), "High tide")] {
        story(&mut shell, at);
        shell.type_text(name);
        shell.press("escape");
    }
    checkpoint(&mut shell);
    // The two tasks change places while Splat is closed.
    let moved = "- [ ] Follow the tide. ^east\n- [ ] Cross the new bridge. ^west\n\n/loc";
    load_note(&mut shell, moved);
    let mut shell = shell.restart("entry-names", crate::gui::harness::Exit::Crash);
    shell.click_through(&["World", "Drafts saved locally"]);
    shell.capture("entry-names__1200x800");
    shell.click_starting("Storyline title · Salt road · ^west · ");
    let file = dir.join("Storylines/Salt road.md");
    assert!(shell.page() == Page::Sessions && !file.exists());
    shell.expect_note(moved, "opening a name writes nothing");
    shell.press("enter");
    let linked = moved.replace("bridge. ^west", "bridge. [[Salt road]] ^west");
    shell.expect_note(&linked, "Enter links the name's own task");
    assert!(file.exists());
    // The other task was done meanwhile: its name can only be copied.
    set_note(&mut shell, &linked.replacen("- [ ]", "- [x]", 1));
    checkpoint(&mut shell);
    shell.click("Drafts saved locally");
    shell.click_starting("Storyline title · High tide · ^east · ");
    shell.expect_no_target("Storyline title", "a finished task makes no storyline");
    shell.click("Copy name");
    assert_eq!(shell.clipboard_text().as_deref(), Some("High tide"));
    shell.press("escape");
    // A name that a file already has is refused, and the file stays.
    shell.click("Drafts saved locally");
    shell.click_starting("Location name · The Three Crows · ");
    let location = dir.join("Locations/The Three Crows.md");
    std::fs::create_dir_all(location.parent().unwrap()).unwrap();
    std::fs::write(&location, "Outside").unwrap();
    shell.press("enter");
    shell.expect_contains("already exists");
    shell.replace_in("Location name", "Four crows");
    shell.press("enter");
    assert!(dir.join("Locations/Four crows.md").exists());
    assert_eq!(std::fs::read_to_string(location).unwrap(), "Outside");
}

/// The editor draws Obsidian's embeds, callouts and comments, and follows links.
#[test]
fn the_note_draws_embeds_and_follows_links() {
    let mut shell = Shell::new("session-embeds", Seed::Campaign);
    let folder = shell.campaign().path;
    std::fs::write(
        folder.join("Ferry Landing.md"),
        "# Ferry Landing\n\nAn iron gate on the north road.\n\n## Guards\n\nTwo guards stand watch.\n",
    )
    .unwrap();
    shell.reload_index(None);
    new_session_on_page(&mut shell, TITLE);
    let words = "## What happened\n\n> [!tip]- What the ferryman knows\n> He takes bribes.\n\nThe party paid the toll. %% The ferryman lies. %%\n\n![[Ferry Landing]]\n\n![[Nowhere]]\n\n## At camp\n\nSee [the guards](../Ferry%20Landing.md#Guards) or [the dock](./Ferry%20Landing.md).";
    set_note(&mut shell, words);
    let drawn = |shell: &mut Shell, words: &str| shell.has_text(|text| text.contains(words));
    assert!(drawn(&mut shell, "An iron gate") && !drawn(&mut shell, "ferryman lies"));
    assert!(!drawn(&mut shell, "He takes bribes."), "a folded callout");
    shell.click("Callout: Tip \u{b7} What the ferryman knows");
    assert!(drawn(&mut shell, "He takes bribes."));
    shell.capture("session-embeds__1200x800");
    // A folded section hides its embed. Find opens it.
    shell.click("Section: What happened");
    assert!(!drawn(&mut shell, "An iron gate") && drawn(&mut shell, "At camp"));
    shell.press("ctrl-f");
    shell.insert_text("iron gate");
    assert!(drawn(&mut shell, "An iron gate"), "Find opens the fold");
    shell.press("escape");
    if !drawn(&mut shell, "An iron gate") {
        shell.click("Section: What happened");
    }
    shell.expect_note(words, "folds write nothing");
    shell.click("Edit link to Nowhere");
    shell.insert_text("Ferry Landing");
    shell.expect_in_note(
        "![[Ferry Landing]]\n\n![[Ferry Landing]]",
        "the link changed",
    );
    shell.press("ctrl-e");
    // A path is a path: a missing one does not fall back to a note of that name.
    let words = note_words(&mut shell);
    shell.focus_note_at(words.find("guards").unwrap() + 2);
    shell.press("ctrl-enter");
    assert_eq!(shell.lookup_entry_name().as_deref(), Some("Ferry Landing"));
    shell.click("Close Lookup");
    shell.focus_note_at(words.find("dock").unwrap() + 2);
    shell.press("ctrl-enter");
    assert!(!shell.lookup_open(), "there is no file at that path");
}

/// The page's own rules for the editor: line endings, Source, and what ends the text history.
#[test]
fn a_reload_ends_the_text_history() {
    let mut shell = Shell::new("session-note-editor", Seed::Campaign);
    new_session_on_page(&mut shell, TITLE);
    shell.press("ctrl-s");
    let words = note_words(&mut shell);
    let path = session_file(&mut shell);
    let crlf = std::fs::read_to_string(&path)
        .unwrap()
        .replace('\n', "\r\n");
    std::fs::write(&path, &crlf).unwrap();
    shell.update_and_notify(|root| root.app.sessions.check_files());
    shell.expect_note(&words, "line endings are not words");
    shell.press("ctrl-s");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        crlf,
        "no edit, no write"
    );
    let note = shell.focus_note_at(4);
    shell.press("ctrl-e ctrl-e");
    assert_eq!(shell.inspect(|cx| note.caret(cx)), 4);
    let outside_above = |shell: &mut Shell, line: &str| {
        change_note_outside(shell, |_, file| {
            file.replacen(
                "## What happened",
                &format!("{line}\n\n## What happened"),
                1,
            )
        });
        shell.expect_in_note(line, "the note follows the file");
    };
    // In the panel the outside edit is above the part that it shows.
    shell.click("Timeline");
    shell.press("ctrl-j");
    shell.type_text("Bird tracks");
    shell.press("ctrl-s ctrl-j");
    outside_above(&mut shell, "Before the panel.");
    shell.press("ctrl-j ctrl-z ctrl-z ctrl-z");
    shell.expect_in_note("Bird tracks", "panel Undo stops at the outside reload");
    shell.press("ctrl-j");
    shell.click("Session");
    shell.focus_note();
    shell.type_text("Owl");
    outside_above(&mut shell, "Before the page.");
    shell.focus_note();
    shell.press("ctrl-z ctrl-z ctrl-z");
    shell.expect_in_note("Owl", "page Undo stops at the outside reload");
    // Undo in one session leaves the other session's words.
    shell.type_text("A1");
    new_session(&mut shell, "Second");
    shell.focus_note();
    shell.type_text("B2");
    let second = note_words(&mut shell);
    let id = shell.selected_session();
    let first = shell.session_named(TITLE).unwrap().id;
    shell.update_and_notify(move |root| root.app.sessions.select(Some(first)));
    shell.focus_note();
    shell.press("ctrl-z");
    shell.update_and_notify(move |root| root.app.sessions.select(id));
    shell.expect_note(&second, "the other session keeps its words");
    // An event's new title in the notes is an act with its own Undo, not a step of the text.
    let event = shell.update_app(|app| {
        app.timeline
            .add(crate::timeline::Kind::LongRest, app.sessions.gv_selected())
    });
    set_note(
        &mut shell,
        &format!("## What happened\n\n[[Timeline#^{event}|Long rest]]\n"),
    );
    shell.update_and_notify(|root| {
        let app = &mut root.app;
        let book = &mut app.timeline;
        let at = book.events().iter().position(|e| e.id == event).unwrap();
        book.events_mut()[at].title = "Gate watch".into();
        book.touch();
        app.sessions.update_event_links(book, &event);
    });
    shell.expect_in_note("|Gate watch]]", "the link has the new title");
    let updated = note_words(&mut shell);
    shell.focus_note();
    shell.press("ctrl-z");
    shell.expect_note(&updated, "Ctrl+Z leaves the update to its own Undo");
}

/// After a step of the run, the next words are a new thought on a line of their own.
#[test]
fn a_thought_after_a_run_step_starts_its_own_line() {
    let mut shell = Shell::new("run-step-thought", Seed::Campaign);
    new_session_on_page(&mut shell, "Mica");
    load_note(&mut shell, "## What happened\n\nFerry.");
    crate::gui::pages::run::test_open::open_saved(&mut shell, crate::fixtures::RUN);
    let before = note_words(&mut shell);
    shell.press("ctrl-j ctrl-j");
    shell.expect_note(&before, "opening and closing writes nothing");
    shell.press("ctrl-j");
    let panel = shell.read(panel_note_handle);
    shell.update(|_, window, cx| panel.compose("か", window, cx));
    shell.expect_note(&before, "a composition is not in the note yet");
    shell.update(|_, window, cx| panel.commit("楓", window, cx));
    assert_eq!(note_words(&mut shell), format!("{before}\n\n楓"));
    shell.undo_to_note(&before, "one Undo takes the line and its break");
    shell.type_text("Finch");
    let finch = note_words(&mut shell);
    shell.type_in("Next turn", "X");
    assert_eq!(note_words(&mut shell), format!("{finch}\n\nX"));
    // Another load of the note ends the waiting break.
    shell.click("Next turn");
    load_note(&mut shell, "## What happened");
    shell.type_text("G");
    shell.expect_note("## What happenedG", "the letter goes to the caret");
}

/// The session list: search by words, the keyboard, and a jump to the words that were found.
#[test]
fn session_jumps_open_table_cells() {
    use crate::sessions::page::FormField;
    let mut shell = Shell::new("session-table-search", Seed::Campaign);
    new_session_on_page(&mut shell, TITLE);
    let words = "## Watch\n\n| Who | Where |\n| --- | --- |\n| Gale | North bridge |\n";
    load_note(&mut shell, words);
    new_session(&mut shell, "Another watch");
    shell.press("ctrl-\\");
    shell.type_in("Search the sessions", "bridge");
    shell.press("down enter");
    expect_table_caret(&mut shell, 1, 1, "bridge");
    let path = session_file(&mut shell);
    crate::sessions::create_template(path.parent().unwrap(), "Watch", words).unwrap();
    shell.update_and_notify(|root| root.app.sessions.refresh());
    shell.click("New session");
    shell.update_app(|app| app.sessions.gv_form_set(FormField::Template, "Watch"));
    shell.click("Create session");
    expect_table_caret(&mut shell, 0, 0, "Who");
    assert_eq!(note_words(&mut shell).trim_end(), words.trim_end());
}

/// Carry over brings the recap and the open threads, keeps the DM's own recap, and undoes to
/// the exact file.
#[test]
fn session_carry_over_offered() {
    let mut shell = Shell::new("session-carry-over", Seed::Campaign);
    new_session_on_page(&mut shell, "The Burning Shrine");
    set_note(
        &mut shell,
        "## What happened\n\nHobb says the toll collectors have not been paid.\n\n## Open threads\n\n- [ ] Who burned the ropes?\n",
    );
    new_session(&mut shell, "The Crossing");
    shell.expect_words("recap and 1 open thread");
    shell.capture("session-carry-over__01-offered__1200x800");
    let own = "![[My missing session#What happened]]";
    shell.replace_in_note(
        "## Recap of last time\n",
        &format!("## Recap of last time\n\n{own}\n"),
    );
    shell.expect_words("1 open thread");
    shell.press("ctrl-s");
    let path = session_file(&mut shell);
    let before = std::fs::read(&path).unwrap();
    shell.click("Carry over");
    shell.expect_in_note("Who burned the ropes?", "the thread comes over");
    shell.expect_in_note(own, "the DM's own recap stays");
    shell.click("Undo carry over from Session 1");
    assert_eq!(std::fs::read(&path).unwrap(), before);
    // Back and Forward go between the notes, but not away from words that are not saved.
    let crossing = shell.selected_session();
    shell.press("alt-left");
    let shrine = shell.selected_session();
    assert_ne!(shrine, crossing);
    let words = note_words(&mut shell);
    set_note(&mut shell, &format!("{words}\nWords in a conflict.\n"));
    edit_on_disk_then_flush(&mut shell);
    shell.press("alt-right");
    assert_eq!(shell.selected_session(), shrine);
    shell.expect_note_end("Words in a conflict.\n", "the words stay");
}

/// After a restart, play goes on only when the DM says so, in the session's own file, at the
/// section that was live. Splat never guesses a section.
#[test]
fn resume_play_waits_for_the_dm() {
    use std::fs;
    let name = "resume-play";
    let mut shell = Shell::new(name, Seed::Campaign);
    saved_grid_without_scene(&mut shell);
    new_session_on_page(&mut shell, "Harbor");
    let harbor = shell.selected_session().unwrap();
    let path = session_file(&mut shell);
    set_note(
        &mut shell,
        "## Wharf\n\nThe anchor.\n\n## Ferry\n\nThe boat.\n",
    );
    shell.click_through(&["Play session", "id:play-current", "Ferry"]);
    add_current_scene(&mut shell);
    shell.expect_contains("The boat.");
    shell.click("Prep");
    new_session(&mut shell, "The landing");
    let landing = shell.selected_session();
    let saved = fs::read_to_string(&path).unwrap();
    let mut shell = shell.restart(name, crate::gui::harness::Exit::Crash);
    shell.click("DM screen");
    assert_eq!(shell.read_app(|app| app.sessions.current()), landing);
    assert!(!shell.has_text(|text| text.contains("The boat.")));
    shell.capture("resume-play__01-offer__1200x800");
    shell.click("Resume session");
    shell.expect_contains("The boat.");
    assert_eq!(shell.read_app(|app| app.sessions.current()), Some(harbor));
    assert_eq!(fs::read_to_string(&path).unwrap(), saved);
    // The file moves, and the section has another name.
    let moved = path.with_file_name("Moved.md");
    fs::rename(&path, &moved).unwrap();
    fs::write(&moved, saved.replace("## Ferry", "## Ship")).unwrap();
    let mut shell = shell.reopen(name);
    shell.click("Resume session");
    assert_eq!(session_file(&mut shell), moved);
    assert!(!shell.has_text(|line| line.contains("The anchor.") || line.contains("The boat.")));
    shell.click_through(&["Choose section", "Ship"]);
    let mut shell = shell.reopen(name);
    // Two sections have the name now: the DM chooses again.
    let twice = saved.replace("## Ferry", "## Ship\n\nAnother boat.\n\n## Ship");
    fs::write(&moved, &twice).unwrap();
    shell.click("Resume session");
    shell.click_through(&["Choose section", "Ship · 2 of 2"]);
    shell.expect_contains("The boat.");
    // The note is gone, then there are two of it. Neither starts play.
    fs::rename(&moved, moved.with_extension("away")).unwrap();
    let mut shell = shell.reopen(name);
    shell.expect_words("Splat cannot find this note.");
    shell.click("Resume session");
    assert_eq!(shell.explicit_play(), None);
    fs::write(&path, &saved).unwrap();
    fs::write(&moved, &saved).unwrap();
    shell.update_and_notify(|root| root.app.sessions.refresh());
    shell.expect_contains("Two files claim this session");
    shell.click("Resume session");
    assert_eq!(shell.explicit_play(), None);
    shell.click("Dismiss");
    let mut shell = shell.reopen(name);
    shell.expect_no_target("Resume session", "Dismiss forgets the offer");
}

/// The offer to resume belongs to its campaign. A fight and a live recording keep their session.
#[test]
fn resume_play_respects_the_fight_and_the_recording() {
    let name = "resume-owner";
    let mut shell = Shell::new(name, Seed::Campaign);
    let first = shell.campaign().id;
    let second = shell.read_app(|app| {
        let mut all = app.campaigns.all().iter();
        all.find(|campaign| campaign.id != first).unwrap().id
    });
    new_session_on_page(&mut shell, "Ferry");
    let ferry = shell.selected_session().unwrap();
    shell.click_through(&["Play session", "Prep"]);
    new_session(&mut shell, "Station");
    let station = shell.selected_session().unwrap();
    let switch = [
        "More actions for this session",
        "Switch play to this session",
        "Prep",
    ];
    shell.click_through(&switch);
    assert_eq!(shell.played_session(), Some(station));
    shell.update_and_notify(|root| root.app.sessions.select(Some(ferry)));
    shell.click_through(&switch);
    shell.update_and_notify(|root| root.app.campaigns.choose(Some(second)));
    shell.click("DM screen");
    shell.expect_no_target("Resume session", "the other campaign has no offer");
    shell.update_and_notify(|root| root.app.campaigns.choose(Some(first)));
    shell.click("DM screen");
    assert!(shell.has_text(|line| line.contains("Last played") && line.contains("Ferry")));
    shell.update_and_notify(|root| root.app.sessions.select(Some(station)));
    shell.update_app(|app| app.processing.simulate_input("table.mic"));
    shell.click_through(&["Session", "Record", "Start recording"]);
    assert_eq!(
        shell.update_app(|app| app.sessions.play_blocked(Some(ferry))),
        Some("Stop recording first.")
    );
    shell.click("Stop recording");
    shell.update_and_notify(|root| root.app.sessions.select(Some(ferry)));
    shell.click_through(&switch[..2]);
    shell.click("Resume fight");
    let run = shell.read_run(|run| run.id());
    let mut shell = shell.reopen(name);
    assert_eq!(
        shell.read_app(|app| app.sessions.run_destination()),
        Some(ferry),
        "the fight keeps its session"
    );
    assert_eq!(shell.explicit_play(), None);
    shell.click_through(&["End fight…", "id:run-end-confirm"]);
    let event = shell.read_app(|app| {
        let mut events = app.timeline.events().iter();
        events.find(|event| event.run == Some(run)).unwrap().clone()
    });
    assert!(event.is_in(Some(ferry)) && !event.is_in(Some(station)));

    // A fight that started before any note exists takes the first note.
    let name = "resume-first-note";
    let mut shell = Shell::new(name, Seed::Campaign);
    shell.click_through(&["DM screen", "Resume fight"]);
    let mut shell = shell.reopen(name);
    new_session_on_page(&mut shell, "First watch");
    let first = shell.selected_session();
    assert_eq!(shell.read_app(|app| app.sessions.current()), first);
}

/// The page at the six sizes: a larger window shows more of the draft and more of the panel.
#[test]
fn the_page_uses_the_window() {
    let views = crate::gui::harness::layouts("session-page", Seed::Campaign, |shell| {
        new_session_on_page(shell, "The Road to the Burning Shrine beyond the Salt Sea");
        set_note(shell, &long_note("## What happened\n\nWait until dark."));
        shell.update_and_notify(|root| root.app.processing.simulate_keys());
        new_session(shell, TITLE);
        set_note(shell, &long_note("## What happened\n\nWait until dark."));
        shell.click_through(&["Record", "Start recording"]);
        shell.capture_layout("session-recording-live");
        shell.click("Stop recording");
        shell.choose_menu("Left panel view", "Recordings");
        for name in [
            "Record this session",
            "Note text",
            "Carry over",
            "id:last-time-link",
        ] {
            shell.expect_unclipped(name);
        }
        let process = shell.target_starting("Process:");
        shell.expect_unclipped(&process);
        shell.capture_layout("session-recordings");
        shell.click(&process);
        shell.click("Final transcript");
        shell.expect_unclipped("Recording text");
        shell.capture_layout("session-transcript");
        let rows = shell
            .visible_words()
            .filter(|text| text.starts_with("Lantern line"))
            .count();
        (rows, shell.expect_unclipped("Recording text").size.height)
    });
    assert!(views.minimum.0 > 0 && views.minimum < views.narrow);
    assert!(views.compact.0 < views.desktop.0 && views.desktop.0 < views.full_4k.0);
    assert!(views.compact.1 < views.desktop.1 && views.desktop.1 < views.full_4k.1);
}
