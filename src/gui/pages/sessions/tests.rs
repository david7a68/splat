//! Screenshots and interaction tests of the Session page.
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use crate::Page;
use crate::encounter_run::Run;
use crate::fixtures::Seed;
use crate::gui::harness::{Query, Shell};
use crate::gui::pages::timeline::tests::events as timeline_events;
use crate::gui::theme::TypeFace;
use crate::recording::Health;
use crate::sessions::page::Sessions;
use gpui::px;
use splat_campaign::file_batch::outside;
use splat_content_ui::note_template::Date;

const TITLE: &str = "Ash on the Road";
const SCENE_FIELD: &str = "Plan a scene: words, a person or a place";
const SMALL: (f32, f32) = (960.0, 640.0);

#[path = "plan_tests.rs"]
mod plan_tests;
use plan_tests::{add_current_scene, saved_grid_without_scene};

impl Shell {
    fn session_named(&mut self, title: &str) -> Option<crate::sessions::Note> {
        self.read_app(|app| {
            let mut notes = app.sessions.gv_notes().iter();
            notes.find(|note| note.title == title).cloned()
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

    pub(crate) fn explicit_play(&mut self) -> Option<uuid::Uuid> {
        self.update_app(|app| app.sessions.gv_explicit_play())
    }

    #[track_caller]
    pub(crate) fn play_shown(&mut self, id: uuid::Uuid) {
        let mut played = Ok(());
        self.update_and_notify(|root| {
            played = root.app.sessions.play_shown(id, &root.app.timeline);
        });
        assert_eq!(played, Ok(()));
    }

    pub(crate) fn event_count(&mut self) -> usize {
        self.read_app(|app| app.timeline.events().len())
    }

    pub(crate) fn refresh_sessions(&mut self) {
        self.update_and_notify(|root| root.app.sessions.refresh());
    }

    fn open_session(&mut self, id: Option<uuid::Uuid>) {
        self.update_and_notify(move |root| root.app.sessions.select(id));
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

    pub(crate) fn focus_note_at(&mut self, at: usize) -> crate::gui::kit::NoteHandle {
        self.focus_note();
        self.set_note_caret(at)
    }

    #[track_caller]
    pub(crate) fn expect_note(&mut self, expected: &str, reason: &str) {
        assert_eq!(note_words(self), expected, "{reason}");
    }

    #[track_caller]
    fn undo_to_note(&mut self, expected: &str, reason: &str) {
        self.press("ctrl-z");
        self.expect_note(expected, reason);
    }

    #[track_caller]
    pub(crate) fn expect_in_note(&mut self, part: &str, reason: &str) {
        let note = note_words(self);
        assert!(note.contains(part), "{reason}: {part:?} in {note:?}");
    }

    /// The name that the Current section tile paints as its title.
    #[track_caller]
    pub(crate) fn section_title(&mut self) -> String {
        let tile = self.expect_bounds("tile Current section", "the tile");
        let title = self.expect_unclipped("tab Current section");
        assert!(tile.contains(&title.center()), "in its own tile");
        let words = self.texts().into_iter();
        let words = words.filter(|(_, at)| title.contains(&at.center()));
        words.map(|(words, _)| words).collect()
    }
}

fn expect_fights(shell: &mut Shell) {
    let read = shell.update_app(|app| !app.encounters.plan_kept().fights.is_empty());
    assert!(read, "the campaign's fights are read");
}

pub(crate) fn new_session(shell: &mut Shell, title: &str) {
    create_session(shell, title, Shell::type_text);
}

/// A title that sets up the same fixture at several window sizes.
pub(crate) fn fixture_session(shell: &mut Shell, title: &str) {
    create_session(shell, title, Shell::fixture_text);
}

/// One more session of the same day.
fn new_session_today(shell: &mut Shell, title: &str) {
    create_session(shell, title, |shell, title| {
        shell.type_text(title);
        shell.replace_in("Date", "today");
    });
}

fn create_session(shell: &mut Shell, title: &str, enter: fn(&mut Shell, &str)) {
    shell.press("ctrl-n");
    enter(shell, title);
    shell.click("Create session");
}

pub(crate) fn create_default_session(app: &mut crate::Splat) {
    app.sessions.gv_start_new_session().unwrap();
    app.sessions
        .gv_form_create(&app.timeline, app.lookup.index().as_deref());
}

pub(crate) fn play_new_session(app: &mut crate::Splat) {
    create_default_session(app);
    let id = app.sessions.gv_selected().unwrap();
    assert!(app.sessions.play_shown(id, &app.timeline).is_ok());
}

pub(crate) fn new_session_on_page(shell: &mut Shell, title: &str) {
    shell.click("Session");
    new_session(shell, title);
}

/// Exercise the same workflows with a folder outside the campaign.
pub(crate) fn external_sessions(shell: &mut Shell) -> tempfile::TempDir {
    let outside = shell.external_folder("Journals");
    shell.update_app(|app| {
        app.sessions
            .set_folder_text(outside.path().to_str().unwrap());
        app.sessions
            .folder_act(&app.timeline, crate::sessions::page::FolderAct::Save);
    });
    shell.settle();
    outside
}

pub(crate) fn plan_travel_on_new_day(shell: &mut Shell) {
    shell.click("Events");
    shell.click_through(&[
        "id:plan-add-more-button",
        "Start Day 1",
        "id:plan-add-more-button",
        "Travel",
    ]);
}

pub(crate) fn note_words(shell: &mut Shell) -> String {
    let words = shell.read_app(|app| app.sessions.gv_note_words(&super::NoteView::Page));
    words.unwrap_or_default()
}

fn panel_words(shell: &mut Shell) -> String {
    let words = shell.read_app(|app| app.sessions.gv_note_words(&super::NoteView::Panel));
    words.unwrap_or_default()
}

/// `words` with two short paragraphs and forty lines more under `What happened`: taller than
/// any column, so a drag can scroll it (invented words).
fn long_note(words: &str) -> String {
    let lines: String = (1..=40)
        .map(|n| format!("Lantern line {n} of the night watch.\n\n"))
        .collect();
    let mark = "## What happened\n";
    let two = "The ferryman waits by the reeds.\n\nGulls circle the mast.";
    words.replacen(mark, &format!("{mark}\n{two}\n\n{lines}"), 1)
}

pub(crate) fn session_file(shell: &mut Shell) -> std::path::PathBuf {
    shell.read_app(|app| app.sessions.gv_selected_note().unwrap().path.clone())
}

/// A second session with its own ID and the same number, title, date and file name.
pub(crate) fn south_session(shell: &mut Shell) -> crate::sessions::Note {
    shell.update_app(|app| app.sessions.flush());
    let first = shell.selected_session().unwrap();
    let path = session_file(shell);
    let folder = path.parent().unwrap().join("South");
    std::fs::create_dir(&folder).unwrap();
    let other = uuid::Uuid::from_u128(701);
    let body = std::fs::read_to_string(&path).unwrap();
    let body = body.replacen(&first.to_string(), &other.to_string(), 1);
    std::fs::write(folder.join(path.file_name().unwrap()), body).unwrap();
    shell.refresh_sessions();
    shell.update_app(|app| app.sessions.gv_note_of(other).unwrap().clone())
}

#[test]
fn a_session_warning_and_undo_name_the_changed_file_off_page() {
    let mut shell = Shell::new("session-warning-folders", Seed::Campaign);
    new_session_on_page(&mut shell, "Harbor");
    let south = south_session(&mut shell);
    let file = session_file(&mut shell);
    let before = std::fs::read(&file).unwrap();
    shell.open_session(Some(south.id));
    let context = shell.update_app(|app| app.sessions.processing_context(&app.timeline));
    let (hint, context) = context.unwrap();
    assert_eq!(hint, "Session 1: Harbor");
    assert_eq!(context.lines().next(), Some("Session 1: Harbor"));
    shell.update_and_notify(|root| root.app.sessions.simulate_conflict());
    let disk = std::fs::read(&south.path).unwrap();
    let draft = note_words(&mut shell);
    shell.click("Timeline");
    let name = format!(
        "Session 1: Harbor (South/{})",
        crate::sessions::path_name(&file)
    );
    shell.expect_contains(&format!("The note of {name} changed on disk."));
    shell.capture_step("session-warning-folders__warning");
    shell.click("Use disk version");
    shell.press("ctrl-z");
    shell.expect_contains(&format!("{name} · Reloaded from disk."));
    assert_ne!(note_words(&mut shell), draft);
    shell.capture_step("session-warning-folders__undo");
    shell.press("ctrl-z");
    assert_eq!(shell.selected_session(), Some(south.id));
    shell.expect_note(&draft, "Undo restores the South draft");
    assert_eq!(std::fs::read(&south.path).unwrap(), disk);
    assert_eq!(std::fs::read(file).unwrap(), before);
}

#[test]
fn back_and_recent_name_both_session_files() {
    use crate::lookup::{Shown, WrittenIn};

    let mut shell = Shell::new("session-visits", Seed::Campaign);
    shell.screen_reader();
    new_session_on_page(&mut shell, "Harbor");
    let first = shell.selected_session().unwrap();
    let south = south_session(&mut shell);
    let file = crate::sessions::path_name(&south.path);
    let files = [file.clone(), format!("South/{file}")];
    shell.open_session(Some(south.id));
    shell.click("Timeline");
    shell.right_click("Go back");
    for file in &files {
        let name = format!("Session 1: Harbor ({file})");
        shell.expect_unclipped(Query::menu(&name));
        shell.accessible("MenuItem", &format!("{name} · Session"));
    }
    shell.capture_step("session-visits__back");
    shell.click(Query::menu(&format!("Session 1: Harbor ({})", files[0])));
    assert_eq!(shell.selected_session(), Some(first));
    new_session(&mut shell, "Gate");
    let last = shell.selected_session().unwrap();
    shell.press("ctrl-k");
    shell.expect_index();
    for id in [first, south.id, last] {
        shell.update_and_notify(|root| {
            root.app
                .lookup
                .open_recent(&Shown::Written(WrittenIn::Session(id)))
        });
    }
    shell.press("ctrl-k backspace down");
    shell.expect_unclipped("Hide recent");
    for file in &files {
        let row = shell.target_starting(&format!("Session 1: Harbor · {file} · "));
        shell.accessible("ListBoxOption", &row);
        let bounds = shell.expect_unclipped(&row);
        assert!(
            shell
                .drawn_words()
                .iter()
                .any(|(words, area)| bounds.contains(&area.center()) && words.starts_with(file))
        );
    }
    shell.capture_step("session-visits__recent");
    let row = shell.target_starting(&format!("Session 1: Harbor · {} · ", files[1]));
    shell.click(&row);
    let opened = shell.read_app(|app| app.lookup.written_to_open(|_| None).map(|(place, _)| place));
    assert_eq!(opened, Some(WrittenIn::Session(south.id)));
}

/// Valid properties, but text where the map of carried fight links belongs.
pub(crate) fn bad_fight_links(text: &str) -> String {
    crate::content_workspace::patch_fields(text, &[("carried_fights", Some("my notes".into()))])
        .unwrap()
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
#[track_caller]
pub(crate) fn load_note(shell: &mut Shell, words: &str) {
    change_note_outside(shell, |shell, file| {
        let body = note_words(shell);
        let prefix = file.strip_suffix(body.as_str());
        format!("{}{words}", prefix.expect("the file holds the saved words"))
    });
    shell.expect_note(words, "the disk check loaded the words");
}

pub(crate) fn set_note(shell: &mut Shell, words: &str) {
    shell.update_and_notify(|root| root.app.sessions.gv_note_set(words));
}

pub(crate) fn edit_on_disk_then_flush(shell: &mut Shell) {
    shell.update_and_notify(|root| {
        root.app.sessions.simulate_disk_change();
        root.app.sessions.flush();
    });
}

fn set_plan_text(shell: &mut Shell, plan: &str) {
    let mark = "## Plan for tonight\n";
    shell.replace_in_note(mark, &format!("{mark}\n{plan}"));
}

fn selected_label(shell: &mut Shell) -> Option<String> {
    shell.read_app(|app| Some(app.sessions.gv_selected_note()?.label()))
}

#[test]
fn plain_evening_states() {
    use crate::fixtures::{PLAIN_LAST, PLAIN_PLAYED};
    use crate::gui::theme::Type;
    use std::fs;
    let bodies = splat_combat::encounter_run::body_reads;
    let mut shell = Shell::new("plain-evening", Seed::Plain);
    shell.click("Session");
    expect_fights(&mut shell);
    shell.expect_unclipped("Open task: Talk to Hobb the Miller about the ropes");
    shell.capture("plain-evening__01-session-tonight__1200x800");
    shell.click_through(&["Events", "Road to the ford"]);
    let before = shell.expect_unclipped("Note text");
    assert!(before.size.height >= Type::Prose.line_px() * 10.);
    shell.capture("plain-evening__02-session-tonight: Travel row open__1200x800");
    shell.click_through(&[
        "Road to the ford",
        "id:plan-row-- [[Shrine of Cinders]]-0-0",
    ]);
    shell.capture("plain-evening__03-session-tonight: planned fight open__1200x800");
    // A played fight shows how it ended, and reads its file once.
    let last = shell.read_app(|app| {
        let mut notes = app.sessions.gv_notes().iter();
        let last = notes.find(|note| note.label().contains(PLAIN_LAST));
        last.unwrap().id
    });
    shell.update_and_notify(|root| root.app.sessions.open(last));
    shell.click(PLAIN_PLAYED);
    shell.expect_bounds("Whole run", "the played fight");
    let hp = |shell: &mut Shell, hp: &str| {
        shell.settle();
        let mut names = crate::gui::kit::probe::names().into_iter();
        names.any(|name| name.starts_with(&format!("Brannoch Vale: {hp}/62 HP")))
    };
    assert!(hp(&mut shell, "58"));
    shell.capture("plain-evening__04-session-last: played fight open__1200x800");
    expect_log_beside_task(&mut shell, "Meet Hobb the Miller at the mill");
    let reads = bodies();
    shell.frame_cost(3);
    shell.show_page(Page::Campaign);
    shell.show_page(Page::Sessions);
    shell.settle();
    assert_eq!(bodies(), reads, "a redraw and a page switch read no run");
    shell.click("Log");
    assert!(shell.update_app(|app| app.sessions.plan_view().show_log));
    // `Add rewards` writes its block, and the note shows it with the caret at its end.
    let rewards = shell.target_starting("Add rewards: The Toll Bridge Brawl");
    shell.click(&rewards);
    let words = note_words(&mut shell);
    let note = note_handle(&mut shell);
    let caret = shell.inspect(|cx| note.read(cx).selection.end);
    let block = &words[words.find("## Loot and rewards").unwrap()..caret];
    let fight = rewards.trim_start_matches("Add rewards: ");
    assert!(block.contains(&format!("|{fight}]]")) && words[caret..].starts_with('\n'));
    let drawn = shell.inspect(|cx| note.caret_bounds(cx)).unwrap();
    let frame = shell.expect_bounds("Note text", "the note's frame");
    assert!(drawn.top() >= frame.top() && drawn.bottom() <= frame.bottom());
    // A sync edits the same file, then leaves two files with its ID.
    let (path, id) = shell.read_app(|app| {
        let runs = app.encounters.saved_runs();
        let run = runs.iter().find(|row| row.encounter == PLAIN_PLAYED);
        let run = run.unwrap();
        (run.path.clone(), run.id.unwrap().to_string())
    });
    let name = path.file_name().unwrap().to_string_lossy();
    let read = fs::read(&path).unwrap();
    let mut file: serde_json::Value = serde_json::from_slice(&read).unwrap();
    let rows = file["state"]["participants"].as_array_mut().unwrap();
    let mut rows = rows.iter_mut();
    rows.find(|row| row["name"] == "Brannoch Vale").unwrap()["hp"] = 57.into();
    fs::write(&path, file.to_string()).unwrap();
    shell.update_app(|app| app.check_files());
    assert!(hp(&mut shell, "57"), "the same file has new HP");
    let twin = path.with_file_name("Twin.json");
    fs::copy(&path, &twin).unwrap();
    shell.update_app(|app| app.check_files());
    // `Add rewards` showed its block in the note. The key shows the plan again.
    shell.press("ctrl-shift-e ctrl-shift-e");
    shell.expect_no_target("Window results", "the DM returned to the task list");
    shell.resize(SMALL.0, SMALL.1);
    shell.expect_unclipped("Done task: Meet Hobb the Miller at the mill");
    shell.expect_unclipped("Add to Log: Meet Hobb the Miller at the mill");
    shell.expect_contains(&format!("Several files use fight ID {id}:"));
    let ink = crate::gui::theme::colors().result;
    let warning = |shell: &mut Shell, step: &str, matches: &dyn Fn(&str) -> bool| {
        for (width, height) in [SMALL, (1200., 800.), (1920., 1080.)] {
            shell.resize(width, height);
            shell.capture_message(step, ink.warning, matches);
            shell.expect_words("Party won, round 1");
        }
    };
    warning(&mut shell, "plain-evening__05-two-saves", &|line| {
        line.starts_with("Several files use ")
            && line.contains(&format!("{id}:"))
            && line.contains(name.as_ref())
            && line.contains("Twin.json")
            && line.ends_with("Keep one file for this fight.")
    });
    shell.click("Recent actions");
    let undo = shell.target_starting("Undo add rewards for “The Toll Bridge Brawl” to Session 7");
    shell.expect_unclipped(&undo);
    shell.click(Query::under("current-result", "Dismiss this message"));
    shell.expect_no_target("Whole run", "two saves have this ID");

    // List one file, then change it between listing and opening the row.
    shell.screen_reader();
    let xp = format!("Include XP: {PLAIN_PLAYED}");
    let add = format!("Add rewards: {PLAIN_PLAYED}");
    let blocked = |shell: &mut Shell| {
        let why = "Splat cannot check these rewards. Press F5 to reload the saved fights.";
        let choice = shell.accessible("CheckBox", &xp);
        assert_eq!(choice["description"], why);
        assert_eq!(shell.accessible("Button", &add)["description"], why);
        let latest = |shell: &mut Shell| {
            shell.read_app(|app| app.sessions.acts.newest_first().next().map(|act| act.id))
        };
        let before = latest(shell);
        shell.click_through(&[&xp, &add]);
        shell.settle();
        assert_eq!(
            shell.accessible("CheckBox", &xp)["toggled"],
            choice["toggled"]
        );
        assert_eq!(latest(shell), before, "a blocked press sends no request");
    };
    shell.click(PLAIN_PLAYED);
    fs::remove_file(twin).unwrap();
    shell.update_app(|app| app.check_files());
    shell.settle();
    fs::write(&path, &read).unwrap();
    shell.click(PLAIN_PLAYED);
    shell.capture_message("plain-evening__06-changed", ink.warning, |line| {
        line.contains("changed. Press F5 to reload the saved fights.")
    });
    blocked(&mut shell);
    shell.click(PLAIN_PLAYED);
    let campaign = shell.campaign();
    shell.update_app(|app| app.encounters.settle_run_files(&campaign));
    shell.settle();
    let revision = shell.read_app(|app| app.encounters.saved_runs_revision());
    // Moving the parent leaves the file's inode and change time intact.
    let runs = path.parent().unwrap();
    let away = runs.with_file_name("Offline");
    fs::rename(runs, &away).unwrap();
    shell.click(PLAIN_PLAYED);
    let why = format!("Splat cannot find {name}. It was moved or deleted outside Splat.");
    shell.capture_message("plain-evening__07-gone", ink.error, |line| {
        line.contains(&why)
    });
    blocked(&mut shell);
    fs::rename(&away, runs).unwrap();
    shell.press("f5");
    assert_eq!(
        shell.read_app(|app| app.encounters.saved_runs_revision()),
        revision
    );
    assert!(
        hp(&mut shell, "58"),
        "F5 retries even with the same listing"
    );
    shell.expect_unclipped("Whole run");
    let before = shell.accessible("CheckBox", &xp);
    shell.click(&xp);
    assert_ne!(
        shell.accessible("CheckBox", &xp)["toggled"],
        before["toggled"]
    );
    shell.click(&xp);
    fs::remove_file(&path).unwrap();
    shell.update_app(|app| app.check_files());
    shell.settle();
    let folder = path.parent().unwrap().display().to_string();
    shell.expect_words(&format!(
        "Splat found no readable file for fight {id} in {folder}. Put the file back, repair it or restore it from a backup. Then press F5."
    ));
    warning(&mut shell, "plain-evening__08-no-save", &|line| {
        line.contains(&id) && line.contains(&folder)
    });
    shell.expect_no_target("Whole run", "no save has this ID");
    fs::write(&path, read).unwrap();
    shell.press("f5");
    assert!(hp(&mut shell, "58"), "repair brings back the fight");
    shell.expect_unclipped("Whole run");
    let before = shell.accessible("CheckBox", &xp);
    shell.click(&xp);
    assert_ne!(
        shell.accessible("CheckBox", &xp)["toggled"],
        before["toggled"]
    );
    shell.click(&add);
    shell.expect_in_note(
        &format!("|{PLAIN_PLAYED}]]"),
        "the repaired fight can give rewards",
    );
}

#[test]
fn carry_directions_name_the_source_with_or_without_compare() {
    use crate::fixtures::{PLAIN_LAST, PLAIN_PLAYED, PLAIN_TONIGHT};
    use std::fs;
    let mut shell = Shell::sized("session-carry-directions", Seed::Plain, 1920., 1080.);
    shell.click("Session");
    expect_fights(&mut shell);
    let source = shell.session_named(PLAIN_LAST).unwrap();
    let tonight = shell.session_named(PLAIN_TONIGHT).unwrap();
    fs::write(
        source.path.with_file_name("Session 6.md"),
        format!("---\nsession_id: {}\nsession_number: 6\nsession_title: The mill\nsession_date: 2025-12-24\n---\n\nAt the mill.\n", uuid::Uuid::from_u128(6)),
    )
    .unwrap();
    shell.refresh_sessions();
    let direction = format!(
        "## Plan for tonight\n\n- If caught, [[{PLAIN_PLAYED}|the wolves]]. Otherwise, cross the ford.\n"
    );
    let notice =
        "The direction with “the wolves” stayed in Session 7. Copy any words you need from there.";
    for (step, extra) in [("notice", ""), ("result", "- [ ] Find the boat\n")] {
        shell.open_session(Some(source.id));
        set_note(&mut shell, &format!("{direction}{extra}"));
        shell.settle();
        shell.open_session(Some(tonight.id));
        shell.settle();
        shell.choose_menu("Left panel view", "Compare");
        // Return from the older reference chosen in the first pass.
        if !extra.is_empty() {
            shell.click("Newer session");
        }
        for view in ["source", "older", "hidden"] {
            if view == "older" {
                shell.click("Older session");
                shell.expect_contains("At the mill.");
            } else if view == "hidden" {
                shell.click("Hide left panel");
                shell.expect_no_target("Comparison session", "the panel is closed");
            }
            assert_eq!(shell.has_target("id:last-time-link"), view != "source");
            if extra.is_empty() {
                shell.expect_no_target("Carry over", "only the direction remains");
            } else {
                shell.click("Carry over");
                shell.expect_in_note(extra.trim(), "the open scene came over");
            }
            shell.expect_contains(notice);
            shell.capture_step(&format!("session-carry-directions__{step}-{view}"));
            if !extra.is_empty() {
                shell.click("Undo carry over from Session 7");
                assert!(!note_words(&mut shell).contains(extra.trim()));
            }
        }
    }
}

/// The result of End play stays under the note, clear of the page's controls, until the DM took its
/// steps, closed it or plays again.
#[test]
fn the_next_steps_of_an_evening_stay() {
    const STEPS: [&str; 2] = ["Write what happened", "Prepare the next session"];
    let views = crate::gui::harness::layouts("session-next-steps", Seed::Campaign, |shell| {
        let later = |shell: &mut Shell| {
            shell.advance_clock(std::time::Duration::from_secs(40));
            shell.settle();
        };
        new_session_on_page(shell, "The long watch");
        let rain = "Rain on the river.\n\n".repeat(80);
        set_note(shell, &format!("{rain}## What happened\n\n"));
        shell.click("Play session");
        crate::gui::pages::run::tests_open::start(shell, "Encounters/Shrine of Cinders.md");
        shell.click_through(&["DM screen", "End play"]);
        later(shell);
        let result = "Play of “Session 1: The long watch” ended. The fight “Shrine of Cinders” is still open.";
        shell.expect_words(result);
        shell.capture_layout("session-next-steps");
        let note = shell.expect_bounds("Note text", "the note over the result");
        let tools = shell.expect_unclipped("Markdown");
        assert!(note.bottom() <= tools.top(), "{note:?} {tools:?}");
        for button in ["Resume play", STEPS[0], STEPS[1], "Dismiss this message"] {
            let at = shell.expect_unclipped(button);
            assert!(tools.bottom() <= at.top(), "{button}: {tools:?} {at:?}");
        }

        // A step that the DM took leaves the result, and the other one stays with it.
        shell.click(STEPS[0]);
        shell.type_text("The key is brass.");
        later(shell);
        shell.expect_no_target(STEPS[0], "the caret is there");
        shell.expect_unclipped(STEPS[1]);
        // Play again takes the result with it. The X takes it too, and keeps its Undo.
        shell.click("Resume play");
        shell.expect_no_target(STEPS[1], "the evening goes on");
        shell.click("End play");
        shell.click("Dismiss this message");
        shell.expect_no_target(STEPS[1], "the DM closed it");
        shell.click_through(&["Recent actions", "Resume play", "End play", STEPS[1]]);
        shell.type_text("The far bank");
        shell.click("Create session");
        shell.expect_no_target(STEPS[1], "the next session is there");
        // The evening is over, so the DM screen shows the session that the DM prepares.
        let next = shell.selected_session();
        shell.click("DM screen");
        let shown = shell.update_app(|app| app.sessions.on_screen().session());
        assert_eq!(shown, next);
        shell.click_through(&["Session", STEPS[0]]);
        assert_ne!(shell.selected_session(), next, "in the note of the evening");
        shell.expect_no_target("Resume play", "the last step took the result");
        // Ctrl+J writes about the evening too, here and beside another page.
        let evening = shell.selected_session();
        for (page, words) in [("Session", "Fog."), ("World", "Hail.")] {
            shell.click(page);
            shell.press("ctrl-j");
            shell.type_text(words);
            assert_eq!(shell.selected_session(), evening, "{page}");
            assert!(note_words(shell).contains(words), "{page}");
        }
        note.size.height
    });
    // The result takes one place under the note, and the note has the rest of a larger window.
    assert!(views.minimum > px(200.) && views.minimum < views.compact);
    assert!(views.compact < views.desktop && views.desktop < views.tall);
}

#[test]
fn combat_starts_play_but_setup_and_reading_history_do_not() {
    use crate::encounter_run::Command;
    let mut shell = Shell::new("play-combat", Seed::Campaign);
    new_session_on_page(&mut shell, "Today");
    let today = shell.selected_session();
    // Enter on `[[Ford` makes a note without a type.
    let untyped = |shell: &mut Shell, name: &str| {
        let folder = shell.campaign().path.join("Notes");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(format!("{name}.md")), format!("# {name}\n")).unwrap();
        shell.reload_index(Some(crate::world::note_id(&format!("Notes/{name}.md"))));
    };
    untyped(&mut shell, "Ford");
    untyped(&mut shell, "Quay");
    // A new name in Splat gives the note another id, and so does a type. Then a last name.
    let rename_and_type = |shell: &mut Shell, [name, then, last]: [&str; 3]| {
        let rename = |shell: &mut Shell, id, name: &str, to: &str| {
            shell.open_note(id);
            shell.choose_menu(&format!("More actions for {name}"), "Rename…");
            shell.replace_in("New name", to);
            shell.press("enter");
        };
        shell.show_page(Page::World);
        let id = crate::world::note_id(&format!("Notes/{name}.md"));
        rename(shell, id, name, then);
        let typed = shell.world_entry(&format!("Notes/{then}.md"), "location", "");
        rename(shell, typed, then, last);
        shell.reload_index(Some(typed));
        shell.show_page(Page::Sessions);
    };
    let locked = |shell: &mut Shell| shell.read_app(|app| app.sessions.play_lock().is_some());
    crate::gui::pages::run::tests_open::start(&mut shell, "Encounters/Shrine of Cinders.md");
    assert!(shell.played_session().is_none() && !locked(&mut shell));
    shell.update_and_notify(|root| {
        let run = root.app.encounters.run_mut().unwrap();
        for index in 0..run.state().participants.len() {
            let roll = Command::Initiative(index, Some(20 - index as i64));
            run.apply(roll).unwrap();
        }
    });
    shell.click("Start round 1");
    assert!(shell.played_session() == today && locked(&mut shell));
    shell.update_and_notify(|root| {
        let run = root.app.encounters.run_mut().unwrap();
        run.apply(Command::End("Party won".into())).unwrap();
    });
    let path = shell.read_run(|run| run.path().unwrap().to_owned());
    shell.click("Close fight");
    assert_eq!(shell.played_session(), today);
    let venn = shell.world_entry("NPCs/Venn.md", "npc", "");
    shell.reload_index(Some(venn));
    shell.click_through(&["DM screen", "End play"]);
    // The result takes the fight and the new note into the record, and leads to the next session.
    shell.capture("play-combat__end-play__1200x800");
    shell.expect_no_target("Window results", "it stays on the page");
    // The press reads the campaign again: the note has no such heading and Venn another name.
    shell.replace_in_note("## People and places\n\n", "");
    let empty = note_words(&mut shell);
    let folder = shell.campaign().path.join("NPCs");
    let file = std::fs::read_to_string(folder.join("Venn.md")).unwrap();
    std::fs::remove_file(folder.join("Venn.md")).unwrap();
    std::fs::write(
        folder.join("Venn Grey.md"),
        file.replace("Venn", "Venn Grey"),
    )
    .unwrap();
    shell.reload_index(Some(venn));
    shell.click("Prepare the next session");
    assert!(!shell.has_target("Session picker") && shell.session_form().title.is_empty());
    shell.press("ctrl-s");
    shell.expect_contains("Shrine of Cinders: Party won");
    shell.expect_no_target("Prepare the next session", "the newer session is there");
    shell.capture("play-combat__next-session__1200x800");
    shell.click("Add 1 event and 1 new note");
    assert_eq!(shell.selected_session(), today);
    let section = |shell: &mut Shell, name| {
        let words = crate::sessions::section_text(&note_words(shell), name);
        words.unwrap_or_default().trim().to_owned()
    };
    let fight = "- Shrine of Cinders: Party won, round 1";
    assert_eq!(section(&mut shell, "What happened"), fight);
    assert_eq!(section(&mut shell, "People and places"), "- [[Venn Grey]]");
    shell.capture("play-combat__added__1200x800");
    // The new result has the steps that are left.
    shell.expect_unclipped("Write what happened");
    shell.expect_no_target("Resume play", "the result of End play made way");
    shell.expect_no_target("Add 1 event and 1 new note", "it is in the note");
    // Undo and Redo of the two parts keep the words that the DM wrote in between.
    let more = |shell: &mut Shell, words: &str| {
        let note = note_words(shell);
        set_note(shell, &format!("{words}\n\n{note}"));
    };
    more(&mut shell, "Fog at dawn.");
    shell.click("Undo add 1 event and 1 new note");
    shell.expect_note(
        &format!("Fog at dawn.\n\n{empty}"),
        "both parts, with the new heading",
    );
    // The steps come back with the note, and go again with Redo.
    let add = "Add 1 event and 1 new note";
    for step in ["Resume play", add, "Write what happened"] {
        shell.expect_unclipped(step);
    }
    more(&mut shell, "Wind at noon.");
    shell.press("ctrl-shift-z");
    shell.expect_no_target(add, "it is in the note again");
    assert!(note_words(&mut shell).starts_with("Wind at noon.\n\nFog at dawn.\n"));
    assert_eq!(section(&mut shell, "What happened"), fight);
    assert_eq!(section(&mut shell, "People and places"), "- [[Venn Grey]]");
    shell.click("Undo add 1 event and 1 new note");
    let words = format!("Wind at noon.\n\nFog at dawn.\n\n{empty}");
    shell.expect_note(&words, "the same act again");

    // Play goes on, with the new notes of its first part. A link by any words is in the note.
    let rain = "Rain.\n\n".repeat(40);
    shell.click("Resume play");
    shell.world_entry("NPCs/Hobb.md", "npc", "");
    untyped(&mut shell, "Weir");
    untyped(&mut shell, "Reed");
    // The notes from before play are no new notes with another id.
    shell.world_entry("Notes/Quay.md", "location", "");
    rename_and_type(&mut shell, ["Ford", "Old Ford", "Ferry"]);
    let fight = shell.read_app(|app| {
        let mut events = app.timeline.events().iter();
        events.find(|event| event.run.is_some()).unwrap().id.clone()
    });
    set_note(
        &mut shell,
        &format!(
            "{words}\n{rain}## People and places\n\n- [[Hobb|the scout]]\n\n## Later\n\n{rain}"
        )
        .replace(
            "## What happened\n",
            &format!("## What happened\n\n- [[Timeline#^{fight}|We fought.]]\n"),
        ),
    );
    shell.click_through(&["DM screen", "End play"]);
    shell.expect_unclipped("Add 3 new notes");
    // Weir takes the name of a new note that is gone: one file, so one link.
    std::fs::remove_file(shell.campaign().path.join("Notes/Reed.md")).unwrap();
    rename_and_type(&mut shell, ["Weir", "Mill Weir", "Reed"]);
    shell.click("Add 3 new notes");
    let note = note_handle(&mut shell);
    let caret = shell.inspect(|cx| note.caret_bounds(cx)).unwrap();
    let result = shell.expect_bounds("Undo add 2 new notes", "what the act did");
    assert!(
        caret.bottom() <= result.top(),
        "the new words show above the result: {caret:?} {result:?}"
    );
    let people = "- [[Hobb|the scout]]\n- [[Reed]]\n- [[Venn Grey]]";
    assert_eq!(section(&mut shell, "People and places"), people);
    // Play again settles that result too, so the next End play leaves one message.
    shell.click_through(&["Play session", "End play"]);
    shell.expect_no_target("Undo add 1 new note", "it went when play began");
    set_note(&mut shell, &words);
    shell.click("Write what happened");
    shell.type_text("Rain all night.");
    assert_eq!(section(&mut shell, "What happened"), "Rain all night.");
    shell.update_and_notify(|root| {
        let campaign = root.app.campaigns.active_campaign().unwrap();
        root.app.encounters.open_saved_run(&path, &campaign);
    });
    shell.show_page(crate::Page::Encounters);
    shell.expect_words("Final state");
    assert!(shell.played_session().is_none() && !locked(&mut shell));
    // The evening stays over after a restart, also with a fight and no words.
    shell.show_page(Page::Sessions);
    shell.open_session(today);
    set_note(&mut shell, &words);
    let mut shell = shell.reopen("play-combat");
    shell.click("DM screen");
    let shown = shell.update_app(|app| app.sessions.on_screen().session());
    assert!(shown.is_some() && shown != today, "the next session");
}

#[test]
fn carry_whole_scenes_and_open_threads() {
    use crate::sessions::page::threads::Edit;
    let mut shell = Shell::new("session-carry-tasks", Seed::Campaign);
    let rowan = shell.world_entry("NPCs/Rowan.md", "npc", "");
    new_session_on_page(&mut shell, "Dawn");
    shell.reload_index(Some(rowan));
    let dusk = "- [ ] Cross the ford\n  - at dusk\n    - Bring rope";
    let words = format!(
        "## Plan for tonight\n- [x] Cross the ford\n  - at dawn\n{dusk}\n\n## Open threads\n- [ ] Ask [[Rowan]]\n"
    );
    set_note(&mut shell, &words);
    new_session(&mut shell, "Night");
    shell.click("Events");
    set_plan_text(&mut shell, "- [ ] Ask [[Rowan]]\n");
    shell.click_through(&["Carry over", "Play session"]);
    let thread = |shell: &mut Shell| {
        shell.update_app(|app| {
            let index = app.lookup.index().unwrap();
            let threads = app.sessions.open_threads(&index).unwrap();
            threads.on(rowan).first().cloned()
        })
    };
    // A planned scene does not stand in for a World thread.
    assert_eq!(thread(&mut shell).unwrap().words, "Ask Rowan");
    shell.click("End play");
    let planned = "- [ ] Ask [[Rowan]]\n- [ ] Cross";
    shell.replace_in_note(planned, &planned.replacen("[ ]", "[x]", 1));
    new_session(&mut shell, "Morning");
    // The day of a new date takes the place of `Last time`, and nothing points at its button.
    let asks = "Choose Carry over to bring in last time’s notes.";
    if !shell.read_app(|app| app.sessions.agenda_open()) {
        shell.click("Events");
    }
    shell.expect_words(asks);
    shell.click("Edit date");
    shell.replace_in("Date", "4 march");
    shell.expect_words("Wednesday 4 March 2026");
    shell.expect_no_target("Carry over", "the day stands there");
    assert!(!shell.shows_text(asks));
    shell.click("Cancel");
    // The open form leaves the act in reach.
    let play = shell.expect_unclipped("Play session");
    shell.click_through(&["Edit date", "Carry over"]);
    // `Play session` comes back under `Cancel`, and a double click there starts no play.
    let at = shell.expect_unclipped("Cancel").intersect(&play).center();
    shell.click_at_count(at, 1);
    assert!(shell.expect_unclipped("Play session").contains(&at));
    shell.click_at_count(at, 2);
    assert!(shell.played_session().is_none(), "a double click on Cancel");
    shell.click("Play session");
    let body = note_words(&mut shell);
    let plan = crate::sessions::section_text(&body, "Plan for tonight");
    assert_eq!(plan.as_deref(), Some(dusk), "once and whole");
    let task = thread(&mut shell).expect("the thread reaches Morning");
    let session = shell.selected_session().unwrap();
    shell.update_app(|app| {
        let index = app.lookup.index().unwrap();
        app.sessions
            .change_thread(&index, session, rowan, Edit::Complete(task))
    });
    assert!(thread(&mut shell).is_none(), "its task retires the thread");
}

/// Opens the form of a new template for sessions.
pub(crate) fn new_template(shell: &mut Shell) {
    shell.choose_menu("New template", "For a session…");
}

fn review_job(root: &mut crate::gui::SplatRoot, seconds: u64) {
    let pass = crate::processing::Pass::Review;
    let asking = crate::processing::Progress::Asking { pass, seconds };
    root.app.sessions.simulate_job(asking);
}

fn fail_recording_review(shell: &mut Shell, reason: &str) {
    shell.update_and_notify(|root| {
        review_job(root, 9);
        root.app.sessions.simulate_job_end(Err(reason.into()));
    });
}

/// A jump opens one cell and keeps the exact position in the session draft.
pub(crate) fn expect_table_caret(shell: &mut Shell, row: usize, column: usize, target: &str) {
    shell.settle();
    let note = note_handle(shell);
    let at = note_words(shell).find(target).expect("target in the note");
    shell.inspect(|cx| {
        let cell = note.model(cx, |model| model.active_cell().map(|c| (c.row, c.column)));
        assert_eq!(cell, Some((row, column)), "the cell with {target}");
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

/// Drag from `from` onto a selection: the link to `file` lands at the pointer, keeps the
/// selected lines, and opens that file. One Ctrl+Z takes it back.
fn dropped_link(
    shell: &mut Shell,
    from: gpui::Point<gpui::Pixels>,
    file: &crate::lookup::EntryFile,
) {
    use crate::lookup::card::Destination;
    use splat_note_editor::LinkContext;
    let note = shell.read(|root| {
        super::note::handle(root, super::NoteView::Panel)
            .filter(|_| root.app.sessions.notes_open)
            .unwrap_or_else(|| page_note_handle(root))
    });
    let before = note_words(shell);
    let start = before.find(TWO_LINES).unwrap();
    let selected = note.clone();
    shell.update(move |_, window, cx| {
        selected.select(start..start + TWO_LINES.len(), window, cx);
    });
    let at = start + TWO_LINES.find("ferryman").unwrap();
    let to = shell.inspect(|cx| note.bounds_at(at, cx).unwrap().center());
    shell.drag(from, to);
    let (link, opens) = shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        let link = crate::gui::links::written_entry_link(&index, file, LinkContext::Prose);
        let link = link.unwrap().text().to_owned();
        let target = link.trim_matches(['[', ']']).split('|').next().unwrap();
        let opens = index.note_link(target, None);
        (link, opens)
    });
    let linked = format!("{}{link}{}", &before[..at], &before[at..]);
    shell.expect_note(&linked, "the link lands at the pointer");
    assert!(
        matches!(&opens, Destination::Object { path, heading, .. }
            if *path == file.path && *heading == file.heading),
        "{link} opens {opens:?}, not {file:?}"
    );
    shell.undo_to_note(&before, "one Ctrl+Z takes the dropped link back");
}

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
    let room = shell.inspect(|cx| note.scroll(cx).bounds());
    let right = room.right() - crate::gui::theme::SCROLL_BAR_WIDTH;
    let picker = shell.expect_unclipped("Link picker");
    let beside = picker.left() >= room.left() && picker.right() <= right;
    assert!(beside, "{picker:?} over the side of {room:?}");
    picker.size
}

#[test]
fn a_name_table_warning_follows_the_roll() {
    let views = crate::gui::harness::layouts("session-npc-table", Seed::Campaign, |shell| {
        let file = shell.campaign().path.join("Names.md");
        let broken = "# Names\n\n<!-- splat:rolls key=npc-name dice=1d6 -->\n\n| d6 | Name |\n|---|---|\n| 1 | Tally |\n";
        std::fs::write(&file, broken).unwrap();
        shell.reload_index(None);
        new_session_on_page(shell, "The crossing");
        set_note(shell, "At dusk.");
        shell.end_of_note();
        shell.type_text(" /gen");
        shell.press("enter");
        let warning = "Names.md: The name table stops at 1, but 1d6 rolls up to 6. Built-in names stand in until it is fixed.";
        shell.expect_unclipped(warning);
        shell.expect_unclipped("Open Names.md");
        shell.expect_unclipped("Save NPC");
        shell.capture_layout("session-npc-table");
        let card = expect_draft_picker(shell);
        shell.click("Reroll name");
        shell.expect_unclipped(warning);
        shell.press("escape");
        std::fs::write(&file, broken.replace("| 1 |", "| 1-6 |")).unwrap();
        shell.reload_index(None);
        shell.click("Resume NPC");
        shell.expect_unclipped(warning);
        shell.click("Reroll look");
        shell.scroll_into_view(warning);
        shell.expect_contains("Built-in names stand in");
        shell.click("Reroll all");
        shell.expect_contains("Will save NPCs/Tally.md");
        shell.scroll_into_view("Names.md");
        shell.expect_unclipped("Names.md");
        shell.expect_no_target(warning, "the repaired table supplied this name");
        shell.click("Undo reroll");
        shell.scroll_into_view(warning);
        shell.expect_unclipped(warning);
        shell.click("Open Names.md");
        assert_eq!(shell.lookup_entry_name().as_deref(), Some("Names"));
        shell.click("Close Lookup");
        shell.expect_unclipped("Resume NPC");
        card
    });
    assert!(views.minimum.height <= views.narrow.height);
    assert!(views.compact.width <= views.desktop.width);
    assert_eq!(views.desktop.width, views.full_4k.width);
}

/// The NPC card and the command menu in a split draft; a discarded NPC and its Undo.
#[test]
fn discarded_npc_layout() {
    use crate::gui::harness::layout;
    let views = layout(
        "session-npc-discard",
        Seed::Campaign,
        |shell| {
            shell.expect_index();
            new_session_on_page(shell, "Watch at the ford");
            set_note(shell, &long_note("At the crossing.\n\n## What happened\n"));
            shell.choose_menu("Left panel view", "Outline");
            shell.click("Note text");
            shell.press("ctrl-home end");
            shell.type_text(" /gen");
            shell.press("enter");
        },
        |shell| {
            let undo = "Undo discard of Nessa Grey";
            let card = expect_draft_picker(shell);
            let save_key = |shell: &mut Shell, key: &str| {
                let save = shell.expect_unclipped("Save NPC");
                let shown = shell
                    .texts()
                    .into_iter()
                    .any(|(words, at)| words == key && save.intersect(&at) == at);
                assert!(shown, "Save NPC must show {key}");
            };
            save_key(shell, "Enter");
            // The last field must remain reachable when the fields scroll.
            shell.press("tab");
            shell.expect_focus("NPC name");
            save_key(shell, "Ctrl+S");
            shell.press("tab tab tab tab tab tab");
            shell.expect_unclipped("NPC want");
            shell.replace_in("NPC name", "Nessa Grey");
            shell.capture_step("session-npc-card");
            shell.click("Discard");
            let frame = shell.expect_unclipped("Note text");
            let note = note_handle(shell);
            let editor = shell.inspect(|cx| note.scroll(cx).bounds());
            let button = shell.expect_unclipped(undo);
            assert!(
                button.right() <= editor.left(),
                "{button:?} over {editor:?}"
            );
            shell.click("Hide result");
            shell.expect_no_target(undo, "the receipt is hidden");
            assert_eq!(shell.expect_unclipped("Note text"), frame);
            let restored = shell.inspect(|cx| note.scroll(cx).bounds());
            assert_eq!(restored, editor, "hiding a result moves no text");
            shell.click("Note text");
            shell.press("ctrl-end enter");
            shell.type_text("/");
            // The blocks come first. The letters bring the new notes up.
            for command in ["Heading 1", "Task list", "Quote", "Insert table"] {
                let row = shell.target_starting(command);
                shell.expect_unclipped(&row);
            }
            let table = shell.target_starting("Insert table");
            let table = shell.expect_unclipped(&table);
            let shown = shell.drawn_in(table);
            assert!(shown.contains("3 × 3") && shown.contains("/4x3"), "{shown}");
            shell.capture_step("session-commands__menu");
            shell.type_text("cre");
            for command in ["NPC", "location", "organization", "event", "storyline"] {
                let row = shell.target_starting(&format!("Create {command}"));
                shell.expect_unclipped(&row);
            }
            shell.press("backspace backspace backspace");
            shell.type_text("org");
            shell.press("enter");
            shell.type_text("The watch");
            let choice = shell.target_starting("Create organization “The watch”");
            shell.expect_unclipped(&choice);
            shell.capture_step("session-commands__name");
            shell.press("escape");
            assert!(note_words(shell).ends_with("/org"));
            shell.click_through(&["Recent actions", undo]);
            shell.expect_unclipped("NPC name");
            shell.press("escape");
            shell.click("Hide NPC reminder");
            shell.expect_no_target("Resume NPC", "the draft is still held for /gen");
            (card, frame.size)
        },
    );
    assert!(views.narrow.0.width < views.desktop.0.width);
    assert!(views.minimum.0.height <= views.narrow.0.height);
    assert!(views.minimum.1.width < views.compact.1.width);
    assert!(views.compact.1.width < views.desktop.1.width);
    assert!(views.desktop.1.width < views.full_4k.1.width);
}

fn note_handle(shell: &mut Shell) -> crate::gui::kit::NoteHandle {
    shell.read(page_note_handle)
}

pub(crate) fn note_has_keyboard(shell: &mut Shell, panel: bool) -> bool {
    shell.read_root_window(|root, window, cx| {
        let note = match panel {
            true => panel_note_handle(root),
            false => page_note_handle(root),
        };
        note.focused(window, cx)
    })
}

fn page_note_handle(root: &crate::gui::SplatRoot) -> crate::gui::kit::NoteHandle {
    super::note::page_editor(root).expect("the note's editor")
}

fn panel_note_handle(root: &crate::gui::SplatRoot) -> crate::gui::kit::NoteHandle {
    super::note::handle(root, super::NoteView::Panel).expect("the panel's editor")
}

/// A page that fits the window after a resize shows its start again.
#[test]
fn a_resize_brings_a_short_note_back() {
    let mut shell = Shell::sized("session-note-resize", Seed::Campaign, 1200., 500.);
    new_session_on_page(&mut shell, "Watch at the ford");
    set_note(&mut shell, &"The ferryman waits.\n\n".repeat(8));
    shell.click("Note text");
    shell.press("ctrl-end");
    let note = note_handle(&mut shell);
    let place = |shell: &mut Shell| shell.inspect(|cx| note.scroll(cx).offset().y);
    assert!(
        place(&mut shell) < px(0.),
        "the caret at the end is in view"
    );
    shell.resize(1200., 1400.);
    assert_eq!(place(&mut shell), px(0.));
}

fn expect_draft_edge(shell: &mut Shell, splitter: Option<&str>) {
    let right = shell.expect_unclipped("Note text").right();
    shell.expect_page_edge(right, splitter);
}

/// The text box can include blank space. Measure the words themselves.
fn expect_log_beside_task(shell: &mut Shell, words: &str) {
    use crate::gui::theme::{S, Type};
    let line = shell.expect_text(words.into());
    let width =
        shell.read_window(|window, _| crate::gui::kit::measure::width(window, Type::Prose, words));
    let add = shell.expect_unclipped(&format!("Add to Log: {words}"));
    assert!((add.center().y - line.center().y).abs() <= px(1.));
    let gap = add.left() - line.left() - width;
    assert!(
        (gap - S).abs() <= px(2.),
        "{words} has {gap:?} before Add to Log"
    );
}

/// The first words or mark of each draft row use the note's text edge.
fn expect_draft_alignment(shell: &mut Shell) {
    let left = shell.expect_text("The flooded chapel".into()).left();
    let aligned = |name: &str, x: gpui::Pixels| {
        assert!(
            (x - left).abs() <= px(1.),
            "{name} at {x:?}, note at {left:?}"
        );
    };
    for name in ["Fold caret: Events", "Note state"] {
        aligned(name, shell.expect_unclipped(name).left());
    }
    let events = shell.expect_unclipped("Events");
    let carry = shell.expect_unclipped("Carry over");
    if carry.top() >= events.bottom() {
        aligned(
            "Carry over",
            shell.expect_unclipped("label:Carry over").left(),
        );
    }
    if shell.size().width < px(1200.) {
        aligned("Fight", shell.expect_unclipped("label:Fight").left());
    }
    let add = shell.expect_text("Add".into());
    aligned("Add", add.left());
    let fight = shell.expect_unclipped("Add a fight");
    assert!(add.bottom() <= fight.top() || add.right() <= fight.left());
    for target in [events, carry, fight] {
        let least = crate::gui::theme::MIN_TARGET;
        assert!(target.size.width >= least && target.size.height >= least);
    }
}

/// The draft, its left panel and Lookup at the six sizes.
#[test]
fn notebook_layout() {
    const CROSSING: &str = "Before dawn, the ferryman found a second set of tracks on the bank. \
        They led from the water to the locked gate at the foot of the tower. \
        The watch captain had the only key, but the guards heard a bell inside. \
        When the party reached the gate, the tracks had vanished and the river had risen \
        to the first step.";
    let fixed = |shell: &mut Shell| {
        ["Session picker", "Close Lookup"].map(|name| shell.expect_unclipped(name))
    };
    let capture = |shell: &mut Shell, view: &str| {
        shell.capture_step(&format!("session-notebook__{view}"));
    };
    let beside = std::cell::RefCell::new(Vec::new());
    let views = crate::gui::harness::layout(
        "session-notebook",
        Seed::Campaign,
        |shell| {
            shell.click("Session");
            shell.press("ctrl-n");
            shell.fixture_text("Watch at the ford");
            shell.press("escape");
            let resume = shell.expect_unclipped("Continue session draft");
            let folder = shell.expect_unclipped("Edit session folder");
            assert_eq!(resume.center().y, folder.center().y);
            capture(shell, "first-draft");
            shell.click("id:session-actions-button");
            shell.expect_unclipped(Query::menu("Continue session draft…"));
            shell.press("escape ctrl-n");
            assert_eq!(shell.session_form().title, "Watch at the ford");
            shell.click("Create session");
            let first_line = |shell: &mut Shell, words: &str| {
                shell.text_bounds(|line| line == words).unwrap().top()
            };
            // In a low window the source scrolls to the line of the caret, and its title leaves.
            let size = shell.size();
            let (width, height) = (size.width.into(), f32::from(size.height));
            shell.resize(width, height.max(800.));
            let drawn = first_line(shell, "Recap of last time");
            shell.click("id:session-source");
            // Source has the title that the page shows in its head.
            let title = shell.text_bounds(|line| line.starts_with("# Session "));
            let source = title.expect("the title").top();
            assert!((source - drawn).abs() < px(2.), "Source starts at one line");
            shell.click("id:session-source");
            shell.resize(width, height);
            let words = note_words(shell);
            let title = words.lines().next().expect("the title").to_owned();
            assert!(title.starts_with("# Session "));
            let words = "Open threads\n\nWho?";
            set_note(
                shell,
                &format!("{title}\n\n## What happened\n\n{CROSSING}\n\n## {words}"),
            );
            shell.press("ctrl-n");
            shell.expect_unclipped("Session title");
            // The last session is beside the form, and the date is one week after it.
            shell.expect_words(CROSSING);
            shell.expect_unclipped("Open compared session");
            shell.expect_words("Thursday 8 January 2026");
            let split = shell.expect_unclipped("Resize sessions column");
            // The picker has the title of that session, so its text does not say it again.
            let picker = shell.expect_unclipped("Comparison session");
            let name = title.strip_prefix("# ").unwrap();
            let mut texts = shell.texts().into_iter();
            let again = texts.find(|(line, at)| line == name && !picker.intersects(at));
            assert_eq!(again, None);
            let last = shell.text_bounds(|line| line == CROSSING).unwrap();
            assert!(last.right() <= split.left());
            assert!(split.right() < shell.expect_unclipped("Session title").left());
            let column = split.left() - last.left();
            let sizes = (column, last.size.height, split.size.height);
            beside.borrow_mut().push(sizes);
            capture(shell, "new");
            shell.fixture_text("The drowned bell");
            shell.press("escape");
            let name = "Unsaved session The drowned bell";
            let held = shell.expect_unclipped(name);
            let shown = shell.drawn_in(held);
            assert!(shown.contains("The drown"), "the draft title in {shown:?}");
            shell.screen_reader();
            assert_eq!(
                shell.accessible("Link", name)["description"],
                "Show the unsaved session The drowned bell"
            );
            capture(shell, "held");
            shell.click_starting("Unsaved session");
            shell.click("Create session");
            set_note(
                shell,
                "## The flooded chapel\n\nThe bell sounds twice beneath the water.\n\n## Secrets and clues\n\n- The brass key opens the west door.\n\n## At the table\n\nAsk who stays with the boat.\n",
            );
            shell.press("ctrl-s");
            shell.settle();
            shell.expect_no_target("Search the sessions", "the list opens on demand");
            let events = shell.read_app(|app| app.sessions.agenda_open());
            assert!(!events, "start in the draft");
            capture(shell, "pair");
            expect_draft_edge(shell, None);
            let first = first_line(shell, "The flooded chapel");
            assert!(
                first < px(145.),
                "the header and the Add strip leave the note its place: {first:?}"
            );
            let line = shell.expect_unclipped("Play session").center().y;
            for rare in ["New session", "Templates", "Rename session", "Show party"] {
                shell.expect_no_target(rare, "the menu of the header holds it");
            }
            for name in ["Edit date", "Record", "More actions for this session"] {
                assert_eq!(shell.expect_unclipped(name).center().y, line, "{name}");
            }
            let events = shell.expect_unclipped("Events").center().y;
            // A wide window opens the panel with that session, and its picker has the name.
            let named = shell.has_target("Comparison session");
            assert_eq!(shell.has_target("id:last-time-link"), !named, "one name");
            let last = shell.expect_unclipped("Carry over").center().y;
            assert_eq!(last, events, "Last time shares the line of Events");
            let toggle = shell.expect_unclipped("Markdown");
            shell.click("id:session-source");
            assert_eq!(shell.expect_unclipped("Formatted"), toggle);
            shell.click("id:session-source");
            shell.press("ctrl-k");
            shell.wait_until("the guard is indexed", |root| {
                root.app.lookup.index().is_some() && !root.app.lookup.busy()
            });
            shell.type_text("Guard");
            shell.press("enter");
        },
        |shell| {
            use crate::gui::kit::measure;
            use crate::gui::theme::{L, PANEL_MIN_WIDTH, S, Type};
            let draft = shell.expect_unclipped("Note text");
            let automatic = shell.has_target("Comparison session");
            let original = note_words(shell);
            let in_place = fixed(shell);
            shell.click("Left panel view");
            capture(shell, "selector");
            for item in ["Editor", "Outline", "Canvas", "Recordings", "All sessions"] {
                shell.expect_unclipped(Query::menu(item));
            }
            // The panel that shows the last session has its name, so `Last time` waits.
            shell.click(Query::menu("Compare"));
            shell.expect_no_target("id:last-time-link", "the picker names that session");
            shell.expect_unclipped("Carry over");
            shell.choose_menu("Left panel view", "Outline");
            let last = shell.expect_unclipped("id:last-time-link");
            let number =
                shell.read_window(|window, _| measure::width(window, Type::Body, "Session 1…"));
            assert!(last.size.width >= number, "Last time names its session");
            let carry = shell.expect_unclipped("Carry over");
            assert!(carry.left() >= last.right() || carry.top() >= last.bottom());
            if carry.top() >= last.bottom() {
                let first = shell.text_bounds(|text| text == "Last time:");
                let first = first.expect("the name of the line").left();
                // The ground of a quiet button starts S before its words.
                assert_eq!(carry.left() + S, first, "the words start at one edge");
            }
            shell.choose_menu("Left panel view", "Compare");
            capture(shell, "reference");
            let pin = shell.expect_unclipped("Pin to DM screen");
            let add = shell.expect_unclipped("id:lookup-world-add-to-encounter");
            let fight = shell.expect_unclipped("id:lookup-world-start-fight");
            if shell.size().width <= gpui::px(crate::gui::WINDOW_SIZE.0) {
                assert!(add.top() >= fight.bottom());
                assert_eq!(pin.center().y, add.center().y, "Pin shares the second row");
            } else {
                assert!(add.top() < fight.bottom(), "Add moves up beside the fight");
            }
            expect_draft_alignment(shell);
            let value = shell.expect_unclipped("Session picker value");
            assert_eq!(shell.drawn_in(value), "Session 2: The drowned bell");
            let previous = shell.expect_unclipped("Comparison session");
            for arrow in ["Older session", "Newer session"] {
                let nav = shell.expect_unclipped(arrow);
                assert!(nav.left() >= previous.right() && nav.top() < previous.bottom());
            }
            let split = shell.expect_unclipped("Resize sessions column");
            assert!(previous.size.width >= super::LIST_MIN - L);
            let writing = shell.expect_unclipped("Note text");
            assert!(previous.right() < split.left() && split.right() < writing.left());
            assert!(writing.left() - split.right() <= L);
            expect_draft_edge(shell, Some("Resize Lookup column"));
            let divider = shell.expect_unclipped("Resize Lookup column");
            // The panel folds and opens under one button. The header does not move.
            let toggle = shell.expect_unclipped("Hide left panel").center();
            shell.click_at(toggle);
            shell.expect_no_target("Comparison session", "folded panel");
            assert_eq!(toggle, shell.expect_unclipped("Show left panel").center());
            assert_eq!(in_place, fixed(shell));
            shell.press("ctrl-shift-\\");
            shell.click("More actions for this session");
            capture(shell, "actions");
            for item in ["New session…", "Templates", "Rename…", "Delete session"] {
                let item = shell.expect_unclipped(item);
                assert!(item.right() <= divider.left());
            }
            shell.click("Rename…");
            capture(shell, "rename");
            let date = shell.expect_unclipped("Date");
            for field in ["Session title", "Number"] {
                assert_eq!(shell.expect_unclipped(field).center().y, date.center().y);
            }
            shell.expect_unclipped("Save session");
            shell.expect_unclipped("Carry over");
            let below = shell.expect_unclipped("Note text");
            assert!(date.bottom() <= below.top());
            assert_eq!(below.top(), writing.top(), "the draft stays in place");
            shell.press("ctrl-j");
            shell.expect_contains("Press Escape to leave the form");
            shell.click_through(&["Cancel", "Edit date"]);
            capture(shell, "date");
            shell.expect_unclipped("Save session");
            shell.expect_unclipped("Note state");
            shell.press("escape");
            assert_eq!(note_words(shell), original);
            for (name, target) in [
                ("Recordings", "Hide left panel"),
                ("Outline", "Session outline"),
                ("All sessions", "Search the sessions"),
            ] {
                shell.choose_menu("Left panel view", name);
                capture(shell, name);
                shell.expect_unclipped(target);
                assert_eq!(split, shell.expect_unclipped("Resize sessions column"));
                assert_eq!(writing, shell.expect_unclipped("Note text"), "{name}");
                if name == "Outline" {
                    shell.click("Secrets and clues");
                    capture(shell, "outline-actions");
                    let story = shell.expect_unclipped("Make storyline…");
                    let pin = shell.expect_unclipped("id:outline-pin");
                    let link = shell.expect_unclipped("Insert link at the cursor");
                    let cursor = shell.expect_text("At the cursor".into());
                    let list = shell.expect_unclipped("Session outline");
                    assert!(cursor.bottom() <= link.top());
                    assert_eq!(link.center().y, story.center().y);
                    assert!(link.right() <= story.left() && story.left() - link.right() <= S);
                    assert!(story.bottom() <= list.top() && list.bottom() <= pin.top());
                    assert!(shell.drawn_in(pin).contains("Pin selected section"));
                    assert!(story.right() + S <= pin.left() || story.bottom() <= pin.top());
                    assert!(story.right() < split.left() && pin.right() < split.left());
                }
            }
            let hint = shell.target_starting("Hint for Search the sessions: ");
            let (_, hint) = hint.split_once(": ").unwrap();
            let room = shell
                .expect_unclipped("Search the sessions words")
                .size
                .width;
            let needs = shell.read_window(|window, _| measure::width(window, Type::Body, hint));
            assert!(
                needs <= room,
                "the hint {hint:?} needs {needs:?} but has {room:?}"
            );
            let stage = "Planned";
            let needs = shell.read_window(|window, _| measure::width(window, Type::Small, stage));
            let row = format!("id:session-row-{}", shell.selected_session().unwrap());
            let row = shell.expect_unclipped(&*row);
            let mut texts = shell.texts().into_iter();
            let shown = texts.find(|(line, at)| line == stage && row.contains(&at.center()));
            let shown = shown.expect("the row says where it stands").1.size.width;
            assert!(shown + px(1.) >= needs, "the date leaves room for the word");
            shell.click("Events");
            capture(shell, "events");
            let row = shell.expect_unclipped("Add a scene").center().y;
            for action in ["Add a fight", "Add a group", "Rest", "More to add"] {
                assert_eq!(row, shell.expect_unclipped(action).center().y, "{action}");
            }
            shell.click("Events");
            shell.choose_menu("Left panel view", "Editor");
            capture(shell, "editor");
            let left = shell.expect_unclipped("Left note text");
            let main = shell.expect_unclipped("Note text");
            assert!(left.size.width >= PANEL_MIN_WIDTH);
            if left.bottom() < main.top() {
                assert_eq!(left.size.width, main.size.width);
                shell.expect_no_target("Resize sessions column", "both use the full width");
            } else {
                assert_eq!(left.bottom(), main.bottom(), "one bottom edge");
            }
            shell.expect_unclipped("Markdown in left editor");
            let lower = shell.focus_note_at(original.find("boat").unwrap());
            shell.click("Left note text");
            let upper = shell.read(|root| super::note::left_editor(root).unwrap());
            let bell = original.find("bell").unwrap();
            shell.update(|_, window, cx| upper.set_caret(bell, window, cx));
            shell.press("ctrl-h");
            shell.type_text("Mara");
            capture(shell, "editor-replace");
            shell.expect_unclipped("Replace all");
            shell.expect_words("No matches");
            for action in ["Replace", "Replace all"] {
                assert_eq!(
                    shell.accessible("Button", action)["description"],
                    "Find a match first."
                );
            }
            let stacked = left.bottom() < main.top();
            let upper_now = shell.expect_unclipped("Left note text");
            let lower_now = shell.expect_unclipped("Note text");
            if stacked {
                assert_eq!(upper_now.top(), left.top());
                assert_eq!(lower_now.bottom(), main.bottom());
                assert!(upper_now.size.height > left.size.height);
                assert!(lower_now.size.height < main.size.height);
            } else {
                assert_eq!((main, left), (lower_now, upper_now));
            }
            shell.replace_in("Find", "bell");
            shell.expect_words("1 of 1");
            for (action, hint) in [
                ("Replace", "Replace this match (Enter in the field)"),
                (
                    "Replace all",
                    "Replace every editable match (Ctrl+Alt+Enter)",
                ),
            ] {
                assert_eq!(shell.accessible("Button", action)["description"], hint);
            }
            shell.update_and_notify(|root| root.app.sessions.party_bar = Some(true));
            shell.settle();
            let party = shell.expect_unclipped("party-bar-items");
            shell.expect_unclipped("Hide the party");
            let hit = shell
                .current_match()
                .expect("the bell between the two headings");
            let reading = shell.inspect(|cx| {
                for note in [&upper, &lower] {
                    let area = note.scroll(cx).bounds();
                    let caret = note.caret_bounds(cx).expect("a caret in each editor");
                    assert!(
                        area.top() <= caret.top() && caret.bottom() <= area.bottom(),
                        "{caret:?} in {area:?}"
                    );
                    assert!(area.bottom() <= party.top());
                }
                upper.scroll(cx).bounds()
            });
            assert_eq!(reading.intersect(&hit), hit);
            assert!(
                reading.size.height >= Type::Prose.line_px() * 3.,
                "{reading:?}"
            );
            capture(shell, "editor-match-party");
            shell.update_and_notify(|root| root.app.sessions.party_bar = None);
            shell.press("escape ctrl-a");
            assert_eq!(main, shell.expect_unclipped("Note text"));
            assert_eq!(left, shell.expect_unclipped("Left note text"));
            let reference = automatic.then(|| {
                shell.choose_menu("Left panel view", "Compare");
                let crossing =
                    |shell: &mut Shell| shell.text_bounds(|line| line == CROSSING).unwrap().size;
                let text = crossing(shell);
                let to = gpui::point(previous.left() + PANEL_MIN_WIDTH, split.center().y);
                shell.drag(split.center(), to);
                assert!(text.height < crossing(shell).height, "one line less");
                (previous.size.width, text.width)
            });
            shell.click_through(&["Play session", "Prep"]);
            for name in ["End play", "Return to play", "Record"] {
                shell.expect_unclipped(name);
            }
            // In a low window the left editor of the same note had it last, and gets it back.
            let writes = shell.read_root_window(|root, window, cx| {
                let left = super::note::left_editor(root);
                let mut editors = left.into_iter().chain([page_note_handle(root)]);
                editors.any(|note| note.focused(window, cx))
            });
            assert!(writes, "the DM goes on writing");
            capture(shell, "in-play");
            shell.press("ctrl-z ctrl-z");
            assert_eq!(shell.explicit_play(), None);
            let before = note_words(shell);
            shell.type_text("Q");
            let after = note_words(shell);
            assert_eq!(
                after.replacen('Q', "", 1),
                before,
                "a letter replaces nothing"
            );
            assert_ne!(after, before);
            (draft.size, reference, writing.size, reading.size)
        },
    );
    // The last session beside the form: more of it on each line, and more lines of a long one.
    let [minimum, narrow, compact, desktop, tall, wide] = beside.into_inner()[..] else {
        panic!("one form at each size");
    };
    assert!(minimum.0 < compact.0 && compact.0 < desktop.0);
    assert!(minimum.1 > compact.1 && compact.1 > desktop.1);
    assert!(minimum.2 < narrow.2 && compact.2 < desktop.2 && desktop.2 < tall.2);
    assert!(
        wide.0 - desktop.0 < crate::gui::theme::L,
        "the column ends at 640 px"
    );
    // With the reference and Lookup both open, the draft gains room too.
    let writing = views.map(|view| view.2);
    let reading = views.map(|view| view.3);
    assert!(reading.minimum.height < reading.narrow.height);
    assert!(reading.minimum.width < reading.compact.width);
    assert!(reading.compact.height < reading.desktop.height);
    assert!(reading.desktop.height < reading.tall.height);
    assert!(writing.minimum.width < writing.compact.width);
    assert!(writing.compact.width >= px(400.), "{writing:?}");
    assert!(writing.compact.width < writing.desktop.width);
    assert!(writing.desktop.width < writing.full_4k.width);
    assert!(writing.minimum.height < writing.narrow.height);
    assert!(writing.desktop.height < writing.tall.height);
    let small = [&views.minimum, &views.narrow, &views.compact];
    assert!(small.iter().all(|view| view.1.is_none()));
    let (desktop, wide) = (views.desktop.1.unwrap(), views.full_4k.1.unwrap());
    assert!(wide.0 > desktop.0 && wide.1 > desktop.1);
    assert!(views.desktop.0.width > views.narrow.0.width);
    assert!(views.desktop.0.width > crate::gui::theme::READER_MEASURE + px(100.));
    assert!(views.tall.0.height > views.desktop.0.height);
    assert!(views.full_4k.0.width > views.desktop.0.width);
}

fn resize_notebook(shell: &mut Shell, width: f32) {
    use crate::gui::theme::{L, M};
    let splitter = "Resize sessions column";
    let edge = shell.expect_unclipped(splitter);
    let start = shell.expect_unclipped("Comparison session");
    let by = if width == 1920. { px(96.) } else { -px(96.) };
    let to = gpui::point(edge.center().x + by, edge.center().y);
    shell.drag(edge.center(), to);
    let moved = shell.expect_unclipped(splitter);
    assert_eq!(moved.center().x, to.x);
    let reader = shell.expect_unclipped("Comparison session");
    assert_eq!(reader.size.width, start.size.width + by);
    assert!(moved.right() <= shell.expect_unclipped("Note text").left());
    shell.click_at(moved.center());
    shell.press("right");
    assert_eq!(shell.expect_unclipped(splitter).center().x, to.x + L);
    shell.press("home");
    assert_eq!(shell.expect_unclipped(splitter), edge);
    expect_draft_edge(shell, None);
    // Lookup takes its room from the draft, and gives it back.
    let before = shell.expect_unclipped("Note text");
    shell.press("ctrl-k");
    let after = shell.expect_unclipped("Note text");
    assert_eq!(before.left(), after.left(), "the draft starts in place");
    let divider = shell.expect_unclipped("Resize Lookup column").center();
    let to = gpui::point(divider.x - px(64.), divider.y);
    shell.drag(divider, to);
    let right = |shell: &mut Shell| shell.expect_unclipped("Note text").right();
    assert_eq!(right(shell), after.right() - px(64.));
    shell.press("right");
    assert_eq!(right(shell), to.x + L - M);
    shell.press("home escape");
    assert_eq!(shell.expect_unclipped("Note text"), before);
    shell.settle();
}

/// The comparison finds, scrolls and opens another session. The draft keeps its place.
#[test]
fn notebook_navigation() {
    fn expect_left_picker(shell: &mut Shell) {
        use crate::gui::theme::{S, SCROLL_BAR_WIDTH};
        let picker = crate::gui::kit::probe::layout::menu_bounds().expect("session choices");
        let split = shell.expect_unclipped("Resize sessions column");
        assert!(picker.right() <= split.center().x - S - SCROLL_BAR_WIDTH);
        // The search and the ends of the rows stay inside the frame.
        let search = shell.expect_unclipped("Find a session to compare");
        assert!(search.right() < picker.right(), "{search:?} in {picker:?}");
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
        if width >= 1920. {
            resize_notebook(&mut shell, width);
        }
        shell.click("Note text");
        shell.press("ctrl-shift-p");
        expect_left_picker(&mut shell);
        shell.capture(&format!("session-notebook__compare__{width}x1080"));
        shell.type_text("ivory");
        shell.press("enter");
        shell.expect_words("1 of 1");
        shell.expect_no_target("Replace", "the comparison is read-only");
        shell.press("escape");
        shell.expect_words("An ivory ring.");
        assert!(shell.shows_text("Fog rose.\nMara left."), "one paragraph");
        // The reader keeps its scroll place while the panel folds and while another note shows.
        shell.click("Newer session");
        let line = |shell: &mut Shell| shell.text_bounds(|line| line.contains("Lantern line 1 of"));
        let start = line(&mut shell).unwrap();
        let by = gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-6.)));
        shell.scroll(start.center(), by, gpui::Modifiers::default());
        shell.settle();
        let place = line(&mut shell);
        assert!(place.unwrap().top() < start.top());
        shell.end_of_note();
        let editor = note_handle(&mut shell);
        let caret = shell.inspect(|cx| editor.caret(cx));
        shell.press("ctrl-shift-\\ ctrl-shift-\\");
        assert_eq!(shell.inspect(|cx| editor.caret(cx)), caret);
        assert_eq!(line(&mut shell), place);
        if width == 1440. {
            let saved = std::fs::read(&reeds).unwrap();
            std::fs::write(&reeds, [0xff]).unwrap();
            shell.refresh_sessions();
            shell.press("alt-pageup");
            shell.expect_contains("Splat could not read Session 1: Reeds.");
            std::fs::write(&reeds, saved).unwrap();
            shell.click("Try again");
            shell.expect_words("An ivory ring.");
            // A rename in World changes the link here at once.
            let aryn = shell.world_entry("NPCs/Aryn.md", "npc", "");
            let words = std::fs::read_to_string(&reeds).unwrap() + "\n[[Aryn]] waits.\n";
            std::fs::write(&reeds, words).unwrap();
            shell.refresh_sessions();
            shell.reload_index(Some(aryn));
            shell.expect_words("Aryn waits.");
            shell.click("World");
            shell.open_note(aryn);
            shell.press("f2");
            shell.replace_in("New name", "Arin");
            shell.press("enter");
            shell.click("Session");
            shell.expect_words("Arin waits.");
            shell.click("Note text");
            shell.press("alt-pagedown");
        }
        shell.press("alt-pageup");
        shell.expect_words("An ivory ring.");
        shell.press("alt-pagedown");
        assert_eq!(line(&mut shell), place);
        shell.press("ctrl-shift-p");
        shell.type_text("turnstile");
        shell.press("enter");
        shell.settle();
        let hit = shell
            .text_bounds(|line| line == "The turnstile broke.")
            .unwrap();
        assert!(hit.top() >= shell.expect_unclipped("Comparison session").bottom());
        assert!(hit.bottom() <= shell.expect_unclipped("Find").top());
        shell.click("Next match");
        assert_eq!(shell.selected_session(), draft);
        assert_eq!(note_words(&mut shell), custom);
        let changed = width == 2560.;
        if changed {
            let file = std::fs::read_to_string(&crossing_file).unwrap();
            let newer = file.replace("Repair the", "Check and repair the");
            std::fs::write(&crossing_file, newer).unwrap();
        }
        shell.click("Open compared session");
        assert_eq!(shell.selected_session(), second);
        let opened = note_handle(&mut shell);
        let caret = shell.inspect(|cx| opened.caret(cx));
        let at_hit = caret == crossing.rfind("turnstile").unwrap();
        assert_eq!(at_hit, !changed, "a changed file ends the old place");
        shell.press("ctrl-shift-o");
        shell.expect_unclipped("Find a session");
        shell.capture(&format!("session-notebook__picker__{width}x1080"));
        shell.type_text("ivory ring");
        shell.press("enter");
        assert_eq!(shell.selected_session(), first);
        let editor = note_handle(&mut shell);
        assert_eq!(shell.inspect(|cx| editor.caret(cx)), "An ".len());
        assert_eq!(shell.explicit_play(), second);
        // Quick notes go to the session in play, and leave the prep draft selected.
        shell.click("Timeline");
        shell.press("ctrl-j");
        assert_eq!(shell.selected_session(), second);
        shell.click("Session");
        assert_eq!(shell.selected_session(), first);
        // The form of a new session has the last one beside it, and the keys go to an older one.
        shell.press("ctrl-n");
        shell.expect_words("Remember the bell.");
        shell.press("alt-pageup alt-pageup");
        shell.expect_words("An ivory ring.");
        shell.type_text("Low tide");
        shell.press("escape ctrl-n");
        assert_eq!(shell.session_form().title, "Low tide");
        shell.expect_words("Remember the bell.");
        shell.click("Open compared session");
        assert_eq!(shell.selected_session(), draft);
    }
}

fn conflict(shell: &mut Shell) -> bool {
    shell.read_app(|app| app.sessions.gv_conflict())
}

fn has_words(shell: &mut Shell, words: &str) -> bool {
    shell.has_text(|text| text.contains(words))
}

/// A short difference that fits in the first row even in the smallest window.
fn tide_conflict(shell: &mut Shell) -> (uuid::Uuid, std::path::PathBuf, String) {
    load_note(shell, "Low tide.\n");
    let file = session_file(shell);
    let outside = std::fs::read_to_string(&file)
        .unwrap()
        .replace("Low tide.", "High tide.");
    shell.update_and_notify(|root| {
        root.app.sessions.gv_note_set("Rising tide.\n");
        std::fs::write(&file, &outside).unwrap();
        root.app.sessions.flush();
    });
    assert!(conflict(shell));
    (shell.selected_session().unwrap(), file, outside)
}

fn compare_tides(shell: &mut Shell, id: uuid::Uuid) -> gpui::Size<gpui::Pixels> {
    shell.click("Compare changes");
    shell.settle();
    let view = shell.expect_unclipped("Session note comparison");
    shell.expect_unclipped("Hide comparison");
    assert_eq!(shell.selected_session(), Some(id));
    assert!(note_has_keyboard(shell, false));
    let lines = shell.texts();
    for words in ["Rising tide.", "High tide."] {
        assert!(
            lines
                .iter()
                .any(|(text, at)| text == words && view.contains(&at.center())),
            "{words} in the comparison"
        );
    }
    shell.expect_unclipped("Use disk version");
    shell.expect_unclipped("Overwrite with my draft");
    shell.expect_contains("You can undo either choice.");
    shell.expect_unclipped("Note text").size
}

#[test]
fn compare_while_resume_waits() {
    let name = "session-compare-resume";
    let mut shell = Shell::sized(name, Seed::Campaign, SMALL.0, SMALL.1);
    new_session_on_page(&mut shell, "Harbor");
    shell.click_through(&["Play session", "Prep"]);
    let (id, file, outside) = tide_conflict(&mut shell);
    shell.advance_clock(std::time::Duration::from_secs(2));
    assert!(!shell.idle_until_closed(crate::gui::POLL_EVERY));
    shell.update_app(|app| app.recovery.finish_writes(true));
    let mut shell = shell.restart(name, crate::gui::harness::Exit::Crash);
    shell.click("id:nav-Session");
    assert!(conflict(&mut shell));
    shell.click("Timeline");
    shell.press("ctrl-j");
    shell.expect_unclipped("Resume session");
    shell.expect_no_target("Note text", "Notes is waiting for Resume");
    compare_tides(&mut shell, id);
    shell.expect_unclipped("Resume session");
    assert_eq!(shell.explicit_play(), None);
    assert_eq!(std::fs::read_to_string(file).unwrap(), outside);
    shell.capture_step(name);
    shell.click("Timeline");
    shell.expect_no_target("Hide comparison", "the comparison is on Session");
    shell.expect_unclipped("Compare changes");
}

#[test]
fn compare_from_another_page_opens_the_affected_note() {
    let views = crate::gui::harness::layouts("session-compare-away", Seed::Campaign, |shell| {
        shell.click("Session");
        fixture_session(shell, "Harbor");
        let played = shell.selected_session().unwrap();
        shell.click_through(&["Play session", "Prep"]);
        fixture_session(shell, "Quay");
        shell.choose_menu("Left panel view", "Outline");
        let (id, file, outside) = tide_conflict(shell);
        assert_ne!(played, id);
        shell.click("Timeline");
        assert!(!shell.notes_open());
        let compare = shell.expect_unclipped("Compare changes");
        let copy = shell.expect_unclipped("Copy my draft");
        assert!(compare.bottom() <= copy.top() || compare.right() <= copy.left());
        shell.capture_layout("session-compare-away");
        let size = compare_tides(shell, id);
        assert_eq!(
            shell.read_app(|app| app.sessions.gv_left_panel()),
            (crate::sessions::page::Panel::Outline, true)
        );
        assert_eq!(shell.explicit_play(), Some(played));
        assert_eq!(std::fs::read_to_string(file).unwrap(), outside);
        shell.capture_layout("session-compare-affected");
        let open = shell.expect_unclipped("Open Session 1");
        let why = "Other sessions wait until you choose what to keep.";
        shell.hint_at(open.center(), why);
        shell.click("Open Session 1");
        assert_eq!(shell.selected_session(), Some(id));
        shell.click("Use disk version");
        // This time the button is available. The press itself finds the conflict.
        shell.update_and_notify(|root| {
            root.app.sessions.gv_note_set("Low tide again.");
            root.app.sessions.simulate_disk_change();
        });
        shell.click("Open Session 1");
        assert_eq!(shell.selected_session(), Some(id));
        assert!(shell.read_app(|app| app.sessions.acts.refusal() == Some(why)));
        shell.click("Use disk version");
        shell.click("Open Session 1");
        assert_eq!(shell.selected_session(), Some(played));
        size
    });
    assert!(views.narrow.width < views.desktop.width);
    assert!(views.desktop.height < views.tall.height);
}

/// Both versions stay until the DM chooses, on the page and in the Notes panel.
#[test]
fn a_conflict_keeps_both_versions() {
    for (panel, (width, height)) in [(true, SMALL), (false, (1200., 800.))] {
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
        shell.expect_unclipped("Session note comparison");
        let draft = note_words(&mut shell);
        assert!(draft.ends_with("outside edit. Still writing."));
        shell.click("Copy my draft");
        assert_eq!(shell.clipboard_text().as_deref(), Some(draft.as_str()));
        let owner = selected_label(&mut shell).unwrap();
        // The passage in both versions disappears while the DM compares them.
        let later = std::str::from_utf8(&outside)
            .unwrap()
            .replace("Lantern line 40 of the night watch.", "A different watch.")
            .into_bytes();
        std::fs::write(&path, &later).unwrap();
        shell.click("Use disk version");
        shell.settle();
        shell.expect_contains("The file changed again. Nothing was written.");
        shell.expect_contains("You can undo either choice.");
        shell.expect_note(&draft, "a second sync must not discard the draft");
        assert_eq!(std::fs::read(&path).unwrap(), later);
        shell.expect_unclipped("Session note comparison");
        shell.expect_words("A different watch.");
        shell.capture(&format!(
            "session-conflict__changed-again__{width}x{height}"
        ));
        std::fs::write(&path, &outside).unwrap();
        shell.click("Use disk version");
        shell.settle();
        shell.expect_note(&draft, "the original file also needs a new choice");
        shell.expect_unclipped("Session note comparison");
        shell.click("Use disk version");
        assert!(note_words(&mut shell).contains("Written in Obsidian."));
        assert!(!shell.has_text(|words| words.contains("The file changed again.")));
        assert!(
            note_has_keyboard(&mut shell, panel),
            "the DM goes on writing"
        );
        shell.click(&format!("Undo reload {owner}"));
        shell.expect_note(&draft, "Undo of a reload gives the draft back");
        shell.click("Overwrite with my draft");
        assert!(!conflict(&mut shell));
        assert!(
            note_has_keyboard(&mut shell, panel),
            "the DM goes on writing"
        );
        assert!(std::fs::read_to_string(&path).unwrap().ends_with(&draft));
        shell.click(&format!("Undo overwrite {owner}"));
        shell.press("ctrl-s");
        assert_eq!(std::fs::read(&path).unwrap(), outside);
        shell.expect_note(&draft, "Undo of an overwrite keeps the draft");
        assert!(conflict(&mut shell));
        if panel {
            shell.press("ctrl-j");
            assert!(!shell.notes_open());
            std::fs::write(&path, &later).unwrap();
            shell.click("Use disk version");
            shell.settle();
            shell.expect_unclipped("Session note comparison");
            shell.expect_words("A different watch.");
            shell.expect_contains("The file changed again. Nothing was written.");
            shell.expect_note(&draft, "the closed panel reopens on the same draft");
            assert_eq!(std::fs::read(&path).unwrap(), later);
            shell.capture("session-conflict__panel-reopened__960x640");
        }
        // The file changes again after the DM looked.
        let newer = [&outside[..], b"New departure.\n"].concat();
        std::fs::write(&path, &newer).unwrap();
        shell.click("Overwrite with my draft");
        shell.settle();
        assert_eq!(std::fs::read(&path).unwrap(), newer);
        shell.expect_contains("The file changed again. Nothing was written.");
        shell.expect_note(&draft, "a refused overwrite keeps the draft");
        shell.expect_unclipped("Session note comparison");
        assert!(has_words(&mut shell, "New departure."));
        shell.capture(&format!(
            "session-conflict__overwrite-refused__{width}x{height}"
        ));
        if panel {
            shell.press("ctrl-j");
            shell.expect_no_target("Hide comparison", "Notes is closed");
            shell.click("Compare changes");
            shell.expect_unclipped("Session note comparison");
            assert_eq!(shell.page(), Page::Timeline);
            assert!(note_has_keyboard(&mut shell, true));
            shell.press("ctrl-k");
            shell.click("Compare changes");
            shell.expect_unclipped("Close Lookup");
            shell.expect_unclipped("Session note comparison");
            shell.expect_contains("The file changed again. Nothing was written.");
            assert_eq!(shell.page(), Page::Sessions);
            assert!(note_has_keyboard(&mut shell, false));
            shell.capture("session-conflict__lookup-open__960x640");
        }
    }
}

/// A template's conflict is its own; the note's stays beside it.
#[test]
fn a_template_conflict_is_its_own() {
    let mut shell = Shell::new("template-conflict", Seed::Campaign);
    new_session_on_page(&mut shell, TITLE);
    shell.click_through(&["id:session-actions-button", "Templates"]);
    new_template(&mut shell);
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
    shell.expect_contains("You can undo either choice.");
    // A narrow page can show the list alone. The comparison opens the template there.
    shell.click_through(&["Hide comparison", "Lookup"]);
    shell.resize(960., 640.);
    shell.click("All templates");
    shell.expect_no_target("Template text", "the list is alone");
    shell.click("Compare changes");
    shell.expect_unclipped("Template comparison");
    shell.click("All templates");
    shell.expect_no_target("Hide comparison", "the editor is behind the list");
    shell.click("Compare changes");
    shell.expect_unclipped("Template comparison");
    shell.update_app(|app| app.lookup.close());
    shell.resize(1200., 800.);
    shell.click("Copy my draft");
    assert!(shell.clipboard_text().unwrap().ends_with("The road forks."));
    let draft = shell.clipboard_text().unwrap();
    let mut disk = std::fs::read_to_string(&file).unwrap();
    let words = |app: &crate::Splat| app.sessions.editor_draft(true).unwrap().body.to_string();
    disk.push_str("\nMoor by the gate.");
    std::fs::write(&file, &disk).unwrap();
    shell.click("Use disk version");
    shell.settle();
    shell.expect_unclipped("Template comparison");
    shell.expect_contains("The file changed again. Nothing was written.");
    shell.expect_contains("Moor by the gate.");
    assert_eq!(shell.read_app(words), draft);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), disk);
    shell.capture("template-conflict__changed-again__1200x800");
    for narrow in [false, true] {
        shell.click("Use disk version");
        assert!(!shell.has_text(|words| words.contains("The file changed again.")));
        if narrow {
            shell.click("Lookup");
            shell.resize(960., 640.);
            shell.click("All templates");
            disk.push_str("\nReturn after dark.");
            std::fs::write(&file, &disk).unwrap();
        }
        shell.click("id:template-row-Journey");
        shell.settle();
        shell.expect_unclipped("Undo reload Journey");
        assert_eq!(shell.read_app(words), disk);
        if !narrow {
            let [normal, small, narrow_tall, wide, tall, full] = [
                crate::gui::WINDOW_SIZE,
                SMALL,
                (960., 1080.),
                (1920., 1080.),
                (1920., 2160.),
                (3840., 2160.),
            ]
            .map(|(width, height)| {
                shell.resize(width, height);
                let split = shell.expect_unclipped("Resize templates column");
                let result = shell.expect_unclipped("Window results");
                assert!(
                    result.left() >= split.right(),
                    "{result:?} crosses {split:?}"
                );
                shell.expect_unclipped("Undo reload Journey");
                shell.capture_layout("template-reload-result");
                result
            });
            // A wider editor saves a line. A taller one leaves more text above the result.
            assert!(normal.size.height < small.size.height);
            assert!(wide.size.height < narrow_tall.size.height);
            assert!(wide.top() > normal.top() && tall.top() > wide.top());
            assert_eq!(full.size, tall.size);
            shell.resize(1200., 800.);
        }
        let size = if narrow { "960x640" } else { "1200x800" };
        shell.capture(&format!("template-conflict__reselected__{size}"));
        shell.click("Undo reload Journey");
        shell.settle();
        assert_eq!(shell.read_app(words), draft);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), disk);
        if narrow {
            disk = format!("The river rises.\n{disk}");
            std::fs::write(&file, &disk).unwrap();
            shell.click("Overwrite with my draft");
            shell.settle();
            shell.expect_unclipped("Template comparison");
            shell.expect_contains("The river rises.");
            shell.expect_contains("The file changed again. Nothing was written.");
            assert_eq!(shell.read_app(words), draft);
            assert_eq!(std::fs::read_to_string(&file).unwrap(), disk);
            shell.capture("template-conflict__overwrite-refused__960x640");
            shell.update_app(|app| app.lookup.close());
            shell.resize(1200., 800.);
        }
    }
    shell.click("Use disk version");
    assert!(shell.read_app(|app| {
        app.sessions.gv_conflict() && app.sessions.gv_conflict_texts(true).is_none()
    }));
    shell.type_text("Go on. ");
    assert!(shell.read_app(words).contains("Go on. "));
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
    shell.click_through(&["id:session-actions-button", "Templates"]);
    new_template(&mut shell);
    shell.type_text("Journey");
    shell.press("ctrl-s");
    let template = shell.read_app(|app| app.sessions.editor_draft(true).unwrap().path.clone());
    shell.click("Template text");
    shell.press("ctrl-end");
    shell.type_text("A future journey.");
    set_note(&mut shell, "The party arrived.");
    shell.update_app(|app| app.sessions.gv_fail_note_writes(Some(28)));
    let closes = shell.update(|root, window, cx| {
        splat_content_ui::note_draft::FAILING_WRITES.set(Some(28));
        let closes = root.should_close(window, cx);
        splat_content_ui::note_draft::FAILING_WRITES.set(None);
        closes
    });
    assert!(!closes);
    assert!(shell.has_text(|text| text.starts_with("Disk is full.")));
    shell.expect_unclipped("Template “Journey” is not saved.");
    shell.expect_unclipped("Notes in “Session 1: Ash on the Road” are not saved.");
    shell.capture("session-close__01-retry__1200x800");
    let read = |path: &std::path::Path| std::fs::read_to_string(path).unwrap();
    shell.click("Save and close");
    assert!(read(&template).ends_with("A future journey."));
    assert!(!read(&note).contains("The party arrived."));
    shell.click("id:close-stay");
    shell.expect_unclipped("Note text");
    shell.press("ctrl-q");
    shell.update_app(|app| app.sessions.gv_fail_note_writes(None));
    assert!(shell.click_to_close("Save and close"));
    assert!(read(&note).contains("The party arrived."));
}

/// A form creates and edits a session. Escape, a discard and a close keep its words.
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
    shell.expect_words("Enter a date such as 3 January or 2027-01-03.");
    shell.replace_in("Date", "today");
    shell.expect_words("Thursday 1 January 2026");
    assert_eq!(shell.session_form().date, "today", "the words stay");
    let template = shell.expect_unclipped("Session template");
    shell.replace_in("Date", "20 december");
    shell.expect_words("Sunday 20 December 2026");
    shell.replace_in("Date", "march 1 2024");
    shell.expect_words("Friday 1 March 2024");
    assert_eq!(shell.expect_unclipped("Session template"), template);
    shell.press("down");
    assert_eq!(shell.session_form().date, "2024-02-29");
    shell.press("ctrl-z");
    assert_eq!(
        shell.session_form().date,
        "march 1 2024",
        "a step is an edit"
    );
    shell.press("ctrl-shift-z");
    assert_eq!(shell.session_form().date, "2024-02-29");
    shell.capture("session-notes__02-session-form__1200x800");
    shell.press("escape");
    shell.click("Continue session draft");
    assert_eq!(shell.session_form().title, TITLE, "Escape keeps the form");
    shell.press("ctrl-s");
    let template = note_words(&mut shell);
    shell.type_text("Find Mara");
    let plan = "## Plan for tonight\n\n";
    let typed = template.replace(plan, &format!("{plan}Find Mara\n\n"));
    shell.expect_note(&typed, "the first words go into the plan");
    shell.undo_to_note(&template, "one step");
    shell.click("Events");
    let menu = "id:session-actions-button";
    for item in ["Rename…", "New session…"] {
        shell.click_through(&[menu, item]);
        shell.press("escape");
        shell.expect_focus(menu);
    }
    shell.click("Edit date");
    shell.press("escape");
    shell.expect_focus("Edit date");
    shell.click_through(&[menu, "Rename…"]);
    shell.replace_in("Session title", "The Crossing");
    shell.replace_in("Number", "7");
    shell.replace_in("Date", "2024-03-01");
    shell.press("enter");
    shell.expect_focus(menu);
    let label = "Session 7: The Crossing";
    assert_eq!(selected_label(&mut shell).as_deref(), Some(label));
    let path = session_file(&mut shell);
    let first = format!("Session 1: {TITLE}");
    let renamed = format!("Renamed “{first}” to “{label}”.");
    shell.expect_words(&format!("{renamed} Changed the date to 2024-03-01."));
    shell.capture("session-notes__03-renamed__1200x800");
    let expect = |shell: &mut Shell, name: &str| {
        assert_eq!(selected_label(shell).as_deref(), Some(name));
        let file = std::fs::read_to_string(&path).unwrap();
        for words in [&*format!("\n# {name}\n"), "Fog on the pass."] {
            assert!(file.contains(words), "{words}: {file}");
        }
    };
    // The Undo comes before the save of the words that the DM typed a moment ago.
    shell.click("Note text");
    shell.press("ctrl-end");
    shell.type_text("Fog on the pass.");
    shell.click(&format!("Undo rename {label}"));
    expect(&mut shell, &first);
    shell.click(menu);
    shell.press("escape");
    for (key, name) in [
        ("ctrl-shift-z", label),
        ("ctrl-z", &*first),
        ("ctrl-shift-z", label),
    ] {
        shell.press(key);
        expect(&mut shell, name);
    }
    let note = shell.expect_unclipped("Note text");
    shell.replace_in("Edit date", "wrong");
    shell.expect_words("Enter a date such as 3 January or 2027-01-03.");
    assert_eq!(
        shell.expect_unclipped("Note text"),
        note,
        "it moves nothing"
    );
    shell.press("ctrl-s");
    let undo = format!("Undo discard of details for {label}");
    // To open the form and close it unchanged is no edit: the words still come back.
    for (leave, close) in [("Cancel", true), ("escape", false)] {
        shell.replace_in("Session title", "Mountain pass");
        shell.replace_in("Number", "x9");
        match leave {
            "Cancel" => shell.click(leave),
            _ => shell.press(leave),
        }
        assert!(shell.read_app(|app| app.sessions.form.is_none()));
        shell.click("Edit date");
        assert_eq!(shell.session_form().title, "The Crossing", "{leave}");
        if close {
            shell.press("escape");
        }
        shell.click(&undo);
        let restored = shell.session_form();
        let restored = [restored.title, restored.number, restored.date];
        assert_eq!(restored, ["Mountain pass", "x9", "wrong"], "{leave}");
    }
    shell.replace_in("Session title", "The Crossing");
    shell.replace_in("Number", "7");
    shell.press("ctrl-q");
    assert!(!shell.has_target("Save and close"), "the date is not valid");
    shell.press("escape");
    shell.click_through(&["Cancel", "Edit date"]);
    shell.expect_unclipped(&*undo);
    shell.replace_in("Date", "4 march");
    shell.expect_no_target(&undo, "another edit of the form");
    shell.expect_words("Wednesday 4 March 2026");
    shell.press("ctrl-q");
    let read = || std::fs::read_to_string(&path).unwrap();
    let before = read();
    let outside = before.replace("The Crossing", "The Spire");
    std::fs::write(&path, &outside).unwrap();
    shell.click("Save and close");
    assert_eq!(read(), outside);
    assert_eq!(shell.session_form().date, "4 march", "the words stay");
    shell.expect_unclipped("id:close-stay");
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
    let mill = shell.selected_session();
    new_session(&mut shell, "Ford");
    let ford = shell.selected_session();
    let ford_file = session_file(&mut shell);
    let original = shell.session_named("Mill").unwrap();
    let date = "2026-04-10";
    shell.open_session(mill);
    shell.replace_in("Edit date", date);
    shell.click("Cancel");
    shell.open_session(ford);
    shell.end_of_note();
    shell.type_text("Follow the river.");
    shell.click("id:session-actions-button");
    shell.press("escape");
    shell.press("ctrl-z");
    assert_eq!(shell.selected_session(), ford, "the first press asks");
    shell.press("ctrl-z");
    assert_eq!(shell.selected_session(), mill, "Undo opens the owner");
    shell.expect_no_target("Session template", "Details edits the existing session");
    shell.expect_focus("Session title");
    assert_eq!(shell.session_form().date, date);
    shell.press("escape");
    shell.click("Edit date");
    assert_eq!(
        shell.session_form().date,
        original.date,
        "Escape cancels Details"
    );
    shell.press("escape");
    shell.click("Undo discard of details for Session 1: Mill");
    shell.click("Save session");
    assert_eq!(shell.session_named("Mill").unwrap().date, date);
    assert!(
        std::fs::read_to_string(&ford_file)
            .unwrap()
            .ends_with("Follow the river.")
    );
    // Another session takes the page, and the form of Mill keeps its words.
    shell.open_session(mill);
    shell.click("Edit date");
    shell.replace_in("Date", "2026-05-01");
    shell.open_session(ford);
    shell.press("ctrl-n");
    shell.type_text("Tower");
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
    shell.open_draft("Session 1: Mill · Details · Session");
    assert_eq!(form(&mut shell), ("Mill".into(), "2026-05-01".into()));
    shell.open_draft("Towers · Session");
    assert_eq!(form(&mut shell).0, "Towers");

    // Sync removes the note while its details are open. Escape keeps the draft.
    shell.open_draft("Session 1: Mill · Details · Session");
    std::fs::remove_file(original.path).unwrap();
    shell.update_and_notify(|root| root.app.sessions.check_files());
    assert!(shell.session_named("Mill").is_none());
    shell.click("Date");
    shell.press("escape");
    assert!(shell.read_app(|app| app.sessions.form.is_none()));
    shell.open_draft("Session 1: Mill · Details · Session");
    assert_eq!(shell.session_form().owner(), mill);
    assert_eq!(shell.session_form().date, "2026-05-01");
}

fn choose_session_folder(shell: &mut Shell, folder: &str) {
    shell.update_app(|app| {
        app.sessions.set_folder_text(folder);
        app.sessions
            .folder_act(&app.timeline, crate::sessions::page::FolderAct::Save);
    });
}

fn expect_folder_warning(
    shell: &mut Shell,
    folder: &std::path::Path,
) -> (String, gpui::Bounds<gpui::Pixels>) {
    let warning = shell.target_starting("Splat cannot find the session folder ");
    assert!(warning.contains(folder.to_str().unwrap()));
    shell.expect_words(&warning);
    let text = shell.expect_unclipped(&warning);
    assert!(text.right() + crate::gui::theme::M <= shell.size().width);
    (warning, text)
}

#[test]
fn a_synced_campaign_claims_the_sessions_parent() {
    let mut shell = Shell::sized("session-folder-owner", Seed::Campaign, SMALL.0, SMALL.1);
    choose_session_folder(&mut shell, "Archive/Evenings");
    new_session_on_page(&mut shell, TITLE);
    let note = shell.session_named(TITLE).unwrap();
    let campaign = shell.campaign();
    assert!(
        note.path
            .starts_with(campaign.path.join("Archive/Evenings"))
    );
    let manifest = campaign.path.join("Archive/Campaign.md");
    std::fs::write(
        &manifest,
        crate::library::note_text("Other", "campaign", Some("other")),
    )
    .unwrap();
    shell.update_and_notify(|root| root.app.sessions.check_files());
    assert!(shell.session_named(TITLE).is_none());
    let reason = "Archive/Evenings belongs to another campaign.";
    shell.expect_contains(reason);
    shell.expect_contains("No session notes found");
    shell.expect_unclipped("Edit session folder");
    shell.capture("session-folder-owner__claimed__960x640");
    shell.expect_no_target(
        "New session",
        "the whole destination belongs to another campaign",
    );
    shell.press("ctrl-n");
    shell.expect_no_target("Create session", "the keyboard checks the same folder");
    shell.click("DM screen");
    shell.press("ctrl-n");
    shell.expect_unclipped("Edit session folder");
    shell.expect_no_target(
        "Create session",
        "start outside Session also checks the destination",
    );
    shell.refresh_sessions();
    shell.expect_contains(reason);
    std::fs::remove_file(&manifest).unwrap();
    shell.refresh_sessions();
    assert_eq!(shell.session_named(TITLE), Some(note));
    assert!(!shell.has_text(|words| words.contains(reason)));
    shell.press("ctrl-n");
    shell.expect_unclipped("Create session");
    shell.type_text("Still mine");
    std::fs::write(
        &manifest,
        crate::library::note_text("Other", "campaign", Some("other")),
    )
    .unwrap();
    shell.refresh_sessions();
    shell.expect_contains(reason);
    shell.press("enter");
    assert_eq!(shell.session_form().title, "Still mine");
    assert!(shell.read_app(|app| app.sessions.form_ready(None).is_err()));
    shell.press("escape ctrl-n");
    assert_eq!(shell.session_form().title, "Still mine");
    std::fs::remove_file(manifest).unwrap();
    shell.refresh_sessions();
    assert!(shell.read_app(|app| app.sessions.form_ready(None).is_ok()));
}

/// A separate folder changes hands before the first save sees the missing note.
#[test]
fn a_synced_campaign_claims_a_missing_notes_folder() {
    let mut shell = Shell::sized("session-external-owner", Seed::Campaign, SMALL.0, SMALL.1);
    let outside = shell.campaign().path.with_file_name("North Coast");
    choose_session_folder(&mut shell, outside.to_str().unwrap());
    // A wrapped title keeps the last line below the fold even with one warning.
    let title = "Ash on the Road from the Northern Watch to the Last Bridge over the River of Glass and the Western Pass";
    new_session_on_page(&mut shell, title);
    let note = shell.session_named(title).unwrap();
    let manifest = outside.join("Campaign.md");
    let theirs = crate::library::note_text("Other", "campaign", Some("other"));
    shell.end_of_note();
    std::fs::remove_file(&note.path).unwrap();
    std::fs::write(&manifest, &theirs).unwrap();
    shell.type_then_press_unsettled("Beyond the pass.", "ctrl-s");
    shell.update_and_notify(|root| root.app.sessions.check_files());
    shell.capture("session-external-owner__first-save__960x640");
    let editor = note_handle(&mut shell);
    let caret = shell
        .inspect(|cx| editor.caret_bounds(cx))
        .expect("the typed line");
    let frame = shell.expect_bounds("Note text", "the note’s frame");
    assert!(
        caret.top() >= frame.top() && caret.bottom() <= frame.bottom(),
        "the first save keeps the typed line in view: {caret:?} in {frame:?}"
    );
    let once = |shell: &mut Shell, words: &str| {
        let count: usize = shell
            .visible_words()
            .map(|line| line.matches(words).count())
            .sum();
        assert_eq!(count, 1, "show {words} once");
    };
    once(&mut shell, "Campaign.md belongs to another campaign.");
    let mine = note_words(&mut shell);
    assert!(mine.ends_with("Beyond the pass."));
    shell.expect_unclipped("Discard");
    assert!(shell.has_text(
        |words| words.contains("North Coast") && words.contains("belongs to another campaign")
    ));
    shell.click("Discard");
    shell.click_starting("Undo discard of ");
    shell.expect_note(&mine, "the first check saw the replacement");
    assert!(!note.path.exists());
    assert_eq!(std::fs::read_to_string(&manifest).unwrap(), theirs);
    let claim = |shell: &mut Shell| {
        std::fs::write(&manifest, &theirs).unwrap();
        shell.update_and_notify(|root| root.app.sessions.check_files());
        shell.expect_contains("North Coast: Campaign.md belongs to another campaign.");
    };
    let repair = |shell: &mut Shell| {
        std::fs::remove_file(&manifest).unwrap();
        shell.update_and_notify(|root| root.app.sessions.check_files());
        assert!(!shell.has_text(|words| words.contains("belongs to another campaign")));
    };
    repair(&mut shell);
    // The whole Session folder goes away while the note is missing.
    std::fs::remove_dir_all(&outside).unwrap();
    shell.click("Save my draft as a new file");
    let gone = "Session folder is gone.";
    shell.expect_contains(gone);
    shell.update_and_notify(|root| root.app.sessions.check_files());
    shell.expect_contains(gone);
    shell.capture("session-external-owner__gone__960x640");
    once(&mut shell, "Restore");
    shell.expect_contains("Saving a new file creates a new session");
    expect_folder_warning(&mut shell, &outside);
    shell.expect_no_target("Edit session folder", "the draft locks the folder");
    shell.expect_unclipped("View session folder settings");
    assert!(shell.read_app(|app| app.campaign_lock(true).is_some()));
    shell.click("Discard");
    shell.expect_no_target("Save these words as a new file", "the folder is missing");
    shell.expect_no_target("Discard", "the decision is complete");
    assert_eq!(shell.read_app(|app| app.campaign_lock(true)), None);
    shell.expect_unclipped("Edit session folder");
    shell.click_starting("Undo discard of ");
    shell.expect_note(&mine, "Undo restores the original draft while offline");
    assert!(shell.read_app(|app| app.campaign_lock(true).is_some()));
    assert!(!outside.exists());
    std::fs::create_dir(&outside).unwrap();
    shell.update_and_notify(|root| root.app.sessions.check_files());
    shell.capture("session-external-owner__back__960x640");
    assert!(!shell.has_text(|words| words.contains(gone)));
    shell.expect_note(&mine, "the folder came back without the note");
    let file = note.path.file_name().unwrap().to_string_lossy();
    shell.expect_contains(&format!("creates a new session at “{file}”"));
    shell.expect_unclipped("Save my draft as a new file");
    shell.expect_unclipped("Discard");
    assert!(!note.path.exists());
    // This time sync brings the folder back under another campaign.
    std::fs::remove_dir(&outside).unwrap();
    shell.click("Save my draft as a new file");
    shell.expect_contains(gone);
    std::fs::create_dir(&outside).unwrap();
    claim(&mut shell);
    shell.capture("session-external-owner__returned-claimed__960x640");
    once(&mut shell, "Campaign.md belongs to another campaign.");
    shell.expect_contains(&format!("creates a new session at “{file}”"));
    let save = shell.expect_unclipped("Save my draft as a new file");
    shell.hint_at(save.center(), "Cannot save a new file.");
    shell.expect_contains(&format!("{file}: Campaign.md belongs to another campaign."));
    assert!(!shell.has_text(|words| words.contains(gone)));
    shell.expect_note(&mine, "the folder came back under another campaign");
    let save = shell.expect_unclipped("Save my draft as a new file");
    shell.expect_unclipped("Copy my draft");
    shell.expect_unclipped("Discard");
    shell.hint_at(save.center(), "Cannot save a new file.");
    shell.click("Copy my draft");
    shell.expect_clipboard(&mine, "keep a copy while another campaign owns the folder");
    assert!(!note.path.exists());
    assert_eq!(std::fs::read_to_string(&manifest).unwrap(), theirs);
    // The DM moves the other campaign aside. Both the draft and the list must
    // stop naming that owner, even before another save.
    let aside = outside.with_file_name("Other campaign");
    let move_aside = |shell: &mut Shell| {
        std::fs::rename(&outside, &aside).unwrap();
        shell.update_and_notify(|root| root.app.sessions.check_files());
        expect_folder_warning(shell, &outside);
        assert!(
            shell.read_app(|app| app.sessions.unlisted_folders().is_empty()),
            "only the last scan said the folder belonged to another campaign"
        );
        assert!(
            !shell.has_text(|words| words.contains("belongs to another campaign")),
            "the other folder has been moved aside"
        );
        shell.expect_unclipped("Save my draft as a new file");
        shell.expect_unclipped("Discard");
        shell.expect_note(&mine, "a missing folder keeps the words");
        assert!(!outside.exists());
    };
    move_aside(&mut shell);
    shell.expect_contains(&format!("{file}: Splat cannot find North Coast."));
    shell.capture("session-external-owner__moved-aside__960x640");
    std::fs::rename(&aside, &outside).unwrap();
    shell.update_and_notify(|root| root.app.sessions.check_files());
    shell.expect_contains("North Coast: Campaign.md belongs to another campaign.");
    let save = shell.expect_unclipped("Save my draft as a new file");
    shell.hint_at(save.center(), "Cannot save a new file.");
    shell.expect_contains(&format!("{file}: Campaign.md belongs to another campaign."));
    shell.click("Note text");
    repair(&mut shell);
    assert!(!shell.has_text(|words| words.contains(gone)));
    shell.expect_note(&mine, "the campaign folder was repaired");
    assert!(!note.path.exists());
    // A poll clears a repaired folder warning, but cannot confirm a failed write.
    shell.update_app(|app| app.sessions.gv_fail_note_writes(Some(28)));
    shell.click("Save my draft as a new file");
    shell.update_app(|app| app.sessions.gv_fail_note_writes(None));
    shell.update_and_notify(|root| root.app.sessions.check_files());
    shell.expect_contains("Disk is full.");
    claim(&mut shell);
    shell.expect_contains("Disk is full.");
    move_aside(&mut shell);
    shell.expect_contains("Disk is full.");
    shell.capture("session-external-owner__write-failed__960x640");
    std::fs::rename(&aside, &outside).unwrap();
    repair(&mut shell);
    shell.expect_contains("Disk is full.");
    assert!(!note.path.exists());
    shell.click("Save my draft as a new file");
    assert_ne!(shell.session_named(title).unwrap().id, note.id);
    assert!(
        std::fs::read_to_string(&note.path)
            .unwrap()
            .ends_with(&mine)
    );
}

#[test]
fn a_session_folder_can_move_while_typing() {
    use std::fs;
    let views = crate::gui::harness::layouts("session-offline", Seed::Campaign, |shell| {
        let folder = shell.campaign().path.with_file_name("North Coast");
        let away = folder.with_file_name("Away");
        choose_session_folder(shell, folder.to_str().unwrap());
        shell.click("Session");
        fixture_session(shell, TITLE);
        let file = session_file(shell);
        let id = shell.selected_session().unwrap();
        let moved = away.join(file.file_name().unwrap());
        let before = fs::read_to_string(&file).unwrap();
        let mut mine = note_words(shell);
        shell.end_of_note();
        fs::rename(&folder, &away).unwrap();
        for letter in "Meet on the pier.".chars() {
            shell.type_text(&letter.to_string());
            mine.push(letter);
            shell.expect_note(&mine, "each letter reaches the same draft");
            assert!(note_has_keyboard(shell, false), "after {letter}");
        }
        shell.press("ctrl-s");
        shell.update_and_notify(|root| root.app.sessions.check_files());
        shell.settle();
        expect_folder_warning(shell, &folder);
        shell.expect_words(&format!("Session 1: {TITLE}"));
        assert!(shell.read_app(|app| app.campaign_lock(false).is_some()));
        shell.expect_no_target("Edit session folder", "the destination is locked");
        shell.expect_no_target("Save my draft as a new file", "the whole folder moved");
        shell.expect_unclipped("Try to save again");
        shell.expect_unclipped("Copy my draft");
        assert!(!folder.exists());
        assert_eq!(fs::read_to_string(&moved).unwrap(), before);
        shell.capture_layout("session-offline");
        let editor = shell.expect_unclipped("Note text");
        shell.click("Copy my draft");
        assert_eq!(shell.clipboard_text().as_deref(), Some(mine.as_str()));
        shell.click("Try to save again");
        assert!(!folder.exists());
        shell.type_text(" At noon.");
        mine.push_str(" At noon.");
        shell.expect_note(&mine, "a failed retry returns the caret");
        fs::rename(&away, &folder).unwrap();
        shell.click("Try to save again");
        shell.settle();
        shell.expect_no_target("Try to save again", "the note is saved");
        assert_eq!(shell.selected_session(), Some(id));
        assert!(fs::read_to_string(&file).unwrap().ends_with(&mine));

        // The other editor keeps its own caret. This time the file comes back changed.
        shell.choose_menu("Left panel view", "Editor");
        shell.click("Left note text");
        shell.press("ctrl-end");
        fs::rename(&folder, &away).unwrap();
        shell.update_and_notify(|root| root.app.sessions.check_files());
        shell.type_text(" Bring a lantern.");
        mine.push_str(" Bring a lantern.");
        shell.press("ctrl-s");
        shell.expect_note(&mine, "a poll before the first key keeps the left editor");
        shell.capture_layout("session-offline-pair");
        let left = shell.expect_unclipped("Left note text");
        let right = shell.expect_unclipped("Note text");
        assert!(!left.intersects(&right));
        let outside = format!("{before}The boat left early.");
        fs::write(&moved, &outside).unwrap();
        fs::rename(&away, &folder).unwrap();
        shell.press("ctrl-s");
        shell.settle();
        assert!(conflict(shell));
        assert_eq!(fs::read_to_string(&file).unwrap(), outside);
        shell.expect_note(&mine, "a changed file keeps both versions");
        (editor.size, right.size)
    });
    for sizes in [views.map(|v| v.0), views.map(|v| v.1)] {
        assert!(sizes.minimum.height < sizes.narrow.height);
        assert!(sizes.narrow.width < sizes.desktop.width);
        assert!(sizes.desktop.height < sizes.tall.height);
    }
}

#[test]
fn reconnect_a_folder_with_open_and_parked_session_forms() {
    use std::fs;
    let views = crate::gui::harness::layouts("session-offline-forms", Seed::Campaign, |shell| {
        let folder = shell
            .campaign()
            .path
            .with_file_name("NorthCoast".repeat(16));
        let away = folder.with_file_name("Moved");
        choose_session_folder(shell, folder.to_str().unwrap());
        shell.click("Session");
        fixture_session(shell, "Mill");
        let mill = shell.selected_session();
        let file = session_file(shell);
        let before = fs::read(&file).unwrap();
        shell.replace_in("Edit date", "2026-06-07");
        shell.open_session(None);
        shell.press("ctrl-n");
        shell.fixture_text("Watchtower");
        shell.update_and_notify(|root| root.checkpoint());
        fs::rename(&folder, &away).unwrap();
        shell.update_and_notify(|root| root.app.sessions.check_files());
        shell.expect_unclipped("Session title");
        let (_, warning) = expect_folder_warning(shell, &folder);
        shell.capture_layout("session-offline-new");
        shell.click("Session title");
        shell.press("enter");
        assert_eq!(shell.session_form().title, "Watchtower");
        shell.open_draft("Session 1: Mill · Details · Session");
        shell.expect_unclipped("Date");
        shell.expect_no_target("Session template", "this is a saved session");
        shell.capture_layout("session-offline-details");
        shell.click("Date");
        shell.press("enter");
        assert_eq!(shell.session_form().date, "2026-06-07");
        shell.open_draft("Watchtower · Session");
        assert_eq!(shell.session_form().title, "Watchtower");
        assert!(!folder.exists(), "neither Enter recreated the old folder");
        let moved = away.join(file.file_name().unwrap());
        assert_eq!(fs::read(&moved).unwrap(), before);
        shell.click("Edit session folder");
        shell.replace_in("id:session_folder", away.to_str().unwrap());
        shell.press("ctrl-s");
        assert!(shell.read_app(|app| app.sessions.note_folder() == Some(away.as_path())));
        shell.click("Session");
        assert_eq!(shell.session_form().title, "Watchtower");
        assert!(shell.session_named("Watchtower").is_none());
        shell.open_draft("Session 1: Mill · Details · Session");
        assert_eq!(shell.selected_session(), mill);
        assert_eq!(shell.session_form().date, "2026-06-07");
        assert_eq!(fs::read(&moved).unwrap(), before);
        shell.click("Save session");
        assert_eq!(shell.session_named("Mill").unwrap().date, "2026-06-07");
        shell.open_draft("Watchtower · Session");
        shell.click("Create session");
        assert!(
            shell
                .session_named("Watchtower")
                .unwrap()
                .path
                .starts_with(&away)
        );
        warning.size
    });
    assert!(views.desktop.width > views.narrow.width);
    assert!(views.desktop.height < views.narrow.height);
}

#[test]
fn session_folder_warning_layout() {
    let views = crate::gui::harness::layouts("session-folder-warning", Seed::Campaign, |shell| {
        // One folder name wider than a line, with no spaces to break at.
        let name = "NorthCoast".repeat(19);
        let outside = shell.campaign().path.with_file_name(name);
        choose_session_folder(shell, outside.to_str().unwrap());
        shell.click("Session");
        fixture_session(shell, TITLE);
        shell.end_of_note();
        std::fs::remove_file(session_file(shell)).unwrap();
        shell.type_then_press_unsettled("Beyond the pass.", "ctrl-s");
        shell.update_and_notify(|root| root.app.sessions.check_files());
        std::fs::remove_dir_all(&outside).unwrap();
        shell.click("Save my draft as a new file");
        shell.update_and_notify(|root| root.app.sessions.check_files());
        shell.capture_layout("session-folder-warning");
        let (warning, text) = expect_folder_warning(shell, &outside);
        shell.expect_no_target("Edit session folder", "the draft locks the folder");
        let edit = shell.expect_unclipped("View session folder settings");
        let save = shell.expect_unclipped("Save my draft as a new file");
        shell.expect_unclipped("Copy my draft");
        shell.expect_unclipped("Discard");
        assert!(text.bottom() <= edit.top() && edit.bottom() < save.top());
        shell.click("View session folder settings");
        shell.expect_contains("Resolve the file that is not saved to change campaigns.");
        shell.expect_unclipped("Session folder");
        // The form scrolls. Bring the last line into view too.
        let middle = shell.scroll_into_view(&warning);
        let (words, view) = Query::from(&warning).control();
        if words.bottom() > view.bottom() {
            let down = gpui::ScrollDelta::Lines(gpui::point(0., -6.));
            shell.scroll(middle, down, Default::default());
        }
        shell.expect_unclipped(&warning);
        shell.expect_words(&warning);
        shell.capture_layout("session-folder-link");
        shell.click("Session");
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(
            outside.join("Campaign.md"),
            crate::library::note_text("Other", "campaign", Some("other")),
        )
        .unwrap();
        shell.update_and_notify(|root| root.app.sessions.check_files());
        shell.expect_unclipped("Copy my draft");
        shell.expect_unclipped("Save my draft as a new file");
        shell.expect_unclipped("Discard");
        shell.expect_contains("creates a new session at");
        shell.capture_layout("session-folder-claimed");
        shell.click("Discard");
        shell.open_session(None);
        shell.expect_unclipped("Edit session folder");
        shell.expect_no_target(
            "New session",
            "repair this destination before creating a note",
        );
        shell.capture_layout("session-folder-repair");
        (text.size, save.top() - edit.bottom())
    });
    let words = views.map(|(size, _)| *size);
    assert!(words.desktop.width > words.narrow.width, "{views:?}");
    assert!(words.desktop.height < words.narrow.height, "{views:?}");
    let room = views.map(|(_, gap)| *gap);
    assert!(room.tall > room.desktop, "{views:?}");
}

#[test]
fn a_missing_session_keeps_discard_when_sync_replaces_its_folder() {
    use std::{fs, time::Duration};
    let mut shell = Shell::sized("session-missing-discard", Seed::Campaign, 1200., 800.);
    new_session_on_page(&mut shell, "Wind beacon");
    let note = shell.session_named("Wind beacon").unwrap();
    new_session_today(&mut shell, "Harbor");
    let other = shell.session_named("Harbor").unwrap();
    let folder = note.path.parent().unwrap().join("South");
    let file = folder.join(note.path.file_name().unwrap());
    fs::create_dir(&folder).unwrap();
    fs::rename(&note.path, &file).unwrap();
    shell.refresh_sessions();
    shell.open_session(Some(note.id));
    assert_eq!(session_file(&mut shell), file);
    let saved = fs::read(&file).unwrap();
    shell.end_of_note();
    shell.insert_text("Reeds above the stern.");
    let mine = note_words(&mut shell);
    assert!(mine.ends_with("Reeds above the stern."));

    // The idle save falls between the old folder going and the new one arriving.
    let away = folder.with_file_name(".outgoing");
    fs::rename(&folder, &away).unwrap();
    shell.advance_clock(Duration::from_secs(3));
    shell.update_and_notify(|root| root.app.sessions.save_pending());
    shell.expect_unclipped("Discard");
    let manifest = folder.join("Campaign.md");
    let theirs = crate::library::note_text("Other", "campaign", Some("other"));
    fs::create_dir(&folder).unwrap();
    fs::write(&manifest, &theirs).unwrap();
    shell.advance_clock(Duration::from_secs(6));
    shell.update_and_notify(|_| ());
    assert!(shell.session_named("Wind beacon").is_none());
    shell.expect_no_target("Try to save again", "the original file is still missing");
    shell.expect_unclipped("Discard");
    shell.click("Save my draft as a new file");
    shell.expect_contains("belongs to another campaign");
    shell.expect_note(&mine, "the new file was refused");
    shell.expect_unclipped("Discard");
    shell.capture("session-missing-discard__refused__1200x800");
    shell.update_and_notify(|root| root.app.sessions.check_files());
    shell.expect_contains("belongs to another campaign");
    fs::remove_file(&manifest).unwrap();
    shell.update_and_notify(|root| root.app.sessions.check_files());
    shell.capture("session-missing-discard__repaired__1200x800");
    assert!(!shell.has_text(|words| words.contains("belongs to another campaign")));
    shell.expect_note(&mine, "repair leaves the unsaved words in place");
    shell.expect_unclipped("Discard");
    assert!(!file.exists());
    fs::write(&manifest, &theirs).unwrap();
    // The last scan allowed this save. Check the owner again on the press.
    shell.click("Save my draft as a new file");
    shell.expect_contains("belongs to another campaign");
    shell.expect_note(&mine, "the new owner took the path after the last scan");
    assert!(!file.exists());
    shell.click("Discard");
    assert_eq!(shell.read_app(|app| app.campaign_lock(true)), None);
    shell.expect_no_target(
        "Save these words as a new file",
        "the path belongs to another campaign",
    );
    shell.click_starting("Undo discard of ");
    shell.expect_note(&mine, "Undo gives back the whole draft");
    assert!(shell.read_app(|app| app.campaign_lock(true).is_some()));
    shell.click("Discard");
    shell.open_session(Some(other.id));
    assert_eq!(session_file(&mut shell), other.path);
    shell.end_of_note();
    shell.type_then_press_unsettled("Harbor lights.", "ctrl-s");
    assert!(
        fs::read_to_string(&other.path)
            .unwrap()
            .ends_with("Harbor lights.")
    );
    assert_eq!(fs::read_to_string(manifest).unwrap(), theirs);
    assert_eq!(
        fs::read(away.join(file.file_name().unwrap())).unwrap(),
        saved
    );
    assert!(!file.exists());
}

/// Following a session save on the window thread reads no other notes from the campaign.
#[test]
fn a_session_save_skips_the_folder() {
    use splat::content::work::{EntryWork, entry_work_done, folders_walked};
    let mut shell = Shell::new("session-save-work", Seed::Campaign);
    new_session_on_page(&mut shell, TITLE);
    let path = session_file(&mut shell);
    let campaign = shell.campaign();
    let mut made = 0;
    let mut work = Vec::new();
    for count in [10, 100] {
        for n in made..count {
            std::fs::write(campaign.path.join(format!("Town {n}.md")), "The town.\n").unwrap();
        }
        made = count;
        shell.reload_index(None);
        shell.expect_index();
        let before = shell.index_generation();
        shell.end_of_note();
        let words = format!("Crossed {count} towns.");
        let notes = || entry_work_done()[EntryWork::FolderNote as usize];
        let start = (folders_walked(), notes());
        shell.type_then_press_unsettled(&words, "ctrl-s");
        shell.settle();
        shell.expect_index();
        work.push((folders_walked() - start.0, notes() - start.1));
        assert_ne!(
            shell.index_generation(),
            before,
            "the index followed the save"
        );
        assert!(std::fs::read_to_string(&path).unwrap().ends_with(&words));
    }
    assert_eq!(
        work,
        [(0, 0), (0, 0)],
        "folder walks and notes read by the window"
    );
}

/// Typed words reach the file: after a failed write, an outside edit and a step of the run.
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
    for (keys, words, expected) in [
        ("", "Pine", "\n\nPine"),
        ("ctrl-b", "Ford", "\n\n**Ford**"),
        ("enter", "", "\n"),
        ("left right", "!", "!"),
    ] {
        shell.update_and_notify(|root| root.app.sessions.after_a_step_back_to_note(false));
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
    let why = "Other sessions wait until you choose what to keep.";
    assert!(row.ends_with(why));
    let dim = shell.expect_unclipped(&row).center();
    shell.hint_at(dim, why);
    shell.update_app(|app| app.sessions.gv_fail_note_writes(None));
    assert_eq!(read(), saved);
    shell.press("ctrl-s");
    assert!(read().ends_with(" Ogre."));
    // A retry can also settle the note while the reason from Ctrl+N is still visible.
    shell.end_of_note();
    shell.type_text(" Giant.");
    shell.update_app(|app| app.sessions.gv_fail_note_writes(Some(28)));
    shell.press("ctrl-s ctrl-n");
    assert!(shell.read_app(|app| app.sessions.acts.refusal() == Some(why)));
    shell.expect_words(why);
    shell.update_app(|app| app.sessions.gv_fail_note_writes(None));
    shell.click("Try to save again");
    assert!(read().ends_with(" Ogre. Giant."));
    assert!(!shell.read_app(|app| app.sessions.gv_locked()));
    assert!(
        !shell.shows_text(why),
        "the retry ended the wait for a new Session"
    );
    // An outside edit goes through a selection: the next key erases nothing.
    let body = "## What happened\n\nThe scout reached the red tower at noon.\n";
    load_note(&mut shell, body);
    let from = body.find("ower at noon").unwrap();
    let note = note_handle(&mut shell);
    shell.update(|_, window, cx| note.select(from..from + 12, window, cx));
    let newer = body.replace("red tower", "mill");
    load_note(&mut shell, &newer);
    shell.type_text("X");
    shell.press("ctrl-s");
    assert_eq!(review_saved_body(&mut shell).replacen('X', "", 1), newer);
    // A new load ends the Undo of the words before it.
    let loaded = "Old ending.\n";
    load_note(&mut shell, loaded);
    shell.press("ctrl-z ctrl-z");
    shell.expect_note(loaded, "Undo stops at the load");

    // The first line only matches the title partway through typing it.
    load_note(&mut shell, "\nAt the crossing.\n");
    shell.focus_note_at(0);
    shell.type_text(&format!("# {TITLE}"));
    shell.type_text(" at dusk");
    shell.press("ctrl-s");
    let typed = format!("# {TITLE} at dusk\nAt the crossing.\n");
    shell.expect_note(&typed, "the caret stayed on the first line");
    assert!(read().ends_with(&typed));
    // Redo puts the caret back where the DM can continue the heading.
    load_note(&mut shell, "\nA boat waits.\n");
    shell.focus_note_at(0);
    let heading = format!("# Session 1: {TITLE}");
    shell.insert_text(&heading);
    shell.undo_to_note("\nA boat waits.\n", "Undo the heading");
    shell.press("ctrl-shift-z");
    shell.type_text(" again");
    shell.expect_note(
        &format!("{heading} again\nA boat waits.\n"),
        "continue after Redo",
    );
}

/// Composed letters stay in the session and in the sentence where they were composed.
#[test]
fn a_composition_lands_where_it_was_composed() {
    let mut shell = Shell::new("session-composition", Seed::Campaign);
    shell.click("Session");
    let original = "## What happened\n\nA kite landed.\n";
    let at = original.find("kite").unwrap();
    let twin = &*original.replace("A kite landed.", "A kite rose.\nA kite landed.");
    let around = &*format!("North.\n{original}South.\n");
    for (title, range, incoming, commit, composed) in [
        ("Pond", at..at + 4, twin, "楓", "楓 landed"),
        ("Gull", at + 4..at + 4, around, "楓", "kite楓 landed"),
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
        load_note(&mut shell, incoming);
        shell.update(move |_, window, cx| note.commit(commit, window, cx));
        shell.press("ctrl-s");
        let expected = incoming.replace("kite landed", composed);
        assert_eq!(review_saved_body(&mut shell), expected, "{title}");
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

/// Weekly sessions from 3 January 2024 on.
fn weekly_sessions(shell: &mut Shell, count: u32) {
    let folder = crate::sessions::folder(&shell.campaign()).expect("the sessions folder");
    std::fs::create_dir_all(&folder).unwrap();
    let mut day = "2024-01-03".to_owned();
    for number in 1..=count {
        let id = uuid::Uuid::from_u128(u128::from(number));
        let text = format!(
            "---\nsession_id: {id}\nsession_number: {number}\nsession_title: Night {number}\nsession_date: {day}\n---\n\nLantern.\n"
        );
        std::fs::write(folder.join(format!("{number}.md")), text).unwrap();
        for _ in 0..7 {
            day = Date::parse(&day).unwrap().stepped(true);
        }
    }
    shell.refresh_sessions();
}

/// Each way out of Templates leads to the open session with the keyboard in its note, and Alt+Left
/// and Alt+Right go between the two.
#[test]
fn each_way_out_of_templates_leads_to_the_open_session() {
    let mut shell = Shell::new("templates-ways", Seed::Campaign);
    new_session_on_page(&mut shell, "Harbor");
    let harbor = shell.selected_session();
    new_session(&mut shell, "Mill");
    let templates = |shell: &mut Shell| shell.read_app(|app| app.sessions.gv_templates_shown());
    for way in [
        "escape",
        "alt-left",
        "ctrl-alt-3",
        "ctrl-\\",
        "ctrl-shift-\\",
        "id:nav-Session",
        "id:templates-back",
    ] {
        shell.open_session(harbor);
        shell.click_through(&["id:session-actions-button", "Templates"]);
        assert!(templates(&mut shell), "{way}");
        match way.contains("id:") {
            true => shell.click(way),
            false => shell.press(way),
        }
        assert!(!templates(&mut shell), "{way}");
        assert_eq!(shell.selected_session(), harbor, "{way}");
        shell.type_text("Fog. ");
        if way == "ctrl-\\" {
            let search = shell.read_app(|app| app.sessions.list_search.clone());
            assert_eq!(search, "Fog. ", "the list that opens has the keyboard");
            shell.press("escape");
        } else {
            assert!(note_words(&mut shell).contains("Fog. "), "{way}");
            shell.press("ctrl-z");
            assert!(!note_words(&mut shell).contains("Fog. "), "{way}");
        }
        if way == "alt-left" {
            shell.press("alt-right");
            assert!(templates(&mut shell), "forward opens them again");
            shell.press("alt-left");
        }
    }
    // The words of an untouched template start under its first empty heading, the plan first. The
    // line for them moves nothing, and it is in the file from their first letter.
    let mill = shell.session_named("Mill").map(|note| note.id);
    let mut shell = shell.reopen("templates-ways");
    for way in ["a restart", "id:nav-Session"] {
        let rows = |shell: &mut Shell| {
            let row = |words: &str| shell.text_bounds(|text| text == words).unwrap().top();
            ["Plan for tonight", "Secrets and clues", "Open threads"].map(row)
        };
        if way != "a restart" {
            shell.open_session(mill);
            let note = note_handle(&mut shell);
            assert!(shell.inspect(|cx| note.at_rest(cx)));
            let rest = rows(&mut shell);
            shell.click_through(&["World", way]);
            assert_eq!(rows(&mut shell), rest, "{way}");
        }
        let file = session_file(&mut shell);
        let old = std::fs::read(&file).unwrap();
        let empty = rows(&mut shell);
        shell.capture(&format!("templates-ways__{}", way.replace([' ', ':'], "-")));
        shell.click_through(&["World", "id:nav-Session"]);
        shell.update_app(|app| app.sessions.flush());
        assert!(std::fs::read(&file).unwrap() == old, "{way}");
        shell.type_text("Fog.");
        let plan = "\n## Plan for tonight\n\nFog.\n\n## Secrets and clues\n";
        shell.expect_in_note(plan, way);
        shell.press("ctrl-z");
        shell.update_app(|app| app.sessions.flush());
        assert!(std::fs::read(&file).unwrap() == old, "{way}");
        shell.press("ctrl-home");
        assert_eq!(rows(&mut shell), empty, "{way}: an unused line has no room");
    }
    let types = |shell: &mut Shell, way: &str| {
        let before = note_words(shell);
        shell.type_text("Fog. ");
        shell.expect_in_note("Fog. ", way);
        shell.undo_to_note(&before, way);
    };
    // A dialog in front of the page that opens keeps the keyboard, and then the note has it.
    let mut shell = shell.reopen("templates-ways");
    shell.click("World");
    shell.press("f1");
    shell.show_page(Page::Sessions);
    shell.press("escape");
    types(&mut shell, "a dialog");
    // The first letter can come from an input method.
    let opened = shell.selected_session();
    let other = [mill, harbor].into_iter().find(|id| *id != opened).unwrap();
    shell.click("World");
    shell.open_session(other);
    shell.click("id:nav-Session");
    let blank = note_words(&mut shell);
    let note = note_handle(&mut shell);
    shell.update(|_, window, cx| note.compose("か", window, cx));
    shell.update(|_, window, cx| note.commit("霧", window, cx));
    let plan = "\n## Plan for tonight\n\n霧\n\n## Secrets and clues\n";
    shell.expect_in_note(plan, "composed");
    shell.undo_to_note(&blank, "composed");
    // With no words in view, the letters go to their line out of view, or to the end of the note.
    // They go into no heading, no table and no mark of a callout. A quote takes them.
    let gates: String = (1..=60).map(|n| format!("## Gate {n}\n\n")).collect();
    let table = "## Tides\n\n| Day | Tide |\n| --- | --- |\n| One | Low |\n";
    let secret = "> [!secret] Key\n> Under the stone.\n";
    for (words, down, after) in [
        (&*gates, 600., "## Gate 1\n\n"),
        (table, 0., table),
        (secret, 0., secret),
        ("> Gulls circle.\n", 0., "> "),
    ] {
        shell.open_session(mill);
        set_note(&mut shell, words);
        shell.open_session(harbor);
        shell = shell.reopen("templates-ways");
        shell.open_session(mill);
        let note = note_handle(&mut shell);
        shell.update(|_, _, cx| {
            note.scroll(cx).set_offset(gpui::point(px(0.), px(-down)));
            cx.notify();
        });
        shell.click_through(&["World", "id:nav-Session"]);
        let view = shell.inspect(|cx| note.scroll(cx).offset().y);
        assert_eq!(view, px(-down), "{after}");
        shell.type_text("Fog.");
        let now = note_words(&mut shell);
        let rest = now.split_once(after).unwrap().1;
        assert!(rest.trim_start().starts_with("Fog."), "{now}");
        shell.press("ctrl-z");
    }
    // With that line out of view, the first words in view take the letters, and not a heading.
    shell.open_session(mill);
    let lines = "Gulls circle the mast.\n\n".repeat(40);
    let tide = format!("Reeds.\n\nMist.\n\n## Tide\n\n{lines}");
    set_note(&mut shell, &tide);
    shell.open_session(harbor);
    let mut shell = shell.reopen("templates-ways");
    shell.open_session(mill);
    let note = note_handle(&mut shell);
    let text = shell.inspect(|cx| note.scroll(cx).bounds());
    let heading = shell.text_bounds(|text| text == "Tide").unwrap();
    let down = gpui::point(px(0.), text.top() + px(8.) - heading.top());
    shell.update(|_, _, cx| {
        note.scroll(cx).set_offset(down);
        cx.notify();
    });
    let at = shell.text_bounds(|text| text == "Tide").unwrap().top();
    assert!((at - text.top() - px(8.)).abs() < px(1.));
    shell.click_through(&["World", "id:nav-Session"]);
    assert_eq!(shell.text_bounds(|text| text == "Tide").unwrap().top(), at);
    shell.type_text("Fog. ");
    shell.expect_note(&tide.replacen("Gulls", "Fog. Gulls", 1), "a heading first");
    shell.press("ctrl-z");
    // The page opens with the caret in the note: where the DM left it, else at the first line in
    // view. It moves no line and writes nothing, also when a button had the keyboard last.
    for session in [mill, harbor] {
        shell.open_session(session);
        set_note(&mut shell, &long_note("## What happened\n"));
    }
    let mut shell = shell.reopen("templates-ways");
    types(&mut shell, "a restart");
    let opened = shell.selected_session();
    let other = [mill, harbor].into_iter().find(|id| *id != opened).unwrap();
    let ways = ["ctrl-alt-3", "id:nav-Session", "alt-left", "again"];
    for (at, way) in ways.into_iter().enumerate() {
        if at == 0 {
            shell.open_session(other);
        }
        shell.click_through(&["Events", "Events"]);
        let note = note_handle(&mut shell);
        assert_eq!(shell.inspect(|cx| note.at_rest(cx)), at == 0, "{way}");
        let middle = shell.expect_bounds("Note text", way).center();
        let down = gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-300.)));
        shell.scroll(middle, down, gpui::Modifiers::default());
        shell.update_app(|app| app.sessions.flush());
        let place = |shell: &mut Shell| {
            let file = std::fs::read(session_file(shell)).unwrap();
            (shell.inspect(|cx| note.scroll(cx).offset()), file)
        };
        let left = place(&mut shell);
        assert!(left.0.y < px(0.));
        if way != "again" {
            shell.press("ctrl-alt-5");
        }
        match way {
            "ctrl-alt-3" | "alt-left" => shell.press(way),
            _ => shell.click("id:nav-Session"),
        }
        let now = place(&mut shell);
        assert_eq!(now.0, left.0, "{way}");
        assert!(now.1 == left.1, "{way}");
        types(&mut shell, way);
    }
    // The words that the DM selected stay: the caret is at their end.
    let reeds = note_words(&mut shell).find("reeds").unwrap();
    let note = shell.focus_note_at(reeds);
    shell.update(|_, window, cx| note.select(reeds..reeds + 5, window, cx));
    shell.click_through(&["World", "id:nav-Session"]);
    shell.type_text("Fog");
    shell.expect_in_note("by the reedsFog.", "a selection");
    shell.press("ctrl-z");
    // Find leads to its match in the note, also when the page has the keyboard.
    for from in ["the text", "a control that went away"] {
        shell.press("ctrl-home");
        if from != "the text" {
            shell.update(|root, window, cx| window.focus(&root.focus, cx));
        }
        shell.press("ctrl-f");
        shell.type_text("reeds");
        shell.press("enter escape");
        types(&mut shell, from);
    }
    shell.open_session(harbor);
    shell.click_through(&["id:session-actions-button", "Templates"]);
    shell.click("id:templates-back");
    // Each text of the session, by each way: its next letters go where the last ones went, also
    // when the note's file changes meanwhile. The note takes no word of another field.
    let ways = [
        ("Templates", "escape", "a"),
        ("Templates", "ctrl-alt-3", "b"),
        ("Templates", "alt-right", "c"),
        ("Templates", "id:templates-back", "d"),
        ("World", "ctrl-alt-3", "e"),
        ("World", "alt-left", "f"),
    ];
    shell.update_app(|app| app.sessions.flush());
    let before = note_words(&mut shell);
    let to_templates = |shell: &mut Shell| {
        let opens = (0..4).any(|_| {
            shell.press("alt-left");
            templates(shell)
        });
        assert!(opens, "Templates is a step of the history");
    };
    let go_on = |shell: &mut Shell| {
        for (away, back, letter) in ways {
            match away {
                "World" => shell.press("ctrl-alt-5"),
                _ => to_templates(shell),
            }
            change_note_outside(shell, |_, file| format!("{file}Gulls.\n"));
            match back.starts_with("id:") {
                true => shell.click(back),
                false => shell.press(back),
            }
            shell.type_text(letter);
        }
    };
    shell.click_through(&["id:session-actions-button", "Rename…"]);
    shell.type_text("Har");
    go_on(&mut shell);
    shell.click("Date");
    shell.press("ctrl-a");
    shell.type_text("Dec");
    go_on(&mut shell);
    let form = shell.session_form();
    assert_eq!(
        (form.title.as_str(), form.date.as_str()),
        ("Harabcdef", "Decabcdef")
    );
    shell.click_through(&["Cancel", "Events", "Add a scene"]);
    shell.type_text("Am");
    go_on(&mut shell);
    let scene = |app: &crate::Splat| {
        app.sessions
            .scene_field()
            .map(|(_, words)| words.to_owned())
    };
    // A list that opens in the same move has the keyboard, and the scene waits with its words.
    to_templates(&mut shell);
    shell.press("ctrl-\\");
    shell.type_text("fog");
    let search = shell.read_app(|app| app.sessions.list_search.clone());
    assert_eq!(search, "fog");
    assert_eq!(shell.read_app(scene).as_deref(), Some("Amabcdef"));
    assert_eq!(note_words(&mut shell), before + &"Gulls.\n".repeat(18));
    shell.press("escape");
    shell.click("id:plan-scene-cancel");
    // Forward gives the keyboard back to the field and to the text that had it.
    shell.click_through(&["id:session-actions-button", "Templates"]);
    new_template(&mut shell);
    shell.type_text("Dung");
    shell.press("alt-left alt-right");
    shell.type_text("eon");
    let name = |app: &crate::Splat| app.sessions.gv_new_template_name().map(str::to_owned);
    assert_eq!(shell.read_app(name).as_deref(), Some("Dungeon"));
    // Widen Lookup on the way back so the list no longer fits beside the form.
    shell.press("ctrl-alt-3 ctrl-k");
    let from = shell.expect_unclipped("Resize Lookup column").center();
    let to = gpui::point(shell.size().width - px(432.), from.y);
    shell.drag(from, to);
    shell.click("id:nav-back");
    shell.expect_bounds("All templates", "the narrow page");
    shell.type_text("s");
    assert_eq!(shell.read_app(name).as_deref(), Some("Dungeons"));
    shell.press("ctrl-k");
    shell.click("Template name");
    shell.press("escape");
    assert_eq!(shell.read_app(name), None, "Escape leaves the form");
    shell.click_through(&["Customize this template", "Template text"]);
    let template_words = |app: &crate::Splat| {
        let draft = app.sessions.editor_draft(true).unwrap();
        draft.body.as_str().to_owned()
    };
    let before = shell.read_app(template_words);
    shell.press("ctrl-end alt-left alt-right");
    shell.type_text("Rain");
    assert!(shell.read_app(|app| {
        let draft = app.sessions.editor_draft(true).unwrap();
        draft.body.as_str().contains("Rain")
    }));
    shell.choose_menu("Insert field", "Number");
    shell.type_text("!");
    let words = shell.read_app(template_words);
    assert!(words.contains("Rain{{number}}!"), "{words}");
    assert_eq!(words, before + "Rain{{number}}!", "Forward keeps the caret");
    shell.capture("templates-ways__field__1200x800");
    // Return to the end of a template that has scrolled. The last paragraph stays in place.
    shell.insert_text(&long_note("\n\n## What happened\n"));
    shell.press("ctrl-end");
    let end = |shell: &mut Shell| shell.text_bounds(|s| s.contains("Lantern line 40 of"));
    let bottom = end(&mut shell).expect("the last paragraph");
    let before = shell.read_app(template_words);
    shell.press("alt-left alt-right");
    assert_eq!(end(&mut shell), Some(bottom), "Forward keeps the scroll");
    shell.capture("templates-ways__return__1200x800");
    shell.type_text("Dusk");
    assert_eq!(shell.read_app(template_words), before + "Dusk");
    // World fills all but the number, also for a type that the DM named.
    shell.world_entry("Orders/Ash Hand.md", "secret_order", "");
    shell.reload_index(None);
    let fields = |shell: &mut Shell| {
        shell.click("Insert field");
        let found = ["Time", "Number"].map(|field| shell.has_target(field));
        // The rail has a `Campaign` too.
        shell.expect_unclipped(Query::menu("Campaign"));
        shell.press("escape");
        found
    };
    assert_eq!(fields(&mut shell), [true, true]);
    // A type that no note has yet: the DM says that the template is for World notes.
    // The menu opens by its key, and Escape gives the keyboard back to the text.
    shell.click("Template text");
    shell.press("ctrl-n escape");
    types_in_template(&mut shell);
    shell.press("ctrl-n down enter");
    shell.type_text("faction");
    shell.expect_words("Will create Templates/Faction.md");
    shell.press("ctrl-s");
    assert_eq!(fields(&mut shell), [true, false]);
    let file = shell.read_app(|app| app.sessions.editor_draft(true).unwrap().path.clone());
    let text = std::fs::read_to_string(&file).unwrap();
    assert_eq!(text, "---\nsplat_type: faction\n---\n# {{title}}\n\n");
    std::fs::write(file.with_file_name("Secret order.md"), "# {{title}}\n").unwrap();
    shell.refresh_sessions();
    // The list stands beside the text again.
    shell.click("Close Lookup");
    shell.click("id:template-row-Secret order");
    assert_eq!(fields(&mut shell), [true, false]);
    let world = shell
        .text_bounds(|words| words == "For World notes")
        .unwrap();
    for name in ["Faction", "Secret order", "Standard session"] {
        let row = shell.expect_unclipped(&*format!("id:template-row-{name}"));
        let below = row.top() > world.bottom();
        assert_eq!(below, name != "Standard session", "{name}");
    }
    shell.capture("templates-ways__groups__1200x800");
    // It is no World note: World, the links and the checks do not have it.
    shell.reload_index(None);
    shell.update_app(|app| {
        let index = app.lookup.index().unwrap();
        let mut items = index.items.iter();
        assert!(items.all(|item| !item.entry.path.contains("Templates/")));
        assert!(!crate::world::is_own_template(&index, "Faction"));
    });
    // Another page keeps no Templates: Session is the note again.
    assert!(templates(&mut shell));
    shell.click_through(&["World", "Session"]);
    assert!(!templates(&mut shell));
    shell.press("ctrl-n");
    shell.click("Session template");
    shell.expect_unclipped(Query::menu("Standard session"));
    assert!(!shell.shows_text("Faction"), "a template for World notes");
    // A number is for a session, so the name of a World type does not count.
    let secret = file.with_file_name("Secret order.md");
    std::fs::write(&secret, "# {{number}}: {{title}}\n").unwrap();
    shell.refresh_sessions();
    shell.press("escape");
    shell.choose_menu("Session template", "Secret order");
    shell.click("Create session");
    // The last template became one for World notes. The form keeps it for the DM who tries another.
    std::fs::write(&secret, "# {{title}}\n").unwrap();
    shell.refresh_sessions();
    shell.press("ctrl-n");
    shell.expect_contains("This template is now for World notes.");
    shell.capture("session-template-choices__world-only__1200x800");
    let count = shell.read_app(|app| app.sessions.gv_notes().len());
    // Submit before the index arrives. The next frame reports the failed read.
    shell.type_text("Night watch");
    shell.update_and_notify(|root| {
        root.app.lookup.stop_reading();
        super::form::submit(root);
    });
    assert_eq!(
        shell.read_app(|app| app.sessions.gv_notes().len()),
        count,
        "no session until the template’s use is known"
    );
    shell.expect_contains("Splat needs the World types");
    shell.press("ctrl-s");
    for (width, height) in [
        SMALL,
        (960., 1080.),
        (1920., 1080.),
        (1920., 2160.),
        (3840., 2160.),
        crate::gui::WINDOW_SIZE,
    ] {
        shell.resize(width, height);
        let retry = shell.expect_unclipped("Try again");
        let create = shell.expect_unclipped("Create session");
        assert!(retry.bottom() <= create.top(), "retry above the actions");
        shell.capture_layout("session-template-choices__needs-types");
    }
    shell.click("Try again");
    shell.expect_index();
    shell.expect_contains("This template is now for World notes.");
    assert_eq!(
        shell.read_app(|app| app.sessions.form.as_ref().unwrap().title.clone()),
        "Night watch"
    );
    shell.press("ctrl-s");
    shell.settle();
    assert_eq!(shell.read_app(|app| app.sessions.gv_notes().len()), count);
    shell.choose_menu("Session template", "Standard session");
    assert!(!shell.has_text(|words| words.contains("now for World notes")));
    shell.click("Session template");
    shell.expect_unclipped(Query::menu("Secret order"));
    shell.press("escape escape");
    // The key of the list says why it waits.
    shell.press("ctrl-n ctrl-\\");
    shell.expect_words("Finish editing the session details first.");

    // The plan goes from beside the note to above it on the way: the scene is the same field.
    let mut shell = Shell::sized("templates-ways-wide", Seed::Campaign, 1920., 1080.);
    new_session_on_page(&mut shell, "Harbor");
    let beside = |shell: &mut Shell| {
        let plan = shell.expect_bounds(SCENE_FIELD, "the scene");
        plan.right() < shell.expect_bounds("Note text", "the note").left()
    };
    if shell.has_target("Search the sessions") {
        shell.press("ctrl-shift-\\");
    }
    shell.click_through(&["Events", "Add a scene"]);
    shell.type_text("Meet");
    let note = note_words(&mut shell);
    assert!(beside(&mut shell));
    shell.press("ctrl-alt-5 ctrl-k");
    shell.click("id:nav-back");
    assert!(!beside(&mut shell), "Lookup takes the room");
    shell.type_text(" Mara");
    assert_eq!(shell.read_app(scene).as_deref(), Some("Meet Mara"));
    shell.click_through(&["Close Lookup", SCENE_FIELD]);
    assert!(beside(&mut shell));
    shell.click_through(&["id:session-actions-button", "Templates"]);
    shell.press("ctrl-shift-\\");
    assert!(!beside(&mut shell), "the left panel takes the room");
    shell.type_text(" now");
    assert_eq!(shell.read_app(scene).as_deref(), Some("Meet Mara now"));
    // The place of the field changes while the DM types in it: the caret stays in the words.
    shell.press("left left left left");
    shell.press("ctrl-shift-\\");
    assert!(beside(&mut shell));
    shell.type_text("a");
    shell.resize(1200., 800.);
    assert!(!beside(&mut shell));
    shell.type_text("b");
    shell.resize(1920., 1080.);
    assert!(beside(&mut shell));
    shell.type_text("c");
    assert_eq!(shell.read_app(scene).as_deref(), Some("Meet Maraabc now"));
    // A selection grows from the end that the DM moves.
    shell.press("ctrl-a");
    shell.type_text("Mara");
    shell.press("shift-left shift-left");
    shell.resize(1200., 800.);
    shell.press("shift-left");
    shell.type_text("X");
    assert_eq!(shell.read_app(scene).as_deref(), Some("MX"));
    shell.resize(1920., 1080.);
    assert_eq!(note_words(&mut shell), note);
    shell.press("ctrl-k");
    shell.click_through(&["id:session-actions-button", "Templates"]);
    new_template(&mut shell);
    shell.type_text("Dun");
    shell.resize(960., 640.);
    shell.expect_bounds("All templates", "the narrow page");
    shell.type_text("ge");
    shell.resize(1920., 1080.);
    shell.expect_no_target("All templates", "the list is beside the form");
    shell.type_text("on");
    assert_eq!(shell.read_app(name).as_deref(), Some("Dungeon"));

    // With a canvas beside the note, the letters go into the note too. A card that the DM left there
    // gets the keyboard back.
    let mut shell = Shell::new("templates-ways-canvas", Seed::Campaign);
    new_session_on_page(&mut shell, "Harbor");
    let harbor = shell.selected_session();
    new_session(&mut shell, "Mill");
    crate::gui::pages::canvas::tests::low_water(&mut shell);
    shell.focus_window_again();
    shell.choose_menu("Left panel view", "Canvas");
    shell.expect_unclipped("Card Mara Venn");
    for way in ["a first visit", "a return"] {
        shell.click("World");
        shell.open_session(harbor);
        shell.click("id:nav-Session");
        types(&mut shell, way);
    }
    shell.click("Card Mara Venn");
    let holder = |shell: &mut Shell| shell.read_window(|window, cx| window.focused(cx));
    let card = holder(&mut shell);
    shell.click_through(&["World", "id:nav-Session"]);
    assert!(card.is_some() && holder(&mut shell) == card, "the card");
}

/// Who gets the keyboard when Session opens: each place that had it, with each state of the form, by
/// each way in. The table stands at `note::opens`.
#[test]
fn session_opens_with_the_keyboard_where_the_next_letters_go() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Gets {
        Note,
        Same,
        Title,
    }
    use Gets::{Note, Same, Title};
    let name = "session-keyboard";
    let place = "The ferryman waits by the ".len();
    let mut shell = Shell::new(name, Seed::Campaign);
    new_session_on_page(&mut shell, "Harbor");
    let words = "The ferryman waits by the reeds.\n";
    set_note(&mut shell, words);
    crate::gui::pages::canvas::tests::low_water(&mut shell);
    shell.focus_window_again();
    let holder = |shell: &mut Shell| {
        shell.settle();
        crate::gui::kit::probe::focused().map(|(bounds, _)| bounds)
    };
    let tab_to = |shell: &mut Shell, name: &str| {
        let at = shell.expect_unclipped(name);
        let on = |shell: &mut Shell| {
            shell.press("tab");
            crate::gui::kit::probe::focused().is_some_and(|(bounds, _)| bounds == at)
        };
        assert!((0..40).any(|_| on(shell)), "{name}");
    };
    let to_templates = |shell: &mut Shell| {
        let opens = (0..4).any(|_| {
            shell.press("alt-left");
            shell.read_app(|app| app.sessions.gv_templates_shown())
        });
        assert!(opens, "Templates is a step of the history");
    };
    let mut wrong = Vec::new();
    for (form, was, gets) in [
        ("no form", "the note", Note),
        ("no form", "a scene", Same),
        ("no form", "the search of the list", Same),
        ("no form", "a card", Same),
        ("no form", "a button", Note),
        ("details", "the note", Note),
        ("details", "its date", Same),
        ("details", "its button", Title),
        ("details", "a scene", Same),
        ("a new session", "its date", Same),
        ("a new session", "its button", Title),
    ] {
        for way in [
            "id:nav-Session",
            "ctrl-alt-3",
            "alt-left",
            "templates",
            "restart",
        ] {
            let cell = (form, was, way);
            if way == "templates" {
                shell.click_through(&["id:session-actions-button", "Templates"]);
                shell.press("escape");
            }
            match was {
                "a scene" => shell.click_through(&["Events", "Add a scene"]),
                "the search of the list" => shell.choose_menu("Left panel view", "All sessions"),
                "a card" => shell.choose_menu("Left panel view", "Canvas"),
                _ => {}
            }
            match form {
                "details" => {
                    shell.click_through(&["id:session-actions-button", "Rename…"]);
                    shell.type_text("Pier");
                }
                "a new session" => {
                    shell.press("ctrl-n");
                    shell.type_text("Pier");
                }
                _ => {}
            }
            match was {
                "the note" => drop(shell.focus_note_at(place)),
                "a scene" => shell.click(SCENE_FIELD),
                "the search of the list" => shell.click("Search the sessions"),
                "a card" => shell.click("Card Mara Venn"),
                "a button" => {
                    shell.click("id:session-actions-button");
                    shell.press("escape");
                }
                "its date" => shell.click("Date"),
                "its button" => tab_to(&mut shell, "id:session-cancel"),
                _ => unreachable!(),
            }
            // No panel stands beside a form, and no note beside a new session.
            for part in ["Search the sessions", "Canvas area"] {
                assert!(form == "no form" || !shell.has_target(part), "{cell:?}");
            }
            let alone = form == "a new session";
            assert_eq!(shell.has_target("Note text"), !alone, "{cell:?}");
            assert!(!alone || !shell.has_target(SCENE_FIELD), "{cell:?}");
            let before = holder(&mut shell);
            match way {
                "templates" => {
                    to_templates(&mut shell);
                    shell.press("ctrl-alt-3");
                }
                "restart" => shell = shell.reopen(name),
                _ => {
                    shell.press("ctrl-alt-5");
                    match way.contains("id:") {
                        true => shell.click(way),
                        false => shell.press(way),
                    }
                }
            }
            // A new start does not know where the keyboard was.
            let gets = match (way, form) {
                ("restart", "no form") => Note,
                ("restart", _) => Title,
                _ => gets,
            };
            let same = holder(&mut shell) == before;
            shell.type_text("Q");
            let title = shell.read_app(|app| app.sessions.form.as_ref().map(|f| f.title.clone()));
            let now = match title.is_some_and(|title| title.ends_with('Q')) {
                true => Some(Title),
                false if form != "a new session" && note_words(&mut shell).contains('Q') => {
                    Some(Note)
                }
                false => same.then_some(Same),
            };
            if now != Some(gets) {
                wrong.push((cell, gets, now));
            }
            if was == "the note" && now == Some(Note) && way != "restart" {
                shell.expect_note("The ferryman waits by the Qreeds.\n", way);
            }
            // Back to a session at rest.
            match now {
                Some(Note) => shell.press("ctrl-z"),
                _ if form != "no form" => {}
                _ => shell.press("backspace"),
            }
            for close in ["id:session-cancel", "id:plan-scene-cancel"] {
                if shell.has_target(close) {
                    shell.click(close);
                }
            }
            if shell.has_target("Search the sessions") || shell.has_target("Canvas area") {
                shell.press("ctrl-shift-\\");
            }
            shell.expect_note(words, way);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    // The first letter goes on with the title of a form, and replaces nothing.
    let mut wrong_titles = Vec::new();
    for (form, old, was) in [
        ("details", "Harbor", "its button"),
        ("details", "Harbor", "its title"),
        ("a new session", "", "its button"),
        ("a new session", "Pier", "its button"),
    ] {
        match form {
            "details" => shell.click_through(&["id:session-actions-button", "Rename…"]),
            _ => shell.press("ctrl-n"),
        }
        if old == "Pier" {
            shell.type_text(old);
            shell.press("home");
        }
        if was == "its button" {
            tab_to(&mut shell, "id:session-cancel");
        }
        shell.press("ctrl-alt-5 ctrl-alt-3");
        shell.type_text("Q");
        let title = shell.session_form().title;
        if title != format!("{old}Q") {
            wrong_titles.push((form, old, was, title));
        }
        shell.click("id:session-cancel");
    }
    assert!(wrong_titles.is_empty(), "{wrong_titles:#?}");
    // `Prep` and `End play` lead to the caret in the note. Ctrl+Z takes the act before the first
    // letter, also in a note with older edits, and then the letters.
    shell.focus_note_at(place);
    let harbor = shell.selected_session();
    let types = |shell: &mut Shell, way: &str, playing: Option<uuid::Uuid>| {
        assert_eq!(shell.page(), Page::Sessions, "{way}");
        assert!(note_has_keyboard(shell, false), "{way}");
        shell.expect_note(words, way);
        shell.type_text("Q");
        shell.expect_note("The ferryman waits by the Qreeds.\n", way);
        // The letters of a search that closed are not on the screen any more.
        shell.press("ctrl-f");
        shell.type_text("reeds");
        shell.press("escape");
        shell.undo_to_note(words, way);
        assert_eq!(
            shell.explicit_play(),
            playing,
            "{way}: the letters go first"
        );
        // After its first letter the note keeps the key.
        shell.press("ctrl-shift-z ctrl-z");
        assert_eq!(shell.explicit_play(), playing, "{way}");
    };
    shell.click_through(&["Play session", "Prep"]);
    types(&mut shell, "Prep", harbor);
    shell.click_through(&[
        "id:session-actions-button",
        "Templates",
        "DM screen",
        "Prep",
    ]);
    types(&mut shell, "Prep, with Templates open before", harbor);
    // They give the keyboard to no other text and no card.
    for was in ["a scene", "the search of the list", "a card"] {
        match was {
            "a scene" => shell.click_through(&["Events", "Add a scene", SCENE_FIELD]),
            "a card" => {
                shell.choose_menu("Left panel view", "Canvas");
                shell.click("Card Mara Venn");
            }
            _ => {
                shell.choose_menu("Left panel view", "All sessions");
                shell.click("Search the sessions");
            }
        }
        for act in ["Prep", "End play"] {
            shell.press("ctrl-alt-1");
            shell.click(act);
            types(&mut shell, was, harbor.filter(|_| act == "Prep"));
            match was {
                "a scene" => shell.click(SCENE_FIELD),
                "a card" => shell.click("Card Mara Venn"),
                _ => shell.click("Search the sessions"),
            }
        }
        shell.click("Resume play");
        match was {
            "a scene" => shell.click("id:plan-scene-cancel"),
            _ => shell.press("ctrl-shift-\\"),
        }
    }
    for (from, end) in [("DM screen", "End play"), ("Session", "End play")] {
        shell.click_through(&[from, end]);
        assert!(note_has_keyboard(&mut shell, false), "{from}");
        shell.press("ctrl-z");
        assert_eq!(
            shell.explicit_play(),
            harbor,
            "{from}: one press takes the act"
        );
        shell.expect_note(words, from);
        shell.click("End play");
        types(&mut shell, from, None);
        shell.click("Resume play");
    }
    // A section that the DM adds in the outline is an edit of the note.
    shell.choose_menu("Left panel view", "Outline");
    shell.click_through(&["End play", "id:outline-add"]);
    shell.expect_in_note("New section", "the outline");
    shell.undo_to_note(words, "the outline");
    assert_eq!(shell.explicit_play(), None, "the outline");
    shell.click("Resume play");
    // The left editor gets the keyboard back at the end of the words that the DM selected.
    shell.choose_menu("Left panel view", "Editor");
    shell.click("Left note text");
    for way in ["Session", "Prep"] {
        shell.press("ctrl-a ctrl-alt-1");
        shell.click(way);
        shell.type_text("Q");
        let left = shell.read_root_window(|root, window, cx| {
            super::note::left_editor(root).is_some_and(|left| left.focused(window, cx))
        });
        assert!(left, "{way}: the editor that had the keyboard");
        let note = note_words(&mut shell);
        assert_eq!(note.replacen('Q', "", 1), words, "{way}: {note:?}");
        shell.undo_to_note(words, way);
    }
    // There too, Ctrl+Z directly after End play is for the act and not for the older edits.
    shell.press("ctrl-alt-1");
    shell.click("End play");
    shell.press("ctrl-z");
    assert!(shell.explicit_play().is_some(), "the left editor");
    shell.expect_note(words, "the left editor");
    shell.press("ctrl-shift-\\");
    // A form that waits comes before the note, as for `Session`.
    shell.click_through(&["id:session-actions-button", "Rename…"]);
    tab_to(&mut shell, "id:session-cancel");
    shell.press("ctrl-alt-1");
    shell.click("Prep");
    shell.type_text("Q");
    assert_eq!(shell.session_form().title, "HarborQ");
    shell.click("id:session-cancel");
    // Play that waits after a restart ends from the menu of a narrow bar.
    let mut shell = shell.reopen(name);
    shell.resize(960., 640.);
    shell.click("DM screen");
    shell.choose_menu("More actions for this session", "End play");
    assert_eq!(shell.page(), Page::Sessions);
    shell.type_text("Q");
    shell.expect_in_note("Q", "the menu of a narrow bar");
    shell.undo_to_note(words, "the menu of a narrow bar");
    // The list closes on the way out of Templates, and its search with it.
    shell.click_through(&["id:session-actions-button", "Templates"]);
    shell.press("escape");
    shell.choose_menu("Left panel view", "All sessions");
    shell.click("Search the sessions");
    to_templates(&mut shell);
    shell.press("ctrl-\\");
    shell.expect_no_target("Search the sessions", "the list closed");
    shell.type_text("Q");
    assert!(note_words(&mut shell).contains('Q'));
    // The note of another session that waits for a choice stays open. It gets no letter that is for
    // the session of the button.
    shell.press("ctrl-z");
    shell.resize(1200., 800.);
    shell.click_through(&["Resume play", "Return to play"]);
    new_session_on_page(&mut shell, "Ferry");
    let ferry = shell.selected_session();
    shell.update_and_notify(|root| root.app.sessions.simulate_conflict());
    let waits = note_words(&mut shell);
    for act in ["Prep", "End play"] {
        shell.press("ctrl-alt-1");
        shell.click(act);
        shell.type_text("Q");
        assert_eq!(
            (shell.page(), shell.selected_session()),
            (Page::Sessions, ferry)
        );
        shell.expect_note(&waits, act);
    }
    assert_eq!(shell.explicit_play(), None);
}

/// In each state the header has one line, with the acts in one place and one framed act, and the
/// note under it does not move.
#[test]
fn the_header_keeps_its_place_in_each_state() {
    use crate::gui::kit::measure::exact_width;
    use crate::gui::theme::{L, M, Type, XS};
    for size in [
        (960., 640.),
        (960., 1080.),
        (1200., 800.),
        (1920., 1080.),
        (1920., 2160.),
        (3840., 2160.),
    ] {
        let name = "session-header";
        let mut shell = Shell::sized(name, Seed::Campaign, size.0, size.1);
        new_session_on_page(&mut shell, "The drowned bell under the old mill");
        let label = "Session 1: The drowned bell under the old mill";
        let top = shell.expect_unclipped("Note text").top();
        let state = |shell: &mut Shell, view: &str, word: &str, acts: &[&str]| {
            shell.expect_words(word);
            let picker = shell.expect_unclipped("Session picker");
            let line = picker.center().y;
            for act in acts
                .iter()
                .chain(&["Edit date", "More actions for this session"])
            {
                let act = shell.expect_unclipped(act);
                assert!((act.center().y - line).abs() < px(2.), "{word}: {act:?}");
            }
            assert_eq!(shell.expect_unclipped("Note text").top(), top, "{word}");
            let whole = shell.read_window(|window, _| exact_width(window, Type::Title, label));
            let title = shell.expect_unclipped("Session picker value");
            assert!(
                title.left() - picker.left() >= XS,
                "{view}: the hover has room"
            );
            let end = shell
                .expect_unclipped("More actions for this session")
                .right();
            let full = end + L >= shell.size().width - M;
            assert!(full || title.size.width + px(1.) >= whole, "{view}: cut");
            // The act that the DM came to do has the only frame.
            let names = crate::gui::kit::probe::names().into_iter();
            let framed = names.filter(|name| name.starts_with("framed:"));
            let framed = framed.filter(|name| shell.bounds(name).unwrap().center().y < top);
            let framed: Vec<_> = framed.collect();
            assert_eq!(framed, [format!("framed:{}", acts.last().unwrap())]);
            shell.capture_step(&format!("session-header__{view}"));
        };
        // The first session has no `Last time`, and the line under the date has its room.
        for list in [false, true] {
            if list {
                shell.press("ctrl-\\");
            }
            let top = shell.expect_unclipped("Note text").top();
            shell.click("Edit date");
            assert_eq!(shell.expect_unclipped("Note text").top(), top, "{list}");
            shell.replace_in("Date", "wrong");
            shell.expect_words("Enter a date such as 3 January or 2027-01-03.");
            assert_eq!(shell.expect_unclipped("Note text").top(), top, "{list}");
            shell.click("Cancel");
            // The pictures show the page as the DM normally sees it.
            shell.click("Dismiss this message");
        }
        shell.press("ctrl-\\");
        state(
            &mut shell,
            "planned",
            "Planned",
            &["Record", "Play session"],
        );
        shell.click_through(&["Play session", "Prep"]);
        let acts = ["Record", "End play", "Return to play"];
        state(&mut shell, "in-play", "In play", &acts);
        let mut shell = shell.restart(name, crate::gui::harness::Exit::Close);
        shell.click("id:nav-Session");
        let acts = ["Record", "End play", "Resume session"];
        state(&mut shell, "restarted", "In play", &acts);
        shell.click("End play");
        state(&mut shell, "played", "Played", &["Record", "Play session"]);
        let picker = shell.expect_unclipped("Session picker").center();
        shell.hint_at(picker, &format!("{label} (Ctrl+Shift+O)"));

        shell.click("Dismiss this message");
        shell.press("ctrl-k");
        let title = shell.expect_unclipped("Session picker value");
        let act = shell.expect_unclipped("Play session");
        let shown = shell.drawn_in(title);
        if size.0 < 1200. {
            assert!(
                shown.starts_with("Session 1: The drowned bell") && shown.ends_with('…'),
                "{shown}"
            );
        } else {
            assert_eq!(shown, label);
        }
        assert_eq!(
            act.top() >= title.bottom(),
            size.0 <= 1200.,
            "wrap only when needed"
        );
        shell.capture_step("session-header__beside-lookup");
        if size.0 == 1200. {
            let divider = "Resize Lookup column";
            let from = shell.expect_unclipped(divider).center();
            let to = gpui::point(shell.size().width - px(432.), from.y);
            shell.drag(from, to);
            shell.click("Close Lookup");
            shell.press("ctrl-k");
            assert_eq!(shell.expect_unclipped(divider).center().x, to.x);
            let title = shell.expect_unclipped("Session picker value");
            assert_eq!(shell.drawn_in(title), label);
            shell.capture_step("session-header__saved-lookup");
        }
        shell.click("Close Lookup");
        // A session that was played takes the nearest day.
        shell.click("Edit date");
        shell.replace_in("Date", "20 december");
        shell.expect_words("Saturday 20 December 2025");
    }
}

/// Mouse and keyboard both identify each planned session before choosing it.
#[test]
fn the_comparison_picker_shows_the_end_of_long_titles() {
    let views = crate::gui::harness::layouts("session-picker-end", Seed::Campaign, |shell| {
        weekly_sessions(shell, 4);
        let folder = crate::sessions::folder(&shell.campaign()).unwrap();
        let end = |n| {
            if n == 4 {
                "the north gate"
            } else {
                "the east gate"
            }
        };
        let title = |n| {
            format!(
                "The last meeting of the harbour council about the road to {}",
                end(n)
            )
        };
        let label = |n| format!("Session {n}: {}", title(n));
        for n in [3, 4] {
            let path = folder.join(format!("{n}.md"));
            let words = std::fs::read_to_string(&path).unwrap();
            let words = words
                .replace(&format!("Night {n}"), &title(n))
                .replace("2024-", "2030-");
            std::fs::write(path, words).unwrap();
        }
        shell.refresh_sessions();
        let open = Some(uuid::Uuid::from_u128(2));
        shell.open_session(open);
        shell.click("Session");
        shell.press("ctrl-shift-p");
        let list = shell.expect_unclipped("Comparison session choices");
        let where_title = |shell: &mut Shell, n| {
            let prefix = format!("Session {n}:");
            let shown = shell.drawn_words();
            shown
                .into_iter()
                .find(|(text, at)| text.starts_with(&prefix) && list.contains(&at.center()))
                .unwrap()
        };
        // A cut label and a cut hint can both report the whole string. Read the painted words.
        let says = |shell: &mut Shell, n| {
            let drawn = shell.drawn_words();
            let hint = drawn.iter().find(|(words, _)| words == &label(n));
            let date = if n == 3 { "2030-01-17" } else { "2030-01-24" };
            let row = shell.expect_unclipped(&format!("{} · Planned · {date}", label(n)));
            for (fact, area) in [("Planned", row), (date, row), ("2024-01-03", list)] {
                assert!(
                    drawn
                        .iter()
                        .any(|(words, at)| words == fact && area.contains(&at.center())),
                    "{fact}"
                );
            }
            let frame = crate::gui::kit::probe::layout::menu_bounds().expect("Compare picker");
            let inset = crate::gui::theme::XS + crate::gui::theme::HAIRLINE_WIDTH;
            hint.is_some_and(|(_, at)| at.top() - inset > frame.bottom())
        };
        let keys = [3, 4].map(|n| {
            shell.press("up");
            shell.expect_focus("Find a session to compare");
            if n == 4 {
                shell.capture_layout("session-picker-end__keys");
            }
            says(shell, n)
        });
        let mouse = [4, 3].map(|n| {
            let at = where_title(shell, n).1.center();
            shell.hint_at(at, &label(n));
            if n == 3 {
                shell.capture_layout("session-picker-end__mouse");
            }
            says(shell, n)
        });
        let east = where_title(shell, 3).1.center();
        shell.click_at(east);
        shell.expect_words(&label(3));
        shell.press("ctrl-shift-p up enter");
        shell.expect_words(&label(4));
        assert_eq!(shell.selected_session(), open);
        (keys, mouse, list.size)
    });
    assert!(views.minimum.2.width < views.compact.2.width);
    assert!(views.compact.2.width < views.desktop.2.width);
    assert!(views.desktop.2.width < views.full_4k.2.width);
    assert_eq!(
        views.minimum.2.height, views.narrow.2.height,
        "all three rows fit"
    );
    assert_eq!(views.desktop.2.height, views.tall.2.height);
    for view in [
        views.minimum,
        views.narrow,
        views.compact,
        views.desktop,
        views.tall,
        views.full_4k,
    ] {
        assert_eq!((view.0, view.1), ([true; 2], [true; 2]), "{views:?}");
    }
}

/// The title picker gives each session one line and uses the free height. A search moves no row
/// to the side and opens no gap for a month.
#[test]
fn the_session_picker_fills_the_window_and_keeps_its_rows_in_place() {
    // Each drawn row by the start of its name, from the top.
    let rows = |shell: &mut Shell| {
        shell.settle();
        let names = crate::gui::kit::probe::names().into_iter();
        let mut rows: Vec<_> = names
            .filter(|name| name.starts_with("Session ") && name.contains(" · 20"))
            .filter_map(|name| Some((shell.bounds(&name)?, name)))
            .collect();
        rows.sort_by_key(|row| f32::from(row.0.top()) as i32);
        rows.dedup_by_key(|row| row.0);
        rows
    };
    let views = crate::gui::harness::layouts("session-picker", Seed::Campaign, |shell| {
        weekly_sessions(shell, 44);
        shell.open_session(Some(uuid::Uuid::from_u128(40)));
        shell.click("Session");
        shell.press("ctrl-shift-o");
        shell.capture_step("session-picker__all");
        let all = rows(shell);
        let newest = "Session 44: Night 44 · Planned · 2024-10-30";
        assert!(all[0].1.starts_with(newest), "{}", all[0].1);
        assert!(all[1].1.starts_with("Session 43: Night 43 · 2024-10-23"));
        let text = |shell: &mut Shell, words: &str| shell.text_bounds(|line| line == words);
        let place = |shell: &mut Shell| {
            let [month, title, date] =
                ["Oct 2024", "Session 43: Night 43", "2024-10-23"].map(|words| text(shell, words));
            (month, title.unwrap(), date.unwrap())
        };
        let (month, title, date) = place(shell);
        let month = month.expect("the first row of a month names it");
        assert!(month.right() < title.left() && title.right() < date.left());
        assert!(
            (title.center().y - date.center().y).abs() < px(2.),
            "one line"
        );
        let even = |rows: &[(gpui::Bounds<gpui::Pixels>, String)]| {
            rows.windows(2)
                .all(|pair| pair[0].0.bottom() == pair[1].0.top())
        };
        assert!(even(&all), "no heading between two rows");
        shell.type_text("Night 43");
        shell.capture_step("session-picker__search");
        let found = rows(shell);
        assert_eq!(found.len(), 1);
        let (_, after, _) = place(shell);
        assert_eq!(
            after.left(),
            title.left(),
            "the search moves no row to the side"
        );
        shell.press("escape");
        let window = gpui::Bounds::new(Default::default(), shell.size());
        let header_rows = all
            .iter()
            .filter(|(row, _)| row.bottom() < window.bottom())
            .count();
        shell.press("escape");
        shell.screen_reader();
        shell.press("ctrl-shift-p");
        let inspect = |shell: &mut Shell, name: &str| {
            shell.capture_layout(name);
            shell.expect_unclipped("Find a session to compare");
            let list = shell.expect_unclipped("Comparison session choices");
            let split = shell.expect_unclipped("Resize sessions column");
            assert!(list.right() < split.left());
            let drawn = shell.drawn_words();
            let inside = |words: &str| {
                drawn
                    .iter()
                    .find(|(text, at)| text == words && list.contains(&at.center()))
                    .unwrap_or_else(|| panic!("missing {words} in comparison choices"))
                    .1
            };
            let title = inside("Session 44: Night 44");
            let date = inside("2024-10-30");
            let state = inside("Planned");
            assert!(state.right() < date.left());
            let comparison = rows(shell);
            assert!(even(&comparison));
            let complete = comparison
                .iter()
                .filter(|(at, _)| at.bottom() <= list.bottom())
                .count();
            let stacked = title.top() < date.top() - px(4.);
            let gap = stacked.then(|| {
                let next = inside("Session 43: Night 43");
                (next.top() - date.bottom()) - (date.top() - title.bottom())
            });
            (complete, stacked, gap)
        };
        let (complete, stacked, gap) = inspect(shell, "session-comparison-picker");
        shell.expect_accessible_focus("Find a session to compare");
        shell.press("tab down");
        shell.expect_accessible_focus("Session 38: Night 38 · 2024-09-18");
        shell.press("enter");
        shell.expect_words("Session 38: Night 38");
        assert_eq!(shell.selected_session(), Some(uuid::Uuid::from_u128(40)));
        // A new draft has no session to omit, but it has the same narrow reader.
        shell.press("ctrl-n ctrl-shift-p");
        let (available, new_stacked, new_gap) = inspect(shell, "session-new-comparison-picker");
        assert!(available >= complete);
        assert_eq!(new_stacked, stacked);
        (header_rows, complete, stacked, gap, new_gap)
    });
    let count = views.map(|view| {
        for gap in [view.3, view.4].into_iter().flatten() {
            assert!(
                gap >= crate::gui::theme::S,
                "each date belongs to its own title, {views:?}"
            );
        }
        view.1
    });
    assert!(
        count.minimum < count.narrow && count.narrow < count.desktop,
        "{count:?}"
    );
    assert!(
        count.desktop < count.tall && count.tall == count.full_4k,
        "{count:?}"
    );
    assert!(views.minimum.2 && views.narrow.2 && !views.desktop.2);
    let views = views.map(|m| m.0);
    assert!(views.minimum > 8 && views.minimum < views.compact);
    assert!(views.compact < views.desktop && views.desktop < views.tall);
    // With 1,500 sessions only the rows in view are drawn, wherever the open session stands.
    use crate::content::work::{EntryWork, entry_work_done};
    use crate::gui::kit::key_list::take_visits;
    use splat_content::matching::{NAMES_TESTED, POSTINGS_READ};
    let visits = || {
        NAMES_TESTED.get() + POSTINGS_READ.get() + entry_work_done()[EntryWork::SearchRow as usize]
    };
    let costs = [(375, 175), (1_500, 700)].map(|(count, open)| {
        let mut shell = Shell::new("session-picker-many", Seed::Campaign);
        weekly_sessions(&mut shell, count);
        let count = count as usize;
        let id = |n: usize| uuid::Uuid::from_u128(n as u128);
        shell.click("Session");
        shell.open_session(Some(id(open)));
        shell.press("ctrl-shift-o");
        let drawn = rows(&mut shell);
        assert!(
            drawn
                .iter()
                .any(|(_, name)| name.starts_with(&format!("Session {open}:")))
        );
        assert!(drawn.len() <= views.compact + 3, "{} rows", drawn.len());
        if count == 1_500 {
            shell.capture("session-picker-many__1200x800");
        }
        // Read the head, middle and tail without walking the rows in between.
        let direct = ["n", "ni", "night", "lantern", "night lantern"].map(|words| {
            shell.read_app(|app| {
                let sessions = &app.sessions;
                let skip = sessions.place_of(id(open)).unwrap();
                let before = visits();
                let list = sessions.list_of(words, Default::default());
                assert_eq!(list.rows.len(), count);
                assert_eq!(list.row_of(skip), Some(count - open));
                assert_eq!(sessions.gv_list_id(&list, count - 1), Some(id(1)));
                let list = list.without(skip);
                assert_eq!(list.rows.len(), count - 1);
                assert_eq!(list.row_of(skip), None);
                for number in [count, open + 1, open - 1, 1] {
                    let row = count - number - usize::from(number < open);
                    assert_eq!(sessions.gv_list_id(&list, row), Some(id(number)));
                    let (_, line) = sessions.list_facts(&list, row);
                    let body = words.contains("lantern");
                    assert_eq!(line.as_deref(), body.then_some("Lantern."));
                }
                visits() - before
            })
        });
        // Each frame asks for the row of the open session, also in a search that finds them all.
        let (list, night) = shell.read_app(|app| {
            let sessions = &app.sessions;
            (
                sessions.list_of("night", Default::default()),
                sessions.place_of(id(open)).unwrap(),
            )
        });
        let mut known = |list: &crate::sessions::page::ListModel| {
            shell.read_app(|app| {
                let sessions = &app.sessions;
                (0..list.rows.len()).all(|row| {
                    let id = sessions.gv_list_id(list, row).unwrap();
                    list.row_of(sessions.place_of(id).unwrap()) == Some(row)
                })
            })
        };
        assert!(list.rows.len() == count && known(&list));
        let list = list.without(night);
        assert!(list.rows.len() == count - 1 && known(&list) && list.row_of(night).is_none());
        shell.type_text("night");
        let newest = format!("Session {count}:");
        assert!(rows(&mut shell)[0].1.starts_with(&newest));
        shell.press("pagedown pagedown");
        let scrolled = rows(&mut shell);
        assert!(!scrolled.is_empty() && !scrolled[0].1.starts_with(&newest));
        shell.press("pageup pageup enter");
        assert_eq!(shell.selected_session(), Some(id(count)));
        shell.press("ctrl-shift-p");
        shell.type_text("lantern");
        shell.press("enter");
        let next = count - 1;
        shell.expect_words(&format!("Session {next}: Night {next}"));
        assert_eq!(shell.selected_session(), Some(id(count)));
        shell.press("escape ctrl-\\");
        shell.expect_unclipped("Search the sessions");
        take_visits();
        shell.type_text("n");
        shell.settle();
        let keys = take_visits();
        shell.press("enter");
        assert_eq!(shell.selected_session(), Some(id(count)));
        (direct, keys)
    });
    eprintln!("Session search and keyboard visits: {costs:?}");
    assert!(
        costs
            .iter()
            .all(|(direct, keys)| direct.iter().all(|n| (9..=40).contains(n))
                && (1..200).contains(keys)),
        "session search and keyboard visits at 375 and 1,500 sessions: {costs:?}"
    );

    // A result at the foot of the page is behind the picker.
    let mut shell = Shell::new("session-picker-over-result", Seed::Campaign);
    weekly_sessions(&mut shell, 44);
    shell.click("Session");
    shell.open_session(Some(uuid::Uuid::from_u128(40)));
    plan_travel_on_new_day(&mut shell);
    let bar = shell.expect_unclipped("Window results");
    shell.capture_step("session-picker__before-result");
    shell.press("ctrl-shift-o");
    let list = shell.expect_unclipped("Session picker choices");
    assert!(list.intersects(&bar), "{list:?} must cross {bar:?}");
    shell.turn_wheel(list.center(), -5000.);
    let last = rows(&mut shell).pop().unwrap();
    shell.capture_step("session-picker__over-result");
    assert!(last.1.starts_with("Session 1: Night 1"));
    assert!(
        last.0.bottom() >= list.bottom() - crate::gui::theme::S,
        "{last:?} in {list:?}"
    );
}

/// Whether the second line of a list row shows a match: brighter words, and no box behind them.
fn paints_match(shell: &mut Shell, row: &str) -> bool {
    let row = shell.expect_unclipped(row);
    let picture = shell.screenshot();
    let c = crate::gui::theme::colors();
    let corner = gpui::point(row.left() + px(5.), row.center().y);
    let line = gpui::Bounds::from_corners(corner, row.bottom_right());
    let [r, g, b, _] = picture
        .get_pixel(f32::from(corner.x) as u32, f32::from(corner.y) as u32)
        .0;
    let ground = gpui::Hsla::from(gpui::rgb(u32::from_be_bytes([0, r, g, b])));
    shell.paints(&picture, line, c.text) && !shell.paints(&picture, line, ground.blend(c.found))
}

/// The list: search in names and words, keys, twins, and the row of the keyboard.
#[test]
fn the_list_finds_and_opens_sessions() {
    let mut shell = Shell::new("session-list", Seed::Campaign);
    new_session_on_page(&mut shell, TITLE);
    let folder = session_file(&mut shell).parent().unwrap().to_path_buf();
    let titled = |title: &str, id: u128, number: usize, file: &str, words: &str| {
        let text = format!(
            "---\nsession_id: {}\nsession_number: {number}\nsession_title: {title}\n\
             session_date: 2026-02-01\n---\n\n## What happened\n\n{words}\n",
            uuid::Uuid::from_u128(id)
        );
        std::fs::write(folder.join(file), text).unwrap();
    };
    let write = |id, number, file: &str, words: &str| titled("Mill", id, number, file, words);
    for number in 2..62 {
        write(number as u128, number, &format!("{number}.md"), "Lantern.");
    }
    let table = "| Who | Where |\n| --- | --- |\n| The ferryman | North |\n";
    write(70, 70, "Session 70.md", table);
    write(71, 70, "Session 70 (copy).md", "Gulls.");
    // A file that does not parse names its line, with the ways to the file.
    titled("The Road: to Emberfall", 72, 72, "Session 72.md", "Fog.");
    shell.refresh_sessions();
    shell.expect_words(
        "Session 72.md: The properties at the top of this note cannot be read (line 4). The file is safe.",
    );
    shell.expect_unclipped("Edit in Obsidian: Session 72.md");
    shell.expect_unclipped("Show file: Session 72.md");
    shell.capture("session-list__file-to-repair__1200x800");
    let aside = folder.with_file_name("Away");
    std::fs::rename(&folder, &aside).unwrap();
    shell.focus_window_again();
    expect_folder_warning(&mut shell, &folder);
    assert!(!shell.has_text(|words| words.contains("The file is safe.")));
    shell.expect_no_target("Edit in Obsidian: Session 72.md", "the folder is gone");
    shell.expect_no_target("Show file: Session 72.md", "the folder is gone");
    shell.expect_words(&format!("Session 1: {TITLE}"));
    shell.capture("session-list__folder-away__1200x800");
    std::fs::rename(&aside, &folder).unwrap();
    shell.focus_window_again();
    shell.expect_contains("The file is safe.");
    shell.expect_unclipped("Show file: Session 72.md");
    std::fs::remove_file(folder.join("Session 72.md")).unwrap();
    shell.refresh_sessions();
    shell.expect_no_target("Show file: Session 72.md", "the file is gone");
    // A session that does not open has them too, beside `Try again`.
    let copy = folder.join("Session 70 (copy).md");
    let words = std::fs::read(&copy).unwrap();
    std::fs::write(&copy, [0xff]).unwrap();
    shell.open_session(Some(uuid::Uuid::from_u128(71)));
    shell.expect_unclipped("Edit in Obsidian: Session 70 (copy).md");
    shell.expect_unclipped("Show file: Session 70 (copy).md");
    std::fs::write(&copy, words).unwrap();
    shell.click("Try again");
    shell.expect_words("Gulls.");
    // The list opens with the open session in view and the keyboard in its search.
    let old = uuid::Uuid::from_u128(9);
    shell.open_session(Some(old));
    shell.press("ctrl-\\");
    shell.expect_unclipped(&format!("id:session-row-{old}"));
    shell.type_text("lantern");
    shell.press("ctrl-\\");
    let search = |shell: &mut Shell| shell.read_app(|app| app.sessions.list_search.clone());
    let before = note_words(&mut shell);
    shell.type_text("Reeds.");
    assert_ne!(
        note_words(&mut shell),
        before,
        "the note has the keyboard again"
    );
    assert_eq!(search(&mut shell), "lantern");
    shell.press("ctrl-\\");
    shell.type_text("gulls");
    assert_eq!(search(&mut shell), "gulls", "its words are selected");
    let field = "Search the sessions";
    // The number comes first, then a title, then a text, each with the newest first. In a title the
    // start of a word comes before a part of one. Enter opens the best match.
    write(72, 72, "Session 72.md", "They meet on the road.");
    titled("The Lamp", 73, 73, "Session 73.md", "Fog.");
    titled("Clamp", 74, 74, "Session 74.md", "Fog.");
    shell.refresh_sessions();
    for (words, number) in [
        ("3", 3),
        ("#7", 7),
        ("session 4", 4),
        ("road", 1),
        ("lam", 73),
        ("lantern", 61),
    ] {
        shell.replace_in(field, words);
        shell.press("enter");
        let open = shell.read_app(|app| {
            let open = app
                .sessions
                .gv_selected()
                .and_then(|id| app.sessions.place_of(id));
            app.sessions.gv_notes()[open.unwrap()].number
        });
        assert_eq!(open, number, "{words}");
    }
    // All ranks in order, including ties, a word part and a date. The session
    // number wins over its occurrence in another label or in the date.
    let matches = |shell: &mut Shell, words| {
        shell.read_app(|app| {
            let sessions = &app.sessions;
            let found = sessions.list_of(words, Default::default());
            (0..found.rows.len())
                .map(|row| sessions.gv_list_id(&found, row).unwrap())
                .collect::<Vec<_>>()
        })
    };
    let ids = |numbers: &[u128]| {
        numbers
            .iter()
            .copied()
            .map(uuid::Uuid::from_u128)
            .collect::<Vec<_>>()
    };
    assert_eq!(matches(&mut shell, "LAM"), ids(&[73, 74]));
    assert_eq!(matches(&mut shell, "70 Mill"), ids(&[71, 70]));
    assert_eq!(matches(&mut shell, "2026 mill").len(), 63);
    let all = matches(&mut shell, " -- ");
    assert_eq!(all.len(), 66);
    assert_eq!(matches(&mut shell, "mill 2026"), all[2..all.len() - 1]);
    assert_eq!(
        matches(&mut shell, "lantern"),
        (2..62).rev().map(uuid::Uuid::from_u128).collect::<Vec<_>>()
    );
    // Compare the whole order with a direct reading of this small folder.
    let notes = shell.read_app(|app| app.sessions.gv_notes().to_vec());
    let bodies: Vec<_> = notes
        .iter()
        .map(|note| {
            let text = std::fs::read_to_string(&note.path).unwrap();
            crate::sessions::body_of(&text).to_lowercase()
        })
        .collect();
    for query in [
        " -- ",
        "3",
        "#7",
        "session 4",
        "lamp",
        "lam",
        "road",
        "lantern",
        "70 mill",
        "mill 2026",
        "mill 61",
        "01",
        "2026-02-01",
        "ferry mill",
        "gulls road",
    ] {
        let query = query.trim();
        let parts: Vec<_> = splat_content::matching::words(query).collect();
        let mut expected = Vec::new();
        for (note, body) in notes.iter().zip(&bodies) {
            let title = note.title.trim().to_lowercase();
            let label = note.label().to_lowercase();
            let number = query
                .strip_prefix("session")
                .unwrap_or(query)
                .trim_start_matches([' ', '#']);
            let fits = [title.as_str(), label.as_str()]
                .into_iter()
                .filter_map(|name| splat_content::matching::name_fit(name, query));
            let holds = |line: &str| parts.iter().all(|part| line.contains(part));
            let dated = format!("{label} {}", note.date);
            if !holds(&format!("{dated} {body}")) {
                continue;
            }
            let rank = if parts.is_empty() || number.parse() == Ok(note.number) {
                0
            } else if let Some((fit, _)) = fits.min() {
                1 + fit
            } else if holds(&label) {
                5
            } else if holds(&dated) {
                6
            } else {
                7
            };
            expected.push((rank, note.id));
        }
        expected.sort_by_key(|pair| pair.0);
        let ids: Vec<_> = expected.into_iter().map(|pair| pair.1).collect();
        assert_eq!(matches(&mut shell, query), ids, "{query}");
    }
    shell.replace_in(field, "session 70");
    let twin = |file: &str| format!("Session 70: Mill · 2026-02-01 · {file}");
    let (row, copy) = (twin("Session 70.md"), twin("Session 70 (copy).md"));
    shell.expect_unclipped(&row);
    shell.expect_unclipped(&copy);
    shell.replace_in(field, "ferryman");
    shell.expect_no_target(&copy, "it has other words");
    shell.expect_unclipped(&format!("{row} · The ferryman · North"));
    shell.capture("session-list__01-search__1200x800");
    shell.press("down enter");
    let ferry = Some(uuid::Uuid::from_u128(70));
    assert_eq!(shell.selected_session(), ferry);
    expect_table_caret(&mut shell, 1, 0, "ferryman");
    // The keyboard's row stays on its session while the list changes under it.
    shell.click(field);
    shell.press("down");
    write(
        80,
        80,
        "Session 80.md",
        "The night guard and the [[Reeds|ferryman]] **sleep**.",
    );
    write(71, 70, "Session 70 (copy).md", "The ferryman rows back.");
    shell.refresh_sessions();
    let guard = "Session 80: Mill · 2026-02-01 · …the";
    shell.expect_unclipped(&format!("{guard} ferryman sleep."));
    shell.expect_unclipped(&format!("{copy} · The ferryman rows back."));
    shell.press("enter");
    assert_eq!(shell.selected_session(), ferry);
    shell.replace_in(field, "reeds");
    shell.expect_unclipped(&format!("{guard} Reeds (ferryman) sleep."));
    // The row opens at the match that it shows and paints, not at a target that a link hides.
    let row = |number: usize, words: &str| format!("Session {number}: Mill · 2026-02-01 · {words}");
    let hidden = "Ask [him](World/Reeds.md) and [[Reeds]].";
    write(81, 81, "Session 81.md", hidden);
    write(82, 82, "Session 82.md", "The ferry man waits.");
    let rain = "雨".repeat(200);
    write(83, 83, "Session 83.md", &format!("{rain}水車"));
    let twice = "Ferry man or ferry-man?";
    write(84, 84, "Session 84.md", twice);
    shell.refresh_sessions();
    shell.click(&row(81, "…and Reeds."));
    let (note, words) = (note_handle(&mut shell), note_words(&mut shell));
    assert_eq!(
        shell.inspect(|cx| note.caret(cx)),
        words.rfind("Reeds").unwrap()
    );
    for narrow in [false, true] {
        if narrow {
            let split = shell.expect_unclipped("Resize sessions column").center();
            shell.drag(split, gpui::point(px(0.), split.y));
        }
        for (search, row) in [
            ("reeds", row(81, "…and Reeds.")),
            ("ferry-man", row(82, "The ferry man waits.")),
            ("水車", row(83, "…雨雨雨水車")),
        ] {
            shell.replace_in(field, search);
            assert!(paints_match(&mut shell, &row), "{row}");
        }
    }
    shell.capture("session-list__02-no-word-break__1200x800");
    // The row opens at a marked place.
    shell.replace_in(field, "ferry-man");
    let marked = crate::matching::marks(twice, &["ferry-man".to_owned()]);
    assert_eq!(marked, [0..5, 6..9, 13..22]);
    shell.click(&row(84, twice));
    let (note, words) = (note_handle(&mut shell), note_words(&mut shell));
    let caret = shell.inspect(|cx| note.caret(cx));
    assert_eq!(caret, words.find(twice).unwrap() + marked[0].start);
    shell.replace_in(field, "nothing here");
    shell.expect_words("No sessions match “nothing here”.");
    for clear in ["the button", "Escape"] {
        shell.replace_in(field, "nothing here");
        match clear {
            "Escape" => shell.press("escape"),
            _ => shell.click("Clear the search"),
        }
        let search = shell.read_app(|app| app.sessions.list_search.clone());
        assert_eq!(search, "", "{clear}");
    }
    shell.type_text("session 70");
    let copy = uuid::Uuid::from_u128(71);
    shell.click(&format!("id:session-row-{copy}"));
    shell.press("f2");
    assert_eq!(shell.session_form().owner(), Some(copy));
    shell.click("Cancel");
    shell.focus_note();
    shell.press("f2");
    assert_eq!(shell.session_form().owner(), Some(copy), "F2 from its note");
    shell.click("Cancel");
    shell.press("ctrl-\\");
    shell.expect_no_target(field, "the list folds");
    // The open session waits for a choice, and the search hides it. A refused Enter leaves the
    // keyboard at its row, and Down goes on from there.
    shell.press("ctrl-\\");
    set_note(&mut shell, "Mist.");
    write(71, 70, "Session 70 (copy).md", "Another version.");
    shell.press("ctrl-s");
    shell.replace_in(field, "Lantern");
    let row = format!("id:session-row-{copy}");
    shell.expect_no_target(&row, "the search hides the open session");
    shell.press("down down enter");
    assert_eq!(
        shell.selected_session(),
        Some(copy),
        "the choice comes first"
    );
    let active = |root: &crate::gui::SplatRoot| root.pages.sessions.list_keys.active(60);
    assert_eq!(shell.read(active), Some(2));
    shell.press("down");
    assert_eq!(shell.read(active), Some(3));
}

/// The same file name in two folders. Either note can keep this session's history.
#[test]
fn choose_which_session_file_keeps_the_history() {
    use std::fs;
    let views = crate::gui::harness::layouts("session-copies", Seed::Campaign, |shell| {
        new_session_on_page(shell, "Ford");
        set_note(shell, &long_note("## What happened\nA mark on the door."));
        shell.press("ctrl-s");
        let owner = shell.selected_session().unwrap();
        let file = session_file(shell);
        let name = file.file_name().unwrap().to_string_lossy();
        let other = format!("Chronicle/{name}");
        let copy = file.with_file_name("Chronicle").join(name.as_ref());
        fs::create_dir(copy.parent().unwrap()).unwrap();
        let first = fs::read_to_string(&file).unwrap();
        let second = first.replace("A mark on the door.", "The door fell.");
        assert_ne!(first, second);
        fs::write(&copy, &second).unwrap();
        shell.refresh_sessions();
        shell.capture_layout("session-copies");
        shell.expect_contains(&format!("You are editing {name}."));
        assert!(!shell.has_text(|words| words.contains(&format!("You are editing {other}."))));
        let separate = |path: &str| format!("Make {path} a separate session");
        let default = shell.expect_unclipped(&separate(&other));
        let alternate = shell.expect_unclipped(&separate(&name));
        shell.expect_unclipped(&format!("Show file: {other}"));
        shell.expect_unclipped(&format!("Show file: {name}"));
        assert!(default.top() < alternate.top(), "keep the known path first");
        let [keeps_file, keeps_copy] = [&*name, &other].map(|path| {
            let help = format!("{path} keeps the recordings, fights and Timeline events.");
            shell.expect_text(Query::from(&help))
        });
        let inside = [
            keeps_file.top() - default.bottom(),
            keeps_copy.top() - alternate.bottom(),
        ];
        let between = alternate.top() - keeps_file.bottom();
        let view = shell.expect_unclipped("Note text");
        shell.click_through(&["More actions for this session", "Delete session…"]);
        shell.capture_layout("session-copies-delete");
        shell.expect_unclipped("Keep the session");
        shell.expect_unclipped("Delete all files");
        shell.expect_words(&other);
        shell.expect_words(&name);
        shell.press("escape");
        for (path, kept) in [(&*name, &copy), (other.as_str(), &file)] {
            shell.click(&separate(path));
            let undo = format!("Undo separating {path}");
            shell.expect_unclipped(&undo);
            let owner_name = if kept == &copy { other.as_str() } else { &name };
            shell.expect_contains(&format!(
                "{path} is now a separate session. {owner_name} keeps the recordings"
            ));
            assert_eq!(shell.selected_session(), Some(owner));
            assert_eq!(&session_file(shell), kept);
            assert_eq!(note_words(shell).contains("The door fell."), kept == &copy);
            if kept == &copy {
                shell.capture_layout("session-copies-result");
            }
            shell.click(&undo);
            assert_eq!(fs::read_to_string(&file).unwrap(), first);
            assert_eq!(fs::read_to_string(&copy).unwrap(), second);
            assert_eq!(session_file(shell), file);
            assert!(note_words(shell).contains("A mark on the door."));
        }
        (
            view.size.height,
            alternate.top() - default.top(),
            inside,
            between,
        )
    });
    assert!(views.minimum.0 < views.narrow.0 && views.compact.0 < views.desktop.0);
    assert!(views.desktop.0 < views.tall.0 && views.tall.0 == views.full_4k.0);
    // In the narrow view the help moves below each choice.
    assert!(views.narrow.1 > views.desktop.1 && views.desktop.1 == views.full_4k.1);
    for (_, _, inside, between) in [views.minimum, views.narrow] {
        for gap in inside {
            assert!(
                gap >= px(0.) && gap < between,
                "help to its own action {gap:?}, to the next action {between:?}"
            );
        }
    }
    for (_, _, inside, _) in [views.compact, views.desktop, views.tall, views.full_4k] {
        assert!(
            inside.into_iter().all(|gap| gap < px(0.)),
            "help fits beside each choice"
        );
    }
}

#[test]
fn a_split_keeps_the_session_link_and_names_the_file_to_rename() {
    let mut shell = Shell::new("session-copy-link", Seed::Campaign);
    new_session_on_page(&mut shell, "Ford");
    let owner = shell.selected_session();
    shell.update_app(|app| {
        app.timeline.add(crate::timeline::Kind::Travel, owner);
        app.timeline.save();
        assert_eq!(app.timeline.error, None);
    });
    let file = session_file(&mut shell);
    let name = file.file_name().unwrap().to_string_lossy();
    let keep = file.with_file_name("Second.md");
    std::fs::copy(&file, &keep).unwrap();
    shell.refresh_sessions();
    // Both files are still reachable by name, but the folder cannot be listed.
    let folder = file.parent().unwrap();
    let separate = "Make Second.md a separate session";
    shell.expect_unclipped(separate);
    shell.expect_unclipped("Show file: Second.md");
    folder_mode(folder, 0o300);
    shell.focus_window_again();
    folder_mode(folder, 0o700);
    shell.expect_contains("Give your user account permission to read it.");
    shell.expect_no_target(separate, "an old list cannot offer a split");
    shell.expect_no_target("Show file: Second.md", "the folder could not be read");
    shell.expect_words("Session 1: Ford");
    shell.capture("session-copy-link__folder-unreadable__1200x800");
    shell.focus_window_again();
    shell.click(&format!("Make {name} a separate session"));
    assert_eq!(session_file(&mut shell), file);
    shell.expect_contains(&format!("Rename {name}"));
    shell.capture("session-copy-link__rename__1200x800");
    shell.expect_contains(
        "In Timeline.md, point each affected Session link to Second.md, which keeps the history.",
    );
    shell.expect_contains("Use [[Second]] without the folder.");
    let away = file.with_file_name("Crossing.md");
    std::fs::rename(&file, &away).unwrap();
    shell.refresh_sessions();
    shell.click("Make Crossing.md a separate session");
    assert_eq!(shell.selected_session(), owner);
    assert_eq!(session_file(&mut shell), keep);
}

/// Both Undo paths must keep a new session while its recording is live or saved.
#[test]
fn undo_of_a_split_keeps_the_recording() {
    let recording = |shell: &mut Shell| {
        new_session_on_page(shell, "Ford");
        let file = session_file(shell);
        let copy = file.with_file_name("Second.md");
        std::fs::copy(&file, &copy).unwrap();
        shell.refresh_sessions();
        shell.click("Make Second.md a separate session");
        let new = shell.read_app(|app| {
            app.sessions
                .gv_notes()
                .iter()
                .find(|note| note.path == copy)
                .unwrap()
                .id
        });
        shell.open_session(Some(new));
        shell.update_app(|app| app.processing.simulate_input("table.mic"));
        shell.click_through(&["Record", "Start recording"]);
        assert!(is_recording(shell));
        new
    };
    let mut screen = Shell::new("session-copy-hidden", Seed::Campaign);
    let id = recording(&mut screen);
    screen.click("DM screen");
    screen.press("ctrl-z");
    screen.expect_contains("Second.md is now a separate session.");
    screen.expect_contains("Press again to undo.");
    screen.press("ctrl-z");
    screen.settle();
    assert_eq!(screen.page(), Page::Screen);
    assert_eq!(screen.selected_session(), Some(id));
    assert!(is_recording(&mut screen));
    screen.expect_words("This session is recording. Stop the recording first.");
    screen.capture("session-copy-hidden__refused__1200x800");
    drop(screen);

    let views = crate::gui::harness::layouts("session-copy-recording", Seed::Campaign, |shell| {
        let new = recording(shell);
        shell.press("ctrl-z");
        shell.settle();
        assert_eq!(shell.selected_session(), Some(new));
        shell.expect_contains("This session is recording. Stop the recording first.");
        shell.click("Stop recording");
        shell.settle();
        assert!(!is_recording(shell));
        shell.update_app(|app| assert!(app.sessions.gv_end_play()));
        shell.settle();
        // The first refusal moved Undo into the pane. The two completed
        // actions are still available in the window.
        let compare = shell.has_target("Comparison session");
        shell.click("Recent actions");
        let previous = shell.expect_unclipped("Window results");
        let retry = shell.expect_unclipped("Undo separating Second.md");
        assert!(!previous.intersects(&retry));
        shell.click("Undo separating Second.md");
        shell.settle();
        assert_eq!(shell.selected_session(), Some(new));
        shell.expect_contains("Undo would leave a recording without its session.");
        shell.expect_contains(&format!("Second.md has recordings in Recordings/{new}."));
        shell.expect_contains("Session 1 - Ford.md keeps the recordings");

        // With Compare open the bar stood at the foot of the left column.
        // The longer refusal reaches it, so it closes. Reopen the same actions.
        if compare {
            shell.expect_no_target("Window results", "the pane needs the foot of both columns");
            shell.click("Recent actions");
        }
        let clear = |shell: &mut Shell| {
            use crate::gui::theme::{HAIRLINE_WIDTH, S};
            shell.settle();
            let result = shell.expect_unclipped("Window results");
            shell.expect_unclipped(Query::under("window-results", "Resume play"));
            shell
                .unique_text(|words, at| {
                    words.starts_with("Recording saved:") && result.contains(&at.center())
                })
                .expect("the saved recording in the result bar");
            let gap = HAIRLINE_WIDTH + S;
            let note = shell.expect_unclipped("Note text");
            let retry = shell.expect_unclipped("Undo separating Second.md");
            assert!(result.bottom() + gap <= retry.top());
            if compare {
                assert!(
                    result.right() + gap <= note.left(),
                    "{result:?} over {note:?}"
                );
            }
            for name in ["Note state", "id:session-source"] {
                let tools = shell.expect_unclipped(name);
                let fits = if compare {
                    result.right() + gap <= tools.left()
                } else {
                    result.bottom() + gap <= tools.top()
                };
                assert!(fits, "{result:?} over {name} at {tools:?}");
            }
            result
        };
        let bar = clear(shell);
        shell.pointer_batch(vec![crate::gui::harness::pointer::hover(bar.center())]);
        shell.capture_layout("session-copy-recording");
        assert_eq!(clear(shell), bar, "the result stays under the pointer");
        let note = shell.expect_unclipped("Note text");
        let height = if compare {
            note.size.height
        } else {
            bar.top() - note.top()
        };
        (compare, height)
    });
    // A wider page puts the results beside the draft. A taller one shows more lines.
    assert!(!views.minimum.0 && !views.narrow.0 && !views.compact.0);
    assert!(views.desktop.0 && views.tall.0 && views.full_4k.0);
    assert!(views.minimum.1 < views.compact.1 && views.compact.1 < views.desktop.1);
    assert!(views.narrow.1 <= views.desktop.1 && views.desktop.1 < views.tall.1);
    assert!(views.tall.1 <= views.full_4k.1);
}

/// Undo of a delete puts back the exact bytes. A file that a sync changed stays.
#[test]
fn session_delete_and_undo() {
    use splat_campaign::file_batch::trash::{TestTrash, set_test_trash};
    let mut shell = Shell::new("session-delete", Seed::Campaign);
    new_session_on_page(&mut shell, "Ford");
    shell.click("Events");
    shell.click_through(&["Rest", "Add long rest to Timeline"]);
    new_session(&mut shell, "Mill");
    new_session(&mut shell, "Gate");
    shell.update_app(|app| app.sessions.flush());
    let [ford, mill, gate] =
        ["Ford", "Mill", "Gate"].map(|title| shell.session_named(title).unwrap());
    let read = |path: &std::path::Path| std::fs::read(path).unwrap();
    let delete = |shell: &mut Shell, id: uuid::Uuid, item: &str| {
        shell.open_session(Some(id));
        shell.click_through(&["More actions for this session", item]);
    };
    let (undo_ford, undo_mill) = ("Undo delete Session 1: Ford", "Undo delete Session 2: Mill");
    shell.press("ctrl-\\");
    let row = format!("id:session-row-{}", mill.id);
    shell.click(&row);
    shell.press("f12");
    shell.press("shift-f10");
    for action in ["Rename…", "Copy link", "Edit in Obsidian", "Show file"] {
        shell.expect_unclipped(Query::menu(action));
    }
    shell.capture("session-delete__file-menu__1200x800");
    shell.press("escape ctrl-c");
    assert_eq!(shell.clipboard_text(), Some(format!("[[{}]]", mill.link())));
    for _ in 0..2 {
        assert_eq!(shell.selected_session(), Some(mill.id));
        let model = shell.update_app(|app| app.sessions.gv_list());
        let active = shell.read(|root| root.pages.sessions.list_keys.active(model.rows.len()));
        assert_eq!(
            shell.read_app(|app| app.sessions.gv_list_id(&model, active.unwrap())),
            Some(mill.id)
        );
        let middle = shell.expect_unclipped(&row).center();
        assert!(shell.expect_unclipped("Keyboard row").contains(&middle));
        shell.press("delete");
        assert!(!mill.path.exists() && ford.path.exists() && gate.path.exists());
        shell.press("ctrl-z");
    }
    shell.press("ctrl-\\");
    shell.open_session(Some(gate.id));
    shell.open_session(Some(ford.id));
    let ford_bytes = read(&ford.path);
    shell.type_in("Add a scene", "Meet the ferryman");
    shell.press("escape");
    // The last release that Mill's editor sees is of its own press.
    shell.open_session(Some(mill.id));
    shell.click("Note text");
    assert!(note_has_keyboard(&mut shell, false));
    shell.open_session(Some(ford.id));
    shell.click("More actions for this session");
    let item = shell.expect_bounds(Query::menu("Delete session"), "the item");
    let item = item.center();
    let place = |shell: &mut Shell| {
        shell.read_root_window(|root, window, cx| {
            let note = page_note_handle(root);
            (note.focused(window, cx), note.caret(cx))
        })
    };
    shell.click_at_count(item, 1);
    let before = place(&mut shell);
    shell.click_at_count(item, 2);
    let after = place(&mut shell);
    assert_eq!(
        after, before,
        "a double click on the item stays out of Mill"
    );
    shell.expect_contains("Its 1 Timeline event stays.");
    let trash = shell.home().join(".data/Trash/files");
    let gone = trash.join(ford.path.file_name().unwrap());
    assert!(!ford.path.exists() && read(&gone) == ford_bytes);
    assert_eq!(
        shell
            .read_app(|app| app.sessions.lost_scene(ford.id).map(str::to_owned))
            .as_deref(),
        Some("Meet the ferryman")
    );
    assert_eq!(shell.selected_session(), Some(mill.id), "the next row");
    shell.capture("session-delete__02-deleted__1200x800");
    shell.click_at(item);
    assert_ne!(place(&mut shell), before, "a new press there is Mill's");
    // A sync changes a session while the menu of its row is open.
    let gate_bytes = read(&gate.path);
    let synced = [gate_bytes.as_slice(), b"More words.\n"].concat();
    shell.press("ctrl-\\");
    shell.right_click(&format!("id:session-row-{}", gate.id));
    std::fs::write(&gate.path, &synced).unwrap();
    shell.refresh_sessions();
    shell.click(Query::menu("Delete session"));
    assert_eq!(std::fs::read(&gate.path).ok(), Some(synced));
    shell.expect_contains("The session files changed.");
    std::fs::write(&gate.path, &gate_bytes).unwrap();
    shell.press("ctrl-\\");
    // A sync changed the file after the read.
    let mill_bytes = read(&mill.path);
    let synced = b"---\nsession_id: 7\n---\n\nAnother note's words.\n";
    shell.update_and_notify(|root| {
        std::fs::write(&mill.path, synced).unwrap();
        let app = &mut root.app;
        let seen = app.sessions.session_files(mill.id);
        app.sessions.ask_to_delete(&app.timeline, mill.id, &seen);
    });
    assert_eq!(read(&mill.path), synced);
    shell.expect_contains("changed on disk");
    std::fs::write(&mill.path, &mill_bytes).unwrap();
    shell.refresh_sessions();
    // Another session's delete keeps this Undo. A file at the old path holds it back.
    delete(&mut shell, mill.id, "Delete session");
    shell.click("1 older result");
    std::fs::write(&ford.path, "Other words.\n").unwrap();
    shell.click(undo_ford);
    assert_eq!(read(&ford.path), b"Other words.\n");
    shell.expect_contains("already exists. No file was replaced.");
    std::fs::remove_file(&ford.path).unwrap();
    shell.click(undo_ford);
    assert!(read(&ford.path) == ford_bytes && !gone.exists() && !mill.path.exists());
    assert_eq!(shell.selected_session(), Some(ford.id));
    shell.click("Add a scene");
    shell.press("ctrl-a ctrl-c escape");
    assert_eq!(shell.clipboard_text().as_deref(), Some("Meet the ferryman"));
    shell.press("ctrl-z");
    assert_eq!(
        std::fs::read(&mill.path).ok(),
        Some(mill_bytes.clone()),
        "the deleted session returns"
    );
    // Three files with one id. The second changes and the third must stay untouched.
    let archive = mill.path.with_file_name("Archive");
    std::fs::create_dir(&archive).unwrap();
    let name = mill.path.file_name().unwrap().to_str().unwrap();
    let copy = archive.join(name);
    let extra = archive.join("Earlier.md");
    std::fs::write(&copy, &mill_bytes).unwrap();
    std::fs::write(&extra, &mill_bytes).unwrap();
    shell.refresh_sessions();
    let note = shell.session_named("Mill").unwrap();
    let (first, second) = (note.path, note.also[0].clone());
    let third = &note.also[1];
    delete(&mut shell, mill.id, "Delete session…");
    for path in [name, &format!("Archive/{name}"), "Archive/Earlier.md"] {
        shell.expect_words(path);
    }
    shell.capture("session-delete__01-ask__1200x800");
    std::fs::write(&second, "The copy's words, changed.\n").unwrap();
    shell.click("Delete all files");
    assert!(!first.exists() && second.exists());
    shell.expect_contains("Deleted 1 of 3 files");
    shell.read_app(|app| {
        let sessions = &app.sessions;
        assert!(sessions.acts.refusal().is_none());
        let result = sessions.acts.of(mill.id).unwrap();
        assert_eq!(result.attention, Some(crate::design::Tone::Warning));
        assert!(result.words.contains("changed on disk"));
        for path in [&second, third] {
            assert!(result.words.contains(&sessions.relative_file(path)));
        }
    });
    assert_eq!(read(third), mill_bytes);
    shell.capture("session-delete__partial__1200x800");
    shell.click(undo_mill);
    assert_eq!(read(&first), mill_bytes);
    assert_eq!(read(&second), b"The copy's words, changed.\n");
    assert_eq!(read(third), mill_bytes);
    std::fs::write(&second, &mill_bytes).unwrap();
    std::fs::remove_file(&extra).unwrap();
    shell.refresh_sessions();
    let note = shell.session_named("Mill").unwrap();
    let (first, second) = (note.path, note.also[0].clone());
    delete(&mut shell, mill.id, "Delete session…");
    shell.click("Delete all files");
    assert!(!first.exists() && !second.exists());
    std::fs::write(&second, "In the way.\n").unwrap();
    shell.click(undo_mill);
    assert!(first.exists() && read(&second) == b"In the way.\n");
    std::fs::remove_file(&second).unwrap();
    shell.click(undo_mill);
    assert_eq!(read(&second), mill_bytes, "the second press takes the rest");
    std::fs::remove_file(&copy).unwrap();
    shell.refresh_sessions();
    // Play that waits goes with its note and comes back with it, until another session is played.
    let restart = |mut shell: Shell, id: uuid::Uuid| {
        shell.open_session(Some(id));
        shell.click_through(&["Play session", "Prep"]);
        shell.reopen("session-delete")
    };
    let mut shell = restart(shell, mill.id);
    set_test_trash(TestTrash {
        data: Some(shell.home().join(".data")),
        top: None,
    });
    delete(&mut shell, mill.id, "Delete session");
    shell.expect_no_target("Resume session", "the DM deleted it");
    shell.press("ctrl-z");
    assert_eq!(shell.selected_session(), Some(mill.id));
    shell.expect_unclipped("Resume session");
    // A key never deletes a note.
    shell.press("ctrl-shift-z");
    shell.expect_contains("Nothing more to redo.");
    assert!(mill.path.exists() && shell.has_target("Resume session"));
    delete(&mut shell, mill.id, "Delete session");
    shell.open_session(Some(ford.id));
    shell.click_through(&["Play session", "DM screen", "End play", "Recent actions"]);
    shell.click(undo_mill);
    assert_eq!(shell.selected_session(), Some(mill.id));
    shell.expect_no_target("Resume session", "another session was played");
    // Play that ends after a restart leaves the same steps.
    let mut shell = restart(shell, ford.id);
    shell.click_through(&["DM screen", "End play"]);
    shell.expect_unclipped("Write what happened");
    // A disk with no Trash asks first.
    let data = Some(shell.home().join(".data"));
    set_test_trash(TestTrash::default());
    delete(&mut shell, gate.id, "Delete session");
    shell.expect_contains("This disk has no Trash");
    shell.expect_unclipped("Delete for good");
    shell.click("Keep the session");
    assert!(gate.path.exists());
    set_test_trash(TestTrash { data, top: None });
    // The last delete keeps its Undo on the empty page. A search does not open a hidden note.
    shell.choose_menu("Left panel view", "All sessions");
    shell.type_in("Search the sessions", "Gate");
    delete(&mut shell, gate.id, "Delete session");
    assert_eq!(shell.selected_session(), None);
    shell.click("Clear session search");
    for id in [mill.id, ford.id] {
        delete(&mut shell, id, "Delete session");
    }
    shell.expect_contains("No session notes yet");
    shell.expect_contains("Splat reads them from Sessions.");
    shell.expect_no_target("Write what happened", "the evening of a deleted session");
    shell.capture("session-delete__03-empty-undo__1200x800");
    // The page names the folder that Splat reads, and not a name that the DM did not save yet.
    shell.expect_unclipped("Edit session folder");
    shell.update_and_notify(|root| root.app.sessions.set_folder_text("Other"));
    shell.expect_contains("Splat reads them from Sessions.");
    // A change of the folder that fails says nothing about the notes.
    std::fs::write(ford.path.with_file_name("Taken"), "").unwrap();
    shell.update_and_notify(|root| {
        let sessions = &mut root.app.sessions;
        sessions.set_folder_text("Sessions/Taken/Here");
        sessions.folder_act(&root.app.timeline, crate::sessions::page::FolderAct::Move);
        assert!(sessions.folder_problem().is_some());
    });
    shell.expect_contains("No session notes yet");
    std::fs::remove_file(ford.path.with_file_name("Taken")).unwrap();
    // One file that Splat cannot read holds the change, and the reason names it.
    let bad = ford.path.with_file_name("Bad.md");
    std::fs::write(&bad, [0xff, 0xfe, b'\n']).unwrap();
    shell.update_and_notify(|root| {
        let sessions = &mut root.app.sessions;
        sessions.set_folder_text("Other");
        sessions.folder_act(&root.app.timeline, crate::sessions::page::FolderAct::Move);
        let why = sessions.folder_problem().unwrap();
        assert!(
            why.starts_with("Not changed. Splat cannot read Bad.md as text."),
            "{why}"
        );
    });
    std::fs::remove_file(&bad).unwrap();
    shell.update_app(|app| app.sessions.discard_folder());
    // Notes can stand in a folder that Splat cannot list.
    let shut = ford.path.with_file_name("Shut");
    std::fs::create_dir(&shut).unwrap();
    folder_mode(&shut, 0o300);
    shell.refresh_sessions();
    folder_mode(&shut, 0o700);
    shell.expect_contains("No session notes found");
    shell.expect_contains("Give your user account permission to read it.");
    shell.capture("session-delete__04-folder-not-read__1200x800");
    shell.expect_unclipped("New session");
    std::fs::remove_dir(&shut).unwrap();
    shell.refresh_sessions();
    shell.expect_contains("No session notes yet");
    shell.click(undo_ford);
    assert_eq!(read(&ford.path), ford_bytes);
    let resumes = shell.read_app(|app| {
        let mut acts = app.sessions.acts_here();
        acts.any(|act| act.undo.as_deref() == Some("Resume play"))
    });
    assert!(resumes, "the end of play keeps its Undo");

    // When two sessions have the same file name, the copied link must open the chosen file.
    let folder = ford.path.parent().unwrap();
    let twins = [("Arc1", mill.id, mill_bytes), ("Arc2", gate.id, gate_bytes)];
    for (arc, _, bytes) in &twins {
        std::fs::create_dir(folder.join(arc)).unwrap();
        std::fs::write(folder.join(arc).join("Ford.md"), bytes).unwrap();
    }
    shell.refresh_sessions();
    shell.reload_index(None);
    let index = shell.read_app(|app| app.lookup.index().unwrap());
    for (arc, id, _) in twins {
        shell.right_click(&format!("id:session-row-{id}"));
        shell.click(Query::menu("Copy link"));
        let link = shell.clipboard_text().unwrap();
        let (_, _, target) = crate::world::visible_links(&link).next().unwrap();
        let crate::world::Go::Item(at, None) = index.resolve_link(&target, None) else {
            panic!("expected a single destination for {link}");
        };
        let opened = shell.campaign().path.join(&index.items[at].entry.path);
        assert_eq!(opened, folder.join(arc).join("Ford.md"), "{link}");
    }
}

#[test]
fn matching_scene_starts_keep_their_owners_in_both_menus() {
    let mut shell = Shell::sized("session-scene-owners", Seed::Campaign, 960., 640.);
    shell.screen_reader();
    shell.block_campaign_drafts();
    let scenes = [("The South Gate", "toll"), ("The Last Ferry", "cargo")];
    let mut drafts = Vec::new();
    for (title, clue) in scenes {
        new_session_on_page(&mut shell, title);
        if !shell.has_target("Add a scene") {
            shell.click("Events");
        }
        let words = format!("Ask the ferryman what he remembers about the {clue}");
        shell.type_in("Add a scene", &words);
        let number = drafts.len() + 1;
        let label = format!("Session {number}: {title} · …about the {clue} · Session");
        drafts.push((shell.selected_session().unwrap(), label, words));
    }
    shell.click("World");
    shell.update_and_notify(crate::gui::SplatRoot::checkpoint);
    assert!(shell.read_app(|app| app.blocked_switch().is_some()));
    for (at, menu) in ["id:rail-saved-drafts-trigger", "id:active-campaign"]
        .into_iter()
        .enumerate()
    {
        shell.click(menu);
        for (_, label, _) in &drafts {
            shell.expect_unclipped(label);
            shell.accessible("MenuItem", label);
        }
        shell.capture_step(&format!("session-scene-owners__menu-{at}"));
        let (session, label, words) = &drafts[at];
        if at == 0 {
            shell.click(label);
        } else {
            shell.press("home");
            if !shell.focused_names().contains(label) {
                shell.press("down");
            }
            shell.expect_focus(label);
            shell.press("enter");
        }
        assert_eq!(shell.selected_session(), Some(*session));
        shell.expect_unclipped(SCENE_FIELD);
        shell.read_app(|app| {
            assert_eq!(app.sessions.scene_field(), Some((*session, words.as_str())))
        });
        shell.click("World");
    }
}

#[test]
fn a_parked_scene_can_be_read_while_the_session_folder_is_away() {
    use std::fs;
    let views = crate::gui::harness::layouts("session-scene-offline", Seed::Campaign, |shell| {
        shell.click("Session");
        fixture_session(shell, "Ford");
        let note = shell.session_named("Ford").unwrap();
        let before = fs::read(&note.path).unwrap();
        let folder = note.path.parent().unwrap();
        let away = folder.with_file_name("Away");
        let words = format!(
            "Find the ferryman. {}Ask about the bell.",
            "The last boat left the north bank before the storm. ".repeat(110)
        );
        if !shell.has_target("Add a scene") {
            shell.click("Events");
        }
        shell.click("Add a scene");
        shell.insert_text(&words);
        shell.press("escape");
        shell.expect_no_target(SCENE_FIELD, "the field was parked");
        fs::rename(folder, &away).unwrap();
        shell.refresh_sessions();
        shell.click("id:rail-saved-drafts-trigger");
        shell.click_starting("Review Find the ferryman.");
        shell.expect_contains("Splat cannot read the session folder.");
        shell.expect_contains("Session 1: Ford");
        shell.expect_contains(&note.id.to_string());
        shell.expect_no_target("Discard draft", "a failed scan does not prove deletion");
        shell.expect_no_target(SCENE_FIELD, "review cannot submit a scene");
        shell.capture_layout("session-scene-offline");
        let copy = shell.expect_unclipped("Copy draft");
        let start = shell.expect_text(Query::from(&words));
        shell.click("Copy draft");
        shell.expect_clipboard(
            &words,
            "copy the entire line, including the part below the fold",
        );
        shell.press("escape");
        assert!(!folder.exists());
        fs::rename(&away, folder).unwrap();
        shell.refresh_sessions();
        shell.click("id:rail-saved-drafts-trigger");
        shell.click_starting("Find the ferryman.");
        shell.read_app(|app| {
            assert_eq!(app.sessions.scene_field(), Some((note.id, words.as_str())))
        });
        assert_eq!(fs::read(&note.path).unwrap(), before);
        (copy.top() - start.top(), start.size.width)
    });
    assert!(views.minimum.0 < views.compact.0 && views.compact.0 < views.desktop.0);
    assert!(views.desktop.0 < views.tall.0);
    // The review keeps its reading width, even at 4K.
    assert_eq!(views.narrow.1, views.full_4k.1);
}

/// A deleted note can come back after the Undo history is gone.
#[test]
fn scene_drafts_outlast_both_kinds_of_session_delete() {
    use splat_campaign::file_batch::trash::{TestTrash, set_test_trash};

    const NAME: &str = "session-delete-scenes";
    let mut shell = Shell::new(NAME, Seed::Campaign);
    new_session_on_page(&mut shell, "Ford");
    shell.click("Events");
    shell.type_in("Add a scene", "Meet the ferryman");
    shell.press("escape");
    new_session(&mut shell, "Mill");
    shell.type_in("Add a scene", "Find the miller");
    shell.press("escape");
    shell.update_app(|app| app.sessions.flush());
    let ford = shell.session_named("Ford").unwrap();
    let mill = shell.session_named("Mill").unwrap();
    let bytes = std::fs::read(&ford.path).unwrap();
    shell.open_session(Some(ford.id));
    shell.click_through(&["More actions for this session", "Delete session"]);
    assert!(!ford.path.exists());
    set_test_trash(TestTrash::default());
    shell.open_session(Some(mill.id));
    shell.click_through(&[
        "More actions for this session",
        "Delete session",
        "Delete for good",
    ]);
    assert!(!mill.path.exists());

    let mut shell = shell.reopen(NAME);
    for (id, words) in [(ford.id, "Meet the ferryman"), (mill.id, "Find the miller")] {
        let lost = shell.read_app(|app| app.sessions.lost_scene(id).map(str::to_owned));
        assert_eq!(lost.as_deref(), Some(words));
    }
    shell.click("id:rail-saved-drafts-trigger");
    shell.click_starting("Review Find the miller · Session");
    let label = format!(
        "Scene · Find the miller · Session 2 - Mill.md · {}",
        mill.id
    );
    shell.expect_words(&label);
    shell.click("Discard draft");
    shell.expect_unclipped(&format!("Undo discard of {label}"));
    shell.expect_unclipped(&format!("Discarded the draft of “{label}”."));
    shell.click(&format!("Undo discard of {label}"));
    shell.click("id:rail-saved-drafts-trigger");
    shell.click_starting("Review Find the miller · Session");
    shell.click_through(&["Discard draft", "id:close-draft-review"]);
    let mut shell = shell.reopen(NAME);
    assert!(shell.read_app(|app| app.sessions.lost_scene(mill.id).is_none()));
    std::fs::write(&ford.path, &bytes).unwrap();
    shell.refresh_sessions();
    shell.click("id:rail-saved-drafts-trigger");
    shell.click_starting("Meet the ferryman · Session");
    assert_eq!(shell.selected_session(), Some(ford.id));
    shell.click(SCENE_FIELD);
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard("Meet the ferryman", "the other draft survived the discard");
    assert_eq!(
        std::fs::read(&ford.path).unwrap(),
        bytes,
        "recovery did not add the scene"
    );
}

#[test]
fn the_vault_preview_uses_the_properties_the_notes_keep() {
    let mut shell = Shell::new("vault-preview", Seed::Campaign);
    let folder = shell.campaign().path.join("Sessions");
    std::fs::create_dir_all(&folder).unwrap();
    let mill = folder.join("Session 2 - Mill 2024-03-12.md");
    let front = "---\n\"session_title\": The flood # keep\nsession_number: 17\nsession_date : 2025-01-03\nmood:   grim\n";
    let original = format!("{front}---\nThe wheel stopped.\n");
    std::fs::write(&mill, &original).unwrap();
    std::fs::write(folder.join("Session 17 - Ford.md"), "A crossing.").unwrap();
    std::fs::write(folder.join("Session 9 - Gate.md"), "Closed.").unwrap();
    std::fs::write(folder.join("House rules.md"), "No flanking.").unwrap();
    shell.refresh_sessions();
    shell.show_page(Page::Sessions);
    shell.screen_reader();
    for (file, detail) in [
        (
            "Session 2 - Mill 2024-03-12.md",
            "Session 17 · twice · 2025-01-03 · The flood",
        ),
        ("Session 9 - Gate.md", "Session 9 · No date · Gate"),
        ("House rules.md", "World note"),
    ] {
        assert_eq!(
            shell.accessible("ListBoxOption", file)["description"],
            detail,
            "{file}"
        );
    }
    shell.expect_words("The flood");
    shell.expect_words("2025-01-03");
    let twice = shell
        .texts()
        .into_iter()
        .filter(|(word, _)| word == "17 · twice")
        .count();
    assert_eq!(twice, 2);
    let top =
        |shell: &mut Shell, title: &str| shell.text_bounds(|word| word == title).unwrap().top();
    assert!(top(&mut shell, "Gate") < top(&mut shell, "The flood"));
    shell.capture("vault-preview__properties__1200x800");
    shell.click("Use 3 numbered notes as sessions");
    vault_written(&mut shell);
    let saved = std::fs::read_to_string(&mill).unwrap();
    assert!(saved.starts_with(front), "{saved}");
    let note = shell.session_named("The flood").unwrap();
    assert_eq!((note.number, &*note.date), (17, "2025-01-03"));
    shell.click("Undo use as sessions");
    vault_written(&mut shell);
    assert_eq!(std::fs::read_to_string(&mill).unwrap(), original);
}

#[test]
fn a_vault_refusal_distinguishes_files_with_the_same_name() {
    let mut shell = Shell::new("vault-folders", Seed::Campaign);
    let folder = shell.campaign().path.join("Sessions");
    let north = folder.join("North/Session 1 - Harbor.md");
    let south = folder.join("South/Session 1 - Harbor.md");
    outside::create(&north, "Pier.\n").unwrap();
    outside::create(&south, "Ferry.\n").unwrap();
    shell.refresh_sessions();
    shell.show_page(Page::Sessions);
    shell.click("Use 2 numbered notes as sessions");
    vault_written(&mut shell);
    let pier = std::fs::read(&north).unwrap();
    let ferry = std::fs::read(&south).unwrap();
    let undo = "Undo use as sessions";
    outside::write(&south, [&ferry[..], b"From another editor.\n"].concat()).unwrap();
    shell.click(undo);
    shell.expect_contains("South/Session 1 - Harbor.md changed on disk.");
    assert_eq!(std::fs::read(&north).unwrap(), pier);
    outside::write(&south, &ferry).unwrap();
    shell.click(undo);
    assert_eq!(std::fs::read_to_string(&north).unwrap(), "Pier.\n");

    outside::write(&north, "Crossing.\n").unwrap();
    shell.press("ctrl-shift-z");
    shell.settle();
    shell.expect_contains("North/Session 1 - Harbor.md changed on disk.");
    assert!(!shell.has_text(|words| words.contains("Sessions/North/")));
    assert_eq!(std::fs::read_to_string(&south).unwrap(), "Ferry.\n");
    shell.refresh_sessions();
    let preview = shell.read_app(|app| app.sessions.old_notes().clone());
    outside::write(&south, "High tide.\n").unwrap();
    shell.update_app(|app| app.sessions.use_reviewed(preview));
    shell.settle();
    shell.expect_contains("South/Session 1 - Harbor.md changed on disk.");
    shell.click("Use the rest as sessions");
    vault_written(&mut shell);
    let id = shell.read_app(|app| {
        app.sessions
            .gv_notes()
            .iter()
            .find(|note| note.path == south)
            .unwrap()
            .id
    });
    shell.open_session(Some(id));
    set_note(&mut shell, "The tide fell.\n");
    shell.press("ctrl-s");
    shell.click(undo);
    shell.expect_contains("South/Session 1 - Harbor.md has new words since then.");
    assert!(
        std::fs::read_to_string(&south)
            .unwrap()
            .ends_with("The tide fell.\n")
    );
}

/// Notes from before Splat become sessions on one press, and one Undo gives the exact files back.
#[test]
fn the_notes_of_a_vault_become_sessions() {
    const USE: &str = "Use 2 numbered notes as sessions";
    const UNDO: &str = "Undo use as sessions";
    // Line endings, a property of the DM, a file that is no session and one that is Splat's own.
    let files = [
        (
            "Session 1 - The Mill.md",
            "# The Mill\r\n\r\nThe wheel stopped.\r\n",
        ),
        (
            "Session 2 2024-03-12.md",
            "---\ntags: [kaun]\nmood:   grim # mine\n---\nThe bell rang.\n",
        ),
        ("House rules.md", "No flanking.\n"),
        (
            "Old timeline.md",
            "---\ntimeline_version: 3\n---\n\n## Day 1\n",
        ),
    ];
    let vault = |shell: &mut Shell| {
        let folder = shell.campaign().path.join("Sessions");
        std::fs::create_dir_all(&folder).unwrap();
        for (name, words) in files {
            std::fs::write(folder.join(name), words).unwrap();
        }
        shell.refresh_sessions();
        folder
    };
    let read = |folder: &std::path::Path| {
        files.map(|(name, _)| std::fs::read_to_string(folder.join(name)).unwrap())
    };
    let before = files.map(|(_, words)| words.to_owned());
    let views = crate::gui::harness::layouts("vault-sessions-page", Seed::Campaign, |shell| {
        let folder = vault(shell);
        (0..60).for_each(|n| std::fs::write(folder.join(format!("Place {n}.md")), "").unwrap());
        let arc = folder.join("Arc 1 - The long road to the gates of Kaun");
        std::fs::create_dir_all(&arc).unwrap();
        std::fs::write(arc.join("Oaths.md"), "").unwrap();
        let treaty = "Treaty between the riverside cities of Kaun and the seven northern kingdoms over the tribute of the pearl divers at Low Quay";
        std::fs::write(arc.join(format!("{treaty}.md")), "").unwrap();
        let long = "Barges on the road to Kaun.md";
        std::fs::write(folder.join(long), "").unwrap();
        shell.refresh_sessions();
        shell.show_page(Page::Sessions);
        shell.expect_words("2 notes in Sessions are not sessions yet");
        for words in [
            "Session 1 - The Mill.md",
            "The Mill",
            "No date",
            "2024-03-12",
        ] {
            shell.expect_words(words);
        }
        for words in ["House rules.md", "World note"] {
            shell.expect_words(words);
        }
        assert!(!shell.has_text(|text| text.contains("Old timeline")));
        shell.expect_unclipped("New session");
        let use_notes = shell.expect_unclipped(USE);
        let list = shell.expect_unclipped("Notes in the session folder");
        let whole = shell.whole_rows("old-note:");
        let row = shell
            .expect_unclipped("Session 1 - The Mill.md")
            .size
            .height;
        let viewport = shell.read(|root| {
            root.pages
                .sessions
                .old_keys
                .scroll()
                .0
                .borrow()
                .base_handle
                .bounds()
        });
        assert_eq!(viewport.size.height, row * whole as f32);
        assert!(list.bottom() <= use_notes.top());
        assert!(
            shell.size().height - use_notes.bottom() < row * 2.,
            "{list:?}, {use_notes:?}"
        );
        shell.capture_layout("vault-sessions__01-offer");
        let mut left = |words: &str| shell.text_bounds(|text| text == words).unwrap().left();
        for (head, cell) in [
            ("Date", "2024-03-12"),
            ("Title", "The Mill"),
            ("File", "House rules.md"),
        ] {
            assert!((left(head) - left(cell)).abs() < px(1.), "{head}");
        }
        let drawn = shell.drawn_words();
        assert!(drawn.iter().any(|(words, _)| words.ends_with("Oaths.md")));
        assert!(drawn.iter().any(|(words, _)| words == long), "{drawn:?}");
        let treaty = drawn
            .iter()
            .find(|(words, _)| words.starts_with("Treaty"))
            .unwrap();
        let full_title = drawn
            .iter()
            .any(|(words, _)| words == "Barges on the road to Kaun");
        let full_path = drawn
            .iter()
            .any(|(words, _)| words.starts_with("Arc 1") && words.ends_with("Oaths.md"));
        let texts = shell.texts();
        let count = texts
            .iter()
            .filter(|(text, _)| text == "World note")
            .count();
        // The action still names the eligible files when only World notes are in view.
        shell.screen_reader();
        shell.click("House rules.md");
        shell.press("home");
        shell.press("pagedown");
        shell.settle();
        let next = shell.read_app(|app| app.sessions.old_notes().rows[whole].file.clone());
        shell.expect_accessible_focus(&next);
        let row = shell.expect_unclipped(&next);
        assert!(
            shell
                .expect_unclipped("Keyboard row")
                .contains(&row.center())
        );
        shell.press("end");
        shell.settle();
        shell.expect_unclipped("Place 9.md");
        assert!(!shell.shows_text("Session 1 - The Mill.md"));
        shell.expect_unclipped(USE);
        assert!(shell.drawn_words().iter().any(|(text, _)| text == USE));
        shell.capture_layout("vault-sessions__scrolled");
        (count, treaty.0.chars().count(), full_title && full_path)
    });
    assert!(views.compact.2, "the full title and path at 1200 × 800");
    assert!(
        views.compact.1 < views.desktop.1 && views.desktop.1 < views.full_4k.1,
        "{views:?}"
    );
    let rows = views.map(|view| view.0);
    assert!(rows.minimum < rows.compact && rows.compact < rows.desktop);
    assert!(
        rows.minimum < rows.narrow && rows.desktop < rows.tall,
        "{rows:?}"
    );
    assert!(rows.desktop < rows.full_4k, "height shows more notes");

    let mut shell = Shell::new("vault-sessions", Seed::Campaign);
    let folder = vault(&mut shell);
    // The first new session follows them, also when the DM does not use them.
    shell.show_page(Page::Sessions);
    shell.click("New session");
    assert_eq!(shell.session_form().number, "3");
    shell.press("escape");
    assert_eq!(read(&folder), before, "Splat writes only on the press");
    shell.click(USE);
    shell.settle();
    shell.expect_words("2 notes are now sessions.");
    assert!(note_has_keyboard(&mut shell, false));
    shell.capture("vault-sessions__02-used__1200x800");
    let facts = shell.read_app(|app| {
        let notes = app.sessions.gv_notes().iter();
        let facts = notes.map(|note| (note.number, note.title.clone(), note.date.clone()));
        facts.collect::<Vec<_>>()
    });
    let fact = |number, title: &str, date: &str| (number, title.to_owned(), date.to_owned());
    assert_eq!(facts, [fact(2, "", "2024-03-12"), fact(1, "The Mill", "")]);
    let after = read(&folder);
    assert!(
        after[0].ends_with("---\n# The Mill\n\nThe wheel stopped.\n"),
        "{after:?}"
    );
    assert!(after[1].starts_with("---\ntags: [kaun]\nmood:   grim # mine\nsession_id: "));
    assert!(after[1].ends_with("---\nThe bell rang.\n"));
    assert_eq!(after[2..], before[2..]);

    // A file that changed after the act stops the whole Undo.
    let mill = folder.join(files[0].0);
    std::fs::write(&mill, format!("{}More.\n", after[0])).unwrap();
    // A form on another page keeps the keyboard and shows the reason for refusing Undo.
    shell.expect_index();
    shell.show_page(Page::World);
    shell.press("ctrl-n");
    shell.expect_focus("Name");
    shell.press("ctrl-z");
    shell.expect_contains("2 notes are now sessions. Press again to undo.");
    shell.press("ctrl-z");
    shell.settle();
    assert_eq!(shell.page(), Page::World);
    shell.expect_focus("Name");
    shell.expect_contains("Session 1 - The Mill.md changed on disk.");
    shell.expect_contains("No note changed.");
    assert_eq!(read(&folder)[1], after[1]);
    shell.capture("vault-sessions__hidden-form__1200x800");
    shell.press("escape");
    shell.show_page(Page::Sessions);
    shell.click(UNDO);
    shell.expect_contains("Session 1 - The Mill.md changed on disk.");
    shell.expect_contains("No note changed.");
    assert_eq!(read(&folder)[1], after[1]);
    std::fs::write(&mill, &after[0]).unwrap();

    // One file that fails keeps the others too.
    let fail_read = splat_campaign::file_batch::fail_read;
    let bell = folder.join(files[1].0);
    for failing in [&mill, &bell] {
        fail_read(Some(failing));
        shell.click(UNDO);
        fail_read(None);
        assert_eq!(read(&folder), after, "{failing:?}");
    }

    // Splat wrote the bell again, with the same words at the end.
    for words in ["The bell rang.\nx", "The bell rang.\n"] {
        set_note(&mut shell, words);
        shell.press("ctrl-s");
        assert!(read(&folder)[1].ends_with(words));
        if words.ends_with('x') {
            // No other program changed the file, so the reason names the new words.
            shell.click(UNDO);
            shell.expect_contains("Session 2 2024-03-12.md has new words since then.");
        }
    }
    shell.click(UNDO);
    assert_eq!(read(&folder), before);

    // Redo gives the same ids, so what the DM did with a session finds it again.
    shell.press("ctrl-shift-z");
    assert_eq!(read(&folder), after);
    let session = shell.selected_session();
    shell.click("Play session");
    shell.update_app(|app| assert!(app.sessions.explicit_play() == session));
    shell.show_page(Page::Sessions);
    let refused = undo_use(&mut shell, |_| ());
    assert_eq!(refused.as_deref(), Some("End play to undo."));
    assert_eq!(read(&folder), after);
    shell.click("End play");
    assert_eq!(undo_use(&mut shell, |_| ()), None);
    assert_eq!(read(&folder), before, "Undo after play");
    shell.expect_unclipped(USE);

    // A write that fails leaves every note as it was.
    shell.refresh_sessions();
    fail_read(Some(&bell));
    shell.update_app(|app| app.sessions.use_old_notes());
    fail_read(None);
    shell.expect_contains("No note changed.");
    assert_eq!(read(&folder), before);

    // A file that changed after Splat read it keeps its words, and the offer comes again for it.
    let outside = "# The Mill\nThe wheel turned again.\n";
    std::fs::write(&mill, outside).unwrap();
    shell.update_app(|app| app.sessions.use_old_notes());
    shell.expect_contains("Session 1 - The Mill.md changed on disk.");
    assert_eq!(std::fs::read_to_string(&mill).unwrap(), outside);
    shell.expect_contains("1 note is now a session.");
    // The message about the play is there too. The bar stands above both and leaves the button free.
    let bar = shell.expect_unclipped("Window results");
    let offer = shell.expect_unclipped("Use the rest as sessions");
    assert!(bar.bottom() <= offer.top(), "{bar:?} over {offer:?}");
    shell.capture("vault-sessions__03-offer-at-the-foot__1200x800");
    shell.click("Use the rest as sessions");
    let now = std::fs::read_to_string(&mill).unwrap();
    assert!(now.contains("session_number: 1\n") && now.ends_with(outside));

    // A bar in the place of another one goes above the same messages by itself: no motion and no
    // input draws it again.
    let every_page = uuid::Uuid::nil();
    shell.update_app(|app| {
        app.sessions.acts.warn("bell", "The bell is cracked.");
        app.sessions.acts.owned_by(every_page);
    });
    let warning = shell.expect_text(Query::from("The bell is cracked."));
    // Near the pointer the bar comes higher at once.
    let far = crate::gui::harness::pointer::hover(gpui::point(px(600.), px(300.)));
    shell.pointer_batch(vec![far]);
    shell.update_app(|app| {
        app.sessions.acts.say("gate", "The gate is shut.");
        app.sessions.acts.owned_by(every_page);
    });
    let first = shell.expect_unclipped("Window results");
    assert!(
        first.bottom() <= warning.top(),
        "{first:?} over {warning:?}"
    );
    shell.update_unsettled(|root, _, cx| {
        root.app.sessions.acts.say("wheel", "The wheel turns.");
        root.app.sessions.acts.owned_by(every_page);
        cx.notify();
    });
    shell.asked_frames();
    shell.expect_words("The wheel turns.");
    let bar = shell.expect_unclipped("Window results");
    assert!(bar.bottom() <= warning.top(), "{bar:?} over {warning:?}");
    // The pointer rests on the bar, and a result comes together with one more message.
    shell.pointer_batch(vec![crate::gui::harness::pointer::hover(bar.center())]);
    shell.update_app(|app| {
        app.sessions.acts.warn("rope", "The rope is thin.");
        app.sessions.acts.owned_by(every_page);
        app.sessions.acts.say("lamp", "The lamp is lit.");
        app.sessions.acts.owned_by(every_page);
    });
    shell.expect_words("The lamp is lit.");
    let warning = shell.expect_text(Query::from("The rope is thin."));
    let bar = shell.expect_unclipped("Window results");
    assert!(bar.bottom() <= warning.top(), "{bar:?} over {warning:?}");

    // Another session has unsaved words, and a sync tool deletes its file. The Undo keeps them.
    let (other, id) = (folder.join("Session 9.md"), uuid::Uuid::from_u128(9));
    let text = format!("---\nsession_id: {id}\nsession_number: 9\n---\nNight.\n");
    std::fs::write(&other, text).unwrap();
    shell.refresh_sessions();
    shell.update_app(|app| app.sessions.select(Some(id)));
    set_note(&mut shell, "Night and rain.");
    std::fs::remove_file(&other).unwrap();
    assert_eq!(undo_use(&mut shell, |_| ()), None);
    assert_eq!(std::fs::read_to_string(&mill).unwrap(), outside);
    assert_eq!(note_words(&mut shell), "Night and rain.");
}

#[test]
fn a_template_named_for_a_world_type_explains_both_uses() {
    let mut shell = Shell::new("template-shared", Seed::Campaign);
    shell.click_through(&["Session", "id:session-actions-button", "Templates"]);
    new_template(&mut shell);
    shell.type_text("NPC");
    shell.expect_contains("World also uses this template.");
    shell.capture("template-shared__name__1200x800");
    shell.press("enter");
    shell.expect_contains("Only sessions fill the number.");
    shell.expect_contains("Also for World notes");
    shell.capture("template-shared__editor__1200x800");
    let folder = shell.campaign().path;
    let file = folder.join("Sessions/Templates/NPC.md");
    let body = "# Session {{number}}: {{title}}\n\n## Plan {{number}}\n";
    std::fs::write(&file, body).unwrap();
    shell.focus_window_again();
    shell.click_through(&["World", "New ▾", "NPC…"]);
    shell.type_text("Fenn");
    shell.expect_contains("World leaves {{number}} as written.");
    shell.capture("template-shared__npc__1200x800");
    shell.click("Create NPC");
    let written = std::fs::read_to_string(folder.join("NPCs/Fenn.md")).unwrap();
    assert!(
        written.contains("# Fenn\n\n## Plan {{number}}"),
        "{written}"
    );
    assert_eq!(std::fs::read_to_string(file).unwrap(), body);
}

#[test]
fn a_folder_read_error_never_substitutes_default_templates() {
    let mut shell = Shell::new("templates-folder-error", Seed::Campaign);
    let campaign = shell.campaign();
    let folder = campaign.path.join("Sessions/Templates");
    outside::create(folder.join("Standard session.md"), "## Hold the ford\n").unwrap();
    outside::create(folder.join("NPC.md"), "## Secrets at the ford\n").unwrap();
    shell.focus_window_again();
    shell.click_through(&["Session", "New session"]);
    shell.type_text("The bridge");
    shell.expect_contains("Hold the ford");
    let parked = folder.with_file_name("Originals");
    std::fs::rename(&folder, &parked).unwrap();
    std::fs::write(&folder, "A file in the way").unwrap();
    shell.press("enter");
    shell.settle();
    assert!(
        shell.session_named("The bridge").is_none(),
        "no built-in fallback"
    );
    shell.expect_contains("Templates");
    shell.expect_unclipped("Try again");
    shell.capture("session-template-choices__folder-error__1200x800");
    let npc = &crate::world::WorldType::NPC;
    let make = || crate::world::create_placed(&campaign, None, None, "Briar", npc, "");
    assert!(make().unwrap_err().message().contains("Templates"));
    assert!(!campaign.path.join("NPCs/Briar.md").exists());
    shell.focus_window_again();
    let check = |shell: &mut Shell| {
        shell.read_app(|app| {
            let index = app.lookup.index().unwrap();
            crate::world::destination(&index, "Briar", npc)
        })
    };
    assert!(check(&mut shell).unwrap_err().contains("Templates"));
    std::fs::remove_file(&folder).unwrap();
    std::fs::rename(&parked, &folder).unwrap();
    shell.click("Try again");
    shell.expect_contains("Hold the ford");
    assert_eq!(shell.session_form().title, "The bridge");
    assert_eq!(check(&mut shell).unwrap(), "NPCs/Briar.md");
    assert!(make().unwrap().text().contains("## Secrets at the ford"));
    shell.click("Create session");
    shell.expect_in_note("Hold the ford", "the custom template after repair");

    // A new World type keeps its name through a retry from the keyboard.
    shell.click_through(&["id:session-actions-button", "Templates"]);
    shell.choose_menu("New template", "For World notes…");
    shell.type_text("guild");
    let file = folder.join("Guild.md");
    folder_mode(&folder, 0o300);
    shell.focus_window_again();
    shell.capture("template-retry__type__1200x800");
    assert!(
        shell.has_target("Try again"),
        "retry beside the World template form"
    );
    tab_to(&mut shell, "Try again");
    shell.expect_focus("Try again");
    folder_mode(&folder, 0o700);
    shell.press("enter");
    shell.expect_unclipped("Type of note");
    shell.expect_words("Will create Templates/Guild.md");
    assert!(
        !file.exists(),
        "retry keeps the new type without creating it"
    );
    shell.click("Create template");
    let source = std::fs::read_to_string(&file).unwrap();
    assert!(source.contains("splat_type: guild"));
    // A clean draft has no save error to explain the empty list.
    folder_mode(&folder, 0o300);
    shell.focus_window_again();
    folder_mode(&folder, 0o700);
    shell.capture("template-retry__created__1200x800");
    assert!(!shell.read_app(|app| app.sessions.editor_draft(true).unwrap().unsaved()));
    shell.expect_contains("no permission to read Templates.");
    shell.expect_unclipped("Try again");
    shell.click("Insert field");
    shell.expect_no_target("Number", "this is still a World template");
    shell.press("escape");
    shell.click("Try again");
    shell.expect_unclipped("id:template-row-Guild");
    assert_eq!(std::fs::read_to_string(file).unwrap(), source);
}

pub(crate) fn folder_mode(folder: &std::path::Path, mode: u32) {
    let mode = std::os::unix::fs::PermissionsExt::from_mode(mode);
    std::fs::set_permissions(folder, mode).unwrap();
}

/// The DM can still open a file when the folder permits traversal but not a listing.
#[test]
fn a_template_list_failure_keeps_the_editor_and_the_new_form() {
    use std::fs;

    let views = crate::gui::harness::layouts("template-retry", Seed::Campaign, |shell| {
        let folder = shell.campaign().path.join("Sessions/Templates");
        let file = folder.join("Guild.md");
        let original = "---\nsplat_type: guild\n---\n# {{title}}\n\nThe river.";
        outside::create(&file, original).unwrap();
        shell.focus_window_again();
        shell.click_through(&["Session", "id:session-actions-button", "Templates"]);
        shell.click("id:template-row-Guild");
        shell.click("Template text");
        shell.press("ctrl-end");
        shell.type_text(" The ford.");
        let words = |app: &crate::Splat| app.sessions.editor_draft(true).unwrap().text();
        let mine = shell.read_app(words);
        assert_eq!(mine, format!("{original} The ford."));
        let mode = |mode| folder_mode(&folder, mode);
        let fault = |shell: &mut Shell| {
            shell.expect_contains("no permission to read Templates.");
            shell.expect_unclipped("Try again");
        };
        let fields = |shell: &mut Shell, number| {
            shell.click("Insert field");
            shell.expect_unclipped(Query::menu("Campaign"));
            assert_eq!(
                shell.has_target("Number"),
                number,
                "fields for this template"
            );
            shell.press("escape");
        };
        mode(0o300);
        shell.focus_window_again();
        shell.capture_layout("template-retry__editor");
        assert!(shell.has_target("Try again"), "retry beside the open draft");
        shell.expect_contains("Each new World note of this type starts from this template.");
        let editor = shell.expect_unclipped("Template text").size;
        shell.expect_unclipped("id:template-source");
        let delete = shell.expect_unclipped("id:template-delete");
        if shell.size().width == px(1200.) {
            shell.hint_at(
                delete.center(),
                "Restore access to Templates, then choose Try again.",
            );
        }
        fields(shell, false);
        fault(shell);
        shell.click("Try again");
        fault(shell);
        assert_eq!(shell.read_app(words), mine);
        if shell.size().width == px(960.) {
            shell.press("ctrl-k");
            shell.capture_step("template-retry__narrow-editor");
            fault(shell);
            shell.expect_unclipped("Template text");
            shell.click("All templates");
            shell.capture_step("template-retry__narrow-list");
            fault(shell);
            shell.click("Return to editor");
            shell.expect_unclipped("Template text");
            shell.click("Close Lookup");
        }
        mode(0o700);
        shell.click("Try again");
        shell.expect_no_target("Try again", "the folder is readable again");
        shell.expect_unclipped("id:template-row-Guild");
        assert_eq!(shell.read_app(words), mine);
        fields(shell, false);
        shell.click("Template text");
        shell.press("ctrl-z");
        assert_eq!(shell.read_app(words), original);
        shell.press("ctrl-shift-z ctrl-s");
        assert_eq!(fs::read_to_string(&file).unwrap(), mine);

        new_template(shell);
        shell.type_text("Crossing");
        let pending = folder.join("Crossing.md");
        mode(0o300);
        shell.focus_window_again();
        shell.capture_layout("template-retry__new");
        assert!(shell.has_target("Try again"), "retry beside the new form");
        fault(shell);
        let name = shell.expect_unclipped("Template name").size.width;
        shell.expect_unclipped("Create template");
        shell.expect_unclipped("Cancel");
        shell.click("Template name");
        shell.press("enter ctrl-s");
        assert!(
            !pending.exists(),
            "creation waits until the list can be read"
        );
        if shell.size().width == px(960.) {
            shell.press("ctrl-k");
            shell.capture_step("template-retry__narrow-new");
            fault(shell);
            shell.expect_unclipped("Template name");
            shell.click("All templates");
            shell.capture_step("template-retry__narrow-new-list");
            fault(shell);
            shell.click("Return to new template");
            shell.expect_focus("Template name");
            shell.click("All templates");
        }
        mode(0o700);
        shell.click("Try again");
        shell.expect_no_target("Try again", "the list recovered");
        shell.expect_unclipped("Template name");
        shell.expect_words("Will create Templates/Crossing.md");
        assert!(!pending.exists(), "retry did not submit the form");
        shell.click("Create template");
        shell.expect_unclipped("Template text");
        assert!(fs::read_to_string(&pending).unwrap().contains("{{number}}"));
        fields(shell, true);
        assert_eq!(fs::read_to_string(&file).unwrap(), mine);
        (editor, name)
    });
    let editor = views.map(|view| view.0);
    assert!(
        editor.narrow.width < editor.desktop.width && editor.desktop.width < editor.full_4k.width
    );
    assert!(
        editor.compact.height < editor.desktop.height && editor.desktop.height < editor.tall.height
    );
    assert_eq!(
        views.desktop.1, views.full_4k.1,
        "the name field has a reading width"
    );
}

#[test]
fn repairing_a_template_in_session_updates_world() {
    let mut shell = Shell::new("template-clash", Seed::Campaign);
    let folder = shell.campaign().path;
    let file = folder.join("Sessions/Templates/NPC.md");
    let other = file.with_file_name("npc.md");
    outside::create(&file, "## Friends\n").unwrap();
    if other.exists() {
        return; // One spelling per file on this disk.
    }
    outside::create(&other, "## Rivals\n").unwrap();
    shell.focus_window_again();
    shell.click_through(&[
        "Session",
        "id:session-actions-button",
        "Templates",
        "id:template-row-npc",
    ]);
    let blocked = |shell: &mut Shell| {
        shell.read_app(|app| {
            let index = app.lookup.index().unwrap();
            crate::world::destination(&index, "Arlo", &crate::world::WorldType::NPC).is_err()
        })
    };
    assert!(blocked(&mut shell));
    shell.click("id:template-delete");
    assert!(!other.exists());
    let trashed = shell.home().join(".data/Trash/files/npc.md");
    assert_eq!(std::fs::read_to_string(&trashed).unwrap(), "## Rivals\n");
    assert!(
        !blocked(&mut shell),
        "deleting the duplicate lets World create"
    );
    shell.click("Undo delete npc");
    assert!(!trashed.exists());
    assert!(blocked(&mut shell), "Undo restores the clash");
    splat_campaign::file_batch::trash::set_test_trash(Default::default());
    shell.click("id:template-delete");
    assert!(other.exists());
    shell.click("Delete for good");
    assert!(!other.exists());
    shell.click_through(&["World", "New ▾", "NPC…"]);
    shell.type_text("Arlo");
    shell.click("Create NPC");
    let written = std::fs::read_to_string(folder.join("NPCs/Arlo.md")).unwrap();
    assert!(written.contains("## Friends") && !written.contains("## Rivals"));
}

/// Templates: a built-in one customized, a new one, delete with Undo, and one Undo history each.
#[test]
fn templates_keep_their_words() {
    {
        let mut shell = Shell::sized("template-return", Seed::Campaign, 1920., 1080.);
        shell.click_through(&["Session", "id:session-actions-button", "Templates"]);
        new_template(&mut shell);
        shell.type_text("Travel");
        shell.press("enter");
        let hint = shell.read_app(|app| {
            let index = app.lookup.index().unwrap();
            crate::world::template_hint(&index, &crate::world::WorldType::from_words("Travel"))
        });
        assert_eq!(hint.as_deref(), Some("Template · Travel.md"));
        shell.click("id:template-row-Travel");
        new_template(&mut shell);
        shell.type_text("Downtime");
        shell.press("enter");
        shell.type_in("Template text", "Market day.");
        shell.press("ctrl-s");
        let path = shell.read_app(|app| app.sessions.editor_draft(true).unwrap().path.clone());
        shell.click_through(&[
            "Settings",
            "id:nav-Session",
            "id:session-actions-button",
            "Templates",
        ]);
        shell.press("f12");
        expect_active_template(&mut shell, "Downtime");
        shell.capture("template-return__downtime__1920x1080");
        shell.press("delete");
        assert!(!path.exists() && path.with_file_name("Travel.md").exists());
        shell.press("ctrl-z");
        assert_eq!(
            shell.read_app(|app| app.sessions.editor_draft(true).unwrap().path.clone()),
            path
        );
        expect_active_template(&mut shell, "Downtime");
        shell.press("delete");
        assert!(!path.exists() && path.with_file_name("Travel.md").exists());
        new_template(&mut shell);
        shell.press("escape");
        shell.expect_focus("New template");
    }
    let mut shell = Shell::new("session-templates", Seed::Campaign);
    shell.click_through(&["Session", "id:session-actions-button", "Templates"]);
    shell.capture("session-notes__29-templates-built-in__1200x800");
    shell.click("Customize");
    types_in_template(&mut shell);
    // The editor draws the line with the caret in pieces.
    shell.press("ctrl-end");
    shell.expect_words("Session {{number}}: {{title}}");
    for name in ["Travel", "Downtime"] {
        new_template(&mut shell);
        shell.type_text(name);
        shell.press("enter");
    }
    let words = |shell: &mut Shell| {
        shell.read_app(|app| app.sessions.editor_draft(true).unwrap().body.to_string())
    };
    let row = |name: &str| format!("id:template-row-{name}");
    let path = shell.read_app(|app| app.sessions.editor_draft(true).unwrap().path.clone());
    let read = |path: &std::path::Path| std::fs::read_to_string(path).unwrap();
    let empty = words(&mut shell);
    shell.click("Template text");
    shell.press("ctrl-end");
    shell.type_text("D");
    shell.press("backspace");
    shell.click_through(&[&row("Travel"), "Template text"]);
    shell.press("ctrl-z");
    assert_eq!(words(&mut shell), empty, "each template has its own Undo");
    shell.click_through(&[&row("Downtime"), "Template text"]);
    shell.press("ctrl-end");
    shell.type_then_press_unsettled("Market day.", "ctrl-s");
    assert!(read(&path).ends_with("Market day."));
    // Delete takes only the words that Splat read; Undo gives exactly them back.
    let synced = "# Downtime\r\n\nSynced words.\n";
    shell.update_and_notify(|root| {
        std::fs::write(&path, synced).unwrap();
        let seen = root.app.sessions.template_print("Downtime");
        super::templates::delete(root, "Downtime", seen);
    });
    assert_eq!(read(&path), synced);
    shell.expect_contains("Downtime.md changed on disk.");
    shell.update_and_notify(|root| root.app.check_files());
    shell.click("id:template-delete");
    assert!(!path.exists());
    std::fs::write(&path, "Another computer’s template.").unwrap();
    shell.click("Undo delete Downtime");
    assert_eq!(read(&path), "Another computer’s template.");
    std::fs::remove_file(&path).unwrap();
    shell.click("Undo delete Downtime");
    assert_eq!(read(&path), synced);
    // Another template with the name comes and goes before the Undo.
    shell.click("id:template-delete");
    new_template(&mut shell);
    shell.type_text("Downtime");
    shell.press("enter");
    std::fs::remove_file(&path).unwrap();
    shell.refresh_sessions();
    shell.click(&row("Travel"));
    shell.press("ctrl-z");
    assert_eq!(read(&path), synced);
    // A name made by hand keeps its path, and the row menu deletes its own row.
    let hand = path.with_file_name("Town  notes.md");
    let market = "# Town  notes\r\n\nMarket stalls.\n";
    std::fs::write(&hand, market).unwrap();
    shell.refresh_sessions();
    shell.click(&row("Downtime"));
    // The words that arrive while its menu is open stay.
    let later = "# Town  notes\n\nMarket stalls and a well.\n";
    shell.right_click(&row("Town  notes"));
    std::fs::write(&hand, later).unwrap();
    shell.refresh_sessions();
    shell.click(Query::menu("Delete"));
    assert_eq!(read(&hand), later);
    std::fs::write(&hand, market).unwrap();
    shell.refresh_sessions();
    shell.right_click(&row("Town  notes"));
    shell.click(Query::menu("Delete"));
    assert!(!hand.exists() && read(&path) == synced);
    shell.click("Undo delete Town  notes");
    assert_eq!(read(&hand), market);
    shell.click(&row("Town  notes"));
    shell.press("f12");
    expect_active_template(&mut shell, "Town  notes");
    shell.press("delete");
    assert!(!hand.exists());
    // Until the DM chooses, the open template keeps the page. A press on another row or on its own
    // gives it the keyboard, and Delete waits for its words.
    shell.click_through(&[&row("Downtime"), "Template text"]);
    shell.press("ctrl-end");
    shell.type_text("Mist.");
    std::fs::write(&path, "Another version.\n").unwrap();
    shell.press("ctrl-s");
    for (key, pressed) in [("end", "Travel"), ("end", "Downtime"), ("form", "Travel")] {
        shell.click(&row("Downtime"));
        match key {
            // The form of a new template waits behind it.
            "form" => new_template(&mut shell),
            _ => shell.press(key),
        }
        shell.click(&row(pressed));
        shell.press("shift-tab tab");
        expect_active_template(&mut shell, "Downtime");
        shell.press("delete");
        assert!(path.with_file_name("Travel.md").exists(), "{key} {pressed}");
        shell.expect_contains("“Downtime” has words that are not saved.");
    }
    shell.click(crate::design::OVERWRITE_DRAFT);
    // The press on another row finds the change, so Downtime comes back in place of the form. The
    // ring is on it, and the form keeps its name.
    shell.click_through(&[&row("Downtime"), "Template text"]);
    shell.press("ctrl-end");
    shell.type_then_press_unsettled("Hail.", "ctrl-n");
    shell.press("enter");
    shell.update_app(|app| app.sessions.gv_set_new_template_name("Siege"));
    std::fs::write(&path, "A third version.\n").unwrap();
    shell.click(&row("Travel"));
    shell.press("shift-tab tab");
    expect_active_template(&mut shell, "Downtime");
    shell.click(crate::design::OVERWRITE_DRAFT);
    let name = shell.read_app(|app| app.sessions.gv_new_template_name().map(str::to_owned));
    assert_eq!(name.as_deref(), Some("Siege"));
    shell.click("Cancel");
    // A file that goes away leaves the typed words on screen, with the choices.
    shell.click_through(&[&row("Downtime"), "Template text"]);
    shell.press("ctrl-end");
    shell.type_text("Fog.");
    std::fs::remove_file(&path).unwrap();
    shell.press("ctrl-s");
    shell.refresh_sessions();
    shell.click("Template text");
    shell.expect_contains("restores the template at “Templates/Downtime.md”");
    shell.click("Save my draft as a new file");
    assert!(read(&path).ends_with("Fog."));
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
    let note = note_words(&mut shell);
    assert!(note.ends_with("## In the market\n\nLight the lamps."));
}

/// The text of the open template has the keyboard.
fn types_in_template(shell: &mut Shell) {
    shell.type_text("Fog.");
    assert!(shell.read_app(|app| {
        let draft = app.sessions.editor_draft(true).unwrap();
        draft.body.as_str().contains("Fog.")
    }));
    shell.press("ctrl-z");
}

fn expect_active_template(shell: &mut Shell, name: &str) {
    // Each template here is for sessions, so the list has one heading above them.
    let active = shell.read(|root| {
        let items = root.app.sessions.templates();
        let keys = &root.pages.sessions.template_keys;
        let row = keys.active(items.len() + 1).unwrap();
        items[row - 1].name.clone()
    });
    assert_eq!(active, name);
    let row = shell.expect_unclipped(&format!("id:template-row-{name}"));
    let ring = shell.expect_unclipped("Keyboard row");
    assert!(ring.contains(&row.center()));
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
    set_note(&mut shell, "## Plan\n\nAsh.");
    shell.press("ctrl-home backspace");
    shell.expect_note("Plan\n\nAsh.", "in a whole note no heading makes the part");
    set_note(&mut shell, &gong);
    // A load ends the panel's Undo. The app's own words are a step of it.
    shell.press("ctrl-end");
    shell.type_text("Owl.");
    shell.press("ctrl-s ctrl-j");
    change_note_outside(&mut shell, |_, file| format!("{file}Outside words.\n"));
    let loaded = note_words(&mut shell);
    let name = "Recording summary".to_owned();
    assert!(shell.update_app(|app| app.sessions.add_to_note("A summary.", name)));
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
    let added = renamed.replace("A bell.", "A bell.\n\nA heron.");
    shell.expect_note(&added, "under What happened");
    // Backspace leaves a line that is not written yet.
    let ash = "## What happened\n\n- Ash";
    set_note(&mut shell, ash);
    shell.press("ctrl-j ctrl-j backspace");
    shell.type_text("en");
    shell.expect_note(&format!("{ash}en"), "at the end of the item");
    shell.press("escape escape");
    assert!(!shell.notes_open());
}

/// A press on empty page space sends the next words to the pinned note.
#[test]
fn words_beside_a_page_go_into_the_note() {
    let mut shell = Shell::new("session-stray-words", Seed::Campaign);
    new_session_on_page(&mut shell, TITLE);
    shell.click_through(&[
        "Play session",
        "Timeline",
        "Start Day 1",
        "Add long rest to Timeline",
        "Close details",
        "World",
    ]);
    shell.press("ctrl-j");
    shell.click("Timeline");
    assert!(shell.notes_open());
    assert!(shell.read_root_window(|root, window, _| root.pages.timeline.list.focused(window)));
    shell.press("home down enter");
    assert!(
        shell.read_app(
            |app| app.timeline_page.selected.as_ref() == Some(&app.timeline.events()[1].id)
        )
    );
    let blank = page_blank(&mut shell, Corner::BottomLeft);
    shell.click("Title");
    shell.click_at(blank);
    shell.type_text("Night watch.");
    shell.press("ctrl-s");
    assert_eq!(
        shell.read_app(|app| app.timeline.events()[1].title.clone()),
        ""
    );
    assert!(review_saved_body(&mut shell).contains("Night watch."));
    shell.click("All events");
    let rest = shell.read_app(|app| app.timeline.events()[1].id.clone());
    shell.press("home down");
    crate::gui::pages::timeline::tests::expect_active(&mut shell, &rest);
    shell.press("delete");
    shell.click("Undo delete Long rest");
    let before = note_words(&mut shell);
    shell.clip("Stray.".to_owned());
    shell.press("ctrl-v");
    assert_eq!(note_words(&mut shell), before, "Undo is a page action");
    let blank = page_blank(&mut shell, Corner::BottomLeft);
    shell.click_at(blank);
    shell.press("ctrl-alt-4 ctrl-v");
    assert_eq!(
        note_words(&mut shell),
        before,
        "the shortcut ends page typing"
    );
    let views = [Page::Timeline, Page::Encounters, Page::World, Page::Party];
    let others = [Page::Library, Page::Campaign, Page::Settings, Page::Screen];
    for page in views.into_iter().chain(others).chain([Page::Run]) {
        if page == Page::Run {
            crate::gui::pages::run::tests_open::open_saved(&mut shell, crate::fixtures::RUN);
        } else {
            shell.click(page.name());
        }
        if page == Page::Screen {
            // The What happened tile of the starter grid takes the words in place of the panel.
            assert!(!shell.notes_open());
            const NO_LOG: &str = r#"{ "version": 2, "grids": [ { "id": "party", "name": "Party",
                "tiles": [ { "id": "party", "col": 0, "row": 0, "cols": 6, "rows": 3,
                "tabs": [{ "id": "view", "kind": "party" }] } ] } ] }"#;
            shell.outside_change(NO_LOG.as_bytes());
        }
        if !shell.notes_open() {
            shell.press("ctrl-j");
        }
        let blank = match page {
            Page::Run => run_blank(&mut shell),
            Page::Library => page_blank(&mut shell, Corner::BottomRight),
            // Under the rule of the header.
            Page::Settings => {
                let header = shell.expect_unclipped("Page header");
                header.bottom_left() + gpui::point(px(8.0), px(-4.0))
            }
            Page::Screen => {
                let party = shell.expect_bounds("tile Party", "the party tile");
                // The gap below it.
                gpui::point(party.center().x, party.bottom() + px(8.))
            }
            _ => page_blank(&mut shell, Corner::BottomLeft),
        };
        let [composed, typed, pasted] =
            ["仮名", "Typed on ", "Pasted on "].map(|how| format!("{how}{}", page.name()));
        shell.click_at(blank);
        let platform = shell.read(|root| root.pages.sessions.note.platform_text.clone());
        let platform = platform.unwrap_or_else(|| panic!("{page:?} gives a text input"));
        shell.update(|_, window, cx| {
            use gpui::InputHandler as _;
            let mut platform = platform.input_handler(cx);
            platform.replace_and_mark_text_in_range(None, "kana", None, window, cx);
            platform.replace_text_in_range(None, &composed, window, cx);
        });
        shell.click_at(blank);
        shell.type_text(&typed);
        shell.click_at(blank);
        let paste = gpui::ClipboardItem::new_string(pasted.clone());
        shell.update(|_, _, cx| cx.write_to_clipboard(paste));
        shell.press("ctrl-v ctrl-s");
        let saved = review_saved_body(&mut shell);
        for words in [&composed, &typed, &pasted] {
            assert!(saved.contains(words), "{page:?}: {words} in {saved:?}");
        }
        assert!(!saved.contains("kana"));
    }
    // Words from the page go in place of a selection. The words that it hides show first.
    for (title, plain) in [("Clue", true), ("Debt", false)] {
        let words = format!("> [!secret]- {title}\n> The duke pays 50 crowns.\n\nLast.\n");
        load_note(&mut shell, &words);
        shell.click(Page::World.name());
        if !shell.notes_open() {
            shell.press("ctrl-j");
        }
        let blank = page_blank(&mut shell, Corner::BottomLeft);
        let note = shell.read(panel_note_handle);
        let range = words.find(" 50").unwrap()..words.find("ast.").unwrap();
        shell.update(|_, window, cx| note.select_with_direction(range, true, window, cx));
        shell.click_at(blank);
        let sum = |text: &str| text.contains("50 crowns");
        assert!(!shell.has_text(sum));
        for shown in [true, false] {
            match plain {
                true => shell.press("ctrl-shift-v"),
                false => shell.type_text("Q"),
            }
            assert_eq!(note_words(&mut shell).contains("50 crowns"), shown);
            assert_eq!(shell.has_text(sum), shown);
        }
    }
    // A Library entry and a heading in Lookup, dropped on the note, become their links.
    let folder = shell.campaign().path;
    std::fs::write(folder.join("Keep.md"), "# Keep\n\n## Floodgate\n\nRust.\n").unwrap();
    shell.reload_index(None);
    load_note(&mut shell, &format!("## What happened\n\n{TWO_LINES}\n"));
    shell.click(Page::Library.name());
    let (row, file) = shell.read_app(|app| {
        let rows = 0..app.library.found().unwrap().len();
        rows.filter_map(|row| app.library.entry_row(row, None, &[]))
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

#[test]
fn two_editors_share_one_draft() {
    let mut shell = Shell::sized("session-two-editors", Seed::Campaign, 1920., 1080.);
    new_session_on_page(&mut shell, TITLE);
    let note = shell.read_app(|app| app.sessions.gv_selected_note().unwrap().clone());
    let title = format!("# Session {}: {TITLE}\n\n", note.number);
    // A note with only its title, opened again, takes the first press below the title.
    set_note(&mut shell, &title);
    let mut shell = shell.reopen("session-two-editors");
    shell.click("id:nav-Session");
    shell.open_session(Some(note.id));
    shell.settle();
    shell.click("Note text");
    shell.type_then_press_unsettled("Q", "ctrl-s");
    assert_eq!(review_saved_body(&mut shell), format!("{title}Q"));
    let body = long_note("The ferryman returned.\n\n## What happened\n");
    let words = format!("{title}{body}");
    set_note(&mut shell, &words);
    // The page's head has the title. The keys, and a press in the margin, stay below it.
    let page = note_handle(&mut shell);
    let (first, second) = (title.len(), words.find("The ferryman waits").unwrap());
    let y = shell.inspect(|cx| page.drawn_point(second, cx).expect("the row is drawn").y);
    let left = shell.expect_bounds("Note text", "the note").left();
    shell.click_at(gpui::point(left - px(3.), y + px(4.)));
    assert_eq!(shell.inspect(|cx| page.caret(cx)), second);
    shell.press("ctrl-home up left");
    assert_eq!(shell.inspect(|cx| page.caret(cx)), first);
    shell.choose_menu("Left panel view", "Editor");
    shell.click("Note text");
    shell.press("ctrl-home");
    shell.click("Left note text");
    shell.press("ctrl-home");
    shell.type_then_press_unsettled("At dusk. ", "ctrl-s");
    let edited = format!("{title}At dusk. {body}");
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
        assert_eq!((left.caret(cx), page.caret(cx)), (edited.len(), first));
        assert!(left.is_source(cx) && !page.is_source(cx));
        assert!(left.scroll(cx).offset().y < px(0.) && page.scroll(cx).offset().y == px(0.));
    });
    shell.capture("session-two-editors__1920x1080");
    shell.click_through(&["Hide left panel", "Show left panel"]);
    assert_eq!(shell.inspect(|cx| left.caret(cx)), edited.len());
    // With all its words gone, the note still starts below the title.
    shell.click("Note text");
    for (body, keys, after) in [
        ("Ash", "ctrl-a delete ctrl-home", "Q"),
        ("Ash", "ctrl-a delete backspace ctrl-home", "Q"),
        ("Ash\n\nElm", "ctrl-home shift-end delete", "Q\n\nElm"),
    ] {
        set_note(&mut shell, &format!("{title}{body}"));
        shell.press(keys);
        shell.type_text("Q");
        shell.expect_note(&format!("{title}{after}"), keys);
    }
    // Other words come in with the end of their own title.
    // Nothing of the old words is left, so the caret is after the new ones. Then only the date is new.
    let ash = "Ash and elm.";
    let dated = format!("{title}{}\n\n{ash}", note.date);
    for (words, rest) in [(format!("{title}{ash}"), ""), (dated, ash)] {
        set_note(&mut shell, &words);
        assert_eq!(&words[shell.inspect(|cx| page.caret(cx))..], rest);
        shell.press("ctrl-home");
        assert_eq!(&words[shell.inspect(|cx| page.caret(cx))..], ash);
    }
    // Undo restores the heading in this editor. The other caret stays at the end of the note.
    let body = "\nAsh and elm.";
    set_note(&mut shell, body);
    shell.update(|_, window, cx| left.set_caret(body.len(), window, cx));
    shell.focus_note_at(0);
    let heading = format!("# {TITLE}");
    shell.insert_text(&heading);
    shell.press("left right");
    shell.insert_text(" at dawn");
    let restored = format!("{heading}{body}");
    shell.undo_to_note(&restored, "Undo the last words of the heading");
    assert_eq!(
        shell.inspect(|cx| (page.caret(cx), left.caret(cx))),
        (heading.len(), restored.len())
    );
    // The page can hide the title again once the caret leaves it.
    shell.press("ctrl-end ctrl-home");
    assert_eq!(shell.inspect(|cx| page.caret(cx)), heading.len() + 1);
    // With the heading open again, drag across the paragraph below it in one motion.
    shell.press("ctrl-shift-z ctrl-z");
    assert_eq!(shell.inspect(|cx| page.caret(cx)), heading.len());
    shell.capture("session-two-editors__matching-heading__1920x1080");
    let [from, to] = shell.inspect(|cx| {
        [heading.len() + 1, restored.len() - 1].map(|at| {
            let point = page.drawn_point(at, cx).expect("the paragraph is drawn");
            gpui::point(point.x, point.y + px(4.))
        })
    });
    shell.drag(from, to);
    let selected = shell.inspect(|cx| page.read(cx).selection);
    assert_eq!(&restored[selected], "Ash and elm");
    assert_eq!(shell.inspect(|cx| page.window(cx).start), heading.len() + 1);
    // The first click hides the title. The second click still selects the same word.
    shell.press("ctrl-shift-z ctrl-z");
    assert_eq!(shell.inspect(|cx| page.caret(cx)), heading.len());
    let ash = shell.inspect(|cx| {
        let point = page.drawn_point(heading.len() + 2, cx).unwrap();
        gpui::point(point.x, point.y + px(4.))
    });
    shell.click_at_count(ash, 1);
    assert_eq!(shell.inspect(|cx| page.window(cx).start), heading.len() + 1);
    shell.click_at_count(ash, 2);
    let selected = shell.inspect(|cx| page.read(cx).selection);
    assert_eq!(&restored[selected], "Ash", "both clicks belong to Ash");
    // A change of words between presses must end the sequence.
    set_note(&mut shell, &format!("{heading}\nOak and elm."));
    shell.click_at_count(ash, 3);
    assert!(shell.inspect(|cx| page.read(cx).selection.is_empty()));
    // With the title above the window, keeping the paragraph in place scrolls the editor.
    let long = long_note("\n## What happened\n");
    set_note(&mut shell, &long);
    shell.focus_note_at(0);
    shell.insert_text(&heading);
    let words = format!("{heading}{long}");
    let body = shell.expect_bounds("Note text", "the long note");
    let wheel = gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-350.)));
    shell.scroll(body.center(), wheel, gpui::Modifiers::default());
    assert_eq!(shell.inspect(|cx| page.caret(cx)), heading.len());
    let offset = shell.inspect(|cx| page.scroll(cx).offset().y);
    assert!(offset < px(-100.));
    let (word, lantern) = shell.inspect(|cx| {
        words
            .match_indices("Lantern")
            .find_map(|(at, _)| {
                let point = page.drawn_point(at + 3, cx)?;
                (point.y > body.top() + px(100.) && point.y < body.bottom() - px(100.))
                    .then_some((at, gpui::point(point.x, point.y + px(6.))))
            })
            .expect("a whole paragraph below the first visible line")
    });
    shell.click_at_count(lantern, 1);
    assert_eq!(shell.inspect(|cx| page.window(cx).start), heading.len() + 1);
    assert!(shell.inspect(|cx| page.scroll(cx).offset().y) > offset);
    let caret = shell.inspect(|cx| page.caret_bounds(cx).unwrap());
    assert!(
        caret.top() <= lantern.y && lantern.y <= caret.bottom(),
        "{caret:?} at {lantern:?}"
    );
    shell.click_at_count(lantern, 2);
    let selected = shell.inspect(|cx| page.read(cx).selection);
    assert_eq!(
        &words[selected], "Lantern",
        "the editor kept the word in place"
    );
    assert_eq!(shell.inspect(|cx| page.read(cx).selection.start), word);
    shell.capture("session-two-editors__word-after-scroll__1920x1080");
    // Scrolling the words away by hand breaks the sequence.
    shell.scroll(lantern, wheel, gpui::Modifiers::default());
    shell.click_at_count(lantern, 3);
    assert!(shell.inspect(|cx| page.read(cx).selection.is_empty()));
    assert!(shell.inspect(|cx| page.caret(cx)) > word + "Lantern".len());
    // The left editor has no page above it. Layout itself can take up all or part of the
    // movement when the title disappears at the end of the note.
    shell.click("Left note text");
    shell.press("ctrl-e");
    assert!(!shell.inspect(|cx| left.is_source(cx)));
    for gap in [px(10.), px(0.)] {
        set_note(&mut shell, &long);
        shell.press("ctrl-home");
        shell.insert_text(&heading);
        shell.expect_note(&words, "the left editor added the same heading");
        let scroll = shell.inspect(|cx| left.scroll(cx));
        let bottom = -scroll.max_offset().y;
        assert!(bottom < px(-100.));
        let down = gpui::ScrollDelta::Pixels(gpui::point(px(0.), bottom));
        shell.scroll(scroll.bounds().center(), down, gpui::Modifiers::default());
        assert_eq!(scroll.offset().y, bottom);
        if gap > px(0.) {
            shell.update(|_, _, cx| {
                scroll.set_offset(gpui::point(px(0.), bottom + gap));
                cx.notify();
            });
        }
        assert_eq!(scroll.offset().y, bottom + gap);
        assert_eq!(shell.inspect(|cx| left.caret(cx)), heading.len());
        let at = words.rfind("Lantern").unwrap();
        let point = shell.inspect(|cx| left.drawn_point(at + 3, cx).unwrap());
        let end = gpui::point(point.x, point.y + px(6.));
        assert!(scroll.bounds().contains(&end));
        shell.click_at_count(end, 1);
        assert_eq!(shell.inspect(|cx| left.window(cx).start), heading.len() + 1);
        assert!(scroll.offset().y > bottom + gap);
        let caret = shell.inspect(|cx| left.caret_bounds(cx).unwrap());
        assert!(
            caret.top() <= end.y && end.y <= caret.bottom(),
            "{caret:?} at {end:?}"
        );
        shell.click_at_count(end, 2);
        let selected = shell.inspect(|cx| left.read(cx).selection);
        assert_eq!(
            selected,
            at..at + "Lantern".len(),
            "the last Lantern at {gap:?} from the end"
        );
        if gap == px(0.) {
            shell.capture("session-two-editors__end-of-left-note__1920x1080");
        }
    }
    shell.press("ctrl-e");
    // A key in one editor changes the marks or the numbers of several lines. The caret of the other
    // stays in its word: `E‸lm`, and the first `E‸cho` of two.
    let quote = "> Ash\n>\n> Elm\n>\n> Fir";
    let echo = "> Echo\n>\n> > Echo";
    let (under, parted) = ("Ash\n> Echo\n>\n> > Echo", "Ash\n\nEcho\n\n> Echo");
    let open = "Ash\n> Oak\n>";
    let (note, plain) = (
        "> [!note] Cave\n> Echo\n>\n> > Echo",
        "Cave\nEcho\n\n> Echo",
    );
    let list = "1. Old Ash\n2. Red Elm\n3. Low Fir";
    let longer = "1. Old Ash\n2. \n3. Red Elm\n4. Low Fir";
    for (words, rest, from, key, after) in [
        (quote, "lm\n", "> ", "backspace", "Ash\n\nElm\n\nFir"),
        (echo, "cho\n", "> ", "backspace", "Echo\n\n> Echo"),
        ("> 14\n> 11", "4\n", "> ", "backspace", "14\n11"),
        ("> 🐉🐺\n> 🐺", "🐺\n", "> ", "backspace", "🐉🐺\n🐺"),
        (under, "cho\n", "Ash\n> ", "backspace", parted),
        (open, "ak", "Ash\n> ", "backspace", "Ash\n\nOak\n"),
        (note, "cho\n", "> [!note] ", "backspace", plain),
        (list, "lm\n", "1. Old Ash", "enter", longer),
    ] {
        set_note(&mut shell, words);
        let at = words.find(rest).unwrap();
        shell.update(|_, window, cx| left.set_caret(at, window, cx));
        shell.focus_note_at(from.len());
        for (key, words) in [(key, after), ("ctrl-z", words), ("ctrl-y", after)] {
            shell.press(key);
            shell.expect_note(words, key);
            let at = shell.inspect(|cx| left.caret(cx));
            assert!(words[at..].starts_with(rest), "{key}: {:?}", &words[at..]);
        }
    }
    // After a choice in a conflict, the DM goes on in the editor that they wrote in.
    for (editor, name) in [(&left, "Left note text"), (&page, "Note text")] {
        shell.click(name);
        shell.type_text("Elm ");
        edit_on_disk_then_flush(&mut shell);
        shell.click("Overwrite with my draft");
        let focused = shell.read_root_window(|_, window, cx| editor.focused(window, cx));
        assert!(focused, "{name} has the keyboard");
    }
}

fn tab_to(shell: &mut Shell, target: &str) {
    let at = shell.expect_unclipped(target).center();
    let reached = (0..80).any(|_| {
        shell.press("tab");
        crate::gui::kit::probe::focused().is_some_and(|(focus, _)| focus.contains(&at))
    });
    assert!(reached, "Tab reaches {target}");
}

fn first_recording(shell: &mut Shell) -> (std::path::PathBuf, String) {
    let path = shell.read_app(|app| app.sessions.recordings[0].path.clone());
    let menu = format!("id:recording-menu-button-{}", path.display());
    (path, menu)
}

fn is_recording(shell: &mut Shell) -> bool {
    shell.read_app(|app| app.sessions.recording())
}

fn recorder_health(shell: &mut Shell, health: Health) {
    shell.update_and_notify(|root| root.app.sessions.simulate_recorder_health(health));
}

#[track_caller]
fn expect_consent(shell: &mut Shell) {
    shell.expect_focus("Not now");
    shell.expect_contains("Start only if everyone agrees.");
    shell.expect_contains("Microphone");
    shell.expect_contains("until you choose Process");
}

/// Record asks first, on the keyboard too, and names the input.
#[test]
fn record_asks_first_and_stop_is_always_in_reach() {
    let mut shell = Shell::new("record-consent", Seed::Campaign);
    shell.click("Session");
    shell.press("ctrl-shift-r");
    shell.expect_words(
        "Nothing is recording. Make a session first. Then choose Record on the Session page.",
    );
    new_session_on_page(&mut shell, "Watch");
    shell.update_app(|app| app.processing.simulate_input("table.mic"));
    tab_to(&mut shell, "Record this session");
    shell.press("enter");
    shell.expect_contains("Table microphone");
    expect_consent(&mut shell);
    shell.capture("recording__01-consent__1200x800");
    shell.press("escape");
    shell.expect_no_target("Start recording", "Escape closes the question");
    assert!(!is_recording(&mut shell));
    shell.press("enter enter");
    shell.expect_no_target("Start recording", "Enter twice closes the question");
    assert!(!is_recording(&mut shell));
    // The key to stop says what it needs, on each page.
    let idle = "Nothing is recording. To start, choose Record on the Session page.";
    shell.press("ctrl-shift-r");
    shell.expect_words(idle);
    shell.capture("recording__08-nothing-records__1200x800");
    shell.press("enter");
    assert!(!shell.shows_text(idle), "the next key ends the notice");
    tab_to(&mut shell, "Start recording");
    shell.press("enter");
    let blocked = shell.read_app(|app| app.blocked_switch());
    assert_eq!(blocked, Some("Stop the recording to change campaigns."));
    // Stop keeps the field in use: Lookup with the close prompt open, a composition, a question.
    shell.press("ctrl-k");
    shell.type_text("Ash");
    shell.press("ctrl-q");
    shell.expect_unclipped("id:close-stay");
    shell.press("ctrl-shift-r");
    shell.settle();
    shell.type_text("es");
    assert_eq!(shell.lookup_query(), "Ashes");
    shell.press("ctrl-k");
    shell.click_through(&["Record", "Start recording"]);
    set_note(&mut shell, "Forest ");
    let note = shell.focus_note_at("Forest ".len());
    shell.update(|_, window, cx| note.compose("fi", window, cx));
    shell.press("ctrl-shift-r ctrl-shift-r");
    assert!(!is_recording(&mut shell));
    shell.update(|_, window, cx| note.commit("fi", window, cx));
    shell.type_text("re");
    shell.expect_note("Forest fire", "Stop keeps the composition and the focus");
    shell.choose_menu("Left panel view", "Recordings");
    let (_, menu) = first_recording(&mut shell);
    shell.click_through(&["Record", "Start recording", &menu, "Delete…"]);
    shell.press("ctrl-shift-r ctrl-shift-r");
    // Stop leaves the question open, and a second Stop starts nothing.
    assert!(shell.has_target("Keep the recording") && !is_recording(&mut shell));
}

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
    crate::gui::pages::run::tests_open::open_saved(&mut shell, crate::fixtures::RUN);
    assert_eq!(shell.played_session(), Some(ferry));
    shell.update_app(|app| app.processing.simulate_input("table.mic"));
    shell.click_through(&["Session", "Record"]);
    let draft = note_words(&mut shell);
    shell.expect_no_target("Switch and record", "a fight is still running");
    shell.expect_contains("Ferry");
    expect_consent(&mut shell);
    shell.capture("record-other-session__1200x800");
    shell.click("Not now");
    assert!(!is_recording(&mut shell));
    shell.click_through(&["Record", "Record active session"]);
    let label = |shell: &mut Shell| {
        shell.read_app(|app| app.sessions.recording_label().unwrap().to_owned())
    };
    assert_eq!(label(&mut shell), "Session 1: Ferry");
    tab_to(&mut shell, "Stop recording of Session 1: Ferry");
    shell.press("enter");
    assert!(!is_recording(&mut shell));
    shell.click_through(&["Record", "Change input"]);
    shell.press("enter");
    shell.click("Desk microphone");
    shell.press("ctrl-s");
    shell.click("id:nav-Session");
    shell.expect_contains("Desk microphone");
    expect_consent(&mut shell);
    shell.click("Record active session");
    shell.update(|root, _, cx| root.show_page(crate::Page::Run, cx));
    shell.type_in("Ember Cultist", "1");
    shell.press("ctrl-shift-r");
    shell.type_text("2");
    assert!(!is_recording(&mut shell));
    assert_eq!(shell.read_run(|run| run.amount().to_owned()), "12");
    shell.press("escape");
    shell.click_through(&["Session", "Record", "Pause fight"]);
    assert!(!shell.read_app(|app| app.encounters.has_run() || app.sessions.recording()));
    assert_eq!(shell.played_session(), Some(ferry));
    expect_consent(&mut shell);
    shell.click("Switch and record");
    assert_eq!(label(&mut shell), "Session 2: Tower");
    shell.click("Stop recording");
    assert_eq!(shell.played_session(), Some(tower));
    assert_eq!(note_words(&mut shell), draft);
}

/// The list can be open while its recording is out of sight. Only the DM moves the list.
#[test]
fn hidden_recordings_keep_recovery_in_reach() {
    let start = |shell: &mut Shell| {
        new_session_on_page(shell, "Night watch");
        shell.update_app(|app| app.processing.simulate_keys());
        shell.click_through(&["Record", "Start recording"]);
        let (recording, menu) = first_recording(shell);
        for day in 1..=18 {
            let other = recording.with_file_name(format!("2000-11-{day:02} 19-00.wav"));
            std::fs::write(other, crate::recording::wav_bytes(&[100])).unwrap();
        }
        shell.update_and_notify(|root| root.app.sessions.refresh_recordings());
        shell.choose_menu("Left panel view", "Recordings");
        menu
    };
    let scroll_away = |shell: &mut Shell, menu: &str| {
        let at = shell.expect_unclipped(menu).center();
        let down = gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-640.)));
        shell.scroll(at, down, gpui::Modifiers::control());
        let (row, view) = Query::from(menu).control();
        assert!(
            row.bottom() < view.top(),
            "the first recording is above the view"
        );
        row.top()
    };
    let views = crate::gui::harness::layouts("recording-away", Seed::Campaign, |shell| {
        let menu = start(shell);
        let top = scroll_away(shell, &menu);
        recorder_health(shell, Health::Stalled);
        let again = "id:banner-0-Record again";
        shell.capture_layout("recording-away-stalled");
        shell.expect_unclipped(again);
        let (row, view) = Query::from(menu.as_str()).control();
        assert_eq!(row.top(), top, "the stall did not scroll the list");
        let rows = crate::gui::kit::probe::whole_targets("id:recording-menu-button-", view);
        shell.click(again);
        expect_consent(shell);
        if shell.size().width == px(960.) && shell.size().height == px(640.) {
            shell.capture_step("recording-away__consent");
        }
        shell.press("escape");
        shell.click("id:rail-recording");
        shell.capture_layout("recording-away-revealed");
        shell.expect_unclipped(&menu);
        let restart = shell.target_starting("Record again:");
        shell.expect_unclipped(&restart);
        shell.expect_no_target(again, "the row now offers recovery");
        shell.press("ctrl-shift-r");
        let (_, menu) = first_recording(shell);
        let top = scroll_away(shell, &menu);
        fail_recording_review(shell, "The service is busy.");
        let clear = |shell: &mut Shell| {
            let bar = shell.expect_unclipped("Window results");
            let (_, view) = Query::from(menu.as_str()).control();
            assert!(!bar.intersects(&view), "{bar:?} over a clip in {view:?}");
        };
        clear(shell);
        shell.capture_layout("recording-away-failed");
        shell.expect_unclipped("Open in Session");
        assert_eq!(Query::from(menu.as_str()).control().0.top(), top);
        shell.click("Open in Session");
        shell.expect_unclipped(&menu);
        shell.expect_no_target("Open in Session", "the failed row is back in view");
        // On a retry, only the question discloses the destination and offers Preview.
        let (clip, _) = first_recording(shell);
        std::fs::write(crate::processing::summary_path(&clip), "The first recap.").unwrap();
        fail_recording_review(shell, crate::processing::CANCELLED);
        shell.click_starting("Continue processing:");
        shell.settle();
        let preview = format!("id:preview-{}", clip.display());
        assert_eq!(crate::gui::kit::probe::find_all(&preview).len(), 1);
        shell.expect_unclipped(&preview);
        let name = crate::sessions::file_stem(&clip);
        shell.expect_no_target(
            &format!("Processing details: {name}"),
            "the question gives the destination",
        );
        let disclosure = shell.target_starting("This sends the raw transcript");
        let text = shell.expect_unclipped(&disclosure);
        assert!(
            disclosure.contains(&format!(
                "review for {}.",
                crate::sessions::recording_title(&clip)
            )),
            "{disclosure}"
        );
        shell.expect_contains("for two passes. The audio is not sent again.");
        shell.expect_focus("Not now");
        let keep = shell.expect_unclipped("Not now");
        let replace = shell.expect_unclipped("Replace the results");
        assert!(keep.bottom() <= replace.top() || keep.right() < replace.left());
        clear(shell);
        shell.capture_layout("recording-replace-question");
        let count = shell.whole_rows("recording-menu-button-");
        shell.click(Query::under("current-result", "Dismiss this message"));
        shell.expect_no_target("Window results", "only the recording confirmation closed");
        shell.expect_focus("Not now");
        assert_eq!(shell.expect_unclipped("Not now"), keep);
        shell.expect_unclipped(&preview);
        shell.press("enter");
        shell.expect_no_target(
            "Replace the results",
            "Enter leaves the saved results alone",
        );
        shell.expect_target(
            &format!("Processing details: {name}"),
            "the row gives the destination again",
        );
        (rows, text.size.height, count)
    });
    let visible = views.map(|view| view.0);
    assert!(
        visible.minimum > 0 && visible.minimum < visible.narrow,
        "{visible:?}"
    );
    assert!(
        visible.compact < visible.desktop && visible.desktop < visible.full_4k,
        "{visible:?}"
    );
    let height = views.map(|view| view.1);
    assert!(
        height.minimum > height.compact && height.compact > height.desktop,
        "{height:?}"
    );
    let neighbours = views.map(|view| view.2);
    assert!(neighbours.minimum < neighbours.narrow, "{neighbours:?}");
    assert!(
        neighbours.compact < neighbours.desktop && neighbours.desktop < neighbours.full_4k,
        "{neighbours:?}"
    );

    // At fractional display scales a whole row can have a fractional height.
    let partly_hide = |shell: &mut Shell, menu: &str, control: &str| {
        let at = shell.expect_unclipped(control).center();
        let (_, view) = Query::from(menu).control();
        let down = gpui::ScrollDelta::Pixels(gpui::point(px(0.), view.top() - at.y));
        shell.scroll(at, down, gpui::Modifiers::control());
        let (button, _) = Query::from(control).control();
        let (_, view) = Query::from(menu).control();
        assert!(
            button.top() < view.top() && view.top() < button.bottom(),
            "{button:?} must cross the top of {view:?}"
        );
    };
    // The rail retires successes on the next disk check. The test clock
    // stands still between actions, including while the list scrolls.
    let refresh = |shell: &mut Shell| {
        shell.advance_clock(std::time::Duration::from_secs(1));
        shell.settle();
    };
    for percent in [150, 125] {
        let mut shell = Shell::new("recording-away", Seed::Campaign);
        shell.zoom(percent as f32 / 100.);
        let menu = start(&mut shell);
        partly_hide(&mut shell, &menu, &menu);
        shell.press("ctrl-shift-r");
        let (_, menu) = first_recording(&mut shell);
        let (button, view) = Query::from(menu.as_str()).control();
        assert!(button.top() < view.top() && view.top() < button.bottom());
        let rail = "id:rail-recording";
        refresh(&mut shell);
        shell.expect_unclipped(rail);
        let status = shell.read_app(|app| app.sessions.clip_line().unwrap().1);
        assert_eq!(status, "Recording saved");
        shell.capture_step(&format!("recording-scale-{percent}__saving-partial"));
        shell.click(rail);
        refresh(&mut shell);
        shell.expect_unclipped(&menu);
        shell.capture_step(&format!("recording-scale-{percent}__saved"));
        shell.expect_no_target(rail, "the whole saved row is visible");

        // Tab from the first menu to a clip below the fold. Both recipients
        // must come into view with Process, without a second key or a click.
        let name = shell.read_app(|app| app.sessions.recordings[4].name.clone());
        let process = format!("Process: {name}");
        let details = format!("Processing details: {name}");
        assert!(Query::from(&details).control().0.top() > view.bottom());
        shell.click(&menu);
        shell.press("escape");
        shell.tab_into(&process, 24);
        shell.expect_unclipped(&process);
        shell.expect_unclipped(&details);
        let clip = shell.read_app(|app| app.sessions.recordings[4].path.clone());
        let preview = format!("id:preview-{}", clip.display());
        let button = shell.expect_unclipped(&preview);
        let bar = shell.expect_unclipped("Window results");
        assert!(!bar.intersects(&button) && !bar.intersects(&view));
        shell.capture_step(&format!("recording-scale-{percent}__recipients"));
        shell.press("tab");
        shell.expect_focus(&preview);
        assert!(!shell.read_app(|app| app.sessions.processing()));
        shell.press("shift-tab");
        let at = shell.expect_unclipped(&process).center();
        shell.expect_unclipped(&details);
        let top = gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(2000.)));
        shell.scroll(at, top, gpui::Modifiers::control());
        scroll_away(&mut shell, &menu);
        shell.expect_no_target(rail, "leaving the row does not bring the success back");
        fail_recording_review(&mut shell, "The service is busy.");
        shell.expect_unclipped("Open in Session");
        shell.click("Open in Session");
        shell.expect_unclipped(&menu);
        let resume = shell.target_starting("Continue processing:");
        shell.expect_unclipped(&resume);
        shell.capture_step(&format!("recording-scale-{percent}__failed"));
        shell.expect_no_target("Open in Session", "the recovery control is visible");

        // The banner returns if only part of the recovery button is visible.
        shell.resize(960., 640.);
        partly_hide(&mut shell, &menu, &resume);
        shell.expect_unclipped("Open in Session");
        shell.capture_step(&format!("recording-scale-{percent}__partial"));
        shell.click("Open in Session");
        shell.expect_unclipped(&menu);
        let (button, _) = Query::from(resume.as_str()).control();
        let (_, view) = Query::from(menu.as_str()).control();
        assert!(crate::gui::kit::probe::layout::unclipped(button, view));
        shell.expect_no_target("Open in Session", "the complete recovery control is back");
    }
}

/// The note, its folder or the WAV changes: Stop stays in reach and no byte is lost.
#[test]
fn a_live_recording_survives_outside_changes() {
    let live = |name: &str, outside: bool| {
        let mut shell = Shell::new(name, Seed::Campaign);
        let outside = outside.then(|| external_sessions(&mut shell));
        new_session_on_page(&mut shell, "Night watch");
        shell.update_app(|app| app.processing.simulate_input("table.mic"));
        shell.click_through(&["Record", "Start recording"]);
        shell.choose_menu("Left panel view", "Recordings");
        let file = session_file(&mut shell);
        let session = shell.selected_session().unwrap();
        let folder = file.parent().unwrap();
        let wav = crate::sessions::list_recordings(folder, session).remove(0);
        let wav = wav.path;
        let place = outside.as_ref().map(tempfile::TempDir::path);
        assert!(place.is_none_or(|outside| wav.starts_with(outside)));
        (shell, file, wav, outside)
    };
    let (mut shell, path, _, _outside) = live("recording-conflict", true);
    set_note(&mut shell, "Keep this draft.");
    edit_on_disk_then_flush(&mut shell);
    let disk = std::fs::read(&path).unwrap();
    recorder_health(&mut shell, Health::Stalled);
    shell.expect_contains("stopped saving audio");
    shell.capture("recording__02-conflict-stalled__1200x800");
    tab_to(&mut shell, "Stop recording");
    shell.press("enter");
    assert!(!is_recording(&mut shell) && conflict(&mut shell));
    let context = shell.update_app(|app| app.sessions.processing_context(&app.timeline));
    let (_, context) = context.unwrap();
    assert!(context.contains("Keep this draft.") && !context.contains("Written in Obsidian."));
    // A restart after a stall uses the saved input, not the one that waits in Settings.
    shell.click_through(&["Record", "Start recording"]);
    shell.update_app(|app| {
        app.processing.set_input(Some("table.mic".into()));
        app.processing.save_settings();
        app.processing.set_input(Some("desk.mic".into()));
    });
    recorder_health(&mut shell, Health::Stalled);
    let stalled = first_recording(&mut shell).0;
    shell.click("World");
    shell.click("Record again");
    expect_consent(&mut shell);
    shell.press("enter");
    assert!(stalled.exists(), "Enter keeps the stalled recording");
    shell.click("Session");
    shell.click_starting("Record again:");
    expect_consent(&mut shell);
    shell.expect_contains("Table microphone");
    shell.capture("recording__09-restart__1200x800");
    shell.click("Start recording");
    assert!(!stalled.exists(), "the first WAV has been put in its place");
    assert!(shell.read_app(|app| app.sessions.simulated_recording_input() == Some("table.mic")));
    shell.press("ctrl-shift-r");
    shell.expect_note("Keep this draft.", "a restart keeps the draft");
    assert_eq!(std::fs::read(&path).unwrap(), disk, "and the outside edit");

    let (mut shell, file, ..) = live("recording-missing-note", false);
    set_note(&mut shell, "Keep this draft.");
    std::fs::remove_file(&file).unwrap();
    shell.update_and_notify(|root| {
        root.app.sessions.flush();
        root.app.sessions.check_files();
    });
    shell.click("Stop recording");
    assert!(!is_recording(&mut shell));

    let (mut shell, file, ..) = live("recording-folder-moved", false);
    let folder = file.parent().unwrap();
    std::fs::rename(folder, folder.with_file_name("Moved sessions")).unwrap();
    shell.refresh_sessions();
    shell.expect_no_target("Edit session folder", "recording locks the folder");
    shell.expect_unclipped("View session folder settings");
    shell.capture_step("recording-folder-moved__locked");
    recorder_health(&mut shell, Health::Stalled);
    shell.expect_no_target("Record again", "the session folder is missing");
    shell.click("Stop recording");
    shell.expect_unclipped("Edit session folder");
    shell.expect_contains("check the Recordings folder");
    assert!(!folder.exists(), "Stop makes no folder at the old place");

    let (mut shell, _, wav, _) = live("recording-renamed", false);
    let title = shell.read_app(|app| app.sessions.recordings[0].title.clone());
    let renamed = wav.with_file_name("table.wav");
    let bytes = std::fs::read(&wav).unwrap();
    std::fs::rename(&wav, &renamed).unwrap();
    shell.update_and_notify(|root| root.app.sessions.check_files());
    shell.expect_bounds("Stop recording first.", "the WAV cannot be processed yet");
    shell.click(&format!("id:recording-menu-button-{}", renamed.display()));
    shell.click("Delete…");
    shell.expect_no_target("Delete recording", "the recorder may still write to it");
    shell.press("escape");
    shell.click("World");
    shell.press("ctrl-shift-r");
    shell.expect_contains("could not verify the recording");
    shell.expect_contains(&title);
    shell.expect_contains(&wav.display().to_string());
    shell.click_through(&["Session", "Record", "Start recording"]);
    assert!(is_recording(&mut shell));
    shell.click("World");
    shell.expect_contains("could not verify the recording");
    shell.expect_contains(&wav.display().to_string());
    shell.click("id:banner-0-Dismiss this message");
    assert!(!shell.has_text(|text| text.contains("could not verify the recording")));
    shell.press("ctrl-shift-r");
    assert_eq!(std::fs::read(renamed).unwrap(), bytes);

    // After Stop, an incomplete listing proves nothing. A complete listing
    // without the saved recording ends its rail link and names the missing file.
    let (mut shell, ..) = live("recording-moved-after-stop", false);
    let session = shell.selected_session();
    shell.choose_menu("Left panel view", "Outline");
    shell.press("ctrl-shift-r");
    let (saved, _) = first_recording(&mut shell);
    new_session(&mut shell, "The second watch");
    assert_ne!(shell.selected_session(), session);
    let folder = saved.parent().unwrap();
    std::fs::rename(&saved, saved.with_extension("away")).unwrap();
    folder_mode(folder, 0o111);
    let rail = "id:rail-recording";
    shell.click(rail);
    assert_eq!(shell.selected_session(), session);
    shell.expect_contains("could not list all recordings");
    shell.expect_unclipped(rail);
    folder_mode(folder, 0o755);
    shell.click("id:retry-recordings");
    shell.expect_no_target(rail, "the saved recording is missing");
    shell.expect_contains(&saved.display().to_string());
    shell.capture_step("recording-moved-after-stop__missing");

    // Sync can put a campaign in a readable folder. Keep the link for Retry.
    let (mut shell, ..) = live("recording-claimed-after-stop", false);
    shell.choose_menu("Left panel view", "Outline");
    shell.press("ctrl-shift-r");
    let (saved, menu) = first_recording(&mut shell);
    let manifest = saved.with_file_name("Campaign.md");
    let other = crate::library::note_text("Other", "campaign", Some("other"));
    std::fs::write(&manifest, other).unwrap();
    shell.click(rail);
    shell.expect_contains("belongs to another campaign");
    shell.expect_contains("Campaign.md");
    shell.expect_unclipped(rail);
    shell.expect_no_target(&menu, "the other campaign owns this recording");
    shell.capture_step("recording-claimed-after-stop__retry");
    std::fs::remove_file(manifest).unwrap();
    shell.click("id:retry-recordings");
    shell.expect_unclipped(&menu);
    shell.advance_clock(std::time::Duration::from_secs(1));
    shell.settle();
    shell.expect_no_target(rail, "the whole saved row is visible");
}

#[test]
fn a_recorder_that_stops_says_why() {
    let mut shell = Shell::small("recorder-stops", Seed::Campaign);
    new_session_on_page(&mut shell, "Camp");
    shell.click_through(&["Record", "Start recording"]);
    shell.choose_menu("Left panel view", "Recordings");
    let mut retries = Vec::new();
    for rename in [false, true] {
        recorder_health(&mut shell, Health::Stopped("device busy".to_owned()));
        let retry = shell.target_starting("Record again:");
        retries.push(retry.clone());
        if rename {
            // The details form has the header, and the question has its place there too.
            shell.click_through(&["id:session-actions-button", "Rename…", &retry]);
            shell.expect_unclipped("Start recording");
            shell.capture("recording__07-again-during-rename__960x640");
            shell.click("Not now");
            shell.expect_no_target("Record this session", "the form has the header again");
        }
        // The keyboard starts on Not now, so Enter is one of the ways out.
        for end in ["Not now", "escape", "enter", "Start recording"] {
            shell.click(&retry);
            assert!(!is_recording(&mut shell), "it asks each time");
            expect_consent(&mut shell);
            match end {
                "escape" | "enter" => shell.press(end),
                _ => shell.click(end),
            }
        }
        assert!(is_recording(&mut shell), "each question starts at its act");
    }
    // Not before the stop: no recording has this act while another one runs.
    shell.click_through(&["Cancel", "Stop recording"]);
    for retry in &retries {
        shell.expect_no_target(retry, "the later recording settled each one before it");
    }
    assert!(shell.has_text(|text| text.starts_with("Reason: ") && text.contains("device busy")));
    // The question that opens on the way back has the keyboard, not a half-typed scene behind it.
    let note = note_words(&mut shell);
    shell.click_through(&["Events", "Add a scene"]);
    shell.type_text("Meet");
    shell.update_app(|app| app.processing.simulate_input("table.mic"));
    shell.click_through(&["Record", "Change input"]);
    shell.press("enter");
    shell.click("Desk microphone");
    shell.press("ctrl-s");
    shell.click("id:nav-Session");
    shell.expect_focus("Not now");
    tab_to(&mut shell, "Start recording");
    shell.press("enter");
    assert!(is_recording(&mut shell), "the question has the keyboard");
    let scene = shell.read_app(|app| {
        app.sessions
            .scene_field()
            .map(|(_, words)| words.to_owned())
    });
    assert_eq!(scene.as_deref(), Some("Meet"));
    assert_eq!(note_words(&mut shell), note);
    // Nor the half-typed name of a new template.
    shell.click_through(&["Stop recording", "id:session-actions-button", "Templates"]);
    new_template(&mut shell);
    shell.type_text("Journey");
    shell.press("ctrl-alt-3");
    shell.update_app(|app| app.processing.simulate_input("table.mic"));
    shell.click_through(&["Record", "Change input"]);
    shell.press("enter");
    shell.click("Desk microphone");
    shell.press("ctrl-s");
    shell.right_click("id:nav-back");
    shell.click(Query::menu("Templates"));
    shell.expect_focus("Not now");
    tab_to(&mut shell, "Start recording");
    shell.press("enter");
    assert!(is_recording(&mut shell), "the question has the keyboard");
    let name = shell.read_app(|app| app.sessions.gv_new_template_name().map(str::to_owned));
    assert_eq!(name.as_deref(), Some("Journey"));
    shell.click("Stop recording");
    shell.press("ctrl-alt-3");
    shell.update_and_notify(|root| root.app.processing.simulate_no_recorder());
    shell.click("Recording settings");
    shell.expect_contains("No recorder found.");
}

fn recording_without_keys(name: &str) -> Shell {
    let mut shell = Shell::new(name, Seed::Campaign);
    new_session_on_page(&mut shell, "The Bridge");
    shell.click_through(&["Record", "Start recording", "Stop recording"]);
    shell.choose_menu("Left panel view", "Recordings");
    shell
}

#[test]
fn a_damaged_transcript_names_the_file_before_asking_for_a_key() {
    let mut shell = recording_without_keys("recording-properties");
    let (recording, _) = first_recording(&mut shell);
    let refresh =
        |shell: &mut Shell| shell.update_and_notify(|root| root.app.sessions.refresh_recordings());
    shell.expect_unclipped("Save an OpenAI key in Settings");
    let raw = crate::processing::transcript_path(&recording);
    let broken = "---\ntranscript_parts_done: 1\n---\n\nA rider.";
    std::fs::write(&raw, broken).unwrap();
    refresh(&mut shell);
    let repair = format!(
        "Check the properties and part counts in {}",
        raw.file_name().unwrap().to_string_lossy()
    );
    shell.expect_contains(&repair);
    shell.expect_no_target(
        "Save an OpenAI key in Settings",
        "the transcript needs repair first",
    );
    shell.update_and_notify(|root| root.app.processing.simulate_keys());
    shell.expect_contains(&repair);
    assert!(!shell.has_text(|line| line.contains("gets all audio")));
    shell.click("Raw transcript");
    shell.expect_contains(&repair);
    shell.expect_contains("A rider.");
    shell.click("Back to recordings");
    assert_eq!(std::fs::read_to_string(&raw).unwrap(), broken);
    std::fs::remove_file(&raw).unwrap();
    refresh(&mut shell);
    shell.expect_contains("api.openai.com gets all audio.");
}

/// A finished recording: Process names what it sends, the texts open at a marker or a match, and
/// a marker goes on the Timeline once.
#[test]
fn process_read_and_add_markers() {
    let mut shell = recording_without_keys("recording-process");
    let (recording, _) = first_recording(&mut shell);
    let refresh =
        |shell: &mut Shell| shell.update_and_notify(|root| root.app.sessions.refresh_recordings());
    shell.expect_unclipped("Save an OpenAI key in Settings");
    let raw = crate::processing::transcript_path(&recording);
    shell.update_and_notify(|root| root.app.processing.simulate_keys());
    let own = "## What happened\n\nAn unsaved line.\n\n## Secrets and clues\n\nA secret.";
    set_note(&mut shell, own);
    shell.click("Preview notes and events");
    let sent = |words: &str| words.contains("An unsaved line.") && !words.contains("A secret.");
    assert!(shell.has_text(sent));
    shell.press("escape");
    // Which part goes out: the parts that are left, only text, or all of it.
    for (parts, words) in [(3, "parts 2 to 3"), (1, "The audio is not sent again.")] {
        let done = "transcript_parts_done: 1\ntranscript_parts";
        std::fs::write(
            &raw,
            format!("---\n{done}: {parts}\n---\n\n## 00:00:00\n\nA rider."),
        )
        .unwrap();
        refresh(&mut shell);
        shell.expect_contains(words);
        let text = format!(
            "Codex ({}) gets the raw transcript.",
            crate::processing::CODEX_MODEL
        );
        shell.expect_contains(&text);
        if parts == 3 {
            shell.expect_contains(&format!("api.openai.com gets audio parts 2 to 3.\n{text}"));
            shell.click("Raw transcript");
            shell.expect_contains("1 of 3 parts. Continue processing adds the rest.");
            shell.click("Back to recordings");
            let away = recording.with_extension("away");
            std::fs::rename(&recording, &away).unwrap();
            refresh(&mut shell);
            shell.click("Raw transcript");
            shell.expect_contains(
                "1 of 3 parts. Audio removed. Restore the WAV file to process it.",
            );
            assert!(!shell.has_text(|words| words.contains("Continue processing adds the rest.")));
            shell.capture_step("recording-partial__no-audio");
            shell.click("Back to recordings");
            std::fs::rename(&away, &recording).unwrap();

            // The held job writes a transcript. Put the partial text back before opening it.
            let partial = std::fs::read(&raw).unwrap();
            let progress = crate::processing::Progress::Transcribing { part: 2, of: 3 };
            shell.update_and_notify(|root| root.app.sessions.simulate_job(progress));
            std::fs::write(&raw, &partial).unwrap();
            refresh(&mut shell);
            shell.expect_contains("Processing · Transcribing part 2 of 3");
            shell.click("Raw transcript");
            shell.expect_contains("1 of 3 parts. Transcribing part 2 of 3");
            let waiting = "One recording is processed at a time.";
            assert!(!shell.has_text(|words| words.contains(waiting)));
            shell.capture_step("recording-partial__processing");
            shell.type_in("Find in recording", "ferry");
            shell.expect_words("No matches");
            let saved = String::from_utf8(partial.clone())
                .unwrap()
                .replace("parts_done: 1", "parts_done: 2");
            std::fs::write(
                &raw,
                format!("{saved}\n\n## 00:10:00\n\nThe ferry arrived."),
            )
            .unwrap();
            shell.update_and_notify(|root| {
                root.app
                    .sessions
                    .job_of(&recording)
                    .unwrap()
                    .simulate_part_saved(2, 3);
            });
            shell.settle();
            shell.expect_contains("2 of 3 parts. Transcribing part 3 of 3");
            shell.expect_words("1 of 1");
            shell.click("Go to match");
            shell.expect_contains("The ferry arrived.");
            shell.expect_contains("2 of 2 · 00:10:00");
            shell.capture_step("recording-partial__saved");
            shell.click("Back to recordings");

            let other = recording.with_file_name("2025-12-31 17-00.wav");
            let other_raw = crate::processing::transcript_path(&other);
            std::fs::copy(&recording, &other).unwrap();
            std::fs::write(&other_raw, partial).unwrap();
            refresh(&mut shell);
            let view = crate::sessions::Made::Transcript as usize;
            shell.click(&format!("id:recording-read-{}-{view}", other.display()));
            shell.expect_contains(&format!("1 of 3 parts. {waiting}"));
            shell.click("Back to recordings");
            std::fs::remove_file(other).unwrap();
            std::fs::remove_file(other_raw).unwrap();
            shell.update_and_notify(|root| root.app.sessions.simulate_job_end(Ok(None)));
        } else {
            assert!(!shell.has_text(|words| words.contains("api.openai.com")));
        }
    }
    std::fs::remove_file(&raw).unwrap();
    refresh(&mut shell);
    shell.expect_contains("earlier transcript text");
    shell.expect_contains("api.openai.com gets all audio.\nCodex");
    shell.expect_contains("current draft notes and events");
    shell.expect_contains("any saved first pass (none saved)");
    shell.expect_contains("several minutes");
    shell.click_starting("Process:");
    shell.capture("recording__03-processed__1200x800");

    // A Timeline file that cannot be read keeps its bytes.
    let wolves = "Add to Timeline: Wolves at the bridge (0)";
    let undo = "Undo add Wolves at the bridge";
    let timeline = shell.read_app(|app| app.timeline.path().unwrap().to_owned());
    let write_timeline = |shell: &mut Shell, words: &[u8]| {
        std::fs::write(&timeline, words).unwrap();
        shell.update_and_notify(|root| root.app.timeline.reload());
    };
    // Another event keeps the file when the DM takes the marker back.
    shell.update_app(|app| app.timeline.add(crate::timeline::Kind::Day, None));
    shell.click_through(&[wolves, undo]);
    shell.update_app(|app| app.timeline.save());
    let saved = std::fs::read(&timeline).unwrap();
    write_timeline(&mut shell, b"invalid: [");
    shell.click(wolves);
    assert_eq!(std::fs::read(&timeline).unwrap(), b"invalid: [");
    write_timeline(&mut shell, &saved);
    shell.click(wolves);
    shell.expect_no_target(wolves, "one marker is one event");
    shell.click(undo);
    shell.expect_unclipped(wolves);

    // Two markers with one name differ by their facts, and each opens at its own line.
    let marked = crate::processing::marked_path(&recording);
    let ford = r#"<!-- splat:event kind="short_rest" at="00:12:00" title="Camp" place="Ford" duration="1 hour" -->"#;
    let mill = ford.replace("Ford", "Mill");
    let summary = crate::processing::summary_path(&recording);
    let original = std::fs::read(&summary).unwrap();
    std::fs::write(&summary, format!("The recap.\n\n{ford}\nA quiet camp.")).unwrap();
    refresh(&mut shell);
    let source = format!("id:marker-at-{}-2", recording.display());
    let at = shell.scroll_into_view(&source);
    shell.hint_at(at, "Read the summary here");
    shell.expect_words("Read the summary here");
    shell.click(&source);
    shell.expect_contains("A quiet camp.");
    assert_eq!(
        shell.read_app(|app| app.sessions.reading.as_ref().unwrap().made),
        crate::sessions::Made::Summary
    );
    shell.click("Back to recordings");
    std::fs::write(&summary, original).unwrap();
    let long = "Along the river.\n\n".repeat(65);
    let write = |one: &str, two: &str| {
        let text = format!(
            "## 00:00:00\n\nBefore.\n\n## 00:10:00\n\n{one}\nFirst watch.\n\n{long}{two}\nSecond watch.\n\n{long}The ferry arrived.\n\n{long}"
        );
        std::fs::write(&marked, text).unwrap();
    };
    write(&mill, ford);
    refresh(&mut shell);
    shell.click(&format!("id:marker-at-{}-1", recording.display()));
    let drawn = |shell: &mut Shell, words: &str| {
        shell.settle();
        shell.visible_words().any(|line| line.contains(words))
    };
    assert!(drawn(&mut shell, "Second watch.") && !drawn(&mut shell, "First watch."));
    shell.capture("recording__04-marker__1200x800");
    let at_top = |shell: &mut Shell| {
        let column = shell.expect_unclipped("Recording text");
        let line = shell.expect_unclipped("Marker line");
        assert!((line.top() - column.top()).abs() < px(1.0), "{line:?}");
        let add = shell.expect_unclipped("Add to Timeline: Camp (1)");
        assert!(line.contains(&add.center()));
    };
    at_top(&mut shell);
    // The event goes on the Timeline from its place in the text, with the Undo of the list.
    let before = shell.event_count();
    shell.click_through(&["Add to Timeline: Camp (1)", "Undo add Camp"]);
    assert_eq!(shell.event_count(), before);
    shell.click("Open audio");
    let opened = shell.read(|root| root.opened_files.last().cloned());
    assert_eq!(opened, crate::gui::kit::file::file_url(&recording));
    shell.focus_window_again();
    shell.type_in("Find in recording", "ferry");
    shell.click("Go to match");
    assert!(drawn(&mut shell, "The ferry arrived."));
    shell.expect_no_target("Marker line", "the match is not an event");
    shell.type_in("Find in recording", "Camp");
    shell.click_through(&["Next match", "Go to match"]);
    at_top(&mut shell);
    // The marker of the text on the screen is not in the file now: its line adds nothing.
    let before = shell.event_count();
    write(ford, &mill);
    shell.click("Add to Timeline: Camp (1)");
    assert_eq!(shell.event_count(), before);
    shell.expect_no_target("Marker line", "the text is older than the list");
    write(&mill, ford);
    refresh(&mut shell);
    shell.click("Add to Timeline: Camp (1)");
    shell.click("On the Timeline");
    assert_eq!(shell.page(), crate::Page::Timeline);
    shell.click("Undo add Camp");
    shell.click_through(&["Session", "Back to recordings"]);
    // The file changes after the row was drawn: the old row adds nothing.
    let before = shell.event_count();
    write(ford, &mill);
    shell.click("Add to Timeline: Camp (1)");
    assert_eq!(shell.event_count(), before);
    shell.expect_contains("The recording changed.");
    write(&mill, ford);
    refresh(&mut shell);
    shell.click("Add to Timeline: Camp (1)");
    let saved = crate::timeline::parse(&std::fs::read_to_string(&timeline).unwrap()).unwrap();
    let camp = saved.iter().find(|event| event.place == "Ford").unwrap();
    let key = format!(
        r#"["{}","{}","00:12:00","short_rest","Camp","Ford","1 hour"]"#,
        shell.selected_session().unwrap(),
        recording.file_stem().unwrap().to_str().unwrap(),
    );
    assert_eq!(camp.marker, key, "the saved key of the marker");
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

    // Reprocessing can split a part while the DM is reading a different result.
    shell.click("Back to recordings");
    shell.update_and_notify(|root| review_job(root, 5));
    shell.click_through(&["Transcript", "Go to a time", "2 of 2 · 00:10:00"]);
    shell.expect_contains("First watch.");
    shell.click_through(&["Recording view", "Raw transcript"]);
    shell.expect_contains("The party held the bridge.");
    let revised =
        "## 00:00:00\nBefore.\n## 00:04:00\nAt the ford.\n## 00:11:00\nThe watch changed.\n";
    std::fs::write(&marked, revised).unwrap();
    shell.update_and_notify(|root| root.app.sessions.simulate_job_end(Ok(None)));
    shell.expect_contains("The party held the bridge.");
    shell.click_through(&["Recording view", "Transcript"]);
    shell.capture("recording__11-return-to-time__1200x800");
    shell.expect_contains("The watch changed.");
    shell.expect_contains("3 of 3 · 00:11:00");

    // Returning to the same part keeps the scroll and ends the new success.
    shell.click("Back to recordings");
    write(&mill, ford);
    shell.update_and_notify(|root| review_job(root, 5));
    shell.click("Transcript");
    shell.type_in("Find in recording", "ferry");
    shell.click("Go to match");
    assert!(drawn(&mut shell, "The ferry arrived."));
    shell.click_through(&["Recording view", "Raw transcript"]);
    shell.expect_contains("The party held the bridge.");
    shell.update_and_notify(|root| root.app.sessions.simulate_job_end(Ok(None)));
    shell.expect_contains("is processed.");
    shell.click_through(&["Recording view", "Transcript"]);
    assert!(drawn(&mut shell, "The ferry arrived."));
    shell.capture("recording__12-return-to-line__1200x800");
    assert!(!shell.has_text(|words| words.contains("is processed.")));
}

fn processed_recording(name: &str) -> Shell {
    let mut shell = Shell::new(name, Seed::Campaign);
    new_session_on_page(&mut shell, "The Bridge");
    shell.update_app(|app| app.processing.simulate_keys());
    shell.click_through(&["Record", "Start recording", "Stop recording"]);
    shell.choose_menu("Left panel view", "Recordings");
    shell.click_starting("Process:");
    shell
}

#[test]
fn closing_during_replacement_leads_to_process_again() {
    let name = "recording-replace-close";
    let mut shell = processed_recording(name);
    let session = shell.selected_session().unwrap();
    let (clip, menu) = first_recording(&mut shell);
    let summary = crate::processing::summary_path(&clip);
    let before = std::fs::read(&summary).unwrap();
    let checked = crate::processing::marked_path(&clip);
    let transcript = std::fs::read(&checked).unwrap();
    shell.update_and_notify(|root| review_job(root, 5));
    shell.expect_contains("Pass 2 of 2");
    shell.press("ctrl-q");
    shell.expect_contains("The saved summary and checked transcript stay.");
    shell.expect_contains("The first pass may have changed.");
    shell.expect_contains("Choose Process again… in the recording’s menu");
    shell.expect_contains("repeat both text passes from the raw transcript");
    assert!(!shell.has_text(|line| line.contains("Continue processing")));
    shell.capture("recording-replace-close__01-stop__1200x800");
    let size = shell.size();
    assert!(shell.click_to_close("Stop and close"));
    let mut shell = shell.restart_after_close(name, size);
    shell.show_page(Page::Sessions);
    shell.update_app(|app| {
        app.processing.simulate_keys();
        app.sessions.open_recording(session, clip);
    });
    shell.expect_unclipped(&menu);
    shell.expect_words("Processed");
    assert!(Query::from("Continue processing:").starting().is_none());
    shell.click_through(&[&menu, "Process again…"]);
    shell.expect_contains("for two passes. The audio is not sent again.");
    shell.expect_focus("Not now");
    shell.click("Not now");
    assert_eq!(std::fs::read(&summary).unwrap(), before);
    assert_eq!(std::fs::read(checked).unwrap(), transcript);

    // Archiving just the summary changes the outgoing text. Archiving all
    // the results instead makes speech necessary again.
    let (clip, _) = first_recording(&mut shell);
    let first = crate::processing::cleaned_path(&clip);
    let refresh =
        |shell: &mut Shell| shell.update_and_notify(|root| root.app.sessions.refresh_recordings());
    shell.click_through(&[&menu, "Process again…"]);
    shell.expect_focus("Not now");
    std::fs::remove_file(&summary).unwrap();
    refresh(&mut shell);
    shell.expect_no_target(
        "Replace the results",
        "Continue would now use the saved first pass",
    );
    shell.expect_contains("gets the saved first pass (unchecked)");
    shell.expect_contains("The audio is not sent again.");

    // Dispatch the action already drawn, before the next scan.
    let shown = shell.read_app(|app| app.sessions.recordings[0].clone());
    std::fs::write(&first, "My new first pass.").unwrap();
    shell.update_and_notify(|root| {
        let app = &mut root.app;
        app.sessions
            .process_recording(&root.ctx, &shown, false, &app.processing, &app.timeline);
    });
    shell.settle();
    shell.expect_contains("The recording files changed. Nothing was sent.");
    assert!(
        !summary.exists(),
        "the old action cannot use the new first pass"
    );
    assert_eq!(
        std::fs::read_to_string(&first).unwrap(),
        "My new first pass."
    );

    std::fs::write(&summary, before).unwrap();
    refresh(&mut shell);
    shell.click_through(&[&menu, "Process again…"]);
    shell.expect_focus("Not now");
    for made in crate::sessions::Made::ALL {
        std::fs::remove_file(made.path(&clip)).unwrap();
    }
    refresh(&mut shell);
    shell.expect_no_target("Replace the results", "the matching files are gone");
    shell.expect_contains("api.openai.com gets all audio.");
    assert!(!shell.has_text(|line| line.contains("The audio is not sent again.")));
    shell.click_starting("Process:");
    shell.expect_contains("is processed.");
}

const CUT_OFF: &str = "The model stopped at its length limit, so the result is cut off. The raw transcript is whole. Choose a model with a longer limit in Settings to process all of it.";

fn finish_cut_off(shell: &mut Shell, recording: &std::path::Path, session: &str) {
    std::fs::write(crate::processing::warning_path(recording), CUT_OFF).unwrap();
    shell.update_and_notify(|root| root.app.sessions.simulate_job_end(Ok(Some(CUT_OFF.into()))));
    shell.settle();
    shell.expect_unclipped("Add to notes");
    shell.expect_unclipped(CUT_OFF);
    shell.expect_contains(&format!(
        "Check the warning for “{session}” · {} before you use the result.",
        crate::sessions::recording_title(recording)
    ));
    assert!(!shell.has_text(|words| words.contains("is processed.")));
}

/// Process again and Delete take only the files that the DM saw.
#[test]
fn a_synced_summary_survives_process_again_and_delete() {
    use splat_campaign::file_batch::trash::{TestTrash, set_test_trash};
    let mut shell = processed_recording("recording-delete");
    let (recording, menu) = first_recording(&mut shell);
    let summary = crate::processing::summary_path(&recording);
    let read = || std::fs::read_to_string(&summary).unwrap();
    let success = format!(
        "“Session 1: The Bridge” · {} is processed.",
        crate::sessions::recording_title(&recording)
    );
    shell.expect_contains(&success);
    // Reading another recording leaves this result and its history alone.
    let other = recording.with_file_name("Earlier.wav");
    let previous = crate::processing::summary_path(&other);
    std::fs::write(&previous, "At the old crossing.").unwrap();
    shell.update_and_notify(|root| root.app.sessions.refresh_recordings());
    let view = crate::sessions::Made::Summary as usize;
    shell.click(&format!("id:recording-read-{}-{view}", other.display()));
    shell.expect_contains("At the old crossing.");
    shell.expect_contains(&success);
    shell.click("Back to recordings");
    std::fs::remove_file(previous).unwrap();
    shell.update_and_notify(|root| root.app.sessions.refresh_recordings());
    // The DM can read the previous result while the new one is being made.
    let draft = note_words(&mut shell);
    shell.update_and_notify(|root| review_job(root, 5));
    shell.click("Summary");
    assert!(!shell.has_text(|words| words.contains("is processed.")));
    shell.click("Recent actions");
    shell.expect_contains(&success);
    shell.press("escape");
    // The warning is already above the draft. Find searches only what the DM reads.
    shell.type_in("Find in recording", "LLM");
    shell.expect_words("No matches");
    shell.press("ctrl-a");
    shell.type_text("cinder wolves");
    shell.expect_words("1 of 1");
    shell.click("Go to match");
    shell.expect_contains("cinder wolves");
    shell.click("Add to notes");
    shell.expect_note(&draft, "an earlier result cannot be added while processing");
    let revised = "The revised recap.";
    std::fs::write(&summary, revised).unwrap();
    finish_cut_off(&mut shell, &recording, "Session 1: The Bridge");
    shell.expect_contains(revised);
    shell.capture("recording__10-revised__1200x800");
    shell.type_in("Find in recording", "length limit");
    shell.expect_words("No matches");
    shell.press("escape");
    std::fs::remove_file(crate::processing::warning_path(&recording)).unwrap();
    let synced = "The new words from the vault.";
    std::fs::write(&summary, synced).unwrap();
    shell.click("Add to notes");
    shell.expect_note(&draft, "the changed file must be read before adding it");
    shell.expect_contains(synced);
    shell.click("Add to notes");
    shell.expect_in_note(synced, "the reviewed summary");
    shell.click("Undo add Recording summary");
    shell.expect_note(&draft, "Undo restores the earlier draft");
    shell.click("Back to recordings");
    shell.click_through(&[&menu, "Process again…"]);
    std::fs::write(&summary, "The synced summary.").unwrap();
    shell.click("Replace the results");
    assert!(!has_words(&mut shell, "is processed"));
    assert_eq!(read(), "The synced summary.");

    let data = shell.home().join(".data");
    let gone = data
        .join("Trash/files")
        .join(recording.file_name().unwrap());
    set_test_trash(TestTrash::default());
    shell.click_through(&[&menu, "Delete…"]);
    shell.expect_contains("for good. You cannot undo this.");
    shell.click("Keep the recording");
    let data = Some(data);
    set_test_trash(TestTrash { data, top: None });
    shell.click_through(&[&menu, "Delete…"]);
    shell.expect_contains("to the Trash.");
    shell.capture("recording__05-delete__1200x800");
    std::fs::write(&summary, "The summary synced again.").unwrap();
    shell.click("Delete recording");
    let name = summary.file_name().unwrap().to_string_lossy();
    shell.expect_contains(&format!("{name} stays. It changed after you chose Delete."));
    assert_eq!(read(), "The summary synced again.");
    assert!(!recording.exists() && gone.exists());
}

/// The WAV can be read even when neither the transcript nor the failure can be saved.
#[test]
fn a_failed_transcript_save_stays_on_its_recording() {
    let mut shell = Shell::new("recording-write-denied", Seed::Campaign);
    new_session_on_page(&mut shell, "The crossing");
    shell.update_app(|app| app.processing.simulate_keys());
    shell.click_through(&["Record", "Start recording", "Stop recording"]);
    shell.choose_menu("Left panel view", "Recordings");
    let (clip, _) = first_recording(&mut shell);
    let folder = clip.parent().unwrap();
    let transcript = crate::processing::transcript_path(&clip);
    let name = transcript.file_name().unwrap().to_string_lossy();
    let reason = format!("no permission to save {name}");
    folder_mode(folder, 0o555);
    shell.click_starting("Process:");
    shell.update_and_notify(|root| root.app.sessions.refresh_recordings());
    assert!(!transcript.exists());
    shell.expect_no_target("Open in Session", "the complete row explains the failure");
    shell.expect_contains(&reason);
    shell.expect_contains("Processing failed");
    shell.click("World");
    shell.expect_contains(&reason);
    shell.click("Open in Session");
    shell.expect_contains(&reason);
    shell.expect_no_target("Open in Session", "the reason is on the row");
    shell.capture_step("recording-write-denied__row");
    folder_mode(folder, 0o755);
    shell.click("World");
    let moved = clip.with_extension("away");
    std::fs::rename(&clip, &moved).unwrap();
    shell.click("Open in Session");
    shell.expect_contains(&reason);
    shell.expect_contains(&clip.display().to_string());
    shell.expect_words("No recordings found");
    shell.expect_unclipped("Check again");
    let rail = shell.expect_unclipped("id:rail-recording");
    shell.hint_at(rail.center(), "Check again in Session.");
    std::fs::rename(&moved, &clip).unwrap();
    shell.click("Check again");
    shell.expect_contains(&reason);
    shell.expect_no_target("Check again", "the row shows the original failure");
    shell.click_starting("Continue processing:");
    shell.expect_contains("is processed.");
    assert!(transcript.exists());
    shell.click("World");
    assert!(!shell.has_text(|words| words.contains(&reason)));
}

/// A failed or cancelled job leads to its own clip and explains how to retry it.
#[test]
fn a_failed_job_goes_on_from_its_own_clip() {
    let mut shell = Shell::new("recording-failed", Seed::Campaign);
    new_session_on_page(&mut shell, "Failed processing");
    let first = shell.selected_session().unwrap();
    shell.update_app(|app| app.processing.simulate_keys());
    let record = ["Record", "Start recording", "Stop recording"];
    shell.click_through(&record);
    let (earlier, _) = first_recording(&mut shell);
    let busy = "The service is busy. Wait, then choose Continue processing.";
    fail_recording_review(&mut shell, busy);
    shell.click_through(&record);
    shell.update_and_notify(|root| review_job(root, 9));
    shell.press("ctrl-q");
    shell.expect_contains("Splat keeps the finished parts.");
    assert!(!shell.has_text(|line| line.contains("Process again…")));
    shell.press("escape");
    shell.update_and_notify(|root| root.app.sessions.simulate_job_end(Err(busy.into())));
    shell.expect_contains("(2)");
    let (clip, menu) = first_recording(&mut shell);
    new_session(&mut shell, "Another evening");
    shell.click("World");
    shell.screen_reader();
    assert_ne!(earlier, clip);
    let subject = |path: &std::path::Path| {
        format!(
            "“Session 1: Failed processing” · {}",
            crate::sessions::recording_title(path)
        )
    };
    for path in [&earlier, &clip] {
        shell.expect_contains(&format!(
            "completed work for {}.",
            crate::sessions::recording_title(path)
        ));
        for action in ["Open in Session", "Dismiss this message"] {
            shell.accessible("Button", &format!("{action}: {}", subject(path)));
        }
    }
    shell.capture_step("recording-failed__two-failures");
    shell.click(&format!("Dismiss this message: {}", subject(&earlier)));
    shell.expect_no_target(
        &format!("Open in Session: {}", subject(&earlier)),
        "only the earlier failure was dismissed",
    );
    shell.expect_unclipped(&format!("Open in Session: {}", subject(&clip)));
    shell.expect_contains("Processing “Session 1: Failed processing” failed.");
    shell.capture("recording__06-failed-elsewhere__1200x800");
    shell.click("Open in Session");
    assert_eq!(shell.selected_session(), Some(first));
    let raw = crate::sessions::Made::Transcript as usize;
    shell.click(&format!("id:recording-read-{}-{raw}", clip.display()));
    shell.expect_contains("Processing “Session 1: Failed processing” failed.");
    shell.click("Back to recordings");
    // The DM wrote a summary while the job waited. It stays.
    let summary = crate::processing::summary_path(&clip);
    let own = "---\nsummary_model: \"test\"\n---\n\nThe DM’s own recap.\r\n";
    let read = || std::fs::read_to_string(&summary).unwrap();
    std::fs::write(&summary, own).unwrap();
    shell.update_and_notify(|root| root.app.sessions.refresh_recordings());
    let retry = format!("Continue processing: {}", crate::sessions::file_stem(&clip));
    shell.click(&retry);
    assert_eq!(read(), own);
    shell.expect_contains("It replaces the summary");
    shell.expect_contains(&format!(
        "review for {}.",
        crate::sessions::recording_title(&clip)
    ));
    // The question about its results approves nothing for another button.
    shell.click_through(&[&menu, "Process again…"]);
    shell.click(&retry);
    assert_eq!(read(), own);
    shell.click("Not now");

    let again = "Continue processing asks before repeating both text passes";
    let error = "Codex stopped with exit status 1. Service unavailable.";
    fail_recording_review(&mut shell, error);
    shell.click("World");
    shell.expect_contains(&format!("{error} {again}"));
    shell.capture_step("recording-failed__replacement");
    shell.click("Open in Session");
    shell.expect_contains(&format!("{error} {again}"));
    assert_eq!(read(), own);
    fail_recording_review(&mut shell, crate::processing::CANCELLED);
    shell.expect_contains("cancelled");
    shell.expect_contains(again);
    shell.expect_contains("for two passes. The audio is not sent again.");
    shell.click("World");
    shell.expect_contains(again);
    shell.click("Open in Session");
    shell.click(&retry);
    shell.expect_contains("It replaces the summary");
    shell.click("Not now");
    assert_eq!(read(), own);
    // Two clips of one session have separate routes, even in the same minute.
    shell.click_through(&record);
    fail_recording_review(&mut shell, crate::processing::CANCELLED);
    let (later, later_menu) = first_recording(&mut shell);
    assert_ne!(later, clip);
    let cancelled = |path: &std::path::Path| {
        format!(
            "Processing cancelled for “Session 1: Failed processing” · {}.",
            crate::sessions::recording_title(path)
        )
    };
    shell.click("World");
    shell.expect_contains(&cancelled(&clip));
    shell.expect_contains(&cancelled(&later));
    shell.capture_step("recording-failed__two-cancellations");
    shell.resize(960., 640.);
    for (index, menu) in [(0, &menu), (1, &later_menu)] {
        shell.click(&format!("id:banner-{index}-Open in Session"));
        assert_eq!(shell.selected_session(), Some(first));
        let (button, pane) = Query::from(menu.as_str()).control();
        assert!(
            button.top() >= pane.top() && button.top() < pane.top() + button.size.height,
            "{button:?} at the top of {pane:?}"
        );
        shell.click("World");
    }
    shell.click("id:banner-0-Dismiss this message");
    assert!(!shell.has_text(|text| text.contains(&cancelled(&clip))));
    shell.expect_contains(&cancelled(&later));
    // A partial read keeps Retry. A complete list without the clip must name it
    // even though a different recording still has a row here.
    let folder = later.parent().unwrap();
    let archived = folder.with_file_name("Archived");
    std::fs::create_dir(&archived).unwrap();
    let files = [
        later.clone(),
        crate::processing::transcript_path(&later),
        later.with_extension("state.txt"),
    ];
    let away = |path: &std::path::Path| archived.join(path.file_name().unwrap());
    for path in &files {
        std::fs::rename(path, away(path)).unwrap();
    }
    folder_mode(folder, 0o111);
    shell.click("Open in Session");
    shell.expect_contains("could not list all recordings");
    shell.expect_contains(&cancelled(&later));
    shell.expect_no_target("Check again", "the read is incomplete");
    folder_mode(folder, 0o755);
    shell.click("id:retry-recordings");
    shell.expect_contains(&cancelled(&later));
    shell.expect_contains(&later.display().to_string());
    shell.expect_unclipped("Check again");
    shell.capture_step("recording-failed__missing");
    for check in [2, 3] {
        shell.click("Check again");
        let checked = format!("Check {check} complete. {}", cancelled(&later));
        shell.expect_contains(&checked);
        shell.expect_contains(&later.display().to_string());
        shell.expect_unclipped("Check again");
        shell.update_and_notify(|root| root.app.sessions.refresh_recordings());
        shell.expect_contains(&checked);
    }
    shell.capture_step("recording-failed__still-missing");
    folder_mode(folder, 0o111);
    shell.click("Check again");
    shell.expect_unclipped("id:retry-recordings");
    shell.expect_no_target("Check again", "the latest scan is incomplete");
    assert!(!shell.has_text(|words| words.contains("Check 3 complete.")));
    folder_mode(folder, 0o755);
    shell.click("id:retry-recordings");
    shell.expect_unclipped("Check again");
    for path in &files {
        std::fs::rename(away(path), path).unwrap();
    }
    shell.click("Check again");
    shell.expect_unclipped(&later_menu);
    shell.expect_no_target("Check again", "the restored row owns the cancellation");
    // A job outlives its note: closing Splat still asks to stop it.
    shell.update(|root, _, cx| {
        review_job(root, 9);
        let note = root.app.sessions.gv_selected_note().unwrap();
        std::fs::remove_file(&note.path).unwrap();
        root.app.sessions.refresh();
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
        let bran = dir.join(folder).join("Bran.md");
        std::fs::write(bran, format!("# Bran\n\n{words}\n")).unwrap();
    }
    shell.reload_index(None);
    new_session_on_page(&mut shell, TITLE);
    set_note(&mut shell, "Met");
    shell.end_of_note();
    shell.type_text(" [[cinder wolf");
    shell.key_down("enter");
    assert_eq!(note_words(&mut shell), "Met [[Cinder Wolf]]");
    shell.repeat_key("enter");
    shell.key_down("enter");
    shell.key_up("enter");
    shell.expect_note("Met [[Cinder Wolf]]", "holding Enter only picks the link");
    shell.key_down("enter");
    shell.repeat_key("enter");
    shell.key_up("enter");
    shell.expect_note("Met [[Cinder Wolf]]\n\n", "a fresh Enter repeats");
    shell.press("backspace backspace");
    // Two notes with one name: the link names the one that the DM chose.
    shell.type_text(" [[bran");
    shell.click_starting("Bran · Places");
    shell.press("ctrl-s");
    let saved = review_saved_body(&mut shell);
    assert_eq!(saved, "Met [[Cinder Wolf]] [[Places/Bran|Bran]]");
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
        let path = dir.join(folder).join(format!("{name}.md"));
        if kind == "npc" {
            let template = dir.join("Sessions/Templates/NPC.md");
            outside::create(&template, [0xff]).unwrap();
            shell.press("enter");
            shell.expect_note(&typed, "a refused entry restores the command");
            assert!(!path.exists());
            shell.repair_template(&template, None);
            assert!(!path.exists());
        }
        shell.press("enter");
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
    let select = |shell: &mut Shell| {
        shell.end_of_note();
        shell.press("shift-left shift-left shift-left shift-left shift-left");
    };
    // They are a search of Lookup too, by a key, by the menu and by a second Ctrl+K.
    for way in ["ctrl-shift-k", "menu", "ctrl-k ctrl-k"] {
        select(&mut shell);
        if way == "menu" {
            shell.press("shift-f10");
            shell.capture("session-slash__02-look-up-the-words__1200x800");
            shell.click(Query::menu("Look up “smith”"));
        } else {
            shell.press(way);
        }
        assert_eq!(shell.lookup_query(), "smith", "{way}");
        shell.expect_no_target("Find a note", "the picker gives way");
        assert_eq!(note_words(&mut shell), "Ask the smith");
        shell.click("Clear");
        shell.click("Close Lookup");
    }
    select(&mut shell);
    shell.press("ctrl-k");
    shell.expect_words("Ctrl+K again searches everything in Lookup.");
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

    // Cutting the first sentence brings the second link to the cut. Its
    // identical Markdown belongs to the DM, even after a save.
    set_note(&mut shell, "At ");
    shell.end_of_note();
    shell.type_text("/loc");
    shell.press("enter");
    shell.type_text("Glass Fort");
    shell.press("enter");
    let fort = dir.join("Locations/Glass Fort.md");
    let file = std::fs::read(&fort).unwrap();
    let undo = "Undo add “Glass Fort”";
    shell.expect_unclipped(undo);
    shell.click("id:session-source");
    let note = shell.focus_note_at("At [[Glass Fort]]".len());
    shell.insert_text(" first. [[Glass Fort]] stands.");
    let first = "At [[Glass Fort]] first. ";
    let second = "[[Glass Fort]] stands.";
    let both = format!("{first}{second}");
    shell.expect_note(&both, "the command and the DM each put in one link");
    shell.update(|_, window, cx| note.select(0..first.len(), window, cx));
    shell.press("ctrl-x ctrl-s");
    assert_eq!(review_saved_body(&mut shell), second);
    if shell.has_target("Recent actions") {
        shell.click("Recent actions");
    }
    shell.expect_no_target(undo, "the first link went with the cut");
    shell.expect_contains("The link to “Glass Fort” changed");
    assert_eq!(std::fs::read(&fort).unwrap(), file);
    shell.focus_note_at(0);
    shell.undo_to_note(&both, "the cut is still in the typing history");
    shell.press("ctrl-shift-z");
    shell.expect_note(second, "Redo cuts only the first sentence");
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
    let inside = folder.strip_prefix(&campaign).unwrap().display();
    let stamp = crate::hermetic::image_stamp();
    let [first, second] = ["", " 1"].map(|more| format!("Pasted image {stamp}{more}.webp"));
    let bytes = [
        b"RIFF\x04\0\0\0WEBPfirst".as_slice(),
        b"RIFF\x04\0\0\0WEBPsecond",
    ];
    for (bytes, name) in bytes.into_iter().zip([&first, &second]) {
        let image = gpui::Image::from_bytes(gpui::ImageFormat::Webp, bytes.to_vec());
        shell.update(move |_, _, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_image(&image));
        });
        shell.in_window(|window, cx| {
            let key = gpui::Keystroke::parse_with_os("ctrl-v", cx.platform_info().os).unwrap();
            window.dispatch_keystroke(key.clone(), cx);
            window.dispatch_event(
                gpui::PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke: key }),
                cx,
            );
            assert!(
                !folder.join(name).exists(),
                "paste must return before the save"
            );
        });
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

    // The first paste still owns its place until the copy is ready.
    shell.focus_note_at(5);
    shell.in_window(|window, cx| {
        for bytes in bytes {
            let image = gpui::Image::from_bytes(gpui::ImageFormat::Webp, bytes.to_vec());
            cx.write_to_clipboard(gpui::ClipboardItem::new_image(&image));
            let key = gpui::Keystroke::parse_with_os("ctrl-v", cx.platform_info().os).unwrap();
            window.dispatch_keystroke(key, cx);
        }
    });
    shell.expect_contains("Splat skipped 1 image from the later request");
    shell.expect_contains("The previous import was still in progress.");
    shell.expect_unclipped("Window results");
    shell.expect_note(&both, "only the first request was accepted");
    assert_eq!(std::fs::read(folder.join(&first)).unwrap(), bytes[0]);
    assert_eq!(std::fs::read(folder.join(&second)).unwrap(), edited);
    assert!(!folder.join(format!("Pasted image {stamp} 2.webp")).exists());
    shell.capture("session-image-busy__1200x800");
    shell.click("id:older-results");
    shell.click(&format!("Undo add “{first}”"));
    shell.expect_note(&left, "Undo the first of the quick pastes");
    assert!(!folder.join(&first).exists());

    // The vault's attachment folder can change campaigns between Paste and Undo.
    outside::create(
        campaign.join(".obsidian/app.json"),
        r#"{"attachmentFolderPath":"Old"}"#,
    )
    .unwrap();
    let old = campaign.join("Old");
    let owner = old.join("Game.md");
    let image = gpui::Image::from_bytes(gpui::ImageFormat::Webp, bytes[0].to_vec());
    shell.clip(gpui::ClipboardItem::new_image(&image));
    shell.end_of_note();
    shell.press("ctrl-v");
    let with_map = format!("{left}![[Old/{first}]]");
    shell.expect_note(&with_map, "the chosen folder is available");
    std::fs::write(
        &owner,
        crate::library::note_text("Other", "campaign", Some("other")),
    )
    .unwrap();
    let undo = format!("Undo add “{first}”");
    shell.click(&undo);
    shell.expect_note(
        &with_map,
        "Undo must keep the other campaign’s image and its embed",
    );
    assert_eq!(std::fs::read(old.join(&first)).unwrap(), bytes[0]);
    shell.expect_contains(&format!("Old/{first} belongs to another campaign"));
    shell.capture("session-image__other-campaign__1200x800");
    let address = url::Url::from_file_path(old.join(&first)).unwrap();
    shell.end_of_note();
    shell.clip(gpui::ClipboardItem::new_string(address.to_string()));
    shell.press("ctrl-v");
    shell.expect_note(&with_map, "no broken link to a hidden image");
    shell.clip(gpui::ClipboardItem::new_image(&image));
    shell.press("ctrl-v");
    shell.expect_note(
        &format!("{with_map}![[{inside}/{first}]]"),
        "paste beside the note instead",
    );
    assert_eq!(std::fs::read(folder.join(&first)).unwrap(), bytes[0]);
    assert!(!old.join(&second).exists());

    // An identical embed typed after Undo is a new edit, not Redo of the paste.
    let before = note_words(&mut shell);
    shell.end_of_note();
    shell.clip(gpui::ClipboardItem::new_image(&image));
    shell.press("ctrl-v");
    let third = format!("Pasted image {stamp} 2.webp");
    let undo = format!("Undo add “{third}”");
    let embed = format!("![[{inside}/{third}]]");
    let typed = format!("{before}{embed}");
    shell.expect_note(&typed, "the paste has its own file and link");
    shell.expect_unclipped(&undo);
    shell.press("ctrl-z ctrl-shift-z");
    shell.expect_note(&typed, "the same paste came back");
    shell.press("ctrl-z");
    shell.expect_note(&before, "Undo takes out just the latest map");
    shell.click("id:session-source");
    shell.focus_note_at(before.len());
    shell.insert_text(&embed);
    shell.expect_note(&typed, "the DM typed the same embed");
    if !shell.has_target(&undo) {
        shell.click("Recent actions");
    }
    shell.click(&undo);
    shell.expect_note(&typed, "Undo of the paste cannot take the DM’s embed");
    assert_eq!(std::fs::read(folder.join(&third)).unwrap(), bytes[0]);
    shell.focus_note_at(typed.len());
    shell.undo_to_note(&before, "the independently typed embed still has Undo");
}

#[test]
fn a_paste_at_a_new_caret_can_start_before_the_old_copy_finishes() {
    let mut shell = Shell::new("note-paste-retry", Seed::Campaign);
    new_session_on_page(&mut shell, TITLE);
    load_note(&mut shell, "Map: here");
    let file = session_file(&mut shell);
    let folder = file.parent().unwrap();
    let campaign = shell.campaign().path;
    let inside = folder.strip_prefix(&campaign).unwrap().display();
    let stamp = crate::hermetic::image_stamp();
    let name = format!("Pasted image {stamp}.png");
    let copy = folder.join(&name);
    let second = b"\x89PNG\r\n\x1a\n second";
    for (key, left, right) in [("left", "Map: ", "here"), ("f", "Map: f", "")] {
        let note = shell.focus_note_at(5);
        shell.update(|_, window, cx| note.select(5..9, window, cx));
        shell.in_window(|window, cx| {
            let parse = |key| gpui::Keystroke::parse_with_os(key, cx.platform_info().os).unwrap();
            let paste = parse("ctrl-v");
            let mut change = parse(key);
            if key == "f" {
                change.key_char = Some(key.into());
            }
            let clip = |bytes: &[u8]| {
                let image = gpui::Image::from_bytes(gpui::ImageFormat::Png, bytes.to_vec());
                gpui::ClipboardItem::new_image(&image)
            };
            cx.write_to_clipboard(clip(b"\x89PNG\r\n\x1a\n first"));
            window.dispatch_keystroke(paste.clone(), cx);
            assert!(!copy.exists());
            window.dispatch_keystroke(change, cx);
            cx.write_to_clipboard(clip(second));
            window.dispatch_keystroke(paste, cx);
        });
        let expected = format!("{left}![[{inside}/{name}]]{right}");
        shell.expect_note(&expected, "only the second paste reaches the new place");
        assert_eq!(std::fs::read(&copy).unwrap(), second);
        assert!(!folder.join(format!("Pasted image {stamp} 1.png")).exists());
        shell.expect_contains("Splat skipped 1 image from the earlier request");
        shell.expect_contains("The note or selection changed before the next import.");
        shell.click("id:older-results");
        assert!(!shell.has_text(|s| s.contains("The previous import was still in progress.")));
        assert!(!shell.has_text(|s| s.contains("The note is no longer open")));
        if key == "left" {
            shell.capture("session-image-retry__1200x800");
        }
        shell.click(&format!("Undo add “{name}”"));
        shell.expect_note(&format!("{left}{right}"), "Undo keeps the typed text");
        assert!(!copy.exists());
    }
}

#[test]
fn leaving_the_session_during_an_image_paste_explains_the_missing_picture() {
    let mut shell = Shell::new("session-image-away", Seed::Campaign);
    new_session_on_page(&mut shell, TITLE);
    load_note(&mut shell, "Map:\n");
    shell.focus_note_at(5);
    let file = session_file(&mut shell);
    let name = format!("Pasted image {}.webp", crate::hermetic::image_stamp());
    let map = gpui::Image::from_bytes(gpui::ImageFormat::Webp, b"RIFF\x04\0\0\0WEBPmap".to_vec());
    shell.clip(gpui::ClipboardItem::new_image(&map));
    shell.in_window(|window, cx| {
        for key in ["ctrl-v", "ctrl-alt-5"] {
            let key = gpui::Keystroke::parse_with_os(key, cx.platform_info().os).unwrap();
            window.dispatch_keystroke(key, cx);
        }
        window.refresh();
        window.draw(cx).clear(cx);
    });
    assert_eq!(shell.page(), Page::World);
    shell.expect_contains("The note is no longer open for this import.");
    shell.expect_unclipped("Window results");
    shell.capture("session-image-away__1200x800");
    shell.show_page(Page::Sessions);
    shell.expect_note("Map:\n", "the original words stay");
    let copy = file.parent().unwrap().join(name);
    assert!(!copy.exists());

    // Leaving the keyboard is a different interruption from closing the editor.
    shell.click("Timeline");
    shell.press("ctrl-j");
    assert!(note_has_keyboard(&mut shell, true));
    shell.type_then_press_unsettled("", "ctrl-v ctrl-alt-5");
    assert_eq!(shell.page(), Page::World);
    assert!(shell.notes_open());
    shell.expect_contains("The keyboard moved away from the note.");
    assert!(!note_has_keyboard(&mut shell, true));
    shell.expect_note("Map:\n", "the keyboard left the panel");
    assert!(!copy.exists());

    // Closing the campaign is different from leaving the note in that campaign.
    shell.show_page(Page::Sessions);
    shell.focus_note_at(5);
    let root = shell.update(|_, _, cx| cx.entity());
    shell.in_window(|window, cx| {
        let key = gpui::Keystroke::parse_with_os("ctrl-v", cx.platform_info().os).unwrap();
        window.dispatch_keystroke(key, cx);
        root.update(cx, |root, cx| {
            root.app.campaigns.choose(None);
            cx.notify();
        });
    });
    assert!(shell.read_app(|app| app.campaigns.active_id().is_none()));
    shell.expect_contains("The campaign changed.");
    assert!(!copy.exists());
}

#[test]
fn an_image_drop_follows_the_open_notes_panel_across_pages() {
    let mut shell = Shell::new("session-image-panel", Seed::Campaign);
    new_session_on_page(&mut shell, TITLE);
    let body = "The plan.\n\n## What happened\n\nBy the ford.\n";
    load_note(&mut shell, body);
    let path = session_file(&mut shell);
    shell.click("Timeline");
    shell.press("ctrl-j");
    let panel = shell.read(panel_note_handle);
    shell.click("Library");
    assert!(shell.notes_open());
    shell.drop_in_panel_before_world(&panel, &path);
    assert!(shell.notes_open());
    shell.expect_in_note("Ford.png]]ford.", "the draft received the drop");
    shell.capture("session-image-panel__1200x800");
    shell.click("Undo add “Ford.png”");
    shell.expect_note(body, "Undo keeps the plan above the panel");
    assert!(!path.with_file_name("Ford.png").exists());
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
    let read = |path: &std::path::Path| std::fs::read_to_string(path).unwrap();
    let outside = format!("{}\n\nA new trail.", read(&path));
    std::fs::write(&path, &outside).unwrap();
    let mut shell = shell.restart("session-npc", crate::gui::harness::Exit::Crash);
    shell.click("id:rail-saved-drafts-trigger");
    shell.click_starting("NPC · Mey Thistle · Session 1:");
    assert_eq!(read(&path), outside);
    shell.end_of_note();
    let before = note_words(&mut shell);
    shell.click("Resume NPC");
    let file = npcs.join("Mey Thistle.md");
    assert!(!file.exists(), "opening a draft writes nothing");
    shell.click("NPC name");
    shell.press("ctrl-s");
    assert!(read(&file).contains("A red coat"));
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
    let note = note_handle(&mut shell);
    let editor = shell.inspect(|cx| note.scroll(cx).bounds());
    shell.click("Note text");
    shell.wait(std::time::Duration::from_secs(9));
    shell.expect_no_target(undo, "the result expired");
    assert_eq!(editor, shell.inspect(|cx| note.scroll(cx).bounds()));
    let first = shell.selected_session();
    new_session(&mut shell, "Evening tide");
    shell.expect_no_target(undo, "the other session has no discarded NPC");
    shell.expect_no_target("Resume NPC", "and no card");
    shell.open_session(first);
    shell.click_through(&["Recent actions", undo]);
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
    shell.click_through(&["World", "id:rail-saved-drafts-trigger"]);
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
    shell.click("id:rail-saved-drafts-trigger");
    shell.click_starting("Storyline title · High tide · ^east · ");
    shell.expect_no_target("Storyline title", "a finished task makes no storyline");
    shell.click("Copy draft");
    assert_eq!(shell.clipboard_text().as_deref(), Some("High tide"));
    shell.press("escape");
    // A name that a file already has is refused, and the file stays.
    shell.click("id:rail-saved-drafts-trigger");
    shell.click_starting("Location name · The Three Crows · ");
    let location = dir.join("Locations/The Three Crows.md");
    outside::create(&location, "Outside").unwrap();
    shell.press("enter");
    shell.expect_contains("already exists");
    shell.replace_in("Location name", "Four crows");
    shell.press("enter");
    assert!(dir.join("Locations/Four crows.md").exists());
    assert_eq!(std::fs::read_to_string(location).unwrap(), "Outside");
}

/// The page passes links and folds to the editor, and follows a link by its path.
#[test]
fn the_note_draws_embeds_and_follows_links() {
    let mut shell = Shell::new("session-embeds", Seed::Campaign);
    let folder = shell.campaign().path;
    let gate = "# Ferry Landing\n\nAn iron gate on the north road.\n\n> [!read-aloud] At the gate\n> Rust falls from the hinges.\n\n> [!warning] Alarm\n> The hinges scream.\n\n## Guards\n\nTwo guards.\n";
    std::fs::write(folder.join("Ferry Landing.md"), gate).unwrap();
    shell.reload_index(None);
    new_session_on_page(&mut shell, TITLE);
    let words = "## What happened\n\n> [!secret]- Bribes\n> He takes bribes.\n\nThe party paid. %% The ferryman lies. %%\n\n![[Ferry Landing]]\n\n![[Nowhere]]\n\n## At camp\n\nSee [the guards](../Ferry%20Landing.md#Guards) or [the dock](./Ferry%20Landing.md).";
    set_note(&mut shell, words);
    assert!(has_words(&mut shell, "An iron gate"));
    for hidden in ["ferryman lies", "He takes bribes."] {
        assert!(!has_words(&mut shell, hidden));
    }
    shell.capture("session-embeds__1200x800");
    // A folded section hides its embed. Find opens it.
    shell.click("Section: What happened");
    assert!(!has_words(&mut shell, "An iron gate"));
    shell.press("ctrl-f");
    shell.insert_text("iron gate");
    assert!(has_words(&mut shell, "An iron gate"));
    shell.press("escape");
    shell.expect_note(words, "folds write nothing");
    // An outside edit makes an embed above the current match, so the parts of the note move up.
    for (name, line) in [("Map", "Ink."), ("Ford", "Mud.")] {
        std::fs::write(
            folder.join(format!("{name}.md")),
            format!("# {name}\n\n{line}\n"),
        )
        .unwrap();
    }
    shell.reload_index(None);
    let gates = "[[Map]]\n\nEast gate.\n\n![[Ford]]\n\nWest gate.";
    set_note(&mut shell, gates);
    shell.press("ctrl-f");
    shell.insert_text("gate");
    shell.press("enter ctrl-h");
    shell.expect_words("2 of 2");
    let embed = |words: &str| words.replacen("[[Map]]", "![[Map]]", 1);
    change_note_outside(&mut shell, |_, file| embed(file));
    shell.expect_note(&embed(gates), "the note follows the file");
    shell.replace_in("Replace with", "bank");
    shell.click("Replace");
    let west = embed(gates).replace("West gate", "West bank");
    shell.expect_note(&west, "Replace takes the match that is marked");
    shell.press("escape");
    set_note(&mut shell, words);
    // A path is a path: a missing one does not fall back to a note of that name.
    shell.press("ctrl-e");
    shell.focus_note_at(words.find("guards").unwrap() + 2);
    shell.press("ctrl-enter");
    assert_eq!(shell.lookup_entry_name().as_deref(), Some("Ferry Landing"));
    shell.click("Close Lookup");
    shell.focus_note_at(words.find("dock").unwrap() + 2);
    shell.press("ctrl-enter");
    assert!(!shell.lookup_open(), "there is no file at that path");
}

/// A key that finishes a composition must not act on the match under it.
#[test]
fn a_composition_keeps_the_match_in_both_find_fields() {
    use crate::gui::kit::field;

    let note = "East gate. West gate. North gate.";
    for composing in [false, true] {
        for name in ["Find", "Replace with"] {
            for key in [
                "escape",
                "enter",
                "shift-enter",
                "ctrl-enter",
                "ctrl-alt-enter",
            ] {
                let mut shell = Shell::new("session-find-keys", Seed::Campaign);
                new_session_on_page(&mut shell, TITLE);
                set_note(&mut shell, note);
                shell.focus_note_at(0);
                shell.press("ctrl-h");
                let find = name == "Find";
                shell.replace_in(
                    "Replace with",
                    if composing && !find { "ban" } else { "bank" },
                );
                shell.replace_in("Find", if composing && find { "gat" } else { "gate" });
                if !find {
                    shell.click(name);
                    shell.press("end");
                }
                shell.expect_words("1 of 3");
                if composing {
                    let last = if find { "e" } else { "k" };
                    shell.update(|_, window, cx| field::compose_in_focused_field(last, window, cx));
                }
                shell.expect_focus(name);
                assert_eq!(
                    shell.update(|_, window, _| field::composing(window)),
                    composing
                );
                shell.press(key);
                let case = format!("{key} in {name}");
                if !composing {
                    match key {
                        "escape" | "ctrl-enter" => {
                            shell.expect_no_target("Close find", &case);
                            shell.insert_text("bank");
                            shell.expect_note("East bank. West gate. North gate.", &case);
                        }
                        "enter" if find => shell.expect_words("2 of 3"),
                        "shift-enter" => shell.expect_words("3 of 3"),
                        "enter" => shell.expect_note("East bank. West gate. North gate.", &case),
                        "ctrl-alt-enter" => {
                            shell.expect_note("East bank. West bank. North bank.", &case)
                        }
                        _ => unreachable!(),
                    }
                    continue;
                }
                shell.expect_note(note, &case);
                shell.expect_target("Close find", &case);
                shell.expect_focus(name);
                assert!(shell.shows_text("1 of 3"), "{case} moved to another match");
                if key == "escape" {
                    shell.press("escape");
                    shell.expect_no_target("Close find", "the next Escape closes the bar");
                }
            }
        }
    }
}

/// The page's own rules for the editor: line endings, Source, and what ends the text history.
#[test]
fn a_reload_ends_the_text_history() {
    let mut shell = Shell::new("session-note-editor", Seed::Campaign);
    new_session_on_page(&mut shell, TITLE);
    shell.press("ctrl-s");
    let words = note_words(&mut shell);
    let path = session_file(&mut shell);
    let read = || std::fs::read_to_string(&path).unwrap();
    let crlf = read().replace('\n', "\r\n");
    std::fs::write(&path, &crlf).unwrap();
    shell.update_and_notify(|root| root.app.sessions.check_files());
    shell.expect_note(&words, "line endings are not words");
    shell.press("ctrl-s");
    assert_eq!(read(), crlf, "no edit, no write");
    let mark = "## What happened";
    let at = words.find(mark).unwrap() + mark.len();
    let note = shell.focus_note_at(at);
    shell.press("ctrl-e ctrl-e");
    assert_eq!(shell.inspect(|cx| note.caret(cx)), at);
    let outside_above = |shell: &mut Shell, line: &str| {
        change_note_outside(shell, |_, file| {
            file.replacen(mark, &format!("{line}\n\n{mark}"), 1)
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
    let first = shell.selected_session();
    new_session(&mut shell, "Second");
    shell.focus_note();
    shell.type_text("B2");
    let second = note_words(&mut shell);
    let id = shell.selected_session();
    shell.open_session(first);
    shell.focus_note();
    shell.press("ctrl-z");
    shell.open_session(id);
    shell.expect_note(&second, "the other session keeps its words");
    // An event's new title in the notes is an act with its own Undo, not a step of the text.
    let kind = crate::timeline::Kind::LongRest;
    let event = shell.update_app(|app| app.timeline.add(kind, id));
    let linked = format!("{mark}\n\n[[Timeline#^{event}|Long rest]]\n");
    set_note(&mut shell, &linked);
    shell.update_and_notify(|root| {
        let book = &mut root.app.timeline;
        book.edit_event(&event, |event| event.title = "Gate watch".into());
        root.app.sessions.update_event_links(book, &event);
    });
    shell.expect_in_note("|Gate watch]]", "the link has the new title");
    let updated = note_words(&mut shell);
    shell.focus_note();
    shell.press("ctrl-z");
    shell.expect_note(&updated, "Ctrl+Z leaves the update to its own Undo");
}

#[test]
fn a_thought_after_a_run_step_starts_its_own_line() {
    let mut shell = Shell::new("run-step-thought", Seed::Campaign);
    new_session_on_page(&mut shell, "Mica");
    load_note(&mut shell, "## What happened\n\nFerry.");
    crate::gui::pages::run::tests_open::open_saved(&mut shell, crate::fixtures::RUN);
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

#[test]
fn session_carry_over_offered() {
    let name = "session-carry-over";
    let mut shell = Shell::new(name, Seed::Campaign);
    new_session_on_page(&mut shell, "The Burning Shrine");
    let (burning, burning_id) = (session_file(&mut shell), shell.selected_session());
    let last =
        "## What happened\n\nHobb waits.\n\n## Open threads\n\n- [ ] Who burned the ropes?\n";
    set_note(&mut shell, last);
    new_session(&mut shell, "The Crossing");
    shell.expect_words("recap and 1 open thread");
    shell.capture("session-carry-over__01-offered__1200x800");
    let own = "![[My missing session#What happened]]";
    let mark = "## Recap of last time\n";
    shell.replace_in_note(mark, &format!("{mark}\n{own}\n"));
    shell.expect_words("1 open thread");
    shell.press("ctrl-s");
    let path = session_file(&mut shell);
    let before = std::fs::read(&path).unwrap();
    shell.click("Carry over");
    shell.expect_in_note("Who burned the ropes?", "the thread comes over");
    shell.expect_in_note(own, "the DM's own recap stays");
    shell.click("Undo carry over from Session 1");
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let crossing = shell.selected_session();

    // A mistyped tie rule holds up Carry over only for a line that can name a fight.
    // A task comes over. A fight line waits, says why and comes over after the repair.
    shell.click_through(&["Campaign", "Rules and runs"]);
    let ties = "Break initiative ties in roster order";
    shell.click_through(&[ties, "Save run settings"]);
    let rule = shell.campaign().path.join("Rules/Encounter Initiative.md");
    let right = std::fs::read_to_string(&rule).unwrap();
    let wrong = right.replace(" tie: roster", " tie: rooster");
    assert_ne!(wrong, right);
    outside::write(&rule, &wrong).unwrap();
    let plan = |lines: &str| {
        let text = std::fs::read_to_string(&burning).unwrap();
        let body = crate::sessions::body_of(&text);
        let text = text.replace(body, &format!("## Plan for tonight\n\n{lines}\n{last}"));
        outside::write(&burning, text).unwrap();
    };
    plan("- [ ] Pay the ferryman\n");
    let mut shell = shell.reopen(name);
    shell.click("Session");
    shell.open_session(burning_id);
    shell.open_session(crossing);
    shell.expect_words("1 plan line and 1 open thread");
    shell.click("Carry over");
    shell.expect_in_note("- [ ] Pay the ferryman", "a task is no fight");
    shell.click("Undo carry over from Session 1");
    plan("- [ ] Pay the ferryman\n- [[Shrine of Cinders]]\n");
    shell.focus_window_again();
    let carry = shell.expect_unclipped("Carry over").center();
    shell.hint_at(carry, "The selected initiative tie rule is not supported.");
    shell.expect_contains("Rules/Encounter Initiative.md");
    shell.expect_contains("rooster");
    outside::write(&rule, &right).unwrap();
    shell.focus_window_again();
    shell.expect_words("2 plan lines and 1 open thread");
    shell.click("Carry over");
    shell.expect_in_note("- [[Shrine of Cinders]]", "the fight is not played yet");
    shell.click("Undo carry over from Session 1");

    // Back and Forward go between the notes, but not away from words that are not saved.
    shell.press("alt-left");
    let shrine = shell.selected_session();
    assert_ne!(shrine, crossing);
    set_note(&mut shell, "Words in a conflict.\n");
    edit_on_disk_then_flush(&mut shell);
    shell.press("alt-right");
    assert_eq!(shell.selected_session(), shrine);
    shell.expect_note("Words in a conflict.\n", "the words stay");
}

/// Splat offers the session's own file and its live section, and never guesses a section.
#[test]
fn resume_play_waits_for_the_dm() {
    use std::fs;
    let name = "resume-play";
    let resume = "Resume session";
    let mut shell = Shell::new(name, Seed::Campaign);
    saved_grid_without_scene(&mut shell);
    new_session_on_page(&mut shell, "Harbor");
    let harbor = shell.selected_session();
    let path = session_file(&mut shell);
    let words = "## Wharf\n\nThe anchor.\n\n## Ferry\n\nThe boat.\n";
    set_note(&mut shell, words);
    shell.click("Play session");
    add_current_scene(&mut shell);
    shell.choose_menu("Sections", "Ferry");
    shell.expect_contains("The boat.");
    shell.click("Prep");
    new_session_today(&mut shell, "The landing");
    let landing = shell.selected_session();
    let other = session_file(&mut shell);
    let mut shell = shell.restart(name, crate::gui::harness::Exit::Crash);
    // The session in play opens. Another session says which one it takes play from.
    shell.click("id:nav-Session");
    assert_eq!(shell.selected_session(), harbor);
    shell.expect_words("In play");
    shell.expect_unclipped(resume);
    shell.capture("resume-play__02-session-page__1200x800");
    shell.open_session(landing);
    shell.click("Play session");
    let asks = "Harbor” is still in play. Play this session instead?";
    shell.expect_contains(asks);
    shell.capture("resume-play__03-another-session__1200x800");
    shell.press("escape");
    // Notes never open another session while play waits.
    shell.click("Timeline");
    shell.press("ctrl-j");
    shell.expect_contains("Last played “Session 1: Harbor” at “Ferry”.");
    assert_eq!(shell.explicit_play(), None);
    shell.capture("resume-play__04-notes-panel__1200x800");
    // A heading can have no words.
    let named = |shell: &mut Shell, words: &'static str| {
        shell.update_and_notify(move |root| {
            let mut places = root.app.sessions.play.places.values_mut();
            let section = places.find_map(|place| place.resume.section.as_mut());
            section.unwrap().words = words.into();
        });
    };
    named(&mut shell, "");
    shell.expect_words("Last played “Session 1: Harbor”.");
    named(&mut shell, "Ferry");
    shell.click(resume);
    assert_eq!(
        (shell.page(), shell.explicit_play()),
        (Page::Timeline, harbor)
    );
    shell.type_text("Rope.");
    shell.update_app(|app| app.sessions.flush());
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("Rope.") && !fs::read_to_string(&other).unwrap().contains("Rope."));
    // Both answers of the question.
    let mut shell = shell.reopen(name);
    for (answer, takes) in [("resume", harbor), ("play", landing)] {
        shell.click("id:nav-Session");
        shell.open_session(landing);
        shell.click("Play session");
        shell.expect_contains(asks);
        shell.click(&*format!("id:play-question-{answer}"));
        assert_eq!((shell.page(), shell.explicit_play()), (Page::Screen, takes));
        shell = shell.reopen(name);
    }
    shell.click("id:nav-Session");
    shell.open_session(harbor);
    shell.click_through(&["Play session", "id:play-question-play"]);
    let mut shell = shell.reopen(name);
    shell.click("DM screen");
    shell.click(resume);
    shell.choose_menu("Sections", "Ferry");
    let mut shell = shell.reopen(name);
    shell.click("DM screen");
    shell.expect_words("Last played");
    shell.expect_contains("The boat.");
    assert_eq!(shell.explicit_play(), None);
    assert_ne!(shell.read_app(|app| app.sessions.current()), harbor);
    shell.capture("resume-play__01-offer__1200x800");
    // The newest session is one press away in the menu.
    shell.choose_menu(
        "More actions for this session",
        "Play “Session 2: The landing” instead",
    );
    assert_eq!(
        (shell.page(), shell.explicit_play()),
        (Page::Screen, landing)
    );
    shell.click_through(&["Prep", "id:nav-Session"]);
    shell.open_session(harbor);
    shell.choose_menu(
        "More actions for this session",
        "Switch play to this session",
    );
    shell.choose_menu("Sections", "Ferry");
    let mut shell = shell.reopen(name);
    shell.click("DM screen");
    shell.click(resume);
    shell.expect_contains("The boat.");
    assert_eq!(shell.read_app(|app| app.sessions.current()), harbor);
    assert_eq!(fs::read_to_string(&path).unwrap(), saved);
    // The file moves, and the section has another name.
    let moved = path.with_file_name("Moved.md");
    fs::rename(&path, &moved).unwrap();
    fs::write(&moved, saved.replace("## Ferry", "## Ship")).unwrap();
    let mut shell = shell.reopen(name);
    shell.click(resume);
    assert_eq!(session_file(&mut shell), moved);
    assert!(!has_words(&mut shell, "The anchor.") && !has_words(&mut shell, "The boat."));
    shell.click_through(&["Choose section", "Ship"]);
    let mut shell = shell.reopen(name);
    // Two sections have the name now: the DM chooses again.
    let twice = saved.replace("## Ferry", "## Ship\n\nAnother boat.\n\n## Ship");
    fs::write(&moved, &twice).unwrap();
    shell.click_through(&[resume, "Choose section", "Ship · 2 of 2"]);
    shell.expect_contains("The boat.");
    // The note is gone, then there are two of it. Neither starts play.
    fs::rename(&moved, moved.with_extension("away")).unwrap();
    let mut shell = shell.reopen(name);
    shell.expect_words("Splat cannot find this note.");
    shell.click(resume);
    assert_eq!(shell.explicit_play(), None);
    fs::write(&path, &saved).unwrap();
    fs::write(&moved, &saved).unwrap();
    shell.refresh_sessions();
    shell.expect_contains("Two files claim this session");
    shell.click(resume);
    assert_eq!(shell.explicit_play(), None);
    shell.click("End play");
    let mut shell = shell.reopen(name);
    shell.expect_no_target(resume, "End play ends the offer");
}

/// After a restart each way in shows one session, whatever else was open: play that waits, then a
/// rename that was left open, then the newest. The next words go to its file, or to no file.
#[test]
fn each_way_in_shows_the_session_that_waits() {
    use std::fs;
    let (resume, ended) = ("Resume session", "Play of “Session 1: Harbor” ended.");
    let ways = ["DM screen", "Ctrl+J", "id:nav-Session"];
    let states = [
        "nothing waits",
        "nothing waits, an old rename",
        "waits",
        "an open rename",
        "a new session",
        "Templates",
        "the file is gone",
    ];
    for (state, way) in states
        .into_iter()
        .flat_map(|state| ways.map(|way| (state, way)))
    {
        println!("{state}: {way}");
        let at = states.iter().position(|other| *other == state).unwrap();
        let name = format!("resume-ways-{at}");
        let mut shell = Shell::new(&name, Seed::Campaign);
        new_session_on_page(&mut shell, "Harbor");
        let harbor = shell.selected_session();
        let path = session_file(&mut shell);
        new_session_today(&mut shell, "Mill");
        let mill = shell.selected_session();
        let other = session_file(&mut shell);
        shell.open_session(harbor);
        shell.click_through(&["Play session", "Prep"]);
        let waits = !state.starts_with("nothing waits");
        if !waits {
            shell.click_through(&["DM screen", "End play"]);
        }
        let old = state == "nothing waits, an old rename";
        shell.open_session(if old { harbor } else { mill });
        match state {
            "an open rename" | "nothing waits, an old rename" => {
                shell.click_through(&["id:session-actions-button", "Rename…"])
            }
            "a new session" | "the file is gone" => shell.press("ctrl-n"),
            _ => {}
        }
        let form = shell.read_app(|app| app.sessions.form.is_some());
        if form {
            shell.type_text("The ferry burns");
        }
        shell.update_and_notify(|root| root.checkpoint());
        let away = path.with_extension("away");
        let gone = state == "the file is gone";
        if gone {
            fs::rename(&path, &away).unwrap();
            fs::remove_file(&other).unwrap();
        }
        let mut shell = shell.restart(&name, crate::gui::harness::Exit::Crash);
        let (shown, file) = match waits || old {
            true => (harbor, &path),
            false => (mill, &other),
        };
        if state == "Templates" {
            shell.click_through(&["id:nav-Session", "id:session-actions-button", "Templates"]);
        }
        if way == "Ctrl+J" {
            shell.click("Timeline");
            shell.press("ctrl-j");
        } else {
            shell.click(way);
        }
        if way == "DM screen" {
            let name = match shown == harbor {
                true => "Session 1: Harbor",
                false => "Session 2: Mill",
            };
            let mut top = shell.texts().into_iter();
            let words = top.any(|(words, at)| at.top() < px(32.) && words.starts_with(name));
            assert!(words || shell.has_target(name), "the bar names {name}");
        } else {
            assert_eq!(shell.selected_session(), shown);
        }
        assert_eq!(shell.has_target(resume), waits);
        let says = shell.has_text(|words| words.contains("Splat cannot find this note."));
        assert_eq!(says, gone);
        if gone || state == "an open rename" {
            let view = ["screen", "notes-panel", "session-page"];
            let view = view[ways.iter().position(|other| *other == way).unwrap()];
            shell.capture(&format!("resume-ways__{at}-{view}__1200x800"));
        }
        // The words that the DM types next.
        if waits && !gone {
            shell.click(resume);
        }
        match (way, waits) {
            ("Ctrl+J", _) => {}
            ("id:nav-Session", false) => shell.click("Note text"),
            _ => shell.press("ctrl-j"),
        }
        shell.type_text("Rope.");
        shell.update_app(|app| app.sessions.flush());
        for note in [&path, &other, &away] {
            let words = fs::read_to_string(note).unwrap_or_default();
            assert_eq!(words.contains("Rope."), !gone && note == file, "{note:?}");
        }
        if ["an open rename", "a new session"].contains(&state) {
            shell.click_through(&["id:nav-Session", "Continue editing"]);
            shell.expect_no_target("Continue editing", "the form is open");
        }
        if form && !gone {
            let form = shell.session_form();
            assert_eq!(form.title, "The ferry burns");
            let owner = if old { harbor } else { mill };
            assert_eq!(form.owner(), owner.filter(|_| state != "a new session"));
        }
        if gone && way == "id:nav-Session" {
            // The result shows in each view of the page. Then the file comes back.
            shell.click_through(&[
                "id:session-actions-button",
                "Templates",
                "DM screen",
                "End play",
            ]);
            shell.expect_words(ended);
            shell.click("Sessions");
            shell.expect_words(ended);
            shell.press("ctrl-n");
            shell.expect_unclipped("Session title");
            shell.expect_words(ended);
            shell.capture("resume-ways__6-ended-new-session__1200x800");
            fs::rename(&away, &path).unwrap();
            shell.press("escape");
            shell.refresh_sessions();
            shell.click("Resume play");
            assert_eq!(shell.explicit_play(), harbor);
        }
    }
}

/// `Resume session` and the Undo of `End play` give the same answer, and the page shows it, also
/// when Templates was open.
#[test]
fn a_resume_that_does_nothing_says_why() {
    use std::fs;
    let name = "resume-refused";
    let mut shell = Shell::new(name, Seed::Campaign);
    new_session_on_page(&mut shell, "Harbor");
    let path = session_file(&mut shell);
    shell.click_through(&["Play session", "Prep"]);
    let mut shell = shell.reopen(name);
    let refused = |shell: &mut Shell, act: &str, why: &str| {
        shell.click(act);
        assert_eq!(shell.explicit_play(), None, "{act}");
        assert_eq!(shell.page(), Page::Sessions, "{act}");
        shell.expect_contains(why);
    };
    // The file moves under the open form. Play starts, and the form keeps its words.
    shell.click_through(&["id:nav-Session", "id:session-actions-button", "Rename…"]);
    shell.type_text("Pier");
    let moved = path.with_file_name("Moved.md");
    fs::rename(&path, &moved).unwrap();
    shell.click("DM screen");
    shell.click("Resume session");
    assert!(shell.explicit_play().is_some());
    assert_eq!(session_file(&mut shell), moved);
    assert_eq!(shell.session_form().title, "Pier");
    shell.click_through(&["Session", "Cancel"]);
    let mut shell = shell.reopen(name);
    // Two files claim the session, and Splat has not read the folder since.
    let twin = path.with_file_name("Twin.md");
    let two = "Two files claim this session";
    for act in ["Resume session", "Resume play"] {
        shell.refresh_sessions();
        if act == "Resume play" {
            shell.click_through(&["DM screen", "End play"]);
        } else {
            shell.click_through(&["id:session-actions-button", "Templates", "DM screen"]);
        }
        fs::copy(&moved, &twin).unwrap();
        refused(&mut shell, act, two);
        shell.expect_unclipped("Make Twin.md a separate session");
        fs::remove_file(&twin).unwrap();
    }
    shell.refresh_sessions();
    shell.click("Resume play");
    let played = shell.explicit_play();
    assert!(played.is_some());
    shell.click_through(&["DM screen", "End play"]);
    shell.press("ctrl-z");
    assert_eq!(shell.explicit_play(), played, "the key resumes play too");
    shell.press("ctrl-shift-z");
    shell.expect_contains("Nothing more to redo.");
    assert_eq!(shell.explicit_play(), played, "only a press ends play");
}

#[test]
fn a_campaign_with_an_unreadable_folder_has_no_other_campaigns_sessions() {
    use std::fs;

    let mut shell = Shell::new("session-owner", Seed::Campaign);
    let first = shell.campaign();
    let other = shell.read_app(|app| {
        let mut all = app.campaigns.all().iter();
        all.find(|campaign| campaign.id != first.id)
            .unwrap()
            .clone()
    });
    let outside = shell.external_folder("Other");
    let evenings = outside.path().join("Evenings");
    let folder = crate::sessions::save_folder(&other, evenings.to_str().unwrap()).unwrap();

    // An unassigned event has its own session field, even with no destinations.
    shell.click_through(&[
        "Settings",
        &format!("Open {}", other.name),
        "Timeline",
        "Start Day 1",
    ]);
    let day = timeline_events(&mut shell)[0].id.clone();
    let row = format!("id:timeline-row-{day}");
    let form = format!("timeline-event-{day}-form");
    let current = "screen-tile-table-current-scene-box";
    // The sidebar has the same warning. Check the line with New session on each page.
    let beside_new = |shell: &mut Shell, words: &str| {
        let new = shell.expect_unclipped("New session");
        let line = new.top()..new.bottom();
        shell
            .texts()
            .iter()
            .any(|(text, at)| text == words && line.contains(&at.center().y))
    };
    shell.expect_words("No sessions yet");
    assert!(beside_new(&mut shell, "No sessions yet"));
    shell.expect_text(Query::under(form.clone(), "No sessions yet"));
    shell.capture_step("session-owner__timeline-empty");
    shell.click("DM screen");
    shell.expect_words("No session yet");
    shell.expect_text(Query::under(current, "No session yet."));
    shell.capture_step("session-owner__screen-empty");
    // The directory opens, but its only note cannot be read as text.
    let bad = folder.join("Harbor.md");
    fs::write(&bad, [0xff, 0xfe, b'\n']).unwrap();
    shell.refresh_sessions();
    let partial = "Session list incomplete";
    shell.expect_text(Query::under(current, "Session list incomplete."));
    assert!(beside_new(&mut shell, partial));
    shell.capture_step("session-owner__screen-incomplete");
    shell.press("ctrl-shift-r");
    shell.expect_words("Nothing is recording. Session list incomplete. Check the Session page.");
    shell.capture_step("session-owner__record-incomplete");
    shell.click_through(&["Timeline", &row]);
    assert!(beside_new(&mut shell, partial));
    shell.expect_text(Query::under(form.clone(), partial));
    shell.capture_step("session-owner__timeline-incomplete");
    fs::remove_file(bad).unwrap();
    shell.refresh_sessions();
    assert!(beside_new(&mut shell, "No sessions yet"));
    shell.click_through(&["Settings", &format!("Open {}", first.name)]);
    let harbor = crate::sessions::create_note(
        &folder,
        &crate::sessions::NewNote {
            number: 2,
            title: "Harbor",
            date: "2026-11-01",
            campaign: &other.name,
            template: "# Session 2: Harbor\n\n## Quay\n",
        },
    )
    .unwrap();
    let kept = fs::read(&harbor.path).unwrap();
    new_session_on_page(&mut shell, "Ferry");
    let ferry = shell.selected_session().unwrap();
    let file = session_file(&mut shell);
    let before = fs::read(&file).unwrap();
    assert!(shell.read_app(|app| app.timeline.session_links.contains_key(&ferry)));

    // A direct switch keeps the same window. The new folder permits traversal but no listing.
    shell.click("Settings");
    folder_mode(&folder, 0o300);
    shell.click(&format!("Open {}", other.name));
    assert_eq!(shell.campaign().id, other.id);
    shell.click("Session");
    shell.expect_contains("no permission to read Evenings");
    assert_eq!(shell.selected_session(), None);
    assert!(shell.read_app(|app| app.sessions.note_choices().is_empty()));
    shell.capture_step("session-owner__folder");
    shell.focus_window_again();
    let warning = "Session folder not readable";
    shell.click_through(&["Timeline", &row]);
    assert!(
        beside_new(&mut shell, warning),
        "the destination of new events"
    );
    shell.expect_text(Query::under(form, warning));
    assert!(!shell.shows_text("No sessions yet"));
    shell.expect_no_target("Session of this event", "no choices for the event");
    shell.expect_no_target(
        "Session for new events",
        "no destination from the last campaign",
    );
    assert!(shell.read_app(|app| app.timeline.session_links.is_empty()));
    assert_eq!(shell.read_app(|app| app.sessions.current()), None);
    shell.capture_step("session-owner__timeline");
    shell.press("ctrl-j");
    let reason = format!("{warning}.");
    shell.expect_words(&reason);
    assert!(!shell.shows_text("No session yet."));
    shell.expect_unclipped("id:notes-panel-new");
    shell.capture_step("session-owner__notes");
    shell.press("ctrl-j");
    shell.click("DM screen");
    assert!(beside_new(&mut shell, warning), "the play bar");
    shell.expect_text(Query::under(current, &reason));
    shell.expect_text(Query::under("screen-tile-table-what-happened-box", &reason));
    shell.expect_text(Query::under(
        "screen-tile-table-fights-and-groups-box",
        &reason,
    ));
    assert!(!shell.has_text(|words| words.starts_with("No session yet")));
    shell.expect_no_target(
        "Play session",
        "the last campaign’s session cannot start here",
    );
    shell.capture_step("session-owner__screen");
    shell.press("ctrl-shift-r");
    let unreadable = "Nothing is recording. Session folder not readable. Check the Session page.";
    shell.expect_words(unreadable);
    shell.capture_step("session-owner__record-unreadable");

    // Even a late press must leave no play to resume in the new campaign.
    let played = shell.update_app(|app| app.sessions.play_shown(ferry, &app.timeline));
    shell.settle();
    assert!(played.is_err());
    assert!(!shell.read_app(|app| app.sessions.play.places.contains_key(&other.id)));

    folder_mode(&folder, 0o700);
    shell.focus_window_again();
    shell.click("Timeline");
    if shell.has_target("Try again") {
        shell.click("Try again");
    }
    shell.click(&row);
    shell.expect_unclipped("Session for new events");
    shell.expect_unclipped("Session of this event");
    assert!(!shell.shows_text(warning));
    assert_eq!(timeline_events(&mut shell)[0].session, None);
    assert!(shell.read_app(|app| app.timeline.unreadable().is_none()));
    assert_eq!(
        shell.update_app(|app| app.sessions.timeline_destination()),
        Some(harbor.id)
    );
    shell.expect_words("Session 2");
    shell.capture_step("session-owner__timeline-restored");
    shell.click("DM screen");
    shell.expect_unclipped("Play session");
    shell.expect_words("Session 2: Harbor");
    shell.expect_text(Query::under(current, "Quay"));
    assert!(!shell.has_text(|words| words.starts_with(warning)));
    shell.capture_step("session-owner__screen-restored");
    shell.click("Session");
    assert_eq!(shell.selected_session(), Some(harbor.id));
    shell.expect_in_note("## Quay", "the restored folder opens its own note");
    assert_eq!(
        shell.read_app(|app| app.timeline.session_links.clone()),
        [(harbor.id, harbor.link())].into()
    );
    shell.capture_step("session-owner__restored");
    shell.click("Settings");
    shell.click(&format!("Open {}", first.name));
    shell.click("Session");
    assert_eq!(shell.selected_session(), Some(ferry));
    assert_eq!(fs::read(file).unwrap(), before);
    assert_eq!(fs::read(harbor.path).unwrap(), kept);

    // Reopen the first campaign's Session reader with no explicit folder setting.
    let manifest = first.path.join("Campaign.md");
    let text = fs::read_to_string(&manifest).unwrap();
    let implicit: String = text
        .split_inclusive('\n')
        .filter(|line| !line.starts_with("splat_session_folder:"))
        .collect();
    fs::write(&manifest, &implicit).unwrap();
    let mode = first.path.metadata().unwrap().permissions();
    folder_mode(&first.path, 0o555);
    shell.update_and_notify(|root| {
        let app = &mut root.app;
        app.sessions = Sessions::default();
        app.sessions
            .poll(&root.ctx, Some(&first), &mut app.timeline);
    });
    fs::set_permissions(&first.path, mode).unwrap();
    let advice = "The folder of this file is read only. Make it writable, then try again.";
    shell.expect_contains(advice);
    shell.press("ctrl-shift-r");
    shell.expect_words("Nothing is recording. Session folder not saved. Check the Session page.");
    shell.capture_step("session-owner__record-not-saved");
    shell.focus_window_again();
    assert_eq!(shell.selected_session(), Some(ferry));
    assert_eq!(fs::read_to_string(manifest).unwrap(), implicit);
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
    let campaign = |shell: &mut Shell, id: uuid::Uuid| {
        shell.update_and_notify(move |root| root.app.campaigns.choose(Some(id)));
        shell.click("DM screen");
    };
    new_session_on_page(&mut shell, "Ferry");
    let ferry = shell.selected_session();
    set_note(&mut shell, "# Session 1: Ferry\n\n## Dock\n");
    // Play opens the DM screen. There the key names the start, and a second press takes it back.
    shell.click("Play session");
    shell.press("ctrl-z");
    shell.expect_contains("started. Press again to undo.");
    assert_eq!(shell.explicit_play(), ferry);
    shell.press("ctrl-z");
    assert_eq!(shell.explicit_play(), None);
    shell.click_through(&["Session", "Play session", "Prep"]);
    new_session(&mut shell, "Station");
    let station = shell.selected_session();
    let more = "More actions for this session";
    let switch = [more, "Switch play to this session", "Prep"];
    shell.click_through(&switch);
    assert_eq!(shell.played_session(), station);
    shell.click("Undo start of play");
    assert_eq!(shell.played_session(), ferry);
    // A long rest that waited counts from the first look on, and the Undo knows it in that look.
    let refused = shell.update(move |root, _, _| {
        let app = &mut root.app;
        let rest = app.timeline.add(crate::timeline::Kind::LongRest, station);
        app.timeline.set_restores(&rest, true, true);
        let play = |app: &mut crate::Splat, session: Option<uuid::Uuid>| {
            app.sessions.play_shown(session.unwrap(), &app.timeline)
        };
        play(app, station).unwrap();
        app.poll_background(&root.ctx);
        let start = app.sessions.acts.of("play").unwrap().id;
        crate::design::acts::undo(&mut app.sessions, |sessions| &mut sessions.acts, start);
        let start = app.sessions.acts.of("play").unwrap();
        let refused = start.refused.clone();
        assert!(app.timeline.remove(&rest, &[]));
        play(app, ferry).unwrap();
        refused
    });
    assert!(
        refused
            .unwrap()
            .starts_with("A long rest counts since play started")
    );
    shell.open_session(station);
    shell.click_through(&switch);
    assert_eq!(shell.played_session(), station);
    shell.open_session(ferry);
    shell.click_through(&switch);
    campaign(&mut shell, second);
    shell.expect_no_target("Resume session", "the other campaign has no offer");
    campaign(&mut shell, first);
    shell.expect_words("Last played");
    let bar = shell.expect_unclipped("Resume session").bottom();
    let texts = shell.texts().into_iter();
    let named = texts.filter(|(words, at)| words == "Session 1: Ferry" && at.top() < bar);
    assert_eq!(named.count(), 1, "the bar has the name of the session once");
    shell.open_session(station);
    shell.update_app(|app| app.processing.simulate_input("table.mic"));
    shell.click_through(&["Session", "Record", "Start recording"]);
    let blocked = shell.update_app(|app| app.sessions.play_blocked(ferry));
    assert_eq!(blocked, Some("Stop recording first."));
    shell.click("Stop recording");
    shell.open_session(ferry);
    shell.click_through(&switch[..2]);
    shell.expect_no_target("Resume fight", "an old fight is not of this play");
    shell.click_through(&["Encounters", "Resume fight for Bridge Ambush"]);
    let mut shell = shell.reopen(name);
    let destination = shell.read_app(|app| app.sessions.run_destination());
    assert_eq!(destination, ferry, "the fight keeps its session");
    shell.click("Session");
    shell.open_session(station);
    shell.expect_words("Events from play go to Session 1: Ferry.");
    // Ctrl+J writes in the session of the fight, before the DM answers the offer.
    shell.click("Timeline");
    shell.press("ctrl-j");
    shell.type_text("Reeds.");
    assert!(shell.selected_session() == ferry && note_words(&mut shell).contains("Reeds."));
    shell.capture("resume-owner__notes-panel__1200x800");
    shell.press("ctrl-j");
    shell.click("Session");
    shell.open_session(ferry);
    shell.click("id:run-strip-back");
    assert_eq!(shell.explicit_play(), None);
    // It keeps it in a copy of its file too.
    let (file, run) = shell.read_run(|run| (run.path().unwrap().to_owned(), run.id()));
    outside::write(&file, std::fs::read_to_string(&file).unwrap() + "\n").unwrap();
    shell.click("Next turn");
    assert!(shell.poll_until(100, |shell| shell.read_run(Run::has_disk_conflict)));
    shell.click("Save as a new file");
    let copy = shell.read_run(|run| run.id());
    assert_ne!(copy, run);
    // It keeps it too when the DM takes its end back, and the way back to its play stays.
    for undo in [true, false] {
        shell.press("ctrl-j");
        assert!(shell.notes_open());
        shell.click_through(&["Fight menu", "End fight…", "id:run-end-confirm"]);
        assert!(
            shell.notes_open(),
            "the panel stays, with the offer to resume"
        );
        shell.press("ctrl-j");
        if undo {
            shell.click("Undo: end fight");
            let destination = shell.read_app(|app| app.sessions.run_destination());
            assert_eq!(destination, ferry, "the end is taken back");
        }
        let mut events = timeline_events(&mut shell).into_iter();
        let event = events.find(|event| event.run == Some(copy)).unwrap();
        assert!(event.is_in(ferry) && !event.is_in(station));
        let offer = shell.read_app(|app| app.sessions.resume_offer().map(|place| place.session));
        assert_eq!(offer, ferry);
    }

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
        for name in "Record this session|Note text|Carry over|id:last-time-link".split('|') {
            shell.expect_unclipped(name);
        }
        let process = shell.target_starting("Process:");
        shell.expect_unclipped(&process);
        let details = shell.target_starting("Processing details:");
        shell.expect_unclipped(&details);
        shell.capture_layout("session-recordings");
        // An invitation takes no more room than the other views. A canvas takes half.
        let view = shell.expect_unclipped("Resize sessions column");
        shell.choose_menu("Left panel view", "Canvas");
        assert_eq!(shell.expect_unclipped("Resize sessions column"), view);
        shell.capture_layout("session-canvas-none");
        crate::gui::pages::canvas::tests::low_water(shell);
        shell.focus_window_again();
        let canvas = shell.expect_unclipped("Canvas area");
        let note = shell.expect_unclipped("Note text");
        shell.capture_layout("session-canvas");
        let cards = crate::gui::kit::probe::whole_targets("Canvas card ", canvas);
        assert!(canvas.right() < note.left(), "{canvas:?} beside {note:?}");
        let more = (canvas.size.width - note.size.width).abs();
        assert!(more < px(48.), "{canvas:?} beside {note:?}");
        shell.click("Card Mara Venn");
        shell.press("f2");
        let form = shell.read_app(|app| app.sessions.form.is_some());
        assert!(!form, "F2 on a card leaves the title of the session");
        shell.press("escape");
        shell.choose_menu("Left panel view", "Recordings");
        shell.click(&process);
        shell.expect_contains("is processed.");
        let (recording, _) = first_recording(shell);
        shell.click(&format!("id:marker-at-{}-0", recording.display()));
        shell.expect_unclipped("Add to Timeline: Wolves at the bridge (0)");
        shell.capture_layout("session-marker");
        let success = |shell: &mut Shell| shell.has_text(|words| words.contains("is processed."));
        let covered = success(shell);
        shell.click("Back to recordings");
        let files = shell.target_starting("Working files of ");
        shell.expect_unclipped(&files);
        shell.capture_layout("session-recording-made");
        shell.click(&files);
        shell.expect_unclipped(Query::menu("Raw transcript"));
        shell.press("escape");
        shell.click("Transcript");
        shell.expect_unclipped("Recording text");
        shell.capture_layout("session-transcript");
        assert!(
            !covered && !success(shell),
            "opening a marked event ends its recording’s temporary success"
        );
        let rows = shell
            .visible_words()
            .filter(|text| text.starts_with("Lantern line"))
            .count();
        let text = shell.expect_unclipped("Recording text").size.height;
        shell.click("Back to recordings");
        shell.update_and_notify(|root| review_job(root, 5));
        shell.click("Summary");
        finish_cut_off(shell, &recording, "Session 2: Ash on the Road");
        shell.expect_contains("The party held the bridge");
        shell.capture_layout("recording-cut-off");
        let warning = shell.expect_unclipped(CUT_OFF).size.height;
        let room = shell.expect_unclipped("Recording text").size.height;
        (rows, text, cards, warning, room)
    });
    assert!(views.minimum.0 > 0 && views.minimum < views.narrow);
    assert!(views.compact.0 < views.desktop.0 && views.desktop.0 < views.full_4k.0);
    assert!(views.compact.1 < views.desktop.1 && views.desktop.1 < views.full_4k.1);
    assert!(
        views.minimum.3 > views.desktop.3,
        "a wider warning takes fewer lines"
    );
    assert!(views.minimum.4 < views.narrow.4);
    assert!(views.compact.4 < views.desktop.4 && views.desktop.4 < views.full_4k.4);
    // Height adds whole cards to the canvas, and width adds more.
    assert!(views.minimum.2 > 0 && views.minimum.2 < views.narrow.2);
    assert!(views.narrow.2 < views.desktop.2 && views.compact.2 < views.desktop.2);
    assert!(views.desktop.2 < views.tall.2 && views.tall.2 < views.full_4k.2);
}

fn vault_written(shell: &mut Shell) {
    shell.wait_until("the files are written", |root| {
        !root.app.sessions.using_old_notes()
    });
}

/// A conversion large enough for Undo to write on another thread.
pub(crate) fn converted_vault(name: &str) -> Shell {
    let mut shell = Shell::new(name, Seed::Campaign);
    let folder = shell.campaign().path.join("Sessions");
    std::fs::create_dir_all(&folder).unwrap();
    for n in 1..=101 {
        let file = folder.join(format!("Session {n} - The ford.md"));
        std::fs::write(file, format!("Night {n}.\n")).unwrap();
    }
    shell.refresh_sessions();
    shell.show_page(Page::Sessions);
    shell.click("Use 101 numbered notes as sessions");
    vault_written(&mut shell);
    assert_eq!(shell.read_app(|app| app.sessions.gv_notes().len()), 101);
    shell
}

impl Shell {
    pub(crate) fn hold_session_undo(&mut self) -> impl FnOnce(&mut Self) + use<> {
        let release = self.update_app(|app| app.sessions.hold_old_write());
        self.click("Undo use as sessions");
        assert!(self.read_app(|app| app.sessions.using_old_notes()));
        move |shell| {
            release();
            vault_written(shell);
            shell.settle();
        }
    }
}

/// A session outside the conversion. It becomes the newest, but the ford stays open.
pub(crate) fn add_mill(shell: &mut Shell) -> (uuid::Uuid, std::path::PathBuf, String) {
    let keep = uuid::Uuid::from_u128(102);
    let note =
        format!("---\nsession_id: {keep}\nsession_number: 102\nsession_title: Mill\n---\nWater.\n");
    let mill = shell.campaign().path.join("Sessions/Mill.md");
    std::fs::write(&mill, &note).unwrap();
    shell.refresh_sessions();
    (keep, mill, note)
}

pub(crate) const WAIT_FOR_UNDO: &str = "Wait for Undo to finish with this session.";

#[test]
fn a_recording_shortcut_only_waits_while_undo_writes() {
    for other in [false, true] {
        let mut shell = converted_vault("vault-record-shortcut");
        let mill = other.then(|| add_mill(&mut shell).0);
        let finish = shell.hold_session_undo();
        shell.press("ctrl-shift-r");
        shell.expect_contains(&format!("Nothing is recording. {WAIT_FOR_UNDO}"));
        let ready = "Nothing is recording. To start, choose Record on the Session page.";
        if let Some(mill) = mill {
            shell.open_session(Some(mill));
            shell.press("ctrl-shift-r");
            shell.expect_words(ready);
        }
        finish(&mut shell);
        if other {
            shell.expect_words(ready);
        } else {
            shell.capture("vault-record-shortcut__finished__1200x800");
        }
        assert!(!shell.has_text(|words| words.contains(WAIT_FOR_UNDO)));
        assert!(!is_recording(&mut shell));
    }
}

#[test]
fn a_recording_choice_waits_until_a_refused_undo_finishes() {
    let mut shell = converted_vault("vault-choice");
    let ford = shell.selected_session().unwrap();
    shell.screen_reader();
    shell.click("Record");
    expect_consent(&mut shell);
    let release = shell.update_app(|app| app.sessions.hold_old_write());
    assert_eq!(undo_use(&mut shell, |_| {}), None);
    assert!(shell.read_app(|app| app.sessions.using_old_notes()));
    shell.expect_unclipped("Start recording");
    let start = shell.accessible("Button", "Start recording");
    assert_eq!(start["description"], WAIT_FOR_UNDO);
    shell.click("Start recording");
    assert!(!is_recording(&mut shell));
    shell.capture("vault-choice__wait__1200x800");
    shell.click("Not now");
    let other = shell
        .campaign()
        .path
        .join("Sessions/Session 2 - The ford.md");
    std::fs::write(&other, "Outside words.\n").unwrap();
    release();
    vault_written(&mut shell);
    shell.settle();
    shell.expect_contains("Session 2 - The ford.md changed on disk.");
    shell.click("Play session");
    assert_eq!(shell.explicit_play(), Some(ford));
    assert_eq!(std::fs::read_to_string(other).unwrap(), "Outside words.\n");
}

#[test]
fn undo_of_a_switch_cannot_return_play_to_a_session_being_removed() {
    let mut shell = converted_vault("vault-play");
    let ford = shell.selected_session().unwrap();
    let (mill, _, _) = add_mill(&mut shell);
    shell.play_shown(ford);
    shell.play_shown(mill);
    let release = shell.update_app(|app| app.sessions.hold_old_write());
    assert_eq!(undo_use(&mut shell, |_| {}), None);
    assert!(shell.read_app(|app| app.sessions.using_old_notes()));
    shell.click("Undo start of play");
    shell.expect_contains(WAIT_FOR_UNDO);
    assert_eq!(shell.explicit_play(), Some(mill));
    release();
    vault_written(&mut shell);
    assert_eq!(shell.explicit_play(), Some(mill));
}

#[test]
fn a_recording_stays_with_its_session_during_conversion_undo() {
    let mut shell = converted_vault("vault-recording");
    let folder = shell.campaign().path.join("Sessions");
    let (keep, mill, note) = add_mill(&mut shell);
    let shown = shell.read_app(|app| {
        assert_eq!(
            app.processing.ready_recorder(),
            Ok(crate::recording::Tool::Simulated)
        );
        app.sessions.record_request(&app.processing).unwrap()
    });
    let ford = shown.session;
    assert_ne!(ford, keep);
    let file = session_file(&mut shell);
    let converted = std::fs::read(&file).unwrap();
    let finish = shell.hold_session_undo();
    // Both buttons were drawn before Undo started. Neither may start play now.
    shell.update_and_notify(|root| {
        let app = &mut root.app;
        app.sessions
            .answer_record_request(&app.processing, &shown, ford);
    });
    assert!(
        !is_recording(&mut shell),
        "a late confirmation started recording"
    );
    assert!(crate::sessions::list_recordings(&folder, ford).is_empty());
    shell.expect_contains(WAIT_FOR_UNDO);
    shell.open_session(Some(keep));
    let play = shell.update_app(|app| app.sessions.play_shown(ford, &app.timeline));
    assert_eq!(play, Err(WAIT_FOR_UNDO.to_owned()));
    assert_eq!(shell.read_app(|app| app.sessions.in_play()), None);
    assert_eq!(shell.selected_session(), Some(keep));

    // A different note can go in play and record. Stop works even back on the first note.
    shell.screen_reader();
    shell.click_through(&["Record", "Start recording"]);
    assert_eq!(shell.explicit_play(), Some(keep));
    shell.open_session(Some(ford));
    let stop = "Stop recording of Session 102: Mill";
    shell.expect_unclipped(stop);
    assert_eq!(shell.accessible("Button", stop)["description"], stop);
    shell.capture("vault-recording__stop__1200x800");
    shell.press("ctrl-shift-r");
    assert!(!is_recording(&mut shell));
    finish(&mut shell);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "Night 101.\n");
    assert_eq!(shell.explicit_play(), Some(keep));
    let saved = crate::sessions::list_recordings(&folder, keep);
    assert_eq!(saved.len(), 1);
    let audio = std::fs::read(&saved[0].path).unwrap();
    assert!(
        crate::recording::Layout::read(&saved[0].path)
            .unwrap()
            .data_length
            > 0
    );

    shell.press("ctrl-shift-z");
    vault_written(&mut shell);
    assert_eq!(std::fs::read(&file).unwrap(), converted);
    shell.open_session(Some(ford));
    shell.click_through(&["Record", "Switch and record", "Stop recording"]);
    assert_eq!(shell.explicit_play(), Some(ford));
    assert_eq!(crate::sessions::list_recordings(&folder, ford).len(), 1);
    assert_eq!(std::fs::read_to_string(&mill).unwrap(), note);
    assert!(std::fs::read(&saved[0].path).unwrap() == audio);
    shell.capture("vault-recording__retry__1200x800");
}

/// The files of a large folder are written on another thread, and so is their Undo.
#[test]
fn many_notes_of_a_vault_become_sessions() {
    let mut shell = Shell::new("vault-many", Seed::Campaign);
    let folder = shell.campaign().path.join("Sessions");
    std::fs::create_dir_all(&folder).unwrap();
    let mill = folder.join("The Mill.md");
    std::fs::write(&mill, "The wheel stopped.\n").unwrap();
    shell.refresh_sessions();
    shell.show_page(Page::Sessions);
    shell.expect_words("1 note in Sessions, and no session number");
    shell.expect_unclipped("New session");
    shell.capture("vault-many__01-no-number__1200x800");
    let file = |n: usize| folder.join(format!("Session {n} - Night {n}.md"));
    let words = |n: usize| format!("Night {n}.\n");
    // An edit in another program before the press goes along.
    for text in ["One.\n".to_owned(), words(1)] {
        std::fs::write(file(1), text).unwrap();
        shell.refresh_sessions();
    }
    shell.click("Use 1 numbered note as a session");
    shell.expect_words("1 note is now a session.");
    assert!(
        std::fs::read_to_string(file(1))
            .unwrap()
            .ends_with(&words(1))
    );
    shell.click("Undo use as sessions");
    (1..=200).for_each(|n| std::fs::write(file(n), words(n)).unwrap());
    std::fs::write(folder.join("007_Bell.md"), "The bell rang.\n").unwrap();
    shell.refresh_sessions();
    shell.expect_words("201 notes in Sessions are not sessions yet");
    shell.expect_words("7 · twice");
    shell.capture("vault-many__02-list__1200x800");
    let third = folder.join("7 - Ferry.md");
    std::fs::write(&third, "A crossing.\n").unwrap();
    shell.refresh_sessions();
    let drawn = shell.drawn_words();
    assert_eq!(
        drawn
            .iter()
            .filter(|(text, _)| text == "7 · 3 files")
            .count(),
        3,
        "{drawn:?}"
    );
    shell.capture("vault-many__three-files__1200x800");
    std::fs::remove_file(&third).unwrap();
    shell.refresh_sessions();
    shell.expect_words("7 · twice");
    let sessions = |shell: &mut Shell| shell.read_app(|app| app.sessions.gv_notes().len());
    shell.update(|root, window, cx| {
        root.app.sessions.use_old_notes();
        assert!(!root.should_close(window, cx), "the window waits");
        root.app.close_state = crate::CloseState::Open;
    });
    vault_written(&mut shell);
    assert_eq!(sessions(&mut shell), 201);
    assert!(note_has_keyboard(&mut shell, false));
    shell.screen_reader();
    let late_press = crate::gui::pages::screen::tests::resume_shown(&mut shell);
    let finish = shell.hold_session_undo();
    for name in ["Record this session", "Play session"] {
        shell.expect_unclipped(name);
        assert_eq!(
            shell.accessible("Button", name)["description"],
            WAIT_FOR_UNDO
        );
        shell.click(name);
    }
    shell.expect_no_target("Start recording", "the recording must wait for Undo");
    assert_eq!(shell.page(), Page::Sessions);
    shell.expect_no_target("Recording settings", "no setting can resolve the wait");
    shell.press("ctrl-shift-r");
    shell.expect_contains(&format!("Nothing is recording. {WAIT_FOR_UNDO}"));
    shell.capture("vault-many__record-waits__1200x800");
    shell.choose_menu("Left panel view", "Recordings");
    shell.expect_words(WAIT_FOR_UNDO);
    shell.expect_no_target("Open Settings", "the recorder is ready");
    shell.capture("vault-many__recordings-wait__1200x800");
    shell.show_page(Page::Screen);
    shell.expect_words(WAIT_FOR_UNDO);
    shell.expect_words("Planned");
    assert!(!shell.has_text(|words| words.trim_end().ends_with("Planned ·")));
    shell.expect_unclipped("id:session-play");
    shell.click("id:session-play");
    assert_eq!(shell.read_app(|app| app.sessions.in_play()), None);
    shell.capture("vault-many__play-waits__1200x800");
    shell.resize(1920., 1080.);
    shell.expect_unclipped("id:play-resume");
    shell.capture("vault-many__resume-waits__1920x1080");
    let resume = shell.accessible("Button", "Resume fight");
    assert_eq!(resume["description"], WAIT_FOR_UNDO);
    shell.click("id:play-resume");
    assert!(!shell.read_app(|app| app.encounters.has_run()));
    shell.resize(960., 640.);
    shell.click("More actions for this session");
    let resume = shell.target_starting("Resume fight · ");
    shell.expect_unclipped(Query::menu(&resume));
    shell.accessible("MenuItem", &format!("{resume}. {WAIT_FOR_UNDO}"));
    shell.capture("vault-many__resume-menu__960x640");
    shell.press("escape");
    shell.resize(1200., 800.);
    late_press(&mut shell);
    shell.expect_contains(&format!("The fight did not start. {WAIT_FOR_UNDO}"));
    assert!(!shell.read_app(|app| app.encounters.has_run()));
    assert_eq!(shell.read_app(|app| app.sessions.in_play()), None);
    shell.capture("vault-many__fight-waits__1200x800");
    shell.click_through(&["Encounters", "Resume fight for Bridge Ambush"]);
    assert_eq!(shell.read_app(|app| app.sessions.in_play()), None);
    assert!(
        !shell.read_app(|app| app.encounters.has_run()),
        "the ledger must wait too"
    );
    shell.expect_contains(WAIT_FOR_UNDO);
    shell.capture_step("vault-many__ledger-waits");
    shell.show_page(Page::Sessions);
    finish(&mut shell);
    assert_eq!(sessions(&mut shell), 0);
    // The worker checks the files again for Redo. Its reply still belongs to this press.
    shell.show_page(Page::Screen);
    assert!(!shell.has_text(|words| words.contains(WAIT_FOR_UNDO)));
    std::fs::write(file(2), "Outside words.\n").unwrap();
    shell.press("ctrl-shift-z");
    shell.expect_contains("201 notes are now sessions. Press again to redo.");
    shell.press("ctrl-shift-z");
    vault_written(&mut shell);
    shell.settle();
    assert_eq!(shell.page(), Page::Screen);
    shell.expect_contains("Session 2 - Night 2.md changed on disk.");
    shell.expect_contains("No note changed.");
    assert_eq!(sessions(&mut shell), 0);
    assert_eq!(
        std::fs::read_to_string(file(2)).unwrap(),
        "Outside words.\n"
    );
    shell.capture("vault-many__hidden-redo__1200x800");
    std::fs::write(file(2), words(2)).unwrap();
    shell.refresh_sessions();
    shell.show_page(Page::Sessions);
    // The DM goes to Lookup while Splat writes, and stays there.
    shell.update_unsettled(|root, _, _| root.app.sessions.use_old_notes());
    shell.press("ctrl-k");
    vault_written(&mut shell);
    shell.settle();
    shell.type_text("wheel");
    assert_eq!(shell.lookup_query(), "wheel");
    shell.click_through(&["Close Lookup", "Undo use as sessions"]);
    vault_written(&mut shell);
    assert_eq!(sessions(&mut shell), 0);
    assert!((1..=200).all(|n| std::fs::read_to_string(file(n)).unwrap() == words(n)));
    shell.press("ctrl-shift-z");
    vault_written(&mut shell);
    assert_eq!(sessions(&mut shell), 201);
    // The DM types while the Undo writes.
    let types = |sessions: &mut Sessions| {
        sessions.gv_note_set("The DM types on.");
    };
    assert_eq!(undo_use(&mut shell, types), None);
    vault_written(&mut shell);
    assert_eq!(sessions(&mut shell), 0);
    assert_eq!(note_words(&mut shell), "The DM types on.");

    // The window closes when all is written, and stays when a note was left out.
    for left_out in [false, true] {
        let mut shell = Shell::new(&format!("vault-close-{left_out}"), Seed::Campaign);
        let folder = shell.campaign().path.join("Sessions");
        std::fs::create_dir_all(&folder).unwrap();
        let file = |n: usize| folder.join(format!("Session {n}.md"));
        (1..=120).for_each(|n| std::fs::write(file(n), "Rain.\n").unwrap());
        shell.refresh_sessions();
        if left_out {
            std::fs::write(file(7), "Rain and wind.\n").unwrap();
        }
        // The write can end at any time from here, and the window with it: nothing may draw it.
        shell.update_unsettled(|root, window, cx| {
            root.app.sessions.use_old_notes();
            assert!(!root.should_close(window, cx));
        });
        let ended = (0..400).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(5));
            shell.idle_until_closed(crate::gui::POLL_EVERY)
                || left_out && !shell.read_app(|app| app.sessions.using_old_notes())
        });
        assert!(ended, "the notes are written");
        let closed = shell.idle_until_closed(std::time::Duration::from_secs(1));
        assert_eq!(closed, !left_out);
        let written = |n: &usize| {
            let text = std::fs::read_to_string(file(*n)).unwrap();
            text.contains("session_id: ")
        };
        let count = (1..=120).filter(written).count();
        assert_eq!(count, 120 - usize::from(left_out));
        if left_out {
            assert!(shell.page() == Page::Sessions);
            shell.expect_contains("Session 7.md changed on disk.");
        }
    }
}

/// Takes the newest use of old notes back. `then` runs before the next frame.
fn undo_use(shell: &mut Shell, then: impl FnOnce(&mut Sessions)) -> Option<String> {
    let why = shell.update(|root, _, cx| {
        let sessions = &mut root.app.sessions;
        let label = Some("Undo use as sessions");
        let id = sessions
            .acts
            .newest_first()
            .find(|act| act.undo.as_deref() == label)
            .unwrap()
            .id;
        let why = crate::design::acts::undo(sessions, |sessions| &mut sessions.acts, id);
        // Start the write before the next keystroke, as the app does after dispatch.
        sessions.answer_identity_undo(&mut root.app.timeline, || root.app.encounters.saved_runs());
        let why = why.or_else(|| {
            sessions
                .acts
                .newest_first()
                .find(|act| act.id == id)?
                .refused
                .clone()
        });
        then(sessions);
        cx.notify();
        why
    });
    shell.settle();
    why
}

/// A note written by hand can have no date. Its row starts with the first fact that it has.
#[test]
fn a_session_with_no_date_has_no_lone_dot_in_the_list() {
    let mut shell = Shell::new("session-list-no-date", Seed::Campaign);
    let folder = crate::sessions::folder(&shell.campaign()).expect("the sessions folder");
    std::fs::create_dir_all(&folder).unwrap();
    let id = uuid::Uuid::from_u128(4);
    let text =
        format!("---\nsession_id: {id}\nsession_number: 4\nsession_title: Mill\n---\n\nGulls.\n");
    std::fs::write(folder.join("Session 4.md"), text).unwrap();
    shell.refresh_sessions();
    shell.show_page(Page::Sessions);
    shell.open_session(Some(id));
    shell.press("ctrl-\\");
    shell.expect_unclipped(&format!("id:session-row-{id}"));
    let names = crate::gui::kit::probe::names();
    let names: Vec<_> = names
        .iter()
        .filter(|name| name.starts_with("Session 4: Mill ·"))
        .collect();
    assert!(
        names
            .iter()
            .any(|name| *name == "Session 4: Mill · Planned"),
        "the row says the session and its state, with one dot between them: {names:?}"
    );
}
