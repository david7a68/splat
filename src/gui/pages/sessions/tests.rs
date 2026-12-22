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
fn plan_rewards_layout() {
    let views = crate::gui::harness::layout(
        "plan-rewards",
        Seed::Plain,
        |shell| {
            shell.click("Session");
            expect_fights(shell);
            let last = shell.read_app(|app| {
                app.sessions
                    .gv_notes()
                    .iter()
                    .find(|note| note.label().contains(crate::fixtures::PLAIN_LAST))
                    .unwrap()
                    .id
            });
            shell.update_and_notify(|root| root.app.sessions.gv_choose(last));
            shell.click("Plan");
        },
        |shell| {
            for fight in [crate::fixtures::PLAIN_OLDER, crate::fixtures::PLAIN_PLAYED] {
                shell.expect_unclipped(&format!("Include XP: {fight}"));
            }
            shell.expect_unclipped("Note text").size
        },
    );
    assert!(
        views.tall.height > views.desktop.height,
        "a taller window leaves more of the session note in view"
    );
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

/// Scenes in the plan: task lines are rows in the note's order;
/// where the closed rows with the scenes do not fit the plan, the scenes fold under `N scenes`
/// on the heading's line, which opens them in place and closes them again.
#[test]
fn plan_scenes_and_their_fold() {
    // An NPC at a place, linked by a scene, and a done scene in plain words.
    let scenes = "- [[Bridge Ambush]]\n- [ ] [[Warden Ostrel]]\n- [x] The miller is the informer\n- [[Shrine of Cinders]]\n";
    for (size, name) in [((1200.0, 800.0), "1200x800"), (SMALL, "960x640")] {
        let mut shell = Shell::with_size(
            "session-plan-scenes",
            Seed::Campaign,
            gpui::size(px(size.0), px(size.1)),
        );
        let keep = shell.world_entry("Locations/Ashfall Keep.md", "location", "");
        let warden = shell.world_entry(
            "NPCs/Warden Ostrel.md",
            "npc",
            &format!("  status: alive\n  in: {{id: {keep}}}\n"),
        );
        // The Keep's Cellar is far down its note, so a link to it shows where it opens.
        let keep_file = shell.read_app(|app| {
            let campaign = app.campaigns.active_campaign().unwrap().path;
            campaign.join("Locations/Ashfall Keep.md")
        });
        let mut keep_words = std::fs::read_to_string(&keep_file).expect("the Keep's file");
        for at in 1..=60 {
            keep_words.push_str(&format!("\nThe hall's stone, line {at}.\n"));
        }
        keep_words.push_str("\n## Cellar\n\nSteps go down into the dark.\n");
        for at in 1..=60 {
            keep_words.push_str(&format!("\nThe cellar's stone, line {at}.\n"));
        }
        std::fs::write(&keep_file, keep_words).expect("the Keep's longer note");
        shell.reload_index(Some(warden));
        expect_fights(&mut shell);
        new_session_on_page(&mut shell, "The Crossing");
        set_plan_text(&mut shell, scenes);
        shell.click("Plan");
        // The scene's link finds its NPC, with its kind, status and place; Tonight counts the
        // four rows under it.
        let (count, scene) = shell.update(|root, _, _| {
            let index = root.app.lookup.index();
            super::with_plan(root, |sessions, _, book, plan| {
                let view = sessions.gv_plan(book, plan, index.as_deref());
                let scene = view.rows.iter().find_map(|(row, _)| match row {
                    crate::sessions::page::PlanRow::Scene(scene)
                        if scene.words.contains("Warden Ostrel") =>
                    {
                        Some((scene.detail.clone(), scene.not_found))
                    }
                    _ => None,
                });
                (sessions.gv_plan_count(book, plan, index.as_deref()), scene)
            })
            .expect("a plan")
        });
        assert_eq!(count, 4, "{name}: Tonight counts four rows");
        assert_eq!(
            scene,
            Some((Some("NPC · alive · Ashfall Keep".to_owned()), false)),
            "{name}: the scene's entry is found"
        );
        let folded = |shell: &mut Shell| {
            shell.update(|root, _, _| {
                let index = root.app.lookup.index();
                super::with_plan(root, |sessions, _, book, plan| {
                    sessions.gv_plan(book, plan, index.as_deref()).fold
                })
                .flatten()
            })
        };
        assert_eq!(folded(&mut shell), None, "{name}: the scenes fit the plan");
        if name == "1200x800" {
            let original = note_words(&mut shell);
            set_note(
                &mut shell,
                &original.replace("[[Shrine of Cinders]]", "[[Bridge Ambush]]"),
            );
            let second = crate::gui::kit::probe::unique_name(|name| {
                name.starts_with("id:plan-fight-open-") && name.ends_with("-1")
            })
            .expect("a second row for the same fight");
            shell.click(&second);
            let open = shell.update(|root, _, _| {
                let index = root.app.lookup.index();
                super::with_plan(root, |sessions, _, book, plan| {
                    sessions
                        .gv_plan(book, plan, index.as_deref())
                        .rows
                        .iter()
                        .filter_map(|(row, _)| {
                            if let crate::sessions::page::PlanRow::Fight(fight) = row {
                                Some(fight.open)
                            } else {
                                None
                            }
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap()
            });
            assert_eq!(open, [false, true]);
            shell.click(&second);
            set_note(&mut shell, &original);
        }
        // A lead wider than its slot lost its left edge to the plan's scroll mask.
        shell.expect_unclipped("Not done: Warden Ostrel");
        shell.expect_unclipped("Done: The miller is the informer");
        let fight = shell.target_starting("id:plan-fight-open-Encounters/Bridge Ambush.md-0");
        shell.expect_unclipped(&fight);
        let note = shell.expect_unclipped("Note text");
        let rules = crate::gui::kit::probe::find_all("Plan row rule");
        assert_eq!(rules.len(), 4);
        assert!(
            rules.iter().all(|rule| rule.right() == note.right()),
            "plan dividers reach the note edge"
        );
        shell.capture(&format!(
            "session-plan-scenes__01-scenes-in-the-plan__{name}"
        ));
        if name == "1200x800" {
            // A scene's link goes where its whole target says: a note at its heading, and a
            // Timeline event by its id.
            // An event of no session: the plan's rows stay as they are.
            let event = shell.update(|root, _, cx| {
                let id = root.app.timeline.add(crate::timeline::Kind::Day, None);
                cx.notify();
                id
            });
            let words = note_words(&mut shell);
            set_note(
                &mut shell,
                &words.replace(
                    "- [ ] [[Warden Ostrel]]\n- [x] The miller is the informer\n",
                    &format!(
                        "- [ ] **Down** the [[Ashfall Keep#Cellar|stairs]] with a [map](https://example.org)\n- [ ] Recall [[Timeline#^{event}|the oath]]\n"
                    ),
                ),
            );
            // The formatted note hides these plan lines while Plan is open.
            shell.expect_unclipped("map");
            assert!(shell.has_text(|words| words.contains("Down") && !words.contains("**")));
            shell.capture("session-plan-scenes__02-inline-words__1200x800");
            shell.expect_unclipped("stairs");
            shell.expect_unclipped("the oath");
            shell.click("stairs");
            let shown = shell.read(|root| {
                let crate::lookup::panel_view::Showing::Entry(at) = root.app.lookup.showing()
                else {
                    return None;
                };
                let index = root.app.lookup.index()?;
                index.items.get(at).map(|item| item.entry.id)
            });
            assert_eq!(shown, Some(keep), "the scene's link opens Ashfall Keep");
            // Lookup shows the note at its Cellar: the heading is in view, and no line above it.
            let texts = shell.texts();
            let cellar = texts.iter().any(|(words, _)| words == "Cellar");
            let above = texts
                .iter()
                .filter(|(words, bounds)| {
                    words.starts_with("The hall's stone") && bounds.size.height > px(0.0)
                })
                .count();
            assert!(
                cellar && above == 0,
                "the scene's link opens Ashfall Keep at its Cellar: heading shown {cellar}, \
                 {above} lines above it shown"
            );
            assert_ne!(
                shell.read(|root| root.app.timeline_page.selected.clone()),
                Some(event.clone()),
                "the event is not shown before its link is pressed"
            );
            shell.click("the oath");
            assert_eq!(
                shell.read(|root| (root.app.page, root.app.timeline_page.selected.clone())),
                (crate::Page::Timeline, Some(event)),
                "the scene's event link shows that event on the Timeline"
            );
            continue;
        }
        // By the fold step, the plan has a third scene.
        shell.replace_in_note(
            "- [x] The miller is the informer\n",
            "- [x] The miller is the informer\n- [ ] Pay the toll\n",
        );
        // More rows than the plan holds with its scenes: they fold, the next fight in view.
        for _ in 0..4 {
            shell.click_through(&["id:plan-add-more-button", "Day"]);
        }
        assert_eq!(
            folded(&mut shell),
            Some((3, true)),
            "{name}: the scenes give way to the rows"
        );
        let scene_rows = || {
            crate::gui::kit::probe::names()
                .iter()
                .filter(|name| name.starts_with("id:plan-scene-box-"))
                .count()
        };
        assert_eq!(scene_rows(), 0, "{name}: folded scenes draw no rows");
        shell.capture(&format!("session-plan-scenes__08-scenes-folded__{name}"));
        // `3 scenes` opens them in place, and closes them again.
        shell.click("3 scenes");
        assert_eq!(folded(&mut shell), Some((3, false)));
        assert_eq!(scene_rows(), 3, "the scenes show");
        shell.click("3 scenes");
        assert_eq!(folded(&mut shell), Some((3, true)));
        shell.click("Fold caret: 3 scenes");
        assert_eq!(scene_rows(), 3, "the caret also opens the scenes");
    }
}

/// After an add, the row after the new one scrolls into view above the plan's footer, so its action needs no extra gesture.
#[test]
fn plan_add_reveals_its_row() {
    let mut shell = Shell::sized("session-plan-reveal", Seed::Campaign, SMALL.0, SMALL.1);
    new_session_on_page(&mut shell, TITLE);
    shell.click("Plan");
    // A long plan: many days, made as the Timeline makes them, with no reveal of their own.
    shell.update_and_notify(|root| {
        let session = root.app.sessions.gv_selected();
        for _ in 0..12 {
            root.app.timeline.add(crate::timeline::Kind::Day, session);
        }
    });
    shell.click_through(&["Rest", "Add long rest to Timeline"]);
    let added = timeline_events(&mut shell).last().unwrap().id.clone();
    let row = shell
        .bounds(&format!("id:plan-event-{added}"))
        .expect("the new row is drawn");
    let undo = shell.expect_unclipped("Undo add Long rest");
    let strip = shell.expect_unclipped("Add a fight");
    assert!(
        strip.bottom() <= row.top(),
        "the Add strip stays above the last row"
    );
    assert!(
        row.top() >= px(0.0) && row.bottom() <= undo.top(),
        "the added row is in view above the footer: {row:?}, footer at {undo:?}"
    );
    shell.capture("session-plan-reveal__01-added-row-in-view__960x640");
    expect_fights(&mut shell);
    shell.click_through(&["Add a fight", "Shrine of Cinders"]);
    shell.expect_unclipped("More actions for Shrine of Cinders");
    shell.expect_unclipped("Undo add Shrine of Cinders");
    // An editor moves the encounter file between the picker and Start.
    let path = shell.read_app(|app| {
        app.campaigns
            .active_campaign()
            .unwrap()
            .path
            .join("Encounters/Shrine of Cinders.md")
    });
    let moved = path.with_extension("aside");
    std::fs::rename(&path, &moved).unwrap();
    shell.click("Start fight: Shrine of Cinders");
    assert_eq!(shell.page(), crate::Page::Sessions);
    shell.expect_unclipped("Open Encounters");
    std::fs::rename(&moved, &path).unwrap();
    shell.click("Open Encounters");
    assert_eq!(shell.page(), crate::Page::Encounters);
}

#[test]
fn a_sync_after_resuming_from_plan_stops_both_deletes() {
    use splat_encounters_ui::encounters::ListAction;
    use std::fs;
    let mut shell = Shell::new("plan-resume-sync", Seed::Campaign);
    new_session_on_page(&mut shell, TITLE);
    shell.click_through(&[
        "Plan",
        "Add a fight",
        "Bridge Ambush",
        "Resume fight: Bridge Ambush",
    ]);
    let path = shell.read_run(|run| run.path().unwrap().to_owned());
    shell.click("Pause fight");
    shell.close_if_asked();
    shell.click("Session");
    if !shell.has_target("Add a fight") {
        shell.click("Plan");
    }
    shell.click("More actions for Bridge Ambush");
    let target = shell.read_app(|app| app.encounters.saved_files().at(&path).unwrap().target());
    let original = fs::read(&path).unwrap();
    let copy = path.with_file_name("sync copy.json");
    fs::write(&copy, &original).unwrap();
    let expect_both = |site: &str| {
        assert_eq!(
            fs::read(&path).unwrap(),
            original,
            "{site} keeps the resumed fight"
        );
        assert_eq!(
            fs::read(&copy).unwrap(),
            original,
            "{site} keeps the restored copy"
        );
    };
    shell.click("Delete the saved run");
    assert!(
        shell.has_text(|words| words.contains("Several files")),
        "Plan explains the restored duplicate"
    );
    expect_both("Plan");
    // Dispatch the other host's command with the same row that was on screen before sync.
    let why = shell.update_app(|app| {
        let active = app.campaigns.active_campaign().unwrap();
        app.encounters.list_act(ListAction::Delete(target), &active);
        app.encounters.take_refusal().unwrap_or_default()
    });
    assert!(
        why.contains("Several files"),
        "Encounters explains the restored duplicate"
    );
    expect_both("Encounters");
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

/// The plan's rows change their order by keys, by the row menu and by a drag. Each move keeps
/// the record of its write: its Undo puts back the bytes (or the story order) from before, only
/// while the file holds what the move wrote. Part of `plan_add_and_undo`.
fn plan_order(shell: &mut Shell) {
    use crate::sessions::page::RowId;
    let read = |path: &std::path::Path| std::fs::read_to_string(path).expect("the note's file");
    let first = shell.selected_session().expect("the session");
    // Two items with one line, each with its own nested line; the Log holds the same line.
    let plan = "## Plan for tonight\n\n- [ ] Meet the ferryman\n- [ ] Cross the ford\n  - at dawn\n- [[Bridge Ambush]]\n- [ ] Cross the ford\n  - at dusk\n";
    let words = note_words(shell);
    set_note(
        shell,
        &words.replace("## Plan for tonight\n", plan).replace(
            "## What happened\n",
            "## What happened\n\n- [ ] Cross the ford\n",
        ),
    );
    shell.update_app(|app| app.sessions.flush());
    expect_fights(shell);
    let path = session_file(shell);
    let start = read(&path);
    let expect_file = |expected: &str, why: &str| {
        assert_eq!(read(&path), expected, "{why}");
    };
    assert!(start.contains(plan), "the plan as written: {start}");
    let (meet, dawn, bridge, dusk) = (
        "- [ ] Meet the ferryman\n",
        "- [ ] Cross the ford\n  - at dawn\n",
        "- [[Bridge Ambush]]\n",
        "- [ ] Cross the ford\n  - at dusk\n",
    );
    let order = |items: [&str; 4]| -> String {
        start.replacen(&format!("{meet}{dawn}{bridge}{dusk}"), &items.concat(), 1)
    };
    // A second session, with its own note: its rows are B, in another file.
    new_session(shell, "The Ford");
    let second = shell.selected_session().expect("the session");
    shell.replace_in_note(
        "## Plan for tonight\n",
        "## Plan for tonight\n\n- [ ] Pay the toll\n- [ ] Wake the miller\n",
    );
    shell.update_app(|app| app.sessions.flush());
    let second_path = session_file(shell);
    // Events of the first session around one of the second: A, X, B in story order.
    let (inn, river) = shell.update(|root, _, cx| {
        let book = &mut root.app.timeline;
        let mut add = |title: &str, session: uuid::Uuid| {
            let event = book.add(crate::timeline::Kind::ShortRest, Some(session));
            book.events_mut()
                .iter_mut()
                .find(|e| e.id == event)
                .expect("the event")
                .title = title.into();
            event
        };
        let events = (
            add("Rest at the inn", first),
            add("Rest on the road", second),
            add("Rest by the river", first),
        );
        book.touch();
        cx.notify();
        (events.0, events.2)
    });
    let open = |shell: &mut Shell, session: uuid::Uuid| {
        shell.choose_menu("Left panel view", "All sessions");
        shell.click(&format!("id:session-row-{session}"));
        shell.expect_unclipped("Add a fight");
    };
    open(shell, first);
    let focus_row = |shell: &mut Shell, row: RowId| {
        let handle = shell.read(|root| {
            root.pages
                .sessions
                .plan
                .row_focus
                .get(&row)
                .cloned()
                .expect("the row's focus")
        });
        let focus = handle.clone();
        shell.update(move |_, window, cx| focus.focus(window, cx));
        handle
    };
    let dusk_row = RowId::Item {
        line: "- [ ] Cross the ford".into(),
        nth: 1,
    };

    // A: Alt+Up on the second of two equal rows moves that one, with its nested line, and only
    // its bytes: the Log's line of the same words stays. The keyboard stays on it.
    let handle = focus_row(shell, dusk_row.clone());
    shell.press("alt-up");
    let after_a = order([meet, dawn, dusk, bridge]);
    expect_file(&after_a, "Alt+Up moved the focused row whole");
    assert!(
        shell.update(move |_, window, _| handle.is_focused(window)),
        "the keyboard stays on the moved row"
    );
    shell.expect_unclipped("Not done: Cross the ford · at dusk");
    // B, unrelated, in another file: a row of the second session moves by its menu.
    open(shell, second);
    let second_start = read(&second_path);
    shell.click_through(&["More actions for Wake the miller", "Move up"]);
    let after_b = read(&second_path);
    assert_ne!(after_b, second_start, "Move up moved the miller");
    // Undo of A puts back A's bytes; B's file keeps B.
    open(shell, first);
    shell.click("Undo move Cross the ford · at dusk");
    expect_file(&start, "Undo move put back the bytes from before");
    assert_eq!(read(&second_path), after_b, "B's move stays");
    // The Undo's button is gone: the keyboard goes to the row it moved back.
    let back = shell.read(|root| root.pages.sessions.plan.row_focus.get(&dusk_row).cloned());
    let back = back.expect("the row's focus");
    assert!(
        shell.update(move |_, window, _| back.is_focused(window)),
        "Undo move gives the keyboard to the row it moved back"
    );

    // Two moves in one note: the second ends the first's Undo, and its own Undo is exact.
    let handle = focus_row(shell, dusk_row.clone());
    shell.press("alt-up");
    let first_move = read(&path);
    drop(handle);
    shell.click_through(&["More actions for Meet the ferryman", "Move down"]);
    assert_eq!(read(&path), order([dawn, meet, dusk, bridge]));
    shell.expect_no_target(
        "Undo move Cross the ford · at dusk",
        "a later move of the same note ends the older Undo",
    );
    shell.click("Undo move Meet the ferryman");
    expect_file(&first_move, "the second Undo puts back its own bytes");

    shell.click("More actions for Cross the ford · at dusk");
    assert!(
        shell.shows_text("Includes 1 nested line"),
        "removal names the nested line"
    );
    shell.click("Remove from plan");
    expect_file(
        &first_move.replacen(dusk, "", 1),
        "only dusk and its instruction leave",
    );
    shell.click("Undo remove Cross the ford · at dusk");
    expect_file(&first_move, "Undo restores both items beside one another");

    // A reorder outside Splat that keeps every name: the Undo refuses, keeps the file, and
    // stays.
    shell.click_through(&["More actions for Meet the ferryman", "Move down"]);
    let moved = read(&path);
    assert_eq!(moved, order([dawn, meet, dusk, bridge]));
    let synced = order([dawn, meet, bridge, dusk]);
    std::fs::write(&path, &synced).expect("the outside edit");
    shell.update_and_notify(|root| root.app.sessions.check_files());
    shell.expect_no_target("Undo move Meet the ferryman", "the note changed since");
    expect_file(&synced, "the outside order stays");
    std::fs::write(&path, &start).expect("the plan as it was");
    shell.update_and_notify(|root| root.app.sessions.check_files());

    // A jump to another session (Lookup, a link) saves the note first; the list's rows wait
    // while a save failed, so they are not this path.
    let jump = |shell: &mut Shell, session: uuid::Uuid| {
        shell.update_and_notify(move |root| root.app.sessions.select(Some(session)));
    };
    let fail_move = |shell: &mut Shell| {
        shell.update_app(|app| app.sessions.gv_fail_note_writes(Some(28)));
        let _handle = focus_row(shell, dusk_row.clone());
        shell.press("alt-up");
    };
    // A move whose save failed is written when the DM opens another session; the draft that
    // made it is gone when the DM comes back. Its Undo puts back the bytes from before the move
    // at once: the move holds the record of the write that wrote it.
    fail_move(shell);
    shell.update_app(|app| app.sessions.gv_fail_note_writes(None));
    jump(shell, second);
    expect_file(
        &order([meet, dawn, dusk, bridge]),
        "the switch wrote the move",
    );
    open(shell, first);
    shell.click("Undo move Cross the ford · at dusk");
    expect_file(
        &start,
        "the Undo of a move written at a switch puts back the file's bytes",
    );
    // A move whose own save failed is written by Try to save again; its Undo then puts back the
    // file's bytes at once, as a move saved at once does.
    fail_move(shell);
    expect_file(&start, "the failed save wrote nothing");
    shell.update_app(|app| app.sessions.gv_fail_note_writes(None));
    shell.click("Try to save again");
    expect_file(
        &order([meet, dawn, dusk, bridge]),
        "Try to save again wrote the move",
    );
    shell.click("Undo move Cross the ford · at dusk");
    expect_file(
        &start,
        "the Undo of a move saved late puts back the file's bytes at once",
    );
    // Words typed after a move whose save failed end its Undo.
    fail_move(shell);
    shell.update_app(|app| app.sessions.gv_fail_note_writes(None));
    let typed = format!("{}Words typed after the move.\n", note_words(shell));
    set_note(shell, &typed);
    shell.update_app(|app| app.sessions.flush());
    let saved = read(&path);
    assert!(saved.contains("Words typed after the move."), "{saved}");
    shell.expect_no_target(
        "Undo move Cross the ford · at dusk",
        "words typed after the move end its Undo",
    );
    std::fs::write(&path, &start).expect("the plan as it was");
    shell.update_and_notify(|root| root.app.sessions.check_files());
    // Events A, X, B, with X of the other session: A down goes after B, and its Undo gives
    // back the whole story order.
    let story = |shell: &mut Shell| {
        shell.read_app(|app| {
            let events = app.timeline.events().iter();
            events.map(|event| event.id.clone()).collect::<Vec<_>>()
        })
    };
    let before = story(shell);
    shell.click_through(&["More actions for Rest at the inn", "Move down"]);
    let mut expected = before.clone();
    let at = expected.iter().position(|id| *id == inn).expect("the inn");
    let inn_id = expected.remove(at);
    let river_at = expected
        .iter()
        .position(|id| *id == river)
        .expect("the river");
    expected.insert(river_at + 1, inn_id);
    assert_eq!(story(shell), expected, "the inn went after the river");
    shell.click("Undo move Rest at the inn");
    assert_eq!(story(shell), before, "Undo move gave back the story order");

    // Where the DM takes a row with the mouse: its name (or first word), on the line of its menu
    // button.
    let grab = |shell: &mut Shell, name: &str| {
        let menu = shell
            .bounds(&format!("More actions for {name}"))
            .unwrap_or_else(|| panic!("the menu of {name}"));
        shell
            .unique_text(|text, at| {
                // A scene's words are laid out one by one: its first word.
                (text == name || name.starts_with(&format!("{text} ")))
                    && at.right() < menu.left()
                    && (f32::from(at.center().y) - f32::from(menu.center().y)).abs() < 16.0
            })
            .map(|(_, at)| at.center())
            .unwrap_or_else(|| panic!("the name of {name}: {:?}", shell.texts()))
    };
    // A drag held over a row marks where the row will land; Escape ends it, and nothing moves.
    let from = grab(shell, "Meet the ferryman");
    let to = grab(shell, "Bridge Ambush");
    shell.hold_and_move(from, to);
    assert!(
        shell.inspect(|cx| cx.has_active_drag()),
        "a press and a move on a row start a drag"
    );
    shell.capture("session-plan-add__01-row-drag__960x1080");
    shell.press("escape");
    assert!(
        !shell.inspect(|cx| cx.has_active_drag()),
        "Escape ends the drag"
    );
    shell.release(to);
    expect_file(&start, "a drag ended by Escape moves nothing");
    // A drop moves the row as the keys do, and its Undo puts it back.
    shell.drag(from, to);
    expect_file(
        &order([dawn, bridge, meet, dusk]),
        "the dropped scene takes the place of the row it was dropped on",
    );
    shell.click("Undo move Meet the ferryman");
    expect_file(&start, "Undo move put the dropped scene back");
    // An event dropped on a plan item lands nowhere.
    let before = story(shell);
    let from = grab(shell, "Rest at the inn");
    shell.drag(from, to);
    expect_file(&start, "an event does not land among the note's items");
    assert_eq!(
        story(shell),
        before,
        "the dropped event stayed where it was"
    );
    // An event the note links shows it is in the notes (the words' links, read once per change
    // of the words); an event it does not link keeps Add to notes.
    let before_link = read(&path);
    shell.click("Add to notes: Rest at the inn");
    shell.expect_unclipped("Undo add Rest at the inn");
    let note = note_handle(shell);
    let caret = shell.inspect(|cx| note.read(cx).selection.end);
    let draft = note_words(shell);
    assert!(
        draft[..caret].trim_end().ends_with("]]"),
        "the editor shows the inserted link"
    );
    assert_ne!(read(&path), before_link);
    shell.click("Undo add Rest at the inn");
    expect_file(&before_link, "the plan restores the exact note");
    shell.click("Add to notes: Rest at the inn");
    assert!(
        shell.bounds("Add to notes: Rest at the inn").is_none() && shell.shows_text("In notes"),
        "the linked event's row says it is in the notes: {:?}",
        shell.texts()
    );
    shell.expect_bounds(
        "Add to notes: Rest by the river",
        "an event the note does not link keeps Add to notes",
    );
    // The same for a link in a table's row (its bar written `\|`) and for a Markdown block link
    // to the Timeline.
    let words = note_words(shell);
    for (form, linked) in [
        (
            "a table row",
            format!("{words}\n| Event |\n| --- |\n| [[Timeline#^{river}\\|Rest]] |\n"),
        ),
        (
            "a Markdown block link",
            format!("{words}\nWe rested [by the river](Timeline.md#^{river}).\n"),
        ),
    ] {
        set_note(shell, &linked);
        assert!(
            shell.bounds("Add to notes: Rest by the river").is_none(),
            "an event linked in {form} says it is in the notes: {:?}",
            shell.texts()
        );
        set_note(shell, &words);
        assert!(shell.bounds("Add to notes: Rest by the river").is_some());
    }

    // A plan move replaces that event's Add. Both pages press the same Undo, and a
    // different event's location edit survives it.
    shell.click_through(&["Rest", "Add long rest to Timeline"]);
    let added = story(shell);
    let rest = added
        .iter()
        .find(|id| !before.contains(id))
        .unwrap()
        .clone();
    shell.expect_bounds("Undo add Long rest", "the plan just added the rest");
    let _focus = focus_row(shell, RowId::Event(rest.clone()));
    shell.press("alt-up");
    let moved = story(shell);
    assert_ne!(moved, added);
    shell.expect_no_target("Undo add Long rest", "the move replaces the rest’s Add");
    shell.expect_bounds("Undo move Long rest", "the plan shows the move");
    shell.click("Timeline");
    shell.click(&format!("id:timeline-row-{river}"));
    shell.type_in("Where", "South bank");
    shell.expect_unclipped("Undo move Long rest");
    shell.click("Undo move Long rest");
    assert_eq!(story(shell), added, "Timeline undoes the plan move");
    assert_eq!(
        shell.read_app(
            |app| app.timeline.events()[app.timeline.position(&river).unwrap()]
                .place
                .clone()
        ),
        "South bank"
    );
    shell.click("id:nav-Session");
    shell.expect_no_target("Undo move Long rest", "the plan has no second Undo");
    let _focus = focus_row(shell, RowId::Event(rest.clone()));
    shell.press("alt-up");
    assert_eq!(story(shell), moved);
    shell.expect_bounds("Undo move Long rest", "the new move can be undone");
    shell.click("Timeline");
    shell.click(&format!("id:timeline-row-{rest}"));
    shell.type_in("Where", "Mill");
    // Finish the Timeline write before the session-folder timer checks below.
    shell.press("ctrl-s");
    let path = shell.read_app(|app| app.timeline.path().unwrap().to_owned());
    let saved = crate::timeline::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(
        saved.iter().find(|event| event.id == rest).unwrap().place,
        "Mill"
    );
    assert_eq!(
        saved.iter().find(|event| event.id == river).unwrap().place,
        "South bank"
    );
    shell.click("id:nav-Session");
    shell.expect_no_target(
        "Undo move Long rest",
        "editing the moved event ends its Undo",
    );
    assert_eq!(story(shell), moved);
}

/// The plan's Add strip adds an event, and the footer's Undo takes it back; the plan's rows
/// change their order (`plan_order`).
#[test]
fn plan_add_and_undo() {
    let mut shell = Shell::sized("session-plan-add", Seed::Campaign, 960.0, 1080.0);
    new_session_on_page(&mut shell, TITLE);
    shell.click("Plan");
    let before = shell.event_count();
    shell.click_through(&["Rest", "Add long rest to Timeline"]);
    assert_eq!(shell.event_count(), before + 1);
    shell.click("Undo add Long rest");
    assert_eq!(
        shell.event_count(),
        before,
        "the footer's Undo takes the added event back"
    );
    plan_order(&mut shell);
    // A run list read again at once (a plan's Delete or its Undo reads it before the next
    // poll) reaches the plan in the same frame: its kept copy is not the old list. The saved
    // runs are read with the campaign's fights, so they are read first.
    expect_fights(&mut shell);
    shell.update(|root, _, _| {
        let campaign = root
            .app
            .campaigns
            .active_campaign()
            .expect("a campaign")
            .clone();
        let paths = |root: &mut crate::gui::SplatRoot| {
            super::with_plan(root, |_, _, _, plan| {
                plan.saved_runs
                    .iter()
                    .map(|run| run.path.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
        };
        let before = paths(root);
        let run = before.first().expect("the campaign's saved run").clone();
        let aside = campaign.path.join("Run kept aside.json");
        move_run_outside(&run, &aside);
        root.app.encounters.read_runs_again(&campaign);
        assert!(
            !paths(root).contains(&run),
            "the first plan after the list was read again has no deleted run"
        );
        move_run_outside(&aside, &run);
        root.app.encounters.read_runs_again(&campaign);
        assert!(
            paths(root).contains(&run),
            "the first plan after the list was read again has the restored run"
        );
    });
    // A quiet frame reads no note's headings and walks no note's blocks: the plan, its rows'
    // places and road days, previews and the note's links are kept for the words. The plan
    // holds a link in a heading, a link line and a code block.
    set_plan_text(
        &mut shell,
        "### [[Bridge Ambush]] at dusk\n\n- [[Bridge Ambush]]\n\n```\n- [ ] An example\n```\n",
    );
    shell.update_app(|app| app.sessions.flush());
    shell.expect_index();
    // Close the section to give the draft its full height.
    shell.click("Plan");
    let note = note_handle(&mut shell);
    for source in [false, true] {
        if shell.inspect(|cx| note.is_source(cx)) != source {
            shell.click("id:session-source");
        }
        assert_eq!(shell.inspect(|cx| note.is_source(cx)), source);
        shell.settle();
        // The DM's own save, then the page's timers come due: the clock moves past the folder
        // scan (5 s), and so past the look at the disk (1 s). The folder's read followed the save
        // in its frame, and a read of the same bytes parses nothing, so the due frame parses no
        // file.
        let due = |shell: &mut Shell| {
            let parsed = crate::sessions::folder_read::files_parsed();
            shell.advance_clock(std::time::Duration::from_secs(5));
            shell.update(|_, _, cx| cx.notify());
            crate::sessions::folder_read::files_parsed() - parsed
        };
        // The timers come due once, so the folder's read holds every file the test changed
        // before (the book's own file, the plan's edit).
        due(&mut shell);
        let saved = format!("{}\nSaved (Source: {source}).\n", note_words(&mut shell));
        set_note(&mut shell, &saved);
        shell.update_app(|app| app.sessions.flush());
        assert_eq!(
            due(&mut shell),
            0,
            "the timers due after the DM's own save (Source: {source}) parse no file"
        );
        // More sessions, older than tonight's: the frame that finds them parses each once.
        let path = session_file(&mut shell);
        let folder = path.parent().expect("the session folder");
        let older = |numbers: std::ops::Range<u128>| {
            for number in numbers {
                std::fs::write(
                    folder.join(format!("Older {source} {number}.md")),
                    format!(
                        "---\nsession_id: {}\nsession_number: 1\nsession_title: Older {number}\n\
                         session_date: 2025-01-01\n---\n\n## What happened\n\nRain.\n",
                        uuid::Uuid::from_u128(9_000 + number + if source { 100 } else { 0 })
                    ),
                )
                .unwrap();
            }
        };
        for numbers in [0..10, 10..20] {
            older(numbers);
            assert_eq!(due(&mut shell), 10, "the scan parses each new session once");
            assert_eq!(due(&mut shell), 0, "a due scan parses no file");
        }
    }
}

#[test]
fn scene_undo_follows_its_session() {
    let mut shell = Shell::new("session-scene-undo", Seed::Campaign);
    new_session_on_page(&mut shell, "The crossing");
    let other = session_file(&mut shell);
    new_session(&mut shell, "The bell");
    let file = session_file(&mut shell);
    set_plan_text(
        &mut shell,
        "- [ ] Meet the ferryman\n- [ ] Stop the barges\n",
    );
    shell.press("ctrl-s");
    let before = std::fs::read(&file).unwrap();
    let draft = note_words(&mut shell);
    shell.click("Plan");
    let remove = |shell: &mut Shell| {
        shell.click_through(&["More actions for Meet the ferryman", "Remove from plan"]);
    };
    remove(&mut shell);
    shell.click("id:last-time-link");
    set_plan_text(&mut shell, "- [ ] Check the ferry\n");
    shell.press("ctrl-s");
    let edited = std::fs::read(&other).unwrap();
    shell.press("alt-left");
    let undo = "Undo remove Meet the ferryman";
    shell.click(undo);
    assert_eq!(
        (
            note_words(&mut shell),
            std::fs::read(&file).unwrap(),
            std::fs::read(other).unwrap()
        ),
        (draft, before, edited)
    );
    remove(&mut shell);
    let outside = std::fs::read_to_string(&file).unwrap() + "The tide turned.\n";
    std::fs::write(&file, &outside).unwrap();
    shell.click(undo);
    assert_eq!(std::fs::read_to_string(file).unwrap(), outside);
}

#[test]
fn scene_only_plan_layout() {
    let views = crate::gui::harness::layout(
        "session-scene-only",
        Seed::Campaign,
        |shell| {
            new_session_on_page(shell, "The water rises");
            let plan: String = (1..=20)
                .map(|i| {
                    let mark = if i < 12 { "x" } else { " " };
                    format!("- [{mark}] Check district {i}\n")
                })
                .collect();
            set_plan_text(shell, &plan);
            shell.click("Plan");
        },
        |shell| {
            shell.expect_unclipped("Not done: Check district 12");
            assert!(!shell.shows_text("Nothing planned yet."));
            let visible = shell.whole_rows("plan-scene-box-");
            if shell.size().height == px(640.) {
                shell.replace_in_note(
                    "## Plan for tonight\n",
                    "## Plan for tonight\n- [[Bridge Ambush]]\n",
                );
                shell.expect_unclipped("20 scenes");
                shell.expect_unclipped("More actions for Bridge Ambush");
            }
            visible
        },
    );
    assert!(views.minimum < views.narrow && views.compact < views.desktop);
    assert_eq!((views.desktop, views.tall, views.full_4k), (20, 20, 20));
}

/// A scene typed in the Scene field becomes a plan row; ticking it marks it done in the note.
#[test]
fn plan_scene_add_and_tick() {
    let mut shell = Shell::new("session-plan-scene", Seed::Campaign);
    shell.block_campaign_drafts();
    new_session_on_page(&mut shell, TITLE);
    shell.click("Plan");
    let first = shell.expect_unclipped("Add a fight");
    for action in ["Add a group", "Add a scene", "Rest", "More to add"] {
        let button = shell.expect_unclipped(action);
        assert_eq!(
            first.center().y,
            button.center().y,
            "{action} stays on the Add line"
        );
    }
    // On entering the plan, Enter opens the Add strip's Fight.
    shell.screen_reader();
    shell.press("enter");
    shell.expect_bounds("New encounter", "the keyboard is on the plan's Fight");
    assert_eq!(
        shell.accessible("Button", "New encounter")["description"],
        "Open Encounters to create a fight"
    );
    shell.press("escape");
    // Opening Plan gives Fight the keyboard at the minimum size too.
    let mut narrow = Shell::sized(
        "session-plan-scene-narrow",
        Seed::Campaign,
        SMALL.0,
        SMALL.1,
    );
    new_session_on_page(&mut narrow, TITLE);
    narrow.click("Plan");
    narrow.capture("session-plan-scene__00-created-narrow__960x640");
    narrow.press("enter");
    assert!(
        narrow.bounds("New encounter").is_some(),
        "at the narrow size too, the keyboard is on the plan's Fight: {:?}",
        crate::gui::kit::probe::names()
    );
    narrow.press("escape");
    // Two sessions can have identical unfinished scenes. A jump from the
    // second to the first must retire the second text field's Undo history.
    let first = narrow.read_app(|app| app.sessions.gv_selected().unwrap());
    narrow.type_in("Add a scene", "The bridge");
    new_session(&mut narrow, "The Ford");
    if !narrow.has_target("Add a scene") {
        narrow.click("Plan");
    }
    narrow.type_in("Add a scene", "The bridge");
    narrow.update_and_notify(move |root| root.app.sessions.select(Some(first)));
    narrow.click("id:plan-scene-field");
    narrow.press("ctrl-z");
    let scene = narrow.update(|root, _, _| {
        super::with_plan(root, |sessions, _, book, plan| {
            sessions.gv_plan(book, plan, None).scene_field.unwrap().1
        })
        .unwrap()
    });
    assert_eq!(scene, "The bridge", "each scene owns its text history");
    drop(narrow);
    // The Scene field takes the keyboard as it opens.
    shell.click("Add a scene");
    assert_eq!(
        shell.accessible("Button", "Add")["description"],
        "Type the scene first."
    );
    shell.press("enter");
    shell.expect_words("Type the scene first.");
    shell.type_text("Meet the ferryman");
    shell.press("escape");
    shell.expect_no_target(
        "Plan a scene: words, a person or a place",
        "Escape parks this scene",
    );
    shell.click("Add a scene");
    shell.click_through(&["Rest", "Plan short rest"]);
    let planned = note_words(&mut shell);
    assert!(planned.contains("- [ ] Short rest"));
    assert!(
        !planned.contains("Meet the ferryman"),
        "the unfinished scene stays in its field"
    );
    shell.click("Templates");
    assert!(
        !shell.update(|root, window, cx| root.should_close(window, cx)),
        "a scene waits for Add, even while Templates shows"
    );
    assert!(shell.bounds("Save and close").is_none());
    shell.click_through(&["Keep editing", "Plan a scene: words, a person or a place"]);
    shell.press("enter");
    assert!(note_words(&mut shell).contains("- [ ] Meet the ferryman"));
    let before = note_words(&mut shell);
    shell.click_through(&["More actions for Meet the ferryman", "Edit scene"]);
    shell.type_text("Ask about the boat");
    assert_eq!(
        note_words(&mut shell),
        before.replace("Meet the ferryman", "Ask about the boat")
    );
    shell.press("ctrl-z");
    assert_eq!(note_words(&mut shell), before);
    // The Scene field links a person or a place with the note editor's picker: a pick puts the
    // link after the words, and the scene's row links the note.
    shell.type_in("Add a scene", "Hunt the");
    shell.type_in("Link a note", "cinder wolf");
    shell.capture("session-plan-scenes__09-scene-link__1200x800");
    shell.press("enter");
    shell.click("Plan a scene: words, a person or a place");
    shell.press("enter");
    let words = note_words(&mut shell);
    assert!(
        words.contains("- [ ] Hunt the [[Cinder Wolf]]"),
        "the scene links the note: {words:?}"
    );
    let path = session_file(&mut shell);
    let read = || std::fs::read_to_string(&path).expect("the note's file");
    // An edit outside Splat a moment before is in the words that the tick changes: the tick
    // changes one character, and the outside words stay.
    let outside = read().replace(
        "- [ ] Meet the ferryman\n",
        "- [ ] Meet the ferryman\n- [ ] Pay the toll\n",
    );
    let campaign = shell.read_app(|app| app.campaigns.active_campaign().unwrap().path);
    let name = path
        .strip_prefix(&campaign)
        .expect("the note is in the campaign")
        .to_string_lossy()
        .into_owned();
    shell.outside_change_of(&name, outside.as_bytes(), |root| {
        root.app
            .sessions
            .gv_note_snapshot()
            .is_some_and(|note| note.words.contains("- [ ] Pay the toll"))
    });
    // The scene's box, as the DM presses it: found by its name at the press, open or done.
    let tick = |shell: &mut Shell| {
        let name = crate::gui::kit::probe::unique_name(|name| {
            name == "Not done: Meet the ferryman" || name == "Done: Meet the ferryman"
        })
        .expect("the scene's box");
        shell.click(&name);
    };
    tick(&mut shell);
    assert!(note_words(&mut shell).contains("- [x] Meet the ferryman"));
    let ticked = read();
    assert_eq!(ticked, outside.replace("- [ ] Meet the", "- [x] Meet the"));
    // A tick is its own Undo.
    tick(&mut shell);
    assert_eq!(read(), outside, "a second tick takes the first back");
    // B9: a press on the box in the drawn note changes the same byte, saves as any edit does, the
    // plan shows it, and Ctrl+Z puts the byte back. Each box's name says its line.
    shell.expect_no_target(
        "Open task: Pay the toll",
        "the formatted note omits the plan shown beside it",
    );
    shell.click("id:session-source");
    shell.expect_bounds(
        "Open task: Pay the toll",
        "the drawn note shows the outside line's box",
    );
    shell.click("Open task: Meet the ferryman");
    assert!(note_words(&mut shell).contains("- [x] Meet the ferryman"));
    assert!(
        crate::gui::kit::probe::names()
            .iter()
            .any(|name| name == "Done: Meet the ferryman"),
        "the plan shows the box done"
    );
    shell.press("ctrl-s");
    assert_eq!(read(), ticked, "the same words as the plan's own tick");
    shell.focus_note();
    shell.press("ctrl-z");
    shell.expect_in_note("- [ ] Meet the ferryman", "Ctrl+Z put the byte back");
    shell.press("ctrl-s");
    assert_eq!(read(), outside);
    shell.click("id:session-source");
    // A: `Remove from plan` takes the scene's line out of the note file at once.
    shell.click_through(&["More actions for Meet the ferryman", "Remove from plan"]);
    assert_eq!(
        read(),
        outside.replace("- [ ] Meet the ferryman\n", ""),
        "the removed scene's line, and only it, left the note"
    );
    // T4: an act with its result line and `Undo remove` owns its Undo alone: Ctrl+Z in the note
    // takes back neither the removal nor anything before it.
    let removed = note_words(&mut shell);
    shell.focus_note();
    shell.undo_to_note(&removed, "Ctrl+Z leaves an act's words to its own Undo");
    // B: unrelated acts. A long rest is added, and a fight of tonight begins; the DM leaves
    // the page and comes back. A's `Undo remove` stays in reach (W6-D1).
    let events = shell.event_count();
    shell.click_through(&["Rest", "Add long rest to Timeline"]);
    assert_eq!(shell.event_count(), events + 1);
    let fight = shell.update(|root, _, cx| {
        let session = root.app.sessions.gv_selected();
        let book = &mut root.app.timeline;
        let fight = book.add(crate::timeline::Kind::Encounter, session);
        let event = book
            .events_mut()
            .iter_mut()
            .find(|e| e.id == fight)
            .expect("the fight");
        event.title = "Ford".into();
        event.run = Some(uuid::Uuid::from_u128(7));
        book.touch();
        cx.notify();
        fight
    });
    shell.click_through(&["id:nav-Timeline", "id:nav-Session"]);
    // Undo of A puts back the scene alone: the file is as it was before the removal, with the
    // outside words, and B's events stay on the Timeline.
    shell.click("Undo remove Meet the ferryman");
    assert_eq!(read(), outside, "Undo remove puts back only the scene");
    assert!(
        shell.read_app(|app| app.timeline.events().iter().any(|e| e.id == fight)),
        "the fight stays"
    );
    assert_eq!(shell.event_count(), events + 2, "B's events stayed");
    // Words shown on one line of the page: a scene's words are laid out one by one, so the
    // texts at one height are read left to right.
    let shown = |shell: &mut Shell, words: &str| {
        shell.settle();
        let mut texts = shell.texts();
        texts.sort_by(|(_, a), (_, b)| {
            (f32::from(a.top()).round(), f32::from(a.left()))
                .partial_cmp(&(f32::from(b.top()).round(), f32::from(b.left())))
                .expect("a place")
        });
        let mut lines: Vec<(f32, String)> = Vec::new();
        for (text, at) in texts {
            let top = f32::from(at.top()).round();
            match lines.last_mut() {
                Some((y, line)) if *y == top => {
                    line.push(' ');
                    line.push_str(&text);
                }
                _ => lines.push((top, text)),
            }
        }
        lines.iter().any(|(_, line)| line.contains(words))
    };
    // Scenes follow the disk: an outside edit of the note, and the next look at the disk, change
    // the plan's scenes with no act.
    assert!(!shown(&mut shell, "Cross at dawn"));
    let with_scene = read().replace(
        "- [ ] Meet the ferryman\n",
        "- [ ] Meet the ferryman\n- [ ] Cross at dawn\n",
    );
    std::fs::write(&path, &with_scene).expect("the outside edit");
    shell.update_and_notify(|root| root.app.sessions.check_files());
    assert!(
        shown(&mut shell, "Cross at dawn"),
        "the outside edit's scene is in the plan: {:?}",
        shell.texts()
    );
    // A failed save of a scene act says so, and the tick waits in the draft; the file keeps its
    // words until a save holds.
    shell.update_app(|app| app.sessions.gv_fail_note_writes(Some(28)));
    tick(&mut shell);
    assert_eq!(read(), with_scene, "the failed write changed nothing");
    shell.expect_in_note("- [x] Meet the ferryman", "the tick waits in the draft");
    assert!(
        shown(
            &mut shell,
            "The note of Session 1: Ash on the Road was not saved. Disk is full. Free some space on the disk, then try again."
        ),
        "the failed save says so: {:?}",
        shell.texts()
    );
    shell.press("ctrl-\\");
    // The open session's row ends with the draft mark while its work waits.
    let id = shell.selected_session().expect("the open session");
    let row = format!("id:session-row-{id}");
    let row = shell.bounds(&row).expect("the open session's row");
    let mark = shell.bounds("Unsaved").expect("the row's draft mark");
    assert!(
        row.contains(&mark.center()),
        "the draft mark is on the open session's row"
    );
    shell.update_app(|app| app.sessions.gv_fail_note_writes(None));
    shell.click("Try to save again");
    shell.expect_no_target("Unsaved", "a saved note's row has no draft mark");
    shell.expect_unclipped("Add a scene");
    let ticked = with_scene.replace("- [ ] Meet the", "- [x] Meet the");
    assert_eq!(read(), ticked, "the save holds the tick");
    assert!(
        !shown(&mut shell, "was not ticked"),
        "a saved tick still shows a refusal: {:?}",
        shell.texts()
    );
    // Unsaved typed words and a changed file: the act changes nothing and says why.
    let typed = format!("{}Words being typed.\n", note_words(&mut shell));
    set_note(&mut shell, &typed);
    let changed = read().replace("## What happened", "## What happened\n\nObsidian");
    std::fs::write(&path, &changed).expect("the outside edit");
    tick(&mut shell);
    assert_eq!(read(), changed, "the refused act wrote nothing");
    let refusal = "The scene “Meet the ferryman” was not unticked in Session 1: Ash on the Road. \
                   The session note has unsaved words, and its file changed on disk. Choose \
                   which words to keep in the session note first.";
    assert!(
        shown(&mut shell, refusal),
        "the refusal says why: {:?}",
        shell.texts()
    );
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

/// Gap 1 of the port: an open Travel row of the plan shows its encounter
/// checks under it, as the Timeline does: `Roll for encounters` from the row's menu, How long
/// with its range, a roll and its result with Undo, a typed roll, and a result's
/// `Plan “<name>”`, which adds the fight to tonight's plan.
#[test]
fn travel_checks_in_the_plan() {
    let mut shell = Shell::new("travel-checks-plan", Seed::World);
    shell.update_app(|app| {
        let campaign = app.campaigns.active_campaign().unwrap();
        std::fs::write(
            campaign.path.join("Road.md"),
            crate::gui::pages::timeline::tests::ROAD,
        )
        .unwrap();
        app.lookup.refresh();
    });
    expect_fights(&mut shell);
    new_session_on_page(&mut shell, "The Crossing");
    plan_travel_on_new_day(&mut shell);
    let journey = timeline_events(&mut shell).last().unwrap().id.clone();
    let event = |shell: &mut Shell| {
        timeline_events(shell)
            .into_iter()
            .find(|event| event.id == journey)
            .unwrap()
    };
    shell.expect_no_target(
        "Enter a roll for Day 1",
        "a Travel row shows no checks until the DM asks",
    );
    shell.click("Roll for encounters");
    assert!(event(&mut shell).checks_table.is_some(), "the block shows");
    // How long has the keyboard while the journey has no length.
    shell.type_text("2");
    assert_eq!(
        shell.read(|root| event_of(root, &journey).duration.clone()),
        "2",
        "How long takes the keyboard"
    );
    // The app restarts here, which ends the page's results (`Travel added`, the checks' start). The
    // event holds the block through the restart, with no table chosen yet.
    let mut shell = shell.reopen("travel-checks-plan");
    shell.click_through(&["Session", "Plan"]);
    assert!(
        !crate::gui::kit::probe::names()
            .iter()
            .any(|name| name.starts_with("Undo add")),
        "the Add's result ended with the restart"
    );
    shell.click("Travel");
    assert_eq!(
        event(&mut shell).checks_table.as_deref(),
        Some(""),
        "the journey's checks wait for a table after a restart"
    );
    shell.click(&format!("id:plan-checks-{journey}-table-button"));
    shell.click("On the road");
    assert_eq!(event(&mut shell).checks_table.as_deref(), Some("road"));
    shell.click("Undo change to table");
    assert_eq!(event(&mut shell).checks_table.as_deref(), Some(""));
    shell.click(&format!("id:plan-checks-{journey}-table-button"));
    shell.click("On the road");
    assert_eq!(event(&mut shell).checks_table.as_deref(), Some("road"));
    // The journey takes its length on Enter, and the block has a line a day.
    shell.click("How long");
    shell.press("end");
    shell.type_text(" days");
    shell.press("enter");
    assert_eq!(event(&mut shell).duration, "2 days");
    shell.expect_bounds("Enter a roll for Day 2", "a line for each day");
    // A roll, its result with Undo, and the Undo.
    shell.click(&format!("id:plan-checks-{journey}-roll-0"));
    assert_eq!(event(&mut shell).checks.len(), 1, "one check rolled");
    shell.click("Undo roll 1 travel check");
    assert!(
        event(&mut shell).checks.is_empty(),
        "Undo takes the roll back"
    );
    // Day 1 rolled, Day 2 a player's 16, which the plan can take.
    shell.click(&format!("id:plan-checks-{journey}-roll-0"));
    shell.type_in("Enter a roll for Day 2", "16");
    shell.press("enter");
    assert_eq!(event(&mut shell).checks.len(), 2, "both days have a result");
    assert!(shell.has_target("Plan “Bridge Ambush”"));
    // The acts on the open row keep the plan where it was, as a reveal of the row's own line does:
    // Tonight, the Add strip and Day 1 stay in view.
    assert_eq!(
        shell.read(|root| root.pages.sessions.plan.scroll.offset().y),
        px(0.0),
        "the plan is not scrolled to the open row's top"
    );
    shell.capture("travel-checks__01-travel-checks-rolled__1200x800");
    shell.click_through(&["Clear the check for Day 2", "Clear the check for Day 1"]);
    assert!(
        event(&mut shell).checks.is_empty(),
        "Clear takes each result off"
    );
    // A player's roll, typed: the toll gang, which the plan can take.
    shell.type_in("Enter a roll for Day 2", "19");
    shell.press("enter");
    assert_eq!(
        event(&mut shell).checks.len(),
        1,
        "the typed roll is a result"
    );
    shell.click("Plan “Shrine of Cinders”");
    shell.expect_in_note("[[Shrine of Cinders]]", "the plan line is in the note");
    // Its row says the day it is played on, from the journey's check (W5-D1).
    let day = shell.update(|root, _, _| {
        let index = root.app.lookup.index();
        super::with_plan(root, |sessions, _, book, plan| {
            sessions
                .gv_plan(book, plan, index.as_deref())
                .rows
                .into_iter()
                .find_map(|(row, _)| match row {
                    crate::sessions::page::PlanRow::Fight(fight)
                        if fight.name == "Shrine of Cinders" =>
                    {
                        let second = match fight.second(false) {
                            crate::sessions::page::SecondLine::Words { words, .. } => words,
                            crate::sessions::page::SecondLine::State(state) => state.to_owned(),
                        };
                        Some((fight.day, second))
                    }
                    _ => None,
                })
        })
        .flatten()
    });
    let (day, second) = day.expect("the fight's row");
    assert_eq!(day.as_deref(), Some("Day 2 · Travel"));
    // The plan rows' one order: the day first, then the fight's own facts.
    assert!(
        second.starts_with("Day 2 · Travel · "),
        "the day starts the second line: {second:?}"
    );
    shell.capture("travel-checks-plan__04-plan-answer-in-session-plan__1200x800");
    // A press on a drawn note link opens its note in Lookup, with or without an alias.
    // A web link does not go to Lookup.
    set_note(
        &mut shell,
        "First line.\n\nVisit [[Verori|the rookery]], then [[Verori]] or [the site](https://example.com).\n\nLast line.",
    );
    // The caret in the last line, so the links are drawn before the open block.
    shell.set_note_caret(usize::MAX);
    let close = |shell: &mut Shell| {
        shell.update_and_notify(|root| {
            root.app.lookup.open = false;
        });
    };
    // R1: a held link follows only at its release in the document it was pressed in: not just
    // off the link, not after a load of other words.
    let original = note_words(&mut shell);
    for case in ["just off", "other words"] {
        use crate::gui::harness::MouseInput::{Down, Move, Up};
        let link = shell.expect_bounds("the rookery", "the drawn link");
        let at = gpui::point(link.right() - gpui::px(1.0), link.center().y);
        let none = gpui::Modifiers::default();
        shell.mouse(Down, at, none);
        let release = match case {
            "just off" => gpui::point(at.x + gpui::px(2.0), at.y),
            _ => {
                load_note(
                    &mut shell,
                    &original.replace("[[Verori|", "[[Shrine of Cinders|"),
                );
                shell.wait(std::time::Duration::from_millis(250));
                at
            }
        };
        shell.mouse(Move, release, none);
        shell.mouse(Up, release, none);
        assert!(!shell.lookup_open(), "R1: a held link, {case}");
        if shell.lookup_open() {
            close(&mut shell);
        }
        load_note(&mut shell, &original);
        shell.set_note_caret(usize::MAX);
    }
    for words in ["the rookery", "Verori"] {
        shell.click(words);
        assert!(shell.lookup_open(), "a press on {words:?} opens its note");
        close(&mut shell);
    }
    shell.click("the site");
    assert!(!shell.lookup_open(), "a web link does not go to Lookup");
    shell.click_through(&["id:session-source", "the rookery"]);
    assert!(
        shell.lookup_open(),
        "the link still opens its note with source on"
    );
    close(&mut shell);
    shell.click("the site");
    assert!(!shell.lookup_open(), "a web link still goes outside Lookup");
    shell.click("id:session-source");
    // The editor and plan use the same link rule (`Destination::of_link`). A Timeline link
    // shows that event on the Timeline, in any case.
    let event = shell.update(|root, _, cx| {
        let id = root.app.timeline.add(crate::timeline::Kind::Day, None);
        cx.notify();
        id
    });
    set_note(
        &mut shell,
        &format!("First line.\n\nRecall [[timeline#^{event}|the oath]].\n\nLast line."),
    );
    shell.set_note_caret(usize::MAX);
    shell.click("the oath");
    assert_eq!(
        shell.read(|root| (root.app.page, root.app.timeline_page.selected.clone())),
        (crate::Page::Timeline, Some(event)),
        "a press on an event's link shows that event on the Timeline"
    );
    shell.click("Session");
    // S6: a reference link whose definition is in another block works drawn, by Ctrl+click in
    // its source, and by Ctrl+Enter with the caret in it; Ctrl+Enter elsewhere does nothing and
    // adds no line.
    new_session(&mut shell, "Evening at the pine gate");
    let words = "First line.\n\nFollow [the moss trail][gate].\n\n[gate]: <splat-note:Verori>\n\nLast line.";
    set_note(&mut shell, words);
    shell.set_note_caret(0);
    shell.click("the moss trail");
    assert!(shell.lookup_open(), "the drawn reference link works");
    close(&mut shell);
    let at = words.find("moss trail").unwrap() + 2;
    let note = shell.focus_note_at(at);
    let spot = shell
        .update(move |_, _, cx| note.bounds_at(at, cx))
        .unwrap();
    let key = gpui::Modifiers {
        control: true,
        ..Default::default()
    };
    let p = spot.center();
    let q = gpui::point(p.x + gpui::px(1.0), p.y);
    shell.mouse(crate::gui::harness::MouseInput::Down, p, key);
    shell.mouse(crate::gui::harness::MouseInput::Move, q, key);
    shell.mouse(crate::gui::harness::MouseInput::Up, q, key);
    assert!(
        shell.lookup_open(),
        "the same link works by Ctrl+click in source"
    );
    close(&mut shell);
    shell.focus_note_at(at);
    shell.press("ctrl-enter");
    assert!(
        shell.lookup_open(),
        "Ctrl+Enter in the link's source follows it"
    );
    shell.type_text("x");
    let mut edited = words.to_owned();
    edited.insert(at, 'x');
    shell.expect_note(&edited, "the next word stays in the draft");
    shell.press("ctrl-z");
    assert_eq!(note_words(&mut shell), words);
    close(&mut shell);
    shell.focus_note_at(2);
    shell.press("ctrl-enter");
    assert!(
        !shell.lookup_open(),
        "Ctrl+Enter outside a link follows nothing"
    );
    shell.expect_note(words, "Ctrl+Enter adds no line");
    // T5: in the Notes panel, Ctrl+Enter resolves a link against the whole note (its reference above What happened).
    {
        new_session_on_page(&mut shell, "The alder gate");
        let words =
            "[gate]: <splat-note:Verori>\n\n## What happened\n\nFollow [the alder trail][gate].";
        set_note(&mut shell, words);
        shell.click("Timeline");
        shell.press("ctrl-j");
        shell.update(|root, window, cx| {
            let note = panel_note_handle(root);
            let read = note.read(cx);
            let at = read.words.find("alder trail").unwrap() + 2;
            // The reference lies above the panel's window: not drawn there.
            let reference = read.words.find("splat-note:Verori").unwrap();
            assert!(reference < note.window(cx).start);
            note.set_caret(at, window, cx);
            note.focus(window, cx);
        });
        shell.press("ctrl-enter");
        assert!(
            shell.lookup_open(),
            "panel link resolves against its session note"
        );
        close(&mut shell);
        shell.expect_bounds("Note text", "the panel is visible");
        let at = shell.update(|root, window, cx| {
            let note = panel_note_handle(root);
            let at = note.read(cx).words.find("alder trail").unwrap() + 2;
            note.set_caret(at, window, cx);
            note.focus(window, cx);
            at
        });
        let panel = shell.read(panel_note_handle);
        let target = shell.inspect(|cx| panel.bounds_at(at, cx)).unwrap();
        shell.click_at_with(
            target.center(),
            gpui::Modifiers {
                control: true,
                ..Default::default()
            },
        );
        assert!(
            shell.lookup_open(),
            "Ctrl+click follows the panel source link"
        );
        close(&mut shell);
        shell.update(|root, window, cx| {
            let note = panel_note_handle(root);
            note.set_caret(0, window, cx);
            note.focus(window, cx);
        });
        shell.expect_bounds("Note text", "the panel is visible");
        let panel = shell.read(panel_note_handle);
        let point = shell
            .inspect(|cx| panel.drawn_point(at, cx))
            .expect("the source byte in the drawn reference");
        shell.click_at(gpui::point(
            point.x,
            point.y + crate::gui::theme::Type::Prose.line_px() / 2.0,
        ));
        assert!(
            shell.lookup_open(),
            "the drawn panel link follows its reference above the window"
        );
    }
}

fn fight_copy(words: &str, name: &str) -> String {
    words
        .lines()
        .map(|line| {
            if line.starts_with("splat_id:") {
                format!("splat_id: {}", uuid::Uuid::new_v4())
            } else {
                line.replace("Bridge Ambush", name)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Copies of the campaign's `Bridge Ambush` named `Fight 1` to `Fight {count}`, each with its
/// own id, read again at once: the Fight menu then lists more than `FIGHT_SEARCH_FROM`.
fn more_fights(shell: &mut Shell, count: usize) {
    shell.update_app(|app| {
        let active = app.campaigns.active_campaign().unwrap().clone();
        let folder = active.path.join("Encounters");
        let words = std::fs::read_to_string(folder.join("Bridge Ambush.md")).unwrap();
        for at in 1..=count {
            let name = format!("Fight {at}");
            let copy = fight_copy(&words, &name);
            std::fs::write(folder.join(format!("{name}.md")), copy).unwrap();
        }
        let modules = app.campaigns.modules().to_vec();
        app.encounters.refresh_now(&active, &modules);
    });
}

/// A short plan leaves the rest of the page to the editor. Its menu can cross
/// that boundary without moving the note or covering a splitter.
#[test]
fn plan_add_menu_layout() {
    let menu_frame = |shell: &mut Shell, view, item: gpui::Bounds<gpui::Pixels>| {
        let frame = crate::gui::kit::probe::layout::menu_bounds().expect("the open Plan menu");
        assert!(frame.contains(&item.center()), "{item:?} in {frame:?}");
        let handle = shell.read(|root| super::note::handle(root, view).expect("the editor"));
        let column = shell.inspect(|cx| handle.scroll(cx).bounds());
        let lane = column.right() - crate::gui::theme::SCROLL_BAR_WIDTH;
        assert!(
            frame.right() <= lane,
            "the whole menu {frame:?} must stay clear of the scroll bar in {column:?}"
        );
        frame
    };
    let views = crate::gui::harness::layout(
        "session-plan-add-menu",
        Seed::Campaign,
        |shell| {
            new_session_on_page(shell, TITLE);
            more_fights(shell, 9);
            set_note(
                shell,
                &long_note("## Plan for tonight\n\n- [[Bridge Ambush]]\n\n## What happened\n"),
            );
            shell.click_through(&["Plan", "Add a fight"]);
        },
        |shell| {
            let size = shell.size();
            let dims = format!("{}x{}", f32::from(size.width), f32::from(size.height));
            let note = shell.expect_unclipped("Note text");
            shell.expect_unclipped("Find a fight");
            let row = shell.expect_unclipped("Fight 6");
            let menu = menu_frame(shell, super::NoteView::Page, row);
            if size.width >= px(1920.) {
                assert!(menu.right() < note.left(), "the plan uses its own column");
                assert!(shell.expect_unclipped("Add a fight").right() < note.left());
            } else {
                assert!(shell.expect_unclipped("Add a fight").bottom() < note.top());
            }
            assert!(
                row.bottom() > note.top(),
                "the menu has room below a one-row plan"
            );
            shell.press("escape");
            assert_eq!(shell.expect_unclipped("Note text"), note);
            // The Add strip and an object row use the same square, even next to a wide editor.
            let side = crate::gui::theme::Density::Read.control();
            for trigger in ["More to add", "More actions for Bridge Ambush"] {
                assert_eq!(
                    shell.expect_unclipped(trigger).size,
                    gpui::size(side, side),
                    "overflow trigger {trigger} at {dims}"
                );
            }
            shell.click("Rest");
            shell.expect_unclipped("Plan short rest");
            shell.expect_unclipped("Rest party (long, full HP)");
            shell.press("escape");
            shell.choose_menu("Left panel view", "Editor");
            shell.click("Add a fight");
            shell.capture(&format!("session-plan-add-menu__paired__{dims}"));
            let split = shell.expect_unclipped("Resize sessions column");
            let left = shell.expect_unclipped("Left note text");
            let row = shell.expect_unclipped("Fight 6");
            menu_frame(shell, super::NoteView::Page, row);
            assert!(row.left() > split.right() && row.bottom() > left.top());
            shell.press("escape");
            let before = note_words(shell);
            let file = session_file(shell);
            shell.update_app(|app| app.sessions.flush());
            let bytes = std::fs::read(&file).unwrap();
            shell.click("More actions for Bridge Ambush");
            let edit = shell.expect_unclipped("Edit encounter");
            let remove = shell.expect_unclipped("Remove from plan");
            let frame = menu_frame(shell, super::NoteView::Page, edit);
            assert!(frame.left() > split.right(), "{frame:?} over {split:?}");
            assert!(edit.bottom() <= remove.top());
            assert!(
                edit.left() > split.right() && remove.left() > split.right(),
                "row actions stay over the right editor"
            );
            shell.capture(&format!("session-plan-add-menu__fight-actions__{dims}"));
            shell.click("Remove from plan");
            let undo = shell.expect_unclipped("Undo remove Bridge Ambush");
            let after = shell.expect_unclipped("Left note text");
            assert!(
                undo.bottom() <= after.top(),
                "Undo stays clear of the editor"
            );
            assert!(
                after.top() <= left.top() + crate::gui::theme::S,
                "an empty plan gives the space back: {after:?} after {left:?}"
            );
            shell.expect_no_target("More actions for Bridge Ambush", "the row left the plan");
            shell.capture(&format!("session-plan-add-menu__removed__{dims}"));
            assert_eq!(
                note_words(shell),
                before.replace("- [[Bridge Ambush]]\n", "")
            );
            assert_ne!(std::fs::read(&file).unwrap(), bytes);
            let events = timeline_events(shell).len();
            shell.click_through(&["More to add", "Day", "Undo remove Bridge Ambush"]);
            shell.expect_no_target("Undo remove Bridge Ambush", "Undo ends its result");
            shell.expect_unclipped("More actions for Bridge Ambush");
            assert_eq!(note_words(shell), before);
            assert_eq!(std::fs::read(&file).unwrap(), bytes);
            assert_eq!(
                timeline_events(shell).len(),
                events + 1,
                "the new day stays"
            );
            left.size
        },
    );
    assert!(views.narrow.height > views.minimum.height);
    assert!(views.desktop.height > views.compact.height);
    assert!(views.tall.height > views.desktop.height);
    assert!(views.desktop.width > views.narrow.width);
    assert!(views.full_4k.width >= views.tall.width);
}

/// The plan's Fight menu: a search shows only once the campaign has more
/// than `FIGHT_SEARCH_FROM` fights, takes the keyboard as the menu opens, and lists the fights
/// that hold its words; a chosen fight joins the plan and the search empties.
#[test]
fn plan_fight_picker_search() {
    let mut shell = Shell::new("session-plan", Seed::Campaign);
    new_session_on_page(&mut shell, TITLE);
    shell.click("Plan");
    expect_fights(&mut shell);
    // The picker's work, counted from before an open: an open searches once, and a settled
    // redraw with the menu open searches nothing and asks only for the rows in view. Two
    // fights, then eleven.
    let work = || {
        use splat_content::matching::choices::{ROWS_GIVEN, SEARCHES};
        (SEARCHES.get(), ROWS_GIVEN.get())
    };
    let open_and_redraw = |shell: &mut Shell| {
        let start = work();
        shell.click("id:plan-add-fight-button");
        let opened = work();
        shell.update(|_, _, cx| cx.notify());
        let redrawn = work();
        let (searches, rows) = (redrawn.0 - opened.0, redrawn.1 - opened.1);
        assert_eq!(
            (opened.0 - start.0, searches),
            (1, 0),
            "an open searches once, a redraw not at all (open, redraw)"
        );
        assert!(
            rows <= 6 * (crate::gui::kit::picker::PAGE + 1),
            "a redraw asks only for the rows in view: {rows}"
        );
    };
    open_and_redraw(&mut shell);
    assert!(shell.has_target("Bridge Ambush"));
    shell.expect_no_target("Find a fight", "two fights need no search");
    shell.press("escape");
    more_fights(&mut shell, 9);
    open_and_redraw(&mut shell);
    shell.expect_bounds("Find a fight", "eleven fights get a search");
    // #979: the list is one Tab stop with one active row. Down in the search makes the first
    // row active; Tab moves to the list (not to a row), End brings the last row into view, and
    // Enter chooses the active row.
    let last = "Shrine of Cinders";
    shell.expect_no_target(last, "the last row is out of view at first");
    shell.press("down tab end");
    let (list, shown) = (
        shell.expect_bounds("Fights choices", "the list"),
        shell.expect_bounds(last, "End brings the last row into view"),
    );
    assert!(
        shown.top() >= list.top() && shown.bottom() <= list.bottom(),
        "the last row is whole in view: {shown:?} {list:?}"
    );
    // The menu is a popover, whose Up and Down walk its stops; in its list they are the list's:
    // Up makes the row before active, and the keyboard stays in the list.
    shell.press("up enter");
    let words = note_words(&mut shell);
    assert!(
        words.contains("Fight 9") && !words.contains("Shrine of Cinders"),
        "Up in the list makes the row before active, and Enter chooses it: {words}"
    );
    shell.type_in("id:plan-add-fight-button", "fight 7");
    shell.expect_unclipped("Fight 7");
    assert!(!shell.has_target("Fight 1"));
    assert!(!shell.has_target("Bridge Ambush"));
    shell.capture("session-plan__02-plan-fight-picker-search__1200x800");
    let path = session_file(&mut shell);
    let before_pick = std::fs::read(&path).unwrap();
    shell.click("Fight 7");
    shell.expect_unclipped("More actions for Fight 7");
    shell.click("Undo add Fight 7");
    assert_eq!(
        std::fs::read(&path).unwrap(),
        before_pick,
        "Undo restores the previous pick"
    );
    shell.type_in("id:plan-add-fight-button", "fight 7");
    shell.click("Fight 7");
    shell.expect_in_note("Fight 7", "the chosen fight joins the plan");
    shell.click("id:plan-add-fight-button");
    shell.expect_bounds("Bridge Ambush", "the search emptied");
    shell.press("escape");
    // A picker insertion has a checked Undo. The editor also keeps this step
    // in sequence with the typing that came before it.
    let before_typing = note_words(&mut shell);
    let note = note_handle(&mut shell);
    let focus = note.clone();
    shell.update(move |_, window, cx| {
        focus.set_caret(0, window, cx);
        focus.focus(window, cx);
    });
    shell.type_text("Birch ");
    let before = note_words(&mut shell);
    shell.click_through(&["id:plan-add-fight-button", "Bridge Ambush"]);
    assert_ne!(note_words(&mut shell), before, "the picker wrote its line");
    shell.update(move |_, window, cx| note.focus(window, cx));
    shell.undo_to_note(&before, "Ctrl+Z takes the picker's line back");
    shell.undo_to_note(&before_typing, "and then the typing before it");
    shell.click_through(&["id:plan-add-fight-button", "Bridge Ambush"]);
    let first = note_words(&mut shell);
    shell.type_in("id:plan-add-fight-button", "fight 8");
    shell.click("Fight 8");
    let second = note_words(&mut shell);
    assert_ne!(first, second);
    shell.press("ctrl-j");
    shell.focus_note();
    shell.expect_note(&second, "Ctrl+J only moved the caret");
    shell.type_text("Finch");
    assert!(note_words(&mut shell).contains("## What happened\n\nFinch\n\n"));
    shell.undo_to_note(&second, "Ctrl+Z takes the words and their spacing back");
    shell.undo_to_note(&first, "Undo of Fight 8 keeps the prior pick");
    // Ctrl+J moved the caret without closing the actions above the draft.
    shell.expect_unclipped("Add a fight");
    // Only the original shares its ID with Old Bridge. The other file can be chosen by path.
    shell.update(|root, _, _| {
        let active = root.app.campaigns.active_campaign().unwrap().clone();
        let folder = active.path.join("Encounters");
        let words = std::fs::read_to_string(folder.join("Bridge Ambush.md")).unwrap();
        let copy = fight_copy(&words, "Bridge Ambush");
        std::fs::create_dir_all(folder.join("North")).unwrap();
        std::fs::write(folder.join("North/Bridge Ambush.md"), copy).unwrap();
        std::fs::write(
            folder.join("Old Bridge.md"),
            words.replace("Bridge Ambush", "Old Bridge"),
        )
        .unwrap();
        let modules = root.app.campaigns.modules().to_vec();
        root.app.encounters.refresh_now(&active, &modules);
    });
    shell.type_in("id:plan-add-fight-button", "bridge ambush");
    for name in [
        "Bridge Ambush · Encounters",
        "Bridge Ambush · Encounters/North",
    ] {
        shell.expect_bounds(name, &format!("{name} is a row"));
    }
    shell.capture("session-plan__03-two-fights-of-one-name__1200x800");
    shell.click("Bridge Ambush · Encounters/North");
    shell.expect_in_note(
        "[[Encounters/North/Bridge Ambush|Bridge Ambush]]",
        "the pick names the file in North even with two equal display names",
    );
    shell.type_in("id:plan-add-fight-button", "bridge ambush");
    let before = note_words(&mut shell);
    // The words laid out in view (`Shell::texts`): the menu's reason, or a message.
    let says = |shell: &mut Shell, why: &str| shell.has_text(|text| text.contains(why));
    shell.press("down enter");
    shell.expect_note(&before, "a shared ID plans nothing");
    // A refusal keeps the menu: its words, its rows and the keyboard, and it says why there.
    assert!(
        says(
            &mut shell,
            "Another file has the id of Encounters/Bridge Ambush.md"
        ),
        "the pick says why: {:?}",
        shell.texts()
    );
    shell.expect_bounds(
        "Bridge Ambush · Encounters/North",
        "the menu stays open with its rows",
    );
    // The search kept its words and the keyboard: seven backspaces leave "bridge", which
    // lists Old Bridge and not Fight 1; new words end the reason.
    for _ in 0.." ambush".len() {
        shell.press("backspace");
    }
    assert!(
        shell.bounds("Old Bridge").is_some() && shell.bounds("Fight 1").is_none(),
        "the search kept its words: {:?}",
        crate::gui::kit::probe::names()
    );
    assert!(
        !says(&mut shell, "Another file has the id of"),
        "new words end the reason"
    );
    for _ in 0.."bridge".len() {
        shell.press("backspace");
    }
    shell.type_text("old bridge");
    shell.press("enter");
    shell.expect_note(&before, "a copy that keeps the fight's id plans nothing");
    assert!(
        says(
            &mut shell,
            "Another file has the id of Encounters/Old Bridge.md"
        ),
        "the pick says why: {:?}",
        shell.texts()
    );
    // Clear the failed search before leaving the menu and returning to its button.
    shell.press("escape");
    shell.expect_unclipped("Find a fight");
    shell.expect_no_target("Clear search", "the failed search is empty");
    assert!(!says(&mut shell, "Another file has the id of"));
    shell.press("escape");
    shell.expect_no_target("Find a fight", "Escape closed the menu");
    shell.press("enter");
    shell.expect_bounds("Find a fight", "Enter on the button opened it again");
    // A pick is decided against the newest fights, not the rows the menu last drew: Fight 9
    // leaves the campaign after the menu drew its row, and Enter lands before a frame.
    shell.type_text("fight 9");
    let before = note_words(&mut shell);
    shell.update_then_press(
        |root, _, _| {
            let active = root.app.campaigns.active_campaign().unwrap().clone();
            std::fs::remove_file(active.path.join("Encounters/Fight 9.md")).unwrap();
            let modules = root.app.campaigns.modules().to_vec();
            root.app.encounters.refresh_now(&active, &modules);
        },
        "enter",
    );
    shell.expect_note(&before, "a fight that left plans nothing");
    assert!(
        says(
            &mut shell,
            "Encounters/Fight 9.md is no longer in the campaign"
        ),
        "the pick says why: {:?}",
        shell.texts()
    );
    shell.press("escape");
    // At the smallest window both menus open clear of the window's edge and the splitter.
    let mut shell = Shell::sized("session-plan", Seed::Groups, 960.0, 1080.0);
    new_session_on_page(&mut shell, TITLE);
    shell.click("Plan");
    expect_fights(&mut shell);
    shell.click("id:plan-add-fight-button");
    shell.expect_unclipped("Shrine of Cinders");
    shell.capture("session-plan__05-fight-menu__960x1080");
    shell.press("escape");
    shell.click("id:plan-add-group-button");
    shell.expect_bounds("Groups choices", "the Group menu lists the groups");
    shell.expect_unclipped(crate::fixtures::GROUP_WATCH);
    shell.capture("session-plan__06-group-menu__960x1080");
    let group = crate::fixtures::GROUP_GOBLINS;
    shell.click(group);
    crate::gui::pages::run::test_open::open_saved(&mut shell, crate::fixtures::RUN);
    let (id, before) = shell.read_run(|run| {
        let group = run
            .groups
            .as_ref()
            .unwrap()
            .iter()
            .find(|row| row.name == group)
            .unwrap();
        (group.id, run.state().participants.len())
    });
    shell.show_page(Page::Sessions);
    shell.click(&format!("Add {group} to fight"));
    assert_eq!(shell.page(), Page::Run);
    shell.expect_unclipped(&format!("Initiative total for {group}"));
    shell.type_text("13");
    assert!(
        shell.read_run(|run| {
            run.state().participants.len() == before
                && run.group_totals.get(&id).is_some_and(|words| words == "13")
        }),
        "the chosen group takes the keyboard without joining"
    );
}

/// A group assembled in the plan: New group opens the group editor
/// in the plan's place, on the Session page, with its back line to the plan; Discard has its
/// Undo in the plan's footer; Ctrl+S saves it and links it in the plan.
#[test]
fn plan_group_assembly() {
    let mut shell = Shell::new("session-plan-groups", Seed::Groups);
    // A saved encounter left open in Encounters: the group in the plan is the roster on screen,
    // and its Add and a drop on it go to the group, never to that encounter.
    shell.click(Page::Encounters.name());
    let paused = shell.read_app(|app| app.encounters.paused_run().unwrap().path.clone());
    shell.click(&format!("id:edit:{}", paused.display()));
    assert!(shell.encounter_editor_open());
    new_session_on_page(&mut shell, "The Crossing");
    shell.choose_menu("Left panel view", "Recordings");
    shell.click("Plan");
    expect_fights(&mut shell);
    shell.click_through(&["id:plan-add-group-button", "New group"]);
    assert!(shell.read_app(|app| app.encounters.group_open_in_plan()));
    assert_eq!(shell.page(), crate::Page::Sessions);
    assert!(shell.has_target("Back to the plan"));
    shell.type_text("Ash Pack");
    // Lookup keeps Recordings, the active group and the note visible.
    shell.press("ctrl-k");
    shell.expect_unclipped("Back to the plan");
    shell.expect_unclipped("Note text");
    shell.expect_unclipped("Hide left panel");
    shell.expect_words("No audio yet");
    shell.press("escape");
    shell.capture("session-plan-groups__01-plan-group-empty__1200x800");
    assert!(!shell.has_text(|text| text.contains("Save or discard this group first")));

    // Discard closes it; the plan's footer has its Undo, which opens it again.
    shell.click("Discard");
    assert!(!shell.read_app(|app| app.encounters.group_open_in_plan()));
    shell.expect_no_target("Back to the plan", "the plan is back");
    // The Undo is the plan's, and the keyboard is in the plan: Ctrl+Z presses it.
    shell.press("ctrl-z");
    assert!(shell.read_app(|app| app.encounters.group_open_in_plan()));

    shell.type_in("Find a creature", "wolf");
    // Two wolves.
    shell.click_through(&["Add Wolf", "Add Wolf"]);
    assert_eq!(
        shell.read_app(|app| app.encounters.group_members().map(|m| m.len())),
        Some(1)
    );
    shell.capture("session-plan-groups__02-plan-group-assembled__1200x800");
    shell.click_through(&["Templates", "Group draft"]);
    shell.expect_unclipped("Back to the plan");
    // The group's save belongs to the open editor in the first session.
    new_session(&mut shell, "At the gate");
    let other = note_words(&mut shell);
    shell.click("Session picker");
    shell.press("escape ctrl-s");
    shell.expect_note(&other, "a hidden group cannot write to another note");
    assert!(shell.read_app(|app| app.encounters.group_open_in_plan()));
    shell.type_in("Session picker", "The Crossing");
    shell.press("enter");
    shell.expect_unclipped("Back to the plan");

    // A creature dragged from Lookup onto the group: one member more, and the open encounter
    // stays as it was.
    shell.press("ctrl-k");
    let mut found = None;
    for _ in 0..200 {
        shell.update_and_notify(|root| root.app.lookup.set_query("Guard"));
        found = shell.read_app(|app| {
            let lookup = &app.lookup;
            (0..lookup.result_count()).find(|&at| {
                lookup
                    .result_row(at)
                    .is_some_and(|row| row.title == "Guard")
            })
        });
        if found.is_some_and(|at| shell.has_target(&format!("id:lookup-result-{at}"))) {
            break;
        }
        shell.wait(std::time::Duration::from_millis(50));
    }
    let at = found.expect("the Guard among Lookup's results");
    shell.click(crate::lookup::SEARCH_NAME);
    shell.press("shift-f10");
    assert!(
        shell.has_target("Add to Ash Pack"),
        "Lookup names the group in the plan"
    );
    shell.press("escape");
    let from = shell
        .expect_bounds(&format!("id:lookup-result-{at}"), "the Guard's row")
        .center();
    // Beside Lookup the group editor shows one pane at a time: its members.
    shell.update_and_notify(|root| {
        root.app.encounters.pane = splat_encounters_ui::encounters::NarrowPane::Roster;
    });
    let to = shell
        .expect_bounds("id:group-members-drop", "the group's members")
        .center();
    shell.drag(from, to);
    assert_eq!(
        shell.read_app(|app| app.encounters.group_members().map(|m| m.len())),
        Some(2),
        "the Guard dropped on the group is its member"
    );
    assert!(
        shell.read_app(|app| app.encounters.draft.is_none()),
        "the group took the place of the saved encounter"
    );
    shell.click("Close Lookup");
    shell.click_through(&["id:group-back", "Note text", "id:group-back"]);
    shell.press("ctrl-s");
    assert!(
        !shell.read_app(|app| app.encounters.group_open_in_plan()),
        "Ctrl+S saves the group and closes it"
    );
    shell.expect_in_note("Ash Pack", "the saved group joins the plan");
    shell.expect_bounds(
        "Edit group Ash Pack",
        "the saved group is a row of the plan",
    );
    shell.capture("session-plan-groups__03-plan-group-saved__1200x800");
    shell.click("Ash Pack");
    assert!(!shell.read_app(|app| app.encounters.group_open_in_plan()));
    shell.expect_words("2 × Wolf");
    shell.click("Ash Pack");
    assert!(!shell.shows_text("2 × Wolf"));
    set_plan_text(&mut shell, "- [ ] Keep watch");
    shell.update_app(|app| app.sessions.flush());
    let path = session_file(&mut shell);
    let before = std::fs::read_to_string(&path).unwrap();
    assert!(before.find("Keep watch").unwrap() < before.find("Ash Pack").unwrap());
    shell.click("More actions for Ash Pack");
    let up = shell.expect_unclipped("Move up");
    let remove = shell.expect_unclipped("Remove from plan");
    assert!(up.bottom() <= remove.top());
    shell.click("Move up");
    let moved = std::fs::read_to_string(&path).unwrap();
    assert!(moved.find("Ash Pack").unwrap() < moved.find("Keep watch").unwrap());
    shell.click("Undo move Ash Pack");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before);

    // Back waits while a new group is unsaved; once the saved group opens again unchanged,
    // Back returns to the plan.
    let group = shell.target_starting("id:plan-add-group-button");
    shell.click(&group);
    shell.click_through(&["New group", "id:group-back"]);
    assert!(
        shell.read_app(|app| app.encounters.group_open_in_plan()),
        "an unsaved group holds Back"
    );
    shell.click_through(&["Discard", "Edit group Ash Pack"]);
    assert!(shell.read_app(|app| app.encounters.group_open_in_plan()));
    // What holds Back, said when it stays open (a flake under full-suite load that no run
    // here repeated): the drafts that hold it, and the reads still in flight.
    let holds = |root: &crate::gui::SplatRoot| {
        use crate::design::{DraftOwner, Unsaved};
        let page = &root.app.encounters;
        format!(
            "group held {}, creature held {}, Encounters read in flight {}",
            DraftOwner::unsaved(page, Unsaved::Group),
            DraftOwner::unsaved(page, Unsaved::Creature),
            page.busy()
        )
    };
    let before = shell.read(holds);
    shell.click("id:group-back");
    assert!(
        !shell.read_app(|app| app.encounters.group_open_in_plan()),
        "Back closes the saved group. Before Back: {before}. After: {}",
        shell.read(holds)
    );
    assert_eq!(shell.page(), crate::Page::Sessions);
}

/// `log-from-play` (T18.2): a done scene that links one World entry has `Add to Log` on its row; it
/// opens Lookup on the entry with its Log field, and Enter writes the line under the entry's Log
/// heading, with its result in Lookup.
#[test]
fn log_from_play() {
    const VARRA: &str = "Captain Varra Black";
    const WORDS: &str = "told the party who burned the ropes at the ford";
    const TYPED: &str = "Told the party who burned the ropes.";
    let subjects = |app: &mut crate::Splat| {
        let dir = app.campaigns.active_campaign().unwrap().path.clone();
        let keep = Shell::write_world_entry(&dir, "Locations/Ashfall Keep.md", "location", "");
        Shell::write_world_entry(
            &dir,
            "NPCs/Captain Varra Black.md",
            "npc",
            &format!("  status: alive\n  in: {{id: {keep}}}\n"),
        );
        app.lookup.refresh();
        dir.join("NPCs/Captain Varra Black.md")
    };
    let mut shell = Shell::new("log-from-play", Seed::Campaign);
    let path = shell.update_app(subjects);
    new_session_on_page(&mut shell, "The Crossing");
    shell.click("Plan");
    set_plan_text(
        &mut shell,
        &format!("- [x] [[{VARRA}]]\n- [x] [[{VARRA}]]: {WORDS}\n- [ ] [[Ashfall Keep]]\n"),
    );
    shell.update_app(|app| app.sessions.flush());
    let short = format!("Add to Log: {VARRA}");
    shell.expect_bounds(
        &short,
        "a done scene with one entry has Add to Log on its row",
    );
    shell.expect_no_target("Add to Log: Ashfall Keep", "a scene still to come has none");
    // The longer scene can wrap. Its action stays on its row at both widths.
    let long = format!("Add to Log: {VARRA}: {WORDS}");
    shell.expect_unclipped(&long);
    shell.choose_menu("Left panel view", "Outline");
    let split = shell.expect_unclipped("Resize sessions column").center();
    let right = shell.expect_unclipped("Note text").right();
    shell.drag(
        split,
        gpui::point(right - crate::gui::theme::L - px(420.), split.y),
    );
    assert_eq!(shell.expect_unclipped("Note text").size.width, px(420.));
    shell.expect_unclipped(&short);
    shell.expect_unclipped(&long);
    shell.capture("log-from-play__01-done-scene-add-to-log__1200x800");
    assert!(
        !shell.has_text(|text| text.contains("Logged this session")),
        "no row says Logged before the Log holds a line"
    );
    shell.click(&format!("More actions for {VARRA}: {WORDS}"));
    shell.expect_no_target(
        "id:plan-menu-scene-0-1-Add to Log",
        "the longer scene needs no second menu action",
    );
    shell.press("escape");
    shell.click("Hide left panel");
    shell.click(&short);
    let field = format!("Log line for {VARRA}");
    shell.expect_bounds(&field, "Lookup opens on the entry's Log field");
    shell.type_text(TYPED);
    shell.press("enter");
    let logged = std::fs::read_to_string(&path).unwrap();
    assert!(
        logged.contains("## Log") && logged.contains(TYPED),
        "the entry's note gains the line under its Log heading: {logged:?}"
    );
    assert!(
        !note_words(&mut shell).contains(TYPED),
        "the session note gains none"
    );
    shell.click_through(&["Close Lookup", "Lookup"]);
    shell.capture("log-from-play__02-log-line-added-in-lookup__1200x800");
    // Back on the plan, the entry's facts say its Log holds a line of this session, on both of
    // its rows (a Log line does not say which scene it came from), and Add to Log stays.
    shell.click("Close Lookup");
    let logged_rows = |shell: &mut Shell| {
        shell
            .texts()
            .iter()
            .filter(|(text, _)| text.ends_with("· Logged this session"))
            .count()
    };
    assert_eq!(
        logged_rows(&mut shell),
        2,
        "both rows of the logged entry say Logged this session"
    );
    shell.expect_bounds(&short, "Add to Log stays on the row for another line");
    shell.capture("log-from-play__03-scene-logged__1200x800");
    shell.click("World changes");
    assert_eq!(
        shell
            .texts()
            .iter()
            .filter(|(words, _)| words.contains(TYPED))
            .count(),
        1
    );
    shell.click("World changes");
    set_note(
        &mut shell,
        &format!("## Plan for tonight\n\n- [x] [[{VARRA}]] [[Ashfall Keep]]: {WORDS}\n"),
    );
    let scene = format!("{VARRA} Ashfall Keep: {WORDS}");
    shell.click(&format!("More actions for {scene}"));
    shell.expect_unclipped(&format!("Start fight with {VARRA}"));
    shell.press("escape");
    shell.click(&format!("Add to Log: {scene}"));
    shell.click(Query::menu("Ashfall Keep"));
    shell.expect_unclipped("Log line for Ashfall Keep");
    shell.press("enter");
    shell.click("Close Lookup");
    set_note(
        &mut shell,
        &format!("## Plan for tonight\n\n- [x] [[{VARRA}]]\n"),
    );
    shell.click("World changes");
    shell.capture("log-from-play__04-world-changes__1200x800");
    assert!(shell.has_text(|words| words.contains(WORDS)));

    shell.click("World changes");
    shell.click(&short);
    shell.type_text("Paid the pilot.");
    shell.click("Close Lookup");
    new_session(&mut shell, "The return");
    set_plan_text(
        &mut shell,
        &format!("- [x] [[{VARRA}]]: Returned the key.\n"),
    );
    shell.update_app(|app| app.sessions.flush());
    let before = std::fs::read_to_string(&path).unwrap();
    let second = format!("Add to Log: {VARRA}: Returned the key.");
    if !shell.has_target(&second) {
        shell.click("Plan");
    }
    shell.click(&second);
    shell.press("enter");
    shell.settle();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        before,
        "Enter cannot submit the parked scene"
    );
    shell.capture("log-from-play__05-choose-line__1200x800");
    shell.click("Start new line");
    shell.press("enter");
    shell.settle();
    let after = std::fs::read_to_string(&path).unwrap();
    assert!(
        after
            .lines()
            .any(|line| line.contains("Session 2") && line.contains("Returned the key.")),
        "second scene keeps its stamp: {after}"
    );
    shell.click(&field);
    shell.press("enter");
    shell.settle();
    let both = std::fs::read_to_string(&path).unwrap();
    assert!(
        both.lines()
            .any(|line| line.contains("Session 1") && line.contains("Paid the pilot.")),
        "original scene keeps its stamp: {both}"
    );

    // A one-row plan lends the menu the draft below. A click alone would
    // scroll a clipped item into view before pressing it.
    let over_note = crate::gui::harness::layout(
        "session-log-target",
        Seed::Campaign,
        |shell| {
            shell.update_app(subjects);
            new_session_on_page(shell, "The tide");
            shell.click("Plan");
            set_plan_text(shell, &format!("- [x] [[{VARRA}]] [[Ashfall Keep]]\n"));
            shell.click(&format!("Add to Log: {VARRA} Ashfall Keep"));
        },
        |shell| {
            let item = shell.expect_unclipped(Query::menu("Ashfall Keep"));
            shell.expect_unclipped("Note text").intersects(&item)
        },
    );
    assert!(over_note.minimum && over_note.compact && !over_note.desktop);
}

#[test]
fn namesakes_in_a_completed_scene() {
    const NORTH: &str = "North/Rowan.md";
    const SOUTH: &str = "South/Rowan.md";
    let layout = crate::gui::harness::layout(
        "session-namesakes",
        Seed::Campaign,
        |shell| {
            shell.world_entry(NORTH, "npc", "");
            let south = shell.world_entry(SOUTH, "npc", "");
            new_session_on_page(shell, "The bridge");
            shell.reload_index(Some(south));
            shell.click("Plan");
            set_plan_text(
                shell,
                "- [x] [[../North/Rowan|Scout]] [[../South/Rowan|Smith]]\n- [ ] Cross the ford\n  - at dawn\n- [ ] Cross the ford\n  - at dusk\n",
            );
            shell.click("Add to Log: Scout Smith");
        },
        |shell| {
            let name = "Rowan · South/Rowan.md";
            shell.expect_unclipped(Query::menu(name));
            let editor = shell.expect_unclipped("Note text");
            shell.press("escape");
            shell.click("More actions for Cross the ford · at dusk");
            shell.capture_layout("session-remove");
            shell.press("escape");
            if shell.size().height == px(640.) {
                shell.click("Add to Log: Scout Smith");
                let directory = shell.campaign().path;
                let read = || {
                    [NORTH, SOUTH]
                        .map(|path| std::fs::read_to_string(directory.join(path)).unwrap())
                };
                let before = read();
                shell.press("end enter");
                shell.type_text("Met at the ford.");
                shell.press("enter");
                assert!(
                    read()[1].contains("Met at the ford."),
                    "End reaches the southern Rowan"
                );
                assert_eq!(read()[0], before[0], "North stays untouched");
                shell.click("Undo add Log line");
                assert_eq!(read(), before, "Undo restores the two namesakes");
                shell.click("Close Lookup");
                shell.replace_in_note(
                    "[[../North/Rowan|Scout]] [[../South/Rowan|Smith]]",
                    "[[../South/Rowan|Smith]] [[../North/Rowan|Scout]]",
                );
                shell.click_through(&["Add to Log: Smith Scout", name]);
                shell.type_text("Gave directions.");
                shell.press("enter");
                assert!(
                    read()[1].contains("Gave directions."),
                    "reversing links keeps the same target"
                );
            }
            editor
        },
    );
    assert!(
        layout.desktop.left() > layout.narrow.left(),
        "the wider notebook gives the plan a separate column"
    );
    assert!(
        layout.full_4k.size.width > layout.tall.size.width,
        "the 4K notebook has more writing space beside the plan"
    );
    assert!(
        layout.tall.size.height > layout.desktop.size.height,
        "the taller notebook shows more of the draft"
    );
}

fn start_storyline_from_outline(shell: &mut Shell, original: &str, task: &str) {
    shell.choose_menu("Left panel view", "Outline");
    shell.click("Note text");
    shell.update(|root, window, cx| {
        page_note_handle(root).set_caret(original.find(task).unwrap(), window, cx)
    });
    shell.settle();
    shell.click("Make storyline…");
}

#[test]
fn storyline_copy_keeps_the_task_destinations() {
    let mut shell = Shell::new("session-story-copy", Seed::Campaign);
    shell.world_entry("Court.md", "location", "");
    let court = shell.world_entry("Places/Court.md", "location", "");
    new_session_on_page(&mut shell, "The gate");
    let original = "## Garden\n\nA bell. ^bell\n\n- [ ] Check [[#Garden]] and [[#^bell|signal]] at [[../Places/Court|the court]]. ^ask\n";
    set_note(&mut shell, original);
    shell.update_app(|app| app.sessions.flush());
    shell.reload_index(Some(court));
    let links = shell.update(|root, _, cx| {
        let owner = crate::gui::links::Host::Session(root.app.sessions.gv_selected());
        crate::gui::links::note_links(root, cx, owner)
    });
    assert!(
        matches!(links.sections("../Places/Court"), Some((crate::gui::kit::NoteKey::File{id, ..}, _)) if id == court),
        "heading suggestions use the linked Court"
    );
    assert!(
        links.sections("./Court").is_none(),
        "a missing sibling does not suggest the root Court"
    );
    start_storyline_from_outline(&mut shell, original, "Check");
    shell.type_text("Gate/Inner/The signal");
    shell.press("enter");
    shell.settle();
    let path = shell.campaign().path;
    let source = crate::lookup::NoteFile::session(&path, &session_file(&mut shell));
    let text = std::fs::read_to_string(path.join("Gate/Inner/The signal.md")).unwrap();
    let copy = crate::lookup::NoteFile::session(&path, &path.join("Gate/Inner/The signal.md"));
    let index = shell.read_app(|app| app.lookup.index().unwrap());
    let destinations = |words: &str, from: &crate::lookup::NoteFile| {
        crate::world::visible_links(words)
            .map(
                |(_, _, target)| match index.resolve_link(&target, Some(from)) {
                    crate::world::Go::Item(at, heading) => {
                        Some((index.items[at].entry.id, heading))
                    }
                    crate::world::Go::Own(heading) => Some((from.id(), heading)),
                    _ => None,
                },
            )
            .collect::<Vec<_>>()
    };
    assert_eq!(
        destinations(&text, &copy),
        destinations(original, &source),
        "the story links back to the session and the named Court"
    );
    shell.undo_to_note(original, "Undo restores the original task and its block ID");
}

/// `prep-to-table` (T4.1-T4.3): a planned encounter's run from setup to its first turn: the setup,
/// a row's menu, NPC initiative rolled, each player's total typed (Enter goes to the next player
/// with none), and Start round 1.
#[test]
fn prep_to_table() {
    const PLAYERS: [(&str, &str); 5] = [
        ("Brannoch Vale", "15"),
        ("Iselle Marrowind", "19"),
        ("Kestrel Dunmoor", "21"),
        ("Oren Thistlewick", "11"),
        ("Sable Harrowgate", "13"),
    ];
    // The shell's dice come from its name (`first_uuid`): this name rolls the cultists 11, so
    // Oren's typed 11 ties with them (`⚠ 3 tied`).
    let mut shell = Shell::new("prep-to-table-6", Seed::Campaign);
    shell.update(|root, _, cx| {
        let campaign = root.app.campaigns.active_campaign().unwrap().clone();
        let modules = root.app.campaigns.modules().to_vec();
        root.app.encounters.refresh_now(&campaign, &modules);
        root.app
            .encounters
            .run_path("Encounters/Shrine of Cinders.md", &campaign)
            .unwrap();
        root.show_page(crate::Page::Run, cx);
    });
    let phase = |shell: &mut Shell| {
        shell.read_app(|app| app.encounters.run().map(|run| run.state().phase.clone()))
    };
    assert_eq!(phase(&mut shell), Some(crate::encounter_run::Phase::Setup));
    shell.capture("prep-to-table__01-run-setup__1200x800");
    shell.click("More actions for Brannoch Vale");
    shell.capture("prep-to-table__02-setup-row-menu__1200x800");
    // 03: the menu's Correct… opens that participant's correction fields in the panel; ties
    // stay on the roster.
    shell.click("Correct");
    let (panel, selected) = shell.read_run(|run| {
        (
            run.page.panel(),
            run.state().participants[run.page.selected()].name.clone(),
        )
    });
    assert_eq!(panel, crate::encounter_run::Panel::Record);
    assert_eq!(selected, "Brannoch Vale");
    let (bonus, view) = crate::gui::kit::probe::find_in_view("Initiative bonus")
        .expect("the Correct tab’s initiative bonus");
    assert!(
        view.contains(&bonus.center()),
        "the initiative bonus {bonus:?} is in view {view:?}"
    );
    // The values, and each one's Clear, start at one x.
    let clears_line_up = |shell: &mut Shell| {
        let clears = ["Current HP", "Maximum HP", "Initiative bonus"].map(|label| {
            shell
                .bounds(&format!("Clear {label}"))
                .map(|clear| clear.left())
        });
        assert!(
            clears
                .iter()
                .all(|left| left.is_some() && *left == clears[0]),
            "each Clear starts at one x: {clears:?}"
        );
    };
    clears_line_up(&mut shell);
    shell.capture("prep-to-table__03-correct-in-setup__1200x800");
    // With values of one and four digits (HP 9 of 1,000), each Clear still starts at one x.
    shell.update_and_notify(|root| {
        let run = root.app.encounters.run_mut().unwrap();
        let at = run.page.selected();
        run.run_command(crate::encounter_run::Command::Health(
            at,
            Some(9),
            Some(1000),
        ));
    });
    clears_line_up(&mut shell);
    shell.update_and_notify(|root| root.app.encounters.run_mut().unwrap().undo());
    shell.update_and_notify(|root| {
        root.app
            .encounters
            .run_mut()
            .unwrap()
            .page
            .show(crate::encounter_run::Panel::Encounter);
    });

    // 04: a player who did not arrive is marked in setup: no field moves, Add to fight keeps
    // its place under a longer Undo, and the absent player is not counted among those who
    // still need initiative.
    let (absent, _) = PLAYERS[0];
    let fields = |shell: &mut Shell| {
        PLAYERS.map(|(player, _)| {
            shell
                .bounds(&format!("Initiative for {player}"))
                .map(|field| field.left())
        })
    };
    let before = (fields(&mut shell), shell.bounds("Add to fight"));
    shell.click(&format!("Here: {absent}"));
    assert!(
        shell.read_run(|run| {
            run.state()
                .participants
                .iter()
                .any(|p| p.name == absent && !p.present)
        }),
        "{absent} is absent"
    );
    assert!(before.0.iter().all(Option::is_some) && before.1.is_some());
    assert_eq!(
        (fields(&mut shell), shell.bounds("Add to fight")),
        before,
        "marking a player absent moves no field and not Add to fight"
    );
    assert!(
        crate::gui::kit::probe::names()
            .iter()
            .any(|name| name.starts_with(&format!("Undo: mark {absent} absent"))),
        "Undo names the act: {:?}",
        crate::gui::kit::probe::names()
    );
    assert!(
        shell.has_text(
            |words| words.contains("and 3 more need initiative") && !words.contains(absent)
        ),
        "the absent player is not counted: {:?}",
        shell.texts()
    );
    shell.capture("prep-to-table__04-absent-at-start__1200x800");
    shell.click(&format!("Here: {absent}"));
    assert!(
        shell.read_run(|run| {
            run.state()
                .participants
                .iter()
                .any(|p| p.name == absent && p.present)
        }),
        "one press marks {absent} back"
    );
    shell.click("Roll NPCs");
    shell.capture("prep-to-table__05-npcs-rolled__1200x800");
    for (at, (player, total)) in PLAYERS.iter().enumerate() {
        let field = format!("Initiative for {player}");
        if at != PLAYERS.len() / 2 {
            shell.click(&field);
        }
        shell.type_text(total);
        if at == 0 {
            shell.capture("prep-to-table__06-first-player-initiative__1200x800");
        }
        // Enter goes to the next player who has no initiative.
        if at + 1 == PLAYERS.len() / 2 {
            shell.press("enter");
        }
    }
    let totals = shell.read_run(|run| {
        run.state()
            .participants
            .iter()
            .filter(|p| !p.npc)
            .map(|p| (p.name.clone(), p.initiative))
            .collect::<Vec<_>>()
    });
    for (player, total) in PLAYERS {
        assert!(
            totals.iter().any(|(name, initiative)| name == player
                && initiative.map(|i| i.to_string()).as_deref() == Some(total)),
            "{player} has {total}: {totals:?}"
        );
    }
    // Oren's 11 ties with the cultists' shared 11, and Setup says so under its title: the note's
    // name is its count (`run::setup`), so "3 tied" is Oren and both cultists.
    shell.expect_bounds("3 tied", "Setup shows the tie note");
    // Each initiative field shows its two digits whole.
    for (player, total) in PLAYERS {
        let room = shell
            .bounds(&format!("Initiative for {player} words"))
            .unwrap_or_else(|| panic!("{player}’s initiative field"))
            .size
            .width;
        let digits = shell.read_window(|window, _| {
            crate::gui::kit::measure::width(window, crate::gui::theme::Type::Body, total)
        });
        assert!(
            room >= digits,
            "{player}’s field has {room:?} for {total} ({digits:?})"
        );
    }
    shell.capture("prep-to-table__07-all-initiative-entered__1200x800");
    // 08: a tie arrow moves a tied row, its Undo names the row and its direction, the places
    // change, and the ready line names who goes first.
    let places = || {
        crate::gui::kit::probe::names()
            .into_iter()
            .filter(|name| name.starts_with("Place of "))
            .collect::<Vec<_>>()
    };
    shell.settle();
    let before = places();
    let tie = crate::gui::kit::probe::unique_name(|name| {
        name.starts_with("Move Oren Thistlewick before ")
    })
    .unwrap_or_else(|| panic!("a tie arrow: {:?}", crate::gui::kit::probe::names()));
    shell.click(&tie);
    let after = places();
    assert_ne!(before, after, "the places change");
    assert!(
        crate::gui::kit::probe::names().iter().any(|name| {
            name.starts_with("Undo: move ") && (name.ends_with(" up") || name.ends_with(" down"))
        }),
        "the tie’s Undo names the row and its direction: {:?}",
        crate::gui::kit::probe::names()
    );
    let first = after
        .iter()
        .find_map(|place| place.strip_prefix("Place of ")?.strip_suffix(": 1st"))
        .expect("a first place")
        .to_owned();
    assert!(
        shell.has_text(|words| words.contains(&format!("{first} goes first"))),
        "the ready line names {first}: {:?}",
        shell.texts()
    );
    shell.capture("prep-to-table__08-shared-roll-order__1200x800");
    shell.click("Start round 1");
    assert_eq!(
        phase(&mut shell),
        Some(crate::encounter_run::Phase::Running)
    );
    shell.expect_unclipped("Sync on · Not connected");
    shell.expect_unclipped("Stop sync");
    shell.expect_unclipped("Connect D&D Beyond");
    shell.capture("prep-to-table__09-first-turn__1200x800");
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
    assert_eq!(
        (left.top(), left.bottom()),
        (main.top(), main.bottom()),
        "the two editors share both edges"
    );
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

#[test]
fn planner_and_play_keep_different_places() {
    for (width, height) in [(960., 1080.), (1200., 800.), (1920., 1080.), (1920., 2160.)] {
        let dims = format!("{}x{}", width as u32, height as u32);
        let mut shell = Shell::sized(&format!("planner-{dims}"), Seed::Campaign, width, height);
        let _outside = (width == 960.).then(|| external_sessions(&mut shell));
        saved_grid_without_scene(&mut shell);
        new_session_on_page(&mut shell, "The ferry");
        let prompts = note_words(&mut shell);
        shell.click_through(&["Sections", "Secrets and clues"]);
        shell.expect_note(&prompts, "opening a prompt is a move");
        let top = |shell: &mut Shell| {
            shell
                .text_bounds(|line| line == "Secrets and clues")
                .expect("the active prompt")
                .top()
        };
        let before = top(&mut shell);
        shell.type_text("X");
        assert_eq!(top(&mut shell), before, "the first letter keeps its place");
        shell.expect_words("Recap of last time");
        shell.expect_words("People and places");
        shell.click_through(&["Sections", "People and places"]);
        shell.type_text("Mara");
        assert_eq!(
            note_words(&mut shell),
            prompts
                .replace("## Secrets and clues\n\n", "## Secrets and clues\n\nX\n\n")
                .replace(
                    "## People and places\n\n",
                    "## People and places\n\nMara\n\n"
                )
        );
        shell.capture(&format!("planner__prompts__{dims}"));
        if width == 960. {
            // Opening a line between adjacent headings or at an unterminated
            // last heading changes nothing until typing. Undo restores both.
            let adjacent = "## First\n## Last";
            set_note(&mut shell, adjacent);
            for (heading, expected) in [
                ("First", "## First\n\nMara\n\n## Last"),
                ("Last", "## First\n## Last\n\nMara"),
            ] {
                shell.click_through(&["Sections", heading]);
                assert_eq!(note_words(&mut shell), adjacent);
                shell.type_text("Mara");
                assert_eq!(note_words(&mut shell), expected);
                shell.press("ctrl-z");
                assert_eq!(note_words(&mut shell), adjacent);
            }
        }
        let initial = "## Crossing\n\nMeet [[Rowan]] at the pier. %% [[Spy]] %%\n\n### Current\n\nSlow.\n\n## Tower\n\nWatch the hill.\n\n## What happened\n\n";
        set_note(&mut shell, initial);
        shell.choose_menu("Left panel view", "Outline");
        shell.click("Crossing");
        // The missing link also has a repair action in the note.
        shell.expect_bounds(
            Query::under("outline-scroll", "Rowan"),
            "the outline lists the visible link",
        );
        shell.expect_no_target("Spy", "the outline omits links inside comments");
        // The outline and the note can show the same label. Only count the heading
        // inside the note when checking which prompts are visible.
        let heading_in_note = |shell: &mut Shell| {
            let note = shell.expect_bounds("Note text", "the note's frame");
            shell
                .texts()
                .iter()
                .any(|(text, at)| text == "What happened" && note.contains(&at.center()))
        };
        assert!(heading_in_note(&mut shell), "prep keeps the empty prompt");
        shell.click("What happened");
        let editor = note_handle(&mut shell);
        assert!(shell.read_window(|window, cx| editor.focused(window, cx)));
        assert_eq!(shell.inspect(|cx| editor.caret(cx)), initial.len());
        assert_eq!(note_words(&mut shell), initial);
        assert!(
            shell.shows_text("What happened") && heading_in_note(&mut shell),
            "the empty heading stays in the note before the first letter"
        );
        shell.capture(&format!("planner__00-empty-heading__{dims}"));
        shell.type_text("The ferryman left.");
        assert!(note_words(&mut shell).ends_with("## What happened\n\nThe ferryman left."));
        if width == 960. {
            set_note(
                &mut shell,
                "## Plan for tonight\n\n- [ ] Find the ferryman.\n",
            );
            let editor = note_handle(&mut shell);
            shell.update(move |_, window, cx| editor.set_caret(0, window, cx));
            assert!(
                shell.shows_text("1 scene, in the plan"),
                "the editor keeps the plan summary when the outline replaces the plan"
            );
        }
        set_note(&mut shell, initial);
        shell.click("Tower");
        shell.choose_menu("Sections", "Crossing");
        shell.capture(&format!("planner__01-outline__{dims}"));
        shell.end_of_note();
        shell.click("Link a note at the cursor");
        shell.expect_bounds("Link picker", "the link is chosen in the note editor");
        shell.type_text("Rowan");
        shell.press("escape");
        shell.expect_note(initial, "cancelling writes no link marks");
        shell.click("id:outline-pin");
        shell.press("enter");
        assert_eq!(shell.page(), Page::Sessions);
        shell.click("Undo add “Crossing”");
        shell.expect_no_target(
            "Undo add “Crossing”",
            "Undo ran without leaving preparation",
        );
        shell.press("ctrl-k");
        shell.screen_reader();
        let unlocked = shell.accessible("Button", "Keep Lookup open");
        assert_eq!(unlocked["toggled"], "False");
        assert_eq!(
            unlocked["description"],
            "Keep Lookup open while you change sections"
        );
        shell.click("Keep Lookup open");
        let locked = shell.accessible("Button", "Keep Lookup open");
        assert_eq!(locked["toggled"], "True");
        assert_eq!(
            locked["description"],
            "Close Lookup when you change sections"
        );
        shell.click("Tower");
        assert!(
            shell.lookup_open(),
            "the lock holds Lookup through a scene change"
        );
        if width == 960. {
            let play = shell.expect_unclipped("Play session");
            let templates = shell.expect_unclipped("Templates");
            let selector = shell.expect_unclipped("Left panel view");
            let toggle = shell.expect_unclipped("Hide left panel");
            assert!(
                play.center().y == templates.center().y && selector.center().y == toggle.center().y,
                "the page actions and the left panel controls each keep one row beside Lookup"
            );
        }
        let up = shell.expect_unclipped("Move section up");
        let down = shell.expect_unclipped("Move section down");
        assert_eq!(up.center().y, down.center().y);
        shell.capture(&format!("planner__04-lookup__{dims}"));
        shell.click_through(&["Keep Lookup open", "Crossing"]);
        assert!(
            !shell.lookup_open(),
            "an unlocked Lookup gives the draft its room"
        );
        shell.click("Move section down");
        assert!(
            note_words(&mut shell).starts_with("## Tower\n\nWatch the hill.\n\n## Crossing"),
            "the sibling moved"
        );
        shell.expect_in_note(
            "### Current\n\nSlow.\n\n## What happened",
            "the child stayed with its parent",
        );
        shell.undo_to_note(initial, "outline move is a text step");
        shell.click("Tower");
        shell.choose_menu("Sections", "Crossing");
        shell.expect_bounds(
            "New section",
            "adding a heading differs from adding a plan scene",
        );
        shell.click("id:outline-add");
        shell.expect_in_note(
            "Slow.\n\n## New section\n\n## Tower",
            "scene follows selected subtree",
        );
        shell.press("ctrl-z");
        shell.click("Tower");
        shell.choose_menu("Sections", "Crossing");
        shell.click("Play session");
        assert_eq!(shell.page(), Page::Screen);
        shell.capture(&format!("planner__02-play__{dims}"));
        shell.expect_no_target("tile Current section", "Play leaves the layout alone");
        assert!(
            !shell.has_text(|line| line.contains("Slow.")),
            "no reader above the grid"
        );
        shell.expect_unclipped("Add Current section tile");
        for control in ["Expand section", "Shrink section", "Hide section"] {
            shell.expect_no_target(control, "Arrange owns the size of the scene");
        }
        let place = |shell: &mut Shell, title: &str| {
            shell.read_app(|app| {
                app.screen.screen().unwrap().grids[0]
                    .tiles
                    .iter()
                    .find(|tile| tile.title().words() == title)
                    .expect("the tile is on Table")
                    .place
            })
        };
        let pin = place(&mut shell, "What happened");
        add_current_scene(&mut shell);
        shell.expect_no_target(
            "Add Current section tile",
            "the current reader is already open",
        );
        let added = place(&mut shell, "Current section");
        let scene = shell.expect_bounds("tile Current section", "the added reader");
        let words = shell.text_bounds(|line| line.contains("Slow.")).unwrap();
        assert!(
            scene.contains(&words.center()),
            "the child heading belongs to Crossing"
        );
        assert!(!shell.has_text(|line| line.contains("Watch the hill.")));
        shell.click("Arrange");
        shell.press("alt-5 down shift-down enter");
        // The grid scrolls to reveal the resized tile in a short window.
        let resized = place(&mut shell, "Current section");
        assert_eq!(resized.row, added.row + 1);
        assert_eq!(resized.span.rows, added.span.rows + 1);
        let room = shell.expect_bounds("tile Current section", "the resized reader");
        assert!(room.size.height > scene.size.height);
        assert_eq!(place(&mut shell, "What happened"), pin, "the pin stays put");
        shell.capture(&format!("planner__05-resized__{dims}"));
        shell.click("Arrange");
        shell.press("alt-5 delete enter");
        shell.expect_no_target("tile Current section", "Delete removes the reader");
        shell.expect_unclipped("Crossing");
        assert!(!shell.has_text(|line| line.contains("Slow.")));
        shell.click("Undo remove tile “Current section”");
        assert_eq!(place(&mut shell, "Current section"), resized);
        shell.expect_contains("Slow.");
        shell.click_through(&["Prep", "Tower"]);
        assert!(!heading_in_note(&mut shell), "play hides the unused prompt");
        shell.click("What happened");
        shell.press("enter");
        assert!(
            heading_in_note(&mut shell),
            "keep the active prompt in play"
        );
        shell.press("ctrl-z");
        shell.click_through(&["Tower", "Return to play"]);
        assert!(
            shell.has_target("Crossing"),
            "consulting another section does not advance play"
        );
        shell.click_through(&["Prep", "Show in play"]);
        assert!(
            shell.has_target("Tower"),
            "explicit switch changes the live scene"
        );
        shell.click("Prep");
        let repeated = initial.replace(
            "## What happened",
            "## Tower\n\nThe other hill.\n\n## What happened",
        );
        set_note(&mut shell, &repeated);
        shell.click("Sections");
        shell.expect_no_target("Tower", "the Headings menu distinguishes duplicate names");
        shell.expect_bounds(Query::menu("Tower · 1 of 2"), "the first place in the note");
        shell.expect_bounds(
            Query::menu("Tower · 2 of 2"),
            "the second place in the note",
        );
        shell.press("escape");
        set_note(&mut shell, &repeated.replacen("## Tower", "## Beacon", 1));
        shell.click("Return to play");
        shell.settle();
        assert!(
            shell.has_target("Beacon") && shell.has_text(|text| text.contains("Watch the hill")),
            "renaming the live scene keeps it in play even when another Tower remains"
        );
        shell.click("Prep");
        set_note(&mut shell, &repeated);
        shell.click("Move section down");
        // The editor keeps the keyboard to rename the moved heading. When we tab
        // back, the outline must follow the same Tower past its namesake.
        let note = note_handle(&mut shell);
        assert!(shell.in_window(|window, cx| note.focused(window, cx)));
        let outline = shell.expect_bounds("Session outline", "the outline stays open");
        let mark = (0..20)
            .find_map(|_| {
                shell.press("shift-tab");
                shell
                    .bounds("Keyboard row")
                    .filter(|row| outline.contains(&row.center()))
            })
            .expect("Shift+Tab reaches the outline");
        let moved = shell.expect_bounds(
            Query::under("outline-scroll", "Tower · 2 of 2"),
            "the moved Tower",
        );
        assert!(moved.contains(&mark.center()), "the ring follows the move");
        shell.press("enter");
        let at = note_words(&mut shell)
            .find("Tower\n\nWatch the hill.")
            .unwrap();
        assert_eq!(
            shell.inspect(|cx| note.caret(cx)),
            at,
            "Enter opens the moved Tower"
        );
        shell.click("Return to play");
        assert!(
            shell.has_text(|text| text.contains("Watch the hill")),
            "moving a scene past another of the same name keeps the live scene"
        );
        shell.expect_bounds(
            "Tower · 2 of 2",
            "the live button distinguishes both headings",
        );
        shell.click("id:play-current");
        shell.expect_bounds("Tower · 2 of 2 (checked)", "the current section is marked");
        shell.capture(&format!("planner__06-headings__{dims}"));
        shell.press("up enter");
        shell.settle();
        assert!(
            shell.has_target("Tower · 1 of 2")
                && shell.has_text(|line| line.contains("The other hill."))
        );
        shell.click("id:play-current");
        shell.expect_bounds(
            "Tower · 1 of 2 (checked)",
            "the menu follows the keyboard choice",
        );
        shell.press("down enter");
        shell.settle();
        assert!(
            shell.has_target("Tower · 2 of 2")
                && shell.has_text(|line| line.contains("Watch the hill."))
        );
        shell.click("Prep");
        set_note(&mut shell, initial);
        shell.settle();
        shell.click("Return to play");
        shell.press("ctrl-j");
        shell.type_text("The ferry left.");
        shell.press("escape");
        shell.expect_in_note("The ferry left.", "quick notes use the same draft");
        let live = shell.selected_session();
        shell.click("Prep");
        new_session(&mut shell, "The landing");
        let next = shell.selected_session();
        assert_ne!(live, next);
        assert_eq!(
            shell.read_app(|app| app.sessions.current()),
            live,
            "a new draft does not become the live session"
        );
        shell.choose_menu("Left panel view", "Compare");
        shell.capture(&format!("planner__03-previous__{dims}"));
        shell.expect_unclipped("Comparison session");
        shell.expect_unclipped("Session picker");
        assert!(
            shell.shows_text("Read only"),
            "the previous note cannot be edited"
        );
        let words = note_words(&mut shell);
        shell.click("Hide left panel");
        shell.expect_no_target("Comparison session", "the previous reader closed");
        assert_eq!(shell.selected_session(), next);
        assert_eq!(note_words(&mut shell), words);
        shell.click("Show left panel");
        assert!(
            shell.has_text(|text| text.contains("Watch the hill")),
            "the full previous note is available while drafting"
        );
        shell.click("Return to play");
        assert_eq!(shell.selected_session(), live);
        assert!(shell.has_target("Tower"));
        shell.click("Prep");
        assert_eq!(
            shell.selected_session(),
            next,
            "prep remembers the other draft"
        );
        shell.click("Open Session 1");
        assert_eq!(shell.page(), Page::Sessions);
        assert_eq!(
            shell.selected_session(),
            live,
            "the lower action opens the live note in prep"
        );
        if width == 1200. {
            set_note(&mut shell, &repeated);
            shell.settle();
            shell.click("Return to play");
            shell.expect_unclipped("Tower · 1 of 2");
            shell.click("Prep");
            set_note(
                &mut shell,
                &repeated.replace("## Tower\n\nWatch the hill.\n\n", ""),
            );
            shell.settle();
            shell.click("Return to play");
            shell.expect_unclipped("Choose section");
        }
    }
}

#[test]
fn storylines_from_a_session_task_and_at_the_table() {
    for (width, height) in [
        (960, 640),
        (960, 1080),
        (1200, 800),
        (1920, 1080),
        (1920, 2160),
        (3840, 2160),
    ] {
        let mut shell = Shell::sized("story-prep", Seed::Campaign, width as f32, height as f32);
        let court = shell.world_entry("Places/Court.md", "location", "");
        let story = shell.world_entry(
            "Storylines/The seal.md",
            "storyline",
            "  status: resolved\n",
        );
        let path = shell.campaign().path.join("Storylines/The seal.md");
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str("\n## Reminders\n\n- [[../Places/Court|Court]]: A clerk might warn the judge.\n- [[Court]]: Check the wax. ^wax\n");
        std::fs::write(&path, &text).unwrap();
        new_session_on_page(&mut shell, "The writ");
        shell.reload_index(Some(story));
        let original = "## Garden\n\nGo to [[../Places/Court|Court]].\n\n## River\n\nNo clerk. `[[Court]]` %% [[Court]] %%\n\n## Open threads\n\n- [ ] Return the lantern to [[../Places/Court|Court]].  ^lamp-1\n";
        set_note(&mut shell, original);
        start_storyline_from_outline(&mut shell, original, "lantern");
        shell.type_text("A lantern");
        shell.capture(&format!("story-prep__01-title__{width}x{height}"));
        expect_draft_picker(&mut shell);
        shell.expect_unclipped("Storyline title");
        shell.expect_unclipped("Place for new note");
        let create = shell.target_starting("Create storyline “A lantern”");
        shell.expect_unclipped(&create);
        if height == 640 || height == 2160 {
            continue;
        }
        shell.press("enter");
        shell.settle();
        let now = note_words(&mut shell);
        assert_eq!(
            now,
            original.replace("  ^lamp-1", " [[A lantern]]  ^lamp-1"),
            "the task keeps its words, destination and block ID"
        );
        let file =
            std::fs::read_to_string(shell.campaign().path.join("Storylines/A lantern.md")).unwrap();
        let (_, body) = crate::sessions::split_note(&file).unwrap();
        assert!(
            body.trim_start().starts_with(
                "# A lantern\n\nReturn the lantern to [[../Places/Court|Court]].\n\n## Party plan"
            ),
            "the task belongs below the story's title: {body}"
        );
        shell.wait_until("created a typed story with the original words", |root| {
            root.app.lookup.index().is_some_and(|i| {
                let crate::world::Go::Item(at, _) = i.resolve_link("A lantern", None) else {
                    return false;
                };
                crate::world::stories::is_story(&i.items[at])
                    && i.items[at].entry.body.contains("Return the lantern")
            })
        });
        shell.click_through(&["Garden", "Play session"]);
        let threads = shell.update_app(|app| {
            app.sessions
                .open_threads(&app.lookup.index().unwrap())
                .unwrap()
        });
        assert_eq!(
            threads
                .on(court)
                .first()
                .map(|thread| thread.words.as_str()),
            Some("Return the lantern to Court. A lantern"),
            "the Court thread shows the task without the final block ID"
        );
        shell.expect_bounds(
            "tile Current section",
            "the starter grid includes the reader",
        );
        shell.settle();
        shell.expect_bounds(
            "Log outcome for The seal · Court · A clerk might warn the judge.",
            "a resolved story can still prompt the DM",
        );
        shell.capture(&format!("story-prep__02-live__{width}x{height}"));
        let next = shell.expect_unclipped("Next · 1 of 2");
        shell.click("Next · 1 of 2");
        assert_eq!(
            shell.expect_unclipped("Next · 2 of 2").origin,
            next.origin,
            "the next reminder stays under the pointer"
        );
        let second = "Log outcome for The seal · Court · Check the wax.";
        shell.expect_bounds(second, "the name identifies the second prompt at Court");
        set_note(&mut shell, &format!("{now}\n## Notes\n\nA bell rings.\n"));
        shell.expect_bounds(second, "editing Notes keeps the selected Garden reminder");
        shell.play_action(width, second);
        shell.expect_bounds("Log and clear", "the live prompt opens the Log in Lookup");
        shell.insert_text("The seal is intact.");
        let tile = shell.expect_bounds("tile Current section", "the scene stays beside Lookup");
        let heading = shell.expect_unclipped("Current scene · Garden");
        assert!(
            tile.contains(&heading.center()),
            "show Garden by the passage while Lookup shows The seal"
        );
        shell.capture(&format!("story-prep__03-lookup__{width}x{height}"));
        shell.press("escape");
        shell.expect_unclipped("Discard Log line");
        shell.press("escape");
        assert!(!shell.lookup_open(), "the next Escape closes Lookup");
        shell.click_through(&["Lookup", "Log line for The seal"]);
        shell.press("enter");
        shell.settle();
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(
            saved.contains("The seal is intact. · [[Court]] ^wax")
                && saved.contains("A clerk might warn")
                && !saved.contains("Check the wax"),
            "recording from play clears only the selected reminder: {saved}"
        );
        shell.wait_until("the other cue stays in play", |root| {
            root.app
                .lookup
                .index()
                .is_some_and(|i| i.items[i.position(story).unwrap()].reminders.len() == 1)
        });
        shell.settle();
        shell.expect_bounds(
            "id:story-record-0",
            "the other cue is still in the live scene",
        );
        shell.click_through(&["id:play-current", "River"]);
        shell.expect_no_target("id:story-record-0", "changing scene clears the live prompt");
        shell.click("id:lookup-story-more-button");
        let cue = shell.expect_unclipped("Court · A clerk might warn the judge.");
        assert_eq!(
            cue,
            shell.expect_unclipped(
                "Log outcome for The seal · Court · A clerk might warn the judge."
            ),
            "the short menu choice keeps its storyline in the accessible name"
        );
    }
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
        shell.click("Next difference");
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
    shell.expect_no_target("Session title", "a date edit leaves the title");
    shell.replace_in("Date", "2026-03-03");
    shell.press("ctrl-s");
    let read = || std::fs::read_to_string(&path).unwrap();
    assert!(read().contains("2026-03-03"));
    shell.replace_in("Edit date", "wrong");
    shell.press("ctrl-s escape");
    shell.expect_unclipped("2026-03-03 · Unsaved date");
    shell.click("Rename session");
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
    shell.expect_unclipped("Try again");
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
        shell.press("escape");
        shell.click("New template");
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
    let menu = shell.target_starting("id:recording-menu-button-");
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
    let menu = format!("id:recording-menu-button-{}", recording.display());
    shell.click_through(&[&menu, "Process again…"]);
    std::fs::write(&summary, "The synced summary.").unwrap();
    shell.click("Replace the results");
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
    shell.click("Drafts saved locally");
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
    assert_eq!(shell.page(), Page::Screen);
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
