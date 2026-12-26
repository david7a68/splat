use super::*;
use crate::fixtures::{RUN, Seed};
use crate::gui::harness::{Exit, Shell};
use crate::unsaved::matches_key;
use pages::run::{tests::on_run, tests_open::open_saved};
use pages::sessions::tests::new_session_on_page;

const CHANGES: &str = "Save or discard your changes to change campaigns.";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Editor {
    Recording,
    Library,
    Copy,
    Sessions,
    Timeline,
    World,
    Threads,
    Lookup,
    NoteLinks,
    RunSettings,
    Encounters,
    Run,
    Party,
    Screen,
    Trackers,
}

/// The words that the rows show in the menu, or in the close prompt.
fn shown(app: &Splat, words: fn(Work) -> String) -> Vec<String> {
    let words = app.editors().into_iter().map(words);
    words.filter(|words| !words.is_empty()).collect()
}

struct Case {
    key: &'static str,
    lock: Option<&'static str>,
    close: &'static [&'static str],
    menu: &'static [&'static str],
}

fn local(key: &'static str) -> Case {
    Case {
        key,
        lock: None,
        close: &[],
        menu: &[],
    }
}

fn edit(editor: Editor, shell: &mut Shell) -> Case {
    use Editor::*;
    let campaign = shell.campaign();
    match editor {
        Recording => {
            shell.update_app(|app| app.processing.set_input(Some("table.mic".into())));
            Case {
                close: &["Recording settings have unsaved changes."],
                menu: &["Recording settings"],
                ..local(key::RECORDING)
            }
        }
        Library => {
            shell.click("Library");
            crate::gui::pages::library::tests::scope(shell, "Ashen Marches");
            shell.click_through(&["Ash Exposure · Rule", "Markdown", "Markdown editor"]);
            shell.press("ctrl-end");
            shell.type_text(" More ash.");
            Case {
                key: key::LIBRARY_SOURCE,
                lock: Some(CHANGES),
                close: &["“Ash Exposure” in the Ashen Marches package has unsaved changes."],
                menu: &["Ash Exposure"],
            }
        }
        Copy => {
            let text = crate::library::note_text("Winter", "rule", None);
            let source = crate::content_workspace::CopySource {
                entry: splat::content::Entry::parse("Winter.md", &text).unwrap(),
                text,
                root: None,
                campaign: Some(campaign),
            };
            shell.update_and_notify(|root| {
                let (campaigns, ctx) = (&root.app.campaigns, &root.ctx);
                let mut dialog = crate::copy_dialog::CopyDialog::new(source, campaigns, ctx);
                dialog.name = "Long winter".into();
                root.app.copy_dialog = Some(dialog);
            });
            local("library-copy")
        }
        Sessions => {
            shell.update_app(|app| {
                app.sessions.gv_open_form();
                app.sessions
                    .gv_form_set(crate::sessions::page::FormField::Title, "Winter");
            });
            Case {
                key: key::SESSION_FORM,
                lock: None,
                close: &["The new session “Winter” is not made yet."],
                menu: &["Winter"],
            }
        }
        Timeline => {
            shell.update_app(|app| {
                app.timeline.add(crate::timeline::Kind::LongRest, None);
                let path = app.timeline.path().unwrap();
                splat_campaign::file_batch::outside::write(path, "Synced.").unwrap();
                app.timeline.save();
            });
            Case {
                key: key::TIMELINE_FAILED,
                lock: Some("Save the Timeline to change campaigns."),
                close: &["The timeline is not saved."],
                menu: &["Timeline"],
            }
        }
        World => {
            shell.show_page(Page::World);
            for path in ["Places/Reed Ferry.md", "Factions/Reed Ferry.md"] {
                let id = shell.world_entry(path, "faction", "");
                shell.reload_index(Some(id));
                shell.update_and_notify(|root| root.app.world_page.press_note(id));
                shell.choose_menu("Add field", "Relationships as text");
                shell.type_text("Docks by");
            }
            shell.update_app(|app| {
                app.world_page
                    .press_repair(&campaign, "Factions/Reed Ferry.md");
                app.world_page.edit_repair("Work in progress");
            });
            Case {
                key: key::WORLD_READER,
                lock: Some(CHANGES),
                close: &[
                    "The repair of “Factions/Reed Ferry.md” has unsaved changes.",
                    "Edits to “Factions/Reed Ferry” are not saved.",
                    "Edits to “Places/Reed Ferry” are not saved.",
                ],
                menu: &[
                    "Factions/Reed Ferry.md",
                    "Factions/Reed Ferry",
                    "Places/Reed Ferry",
                ],
            }
        }
        Threads => {
            let id = shell.world_entry("NPCs/Ira.md", "npc", "");
            new_session_on_page(shell, "The crossing");
            shell.click("Play session");
            shell.show_page(Page::World);
            shell.reload_index(Some(id));
            shell.update_and_notify(|root| root.app.world_page.press_note(id));
            shell.click("Add thread…");
            shell.replace_in("Thread", "Ira owes a chart.");
            local("world-threads")
        }
        Lookup => {
            shell.click_through(&["Lookup", "Generate NPC"]);
            shell.replace_in("NPC name", "Winter");
            Case {
                key: key::LOOKUP_NPC,
                lock: Some(CHANGES),
                close: &["The generated NPC “Winter” is not saved."],
                menu: &["Winter"],
            }
        }
        NoteLinks => {
            new_session_on_page(shell, "The crossing");
            shell.type_in("Note text", "Birch /gen");
            shell.press("enter");
            shell.replace_in("NPC name", "Winter");
            shell.update_app(|app| app.sessions.flush());
            local(key::SLASH_NPCS)
        }
        RunSettings => {
            shell.update_app(|app| app.encounters.set_weigh_for(Some((4, 2))));
            Case {
                lock: Some(CHANGES),
                close: &["Run settings have unsaved changes."],
                menu: &["Run settings"],
                ..local(key::RUN_SETTINGS)
            }
        }
        Encounters => {
            shell.click_through(&["Encounters", "New encounter"]);
            shell.type_text("Ashfall Crossing");
            Case {
                key: key::ENCOUNTERS,
                lock: None,
                close: &["Encounter “Ashfall Crossing” has unsaved changes."],
                menu: &["Ashfall Crossing"],
            }
        }
        Run => {
            open_saved(shell, RUN);
            shell.click_through(&["Ember Cultist", "Edit"]);
            shell.type_in("Note", "Watch the door");
            on_run(shell, |run| run.simulate_sync_conflict("Brannoch Vale"));
            Case {
                lock: Some("Pause the fight to change campaigns."),
                close: &["Brannoch Vale has values that differ from the sheet."],
                menu: &["Back to fight", "Timeline"],
                ..local("run/")
            }
        }
        Party => {
            shell.click_through(&["Party", "id:party-add"]);
            shell.type_in("Name", "Taryn");
            Case {
                key: key::PARTY_CHARACTER,
                lock: None,
                close: &["A character on the Party page has unsaved changes."],
                menu: &["Taryn"],
            }
        }
        Screen => {
            shell.click_through(&[
                "DM screen",
                "Arrange",
                "Add tile",
                "Section",
                "Choose another note…",
            ]);
            shell.replace_in("id:screen-section-heading", "Winter");
            local("screen-settings")
        }
        Trackers => {
            let notice = splat_campaign::trackers::ledger::NoticeRef::Day {
                mark: "Ice".into(),
                day: 2,
            };
            let change = crate::trackers::view::ChangeKey {
                proposal: ("Ice".into(), None, "Thaw".into()),
                occurrence: 0,
                copies: 1,
            };
            shell.update_app(|app| app.trackers.set_ticked(&(notice, change), false));
            local("tracker-choices")
        }
    }
}

// Only an open entry has been claimed by the editor in this window. A file
// still holding the pending bytes after a restart does not count.
pub(crate) fn checkpoint(shell: &mut Shell, key: &str) -> Option<serde_json::Value> {
    shell.update(|root, _, _| {
        root.checkpoint();
        root.app.recovery.files().find_map(|file| {
            let name = file
                .drafts
                .open_keys()
                .find(|name| matches_key(key, name))?;
            Some(serde_json::to_value(&file.drafts).unwrap()["entries"][name].clone())
        })
    })
}

#[test]
fn unfinished_work_follows_its_editor() {
    use Editor::*;
    for editor in [
        Recording,
        Library,
        Copy,
        Sessions,
        Timeline,
        World,
        Threads,
        Lookup,
        NoteLinks,
        RunSettings,
        Encounters,
        Run,
        Party,
        Screen,
        Trackers,
    ] {
        let name = format!("unfinished-{editor:?}");
        let mut shell = Shell::new(&name, Seed::Campaign);
        let case = edit(editor, &mut shell);
        shell.read_app(|app| {
            assert_eq!(app.campaign_lock(true), case.lock, "{editor:?} switch lock");
            assert_eq!(shown(app, |work| work.line), case.close, "{editor:?}");
            assert_eq!(shown(app, |work| work.name), case.menu, "{editor:?}");
        });
        let mut keys = shell.update(|root, _, _| root.unsaved_work());
        keys.sort_by_key(|work| work.key.clone());
        keys.dedup_by_key(|work| work.key.clone());
        let rows = shell.update(|root, _, _| root.unsaved_work().len());
        assert_eq!(
            keys.len(),
            rows,
            "{editor:?}: the keyboard has one row for each"
        );
        let saved = checkpoint(&mut shell, case.key);
        assert!(saved.is_some(), "{editor:?} kept no draft");
        if matches!(editor, Sessions | Timeline | World | Encounters) {
            let left = shell.update(|root, _, _| root.unsaved_items().len());
            assert_eq!(left, 0, "a local copy clears the close warning");
        }
        let mut reopened = shell.restart(&name, Exit::Crash);
        if editor == Library {
            reopened.click("Library");
        }
        let restored = checkpoint(&mut reopened, case.key);
        assert_eq!(restored, saved, "{editor:?}");
    }

    // When the local file fails, the close prompt leads back to each editor.
    let mut blocked = Shell::new("unfinished-grid", Seed::Campaign);
    blocked.block_campaign_drafts();
    edit(Screen, &mut blocked);
    blocked.show_page(crate::Page::Timeline);
    edit(Trackers, &mut blocked);
    edit(Copy, &mut blocked);
    blocked.replace_in("Copy name", "Long night");
    blocked.press("ctrl-q");
    blocked.expect_unclipped("Copy · Long night");
    blocked.expect_unclipped("Changes left unchecked");
    blocked.press("escape");
    blocked.click("Cancel");
    blocked.press("ctrl-q");
    blocked.click_starting("Table · New section tile");
    blocked.click("id:screen-section-heading");
    blocked.press("ctrl-a ctrl-c");
    assert_eq!(blocked.clipboard_text().as_deref(), Some("Winter"));

    let mut shell = Shell::new("unfinished-together", Seed::Campaign);
    let [library, party, session, timeline] =
        [Library, Party, Sessions, Timeline].map(|editor| edit(editor, &mut shell));
    shell.read_app(|app| {
        assert_eq!(app.campaign_lock(true), timeline.lock, "a file comes first");
        let all = [library, party, session, timeline];
        let close = all.each_ref().map(|case| case.close).concat();
        assert_eq!(shown(app, |work| work.line), close);
        let menu = all.each_ref().map(|case| case.menu).concat();
        assert_eq!(shown(app, |work| work.name), menu);
        // The locked switcher leaves out the forms that wait for their campaign.
        let mut works = app.editors();
        works.retain(|work| app.keeps_campaign(work));
        let names: Vec<_> = works.iter().map(|work| &*work.name).collect();
        assert_eq!(names, ["Ash Exposure", "Timeline"]);
    });
    // The fight and the unfinished draft can both open.
    edit(Encounters, &mut shell);
    open_saved(&mut shell, RUN);
    shell.click_through(&["Prep", "Open in Encounters"]);
    assert_eq!(shell.page(), Page::Encounters);
    shell.click("Back to encounters");
    shell.expect_unclipped("Show Ashfall Crossing");
    // Drafts with an empty name have different words in the menu.
    for (new, name) in [
        ("New encounter", "Encounter name"),
        ("New group", "Group name"),
    ] {
        shell.click(new);
        shell.replace_in(name, "");
        shell.press("alt-left");
    }
    let mut names = shell.read_app(|app| shown(app, |work| work.name));
    names.retain(|name| name.starts_with("Untitled"));
    names.sort();
    assert_eq!(names, ["Untitled encounter", "Untitled group"]);
}

/// The words of a row, the field that shows its work, and the DM's words in it.
type Row<'a> = (&'a str, &'a str, &'a str);

/// The rows of the menu now.
fn labels(shell: &mut Shell) -> Vec<String> {
    shell.update_and_notify(|root| root.checkpoint());
    shell.update(|root, _, _| {
        let mut works = root.unsaved_work();
        works.retain(Work::waits);
        works.iter().map(Work::label).collect()
    })
}

/// Press each row, forwards and then backwards, so that each row comes after two different ones.
/// The first time the work before it is still open. The second time Escape closed it.
#[track_caller]
pub(crate) fn rows_open_their_work(shell: &mut Shell, rows: &[Row]) {
    let mut shown = labels(shell);
    let mut expected: Vec<_> = rows.iter().map(|(name, ..)| (*name).to_owned()).collect();
    shown.sort();
    expected.sort();
    assert_eq!(shown, expected, "the rows of the menu");
    let forwards = rows.iter().map(|row| (row, false));
    let backwards = rows.iter().rev().map(|row| (row, true));
    for (&(row, field, words), close) in forwards.chain(backwards) {
        shell.update_app(|app| app.lookup.close());
        // An entry of the Library that the DM left also names its owner.
        let left = row.strip_suffix(" · Library");
        let left = left.map(|name| format!("{name} in "));
        let is_left = |now: &str| left.as_ref().is_some_and(|left| now.starts_with(left));
        let mut now = labels(shell).into_iter();
        let now = now.find(|now| now == row || is_left(now));
        shell.open_draft(&now.expect(row));
        shell.expect_unclipped(field);
        if !words.is_empty() {
            shell.click(field);
            shell.press("ctrl-a ctrl-c");
            let shown = shell.clipboard_text().unwrap_or_default();
            assert!(shown.contains(words), "{row}: {shown:?} is not {words:?}");
        }
        // A dialog or a picker over the page takes the next press. Escape drops the words of a
        // tile's form, and keeps all others.
        let over = ["Copy name", "Location name", "id:tracker-field-Name"].contains(&field);
        if field == "id:screen-section-heading" {
            shell.show_page(Page::Timeline);
        } else if close || over {
            shell.press("escape");
        }
    }
}

/// All kinds of work wait at once, with two of a kind where a page can hold two.
#[test]
fn each_row_opens_its_own_work() {
    use crate::gui::pages::library::tests as library;
    use crate::sessions::page::FormField;
    const SCENE: &str = "Plan a scene: words, a person or a place";
    let mut shell = Shell::new("own-work", Seed::Campaign);
    let shell = &mut shell;
    let campaign = shell.campaign();
    let ira = shell.world_entry("NPCs/Ira.md", "npc", "");
    let ferry = shell.world_entry("Places/Reed Ferry.md", "faction", "");
    let camp = shell.world_entry("Places/Mill Camp.md", "faction", "");
    shell.flat_note("Ford.md", "splat_type: npc", "- [ ] When?\n");
    shell.reload_index(None);

    // Work that locks the campaign also locks the folder, so the folder comes first.
    shell.update_and_notify(|root| {
        root.app.open_campaign(crate::CampaignTab::Link);
    });
    shell.type_in("id:session_folder", " more");
    open_saved(shell, RUN);
    shell.click_through(&["Ember Cultist", "Edit"]);
    shell.type_in("Note", "Watch the door");
    shell.click_through(&["Fight menu", "Pause fight"]);
    shell.show_page(Page::Encounters);
    for (button, name) in [
        ("New encounter", "Ashfall Crossing"),
        ("New encounter", "Winter Gate"),
        ("New group", "Ash Pack"),
    ] {
        shell.type_in(button, name);
        shell.click("Back to encounters");
    }
    // The list keeps a search that hides the fight.
    shell.type_in("id:encounters-list-search", "Winter");

    shell.click("Library");
    library::loaded(shell);
    library::manage_packages(shell);
    shell.type_in("Package folder", "Sources/Weather");
    shell.press("escape");
    shell.type_in("id:library-new", "Ember cat");
    shell.press("escape");
    edit(Editor::Library, shell);
    edit(Editor::Copy, shell);
    shell.press("escape");

    let scene = |shell: &mut Shell, words: &str| {
        if !shell.has_target("Add a scene") {
            shell.click("Events");
        }
        shell.type_in("Add a scene", words);
    };
    new_session_on_page(shell, "Alpha");
    scene(shell, "The toll bridge");
    new_session_on_page(shell, "Beta");
    shell.click("Note text");
    shell.press("ctrl-end");
    shell.type_text("/loc");
    shell.press("enter");
    shell.type_text("The Three Crows");
    shell.press("escape");
    shell.type_text(" Birch /gen");
    shell.press("enter");
    shell.replace_in("NPC name", "Birch");
    shell.press("escape");
    shell.click("Hide NPC reminder");
    scene(shell, "The cold ford");
    shell.update_app(|app| {
        app.sessions.flush();
        let beta = app.sessions.gv_selected().unwrap();
        assert!(app.sessions.play_shown(beta, &app.timeline).is_ok());
        app.sessions.gv_edit_details();
        app.sessions.gv_form_set(FormField::Title, "Beta at night");
        app.sessions.leave_form();
        app.sessions.gv_open_form();
        app.sessions.gv_form_set(FormField::Title, "Gamma");
    });

    shell.show_page(Page::World);
    shell.click_through(&["New ▾", "Note…"]);
    shell.type_text("The guild");
    shell.reload_index(Some(ira));
    shell.update_and_notify(|root| root.app.world_page.press_note(ira));
    shell.click("Add thread…");
    shell.replace_in("Thread", "Ira owes a chart.");
    for (note, words) in [(ferry, "Docks by"), (camp, "Trades with")] {
        shell.update_and_notify(|root| root.app.world_page.press_note(note));
        shell.choose_menu("Add field", "Relationships as text");
        shell.type_text(words);
    }
    shell.update_app(|app| {
        app.world_page.press_repair(&campaign, "Ford.md");
        app.world_page.edit_repair("Work in progress");
    });
    shell.click_starting("Tasks and questions ·");
    shell.click("Answer When?");
    shell.insert_text("At dawn");
    shell.press("escape");
    shell.click_through(&["New ▾", "Generate NPC"]);
    shell.replace_in("NPC name", "Osric");

    shell.show_page(Page::Timeline);
    shell.update_and_notify(|root| root.app.open_in_lookup(ira));
    shell.edit_fields();
    shell.choose_menu("id:lookup-world-add-field", "Relationships as text");
    shell.type_text("Waits for");
    shell.click_through(&["Lookup", "Generate NPC"]);
    shell.replace_in("NPC name", "Maren");
    for name in ["Suspicion", "Weather"] {
        shell.press("ctrl-t");
        shell.click("New tracker");
        shell.type_text(name);
        shell.press("escape");
        shell.update_app(|app| app.lookup.close());
    }
    shell.click_through(&["Party", "id:party-add"]);
    shell.type_in("Name", "Taryn");

    shell.update_app(|app| {
        app.processing.set_input(Some("table.mic".into()));
        app.encounters.set_weigh_for(Some((4, 2)));
    });
    edit(Editor::Screen, shell);
    shell.replace_in("id:screen-section-heading", "Night watch");

    let paused = shell.update_app(|app| {
        let runs = app.encounters.saved_runs();
        let run = runs.iter().find(|run| run.encounter == RUN);
        run.unwrap().path.clone()
    });
    let resume = format!("id:resume:{}", paused.display());
    let fight = format!("{RUN} · Paused fight · Encounters");
    shell.show_page(Page::Timeline);
    rows_open_their_work(
        shell,
        &[
            ("Ash Exposure · Library", "Markdown editor", "More ash."),
            (
                "Sources/Weather · Library",
                "Package folder",
                "Sources/Weather",
            ),
            ("Ember cat · Library", "Entry name", "Ember cat"),
            (
                "Copy · Winter.md → Choose a destination · Library",
                "Copy name",
                "Long winter",
            ),
            ("Winter Gate · Encounters", "Encounter name", "Winter Gate"),
            (&fight, &resume, ""),
            (
                "Ashfall Crossing · Encounters",
                "Encounter name",
                "Ashfall Crossing",
            ),
            ("Ash Pack · Encounters", "Group name", "Ash Pack"),
            ("The toll bridge · Session", SCENE, "The toll bridge"),
            ("The cold ford · Session", SCENE, "The cold ford"),
            ("Gamma · Session", "Session title", "Gamma"),
            ("NPC · Birch · Session 2: Beta · Session", "Resume NPC", ""),
            (
                "Session 2: Beta · Details · Session",
                "Session title",
                "Beta at night",
            ),
            (
                "Location name · The Three Crows · Line 19 · Session 2: Beta · Session",
                "Location name",
                "The Three Crows",
            ),
            ("Mill Camp · World", "Relationships", "Trades with"),
            ("The guild · World", "Name", "The guild"),
            ("Reed Ferry · World", "Relationships", "Docks by"),
            ("Ford.md · World", "Repair text", "Work in progress"),
            ("Osric · World", "NPC name", "Osric"),
            (
                "Unfinished answers · World",
                "Your answer to When?",
                "At dawn",
            ),
            (
                "Thread · Ira · Session 2: Beta · World",
                "Thread",
                "Ira owes a chart.",
            ),
            ("Taryn · Party", "Name", "Taryn"),
            ("Ira · Lookup", "Relationships", "Waits for"),
            ("Maren · Lookup", "NPC name", "Maren"),
            ("Suspicion · Trackers", "id:tracker-field-Name", "Suspicion"),
            ("Weather · Trackers", "id:tracker-field-Name", "Weather"),
            ("Session folder · Campaign", "id:session_folder", ""),
            ("Run settings · Campaign", "id:run-settings-save", ""),
            (
                "Recording settings · Settings",
                "id:recording-settings-save",
                "",
            ),
            (
                "Table · New section tile · DM screen",
                "id:screen-section-heading",
                "Night watch",
            ),
        ],
    );
    // The fight goes on with the DM's words.
    shell.open_draft(&fight);
    shell.click(&*resume);
    shell.click_through(&["Ember Cultist", "Edit"]);
    shell.click("Note");
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard("Watch the door", "the words of the fight");
}

/// The work holds its campaign, so it has a row also when the DM has cleared its name.
#[test]
fn an_npc_without_a_name_has_a_row() {
    for place in ["World", "Lookup"] {
        let mut shell = Shell::new("npc-without-a-name", Seed::Campaign);
        if place == "World" {
            shell.show_page(Page::World);
            shell.click_through(&["New ▾", "Generate NPC"]);
        } else {
            shell.click_through(&["Lookup", "Generate NPC"]);
        }
        shell.replace_in("NPC name", "");
        assert!(shell.read_app(|app| app.blocked_switch().is_some()));
        shell.show_page(Page::Timeline);
        let row = format!("New NPC · {place}");
        rows_open_their_work(&mut shell, &[(&row, "NPC name", "")]);
    }
}
