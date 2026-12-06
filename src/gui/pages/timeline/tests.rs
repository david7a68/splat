//! The Timeline page: add, name, rule, remove and their Undos, the filters, Ctrl+S, a journey's
//! encounter checks, and the captures (`<scenario>__<step>`, paired with the references).
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use crate::fixtures::Seed;
use crate::gui::harness::Shell;
use crate::timeline::Kind;
use gpui::{point, px, size};
use std::fs;

/// A road table: a Bridge Ambush on 15-17, a toll gang (Shrine of Cinders) on 18-20.
pub(crate) const ROAD: &str = "# Road\n\n## On the road\n\n<!-- splat:rolls key=road dice=1d20 per=day -->\n\n| d20 | On the road |\n| --- | --- |\n| 1-14 | Nothing stirs. |\n| 15-17 | [[Bridge Ambush]] waits by the old quarry gate, where the road narrows between walls of loose stone. |\n| 18-20 | A toll gang blocks the way: [[Shrine of Cinders]]. |\n";

fn events(shell: &mut Shell) -> Vec<crate::timeline::Event> {
    shell.read(|root| root.app.timeline.events().to_vec())
}

fn selected(shell: &mut Shell) -> Option<String> {
    shell.read(|root| root.app.timeline_page.selected.clone())
}

/// The first day: on an empty Timeline `Start with day 1`, else `Add Day`.
fn first_day(shell: &mut Shell) {
    if events(shell).is_empty() {
        assert!(
            shell.bounds("Start with day 1").is_some(),
            "the empty state"
        );
        shell.click("Start with day 1");
    } else {
        shell.click("Add Day");
    }
    shell.settle();
}

/// The session-notes scenario's Timeline steps: a session's plan adds a Long rest (linked in the
/// note), a Travel and a Major event; on the Timeline a Day named Harvest Eve starts the timeline,
/// and the rest is renamed and placed. Then the Rests filter, and the rest removed while the note
/// still links to it.
#[test]
fn session_notes_timeline_steps() {
    let mut shell = Shell::new("session-notes", Seed::Campaign);
    shell.click("Session");
    shell.update(|root, _, _| root.app.encounters.wait_for_load());
    shell.settle();
    shell.click("New session");
    shell.type_text("Ash on the Road");
    shell.click("Create session");
    // Step 06: the session's processing has finished before the Timeline steps, so the rail says
    // `Processed` on every page.
    shell.update(|root, _, cx| {
        root.app.sessions.simulate_job_finished();
        cx.notify();
    });
    shell.click("Long rest");
    shell.click("id:plan-add-more-button");
    shell.click("Travel");
    shell.click("id:plan-add-more-button");
    shell.click("Major event");
    shell.click("Add to notes: Long rest");
    shell.update(|root, _, _| root.app.sessions.flush());
    shell.click("Timeline");
    shell.click("Add Day");
    shell.type_text("Harvest Eve");
    shell.click("Place this event after");
    shell.click("Start of the timeline");
    // Session of this event and Show one session are pickers over the sessions: Enter picks the
    // session by its id, and the first row is for none.
    let session = shell.read(|root| root.app.sessions.current());
    assert!(session.is_some(), "Ash on the Road is the session");
    let harvest = |shell: &mut Shell| {
        events(shell)
            .into_iter()
            .find(|event| event.title == "Harvest Eve")
            .and_then(|event| event.own_session())
    };
    shell.click("Session of this event");
    shell.click("No session");
    assert_eq!(harvest(&mut shell), None, "No session takes it out");
    shell.click("Session of this event");
    shell.type_text("ash");
    shell.press("enter");
    assert_eq!(
        harvest(&mut shell),
        session,
        "Enter picks the session by its id"
    );
    shell.click("Show one session");
    shell.type_text("ash");
    shell.press("enter");
    assert_eq!(
        shell.read(|root| root.app.timeline_page.session),
        session,
        "the list shows that session"
    );
    shell.click("Show one session");
    shell.click("All sessions");
    assert_eq!(shell.read(|root| root.app.timeline_page.session), None);
    let rest = events(&mut shell)
        .into_iter()
        .find(|event| event.kind == Kind::LongRest)
        .expect("the plan's rest");
    shell.update(|root, _, cx| {
        root.app.timeline_page.select(Some(rest.id.clone()));
        cx.notify();
    });
    shell.click("Title");
    shell.press("ctrl-a");
    shell.type_text("Rest at the mill");
    shell.click("Where");
    shell.type_text("Old mill");
    shell.press("ctrl-s");
    let now = events(&mut shell);
    assert_eq!(
        now.len(),
        4,
        "a Day, a Long rest, a Travel and a Major event"
    );
    assert_eq!(now[0].title, "Harvest Eve", "the Day starts the timeline");
    let renamed = now.iter().find(|event| event.id == rest.id).unwrap();
    assert_eq!(
        (renamed.title.as_str(), renamed.place.as_str()),
        ("Rest at the mill", "Old mill")
    );
    assert!(renamed.own_session().is_some(), "the rest is the session's");
    // The title was typed letter by letter: the offer names only the old name the note's link
    // says.
    let old = shell.read(|root| {
        root.app
            .sessions
            .event_link_offer(&root.app.timeline, &rest.id)
            .map(|offer| offer.old().to_vec())
    });
    assert_eq!(old, Some(vec!["Long rest".to_owned()]));
    let processed = |shell: &mut Shell| {
        shell.bounds("id:rail-recording").is_some()
            && shell
                .read(|root| root.app.sessions.recording_detail())
                .as_deref()
                == Some("Processed")
    };
    assert!(
        processed(&mut shell),
        "the rail says Processed on the Timeline page"
    );
    crate::gui::pages::sessions::tests::capture(
        &mut shell,
        "session-notes__18-timeline-event__1200x800",
    );
    shell.click("Rests");
    assert_eq!(
        selected(&mut shell),
        Some(rest.id.clone()),
        "the rest stays open"
    );
    assert!(processed(&mut shell), "the rail still says Processed");
    crate::gui::pages::sessions::tests::capture(
        &mut shell,
        "session-notes__21-timeline-filtered__1200x800",
    );
    shell.click("All");
    shell.click("More actions for Rest at the mill");
    shell.click("Remove");
    crate::gui::pages::sessions::tests::capture(
        &mut shell,
        "session-notes__22-timeline-removed__1200x800",
    );
}

/// The file changed under an edit of the same event: the draft beside the file, aligned, the
/// differing line marked (`kit::DraftComparison`), until the DM chooses. A later change of the
/// file shows in the comparison.
#[test]
fn a_disk_conflict_compares_the_draft_and_the_file() {
    let mut shell = Shell::new("timeline-conflict", Seed::Campaign);
    shell.click("Timeline");
    first_day(&mut shell);
    shell.click("Add Long rest");
    shell.type_text("Rest at the mill");
    shell.press("ctrl-s");
    let path = shell.read(|root| root.app.timeline.path().map(|p| p.to_path_buf()));
    let path = path.expect("a Timeline file");
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("Rest at the mill"));
    // A write that fails stays failed through a capture: the capture tries no save the app's
    // timer would not make, and the DM's Ctrl+S is the retry.
    use std::os::unix::fs::PermissionsExt;
    let folder = path.parent().unwrap().to_path_buf();
    let open = fs::metadata(&folder).unwrap().permissions();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o555)).unwrap();
    shell.click("Where");
    shell.type_text("Old mill");
    shell.press("ctrl-s");
    fs::set_permissions(&folder, open).unwrap();
    let failed = |shell: &mut Shell| shell.read(|root| root.app.timeline.not_saved());
    assert!(failed(&mut shell), "the write failed");
    shell.capture("timeline-conflict__00-write-failed__1200x800");
    assert!(
        failed(&mut shell),
        "the capture left the failure for the DM"
    );
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        saved,
        "the capture wrote nothing"
    );
    shell.press("ctrl-s");
    assert!(!failed(&mut shell), "Ctrl+S tried again");
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("Old mill"), "and saved the words");
    // The DM renames the rest, and Obsidian renames it too before the DM saves. The outside
    // write comes after the DM's typing: written before it, the file watcher can take the
    // outside name first (no conflict, the DM then edits the newer name), and the test would
    // depend on when the watcher runs.
    shell.click("Title");
    shell.press("ctrl-a");
    shell.type_text("Rest at the old mill");
    fs::write(
        &path,
        saved.replace("Rest at the mill", "Rest by the river"),
    )
    .unwrap();
    shell.press("ctrl-s");
    assert!(
        shell.bounds("Overwrite with my timeline").is_some(),
        "the choice waits"
    );
    // The rail says it in words its column holds (as `Notes changed`); the hover has them all.
    let names = crate::gui::kit::probe::names();
    assert!(
        names.iter().any(|name| name == "Timeline changed")
            && !names.iter().any(|name| name == "Timeline changed on disk"),
        "the rail's short words: {names:?}"
    );
    crate::gui::pages::sessions::tests::capture(&mut shell, "timeline__02-disk-conflict__1200x800");
    let texts = |shell: &mut Shell| {
        shell.read(|root| {
            root.pages
                .timeline
                .comparison
                .as_ref()
                .and_then(|kept| kept.texts.clone().ok())
        })
    };
    assert!(
        shell.bounds("Next difference").is_none()
            && texts(&mut shell).is_some_and(|(draft, disk)| {
                draft.contains("Rest at the old mill") && disk.contains("Rest by the river")
            }),
        "one change, in the shared comparison"
    );
    // The file changes again: the comparison follows it.
    let now = fs::read_to_string(&path).unwrap();
    fs::write(&path, now.replace("Rest by the river", "Rest by the ford")).unwrap();
    shell.settle();
    assert!(
        texts(&mut shell).is_some_and(|(_, disk)| disk.contains("Rest by the ford")),
        "the comparison reads the file again once it changed"
    );
}

/// T11.2: an event added with the buttons opens with its Title taking the keyboard; its rest
/// ruling changes with Undo; Remove has one Undo; a filter shows how many events show; Ctrl+S
/// saves what was typed.
#[test]
fn add_name_rule_remove_and_save() {
    let mut shell = Shell::new("timeline-events", Seed::Campaign);
    shell.click("Timeline");
    shell.settle();
    assert_eq!(shell.read(|root| root.app.page), crate::Page::Timeline);
    crate::gui::pages::sessions::tests::capture(&mut shell, "timeline__01-empty__1200x800");
    first_day(&mut shell);
    let before = events(&mut shell).len();
    shell.click("Add Long rest");
    shell.settle();
    let now = events(&mut shell);
    assert_eq!(now.len(), before + 1);
    let rest = now.last().unwrap().clone();
    assert_eq!(rest.kind, Kind::LongRest);
    assert_eq!(
        selected(&mut shell),
        Some(rest.id.clone()),
        "the new event opens"
    );
    assert!(
        shell.bounds("Undo add Long rest").is_some(),
        "its result has its Undo"
    );
    // The Title has the keyboard.
    shell.type_text("Rest at the mill");
    shell.settle();
    let title = |shell: &mut Shell| {
        shell.read(|root| {
            root.app
                .timeline
                .events()
                .iter()
                .find(|e| e.id == rest.id)
                .map(|e| e.title.clone())
        })
    };
    assert_eq!(title(&mut shell).as_deref(), Some("Rest at the mill"));

    // The ruling and its Undo.
    let restores = |shell: &mut Shell| {
        shell.read(|root| {
            root.app
                .timeline
                .events()
                .iter()
                .find(|e| e.id == rest.id)
                .is_some_and(|e| e.restores)
        })
    };
    assert!(restores(&mut shell));
    shell.click("Mark not at full");
    shell.settle();
    assert!(!restores(&mut shell));
    // Its result is the list's, in the list's footer; the keyboard is in the open event's
    // column, a scope of its own: Ctrl+Z there presses no Undo of the list (`kit::undo_key`).
    shell.press("ctrl-z");
    assert!(!restores(&mut shell), "no Undo of the other pane");
    crate::gui::pages::sessions::tests::capture(
        &mut shell,
        "session-plan__33-timeline-rest-ruling-off__1200x800",
    );
    shell.click("Undo change to ruling");
    shell.settle();
    assert!(restores(&mut shell), "Undo puts the ruling back");

    // Remove and its Undo.
    shell.click("More actions for Rest at the mill");
    shell.settle();
    shell.click("Remove");
    shell.settle();
    assert!(title(&mut shell).is_none(), "the event is gone");
    assert_eq!(selected(&mut shell), None);
    shell.click("Undo remove Rest at the mill");
    shell.settle();
    assert_eq!(title(&mut shell).as_deref(), Some("Rest at the mill"));

    // The list's keys (`kit::Keys`): Down, Down and Enter open the second row's event, known by
    // its id. Shift+F10 opens that row's menu with its first item (Copy link) on the keyboard,
    // and Enter copies the row's link. A right-click on the first row opens the same menu there.
    // Delete removes the active row's event (the first), and the open one stays open; its Undo
    // puts it back.
    let rows = shell.update(|root, _, _| {
        let view = root.app.timeline_page.view(&root.app.timeline);
        let days = crate::timeline::day_numbers(root.app.timeline.events());
        view.rows
            .iter()
            .map(|&index| {
                let event = &root.app.timeline.events()[index];
                (
                    event.id.clone(),
                    crate::timeline::reference(event, days[index]),
                    event.label(days[index]),
                )
            })
            .collect::<Vec<_>>()
    });
    assert!(rows.len() >= 2, "two rows at least: {}", rows.len());
    shell.update(|root, window, cx| {
        root.app.timeline_page.select(None);
        let list = root.pages.timeline.list.focus_handle(cx);
        window.focus(&list, cx);
        cx.notify();
    });
    shell.settle();
    shell.press("down down enter");
    assert_eq!(
        selected(&mut shell),
        Some(rows[1].0.clone()),
        "Enter opened row 2"
    );
    shell.press("shift-f10");
    assert!(shell.bounds("Remove").is_some(), "the row’s menu is open");
    shell.press("enter");
    let clipboard = shell.update(|_, _, cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(
        clipboard,
        Some(rows[1].1.clone()),
        "Copy link had the keyboard"
    );
    assert!(
        shell.bounds("Remove").is_none(),
        "the choice closed the menu"
    );
    shell.right_click(&format!("id:timeline-row-{}", rows[0].0));
    assert!(
        shell.bounds("Remove").is_some(),
        "a right-click opens the row’s menu"
    );
    shell.press("escape");
    assert!(shell.bounds("Remove").is_none(), "Escape closed it");
    let first = rows[0].0.clone();
    let gone = move |shell: &mut Shell| {
        let first = first.clone();
        shell.read(move |root| root.app.timeline.events().iter().all(|e| e.id != first))
    };
    shell.update(|root, window, cx| {
        let list = root.pages.timeline.list.focus_handle(cx);
        window.focus(&list, cx);
    });
    shell.press("delete");
    assert!(gone(&mut shell), "Delete removed the active row’s event");
    assert_eq!(
        selected(&mut shell),
        Some(rows[1].0.clone()),
        "the open event stays open"
    );
    shell.click(&format!("Undo remove {}", rows[0].2));
    shell.settle();
    assert!(!gone(&mut shell), "its Undo puts it back");

    // A filter: the header says how many show.
    shell.click("Days");
    shell.settle();
    let shown =
        shell.update(|root, _, _| root.app.timeline_page.header_context(&root.app.timeline));
    assert!(shown.contains(" of "), "{shown}");
    shell.click("All");
    shell.settle();

    // Issue #513: under a modal (an open menu), Ctrl+S saves nothing.
    let path = shell.read(|root| root.app.timeline.path().map(|p| p.to_path_buf()));
    let path = path.expect("a Timeline file");
    let rest_id = rest.id.clone();
    shell.update(|root, _, cx| {
        if let Some(event) = root.app.timeline.event_mut(&rest_id) {
            event.title = "Rest at the old mill".to_owned();
        }
        root.app.timeline.touch();
        root.app.timeline_page.select(Some(rest_id.clone()));
        cx.notify();
    });
    shell.settle();
    shell.click("More actions for Rest at the old mill");
    shell.settle();
    assert!(
        shell.update(|root, window, cx| root.modal_open(window, cx)),
        "the menu is open"
    );
    shell.press("ctrl-s");
    shell.settle();
    let saved = fs::read_to_string(&path).unwrap_or_default();
    assert!(
        !saved.contains("Rest at the old mill"),
        "under a modal, Ctrl+S saves nothing: {saved}"
    );
    shell.press("escape");
    shell.settle();
    // Issue #1155: while its words wait for the save, the event's row and its title show the
    // mark, from one answer (`Book::event_unsaved`); no other event's row has it. Ctrl+S
    // clears both.
    let marked = |shell: &mut Shell| {
        let row = shell
            .bounds(&format!("id:timeline-row-{rest_id}"))
            .expect("the event's row");
        crate::gui::kit::probe::find_all("Unsaved")
            .iter()
            .any(|mark| row.contains(&mark.center()))
    };
    let title = |shell: &mut Shell| {
        shell
            .bounds(&format!("id:timeline-event-{rest_id}-unsaved"))
            .is_some()
    };
    assert!(marked(&mut shell), "the row has the mark");
    assert!(title(&mut shell), "the title has the mark");
    assert_eq!(
        crate::gui::kit::probe::find_all("Unsaved").len(),
        2,
        "only the edited event's row and title have the mark"
    );

    // Ctrl+S saves now.
    shell.press("ctrl-s");
    shell.settle();
    let saved = fs::read_to_string(&path).unwrap_or_default();
    assert!(saved.contains("Rest at the old mill"), "{saved}");
    assert!(
        !marked(&mut shell) && !title(&mut shell),
        "the save clears the row's mark and the title's"
    );

    // The open event's column (`timeline_detail_panel`): a drag of its edge moves it, the width is
    // kept for the next start, and Home on its splitter gives the natural width back.
    let splitter = "Resize timeline details column";
    let kept = |shell: &mut Shell| {
        shell.read(|root| {
            root.remembered
                .as_ref()
                .and_then(|state| state.column_widths.get("timeline_detail_panel").copied())
        })
    };
    let edge = shell.bounds(splitter).expect("the open event’s splitter");
    let natural = edge.center().x;
    shell.drag(edge.center(), point(natural - px(60.0), edge.center().y));
    let dragged = kept(&mut shell).expect("the dragged width is kept");
    let mut shell = shell.reopen("timeline-events");
    assert_eq!(
        kept(&mut shell),
        Some(dragged),
        "a new start reads the kept width"
    );
    shell.click("Timeline");
    shell.update(|root, _, cx| {
        root.app.timeline_page.select(Some(rest_id.clone()));
        cx.notify();
    });
    shell.settle();
    let edge = shell.bounds(splitter).expect("the open event’s splitter");
    assert!(
        (f32::from(natural - edge.center().x) - 60.0).abs() <= 1.0,
        "after a new start the column has the dragged width: its edge at {:?}, natural {natural:?}",
        edge.center().x
    );
    shell.click_at(edge.center());
    shell.press("home");
    assert_eq!(kept(&mut shell), None, "Home forgets the kept width");
    let edge = shell.bounds(splitter).expect("the open event’s splitter");
    assert_eq!(
        edge.center().x,
        natural,
        "Home gives the natural width back"
    );
}

/// The open event at the smallest window: two columns still fit beside the rail.
#[test]
fn an_open_event_at_the_smallest_window() {
    let mut shell = Shell::with_size("timeline-small", Seed::Campaign, size(px(960.0), px(640.0)));
    shell.click("Timeline");
    shell.settle();
    first_day(&mut shell);
    shell.click("Add Long rest");
    shell.settle();
    crate::gui::pages::sessions::tests::capture(
        &mut shell,
        "session-notes__18-timeline-event__960x640",
    );
    // A row's menu at the narrowest window: under its row, inside the list's column.
    let open = shell
        .read(|root| root.app.timeline_page.selected.clone())
        .expect("the new event is open");
    shell.right_click(&format!("id:timeline-row-{open}"));
    assert!(shell.bounds("Remove").is_some(), "the row’s menu is open");
    crate::gui::pages::sessions::tests::capture(&mut shell, "timeline__row-menu__960x640");
}

/// F9: a journey's encounter checks on Timeline: `Roll for encounters` from its menu, a table,
/// How long on Enter, a roll and its result with Undo, and `Clear`.
#[test]
fn a_journeys_checks() {
    let mut shell = Shell::new("timeline-checks", Seed::Campaign);
    shell.update(|root, _, _| {
        let campaign = root.app.campaigns.active_campaign().unwrap();
        fs::write(campaign.path.join("Road.md"), ROAD).unwrap();
        root.app.lookup.refresh();
    });
    crate::gui::pages::trackers::tests::read_content_again(&mut shell);
    assert!(
        shell.read(|root| root
            .app
            .lookup
            .index()
            .is_some_and(|index| !index.loot_sources().tables.is_empty())),
        "the road's table is read"
    );
    // The journey is the session's, added in its plan after a Day, then opened on Timeline.
    shell.click("Session");
    shell.click("New session");
    shell.type_text("The Crossing");
    shell.click("Create session");
    shell.click("id:plan-add-more-button");
    shell.click("Day");
    shell.click("id:plan-add-more-button");
    shell.click("Travel");
    let journey = events(&mut shell).last().unwrap().id.clone();
    shell.click("Timeline");
    shell.update(|root, _, cx| {
        root.app.timeline_page.select(Some(journey.clone()));
        cx.notify();
    });
    shell.settle();
    shell.click("More actions for Travel");
    shell.settle();
    shell.click("Roll for encounters");
    shell.settle();
    let event = |shell: &mut Shell| {
        shell.read(|root| {
            root.app
                .timeline
                .events()
                .iter()
                .find(|e| e.id == journey)
                .cloned()
                .unwrap()
        })
    };
    assert!(event(&mut shell).checks_table.is_some(), "the block shows");
    assert!(
        shell.bounds("Undo checks").is_some(),
        "its result has its Undo"
    );
    // Several tables: the DM chooses one.
    if event(&mut shell).checks_table.as_deref() == Some("") {
        shell.click(&format!("id:timeline-checks-{journey}-table-button"));
        shell.settle();
        shell.click("On the road");
        shell.settle();
    }
    assert_eq!(event(&mut shell).checks_table.as_deref(), Some("road"));
    // How long has the keyboard; the journey takes it on Enter.
    shell.type_text("1 day");
    shell.press("enter");
    shell.settle();
    assert_eq!(event(&mut shell).duration, "1 day");
    shell.click(&format!("id:timeline-checks-{journey}-roll-0"));
    shell.settle();
    assert_eq!(event(&mut shell).checks.len(), 1, "one check rolled");
    assert!(shell.bounds("Undo roll 1 travel check").is_some());
    // The block is its Undo's scope: Ctrl+Z with the keyboard on Roll presses it.
    shell.press("ctrl-z");
    assert!(event(&mut shell).checks.is_empty(), "Ctrl+Z: Undo roll");
    shell.click(&format!("id:timeline-checks-{journey}-roll-0"));
    shell.settle();
    assert_eq!(event(&mut shell).checks.len(), 1, "one check rolled");
    crate::gui::pages::sessions::tests::capture(
        &mut shell,
        "travel-checks__07-travel-checks-timeline__1200x800",
    );
    let label = event(&mut shell).checks[0].label.clone();
    shell.click(&format!("id:timeline-checks-{journey}-clear-{label}"));
    shell.settle();
    assert!(
        event(&mut shell).checks.is_empty(),
        "Clear takes the result"
    );
}

/// The Add strip keeps Fight and Long rest on its line; when the line has no room for every
/// kind, the rarer ones share `More Add actions`.
#[test]
fn the_add_strip_shares_more_when_short() {
    let mut wide = Shell::new("timeline-add-strip", Seed::Campaign);
    wide.click("Timeline");
    assert!(wide.bounds("Add Day").is_some(), "every kind fits at 1200");
    assert!(wide.bounds("More Add actions").is_none());
    let mut shell = Shell::with_size(
        "timeline-add-strip",
        Seed::Campaign,
        size(px(960.0), px(640.0)),
    );
    shell.click("Timeline");
    shell.press("ctrl-k");
    assert!(
        shell.read(|root| root.app.lookup.open),
        "Lookup beside the page"
    );
    for kept in ["Add Fight event", "Add Long rest"] {
        assert!(shell.bounds(kept).is_some(), "{kept} stays on the line");
    }
    assert!(shell.bounds("Add Day").is_none(), "Day goes to More");
    shell.click("More Add actions");
    crate::gui::pages::sessions::tests::capture(
        &mut shell,
        "timeline-add-strip__01-more-add-actions__960x640",
    );
    let before = events(&mut shell).len();
    shell.click("Day");
    let now = events(&mut shell);
    assert_eq!(now.len(), before + 1);
    assert_eq!(now.last().unwrap().kind, Kind::Day, "More adds its kind");
}

/// Round 29 G142: after a roll, the check's result and its offers scroll least into view.
#[test]
fn a_rolled_checks_result_comes_into_view() {
    let mut shell = Shell::with_size(
        "timeline-checks-reveal",
        Seed::Campaign,
        size(px(1200.0), px(520.0)),
    );
    shell.update(|root, _, _| {
        let campaign = root.app.campaigns.active_campaign().unwrap();
        fs::write(campaign.path.join("Road.md"), ROAD).unwrap();
        root.app.lookup.refresh();
    });
    crate::gui::pages::trackers::tests::read_content_again(&mut shell);
    shell.click("Timeline");
    first_day(&mut shell);
    shell.click("Add Travel");
    let journey = events(&mut shell).last().unwrap().id.clone();
    shell.click("More actions for Travel");
    shell.click("Roll for encounters");
    let table = shell.read(|root| {
        root.app
            .timeline
            .events()
            .iter()
            .find(|e| e.id == journey)
            .and_then(|e| e.checks_table.clone())
    });
    if table.as_deref() == Some("") {
        shell.click(&format!("id:timeline-checks-{journey}-table-button"));
        shell.click("On the road");
    }
    shell.type_text("6 days");
    shell.press("enter");
    // The last day's roll, made as its Roll makes it, while its line is below the form's room.
    let last = 5 * 24;
    let clear_of = |shell: &mut Shell| {
        let label = shell.read(|root| {
            root.app
                .timeline
                .events()
                .iter()
                .find(|e| e.id == journey)
                .and_then(|e| e.checks.first().map(|check| check.label.clone()))
        });
        label.and_then(|label| shell.bounds(&format!("id:timeline-checks-{journey}-clear-{label}")))
    };
    shell.update(|root, _, cx| {
        let acts = crate::timeline::page::DetailActs {
            checks: Some(crate::timeline::checks::Act::Roll(vec![last])),
            ..Default::default()
        };
        super::detail::apply(root, &journey, acts, cx);
    });
    let clear = clear_of(&mut shell).expect("the result's Clear is drawn");
    let window = shell.size();
    assert!(
        clear.top() >= px(0.0) && clear.bottom() <= window.height,
        "the result is in view: {clear:?} in {window:?}"
    );
    crate::gui::pages::sessions::tests::capture(
        &mut shell,
        "timeline-checks-reveal__01-result-in-view__1200x520",
    );
}

/// Review of #817: in a window so short that the title line would leave the form no room, the
/// title line scrolls with the form; with room, it stays above it.
#[test]
fn the_title_line_scrolls_with_the_form_when_room_is_short() {
    for (height, scrolls) in [(800.0, false), (270.0, true)] {
        let mut shell = Shell::with_size(
            "timeline-short",
            Seed::Campaign,
            size(px(1200.0), px(height)),
        );
        shell.click("Timeline");
        first_day(&mut shell);
        shell.click("Add Long rest");
        let title = |shell: &mut Shell| shell.bounds("Title").expect("the Title field").top();
        let before = title(&mut shell);
        shell.update(|root, _, cx| {
            root.pages
                .timeline
                .form
                .set_offset(gpui::point(px(0.0), px(-40.0)));
            cx.notify();
        });
        let after = title(&mut shell);
        assert_eq!(
            after < before,
            scrolls,
            "at {height}: the Title moved from {before:?} to {after:?}"
        );
        if scrolls {
            crate::gui::pages::sessions::tests::capture(
                &mut shell,
                "timeline-short__01-title-line-scrolls__1200x270",
            );
        }
    }
}

/// Round 26 FG4: a row whose length the clock cannot count says why on hover.
#[test]
fn an_uncounted_length_says_why_on_hover() {
    let mut shell = Shell::new("timeline-uncounted", Seed::Campaign);
    shell.click("Timeline");
    first_day(&mut shell);
    shell.click("Add Travel");
    let journey = events(&mut shell).last().unwrap().id.clone();
    shell.update(|root, _, cx| {
        if let Some(event) = root.app.timeline.event_mut(&journey) {
            event.duration = "a while".to_owned();
        }
        root.app.timeline.touch();
        root.app.timeline_page.select(None);
        cx.notify();
    });
    let row = shell
        .bounds(&format!("id:timeline-row-{journey}"))
        .expect("the journey's row");
    shell.update(|_, window, cx| {
        window.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position: row.center(),
                pressed_button: None,
                modifiers: gpui::Modifiers::default(),
            }),
            cx,
        );
    });
    // Before the hover delay the row shows no tooltip; after it, its words are drawn over the
    // page, so the picture changes.
    let before = shell.capture("timeline-uncounted__00-row-hover-before-tip__1200x800");
    shell.wait(std::time::Duration::from_secs(1));
    let after = crate::gui::pages::sessions::tests::capture(
        &mut shell,
        "timeline-uncounted__01-row-hover__1200x800",
    );
    let pixels = |path: &std::path::Path| image::open(path).expect("the capture").to_rgba8();
    assert_ne!(
        pixels(&before),
        pixels(&after),
        "the uncounted length says why on hover"
    );
}

/// M0556: a long Timeline opens at its last event, whole in view, with its first out of view.
/// M0559, M0560: an event opened again, after another, opens its form at its top.
#[test]
fn a_long_timeline_opens_at_its_end_and_a_form_at_its_top() {
    let mut shell = Shell::with_size("timeline-long", Seed::Campaign, size(px(1200.0), px(640.0)));
    let ids: Vec<String> = shell.update(|root, _, _| {
        let book = &mut root.app.timeline;
        (0..60)
            .map(|at| {
                let id = book.add(Kind::Event, None);
                book.event_mut(&id).unwrap().title = format!("Stop {at:02}");
                id
            })
            .collect()
    });
    shell.click("Timeline");
    shell.settle();
    let window = shell.size();
    let row = |shell: &mut Shell, at: usize| shell.bounds(&format!("id:timeline-row-{}", ids[at]));
    let last = row(&mut shell, 59).expect("the last event is drawn");
    let before = row(&mut shell, 58).expect("the event before it is drawn");
    assert!(
        last.top() >= before.bottom() && last.bottom() <= window.height,
        "the last event {last:?} is whole in the {window:?} window"
    );
    assert!(
        row(&mut shell, 0).is_none_or(|first| first.bottom() <= px(0.0)),
        "the list moved: the first event is out of view"
    );
    // The form of Stop 57, scrolled; then Stop 56; then Stop 57 again opens at its top.
    let open = |shell: &mut Shell, at: usize| {
        shell.click(&format!("id:timeline-row-{}", ids[at]));
        shell.settle();
        assert_eq!(selected(shell).as_deref(), Some(ids[at].as_str()));
    };
    let form = |shell: &mut Shell| shell.read(|root| root.pages.timeline.form.offset().y);
    open(&mut shell, 57);
    shell.update(|root, _, cx| {
        root.pages
            .timeline
            .form
            .set_offset(gpui::point(px(0.0), px(-40.0)));
        cx.notify();
    });
    shell.settle();
    assert!(form(&mut shell) < px(0.0), "the form scrolled");
    open(&mut shell, 56);
    open(&mut shell, 57);
    assert_eq!(
        form(&mut shell),
        px(0.0),
        "opened again, the form is at its top"
    );
    // Review of #817 (`m-p0-search-keeps-form`): a search that hides the open event's row
    // changes the list only; its form keeps its place. #967: the field is one height with and
    // without the keyboard (the kit's frame keeps the focus edge's room), so focus moves nothing
    // on the page; and its placeholder is faint.
    shell.update(|root, _, cx| {
        root.pages
            .timeline
            .form
            .set_offset(gpui::point(px(0.0), px(-40.0)));
        cx.notify();
    });
    let placeholder = shell.update(|_, _, cx| {
        use gpui_component::ActiveTheme;
        cx.theme().muted_foreground
    });
    assert_eq!(
        placeholder,
        crate::gui::theme::colors().faint,
        "a field's placeholder is faint"
    );
    let kind = shell.bounds("Kind of event").expect("the form’s Kind");
    // A target lies inside its element's edge: the frame is the target and the hairline edge
    // around it (the focus edge is drawn over it).
    use crate::gui::theme::{CONTROL_HEIGHT, HAIRLINE_WIDTH};
    let field = shell
        .bounds("Search the timeline")
        .expect("the search field")
        .dilate(HAIRLINE_WIDTH);
    assert_eq!(
        field.size.height, CONTROL_HEIGHT,
        "the search field is one control high, a button's height"
    );
    shell.capture("timeline-long__01-search-at-rest__1200x640");
    shell.click("Search the timeline");
    shell.capture("timeline-long__02-search-focused__1200x640");
    assert_eq!(
        shell
            .bounds("Search the timeline")
            .map(|focused| focused.dilate(HAIRLINE_WIDTH)),
        Some(field),
        "the focused search field keeps its frame"
    );
    assert_eq!(
        shell.bounds("Kind of event"),
        Some(kind),
        "focus on the search moves nothing on the page"
    );
    shell.type_text("Stop 1");
    assert_eq!(
        shell.read(|root| root.app.timeline_page.search.clone()),
        "Stop 1"
    );
    assert!(
        row(&mut shell, 57).is_none() && row(&mut shell, 15).is_some(),
        "the search hides the open event’s row"
    );
    assert_eq!(
        shell.bounds("Kind of event"),
        Some(kind),
        "m-p0-search-keeps-form: the form keeps its place"
    );
    // Place after is a picker over the other events. Two events of one name are two rows, told
    // apart by their places in story order; Down, then Enter, picks the second by its id.
    shell.update(|root, _, cx| {
        for at in [3, 40] {
            root.app.timeline.event_mut(&ids[at]).unwrap().title = "Watch change".to_owned();
        }
        cx.notify();
    });
    let search = "Find an event";
    shell.click("Place this event after");
    assert!(
        shell.bounds(search).is_some(),
        "Place after opens its search"
    );
    shell.type_text("watch");
    assert!(
        shell.bounds("Watch change · Event 4").is_some()
            && shell.bounds("Watch change · Event 41").is_some(),
        "two events of one name are two rows, told apart by their places"
    );
    shell.press("down");
    let story = |shell: &mut Shell| -> Vec<String> {
        events(shell).into_iter().map(|event| event.id).collect()
    };
    let unmoved = story(&mut shell);
    shell.press("enter");
    let order = story(&mut shell);
    let at = |id: &String| {
        order
            .iter()
            .position(|known| known == id)
            .unwrap_or_else(|| panic!("{id} is in the timeline"))
    };
    assert_eq!(
        at(&ids[57]),
        at(&ids[40]) + 1,
        "Stop 57 now comes after the second Watch change"
    );
    // Issue #1153: Place after leaves its result with Undo (`Book::reorder_back`). A word edit
    // of an unrelated event B keeps it; its Undo puts the story order back, and B's words stay.
    assert!(
        shell.bounds("Undo move Stop 57").is_some(),
        "the move's result has its Undo"
    );
    shell.update(|root, _, cx| {
        root.app.timeline.edit_event(&ids[10], |event| {
            event.notes = "The bell rings twice.".to_owned()
        });
        cx.notify();
    });
    shell.click("Undo move Stop 57");
    assert_eq!(story(&mut shell), unmoved, "Undo puts the story order back");
    assert_eq!(
        events(&mut shell)
            .into_iter()
            .find(|event| event.id == ids[10])
            .map(|event| event.notes),
        Some("The bell rings twice.".to_owned()),
        "the other event's words stay"
    );
    assert!(
        shell.bounds("Undo move Stop 57").is_none(),
        "the Undo is used"
    );
    // A move of another event changes the order the first move left: that Undo ends, and the
    // newer move's Undo puts back only its own move.
    let moved = shell.update(|root, _, cx| {
        let book = &mut root.app.timeline;
        book.place_with_undo(&ids[57], &crate::timeline::Place::After(ids[40].clone()))
            .expect("a move");
        let moved = book.story_order().to_vec();
        book.place_with_undo(&ids[12], &crate::timeline::Place::Start)
            .expect("a move");
        cx.notify();
        moved
    });
    assert!(
        shell.bounds("Undo move Stop 57").is_none() && shell.bounds("Undo move Stop 12").is_some(),
        "the newer move of another event ends the older move's Undo"
    );
    shell.click("Undo move Stop 12");
    assert_eq!(story(&mut shell), moved, "only the newer move goes back");
    // Escape gives the keyboard back to the trigger: Enter opens it again.
    shell.click("Place this event after");
    shell.press("escape");
    assert!(shell.bounds(search).is_none(), "Escape closed it");
    shell.press("enter");
    assert!(
        shell.bounds(search).is_some(),
        "Enter on its trigger opened it"
    );
    shell.press("escape");
    // The cost of a letter typed in the open event's notes, an open, a redraw, an arrow and a
    // search of a common letter does not grow with the events: 5,000, then 10,000. The list is
    // made once for each change of the book's events, and an edit of the open event's form
    // makes its one entry again; a search of one run reads the index and tests no name.
    // Issue #1152: a letter typed in the notes, with the list's search empty or in force,
    // and a redraw walk no event: the book's shape (days, starts, places, sessions) stays
    // through a word edit, and the list re-tests the one edited event.
    // Review of PR 1184: a letter under a search that holds most events copies no row and
    // makes no row index; a letter in a journey's title changes its one fight's road day and
    // walks no other event; a letter in a recorded fight's notes reads no carry again.
    use crate::timeline::choices::{LABELS_MADE, ROWS_GIVEN, SEARCHES};
    use splat_content::matching::NAMES_TESTED;
    let count = || {
        [
            LABELS_MADE.with(std::cell::Cell::get),
            NAMES_TESTED.with(std::cell::Cell::get),
            ROWS_GIVEN.with(std::cell::Cell::get),
            SEARCHES.with(std::cell::Cell::get),
            crate::encounters::ledger_rows_walked(),
            crate::timeline::page::ROWS_COPIED.with(std::cell::Cell::get),
            crate::gui::kit::key_list::ROWS_INDEXED.with(std::cell::Cell::get),
        ]
    };
    let cost = |shell: &mut Shell, act: &dyn Fn(&mut Shell)| {
        let before = count();
        act(shell);
        let after = count();
        std::array::from_fn::<usize, 7, _>(|at| after[at] - before[at])
    };
    // A journey with one fight played in it, and a recorded fight of the session being played.
    shell.click("Session");
    shell.update(|root, _, _| root.app.encounters.wait_for_load());
    shell.settle();
    shell.click("New session");
    shell.type_text("Scale Night");
    shell.click("Create session");
    shell.click("Timeline");
    let (road, in_road, recorded) = shell.update(|root, _, _| {
        let session = root.app.sessions.current();
        assert!(session.is_some(), "a session is being played");
        let book = &mut root.app.timeline;
        let road = book.add(Kind::Travel, None);
        let in_road = book.add(Kind::Encounter, None);
        let recorded = book.add(Kind::Encounter, session);
        for event in book.events_mut() {
            if event.id == road {
                event.title = "Road".to_owned();
            } else if event.id == in_road {
                event.within = Some(crate::timeline::Within {
                    journey: road.clone(),
                    at: 0,
                });
            } else if event.id == recorded {
                event.run = Some(uuid::Uuid::from_u128(1184));
            }
        }
        book.touch();
        (road, in_road, recorded)
    });
    let open = |shell: &mut Shell, id: &str, title: bool| {
        let id = id.to_owned();
        shell.update(move |root, _, cx| {
            root.app.timeline_page.select(Some(id));
            root.app.timeline_page.focus_title = title;
            cx.notify();
        });
        shell.settle();
    };
    let mut costs = Vec::new();
    for size in [5_000, 10_000] {
        // One batch of events, then one touch: `add` touches for each event.
        shell.update(move |root, _, cx| {
            let book = &mut root.app.timeline;
            let from = book.events().len();
            book.events_mut().extend(
                (from..size).map(|at| {
                    crate::timeline::Event::new(format!("t-scale{at}"), Kind::Event, None)
                }),
            );
            book.touch();
            // The list's search starts empty: its own step below sets one.
            root.app.timeline_page.search.clear();
            cx.notify();
        });
        open(&mut shell, &ids[57], false);
        shell.click("Notes on this event");
        let typed = cost(&mut shell, &|shell| shell.type_text("s"));
        let opened = cost(&mut shell, &|shell| shell.click("Place this event after"));
        let redraw = cost(&mut shell, &|shell| shell.update(|_, _, cx| cx.notify()));
        let key = cost(&mut shell, &|shell| shell.press("down"));
        let search = cost(&mut shell, &|shell| shell.type_text("s"));
        shell.press("escape");
        // The list's search in force: the next letter in the notes re-tests the one event.
        shell.update(|root, _, cx| {
            root.app.timeline_page.search = "stop".to_owned();
            cx.notify();
        });
        shell.settle();
        shell.click("Notes on this event");
        let searching = cost(&mut shell, &|shell| shell.type_text("s"));
        let quiet = cost(&mut shell, &|shell| {
            shell.frame_cost(2);
        });
        // A search that holds every added event (their kind's word).
        shell.update(|root, _, cx| {
            root.app.timeline_page.search = "event".to_owned();
            cx.notify();
        });
        shell.settle();
        shell.click("Notes on this event");
        let broad = cost(&mut shell, &|shell| shell.type_text("s"));
        shell.update(|root, _, cx| {
            root.app.timeline_page.search.clear();
            cx.notify();
        });
        // A letter in the journey's title.
        open(&mut shell, &road, true);
        let journey = cost(&mut shell, &|shell| shell.type_text("s"));
        let (title, day) = shell.update(|root, _, _| {
            let _ = root.app.timeline_page.view(&root.app.timeline);
            let book = &root.app.timeline;
            let title = book.events()[book.position(&road).expect("the journey")]
                .title
                .clone();
            let day = root.app.timeline_page.road(&in_road).map(str::to_owned);
            (title, day)
        });
        assert_eq!(
            day,
            Some(format!("Day 1 of {title}")),
            "the fight's road day names the journey's new title"
        );
        // A letter in the recorded fight's notes.
        open(&mut shell, &recorded, false);
        shell.click("Notes on this event");
        let fight = cost(&mut shell, &|shell| shell.type_text("s"));
        costs.push([
            typed, opened, redraw, key, search, searching, quiet, broad, journey, fight,
        ]);
    }
    let [
        typed,
        opened,
        redraw,
        key,
        search,
        searching,
        quiet,
        broad,
        journey,
        fight,
    ] = costs[0];
    assert_eq!(
        typed,
        [1, 0, 0, 0, 0, 0, 0],
        "a letter in the notes makes the event's one label and walks no event: {costs:?}"
    );
    assert_eq!(
        [
            opened[0], opened[1], opened[4], redraw[0], redraw[1], redraw[3], redraw[4], key[0],
            key[1], key[3], key[4]
        ],
        [0; 11],
        "an open, a redraw and an arrow make no label, test no name and walk no event, and a \
         redraw and an arrow search nothing: {costs:?}"
    );
    assert!(
        redraw[2] > 0 && redraw[2] <= 6 * (crate::gui::kit::picker::PAGE + 1),
        "a redraw asks only for the rows in view: {costs:?}"
    );
    assert_eq!(
        [search[0], search[1], search[3], search[4]],
        [0, 0, 1, 0],
        "a search of a common letter reads the index and tests no name: {costs:?}"
    );
    assert_eq!(
        searching[4], 1,
        "under the list's search, a letter in the notes compares its one event's words: {costs:?}"
    );
    assert_eq!(quiet[4], 0, "a quiet frame walks no event: {costs:?}");
    assert_eq!(
        [broad[4], broad[5], broad[6]],
        [1, 0, 0],
        "under a search that holds most events, a letter compares one event, copies no row \
         and makes no row index: {costs:?}"
    );
    assert_eq!(
        journey[4], 1,
        "a letter in a journey's title walks its one fight: {costs:?}"
    );
    assert_eq!(
        fight[4], 0,
        "a letter in a recorded fight's notes reads no carry again: {costs:?}"
    );
    assert_eq!(
        costs[0], costs[1],
        "a typed letter, an open, a redraw, a key, a search, a letter under the list's search, \
         a quiet frame, a letter under a broad search, in a journey's title and in a recorded \
         fight's notes cost as much at 10,000 events as at 5,000 ([labels made, names tested, \
         rows given, searches, events walked, rows copied, rows indexed]): {costs:?}"
    );
    // With the Notes panel's note editor drawn beside the page and its link picker closed, a
    // letter typed in the event's notes makes no events' name index (`LinkSource::prepare`).
    let given = || crate::gui::links::SOURCES_GIVEN.with(std::cell::Cell::get);
    let names_made = || crate::timeline::EVENT_NAMES_MADE.with(std::cell::Cell::get);
    shell.update(|root, _, _| {
        root.app.sessions.gv_start_new_session();
        root.app.sessions.gv_form_create();
    });
    shell.settle();
    shell.click("Timeline");
    shell.settle();
    let (given_before, names_before) = (given(), names_made());
    shell.press("ctrl-j");
    assert!(
        shell.read(|root| root.app.sessions.notes_open
            && matches!(
                root.app.sessions.gv_panel(),
                crate::sessions::page::gpui_facade::PanelState::Note { .. }
            )),
        "the Notes panel opened on a session's note"
    );
    shell.click("Notes on this event");
    shell.type_text("s");
    shell.update(|_, _, cx| cx.notify());
    assert!(
        given() > given_before + 1,
        "the Notes panel's note editor was drawn: {given_before} then {}",
        given()
    );
    assert_eq!(
        names_made(),
        names_before,
        "a closed link picker makes no events' index, with the Notes panel open"
    );
    // Each picker open, at the smallest window: its layer stays clear of the window's edge.
    let (mut shell, ids) = long_timeline("timeline-pickers", size(px(960.0), px(1080.0)));
    shell.click(&format!("id:timeline-row-{}", ids[57]));
    for (name, capture) in [
        ("Place this event after", "01-place-after"),
        ("Session of this event", "02-session-of-the-event"),
        ("Show one session", "03-show-one-session"),
        ("Session for new events", "04-session-for-new-events"),
    ] {
        shell.click(name);
        assert!(
            shell.bounds(&format!("{name} choices")).is_some(),
            "{name} opened"
        );
        shell.capture(&format!("timeline-pickers__{capture}__960x1080"));
        shell.press("escape");
    }
}

/// A Timeline of 60 events, `Stop 00` to `Stop 59`, in a `window` of its own, on its page.
fn long_timeline(name: &str, window: gpui::Size<gpui::Pixels>) -> (Shell, Vec<String>) {
    long_timeline_of(name, window, 60)
}

/// A Timeline of `count` events, `Stop 00` on.
fn long_timeline_of(
    name: &str,
    window: gpui::Size<gpui::Pixels>,
    count: usize,
) -> (Shell, Vec<String>) {
    let mut shell = Shell::with_size(name, Seed::Campaign, window);
    let ids: Vec<String> = shell.update(|root, _, _| {
        let book = &mut root.app.timeline;
        (0..count)
            .map(|at| {
                let id = book.add(Kind::Event, None);
                book.event_mut(&id).unwrap().title = format!("Stop {at:02}");
                id
            })
            .collect()
    });
    shell.click("Timeline");
    shell.settle();
    (shell, ids)
}

/// A key in the event list costs the rows on screen (`kit::Keys`), not the timeline's
/// length: the same keys visit as many rows at 5,000 events as at 10,000. The last event is
/// active; an event above it goes, so it moves to another row between draws; Ctrl+C then
/// reaches it, and finding it reads as many ids at 10,000 events as at 5,000.
#[test]
fn a_key_in_a_long_list_costs_the_rows_on_screen() {
    let visits = |count: usize| {
        let (mut shell, ids) = long_timeline_of(
            &format!("timeline-keys-{count}"),
            size(px(1200.0), px(800.0)),
            count,
        );
        shell.update(|root, window, cx| {
            let list = root.pages.timeline.list.focus_handle(cx);
            window.focus(&list, cx);
        });
        shell.press("down");
        crate::gui::kit::key_list::take_visits();
        shell.press("down pagedown end up home");
        let keys = crate::gui::kit::key_list::take_visits();
        shell.press("end");
        let last = shell.update(|root, _, _| {
            let view = root.app.timeline_page.view(&root.app.timeline);
            let index = *view.rows.last().expect("rows");
            root.app.timeline.events()[index].id.clone()
        });
        let first = ids[0].clone();
        shell.update(move |root, _, _| root.app.timeline.remove_linked(&first, 0));
        shell.settle();
        crate::gui::kit::key_list::take_visits();
        shell.press("ctrl-c");
        let found = crate::gui::kit::key_list::take_visits();
        let link = shell.update(move |root, _, _| {
            let events = root.app.timeline.events();
            let days = crate::timeline::day_numbers(events);
            let at = events
                .iter()
                .position(|event| event.id == last)
                .expect("the last event");
            crate::timeline::reference(&events[at], days[at])
        });
        let clipboard =
            shell.update(|_, _, cx| cx.read_from_clipboard().and_then(|item| item.text()));
        assert_eq!(clipboard, Some(link), "Ctrl+C reached the moved event");
        (keys, found)
    };
    let (small, large) = (visits(5_000), visits(10_000));
    assert!(small.0 > 0, "the keys drew rows");
    assert_eq!(small.0, large.0, "a key costs the rows on screen");
    assert_eq!(
        small.1, large.1,
        "finding the moved event reads as many ids at 10,000 events"
    );
}

/// Narrow (the open event takes the list's place). Review of #817 (`m-p0-back-keeps-list`): an
/// event opened from a row far down the list, then All events: the list is back at its place.
/// Review of #827 (`m-p0-short-detail-footer`): with the Add result and its Undo in the footer,
/// at every height of the sweep the header and the footer leave the form room, or the header
/// scrolls with the form: wheel steps over the form bring its Kind whole into view above the
/// footer.
#[test]
fn narrow_back_keeps_the_list_and_a_short_form_reaches_its_kind() {
    let (mut shell, ids) = long_timeline("timeline-narrow", size(px(600.0), px(600.0)));
    let row = |shell: &mut Shell, at: usize| shell.bounds(&format!("id:timeline-row-{}", ids[at]));
    let place = row(&mut shell, 55).expect("the row of Stop 55, in view");
    shell.click(&format!("id:timeline-row-{}", ids[55]));
    assert_eq!(selected(&mut shell).as_deref(), Some(ids[55].as_str()));
    assert!(
        row(&mut shell, 55).is_none(),
        "the form takes the list’s place"
    );
    shell.click("All events");
    assert_eq!(
        row(&mut shell, 55),
        Some(place),
        "m-p0-back-keeps-list: the list is back at its place"
    );
    for height in (260..=420).step_by(8) {
        let window = size(px(600.0), px(height as f32));
        let (mut shell, _) = long_timeline("timeline-narrow-short", window);
        shell.click("More Add actions");
        shell.click("Major event");
        let footer = shell
            .bounds("Undo add Major event")
            .unwrap_or_else(|| panic!("{window:?}: the footer holds the Add result"))
            .top();
        let kind = |shell: &mut Shell| shell.bounds("Kind of event").expect("the form’s Kind");
        let title = |shell: &mut Shell| shell.bounds("Title").expect("the Title field").bottom();
        let back = shell.bounds("All events").expect("All events").bottom();
        let whole = |shell: &mut Shell| {
            let rect = kind(shell);
            rect.top() >= title(shell).max(back) && rect.bottom() <= footer
        };
        let factor = shell.read(|root| root.app.touchpad_speed.factor());
        let mut steps = 0;
        while !whole(&mut shell) && steps < 80 {
            // Over the form's room, towards the Kind: under the back line when the header
            // scrolls with the form, under the Title when it stays.
            let top = if steps % 2 == 0 {
                back
            } else {
                title(&mut shell).max(back)
            };
            let at = gpui::point(window.width / 2.0, (top.min(footer) + footer) / 2.0);
            // 20 px steps: the app multiplies a touchpad's scroll by the DM's speed
            // (`gui::touchpad`), so the step is asked for over that factor.
            let step = px(20.0 / factor);
            let by = if kind(&mut shell).top() < title(&mut shell).max(back) {
                step
            } else {
                -step
            };
            shell.scroll(
                at,
                gpui::ScrollDelta::Pixels(gpui::point(px(0.0), by)),
                gpui::Modifiers::default(),
            );
            steps += 1;
        }
        let reached = kind(&mut shell);
        assert!(
            whole(&mut shell),
            "m-p0-short-detail-footer: at {window:?} the form’s Kind comes whole above the \
             footer at {footer:?}: {reached:?}"
        );
    }
}

/// An open fight's result on its Timeline row is a link back to its run. The link keeps its own
/// keys inside the key list: Tab from the row reaches it, and its Enter goes back to the run in
/// place of the row's Enter.
#[test]
fn an_open_fights_result_links_back_to_its_run() {
    let mut shell = Shell::new("timeline-open-fight", Seed::Campaign);
    crate::gui::pages::run::tests::open_saved(&mut shell, crate::fixtures::RUN);
    shell.update(|root, _, cx| root.show_page(crate::Page::Timeline, cx));
    shell.settle();
    let event = shell.read(|root| {
        let run = root.app.timeline_page.open_run.expect("the open run");
        root.app
            .timeline
            .events()
            .iter()
            .find(|event| event.run == Some(run))
            .map(|event| event.id.clone())
            .expect("the open fight's event")
    });
    let link = format!("id:timeline-run-{event}");
    assert!(shell.bounds(&link).is_some(), "the result is a link");
    shell.click(&format!("id:timeline-row-{event}"));
    shell.press("tab");
    shell.press("enter");
    assert_eq!(
        shell.read(|root| root.app.page),
        crate::Page::Run,
        "the link's Enter went back to the run"
    );
}
