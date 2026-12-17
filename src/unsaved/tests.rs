use super::*;
use crate::fixtures::{RUN, Seed};
use crate::gui::harness::{Exit, Shell};
use pages::{
    lookup::tests::world_entry, run::test_open::open_saved, sessions::tests::new_session_on_page,
};

const CHANGES: &str = "Save or discard your changes to change campaigns.";

struct Case {
    key: &'static str,
    lock: Option<&'static str>,
    close: &'static [&'static str],
    rail: &'static [&'static str],
}

fn local(key: &'static str) -> Case {
    Case {
        key,
        lock: None,
        close: &[],
        rail: &[],
    }
}

fn edit(editor: Editor, shell: &mut Shell) -> Case {
    use Editor::*;
    let campaign = shell.campaign();
    match editor {
        Campaigns => {
            shell.update_app(|app| {
                app.campaigns.start_edit(&campaign, false);
                app.campaigns.set_form_name("Winter");
            });
            Case {
                close: &["Campaign details have unsaved changes."],
                rail: &["Campaign details draft"],
                ..local(key::CAMPAIGN_DETAILS)
            }
        }
        Recording => {
            shell.update_app(|app| app.processing.set_input(Some("table.mic".into())));
            Case {
                close: &["Recording and processing settings have unsaved changes."],
                rail: &["Recording settings draft"],
                ..local(key::RECORDING)
            }
        }
        Library => {
            shell.click_through(&[
                "Library",
                "id:library-scope",
                "Ashen Marches",
                "Ash Exposure · Rule",
                "Edit Markdown",
                "Markdown editor",
            ]);
            shell.press("ctrl-end");
            shell.type_text(" More ash.");
            Case {
                key: key::LIBRARY_SOURCE,
                lock: Some(CHANGES),
                close: &["“Ash Exposure” in the Ashen Marches package has unsaved changes."],
                rail: &["Library draft"],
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
                root.app.copy_dialog = Some(crate::copy_dialog::CopyDialog::new(
                    source,
                    &root.app.campaigns,
                    &root.ctx,
                ))
            });
            local("library-copy")
        }
        Sessions => {
            shell.update_app(|app| {
                app.sessions.gv_new_template();
                app.sessions.gv_set_new_template_name("Winter");
            });
            Case {
                key: key::SESSION_TEMPLATE,
                lock: Some("Finish the new template before changing campaigns."),
                close: &["The new template is not made yet."],
                rail: &["Template draft"],
            }
        }
        Timeline => {
            shell.update_app(|app| {
                app.timeline.add(timeline::Kind::LongRest, None);
                app.timeline.edited_over_disk();
            });
            Case {
                key: key::TIMELINE_FAILED,
                lock: Some("Resolve the unsaved Timeline file to change campaigns."),
                close: &["The timeline is not saved."],
                rail: &["Timeline changed"],
            }
        }
        World => {
            let id = world_entry(shell, "Factions/Reed Ferry.md", "Reed Ferry", "faction", "");
            shell.show_page(Page::World);
            shell.reload_index(Some(id));
            shell.update_and_notify(|root| root.app.world_page.press_note(id));
            shell.click("Change Status");
            shell.type_text("Docked");
            shell.update_app(|app| {
                app.world_page
                    .open_repair(&campaign, "Factions/Reed Ferry.md");
                app.world_page
                    .repair_mut()
                    .unwrap()
                    .set_text("Work in progress");
            });
            Case {
                key: key::WORLD_READER,
                lock: Some(CHANGES),
                close: &[
                    "A World note repair has unsaved changes.",
                    "Edits to “Reed Ferry” are not saved.",
                ],
                rail: &["World draft", "World repair draft"],
            }
        }
        Threads => {
            let id = world_entry(shell, "NPCs/Ira.md", "Ira", "npc", "");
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
                rail: &["Unsaved NPC"],
            }
        }
        EditorDrafts => {
            new_session_on_page(shell, "The crossing");
            shell.type_in("Note text", "Birch /gen");
            shell.press("enter");
            shell.replace_in("NPC name", "Winter");
            shell.update_app(|app| app.sessions.flush());
            local(key::SLASH_NPCS)
        }
        Packages => {
            shell.click("Campaign");
            let first =
                shell.read_app(|app| app.campaign_content.package_rows(&app.campaigns)[0].id);
            shell.click(&format!("id:content-use-{first}"));
            Case {
                key: key::PACKAGE_CHOICES,
                lock: Some(CHANGES),
                close: &["Package selections for The Emberfall Marches have unsaved changes."],
                rail: &["Package selections draft"],
            }
        }
        RunSettings => {
            shell.update_app(|app| app.encounters.set_weigh_for(Some((4, 2))));
            Case {
                lock: Some(CHANGES),
                close: &["Run settings for The Emberfall Marches have unsaved changes."],
                rail: &["Run settings draft"],
                ..local(key::RUN_SETTINGS)
            }
        }
        Encounters => {
            shell.click_through(&["Encounters", "New encounter"]);
            shell.type_text("Ashfall Crossing");
            Case {
                key: key::ENCOUNTERS,
                lock: Some(CHANGES),
                close: &["Encounter “Ashfall Crossing” has unsaved changes."],
                rail: &["Encounter draft"],
            }
        }
        Run => {
            open_saved(shell, RUN);
            shell.click_through(&["Ember Cultist", "Correct"]);
            shell.type_in("DM note", "Watch the door");
            Case {
                lock: Some("Pause the fight to change campaigns."),
                ..local("run/")
            }
        }
        Party => {
            shell.click_through(&["Party", "id:party-add"]);
            shell.type_in("Name", "Taryn");
            Case {
                key: key::PARTY_CHARACTER,
                lock: Some("Save or discard the character before changing campaigns."),
                close: &["A character on the Party page has unsaved changes."],
                rail: &["Character draft"],
            }
        }
        Screen => {
            shell.click_through(&["DM screen", "Arrange the DM screen"]);
            shell.press("f2");
            shell.replace_in("id:screen-rename-name", "Winter");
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
fn checkpoint(shell: &mut Shell, key: &str) -> Option<serde_json::Value> {
    shell.update(|root, _, _| {
        root.checkpoint();
        root.app.recovery.files().find_map(|file| {
            let name = file
                .drafts
                .open_keys()
                .find(|name| close::matches_key(key, name))?;
            Some(serde_json::to_value(&file.drafts).unwrap()["entries"][name].clone())
        })
    })
}

#[test]
fn unfinished_work_follows_its_editor() {
    for &editor in Editor::ALL {
        let name = format!("unfinished-{editor:?}");
        let mut shell = Shell::new(&name, Seed::Campaign);
        let case = edit(editor, &mut shell);
        shell.read_app(|app| {
            assert_eq!(app.campaign_lock(true), case.lock, "{editor:?} switch lock");
            let lines: Vec<_> = app
                .close_rows()
                .finish()
                .into_iter()
                .map(|(line, _)| line)
                .collect();
            assert_eq!(lines, case.close, "{editor:?} close rows");
            let before = crate::library::CLOSE_CHECKS.get();
            let words: Vec<_> = app
                .statuses()
                .into_iter()
                .map(|(state, _)| state.word)
                .chain(app.file_links().map(|file| file.status.word))
                .collect();
            assert_eq!(words, case.rail, "{editor:?} rail");
            assert_eq!(
                crate::library::CLOSE_CHECKS.get(),
                before,
                "the rail does not check whether Library can save"
            );
        });
        let saved =
            checkpoint(&mut shell, case.key).unwrap_or_else(|| panic!("{editor:?} kept no draft"));
        if editor == Editor::Sessions {
            assert!(
                shell.read_app(|app| app.unsaved_items().is_empty()),
                "a local copy clears the close warning"
            );
        }
        let mut reopened = shell.restart(&name, Exit::Crash);
        if editor == Editor::Library {
            reopened.click("Library");
        }
        assert_eq!(
            checkpoint(&mut reopened, case.key),
            Some(saved),
            "{editor:?} restored draft"
        );
    }

    // When the local file fails, page-owned edits need the same return paths on quit.
    let mut blocked = Shell::new("unfinished-grid", Seed::Campaign);
    blocked.block_campaign_drafts();
    edit(Editor::Screen, &mut blocked);
    blocked.show_page(crate::Page::Timeline);
    edit(Editor::Trackers, &mut blocked);
    blocked.press("ctrl-q");
    blocked.expect_unclipped("Trackers · Changes left unchecked");
    blocked.click_starting("DM screen · ");
    blocked.expect_unclipped("id:screen-rename-name");
    blocked.press("ctrl-a ctrl-c");
    assert_eq!(blocked.clipboard_text().as_deref(), Some("Winter"));

    // Open these in a different order from the prompts and links.
    let mut shell = Shell::new("unfinished-together", Seed::Campaign);
    let library = edit(Editor::Library, &mut shell);
    let party = edit(Editor::Party, &mut shell);
    let session = edit(Editor::Sessions, &mut shell);
    let timeline = edit(Editor::Timeline, &mut shell);
    shell.read_app(|app| {
        assert_eq!(
            app.campaign_lock(true),
            timeline.lock,
            "file conflicts precede forms and changes"
        );
        let lines: Vec<_> = app
            .close_rows()
            .finish()
            .into_iter()
            .map(|(line, _)| line)
            .collect();
        assert_eq!(
            lines,
            [library.close, party.close, session.close, timeline.close].concat(),
            "close row order"
        );
        let forms: Vec<_> = app
            .pending_forms(true)
            .into_iter()
            .map(|(_, word, _)| word)
            .collect();
        assert_eq!(
            forms,
            [session.rail, party.rail].concat(),
            "pending form order"
        );
        let statuses: Vec<_> = app
            .statuses()
            .into_iter()
            .map(|(status, _)| status.word)
            .collect();
        assert_eq!(
            statuses,
            [session.rail, party.rail, library.rail].concat(),
            "rail status order"
        );
    });
    let order: Vec<_> = flushes().into_iter().map(|(step, _)| step).collect();
    assert_eq!(
        order,
        [Flush::Sessions, Flush::World, Flush::Timeline],
        "close flush order"
    );
}
