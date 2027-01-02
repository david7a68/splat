//! The plan of a session, through the window.
use super::*;
use crate::gui::kit::probe;
use crate::gui::pages::run::tests_open::read_fights;
use crate::gui::pages::timeline::tests::event;
use crate::sessions::page::RowId;
use gpui::Pixels;
use std::fs;
use uuid::Uuid;

fn flush(shell: &mut Shell) {
    shell.update_app(|app| app.sessions.flush());
}

fn check_files(shell: &mut Shell) {
    shell.update_and_notify(|root| root.app.sessions.check_files());
}

fn fail_writes(shell: &mut Shell, fail: bool) {
    shell.update_app(|app| app.sessions.gv_fail_note_writes(fail.then_some(28)));
}

/// The bytes of the open session's file.
fn saved(shell: &mut Shell) -> String {
    fs::read_to_string(session_file(shell)).unwrap()
}

/// A new session with its plan open.
fn plan_open(shell: &mut Shell, title: &str) {
    new_session_on_page(shell, title);
    shell.click("Events");
    // The box of the hover ends after the words, not at them.
    let heading = shell.expect_unclipped("id:draft-events");
    let words = shell.texts().into_iter().map(|(_, at)| at);
    let words = words.filter(|at| heading.contains(&at.center()));
    let end = words.map(|at| at.right()).fold(px(0.), gpui::Pixels::max);
    assert!(end > heading.left() && heading.right() - end >= crate::gui::theme::XS);
}

#[test]
fn plan_rewards_layout() {
    let views = crate::gui::harness::layout(
        "plan-rewards",
        Seed::Plain,
        |shell| {
            shell.click("Session");
            expect_fights(shell);
            shell.update_and_notify(|root| {
                let sessions = &mut root.app.sessions;
                let last = |note: &&crate::sessions::Note| {
                    note.label().contains(crate::fixtures::PLAIN_LAST)
                };
                let last = sessions.gv_notes().iter().find(last).unwrap().id;
                sessions.open(last);
            });
            shell.click("Events");
        },
        |shell| {
            for fight in [crate::fixtures::PLAIN_OLDER, crate::fixtures::PLAIN_PLAYED] {
                shell.expect_unclipped(&format!("Include XP: {fight}"));
            }
            let before = shell.expect_unclipped("Note text").size;
            let fight = crate::fixtures::PLAIN_OLDER;
            let tonight = shell.session_named(crate::fixtures::PLAIN_TONIGHT).unwrap();
            let event = shell.update_app(|app| {
                let event = app
                    .timeline
                    .events()
                    .iter()
                    .find(|e| e.title == fight)
                    .unwrap();
                let id = event.id.clone();
                app.timeline.edit_event(&id, |event| {
                    event.record_play(Some(tonight.id), 10);
                });
                app.timeline.save();
                id
            });
            let first = saved(shell);
            let text = fs::read_to_string(&tonight.path).unwrap();
            let award =
                format!("## Loot and rewards\n\n- [[Timeline#^{event}|{fight}]]\n  - XP 200\n");
            let awarded = format!("{text}\n{award}");
            let broken = awarded.replacen("session_id:", "session_id: [", 1);
            fs::write(&tonight.path, broken).unwrap();
            shell.refresh_sessions();
            shell.settle();
            let warning = format!("Splat cannot check for rewards in {}.", tonight.label());
            shell.expect_words(&warning);
            shell.expect_unclipped(&format!("Add rewards: {fight}"));
            let unchecked = shell.expect_unclipped("Note text");
            shell.capture_step("plan-rewards__unchecked");
            fs::write(&tonight.path, awarded).unwrap();
            shell.refresh_sessions();
            shell.settle();
            shell.expect_no_target(
                &format!("Add rewards: {fight}"),
                "the other note has the award",
            );
            shell.expect_unclipped(&format!("Add another copy: {fight}"));
            let link = format!("Rewards already in {}", tonight.label());
            shell.expect_unclipped(&link);
            shell.expect_words("This will count the XP again.");
            shell.expect_unclipped(&format!("Add rewards: {}", crate::fixtures::PLAIN_PLAYED));
            let note = shell.expect_unclipped("Note text");
            shell.capture_step("plan-rewards__other-session");
            shell.click(&format!("Include XP: {fight}"));
            assert!(!shell.shows_text("This will count the XP again."));
            shell.expect_unclipped(&link);
            assert_eq!(saved(shell), first);
            shell.click(&link);
            assert_eq!(shell.selected_session(), Some(tonight.id));
            assert!(note_words(shell).contains(&award));
            (before, note, unchecked)
        },
    );
    assert!(
        views.tall.0.height > views.desktop.0.height,
        "a taller window leaves more of the session note in view"
    );
    assert!(views.tall.1.size.height > views.desktop.1.size.height);
    assert!(views.tall.2.size.height > views.desktop.2.size.height);
    assert!(views.desktop.2.left() > views.compact.2.left());
    assert!(
        views.desktop.1.left() > views.compact.1.left(),
        "room for Compare"
    );
}

/// The Timeline file with its last `days` events on it or not, as a sync tool writes it.
struct Sync {
    file: std::path::PathBuf,
    few: String,
    many: String,
}

impl Sync {
    fn new(shell: &mut Shell, few: usize, many: usize) -> Self {
        let mut write = |days: usize| {
            shell.update_and_notify(|root| {
                let session = root.app.sessions.gv_selected();
                for _ in 0..days {
                    root.app.timeline.add(crate::timeline::Kind::Day, session);
                }
                root.app.timeline.save();
            });
            let file = shell.read_app(|app| app.timeline.path().unwrap().to_owned());
            (fs::read_to_string(&file).unwrap(), file)
        };
        let (few, _) = write(few);
        let (many, file) = write(many);
        Self { file, few, many }
    }

    fn write(&self, shell: &mut Shell, many: bool) {
        fs::write(&self.file, if many { &self.many } else { &self.few }).unwrap();
        shell.update_and_notify(|root| root.app.timeline.reload());
        shell.settle();
    }
}

impl Shell {
    fn note_view(&mut self) -> gpui::Bounds<Pixels> {
        let note = note_handle(self);
        self.inspect(|cx| note.scroll(cx).bounds())
    }

    fn page_scroll(&mut self) -> Pixels {
        self.settle();
        let note = note_handle(self);
        self.inspect(|cx| note.scroll(cx).offset().y)
    }

    /// The top of the caret, which is in view.
    #[track_caller]
    fn caret_top(&mut self) -> Pixels {
        self.settle();
        let (note, view) = (note_handle(self), self.note_view());
        let caret = self.inspect(|cx| note.caret_bounds(cx)).expect("the caret");
        let seen = caret.top() >= view.top() && caret.bottom() <= view.bottom();
        assert!(seen, "{caret:?} in {view:?}");
        caret.top()
    }

    fn line_top(&mut self, words: &str) -> Option<Pixels> {
        self.settle();
        let line = self.text_bounds(|text| text.contains(words));
        line.map(|at| at.top())
    }

    fn wheel_page(&mut self, by: f32) {
        let at = self.note_view().center();
        let by = by / self.read_app(|app| app.touchpad_speed.factor());
        let by = gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(by)));
        self.scroll(at, by, Default::default());
    }
}

/// The plan and the note are one page, and only the DM moves it: the line that the DM types or
/// reads stays on screen while the plan above it changes.
#[test]
fn the_plan_and_the_note_are_one_page() {
    for (width, height) in [SMALL, (1200., 800.)] {
        let mut shell = Shell::sized("session-one-page", Seed::Campaign, width, height);
        let shell = &mut shell;
        new_session_on_page(shell, "Harbor");
        let short = "## Plan for tonight\n\n## What happened\n\nGulls circle the mast.\n";
        set_note(shell, &long_note(short));
        flush(shell);
        let sync = Sync::new(shell, 40, 6);
        let size = format!("{width}x{height}");

        // Events opens at its first row, with the note under the last one.
        shell.click("Events");
        assert_eq!(shell.page_scroll(), px(0.), "{size}");
        shell.expect_unclipped("More actions for Day 1");
        assert_eq!(shell.line_top("Gulls circle"), None, "{size}");
        shell.capture(&format!("session-one-page__01-plan__{size}"));

        // The plan is in view: rows that come and go leave its top.
        for many in [false, true] {
            sync.write(shell, many);
            assert_eq!(shell.page_scroll(), px(0.), "{size} {many}");
        }

        // The DM types: rows that come and go leave the caret's line.
        shell.focus_note();
        shell.press("ctrl-end");
        shell.type_text("Fog");
        let typed = shell.caret_top();
        shell.capture(&format!("session-one-page__02-typing__{size}"));
        for many in [false, true, false, true] {
            sync.write(shell, many);
            assert_eq!(shell.caret_top(), typed, "{size} {many}");
        }
        shell.type_text(" in");
        assert_eq!(shell.caret_top(), typed, "{size}: a letter moves nothing");

        // The DM reads with the caret out of view: the first line in view stays.
        shell.wheel_page(600.);
        let (reads, top) = (1..=40)
            .find_map(|n| {
                let words = format!("Lantern line {n} of");
                shell.line_top(&words).map(|top| (words, top))
            })
            .expect("a line of the note is in view");
        for many in [false, true] {
            sync.write(shell, many);
            assert_eq!(shell.line_top(&reads), Some(top), "{size} {many}");
        }
        // The same when a sync changes the note above that line.
        flush(shell);
        let (path, words) = (session_file(shell), saved(shell));
        let gulls = "Gulls circle the mast.";
        fs::write(
            &path,
            words.replace(gulls, &format!("{gulls}\n\nRain.\n\nHail.")),
        )
        .unwrap();
        check_files(shell);
        assert_eq!(shell.line_top(&reads), Some(top), "{size}: the note's file");

        // The keys of the note keep to the note, and Page Up goes on over the plan.
        shell.press("ctrl-home");
        let (first, view) = (shell.caret_top(), shell.note_view());
        assert!(shell.page_scroll() < px(0.), "{size}: the plan is above");
        assert!(first < view.top() + px(80.), "{size} {first:?} {view:?}");
        shell.press("pageup");
        assert_eq!(shell.line_top("Gulls circle"), None, "{size}");
        shell.expect_unclipped("More actions for Day 44");
        shell.type_text("Dusk. ");
        assert!(note_words(shell).contains("Dusk. Plan for"), "{size}");
        shell.caret_top();
        // Its search shows the match.
        shell.press("ctrl-f");
        shell.type_text("Lantern line 31 of");
        shell.press("enter");
        assert!(shell.line_top("Lantern line 31 of").is_some(), "{size}");
        for key in ["escape", "ctrl-j"] {
            shell.press(key);
            shell.caret_top();
        }

        // A new row comes into view, wherever the page is.
        shell.click_through(&["Rest", "Add long rest to Timeline"]);
        shell.expect_unclipped("More actions for Long rest");
        shell.capture(&format!("session-one-page__03-added__{size}"));
        // A drag goes on over the page: the wheel brings its place into view.
        let icon = |shell: &mut Shell, name: &str| {
            let row = shell.expect_unclipped(&format!("More actions for {name}"));
            gpui::point(shell.note_view().left() + px(40.), row.center().y)
        };
        let rest = timeline_events(shell).last().unwrap().id.clone();
        let from = icon(shell, "Long rest");
        shell.hold_and_move(from, from - gpui::point(px(0.), px(20.)));
        shell.wheel_page(4000.);
        let to = icon(shell, "Day 2");
        shell.hold_and_move(to, to);
        shell.release(to);
        let at =
            |events: &[crate::timeline::Event]| events.iter().position(|event| event.id == rest);
        assert_eq!(at(&timeline_events(shell)), Some(1), "{size}");

        // The key shows Events from its top and gives the keyboard back to the note.
        shell.press("ctrl-shift-e");
        assert_eq!(shell.event_count(), 47);
        shell.expect_no_target("More actions for Day 1", "Events is closed");
        shell.caret_top();
        shell.type_text("bank");
        assert!(note_words(shell).contains("bank"), "{size}");
        shell.press("ctrl-shift-e");
        assert_eq!(shell.page_scroll(), px(0.), "{size}");
        shell.expect_unclipped("More actions for Day 1");
        shell.press("enter");
        shell.expect_unclipped("New encounter");
        // So does the empty tile of the DM screen, with the page far down in the note.
        shell.press("escape");
        shell.press("ctrl-shift-e");
        assert!(shell.page_scroll() < px(0.), "{size}: down in the note");
        shell.click("DM screen");
        let tile = "screen-tile-table-fights-and-groups-box";
        shell.click(Query::under(tile, "Open Session"));
        assert_eq!(shell.page_scroll(), px(0.), "{size}: from the DM screen");
        shell.expect_unclipped("More actions for Day 1");
    }
}

/// On a page that is not taller than the window the line that the DM types keeps its place too.
/// The empty room for it goes when the keyboard leaves the note.
#[test]
fn a_short_page_keeps_the_line_that_the_dm_types() {
    let mut shell = Shell::new("session-short-page", Seed::Campaign);
    let shell = &mut shell;
    captain(shell);
    expect_fights(shell);
    plan_open(shell, "Harbor");
    let keep = shell.campaign().path.join("Locations/Ashfall Keep.md");
    let short = "## Plan for tonight\n\n- [ ] Pay the toll\n\n## What happened\n\n![[Ashfall Keep]]\n\nGulls circle.\n";
    set_note(shell, short);
    let sync = Sync::new(shell, 1, 5);
    let toll = short.find("\n\n## What").unwrap();
    let heading = |shell: &mut Shell| shell.line_top("Plan for tonight").unwrap();

    // The DM types the link of a fight in the plan, and its row comes above the note.
    shell.focus_note_at(toll);
    shell.press("enter");
    let line = shell.caret_top();
    shell.capture("session-short-page__01-before__1200x800");
    shell.insert_text("[[Shrine of Cinders]]");
    shell.expect_target("More actions for Shrine of Cinders", "the fight has a row");
    assert_eq!(shell.caret_top(), line, "a row came");
    shell.capture("session-short-page__02-fight__1200x800");
    shell.press("ctrl-z");
    shell.expect_no_target("More actions for Shrine of Cinders", "the row left");
    assert_eq!(shell.caret_top(), line, "the row left");

    // The page fits with no row: it gets the room that the line needs.
    for many in [false, true, false] {
        sync.write(shell, many);
        assert_eq!(shell.caret_top(), line, "{many}");
    }
    shell.capture("session-short-page__03-room__1200x800");
    shell.type_text("Silver");
    assert_eq!(shell.caret_top(), line, "a letter moves nothing");
    let with_room = heading(shell);
    shell.click("Rest");
    shell.press("escape");
    assert!(
        heading(shell) < with_room,
        "the room goes with the keyboard"
    );
    assert_eq!(shell.page_scroll(), px(0.));
    // The same for the room at the end, which the wheel does not make longer.
    shell.focus_note_at(toll);
    shell.press("enter");
    shell.insert_text("[[Shrine of Cinders]]");
    let with_room = shell.page_scroll();
    assert!(with_room < px(0.));
    for _ in 0..4 {
        shell.wheel_page(-300.);
        assert_eq!(shell.page_scroll(), with_room);
    }
    shell.click("Rest");
    shell.press("escape");
    assert_eq!(shell.page_scroll(), px(0.));

    // A preview above the line gets taller.
    let end = note_words(shell).find("Gulls circle.").unwrap();
    shell.focus_note_at(end + 5);
    let line = shell.caret_top();
    let words = fs::read_to_string(&keep).unwrap();
    fs::write(&keep, format!("{words}\nAsh falls.\n\nThe gate is shut.\n")).unwrap();
    shell.reload_index(None);
    shell.expect_contains("The gate is shut.");
    assert_eq!(shell.caret_top(), line, "a preview above it");

    // Ctrl+Home shows the plan too. A letter in the first line brings only its line into view.
    set_note(shell, &long_note(short));
    shell.focus_note();
    shell.press("ctrl-end ctrl-home");
    assert_eq!(shell.page_scroll(), px(0.));
    let above = shell.caret_top() - shell.note_view().top();
    shell.wheel_page(8. - f32::from(above));
    let line = shell.caret_top();
    shell.type_text("T");
    assert!(shell.caret_top() - line < px(30.), "the page stays");
}

/// The note shows the plan whole, each line once, with the panel open too. A tick stays in its
/// line, offers `Add to Log` there and moves no row. In play no heading goes away.
#[test]
fn the_note_shows_its_plan() {
    let told = format!("{VARRA} told the party who burned the ropes");
    let layout = crate::gui::harness::layout(
        "session-plan-in-note",
        Seed::Campaign,
        |shell| {
            captain(shell);
            expect_fights(shell);
            plan_open(shell, "The Crossing");
            let districts = (1..=60).map(|at| format!("- [ ] Check district {at}\n"));
            let plan = format!(
                "- [[Shrine of Cinders]]\n- [x] [[{VARRA}]] told the party who burned the ropes\n- [ ] Ask [[{VARRA}]] about the toll\n  - He lies about the date\n\nThe ferry leaves at dusk.\n\n"
            );
            set_plan_text(shell, &(plan + &districts.collect::<String>()));
        },
        |shell| {
            for words in [
                &*told,
                "He lies about the date",
                "The ferry leaves at dusk.",
            ] {
                let shown = shell.texts().into_iter().filter(|(text, _)| text == words);
                assert_eq!(shown.count(), 1, "{words}");
            }
            let log = format!("Add to Log: {told}");
            let before = shell.expect_unclipped(&log);
            expect_log_beside_task(shell, &told);
            let note = shell.expect_unclipped("Note text");
            let lines = shell.texts().into_iter();
            let whole = |at: &gpui::Bounds<gpui::Pixels>| {
                note.top() <= at.top() && at.bottom() <= note.bottom()
            };
            let visible = lines
                .filter(|(text, at)| text.starts_with("Check district") && whole(at))
                .count();
            // Start editing the last word, then type through the button's old position.
            let words = shell.expect_text(told.as_str().into());
            shell.click_at(gpui::point(words.right() - px(12.), words.center().y));
            shell.capture_layout("session-plan-edit-task");
            let editor = note_handle(shell);
            assert!(shell.read_window(|window, cx| editor.focused(window, cx)));
            assert_eq!(
                shell.expect_unclipped(&log),
                before,
                "opening the task moved Add to Log"
            );
            shell.press("end");
            shell.type_text(" ");
            assert!(shell.expect_unclipped(&log).left() < before.right());
            shell.type_text("before dawn");
            let changed = format!("{log} before dawn");
            let after = shell.expect_unclipped(&changed);
            let caret = shell.inspect(|cx| editor.caret_bounds(cx)).unwrap();
            assert_eq!(after.top(), before.top());
            assert!(before.left() < caret.left() && caret.right() < after.left());
            assert!(after.top() <= caret.center().y && caret.center().y <= after.bottom());
            shell.click(&changed);
            shell.expect_unclipped(&format!("Log line for {VARRA}"));
            visible
        },
    );
    let larger = [layout.minimum, layout.narrow, layout.desktop, layout.tall];
    assert!(
        larger.is_sorted_by(|less, more| less < more),
        "a taller window, and one with room beside the note, show more of the plan: {larger:?}"
    );

    let mut shell = Shell::new("session-plan-tick", Seed::Campaign);
    let shell = &mut shell;
    captain(shell);
    let keep = shell.campaign().path.join("Locations/Ashfall Keep.md");
    let lines = |words| (1..=60).map(move |at| format!("\n{words}, line {at}.\n"));
    let mut words = fs::read_to_string(&keep).unwrap() + &lines("The hall").collect::<String>();
    words += &format!("\n## Cellar\n{}", lines("The cellar").collect::<String>());
    fs::write(&keep, words).unwrap();
    shell.reload_index(None);
    new_session_on_page(shell, "The Crossing");
    let men = "and the men at the ford ".repeat(30);
    let plan = format!(
        "- [ ] Ask [[{VARRA}]] about the toll {men}\n- [ ] Pay the ferryman\n- [ ] Take the [[Ashfall Keep#Cellar|stairs]] down\n"
    );
    set_plan_text(shell, &plan);
    let recap = "## Recap of last time\n";
    shell.replace_in_note(recap, &format!("{recap}\nThe ropes burned.\n"));
    flush(shell);
    let next = shell.expect_unclipped("Open task: Pay the ferryman");
    let before = saved(shell);
    shell.click_starting("Open task: Ask");
    flush(shell);
    assert_eq!(saved(shell), before.replace("- [ ] Ask", "- [x] Ask"));
    let log = shell.target_starting("Add to Log: Ask");
    let now = shell.expect_unclipped("Open task: Pay the ferryman");
    assert_eq!(now, next, "a tick moves no line");
    shell.click_starting("Done task: Ask");
    shell.expect_no_target(&log, "a task to do has none");
    // Its free space is a part of the line: a press there puts the caret at the end of the words.
    shell.click("Open task: Take the stairs down");
    let room = shell.expect_unclipped("Add to Log: Take the stairs down");
    shell.click("Done task: Take the stairs down");
    let words = note_words(shell);
    let note = shell.focus_note_at(words.find("Pay the ferryman").unwrap());
    let line = shell.expect_unclipped("Open task: Take the stairs down");
    shell.click_at(gpui::point(room.center().x, line.center().y));
    let end = words.find(" down\n").unwrap() + " down".len();
    assert_eq!(
        shell.inspect(|cx| note.read(cx).selection.clone()),
        end..end
    );
    // The keyboard in a scene keeps the heading of the plan above it.
    shell.click("Events");
    let scene = note_words(shell).find("Pay the ferryman").unwrap();
    shell.focus_note_at(scene);
    let line = shell.expect_unclipped("Open task: Pay the ferryman");
    let heading = shell.expect_text("Plan for tonight".into());
    assert!(heading.bottom() <= line.top() && heading.size.height > px(0.));
    shell.click("Events");
    // A link goes to the heading of its note.
    shell.click("stairs");
    shell.expect_words("Cellar");
    let hall = |(words, at): &(String, gpui::Bounds<_>)| {
        words.starts_with("The hall") && at.size.height > px(0.)
    };
    assert!(
        !shell.texts().iter().any(hall),
        "Lookup starts at the heading"
    );
    shell.click("Close Lookup");
    // A scene that links a person starts a fight from the link. With no stat block, the act is in the
    // menu of the note.
    shell.click(VARRA);
    shell.click("id:lookup-world-file-more");
    let start = Query::menu("Start fight").starting();
    assert!(start.is_some(), "the menu starts a fight");
    shell.press("escape");
    shell.click("Close Lookup");
    shell.click("Play session");
    shell.show_page(Page::Sessions);
    for heading in ["Secrets and clues", "What happened"] {
        shell.expect_words(heading);
    }
    // Find reaches the words of the plan.
    shell.press("ctrl-f");
    shell.type_text("ferryman");
    shell.expect_words("1 of 1");
    shell.press("escape");

    // A note with no plan section: the panel names the headings that it reads, and Add makes one.
    let own = "The ferry leaves at dusk.\n";
    set_note(shell, own);
    expect_fights(shell);
    shell.click("Events");
    shell.expect_contains("Splat reads the plan under “Plan for tonight”");
    shell.capture("session-plan-in-note__no-plan-section__1200x800");
    shell.click("Add a fight");
    shell.click_starting("Shrine of Cinders · ");
    shell.expect_contains("Splat added the section “Plan for tonight”.");
    let link = "[[Encounters/Shrine of Cinders|Shrine of Cinders]]";
    let made = format!("{own}\n## Plan for tonight\n\n- {link}\n");
    shell.expect_note(&made, "the fight has a section");
    shell.capture("session-plan-in-note__section-added__1200x800");
    shell.click("Undo add Shrine of Cinders");
    shell.expect_note(own, "the section goes with the fight");
}

/// An added row comes into view between the Add strip and the footer with its Undo.
#[test]
fn plan_add_reveals_its_row() {
    let mut shell = Shell::sized("session-plan-reveal", Seed::Groups, SMALL.0, SMALL.1);
    plan_open(&mut shell, TITLE);
    // The act writes its line far below in the note.
    set_plan_text(&mut shell, &"- [ ] Check the gate\n".repeat(30));
    for day in 1..=4 {
        shell.click("id:plan-add-more-button");
        if day == 1 {
            shell.capture("session-plan-reveal__00-start-day__960x640");
        }
        shell.click(&format!("Start Day {day}"));
    }
    shell.update_and_notify(|root| {
        let session = root.app.sessions.gv_selected();
        for _ in 0..8 {
            root.app.timeline.add(crate::timeline::Kind::Day, session);
        }
    });
    let before = shell.event_count();
    shell.click_through(&["Rest", "Add long rest to Timeline"]);
    let added = timeline_events(&mut shell).last().unwrap().id.clone();
    let row = shell.expect_bounds(&format!("id:plan-row-{added}"), "the new row");
    shell.expect_focus(&format!("id:plan-row-{added}"));
    let undo = shell.expect_unclipped("Undo add Long rest");
    let strip = shell.expect_unclipped("Add a fight");
    assert!(strip.bottom() <= row.top() && row.bottom() <= undo.top());
    let rule = probe::find_all("Plan row rule")
        .into_iter()
        .filter(|rule| rule.top() >= row.bottom())
        .min_by_key(|rule| rule.top())
        .expect("the end of the long rest row");
    let bar = shell.expect_unclipped("Window results");
    assert!(
        rule.bottom() <= bar.top(),
        "{bar:?} over the second line ending at {rule:?}"
    );
    shell.capture("session-plan-reveal__01-added-row-in-view__960x640");
    shell.click("Undo add Long rest");
    assert_eq!(shell.event_count(), before);

    expect_fights(&mut shell);
    shell.click("Add a fight");
    shell.click_starting("Shrine of Cinders · ");
    shell.expect_unclipped("More actions for Shrine of Cinders");
    shell.expect_unclipped("Undo add Shrine of Cinders");
    assert!(shell.has_text(|words| words.starts_with("XP 400 · Low")));
    shell.click("Add a group");
    shell.click_starting("Goblin Wave · ");
    shell.expect_unclipped("More actions for Goblin Wave");
    shell.click_through(&["More actions for Shrine of Cinders", "Edit encounter"]);
    shell.update_and_notify(|root| root.app.encounters.set_count("actor_cultist_1", &Ok(3)));
    shell.click("Back to session");
    shell.expect_focus(Query::from("Shrine of Cinders").role(gpui::Role::Button));
    shell.expect_words("Draft · XP 800 · Low · 4 × Ember Cultist");
    // The menu says the same as the plan and Start.
    shell.click("Add a fight");
    let same = "In the plan · Draft · XP 800 · Low · 4 × Ember Cultist";
    shell.target_starting(&*format!("Shrine of Cinders · {same}"));
    shell.press("escape");
    shell.click_through(&["More actions for Shrine of Cinders", "Edit encounter"]);
    shell.update_and_notify(|root| root.app.encounters.set_count("actor_cultist_1", &Ok(1)));
    shell.click("Back to session");
    shell.expect_words("XP 400 · Low · 2 × Ember Cultist");
    let page = shell.note_view();
    let rules = probe::find_all("Plan row rule");
    assert!(!rules.is_empty() && rules.iter().all(|rule| rule.right() == page.right()));
    // A full list leaves room for the Scene field.
    shell.click("Add a scene");
    for part in [SCENE_FIELD, "Link a note", "id:plan-scene-add"] {
        shell.expect_unclipped(part);
    }
    for scene in ["Pay the toll", "Meet Mara"] {
        shell.type_text(scene);
        shell.press("enter");
        shell.expect_unclipped(SCENE_FIELD);
        shell.expect_in_note(&format!("- [ ] {scene}\n"), "the scene is in the plan");
    }
    shell.click("id:plan-scene-cancel");
    // The fight's file leaves between the pick and Start.
    let folder = shell.campaign().path.join("Encounters");
    let path = folder.join("Shrine of Cinders.md");
    let moved = path.with_extension("aside");
    fs::rename(&path, &moved).unwrap();
    shell.click("Start fight: Shrine of Cinders");
    assert_eq!(shell.page(), Page::Sessions);
    fs::rename(&moved, &path).unwrap();
    shell.click("Open Encounters");
    assert_eq!(shell.page(), Page::Encounters);

    shell.show_page(Page::Sessions);
    flush(&mut shell);
    let first = session_file(&mut shell);
    let original = saved(&mut shell);
    shell.update_and_notify(|root| {
        root.app.plan_act(crate::sessions::page::PlanAct::NewFight);
        root.app.encounters.rename("West gate");
        root.app.encounters.discard();
    });
    new_session_on_page(&mut shell, "Next session");
    let second = note_words(&mut shell);
    shell.update_and_notify(|root| {
        root.app.plan_act(crate::sessions::page::PlanAct::NewFight);
        let page = &mut root.app.encounters;
        page.rename("East gate");
        let id = page
            .acts
            .newest_first()
            .find(|act| act.undo.as_deref() == Some("Undo discard of West gate"))
            .unwrap()
            .id;
        crate::design::acts::undo(page, |page| &mut page.acts, id);
        assert_eq!(page.draft_name().as_deref(), Some("West gate"));
        assert!(page.save());
    });
    shell.settle();
    flush(&mut shell);
    assert_eq!(
        note_words(&mut shell),
        second,
        "the second plan did not ask for West gate"
    );
    assert_eq!(fs::read_to_string(first).unwrap(), original);
}

/// The Add strip works while Events is closed: a line of the note leaves it closed, and an act
/// that needs a row or a field opens it. A planned rest is a row with an order.
#[test]
fn the_closed_strip_adds_and_a_planned_rest_is_a_row() {
    let mut shell = Shell::sized("session-plan-strip", Seed::Groups, SMALL.0, SMALL.1);
    let shell = &mut shell;
    new_session_on_page(shell, TITLE);
    let open = |shell: &mut Shell| shell.read_app(|app| app.sessions.agenda_open());
    assert!(!open(shell));
    expect_fights(shell);
    let shrine = "- [[Encounters/Shrine of Cinders|Shrine of Cinders]]";
    shell.click("Add a fight");
    shell.click_starting("Shrine of Cinders · ");
    shell.click_through(&["Rest", "Plan long rest"]);
    shell.expect_words("Planned a long rest.");
    let note = note_words(shell);
    assert!(
        note.contains(&format!("{shrine}\n- [ ] Long rest\n")),
        "{note}"
    );
    assert!(!open(shell), "a line of the note needs no row");
    shell.capture("session-plan-strip__01-closed__960x640");
    shell.click("Events");
    shell.expect_words("Planned rest · tick its task when it is taken");
    shell.capture("session-plan-strip__02-rest-row__960x640");
    shell.click_through(&["More actions for Long rest", "Move up"]);
    let moved = format!("- [ ] Long rest\n{shrine}\n");
    assert!(note_words(shell).contains(&moved));
    let rest = format!("- [ ] Long rest\n  - in the chapel\n{shrine}\n");
    shell.replace_in_note(&moved, &rest);
    shell.click_through(&["Rest", "Plan short rest"]);
    shell.expect_focus("More actions for Short rest");
    shell.click_through(&["More actions for Long rest", "Remove from plan"]);
    let note = note_words(shell);
    assert!(
        !note.contains("Long rest") && note.contains("  - in the chapel\n"),
        "{note}"
    );
    shell.click("Undo remove Long rest");
    assert!(note_words(shell).contains(&rest));
    shell.replace_in_note("- [ ] Long rest", "- [x] Long rest");
    shell.expect_no_target(
        "More actions for Long rest",
        "a rest that is taken is no plan",
    );
    // A rest of the party in play is taken at once, and Events has its result.
    shell.click("Events");
    let id = shell.selected_session().unwrap();
    shell.play_shown(id);
    assert!(!open(shell));
    let before = shell.event_count();
    shell.click_through(&["Rest", "Rest party (long, full HP)"]);
    assert_eq!(shell.event_count(), before + 1);
    assert!(open(shell));
    shell.click("Undo add Long rest");
    assert_eq!(shell.event_count(), before);
    // Each of these needs a field or a row.
    let acts: [&[&str]; 2] = [&["Add a scene"], &["id:plan-add-more-button", "Travel"]];
    for act in acts {
        shell.click("Events");
        assert!(!open(shell));
        shell.click_through(act);
        assert!(open(shell), "{act:?} opens Events");
    }
    shell.click_through(&["Add a group", "New group"]);
    shell.expect_focus("Group name");
    assert_eq!(shell.page(), crate::Page::Encounters);
}

/// `Delete the saved fight` deletes the file that the row showed, with Undo, and refuses when a
/// sync brought a second file of that run.
#[test]
fn a_saved_run_is_deleted_from_its_row() {
    use splat_encounters_ui::encounters::ListAction;
    let mut shell = Shell::new("plan-resume-sync", Seed::Campaign);
    plan_open(&mut shell, TITLE);
    shell.click("Add a fight");
    shell.click_starting("Bridge Ambush · ");
    // The fixture's unassigned fight can be picked up by a new plan.
    let pending = shell.read_app(|app| {
        let runs = app.encounters.saved_files();
        runs.iter()
            .find(|run| run.encounter == "Bridge Ambush")
            .unwrap()
            .path
            .clone()
    });
    let copy = pending.with_file_name("known sync copy.json");
    fs::copy(&pending, &copy).unwrap();
    shell.screen_reader();
    shell.update_and_notify(|root| {
        read_fights(&mut root.app);
    });
    shell.click("More actions for Bridge Ambush");
    shell.capture("plan-resume-sync__two-saves__1200x800");
    let paths = shell.read_app(|app| {
        let runs = app.encounters.saved_files();
        let id = runs.at(&pending).unwrap().id.unwrap();
        runs.with_id(id)
            .map(|file| runs.display_path(&file.path))
            .collect::<Vec<_>>()
    });
    assert_eq!(paths.len(), 2);
    for path in &paths {
        shell.expect_contains(path);
    }
    let why = "Delete the saved fight. Keep one file for this fight.";
    shell.accessible("MenuItem", &format!("{why} {}", paths.join(", ")));
    shell.press("escape");
    fs::remove_file(copy).unwrap();
    shell.update_and_notify(|root| {
        read_fights(&mut root.app);
    });
    shell.click("Resume fight: Bridge Ambush");
    let path = shell.read_run(|run| run.path().unwrap().to_owned());
    shell.click_through(&["Fight menu", "Pause fight"]);
    shell.click("Session");
    if !shell.read_app(|app| app.sessions.agenda_open()) {
        shell.click("Events");
    }
    let target = shell.read_app(|app| app.encounters.saved_files().at(&path).unwrap().target());
    let original = fs::read(&path).unwrap();
    let copy = path.with_file_name("sync copy.json");
    shell.click("More actions for Bridge Ambush");
    fs::write(&copy, &original).unwrap();
    shell.click("Delete the saved fight");
    assert!(shell.has_text(|words| words.contains("Several files")));
    let why = shell.update_app(|app| {
        let active = app.campaigns.active_campaign().unwrap();
        app.encounters.list_act(ListAction::Delete(target), &active);
        app.encounters.take_refusal().unwrap_or_default()
    });
    assert!(why.contains("Several files"));
    let files = [&path, &copy].map(|file| fs::read(file).unwrap());
    assert_eq!(files, [&*original; 2]);

    fs::remove_file(&copy).unwrap();
    let delete = ["More actions for Bridge Ambush", "Delete the saved fight"];
    shell.without_trash(|shell| {
        shell.click_through(&delete);
        assert_eq!(fs::read(&path).unwrap(), original, "a question first");
        shell.capture("plan-resume-sync__delete-for-good__1200x800");
        shell.click("Keep the file");
        assert_eq!(fs::read(&path).unwrap(), original);
        // The answer is for the fight in the question only.
        shell.click_through(&delete);
        let outside = [original.as_slice(), b"\n"].concat();
        fs::write(&path, &outside).unwrap();
        shell.click("Delete for good");
        assert_eq!(fs::read(&path).unwrap(), outside);
        shell.expect_contains("The saved fight changed.");
        fs::write(&path, &original).unwrap();
        shell.update_and_notify(|root| {
            read_fights(&mut root.app);
        });
        shell.click_through(&delete);
        shell.click("Delete for good");
        assert!(!path.exists());
        let undo = shell.target_starting("Undo delete fight “Bridge Ambush”");
        shell.click(&undo);
        assert_eq!(fs::read(&path).unwrap(), original);
    });
    let trashed = shell.home().join(".data/Trash/files");
    let trashed = trashed.join(path.file_name().unwrap());
    shell.click_through(&delete);
    assert!(!path.exists());
    assert_eq!(
        fs::read(&trashed).ok().as_ref(),
        Some(&original),
        "the Log and the notes are in the Trash"
    );
    shell.expect_no_target("Resume fight: Bridge Ambush", "its run is gone");
    let undo = shell.target_starting("Undo delete fight “Bridge Ambush”");
    let deletion = shell.read_app(|app| app.sessions.acts.of(path.display()).unwrap().id);
    let mine = shell.selected_session();
    new_session(&mut shell, "The Ford");
    shell.expect_no_target(&undo, "the result of another session");
    shell.open_session(mine);
    // Recent actions leaves the keyboard where it was. Give the plan the key
    // before Undo so the new session’s note cannot take Redo.
    let menu = "Add a fight";
    shell.click(menu);
    shell.press("escape");
    shell.click_through(&["Recent actions", &undo]);
    assert_eq!(fs::read(&path).unwrap(), original);
    assert!(!trashed.exists(), "Undo clears the Trash copy");
    shell.expect_unclipped("Resume fight: Bridge Ambush");
    shell.expect_focus(menu);
    assert!(shell.read_app(|app| app.sessions.acts.pending_redo(deletion)));
    shell.press("ctrl-shift-z");
    assert!(!path.exists(), "Redo removes the same saved fight");
    shell.expect_no_target("Resume fight: Bridge Ambush", "the save is gone again");
    // Creating The Ford is still newer than the deletion.
    shell.click_through(&["Recent actions", &undo]);
    assert_eq!(fs::read(&path).unwrap(), original);
    shell.expect_unclipped("Resume fight: Bridge Ambush");
}

const GOBLINS: &str = "- [[Goblin Wave]]\n";
/// Two rows of one name. The lines under them differ.
const DAWN: &str = "- [[Shrine of Cinders]]\n  - at dawn\n";
const DUSK: &str = "- [[Shrine of Cinders]]\n  - at dusk\n";
/// Two rows of one item: they move as one.
const BRIDGE: &str = "- [[Bridge Ambush]], then [[Rival Team]]\n";
const MOVE_DUSK: &str = "Undo move Shrine of Cinders";

fn focus_row(shell: &mut Shell, row: &RowId, link: usize) -> gpui::FocusHandle {
    let title = format!("id:plan-row-{}", row.key(link));
    shell.scroll_into_view(&title);
    shell.click(&title);
    shell.press("space");
    shell.expect_focus(&title);
    shell.read_window(|window, cx| window.focused(cx).unwrap())
}

/// The rows change their order by keys, by the menu and by a drag. A move writes only the lines
/// of its item. Undo keeps edits to the rest of the note.
#[test]
fn plan_rows_change_their_order() {
    let mut shell = Shell::sized("session-plan-add", Seed::Groups, 960.0, 1080.0);
    let shell = &mut shell;
    plan_open(shell, TITLE);
    expect_fights(shell);
    // A scene is no row, and keeps its place.
    let plan = |[a, b, c, d]: [&str; 4]| {
        format!("{a}{b}- [ ] Pay the toll\n  - in silver\n    - or in salt\n{c}{d}")
    };
    set_plan_text(shell, &plan([GOBLINS, DAWN, BRIDGE, DUSK]));
    flush(shell);
    let (first, path) = (shell.selected_session().unwrap(), session_file(shell));
    let start = saved(shell);
    let order = |rows: [&str; 4]| {
        let first = plan([GOBLINS, DAWN, BRIDGE, DUSK]);
        assert!(start.contains(&first));
        start.replacen(&first, &plan(rows), 1)
    };
    let read = || fs::read_to_string(&path).unwrap();
    let item = |words: &str| RowId::Item {
        words: words.trim_end().into(),
        nth: 0,
    };
    let [dusk, bridge, goblins, dawn] = [DUSK, BRIDGE, GOBLINS, DAWN].map(item);

    // Of two rows with one name the focused one moves, whole, and the keyboard stays on it. Its
    // Undo stays through a move in another note, and gives the keyboard back.
    let earlier = order([GOBLINS, BRIDGE, DAWN, DUSK]);
    focus_row(shell, &bridge, 1);
    for (key, expected) in [
        ("alt-up", &earlier),
        ("ctrl-z", &start),
        ("ctrl-shift-z", &earlier),
        ("ctrl-z", &start),
    ] {
        shell.press(key);
        assert_eq!(&read(), expected);
        shell.expect_focus(&format!("id:plan-row-{}", bridge.key(1)));
    }
    // An Undo while Events is closed asks for no row: Events opens as it always does.
    for by_key in [true, false] {
        focus_row(shell, &bridge, 1);
        shell.press("alt-up");
        shell.click("Events");
        shell.press("ctrl-z");
        assert_eq!(read(), start);
        match by_key {
            true => shell.press("ctrl-shift-e"),
            false => shell.click("Events"),
        }
        shell.expect_focus(["Events", "Add a fight"][usize::from(by_key)]);
    }
    // The name of a row that the DM drags is beside the pointer, wherever the press was.
    let row = shell.expect_unclipped(&*format!("id:plan-row-{}", bridge.key(1)));
    let from = gpui::point(row.right() - px(8.), row.center().y);
    let to = from + gpui::point(px(0.), px(24.));
    shell.hold_and_move(from, to);
    let labels = shell.texts().into_iter();
    let labels = labels.filter(|(words, _)| words == "Rival Team");
    let from_pointer = labels.map(|(_, at)| at.origin - to).collect::<Vec<_>>();
    let near = px(0.)..px(48.);
    let beside = |at: &gpui::Point<gpui::Pixels>| near.contains(&at.x) && near.contains(&at.y);
    assert!(from_pointer.iter().any(beside), "{from_pointer:?}");
    // At the edge of the window the whole name stays in it.
    let window = shell.read_window(|window, _| window.viewport_size());
    let corner = gpui::point(window.width - px(4.), window.height - px(4.));
    shell.mouse(
        crate::gui::harness::MouseInput::Move,
        corner,
        Default::default(),
    );
    let labels = shell.texts().into_iter();
    let labels = labels.filter(|(words, at)| words == "Rival Team" && at.top() > row.bottom());
    let labels: Vec<_> = labels.map(|(_, at)| at.bottom_right()).collect();
    assert!(!labels.is_empty());
    for end in labels {
        assert!(end.x < window.width && end.y < window.height, "{end:?}");
    }
    shell.mouse(
        crate::gui::harness::MouseInput::Move,
        from,
        Default::default(),
    );
    shell.release(from);
    assert_eq!(read(), start);
    shell.right_click(&format!("id:plan-row-{}", bridge.key(1)));
    shell.expect_unclipped(Query::menu("Move up"));
    shell.press("escape");
    let handle = focus_row(shell, &dusk, 0);
    shell.press("alt-up");
    assert_eq!(read(), order([GOBLINS, DAWN, DUSK, BRIDGE]));
    assert!(shell.update(move |_, window, _| handle.is_focused(window)));
    new_session(shell, "The Ford");
    let second = shell.selected_session().unwrap();
    set_plan_text(shell, "- [[Goblin Wave]]\n- [[Rival Team]]\n");
    if !shell.read_app(|app| app.sessions.agenda_open()) {
        shell.click("Events");
    }
    shell.click_through(&["More actions for Rival Team", "Move up"]);
    let other = saved(shell);
    assert!(other.contains("- [[Rival Team]]\n- [[Goblin Wave]]\n"));
    let other_path = session_file(shell);
    shell.open_session(Some(first));
    shell.click_through(&["Recent actions", MOVE_DUSK]);
    assert_eq!(
        (read(), fs::read_to_string(other_path).unwrap()),
        (start.clone(), other)
    );
    shell.expect_focus(&format!("id:plan-row-{}", dusk.key(0)));

    // The button names the latest change. The keyboard reaches both moves.
    focus_row(shell, &dusk, 0);
    shell.press("alt-up");
    shell.click_through(&["More actions for Goblin Wave", "Move down"]);
    shell.expect_no_target(MOVE_DUSK, "one result for one note");
    let moved = order([GOBLINS, DAWN, DUSK, BRIDGE]);
    let both = order([DAWN, GOBLINS, DUSK, BRIDGE]);
    for (key, file, row) in [
        ("ctrl-z", &moved, &goblins),
        ("ctrl-z", &start, &dusk),
        ("ctrl-shift-z", &moved, &dusk),
        ("ctrl-shift-z", &both, &goblins),
    ] {
        shell.press(key);
        assert_eq!(&read(), file);
        assert_eq!(note_words(shell), crate::sessions::body_of(file));
        shell.expect_focus(&format!("id:plan-row-{}", row.key(0)));
    }
    shell.click_through(&["Recent actions", "Undo move Goblin Wave"]);
    assert_eq!(read(), moved);
    shell.click_through(&["More actions for Goblin Wave", "Remove from plan"]);
    shell.expect_focus(&format!("id:plan-row-{}", dawn.key(0)));
    let without = moved.replacen(GOBLINS, "", 1);
    assert_eq!(read(), without);
    // The form of a new session lies over the plan, so the first press only names the act.
    shell.press("ctrl-n");
    shell.type_text("The gate");
    shell.press("tab");
    shell.expect_focus("Number");
    shell.press("ctrl-z");
    assert_eq!(read(), without, "the form covers the plan");
    shell.expect_contains("Session · ");
    shell.expect_contains("Press again to undo.");
    shell.press("ctrl-z");
    assert_eq!(read(), moved, "the second press acts");
    shell.press("ctrl-shift-z ctrl-shift-z");
    assert_eq!(read(), without);
    shell.click("Discard");
    // Ctrl+Z in the note, an act on the Timeline and another page leave the Undo of a removal.
    let removed = note_words(shell);
    shell.focus_note();
    shell.undo_to_note(&removed, "Ctrl+Z leaves an act to its own Undo");
    let events = shell.event_count();
    shell.click_through(&["Rest", "Add long rest to Timeline"]);
    // The plan shows no notes of a closed event, so the key names an add that would take them.
    let rest = timeline_events(shell).last().unwrap().id.clone();
    shell.update_app(|app| {
        app.timeline
            .edit_event(&rest, |event| event.notes = "We camp.".into());
        assert_eq!(app.sessions.open_plan_row(), None);
    });
    shell.press("ctrl-z");
    shell.expect_contains("Timeline · ");
    shell.expect_contains("Press again to undo.");
    assert_eq!(shell.event_count(), events + 1);
    // A second Add ends typing into the first step, but its Undo still takes the words.
    let timeline = shell.update_app(|app| {
        app.timeline.save();
        app.timeline.path().unwrap().to_owned()
    });
    let camp = fs::read_to_string(&timeline).unwrap();
    assert!(camp.contains("We camp."));
    shell.click_through(&["Rest", "Add short rest to Timeline"]);
    assert_eq!(shell.event_count(), events + 2);
    shell.press("ctrl-z");
    assert_eq!(shell.event_count(), events + 1);
    assert!(shell.read_app(|app| app.sessions.open_plan_row().is_none()));
    shell.press("ctrl-z");
    assert_eq!(
        shell.event_count(),
        events + 1,
        "the older rest still owns its words"
    );
    shell.expect_contains("Timeline · Added “Long rest”");
    shell.expect_contains("Press again to undo.");
    assert_eq!(fs::read_to_string(&timeline).unwrap(), camp);
    shell.click_through(&["id:nav-Timeline", "id:nav-Session"]);
    assert_eq!(read(), without);
    shell.click_through(&["Recent actions", "Undo remove Goblin Wave"]);
    assert_eq!((read(), shell.event_count()), (moved.clone(), events + 1));

    // A sync moves another row. Only the move of Goblin Wave goes back.
    shell.click_through(&["More actions for Goblin Wave", "Move down"]);
    let synced = order([DAWN, GOBLINS, BRIDGE, DUSK]);
    fs::write(&path, &synced).unwrap();
    check_files(shell);
    shell.click("Undo move Goblin Wave");
    assert_eq!(read(), start);
    fs::write(&path, &start).unwrap();
    check_files(shell);

    // A move that the disk refused is written by the next save: at a switch or `Try to save
    // again`. Its Undo keeps words typed after the move.
    for later in ["switch", "retry", "typed"] {
        fail_writes(shell, true);
        focus_row(shell, &dusk, 0);
        shell.press("alt-up");
        assert_eq!(read(), start, "{later}");
        fail_writes(shell, false);
        match later {
            "switch" => {
                shell.open_session(Some(second));
                shell.open_session(Some(first));
            }
            "retry" => shell.click("Try to save again"),
            _ => {
                let typed = note_words(shell) + "Typed after the move.\n";
                set_note(shell, &typed);
                flush(shell);
                assert!(read().contains("Typed after the move."));
                shell.click(MOVE_DUSK);
                assert_eq!(read(), format!("{start}Typed after the move.\n"));
                shell.capture("session-plan-add__02-kept-typing__960x1080");
                continue;
            }
        }
        assert_eq!(read(), moved, "{later}");
        shell.click_through(&["Recent actions", MOVE_DUSK]);
        assert_eq!(read(), start, "{later}");
    }
    fs::write(&path, &start).unwrap();
    check_files(shell);

    // Escape ends a drag. A drop moves the row as the keys do.
    let grab = |shell: &mut Shell, name: &str| {
        let menu = shell.expect_bounds(&format!("More actions for {name}"), "the row");
        let first = |text: &str| text == name || name.starts_with(&format!("{text} "));
        let mut texts = shell.texts().into_iter();
        let word = texts.find(|(text, at)| {
            first(text)
                && at.right() < menu.left()
                && (at.center().y - menu.center().y).abs() < px(16.0)
        });
        word.expect(name).1.center()
    };
    let [from, to] = ["Goblin Wave", "Bridge Ambush"].map(|name| grab(shell, name));
    shell.hold_and_move(from, to);
    shell.capture("session-plan-add__01-row-drag__960x1080");
    shell.press("escape");
    shell.release(to);
    assert_eq!(read(), start);
    shell.drag(from, to);
    let dragged = order([DAWN, BRIDGE, GOBLINS, DUSK]);
    assert_eq!(read(), dragged);
    // An instruction added to the moved row must not pass to another row.
    let nested = dragged.replace(GOBLINS, &format!("{GOBLINS}  - at midnight\n"));
    fs::write(&path, &nested).unwrap();
    check_files(shell);
    shell.click("Undo move Goblin Wave");
    assert_eq!(read(), nested);
    assert_eq!(note_words(shell), crate::sessions::body_of(&nested));
    fs::write(&path, &dragged).unwrap();
    check_files(shell);
    shell.click("Undo move Goblin Wave");
    assert_eq!(read(), start);
}

/// Events move in the order of the Timeline, past those of other sessions. The Timeline shows
/// the same result and Undo, which keeps an edit of another event.
#[test]
fn plan_events_move_in_the_timeline() {
    let mut shell = Shell::sized("session-plan-events", Seed::Campaign, 960.0, 1080.0);
    let shell = &mut shell;
    plan_open(shell, TITLE);
    let first = shell.selected_session();
    let titles = |shell: &mut Shell| {
        let events = timeline_events(shell).into_iter();
        let ours = events.filter(|event| !event.title.is_empty());
        ours.map(|event| event.title).collect::<Vec<_>>().join(" ")
    };
    let [inn, river] = shell.update(|root, _, cx| {
        let book = &mut root.app.timeline;
        book.events_mut().clear();
        let order = ["Inn", "Road", "River"];
        let [inn, _, river] = order.map(|title| {
            let session = first.filter(|_| title != "Road");
            let id = book.add(crate::timeline::Kind::ShortRest, session);
            book.edit_event(&id, |event| event.title = title.into());
            id
        });
        book.events_mut()
            .sort_by_key(|event| order.iter().position(|at| *at == event.title));
        book.touch();
        cx.notify();
        [inn, river]
    });
    shell.click_through(&["More actions for Inn", "Move down"]);
    assert_eq!(titles(shell), "Road River Inn");
    shell.click("Undo move Inn");
    assert_eq!(titles(shell), "Inn Road River");

    // The link follows the Undo before the first visit to Timeline.
    shell.click(&format!("id:plan-row-{river}"));
    shell.click(&format!("id:plan-event-timeline-{river}"));
    assert_eq!(
        shell.read_app(|app| app.timeline_page.selected.clone()),
        Some(river.clone())
    );
    shell.press("delete");
    assert_eq!(titles(shell), "Inn Road", "Delete takes the linked event");
    shell.click("Undo delete River");
    shell.click("id:nav-Session");

    // The two pages draw the same event field. Each visit keeps its own keyboard.
    if !shell.has_target("Title") {
        shell.click(&format!("id:plan-row-{river}"));
    }
    shell.click_through(&["Title", "id:nav-Timeline"]);
    if !shell.has_target("Title") {
        shell.click(&format!("id:timeline-row-{river}"));
    }
    shell.click_through(&["Title", "id:nav-Session"]);
    shell.expect_focus("Title");

    focus_row(shell, &RowId::Event(river.clone()), 0);
    shell.press("alt-up");
    assert_eq!(titles(shell), "River Inn Road");
    shell.click_through(&["id:nav-Timeline", &format!("id:timeline-row-{inn}")]);
    shell.type_in("Where", "South bank");
    shell.click("Undo move River");
    assert_eq!(titles(shell), "Inn Road River");
    let place = |shell: &mut Shell, id: &str| event(shell, id).place;
    assert_eq!(place(shell, &inn), "South bank");
    shell.click("id:nav-Session");
    shell.expect_no_target("Undo move River", "one result on both pages");

    // An event that the note links says so.
    let before = note_words(shell);
    shell.click("Add to notes: River");
    let note = note_handle(shell);
    let caret = shell.inspect(|cx| note.read(cx).selection.end);
    assert!(note_words(shell)[..caret].trim_end().ends_with("]]"));
    shell.expect_no_target("Add to notes: River", "it is in the notes");
    shell.click("Undo add River");
    assert_eq!(note_words(shell), before);
    for link in [
        format!("| Event |\n| --- |\n| [[Timeline#^{river}\\|Rest]] |\n"),
        format!("We rested [by the river](Timeline.md#^{river}).\n"),
    ] {
        shell.expect_bounds("Add to notes: River", "no link");
        set_note(shell, &format!("{before}\n{link}"));
        shell.expect_no_target("Add to notes: River", &link);
        set_note(shell, &before);
    }
    // So does a line of What happened that has its name, as the result of End play writes it.
    let heading = "## What happened\n";
    assert!(before.contains(heading), "{before}");
    shell.expect_bounds("Add to notes: River", "no line");
    set_note(
        shell,
        &before.replace(heading, &format!("{heading}\n- River\n")),
    );
    shell.expect_no_target("Add to notes: River", "it has a line");
    set_note(shell, &before);
    set_note(
        shell,
        &format!("{before}\nWe rested [by the river](Timeline.md#^{river}).\n"),
    );
    shell.click("by the river");
    let open = shell.read(|root| (root.app.page, root.app.timeline_page.selected.clone()));
    assert_eq!(
        open,
        (Page::Timeline, Some(river.clone())),
        "the link opens the event"
    );
    shell.click("id:nav-Session");
    set_note(shell, &before);

    shell.update_app(|app| app.timeline.save());
    shell.click_through(&["id:plan-add-more-button", "Start Day 1"]);
    shell.expect_unclipped("Here");
    let mut outside = timeline_events(shell);
    outside.push(crate::timeline::fixture_event());
    let text = crate::gui::pages::timeline::tests::sync_story(shell, &outside);
    shell.click("Here");
    shell.expect_contains("The timeline changed. Nothing moved.");
    let path = shell.read_app(|app| app.timeline.path().unwrap().to_owned());
    assert_eq!(fs::read_to_string(path).unwrap(), text);
    assert!(timeline_events(shell) == outside);
    shell.click_through(&["id:plan-add-more-button", "Start Day 1"]);
    shell.expect_unclipped("Before the first event");
    shell.click("Here");
    let mut saved = timeline_events(shell);
    assert_eq!(saved.pop().unwrap().kind, crate::timeline::Kind::Day);
    assert!(saved == outside);
    shell.click_through(&["Rest", "Add long rest to Timeline"]);
    shell.click_through(&["id:plan-add-more-button", "Major event"]);
    let timed = |shell: &mut Shell| shell.shows_text("Day 1, 08:00");
    let after_rest = timed(shell);
    shell.capture("session-plan-events__after-rest__960x1080");
    shell.click_through(&["More actions for Major event", "Move up"]);
    assert_eq!(
        (after_rest, timed(shell)),
        (true, false),
        "the plan follows the rest"
    );

    let mut narrow = Shell::sized("session-plan-long-day", Seed::Campaign, SMALL.0, SMALL.1);
    plan_open(&mut narrow, TITLE);
    let session = narrow.selected_session();
    narrow.update_app(|app| {
        use crate::timeline::Kind;
        let book = &mut app.timeline;
        book.add(Kind::Day, session);
        let road = book.add(Kind::Travel, session);
        book.edit_event(&road, |event| event.duration = "12344 days".into());
        book.add(Kind::LongRest, session);
        let id = book.add(Kind::Event, session);
        book.edit_event(&id, |event| event.title = "Reach the gates".into());
    });
    narrow.scroll_into_view("More actions for Reach the gates");
    narrow.capture("session-plan-long-day__after-rest__960x640");
}

/// A frame with no change copies no saved run, and a look at the folder reads only new files.
#[test]
fn a_quiet_frame_of_the_plan_does_no_work() {
    let mut shell = Shell::sized("session-plan-quiet", Seed::Campaign, 960.0, 1080.0);
    let shell = &mut shell;
    plan_open(shell, TITLE);
    expect_fights(shell);
    set_plan_text(shell, BRIDGE);
    flush(shell);
    let kept = |root: &mut crate::gui::SplatRoot| root.pages.sessions.saved_runs.clone().unwrap().1;
    let before = shell.update(|root, _, _| kept(root));
    shell.update(|_, _, cx| cx.notify());
    let after = shell.update(|root, _, _| kept(root));
    assert!(std::rc::Rc::ptr_eq(&before, &after), "the saved runs");
    let due = |shell: &mut Shell| {
        let parsed = crate::sessions::folder_read::files_parsed();
        shell.advance_clock(std::time::Duration::from_secs(5));
        shell.update(|_, _, cx| cx.notify());
        crate::sessions::folder_read::files_parsed() - parsed
    };
    due(shell);
    set_plan_text(shell, GOBLINS);
    flush(shell);
    assert_eq!(due(shell), 0, "the DM's own save");
    let folder = session_file(shell).parent().unwrap().to_owned();
    for number in 0..10 {
        let words = format!(
            "---\nsession_id: {}\nsession_number: 1\nsession_title: Older {number}\nsession_date: 2025-01-01\n---\n\n## What happened\n",
            Uuid::from_u128(9_000 + number)
        );
        fs::write(folder.join(format!("Older {number}.md")), words).unwrap();
    }
    assert_eq!([due(shell), due(shell)], [10, 0]);
}

/// The Scene field: its words wait through Escape, Templates and a close, link a note, and
/// become a task of the note on Enter.
#[test]
fn plan_scene_field() {
    let mut shell = Shell::sized("session-plan-scene", Seed::Campaign, SMALL.0, SMALL.1);
    let shell = &mut shell;
    shell.block_campaign_drafts();
    plan_open(shell, TITLE);
    let line = shell.expect_unclipped("Add a fight").center().y;
    for action in ["Add a group", "Add a scene", "Rest", "More to add"] {
        assert_eq!(shell.expect_unclipped(action).center().y, line, "{action}");
    }
    shell.capture("session-plan-scene__00-created-narrow__960x640");
    // The disclosure keeps the keyboard through both moves.
    shell.press("space");
    let empty = "No fights or events yet.";
    assert!(!shell.shows_text(empty), "Space closes Events");
    let strip = shell.expect_unclipped("Add a fight").center().y;
    assert_eq!(strip, line, "the strip keeps its place");
    shell.press("space tab");
    shell.expect_focus("Add a fight");
    shell.press("enter");
    shell.expect_bounds("New encounter", "the Fight menu");
    shell.press("escape");
    shell.click("Add a scene");
    shell.press("escape");
    shell.expect_focus("Add a scene");
    shell.click_through(&["Add a scene", "Link a note"]);
    shell.press("escape");
    shell.expect_unclipped("Link a note");
    shell.press("escape");
    shell.expect_focus("Add a scene");
    // The end of this plan is out of view.
    set_plan_text(shell, &"- [ ] Check the wards\n".repeat(30));

    // Each session has its own words and its own text history.
    let first = shell.selected_session().unwrap();
    shell.type_in("Add a scene", "The bridge");
    new_session(shell, "The Ford");
    let other = shell.selected_session().unwrap();
    shell.type_in("Add a scene", "The bridge");
    shell.open_session(Some(first));
    shell.click(SCENE_FIELD);
    shell.press("ctrl-z");
    let words = |shell: &mut Shell| {
        let own = |(_, words): (_, &str)| words.to_owned();
        shell.read_app(|app| app.sessions.scene_field().map(own))
    };
    assert_eq!(words(shell).as_deref(), Some("The bridge"));

    let field = SCENE_FIELD;
    shell.type_in(field, "");
    shell.press("ctrl-a backspace enter");
    shell.expect_words("Type the scene first.");
    shell.type_text("Meet the ferryman");
    shell.press("escape");
    shell.expect_no_target(field, "Escape closes the field");
    shell.click_through(&["Add a scene", "Rest", "Plan short rest"]);
    assert!(note_words(shell).contains("- [ ] Short rest"));
    assert_eq!(words(shell).as_deref(), Some("Meet the ferryman"));
    shell.click_through(&["id:session-actions-button", "Templates"]);
    assert!(!shell.update(|root, window, cx| root.should_close(window, cx)));
    shell.expect_no_target("Save and close", "a save does not add the scene");
    shell.click_through(&["id:close-stay", field]);
    shell.wheel_page(4000.);
    let bottom = shell.expect_unclipped("Note text").bottom();
    let end = shell.bounds("Open task: Short rest");
    assert!(
        end.is_none_or(|end| end.top() >= bottom),
        "the end of the plan is out of view"
    );
    shell.press("enter");
    assert!(note_words(shell).contains("- [ ] Meet the ferryman"));
    shell.expect_unclipped(field);
    shell.type_text("Hunt the");
    shell.expect_focus(field);
    shell.expect_unclipped("Open task: Meet the ferryman");
    shell.type_in("Link a note", "cinder wolf");
    shell.capture("session-plan-scenes__09-scene-link__960x640");
    shell.press("enter");
    // Beside the note, the note shows the line too.
    shell.resize(1920., 640.);
    let line = "Open task: Hunt the Cinder Wolf";
    shell.expect_no_target(line, "it is not a scene yet");
    shell.click(field);
    shell.press("enter");
    shell.expect_unclipped(field);
    shell.expect_unclipped(line);
    shell.expect_in_note("- [ ] Hunt the [[Cinder Wolf]]", "the pick is a link");
    // A note that the link makes has a result here, with its Undo.
    shell.type_in("Link a note", "Bell ringer");
    shell.press("enter");
    let made = shell.campaign().path.join("Notes/Bell ringer.md");
    assert!(made.exists());
    shell.press("escape");
    shell.click("Undo create Bell ringer");
    assert!(!made.exists());
    shell.click("Add a scene");
    assert_eq!(
        words(shell).as_deref(),
        Some(""),
        "Undo takes its link back"
    );

    // Only the link in the unchanged scene that made the note goes with its Undo.
    let before = "Wait at dusk  ";
    shell.replace_in(field, before);
    shell.type_in("Link a note", "Night sentry");
    shell.press("enter");
    let sentry = shell.campaign().path.join("Notes/Night sentry.md");
    assert!(sentry.exists());
    let linked = words(shell).unwrap();
    assert!(linked.contains("[[Night sentry]]"), "{linked}");
    let undo = "Undo create Night sentry";
    let changed = format!("{linked} by the gate");
    shell.replace_in(field, &changed);
    let refused = |shell: &mut Shell, words: &str| {
        let file = crate::world::indexed_path(&shell.campaign().path, &session_file(shell));
        let owner = shell.read_app(|app| app.sessions.gv_selected_note().unwrap().label());
        let scene = crate::design::short_name(words, "New scene");
        shell.expect_contains(&format!(
            "Night sentry.md stays because the unfinished scene “{scene}” in {owner} ({file}) links to it. Remove the link in Scene, then try Undo again."
        ));
    };
    shell.click(undo);
    refused(shell, &changed);
    assert!(sentry.exists());
    assert_eq!(words(shell), Some(changed));
    shell.capture_step("session-plan-scene__01-linked-undo-refused");
    shell.replace_in(field, &linked);
    shell.open_session(Some(other));
    shell.replace_in(field, &linked);
    shell.click(undo);
    assert!(sentry.exists(), "another scene has the same link");
    refused(shell, &linked);
    shell.capture_step("session-plan-scene__02-other-undo-refused");
    shell.replace_in(field, "Cross the bridge");
    shell.click(undo);
    assert!(!sentry.exists());
    assert_eq!(words(shell).as_deref(), Some("Cross the bridge"));
    shell.open_session(Some(first));
    assert_eq!(words(shell).as_deref(), Some(before));

    // Closing the field leaves the scene in Drafts. Its session file is already saved.
    let guide = shell.flat_note("NPCs/Oak guide.md", "splat_type: npc", "Watches the ford.");
    shell.reload_index(Some(guide));
    shell.type_in("Link a note", "Oak guide");
    shell.press("enter");
    let linked = words(shell).unwrap();
    assert!(linked.contains("[[Oak guide]]"), "{linked}");
    shell.press("escape");
    shell.expect_no_target(field, "the unfinished scene is closed");
    flush(shell);
    let session = session_file(shell);
    let root = shell.campaign().path;
    let file = crate::world::indexed_path(&root, &session);
    let owner = shell.read_app(|app| app.sessions.gv_selected_note().unwrap().label());
    let scene = crate::design::short_name(&linked, "New scene");
    let note = root.join("NPCs/Oak guide.md");
    let original = [&note, &session].map(|path| fs::read(path).unwrap());
    shell.show_page(Page::World);
    shell.open_note(guide);
    shell.choose_menu("More actions for Oak guide", "Rename…");
    shell.replace_in("New name", "Ash guide");
    shell.press("enter");
    shell.expect_contains(&format!(
        "Oak guide.md stays because the unfinished scene “{scene}” in {owner} ({file}) links to it. Remove the link in Scene, then try Rename again."
    ));
    shell.capture_step("session-plan-scene__03-rename-refused");
    assert_eq!(
        [&note, &session].map(|path| fs::read(path).unwrap()),
        original
    );
    assert!(!root.join("NPCs/Ash guide.md").exists());
    shell.press("escape");
    shell.show_page(Page::Sessions);
    shell.settle();
    if !shell.has_target(field) {
        shell.click("Add a scene");
    }
    assert_eq!(words(shell), Some(linked));
}

#[test]
fn scene_link_keeps_its_file() {
    let mut shell = Shell::sized("plan-scene-files", Seed::Campaign, 1920., 1080.);
    let shell = &mut shell;
    plan_open(shell, TITLE);
    let gate = shell.flat_note("Notes/River  Gate.md", "", "At the ford.");
    shell.reload_index(Some(gate));
    shell.type_in("Add a scene", "Visit");
    shell.type_in("Link a note", "River  Gate");
    shell.press("enter");
    shell.click("id:plan-scene-add");
    let check = |shell: &mut Shell| {
        let words = note_words(shell);
        let line = words
            .lines()
            .find_map(|line| line.strip_prefix("- [ ] Visit "))
            .unwrap();
        shell.read_app(|app| {
            let index = app.lookup.index().unwrap();
            let target = splat::content::links::Inside::whole(line).unwrap().target;
            let crate::world::Go::Item(at, _) = index.resolve_link(target, None) else {
                panic!("Broken link {line}");
            };
            assert_eq!(Some(at), index.position(gate), "{line}");
        });
    };
    check(shell);
    shell.focus_note_at(0);
    shell.press("ctrl-z");
    shell.settle();
    assert!(!note_words(shell).contains("Visit [["));
    shell.press("ctrl-shift-z");
    shell.settle();
    check(shell);
}

#[test]
fn scene_link_refuses_an_occupied_path() {
    let mut shell = Shell::sized("plan-scene-taken", Seed::Campaign, 1920., 1080.);
    let shell = &mut shell;
    plan_open(shell, TITLE);
    let bell = shell.flat_note("Notes/Bell ringer.md", "", "On the bridge.");
    shell.reload_index(Some(bell));
    shell.type_in("Add a scene", "Meet");
    shell.type_in("Link a note", "Bell ringer");
    shell.expect_contains("Bell ringer.md already exists");
    shell.expect_no_target("Create “Bell ringer”", "the destination is occupied");
    shell.press("enter");
    shell.click("id:plan-scene-add");
    shell.expect_in_note(
        "- [ ] Meet [[Bell ringer]]",
        "the existing note is still listed",
    );
}

#[test]
fn scene_link_keeps_a_refused_search() {
    let mut shell = Shell::sized("plan-scene-refused", Seed::Campaign, 1920., 1080.);
    let shell = &mut shell;
    plan_open(shell, TITLE);
    shell.type_in("Add a scene", "Meet the ferryman");
    shell.type_in("Link a note", "High bell");
    shell.expect_unclipped("Create “High bell”");
    let path = shell.campaign().path.join("Notes/High bell.md");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "Outside words").unwrap();
    shell.press("enter");
    shell.expect_contains("High bell.md already exists");
    shell.expect_unclipped("Find a note");
    shell.type_text(" tower");
    shell.expect_unclipped("Create “High bell tower”");
    shell.press("escape escape");
    shell.expect_no_target("Find a note", "the search cleared and the picker closed");
    shell.click("id:plan-scene-add");
    shell.expect_in_note("- [ ] Meet the ferryman", "the link was refused");
    assert!(!shell.has_text(|text| text.contains("already exists")));
    assert_eq!(fs::read_to_string(path).unwrap(), "Outside words");
}

#[test]
fn undo_create_stops_scene_editor_redo() {
    redo_removed_scene(true);
}

#[test]
fn undo_create_stops_scene_session_redo() {
    redo_removed_scene(false);
}

fn redo_removed_scene(editor: bool) {
    let mut shell = Shell::sized(
        &format!("plan-scene-redo-{editor}"),
        Seed::Campaign,
        1920.,
        1080.,
    );
    let shell = &mut shell;
    plan_open(shell, TITLE);
    shell.type_in("Add a scene", "Watch  for");
    shell.type_in("Link a note", "Night sentry");
    shell.press("enter");
    let file = shell.campaign().path.join("Notes/Night sentry.md");
    assert!(file.exists());
    let linked = shell.read_app(|app| app.sessions.scene_field().unwrap().1.to_owned());
    assert!(linked.contains("[[Night sentry]]"));
    let before = note_words(shell);
    shell.click("id:plan-scene-add");
    assert!(note_words(shell).contains("[[Night sentry]]"));
    if editor {
        shell.focus_note_at(0);
        shell.press("ctrl-z");
    } else {
        shell.click_starting("Undo add scene");
    }
    shell.settle();
    flush(shell);
    shell.reload_index(None);
    shell.expect_note(&before, "the task is gone before the file");
    if editor {
        // Only Undo in the result bar brings the previous result into view.
        shell.click("Recent actions");
    }
    shell.click("Undo create Night sentry");
    assert!(!file.exists());
    if editor {
        shell.focus_note_at(0);
    } else {
        shell.click("id:plan-scene-cancel");
    }
    shell.press("ctrl-shift-z");
    shell.settle();
    shell.expect_note(&before, "Redo cannot write a link to the removed note");
    shell.expect_contains("Copy the scene and repair the link");
    if editor {
        shell.click("Copy scene");
    } else {
        shell.click("Recent actions");
        shell.click_starting("Copy text · Redo failed · ");
    }
    assert_eq!(shell.clipboard_text(), Some(linked));
    flush(shell);
    assert!(!saved(shell).contains("[[Night sentry]]"));
}

/// On one page or in two columns, keep writing with the last submission in sight.
#[test]
fn plan_scene_entry_layout() {
    use crate::gui::theme::{HAIRLINE_WIDTH, READER_MEASURE, S};
    let field = SCENE_FIELD;
    let form = |shell: &mut Shell| {
        // The probes measure inside the borders. Compare the outer edges of the frames.
        let [title, link, add] = [field, "Link a note", "id:plan-scene-add"]
            .map(|name| shell.expect_unclipped(name).dilate(HAIRLINE_WIDTH));
        let close = shell.expect_unclipped("id:plan-scene-cancel");
        assert_eq!(link.center().y, add.center().y);
        assert_eq!(
            link.size.height, add.size.height,
            "Link a note fits on one line"
        );
        assert_eq!(link.right() + S, add.left());
        assert!(add.right() - title.left() <= READER_MEASURE);
        assert!(close.top() >= title.bottom());
        (title, link)
    };
    let title =
        |side| format!("Reports from the lighthouse on the northern shore of the island — {side}");
    let views = crate::gui::harness::layout(
        "session-scene-entry",
        Seed::Campaign,
        |shell| {
            for side in ["East", "West"] {
                shell.world_entry(&format!("Folk/{}.md", title(side)), "npc", "");
            }
            shell.reload_index(None);
            plan_open(shell, TITLE);
            set_plan_text(shell, &"- [ ] Check the wards\n".repeat(90));
            shell.type_in("Add a scene", "Visit the mill");
            shell.press("enter");
            shell.expect_focus(field);
            shell.expect_unclipped("Open task: Visit the mill");
            shell.type_text("Meet the ferryman");
            shell.press("enter");
            shell.expect_focus(field);
            let before = shell.page_scroll();
            shell.type_text("Hunt the");
            assert_eq!(shell.page_scroll(), before, "typing keeps the note steady");
        },
        |shell| {
            shell.expect_focus(field);
            let (bounds, _) = form(shell);
            let scene = shell.expect_unclipped("Open task: Meet the ferryman");
            let undo = shell.expect_unclipped("Undo add scene “Meet the ferryman”");
            assert!(!scene.intersects(&undo));
            let results = shell.expect_unclipped("Window results");
            assert!(!scene.intersects(&results));
            let note = shell.expect_unclipped("Note text");
            shell.screen_reader();
            shell.type_in("Link a note", "reports from");
            shell.press("tab tab home");
            let search = shell.expect_unclipped("Find a note");
            let names = ["East", "West"].map(|side| format!("{} · NPC", title(side)));
            let choices = names.each_ref().map(|name| shell.expect_unclipped(name));
            let mut cut = 0;
            for (at, name) in names.iter().enumerate() {
                if at > 0 {
                    shell.press("down");
                }
                shell.expect_accessible_focus(name);
                let shortened = shell.drawn_in(choices[at]).contains('…');
                let drawn = shell.drawn_words();
                let tips: Vec<_> = drawn
                    .iter()
                    .filter(|(text, _)| names.contains(text))
                    .collect();
                if shortened {
                    cut += 1;
                    assert_eq!(tips.len(), 1, "one hint for the current link");
                    let (words, tip) = tips[0];
                    assert_eq!(words, name);
                    assert!(!tip.intersects(&search));
                    assert!(choices.iter().all(|row| !tip.intersects(row)));
                } else {
                    assert!(tips.is_empty(), "a whole row needs no hint");
                }
                let draft = shell.read_app(|app| app.sessions.scene_field().unwrap().1.to_owned());
                assert_eq!(draft, "Hunt the");
            }
            shell.capture_layout("session-scene-link-hint");
            shell.press("enter");
            let draft = shell.read_app(|app| app.sessions.scene_field().unwrap().1.to_owned());
            assert_eq!(draft, format!("Hunt the [[{}]]", title("West")));
            shell.capture_layout("session-scene-long-title");
            let room = shell.expect_unclipped(&format!("{field} words")).size.width;
            let opening = shell.read_window(|window, _| {
                crate::gui::kit::measure::width(
                    window,
                    crate::gui::theme::Type::Body,
                    "Hunt the [[Reports from the lighthouse on",
                )
            });
            assert!(room >= opening, "the title has {room:?} for {opening:?}");
            assert_eq!(
                shell.expect_unclipped("Note text").size.height,
                note.size.height
            );
            shell.choose_menu("Left panel view", "Outline");
            shell.press("ctrl-k");
            shell.capture_layout("session-scene-beside-lookup");
            let (title, link) = form(shell);
            let stacked = title.bottom() <= link.top();
            shell.click("id:plan-scene-add");
            shell.expect_in_note(&format!("- [ ] {draft}"), "Add keeps the chosen link");
            shell.expect_focus(field);
            (
                bounds.right() <= note.left(),
                note.size.height,
                cut,
                stacked,
            )
        },
    );
    assert!(!views.minimum.0 && !views.compact.0);
    assert!(views.desktop.0 && views.full_4k.0);
    assert!(views.narrow.1 > views.minimum.1);
    assert!(views.tall.1 > views.desktop.1);
    assert!(
        views.narrow.3 && !views.desktop.3,
        "a wider plan fits both fields in one row"
    );
    assert_eq!(
        views.minimum.2, 2,
        "both endings need the hint in the small window"
    );
}

/// An open Travel row rolls its checks as the Timeline does, and a result plans its fight.
#[test]
fn travel_checks_in_the_plan() {
    let mut shell = Shell::new("travel-checks-plan", Seed::Groups);
    let road = shell.campaign().path.join("Road.md");
    let table = crate::gui::pages::timeline::tests::ROAD.replace("Bridge Ambush", "Goblin Wave");
    // A sole table would be chosen automatically.
    let sea = table
        .replace("key=road", "key=sea")
        .replace("On the road", "At sea");
    fs::write(road, format!("{table}\n{sea}")).unwrap();
    shell.update_app(|app| app.lookup.refresh());
    expect_fights(&mut shell);
    new_session_on_page(&mut shell, "The Crossing");
    plan_travel_on_new_day(&mut shell);
    let journey = timeline_events(&mut shell).last().unwrap().id.clone();
    let event = |shell: &mut Shell| event(shell, &journey);
    shell.expect_no_target("Enter a roll for Day 1", "no checks yet");
    // How long takes the keyboard while the journey has no length.
    shell.click("Roll for encounters");
    shell.type_text("2");
    assert_eq!(event(&mut shell).duration, "2");
    shell.expect_contains("Try 3h or 2 days.");
    let mut shell = shell.reopen("travel-checks-plan");
    shell.click_through(&["Session", "Events", "Travel"]);
    let table = |shell: &mut Shell| event(shell).checks_table;
    let choose = format!("id:plan-checks-{journey}-table-button");
    let choose = [&*choose, "On the road"];
    assert_eq!(table(&mut shell).as_deref(), Some(""));
    shell.click_through(&choose);
    assert_eq!(table(&mut shell).as_deref(), Some("road"));
    shell.click("Undo change to table “On the road” · Day 1 · Travel (event 2)");
    assert_eq!(table(&mut shell).as_deref(), Some(""));
    shell.click_through(&choose);
    shell.click("How long");
    shell.press("end");
    shell.type_text("d");
    shell.press("enter");
    assert_eq!(event(&mut shell).duration, "2d");
    shell.expect_contains("= 2 days · Day 1 to Day 3, 00:00");
    let roll = format!("id:plan-checks-{journey}-roll-0");
    shell.click(&roll);
    assert_eq!(event(&mut shell).checks.len(), 1);
    shell.click("Undo roll 1 travel check · Day 1 · Travel (event 2)");
    assert!(event(&mut shell).checks.is_empty());
    shell.click(&roll);
    let top = shell.page_scroll();
    shell.type_in("Enter a roll for Day 2", "19");
    shell.press("enter");
    assert_eq!(event(&mut shell).checks.len(), 2);
    assert_eq!(
        shell.page_scroll(),
        top,
        "an act on the open row keeps its place"
    );
    shell.capture("travel-checks__01-travel-checks-rolled__1200x800");
    shell.click("Plan “Shrine of Cinders” for Day 2");
    shell.expect_in_note("[[Shrine of Cinders]] <!--", "the line names its check");
    let start = "Start fight: Shrine of Cinders";
    shell.expect_focus(start);
    let button = shell.expect_unclipped(start);
    let undo = shell.expect_unclipped("Undo add Shrine of Cinders · Day 2 · Travel (event 2)");
    assert!(button.bottom() <= undo.top() || undo.bottom() <= button.top());
    let picture =
        shell.capture_pixels("travel-checks-plan__04-plan-answer-in-session-plan__1200x800");
    shell.expect_ring_color(&picture, start, crate::gui::theme::colors().on_accent);
    shell.click("Clear the check for Day 2");
    assert_eq!(event(&mut shell).checks.len(), 1);
    shell.replace_in("Enter a roll for Day 2", "16");
    shell.press("enter");
    shell.click("Plan “Goblin Wave” for Day 2");
    let edit = "Edit group Goblin Wave";
    shell.expect_focus(edit);
    let picture = shell.capture_pixels("travel-checks-plan__05-plan-group__1200x800");
    shell.expect_ring_color(&picture, edit, crate::gui::theme::colors().focus);
}

fn check_with_links(shell: &mut Shell, words: &str) -> String {
    let (journey, _) = checks_on_the_road(shell, [0]);
    let check = crate::timeline::Check::new(0, words.to_owned());
    let mark = crate::timeline::checks::RoadMark::new(&journey, &check).unwrap();
    shell.update_and_notify(|root| {
        let book = &mut root.app.timeline;
        book.edit_event(&journey, |event| event.checks = vec![check]);
        book.save();
    });
    shell.click("Travel");
    mark.comment()
}

#[test]
fn every_link_in_a_check_keeps_its_travel_day() {
    let views = crate::gui::harness::layouts("plan-more-links", Seed::Campaign, |shell| {
        more_fights(shell, &[("Patrol", 5)]);
        let words = "17 · [[Patrol 1]] [[Patrol 2]] [[Patrol 3]] [[Patrol 4]] [[Patrol 5]]";
        let mark = check_with_links(shell, words);
        let more = "More to plan for Day 1";
        assert!(shell.has_target(more), "every linked fight can be planned");
        for n in 1..=3 {
            shell.click(&format!("Plan “Patrol {n}” for Day 1"));
        }
        assert_eq!(note_words(shell).matches(&mark).count(), 3);
        shell.click(more);
        shell.expect_unclipped(Query::menu("Plan “Patrol 4”"));
        shell.expect_unclipped(Query::menu("Plan “Patrol 5”"));
        shell.capture_layout("plan-more-links");
        for n in 1..=3 {
            shell.expect_words(&format!("“Patrol {n}” is in the plan"));
        }
        let view = shell.note_view().size;
        shell.press("home enter");
        shell.expect_in_note(
            &format!("[[Patrol 4]] {mark}"),
            "the fourth fight keeps the check",
        );
        shell.expect_focus("Start fight: Patrol 4");
        if shell.size().width >= px(1920.) {
            let previous = shell.expect_unclipped("Start fight: Patrol 2");
            let bar = shell.expect_unclipped("Window results");
            assert!(!bar.intersects(&previous), "{bar:?} over {previous:?}");
        }
        shell.click(more);
        shell.expect_words("Already in the plan.");
        shell.capture_layout("plan-more-links-remaining");
        shell.press("home enter");
        shell.expect_in_note(&format!("[[Patrol 5]] {mark}"), "skip the one in the plan");
        assert_eq!(note_words(shell).matches(&mark).count(), 5);
        view
    });
    assert!(views.minimum.height < views.narrow.height, "{views:?}");
    assert!(views.minimum.width < views.compact.width, "{views:?}");
    assert!(views.desktop.height < views.tall.height, "{views:?}");
}

#[test]
fn more_ends_the_file_choices_before_the_next_fight() {
    let views = crate::gui::harness::layouts("plan-mixed-links", Seed::Campaign, |shell| {
        more_fights(shell, &[("Patrol", 4)]);
        add_toll_houses(shell);
        let words = "17 · [[Patrol 1]] [[Patrol 2]] [[Patrol 3]] [[Toll House]] [[Patrol 4]]";
        let mark = check_with_links(shell, words);
        let view = shell.note_view().size;
        let more = "More to plan for Day 1";
        for host in ["plan", "timeline"] {
            if host == "timeline" {
                let id = timeline_events(shell).last().unwrap().id.clone();
                shell.click(&format!("id:plan-event-timeline-{id}"));
            }
            shell.click(more);
            shell.expect_words("Choose a file for “Toll House”");
            let [north, south] = ["North", "South"].map(|bank| {
                let file = format!("Encounters/{ROADS}/{bank} bank/Toll House.md");
                shell.expect_unclipped(Query::menu(&file))
            });
            let next = shell.expect_unclipped(Query::menu("Plan “Patrol 4”"));
            shell.capture_layout(&format!("{host}-mixed-file-choices"));
            assert!(
                next.top() - south.bottom() > south.top() - north.bottom(),
                "{host}: {next:?} is a separate action after {north:?} and {south:?}"
            );
            if host == "plan" {
                shell.press("escape");
            } else {
                shell.press("end enter");
                shell.expect_in_note(
                    &format!("[[Patrol 4]] {mark}"),
                    "the next fight keeps its check",
                );
            }
        }
        view
    });
    assert!(views.minimum.width < views.compact.width, "{views:?}");
    assert!(views.minimum.height < views.narrow.height, "{views:?}");
    assert!(views.desktop.height < views.tall.height, "{views:?}");
}

#[test]
fn a_check_with_two_files_plans_only_the_chosen_fight() {
    for host in ["plan", "timeline"] {
        let mut shell = Shell::sized(&format!("plan-choose-{host}"), Seed::Campaign, 960., 640.);
        add_toll_houses(&mut shell);
        let mark = check_with_links(&mut shell, "17 · [[Toll House]] by [[The river]]");
        flush(&mut shell);
        let path = session_file(&mut shell);
        if host == "timeline" {
            let id = timeline_events(&mut shell).last().unwrap().id.clone();
            shell.click(&format!("id:plan-event-timeline-{id}"));
        }
        let pick = "Day 1 · Choose a file for “Toll House”";
        assert!(
            shell.has_target(pick),
            "the DM must be able to choose the file"
        );
        shell.expect_no_target("Day 1 · Choose a file for “The river”", "an unrelated link");
        shell.screen_reader();
        shell.accessible("Button", pick);
        let trigger = shell.expect_unclipped(pick);
        let drawn = shell.drawn_in(trigger);
        shell.capture_step(&format!("check-link-{host}"));
        assert!(drawn.contains("Toll House"), "{host} shows {drawn:?}");
        shell.click(pick);
        shell.expect_words("Choose a file for “Toll House”");
        let banks =
            ["North", "South"].map(|bank| format!("Encounters/{ROADS}/{bank} bank/Toll House.md"));
        for file in &banks {
            shell.expect_unclipped(Query::menu(file));
        }
        shell.capture_step(&format!("check-choose-{host}"));
        // A sync replaces both files at their original paths with different IDs.
        let root = shell.campaign().path.clone();
        let replaced = banks.clone();
        shell.press("home");
        shell.update_then_press(
            move |view, _, _| {
                for file in replaced {
                    let path = root.join(file);
                    let words = fs::read_to_string(&path).unwrap();
                    fs::write(path, fight_copy(&words, "Toll House")).unwrap();
                }
                read_fights(&mut view.app);
            },
            "enter",
        );
        shell.expect_contains("is no longer in the campaign, or it changed");
        assert!(!fs::read_to_string(&path).unwrap().contains(&mark));
        shell.click(pick);
        shell.click(Query::menu(&banks[1]));
        let south = banks[1].strip_suffix(".md").unwrap();
        let line = format!("[[{south}|Toll House]] {mark}");
        let note = fs::read_to_string(&path).unwrap();
        assert!(
            note.contains(&line) && !note.contains("North bank"),
            "{note}"
        );
        if host == "plan" {
            shell.expect_focus("Start fight: Toll House");
        }
        shell.click(pick);
        shell.expect_words("Already in the plan.");
        shell.press("home enter");
        let note = fs::read_to_string(&path).unwrap();
        assert_eq!(note.matches(&mark).count(), 2, "{note}");
        assert!(
            note.contains(&line) && note.contains("North bank"),
            "{note}"
        );
    }
}

fn ready_planned_fight(shell: &mut Shell) -> Uuid {
    use crate::encounter_run::Command;
    shell.update_and_notify(|root| {
        let run = root.app.encounters.run_mut().unwrap();
        for index in 0..run.state().participants.len() {
            run.apply(Command::Initiative(index, Some(20 - index as i64)))
                .unwrap();
        }
    });
    shell.read_run(|run| run.id())
}

/// A fight started outside the plan still completes the same line if the DM reorders it.
#[test]
fn the_first_free_fight_stays_with_its_directions() {
    let window = "fight-in-the-morning";
    let mut shell = Shell::new(window, Seed::Campaign);
    plan_open(&mut shell, TITLE);
    expect_fights(&mut shell);
    set_plan_text(&mut shell, &format!("{DAWN}{DUSK}"));
    flush(&mut shell);
    let session = shell.selected_session().unwrap();
    shell.play_shown(session);
    crate::gui::pages::run::tests_open::start(&mut shell, "Encounters/Shrine of Cinders.md");
    let id = ready_planned_fight(&mut shell);
    let choice = |shell: &mut Shell| {
        shell.read_app(|app| {
            let runs = app.encounters.saved_runs();
            let run = runs.open().unwrap();
            assert_eq!(run.id, Some(id));
            run.plan.clone()
        })
    };
    assert!(choice(&mut shell).is_none());
    shell.click("Start round 1");
    shell.settle();
    let place = choice(&mut shell).expect("round one must keep the first free line");
    assert_eq!(place.session, session);
    shell.press("ctrl-z");
    shell.settle();
    shell.expect_unclipped("Start round 1");
    assert!(choice(&mut shell).is_none());
    shell.press("ctrl-shift-z");
    shell.settle();
    assert_eq!(choice(&mut shell).as_ref(), Some(&place));
    shell.click_through(&[
        "Fight menu",
        "End fight…",
        "id:run-end-confirm",
        "Close fight",
    ]);
    let mut shell = shell.reopen(window);
    expect_fights(&mut shell);
    shell.click("Session");
    if !shell.read_app(|app| app.sessions.agenda_open()) {
        shell.click("Events");
    }
    let reversed = format!("{DUSK}{DAWN}");
    shell.replace_in_note(&format!("{DAWN}{DUSK}"), &reversed);
    flush(&mut shell);
    shell.settle();
    let row = |item: &str| {
        let line = RowId::Item {
            words: item.trim_end().to_owned(),
            nth: 0,
        };
        format!("id:plan-menu-button-{}", line.key(0))
    };
    shell.expect_unclipped(&row(DUSK));
    shell.expect_no_target(&row(DAWN), "the morning fight has been played");
    shell.expect_in_note(&reversed, "the DM can still reorder the plan");
}

fn edit_planned_fight(shell: &mut Shell, menu: &str) -> std::path::PathBuf {
    shell.click_through(&[menu, "Edit encounter"]);
    shell.update_and_notify(|root| root.app.encounters.set_count("actor_cultist_1", &Ok(3)));
    shell.click("Back to session");
    shell
        .campaign()
        .path
        .join("Encounters/Shrine of Cinders.md")
}

fn interrupt_start(shell: &mut Shell, menu: &str, start: &[&str]) -> String {
    let file = edit_planned_fight(shell, menu);
    let outside = fs::read_to_string(&file).unwrap() + "\nA different watch.\n";
    fs::write(&file, &outside).unwrap();
    shell.click_through(start);
    shell.expect_unclipped("Use disk version");
    outside
}

#[test]
fn a_planned_fight_waits_for_the_group_file_choice() {
    let mut shell = Shell::new("plan-group-delete", Seed::OwnedGroups);
    plan_open(&mut shell, TITLE);
    expect_fights(&mut shell);
    set_plan_text(&mut shell, DUSK);
    flush(&mut shell);
    let session = shell.selected_session().unwrap();
    let file = shell
        .campaign()
        .path
        .join("Encounter Groups/Shrine Reserve.md");
    let original = fs::read(&file).unwrap();
    splat_campaign::file_batch::trash::set_test_trash(Default::default());
    shell.click_through(&["More actions for Shrine of Cinders", "Edit encounter"]);
    shell.scroll_into_view("More actions for Shrine Reserve");
    shell.click_through(&[
        "More actions for Shrine Reserve",
        "Delete group",
        "Back to session",
        "Start fight: Shrine of Cinders",
    ]);
    shell.settle();
    assert!(
        file.exists(),
        "starting from a parked draft must ask before deletion"
    );
    assert_eq!(fs::read(&file).unwrap(), original);
    assert!(!shell.read_app(|app| app.encounters.has_run()));
    shell.expect_unclipped("Keep the file");
    shell.expect_unclipped("Delete for good");
    shell.capture("plan-group-delete__confirm__1200x800");
    shell.click("Delete for good");
    shell.settle();
    assert_eq!(shell.page(), Page::Run);
    assert!(!file.exists());
    shell.read_run(|run| assert_eq!(run.page.setup_session, Some(session)));
    assert_eq!(
        shell.read_app(|app| {
            let runs = app.encounters.saved_runs();
            runs.open()?.plan.as_ref().map(|line| line.session)
        }),
        Some(session)
    );
}

#[test]
fn a_planned_fight_retry_layout() {
    let views = crate::gui::harness::layouts("plan-retry", Seed::Campaign, |shell| {
        plan_open(shell, TITLE);
        expect_fights(shell);
        set_plan_text(shell, DUSK);
        flush(shell);
        interrupt_start(
            shell,
            "More actions for Shrine of Cinders",
            &["Start fight: Shrine of Cinders"],
        );
        shell.click_through(&["Overwrite with my draft", "Replace file"]);
        shell.expect_unclipped("Back to session");
        shell.expect_words("Return to Session to start the fight from its plan line.");
        shell.expect_no_target("Start fight", "only the plan still knows the line");
        shell.capture_layout("plan-retry");
        // The roster scrolls. Even in the lowest window the note starts in view.
        let (field, view) = Query::from("Read-aloud and notes").control();
        assert!(view.contains(&field.origin));
        if field.bottom() > view.bottom() {
            let at = shell.expect_text("Encounter loot".into()).center();
            let down = gpui::ScrollDelta::Pixels(gpui::point(px(0.), -field.size.height));
            shell.scroll(at, down, Default::default());
        }
        let notes = shell.expect_unclipped("Read-aloud and notes");
        let adds = shell.whole_rows("add:");
        change_note_outside(shell, |_, text| text.replace("at dusk", "at dawn"));
        shell.click("Back to session");
        shell.expect_contains("The plan line changed.");
        let start = "Start fight: Shrine of Cinders";
        shell.expect_unclipped(start);
        assert!(!shell.focused_names().iter().any(|name| name == start));
        assert!(!shell.read_app(|app| app.encounters.has_run()));
        (notes, adds)
    });
    assert!(
        views.full_4k.0.top() < views.compact.0.top(),
        "the notes fit beside the roster"
    );
    assert!(
        views.desktop.1 > views.compact.1 && views.tall.1 > views.desktop.1,
        "the finder shows more participants at once"
    );
}

/// Play the second day by choice or while the first day already holds a setup.
#[test]
fn a_planned_fight_keeps_its_day() {
    play_on_day_two("plan-fight-on-day-two", FightRoute::Plan);
    play_on_day_two("plan-retry-day-two", FightRoute::Conflict);
    play_on_day_two("plan-discard-day-two", FightRoute::Discard);
    play_on_day_two("screen-undo-day-two", FightRoute::UndoDiscard);
    play_on_day_two("plan-write-day-two", FightRoute::WriteFailed);
    play_on_day_two(
        "encounters-day-after-restart",
        FightRoute::EncountersAfterRestart,
    );
    play_on_day_two("encounters-first-free-day", FightRoute::Encounters);
    play_on_day_two("encounters-delete-setup", FightRoute::DeleteSetup);
}

#[derive(PartialEq, Eq)]
enum FightRoute {
    Plan,
    Conflict,
    Discard,
    UndoDiscard,
    WriteFailed,
    Encounters,
    EncountersAfterRestart,
    DeleteSetup,
}

fn checks_on_the_road<const N: usize>(
    shell: &mut Shell,
    hours: [u64; N],
) -> (String, [crate::timeline::Check; N]) {
    use crate::timeline::Check;
    expect_fights(shell);
    new_session_on_page(shell, "The Crossing");
    plan_travel_on_new_day(shell);
    let journey = timeline_events(shell).last().unwrap().id.clone();
    let checks = hours.map(|at| Check::new(at, "19 · [[Shrine of Cinders]]".into()));
    shell.update_and_notify(|root| {
        let book = &mut root.app.timeline;
        book.edit_event(&journey, |event| {
            event.duration = "2 days".into();
            event.checks = checks.to_vec();
        });
        book.save();
    });
    (journey, checks)
}

fn plan_on_the_road<const N: usize>(shell: &mut Shell, hours: [u64; N]) -> (String, String) {
    use crate::timeline::checks::RoadMark;
    let (journey, checks) = checks_on_the_road(shell, hours);
    shell.click("Travel");
    let plan: String = checks
        .iter()
        .map(|check| {
            let mark = RoadMark::new(&journey, check).unwrap();
            format!("- [[Shrine of Cinders]] {}\n", mark.comment())
        })
        .collect();
    set_plan_text(shell, &plan);
    flush(shell);
    shell.settle();
    (journey, plan)
}

fn expect_setup_day(shell: &mut Shell, day: usize) {
    expect_setup_when(shell, &format!("Day {day}"));
}

fn expect_setup_when(shell: &mut Shell, when: &str) {
    shell.settle();
    let name = format!("Session 1: The Crossing · {when} · Travel");
    let day = shell.expect_unclipped(Query::under("run-setup-session", &name));
    assert_eq!(shell.drawn_in(day), format!("Session 1 · {when}"));
    let begin = shell.expect_unclipped("Start round 1");
    assert!(!day.intersects(&begin));
}

/// Plan adds the later check first in the note. Only an explicit choice takes the second line.
#[test]
fn setup_shows_the_day_round_one_will_use() {
    setup_on_the_road("plan-setup-day", [0, 24], ["Day 1", "Day 2"]);
    setup_on_the_road(
        "plan-setup-watch",
        [8, 16],
        ["Day 1, 08:00", "Day 1, 16:00"],
    );
}

fn setup_on_the_road(tag: &str, [early, late]: [u64; 2], [first, second]: [&str; 2]) {
    let views = crate::gui::harness::layouts(tag, Seed::Campaign, |shell| {
        let (journey, checks) = checks_on_the_road(shell, [early, late]);
        shell.click("Travel");
        for (check, when) in checks.into_iter().zip([first, second]) {
            shell.expect_target(&format!("Clear the check for {when}"), "each saved roll");
            shell.expect_target(
                &format!("Plan “Shrine of Cinders” for {when}"),
                "each offer",
            );
            let plan = format!(
                "id:plan-checks-{journey}-plan-Shrine of Cinders-{}",
                check.label
            );
            shell.click(&plan);
        }
        shell.click("Travel");
        let note = note_words(shell);
        let place = |hour| note.find(&format!(" at={hour} ")).unwrap();
        assert!(place(late) < place(early));
        let compact = shell.size() == gpui::size(px(1200.), px(800.));
        if compact {
            for (number, when) in [(1, second), (2, first)] {
                shell.scroll_into_view(&format!("Start fight: {number} · Shrine of Cinders"));
                shell.expect_contains(&format!("{when} · Travel"));
            }
            shell.capture_step(&format!("{tag}__plan"));
        }
        let session = shell.selected_session().unwrap();
        shell.play_shown(session);
        let sync = |shell: &mut Shell, another: bool| {
            let file = session_file(shell);
            let copy = file.with_file_name("Synced copy.md");
            let also = if another {
                fs::copy(&file, &copy).unwrap();
                vec![copy]
            } else {
                fs::remove_file(&copy).unwrap();
                vec![]
            };
            check_files(shell);
            let note = shell.session_named("The Crossing").unwrap();
            assert_eq!((note.path, note.also), (file, also));
        };
        if compact {
            sync(shell, true);
        }
        shell.click_through(&["Encounters", "Start fight for Shrine of Cinders"]);
        let run = ready_planned_fight(shell);
        // Setup can open with two files, or a sync can bring a copy while it is open.
        if compact {
            shell.expect_words("Session 1");
            sync(shell, false);
            expect_setup_when(shell, second);
            sync(shell, true);
            shell.expect_words("Session 1");
            shell.expect_unclipped(Query::under("run-setup-session", "Session 1: The Crossing"));
            shell.capture_step(&format!("{tag}__copies"));
            sync(shell, false);
        }
        expect_setup_when(shell, second);
        shell.capture_layout(tag);
        let (_, roster) = Query::from("Name of Brannoch Vale").control();
        if compact {
            let file = shell.read_app(|app| app.timeline.path().unwrap().to_owned());
            let start = |shell: &mut Shell, run, hour| {
                shell.click("Start round 1");
                shell.settle();
                let events = crate::timeline::parse(&fs::read_to_string(&file).unwrap()).unwrap();
                let fight = events.iter().find(|event| event.run == Some(run)).unwrap();
                assert_eq!(fight.session, Some(session));
                let within = fight.within.as_ref().expect("a fight on the road");
                assert_eq!((&within.journey, within.at), (&journey, hour));
            };
            start(shell, run, late);
            shell.press("ctrl-z");
            shell.settle();
            close_planned_setup(shell);
            shell.click("Start fight: 2 · Shrine of Cinders");
            let chosen = ready_planned_fight(shell);
            expect_setup_when(shell, first);
            shell.capture_step(&format!("{tag}__chosen"));
            start(shell, chosen, early);
        }
        roster.size
    });
    assert!(views.narrow.height > views.minimum.height);
    assert!(views.desktop.width > views.compact.width);
    assert!(views.tall.height > views.desktop.height);
}

/// Setup reads the disk plan during a conflict or write failure, then follows the accepted order.
#[test]
fn setup_follows_the_session_plan_after_overwrite() {
    change_setup_plan("plan-setup-overwrite", true);
}

#[test]
fn setup_follows_the_session_plan_after_a_failed_save() {
    change_setup_plan("plan-setup-retry", false);
}

fn change_setup_plan(name: &str, overwrite: bool) {
    let mut shell = Shell::sized(name, Seed::Campaign, 1920., 1080.);
    let (journey, plan) = plan_on_the_road(&mut shell, [24, 0]);
    let session = shell.selected_session().unwrap();
    shell.play_shown(session);
    shell.click_through(&["Encounters", "Start fight for Shrine of Cinders"]);
    let run = ready_planned_fight(&mut shell);
    shell.press("ctrl-j");
    expect_setup_day(&mut shell, 2);

    let (late, early) = plan.trim_end().split_once('\n').unwrap();
    let reversed = format!("{early}\n{late}\n");
    shell.replace_in_note(&plan, &reversed);
    expect_setup_day(&mut shell, 1);
    if overwrite {
        edit_on_disk_then_flush(&mut shell);
        assert!(conflict(&mut shell));
        expect_setup_day(&mut shell, 2);
        shell.click_through(&["Compare changes", "Overwrite with my draft"]);
    } else {
        fail_writes(&mut shell, true);
        shell.update_and_notify(|root| root.app.sessions.flush());
        fail_writes(&mut shell, false);
        shell.settle();
        shell.expect_contains("Disk is full.");
        expect_setup_day(&mut shell, 2);
        shell.click("Try to save again");
    }
    assert!(saved(&mut shell).contains(&reversed));
    expect_setup_day(&mut shell, 1);
    shell.click("Start round 1");
    shell.settle();
    let file = shell.read_app(|app| app.timeline.path().unwrap().to_owned());
    let events = crate::timeline::parse(&fs::read_to_string(file).unwrap()).unwrap();
    let fight = events.iter().find(|event| event.run == Some(run)).unwrap();
    let within = fight.within.as_ref().expect("a fight on the road");
    assert_eq!((&within.journey, within.at), (&journey, 0));
}

fn play_on_day_two(window: &str, from: FightRoute) {
    let mut shell = Shell::new(window, Seed::Campaign);
    let (journey, plan) = plan_on_the_road(&mut shell, [0, 24]);
    let session = shell.selected_session().unwrap();
    let item_at = |index| {
        let row = RowId::Item {
            words: plan.lines().nth(index).unwrap().to_owned(),
            nth: 0,
        };
        row.key(0)
    };
    let action_at = |index| format!("id:plan-action-{}", item_at(index));
    let waiting = if matches!(
        from,
        FightRoute::Conflict
            | FightRoute::Discard
            | FightRoute::UndoDiscard
            | FightRoute::WriteFailed
    ) {
        let menu = format!("id:plan-menu-button-{}", item_at(1));
        let retry = |shell: &mut Shell| {
            shell.expect_words("Return to Session to start the fight from its plan line.");
            shell.expect_no_target("Start fight", "an editor start could use Day 1");
            shell.expect_no_target("Save and start", "a draft must also keep Day 2");
            shell.expect_unclipped("Back to session");
        };
        let (file, outside) = if from == FightRoute::WriteFailed {
            let file = edit_planned_fight(&mut shell, &menu);
            let before = fs::read_to_string(&file).unwrap();
            let folder = file.parent().unwrap();
            let kept = fs::metadata(folder).unwrap().permissions();
            let locked = std::os::unix::fs::PermissionsExt::from_mode(0o555);
            fs::set_permissions(folder, locked).unwrap();
            shell.click(&action_at(1));
            fs::set_permissions(folder, kept).unwrap();
            assert!(shell.read_app(|app| app.encounters.save_error().is_some()));
            assert!(shell.read_app(|app| app.encounters.encounter_dirty()));
            retry(&mut shell);
            shell.capture_step("plan-retry-day-two__write-failed");
            shell.open_draft("Shrine of Cinders · Encounters");
            retry(&mut shell);
            (file, before)
        } else {
            let outside = if from == FightRoute::UndoDiscard {
                interrupt_start(
                    &mut shell,
                    &menu,
                    &["DM screen", "Start fight for 2 · Shrine of Cinders"],
                )
            } else {
                interrupt_start(&mut shell, &menu, &[&action_at(1)])
            };
            let file = shell
                .campaign()
                .path
                .join("Encounters/Shrine of Cinders.md");
            if from == FightRoute::Conflict {
                shell.capture("plan-retry-day-two__01-conflict__1200x800");
            }
            shell.click("Use disk version");
            retry(&mut shell);
            if from == FightRoute::Conflict {
                shell.capture("plan-retry-day-two__02-resolved__1200x800");
            } else {
                shell.update_and_notify(|root| {
                    root.app.encounters.set_count("actor_cultist_1", &Ok(3))
                });
                shell.click("Discard");
                assert!(!shell.read_app(|app| app.encounters.encounter_dirty()));
                retry(&mut shell);
                if from == FightRoute::UndoDiscard {
                    shell.click("Undo discard of Shrine of Cinders");
                    assert!(shell.read_app(|app| app.encounters.encounter_dirty()));
                    retry(&mut shell);
                    shell.capture_step("plan-retry-day-two__undo");
                } else {
                    shell.capture_step("plan-retry-day-two__discard");
                }
            }
            (file, outside)
        };
        assert!(!shell.read_app(|app| app.encounters.has_run()));
        assert_eq!(fs::read_to_string(file).unwrap(), outside);
        shell.click("Back to session");
        shell.expect_focus(&action_at(1));
        if from == FightRoute::Conflict {
            let picture = shell.capture_pixels("plan-retry-day-two__03-chosen__1200x800");
            shell.expect_ring_color(&picture, &action_at(1), crate::gui::theme::colors().focus);
        }
        shell.press("enter");
        None
    } else if from != FightRoute::Plan {
        let id = pause_planned_setup(&mut shell, 1, 12);
        shell.click_through(&["Play session", "Encounters"]);
        let menu = shell.read_app(|app| {
            let paused = app
                .encounters
                .paused_runs()
                .find(|run| run.id == Some(id))
                .unwrap();
            format!("id:menu:{}", paused.path.display())
        });
        shell.click_starting(&menu);
        shell.click("Start another fight");
        assert!(shell.read_app(|app| app.encounters.saved_runs().open().unwrap().plan.is_none()));
        Some(id)
    } else {
        shell.click(&action_at(1));
        None
    };
    assert_eq!(shell.page(), Page::Run);
    let id = ready_planned_fight(&mut shell);
    if matches!(from, FightRoute::Encounters | FightRoute::DeleteSetup) {
        assert_eq!(shell.read_app(|app| app.sessions.in_play()), Some(session));
    } else {
        shell = shell.reopen(window);
        shell.show_page(Page::Run);
    }
    assert_eq!(shell.read_run(|run| run.id()), id);
    if from != FightRoute::EncountersAfterRestart {
        expect_setup_day(&mut shell, 2);
    }
    shell.click("Start round 1");
    shell.settle();
    if from == FightRoute::EncountersAfterRestart {
        assert!(
            !timeline_events(&mut shell)
                .iter()
                .any(|event| event.run == Some(id)),
            "the fight must wait for the session choice"
        );
        shell.expect_focus("id:fight-session-cancel");
        shell.expect_unclipped("Resume session");
        shell.click("Resume session");
        shell.settle();
        assert_eq!(shell.explicit_play(), Some(session));
    }
    let taken = shell.read_app(|app| {
        let runs = app.encounters.saved_runs();
        runs.open().unwrap().plan.clone().expect("the Day 2 line")
    });
    assert_eq!(taken.session, session);
    let fought = |shell: &mut Shell| {
        let events = timeline_events(shell);
        let fight = events.iter().find(|event| event.run == Some(id)).unwrap();
        assert_eq!(fight.session, Some(session), "{window}");
        let within = fight.within.as_ref().expect("a fight on the road");
        assert_eq!((&within.journey, within.at), (&journey, 24));
    };
    fought(&mut shell);
    shell.click_through(&[
        "Fight menu",
        "End fight…",
        "id:run-end-confirm",
        "Close fight",
    ]);
    let mut shell = shell.reopen(window);
    expect_fights(&mut shell);
    fought(&mut shell);
    shell.click("Session");
    if !shell.read_app(|app| app.sessions.agenda_open()) {
        shell.click("Events");
    }
    let action = if waiting.is_some() {
        "Resume fight: Shrine of Cinders"
    } else {
        "Start fight: Shrine of Cinders"
    };
    shell.scroll_into_view(action);
    let button = shell.expect_unclipped(action);
    assert_eq!(button, shell.expect_unclipped(&action_at(0)), "{window}");
    if waiting.is_some() {
        shell.expect_contains("Setup · Paused");
    } else {
        shell.expect_contains("Day 1 · Travel");
    }
    shell.expect_in_note(&plan, "starting a fight never rewrites the plan");
    if from == FightRoute::DeleteSetup {
        shell.click_through(&[
            &format!("id:plan-menu-button-{}", item_at(0)),
            "Delete the saved fight",
        ]);
        shell.settle();
        fought(&mut shell);
        assert!(
            !shell.has_target(&action_at(1)),
            "deleting a setup made the played Day 2 pending again"
        );
        let remaining = shell.expect_unclipped("Start fight: Shrine of Cinders");
        assert_eq!(remaining, shell.expect_unclipped(&action_at(0)), "{window}");
        shell.expect_contains("Day 1 · Travel");
        shell.expect_in_note(&plan, "deleting a setup keeps the plan intact");
    }
    if shell.has_target("End play") {
        shell.click("End play");
    }
    new_session(&mut shell, "The far bank");
    if !shell.read_app(|app| app.sessions.agenda_open()) {
        shell.click("Events");
    }
    shell.click("Carry over");
    let carried = note_words(&mut shell);
    assert!(carried.contains(plan.lines().next().unwrap()), "{carried}");
    assert!(!carried.contains(plan.lines().nth(1).unwrap()), "{carried}");
    if matches!(
        from,
        FightRoute::Encounters | FightRoute::EncountersAfterRestart
    ) {
        let id = waiting.expect("the Day 1 setup");
        let next = shell.selected_session().unwrap();
        assert_ne!(next, session);
        shell.click(action);
        shell.expect_focus("id:fight-session-cancel");
        assert!(!shell.read_app(|app| app.encounters.has_run()));
        shell.click("Use Session 2");
        assert_eq!(shell.explicit_play(), Some(next));
        assert_eq!(shell.read_run(|run| run.id()), id);
    }
}

fn close_planned_setup(shell: &mut Shell) {
    shell.click_through(&["Fight menu", "Close fight", "Session"]);
    if !shell.read_app(|app| app.sessions.agenda_open()) {
        shell.click("Events");
    }
}

fn pause_planned_setup(shell: &mut Shell, n: usize, initiative: i64) -> Uuid {
    use crate::encounter_run::Command;
    shell.click(&format!("Start fight: {n} · Shrine of Cinders"));
    assert_eq!(shell.page(), Page::Run);
    shell.update_and_notify(|root| {
        let run = root.app.encounters.run_mut().unwrap();
        run.apply(Command::Initiative(0, Some(initiative))).unwrap();
    });
    let id = shell.read_run(|run| run.id());
    close_planned_setup(shell);
    id
}

/// Two paused setups of the same encounter, distinguished by their nested directions.
#[test]
fn two_setups_keep_their_plan_lines() {
    const SAME: &str = "- [[Shrine of Cinders]]\n";
    let cases = [
        (DAWN, DUSK),
        (
            "- At dawn\n  - [[Shrine of Cinders]]\n",
            "- At dusk\n  - [[Shrine of Cinders]]\n",
        ),
        (
            "### Dawn\n#### Gate\n- [[Shrine of Cinders]]\n",
            "### Dusk\n#### Gate\n- [[Shrine of Cinders]]\n",
        ),
        (
            "- [[Shrine of Cinders]] ^dawn\n",
            "- [[Shrine of Cinders]] Wait ^dusk\n",
        ),
        (
            "- [[Shrine of Cinders]]\n  - [ ] Ring the bell\n",
            "- [[Shrine of Cinders]]\n  - [ ] Read the warning\n",
        ),
        (SAME, SAME),
    ];
    for (case, (morning, evening)) in cases.into_iter().enumerate() {
        let mut shell = Shell::new(&format!("plan-pause-twice-{case}"), Seed::Campaign);
        plan_open(&mut shell, TITLE);
        let plan = format!("{morning}{evening}");
        set_plan_text(&mut shell, &plan);
        let dusk = pause_planned_setup(&mut shell, 2, 7);
        let dawn = pause_planned_setup(&mut shell, 1, 12);
        assert_ne!(dusk, dawn, "starting dawn left the other setup paused");
        if morning == evening {
            // One identical line is gone. Neither old setup gets the remaining line.
            shell.replace_in_note(&plan, SAME);
            shell.expect_unclipped("Start fight: Shrine of Cinders");
            if shell.has_target("End play") {
                shell.click("End play");
            }
            shell.click("DM screen");
            shell.resize(1920., 1080.);
            let session = shell.selected_session().unwrap();
            let label = shell.read_app(|app| app.sessions.gv_name_of(session).unwrap());
            let (count, paths) = shell.read_app(|app| {
                let files = app.encounters.saved_files();
                let paths =
                    [dawn, dusk].map(|id| files.display_path(&files.unique(id).unwrap().path));
                (app.encounters.paused_runs().count(), paths)
            });
            shell.click(&format!("Paused fights {count}"));
            for path in paths {
                let row = format!("Shrine of Cinders · {label} · {path}");
                shell.expect_unclipped(Query::menu(&row));
            }
            continue;
        }
        let moved = format!("{evening}{morning}")
            .replace("Wait ^dusk", "Hide ^dusk")
            .replace("[ ] Read", "[x] Read");
        shell.replace_in_note(&plan, &moved);
        for (n, expected) in [(1, dusk), (2, dawn)] {
            let resume = format!("Resume fight: {n} · Shrine of Cinders");
            shell.expect_unclipped(&resume);
            shell.click(&resume);
            assert_eq!(shell.read_run(|run| run.id()), expected);
            close_planned_setup(&mut shell);
        }
        if case == 0 {
            let session = shell.selected_session().unwrap();
            let label = shell.read_app(|app| app.sessions.gv_name_of(session).unwrap());
            if shell.has_target("End play") {
                shell.click("End play");
            }
            shell.click("DM screen");
            shell.screen_reader();
            let count = shell.read_app(|app| app.encounters.paused_runs().count());
            let wide = format!("Paused fights {count}");
            for (width, menu, prefix) in [
                (1920., wide.as_str(), ""),
                (960., "More actions for this session", "Resume fight · "),
            ] {
                shell.resize(width, 1080.);
                shell.click(menu);
                let name = |n| format!("{prefix}{n} · Shrine of Cinders · {label}");
                for n in 1..=2 {
                    let row = name(n);
                    shell.expect_unclipped(Query::menu(&row));
                    let tree = shell.accessibility_tree();
                    assert!(
                        tree["nodes"].as_object().unwrap().values().any(|node| {
                            let aria = &node["aria"];
                            aria["role"] == "MenuItem"
                                && aria["label"]
                                    .as_str()
                                    .is_some_and(|text| text.starts_with(&format!("{row}. Setup")))
                        }),
                        "{row}"
                    );
                }
                let [first, second] = [1, 2].map(|n| shell.expect_unclipped(Query::menu(&name(n))));
                assert!(
                    first.bottom() <= second.top(),
                    "setups follow the new plan order"
                );
                shell.capture_step("paused-plan-choices");
                if prefix.is_empty() {
                    shell.press("escape");
                } else {
                    shell.click(Query::menu(&name(1)));
                    assert_eq!(shell.read_run(|run| run.id()), dusk, "first after the move");
                }
            }
        }
    }
}

fn split_planned_copy(shell: &mut Shell) -> Uuid {
    new_session_on_page(shell, "Ford");
    set_plan_text(shell, &format!("{DAWN}{DUSK}"));
    flush(shell);
    separate_copy(shell)
}

fn separate_copy(shell: &mut Shell) -> Uuid {
    let file = session_file(shell);
    let copy = file.with_file_name("Second.md");
    fs::copy(&file, &copy).unwrap();
    shell.refresh_sessions();
    shell.click("Make Second.md a separate session");
    shell.read_app(|app| {
        app.sessions
            .gv_notes()
            .iter()
            .find(|note| note.path == copy)
            .unwrap()
            .id
    })
}

fn undo_with_planned_setups(shell: &mut Shell, undo: &str, tag: &str) {
    let session = shell.selected_session().unwrap();
    let note = saved(shell);
    shell.click("Events");
    let dusk = pause_planned_setup(shell, 2, 7);
    let dawn = pause_planned_setup(shell, 1, 12);
    assert_ne!(dawn, dusk);
    assert_eq!(shell.read_app(|app| app.sessions.in_play()), None);
    assert_eq!(shell.event_count(), 0);
    shell.click_through(&["Recent actions", undo]);
    shell.settle();
    assert_eq!(
        shell.selected_session(),
        Some(session),
        "both setups need this session"
    );
    assert_eq!(saved(shell), note);
    shell.expect_contains("has an unfinished fight.");
    shell.capture_step(&format!("session-{tag}__planned-setups"));
    for (n, expected, initiative) in [(1, dawn, 12), (2, dusk, 7)] {
        let resume = format!("Resume fight: {n} · Shrine of Cinders");
        shell.expect_unclipped(&resume);
        shell.click(&resume);
        assert_eq!(shell.read_run(Run::id), expected);
        assert_eq!(
            shell.read_run(|run| run.rows()[0].initiative),
            Some(initiative)
        );
        close_planned_setup(shell);
    }
}

#[test]
fn undo_of_a_split_keeps_the_planned_setups() {
    let mut shell = Shell::new("session-copy-setups", Seed::Campaign);
    let copy = split_planned_copy(&mut shell);
    shell.open_session(Some(copy));
    undo_with_planned_setups(&mut shell, "Undo separating Second.md", "copy");
}

#[test]
fn undo_of_a_conversion_keeps_the_planned_setups() {
    let mut shell = Shell::new("session-conversion-setups", Seed::Campaign);
    let folder = shell.campaign().path.join("Sessions");
    fs::create_dir_all(&folder).unwrap();
    let other = folder.join("Session 1 - The Mill.md");
    fs::write(&other, "The wheel stopped.\n").unwrap();
    fs::write(
        folder.join("Session 2 - Ford.md"),
        format!("## Plan for tonight\n\n{DAWN}{DUSK}"),
    )
    .unwrap();
    shell.refresh_sessions();
    shell.show_page(Page::Sessions);
    shell.click("Use 2 numbered notes as sessions");
    let before = fs::read(&other).unwrap();
    undo_with_planned_setups(&mut shell, "Undo use as sessions", "conversion");
    assert_eq!(fs::read(&other).unwrap(), before);
}

#[test]
fn undo_of_a_split_checks_only_the_open_setups_session() {
    for owner in [false, true] {
        let mut shell = Shell::new(&format!("session-copy-open-setup-{owner}"), Seed::Campaign);
        let copy = split_planned_copy(&mut shell);
        let kept = session_file(&mut shell);
        let second = kept.with_file_name("Second.md");
        let expected = fs::read(if owner { &second } else { &kept }).unwrap();
        if owner {
            shell.open_session(Some(copy));
        }
        let session = shell.selected_session();
        shell.click_through(&["Events", "Start fight: 2 · Shrine of Cinders"]);
        if !owner {
            // The new copy is the default. Keep the setup on the original plan.
            shell.expect_focus("id:fight-session-cancel");
            shell.click("id:fight-session-use");
            assert_eq!(shell.explicit_play(), session);
        }
        let run = ready_planned_fight(&mut shell);
        shell.click_through(&["Session", "Recent actions", "Undo separating Second.md"]);
        shell.settle();
        assert_eq!(shell.selected_session(), session);
        assert_eq!(
            fs::read(second).unwrap(),
            expected,
            "only the open setup's session must stay"
        );
        assert_eq!(shell.read_run(Run::id), run);
    }
}

#[test]
fn undo_of_a_split_waits_for_a_fight_played_elsewhere() {
    let mut shell = Shell::new("session-copy-round", Seed::Campaign);
    let copy = split_planned_copy(&mut shell);
    let original = shell.selected_session().unwrap();
    let kept = session_file(&mut shell);
    shell.open_session(Some(copy));
    shell.click_through(&["Events", "Start fight: 2 · Shrine of Cinders"]);
    let run = ready_planned_fight(&mut shell);
    shell.play_shown(original);
    shell.click("Start round 1");
    shell.expect_focus("id:fight-session-cancel");
    shell.click("id:fight-session-other");
    assert_eq!(shell.explicit_play(), Some(original));
    shell.click_through(&["Fight menu", "Pause fight", "Session"]);
    assert!(timeline_events(&mut shell).iter().any(|event| {
        event.played_run() == Some(run)
            && event.session == Some(original)
            && !event.is_in(Some(copy))
    }));
    shell.open_session(Some(copy));
    let undo = ["Recent actions", "Undo separating Second.md"];
    shell.click_through(&undo);
    shell.settle();
    assert_eq!(
        shell.selected_session(),
        Some(copy),
        "the paused fight needs this plan"
    );
    shell.click("Resume fight: 2 · Shrine of Cinders");
    shell.expect_focus("id:fight-session-cancel");
    shell.click("id:fight-session-other");
    assert_eq!(shell.explicit_play(), Some(original));
    assert_eq!(shell.read_run(Run::id), run);
    shell.click_through(&[
        "Fight menu",
        "End fight…",
        "id:run-end-confirm",
        "Close fight",
        "Session",
    ]);
    shell.click_through(&undo);
    shell.settle();
    assert_eq!(
        fs::read(kept.with_file_name("Second.md")).unwrap(),
        fs::read(kept).unwrap()
    );
    assert!(
        timeline_events(&mut shell)
            .iter()
            .any(|event| event.played_run() == Some(run) && event.session == Some(original))
    );
}

#[test]
fn editing_the_only_planned_fight_keeps_its_play() {
    let mut shell = Shell::new("plan-one-fight-edits", Seed::Campaign);
    plan_open(&mut shell, TITLE);
    let line = "- [ ] [[Shrine of Cinders]]\n  - [ ] Read the warning\n";
    set_plan_text(&mut shell, &format!("{line}- [ ] Watch the road\n"));
    let start = "Start fight: Shrine of Cinders";
    shell.click(start);
    let id = ready_planned_fight(&mut shell);
    shell.click_through(&["Fight menu", "Close fight", "Session"]);
    shell.replace_in_note("Read the warning", "Show the warning");
    shell.click("Resume fight: Shrine of Cinders");
    assert_eq!(shell.read_run(|run| run.id()), id);
    shell.click("Start round 1");
    assert!(!shell.has_text(|line| line.contains("cannot find the chosen plan line")));
    shell.click_through(&[
        "Fight menu",
        "End fight…",
        "id:run-end-confirm",
        "Close fight",
        "Session",
    ]);
    shell.replace_in_note(
        "[ ] Show the warning",
        "[x] Show the warning\n  - The priest fled",
    );
    shell.expect_in_note("The priest fled", "the new direction is in the note");
    assert!(
        timeline_events(&mut shell)
            .iter()
            .any(|e| e.played_run() == Some(id))
    );
    shell.expect_no_target(start, "editing a direction cannot undo the fight");
    shell.click("End play");
    new_session(&mut shell, "Across the ford");
    if !shell.read_app(|app| app.sessions.agenda_open()) {
        shell.click("Events");
    }
    shell.click("Carry over");
    let carried = note_words(&mut shell);
    assert!(
        carried.contains("Watch the road") && !carried.contains("Shrine of Cinders"),
        "{carried}"
    );
}

#[test]
fn an_edited_repeat_leaves_the_choice_with_the_dm() {
    let warning = "You played “Shrine of Cinders”. Continue if you still plan each open fight.";
    let start = "Start fight: 2 · Shrine of Cinders";
    for (mark, removed) in [("", false), (" ^dusk", false), ("", true)] {
        let mut shell = Shell::new("plan-edited-repeat", Seed::Campaign);
        plan_open(&mut shell, TITLE);
        expect_fights(&mut shell);
        let dusk = DUSK.replace("]]", &format!("]]{mark}"));
        set_plan_text(&mut shell, &format!("{DAWN}{dusk}"));
        shell.click(start);
        let run = ready_planned_fight(&mut shell);
        finish_setup(&mut shell);
        let only = "Start fight: Shrine of Cinders";
        shell.expect_unclipped(only);
        assert!(!shell.has_text(|line| line.contains(warning)));
        if removed {
            shell.replace_in_note(&dusk, "");
        } else {
            shell.replace_in_note("at dusk", "after sunset");
        }
        flush(&mut shell);
        shell.settle();
        assert!(
            timeline_events(&mut shell)
                .iter()
                .any(|event| event.played_run() == Some(run))
        );
        let original = session_file(&mut shell);
        let before = fs::read(&original).unwrap();
        if removed {
            shell.expect_contains(warning);
            shell.expect_unclipped(only);
            shell.expect_no_target(start, "only dawn remains");
            shell.expect_contains("Ended · Round 1");
            shell.expect_text("On the Timeline".into());
            shell.capture_step("plan-edited-repeat__removed");
            let [minimum, narrow, compact, desktop, tall, full] = [
                (960., 640.),
                (960., 1080.),
                (1200., 800.),
                (1920., 1080.),
                (1920., 2160.),
                (3840., 2160.),
            ]
            .map(|(w, h)| {
                shell.resize(w, h);
                shell.capture_layout("plan-repeat-warning");
                let message = shell
                    .text_bounds(|s| s.contains(warning))
                    .expect("fight warning");
                let rest = shell.expect_unclipped("Rest");
                let event = shell.expect_text("On the Timeline".into());
                assert!(message.bottom() <= event.top());
                let beside = message.left() >= rest.right() && message.top() < rest.bottom();
                let note = shell.expect_unclipped("Note text");
                let columns = note.left() >= message.right();
                (beside, note.size.height, columns)
            });
            assert!(!minimum.0 && !narrow.0 && compact.0);
            assert!(!compact.2 && desktop.2 && tall.2 && full.2);
            assert!(minimum.1 < narrow.1 && compact.1 < desktop.1 && desktop.1 < tall.1);
            assert!(tall.1 <= full.1);
            shell.resize(1200., 800.);
        } else if mark.is_empty() {
            shell.expect_contains(warning);
            shell.expect_unclipped("Start fight: 1 · Shrine of Cinders");
            shell.expect_unclipped(start);
            shell.capture_step("plan-edited-repeat__events");
            shell.click("DM screen");
            shell.expect_contains(warning);
            shell.expect_contains("Ended · Round 1");
            shell.capture_step("plan-edited-repeat__screen");
            shell.click("Session");
        } else {
            shell.expect_unclipped(only);
            shell.expect_no_target(start, "the block ID still identifies the played line");
            assert!(!shell.has_text(|line| line.contains(warning)));
        }
        shell.click("End play");
        new_session(&mut shell, "Across the ford");
        shell.expect_unclipped("Carry over");
        if removed {
            shell.expect_contains(warning);
            shell.capture_step("plan-edited-repeat__removed-offer");
        } else if mark.is_empty() {
            let [minimum, narrow, compact, desktop, tall, full] = [
                (960., 640.),
                (960., 1080.),
                (1200., 800.),
                (1920., 1080.),
                (1920., 2160.),
                (3840., 2160.),
            ]
            .map(|(w, h)| {
                shell.resize(w, h);
                shell.capture_layout("plan-edited-repeat-carry");
                shell.expect_contains(warning);
                shell.expect_unclipped("Carry over");
                shell.expect_unclipped("Note text").size.height
            });
            assert!(minimum < narrow && compact < desktop && desktop < tall && tall <= full);
            shell.resize(1200., 800.);
        } else {
            assert!(!shell.has_text(|line| line.contains(warning)));
        }
        shell.click("Carry over");
        shell.settle();
        let carried = note_words(&mut shell);
        assert!(carried.contains(DAWN), "{carried}");
        let both = mark.is_empty() && !removed;
        assert_eq!(carried.contains("after sunset"), both, "{carried}");
        assert_eq!(
            carried.matches("[[Shrine of Cinders]]").count(),
            if both { 2 } else { 1 }
        );
        if removed {
            shell.capture_step("plan-edited-repeat__removed-result");
        }
        assert_eq!(fs::read(&original).unwrap(), before);
        assert_eq!(
            shell.has_text(|line| line.contains(warning)),
            mark.is_empty(),
            "dusk marker {mark:?}, removed {removed}"
        );
    }
}

#[derive(Clone, Copy, PartialEq)]
enum CarryPlan {
    Next,
    Twice,
    Nested,
    Shared,
    Headings,
}

#[test]
fn a_carried_fight_resumes_its_setup() {
    resume_carried_fight(false, CarryPlan::Next);
    resume_carried_fight(false, CarryPlan::Twice);
}

#[test]
fn a_carried_fight_resumes_its_round() {
    resume_carried_fight(true, CarryPlan::Next);
    resume_carried_fight(true, CarryPlan::Twice);
}

#[test]
fn a_carried_fight_outlives_its_completed_task() {
    for live in [false, true] {
        resume_carried_fight(live, CarryPlan::Nested);
    }
}

#[test]
fn a_carried_fight_outlives_its_completed_sibling() {
    resume_carried_fight(false, CarryPlan::Shared);
}

#[test]
fn a_carried_fight_keeps_the_inserted_copy() {
    for live in [false, true] {
        resume_carried_fight(live, CarryPlan::Headings);
    }
}

fn carried_setup(name: &str) -> (Shell, Uuid) {
    let mut shell = Shell::new(name, Seed::Campaign);
    plan_open(&mut shell, TITLE);
    set_plan_text(&mut shell, DUSK);
    carry_the_setup(shell)
}

fn carry_the_setup(mut shell: Shell) -> (Shell, Uuid) {
    shell.click("Start fight: Shrine of Cinders");
    let setup = ready_planned_fight(&mut shell);
    close_planned_setup(&mut shell);
    flush(&mut shell);
    new_session_today(&mut shell, "Riverbank");
    if !shell.read_app(|app| app.sessions.agenda_open()) {
        shell.click("Events");
    }
    shell.click("Carry over");
    shell.expect_unclipped("Resume fight: Shrine of Cinders");
    shell.click("Play session");
    shell.click("Session");
    (shell, setup)
}

#[test]
fn the_journey_of_a_carried_setup_stays_in_the_previous_session() {
    let mut shell = Shell::new("plan-warning-carried", Seed::Campaign);
    let (journey, _) = plan_on_the_road(&mut shell, [24]);
    let first = shell.selected_session();
    let (mut shell, run) = carry_the_setup(shell);
    let next = shell.selected_session();
    assert_ne!(first, next);
    shell.click_through(&["Resume fight: Shrine of Cinders", "Start round 1"]);
    shell.expect_contains("Its journey is in an earlier session");
    let events = timeline_events(&mut shell);
    let played = events.iter().find(|event| event.run == Some(run)).unwrap();
    assert_eq!(played.session, next);
    assert!(played.within.is_none());
    assert_eq!(event(&mut shell, &journey).session, first);
    shell.capture_step("plan-warning-carried");
}

#[test]
fn missing_plan_words_do_not_invent_a_previous_event() {
    let mut shell = Shell::new("plan-warning-first", Seed::Campaign);
    plan_open(&mut shell, TITLE);
    set_plan_text(&mut shell, DUSK);
    let session = shell.selected_session();
    shell.click("Start fight: Shrine of Cinders");
    let run = ready_planned_fight(&mut shell);
    shell.click("Session");
    shell.replace_in_note(DUSK, "");
    flush(&mut shell);
    assert!(!saved(&mut shell).contains("[[Shrine of Cinders]]"));
    shell.show_page(Page::Run);
    shell.click("Start round 1");
    shell.expect_contains("Splat cannot find the chosen plan line.");
    assert!(!shell.has_text(|words| words.contains("last event")));
    let events = timeline_events(&mut shell);
    let here: Vec<_> = events
        .iter()
        .filter(|event| event.session == session)
        .collect();
    assert_eq!(here.len(), 1);
    assert_eq!(here[0].run, Some(run));
    shell.capture_step("plan-warning-first");
}

#[test]
fn a_broken_carry_map_explains_the_missing_travel_day() {
    let mut shell = Shell::new("plan-warning-map", Seed::Campaign);
    plan_on_the_road(&mut shell, [24]);
    let session = shell.selected_session().unwrap();
    shell.play_shown(session);
    change_note_outside(&mut shell, |_, text| bad_fight_links(text));
    let bad = saved(&mut shell);
    shell.expect_contains("carried_fights");
    crate::gui::pages::run::tests_open::start(&mut shell, "Encounters/Shrine of Cinders.md");
    let run = ready_planned_fight(&mut shell);
    shell.click("Start round 1");
    shell.expect_contains("Splat cannot use the travel check.");
    shell.expect_contains("carried_fights");
    let events = timeline_events(&mut shell);
    let played = events.iter().find(|event| event.run == Some(run)).unwrap();
    assert_eq!(played.session, Some(session));
    assert!(played.within.is_none());
    assert_eq!(saved(&mut shell), bad);
    shell.capture_step("plan-warning-map");
}

fn finish_setup(shell: &mut Shell) {
    shell.click_through(&[
        "Start round 1",
        "Fight menu",
        "End fight…",
        "id:run-end-confirm",
        "Close fight",
        "Session",
    ]);
}

fn check_carried_setup(mut shell: Shell, setup: Uuid, other: bool) {
    shell.expect_unclipped("Resume fight: Shrine of Cinders");
    let file = session_file(&mut shell);
    let text = saved(&mut shell);
    let bad = bad_fight_links(&text);
    fs::write(&file, &bad).unwrap();
    check_files(&mut shell);
    shell.expect_no_target("Start fight: Shrine of Cinders", "this setup still exists");
    shell.expect_no_target("Resume fight: Shrine of Cinders", "the link is unreadable");
    shell.expect_contains("carried_fights");
    shell.expect_contains(file.file_name().unwrap().to_str().unwrap());
    if !other {
        shell.capture_step("carried-fight-invalid__events");
    }
    assert_eq!(saved(&mut shell), bad);
    shell.replace_in_note("at dusk", "at the ford");
    flush(&mut shell);
    assert_eq!(saved(&mut shell), bad.replace("at dusk", "at the ford"));
    shell.click("DM screen");
    shell.expect_no_target(
        "Start fight for Shrine of Cinders",
        "this setup still exists",
    );
    shell.expect_contains("carried_fights");
    shell.expect_contains(file.file_name().unwrap().to_str().unwrap());
    if other {
        shell.expect_unclipped("Continue fight for Shrine of Cinders");
    } else {
        shell.capture_step("carried-fight-invalid__screen");
    }
    fs::write(&file, text.replace("at dusk", "at the ford")).unwrap();
    check_files(&mut shell);
    shell.click("Resume fight for Shrine of Cinders");
    assert_eq!(shell.read_run(Run::id), setup);
}

#[test]
fn a_carried_setup_waits_for_the_same_links_while_choosing_a_session() {
    let (mut shell, setup) = carried_setup("carry-changed-choice");
    let river = shell.selected_session();
    let note = session_file(&mut shell);
    let before = saved(&mut shell);
    new_session_today(&mut shell, "Landing");
    let landing = shell.selected_session().unwrap();
    shell.play_shown(landing);
    shell.open_session(river);
    let resume = "Resume fight: Shrine of Cinders";
    shell.click(resume);
    shell.expect_focus("id:fight-session-cancel");
    // A synced copy has the same plan words but no longer names this setup.
    let changed =
        crate::content_workspace::patch_fields(&before, &[("carried_fights", None)]).unwrap();
    assert_ne!(before, changed);
    fs::write(&note, &changed).unwrap();
    check_files(&mut shell);
    shell.click("Use Session 2");
    assert_eq!(shell.page(), Page::Sessions, "the offered setup changed");
    assert!(!shell.read_app(|app| app.encounters.has_run()));
    assert_eq!(shell.explicit_play(), Some(landing));
    shell.expect_contains("Check the plan again.");
    assert_eq!(fs::read_to_string(&note).unwrap(), changed);
    shell.expect_no_target(resume, "this copy no longer has a carried setup");
    shell.expect_unclipped("Start fight: Shrine of Cinders");
    fs::write(&note, before).unwrap();
    check_files(&mut shell);
    shell.click_through(&[resume, "Use Session 2"]);
    assert_eq!(shell.read_run(Run::id), setup);
    assert_eq!(shell.explicit_play(), river);
}

#[test]
fn a_session_conflict_explains_why_a_fight_waits_on_the_screen() {
    let (mut shell, setup) = carried_setup("plan-retry-screen");
    let file = session_file(&mut shell);
    let changed = saved(&mut shell);
    change_note_outside(&mut shell, |_, text| {
        crate::content_workspace::patch_fields(text, &[("carried_fights", None)]).unwrap()
    });
    shell.expect_unclipped("Start fight: Shrine of Cinders");
    let draft = note_words(&mut shell) + "\nWait for a signal.\n";
    set_note(&mut shell, &draft);
    fs::write(&file, &changed).unwrap();
    flush(&mut shell);
    shell.settle();
    assert!(conflict(&mut shell));
    shell.click("DM screen");
    for _ in 0..2 {
        shell.click("Start fight for Shrine of Cinders");
        shell.expect_contains("Resolve the note conflict in Session.");
        shell.expect_contains(file.file_name().unwrap().to_str().unwrap());
        assert!(!shell.read_app(|app| app.encounters.has_run()));
    }
    shell.capture("plan-retry-screen__refused__1200x800");
    assert_eq!(fs::read_to_string(&file).unwrap(), changed);
    shell.click("Session");
    shell.expect_note(&draft, "the unsaved words are still here");
    shell.click_through(&["Compare changes", "Use disk version", "DM screen"]);
    shell.click("Resume fight for Shrine of Cinders");
    assert_eq!(shell.read_run(Run::id), setup);
}

#[test]
fn a_bad_carry_link_does_not_offer_a_fresh_start() {
    let (shell, setup) = carried_setup("carry-bad-setup");
    check_carried_setup(shell, setup, false);
}

#[test]
fn a_copied_carry_map_does_not_hide_local_fights() {
    let (mut shell, setup) = carried_setup("plan-warning-copy");
    let original = shell.selected_session();
    let original_path = session_file(&mut shell);
    let original_words = saved(&mut shell);
    let copy = separate_copy(&mut shell);
    assert_ne!(Some(copy), original);
    shell.open_session(Some(copy));
    if !shell.read_app(|app| app.sessions.agenda_open()) {
        shell.click("Events");
    }
    set_plan_text(&mut shell, "- [[Bridge Ambush]]\n");
    flush(&mut shell);
    shell.expect_unclipped("Resume fight: Bridge Ambush");
    change_note_outside(&mut shell, |_, text| {
        let parts = serde_yaml_ng::Value::Sequence(vec!["my notes".into()]);
        crate::content_workspace::patch_fields(text, &[("carried_parts", Some(parts))]).unwrap()
    });
    let changed = saved(&mut shell);
    assert!(changed.contains(&setup.to_string()));
    shell.expect_contains("carried_parts");
    let warning = shell
        .text_bounds(|s| s.contains("carried_parts"))
        .expect("the property to check");
    assert!(warning.top() >= shell.expect_unclipped("Rest").bottom());
    shell.capture_step("plan-warning-copy__session");
    shell.expect_unclipped("More actions for Bridge Ambush");
    shell.expect_no_target(
        "Resume fight: Shrine of Cinders",
        "the setup belongs to the original",
    );
    shell.expect_unclipped("Start fight: Shrine of Cinders");
    shell.play_shown(copy);
    shell.click("DM screen");
    shell.expect_contains("carried_parts");
    shell.expect_unclipped("Start fight for Shrine of Cinders");
    shell.capture_step("plan-warning-copy__screen");
    shell.click("Start fight for Shrine of Cinders");
    assert_ne!(shell.read_run(Run::id), setup);
    assert_eq!(fs::read_to_string(original_path).unwrap(), original_words);
    assert_eq!(saved(&mut shell), changed);
}

#[test]
fn a_bad_carry_link_does_not_repeat_a_completed_fight() {
    let (mut shell, setup) = carried_setup("carry-bad-finished");
    shell.click("Resume fight: Shrine of Cinders");
    assert_eq!(shell.read_run(Run::id), setup);
    finish_setup(&mut shell);
    let start = "Start fight: Shrine of Cinders";
    shell.expect_no_target(start, "the carried fight was played");
    change_note_outside(&mut shell, |_, text| bad_fight_links(text));
    shell.expect_no_target(start, "a bad property cannot undo a play");
    shell.expect_contains("carried_fights");
    shell.click("DM screen");
    shell.expect_unclipped("Continue fight for Shrine of Cinders");
    shell.expect_no_target("Start fight for Shrine of Cinders", "the event stays");
    shell.expect_contains("carried_fights");
}

#[test]
fn a_bad_carry_link_cannot_hide_a_setup_behind_another_play() {
    let (mut shell, setup) = carried_setup("carry-bad-unplanned");
    let session = shell.selected_session();
    crate::gui::pages::run::tests_open::start(&mut shell, "Encounters/Shrine of Cinders.md");
    let other = ready_planned_fight(&mut shell);
    assert_ne!(other, setup);
    finish_setup(&mut shell);
    assert!(
        timeline_events(&mut shell)
            .iter()
            .any(|event| { event.played_run() == Some(other) && event.session == session })
    );
    check_carried_setup(shell, setup, true);
}

#[test]
fn a_bad_carry_link_stops_a_stale_start() {
    for (page, button, resume) in [
        (Page::Sessions, "Start fight: Shrine of Cinders", false),
        (Page::Screen, "Start fight for Shrine of Cinders", false),
        (Page::Sessions, "Resume fight: Shrine of Cinders", true),
        (Page::Screen, "Resume fight for Shrine of Cinders", true),
    ] {
        for foreign in [false, true] {
            let name = if foreign {
                format!("plan-owner-{button}")
            } else {
                format!("plan-stale-{button}")
            };
            let mut shell = if resume {
                carried_setup(&name).0
            } else {
                let mut shell = Shell::new(&name, Seed::Campaign);
                plan_open(&mut shell, TITLE);
                set_plan_text(&mut shell, DUSK);
                flush(&mut shell);
                shell
            };
            let session = shell.explicit_play();
            shell.show_page(page);
            shell.expect_unclipped(button);
            let file = session_file(&mut shell);
            let text = saved(&mut shell);
            let (changed, words, reason) = if foreign {
                // The note can change owners even when every fight link still matches.
                let manifest = file.with_file_name("Campaign.md");
                assert!(!manifest.exists());
                (
                    manifest,
                    crate::library::note_text("Other", "campaign", Some("other")),
                    "belongs to another campaign",
                )
            } else {
                (file.clone(), bad_fight_links(&text), "carried_fights")
            };
            fs::write(&changed, &words).unwrap();
            shell.click(button);
            assert_eq!(shell.page(), page);
            assert!(!shell.read_app(|app| app.encounters.has_run()));
            shell.expect_contains(reason);
            assert_eq!(fs::read_to_string(&changed).unwrap(), words);
            if foreign {
                // The play did not change. The note is no longer ours to show.
                assert_eq!(shell.read_app(|app| app.sessions.explicit_play()), session);
                assert_eq!(shell.explicit_play(), None);
                assert_eq!(fs::read_to_string(&file).unwrap(), text);
                shell.expect_contains(file.file_name().unwrap().to_str().unwrap());
                let place = if page == Page::Screen {
                    "screen"
                } else {
                    "events"
                };
                let act = if resume { "resume" } else { "start" };
                shell.capture_step(&format!("planned-fight-owner__{place}-{act}"));
            } else {
                assert_eq!(shell.explicit_play(), session);
            }
        }
    }
}

fn resume_carried_fight(live: bool, case: CarryPlan) {
    use CarryPlan::*;
    let first = "- [[Shrine of Cinders]] at dawn\n";
    let second = "- [[Shrine of Cinders]] at dusk\n";
    let same = "- [[Shrine of Cinders]]\n";
    let state = if live { "round" } else { "setup" };
    let (tag, plan) = match case {
        Next => ("", format!("{first}{second}")),
        Twice => ("-twice", format!("{first}{second}")),
        Nested => (
            "-nested",
            format!("- [x] Open the gate\n  {first}  {second}"),
        ),
        Shared => (
            "-shared",
            format!(
                "{first}- [ ] [[Shrine of Cinders]] at noon, then [[Shrine of Cinders]] at dusk\n"
            ),
        ),
        Headings => ("-heading", format!("### Dawn\n{same}### Dusk\n{same}")),
    };
    let name = format!("carry{tag}-fight-{live}");
    let mut shell = Shell::new(&name, Seed::Campaign);
    plan_open(&mut shell, TITLE);
    set_plan_text(&mut shell, &plan);
    let nth = if case == Shared { 3 } else { 2 };
    shell.click(&format!("Start fight: {nth} · Shrine of Cinders"));
    let id = ready_planned_fight(&mut shell);
    if live {
        shell.click_through(&[
            "Start round 1",
            "Fight menu",
            "Pause fight",
            "Session",
            "End play",
        ]);
    } else {
        shell.click_through(&["Fight menu", "Close fight", "Session"]);
    }
    if case == Shared {
        shell.click("Start fight: 2 · Shrine of Cinders");
        ready_planned_fight(&mut shell);
        shell.click_through(&[
            "Start round 1",
            "Fight menu",
            "End fight…",
            "id:run-end-confirm",
            "Close fight",
            "Session",
            "End play",
        ]);
    }
    flush(&mut shell);
    let original = session_file(&mut shell);
    let before = fs::read(&original).unwrap();
    let twice = matches!(case, Nested | Twice);
    let mut middle = None;
    for title in ["Riverbank", "Landing"]
        .into_iter()
        .take(1 + usize::from(twice))
    {
        new_session_today(&mut shell, title);
        if !shell.read_app(|app| app.sessions.agenda_open()) {
            shell.click("Events");
        }
        if twice && title == "Riverbank" {
            // Identical text without a carry does not give this plan the saved run.
            let alike = format!("{first}{second}");
            set_plan_text(&mut shell, &alike);
            shell.scroll_into_view("Start fight: 1 · Shrine of Cinders");
            shell.expect_unclipped("Start fight: 2 · Shrine of Cinders");
            shell.replace_in_note(&alike, "");
        } else if case == Headings {
            // The first projected line is already here. Only the inserted copy can resume.
            set_plan_text(&mut shell, same);
        }
        shell.scroll_into_view("Carry over");
        shell.click("Carry over");
        if case == Nested && title == "Riverbank" {
            middle = Some(session_file(&mut shell));
        }
        shell.expect_unclipped("Start fight: 1 · Shrine of Cinders");
        shell.expect_unclipped("Resume fight: 2 · Shrine of Cinders");
    }
    assert_eq!(fs::read(&original).unwrap(), before);
    let here = shell.selected_session();
    if let Some(path) = middle {
        // The DM archives an earlier note. This plan still knows which run it copied.
        fs::rename(&path, path.with_extension("old")).unwrap();
    }
    if !matches!(case, Next | Twice) {
        shell = shell.reopen(&name);
        expect_fights(&mut shell);
        shell.show_page(Page::Sessions);
        shell.open_session(here);
        if !shell.read_app(|app| app.sessions.agenda_open()) {
            shell.click("Events");
        }
        shell.expect_unclipped("Start fight: 1 · Shrine of Cinders");
        shell.expect_unclipped("Resume fight: 2 · Shrine of Cinders");
    }
    shell.capture(&format!("carried-fight-{state}{tag}__resume__1200x800"));
    shell.click("Play session");
    if case == Nested && !live || case == Shared {
        shell.click("Session");
        shell.click("Resume fight: 2 · Shrine of Cinders");
    } else {
        shell.click("DM screen");
        shell.expect_unclipped("Start fight for 1 · Shrine of Cinders");
        shell.click("Resume fight for 2 · Shrine of Cinders");
    }
    assert_eq!(shell.read_run(|run| run.id()), id);
    if !live {
        shell.click("Start round 1");
    }
    shell.click_through(&[
        "Next turn",
        "Fight menu",
        "End fight…",
        "id:run-end-confirm",
        "Close fight",
        "Session",
    ]);
    assert!(
        timeline_events(&mut shell)
            .iter()
            .any(|event| event.played_run() == Some(id) && event.is_in(here))
    );
    shell.expect_unclipped("Start fight: Shrine of Cinders");
    shell.click("DM screen");
    shell.expect_unclipped("Start fight for Shrine of Cinders");
    shell.click("Session");
    shell.click("End play");
    new_session(&mut shell, "Beyond the river");
    if !shell.read_app(|app| app.sessions.agenda_open()) {
        shell.click("Events");
    }
    shell.click("Carry over");
    let carried = note_words(&mut shell);
    let dawn = if case == Headings { same } else { first };
    assert!(
        carried.contains(dawn)
            && !carried.contains(second)
            && carried.matches("[[Shrine of Cinders]]").count() == 1,
        "{carried}"
    );
}

/// A link of the note opens its target: drawn, in source, by keys and in the Notes panel.
#[test]
fn links_of_the_session_note() {
    use crate::gui::harness::MouseInput::{Down, Move, Up};
    let mut shell = Shell::new("session-note-links", Seed::World);
    let shell = &mut shell;
    new_session_on_page(shell, "The Crossing");
    let followed = |shell: &mut Shell| {
        let open = shell.lookup_open();
        shell.update_and_notify(|root| root.app.lookup.open = false);
        open
    };
    let words = "First line.\n\nVisit [[Verori|the rookery]], then [[Verori]] or [the site](https://example.com).\n\nLast line.";
    set_note(shell, words);
    shell.set_note_caret(usize::MAX);
    // A held link follows only at its release on it, in the document that it was pressed in.
    for other_words in [false, true] {
        let link = shell.expect_bounds("the rookery", "the drawn link");
        let at = gpui::point(link.right() - px(1.0), link.center().y);
        let none = gpui::Modifiers::default();
        shell.mouse(Down, at, none);
        let release = if other_words {
            load_note(shell, &words.replace("[[Verori|", "[[Shrine of Cinders|"));
            shell.wait(std::time::Duration::from_millis(250));
            at
        } else {
            gpui::point(at.x + px(2.0), at.y)
        };
        shell.mouse(Move, release, none);
        shell.mouse(Up, release, none);
        assert!(!followed(shell), "other words: {other_words}");
        load_note(shell, words);
        shell.set_note_caret(usize::MAX);
    }
    for (link, opens) in [("the rookery", true), ("Verori", true), ("the site", false)] {
        shell.click(link);
        assert_eq!(followed(shell), opens, "{link}");
    }
    for (link, opens) in [("the rookery", true), ("the site", false)] {
        shell.click_through(&["id:session-source", link, "id:session-source"]);
        assert_eq!(followed(shell), opens, "{link} in source");
    }
    let event = shell.update_app(|app| app.timeline.add(crate::timeline::Kind::Day, None));
    set_note(
        shell,
        &format!("Recall [[timeline#^{event}|the oath]].\n\nLast line."),
    );
    shell.set_note_caret(usize::MAX);
    shell.click("the oath");
    let selected = shell.read(|root| (root.app.page, root.app.timeline_page.selected.clone()));
    assert_eq!(selected, (Page::Timeline, Some(event)));
    shell.click("Session");

    // A reference link whose definition is in another block.
    let words = "First line.\n\n[gate]: <splat-note:Verori>\n\n## What happened\n\nFollow [the moss trail][gate].";
    set_note(shell, words);
    shell.set_note_caret(0);
    shell.click("the moss trail");
    assert!(followed(shell));
    let at = words.find("moss trail").unwrap() + 2;
    let control = gpui::Modifiers {
        control: true,
        ..Default::default()
    };
    let note = shell.focus_note_at(at);
    let spot = shell
        .update(move |_, _, cx| note.bounds_at(at, cx))
        .unwrap();
    shell.click_at_with(spot.center(), control);
    assert!(followed(shell), "Ctrl+click in source");
    // The panel shows the note from What happened: the definition is above its window.
    shell.click("Timeline");
    shell.press("ctrl-j");
    let at = shell.update(|root, window, cx| {
        let note = panel_note_handle(root);
        let at = note.read(cx).words.find("moss trail").unwrap() + 2;
        assert!(note.read(cx).words.find("splat-note").unwrap() < note.window(cx).start);
        note.set_caret(at, window, cx);
        note.focus(window, cx);
        at
    });
    shell.press("ctrl-enter");
    assert!(followed(shell), "Ctrl+Enter in the panel");
    let panel = shell.read(panel_note_handle);
    let spot = shell.inspect(|cx| panel.bounds_at(at, cx)).unwrap();
    shell.click_at_with(spot.center(), control);
    assert!(followed(shell), "Ctrl+click in the panel");
}

fn fight_copy(words: &str, name: &str) -> String {
    let id = words.lines().find(|line| line.starts_with("splat_id:"));
    let new = crate::hermetic::new_uuid();
    let copy = words.replace(id.unwrap(), &format!("splat_id: {new}"));
    copy.replace("Bridge Ambush", name)
}

type FightFile<'a> = (String, &'a dyn Fn(&str) -> String);

/// Write these files of the campaign's `Encounters`, made of the words of `Bridge Ambush`.
fn write_fights(shell: &mut Shell, files: &[FightFile<'_>]) {
    let folder = shell.campaign().path.join("Encounters");
    let words = fs::read_to_string(folder.join("Bridge Ambush.md")).unwrap();
    for (name, make) in files {
        let path = folder.join(name);
        splat_campaign::file_batch::outside::create(path, make(&words)).unwrap();
    }
}

/// Number each set of fights from one, then read the campaign once.
fn more_fights(shell: &mut Shell, sets: &[(&str, usize)]) {
    for name in sets
        .iter()
        .flat_map(|&(prefix, last)| (1..=last).map(move |at| format!("{prefix} {at}")))
    {
        let make = |words: &str| fight_copy(words, &name);
        write_fights(shell, &[(format!("{name}.md"), &make)]);
    }
    shell.update_app(read_fights);
}

/// The menus of a short plan open over the draft below it, clear of the splitter and the scroll
/// bar, and the note does not move.
#[test]
fn plan_add_menu_layout() {
    let clear = |shell: &mut Shell, item: gpui::Bounds<gpui::Pixels>| {
        let frame = probe::layout::menu_bounds().expect("the open menu");
        assert!(frame.contains(&item.center()), "{item:?} in {frame:?}");
        let column = shell.note_view();
        let lane = column.right() - crate::gui::theme::SCROLL_BAR_WIDTH;
        assert!(frame.right() <= lane, "{frame:?} over {column:?}");
        frame
    };
    let views = crate::gui::harness::layout(
        "session-plan-add-menu",
        Seed::Campaign,
        |shell| {
            new_session_on_page(shell, TITLE);
            more_fights(shell, &[("Fight", 9), ("Road", 60)]);
            let words = "## Plan for tonight\n\n- [[Bridge Ambush]]\n\n## What happened\n";
            set_note(shell, &long_note(words));
            shell.click_through(&["Events", "Add a fight"]);
        },
        |shell| {
            let size = shell.size();
            let note = shell.expect_unclipped("Note text");
            shell.expect_unclipped("Find or name a fight");
            // The first six choices still fit at the minimum.
            let name = shell.target_starting("Fight 5 · ");
            let row = shell.expect_unclipped(&name);
            let menu = clear(shell, row);
            let list = shell.expect_unclipped("Fights choices");
            let visible =
                probe::whole_targets("Fight ", list) + probe::whole_targets("Road ", list);
            assert!(visible > 0);
            let add = shell.expect_unclipped("Add a fight");
            if size.width >= px(1920.) {
                assert!(menu.right() < note.left() && add.right() < note.left());
            } else {
                assert!(add.bottom() < note.top());
            }
            assert!(row.bottom() > note.top());
            shell.press("escape");
            assert_eq!(shell.expect_unclipped("Note text"), note);
            let side = crate::gui::theme::Density::Read.control();
            for trigger in ["More to add", "More actions for Bridge Ambush"] {
                let shown = shell.expect_unclipped(trigger).size;
                assert_eq!(shown, gpui::size(side, side), "{trigger} at {size:?}");
            }
            shell.click("Rest");
            shell.expect_unclipped("Rest party (long, full HP)");
            shell.press("escape");
            // Two editors: the plan and its menus stay in the draft's column.
            shell.choose_menu("Left panel view", "Editor");
            shell.click("Add a fight");
            shell.capture_step("session-plan-add-menu__paired");
            let split = shell.expect_unclipped("Resize sessions column");
            let row = shell.expect_unclipped(&name);
            assert!(row.left() > split.right());
            clear(shell, row);
            shell.press("escape");
            let title = shell.expect_unclipped("id:plan-row-- [[Bridge Ambush]]-0-0");
            let resume = shell.expect_unclipped("Resume fight: Bridge Ambush");
            let more = shell.expect_unclipped("More actions for Bridge Ambush");
            assert!(title.right() <= resume.left() && resume.right() <= more.left());
            let rule = shell.expect_unclipped("Plan row rule");
            assert!(rule.left() <= title.left() && more.right() <= rule.right());
            let span = more.right() - title.left();
            shell.click("More actions for Bridge Ambush");
            let remove = shell.expect_unclipped("Remove from plan");
            assert!(shell.expect_unclipped("Edit encounter").bottom() <= remove.top());
            let frame = clear(shell, remove);
            assert!(frame.left() > split.right(), "{frame:?} over {split:?}");
            shell.capture_step("session-plan-add-menu__fight-actions");
            let main = shell.expect_unclipped("Note text");
            shell.click("Remove from plan");
            let undo = shell.expect_unclipped("Undo remove Bridge Ambush");
            let after = shell.expect_unclipped("Note text");
            let line = shell.expect_unclipped("Window results");
            assert!(
                undo.right() <= line.right() && line.right() <= after.left(),
                "{line:?} over {after:?}"
            );
            assert!(
                after.bottom() >= main.bottom() && after.top() <= main.top(),
                "the result takes no height from the note"
            );
            (main.size, visible, span, rule.size.width)
        },
    );
    let counts = views.map(|view| view.1);
    let spans = views.map(|view| view.2);
    let widths = views.map(|view| view.3);
    let measured = crate::gui::theme::LIST_MEASURE;
    let nearby = [
        spans.minimum,
        spans.compact,
        spans.narrow,
        spans.desktop,
        spans.tall,
        spans.full_4k,
    ]
    .into_iter()
    .all(|span| span <= measured);
    let more_rows = counts.minimum < counts.compact
        && counts.compact < counts.desktop
        && counts.desktop < counts.full_4k;
    assert!(
        nearby && more_rows,
        "choices {counts:?}, title and actions {spans:?} within {measured:?}"
    );
    assert!(
        widths.compact < widths.desktop && widths.desktop < widths.full_4k,
        "the rules still span the pane: {widths:?}"
    );
    let views = views.map(|view| view.0);
    assert!(views.narrow.height > views.minimum.height);
    assert!(views.desktop.height > views.compact.height);
    assert!(views.tall.height > views.desktop.height);
    assert!(views.desktop.width > views.narrow.width);
    assert!(views.full_4k.width >= views.tall.width);
}

#[test]
fn plan_taken_name_layout() {
    let group = crate::fixtures::GROUP_WATCH;
    let long = format!(
        "{group} by the northern gate of the river settlements while the ferryman crosses at dusk"
    );
    let views = crate::gui::harness::layout(
        "session-plan-add-menu__taken-rows",
        Seed::Groups,
        |shell| {
            plan_open(shell, TITLE);
            more_fights(shell, &[(&long, 60)]);
            shell.choose_menu("Left panel view", "Editor");
            // The partial name has many matches but no refusal above them.
            shell.type_in("id:plan-add-fight-button", "Watch D");
            let field = "Find or name a fight";
            shell.expect_focus(field);
            let search = shell.expect_unclipped(field);
            let first = format!("{long} 1");
            let drawn = shell.drawn_words();
            let (_, title) = drawn
                .iter()
                .find(|(words, _)| words == &first)
                .expect("the first title in full, in its row or in a hint");
            shell.capture_layout("session-plan-add-menu__typing");
            assert!(
                title.top() >= search.bottom(),
                "keep the typed search clear"
            );
            let list = shell.expect_unclipped("Fights choices");
            let name = shell.target_starting(&format!("{first} · "));
            let row = shell.expect_unclipped(&name);
            let clear = |words: &str, at: gpui::Bounds<Pixels>, owner: gpui::Bounds<Pixels>| {
                assert!(
                    owner.contains(&at.center()) || at.top() >= list.bottom(),
                    "{words} must stay in its row or below the choices: {at:?} in {list:?}"
                );
            };
            clear(&first, *title, row);
            shell.press("down");
            shell.expect_focus(field);
            let mut choices = Vec::new();
            probe::for_each_target(|name, area| {
                if name.starts_with(&long) && list.contains(&area.center()) {
                    choices.push((area.top(), name.to_owned()));
                }
            });
            choices.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            assert_eq!(choices[0].1, name);
            let second = &choices[1].1;
            let next = shell.expect_unclipped(second);
            let words = second.split_once(" · ").unwrap().0;
            let shown = |shell: &mut Shell, words: &str| {
                assert_eq!(shell.expect_unclipped("Fights choices"), list);
                shell
                    .drawn_words()
                    .into_iter()
                    .find(|(text, _)| text == words)
                    .unwrap_or_else(|| panic!("missing active title {words}"))
                    .1
            };
            clear(words, shown(shell, words), next);
            shell.press("up");
            clear(&first, shown(shell, &first), row);
            shell.type_text(group.strip_prefix("Watch D").unwrap());
            shell.press("tab tab home");
        },
        |shell| {
            shell.expect_unclipped("Find or name a fight");
            shell.expect_contains(&format!(
                "An encounter or a group is named {group}. Type another name."
            ));
            let list = shell.expect_unclipped("Fights choices");
            let visible = probe::whole_targets(&long, list);
            let name = shell.target_starting(&format!("{long} 1 · "));
            let row = shell.expect_unclipped(&name);
            let title = name.split_once(" · ").unwrap().0;
            let drawn = shell.drawn_words();
            let full = drawn.iter().filter(|(s, _)| s == title).count();
            assert_eq!(full, 1, "the title appears once, in the row or in a hint");
            let (_, area) = drawn.iter().find(|(s, _)| s == title).unwrap();
            assert!(
                area.top() >= list.top(),
                "keep the refusal above the list clear"
            );
            assert!(
                row.contains(&area.center()) || area.top() >= list.bottom(),
                "after Tab the full title stays clear of adjacent rows"
            );
            let (inline, _) = drawn
                .iter()
                .find(|(s, area)| s.starts_with(group) && row.contains(&area.center()))
                .expect("the title in the active row");
            (visible, inline.chars().count())
        },
    );
    let counts = views.map(|view| view.0);
    let titles = views.map(|view| view.1);
    assert!(
        counts.minimum > 0
            && counts.minimum < counts.compact
            && counts.compact < counts.desktop
            && counts.desktop < counts.tall
            && counts.desktop < counts.full_4k,
        "{counts:?}"
    );
    assert!(
        titles.narrow < titles.desktop && titles.compact < titles.desktop,
        "{titles:?}"
    );
}

const ROADS: &str = "The Emberfall Marches/Roads and rivers";

fn add_toll_houses(shell: &mut Shell) {
    let toll = |words: &str| fight_copy(words, "Toll House");
    write_fights(
        shell,
        &[
            (format!("{ROADS}/North bank/Toll House.md"), &toll),
            (format!("{ROADS}/South bank/Toll House.md"), &toll),
        ],
    );
    shell.update_app(read_fights);
}

/// The Fight menu: a search, one Tab stop, and a pick that names its file.
#[test]
fn plan_fight_picker_search() {
    use splat_content::matching::choices::{ROWS_GIVEN, SEARCHES};
    let mut shell = Shell::new("session-plan", Seed::Campaign);
    let shell = &mut shell;
    plan_open(shell, TITLE);
    expect_fights(shell);
    let menu = "id:plan-add-fight-button";
    let most = 6 * (crate::gui::kit::picker::PAGE + 1);
    let open = |shell: &mut Shell| {
        let start = SEARCHES.get();
        shell.click(menu);
        let rows = ROWS_GIVEN.get();
        shell.update(|_, _, cx| cx.notify());
        assert_eq!(SEARCHES.get(), start + 1, "one search for one open");
        let rows = ROWS_GIVEN.get() - rows;
        assert!((1..=most).contains(&rows), "{rows} rows");
    };
    open(shell);
    // A row says what the fight holds, and Enter on a new name makes a fight in the plan.
    shell.target_starting("Shrine of Cinders · XP 400 · Low · 2 × Ember Cultist");
    let start = saved(shell);
    shell.type_text("Ash Gate");
    shell.capture("session-plan__07-new-fight-name__1200x800");
    shell.press("enter");
    shell.expect_in_note("- [[Encounters/Ash Gate|Ash Gate]]", "the new fight");
    let made = shell.campaign().path.join("Encounters/Ash Gate.md");
    assert!(made.is_file() && shell.page() == Page::Sessions);
    shell.expect_unclipped("Edit encounter Ash Gate");
    shell.expect_words("No creatures yet.");
    shell.capture("session-plan__08-new-fight-row__1200x800");
    // A fight that the plan has says so. Its name makes no second one.
    shell.click(menu);
    shell.target_starting("Ash Gate · In the plan");
    shell.type_text("ash gate");
    shell.expect_no_target("Create encounter “ash gate”", "the name is already in use");
    shell.target_starting("Ash Gate · In the plan");
    assert!(!shell.has_text(|text| text.contains("Type another name.")));
    shell.press("escape escape");
    // The first Undo takes the line, and the next one the file. Redo puts both back in turn.
    let planned = saved(shell);
    let words = fs::read_to_string(&made).unwrap();
    shell.press("ctrl-z");
    assert_eq!(saved(shell), start);
    assert!(made.is_file());
    shell.press("ctrl-z ctrl-z");
    assert!(!made.exists());
    shell.press("ctrl-shift-z ctrl-shift-z");
    assert_eq!(fs::read_to_string(&made).unwrap(), words);
    assert_eq!(saved(shell), start);
    shell.press("ctrl-shift-z");
    assert_eq!(saved(shell), planned);
    shell.expect_unclipped("Edit encounter Ash Gate");
    // A sync brings the file back under another path. Redo then makes no second file of one id.
    shell.press("ctrl-z");
    shell.press("ctrl-z ctrl-z");
    let synced = made.with_file_name("Ash Gate (synced).md");
    fs::write(&synced, &words).unwrap();
    shell.press("ctrl-shift-z ctrl-shift-z");
    assert!(!made.exists());
    let why = "did not come back: Encounters/Ash Gate (synced).md has its id now.";
    assert!(shell.has_text(|text| text.contains(why)));
    fs::remove_file(&synced).unwrap();
    shell.update_app(read_fights);
    // The name can become unavailable after Create appears.
    shell.type_in(menu, "ash gate");
    shell.expect_unclipped("Create encounter “ash gate”");
    fs::write(&synced, &words).unwrap();
    shell.click("Create encounter “ash gate”");
    let named = "An encounter or a group is named ash gate.";
    assert!(shell.has_text(|text| text.starts_with(named)));
    assert!(!made.exists());
    assert_eq!(fs::read_to_string(&synced).unwrap(), words);
    shell.press("escape escape");
    fs::remove_file(&synced).unwrap();
    shell.update_app(read_fights);
    // Edit opens a new fight also before the campaign is read again.
    shell.update_app(|app| app.encounters.hold_reads = true);
    shell.type_in(menu, "Ash Keep");
    shell.press("enter");
    shell.click("Edit encounter Ash Keep");
    let edited = shell.read_app(|app| app.encounters.draft_name());
    assert_eq!(edited.as_deref(), Some("Ash Keep"));
    shell.update_app(|app| app.encounters.hold_reads = false);
    shell.click("Back to session");
    // More fights than the rows that one open of the menu may ask for.
    more_fights(shell, &[("Fight", 60)]);
    open(shell);
    shell.press("down tab end");
    let list = shell.expect_bounds("Fights choices", "the list");
    let last = shell.target_starting("Shrine of Cinders · ");
    let last = shell.expect_bounds(&last, "End shows the last row");
    assert!(last.top() >= list.top() && last.bottom() <= list.bottom());
    shell.press("up enter");
    shell.expect_in_note("|Fight 9]]", "Up, then Enter");
    let before = saved(shell);
    shell.type_in(menu, "fight 7");
    assert!(!shell.shows_text("Fight 1"), "the search");
    shell.expect_no_target(
        "Create encounter “fight 7”",
        "the existing fight is available",
    );
    shell.capture("session-plan__02-plan-fight-picker-search__1200x800");
    shell.click_starting("Fight 7 · ");
    shell.expect_unclipped("More actions for Fight 7");
    shell.click("Undo add Fight 7");
    assert_eq!(saved(shell), before);
    // The note's Ctrl+Z takes the picks and the typing back in their order.
    let start = note_words(shell);
    shell.set_note_caret(0);
    shell.focus_note();
    shell.type_text("Birch ");
    let typed = note_words(shell);
    let previous = shell.update_app(|app| app.sessions.acts.next(false).unwrap().id);
    shell.click(menu);
    shell.click_starting("Bridge Ambush · ");
    assert_ne!(note_words(shell), typed);
    let undo = "Undo add Bridge Ambush";
    shell.expect_unclipped(undo);
    let picked = note_words(shell);
    let added = shell.update_app(|app| app.sessions.acts.next(false).unwrap().id);
    assert_ne!(added, previous);
    shell.focus_note();
    shell.undo_to_note(&typed, "the pick");
    shell.settle();
    shell.expect_no_target(undo, "the note took back the pick");
    assert!(!shell.has_text(|text| text.contains("Added “Bridge Ambush”")));
    shell.update_app(move |app| {
        let acts = &mut app.sessions.acts;
        assert_ne!(acts.next(true).map(|act| act.id), Some(added));
        assert_eq!(acts.next(false).unwrap().id, previous);
    });
    shell.press("ctrl-shift-z");
    shell.expect_note(&picked, "Redo puts the pick back");
    shell.click("Recent actions");
    shell.expect_unclipped(undo);
    shell.press("escape");
    shell.focus_note();
    shell.undo_to_note(&typed, "the pick again");
    shell.undo_to_note(&start, "the typing");

    // Two files of one name are two rows. A pick that no link can name is refused in the menu.
    let north = |words: &str| fight_copy(words, "Bridge Ambush");
    let old = |words: &str| words.replace("Bridge Ambush", "Old Bridge");
    let files: [FightFile<'_>; 2] = [
        ("North/Bridge Ambush.md".into(), &north),
        ("Old Bridge.md".into(), &old),
    ];
    write_fights(shell, &files);
    add_toll_houses(shell);
    // At the default size both rosters fit beside the distinguishing folders.
    shell.type_in(menu, "toll house");
    for bank in ["North bank", "South bank"] {
        assert!(shell.has_text(|text| text.ends_with(bank)), "{bank}");
        let row = shell.target_starting(&*format!("Toll House · Encounters/{ROADS}/{bank} · "));
        let facts = row.split_once(bank).unwrap().1;
        assert!(facts.contains("Cinder Wolf") && facts.contains("Ember Cultist"));
        let row = shell.expect_unclipped(&row);
        assert!(
            shell.drawn_words().iter().any(|(words, area)| {
                row.contains(&area.center()) && words.trim() == facts.trim()
            }),
            "{bank} needs {facts}"
        );
    }
    shell.capture("session-plan__09-long-folders__1200x800");
    shell.press("escape escape");
    shell.type_in(menu, "bridge ambush");
    shell.expect_bounds("Bridge Ambush · Encounters", "the first file");
    shell.capture("session-plan__03-two-fights-of-one-name__1200x800");
    shell.click_starting("Bridge Ambush · Encounters/North · ");
    shell.expect_in_note(
        "[[Encounters/North/Bridge Ambush|Bridge Ambush]]",
        "its file",
    );
    let before = note_words(shell);
    shell.type_in(menu, "bridge ambush");
    shell.press("down enter");
    let says = |shell: &mut Shell, why: &str| shell.has_text(|text| text.contains(why));
    let shared = "Another file has the id of Encounters/Bridge Ambush.md";
    assert!(says(shell, shared));
    shell.press("backspace");
    assert!(!says(shell, shared), "new words end the reason");
    shell.target_starting("Bridge Ambush · Encounters/North · In the plan");
    shell.press("escape escape");
    // The pick is decided on the fights as they are at the press.
    shell.type_in(menu, "fight 9");
    let file = shell.campaign().path.join("Encounters/Fight 9.md");
    shell.update_then_press(
        move |root, _, _| {
            fs::remove_file(file).unwrap();
            read_fights(&mut root.app);
        },
        "enter",
    );
    let gone = "Encounters/Fight 9.md is no longer in the campaign";
    assert!(says(shell, gone));
    shell.expect_note(&before, "a refused pick writes nothing");

    // Sync replaced the other Toll House with a second copy of the first.
    shell.press("escape escape");
    let road = shell.campaign().path.join("Encounters").join(ROADS);
    let north = fs::read_to_string(road.join("North bank/Toll House.md")).unwrap();
    fs::write(road.join("South bank/Toll House.md"), north).unwrap();
    shell.update_app(read_fights);
    shell.type_in(menu, "toll house");
    shell.capture_step("session-plan__synced-copies");
    shell.expect_no_target("Create encounter “toll house”", "both copies hold the name");
    for bank in ["North bank", "South bank"] {
        let row = format!("Toll House · Encounters/{ROADS}/{bank}");
        shell.expect_unclipped(&row);
        shell.click(&row);
        shell.expect_contains("the plan cannot link this one");
        shell.expect_contains("Move the extra copy outside the campaign");
        for folder in ["North bank", "South bank"] {
            shell.expect_contains(&format!("{folder}/Toll House.md"));
        }
        shell.expect_note(&before, "neither copy is a safe choice");
    }
}

#[test]
fn keyboard_hints_leave_both_fight_folders_visible() {
    let views = crate::gui::harness::layouts("plan-choice-hints", Seed::Campaign, |shell| {
        plan_open(shell, TITLE);
        add_toll_houses(shell);
        shell.choose_menu("Left panel view", "Editor");
        shell.screen_reader();
        shell.type_in("id:plan-add-fight-button", "toll house");
        shell.press("tab tab home");
        let mut choices = ["North bank", "South bank"].map(|bank| {
            let name = shell.target_starting(&format!("Toll House · Encounters/{ROADS}/{bank}"));
            (shell.expect_unclipped(&name), name, bank)
        });
        choices.sort_by(|a, b| a.0.top().partial_cmp(&b.0.top()).unwrap());
        for (at, (row, name, _)) in choices.iter().enumerate() {
            if at > 0 {
                shell.press("down");
            }
            shell.expect_accessible_focus(name);
            shell.capture_layout(&format!("plan-choice-hints-{at}"));
            for (area, _, bank) in &choices {
                assert!(shell.drawn_in(*area).contains(*bank), "{bank} in its row");
            }
            let facts = name.strip_prefix("Toll House · ").unwrap();
            let drawn = shell.drawn_words();
            if let Some((_, tip)) = drawn.iter().find(|(words, _)| words == facts) {
                assert!(
                    tip.top() >= choices[1].0.bottom(),
                    "hint below both folders"
                );
            } else {
                assert!(
                    shell.drawn_in(*row).contains(facts),
                    "full detail in the row"
                );
            }
        }
        shell.drawn_in(choices[0].0).chars().count()
    });
    assert!(
        views.narrow < views.desktop && views.tall <= views.full_4k,
        "{views:?}"
    );
}

#[test]
fn an_active_fight_gives_the_same_detail_as_hover() {
    let mut shell = Shell::sized("plan-toll-detail", Seed::Campaign, SMALL.0, SMALL.1);
    plan_open(&mut shell, TITLE);
    let patrol = "The lantern patrol by the northern gate of the river settlements";
    let fight = |words: &str| fight_copy(words, patrol);
    write_fights(&mut shell, &[(format!("{patrol}.md"), &fight)]);
    add_toll_houses(&mut shell);
    shell.choose_menu("Left panel view", "Editor");
    shell.screen_reader();
    shell.type_in("id:plan-add-fight-button", "toll house");
    // First the search's clear button, then the list.
    shell.press("tab tab home");
    let rows = |prefix: &str| {
        let mut rows = Vec::new();
        probe::for_each_target(|name, area| {
            if name.starts_with(prefix) {
                rows.push((area.top(), name.to_owned()));
            }
        });
        rows.sort_by(|left, right| left.0.partial_cmp(&right.0).unwrap());
        rows
    };
    let choices = rows("Toll House · ");
    assert_eq!(choices.len(), 2);
    let mut visible = Vec::new();
    for (at, (_, name)) in choices.iter().enumerate() {
        if at > 0 {
            shell.press("down");
        }
        shell.expect_accessible_focus(name);
        let facts = name.strip_prefix("Toll House · ").unwrap();
        let row = shell.expect_unclipped(name);
        shell.expect_unclipped("Find or name a fight");
        shell.capture_step(&format!("session-plan-toll-house__choice-{at}"));
        let drawn = shell.drawn_words();
        visible.push(drawn.iter().any(|(words, _)| words == facts));
        if at == 1 {
            let (_, cut) = drawn
                .iter()
                .find(|(words, area)| row.contains(&area.center()) && words.ends_with('…'))
                .expect("the roster needs a hint in a narrow column");
            let roster = facts.split_once(" bank").unwrap().1.trim();
            shell.hint_at(cut.center(), roster);
            assert!(
                shell.drawn_words().iter().any(|(words, _)| words == facts),
                "hover shows both the folder and the whole roster"
            );
            shell.capture_step("session-plan-toll-house__hover");
        }
    }
    assert_eq!(
        visible,
        [true, true],
        "the keyboard needs full details for {choices:?}"
    );
    // The group number must also be readable when its name is long.
    shell.press("escape escape");
    shell.type_in("id:plan-add-group-button", patrol);
    shell.press("tab tab home");
    let label = format!("Create group “{patrol} 2”");
    shell.expect_accessible_focus(&label);
    shell.capture_step("session-plan-toll-house__name");
    assert!(shell.drawn_words().iter().any(|(text, _)| text == &label));

    // All three titles are cut. Two also need the whole folder and roster in the same hint.
    shell.press("escape escape");
    let long = format!("{patrol} at sunset");
    let sunset = |words: &str| fight_copy(words, &long);
    write_fights(
        &mut shell,
        &[
            (format!("{ROADS}/North bank/{long}.md"), &sunset),
            (format!("{ROADS}/South bank/{long}.md"), &sunset),
        ],
    );
    shell.update_app(read_fights);
    shell.type_in("id:plan-add-fight-button", "lantern patrol");
    shell.press("tab tab home");
    let rows = rows(patrol);
    assert_eq!(rows.len(), 3);
    for (at, (_, row)) in rows.iter().enumerate() {
        if at > 0 {
            shell.press("down");
        }
        shell.expect_accessible_focus(row);
        shell.capture_step(&format!("session-plan-toll-house__long-{at}"));
        let (title, facts) = row.split_once(" · ").unwrap();
        let expected = if title == patrol { title } else { row };
        let drawn = shell.drawn_words();
        let hints: Vec<_> = drawn
            .iter()
            .map(|(s, _)| s.as_str())
            .filter(|s| s.starts_with(patrol) || (title != patrol && *s == facts))
            .collect();
        assert_eq!(hints, [expected], "one hint for the active row");
    }
}

/// A new group opens in Encounters, as an encounter does. Its first save adds it to the plan, and
/// Back goes to its row. In a fight, the plan's group goes to the fight.
#[test]
fn plan_group_assembly() {
    let mut shell = Shell::new("session-plan-groups", Seed::Groups);
    let shell = &mut shell;
    new_session_on_page(shell, "The Crossing");
    shell.choose_menu("Left panel view", "Recordings");
    shell.click("Events");
    expect_fights(shell);
    shell.click("id:plan-add-group-button");
    let watch = format!("{} · ", crate::fixtures::GROUP_WATCH);
    let watch = shell.target_starting(&*watch);
    shell.expect_unclipped(&watch);
    // The name goes on to the editor, where the first letters find a creature.
    shell.type_in("Find or name a group", "Ash Pack");
    shell.capture("session-plan__06-group-menu__1200x800");
    shell.click("Create group “Ash Pack”");
    assert_eq!(shell.page(), Page::Encounters);
    shell.expect_focus("Find a creature");
    shell.type_text("wolf");
    shell.click_through(&["Add Wolf", "Add Wolf"]);
    shell.capture("session-plan-groups__01-new-group__1200x800");
    // The group waits for its save while the DM looks at the note, also as a draft.
    shell.click("Back to session");
    assert!(!note_words(shell).contains("Ash Pack"));
    shell.open_draft("Ash Pack · Encounters");
    shell.show_page(Page::Sessions);
    shell.open_draft("Ash Pack · Encounters");
    shell.press("ctrl-s");
    shell.click("Back to session");
    shell.expect_focus("Ash Pack");
    shell.expect_in_note("Ash Pack", "the saved group joins the plan");
    shell.capture("session-plan-groups__02-back-at-the-row__1200x800");
    shell.click("Add a group");
    shell.type_in("Find or name a group", "Ash Pack");
    shell.target_starting("Ash Pack · In the plan");
    shell.expect_no_target(
        "Create group “Ash Pack”",
        "the new group needs a distinct name",
    );
    shell.expect_unclipped("Create group “Ash Pack 2”");
    shell.capture_step("session-plan-groups__create-another");
    shell.click("Create group “Ash Pack 2”");
    assert_eq!(
        shell.read_app(|app| app.encounters.draft_name()).as_deref(),
        Some("Ash Pack 2")
    );
    shell.click("Back to session");
    assert!(!note_words(shell).contains("Ash Pack 2"));
    // A group takes the name even though it is absent from the Fight list.
    shell.type_in("id:plan-add-fight-button", "Ash Pack");
    shell.expect_no_target("Create encounter “Ash Pack”", "the group owns the name");
    shell.expect_contains("An encounter or a group is named Ash Pack. Type another name.");
    shell.capture_step("session-plan-groups__name-taken");
    shell.press("escape escape");
    let ambush = |words: &str| fight_copy(words, "Ash Pack Ambush");
    write_fights(shell, &[("Ash Pack Ambush.md".into(), &ambush)]);
    shell.update_app(read_fights);
    shell.type_in("id:plan-add-fight-button", "Ash Pack");
    shell.capture_step("session-plan-groups__taken-with-matches");
    shell.target_starting("Ash Pack Ambush · ");
    shell.expect_no_target(
        "Create encounter “Ash Pack”",
        "the group still owns the name",
    );
    shell.expect_contains("An encounter or a group is named Ash Pack. Type another name.");
    shell.type_text(" Ambush");
    shell.target_starting("Ash Pack Ambush · ");
    assert!(!shell.has_text(|text| text.contains("Type another name.")));
    shell.press("escape escape");
    shell.click("Ash Pack");
    shell.expect_words("2 × Wolf");
    shell.click_through(&["Ash Pack", "Edit group Ash Pack"]);
    shell.replace_in("Group name", "Grey Pack");
    shell.click("Back to session");
    shell.expect_focus("Ash Pack");
    shell.open_draft("Grey Pack · Encounters");
    shell.expect_unclipped("Group name");
    shell.click("Discard");
    shell.show_page(Page::Sessions);
    shell.click_through(&["id:plan-add-group-button", "New group"]);
    shell.expect_focus("Group name");
    // Another session does not get the group.
    shell.type_in("Find a creature", "wolf");
    shell.click("Add Wolf");
    shell.show_page(Page::Sessions);
    let mine = shell.selected_session();
    new_session(shell, "The Ford");
    shell.open_draft("New group · Encounters");
    shell.press("ctrl-s");
    shell.expect_contains("not in the plan: its session is not open");
    shell.show_page(Page::Sessions);
    assert!(!note_words(shell).contains("New group"));
    shell.open_session(mine);

    // The group of the plan takes the keyboard in the fight, and joins only at Enter there.
    let group = crate::fixtures::GROUP_GOBLINS;
    shell.click("id:plan-add-group-button");
    shell.click_starting(&format!("{group} · "));
    crate::gui::pages::run::tests_open::open_saved(shell, crate::fixtures::RUN);
    let count = |shell: &mut Shell| shell.read_run(|run| run.state().participants.len());
    let before = count(shell);
    shell.show_page(Page::Sessions);
    shell.click(&format!("Add {group} to fight"));
    assert_eq!(shell.page(), Page::Run);
    shell.expect_unclipped(&format!("Initiative total for {group}"));
    shell.type_text("13");
    assert_eq!(count(shell), before);
}

const VARRA: &str = "Captain Varra Black";

/// Captain Varra at Ashfall Keep, in the index. The file of the captain.
fn captain(shell: &mut Shell) -> std::path::PathBuf {
    let keep = shell.world_entry("Locations/Ashfall Keep.md", "location", "");
    let place = format!("  status: alive\n  in: {{id: {keep}}}\n");
    let varra = shell.world_entry("NPCs/Captain Varra Black.md", "npc", &place);
    shell.reload_index(Some(varra));
    shell.campaign().path.join("NPCs/Captain Varra Black.md")
}

/// A done scene writes a line in the Log of an entry that it links, stamped with its session.
#[test]
fn log_from_play() {
    const WORDS: &str = "told the party who burned the ropes at the ford";
    let mut shell = Shell::new("log-from-play", Seed::Campaign);
    let shell = &mut shell;
    let path = captain(shell);
    let log = || fs::read_to_string(&path).unwrap();
    plan_open(shell, "The Crossing");
    set_plan_text(
        shell,
        &format!("- [x] [[{VARRA}]]\n- [x] [[{VARRA}]]: {WORDS}\n- [ ] [[Ashfall Keep]]\n"),
    );
    flush(shell);
    let short = format!("Add to Log: {VARRA}");
    shell.expect_no_target("Add to Log: Ashfall Keep", "a scene to come has none");
    // A long scene wraps in a narrow note. Its action stays on its first line.
    shell.choose_menu("Left panel view", "Outline");
    let split = shell.expect_unclipped("Resize sessions column").center();
    let right = shell.expect_unclipped("Note text").right();
    let to = gpui::point(right - crate::gui::theme::L - px(420.), split.y);
    shell.drag(split, to);
    shell.expect_unclipped(&short);
    shell.expect_unclipped(&format!("Add to Log: {VARRA}: {WORDS}"));
    shell.capture("log-from-play__01-done-scene-add-to-log__1200x800");
    shell.click("Hide left panel");
    shell.click(&short);
    let field = format!("Log line for {VARRA}");
    shell.expect_bounds(&field, "Lookup opens on the Log");
    shell.type_text("Named the arsonist.");
    shell.press("enter");
    assert!(log().contains("## Log") && log().contains("Named the arsonist."));
    assert!(!note_words(shell).contains("Named the arsonist."));
    shell.capture("log-from-play__02-log-line-added-in-lookup__1200x800");
    shell.click("Close Lookup");
    shell.click("World changes");
    assert!(shell.has_text(|words| words.ends_with(": Named the arsonist.")));
    shell.capture("log-from-play__04-world-changes__1200x800");
    shell.click("World changes");

    // A line that is typed for one session keeps its stamp while another session writes.
    shell.click(&short);
    shell.type_text("Paid the pilot.");
    shell.click("Close Lookup");
    new_session(shell, "The return");
    set_plan_text(shell, &format!("- [x] [[{VARRA}]]: Returned the key.\n"));
    flush(shell);
    shell.click(&format!("Add to Log: {VARRA}: Returned the key."));
    shell.press("enter");
    shell.click(&field);
    shell.press("enter");
    shell.settle();
    let words = log();
    let stamped = |session: &str, line: &str| {
        let mut lines = words.lines();
        lines.any(|at| at.contains(session) && at.contains(line))
    };
    assert!(stamped("Session 2", "Returned the key."), "{words}");
    assert!(stamped("Session 1", "Paid the pilot."), "{words}");
    shell.click("Close Lookup");

    // The entries are those that the note shows as links, in every form of task.
    let [rowan, hobb] = ["Rowan", "Hobb"].map(|name| {
        shell.world_entry(&format!("NPCs/{name}.md"), "npc", "");
        shell.campaign().path.join(format!("NPCs/{name}.md"))
    });
    let id = shell.world_entry("NPCs/Wren.md", "npc", "");
    shell.reload_index(Some(id));
    let hidden = fs::read_to_string(&hobb).unwrap();
    let tasks = "1. [x] Met [the scout](../NPCs/Rowan.md) at dawn %% [[Hobb]] %%\n2. Rest\n   - [x] Saw [[Wren]]\n3. [x] Told [[Rowan]] about [[Unknown]] <!-- splat:check journey=t-road at=24 sum=12345678 -->\n4. [x] [[Rowan]], the guard, fled.\n";
    shell.replace_in_note(
        "## What happened\n",
        &format!("## What happened\n\n{tasks}"),
    );
    shell.expect_bounds("Add to Log: Saw Wren", "a nested task");
    // The line holds the DM's words, and no mark that Splat drew or keeps in the note.
    for (task, line) in [
        ("Met the scout at dawn", ": Met the scout at dawn"),
        ("Told Rowan about", ": Told Rowan about Unknown"),
        ("Rowan, the guard", ": Rowan, the guard, fled."),
    ] {
        let add = shell.target_starting(&*format!("Add to Log: {task}"));
        shell.click(&add);
        shell.press("enter");
        shell.settle();
        let words = fs::read_to_string(&rowan).unwrap();
        assert!(words.trim_end().ends_with(line), "{words}");
        shell.click("Close Lookup");
    }
    assert_eq!(fs::read_to_string(&hobb).unwrap(), hidden);

    // The keyboard reaches the action from the task.
    let short = format!("Add to Log: {VARRA}: Returned the key.");
    let task = note_words(shell).find("Returned the key.").unwrap();
    shell.focus_note_at(task);
    shell.press("escape tab enter");
    shell.expect_bounds(&field, "Tab, then Enter, opens the Log");
    shell.click("Close Lookup");

    // The file of the note goes away under words that are not saved: no session can stamp a line.
    let typed = note_words(shell) + "Typed after the last save.\n";
    set_note(shell, &typed);
    fs::remove_file(session_file(shell)).unwrap();
    shell.refresh_sessions();
    shell.expect_words("Typed after the last save.");
    shell.expect_no_target(&short, "its session is not known");
}

/// A tick is an edit of the note: Ctrl+Z takes it back, a refused save keeps it, and a file that
/// changed outside stays as it is.
#[test]
fn a_tick_of_a_scene_is_an_edit_of_the_note() {
    let mut shell = Shell::new("session-scene-tick", Seed::Campaign);
    let shell = &mut shell;
    new_session_on_page(shell, TITLE);
    set_plan_text(shell, "- [ ] Meet the ferryman\n");
    flush(shell);
    let (note, before) = (note_words(shell), saved(shell));
    let done = before.replace("- [ ] Meet", "- [x] Meet");
    shell.click("Open task: Meet the ferryman");
    shell.press("ctrl-s");
    assert_eq!(saved(shell), done);
    shell.press("ctrl-z ctrl-s");
    assert_eq!(saved(shell), before);

    fail_writes(shell, true);
    shell.click("Open task: Meet the ferryman");
    shell.press("ctrl-s");
    shell.expect_contains("Disk is full");
    shell.expect_unclipped("Done task: Meet the ferryman");
    assert_eq!(saved(shell), before);
    shell.press("ctrl-\\");
    let row = format!("id:session-row-{}", shell.selected_session().unwrap());
    let row = shell.expect_bounds(&row, "the open session");
    assert!(row.contains(&shell.expect_bounds("Unsaved", "its mark").center()));
    fail_writes(shell, false);
    shell.click("Try to save again");
    shell.expect_no_target("Unsaved", "the save holds the tick");
    assert_eq!(saved(shell), done);

    let outside = done.replace("## What happened", "## What happened\n\nObsidian");
    shell.click("Done task: Meet the ferryman");
    fs::write(session_file(shell), &outside).unwrap();
    shell.press("ctrl-s");
    assert_eq!(saved(shell), outside);
    shell.expect_note(&note, "the note keeps the tick, and the DM chooses");
}

/// A scene that links several entries asks which one, by file where the names are equal.
#[test]
fn a_scene_with_two_entries_asks_for_one() {
    const PATHS: [&str; 2] = ["North/Rowan.md", "South/Rowan.md"];
    const ADD: &str = "Add to Log: Scout Smith";
    let name = "Smith · Rowan · South/Rowan.md";
    let layout = crate::gui::harness::layout(
        "session-namesakes",
        Seed::Campaign,
        |shell| {
            captain(shell);
            shell.world_entry(PATHS[0], "npc", "");
            let south = shell.world_entry(PATHS[1], "npc", "");
            shell.reload_index(Some(south));
            plan_open(shell, "The bridge");
            set_plan_text(
                shell,
                &format!(
                    "- [x] [[../North/Rowan|Scout]] [[../South/Rowan|Smith]]\n- [ ] [[{VARRA}]]\n"
                ),
            );
            expect_log_beside_task(shell, "Scout Smith");
            shell.click(ADD);
        },
        |shell| {
            shell.expect_unclipped(Query::menu("Scout · Rowan · North/Rowan.md"));
            shell.expect_unclipped(Query::menu(name));
            let editor = shell.expect_unclipped("Note text");
            shell.press("escape");
            if shell.size().height == px(640.) {
                shell.click(ADD);
                let folder = shell.campaign().path;
                let read = || PATHS.map(|path| fs::read_to_string(folder.join(path)).unwrap());
                let before = read();
                shell.press("end enter");
                shell.type_text("Met at the ford.");
                shell.press("enter");
                assert!(read()[1].contains("Met at the ford.") && read()[0] == before[0]);
                shell.click("Undo add Log line");
                assert_eq!(read(), before);
                shell.click("Close Lookup");
            }
            if (shell.size().width, shell.size().height) == (px(1920.), px(1080.)) {
                // Each editor has its own menu, which gives the keyboard back to its button.
                shell.choose_menu("Left panel view", "Editor");
                let buttons = probe::find_all(ADD);
                assert_eq!(buttons.len(), 2);
                for button in buttons {
                    shell.click_at(button.center());
                    for keys in ["", "escape enter"] {
                        shell.press(keys);
                        let menu = shell.expect_unclipped(Query::menu(name));
                        assert!(menu.top() >= button.bottom());
                        assert!(menu.left() < button.right() && button.left() < menu.right());
                    }
                    shell.press("escape");
                }
                // A sync changes the task of the open menu: where a link goes, or its words.
                let path = session_file(shell);
                let file = path.strip_prefix(shell.campaign().path).unwrap().to_owned();
                let sync = |shell: &mut Shell, from: &str, to: &str| {
                    let words = saved(shell).replace(from, to);
                    shell.synced_change_of(file.to_str().unwrap(), words.as_bytes(), |root| {
                        let note = root.app.sessions.gv_note_snapshot();
                        note.is_some_and(|note| note.words.contains(to))
                    });
                };
                sync(shell, "../South/Rowan|", &format!("{VARRA}|"));
                let smith = format!("Smith · {VARRA}");
                for (from, to) in [("../North/", "../South/"), ("|Scout", "|Guide")] {
                    shell.click_at(probe::find_all(ADD)[1].center());
                    shell.expect_unclipped(Query::menu("Scout · Rowan"));
                    shell.expect_unclipped(Query::menu(&smith));
                    sync(shell, from, to);
                    shell.expect_no_target("Scout · Rowan", "the task of the menu is gone");
                    shell.expect_no_target(&smith, "the unchanged choice closes with the menu");
                }
                set_plan_text(
                    shell,
                    &format!(
                        "- [x] [[../South/Rowan|Guide]] [Scout](../South/Rowan.md) [[../South/Rowan|Guide]] [[{VARRA}]]\n"
                    ),
                );
                let add = format!("Add to Log: Guide Scout Guide {VARRA}");
                shell.settle();
                let buttons = probe::find_all(&add);
                assert_eq!(buttons.len(), 2);
                shell.click_at(buttons[1].center());
                shell.expect_unclipped(Query::menu("Guide, Scout · Rowan"));
                shell.expect_unclipped(Query::menu(VARRA));
                shell.press("escape");
            }
            editor
        },
    );
    assert!(layout.desktop.left() > layout.narrow.left());
    assert!(layout.full_4k.size.width > layout.tall.size.width);
    assert!(layout.tall.size.height > layout.desktop.size.height);
}

fn start_storyline_from_outline(shell: &mut Shell, original: &str, task: &str) {
    shell.choose_menu("Left panel view", "Outline");
    shell.click("Note text");
    shell.set_note_caret(original.find(task).unwrap());
    shell.click("Make storyline…");
}

/// A storyline made from a task leads to the same notes and headings as the task did.
#[test]
fn storyline_copy_keeps_the_task_destinations() {
    use crate::{lookup::NoteFile, world::Go};
    let mut shell = Shell::new("session-story-copy", Seed::Campaign);
    let shell = &mut shell;
    shell.world_entry("Court.md", "location", "");
    let court = shell.world_entry("Places/Court.md", "location", "");
    new_session_on_page(shell, "The gate");
    let original = "## Garden\n\nA bell. ^bell\n\n- [ ] Check [[#Garden]] and [[#^bell|signal]] at [[../Places/Court|the court]]. ^ask\n";
    set_note(shell, original);
    flush(shell);
    shell.reload_index(Some(court));
    let (links, from) = shell.update(|root, _, cx| {
        let session = root.app.sessions.gv_selected();
        let note = &root.app.sessions.gv_note_of(session.unwrap()).unwrap().path;
        let from = crate::gui::pages::sessions::note::document(&root.app.campaigns, note);
        let owner = crate::gui::links::Host::Session(session);
        (crate::gui::links::note_links(root, cx, owner), from)
    });
    let found = links.sections("../Places/Court", from.as_ref());
    let found = found.map(|(key, _)| key);
    assert!(matches!(found, Some(crate::gui::kit::NoteKey::File { id, .. }) if id == court));
    assert!(
        links.sections("./Court", from.as_ref()).is_none(),
        "no such sibling"
    );
    start_storyline_from_outline(shell, original, "Check");
    shell.type_text("Gate/Inner/The signal");
    shell.press("enter");
    shell.settle();
    let campaign = shell.campaign().path;
    let story = campaign.join("Gate/Inner/The signal.md");
    let text = fs::read_to_string(&story).unwrap();
    let index = shell.read_app(|app| app.lookup.index().unwrap());
    let destinations = |words: &str, file: &std::path::Path| {
        let from = NoteFile::session(&campaign, file);
        let links = crate::world::visible_links(words);
        let to = links.map(
            |(_, _, target)| match index.resolve_link(&target, Some(&from)) {
                Go::Item(at, heading) => Some((index.items[at].entry.id, heading)),
                Go::Own(heading) => Some((from.id(), heading)),
                _ => None,
            },
        );
        to.collect::<Vec<_>>()
    };
    let task = destinations(original, &session_file(shell));
    assert_eq!(destinations(&text, &story), task);
    shell.undo_to_note(original, "Undo gives the task back");
}

fn waiting_rest(shell: &mut Shell, session: Option<Uuid>) -> String {
    let rest = shell.update_app(|app| {
        let rest = app.timeline.add(crate::timeline::Kind::LongRest, session);
        app.sessions.count_rest(&mut app.timeline, &rest, true);
        app.timeline.save();
        rest
    });
    shell.settle();
    rest
}

fn iselle_hp(shell: &mut Shell) -> i64 {
    crate::gui::pages::run::tests::hp(shell, "Iselle Marrowind")
}

fn fight_order(shell: &mut Shell, run: Uuid) -> u64 {
    timeline_events(shell)
        .into_iter()
        .find(|event| event.run == Some(run))
        .expect("the fight is on the Timeline")
        .played_order
}

/// The fight waits too, until the DM says which session will take new work.
#[test]
fn a_fight_after_restart_offers_the_waiting_session() {
    for (name, resume, from_screen) in [
        ("fight-resume", true, false),
        ("fight-switch", false, false),
        ("screen-fight-resume", true, true),
        ("screen-fight-switch", false, true),
    ] {
        let mut shell = Shell::new(name, Seed::Campaign);
        new_session_on_page(&mut shell, "Harbor");
        let first = session_file(&mut shell);
        let harbor = shell.selected_session();
        if from_screen {
            set_plan_text(&mut shell, "- [[Shrine of Cinders]]\n");
            shell.click_through(&["DM screen", "Start fight for Shrine of Cinders"]);
            assert_eq!(shell.explicit_play(), harbor);
            ready_planned_fight(&mut shell);
            shell.click("Session");
        } else {
            shell.click_through(&["Play session", "Prep"]);
        }
        new_session_today(&mut shell, "Landing");
        let second = session_file(&mut shell);
        let landing = shell.selected_session();
        let rest = waiting_rest(&mut shell, landing);
        let mut shell = shell.reopen(name);
        let files = || [&first, &second].map(|path| fs::read(path).unwrap());
        let before = files();
        let events = timeline_events(&mut shell);
        let waiting =
            |shell: &mut Shell| shell.read_app(|app| app.sessions.resume_offer().cloned());
        let place = waiting(&mut shell).unwrap();
        assert_eq!(Some(place.session), harbor);
        if from_screen {
            shell.expect_unclipped(Query::under("run-setup-session", "Session 1: Harbor"));
            assert_eq!(iselle_hp(&mut shell), 27, "Harbor has no long rest");
            if resume {
                shell.capture_step("screen-fight-resume__01-reopened");
            }
        } else {
            shell.click_through(&["Encounters", "Start fight for Shrine of Cinders"]);
            assert_eq!(iselle_hp(&mut shell), 38, "Landing previews the rest");
            shell.expect_unclipped(Query::under("run-setup-session", "Session 2: Landing"));
            shell.expect_contains("Session 2");
            ready_planned_fight(&mut shell);
        }
        assert_eq!(shell.explicit_play(), None);
        assert_eq!(shell.read_app(|app| app.sessions.current()), landing);
        assert_eq!(event(&mut shell, &rest).hp_order, 0);
        shell.click("Start round 1");
        shell.expect_unclipped("Use Session 2");
        shell.expect_unclipped("id:fight-session-other");
        shell.expect_contains("Session 1: Harbor");
        for (name, hp) in [
            ("Session 1: Harbor", "27/38"),
            ("Session 2: Landing", "38/38"),
        ] {
            let expected = format!("Iselle Marrowind at {hp}");
            assert!(
                shell.has_text(|words| words.contains(name) && words.contains(&expected)),
                "{name} must predict {expected}"
            );
        }
        if resume && !from_screen {
            shell.capture_step("plan-fight-resume__01-ask");
            for (w, h) in [
                (960., 640.),
                (960., 1080.),
                (1920., 1080.),
                (1920., 2160.),
                (3840., 2160.),
                (1200., 800.),
            ] {
                shell.resize(w, h);
                shell.capture_layout("plan-fight-starting-hp");
                // The carried HP summary still leaves room for the last Setup row.
                shell.expect_unclipped("Detail of Ember Cultist 2");
                let resume = shell.expect_unclipped("Resume session");
                let use_landing = shell.expect_unclipped("Use Session 2");
                let harbor = shell
                    .text_bounds(|s| s.contains("Iselle Marrowind at 27/38"))
                    .unwrap();
                let landing = shell
                    .text_bounds(|s| s.contains("Iselle Marrowind at 38/38"))
                    .unwrap();
                // Both choices already fit at the minimum. Keep the same order as the buttons.
                assert!(harbor.bottom() <= landing.top() && landing.bottom() <= resume.top());
                assert!(resume.right() <= use_landing.left());
            }
        }
        shell.press("escape");
        assert_eq!(waiting(&mut shell), Some(place));
        assert_eq!(timeline_events(&mut shell), events);
        assert_eq!(files(), before);
        assert!(shell.read_app(|app| app.running_fight().is_none()));
        assert_eq!(iselle_hp(&mut shell), if from_screen { 27 } else { 38 });
        let (press, owner, expected) = if resume {
            ("Resume session", harbor, 27)
        } else {
            ("Use Session 2", landing, 38)
        };
        shell.click_through(&["Start round 1", press]);
        let fight = shell.read_run(Run::id);
        assert_eq!(shell.explicit_play(), owner);
        assert_eq!(shell.read_app(|app| app.timeline.run_session(fight)), owner);
        assert_eq!(iselle_hp(&mut shell), expected);
        let order = event(&mut shell, &rest).hp_order;
        let started = fight_order(&mut shell, fight);
        assert_eq!(order > 0, !resume);
        assert!(order < started);
        shell.press("ctrl-j");
        shell.type_text("On the ferry.");
        flush(&mut shell);
        let after = files();
        let chosen = usize::from(!resume);
        assert!(String::from_utf8_lossy(&after[chosen]).contains("On the ferry."));
        assert_eq!(after[1 - chosen], before[1 - chosen]);
        assert_eq!(event(&mut shell, &rest).hp_order, order);
        assert_eq!(timeline_events(&mut shell).len(), events.len() + 1);
    }
}

/// A new note can become the default while a planned fight is still in Setup.
#[test]
fn a_planned_setup_keeps_its_session_until_round_one() {
    let name = "plan-setup-restart";
    let mut shell = Shell::new(name, Seed::Campaign);
    plan_open(&mut shell, "Harbor");
    set_plan_text(&mut shell, "- [[Shrine of Cinders]]\n");
    let harbor = shell.selected_session();
    let first = session_file(&mut shell);
    shell.click("Start fight: Shrine of Cinders");
    assert_eq!(shell.explicit_play(), None);
    ready_planned_fight(&mut shell);
    shell.click("Session");
    new_session_today(&mut shell, "Landing");
    let landing = shell.selected_session();
    let second = session_file(&mut shell);
    let rest = waiting_rest(&mut shell, landing);
    assert_eq!(
        iselle_hp(&mut shell),
        27,
        "Hidden setup still belongs to Harbor"
    );
    shell.open_session(harbor);
    shell.click("Back to setup: Shrine of Cinders");
    assert_eq!(iselle_hp(&mut shell), 27);
    let mut shell = shell.reopen(name);
    assert_eq!(shell.page(), Page::Run);
    assert_eq!(shell.read_app(|app| app.sessions.current()), landing);
    let before = fs::read(&first).unwrap();
    shell.expect_unclipped(Query::under("run-setup-session", "Session 1: Harbor"));
    shell.capture("plan-setup-preview__harbor__1200x800");
    assert_eq!(iselle_hp(&mut shell), 27, "Harbor has no long rest");
    shell.expect_contains("HP 27/38");
    assert_eq!(event(&mut shell, &rest).hp_order, 0);
    shell.click("Start round 1");
    shell.expect_unclipped("Use Session 1");
    shell.press("escape");
    assert_eq!(iselle_hp(&mut shell), 27);
    assert_eq!(event(&mut shell, &rest).hp_order, 0);
    shell.click_through(&["Start round 1", "Use Session 2"]);
    let run = shell.read_run(Run::id);
    assert_eq!(shell.explicit_play(), landing);
    assert_eq!(shell.read_app(|app| app.timeline.run_session(run)), landing);
    assert_eq!(iselle_hp(&mut shell), 38, "Landing has a long rest");
    let order = event(&mut shell, &rest).hp_order;
    assert!(order > 0);
    assert!(order < fight_order(&mut shell, run));
    shell.press("ctrl-j");
    shell.type_text("At the dock.");
    flush(&mut shell);
    assert_eq!(fs::read(first).unwrap(), before);
    assert!(fs::read_to_string(second).unwrap().contains("At the dock."));

    // Whole run is another way to resume this fight, even from the expanded event.
    shell.click_through(&["Fight menu", "Pause fight"]);
    // The long rest changed HP while the sheets were offline.
    shell.expect_contains("Sync has not finished");
    shell.capture_step("plan-setup-preview__pause");
    shell.click("Pause now");
    assert!(!shell.read_app(|app| app.encounters.has_run()));
    shell.click("Session");
    shell.play_shown(harbor.unwrap());
    shell.open_session(landing);
    let events = timeline_events(&mut shell);
    let event = events.iter().find(|event| event.run == Some(run)).unwrap();
    if !shell.read_app(|app| app.sessions.agenda_open()) {
        shell.click("Events");
    }
    shell.update_and_notify(|root| {
        read_fights(&mut root.app);
        root.app.sessions.toggle_row(event.id.clone());
    });
    shell.click("Whole run");
    shell.expect_unclipped("Use Session 2");
    shell.press("escape");
    assert_eq!(shell.explicit_play(), harbor);
    assert_eq!(timeline_events(&mut shell), events);
    assert!(!shell.read_app(|app| app.encounters.has_run()));

    // The active fight must take priority over a possible choice of session.
    crate::gui::pages::run::tests_open::open_saved(&mut shell, crate::fixtures::RUN);
    let active = |shell: &mut Shell| shell.read_run(|run| (run.id(), run.state().log.clone()));
    let before = active(&mut shell);
    assert_ne!(before.0, run);
    shell.click("Session");
    shell.open_session(landing);
    shell.update_and_notify(|root| {
        if root.app.sessions.open_plan_row() != Some(event.id.as_str()) {
            root.app.sessions.toggle_row(event.id.clone());
        }
    });
    shell.click("Whole run");
    shell.expect_no_target("Use Session 2", "this run cannot resume yet");
    shell.expect_contains(crate::encounters::BLOCKED_BY_RUN);
    assert_eq!(shell.explicit_play(), harbor);
    assert_eq!(active(&mut shell), before);
    shell.capture_step("plan-warning-live-run");
}

/// The same two lines in two notes. The choice in Setup must not consume either plan.
#[test]
fn a_planned_fight_can_be_logged_in_another_session() {
    const NAME: &str = "plan-line-in-another-session";
    const PLAN: &str = "- [[Shrine of Cinders]] at dawn\n- [[Shrine of Cinders]] at dusk\n";
    let mut shell = Shell::new(NAME, Seed::Campaign);
    plan_open(&mut shell, "Harbor");
    set_plan_text(&mut shell, PLAN);
    let harbor = shell.selected_session();
    let first = session_file(&mut shell);
    new_session_today(&mut shell, "Landing");
    set_plan_text(&mut shell, PLAN);
    flush(&mut shell);
    let landing = shell.selected_session();
    let second = session_file(&mut shell);
    let before = fs::read(&first).unwrap();
    shell.open_session(harbor);
    shell.click("Start fight: 2 · Shrine of Cinders");
    shell.expect_unclipped("Use Session 1");
    shell.click("Use Session 2");
    let run = shell.read_run(|run| run.id());
    ready_planned_fight(&mut shell);
    shell.click("Session");
    shell.open_session(harbor);
    shell.expect_unclipped("Start fight: 1 · Shrine of Cinders");
    shell.click("Back to setup: 2 · Shrine of Cinders");
    let mut shell = shell.reopen(NAME);
    assert_eq!(shell.read_run(|run| run.id()), run);
    shell.expect_unclipped(Query::under("run-setup-session", "Session 2: Landing"));
    shell.click_through(&["Start round 1", "Resume session"]);
    assert_eq!(shell.read_app(|app| app.timeline.run_session(run)), landing);
    assert!(!shell.has_text(|line| line.contains("cannot find the chosen plan line")));
    shell.press("ctrl-j");
    shell.type_text("A lantern on the dock.");
    flush(&mut shell);
    assert_eq!(fs::read(&first).unwrap(), before);
    let logged = fs::read_to_string(second).unwrap();
    assert!(logged.contains("A lantern on the dock.") && logged.contains(PLAN));
    shell.click("Session");
    for id in [harbor, landing] {
        shell.open_session(id);
        if !shell.read_app(|app| app.sessions.agenda_open()) {
            shell.click("Events");
        }
        for n in [1, 2] {
            shell.expect_unclipped(&format!("Start fight: {n} · Shrine of Cinders"));
        }
    }
}

#[test]
fn a_plan_draft_asks_before_its_first_save() {
    let mut shell = Shell::new("plan-draft-save", Seed::Campaign);
    plan_open(&mut shell, "Harbor");
    let harbor = shell.selected_session();
    let first = session_file(&mut shell);
    new_session_today(&mut shell, "Landing");
    let second = session_file(&mut shell);
    shell.open_session(harbor);
    let files = || [&first, &second].map(|path| fs::read(path).unwrap());
    let before = files();
    let draft = shell.campaign().path.join("Encounters/Inner court.md");
    shell.click_through(&["Add a fight", "New encounter"]);
    shell.replace_in("Encounter name", "Inner court");
    for held in [false, true] {
        if held {
            shell.click_through(&["Back to session", "Encounters"]);
        }
        shell.click("Save and start");
        shell.expect_unclipped("Use Session 1");
        shell.expect_unclipped("Use Session 2");
        shell.press("escape");
        assert_eq!(files(), before);
        assert!(!draft.exists());
        assert_eq!(shell.explicit_play(), None);
        shell.expect_unclipped("Save and start");
    }
}

/// A planned fight can belong to a different session from today's default or the one in play.
#[test]
fn choose_the_session_before_starting_a_planned_fight() {
    let start = "Start fight: Shrine of Cinders";
    let views = crate::gui::harness::layouts("plan-fight-owner", Seed::Campaign, |shell| {
        plan_open(shell, "Harbor");
        set_plan_text(shell, "- [[Shrine of Cinders]]\n");
        shell.replace_in_note(
            "## What happened\n",
            "## What happened\n\nWe lit the lantern.\n",
        );
        flush(shell);
        let harbor = shell.selected_session();
        let first = session_file(shell);
        new_session_today(shell, "Landing");
        let landing = shell.selected_session();
        let second = session_file(shell);
        assert_ne!(harbor, landing);
        shell.open_session(harbor);
        assert_eq!(shell.read_app(|app| app.sessions.current()), landing);
        let files = || [&first, &second].map(|path| fs::read(path).unwrap());
        let before = files();
        let events = timeline_events(shell);
        let ask = |shell: &mut Shell| {
            shell.click(start);
            assert_eq!(
                shell.page(),
                Page::Sessions,
                "choose the destination before opening"
            );
            shell.expect_focus("id:fight-session-cancel");
            for name in ["Use Session 1", "Use Session 2"] {
                shell.expect_unclipped(name);
            }
            shell.expect_contains("Session 1: Harbor");
            shell.expect_contains("Session 2: Landing");
        };
        ask(shell);
        assert!(!shell.has_text(|words| words.contains("Starting HP:")));
        shell.capture_layout("plan-fight-choice");
        shell.press("escape");
        let note = shell.expect_bounds("Note text", "the plan is still open");
        assert_eq!(shell.explicit_play(), None);
        assert_eq!(files(), before);
        assert_eq!(timeline_events(shell), events);
        assert!(!shell.read_app(|app| app.encounters.has_run()));
        shell.play_shown(landing.unwrap());
        shell.open_session(harbor);
        ask(shell);
        shell.click("id:fight-session-cancel");
        assert_eq!(shell.explicit_play(), landing);
        assert_eq!(files(), before);
        ask(shell);
        let bad = bad_fight_links(std::str::from_utf8(&before[0]).unwrap());
        fs::write(&first, &bad).unwrap();
        shell.click("Use Session 1");
        assert_eq!(
            shell.page(),
            Page::Sessions,
            "check the plan after the answer"
        );
        assert_eq!(shell.explicit_play(), landing);
        assert!(!shell.read_app(|app| app.encounters.has_run()));
        shell.expect_contains("carried_fights");
        assert_eq!(timeline_events(shell), events);
        assert_eq!(files(), [bad.into_bytes(), before[1].clone()]);
        fs::write(&first, &before[0]).unwrap();
        check_files(shell);
        ask(shell);
        shell.click("Use Session 1");
        assert_eq!((shell.page(), shell.explicit_play()), (Page::Run, harbor));
        assert_eq!(timeline_events(shell), events, "Setup adds nothing");
        shell.expect_unclipped(Query::under("run-setup-session", "Session 1: Harbor"));
        shell.expect_contains("Session 1");
        shell.capture_layout("plan-fight-chosen");
        let roster = shell.expect_unclipped("Initiative for Brannoch Vale");
        ready_planned_fight(shell);
        shell.click("Start round 1");
        let fight = shell.read_run(Run::id);
        assert_eq!(
            shell.read_app(|app| app.timeline.run_session(fight)),
            harbor
        );
        shell.press("ctrl-j");
        shell.type_text("The lantern is out.");
        flush(shell);
        let after = files();
        assert!(String::from_utf8_lossy(&after[0]).contains("The lantern is out."));
        assert!(String::from_utf8_lossy(&after[0]).contains("We lit the lantern."));
        assert_eq!(
            after[1], before[1],
            "the other session keeps its exact words"
        );
        (roster.left(), note.size.height)
    });
    assert!(views.compact.0 < views.desktop.0 && views.desktop.0 <= views.full_4k.0);
    assert!(views.minimum.1 < views.narrow.1 && views.desktop.1 < views.tall.1);
}

#[test]
fn a_long_session_leaves_room_for_initiative() {
    let views = crate::gui::harness::layouts("plan-setup-title", Seed::Campaign, |shell| {
        let title = "Wolves at the Ford Below the Burning Shrine Road";
        plan_open(shell, title);
        set_plan_text(shell, "- [[Shrine of Cinders]]\n");
        let first = shell.selected_session().unwrap();
        let original = session_file(shell);
        let south = south_session(shell);
        shell.open_session(Some(south.id));
        let mark = shell.update_app(|app| {
            use crate::timeline::{Check, Kind, checks::RoadMark};
            let book = &mut app.timeline;
            book.add(Kind::Day, Some(south.id));
            let journey = book.add(Kind::Travel, Some(south.id));
            let check = Check::new(24, "19 · [[Shrine of Cinders]]".into());
            let mark = RoadMark::new(&journey, &check).unwrap();
            book.edit_event(&journey, |event| {
                event.duration = "2 days".into();
                event.checks = vec![check];
            });
            book.save();
            mark.comment()
        });
        let link = "- [[Shrine of Cinders]]";
        shell.replace_in_note(link, &format!("{link} {mark}"));
        flush(shell);
        shell.play_shown(first);
        shell.open_session(Some(south.id));
        shell.click_through(&["Start fight: Shrine of Cinders", "Use plan"]);
        assert_eq!(shell.explicit_play(), Some(south.id));
        let label = format!(
            "Session 1: {title} (South/{}) · Day 2 · Travel",
            crate::sessions::path_name(&south.path)
        );
        let name = shell.expect_unclipped(Query::under("run-setup-session", &label));
        let why = shell.read_app(|app| app.encounters.run().unwrap().setup_blocked().unwrap());
        let ready = shell.expect_unclipped(Query::under("run-setup-ready", &why));
        shell.capture_layout("plan-setup-title");
        let roster = probe::find_in_view("Name of Brannoch Vale")
            .unwrap()
            .1
            .size
            .height;
        let fight = shell.drawn_words().into_iter().any(|(words, _)| {
            matches!(
                words.as_str(),
                "Shrine of Cinders" | "Setup: Shrine of Cinders"
            )
        });
        assert!(fight, "the whole fight name stays in the header");
        if shell.size().width >= px(1920.) {
            use crate::gui::theme::PANEL_MIN_WIDTH;
            let ability = shell.expect_unclipped("run-ability-strength");
            let score = shell.expect_unclipped("run-score-strength");
            let check = shell.expect_unclipped("Strength +4");
            let skill = shell.expect_unclipped("Acrobatics +1");
            assert!(
                ability.size.width <= PANEL_MIN_WIDTH && skill.size.width <= PANEL_MIN_WIDTH,
                "keep both roll tables compact: {ability:?}, {skill:?}"
            );
            assert_eq!(
                score.left(),
                shell.expect_unclipped("run-score-dexterity").left()
            );
            assert!(check.left() == ability.left() && check.right() >= score.right());
            assert!(shell.drawn_in(check).contains("Strength"));
            assert!(shell.drawn_in(skill).contains("Acrobatics"));
            let handling = shell.expect_unclipped("Animal Handling +1");
            assert_eq!(skill.right(), handling.right());
            assert!(shell.drawn_in(handling).contains("Animal Handling"));
            let facts = shell.expect_text("Perception 14".into());
            if shell.size().width >= px(3840.) {
                assert!(facts.left() > skill.right(), "facts use the third column");
            } else {
                assert!(facts.top() > ability.bottom(), "facts follow abilities");
            }
        }
        let message = shell.drawn_in(ready);
        assert!(
            message.contains("Brannoch Vale"),
            "initiative reason: {message}"
        );
        assert!(!name.intersects(&ready), "session and readiness overlap");
        let shown = shell.drawn_in(name);
        assert!(shown.starts_with("South/Session 1 - Wolves"), "{shown}");
        assert!(shown.ends_with(" · Day 2"), "{shown}");
        assert!(message.ends_with("need initiative."), "{message}");
        // A separate suffix starts at the edge of the name's box, leaving
        // the unused width of the next letter after the ellipsis.
        let drawn = shell.drawn_words();
        shell.screen_reader();
        for (area, line, end, hint) in [
            (name, &shown, "· Day 2", &label),
            (ready, &message, "need initiative.", &why),
        ] {
            if shell.size().width <= px(1200.) {
                assert!(line.ends_with(&format!("… {end}")), "{line}");
            }
            shell.accessible("Label", hint);
            shell.hint_at(area.center(), hint);
            assert!(
                shell
                    .drawn_words()
                    .iter()
                    .any(|(words, at)| { !area.contains(&at.center()) && words == hint }),
                "full hint outside the label: {hint}"
            );
            assert!(
                drawn
                    .iter()
                    .any(|(words, at)| area.contains(&at.center()) && words == line),
                "paint the name and its ending with one word space: {line}"
            );
        }
        shell.pointer_batch(vec![crate::gui::harness::pointer::hover(gpui::point(
            px(0.),
            px(0.),
        ))]);

        // The two sessions still share a number after one title changes.
        let text = fs::read_to_string(&original).unwrap();
        fs::write(
            &original,
            text.replace(title, "Lanterns on the Old Coast Road"),
        )
        .unwrap();
        shell.refresh_sessions();
        let label = format!("Session 1: {title} · Day 2 · Travel");
        let name = shell.expect_unclipped(Query::under("run-setup-session", &label));
        let plain = shell.drawn_in(name);
        assert!(
            plain.starts_with("Session 1: Wolves") && plain.ends_with(" · Day 2"),
            "{plain}"
        );
        shell.capture_layout("plan-setup-shared-number");
        shell.hint_at(name.center(), &label);
        // With the splitter at its usual upper limit, both tables fit and the
        // facts have extra room below them, short of a third column.
        shell.click("Brannoch Vale");
        shell.update(|_, _, cx| {
            use crate::gui::kit::edge;
            let width = crate::gui::theme::PANEL_DRAG_MAX_WIDTH;
            edge::set_column_width(edge::SETUP.key(), Some(f32::from(width)), cx);
            cx.notify();
        });
        shell.capture_layout("plan-setup-checks");
        let (stats, mask) = Query::from("run-stats").control();
        let ability = shell.expect_unclipped("run-ability-strength");
        if shell.size().width >= px(1920.) {
            use crate::gui::theme::{L, PANEL_MIN_WIDTH};
            let skill = shell.expect_unclipped("Acrobatics +1");
            assert!(stats.size.width > px(608.), "a wider pane: {stats:?}");
            assert!(ability.size.width <= PANEL_MIN_WIDTH && skill.size.width <= PANEL_MIN_WIDTH);
            let gap = skill.left() - ability.right();
            assert!(
                (gap - L).abs() < px(1.),
                "the tables stay together: {gap:?}"
            );
            let facts = shell.expect_text("Passive:".into());
            assert!(facts.left() == stats.left() && facts.top() > ability.bottom());
        }
        (
            shown.chars().count(),
            message.chars().count(),
            message == why,
            roster,
            plain.chars().count(),
            stats.intersect(&mask).size,
        )
    });
    // Wide rosters move the destination beside the title and give readiness its own line.
    assert!(views.minimum.0 < views.compact.0, "{views:?}");
    assert!(views.minimum.4 < views.compact.4, "{views:?}");
    assert!(
        views.minimum.3 < views.narrow.3 && views.desktop.3 < views.tall.3,
        "{views:?}"
    );
    assert!(views.compact.1 < views.desktop.1, "{views:?}");
    assert!(
        views.desktop.2 && views.tall.2 && views.full_4k.2,
        "{views:?}"
    );
    assert!(views.desktop.0 <= views.full_4k.0, "{views:?}");
    let checks = views.map(|view| view.5);
    assert!(checks.minimum.height < checks.narrow.height, "{checks:?}");
    assert!(checks.compact.width < checks.desktop.width, "{checks:?}");
}

#[test]
fn the_fight_choice_distinguishes_identically_named_sessions() {
    let mut shell = Shell::sized("plan-fight-folders", Seed::Campaign, 960., 640.);
    plan_open(&mut shell, "Harbor");
    set_plan_text(&mut shell, "- [[Shrine of Cinders]]\n");
    flush(&mut shell);
    let first = shell.selected_session().unwrap();
    let other = Uuid::from_u128(701);
    let file = session_file(&mut shell);
    let name = crate::sessions::path_name(&file);
    let folder = file.parent().unwrap().join("South");
    fs::create_dir(&folder).unwrap();
    let note = saved(&mut shell).replacen(&first.to_string(), &other.to_string(), 1);
    let target = folder.join(&name);
    fs::write(&target, note).unwrap();
    shell.refresh_sessions();
    shell.play_shown(first);
    shell.open_session(Some(other));
    shell.click("Start fight: Shrine of Cinders");
    shell.expect_focus("id:fight-session-cancel");
    shell.expect_contains(&format!("Plan · South/{name}"));
    shell.expect_contains(&format!("Session in play · {name}"));
    shell.capture("plan-fight-folders__choice__960x640");
    let before = fs::read(&file).unwrap();

    // A sync claims the offered plan before the DM chooses the session still in play.
    let manifest = folder.join("Campaign.md");
    let words = crate::library::note_text("Other", "campaign", Some("other"));
    let plan = fs::read(&target).unwrap();
    fs::write(&manifest, &words).unwrap();
    shell.click("id:fight-session-other");
    assert_eq!(shell.page(), Page::Sessions);
    assert!(!shell.read_app(|app| app.encounters.has_run()));
    assert_eq!(shell.explicit_play(), Some(first));
    shell.expect_contains(&format!("South/{name} belongs to another campaign"));
    assert_eq!(fs::read_to_string(&manifest).unwrap(), words);
    assert_eq!(fs::read(&target).unwrap(), plan);
    assert_eq!(fs::read(&file).unwrap(), before);
    shell.capture("plan-fight-folders__changed-owner__960x640");

    fs::remove_file(manifest).unwrap();
    shell.refresh_sessions();
    shell.open_session(Some(other));
    shell.click("Start fight: Shrine of Cinders");
    shell.click("Use plan");
    assert_eq!(shell.explicit_play(), Some(other));
    shell.screen_reader();
    let label = format!("Session 1: Harbor (South/{name})");
    let at = shell.expect_unclipped(Query::under("run-setup-session", &label));
    shell.accessible("Label", &label);
    shell.hint_at(at.center(), &label);
    shell.capture_step("plan-fight-folders__setup");
    let run = ready_planned_fight(&mut shell);
    shell.click("Start round 1");
    assert_eq!(
        shell.read_app(|app| app.timeline.run_session(run)),
        Some(other)
    );
    shell.press("ctrl-j");
    shell.type_text("The southern gate.");
    flush(&mut shell);
    assert!(
        fs::read_to_string(target)
            .unwrap()
            .contains("The southern gate.")
    );
    assert_eq!(fs::read(file).unwrap(), before);
}

/// A planned fight from its setup to the first turn, with the players' totals typed in order.
#[test]
fn prep_to_table() {
    const PLAYERS: [(&str, &str); 5] = [
        ("Brannoch Vale", "15"),
        ("Iselle Marrowind", "19"),
        ("Kestrel Dunmoor", "21"),
        ("Oren Thistlewick", "11"),
        ("Sable Harrowgate", "13"),
    ];
    // The dice come from the shell's name: this one rolls the cultists 11, a tie with Oren.
    let mut shell = Shell::new("prep-to-table-6", Seed::Campaign);
    let shell = &mut shell;
    plan_open(shell, TITLE);
    expect_fights(shell);
    shell.click("Add a fight");
    shell.click_starting("Shrine of Cinders · ");
    let state_beside = |shell: &mut Shell, button: &str| {
        use crate::gui::theme::{S, Type};
        let button = shell.expect_unclipped(button);
        let under = button.center().y + S..button.bottom() + Type::Small.line_px();
        let mut words = shell.texts();
        words.retain(|(_, at)| under.contains(&at.center().y));
        let words = words.into_iter().map(|(words, _)| words);
        words.collect::<Vec<_>>().join(" ")
    };
    let start = "Start fight: Shrine of Cinders";
    let planned = state_beside(shell, start);
    assert!(planned.contains("Ember Cultist"), "{planned}");
    shell.click(start);
    assert_eq!(shell.page(), Page::Run);
    // One row says how far the open fight is, and goes back to it. A second plan of the same
    // encounter stays a plan from the setup to the results.
    shell.click("Session");
    let link = "- [[Encounters/Shrine of Cinders|Shrine of Cinders]]";
    shell.replace_in_note(link, &format!("{link}\n{link}"));
    let open_fight = |shell: &mut Shell, back: &str, state: &str, pending: &str| {
        shell.click("Session");
        assert_eq!(state_beside(shell, back), state);
        assert_eq!(state_beside(shell, pending), planned);
        shell.click(back);
    };
    open_fight(
        shell,
        "Back to setup: 1 · Shrine of Cinders",
        "Fight · Setup",
        "Start fight: 2 · Shrine of Cinders",
    );
    assert_eq!(shell.page(), Page::Run);
    shell.capture("prep-to-table__01-run-setup__1200x800");
    shell.click_through(&["More actions for Brannoch Vale", "Edit"]);
    let clears = ["Current HP", "Maximum HP", "Initiative bonus"];
    let clears = clears.map(|label| shell.expect_bounds(&format!("Clear {label}"), label).left());
    assert!(clears.iter().all(|left| *left == clears[0]), "{clears:?}");
    shell.capture("prep-to-table__03-correct-in-setup__1200x800");
    // A player who did not come moves no field, and is not waited for.
    let absent = PLAYERS[0].0;
    let fields = |shell: &mut Shell| {
        PLAYERS.map(|(player, _)| shell.bounds(&format!("Initiative for {player}")))
    };
    let before = fields(shell);
    shell.click(&format!("Here: {absent}"));
    assert_eq!(fields(shell), before);
    let why = shell.read_app(|app| app.encounters.run().unwrap().setup_blocked().unwrap());
    let ready = shell.expect_unclipped(Query::under("run-setup-ready", &why));
    let message: String = shell
        .texts()
        .into_iter()
        .filter_map(|(words, at)| ready.contains(&at.center()).then_some(words))
        .collect();
    assert!(
        message.ends_with("and 3 more need initiative."),
        "{message}"
    );
    assert!(shell.drawn_in(ready).ends_with("need initiative."));
    shell.capture("prep-to-table__04-absent-at-start__1200x800");
    shell.click(&format!("Here: {absent}"));
    shell.click_through(&["Roll NPCs", &format!("Initiative for {absent}")]);
    for (at, (_, total)) in PLAYERS.iter().enumerate() {
        shell.type_text(total);
        if at + 1 < PLAYERS.len() {
            shell.press("enter");
        }
    }
    for (player, total) in PLAYERS {
        let typed = shell.read_run(|run| {
            let mut all = run.state().participants.iter();
            all.find(|p| p.name == player).unwrap().initiative
        });
        assert_eq!(typed.map(|typed| typed.to_string()).as_deref(), Some(total));
    }
    shell.capture("prep-to-table__07-all-initiative-entered__1200x800");
    // A tie moves by its arrow, and the ready line names who goes first.
    let places = || -> Vec<_> {
        let names = probe::names().into_iter();
        names.filter(|name| name.starts_with("Place of ")).collect()
    };
    shell.settle();
    let before = places();
    let tie = shell.target_starting("Move Oren Thistlewick before ");
    shell.click(&tie);
    let after = places();
    assert_ne!(before, after);
    let first = after.iter().find_map(|place| place.strip_suffix(": 1st"));
    let first = first.unwrap().trim_start_matches("Place of ").to_owned();
    assert!(shell.has_text(|words| words.contains(&format!("{first} goes first"))));
    shell.capture("prep-to-table__08-shared-roll-order__1200x800");
    shell.click("Start round 1");
    let phase = shell.read_run(|run| run.state().phase.clone());
    assert_eq!(phase, crate::encounter_run::Phase::Running);
    // The rail says that the sync waits for an account, and the menu of the fight connects one.
    shell.expect_unclipped("id:rail-account");
    shell.expect_contains("Not connected");
    shell.click("Fight menu");
    shell.expect_unclipped("Connect D&D Beyond");
    shell.press("escape");
    shell.capture("prep-to-table__09-first-turn__1200x800");
    shell.click("Session");
    shell.capture("prep-to-table__10-open-fight__1200x800");
    open_fight(
        shell,
        "Back to fight: Shrine of Cinders",
        "Fight · Round 1",
        start,
    );
    shell.click_through(&["Fight menu", "End fight…", "id:run-end-confirm"]);
    let back = "Back to results: Shrine of Cinders";
    open_fight(shell, back, "Fight · Ended · Round 1", start);
    assert_eq!(shell.page(), Page::Run);
    // The note of the encounter goes away. The event still leads to its open run.
    let note = shell
        .campaign()
        .path
        .join("Encounters/Shrine of Cinders.md");
    fs::remove_file(&note).unwrap();
    shell.focus_window_again();
    shell.click("Session");
    shell.expect_no_target(start, "no file to start from");
    shell.expect_unclipped(back);
}

/// A saved layout with no tile for the current section, and room for one below the plan.
pub(super) fn saved_grid_without_scene(shell: &mut Shell) {
    shell.click("DM screen");
    shell.outside_change(br#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
        { "id": "players", "col": 0, "row": 0, "cols": 4, "rows": 3, "tabs": [{ "id": "party", "kind": "party" }] },
        { "id": "plan", "col": 4, "row": 0, "cols": 4, "rows": 4, "tabs": [{ "id": "plan", "kind": "encounters" }] },
        { "id": "pin", "col": 8, "row": 0, "cols": 4, "rows": 5, "tabs": [{ "id": "pin", "kind": "section", "heading": "What happened" }] },
        { "id": "book", "col": 0, "row": 3, "cols": 4, "rows": 8, "tabs": [{ "id": "book", "kind": "lookup" }] }
    ] } ] }"#);
}

pub(super) fn add_current_scene(shell: &mut Shell) {
    shell.click_through(&["Arrange", "Add tile"]);
    shell.expect_unclipped("Current section");
    shell.click_through(&["Current section", "Done"]);
    shell.expect_bounds("tile Current section", "the reader has its own tile");
}

const SECTIONS: &str = "## Crossing\n\nMeet [[Rowan]] at the pier. %% [[Spy]] %%\n\n### Current\n\nSlow.\n\n## Tower\n\nWatch the hill.\n\n## What happened\n\n";

/// The outline opens, adds and moves the sections of the note as text steps.
#[test]
fn planner_moves_through_the_sections() {
    for (width, height) in [(960., 640.), (1200., 800.), (1920., 1080.)] {
        let mut shell = Shell::sized("planner", Seed::Campaign, width, height);
        let shell = &mut shell;
        new_session_on_page(shell, "The ferry");
        // The first letter in a prompt opens its line and keeps its place.
        for (words, heading, typed) in [
            ("## First\n## Last", "First", "## First\n\nMara\n\n## Last"),
            ("## First\n## Last", "Last", "## First\n## Last\n\nMara"),
        ] {
            set_note(shell, words);
            shell.click_through(&["Sections", heading]);
            assert_eq!(note_words(shell), words);
            let top = |shell: &mut Shell| shell.text_bounds(|line| line == heading).unwrap().top();
            let before = top(shell);
            shell.type_text("Mara");
            assert_eq!((note_words(shell), top(shell)), (typed.to_owned(), before));
            shell.undo_to_note(words, "Undo takes the line too");
        }
        set_note(shell, SECTIONS);
        shell.choose_menu("Left panel view", "Outline");
        shell.click("Crossing");
        shell.expect_bounds(Query::under("outline-scroll", "Rowan"), "a visible link");
        shell.expect_no_target("Spy", "a link in a comment");
        shell.click("What happened");
        let editor = note_handle(shell);
        assert_eq!(shell.inspect(|cx| editor.caret(cx)), SECTIONS.len());
        shell.capture_step("planner__00-empty-heading");
        shell.click("Tower");
        shell.choose_menu("Sections", "Crossing");
        shell.capture_step("planner__01-outline");
        shell.click("id:outline-pin");
        shell.press("enter");
        let undo = shell.target_starting("Undo pin “Crossing” in Table, column ");
        shell.click(&undo);
        shell.expect_no_target(&undo, "the pin is gone");

        shell.click_through(&["Move section down"]);
        let moved = note_words(shell);
        assert!(moved.starts_with("## Tower\n\nWatch the hill.\n\n## Crossing"));
        assert!(moved.contains("### Current\n\nSlow.\n\n## What happened"));
        shell.undo_to_note(SECTIONS, "a move is a text step");
        shell.click("Tower");
        shell.choose_menu("Sections", "Crossing");
        shell.click("id:outline-add");
        shell.expect_in_note("Slow.\n\n## New section\n\n## Tower", "after the subtree");
        shell.undo_to_note(SECTIONS, "a new section is a text step");

        // Lookup stays open at a change of section, as at a change of page.
        shell.press("ctrl-k");
        shell.click("Tower");
        assert!(shell.lookup_open());
        shell.screen_reader();
        shell.accessible("Button", "Insert link at the cursor");
        let cursor = shell.expect_text("At the cursor".into());
        let link = shell.expect_unclipped("Insert link at the cursor");
        assert!(shell.drawn_in(link).contains("Insert link"));
        let story = shell.expect_unclipped("Make storyline…");
        let pin = shell.expect_unclipped("Pin selected section");
        let tower = shell.expect_unclipped(Query::under("outline-scroll", "Tower"));
        assert!(cursor.bottom() <= link.top() && link.right() <= story.left());
        assert!(story.bottom() <= tower.top() && tower.bottom() <= pin.top());
        let up = shell.expect_unclipped("Move section up");
        assert_eq!(
            up.center().y,
            shell.expect_unclipped("Move section down").center().y
        );
        shell.capture_step("planner__04-lookup");
        shell.click_through(&["Close Lookup", "Crossing"]);
        assert!(!shell.lookup_open());

        set_note(shell, "##\n\nLoose.\n");
        let row = Query::under("outline-scroll", "Untitled section");
        shell.expect_bounds(row, "a heading with no words has a name");
        // Two sections of one name are told apart, and the outline's row follows a move.
        let twice = SECTIONS.replace("## What", "## Tower\n\nThe other hill.\n\n## What");
        set_note(shell, &twice);
        shell.click("Sections");
        shell.expect_bounds(Query::menu("Tower · 2 of 2"), "the second Tower");
        shell.click(Query::menu("Tower · 1 of 2"));
        shell.click("Move section down");
        let outline = shell.expect_bounds("Session outline", "the outline");
        let ring = (0..20).find_map(|_| {
            shell.press("shift-tab");
            let row = shell.bounds("Keyboard row");
            row.filter(|row| outline.contains(&row.center()))
        });
        let row = Query::under("outline-scroll", "Tower · 2 of 2");
        let row = shell.expect_bounds(row, "the moved Tower");
        assert!(row.contains(&ring.expect("Shift+Tab reaches the outline").center()));
        shell.press("enter");
        let at = note_words(shell).find("Tower\n\nWatch the hill.").unwrap();
        assert_eq!(shell.inspect(|cx| editor.caret(cx)), at);
    }
}

/// Play keeps its own section and session while the DM reads and writes another place in Prep.
#[test]
fn planner_and_play_keep_different_places() {
    for (width, height) in [(960., 1080.), (1920., 2160.)] {
        let mut shell = Shell::sized("planner-play", Seed::Campaign, width, height);
        let shell = &mut shell;
        let _outside = (width == 960.).then(|| external_sessions(shell));
        saved_grid_without_scene(shell);
        new_session_on_page(shell, "The ferry");
        set_note(shell, SECTIONS);
        shell.choose_menu("Left panel view", "Outline");
        shell.click_through(&["Tower", "Crossing", "Play session"]);
        assert_eq!(shell.page(), Page::Screen);
        shell.expect_no_target("tile Current section", "Play leaves the layout alone");
        shell.capture_step("planner__02-play");
        let place = |shell: &mut Shell| {
            shell.read_app(|app| {
                let tiles = &app.screen.screen().unwrap().grids[0].tiles;
                let mut found = tiles
                    .iter()
                    .filter(|tile| tile.title() == "Current section");
                found.next().map(|tile| tile.place)
            })
        };
        add_current_scene(shell);
        let tile = shell.expect_bounds("tile Current section", "the reader");
        let words = shell.text_bounds(|line| line.contains("Slow.")).unwrap();
        assert!(tile.contains(&words.center()), "with its own heading");
        assert!(!shell.has_text(|line| line.contains("Watch the hill.")));
        let added = place(shell).unwrap();
        shell.click("Arrange");
        shell.press("alt-5 down shift-down enter");
        let resized = place(shell).unwrap();
        assert_eq!(resized.row, added.row + 1);
        assert_eq!(resized.span.rows, added.span.rows + 1);
        shell.capture_step("planner__05-resized");
        shell.click("Arrange");
        shell.press("alt-5 delete enter");
        assert!(place(shell).is_none());
        shell.click_through(&["Recent actions", "Undo remove tile “Current section”"]);
        assert_eq!(place(shell), Some(resized));

        // Another section in Prep does not move play. `Show in play` does.
        shell.click_through(&["Prep", "Tower", "Return to play"]);
        assert_eq!(shell.section_title(), "Crossing", "play stays");
        shell.click_through(&["Prep", "Show in play"]);
        assert_eq!(shell.section_title(), "Tower", "play follows");
        // The live section stays itself through a rename and a move past its namesake.
        let twice = SECTIONS.replace("## What", "## Tower\n\nThe other hill.\n\n## What");
        for (words, live) in [
            (twice.clone(), "Tower · 1 of 2"),
            (twice.replacen("## Tower", "## Beacon", 1), "Beacon"),
            (twice, "Tower · 1 of 2"),
        ] {
            shell.click("Prep");
            set_note(shell, &words);
            shell.click("Return to play");
            assert_eq!(shell.section_title(), live, "the live section");
            let shown = shell.has_text(|text| text.contains("Watch the hill"));
            assert!(shown, "{live}");
        }
        shell.click("Sections");
        shell.expect_bounds("Tower · 1 of 2 (checked)", "the live section is marked");
        shell.capture_step("planner__06-headings");
        shell.press("down enter");
        shell.settle();
        assert!(shell.has_text(|line| line.contains("The other hill.")));
        shell.press("ctrl-j");
        shell.type_text("The ferry left.");
        shell.press("escape");
        shell.expect_in_note("The ferry left.", "a quick note is in the same draft");

        // A new session in Prep is not the one in play.
        let live = shell.selected_session();
        shell.click("Prep");
        new_session(shell, "The landing");
        let next = shell.selected_session();
        assert_eq!(shell.read_app(|app| app.sessions.current()), live);
        shell.choose_menu("Left panel view", "Compare");
        assert!(shell.shows_text("Read only"));
        shell.expect_unclipped("Comparison session");
        shell.capture_step("planner__03-previous");
        shell.click("Return to play");
        assert_eq!(shell.selected_session(), live);
        shell.click("Sections");
        shell.press("up enter");
        assert_eq!(shell.section_title(), "Tower · 1 of 2");
        let path = session_file(shell);
        shell.click("Prep");
        assert_eq!(shell.selected_session(), next);
        // While the outline of this session is open, another program puts a namesake first.
        shell.choose_menu("Left panel view", "Outline");
        let whole = fs::read_to_string(&path).unwrap();
        let first = "## Tower\n\nA new hill.\n\n## Tower";
        fs::write(&path, whole.replacen("## Tower", first, 1)).unwrap();
        shell.click("Return to play");
        assert_eq!(shell.section_title(), "Tower · 2 of 3", "play stays");
        assert!(shell.has_text(|line| line.contains("Watch the hill.")));
        fs::write(&path, &whole).unwrap();
        shell.update_and_notify(|root| root.app.sessions.check_files());
        assert_eq!(shell.section_title(), "Tower · 1 of 2");
        shell.click("Prep");
        shell.choose_menu("Left panel view", "Compare");
        // Another program takes the live section away. Its namesake is not the live section.
        let first = "## Tower\n\nWatch the hill.\n\n";
        assert!(whole.contains(first), "{whole}");
        fs::write(&path, whole.replace(first, "")).unwrap();
        shell.click("Return to play");
        shell.expect_contains("The last section is missing or its name is repeated.");
        fs::write(&path, whole).unwrap();
        shell.update_and_notify(|root| root.app.sessions.check_files());
        shell.choose_menu("Choose section", "Tower · 1 of 2");
        shell.click("Prep");
        // A live section that left the note is asked for again.
        shell.click("Open Session 1");
        assert_eq!(shell.selected_session(), live);
        set_note(shell, "## Crossing\n\nSlow.\n");
        shell.settle();
        shell.click("Return to play");
        shell.expect_unclipped("Choose section");
    }
}

/// A task becomes a storyline with its words, and a storyline's reminder shows in the section
/// that links its place and is cleared by its Log line.
#[test]
fn storylines_from_a_session_task_and_at_the_table() {
    for (width, height) in [(960., 640.), (960., 1080.), (1920., 1080.)] {
        let mut shell = Shell::sized("story-prep", Seed::Campaign, width, height);
        let shell = &mut shell;
        shell.world_entry("Places/Court.md", "location", "");
        let resolved = "  status: resolved\n";
        let story = shell.world_entry("Storylines/The seal.md", "storyline", resolved);
        let folder = shell.campaign().path.join("Storylines");
        let path = folder.join("The seal.md");
        let text = fs::read_to_string(&path).unwrap();
        fs::write(&path, text + "\n## Reminders\n\n- [[../Places/Court|Court]]: A clerk might warn the judge.\n- [[Court]]: Check the wax. ^wax\n").unwrap();
        new_session_on_page(shell, "The writ");
        shell.reload_index(Some(story));
        let original = "## Garden\n\nGo to [[../Places/Court|Court]].\n\n## River\n\nNo clerk. `[[Court]]` %% [[Court]] %%\n\n## Open threads\n\n- [ ] Return the lantern to [[../Places/Court|Court]].  ^lamp-1\n";
        set_note(shell, original);
        start_storyline_from_outline(shell, original, "lantern");
        shell.type_text("A lantern");
        shell.capture_step("story-prep__01-title");
        expect_draft_picker(shell);
        shell.expect_unclipped("Storyline title");
        let create = shell.target_starting("Create storyline “A lantern”");
        shell.expect_unclipped(&create);
        if height == 640. {
            continue;
        }
        shell.press("enter");
        shell.settle();
        let now = original.replace("  ^lamp-1", " [[A lantern]]  ^lamp-1");
        assert_eq!(note_words(shell), now);
        let file = fs::read_to_string(folder.join("A lantern.md")).unwrap();
        let start =
            "# A lantern\n\nReturn the lantern to [[../Places/Court|Court]].\n\n## Party plan";
        assert!(file.contains(start), "{file}");
        shell.reload_index(None);

        shell.click_through(&["Garden", "Play session"]);
        shell.settle();
        shell.capture_step("story-prep__02-live");
        let next = shell.expect_unclipped("Next · 1 of 2");
        shell.click("Next · 1 of 2");
        assert_eq!(shell.expect_unclipped("Next · 2 of 2").origin, next.origin);
        let wax = "Log outcome for The seal · Court · Check the wax.";
        set_note(shell, &format!("{now}\n## Notes\n\nA bell rings.\n"));
        shell.expect_bounds(wax, "an edit elsewhere keeps the reminder");
        // At minimum width, exercise keyboard access for the same action.
        if width == 960. {
            tab_to(shell, wax);
            shell.press("enter");
        } else {
            shell.click(wax);
        }
        shell.expect_bounds("Log and clear", "the Log in Lookup");
        shell.insert_text("The seal is intact.");
        assert_eq!(shell.section_title(), "Garden", "beside Lookup");
        shell.capture_step("story-prep__03-lookup");
        shell.press("escape");
        shell.expect_unclipped("Discard Log line");
        shell.press("escape");
        assert!(!shell.lookup_open());
        shell.click_through(&["Lookup", "Log line for The seal"]);
        shell.press("enter");
        shell.settle();
        let saved = fs::read_to_string(&path).unwrap();
        let line = "The seal is intact. · [[Court]] ^wax";
        assert!(saved.contains(line), "{saved}");
        assert!(saved.contains("A clerk might warn") && !saved.contains("Check the wax"));
        shell.wait_until("the other reminder stays", |root| {
            let index = root.app.lookup.index();
            index.is_some_and(|i| i.items[i.position(story).unwrap()].reminders.len() == 1)
        });
        shell.settle();
        shell.expect_bounds("id:story-record-0", "the other reminder");
        let tile = "screen-tile-table-current-scene-box";
        shell.click(Query::under(tile, "Sections"));
        shell.click(Query::menu("River"));
        shell.expect_no_target("id:story-record-0", "River links no Court");
    }
}

/// Each way into an editor sees the one copy of the note. Only an explicit save can edit a plan.
#[test]
fn every_visit_finds_one_editor() {
    use crate::{history::Step, places::Places, sessions::page::PlanAct};
    use splat_encounters_ui::encounters::ListAction;

    let mut shell = Shell::new("editor-visits", Seed::OwnedGroups);
    new_session_on_page(&mut shell, "First plan");
    flush(&mut shell);
    let first = session_file(&mut shell);
    new_session(&mut shell, "Second plan");
    flush(&mut shell);
    let second = session_file(&mut shell);
    let notes = || [&first, &second].map(|path| fs::read_to_string(path).unwrap());
    let before = notes();
    let campaign = shell.campaign();
    let read = |path: &str| fs::read_to_string(campaign.path.join(path)).unwrap();
    let id_of = |text: &str| splat_content::content::file_id(text).whole().unwrap();
    let shrine = "Encounters/Shrine of Cinders.md";
    let parent = id_of(&read(shrine));
    for route in [
        "list", "row", "Groups", "Back", "Forward", "settled", "link", "plan", "fight", "Undo",
        "restart",
    ] {
        for state in ["clean", "active", "waiting", "inside", "replaced"] {
            let case = format!("{route} / {state}");
            let inside = state == "inside";
            let group = matches!(
                route,
                "Groups" | "plan" | "Back" | "Forward" | "settled" | "link"
            );
            let (path, name) = if inside {
                ("Encounter Groups/Shrine Reserve.md", "Shrine Reserve")
            } else if group {
                ("Encounter Groups/Rival Team.md", "Rival Team")
            } else {
                (shrine, "Shrine of Cinders")
            };
            let text = read(path);
            let id = id_of(&text);
            let owner = if inside { parent } else { id };
            let mut places = Places::default();
            shell.update_app(|app| {
                app.encounters = Default::default();
                app.encounters.refresh_now(&campaign, &[]);
                app.page = Page::Timeline;
                places.observe(app);
                app.page = Page::Encounters;
                let page = &mut app.encounters;
                assert!(page.return_to(Some(owner)), "{case}");
                page.read_owned_groups();
                if state != "clean" {
                    if inside {
                        page.edit_group(id, |g| g.name = "My words".into());
                    } else {
                        page.rename("My words");
                    }
                }
                places.observe(app);
                if matches!(state, "waiting" | "inside" | "replaced") {
                    app.encounters.back();
                }
            });
            let replaced = state == "replaced";
            let new = Uuid::new_v4();
            if replaced {
                let other = text
                    .replace(&id.to_string(), &new.to_string())
                    .replace(name, "Other file");
                fs::write(campaign.path.join(path), other).unwrap();
                shell.update_app(|app| app.encounters.refresh_now(&campaign, &[]));
            }
            if route == "row" {
                shell.update_and_notify(|root| {
                    let app = &mut root.app;
                    app.encounter_section = crate::EncounterSection::Ready;
                    if app.encounters.editor_open() {
                        app.encounters.back();
                    }
                });
                shell.settle();
                if state == "clean" || replaced {
                    shell.click(&format!("id:edit:{path}"));
                } else {
                    shell.click(&format!("id:resume-draft:{owner}"));
                }
            }
            if route == "settled" {
                places = Places::default();
                shell.update_and_notify(|root| {
                    let app = &mut root.app;
                    app.encounters.return_to(None);
                    app.encounters.reveal = None;
                    app.encounter_section = crate::EncounterSection::Ready;
                    places.observe(app);
                    assert!(app.encounters.return_to(Some(owner)), "{case}");
                    places.observe(app);
                    assert!(places.go(Step::Back, None, app), "{case}");
                });
                shell.settle();
                shell.update_and_notify(|root| {
                    let app = &mut root.app;
                    places.observe(app);
                    assert!(places.go(Step::Forward, None, app), "{case}");
                });
                shell.settle();
            }
            shell.update_app(|app| {
                match route {
                    "row" | "settled" => {}
                    "list" => app
                        .encounters
                        .list_act(ListAction::Edit(shrine.into()), &campaign),
                    "Groups" => app
                        .encounters
                        .list_act(ListAction::OpenGroup(path.into()), &campaign),
                    "Back" | "Forward" => {
                        let step = if route == "Back" {
                            app.page = Page::Timeline;
                            places.observe(app);
                            Step::Back
                        } else {
                            assert!(places.go(Step::Back, None, app), "{case}");
                            Step::Forward
                        };
                        assert!(places.go(step, None, app), "{case}");
                    }
                    "link" => crate::gui::links::Host::Encounter(id).open(app, name),
                    "plan" => {
                        app.page = Page::Sessions;
                        app.plan_act(PlanAct::EditGroup(id));
                    }
                    "fight" => app.edit_run_encounter(owner),
                    "Undo" => {
                        let page = &mut app.encounters;
                        assert!(page.return_to(Some(owner)), "{case}");
                        page.discard();
                        let act = page.acts.newest_first().next().unwrap().id;
                        crate::design::acts::undo(page, |page| &mut page.acts, act);
                    }
                    "restart" => {
                        let mut drafts = splat_content::recovery::Drafts::new(Some(campaign.id));
                        app.encounters.recover(&mut drafts);
                        drafts.restart();
                        app.encounters = Default::default();
                        app.encounters.refresh_now(&campaign, &[]);
                        app.encounters.recover(&mut drafts);
                        assert!(app.encounters.return_to(Some(owner)), "{case}");
                    }
                    _ => unreachable!(),
                }
                assert!(route != "plan" || app.page == Page::Encounters, "{case}");
                let page = &mut app.encounters;
                page.read_owned_groups();
                let other = replaced && matches!(route, "list" | "row" | "Groups");
                let expected = if other { new } else { owner };
                assert_eq!(page.open.id(), Some(expected), "{case}");
                let shown = if inside {
                    &page.group(id).unwrap().name
                } else {
                    &page.open.title().unwrap().1
                };
                let words = if other {
                    "Other file"
                } else if state == "clean" {
                    name
                } else {
                    "My words"
                };
                assert_eq!(shown, words, "{case}");
                let copies = |id| {
                    page.editors()
                        .filter(|e| {
                            e.id() == Some(id)
                                || e.draft
                                    .as_ref()
                                    .is_some_and(|d| d.groups.iter().any(|g| g.id == id))
                        })
                        .count()
                };
                assert_eq!(copies(id), 1, "{case}");
                assert_eq!(copies(expected), 1, "{case}");
            });
            if replaced {
                fs::write(campaign.path.join(path), text).unwrap();
            }
            flush(&mut shell);
            assert_eq!(notes(), before, "{case}");
        }
    }

    // A delayed reveal after Back belongs to that step, even when a group changed owners.
    let child = id_of(&read("Encounter Groups/Shrine Reserve.md"));
    shell.update_and_notify(|root| {
        let app = &mut root.app;
        root.places = Places::default();
        app.encounters = Default::default();
        app.encounters.refresh_now(&campaign, &[]);
        app.page = Page::Encounters;
        assert!(app.encounters.return_to(Some(child)));
        root.places.observe(app);
        app.page = Page::Timeline;
        root.places.observe(app);
        assert!(app.encounters.return_to(Some(parent)));
        app.encounters.read_owned_groups();
        app.encounters
            .edit_group(child, |g| g.name = "Changed inside".into());
        app.encounters.back();
    });
    shell.press("alt-left");
    assert_eq!(shell.read_app(|app| app.encounters.open.id()), Some(parent));
    shell.update_and_notify(|root| {
        root.app.encounters.back();
        root.app.encounters.reveal = Some(crate::encounters::Reveal::Note(
            child,
            crate::EncounterSection::Groups,
        ));
    });
    shell.settle();
    assert_eq!(
        shell.read_app(|app| app.encounter_section),
        crate::EncounterSection::Groups
    );
    shell.press("alt-right");
    assert_eq!(shell.page(), Page::Timeline, "Forward survived the reveal");
    shell.press("alt-left");
    shell.click("DM screen");
    shell.press("alt-right");
    assert_eq!(shell.page(), Page::Screen, "a new visit ends Forward");
}
