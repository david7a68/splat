//! The shell's tests in the window. Captures go to `artifacts/screenshots/gpui/`, named
//! `<scenario>__<step>__<width>x<height>`.
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use super::gallery::Gallery;
use super::harness::{Exit, Query, Shell, pointer};
use super::kit;
use crate::design::acts::Redo;
use crate::fixtures::Seed;
use crate::{CampaignTab, CloseState, Page, SettingsTab};
use gpui::{IntoElement, Modifiers, ParentElement, ScrollDelta, Styled, point, px, size};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

impl Shell {
    #[track_caller]
    pub(crate) fn library_text(&mut self, path: &str) -> String {
        self.settle();
        let owner = crate::library::OwnerKey::Campaign(self.campaign().id);
        self.read_app(|app| {
            let loaded = app.library.loaded.as_ref().unwrap();
            let at = loaded.file(owner, path).unwrap();
            loaded.notes[at].text.to_string()
        })
    }

    pub(crate) fn add_day_to_undo(&mut self) -> String {
        self.update_app(|app| {
            let event = app.timeline.add(crate::timeline::Kind::Day, None);
            app.timeline
                .record_added(&event, None, &app.encounters.saved_runs());
            event
        })
    }

    #[track_caller]
    pub(crate) fn undo_hidden_write(&mut self, event: &str, page: &str) {
        let back = self.page();
        self.click("id:nav-Timeline");
        self.press("ctrl-z");
        self.expect_contains(&format!("{page} · "));
        self.expect_contains("Press again to undo.");
        assert_eq!(self.page(), Page::Timeline);
        assert!(self.read_app(
            |app| !app.campaign_content.applying() && !app.party.reader.inventory.writing()
        ));
        self.press("ctrl-z");
        assert_eq!(self.page(), back);
        assert!(self.read_app(|app| app.timeline.position(event).is_some()));
    }

    /// The step before this one refused, so the key names the day before it takes it.
    #[track_caller]
    pub(crate) fn undo_day_after_refusal(&mut self, event: &str) {
        let words = self.read_app(|app| app.timeline.acts.of(event).unwrap().words.clone());
        self.day_after_refusal("undo", event, &words);
    }

    #[track_caller]
    pub(crate) fn day_after_refusal(&mut self, verb: &str, event: &str, words: &str) {
        let redo = verb == "redo";
        let key = if redo { "ctrl-shift-z" } else { "ctrl-z" };
        for there in [!redo, redo] {
            self.press(key);
            let found = self.read_app(|app| app.timeline.position(event).is_some());
            assert_eq!(found, there, "{key}");
            if there != redo {
                self.expect_contains(&format!("{words} Press again to {verb}."));
            }
        }
    }

    pub(crate) fn expect_primary(&mut self, label: &str) {
        self.settle();
        let primaries: Vec<_> = kit::probe::names()
            .into_iter()
            .filter(|name| name.starts_with("primary:"))
            .collect();
        assert_eq!(primaries, [format!("primary:{label}")]);
    }

    /// A folder at the draft file's path stops its write, so a close has to ask.
    pub(crate) fn block_draft_writes(&mut self, campaign: Option<uuid::Uuid>) {
        let path = self.read_app(|app| app.ui_store.draft_path(campaign).unwrap());
        if path.is_file() {
            std::fs::remove_file(&path).unwrap();
        }
        std::fs::create_dir_all(path).expect("block the draft file");
    }

    pub(crate) fn block_campaign_drafts(&mut self) {
        let id = self.campaign().id;
        self.block_draft_writes(Some(id));
    }

    fn asks_before_closing(&mut self) -> bool {
        self.read_app(|app| matches!(app.close_state, CloseState::Prompt(_)))
    }

    pub(super) fn turn_wheel(&mut self, at: gpui::Point<gpui::Pixels>, y: f32) {
        self.scroll(
            at,
            ScrollDelta::Pixels(point(px(0.), px(y))),
            Modifiers::default(),
        );
        self.settle();
    }
}

/// An outside editor saves one World note while all three catalogue readers are warm.
#[cfg(target_os = "linux")]
#[test]
fn one_outside_body_edit_keeps_the_catalogues() {
    use crate::content::work::{EntryWork, Reads, entry_work_done, reads_in};
    use crate::library::{OwnerKey, Scope, Section};
    use std::fs;

    let measured = [128, 20_000].map(|count| {
        crate::hermetic::closed::repeatable_uuids(1);
        let name = format!("outside-body-{count}");
        let (home, world) = super::harness::open_fixture(&name, Seed::Campaign);
        let root = home.path().to_owned();
        let app = world.app();
        let campaign = app.campaigns.active_campaign().unwrap();
        let place = |at| campaign.path.join(format!("Notes/Place {at}.md"));
        for at in 1..count {
            fs::write(place(at), format!("The ferry stops here at hour {at}.")).unwrap();
        }
        let path = "Notes/Greybank Ferry.md";
        let ferry = campaign.path.join(path);
        let words = |at| format!("---\ntags: [river]\n---\nThe boat waits at [[Place {at}]].\n");
        fs::write(&ferry, words(1)).unwrap();
        let path_of_guide = "Notes/Place 3.md";
        let guide = place(3);
        let id = uuid::Uuid::from_u128(0xfee1);
        let birds = ["kingfisher", "albatross"];
        let typed = |kind: &str, status: &str, tag: &str, to: usize| {
            let bird = birds[to - 1];
            format!(
                "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: world\nsplat_name: Place 3\n\
                 splat_type: {kind}\nsplat_status: {status}\ntags: [{tag}]\n---\n\n\
                 # Place 3\n\nThe {bird} waits at [[Place {to}]].\n"
            )
        };
        let first = typed("npc", "alive", "watch", 1);
        fs::write(&guide, &first).unwrap();
        let mut shell = Shell::over(app, home, size(px(1200.), px(800.)));
        let check = |shell: &mut Shell, at| {
            shell.expect_index();
            shell.read_app(|app| {
                let index = app.lookup.index().unwrap();
                assert_eq!(index.world_pages().len(), count);
                let note = index.at_path(path).unwrap();
                assert!(
                    index.items[note]
                        .entry
                        .body
                        .contains(&format!("Place {at}"))
                );
                for target in [1, 2] {
                    let dest = index.at_path(&format!("Notes/Place {target}.md")).unwrap();
                    let pages = index.mentions_of(index.items[dest].entry.id);
                    assert_eq!(pages.contains(&note), at == target);
                }
                assert!(app.encounters.searchable_creature("Cinder Wolf"));
                let library = app.library.loaded.as_ref().unwrap();
                let owner = OwnerKey::Campaign(campaign.id);
                assert!(library.file(owner, "Notes/Captain Varra.md").is_some());
                assert!(library.file(owner, path).is_none());
                let rows = app.campaign_content.package_rows();
                let package = rows
                    .iter()
                    .find(|row| row.name == crate::fixtures::MODULE)
                    .unwrap();
                assert!(package.chosen && package.ticked >= 4);
                (package.total, package.ticked, package.required)
            })
        };
        shell.show_page(Page::Library);
        shell.update_app(|app| {
            app.library.choose_scope(Scope::All);
            app.library.choose_section(Section::All);
        });
        let entries = shell.read_app(|app| app.library.found().unwrap().entries());
        assert!(entries > 128);
        let visit = |shell: &mut Shell, guide: Option<(&str, bool)>| {
            let activation = reads_in(&root, || shell.focus_window_again());
            let rows = || entry_work_done()[EntryWork::SearchRow as usize];
            let start = rows();
            let library = reads_in(&root, || shell.show_page(Page::Library));
            let made = rows() - start;
            if let Some((text, fights)) = guide {
                shell.read_app(|app| {
                    assert_eq!(app.encounters.searchable_creature("Place 3"), fights);
                    let library = &app.library;
                    let loaded = library.loaded.as_ref().unwrap();
                    let at = loaded
                        .file(OwnerKey::Campaign(campaign.id), path_of_guide)
                        .unwrap();
                    assert_eq!(loaded.notes[at].text.as_str(), text);
                    assert_eq!(library.found().unwrap().entries(), entries);
                    for query in birds {
                        let found = loaded.index().find(
                            (Scope::All, Section::All),
                            query,
                            &Default::default(),
                        );
                        assert_eq!(found.row_of(at).is_some(), text.contains(query), "{query}");
                    }
                });
            }
            let campaign = reads_in(&root, || shell.show_page(Page::Campaign));
            shell.show_page(Page::Sessions);
            ([activation, library, campaign], made)
        };
        let read = |shell: &mut Shell| visit(shell, None).0;
        visit(&mut shell, Some((&first, false)));
        let choices = check(&mut shell, 1);
        let control = read(&mut shell);
        assert_eq!(
            control,
            [Reads::default(); 3],
            "the unchanged readers stay warm"
        );
        let old = shell.index_generation().unwrap();
        let staged = campaign.path.join("Notes/sync.tmp");
        fs::write(&staged, words(2)).unwrap();
        fs::rename(&staged, &ferry).unwrap();
        let body = read(&mut shell);
        assert_ne!(shell.index_generation(), Some(old));
        assert_eq!(choices, check(&mut shell, 2));
        let updates = [
            ("npc", "alive", "watch"),
            ("npc", "missing", "lost"),
            ("lore", "missing", "lost"),
        ]
        .map(|(kind, status, tag)| {
            let next = typed(kind, status, tag, 2);
            fs::write(&staged, &next).unwrap();
            fs::rename(&staged, &guide).unwrap();
            let work = visit(&mut shell, Some((&next, false)));
            assert_eq!(choices, check(&mut shell, 2));
            shell.read_app(|app| {
                let index = app.lookup.index().unwrap();
                let at = index.position(id).unwrap();
                let note = &index.items[at].entry;
                assert_eq!(crate::world::world_type(note).as_str(), kind);
                assert_eq!(crate::world::status(note), status);
                assert_eq!(crate::world::properties::tags(&note.fields), [tag]);
                for to in [1, 2] {
                    let target = index.at_path(&format!("Notes/Place {to}.md")).unwrap();
                    let pages = index.mentions_of(index.items[target].entry.id);
                    assert_eq!(pages.contains(&at), to == 2);
                }
            });
            work
        });
        fs::write(&ferry, words(2).replace("river", "crossing")).unwrap();
        let tags = read(&mut shell);
        assert_eq!(choices, check(&mut shell, 2));
        shell.read_app(|app| {
            let index = app.lookup.index().unwrap();
            let note = &index.items[index.at_path(path).unwrap()].entry;
            assert_eq!(crate::world::properties::tags(&note.fields), ["crossing"]);
        });
        // Verify the counter on a change the catalogue readers do need.
        if count == 128 {
            fs::write(&ferry, words(2).replace("tags:", "aliases: [Jetty]\ntags:")).unwrap();
            let [encounters, library, campaign] = read(&mut shell);
            assert!(encounters.catalogues > 0 && encounters.notes >= count);
            assert!(library.notes >= count && campaign.notes >= count);
            let required = crate::fixtures::module_entry_id("ash_wraith");
            let linked = first.replace(
                "tags:",
                &format!(
                    "splat_stat_block: '[[Cinder Wolf]]'\nsplat_requires: [{required}]\ntags:"
                ),
            );
            fs::write(&guide, &linked).unwrap();
            visit(&mut shell, Some((&linked, true)));
            let (total, ticked, needed) = choices;
            assert_eq!(check(&mut shell, 2), (total, ticked + 1, needed + 1));
            fs::write(&guide, &first).unwrap();
            visit(&mut shell, Some((&first, false)));
            assert_eq!(check(&mut shell, 2), choices);
        }
        (control, body, updates, tags)
    });
    let [(small, edited_small, ..), (large, edited_large, ..)] = measured;
    assert_eq!(
        [edited_small, edited_large],
        [small, large],
        "extra reads after changing one World note among 128 and 20,000"
    );
    let reads = measured.map(|(_, _, updates, tags)| (updates.map(|(reads, _)| reads), tags));
    let rows = measured.map(|(_, _, updates, _)| updates.map(|(_, rows)| rows));
    eprintln!(
        "First Library All visits after the body, status and tags, and type changed {rows:?}"
    );
    assert_eq!(
        reads,
        [([[Reads::default(); 3]; 3], [Reads::default(); 3]); 2],
        "extra reads after typed body, status and tags, type, and plain tags"
    );
    assert!(
        rows.into_iter().flatten().all(|made| made < 128),
        "first Library All visits {rows:?}"
    );
}

/// A link creates a plain note while the catalogue readers are warm.
#[test]
fn creating_a_plain_link_keeps_the_catalogues() {
    use crate::content::work::{EntryWork, Reads, entry_work_done, reads_in};
    use crate::gui::kit::key_list::take_visits;
    use crate::library::OwnerKey;
    use std::fs;

    let measured = [128, 20_000].map(|count| {
        crate::hermetic::closed::repeatable_uuids(1);
        let name = format!("plain-link-{count}");
        let (home, world) = super::harness::open_fixture(&name, Seed::Campaign);
        let root = home.path().to_owned();
        let app = world.app();
        let campaign = app.campaigns.active_campaign().unwrap();
        for at in 1..count {
            let path = campaign.path.join(format!("Notes/Place {at}.md"));
            fs::write(path, format!("The ferry stops here at hour {at}.")).unwrap();
        }
        let source = "Lore/Journey.md";
        let host = Shell::write_world_entry(&campaign.path, source, "lore", "");
        let mut shell = Shell::over(app, home, size(px(1200.), px(800.)));
        let open = |shell: &mut Shell| {
            shell.show_page(Page::Library);
            shell.show_page(Page::Campaign);
            shell.show_page(Page::World);
            shell.update_app(|app| app.world_page.press_note(host));
            shell.expect_index();
        };
        open(&mut shell);
        assert_eq!(reads_in(&root, || open(&mut shell)), Reads::default());
        let path = "Notes/Oren Vale.md";
        let warning = |shell: &mut Shell, name: &str| {
            shell.update_app(|app| {
                let page = &mut app.encounters;
                page.new_creature();
                page.creature_mut().unwrap().fields.name = name.into();
                let warning = page.creature_name_warning();
                page.creature_mut().unwrap().fields.name.clear();
                page.close_creature();
                warning
            })
        };
        let target = "Oren Vale";
        assert_eq!(warning(&mut shell, target), None);
        shell.click("Text");
        shell.press("ctrl-end");
        shell.insert_text(target);
        shell.press(&"shift-left ".repeat(target.chars().count()));
        shell.press("ctrl-k");
        shell.expect_unclipped("Find a note");
        let rows = || entry_work_done()[EntryWork::SearchRow as usize];
        take_visits();
        let before = rows();
        let start = std::time::Instant::now();
        let create = reads_in(&root, || shell.press("enter"));
        shell.settle();
        let elapsed = start.elapsed();
        let enter = (rows() - before, take_visits());
        let before = rows();
        let drawn = shell.drawn_words();
        let redraw = (rows() - before, take_visits());
        assert!(campaign.path.join(path).is_file());
        shell.expect_index();
        let id = shell.read_app(|app| {
            let index = app.lookup.index().unwrap();
            assert_eq!(index.world_pages().len(), count + 1);
            index.items[index.at_path(path).unwrap()].entry.id
        });
        assert_eq!(shell.selected_world_note(), Some(host));
        let row = shell.expect_unclipped(&format!("id:world-note-{}", id.as_u128() as u64));
        assert!(
            drawn
                .iter()
                .any(|(words, bounds)| words == target && row.contains(&bounds.center())),
            "the new name is on its own row in Places"
        );
        if count == 20_000 {
            shell.capture("world-link__added__1200x800");
        }
        for name in [target, "Notes/Oren Vale"] {
            assert!(
                warning(&mut shell, name)
                    .unwrap()
                    .contains("which one to open")
            );
        }
        assert_eq!(warning(&mut shell, "Low Tide"), None);
        take_visits();
        let before = rows();
        let save = reads_in(&root, || {
            shell.press("ctrl-s");
            shell.click("Search the world");
        });
        shell.settle();
        let saved = (rows() - before, take_visits());
        eprintln!(
            "Places at {count}, Enter {elapsed:?}: {enter:?}, next frame {redraw:?}, save {saved:?}"
        );
        assert!(
            fs::read_to_string(campaign.path.join(source))
                .unwrap()
                .contains("[[Oren Vale]]")
        );
        let library = reads_in(&root, || shell.show_page(Page::Library));
        let campaign_read = reads_in(&root, || shell.show_page(Page::Campaign));
        shell.read_app(|app| {
            let index = app.lookup.index().unwrap();
            assert!(
                index
                    .mentions_of(id)
                    .contains(&index.position(host).unwrap())
            );
            assert!(app.encounters.searchable_creature("Cinder Wolf"));
            let library = app.library.loaded.as_ref().unwrap();
            let owner = OwnerKey::Campaign(campaign.id);
            let at = library.file(owner, source).unwrap();
            assert!(
                library.notes[at].text.contains("[[Oren Vale]]"),
                "the Library shows the saved host"
            );
            assert!(library.file(owner, path).is_none());
            let rows = app.campaign_content.package_rows();
            let package = rows
                .iter()
                .find(|row| row.name == crate::fixtures::MODULE)
                .unwrap();
            assert!(package.chosen && package.ticked >= 4);
        });
        if count == 128 {
            // A second notification before or after creation still reaches all readers.
            for (name, first) in [("Low Tide", true), ("High Tide", false)] {
                let changed = fs::read_to_string(campaign.path.join(source)).unwrap() + name;
                fs::write(campaign.path.join(source), &changed).unwrap();
                let made =
                    crate::world::create_made(&campaign, name, &crate::world::WorldType::NONE, "")
                        .unwrap();
                shell.update(|root, _, _| {
                    let other = || crate::lookup::Changed::note(campaign.id, source);
                    if first {
                        root.app.lookup.files_written(other());
                    }
                    super::links::note_created(root, campaign.id, Ok(made)).unwrap();
                    if !first {
                        root.app.lookup.files_written(other());
                    }
                });
                shell.expect_index();
                shell.show_page(Page::Library);
                shell.read_app(|app| {
                    let index = app.lookup.index().unwrap();
                    assert!(
                        index.items[index.position(host).unwrap()]
                            .entry
                            .body
                            .contains(name)
                    );
                    let loaded = app.library.loaded.as_ref().unwrap();
                    let at = loaded
                        .file(OwnerKey::Campaign(campaign.id), source)
                        .unwrap();
                    assert_eq!(loaded.notes[at].text.as_str(), changed);
                });
                assert!(warning(&mut shell, name).is_some());
            }

            let file = campaign.path.join(source);
            fs::write(
                &file,
                fs::read_to_string(&file).unwrap() + "\n[[Rita Moss]]\n",
            )
            .unwrap();
            shell.reload_index(None);
            let missing = |shell: &mut Shell| {
                shell.read_app(|app| {
                    let entry = (OwnerKey::Campaign(campaign.id), source.to_owned());
                    let loaded = app.library.loaded.as_ref().unwrap();
                    let issues = loaded.issues(app.lookup.index().as_ref());
                    issues.rows.iter().any(|row| {
                        row.file.as_ref() == Some(&entry) && row.words.ends_with("1 broken link")
                    })
                })
            };
            assert!(missing(&mut shell));
            // A link to a new NPC needs one read by each reader. Lookup follows
            // that file without rebuilding the catalogue and answers last.
            let create = |shell: &mut Shell, name| {
                let note =
                    crate::world::create_made(&campaign, name, &crate::world::WorldType::NPC, "")
                        .unwrap();
                shell.update(|root, _, _| {
                    root.app.lookup.hold_reads = true;
                    super::links::note_created(root, campaign.id, Ok(note.clone())).unwrap();
                });
                assert!(shell.update_app(|app| app.lookup.wait_for_load()));
                note
            };
            let before = shell.index_generation();
            let npc = create(&mut shell, "Rita Moss");
            shell.show_page(Page::Campaign);
            shell.expect_campaign_content();
            shell.show_page(Page::Library);
            assert_eq!(shell.library_text(&npc.relative), npc.text());
            assert!(warning(&mut shell, &npc.name).is_some());
            assert!(missing(&mut shell));
            let extra = reads_in(&campaign.path, || {
                shell.update_app(|app| app.lookup.hold_reads = false);
                assert!(!missing(&mut shell), "Journey now reaches Rita");
                shell.show_page(Page::Campaign);
                shell.show_page(Page::Library);
            });
            shell.expect_index();
            assert_ne!(shell.index_generation(), before);
            assert_eq!(shell.library_text(&npc.relative), npc.text());
            // A waiting Library answer must include the next NPC too.
            shell.show_page(Page::Settings);
            let second = create(&mut shell, "Jay Bay");
            shell.update(|root, _, _| {
                let app = &mut root.app;
                app.library.reload(&root.ctx, &app.campaigns);
                app.library.wait_for_load();
                app.lookup.hold_reads = false;
            });
            shell.expect_index();
            assert!(shell.read_app(|app| app.library.loading()));
            let waiting = reads_in(&campaign.path, || shell.show_page(Page::Library));
            assert_eq!(shell.library_text(&second.relative), second.text());
            // Lookup alone follows a new name in that same file.
            let renamed = second.text().replace("Jay Bay", "May Bay");
            assert_ne!(renamed, second.text());
            fs::write(campaign.path.join(&second.relative), &renamed).unwrap();
            shell.update_app(|app| {
                app.lookup
                    .files_written(crate::lookup::Changed::note(campaign.id, &second.relative))
            });
            shell.expect_index();
            assert_eq!(shell.library_text(&second.relative), renamed);
            assert_eq!(
                [extra, waiting],
                [Reads::default(); 2],
                "same NPC, read and queued"
            );
        }
        (
            [create, save, library, campaign_read],
            [enter, redraw, saved],
        )
    });
    let work = measured.map(|(_, work)| work);
    let measured = measured.map(|(reads, _)| reads);
    assert_eq!(
        measured,
        [[Reads::default(); 4]; 2],
        "extra reads after creating a plain note in 128 and 20,000 World notes"
    );
    assert!(
        work.iter()
            .flatten()
            .all(|&(rows, visits)| rows <= 128 && (1..=1024).contains(&visits))
            && work.iter().all(|sample| sample[1].0 == 0),
        "row selections and list visits for Enter, first redraw and save at 128 and 20,000 notes: {work:?}"
    );
}

/// The World reader and Library keep the same words for one typed campaign note.
#[test]
fn a_saved_world_text_reaches_its_library_row() {
    use crate::content::work::{Reads, reads_in};
    use std::fs;

    let mut shell = Shell::new("world-text-to-library", Seed::Campaign);
    let campaign = shell.campaign();
    let source = "Lore/Journey.md";
    let host = shell.world_entry(source, "lore", "");
    let guide = "NPCs/Odo.md";
    let id = shell.flat_note(guide, "splat_type: npc\nsplat_status: alive", "Waits.\n");
    let file = campaign.path.join(source);
    let original = fs::read_to_string(&file).unwrap();
    shell.reload_index(Some(host));
    shell.show_page(Page::Library);
    let read = |shell: &mut Shell| shell.library_text(source);
    assert_eq!(read(&mut shell), original);
    let root = shell.home().to_path_buf();
    let guide_file = campaign.path.join(guide);
    let before = fs::read_to_string(&guide_file).unwrap();
    assert_eq!(shell.library_text(guide), before);
    let reads = reads_in(&root, || {
        shell.show_page(Page::World);
        shell.update_app(|app| app.world_page.press_note(id));
        shell.choose_menu("Change Status", "Dead");
        let change = fs::read_to_string(&guide_file).unwrap();
        assert!(change.contains("splat_status: dead"));
        shell.expect_index();
        let status = shell.library_text(guide);
        shell.click("Undo change to Status");
        assert_eq!(fs::read_to_string(&guide_file).unwrap(), before);
        assert_eq!(shell.library_text(guide), before);
        shell.press("ctrl-shift-z");
        assert_eq!(fs::read_to_string(&guide_file).unwrap(), change);
        let redone = shell.library_text(guide);
        shell.click("Text");
        shell.press("ctrl-end");
        shell.insert_text(" At the crossing.");
        shell.press("ctrl-s");
        shell.click("Search the world");
        shell.show_page(Page::Library);
        let saved = fs::read_to_string(&guide_file).unwrap();
        assert!(saved.contains("At the crossing.") && saved.contains("splat_status: dead"));
        assert_eq!(shell.library_text(guide), saved);
        assert_eq!(read(&mut shell), original);
        assert_eq!(
            status, change,
            "Library missed the status before a text edit"
        );
        assert_eq!(redone, change, "Library missed the redone status");
    });
    assert_eq!(
        reads,
        Reads::default(),
        "Library reread after status and text"
    );
    // The body editor reports a save when it loses focus. A sync can
    // change the campaign after the write and before this notification.
    shell.show_page(Page::World);
    shell.update_app(|app| app.world_page.press_note(host));
    shell.click("Text");
    shell.press("ctrl-end");
    shell.insert_text("Cross at dawn.");
    shell.press("ctrl-s");
    let saved = fs::read_to_string(&file).unwrap();
    assert!(saved.contains("Cross at dawn."));
    assert_eq!(read(&mut shell), original);
    let game = file.with_file_name("Campaign.md");
    let marker = crate::library::note_text("Other", "campaign", Some("other"));
    fs::write(&game, marker).unwrap();
    fs::write(&file, format!("{saved}\nOther campaign.\n")).unwrap();
    shell.click("Search the world");
    assert_eq!(
        read(&mut shell),
        original,
        "a delayed save took another campaign’s words"
    );
    shell.show_page(Page::Library);
    shell.read_app(|app| {
        let loaded = app.library.loaded.as_ref().unwrap();
        let owner = crate::library::OwnerKey::Campaign(campaign.id);
        assert!(
            loaded.file(owner, source).is_none(),
            "the next load leaves the other campaign out"
        );
    });
    fs::remove_file(game).unwrap();
    fs::write(&file, &saved).unwrap();
    shell.focus_window_again();
    shell.reload_index(Some(host));
    assert_eq!(read(&mut shell), saved);

    let mut stale = Vec::new();
    for (state, words) in [
        ("closed", "The ferryman is late."),
        ("open", " One boat remains."),
        ("draft", " The tide turns."),
    ] {
        if state == "open" {
            shell.update_app(|app| app.library.edit_copy(host, Some(campaign.id)));
        }
        let draft = (state == "draft").then(|| read(&mut shell) + "\nMy crossing.");
        if let Some(text) = &draft {
            shell.update_app(|app| app.library.edit_draft(text));
        }
        shell.read_app(|app| {
            assert_eq!(app.library.open_id() == Some(host), state != "closed");
            assert_eq!(app.library.dirty(), draft.is_some());
        });
        shell.show_page(Page::World);
        shell.update_app(|app| app.world_page.press_note(host));
        shell.click("Text");
        shell.press("ctrl-end");
        shell.insert_text(words);
        shell.press("ctrl-s");
        shell.click("Search the world");
        let saved = fs::read_to_string(&file).unwrap();
        assert!(saved.contains(words));
        shell.expect_index();
        shell.read_app(|app| {
            let index = app.lookup.index().unwrap();
            assert!(
                index.items[index.position(host).unwrap()]
                    .entry
                    .body
                    .contains(words)
            );
        });
        shell.show_page(Page::Library);
        let current = if let Some(draft) = draft {
            shell.read_app(|app| {
                assert_eq!(app.library.draft_text(), draft);
                let disk = app.library.disk.as_ref().and_then(|change| change.text());
                disk.is_some_and(|text| **text == saved)
            })
        } else {
            read(&mut shell) == saved
                && (state == "closed"
                    || shell.read_app(|app| {
                        app.library.open_id() == Some(host) && app.library.draft_text() == saved
                    }))
        };
        if !current {
            stale.push(state);
        }
    }
    assert!(
        stale.is_empty(),
        "Library missed the saved World text when {stale:?}"
    );
    let draft = shell.read_app(|app| app.library.draft_text().to_owned());
    let later = fs::read_to_string(&file).unwrap() + "\nAnother boat arrives.\n";
    shell.synced_change_of(source, later.as_bytes(), |root| {
        let index = root.app.lookup.index().unwrap();
        index.items[index.position(host).unwrap()]
            .entry
            .body
            .contains("Another boat arrives")
    });
    shell.read_app(|app| {
        assert_eq!(app.library.draft_text(), draft);
        assert_eq!(
            app.library.disk.as_ref().unwrap().text().unwrap().as_ref(),
            later
        );
    });
    assert_eq!(fs::read_to_string(file).unwrap(), later);
}

/// A sync adds a session and updates an existing rule while the Library is open.
#[test]
fn a_session_scan_keeps_the_library_current() {
    use crate::content::work::{Reads, reads_in};
    use crate::library::OwnerKey;
    use std::fs;

    let mut shell = Shell::new("outside-session-rule", Seed::World);
    let campaign = shell.campaign();
    shell.show_page(Page::Campaign);
    shell.show_page(Page::Library);
    let path = "Notes/Emberfall Rumours.md";
    let file = campaign.path.join(path);
    let saved = fs::read_to_string(&file).unwrap();
    let words = "A ship sails south.";
    let read = |shell: &mut Shell| {
        shell.read_app(|app| {
            let index = app.lookup.index().unwrap();
            let entry = &index.items[index.at_path(path).unwrap()].entry;
            let library = app.library.loaded.as_ref().unwrap();
            let at = library.file(OwnerKey::Campaign(campaign.id), path).unwrap();
            (
                entry.body.contains(words),
                library.notes[at].text.contains(words),
            )
        })
    };
    assert_eq!(read(&mut shell), (false, false));
    fs::write(file, format!("{saved}\n{words}\n")).unwrap();
    let folder = crate::sessions::folder(&campaign).unwrap();
    let id = uuid::Uuid::from_u128(0x5e55_0001);
    let session = format!(
        "---\nsession_id: {id}\nsession_number: 1\nsession_title: Harbour\nsession_date: 2026-01-01\n---\n\nNotes.\n"
    );
    splat_campaign::file_batch::outside::create(folder.join("Harbour.md"), session).unwrap();
    shell.advance_clock(std::time::Duration::from_secs(6));
    shell.settle();
    let after_scan = read(&mut shell);
    let control = reads_in(&campaign.path, || shell.focus_window_again());
    assert_eq!(control, Reads::default(), "the unchanged activation");
    let after_focus = read(&mut shell);
    fs::write(campaign.path.join("Setting.md"), "A frozen sea.").unwrap();
    shell.focus_window_again();
    let after_note = read(&mut shell);
    assert_eq!(
        [after_scan, after_focus, after_note],
        [(true, true); 3],
        "Lookup and the Library after the Session scan, focus and another outside edit"
    );

    // A new plain template changes a preview without replacing the catalogue.
    shell.show_page(Page::Campaign);
    shell.show_page(Page::Library);
    let before = shell.index_generation().unwrap();
    let template = folder.join("Templates/NPC.md");
    splat_campaign::file_batch::outside::create(template, "## Rumour\n").unwrap();
    let preview = reads_in(&campaign.path, || {
        shell.advance_clock(std::time::Duration::from_secs(6));
        shell.settle();
        shell.show_page(Page::Campaign);
    });
    assert_ne!(shell.index_generation(), Some(before));
    assert_eq!(preview, Reads::default(), "the template preview");
}

/// A different scan can update Lookup's stamps before the drafts see an outside edit.
#[test]
fn an_outside_body_edit_still_checks_the_open_and_parked_drafts() {
    use crate::library::OwnerKey;
    use std::fs;

    let mut shell = Shell::new("outside-body-drafts", Seed::World);
    let campaign = shell.campaign();
    shell.show_page(Page::Encounters);
    super::pages::encounters::tests::open_encounter(&mut shell, "Shrine of Cinders");
    shell.replace_in("Encounter name", "My encounter");
    shell.click("Back to encounters");
    shell.show_page(Page::Library);
    let path = "Notes/Emberfall Rumours.md";
    let file = campaign.path.join(path);
    let saved = fs::read_to_string(&file).unwrap();
    let draft = format!("{saved}\nMy rumour.\n");
    shell.update_app(|app| {
        let page = &mut app.library;
        let owner = OwnerKey::Campaign(campaign.id);
        let at = page.loaded.as_ref().unwrap().file(owner, path).unwrap();
        page.edit(at);
        page.edit_draft(&draft);
    });
    let encounter = campaign.path.join("Encounters/Shrine of Cinders.md");
    let changed = fs::read_to_string(&encounter).unwrap() + "\nAnother enemy.\n";
    let other = saved + "\nAnother rumour.\n";
    fs::write(&encounter, &changed).unwrap();
    fs::write(&file, &other).unwrap();
    // A named change updates Lookup in place. A full read also informs
    // the other readers as soon as it accepts a new catalogue.
    let before = shell.index_generation().unwrap();
    shell.update_app(|app| {
        let mut changed = crate::lookup::Changed::note(campaign.id, path);
        changed.add(crate::lookup::Changed::note(
            campaign.id,
            "Encounters/Shrine of Cinders.md",
        ));
        app.lookup.files_written(changed);
    });
    shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        assert!(index.changed_since(before).is_some());
        assert!(
            index.items[index.at_path(path).unwrap()]
                .entry
                .body
                .contains("Another rumour")
        );
    });
    let checked = |shell: &mut Shell| {
        shell.read_app(|app| {
            assert_eq!(app.library.draft_text(), draft);
            let disk = app.library.disk.as_ref().and_then(|change| change.text());
            let mut editors = app.encounters.editors();
            let parked = editors
                .find(|open| open.title().is_some_and(|(_, name)| name == "My encounter"))
                .unwrap();
            (disk.map(|text| text.to_string()), parked.not_saved())
        })
    };
    assert_eq!(checked(&mut shell), (None, false));
    // The only path the new check finds is a healthy plain World note.
    shell.synced_change_of("Setting.md", b"# Setting\nFlying boats.\n", |root| {
        let index = root.app.lookup.index().unwrap();
        index.items[index.at_path("Setting.md").unwrap()]
            .entry
            .body
            .contains("Flying boats")
    });
    assert_eq!(checked(&mut shell), (Some(other.clone()), true));
    assert_eq!(fs::read_to_string(&file).unwrap(), other);
    assert_eq!(fs::read_to_string(encounter).unwrap(), changed);
    // A full load can be the first to see still newer words during this comparison.
    let latest = format!("{other}The scout returns.\n");
    fs::write(&file, &latest).unwrap();
    shell.reload_index(None);
    assert_eq!(checked(&mut shell), (Some(latest.clone()), true));
    assert_eq!(fs::read_to_string(file).unwrap(), latest);
}

/// The second press of a double click acts only on the control that took the first press.
#[test]
fn a_double_click_belongs_to_one_control() {
    let mut shell = Shell::new("one-double-click", Seed::Empty);
    let acts = Rc::new(RefCell::new(Vec::new()));
    let log = acts.clone();
    shell.show_preview(Rc::new(move |_, _, _| {
        let button = |name: &'static str, place| {
            let log = log.clone();
            kit::Button::quiet(place, name).on_click(move |_, window, _| {
                log.borrow_mut().push(name);
                window.refresh();
            })
        };
        let done = |name| log.borrow().contains(&name);
        // An act and its Undo have two ids. Two lines of a list have the id of their place.
        let act = match done("Add") {
            false => button("Add", "add"),
            true => button("Undo", "undo"),
        };
        let line = if done("Take one") {
            "Take two"
        } else {
            "Take one"
        };
        let line = button(line, "line").of_line(line);
        let column = kit::v_flex().child(act).child(line);
        column.child(button("Next", "next")).into_any_element()
    }));
    let mut press = |name: &str| {
        let at = shell.expect_unclipped(name).center();
        let before = acts.borrow().len();
        for count in [1, 2, 3] {
            shell.click_at_count(at, count);
        }
        acts.borrow()[before..].to_vec()
    };
    assert_eq!(press("Add"), ["Add"], "its Undo came there");
    assert_eq!(press("Undo"), ["Undo"; 3], "one control acts on each press");
    assert_eq!(press("Take one"), ["Take one"], "the next line came there");
    assert_eq!(press("Next"), ["Next"; 3], "one control acts on each press");
}

#[test]
fn restore_only_a_window_the_dm_can_use() {
    let rect = |x, y, w, h| gpui::Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
    let displays = [rect(0., 0., 1920., 1080.), rect(-1920., 0., 1920., 1080.)];
    for (x, y, usable) in [
        (1850., 0., false),
        (30., -90., false),
        (30., 900., false),
        (-1840., 80., true),
        (-600., 50., true),
        (300., 80., true),
        (1300., 0., false),
        (0., 720., false),
    ] {
        let window = rect(x, y, 1200., 800.);
        assert_eq!(
            super::can_restore(window, displays.into_iter()),
            usable,
            "{x}, {y}"
        );
    }
}

#[test]
fn a_draft_fault_names_the_file_and_the_safe_step() {
    let mut shell = Shell::small("gpui-shell", Seed::Campaign);
    super::pages::encounters::tests::ready(&mut shell);
    shell.capture("gpui-shell__01-encounters__960x640");
    let path = shell.read_app(|app| app.ui_store.draft_path(None).unwrap());
    std::fs::write(&path, "incomplete draft").unwrap();
    let mut shell = shell.restart("gpui-shell", Exit::Crash);
    shell.click("Draft not read");
    shell.expect_words("Drafts for Settings");
    shell.expect_unclipped("Copy global draft path");
    shell.click("Copy global draft path");
    assert_eq!(shell.clipboard_text().as_deref(), path.to_str());
    shell.expect_contains("reopen Splat");
    shell.capture("gpui-shell__02-draft-not-read__960x640");
    shell.press("escape");

    // A write that fails too makes it unsafe to advise a restart.
    shell.block_campaign_drafts();
    shell.click_through(&["Session", "id:session-empty-new"]);
    shell.type_in("Session title", "Bridge night");
    shell.update_and_notify(|root| root.checkpoint());
    shell.click("Draft not saved");
    assert!(shell.has_text(|s| s.contains("Keep Splat open") && s.contains("retries")));
    assert!(!shell.has_text(|s| s.contains("reopen Splat")));
    let (advice, edge) = (
        shell.read_app(|app| app.recovery.advice()),
        shell.read_root_window(super::SplatRoot::rail_width),
    );
    let words = shell.text_bounds(|line| line == advice).unwrap();
    assert!(words.right() > edge && words.right() <= px(960.) && words.bottom() <= px(640.));
    shell.capture("gpui-shell__03-draft-errors__960x640");
    let file = format!("drafts-{}.json", shell.campaign().id);
    shell.press("end");
    shell.expect_unclipped("Copy campaign draft path");
    shell.click("Copy campaign draft path");
    assert!(shell.clipboard_text().unwrap().ends_with(&file));
    shell.press("escape");
    assert!(shell.has_text(|s| s.contains("drafts.json") && s.contains(&file)));

    let blocked = shell.read_app(|app| app.ui_store.draft_path(app.campaigns.active_id()).unwrap());
    std::fs::remove_dir(blocked).unwrap();
    shell.update_and_notify(|root| root.checkpoint());
    shell.click("Draft not read");
    shell.expect_contains("reopen Splat");
    assert!(!shell.has_text(|s| s.contains(&file)));
    assert_eq!(std::fs::read_to_string(path).unwrap(), "incomplete draft");
}

#[test]
fn window_settings_retry_without_a_page_change() {
    let mut shell = Shell::new("window-settings-retry", Seed::Campaign);
    let path = shell.home().join("unavailable.json");
    std::fs::create_dir(&path).unwrap();
    shell.update_and_notify(|root| root.app.ui_store = crate::ui_state::Store::at(path.clone()));
    let retry = |shell: &mut Shell| {
        shell.update_and_notify(|root| {
            let expired = std::time::Instant::now() - std::time::Duration::from_secs(6);
            root.state_retry = Some(expired);
        })
    };
    retry(&mut shell);
    shell.expect_words("Window layout not saved");
    std::fs::remove_dir(&path).unwrap();
    retry(&mut shell);
    assert!(!shell.shows_text("Window layout not saved"));
    let page = shell.page();
    assert_eq!(
        crate::ui_state::Store::at(path).load().page.as_deref(),
        Some(page.name())
    );
}

/// With no campaign, with none open, and with an empty one, a page says what it is for and
/// offers its first step.
#[test]
fn each_page_says_what_it_is_for() {
    const PAGES: [Page; 7] = [
        Page::Encounters,
        Page::Screen,
        Page::Sessions,
        Page::Timeline,
        Page::World,
        Page::Party,
        Page::Campaign,
    ];
    fn says(shell: &mut Shell, page: Page, step: &str) {
        shell.show_page(page);
        // Before the first campaign each page is one start page.
        let first = shell.read_app(|app| app.campaigns.all().is_empty());
        let purpose = match first {
            true => "Prepare sessions, run fights and keep your world in one place.".to_owned(),
            false => page.says(None),
        };
        assert!(
            shell.has_text(|text| text.starts_with(&*purpose)),
            "{page:?}: {:?}",
            shell.texts()
        );
        shell.expect_unclipped(step);
        let shown = if first { Page::Campaign } else { page };
        assert_eq!(shell.accessible("Button", shown.name())["selected"], true);
        if shown != page {
            assert_eq!(shell.accessible("Button", page.name())["selected"], false);
        }
    }
    for (w, h) in [super::WINDOW_MIN_SIZE, super::WINDOW_SIZE] {
        let mut shell = Shell::sized("gpui-empty", Seed::Empty, w, h);
        shell.screen_reader();
        assert_eq!(shell.page(), Page::Encounters, "a first launch");
        for page in PAGES {
            says(&mut shell, page, "id:no-campaign-library");
        }
        shell.expect_unclipped("Create campaign");
        assert!(shell.has_text(|text| text == "Welcome to Splat"));
        shell.capture(&format!("gpui-empty__01-campaign-no-campaign__{w}x{h}"));
        shell.show_page(Page::Encounters);
        shell.type_in("Campaign name", "East Hill");
        shell.click("Look at the Library first");
        shell.wait_until("the Library is read", |root| root.app.library.settled());
        for (key, page) in [
            ("alt-left", Page::Encounters),
            ("alt-right", Page::Library),
            ("alt-left", Page::Encounters),
        ] {
            shell.press(key);
            assert_eq!(shell.page(), page, "{key}");
            let library = shell.accessible("Button", "Library");
            assert_eq!(library["selected"], page == Page::Library, "{key}");
        }
        assert!(shell.read_app(|app| app.campaigns.form_words().0 == "East Hill"));

        let mut shell = Shell::sized("gpui-none-open", Seed::Campaign, w, h);
        shell.screen_reader();
        shell.update_app(|app| app.campaigns.choose(None));
        for page in PAGES {
            says(&mut shell, page, "id:no-campaign-library");
        }
        // The Library works without a campaign, so its empty reader says what a campaign adds.
        shell.show_page(Page::Library);
        shell.expect_contains("Open a campaign to make NPC notes or use entries in a fight.");
        shell.expect_unclipped("id:library-no-campaign");
        shell.show_page(Page::World);
        shell.capture(&format!("gpui-none-open__01-campaigns__{w}x{h}"));
        let name = shell.read_app(|app| app.campaigns.labeled_campaigns().next().unwrap().1);
        shell.click(&format!("Open {name}"));
        assert_eq!(shell.page(), Page::World, "a press opens it on this page");
        assert!(shell.read_app(|app| app.campaigns.active_id().is_some()));

        let mut shell = Shell::sized("gpui-empty-pages", Seed::Campaign, w, h);
        shell.screen_reader();
        shell.expect_index();
        let new_world = format!("New {}", super::icons::DOWN);
        for (page, first, primary) in [
            (Page::Sessions, "id:session-empty-new", "New session…"),
            (Page::Timeline, "Start Day 1", "Start Day 1"),
            (Page::World, "id:world-empty-new-0", new_world.as_str()),
        ] {
            says(&mut shell, page, first);
            shell.expect_primary(primary);
            let slug = page.name().to_lowercase();
            shell.capture(&format!("gpui-empty-pages__01-{slug}__{w}x{h}"));
        }
    }
}

#[test]
fn the_rail_and_the_tabs_change_the_page() {
    let mut shell = Shell::new("gpui-rail", Seed::Campaign);
    for (at, (word, page)) in [
        ("DM screen", Page::Screen),
        ("Encounters", Page::Encounters),
        ("Session", Page::Sessions),
        ("Timeline", Page::Timeline),
        ("World", Page::World),
        ("Party", Page::Party),
        ("Library", Page::Library),
        ("Campaign", Page::Campaign),
    ]
    .into_iter()
    .enumerate()
    {
        shell.click(word);
        assert_eq!(shell.page(), page, "after {word}");
        assert!(
            shell.read_root_window(|root, window, cx| root.focus.contains_focused(window, cx)),
            "{word} gives its page the keyboard"
        );
        if page == Page::Encounters {
            let at = |shell: &mut Shell| {
                shell.read(|root| root.pages.encounters.list.keys.active(usize::MAX).unwrap())
            };
            let before = at(&mut shell);
            shell.press("up");
            assert!(at(&mut shell) < before);
            shell.press("down");
            assert_eq!(at(&mut shell), before);
            shell.expect_unclipped("Keyboard row");
            shell.capture("gpui-rail__02-encounter-keys__1200x800");
            shell.press("enter");
            assert_eq!(
                shell.read_app(|app| app.encounters.draft_name()).as_deref(),
                Some("Shrine of Cinders")
            );
            shell.click("Back to encounters");
        }
        shell.press("ctrl-,");
        assert_eq!(shell.page(), Page::Settings);
        if at == 0 {
            shell.press("right");
            assert!(shell.read_app(|app| app.settings_tab == SettingsTab::Recording));
            shell.press("ctrl-alt-4 ctrl-,");
            shell.expect_focus("Recording and processing");
            shell.press("left");
            assert!(shell.read_app(|app| app.settings_tab == SettingsTab::Account));
        }
        shell.press(&format!("ctrl-alt-{}", at + 1));
        assert_eq!(shell.page(), page, "keys follow rail order");
    }
    // A press hides the hint of the rail item until the pointer comes back.
    let hint = "Go to Timeline (Ctrl+Alt+4)";
    let timeline = shell.expect_unclipped("id:nav-Timeline").center();
    shell.hint_at(timeline, hint);
    shell.click("id:nav-Timeline");
    let near = pointer::hover(point(timeline.x + px(3.), timeline.y));
    shell.pointer_batch(vec![near]);
    shell.wait(std::time::Duration::from_secs(1));
    assert!(!shell.shows_text(hint), "the hint covers the page");
    let world = shell.expect_unclipped("id:nav-World").center();
    shell.hint_at(world, "Go to World (Ctrl+Alt+5)");
    shell.hint_at(timeline, hint);
    assert!(shell.shows_text(hint), "the whole hint");
    let tab = |shell: &mut Shell| shell.read_app(|app| app.settings_tab);
    shell.click("Settings");
    shell.expect_words("Sample row 1");
    shell.click_through(&["Scrolling speed", "8×"]);
    let eight = crate::touchpad::TouchpadSpeed::Eight;
    for via in ["rail", "ctrl-,", "alt-left", "back"] {
        shell.click("Timeline");
        match via {
            "rail" => shell.click("Settings"),
            "back" => shell.click("id:nav-back"),
            key => shell.press(key),
        }
        shell.expect_focus("Scrolling speed");
        assert!(shell.read_app(|app| app.touchpad_speed) == eight);
    }
    // The speed is a choice in the page, not a row of tabs.
    shell.press("ctrl-shift-tab");
    assert!(tab(&mut shell) == SettingsTab::Recording);
    shell.click("Campaigns and account");
    shell.press("tab ctrl-tab ctrl-tab");
    assert!(tab(&mut shell) == SettingsTab::Account);
    shell.press("ctrl-k ctrl-tab");
    assert!(tab(&mut shell) == SettingsTab::Account && shell.lookup_open());
    shell.press("escape");
    shell.capture("gpui-rail__01-settings-touchpad__1200x800");

    // The speed moves a touchpad's scroll, not a wheel's lines or a zoom.
    let handle = gpui::ScrollHandle::new();
    let column = handle.clone();
    shell.show_preview(Rc::new(move |_, _, _| {
        let rows = gpui::div().h(px(4000.));
        let column = kit::scroll_column("touchpad-column", rows).tracked(&column);
        kit::target(gpui::div().size_full().child(column), "touchpad-column").into_any_element()
    }));
    let at = shell
        .expect_bounds("touchpad-column", "the column")
        .center();
    let moved = |shell: &mut Shell, delta, modifiers| {
        let before = handle.offset().y;
        shell.scroll(at, delta, modifiers);
        before - handle.offset().y
    };
    let touchpad = ScrollDelta::Pixels(point(px(0.), px(-10.)));
    let wheel = ScrollDelta::Lines(point(0., -1.));
    let none = Modifiers::default();
    assert_eq!(moved(&mut shell, touchpad, none), px(80.));
    assert_eq!(moved(&mut shell, touchpad, Modifiers::control()), px(10.));
    let lines = moved(&mut shell, wheel, none);
    shell.update_app(|app| app.touchpad_speed = crate::touchpad::TouchpadSpeed::One);
    assert_eq!(moved(&mut shell, wheel, none), lines);
    assert_eq!(moved(&mut shell, touchpad, none), px(10.));
}

/// Faults and drafts can fill the rail; its controls and the microphone warning stay in place.
#[test]
fn the_rail_shows_every_fault_and_draft() {
    let space = super::harness::layouts("shell-statuses", Seed::Campaign, |shell| {
        shell.block_campaign_drafts();
        super::pages::sessions::tests::new_session_on_page(shell, "The crossing");
        shell.update_app(|app| app.processing.simulate_input("table.mic"));
        shell.click_through(&["Record this session", "Start recording"]);
        shell.press("ctrl-n");
        shell.type_in("Session title", "Bridge night");
        shell.update_app(|app| {
            let silent = crate::recording::Health::Silent;
            app.sessions.simulate_recorder_health(silent)
        });
        shell.click_through(&["Party", "id:party-add"]);
        shell.type_in("Name", "Taryn");
        shell.click("Library");
        super::pages::library::tests::loaded(shell);
        super::pages::library::tests::manage_packages(shell);
        shell.type_in("Package folder", "Sources/Weather");
        shell.press("escape");
        shell.update_and_notify(|root| {
            let app = &mut root.app;
            let path = app.timeline.path().expect("the campaign's Timeline");
            std::fs::write(path, "---\ntimeline_version: 1\ntimeline: []\n---\n").unwrap();
            app.timeline.read_if_changed();
            app.party.reader.simulate_connection(false);
            app.party.sync_stopped = true;
            root.checkpoint();
        });
        let fixed = |shell: &mut Shell| {
            ["Recording silence", "id:nav-lookup", "id:nav-settings"]
                .map(|name| shell.expect_unclipped(name))
        };
        let [live, lookup, settings] = fixed(shell);
        shell.expect_contains("0:00 · Check mute");
        assert!(
            live.bottom() < lookup.top(),
            "the recording stays over Lookup"
        );
        let fault = shell.expect_bounds("Timeline not readable", "an unsupported file");
        let drafts = shell.expect_bounds(DRAFTS, "the drafts menu");
        assert!(fault.bottom() <= drafts.top());
        shell.capture_step("shell-statuses__01");
        shell.scroll(
            point(fault.center().x, (live.bottom() + lookup.top()) / 2.),
            ScrollDelta::Lines(point(0., -10.)),
            Modifiers::default(),
        );
        assert!(shell.expect_unclipped(DRAFTS).bottom() <= lookup.top());
        assert_eq!(fixed(shell), [live, lookup, settings]);
        let space = busy_rail(shell);
        shell.click("Timeline not readable");
        assert_eq!(shell.page(), Page::Timeline);
        shell.click("Draft not saved");
        shell.expect_unclipped("Copy campaign draft path");
        shell.expect_contains("Keep Splat open");
        shell.expect_words("“Taryn” in Party has unsaved changes.");
        shell.expect_words("“Sources/Weather” in Library has unsaved changes.");
        assert!(!shell.has_text(|line| line.contains("Closing stops")));
        shell.capture_step("shell-statuses__02-draft");
        shell.press("escape");
        shell.expect_unclipped("Recording silence");
        shell.press("ctrl-q");
        shell.expect_contains("Closing stops the recording.");
        space
    });
    let pages = space.map(|(size, _)| *size);
    assert!(pages.minimum.height >= super::theme::MIN_TARGET);
    assert!(pages.minimum.height < pages.narrow.height);
    assert_eq!(pages.compact.height, pages.desktop.height);
    assert!(pages.compact.width < pages.desktop.width);
    assert_eq!(pages.desktop, pages.full_4k);
    let notices = space.map(|(_, whole)| *whole);
    assert!(notices.minimum > 0 && notices.minimum < notices.compact);
    assert!(notices.compact <= notices.desktop);
    for whole in [
        notices.compact,
        notices.narrow,
        notices.desktop,
        notices.tall,
        notices.full_4k,
    ] {
        assert_eq!(whole, 5, "all five notices fit without scrolling");
    }
}

/// Both fixed links can appear during a silent recording. The notices still have a full target.
fn busy_rail(shell: &mut Shell) -> (gpui::Size<gpui::Pixels>, usize) {
    use splat::character::campaign_package::{Move, Proposal};
    let page = shell.expect_unclipped("id:nav-Library");
    let undone = Rc::new(Cell::new(false));
    shell.update_and_notify(|root| {
        let app = &mut root.app;
        let row = Proposal::for_tests("Rod", "Rod", "item", Move::Forget, None);
        app.campaign_content.review.rows = [row].into();
        change(&mut app.library.acts, "first", undone.clone());
        app.library.acts.say("second", "Updated another entry.");
    });
    shell.settle();
    let review = "1 to review";
    let recent = "Recent actions";
    let link = shell.expect_unclipped(review);
    let live = shell.expect_unclipped("Recording silence");
    let history = shell.expect_unclipped(recent);
    assert_eq!(shell.expect_unclipped("id:nav-Library"), page);
    assert!(link.bottom() <= live.top());
    assert!(history.bottom() <= shell.expect_unclipped("id:nav-lookup").top());
    shell.expect_contains("0:00 · Check mute");
    shell.expect_unclipped("Window results");
    shell.expect_no_target("Undo the change", "the older action starts folded");
    let (draft, view) = Query::from(DRAFTS).control();
    assert!(
        view.size.height >= draft.size.height,
        "{draft:?} in {view:?}"
    );
    shell.turn_wheel(view.center(), -500.);
    let draft = shell.expect_unclipped(DRAFTS);
    assert!(live.bottom() <= draft.top() && draft.bottom() <= history.top());
    shell.capture_layout("shell-statuses-busy");
    let whole = [
        "Rolls offline",
        "Draft not saved",
        "Timeline not readable",
        "Sync paused",
        DRAFTS,
    ]
    .into_iter()
    .filter(|name| {
        let (bounds, view) = Query::from(*name).control();
        bounds.intersect(&view) == bounds
    })
    .count();
    let keyboard = shell.size().height == px(super::WINDOW_MIN_SIZE.1);
    if keyboard {
        shell.click_at(draft.center());
        shell.expect_unclipped(Query::menu("Taryn · Party"));
        shell.press("escape");
        shell.turn_wheel(view.center(), 500.);
        shell.tab_into(review, 80);
        shell.expect_focus(review);
        shell.tab_into(DRAFTS, 12);
        shell.expect_focus(DRAFTS);
        shell.press("enter");
        shell.expect_unclipped(Query::menu("Taryn · Party"));
        shell.press("escape");
        shell.tab_into(recent, 4);
        shell.expect_focus(recent);
        shell.press("enter");
    } else {
        shell.click_at(history.center());
    }
    shell.expect_unclipped("Undo the change");
    shell.click("Undo the change");
    assert!(undone.get());
    assert_eq!(shell.expect_unclipped(recent), history);
    assert_eq!(shell.expect_unclipped(review), link);
    if keyboard {
        shell.tab_into(review, 80);
        shell.expect_focus(review);
        shell.press("enter");
    } else {
        shell.click_at(link.center());
    }
    assert_eq!(shell.page(), Page::Campaign);
    assert!(shell.read_app(|app| app.campaign_tab() == CampaignTab::Packages));
    (page.size, whole)
}

/// The usual keys show, a group opens on demand, and the filter finds any key.
#[test]
fn the_keys_panel_reads_by_keyboard() {
    const PANE: &str = "Go to the next pane, where the keyboard was";
    let mut setup = Shell::small("setup-keys", Seed::Empty);
    setup.press("f1");
    assert!(setup.shows_text("Everyday keys") && !setup.shows_text("In a roster or group"));
    let mut shell = Shell::new("shell-keys", Seed::Campaign);
    shell.click("Library");
    let copied = gpui::ClipboardItem::new_string("Copied notes".into());
    shell.update(move |_, _, cx| cx.write_to_clipboard(copied));
    shell.press("f1");
    let open = |shell: &mut Shell| shell.read_window(super::keys::open);
    let scroll = shell
        .read_window(kit::menu::layer_scroll)
        .expect("the panel is open");
    let at = || -scroll.offset().y;
    assert!(shell.shows_text("In the Library list") && !shell.shows_text(PANE));
    shell.capture("gpui-keys__01-panel__1200x800");
    shell.click_through(&["id:keys-On every page", "id:keys-In a note"]);
    assert!(shell.shows_text(PANE));
    let most = scroll.max_offset().y;
    assert!(most > px(0.));
    shell.click("Find a key");
    shell.press("pageup pageup");
    assert_eq!(at(), px(0.));
    shell.press("down");
    assert!(at() > px(0.));
    shell.press("up");
    assert_eq!(at(), px(0.));
    shell.press("pagedown pagedown pagedown");
    assert_eq!(at(), most);
    // Reading must not press a button, even after Tab once gave it the keyboard.
    let address = |shell: &mut Shell| {
        let page = super::keys::issue_page();
        shell.has_text(|text| text.contains(&page))
    };
    for (keys, name) in [
        ("shift-tab", "Copy system details"),
        ("shift-tab shift-tab", "Report a problem"),
    ] {
        // Enter in the filter does nothing.
        shell.press("enter");
        shell.press(keys);
        shell.expect_focus(name);
        shell.press("pageup pageup pageup");
        assert_eq!(at(), px(0.), "{name}");
        // The end shows the address, if a press asked for it.
        shell.press("enter space pagedown pagedown pagedown");
        assert_eq!(at(), most, "{name}");
        assert_eq!(shell.clipboard_text().as_deref(), Some("Copied notes"));
        assert!(!address(&mut shell), "{name}");
        // The filter is the first stop again.
        shell.press("tab");
    }
    shell.press("shift-tab enter");
    assert_eq!(shell.clipboard_text(), Some(super::keys::system_words()));
    assert!(!address(&mut shell));
    shell.press("shift-tab enter");
    assert!(address(&mut shell), "it scrolls into view");
    shell.click("Find a key");
    shell.type_text("canvas zoom");
    shell.expect_contains("Restore text size or canvas zoom to 100%");
    shell.press("escape");
    shell.type_text("next pane");
    assert!(shell.shows_text(PANE) && !shell.shows_text("Go to Encounters"));
    shell.capture("gpui-keys__02-filter__1200x800");
    shell.type_text("zz");
    shell.expect_words("No key has these words.");
    shell.press("escape");
    assert!(open(&mut shell) && shell.shows_text("Go to Encounters"));
    shell.press("escape");
    assert!(!open(&mut shell));
    // A page's key goes there from the panel.
    shell.press("f1 ctrl-alt-2");
    assert!(!open(&mut shell) && shell.page() == Page::Encounters);
    // The longest key has one line.
    shell.click("DM screen");
    shell.press("f1");
    let key = "Ctrl+Shift+PageDown";
    let at = shell.text_bounds(|words| words.ends_with(key));
    let long =
        shell.read_window(|window, _| kit::measure::width(window, super::theme::Type::Strong, key));
    let at = at.expect("the key of the next section");
    assert!(long <= at.size.width, "{long:?} in {at:?}");
    // The widest keys of one line stand clear of what they do.
    let key = "Ctrl+Tab or Ctrl+Shift+Tab";
    let at = shell.text_bounds(|words| words.ends_with(key));
    let at = at.expect("the keys of the next tab");
    let act = shell.text_bounds(|words| words.ends_with("Next tab; with Shift, the previous tab"));
    let act = act.expect("what the keys do");
    let long =
        shell.read_window(|window, _| kit::measure::width(window, super::theme::Type::Strong, key));
    assert!(
        at.left() + long + super::theme::S <= act.left() + px(1.),
        "{long:?} {at:?} {act:?}"
    );
}

/// A larger window shows more of the keys without a scroll, and never cuts the filter.
#[test]
fn the_keys_and_settings_layout() {
    let hidden = super::harness::layouts("gpui-keys-layout", Seed::Campaign, |shell| {
        shell.click("Library");
        shell.press("f1");
        shell.expect_unclipped("Find a key");
        shell.capture_layout("gpui-keys");
        let scroll = shell.read_window(kit::menu::layer_scroll).unwrap();
        shell.press("escape");
        shell.click("Settings");
        shell.expect_unclipped("Text size");
        shell.expect_contains("On a canvas, all three keys zoom the board.");
        shell.capture_layout("settings-text-size");
        shell.click("Recording and processing");
        shell.expect_unclipped("Speech API key");
        let refresh = shell.expect_unclipped("id:recording-refresh").center().y;
        let title = shell.text_bounds(|words| words == "Recording").unwrap();
        assert!((title.center().y - refresh).abs() <= px(1.), "one line");
        assert_eq!(title.left(), shell.expect_unclipped("Page header").left());
        if shell.size().width >= px(1920.) {
            shell.expect_unclipped("First pass: clean and mark");
            let second = "Second pass: check and summarize";
            let second = shell.expect_bounds(second, "the last text").bottom();
            assert!(shell.expect_unclipped("Saved keys").top() < second);
        }
        shell.capture_layout("settings-recording-services");
        if shell.size().width >= px(1920.) {
            shell.type_in("First pass: clean and mark", " Keep the rhymes.");
            shell.resize(960., 640.);
            shell.expect_bounds(
                "First pass: clean and mark",
                "the words of the DM stay open",
            );
        }
        scroll.max_offset().y
    });
    assert!(hidden.minimum >= hidden.compact && hidden.compact >= hidden.desktop);
    assert_eq!(hidden.desktop, px(0.), "all the open groups show");
}

/// One setting changes every size together, and a press lands where the DM sees its control.
#[test]
fn the_text_size_changes_the_whole_window() {
    use crate::text_size::TextSize;
    const NAME: &str = "text-size";
    let room = |width: f32, height: f32| gpui::size(px(width), px(height));
    let mut shell = Shell::sized(NAME, Seed::Campaign, 1920.0, 1080.0);
    shell.click_through(&["Settings", "Text size", "150%"]);
    assert_eq!(shell.size(), room(1280.0, 720.0));
    shell.capture("text-size__01-settings-150__1920x1080");
    shell.click_on_screen("Encounters");
    assert_eq!(shell.page(), Page::Encounters);
    shell.capture("text-size__02-encounters-150__1920x1080");
    let mut shell = shell.restart(NAME, Exit::Quit);
    assert_eq!(shell.size(), room(1280.0, 720.0), "after a restart");
    let size = |shell: &mut Shell| shell.read_app(|app| app.text_size);
    shell.press("ctrl-=");
    assert_eq!(size(&mut shell), TextSize::Largest);
    shell.press("ctrl--");
    assert_eq!(size(&mut shell), TextSize::Larger);
    shell.press("ctrl-0");
    assert_eq!(shell.size(), room(1920.0, 1080.0));
    shell.press("ctrl-=");
    assert_eq!(size(&mut shell), TextSize::Large);

    // A small window keeps the least room, and says so.
    let mut shell = Shell::new("text-size-small", Seed::Campaign);
    shell.click("Settings");
    shell.press("ctrl-= ctrl-= ctrl-=");
    assert_eq!(shell.size(), room(960.0, 640.0));
    shell.expect_contains("This window has room for 125%.");
    shell.capture("text-size__03-settings-limited__1200x800");
}

#[test]
fn the_global_keys_open_and_close_panels() {
    let mut setup = Shell::small("setup-notes", Seed::Empty);
    setup.click("Library");
    // Each `Create campaign…` leads to the start page, which has the form.
    setup.expect_contains("Create a campaign or add a package to create and copy entries.");
    setup.click("id:library-no-campaign");
    setup.expect_unclipped("Campaign name");
    assert!(setup.has_text(|text| text == "Welcome to Splat"));
    setup.click("Library");
    // The panel says what notes need, on the page where the DM is. A second press closes it.
    setup.press("ctrl-j");
    setup.expect_words("Notes belong to a campaign.");
    assert!(setup.page() == Page::Library && setup.notes_open());
    setup.press("ctrl-j");
    assert!(setup.page() == Page::Library && !setup.notes_open());
    setup.press("ctrl-j");
    setup.click("id:notes-panel-campaign");
    assert!(setup.page() == Page::Encounters && !setup.notes_open());
    setup.expect_unclipped("Campaign name");
    setup.show_page(Page::Sessions);
    setup.press("ctrl-j");
    setup.type_text("East Hill");
    setup.click("Connect to D&D Beyond…");
    setup.expect_unclipped("Paste sign-in cookie");
    setup.press("alt-left");
    assert!(setup.page() == Page::Sessions && !setup.notes_open());
    assert!(setup.read_app(|app| app.campaigns.form_words().0 == "East Hill"));

    let mut closed = Shell::small("gpui-keys", Seed::Campaign);
    closed.click_through(&[SWITCHER, "Close campaign", "Library"]);
    closed.press("ctrl-j");
    closed.capture("gpui-keys__01-notes-with-no-campaign__960x640");
    closed.click_through(&["id:notes-panel-campaign", EMBERFALL]);
    assert!(closed.page() == Page::Library && closed.notes_open());
    assert_eq!(closed.campaign().name, EMBERFALL);
    closed.expect_words("No session yet.");

    let mut shell = Shell::new("gpui-keys", Seed::Campaign);
    let keys_open = |shell: &mut Shell| shell.read_window(super::keys::open);
    shell.click("Library");
    for key in ["ctrl-j", "ctrl-t"] {
        let open = |shell: &mut Shell| match key {
            "ctrl-j" => shell.notes_open(),
            _ => shell.trackers_open(),
        };
        for expected in [true, false] {
            shell.key_down(key);
            assert_eq!(open(&mut shell), expected, "{key} after release");
            shell.key_down(key);
            assert_eq!(open(&mut shell), expected, "{key} without release");
            shell.repeat_key(key);
            assert_eq!(open(&mut shell), expected, "{key} on an OS repeat");
            shell.key_up(key);
        }
    }
    shell.press("ctrl-k");
    assert!(shell.lookup_open());
    shell.press("escape ctrl-j");
    assert!(shell.notes_open() && !shell.lookup_open());
    // Lookup takes the notes' place, and they come back when it closes.
    shell.press("ctrl-k");
    assert!(shell.lookup_open() && !shell.notes_open());
    shell.expect_unclipped("Notes (waiting)");
    shell.press("escape");
    assert!(shell.notes_open() && !shell.lookup_open());
    shell.press("ctrl-j");
    shell.click_through(&["Session", "id:session-empty-new", "Session title"]);
    shell.type_text("Ash night");
    shell.press("enter");
    shell.wait_until("the session is made", |root| {
        !root.app.sessions.gv_form_open() && root.app.sessions.gv_selected().is_some()
    });
    shell.click("Encounters");
    // The keyboard goes back to the words that the DM left, also after Lookup took the place of Notes.
    let search = "Search encounters, groups and fights by name";
    for keys in [
        "ctrl-j ctrl-j",
        "ctrl-j ctrl-w",
        "ctrl-j ctrl-k escape ctrl-j",
    ] {
        shell.click(search);
        shell.press(keys);
        assert!(!shell.notes_open(), "{keys}");
        shell.expect_focus(search);
    }
    shell.press("ctrl-j");
    shell.type_in("Note text", "Ash");
    shell.press("f1");
    assert!(shell.shows_text("In a note"));
    shell.press("escape");
    // The link picker takes its own Escape, and a closed editor leaves the keys working.
    shell.type_text(" /");
    shell.expect_bounds("Link picker", "the picker is open");
    shell.press("escape");
    shell.expect_no_target("Link picker", "Escape closed the picker");
    assert!(shell.notes_open());
    shell.press("ctrl-j ctrl-k");
    assert!(shell.lookup_open() && !shell.notes_open());
    // The Keys panel takes the keyboard from a field and gives it back.
    shell.type_text("Ash");
    shell.press("f1");
    shell.type_text("zz");
    assert_eq!(shell.lookup_query(), "Ash");
    shell.press("escape escape");
    assert!(!keys_open(&mut shell));
    shell.type_text("y");
    assert_eq!(shell.lookup_query(), "Ashy");
    shell.press("escape");
    for (page, action) in [
        ("Library", "Open the entry"),
        ("Session", "Show or hide the session list"),
    ] {
        shell.click(page);
        shell.press("f1");
        assert!(shell.shows_text(action), "Keys on {page}");
        shell.press("f1");
        assert!(!keys_open(&mut shell));
    }
    // Escape clears the search, leaves the field, then closes Lookup.
    shell.click("Library");
    shell.press("ctrl-k");
    shell.type_in("id:library-search", "dragon");
    shell.press("escape");
    assert!(shell.library_search().is_empty() && shell.lookup_open());
    shell.press("escape escape");
    assert!(!shell.lookup_open());
    // Ctrl+Tab steps the tabs of the page from a field that is in no pane with tabs.
    shell.type_in("id:library-search", "Captain Varra");
    let varra = shell.target_starting("Captain Varra · ");
    shell.click_through(&[&varra, "id:library-search"]);
    for (key, source) in [("ctrl-tab", true), ("ctrl-shift-tab", false)] {
        shell.click("id:library-search");
        shell.expect_focus("Search the Library");
        assert_eq!(shell.library_source_open(), !source, "before {key}");
        shell.press(key);
        assert_eq!(shell.library_source_open(), source, "{key}");
    }
    // Report a problem never replaces the words the DM copied.
    shell.click("id:library-search");
    shell.press("ctrl-,");
    let failing = gpui::ClipboardItem::new_string("Failing words".into());
    shell.update(move |_, _, cx| cx.write_to_clipboard(failing));
    let page = super::keys::issue_page();
    assert!(!shell.has_text(|text| text.contains(&page)));
    shell.click("id:settings-report-problem");
    assert_eq!(shell.clipboard_text().as_deref(), Some("Failing words"));
    shell.expect_contains(&page);
    shell.click("Copy address");
    assert_eq!(shell.clipboard_text(), Some(page));
    shell.click("id:settings-report-problem-copy");
    assert_eq!(shell.clipboard_text(), Some(super::keys::system_words()));

    // Ctrl+N makes what the page lists, unless a panel has the keyboard.
    shell.click("World");
    shell.expect_index();
    shell.press("f1 ctrl-n");
    assert!(shell.read_app(|app| app.world_page.new_form().is_none()));
    shell.press("escape ctrl-n");
    assert!(shell.read_app(|app| {
        app.world_page
            .new_form()
            .is_some_and(|form| form.kind == "note")
    }));
    shell.click("Library");
    let form = |shell: &mut Shell| shell.read_app(|app| app.library.form);
    shell.press("ctrl-k ctrl-n");
    assert!(form(&mut shell) == crate::library::Form::Closed);
    shell.press("escape ctrl-n");
    assert!(form(&mut shell) == crate::library::Form::Entry);
    shell.press("ctrl-k escape");
    let kept = form(&mut shell) == crate::library::Form::Entry;
    assert!(kept && !shell.lookup_open(), "Escape beside a form");
    // Lookup can be open. Escape there comes back to where the DM was at the last Ctrl+K.
    let small = shell.size();
    shell.resize(1920., 1080.);
    shell.click("Party");
    shell.press("ctrl-n");
    // Two fields of one form. The page gives the keyboard to neither by itself.
    let field = |name| Query::under("party-hand-scroll:new", name);
    shell.click(field("Class"));
    shell.press("ctrl-k");
    assert!(shell.lookup_open());
    shell.click(field("Maximum HP"));
    assert!(shell.lookup_open(), "Lookup stays beside the form");
    shell.press("ctrl-k escape");
    assert!(!shell.lookup_open());
    shell.expect_focus(field("Maximum HP"));
    shell.press("escape");
    shell.resize(small.width.into(), small.height.into());
    shell.click("Session");
    let templates = |shell: &mut Shell| shell.read_app(|app| app.sessions.gv_templates_shown());
    shell.press("ctrl-n");
    shell.expect_unclipped("Session title");
    shell.click_through(&["id:session-actions-button", "Templates"]);
    shell.press("ctrl-n enter");
    assert!(shell.read_app(|app| app.sessions.gv_new_template_open()));
    shell.press("escape");
    assert!(templates(&mut shell), "the first Escape closes the form");
    shell.press("escape");
    assert!(
        !templates(&mut shell),
        "the next one goes back to the notes"
    );
    shell.click("Encounters");
    shell.press("ctrl-n");
    shell.type_text("Ambush");
    shell.press("ctrl-n");
    let name = shell.read_app(|app| app.encounters.draft_name());
    assert_eq!(name.as_deref(), Some("New encounter"));
    let waits = shell.read_app(|app| {
        let mut editors = app.encounters.editors();
        editors.any(|open| open.title().is_some_and(|(_, name)| name == "Ambush"))
    });
    assert!(waits, "the unsaved encounter waits as a draft");

    // Ctrl+P and Ctrl+O search in Lookup, and Ctrl+W closes the panel that shows.
    for key in ["ctrl-p", "ctrl-o"] {
        shell.press(key);
        assert!(shell.lookup_open(), "{key}");
        shell.press("ctrl-w");
        assert!(!shell.lookup_open(), "Ctrl+W after {key}");
    }
    shell.press("ctrl-/");
    assert!(keys_open(&mut shell), "Ctrl+/ shows the keys");
    shell.press("ctrl-/ f5");
    shell.expect_words("Splat reads the files again.");
    shell.click("DM screen");
    shell.press("ctrl-j");
    assert!(shell.read_app(|app| app.sessions.notes_open));
    shell.press("ctrl-w");
    assert!(!shell.read_app(|app| app.sessions.notes_open));
    // Before play, the DM screen has a new session.
    shell.press("ctrl-n");
    assert_eq!(shell.page(), Page::Sessions);
    shell.expect_unclipped("Session title");
    shell.press("escape");

    // On a page with a main act in its header, the key presses that act. Both say so.
    let help = |shell: &mut Shell, act: Option<&str>| {
        shell.press("f1");
        assert_eq!(shell.shows_text("Ctrl+N"), act.is_some());
        act.inspect(|act| shell.expect_words(act));
        shell.press("escape");
    };
    shell.click("Campaign");
    shell.expect_campaign_content();
    let add = shell.expect_unclipped("Add package…").center();
    shell.hint_at(add, "Manage packages in the Library (Ctrl+N)");
    help(&mut shell, Some("Add package…"));
    let press = |shell: &mut Shell, by_key: bool, act: &str| match by_key {
        true => shell.press("ctrl-n"),
        false => shell.click(act),
    };
    for by_key in [true, false] {
        shell.click("Campaign");
        press(&mut shell, by_key, "Add package…");
        assert_eq!(shell.page(), Page::Library);
        assert!(form(&mut shell) == crate::library::Form::Packages);
        shell.click("Settings");
        help(&mut shell, Some("Add another campaign"));
        press(&mut shell, by_key, "Add another campaign");
        let words = if by_key { "Salt" } else { "Road" };
        shell.type_text(words);
        let name = shell.read_app(|app| app.campaigns.form_words().0.to_owned());
        assert!(
            name.ends_with(words),
            "the keyboard is in the form: {name:?}"
        );
    }
    shell.click_through(&["Discard", "Recording and processing"]);
    help(&mut shell, None);
    shell.press("ctrl-n");
    assert!(shell.read_app(|app| {
        app.settings_tab == SettingsTab::Recording && !app.campaigns.form_open
    }));
}

#[test]
fn cut_matches_keep_punctuation_and_the_full_hint() {
    use super::theme::{Type, colors};
    let mut shell = Shell::new("cut-match", Seed::Empty);
    let label = "Day 3 · ";
    let words = "Abandoned watchtower · (Dragons!) · Underground passage";
    let start = words.find("Dragon").unwrap();
    shell.show_preview(Rc::new(move |_, _, _| {
        let hit = start..start + "Dragon".len();
        kit::text::match_line(Type::Small, colors().text, label, words, hit)
            .w(px(128.))
            .into_any_element()
    }));
    let drawn = shell.drawn_words();
    let (_, at) = drawn
        .iter()
        .find(|(text, _)| text == "Day 3 · …(Dragons!)…")
        .unwrap_or_else(|| panic!("{drawn:?}"));
    let full = format!("{label}{words}");
    shell.hint_at(at.center(), &full);
    assert!(shell.drawn_words().iter().any(|(text, _)| text == &full));
}

/// A side panel makes a list narrower. The first row keeps its place, and so does the DM's eye.
#[test]
fn a_side_panel_moves_no_list() {
    use crate::library::{Scope, Section};
    use crate::world::page::{Layout, Scope as Within};
    use splat_content::content::creature_filter::{Facet, Filter};
    let first = |shell: &mut Shell, id: &str| {
        let mut top = px(f32::MAX);
        shell.settle();
        kit::probe::for_each_target(|name, bounds| {
            if name.starts_with(id) {
                top = top.min(bounds.top());
            }
        });
        assert!(top < px(f32::MAX), "no row with {id}");
        top
    };
    let filter = |facet: Facet, value: &str| {
        let mut filter = Filter::default();
        filter.toggle(facet, value);
        filter
    };
    let cut = std::cell::RefCell::new(Vec::new());
    let rows = super::harness::layouts("gpui-list", Seed::Campaign, |shell| {
        let excerpt_length = Cell::new(0);
        let hill = shell.world_entry("Locations/Bell Hill.md", "location", "");
        for name in ["Aldith", "Borin", "Corvane"] {
            let fields = "splat_type: npc\nsplat_in: '[[Bell Hill]]'";
            shell.flat_note(&format!("NPCs/{name}.md"), fields, "Guards the pier.\n");
        }
        shell.flat_note("Bells.md", "splat_type: storyline", "Who rings them?\n");
        shell.reload_index(Some(hill));
        shell.show_page(Page::World);
        shell.update_and_notify(|root| root.app.world_page.press_note(hill));
        let moves = |shell: &mut Shell, id: &str, state: &str| {
            let alone = first(shell, id);
            let slug = state.to_lowercase().replace(' ', "-");
            shell.capture_layout(&format!("gpui-list-{slug}-alone"));
            shell.press("ctrl-k");
            assert!(shell.lookup_open());
            let beside = first(shell, id);
            shell.capture_layout(&format!("gpui-list-{slug}-beside"));
            if state == "Library close names" {
                let name = shell.target_starting("Bugbear Stalker · ");
                assert!(name.contains("Languages: Goblin"), "{name}");
                let row = shell.expect_unclipped(&name);
                let drawn = shell.drawn_in(row);
                assert!(drawn.contains("Goblin"), "{drawn}");
            }
            if state == "Library search" {
                for item in [
                    "Ammunition of Slaying",
                    "Deck of Illusions",
                    "Gaming Set (Varies)",
                ] {
                    let label = shell.target_starting(&format!("{item} · "));
                    let row = shell.expect_unclipped(&label);
                    let line = shell.drawn_in(row);
                    assert!(line.to_lowercase().contains("dragon"), "{line}");
                    if item == "Ammunition of Slaying" {
                        assert!(label.contains("26–35 · Dragons · 81–85 · Oozes"), "{label}");
                        assert!(
                            line.contains("Weapon · ") && line.contains("Dragons"),
                            "{line}"
                        );
                        assert!(!line.contains("…·") && !line.contains("·…"), "{line}");
                    }
                    if item == "Gaming Set (Varies)" {
                        excerpt_length.set(line.chars().count());
                    }
                }
            }
            let notice = match state {
                "World search" | "World stories" => {
                    shell.expect_unclipped("Show open note in list");
                    Some("Open note hidden")
                }
                "Library close names" => Some("Close matches only."),
                _ => None,
            };
            if let Some(words) = notice
                && !shell.drawn_words().iter().any(|(line, _)| line == words)
            {
                cut.borrow_mut().push((shell.size(), words));
            }
            shell.press("escape");
            assert!(!shell.lookup_open());
            let after = first(shell, id);
            let stays = beside == alone && after == alone;
            (!stays).then(|| format!("{state}: {alone}, beside Lookup {beside}, then {after}"))
        };
        let mut moved = Vec::new();
        let (place, nested) = (hill, true);
        let one_place = Layout::Within(Within { place, nested });
        for (state, layout, words, part) in [
            ("World places", Layout::Places, "", Filter::default()),
            ("World search", Layout::Types, "Aldith", Filter::default()),
            (
                "World filter",
                Layout::Places,
                "",
                filter(Facet::WorldType, "NPC"),
            ),
            ("World stories", Layout::Storylines, "", Filter::default()),
            ("World one place", one_place, "", Filter::default()),
        ] {
            shell.update_and_notify(|root| {
                root.app.world_page.show_list(layout);
                root.app.world_page.set_details(layout == one_place);
                root.app.world_page.at.search = words.into();
                root.app.world_page.set_filter(part.clone());
            });
            moved.extend(moves(shell, "id:world-note-", state));
            if part.is_empty() {
                let words = format!("label:Filter {}", crate::gui::icons::DOWN);
                let words = shell
                    .expect_bounds(&words, "the words of the filter")
                    .left();
                let field = shell.expect_unclipped("id:world-search").left();
                // The words of the field start inside its border.
                assert!(
                    (words - field).abs() <= px(1.),
                    "{state}: Filter starts at {words}, the search field at {field}"
                );
            }
            // The groups stand beside Filter as a row or as a drop-down.
            for key in ["ctrl-k", "escape"] {
                shell.press(key);
                let mut groups = |part: Filter| {
                    shell.update_and_notify(|root| root.app.world_page.set_filter(part.clone()));
                    shell.settle();
                    let list = "id:world-group-list-button";
                    let row = "id:world-group-Places";
                    let shown = if shell.has_target(list) { list } else { row };
                    shell.expect_unclipped(shown)
                };
                let filtered = groups(filter(Facet::WorldType, "NPC"));
                let all = groups(Filter::default());
                assert_eq!(
                    filtered, all,
                    "{state}: a filter moves no control beside it"
                );
            }
        }
        shell.show_page(Page::Library);
        let package = shell.read_app(|app| app.campaigns.modules()[0].id);
        for (state, scope, section, words) in [
            ("Library all kinds", Scope::Uses, Section::All, ""),
            ("Library creatures", Scope::Uses, Section::Creatures, ""),
            ("Library rules", Scope::Uses, Section::Rules, ""),
            ("Library package", Scope::Package(package), Section::All, ""),
            ("Library search", Scope::Uses, Section::Items, "dragon"),
            ("Library close names", Scope::Uses, Section::All, "goblni"),
        ] {
            shell.update_and_notify(|root| {
                root.app.library.choose_scope(scope);
                root.app.library.choose_section(section);
                root.app.library.set_search(words);
            });
            moved.extend(moves(shell, "id:library-row-", state));
        }
        shell.update_and_notify(|root| {
            root.app.library.set_search("");
            root.app.library.choose_section(Section::Creatures);
            root.app.library.set_filter(filter(Facet::Challenge, "5"));
        });
        moved.extend(moves(shell, "id:library-row-", "Library filter"));
        assert_eq!(moved, Vec::<String>::new());
        shell.click("Remove filter Challenge: 5");
        (shell.whole_rows("library-row-"), excerpt_length.get())
    });
    let context = rows.map(|row| row.1);
    assert!(
        context.minimum < context.desktop
            && context.compact < context.desktop
            && context.desktop <= context.full_4k,
        "wider results show more of the matching line beside Lookup: {context:?}"
    );
    let rows = rows.map(|row| row.0);
    assert!(rows.narrow > rows.minimum && rows.tall > rows.desktop);
    assert_eq!(cut.into_inner(), [], "the notice fits beside Lookup");
}

/// One line, at one place and of one height, on each page and beside a side panel.
#[test]
fn the_pages_share_one_header() {
    let place = Cell::new(None);
    let starts = RefCell::new(HashMap::new());
    // `first` is the first control of the content, or its first words.
    let header = |shell: &mut Shell, page: &str, first: &str| {
        let header = shell.expect_unclipped("Page header");
        let rule = shell.expect_unclipped("Page header rule");
        let here = (header.top(), rule.top(), rule.bottom(), header.bottom());
        assert_eq!(place.replace(Some(here)).unwrap_or(here), here, "{page}");
        let start = match shell.has_target(first) {
            true => shell.expect_unclipped(first),
            false => shell.expect_text(first.into()),
        };
        let start = start.top();
        assert!(start >= header.bottom(), "{page}: {start} in {header:?}");
        let mut starts = starts.borrow_mut();
        assert_eq!(*starts.entry(page.to_owned()).or_insert(start), start);
    };
    let shown = super::harness::layouts("gpui-header", Seed::Campaign, |shell| {
        shell.expect_index();
        let shown = [false, true].map(|lookup| {
            if lookup {
                shell.press("ctrl-k");
            }
            for (page, first) in [
                (Page::Timeline, "Nothing on the timeline yet"),
                (Page::Settings, "Campaigns"),
                (Page::World, "No world notes yet"),
                (Page::Library, "id:library-search"),
                (
                    Page::Campaign,
                    "Choose which packages this campaign can use. Search, fights and Lookup use this list.",
                ),
                (Page::Encounters, "id:encounters-list-search"),
                (Page::Party, "Party members"),
            ] {
                shell.show_page(page);
                // A narrow Party has a line above its list, with the picker.
                let one_pane = page == Page::Party && shell.has_target("Find a party member");
                let name = if one_pane { "Party in one pane" } else { page.name() };
                header(shell, name, first);
                if page == Page::Library {
                    let line = shell.expect_unclipped("Page header");
                    let scope = shell.expect_unclipped("id:library-scope");
                    assert!(line.contains(&scope.origin) && line.contains(&scope.bottom_right()));
                }
                if lookup {
                    let slug = page.name().to_lowercase();
                    shell.capture_layout(&format!("gpui-header-{slug}"));
                }
            }
            if !lookup {
                shell.show_page(Page::Sessions);
                let rule = shell.expect_unclipped("Page header rule").top();
                assert_eq!(place.get().map(|(_, top, ..)| top), Some(rule), "Session");
                shell.click_through(&["id:session-actions-button", "Templates"]);
                header(shell, "Templates", "id:templates-back");
            }
            shell.show_page(Page::Campaign);
            shell.expect_campaign_content();
            let menu = "id:page-more-button-Campaign";
            let add = shell.expect_unclipped("Add package…");
            let quiet = shell.has_target("Open campaign entries");
            assert_eq!(quiet, !shell.has_target(menu), "in the row or in the menu");
            if !quiet {
                assert!(shell.expect_unclipped(menu).left() >= add.right());
                shell.click(menu);
                shell.click("Open campaign entries");
                assert_eq!(shell.page(), Page::Library);
                shell.click("Campaign");
            }
            // The views change from the row and from the drop-down.
            let list = "id:campaign-tabs-list-button";
            let row = !shell.has_target(list);
            for (word, tab) in [
                ("Rules and runs", CampaignTab::RunSettings),
                ("Packages", CampaignTab::Packages),
            ] {
                if !row {
                    shell.click(list);
                }
                shell.click(match row {
                    true => Query::under("campaign-tabs", word),
                    false => Query::menu(word),
                });
                assert!(shell.read_app(|app| app.campaign_tab()) == tab);
            }
            walk_settings_tabs(shell);
            (quiet, row)
        });
        shell.click_through(&[SWITCHER, "Close campaign"]);
        shell.show_page(Page::World);
        header(shell, "no campaign", "No campaign open");
        shown
    });
    let all = [(true, true); 2];
    assert_eq!(shown.minimum[1], (false, false), "Lookup leaves 454 px");
    assert!(shown.compact[0] == all[0] && shown.desktop == all && shown.full_4k == all);
    // Here one tab has room for the row and the other has not.
    let mut shell = Shell::sized("gpui-header-forms", Seed::Campaign, 1060., 640.);
    shell.press("ctrl-k");
    let rows = walk_settings_tabs(&mut shell);
    assert_eq!(rows, [true, false, true, false, true, false, true, false]);
}

/// Each way to the other tab, from a field and from a tab, takes the keyboard to the chosen tab.
/// Gives where the tabs are a row, and not a drop-down.
fn walk_settings_tabs(shell: &mut Shell) -> [bool; 8] {
    const LIST: &str = "id:settings-tabs-list-button";
    shell.click_through(&["Settings", "Add another campaign"]);
    let [account, recording] = [SettingsTab::Account, SettingsTab::Recording];
    let walk = [
        ("ctrl-tab", recording),
        ("ctrl-tab", account),
        ("right", recording),
        ("left", account),
        ("enter down enter", recording),
        ("left", account),
        ("mouse", recording),
        ("left", account),
    ];
    let rows = walk.map(|(keys, tab)| {
        let list = shell.has_target(LIST);
        match keys {
            "mouse" if list => {
                shell.click(LIST);
                shell.click(Query::menu(tab.label()));
            }
            "mouse" => shell.click(Query::under("settings-tabs", tab.label())),
            // Enter opens the drop-down. A row has the arrows alone.
            "enter down enter" if !list => shell.press("right"),
            _ => shell.press(keys),
        }
        assert!(shell.read_app(|app| app.settings_tab) == tab, "{keys}");
        let row = !shell.has_target(LIST);
        let at = match row {
            true => shell.expect_unclipped(Query::under("settings-tabs", tab.label())),
            false => shell.expect_unclipped(LIST),
        };
        let (keyboard, _) = kit::probe::focused().expect("a control has the keyboard");
        assert!(at.contains(&keyboard.center()), "{keys}: {keyboard:?}");
        row
    });
    shell.press("tab");
    let add = shell.expect_unclipped("Add another campaign");
    let next = kit::probe::focused();
    assert!(next.is_some_and(|(at, _)| add.contains(&at.center())));
    rows
}

/// Escape goes from the innermost layer out, and never loses the typed title.
#[test]
fn escape_takes_the_menu_then_the_form_then_lookup() {
    let mut shell = Shell::new("gpui-escape", Seed::Campaign);
    shell.block_campaign_drafts();
    shell.click_through(&["Session", "id:session-empty-new"]);
    let form_open = |shell: &mut Shell| shell.read_app(|app| app.sessions.gv_form_open());
    shell.type_in("Session title", "Bridge night");
    shell.click("id:session-template");
    let menu_open = |shell: &mut Shell| shell.read_window(kit::menu::any_open);
    assert!(menu_open(&mut shell));
    shell.press("escape");
    assert!(!menu_open(&mut shell) && form_open(&mut shell));
    shell.press("ctrl-k");
    shell.click("Session title");
    shell.press("escape");
    assert!(!form_open(&mut shell) && shell.lookup_open());
    shell.press("escape");
    assert!(!shell.lookup_open());
    shell.click("id:session-empty-new");
    let title =
        |shell: &mut Shell| shell.update_app(|app| app.sessions.form.clone().unwrap().title);
    assert_eq!(title(&mut shell), "Bridge night");

    // The draft cannot be written, so a close asks and names the file.
    assert!(!shell.close_window());
    let file = format!("drafts-{}.json", shell.campaign().id);
    let cause = shell.read_app(|app| app.recovery.errors().next().unwrap().to_owned());
    assert!(cause.contains(&file));
    let warning = format!("Drafts for {}", shell.campaign().name);
    shell.expect_words(&warning);
    shell.expect_unclipped("Copy campaign draft path");
    shell.press("escape");
    shell.click("Session title");
    shell.press("ctrl-q");
    assert!(shell.asks_before_closing());
    shell.press("escape");
    assert!(!shell.asks_before_closing() && title(&mut shell) == "Bridge night");
}

pub(crate) fn add_campaigns(
    shell: &mut Shell,
    folders: impl IntoIterator<Item = (String, String)>,
) {
    let folders: Vec<_> = folders.into_iter().collect();
    shell.update_and_notify(move |root| {
        let active = root.app.campaigns.active_campaign().expect("a campaign");
        let parent = active.path.parent().unwrap();
        for (folder, name) in folders {
            let id = uuid::Uuid::new_v4();
            let campaign = crate::persistence::Campaign::local(id, name, parent.join(folder));
            std::fs::create_dir_all(&campaign.path).unwrap();
            let manifest = crate::content_workspace::CampaignDocument::new(&campaign);
            manifest.unwrap().save().unwrap();
            root.app.campaigns.open_for_test(&campaign);
        }
        root.app.campaigns.choose(Some(active.id));
    });
}

const EMBERFALL: &str = "The Emberfall Marches";
const HARBOR: &str = "Quiet Harbor";
/// The rail's line for work that waits.
const DRAFTS: &str = "id:rail-saved-drafts-trigger";
const SWITCHER: &str = "id:active-campaign";

fn switch(shell: &mut Shell, name: &str) -> uuid::Uuid {
    shell.click(SWITCHER);
    shell.click(Query::menu(name));
    shell.campaign().id
}

fn locked(shell: &mut Shell) -> bool {
    shell.read_app(|app| app.blocked_switch().is_some())
}

#[test]
fn the_switcher_lists_and_changes_the_campaign() {
    const LONG: &str = "The Lanterns Under the Ninefold Bridges of the Ashen Reach";
    let mut shell = Shell::small("gpui-switcher", Seed::Campaign);
    assert_eq!(shell.campaign().name, EMBERFALL);
    let many = (1..=8).map(|n| (format!("more-{n}"), format!("Campaign {n:02}")));
    add_campaigns(
        &mut shell,
        [("more-0".into(), LONG.into())].into_iter().chain(many),
    );
    shell.click(SWITCHER);
    let row = shell.expect_unclipped(LONG);
    let needed = shell.read_window(|w, _| kit::measure::width(w, super::theme::Type::Small, LONG));
    assert!(row.size.width >= needed, "a long name shows in full");
    let close = shell.expect_unclipped("Close campaign");
    assert!(row.bottom() <= close.top());
    assert!(close.bottom() <= shell.expect_unclipped("Add campaign").top());
    shell.capture("gpui-switcher__01-menu__960x640");
    shell.click(LONG);
    let value = shell.expect_unclipped(&format!("Active campaign: {LONG} value"));
    assert!(value.bottom() <= shell.expect_unclipped("id:nav-screen").top());
    // Campaigns with one name are told apart by their folders.
    add_campaigns(&mut shell, [("winter/spare".into(), "Campaign 08".into())]);
    shell.click(SWITCHER);
    shell.expect_unclipped("Campaign 08 · spare");
    shell.click("Campaign 08 · more-8");
    assert!(shell.campaign().path.ends_with("more-8"));
    let harbor = switch(&mut shell, HARBOR);

    // A switch that cannot be saved keeps the campaign and the outside change.
    shell.click("Settings");
    let settings = shell.home().join("gpui-switcher/settings/settings.json");
    let read = |path: &std::path::Path| -> crate::persistence::UserData {
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    };
    let mut data = read(&settings);
    data.campaigns.reverse();
    let outside = serde_json::to_vec(&data).unwrap();
    std::fs::write(&settings, &outside).unwrap();
    assert_eq!(switch(&mut shell, EMBERFALL), harbor);
    assert_eq!(std::fs::read(&settings).unwrap(), outside);
    let why = shell.read_app(|app| app.campaigns.switch_error.clone());
    assert!(why.is_some_and(|why| why.contains(EMBERFALL) && why.contains(HARBOR)));
    shell.capture("gpui-switcher__02-switch-failed__960x640");
    let name = shell.expect_text(LONG.into());
    let open = shell.expect_unclipped(&format!("Open {LONG}"));
    assert!(
        name.right() <= open.left(),
        "a long name clears its actions"
    );
    // Another campaign gets a name outside: the failed switch still shows.
    let last = shell.read_app(|app| app.campaigns.all().last().unwrap().path.clone());
    let manifest = last.join("Campaign.md");
    let words = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, words.replace("Campaign 08", "Renamed outside")).unwrap();
    shell.focus_window_again();
    assert!(shell.read_app(|app| app.campaigns.all().last().unwrap().name == "Renamed outside"));
    shell.click("Switch failed");
    shell.expect_contains("Settings changed outside this window");
    assert_eq!(shell.reload_from_disk(), Shell::RELOADED);
    assert!(!shell.has_target("Switch failed"));
    assert_eq!(shell.reload_line(), Shell::RELOADED);
    let emberfall = switch(&mut shell, EMBERFALL);
    assert_eq!(shell.page(), Page::Encounters, "where the DM left it");
    shell.click("Settings");
    assert_ne!(
        shell.reload_line(),
        Shell::RELOADED,
        "that was the other campaign"
    );
    data.active_campaign_id = Some(emberfall);
    assert_eq!(read(&settings), data);
    shell.click_through(&[SWITCHER, "Close campaign"]);
    assert_eq!(shell.read_app(|app| app.campaigns.active_id()), None);
}

/// The page, its tab and the open item come back at a start and with their campaign.
#[test]
fn a_campaign_opens_where_the_dm_left_it() {
    use crate::world::page::{Layout, View};
    use splat_content::content::creature_filter::{Facet, Filter};
    const NAME: &str = "last-place";
    let mut shell = Shell::new(NAME, Seed::Campaign);
    let tower = shell.flat_note("Places/Old Tower.md", "splat_type: location", "A stair.\n");
    let file = shell.campaign().path.join("Places/Old Tower.md");
    shell.show_page(Page::World);
    shell.reload_index(Some(tower));
    shell.update_and_notify(|root| root.app.world_page.show_list(Layout::Types));
    shell.choose_menu("id:world-group-list-button", "Show details");
    shell.update_and_notify(|root| root.app.world_page.press_note(tower));
    shell.settle();
    let world = |shell: &mut Shell| {
        let list = |app: &crate::Splat| {
            let page = &app.world_page;
            (page.place().tab(), page.at.layout, page.details())
        };
        let list = shell.read_app(list);
        (shell.page(), list, shell.selected_world_note())
    };
    let left = (Page::World, ("Notes", Layout::Types, true), Some(tower));
    assert_eq!(world(&mut shell), left);
    let mut shell = shell.restart(NAME, Exit::Quit);
    assert_eq!(world(&mut shell), left, "after a restart");

    let mut places = Filter::default();
    places.toggle(Facet::WorldType, "Location");
    let set = places.clone();
    shell.update_and_notify(|root| root.app.world_page.set_filter(set));
    switch(&mut shell, HARBOR);
    shell.click_through(&["Settings", "Recording and processing"]);
    switch(&mut shell, EMBERFALL);
    assert_eq!(world(&mut shell), left, "after another campaign");
    let filter = shell.read_app(|app| app.world_page.place().filter);
    assert_eq!(filter, places, "the list keeps its filter");
    switch(&mut shell, HARBOR);
    assert_eq!(shell.page(), Page::Settings);
    let tab = shell.read_app(|app| app.settings_tab);
    assert_eq!(tab, SettingsTab::Recording);
    switch(&mut shell, EMBERFALL);
    shell.update_and_notify(|root| root.app.world_page.open_view(View::Questions));
    shell.settle();
    let mut shell = shell.restart(NAME, Exit::Quit);
    let list = ("Tasks and questions", Layout::Types, true);
    let questions = (Page::World, list, Some(tower));
    assert_eq!(
        world(&mut shell),
        questions,
        "the questions, after a restart"
    );

    // Back and Forward change the last place, as a press does.
    let settings = |shell: &mut Shell| (shell.page(), shell.read_app(|app| app.settings_tab));
    shell.click("Settings");
    for (keys, tab) in [
        ("alt-left", SettingsTab::Account),
        ("alt-left alt-right", SettingsTab::Recording),
    ] {
        shell.click_through(&["Campaigns and account", "Recording and processing"]);
        shell.press(keys);
        assert!(settings(&mut shell) == (Page::Settings, tab), "{keys}");
        shell = shell.restart(NAME, Exit::Quit);
        assert!(
            settings(&mut shell) == (Page::Settings, tab),
            "{keys}, a restart"
        );
    }

    shell.click("Library");
    super::pages::library::tests::loaded(&mut shell);
    shell.type_in("id:library-search", "fireball");
    shell.click("Fireball · Spell · Level 3 · Campaign");
    let entry =
        |shell: &mut Shell| shell.read_app(|app| app.library.open_name().map(str::to_owned));
    let fireball = entry(&mut shell);
    assert_eq!(fireball.as_deref(), Some("Fireball"));
    let mut shell = shell.restart(NAME, Exit::Crash);
    super::pages::library::tests::loaded(&mut shell);
    assert_eq!((shell.page(), entry(&mut shell)), (Page::Library, fireball));

    super::pages::encounters::tests::ready(&mut shell);
    shell.click("Edit Shrine of Cinders");
    let mut shell = shell.restart(NAME, Exit::Quit);
    super::pages::encounters::tests::ready(&mut shell);
    let encounter = shell.read_app(|app| app.encounters.draft_name());
    assert_eq!(encounter.as_deref(), Some("Shrine of Cinders"));

    // The page still opens when its note is gone. Another note is there, so the World is not empty.
    shell.flat_note("Places/Mill.md", "splat_type: location", "A wheel.\n");
    shell.show_page(Page::World);
    shell.update_and_notify(|root| root.app.world_page.press_note(tower));
    shell.settle();
    std::fs::remove_file(file).unwrap();
    let mut shell = shell.restart(NAME, Exit::Quit);
    assert_eq!(shell.page(), Page::World);
    shell.reload_index(None);
    shell.expect_words("No note open");
}

/// More campaigns than the window holds. A refused press shows its row and the reason, and the
/// keyboard is at the first choice that works.
#[test]
fn a_long_campaign_menu_layout() {
    let rows = super::harness::layouts("gpui-switcher-long", Seed::Campaign, |shell| {
        let home = shell.campaign().id;
        let crowd = (1..=60).map(|n| (format!("more-{n}"), format!("Campaign {n:02}")));
        add_campaigns(shell, crowd);
        shell.click_through(&["Party", "id:party-add"]);
        shell.type_in("Name", "Taryn");
        shell.update_and_notify(|root| root.checkpoint());
        let local = shell.read_app(|app| app.ui_store.draft_path(Some(home)).unwrap());
        std::fs::write(local, "Changed outside Splat").unwrap();
        shell.show_page(Page::Timeline);
        shell.click(SWITCHER);
        shell.press("end up up");
        shell.click(Query::menu("Campaign 60"));
        assert_eq!(shell.campaign().id, home);
        shell.capture_layout("gpui-switcher-long");
        let pressed = shell.expect_unclipped(Query::menu("Campaign 60"));
        let why = shell.expect_text("Save your drafts before changing campaigns.".into());
        let works = shell.expect_unclipped(Query::menu("Taryn · Party"));
        assert!(pressed.bottom() <= why.top() && why.bottom() <= works.top());
        shell.expect_focus(Query::menu("Taryn · Party"));
        let view = shell.read_window(|w, cx| kit::menu::layer_scroll(w, cx).unwrap().bounds());
        let names = (1..=60).map(|n| format!("Campaign {n:02}"));
        let whole = names.filter(|name| {
            let row = shell.bounds(name);
            row.is_some_and(|row| view.intersect(&row) == row)
        });
        let whole = whole.count();
        shell.press("down");
        shell.expect_focus(Query::menu("Taryn · Party"));
        shell.press("enter");
        shell.expect_unclipped("Name");
        whole
    });
    assert!(rows.minimum > 0 && rows.minimum < rows.compact && rows.compact < rows.desktop);
    assert!(rows.desktop < rows.tall);
    // The name of the open campaign takes two lines in a narrow rail.
    assert!(rows.desktop - rows.narrow <= 1, "the height decides");
    assert_eq!(rows.tall, rows.full_4k);
}

/// Each way back to a new encounter, by what the DM did there before.
fn the_keyboard_comes_back_to_its_encounter(mut shell: Shell) -> Shell {
    use super::pages::encounters::tests::ready;
    const NAME: &str = "Encounter name";
    const SEARCH: &str = "Find a creature or party member";
    let size = shell.size();
    shell.resize(1920., 1080.);
    super::pages::sessions::tests::new_session_on_page(&mut shell, "The river road");
    shell.click_through(&["Events", "Add a fight"]);
    shell.click_starting("Shrine of Cinders · ");
    for way in ["rail", "keys", "show", "draft", "campaign", "restart"] {
        for (before, control) in [("name", NAME), ("search", SEARCH), ("other", SEARCH)] {
            let other = before == "other";
            ready(&mut shell);
            shell.type_in("New encounter", "The ford");
            if before == "search" {
                shell.click(SEARCH);
            }
            if other && ["campaign", "restart"].contains(&way) {
                shell.click("Session");
            }
            match way {
                "rail" => shell.click_through(&["Library", "Encounters"]),
                "keys" => shell.press("alt-left alt-right"),
                "show" => shell.click_through(&["Back to encounters", "Show The ford"]),
                "draft" => {
                    shell.click("Library");
                    shell.open_draft("The ford · Encounters");
                }
                "campaign" => {
                    switch(&mut shell, HARBOR);
                    switch(&mut shell, EMBERFALL);
                }
                _ => shell = shell.restart("gpui-switcher", Exit::Quit),
            }
            if other {
                // The request of the new encounter reaches no saved one.
                shell.show_page(Page::Sessions);
                if !shell.has_target("More actions for Shrine of Cinders") {
                    shell.click("Events");
                }
                shell.click_through(&["More actions for Shrine of Cinders", "Edit encounter"]);
            } else {
                ready(&mut shell);
            }
            let open = ["The ford", "Shrine of Cinders"][usize::from(other)];
            assert_eq!(shell.draft_name().as_deref(), Some(open), "{way}, {before}");
            shell.expect_focus(control);
            shell.open_draft("The ford · Encounters");
            shell.click("Discard");
        }
    }
    // The campaign is read while the DM is in Lookup or in a menu. The keyboard stays there.
    ready(&mut shell);
    shell.type_in("New encounter", "The ford");
    for place in ["search", "row", "menu"] {
        switch(&mut shell, HARBOR);
        shell.update_app(|app| app.encounters.hold_reads = true);
        switch(&mut shell, EMBERFALL);
        match place {
            "menu" => shell.click(SWITCHER),
            _ => shell.press("ctrl-k"),
        }
        match place {
            "search" => shell.type_text("gob"),
            _ => shell.press("down"),
        }
        shell.settle();
        let held = kit::probe::focused().map(|(bounds, _)| bounds);
        assert!(held.is_some(), "{place}");
        shell.update_and_notify(|root| root.app.encounters.hold_reads = false);
        ready(&mut shell);
        let there = match place {
            "menu" => kit::probe::focused().map(|(bounds, _)| bounds) == held,
            _ => shell.read_root_window(super::pages::lookup::has_keyboard),
        };
        assert!(there, "{place}");
        shell.press("escape");
    }
    assert_eq!(shell.draft_name().as_deref(), Some("The ford"));
    shell.click("Discard");
    shell.resize(size.width.into(), size.height.into());
    shell
}

#[test]
fn discarding_the_last_edit_releases_a_missing_local_copy() {
    let mut shell = Shell::new("gpui-switcher-missing-copy", Seed::Campaign);
    let home = shell.campaign().id;
    shell.click_through(&["Session", "New session"]);
    shell.type_text("West gate");
    shell.update_and_notify(|root| root.checkpoint());
    let local = shell.read_app(|app| app.ui_store.draft_path(Some(home)).unwrap());
    std::fs::remove_file(&local).unwrap();
    assert_eq!(switch(&mut shell, HARBOR), home);
    shell.expect_words("Save your drafts before changing campaigns.");
    shell.press("escape");
    assert_eq!(
        shell.read_app(|app| app.sessions.form.as_ref().unwrap().title.clone()),
        "West gate"
    );
    shell.click("id:session-cancel");
    assert!(shell.read_app(|app| app.sessions.form.is_none()));
    assert_ne!(
        switch(&mut shell, HARBOR),
        home,
        "there is no draft left to save"
    );
    assert_eq!(shell.campaign().name, HARBOR);
    assert!(!local.exists());

    // On a later visit, only the text from an older form is left.
    let kept = serde_json::json!({
        "campaign": home, "entries": {}, "unread": {"package-repairs": "handwritten repair"}
    });
    std::fs::write(&local, kept.to_string()).unwrap();
    assert_eq!(switch(&mut shell, EMBERFALL), home);
    std::fs::write(&local, "outside").unwrap();
    assert!(!shell.close_window(), "the last copy is in memory");
    assert!(shell.asks_before_closing());
    shell.press("escape");
    assert_eq!(switch(&mut shell, HARBOR), home);
    shell.expect_words("Save your drafts before changing campaigns.");
    shell.press("escape");
    assert_eq!(std::fs::read_to_string(&local).unwrap(), "outside");
    std::fs::remove_file(&local).unwrap();
    assert_ne!(switch(&mut shell, HARBOR), home);
    let bytes = std::fs::read(&local).unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
        kept
    );

    // This time the form stays open. A replacement must survive every retry.
    assert_eq!(switch(&mut shell, EMBERFALL), home);
    shell.show_page(Page::Sessions);
    shell.click("New session");
    shell.type_text("East gate");
    shell.update_and_notify(|root| root.checkpoint());
    std::fs::remove_file(&local).unwrap();
    assert_eq!(switch(&mut shell, HARBOR), home);
    shell.expect_words("Save your drafts before changing campaigns.");
    shell.press("escape");
    std::fs::write(&local, "another copy").unwrap();
    assert!(!shell.close_window());
    assert!(shell.asks_before_closing());
    shell.press("escape");
    assert_eq!(std::fs::read_to_string(&local).unwrap(), "another copy");
    std::fs::remove_file(&local).unwrap();
    shell.advance_clock(std::time::Duration::from_secs(2));
    shell.settle();
    shell.update_app(|app| app.recovery.finish_writes(true));
    assert!(
        shell.read_app(|app| app.recovery.campaign_saved()),
        "retry the open form"
    );
    assert_ne!(switch(&mut shell, HARBOR), home);
    assert_eq!(switch(&mut shell, EMBERFALL), home);
    shell.read_app(|app| {
        assert_eq!(app.sessions.form.as_ref().unwrap().title, "East gate");
        assert!(app.sessions.gv_notes().is_empty(), "recovery never submits");
    });
    let copy: serde_json::Value = serde_json::from_slice(&std::fs::read(&local).unwrap()).unwrap();
    assert_eq!(copy["unread"], kept["unread"]);
}

/// Unsent forms belong to their campaign. They wait for its return and do not hold it.
#[test]
fn each_campaign_keeps_its_own_drafts() {
    let mut shell = Shell::sized("gpui-switcher", Seed::Campaign, 960., 1080.);
    let emberfall = shell.campaign().id;
    super::pages::encounters::tests::ready(&mut shell);
    shell.type_in("New encounter", "The crossing");
    shell.click("Back to encounters");
    shell.show_page(Page::Party);
    shell.type_in("New character…", "Mira");
    shell.press("escape");
    shell.expect_unclipped("Unsaved character Mira");
    shell.update_and_notify(|root| root.checkpoint());
    shell.click_through(&[SWITCHER, "Close campaign"]);
    assert_eq!(shell.read_app(|app| app.campaigns.active_id()), None);
    let harbor = switch(&mut shell, HARBOR);
    assert_ne!(harbor, emberfall);
    // This campaign has no encounters: Back names no row of the other one.
    for page in [Page::Encounters, Page::World, Page::Encounters, Page::World] {
        shell.show_page(page);
    }
    shell.right_click("Go back");
    assert!(shell.read_window(kit::menu::any_open));
    assert!(!shell.shows_text("The crossing"));
    shell.press("escape");
    // A long history leaves its button in view.
    for _ in 0..20 {
        shell.show_page(Page::Encounters);
        shell.show_page(Page::World);
    }
    shell.resize(960., 640.);
    let back = shell.expect_unclipped("Go back");
    shell.right_click("Go back");
    let (first, _) = kit::probe::focused().unwrap();
    assert!(first.top() >= back.bottom(), "{first:?} under {back:?}");
    shell.press("end");
    let (last, _) = kit::probe::focused().unwrap();
    assert!(
        last.bottom() > px(560.),
        "the menu fills the window: {last:?}"
    );
    shell.press("escape");
    shell.resize(960., 1080.);
    shell.show_page(Page::Party);
    shell.expect_no_target("Unsaved character Mira", "Mira belongs to Emberfall");
    assert_eq!(switch(&mut shell, EMBERFALL), emberfall);
    shell.show_page(Page::Party);
    shell.click_starting("Unsaved character");
    assert!(shell.read_app(|app| app.party.by_hand.form.as_ref().unwrap().form.name == "Mira"));
    shell.click("id:party-hand-discard");
    super::pages::encounters::tests::ready(&mut shell);
    shell.click("Show The crossing");
    let encounter = |shell: &mut Shell| shell.read_app(|app| app.encounters.draft_name());
    assert_eq!(encounter(&mut shell).as_deref(), Some("The crossing"));
    shell.click("Discard");

    // The press itself copies what came after the last copy.
    shell.show_page(Page::Encounters);
    shell.click("New encounter");
    shell.replace_in("Encounter name", "The");
    shell.update_and_notify(|root| root.checkpoint());
    shell.type_text(" bridge");
    shell.click_through(&[SWITCHER, "Close campaign"]);
    assert_eq!(shell.read_app(|app| app.campaigns.active_id()), None);
    let mut shell = shell.restart("gpui-switcher", Exit::Crash);

    // With no campaign open, a Library form waits in the file that all campaigns share.
    use super::pages::library::tests::{loaded, manage_packages};
    let folder = |shell: &mut Shell| shell.read_app(|app| app.library.package.path.clone());
    shell.click("Library");
    loaded(&mut shell);
    shell.click("id:library-packages");
    shell.type_in("Package folder", "Sources/Tides");
    shell.press("escape");
    assert_eq!(switch(&mut shell, HARBOR), harbor);
    assert_eq!(folder(&mut shell), "");
    shell.click_through(&[SWITCHER, "Close campaign"]);
    shell.open_draft("Sources/Tides · Library");
    assert_eq!(folder(&mut shell), "Sources/Tides");
    shell.click("Package folder");
    shell.press("ctrl-a backspace escape");
    assert_eq!(switch(&mut shell, EMBERFALL), emberfall);
    super::pages::encounters::tests::ready(&mut shell);
    assert_eq!(encounter(&mut shell).as_deref(), Some("The bridge"));
    // With nothing but its name, it goes on at the name.
    shell.expect_focus("Encounter name");
    shell.click("Discard");
    let mut shell = the_keyboard_comes_back_to_its_encounter(shell);
    assert_eq!(switch(&mut shell, HARBOR), harbor);
    shell.click_through(&["Session", "New session"]);
    assert!(!locked(&mut shell), "an empty form holds nothing");
    shell.type_text("The winter court");
    assert!(!locked(&mut shell), "the form can wait");
    shell.click("Library");
    shell.open_draft("The winter court · Session");
    let title = shell.update_app(|app| app.sessions.form.clone().unwrap().title);
    assert_eq!(title, "The winter court");
    shell.click_through(&["Create session", "Events", "Add a scene"]);
    assert!(!locked(&mut shell));
    shell.type_text("A warning");
    assert!(!locked(&mut shell));
    shell.click("Library");
    shell.open_draft("A warning · Session");
    shell.click_through(&[
        "id:plan-scene-cancel",
        "id:session-actions-button",
        "Templates",
    ]);
    assert!(!locked(&mut shell));
    super::pages::sessions::tests::new_template(&mut shell);
    shell.type_text("Winter");
    assert!(!locked(&mut shell), "a short name holds nothing");

    shell.click_through(&["Party", "id:party-empty-add"]);
    shell.type_in("Name", "Taryn");
    shell.click("Library");
    loaded(&mut shell);
    manage_packages(&mut shell);
    shell.type_in("Package folder", "Sources/Weather");
    shell.press("escape");
    shell.capture("gpui-switcher__03-two-drafts__960x1080");
    shell.update_and_notify(|root| root.checkpoint());
    let local = shell.read_app(|app| app.ui_store.draft_path(Some(harbor)).unwrap());
    let saved_forms = std::fs::read(&local).unwrap();
    std::fs::write(&local, "Changed outside Splat").unwrap();
    shell.click(SWITCHER);
    let rows = |shell: &mut Shell| {
        [EMBERFALL, HARBOR, "Close campaign", "Add campaign"]
            .map(|name| shell.expect_unclipped(Query::menu(name)).origin)
    };
    let free = rows(&mut shell);
    shell.click(Query::menu(EMBERFALL));
    assert_eq!(shell.campaign().id, harbor, "the drafts are not safe");
    // The menu says why, and what waits, under the rows that were there.
    assert_eq!(rows(&mut shell), free);
    let why = shell.expect_text("Save your drafts before changing campaigns.".into());
    assert!(why.top() > free[3].y);
    shell.expect_unclipped(Query::menu("Taryn · Party"));
    shell.capture("gpui-switcher__04-stays__960x1080");
    shell.press("escape");
    let kept = std::fs::read_to_string(&local).unwrap();
    assert_eq!(kept, "Changed outside Splat");
    std::fs::write(&local, saved_forms).unwrap();
    shell.open_draft("Sources/Weather · Library");
    shell.click("Package folder");
    shell.press("end");
    shell.type_text("/Rain");
    shell.press("escape");
    assert_eq!(switch(&mut shell, EMBERFALL), emberfall);
    assert!(!shell.read_app(|app| app.library.package_draft() || app.party.by_hand.dirty()));
    let mut shell = shell.restart("gpui-switcher", Exit::Crash);
    assert_eq!(switch(&mut shell, HARBOR), harbor);
    shell.open_draft("Taryn · Party");
    let character =
        shell.read_app(|app| app.party.by_hand.form.as_ref().unwrap().form.name.clone());
    assert_eq!(character, "Taryn");
    shell.click("id:party-hand-discard");
    shell.open_draft("Sources/Weather/Rain · Library");
    assert_eq!(folder(&mut shell), "Sources/Weather/Rain");
    shell.click("Package folder");
    shell.press("ctrl-a backspace escape");
    shell.click("Session");
    assert_eq!(switch(&mut shell, EMBERFALL), emberfall);
    assert!(!shell.read_app(|app| app.sessions.gv_new_template_open()));
    assert!(shell.read_root_window(|root, window, cx| root.focus.contains_focused(window, cx)));

    // A sync can make the last save before a switch fail: the campaign and both texts stay.
    shell.click("Session");
    super::pages::sessions::tests::new_session(&mut shell, "Camp");
    let path = super::pages::sessions::tests::session_file(&mut shell);
    shell.update_app(|app| {
        app.sessions.gv_note_set("At the camp.");
        std::fs::write(&path, "An outside edit.").unwrap();
        assert!(app.blocked_switch().is_none());
    });
    shell.click_through(&[SWITCHER, "Close campaign"]);
    assert_eq!(shell.campaign().id, emberfall);
    assert_eq!(std::fs::read_to_string(path).unwrap(), "An outside edit.");
}

/// Text that Splat writes by itself waits for nobody: no line in the rail and no lock. The press on
/// another campaign writes it first. When its file changed outside, the campaign and both texts stay.
#[test]
fn text_that_saves_itself_lets_the_campaign_go() {
    use super::pages::sessions::tests::{new_session_on_page, session_file};
    use crate::unsaved::tests::rows_open_their_work;
    const WORDS: &str = "The tide is late.";
    // Each place, its row, the field that the row opens, and the words in it.
    let places = [
        ("note", ("Session 1 - Camp · Session", "Note text", WORDS)),
        ("template", ("Journey · Templates", "Template text", WORDS)),
        ("event", ("Timeline", "id:timeline-copy-draft", "")),
        ("World text", ("Ira · World", "Text", WORDS)),
        ("World field", ("Ira · World", "Occupation", "Boatman")),
        ("Lookup text", ("Ira · Lookup", "Text", WORDS)),
    ];
    for ((place, row), synced) in places
        .into_iter()
        .flat_map(|place| [(place, false), (place, true)])
    {
        let mut shell = Shell::new("gpui-own-writes", Seed::Campaign);
        let home = shell.campaign().id;
        let ira = shell.world_entry("NPCs/Ira.md", "npc", "");
        shell.reload_index(Some(ira));
        let world = shell.campaign().path.join("NPCs/Ira.md");
        let (file, words) = match place {
            "note" => {
                new_session_on_page(&mut shell, "Camp");
                shell.type_in("Note text", WORDS);
                (session_file(&mut shell), WORDS)
            }
            "template" => {
                new_session_on_page(&mut shell, "Camp");
                shell.click_through(&["id:session-actions-button", "Templates"]);
                super::pages::sessions::tests::new_template(&mut shell);
                shell.type_text("Journey");
                shell.press("ctrl-s");
                shell.type_in("Template text", WORDS);
                let draft =
                    |app: &crate::Splat| app.sessions.editor_draft(true).unwrap().path.clone();
                (shell.read_app(draft), WORDS)
            }
            "event" => {
                shell.show_page(Page::Timeline);
                shell.update_app(|app| {
                    let day = app.timeline.add(crate::timeline::Kind::Day, None);
                    app.timeline
                        .edit_event(&day, |day| day.notes = WORDS.into());
                });
                let path = shell.read_app(|app| app.timeline.path().unwrap().to_owned());
                (path, WORDS)
            }
            "Lookup text" => {
                shell.update_and_notify(|root| root.app.open_in_lookup(ira));
                shell.type_in("Text", WORDS);
                (world, WORDS)
            }
            _ => {
                shell.show_page(Page::World);
                shell.update_and_notify(|root| root.app.world_page.press_note(ira));
                if place == "World text" {
                    // A picture can take longer than the timer: it comes before the words to follow.
                    if !synced {
                        shell.type_in("Text", "The tide");
                        shell.capture("gpui-own-writes__01-writing__1200x800");
                    }
                    shell.type_in("Text", WORDS);
                    (world, WORDS)
                } else {
                    shell.choose_menu("Add field", "Edit text fields");
                    shell.type_text("Boatman");
                    (world, "splat_occupation: Boatman")
                }
            }
        };
        shell.update_and_notify(|root| root.checkpoint());
        shell.expect_no_target(DRAFTS, place);
        assert!(!locked(&mut shell), "{place}");
        let before = std::fs::read_to_string(&file).unwrap_or_default();
        assert!(!before.contains(words), "{place} waits for its timer");
        let outside = match place {
            "World field" => before.replacen(
                "splat_type: npc",
                "splat_type: npc\nsplat_occupation: Pilot",
                1,
            ),
            _ => format!("{before}\nA line from the other computer.\n"),
        };
        if synced {
            std::fs::write(&file, &outside).unwrap();
        }
        shell.click_through(&[SWITCHER, HARBOR]);
        let now = std::fs::read_to_string(&file).unwrap();
        if !synced {
            assert_ne!(shell.campaign().id, home, "{place}");
            assert!(now.contains(words), "{place}: {now}");
            continue;
        }
        assert_eq!((shell.campaign().id, &now), (home, &outside), "{place}");
        shell.expect_unclipped(Query::menu(HARBOR));
        let why = shell.read_app(|app| app.blocked_switch().expect("a file to look at"));
        shell.expect_words(why);
        if place == "World text" {
            shell.capture("gpui-own-writes__02-stays__1200x800");
        }
        shell.press("escape");
        shell.expect_unclipped("1 draft");
        assert!(shell.rail_warns(), "{place}: the line warns");
        // The row leads back to the DM's words from another page.
        shell.show_page(Page::Library);
        rows_open_their_work(&mut shell, &[row]);
        if place == "event" {
            // The Timeline has no field: its page offers the words beside the file.
            shell.click("id:timeline-copy-draft");
            let copied = shell.clipboard_text().unwrap();
            assert!(
                copied.contains("## Day 1") && copied.contains(WORDS),
                "{copied}"
            );
        }
    }
}

fn gallery<R>(shell: &mut Shell, read: impl FnOnce(&mut Gallery) -> R) -> R {
    shell.update(|root, _, cx| {
        cx.notify();
        read(root.gallery.as_mut().expect("the gallery"))
    })
}

fn pressed(shell: &mut Shell) -> String {
    gallery(shell, |g| std::mem::take(&mut g.pressed).join(","))
}

/// The kit's controls that keep state, on the gallery page.
#[test]
fn the_kit_parts_work() {
    let mut shell = Shell::new("gpui-kit", Seed::Campaign);
    shell.update_and_notify(|root| root.gallery = Some(Gallery::default()));
    shell.screen_reader();
    shell.capture("gpui-kit__01-gallery__1200x800");
    let roll = shell.accessible("Button", "Wolf · Roll 1d20 + 3: Stealth.");
    assert_eq!(
        roll["description"],
        "Right-click or press Shift+F10 for advantage or disadvantage."
    );
    // Save shows its ring after a click and loses it when the keyboard moves.
    shell.click("id:g-key");
    let focus = super::theme::colors().focus;
    let picture = shell.capture_pixels("gpui-kit__01a-save__1200x800");
    shell.expect_ring_color(&picture, "id:g-key", focus);
    // A blocked button takes the keyboard, says why, and never acts.
    let reason = "Paste your sign-in cookie first.";
    shell.press("tab");
    assert!(shell.shows_text(reason));
    let picture = shell.capture_pixels("gpui-kit__01a-blocked__1200x800");
    shell.expect_ring_color(&picture, "id:g-blocked", focus);
    let save = shell.expect_unclipped("id:g-key");
    assert!(!shell.paints(&picture, save, focus), "the ring left Save");
    shell.press("enter space tab");
    assert!(!shell.shows_text(reason));
    shell.click("id:g-blocked");
    assert_eq!(pressed(&mut shell), "Save");

    shell.click("id:g-undo");
    assert_eq!(pressed(&mut shell), "Undo save Bridge Ambush");

    let name = |shell: &mut Shell| gallery(shell, |g| g.name.clone());
    shell.type_in("Name", "Ashen");
    assert_eq!(name(&mut shell), "Ashen");
    shell.press("ctrl-a");
    shell.type_text("Mi");
    shell.expect_unclipped("Mira");
    shell.press("tab");
    shell.expect_no_target("Mira", "leaving the field hides its suggestion");
    shell.click_through(&["Name", "Mira"]);
    assert_eq!(name(&mut shell), "Mira");
    shell.press("ctrl-a");
    shell.type_text("Mi");
    shell.press("enter");
    assert_eq!(name(&mut shell), "Mira");
    gallery(&mut shell, |g| g.name = "Reset".into());
    shell.type_in("Name", "!");
    assert!(name(&mut shell).contains("Reset"));
    shell.press("ctrl-z ctrl-z");
    assert_eq!(name(&mut shell), "Reset", "Undo stops at the new name");
    shell.press("ctrl-shift-z");
    assert_eq!(name(&mut shell), "Reset!");

    // One menu at a time; a press outside only dismisses.
    let kind = |shell: &mut Shell| gallery(shell, |g| g.kind.unwrap().to_owned());
    shell.click_through(&["id:g-kind", "Spell"]);
    assert_eq!(kind(&mut shell), "Spell");
    assert_eq!(shell.accessible("ComboBox", "Kind")["value"], "Spell");
    shell.click("id:g-menu-button");
    assert_eq!(shell.accessible("Button", "Packages")["expanded"], true);
    shell.click("id:g-kind");
    shell.expect_no_target("Rename", "the first menu closed");
    shell.expect_unclipped("Spell");
    shell.click_through(&["id:g-menu-button", "Remember my sign-in"]);
    shell.expect_no_target("Rename", "the press closed the menu");
    assert!(!gallery(&mut shell, |g| g.remember));
    let box_size = shell.expect_unclipped("Remember my sign-in").size;
    assert!(
        box_size.height > super::theme::MIN_TARGET,
        "the label wraps"
    );
    shell.click("Remember my sign-in");
    assert!(gallery(&mut shell, |g| g.remember));
    // A press on a text field closes the menu and also puts the keyboard there.
    shell.click_through(&["id:g-menu-button", "Name"]);
    shell.expect_no_target("Rename", "the press closed the menu");
    shell.type_text("?");
    let typed = name(&mut shell);
    assert!(typed.contains('?') && typed.starts_with("Reset"), "{typed}");
    shell.press("backspace");
    assert_eq!(name(&mut shell), "Reset!");
    shell.in_window(|window, cx| kit::menu::open_item("g-layer-menu", "gone", window, cx));
    shell.expect_bounds(
        "Roll the bite",
        "the menu is open without its linked command",
    );
    shell.press("enter");
    assert_eq!(
        pressed(&mut shell),
        "",
        "Enter cannot run the first command instead"
    );
    shell.expect_bounds("Roll the bite", "the keyboard stayed in the menu");
    shell.press("escape");
    for (opener, item, keys, acted) in [
        ("Review skip", "Skip the bite", "enter", "Skip the bite"),
        ("Row actions", "Skip the bite", "enter", "Roll the bite"),
        (
            "Row actions",
            "Skip the bite",
            "down enter",
            "Skip the bite",
        ),
        ("Row actions", "Skip the bite", "escape", ""),
        ("id:g-menu-button", "Rename", "down enter", "Remove"),
        ("id:g-menu-button", "Rename", "end up enter", "Rename"),
        ("id:g-menu-button", "Rename", "r enter", "Remove"),
        ("id:g-menu-button", "Rename", "escape", ""),
    ] {
        shell.click(opener);
        shell.expect_bounds(item, "the menu is open");
        shell.press(keys);
        assert_eq!(pressed(&mut shell), acted, "{keys} in {opener}");
        shell.expect_no_target(item, keys);
    }
    shell.press("enter");
    shell.expect_bounds("Rename", "Escape gave the keyboard back to the button");
    shell.press("escape");
    shell.click("id:g-kind");
    shell.press("down enter");
    assert_eq!(kind(&mut shell), "Item", "it opens on its chosen item");

    shell.click("Rules and runs");
    for (key, expected) in [
        ("right", 2),
        ("right", 0),
        ("left", 2),
        ("ctrl-tab", 0),
        ("ctrl-shift-tab", 2),
    ] {
        shell.press(key);
        assert_eq!(gallery(&mut shell, |g| g.tab), expected, "{key}");
    }
    shell.click("Name");
    shell.press("end left");
    shell.type_text("X");
    assert_eq!(gallery(&mut shell, |g| g.tab), 2, "Left stays in the field");
    assert!(name(&mut shell).ends_with("X!"));

    // A dialog opens on its safe action, keeps the keyboard and covers the page.
    let open = |shell: &mut Shell| gallery(shell, |g| g.dialog);
    shell.click("Open dialog");
    shell.capture("gpui-kit__03-dialog__1200x800");
    shell.expect_primary("Save and close");
    shell.press("enter");
    assert!(!open(&mut shell));
    shell.expect_focus("Open dialog");
    shell.click("Open dialog");
    let focused = |shell: &mut Shell| shell.read_window(gpui::Window::focused).unwrap();
    let start = focused(&mut shell);
    for keys in ["tab", "shift-tab"] {
        shell.press(keys);
        assert!(focused(&mut shell) != start);
        shell.press(&format!("{keys} {keys} {keys}"));
        assert!(focused(&mut shell) == start, "{keys} goes round");
    }
    shell.click("Start fight");
    assert_eq!(pressed(&mut shell), "");
    shell.press("escape");
    assert!(!open(&mut shell));
    shell.click("Start fight");
    assert_eq!(pressed(&mut shell), "Start fight");
    the_picker_works(&mut shell);
}

fn the_picker_works(shell: &mut Shell) {
    use crate::gui::gallery::Fight;
    use kit::Pick;
    let picked = |shell: &mut Shell| gallery(shell, |g| g.picked.take());
    let search = "Find a fight";
    let (north, south) = (
        "Bridge Ambush · Encounters/North",
        "Bridge Ambush · Encounters/South",
    );
    shell.click("id:g-picker");
    shell.insert_text("Bridge Ambush");
    shell.expect_no_target("Fight 7", "typing filters");
    shell.press("enter");
    assert_eq!(
        picked(shell),
        None,
        "one name in two folders needs a choice"
    );
    shell.expect_unclipped(north);
    shell.expect_unclipped(south);
    shell.press("enter");
    assert_eq!(
        picked(shell),
        Some(Pick::Row(Fight(0))),
        "the next Enter takes it"
    );
    shell.type_in("id:g-picker", "Bridge Ambush");
    shell.capture("gpui-kit__04-picker-matches__1200x800");
    shell.press("escape");
    shell.expect_no_target("Clear search", "Escape clears the words first");
    shell.insert_text("ambush");
    shell.press("down enter");
    assert_eq!(picked(shell), Some(Pick::Row(Fight(1))));
    shell.expect_no_target(search, "a pick closes the picker");
    // An input method's Enter commits its words and picks nothing.
    shell.click("id:g-picker");
    shell.expect_bounds(&format!("{south} (checked)"), "the chosen fight");
    shell.update(|_, window, cx| kit::field::compose_in_focused_field("fi", window, cx));
    shell.press("enter");
    shell.expect_bounds(search, "the picker stays open");
    assert_eq!(picked(shell), None);
    shell.press("escape escape");
    // Escape also belongs to the input method, even in an empty search.
    shell.click("id:g-picker");
    shell.update(|_, window, cx| kit::field::compose_in_focused_field("fi", window, cx));
    shell.press("escape");
    shell.expect_bounds(search, "Escape during composition closed the picker");
    shell.expect_focus(search);
    shell.expect_bounds("Clear search", "the input kept the composed text");
    shell.press("escape escape");
    shell.expect_no_target(search, "Escape clears the search, then closes the picker");
    shell.type_in("id:g-picker", "zzz");
    shell.expect_words("No existing note matches.");
    assert!(!shell.shows_text("No choices match. Try fewer words."));
    shell.press("enter");
    assert_eq!(picked(shell), Some(Pick::Create("zzz".to_owned())));
    shell.click("id:g-picker");
    shell.press("enter");
    assert_eq!(picked(shell), Some(Pick::Clear));
    // The removal of a value is the last row, in view under the list that scrolls.
    shell.click("Change next fight");
    shell.insert_text("zzz");
    shell.expect_words("No choices match. Try fewer words.");
    assert!(!shell.shows_text("No existing note matches."));
    shell.press("escape");
    let list = shell.expect_bounds("Next fight choices", "the list");
    let removal = shell.expect_unclipped("Clear value");
    assert!(removal.top() >= list.bottom() && removal.left() >= list.left());
    shell.press("up up");
    shell.expect_unclipped("Fight 39");
    shell.press("down enter");
    assert_eq!(picked(shell), Some(Pick::Clear));
    shell.click("Change next fight");
    shell.screen_reader();
    shell.expect_accessible_focus("Find in Next fight");
    shell.press("tab up up");
    shell.expect_unclipped("Fight 39");
    shell.expect_accessible_focus("Fight 39");
    shell.press("down");
    shell.expect_accessible_focus("Clear value");
    shell.press("enter");
    assert_eq!(picked(shell), Some(Pick::Clear));
    shell.click("Change next fight");
    shell.insert_text("fight 7");
    shell.expect_no_target("Clear value", "words look for another fight");
    shell.press("escape escape");
    // A refused pick keeps the words and says why.
    shell.type_in("id:g-picker", "fight 7");
    shell.press("enter");
    let refused = "Fight 7 is in use. Pick another.";
    assert!(shell.shows_text(refused) && picked(shell).is_none());
    shell.press("backspace");
    assert!(!shell.shows_text(refused) && shell.has_target("Fight 2"));
    shell.click("Start fight");
    shell.expect_no_target(search, "the press outside closed it");
    assert_eq!(pressed(shell), "");
    gallery(shell, |g| {
        (g.fights, g.fight) = (Some(5_000), Some(Fight(4_990)))
    });
    shell.click("id:g-picker");
    let list = shell.expect_bounds("Fight choices", "the list");
    let chosen = shell.expect_bounds("Fight 4990 (checked)", "the chosen row");
    assert!(list.contains(&chosen.center()));
    shell.press("pageup enter");
    assert_eq!(picked(shell), Some(Pick::Row(Fight(4_982))));
    // A sync removes the row under the keyboard: Enter picks nothing in its place.
    gallery(shell, |g| g.fight = None);
    shell.click("id:g-picker");
    shell.press("down down");
    gallery(shell, |g| g.gone = Some(1));
    shell.press("enter");
    assert_eq!(picked(shell), None);
    // The row comes back above the chosen one: Enter takes the chosen fight, not its old place.
    shell.press("escape");
    shell.click("id:g-picker");
    shell.press("down down down");
    gallery(shell, |g| g.gone = None);
    shell.press("enter");
    assert_eq!(picked(shell), Some(Pick::Row(Fight(3))));
}

/// A drag is saved once, at its end; Home and a double-click give the natural width back.
#[test]
fn columns_keep_the_widths_the_dm_drags() {
    let mut shell = Shell::new("gpui-columns", Seed::Campaign);
    super::pages::encounters::tests::ready(&mut shell);
    let saved = |shell: &mut Shell, key: &str| shell.read(|r| r.app.ui_store.saved_width(key));
    let rail = |shell: &mut Shell| f32::from(shell.read_root_window(super::SplatRoot::rail_width));
    let edge = |shell: &mut Shell| {
        shell
            .expect_bounds("Resize navigation column", "the rail's splitter")
            .center()
    };
    let natural = rail(&mut shell);
    let start = edge(&mut shell);
    shell.click_at(start);
    shell.press("left");
    assert_eq!(saved(&mut shell, "navigation"), None);
    let wide = point(px(200.), start.y);
    shell.hold_and_move(start, wide);
    assert_eq!(rail(&mut shell), 200.);
    assert_eq!(saved(&mut shell, "navigation"), None);
    shell.release(wide);
    assert_eq!(saved(&mut shell, "navigation"), Some(200.));
    let at = edge(&mut shell);
    shell.drag(at, point(px(600.), at.y));
    assert_eq!(rail(&mut shell), 320.);
    shell.press("home");
    assert_eq!(rail(&mut shell), natural);
    let at = edge(&mut shell);
    shell.drag(at, wide);
    let at = edge(&mut shell);
    shell.click_at_count(at, 1);
    shell.click_at_count(at, 2);
    assert_eq!(saved(&mut shell, "navigation"), None);

    // Lookup and Notes share the side panel's width.
    shell.press("ctrl-k");
    let side = |shell: &mut Shell| shell.read_root_window(super::SplatRoot::side_width);
    let before = side(&mut shell).unwrap();
    let at = shell.expect_bounds("Resize Lookup column", "its splitter");
    shell.drag(at.center(), point(at.center().x - px(60.), at.center().y));
    shell.press("left ctrl-j");
    assert!(shell.notes_open());
    assert_eq!(side(&mut shell), Some(before + px(76.)));
    shell.press("ctrl-j ctrl-k escape");
    assert_eq!(side(&mut shell), None);

    shell.click("Library");
    let key = "library_entries";
    let list = |shell: &mut Shell| shell.expect_bounds("column library_entries", "the entries");
    let before = list(&mut shell);
    let at = point(before.right(), before.center().y);
    shell.drag(at, point(at.x + px(50.), at.y));
    let width = saved(&mut shell, key).expect("the dragged width");
    shell.press("right");
    assert_eq!(saved(&mut shell, key), Some(width + 16.));
    shell.press("left left home");
    assert_eq!(saved(&mut shell, key), None);
    assert_eq!(list(&mut shell).size.width, before.size.width);
}

/// GPUI draws no frame while nothing changes, so a press can come long after the last clock.
#[test]
fn a_press_long_after_the_last_frame_keeps_its_undo() {
    let mut shell = Shell::new("gpui-still-press", Seed::Campaign);
    shell.click_through(&["Timeline", "Start Day 1"]);
    let undo = || {
        let names = kit::probe::names();
        names.iter().any(|n| n.starts_with("Undo add Long rest"))
    };
    let add = shell.scroll_into_view("Add long rest to Timeline");
    shell.hold_and_move(add, add);
    splat_design::frame_clock::set(-1000.);
    shell.release(add);
    assert!(undo());
    let before = shell.event_count();
    // The pointer only gives Add the keyboard: it is released away from it.
    let add = shell.scroll_into_view("Add long rest to Timeline");
    shell.hold_and_move(add, point(add.x, px(5.)));
    shell.release(point(add.x, px(5.)));
    shell.key_down("space");
    splat_design::frame_clock::set(-1000.);
    shell.key_up("space");
    assert_eq!(shell.event_count(), before + 1);
    assert!(undo());
}

fn draft_ash_rule(shell: &mut Shell, words: &str) {
    shell.click("Library");
    super::pages::library::tests::loaded(shell);
    super::pages::library::tests::scope(shell, "Ashen Marches");
    shell.click_through(&["Ash Exposure · Rule", "Markdown", "Markdown editor"]);
    shell.press("ctrl-end");
    shell.type_text(words);
    assert!(shell.library_dirty());
}

#[test]
fn ctrl_s_saves_only_the_page_shown() {
    let mut shell = Shell::new("gpui-ctrl-s", Seed::Campaign);
    draft_ash_rule(&mut shell, " More ash.");
    shell.click("Encounters");
    let paused = shell.read_app(|app| app.encounters.paused_run().unwrap().path.clone());
    shell.click(&format!("id:edit:{}", paused.display()));
    shell.click_through(&["id:roster-menu:actor_wolf_1-button", "Move down"]);
    assert!(shell.encounter_dirty());
    // The locked switcher still opens, says why and leads to the draft that locks it.
    let reason = "Save or discard your changes to change campaigns.";
    let was = shell.campaign().id;
    shell.click("Active campaign: The Emberfall Marches");
    assert!(shell.shows_text(reason));
    let encounter = "Bridge Ambush · Encounters";
    shell.expect_no_target(encounter, "it can wait for its campaign");
    shell.capture("gpui-switcher-locked__01-reason__1200x800");
    let bar = shell.expect_unclipped("Window results");
    let notes = shell.expect_unclipped("Read-aloud and notes");
    assert!(!bar.intersects(&notes), "{bar:?} over the notes {notes:?}");
    shell.click("Close campaign");
    assert!(shell.campaign().id == was && shell.shows_text(reason));
    shell.press("escape");
    assert!(!shell.shows_text(reason));
    shell.press("enter tab shift-tab");
    assert!(shell.shows_text(reason) && shell.read_window(kit::menu::keyboard_inside));
    shell.click_starting("Ash Exposure · Library");
    assert_eq!(shell.page(), Page::Library);
    shell.click_through(&[DRAFTS, encounter]);
    assert_eq!(shell.page(), Page::Encounters);
    // A menu or a field in Lookup keeps both page drafts untouched.
    shell.click("id:roster-menu:actor_wolf_1-button");
    shell.press("ctrl-s escape ctrl-k ctrl-s");
    assert!(shell.encounter_dirty() && shell.library_dirty());
    shell.press("escape ctrl-s");
    assert!(!shell.encounter_dirty() && shell.library_dirty());
    // Ctrl+S saves the page chosen in the rail.
    shell.click("Library");
    shell.press("ctrl-s");
    super::pages::library::tests::loaded(&mut shell);
    assert!(!shell.library_dirty());

    use super::pages::sessions::tests::{Corner, page_blank, play_new_session, session_file};
    shell.update_app(play_new_session);
    shell.click("Encounters");
    shell.click_through(&["id:roster-menu:actor_wolf_1-button", "Move up"]);
    assert!(shell.encounter_dirty());
    shell.press("ctrl-j ctrl-end");
    shell.type_text("The ford.");
    let path = session_file(&mut shell);
    let saved = || {
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("The ford.")
    };
    assert!(!saved());
    // The roster takes the keyboard for its own scroll. The edge of the page is under it.
    let blank = page_blank(&mut shell, Corner::BottomLeft) + gpui::point(px(0.), px(12.));
    shell.click_at(blank);
    shell.press("ctrl-s");
    assert!(
        saved() && shell.encounter_dirty(),
        "only the pinned note saves"
    );
}

/// A menu follows the item under the keyboard by its key, and goes with its trigger or item.
#[test]
fn an_open_menu_follows_its_items() {
    use kit::{Button, Dropdown, MenuButton, MenuItem};
    let mut shell = Shell::new("gpui-menu-gone", Seed::Campaign);
    let shown = Rc::new(Cell::new(true));
    let chosen: Rc<RefCell<Vec<usize>>> = Rc::default();
    let listed = |rows: &[(usize, &str)]| -> Vec<(usize, String)> {
        rows.iter()
            .map(|(id, name)| (*id, (*name).into()))
            .collect()
    };
    let twins = listed(&[(1, "Session"), (2, "Session"), (3, "Session 3")]);
    let sessions = Rc::new(RefCell::new(twins.clone()));
    let (draws, choose, options) = (shown.clone(), chosen.clone(), sessions.clone());
    shell.show_preview(Rc::new(move |_, _, _| {
        let choose = choose.clone();
        let rows = options.borrow().clone();
        let linked = rows
            .clone()
            .into_iter()
            .filter(|row| row.1.ends_with("linked"));
        let session = Dropdown::keyed("sync-session", "Session", rows, None)
            .on_select(move |id, _, _| choose.borrow_mut().push(*id));
        let session = linked.fold(session, |menu, (id, _)| {
            menu.blocked_choice(id, "This one is linked to another campaign.")
        });
        let more = MenuButton::new("gone-menu", Button::secondary("gone-more", "More"))
            .item(MenuItem::new("Rename"));
        kit::flex_row()
            .child(gpui::div().w(px(140.)).child(session))
            .children(draws.get().then_some(more))
            .into_any_element()
    }));
    let redraw = |shell: &mut Shell| shell.update(|_, _, cx| cx.notify());
    shell.click("More");
    shell.expect_bounds("Rename", "the menu is open");
    shown.set(false);
    redraw(&mut shell);
    assert!(!shell.read_window(kit::menu::any_open));
    shell.press("ctrl-k escape");
    shell.click("id:sync-session");
    shell.press("down");
    *sessions.borrow_mut() = listed(&[(2, "Renamed"), (3, "Session 3")]);
    redraw(&mut shell);
    shell.press("enter");
    assert_eq!(chosen.take(), [2], "the renamed twin");
    // The active row goes or is blocked: none is active, and the menu keeps the keyboard.
    for (row, next, after) in [
        ("home", 2, [(2, "Session"), (3, "Session 3")]),
        ("end", 1, [(1, "Session"), (2, "Session")]),
        ("home", 2, [(1, "Session linked"), (2, "Session")]),
    ] {
        *sessions.borrow_mut() = twins.clone();
        redraw(&mut shell);
        shell.click("id:sync-session");
        shell.press(row);
        sessions.replace(listed(&after));
        redraw(&mut shell);
        shell.press("enter");
        assert!(chosen.borrow().is_empty(), "{row}: {chosen:?}");
        assert!(shell.read_window(kit::menu::keyboard_inside), "{row}");
        shell.press("down enter");
        assert_eq!(chosen.take(), [next]);
    }

    // A page is what is in view, also when each second row has two lines.
    let words = |id| format!("Session {id}{}", if id % 2 == 1 { " linked" } else { "" });
    sessions.replace((10..90).map(|id| (id, words(id))).collect());
    redraw(&mut shell);
    shell.click("id:sync-session");
    let mut top = |id: usize| shell.expect_bounds(&format!("Session {id}"), "a row").top();
    let (first, pair) = (top(10), top(12) - top(10));
    let view = shell.read_window(kit::menu::layer_scroll).unwrap();
    let view = view.bounds().size.height;
    shell.press("pagedown enter");
    let to = first + pair * ((chosen.take()[0] - 10) / 2) as f32;
    assert!(to < first + view && to + pair * 2. > first + view, "{to:?}");
    shell.click("id:sync-session");
    shell.press("pagedown pageup enter");
    assert_eq!(chosen.take(), [10]);
}

/// The editor's own edit keeps the DM's Undo history under it; words from elsewhere end it.
#[test]
fn a_program_write_keeps_the_text_undo_when_it_is_the_fields_own() {
    use kit::{EditorHandle, TextEditor};
    let mut shell = Shell::new("gpui-text-undo", Seed::Campaign);
    let editor = shell.update(|_, window, cx| EditorHandle::new(window, cx));
    let words: Rc<RefCell<String>> = Rc::default();
    let (shown, model) = (editor.clone(), words.clone());
    shell.show_preview(Rc::new(move |_, _, _| {
        let typed = model.clone();
        TextEditor::new("undo-editor", model.borrow().clone())
            .handle(&shown)
            .name("Undo editor")
            .on_change(move |now: &str, _, _| *typed.borrow_mut() = now.to_owned())
            .into_any_element()
    }));
    let show = |shell: &mut Shell, now: &'static str, own: bool| {
        shell.update(|_, window, cx| {
            *words.borrow_mut() = now.to_owned();
            if own {
                editor.show_words(now, window, cx);
            }
        });
        shell.press("ctrl-z");
        shell.inspect(|cx| editor.words(cx).to_string())
    };
    shell.type_in("Undo editor", "Ash");
    assert_eq!(show(&mut shell, "Ash falls", true), "Ash");
    assert_eq!(show(&mut shell, "From disk", false), "From disk");
}

/// The copy dialog over the Library, then the close prompt over a draft.
#[test]
fn dialogs() {
    let mut shell = Shell::new("dialogs", Seed::Campaign);
    let long = "The Long and Weary Watch over the Drowned Ford of the Emberfall Marches";
    let watch = crate::library::note_text(long, "rule", None);
    std::fs::write(shell.campaign().path.join("Watch.md"), &watch).unwrap();
    shell.block_campaign_drafts();
    shell.click("Library");
    super::pages::library::tests::loaded(&mut shell);
    shell.click("Spells");
    shell.click_starting("Acid Arrow ·");
    use super::pages::library::tests::wait_for_copy_plan as planned;
    let open_copy = |shell: &mut Shell| {
        shell.click("Copy to…");
        planned(shell);
    };
    open_copy(&mut shell);
    let saved =
        |shell: &mut Shell| crate::unsaved::tests::checkpoint(shell, "library-copy").is_some();
    assert!(!saved(&mut shell), "a dialog with no change is no draft");
    // The backdrop takes a press over the splitter under it.
    let list = shell.expect_bounds("column library_entries", "the list");
    shell.click_at(point(list.right(), list.bottom() - px(4.)));
    shell.press("right");
    let after = shell.expect_bounds("column library_entries", "the list");
    assert_eq!(after.size, list.size);
    shell.click_through(&["Suggestions for Folder", "Main folder"]);
    let destination = |shell: &mut Shell| {
        shell.read_app(|app| {
            let dialog = app.copy_dialog.as_ref();
            dialog.map(|dialog| (dialog.folder.clone(), dialog.destination))
        })
    };
    let first = destination(&mut shell).unwrap();
    assert!(first.0.is_empty());
    shell.click("Destination");
    shell.press("down enter");
    assert_ne!(destination(&mut shell).unwrap(), first);
    shell.click("Destination");
    shell.press("up enter");
    shell.click("Destination");
    shell.press("escape");
    assert!(!shell.read_window(kit::menu::any_open));
    assert_eq!(destination(&mut shell).unwrap(), first);
    shell.press("escape");
    assert!(destination(&mut shell).is_none());
    shell.expect_focus("Copy to…");
    // A button that waits is drawn without its border.
    let places =
        |shell: &mut Shell| ["Cancel", "Copy"].map(|name| shell.expect_unclipped(name).center());
    shell.click_through(&["Copy to…", "Clear changes"]);
    shell.press("escape");
    shell.click("Copy to…");
    let check = shell.update(|root, _, cx| {
        cx.notify();
        root.app.copy_dialog.as_mut().unwrap().hold()
    });
    shell.expect_words("Checking content dependencies…");
    let checking = places(&mut shell);
    drop(check);
    shell.update_and_notify(|_| ());
    shell.expect_words("Content loading stopped.");
    assert_eq!(places(&mut shell), checking, "a check that stopped");
    shell.click("Try again");
    planned(&mut shell);
    let drafts = |shell: &mut Shell| {
        shell.update(|root, _, _| {
            let names = root.unsaved_work().into_iter().map(|work| work.name);
            names
                .filter(|name| name.starts_with("Copy"))
                .collect::<Vec<_>>()
        })
    };
    let unchanged = places(&mut shell);
    assert_eq!(checking, unchanged, "the check of the entry moves nothing");
    let none = Vec::<String>::new();
    assert_eq!(drafts(&mut shell), none);
    assert!(!saved(&mut shell));
    shell.click("Copy name");
    shell.press("ctrl-f ctrl-a");
    shell.type_text("Watch Arrow");
    shell.wait_until("the plan names the new file", |root| {
        let dialog = root.app.copy_dialog.as_ref().unwrap();
        dialog.name == "Watch Arrow" && dialog.plan().is_some()
    });
    assert_eq!(drafts(&mut shell), ["Copy · Watch Arrow"]);
    assert!(saved(&mut shell));
    let clear = shell.expect_unclipped("Clear changes");
    assert_eq!(places(&mut shell), unchanged, "a name without the warning");
    shell.press("ctrl-a backspace");
    shell.expect_words("Enter a note name without path separators or line breaks.");
    assert_eq!(places(&mut shell), unchanged, "a refused name");
    let taken = shell.campaign().path.join("Spells/Taken.md");
    splat_campaign::file_batch::outside::create(&taken, "Words of the DM.").unwrap();
    super::pages::library::tests::expect_a_taken_name(&mut shell, |shell| shell.type_text("Taken"));
    shell.capture("dialogs__03a-copy-taken__1200x800");
    std::fs::remove_file(&taken).unwrap();
    shell.press("ctrl-a");
    shell.type_text("Watch Arrow");
    assert!(clear.right() < unchanged[0].x);
    shell.capture("dialogs__03-copy-renamed__1200x800");
    shell.click("Clear changes");
    let undo = shell.expect_unclipped("Undo clear");
    assert_eq!(undo.left(), clear.left());
    assert_eq!(places(&mut shell), unchanged, "a cleared form");
    assert_eq!(drafts(&mut shell), none);
    assert!(!saved(&mut shell), "a cleared form is no draft");
    shell.press("enter");
    shell.expect_unclipped("Clear changes");
    shell.click("Copy name");
    let before = shell.read_app(|app| app.library.total());
    shell.press("enter");
    super::pages::library::tests::loaded(&mut shell);
    assert_eq!(shell.read_app(|app| app.library.total()), before + 1);
    assert!(shell.read_app(|app| app.copy_dialog.is_none()));
    assert_eq!(
        shell
            .read_app(|app| app.library.open_name().map(str::to_owned))
            .as_deref(),
        Some("Watch Arrow")
    );

    // The warning has two lines for a long name too.
    let id = splat::content::Entry::parse("Watch.md", &watch).unwrap().id;
    shell.update_and_notify(|root| {
        root.app.library.open_link_to(id, "Watch.md", None);
    });
    shell.click("Copy to…");
    shell.click_through(&["Destination", "Campaign · The Emberfall Marches"]);
    planned(&mut shell);
    shell.click("Copy name");
    let warned = |shell: &mut Shell| shell.has_text(|text| text.starts_with("Another entry has"));
    assert!(warned(&mut shell));
    let before = places(&mut shell);
    shell.capture("dialogs__04-copy-long-name__1200x800");
    shell.press("end backspace");
    assert!(!warned(&mut shell));
    assert_eq!(places(&mut shell), before, "a long name");
    shell.click("Clear changes");
    shell.press("escape");

    draft_ash_rule(&mut shell, " Draft ruling.");
    let file = shell.read_app(|app| app.library.open_file().unwrap());
    assert!(!shell.close_window());
    let picture = shell.capture_pixels("dialogs__06-unsaved-changes-on-close__1200x800");
    shell.expect_ring_color(&picture, "id:close-stay", super::theme::colors().focus);
    for (key, page) in [("escape", Page::Timeline), ("enter", Page::Library)] {
        shell.press("escape");
        shell.show_page(Page::Timeline);
        assert!(!shell.close_window());
        shell.expect_unclipped("Go back to Ash Exposure in Library");
        shell.press(key);
        assert!(!shell.asks_before_closing() && shell.library_dirty());
        assert_eq!(shell.page(), page, "{key}");
    }
    // The layers and the prompt belong to this window alone; F6 moves nothing under them.
    shell.press("f1");
    let focused = |shell: &mut Shell| shell.read_window(gpui::Window::focused);
    let in_panel = focused(&mut shell);
    shell.press("f6");
    assert!(focused(&mut shell) == in_panel);
    assert!(!shell.in_another_window(kit_escape));
    assert!(shell.read_window(super::keys::open));
    shell.press("ctrl-q");
    assert!(!shell.read_window(super::keys::open));
    let under = focused(&mut shell);
    shell.press("f6 shift-f6");
    assert!(focused(&mut shell) == under);
    assert!(!shell.in_another_window(kit_escape));
    assert!(shell.asks_before_closing());
    let read = || std::fs::read_to_string(&file).unwrap();
    assert!(!read().contains("Draft ruling."));
    assert!(shell.click_to_close("Save and close"));
    assert!(read().contains("Draft ruling."));
}

fn kit_escape(window: &mut gpui::Window, cx: &mut gpui::App) -> bool {
    kit::menu::any_open(window, cx)
        || kit::menu::close_open_popup(window, cx)
        || kit::dialog::any_open(window, cx)
        || kit::dialog::escape_open_dialog(window, cx)
}

/// A decision to lose changes covers only the changes that the prompt named.
#[test]
fn discard_and_close_leaves_the_file() {
    let mut shell = Shell::new("dialogs-discard", Seed::Campaign);
    shell.block_campaign_drafts();
    draft_ash_rule(&mut shell, " Draft ruling.");
    let file = shell.read_app(|app| app.library.open_file().unwrap());
    let before = std::fs::read_to_string(&file).unwrap();
    assert!(!shell.close_window());
    shell.press("escape");
    shell.click_through(&["id:nav-Session", "New session"]);
    assert!(!shell.close_window());
    // An edit arrives while the warning is open.
    let library_only = shell.update(|root, _, _| root.unsaved_items());
    shell.update_and_notify(|root| {
        use crate::sessions::page::FormField;
        let sessions = &mut root.app.sessions;
        sessions.gv_form_set(FormField::Title, "A winter night");
        sessions.gv_form_set(FormField::Date, "2026-");
    });
    assert!(!shell.update(|root, _, _| root.close_and_lose(&library_only)));
    assert!(shell.bounds("Save and close").is_none());
    assert!(shell.click_to_close("Close without saving"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
}

/// Each page keeps its search, selection and tab while the DM visits the others.
#[test]
fn nav_state() {
    let mut shell = Shell::new("nav-state", Seed::Campaign);
    shell.click("Library");
    super::pages::library::tests::loaded(&mut shell);
    shell.type_in("id:library-search", "dragon");
    shell.click_starting("Adult Black Dragon ·");
    shell.click("Party");
    shell.wait_until("the party is read", |root| {
        !root.app.party.reader.members.is_empty() && !root.app.party.reader.loading()
    });
    let member = |root: &super::SplatRoot| root.app.party.current().map(|now| now.to_string());
    // Beside Lookup the list shows. Back brings back the list, or the sheet that the DM opened.
    let second = "id:party-member-9100002";
    // Between the two the DM opens another member, so a step has something to put back.
    shell.press("ctrl-k");
    let first = shell.read(member);
    shell.update_app(|app| app.sessions.party_bar = Some(true));
    let back = |shell: &mut Shell, steps: usize| {
        (0..steps).for_each(|_| shell.click("Go back"));
        assert_eq!(shell.page(), Page::Party);
        (shell.read(member), shell.has_target("Back to the party"))
    };
    shell.click("Session");
    shell.click_starting("Iselle Marrowind · HP ");
    assert_eq!(back(&mut shell, 2), (first.clone(), false), "the list");
    shell.expect_unclipped(second);
    shell.click_through(&[second, "Session"]);
    shell.click_starting("Brannoch Vale · HP ");
    let opened = (Some("9100002".to_owned()), true);
    assert_eq!(back(&mut shell, 2), opened, "the sheet");
    shell.press("ctrl-k escape");
    shell.click_through(&[second, "Equipment"]);
    let party = |root: &super::SplatRoot| (member(root), root.pages.party.page);
    let before = shell.read(party);
    shell.click("Encounters");
    let paused = shell.read_app(|app| app.encounters.paused_run().unwrap().path.clone());
    shell.click(&format!("id:edit:{}", paused.display()));
    let start = shell.read_app(|app| app.encounters.start_button().map(|start| start.word));
    assert_eq!(start, Some("Resume fight"));
    shell.click_through(&["Campaign", "Rules and runs", "Settings", "Library"]);
    assert_eq!(shell.library_search(), "dragon");
    shell.target_starting("Adult Black Dragon ·");
    shell.click("Campaign");
    assert!(shell.read_app(|app| app.campaign_tab() == CampaignTab::RunSettings));
    shell.click("Party");
    assert_eq!(shell.read(party), before);
    shell.click("Encounters");
    assert!(shell.encounter_editor_open());
    // The place of a member who left the party takes no step, with the list or with the sheet.
    shell.press("ctrl-k");
    for id in ["9100002", "9100003"] {
        shell.click_through(&["Settings", "Party"]);
        if id == "9100002" {
            shell.click("Back to the party");
        } else {
            shell.click(&format!("id:party-member-{id}"));
        }
        assert_eq!(shell.read(member).as_deref(), Some(id));
        shell.click("Library");
        shell.update_app(|app| {
            let mut left = app.party.reader.members.clone();
            left.retain(|member| member.id != id);
            app.party.reader.simulate_roster(left);
        });
        shell.click("Go back");
        assert_eq!(shell.page(), Page::Settings, "{id} left the party");
    }
}

/// A list shows the same row at the same place after a visit, a sync and another campaign.
#[test]
fn a_list_keeps_its_place_after_a_visit() {
    let mut shell = Shell::sized("gpui-list-places", Seed::World, 960., 420.);
    let here = shell.campaign();
    let sessions = crate::sessions::folder(&here).expect("the sessions folder");
    std::fs::create_dir_all(&sessions).unwrap();
    let write_session = |number: u32| {
        let id = uuid::Uuid::from_u128(0x5e55_0000 + u128::from(number));
        let date = match number {
            0 => "2025-12-31".to_owned(),
            day => format!("2026-01-{day:02}"),
        };
        let text = format!(
            "---\nsession_id: {id}\nsession_number: {number}\nsession_title: Road {number}\nsession_date: {date}\n---\n\nNotes.\n"
        );
        std::fs::write(sessions.join(format!("Session {number}.md")), text).unwrap();
        id
    };
    let today = write_session(1);
    (2..=20).for_each(|number| _ = write_session(number));
    shell.update_app(|app| {
        app.sessions.refresh();
        app.sessions.select(app.sessions.current());
    });
    let folder = here.path.join("Places");
    std::fs::create_dir_all(&folder).unwrap();
    let write_place = |name: &str| {
        let text = format!("# {name}\n\nA place on the road.\n");
        std::fs::write(folder.join(format!("{name}.md")), text).unwrap();
    };
    (1..=30).for_each(|number| write_place(&format!("Place {number}")));
    shell.reload_index(None);
    shell.click("Session");
    shell.choose_menu("Left panel view", "All sessions");
    let session = shell.update_app(|app| {
        let list = app.sessions.gv_list();
        let first = app.sessions.gv_list_id(&list, 0).expect("a session");
        format!("id:session-row-{first}")
    });
    assert_eq!(shell.selected_session(), Some(today));
    let world = shell.update(|root, _, _| {
        let index = root.app.lookup.index().expect("the index").clone();
        let groups = root.app.world_page.groups(&index);
        let rows = groups.values().next().expect("a note");
        let row = root
            .app
            .world_page
            .list_row(&index, rows.get(0).expect("the first note").0);
        format!("{} · {}", row.name, row.detail)
    });
    for (page, row) in [("Session", &session), ("World", &world)] {
        if page != "Session" {
            shell.click(page);
        }
        let top = shell.expect_bounds(row, page);
        shell.turn_wheel(top.center(), -6.);
        let place = shell.expect_bounds(row, page);
        assert!(place.top() < top.top(), "{page}: {top:?} {place:?}");
        shell.click("Timeline");
        write_place("Yonder Hill");
        shell.reload_index(None);
        shell.click(page);
        assert_eq!(shell.bounds(row), Some(place), "{page}");
    }
    // A sync adds a session on each side of the row while another campaign is open.
    shell.click("Session");
    let place = shell.bounds(&session).expect("the session row");
    let other = shell.read_app(|app| {
        let mut ids = app.campaigns.all().iter().map(|campaign| campaign.id);
        ids.find(|&id| id != here.id).expect("another campaign")
    });
    let choose = |shell: &mut Shell, id| {
        shell.update_and_notify(move |root| root.app.campaigns.choose(Some(id)));
    };
    choose(&mut shell, other);
    write_session(0);
    write_session(21);
    choose(&mut shell, here.id);
    shell.update_app(|app| app.sessions.refresh());
    shell.wait_until("the sessions are read again", |root| {
        root.app.sessions.gv_notes().len() == 22
    });
    assert_eq!(shell.selected_session(), Some(today));
    assert_eq!(shell.bounds(&session), Some(place));
    // The first link after a visit to another campaign's Timeline selects its event.
    shell.update_app(|app| app.timeline.add(crate::timeline::Kind::Day, None));
    let event = shell.update_app(|app| {
        app.timeline.save();
        app.timeline.events()[0].id.to_string()
    });
    choose(&mut shell, other);
    shell.click_through(&["Timeline", "Session"]);
    choose(&mut shell, here.id);
    let link = event.clone();
    shell.update_and_notify(move |root| root.app.show_event(&link));
    assert_eq!(shell.page(), Page::Timeline);
    let selected = shell.read_app(|app| app.timeline_page.selected.clone());
    assert_eq!(selected.as_deref(), Some(event.as_str()));
}

/// A search with no match says its words. Clear is under the line, and Escape goes from the empty
/// search to the list.
#[test]
fn a_search_with_no_match_is_cleared_under_its_line() {
    let mut shell = Shell::new("gpui-no-match", Seed::Campaign);
    shell.expect_index();
    for (page, field, things) in [
        (
            Page::Encounters,
            "Search encounters, groups and fights by name",
            "encounters",
        ),
        (Page::Library, "Search the Library", "entries"),
        (Page::Timeline, "Search the timeline", "events"),
    ] {
        shell.show_page(page);
        if page == Page::Library {
            shell.wait_until("the Library is read", |root| root.app.library.settled());
        }
        if page == Page::Timeline {
            shell.update_app(|app| app.timeline.add(crate::timeline::Kind::Day, None));
        }
        shell.type_in(field, "zzqq");
        let subject = match page {
            Page::Encounters => "ready encounters",
            _ => things,
        };
        shell.expect_words(&format!("No {subject} match “zzqq”."));
        for (width, height) in [(960., 640.), (1920., 1080.), (1200., 800.)] {
            shell.resize(width, height);
            shell.expect_unclipped("Clear the search");
            // The pane beside an empty list does not send the DM to the list.
            let next = match page {
                Page::Encounters => "Change the search to see encounters, groups and fights.",
                _ => &format!("No {things} match “zzqq”."),
            };
            shell.expect_words(next);
            shell.capture(&format!("gpui-no-match__{things}__{width}x{height}"));
        }
        // The button, or the first Escape, empties the search. The next Escape goes to the list.
        for clear in ["the button", "Escape"] {
            shell.replace_in(field, "zzqq");
            match clear {
                "Escape" => shell.press("escape"),
                _ => shell.click("Clear the search"),
            }
            shell.expect_no_target("Clear the search", clear);
            shell.expect_focus(field);
        }
        shell.press("escape");
        let field = shell.expect_unclipped(field);
        let focused = super::kit::probe::focused();
        assert!(
            focused.is_none_or(|(at, _)| !field.contains(&at.center())),
            "{things}: the keyboard is in the list"
        );
        shell.expect_unclipped("Keyboard row");
    }
}

/// A form can hide what the page showed. Its first Ctrl+Z names the change, also when the act is one
/// that the page would show.
#[test]
fn undo_from_a_page_form_asks_first() {
    type Open = fn(&mut Shell);
    type Act = fn(&mut crate::Splat, Rc<Cell<bool>>);
    const NAMED: &str = "Made the change. Press again to undo.";
    let new_form: Open = |shell| shell.press("ctrl-n");
    let mut shell = Shell::new("undo-from-a-page-form", Seed::Campaign);
    shell.expect_index();
    let forms: [(&str, Page, Open, Act); 7] = [
        ("new session", Page::Sessions, new_form, |app, back| {
            let every_page = uuid::Uuid::nil();
            change(&mut app.sessions.acts, every_page, back);
        }),
        ("new note", Page::World, new_form, |app, back| {
            let page = format!("{}/test", app.campaigns.active_id().unwrap());
            change(&mut app.world_page.acts, page, back);
        }),
        ("new entry", Page::Library, new_form, |app, back| {
            change(&mut app.library.acts, "test", back);
        }),
        ("new character", Page::Party, new_form, |app, back| {
            change(&mut app.party.acts, "test", back);
        }),
        (
            "creature of an encounter",
            Page::Encounters,
            |shell| {
                super::pages::encounters::tests::ready(shell);
                super::pages::encounters::tests::open_encounter(shell, "Shrine of Cinders");
                shell.type_in("New creature", "Ash Wight");
            },
            |app, back| change(&mut app.encounters.acts, "test", back),
        ),
        // Beside Lookup, open from here on, the form stands alone, with no card of a member.
        (
            "new character beside Lookup",
            Page::Party,
            |shell| {
                shell.press("ctrl-n ctrl-k");
                shell.click(Query::under("party-hand-scroll:new", "Name"));
                shell.expect_target("Back to the party", "the form stands alone");
                let form = shell.read_app(|app| app.party.by_hand.form.clone());
                assert!(form.is_some_and(|form| form.of.is_none()), "not saved");
            },
            |app, back| change(&mut app.party.acts, "test", back),
        ),
        (
            "saved character",
            Page::Party,
            |shell| {
                shell.press("ctrl-n");
                for (field, words) in [
                    ("Name", "Ana Brightwater"),
                    ("Armor class", "15"),
                    ("Maximum HP", "22"),
                ] {
                    shell.replace_in(Query::under("party-hand-scroll:new", field), words);
                }
                shell.press("ctrl-s");
                assert_eq!(shell.read_app(|app| app.party.by_hand.members().len()), 1);
                shell.click(Query::under("party-hand-scroll:new", "Name"));
            },
            |app, back| change(&mut app.party.acts, "test", back),
        ),
    ];
    for (form, page, open, act) in forms {
        shell.show_page(page);
        shell.settle();
        open(&mut shell);
        let back = Rc::new(Cell::new(false));
        shell.update_app(|app| act(app, back.clone()));
        shell.type_text("The gate");
        shell.press("tab ctrl-z");
        assert!(!back.get(), "{form}: the form hides the change");
        shell.expect_contains(NAMED);
        shell.press("ctrl-z");
        assert!(back.get(), "{form}: the second press");
        shell.press("escape");
    }
}

/// An edit of a field and an act on the page: the key takes the one that came last.
#[test]
fn ctrl_z_in_a_field_takes_what_came_last() {
    let mut shell = Shell::new("undo-in-a-field", Seed::Groups);
    shell.expect_index();
    let rows = |shell: &mut Shell| {
        shell.read_app(|app| {
            let page = &app.encounters;
            (
                page.search.clone(),
                page.open.group.as_ref().map_or(0, |group| group.rows.len()),
            )
        })
    };
    shell.show_page(crate::Page::Encounters);
    shell.settle();
    shell.click("New group…");
    shell.type_in("Find a creature", "gold");
    shell.click("Add Adult Gold Dragon");
    shell.settle();
    assert_eq!(rows(&mut shell), ("gold".to_owned(), 1));
    let member = |shell: &mut Shell| {
        shell.read_app(|app| app.encounters.open.group.as_ref().unwrap().rows[0].clone())
    };
    let added = member(&mut shell);
    for (words, count) in [("gold", 0), ("", 0)] {
        shell.press("ctrl-z");
        assert_eq!(rows(&mut shell), (words.to_owned(), count), "Ctrl+Z");
    }
    shell.press("ctrl-shift-z");
    assert_eq!(rows(&mut shell), ("gold".to_owned(), 0), "Ctrl+Shift+Z");
    // Redo restores the search first, then the same creature.
    shell.press("ctrl-shift-z");
    assert_eq!(rows(&mut shell), ("gold".to_owned(), 1));
    assert_eq!(member(&mut shell), added);
    shell.press("ctrl-shift-z");
    shell.expect_contains("Nothing more to redo.");
    // The other way round: the words are newer than the creature.
    shell.type_in("Find a creature", " dragon");
    shell.press("ctrl-z");
    assert_eq!(rows(&mut shell).1, 1, "the creature stays");
    // The words before the creature are older, also when the DM comes back from another program.
    shell.press("ctrl-z");
    assert_eq!(
        rows(&mut shell),
        ("gold".to_owned(), 0),
        "then the creature"
    );
    shell.click("Add Adult Gold Dragon");
    shell.focus_window_again();
    shell.press("ctrl-z");
    assert_eq!(rows(&mut shell), ("gold".to_owned(), 0), "after Alt+Tab");

    type Act = fn(&mut crate::Splat, Rc<Cell<bool>>);
    let places: [(crate::Page, &str, Act); 3] = [
        (crate::Page::Library, "Search the Library", |app, back| {
            swap(&mut app.library.acts, back)
        }),
        (crate::Page::World, "Search the world", |app, back| {
            swap(&mut app.world_page.acts, back)
        }),
        (crate::Page::Party, "Maximum HP", |app, back| {
            swap(&mut app.party.acts, back)
        }),
    ];
    // World shows its search over notes only.
    let mut shell = Shell::new("undo-in-a-field-of-a-page", Seed::World);
    shell.expect_index();
    // The words of a note are newer than the act before them.
    super::pages::sessions::tests::new_session_on_page(&mut shell, "The gate");
    shell.show_page(crate::Page::Library);
    shell.click("Search the Library");
    shell.type_text("77");
    shell.press("f15");
    let back = Rc::new(Cell::new(false));
    shell.update_app(|app| swap(&mut app.library.acts, back.clone()));
    shell.press("ctrl-j");
    shell.click("Note text");
    shell.type_text("The bell rings.");
    shell.click("Search the Library");
    shell.press("ctrl-z");
    assert!(!back.get(), "the key asks after words in a note");
    shell.press("ctrl-z");
    assert!(back.get(), "then it takes the act");
    shell.press("escape ctrl-j");
    for (page, field, act) in places {
        shell.show_page(page);
        shell.settle();
        if page == crate::Page::Party {
            shell.press("ctrl-n");
            shell.click(Query::under("party-hand-scroll:new", field));
        } else {
            shell.click(field);
        }
        shell.type_text("77");
        // A key that can act: what comes next is an act of the DM.
        shell.press("f15");
        let back = Rc::new(Cell::new(false));
        shell.update_app(|app| act(app, back.clone()));
        let shown = |shell: &mut Shell| {
            shell.read_app(|app| match page {
                crate::Page::Library => app.library.view.search.clone(),
                crate::Page::World => app.world_page.at.search.clone(),
                _ => app.party.by_hand.form.as_ref().unwrap().form.max_hp.clone(),
            })
        };
        let shows = |shell: &mut Shell, words: &str| shown(shell) == words;
        for _ in 0..2 {
            if !back.get() {
                assert!(shows(&mut shell, "77"), "{page:?}: the words stay");
                shell.press("ctrl-z");
            }
        }
        assert!(
            back.get() && shows(&mut shell, "77"),
            "{page:?}: the act goes first"
        );
        shell.press("ctrl-z");
        assert!(!shows(&mut shell, "77"), "{page:?}: then the words");
        shell.press("ctrl-shift-z");
        assert!(
            back.get() && shows(&mut shell, "77"),
            "{page:?}: the words again"
        );
        for _ in 0..2 {
            if back.get() {
                shell.press("ctrl-shift-z");
            }
        }
        assert!(
            !back.get() && shows(&mut shell, "77"),
            "{page:?}: then the act again"
        );
        // The words are newer than this act.
        let back = Rc::new(Cell::new(false));
        shell.update_app(|app| act(app, back.clone()));
        shell.press("end");
        shell.type_text("5");
        assert!(shows(&mut shell, "775"), "{page:?}: more words");
        shell.press("ctrl-z");
        assert!(
            !back.get() && !shows(&mut shell, "775"),
            "{page:?}: the word goes first"
        );
        // A held key steps back the letters and stops before the act.
        shell.type_text("5");
        shell.key_down("ctrl-z");
        for _ in 0..4 {
            shell.repeat_key("ctrl-z");
        }
        let older = shows(&mut shell, "77");
        assert!(
            !back.get() && older,
            "{page:?}: a held key stops at the act"
        );
        shell.key_up("ctrl-z");
        for _ in 0..2 {
            if !back.get() {
                shell.press("ctrl-z");
            }
        }
        assert!(back.get(), "{page:?}: an act among the letters");
        // Splat makes an act by itself while the DM types: the letter goes first, also after the
        // wheel and a move of the caret.
        shell.press("end");
        shell.type_text("8");
        shell.press("left end");
        let step = gpui::ScrollDelta::Pixels(point(px(0.), px(-20.)));
        shell.scroll(point(px(600.), px(400.)), step, Default::default());
        let typed = back.clone();
        let back = Rc::new(Cell::new(false));
        shell.update_app(|app| act(app, back.clone()));
        let last = shown(&mut shell);
        shell.press("ctrl-z");
        assert!(
            typed.get() && !back.get(),
            "{page:?}: the act of Splat stays"
        );
        assert_eq!(shown(&mut shell) + "8", last, "{page:?}: the letter goes");
        // A held key stops after an act.
        shell.type_text("8");
        shell.press("f15");
        shell.update_app(|app| act(app, back.clone()));
        shell.key_down("ctrl-z");
        for _ in 0..4 {
            shell.repeat_key("ctrl-z");
        }
        shell.key_up("ctrl-z");
        assert_eq!(
            shown(&mut shell),
            last,
            "{page:?}: a held key takes no letter"
        );
        // The words of another field are newer: the first press names the act. A form always asks.
        if page != crate::Page::Party {
            let back = Rc::new(Cell::new(false));
            shell.update_app(|app| act(app, back.clone()));
            shell.press("ctrl-k");
            shell.type_text("z");
            shell.click(field);
            shell.press("ctrl-z");
            assert!(!back.get(), "{page:?}: the key asks");
            shell.press("ctrl-z");
            assert!(back.get(), "{page:?}: the key takes the act that it named");
        }
        shell.press("escape");
    }
}

/// What Ctrl+Z does after the last letters, by where the DM typed them, whether Splat saved them as an
/// act, whether the field took them back, and where the keyboard is now. An older act is on the page.
#[test]
fn the_last_letters_say_what_ctrl_z_takes() {
    use kit::{EditAnswer, NoteEditor, TextEditor, TextField};
    use splat_content_ui::note_draft::NoteBody;
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Takes {
        Letters,
        /// The field took its letters back, and keeps the key from an older act.
        Nothing,
        /// The first press names the act.
        Question,
        Act,
    }
    use Takes::*;
    /// `the next act`: from another field, after the key took one act.
    const PLACES: [&str; 4] = [
        "the same place",
        "another field",
        "no field",
        "the next act",
    ];
    const FIELDS: [&str; 4] = ["One line", "Several lines", "Note", "Search"];
    let words: Rc<RefCell<[String; 4]>> = Rc::default();
    let note: Rc<RefCell<NoteBody>> = Rc::default();
    let mut shell = Shell::new("undo-last-letters", Seed::Campaign);
    shell.expect_index();
    shell.show_page(Page::Library);
    let search = Rc::new(Cell::new(true));
    let open = search.clone();
    let show_note = Rc::new(Cell::new(true));
    let visible = show_note.clone();
    let editor = shell.update(|_, window, cx| kit::NoteHandle::new("", window, cx));
    let lines = shell.update(|_, window, cx| kit::EditorHandle::new(window, cx));
    let (kept, multi) = (editor.clone(), lines.clone());
    let (shown, body) = (words.clone(), note.clone());
    shell.show_preview(Rc::new(move |root, _, cx| {
        let change = |at: usize| {
            let words = shown.clone();
            move |now: &str, _: &mut gpui::Window, _: &mut gpui::App| {
                words.borrow_mut()[at] = now.to_owned();
            }
        };
        let now = shown.borrow().clone();
        let line = |at: usize| {
            let field = TextField::new(FIELDS[at], now[at].clone());
            field.name(FIELDS[at]).on_change(change(at))
        };
        let lines = TextEditor::new(FIELDS[1], now[1].clone()).handle(&multi);
        let links = super::links::note_links(root, cx, super::links::Host::Session(None));
        let (edits, steps, snapshot) = (body.clone(), body.clone(), body.borrow().snapshot());
        let editor = NoteEditor::new(FIELDS[2], snapshot, links)
            .handle(&kept)
            .name(FIELDS[2])
            .rows(4)
            .on_edit(move |edit, base, _, _| {
                let mut draft = edits.borrow_mut();
                let applied = Some(draft.edit(base, edit));
                let now = draft.snapshot();
                Some(EditAnswer { applied, now })
            })
            .on_step(move |back, _, _| {
                let mut draft = steps.borrow_mut();
                draft.step(back).then(|| draft.snapshot())
            });
        let column = kit::pane_step::form(Default::default(), |_, _| {
            panic!("a composing Escape reached the form");
        })
        .gap(px(16.))
        .w(px(500.));
        let column = column.child(line(0));
        let column = column.child(lines.name(FIELDS[1]).on_change(change(1)));
        column
            .children(visible.get().then_some(editor))
            .children(open.get().then(|| line(3).search()))
            .into_any_element()
    }));
    let read = |at: usize| match at {
        2 => note.borrow().as_str().to_owned(),
        _ => words.borrow()[at].clone(),
    };
    let act = |shell: &mut Shell| {
        let back = Rc::new(Cell::new(false));
        shell.update_app(|app| swap(&mut app.library.acts, back.clone()));
        back
    };
    let mut table = Vec::new();
    for (at, name) in FIELDS.into_iter().take(3).enumerate() {
        for (saved, undone) in [(false, false), (true, false), (false, true), (true, true)] {
            let row = PLACES.map(|keyboard| {
                shell.click(name);
                // A key that can act, so the DM made this act before the letters.
                shell.press("f15");
                let mut acts = vec![act(&mut shell), act(&mut shell)];
                let before = read(at);
                shell.type_text("a");
                assert_ne!(read(at), before, "{} takes the letter", name);
                if saved {
                    // Splat saves by itself, with no press or key.
                    acts.push(act(&mut shell));
                }
                if undone {
                    shell.press("ctrl-z");
                    assert_eq!(read(at), before, "{} takes it back", name);
                }
                match keyboard {
                    "another field" | "the next act" => shell.click(FIELDS[3]),
                    "no field" => shell.update(|_, window, cx| window.blur(cx)),
                    _ => {}
                }
                let gone = || acts.iter().filter(|back| back.get()).count();
                for _ in 0..2 {
                    if keyboard == "the next act" && gone() == 0 {
                        shell.press("ctrl-z");
                    }
                }
                let (left, before) = (read(at), gone());
                shell.press("ctrl-z");
                let taken = gone() > before;
                let asks = shell.read_root_window(|root, _, _| root.undo.notice.is_some());
                let takes = match (read(at) != left, taken, asks) {
                    (true, false, false) => Letters,
                    (false, true, false) => Act,
                    (false, false, true) => Question,
                    (false, false, false) => Nothing,
                    other => panic!("{} {keyboard}: {other:?}", name),
                };
                // The next case starts with other words from the app, which end the letters.
                let fresh = format!("{} {keyboard}.", table.len());
                match at {
                    2 => note.borrow_mut().act(&fresh),
                    _ => words.borrow_mut()[at] = fresh,
                }
                shell.update_and_notify(|_| {});
                takes
            });
            table.push((name, saved, undone, row));
        }
    }
    // Where the field took its letters back, `One line` knows that none are left. The others keep
    // the place of the first ones, and ask once more than they must. After the answer the key asks
    // no more for these letters.
    assert_eq!(
        table,
        [
            ("One line", false, false, [Letters, Question, Act, Act]),
            ("One line", true, false, [Letters, Act, Act, Question]),
            ("One line", false, true, [Nothing, Act, Act, Act]),
            ("One line", true, true, [Nothing, Act, Act, Act]),
            ("Several lines", false, false, [Letters, Question, Act, Act]),
            ("Several lines", true, false, [Letters, Act, Act, Question]),
            ("Several lines", false, true, [Nothing, Question, Act, Act]),
            ("Several lines", true, true, [Nothing, Act, Act, Question]),
            ("Note", false, false, [Letters, Question, Act, Act]),
            ("Note", true, false, [Letters, Act, Act, Question]),
            ("Note", false, true, [Nothing, Question, Act, Act]),
            ("Note", true, true, [Nothing, Act, Act, Question]),
        ],
        "(where, saved, taken back, [the same place, another field, no field, the next act])"
    );
    // An Undo in one field leaves the letters of another one the newest.
    shell.click(FIELDS[0]);
    shell.press("f15");
    let oldest = act(&mut shell);
    let older = act(&mut shell);
    shell.type_text("a");
    shell.type_in(FIELDS[1], "b");
    shell.click(FIELDS[0]);
    shell.press("ctrl-z");
    shell.click(FIELDS[3]);
    shell.press("ctrl-z");
    assert!(
        !older.get(),
        "the key asks after the letters in {}",
        FIELDS[1]
    );
    // Another key leaves the question, and that is no answer.
    shell.press("f15 ctrl-z");
    assert!(!older.get(), "the key asks again");
    shell.press("ctrl-z");
    assert!(older.get(), "the second press");
    // The answer stays when another key ends a later notice.
    shell.press("ctrl-shift-z ctrl-shift-z");
    shell.expect_contains("Nothing more to redo.");
    shell.press("f15 ctrl-z");
    assert!(older.get() && !oldest.get(), "the act that came back");
    shell.press("ctrl-z");
    assert!(oldest.get(), "no second question for the same letters");

    // Closing the search leaves only the edits that are still on screen.
    words.borrow_mut()[0] = "Fresh field".into();
    for edited in [false, true] {
        search.set(true);
        shell.update_and_notify(|_| {});
        shell.press("f15");
        let back = act(&mut shell);
        if edited {
            shell.type_in(FIELDS[1], "still here");
            assert!(read(1).contains("still here"));
        }
        let kept = read(1);
        let prior = read(3);
        shell.type_in(FIELDS[3], "find");
        assert_ne!(read(3), prior, "the search took the newest edit");
        search.set(false);
        shell.update_and_notify(|_| {});
        shell.expect_no_target(FIELDS[3], "the search closed");
        shell.click(FIELDS[0]);
        shell.press("ctrl-z");
        if edited {
            assert!(
                !back.get(),
                "closing Search hid the newer edit in Several lines"
            );
            let notice = shell.read(|root| root.undo.notice.clone()).unwrap();
            assert!(notice.contains("Press again to undo."), "{notice}");
            shell.press("ctrl-z");
        }
        assert!(back.get(), "only visible edits need a question");
        assert_eq!(read(1), kept);
    }

    // The same note can come back after a different field got new words.
    shell.press("f15");
    let back = act(&mut shell);
    shell.type_in(FIELDS[2], "return");
    let before = read(2);
    assert!(before.contains("return"));
    show_note.set(false);
    shell.update_and_notify(|_| {});
    shell.expect_no_target(FIELDS[2], "Notes closed");
    words.borrow_mut()[0] = "From disk".into();
    shell.update_and_notify(|_| {});
    show_note.set(true);
    shell.update_and_notify(|_| {});
    shell.expect_unclipped(FIELDS[2]);
    shell.click(FIELDS[0]);
    shell.press("ctrl-z");
    assert!(!back.get(), "the note lost its place while hidden");
    shell.press("ctrl-z");
    assert!(back.get());
    assert_eq!(read(2), before);

    // The search can still have a Clear button after its last edit is taken back.
    words.borrow_mut()[3] = "Gate".into();
    search.set(true);
    shell.update_and_notify(|_| {});
    shell.press("f15");
    let older = act(&mut shell);
    shell.click(FIELDS[3]);
    shell.press("end");
    shell.type_text("s");
    shell.press("tab");
    shell.expect_focus("Clear search");
    let later = act(&mut shell);
    shell.press("ctrl-z");
    assert!(
        later.get() && read(3) == "Gates",
        "the later act goes first"
    );
    shell.expect_focus("Clear search");
    shell.press("ctrl-z");
    assert_eq!(read(3), "Gate");
    shell.expect_focus(FIELDS[3]);
    shell.press("tab ctrl-z");
    assert!(!older.get() && read(3) == "Gate", "the field keeps the key");
    shell.expect_focus("Clear search");
    shell.press("ctrl-shift-z");
    assert!(later.get() && read(3) == "Gates", "Redo the letters first");
    shell.expect_focus(FIELDS[3]);
    shell.press("tab ctrl-shift-z");
    assert!(!later.get() && read(3) == "Gates", "then Redo the act");
    shell.expect_focus("Clear search");
    shell.press("escape");
    assert_eq!(read(3), "", "Escape still clears the search");
    shell.expect_focus(FIELDS[3]);

    shell.type_text("N");
    shell.update(|_, window, cx| kit::field::compose_in_focused_field("庭", window, cx));
    shell.press("tab");
    shell.expect_focus("Clear search");
    assert!(shell.read_window(|window, _| kit::field::composing(window)));
    let newest = act(&mut shell);
    shell.press("ctrl-z");
    assert!(!newest.get(), "the input method keeps the key");
    shell.update(|_, window, cx| window.blur(cx));
    shell.press("ctrl-z");
    assert!(newest.get(), "no field has the keyboard");

    // No field has an Escape action here. The form still must not get that press.
    for (at, name) in FIELDS.into_iter().take(3).enumerate() {
        shell.click(name);
        shell.update(|_, window, cx| match at {
            1 => lines.compose("庭", window, cx),
            2 => editor.compose("庭", window, cx),
            _ => kit::field::compose_in_focused_field("庭", window, cx),
        });
        assert!(
            shell.read_window(|window, _| kit::field::composing(window)),
            "{name}"
        );
        shell.press("escape");
        assert!(
            !shell.read_window(|window, _| kit::field::composing(window)),
            "{name}"
        );
    }
}

/// Each place of the keyboard, with a change that the DM sees there and one that a page hides.
#[test]
fn each_place_has_one_owner_of_ctrl_z() {
    use super::pages::run::{tests::CASTER, tests_open::open_saved};
    use kit::undo_key::Keyboard::{self, *};
    type Go = fn(&mut Shell);
    type Act = fn(&mut crate::Splat, &str, Rc<Cell<bool>>);
    let tracker: Act = |app, name, back| named(&mut app.trackers.acts, name, name, back);
    let entry: Act = |app, name, back| named(&mut app.library.acts, name, name, back);
    let in_fight: [(Keyboard, Go); 6] = [
        (Fight, |shell| shell.click(CASTER)),
        (Fight, |shell| shell.type_in("Amount", "9")),
        (Asked, |shell| {
            shell.press("escape");
            shell.right_click(CASTER);
        }),
        (BesideFight, |shell| {
            if !shell.trackers_open() {
                shell.press("escape ctrl-t");
            }
            shell.click("Find a tracker");
        }),
        (EditedField, |shell| shell.type_text("bell")),
        // A note with no edits keeps the key beside the fight.
        (Editor, |shell| {
            super::pages::sessions::tests::new_session_on_page(shell, "The gate");
            shell.show_page(crate::Page::Run);
            shell.press("ctrl-j");
            shell.click("Note text");
        }),
    ];
    let elsewhere: [(Keyboard, Go); 6] = [
        (Page, |shell| shell.show_page(crate::Page::Library)),
        (Form, |shell| shell.press("ctrl-n")),
        (EditedField, |shell| shell.type_text("The gate")),
        // A note with no edits passes the key on, with a question first.
        (Note, |shell| {
            super::pages::sessions::tests::new_session_on_page(shell, "The gate");
            shell.click("Note text");
        }),
        (Editor, |shell| shell.type_text("The gate opens.")),
        (FindBar, |shell| shell.press("ctrl-f")),
    ];
    let mut shell = Shell::new("undo-places-fight", Seed::Campaign);
    open_saved(&mut shell, crate::fixtures::RUN);
    let each = |shell: &mut Shell, place, go: Go, in_view, act: Act| {
        go(shell);
        shell.settle();
        let stack = shell.read_window(|window, _| format!("{:?}", window.context_stack()));
        assert_eq!(shell.read_root_window(Keyboard::of), place, "{stack}");
        // The one match: a new place says here what the first press does.
        // The act is newer than the edit, so the place around the field answers.
        let place = match (place, shell.read_app(|app| app.page)) {
            (EditedField, crate::Page::Run) => BesideFight,
            (EditedField, _) => Form,
            _ => place,
        };
        let (first, second) = match place {
            Asked | FindBar | Editor | EditedField | Fight => (false, false),
            Note | Form => (false, true),
            BesideFight | Page => (in_view, true),
        };
        let back = Rc::new(Cell::new(false));
        if place == Form || place == BesideFight {
            // An act that comes straight after a letter is one of Splat itself.
            shell.press("f15");
        }
        shell.update_app(|app| act(app, "Made it.", back.clone()));
        for (press, taken) in [("first", first), ("second", second)] {
            // The menu of a row closes at the first press.
            if place != Asked || press == "first" {
                shell.press("ctrl-z");
                assert_eq!(back.get(), taken, "{place:?}, in view: {in_view}, {press}");
                let answered = shell.read_root_window(|root, _, _| root.undo.answered);
                // The fight has steps of its own.
                let own = second || place == Fight || answered.is_none();
                assert!(own, "{place:?}, {press}: the shared Undo answered");
            }
        }
        if !second {
            return;
        }
        // Refused before: the key names the older act first, also when the DM sees it. After the
        // answer it goes on as before.
        let [oldest, older] = [(); 2].map(|_| Rc::new(Cell::new(false)));
        shell.update_app(|app| {
            act(app, "Made the oldest.", oldest.clone());
            act(app, "Made the older.", older.clone());
            let acts = &mut app.library.acts;
            change(acts, "refused", Rc::default());
            let id = acts.newest_first().next().unwrap().id;
            acts.blocked(id, "Locked.");
        });
        let asked = |words: &str| Some(format!("{words} Press again to undo."));
        let then = (!first).then(|| asked("Made the oldest.")).flatten();
        for (taken, question) in [
            ((false, false), asked("Made the older.")),
            ((true, false), None),
            ((true, first), then),
        ] {
            shell.press("ctrl-z");
            let row = format!("{place:?}, in view: {in_view}");
            assert_eq!((older.get(), oldest.get()), taken, "{row}");
            let notice = shell.read_root_window(|root, _, _| root.undo.notice.clone());
            let words = notice.map(|words| words.split_once(" · ").unwrap().1.to_owned());
            assert_eq!(words, question, "{row}");
        }
        // The button of an old act refused: the key takes the newest act as always.
        let newest = Rc::new(Cell::new(false));
        shell.update_app(|app| {
            change(&mut app.library.acts, "refused", Rc::default());
            let id = app.library.acts.newest_first().next().unwrap().id;
            act(app, "Made the newest.", newest.clone());
            app.library.acts.blocked(id, "Locked.");
        });
        shell.press("ctrl-z");
        assert_eq!(newest.get(), first, "{place:?}, in view: {in_view}, newest");
    };
    for (place, go) in in_fight {
        let trackers = place == BesideFight;
        // The step of a tracker opens the panel, and the DM sees the next one there.
        if place != EditedField {
            each(&mut shell, place, go, trackers, tracker);
        }
        each(&mut shell, place, go, false, entry);
    }
    let mut shell = Shell::new("undo-places", Seed::Campaign);
    shell.expect_index();
    for (at, (place, go)) in elsewhere.into_iter().enumerate() {
        // The first two are on the page of the act.
        let library = at < 2;
        each(&mut shell, place, go, library, entry);
    }
}

fn change<W: ?Sized>(
    acts: &mut crate::design::acts::Acts<W>,
    owner: impl ToString,
    back: Rc<Cell<bool>>,
) {
    named(acts, owner, "Made the change.", back);
}

/// An act with a Redo.
fn swap<W: ?Sized>(acts: &mut crate::design::acts::Acts<W>, back: Rc<Cell<bool>>) {
    acts.swap(
        "test",
        "Made the change.",
        "Undo the change",
        Redo::NoWords,
        move |_| {
            back.set(!back.get());
            Ok(())
        },
    );
}

fn named<W: ?Sized>(
    acts: &mut crate::design::acts::Acts<W>,
    owner: impl ToString,
    words: &str,
    back: Rc<Cell<bool>>,
) {
    acts.done(owner, words, "Undo the change", move |_| {
        back.set(true);
        Ok(())
    });
}
