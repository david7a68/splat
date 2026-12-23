use super::*;
use crate::fixtures::{RUN, Seed};
use crate::gui::harness::{Exit, Shell};
use crate::unsaved::matches_key;
use pages::{run::tests_open::open_saved, sessions::tests::new_session_on_page};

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
    Packages,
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
                menu: &["Recording settings draft"],
                ..local(key::RECORDING)
            }
        }
        Library => {
            shell.click("Library");
            crate::gui::pages::library::tests::scope(shell, "Ashen Marches");
            shell.click_through(&["Ash Exposure · Rule", "Edit Markdown", "Markdown editor"]);
            shell.press("ctrl-end");
            shell.type_text(" More ash.");
            Case {
                key: key::LIBRARY_SOURCE,
                lock: Some(CHANGES),
                close: &["“Ash Exposure” in the Ashen Marches package has unsaved changes."],
                menu: &["Library draft"],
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
                menu: &["New session"],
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
                shell.choose_menu("Add field", "Relationships");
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
                    "Repair · Factions/Reed Ferry.md",
                    "Factions/Reed Ferry · World",
                    "Places/Reed Ferry · World",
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
                menu: &["Winter · Lookup"],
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
        Packages => {
            shell.click("Campaign");
            let first = shell.read_app(|app| app.campaign_content.package_rows()[0].id);
            shell.click(&format!("id:content-use-{first}"));
            Case {
                key: key::PACKAGE_CHOICES,
                lock: Some(CHANGES),
                close: &["Package selections have unsaved changes."],
                menu: &["Package selections draft"],
            }
        }
        RunSettings => {
            shell.update_app(|app| app.encounters.set_weigh_for(Some((4, 2))));
            Case {
                lock: Some(CHANGES),
                close: &["Run settings have unsaved changes."],
                menu: &["Run settings draft"],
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
                menu: &["Encounter draft · Ashfall Crossing"],
            }
        }
        Run => {
            open_saved(shell, RUN);
            shell.click_through(&["Ember Cultist", "Correct"]);
            shell.type_in("DM note", "Watch the door");
            shell.update_app(|app| app.encounters.simulate_sync_conflict("Brannoch Vale"));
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
                menu: &["Character draft"],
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
            shell.update_app(|app| {
                app.trackers
                    .set_ticked(&(notice, ("Ice".into(), None, "Thaw".into(), 0)), false)
            });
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
        Packages,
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
    blocked.expect_unclipped("Trackers · Changes left unchecked");
    blocked.press("escape");
    blocked.click("Cancel");
    blocked.press("ctrl-q");
    blocked.click_starting("DM screen · ");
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
        assert_eq!(names, ["Library draft", "Timeline"]);
    });
    // The fight and the unfinished draft can both open.
    edit(Encounters, &mut shell);
    open_saved(&mut shell, RUN);
    shell.click_through(&["Prep", "Open in Encounters"]);
    assert_eq!(shell.page(), Page::Encounters);
    shell.click("Back to encounters");
    shell.expect_unclipped("Resume Ashfall Crossing");
}
