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
use gpui::{px, size};

const TITLE: &str = "Ash on the Road";
const SMALL: (f32, f32) = (960.0, 640.0);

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

/// Where the Notes panel's window on `words` starts: its `What happened` heading.
fn window_start(words: &str) -> usize {
    words.find("## What happened").expect("the heading")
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
    shell.update_and_notify(|root| root.app.sessions.check_disk_now());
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
    assert_eq!(note_words(shell), words, "the disk check loaded the words");
}

/// The open note without the standard template's Secrets and clues section, saved, so the
/// note's end is where it was before that section: for tests that write at the note's end and
/// look at it at 1200 × 800.
fn without_secrets(shell: &mut Shell) {
    let words = note_words(shell);
    assert!(
        words.contains("## Secrets and clues\n\n"),
        "the standard template"
    );
    set_note(shell, &words.replace("## Secrets and clues\n\n", ""));
    shell.update_app(|app| app.sessions.flush());
}

/// The open note's words, as the DM's edit in the editor would leave them.
fn set_note(shell: &mut Shell, words: &str) {
    shell.update_and_notify(|root| root.app.sessions.gv_note_set(words));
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
fn session_notes_main_states() {
    let mut shell = Shell::new("session-notes", Seed::Campaign);
    shell.block_campaign_drafts();
    shell.click("Session");
    // Wait for the campaign's paused fight to be available in Encounters.
    expect_fights(&mut shell);
    shell.capture("session-notes__01-sessions-empty__1200x800");
    shell.click("New session");
    shell.capture("session-notes__02-session-form__1200x800");
    let heading = shell.text_bounds(|words| words == "New session").unwrap();
    assert!(heading.bottom() <= shell.expect_unclipped("Templates").bottom());
    let first_field = shell
        .text_bounds(|words| words == "Title (optional)")
        .unwrap();
    assert_eq!(
        heading.left(),
        first_field.left(),
        "new session fields align with their heading"
    );
    assert_eq!(
        shell
            .texts()
            .iter()
            .filter(|(word, _)| word == "New session")
            .count(),
        1
    );
    shell.type_text(TITLE);
    shell.click("Create session");
    assert_eq!(
        selected_label(&mut shell).as_deref(),
        Some("Session 1: Ash on the Road")
    );
    shell.capture("session-notes__04-session-write__1200x800");
    let words = note_words(&mut shell);
    shell.expect_unclipped("Source");
    shell.click("id:session-source");
    shell.expect_unclipped("Formatted");
    shell.capture("session-notes__05-empty-note-source__1200x800");
    assert!(
        shell.shows_text("## What happened") && shell.shows_text("## Open threads"),
        "Source shows Markdown beyond the active block: {:?}",
        shell.visible_words().collect::<Vec<_>>()
    );
    shell.click("id:session-source");
    assert_eq!(
        note_words(&mut shell),
        words,
        "the source switch writes nothing"
    );
    set_note(
        &mut shell,
        &format!("{words}\nThe road was covered in ash, and the wolves followed us.\n"),
    );
    // Processing of the session finishes while the DM writes.
    shell.update_and_notify(|root| root.app.sessions.simulate_job_finished());
    // The DM reads and dismisses the `is processed.` notice.
    shell.click("Dismiss this message");
    shell.expect_no_target("Dismiss this message", "Dismiss ends the notice");
    shell.capture("session-notes__06-session-written__1200x800");
    shell.click("id:session-source");
    shell.capture("session-notes__07-session-source__1200x800");
    // The note stays open while the DM uses the plan's Add strip.
    shell.click("Plan");
    shell.click("id:plan-add-fight-button");
    shell.expect_unclipped("Shrine of Cinders");
    shell.capture("session-notes__09-session-plan-fight-picker__1200x800");
    shell.press("escape");
    shell.click("id:plan-add-more-button");
    shell.expect_unclipped("Major event");
    assert!(
        shell.shows_text("Add to Timeline now"),
        "the menu names the immediate Timeline change"
    );
    shell.capture("session-notes__10-plan-more-add-actions__1200x800");
    shell.press("escape");
    shell.click_through(&["Rest", "Add long rest to Timeline"]);
    let rest = timeline_events(&mut shell).last().unwrap().clone();
    assert!(
        !rest.restores,
        "the historical record leaves starting HP alone"
    );
    let open = format!("id:plan-event-{}", rest.id);
    shell.click_through(&[&open, "Count for starting HP", &open]);
    assert!(timeline_events(&mut shell).last().unwrap().restores);
    shell.capture("session-notes__11-session-event-added__1200x800");
    // The DM's line, a line written in Obsidian, then a save. Save the note first.
    shell.click("id:session-source");
    shell.update_app(|app| app.sessions.flush());
    let words = note_words(&mut shell);
    set_note(
        &mut shell,
        &format!("{words}\nMy words during the conflict.\n"),
    );
    shell.update_and_notify(|root| {
        root.app.sessions.simulate_disk_change();
        root.app.sessions.flush();
    });
    assert!(shell.read_app(|app| {
        app.sessions
            .gv_draft_state()
            .is_some_and(crate::sessions::DraftState::is_conflict)
    }));
    assert!(
        shell.has_target("Add a scene"),
        "a conflict keeps the open plan in view"
    );
    let draft_area = shell.expect_unclipped("Note text");
    assert!(
        shell.expect_unclipped("Compare changes").top() >= draft_area.bottom(),
        "the comparison switch stays below the draft"
    );
    // The line above the change in both columns, the session still processed, and the party strip
    // after counting the recorded rest.
    let draft = note_words(&mut shell);
    assert!(
        draft.ends_with(
            "The road was covered in ash, and the wolves followed us.\n\nMy words during the conflict.\n"
        ),
        "the DM's line comes after the written one: {draft:?}"
    );
    assert!(
        shell.has_target("id:rail-recording")
            && shell
                .read_app(|app| app.sessions.recording_detail())
                .as_deref()
                == Some("Processed"),
        "the rail still says Processed"
    );
    assert_eq!(
        shell.read_app(|app| {
            let party = &app.party;
            party
                .glance_source(&party.glances(&Default::default()))
                .word
        }),
        "After the long rest",
        "the party strip keeps the explicit HP ruling"
    );
    shell.click("Show party");
    let member = shell.target_starting("Brannoch Vale · HP ");
    assert!(
        member.starts_with("Brannoch Vale · HP 62/62 · after the long rest"),
        "{member}"
    );
    assert_eq!(
        shell
            .read_app(|app| splat_party_page::tonight_words(&app.party))
            .as_deref(),
        Some("HP is full after the long rest.")
    );
    shell.expect_no_target("Session note comparison", "comparison opens on request");
    shell.expect_unclipped("Left panel view");
    shell.expect_unclipped("Rename session");
    shell.click("Compare changes");
    let before = shell.expect_unclipped("Session note comparison");
    shell.capture("session-notes__24-note-conflict__1200x800");
    // The title sits above the draft and stays clear of the note's state.
    let state = shell.expect_bounds("Note state", "the note's state");
    shell.screen_reader();
    let title = shell.expect_unclipped("Session picker value");
    assert_eq!(
        shell.accessible("ComboBox", "Session picker")["value"],
        "Session 1: Ash on the Road"
    );
    assert!(
        title.bottom() <= state.top(),
        "the title {title:?} runs into the note's state {state:?}"
    );
    let copy = shell.expect_unclipped("Copy my draft");
    let overwrite = shell.expect_unclipped("Overwrite with my draft");
    shell.click("Copy my draft");
    assert_eq!(shell.expect_unclipped("Copied"), copy);
    assert_eq!(shell.expect_unclipped("Copy my draft"), copy);
    assert_eq!(shell.expect_unclipped("Overwrite with my draft"), overwrite);
    assert_eq!(shell.clipboard_text().as_deref(), Some(draft.as_str()));
    assert!(shell.read_app(|app| app.sessions.gv_conflict()));
    let path = session_file(&mut shell);
    let outside = std::fs::read(&path).unwrap();
    shell.click("Note text");
    shell.press("ctrl-end");
    shell.type_text("Still writing.");
    shell.expect_no_target("Copied", "the clipboard holds an earlier draft");
    shell.expect_unclipped("Copy my draft");
    shell.press("ctrl-s");
    assert_eq!(
        before,
        shell.expect_unclipped("Session note comparison"),
        "typing keeps the comparison in place"
    );
    let stale = |words: &str| words.replace('\u{200a}', "") == "OUT OF DATE";
    assert!(shell.has_text(stale));
    shell.click("Refresh comparison");
    assert!(!shell.has_text(stale));
    shell.expect_unclipped("Session note comparison");
    shell.click("Hide comparison");
    shell.expect_no_target("Session note comparison", "the draft has the whole pane");
    let continued = note_words(&mut shell);
    assert_eq!(continued, format!("{draft}Still writing."));
    assert_eq!(std::fs::read(&path).unwrap(), outside);
    shell.click("Overwrite with my draft");
    assert!(!shell.read_app(|app| {
        app.sessions
            .gv_draft_state()
            .is_some_and(crate::sessions::DraftState::is_conflict)
    }));
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("Still writing.")
    );
    let undo = crate::design::outcome::UndoStep::of(
        crate::design::outcome::Verb::Overwrite,
        selected_label(&mut shell).unwrap(),
    );
    shell.click(&undo.label());
    shell.press("ctrl-s");
    assert_eq!(std::fs::read(&path).unwrap(), outside);
    assert_eq!(note_words(&mut shell), continued);
    assert!(shell.read_app(|app| app.sessions.gv_conflict()));
    shell.click("Overwrite with my draft");
    // Templates: the built-in one, a customized copy, a new one, and a deleted one.
    shell.click("Templates");
    shell.capture("session-notes__29-templates-built-in__1200x800");
    let title = "Session {{number}}: {{title}}";
    let built_in = shell.shows_text(title);
    shell.click("Customize");
    shell.capture("session-notes__30-templates-own__1200x800");
    let own_title = shell.shows_text(title);
    assert!(
        built_in && own_title,
        "draw the heading with literal placeholders before ({built_in}) and after Customize ({own_title})"
    );
    // The DM's copy is edited, and the edit is saved with it.
    shell.click("Template text");
    shell.press("ctrl-end");
    shell.type_text("Edited in the template.\n");
    // Ctrl+S saves the template now.
    shell.press("ctrl-s");
    let own = |shell: &mut Shell| {
        shell.read_app(|app| {
            app.sessions
                .gv_templates()
                .iter()
                .find(|template| template.name == "Standard session")
                .and_then(|template| template.path.clone())
        })
    };
    let saved = std::fs::read_to_string(own(&mut shell).expect("the DM's own template")).unwrap();
    assert!(
        saved.contains("Edited in the template."),
        "Ctrl+S saves the template: {saved:?}"
    );
    shell.type_in("New template", "Downtime");
    assert!(
        !shell.update(|root, window, cx| root.should_close(window, cx)),
        "the template name waits for Create"
    );
    assert!(shell.bounds("Keep editing").is_some() && shell.bounds("Save and close").is_none());
    shell.press("escape");
    assert_eq!(
        shell.read(|root| root.app.sessions.gv_new_template_name().map(str::to_owned)),
        Some("Downtime".to_owned())
    );
    shell.capture("session-notes__31-templates-new__1200x800");
    shell.click_through(&["Create template", "id:template-delete"]);
    shell.capture("session-notes__32-templates-deleted__1200x800");
    let text =
        std::fs::read_to_string(own(&mut shell).expect("the DM's own Standard session")).unwrap();
    assert!(
        text.contains("Edited in the template."),
        "the template edit is saved: {text:?}"
    );
}

/// The editor draws a note as Obsidian shows it (invented words): a callout and a folded one,
/// comments in a line and over blocks, a whole note's embed, a heading's embed, an embed that
/// names no note, a relative link and a link to a block. Captures at 960 × 1080 and
/// 1920 × 1080.
#[test]
fn read_draws_obsidian_constructs() {
    for (width, height) in [(960.0, 1080.0), (1920.0, 1080.0)] {
        let mut shell = Shell::sized("session-notes", Seed::Campaign, width, height);
        let folder = shell.campaign().path;
        std::fs::write(
            folder.join("Ferry Landing.md"),
            "# Ferry Landing\n\nAn iron gate on the north road. ^iron\n\n## Guards\n\nTwo guards stand watch at night.\n",
        )
        .unwrap();
        for name in ["A", "B"] {
            std::fs::write(
                folder.join(format!("Vault {name}.md")),
                format!("# Vault {name}\n\n> [!secret]- The code\n> Words of {name}.\n"),
            )
            .unwrap();
        }
        shell.reload_index(None);
        new_session_on_page(&mut shell, TITLE);
        let words = note_words(&mut shell).replace(
            "## What happened\n",
            "## What happened\n\n> [!warning] Bridge out\n> The north brdge fell in the storm.\n\n\
             > [!tip]- What the ferryman knows\n> He takes bribes.\n\n\
             The party paid the toll. %% The ferryman lies. %%\n\n\
             %%\nA plan the players must not see.\n%%\n\n\
             ![[Ferry Landing]]\n\n![[Ferry Landing#Guards]]\n\n![[Nowhere]]\n\n![[Gate]]\n\n\
             ![[Vault A]]\n\n\
             See [the landing](<Ferry Landing.md>) and [[Ferry Landing#^iron|the iron line]].\n",
        );
        set_note(&mut shell, &words);
        shell.press("ctrl-s");
        shell.expect_bounds("Note text", "the note opens in the editor");
        shell.expect_no_target("Read", "the same view reads and edits the note");
        shell.expect_bounds(
            "Ferry Landing · Guards",
            "the caption names the embedded section",
        );
        shell.capture(&format!("session-notes__obsidian-read__{width}x{height}"));
        assert!(
            shell.in_window(|window, _| window
                .painted_underlines()
                .iter()
                .any(|line| line.wavy.as_bool())),
            "the editor marks the misspelling in the callout"
        );
        // The folded callout opens and closes by its fold control; the note's words stay.
        let fold = "Callout: Tip \u{b7} What the ferryman knows";
        let bribes = |shell: &mut Shell| {
            shell
                .texts()
                .iter()
                .any(|(words, _)| words.contains("He takes bribes."))
        };
        assert!(!bribes(&mut shell), "a folded callout shows its title only");
        shell.click(fold);
        assert!(bribes(&mut shell), "its fold control opens it");
        shell.capture(&format!(
            "session-notes__obsidian-read-callout-open__{width}x{height}"
        ));
        shell.click(fold);
        assert!(!bribes(&mut shell), "and closes it");
        assert_eq!(note_words(&mut shell), words, "a fold writes nothing");
        // A fold opened in an embedded note is that note's: another note embedded in its place
        // starts as written.
        let drawn = |shell: &mut Shell, words: &str| {
            shell.texts().iter().any(|(text, _)| text.contains(words))
        };
        shell.click("Callout: Secret \u{b7} The code");
        assert!(drawn(&mut shell, "Words of A."), "the embed's fold opens");
        let words = words.replace("![[Vault A]]", "![[Vault B]]");
        set_note(&mut shell, &words);
        assert!(
            drawn(&mut shell, "Vault B") && !drawn(&mut shell, "Words of B."),
            "another note embedded in its place starts closed: {:?}",
            shell.texts()
        );
        // The campaign's own note shows, whole and by its heading, with its file's words;
        // `Gate` is a Library entry (a spell), so its embed stays a link to it. No comment's
        // words appear in the formatted note.
        let parts = shell.update(|root, _, _| {
            let index = root.app.lookup.index();
            super::with_plan(root, |sessions, _, _, plan| {
                sessions.gv_note_previews(index.as_deref(), plan, false, 0)
            })
            .flatten()
            .expect("the note previews")
        });
        use crate::sessions::page::gpui_facade::PreviewContent;
        let embeds: Vec<(&str, &str)> = parts
            .iter()
            .filter_map(|part| match &part.content {
                PreviewContent::Embed { label, words, .. } => {
                    Some((label.as_str(), words.as_str()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            embeds.iter().map(|(label, _)| *label).collect::<Vec<_>>(),
            ["Ferry Landing", "Ferry Landing", "Vault B"],
            "only the campaign's own notes are embedded"
        );
        let gate = words.find("![[Gate]]").unwrap();
        assert!(
            parts.iter().all(|part| !part.range.contains(&gate)),
            "a Library entry's embed stays a link"
        );
        shell.expect_bounds(
            Query::link("Gate"),
            "a Library entry stays a link to its reader",
        );
        let (whole, guards) = (embeds[0].1, embeds[1].1);
        assert!(
            whole.contains("An iron gate on the north road.")
                && whole.contains("Two guards stand watch at night."),
            "the whole note: {whole:?}"
        );
        assert!(
            guards.contains("Two guards stand watch at night.") && !guards.contains("iron gate"),
            "the heading's words only: {guards:?}"
        );
        assert!(
            drawn(&mut shell, "The party paid the toll.")
                && !drawn(&mut shell, "ferryman lies")
                && !drawn(&mut shell, "must not see"),
            "the note hides comments: {:?}",
            shell.texts()
        );
        // A heading at the end of a text part has an embed as its first child.
        let across = words
            .replace(
                "![[Ferry Landing]]",
                "### Crossing\n\n![[Ferry Landing]]\n\n#### Departure\n\nThe boat leaves at dusk.",
            )
            .replace(
                "See [the landing]",
                "Beyond the river.\n\n## At camp\n\nSee [the landing]",
            );
        set_note(&mut shell, &across);
        let gate = "An iron gate on the north road.";
        // Opening the vault's callout may already have scrolled the note.
        // Align the section with the view so both ends fit before folding.
        let editor = note_handle(&mut shell);
        let area = shell.inspect(|cx| editor.scroll(cx).bounds());
        let crossing =
            shell.expect_bounds("Section: Crossing", "the heading above the first embed");
        assert!(
            crossing.left() - area.left() < area.size.width / 2.,
            "the arrow stays beside the short heading"
        );
        let speed = shell.read_app(|app| app.touchpad_speed.factor());
        shell.scroll(
            area.center(),
            gpui::ScrollDelta::Pixels(gpui::point(px(0.), (area.top() - crossing.top()) / speed)),
            gpui::Modifiers::default(),
        );
        assert!(
            drawn(&mut shell, gate) && drawn(&mut shell, "Beyond the river."),
            "the open section shows its first embed and last paragraph: {:?}",
            shell.texts()
        );
        shell.click("Section: Crossing");
        shell.capture(&format!("session-notes__folded-embeds__{width}x{height}"));
        assert!(!drawn(&mut shell, gate), "the embed folds");
        assert!(
            !drawn(&mut shell, "Beyond the river."),
            "the paragraph after the embed folds"
        );
        assert!(
            drawn(&mut shell, "At camp"),
            "the next heading stays visible"
        );
        shell.click("Section: What happened");
        shell.capture(&format!("session-notes__folded-read__{width}x{height}"));
        shell.expect_no_target("Section: Crossing", "the parent hides the child heading");
        shell.press("ctrl-e");
        assert!(
            !painted(&mut shell, "Beyond the river."),
            "switching to source keeps the fold"
        );
        shell.inspect(|cx| editor.folds(cx)).read(|folds| {
            assert!(folds.is_folded(across.find("## What happened").unwrap()));
            assert!(folds.is_folded(across.find("### Crossing").unwrap()));
        });
        assert!(
            painted(&mut shell, "## At camp"),
            "the next section stays visible"
        );
        shell.press("ctrl-e");
        shell.click("Section: What happened");
        assert!(
            !drawn(&mut shell, gate) && drawn(&mut shell, "Crossing"),
            "the child stays folded"
        );
        shell.press("ctrl-f");
        shell.update(|_, _, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("iron gate".into()));
        });
        shell.press("ctrl-v");
        shell.capture(&format!("session-notes__found-in-fold__{width}x{height}"));
        assert!(
            drawn(&mut shell, gate) && drawn(&mut shell, "1 of 1"),
            "Find opens the embedded match: {:?}",
            shell.texts()
        );
        shell.press("escape");
        // Departure occupies a whole part between two embeds. Opening it from the outline
        // must reveal that part even while the heading is folded away.
        assert!(
            !drawn(&mut shell, gate),
            "Escape restores the fold over the embed"
        );
        shell.choose_menu("Left panel view", "Outline");
        assert!(!drawn(&mut shell, "The boat leaves at dusk."));
        shell.click("Departure");
        assert!(
            drawn(&mut shell, "The boat leaves at dusk."),
            "an outline jump opens the fold across the embed"
        );
        shell.capture(&format!(
            "session-notes__outline-across-embed__{width}x{height}"
        ));
        assert_eq!(
            note_words(&mut shell),
            across,
            "heading folds leave the note alone"
        );
        // Edit the host's reference, not the borrowed words. The heading
        // link has the same From label as the whole note above it.
        assert!(shell.shows_text("Read only"));
        let selected = |shell: &mut Shell, target: &str| {
            shell.in_window(|window, cx| {
                assert!(editor.is_source(cx) && editor.focused(window, cx));
                let start = across.find(&format!("![[{target}]]")).unwrap() + "![[".len();
                assert_eq!(editor.read(cx).selection, start..start + target.len());
            });
            assert_eq!(note_words(shell), across);
        };
        let heading = "Edit link to Ferry Landing#Guards";
        shell.expect_unclipped(heading);
        shell.click(heading);
        selected(&mut shell, "Ferry Landing#Guards");
        shell.capture(&format!("session-notes__edit-embed__{width}x{height}"));
        shell.press("ctrl-e");
        let missing = "Edit link to Nowhere";
        assert!(
            (0..40).any(|_| {
                use crate::gui::kit::probe;
                shell.press("tab");
                probe::focused().is_some_and(|(focus, _)| Some(focus) == probe::find(missing))
            }),
            "Tab reaches the broken embed's Edit link"
        );
        shell.expect_unclipped(missing);
        shell.press("enter");
        selected(&mut shell, "Nowhere");
        let file = folder.join("Ferry Landing.md");
        let before = std::fs::read(&file).unwrap();
        shell.insert_text("Ferry Landing");
        shell.press("ctrl-s");
        assert_eq!(
            note_words(&mut shell),
            across.replace("![[Nowhere]]", "![[Ferry Landing]]"),
        );
        assert_eq!(std::fs::read(file).unwrap(), before);
        shell.press("ctrl-z ctrl-e");
        assert_eq!(note_words(&mut shell), across);
        shell.in_window(|window, cx| {
            editor.set_caret(across.find("The boat leaves").unwrap(), window, cx);
        });
        // The embed's `From` link opens the note it showed, by its id, in Lookup.
        let from = crate::gui::kit::probe::unique_name(|name| {
            name.starts_with("id:session-note-") && name.ends_with("-document-from-45")
        })
        .expect("the embed's From link");
        shell.click(&from);
        let opened = shell.read_app(|app| match app.lookup.showing() {
            crate::lookup::panel_view::Showing::Entry(at) => app
                .lookup
                .index()
                .map(|index| index.items[at].entry.path.clone()),
            _ => None,
        });
        assert_eq!(
            opened.as_deref(),
            Some("Ferry Landing.md"),
            "the From link opens the embedded note"
        );
        // From Sessions/, only the parent path names the existing file.
        // A missing explicit sibling must not fall back to the campaign root.
        shell.click("Close Lookup");
        let relative =
            "See [the guards](../Ferry%20Landing.md#Guards) or [the dock](./Ferry%20Landing.md).";
        set_note(&mut shell, relative);
        let focus = |shell: &mut Shell, at| {
            shell.in_window(|window, cx| {
                editor.set_caret(at, window, cx);
                editor.focus(window, cx);
            });
        };
        let guards = relative.find("guards").unwrap() + 2;
        focus(&mut shell, guards);
        shell.press("ctrl-enter");
        assert!(shell.lookup_open(), "Ctrl+Enter follows the relative link");
        assert_eq!(shell.lookup_entry_name().as_deref(), Some("Ferry Landing"));
        shell.click("Close Lookup");
        focus(&mut shell, guards);
        shell.press("shift-f10");
        shell.click("Follow link");
        assert!(shell.lookup_open(), "the menu follows the same link");
        shell.click("Close Lookup");
        focus(&mut shell, guards);
        shell.press("ctrl-e");
        let point = shell.inspect(|cx| editor.bounds_at(guards, cx).unwrap().center());
        shell.click_at_with(
            point,
            gpui::Modifiers {
                control: true,
                ..Default::default()
            },
        );
        assert!(shell.lookup_open(), "Ctrl+click follows the link in Source");
        shell.click("Close Lookup");
        focus(&mut shell, relative.find("dock").unwrap() + 2);
        shell.press("ctrl-enter");
        assert!(!shell.lookup_open(), "no fallback for a missing sibling");
        assert_eq!(note_words(&mut shell), relative);
        if width == 960. {
            shell.press("escape");
            shell.in_window(|window, cx| {
                if editor.is_source(cx) {
                    editor.toggle_source(window, cx);
                }
            });
            let table = "| Guard | First watch | Second watch | Third watch | Fourth watch | Fifth watch | Sixth watch | Seventh watch | Eighth watch | Ninth watch |\n\
                         | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |\n\
                         | Mira | Early-slot | West-gate | Northern-shore | Riverbank | Mill-road | Outer-post | Far-bridge | Dock-street | Late-slot |";
            std::fs::write(folder.join("Watches.md"), format!("# Watches\n\n{table}\n")).unwrap();
            shell.reload_index(None);
            for (host, grid) in [("editor", table), ("embed", "![[Watches]]")] {
                set_note(&mut shell, &format!("At dusk.\n\n{grid}"));
                focus(&mut shell, 0);
                shell.press("ctrl-f ctrl-a");
                shell.type_text("slot");
                shell.press("enter");
                shell.capture(&format!("session-find__table-{host}__960x1080"));
                assert!(
                    shell.text_bounds(|word| word == "Late-slot").is_some(),
                    "Find reveals the late watch in the {host}: {:?}",
                    shell.texts()
                );
                shell.press("shift-enter");
                assert!(
                    shell.text_bounds(|word| word == "Early-slot").is_some(),
                    "Previous reveals the early watch in the {host}"
                );
                shell.press("escape");
            }
        }

        let own = "See [[#What happened]].\n\n## What happened\n\nWe crossed the river.";
        set_note(&mut shell, own);
        shell.press("ctrl-s");
        let path = crate::world::indexed_path(&folder, &session_file(&mut shell));
        let id = crate::world::note_id(&path);
        shell.reload_index(Some(id));
        for _ in 0..2 {
            focus(&mut shell, own.find("happened").unwrap());
            shell.press("ctrl-e ctrl-enter");
            assert!(shell.lookup_open(), "follow a heading in this session");
            assert_eq!(shell.read_app(|app| app.lookup.current_id()), Some(id));
            shell.click("Close Lookup");
        }
        assert_eq!(note_words(&mut shell), own);
        shell.choose_menu("Left panel view", "Outline");
        shell.click("#What happened");
        assert!(
            shell.lookup_open(),
            "Outline follows a link in its own note"
        );
        assert_eq!(shell.read_app(|app| app.lookup.current_id()), Some(id));
        shell.click("Close Lookup");
        shell.click("Hide left panel");
        // Tab can offer a line before the first foldable callout. That line
        // must never replace the first real row when switching to Source.
        let callout = "> [!tip]- The crossing\n> At dusk.";
        set_note(&mut shell, callout);
        shell.in_window(|window, cx| {
            if editor.is_source(cx) {
                editor.toggle_source(window, cx);
            }
            editor.open_line(
                splat_content_ui::note_editor::FreshLine {
                    at: 0,
                    before: "",
                    then: "\n\n",
                },
                window,
                cx,
            );
        });
        shell.click("id:session-source");
        assert!(shell.has_text(|text| text.contains("> [!tip]- The crossing")));
        assert_eq!(note_words(&mut shell), callout);
    }
}

#[test]
fn session_conflict_layout() {
    for (name, panel) in [
        ("session-conflict", false),
        ("session-panel-conflict", true),
    ] {
        let views = crate::gui::harness::layout(
            name,
            Seed::Campaign,
            |shell| {
                new_session_on_page(shell, TITLE);
                let words = long_note("# Ash on the Road\n\n## What happened\n");
                set_note(shell, &words);
                shell.update_app(|app| app.sessions.flush());
                if panel {
                    shell.click("Timeline");
                    shell.press("ctrl-j");
                    shell.settle();
                    let size = shell.size();
                    shell.capture(&format!(
                        "{name}__writing__{}x{}",
                        f32::from(size.width),
                        f32::from(size.height)
                    ));
                }
                set_note(shell, &words.replace("ferryman", "boatman"));
                shell.click("Note text");
                shell.press("ctrl-end");
                shell.type_text("Typed before the outside edit.");
                shell.update_and_notify(|root| {
                    root.app.sessions.simulate_disk_change();
                    root.app.sessions.flush();
                });
            },
            |shell| {
                shell.expect_no_target(
                    "Session note comparison",
                    "the DM can write before comparing",
                );
                let check_header = |shell: &mut Shell| {
                    if panel {
                        let label = format!("Session 1: {TITLE}");
                        // The title can paint past its slot. Include the full line and the status icon.
                        let width = shell.in_window(|window, _| {
                            crate::gui::kit::measure::width(
                                window,
                                crate::gui::theme::Type::Section,
                                &label,
                            )
                        });
                        let title = shell
                            .text_bounds(|words| words == label)
                            .expect("the current session in Notes");
                        let right = title.left() + width;
                        let state = shell.expect_unclipped("Notes panel state");
                        let close = shell.expect_unclipped("Close Notes");
                        assert!(
                            (title.bottom() <= state.top() || right <= state.left())
                                && right.max(state.right()) <= close.left(),
                            "the title {title:?}, status with icon {state:?} and Close {close:?} stay apart"
                        );
                    }
                };
                check_header(shell);
                let before = shell.expect_unclipped("Note text");
                let writing = shell.read(if panel {
                    panel_note_handle
                } else {
                    page_note_handle
                });
                let caret = shell.inspect(|cx| writing.caret_bounds(cx));
                assert!(
                    caret.is_some_and(|line| before.contains(&line.center())),
                    "{name} warning keeps the typing line visible: {caret:?} in {before:?}"
                );
                let toggle = shell.expect_unclipped("Compare changes");
                let choices = [
                    "Copy my draft",
                    "Use disk version",
                    "Overwrite with my draft",
                ]
                .map(|choice| (choice, shell.expect_unclipped(choice)));
                if panel {
                    assert!(
                        choices[2].1.right() >= before.left(),
                        "the overwrite choice reaches the Notes column"
                    );
                }
                shell.click("Compare changes");
                shell.settle();
                check_header(shell);
                let size = shell.size();
                shell.capture(&format!(
                    "{name}__comparison__{}x{}",
                    f32::from(size.width),
                    f32::from(size.height)
                ));
                let comparison = shell.expect_unclipped("Session note comparison");
                let beside = !panel && size.width >= px(1920.);
                if beside {
                    assert!(
                        comparison.left() - before.left()
                            <= crate::gui::theme::LIST_MEASURE + crate::gui::theme::L,
                        "the comparison starts within one draft width"
                    );
                    assert_eq!(comparison.right(), before.right());
                    assert!(comparison.size.width >= crate::gui::theme::READER_MEASURE);
                } else {
                    assert_eq!(comparison.left(), before.left());
                    assert_eq!(comparison.size.width, before.size.width);
                }
                for (choice, place) in choices {
                    let button = shell.expect_unclipped(choice);
                    assert_eq!(crate::gui::kit::probe::find_all(choice).len(), 1);
                    assert_eq!(button, place, "{choice} stays in the banner");
                    assert!(button.top() >= comparison.bottom());
                }
                assert!(shell.has_text(|words| words.contains("boatman")));
                let change = shell
                    .text_bounds(|words| words.contains("boatman"))
                    .unwrap();
                let disk = shell
                    .text_bounds(|words| words.contains("ferryman"))
                    .expect("the matching sentence in the file");
                // The sentence wraps in the minimum-width panel. The text probe
                // can report just its first visible line at the scroll edge.
                let two_lines = crate::gui::theme::Type::Prose.line_px() * 2.0;
                assert!(
                    change.bottom() <= comparison.bottom()
                        && change.top() + two_lines <= comparison.bottom(),
                    "the first difference fits above the local draft: {change:?} in {comparison:?}"
                );
                let editor = shell.expect_unclipped("Note text");
                let note = if panel {
                    shell.read(panel_note_handle)
                } else {
                    note_handle(shell)
                };
                let caret = shell
                    .inspect(|cx| note.caret_bounds(cx))
                    .expect("the last line is drawn");
                assert!(
                    caret.top() >= editor.top() && caret.bottom() <= editor.bottom(),
                    "the comparison must keep the caret in view: {caret:?} in {editor:?}"
                );
                let hide = shell.expect_unclipped("Hide comparison");
                assert_eq!((hide.left(), hide.top()), (toggle.left(), toggle.top()));
                if beside {
                    assert_eq!(
                        (editor.origin, editor.bottom()),
                        (before.origin, before.bottom())
                    );
                    assert_eq!(editor.right() + crate::gui::theme::L, comparison.left());
                    shell.click("Hide comparison");
                    assert_eq!(shell.expect_unclipped("Note text"), before);
                } else if panel {
                    assert!(editor.bottom() < comparison.top());
                } else {
                    assert!(editor.top() > comparison.bottom());
                }
                assert!(
                    editor.size.height >= px(120.),
                    "{name}: room to write {editor:?}"
                );
                (comparison.size, editor.size, disk.left() - change.left())
            },
        );
        assert!(
            views.desktop.0.width > views.narrow.0.width,
            "{name}: wider columns"
        );
        assert!(
            views.desktop.2 > views.narrow.2,
            "{name}: both columns get more room at desktop width"
        );
        assert!(views.full_4k.2 >= views.desktop.2);
        assert!(views.full_4k.2 <= crate::gui::theme::READER_MEASURE + crate::gui::theme::L);
        assert!(
            views.tall.0.height > views.desktop.0.height,
            "{name}: more lines"
        );
        assert!(views.full_4k.0.height >= views.tall.0.height);
        assert!(views.narrow.1.height > views.minimum.1.height);
        assert!(views.desktop.1.height > views.compact.1.height);
        assert!(views.full_4k.1.height > views.desktop.1.height);
    }

    // Two source lines of context can be taller than the comparison.
    let mut shell = Shell::new("session-wrapped-change", Seed::Campaign);
    new_session_on_page(&mut shell, TITLE);
    let context = "Lanterns line the river bank. ".repeat(40);
    let disk =
        format!("## Departure\n\nFirst file line.\n\n## Crossing\n\n{context}\n\nLast file line.");
    set_note(&mut shell, &disk);
    shell.update_app(|app| app.sessions.flush());
    set_note(&mut shell, &disk.replace("file", "draft"));
    shell.click("Note text");
    shell.press("ctrl-end ctrl-f");
    shell.type_text("draft");
    shell.press("shift-enter");
    shell.update_and_notify(|root| {
        root.app.sessions.simulate_disk_change();
        root.app.sessions.flush();
    });
    shell.settle();
    let note = note_handle(&mut shell);
    let editor = shell.expect_unclipped("Note text");
    let caret = shell.inspect(|cx| note.caret_bounds(cx));
    assert!(
        caret.is_some_and(|line| editor.contains(&line.center())),
        "the last match keeps its caret with Find open"
    );
    assert!(
        painted(&mut shell, "2 of 2"),
        "the warning leaves the last match selected"
    );
    for control in ["Find options", "Previous match", "Next match"] {
        shell.expect_unclipped(control);
    }
    shell.capture("session-wrapped-change__find__1200x800");
    shell.click("Compare changes");
    for (step, side, words) in [
        ("Next difference", "Your draft", "Last draft line."),
        ("Previous difference", "In the file now", "First file line."),
    ] {
        shell.click(step);
        let comparison = shell.expect_unclipped("Session note comparison");
        assert!(
            shell
                .texts()
                .iter()
                .any(|(text, row)| text == words && comparison.contains(&row.center())),
            "{step} shows {words}"
        );
        shell.click(&format!("Copy change · {side}"));
        assert_eq!(
            shell.clipboard_text().as_deref(),
            Some(words),
            "{step} copies {side}"
        );
    }
    // Overwrite checks the version the DM saw. A refusal ends the old review.
    let path = session_file(&mut shell);
    let outside = std::fs::read_to_string(&path)
        .unwrap()
        .replace("First file line.", "New departure.");
    std::fs::write(&path, &outside).unwrap();
    shell.click("Overwrite with my draft");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        outside,
        "a stale overwrite keeps the second outside edit"
    );
    shell.settle();
    assert!(
        painted(&mut shell, "2 of 2"),
        "Find stays on the match under Crossing"
    );
    shell.click("Compare changes");
    assert!(
        painted(&mut shell, "New departure."),
        "the new review shows the second outside edit"
    );
    for choice in [
        "Copy my draft",
        "Use disk version",
        "Overwrite with my draft",
    ] {
        shell.expect_unclipped(choice);
    }
    shell.capture("session-wrapped-change__updated__1200x800");
}

#[test]
fn session_notes_small_window() {
    let mut shell = Shell::sized("session-notes", Seed::Campaign, SMALL.0, SMALL.1);
    new_session_on_page(&mut shell, TITLE);
    shell.capture("session-notes__04-session-write__960x640");
    shell.expect_unclipped("Note text");
    // E: the editor at this size, a block of each kind open.
    capture_note_blocks(&mut shell, "960x640");
    let note = note_handle(&mut shell);
    shell.update(move |_, window, cx| note.set_caret(0, window, cx));
    shell.capture("session-notes__04-session-write-note-tab__960x640");
    // The link picker opens in the draft even at minimum width.
    shell.click("Note text");
    shell.press("ctrl-end");
    shell.type_text(" [[wolf");
    shell.expect_bounds("Link picker", "the note's link picker opens");
    shell.expect_unclipped("Note text");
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
    assert!(shell.has_text(|words| words.contains("2 scenes and 1 event, in the plan")));
    shell.capture("plain-evening__01-session-tonight__1200x800");
    shell.click("Plan");
    shell.click("Road to the ford");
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
        use crate::gui::pages::lookup::tests::world_entry;
        let keep = world_entry(
            &mut shell,
            "Locations/Ashfall Keep.md",
            "Ashfall Keep",
            "location",
            "",
        );
        let warden = world_entry(
            &mut shell,
            "NPCs/Warden Ostrel.md",
            "Warden Ostrel",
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
                    crate::sessions::page::gpui_facade::PlanRow::Scene(scene)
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
                            if let crate::sessions::page::gpui_facade::PlanRow::Fight(fight) = row {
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
        let words = note_words(&mut shell);
        set_note(
            &mut shell,
            &words.replace(
                "- [x] The miller is the informer\n",
                "- [x] The miller is the informer\n- [ ] Pay the toll\n",
            ),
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
fn plain_evening_small_window() {
    let mut shell = Shell::sized("plain-evening", Seed::Plain, SMALL.0, SMALL.1);
    shell.click("Session");
    expect_fights(&mut shell);
    shell.capture("plain-evening__01-session-tonight__960x640");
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
    if shell.has_target("Close now") {
        shell.click("Close now");
    }
    shell.click("Session");
    if !shell.has_target("Add a fight") {
        shell.click("Plan");
    }
    shell.click("More actions for Bridge Ambush");
    let target = shell.read_app(|app| app.encounters.saved_files().at(&path).unwrap().target());
    let original = fs::read(&path).unwrap();
    let copy = path.with_file_name("sync copy.json");
    fs::write(&copy, &original).unwrap();
    shell.click("Delete the saved run");
    assert!(
        shell.has_text(|words| words.contains("Several files")),
        "Plan explains the restored duplicate"
    );
    assert_eq!(
        fs::read(&path).unwrap(),
        original,
        "Plan keeps the resumed fight"
    );
    assert_eq!(
        fs::read(&copy).unwrap(),
        original,
        "Plan keeps the restored copy"
    );
    // Dispatch the other host's command with the same row that was on screen before sync.
    let why = shell.update_app(|app| {
        let active = app.campaigns.active_campaign().unwrap();
        app.encounters
            .list_act(ListAction::Delete(target), &active, &app.campaigns);
        app.encounters.take_refusal().unwrap_or_default()
    });
    assert!(
        why.contains("Several files"),
        "Encounters explains the restored duplicate"
    );
    assert_eq!(
        fs::read(&path).unwrap(),
        original,
        "Encounters keeps the resumed fight"
    );
    assert_eq!(
        fs::read(&copy).unwrap(),
        original,
        "Encounters keeps the restored copy"
    );
}

#[test]
fn combat_starts_play_but_setup_and_reading_history_do_not() {
    use crate::encounter_run::Command;
    let mut shell = Shell::new("play-combat", Seed::Campaign);
    new_session_on_page(&mut shell, "Today");
    let today = shell.selected_session().unwrap();
    crate::gui::pages::run::test_open::start(&mut shell, "Encounters/Shrine of Cinders.md");
    assert_eq!(shell.update_app(|app| app.sessions.gv_played()), None);
    assert!(shell.read_app(|app| app.sessions.play_lock().is_none()));
    shell.update_and_notify(|root| {
        let run = root.app.encounters.run_mut().unwrap();
        for index in 0..run.state().participants.len() {
            run.apply(Command::Initiative(index, Some(20 - index as i64)))
                .unwrap();
        }
    });
    shell.click("Start round 1");
    assert_eq!(
        shell.update_app(|app| app.sessions.gv_played()),
        Some(today)
    );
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
    assert_eq!(
        shell.update_app(|app| app.sessions.gv_played()),
        Some(today)
    );
    shell.click_through(&["DM screen", "End play"]);
    shell.update_and_notify(|root| {
        let campaign = root.app.campaigns.active_campaign().unwrap();
        root.app.encounters.open_saved_run(&path, &campaign);
    });
    assert!(shell.read_app(|app| app.encounters.history_open() && !app.encounters.has_run()));
    assert_eq!(shell.update_app(|app| app.sessions.gv_played()), None);
    assert!(shell.read_app(|app| app.sessions.play_lock().is_none()));
}

#[test]
fn recording_from_another_session_keeps_the_fight_until_pause() {
    fn prepare(shell: &mut Shell, title: &str) {
        new_session_on_page(shell, title);
        let ferry = shell.selected_session().unwrap();
        new_session(shell, "Tower");
        shell.click("Edit date");
        shell.replace_in("Date", "2026-01-08");
        shell.click("Save session");
        set_note(shell, &long_note("## What happened\n\nWait until dark."));
        assert_eq!(shell.update_app(|app| app.sessions.gv_played()), None);
        assert_eq!(shell.read_app(|app| app.sessions.current()), Some(ferry));
        crate::gui::pages::run::test_open::open_saved(shell, crate::fixtures::RUN);
        assert_eq!(
            shell.update_app(|app| app.sessions.gv_played()),
            Some(ferry)
        );
        shell.update_app(|app| app.processing.simulate_input("table.mic"));
        shell.click("Session");
        let note = shell.expect_unclipped("Note text");
        shell.click("Record");
        assert_eq!(
            shell.expect_unclipped("Note text"),
            note,
            "the consent step leaves the draft in place"
        );
    }
    fn check_consent(shell: &mut Shell) -> gpui::Pixels {
        for choice in ["Not now", "Record active session", "Pause fight"] {
            shell.expect_unclipped(choice);
        }
        shell.expect_no_target("Switch and record", "a fight is still running");
        assert!(shell.has_text(|text| text.contains("Table microphone")));
        assert!(shell.has_text(|text| text.contains("Ferry")));
        assert!(shell.has_text(|text| text.contains("Tower")));
        assert!(
            shell.has_text(|text| text.contains("Ctrl+Shift+R")),
            "consent teaches immediate Stop"
        );
        let note = shell.expect_unclipped("Note text");
        shell.expect_unclipped("Copy recording folder");
        let consent = crate::gui::kit::probe::layout::menu_bounds().expect("recording consent");
        let record = shell.bounds("Record this session");
        assert!(
            record.is_some_and(|button| {
                consent.left() <= button.center().x && button.center().x <= consent.right()
            }),
            "the consent layer {consent:?} opens under Record {record:?}"
        );
        let editor = note_handle(shell);
        let scroll = shell.inspect(|cx| editor.scroll(cx).bounds());
        assert!(
            consent.left() >= note.left()
                && consent.right() <= scroll.right() - crate::gui::theme::SCROLL_BAR_WIDTH,
            "the consent layer {consent:?} stays inside the draft and clear of its bar {scroll:?}"
        );
        note.size.height
    }
    fn check_recording(shell: &mut Shell, view: &str) -> [usize; 3] {
        if matches!(view, "compare" | "wider-panel" | "lookup") {
            shell.expect_unclipped("Comparison session");
        }
        let check_number = |shell: &mut Shell| {
            let title = shell.expect_unclipped("Session picker value");
            let number = shell.in_window(|window, _| {
                crate::gui::kit::measure::width(
                    window,
                    crate::gui::theme::Type::Title,
                    "Session 2…",
                )
            });
            assert!(
                title.size.width >= number,
                "keep the draft number in {view}"
            );
        };
        let rows = |shell: &mut Shell| {
            shell
                .visible_words()
                .filter(|text| text.starts_with("Lantern line"))
                .count()
        };
        let idle = rows(shell);
        check_number(shell);
        shell.click("Record");
        let size = shell.size();
        let (w, h) = (f32::from(size.width), f32::from(size.height));
        shell.capture(&format!("record-other-session__{view}__{w}x{h}"));
        check_consent(shell);
        let top = shell.expect_unclipped("Note text").top();
        shell.click("Record active session");
        assert_eq!(
            shell.expect_unclipped("Note text").top(),
            top,
            "starting in {view}"
        );
        check_number(shell);
        let recording = rows(shell);
        let more = "More actions for this session";
        let button = shell.expect_unclipped(more);
        shell.click(more);
        shell.capture(&format!("record-other-session__{view}-live__{w}x{h}"));
        let menu = crate::gui::kit::probe::layout::menu_bounds().expect("live session actions");
        let editor = note_handle(shell);
        let scroll = shell.inspect(|cx| editor.scroll(cx).bounds());
        let bar = scroll.right() - crate::gui::theme::SCROLL_BAR_WIDTH;
        assert!(
            menu.right() <= bar || menu.left() >= scroll.right(),
            "in {view}, the session menu {menu:?} clears the draft scrollbar {scroll:?}"
        );
        assert!(
            menu.left() <= button.center().x && button.center().x <= menu.right(),
            "in {view}, the session menu {menu:?} opens under More {button:?}"
        );
        shell.press("escape");
        shell.click("id:session-stop-recording");
        assert_eq!(
            shell.expect_unclipped("Note text").top(),
            top,
            "stopping in {view}"
        );
        check_number(shell);
        let stopped = rows(shell);
        shell.capture(&format!("record-other-session__{view}-stopped__{w}x{h}"));
        [idle, recording, stopped]
    }
    let short = |shell: &mut Shell| prepare(shell, "Ferry");
    let views =
        crate::gui::harness::layout("record-other-session", Seed::Campaign, short, |shell| {
            let height = check_consent(shell);
            let lines = shell
                .visible_words()
                .filter(|text| text.starts_with("Lantern line"))
                .count();
            assert!(lines > 0);
            shell.click("Not now");
            shell.choose_menu("Left panel view", "Compare");
            let comparison = check_recording(shell, "compare");
            let title = shell.expect_unclipped("Session picker");
            let record = shell.expect_unclipped("Record this session");
            let inline = record.top() < title.bottom() && title.top() < record.bottom();
            if shell.size() == gpui::size(px(960.), px(640.)) {
                shell.click_through(&["Hide left panel", "Hide the party"]);
                shell.press("ctrl-k");
                shell.expect_unclipped("Resize Lookup column");
                check_recording(shell, "compact-lookup");
                shell.click("Close Lookup");
                shell.update_and_notify(|root| root.app.processing.simulate_matching_microphones());
                shell.click("Record");
                shell.capture_layout("record-matching-inputs");
                shell.click("Change input");
                // Entering Settings scans again. Supply the same devices for that scan.
                shell.update_and_notify(|root| root.app.processing.simulate_matching_microphones());
                shell.press("enter end");
                shell.capture_layout("choose-matching-inputs");
                assert!(
                    shell.has_target("table.mic · USB microphone (checked)"),
                    "the matching microphone stays checked on return to Settings"
                );
            }
            if shell.size().width == px(1200.) {
                let split = shell.expect_unclipped("Resize sessions column").center();
                shell.drag(split, gpui::point(split.x + px(220.), split.y));
                assert!(shell.expect_unclipped("Resize sessions column").center().x > split.x);
                check_recording(shell, "wider-panel");
                shell.press("ctrl-k");
                shell.expect_unclipped("Resize Lookup column");
                check_recording(shell, "lookup");
                shell.click_through(&["Close Lookup", "Hide left panel"]);
                check_recording(shell, "default");
                shell.click("Hide the party");
                check_recording(shell, "default-hidden-party");
                shell.click_through(&["Show party", "Show left panel"]);
                let edge = shell.expect_unclipped("Resize sessions column").center();
                shell.drag(edge, gpui::point(edge.x + px(600.), edge.y));
                assert!(
                    shell.expect_unclipped("Note text").size.width
                        <= crate::gui::theme::PANEL_MIN_WIDTH
                );
                check_recording(shell, "narrow-draft");
                shell.click("Hide the party");
                shell.expect_unclipped("Show party");
                check_recording(shell, "hidden-party");
            }
            (height, lines, inline, comparison)
        });
    for stage in 0..3 {
        assert!(
            views.minimum.3[stage] > 0
                && views.minimum.3[stage] < views.narrow.3[stage]
                && views.compact.3[stage] < views.desktop.3[stage]
                && views.desktop.3[stage] < views.tall.3[stage]
                && views.desktop.3[stage] < views.full_4k.3[stage],
            "more draft rows at each recording stage {stage}: {views:?}"
        );
    }
    assert!(
        !views.minimum.2 && views.desktop.2 && views.full_4k.2,
        "a wide header gives the draft the extra line: {views:?}"
    );
    assert!(views.minimum.0 < views.narrow.0 && views.compact.0 < views.desktop.0);
    assert!(views.desktop.0 < views.tall.0 && views.tall.0 <= views.full_4k.0);
    assert!(views.minimum.1 < views.narrow.1 && views.compact.1 < views.desktop.1);
    assert!(views.desktop.1 < views.tall.1 && views.desktop.1 < views.full_4k.1);

    let mut shell = Shell::new("record-other-choices", Seed::Campaign);
    let ferry_title =
        "Ferry across the Silver River to the sunken city beneath the mountains of the western sea";
    prepare(&mut shell, ferry_title);
    let tower = shell.selected_session().unwrap();
    let ferry = shell.update_app(|app| app.sessions.gv_played()).unwrap();
    assert_ne!(tower, ferry);
    let draft = note_words(&mut shell);
    shell.click("Not now");
    assert!(!shell.read_app(|app| app.sessions.recording()));
    let top = shell.expect_unclipped("Note text").top();
    shell.click_through(&["Record", "Record active session"]);
    assert_eq!(
        shell.read_app(|app| app.sessions.recording_label().unwrap().to_owned()),
        format!("Session 1: {ferry_title}")
    );
    assert_eq!(shell.expect_unclipped("Note text").top(), top);
    let stop = shell.expect_unclipped(&format!("Stop recording of Session 1: {ferry_title}"));
    assert!((0..80).any(|_| {
        shell.press("tab");
        crate::gui::kit::probe::focused().is_some_and(|(focus, _)| focus.contains(&stop.center()))
    }));
    shell.press("enter");
    assert!(!shell.read_app(|app| app.sessions.recording()));
    shell.click_through(&["Record", "Change input"]);
    shell.press("enter");
    shell.click("Desk microphone");
    shell.press("ctrl-s");
    shell.click("id:nav-Session");
    assert!(
        shell.has_text(|words| words.contains("Desk microphone"))
            && !shell.read_app(|app| app.sessions.recording()),
        "the chosen input returns to consent"
    );
    shell.click("Record active session");
    shell.update(|root, _, cx| root.show_page(crate::Page::Run, cx));
    shell.click("Ember Cultist");
    shell.type_text("1");
    shell.press("ctrl-shift-r");
    shell.type_text("2");
    assert!(
        shell.page() == crate::Page::Run
            && shell.read_run(|run| run.amount() == "12")
            && !shell.read_app(|app| app.sessions.recording()),
        "Stop leaves the fight and its field in place"
    );
    shell.press("escape");
    shell.click("Session");
    shell.click_through(&["Record", "Pause fight"]);
    if shell.has_target("Close now") {
        shell.click("Close now");
    }
    assert_eq!(shell.page(), crate::Page::Sessions);
    assert!(!shell.read_app(|app| app.encounters.has_run() || app.sessions.recording()));
    assert_eq!(
        shell.update_app(|app| app.sessions.gv_played()),
        Some(ferry)
    );
    let top = shell.expect_unclipped("Note text").top();
    shell.click("Switch and record");
    assert_eq!(shell.expect_unclipped("Note text").top(), top, "switching");
    assert_eq!(
        shell.read_app(|app| app.sessions.recording_label().unwrap().to_owned()),
        "Session 2: Tower"
    );
    shell.click("Stop recording");
    assert_eq!(shell.expect_unclipped("Note text").top(), top, "stopping");
    assert_eq!(
        shell.update_app(|app| app.sessions.gv_played()),
        Some(tower)
    );
    assert_eq!(note_words(&mut shell), draft);
    shell.click("id:nav-Timeline");
    shell.press("ctrl-j");
    assert_eq!(shell.selected_session(), Some(tower));
    assert!(shell.read_app(|app| app.sessions.gv_panel_takes_words()));
}

#[test]
fn each_recording_discloses_its_upload_on_the_keyboard() {
    let views = crate::gui::harness::layout(
        "session-recording-disclosures",
        Seed::Campaign,
        |shell| {
            new_session_on_page(shell, "Ferry");
            shell.update_and_notify(|root| {
                root.app.processing.simulate_input("table.mic");
                root.app.processing.simulate_keys();
            });
            shell.choose_menu("Left panel view", "Recordings");
            // Two matching uploads, one partial audio upload and one text-only continuation.
            for _ in 0..4 {
                shell.click_through(&["Record", "Start recording", "Stop recording"]);
            }
            let files = shell.update_app(|app| {
                app.sessions
                    .gv_recording_rows(&app.processing, &app.timeline)
                    .into_iter()
                    .map(|row| (row.name, row.path))
                    .collect::<Vec<_>>()
            });
            assert_eq!(files.len(), 4);
            for (index, parts) in [(2, 3), (3, 1)] {
                std::fs::write(
                    crate::processing::transcript_path(&files[index].1),
                    format!("---\ntranscript_parts_done: 1\ntranscript_parts: {parts}\n---\n\nA rider arrived at the ford."),
                ).unwrap();
            }
            shell.update_and_notify(|root| root.app.sessions.simulate_recordings_read());
            shell.screen_reader();
            let mut disclosures = Vec::new();
            for (index, (name, _)) in files.iter().enumerate() {
                let process = if index < 2 {
                    format!("Process: {name}")
                } else {
                    format!("Continue processing: {name}")
                };
                let expected = match index {
                    2 => "parts 2 to 3",
                    3 => "The audio is not sent again.",
                    _ => "earlier transcript text",
                };
                assert!(
                    (0..80).any(|_| {
                        shell.press("tab");
                        let Some(button) = shell.bounds(&process) else {
                            return false;
                        };
                        crate::gui::kit::probe::focused()
                            .is_some_and(|(focus, _)| focus.contains(&button.center()))
                    }),
                    "Tab reaches {process}"
                );
                let button = shell.expect_unclipped(&process);
                shell.expect_unclipped(&format!("Process time: {name}"));
                let details = format!("Processing details: {name}");
                let help = shell.expect_unclipped(&details);
                assert!(help.top() >= button.bottom());
                let (words, _) = shell
                    .unique_text(|words, bounds| {
                        help.contains(&bounds.center()) && words.contains(expected)
                    })
                    .expect("the focused file describes its own upload");
                assert_eq!(
                    shell.accessible("Button", &process)["description"],
                    words.as_str(),
                    "screen readers get the full visible disclosure"
                );
                assert_eq!(
                    shell
                        .texts()
                        .into_iter()
                        .filter(|(text, bounds)| {
                            text.contains(expected) && bounds.intersects(&help)
                        })
                        .count(),
                    1,
                    "a tooltip must not cover the focused file’s disclosure"
                );
                disclosures.push(words);
            }
            assert_eq!(disclosures[0], disclosures[1]);
        },
        |shell| {
            let height = shell.expect_unclipped("Note text").size.height;
            let size = shell.size();
            let size = format!("{}x{}", f32::from(size.width), f32::from(size.height));
            let wav = shell.update_app(|app| {
                app.sessions
                    .gv_recording_rows(&app.processing, &app.timeline)
                    .pop()
                    .unwrap()
                    .path
            });
            shell.click(&format!("id:preview-{}", wav.display()));
            shell.capture(&format!("session-recording-disclosures__preview__{size}"));
            shell.press("escape");
            shell.click(&format!("id:recording-read-{}-3", wav.display()));
            shell.click("Find in recording");
            shell.type_text("ford");
            shell.expect_unclipped("Recording text");
            shell.capture(&format!("session-recording-disclosures__reader__{size}"));
            height
        },
    );
    assert!(views.minimum < views.narrow && views.compact < views.desktop);
    assert!(views.desktop < views.tall && views.tall <= views.full_4k);
}

#[test]
fn session_recording_during_processing() {
    let views = crate::gui::harness::layout(
        "session-recording-during-processing",
        Seed::Campaign,
        |shell| {
            new_session_on_page(shell, "Ferry");
            shell.update_and_notify(|root| {
                root.app.processing.simulate_input("table.mic");
                root.app.processing.simulate_keys();
            });
            let top = shell.expect_unclipped("Note text").top();
            shell.click_through(&["Record", "Start recording"]);
            assert_eq!(
                shell.expect_unclipped("Note text").top(),
                top,
                "recording keeps the note in place"
            );
            shell.click("Stop recording");
            assert_eq!(
                shell.expect_unclipped("Note text").top(),
                top,
                "stopping keeps the note in place"
            );
            shell.click("Show recordings");
            shell.update_and_notify(|root| {
                root.app
                    .sessions
                    .simulate_job(crate::processing::Progress::Writing {
                        pass: crate::processing::Pass::Review,
                        seconds: 734,
                    });
            });
            let menu = shell.target_starting("id:recording-menu-button-");
            shell.click(&menu);
            shell.expect_unclipped("Open audio");
            shell.expect_unclipped("Show in folder");
            let size = shell.size();
            shell.capture(&format!(
                "session-recording-during-processing__menu__{}x{}",
                f32::from(size.width),
                f32::from(size.height)
            ));
            shell.click("Delete…");
            shell.expect_no_target("Delete recording", "an active job still owns the WAV");
            if shell.has_target("Open audio") {
                shell.press("escape");
            }
            let step = "Processing · Pass 2 of 2: checking the first pass, 12 min";
            assert!(shell.shows_text(step));
            assert_eq!(
                shell
                    .read_app(|app| app.sessions.recording_hover())
                    .as_deref(),
                Some(step)
            );
            shell.click_through(&["Record", "Start recording"]);
            shell.update_and_notify(|root| {
                root.app.sessions.simulate_recorder_health(Health::Hearing)
            });
        },
        |shell| {
            let stop = shell.expect_unclipped("Stop recording");
            let note = shell.expect_unclipped("Note text");
            assert!(stop.bottom() < note.top());
            assert_eq!(
                shell
                    .visible_words()
                    .filter(|words| words.contains("Hearing sound"))
                    .count(),
                1,
                "only the header reports microphone activity"
            );
            shell.expect_bounds(
                "Cancel processing",
                "the first recording is still processing",
            );
            let menus = crate::gui::kit::probe::names()
                .into_iter()
                .filter(|name| name.starts_with("id:recording-menu-button-"))
                .map(|name| shell.expect_bounds(&name, "a row menu").right())
                .collect::<Vec<_>>();
            assert_eq!(menus.len(), 2);
            assert_eq!(menus[0], menus[1], "each clip's menu is at the same edge");
            assert!(shell.read_app(|app| {
                let sessions = &app.sessions;
                sessions.recording_hover() == sessions.recording_detail() && sessions.recording()
            }));
            shell.update_and_notify(|root| {
                root.app
                    .sessions
                    .simulate_recorder_health(Health::Stopped("device busy".into()))
            });
            shell.click_starting("Record again:");
            shell.click("Start recording");
            assert!(shell.read_app(|app| app.sessions.recording()));
            note.size.height
        },
    );
    assert!(views.minimum < views.narrow && views.compact < views.desktop);
    assert!(views.desktop < views.tall && views.tall <= views.full_4k);
}

#[test]
fn session_recording_states() {
    let mut shell = Shell::new("session-recording", Seed::Campaign);
    shell.click("Session");
    // Wait for the campaign's paused fight to be available in Encounters.
    expect_fights(&mut shell);
    new_session(&mut shell, "The Bridge");
    shell.update_app(|app| app.processing.simulate_input("table.mic"));
    let draft = shell.expect_unclipped("Note text");
    let record = shell.expect_unclipped("Record this session");
    assert!((0..80).any(|_| {
        shell.press("tab");
        crate::gui::kit::probe::focused().is_some_and(|(focus, _)| focus.contains(&record.center()))
    }));
    shell.press("enter");
    shell.expect_unclipped("Copy recording folder");
    assert!(shell.has_text(
        |text| text.contains("Table microphone") && text.contains("until you choose Process")
    ));
    assert_eq!(shell.expect_unclipped("Note text"), draft);
    shell.press("escape");
    shell.expect_no_target("Start recording", "Escape closes consent");
    assert!(!shell.read_app(|app| app.sessions.recording()));
    shell.press("enter");
    let start = shell.expect_unclipped("Start recording");
    assert!(
        crate::gui::kit::probe::focused().is_some_and(|(focus, _)| focus.contains(&start.center()))
    );
    shell.capture("session-recording__01-record-consent__1200x800");
    shell.press("enter");
    shell.capture("session-recording__02-recording-starting__1200x800");
    shell.update_app(|app| app.sessions.simulate_recorder_health(Health::Hearing));
    shell.capture("session-recording__03-recording-hearing__1200x800");
    assert_eq!(
        shell.read_app(|app| app.blocked_switch()),
        Some("Stop the recording to change campaigns."),
        "recording switch lock"
    );
    let stop = shell.expect_unclipped("Stop recording");
    shell.choose_menu("Left panel view", "Recordings");
    assert_eq!(shell.expect_unclipped("Stop recording"), stop);
    assert!(!shell.has_text(|text| text.contains("0 MB")));
    shell.expect_unclipped("Note text");
    let toggle = shell.expect_unclipped("Hide left panel").center();
    shell.click("Hide left panel");
    assert_eq!(toggle, shell.expect_unclipped("Show left panel").center());
    shell.expect_unclipped("Stop recording");
    shell.expect_unclipped("Note text");
    shell.expect_no_target("Stop recording first.", "the recordings list is hidden");
    shell.click("Show left panel");
    assert_eq!(toggle, shell.expect_unclipped("Hide left panel").center());
    shell.expect_unclipped("Stop recording");
    shell.update_app(|app| app.sessions.simulate_recorder_health(Health::Hearing));
    shell.expect_no_target(
        "Stop recording first.",
        "a live recording cannot be processed yet",
    );
    assert!(
        crate::gui::kit::probe::unique_name(|name| name.starts_with("Process: ")).is_none(),
        "only stopped recordings offer processing"
    );
    shell.capture("session-recording__04-recording-listed__1200x800");
    // Steps 05 and 06: the input goes silent; on the run, 7 damage to a cultist and its Undo; the
    // run is closed. The paused fight is played in this session, so the Timeline has it before
    // anything the recording adds.
    shell.update_app(|app| app.sessions.simulate_recorder_health(Health::Silent));
    shell.click_through(&["id:nav-Encounters", "Resume fight"]);
    assert_eq!(shell.page(), crate::Page::Run);
    shell.type_in("Ember Cultist", "7");
    shell.press("enter");
    let undo = crate::gui::kit::probe::unique_name(|name| name.starts_with("Undo: 7 damage"))
        .unwrap_or_else(|| panic!("the damage's Undo: {:?}", crate::gui::kit::probe::names()));
    shell.click(&undo);
    shell.click_through(&["Pause fight"]);
    if shell.has_target("Close now") {
        shell.click("Close now");
    }
    assert!(
        !shell.read_app(|app| app.encounters.has_run()),
        "the run is closed"
    );
    shell.click("Recording silence");
    shell.click("Check the input in Settings");
    shell.press("enter");
    shell.expect_bounds(
        "Table microphone (checked)",
        "the input menu opens from the keyboard",
    );
    shell.press("escape");
    shell.click("id:nav-Session");
    shell.update_app(|app| app.sessions.simulate_recorder_health(Health::Hearing));
    shell.choose_menu("Left panel view", "Outline");
    shell.click("Stop recording");
    let show = shell.expect_unclipped("Show recordings");
    let dismiss = shell.expect_unclipped(crate::design::outcome::DISMISS_NAME);
    assert!(
        dismiss.left() > show.right() + crate::gui::theme::LIST_MEASURE / 2.0,
        "Dismiss stays at the right end of the saved message"
    );
    assert!(shell.read_app(|app| app.sessions.recording_saved_shown()));
    shell.click("Show recordings");
    assert!(!shell.read_app(|app| app.sessions.recording_saved_shown()));
    shell.expect_unclipped("1 recording");
    assert!(shell.has_text(|text| text.contains(" KB") && !text.contains("· 0 KB")));
    let directory = crate::sessions::recordings_folder(
        session_file(&mut shell).parent().unwrap(),
        shell.selected_session().unwrap(),
    );
    let moved = directory.with_extension("away");
    std::fs::rename(&directory, &moved).unwrap();
    std::fs::write(&directory, "A file in place of the directory.").unwrap();
    shell.update_and_notify(|root| root.app.sessions.simulate_recordings_read());
    let named = shell.has_text(|words| words.contains(&directory.display().to_string()));
    std::fs::remove_file(&directory).unwrap();
    std::fs::rename(&moved, &directory).unwrap();
    shell.click("id:retry-recordings");
    assert!(
        named && shell.has_target("1 recording"),
        "a failed listing names the folder and Retry reads it again"
    );
    // Step 11: the stopped recording is kept in the session, not processed, and no key is
    // saved yet.
    let shown = |shell: &mut Shell, words: &str| {
        shell.settle();
        shell.has_text(|text| text.contains(words))
    };
    shell.expect_bounds(
        "Save an OpenAI key in Settings",
        "with no key saved, Process says where to save one",
    );
    shell.expect_bounds("Last fight", "the party strip’s state is the last fight’s");
    shell.capture("session-recording__11-recording-saved-no-key__1200x800");
    // Both keys are saved by this step, so Process is ready.
    shell.update_and_notify(|root| root.app.processing.simulate_keys());
    assert!(
        shell.has_text(
            |text| text.contains("earlier transcript text") && text.contains("keep working")
        )
    );
    shell.capture("session-recording__16-recording-ready__1200x800");
    shell.expect_no_target(
        "Show recordings",
        "opening Recordings acknowledges the result",
    );
    let draft = note_words(&mut shell);
    set_note(
        &mut shell,
        "## What happened\n\nA visible unsaved line.\n\n## Secrets and clues\n\nDo not share this.",
    );
    shell.click("Preview notes and events");
    assert!(
        shell.has_text(|words| words.contains("A visible unsaved line.")
            && !words.contains("Do not share this.")),
        "preview uses the unsaved draft and filters private sections"
    );
    shell.press("escape");
    set_note(&mut shell, &draft);
    // The processing finishes (the test build's service writes the summary, the clean transcript
    // and two marked events), and the DM changes the left panel.
    let process = crate::gui::kit::probe::unique_name(|name| name.starts_with("Process:"))
        .expect("the recording's Process");
    shell.click(&process);
    shell.expect_bounds(
        "Events marked in this recording 2",
        "the processing finished with its marked events",
    );
    shell.choose_menu("Left panel view", "Outline");
    shell.choose_menu("Left panel view", "Recordings");
    // Opening Recordings acknowledged the save. Leaving and returning cannot bring it back.
    assert!(
        !shell.read_app(|app| app.sessions.recording_saved_shown()),
        "the stop's result ended when the DM left Recordings"
    );
    let wolves = "Add to Timeline: Wolves at the bridge (0)";
    let marker_positions = |shell: &mut Shell, action: &str| {
        let first = shell.expect_bounds(action, "the first marker’s action");
        let next =
            shell.expect_bounds("Add to Timeline: Rest at the mill (1)", "the second marker");
        (first.left(), next.top() - first.top())
    };
    let timeline = shell.read_app(|app| app.timeline.path().unwrap().to_owned());
    let saved_events = std::fs::read(&timeline).unwrap();
    std::fs::write(&timeline, "invalid: [").unwrap();
    shell.update_and_notify(|root| root.app.timeline.reload());
    let repair = "Check the Timeline file before adding events";
    shell.expect_bounds(repair, "a blocked Add leads to the Timeline error");
    shell.click(wolves);
    assert_eq!(std::fs::read(&timeline).unwrap(), b"invalid: [");
    shell.click("00:00:00");
    shell.expect_bounds(repair, "the same check applies in the transcript");
    shell.click("Back to recordings");
    std::fs::write(&timeline, saved_events).unwrap();
    shell.update_and_notify(|root| root.app.timeline.reload());
    let before = marker_positions(&mut shell, wolves);
    shell.click(wolves);
    let after = marker_positions(&mut shell, "On the Timeline");
    // The probe measures inside the button’s border. The status link has none.
    let edge = crate::gui::theme::HAIRLINE_WIDTH;
    assert!((after.0 - before.0).abs() <= edge && (after.1 - before.1).abs() <= edge);
    shell.click("Undo add Wolves at the bridge");
    assert_eq!(marker_positions(&mut shell, wolves), before);
    shell.click("Add to Timeline: Rest at the mill (1)");
    assert!(shell.has_target("Undo add Rest at the mill"));
    // Step 24: the marker's rest is on the Timeline, after the fight played in this session.
    assert!(
        shown(&mut shell, "After Bridge Ambush"),
        "the added rest comes after the session’s fight: {:?}",
        shell.texts()
    );
    shell.capture("session-recording__24-marker-added__1200x800");
    shell.click("00:10:00");
    assert!(
        shell.bounds("On the Timeline").is_some(),
        "the saved marker opens with its own event"
    );
    shell.capture("session-recording__25-marked-transcript__1200x800");
    let set_width = |shell: &mut Shell, width| {
        shell.update(|_, _, cx| {
            crate::gui::kit::edge::set_column_width("session_list_panel", width, cx);
        });
        shell.settle();
    };
    set_width(&mut shell, Some(f32::from(super::LIST_MIN)));
    shell.capture("session-recording__25-narrow-reader__1200x800");
    let picker = shell.expect_unclipped("Go to a time");
    for arrow in ["Earlier part", "Later part"] {
        let button = shell.expect_unclipped(arrow);
        assert!(
            (button.center().y - picker.center().y).abs() <= px(1.0),
            "one row of time controls"
        );
    }
    shell.expect_unclipped("Marker line");
    for name in [
        "Recording view",
        "Back to recordings",
        "Recording text",
        "Note text",
    ] {
        shell.expect_unclipped(name);
    }
    set_width(&mut shell, None);
    shell.click("id:open-recordings");
    shell.expect_no_target("Recording text", "the count returns to all recordings");
    // Leaving Recordings ends only the panel's view of the marker's Undo.
    shell.click("On the Timeline");
    assert_eq!(shell.page(), crate::Page::Timeline);
    shell.expect_bounds(
        "Undo add Rest at the mill",
        "Timeline owns the marker's Undo",
    );
    shell.click("id:nav-Session");
    if !shell.has_target("Events marked in this recording 2") {
        shell.choose_menu("Left panel view", "Recordings");
    }
    shell.expect_no_target(
        "Undo add Rest at the mill",
        "the marker's result ended when the DM left Recordings",
    );
    // A second identical comment must open at its own sentence, even in one long part.
    let recording = shell.update(|root, _, _| {
        let app = &mut root.app;
        app.sessions
            .gv_recording_rows(&app.processing, &app.timeline)[0]
            .path
            .clone()
    });
    let marked = crate::processing::marked_path(&recording);
    let original = std::fs::read_to_string(&marked).unwrap();
    let long = "Along the river.\n\n".repeat(65);
    let ford = r#"<!-- splat:event kind="short_rest" at="00:12:00" title="Camp" place="Ford" duration="1 hour" -->"#;
    let mill = ford.replace("Ford", "Mill").replace("1 hour", "8 hours");
    let words = |one: &str, two: &str| {
        format!(
            "## 00:00:00\n\nBefore.\n\n## 00:10:00\n\n{one}\nFirst sentence.\n\n{long}{two}\nSecond sentence.\n\n{long}"
        )
    };
    let replace = |shell: &mut Shell, text: &str| {
        std::fs::write(&marked, text).unwrap();
        shell.update(|root, _, cx| {
            root.app.sessions.simulate_recordings_read();
            cx.notify();
        });
    };
    let second = format!("id:marker-at-{}-1", recording.display());
    replace(&mut shell, &words(ford, ford));
    shell.click(&second);
    shell.settle();
    shell.capture("session-recording__26-second-marker__1200x800");
    let line = shell.bounds("Marker line").expect("the second marker");
    let column = shell.bounds("Recording text").unwrap();
    assert!(
        (line.top() - column.top()).abs() < px(1.0) && shown(&mut shell, "Second sentence."),
        "the second occurrence {line:?} opens at the top of the text {column:?}"
    );
    shell.scroll(
        column.center(),
        gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(200.0))),
        gpui::Modifiers::default(),
    );
    shell.settle();
    assert!(
        shell.bounds("Marker line").unwrap().top() > column.top() + px(50.0),
        "the reader keeps the DM’s own scroll"
    );
    let scrolled = shell.expect_bounds("Marker line", "the selected line");
    shell.click("Open audio");
    assert_eq!(
        shell.read(|root| root.opened_files.last().cloned()),
        crate::design::outcome::file_url(&recording),
        "the reader opens its own WAV"
    );
    shell.focus_window_again();
    assert_eq!(
        shell.bounds("Marker line"),
        Some(scrolled),
        "playback keeps the selected passage"
    );
    shell.click_at(scrolled.origin + gpui::point(px(2.), px(2.)));
    shell.press("ctrl-f");
    shell.type_text("Before");
    let first_part = shell.shows_text("1 of 1") && shell.shows_text("Before.");
    shell.press("ctrl-a");
    shell.type_text("sentence");
    let first = shell.shows_text("1 of 2");
    shell.press("enter");
    let second_match = shell.shows_text("2 of 2");
    shell.capture("session-recording__26-find__1200x800");
    shell.press("shift-enter");
    let previous = shell.shows_text("1 of 2");
    shell.press("escape");
    assert!(
        first_part
            && first
            && second_match
            && previous
            && shell.bounds("Marker line") == Some(scrolled),
        "Find follows both passages and returns to the original marker"
    );
    let raw = crate::processing::transcript_path(&recording);
    let old_raw = std::fs::read(&raw).unwrap();
    std::fs::write(
        &raw,
        "## 00:00:00\n\nFirst part.\n\n## 00:09:59\n\nNear the marker.\n",
    )
    .unwrap();
    shell.update_and_notify(|root| root.app.sessions.gv_read_made(3));
    assert!(
        shown(&mut shell, "Near the marker."),
        "raw opens at the closest time"
    );
    shell.update_and_notify(|root| root.app.sessions.gv_read_made(1));
    assert_eq!(
        shell.bounds("Marker line"),
        Some(scrolled),
        "the same marker at the same scroll position"
    );
    std::fs::write(&raw, old_raw).unwrap();
    shell.click("Back to recordings");
    shell.click("Final transcript");
    assert!(
        shown(&mut shell, "Before."),
        "an ordinary reading starts at its own top"
    );
    shell.click("Back to recordings");

    // Processing changes the same key's facts, order, or presence under an open reading.
    let before = shell.read(|root| root.app.timeline.events().len());
    for changed in [words(ford, &mill), words(&mill, &mill), words(&mill, "")] {
        replace(&mut shell, &words(&mill, ford));
        shell.click(&second);
        assert!(shell.bounds("Add this event to the Timeline").is_some());
        replace(&mut shell, &changed);
        assert!(
            shell.bounds("Add this event to the Timeline").is_none()
                && shown(&mut shell, "The recording changed."),
            "an old reading cannot add another suggestion"
        );
        shell.click("Back to recordings");
    }
    // A disk change can also land after the last frame, before the next refresh.
    replace(&mut shell, &words(&mill, ford));
    shell.click(&second);
    std::fs::write(&marked, words(ford, &mill)).unwrap();
    shell.click("Add this event to the Timeline");
    assert_eq!(shell.read(|root| root.app.timeline.events().len()), before);
    assert!(shown(&mut shell, "The recording changed."));
    shell.click("Back to recordings");
    replace(&mut shell, &words(&mill, ford));
    shell.click(&second);
    assert!(
        shell.shows_text("00:12:00 · Ford · 1 hour"),
        "Add names the suggested place and duration"
    );
    shell.click("Add this event to the Timeline");
    let key = serde_json::json!([
        shell.read_app(|app| app.sessions.gv_selected().unwrap()),
        recording.file_stem().unwrap().to_str().unwrap(),
        "00:12:00",
        "short_rest",
        "Camp",
        "Ford",
        "1 hour"
    ])
    .to_string();
    let event = shell
        .read(|root| {
            root.app
                .timeline
                .events()
                .iter()
                .find(|event| event.marker == key)
                .cloned()
        })
        .expect("the saved marker key");
    assert_eq!(
        (event.place.as_str(), event.duration.as_str()),
        ("Ford", "1 hour")
    );
    let disk = shell.read(|root| root.app.timeline.path().unwrap().to_path_buf());
    assert!(
        crate::timeline::parse(&std::fs::read_to_string(disk).unwrap())
            .unwrap()
            .iter()
            .any(|saved| saved.marker == key && saved.place == "Ford")
    );
    shell.click("Back to recordings");
    let offers = |shell: &mut Shell| {
        (
            shell.has_target("Add to Timeline: Camp (0)"),
            shell.has_target("Add to Timeline: Camp (1)"),
        )
    };
    let added = offers(&mut shell);
    shell.click("Undo add Camp");
    assert_eq!(
        (added, offers(&mut shell)),
        ((true, false), (true, true)),
        "only Ford was added, and Undo brings its own offer back"
    );
    replace(&mut shell, &original);
    let recap = crate::processing::summary_path(&recording);
    let saved_recap = std::fs::read(&recap).unwrap();
    std::fs::write(&recap, [0xff_u8]).unwrap();
    shell.click("Summary");
    for bytes in [b"  ".as_slice(), saved_recap.as_slice()] {
        shell.expect_no_target("Add to notes", "no text to add");
        assert!(!shown(&mut shell, "In notes") && shown(&mut shell, ".summary.md"));
        std::fs::write(&recap, bytes).unwrap();
        shell.click("Try again");
    }
    shell.expect_bounds("Add to notes", "the repaired summary has words");
    shell.click("Back to recordings");
    // The recording is processed again, with a warning, before the DM deletes it.
    shell.update_and_notify(|root| {
        root.app
            .sessions
            .simulate_job(crate::processing::Progress::Asking {
                pass: crate::processing::Pass::Review,
                seconds: 9,
            });
        root.app.sessions.simulate_job_end_warned(
            "The check returned nothing, so the clean transcript was not checked.",
        );
    });
    let path = shell
        .update(|root, _, _| {
            let app = &mut root.app;
            app.sessions
                .gv_recording_rows(&app.processing, &app.timeline)
                .first()
                .map(|row| row.path.display().to_string())
        })
        .expect("a recording");
    let menu = format!("id:recording-menu-button-{path}");
    let opened = shell.read(|root| root.opened_files.len());
    shell.click_through(&[&menu, "Open audio"]);
    assert_eq!(
        shell.read(|root| root.opened_files.get(opened).cloned()),
        crate::design::outcome::file_url(&recording),
        "Open audio names this WAV"
    );
    shell.click_through(&[&menu, "Show in folder"]);
    assert_eq!(
        shell.read(|root| root.opened_files.get(opened + 1).cloned()),
        crate::design::outcome::file_url(&recording),
        "Show in folder names this WAV"
    );
    shell.click(&menu);
    shell.click("Delete…");
    // Behind the dialog, the warned result keeps its texts and its marked events, one of them on
    // the timeline, and the stop's result is gone.
    for name in [
        "Summary",
        "Final transcript",
        "Raw transcript",
        "Events marked in this recording 2",
        "Add to Timeline: Wolves at the bridge (0)",
        "On the Timeline",
    ] {
        shell.expect_bounds(name, &format!("the recording shows {name:?}"));
    }
    assert!(!shell.read_app(|app| app.sessions.recording_saved_shown()));
    shell.capture("session-recording__35-recording-delete__1200x800");
    // At step 35, the party strip follows the last fight, and the rest on the Timeline comes after
    // it. (Words under the dialog are not `shown`: read the probe.)
    for name in ["Last fight", "On the Timeline"] {
        shell.expect_bounds(name, &format!("step 35 shows {name:?}"));
    }
    assert!(shell.read_app(|app| app.sessions.gv_confirm_delete().is_some()));
    // The shell's disk has a Trash: the dialog says the files go there, and asks no "for good".
    let texts = shell.texts();
    assert!(
        texts.iter().any(|(text, _)| text.contains("to the Trash."))
            && texts
                .iter()
                .any(|(text, _)| text.contains("summary") && text.contains("review, warning")),
        "the dialog says the recording goes to the Trash: {texts:?}"
    );
    assert!(!shell.has_target("Delete for good"));
    shell.click("Keep the recording");
    assert!(shell.read_app(|app| app.sessions.gv_confirm_delete().is_none()));
    assert_eq!(shell.read_app(|app| app.sessions.gv_recording_count()), 1);
    // A disk with no Trash: the dialog asks to delete for good, and says it cannot be undone.
    let trash = |data: Option<std::path::PathBuf>| {
        splat_campaign::file_batch::trash::set_test_trash(
            splat_campaign::file_batch::trash::TestTrash { data, top: None },
        );
    };
    trash(None);
    shell.click(&menu);
    shell.click("Delete…");
    let texts = shell.texts();
    assert!(
        texts
            .iter()
            .any(|(text, _)| text.contains("This disk has no Trash")
                && text.contains("for good. You cannot undo this.")),
        "the dialog says the delete is for good: {texts:?}"
    );
    assert!(shell.has_target("Delete for good"));
    shell.capture("session-recording__35-recording-delete-for-good__1200x800");
    shell.click("Keep the recording");
    assert_eq!(shell.read_app(|app| app.sessions.gv_recording_count()), 1);
    let data = std::path::Path::new(&path)
        .ancestors()
        .find(|folder| folder.join(".data").is_dir())
        .expect("the shell's data folder")
        .join(".data");
    trash(Some(data.clone()));
    // Process again replaces only what its dialog showed: a summary that a sync changes while
    // the dialog is open stays.
    shell.click(&menu);
    shell.click("Process again…");
    let summary = std::path::Path::new(&path).with_extension("summary.md");
    std::fs::write(&summary, "The synced summary.").expect("the synced summary");
    shell.click("Replace the results");
    assert_eq!(
        std::fs::read_to_string(&summary).ok().as_deref(),
        Some("The synced summary."),
        "a sync while the Process again dialog is open stays"
    );
    let failed = |shell: &mut Shell| {
        shell.read_app(|app| {
            app.sessions
                .alert_words()
                .any(|word| word == "Processing failed")
        })
    };
    assert!(failed(&mut shell), "the failed replacement raised an alert");
    let other = recording.with_file_name("Morning.wav");
    std::fs::copy(&recording, &other).unwrap();
    shell.update_and_notify(|root| root.app.sessions.simulate_recordings_read());
    shell.click("Process: Morning");
    assert!(
        crate::processing::summary_path(&other).exists() && failed(&mut shell),
        "processing a second WAV in the same session keeps the first WAV’s failure"
    );
    let other_menu = format!("id:recording-menu-button-{}", other.display());
    shell.click(&format!("id:recording-read-{}-0", other.display()));
    shell.click("Open in Session");
    shell.expect_unclipped(&menu);
    shell.click_through(&[&other_menu, "Delete…", "Delete recording"]);
    assert!(
        !other.exists() && failed(&mut shell),
        "a different deletion keeps the failure"
    );
    assert!(
        shell.read_app(|app| app.sessions.just_saved()),
        "deleting another WAV keeps the recent save"
    );
    shell.click("Show files");
    assert!(
        shell.has_text(
            |text| text.starts_with("Moved Morning.wav") && text.contains("Morning.summary.md")
        ),
        "the expanded report names the recording and its summary"
    );
    shell.expect_no_target("Show files", "this report is already expanded");
    // Delete removes the files as the dialog saw them: a summary that a sync changes after the
    // DM chose Delete stays, and the result names it.
    shell.click(&menu);
    shell.click("Delete…");
    assert!(summary.exists(), "the recording has a summary");
    std::fs::write(&summary, "The summary synced again.").expect("the synced summary");
    shell.click("Delete recording");
    let name = summary.file_name().unwrap().to_string_lossy();
    let audio = std::path::Path::new(&path)
        .file_name()
        .unwrap()
        .to_string_lossy();
    assert!(
        shell.has_text(|text| text.starts_with("Kept the changed summary")
            && text.contains("files to the Trash."))
    );
    assert!(shell.shows_text("Files kept"));
    shell.expect_unclipped("Show files");
    shell.click_through(&[&menu, "Show in folder"]);
    assert_eq!(
        shell.read(|root| root.opened_files.last().cloned()),
        crate::design::outcome::file_url(recording.parent().unwrap())
    );
    shell.click("Show files");
    // The expanded report names what moved (the audio first) and the kept summary, and only once.
    let (moved, kept) = (
        format!("Moved {audio}"),
        format!("to the Trash. Splat kept {name}: it changed on disk after you chose Delete."),
    );
    assert!(
        shell.has_text(|text| text.starts_with(&moved)
            && text.ends_with(&kept)
            && text.matches(&*name).count() == 1),
        "the result names what moved and the kept summary: {:?}",
        shell.texts()
    );
    assert_eq!(
        std::fs::read_to_string(&summary).ok().as_deref(),
        Some("The summary synced again."),
        "the synced summary stays"
    );
    assert!(!std::path::Path::new(&path).exists(), "the audio is gone");
    assert!(
        data.join("Trash/files").join(&*audio).exists(),
        "the audio is in the Trash"
    );
    assert!(!failed(&mut shell), "deleting the audio retired its alert");
    assert!(
        !shell.read_app(|app| app.sessions.just_saved()) && !shell.shows_text("Recording saved"),
        "the rail stops reporting the deleted WAV as saved"
    );
    shell.capture("session-recording__36-recording-delete-kept__1200x800");

    // An automatic stop leaves its reason beside that file. Only a current fault offers a retry.
    let mut shell = Shell::new("session-recorder-recovery", Seed::Campaign);
    new_session_on_page(&mut shell, "Camp");
    shell.click_through(&["Record", "Start recording"]);
    shell.choose_menu("Left panel view", "Recordings");
    shell.update_and_notify(|root| {
        root.app
            .sessions
            .simulate_recorder_health(Health::Stopped("device busy".to_owned()))
    });
    let retry = crate::gui::kit::probe::unique_name(|name| name.starts_with("Record again:"))
        .expect("the automatic stop offers Record again");
    shell.click(&retry);
    shell.expect_unclipped("Start recording");
    assert!(!shell.read_app(|app| app.sessions.recording()));
    shell.click_through(&["Start recording", "Stop recording"]);
    shell.expect_unclipped("Record this session");
    shell.expect_no_target(&retry, "the later recording resolved this retry");
    shell.expect_no_target("Show recordings", "the saved row is already open");
    assert!(shell.has_text(|text| text.starts_with("Reason: ") && text.contains("device busy")));
    // The recorder is optional. Without it, the header leads to a local explanation in Settings.
    shell.choose_menu("Left panel view", "Outline");
    shell.update_and_notify(|root| root.app.processing.simulate_no_recorder());
    shell.expect_unclipped("Recording settings");
    assert!(!shell.has_text(|text| text.contains("No recorder found.")));
    shell.click("Recording settings");
    let help = shell
        .text_bounds(|text| text.starts_with("No recorder found."))
        .expect("recorder help");
    assert!(
        help.bottom()
            < shell
                .expect_bounds("Speech service", "below the recorder")
                .top()
    );
    shell.capture("session-recorder-recovery__no-recorder__1200x800");

    // A note conflict keeps the Recordings panel during a live recording.
    let mut shell = Shell::new("session-recording-conflict", Seed::Campaign);
    let outside = external_sessions(&mut shell);
    new_session_on_page(&mut shell, "Night watch");
    shell.update_app(|app| app.processing.simulate_input("table.mic"));
    shell.click("Record");
    let storage = outside.path().join(crate::sessions::RECORDINGS);
    assert!(shell.has_text(|text| text.contains(&*storage.to_string_lossy())));
    shell.click("Copy recording folder");
    assert_eq!(shell.clipboard_text().as_deref(), storage.to_str());
    shell.click("Start recording");
    set_note(&mut shell, "Keep this draft.");
    shell.choose_menu("Left panel view", "Recordings");
    shell.update_and_notify(|root| {
        root.app.sessions.simulate_disk_change();
        root.app.sessions.flush();
    });
    assert!(shell.read_app(|app| app.sessions.gv_conflict()));
    shell.expect_unclipped("Stop recording");
    shell.expect_unclipped("Hide left panel");
    assert!(shell.shows_text("Waiting for sound"));
    let path = session_file(&mut shell);
    let disk = std::fs::read(&path).unwrap();
    let draft = note_words(&mut shell);
    shell.capture("session-recording__37-conflict-live__1200x800");
    shell.update_and_notify(|root| root.app.sessions.simulate_recorder_health(Health::Stalled));
    assert!(shell.has_text(|words| words.contains("stopped saving audio")));
    shell.capture("session-recording__38-conflict-stalled__1200x800");
    let stop_with_keyboard = |shell: &mut Shell| {
        let stop = shell.expect_unclipped("Stop recording");
        assert!(
            (0..80).any(|_| {
                shell.press("tab");
                crate::gui::kit::probe::focused()
                    .is_some_and(|(focus, _)| focus.contains(&stop.center()))
            }),
            "Tab reaches Stop without resolving the note or folder first"
        );
        shell.press("enter");
    };
    stop_with_keyboard(&mut shell);
    assert!(shell.read_app(|app| !app.sessions.recording() && app.sessions.gv_conflict()));
    let session = shell.selected_session().unwrap();
    let recordings = crate::sessions::list_recordings(outside.path(), session);
    assert!(matches!(recordings.as_slice(), [only] if only.path.starts_with(storage)));
    assert!(
        shell.update_app(|app| {
            let (_, context) = app
                .sessions
                .processing_context(session, &app.timeline)
                .expect("the open draft supplies the processing context");
            context.contains("Keep this draft.") && !context.contains("Written in Obsidian.")
        }),
        "the preview and job keep using the open draft in a conflict"
    );
    shell.click_through(&["Settings", "Recording and processing"]);
    assert!(shell.has_text(|words| words.contains("Recordings in the session folder")));

    // Neither consent nor a stalled restart settles the outstanding note conflict.
    shell.click_through(&["Recording input", "Desk microphone"]);
    shell.press("ctrl-s");
    shell.click("id:nav-Session");
    shell.click("Record");
    assert!(
        shell.has_text(|text| text.contains("Desk microphone")),
        "conflict consent names the saved device"
    );
    shell.click("Start recording");
    assert!(
        shell.read_app(|app| app.sessions.simulated_recording_input() == Some("desk.mic")),
        "consent starts the named device"
    );
    shell.update_and_notify(|root| {
        root.app.processing.set_input(Some("table.mic".into()));
        root.app.processing.save_settings();
        root.app.processing.set_input(Some("desk.mic".into()));
        root.app.sessions.simulate_recorder_health(Health::Stalled);
    });
    shell.click_starting("Record again:");
    assert!(
        shell.read_app(|app| app.sessions.simulated_recording_input() == Some("table.mic")),
        "restart uses the saved input despite unsaved settings"
    );
    shell.press("ctrl-shift-r");
    assert_eq!(
        shell.selected_session(),
        Some(session),
        "restart keeps the selected session"
    );
    assert_eq!(
        note_words(&mut shell),
        draft,
        "restart keeps the selected draft"
    );
    assert_eq!(
        std::fs::read(&path).unwrap(),
        disk,
        "restart keeps the outside edit"
    );

    // With the note gone, only its draft is shown. The header must still offer Stop.
    let mut shell = Shell::new("session-recording-missing", Seed::Campaign);
    new_session_on_page(&mut shell, "Evening");
    new_session(&mut shell, "Night watch");
    let file = session_file(&mut shell);
    shell.update_app(|app| app.processing.simulate_input("table.mic"));
    shell.click_through(&["Record", "Start recording"]);
    set_note(&mut shell, "Keep this draft.");
    shell.choose_menu("Left panel view", "Recordings");
    std::fs::remove_file(&file).unwrap();
    shell.update_and_notify(|root| {
        root.app.sessions.flush();
        root.app.sessions.scan_folder_now();
    });
    assert!(shell.read_app(|app| {
        matches!(
            app.sessions.gv_draft_state(),
            Some(crate::sessions::DraftState::Missing { .. })
        )
    }));
    shell.expect_unclipped("id:session-stop-recording");
    shell.capture("session-recording__39-missing-live__1200x800");
    shell.click("Stop recording");
    assert!(!shell.read_app(|app| app.sessions.recording()));

    // Moving the whole folder replaces even the Recordings panel with Edit session folder.
    let mut shell = Shell::new("session-recording-folder", Seed::Campaign);
    new_session_on_page(&mut shell, "Night watch");
    shell.update_app(|app| app.processing.simulate_input("table.mic"));
    shell.click_through(&["Record", "Start recording"]);
    shell.choose_menu("Left panel view", "Recordings");
    let file = session_file(&mut shell);
    let folder = file.parent().unwrap();
    std::fs::rename(folder, folder.with_file_name("Moved sessions")).unwrap();
    shell.update_and_notify(|root| root.app.sessions.refresh());
    shell.expect_unclipped("Edit session folder");
    shell.expect_unclipped("Stop recording");
    shell.capture("session-recording__40-folder-moved__1200x800");
    shell.update_and_notify(|root| root.app.sessions.simulate_recorder_health(Health::Stalled));
    assert!(shell.has_text(|words| words.contains("stopped saving audio")));
    shell.expect_no_target("Record again", "the session folder is missing");
    assert_eq!(crate::gui::kit::probe::find_all("Stop recording").len(), 1);
    assert!(
        !shell.has_text(|words| words.contains("Check the microphone")),
        "a moved folder needs one repair"
    );
    shell.capture("session-recording__41-folder-stalled__1200x800");
    stop_with_keyboard(&mut shell);
    assert!(!shell.read_app(|app| app.sessions.recording()));
    shell.expect_unclipped("Edit session folder");
    assert!(shell.has_text(|words| words.contains("check the Recordings folder")));
    assert!(!folder.exists());
    shell.capture("session-recording__42-folder-stopped__1200x800");

    // A sync can rename just the live WAV. Its new row does not own the recorder.
    let mut shell = Shell::new("session-recording-renamed", Seed::Campaign);
    new_session_on_page(&mut shell, "Night watch");
    shell.update_app(|app| app.processing.simulate_input("table.mic"));
    shell.click_through(&["Record", "Start recording"]);
    shell.choose_menu("Left panel view", "Recordings");
    let file = session_file(&mut shell);
    let session = shell.selected_session().unwrap();
    let recordings = crate::sessions::list_recordings(file.parent().unwrap(), session);
    assert_eq!(recordings.len(), 1);
    let original = &recordings[0].path;
    let renamed = original.with_file_name("table.wav");
    let bytes = std::fs::read(original).unwrap();
    std::fs::rename(original, &renamed).unwrap();
    shell.update_and_notify(|root| root.app.sessions.check_disk_now());
    assert!(shell.read_app(|app| app.sessions.gv_recording_count() == 1));
    shell.expect_unclipped("id:session-stop-recording");
    assert!(shell.shows_text("Waiting for sound"));
    shell.capture("session-recording__43-wav-renamed__1200x800");
    shell.click(&format!("id:recording-menu-button-{}", renamed.display()));
    shell.click("Delete…");
    shell.expect_no_target(
        "Delete recording",
        "the recorder may still be writing to this file",
    );
    shell.press("escape");
    shell.expect_bounds(
        "Stop recording first.",
        "the renamed WAV cannot be processed yet",
    );
    shell.expect_no_target(
        &format!("id:recording-reason-{}", renamed.display()),
        "the Stop instruction must not send the DM to Settings",
    );
    shell.update_and_notify(|root| root.app.sessions.simulate_recorder_health(Health::Stalled));
    assert!(shell.has_text(|words| words.contains("stopped saving audio")));
    shell.expect_no_target("Record again", "the live file is missing");
    shell.capture("session-recording__44-wav-stalled__1200x800");
    shell.click("World");
    stop_with_keyboard(&mut shell);
    assert!(!shell.read_app(|app| app.sessions.recording()));
    assert!(shell.has_text(|words| words.contains("could not verify the recording")));
    assert_eq!(std::fs::read(renamed).unwrap(), bytes);
    shell.capture("session-recording__45-wav-in-world__1200x800");
    shell.click("Session");
    assert!(shell.has_text(|words| words.contains("could not verify the recording")));
    shell.capture("session-recording__46-wav-stopped__1200x800");
}

#[test]
fn carry_whole_scenes_and_open_threads() {
    let mut shell = Shell::new("session-carry-tasks", Seed::Campaign);
    let rowan = crate::gui::pages::lookup::tests::world_entry(
        &mut shell,
        "NPCs/Rowan.md",
        "Rowan",
        "npc",
        "",
    );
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
    shell.click("Carry over");
    shell.click("Play session");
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
    shell.click("End play");
    shell.click("Not done: Ask Rowan");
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
    shell.click("Carry over");
    shell.click("Play session");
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

#[test]
fn session_carry_over_offered() {
    let mut shell = Shell::new("session-carry-over", Seed::Campaign);
    new_session_on_page(&mut shell, "The Road to the Burning Shrine");
    let words = note_words(&mut shell);
    set_note(
        &mut shell,
        &words
            .replace(
                "## What happened\n",
                "## What happened\n\nHobb the miller says the toll collectors have not been paid.\n\nThe ferry waits under [[Bridge Ambush]] at dawn.\n",
            )
            .replace(
                "## Open threads\n",
                "## Open threads\n\n- [ ] Who burned the ropes?\n",
            ),
    );
    shell.update_app(|app| app.sessions.flush());
    new_session(&mut shell, "The Crossing");
    shell.click("Plan");
    shell.capture("session-carry-over__01-carry-over-offered__1200x800");
    shell.expect_unclipped("Carry over");
    assert!(shell.shows_text("recap and 1 open thread"));
    assert!(
        shell.has_text(|line| line.contains("Choose Carry over")),
        "the empty plan points to the carry action"
    );
    // `Carry over` follows the preview's words on the Last time line, not the line's far end.
    let preview = shell.read_window(|window, _| {
        crate::gui::pages::trackers::measure::width(
            window,
            crate::gui::theme::Type::Small,
            "— Hobb the miller says the toll collectors have not been paid.",
        )
    });
    let link = shell.expect_bounds("id:last-time-link", "the Last time link");
    let carry = shell.bounds("Carry over").unwrap();
    let after = link.right() + preview + crate::gui::theme::L + crate::gui::theme::XS;
    assert!(
        carry.left() <= after + px(2.0),
        "Carry over follows the preview: at {:?}, the words end at {after:?}",
        carry.left()
    );
    // The DM's own recap names a session that is not there, and the notes embed the last
    // session's What happened by its link. The editor draws the embed under `From <session>`, and
    // offers nothing that rewrites the DM's own recap.
    let last = shell
        .read_app(|app| {
            app.sessions
                .gv_notes()
                .iter()
                .find(|note| note.title == "The Road to the Burning Shrine")
                .map(crate::sessions::Note::link)
        })
        .expect("the last session");
    // The DM's own recap names a session that is not there. Carry over, pressed, keeps it.
    let words = note_words(&mut shell);
    set_note(
        &mut shell,
        &words.replace(
            "## Recap of last time\n",
            "## Recap of last time\n\n![[My missing session#What happened]]\n",
        ),
    );
    shell.settle();
    shell.expect_unclipped("Carry over");
    assert!(shell.shows_text("1 open thread"));
    shell.click("Carry over");
    let carried = note_words(&mut shell);
    assert!(
        carried.contains("![[My missing session#What happened]]")
            && carried.contains("Who burned the ropes?"),
        "Carry over carries the thread and keeps the DM's own recap: {carried:?}"
    );
    // The notes embed the last session's What happened by its link. The editor draws the embed under
    // `From <session>`, its own words too, and offers nothing that rewrites the DM's recap.
    set_note(
        &mut shell,
        &carried.replace(
            "## What happened\n",
            &format!("## What happened\n\n![[{last}#What happened]]\n"),
        ),
    );
    shell.update_app(|app| app.sessions.flush());
    let names = crate::gui::kit::probe::names();
    assert!(
        names
            .iter()
            .any(|name| name.starts_with("id:") && name.contains("-from-")),
        "The editor draws the embed under its session's link: {names:?}"
    );
    assert!(
        names
            .iter()
            .any(|name| name.starts_with("The ferry waits under")),
        "The editor draws the embedded words: {names:?}"
    );
    shell.expect_no_target(
        "Update the link",
        "nothing offers to rewrite the DM's own recap",
    );
    // The window's Back and Forward go between the two sessions' notes. Words that could not
    // be saved hold the note: Forward refuses, and the history does not move, so The Crossing
    // stays ahead.
    let session = |shell: &mut Shell, title: &str| {
        shell.read_app(|app| {
            app.sessions
                .gv_notes()
                .iter()
                .find(|note| note.title == title)
                .map(|note| note.id)
        })
    };
    let road = session(&mut shell, "The Road to the Burning Shrine");
    let crossing = session(&mut shell, "The Crossing");
    let open = |shell: &mut Shell| shell.read_app(|app| app.sessions.selected());
    shell.press("alt-left");
    assert_eq!(open(&mut shell), road, "Alt+Left opens the last session");
    let hint = shell.update_app(|app| app.sessions.notes_hint());
    assert!(
        hint.contains("The Crossing") && hint.contains("Alt+Left"),
        "{hint}"
    );
    shell.press("ctrl-j");
    assert_eq!(open(&mut shell), crossing);
    shell.press("alt-left");
    assert_eq!(open(&mut shell), road);
    shell.press("alt-right");
    assert_eq!(open(&mut shell), crossing, "Alt+Right opens The Crossing");
    shell.press("alt-left");
    assert_eq!(open(&mut shell), road);
    let words = note_words(&mut shell);
    set_note(
        &mut shell,
        &format!("{words}\nWords during the conflict.\n"),
    );
    shell.update_and_notify(|root| {
        root.app.sessions.simulate_disk_change();
        root.app.sessions.flush();
    });
    shell.press("alt-right");
    assert_eq!(
        open(&mut shell),
        road,
        "Forward keeps the note whose words wait"
    );
    assert!(
        note_words(&mut shell).ends_with("Words during the conflict.\n"),
        "the words stay"
    );
    assert!(
        shell.update(|root, _, _| root
            .places
            .destination(crate::history::Step::Forward, &mut root.app)
            .is_some()),
        "the refused Forward kept The Crossing ahead"
    );

    let mut narrow = Shell::sized("session-long-link", Seed::Campaign, 960., 1080.);
    let title = "The Road to the Burning Shrine beyond the Grey Marches and the Salt Sea";
    new_session_on_page(&mut narrow, title);
    let from = narrow.selected_session();
    set_note(
        &mut narrow,
        "## What happened\n\nA bell rang.\n\n## Open threads\n\n- [ ] Find the bell.\n",
    );
    new_session(&mut narrow, "The crossing");
    narrow.press("ctrl-k");
    narrow.capture("session-carry-over__02-long-link__960x1080");
    let link = narrow.expect_unclipped(&format!("Session 1: {title}"));
    let carry = narrow.expect_unclipped("Carry over");
    assert!(
        link.right() < carry.left(),
        "a long title leaves Carry over in view"
    );
    narrow.click("id:last-time-link");
    assert_eq!(
        narrow.selected_session(),
        from,
        "the shortened link opens the full note"
    );
}

#[test]
fn recording_find_and_reprocess() {
    let views = crate::gui::harness::layouts("recording-passage", Seed::Campaign, |shell| {
        new_session_on_page(shell, "Night watch");
        shell.update_and_notify(|root| root.app.processing.simulate_keys());
        shell.click_through(&[
            "Record",
            "Start recording",
            "Stop recording",
            "Show recordings",
        ]);
        shell.click_starting("Process:");
        let path = shell.update_app(|app| {
            app.sessions
                .gv_recording_rows(&app.processing, &app.timeline)[0]
                .path
                .clone()
        });
        let marker = |place: &str| {
            format!(
                r#"<!-- splat:event kind="short_rest" at="00:12:00" title="Camp" place="{place}" duration="1 hour" -->"#
            )
        };
        let river = "Along the river.\n\n".repeat(80);
        std::fs::write(crate::processing::marked_path(&path), format!(
            "## 00:00:00\n\n{}\nFirst watch.\n\n## 00:10:00\n\n{river}{}\nSecond watch.\n\n{river}The ferry arrived.\n\n{river}",
            marker("Mill"), marker("Ford")
        )).unwrap();
        shell.update_and_notify(|root| root.app.sessions.simulate_recordings_read());
        shell.click_through(&["Final transcript", "Find in recording"]);
        shell.type_text("Camp");
        shell.press("enter");
        shell.capture_layout("recording-find");
        shell.click("Go to match");
        shell.capture_layout("recording-match");
        assert!(
            shell.shows_text("00:12:00 · Ford · 1 hour"),
            "Find opens the second Camp at the ford"
        );
        let marker_y = |shell: &mut Shell| {
            shell
                .bounds("Marker line")
                .map(|line| line.top() - shell.bounds("Recording text").unwrap().top())
        };
        let position = marker_y(shell).unwrap();
        let away = path.with_extension("away");
        std::fs::rename(&path, &away).unwrap();
        shell.update_and_notify(|root| root.app.sessions.simulate_recordings_read());
        assert!(
            !shell.has_target("Open audio"),
            "the missing WAV has no player link"
        );
        assert_eq!(
            marker_y(shell),
            Some(position),
            "missing audio keeps the selected passage"
        );
        std::fs::rename(&away, &path).unwrap();
        shell.update_and_notify(|root| root.app.sessions.simulate_recordings_read());
        shell.click("Add this event to the Timeline");
        assert!(
            shell.read_app(|app| app
                .timeline
                .events()
                .iter()
                .any(|event| event.place == "Ford")),
            "Add uses the matched marker"
        );
        shell.click("Find in recording");
        shell.press("ctrl-a");
        shell.type_text("ferry");
        shell.click("Go to match");
        shell.settle();
        assert!(
            shell
                .visible_words()
                .any(|words| words.contains("The ferry arrived.")),
            "the prose match is in view"
        );
        let height = shell.expect_unclipped("Recording text").size.height;
        shell.click("Back to recordings");
        shell.update_and_notify(|root| {
            root.app
                .processing
                .choose_service(crate::credentials::KeySlot::Llm, "Anthropic");
            root.app.processing.save_settings();
        });
        shell.capture_layout("recording-reprocess");
        shell.click("Save a key for Anthropic in Settings");
        let field = shell.bounds("Transcript and summary API key").unwrap();
        assert!(
            crate::gui::kit::probe::focused()
                .is_some_and(|(focus, _)| field.contains(&focus.center())),
            "the finished clip focuses the summary key"
        );
        shell.update_and_notify(|root| root.app.processing.simulate_keys());
        shell.click("id:nav-Session");
        let menu = shell.target_starting("id:recording-menu-button-");
        shell.click_through(&[&menu, "Process again…"]);
        assert!(
            shell.has_target("Replace the results"),
            "returning still requires replacement review"
        );
        shell.click("Not now");
        height
    });
    assert!(
        views.compact < views.desktop,
        "desktop shows more transcript"
    );
    assert!(views.desktop < views.full_4k, "4K shows more transcript");
}

#[test]
fn recording_shortcut_keeps_the_active_field_and_pending_choice() {
    let mut shell = Shell::new("recording-shortcut", Seed::Campaign);
    new_session_on_page(&mut shell, "Watch");
    shell.click_through(&["Record", "Start recording"]);
    shell.press("ctrl-k");
    shell.type_text("Ash");
    shell.press("ctrl-q");
    assert!(
        shell.has_target("Keep recording"),
        "recording holds the close prompt"
    );
    shell.press("ctrl-shift-r");
    shell.settle();
    shell.type_text("es");
    assert_eq!(
        shell.lookup_query(),
        "Ashes",
        "automatic close returns typing to Lookup"
    );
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
    assert!(
        !shell.read_app(|app| app.sessions.recording()),
        "Stop acts during composition"
    );
    shell.update(|_, window, cx| note.commit("fi", window, cx));
    shell.type_text("re");
    assert_eq!(
        note_words(&mut shell),
        "Forest fire",
        "Stop keeps the composition and typing focus"
    );
    shell.choose_menu("Left panel view", "Recordings");
    let menu = shell.update_app(|app| {
        format!(
            "id:recording-menu-button-{}",
            app.sessions
                .gv_recording_rows(&app.processing, &app.timeline)[0]
                .path
                .display()
        )
    });
    shell.click_through(&["Record", "Start recording", &menu, "Delete…"]);
    let pending = shell.read_window(|window, cx| window.focused(cx).unwrap());
    shell.press("ctrl-shift-r ctrl-shift-r");
    assert!(
        shell.read_window(|window, _| pending.is_focused(window)),
        "Stop leaves the confirmation focused"
    );
    assert!(
        shell.has_target("Keep the recording"),
        "Stop leaves deletion pending"
    );
    assert!(
        !shell.read_app(|app| app.sessions.recording()),
        "a repeated Stop cannot restart"
    );
}

#[test]
fn recording_retry_names_the_clip() {
    let views = crate::gui::harness::layouts("recording-clips", Seed::Campaign, |shell| {
        new_session_on_page(shell, "Night watch");
        shell.update_and_notify(|root| root.app.processing.simulate_keys());
        let fail = |shell: &mut Shell, reason: &str| {
            shell.update_and_notify(|root| {
                root.app
                    .sessions
                    .simulate_job(crate::processing::Progress::Asking {
                        pass: crate::processing::Pass::Review,
                        seconds: 9,
                    });
                root.app.sessions.simulate_job_end(Err(reason.into()));
            });
        };
        for _ in 0..2 {
            shell.click_through(&["Record", "Start recording", "Stop recording"]);
            fail(shell, "Service busy.");
        }
        shell.capture_layout("recording-failed");
        assert!(
            shell.shows_text("2026-01-01 19:00 (2)"),
            "the alert identifies the later same-minute clip"
        );
        fail(shell, crate::processing::CANCELLED);
        shell.capture_layout("recording-cancelled");
        assert!(
            shell.has_target("Continue processing: 2026-01-01 19:00 (2)"),
            "the cancelled retry names its clip for the keyboard"
        );
        shell.expect_unclipped("Note text").size.height
    });
    assert!(
        views.compact < views.desktop,
        "the retry leaves more draft on desktop"
    );
    assert!(
        views.desktop < views.full_4k,
        "the retry leaves more draft on 4K"
    );
}

#[test]
fn recording_banner_priority() {
    let mut shell = Shell::new("recording-banner-priority", Seed::Campaign);
    shell.click("Session");
    // Wait for the campaign's paused fight to be available in Encounters.
    expect_fights(&mut shell);
    // The first session's processing fails while the DM is there...
    new_session(&mut shell, "Failed processing");
    shell.update_and_notify(|root| {
        root.app.processing.simulate_keys();
        root.app.processing.simulate_input("table.mic");
    });
    let record = |shell: &mut Shell| {
        shell.click("Record");
        if shell.has_target("Start recording") {
            shell.click("Start recording");
        } else {
            shell.click("Switch and record");
        }
        shell.click("Stop recording");
        shell.choose_menu("Left panel view", "Recordings");
    };
    record(&mut shell);
    let failed = shell
        .update(|root, _, _| {
            let app = &mut root.app;
            app.sessions
                .gv_recording_rows(&app.processing, &app.timeline)
                .first()
                .map(|row| row.path.clone())
        })
        .expect("the failed recording");
    shell.update_and_notify(|root| {
        root.app
            .sessions
            .simulate_job(crate::processing::Progress::Asking {
                pass: crate::processing::Pass::Review,
                seconds: 42,
            });
        root.app.sessions.simulate_job_end(Err(
            "The transcript and summary service is busy. Wait, then choose Continue processing."
                .to_owned(),
        ));
    });
    let first_pass = crate::processing::cleaned_path(&failed);
    std::fs::write(&first_pass, "The corrected name is Millie.").unwrap();
    shell.update_and_notify(|root| root.app.sessions.simulate_recordings_read());
    shell.click("First pass (unchecked)");
    assert!(
        shell.has_text(|words| words.contains("The corrected name is Millie.")),
        "the reader shows the saved first pass that Continue sends"
    );
    shell.click("Back to recordings");
    // ...then the DM records another session and leaves it unprocessed.
    new_session(&mut shell, "Unprocessed recording");
    let second = shell.selected_session().unwrap();
    let second_note = session_file(&mut shell);
    record(&mut shell);
    shell.expect_bounds("Retry Session 1", "the retry names its session");
    assert!(shell.has_text(|text| text.contains("Wait, then choose Retry Session 1.")));
    assert_eq!(
        shell.read_app(|app| app.sessions.gv_recording_count()),
        1,
        "the open session has its unprocessed recording"
    );
    shell.expect_primary("Process");
    shell.click("id:retry-preview-0");
    assert!(
        shell.has_text(|words| words.contains("Session 1: Failed processing")
            && words.contains("Events the DM already recorded")),
        "retry previews the saved note of the failed recording"
    );
    shell.press("escape");
    shell.capture("recording-banner-priority__01-failed-elsewhere-with-unprocessed-row__1200x800");
    // The banner owns the earlier recording's complete transcript. The row below
    // it has fresh audio. Changing the saved service must update both disclosures.
    shell.update_and_notify(|root| {
        let settings = &mut root.app.processing;
        settings.choose_service(crate::credentials::KeySlot::Llm, "Anthropic");
        settings.save_settings();
    });
    let disclosure = |text: &str| {
        text.contains("api.anthropic.com")
            && text.contains("the recorded session’s name, notes and events")
            && text.contains("The audio is not sent again.")
    };
    assert!(
        shell.has_text(disclosure),
        "the retry names the new service, identifies the recorded session and excludes audio"
    );
    let fix = "Save a key for Anthropic in Settings";
    assert_eq!(
        crate::gui::kit::probe::find_all(fix).len(),
        2,
        "row and banner have the same repair link"
    );
    let transcript = crate::processing::transcript_path(&failed);
    let before = std::fs::read(&transcript).unwrap();
    shell.click("Retry Session 1");
    assert_eq!(std::fs::read(&transcript).unwrap(), before);
    assert!(
        shell.has_target("Retry Session 1"),
        "the blocked retry did not start"
    );
    shell.capture("recording-banner-priority__02-settings-blocked__1200x800");
    assert!(
        !shell.has_text(|words| words.contains("Wait, then choose")),
        "a missing key replaces stale wait advice"
    );
    shell.click("id:retry-settings-0");
    let field = shell.expect_unclipped("Transcript and summary API key");
    assert!(
        crate::gui::kit::probe::focused().is_some_and(|(focus, _)| field.contains(&focus.center()))
    );
    shell.click("id:nav-Session");
    shell.update_and_notify(|root| root.app.processing.simulate_keys());
    assert!(shell.has_text(disclosure));
    // An intact live WAV cannot block an earlier, unrelated upload. A moved one can.
    shell.click_through(&["Record", "Start recording"]);
    let live = shell.update_app(|app| {
        app.sessions
            .gv_recording_rows(&app.processing, &app.timeline)
            .into_iter()
            .find(|row| {
                matches!(
                    row.state,
                    crate::sessions::page::gpui_facade::RecordingState::Live(_)
                )
            })
            .unwrap()
            .path
    });
    let away = live.with_extension("moved");
    std::fs::rename(&live, &away).unwrap();
    shell.update_and_notify(|_| {});
    let blocked = shell.has_text(|words| words.contains("Stop recording first."));
    std::fs::rename(&away, &live).unwrap();
    shell.update_and_notify(|_| {});
    assert!(
        blocked && !shell.has_text(|words| words.contains("Stop recording first.")),
        "only a missing live WAV blocks retry on another clip"
    );
    // Continue processing makes only the results that are not there: a summary the DM wrote
    // while the banner waited stays byte for byte.
    let summary = failed.with_extension("summary.md");
    let own = "---\nsummary_model: \"test\"\n---\n\nThe DM’s own recap.\r\n";
    std::fs::write(&summary, own).expect("the DM’s summary");
    shell.click("Retry Session 1");
    assert_eq!(
        std::fs::read(&transcript).unwrap(),
        before,
        "the retry must ask before sending anything"
    );
    shell.click("Not now");
    assert!(
        shell.read_app(|app| app.sessions.recording()),
        "declining replacement keeps the other session recording"
    );
    shell.press("ctrl-shift-r");
    assert_eq!(
        std::fs::read_to_string(&summary).ok().as_deref(),
        Some(own),
        "Continue processing keeps the DM’s summary byte for byte"
    );

    // A cancelled replacement has the same risk, even when the banner is on another page.
    shell.update_and_notify(|root| {
        root.app
            .sessions
            .simulate_job(crate::processing::Progress::Asking {
                pass: crate::processing::Pass::Review,
                seconds: 9,
            });
        root.app
            .sessions
            .simulate_job_end(Err(crate::processing::CANCELLED.into()));
    });
    shell.click("World");
    assert!(
        shell.read_app(|app| app
            .sessions
            .gv_banner(&app.processing)
            .unwrap()
            .messages
            .iter()
            .any(
                |message| matches!(message.tone, crate::design::Tone::Warning)
                    && message.words.contains("cancelled")
            )),
        "cancellation stays a warning outside Recordings"
    );
    shell.click("Review replacement…");
    std::fs::write(&summary, "Changed during confirmation.").unwrap();
    shell.click("Replace the results");
    assert_eq!(
        std::fs::read_to_string(&summary).unwrap(),
        "Changed during confirmation."
    );

    // The other session has no summary. Its retry should complete without opening it.
    let first = shell.selected_session().unwrap();
    let pending = shell.update(|root, _, cx| {
        let app = &mut root.app;
        app.sessions.open(second);
        app.sessions
            .simulate_job(crate::processing::Progress::Asking {
                pass: crate::processing::Pass::Clean,
                seconds: 9,
            });
        app.sessions
            .simulate_job_end(Err(crate::processing::CANCELLED.into()));
        let clip = app
            .sessions
            .gv_recording_rows(&app.processing, &app.timeline)[0]
            .path
            .clone();
        app.sessions.open(first);
        cx.notify();
        crate::processing::summary_path(&clip)
    });
    // Sync replaces the note after the retry banner has drawn. Neither a different
    // session at the old path nor a missing file can supply the request.
    let saved = std::fs::read_to_string(&second_note).unwrap();
    let name = second_note.file_name().unwrap().to_string_lossy();
    let other = format!("---\nsession_id: {first}\n---\n\nAnother session’s words.\n");
    std::fs::write(&second_note, other).unwrap();
    let _ = crate::processing::take_simulated_context();
    shell.click("Retry Session 2");
    assert_eq!(
        crate::processing::take_simulated_context(),
        None,
        "a replacement note must not reach the worker"
    );
    assert!(
        shell
            .has_text(|words| words.contains(&format!("{name} no longer belongs to this session"))),
        "the retry names the replaced note"
    );
    shell.capture("recording-banner-priority__03-note-replaced__1200x800");
    shell.click("id:retry-preview-0");
    assert!(
        !shell.has_text(|words| words.contains("Another session’s words.")),
        "the preview must not show the replacement note"
    );
    std::fs::remove_file(&second_note).unwrap();
    shell.click("Retry Session 2");
    assert_eq!(
        crate::processing::take_simulated_context(),
        None,
        "a missing note must not start an empty request"
    );
    assert!(
        shell.has_text(|words| words.contains(&format!("cannot find {name}"))),
        "the retry names the missing note"
    );
    shell.capture("recording-banner-priority__04-note-missing__1200x800");
    // A folder scan can remove the session from the list while Retry stays on screen.
    shell.update_and_notify(|root| root.app.sessions.refresh());
    shell.click("Retry Session 2");
    assert!(
        shell.has_text(|words| words.contains(&format!("cannot open {name}"))),
        "the retry keeps the last known path after a scan"
    );
    std::fs::write(&second_note, &saved).unwrap();
    shell.update_and_notify(|root| root.app.sessions.refresh());
    std::fs::write(
        &second_note,
        format!("{saved}\n## Return\nThe ferryman is back.\n"),
    )
    .unwrap();
    shell.click("Retry Session 2");
    assert!(
        crate::processing::take_simulated_context()
            .is_some_and(|words| words.contains("The ferryman is back.")),
        "retry reads the restored note again"
    );
    assert!(
        pending.is_file()
            && !shell.has_target("Retry Session 2")
            && shell.selected_session() == Some(first)
            && std::fs::read_to_string(&summary).unwrap() == "Changed during confirmation.",
        "retry finishes the other session’s clip and leaves the open one alone"
    );

    // The processing job outlives its session file. Closing still stops that job.
    shell.update(|root, _, cx| {
        let sessions = &mut root.app.sessions;
        sessions.simulate_job(crate::processing::Progress::Asking {
            pass: crate::processing::Pass::Review,
            seconds: 9,
        });
        std::fs::remove_file(&sessions.gv_selected_note().unwrap().path).unwrap();
        sessions.refresh();
        cx.notify();
    });
    assert!(shell.read(|root| root.app.sessions.processing_label().is_none()));
    shell.press("ctrl-q");
    assert!(
        shell.bounds("Keep processing").is_some(),
        "a running job counts even when its note is gone"
    );
}

/// Both drafts can be compared and copied without taking the other file’s words.
#[test]
fn template_conflict_layout() {
    let views = crate::gui::harness::layout(
        "template-conflict",
        Seed::Campaign,
        |shell| {
            new_session_on_page(shell, TITLE);
            shell.click_through(&["Templates", "New template"]);
            shell.type_text("Journey");
            shell.press("ctrl-s");
            let file = shell.update_app(|app| app.sessions.gv_template().unwrap().file.unwrap().0);
            shell.click("Template text");
            shell.press("ctrl-end");
            shell.type_text("The road forks.");
            let original = std::fs::read_to_string(&file).unwrap();
            std::fs::write(
                file,
                format!(
                    "{original}
A new crossing."
                ),
            )
            .unwrap();
            shell.update_and_notify(|root| {
                root.app.sessions.gv_save_template();
                root.app.sessions.simulate_conflict();
            });
            shell.click("Compare changes");
        },
        |shell| {
            let room = shell.expect_unclipped("Template comparison").size;
            shell.expect_unclipped("Template text");
            assert!(shell.has_text(|line| line.contains("Template “Journey” changed on disk.")));
            let (mine, outside) = shell.read_app(|app| {
                let (_, mine, outside) = app.sessions.gv_conflict_texts(true).unwrap();
                (mine, outside)
            });
            assert!(mine.contains("The road forks.") && outside.contains("A new crossing."));
            shell.click("Copy my draft");
            assert_eq!(shell.clipboard_text().as_deref(), Some(mine.as_ref()));
            shell.click("Use disk version");
            assert!(shell.read_app(|app| {
                app.sessions.gv_conflict() && app.sessions.gv_conflict_texts(true).is_none()
            }));
            shell.click("Notes changed");
            let note = note_words(shell);
            shell.click("Copy my draft");
            assert_eq!(shell.clipboard_text(), Some(note));
            room
        },
    );
    assert!(
        views.narrow.height >= views.minimum.height && views.tall.height >= views.desktop.height
    );
    assert!(views.desktop.width > views.narrow.width && views.full_4k.width >= views.tall.width);
}

/// A failed note and template both retry. A second failure leaves that draft alone.
#[test]
fn close_retries_the_note_and_template() {
    for (w, h) in [
        SMALL,
        (960.0, 1080.0),
        (1200.0, 800.0),
        (1920.0, 1080.0),
        (1920.0, 2160.0),
        (3840.0, 2160.0),
    ] {
        let mut shell =
            Shell::with_size("session-close-drafts", Seed::Campaign, size(px(w), px(h)));
        shell.click("Session");
        new_session(&mut shell, TITLE);
        let note = shell.read(|root| root.app.sessions.gv_selected_note().unwrap().path.clone());
        shell.click("Templates");
        shell.click("New template");
        shell.type_text("Journey");
        assert!(shell.shows_text("Will create Templates/Journey.md"));
        shell.press("ctrl-s");
        let template = shell
            .update(|root, _, _| root.app.sessions.gv_template())
            .and_then(|view| view.file.map(|(path, ..)| path))
            .expect("the template file");
        shell.click("Template text");
        shell.press("ctrl-end");
        let mark = "<!-- splat:check journey=j-1 at=12 sum=9f3a -->";
        shell.insert_text(&format!("{mark}\n\n"));
        // A capture saves pending changes. Leave the last words for the close retry.
        shell.capture(&format!("session-template__01-edit__{w}x{h}"));
        shell.type_text("A future journey.");
        assert!(
            shell.shows_text("Session {{number}}: {{title}}") && shell.shows_text("⋯"),
            "the template draws the title and folds the comment above the edited paragraph"
        );
        set_note(&mut shell, "The party arrived.");
        let closes = shell.update(|root, window, cx| {
            root.app.sessions.gv_fail_note_writes(Some(28));
            splat_content_ui::note_draft::FAILING_WRITES.with(|code| {
                code.set(Some(28));
                let closes = root.should_close(window, cx);
                code.set(None);
                closes
            })
        });
        assert!(!closes);
        assert!(
            shell.bounds("Save and close").is_some(),
            "both failed drafts can retry"
        );
        assert!(
            shell.has_text(
                |text| text.starts_with("Disk is full.") && text.contains("Free some space")
            )
        );
        shell.expect_unclipped("Template “Journey” is not saved.");
        shell.expect_unclipped("Notes in “Session 1: Ash on the Road” are not saved.");
        shell.capture(&format!("session-close__01-retry__{w}x{h}"));
        let later = shell.expect_unclipped("Keep drafts and close");
        let stay = shell.expect_unclipped("Stay here");
        let edit = shell.expect_unclipped("Keep editing in Session");
        let save = shell.expect_unclipped("Save and close");
        let lose = shell.expect_unclipped("Close and lose changes");
        assert!(
            stay.right() < edit.left()
                && edit.right() < later.left()
                && later.right() < save.left()
                && save.right() < lose.left(),
            "the close choices stay in order: {stay:?} {edit:?} {later:?} {save:?} {lose:?}"
        );
        shell.press("escape");
        shell.click("Notes not saved");
        assert!(!shell.read_app(|app| app.sessions.gv_templates_shown()));
        shell.click("Template not saved");
        assert!(shell.read_app(|app| app.sessions.gv_templates_shown()));
        assert!(shell.has_text(|line| line.contains("Template “Journey” was not saved.")));
        assert!(!shell.update(|root, window, cx| {
            splat_content_ui::note_draft::FAILING_WRITES.with(|code| {
                code.set(Some(28));
                let close = root.should_close(window, cx);
                code.set(None);
                close
            })
        }));
        assert!(
            !std::fs::read_to_string(&template)
                .unwrap()
                .contains("A future journey."),
            "the template still needs the retry"
        );
        shell.click("Save and close");
        assert!(shell.bounds("Keep editing").is_some());
        assert!(shell.shows_text(&format!(
            "Saved “{}”.",
            template.file_name().unwrap().to_string_lossy()
        )));
        assert!(
            shell.has_text(|line| line.starts_with("Notes in ") && line.contains("Disk is full."))
        );
        assert!(
            std::fs::read_to_string(&template)
                .unwrap()
                .contains("A future journey.")
        );
        assert_eq!(
            std::fs::read_to_string(&template).unwrap(),
            format!("# Session {{{{number}}}}: {{{{title}}}}\n\n{mark}\n\nA future journey."),
            "the saved template keeps the placeholders and the whole folded comment"
        );
        assert!(
            !std::fs::read_to_string(&note)
                .unwrap()
                .contains("The party arrived.")
        );
        shell.click("Keep editing");
        assert!(shell.bounds("Note text").is_some(), "the failed note opens");
        shell.press("ctrl-q");
        shell.update(|root, _, _| root.app.sessions.gv_fail_note_writes(None));
        assert!(shell.click_to_close("Save and close"));
        assert!(
            std::fs::read_to_string(&note)
                .unwrap()
                .contains("The party arrived.")
        );
    }
}

// Interaction tests: the main flows, driven through presses and keys.

/// Escape keeps unfinished forms. Rename and date edits stay beside the draft.
#[test]
fn form_creates_cancels_and_edits() {
    let mut shell = Shell::new("session-form-flow", Seed::Campaign);
    shell.block_campaign_drafts();
    shell.click_through(&["Session", "New session"]);
    assert!(shell.read_app(|app| app.sessions.gv_form_open()));
    assert!(shell.has_text(|line| line.contains("Start under “Plan for tonight”")));
    let cancel = shell.expect_unclipped("Cancel");
    let create = shell.expect_unclipped("Create session");
    assert!(cancel.right() < create.left());
    shell.type_text(TITLE);
    shell.replace_in("Number", " 12 ");
    assert!(shell.has_text(|line| line.starts_with("Will create Session 12 ")));
    shell.replace_in("Number", "1");
    shell.replace_in("Date", "2026-02-29");
    shell.press("enter");
    assert!(shell.shows_text("Enter a valid date as YYYY-MM-DD."));
    assert_eq!(
        shell.update_app(|app| app.sessions.gv_form().unwrap().date),
        "2026-02-29"
    );
    shell.replace_in("Date", "2024-03-01");
    shell.press("down");
    assert_eq!(
        shell.update_app(|app| app.sessions.gv_form().unwrap().date),
        "2024-02-29"
    );
    shell.press("up");
    assert_eq!(
        shell.update_app(|app| app.sessions.gv_form().unwrap().date),
        "2024-03-01"
    );
    let preview = shell
        .text_bounds(|word| word.starts_with("Will create "))
        .unwrap();
    assert!(preview.bottom() <= shell.expect_unclipped("Discard draft").top());
    shell.press("escape");
    assert!(
        !shell.read_app(|app| app.sessions.gv_form_open()),
        "Escape leaves the form"
    );
    shell.click("New session");
    assert_eq!(
        shell.update_app(|app| app.sessions.gv_form().unwrap().title),
        TITLE
    );
    shell.press("ctrl-s");
    assert_eq!(
        selected_label(&mut shell).as_deref(),
        Some("Session 1: Ash on the Road")
    );
    let template = note_words(&mut shell);
    shell.type_text("Find Mara");
    assert_eq!(
        note_words(&mut shell),
        template.replace(
            "## Plan for tonight\n\n",
            "## Plan for tonight\n\nFind Mara\n\n"
        ),
        "the first words go into the plan and leave the title alone"
    );
    shell.press("ctrl-z");
    assert_eq!(note_words(&mut shell), template);
    let id = shell.selected_session();
    shell.click("Rename session");
    shell.press("ctrl-a");
    shell.type_text("The Crossing");
    shell.click("Save session");
    assert_eq!(
        selected_label(&mut shell).as_deref(),
        Some("Session 1: The Crossing")
    );
    shell.click("Rename session");
    shell.replace_in("Number", "7");
    shell.press("enter");
    assert_eq!(shell.selected_session(), id);
    assert_eq!(
        selected_label(&mut shell).as_deref(),
        Some("Session 7: The Crossing")
    );
    let path = shell.read(|root| root.app.sessions.gv_selected_note().unwrap().path.clone());
    shell.click("Edit date");
    shell.expect_unclipped("Session picker");
    shell.expect_no_target("Session title", "editing a date keeps the title as it was");
    shell.replace_in("Date", "2026-13-40");
    shell.press("enter");
    assert_eq!(
        shell.update_app(|app| app.sessions.gv_form().unwrap().date),
        "2026-13-40"
    );
    assert!(shell.shows_text("Enter a valid date as YYYY-MM-DD."));
    shell.replace_in("Date", "2026-03-03");
    assert!(
        shell.shows_text("Note saved"),
        "only the note body is saved"
    );
    let save = shell.expect_unclipped("Save session");
    assert!(
        shell
            .texts()
            .iter()
            .any(|(words, at)| words == "Ctrl+S" && save.contains(&at.center()))
    );
    let before = std::fs::read_to_string(&path).unwrap();
    assert!(!before.contains("2026-03-03"));
    shell.press("ctrl-s");
    assert!(!shell.read_app(|app| app.sessions.gv_form_open()));
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("2026-03-03")
    );
    shell.click("Edit date");
    shell.press("ctrl-a");
    shell.type_text("wrong");
    shell.press("ctrl-s");
    shell.press("escape");
    assert!(!shell.read_app(|app| app.sessions.gv_form_open()));
    shell.expect_unclipped("2026-03-03 · Unsaved date");
    shell.click("Rename session");
    shell.replace_in("Session title", "Mountain pass");
    shell.press("ctrl-k");
    shell.click("Date");
    shell.press("escape");
    assert!(!shell.read_app(|app| app.sessions.gv_form_open()));
    assert!(shell.lookup_open());
    shell.press("escape");
    shell.click("Edit date");
    assert_eq!(
        shell.update_app(|app| app.sessions.gv_form().unwrap().date),
        "wrong"
    );
    assert_eq!(
        shell.update_app(|app| app.sessions.gv_form().unwrap().title),
        "Mountain pass"
    );
    shell.click("Cancel");
    shell.click("Undo discard of details for Session 7: The Crossing");
    let restored = shell.update_app(|app| app.sessions.gv_form().unwrap());
    assert_eq!(restored.title, "Mountain pass");
    assert_eq!(restored.date, "wrong");
    shell.replace_in("Session title", "The Crossing");
    shell.press("ctrl-q");
    assert!(shell.bounds("Save and close").is_none());
    shell.press("escape");
    shell.click("Date");
    shell.press("ctrl-a");
    shell.type_text("2026-03-04");
    shell.press("ctrl-q");
    assert!(
        shell.bounds("Save and close").is_some(),
        "valid session details have a Save on close"
    );
    let before = std::fs::read_to_string(&path).unwrap();
    let outside = before.replace("The Crossing", "The Spire");
    std::fs::write(&path, &outside).unwrap();
    shell.click("Save and close");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), outside);
    assert!(shell.bounds("Keep editing").is_some());
    std::fs::write(&path, before).unwrap();
    assert!(shell.click_to_close("Save and close"));
    assert!(
        std::fs::read_to_string(path)
            .unwrap()
            .contains("2026-03-04")
    );
}

#[test]
fn resume_the_chosen_session_form() {
    let mut shell = Shell::sized("session-form-resume", Seed::Campaign, 960., 640.);
    shell.block_campaign_drafts();
    new_session_on_page(&mut shell, "Mill");
    shell.click("Edit date");
    shell.replace_in("Date", "2026-05-01");
    shell.press("escape");
    new_session(&mut shell, "Ford");
    shell.click("New session");
    shell.type_text("Tower");
    shell.press("escape");
    shell.click("Edit date");
    shell.replace_in("Date", "2026-05-02");
    shell.press("ctrl-q");
    shell.click("The new session “Tower” is not made yet.");
    shell.type_text("s");
    let form = |shell: &mut Shell| {
        shell.update_app(|app| {
            let form = app.sessions.gv_form().unwrap();
            (form.title, form.date)
        })
    };
    assert_eq!(
        form(&mut shell).0,
        "Towers",
        "close returns focus to the unfinished title"
    );
    shell.press("ctrl-q");
    shell.click("Changes to “Session 2: Ford” are not saved.");
    assert_eq!(
        form(&mut shell),
        ("Ford".into(), "2026-05-02".into()),
        "close opens the untouched sibling"
    );
    let path = shell.read_app(|app| app.ui_store.draft_path(app.campaigns.active_id()).unwrap());
    std::fs::remove_dir(path).unwrap();
    shell.update_and_notify(|root| root.checkpoint());
    shell.click("id:rail-saved-drafts-trigger");
    shell.capture("session-form-resume__menu__960x640");
    shell.click("Resume Session 1: Mill");
    shell.press("up");
    assert_eq!(
        form(&mut shell),
        ("Mill".into(), "2026-05-02".into()),
        "date focus follows Mill"
    );
    shell.click_through(&["id:rail-saved-drafts-trigger", "Resume New session"]);
    assert_eq!(
        form(&mut shell).0,
        "Towers",
        "the draft menu keeps the parked title"
    );
}

/// Line endings are not words: a note file with `\r\n` reads as its `\n` twin and draws the same
/// document; reading and walking it ask for no save and leave its bytes; one typed letter saves
/// the whole file, head too, with `\n`; a paste with `\r\n` puts no `\r` in the words.
#[test]
fn a_crlf_note_reads_as_its_twin_and_saves_with_lf() {
    let mut shell = Shell::new("session-note-crlf", Seed::Campaign);
    new_session_on_page(&mut shell, TITLE);
    let path = session_file(&mut shell);
    let drawn =
        |shell: &mut Shell| shell.update(|root, _, cx| page_note_handle(root).drawn_stops(cx));
    let clean = |shell: &mut Shell| {
        shell.read_app(|app| {
            matches!(
                app.sessions.gv_draft_state(),
                Some(crate::sessions::DraftState::Clean)
            )
        })
    };
    // The new note's words are saved first: the draft holds what the file holds.
    shell.click("Note text");
    shell.press("ctrl-s");
    let lf = std::fs::read_to_string(&path).expect("the note's file");
    assert!(lf.contains('\n') && !lf.contains('\r') && !lf.contains('Q'));
    let (lf_words, lf_drawn) = (note_words(&mut shell), drawn(&mut shell));
    // The same note with `\r\n`, from outside Splat: the clean draft follows it.
    let crlf = lf.replace('\n', "\r\n");
    std::fs::write(&path, &crlf).expect("the outside edit");
    shell.update_and_notify(|root| root.app.sessions.check_disk_now());
    assert_eq!(
        note_words(&mut shell),
        lf_words,
        "the words read as the twin's"
    );
    assert_eq!(drawn(&mut shell), lf_drawn, "the same drawn document");
    let state = shell.read_app(|app| app.sessions.gv_draft_state().cloned());
    assert!(clean(&mut shell), "loading asks for no save: {state:?}");
    // A walk through the note, and time for an autosave: no save, the file's bytes stay.
    shell.click("Note text");
    shell.press("ctrl-home down down up right end ctrl-end");
    shell.wait(std::time::Duration::from_secs(5));
    assert!(clean(&mut shell), "a walk asks for no save");
    assert_eq!(
        std::fs::read(&path).expect("the note's file"),
        crlf.as_bytes(),
        "the file's bytes are as they were"
    );
    // One letter: the whole file is written with `\n`, its head too.
    shell.type_text("Q");
    shell.press("ctrl-s");
    let saved = std::fs::read_to_string(&path).expect("the note's file");
    assert_eq!(
        saved.replace('Q', ""),
        lf,
        "the twin's words and the letter"
    );
    // A paste with `\r\n`.
    shell.update(|_, _, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
            "Ford\r\nMill\rTower".into(),
        ));
    });
    shell.press("ctrl-v");
    let words = note_words(&mut shell);
    assert!(
        words.contains("Ford\nMill\nTower") && !words.contains('\r'),
        "a paste puts no \\r in the words: {words:?}"
    );
}

/// Words typed into the note save at Ctrl+S, and reach the file.
#[test]
fn note_typing_saves_at_ctrl_s() {
    let mut shell = Shell::new("session-note-typing", Seed::Campaign);
    new_session_on_page(&mut shell, TITLE);
    shell.click("Note text");
    shell.press("ctrl-end");
    let start = note_words(&mut shell);
    shell.press("ctrl-k escape");
    let note = note_handle(&mut shell);
    assert!(
        shell.update(|_, window, cx| note.focused(window, cx)),
        "closing Lookup returns to this session's draft"
    );
    shell.press("ctrl-alt-4 ctrl-alt-3");
    assert!(
        shell.update(|_, window, cx| note.focused(window, cx)),
        "page shortcuts return to this session's draft"
    );
    shell.type_text("Wolves at the ford.");
    // One key after a step of the run is one Undo step, with the paragraph break the page adds
    // for it; a second Ctrl+Z takes back only what the DM typed.
    let before_letter = note_words(&mut shell);
    shell.update_and_notify(|root| root.app.sessions.after_a_step_back_to_note(false));
    shell.type_text("O");
    assert!(note_words(&mut shell).contains("Wolves at the ford.\n\nO"));
    shell.press("ctrl-z");
    assert_eq!(
        note_words(&mut shell),
        before_letter,
        "one Ctrl+Z takes back the letter and its break"
    );
    // A word typed without a pause: the break and the whole word are one Undo step, and
    // Ctrl+Y gives both back.
    let step = |shell: &mut Shell| {
        shell.update_and_notify(|root| root.app.sessions.after_a_step_back_to_note(false));
    };
    step(&mut shell);
    shell.type_then_press_unsettled("Pine", "ctrl-s");
    let pine = note_words(&mut shell);
    assert!(
        pine.contains("Wolves at the ford.\n\nPine"),
        "the break goes before a word typed after a step: {pine:?}"
    );
    shell.press("ctrl-z");
    assert_eq!(
        note_words(&mut shell),
        before_letter,
        "one Ctrl+Z takes back a word and its break"
    );
    shell.press("ctrl-y");
    assert_eq!(
        note_words(&mut shell),
        pine,
        "Ctrl+Y gives back the word with its break"
    );
    shell.press("ctrl-z");
    // Enter as the first key is its own line break: nothing goes before it.
    step(&mut shell);
    shell.press("enter");
    assert_eq!(
        note_words(&mut shell),
        before_letter.replace("Wolves at the ford.", "Wolves at the ford.\n"),
        "Enter after a step adds one line"
    );
    shell.press("ctrl-z");
    assert_eq!(note_words(&mut shell), before_letter);
    // Formatting after a step waits for words. The break and both marks belong to the
    // word's Undo, including when its letters arrive separately.
    step(&mut shell);
    shell.press("ctrl-b");
    assert_eq!(note_words(&mut shell), before_letter, "no empty rule");
    shell.press("ctrl-b");
    assert_eq!(note_words(&mut shell), before_letter, "no break on cancel");
    shell.press("ctrl-b");
    shell.type_text("F");
    shell.type_text("ord");
    let ford = "Wolves at the ford.";
    assert_eq!(
        note_words(&mut shell),
        before_letter.replacen(ford, "Wolves at the ford.\n\n**Ford**", 1),
        "the break goes before the bold word"
    );
    shell.press("ctrl-z");
    assert_eq!(
        note_words(&mut shell),
        before_letter,
        "one Ctrl+Z takes back the word, marks and break"
    );
    // Backspace as the first key is an edit, not typed words: it goes through unchanged, and
    // the pending break ends with it.
    step(&mut shell);
    shell.press("backspace");
    assert_eq!(
        note_words(&mut shell),
        before_letter.replace("Wolves at the ford.", "Wolves at the ford"),
        "Backspace after a step deletes one character"
    );
    shell.type_text(".");
    assert_eq!(
        note_words(&mut shell),
        before_letter,
        "the break ended with the Backspace"
    );
    shell.press("ctrl-z ctrl-z");
    assert_eq!(note_words(&mut shell), before_letter);
    shell.press("ctrl-z");
    assert_eq!(
        note_words(&mut shell),
        start,
        "a second Ctrl+Z takes back only what the DM typed"
    );
    // Issue 984 on the page: Enter makes the next item of a list, an empty box after a task,
    // and ends the list on its empty item, each one Ctrl+Z. After a step of the run, Enter in a
    // list goes on with it, and no break goes before it (A7).
    shell.press("ctrl-end enter enter");
    let fresh = note_words(&mut shell);
    shell.type_text("- Rope");
    shell.press("enter");
    assert_eq!(
        note_words(&mut shell),
        format!("{fresh}- Rope\n- "),
        "Enter makes the next item"
    );
    shell.type_text("[x] Tar");
    shell.press("enter");
    shell.type_text("Oars");
    let listed = format!("{fresh}- Rope\n- [x] Tar\n- [ ] Oars");
    assert_eq!(
        note_words(&mut shell),
        listed,
        "a task's next item has an empty box"
    );
    step(&mut shell);
    shell.press("enter");
    let next = format!("{listed}\n- [ ] ");
    assert_eq!(
        note_words(&mut shell),
        next,
        "after a step, Enter in a list makes its next item, with no break"
    );
    shell.press("enter");
    assert_eq!(
        note_words(&mut shell),
        format!("{listed}\n"),
        "Enter on the empty item ends the list"
    );
    shell.press("ctrl-z");
    assert_eq!(
        note_words(&mut shell),
        next,
        "one Ctrl+Z gives the item back"
    );
    shell.press("ctrl-z");
    assert_eq!(
        note_words(&mut shell),
        listed,
        "one Ctrl+Z takes the item back"
    );
    // Ctrl+B on a selection in a block that was drawn, then opened: strong marks around it,
    // and one Ctrl+Z takes them back.
    shell.press("ctrl-home");
    let rope = listed.find("Rope").expect("the item");
    let note = note_handle(&mut shell);
    shell.update(move |_, window, cx| {
        note.select(rope..rope + "Rope".len(), window, cx);
        note.focus(window, cx);
    });
    shell.press("ctrl-b");
    assert_eq!(
        note_words(&mut shell),
        listed.replacen("Rope", "**Rope**", 1),
        "Ctrl+B puts strong marks around the selection"
    );
    shell.press("ctrl-z");
    assert_eq!(
        note_words(&mut shell),
        listed,
        "one Ctrl+Z takes the marks back"
    );
    let mut undone = 0;
    while note_words(&mut shell) != start && undone < 12 {
        shell.press("ctrl-z");
        undone += 1;
    }
    assert_eq!(
        note_words(&mut shell),
        start,
        "Ctrl+Z goes back to the start"
    );
    shell.type_text("Wolves at the ford.");
    // After a step of the run, what is typed next is a new paragraph.
    shell.update_and_notify(|root| root.app.sessions.after_a_step_back_to_note(false));
    shell.type_text("Ogre arrives.");
    let words = note_words(&mut shell);
    assert!(
        words.contains("Wolves at the ford.\n\nOgre arrives."),
        "a new thought starts a paragraph: {words:?}"
    );
    // A correction key goes on with the same line.
    shell.update_and_notify(|root| root.app.sessions.after_a_step_back_to_note(false));
    shell.press("left right");
    shell.type_text("!");
    let words = note_words(&mut shell);
    assert!(
        words.contains("Ogre arrives.!"),
        "a correction keeps the line: {words:?}"
    );
    // A write that fails stays failed through a capture: the capture tries no save the app
    // would not make, and the DM's Ctrl+S is the retry.
    let path = session_file(&mut shell);
    let before = std::fs::read_to_string(&path).expect("the note's file");
    shell.update_app(|app| app.sessions.gv_fail_note_writes(Some(28)));
    shell.press("ctrl-s");
    let failed = |shell: &mut Shell| {
        shell.read_app(|app| {
            matches!(
                app.sessions.gv_draft_state(),
                Some(crate::sessions::DraftState::Failed(_))
            )
        })
    };
    assert!(failed(&mut shell), "the write failed");
    shell.press("ctrl-\\");
    let row = shell.target_starting(&format!("Session 1: {TITLE} · "));
    assert!(
        row.ends_with(super::SWITCH_BLOCKED),
        "each blocked row says why"
    );
    shell.press("ctrl-\\");
    let note = note_handle(&mut shell);
    assert!(
        shell.read_window(|window, cx| note.focused(window, cx)),
        "the note has the keyboard before close"
    );
    shell.press("ctrl-q");
    shell.click("Save and close");
    assert!(shell.bounds("Keep editing").is_some() && failed(&mut shell));
    shell.press("escape");
    assert!(
        shell.read_window(|window, cx| note.focused(window, cx)),
        "Escape returns the keyboard to the note after a failed close"
    );
    shell.update_app(|app| app.sessions.gv_fail_note_writes(None));
    shell.capture("session-note-typing__01-write-failed__1200x800");
    assert!(
        failed(&mut shell),
        "the capture left the failure for the DM"
    );
    assert_eq!(
        std::fs::read_to_string(&path).expect("the note's file"),
        before,
        "the capture wrote nothing"
    );
    // The DM's Ctrl+S is the retry: it alone writes the words, before anything else is typed.
    shell.press("ctrl-s");
    assert!(
        shell.read_app(|app| matches!(
            app.sessions.gv_draft_state(),
            Some(crate::sessions::DraftState::Saved | crate::sessions::DraftState::Clean)
        )),
        "the retry saved the note"
    );
    let retried = std::fs::read_to_string(&path).expect("the note's file");
    assert!(
        retried != before && retried.contains("Ogre arrives.!"),
        "the retry wrote the words: {retried:?}"
    );
    // The last letters, then Ctrl+S, as separate events with no settle and no task run between
    // (`type_then_press_unsettled`): the file has those letters. A draw can still come between
    // them, so a field that waits for the next draw is not tested here.
    shell.type_then_press_unsettled(" Last words before the save.", "ctrl-s");
    let file = std::fs::read_to_string(&path).expect("the note's file");
    assert!(
        file.contains("Wolves at the ford.") && file.contains("Last words before the save."),
        "Ctrl+S right after the last letters saved them: {file:?}"
    );
    // The DM selects from inside "tower" through "noon"; outside Splat, "red tower" becomes
    // "mill". The clean note follows the file, and the selection, which the change touched,
    // becomes a caret at the change's end: the next key erases nothing above it.
    let words = note_words(&mut shell);
    set_note(
        &mut shell,
        &words.replace(
            "## What happened\n",
            "## What happened\n\nThe café was shut.\n\nThe scout reached the red tower at noon.\n",
        ),
    );
    shell.press("ctrl-s");
    let body = note_words(&mut shell);
    let from = body.find("ower at noon").expect("the sentence");
    let to = body.find(" at noon.").expect("the sentence") + " at noon".len();
    shell.update(|root, window, cx| {
        let handle = page_note_handle(root);
        handle.select(from..to, window, cx);
    });
    let file = std::fs::read_to_string(&path).expect("the note's file");
    std::fs::write(&path, file.replace("red tower", "mill")).expect("the outside edit");
    shell.update_and_notify(|root| root.app.sessions.check_disk_now());
    shell.type_text("X");
    shell.press("ctrl-s");
    let file = std::fs::read_to_string(&path).expect("the note's file");
    assert!(
        file.contains("# Session 1: Ash on the Road\n")
            && file
                .contains("## What happened\n\nThe café was shut.\n\nThe scout reached the mill")
            && file.contains("Wolves at the ford."),
        "the next key erased nothing above the change: {file:?}"
    );
    // An input method composes two letters after "The café was shut."; outside Splat a line
    // goes in above, under the recap. The clean note follows the file while the composition is
    // open (no change event yet: the input's live words hold the marked letters), then the
    // letters are committed.
    shell.press("ctrl-s");
    let body = note_words(&mut shell);
    let at = body.find("The café was shut.").expect("the sentence") + "The café was shut.".len();
    shell.update(|root, window, cx| {
        let handle = page_note_handle(root);
        handle.set_caret(at, window, cx);
        handle.compose("qz", window, cx);
    });
    let file = std::fs::read_to_string(&path).expect("the note's file");
    std::fs::write(
        &path,
        file.replace(
            "## Recap of last time\n",
            "## Recap of last time\n\nRain all week.\n",
        ),
    )
    .expect("the outside edit");
    shell.update_and_notify(|root| root.app.sessions.check_disk_now());
    shell.update(|root, window, cx| {
        page_note_handle(root).commit("qz", window, cx);
    });
    shell.press("ctrl-s");
    let file = std::fs::read_to_string(&path).expect("the note's file");
    assert!(
        file.contains("---\n# Session 1: Ash on the Road\n")
            && file.contains("## Recap of last time\n\nRain all week.\n")
            && file.contains("## What happened\n\nThe café was shut.qz\n"),
        "the committed letters are where the DM composed them, the outside line and the heading \
         stay: {file:?}"
    );
}

/// A load of other words after a step of the run ends the new thought: the next letter is
/// typed where the caret is, and one Ctrl+Z takes it back.
#[test]
fn a_load_after_a_run_step_ends_the_new_thought() {
    let mut shell = Shell::new("load-after-run-step", Seed::Campaign);
    new_session_on_page(&mut shell, "Mica");
    load_note(&mut shell, "## What happened\n\nFerry.");
    shell.update(|root, _, cx| {
        let campaign = root.app.campaigns.active_campaign().unwrap();
        let modules = root.app.campaigns.modules().to_vec();
        root.app.encounters.refresh_now(&campaign, &modules);
        let run = root
            .app
            .encounters
            .saved_runs()
            .iter()
            .find(|run| run.encounter == crate::fixtures::RUN)
            .cloned()
            .unwrap();
        root.app.encounters.open_saved_run(&run.path, &campaign);
        root.show_page(crate::Page::Run, cx);
    });
    let before = note_words(&mut shell);
    let file = session_file(&mut shell);
    let saved = std::fs::read(&file).unwrap();
    shell.press("ctrl-j ctrl-j");
    assert_eq!(
        note_words(&mut shell),
        before,
        "opening and closing only moved focus"
    );
    assert!(!shell.read_app(|app| matches!(
        app.sessions.gv_draft_state(),
        Some(crate::sessions::DraftState::Unsaved)
    )));
    shell.update_app(|app| app.sessions.flush());
    assert_eq!(std::fs::read(&file).unwrap(), saved);
    shell.press("ctrl-j ctrl-b");
    assert_eq!(note_words(&mut shell), before);
    shell.type_text("Bird");
    assert_eq!(note_words(&mut shell), format!("{before}\n\n**Bird**"));
    shell.press("ctrl-z");
    assert_eq!(
        note_words(&mut shell),
        before,
        "the breaks, marks and word undo together"
    );
    shell.press("ctrl-j ctrl-j");
    shell.update(|_, _, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("Fir\r\nAsh".into()));
    });
    shell.press("ctrl-v");
    assert_eq!(note_words(&mut shell), format!("{before}\n\nFir\nAsh"));
    shell.press("ctrl-z ctrl-j ctrl-j");
    assert_eq!(note_words(&mut shell), before);
    let panel = shell.read(panel_note_handle);
    shell.update(|_, window, cx| panel.compose("か", window, cx));
    assert_eq!(note_words(&mut shell), before);
    shell.update(|_, window, cx| panel.commit("楓", window, cx));
    assert_eq!(note_words(&mut shell), format!("{before}\n\n楓"));
    shell.press("ctrl-z ctrl-j");
    assert_eq!(note_words(&mut shell), before);
    shell.press("ctrl-j");
    shell.type_text("Finch");
    shell.press("ctrl-s");
    // A press at the drawn byte `at` of the panel's note.
    let press_at = |shell: &mut Shell, at: usize| {
        let point = shell.update(|root, _, cx| {
            panel_note_handle(root)
                .drawn_stops(cx)
                .into_iter()
                .find(|(byte, ..)| *byte == at)
                .map(|(_, x, y, _)| gpui::point(x, y + px(5.)))
                .unwrap()
        });
        shell.click_at(point);
    };
    // A caret the DM moved BEFORE the step ends nothing: the step's break waits for the next
    // key. Ctrl+J already supplies its own break, so it needs no second one.
    let finch = note_words(&mut shell);
    let after_ferry = finch.find("Ferry.").unwrap() + "Ferry.".len();
    press_at(&mut shell, after_ferry);
    shell.type_in("Next turn", "X");
    assert_eq!(
        note_words(&mut shell),
        finch.replacen("Ferry.", "Ferry.\n\nX", 1),
        "a press before the step keeps the step's break"
    );
    shell.press("ctrl-z");
    let after_finch = finch.find("Finch").unwrap() + "Finch".len();
    press_at(&mut shell, after_finch);
    shell.press("left right");
    shell.type_in("Next turn", "X");
    assert_eq!(
        note_words(&mut shell),
        finch.replacen("Finch", "Finch\n\nX", 1),
        "an arrow before the step keeps the step's break"
    );
    shell.press("ctrl-z ctrl-j ctrl-j");
    assert_eq!(note_words(&mut shell), finch);
    shell.type_in("Next turn", "X");
    assert_eq!(
        note_words(&mut shell),
        finch.replacen("Finch", "Finch\n\nX", 1),
        "after Ctrl+J the key goes on its fresh line"
    );
    shell.press("ctrl-z ctrl-s");
    shell.click("Next turn");
    // A press at the end of another line AFTER the step ends the pending break: the letter goes
    // where the caret is drawn.
    let at = note_words(&mut shell).find("Ferry.").unwrap() + "Ferry.".len();
    press_at(&mut shell, at);
    shell.type_text("X");
    assert!(
        note_words(&mut shell).contains("Ferry.X"),
        "a press ends the pending break: {:?}",
        note_words(&mut shell)
    );
    let new = "## What happened";
    load_note(&mut shell, new);
    let note = shell.read(panel_note_handle);
    assert_eq!(shell.inspect(|cx| note.caret(cx)), new.len());
    shell.type_text("G");
    shell.press("ctrl-s");
    let typed = review_saved_body(&mut shell);
    shell.press("ctrl-z ctrl-s");
    let undone = review_saved_body(&mut shell);
    assert_eq!(
        (typed, undone),
        (format!("{new}G"), new.to_owned()),
        "a load ends the new thought; one Ctrl+Z takes back the letter"
    );
    // R1 on the Run page's Notes panel: each control held long acts as a click; the note link
    // opens Lookup.
    load_note(
        &mut shell,
        &crate::gui::kit::note_editor::tests::controls_note("Shrine of Cinders"),
    );
    let _art = crate::gui::kit::note_editor::tests::controls_art(&mut shell);
    let note = shell.read(panel_note_handle);
    crate::gui::kit::note_editor::tests::long_presses_act(&mut shell, &note, true);
    assert!(
        shell.lookup_open(),
        "R1: the panel's note link held long opens Lookup"
    );
}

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

#[test]
fn session_table_search_opens_the_matching_cell() {
    let mut shell = Shell::new("session-table-search", Seed::Campaign);
    new_session_on_page(&mut shell, TITLE);
    let words = "## Watch\n\n| Who | Where |\n| --- | --- |\n| Gale | North bridge |\n";
    load_note(&mut shell, words);
    new_session(&mut shell, "Another watch");
    shell.press("ctrl-\\");
    shell.type_in("Search the sessions", "bridge");
    shell.press("down enter");
    expect_table_caret(&mut shell, 1, 1, "bridge");
    assert_eq!(note_words(&mut shell), words);
}

#[test]
fn session_table_template_opens_the_first_heading_cell() {
    use crate::sessions::page::gpui_facade::FormField;
    let mut shell = Shell::new("session-table-template", Seed::Campaign);
    new_session_on_page(&mut shell, TITLE);
    let path = session_file(&mut shell);
    let words = "## Watch\n\n| Who | Where |\n| --- | --- |\n| Gale | Pier |\n";
    crate::sessions::create_template(path.parent().unwrap(), "Watch", words).unwrap();
    shell.update_and_notify(|root| root.app.sessions.refresh());
    shell.click("New session");
    shell.update_app(|app| app.sessions.gv_form_set(FormField::Template, "Watch"));
    shell.click("Create session");
    expect_table_caret(&mut shell, 0, 0, "Who");
    assert_eq!(note_words(&mut shell).trim_end(), words.trim_end());
}

/// Ctrl+\ hides and shows the session list; the header's toggle does too.
#[test]
fn list_toggle_key_and_button() {
    let mut shell = Shell::new("session-list-toggle", Seed::Campaign);
    new_session_on_page(&mut shell, TITLE);
    shell.expect_no_target("Search the sessions", "the browser starts closed");
    shell.press("ctrl-\\");
    assert!(shell.has_target(&format!(
        "Session 1: {TITLE} · 2026-01-01 · Takes new events"
    )));
    shell.press("ctrl-\\");
    assert!(shell.read_app(|app| !app.sessions.list_open()));
    shell.expect_no_target(
        &format!("Session 1: {TITLE} · 2026-01-01 · Takes new events"),
        "the hidden list draws no rows",
    );
    shell.click("Show left panel");
    assert!(shell.read_app(|app| app.sessions.list_open()));
    // Widen the list. Expanding scenes keeps both the list and the draft visible.
    let list = shell.expect_unclipped("id:session-list-keys");
    shell.expect_unclipped("Note text");
    shell.update(|_, _, cx| {
        crate::gui::kit::edge::set_column_width("session_list_panel", Some(420.0), cx);
    });
    let wider = shell.expect_unclipped("id:session-list-keys");
    assert!(
        wider.size.width > list.size.width,
        "the list uses its saved width"
    );
    let split = shell.expect_unclipped("Resize sessions column");
    let draft = shell.expect_unclipped("Note text");
    for view in ["Outline", "Editor", "Recordings", "All sessions"] {
        shell.choose_menu("Left panel view", view);
        shell.settle();
        assert_eq!(
            split,
            shell.expect_unclipped("Resize sessions column"),
            "{view}"
        );
        assert_eq!(draft, shell.expect_unclipped("Note text"), "{view}");
    }
    shell.click("Plan");
    shell.expect_unclipped("id:session-list-keys");
    shell.expect_unclipped("Add a scene");
    shell.expect_unclipped("Note text");
    shell.click("Plan");
    shell.update(|_, _, cx| {
        crate::gui::kit::edge::set_column_width("session_list_panel", None, cx);
    });
    shell.choose_menu("Left panel view", "All sessions");

    // A longer list: sixty sessions, and two notes with one label and one date (a sync's copy
    // with a new id), one of them with the ferryman in its words.
    let folder = shell
        .read(|root| {
            root.app
                .sessions
                .gv_selected_note()
                .and_then(|note| note.path.parent().map(std::path::Path::to_path_buf))
        })
        .expect("the session folder");
    let note = |id: u128, number: usize, title: &str, words: &str| {
        format!(
            "---\nsession_id: {}\nsession_number: {number}\nsession_title: {title}\n\
             session_date: 2026-02-01\n---\n\n## What happened\n\n{words}\n",
            uuid::Uuid::from_u128(id)
        )
    };
    for number in 2..62 {
        std::fs::write(
            folder.join(format!("Session {number}.md")),
            note(1_000 + number as u128, number, "Watch", "Lantern light."),
        )
        .unwrap();
    }
    let (ford, copy) = (uuid::Uuid::from_u128(70), uuid::Uuid::from_u128(71));
    std::fs::write(
        folder.join("Session 70.md"),
        note(70, 70, "Mill", "The ferryman waits."),
    )
    .unwrap();
    let copy_file = folder.join("Session 70 (copy).md");
    std::fs::write(&copy_file, note(71, 70, "Mill", "Gulls.")).unwrap();
    shell.update_and_notify(|root| root.app.sessions.refresh());
    let twin = |file: &str| format!("Session 70: Mill · 2026-02-01 · {file}");
    // Future plans do not take today's Current mark.
    let shows = |shell: &mut Shell, name: &str| shell.bounds(name).is_some();
    assert!(
        shows(&mut shell, &twin("Session 70.md"))
            && shows(&mut shell, &twin("Session 70 (copy).md")),
        "#1092: two notes with one label and date each show their file"
    );
    // #1092: a frame where nothing changed makes no list and only the rows in view.
    let made = &crate::sessions::page::gpui_facade::LIST_MADE;
    made.set((0, 0));
    let (before, after) = shell.sample_frames(10, || made.get());
    let list = shell.bounds("id:session-list-keys").expect("the list");
    let in_view = (f32::from(list.size.height) / 44.0).ceil() as usize + 1;
    assert_eq!(
        (before.0, after.0),
        (0, 0),
        "a quiet frame makes no list model"
    );
    let per_frame = (after.1 - before.1) / 10;
    assert!(
        per_frame > 0 && per_frame <= in_view && in_view < 30,
        "a quiet frame makes the rows in view ({per_frame} rows, {in_view} fit), not all 63"
    );

    // The search: by the words of a note, by name, and by date.
    let field = shell.expect_unclipped("Search the sessions");
    shell.type_in("Search the sessions", "ferryman");
    assert_eq!(
        field,
        shell.expect_unclipped("Search the sessions"),
        "Clear stays inside the field"
    );
    shell.expect_unclipped("Clear session search");
    assert!(shows(
        &mut shell,
        &format!("{} · The ferryman waits.", twin("Session 70.md"))
    ));
    assert!(shell.shows_text("The ferryman waits."));
    assert!(
        !shows(&mut shell, &twin("Session 70 (copy).md")),
        "the search shows only the note whose words hold it"
    );
    assert!(
        !shows(&mut shell, "Session 61: Watch · 2026-02-01"),
        "a note without the words is not listed"
    );
    shell.capture("session-list-toggle__01-search__1200x800");
    // Down goes from the search into the list; Enter opens its row's session.
    shell.press("down");
    shell.capture("session-list-toggle__02-search-keys__1200x800");
    shell.press("enter");
    assert_eq!(
        shell.read(|root| root.app.sessions.gv_selected()),
        Some(ford),
        "Down, then Enter, opens the found session"
    );
    shell.settle();
    let editor = note_handle(&mut shell);
    let at = shell.inspect(|cx| editor.caret(cx));
    assert_eq!(
        note_words(&mut shell).find("ferryman"),
        Some(at),
        "a body hit jumps to those words"
    );
    assert!(shell.read_app(|app| app.sessions.gv_list_search() == "ferryman"));
    // The keyboard's row is its session's: a list that changes under it (a note comes) keeps
    // the row on that session, so Enter never opens another one.
    shell.click("Search the sessions");
    shell.press("down");
    assert_eq!(
        shell.update(|root, _, _| root.pages.sessions.list_keys.active(1)),
        Some(0),
        "Down put the keyboard on the row"
    );
    let keyed = shell.update_app(|app| {
        let model = app.sessions.gv_list();
        app.sessions.gv_list_id(&model, 0)
    });
    std::fs::write(
        folder.join("Session 80.md"),
        note(80, 80, "Ferry", "The ferryman sleeps."),
    )
    .unwrap();
    shell.update_and_notify(|root| root.app.sessions.refresh());
    assert!(shows(
        &mut shell,
        "Session 80: Ferry · 2026-02-01 · The ferryman sleeps."
    ));
    assert_eq!(
        shell.update(|root, _, _| {
            let model = root.app.sessions.gv_list();
            let row = root.pages.sessions.list_keys.active(model.len())?;
            root.app.sessions.gv_list_id(&model, row)
        }),
        keyed,
        "the keyboard's row stays on its session in the new list"
    );
    // The index follows an outside change of one note: the copy now holds the words too.
    std::fs::write(&copy_file, note(71, 70, "Mill", "The ferryman rows back.")).unwrap();
    shell.update_and_notify(|root| root.app.sessions.refresh());
    assert!(
        shows(
            &mut shell,
            &format!("{} · The ferryman rows back.", twin("Session 70 (copy).md"))
        ),
        "the copy's new words are found"
    );
    // Escape in the search clears it: the whole list again.
    shell.click("Search the sessions");
    shell.press("escape");
    assert_eq!(
        shell.read(|root| root.app.sessions.gv_list_search().to_owned()),
        "",
        "Escape clears the search"
    );
    assert!(
        shows(&mut shell, &twin("Session 70 (copy).md"))
            && shows(&mut shell, "Session 61: Watch · 2026-02-01"),
        "the whole list shows again"
    );
    // Page Down from the search starts at the open session's row, as Down does.
    shell.click("Search the sessions");
    shell.press("pagedown");
    let (open_row, active) = shell.update(|root, _, _| {
        let model = root.app.sessions.gv_list();
        let open = root.app.sessions.gv_list_selected(&model);
        (open, root.pages.sessions.list_keys.active(model.len()))
    });
    assert!(
        open_row.is_some() && active == open_row,
        "Page Down from the search starts at the open session's row: {active:?}, {open_row:?}"
    );
    shell.type_in("Search the sessions", "nothing here");
    assert!(
        shell
            .texts()
            .iter()
            .any(|(text, _)| text == "No sessions match. Try fewer words."),
        "a search that finds nothing says so"
    );
    shell.capture("session-list-toggle__03-nothing-found__1200x800");

    // Give the list the keyboard on a particular twin. F2 follows its id.
    shell.replace_in("Search the sessions", "Mill");
    shell.click(&format!("id:session-row-{copy}"));
    shell.press("f2");
    shell.expect_unclipped("Session title");
    assert_eq!(
        shell.update_app(|app| app.sessions.gv_form().unwrap().editing),
        Some(copy)
    );
    shell.click("Cancel");
}

/// The plan's rows change their order by keys, by the row menu and by a drag. Each move keeps
/// the record of its write: its Undo puts back the bytes (or the story order) from before, only
/// while the file holds what the move wrote. Part of `plan_add_and_undo`.
fn plan_order(shell: &mut Shell) {
    use crate::sessions::page::RowId;
    let note_path = |shell: &mut Shell| {
        shell
            .read(|root| {
                root.app
                    .sessions
                    .gv_selected_note()
                    .map(|note| note.path.clone())
            })
            .expect("the open note")
    };
    let read = |path: &std::path::Path| std::fs::read_to_string(path).expect("the note's file");
    let first = shell.read_app(|app| app.sessions.gv_selected().expect("the session"));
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
    let path = note_path(shell);
    let start = read(&path);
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
    let second = shell.read_app(|app| app.sessions.gv_selected().expect("the session"));
    let words = note_words(shell);
    set_note(
        shell,
        &words.replace(
            "## Plan for tonight\n",
            "## Plan for tonight\n\n- [ ] Pay the toll\n- [ ] Wake the miller\n",
        ),
    );
    shell.update_app(|app| app.sessions.flush());
    let second_path = note_path(shell);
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
    assert_eq!(read(&path), after_a, "Alt+Up moved the focused row whole");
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
    assert_eq!(
        read(&path),
        start,
        "Undo move put back the bytes from before"
    );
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
    assert_eq!(
        read(&path),
        first_move,
        "the second Undo puts back its own bytes"
    );

    shell.click("More actions for Cross the ford · at dusk");
    assert!(
        shell.shows_text("Includes 1 nested line"),
        "removal names the nested line"
    );
    shell.click("Remove from plan");
    assert_eq!(
        read(&path),
        first_move.replacen(dusk, "", 1),
        "only dusk and its instruction leave"
    );
    shell.click("Undo remove Cross the ford · at dusk");
    assert_eq!(
        read(&path),
        first_move,
        "Undo restores both items beside one another"
    );

    // A reorder outside Splat that keeps every name: the Undo refuses, keeps the file, and
    // stays.
    shell.click_through(&["More actions for Meet the ferryman", "Move down"]);
    let moved = read(&path);
    assert_eq!(moved, order([dawn, meet, dusk, bridge]));
    let synced = order([dawn, meet, bridge, dusk]);
    std::fs::write(&path, &synced).expect("the outside edit");
    shell.update_and_notify(|root| root.app.sessions.check_disk_now());
    shell.click("Undo move Meet the ferryman");
    assert_eq!(read(&path), synced, "the refused Undo wrote nothing");
    assert!(
        shell.has_text(|text| {
            text.contains("Undo failed. The scene “Meet the ferryman” was not moved back")
        }),
        "the refused Undo says so: {:?}",
        shell.texts()
    );
    shell.expect_bounds("Undo move Meet the ferryman", "the refused Undo stays");
    std::fs::write(&path, &start).expect("the plan as it was");
    shell.update_and_notify(|root| root.app.sessions.check_disk_now());

    // A jump to another session (Lookup, a link) saves the note first; the list's rows wait
    // while a save failed, so they are not this path.
    let jump = |shell: &mut Shell, session: uuid::Uuid| {
        shell.update_and_notify(move |root| root.app.sessions.select(Some(session)));
    };
    // A move whose save failed is written when the DM opens another session; the draft that
    // made it is gone when the DM comes back. Its Undo puts back the bytes from before the move
    // at once: the move holds the record of the write that wrote it.
    shell.update_app(|app| app.sessions.gv_fail_note_writes(Some(28)));
    let handle = focus_row(shell, dusk_row.clone());
    shell.press("alt-up");
    drop(handle);
    shell.update_app(|app| app.sessions.gv_fail_note_writes(None));
    jump(shell, second);
    assert_eq!(
        read(&path),
        order([meet, dawn, dusk, bridge]),
        "the switch wrote the move"
    );
    open(shell, first);
    shell.click("Undo move Cross the ford · at dusk");
    assert_eq!(
        read(&path),
        start,
        "the Undo of a move written at a switch puts back the file's bytes"
    );
    // The same, then two later saves in the reopened draft (a line taken out, then put back):
    // the file holds the move's bytes again, and the Undo puts back the bytes from before the
    // move, not those from before the last save.
    shell.update_app(|app| app.sessions.gv_fail_note_writes(Some(28)));
    let handle = focus_row(shell, dusk_row.clone());
    shell.press("alt-up");
    drop(handle);
    shell.update_app(|app| app.sessions.gv_fail_note_writes(None));
    jump(shell, second);
    open(shell, first);
    let moved = note_words(shell);
    let log_line = "## What happened\n\n- [ ] Cross the ford\n";
    assert!(moved.contains(log_line), "{moved}");
    set_note(shell, &moved.replacen(log_line, "## What happened\n\n", 1));
    shell.update_app(|app| app.sessions.flush());
    set_note(shell, &moved);
    shell.update_app(|app| app.sessions.flush());
    assert_eq!(read(&path), order([meet, dawn, dusk, bridge]));
    shell.click("Undo move Cross the ford · at dusk");
    assert_eq!(
        read(&path),
        start,
        "the Undo puts back the bytes from before the move's own write"
    );

    // A move whose own save failed is written by Try to save again; its Undo then puts back the
    // file's bytes at once, as a move saved at once does.
    shell.update_app(|app| app.sessions.gv_fail_note_writes(Some(28)));
    let handle = focus_row(shell, dusk_row.clone());
    shell.press("alt-up");
    drop(handle);
    assert_eq!(read(&path), start, "the failed save wrote nothing");
    shell.update_app(|app| app.sessions.gv_fail_note_writes(None));
    shell.click("Try to save again");
    assert_eq!(
        read(&path),
        order([meet, dawn, dusk, bridge]),
        "Try to save again wrote the move"
    );
    shell.click("Undo move Cross the ford · at dusk");
    assert_eq!(
        read(&path),
        start,
        "the Undo of a move saved late puts back the file's bytes at once"
    );
    // A move whose save failed, then words typed after it, saved together: the last save is not
    // the move's write, so its Undo refuses, keeps the file, and never puts back the bytes from
    // before that save.
    shell.update_app(|app| app.sessions.gv_fail_note_writes(Some(28)));
    let handle = focus_row(shell, dusk_row.clone());
    shell.press("alt-up");
    drop(handle);
    shell.update_app(|app| app.sessions.gv_fail_note_writes(None));
    let typed = format!("{}Words typed after the move.\n", note_words(shell));
    set_note(shell, &typed);
    shell.update_app(|app| app.sessions.flush());
    let saved = read(&path);
    assert!(saved.contains("Words typed after the move."), "{saved}");
    shell.click("Undo move Cross the ford · at dusk");
    assert_eq!(
        read(&path),
        saved,
        "the Undo refuses: the last save holds words typed after the move"
    );
    assert!(
        shell.has_text(|text| {
            text.contains("Undo failed. The scene “Cross the ford · at dusk” was not moved back")
        }),
        "the refused Undo says so: {:?}",
        shell.texts()
    );
    std::fs::write(&path, &start).expect("the plan as it was");
    shell.update_and_notify(|root| root.app.sessions.check_disk_now());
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
    assert_eq!(read(&path), start, "a drag ended by Escape moves nothing");
    // A drop moves the row as the keys do, and its Undo puts it back.
    shell.drag(from, to);
    assert_eq!(
        read(&path),
        order([dawn, bridge, meet, dusk]),
        "the dropped scene takes the place of the row it was dropped on"
    );
    shell.click("Undo move Meet the ferryman");
    assert_eq!(read(&path), start, "Undo move put the dropped scene back");
    // An event dropped on a plan item lands nowhere.
    let before = story(shell);
    let from = grab(shell, "Rest at the inn");
    shell.drag(from, to);
    assert_eq!(
        read(&path),
        start,
        "an event does not land among the note's items"
    );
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
    assert_eq!(read(&path), before_link, "the plan restores the exact note");
    shell.click("Add to notes: Rest at the inn");
    assert!(
        shell.bounds("Add to notes: Rest at the inn").is_none()
            && shell.texts().iter().any(|(text, _)| text == "In notes"),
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
    let saved = shell.read_app(|app| app.timeline.on_disk()).unwrap();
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
    let before = shell.read_app(|app| app.timeline.events().len());
    shell.click_through(&["Rest", "Add long rest to Timeline"]);
    assert_eq!(
        shell.read_app(|app| app.timeline.events().len()),
        before + 1
    );
    shell.click("Undo add Long rest");
    assert_eq!(
        shell.read_app(|app| app.timeline.events().len()),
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
    // A quiet frame of the Session page copies no saved runs: the plan's inputs are made from
    // what the last frame kept, however many parts read the plan.
    super::SAVED_RUNS_COPIED.set(0);
    shell.update(|_, _, cx| cx.notify());
    assert_eq!(
        super::SAVED_RUNS_COPIED.get(),
        0,
        "a quiet frame copied the saved runs"
    );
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
        let counts = || {
            (
                splat_content_ui::note_draft::headings::headings_read(),
                splat_content_ui::note_draft::headings::blocks_walked(),
            )
        };
        let before = counts();
        shell.update(|_, _, cx| cx.notify());
        assert_eq!(
            counts(),
            before,
            "a quiet frame (Source: {source}) reads no headings and walks no blocks"
        );
        // The DM's own save, then the page's timers come due: the clock moves past the folder
        // scan (5 s), and so past the look at the disk (1 s). The folder's read followed the save
        // in its frame, and a read of the same bytes parses nothing, so the due frame parses no
        // file. What a due scan ends and prepares again (the previews and Last time recap)
        // costs the same at each due scan, whatever the count of sessions.
        let due = |shell: &mut Shell| {
            let (parsed, (read, walked)) = (crate::sessions::folder_read::files_parsed(), counts());
            shell.advance_clock(std::time::Duration::from_secs(5));
            shell.update(|_, _, cx| cx.notify());
            let (now_read, now_walked) = counts();
            (
                crate::sessions::folder_read::files_parsed() - parsed,
                (now_read - read, now_walked - walked),
            )
        };
        // The timers come due once, so the folder's read holds every file the test changed
        // before (the book's own file, the plan's edit).
        due(&mut shell);
        let saved = format!("{}\nSaved (Source: {source}).\n", note_words(&mut shell));
        set_note(&mut shell, &saved);
        shell.update_app(|app| app.sessions.flush());
        assert_eq!(
            due(&mut shell).0,
            0,
            "the timers due after the DM's own save (Source: {source}) parse no file"
        );
        // More sessions, older than tonight's: the frame that finds them parses each once, and
        // a due scan then costs the same with 10 and with 20 of them (the recap reads one note).
        let folder = shell
            .read(|root| {
                root.app
                    .sessions
                    .gv_selected_note()
                    .and_then(|note| note.path.parent().map(std::path::Path::to_path_buf))
            })
            .expect("the session folder");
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
        let mut costs = Vec::new();
        for numbers in [0..10, 10..20] {
            older(numbers);
            assert_eq!(
                due(&mut shell).0,
                10,
                "the scan parses each new session once"
            );
            costs.push(due(&mut shell));
        }
        assert_eq!(
            costs[1], costs[0],
            "a due scan (Source: {source}) parses no file, and prepares as much with 20 older \
             sessions as with 10"
        );
        assert_eq!(costs[0].0, 0, "a due scan parses no file");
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
                let words = note_words(shell);
                set_note(
                    shell,
                    &words.replace(
                        "## Plan for tonight\n",
                        "## Plan for tonight\n- [[Bridge Ambush]]\n",
                    ),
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
    assert!(shell.shows_text("Type the scene first."));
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
    shell.click("Keep editing");
    shell.click("Plan a scene: words, a person or a place");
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
    let path = shell
        .read(|root| {
            root.app
                .sessions
                .gv_selected_note()
                .map(|note| note.path.clone())
        })
        .expect("the open note");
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
    let note = note_handle(&mut shell);
    shell.update(move |_, window, cx| note.focus(window, cx));
    shell.press("ctrl-z");
    assert!(
        note_words(&mut shell).contains("- [ ] Meet the ferryman"),
        "Ctrl+Z put the byte back"
    );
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
    let note = note_handle(&mut shell);
    shell.update(move |_, window, cx| note.focus(window, cx));
    shell.press("ctrl-z");
    assert_eq!(
        note_words(&mut shell),
        removed,
        "Ctrl+Z leaves an act's words to its own Undo"
    );
    // B: unrelated acts. A long rest is added, and a fight of tonight begins; the DM leaves
    // the page and comes back. A's `Undo remove` stays in reach (W6-D1).
    let events = shell.read_app(|app| app.timeline.events().len());
    shell.click_through(&["Rest", "Add long rest to Timeline"]);
    assert_eq!(
        shell.read_app(|app| app.timeline.events().len()),
        events + 1
    );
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
    shell.click_through(&["1 older result", "Undo remove Meet the ferryman"]);
    assert_eq!(read(), outside, "Undo remove puts back only the scene");
    assert!(
        shell.read_app(|app| app.timeline.events().iter().any(|e| e.id == fight)),
        "the fight stays"
    );
    assert_eq!(
        shell.read_app(|app| app.timeline.events().len()),
        events + 2,
        "B's events stayed"
    );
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
    shell.update_and_notify(|root| root.app.sessions.check_disk_now());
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
    assert!(
        note_words(&mut shell).contains("- [x] Meet the ferryman"),
        "the tick waits in the draft"
    );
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
    let row = shell.read(|root| {
        let id = root
            .app
            .sessions
            .gv_selected_note()
            .expect("the open session")
            .id;
        format!("id:session-row-{id}")
    });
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

/// Delete session from the actions menu. The note goes to the Trash, with `Undo delete` that
/// takes back its exact bytes. What points at it (here a Timeline event) stays, and the result
/// says so. A reversible single-file deletion goes at once. Each Undo is its own
/// session's: B's delete keeps A's Undo, and A's Undo refuses, with the reason, while another
/// file stands at its path. Back never opens a deleted session, the DM screen never plays one,
/// a Timeline filter by one shows every session, and a new note that takes its name gets none
/// of its events. A file that a sync changed after the read stays. The last session's delete
/// keeps its Undo on the empty page.
#[test]
fn session_delete_and_undo() {
    let mut shell = Shell::new("session-delete", Seed::Campaign);
    shell.click("Session");
    new_session(&mut shell, "Ford");
    shell.click("Plan");
    shell.click_through(&["Rest", "Add long rest to Timeline"]);
    new_session(&mut shell, "Mill");
    new_session(&mut shell, "Gate");
    shell.expect_unclipped("Add a fight");
    shell.click_through(&["Rest", "Add long rest to Timeline"]);
    let session = |shell: &mut Shell, title: &str| {
        shell.read_app(|app| {
            app.sessions
                .gv_notes()
                .iter()
                .find(|note| note.title == title)
                .map(|note| (note.id, note.path.clone()))
        })
    };
    let (ford, ford_path) = session(&mut shell, "Ford").expect("Ford");
    let (mill, mill_path) = session(&mut shell, "Mill").expect("Mill");
    let (gate, gate_path) = session(&mut shell, "Gate").expect("Gate");
    let open = |shell: &mut Shell, id: uuid::Uuid| {
        shell.update_and_notify(|root| root.app.sessions.gv_choose(id));
    };
    let said =
        |shell: &mut Shell, words: &str| shell.texts().iter().any(|(text, _)| text.contains(words));
    let selected = |shell: &mut Shell| shell.read_app(|app| app.sessions.selected());
    let in_trash = |shell: &Shell, path: &std::path::Path| {
        std::fs::read(
            shell
                .home()
                .join(".data/Trash/files")
                .join(path.file_name().expect("a file name")),
        )
        .ok()
    };
    // The kept results the deleted sessions' footer visits (`projection_work`): each kept
    // delete once, and no note.
    let looked = |shell: &mut Shell| {
        shell.update_app(|app| {
            let before = crate::design::results::projection_work().looked;
            let lines = app
                .sessions
                .gv_deleted_footer(&crate::design::outcome::PaneFrame::new())
                .len();
            (
                crate::design::results::projection_work().looked - before,
                lines,
            )
        })
    };
    open(&mut shell, gate);
    open(&mut shell, ford);
    shell.update_app(|app| app.sessions.flush());
    let ford_bytes = std::fs::read(&ford_path).expect("Ford's file");
    shell.click("Add a scene");
    shell.type_text("Meet the ferryman");
    shell.press("escape");
    // A: Undo can restore the file. The result says what stays.
    shell.click_through(&["More actions for this session", "Delete session"]);
    shell.expect_no_target(
        "Keep the session",
        "a reversible deletion needs no question",
    );
    assert!(
        said(&mut shell, "Its 1 Timeline event stays."),
        "{:?}",
        shell.texts()
    );
    assert!(!ford_path.exists(), "the note's file went");
    assert_eq!(
        in_trash(&shell, &ford_path).as_deref(),
        Some(ford_bytes.as_slice()),
        "the Trash holds its words"
    );
    assert!(
        session(&mut shell, "Ford").is_none(),
        "the list has no row for it"
    );
    // The row before it in the list opens: the list is newest first, and Ford is last.
    assert_eq!(selected(&mut shell), Some(mill), "another session opens");
    assert!(
        shell.read(|root| root
            .app
            .timeline
            .events()
            .iter()
            .any(|e| e.is_in(Some(ford)))),
        "its event stays"
    );
    // The window's trail does not go back to it: Back from Mill passes over Ford to Gate,
    // shown before it.
    shell.press("alt-left");
    assert_eq!(
        selected(&mut shell),
        Some(gate),
        "Back skips the deleted session"
    );
    shell.capture("session-delete__02-deleted__1200x800");
    assert_eq!(
        looked(&mut shell),
        (1, 1),
        "one kept delete: one visit, one line"
    );
    // A sync changed Mill's file after the read that listed it: Delete keeps the synced words.
    open(&mut shell, mill);
    let synced = "---\nsession_id: 7\n---\n\nAnother note's words.\n";
    let target = mill_path.clone();
    let mill_bytes = std::fs::read(&mill_path).expect("Mill's file");
    shell.update_app(move |app| {
        std::fs::write(&target, synced).expect("the synced file");
        app.sessions.press_delete_session(&app.timeline);
    });
    assert_eq!(
        std::fs::read_to_string(&mill_path).ok().as_deref(),
        Some(synced),
        "a delete never removes words it did not read"
    );
    assert!(said(&mut shell, "changed on disk"), "{:?}", shell.texts());
    std::fs::write(&mill_path, &mill_bytes).expect("Mill's words again");
    shell.update_app(|app| app.sessions.refresh());
    // B: Mill has nothing that points at it, so it goes at once; A's Undo stays.
    open(&mut shell, gate);
    shell.choose_menu("Left panel view", "All sessions");
    shell.right_click(&format!("id:session-row-{mill}"));
    shell.expect_unclipped("Delete session");
    shell.click("Delete session");
    assert!(gate_path.exists(), "the open note stays");
    assert!(
        !mill_path.exists(),
        "a session with nothing linked goes at once"
    );
    shell.click("1 older result");
    shell.expect_bounds("Undo delete Session 1: Ford", "B's delete keeps A's Undo");
    assert_eq!(
        looked(&mut shell),
        (2, 2),
        "the footer visits each kept delete once, and reads no note"
    );
    // A file at A's path holds A's Undo back, with the reason; once it goes, the Undo works.
    std::fs::write(&ford_path, "Other words.\n").expect("an outside file");
    shell.click("Undo delete Session 1: Ford");
    assert_eq!(
        std::fs::read(&ford_path).expect("the outside file"),
        b"Other words.\n",
        "a refused Undo keeps the file that is there"
    );
    assert!(
        said(&mut shell, "is in its place now"),
        "the refusal says why: {:?}",
        shell.texts()
    );
    std::fs::remove_file(&ford_path).expect("the outside file goes");
    shell.click("Undo delete Session 1: Ford");
    assert_eq!(
        std::fs::read(&ford_path).expect("Ford's file is back"),
        ford_bytes,
        "Undo puts back the exact bytes"
    );
    assert_eq!(in_trash(&shell, &ford_path), None, "it left the Trash");
    assert_eq!(selected(&mut shell), Some(ford), "Undo opens the session");
    assert!(!mill_path.exists(), "B stays deleted");
    shell.click("Add a scene");
    shell.press("ctrl-a ctrl-c");
    assert_eq!(shell.clipboard_text().as_deref(), Some("Meet the ferryman"));
    assert!(!note_words(&mut shell).contains("Meet the ferryman"));
    shell.press("escape");
    // Undo opens Mill while Ford's inline title is unsent. Return to Ford and
    // continue the same edit without changing either file.
    shell.click_through(&["Rename session", "Session title"]);
    shell.press("ctrl-a");
    shell.type_text("Ford at dawn");
    shell.click("Undo delete Session 2: Mill");
    assert!(mill_path.exists(), "B's Undo");
    assert_eq!(selected(&mut shell), Some(mill));
    shell.expect_unclipped("Session picker");
    open(&mut shell, ford);
    shell.click("Rename session");
    assert_eq!(
        shell.update_app(|app| app.sessions.gv_form().unwrap().title),
        "Ford at dawn"
    );
    shell.click("Cancel");
    // The two discarded titles belong to their own sessions.
    let undo_ford = "Undo discard of details for Session 1: Ford";
    let undo_mill = "Undo discard of details for Session 2: Mill";
    open(&mut shell, mill);
    shell.expect_no_target(undo_ford, "Mill cannot undo a change to Ford");
    shell.click("Rename session");
    shell.replace_in("Session title", "Mill at dusk");
    shell.click("Cancel");
    open(&mut shell, ford);
    shell.click(undo_ford);
    assert_eq!(
        shell.update_app(|app| app.sessions.gv_form().unwrap().title),
        "Ford at dawn"
    );
    shell.click("Cancel");
    open(&mut shell, mill);
    shell.click(undo_mill);
    assert_eq!(
        shell.update_app(|app| app.sessions.gv_form().unwrap().title),
        "Mill at dusk"
    );
    shell.click("Cancel");
    open(&mut shell, ford);
    assert_eq!(std::fs::read(&ford_path).unwrap(), ford_bytes);
    assert_eq!(std::fs::read(&mill_path).unwrap(), mill_bytes);
    // A sync left a second copy of Mill. Its delete stops at the copy when a sync changed it
    // after the read: the first file is in the Trash, and its Undo stays.
    let copy_path = mill_path.with_file_name("Session 2 - Mill (copy).md");
    std::fs::write(&copy_path, &mill_bytes).expect("the copy");
    shell.update_app(|app| app.sessions.refresh());
    let copies = |shell: &mut Shell| {
        shell.read_app(|app| {
            app.sessions
                .gv_notes()
                .iter()
                .find(|note| note.id == mill)
                .map_or(0, |note| 1 + note.also.len())
        })
    };
    assert_eq!(copies(&mut shell), 2, "the copy claims Mill");
    // The delete takes the row's file first, then the other copy.
    let (first, second) = shell.read_app(|app| {
        let note = app
            .sessions
            .gv_notes()
            .iter()
            .find(|note| note.id == mill)
            .expect("Mill");
        (note.path.clone(), note.also[0].clone())
    });
    open(&mut shell, mill);
    shell.click("Rename session");
    assert!(
        said(&mut shell, "claim to be the same session"),
        "the copy warning stays visible while renaming"
    );
    shell.click("Cancel");
    shell.click_through(&["More actions for this session", "Delete session…"]);
    for path in [&first, &second] {
        assert!(said(
            &mut shell,
            path.file_name().unwrap().to_str().unwrap()
        ));
        assert!(path.exists());
    }
    assert!(said(&mut shell, "2 files"));
    shell.expect_unclipped("Delete all files");
    shell.expect_unclipped(&format!(
        "Separate copy {}",
        second.file_name().unwrap().to_string_lossy()
    ));
    shell.capture("session-delete__01-ask__1200x800");
    let cancelled = shell.read_app(|app| app.sessions.delete_ask().unwrap().question);
    shell.click("Keep the session");
    assert!(first.exists() && second.exists());
    let changed = second.clone();
    shell.update_app(move |app| {
        app.sessions.press_delete_session(&app.timeline);
        app.sessions
            .confirm_delete_session(&app.timeline, cancelled);
        let current = app
            .sessions
            .delete_ask()
            .expect("a previous answer cannot delete the copies")
            .question;
        std::fs::write(&changed, "The copy's words, changed.\n").expect("the changed copy");
        app.sessions.confirm_delete_session(&app.timeline, current);
    });
    assert!(
        !first.exists() && second.exists(),
        "the first file went, the changed one stayed"
    );
    assert!(said(&mut shell, "changed on disk"), "{:?}", shell.texts());
    shell.click("Undo delete Session 2: Mill");
    assert_eq!(
        std::fs::read(&first).expect("the first file is back"),
        mill_bytes,
        "the Undo of the file that went"
    );
    std::fs::write(&second, &mill_bytes).expect("the copy as it was");
    shell.update_app(|app| app.sessions.refresh());
    // Both go; a file at the second path stops the Undo there: the first comes back, the
    // second stays in the Trash with the Undo, and comes back once the path is free.
    open(&mut shell, mill);
    shell.click_through(&[
        "More actions for this session",
        "Delete session…",
        "id:delete-session-confirm",
    ]);
    assert!(!first.exists() && !second.exists(), "both files went");
    std::fs::write(&second, "In the way.\n").expect("a file in the way");
    shell.click("Undo delete Session 2: Mill");
    assert!(first.exists(), "the first file is back");
    assert_eq!(
        std::fs::read(&second).expect("the file in the way"),
        b"In the way.\n",
        "the file in the way stays"
    );
    assert!(
        said(&mut shell, "is in its place now"),
        "{:?}",
        shell.texts()
    );
    std::fs::remove_file(&second).expect("the file in the way goes");
    shell.click("Undo delete Session 2: Mill");
    assert_eq!(
        std::fs::read(&second).expect("the second file is back"),
        mill_bytes,
        "the Undo takes back the rest"
    );
    std::fs::remove_file(&copy_path).expect("the copy goes");
    shell.update_app(|app| app.sessions.refresh());
    // C: Gate, the newest session, with a fight's rest in it. A Timeline filter
    // by it shows every session once it is gone, without starting another game.
    shell.update_app(move |app| {
        app.timeline_page.edit_filters(|filters| {
            filters.session = Some(crate::timeline::page::Session::Named(gate))
        })
    });
    open(&mut shell, gate);
    shell.click_through(&["More actions for this session", "Delete session"]);
    assert!(!gate_path.exists(), "Gate went");
    assert_eq!(
        shell.update(|root, _, _| root.app.sessions.played_session()),
        crate::sessions::page::Played::No,
        "deleting a note does not start another game"
    );
    shell.click("Timeline");
    assert_eq!(
        shell.read(|root| root.app.timeline_page.list_filters().session),
        None,
        "a filter by a deleted session shows every session"
    );
    shell.click("Session");
    // A new session takes Gate's number and name; after a Timeline reload, Gate's event keeps
    // Gate's id.
    new_session(&mut shell, "Gate");
    let (new_gate, new_gate_path) = session(&mut shell, "Gate").expect("the new Gate");
    assert_eq!(new_gate_path, gate_path, "the same name");
    shell.update_app(|app| {
        app.timeline.save();
        app.timeline.reload();
    });
    let owners = shell.read_app(|app| {
        app.timeline
            .events()
            .iter()
            .map(|event| event.own_session())
            .collect::<Vec<_>>()
    });
    assert!(
        owners.contains(&Some(gate)) && !owners.contains(&Some(new_gate)),
        "a new note with a deleted session's name gets none of its events: {owners:?}"
    );
    // On a disk with no Trash, a delete asks first even with nothing linked, says it is for
    // good, and its button says so.
    open(&mut shell, new_gate);
    splat_campaign::file_batch::trash::set_test_trash(Default::default());
    shell.click_through(&["More actions for this session", "Delete session"]);
    assert!(
        said(
            &mut shell,
            "This disk has no Trash, so this deletes the note of Session 3: Gate for good."
        ) && shell.bounds("Delete for good").is_some(),
        "the dialog says the delete is for good: {:?}",
        shell.texts()
    );
    shell.click("Keep the session");
    assert!(new_gate_path.exists(), "Keep the session keeps it");
    shell.expect_unclipped("Session picker");
    splat_campaign::file_batch::trash::set_test_trash(
        splat_campaign::file_batch::trash::TestTrash {
            data: Some(shell.home().join(".data")),
            top: None,
        },
    );
    // The last session: its delete keeps its result and Undo on the empty page.
    for (id, title) in [(new_gate, "Gate"), (mill, "Mill"), (ford, "Ford")] {
        open(&mut shell, id);
        shell.click_through(&["More actions for this session", "Delete session"]);
        if shell.bounds("id:delete-session-confirm").is_some() {
            shell.click("id:delete-session-confirm");
        }
        assert!(session(&mut shell, title).is_none(), "{title} went");
    }
    assert!(said(&mut shell, "No session notes yet"), "the empty page");
    shell.capture("session-delete__03-empty-undo__1200x800");
    shell.click("Undo delete Session 1: Ford");
    assert_eq!(
        std::fs::read(&ford_path).expect("Ford's file is back"),
        ford_bytes,
        "the empty page's Undo puts back the exact bytes"
    );
    assert_eq!(selected(&mut shell), Some(ford), "and opens it");
}

#[test]
fn delete_within_session_search() {
    // Two matches with an unrelated session between them. Deleting the last match
    // leaves the search open instead of making the hidden note the new draft.
    let shell = &mut Shell::new("session-delete-filter", Seed::Campaign);
    new_session_on_page(shell, "East bank");
    let first = shell.selected_session();
    new_session(shell, "Hill");
    new_session(shell, "West bank");
    shell.choose_menu("Left panel view", "All sessions");
    shell.type_in("Search the sessions", "bank");
    shell.click_through(&["More actions for this session", "Delete session"]);
    assert_eq!(shell.selected_session(), first);
    shell.click_through(&["More actions for this session", "Delete session"]);
    assert_eq!(shell.selected_session(), None);
    shell.expect_unclipped("Clear session search");
    shell.click("Undo delete Session 1: East bank");
    assert_eq!(shell.selected_session(), first);
}

/// A template deleted from its editor comes back with the footer's Undo.
#[test]
fn template_delete_and_undo() {
    let mut shell = Shell::new("session-template-delete", Seed::Campaign);
    shell.click_through(&["Session", "Templates", "New template"]);
    shell.type_text("Downtime");
    shell.click_through(&["Discard draft…", "Keep the draft"]);
    shell.click("Template name");
    shell.press("escape");
    shell.expect_no_target("Template name", "Escape leaves the name for later");
    shell.click("New template");
    assert_eq!(
        shell.read_app(|app| app.sessions.gv_new_template_name().map(str::to_owned)),
        Some("Downtime".into())
    );
    shell.press("enter");
    shell.press("ctrl-end");
    shell.type_text("At the market.");
    assert!(
        shell
            .update_app(|app| app.sessions.gv_template())
            .unwrap()
            .file
            .unwrap()
            .1
            .words
            .ends_with("At the market.")
    );
    shell.expect_unclipped("id:template-source");
    shell.expect_unclipped("id:template-delete");
    let names = |shell: &mut Shell| {
        shell.read_app(|app| {
            app.sessions
                .gv_templates()
                .iter()
                .map(|t| t.name.clone())
                .collect::<Vec<_>>()
        })
    };
    shell.click("id:template-delete");
    assert!(!names(&mut shell).contains(&"Downtime".to_owned()));
    shell.click("Undo delete Downtime");
    assert!(
        names(&mut shell).contains(&"Downtime".to_owned()),
        "Undo delete brings the template back"
    );
    // Ctrl+S saves the template's words, and nothing saves while a modal is open over the app
    // (here the template's menu, which the root counts as one).
    let path = shell
        .update_app(|app| app.sessions.gv_template())
        .and_then(|view| view.file.map(|(path, ..)| path))
        .expect("the template's file");
    let file = || std::fs::read_to_string(&path).expect("the template's file");
    shell.click("Template text");
    shell.press("ctrl-end");
    shell.type_text("Rest days.");
    shell.right_click("id:template-row-Downtime");
    assert!(
        shell.update(|root, window, cx| root.modal_open(window, cx)),
        "the menu is open"
    );
    shell.press("ctrl-s");
    assert!(
        !file().contains("Rest days."),
        "nothing saves under a modal"
    );
    shell.press("escape");
    // The last letters, then Ctrl+S, as separate events with no settle and no task run between
    // (`type_then_press_unsettled`): the file has those letters. A draw can still come between
    // them, so a field that waits for the next draw is not tested here.
    shell.click("Template text");
    shell.press("ctrl-end");
    shell.type_then_press_unsettled(" Market day.", "ctrl-s");
    assert!(
        file().contains("Rest days. Market day."),
        "Ctrl+S right after the last letters saved them: {:?}",
        file()
    );

    // The selected row and editor share a draft. Let it follow a sync while
    // the menu stays open. Delete still belongs to the earlier reading.
    shell.right_click("id:template-row-Downtime");
    let outside = "# Downtime\n\nUpdated market.\n";
    std::fs::write(&path, outside).unwrap();
    shell.update_app(|app| app.check_files());
    assert!(
        shell
            .update_app(|app| app.sessions.gv_template())
            .unwrap()
            .file
            .unwrap()
            .1
            .words
            .contains("Updated market.")
    );
    shell.click(Query::menu("Delete"));
    assert_eq!(
        std::fs::read_to_string(&path).as_deref().ok(),
        Some(outside),
        "a refresh cannot retarget an open menu"
    );
    assert!(
        shell.texts().iter().any(|(text, _)| text
            == "Not deleted. “Downtime” changed. Look at it again, then delete it.")
    );
    shell.click("id:template-row-Downtime");

    // The delete is bound to the template's last read bytes. A sync lands just before the DM's
    // Delete, with no check of the files between (one update, no frame): Delete keeps the
    // synced words and says so.
    let synced = "# Downtime\r\n\nSynced words.\n";
    let target = path.clone();
    shell.update_app(move |app| {
        let delete = app.sessions.gv_template().unwrap().file.unwrap().3;
        std::fs::write(&target, synced).expect("the synced template");
        app.sessions.gv_delete_template(&delete);
    });
    assert_eq!(
        std::fs::read_to_string(&path).ok().as_deref(),
        Some(synced),
        "the synced words stay"
    );
    assert!(names(&mut shell).contains(&"Downtime".to_owned()));
    let refused = "Not deleted. “Downtime” changed on disk. Look at it again, then delete it.";
    assert!(
        shell.texts().iter().any(|(text, _)| text == refused),
        "the refusal names the template: {:?}",
        shell.texts()
    );
    // Once the page has read the file again, Delete removes it, and Undo puts back exactly the
    // bytes it removed.
    shell.update_app(|app| app.check_files());
    shell.click("id:template-delete");
    assert!(!path.exists());
    splat_campaign::file_batch::fail_folder_sync(true);
    shell.click("Undo delete Downtime");
    splat_campaign::file_batch::fail_folder_sync(false);
    assert_eq!(file(), synced, "Undo puts back the exact bytes");
    assert!(
        shell.has_text(|line| line.contains("the system did not confirm it")),
        "Template Undo reports a failed folder sync"
    );
    // Undo refuses when a file is at the template's path, and that file keeps its words.
    shell.click("id:template-delete");
    std::fs::write(&path, "Another computer’s template.").expect("a new file");
    shell.click("Undo delete Downtime");
    assert_eq!(file(), "Another computer’s template.");
    shell.update_app(|app| app.sessions.refresh());
    shell.expect_no_target(
        "Undo delete Downtime",
        "Reload ends Undo when a template returns",
    );

    // A template whose name was made by hand (two spaces, which a new template's name folds)
    // comes back at its own path with its own bytes. Its Undo is its own: an edit of another
    // template keeps it.
    let hand = path.with_file_name("Town  notes.md");
    let words = "# Town  notes\r\n\nMarket stalls.\n";
    std::fs::write(&hand, words).expect("a template made by hand");
    shell.update_app(|app| app.sessions.refresh());
    shell.click_through(&["id:template-row-Town  notes", "id:template-delete"]);
    assert!(!hand.exists());
    shell.update_app(|app| app.sessions.refresh());
    shell.click_through(&["id:template-row-Downtime", "Template text"]);
    shell.press("ctrl-end");
    shell.type_text(" Edited.");
    // An edit of another template keeps this template’s Undo: the click finds it.
    shell.click("Undo delete Town  notes");
    assert_eq!(
        std::fs::read_to_string(&hand).ok().as_deref(),
        Some(words),
        "Undo puts the template back at its own path, byte for byte"
    );

    // The list's keys (`kit::Keys`). While Downtime shows, the row menu of another template
    // deletes that template, not the shown one: it shows first, so its own draft is read.
    let downtime = file();
    shell.click("id:template-row-Downtime");
    // A sync edit of Town notes lands while its menu is open: the menu's Delete acts on the
    // bytes the row read, so the synced words stay and the refusal says why.
    shell.right_click("id:template-row-Town  notes");
    let synced_town = "# Town  notes\n\nSynced market stalls.\n";
    std::fs::write(&hand, synced_town).expect("the synced template");
    // The page reads the folder again (as its watcher does) while the menu stays open.
    shell.update_app(|app| app.sessions.refresh());
    shell.click(Query::menu("Delete"));
    assert_eq!(
        std::fs::read_to_string(&hand).ok().as_deref(),
        Some(synced_town),
        "the synced words of the row's template stay"
    );
    assert_eq!(file(), downtime, "the shown template keeps its file");
    assert!(
        shell
            .texts()
            .iter()
            .any(|(text, _)| text.contains("changed on disk")),
        "the refusal says why: {:?}",
        shell.texts()
    );
    shell.right_click("id:template-row-Town  notes");
    shell.click(Query::menu("Delete"));
    assert!(!hand.exists(), "the row menu deleted its own template");
    assert_eq!(file(), downtime, "the shown template keeps its file");
    shell.click("Undo delete Town  notes");
    assert!(hand.exists());
    // Delete on the keyboard's row does the same.
    shell.click("id:template-row-Town  notes");
    shell.press("delete");
    assert!(!hand.exists(), "Delete deleted the keyboard's template");
    assert_eq!(file(), downtime);
}

fn review_saved_body(shell: &mut Shell) -> String {
    let path = shell.read_app(|app| app.sessions.gv_selected_note().unwrap().path.clone());
    let file = std::fs::read_to_string(path).unwrap();
    let saved = crate::sessions::body_of(&file).to_owned();
    assert_eq!(saved, note_words(shell));
    saved
}

/// Undo in the page restores the heading and the Notes panel's protection of the plan.
#[test]
fn review_panel_after_whole_page_undo() {
    let mut shell = Shell::new("panel-page-undo-probe", Seed::Campaign);
    new_session_on_page(&mut shell, TITLE);
    let prefix = "## Plan for tonight\n\nKeep the ferry.\n\n";
    let before = format!("{prefix}## What happened\n\nA bell rang.\n\n");
    load_note(&mut shell, &before);
    shell.click("Note text");
    shell.press("ctrl-a backspace");
    assert_eq!(note_words(&mut shell), "");
    shell.press("ctrl-z");
    assert_eq!(note_words(&mut shell), before);
    // A sync writes a new sentence in front of the selected one, at the same path; both start
    // with the same words. A load is not an edit: no selection goes through it, so the next
    // word lands at the old caret's byte and leaves the new sentence whole.
    shell.update(|root, window, cx| {
        let note = page_note_handle(root);
        let at = note.read(cx).words.find("bell").unwrap();
        note.select(at..at + "bell".len(), window, cx);
        note.focus(window, cx);
    });
    let incoming = before.replace("A bell rang.", "A bell tolled.\nA bell rang.");
    load_note(&mut shell, &incoming);
    shell.type_text("Reed");
    shell.press("ctrl-s");
    assert_eq!(
        review_saved_body(&mut shell),
        incoming.replacen("bell", "bellReed", 1),
        "no selection goes through a load (page)"
    );
    shell.click("Timeline");
    shell.press("ctrl-j ctrl-a");
    shell.type_text("A heron flew.");
    shell.press("ctrl-s");
    assert_eq!(
        review_saved_body(&mut shell),
        format!("{prefix}A heron flew.")
    );
    // The same in the Notes panel.
    shell.update(|root, window, cx| {
        let note = panel_note_handle(root);
        let at = note.read(cx).words.find("heron").unwrap();
        note.select(at..at + "heron".len(), window, cx);
        note.focus(window, cx);
    });
    let incoming = note_words(&mut shell).replace("A heron flew.", "A heron dived.\nA heron flew.");
    load_note(&mut shell, &incoming);
    shell.type_text("Reed");
    shell.press("ctrl-s");
    assert_eq!(
        review_saved_body(&mut shell),
        incoming.replacen("heron", "heronReed", 1),
        "no selection goes through a load (panel)"
    );
}

/// Renaming a group used above and below the journal must leave new play notes in the journal.
#[test]
fn review_panel_after_group_rename() {
    let mut shell = Shell::new("panel-group-rename-probe", Seed::Campaign);
    new_session_on_page(&mut shell, TITLE);
    let before = "## Plan for tonight\n\n- [[Oar crew]]\n\n## What happened\n\nA bell rang.\n\n\n\n## Open threads\n\nAsk [[Oar crew]].\n";
    load_note(&mut shell, before);
    shell.click("Timeline");
    shell.update_and_notify(|root| root.app.sessions.rename_links("Oar crew", "Reed crew"));
    let renamed = before.replace("Oar crew", "Reed crew");
    assert_eq!(note_words(&mut shell), renamed);
    shell.press("ctrl-j");
    shell.type_text("A heron flew.");
    shell.press("ctrl-s");
    assert_eq!(
        review_saved_body(&mut shell),
        renamed.replace("A bell rang.\n\n", "A bell rang.\n\nA heron flew.")
    );
    // A sync moves the file, adds a plan line and changes the selected words: the panel takes
    // the new words whole, and no selection made on the old words is carried onto them. The
    // caret is the old caret's byte, clipped (rule M1: it was moved under the heading in K1).
    let old = shell.update(|root, window, cx| {
        let handle = panel_note_handle(root);
        let at = handle.read(cx).words.find("heron").unwrap();
        handle.select(at..at + "heron".len(), window, cx);
        handle.focus(window, cx);
        at + "heron".len()
    });
    let path = shell.read_app(|app| app.sessions.gv_selected_note().unwrap().path.clone());
    let incoming = std::fs::read_to_string(&path)
        .unwrap()
        .replace("A heron flew.", "Ivory bell. The rope snapped.")
        .replace(
            "- [[Reed crew]]\n",
            "- [[Reed crew]]\n- Bring a lantern, a coil of rope, chalk and bread for the walk north.\n",
        );
    let moved = path.with_file_name("Field journal.md");
    std::fs::rename(&path, &moved).unwrap();
    std::fs::write(&moved, &incoming).unwrap();
    shell.update_and_notify(|root| root.app.sessions.scan_folder_now());
    // The expected words are the incoming file's, not the draft's: a load that drops words
    // fails here.
    types_at_the_loaded_caret(&mut shell, crate::sessions::body_of(&incoming), old);
    assert_eq!(
        std::fs::read_to_string(&moved).unwrap(),
        incoming,
        "after Undo the moved file holds the incoming bytes"
    );
    // A sync leaves What happened as the note's last line, or right before the next heading.
    // The load writes nothing and asks for no save. The caret is the old caret's byte, clipped,
    // and the first word lands there (rule M1: in L2 it started a line of its own); one Ctrl+Z
    // gives back the loaded bytes. A second sync that changes only a property moves nothing.
    for tail in ["", "\n## Open threads\n"] {
        // As the DM leaves it: a fresh line under What happened (Ctrl+J closes the panel and
        // opens it again on that line), saved.
        load_note(
            &mut shell,
            "## What happened\n\nA bell rang.\n\n\n\n## Open threads\n",
        );
        shell.press("ctrl-j ctrl-j ctrl-s");
        let old = panel_caret_byte(&mut shell);
        let plan = "Follow the stream to the second footbridge. ".repeat(12);
        let incoming = format!("## Plan for tonight\n\n{plan}\n\n## What happened{tail}");
        load_note(&mut shell, &incoming);
        let path = shell.read_app(|app| app.sessions.gv_selected_note().unwrap().path.clone());
        let unsaved = shell.read_app(|app| {
            matches!(
                app.sessions.gv_draft_state(),
                Some(crate::sessions::DraftState::Unsaved)
            )
        });
        let file = std::fs::read_to_string(&path).unwrap();
        assert!(
            file.ends_with(&incoming) && !unsaved,
            "a load writes nothing and asks for no save"
        );
        // A property of its own each pass: a second `color` key would be properties that do not
        // parse, which Splat never writes over.
        let property = if tail.is_empty() {
            "color: green"
        } else {
            "mood: calm"
        };
        std::fs::write(
            &path,
            file.replacen("---\n", &format!("---\n{property}\n"), 1),
        )
        .unwrap();
        shell.update_and_notify(|root| root.app.sessions.check_disk_now());
        types_at_the_loaded_caret(&mut shell, &incoming, old);
    }
}

/// The Notes panel's caret, a byte of the whole note.
fn panel_caret_byte(shell: &mut Shell) -> usize {
    shell.update(|root, _, cx| {
        let read = panel_note_handle(root).read(cx);
        if read.reversed {
            read.selection.start
        } else {
            read.selection.end
        }
    })
}

/// On the page: after a load, a click at the drawn caret and a letter extend the heading the
/// caret is drawn after; nothing gives the letter a line of its own.
#[test]
fn page_click_after_a_load_types_at_the_drawn_caret() {
    let mut shell = Shell::new("page-click-after-load", Seed::Campaign);
    new_session_on_page(&mut shell, "Moss");
    let before = "Old ending.";
    load_note(&mut shell, before);
    let note = note_handle(&mut shell);
    shell.update(|_, window, cx| {
        note.set_caret(before.len(), window, cx);
        note.focus(window, cx);
    });
    let after = "## Reed";
    load_note(&mut shell, after);
    let at = shell.inspect(|cx| note.drawn_caret(cx).unwrap().center());
    shell.click_at(at);
    assert_eq!(shell.inspect(|cx| note.caret(cx)), after.len());
    shell.type_text("s");
    shell.press("ctrl-s");
    assert_eq!(review_saved_body(&mut shell), "## Reeds");
}

/// After a load of `loaded`: the caret is `old`, clipped into the words; a word typed lands
/// there; one Ctrl+Z gives back the loaded bytes.
fn types_at_the_loaded_caret(shell: &mut Shell, loaded: &str, old: usize) {
    let at = (0..=old.min(loaded.len()))
        .rev()
        .find(|at| loaded.is_char_boundary(*at))
        .unwrap_or(0);
    assert_eq!(
        panel_caret_byte(shell),
        at,
        "after a load the caret is its old byte, clipped"
    );
    shell.type_text("Wren");
    shell.press("ctrl-s");
    assert_eq!(
        review_saved_body(shell),
        format!("{}Wren{}", &loaded[..at], &loaded[at..]),
        "the word lands at the caret"
    );
    shell.press("ctrl-z ctrl-s");
    assert_eq!(
        review_saved_body(shell),
        loaded,
        "one Ctrl+Z gives back the loaded bytes"
    );
}

/// Ctrl+J opens the notes panel beside another page, with the note's slice from What happened;
/// its close icon closes it.
#[test]
fn notes_panel_beside_another_page() {
    let mut shell = Shell::new("session-notes-panel", Seed::Campaign);
    new_session_on_page(&mut shell, TITLE);
    // D1: words typed on the page are a step of the note's one history: Ctrl+Z in the panel
    // takes them back on the first press.
    shell.click("Note text");
    shell.press("ctrl-end");
    shell.type_text(" Typed on the page.");
    assert!(note_words(&mut shell).contains(" Typed on the page."));
    shell.click("Timeline");
    shell.press("ctrl-j");
    assert!(shell.notes_open());
    shell.press("ctrl-z");
    assert!(
        !note_words(&mut shell).contains(" Typed on the page."),
        "Ctrl+Z in the panel steps the history the page's typing made: {:?}",
        note_words(&mut shell)
    );
    let slice = panel_words(&mut shell);
    assert!(
        slice.starts_with("## What happened"),
        "the panel holds the note from What happened: {slice:?}"
    );
    shell.capture("session-notes__38-notes-panel__1200x800");
    shell.expect_unclipped("Sections");
    shell.expect_unclipped("Source");
    shell.click("id:session-source");
    assert!(
        shell.has_target("Formatted"),
        "the source button switches the panel editor"
    );
    shell.press("ctrl-e");
    shell.expect_unclipped("Source");
    shell.press("ctrl-a escape");
    assert!(shell.notes_open(), "the editor gets the first Escape");
    let editor = shell.read(panel_note_handle);
    assert!(shell.inspect(|cx| editor.read(cx).selection.is_empty()));
    shell.press("escape");
    assert!(!shell.notes_open(), "a second Escape closes Notes");
    shell.press("ctrl-j");
    // A press in the panel's padding around the note, or on its scroll bar, keeps the caret.
    let h = shell.read(panel_note_handle);
    let frame = shell.bounds("Note text").unwrap();
    crate::gui::kit::note_editor::tests::a_press_in_the_hosts_padding_keeps_the_caret(
        &mut shell,
        &h,
        frame,
        "panel",
        // The room below the last block: a press there puts the caret at the note’s end.
        &["below"],
    );

    // The first word on a fresh line keeps the caret and the next heading in place.
    let before = note_words(&mut shell);
    let positions = |shell: &mut Shell| {
        shell.settle();
        let note = shell.read(panel_note_handle);
        let caret = shell
            .inspect(|cx| note.caret_bounds(cx))
            .expect("the caret");
        let next = shell
            .text_bounds(|text| text == "People and places")
            .expect("the next heading");
        (caret, next.top())
    };
    for word in ["Ferry", "Gate"] {
        shell.press("ctrl-j ctrl-j");
        let (caret, next) = positions(&mut shell);
        if word == "Gate" {
            shell.click_at(caret.center());
            shell.press("ctrl-b");
        }
        shell.type_text(word);
        let (typed, after) = positions(&mut shell);
        assert_eq!((typed.top(), after), (caret.top(), next), "{word}");
    }
    assert!(
        note_words(&mut shell)
            .contains("## What happened\n\nFerry\n\n**Gate**\n\n## People and places")
    );
    shell.press("ctrl-z ctrl-z");
    assert_eq!(note_words(&mut shell), before);

    for breaks in ["\n", "\n\n\n"] {
        let spaced = format!("## What happened\n\nFirst.{breaks}## People and places\n");
        set_note(&mut shell, &spaced);
        shell.press("ctrl-j ctrl-j");
        let (caret, next) = positions(&mut shell);
        shell.type_text("Second.");
        let (typed, after) = positions(&mut shell);
        assert_eq!(
            (typed.top(), after),
            (caret.top(), next),
            "spacing after {breaks:?}"
        );
        assert_eq!(
            note_words(&mut shell),
            "## What happened\n\nFirst.\n\nSecond.\n\n## People and places\n"
        );
        shell.press("ctrl-z");
        assert_eq!(note_words(&mut shell), spaced);
    }

    // D1, D2 and D4 in the panel's own column; D9: the panel shows a window of the note, and a
    // drag above its first row selects to the window's start, never above it.
    let long = long_note(&before);
    set_note(&mut shell, &long);
    let panel = shell.read(panel_note_handle);
    let start = window_start(&long);
    let reset = panel.clone();
    shell.update(move |_, window, cx| reset.set_caret(start, window, cx));
    crate::gui::kit::note_editor::tests::page_drag(
        &mut shell,
        &panel,
        &long,
        "The ferryman waits",
        "Gulls circle",
    );
    let reset = panel.clone();
    shell.update(move |_, window, cx| reset.set_caret(start, window, cx));
    let column = shell.update({
        let panel = panel.clone();
        move |_, _, cx| panel.scroll(cx).bounds()
    });
    let words = shell
        .unique_text(|drawn, bounds| {
            drawn.contains("Gulls circle") && column.contains(&bounds.center())
        })
        .expect("drawn in the panel")
        .1;
    use crate::gui::harness::MouseInput::{Down, Move, Up};
    let press = gpui::point(words.left() + gpui::px(4.0), words.center().y);
    let anchor = crate::gui::kit::note_editor::tests::stop_under(&mut shell, &panel, press);
    let none = gpui::Modifiers::default();
    shell.mouse(Down, press, none);
    let above = gpui::point(press.x, column.top() - gpui::px(20.0));
    shell.mouse(Move, above, none);
    shell.mouse(Up, above, none);
    let read = shell.inspect(|cx| panel.read(cx));
    assert_eq!(
        (read.selection, read.reversed),
        (start..anchor, true),
        "D9: above the panel's first row is its window's start"
    );
    // R4: Ctrl+J closes the panel during a drag past its column's bottom, and the release comes
    // then: the hidden column does not scroll. Shown again, it stays still.
    let panel = shell.read(panel_note_handle);
    let reset = panel.clone();
    shell.update(move |_, window, cx| reset.set_caret(start, window, cx));
    let line = shell.update({
        let panel = panel.clone();
        move |_, _, cx| panel.bounds_at(start, cx).unwrap()
    });
    let from = gpui::point(line.left(), line.center().y);
    let below = gpui::point(from.x, column.bottom() + gpui::px(20.0));
    shell.mouse(Down, from, none);
    shell.mouse(Move, below, none);
    shell.press("ctrl-j");
    assert!(!shell.notes_open(), "the panel closed");
    shell.mouse(Up, below, none);
    let offset = |shell: &mut Shell| {
        let panel = panel.clone();
        shell.inspect(|cx| panel.scroll(cx).offset().y)
    };
    let hidden = offset(&mut shell);
    shell.wait(std::time::Duration::from_millis(100));
    assert_eq!(
        offset(&mut shell),
        hidden,
        "R4: the hidden panel does not scroll"
    );
    shell.press("ctrl-j");
    assert!(shell.notes_open(), "the panel is back");
    let shown = offset(&mut shell);
    shell.wait(std::time::Duration::from_millis(100));
    assert_eq!(
        offset(&mut shell),
        shown,
        "R4: shown again, the panel stays still"
    );
    set_note(&mut shell, &before);
    // A stray click leaves the keyboard on nothing: what the DM types still goes in the note.
    shell.update(|root, window, cx| window.focus(&root.focus, cx));
    shell.type_text("Stray words");
    let slice = panel_words(&mut shell);
    assert!(
        slice.contains("Stray words"),
        "words typed on nothing go in the note: {slice:?}"
    );
    shell.update(|root, window, cx| {
        let note = panel_note_handle(root);
        let at = note.read(cx).words.find("Stray words").unwrap();
        note.set_caret(at, window, cx);
        window.focus(&root.focus, cx);
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("Fir\r\nAsh".into()));
    });
    shell.press("ctrl-v");
    shell.type_text("Q");
    assert!(
        note_words(&mut shell).contains("Fir\nAshQStray words"),
        "the next letter belongs at the end of the pasted words: {:?}",
        note_words(&mut shell)
    );
    // The same paste beside the panel takes a local image as it does in the editor.
    let map = shell.campaign().path.join("Panel map.png");
    std::fs::write(&map, b"\x89PNG\r\n\x1a\nimage").unwrap();
    let uri = url::Url::from_file_path(&map).unwrap().to_string();
    shell.update(move |root, window, cx| {
        window.focus(&root.focus, cx);
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(uri));
    });
    shell.press("ctrl-v");
    assert!(note_words(&mut shell).contains("AshQ![[Panel map.png]]Stray words"));
    shell.press("ctrl-z");
    assert!(note_words(&mut shell).contains("AshQStray words"));
    shell.update(|root, window, cx| {
        let note = panel_note_handle(root);
        let at = note.read(cx).words.find("Stray words").unwrap();
        note.set_caret(at, window, cx);
        window.focus(&root.focus, cx);
        cx.write_to_clipboard(gpui::ClipboardItem::new_string_with_metadata(
            "Warning: ".into(),
            "<strong>Warning</strong>: ".into(),
        ));
    });
    shell.press("ctrl-v");
    assert!(
        note_words(&mut shell).contains("**Warning**:Stray words"),
        "rich paste beside the page goes in the Notes panel"
    );
    shell.press("ctrl-z");
    assert!(!note_words(&mut shell).contains("Warning"));
    // A delayed paste cannot replace a selection made after the paste request.
    let before = note_words(&mut shell);
    let editor = shell.read(panel_note_handle);
    shell.update(|root, window, cx| {
        use gpui::InputHandler as _;
        let mut panel = super::note::page_text(root).unwrap();
        panel.paste(gpui::ClipboardItem::new_string("Late".into()), window, cx);
        let at = before.find("Stray words").unwrap();
        editor.select(at..at + "Stray words".len(), window, cx);
    });
    shell.settle();
    assert_eq!(
        note_words(&mut shell),
        before,
        "the paste belongs to the earlier selection"
    );
    // Beside every page, a press on its blank room leaves the keyboard with no control: the
    // walk at the end of this test.
    shell.click("DM screen");
    assert!(shell.notes_open());
    // Issue 984 in the panel: Ctrl+B on a selection puts strong marks around it, and one
    // Ctrl+Z takes them back.
    let unmarked = note_words(&mut shell);
    shell.update(|root, window, cx| {
        let note = panel_note_handle(root);
        let at = note.read(cx).words.find("Stray words").unwrap();
        note.select(at..at + "Stray".len(), window, cx);
        note.focus(window, cx);
    });
    shell.press("ctrl-b");
    assert!(
        note_words(&mut shell).contains("**Stray** words"),
        "Ctrl+B in the panel: {:?}",
        note_words(&mut shell)
    );
    shell.press("ctrl-z");
    assert_eq!(note_words(&mut shell), unmarked, "one Ctrl+Z in the panel");
    // The panel is a window on the whole note: its caret is a byte of the note, so a change of
    // where the window starts moves nothing. Each case: the caret placed, a letter, a repaint, a
    // second letter; both letters land together at the caret's words.
    let panel_caret = |shell: &mut Shell, at: &dyn Fn(&str) -> usize| {
        shell.update(|root, window, cx| {
            let note = panel_note_handle(root);
            let words = note.read(cx).words.to_string();
            note.set_caret(at(&words), window, cx);
            note.focus(window, cx);
        });
    };
    // Where the panel's window starts: read from the words and the panel's selection.
    let window_start =
        |shell: &mut Shell| shell.update(|root, _, cx| panel_note_handle(root).window(cx).start);

    let old_words = note_words(&mut shell);
    let mut heading_errors = Vec::new();
    for (sample, expected) in [
        ("Early plans.\n\n# Reed\n", 0),
        (
            "Early plans.\n\n## What happened later\n\nThe marsh froze.\n",
            0,
        ),
        (
            "Early plans.\n\n## What happened later\n\n## What happened\n\nLow tide.\n",
            "Early plans.\n\n## What happened later\n\n".len(),
        ),
        (
            "First plan.\n\nA second plan.\n\n## What happened\n\nTide.\n",
            "First plan.\n\nA second plan.\n\n".len(),
        ),
        // A blank after the heading's text, or another level, is the same heading: the first.
        (
            "Early plans.\n\n## What happened \n\nA kite.\n\n## What happened\n\nB.\n",
            "Early plans.\n\n".len(),
        ),
        (
            "Early plans.\n\n### What happened\n\nA kite.\n",
            "Early plans.\n\n".len(),
        ),
    ] {
        load_note(&mut shell, sample);
        // After a load the caret is its old byte, clipped (rule M1), and a caret above the
        // part widens the window: the part is read with the caret in it, at the note's end.
        shell.update(|root, window, cx| {
            let handle = panel_note_handle(root);
            handle.select(sample.len()..sample.len(), window, cx);
        });
        let actual = window_start(&mut shell);
        if actual != expected {
            heading_errors.push((sample, expected, actual));
        }
    }
    load_note(&mut shell, &old_words);
    // Hide the panel, then edit the prefix on the page until its old revision leaves the log.
    // (Its close button: beside the DM screen, Ctrl+J gives the section tile the keyboard.)
    let load = shell.read_app(|app| app.sessions.gv_note_snapshot().unwrap().load);
    shell.click("Close Notes");
    assert!(!shell.notes_open());
    shell.click_through(&["Session", "Note text"]);
    shell.press("ctrl-home");
    shell.type_text(&"fern ".repeat(18));
    shell.click("Timeline");
    shell.press("ctrl-j");
    assert_eq!(
        shell.read_app(|app| app.sessions.gv_note_snapshot().unwrap().load),
        load
    );
    let latest = note_words(&mut shell);
    let heading_now = latest.find("## What happened").unwrap();
    shell.press("ctrl-home ctrl-a");
    let panel_selection = shell.update(|root, _, cx| panel_note_handle(root).read(cx).selection);
    assert!(
        heading_errors.is_empty() && panel_selection == (heading_now..latest.len()),
        "loaded heading errors: {heading_errors:?}; reopened selection {panel_selection:?}, expected {heading_now}..{}",
        latest.len()
    );
    // In the heading: the first letter changes where the window starts (no `## What happened`
    // any more), the second still lands after it.
    let before = note_words(&mut shell);
    let heading = before.find("## What happened").unwrap();
    assert!(
        window_start(&mut shell) == heading && heading > 0,
        "the window starts at the heading"
    );
    panel_caret(&mut shell, &|words| {
        words.find("## What happened").unwrap() + 3
    });
    shell.type_text("X");
    shell.type_text("Y");
    assert_eq!(
        note_words(&mut shell),
        before.replacen("## What happened", "## XYWhat happened", 1),
        "letters typed in the heading land together"
    );
    assert_eq!(
        window_start(&mut shell),
        0,
        "while no heading matches, the panel shows the whole note"
    );
    set_note(&mut shell, &before);
    let prefix = "Old plan.\n\n";
    let panel = "## What happened\n\n- [ ] Fetch rope.\n\nLaurel.";
    let sample = format!("{prefix}{panel}");
    load_note(&mut shell, &sample);
    panel_caret(&mut shell, &|_| prefix.len());
    shell.press("backspace shift-left shift-up");
    assert_eq!(note_words(&mut shell), sample);
    shell.update(|root, _, cx| {
        let selection = panel_note_handle(root).read(cx).selection;
        assert_eq!(selection, prefix.len()..prefix.len());
    });
    shell.press("ctrl-a");
    shell.type_text("Reed.");
    assert_eq!(note_words(&mut shell), format!("{prefix}Reed."));
    set_note(&mut shell, &sample);
    panel_caret(&mut shell, &str::len);
    shell.type_text(" /");
    assert!(shell.bounds("Link picker").is_some());
    shell.press("escape");
    assert_eq!(note_words(&mut shell), format!("{sample} /"));
    // The open paragraph is Laurel. The whole panel switches, including its
    // heading, but the plan above the window stays out of view.
    shell.press("ctrl-e");
    assert!(shell.shows_text("## What happened"));
    assert!(!shell.shows_text("Old plan."));
    assert_eq!(window_start(&mut shell), prefix.len());
    shell.press("ctrl-e");
    assert!(shell.shows_text("What happened"));
    let task_box = shell.expect_bounds("Open task: Fetch rope.", "the unchecked task");
    shell.click_at(task_box.center());
    assert_eq!(
        note_words(&mut shell),
        format!("{} /", sample.replacen("[ ]", "[x]", 1))
    );
    shell.press("ctrl-z");
    assert_eq!(note_words(&mut shell), format!("{sample} /"));
    let duplicate = format!("{before}\n## What happened\nThe lantern burned low.\n");
    load_note(&mut shell, &duplicate);
    panel_caret(&mut shell, &|words| {
        words.find("## What happened").unwrap() + 3
    });
    shell.type_text("X");
    shell.type_text("Y");
    assert_eq!(
        note_words(&mut shell),
        duplicate.replacen("## What happened", "## XYWhat happened", 1),
        "typing in the first of two headings keeps both letters together"
    );
    assert_eq!(
        window_start(&mut shell),
        heading,
        "the panel shows from the first heading while the caret is in it"
    );
    set_note(&mut shell, &before);
    // At the very start of the window, formatted text keeps the heading.
    panel_caret(&mut shell, &|words| words.find("## What happened").unwrap());
    shell.type_text("X");
    shell.type_text("Y");
    assert_eq!(
        note_words(&mut shell),
        before.replacen("## What happened", "## XYWhat happened", 1),
        "the hidden heading marker stays in front of the letters"
    );
    set_note(&mut shell, &before);
    // In source the same byte is before the heading marker.
    panel_caret(&mut shell, &|words| words.find("## What happened").unwrap());
    shell.press("ctrl-e");
    assert!(shell.update(|root, _, cx| panel_note_handle(root).is_source(cx)));
    shell.type_text("X");
    shell.type_text("Y");
    assert_eq!(
        note_words(&mut shell),
        before.replacen("## What happened", "XY## What happened", 1),
        "letters typed at the window's start land together"
    );
    shell.press("ctrl-e");
    set_note(&mut shell, &before);
    // The caret never goes above the window: Left and Up at its start stay, Ctrl+Home and
    // Ctrl+A act on its start.
    let panel_selection =
        |shell: &mut Shell| shell.update(|root, _, cx| panel_note_handle(root).read(cx).selection);
    panel_caret(&mut shell, &|words| {
        words.find("## What happened").unwrap() + 3
    });
    shell.press("ctrl-home");
    assert_eq!(
        panel_selection(&mut shell),
        heading..heading,
        "Ctrl+Home goes to the window's start"
    );
    for key in ["left", "up"] {
        shell.press(key);
        assert_eq!(
            panel_selection(&mut shell),
            heading..heading,
            "{key} at the window's start stays"
        );
    }
    shell.press("ctrl-a");
    assert_eq!(
        panel_selection(&mut shell),
        heading..before.len(),
        "Ctrl+A selects the window"
    );
    assert_eq!(
        note_words(&mut shell),
        before,
        "no key above changed a word"
    );
    // A write above the window, from the page, while the panel holds a selection: the window
    // moves with the words, and the selection stays on its words.
    shell.update(|root, window, cx| {
        let note = panel_note_handle(root);
        let words = note.read(cx).words.to_string();
        let at = words.find("Stray words").unwrap();
        note.select(at..at + "Stray".len(), window, cx);
        note.focus(window, cx);
    });
    let above = format!("Ash and fir.\n\n{before}");
    set_note(&mut shell, &above);
    assert!(
        window_start(&mut shell) > heading,
        "the window moved down with the words"
    );
    shell.update(|root, _, cx| {
        let read = panel_note_handle(root).read(cx);
        assert_eq!(
            &read.words[read.selection.clone()],
            "Stray",
            "the panel's selection stays on its words after a write above the window"
        );
    });
    shell.type_text("Q");
    assert_eq!(
        note_words(&mut shell),
        above.replacen("Stray words", "Q words", 1),
        "the next letter replaces the selected words"
    );
    set_note(&mut shell, &before);
    // The note's own write (here the page's words) keeps the panel's typing history: Ctrl+Z
    // still takes something back.
    let words = note_words(&mut shell);
    set_note(&mut shell, &format!("{words}Page words.\n"));
    let before = panel_words(&mut shell);
    assert!(before.contains("Page words."));
    shell.press("ctrl-z");
    let after = panel_words(&mut shell);
    assert_ne!(
        after, before,
        "the panel's Undo history stays under the own write"
    );
    // The recording summary is the note's own write too: the panel's history stays under it.
    assert!(shell.update_app(|app| app.sessions.simulate_add_to_note("A first summary.")));
    shell.settle();
    let before = panel_words(&mut shell);
    assert!(
        before.contains("A first summary."),
        "the panel shows the summary: {before:?} of {:?}",
        note_words(&mut shell)
    );
    shell.press("ctrl-z");
    let after = panel_words(&mut shell);
    assert_ne!(
        after, before,
        "the panel's Undo history stays under the summary"
    );
    // Typed and saved, Notes hidden; an outside edit of the note's end, which the disk check
    // reloads; the app's summary before Notes draws again. The reload ends the panel's Undo: Ctrl+Z
    // there takes out neither the outside words nor the app's.
    shell.type_text(" Before the reload.");
    shell.update_app(|app| app.sessions.flush());
    shell.press("ctrl-j");
    assert!(!shell.notes_open(), "Notes is hidden");
    let path = session_file(&mut shell);
    let file = || std::fs::read_to_string(&path).expect("the note's file");
    std::fs::write(&path, format!("{}Outside words.\n", file())).expect("the outside edit");
    shell.update_and_notify(|root| root.app.sessions.check_disk_now());
    assert!(
        note_words(&mut shell).ends_with("Outside words.\n"),
        "the disk check reloaded the outside edit"
    );
    assert!(shell.update_app(|app| app.sessions.simulate_add_to_note("A second summary.")));
    shell.press("ctrl-j");
    assert!(shell.notes_open(), "Notes is back");
    shell.click("Note text");
    let reloaded = panel_words(&mut shell);
    assert!(
        reloaded.contains("Outside words.") && reloaded.contains("A second summary."),
        "the panel shows the reload and the summary: {reloaded:?}"
    );
    let mut undone = Vec::new();
    for _ in 0..4 {
        shell.press("ctrl-z");
        undone.push(panel_words(&mut shell));
    }
    shell.update_app(|app| app.sessions.flush());
    // The summary went in while Notes was hidden. It is the first step Ctrl+Z
    // takes back in Notes. No Ctrl+Z reaches past the reload.
    assert!(!undone[0].contains("A second summary."));
    let kept =
        |words: &str| words.contains(" Before the reload.") && words.contains("Outside words.");
    assert!(
        undone.iter().all(|words| kept(words)) && kept(&file()),
        "n0-panel-reload: Ctrl+Z in Notes takes out neither the outside words nor what was \
         typed before the reload: {reloaded:?} then {undone:?}, saved {:?}",
        file()
    );
    assert!(
        !file().contains("A second summary."),
        "the summary, an own write while Notes was hidden, is a step of the note's history: {:?}",
        file()
    );
    // The DM selects "bell" in the panel. Lookup covers the notes, and the program writes
    // rewards under `Loot and rewards`, after the selection. Lookup closes, the notes come back
    // with "bell" still selected, and the DM types over it with no click: the word is gone, its
    // neighbours, the heading and the rewards stay.
    shell.click("Note text");
    let words = note_words(&mut shell);
    set_note(
        &mut shell,
        &words.replace("## What happened\n", "## What happened\n\nThe bell rang.\n"),
    );
    let bell = |shell: &mut Shell| {
        // A byte of the whole note: the panel's editor takes and gives no other.
        let words = note_words(shell);
        let at = words.find("bell rang.").expect("the sentence");
        at..at + "bell".len()
    };
    let range = bell(&mut shell);
    shell.update(|root, window, cx| {
        let handle = panel_note_handle(root);
        handle.focus(window, cx);
        handle.select(range, window, cx);
    });
    // The rail's Lookup: Ctrl+K on selected words links them (the note editor's link picker).
    shell.click("Lookup");
    assert!(shell.lookup_open(), "Lookup covers the notes");
    let words = note_words(&mut shell);
    let rewards = "## Loot and rewards\n\n- [[Timeline#^t-test|Bridge]]\n  - 30 gp\n";
    set_note(&mut shell, &words.replace("## Loot and rewards\n", rewards));
    shell.press("escape");
    assert!(
        shell.read_app(|app| !app.lookup.open && app.sessions.notes_open),
        "the notes come back"
    );
    let handle = shell.read(panel_note_handle);
    let selected = shell.inspect(|cx| handle.read(cx).selection);
    let wanted = bell(&mut shell);
    assert_eq!(
        selected, wanted,
        "the selection is kept: the write did not touch it"
    );
    // Explicit returns from either panel must resume that same selection too.
    for (panel, key) in [("Lookup", false), ("Trackers", true)] {
        shell.click(panel);
        if key {
            shell.press("ctrl-j");
        } else {
            shell.click("Notes (waiting)");
        }
        assert_eq!(
            shell.inspect(|cx| handle.read(cx).selection),
            wanted,
            "return from {panel}"
        );
    }
    shell.type_text("gong");
    shell.press("ctrl-s");
    let path = session_file(&mut shell);
    let file = std::fs::read_to_string(&path).expect("the note's file");
    assert!(
        file.contains("## What happened\n\nThe gong rang.\n")
            && !file.contains("bell")
            && file.contains(rewards),
        "the typed word replaced the selection; the rest stays: {file:?}"
    );
    // Keep editing the local draft while the comparison protects the outside words.
    let note_top = shell.expect_unclipped("Note text").top();
    shell.update_and_notify(|root| root.app.sessions.simulate_conflict());
    let outside = std::fs::read_to_string(&path).unwrap();
    shell.expect_unclipped("Note text");
    shell.press("ctrl-end");
    shell.type_text("The bell stopped.");
    shell.press("ctrl-s");
    assert!(note_words(&mut shell).ends_with("The bell stopped."));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), outside);
    assert_eq!(shell.expect_unclipped("Note text").top(), note_top);
    shell.capture("session-notes-panel__02-conflict__1200x800");
    shell.click("Close Notes");
    assert!(!shell.notes_open());
    shell.expect_no_target("Session note comparison", "the panel is closed");
    assert!(shell.has_text(|words| words.contains("Keep writing in your local draft")));
    shell.expect_unclipped("Copy my draft");
    shell.expect_unclipped("Overwrite with my draft");
    shell.expect_unclipped("Use disk version");
    shell.press("ctrl-j");
    shell.click("Compare changes");
    shell.expect_unclipped("Session note comparison");
    let draft = note_words(&mut shell);
    let focused = |label| {
        use crate::gui::kit::probe;
        probe::focused().is_some_and(|(focus, _)| Some(focus) == probe::find(label))
    };
    assert!(
        (0..80).any(|_| {
            shell.press("tab");
            focused("Copy my draft")
        }),
        "Tab reaches the safe choice in the panel"
    );
    shell.press("enter");
    assert_eq!(shell.clipboard_text().as_deref(), Some(draft.as_str()));
    shell.expect_unclipped("Copied");
    assert_eq!(note_words(&mut shell), draft, "Copy kept the whole draft");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), outside);
    assert!(shell.read_app(|app| app.sessions.gv_conflict()));
    shell.press("tab");
    assert!(focused("Use disk version"));
    shell.press("tab");
    assert!(focused("Overwrite with my draft"));
    shell.press("shift-tab enter");
    assert!(note_words(&mut shell).contains("Written in Obsidian."));
    let owner = selected_label(&mut shell).unwrap();
    let undo = crate::design::outcome::UndoStep::of(crate::design::outcome::Verb::Reload, owner);
    shell.click(&undo.label());
    assert_eq!(
        note_words(&mut shell),
        draft,
        "Undo restored the copied draft"
    );
    shell.press("ctrl-s");
    assert!(shell.read_app(|app| app.sessions.gv_conflict()));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), outside);
    // A long note builds only the rows near the view, in both modes and in the panel.
    use crate::gui::kit::markdown::rows_built;
    let mut shell = Shell::new("session-notes-panel", Seed::Campaign);
    new_session_on_page(&mut shell, TITLE);
    let words = format!(
        "# Session\n\n## What happened\n\n{}",
        "Words on the road.\n\n".repeat(300)
    );
    set_note(&mut shell, &words);
    let write = rows_built(&mut shell);
    assert!(
        write.rows >= 300 && write.built < 100,
        "the editor builds only the rows near its view: {write:?}"
    );
    shell.click("id:session-source");
    let read = rows_built(&mut shell);
    assert!(
        read.rows >= 300 && read.built < 100,
        "source builds only the rows near its view: {read:?}"
    );
    shell.click("Timeline");
    shell.press("ctrl-j");
    let panel = rows_built(&mut shell);
    assert!(
        panel.rows >= 300 && panel.built < 100,
        "The Notes panel builds only the rows near its view: {panel:?}"
    );
    // Beside every page, a press on blank room inside the page's own body leaves the keyboard
    // with no control (the shell's page area, `SplatRoot::page_area`): an input method's
    // composition, then words typed or pasted, go in the note and are saved. A page with a
    // focusable element of its own around its content would take the keyboard at that press,
    // and the words would be lost.
    let mut shell = Shell::new("session-notes-panel", Seed::Campaign);
    new_session_on_page(&mut shell, TITLE);
    shell.click_through(&["Play session", "Timeline"]);
    shell.press("ctrl-j");
    assert!(shell.notes_open());
    // A press on the rail's blank room (between its pages and Lookup) takes the keyboard from a
    // control to the page area too, as a press on the page's blank room does.
    let note = shell.read(panel_note_handle);
    shell.update(|_, window, cx| note.focus(window, cx));
    let rail = shell.update(|root, window, cx| root.rail_width(window, cx));
    let (campaign, lookup) = (
        shell.expect_bounds("Campaign", "the rail's Campaign"),
        shell.expect_bounds("Lookup", "the rail's Lookup"),
    );
    assert!(campaign.right() <= rail && campaign.bottom() < lookup.top());
    assert!(!shell.update(|root, window, _| root.focus.is_focused(window)));
    shell.click_at(gpui::point(
        campaign.center().x,
        (campaign.bottom() + lookup.top()) / 2.0,
    ));
    assert!(
        shell.update(|root, window, _| root.focus.is_focused(window)),
        "a press on the rail's blank room leaves the keyboard with no control"
    );
    // Each page whose press gave the keyboard to an element of its own.
    let mut taken = Vec::new();
    // The run comes last: an open run changes the other pages (the run strip, the DM screen's
    // run tile).
    for page in [
        Page::Timeline,
        Page::Encounters,
        Page::World,
        Page::Party,
        Page::Library,
        Page::Campaign,
        Page::Settings,
        Page::Screen,
        Page::Sessions,
        Page::Run,
    ] {
        // Every page by name: a new page does not compile until it has its row here.
        let blank = match page {
            // The Session page has the note itself; the Notes panel is never beside it.
            Page::Sessions => continue,
            // The blank room between Party and the encounter tile below it.
            Page::Screen => {
                shell.click("DM screen");
                let (party, next) = (
                    shell.expect_bounds("tile Party", "the party tile"),
                    shell.expect_bounds("tile Fights and groups", "the encounter tile"),
                );
                let blank = gpui::point(party.center().x, (party.bottom() + next.top()) / 2.0);
                assert!(
                    party.bottom() < blank.y && blank.y < next.top(),
                    "a gutter between the tiles: {party:?} {next:?}"
                );
                blank
            }
            Page::Run => {
                crate::gui::pages::run::test_open::open_saved(&mut shell, crate::fixtures::RUN);
                if !shell.read(|root| root.app.sessions.notes_open) {
                    shell.press("ctrl-j");
                }
                run_blank(&mut shell)
            }
            // The entry list fills the left: the reader's blank room.
            Page::Library => {
                shell.click(page.name());
                page_blank(&mut shell, Corner::BottomRight)
            }
            // The Campaign page opens on Packages: the corner is in the Packages tab's body.
            Page::Encounters
            | Page::Timeline
            | Page::World
            | Page::Party
            | Page::Campaign
            | Page::Settings => {
                shell.click(page.name());
                page_blank(&mut shell, Corner::BottomLeft)
            }
        };
        assert_eq!(shell.page(), page);
        assert!(
            shell.notes_open(),
            "{page:?}: the Notes panel is beside the page"
        );
        shell.click_at(blank);
        if !shell.update(|root, window, _| root.focus.is_focused(window)) {
            taken.push(page);
            continue;
        }
        // An input method's composition, before any plain key: GPUI gives the platform the page
        // area's text input (the note's), and the platform sends it the marked text, then the
        // commit. The note's editor takes the keyboard and holds the composition.
        let mut platform = shell
            .read(|root| root.pages.sessions.note.platform_text.clone())
            .unwrap_or_else(|| panic!("{page:?}: the page area gives the platform a text input"));
        let composed = format!("仮名{}", page.name());
        shell.update(|_, window, cx| {
            use gpui::InputHandler as _;
            platform.replace_and_mark_text_in_range(None, "kana", None, window, cx);
            assert!(
                platform.marked_text_range(window, cx).is_some(),
                "{page:?}: the note's editor holds the composition"
            );
            platform.replace_text_in_range(None, &composed, window, cx);
        });
        // The keyboard is the note's now: each of the next words starts with a press on the
        // page's blank room again.
        shell.click_at(blank);
        assert!(
            shell.update(|root, window, _| root.focus.is_focused(window)),
            "{page:?}: a press on the blank room takes the keyboard from the note"
        );
        let typed = format!("Typed beside {}", page.name());
        shell.type_text(&typed);
        shell.click_at(blank);
        assert!(
            shell.update(|root, window, _| root.focus.is_focused(window)),
            "{page:?}: a press on the blank room takes the keyboard from the note"
        );
        let pasted = format!("Pasted beside {}", page.name());
        shell.update(|_, _, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(pasted.clone()));
        });
        shell.press("ctrl-v");
        let words = note_words(&mut shell);
        assert!(
            words.contains(&composed) && !words.contains("kana"),
            "{page:?}: the composed word is in the note, its marked text gone: {words:?}"
        );
        assert!(
            words.contains(&typed) && words.contains(&pasted),
            "{page:?}: words typed and pasted beside the page go in the note: {words:?}"
        );
        shell.press("ctrl-s");
        let path = session_file(&mut shell);
        let file = std::fs::read_to_string(&path).expect("the note's file");
        assert!(
            [&composed, &typed, &pasted]
                .iter()
                .all(|words| file.contains(words.as_str())),
            "{page:?}: the note's words are saved: {file:?}"
        );
    }
    assert!(
        taken.is_empty(),
        "a press on blank room in the body of {taken:?} leaves the keyboard with no control"
    );
    // An entry dragged from the Library's list onto the Notes panel's note goes in as its link,
    // at the pointer, keeping both selected lines, as one step that
    // Ctrl+Z takes back. The link opens that entry's file.
    let words = note_words(&mut shell);
    set_note(
        &mut shell,
        &words.replacen(
            "## What happened\n",
            &format!("## What happened\n\n{TWO_LINES}\n"),
            1,
        ),
    );
    shell.click(Page::Library.name());
    if !shell.read(|root| root.app.sessions.notes_open) {
        shell.press("ctrl-j");
    }
    let (row, file) = shell.read(|root| {
        let library = &root.app.library;
        (0..root.pages.library.list_rows)
            .filter_map(|row| library.entry_row(row, None))
            .find_map(|row| Some((row.id, row.entry?)))
            .expect("a Library row with an entry")
    });
    let from = shell
        .bounds(&format!("id:library-row-{row}"))
        .expect("the entry's row")
        .center();
    dropped_link(&mut shell, from, &file);
    // A heading's result in Lookup, dragged onto the Session page's note: the link to the note
    // at that heading, as its Copy link names it.
    shell.update_app(|app| {
        let dir = app.campaigns.active_campaign().unwrap().path.clone();
        std::fs::write(
            dir.join("Keep.md"),
            "# Keep\n\nStone walls.\n\n## Floodgate\n\nThe wheel is rusted.\n",
        )
        .unwrap();
        let tower = splat_content::content::formats::fixture(
            "Tower.md",
            &format!("splat_id: {}\nsplat_kind: world\nsplat_name: Tower\nsplat_world:\n  type: location\n", crate::hermetic::new_uuid()),
            "## Watchpost\n\nThe guard sleeps.\n",
        ).unwrap();
        std::fs::write(dir.join("Tower.md"), &tower).unwrap();
        std::fs::write(dir.join("Tower copy.md"), &tower).unwrap();
        app.lookup.refresh();
    });
    shell.press("ctrl-j");
    shell.click(Page::Sessions.name());
    shell.press("ctrl-k");
    let mut found = None;
    for _ in 0..200 {
        shell.update_and_notify(|root| root.app.lookup.set_query("Floodgate"));
        found = shell.read(|root| {
            let lookup = &root.app.lookup;
            (0..lookup.result_count()).find_map(|at| {
                let file = lookup.result_file(at)?;
                (file.heading.as_deref() == Some("Floodgate")).then_some((at, file))
            })
        });
        if found
            .as_ref()
            .is_some_and(|(at, _)| shell.bounds(&format!("id:lookup-result-{at}")).is_some())
        {
            break;
        }
        shell.wait(std::time::Duration::from_millis(50));
    }
    let (at, file) = found.expect("the heading's result");
    assert_eq!(
        file.path, "Keep.md",
        "a heading's result hands on its note's file"
    );
    let from = shell
        .bounds(&format!("id:lookup-result-{at}"))
        .expect("the result's row")
        .center();
    dropped_link(&mut shell, from, &file);
    shell.replace_in(crate::lookup::SEARCH_NAME, "Watchpost");
    for path in ["Tower.md", "Tower copy.md"] {
        let (row, file) = shell
            .read_app(|app| {
                let lookup = &app.lookup;
                (0..lookup.result_count()).find_map(|at| {
                    let file = lookup.result_file(at)?;
                    (file.path == path
                        && file.heading.as_deref() == Some("Watchpost")
                        && lookup.result_row(at)?.detail.contains(path))
                    .then_some((at, file))
                })
            })
            .expect("each copy lists the heading with its own file");
        let from = shell
            .expect_bounds(&format!("id:lookup-result-{row}"), path)
            .center();
        dropped_link(&mut shell, from, &file);
    }
    shell.click("Close Lookup");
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
    shell.press("ctrl-z");
    assert_eq!(
        note_words(shell),
        before,
        "one Ctrl+Z takes the dropped link back"
    );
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

#[test]
fn interrupted_entry_names() {
    let mut shell = Shell::new("entry-names", Seed::Campaign);
    new_session_on_page(&mut shell, "The bridge");
    set_note(&mut shell, "- [ ] Meet at the bridge. ^crossing\n\n");
    shell.click("Note text");
    shell.press("ctrl-end");
    shell.type_text("/loc");
    shell.press("enter");
    shell.type_text("The Three Crows");
    shell.press("escape");
    shell.choose_menu("Left panel view", "Outline");
    let story = |shell: &mut Shell| {
        shell.update(|root, window, cx| page_note_handle(root).set_caret(9, window, cx));
        shell.settle();
        shell.click("Make storyline…");
    };
    story(&mut shell);
    shell.type_text("The missing toll");
    let checkpoint = |shell: &mut Shell| {
        shell.update_app(|app| app.sessions.flush());
        shell.advance_clock(std::time::Duration::from_secs(3));
        shell.settle();
        shell.update_app(|app| app.recovery.finish_writes(true));
    };
    checkpoint(&mut shell);
    let mut shell = shell.restart("entry-names", crate::gui::harness::Exit::Crash);
    shell.click("Session");
    if !shell.has_target("Make storyline…") {
        shell.choose_menu("Left panel view", "Outline");
    }
    story(&mut shell);
    let dir = shell.campaign().path;
    let resumed = shell.has_text(|s| s.contains("The missing toll"));
    shell.click("Discard name");
    shell.press("escape");
    shell.click("Note text");
    shell.press("ctrl-end ctrl-k");
    let location = dir.join("Locations/The Three Crows.md");
    assert!(
        resumed
            && shell.has_text(|s| s.contains("The Three Crows"))
            && !location.exists()
            && !dir.join("Storylines/The missing toll.md").exists(),
        "both names resume independently without creating either file"
    );
    shell.press("escape");
    let original = note_words(&mut shell);
    checkpoint(&mut shell);
    shell.click("Draft saved locally");
    shell.click_starting("Location name · The Three Crows · ");
    assert!(
        shell.has_target("Location name")
            && shell.has_text(|s| s.contains("The Three Crows"))
            && !location.exists()
            && note_words(&mut shell) == original,
        "the menu restores the location name without submitting it"
    );
    std::fs::create_dir_all(location.parent().unwrap()).unwrap();
    std::fs::write(&location, "Outside").unwrap();
    shell.press("enter");
    let refused = shell.has_text(|s| s.contains("already exists"));
    shell.replace_in("Location name", "Four crows");
    assert!(
        refused && !shell.has_text(|s| s.contains("already exists")),
        "changing the refused name clears the collision"
    );
    shell.press("enter");
    story(&mut shell);
    assert!(
        dir.join("Locations/Four crows.md").exists()
            && !shell.has_text(|s| s.contains("The missing toll")),
        "Discard ends the interrupted task title"
    );

    // Two tasks can have the same proposed title in the same session.
    shell.press("escape");
    let tasks = "- [ ] Cross the bridge. ^west\n- [ ] Follow the tide. ^east\n";
    set_note(&mut shell, tasks);
    for at in [9, tasks.find("tide").unwrap()] {
        shell.update(|root, window, cx| page_note_handle(root).set_caret(at, window, cx));
        shell.settle();
        shell.click("Make storyline…");
        shell.type_text("Salt road");
        shell.press("escape");
    }
    checkpoint(&mut shell);
    let moved = "- [ ] Follow the tide. ^east\n- [ ] Cross the new bridge. ^west\n";
    load_note(&mut shell, moved);
    shell.click("World");
    shell.click("Drafts saved locally");
    let west = shell.target_starting("Storyline title · Salt road · ^west · ");
    let east = shell.target_starting("Storyline title · Salt road · ^east · ");
    shell.click(&west);
    let file = dir.join("Storylines/Salt road.md");
    assert!(
        shell.page() == Page::Sessions
            && shell.has_target("Storyline title")
            && shell.has_text(|s| s.contains("Salt road"))
            && note_words(&mut shell) == moved
            && !file.exists(),
        "the menu reopens the selected task after a move without saving"
    );
    shell.press("enter");
    let updated = note_words(&mut shell);
    assert!(
        file.exists()
            && updated.starts_with("- [ ] Follow the tide. ^east\n- [ ] Cross the new bridge. [[")
            && updated.contains("Salt road]] ^west"),
        "only Enter links the chosen task and keeps its block id"
    );

    let completed = updated.replacen("- [ ]", "- [x]", 1);
    set_note(&mut shell, &completed);
    checkpoint(&mut shell);
    shell.click("Draft saved locally");
    assert!(!shell.has_target(&west), "the submitted task left the menu");
    shell.click(&east);
    shell.settle();
    assert!(
        shell.has_target("Copy name") && !shell.has_target("Storyline title"),
        "a completed task offers its saved name without a create action"
    );
    shell.click("Copy name");
    assert_eq!(shell.clipboard_text().as_deref(), Some("Salt road"));
    shell.press("escape");
    assert!(
        !shell.has_target("Copy name"),
        "Escape closes the copy dialog"
    );
    assert_eq!(note_words(&mut shell), completed);
    shell.click("Draft saved locally");
    assert!(
        shell.has_target(&east),
        "copying leaves the other title available"
    );
    shell.press("escape");

    shell.click_through(&["Draft saved locally", &east]);
    shell.settle();
    assert!(
        shell.shows_text(&east),
        "the saved name identifies the session and task"
    );
    shell.click_through(&["id:discard-reviewed-draft", "id:close-draft-review"]);
    shell.click("Discarded drafts");
    shell.click_starting("Undo discard of Storyline title");
    // Reopening the task makes its own title editable again. Discarding
    // that last title ends the saved entry names for this campaign.
    set_note(&mut shell, &updated);
    shell.click("Draft saved locally");
    shell.click(&east);
    assert!(
        shell.has_target("Storyline title") && shell.has_target("Discard name"),
        "the reopened task resumes its copied title in the picker"
    );
    shell.click("Discard name");
    shell.press("escape");
    checkpoint(&mut shell);
    assert!(
        shell.read_app(|app| app.recovery.campaign.as_ref().is_some_and(|file| {
            file.drafts
                .keys(splat_content::recovery::key::ENTRY_NAMES)
                .is_empty()
        })),
        "discarding the last title ends the entry name draft"
    );

    // A copied block ID does not let another scene submit this title.
    let bridge = "- [ ] Cross the bridge. ^crossing\n";
    let tide = "- [ ] Follow the tide. ^crossing\n";
    set_note(&mut shell, &format!("{bridge}{tide}"));
    story(&mut shell);
    shell.type_text("Salt road");
    shell.press("escape");
    set_note(&mut shell, &format!("{tide}{bridge}"));
    story(&mut shell);
    shell.replace_in("Storyline title", "Tide");
    shell.press("enter");
    set_note(&mut shell, &format!("{bridge}{tide}"));
    story(&mut shell);
    assert!(
        shell.has_text(|s| s.contains("Salt road")),
        "submitting a copied block ID keeps the first task’s title"
    );
    shell.press("escape");

    // The first unchecked line can change while a name waits.
    let dawn = "- [ ] Cross the ford\n  - at dawn\n";
    let dusk = "- [ ] Cross the ford\n  - at dusk\n";
    set_note(&mut shell, &format!("{dawn}{dusk}"));
    story(&mut shell);
    shell.type_text("First light");
    shell.press("escape");
    set_note(&mut shell, &format!("{dusk}{}", dawn.replace("[ ]", "[x]")));
    story(&mut shell);
    shell.replace_in("Storyline title", "Last light");
    shell.press("escape");
    checkpoint(&mut shell);
    shell.click("id:rail-saved-drafts-trigger");
    shell.click_starting("Storyline title · First light · ");
    assert!(
        shell.has_target("Copy name"),
        "the completed dawn task cannot resume at dusk"
    );
    shell.press("escape");
    set_note(&mut shell, &format!("{dusk}{dawn}"));
    shell.click("id:rail-saved-drafts-trigger");
    shell.click_starting("Storyline title · First light · ");
    shell.press("enter");
    assert_eq!(
        note_words(&mut shell),
        format!("{dusk}- [ ] Cross the ford [[First light]]\n  - at dawn\n"),
        "a moved task keeps its title with its own substeps"
    );

    // A checked copy can still own the saved name.
    set_note(&mut shell, &format!("{dusk}{}", dusk.replace("[ ]", "[x]")));
    story(&mut shell);
    assert!(
        shell.has_text(|s| s.contains("unique block ID")),
        "identical scenes need a distinct ID before starting another title"
    );
    shell.click("id:rail-saved-drafts-trigger");
    shell.click_starting("Storyline title · Last light · ");
    assert!(
        shell.has_target("Copy name"),
        "an ambiguous title stays available for copying"
    );
    shell.press("escape");
    world_entry(&dir, "Locations/Gate.md", "Gate", "location", "");
    shell.reload_index(None);
    set_note(&mut shell, "First ");
    shell.click("Note text");
    shell.press("ctrl-end");
    shell.type_text("/");
    shell.click_starting("Create location · ");
    shell.type_text("Half tide");
    shell.press("escape ctrl-k");
    assert!(
        shell.has_text(|line| line.contains("Half tide")),
        "Ctrl+K resumes a bare slash"
    );
    shell.click("Place for new note");
    shell.type_text("Gate");
    shell.press("enter");
    shell.click("Place for new note");
    shell.click("Clear place");
    shell.press("escape");
    shell.click("Note text");
    shell.press("ctrl-end enter");
    shell.type_text("/loc");
    shell.press("enter");
    assert!(
        !shell.has_text(|line| line.contains("Half tide")),
        "a second location starts empty"
    );
    shell.type_text("High tide");
    shell.click("Place for new note");
    shell.type_text("Gate");
    shell.press("enter escape");
    checkpoint(&mut shell);
    let mut shell = shell.restart("entry-names", crate::gui::harness::Exit::Crash);
    shell.click("Session");
    shell.click("id:rail-saved-drafts-trigger");
    shell.click_starting("Location name · Half tide · ");
    assert!(
        shell.has_target("Location name"),
        "the menu recognises the first slash after a restart"
    );
    shell.press("enter");
    let half = std::fs::read_to_string(dir.join("Locations/Half tide.md")).unwrap();
    assert!(
        !half.contains("splat_in:"),
        "a cleared place stays empty after restart"
    );
    let gate = dir.join("Locations/Gate.md");
    let moved = dir.join("Locations/Moved.md");
    shell.click("Note text");
    shell.press("ctrl-end ctrl-k");
    let file = dir.join("Locations/High tide.md");
    assert!(
        !file.exists(),
        "opening a saved command never creates the note"
    );
    std::fs::rename(&gate, &moved).unwrap();
    shell.press("enter");
    assert!(!file.exists(), "a moved place blocks creation");
    std::fs::rename(moved, gate).unwrap();
    shell.press("enter");
    assert!(
        std::fs::read_to_string(file)
            .unwrap_or_default()
            .lines()
            .any(|line| line.starts_with("splat_in:") && line.contains("Gate")),
        "the second title keeps Gate through a restart"
    );
    shell.press("ctrl-end enter");
    shell.type_text("/");
    // A bare slash opens without a selected row. Step through Link and NPC to Location.
    shell.press("down down down enter");
    shell.type_text("Low tide");
    shell.press("escape ctrl-k");
    assert!(
        shell.has_target("Location name"),
        "arrows resume the chosen kind"
    );
}

/// The link picker in the session note (the editor's own, `kit::NoteEditor`): `[[` opens it
/// under the marks; the words typed after them find notes from Lookup's index; Enter writes the
/// link, which the Reader reads back to the chosen note, and the note goes on. Two notes of one
/// name are two rows that say their folders, and the link names the one chosen. `Create` makes a
/// World note. `/` lists commands, including the image chooser. Escape leaves the words. Keys
/// pressed elsewhere choose nothing. An outside edit of the marks closes it.
#[test]
fn link_picker_in_the_note() {
    let mut shell = Shell::new("session-slash", Seed::Campaign);
    // A plain note with a heading (`Verori`), and two notes named Bran in two folders.
    let dir = shell.read_app(|app| app.campaigns.active_campaign().unwrap().path.clone());
    for (folder, file, words) in [
        ("Powers", "Verori.md", "# Verori\n\n## Culture\n"),
        ("Folk", "Bran.md", "# Bran\n\nThe smith.\n"),
        ("Places", "Bran.md", "# Bran\n\nA village.\n"),
    ] {
        std::fs::create_dir_all(dir.join(folder)).unwrap();
        std::fs::write(dir.join(folder).join(file), words).unwrap();
    }
    shell.reload_index(None);
    shell.click("Session");
    new_session(&mut shell, TITLE);
    let row = |prefix: &str| crate::gui::kit::probe::unique_name(|name| name.starts_with(prefix));
    let open = |shell: &mut Shell| {
        let note = note_handle(shell);
        shell.update(move |_, _, cx| note.link_rows(cx))
    };
    // A new note of the whole Standard template at this size: the picker opens under a `/`
    // typed under What happened, where there is room below it.
    let standard = note_words(&mut shell);
    shell.press("ctrl-j");
    shell.type_text("/");
    let note = note_handle(&mut shell);
    let words = note_words(&mut shell);
    let slash = shell
        .inspect(|cx| note.bounds_at(words.find('/').expect("the /"), cx))
        .expect("the / is drawn");
    let layer = shell.bounds("Link picker").expect("the picker is drawn");
    assert!(
        layer.top() >= slash.bottom() && layer.top() - slash.bottom() < px(40.0),
        "on a new Standard note, the picker opens under the /: {layer:?} under {slash:?}"
    );
    shell.press("escape");
    set_note(&mut shell, &standard);
    // The note's end stays in view at this size: the test writes at its end, and the standard
    // template's Secrets and clues section would push those lines below the window.
    without_secrets(&mut shell);
    shell.click("Note text");
    shell.press("ctrl-end");
    shell.type_text("Met [[");
    // The picker opens at the `[[`: under it, from its left edge.
    let note = note_handle(&mut shell);
    let words = note_words(&mut shell);
    let marks = shell
        .inspect(|cx| note.bounds_at(words.rfind("[[").unwrap(), cx))
        .expect("the marks were drawn");
    let layer = shell.bounds("Link picker").expect("the picker is drawn");
    assert!(
        layer.top() >= marks.bottom() && layer.top() - marks.bottom() < px(40.0),
        "the picker opens under the marks: {layer:?} under {marks:?}"
    );
    assert!(
        (layer.left() - marks.left()).abs() < px(24.0),
        "the picker starts at the marks: {layer:?} at {marks:?}"
    );
    shell.type_text("cinder");
    shell.capture("session-notes__53-link-picker__1200x800");
    // Keys pressed while another control has the keyboard are not the picker's.
    shell.update(|root, window, cx| window.focus(&root.focus, cx));
    shell.press("down enter");
    assert!(
        note_words(&mut shell).ends_with("Met [[cinder"),
        "keys elsewhere choose nothing"
    );
    shell.click("Note text");
    assert_eq!(open(&mut shell), None, "a press outside closes it");
    // Escape leaves the words as typed.
    shell.press("ctrl-end");
    shell.type_text(" [[wolf");
    assert!(open(&mut shell).is_some(), "the picker opens again");
    shell.press("escape");
    assert_eq!(open(&mut shell), None, "Escape closes it");
    assert!(
        note_words(&mut shell).ends_with("Met [[cinder [[wolf"),
        "Escape leaves the words"
    );
    // Enter links the first match where the marks were; the note goes on.
    shell.press("ctrl-end shift-home backspace");
    shell.type_text("Met [[cinder wolf");
    shell.press("enter");
    shell.type_text(" today");
    let words = note_words(&mut shell);
    assert!(
        words.ends_with("Met [[Cinder Wolf]] today"),
        "the chosen entry's link takes the marks' place: {words:?}"
    );
    // One Ctrl+Z takes back the typing, the next the link whole; Redo puts both back.
    shell.press("ctrl-z ctrl-z");
    assert!(
        note_words(&mut shell).ends_with("Met [[cinder wolf"),
        "Ctrl+Z took the link back whole: {:?}",
        note_words(&mut shell)
    );
    shell.press("ctrl-y ctrl-y");
    assert_eq!(note_words(&mut shell), words, "Redo put them back");
    // Two notes of one name: two rows, each with its folder; the link names the one chosen, and
    // the Reader reads it back to that note.
    shell.type_text(" [[bran");
    let (folk, place) = (
        row("Bran · World note · Folk/Bran.md"),
        row("Bran · World note · Places/Bran.md"),
    );
    assert!(
        folk.is_some() && place.is_some(),
        "two rows that say their type and path: {:?}",
        crate::gui::kit::probe::names()
    );
    shell.click(&place.unwrap());
    let words = note_words(&mut shell);
    let link = words
        .rsplit("[[")
        .next()
        .and_then(|link| link.split("]]").next())
        .unwrap()
        .to_owned();
    shell.update(move |root, _, _| {
        let index = root.app.lookup.index().unwrap();
        let target = link.split('|').next().unwrap();
        let crate::world::Go::Item(at, _) = index.resolve_link(target, None) else {
            panic!("{link:?} reads back to no note");
        };
        assert_eq!(
            index.items[at].entry.path, "Places/Bran.md",
            "{link:?} reads back to the Bran chosen"
        );
    });
    shell.press("ctrl-s");
    let path = shell.read_app(|app| app.sessions.gv_selected_note().unwrap().path.clone());
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(
        saved.contains("[[Places/Bran|Bran]]"),
        "the saved bytes hold the link: {saved:?}"
    );
    // The file chooser leaves the command on Cancel. A choice replaces only the command.
    let before = note_words(&mut shell);
    shell.type_text(" /image");
    shell.press("enter");
    assert_eq!(
        note_words(&mut shell),
        format!("{before} /image"),
        "Cancel keeps the command"
    );
    shell.press("ctrl-end");
    shell.type_text(" /file");
    let map = dir.join("Places/Ford.png");
    std::fs::write(&map, b"\x89PNG\r\n\x1a\nimage").unwrap();
    let gif = dir.join("Places/River.gif");
    let bmp = dir.join("Places/Woods.bmp");
    std::fs::write(&gif, b"GIF89a").unwrap();
    std::fs::write(&bmp, b"BM1234").unwrap();
    crate::hermetic::closed::next_images(vec![map.clone(), gif, bmp]);
    shell.press("enter");
    assert_eq!(
        note_words(&mut shell),
        format!("{before} /image ![[Places/Ford.png]]")
    );
    assert!(shell.has_text(|words| words.contains("Added 1 of 3 images.")));
    assert!(shell.has_text(|words| {
        words
            .matches("Splat shows PNG, JPEG and WebP images.")
            .count()
            == 1
            && words.contains("Added 1 of 3 images.")
    }));
    assert!(shell.has_text(|words| words.contains("“River.gif” is a GIF image.")));
    assert!(shell.has_text(|words| words.contains("“Woods.bmp” is a BMP image.")));
    assert!(!shell.has_text(|words| words.contains("nothing was added")));
    shell.press("ctrl-z");
    assert_eq!(note_words(&mut shell), format!("{before} /image /file"));
    assert!(map.is_file());
    // Create uses the new name, keeping the selection as a label.
    shell.type_text(" the smith");
    shell.press("shift-left shift-left shift-left shift-left shift-left shift-left shift-left shift-left shift-left ctrl-k");
    shell.replace_in("Find a note", "Oren Vale");
    shell.press("enter");
    assert!(dir.join("Notes/Oren Vale.md").is_file());
    assert!(!dir.join("Notes/the smith.md").exists());
    assert!(note_words(&mut shell).ends_with("[[Oren Vale|the smith]]"));
    shell.click("Undo add “Oren Vale”");
    assert!(note_words(&mut shell).ends_with(" the smith"));
    shell.click("Note text");
    shell.press("ctrl-end");
    // A heading in a note is a row too, and links to its place in that note.
    shell.type_text(" /lin");
    shell.press("enter");
    shell.type_text("culture");
    let heading = row("Culture").expect("the picker lists the heading");
    shell.click(&heading);
    let words = note_words(&mut shell);
    assert!(
        words.ends_with(" [[Verori#Culture]]"),
        "the heading's link takes the / place: {words:?}"
    );
    // `/` lists the commands; its letters narrow them; with only the `/`, Enter ends the line;
    // letters no command has close it, and in a word a slash is only a slash.
    shell.type_text(" /");
    assert!(row("Generate NPC").is_some() && row("Link a note").is_some());
    shell.press("enter");
    assert_eq!(open(&mut shell), None, "Enter after a bare / closes it");
    assert!(
        note_words(&mut shell).ends_with(" /\n"),
        "and ends the line"
    );
    shell.press("backspace backspace");
    shell.type_text(" /gen");
    assert!(row("Link a note").is_none(), "the letters narrow the list");
    shell.press("escape");
    assert!(
        note_words(&mut shell).ends_with(" /gen"),
        "Escape leaves the words"
    );
    // Shift+Enter never chooses: the line ends and the picker goes.
    shell.type_text(" /lin");
    shell.press("shift-enter");
    assert_eq!(open(&mut shell), None, "Shift+Enter closes it");
    assert!(
        note_words(&mut shell).ends_with(" /lin\n"),
        "Shift+Enter ends the line and chooses nothing: {:?}",
        note_words(&mut shell)
    );
    shell.press("backspace");
    // The whole command's words, with their space, still list it.
    shell.type_text(" /generate n");
    assert!(row("Generate NPC").is_some(), "the whole command lists it");
    shell.press("escape");
    shell.type_text(" /zz and/");
    assert_eq!(open(&mut shell), None, "no command, and a slash in a word");
    // Each World command replaces only the slash text. Undo restores it and removes the file.
    let original = note_words(&mut shell);
    for (command, kind, folder, name) in [
        ("npc", "npc", "NPCs", "Flint Myer"),
        ("loc", "location", "Locations", "Glass Fort"),
        (
            "create organization",
            "organization",
            "Organizations",
            "Glass Guild",
        ),
        ("event", "event", "Events", "First Frost"),
        ("story", "storyline", "Storylines", "Break the ice"),
    ] {
        let before = note_words(&mut shell);
        shell.type_text(&format!(" /{command}"));
        let typed = note_words(&mut shell);
        shell.press("enter");
        shell.type_text(name);
        shell.press("enter");
        let path = dir.join(folder).join(format!("{name}.md"));
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("/{command} should create {path:?}: {error}"));
        assert!(text.contains(&format!("splat_type: {kind}\n")), "{text}");
        assert!(!text.contains(&format!("/{command}")), "{text}");
        assert_eq!(note_words(&mut shell), format!("{before} [[{name}]]"));
        shell.click(&format!("Undo add “{name}”"));
        assert!(!path.exists());
        assert_eq!(note_words(&mut shell), typed);
        shell.click("Note text");
        shell.press("ctrl-end");
    }
    set_note(&mut shell, &original);
    shell.click("Note text");
    shell.press("ctrl-end");
    // Generate NPC: Enter saves the NPC to the World and links it; the note goes on after it.
    let npcs = dir.join("NPCs");
    let count = || std::fs::read_dir(&npcs).map_or(0, Iterator::count);
    let made = count();
    shell.type_text(" /gen");
    shell.press("enter");
    shell.expect_bounds("Save NPC", "the NPC card offers Save NPC");
    // Issue 1216: Tab and Shift+Tab from the note go into the card, to its first control and its
    // last, and stay inside it; the card stays open all the way.
    let note = note_handle(&mut shell);
    let keyboard_on = |shell: &mut Shell, name: &str| {
        shell.settle();
        crate::gui::kit::probe::focused()
            .zip(shell.bounds(name))
            .is_some_and(|((focused, _), place)| focused.contains(&place.center()))
    };
    let in_card = |shell: &mut Shell, name: &str| {
        let note = note.clone();
        !shell.update(move |_, window, cx| note.focused(window, cx))
            && keyboard_on(shell, name)
            && shell.bounds("Save NPC").is_some()
    };
    // A press on no control of the card (its padding) leaves the keyboard in the note.
    let card = shell.bounds("Link picker").expect("the card's layer");
    shell.click_at(card.origin + gpui::point(gpui::px(2.0), gpui::px(2.0)));
    let kept = note.clone();
    assert!(
        shell.update(move |_, window, cx| kept.focused(window, cx))
            && shell.bounds("Save NPC").is_some(),
        "a press on the card's padding leaves the keyboard in the note, and the card stays"
    );
    shell.press("tab");
    assert!(
        in_card(&mut shell, "NPC name"),
        "Tab from the note reaches the card's name, and the card stays"
    );
    shell.press("shift-tab");
    assert!(
        in_card(&mut shell, "Reroll all"),
        "Shift+Tab from the card's first control goes round to its last"
    );
    shell.press("tab");
    assert!(
        in_card(&mut shell, "NPC name"),
        "Tab from the card's last control goes round to its first"
    );
    // A press on the name field gives it the keyboard too.
    shell.press("shift-tab");
    shell.click("NPC name");
    assert!(
        in_card(&mut shell, "NPC name"),
        "a press on the card's name gives it the keyboard, and the card stays"
    );
    // The DM's own name, then one part rolled again: the name stays, and Enter saves it.
    shell.press("ctrl-a backspace enter");
    assert!(shell.shows_text("Type a name first."));
    shell.type_text("Pell Marrow");
    assert!(!shell.shows_text("Type a name first."));
    assert!(shell.shows_text("Will save NPCs/Pell Marrow.md"));
    // Tab from the name reaches Reroll name, then the Look field and its Reroll.
    shell.press("tab tab");
    assert!(in_card(&mut shell, "NPC look"));
    shell.press("tab enter");
    assert!(
        shell.bounds("Save NPC").is_some() && count() == made,
        "Enter on Reroll look keeps the card and writes nothing"
    );
    shell.capture("session-notes__54-slash-npc-parts__1200x800");
    shell.replace_in("NPC look", "A red coat");
    // Reroll all rolls a new NPC; its Undo brings back the DM's, name and all.
    let undo = crate::gui::kit::npc_card::UNDO_REROLL;
    shell.click("Reroll look");
    shell.click(undo);
    shell.expect_no_target(undo, "single reroll is undone once");
    let discard = shell.expect_unclipped("Discard").center();
    shell.click("Reroll all");
    assert_eq!(shell.expect_unclipped("Discard").center(), discard);
    shell.click(undo);
    shell.expect_no_target(undo, "the Undo is used up");
    // The note has the keyboard back, with the card open: Enter saves the DM's NPC.
    shell.press("enter");
    assert_eq!(count(), made + 1, "the NPC is written to the World");
    assert!(
        npcs.join("Pell Marrow.md").exists(),
        "Save writes the DM's name after a reroll"
    );
    assert!(
        std::fs::read_to_string(npcs.join("Pell Marrow.md"))
            .unwrap()
            .contains("A red coat")
    );
    shell.type_text(" joined");
    let words = note_words(&mut shell);
    assert!(
        words.ends_with("]] joined") && words.contains("and/ [["),
        "the NPC's link takes the / place: {words:?}"
    );
    // Words typed and taken out before a command come back with Ctrl+Z after it: the
    // command's own step keeps the note's Undo history.
    shell.type_text(" lost");
    shell.press("backspace backspace backspace backspace");
    shell.type_text("/gen");
    shell.press("enter");
    shell.expect_bounds("Save NPC", "the NPC card");
    // Shift+Tab from the note reaches the card's last control; Escape there closes the card and
    // gives the note the keyboard back.
    shell.press("shift-tab");
    assert!(
        in_card(&mut shell, "Reroll all"),
        "Shift+Tab from the note reaches the card's last control, and the card stays"
    );
    shell.press("escape");
    let back = note_handle(&mut shell);
    assert!(
        shell.bounds("Save NPC").is_none()
            && shell.update(move |_, window, cx| back.focused(window, cx)),
        "Escape in the card closes it, and the note has the keyboard"
    );
    assert!(
        note_words(&mut shell).ends_with("]] joined "),
        "Escape leaves no command words: {:?}",
        note_words(&mut shell)
    );
    let mut undone = Vec::new();
    while undone.len() < 8 && !note_words(&mut shell).ends_with("joined lost") {
        shell.press("ctrl-z");
        undone.push(note_words(&mut shell));
    }
    assert!(
        note_words(&mut shell).ends_with("joined lost"),
        "Ctrl+Z after a command brings back the words typed before it: {:?}",
        undone
            .iter()
            .map(|words| &words[words.len().saturating_sub(20)..])
            .collect::<Vec<_>>()
    );
    shell.press("ctrl-y ctrl-y ctrl-y ctrl-y ctrl-y ctrl-y ctrl-y ctrl-y");
    // Create: no note has the words; Enter makes a World note and links it.
    shell.type_text(" [[Ash Tower");
    assert!(row("Create “Ash Tower”").is_some(), "Create is offered");
    shell.press("enter");
    assert!(
        dir.join("Notes/Ash Tower.md").exists(),
        "the note was made: {:?}",
        std::fs::read_dir(&dir).map(|dir| dir.count())
    );
    assert!(note_words(&mut shell).ends_with(" [[Ash Tower]]"));
    let resume = "Resume NPC";
    shell.expect_unclipped(resume);
    // An input method's letters after the `/` land at the caret.
    new_session(&mut shell, "The long thaw");
    assert!(
        !shell.has_target(resume),
        "another session has its own card"
    );
    set_note(&mut shell, "Roll 🎲 here.");
    let note = note_handle(&mut shell);
    shell.update(|_, window, cx| {
        note.set_caret(5, window, cx);
        note.focus(window, cx);
    });
    shell.type_text("/");
    assert!(row("Generate NPC").is_some());
    shell.update(move |_, window, cx| note.compose("か", window, cx));
    let note = note_handle(&mut shell);
    shell.update(move |_, window, cx| note.commit("か", window, cx));
    assert_eq!(note_words(&mut shell), "Roll /か🎲 here.");
    // While an input method composes after `[[`, Ctrl+K and Escape are the composition's: the
    // composition goes on, and the picker stays.
    shell.press("backspace backspace");
    shell.type_text("[[");
    assert!(open(&mut shell).is_some(), "the picker is open");
    let note = note_handle(&mut shell);
    let handle = note.clone();
    shell.update(move |_, window, cx| handle.compose("か", window, cx));
    shell.press("ctrl-k");
    let composing = note.clone();
    assert!(
        shell.update(move |_, window, cx| composing.composing(window, cx)),
        "Ctrl+K left the composition alone"
    );
    assert!(open(&mut shell).is_some(), "Ctrl+K left the picker");
    let held = note.clone();
    shell.update(move |_, window, cx| {
        held.compose("かな", window, cx);
    });
    shell.press("escape");
    assert!(
        open(&mut shell).is_some(),
        "Escape in a composition left the picker"
    );
    shell.update(move |_, window, cx| note.commit("かな", window, cx));
    shell.press("escape");
    assert_eq!(open(&mut shell), None, "Escape after it closes the picker");
    // Marked letters, then a press on a task box: the press ends the composition where it is
    // (the box acts at a release in the words it was pressed in, and those changed), and the
    // autosave keeps the letters. A second press ticks the box.
    new_session_on_page(&mut shell, "The birch grove");
    let words = "Birch grove\n\n- [ ] Shut the gate\n\nLast line.";
    set_note(&mut shell, words);
    let note = note_handle(&mut shell);
    shell.update(|_, window, cx| {
        note.set_caret(2, window, cx);
        note.focus(window, cx);
    });
    shell.update(move |_, window, cx| note.compose("か", window, cx));
    shell.click("Open task: Shut the gate");
    shell.update_app(|app| app.sessions.save_pending());
    let composed = words.replacen("Birch", "Biかrch", 1);
    assert_eq!(
        review_saved_body(&mut shell),
        composed,
        "the press kept the marked letters and the save has them"
    );
    shell.click("Open task: Shut the gate");
    shell.press("ctrl-s");
    assert_eq!(
        review_saved_body(&mut shell),
        composed.replace("[ ]", "[x]")
    );
    // An outside edit replaces the `/`: the picker closes, and the file keeps the outside words.
    shell.click("Session");
    new_session(&mut shell, "The amber watch");
    set_note(&mut shell, "Beacon ");
    let note = note_handle(&mut shell);
    shell.update(move |_, window, cx| {
        note.set_caret(7, window, cx);
        note.focus(window, cx);
    });
    shell.type_text("/");
    assert!(row("Generate NPC").is_some());
    shell.press("ctrl-s");
    let path = shell.read_app(|app| app.sessions.gv_selected_note().unwrap().path.clone());
    let file = std::fs::read_to_string(&path).unwrap();
    assert!(file.contains("Beacon /"));
    std::fs::write(&path, file.replace("Beacon /", "Beacon Q")).unwrap();
    let note = note_handle(&mut shell);
    shell.update(move |root, window, cx| {
        root.app.sessions.check_disk_now();
        root.frame_logic(window, cx);
        // The press from the frame still on screen, before the next paint.
        note.link_press_active(window, cx);
        cx.notify();
    });
    shell.press("ctrl-s");
    assert!(
        std::fs::read_to_string(&path).unwrap().contains("Beacon Q"),
        "a press drawn before the reload wrote over the outside words"
    );
    assert_eq!(note_words(&mut shell), "Beacon Q");
    assert_eq!(open(&mut shell), None, "the outside edit closed the picker");
    shell.press("enter ctrl-s");
    assert!(
        std::fs::read_to_string(path).unwrap().contains("Beacon Q"),
        "nothing the picker held went over the outside words"
    );
    // The app's own write of the draft before a paint: a press on a row still on screen changes
    // no word.
    shell.click("Session");
    new_session(&mut shell, "East of the moss gate");
    without_secrets(&mut shell);
    shell.click("Note text");
    shell.press("ctrl-end");
    shell.type_text("Birch [[cinder");
    assert!(
        open(&mut shell).is_some_and(|rows| rows > 1),
        "the picker lists rows"
    );
    let note = note_handle(&mut shell);
    let written = shell.update(move |root, window, cx| {
        assert!(root.app.sessions.simulate_add_to_note("New reading."));
        let written = root
            .app
            .sessions
            .gv_note_words(&super::NoteView::Page)
            .unwrap();
        note.link_press_active(window, cx);
        cx.notify();
        written
    });
    shell.settle();
    assert_eq!(
        note_words(&mut shell),
        written,
        "a press drawn before the app's write changes no word"
    );
    // After a step of the run, `/` as the first key at the end of a line of words: the page puts
    // its blank line before it, the picker opens under the slash, and Ctrl+Z takes back each
    // step: the link, the words typed, the `[[` the command wrote, then the slash with its break.
    shell.click("Note text");
    shell.press("ctrl-end");
    shell.type_text(" Ferns.");
    let before = note_words(&mut shell);
    shell.update_and_notify(|root| root.app.sessions.after_a_step_back_to_note(false));
    shell.type_text("/");
    assert!(note_words(&mut shell).ends_with("Ferns.\n\n/"));
    let note = note_handle(&mut shell);
    let words = note_words(&mut shell);
    let slash = shell
        .inspect(|cx| note.bounds_at(words.rfind('/').unwrap(), cx))
        .expect("the / was drawn");
    let layer = shell.bounds("Link picker").expect("the picker is drawn");
    assert!(
        layer.top() >= slash.bottom() && (layer.left() - slash.left()).abs() < px(24.0),
        "a slash as the first key after a step opens the picker under it: {layer:?} at {slash:?}"
    );
    shell.type_text("lin");
    shell.press("enter");
    shell.type_text("cinder wolf");
    shell.press("enter");
    let linked = note_words(&mut shell);
    assert!(
        linked.ends_with("Ferns.\n\n[[Cinder Wolf]]"),
        "the link goes in after the break: {linked:?}"
    );
    let mut undone = Vec::new();
    while undone.len() < 10 && note_words(&mut shell) != before {
        shell.press("ctrl-z");
        undone.push(note_words(&mut shell));
    }
    let tails: Vec<&str> = undone
        .iter()
        .map(|words| words.strip_prefix(before.as_str()).unwrap_or("?"))
        .collect();
    assert!(
        tails.first() == Some(&"\n\n[[cinder wolf")
            && tails
                .iter()
                .rev()
                .nth(1)
                .is_some_and(|tail| tail.starts_with("\n\n/"))
            && tails.last() == Some(&""),
        "Ctrl+Z takes back the link, then the `[[`, then the slash with its break: {tails:?}"
    );
    // In a list item with the NPC card open, Tab is the card's, not the list's: the item stays
    // where it is.
    shell.type_text("\n- Ash\n- Birch /gen");
    shell.press("enter");
    shell.expect_bounds("Save NPC", "the NPC card");
    let listed = note_words(&mut shell);
    shell.press("tab");
    assert_eq!(
        note_words(&mut shell),
        listed,
        "Tab with the NPC card open leaves the item in place"
    );

    // The same note has its own card even after a crash. An outside edit can move the place
    // where the command was. Recovery never makes a file or puts a link at that old place.
    shell.replace_in("NPC name", "Mey Thistle");
    shell.update_app(|app| app.sessions.flush());
    let path = session_file(&mut shell);
    let outside = format!(
        "{}\n\nA new trail.",
        std::fs::read_to_string(&path).unwrap()
    );
    shell.advance_clock(std::time::Duration::from_secs(3));
    shell.settle();
    shell.update_app(|app| app.recovery.finish_writes(true));
    std::fs::write(&path, &outside).unwrap();
    let mut shell = shell.restart("session-slash", crate::gui::harness::Exit::Crash);
    shell.click("Drafts saved locally");
    let card = shell.target_starting("NPC · Mey Thistle · Session 5:");
    let other = shell.target_starting("NPC · Aldous Venn · Session 1:");
    let first = shell.expect_unclipped(&card).top() < shell.expect_unclipped(&other).top();
    shell.capture("session-notes__55a-saved-drafts__1200x800");
    shell.press(if first { "end enter" } else { "home enter" });
    assert_ne!(session_file(&mut shell), path);
    shell.click("Drafts saved locally");
    shell.press(if first { "home enter" } else { "end enter" });
    assert_eq!(shell.page(), Page::Sessions);
    assert_eq!(session_file(&mut shell), path);
    shell.expect_unclipped(resume);
    shell.capture("session-notes__55-slash-draft__1200x800");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), outside);
    assert!(!npcs.join("Mey Thistle.md").exists());
    shell.click("Note text");
    shell.press("ctrl-end");
    shell.expect_unclipped("Resume NPC");
    let current = note_words(&mut shell);
    shell.click("Resume NPC");
    assert_eq!(note_words(&mut shell), current);
    shell.expect_bounds("Save NPC", "the DM can resume the draft");
    assert!(!npcs.join("Mey Thistle.md").exists());
    shell.click("NPC name");
    shell.press("ctrl-s");
    assert!(npcs.join("Mey Thistle.md").exists());
    assert!(current.ends_with("A new trail."));
    assert_eq!(note_words(&mut shell), format!("{current} [[Mey Thistle]]"));
    assert!(!shell.has_target(resume), "Save ends the draft");
    shell.click("id:rail-saved-drafts-trigger");
    shell.expect_no_target(&card, "Mey’s draft is saved");
    shell.expect_unclipped(&other);
    shell.press("escape");
    // A sync conflict gives the NPC two files with the same ID. A retry
    // after the copy goes must still use the original receipt.
    let target = npcs.join("Mey Thistle.md");
    let copy = npcs.join("Mey copy.md");
    let npc = std::fs::read(&target).unwrap();
    std::fs::write(&copy, &npc).unwrap();
    shell.reload_index(None);
    shell.click("Undo add “Mey Thistle”");
    assert_eq!(
        (
            note_words(&mut shell),
            std::fs::read(&target).ok(),
            std::fs::read(&copy).ok()
        ),
        (
            format!("{current} [[Mey Thistle]]"),
            Some(npc.clone()),
            Some(npc)
        ),
        "both copies and the link stay while the ID is shared"
    );
    std::fs::remove_file(copy).unwrap();
    shell.reload_index(None);
    use std::os::unix::fs::PermissionsExt;
    let permissions = std::fs::metadata(&path).unwrap().permissions();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
    shell.click("Undo add “Mey Thistle”");
    std::fs::set_permissions(&path, permissions).unwrap();
    assert!(
        shell.has_target("Undo add “Mey Thistle”")
            && target.exists()
            && note_words(&mut shell) == format!("{current} [[Mey Thistle]]"),
        "an unreadable session keeps the link, file and Undo"
    );
    shell.click("Undo add “Mey Thistle”");
    assert_eq!(
        note_words(&mut shell),
        current,
        "Undo removes the space with the link"
    );
    assert!(!npcs.join("Mey Thistle.md").exists());
    shell.click("Note text");
    shell.press("ctrl-end");
    shell.type_text(" /gen");
    shell.press("enter escape");
    assert!(shell.has_target(resume), "Escape hides the card");
    shell.type_text("/gen");
    shell.press("enter");
    let draft = |shell: &mut Shell, session| {
        shell.update(|root, _, cx| {
            let host = crate::gui::links::Host::Session(session);
            crate::gui::links::note_links(root, cx, host)
                .held_npc()
                .map(|npc| npc.draft.borrow().current().clone())
        })
    };
    let a = shell.read_app(|app| app.sessions.gv_selected());
    shell.replace_in("NPC name", "Nessa Grey");
    let first = draft(&mut shell, a).unwrap();
    assert_eq!(first.name, "Nessa Grey");
    for _ in 0..8 {
        shell.click("Reroll look");
        if draft(&mut shell, a).unwrap() != first {
            break;
        }
    }
    let renamed = draft(&mut shell, a).unwrap();
    assert_ne!(renamed.attributes[0], first.attributes[0]);
    let before = note_words(&mut shell);
    let files = count();
    shell.click("Discard");
    assert!(!shell.has_target(resume), "Discard ends the draft");
    assert!(draft(&mut shell, a).is_none());
    let undo = "Undo discard of Nessa Grey";
    shell.expect_unclipped(undo);
    assert!(shell.shows_text("Discarded the draft of “Nessa Grey”."));
    new_session(&mut shell, "Evening tide");
    let b = shell.read_app(|app| app.sessions.gv_selected());
    assert_ne!(a, b);
    shell.expect_no_target(undo, "the new note has no discarded NPC");
    shell.press("ctrl-j");
    shell.type_text(" /gen");
    shell.press("enter");
    shell.replace_in("NPC name", "Milo Shore");
    shell.press("escape");
    let other = draft(&mut shell, b).unwrap();
    assert_eq!(other.name, "Milo Shore");
    if shell.bounds("Left panel view").is_none() {
        shell.click("Show left panel");
    }
    shell.choose_menu("Left panel view", "All sessions");
    shell.click(&format!("id:session-row-{}", a.unwrap()));
    shell.click(undo);
    shell.expect_unclipped("Save NPC");
    shell.expect_no_target(undo, "Undo is used up");
    assert_eq!(draft(&mut shell, a), Some(renamed));
    assert_eq!(draft(&mut shell, b), Some(other));
    assert_eq!(note_words(&mut shell), before, "Undo inserted no link");
    assert_eq!(count(), files, "Undo wrote no NPC");
    shell.click("Discard");
    shell.type_text(" /gen");
    shell.press("enter escape");
    shell.expect_no_target(undo, "a new roll ends the previous discard");
    assert!(shell.has_target(resume));

    // Undo in the session must keep a name the DM started later in World.
    shell.click("Note text");
    shell.press("ctrl-end");
    shell.type_text(" ford");
    shell.press("shift-left shift-left shift-left shift-left ctrl-k");
    shell.replace_in("Find a note", "Ferry post");
    shell.press("enter");
    let path = shell.campaign().path.join("Notes/Ferry post.md");
    assert!(path.is_file());
    shell.wait_until("the linked World note is indexed", |root| {
        root.app
            .lookup
            .index()
            .is_some_and(|index| index.at_path("Notes/Ferry post.md").is_some())
    });
    shell.update_app(|app| {
        let index = app.lookup.index().unwrap();
        let at = index.at_path("Notes/Ferry post.md").unwrap();
        let note = crate::world::files::Note::of(&index, index.items[at].entry.id).unwrap();
        let page = &mut app.world_page;
        page.files.rename(note, page.reader.texts());
        page.files.type_name("Kept ferry name");
        page.files.close(false);
    });
    let linked = note_words(&mut shell);
    shell.click("Undo add “Ferry post”");
    assert!(path.is_file() && note_words(&mut shell) == linked);
    assert!(shell.has_text(|words| words.contains("unsaved name")));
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

/// The same typed name starts a plain note or a typed one. A prose hit
/// cannot steal Enter, and the second search never changes the name.
#[test]
fn inline_world_types() {
    let mut frames = Vec::new();
    for (w, h) in [
        SMALL,
        (960.0, 1080.0),
        (1200.0, 800.0),
        (1920.0, 1080.0),
        (1920.0, 2160.0),
        (3840.0, 2160.0),
    ] {
        let mut shell = Shell::with_size("session-link-type", Seed::Campaign, size(px(w), px(h)));
        let dir = shell.campaign().path;
        world_entry(&dir, "Locations/Gate.md", "Gate", "location", "");
        world_entry(&dir, "Groups/Ferrymen.md", "Ferrymen", "faction", "");
        std::fs::write(
            dir.join("Quay.md"),
            "---\naliases: [Tide Landing]\n---\n# Quay\n\nNerava owes me a ferry.\n",
        )
        .unwrap();
        shell.reload_index(None);
        new_session_on_page(&mut shell, "A ferry at dusk");
        shell.press("ctrl-j");
        shell.type_text("Ask [[Nerava");
        shell.expect_unclipped("Create by type…");
        assert!(
            crate::gui::kit::probe::names()
                .iter()
                .any(|row| row.starts_with("Quay · ")),
            "the prose hit remains available"
        );
        shell.capture(&format!("session-inline-link__01-prose__{w}x{h}"));
        shell.press("down enter");
        shell.expect_unclipped("Find a type");
        shell.expect_unclipped("Place for new note");
        expect_draft_picker(&mut shell);
        frames.push(shell.expect_unclipped("Note text"));
        shell.capture(&format!("session-inline-link__02-types__{w}x{h}"));
        shell.click("Place for new note");
        shell.type_text("Gate");
        shell.press("enter");
        shell.click("Find a type");
        shell.type_text("npc");
        shell.press("enter");
        shell.type_text(" to wait.");
        assert!(note_words(&mut shell).contains("Ask [[Nerava]] to wait."));
        let file = dir.join("NPCs/Nerava.md");
        let contents = std::fs::read_to_string(&file).unwrap();
        assert!(contents.contains("splat_type: npc"));
        assert!(
            contents
                .lines()
                .any(|line| line.starts_with("splat_in:") && line.contains("Gate")),
            "{contents}"
        );
        shell.click("Undo add “Nerava”");
        assert!(!file.exists() && note_words(&mut shell).contains("Ask [[Nerava to wait."));

        set_note(&mut shell, "Meet at ");
        shell.click("Note text");
        shell.press("ctrl-end");
        shell.type_text("[[Tide Landing");
        shell.press("enter");
        assert_eq!(note_words(&mut shell), "Meet at [[Quay|Tide Landing]]");
        shell.press("ctrl-enter");
        assert!(shell.lookup_open(), "Ctrl+Enter follows the fresh link");
        shell.click("Close Lookup");
        assert!(!shell.lookup_open());
        shell.press("left right ctrl-enter");
        assert!(!shell.lookup_open(), "moving the caret ends the shortcut");

        set_note(&mut shell, "Ask ");
        shell.click("Note text");
        shell.press("ctrl-end");
        shell.type_text("[[Nerava");
        shell.press("enter");
        assert_eq!(note_words(&mut shell), "Ask [[Nerava]]");
        assert!(
            dir.join("Notes/Nerava.md").is_file(),
            "Enter creates instead of linking Quay"
        );

        shell.type_text(" about them");
        shell.press("shift-left shift-left shift-left shift-left ctrl-k");
        shell.replace_in("Find a note", "River Ward");
        shell.click("Create by type…");
        shell.click("Place for new note");
        shell.type_text("Gate");
        shell.press("enter");
        shell.click("Find a type");
        shell.type_text("faction");
        std::fs::write(dir.join("Groups/River Ward.md"), "Outside").unwrap();
        shell.press("enter");
        shell.capture(&format!("session-inline-link__collision__{w}x{h}"));
        shell.press("ctrl-a ctrl-c");
        assert_eq!(
            shell.clipboard_text().as_deref(),
            Some("faction"),
            "a collision keeps the type filter"
        );
        shell.replace_in("New note name", "River Guard");
        let gate = dir.join("Locations/Gate.md");
        let moved = dir.join("Locations/Moved.md");
        std::fs::rename(&gate, &moved).unwrap();
        shell.click("Find a type");
        shell.press("enter");
        assert_eq!(
            note_words(&mut shell),
            "Ask [[Nerava]] about them",
            "a failed write restores the selection"
        );
        std::fs::rename(moved, gate).unwrap();
        shell.press("enter");
        assert!(
            std::fs::read_to_string(dir.join("Groups/River Guard.md"))
                .unwrap()
                .contains("splat_in:"),
            "retry keeps the chosen place"
        );
        assert_eq!(
            note_words(&mut shell),
            "Ask [[Nerava]] about [[River Guard|them]]"
        );
        assert!(
            std::fs::read_to_string(dir.join("Groups/River Guard.md"))
                .unwrap()
                .contains("splat_type: faction")
        );

        std::fs::write(dir.join("Flint.md"), "# Flint\n\n## Road\n").unwrap();
        std::fs::write(dir.join("Dust.md"), "# Dust\n\n## Road\n").unwrap();
        std::fs::write(dir.join("Ember.md"), "# Ember\n\n## Lake\n").unwrap();
        shell.reload_index(None);
        let original = "See [[Dust#Road|the trail]].";
        set_note(&mut shell, original);
        shell.click("Note text");
        shell.press("ctrl-end left left left left ctrl-k");
        shell.replace_in("Choose existing", "Ember");
        shell.press("enter");
        assert!(
            shell.has_text(|w| w.contains("has no #Road")),
            "a missing heading is visible"
        );
        shell.capture(&format!("session-inline-link__missing__{w}x{h}"));
        shell.click("Clear #Road");
        shell.press("enter");
        assert_eq!(
            note_words(&mut shell),
            "See [[Ember|the trail]].",
            "clear the heading and keep the label"
        );
        shell.press("ctrl-z");
        assert_eq!(
            note_words(&mut shell),
            original,
            "Undo restores the original destination"
        );
        shell.press("ctrl-k");
        shell.replace_in("Choose existing", "Flint");
        shell.press("enter");
        assert_eq!(
            note_words(&mut shell),
            "See [[Flint#Road|the trail]].",
            "retain an existing passage and label"
        );
        shell.press("ctrl-z ctrl-k");
        shell.replace_in("Choose existing", "Ember#Lake");
        shell.press("enter");
        assert_eq!(
            note_words(&mut shell),
            "See [[Ember#Lake|the trail]].",
            "choose a different passage"
        );
    }
    assert!(frames[1].size.height > frames[0].size.height);
    assert!(frames[3].size.height > frames[2].size.height);
    assert!(frames[5].size.height > frames[3].size.height);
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
        shell.read(|root| root.app.timeline.length.words(&event_of(root, &journey))),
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
    // Its short words show, its whole words are its name (`Undo roll`).
    shell.expect_bounds("Undo roll", "the short form shows");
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
    assert!(
        note_words(&mut shell).contains("[[Shrine of Cinders]]"),
        "the plan line is in the note"
    );
    // Its row says the day it is played on, from the journey's check (W5-D1).
    let day = shell.update(|root, _, _| {
        let index = root.app.lookup.index();
        super::with_plan(root, |sessions, _, book, plan| {
            sessions
                .gv_plan(book, plan, index.as_deref())
                .rows
                .into_iter()
                .find_map(|(row, _)| match row {
                    crate::sessions::page::gpui_facade::PlanRow::Fight(fight)
                        if fight.name == "Shrine of Cinders" =>
                    {
                        let second = match fight.second(false) {
                            crate::sessions::page::gpui_facade::SecondLine::Words {
                                words, ..
                            } => words,
                            crate::sessions::page::gpui_facade::SecondLine::State(state) => {
                                state.to_owned()
                            }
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
    let note = note_handle(&mut shell);
    shell.update(move |_, window, cx| note.set_caret(usize::MAX, window, cx));
    let open = |shell: &mut Shell| shell.lookup_open();
    let close = |shell: &mut Shell| {
        shell.update_and_notify(|root| {
            root.app.lookup.open = false;
        });
    };
    // R1: a held link follows only at its release in the document it was pressed in: not just
    // off the link, not after a key, not after a load of other words.
    let original = note_words(&mut shell);
    for case in ["just off", "a key", "other words"] {
        use crate::gui::harness::MouseInput::{Down, Move, Up};
        let link = shell.expect_bounds("the rookery", "the drawn link");
        let at = gpui::point(link.right() - gpui::px(1.0), link.center().y);
        let none = gpui::Modifiers::default();
        shell.mouse(Down, at, none);
        let release = match case {
            "just off" => gpui::point(at.x + gpui::px(2.0), at.y),
            "a key" => {
                shell.press("escape");
                at
            }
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
        assert!(!open(&mut shell), "R1: a held link, {case}");
        if open(&mut shell) {
            close(&mut shell);
        }
        load_note(&mut shell, &original);
        let note = note_handle(&mut shell);
        shell.update(move |_, window, cx| note.set_caret(usize::MAX, window, cx));
    }
    for words in ["the rookery", "Verori"] {
        shell.click(words);
        assert!(open(&mut shell), "a press on {words:?} opens its note");
        close(&mut shell);
    }
    shell.click("the site");
    assert!(!open(&mut shell), "a web link does not go to Lookup");
    shell.click_through(&["id:session-source", "the rookery"]);
    assert!(
        open(&mut shell),
        "the link still opens its note with source on"
    );
    close(&mut shell);
    shell.click("the site");
    assert!(!open(&mut shell), "a web link still goes outside Lookup");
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
    let note = note_handle(&mut shell);
    shell.update(move |_, window, cx| note.set_caret(usize::MAX, window, cx));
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
    let note = note_handle(&mut shell);
    shell.update(move |_, window, cx| note.set_caret(0, window, cx));
    let close = |shell: &mut Shell| {
        shell.update_and_notify(|root| {
            root.app.lookup.open = false;
        });
    };
    shell.click("the moss trail");
    assert!(shell.lookup_open(), "the drawn reference link works");
    close(&mut shell);
    let at = words.find("moss trail").unwrap() + 2;
    let note = note_handle(&mut shell);
    shell.update(|_, window, cx| {
        note.set_caret(at, window, cx);
        note.focus(window, cx);
    });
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
    let note = note_handle(&mut shell);
    shell.update(move |_, window, cx| {
        note.set_caret(at, window, cx);
        note.focus(window, cx);
    });
    shell.press("ctrl-enter");
    assert!(
        shell.lookup_open(),
        "Ctrl+Enter in the link's source follows it"
    );
    shell.type_text("x");
    let mut edited = words.to_owned();
    edited.insert(at, 'x');
    assert_eq!(
        note_words(&mut shell),
        edited,
        "the next word stays in the draft"
    );
    shell.press("ctrl-z");
    assert_eq!(note_words(&mut shell), words);
    close(&mut shell);
    let note = note_handle(&mut shell);
    shell.update(move |_, window, cx| {
        note.set_caret(2, window, cx);
        note.focus(window, cx);
    });
    shell.press("ctrl-enter");
    assert!(
        !shell.lookup_open(),
        "Ctrl+Enter outside a link follows nothing"
    );
    assert_eq!(note_words(&mut shell), words, "Ctrl+Enter adds no line");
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

/// Copies of the campaign's `Bridge Ambush` named `Fight 1` to `Fight {count}`, each with its
/// own id, read again at once: the Fight menu then lists more than `FIGHT_SEARCH_FROM`.
fn more_fights(shell: &mut Shell, count: usize) {
    shell.update_app(|app| {
        let active = app.campaigns.active_campaign().unwrap().clone();
        let folder = active.path.join("Encounters");
        let words = std::fs::read_to_string(folder.join("Bridge Ambush.md")).unwrap();
        for at in 1..=count {
            let name = format!("Fight {at}");
            let copy: String = words
                .lines()
                .map(|line| {
                    if line.starts_with("splat_id:") {
                        format!("splat_id: {}", uuid::Uuid::new_v4())
                    } else {
                        line.replace("Bridge Ambush", &name)
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");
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
            shell.click("Plan");
            shell.click("Add a fight");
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
            menu_frame(shell, super::NoteView::Left, row);
            assert!(row.right() < split.left() && row.bottom() > left.top());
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
            shell.click_through(&[
                "More to add",
                "Day",
                "1 older result",
                "Undo remove Bridge Ambush",
            ]);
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
    assert!(
        note_words(&mut shell).contains("Fight 7"),
        "the chosen fight joins the plan"
    );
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
    shell.press("ctrl-z");
    assert_eq!(
        note_words(&mut shell),
        before,
        "Ctrl+Z takes the picker's line back"
    );
    shell.press("ctrl-z");
    assert_eq!(
        note_words(&mut shell),
        before_typing,
        "and then the typing before it"
    );
    shell.click_through(&["id:plan-add-fight-button", "Bridge Ambush"]);
    let first = note_words(&mut shell);
    shell.type_in("id:plan-add-fight-button", "fight 8");
    shell.click("Fight 8");
    let second = note_words(&mut shell);
    assert_ne!(first, second);
    shell.press("ctrl-j");
    let note = note_handle(&mut shell);
    shell.update(move |_, window, cx| note.focus(window, cx));
    assert_eq!(
        note_words(&mut shell),
        second,
        "Ctrl+J only moved the caret"
    );
    shell.type_text("Finch");
    assert!(note_words(&mut shell).contains("## What happened\n\nFinch\n\n"));
    shell.press("ctrl-z");
    assert_eq!(
        note_words(&mut shell),
        second,
        "Ctrl+Z takes the words and their spacing back"
    );
    shell.press("ctrl-z");
    assert_eq!(
        note_words(&mut shell),
        first,
        "Undo of Fight 8 keeps the prior pick"
    );
    // Ctrl+J moved the caret without closing the actions above the draft.
    shell.expect_unclipped("Add a fight");
    // Only the original shares its ID with Old Bridge. The other file can be chosen by path.
    shell.update(|root, _, _| {
        let active = root.app.campaigns.active_campaign().unwrap().clone();
        let folder = active.path.join("Encounters");
        let words = std::fs::read_to_string(folder.join("Bridge Ambush.md")).unwrap();
        let copy: String = words
            .lines()
            .map(|line| {
                if line.starts_with("splat_id:") {
                    format!("splat_id: {}", uuid::Uuid::new_v4())
                } else {
                    line.to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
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
    assert!(
        note_words(&mut shell).contains("[[Encounters/North/Bridge Ambush|Bridge Ambush]]"),
        "the pick names the file in North even with two equal display names"
    );
    shell.type_in("id:plan-add-fight-button", "bridge ambush");
    let before = note_words(&mut shell);
    // The words laid out in view (`Shell::texts`): the menu's reason, or a message.
    let says =
        |shell: &mut Shell, why: &str| shell.texts().iter().any(|(words, _)| words.contains(why));
    shell.press("down enter");
    assert_eq!(note_words(&mut shell), before, "a shared ID plans nothing");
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
    assert_eq!(
        note_words(&mut shell),
        before,
        "a copy that keeps the fight's id plans nothing"
    );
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
    assert_eq!(
        note_words(&mut shell),
        before,
        "a fight that left plans nothing"
    );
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
    shell.click("Session");
    new_session(&mut shell, TITLE);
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
    let encounter = shell.read_app(|app| app.encounters.roster_names());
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
    shell.settle();
    shell.expect_unclipped("Back to the plan");
    shell.expect_unclipped("Note text");
    shell.expect_unclipped("Hide left panel");
    assert!(shell.shows_text("No audio yet"));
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
    assert_eq!(
        note_words(&mut shell),
        other,
        "a hidden group cannot write to another note"
    );
    assert!(shell.read_app(|app| app.encounters.group_open_in_plan()));
    shell.click("Session picker");
    shell.type_text("The Crossing");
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
        root.app
            .encounters
            .show_narrow_pane(splat_encounters_ui::encounters::model::NarrowPane::Roster)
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
    assert_eq!(
        shell.read_app(|app| app.encounters.roster_names()),
        encounter,
        "the encounter left open stays as it was"
    );
    shell.click("Close Lookup");
    shell.click_through(&["id:group-back", "Note text", "id:group-back"]);
    shell.press("ctrl-s");
    assert!(
        !shell.read_app(|app| app.encounters.group_open_in_plan()),
        "Ctrl+S saves the group and closes it"
    );
    assert!(
        note_words(&mut shell).contains("Ash Pack"),
        "the saved group joins the plan"
    );
    shell.expect_bounds(
        "Edit group Ash Pack",
        "the saved group is a row of the plan",
    );
    shell.capture("session-plan-groups__03-plan-group-saved__1200x800");
    shell.click("Ash Pack");
    assert!(!shell.read_app(|app| app.encounters.group_open_in_plan()));
    assert!(shell.shows_text("2 × Wolf"));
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
    shell.click("Discard");
    shell.click("Edit group Ash Pack");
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

/// A World entry of the campaign, as `log-from-play` writes it.
fn world_entry(
    dir: &std::path::Path,
    path: &str,
    name: &str,
    kind: &str,
    fields: &str,
) -> uuid::Uuid {
    let id = splat::character::stable_id(path);
    let path = dir.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text = splat::content::formats::fixture(
        "World.md",
        &format!(
            "splat_id: {id}\nsplat_kind: world\nsplat_name: {name}\nsplat_world:\n  type: {kind}\n{fields}"
        ),
        &format!("\n# {name}\n\nA note for tonight.\n"),
    )
    .unwrap();
    std::fs::write(path, text).unwrap();
    id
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
        let keep = world_entry(
            &dir,
            "Locations/Ashfall Keep.md",
            "Ashfall Keep",
            "location",
            "",
        );
        world_entry(
            &dir,
            "NPCs/Captain Varra Black.md",
            VARRA,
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
    shell.settle();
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
            use crate::gui::pages::lookup::tests::world_entry;
            world_entry(shell, NORTH, "Rowan", "npc", "");
            let south = world_entry(shell, SOUTH, "Rowan", "npc", "");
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
                let words = note_words(shell);
                set_note(
                    shell,
                    &words.replace(
                        "[[../North/Rowan|Scout]] [[../South/Rowan|Smith]]",
                        "[[../South/Rowan|Smith]] [[../North/Rowan|Scout]]",
                    ),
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

#[test]
fn storyline_copy_keeps_the_task_destinations() {
    use crate::gui::pages::lookup::tests::world_entry;
    let mut shell = Shell::new("session-story-copy", Seed::Campaign);
    world_entry(&mut shell, "Court.md", "Court", "location", "");
    let court = world_entry(&mut shell, "Places/Court.md", "Court", "location", "");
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
    shell.choose_menu("Left panel view", "Outline");
    shell.click("Note text");
    shell.update(|root, window, cx| {
        page_note_handle(root).set_caret(original.find("Check").unwrap(), window, cx)
    });
    shell.settle();
    shell.click("Make storyline…");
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
    shell.press("ctrl-z");
    assert_eq!(
        note_words(&mut shell),
        original,
        "Undo restores the original task and its block ID"
    );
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
            .run_path("Encounters/Shrine of Cinders.md", &campaign, &modules);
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
            shell.click("Note text");
            shell.press("ctrl-end");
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
            let size = shell.size();
            let label = format!("{}x{}", f32::from(size.width), f32::from(size.height));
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
            shell.capture(&format!("session-commands__menu__{label}"));
            shell.type_text("org");
            shell.press("enter");
            shell.expect_unclipped("Organization name");
            shell.type_text("The watch");
            let choice = shell.target_starting("Create organization “The watch”");
            let bounds = shell.expect_unclipped(&choice);
            assert!(bounds.size.height >= crate::gui::theme::Density::Glance.row());
            shell.capture(&format!("session-commands__name__{label}"));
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

#[test]
fn template_choices_keep_their_own_words() {
    use std::fs;
    let mut shell = Shell::new("session-template-choices", Seed::Campaign);
    shell.click_through(&["Session", "Templates"]);
    for (name, prompt) in [("NPC", "Rumours"), ("Downtime", "At dusk")] {
        shell.click("New template");
        shell.type_text(name);
        shell.click("Create template");
        shell.press("ctrl-end");
        shell.type_text(&format!("## {prompt}"));
        shell.press("ctrl-s");
    }
    let campaign = shell.campaign();
    let templates = crate::sessions::folder(&campaign)
        .unwrap()
        .join(crate::sessions::TEMPLATES);
    let make = || crate::world::create_made(&campaign, "Mara", &crate::world::WorldType::NPC, "");
    let npc = templates.join("NPC.md");
    let saved = fs::read(&npc).unwrap();
    assert_eq!(
        std::str::from_utf8(&saved).unwrap().trim(),
        "# {{title}}\n\n## Rumours",
        "the NPC starter needs no session number"
    );
    fs::write(&npc, [0xff]).unwrap();
    assert!(make().is_err_and(|reason| reason.contains("NPC.md")));
    fs::write(&npc, saved).unwrap();
    let made = make().unwrap();
    assert_eq!(
        crate::sessions::body_of(made.text()).trim(),
        "# Mara\n\n## Rumours"
    );
    let standard = templates.join("Standard session.md");
    fs::write(&standard, [0xff]).unwrap();
    shell.click_through(&["Sessions", "New session"]);
    shell.type_text("The gate");
    shell.press("ctrl-s");
    assert!(shell.has_text(|line| line.contains("Standard session.md")));
    shell.expect_unclipped("Try again");
    shell.capture("session-template-choices__01-read-error__1200x800");
    fs::write(&standard, "## In the market\n").unwrap();
    shell.click("Try again");
    assert!(shell.has_text(|line| line.contains("Start under “In the market”")));
    shell.click_through(&["Session template", "Downtime"]);
    assert!(shell.has_text(|line| line.contains("Start under “At dusk”")));
    shell.capture("session-template-choices__02-custom__1200x800");
    shell.click("Create session");
    shell.type_text("Light the lamps.");
    assert_eq!(
        note_words(&mut shell).trim(),
        "# Session 1: The gate\n\n## At dusk\n\nLight the lamps."
    );

    // A title-only starter can also be used for a session.
    shell.click("New session");
    shell.type_text("The watch");
    shell.click_through(&["Session template", "NPC"]);
    assert!(shell.has_text(|line| line.contains("Start under “Rumours”")));
    shell.click("Create session");
    shell.type_text("A bell rings.");
    assert_eq!(
        note_words(&mut shell).trim(),
        "# The watch\n\n## Rumours\n\nA bell rings.",
        "the first words follow the previewed prompt below the title"
    );
}

#[test]
fn template_source_layout() {
    let views = crate::gui::harness::layout(
        "session-template-source",
        Seed::Campaign,
        |shell| {
            shell.click_through(&["Session", "Templates", "New template"]);
            shell.type_text("Night watch");
            shell.click("Create template");
            shell.press("ctrl-a");
            let words = long_note("Night watch\n\n## What happened\n\n**Dawn** breaks.");
            shell.insert_text(&words);
            shell.press("ctrl-home ctrl-e");
        },
        |shell| {
            let area = shell.expect_unclipped("Template text");
            shell.expect_unclipped("id:template-source");
            shell.expect_unclipped("id:template-delete");
            assert!(
                shell.shows_text("## What happened"),
                "Source includes other blocks"
            );
            let visible = shell
                .visible_words()
                .filter(|text| text.starts_with("Lantern line"))
                .count();
            assert!(visible > 0);
            (area.size.width, visible)
        },
    );
    assert!(views.minimum.1 < views.narrow.1);
    assert!(views.compact.1 < views.desktop.1 && views.desktop.1 < views.tall.1);
    assert!(views.compact.0 < views.desktop.0 && views.tall.0 < views.full_4k.0);
}

/// M0495: the template editor's field is its template's. Words typed and erased in template A
/// do not come back with Ctrl+Z in template B, even when both hold the same words.
#[test]
fn a_template_field_keeps_its_own_text_history() {
    let mut shell = Shell::new("session-template-history", Seed::Campaign);
    shell.click_through(&["Session", "Templates"]);
    for name in ["Downtime", "Travel"] {
        shell.click("New template");
        shell.type_text(name);
        shell.click("Create template");
    }
    let words = |shell: &mut Shell| {
        shell
            .update_app(|app| app.sessions.gv_template())
            .and_then(|view| view.file.map(|(_, now, ..)| now.words.to_string()))
            .expect("a template of the campaign")
    };
    shell.click("id:template-row-Downtime");
    let downtime = words(&mut shell);
    let (old_path, _, _, delete) = shell
        .update_app(|app| app.sessions.gv_template())
        .and_then(|view| view.file)
        .unwrap();
    shell.click("Template text");
    shell.press("ctrl-end");
    shell.type_text("Dusk!");
    assert!(words(&mut shell).ends_with("Dusk!"), "the words are typed");
    for _ in 0.."Dusk!".len() {
        shell.press("backspace");
    }
    assert_eq!(words(&mut shell), downtime, "and erased");
    // The control: Ctrl+Z in Downtime brings back what was erased there. Then it is erased
    // again, so both templates hold the same words.
    shell.press("ctrl-z");
    let back = words(&mut shell);
    assert_ne!(
        back, downtime,
        "Ctrl+Z in Downtime brings back its own erased words"
    );
    for _ in 0..back.len() - downtime.len() {
        shell.press("backspace");
    }
    assert_eq!(words(&mut shell), downtime);
    shell.click("id:template-row-Travel");
    let travel = words(&mut shell);
    assert_eq!(travel, downtime, "both templates hold the same words");
    shell.click("Template text");
    shell.press("ctrl-z");
    assert_eq!(
        words(&mut shell),
        travel,
        "n0-template-owner: Ctrl+Z in Travel gave it the words typed in Downtime"
    );
    // Issue 984 in a template: Enter makes the next item of a list, one step of the field's
    // own Undo.
    shell.press("ctrl-end enter enter");
    shell.type_text("- Oars");
    let listed = words(&mut shell);
    // A delayed Undo from the previous editor cannot take Travel's last edit.
    shell.update_app(|app| app.sessions.gv_template_step(&old_path, true));
    assert_eq!(words(&mut shell), listed, "Downtime cannot undo Travel");
    shell.update_app(|app| app.sessions.gv_delete_template(&delete));
    assert_eq!(words(&mut shell), listed, "Downtime cannot delete Travel");
    shell.press("enter");
    assert_eq!(
        words(&mut shell),
        format!("{listed}\n- "),
        "Enter makes the next item"
    );
    shell.press("ctrl-z");
    assert_eq!(words(&mut shell), listed, "one Ctrl+Z takes it back");
    shell.press("ctrl-a");
    shell.insert_text("Gate");
    shell.press("ctrl-a ctrl-f");
    assert!(
        shell.shows_text("1 of 1"),
        "Find starts with the selected words"
    );
    shell.click("Replace");
    shell.type_in("Replace with", "North Gate");
    shell.press("enter enter");
    assert_eq!(
        words(&mut shell),
        "North Gate",
        "Replace stops after the last match"
    );
    assert!(
        shell.shows_text("1 left. Next starts over."),
        "the new Gate needs an explicit wrap"
    );
    shell.click("Next match");
    shell.click("Replace");
    assert_eq!(
        words(&mut shell),
        "North North Gate",
        "Next can wrap to the new match"
    );
    shell.press("escape");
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

/// The two full editors share their draft and Undo history, but each keeps its own place.
#[test]
fn two_editors_share_one_draft() {
    let mut shell = Shell::sized("session-two-editors", Seed::Campaign, 1920., 1080.);
    new_session_on_page(&mut shell, TITLE);
    let words = long_note("The ferryman returned.\n\n## What happened\n");
    set_note(&mut shell, &words);
    shell.choose_menu("Left panel view", "Editor");
    expect_aligned_editors(&mut shell);
    shell.click("Note text");
    shell.press("ctrl-home");
    shell.click("Left note text");
    shell.press("ctrl-home");
    shell.type_then_press_unsettled("At dusk. ", "ctrl-s");
    let edited = format!("At dusk. {words}");
    assert_eq!(note_words(&mut shell), edited);
    let file = std::fs::read_to_string(session_file(&mut shell)).expect("the saved note");
    assert!(file.ends_with(&edited), "Ctrl+S saves from the left editor");
    let left_editor = |shell: &mut Shell| {
        shell
            .read(|root| super::note::handle(root, super::NoteView::Left).expect("the left editor"))
    };
    let page = note_handle(&mut shell);
    assert_eq!(shell.inspect(|cx| page.read(cx).words.to_string()), edited);
    shell.click("Note text");
    shell.press("ctrl-z");
    assert_eq!(note_words(&mut shell), words, "Undo crosses editors");
    let left = left_editor(&mut shell);
    assert_eq!(shell.inspect(|cx| left.read(cx).words.to_string()), words);
    shell.press("ctrl-shift-z ctrl-home");
    assert_eq!(note_words(&mut shell), edited);

    shell.click("Left note text");
    shell.press("ctrl-end");
    shell.type_text("Dawn broke.");
    assert_eq!(note_words(&mut shell), format!("{edited}Dawn broke."));
    let places = |shell: &mut Shell| {
        let left = left_editor(shell);
        let page = note_handle(shell);
        shell.inspect(|cx| {
            [left, page].map(|editor| (editor.caret(cx), editor.scroll(cx).offset().y))
        })
    };
    let before = places(&mut shell);
    assert_eq!(before[0].0, note_words(&mut shell).len());
    assert!(before[0].1 < px(0.), "the left editor scrolled to the end");
    assert_eq!(before[1], (0, px(0.)), "the draft stayed at the start");
    let held = shell.inspect(|cx| page.read(cx));
    let selected = edited.len()..edited.len() + "Dawn".len();
    shell.update(|_, window, cx| {
        left.select_with_direction(selected.clone(), true, window, cx);
    });
    let left_read = shell.inspect(|cx| left.read(cx));
    assert_eq!(left_read.selection, selected);
    assert!(left_read.reversed);
    let places_before = places(&mut shell);
    for source in [true, false] {
        shell.press("ctrl-e");
        shell.inspect(|cx| {
            assert_eq!(left.is_source(cx), source, "Ctrl+E follows focus");
            assert!(!page.is_source(cx), "the draft stays formatted");
            assert_eq!(left.read(cx), left_read);
            assert_eq!(page.read(cx), held);
        });
        assert_eq!(places(&mut shell), places_before);
    }
    for (action, source) in [
        ("Source in left editor", true),
        ("Formatted in left editor", false),
    ] {
        shell.click(action);
        shell.inspect(|cx| {
            assert_eq!(left.is_source(cx), source);
            assert!(!page.is_source(cx));
            assert_eq!(left.read(cx), left_read);
        });
    }
    shell.press("ctrl-end");
    shell.click("Hide left panel");
    shell.expect_no_target("Left note text", "the second editor folded");
    shell.click("Show left panel");
    shell.expect_unclipped("Left note text");
    assert_eq!(places(&mut shell), before);
    shell.choose_menu("Left panel view", "Outline");
    shell.choose_menu("Left panel view", "Editor");
    shell.expect_unclipped("Left note text");
    assert_eq!(places(&mut shell), before);

    shell.update(|_, _, cx| {
        crate::gui::kit::edge::set_column_width(
            "session_list_panel",
            Some(f32::from(super::LIST_MIN)),
            cx,
        );
    });
    shell.settle();
    shell.click("Left note text");
    let before = ["Left note text", "Note text"].map(|name| shell.expect_unclipped(name));
    shell.press("ctrl-f ctrl-h ctrl-a");
    shell.type_text("Lantern");
    shell.settle();
    shell.capture("session-two-editors__find__1920x1080");
    for (name, was) in ["Left note text", "Note text"].into_iter().zip(before) {
        assert_eq!(
            shell.expect_unclipped(name),
            was,
            "Find keeps {name} in place"
        );
    }
    expect_aligned_editors(&mut shell);
    let left = shell.expect_unclipped("Left note text");
    for name in [
        "Find",
        "Replace with",
        "Replace",
        "Replace all",
        "Find options",
        "Previous match",
        "Next match",
        "Close find",
    ] {
        let bounds = shell.expect_unclipped(name);
        assert!(
            bounds.right() <= left.right() + px(2.),
            "{name} extends past the left editor: {bounds:?}"
        );
        if matches!(name, "Find" | "Replace with") {
            assert!(
                bounds.size.width >= px(96.),
                "{name} needs room to type: {bounds:?}"
            );
        }
    }
    shell.press("escape");
    let left_editor_handle = left_editor(&mut shell);
    assert!(shell.in_window(|window, cx| left_editor_handle.focused(window, cx)));
    shell.click("Note text");
    shell.press("ctrl-f");
    expect_aligned_editors(&mut shell);
    assert!(shell.expect_unclipped("Find").left() > left.right());
    shell.press("ctrl-e");
    assert!(
        shell.inspect(|cx| !page.is_source(cx) && !left_editor_handle.is_source(cx)),
        "Ctrl+E in Find leaves both editors alone"
    );
}

/// Lookup owns the edge beside the note, including across restarts.
#[test]
fn note_frame_follows_lookup_width() {
    let wide = size(px(1600.0), px(900.0));
    let mut shell = Shell::with_size("session-note-frame", Seed::Campaign, wide);
    new_session_on_page(&mut shell, TITLE);
    shell.press("ctrl-k");
    let splitter = "Resize Lookup column";
    let kept = |shell: &mut Shell| shell.read(|root| root.app.ui_store.saved_width("lookup"));
    let edge = shell.expect_bounds(splitter, "the shared splitter");
    let natural = edge.center().x;
    let record = shell.expect_unclipped("Record this session");
    let editor = shell.expect_bounds("Note text", "the note’s editor");
    shell.drag(
        edge.center(),
        gpui::point(natural - px(80.0), edge.center().y),
    );
    let dragged = kept(&mut shell).expect("the dragged width is kept");
    let narrower = shell.expect_bounds("Note text", "the note’s editor");
    assert!(
        // A focus ring can add a pixel on each side of one of the two.
        (f32::from(editor.size.width - narrower.size.width) - 80.0).abs() <= 2.0,
        "the editor follows the drag: {editor:?}, then {narrower:?}"
    );
    // The draft toolbar follows the editor. Record stays in the page header.
    let plan = shell.expect_unclipped("Plan");
    let actions_end_at_note = |shell: &mut Shell| {
        let details = shell.expect_unclipped("Plan");
        let note = shell.expect_unclipped("Note text");
        details == plan && details.right() < note.center().x
    };
    assert!(
        actions_end_at_note(&mut shell),
        "Plan follows the dragged note"
    );
    assert_eq!(shell.expect_unclipped("Record this session"), record);
    // Notes takes over Lookup's column, including the extra width from the drag.
    shell.click("Close Lookup");
    shell.click("Timeline");
    shell.press("ctrl-j");
    let panel = shell.expect_unclipped("Note text");
    let inner = px(dragged) - crate::gui::theme::M * 2.;
    assert!(
        (inner - panel.size.width).abs() <= px(2.),
        "the panel’s editor {panel:?} fills the space between its gutters {inner:?}"
    );
    shell.press("ctrl-j");
    shell.click("Session");
    let mut shell = shell.reopen("session-note-frame");
    assert_eq!(
        kept(&mut shell),
        Some(dragged),
        "a new start reads the kept width"
    );
    shell.click("Session");
    shell.press("ctrl-k");
    let edge = shell.expect_bounds(splitter, "the shared splitter");
    assert!(
        (f32::from(natural - edge.center().x) - 80.0).abs() <= 1.0,
        "after a new start the note has the dragged width: its edge at {:?}, natural {natural:?}",
        edge.center().x
    );
    shell.click_at(edge.center());
    shell.press("home");
    assert_eq!(kept(&mut shell), None, "Home forgets the kept width");
    let edge = shell.expect_bounds(splitter, "the shared splitter");
    assert_eq!(
        edge.center().x,
        natural,
        "Home gives the natural width back"
    );
    assert!(actions_end_at_note(&mut shell), "Plan follows Home");
    // The editor and draft toolbar can grow wider than the reader's measure.
    let at_home = shell.expect_bounds("Note text", "the note’s editor");
    shell.drag(
        edge.center(),
        gpui::point(natural + px(120.0), edge.center().y),
    );
    let widened = kept(&mut shell).expect("the widened width is kept");
    let wider = shell.expect_bounds("Note text", "the note’s editor");
    assert!(
        (f32::from(wider.size.width - at_home.size.width) - 120.0).abs() <= 2.0
            && wider.size.width > crate::gui::theme::READER_MEASURE + px(100.0),
        "the editor widens past the reader's measure: {at_home:?}, then {wider:?}"
    );
    assert!(
        actions_end_at_note(&mut shell),
        "Plan follows the widened note"
    );
    let long = "The ferryman spoke of ash on the water and of lanterns under the bridge at night.";
    let words = note_words(&mut shell);
    let lines: String = (0..60).map(|at| format!("Line {at}.\n\n")).collect();
    set_note(&mut shell, &format!("{words}{long}\n\n{lines}"));
    let note = note_handle(&mut shell);
    assert!(
        !shell.inspect(|cx| note.is_source(cx)),
        "the note is formatted"
    );
    let paragraph = |shell: &mut Shell| {
        shell.settle();
        shell.text_bounds(|text| text.starts_with("The ferryman spoke"))
    };
    let read = paragraph(&mut shell).expect("the long formatted paragraph");
    assert!(
        read.size.width > crate::gui::theme::READER_MEASURE + px(40.0),
        "the formatted note fills the widened frame: {read:?}"
    );
    // The editor's scroll bar sits inside its frame, clear of the splitter.
    // Drag its centre and check that the note scrolls without a resize.
    let edge = shell.expect_bounds(splitter, "the shared splitter");
    let column = shell.inspect(|cx| note.scroll(cx).bounds());
    assert!(
        column.right() <= edge.center().x - crate::gui::theme::SPLITTER_WIDTH / 2.0,
        "the scroll bar in {column:?} is clear of the splitter {edge:?}"
    );
    let bar = gpui::point(
        column.right() - crate::gui::theme::SCROLL_BAR_WIDTH / 2.0,
        column.center().y,
    );
    shell.update(move |_, window, cx| {
        window.dispatch_event(crate::gui::harness::pointer::hover(bar), cx);
    });
    shell.drag(bar, gpui::point(bar.x, bar.y + px(200.0)));
    assert_eq!(
        kept(&mut shell),
        Some(widened),
        "the drag did not resize the note"
    );
    assert!(
        paragraph(&mut shell).is_none_or(|now| now.top() < read.top()),
        "the drag at the scroll bar scrolled the note"
    );
}

/// At 960 the draft toolbar follows the edge of the note.
#[test]
fn draft_toolbar_ends_at_the_note() {
    let mut shell = Shell::small("session-note-tab", Seed::Campaign);
    new_session_on_page(&mut shell, TITLE);
    shell.expect_unclipped("Record this session");
    let details = shell.expect_unclipped("Plan");
    let note = shell.expect_unclipped("Note text");
    assert!(
        details.right() < note.center().x
            && details.right() < shell.expect_unclipped("Edit date").left(),
        "Plan {details:?} precedes the date near the start of the note {note:?}"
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

#[test]
fn a_composition_stays_in_its_session_when_last_time_opens() {
    let mut shell = Shell::new("session-note-composition-owner", Seed::Campaign);
    new_session_on_page(&mut shell, "Alder at dawn");
    let first = note_words(&mut shell);
    shell.press("ctrl-s");
    new_session(&mut shell, "Birch at noon");
    let path = shell.read_app(|app| app.sessions.gv_selected_note().unwrap().path.clone());
    let note = note_handle(&mut shell);
    shell.update(move |_, window, cx| {
        note.focus(window, cx);
        note.compose("楓", window, cx);
    });
    shell.click("id:last-time-link");
    assert_eq!(
        note_words(&mut shell),
        first,
        "the previous session keeps its words"
    );
    assert!(
        std::fs::read_to_string(&path).unwrap().contains("楓"),
        "leaving the field commits its letters to the session it was editing"
    );
}

/// Issue 988: an outside change lands while the input method holds marked text. The editor
/// keeps its words until the composition ends; then the composed letters replace what the
/// composition began over, in the sentence they were composed in, in the newer words: over a
/// selected word, with a line like it added above; and at a caret, with lines added above and
/// below.
#[test]
fn a_composition_lands_in_its_sentence_after_an_outside_change() {
    let mut shell = Shell::new("session-note-composition-load", Seed::Campaign);
    shell.click("Session");
    let original = "## What happened\n\nA kite landed.\n";
    let at = original.find("kite").unwrap();
    let cases = [
        // The selected word, and a line above it with the same word.
        (
            "Pond",
            at..at + 4,
            original.replace("A kite landed.", "A kite rose.\nA kite landed."),
            "楓",
            "楓 landed",
        ),
        // A caret after the word, and lines added before and after the note's words.
        (
            "Gull",
            at + 4..at + 4,
            format!("North.\n{original}South.\n"),
            "楓",
            "kite楓 landed",
        ),
        // Clearing the marked letters cancels the composition over the selection.
        (
            "Lark",
            at..at + 4,
            format!("North.\n{original}"),
            "",
            "kite landed",
        ),
    ];
    for (title, range, incoming, commit, composed) in cases {
        new_session(&mut shell, title);
        load_note(&mut shell, original);
        let note = note_handle(&mut shell);
        shell.update(|_, window, cx| {
            note.focus(window, cx);
            note.select(range, window, cx);
            note.compose("か", window, cx);
        });
        load_note(&mut shell, &incoming);
        assert_eq!(
            note_words(&mut shell),
            incoming,
            "{title}: the note holds the outside words"
        );
        shell.update(move |_, window, cx| note.commit(commit, window, cx));
        shell.press("ctrl-s");
        assert_eq!(
            review_saved_body(&mut shell),
            incoming.replace("kite landed", composed),
            "{title}: the composed letters landed in their sentence"
        );
    }
    // A move that ends the composition acts after the draft took it: Ctrl+Home goes to the start
    // of the newer words, and the composed letter stays in its sentence.
    new_session(&mut shell, "Heron");
    load_note(&mut shell, original);
    let note = note_handle(&mut shell);
    shell.update(move |_, window, cx| {
        note.focus(window, cx);
        note.select(at + 4..at + 4, window, cx);
        note.compose("か", window, cx);
    });
    let incoming = format!("North.\n{original}");
    load_note(&mut shell, &incoming);
    shell.press("ctrl-home");
    shell.type_text("X");
    shell.press("ctrl-s");
    assert_eq!(
        review_saved_body(&mut shell),
        format!("X{}", incoming.replace("kite landed", "kiteか landed")),
        "Heron: the move acted on the newer words, after the composed letter landed"
    );
}

/// Ctrl+J puts the caret under `What happened`. Down and Up change no bytes or save state.
/// A write outside the open block is shown at once. Switching to source and back keeps the
/// caret and open block. After reloading an outside edit, Ctrl+Z does nothing. On restart,
/// the note is at rest, fully drawn.
#[test]
fn the_note_editor_on_the_page() {
    let mut shell = Shell::new("session-note-editor", Seed::Campaign);
    shell.click("Session");
    new_session(&mut shell, TITLE);
    // B4 on a new note of the whole Standard template at this size: a write into a block in
    // view that is not open is drawn at once.
    let standard = note_words(&mut shell);
    let note = note_handle(&mut shell);
    shell.update(move |_, window, cx| note.set_caret(2, window, cx));
    set_note(
        &mut shell,
        &standard.replace(
            "## Secrets and clues\n",
            "## Secrets and clues\n\nThe keeper lit the beacon.\n",
        ),
    );
    assert!(
        shell
            .texts()
            .iter()
            .any(|(drawn, _)| drawn.contains("The keeper lit the beacon.")),
        "the written line is drawn on a new Standard note"
    );
    set_note(&mut shell, &standard);
    // The note's end stays in view at this size: the test writes at its end, and the standard
    // template's Secrets and clues section would push those lines below the window.
    without_secrets(&mut shell);
    let path = shell
        .read(|root| root.app.sessions.gv_selected_note().map(|n| n.path.clone()))
        .expect("the note's file");
    // Ctrl+J gives the note the keyboard with the caret under `What happened`.
    shell.press("ctrl-j");
    let words = note_words(&mut shell);
    let note = note_handle(&mut shell);
    let caret = shell.inspect(|cx| note.caret(cx));
    let under = words.find("## What happened\n").expect("the heading") + "## What happened\n".len();
    assert!(
        (under..under + 2).contains(&caret),
        "Ctrl+J put the caret under What happened: {caret} for {under}"
    );
    // Ctrl+S with no new text leaves the saved note alone.
    shell.press("ctrl-s");
    let file = std::fs::read_to_string(&path).expect("the note's file");
    // B7: a walk through the whole note and back asks for no save and changes no byte.
    let saved = |shell: &mut Shell| {
        shell
            .texts()
            .iter()
            .any(|(drawn, _)| drawn.as_str() == "Saved")
    };
    assert!(saved(&mut shell), "Saved shows before the walk");
    let note = note_handle(&mut shell);
    shell.update(move |_, window, cx| {
        note.set_caret(0, window, cx);
        note.focus(window, cx);
    });
    for _ in 0..words.lines().count() + 2 {
        shell.press("down");
    }
    for _ in 0..words.lines().count() + 2 {
        shell.press("up");
    }
    assert_eq!(note_words(&mut shell), words, "the walk changed no word");
    assert!(saved(&mut shell), "Saved stays");
    shell.wait(std::time::Duration::from_secs(3));
    assert_eq!(
        std::fs::read_to_string(&path).expect("the note's file"),
        file,
        "the file's bytes are the same"
    );
    // B4: a write into a block that is not open is drawn at once.
    let note = note_handle(&mut shell);
    shell.update(move |_, window, cx| note.set_caret(2, window, cx));
    set_note(
        &mut shell,
        &words.replace(
            "## Open threads\n",
            "## Open threads\n\nWho lit the beacon?\n",
        ),
    );
    assert!(
        shell.has_text(|drawn| drawn.contains("Who lit the beacon?")),
        "the written line is drawn"
    );
    // Source and back keeps the caret and the open block.
    let at = note_words(&mut shell).find("Who lit").expect("the line") + 4;
    let note = note_handle(&mut shell);
    shell.update(move |_, window, cx| note.set_caret(at, window, cx));
    let note = note_handle(&mut shell);
    shell.click("id:session-source");
    assert!(shell.inspect(|cx| note.is_source(cx)));
    shell.click("id:session-source");
    assert!(!shell.inspect(|cx| note.is_source(cx)));
    let note = note_handle(&mut shell);
    let (caret, open) = shell.inspect(|cx| {
        (
            note.caret(cx),
            note.model(cx, |model| model.view().map(|view| view.text.to_owned())),
        )
    });
    assert_eq!(caret, at, "Source and back kept the caret");
    assert_eq!(
        open.as_deref(),
        Some("Who lit the beacon?"),
        "and the open block"
    );
    // B5: after Reload of an outside edit, Ctrl+Z does nothing.
    shell.press("ctrl-s");
    let headings = shell.expect_bounds("Sections", "the saved note has an outline");
    let note = note_handle(&mut shell);
    shell.update(move |_, window, cx| note.focus(window, cx));
    shell.type_text("Q");
    assert!(shell.shows_text("Saving…"), "the edit is waiting to save");
    assert_eq!(
        shell.expect_bounds("Sections", "the edited note has an outline"),
        headings,
        "the outline stays still during autosave"
    );
    let outside = std::fs::read_to_string(&path)
        .expect("the note's file")
        .replace("Who lit the beacon?", "Rain all week.");
    std::fs::write(&path, &outside).expect("the outside edit");
    shell.update_and_notify(|root| root.app.sessions.check_disk_now());
    // The save finds the file changed: the DM chooses.
    shell.press("ctrl-s");
    shell.click("Use disk version");
    let reloaded = note_words(&mut shell);
    assert!(
        reloaded.contains("Rain all week."),
        "the reload took the file"
    );
    let note = note_handle(&mut shell);
    shell.update(move |_, window, cx| note.focus(window, cx));
    shell.press("ctrl-z");
    assert_eq!(
        note_words(&mut shell),
        reloaded,
        "Ctrl+Z did nothing after Reload"
    );
    // D1, D2 and D4 in the session note on the page, in its own column.
    let before = note_words(&mut shell);
    let long = long_note(&before);
    set_note(&mut shell, &long);
    let note = note_handle(&mut shell);
    shell.update(|_, window, cx| note.set_caret(0, window, cx));
    crate::gui::kit::note_editor::tests::page_drag(
        &mut shell,
        &note,
        &long,
        "The ferryman waits",
        "Gulls circle",
    );
    set_note(&mut shell, &before);
    // F1: on the page's frame, a paragraph with no markup breaks at the same words open and
    // drawn at every width of the sweep.
    let paragraph = "A long paragraph that keeps going so that it wraps over several rows in the editor: the road bends past the mill, the old watchtower, the three standing stones and the inn where the cook keeps a ledger of every traveller who ever paid in silver.";
    let swept = note_words(&mut shell).replace(
        "## What happened\n",
        &format!("## What happened\n\n{paragraph}\n"),
    );
    set_note(&mut shell, &swept);
    let start = swept.find(paragraph).expect("the paragraph");
    let note = note_handle(&mut shell);
    let mut differ = Vec::new();
    shell.choose_menu("Left panel view", "Outline");
    let room = shell.update(|root, window, cx| root.page_width(window, cx)) - crate::gui::theme::L;
    let mut drawn_widths = std::collections::BTreeSet::new();
    for width in crate::gui::kit::note_editor::tests::sweep_widths() {
        shell.update(move |_, _, cx| {
            crate::gui::kit::edge::set_column_width(
                "session_list_panel",
                Some(f32::from(room) - width),
                cx,
            );
            cx.notify();
        });
        shell.settle();
        drawn_widths.insert(shell.expect_unclipped("Note text").size.width);
        if let Err(error) = crate::gui::kit::note_editor::tests::wrap_breaks(
            &mut shell,
            &note,
            &swept,
            start..start + paragraph.len(),
            "A long paragraph",
        ) {
            let drawn = shell.bounds("Note text").map(|frame| frame.size.width);
            differ.push(format!("at {width} px (frame {drawn:?}): {error}"));
        }
    }
    shell.update(|_, _, cx| {
        crate::gui::kit::edge::set_column_width("session_list_panel", None, cx);
        cx.notify();
    });
    shell.click("Hide left panel");
    assert!(
        drawn_widths.len() >= 26,
        "the sweep resizes the draft: {drawn_widths:?}"
    );
    assert!(
        differ.is_empty(),
        "on the page, the open paragraph breaks where the drawn one does:\n{}",
        differ.join("\n")
    );
    set_note(&mut shell, &swept.replace(&format!("{paragraph}\n"), ""));
    // E: captures of the note in the editor.
    capture_note_blocks(&mut shell, "1200x800");
    // B8: with the campaign's link index the Reader rewrites wiki links before it parses; a
    // press after a link still lands on the pressed word's byte.
    let lines = [
        "[[Verori]] then the gate",
        "[[Verori|the home country]] then the river",
        "[[Nowhere at all]] then the hills",
    ];
    let words = format!("{reloaded}\n{}\n", lines.join("\n\n"));
    set_note(&mut shell, &words);
    assert!(
        shell.texts().iter().any(
            |(drawn, _)| drawn.contains("the home country then the river") && !drawn.contains('|')
        ),
        "the Reader rewrote the links: {:?}",
        shell
            .texts()
            .iter()
            .map(|(drawn, _)| drawn.clone())
            .collect::<Vec<_>>()
    );
    // Each press is made on a drawn line: the caret first goes to the note's start, which
    // closes the line a press before opened.
    let away = |shell: &mut Shell| {
        let note = note_handle(shell);
        shell.update(move |_, window, cx| note.set_caret(0, window, cx));
    };
    for line in lines {
        away(&mut shell);
        // What the Reader draws: the link's words, then the rest.
        let label = line[2..line.find("]]").expect("the link")]
            .rsplit('|')
            .next()
            .expect("words");
        let shown = format!("{label}{}", &line[line.find("]]").expect("the link") + 2..]);
        let (drawn, bounds) = shell
            .unique_text(|drawn, _| drawn.ends_with(&shown))
            .unwrap_or_else(|| panic!("{shown:?} is drawn"));
        shell.click_at(gpui::point(bounds.right() - px(1.0), bounds.center().y));
        let end = words.find(line).expect("the line") + line.len();
        let note = note_handle(&mut shell);
        let caret = shell.inspect(|cx| note.caret(cx));
        assert_eq!(
            caret, end,
            "a press at the end of {line:?} lands on its last byte"
        );
        away(&mut shell);
        // A press on the first letter of the word right after the link, measured in the
        // Reader's faces (a link to nothing starts with its warning icon).
        let before = drawn[..drawn.find("then").expect("then")].to_owned();
        let width = shell.update(move |_, window, _| drawn_width(window, &before));
        shell.click_at(gpui::point(
            bounds.left() + width - px(1.0),
            bounds.center().y,
        ));
        let then = words.find(line).expect("the line") + line.find("then").expect("then");
        let note = note_handle(&mut shell);
        let caret = shell.inspect(|cx| note.caret(cx));
        assert_eq!(
            caret, then,
            "a press on `then` after {line:?} lands on its first byte"
        );
    }
    // B6: after a restart the note is at rest, fully drawn.
    shell.press("ctrl-s");
    let mut shell = shell.reopen("session-note-editor");
    shell.click("Session");
    let note = note_handle(&mut shell);
    assert!(
        shell.inspect(|cx| note.model(cx, |model| model.view().is_none())),
        "the note opens at rest"
    );
    assert!(
        shell.has_text(|drawn| drawn.contains("Rain all week.")),
        "fully drawn"
    );
    shell.capture("session-note-write__01-at-rest__1200x800");
    // R4: the history belongs to one load of the draft. In the Notes panel, an outside edit above
    // its slice (the slice's words unchanged) is a new load: Ctrl+Z reaches nothing before it.
    let path = session_file(&mut shell);
    let outside_above = |shell: &mut Shell, line: &str| {
        let source = std::fs::read_to_string(&path).expect("the note's file");
        let outside = source.replace("## What happened", &format!("{line}\n\n## What happened"));
        std::fs::write(&path, &outside).expect("the outside edit");
        shell.update_and_notify(|root| root.app.sessions.check_disk_now());
        assert!(
            note_words(shell).contains(line),
            "the note followed the file"
        );
    };
    shell.click("Timeline");
    shell.press("ctrl-j");
    shell.type_text("Bird tracks");
    shell.press("ctrl-s ctrl-j");
    outside_above(&mut shell, "Before the panel.");
    shell.press("ctrl-j");
    for _ in 0..4 {
        shell.press("ctrl-z");
    }
    assert!(
        note_words(&mut shell).contains("Bird tracks"),
        "panel Undo stopped at the outside reload"
    );
    shell.press("ctrl-j");
    // The same on the page.
    shell.click("Session");
    let note = note_handle(&mut shell);
    shell.update(move |_, window, cx| note.focus(window, cx));
    shell.type_text("Owl");
    shell.press("ctrl-s");
    outside_above(&mut shell, "Before the page.");
    let note = note_handle(&mut shell);
    shell.update(move |_, window, cx| note.focus(window, cx));
    for _ in 0..4 {
        shell.press("ctrl-z");
    }
    assert!(
        note_words(&mut shell).contains("Owl"),
        "page Undo stopped at the outside reload"
    );
    // A, an unrelated B, Undo of A: B stays (each session's note has its own history).
    shell.type_text("A1");
    shell.press("ctrl-s");
    new_session(&mut shell, "Second");
    let note = note_handle(&mut shell);
    shell.update(move |_, window, cx| note.focus(window, cx));
    shell.type_text("B2");
    shell.press("ctrl-s");
    let second = note_words(&mut shell);
    shell.press("ctrl-\\");
    let row = |words: &str| {
        crate::gui::kit::probe::unique_name(|name| {
            name.contains(words) && name.starts_with("Session ") && name.contains(" · ")
        })
        .unwrap_or_else(|| panic!("a row for {words:?}"))
    };
    shell.click(&row("Ash on the Road"));
    let note = note_handle(&mut shell);
    shell.update(move |_, window, cx| note.focus(window, cx));
    shell.press("ctrl-z");
    shell.click(&row("Second"));
    assert_eq!(note_words(&mut shell), second, "B's words stayed");
    // T4: in the Notes panel, an event's link update is an act with its own Undo.
    new_session(&mut shell, "Pine gate");
    let event = shell.update_app(|app| {
        app.timeline
            .add(crate::timeline::Kind::LongRest, app.sessions.gv_selected())
    });
    set_note(
        &mut shell,
        &format!("## What happened\n\n[[Timeline#^{event}|Long rest]]\n"),
    );
    shell.click("Timeline");
    shell.press("ctrl-j");
    shell.type_text("Moss");
    shell.press("ctrl-s");
    let before = note_words(&mut shell);
    assert!(before.contains("Moss") && before.contains("|Long rest]]"));
    shell.update_and_notify(|root| {
        let app = &mut root.app;
        let book = &mut app.timeline;
        book.events_mut()
            .iter_mut()
            .find(|e| e.id == event)
            .unwrap()
            .title = "Gate watch".into();
        book.touch();
        let offer = app
            .sessions
            .event_link_offer(book, &event)
            .expect("rename offer");
        app.sessions.accept_event_link_offer(offer);
    });
    let updated = note_words(&mut shell);
    assert!(updated.contains("|Gate watch]]"));
    // T4: the update has its own result line and Undo, so it owns the Undo of these words
    // alone: the panel's Ctrl+Z takes back neither the update nor the typing before it.
    shell.press("ctrl-z ctrl-z");
    assert_eq!(
        note_words(&mut shell),
        updated,
        "Ctrl+Z leaves the link update to its own Undo"
    );
    // An image pasted into the note: saved beside it (the campaign names no attachment folder)
    // under a free name, written whole, and embedded at the caret, with its result line and
    // Undo. A second paste in the same second takes the next free name.
    shell.click("Session");
    if shell.bounds("Note text").is_none() {
        shell.click("Hide left panel");
    }
    set_note(&mut shell, "Map:\n");
    let note = note_handle(&mut shell);
    shell.update(move |_, window, cx| {
        note.set_caret(5, window, cx);
        note.focus(window, cx);
    });
    let paste = |shell: &mut Shell, bytes: &[u8]| {
        let image = gpui::Image::from_bytes(gpui::ImageFormat::Webp, bytes.to_vec());
        shell.update(move |_, _, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_image(&image));
        });
        shell.press("ctrl-v");
    };
    let folder = path.parent().expect("the note's folder").to_path_buf();
    let stamp = crate::hermetic::image_stamp();
    let (first, second) = (
        format!("Pasted image {stamp}.webp"),
        format!("Pasted image {stamp} 1.webp"),
    );
    // WebP images whose bytes are also UTF-8 words: a byte-order mark added to one is a change
    // of its bytes, though not of its words.
    let (first_bytes, second_bytes) = (b"RIFF\x04\0\0\0WEBPfirst", b"RIFF\x04\0\0\0WEBPsecond");
    // An embed names its file by its path from the campaign's folder.
    let campaign = shell.read_app(|app| app.campaigns.active_campaign().unwrap().path);
    let inside = folder
        .strip_prefix(&campaign)
        .expect("the note is in the campaign")
        .to_string_lossy()
        .into_owned();
    let (first_target, second_target) = (format!("{inside}/{first}"), format!("{inside}/{second}"));
    let frame = shell.expect_unclipped("Note text");
    paste(&mut shell, first_bytes);
    assert_eq!(note_words(&mut shell), format!("Map:\n![[{first_target}]]"));
    assert_eq!(
        std::fs::read(folder.join(&first)).ok().as_deref(),
        Some(&first_bytes[..])
    );
    // The index takes the one image in: the embed finds it.
    shell.expect_index();
    let found = |shell: &mut Shell, target: &str| {
        let target = target.to_owned();
        shell.read(move |root| {
            root.app.lookup.index().is_some_and(|index| {
                matches!(index.image(&target), crate::world::ImageFound::Found(_))
            })
        })
    };
    assert!(
        found(&mut shell, &first_target),
        "the embed finds the image"
    );
    let says =
        |shell: &mut Shell, part: &str| shell.texts().iter().any(|(words, _)| words.contains(part));
    assert!(says(
        &mut shell,
        &format!("Saved “{first}” in the note’s folder and embedded it.")
    ));
    paste(&mut shell, second_bytes);
    assert_eq!(
        note_words(&mut shell),
        format!("Map:\n![[{first_target}]]![[{second_target}]]")
    );
    assert_eq!(
        std::fs::read(folder.join(&second)).ok().as_deref(),
        Some(&second_bytes[..])
    );
    shell.expect_no_target(
        &format!("Undo add “{first}”"),
        "only the latest addition shows",
    );
    assert_eq!(
        frame,
        shell.expect_unclipped("Note text"),
        "image results keep the note frame still"
    );
    shell.capture("session-note-image__01-pasted__1200x800");
    shell.click("Earlier additions (1)");
    let earlier = shell.expect_unclipped(&format!("Undo add “{first}”"));
    shell.expect_unclipped(&format!("Undo add “{second}”"));
    let latest = shell
        .text_bounds(|line| line.starts_with("Saved") && line.contains(&second))
        .expect("the latest image result starts just below the previous Undo");
    assert!(
        latest.top() >= earlier.bottom() && latest.top() - earlier.bottom() <= crate::gui::theme::L
    );
    // Undo of A takes back A's embed and A's file; B's stay.
    shell.click(&format!("Undo add “{first}”"));
    assert_eq!(
        note_words(&mut shell),
        format!("Map:\n![[{second_target}]]")
    );
    assert!(!folder.join(&first).exists(), "A's file went");
    assert!(folder.join(&second).exists(), "B's file stays");
    shell.expect_index();
    assert!(!found(&mut shell, &first_target), "the index let A go");
    assert!(found(&mut shell, &second_target), "the index keeps B");
    // Another program put a byte-order mark before B's bytes: its Undo refuses and keeps the
    // file and the embed.
    let edited = [&b"\xef\xbb\xbf"[..], &second_bytes[..]].concat();
    #[allow(
        clippy::disallowed_methods,
        reason = "a test's outside change to the campaign"
    )]
    std::fs::write(folder.join(&second), &edited).expect("an outside edit");
    shell.click(&format!("Undo add “{second}”"));
    assert_eq!(
        note_words(&mut shell),
        format!("Map:\n![[{second_target}]]"),
        "a byte-order mark keeps B's embed"
    );
    assert_eq!(
        std::fs::read(folder.join(&second)).ok().as_deref(),
        Some(&edited[..]),
        "a byte-order mark keeps B's file"
    );
    assert!(says(
        &mut shell,
        &format!("“{second}” changed or moved since Splat saved it, so it stays.")
    ));
    // Text Undo removes both embeds. The copies must stay available to Redo.
    let images = tempfile::tempdir().unwrap();
    let paths = ["Ford.webp", "Gate.webp"].map(|name| images.path().join(name));
    for path in &paths {
        std::fs::write(path, first_bytes).unwrap();
    }
    shell.click("Note text");
    shell.press("ctrl-end");
    shell.update(move |_, _, cx| {
        cx.write_to_clipboard(
            gpui::ClipboardEntry::ExternalPaths(gpui::ExternalPaths(paths.into())).into(),
        )
    });
    shell.press("ctrl-v");
    let pasted = note_words(&mut shell);
    shell.press("ctrl-z");
    shell.expect_unclipped("Show files");
    let check = || {
        for name in ["Ford.webp", "Gate.webp"] {
            assert_eq!(std::fs::read(folder.join(name)).unwrap(), first_bytes);
        }
    };
    check();
    shell.press("ctrl-shift-z");
    assert_eq!(note_words(&mut shell), pasted);
    check();
}

/// The drawn width of a Reader line's first words, in its faces: Prose, and the icon font for a
/// warning icon at their start.
fn drawn_width(window: &mut gpui::Window, words: &str) -> gpui::Pixels {
    use crate::gui::theme::Type;
    let icon = crate::gui::icons::WARN;
    let run = |len: usize, family: &'static str| gpui::TextRun {
        len,
        font: crate::gui::theme::font(
            family,
            if family == crate::gui::icons::FAMILY {
                gpui::FontWeight::NORMAL
            } else {
                Type::Prose.weight()
            },
            gpui::FontStyle::Normal,
        ),
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let runs = match words.strip_prefix(icon) {
        Some(rest) => vec![
            run(icon.len(), crate::gui::icons::FAMILY),
            run(rest.len(), Type::Prose.family_name()),
        ],
        None => vec![run(words.len(), Type::Prose.family_name())],
    };
    window
        .text_system()
        .shape_line(words.to_owned().into(), Type::Prose.size_px(), &runs, None)
        .width
}

/// Captures of the session note at `size` (as `1200x800`) with a paragraph, a heading,
/// list items, a code block and a table open.
fn capture_note_blocks(shell: &mut Shell, size: &str) {
    let words = note_words(shell).replace(
        "## What happened\n",
        "## What happened\n\nThe party crossed the ford at dusk and met a ferryman who asked for **three silver** and a song.\n\n> The ferryman counted the coins twice\n> and sang of the old road:\n>\n> 1. Three carts\n> 2. Two riders\n>    1. One on a grey horse\n>\n> ```\n> Toll: 2 sp\n> ```\n\n- [ ] Pay the toll\n- [x] Water the horses\n\n| Name | HP |\n| --- | --- |\n| Wolf | 11 |\n",
    );
    set_note(shell, &words);
    shell.press("ctrl-s");
    let note = note_handle(shell);
    for (name, text) in [
        ("02-paragraph-open", "crossed the ford"),
        ("03-heading-open", "What happened"),
        ("04-list-item-open", "Pay the toll"),
        ("06-quoted-item-open", "Two riders"),
        ("07-code-open", "Toll: 2 sp"),
        ("05-table-open", "| Wolf"),
    ] {
        let at = words
            .find(text)
            .unwrap_or_else(|| panic!("missing {text:?} for {name}"));
        shell.in_window(|window, cx| {
            note.set_caret(at, window, cx);
            note.focus(window, cx);
        });
        assert!(
            shell.in_window(|window, cx| note.focused(window, cx) && note.caret(cx) == at),
            "{name} needs the keyboard at {text:?}"
        );
        if name == "03-heading-open" {
            shell.expect_unclipped("Section: What happened");
        }
        shell.capture(&format!("session-note-write__{name}__{size}"));
    }
}

/// The words painted in the last frame, inside their clip (`Shell::texts`).
fn painted(shell: &mut Shell, words: &str) -> bool {
    shell
        .texts()
        .iter()
        .any(|(text, at)| text == words && at.size.height > px(0.0))
}

/// One editor with an active heading, Find and a spelling menu in a table.
#[test]
fn editor_find_and_cell_menu_layout() {
    let views = crate::gui::harness::layout(
        "editor-find-and-fold",
        Seed::Campaign,
        |shell| {
            new_session_on_page(shell, "The river crossing");
            set_note(
                shell,
                &long_note("## What happened\n\n## Camp\n\nAt dusk.\n\n## Next"),
            );
            shell.click("Note text");
            shell.press("ctrl-home ctrl-f");
            let close = shell.expect_unclipped("Close find");
            assert!(shell.expect_unclipped("Replace").right() <= close.left());
            shell.click("Replace");
            let expanded = shell.expect_unclipped("Close find");
            assert!(
                close.contains(&expanded.center()) && expanded.contains(&close.center()),
                "Close moved when Replace opened: {close:?} {expanded:?}"
            );
        },
        |shell| {
            shell.expect_unclipped("Section: What happened");
            shell.expect_unclipped("Replace with");
            shell.expect_unclipped("Replace all");
            let width = shell.expect_unclipped("Close find").right()
                - shell.expect_unclipped("Find").left();
            assert!(
                width <= crate::gui::theme::LIST_MEASURE,
                "Find controls too far apart: {width:?}"
            );
            let visible = shell
                .visible_words()
                .filter(|text| text.starts_with("Lantern line"))
                .count();
            let size = shell.size();
            let dims = format!("{}x{}", f32::from(size.width), f32::from(size.height));
            shell.type_text("Lantern");
            shell.expect_unclipped("Find options");
            shell.click("Find options");
            for option in ["Match case", "Whole word", "Edit match"] {
                shell.expect_unclipped(option);
            }
            shell.capture(&format!("editor-find-and-fold__options__{dims}"));
            shell.click("Whole word");
            shell.click("Previous match");
            assert!(shell.shows_text("40 of 40"), "the last Lantern is selected");
            shell.click("Find options");
            shell.capture(&format!("editor-find-and-fold__last__{dims}"));
            let menu = crate::gui::kit::probe::layout::menu_bounds().expect("Find options");
            let editor = note_handle(shell);
            let scroll = shell.inspect(|cx| editor.scroll(cx).bounds());
            assert!(
                menu.right() <= scroll.right() - crate::gui::theme::SCROLL_BAR_WIDTH,
                "Find options cross the scroll lane at the last match: {menu:?} in {scroll:?}"
            );
            shell.press("escape escape");
            shell.click("Note text");
            shell.press("ctrl-home ctrl-shift-[");
            let active = shell.expect_unclipped("Section: What happened");
            let next = shell.expect_unclipped("Section: Camp");
            let title = shell
                .text_bounds(|text| text == "Camp")
                .expect("Camp heading");
            assert!(
                active.left() == next.left() && next.right() <= title.left(),
                "fold controls line up before the titles: {active:?} {next:?} {title:?}"
            );
            let empty = shell
                .text_bounds(|text| text == "Next")
                .expect("empty section");
            assert_eq!(
                empty.left(),
                title.left(),
                "empty and foldable headings line up"
            );
            assert!(!painted(shell, "The ferryman waits by the reeds."));
            shell.capture(&format!("editor-find-and-fold__closed__{dims}"));
            set_note(shell, "At dusk.\n\n| Watch |\n| --- |\n| brdge |");
            let cell = shell
                .text_bounds(|s| s == "brdge")
                .expect("spelling in a cell");
            shell.click_at(cell.center());
            shell.press("shift-f10");
            shell.expect_unclipped("bridge");
            let clipboard_first = |shell: &mut Shell| {
                shell.expect_unclipped("Cut").top()
                    < shell.expect_unclipped("Insert row above").top()
            };
            assert!(
                clipboard_first(shell),
                "clipboard before table actions after suggestions"
            );
            shell.expect_unclipped("Cut");
            shell.expect_unclipped("Paste");
            shell.capture(&format!("editor-find-and-fold__cell-menu__{dims}"));
            shell.press("end");
            shell.expect_unclipped("Edit table as source");
            shell.expect_unclipped("Paste");
            shell.expect_unclipped("Select all");
            // Correct the same cell with the first suggestion and reopen the menu.
            shell.press("escape shift-f10 enter shift-f10");
            assert!(
                note_words(shell).contains("| bridge |"),
                "the suggestion fixes the cell"
            );
            assert!(
                clipboard_first(shell),
                "clipboard before table actions for a known word"
            );
            shell.capture(&format!("editor-find-and-fold__correct__{dims}"));
            shell.press("end escape");
            set_note(shell, "At dusk.\n\n");
            shell.click("Note text");
            shell.press("ctrl-end");
            shell.type_text("/");
            assert!(shell.shows_text("3 × 3 · Set size with /4x3"));
            shell.capture(&format!("editor-find-and-fold__commands__{dims}"));
            visible
        },
    );
    assert!(views.minimum < views.narrow);
    assert!(views.compact < views.desktop && views.desktop < views.tall);
    assert_eq!(views.tall, views.full_4k);
}

/// Ctrl+F in the session note, in Write and in Read: the bar marks every match ignoring case,
/// counts them, Enter and Shift+Enter go through them and bring each into view, and Escape
/// closes it and gives the keyboard back to the note. The bar keeps its words for the next open.
#[test]
fn find_in_the_note() {
    let mut shell = Shell::sized("session-find", Seed::Campaign, 960.0, 1080.0);
    shell.click("Session");
    // An earlier session, whose What happened the note embeds below.
    new_session(&mut shell, "The Ferry Road");
    let earlier = note_words(&mut shell).replacen(
        "## What happened\n",
        "## What happened\n\nThe ferry waits at dawn.\n",
        1,
    );
    set_note(&mut shell, &earlier);
    shell.update_app(|app| app.sessions.flush());
    new_session(&mut shell, TITLE);
    let words = note_words(&mut shell);
    set_note(
        &mut shell,
        &long_note(&words)
            .replace("Lantern line 7 ", "LANTERN line 7 ")
            .replace("Gulls circle the mast.", "Gulls **circle** the mast."),
    );
    shell.press("ctrl-s");
    if !shell.has_target("Note text") {
        shell.click("Hide left panel");
    }
    shell.click("Note text");
    let note = note_handle(&mut shell);
    // The note's outline, beside its state: its word count, and its headings, a choice
    // putting the caret on one.
    let shown = note_words(&mut shell);
    let count = splat_content_ui::note_draft::body::word_count(&shown);
    assert!(count > 300, "{count}");
    // A closed Outline makes none of its items, however often the page is drawn.
    crate::gui::kit::menu::ITEMS_MADE.set(0);
    shell.update(|_, _, cx| cx.refresh_windows());
    assert_eq!(
        crate::gui::kit::menu::ITEMS_MADE.get(),
        0,
        "a closed menu makes no items"
    );
    shell.click("Sections");
    assert!(
        crate::gui::kit::menu::ITEMS_MADE.get() > 0,
        "the open menu makes its items"
    );
    // The menu's heading is the count (`session-outline__01-open`), read once per revision.
    let counted = splat_content_ui::note_draft::body::words_counted();
    assert_eq!(
        shell.read_app(|app| app.sessions.gv_note_outline().map(|(_, words)| words)),
        Some(count)
    );
    shell.update(|_, _, cx| cx.refresh_windows());
    assert_eq!(
        splat_content_ui::note_draft::body::words_counted(),
        counted,
        "frames that change nothing count no words"
    );
    shell.expect_bounds("Recap of last time", "the menu lists the headings");
    shell.capture("session-outline__01-open__960x1080");
    shell.click("What happened");
    let heading = shown.find("What happened").expect("the heading");
    let outlined = note.clone();
    assert_eq!(
        shell.inspect(|cx| outlined.read(cx).caret()),
        heading,
        "the outline puts the caret on the heading"
    );
    // Ctrl+Shift+[ on the heading folds its section: its lines go from the page.
    shell.press("ctrl-shift-[");
    assert!(
        !painted(&mut shell, "Lantern line 1 of the night watch."),
        "the section is folded"
    );
    shell.capture("session-fold__01-folded__960x1080");
    shell.expect_unclipped("Section: What happened");
    shell.expect_no_target("Find", "the bar is closed");
    shell.press("ctrl-f");
    shell.expect_bounds("Find", "Ctrl+F in the note opens its bar");
    shell.type_text("lantern");
    assert!(
        painted(&mut shell, "Lantern line 1 of the night watch."),
        "the find opens the fold that holds its words"
    );
    assert!(
        painted(&mut shell, "1 of 40"),
        "the count: {:?}",
        shell.texts()
    );
    let marks = crate::gui::kit::markdown::FOUND.with(|marks| marks.take());
    assert!(
        marks.iter().filter(|(_, current)| *current).count() >= 1
            && marks.iter().filter(|(_, current)| !*current).count() >= 1,
        "the matches in view are marked, the current one apart: {marks:?}"
    );
    shell.press("enter");
    assert!(
        painted(&mut shell, "2 of 40"),
        "Enter goes to the next match"
    );
    assert!(
        !painted(&mut shell, "Lantern line 40 of the night watch."),
        "the last line starts below the view"
    );
    shell.press("shift-enter shift-enter");
    assert!(
        painted(&mut shell, "40 of 40"),
        "Shift+Enter goes back and wraps"
    );
    assert!(
        painted(&mut shell, "Lantern line 40 of the night watch."),
        "the current match comes into view"
    );
    shell.capture("session-find__01-write__960x1080");
    crate::gui::kit::markdown::FOUND.with(|marks| marks.take());
    shell.press("escape");
    shell.expect_no_target("Find", "Escape closes the bar");
    assert!(
        {
            let note = note.clone();
            shell.update(move |_, window, cx| note.focused(window, cx))
        },
        "the keyboard is back in the note"
    );
    assert!(
        crate::gui::kit::markdown::FOUND
            .with(|marks| marks.take())
            .is_empty(),
        "no mark stays after the bar closes"
    );
    // Folds at two depths, a heading with no words under it, and a phrase across a mark.
    // Ctrl+Shift+[ on `Bare` (no words under it) folds nothing and moves no caret; on `Gulls`
    // it folds `On deck`, and on the `What happened` heading that section, around it. The find
    // reads the whole note as shown (`circle the` across `**circle** the`), counts the match
    // in the hidden words, and opens both folds.
    // Clear the remembered search before folding: "lantern" itself opens both.
    shell.press("ctrl-f ctrl-a backspace escape");
    let unfolded = note_words(&mut shell);
    let decked = unfolded.replace(
        "Gulls **circle** the mast.",
        "### Bare\n\n### On deck\n\nGulls **circle** the mast.",
    );
    set_note(&mut shell, &decked);
    let caret_at = |shell: &mut Shell, at: usize| {
        let placed = note.clone();
        shell.update(move |_, window, cx| placed.set_caret(at, window, cx));
    };
    let caret = |shell: &mut Shell| {
        let note = note.clone();
        shell.inspect(|cx| note.read(cx).caret())
    };
    let bare = decked.find("### Bare").unwrap() + 4;
    caret_at(&mut shell, bare);
    shell.press("ctrl-shift-[");
    assert_eq!(
        caret(&mut shell),
        bare,
        "a heading with no words folds nothing"
    );
    assert!(
        painted(&mut shell, "Gulls circle the mast."),
        "{:?}",
        shell.texts()
    );
    caret_at(&mut shell, decked.find("Gulls").unwrap());
    shell.press("ctrl-shift-[");
    let deck = decked.find("### On deck").unwrap() + "### On deck".len();
    assert_eq!(
        caret(&mut shell),
        deck,
        "the caret goes to the folded heading's end"
    );
    caret_at(&mut shell, heading);
    shell.press("ctrl-shift-[");
    assert_eq!(caret(&mut shell), heading, "a caret on the heading stays");
    assert!(
        !painted(&mut shell, "Lantern line 1 of the night watch."),
        "What happened is folded"
    );
    // Paste the whole phrase so a shorter match cannot open the folds first.
    let paste_query = |shell: &mut Shell, query: &str| {
        shell.update(|_, _, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(query.to_owned()));
        });
        shell.press("ctrl-v");
        assert!(painted(shell, "1 of 1"), "{query}: {:?}", shell.texts());
    };
    shell.press("ctrl-f");
    let owner = shell.inspect(|cx| note.folds(cx));
    owner.read(|folds| {
        assert!(folds.is_folded(decked.find("## What happened").unwrap()));
        assert!(folds.is_folded(decked.find("### On deck").unwrap()));
    });
    paste_query(&mut shell, "circle the");
    assert_eq!(
        caret(&mut shell),
        heading,
        "Find leaves the caret on the outer heading"
    );
    assert!(
        painted(&mut shell, "Lantern line 1 of the night watch.")
            && painted(&mut shell, "Gulls circle the mast."),
        "the find opens both folds: {:?}",
        shell.texts()
    );
    // A single match far below the fold must scroll into view on the search itself.
    shell.press("ctrl-a backspace escape");
    assert!(
        !painted(&mut shell, "Gulls circle the mast."),
        "Escape restores nested folds"
    );
    caret_at(&mut shell, heading);
    shell.press("ctrl-f");
    assert!(!painted(&mut shell, "The ferryman waits by the reeds."));
    let last = "Lantern line 40 of the night watch.";
    paste_query(&mut shell, last);
    assert!(
        painted(&mut shell, last),
        "the match scrolls into view as its fold opens"
    );
    shell.press("ctrl-enter");
    shell.expect_no_target("Find", "editing the match closes Find");
    assert_eq!(caret(&mut shell), decked.find(last).unwrap());
    shell.type_text("New ");
    assert_eq!(
        note_words(&mut shell),
        decked.replace(last, &format!("New {last}"))
    );
    shell.press("ctrl-z ctrl-f");
    // The bar keeps its words for the next open: `lantern` again.
    shell.press("ctrl-a");
    shell.type_text("lantern");
    shell.press("escape");
    set_note(&mut shell, &unfolded);
    // Ctrl+H in Write: the bar opens with its replace row. Enter in the row replaces the
    // current match, Ctrl+Alt+Enter every match, each through the note's edit path: each is one
    // Ctrl+Z in the note, which puts back the exact words.
    let original = note_words(&mut shell);
    shell.press("ctrl-h");
    shell.type_in("Replace with", "Lamp");
    shell.click("id:last-time-link");
    shell.press("alt-left");
    shell.capture("session-find__return__960x1080");
    shell.click("Replace with");
    shell.press("ctrl-a ctrl-c");
    assert_eq!(
        shell.clipboard_text().as_deref(),
        Some("Lamp"),
        "Back restores the replacement words"
    );
    assert_eq!(
        note_words(&mut shell),
        original,
        "Back never submits Replace"
    );
    shell.press("enter");
    assert_eq!(
        note_words(&mut shell).matches("Lamp line").count(),
        1,
        "Enter replaces the current match"
    );
    assert!(painted(&mut shell, "Replaced 1"), "{:?}", shell.texts());
    shell.capture("session-find__03-replace__960x1080");
    shell.press("ctrl-alt-enter");
    let all = note_words(&mut shell);
    assert!(
        !all.to_lowercase().contains("lantern") && all.contains("Lamp line 7 "),
        "Replace all replaces every match: {all}"
    );
    assert!(painted(&mut shell, "Replaced 39"), "{:?}", shell.texts());
    shell.press("ctrl-alt-enter");
    assert!(
        painted(&mut shell, "No matches"),
        "Replace all after the final match must clear its result"
    );
    assert_eq!(note_words(&mut shell), all);
    shell.press("escape ctrl-z");
    assert_eq!(
        note_words(&mut shell).matches("Lamp line").count(),
        1,
        "one Ctrl+Z takes back Replace all"
    );
    shell.press("ctrl-z");
    assert_eq!(
        note_words(&mut shell),
        original,
        "and one more the first replace"
    );
    // A replace is made from the matches drawn, on the words they were drawn on: a second
    // Enter before the next frame is refused whole, as is Replace all after a typed letter.
    let find = shell.update(|root, _, cx| page_note_handle(root).search(cx));
    shell.press("ctrl-h");
    shell.replace_in("Replace with", "Lanterns");
    let twice = find.clone();
    shell.in_window(move |window, cx| {
        twice.replace_one(window, cx);
        twice.replace_one(window, cx);
    });
    let replaced = note_words(&mut shell);
    assert!(
        replaced.matches("Lanterns").count() == 1 && !replaced.contains("Lanternss"),
        "the second Enter replaces nothing: {replaced}"
    );
    assert!(
        painted(&mut shell, "Not replaced: the note changed"),
        "{:?}",
        shell.texts()
    );
    shell.press("escape ctrl-z");
    assert_eq!(note_words(&mut shell), original, "one Ctrl+Z takes it back");
    let at = original.find("Lantern line 3 ").expect("line 3");
    let placed = note.clone();
    shell.update(move |_, window, cx| placed.set_caret(at, window, cx));
    shell.press("ctrl-h");
    shell.replace_in("Replace with", "Lanterns");
    let (typing, all) = (note.clone(), find.clone());
    // The letter's effects end before the next key, as two events do; no frame comes between.
    shell.in_window(move |window, cx| {
        typing.commit("Q", window, cx);
        window.defer(cx, move |window, cx| all.replace_all(window, cx));
    });
    let typed = note_words(&mut shell);
    assert!(
        typed.contains("QLantern line 3 ") && !typed.contains("Lanterns"),
        "Replace all after a typed letter replaces nothing: {typed}"
    );
    assert!(
        painted(&mut shell, "Not replaced: the note changed"),
        "{:?}",
        shell.texts()
    );
    shell.press("escape ctrl-z");
    assert_eq!(
        note_words(&mut shell),
        original,
        "one Ctrl+Z takes the letter back"
    );
    // Find uses the open paragraph's visible words, even across a bold mark.
    // The highlight spans exactly those words. Replace leaves the mark intact.
    let circle = original.find("circle** the").unwrap();
    caret_at(&mut shell, circle + 1);
    shell.press("ctrl-h ctrl-a");
    shell.type_text("circle the");
    assert!(painted(&mut shell, "1 of 1"), "{:?}", shell.texts());
    crate::gui::kit::markdown::FOUND.with(|marks| marks.take());
    shell.settle();
    let marks = crate::gui::kit::markdown::FOUND.with(|marks| marks.take());
    let (start, end) = shell.inspect(|cx| {
        (
            note.bounds_at(circle, cx).unwrap(),
            note.bounds_at(circle + "circle** the".len(), cx).unwrap(),
        )
    });
    assert!(
        marks.iter().any(|(at, current)| *current
            && at.top() == start.top()
            && at.left() == start.left()
            && at.right() == end.left()),
        "highlight between {start:?} and {end:?}: {marks:?}"
    );
    shell.replace_in("Replace with", "surround");
    shell.press("enter");
    assert!(painted(&mut shell, "Not replaced: it crosses formatting"));
    assert_eq!(note_words(&mut shell), original);
    shell.press("escape");
    // A preview splits the host's matches into two parts. Replace all changes
    // both together and leaves the preview and the link destinations alone.
    let last = shell
        .read_app(|app| {
            app.sessions
                .gv_notes()
                .iter()
                .find(|note| note.title == "The Ferry Road")
                .map(crate::sessions::Note::link)
        })
        .expect("the earlier session");
    let host = |word: &str| {
        original.replacen(
            "Gulls **circle** the mast.",
            &format!(
                "**{word}** [{word}](dawn-secret) [[Gate]]\n\n![[{last}#What happened]]\n\n\
                 [[Gate]]\n\n| Signal | Post |\n| --- | --- |\n| [{word}](dawn-hidden) | North |\n\n\
                 [unused]: extra"
            ),
            1,
        )
    };
    let mixed = "Ash ash flash Ashford. [[Ash]] [Ash](Ash)";
    set_note(&mut shell, mixed);
    caret_at(&mut shell, 0);
    shell.press("ctrl-h ctrl-a");
    shell.type_text("Ash");
    shell.replace_in("Replace with", "Rowan");
    shell.choose_menu("Find options", "Match case");
    assert!(painted(&mut shell, "1 of 4"), "{:?}", shell.texts());
    shell.choose_menu("Find options", "Whole word");
    assert!(painted(&mut shell, "1 of 3"), "{:?}", shell.texts());
    shell.click("Replace all");
    assert_eq!(
        note_words(&mut shell),
        "Rowan ash flash Ashford. [[Ash]] [Rowan](Ash)"
    );
    shell.press("escape ctrl-z");
    assert_eq!(note_words(&mut shell), mixed);
    let dawn = host("dawn");
    set_note(&mut shell, &dawn);
    caret_at(&mut shell, dawn.find("dawn").unwrap() + 1);
    // A bare wiki link uses its label as its destination, in both the open
    // paragraph and the one drawn below the preview.
    shell.press("ctrl-h ctrl-a");
    shell.type_text("gate");
    assert!(painted(&mut shell, "1 of 2"), "{:?}", shell.texts());
    shell.replace_in("Replace with", "Door");
    shell.press("enter");
    assert!(painted(
        &mut shell,
        "Link target skipped. Edit it in Source."
    ));
    assert_eq!(note_words(&mut shell), dawn);
    shell.press("ctrl-alt-enter");
    assert_eq!(note_words(&mut shell), dawn);
    assert!(painted(
        &mut shell,
        "Replaced 0. Skipped 2 link targets. Edit in Source."
    ));
    shell.press("ctrl-h ctrl-a");
    shell.type_text("dawn");
    assert!(painted(&mut shell, "1 of 4"), "{:?}", shell.texts());
    shell.press("enter enter");
    assert!(painted(&mut shell, "3 of 4"), "{:?}", shell.texts());
    shell.replace_in("Replace with", "sunrise");
    shell.press("enter");
    assert!(painted(&mut shell, "This match is read only."));
    assert_eq!(note_words(&mut shell), dawn);
    shell.press("ctrl-alt-enter");
    assert_eq!(note_words(&mut shell), host("sunrise"));
    assert!(
        painted(&mut shell, "Replaced 3. 1 read only."),
        "{:?}",
        shell.texts()
    );
    assert!(
        shell.inspect(|cx| note.model(cx, |model| model.active_cell().is_some())),
        "Replace all leaves the table formatted"
    );
    shell.press("ctrl-alt-enter");
    assert_eq!(
        note_words(&mut shell),
        host("sunrise"),
        "a second Replace all must not enter the table link's destination"
    );
    shell.press("escape ctrl-z");
    assert_eq!(note_words(&mut shell), dawn, "one Undo restores both parts");
    shell.press("ctrl-shift-z ctrl-h ctrl-alt-enter");
    assert!(
        shell.inspect(|cx| note.model(cx, |model| model.active_cell().is_some())),
        "Redo leaves the table formatted"
    );
    assert_eq!(
        note_words(&mut shell),
        host("sunrise"),
        "Redo must keep the table link's destination out of Replace all"
    );
    shell.press("escape ctrl-z");
    assert_eq!(note_words(&mut shell), dawn);
    // Catch a jump that a second frame would hide, including inside a table.
    let toggle_still = |shell: &mut Shell| {
        let top = |shell: &mut Shell| shell.inspect(|cx| note.caret_bounds(cx).unwrap().top());
        shell.update_unsettled(|root, window, cx| {
            super::note::toggle_note_source(root, super::NoteView::Page, window, cx);
            cx.refresh_windows();
        });
        let first = top(shell);
        shell.asked_frames();
        shell.settle();
        let settled = top(shell);
        assert!(
            (first - settled).abs() < px(1.0),
            "source={}: caret jumped from {first:?} to {settled:?}",
            shell.inspect(|cx| note.is_source(cx))
        );
    };
    // Opening the linked table cell keeps its destination hidden from Find.
    let cell = shell.text_bounds(|text| text == "dawn").expect("the cell");
    shell.click_at(cell.center());
    assert!(shell.inspect(|cx| note.model(cx, |model| model.active_cell().is_some())));
    toggle_still(&mut shell);
    toggle_still(&mut shell);
    assert!(shell.inspect(|cx| note.model(cx, |model| model.active_cell().is_some())));
    shell.press("ctrl-f");
    assert!(painted(&mut shell, "1 of 4"), "{:?}", shell.texts());
    shell.press("escape ctrl-h");
    shell.replace_in("Replace with", "dawn|mist");
    shell.press("ctrl-alt-enter");
    assert_eq!(
        note_words(&mut shell),
        dawn.replacen("**dawn** [dawn]", "**dawn|mist** [dawn|mist]", 1),
        "protect cell boundaries"
    );
    assert!(painted(
        &mut shell,
        "Replaced 2. Skipped 1 to keep the table intact. 1 read only."
    ));
    shell.press("escape ctrl-z");
    assert_eq!(note_words(&mut shell), dawn);
    // Selecting the whole table shows its Markdown in Formatted. Each
    // protected match still has its own reason, even in the same row.
    let table = "| Name | Address |\n| --- | --- |\n| Jon | <https://Jon.example> |";
    set_note(&mut shell, table);
    caret_at(&mut shell, table.find("Jon").unwrap());
    shell.press("ctrl-a ctrl-h ctrl-a");
    shell.type_text("Jon");
    assert!(painted(&mut shell, "1 of 2"), "{:?}", shell.texts());
    shell.replace_in("Replace with", "Jon|Mist");
    shell.press("ctrl-alt-enter");
    assert_eq!(note_words(&mut shell), table);
    assert!(painted(
        &mut shell,
        "Replaced 0. Skipped 1 link target. Edit in Source. Skipped 1 to keep the table intact."
    ));
    shell.press("escape");
    let repeated = original.replacen("**circle**", "**circle** circle and circle", 1);
    set_note(&mut shell, &repeated);
    shell.press("ctrl-h ctrl-a");
    shell.type_text("circle");
    shell.replace_in("Replace with", "*");
    shell.press("enter");
    assert_eq!(
        note_words(&mut shell),
        repeated,
        "keep the bold marks intact"
    );
    shell.press("escape ctrl-h");
    shell.click("Replace with");
    shell.press("ctrl-a backspace enter");
    assert_eq!(
        note_words(&mut shell),
        repeated.replacen("**circle**", "", 1),
        "remove whole spans"
    );
    shell.press("enter");
    assert_eq!(
        note_words(&mut shell),
        repeated.replacen("**circle** circle", " ", 1),
        "continue at the actual deletion"
    );
    let first_two = note_words(&mut shell);
    shell.press("enter");
    let after_last_deletion = note_words(&mut shell);
    assert_eq!(after_last_deletion, first_two.replacen("circle", "", 1));
    assert!(painted(&mut shell, "Replaced 1"));
    shell.press("enter");
    assert!(
        painted(&mut shell, "No matches") && !painted(&mut shell, "Replaced 1"),
        "Enter after the final match must clear its result"
    );
    assert_eq!(note_words(&mut shell), after_last_deletion);
    shell.press("escape ctrl-z");
    assert_eq!(note_words(&mut shell), first_two);
    shell.press("ctrl-z ctrl-z");
    assert_eq!(note_words(&mut shell), repeated);
    set_note(&mut shell, &original);
    shell.press("ctrl-f ctrl-a");
    shell.type_text("lantern");
    shell.press("escape");
    // Ctrl+E changes how the whole note is shown. It leaves the selection, its direction
    // and the draft intact even when the DM scrolls away from the caret.
    let line_12 = "Lantern line 12 of the night watch.";
    let at = original.find(line_12).expect("line 12");
    // Leave room for the line after the selection in both presentations.
    caret_at(&mut shell, original.find("Lantern line 20 ").unwrap());
    let placed = note.clone();
    shell.update(move |_, window, cx| {
        placed.select_with_direction(at..at + "Lantern".len(), true, window, cx);
    });
    let check = |shell: &mut Shell, source| {
        let read = shell.inspect(|cx| note.read(cx));
        assert_eq!(shell.inspect(|cx| note.is_source(cx)), source);
        assert_eq!(read.selection, at..at + "Lantern".len());
        assert!(read.reversed, "the caret stays at the start");
        assert_eq!(note_words(shell), original);
    };
    let caret_top = |shell: &mut Shell| shell.inspect(|cx| note.bounds_at(at, cx).unwrap().top());
    let selected_top = caret_top(&mut shell);
    assert!(painted(&mut shell, "Lantern line 13 of the night watch."));
    for source in [true, false] {
        toggle_still(&mut shell);
        check(&mut shell, source);
    }
    shell.press("ctrl-e");
    check(&mut shell, true);
    shell.expect_unclipped("Formatted");
    assert!((caret_top(&mut shell) - selected_top).abs() < px(1.0));
    assert!(painted(&mut shell, "Lantern line 13 of the night watch."));
    shell.press("ctrl-e");
    check(&mut shell, false);
    shell.expect_unclipped("Source");
    assert!((caret_top(&mut shell) - selected_top).abs() < px(1.0));
    assert!(painted(&mut shell, "Lantern line 13 of the night watch."));
    shell.press("ctrl-e");
    let area = shell.expect_bounds("Note text", "the editor");
    let first_line = |shell: &mut Shell| {
        shell
            .texts()
            .into_iter()
            .filter(|(text, bounds)| text.starts_with("Lantern line") && bounds.top() >= area.top())
            .min_by(|a, b| f32::from(a.1.top()).total_cmp(&f32::from(b.1.top())))
            .map(|(text, _)| text)
            .expect("a line in view")
    };
    let before = first_line(&mut shell);
    shell.scroll(
        area.center(),
        gpui::ScrollDelta::Pixels(gpui::point(px(0.0), -area.size.height)),
        gpui::Modifiers::default(),
    );
    shell.settle();
    assert_ne!(first_line(&mut shell), before, "the note scrolled on");
    assert!(caret_top(&mut shell) < area.top());
    shell.press("ctrl-e");
    check(&mut shell, false);
    assert!(
        caret_top(&mut shell) < area.top(),
        "the note stayed scrolled"
    );
    // A press in the text, then Ctrl+F. The bar opens with its words.
    let ferryman = note_words(&mut shell)
        .find("The ferryman waits")
        .expect("the line");
    let placed = note.clone();
    shell.update(move |_, window, cx| placed.set_caret(ferryman.saturating_sub(1), window, cx));
    let line = shell
        .text_bounds(|text| text == "The ferryman waits by the reeds.")
        .map(|at| at.center())
        .expect("the Read view's words");
    shell.click_at(line);
    shell.press("ctrl-f");
    shell.expect_bounds("Find", "Ctrl+F in Read opens the bar");
    assert!(
        painted(&mut shell, "1 of 40"),
        "the bar keeps its words: {:?}",
        shell.texts()
    );
    shell.press("shift-enter");
    assert!(
        painted(&mut shell, "Lantern line 40 of the night watch."),
        "the current match comes into Read's view"
    );
    shell.capture("session-find__02-read__960x1080");
    // Read finds the words it shows: a phrase across a bold mark is found.
    shell.press("ctrl-a");
    shell.type_text("gulls circle the");
    assert!(
        painted(&mut shell, "1 of 1"),
        "a phrase across a mark is found: {:?}",
        shell.texts()
    );
    // Its mark is drawn over those words, in a frame after the typing: inside their
    // paragraph, narrower than it.
    crate::gui::kit::markdown::FOUND.with(|marks| marks.take());
    shell.settle();
    let gulls = shell
        .text_bounds(|text| text == "Gulls circle the mast.")
        .expect("the bold line");
    let marks = crate::gui::kit::markdown::FOUND.with(|marks| marks.take());
    let current: Vec<_> = marks
        .iter()
        .filter(|(_, current)| *current)
        .map(|(bounds, _)| *bounds)
        .collect();
    assert!(
        !current.is_empty()
            && current.iter().all(|mark| {
                mark.left() >= gulls.left() - px(1.0)
                    && mark.right() < gulls.right()
                    && mark.top() >= gulls.top() - px(1.0)
                    && mark.bottom() <= gulls.bottom() + px(1.0)
            }),
        "the mark is on the words: {current:?} in {gulls:?}"
    );
    shell.type_text("nothing like it");
    assert!(painted(&mut shell, "No matches"), "{:?}", shell.texts());
    shell.press("escape");
    shell.expect_no_target("Find", "Escape closes the bar in Read");
    // Both flags apply to the displayed match count and the edits in one Undo.
    let names = "Ash hid in the ash by the washhouse.\n\nAshford.";
    set_note(&mut shell, names);
    caret_at(&mut shell, names.len());
    shell.in_window(|window, cx| note.focus(window, cx));
    shell.press("ctrl-h ctrl-a");
    shell.type_text("Ash");
    assert!(painted(&mut shell, "1 of 4"));
    shell.choose_menu("Find options", "Whole word");
    assert!(painted(&mut shell, "1 of 2"));
    shell.choose_menu("Find options", "Match case");
    assert!(painted(&mut shell, "1 of 1"));
    shell.replace_in("Replace with", "Fen");
    shell.press("ctrl-alt-enter");
    assert_eq!(note_words(&mut shell), names.replacen("Ash", "Fen", 1));
    shell.press("escape ctrl-z");
    assert_eq!(note_words(&mut shell), names);
    shell.press("ctrl-f ctrl-a");
    shell.type_text("Ash");
    assert!(
        painted(&mut shell, "1 of 4"),
        "reopen with the default options"
    );
    shell.press("shift-enter");
    shell.choose_menu("Find options", "Edit match");
    assert_eq!(caret(&mut shell), names.find("Ashford").unwrap());
    for between in [" then ", "\n\n"] {
        let gates = format!("Gate{between}Gate");
        set_note(&mut shell, &gates);
        caret_at(&mut shell, gates.len());
        shell.in_window(|window, cx| note.focus(window, cx));
        shell.press("shift-left shift-left shift-left shift-left ctrl-h");
        assert!(painted(&mut shell, "2 of 2"), "{:?}", shell.texts());
        shell.choose_menu("Find options", "Whole word");
        assert!(painted(&mut shell, "2 of 2"), "keep the selected Gate");
        shell.replace_in("Replace with", "Tower");
        shell.press("enter enter");
        assert!(
            shell.shows_text("1 left. Next starts over."),
            "the earlier Gate needs an explicit wrap: {between:?}"
        );
        assert_eq!(note_words(&mut shell), format!("Gate{between}Tower"));
        shell.press("escape ctrl-z");
        assert_eq!(note_words(&mut shell), gates);
    }
    let marked = "old **north** gate";
    set_note(&mut shell, marked);
    caret_at(&mut shell, 0);
    shell.press("shift-end ctrl-f");
    assert!(painted(&mut shell, "1 of 1"));
    shell.press("ctrl-a ctrl-c");
    assert_eq!(shell.clipboard_text().as_deref(), Some("old north gate"));
    shell.press("escape ctrl-e ctrl-home shift-end ctrl-f ctrl-a ctrl-c");
    assert_eq!(shell.clipboard_text().as_deref(), Some(marked));
    shell.press("escape ctrl-e");
    // Cost, in Read with the bar open. A link near each end of the note keeps a row built at
    // each end (for Tab): a frame that changes nothing visits only the matches of the rows
    // built, so 300 more matches between them add none, and a scroll adds only the rows it
    // shows. Each embedded section reports once a frame: twice the embeds is twice the work.
    let read = |shell: &mut Shell, far: usize, embeds: usize| {
        let far: String = (1..=far)
            .map(|n| format!("Lantern far line {n}.\n\n"))
            .collect();
        let embeds: String = (0..embeds)
            .map(|_| format!("![[{last}#What happened]]\n\nLantern between.\n\n"))
            .collect();
        let note = long_note(&words).replacen(
            "## What happened\n",
            &format!("## What happened\n\nSee [[{last}]] first.\n\n{embeds}"),
            1,
        );
        let note = note.replacen(
            "Lantern line 40 of the night watch.\n\n",
            &format!("Lantern line 40 of the night watch.\n\n{far}See [[{last}]] last.\n\n"),
            1,
        );
        set_note(shell, &note);
        shell.update_app(|app| app.sessions.flush());
    };
    let quiet = |shell: &mut Shell| {
        crate::gui::kit::markdown::VISITED.set(0);
        crate::gui::kit::find::WALKED.set(0);
        shell.update(|_, _, cx| cx.refresh_windows());
        (
            crate::gui::kit::markdown::VISITED.get(),
            crate::gui::kit::find::WALKED.get(),
        )
    };
    read(&mut shell, 0, 0);
    shell.click_at(line);
    shell.press("ctrl-f");
    shell.type_text("lantern");
    assert!(painted(&mut shell, "1 of 40"), "{:?}", shell.texts());
    // Move past all seven prep prompts to measure a full column of matches.
    // Compare the same scroll position when more rows are added at the end.
    let scroll_matches = |shell: &mut Shell| {
        shell.scroll(
            area.center(),
            gpui::ScrollDelta::Pixels(gpui::point(px(0.0), -area.size.height)),
            gpui::Modifiers::default(),
        );
    };
    let show_middle = |shell: &mut Shell| {
        let position = gpui::point(px(0.0), -area.size.height);
        shell.update(|_, _, cx| {
            note.scroll(cx).set_offset(position);
            cx.notify();
        });
        assert_eq!(shell.inspect(|cx| note.scroll(cx).offset()), position);
    };
    show_middle(&mut shell);
    let (visited, _) = quiet(&mut shell);
    assert!(visited > 0, "a quiet frame marks the matches in view");
    let visible = shell
        .texts()
        .iter()
        .filter(|(text, _)| text.starts_with("Lantern line"))
        .count();
    assert!(
        visited <= visible + 1,
        "paint skips the rows built outside the view: {visited} visits for {visible} lines"
    );
    read(&mut shell, 300, 0);
    assert!(painted(&mut shell, "1 of 340"), "{:?}", shell.texts());
    show_middle(&mut shell);
    let (far, _) = quiet(&mut shell);
    assert!(
        far <= visited + 2,
        "matches far off screen are not visited: {far} against {visited}"
    );
    // A full scroll can reach the added "Lantern far line" rows, past
    // every original "Lantern line". Measure the column's movement directly.
    let offset = |shell: &mut Shell| shell.inspect(|cx| note.scroll(cx).offset().y);
    let before = offset(&mut shell);
    crate::gui::kit::markdown::VISITED.set(0);
    // Shell::scroll settles the scroll. Count all its draws, without
    // requesting a further quiet frame.
    scroll_matches(&mut shell);
    let scrolled = crate::gui::kit::markdown::VISITED.get();
    assert!(
        offset(&mut shell) < before,
        "the note scrolled past matches"
    );
    assert!(
        scrolled > 0 && scrolled <= visited * 3,
        "a scroll visits the rows it shows: {scrolled} against {visited}"
    );
    read(&mut shell, 0, 4);
    shell.press("ctrl-a");
    shell.type_text("The ferry waits");
    assert!(
        painted(&mut shell, "1 of 4"),
        "Find reads all four embeds: {:?}",
        shell.texts()
    );
    let (_, four) = quiet(&mut shell);
    read(&mut shell, 0, 8);
    assert!(
        painted(&mut shell, "1 of 8"),
        "Find reads all eight embeds: {:?}",
        shell.texts()
    );
    let (_, eight) = quiet(&mut shell);
    assert!(
        four > 0 && eight <= four * 2 + 4,
        "twice the embeds is twice the find's work: {four}, then {eight}"
    );
    shell.press("escape");
    // The bar is its note's (this session's, in this view): with it open here, another
    // session's note drawn in the page has its own, and nothing found here replaces its words.
    let earlier = shell
        .read(|root| {
            root.app
                .sessions
                .gv_notes()
                .iter()
                .find(|note| note.title == "The Ferry Road")
                .map(|note| note.id)
        })
        .expect("the earlier session");
    shell.click("Note text");
    shell.press("ctrl-h ctrl-a");
    shell.type_text("the");
    shell.expect_bounds("Replace with", "the bar replaces in this note");
    shell.update_app(move |app| app.sessions.gv_choose(earlier));
    shell.update_app(|app| app.sessions.gv_hide_panel());
    let theirs = note_words(&mut shell);
    assert!(theirs.contains("The ferry waits"), "{theirs}");
    assert!(
        shell.bounds("Note text").is_some() && shell.bounds("Find").is_none(),
        "the other note is in Write, with its own bar, closed"
    );
    let theirs_find = shell.update(|root, _, cx| page_note_handle(root).search(cx));
    // Enter in the find field, then in Replace with.
    shell.in_window(move |window, cx| {
        theirs_find.go(true, window);
        theirs_find.replace_one(window, cx);
    });
    assert_eq!(
        note_words(&mut shell),
        theirs,
        "another session's words stay as they are"
    );

    // The same bar in the narrowest Notes panel. Tab follows the displayed actions.
    // In Replace it goes to the second field first, with every button still reachable.
    shell.click("Timeline");
    let minimum = crate::gui::theme::PANEL_MIN_WIDTH;
    shell.update(move |_, _, cx| {
        crate::gui::kit::edge::set_column_width("lookup", Some(f32::from(minimum)), cx);
        cx.notify();
    });
    shell.press("ctrl-j");
    assert_eq!(
        shell.update(|root, window, cx| root.side_width(window, cx)),
        Some(minimum)
    );
    shell.insert_text("A copper pin and a copper **key** ring.");
    let before = note_words(&mut shell);
    assert_eq!(before.matches("copper").count(), 2);
    let keyboard_on = |shell: &mut Shell, name: &str| {
        let control = shell.expect_unclipped(name);
        assert!(
            crate::gui::kit::probe::focused()
                .is_some_and(|(focus, _)| focus.contains(&control.center())),
            "Tab should reach {name}"
        );
    };
    shell.press("ctrl-f");
    for name in [
        "Replace",
        "Find options",
        "Previous match",
        "Next match",
        "Close find",
    ] {
        shell.press("tab");
        keyboard_on(&mut shell, name);
    }
    shell.press("escape ctrl-h");
    shell.type_text("copper");
    shell.press("tab");
    keyboard_on(&mut shell, "Replace with");
    shell.press("shift-tab");
    keyboard_on(&mut shell, "Find");
    let count = shell.expect_unclipped("Find count");
    assert!(count.right() < shell.expect_unclipped("Previous match").left());
    for name in [
        "Replace with",
        "Replace",
        "Replace all",
        "Find options",
        "Previous match",
        "Next match",
        "Close find",
    ] {
        shell.press("tab");
        keyboard_on(&mut shell, name);
    }
    shell.press("escape");
    for replacement in ["silver", ""] {
        shell.press("ctrl-h ctrl-a");
        shell.type_text("copper");
        shell.press("tab");
        shell.type_text("silver");
        if replacement.is_empty() {
            shell.press("ctrl-a backspace");
        }
        shell.press("ctrl-alt-enter");
        assert_eq!(
            note_words(&mut shell),
            before.replace("copper", replacement)
        );
        shell.press("escape ctrl-z");
        assert_eq!(note_words(&mut shell), before);
    }
    // A longer result still leaves room for the next query and the navigation buttons.
    shell.press("ctrl-h ctrl-a");
    shell.type_text("key ring");
    shell.press("tab");
    shell.type_text("chain");
    shell.press("enter");
    assert!(painted(&mut shell, "Not replaced: it crosses formatting"));
    let find = shell.expect_unclipped("Find");
    let result = shell.expect_unclipped("Find count");
    assert!(find.right() < result.left());
    assert!(result.size.height > crate::gui::theme::Type::Small.line_px());
    assert!(result.right() < shell.expect_unclipped("Previous match").left());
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
fn resume_play_waits_for_the_dm_and_keeps_the_live_section() {
    for (width, height) in [(960, 1080), (1200, 800), (1920, 1080), (1920, 2160)] {
        let dims = format!("{width}x{height}");
        let name = format!("resume-play-{dims}");
        let mut shell = Shell::sized(&name, Seed::Campaign, width as f32, height as f32);
        saved_grid_without_scene(&mut shell);
        new_session_on_page(&mut shell, "The ferry");
        shell.click("Edit date");
        shell.replace_in("Date", "2025-12-31");
        shell.click("Save session");
        let ferry = shell.selected_session().unwrap();
        let path = session_file(&mut shell);
        set_note(
            &mut shell,
            "## Pier\n\nWait here.\n\n## Tower\n\nWatch the hill.\n\n## What happened\n\n",
        );
        shell.click_through(&[
            "Play session",
            "id:play-current",
            "Tower",
            "End play",
            "Play session",
        ]);
        shell.expect_unclipped("Tower");
        shell.click("Prep");
        new_session(&mut shell, "The landing");
        let landing = shell.selected_session().unwrap();
        assert_ne!(ferry, landing);
        shell.click("Return to play");
        shell.expect_unclipped("Tower");
        add_current_scene(&mut shell);
        let layout = shell
            .read_app(|app| app.screen.file().unwrap())
            .read()
            .unwrap();
        let before = std::fs::read(&path).unwrap();
        let mut shell = shell.restart(&name, crate::gui::harness::Exit::Crash);
        assert_eq!(shell.page(), Page::Screen);
        assert_eq!(
            shell.read_app(|app| app.sessions.current()),
            Some(landing),
            "until Resume, new events follow the newest note"
        );
        let resume = shell.expect_unclipped("Resume session");
        shell.expect_unclipped("Resume fight");
        shell.expect_unclipped("Play Session 2: The landing");
        assert!(
            shell.has_text(|text| text.contains("records events in this session")),
            "explain the destination before resuming a fight"
        );
        assert!(shell.shows_text("No session is being played"));
        assert!(!shell.has_text(|text| text.contains("Watch the hill.")));
        assert!(
            shell
                .update_app(|app| app.sessions.notes_hint())
                .contains("The landing")
        );
        shell.capture(&format!("resume-play__01-offer__{dims}"));
        shell.press("ctrl-j");
        assert_eq!(shell.selected_session(), Some(landing));
        shell.press("escape");
        if width == 960 {
            use crate::gui::kit::probe;
            assert!(
                (0..32).any(|_| {
                    shell.press("tab");
                    probe::focused()
                        .is_some_and(|(focus, _)| Some(focus) == probe::find("Resume session"))
                }),
                "Tab reaches Resume"
            );
            shell.press("enter");
        } else {
            shell.click("Resume session");
        }
        let playing = shell.expect_unclipped("Tower");
        assert_eq!(
            resume.center().y,
            playing.center().y,
            "Resume shares the section menu’s line"
        );
        let tile = shell.expect_bounds("tile Current section", "the saved reader is back");
        let words = shell
            .text_bounds(|text| text.contains("Watch the hill."))
            .unwrap();
        assert!(
            tile.contains(&words.center()),
            "Resume reads inside the saved tile"
        );
        assert_eq!(
            shell
                .read_app(|app| app.screen.file().unwrap())
                .read()
                .unwrap(),
            layout
        );
        assert_eq!(shell.read_app(|app| app.sessions.current()), Some(ferry));
        assert_eq!(
            std::fs::read(&path).unwrap(),
            before,
            "Resume leaves the note alone"
        );
        assert!(
            shell
                .update_app(|app| app.sessions.notes_hint())
                .contains("The ferry")
        );
        shell.capture(&format!("resume-play__02-resumed__{dims}"));
        shell.press("ctrl-j");
        shell.type_text("The gate opened.");
        shell.press("escape");
        shell.click_through(&["id:nav-Timeline", "Start with day 1"]);
        assert_eq!(
            shell.read_app(|app| app.timeline.events()[0].own_session()),
            Some(ferry)
        );
        shell.click_through(&["DM screen", "End play"]);
        let mut shell = shell.reopen(&name);
        shell.click("DM screen");
        shell.expect_no_target("Resume session", "End play removed the offer");
        assert_eq!(shell.read_app(|app| app.sessions.current()), Some(landing));
        assert!(
            std::fs::read_to_string(path)
                .unwrap()
                .contains("The gate opened.")
        );
    }
}

#[test]
fn resume_play_follows_the_session_but_never_guesses_a_heading() {
    use std::fs;
    for (width, height) in [(960, 1080), (1200, 800), (1920, 1080), (1920, 2160)] {
        let dims = format!("{width}x{height}");
        let name = format!("resume-sync-{dims}");
        let mut shell = Shell::sized(&name, Seed::Campaign, width as f32, height as f32);
        shell.update_and_notify(|root| root.app.sessions.simulate_today("2025-12-31"));
        saved_grid_without_scene(&mut shell);
        new_session_on_page(&mut shell, "Harbor");
        shell.click("Edit date");
        shell.replace_in("Date", "2025-12-31");
        shell.click("Save session");
        let path = session_file(&mut shell);
        let id = shell.selected_session().unwrap();
        assert_eq!(
            shell.update_app(|app| app.sessions.gv_played()),
            None,
            "today’s date only suggests the session"
        );
        set_note(
            &mut shell,
            "# Harbor\n\n## Wharf\n\nThe anchor.\n\n## Ferry\n\nThe boat.\n",
        );
        shell.click("Play session");
        shell.expect_unclipped("id:play-current");
        assert!(
            !shell.has_text(|line| line.contains("The anchor.") || line.contains("The boat.")),
            "starting on the title must not put the whole note above the grid"
        );
        if width == 960 {
            use crate::gui::kit::probe;
            assert!(
                (0..32).any(|_| {
                    shell.press("tab");
                    probe::focused()
                        .is_some_and(|(focus, _)| Some(focus) == probe::find("id:play-current"))
                }),
                "Tab reaches the heading menu without a reader"
            );
            shell.press("enter");
        } else {
            shell.click("id:play-current");
        }
        shell.press("end enter");
        shell.expect_unclipped("Ferry");
        add_current_scene(&mut shell);
        assert!(shell.has_text(|line| line.contains("The boat.")));
        shell.update_app(|app| app.sessions.flush());
        let saved = fs::read_to_string(&path).unwrap();
        let moved = path.with_file_name("Moved.md");
        fs::rename(&path, &moved).unwrap();
        fs::write(&moved, saved.replace("## Ferry", "## Ship")).unwrap();
        let mut shell = shell.reopen(&name);
        assert_eq!(
            shell.read_app(|app| app.sessions.current()),
            None,
            "an interrupted game from yesterday needs a decision"
        );
        assert!(shell.has_text(|line| line.contains("Harbor") && line.contains("Ferry")));
        shell.expect_unclipped("Resume session");
        shell.capture(&format!("resume-sync__01-yesterday__{dims}"));
        shell.click("Resume session");
        assert_eq!(shell.selected_session(), Some(id));
        assert_eq!(session_file(&mut shell), moved);
        shell.expect_unclipped("Choose section");
        assert!(!shell.has_text(|line| line.contains("The anchor.")));
        assert!(!shell.has_text(|line| line.contains("The boat.")));
        assert!(shell.shows_text("Choose a section in the play bar."));
        assert_eq!(
            shell.expect_unclipped("End play").center().y,
            shell.expect_unclipped("Resume fight").center().y,
            "a missing section keeps the play controls together"
        );
        shell.capture(&format!("resume-sync__02-renamed__{dims}"));
        shell.click_through(&["Choose section", "Ship"]);
        let mut shell = shell.reopen(&name);
        // A second heading arrives after the offer was drawn, before a disk poll.
        let twice = saved.replace("## Ferry", "## Ship\n\nAnother boat.\n\n## Ship");
        fs::write(&moved, &twice).unwrap();
        shell.click("Resume session");
        shell.expect_unclipped("Choose section");
        shell.click("Choose section");
        shell.expect_unclipped("Ship · 2 of 2");
        shell.capture(&format!("resume-sync__03-choice__{dims}"));
        shell.click("Ship · 2 of 2");
        assert!(shell.has_text(|line| line.contains("The boat.")));
        // Neither a former ordinal nor a now unique name proves which Ship stayed.
        fs::write(&moved, twice.replace("## Ship\n\nThe boat.", "")).unwrap();
        let mut shell = shell.reopen(&name);
        shell.click("Resume session");
        shell.expect_unclipped("Choose section");
        fs::rename(&moved, moved.with_extension("away")).unwrap();
        let mut shell = shell.reopen(&name);
        assert!(shell.has_text(|line| line.contains("Harbor")));
        assert!(shell.shows_text("Splat cannot find this note."));
        shell.capture(&format!("resume-sync__04-missing__{dims}"));
        shell.click("Resume session");
        assert_eq!(
            shell.update_app(|app| app.sessions.gv_explicit_play()),
            None
        );
        fs::write(&path, &saved).unwrap();
        fs::write(&moved, &saved).unwrap();
        shell.update_and_notify(|root| root.app.sessions.refresh());
        assert!(shell.has_text(|line| line.contains("Two files claim this session")));
        shell.click("Resume session");
        assert_eq!(
            shell.update_app(|app| app.sessions.gv_explicit_play()),
            None
        );
        let below = if shell.has_target("screen-grid") {
            "screen-grid"
        } else {
            "Arrange the DM screen"
        };
        let top = shell.expect_unclipped(below).top();
        shell.click("Dismiss");
        assert_eq!(
            shell.expect_unclipped(below).top(),
            top,
            "Dismiss keeps the DM screen in place"
        );
        let mut shell = shell.reopen(&name);
        shell.expect_no_target("Resume session", "Dismiss forgets the unavailable note");
        assert_eq!(shell.read_app(|app| app.sessions.current()), None);
    }
}

#[test]
fn resume_play_stays_in_its_campaign_and_respects_live_owners() {
    let name = "resume-owner";
    let mut shell = Shell::new(name, Seed::Campaign);
    let first = shell.campaign().id;
    let second = shell.read_app(|app| {
        app.campaigns
            .all()
            .iter()
            .find(|c| c.id != first)
            .unwrap()
            .id
    });
    new_session_on_page(&mut shell, "Ferry");
    let ferry = shell.selected_session().unwrap();
    shell.click_through(&["Play session", "Prep"]);
    new_session(&mut shell, "Station");
    let station = shell.selected_session().unwrap();
    shell.click_through(&[
        "More actions for this session",
        "Switch play to this session",
        "Prep",
    ]);
    assert_eq!(shell.selected_session(), Some(station));
    shell.update_and_notify(|root| root.app.sessions.select(Some(ferry)));
    shell.click_through(&[
        "More actions for this session",
        "Switch play to this session",
        "Prep",
    ]);
    shell.update_and_notify(|root| root.app.sessions.select(Some(station)));
    shell.click("Return to play");
    shell.update_and_notify(|root| root.app.campaigns.choose(Some(second)));
    shell.click("DM screen");
    shell.expect_no_target("Resume session", "the other campaign has no offer");
    new_session_on_page(&mut shell, "Market");
    shell.click("Play session");
    let mut shell = shell.reopen(name);
    assert!(shell.has_text(|line| line.contains("Last played") && line.contains("Market")));
    shell.update_and_notify(|root| root.app.campaigns.choose(Some(first)));
    shell.click("DM screen");
    assert!(shell.has_text(|line| line.contains("Last played") && line.contains("Ferry")));
    assert_eq!(shell.read_app(|app| app.sessions.current()), Some(station));
    shell.update_app(|app| app.processing.simulate_input("table.mic"));
    shell.click_through(&["Session", "Record", "Start recording"]);
    assert_eq!(
        shell.read_app(|app| app.sessions.recording_label().unwrap().to_owned()),
        "Session 2: Station"
    );
    assert_eq!(shell.read_app(|app| app.sessions.current()), Some(station));
    assert_eq!(
        shell.update_app(|app| app.sessions.play_blocked(Some(ferry))),
        Some("Stop recording first.")
    );
    shell.click("Stop recording");
    assert_eq!(
        shell.update_app(|app| app.sessions.gv_played()),
        Some(station)
    );
    shell.update_and_notify(|root| root.app.sessions.select(Some(ferry)));
    shell.click_through(&[
        "More actions for this session",
        "Switch play to this session",
    ]);
    assert_eq!(shell.read_app(|app| app.sessions.current()), Some(ferry));
    shell.click("Resume fight");
    assert_eq!(shell.page(), Page::Run);
    let mut shell = shell.reopen(name);
    shell.click("DM screen");
    assert_eq!(
        shell.read_app(|app| app.sessions.run_destination()),
        Some(ferry),
        "the reopened fight keeps its own history"
    );
    assert_eq!(
        shell.update_app(|app| app.sessions.gv_explicit_play()),
        None
    );
    assert_eq!(shell.read_app(|app| app.sessions.current()), None);
    shell.press("ctrl-j");
    assert!(!shell.read_app(|app| app.sessions.gv_panel_takes_words()));
    shell.expect_unclipped(Query::under("notes-panel-sessions", "Open Session"));
    shell.expect_no_target("Note text", "an unassigned fight has no note");
    shell.press("escape");
    shell.click("Resume session");
    assert_eq!(shell.selected_session(), Some(ferry));
    shell.expect_unclipped("End play");
    shell.click("End play");
    assert_eq!(
        shell.update_app(|app| app.sessions.gv_explicit_play()),
        Some(ferry)
    );
    shell.click_through(&["Back to fight", "Pause fight"]);
    if shell.has_target("Close now") {
        shell.click("Close now");
    }
    shell.update_and_notify(|root| root.app.sessions.send_next_event_to(Some(station)));
    assert_eq!(
        shell.update_app(|app| app.sessions.gv_played()),
        Some(ferry)
    );
    let mut shell = shell.reopen(name);
    shell.click("DM screen");
    shell.expect_unclipped("Resume session");
    assert_eq!(shell.update_app(|app| app.sessions.gv_played()), None);
    shell.click("Resume session");
    assert_eq!(
        shell.update_app(|app| app.sessions.gv_played()),
        Some(ferry)
    );

    // End the restored fight before resuming the session. Its last step still
    // belongs to Ferry, even though Station is the current suggestion.
    shell.click("Resume fight");
    let run = shell.read_run(|run| run.id());
    let mut shell = shell.reopen(name);
    assert_eq!(shell.update_app(|app| app.sessions.gv_played()), None);
    shell.click_through(&["End fight…", "id:run-end-confirm"]);
    assert!(shell.read_run(|run| run.ended()));
    let event = shell.read_app(|app| {
        app.timeline
            .events()
            .iter()
            .find(|event| event.run == Some(run))
            .unwrap()
            .clone()
    });
    assert!(event.is_in(Some(ferry)) && !event.is_in(Some(station)));
    assert_eq!(shell.update_app(|app| app.sessions.gv_played()), None);

    let yesterday = |name: &str| {
        let mut shell = Shell::new(name, Seed::Campaign);
        new_session_on_page(&mut shell, "Lanterns");
        shell.click("Edit date");
        shell.replace_in("Date", "2025-12-31");
        shell.click_through(&["Save session", "Play session"]);
        shell
    };

    // Dismissing the offer leaves the open fight alone. After Pause, yesterday's
    // session still needs a deliberate choice before it can take new events.
    let name = "resume-dismiss-live";
    let mut shell = yesterday(name);
    let lanterns = shell.selected_session().unwrap();
    shell.click("Resume fight");
    let mut shell = shell.reopen(name);
    shell.click_through(&["DM screen", "Dismiss"]);
    assert_eq!(
        shell.read_app(|app| app.sessions.run_destination()),
        Some(lanterns)
    );
    assert_eq!(shell.read_app(|app| app.sessions.current()), None);
    shell.click_through(&["Back to fight", "Pause fight"]);
    if shell.has_target("Close now") {
        shell.click("Close now");
    }
    assert_eq!(shell.read_app(|app| app.sessions.current()), None);
    let mut shell = shell.reopen(name);
    assert_eq!(shell.read_app(|app| app.sessions.current()), None);

    // Starting a fight instead of resuming yesterday's session leaves the fight
    // unassigned, even while the DM prepares the next session.
    let name = "resume-unassigned";
    let mut shell = yesterday(name);
    let session = shell.selected_session().unwrap();
    let mut shell = shell.reopen(name);
    shell.update_and_notify(|root| root.app.sessions.select(Some(session)));
    shell.click_through(&["Session", "Note text"]);
    shell.press("ctrl-home");
    let editor = note_handle(&mut shell);
    let start = shell.inspect(|cx| editor.caret(cx));
    shell.press("ctrl-j");
    assert_eq!(
        shell.inspect(|cx| editor.caret(cx)),
        start,
        "the shortcut cannot move a prep caret to What happened before Resume"
    );
    shell.click("DM screen");
    shell.click("Resume fight");
    assert_eq!(shell.read_app(|app| app.sessions.current()), None);
    new_session_on_page(&mut shell, "Tomorrow");
    assert_eq!(shell.read_app(|app| app.sessions.current()), None);

    // A fight begun before any notes existed can still take its first note after a restart.
    let name = "resume-first-note";
    let mut shell = Shell::new(name, Seed::Campaign);
    shell.click_through(&["DM screen", "Resume fight"]);
    let mut shell = shell.reopen(name);
    assert_eq!(shell.page(), Page::Run);
    new_session_on_page(&mut shell, "First watch");
    let first = shell.selected_session().unwrap();
    assert_eq!(shell.read_app(|app| app.sessions.current()), Some(first));
    shell.click("Back to fight");
    shell.press("ctrl-j");
    assert!(shell.notes_open());
    assert!(shell.read_app(|app| app.sessions.gv_panel_takes_words()));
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
        assert_eq!(
            note_words(&mut shell),
            prompts,
            "opening a prompt is a move"
        );
        let top = |shell: &mut Shell| {
            shell
                .text_bounds(|line| line == "Secrets and clues")
                .expect("the active prompt")
                .top()
        };
        let before = top(&mut shell);
        shell.type_text("X");
        assert_eq!(top(&mut shell), before, "the first letter keeps its place");
        assert!(shell.shows_text("Recap of last time"));
        assert!(shell.shows_text("People and places"));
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
        shell.click("Note text");
        shell.press("ctrl-end");
        shell.click("Link a note at the cursor");
        shell.expect_bounds("Link picker", "the link is chosen in the note editor");
        shell.type_text("Rowan");
        shell.press("escape");
        assert_eq!(
            note_words(&mut shell),
            initial,
            "cancelling writes no link marks"
        );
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
        shell.click("Keep Lookup open");
        shell.click("Crossing");
        assert!(
            !shell.lookup_open(),
            "an unlocked Lookup gives the draft its room"
        );
        shell.click("Move section down");
        assert!(
            note_words(&mut shell).starts_with("## Tower\n\nWatch the hill.\n\n## Crossing"),
            "the sibling moved"
        );
        assert!(
            note_words(&mut shell).contains("### Current\n\nSlow.\n\n## What happened"),
            "the child stayed with its parent"
        );
        shell.press("ctrl-z");
        assert_eq!(
            note_words(&mut shell),
            initial,
            "outline move is a text step"
        );
        shell.click("Tower");
        shell.choose_menu("Sections", "Crossing");
        shell.expect_bounds(
            "New section",
            "adding a heading differs from adding a plan scene",
        );
        shell.click("id:outline-add");
        assert!(
            note_words(&mut shell).contains("Slow.\n\n## New section\n\n## Tower"),
            "scene follows selected subtree"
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
                app.screen.screen().unwrap().grids()[0]
                    .tiles()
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
        assert_eq!(resized.row(), added.row() + 1);
        assert_eq!(resized.span().rows, added.span().rows + 1);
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
        assert!(shell.has_text(|line| line.contains("Slow.")));
        shell.click("Prep");
        shell.click("Tower");
        assert!(!heading_in_note(&mut shell), "play hides the unused prompt");
        shell.click("What happened");
        shell.press("enter");
        assert!(
            heading_in_note(&mut shell),
            "keep the active prompt in play"
        );
        shell.press("ctrl-z");
        shell.click("Tower");
        shell.click("Return to play");
        assert!(
            shell.has_target("Crossing"),
            "consulting another section does not advance play"
        );
        shell.click("Prep");
        shell.click("Show in play");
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
        shell.settle();
        shell.click("Sections");
        shell.expect_no_target("Tower", "the Headings menu distinguishes duplicate names");
        shell.expect_bounds(Query::menu("Tower · 1 of 2"), "the first place in the note");
        shell.expect_bounds(
            Query::menu("Tower · 2 of 2"),
            "the second place in the note",
        );
        shell.press("escape");
        set_note(&mut shell, &repeated.replacen("## Tower", "## Beacon", 1));
        shell.settle();
        shell.click("Return to play");
        shell.settle();
        assert!(
            shell.has_target("Beacon")
                && shell
                    .texts()
                    .iter()
                    .any(|(text, _)| text.contains("Watch the hill")),
            "renaming the live scene keeps it in play even when another Tower remains"
        );
        shell.click("Prep");
        set_note(&mut shell, &repeated);
        shell.settle();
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
            shell
                .texts()
                .iter()
                .any(|(text, _)| text.contains("Watch the hill")),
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
        assert!(
            note_words(&mut shell).contains("The ferry left."),
            "quick notes use the same draft"
        );
        let live = shell.read_app(|app| app.sessions.gv_selected());
        shell.click("Prep");
        new_session(&mut shell, "The landing");
        let next = shell.read_app(|app| app.sessions.gv_selected());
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
            shell
                .texts()
                .iter()
                .any(|(text, _)| text.contains("Watch the hill")),
            "the full previous note is available while drafting"
        );
        shell.click("Return to play");
        assert_eq!(shell.read_app(|app| app.sessions.gv_selected()), live);
        assert!(shell.has_target("Tower"));
        shell.click("Prep");
        assert_eq!(
            shell.read_app(|app| app.sessions.gv_selected()),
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
    use crate::gui::pages::lookup::tests::world_entry;
    for (width, height) in [
        (960, 640),
        (960, 1080),
        (1200, 800),
        (1920, 1080),
        (1920, 2160),
        (3840, 2160),
    ] {
        let mut shell = Shell::sized("story-prep", Seed::Campaign, width as f32, height as f32);
        let court = world_entry(&mut shell, "Places/Court.md", "Court", "location", "");
        let story = world_entry(
            &mut shell,
            "Storylines/The seal.md",
            "The seal",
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
        shell.choose_menu("Left panel view", "Outline");
        shell.click("Note text");
        shell.update(|root, window, cx| {
            page_note_handle(root).set_caret(original.find("lantern").unwrap(), window, cx)
        });
        shell.settle();
        shell.click("Make storyline…");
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
        shell.click("Garden");
        shell.click("Play session");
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
        shell.settle();
        shell.expect_bounds(second, "editing Notes keeps the selected Garden reminder");
        if width == 960 {
            use crate::gui::kit::probe;
            assert!(
                (0..32).any(|_| {
                    shell.press("tab");
                    probe::focused().is_some_and(|(focus, _)| Some(focus) == probe::find(second))
                }),
                "Tab reaches the second prompt"
            );
            shell.press("enter");
        } else {
            shell.click(second);
        }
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
        shell.click("Lookup");
        shell.click("Log line for The seal");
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
        shell.click("id:play-current");
        shell.click("River");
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
            let dims = format!("{}x{}", f32::from(size.width), f32::from(size.height));
            shell.capture(&format!("session-notebook__template__{dims}"));
            let recap = shell
                .text_bounds(|line| line == "Recap of last time")
                .expect("the first heading in Formatted");
            shell.click("id:session-source");
            shell.capture(&format!("session-notebook__template-source__{dims}"));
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
            let size = shell.size();
            shell.capture(&format!(
                "session-notebook__new__{}x{}",
                f32::from(size.width),
                f32::from(size.height)
            ));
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
            let size = shell.size();
            let dims = format!("{}x{}", f32::from(size.width), f32::from(size.height));
            shell.capture(&format!("session-notebook__pair__{dims}"));
            expect_draft_edge(shell, size.width);
            let toggle = shell.expect_unclipped("Source");
            shell.click("id:session-source");
            shell.capture(&format!("session-notebook__source__{dims}"));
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
            shell.expect_unclipped("Session picker");
            shell.expect_unclipped("Keep Lookup open");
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
            let dims = format!("{}x{}", f32::from(size.width), f32::from(size.height));
            let capture = |shell: &mut Shell, view: &str| {
                shell.capture(&format!("session-notebook__{view}__{dims}"));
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
            shell.screen_reader();
            assert_eq!(
                shell.accessible("ComboBox", "Comparison session")["value"],
                "Session 1: Watch at the ford",
                "the comparison uses the session label"
            );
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
                for at in 0..20 {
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
            assert!(shell.shows_text("recap and 1 open thread"));
            shell.expect_unclipped("Left panel view");
            shell.press("ctrl-j");
            assert!(shell.lookup_open());
            shell.expect_unclipped("Session title");
            assert!(shell.has_text(|words| words.contains("Press Escape to keep the draft")));
            shell.click("Cancel");
            shell.click("Edit date");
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
            assert!(shell.shows_text("Note saved"));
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
                    assert!(shell.shows_text("recap and 1 open thread"));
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
        assert!(shell.shows_text("An ivory ring."));
        shell.press("enter");
        shell.expect_unclipped("Find");
        assert!(shell.shows_text("1 of 1"));
        shell.press("escape");
        assert!(shell.shows_text("An ivory ring."));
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
        shell.click("Note text");
        shell.press("ctrl-end");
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
            assert!(shell.has_text(|line| line.contains("Splat could not read Session 1: Reeds.")));
            shell.expect_unclipped("Try again");
            std::fs::write(&reeds, saved).unwrap();
            shell.click("Try again");
            assert!(shell.shows_text("An ivory ring."));
            shell.click("Note text");
            shell.press("alt-pagedown");
        }
        shell.press("alt-pageup");
        assert!(shell.shows_text("An ivory ring."));
        shell.press("alt-pagedown");
        assert!(shell.has_text(|line| line.contains("Lantern line")));
        assert_eq!(
            shell.text_bounds(|line| line.contains("Lantern line 1 of")),
            Some(place),
            "the reference keeps its place"
        );
        shell.press("ctrl-shift-p");
        shell.type_text("turnstile");
        assert!(shell.shows_text("The turnstile broke."));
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
        assert_eq!(
            shell.update_app(|app| app.sessions.gv_explicit_play()),
            second
        );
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
        assert_eq!(
            shell.update_app(|app| app.sessions.gv_explicit_play()),
            second
        );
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
        // Both earlier titles match "reeds" in their title or body. Pick the unique phrase.
        shell.type_text("ivory ring");
        assert!(shell.shows_text("An ivory ring."));
        shell.press("enter");
        assert_eq!(shell.selected_session(), first);
        let editor = note_handle(&mut shell);
        assert_eq!(shell.inspect(|cx| editor.caret(cx)), "An ".len());
        shell.expect_unclipped("Note text");
        if width == 960. {
            shell.expect_unclipped("Search the sessions");
        }
        crate::sessions::page::NOTE_SCANS.set(0);
        shell.frame_cost(3);
        assert_eq!(
            crate::sessions::page::NOTE_SCANS.get(),
            0,
            "an idle notebook needs no session scan"
        );
        assert_eq!(
            shell.update_app(|app| app.sessions.gv_explicit_play()),
            second
        );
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
        assert_eq!(
            note_words(&mut shell),
            custom,
            "the original draft reopens intact"
        );
    }
}
